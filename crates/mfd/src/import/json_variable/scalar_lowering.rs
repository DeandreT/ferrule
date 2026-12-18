//! General scalar lowering for validated lookup/singleton variables,
//! single-item `first-items(..., 1)` scalar reductions, and `filter(true, pred)`
//! boolean assertion gates.

use std::collections::BTreeSet;

use ir::{SchemaKind, Value, XML_TEXT_FIELD};
use mapping::{AggregateOp, Node, NodeId};

use super::is_terminal_item;
use crate::import::first_presence::is_single_first_window_component;
use crate::import::function::{
    aggregate_op, is_db_where, is_distinct_values, is_filter, is_group_adjacent,
    is_group_ending_with, is_group_into_blocks, is_group_starting_with, is_input, is_lang_positive,
    is_sequence_producer, is_sequence_window, is_sort, map_component_name, parse_constant,
};
use crate::import::graph::GraphBuilder;
use crate::import::iteration::split_at_innermost_repeating;
use crate::import::schema::{ComponentFormat, SchemaComponent, schema_node_at};
use crate::import::source::SourcePath;

const MAX_HOPS: usize = 16;
const MAX_DEPTH: usize = 32;
const MAX_WALK: usize = 1024;

/// Recognizes a `core:filter` whose `nodes` input (`pos 0`) is a literal
/// boolean `true` constant and returns `(predicate_feed, inverted)`.
pub(in crate::import) fn true_filter_gate(
    builder: &GraphBuilder<'_>,
    feed: u32,
) -> Option<(u32, bool)> {
    let &idx = builder.fn_by_output.get(&feed)?;
    let fc = builder.fn_components.get(idx)?;
    if !is_filter(fc) {
        return None;
    }
    let branch = fc
        .output_pins
        .iter()
        .take(2)
        .position(|pin| *pin == Some(feed))?;
    let nodes_feed = builder.input_feed(idx, 0)?;
    if !is_literal_true_constant(builder, nodes_feed) {
        return None;
    }
    let pred_feed = builder.input_feed(idx, 1)?;
    Some((pred_feed, branch == 1))
}

pub(in crate::import) fn is_literal_true_constant(builder: &GraphBuilder<'_>, feed: u32) -> bool {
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

/// Ensures a boolean expression never produces `Value::Null` at a `Node::If`
/// condition (which would raise `NotABool`), preserving MapForce's empty-false
/// semantics while leaving guaranteed-boolean calls unwrapped.
pub(in crate::import) fn safe_bool_node(builder: &mut GraphBuilder<'_>, pred: NodeId) -> NodeId {
    let guaranteed_bool = match builder.graph.nodes.get(&pred) {
        Some(Node::Const {
            value: Value::Bool(_),
        }) => true,
        Some(Node::Call { function, .. }) => functions::builtin(function)
            .is_some_and(|def| def.return_domain == functions::ScalarDomain::Boolean),
        _ => false,
    };
    if guaranteed_bool {
        return pred;
    }
    let exists = builder.alloc(Node::Call {
        function: "exists".into(),
        args: vec![pred],
    });
    let no = builder.alloc(Node::Const {
        value: Value::Bool(false),
    });
    builder.alloc(Node::If {
        condition: exists,
        then: pred,
        else_: no,
    })
}

/// Lowers `if-else(filter(true, pred), then_expr, <unconnected>)` directly as
/// `If(safe_bool(pred), then_expr, Null)` so false/empty predicates yield Null
/// rather than `NotABool` and never poison `filter_nodes`.
pub(in crate::import) fn lower_true_gated_if_else_node(
    builder: &mut GraphBuilder<'_>,
    idx: usize,
    active_anchor: Option<&[String]>,
) -> Option<Node> {
    let fc = builder.fn_components.get(idx)?;
    if fc.library != "core" || fc.kind != 4 || fc.name != "if-else" {
        return None;
    }
    if !(fc.inputs.len() == 2 || (fc.inputs.len() == 3 && builder.input_feed(idx, 2).is_none())) {
        return None;
    }
    let cond_feed = builder.input_feed(idx, 0)?;
    let (pred_feed, inverted) = true_filter_gate(builder, cond_feed)?;
    let then_feed = builder.input_feed(idx, 1)?;
    let pred = lower_expr_at(builder, pred_feed, active_anchor)?;
    let mut condition = safe_bool_node(builder, pred);
    if inverted {
        condition = builder.alloc(Node::Call {
            function: "not".into(),
            args: vec![condition],
        });
    }
    let then = lower_expr_at(builder, then_feed, active_anchor)?;
    let absent = builder.const_null();
    Some(Node::If {
        condition,
        then,
        else_: absent,
    })
}

pub(in crate::import) fn lower_true_gated_if_else(
    builder: &mut GraphBuilder<'_>,
    idx: usize,
    active_anchor: Option<&[String]>,
) -> Option<NodeId> {
    let node = lower_true_gated_if_else_node(builder, idx, active_anchor)?;
    Some(builder.alloc(node))
}

/// Lowers `first-items(repeating_scalar, 1)` used as a scalar expression to
/// `Node::CollectionFind` selecting the first present (non-Null/non-JsonNull)
/// scalar value relative to `active_anchor`.
pub(in crate::import) fn lower_single_first_scalar(
    builder: &mut GraphBuilder<'_>,
    idx: usize,
    active_anchor: Option<&[String]>,
) -> Option<NodeId> {
    if !is_single_first_window_component(builder, idx) {
        return None;
    }
    let input_feed = builder.input_feed(idx, 0)?;

    // Case 1: direct or transparently forwarded physical scalar field.
    if let Some(source_path) = resolve_transparent_scalar_source(builder, input_feed) {
        let source = builder.sources.get(source_path.source)?;
        let value_path = builder.source_value_path(source_path.source, source_path.path);
        let schema = &source.schema;
        let (collection_abs, _) = split_at_innermost_repeating(schema, &value_path.path);
        if collection_abs.is_empty() {
            return match active_anchor {
                Some(anchor) => builder.source_field_at_anchor(&value_path, anchor),
                None => builder.source_field_at(&value_path),
            };
        }
        let full_collection = builder.context_path(&SourcePath {
            source: value_path.source,
            path: collection_abs.clone(),
        });
        if let Some(anchor) = active_anchor
            && anchor.starts_with(&full_collection)
        {
            return builder.source_field_at_anchor(&value_path, anchor);
        }
        let collection = match active_anchor {
            Some(anchor) => {
                builder.collection_path_at_anchor(value_path.source, &collection_abs, anchor)?
            }
            None => builder.collection_path(value_path.source, &collection_abs)?,
        };
        let inserted =
            !full_collection.is_empty() && builder.framed.insert(full_collection.clone());
        let field = builder.source_field_at_anchor(&value_path, &full_collection);
        if inserted {
            builder.framed.remove(&full_collection);
        }
        let field = field?;
        let predicate = builder.alloc(Node::Call {
            function: "exists".into(),
            args: vec![field],
        });
        return Some(builder.alloc(Node::CollectionFind {
            collection,
            predicate,
            value: field,
        }));
    }

    // Case 2: computed scalar expression over a repeating source collection
    // (including values forwarded through a transparent XML/JSON variable).
    let expr_feed = unwrap_transparent_scalar_intermediate(builder, input_feed);
    let dep = builder.computed_scalar_iteration_source(expr_feed)?;
    if dep.path.is_empty() || !builder.schema_node(&dep).is_some_and(|node| node.repeating) {
        return None;
    }
    let full_collection = builder.context_path(&dep);
    if let Some(anchor) = active_anchor
        && anchor.starts_with(&full_collection)
    {
        return builder.scalar_node_at_anchor(expr_feed, anchor);
    }
    let collection = match active_anchor {
        Some(anchor) => builder.collection_path_at_anchor(dep.source, &dep.path, anchor)?,
        None => builder.collection_path(dep.source, &dep.path)?,
    };
    let inserted = !full_collection.is_empty() && builder.framed.insert(full_collection.clone());
    let expr = builder.scalar_node_at_anchor(expr_feed, &full_collection);
    if inserted {
        builder.framed.remove(&full_collection);
    }
    let expr = expr?;
    let predicate = builder.alloc(Node::Call {
        function: "exists".into(),
        args: vec![expr],
    });
    Some(builder.alloc(Node::CollectionFind {
        collection,
        predicate,
        value: expr,
    }))
}

/// Lowers scalar outputs of validated lookup/singleton variables:
/// - terminal-item JSON variables (`is_terminal_item`) whose root is fed by
///   `first-items(S, 1)` or `first-items(filter(S, pred), 1)` (optionally
///   wrapped in `filter(true, gate)` / `if-else(filter(true, gate), _, None)`),
/// - 1:1 identity-wired XML lookup variables with the same root structure.
pub(in crate::import) fn lower_lookup_variable_scalar(
    builder: &mut GraphBuilder<'_>,
    feed: u32,
    active_anchor: Option<&[String]>,
) -> Option<NodeId> {
    let (variable, rel_path, direct_input_feed) = find_lookup_variable_scalar(builder, feed)?;
    if variable.compute_when_key.is_some() || variable.dynamic_json.is_some() {
        return None;
    }

    let mut root_inputs = variable.ports.iter().filter_map(|(&key, path)| {
        (path.is_empty() && variable.input_keys.contains(&key))
            .then(|| builder.edge_from.get(&key).copied())
            .flatten()
    });
    let mut cur = root_inputs.next()?;
    if root_inputs.next().is_some() {
        return None;
    }

    let mut gates: Vec<(u32, bool)> = Vec::new();
    let mut seen = BTreeSet::new();
    for _ in 0..MAX_HOPS {
        if !seen.insert(cur) {
            return None;
        }
        let Some(&idx) = builder.fn_by_output.get(&cur) else {
            break;
        };
        let fc = &builder.fn_components[idx];
        if is_filter(fc)
            && fc.output_pins.first().copied().flatten() == Some(cur)
            && let Some(nodes) = builder.input_feed(idx, 0)
            && let Some(cond) = builder.input_feed(idx, 1)
            && let Some(gate) = true_filter_gate(builder, cond)
        {
            gates.push(gate);
            cur = nodes;
            continue;
        }
        if fc.library == "core"
            && fc.kind == 4
            && fc.name == "if-else"
            && fc.output_pins.first().copied().flatten() == Some(cur)
            && (fc.inputs.len() == 2
                || (fc.inputs.len() == 3 && builder.input_feed(idx, 2).is_none()))
            && let Some(cond) = builder.input_feed(idx, 0)
            && let Some(then_branch) = builder.input_feed(idx, 1)
            && let Some(gate) = true_filter_gate(builder, cond)
        {
            gates.push(gate);
            cur = then_branch;
            continue;
        }
        break;
    }

    let &window_idx = builder.fn_by_output.get(&cur)?;
    if !is_single_first_window_component(builder, window_idx) {
        return None;
    }
    let inner = builder.input_feed(window_idx, 0)?;

    let (source_collection, filter_pred) = if let Some(&f_idx) = builder.fn_by_output.get(&inner)
        && is_filter(&builder.fn_components[f_idx])
    {
        let branch = builder.fn_components[f_idx]
            .output_pins
            .iter()
            .take(2)
            .position(|pin| *pin == Some(inner))?;
        let nodes = builder.input_feed(f_idx, 0)?;
        let pred = builder.input_feed(f_idx, 1)?;
        let source_collection = resolve_plain_repeating_source_path(builder, nodes)?;
        (source_collection, Some((pred, branch == 1)))
    } else {
        let source_collection = resolve_plain_repeating_source_path(builder, inner)?;
        (source_collection, None)
    };

    // Determine exact field path relative to `source_collection`.
    let value_rel = if let Some(input_feed) = direct_input_feed {
        let resolved = resolve_transparent_scalar_source(builder, input_feed)?;
        if resolved.source != source_collection.source
            || !resolved.path.starts_with(&source_collection.path)
        {
            return None;
        }
        let value_path = builder.source_value_path(resolved.source, resolved.path);
        let rel = value_path
            .path
            .strip_prefix(source_collection.path.as_slice())?
            .to_vec();
        if rel.is_empty() {
            return None;
        }
        rel
    } else if is_terminal_item(variable) {
        let mut full = source_collection.path.clone();
        full.extend_from_slice(&rel_path);
        let value_path = builder.source_value_path(source_collection.source, full);
        value_path
            .path
            .strip_prefix(source_collection.path.as_slice())?
            .to_vec()
    } else {
        return None;
    };

    builder.note_framed_prefixes(&source_collection);
    let full_collection = builder.context_path(&source_collection);
    let collection = if source_collection.source > 0 {
        full_collection.clone()
    } else {
        match active_anchor {
            Some(anchor) => builder.collection_path_at_anchor(
                source_collection.source,
                &source_collection.path,
                anchor,
            )?,
            None => builder.collection_path(source_collection.source, &source_collection.path)?,
        }
    };

    let mut node = match filter_pred {
        None => {
            let one = builder.alloc(Node::Const {
                value: Value::Int(1),
            });
            builder.alloc(Node::Aggregate {
                function: AggregateOp::ItemAt,
                collection,
                value: value_rel,
                expression: None,
                arg: Some(one),
            })
        }
        Some((pred_feed, inverted)) => {
            if !inverted
                && let Some((key_rel, matches_feed)) =
                    try_equality_lookup_parts(builder, &source_collection, pred_feed)
            {
                let matches = lower_expr_at(builder, matches_feed, active_anchor)?;
                builder.alloc(Node::Lookup {
                    collection,
                    key: key_rel,
                    matches,
                    value: value_rel,
                })
            } else {
                let inserted =
                    !full_collection.is_empty() && builder.framed.insert(full_collection.clone());
                let pred = lower_collection_predicate(
                    builder,
                    pred_feed,
                    &source_collection,
                    &full_collection,
                    active_anchor,
                    0,
                    &mut BTreeSet::new(),
                );
                if inserted {
                    builder.framed.remove(&full_collection);
                }
                let pred = pred?;
                let mut predicate = if crate::import::scalar_function::is_nullable_guarded_node(
                    &builder.graph,
                    pred,
                ) {
                    safe_bool_node(builder, pred)
                } else {
                    pred
                };
                if inverted {
                    predicate = builder.alloc(Node::Call {
                        function: "not".into(),
                        args: vec![predicate],
                    });
                }
                let value = builder.source_field(Some(full_collection), value_rel);
                builder.alloc(Node::CollectionFind {
                    collection,
                    predicate,
                    value,
                })
            }
        }
    };

    for (gate_pred, inverted) in gates {
        let g = lower_expr_at(builder, gate_pred, active_anchor)?;
        let mut condition = safe_bool_node(builder, g);
        if inverted {
            condition = builder.alloc(Node::Call {
                function: "not".into(),
                args: vec![condition],
            });
        }
        let absent = builder.const_null();
        node = builder.alloc(Node::If {
            condition,
            then: node,
            else_: absent,
        });
    }

    Some(node)
}

/// Returns `true` when `feed` depends on a lookup variable, `first-items(..., 1)`
/// scalar, or `core:filter` that requires anchor-aware lowering instead of
/// unanchored `value_node()` pre-evaluation.
pub(in crate::import) fn needs_direct_anchored_lowering(
    builder: &GraphBuilder<'_>,
    root_feed: u32,
) -> bool {
    let mut pending = vec![root_feed];
    let mut visited = BTreeSet::new();
    while let Some(feed) = pending.pop() {
        if visited.len() >= MAX_WALK || !visited.insert(feed) {
            continue;
        }
        if find_lookup_variable_scalar(builder, feed).is_some()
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
        if true_filter_gate(builder, feed).is_some()
            || is_single_first_window_component(builder, idx)
        {
            return true;
        }
        if fc.kind == 5 && aggregate_op(&fc.name).is_some() {
            continue;
        }
        for pin in fc.inputs.iter().flatten() {
            if let Some(&upstream) = builder.edge_from.get(pin) {
                pending.push(upstream);
            }
        }
    }
    false
}

fn xml_root_is_gated_first_item(builder: &GraphBuilder<'_>, variable: &SchemaComponent) -> bool {
    let mut root_inputs = variable.ports.iter().filter_map(|(&key, path)| {
        (path.is_empty() && variable.input_keys.contains(&key))
            .then(|| builder.edge_from.get(&key).copied())
            .flatten()
    });
    let Some(mut cur) = root_inputs.next() else {
        return false;
    };
    if root_inputs.next().is_some() {
        return false;
    }
    let mut seen = BTreeSet::new();
    for _ in 0..MAX_HOPS {
        if !seen.insert(cur) {
            return false;
        }
        let Some(&idx) = builder.fn_by_output.get(&cur) else {
            return false;
        };
        if is_single_first_window_component(builder, idx) {
            return true;
        }
        let fc = &builder.fn_components[idx];
        if is_filter(fc)
            && fc.output_pins.first().copied().flatten() == Some(cur)
            && let Some(nodes) = builder.input_feed(idx, 0)
            && let Some(cond) = builder.input_feed(idx, 1)
            && true_filter_gate(builder, cond).is_some()
        {
            cur = nodes;
            continue;
        }
        if fc.library == "core"
            && fc.kind == 4
            && fc.name == "if-else"
            && fc.output_pins.first().copied().flatten() == Some(cur)
            && (fc.inputs.len() == 2
                || (fc.inputs.len() == 3 && builder.input_feed(idx, 2).is_none()))
            && let Some(cond) = builder.input_feed(idx, 0)
            && let Some(then_branch) = builder.input_feed(idx, 1)
            && true_filter_gate(builder, cond).is_some()
        {
            cur = then_branch;
            continue;
        }
        return false;
    }
    false
}

fn find_lookup_variable_scalar<'a>(
    builder: &'a GraphBuilder<'a>,
    feed: u32,
) -> Option<(&'a SchemaComponent, Vec<String>, Option<u32>)> {
    let variable = builder.intermediates.iter().copied().find(|component| {
        component.is_variable
            && !component.is_pass_through
            && component.output_keys.contains(&feed)
            && (is_terminal_item(component)
                || (component.format == ComponentFormat::Xml
                    && !component.schema.repeating
                    && component.compute_when_key.is_none()
                    && xml_root_is_gated_first_item(builder, component)))
    })?;
    let path = variable.ports.get(&feed)?;
    if path.is_empty() {
        return None;
    }
    let leaf = schema_node_at(&variable.schema, path)?;
    let is_scalar_leaf = match &leaf.kind {
        SchemaKind::Scalar { .. } if !leaf.repeating => true,
        SchemaKind::Group { .. } if !leaf.repeating && variable.format == ComponentFormat::Xml => {
            leaf.child(XML_TEXT_FIELD)
                .is_some_and(|text| !text.repeating && text.is_scalar())
        }
        _ => false,
    };
    if !is_scalar_leaf {
        return None;
    }
    // Find matching direct input at `path` if connected.
    let mut direct_inputs = variable.ports.iter().filter_map(|(&key, candidate)| {
        (variable.input_keys.contains(&key) && candidate == path)
            .then(|| builder.edge_from.get(&key).copied())
            .flatten()
    });
    let direct_input = direct_inputs.next();
    if direct_inputs.next().is_some() {
        return None;
    }
    Some((variable, path.clone(), direct_input))
}

fn resolve_transparent_scalar_source(
    builder: &GraphBuilder<'_>,
    mut feed: u32,
) -> Option<SourcePath> {
    let mut suffix: Vec<String> = Vec::new();
    let mut seen = BTreeSet::new();
    for _ in 0..MAX_HOPS {
        if !seen.insert(feed) {
            return None;
        }
        if let Some(mut source_path) = builder.source_abs_path(feed) {
            source_path.path.extend(suffix);
            let value_path = builder.source_value_path(source_path.source, source_path.path);
            let node = builder.schema_node(&value_path)?;
            if !node.repeating && node.is_scalar() {
                return Some(value_path);
            }
            return None;
        }
        if find_lookup_variable_scalar(builder, feed).is_some() {
            return None;
        }
        if let Some(intermediate) = builder.intermediate_feed(feed) {
            if intermediate.control.is_some() {
                return None;
            }
            let mut next_suffix = intermediate.suffix;
            next_suffix.extend(suffix);
            suffix = next_suffix;
            feed = intermediate.feed;
            continue;
        }
        return None;
    }
    None
}

fn unwrap_transparent_scalar_intermediate(builder: &GraphBuilder<'_>, mut feed: u32) -> u32 {
    let mut seen = BTreeSet::new();
    for _ in 0..MAX_HOPS {
        if !seen.insert(feed) {
            break;
        }
        if builder.source_abs_path(feed).is_some()
            || find_lookup_variable_scalar(builder, feed).is_some()
        {
            break;
        }
        if let Some(intermediate) = builder.intermediate_feed(feed)
            && intermediate.control.is_none()
            && intermediate.suffix.is_empty()
        {
            feed = intermediate.feed;
            continue;
        }
        break;
    }
    feed
}

fn resolve_plain_repeating_source_path(
    builder: &GraphBuilder<'_>,
    mut feed: u32,
) -> Option<SourcePath> {
    let mut suffix: Vec<String> = Vec::new();
    let mut seen = BTreeSet::new();
    for _ in 0..MAX_HOPS {
        if !seen.insert(feed) {
            return None;
        }
        if let Some(mut source_path) = builder.source_abs_path(feed) {
            source_path.path.extend(suffix);
            let source = builder.sources.get(source_path.source)?;
            let repeating = split_at_innermost_repeating(&source.schema, &source_path.path).0;
            let root_rep = source.schema.repeating
                || source.options.local_xml_file_set
                || matches!(source.format, ComponentFormat::Csv | ComponentFormat::Xlsx);
            if repeating.is_empty() && !root_rep {
                return None;
            }
            return Some(SourcePath {
                source: source_path.source,
                path: repeating,
            });
        }
        if builder
            .intermediates
            .iter()
            .any(|v| is_terminal_item(v) && v.output_keys.contains(&feed))
        {
            return None;
        }
        if let Some(intermediate) = builder.intermediate_feed(feed) {
            if intermediate.control.is_some() {
                return None;
            }
            let mut next_suffix = intermediate.suffix;
            next_suffix.extend(suffix);
            suffix = next_suffix;
            feed = intermediate.feed;
            continue;
        }
        return None;
    }
    None
}

fn try_equality_lookup_parts(
    builder: &GraphBuilder<'_>,
    source_collection: &SourcePath,
    predicate_feed: u32,
) -> Option<(Vec<String>, u32)> {
    let &eq_idx = builder.fn_by_output.get(&predicate_feed)?;
    let eq = builder.fn_components.get(eq_idx)?;
    if eq.library != "core" || eq.kind != 5 || eq.name != "equal" {
        return None;
    }
    let left = builder.input_feed(eq_idx, 0)?;
    let right = builder.input_feed(eq_idx, 1)?;
    let source = builder.sources.get(source_collection.source)?;
    let matching_side = |feed: u32| {
        let path = resolve_transparent_scalar_source(builder, feed)?;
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
        (Some(key), None) if !depends_on_collection(builder, right, source_collection) => {
            Some((key, right))
        }
        (None, Some(key)) if !depends_on_collection(builder, left, source_collection) => {
            Some((key, left))
        }
        _ => None,
    }
}

fn depends_on_collection(builder: &GraphBuilder<'_>, root_feed: u32, target: &SourcePath) -> bool {
    let mut pending = vec![root_feed];
    let mut visited = BTreeSet::new();
    while let Some(feed) = pending.pop() {
        if visited.len() >= MAX_WALK || !visited.insert(feed) {
            continue;
        }
        if let Some(sp) = builder.source_abs_path(feed) {
            if sp.source == target.source && sp.path.starts_with(&target.path) {
                return true;
            }
            continue;
        }
        if let Some(intermediate) = builder.intermediate_feed(feed) {
            pending.push(intermediate.feed);
            continue;
        }
        if let Some(&idx) = builder.fn_by_output.get(&feed) {
            for input in builder.fn_components[idx].inputs.iter().flatten() {
                if let Some(&upstream) = builder.edge_from.get(input) {
                    pending.push(upstream);
                }
            }
        }
    }
    false
}

fn lower_expr_at(
    builder: &mut GraphBuilder<'_>,
    feed: u32,
    active_anchor: Option<&[String]>,
) -> Option<NodeId> {
    match active_anchor {
        Some(anchor) => builder.scalar_node_at_anchor(feed, anchor),
        None => builder.value_node(feed),
    }
}

/// Lowers a predicate evaluated inside a `Node::CollectionFind` over
/// `inner_source` (`inner_frame`), resolving fields of `inner_source` in
/// `inner_frame` and outer expressions in `active_anchor`.
fn lower_collection_predicate(
    builder: &mut GraphBuilder<'_>,
    feed: u32,
    inner_source: &SourcePath,
    inner_frame: &[String],
    active_anchor: Option<&[String]>,
    depth: usize,
    active: &mut BTreeSet<u32>,
) -> Option<NodeId> {
    if depth > MAX_DEPTH || !active.insert(feed) {
        return None;
    }
    let result = lower_collection_predicate_inner(
        builder,
        feed,
        inner_source,
        inner_frame,
        active_anchor,
        depth,
        active,
    );
    active.remove(&feed);
    result
}

fn lower_collection_predicate_inner(
    builder: &mut GraphBuilder<'_>,
    feed: u32,
    inner_source: &SourcePath,
    inner_frame: &[String],
    active_anchor: Option<&[String]>,
    depth: usize,
    active: &mut BTreeSet<u32>,
) -> Option<NodeId> {
    if !depends_on_collection(builder, feed, inner_source) {
        return lower_expr_at(builder, feed, active_anchor);
    }
    if let Some(source_path) = resolve_transparent_scalar_source(builder, feed)
        && source_path.source == inner_source.source
        && source_path.path.starts_with(&inner_source.path)
    {
        return builder.source_field_at_anchor(&source_path, inner_frame);
    }
    let &idx = builder.fn_by_output.get(&feed)?;
    let fc = &builder.fn_components[idx];
    let name = fc.name.clone();
    let library = fc.library.clone();
    let kind = fc.kind;
    let inputs = fc.inputs.clone();
    let constant = fc.constant.clone();
    let lang_positive = is_lang_positive(fc);
    let mapped_name = map_component_name(fc).map(str::to_string);
    let unsupported = is_filter(fc)
        || is_sequence_window(fc)
        || is_sort(fc)
        || is_distinct_values(fc)
        || is_db_where(fc)
        || is_sequence_producer(fc)
        || is_group_into_blocks(fc)
        || is_group_starting_with(fc)
        || is_group_adjacent(fc)
        || is_group_ending_with(fc)
        || is_input(fc)
        || (library == "core" && kind == 5 && name == "group-by")
        || (kind == 5 && aggregate_op(&name).is_some());

    if kind == 2 && name == "constant" {
        let (value, datatype) = constant.unwrap_or_default();
        return Some(builder.alloc(Node::Const {
            value: parse_constant(&value, &datatype),
        }));
    }
    if unsupported || kind != 5 {
        return None;
    }
    if name == "not-exists" && library == "core" {
        let arg = inputs
            .first()
            .copied()
            .flatten()
            .and_then(|k| builder.edge_from.get(&k).copied())
            .and_then(|up| {
                lower_collection_predicate(
                    builder,
                    up,
                    inner_source,
                    inner_frame,
                    active_anchor,
                    depth + 1,
                    active,
                )
            })
            .unwrap_or_else(|| builder.const_null());
        let ex = builder.alloc(Node::Call {
            function: "exists".into(),
            args: vec![arg],
        });
        return Some(builder.alloc(Node::Call {
            function: "not".into(),
            args: vec![ex],
        }));
    }
    if lang_positive {
        let arg = inputs
            .first()
            .copied()
            .flatten()
            .and_then(|k| builder.edge_from.get(&k).copied())
            .and_then(|up| {
                lower_collection_predicate(
                    builder,
                    up,
                    inner_source,
                    inner_frame,
                    active_anchor,
                    depth + 1,
                    active,
                )
            })
            .unwrap_or_else(|| builder.const_null());
        let zero = builder.alloc(Node::Const {
            value: Value::Int(0),
        });
        let num = builder.alloc(Node::Call {
            function: "add".into(),
            args: vec![arg, zero],
        });
        return Some(builder.alloc(Node::Call {
            function: "greater_than".into(),
            args: vec![num, zero],
        }));
    }
    let function = mapped_name?;
    let mut arg_ids = Vec::with_capacity(inputs.len());
    for pin in &inputs {
        let arg = match pin.and_then(|k| builder.edge_from.get(&k).copied()) {
            Some(up) => Some(lower_collection_predicate(
                builder,
                up,
                inner_source,
                inner_frame,
                active_anchor,
                depth + 1,
                active,
            )?),
            None => None,
        };
        arg_ids.push(arg);
    }
    if let Some(def) = functions::builtin(&function)
        && (0..def.arity.minimum()).any(|pos| arg_ids.get(pos).copied().flatten().is_none())
    {
        return None;
    }
    let arity = arg_ids
        .iter()
        .rposition(Option::is_some)
        .map_or(0, |last| last + 1);
    let args = (0..arity)
        .map(|i| {
            arg_ids
                .get(i)
                .copied()
                .flatten()
                .unwrap_or_else(|| builder.const_null())
        })
        .collect();
    Some(builder.alloc(Node::Call { function, args }))
}
