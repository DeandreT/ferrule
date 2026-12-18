use std::collections::{BTreeMap, BTreeSet};

use ir::{SchemaKind, Value, XML_TYPE_FIELD};
use mapping::{IterationOutput, Node, NodeId, ScopeConstruction, SequenceWindow};

use super::db_query::materialize_query_windows;
use super::graph::GraphBuilder;
use super::group_projection::{GroupProjectionPlan, GroupProjectionStep, TargetIteration};
use super::iteration::{SequenceWindowFeed, split_at_innermost_repeating};
use super::schema::{
    ComponentFormat, SchemaComponent, collect_matching_scalar_paths, schema_node_at,
};
use super::scope::{BindingOccurrence, IterationNodes, ScopeBuilder, TargetLeaf};
use super::source::SourcePath;

mod branch_owners;
#[path = "conditional_group_driver.rs"]
mod conditional_group_driver;
mod edi_presence;
mod implicit_branches;
mod sparse_child;
use branch_owners::{BindingOrigins, DeclaredBranch, DeclaredBranches};
#[cfg(test)]
pub(super) use implicit_branches::{
    json_frame_anchor, json_scalar_leaf, ordinary_scalar_domain_node, plain_schema,
    value_map_domain_node,
};
#[cfg(test)]
pub(super) use sparse_child::{framed_source_step, plain_source_group};

pub(super) fn csv_raw_authority(
    structure: &roxmltree::Node<'_, '_>,
    feeds: &std::collections::BTreeMap<u32, u32>,
) -> bool {
    implicit_branches::csv_raw_authority(structure, feeds)
}

pub(super) fn build(
    iterations: Vec<TargetIteration>,
    target: &SchemaComponent,
    bindings: &mut Vec<(TargetLeaf, u32, u32)>,
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
) -> Vec<Vec<String>> {
    let connected: BTreeSet<Vec<String>> = bindings
        .iter()
        .map(|(target, _, _)| target.path())
        .collect();
    let mut skipped: Vec<_> = builder.rejected_join_paths.iter().cloned().collect();
    let mut claimed_bindings = BTreeSet::new();
    let mut declared_branches = DeclaredBranches::default();
    let explicit_iterations = iterations.clone();
    let mut presence_paths = BTreeSet::new();
    let mut singular_json_feeds = BTreeMap::new();
    for iteration in iterations {
        if let Some(lowered) = conditional_group_driver::build(
            &iteration,
            target,
            bindings,
            builder,
            scopes,
            &mut claimed_bindings,
            &mut declared_branches,
        ) {
            presence_paths.insert(iteration.target_path.clone());
            if lowered {
                continue;
            }
        }
        if iteration.additional_feeds.is_empty() {
            if sparse_child::build(
                &iteration,
                target,
                bindings,
                builder,
                scopes,
                &mut declared_branches,
            ) {
                if target.format == ComponentFormat::Edi
                    && iteration.target_port.is_some_and(|input| {
                        edi_presence::sole_connected_declared_clone(
                            target,
                            &iteration.target_path,
                            input,
                            builder,
                        )
                        .is_some()
                    })
                {
                    presence_paths.insert(iteration.target_path.clone());
                }
            } else {
                let warnings_before = builder.warnings.len();
                let skipped_before = skipped.len();
                let target_path = iteration.target_path.clone();
                let target_port = iteration.target_port;
                // Refused candidates leave every builder and ownership value
                // unchanged; retain the ordinary import/fallback behavior.
                build_one_with_singular_feeds(
                    iteration,
                    target,
                    &connected,
                    builder,
                    scopes,
                    &mut skipped,
                    &mut singular_json_feeds,
                );
                if target.format == ComponentFormat::Edi
                    && builder.warnings.len() == warnings_before
                    && skipped.len() == skipped_before
                    && target_port.is_some_and(|input| {
                        edi_presence::sole_connected_declared_clone(
                            target,
                            &target_path,
                            input,
                            builder,
                        )
                        .is_some()
                    })
                    && scopes.scope(&target_path).is_some()
                {
                    presence_paths.insert(target_path);
                }
            }
        } else {
            build_concatenated(
                iteration,
                target,
                bindings,
                builder,
                scopes,
                &mut skipped,
                &mut claimed_bindings,
                &mut declared_branches,
            );
        }
    }
    implicit_branches::build(
        target,
        bindings,
        &explicit_iterations,
        builder,
        scopes,
        &mut claimed_bindings,
        &mut declared_branches,
        &presence_paths,
    );
    declared_branches.distribute(&mut scopes.root, &mut builder.warnings);
    let mut index = 0;
    bindings.retain(|_| {
        let keep = !claimed_bindings.contains(&index);
        index += 1;
        keep
    });
    skipped
}

#[allow(clippy::too_many_arguments)]
fn build_concatenated(
    iteration: TargetIteration,
    target: &SchemaComponent,
    bindings: &[(TargetLeaf, u32, u32)],
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
    skipped: &mut Vec<Vec<String>>,
    claimed_bindings: &mut BTreeSet<usize>,
    declared_branches: &mut DeclaredBranches,
) {
    let target_path = iteration.target_path.clone();
    let feeds = std::iter::once((
        iteration.feed,
        iteration.target_port,
        iteration.projects_whole_group,
    ))
    .chain(
        iteration
            .additional_feeds
            .iter()
            .map(|(feed, target_port, copy_all)| (*feed, Some(*target_port), *copy_all)),
    )
    .collect::<Vec<_>>();
    let branch_depth = feeds
        .iter()
        .filter_map(|(_, branch, _)| branch.and_then(|branch| marker_depth(target, branch)))
        .next();
    if iteration.output == IterationOutput::Repeated
        && let Some(branch_depth) = branch_depth
        && feeds.iter().all(|(_, branch, _)| {
            branch.is_some_and(|branch| marker_depth(target, branch) == Some(branch_depth))
        })
    {
        build_ordered_branches(
            iteration,
            feeds,
            branch_depth,
            target,
            bindings,
            builder,
            scopes,
            skipped,
            claimed_bindings,
            declared_branches,
        );
        return;
    }
    let branch_ports = feeds
        .iter()
        .filter_map(|(_, target_port, _)| *target_port)
        .collect::<BTreeSet<_>>();
    let mut segments = Vec::with_capacity(feeds.len());
    let mut declared = Vec::with_capacity(feeds.len());
    let mut complete_lineages = true;
    let mut segment_binding_indices = BTreeSet::new();
    for (feed, target_port, projects_whole_group) in feeds {
        let branch_bindings = target_port.map_or_else(Vec::new, |target_port| {
            bindings
                .iter()
                .enumerate()
                .filter(|(_, (binding, _, input))| {
                    let path = binding.path();
                    if path.len() <= target_path.len() || !path.starts_with(&target_path) {
                        return false;
                    }
                    let owners = target
                        .input_ancestors
                        .get(input)
                        .into_iter()
                        .flatten()
                        .filter(|ancestor| branch_ports.contains(ancestor))
                        .copied()
                        .collect::<Vec<_>>();
                    owners.is_empty() || owners == [target_port]
                })
                .map(|(index, _)| index)
                .collect::<Vec<_>>()
        });
        let connected = branch_bindings
            .iter()
            .map(|index| bindings[*index].0.path())
            .collect::<BTreeSet<_>>();
        let lineage = target_port.and_then(|port| branch_owners::lineage(target, port));
        let anchors = match &lineage {
            Some(lineage) => {
                declared_branches.enclosing_anchors(&target_path, lineage, &scopes.anchors)
            }
            None => Some(scopes.anchors.clone()),
        };
        let Some(anchors) = anchors else {
            builder.warnings.push(format!(
                "nested cloned target `{}` has ambiguous declared ancestor ownership; iteration skipped",
                target_path.join("/")
            ));
            skipped.push(target_path);
            return;
        };
        let mut segment_builder = ScopeBuilder::new(anchors);
        let mut segment_skipped = Vec::new();
        build_one(
            TargetIteration {
                target_path: target_path.clone(),
                feed,
                target_port,
                additional_feeds: Vec::new(),
                output: iteration.output,
                projects_whole_group,
                join: iteration.join,
            },
            target,
            &connected,
            builder,
            &mut segment_builder,
            &mut segment_skipped,
        );
        let mut origins = BindingOrigins::new();
        for index in &branch_bindings {
            let (binding, feed, input) = &bindings[*index];
            let path = binding.path();
            let active_anchor = segment_builder.enclosing_anchor(&path);
            if let Some(node) = builder.binding_node_at_anchor(*feed, &path, &active_anchor) {
                origins.entry((path, node)).or_default().insert(*index);
                segment_builder.add_binding(
                    binding.clone(),
                    node,
                    BindingOccurrence::authored(target, *input),
                );
            }
        }
        let Some(mut segment) = take_scope(&mut segment_builder.root, &target_path) else {
            if !segment_skipped.iter().any(|path| path == &target_path) {
                skipped.push(target_path.clone());
            }
            return;
        };
        if !segment_skipped.is_empty() {
            skipped.extend(segment_skipped);
            return;
        }
        segment.target_field.clear();
        if let Some(lineage) = lineage {
            declared.push(DeclaredBranch {
                lineage,
                anchors: segment_builder.anchors,
                bindings: origins,
            });
        } else {
            complete_lineages = false;
        }
        segments.push(segment);
        segment_binding_indices.extend(branch_bindings);
    }
    let mut segments = segments.into_iter();
    let Some(first) = segments.next() else {
        return;
    };
    scopes.add_concatenated(&target_path, first, segments.collect(), iteration.output);
    if complete_lineages {
        declared_branches.record(&target_path, declared);
    }
    claimed_bindings.extend(segment_binding_indices);
}

#[allow(clippy::too_many_arguments)]
fn build_ordered_branches(
    iteration: TargetIteration,
    feeds: Vec<(u32, Option<u32>, bool)>,
    branch_depth: usize,
    target: &SchemaComponent,
    bindings: &[(TargetLeaf, u32, u32)],
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
    skipped: &mut Vec<Vec<String>>,
    claimed_bindings: &mut BTreeSet<usize>,
    declared_branches: &mut DeclaredBranches,
) {
    let target_path = iteration.target_path.clone();
    let feeds = feeds
        .into_iter()
        .filter_map(|(feed, branch, projects_whole_group)| {
            branch.map(|branch| (branch, (feed, projects_whole_group)))
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut branch_bindings = std::collections::BTreeMap::<u32, Vec<usize>>::new();
    let mut shared_bindings = Vec::new();
    for (index, (binding, _, input)) in bindings.iter().enumerate() {
        let path = binding.path();
        if path.len() <= target_path.len() || !path.starts_with(&target_path) {
            continue;
        }
        match marker_at_depth(target, *input, branch_depth) {
            Some(branch) => branch_bindings.entry(branch).or_default().push(index),
            None => shared_bindings.push(index),
        }
    }
    let branches = feeds
        .keys()
        .chain(branch_bindings.keys())
        .copied()
        .collect::<BTreeSet<_>>();
    let mut segments = Vec::with_capacity(branches.len());
    let mut declared = Vec::with_capacity(branches.len());
    let mut segment_binding_indices = BTreeSet::new();
    for branch in branches {
        let owned = branch_bindings.get(&branch).map_or(&[][..], Vec::as_slice);
        let indices = shared_bindings
            .iter()
            .chain(owned)
            .copied()
            .collect::<Vec<_>>();
        let connected = indices
            .iter()
            .map(|index| bindings[*index].0.path())
            .collect::<BTreeSet<_>>();
        let anchors = branch_owners::lineage(target, branch).and_then(|lineage| {
            declared_branches
                .enclosing_anchors(&target_path, &lineage, &scopes.anchors)
                .map(|anchors| (lineage, anchors))
        });
        let Some((lineage, anchors)) = anchors else {
            builder.warnings.push(format!(
                "nested cloned target `{}` has ambiguous declared ancestor ownership; iteration skipped",
                target_path.join("/")
            ));
            skipped.push(target_path);
            return;
        };
        let mut segment_builder = ScopeBuilder::new(anchors);
        let mut segment_skipped = Vec::new();
        if let Some((feed, projects_whole_group)) = feeds.get(&branch) {
            build_one(
                TargetIteration {
                    target_path: target_path.clone(),
                    feed: *feed,
                    target_port: Some(branch),
                    additional_feeds: Vec::new(),
                    output: iteration.output,
                    projects_whole_group: *projects_whole_group,
                    join: iteration.join,
                },
                target,
                &connected,
                builder,
                &mut segment_builder,
                &mut segment_skipped,
            );
        }
        let mut origins = BindingOrigins::new();
        for index in &indices {
            let (binding, feed, input) = &bindings[*index];
            let path = binding.path();
            let active_anchor = segment_builder.enclosing_anchor(&path);
            if let Some(node) = builder.binding_node_at_anchor(*feed, &path, &active_anchor) {
                origins.entry((path, node)).or_default().insert(*index);
                segment_builder.add_binding(
                    binding.clone(),
                    node,
                    BindingOccurrence::authored(target, *input),
                );
            }
        }
        let Some(mut segment) = take_scope(&mut segment_builder.root, &target_path) else {
            if !segment_skipped.iter().any(|path| path == &target_path) {
                skipped.push(target_path.clone());
            }
            return;
        };
        if !segment_skipped.is_empty() {
            skipped.extend(segment_skipped);
            return;
        }
        segment.target_field.clear();
        segment.iteration_output = iteration.output;
        declared.push(DeclaredBranch {
            lineage,
            anchors: segment_builder.anchors,
            bindings: origins,
        });
        segments.push(segment);
        segment_binding_indices.extend(indices);
    }
    let mut segments = segments.into_iter();
    let Some(first) = segments.next() else {
        return;
    };
    scopes.add_concatenated(&target_path, first, segments.collect(), iteration.output);
    declared_branches.record(&target_path, declared);
    claimed_bindings.extend(segment_binding_indices);
}

fn marker_depth(target: &SchemaComponent, marker: u32) -> Option<usize> {
    target.input_ancestors.values().find_map(|ancestors| {
        ancestors
            .iter()
            .filter(|ancestor| !target.input_keys.contains(ancestor))
            .position(|ancestor| *ancestor == marker)
    })
}

fn marker_at_depth(target: &SchemaComponent, input: u32, depth: usize) -> Option<u32> {
    target
        .input_ancestors
        .get(&input)?
        .iter()
        .filter(|ancestor| !target.input_keys.contains(ancestor))
        .nth(depth)
        .copied()
}

fn take_scope(root: &mut mapping::Scope, target_path: &[String]) -> Option<mapping::Scope> {
    let (target, parents) = target_path.split_last()?;
    let mut parent = root;
    for field in parents {
        parent = parent
            .children
            .iter_mut()
            .find(|scope| scope.target_field == *field)?;
    }
    let index = parent
        .children
        .iter()
        .position(|scope| scope.target_field == *target)?;
    Some(parent.children.remove(index))
}

fn unique_constructed_driver(
    target: &SchemaComponent,
    target_path: &[String],
    target_port: Option<u32>,
    feed: u32,
    builder: &GraphBuilder<'_>,
) -> bool {
    // Concatenated occurrences pass a declared branch marker instead of a port.
    // Count connectors within that occurrence, not across its sibling clones.
    // Multiple protocol-wrapper connectors inside one branch remain ambiguous.
    let branch = target_port.filter(|port| !target.input_keys.contains(port));
    if branch.is_some_and(|marker| {
        literal_constant_value(feed, builder).is_none()
            || branch_owners::lineage(target, marker).is_none()
            || target.ambiguous_branch_inputs.iter().any(|key| {
                builder.edge_from.contains_key(key)
                    && target
                        .ports
                        .get(key)
                        .is_some_and(|path| path.starts_with(target_path))
            })
    }) {
        return false;
    }
    let mut candidates = target.ports.iter().filter(|(key, path)| {
        target.input_keys.contains(key)
            && *path == target_path
            && builder.edge_from.contains_key(key)
            && branch.is_none_or(|marker| {
                target
                    .input_ancestors
                    .get(key)
                    .is_some_and(|ancestors| ancestors.contains(&marker))
            })
    });
    candidates.next().is_some_and(|(key, _)| {
        builder.edge_from.get(key) == Some(&feed) && (branch.is_some() || target_port == Some(*key))
    }) && candidates.next().is_none()
}

fn build_one(
    iteration: TargetIteration,
    target: &SchemaComponent,
    connected: &BTreeSet<Vec<String>>,
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
    skipped: &mut Vec<Vec<String>>,
) {
    let mut singular_json_feeds = BTreeMap::new();
    build_one_with_singular_feeds(
        iteration,
        target,
        connected,
        builder,
        scopes,
        skipped,
        &mut singular_json_feeds,
    );
}

#[allow(clippy::too_many_arguments)]
fn build_one_with_singular_feeds(
    iteration: TargetIteration,
    target: &SchemaComponent,
    connected: &BTreeSet<Vec<String>>,
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
    skipped: &mut Vec<Vec<String>>,
    singular_json_feeds: &mut BTreeMap<Vec<String>, u32>,
) {
    let target_path = iteration.target_path;
    let join = iteration.join;
    let singular_json_object = target.format == ComponentFormat::Json
        && iteration.output == IterationOutput::MappedSequence
        && join.is_none();
    if singular_json_object && skipped.iter().any(|prefix| target_path.starts_with(prefix)) {
        return;
    }
    if iteration.output == IterationOutput::Repeated
        && schema_node_at(&target.schema, &target_path)
            .is_some_and(|node| node.repeating && matches!(node.kind, SchemaKind::Group { .. }))
        && super::constructed_variable_driver::declares_constructed_output(iteration.feed, builder)
        && (!super::constructed_variable_driver::uniquely_declared_output(iteration.feed, builder)
            || !super::constructed_variable_driver::unambiguous_record_inputs(
                iteration.feed,
                builder,
            ))
    {
        builder.warnings.push(format!(
            "iteration into `{}` has unproved or competing declared output producers for key {}; skipped",
            target_path.join("/"),
            iteration.feed,
        ));
        builder.warnings.push(format!(
            "iteration into `{}` comes from an unsupported feed; skipped",
            target_path.join("/")
        ));
        skipped.push(target_path);
        return;
    }
    let feed = builder.resolve_iteration_feed(iteration.feed);
    let inherited_filters =
        inherited_structural_filters(target, iteration.target_port, &feed, builder);
    let has_inherited_filter = !inherited_filters.is_empty();
    if singular_json_object
        && !has_inherited_filter
        && singular_json_feeds
            .iter()
            .any(|(ancestor_path, ancestor_feed)| {
                ancestor_path.len() < target_path.len()
                    && target_path.starts_with(ancestor_path)
                    && *ancestor_feed == iteration.feed
            })
    {
        // An enclosing non-repeating JSON object already selected the first
        // surviving item of this exact filtered feed; reuse that item context.
        scopes.ensure_scope(&target_path);
        return;
    }
    if let Some(id) = join {
        match builder.prepare_join_iteration(
            id,
            &target_path,
            iteration.output == IterationOutput::MappedSequence,
            scopes,
        ) {
            super::join::PreparedIteration::Owner => {}
            super::join::PreparedIteration::Projection => {
                let has_connected_descendant = connected
                    .iter()
                    .any(|path| path.len() > target_path.len() && path.starts_with(&target_path));
                if !has_connected_descendant {
                    builder.rejected_join_paths.insert(target_path.clone());
                    builder.warnings.push(format!(
                        "join projection into `{}` has no connected scalar descendants; structural copy is unsupported and was skipped",
                        target_path.join("/")
                    ));
                    skipped.push(target_path);
                } else if feed.has_filter || feed.has_sort || feed.has_windows() {
                    builder.rejected_join_paths.insert(target_path.clone());
                    if builder.warned_join_controls.insert(id) {
                        builder.warnings.push(format!(
                            "join projection into `{}` has independent filter, sort, or sequence-window controls; projection skipped",
                            target_path.join("/")
                        ));
                    }
                    skipped.push(target_path);
                }
                return;
            }
            super::join::PreparedIteration::Rejected => {
                skipped.push(target_path);
                return;
            }
        }
    }
    let filter_after_single_first = join.is_none()
        && !has_inherited_filter
        && super::first_presence::is_filter_after_single_first(builder, iteration.feed, &feed);
    if let Some(issue) = feed.order_issue
        && !filter_after_single_first
    {
        builder.warnings.push(format!(
            "sequence into `{}` {issue}; imported using ferrule's sequence order",
            target_path.join("/")
        ));
    }
    let source_path = builder.iteration_source_path(&feed);
    let scope_source = source_path.as_ref().map(|source_path| {
        let structural_source = builder
            .schema_node(source_path)
            .is_some_and(|node| matches!(node.kind, SchemaKind::Group { .. }));
        if iteration.output == IterationOutput::MappedSequence || structural_source {
            builder
                .sources
                .get(source_path.source)
                .map(|source| super::source::SourcePath {
                    source: source_path.source,
                    path: split_at_innermost_repeating(&source.schema, &source_path.path).0,
                })
                .unwrap_or_else(|| source_path.clone())
        } else {
            source_path.clone()
        }
    });
    if singular_json_object && let Some(scope_source) = &scope_source {
        let enclosing_has_iteration = scopes
            .anchors
            .keys()
            .any(|path| path.len() < target_path.len() && target_path.starts_with(path));
        let enclosing_anchor = scopes.enclosing_anchor(&target_path);
        let context = builder.context_path(scope_source);
        let enclosing_is_extra_source = enclosing_anchor.first().is_some_and(|first| {
            builder
                .source_names
                .iter()
                .skip(1)
                .any(|name| name == first)
        });
        let same_source_enclosing = enclosing_has_iteration
            && if scope_source.source == 0 {
                !enclosing_is_extra_source
            } else {
                builder
                    .source_names
                    .get(scope_source.source)
                    .is_some_and(|name| enclosing_anchor.first() == Some(name))
            };
        let strict_descendant =
            context.starts_with(&enclosing_anchor) && context.len() > enclosing_anchor.len();
        if same_source_enclosing && !strict_descendant {
            builder.rejected_join_paths.insert(target_path.clone());
            builder.warnings.push(format!(
                "filtered source into non-repeating JSON object `{}` is unsupported: filtered source does not descend from the enclosing iteration context; group and descendant bindings skipped",
                target_path.join("/")
            ));
            skipped.push(target_path);
            return;
        }
    }
    let iteration_anchor = scope_source.as_ref().map_or_else(
        || scopes.enclosing_anchor(&target_path),
        |source| builder.context_path(source),
    );
    let xml_type_nodes = source_path.as_ref().and_then(|source_path| {
        xml_type_nodes(target, &target_path, source_path, feed.source_key, builder)
    });
    let sequence = feed
        .sequence_component
        .and_then(|index| builder.sequence_expr(index));
    if source_path.is_none() && sequence.is_none() && join.is_none() {
        if iteration.output == IterationOutput::Repeated
            && !has_inherited_filter
            && schema_node_at(&target.schema, &target_path)
                .is_some_and(|node| node.repeating && matches!(node.kind, SchemaKind::Group { .. }))
            && unique_constructed_driver(
                target,
                &target_path,
                iteration.target_port,
                iteration.feed,
                builder,
            )
            && plain_constructed_group_feed(iteration.feed, &feed)
            && super::constructed_variable_driver::uniquely_declared_output(iteration.feed, builder)
        {
            if iteration.projects_whole_group {
                if let Some(fields) = super::constructed_variable_driver::projection(
                    iteration.feed,
                    &target_path,
                    target,
                    builder,
                    scopes,
                ) {
                    let nodes = fields
                        .into_iter()
                        .filter_map(|(field, feed)| {
                            let mut path = target_path.clone();
                            path.push(field);
                            (!connected.contains(&path)).then_some((path, feed))
                        })
                        .map(|(path, feed)| {
                            let anchor = scopes.enclosing_anchor(&path);
                            Some((
                                TargetLeaf::from_path(&path)?,
                                builder.binding_node_at_anchor(feed, &path, &anchor)?,
                            ))
                        })
                        .collect::<Option<Vec<_>>>();
                    if let Some(nodes) = nodes {
                        scopes.ensure_scope(&target_path);
                        for (target, node) in nodes {
                            scopes.add_binding(target, node, BindingOccurrence::Expression);
                        }
                        return;
                    }
                }
            } else if literal_constant_value(iteration.feed, builder).is_some()
                || super::constructed_variable_driver::recognize(
                    iteration.feed,
                    &target_path,
                    builder,
                    scopes,
                )
            {
                // A present constructed value contributes one group in the inherited context.
                // Target cardinality wraps this constructed item as repetition;
                // no source collection or generated-item frame is introduced.
                scopes.ensure_scope(&target_path);
                return;
            }
        }
        if !iteration.projects_whole_group
            && !has_inherited_filter
            && let Some(constructed) = builder.resolve_constructed_array_iteration(iteration.feed)
            && lower_constructed_array_iteration(
                &target_path,
                iteration.output,
                constructed,
                builder,
                scopes,
            )
        {
            return;
        }
        if iteration.output == IterationOutput::Repeated
            && !iteration.projects_whole_group
            && edi_presence::try_lower(
                target,
                &target_path,
                iteration.target_port,
                iteration.feed,
                &feed,
                has_inherited_filter,
                builder,
                scopes,
            )
        {
            return;
        }
        builder.warnings.push(format!(
            "iteration into `{}` comes from an unsupported feed; skipped",
            target_path.join("/")
        ));
        return;
    }
    let mut missing_filter_predicate =
        feed.has_filter && feed.filter_expr.is_none() && feed.udf_filters.is_empty();
    let mut existing_filter = feed.filter_expr.and_then(|key| {
        let node = builder
            .scalar_node_at_anchor(key, &iteration_anchor)
            .map(|node| coerce_nullable_filter_predicate(builder, node));
        missing_filter_predicate |= node.is_none();
        node
    });
    if feed.filter_inverted
        && let Some(filter) = existing_filter
    {
        existing_filter = Some(builder.alloc(Node::Call {
            function: "not".into(),
            args: vec![filter],
        }));
    }
    for (predicate, inverted) in inherited_filters {
        let Some(predicate) =
            predicate.and_then(|key| builder.scalar_node_at_anchor(key, &iteration_anchor))
        else {
            missing_filter_predicate = true;
            continue;
        };
        let mut predicate = coerce_nullable_filter_predicate(builder, predicate);
        if inverted {
            predicate = builder.alloc(Node::Call {
                function: "not".into(),
                args: vec![predicate],
            });
        }
        existing_filter = Some(match existing_filter {
            Some(existing) => builder.alloc(Node::Call {
                function: "and".into(),
                args: vec![existing, predicate],
            }),
            None => predicate,
        });
    }
    for output in &feed.udf_filters {
        let Some(udf_filter) = builder.udf_iteration_filter_node(*output) else {
            missing_filter_predicate = true;
            continue;
        };
        existing_filter = Some(match existing_filter {
            Some(existing) => builder.alloc(Node::Call {
                function: "and".into(),
                args: vec![existing, udf_filter],
            }),
            None => udf_filter,
        });
    }
    if let Some(type_nodes) = &xml_type_nodes {
        existing_filter = Some(match existing_filter {
            Some(existing) => builder.alloc(Node::Call {
                function: "and".into(),
                args: vec![existing, type_nodes.filter],
            }),
            None => type_nodes.filter,
        });
    }
    if let Some(id) = join
        && (feed.has_filter || has_inherited_filter)
        && existing_filter.is_none()
    {
        reject_join_control(
            builder,
            skipped,
            id,
            target_path,
            "has a missing or unsupported filter predicate",
        );
        return;
    }
    if missing_filter_predicate {
        builder.warnings.push(format!(
            "filter feeding `{}` has a missing or unsupported predicate; iteration skipped",
            target_path.join("/")
        ));
        skipped.push(target_path);
        return;
    }
    let database_controls = match builder.apply_db_controls(
        feed.db_where_component,
        source_path.as_ref(),
        existing_filter,
    ) {
        Ok(nodes) => nodes,
        Err(error) => {
            builder.warnings.push(error.warning(&target_path));
            skipped.push(target_path);
            return;
        }
    };
    let mut filter = database_controls.filter;
    let structural_source_path = builder
        .source_abs_path(feed.source_key)
        .map(|mut path| {
            path.path.extend(feed.source_suffix.iter().cloned());
            path
        })
        .filter(|path| {
            source_path.as_ref().is_some_and(|iteration| {
                path.source == iteration.source
                    && path.path.len() > iteration.path.len()
                    && path.path.starts_with(&iteration.path)
            })
        })
        .or_else(|| source_path.clone());
    if let (Some(source_path), Some(scope_source)) = (&structural_source_path, &scope_source)
        && let Some(presence) =
            structural_presence_filter(source_path, scope_source, &iteration_anchor, builder)
    {
        filter = Some(match filter {
            Some(filter) => builder.alloc(Node::Call {
                function: "and".into(),
                args: vec![filter, presence],
            }),
            None => presence,
        });
    }
    let enclosing_anchor = scopes.enclosing_anchor(&target_path);
    if iteration.output == IterationOutput::Repeated
        && join.is_none()
        && sequence.is_none()
        && conditional_group_driver::is_qualified_conditional_repeating_feed(
            feed.source_key,
            &enclosing_anchor,
            &target_path,
            target,
            builder,
            scopes,
        )
    {
        let Some(selected) = builder.scalar_node_at_anchor(feed.source_key, &iteration_anchor)
        else {
            builder.warnings.push(format!(
                "filter feeding `{}` has a missing or unsupported predicate; iteration skipped",
                target_path.join("/")
            ));
            skipped.push(target_path);
            return;
        };
        let presence = builder.alloc(Node::Call {
            function: "exists".into(),
            args: vec![selected],
        });
        filter = Some(match filter {
            Some(existing) => builder.alloc(Node::Call {
                function: "and".into(),
                args: vec![existing, presence],
            }),
            None => presence,
        });
    }
    if filter_after_single_first {
        // `filter(first-items(S, 1), P)` evaluates `P` only on the first
        // candidate and drops every later candidate without evaluating `P`.
        let pos = builder.alloc(Node::Position {
            collection: Vec::new(),
        });
        let one = builder.alloc(Node::Const {
            value: Value::Int(1),
        });
        let is_first = builder.alloc(Node::Call {
            function: "equal".into(),
            args: vec![pos, one],
        });
        let no = builder.alloc(Node::Const {
            value: Value::Bool(false),
        });
        filter = Some(match filter {
            Some(predicate) => builder.alloc(Node::If {
                condition: is_first,
                then: predicate,
                else_: no,
            }),
            None => is_first,
        });
    }
    if !database_controls.windows.is_empty()
        && (feed.db_where_component.is_some()
            || feed.has_filter
            || has_inherited_filter
            || feed.has_key_grouping
            || feed.has_start_grouping
            || feed.has_adjacent_grouping
            || feed.has_end_grouping
            || feed.has_block_grouping
            || feed.distinct_key.is_some()
            || feed.has_sort
            || feed.has_windows()
            || feed.order_issue.is_some())
    {
        builder.warnings.push(format!(
            "database row-window clause feeding `{}` is followed by sequence controls whose order cannot be represented exactly; iteration skipped",
            target_path.join("/")
        ));
        skipped.push(target_path);
        return;
    }
    let distinct = feed
        .distinct_key
        .and_then(|key| builder.scalar_node_at_anchor(key, &iteration_anchor));
    let group = feed
        .group_by_component
        .filter(|_| {
            feed.order_issue.is_none()
                && distinct.is_none()
                && !feed.has_start_grouping
                && !feed.has_adjacent_grouping
                && !feed.has_end_grouping
                && !feed.has_block_grouping
        })
        .and_then(|index| builder.group_by_key_node(index, &iteration_anchor))
        .or_else(|| {
            feed.group_key
                .and_then(|key| builder.scalar_node_at_anchor(key, &iteration_anchor))
        })
        .or(distinct);
    let resolved_block = feed
        .block_size
        .and_then(|key| builder.scalar_node_at_anchor(key, &iteration_anchor));
    let start_group = feed
        .group_starting_with
        .and_then(|key| builder.scalar_node_at_anchor(key, &iteration_anchor))
        .map(|node| coerce_nullable_filter_predicate(builder, node));
    let adjacent_group = feed
        .group_adjacent_by
        .and_then(|key| builder.scalar_node_at_anchor(key, &iteration_anchor));
    let end_group = feed
        .group_ending_with
        .and_then(|key| builder.scalar_node_at_anchor(key, &iteration_anchor))
        .map(|node| coerce_nullable_filter_predicate(builder, node));
    if feed.has_start_grouping && start_group.is_none() {
        builder.warnings.push(format!(
            "group-starting-with feeding `{}` has a missing or unsupported predicate; iteration skipped",
            target_path.join("/")
        ));
        skipped.push(target_path);
        return;
    }
    if feed.has_block_grouping && resolved_block.is_none() {
        builder.warnings.push(format!(
            "group-into-blocks feeding `{}` has a missing or unsupported block-size; iteration skipped",
            target_path.join("/")
        ));
        skipped.push(target_path);
        return;
    }
    if feed.has_adjacent_grouping && adjacent_group.is_none() {
        builder.warnings.push(format!(
            "group-adjacent feeding `{}` has a missing or unsupported key; iteration skipped",
            target_path.join("/")
        ));
        skipped.push(target_path);
        return;
    }
    if feed.has_end_grouping && end_group.is_none() {
        builder.warnings.push(format!(
            "group-ending-with feeding `{}` has a missing or unsupported predicate; iteration skipped",
            target_path.join("/")
        ));
        skipped.push(target_path);
        return;
    }
    let block = resolved_block.filter(|_| {
        group.is_none() && start_group.is_none() && adjacent_group.is_none() && end_group.is_none()
    });
    if let Some(distinct) = distinct {
        let exists = builder.alloc(Node::Call {
            function: "exists".into(),
            args: vec![distinct],
        });
        filter = Some(match filter {
            Some(filter) => builder.alloc(Node::Call {
                function: "and".into(),
                args: vec![filter, exists],
            }),
            None => exists,
        });
    }
    let ordinary_sort = feed
        .sort_keys
        .iter()
        .map(|(key, descending)| {
            key.and_then(|key| builder.scalar_node_at_anchor(key, &iteration_anchor))
                .map(|node| mapping::SortKey {
                    node,
                    descending: *descending,
                })
        })
        .collect::<Option<Vec<_>>>();
    if let Some(id) = join
        && feed.has_sort
        && ordinary_sort.as_ref().is_none_or(Vec::is_empty)
    {
        reject_join_control(
            builder,
            skipped,
            id,
            target_path,
            "has a missing or unsupported sort key",
        );
        return;
    }
    if join.is_none() && feed.has_sort && ordinary_sort.as_ref().is_none_or(Vec::is_empty) {
        builder.warnings.push(format!(
            "sort feeding `{}` has a missing or unsupported key; iteration skipped",
            target_path.join("/")
        ));
        skipped.push(target_path);
        return;
    }
    if ordinary_sort.as_ref().is_some_and(|keys| !keys.is_empty())
        && database_controls.sort.is_some()
    {
        builder.warn_conflicting_db_sort(&target_path);
        skipped.push(target_path);
        return;
    }
    let mut sort_keys = ordinary_sort.unwrap_or_default();
    if let Some(node) = database_controls.sort {
        sort_keys.push(mapping::SortKey {
            node,
            descending: database_controls.descending,
        });
    }
    let primary_sort = sort_keys.first().copied();
    let window_feeds = if filter_after_single_first
        || (iteration.output == IterationOutput::First && feed.has_terminal_default_first())
    {
        &feed.windows[..feed.windows.len() - 1]
    } else {
        feed.windows.as_slice()
    };
    let windows = if !database_controls.windows.is_empty() {
        Some(materialize_query_windows(
            builder,
            &database_controls.windows,
        ))
    } else {
        materialize_windows(builder, window_feeds, &iteration_anchor)
    };
    if let Some(id) = join
        && feed.has_windows()
        && windows.is_none()
    {
        reject_join_control(
            builder,
            skipped,
            id,
            target_path,
            "has an unsupported sequence-window bound",
        );
        return;
    }
    if join.is_none() && feed.has_windows() && windows.is_none() {
        builder.warnings.push(format!(
            "sequence window feeding `{}` has a missing or unsupported bound; iteration skipped",
            target_path.join("/")
        ));
        skipped.push(target_path);
        return;
    }
    let mut windows = windows.unwrap_or_default();
    if singular_json_object && !filter_after_single_first && !feed.has_terminal_default_first() {
        let one = builder.alloc(Node::Const {
            value: Value::Int(1),
        });
        windows.push(SequenceWindow::First { count: one });
    }
    let post_group_filter = if feed.filter_after_grouping {
        filter.take()
    } else {
        None
    };
    let nodes = IterationNodes {
        filter,
        post_group_filter,
        group_by: group,
        group_starting_with: start_group,
        group_adjacent_by: adjacent_group,
        group_ending_with: end_group,
        group_into_blocks: block,
        sort_by: primary_sort.map(|key| key.node),
        sort_descending: primary_sort.is_some_and(|key| key.descending),
        sort_then_by: sort_keys.into_iter().skip(1).collect(),
        sort_filter_order: feed.sort_filter_order,
        windows,
    };
    let copies_current_source =
        source_path.as_ref() == scope_source.as_ref() && join.is_none() && sequence.is_none();
    if let Some(id) = join {
        let Some(plan) = builder.join_plan(id) else {
            skipped.push(target_path);
            return;
        };
        scopes.add_join(&target_path, id, plan, nodes, iteration.output);
        project_join_branch(
            target,
            &target_path,
            feed.source_key,
            connected,
            builder,
            scopes,
        );
    } else if let Some(sequence) = sequence {
        scopes.add_sequence(&target_path, sequence, nodes, iteration.output);
    } else if let Some(scope_source) = &scope_source {
        let context = builder.context_path(scope_source);
        scopes.add_iteration(&target_path, &context, nodes, iteration.output);
        builder.record_scope_projection(iteration.feed, &context, &target_path);
        if singular_json_object {
            singular_json_feeds.insert(target_path.clone(), iteration.feed);
        }
    }
    if feed.projects_whole_group || iteration.projects_whole_group {
        project_whole_group(
            target,
            &target_path,
            source_path.as_ref(),
            copies_current_source,
            &feed.projections,
            connected,
            builder,
            scopes,
        );
    }
    project_connected_fields(
        target,
        &target_path,
        &feed.projections,
        connected,
        builder,
        scopes,
    );
    if let Some(type_value) = xml_type_nodes.and_then(|nodes| nodes.target_value) {
        let mut marker_path = target_path;
        marker_path.push(XML_TYPE_FIELD.to_string());
        if let Some(target) = TargetLeaf::from_path(&marker_path) {
            scopes.add_binding(target, type_value, BindingOccurrence::Expression);
        }
    }
}

fn plain_constructed_group_feed(output: u32, feed: &super::iteration::IterationFeed) -> bool {
    !(feed.source_key != output
        || feed.computed_source.is_some()
        || feed.sequence_component.is_some()
        || feed.db_where_component.is_some()
        || !feed.source_suffix.is_empty()
        || feed.has_filter
        || feed.filter_expr.is_some()
        || !feed.udf_filters.is_empty()
        || feed.has_key_grouping
        || feed.has_start_grouping
        || feed.has_adjacent_grouping
        || feed.has_end_grouping
        || feed.has_block_grouping
        || feed.distinct_key.is_some()
        || feed.has_sort
        || feed.has_windows()
        || feed.order_issue.is_some()
        || feed.projects_whole_group
        || !feed.projections.is_empty())
}

pub(super) fn literal_constant_value(output: u32, builder: &GraphBuilder<'_>) -> Option<Value> {
    let component = builder
        .fn_by_output
        .get(&output)
        .map(|index| &builder.fn_components[*index])?;
    if component.library != "core"
        || component.name != "constant"
        || component.kind != 2
        || !component.inputs.is_empty()
        || component.outputs.as_slice() != [output]
    {
        return None;
    }
    let (literal, datatype) = component.constant.as_ref()?;
    if !matches!(
        datatype.as_str(),
        "string" | "boolean" | "integer" | "int" | "long" | "decimal" | "double" | "float"
    ) {
        return None;
    }
    match super::function::parse_constant(literal, datatype) {
        value @ (Value::String(_) | Value::Bool(_) | Value::Int(_)) => Some(value),
        Value::Float(value) if value.is_finite() => Some(Value::Float(value)),
        _ => None,
    }
}

fn materialize_windows(
    builder: &mut GraphBuilder<'_>,
    windows: &[SequenceWindowFeed],
    anchor: &[String],
) -> Option<Vec<SequenceWindow>> {
    let mut materialized = Vec::with_capacity(windows.len());
    for window in windows {
        let count_or_one = |builder: &mut GraphBuilder<'_>, feed: Option<u32>| match feed {
            Some(key) => builder.scalar_node_at_anchor(key, anchor),
            None => Some(builder.alloc(Node::Const {
                value: Value::Int(1),
            })),
        };
        materialized.push(match *window {
            SequenceWindowFeed::SkipFirst { count } => SequenceWindow::SkipFirst {
                count: count_or_one(builder, count)?,
            },
            SequenceWindowFeed::First { count } => SequenceWindow::First {
                count: count_or_one(builder, count)?,
            },
            SequenceWindowFeed::From { position } => SequenceWindow::From {
                position: builder.scalar_node_at_anchor(position?, anchor)?,
            },
            SequenceWindowFeed::FromTo { first, last } => SequenceWindow::FromTo {
                first: builder.scalar_node_at_anchor(first?, anchor)?,
                last: builder.scalar_node_at_anchor(last?, anchor)?,
            },
            SequenceWindowFeed::Last { count } => SequenceWindow::Last {
                count: count_or_one(builder, count)?,
            },
        });
    }
    Some(materialized)
}

fn structural_presence_filter(
    source_path: &SourcePath,
    scope_source: &SourcePath,
    active_anchor: &[String],
    builder: &mut GraphBuilder<'_>,
) -> Option<NodeId> {
    if source_path.source != scope_source.source
        || source_path.path == scope_source.path
        || !source_path.path.starts_with(&scope_source.path)
    {
        return None;
    }
    let format = builder.sources.get(source_path.source)?.format;
    if !matches!(format, ComponentFormat::Edi | ComponentFormat::FlexText) {
        return None;
    }
    let source_node = builder.schema_node(source_path)?;
    if source_node.repeating {
        return None;
    }
    let absolute_paths = match &source_node.kind {
        SchemaKind::Scalar { .. } | SchemaKind::ScalarUnion { .. } => {
            vec![source_path.clone()]
        }
        SchemaKind::Group { .. } => {
            let mut relative_paths = Vec::new();
            collect_matching_scalar_paths(
                source_node,
                source_node,
                &mut Vec::new(),
                &mut relative_paths,
            );
            relative_paths
                .into_iter()
                .map(|relative| {
                    let mut path = source_path.path.clone();
                    path.extend(relative);
                    SourcePath {
                        source: source_path.source,
                        path,
                    }
                })
                .collect()
        }
    };

    absolute_paths
        .into_iter()
        .try_fold(None, |presence, path| {
            let field = builder.source_field_at_anchor(&path, active_anchor)?;
            let exists = builder.alloc(Node::Call {
                function: "exists".into(),
                args: vec![field],
            });
            Some(Some(match presence {
                Some(presence) => builder.alloc(Node::Call {
                    function: "or".into(),
                    args: vec![presence, exists],
                }),
                None => exists,
            }))
        })?
}

fn project_join_branch(
    target: &SchemaComponent,
    target_path: &[String],
    branch_port: u32,
    connected: &BTreeSet<Vec<String>>,
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
) {
    let Some(target_group) = schema_node_at(&target.schema, target_path) else {
        return;
    };
    for (relative, node) in builder.join_branch_fields(branch_port, target_group) {
        let mut target_leaf = target_path.to_vec();
        target_leaf.extend(relative);
        let has_explicit_descendant = target.ports.iter().any(|(port, path)| {
            path.len() > target_path.len()
                && target_leaf.starts_with(path)
                && builder.edge_from.contains_key(port)
        });
        if connected.contains(&target_leaf) || has_explicit_descendant {
            continue;
        }
        if let Some(target) = TargetLeaf::from_path(&target_leaf) {
            let node = builder.alloc(node);
            scopes.add_binding(target, node, BindingOccurrence::Expression);
        }
    }
}

fn inherited_structural_filters(
    target: &SchemaComponent,
    target_port: Option<u32>,
    feed: &super::iteration::IterationFeed,
    builder: &GraphBuilder<'_>,
) -> Vec<(Option<u32>, bool)> {
    let Some(target_port) = target_port else {
        return Vec::new();
    };
    let Some(source) = builder.iteration_source_path(feed) else {
        return Vec::new();
    };
    target
        .input_ancestors
        .get(&target_port)
        .into_iter()
        .flatten()
        .filter_map(|ancestor| builder.edge_from.get(ancestor))
        .filter_map(|ancestor_feed| {
            let control = builder.resolve_iteration_feed(*ancestor_feed);
            if !control.has_filter || !control.udf_filters.is_empty() {
                return None;
            }
            let ancestor_source = builder.iteration_source_path(&control)?;
            (ancestor_source.source == source.source
                && source.path.starts_with(&ancestor_source.path)
                && ancestor_source.path.len() < source.path.len())
            .then_some((control.filter_expr, control.filter_inverted))
        })
        .collect()
}

struct XmlTypeNodes {
    filter: mapping::NodeId,
    target_value: Option<mapping::NodeId>,
}

fn xml_type_nodes(
    target: &SchemaComponent,
    target_path: &[String],
    source_path: &super::source::SourcePath,
    source_port: u32,
    builder: &mut GraphBuilder<'_>,
) -> Option<XmlTypeNodes> {
    let type_name = builder.xml_type_conditions.get(&source_port)?.clone();
    let source_group = builder.schema_node(source_path)?;
    let target_group = schema_node_at(&target.schema, target_path)?;
    if !source_group
        .alternatives()
        .iter()
        .any(|alternative| alternative.name == type_name)
    {
        return None;
    }
    let mut marker_path = source_path.clone();
    marker_path.path.push(XML_TYPE_FIELD.to_string());
    let marker = builder.source_field_at(&marker_path)?;
    let target_has_type = target_group
        .alternatives()
        .iter()
        .any(|alternative| alternative.name == type_name);
    let expected = builder.alloc(Node::Const {
        value: Value::String(type_name),
    });
    let filter = builder.alloc(Node::Call {
        function: "equal".into(),
        args: vec![marker, expected],
    });
    let target_value = target_has_type.then_some(expected);
    Some(XmlTypeNodes {
        filter,
        target_value,
    })
}

fn reject_join_control(
    builder: &mut GraphBuilder<'_>,
    skipped: &mut Vec<Vec<String>>,
    join: mapping::JoinId,
    target_path: Vec<String>,
    reason: &str,
) {
    builder.rejected_join_paths.insert(target_path.clone());
    if builder.warned_join_controls.insert(join) {
        builder.warnings.push(format!(
            "join feeding `{}` {reason}; iteration skipped",
            target_path.join("/")
        ));
    }
    skipped.push(target_path);
}

#[allow(clippy::too_many_arguments)]
fn project_whole_group(
    target: &SchemaComponent,
    target_path: &[String],
    source_path: Option<&super::source::SourcePath>,
    copies_current_source: bool,
    projections: &std::collections::BTreeMap<Vec<String>, u32>,
    connected: &BTreeSet<Vec<String>>,
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
) {
    let Some(source_path) = source_path else {
        return;
    };
    let (Some(source_group), Some(target_group)) = (
        builder.schema_node(source_path),
        schema_node_at(&target.schema, target_path),
    ) else {
        return;
    };
    let has_connected_descendant = connected
        .iter()
        .any(|path| path.len() > target_path.len() && path.starts_with(target_path));
    let scope = scopes.ensure_scope(target_path);
    let exact_uncontrolled_copy = copies_current_source
        && matches!(source_group.kind, SchemaKind::Group { .. })
        && source_group.kind == target_group.kind
        && projections.is_empty()
        && !has_connected_descendant
        && scope.filter.is_none()
        && scope.group_by.is_none()
        && scope.group_starting_with.is_none()
        && scope.group_adjacent_by.is_none()
        && scope.group_ending_with.is_none()
        && scope.group_into_blocks.is_none()
        && scope.sort_by.is_none()
        && scope.windows.is_empty()
        && scope.bindings.is_empty()
        && scope.children.is_empty()
        && scope.dynamic_bindings.is_empty()
        && scope.dynamic_children.is_empty()
        && !scope.merge_dynamic_fields;
    if exact_uncontrolled_copy {
        scope.construction = ScopeConstruction::CopyCurrentSource;
        return;
    }
    for step in GroupProjectionPlan::between(source_group, target_group).into_ordered_steps() {
        match step {
            GroupProjectionStep::BindScalar(relative) => {
                let mut target_leaf = target_path.to_vec();
                target_leaf.extend(relative.iter().cloned());
                if connected.contains(&target_leaf) || projections.contains_key(&relative) {
                    continue;
                }
                let mut source_leaf = source_path.clone();
                source_leaf.path.extend(relative);
                if let (Some(target), Some(node)) = (
                    TargetLeaf::from_path(&target_leaf),
                    builder.source_field_at(&source_leaf),
                ) {
                    scopes.add_binding(target, node, BindingOccurrence::Expression);
                }
            }
            GroupProjectionStep::CopyRepeatedGroup(relative) => {
                let mut target_collection = target_path.to_vec();
                target_collection.extend(relative.iter().cloned());
                if connected.iter().any(|path| {
                    path.len() > target_collection.len() && path.starts_with(&target_collection)
                }) {
                    continue;
                }
                let mut source_collection = source_path.clone();
                source_collection.path.extend(relative);
                builder.note_framed_prefixes(&source_collection);
                scopes.add_copy_iteration(
                    &target_collection,
                    &builder.context_path(&source_collection),
                );
            }
            GroupProjectionStep::UnsupportedRepetition => {}
        }
    }
}

fn project_connected_fields(
    target: &SchemaComponent,
    target_path: &[String],
    projections: &std::collections::BTreeMap<Vec<String>, u32>,
    connected: &BTreeSet<Vec<String>>,
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
) {
    let mut paths = Vec::new();
    if let Some(target_group) = schema_node_at(&target.schema, target_path) {
        collect_matching_scalar_paths(target_group, target_group, &mut Vec::new(), &mut paths);
    }
    for relative in paths {
        let Some(feed) = projections.get(&relative) else {
            continue;
        };
        let mut target_leaf = target_path.to_vec();
        target_leaf.extend(relative);
        if connected.contains(&target_leaf)
            || !schema_node_at(&target.schema, &target_leaf).is_some_and(|node| node.is_scalar())
        {
            continue;
        }
        if let Some(node) = builder.value_node(*feed)
            && let Some(target) = TargetLeaf::from_path(&target_leaf)
        {
            scopes.add_binding(target, node, BindingOccurrence::Expression);
        }
    }
}

fn lower_constructed_array_iteration(
    target_path: &[String],
    output: IterationOutput,
    constructed: super::aggregate::json_count::ConstructedArrayIteration,
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
) -> bool {
    let row_anchor = builder.context_path(&constructed.row_source);
    let enclosing_anchor = scopes.enclosing_anchor(target_path);

    if constructed.is_group_members {
        let parent_has_grouping = (0..target_path.len())
            .rev()
            .find_map(|len| scopes.scope(&target_path[..len]))
            .is_some_and(mapping::Scope::has_grouping);
        if !parent_has_grouping || enclosing_anchor != row_anchor {
            return false;
        }
        scopes.add_iteration(target_path, &row_anchor, IterationNodes::default(), output);
        return true;
    }

    if !enclosing_anchor.is_empty() && !row_anchor.starts_with(&enclosing_anchor) {
        return false;
    }

    let mut candidate = builder.clone();
    let baseline_warnings = candidate.warnings.len();
    candidate.note_framed_prefixes(&constructed.row_source);

    let group_by = match constructed.group_by_key {
        Some(key_feed) => {
            let Some(node) = candidate.scalar_node_at_anchor(key_feed, &row_anchor) else {
                return false;
            };
            Some(node)
        }
        None => None,
    };

    let lower_filters = |builder: &mut GraphBuilder<'_>,
                         filters: &[(u32, bool)]|
     -> Option<Option<mapping::NodeId>> {
        let mut combined: Option<mapping::NodeId> = None;
        for &(pred_feed, exclude) in filters {
            let pred = builder.scalar_node_at_anchor(pred_feed, &row_anchor)?;
            let mut pred = super::json_variable::scalar_lowering::safe_bool_node(builder, pred);
            if exclude {
                pred = builder.alloc(Node::Call {
                    function: "not".into(),
                    args: vec![pred],
                });
            }
            combined = Some(match combined {
                Some(prev) => builder.alloc(Node::Call {
                    function: "and".into(),
                    args: vec![prev, pred],
                }),
                None => pred,
            });
        }
        Some(combined)
    };

    let Some(filter) = lower_filters(&mut candidate, &constructed.row_filters) else {
        return false;
    };
    let Some(post_group_filter) = lower_filters(&mut candidate, &constructed.group_filters) else {
        return false;
    };
    if candidate.warnings.len() != baseline_warnings {
        return false;
    }

    *builder = candidate;
    scopes.add_iteration(
        target_path,
        &row_anchor,
        IterationNodes {
            filter,
            post_group_filter,
            group_by,
            ..IterationNodes::default()
        },
        output,
    );
    true
}

fn coerce_nullable_filter_predicate(
    builder: &mut GraphBuilder<'_>,
    pred: mapping::NodeId,
) -> mapping::NodeId {
    if super::scalar_function::is_nullable_guarded_node(&builder.graph, pred) {
        super::json_variable::scalar_lowering::safe_bool_node(builder, pred)
    } else {
        pred
    }
}

#[cfg(test)]
mod tests {
    use mapping::{Scope, ScopeIteration, ScopeSequence};

    use super::branch_owners::{DeclaredBranch, DeclaredBranches};

    fn sourced(path: &str) -> Scope {
        Scope {
            iteration: ScopeIteration::Source(vec![path.to_string()]),
            ..Scope::default()
        }
    }

    #[test]
    fn nested_branch_sequences_move_into_matching_parent_segments() {
        let mut first_parent = sourced("first-parent");
        first_parent.children.push(Scope {
            target_field: "Child".into(),
            ..Scope::default()
        });
        let mut second_parent = sourced("second-parent");
        second_parent.children.push(Scope {
            target_field: "Child".into(),
            ..Scope::default()
        });
        let mut parent = Scope {
            target_field: "Parent".into(),
            iteration: ScopeIteration::Concatenate(ScopeSequence::new(
                first_parent,
                vec![second_parent],
            )),
            ..Scope::default()
        };
        parent.children.push(Scope {
            target_field: "Child".into(),
            iteration: ScopeIteration::Concatenate(ScopeSequence::new(
                sourced("first-child"),
                vec![sourced("second-child")],
            )),
            ..Scope::default()
        });

        let mut declared = DeclaredBranches::default();
        declared.record(
            &[],
            vec![
                DeclaredBranch {
                    lineage: vec![1],
                    anchors: Default::default(),
                    bindings: Default::default(),
                },
                DeclaredBranch {
                    lineage: vec![2],
                    anchors: Default::default(),
                    bindings: Default::default(),
                },
            ],
        );
        declared.record(
            &["Child".to_string()],
            vec![
                DeclaredBranch {
                    lineage: vec![1, 3],
                    anchors: Default::default(),
                    bindings: Default::default(),
                },
                DeclaredBranch {
                    lineage: vec![2, 4],
                    anchors: Default::default(),
                    bindings: Default::default(),
                },
            ],
        );
        declared.distribute(&mut parent, &mut Vec::new());

        assert!(parent.children.is_empty());
        let sources = parent
            .concatenated()
            .into_iter()
            .flat_map(ScopeSequence::iter)
            .filter_map(|segment| segment.children.first())
            .filter_map(|scope| scope.source().expect("fixture has legacy source selectors"))
            .collect::<Vec<_>>();
        assert_eq!(
            sources,
            [
                ["first-child".to_string()].as_slice(),
                ["second-child".to_string()].as_slice(),
            ]
        );
    }
}
