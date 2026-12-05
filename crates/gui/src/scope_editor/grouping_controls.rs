//! Filter and grouping controls for iterating scopes.

use egui::Ui;
use mapping::{Graph, NodeId, Scope};

use crate::path_picker::SourcePathCatalog;

use super::{
    binding_node_ids, binding_node_ids_with_policy, lookup_admission, node_picker_with_policy,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GroupingMode {
    None,
    ByKey,
    AdjacentBy,
    StartingWith,
    EndingWith,
    IntoBlocks,
}

impl GroupingMode {
    fn label(self) -> &'static str {
        match self {
            Self::None => "No grouping",
            Self::ByKey => "By key",
            Self::AdjacentBy => "Adjacent keys",
            Self::StartingWith => "Starting predicate",
            Self::EndingWith => "Ending predicate",
            Self::IntoBlocks => "Fixed-size blocks",
        }
    }
}

pub(super) fn grouping_mode(scope: &Scope) -> GroupingMode {
    if scope.group_by.is_some() {
        GroupingMode::ByKey
    } else if scope.group_adjacent_by.is_some() {
        GroupingMode::AdjacentBy
    } else if scope.group_starting_with.is_some() {
        GroupingMode::StartingWith
    } else if scope.group_ending_with.is_some() {
        GroupingMode::EndingWith
    } else if scope.group_into_blocks.is_some() {
        GroupingMode::IntoBlocks
    } else {
        GroupingMode::None
    }
}

pub(super) fn set_grouping_mode(scope: &mut Scope, mode: GroupingMode, first_node: Option<NodeId>) {
    let node_for = |expected| (mode == expected).then_some(first_node).flatten();
    scope.group_by = node_for(GroupingMode::ByKey);
    scope.group_adjacent_by = node_for(GroupingMode::AdjacentBy);
    scope.group_starting_with = node_for(GroupingMode::StartingWith);
    scope.group_ending_with = node_for(GroupingMode::EndingWith);
    scope.group_into_blocks = node_for(GroupingMode::IntoBlocks);
    if mode == GroupingMode::None {
        scope.post_group_filter = None;
    }
}

fn prospective_grouping(
    scope: &Scope,
    mode: GroupingMode,
    graph: &Graph,
    paths: &SourcePathCatalog,
    ancestors: bool,
) -> Option<Scope> {
    let mut proposed = scope.clone();
    if mode == GroupingMode::None {
        set_grouping_mode(&mut proposed, mode, None);
        return lookup_admission::permits_change(graph, scope, &proposed, paths, ancestors)
            .then_some(proposed);
    }
    // Grouping changes the receiving context. Never seed the new control from
    // the old ungrouped choice list, even if its first Lookup is used elsewhere.
    for node in binding_node_ids(graph, false) {
        set_grouping_mode(&mut proposed, mode, Some(node));
        let policy = lookup_admission::Policy::for_scope(paths, &proposed, ancestors);
        if policy.allows(graph, node)
            && lookup_admission::permits_change(graph, scope, &proposed, paths, ancestors)
        {
            return Some(proposed);
        }
    }
    None
}

pub(super) fn show(
    ui: &mut Ui,
    scope: &mut Scope,
    graph: &Graph,
    source_paths: &SourcePathCatalog,
    lookup_context: bool,
    whole_group_copy: bool,
    policy: lookup_admission::Policy<'_>,
) {
    let first_node = binding_node_ids_with_policy(graph, false, policy).next();
    crate::ui_kit::section(ui, "Filter & grouping", |_| {});
    ui.vertical(|ui| {
        let mut has_filter = scope.filter.is_some();
        if ui
            .add_enabled(
                scope.filter.is_some() || first_node.is_some(),
                egui::Checkbox::new(&mut has_filter, "Filter items"),
            )
            .on_disabled_hover_text("Add a graph node before enabling a filter")
            .changed()
        {
            scope.filter = if has_filter { first_node } else { None };
        }
        if let Some(filter) = &mut scope.filter {
            node_picker_with_policy(ui, "filter_node", filter, graph, policy);
        }
    });

    if scope.join().is_none() {
        ui.add_enabled_ui(!whole_group_copy, |ui| {
            ui.vertical(|ui| {
                ui.label("Grouping");
                let mut mode = grouping_mode(scope);
                let previous = mode;
                ui.add_enabled_ui(mode != GroupingMode::None || first_node.is_some(), |ui| {
                    egui::ComboBox::from_id_salt("scope_grouping_mode")
                        .selected_text(mode.label())
                        .show_ui(ui, |ui| {
                            for choice in [
                                GroupingMode::None,
                                GroupingMode::ByKey,
                                GroupingMode::AdjacentBy,
                                GroupingMode::StartingWith,
                                GroupingMode::EndingWith,
                                GroupingMode::IntoBlocks,
                            ] {
                                let allowed = choice == previous
                                    || prospective_grouping(
                                        scope,
                                        choice,
                                        graph,
                                        source_paths,
                                        lookup_context,
                                    )
                                    .is_some();
                                ui.add_enabled_ui(allowed, |ui| {
                                    ui.selectable_value(&mut mode, choice, choice.label());
                                });
                            }
                        });
                })
                .response
                .on_disabled_hover_text("Add a graph node before enabling grouping");
                if mode != previous {
                    if let Some(proposed) =
                        prospective_grouping(scope, mode, graph, source_paths, lookup_context)
                    {
                        *scope = proposed;
                    } else {
                        mode = previous;
                    }
                }
                let group_policy =
                    lookup_admission::Policy::for_scope(source_paths, scope, lookup_context);
                match mode {
                    GroupingMode::None => {}
                    GroupingMode::ByKey => {
                        if let Some(group_by) = &mut scope.group_by {
                            node_picker_with_policy(
                                ui,
                                "group_by_node",
                                group_by,
                                graph,
                                group_policy,
                            );
                        }
                    }
                    GroupingMode::AdjacentBy => {
                        if let Some(group_by) = &mut scope.group_adjacent_by {
                            node_picker_with_policy(
                                ui,
                                "group_adjacent_by_node",
                                group_by,
                                graph,
                                group_policy,
                            );
                        }
                    }
                    GroupingMode::StartingWith => {
                        if let Some(predicate) = &mut scope.group_starting_with {
                            node_picker_with_policy(
                                ui,
                                "group_starting_node",
                                predicate,
                                graph,
                                group_policy,
                            );
                        }
                    }
                    GroupingMode::EndingWith => {
                        if let Some(predicate) = &mut scope.group_ending_with {
                            node_picker_with_policy(
                                ui,
                                "group_ending_node",
                                predicate,
                                graph,
                                group_policy,
                            );
                        }
                    }
                    GroupingMode::IntoBlocks => {
                        if let Some(block_size) = &mut scope.group_into_blocks {
                            node_picker_with_policy(
                                ui,
                                "group_block_size_node",
                                block_size,
                                graph,
                                group_policy,
                            );
                        }
                    }
                }
            });
            if grouping_mode(scope) != GroupingMode::None {
                let policy =
                    lookup_admission::Policy::for_scope(source_paths, scope, lookup_context);
                let first_node = binding_node_ids_with_policy(graph, false, policy).next();
                ui.vertical(|ui| {
                    let mut enabled = scope.post_group_filter.is_some();
                    if ui
                        .add_enabled(
                            enabled || first_node.is_some(),
                            egui::Checkbox::new(&mut enabled, "Filter grouped items"),
                        )
                        .on_disabled_hover_text("Add a graph node before enabling a filter")
                        .changed()
                    {
                        scope.post_group_filter = enabled.then_some(first_node).flatten();
                    }
                    if let Some(filter) = &mut scope.post_group_filter {
                        node_picker_with_policy(
                            ui,
                            "post_group_filter_node",
                            filter,
                            graph,
                            policy,
                        );
                    }
                });
            }
        });
    }
}
