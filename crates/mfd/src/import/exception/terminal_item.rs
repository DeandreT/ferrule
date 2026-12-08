//! Lowering support for `kind=18` exceptions driven by document-level named
//! secondary sources, validated terminal-item JSON variables, earlier lowered
//! assertion gates, and inline singleton scalar filters.

use std::collections::{BTreeMap, BTreeSet};

use ir::Value;
use mapping::{AggregateOp, Node, NodeId, RuntimeValue};

use super::super::first_presence::is_single_first_window_component;
use super::super::function::{
    aggregate_op, is_db_where, is_distinct_values, is_filter, is_group_adjacent,
    is_group_ending_with, is_group_into_blocks, is_group_starting_with, is_input, is_lang_positive,
    is_sequence_producer, is_sequence_window, is_sort, map_component_name, parse_constant,
    produces_scalar,
};
use super::super::graph::GraphBuilder;
use super::super::iteration::split_at_innermost_repeating;
use super::super::json_variable::is_terminal_item;
use super::super::schema::{ComponentFormat, SchemaComponent, schema_node_at};
use super::super::source::SourcePath;

const MAX_WALK: usize = 1024;
const MAX_DEPTH: usize = 32;

pub(super) const PER_ITEM_DYNAMIC_SECONDARY: &str =
    "is driven by a per-item dynamic secondary source, which failure rules cannot own";
pub(super) const UNSUPPORTED_SEQUENCE_CONTROL: &str =
    "has a predicate or guarded value that depends on an unsupported sequence control";

/// An earlier lowered `kind=18` exception whose two-branch filter guarded a
/// literal `true` constant unconditionally across every item in `anchor`.
#[derive(Clone)]
pub(super) struct GateInfo {
    pub(super) anchor: Vec<String>,
}

pub(super) type LoweredGates = BTreeMap<u32, GateInfo>;

pub(super) enum TerminalItemKind {
    /// `first-items(S, 1)` reduced internally via `AggregateOp::ItemAt(..., 1)`.
    FirstItem,
    /// `first-items(filter(S, pred), 1)` reduced internally via `Lookup` or
    /// `CollectionFind`.
    FirstMatching { inverted: bool, predicate_feed: u32 },
    /// `filter(S, pred)` (optionally chained) or direct identity view over `S`,
    /// iterating `S` with lazy per-item `Node::If` filter guards.
    FilteredItems { filters: Vec<(usize, bool, u32)> },
}

pub(super) struct TerminalItemPlan {
    pub(super) source_collection: SourcePath,
    pub(super) gates: Vec<u32>,
    pub(super) outer_guards: Vec<u32>,
    pub(super) kind: TerminalItemKind,
}

/// Returns `true` when `source_index` is a secondary source whose connected
/// `FileInstance` input depends on source data (per-item dynamic loading),
/// rather than a document-level filename derived solely from constants,
/// runtime parameters, or runtime values.
pub(super) fn is_per_item_dynamic_secondary_source(
    builder: &GraphBuilder<'_>,
    source_index: usize,
) -> bool {
    let Some(source_component) = builder.sources.get(source_index) else {
        return false;
    };
    if source_index == 0
        || source_component.format == ComponentFormat::Db
        || !source_component.db_queries.is_empty()
        || source_component.options.external_source.is_none()
            && !source_component
                .input_keys
                .iter()
                .any(|input| builder.edge_from.contains_key(input))
    {
        return false;
    }
    if source_component.options.external_source.is_some() {
        return false;
    }
    source_component.input_keys.iter().any(|input| {
        builder
            .edge_from
            .get(input)
            .copied()
            .is_some_and(|feed| !is_document_level_filename_feed(builder, feed))
    })
}

fn is_document_level_filename_feed(builder: &GraphBuilder<'_>, root_feed: u32) -> bool {
    let mut pending = vec![root_feed];
    let mut visited = BTreeSet::new();
    while let Some(feed) = pending.pop() {
        if visited.len() >= MAX_WALK {
            return false;
        }
        if !visited.insert(feed) {
            continue;
        }
        if builder.source_abs_path(feed).is_some() {
            return false;
        }
        if let Some(input) = builder
            .json_parser_input(feed)
            .or_else(|| builder.flextext_parser_input(feed))
        {
            let Some(&upstream) = builder.edge_from.get(&input) else {
                return false;
            };
            pending.push(upstream);
            continue;
        }
        if let Some(variable) = builder
            .intermediates
            .iter()
            .copied()
            .find(|component| component.output_keys.contains(&feed))
        {
            if variable.compute_when_key.is_some() || variable.dynamic_json.is_some() {
                return false;
            }
            let Some(output_path) = variable.ports.get(&feed) else {
                return false;
            };
            let mut found_input = false;
            for (key, candidate_path) in &variable.ports {
                if variable.input_keys.contains(key)
                    && output_path.starts_with(candidate_path)
                    && let Some(&upstream) = builder.edge_from.get(key)
                {
                    found_input = true;
                    pending.push(upstream);
                }
            }
            if !found_input {
                return false;
            }
            continue;
        }
        let Some(&idx) = builder.fn_by_output.get(&feed) else {
            return false;
        };
        let component = &builder.fn_components[idx];
        if component.library == "core" && component.kind == 2 && component.name == "constant" {
            continue;
        }
        if is_input(component) {
            for input in component.inputs.iter().flatten() {
                if let Some(&upstream) = builder.edge_from.get(input) {
                    pending.push(upstream);
                }
            }
            continue;
        }
        if matches!(
            component.name.as_str(),
            "mfd-filepath" | "main-mfd-filepath" | "now" | "current-dateTime"
        ) {
            continue;
        }
        let allowed_fn = component.kind == 4
            || component.kind == 23
            || (produces_scalar(component)
                && aggregate_op(&component.name).is_none()
                && !is_filter(component)
                && !is_sequence_window(component)
                && !is_sort(component)
                && !is_distinct_values(component)
                && !is_db_where(component)
                && !is_sequence_producer(component)
                && !is_group_into_blocks(component)
                && !is_group_starting_with(component)
                && !is_group_adjacent(component)
                && !is_group_ending_with(component)
                && !(component.library == "core"
                    && component.kind == 5
                    && component.name == "group-by"));
        if !allowed_fn {
            return false;
        }
        for input in component.inputs.iter().flatten() {
            if let Some(&upstream) = builder.edge_from.get(input) {
                pending.push(upstream);
            }
        }
    }
    true
}

/// Returns `true` when `feed` is a literal `true` boolean constant.
pub(super) fn is_literal_true_constant(builder: &GraphBuilder<'_>, feed: u32) -> bool {
    let Some(&index) = builder.fn_by_output.get(&feed) else {
        return false;
    };
    let Some(component) = builder.fn_components.get(index) else {
        return false;
    };
    if component.library != "core"
        || component.kind != 2
        || component.name != "constant"
        || !component.raw_single_output_valid
        || component.inputs.iter().any(Option::is_some)
    {
        return false;
    }
    component
        .constant
        .as_ref()
        .is_some_and(|(value, datatype)| {
            matches!(parse_constant(value, datatype), Value::Bool(true))
        })
}

/// Finds a terminal-item JSON variable that declares scalar output `feed`,
/// returning `(variable, relative_path)`.
pub(super) fn find_terminal_item_scalar<'a>(
    builder: &'a GraphBuilder<'a>,
    feed: u32,
) -> Option<(&'a SchemaComponent, Vec<String>)> {
    let variable =
        builder.intermediates.iter().copied().find(|component| {
            is_terminal_item(component) && component.output_keys.contains(&feed)
        })?;
    let path = variable.ports.get(&feed)?;
    if path.is_empty() {
        return None;
    }
    let leaf = schema_node_at(&variable.schema, path)?;
    if !leaf.is_scalar() || leaf.repeating {
        return None;
    }
    Some((variable, path.clone()))
}

/// Returns `true` when `idx` is an inline singleton scalar `core:filter`
/// (its `nodes` input is a scalar expression rather than a repeating collection
/// or sequence control).
pub(super) fn is_singleton_scalar_filter(
    builder: &GraphBuilder<'_>,
    idx: usize,
    output_feed: u32,
) -> Option<(u32, u32, bool)> {
    let component = builder.fn_components.get(idx)?;
    if !is_filter(component) {
        return None;
    }
    let branch = component
        .output_pins
        .iter()
        .take(2)
        .position(|pin| *pin == Some(output_feed))?;
    let nodes_feed = builder.input_feed(idx, 0)?;
    let pred_feed = builder.input_feed(idx, 1)?;
    if is_repeating_or_structural_feed(builder, nodes_feed) {
        return None;
    }
    Some((nodes_feed, pred_feed, branch == 1))
}

fn is_repeating_or_structural_feed(builder: &GraphBuilder<'_>, feed: u32) -> bool {
    if let Some(source_path) = builder.source_abs_path(feed) {
        return builder
            .sources
            .get(source_path.source)
            .and_then(|src| schema_node_at(&src.schema, &source_path.path))
            .is_none_or(|node| node.repeating || !node.is_scalar());
    }
    if let Some(variable) = builder
        .intermediates
        .iter()
        .copied()
        .find(|component| component.output_keys.contains(&feed))
    {
        if is_terminal_item(variable) {
            return variable
                .ports
                .get(&feed)
                .and_then(|path| {
                    (!path.is_empty())
                        .then(|| schema_node_at(&variable.schema, path))
                        .flatten()
                })
                .is_none_or(|node| node.repeating || !node.is_scalar());
        }
        if variable.schema.repeating {
            return true;
        }
        return variable
            .ports
            .get(&feed)
            .and_then(|path| schema_node_at(&variable.schema, path))
            .is_none_or(|node| node.repeating || !node.is_scalar());
    }
    if let Some(&fn_idx) = builder.fn_by_output.get(&feed) {
        let fc = &builder.fn_components[fn_idx];
        return is_sequence_producer(fc)
            || is_sequence_window(fc)
            || is_sort(fc)
            || is_distinct_values(fc)
            || is_db_where(fc)
            || is_group_into_blocks(fc)
            || is_group_starting_with(fc)
            || is_group_adjacent(fc)
            || is_group_ending_with(fc)
            || (fc.library == "core" && fc.kind == 5 && fc.name == "group-by");
    }
    false
}

/// Resolves the root selector of a validated terminal-item JSON variable into
/// a sound exception lowering plan (`FirstItem`, `FirstMatching`, or
/// `FilteredItems`).
pub(super) fn resolve_terminal_item_plan(
    builder: &GraphBuilder<'_>,
    variable: &SchemaComponent,
    lowered_gates: &LoweredGates,
) -> Result<TerminalItemPlan, &'static str> {
    if variable.compute_when_key.is_some() || variable.dynamic_json.is_some() {
        return Err("depends on a dynamic variable that failure rules cannot own");
    }
    let mut root_inputs = variable.ports.iter().filter_map(|(&key, path)| {
        (path.is_empty() && variable.input_keys.contains(&key))
            .then(|| builder.edge_from.get(&key).copied())
            .flatten()
    });
    let mut feed = root_inputs.next().ok_or(UNSUPPORTED_SEQUENCE_CONTROL)?;
    if root_inputs.next().is_some() {
        return Err(UNSUPPORTED_SEQUENCE_CONTROL);
    }

    let mut gates = Vec::new();
    let mut outer_guards = Vec::new();
    let mut seen = BTreeSet::new();
    for _ in 0..16 {
        if !seen.insert(feed) {
            return Err(UNSUPPORTED_SEQUENCE_CONTROL);
        }
        let Some(&idx) = builder.fn_by_output.get(&feed) else {
            break;
        };
        let fc = &builder.fn_components[idx];
        if is_filter(fc)
            && fc.output_pins.first().copied().flatten() == Some(feed)
            && let Some(nodes) = builder.input_feed(idx, 0)
            && let Some(cond) = builder.input_feed(idx, 1)
            && lowered_gates.contains_key(&cond)
        {
            gates.push(cond);
            feed = nodes;
            continue;
        }
        if fc.library == "core"
            && fc.kind == 4
            && fc.name == "if-else"
            && fc.output_pins.first().copied().flatten() == Some(feed)
            && (fc.inputs.len() == 2
                || (fc.inputs.len() == 3 && builder.input_feed(idx, 2).is_none()))
            && let Some(cond) = builder.input_feed(idx, 0)
            && let Some(then_branch) = builder.input_feed(idx, 1)
        {
            if lowered_gates.contains_key(&cond) {
                gates.push(cond);
            } else {
                outer_guards.push(cond);
            }
            feed = then_branch;
            continue;
        }
        break;
    }

    if let Some(&idx) = builder.fn_by_output.get(&feed) {
        if is_single_first_window_component(builder, idx) {
            let inner = builder
                .input_feed(idx, 0)
                .ok_or(UNSUPPORTED_SEQUENCE_CONTROL)?;
            if let Some(&f_idx) = builder.fn_by_output.get(&inner)
                && is_filter(&builder.fn_components[f_idx])
            {
                let branch = builder.fn_components[f_idx]
                    .output_pins
                    .iter()
                    .take(2)
                    .position(|pin| *pin == Some(inner))
                    .ok_or(UNSUPPORTED_SEQUENCE_CONTROL)?;
                let nodes = builder
                    .input_feed(f_idx, 0)
                    .ok_or(UNSUPPORTED_SEQUENCE_CONTROL)?;
                let predicate_feed = builder
                    .input_feed(f_idx, 1)
                    .ok_or(UNSUPPORTED_SEQUENCE_CONTROL)?;
                let source_collection = resolve_plain_repeating_source(builder, nodes)?;
                return Ok(TerminalItemPlan {
                    source_collection,
                    gates,
                    outer_guards,
                    kind: TerminalItemKind::FirstMatching {
                        inverted: branch == 1,
                        predicate_feed,
                    },
                });
            }
            let source_collection = resolve_plain_repeating_source(builder, inner)?;
            return Ok(TerminalItemPlan {
                source_collection,
                gates,
                outer_guards,
                kind: TerminalItemKind::FirstItem,
            });
        }
        if is_filter(&builder.fn_components[idx]) {
            let mut filters = Vec::new();
            let mut cur = feed;
            let mut filter_seen = BTreeSet::new();
            while let Some(&f_idx) = builder.fn_by_output.get(&cur)
                && is_filter(&builder.fn_components[f_idx])
            {
                if !filter_seen.insert(f_idx) {
                    return Err(UNSUPPORTED_SEQUENCE_CONTROL);
                }
                let branch = builder.fn_components[f_idx]
                    .output_pins
                    .iter()
                    .take(2)
                    .position(|pin| *pin == Some(cur))
                    .ok_or(UNSUPPORTED_SEQUENCE_CONTROL)?;
                let nodes = builder
                    .input_feed(f_idx, 0)
                    .ok_or(UNSUPPORTED_SEQUENCE_CONTROL)?;
                let pred = builder
                    .input_feed(f_idx, 1)
                    .ok_or(UNSUPPORTED_SEQUENCE_CONTROL)?;
                if branch == 0 && lowered_gates.contains_key(&pred) {
                    gates.push(pred);
                } else {
                    filters.push((f_idx, branch == 1, pred));
                }
                cur = nodes;
            }
            let source_collection = resolve_plain_repeating_source(builder, cur)?;
            return Ok(TerminalItemPlan {
                source_collection,
                gates,
                outer_guards,
                kind: TerminalItemKind::FilteredItems { filters },
            });
        }
        return Err(UNSUPPORTED_SEQUENCE_CONTROL);
    }

    let source_collection = resolve_plain_repeating_source(builder, feed)?;
    Ok(TerminalItemPlan {
        source_collection,
        gates,
        outer_guards,
        kind: TerminalItemKind::FilteredItems {
            filters: Vec::new(),
        },
    })
}

fn resolve_plain_repeating_source(
    builder: &GraphBuilder<'_>,
    mut feed: u32,
) -> Result<SourcePath, &'static str> {
    let mut suffix: Vec<String> = Vec::new();
    let mut seen = BTreeSet::new();
    for _ in 0..16 {
        if !seen.insert(feed) {
            return Err(UNSUPPORTED_SEQUENCE_CONTROL);
        }
        if let Some(mut source_path) = builder.source_abs_path(feed) {
            if is_per_item_dynamic_secondary_source(builder, source_path.source) {
                return Err(PER_ITEM_DYNAMIC_SECONDARY);
            }
            source_path.path.extend(suffix);
            let source = builder
                .sources
                .get(source_path.source)
                .ok_or("references an unknown source boundary")?;
            let repeating = split_at_innermost_repeating(&source.schema, &source_path.path).0;
            let root_rep = super::root_is_repeated(
                builder,
                &SourcePath {
                    source: source_path.source,
                    path: Vec::new(),
                },
            );
            if repeating.is_empty() && !root_rep {
                return Err(UNSUPPORTED_SEQUENCE_CONTROL);
            }
            return Ok(SourcePath {
                source: source_path.source,
                path: repeating,
            });
        }
        // Only unwrap non-repeating transparent intermediates without controls;
        // never unwrap terminal-item variables or repeating array variables
        // without explicit proof.
        if builder
            .intermediates
            .iter()
            .any(|v| is_terminal_item(v) && v.output_keys.contains(&feed))
        {
            return Err(UNSUPPORTED_SEQUENCE_CONTROL);
        }
        if let Some(intermediate) = builder.intermediate_feed(feed) {
            if intermediate.control.is_some() {
                return Err(UNSUPPORTED_SEQUENCE_CONTROL);
            }
            let mut next_suffix = intermediate.suffix;
            next_suffix.extend(suffix);
            suffix = next_suffix;
            feed = intermediate.feed;
            continue;
        }
        return Err(UNSUPPORTED_SEQUENCE_CONTROL);
    }
    Err(UNSUPPORTED_SEQUENCE_CONTROL)
}

/// Checks whether `feed` depends on any terminal-item JSON variable, lowered
/// assertion gate, or inline singleton scalar filter. When `false`, callers
/// use `builder.scalar_node_at_anchor` directly.
pub(super) fn uses_extended_exception_lowering(
    builder: &GraphBuilder<'_>,
    roots: &[u32],
    lowered_gates: &LoweredGates,
) -> bool {
    let mut pending = roots.to_vec();
    let mut visited = BTreeSet::new();
    while let Some(feed) = pending.pop() {
        if visited.len() >= MAX_WALK {
            return true;
        }
        if !visited.insert(feed) {
            continue;
        }
        if lowered_gates.contains_key(&feed)
            || find_terminal_item_scalar(builder, feed).is_some()
            || builder.constructed_array_scalar_input(feed).is_some()
        {
            return true;
        }
        if builder.source_abs_path(feed).is_some() {
            continue;
        }
        if let Some(intermediate) = builder.intermediate_feed(feed) {
            pending.push(intermediate.feed);
            continue;
        }
        let Some(&idx) = builder.fn_by_output.get(&feed) else {
            continue;
        };
        let fc = &builder.fn_components[idx];
        if is_filter(fc) {
            return true;
        }
        if fc.kind == 5 && aggregate_op(&fc.name).is_some() {
            continue;
        }
        for input in fc.inputs.iter().flatten() {
            if let Some(&upstream) = builder.edge_from.get(input) {
                pending.push(upstream);
            }
        }
    }
    false
}

type LowerMemoKey = (u32, Vec<String>, Option<Vec<String>>, bool);

/// Materializes an exception scalar expression that may read validated
/// terminal-item JSON variables (`FirstItem` -> `ItemAt(1)`, `FirstMatching`
/// -> `Lookup` / `CollectionFind`, `FilteredItems` -> `SourceField`), lowered
/// assertion gates (`Const(true)`), and inline singleton scalar filters.
pub(super) struct ExceptionExprLowerer<'a, 'b> {
    pub(super) builder: &'a mut GraphBuilder<'b>,
    pub(super) lowered_gates: &'a LoweredGates,
    pub(super) inline_filter_guards: Vec<(NodeId, bool)>,
    memo: BTreeMap<LowerMemoKey, NodeId>,
    active: BTreeSet<u32>,
}

impl<'a, 'b> ExceptionExprLowerer<'a, 'b> {
    pub(super) fn new(builder: &'a mut GraphBuilder<'b>, lowered_gates: &'a LoweredGates) -> Self {
        Self {
            builder,
            lowered_gates,
            inline_filter_guards: Vec::new(),
            memo: BTreeMap::new(),
            active: BTreeSet::new(),
        }
    }

    pub(super) fn lower(
        &mut self,
        feed: u32,
        anchor: &[String],
        strict_spine: bool,
    ) -> Option<NodeId> {
        self.lower_inner(feed, anchor, None, strict_spine, 0)
    }

    fn lower_inner(
        &mut self,
        feed: u32,
        anchor: &[String],
        inner_collection: Option<(&SourcePath, &[String])>,
        strict_spine: bool,
        depth: usize,
    ) -> Option<NodeId> {
        if depth > MAX_DEPTH {
            return None;
        }
        let key = (
            feed,
            anchor.to_vec(),
            inner_collection.map(|(_, ctx)| ctx.to_vec()),
            strict_spine,
        );
        if let Some(&node) = self.memo.get(&key) {
            return Some(node);
        }
        if !self.active.insert(feed) {
            return None;
        }
        let result = self.lower_uncached(feed, anchor, inner_collection, strict_spine, depth);
        self.active.remove(&feed);
        if let Some(node) = result {
            self.memo.insert(key, node);
        }
        result
    }

    fn lower_uncached(
        &mut self,
        feed: u32,
        anchor: &[String],
        inner_collection: Option<(&SourcePath, &[String])>,
        strict_spine: bool,
        depth: usize,
    ) -> Option<NodeId> {
        if let Some(gate) = self.lowered_gates.get(&feed) {
            if !anchor.starts_with(&gate.anchor) {
                return None;
            }
            return Some(self.builder.alloc(Node::Const {
                value: Value::Bool(true),
            }));
        }

        if let Some((variable, rel_path)) = find_terminal_item_scalar(self.builder, feed) {
            if let Ok(plan) = resolve_terminal_item_plan(self.builder, variable, self.lowered_gates)
            {
                for gate_pin in &plan.gates {
                    let gate = self.lowered_gates.get(gate_pin)?;
                    if !anchor.starts_with(&gate.anchor) {
                        return None;
                    }
                }
                let mut node = match plan.kind {
                    TerminalItemKind::FirstItem => {
                        self.builder.note_framed_prefixes(&plan.source_collection);
                        let collection = self.builder.context_path(&plan.source_collection);
                        let one = self.builder.alloc(Node::Const {
                            value: Value::Int(1),
                        });
                        self.builder.alloc(Node::Aggregate {
                            function: AggregateOp::ItemAt,
                            collection,
                            value: rel_path,
                            expression: None,
                            arg: Some(one),
                        })
                    }
                    TerminalItemKind::FirstMatching {
                        inverted,
                        predicate_feed,
                    } => self.lower_first_matching(
                        &plan.source_collection,
                        inverted,
                        predicate_feed,
                        &rel_path,
                        anchor,
                        depth + 1,
                    )?,
                    TerminalItemKind::FilteredItems { .. } => {
                        self.builder.note_framed_prefixes(&plan.source_collection);
                        let mut field_path = plan.source_collection.clone();
                        field_path.path.extend(rel_path);
                        let value_path = self
                            .builder
                            .source_value_path(field_path.source, field_path.path);
                        self.builder.source_field_at_anchor(&value_path, anchor)?
                    }
                };
                for guard_feed in plan.outer_guards {
                    let cond =
                        self.lower_inner(guard_feed, anchor, inner_collection, false, depth + 1)?;
                    let absent = self.builder.const_null();
                    node = self.builder.alloc(Node::If {
                        condition: cond,
                        then: node,
                        else_: absent,
                    });
                }
                return Some(node);
            }
            if let Some(scalar_input) = self.builder.constructed_array_scalar_input(feed) {
                return self.lower_inner(
                    scalar_input,
                    anchor,
                    inner_collection,
                    strict_spine,
                    depth + 1,
                );
            }
            return None;
        }
        if let Some(scalar_input) = self.builder.constructed_array_scalar_input(feed) {
            return self.lower_inner(
                scalar_input,
                anchor,
                inner_collection,
                strict_spine,
                depth + 1,
            );
        }

        if let Some(source_path) = self.builder.source_abs_path(feed) {
            let effective_anchor = match inner_collection {
                Some((inner_sp, inner_ctx))
                    if source_path.source == inner_sp.source
                        && source_path.path.starts_with(&inner_sp.path) =>
                {
                    inner_ctx
                }
                _ => anchor,
            };
            let source_path = self
                .builder
                .source_value_path(source_path.source, source_path.path);
            let input = self
                .builder
                .source_field_at_anchor(&source_path, effective_anchor)?;
            if self.builder.has_source_node_functions(feed) {
                return self.builder.scalar_node_at_anchor(feed, effective_anchor);
            }
            return Some(input);
        }

        if let Some(intermediate) = self.builder.intermediate_feed(feed) {
            if intermediate.suffix.is_empty() {
                return self.lower_inner(
                    intermediate.feed,
                    anchor,
                    inner_collection,
                    strict_spine,
                    depth + 1,
                );
            }
            return self.builder.scalar_node_at_anchor(feed, anchor);
        }

        let Some(&idx) = self.builder.fn_by_output.get(&feed) else {
            return self.builder.scalar_node_at_anchor(feed, anchor);
        };

        if let Some((nodes_feed, pred_feed, inverted)) =
            is_singleton_scalar_filter(self.builder, idx, feed)
        {
            let val = self.lower_inner(
                nodes_feed,
                anchor,
                inner_collection,
                strict_spine,
                depth + 1,
            )?;
            let cond =
                self.lower_inner(pred_feed, anchor, inner_collection, strict_spine, depth + 1)?;
            if strict_spine {
                self.inline_filter_guards.push((cond, inverted));
            }
            let absent = self.builder.const_null();
            return Some(self.builder.alloc(Node::If {
                condition: cond,
                then: if inverted { absent } else { val },
                else_: if inverted { val } else { absent },
            }));
        }

        // Delegate plain subtrees with no extended dependencies directly to
        // `scalar_node_at_anchor` so aggregates, input parameters, and cached
        // scalar expressions retain exact ordinary lowering.
        if inner_collection.is_none()
            && !uses_extended_exception_lowering(self.builder, &[feed], self.lowered_gates)
        {
            return self
                .builder
                .scalar_node_at_anchor(feed, anchor)
                .filter(|id| !matches!(self.builder.graph.nodes.get(id), Some(Node::Unconnected)));
        }

        self.lower_fn_component(idx, feed, anchor, inner_collection, strict_spine, depth)
    }

    fn lower_first_matching(
        &mut self,
        source_collection: &SourcePath,
        inverted: bool,
        predicate_feed: u32,
        rel_path: &[String],
        anchor: &[String],
        depth: usize,
    ) -> Option<NodeId> {
        self.builder.note_framed_prefixes(source_collection);
        let collection = self.builder.context_path(source_collection);
        if !inverted
            && let Some((key_rel, matches_feed)) =
                self.try_equality_lookup_parts(source_collection, predicate_feed)
        {
            let matches = self.lower_inner(matches_feed, anchor, None, false, depth + 1)?;
            return Some(self.builder.alloc(Node::Lookup {
                collection,
                key: key_rel,
                matches,
                value: rel_path.to_vec(),
            }));
        }
        let inserted = !collection.is_empty() && self.builder.framed.insert(collection.clone());
        let pred_res = self.lower_inner(
            predicate_feed,
            anchor,
            Some((source_collection, &collection)),
            false,
            depth + 1,
        );
        if inserted {
            self.builder.framed.remove(&collection);
        }
        let mut predicate = pred_res?;
        if inverted {
            predicate = self.builder.alloc(Node::Call {
                function: "not".into(),
                args: vec![predicate],
            });
        }
        let value = self.builder.alloc(Node::SourceField {
            path: rel_path.to_vec(),
            frame: Some(collection.clone()),
        });
        Some(self.builder.alloc(Node::CollectionFind {
            collection,
            predicate,
            value,
        }))
    }

    fn try_equality_lookup_parts(
        &self,
        source_collection: &SourcePath,
        predicate_feed: u32,
    ) -> Option<(Vec<String>, u32)> {
        let &eq_idx = self.builder.fn_by_output.get(&predicate_feed)?;
        let eq = self.builder.fn_components.get(eq_idx)?;
        if eq.library != "core" || eq.kind != 5 || eq.name != "equal" {
            return None;
        }
        let left = self.builder.input_feed(eq_idx, 0)?;
        let right = self.builder.input_feed(eq_idx, 1)?;
        let source = self.builder.sources.get(source_collection.source)?;
        let matching_side = |feed: u32| {
            let path = self.builder.source_abs_path(feed)?;
            if path.source != source_collection.source {
                return None;
            }
            let key_col = split_at_innermost_repeating(&source.schema, &path.path).0;
            let rel = path.path.strip_prefix(source_collection.path.as_slice())?;
            (key_col == source_collection.path
                && !rel.is_empty()
                && schema_node_at(&source.schema, &path.path)
                    .is_some_and(|node| !node.repeating && node.is_scalar()))
            .then(|| rel.to_vec())
        };
        match (matching_side(left), matching_side(right)) {
            (Some(key), None) if !self.depends_on_collection(right, source_collection) => {
                Some((key, right))
            }
            (None, Some(key)) if !self.depends_on_collection(left, source_collection) => {
                Some((key, left))
            }
            _ => None,
        }
    }

    fn depends_on_collection(&self, root_feed: u32, target: &SourcePath) -> bool {
        let mut pending = vec![root_feed];
        let mut visited = BTreeSet::new();
        while let Some(feed) = pending.pop() {
            if visited.len() >= MAX_WALK || !visited.insert(feed) {
                continue;
            }
            if let Some(sp) = self.builder.source_abs_path(feed) {
                if sp.source == target.source && sp.path.starts_with(&target.path) {
                    return true;
                }
                continue;
            }
            if let Some(intermediate) = self.builder.intermediate_feed(feed) {
                pending.push(intermediate.feed);
                continue;
            }
            if let Some(&idx) = self.builder.fn_by_output.get(&feed) {
                for input in self.builder.fn_components[idx].inputs.iter().flatten() {
                    if let Some(&upstream) = self.builder.edge_from.get(input) {
                        pending.push(upstream);
                    }
                }
            }
        }
        false
    }

    fn lower_fn_component(
        &mut self,
        idx: usize,
        feed: u32,
        anchor: &[String],
        inner_collection: Option<(&SourcePath, &[String])>,
        strict_spine: bool,
        depth: usize,
    ) -> Option<NodeId> {
        let fc = &self.builder.fn_components[idx];
        let name = fc.name.clone();
        let library = fc.library.clone();
        let kind = fc.kind;
        let inputs = fc.inputs.clone();
        let constant = fc.constant.clone();
        let valuemap = fc.valuemap.clone();
        let lang_positive = is_lang_positive(fc);
        let input_param = is_input(fc);
        let unsupported_control = is_filter(fc)
            || is_sequence_window(fc)
            || is_sort(fc)
            || is_distinct_values(fc)
            || is_db_where(fc)
            || is_sequence_producer(fc)
            || is_group_into_blocks(fc)
            || is_group_starting_with(fc)
            || is_group_adjacent(fc)
            || is_group_ending_with(fc)
            || (library == "core" && kind == 5 && name == "group-by");
        let mapped_name = map_component_name(fc).map(str::to_string);

        match (name.as_str(), kind) {
            ("constant", _) => {
                let (value, datatype) = constant.unwrap_or_default();
                Some(self.builder.alloc(Node::Const {
                    value: parse_constant(&value, &datatype),
                }))
            }
            ("mfd-filepath", _) => Some(self.builder.alloc(Node::RuntimeValue {
                value: RuntimeValue::MappingFilePath,
            })),
            ("main-mfd-filepath", _) => Some(self.builder.alloc(Node::RuntimeValue {
                value: RuntimeValue::MainMappingFilePath,
            })),
            ("now", _) => Some(self.builder.alloc(Node::RuntimeValue {
                value: RuntimeValue::CurrentDateTime,
            })),
            ("current-dateTime", 5) if library == "xpath2" => {
                Some(self.builder.alloc(Node::RuntimeValue {
                    value: RuntimeValue::CurrentDateTime,
                }))
            }
            ("set-empty", _) => Some(self.builder.alloc(Node::Const { value: Value::Null })),
            ("set-xsi-nil", _) => Some(self.builder.alloc(Node::Const {
                value: Value::xml_nil(),
            })),
            ("if-else", 4) => {
                let mut input_ids = Vec::with_capacity(inputs.len());
                for pin in &inputs {
                    let node = match pin.and_then(|k| self.builder.edge_from.get(&k).copied()) {
                        Some(upstream) => Some(self.lower_inner(
                            upstream,
                            anchor,
                            inner_collection,
                            false,
                            depth + 1,
                        )?),
                        None => None,
                    };
                    input_ids.push(node);
                }
                let node = build_if_else(self.builder, &input_ids);
                Some(self.builder.alloc(node))
            }
            ("value-map", 23) => {
                let value_map = valuemap.unwrap_or_default();
                let input = match inputs
                    .first()
                    .copied()
                    .flatten()
                    .and_then(|k| self.builder.edge_from.get(&k).copied())
                {
                    Some(upstream) => {
                        self.lower_inner(upstream, anchor, inner_collection, false, depth + 1)?
                    }
                    None => self.builder.const_null(),
                };
                let map = Node::ValueMap {
                    input,
                    input_type: value_map.input_type,
                    table: value_map.table,
                    default: value_map.default,
                };
                if value_map.pass_through_input {
                    let map_id = self.builder.alloc(map);
                    Some(self.builder.alloc(Node::Call {
                        function: "substitute_missing".into(),
                        args: vec![map_id, input],
                    }))
                } else {
                    Some(self.builder.alloc(map))
                }
            }
            ("not-exists", 5) if library == "core" => {
                let input = match inputs
                    .first()
                    .copied()
                    .flatten()
                    .and_then(|k| self.builder.edge_from.get(&k).copied())
                {
                    Some(upstream) => {
                        self.lower_inner(upstream, anchor, inner_collection, false, depth + 1)?
                    }
                    None => self.builder.const_null(),
                };
                let exists = self.builder.alloc(Node::Call {
                    function: "exists".into(),
                    args: vec![input],
                });
                Some(self.builder.alloc(Node::Call {
                    function: "not".into(),
                    args: vec![exists],
                }))
            }
            _ if lang_positive => {
                let input = match inputs
                    .first()
                    .copied()
                    .flatten()
                    .and_then(|k| self.builder.edge_from.get(&k).copied())
                {
                    Some(upstream) => self.lower_inner(
                        upstream,
                        anchor,
                        inner_collection,
                        strict_spine,
                        depth + 1,
                    )?,
                    None => self.builder.const_null(),
                };
                let zero = self.builder.alloc(Node::Const {
                    value: Value::Int(0),
                });
                let number = self.builder.alloc(Node::Call {
                    function: "add".into(),
                    args: vec![input, zero],
                });
                Some(self.builder.alloc(Node::Call {
                    function: "greater_than".into(),
                    args: vec![number, zero],
                }))
            }
            _ if input_param || (kind == 5 && aggregate_op(&name).is_some()) => {
                self.builder.scalar_node_at_anchor(feed, anchor)
            }
            _ => {
                if unsupported_control || kind != 5 {
                    return None;
                }
                let function = match mapped_name {
                    Some(mapped) => mapped,
                    None => {
                        if matches!(name.as_str(), "random" | "format_guid_string") {
                            return None;
                        }
                        name
                    }
                };
                let child_strict = strict_spine && is_strict_empty_propagating(&function);
                let mut input_ids = Vec::with_capacity(inputs.len());
                for pin in &inputs {
                    let node = match pin.and_then(|k| self.builder.edge_from.get(&k).copied()) {
                        Some(upstream) => Some(self.lower_inner(
                            upstream,
                            anchor,
                            inner_collection,
                            child_strict,
                            depth + 1,
                        )?),
                        None => None,
                    };
                    input_ids.push(node);
                }
                if let Some(definition) = functions::builtin(&function)
                    && (0..definition.arity.minimum())
                        .any(|pos| input_ids.get(pos).copied().flatten().is_none())
                {
                    return None;
                }
                let arity = input_ids.iter().rposition(Option::is_some).map_or(
                    usize::from(!matches!(function.as_str(), "create_guid" | "random")),
                    |last| last + 1,
                );
                let args = (0..arity)
                    .map(|i| {
                        input_ids.get(i).copied().flatten().unwrap_or_else(|| {
                            if function == "format_number" && i == 2 {
                                self.builder.alloc(Node::Const {
                                    value: Value::String(".".into()),
                                })
                            } else {
                                self.builder.const_null()
                            }
                        })
                    })
                    .collect();
                Some(self.builder.alloc(Node::Call { function, args }))
            }
        }
    }
}

fn is_strict_empty_propagating(function: &str) -> bool {
    !matches!(
        function,
        "substitute_missing" | "substitute_missing_with_xsi_nil" | "exists" | "or" | "is_xml_nil"
    )
}

fn build_if_else(builder: &mut GraphBuilder<'_>, inputs: &[Option<NodeId>]) -> Node {
    let paired_len = inputs.len() - inputs.len() % 2;
    if paired_len < 2 {
        return Node::Const { value: Value::Null };
    }
    let input_or_null = |builder: &mut GraphBuilder<'_>, index: usize| {
        inputs
            .get(index)
            .copied()
            .flatten()
            .unwrap_or_else(|| builder.const_null())
    };
    let mut otherwise = if inputs.len() % 2 == 1 {
        input_or_null(builder, inputs.len() - 1)
    } else {
        builder.const_null()
    };
    for condition in (2..paired_len).step_by(2).rev() {
        let then = input_or_null(builder, condition + 1);
        let condition = input_or_null(builder, condition);
        otherwise = builder.alloc(Node::If {
            condition,
            then,
            else_: otherwise,
        });
    }
    Node::If {
        condition: input_or_null(builder, 0),
        then: input_or_null(builder, 1),
        else_: otherwise,
    }
}
