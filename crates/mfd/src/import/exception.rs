pub(super) mod item_ordered;
mod terminal_item;

use std::collections::{BTreeMap, BTreeSet};

use ir::Value;
use mapping::{FailureIteration, FailureRule, FailureSelection, Node};

use self::terminal_item::{
    ExceptionExprLowerer, GateInfo, LoweredGates, PER_ITEM_DYNAMIC_SECONDARY, TerminalItemKind,
    UNSUPPORTED_SEQUENCE_CONTROL, find_terminal_item_scalar, is_literal_true_constant,
    is_per_item_dynamic_secondary_source, is_singleton_scalar_filter, resolve_terminal_item_plan,
    uses_extended_exception_lowering,
};
use super::function::{
    aggregate_op, is_db_where, is_distinct_values, is_filter, is_group_adjacent,
    is_group_ending_with, is_group_into_blocks, is_group_starting_with, is_sequence_producer,
    is_sequence_window, is_sort, parse_constant, read as read_function,
};
use super::graph::GraphBuilder;
use super::iteration::{IterationFeed, split_at_innermost_repeating};
use super::json_variable::is_terminal_item;
use super::schema::ComponentFormat;
use super::source::SourcePath;

#[derive(Clone, Copy)]
struct FilterSelection {
    filter_index: usize,
    predicate: u32,
    inverted: bool,
    nodes: u32,
}

struct MaterializedIteration {
    iteration: FailureIteration,
    anchor: Vec<String>,
    presence_guard_feed: Option<u32>,
    filtered_item_guards: Vec<(usize, bool, u32)>,
}

#[derive(Clone)]
pub(super) struct Recipe {
    name: String,
    throw_input: Option<u32>,
    message_input: Option<u32>,
}

impl Recipe {
    pub(super) fn input_pins(&self) -> impl Iterator<Item = u32> {
        [self.throw_input, self.message_input].into_iter().flatten()
    }
}

pub(super) fn read(component: &roxmltree::Node<'_, '_>) -> Recipe {
    let function = read_function(component);
    Recipe {
        name: function.name,
        throw_input: function.inputs.first().copied().flatten(),
        message_input: function.inputs.get(1).copied().flatten(),
    }
}

pub(super) fn lower(recipes: Vec<Recipe>, builder: &mut GraphBuilder<'_>) -> Vec<FailureRule> {
    let mut lowered_gates = LoweredGates::new();
    let mut results: Vec<Option<FailureRule>> = vec![None; recipes.len()];
    let mut resolved = vec![false; recipes.len()];

    // Fixed-point pass so an exception whose predicate reads a variable gated
    // by a later-declared exception still sees that gate once lowered, while
    // preserving original declaration order for both rules and diagnostics.
    loop {
        let mut progressed = false;
        for index in 0..recipes.len() {
            if resolved[index] {
                continue;
            }
            let mut candidate = builder.clone();
            let warnings_before = candidate.warnings.len();
            if let Some(rule) =
                lower_one(recipes[index].clone(), &mut candidate, &mut lowered_gates)
                && candidate.warnings.len() == warnings_before
            {
                *builder = candidate;
                results[index] = Some(rule);
                resolved[index] = true;
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }

    // Emit diagnostics in original declaration order for any recipe that still
    // could not be lowered after all available gates were resolved.
    for (index, recipe) in recipes.into_iter().enumerate() {
        if !resolved[index] {
            results[index] = lower_one(recipe, builder, &mut lowered_gates);
        }
    }
    results.into_iter().flatten().collect()
}

fn lower_one(
    recipe: Recipe,
    builder: &mut GraphBuilder<'_>,
    lowered_gates: &mut LoweredGates,
) -> Option<FailureRule> {
    let throw_input = recipe.throw_input.or_else(|| {
        warn(builder, &recipe.name, "is missing its `throw` input pin");
        None
    })?;
    let throw_feed = builder.edge_from.get(&throw_input).copied().or_else(|| {
        warn(
            builder,
            &recipe.name,
            "has no connection to its `throw` input",
        );
        None
    })?;

    let (iteration_feed, selection_feed) = direct_selection(throw_feed, builder, &recipe.name)?;
    if let Some(issue) = unsupported_control(&iteration_feed) {
        warn(builder, &recipe.name, issue);
        return None;
    }

    let message_feed = recipe
        .message_input
        .and_then(|input| builder.edge_from.get(&input).copied());
    let MaterializedIteration {
        iteration,
        anchor,
        presence_guard_feed,
        filtered_item_guards,
    } = materialize_iteration(
        &iteration_feed,
        selection_feed,
        message_feed,
        lowered_gates,
        builder,
        &recipe.name,
    )?;

    let mut roots = Vec::new();
    if let Some(sel) = selection_feed {
        roots.push(sel.predicate);
        if let Some(nodes_feed) = presence_guard_feed {
            roots.push(nodes_feed);
        }
    }
    if let Some(feed) = message_feed {
        roots.push(feed);
    }
    for &(_, _, pred_feed) in &filtered_item_guards {
        roots.push(pred_feed);
    }
    let extended = !filtered_item_guards.is_empty()
        || uses_extended_exception_lowering(builder, &roots, lowered_gates);

    let mut inline_filter_guards = Vec::new();
    let selection = match selection_feed {
        None => FailureSelection::All,
        Some(FilterSelection {
            predicate: predicate_feed,
            inverted,
            ..
        }) => {
            let predicate = lower_exception_scalar(
                predicate_feed,
                &anchor,
                extended,
                true,
                lowered_gates,
                &mut inline_filter_guards,
                builder,
            )
            .or_else(|| {
                warn(
                    builder,
                    &recipe.name,
                    "has a filter condition that cannot be evaluated in the exception item context",
                );
                None
            })?;

            let mut guards = Vec::new();
            if let Some(nodes_feed) = presence_guard_feed {
                let mut unused_inline = Vec::new();
                let nodes_val = lower_exception_scalar(
                    nodes_feed,
                    &anchor,
                    extended,
                    false,
                    lowered_gates,
                    &mut unused_inline,
                    builder,
                )
                .or_else(|| {
                    warn(
                        builder,
                        &recipe.name,
                        "has a guarded value that cannot be evaluated in the exception item context",
                    );
                    None
                })?;
                let present = builder.alloc(Node::Call {
                    function: "exists".into(),
                    args: vec![nodes_val],
                });
                guards.push(present);
            }
            if !inline_filter_guards.is_empty() {
                for &(cond, inv) in &inline_filter_guards {
                    let guard = if inv {
                        builder.alloc(Node::Call {
                            function: "not".into(),
                            args: vec![cond],
                        })
                    } else {
                        cond
                    };
                    guards.push(guard);
                }
                let pred_present = builder.alloc(Node::Call {
                    function: "exists".into(),
                    args: vec![predicate],
                });
                guards.push(pred_present);
            }
            for &(_, f_inv, f_pred_feed) in &filtered_item_guards {
                let mut unused_inline = Vec::new();
                let f_pred = lower_exception_scalar(
                    f_pred_feed,
                    &anchor,
                    extended,
                    false,
                    lowered_gates,
                    &mut unused_inline,
                    builder,
                )
                .or_else(|| {
                    warn(
                        builder,
                        &recipe.name,
                        "has an upstream filter condition that cannot be evaluated in the exception item context",
                    );
                    None
                })?;
                let guard = if f_inv {
                    builder.alloc(Node::Call {
                        function: "not".into(),
                        args: vec![f_pred],
                    })
                } else {
                    f_pred
                };
                guards.push(guard);
            }

            if !guards.is_empty() {
                let mut trigger = if inverted {
                    builder.alloc(Node::Call {
                        function: "not".into(),
                        args: vec![predicate],
                    })
                } else {
                    predicate
                };
                let no = builder.alloc(Node::Const {
                    value: Value::Bool(false),
                });
                for guard in guards.into_iter().rev() {
                    trigger = builder.alloc(Node::If {
                        condition: guard,
                        then: trigger,
                        else_: no,
                    });
                }
                FailureSelection::WhenTrue { predicate: trigger }
            } else if inverted {
                FailureSelection::WhenFalse { predicate }
            } else {
                FailureSelection::WhenTrue { predicate }
            }
        }
    };

    let message = match message_feed {
        Some(feed) => {
            let mut unused_inline = Vec::new();
            Some(
                lower_exception_scalar(
                    feed,
                    &anchor,
                    extended,
                    false,
                    lowered_gates,
                    &mut unused_inline,
                    builder,
                )
                .or_else(|| {
                    warn(
                        builder,
                        &recipe.name,
                        "has an `error-text` expression that cannot be evaluated in the exception item context",
                    );
                    None
                })?,
            )
        }
        None => None,
    };

    if let Some(FilterSelection {
        filter_index,
        inverted,
        nodes,
        ..
    }) = selection_feed
        && presence_guard_feed.is_none()
        && filtered_item_guards.is_empty()
        && inline_filter_guards.is_empty()
        && is_literal_true_constant(builder, nodes)
        && let Some(pass_pin) = builder.fn_components[filter_index]
            .output_pins
            .get(usize::from(!inverted))
            .copied()
            .flatten()
    {
        lowered_gates.insert(pass_pin, GateInfo { anchor });
    }

    Some(FailureRule {
        iteration,
        selection,
        message,
    })
}

fn lower_exception_scalar(
    feed: u32,
    anchor: &[String],
    extended: bool,
    strict_spine: bool,
    lowered_gates: &LoweredGates,
    inline_filter_guards: &mut Vec<(mapping::NodeId, bool)>,
    builder: &mut GraphBuilder<'_>,
) -> Option<mapping::NodeId> {
    if !extended {
        return builder
            .scalar_node_at_anchor(feed, anchor)
            .filter(|id| !matches!(builder.graph.nodes.get(id), Some(Node::Unconnected)));
    }
    let mut lowerer = ExceptionExprLowerer::new(builder, lowered_gates);
    let node = lowerer.lower(feed, anchor, strict_spine)?;
    if matches!(
        lowerer.builder.graph.nodes.get(&node),
        Some(Node::Unconnected)
    ) {
        return None;
    }
    inline_filter_guards.extend(lowerer.inline_filter_guards);
    Some(node)
}

/// The reference application requires the throw wire to come directly from a filter branch.
/// Ferrule also accepts a direct sequence feed so hand-authored legacy files
/// can retain their unconditionally-failing behavior.
fn direct_selection(
    throw_feed: u32,
    builder: &mut GraphBuilder<'_>,
    name: &str,
) -> Option<(IterationFeed, Option<FilterSelection>)> {
    let Some(&index) = builder.fn_by_output.get(&throw_feed) else {
        return Some((builder.resolve_iteration_feed(throw_feed), None));
    };
    let component = builder.fn_components.get(index)?;
    if !is_filter(component) {
        return Some((builder.resolve_iteration_feed(throw_feed), None));
    }

    let connected_outputs = builder.edge_from.values().copied().collect::<BTreeSet<_>>();
    let branch_outputs = component
        .output_pins
        .iter()
        .take(2)
        .copied()
        .collect::<Vec<_>>();
    if branch_outputs.len() != 2
        || branch_outputs[0] == branch_outputs[1]
        || branch_outputs
            .iter()
            .any(|output| output.is_none_or(|output| !connected_outputs.contains(&output)))
    {
        warn(
            builder,
            name,
            "does not have two distinct connected filter branches; the reference application does not throw this exception",
        );
        return None;
    }
    let branch = branch_outputs
        .iter()
        .position(|output| *output == Some(throw_feed));
    let inverted = match branch {
        Some(0) => false,
        Some(1) => true,
        _ => {
            warn(
                builder,
                name,
                "is connected to an unsupported filter output pin",
            );
            return None;
        }
    };
    let Some(nodes) = builder.input_feed(index, 0) else {
        warn(builder, name, "is connected to a filter with no node input");
        return None;
    };
    let Some(predicate) = builder.input_feed(index, 1) else {
        warn(
            builder,
            name,
            "is connected to a filter with no condition input",
        );
        return None;
    };
    Some((
        builder.resolve_iteration_feed(nodes),
        Some(FilterSelection {
            filter_index: index,
            predicate,
            inverted,
            nodes,
        }),
    ))
}

fn unsupported_control(feed: &IterationFeed) -> Option<&'static str> {
    if feed.db_where_component.is_some() {
        Some("uses a database where/order control that failure rules cannot represent")
    } else if feed.has_filter || !feed.udf_filters.is_empty() {
        Some("chains multiple filters before the exception, which failure rules cannot represent")
    } else if feed.has_key_grouping
        || feed.has_start_grouping
        || feed.has_adjacent_grouping
        || feed.has_end_grouping
        || feed.has_block_grouping
        || feed.group_key.is_some()
        || feed.group_starting_with.is_some()
        || feed.group_adjacent_by.is_some()
        || feed.group_ending_with.is_some()
        || feed.block_size.is_some()
        || feed.distinct_key.is_some()
    {
        Some(
            "uses grouping or distinct-values before the exception, which failure rules cannot represent",
        )
    } else if feed.has_sort || !feed.sort_keys.is_empty() {
        Some("uses sorting before the exception, which failure rules cannot represent")
    } else if feed.has_windows() {
        Some("uses a sequence window before the exception, which failure rules cannot represent")
    } else if feed.order_issue.is_some() {
        Some("uses a sequence-control order that failure rules cannot represent")
    } else {
        None
    }
}

fn materialize_iteration(
    feed: &IterationFeed,
    selection_feed: Option<FilterSelection>,
    message_feed: Option<u32>,
    lowered_gates: &LoweredGates,
    builder: &mut GraphBuilder<'_>,
    name: &str,
) -> Option<MaterializedIteration> {
    if let Some(index) = feed.sequence_component {
        if builder.sequence_scope_components.contains(&index)
            || builder.sequence_predicate_components.contains(&index)
        {
            warn(
                builder,
                name,
                "shares its generated sequence with another target or sequence consumer",
            );
            return None;
        }
        match has_repeated_sequence_dependency(builder, index) {
            Some(true) => {
                warn(
                    builder,
                    name,
                    "has generated-sequence arguments that depend on a repeated source context",
                );
                return None;
            }
            Some(false) => {}
            None => {
                warn(
                    builder,
                    name,
                    "has generated-sequence arguments whose source dependencies cannot be analyzed",
                );
                return None;
            }
        }
        builder.sequence_scope_components.insert(index);
        let sequence = builder.sequence_expr(index).or_else(|| {
            warn(
                builder,
                name,
                "is driven by a generated sequence that cannot be materialized",
            );
            None
        })?;
        return Some(MaterializedIteration {
            iteration: FailureIteration::Sequence { sequence },
            anchor: Vec::new(),
            presence_guard_feed: None,
            filtered_item_guards: Vec::new(),
        });
    }

    if let Some(source) = builder.iteration_source_path(feed) {
        if is_per_item_dynamic_secondary_source(builder, source.source) {
            warn(builder, name, PER_ITEM_DYNAMIC_SECONDARY);
            return None;
        }
        let resolved_value = builder.source_value_path(source.source, source.path.clone());
        let schema = &builder.sources.get(source.source)?.schema;
        let nodes_is_repeating_source = selection_feed.is_some_and(|sel| {
            builder.source_abs_path(sel.nodes).is_some_and(|path| {
                builder
                    .sources
                    .get(path.source)
                    .and_then(|src| super::schema::schema_node_at(&src.schema, &path.path))
                    .is_some_and(|node| node.repeating)
            })
        });
        let is_scalar_filter_nodes = selection_feed.is_some()
            && !nodes_is_repeating_source
            && (feed.computed_source.is_some()
                || super::schema::schema_node_at(schema, &resolved_value.path)
                    .is_some_and(|node| !node.repeating && node.is_scalar()));
        let collection = split_at_innermost_repeating(schema, &source.path).0;
        if !is_scalar_filter_nodes && (!collection.is_empty() || root_is_repeated(builder, &source))
        {
            let source = SourcePath {
                source: source.source,
                path: collection,
            };
            builder.note_framed_prefixes(&source);
            let anchor = builder.context_path(&source);
            return Some(MaterializedIteration {
                iteration: FailureIteration::Source {
                    collection: anchor.clone(),
                },
                anchor,
                presence_guard_feed: None,
                filtered_item_guards: Vec::new(),
            });
        }
        if selection_feed.is_none() {
            warn(
                builder,
                name,
                "has a `throw` feed that is not a repeated source collection",
            );
            return None;
        }
    } else if selection_feed.is_none() {
        warn(
            builder,
            name,
            "has a `throw` feed without one representable source collection",
        );
        return None;
    }

    let FilterSelection {
        predicate: predicate_feed,
        nodes: nodes_feed,
        ..
    } = selection_feed?;
    match materialize_scalar_filter_iteration(
        nodes_feed,
        predicate_feed,
        message_feed,
        lowered_gates,
        builder,
    ) {
        Ok(result) => Some(result),
        Err(reason) => {
            warn(builder, name, reason);
            None
        }
    }
}

fn is_non_null_literal_constant(builder: &GraphBuilder<'_>, feed: u32) -> bool {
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
        .is_some_and(|(value, datatype)| !matches!(parse_constant(value, datatype), Value::Null))
}

type CollectionKey = (usize, Vec<String>);
type FilterGuard = (usize, bool, u32);

#[derive(Default)]
struct ScalarDepState {
    repeated_deps: Vec<CollectionKey>,
    used_gates: BTreeSet<u32>,
    /// Filtered-item terminal variable guards keyed by owning collection so
    /// incompatible filter sets on one collection are refused cleanly.
    filtered_collections: BTreeMap<CollectionKey, Vec<FilterGuard>>,
}

/// Derives the exact evaluation frame for a two-branch filter exception whose
/// guarded `nodes` input is a literal constant (e.g. `constant(true)`) or a
/// scalar expression rather than a repeated structural collection.
fn materialize_scalar_filter_iteration(
    nodes_feed: u32,
    predicate_feed: u32,
    message_feed: Option<u32>,
    lowered_gates: &LoweredGates,
    builder: &mut GraphBuilder<'_>,
) -> Result<MaterializedIteration, &'static str> {
    let mut roots = vec![nodes_feed, predicate_feed];
    if let Some(feed) = message_feed {
        roots.push(feed);
    }
    let mut state = ScalarDepState::default();
    collect_scalar_deps(&roots, None, lowered_gates, builder, &mut state, 0)?;

    let presence_guard_feed =
        (!is_non_null_literal_constant(builder, nodes_feed)).then_some(nodes_feed);
    let mut filtered_item_guards = Vec::new();
    let mut seen_filters = BTreeSet::new();
    for filters in state.filtered_collections.values() {
        for &(f_idx, f_inv, f_pred) in filters {
            if seen_filters.insert(f_idx) {
                filtered_item_guards.push((f_idx, f_inv, f_pred));
            }
        }
    }

    if state.repeated_deps.is_empty() {
        if builder.sources.is_empty()
            || root_is_repeated(
                builder,
                &SourcePath {
                    source: 0,
                    path: Vec::new(),
                },
            )
        {
            return Err("cannot evaluate a singleton exception over a repeated primary root");
        }
        verify_used_gates(&state.used_gates, &[], lowered_gates)?;
        return Ok(MaterializedIteration {
            iteration: FailureIteration::Source {
                collection: Vec::new(),
            },
            anchor: Vec::new(),
            presence_guard_feed,
            filtered_item_guards,
        });
    }

    let source_index = state.repeated_deps[0].0;
    let mut deepest = state.repeated_deps[0].1.clone();
    for (src, path) in &state.repeated_deps[1..] {
        if *src != source_index {
            return Err("has filter inputs spanning multiple unrelated repeating sources");
        }
        if path.starts_with(&deepest) {
            deepest = path.clone();
        } else if !deepest.starts_with(path) {
            return Err("has filter inputs spanning multiple unrelated repeating collections");
        }
    }
    let source = SourcePath {
        source: source_index,
        path: deepest,
    };
    builder.note_framed_prefixes(&source);
    let anchor = builder.context_path(&source);
    verify_used_gates(&state.used_gates, &anchor, lowered_gates)?;
    Ok(MaterializedIteration {
        iteration: FailureIteration::Source {
            collection: anchor.clone(),
        },
        anchor,
        presence_guard_feed,
        filtered_item_guards,
    })
}

fn verify_used_gates(
    used_gates: &BTreeSet<u32>,
    anchor: &[String],
    lowered_gates: &LoweredGates,
) -> Result<(), &'static str> {
    for gate_pin in used_gates {
        let Some(gate) = lowered_gates.get(gate_pin) else {
            return Err(UNSUPPORTED_SEQUENCE_CONTROL);
        };
        if !anchor.starts_with(&gate.anchor) {
            return Err("depends on an assertion gate from an unrelated scope");
        }
    }
    Ok(())
}

fn collect_scalar_deps(
    roots: &[u32],
    ignored_collection: Option<&SourcePath>,
    lowered_gates: &LoweredGates,
    builder: &GraphBuilder<'_>,
    state: &mut ScalarDepState,
    depth: usize,
) -> Result<(), &'static str> {
    if depth > 8 {
        return Err("exceeds the bounded scalar dependency traversal");
    }
    let mut pending = roots.to_vec();
    let mut visited = BTreeSet::new();
    while let Some(feed) = pending.pop() {
        if visited.len() >= 4096 {
            return Err("exceeds the bounded scalar dependency traversal");
        }
        if !visited.insert(feed) {
            continue;
        }
        if lowered_gates.contains_key(&feed) {
            state.used_gates.insert(feed);
            continue;
        }
        if let Some((variable, _)) = find_terminal_item_scalar(builder, feed) {
            if let Ok(plan) = resolve_terminal_item_plan(builder, variable, lowered_gates) {
                state.used_gates.extend(plan.gates);
                pending.extend(plan.outer_guards);
                match plan.kind {
                    TerminalItemKind::FirstItem => {}
                    TerminalItemKind::FirstMatching { predicate_feed, .. } => {
                        collect_scalar_deps(
                            &[predicate_feed],
                            Some(&plan.source_collection),
                            lowered_gates,
                            builder,
                            state,
                            depth + 1,
                        )?;
                    }
                    TerminalItemKind::FilteredItems { filters } => {
                        if ignored_collection.is_some() {
                            return Err(UNSUPPORTED_SEQUENCE_CONTROL);
                        }
                        let key = (
                            plan.source_collection.source,
                            plan.source_collection.path.clone(),
                        );
                        if !filters.is_empty() {
                            let new_ids: BTreeSet<(usize, bool)> =
                                filters.iter().map(|&(idx, inv, _)| (idx, inv)).collect();
                            if let Some(existing) = state.filtered_collections.get(&key) {
                                let existing_ids: BTreeSet<(usize, bool)> =
                                    existing.iter().map(|&(idx, inv, _)| (idx, inv)).collect();
                                if existing_ids != new_ids {
                                    return Err(
                                        "has filter inputs spanning multiple incompatible filtered collections",
                                    );
                                }
                            } else {
                                state
                                    .filtered_collections
                                    .insert(key.clone(), filters.clone());
                            }
                        }
                        state.repeated_deps.push(key);
                        for &(_, _, pred_feed) in &filters {
                            pending.push(pred_feed);
                        }
                    }
                }
                continue;
            } else if let Some((row_source, gates)) =
                builder.constructed_array_exception_source(feed)
            {
                if is_per_item_dynamic_secondary_source(builder, row_source.source) {
                    return Err(PER_ITEM_DYNAMIC_SECONDARY);
                }
                state.used_gates.extend(gates);
                let is_ignored = ignored_collection.is_some_and(|ignored| {
                    ignored.source == row_source.source && ignored.path == row_source.path
                });
                if !is_ignored {
                    state
                        .repeated_deps
                        .push((row_source.source, row_source.path));
                }
                continue;
            } else {
                return Err(UNSUPPORTED_SEQUENCE_CONTROL);
            }
        }
        if let Some(source_path) = builder.source_abs_path(feed) {
            if is_per_item_dynamic_secondary_source(builder, source_path.source) {
                return Err(PER_ITEM_DYNAMIC_SECONDARY);
            }
            let Some(source) = builder.sources.get(source_path.source) else {
                return Err("references an unknown source boundary");
            };
            let repeating = split_at_innermost_repeating(&source.schema, &source_path.path).0;
            let root_rep = root_is_repeated(
                builder,
                &SourcePath {
                    source: source_path.source,
                    path: Vec::new(),
                },
            );
            if !repeating.is_empty() || root_rep {
                let is_ignored = ignored_collection.is_some_and(|ignored| {
                    ignored.source == source_path.source && ignored.path == repeating
                });
                if !is_ignored {
                    state.repeated_deps.push((source_path.source, repeating));
                }
            }
            continue;
        }
        if let Some((row_source, gates)) = builder.constructed_array_exception_source(feed) {
            if is_per_item_dynamic_secondary_source(builder, row_source.source) {
                return Err(PER_ITEM_DYNAMIC_SECONDARY);
            }
            state.used_gates.extend(gates);
            let is_ignored = ignored_collection.is_some_and(|ignored| {
                ignored.source == row_source.source && ignored.path == row_source.path
            });
            if !is_ignored {
                state
                    .repeated_deps
                    .push((row_source.source, row_source.path));
            }
            continue;
        }
        if builder
            .intermediates
            .iter()
            .any(|v| is_terminal_item(v) && v.output_keys.contains(&feed))
        {
            return Err(UNSUPPORTED_SEQUENCE_CONTROL);
        }
        if let Some(intermediate) = builder.intermediate_feed(feed) {
            pending.push(intermediate.feed);
            if let Some(control) = intermediate.control {
                pending.push(control);
            }
            continue;
        }
        let mut matched_variable = false;
        for variable in builder
            .intermediates
            .iter()
            .copied()
            .filter(|component| component.output_keys.contains(&feed))
        {
            matched_variable = true;
            if variable.compute_when_key.is_some() || variable.dynamic_json.is_some() {
                return Err("depends on a dynamic variable that failure rules cannot own");
            }
            if let Some(output_path) = variable.ports.get(&feed) {
                for (key, candidate_path) in &variable.ports {
                    if variable.input_keys.contains(key)
                        && output_path.starts_with(candidate_path)
                        && let Some(&upstream) = builder.edge_from.get(key)
                    {
                        pending.push(upstream);
                    }
                }
            }
        }
        if matched_variable {
            continue;
        }
        let Some(&idx) = builder.fn_by_output.get(&feed) else {
            continue;
        };
        let component = &builder.fn_components[idx];
        if let Some((f_nodes, f_pred, _)) = is_singleton_scalar_filter(builder, idx, feed) {
            pending.push(f_nodes);
            pending.push(f_pred);
            continue;
        }
        if is_filter(component)
            || is_sequence_window(component)
            || is_sort(component)
            || is_distinct_values(component)
            || is_db_where(component)
            || is_sequence_producer(component)
            || is_group_into_blocks(component)
            || is_group_starting_with(component)
            || is_group_adjacent(component)
            || is_group_ending_with(component)
            || (component.library == "core" && component.kind == 5 && component.name == "group-by")
        {
            return Err(UNSUPPORTED_SEQUENCE_CONTROL);
        }
        if component.kind == 5 && aggregate_op(&component.name).is_some() {
            // An aggregate reduces its own `items` input internally; only its
            // parent-context (pos 0 when 2+ pins) and optional arg (pos 2)
            // participate in the outer item frame.
            if component.inputs.len() >= 2
                && let Some(ctx_feed) = builder.input_feed(idx, 0)
            {
                pending.push(ctx_feed);
            }
            if let Some(arg_feed) = builder.input_feed(idx, 2) {
                pending.push(arg_feed);
            }
            continue;
        }
        for input in component.inputs.iter().flatten() {
            if let Some(&upstream) = builder.edge_from.get(input) {
                pending.push(upstream);
            }
        }
    }
    Ok(())
}

fn has_repeated_sequence_dependency(builder: &GraphBuilder<'_>, index: usize) -> Option<bool> {
    let component = builder.fn_components.get(index)?;
    for input in component.inputs.iter().flatten() {
        let Some(feed) = builder.edge_from.get(input) else {
            continue;
        };
        let dependencies = builder.scalar_dependencies(*feed)?;
        for dependency in dependencies {
            let schema = &builder.sources.get(dependency.source)?.schema;
            let (collection, _) = split_at_innermost_repeating(schema, &dependency.path);
            if !collection.is_empty() || root_is_repeated(builder, &dependency) {
                return Some(true);
            }
        }
    }
    Some(false)
}

fn root_is_repeated(builder: &GraphBuilder<'_>, source: &SourcePath) -> bool {
    let Some(component) = builder.sources.get(source.source) else {
        return false;
    };
    component.schema.repeating
        || component.options.local_xml_file_set
        || matches!(
            component.format,
            ComponentFormat::Csv | ComponentFormat::Xlsx
        )
}

fn warn(builder: &mut GraphBuilder<'_>, name: &str, reason: &str) {
    let name = if name.trim().is_empty() {
        "exception"
    } else {
        name
    };
    builder
        .warnings
        .push(format!("skipped exception `{name}`: {reason}"));
}
