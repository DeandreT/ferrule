//! Enclosing-frame singular scalar presence drivers for repeating EDI target groups.
//!
//! In MapForce, wiring a singular enclosing-frame scalar expression (for example
//! a document header/filename `concat`, an `if-else`, or an inline nullable
//! pass-through scalar UDF) into a repeating EDI envelope, message, or segment
//! group emits one group occurrence when the scalar expression produces a value
//! and zero occurrences when it produces an empty sequence (`Null`).
//!
//! Every proof runs read-only before trial materialization against a cloned
//! [`GraphBuilder`], committing only when the lowered graph introduces no new
//! warnings and every reachable node stays within the active enclosing frame.

use std::collections::BTreeSet;

use ir::{SchemaKind, SchemaNode, Value};
use mapping::{IterationOutput, Node, NodeId, ScopeIteration};

use super::branch_owners;
use super::implicit_branches::{controlled_input, unique_producer};
use super::literal_constant_value;
use crate::import::function::{
    FnComponent, aggregate_op, is_db_where, is_distinct_values, is_filter, is_group_adjacent,
    is_group_ending_with, is_group_into_blocks, is_group_starting_with, is_input,
    is_sequence_producer, is_sequence_window, is_sort, produces_scalar,
};
use crate::import::graph::GraphBuilder;
use crate::import::iteration::{IterationFeed, split_at_innermost_repeating};
use crate::import::schema::{ComponentFormat, SchemaComponent, schema_node_at};
use crate::import::scope::ScopeBuilder;
use crate::import::source::SourcePath;

const MAX_DEPTH: usize = 32;
const MAX_VISITS: usize = 256;

#[allow(clippy::too_many_arguments)]
pub(super) fn can_lower(
    target: &SchemaComponent,
    target_path: &[String],
    target_port: Option<u32>,
    raw_feed: u32,
    resolved_feed: &IterationFeed,
    has_inherited_filter: bool,
    enclosing_anchor: &[String],
    builder: &GraphBuilder<'_>,
) -> bool {
    target.format == ComponentFormat::Edi
        && !target.has_target_node_controls
        && !has_inherited_filter
        && schema_node_at(&target.schema, target_path)
            .is_some_and(|node| node.repeating && matches!(node.kind, SchemaKind::Group { .. }))
        && supported_feed_controls(raw_feed, resolved_feed)
        && unique_driver_port(target, target_path, target_port, raw_feed, builder)
        && SingularScalarWalk::prove_root(raw_feed, enclosing_anchor, builder)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn try_lower(
    target: &SchemaComponent,
    target_path: &[String],
    target_port: Option<u32>,
    raw_feed: u32,
    resolved_feed: &IterationFeed,
    has_inherited_filter: bool,
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
) -> bool {
    let enclosing_anchor = scopes.enclosing_anchor(target_path);
    if can_lower(
        target,
        target_path,
        target_port,
        raw_feed,
        resolved_feed,
        has_inherited_filter,
        &enclosing_anchor,
        builder,
    ) {
        let mut candidate_graph = builder.clone();
        if let Some(condition) =
            build_presence_condition(raw_feed, &enclosing_anchor, &mut candidate_graph)
            && candidate_graph.warnings == builder.warnings
        {
            *builder = candidate_graph;
            let scope = scopes.ensure_scope(target_path);
            scope.iteration = ScopeIteration::OptionalPresence { condition };
            scope.iteration_output = IterationOutput::Repeated;
            return true;
        }
    }
    try_lower_extended_presence(
        target,
        target_path,
        target_port,
        raw_feed,
        has_inherited_filter,
        &enclosing_anchor,
        builder,
        scopes,
    )
}

/// Returns true when `target` is an EDI component whose declared clones at
/// `path` are driven by enclosing-frame conditional/filtered scalar presence
/// drivers rather than the XML-target `conditional_group_driver` contract.
pub(super) fn is_edi_clone_presence_target(
    target: &SchemaComponent,
    path: &[String],
    feeds: &[u32],
    builder: &GraphBuilder<'_>,
) -> bool {
    target.format == ComponentFormat::Edi
        && !target.has_target_node_controls
        && schema_node_at(&target.schema, path)
            .is_some_and(|node| node.repeating && matches!(node.kind, SchemaKind::Group { .. }))
        && feeds
            .iter()
            .all(|&feed| !is_repeating_structural_feed(feed, builder))
}

#[allow(clippy::too_many_arguments)]
fn try_lower_extended_presence(
    target: &SchemaComponent,
    target_path: &[String],
    target_port: Option<u32>,
    raw_feed: u32,
    has_inherited_filter: bool,
    enclosing_anchor: &[String],
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
) -> bool {
    if target.format != ComponentFormat::Edi
        || target.has_target_node_controls
        || has_inherited_filter
        || !schema_node_at(&target.schema, target_path)
            .is_some_and(|node| node.repeating && matches!(node.kind, SchemaKind::Group { .. }))
        || !unique_driver_port(target, target_path, target_port, raw_feed, builder)
    {
        return false;
    }

    let mut candidate = builder.clone();
    let condition = if let Some(&idx) = candidate.fn_by_output.get(&raw_feed)
        && is_filter(&candidate.fn_components[idx])
    {
        let Some(branch) = candidate.fn_components[idx]
            .output_pins
            .iter()
            .take(2)
            .position(|pin| *pin == Some(raw_feed))
        else {
            return false;
        };
        let Some(nodes_feed) = candidate.input_feed(idx, 0) else {
            return false;
        };
        let Some(raw_pred_feed) = candidate.input_feed(idx, 1) else {
            return false;
        };
        if is_repeating_structural_feed(nodes_feed, &candidate) {
            return false;
        }
        let (pred_feed, pred_inv) =
            crate::import::json_variable::scalar_lowering::true_filter_gate(
                &candidate,
                raw_pred_feed,
            )
            .unwrap_or((raw_pred_feed, false));
        let Some(pred) = candidate.scalar_node_at_anchor(pred_feed, enclosing_anchor) else {
            return false;
        };
        if !valid_extended_enclosing_scalar_graph(pred, enclosing_anchor, &candidate) {
            return false;
        }
        let mut safe_pred =
            crate::import::json_variable::scalar_lowering::safe_bool_node(&mut candidate, pred);
        if pred_inv != (branch == 1) {
            safe_pred = candidate.alloc(Node::Call {
                function: "not".into(),
                args: vec![safe_pred],
            });
        }
        if literal_constant_value(nodes_feed, &candidate)
            .is_some_and(|val| !matches!(val, Value::Null))
        {
            safe_pred
        } else {
            let Some(val) = candidate.scalar_node_at_anchor(nodes_feed, enclosing_anchor) else {
                return false;
            };
            if !valid_extended_enclosing_scalar_graph(val, enclosing_anchor, &candidate) {
                return false;
            }
            let val_exists = candidate.alloc(Node::Call {
                function: "exists".into(),
                args: vec![val],
            });
            let no = candidate.alloc(Node::Const {
                value: Value::Bool(false),
            });
            candidate.alloc(Node::If {
                condition: val_exists,
                then: safe_pred,
                else_: no,
            })
        }
    } else {
        if is_repeating_structural_feed(raw_feed, &candidate) {
            return false;
        }
        // Only admit true-gated conditional or single-first scalar drivers here
        // so plain `core:exists` conditionals and other unsupported feeds keep
        // their existing refusal behavior.
        let is_admitted_extended = candidate
            .fn_by_output
            .get(&raw_feed)
            .and_then(|&idx| {
                let fc = candidate.fn_components.get(idx)?;
                let true_gated_if_else = fc.library == "core"
                    && fc.kind == 4
                    && fc.name == "if-else"
                    && candidate.input_feed(idx, 0).is_some_and(|cond| {
                        crate::import::json_variable::scalar_lowering::true_filter_gate(
                            &candidate, cond,
                        )
                        .is_some()
                    });
                Some(
                    true_gated_if_else
                        || crate::import::first_presence::is_single_first_window_component(
                            &candidate, idx,
                        ),
                )
            })
            .unwrap_or(false);
        if !is_admitted_extended {
            return false;
        }
        let Some(val) = candidate.scalar_node_at_anchor(raw_feed, enclosing_anchor) else {
            return false;
        };
        if !valid_extended_enclosing_scalar_graph(val, enclosing_anchor, &candidate) {
            return false;
        }
        candidate.alloc(Node::Call {
            function: "exists".into(),
            args: vec![val],
        })
    };

    if candidate.warnings != builder.warnings {
        return false;
    }
    *builder = candidate;
    let scope = scopes.ensure_scope(target_path);
    scope.iteration = ScopeIteration::OptionalPresence { condition };
    scope.iteration_output = IterationOutput::Repeated;
    true
}

fn is_repeating_structural_feed(feed: u32, builder: &GraphBuilder<'_>) -> bool {
    if let Some(sp) = builder.source_abs_path(feed) {
        return builder
            .schema_node(&sp)
            .is_none_or(|node| node.repeating || !node.is_scalar());
    }
    if let Some(intermediate) = builder.intermediate_feed(feed) {
        if intermediate.control.is_some() {
            return true;
        }
        return is_repeating_structural_feed(intermediate.feed, builder);
    }
    if let Some(&idx) = builder.fn_by_output.get(&feed) {
        let fc = &builder.fn_components[idx];
        if crate::import::first_presence::is_single_first_window_component(builder, idx) {
            return false;
        }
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

pub(super) fn valid_extended_enclosing_scalar_graph(
    root: NodeId,
    enclosing_anchor: &[String],
    builder: &GraphBuilder<'_>,
) -> bool {
    let mut visiting = BTreeSet::new();
    let mut validated = BTreeSet::new();
    let mut remaining = MAX_VISITS * 4;
    valid_extended_enclosing_scalar_node(
        root,
        enclosing_anchor,
        builder,
        &mut visiting,
        &mut validated,
        &mut remaining,
    )
}

fn valid_extended_enclosing_scalar_node(
    node_id: NodeId,
    enclosing_anchor: &[String],
    builder: &GraphBuilder<'_>,
    visiting: &mut BTreeSet<NodeId>,
    validated: &mut BTreeSet<NodeId>,
    remaining: &mut usize,
) -> bool {
    if validated.contains(&node_id) {
        return true;
    }
    if visiting.len() >= MAX_DEPTH || *remaining == 0 || !visiting.insert(node_id) {
        return false;
    }
    *remaining -= 1;
    let valid = match builder.graph.nodes.get(&node_id) {
        Some(Node::Const { .. } | Node::RuntimeParameter { .. } | Node::RuntimeValue { .. }) => {
            true
        }
        Some(Node::RuntimeParameterDefault { default, .. }) => {
            valid_extended_enclosing_scalar_node(
                *default,
                enclosing_anchor,
                builder,
                visiting,
                validated,
                remaining,
            )
        }
        Some(Node::SourceField { path, frame }) => {
            !path.is_empty()
                && source_field_valid_in_anchor(path, frame.as_deref(), enclosing_anchor, builder)
        }
        Some(Node::Position { .. }) => !enclosing_anchor.is_empty(),
        Some(Node::Call { function, args }) => {
            !matches!(function.as_str(), "random" | "create_guid" | "concat")
                && !function.starts_with("unsupported:")
                && !function.starts_with("json_parse_")
                && !function.starts_with("flextext_")
                && !function.starts_with("json_serialize")
                && !function.starts_with("xml_serialize")
                && args.iter().all(|arg| {
                    valid_extended_enclosing_scalar_node(
                        *arg,
                        enclosing_anchor,
                        builder,
                        visiting,
                        validated,
                        remaining,
                    )
                })
        }
        Some(Node::If {
            condition,
            then,
            else_,
        }) => [*condition, *then, *else_].into_iter().all(|child| {
            valid_extended_enclosing_scalar_node(
                child,
                enclosing_anchor,
                builder,
                visiting,
                validated,
                remaining,
            )
        }),
        Some(Node::ValueMap { input, .. }) => valid_extended_enclosing_scalar_node(
            *input,
            enclosing_anchor,
            builder,
            visiting,
            validated,
            remaining,
        ),
        Some(Node::Lookup { matches, .. }) => valid_extended_enclosing_scalar_node(
            *matches,
            enclosing_anchor,
            builder,
            visiting,
            validated,
            remaining,
        ),
        Some(Node::CollectionFind { .. }) => true,
        Some(Node::Aggregate { arg, .. }) => arg.is_none_or(|arg| {
            valid_extended_enclosing_scalar_node(
                arg,
                enclosing_anchor,
                builder,
                visiting,
                validated,
                remaining,
            )
        }),
        Some(Node::SequenceAggregate { sequence, arg, .. }) => {
            sequence.inputs().into_iter().all(|input| {
                valid_extended_enclosing_scalar_node(
                    input,
                    enclosing_anchor,
                    builder,
                    visiting,
                    validated,
                    remaining,
                )
            }) && arg.is_none_or(|arg| {
                valid_extended_enclosing_scalar_node(
                    arg,
                    enclosing_anchor,
                    builder,
                    visiting,
                    validated,
                    remaining,
                )
            })
        }
        _ => false,
    };
    visiting.remove(&node_id);
    if valid {
        validated.insert(node_id);
    }
    valid
}

/// Returns the sole declared clone marker at `path` when `path` declares two or
/// more clones, `input` drives one of them, every other declared clone at `path`
/// is completely unconnected, and no descendant clones or ambiguous/controlled
/// inputs exist under `path`.
pub(super) fn sole_connected_declared_clone(
    target: &SchemaComponent,
    path: &[String],
    input: u32,
    builder: &GraphBuilder<'_>,
) -> Option<u32> {
    if target.has_target_node_controls
        || target.ports.get(&input).map(Vec::as_slice) != Some(path)
        || !builder.edge_from.contains_key(&input)
    {
        return None;
    }
    let mut markers = Vec::new();
    for (marker, branch_path) in &target.input_branch_paths {
        if branch_path.as_slice() == path {
            markers.push(*marker);
        } else if branch_path.len() > path.len() && branch_path.starts_with(path) {
            return None;
        }
    }
    if markers.len() < 2 {
        return None;
    }
    let own_marker = unique_marker_in(target, input, &markers)?;
    for (port, port_path) in &target.ports {
        if !port_path.starts_with(path) || !builder.edge_from.contains_key(port) {
            continue;
        }
        if !target.unambiguous_declared_input(*port)
            || target.ambiguous_branch_inputs.contains(port)
            || target.ambiguous_input_affects(*port, path)
            || controlled_input(target, *port, builder)
            || unique_marker_in(target, *port, &markers) != Some(own_marker)
        {
            return None;
        }
    }
    Some(own_marker)
}

fn unique_marker_in(target: &SchemaComponent, input: u32, markers: &[u32]) -> Option<u32> {
    let mut owned = target
        .input_ancestors
        .get(&input)?
        .iter()
        .filter(|ancestor| markers.contains(ancestor));
    let marker = *owned.next()?;
    owned.next().is_none().then_some(marker)
}

fn supported_feed_controls(raw_feed: u32, feed: &IterationFeed) -> bool {
    let no_sequence_controls = feed.computed_source.is_none()
        && feed.sequence_component.is_none()
        && feed.db_where_component.is_none()
        && feed.source_suffix.is_empty()
        && !feed.has_key_grouping
        && !feed.has_start_grouping
        && !feed.has_adjacent_grouping
        && !feed.has_end_grouping
        && !feed.has_block_grouping
        && feed.distinct_key.is_none()
        && !feed.has_sort
        && !feed.has_windows()
        && feed.order_issue.is_none()
        && !feed.projects_whole_group
        && feed.projections.is_empty()
        && !feed.filter_inverted;
    if !no_sequence_controls {
        return false;
    }
    let plain = !feed.has_filter
        && feed.filter_expr.is_none()
        && feed.udf_filters.is_empty()
        && feed.source_key == raw_feed;
    let inline_udf_pass_through =
        feed.has_filter && feed.filter_expr.is_none() && feed.udf_filters.as_slice() == [raw_feed];
    plain || inline_udf_pass_through
}

fn unique_driver_port(
    target: &SchemaComponent,
    target_path: &[String],
    target_port: Option<u32>,
    raw_feed: u32,
    builder: &GraphBuilder<'_>,
) -> bool {
    let Some(port) = target_port else {
        return false;
    };
    let branch = (!target.input_keys.contains(&port)).then_some(port);
    if let Some(marker) = branch
        && branch_owners::lineage(target, marker).is_none()
    {
        return false;
    }
    let mut candidates = target.ports.iter().filter(|(key, path)| {
        target.input_keys.contains(key)
            && path.as_slice() == target_path
            && builder.edge_from.contains_key(key)
            && branch.is_none_or(|marker| {
                target
                    .input_ancestors
                    .get(key)
                    .is_some_and(|ancestors| ancestors.contains(&marker))
            })
    });
    let Some((&key, _)) = candidates.next() else {
        return false;
    };
    candidates.next().is_none()
        && (branch.is_some() || port == key)
        && builder.edge_from.get(&key) == Some(&raw_feed)
        && target.unambiguous_declared_input(key)
        && !target.ambiguous_branch_inputs.contains(&key)
        && !target.ambiguous_input_affects(key, target_path)
        && !controlled_input(target, key, builder)
}

struct SingularScalarWalk<'w, 'a> {
    builder: &'w GraphBuilder<'a>,
    enclosing_anchor: &'w [String],
    active: BTreeSet<u32>,
    visited: usize,
}

impl<'w, 'a> SingularScalarWalk<'w, 'a> {
    fn prove_root(
        raw_feed: u32,
        enclosing_anchor: &'w [String],
        builder: &'w GraphBuilder<'a>,
    ) -> bool {
        let mut walk = Self {
            builder,
            enclosing_anchor,
            active: BTreeSet::new(),
            visited: 0,
        };
        walk.prove(raw_feed, 0)
    }

    fn prove(&mut self, key: u32, depth: usize) -> bool {
        self.visited += 1;
        if depth > MAX_DEPTH || self.visited > MAX_VISITS || !self.active.insert(key) {
            return false;
        }
        let ok = self.prove_inner(key, depth);
        self.active.remove(&key);
        ok
    }

    fn prove_inner(&mut self, key: u32, depth: usize) -> bool {
        if !unique_producer(key, self.builder) {
            return false;
        }
        if let Some(source_path) = self.builder.source_abs_path(key) {
            return self.prove_source_scalar(key, &source_path);
        }
        if let Some(&(call_idx, _)) = self.builder.udf_by_output.get(&key) {
            return self.prove_udf_call(key, call_idx, depth);
        }
        let Some(&fn_idx) = self.builder.fn_by_output.get(&key) else {
            return false;
        };
        let component = &self.builder.fn_components[fn_idx];
        if !component.raw_single_output_valid
            || component.output_pins.as_slice() != [Some(key)]
            || component.outputs.as_slice() != [key]
        {
            return false;
        }
        if component.library == "core" && component.name == "constant" && component.kind == 2 {
            return component.bounded_scalar_pins_valid
                && literal_constant_value(key, self.builder).is_some();
        }
        if is_input(component) {
            return self.prove_input_parameter(component, depth);
        }
        if !is_plain_edi_scalar_fn(component) {
            return false;
        }
        if component.library == "core" && component.name == "if-else" && component.kind == 4 {
            return self.prove_conditional(component, depth);
        }
        if component.library == "core" && component.name == "concat" && component.kind == 5 {
            if component.inputs.is_empty() {
                return false;
            }
            return component.inputs.iter().all(|pin| {
                pin.and_then(|input| self.builder.edge_from.get(&input).copied())
                    .is_some_and(|upstream| self.prove(upstream, depth + 1))
            });
        }
        // Any keyed input pin on a plain scalar function must be connected and proved.
        component.inputs.iter().flatten().all(|input| {
            self.builder
                .edge_from
                .get(input)
                .copied()
                .is_some_and(|upstream| self.prove(upstream, depth + 1))
        })
    }

    fn prove_source_scalar(&self, key: u32, source_path: &SourcePath) -> bool {
        let Some(source) = self.builder.sources.get(source_path.source) else {
            return false;
        };
        if !source.unambiguous_declared_output(key) || self.builder.has_source_node_functions(key) {
            return false;
        }
        let Some(leaf) = schema_node_at(&source.schema, &source_path.path) else {
            return false;
        };
        if !leaf.is_scalar() || leaf.repeating {
            return false;
        }
        let (collection, _) = split_at_innermost_repeating(&source.schema, &source_path.path);
        let externally_repeated = source_is_externally_repeated(source);
        if collection.is_empty() && !externally_repeated {
            // Singleton document-level scalar: at most one value in every enclosing frame.
        } else {
            let collection_ctx = self.builder.context_path(&SourcePath {
                source: source_path.source,
                path: collection.clone(),
            });
            if collection_ctx.is_empty()
                || !self.enclosing_anchor.starts_with(&collection_ctx)
                || !self.builder.framed.contains(&collection_ctx)
            {
                return false;
            }
        }
        (collection.len() + 1..=source_path.path.len()).all(|length| {
            schema_node_at(&source.schema, &source_path.path[..length]).is_some_and(|node| {
                !node.repeating
                    && node.dynamic_fields().is_none()
                    && node.alternatives().is_empty()
                    && !node.json_any
            })
        })
    }

    fn prove_udf_call(&mut self, key: u32, call_idx: usize, depth: usize) -> bool {
        let Some(call) = self.builder.udf_calls.get(call_idx) else {
            return false;
        };
        if call.structured_input_pins().next().is_some() || self.builder.is_structured_recipe(key) {
            return false;
        }
        call.scalar_input_pins().all(|pin| {
            self.builder
                .edge_from
                .get(&pin)
                .copied()
                .is_none_or(|upstream| self.prove(upstream, depth + 1))
        })
    }

    fn prove_input_parameter(&mut self, component: &FnComponent, depth: usize) -> bool {
        if component.inputs.len() > 1 {
            return false;
        }
        let connected = component
            .inputs
            .first()
            .copied()
            .flatten()
            .and_then(|input| self.builder.edge_from.get(&input).copied());
        match (connected, &component.input_parameter_name) {
            (Some(upstream), _) => self.prove(upstream, depth + 1),
            (None, Some(parameter)) => !parameter.optional,
            (None, None) => false,
        }
    }

    fn prove_conditional(&mut self, component: &FnComponent, depth: usize) -> bool {
        let [condition, then_pin, else_pin] = component.inputs.as_slice() else {
            return false;
        };
        let Some(condition_feed) =
            condition.and_then(|input| self.builder.edge_from.get(&input).copied())
        else {
            return false;
        };
        if !self.prove(condition_feed, depth + 1) {
            return false;
        }
        let then_feed = then_pin.and_then(|input| self.builder.edge_from.get(&input).copied());
        let else_feed = else_pin.and_then(|input| self.builder.edge_from.get(&input).copied());
        if then_feed.is_none() && else_feed.is_none() {
            return false;
        }
        then_feed.is_none_or(|feed| self.prove(feed, depth + 1))
            && else_feed.is_none_or(|feed| self.prove(feed, depth + 1))
    }
}

fn source_is_externally_repeated(source: &SchemaComponent) -> bool {
    source.schema.repeating
        || source.options.local_xml_file_set
        || matches!(source.format, ComponentFormat::Csv | ComponentFormat::Db)
        || (source.format == ComponentFormat::Xlsx
            && source.options.xlsx_composite.is_none()
            && source.options.xlsx_worksheet_set.is_none())
}

fn is_plain_edi_scalar_fn(component: &FnComponent) -> bool {
    produces_scalar(component)
        && aggregate_op(&component.name).is_none()
        && !is_filter(component)
        && !is_db_where(component)
        && !is_sort(component)
        && !is_sequence_window(component)
        && !is_group_into_blocks(component)
        && !is_group_starting_with(component)
        && !is_group_adjacent(component)
        && !is_group_ending_with(component)
        && !is_distinct_values(component)
        && !is_sequence_producer(component)
        && !matches!(
            component.name.as_str(),
            "exists" | "not-exists" | "position" | "auto-number" | "random" | "create-guid"
        )
}

/// Builds a Boolean presence condition preserving MapForce empty-sequence
/// propagation for `core:concat` (whose Ferrule builtin treats `Null` as `""`)
/// and lazy `Null` presence for all other singular scalar expressions.
fn build_presence_condition(
    raw_feed: u32,
    enclosing_anchor: &[String],
    builder: &mut GraphBuilder<'_>,
) -> Option<NodeId> {
    let mut terms = Vec::new();
    collect_presence_terms(
        raw_feed,
        enclosing_anchor,
        builder,
        &mut BTreeSet::new(),
        0,
        &mut terms,
    )?;
    let mut iter = terms.into_iter();
    let Some(first) = iter.next() else {
        return Some(builder.alloc(Node::Const {
            value: Value::Bool(true),
        }));
    };
    Some(iter.fold(first, |acc, term| {
        builder.alloc(Node::Call {
            function: "and".into(),
            args: vec![acc, term],
        })
    }))
}

fn collect_presence_terms(
    feed: u32,
    enclosing_anchor: &[String],
    builder: &mut GraphBuilder<'_>,
    active: &mut BTreeSet<u32>,
    depth: usize,
    terms: &mut Vec<NodeId>,
) -> Option<()> {
    if depth > MAX_DEPTH || !active.insert(feed) {
        return None;
    }
    let is_concat = builder.fn_by_output.get(&feed).is_some_and(|index| {
        let component = &builder.fn_components[*index];
        component.library == "core" && component.name == "concat" && component.kind == 5
    });
    if is_concat {
        let inputs: Vec<Option<u32>> = builder.fn_components[builder.fn_by_output[&feed]]
            .inputs
            .clone();
        for pin in inputs {
            let upstream = *builder.edge_from.get(&pin?)?;
            if literal_constant_value(upstream, builder).is_some() {
                continue;
            }
            collect_presence_terms(
                upstream,
                enclosing_anchor,
                builder,
                active,
                depth + 1,
                terms,
            )?;
        }
    } else if literal_constant_value(feed, builder).is_none() {
        let node = builder.scalar_node_at_anchor(feed, enclosing_anchor)?;
        if !valid_enclosing_scalar_graph(node, enclosing_anchor, builder) {
            active.remove(&feed);
            return None;
        }
        let exists = builder.alloc(Node::Call {
            function: "exists".into(),
            args: vec![node],
        });
        terms.push(exists);
    }
    active.remove(&feed);
    Some(())
}

fn valid_enclosing_scalar_graph(
    root: NodeId,
    enclosing_anchor: &[String],
    builder: &GraphBuilder<'_>,
) -> bool {
    let mut visiting = BTreeSet::new();
    let mut remaining = MAX_VISITS;
    valid_enclosing_scalar_node(
        root,
        enclosing_anchor,
        builder,
        &mut visiting,
        &mut remaining,
    )
}

fn valid_enclosing_scalar_node(
    node_id: NodeId,
    enclosing_anchor: &[String],
    builder: &GraphBuilder<'_>,
    visiting: &mut BTreeSet<NodeId>,
    remaining: &mut usize,
) -> bool {
    if visiting.len() >= MAX_DEPTH || *remaining == 0 || !visiting.insert(node_id) {
        return false;
    }
    *remaining -= 1;
    let valid = match builder.graph.nodes.get(&node_id) {
        Some(Node::Const { .. } | Node::RuntimeParameter { .. } | Node::RuntimeValue { .. }) => {
            true
        }
        Some(Node::RuntimeParameterDefault { default, .. }) => {
            valid_enclosing_scalar_node(*default, enclosing_anchor, builder, visiting, remaining)
        }
        Some(Node::SourceField { path, frame }) => {
            !path.is_empty()
                && source_field_valid_in_anchor(path, frame.as_deref(), enclosing_anchor, builder)
        }
        Some(Node::Call { function, args }) => {
            // Nested `concat` coerces Null to "" in Ferrule instead of propagating empty sequence.
            !matches!(function.as_str(), "random" | "create_guid" | "concat")
                && !function.starts_with("json_parse_")
                && !function.starts_with("flextext_")
                && !function.starts_with("json_serialize")
                && !function.starts_with("xml_serialize")
                && args.iter().all(|arg| {
                    valid_enclosing_scalar_node(
                        *arg,
                        enclosing_anchor,
                        builder,
                        visiting,
                        remaining,
                    )
                })
        }
        Some(Node::If {
            condition,
            then,
            else_,
        }) => [*condition, *then, *else_].into_iter().all(|child| {
            valid_enclosing_scalar_node(child, enclosing_anchor, builder, visiting, remaining)
        }),
        Some(Node::ValueMap { input, .. }) => {
            valid_enclosing_scalar_node(*input, enclosing_anchor, builder, visiting, remaining)
        }
        _ => false,
    };
    visiting.remove(&node_id);
    valid
}

fn source_field_valid_in_anchor(
    path: &[String],
    frame: Option<&[String]>,
    enclosing_anchor: &[String],
    builder: &GraphBuilder<'_>,
) -> bool {
    if let Some(frame) = frame {
        if !enclosing_anchor.starts_with(frame) {
            return false;
        }
        let mut absolute = frame.to_vec();
        absolute.extend(path.iter().cloned());
        let Some((source, local_abs, frame_len)) =
            resolve_source_context(&absolute, frame.len(), builder)
        else {
            return false;
        };
        return schema_node_at(&source.schema, local_abs).is_some_and(|node| node.is_scalar())
            && (frame_len + 1..=local_abs.len()).all(|len| {
                schema_node_at(&source.schema, &local_abs[..len])
                    .is_some_and(|node| !node.repeating)
            });
    }
    let Some((source, local_abs, _)) = resolve_source_context(path, 0, builder) else {
        return false;
    };
    if source_is_externally_repeated(source) {
        return false;
    }
    schema_node_at(&source.schema, local_abs).is_some_and(SchemaNode::is_scalar)
        && (1..=local_abs.len()).all(|len| {
            schema_node_at(&source.schema, &local_abs[..len]).is_some_and(|n| !n.repeating)
        })
}

fn resolve_source_context<'a>(
    context_path: &'a [String],
    frame_len: usize,
    builder: &'a GraphBuilder<'_>,
) -> Option<(&'a SchemaComponent, &'a [String], usize)> {
    if let Some((first, rest)) = context_path.split_first()
        && let Some(extra_idx) = builder
            .source_names
            .iter()
            .skip(1)
            .position(|name| name == first)
    {
        let source = builder.sources.get(extra_idx + 1)?;
        return Some((source, rest, frame_len.saturating_sub(1)));
    }
    let primary = builder.sources.first()?;
    Some((primary, context_path, frame_len))
}
