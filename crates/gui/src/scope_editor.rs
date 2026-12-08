//! Scope tree navigation and editing: pick which scope's bindings/filter/
//! source path you're looking at, then edit them with plain widgets (no
//! drag-and-drop onto the canvas yet -- see the module-level note in
//! `app.rs` for why that's out of scope for this first GUI pass).

use egui::Ui;
#[cfg(test)]
use ir::SchemaNode;
#[cfg(test)]
use mapping::Binding;
use mapping::{Graph, Scope, ScopeConstruction, ScopeIteration};

use crate::path_picker::SourcePathCatalog;

mod bindings_controls;
pub(crate) mod computed_properties;
mod copy_controls;
mod grouping_controls;
mod join_view;
pub(crate) mod lookup_admission;
mod node_picker;
mod output_controls;
pub(crate) mod presence_controls;
mod sort_controls;
mod source_iteration;
mod tree;
mod window_controls;

pub(crate) use copy_controls::{check_static_binding, copied_ancestor_at_path};
#[cfg(test)]
use grouping_controls::{GroupingMode, grouping_mode, set_grouping_mode};
pub(crate) use join_view::computed_join_lines;
#[cfg(test)]
use join_view::{generated_sequence_label, join_condition_label, join_summary};
#[cfg(test)]
use node_picker::node_label;
use node_picker::{
    binding_node_ids, binding_node_ids_with_policy, node_picker_with_policy, picker_label,
};
pub(crate) use node_picker::{binding_replacement_choices, first_node_id, node_picker};
pub(crate) use output_controls::{ScopeOutputProfile, output_profile};
#[cfg(test)]
use tree::MAX_SUBTREE_EXPANSION_GROUPS;
pub(crate) use tree::has_document_collector;
#[cfg(test)]
pub use tree::{ScopeExpansion, ScopeTreeError, StaticChildScopeCandidate};
pub use tree::{
    ScopePath, available_static_child_scopes, binding_target_fields, create_static_child_scope,
    expand_static_target_subtree, remove_child_scope, scope_at_mut, scope_target_chain,
    show_scope_tree,
};
use tree::{scope_at, target_scope_for_path};

fn scope_iterates(scope: &Scope) -> bool {
    scope.iterates()
}

#[derive(Clone, Copy)]
pub(crate) struct ScopeEditorOwner<'a> {
    pub nested: bool,
    pub lookup_context: bool,
    pub primary_root_bindings: bool,
    pub target_xml_types: &'a [String],
    pub target_xml_default: Option<&'a str>,
    pub target_type_editable: bool,
}

/// Edits `scope`'s sequence controls and bindings.
pub(crate) fn show_scope_editor(
    ui: &mut Ui,
    scope: &mut Scope,
    graph: &Graph,
    source_paths: &SourcePathCatalog,
    target_fields: &[String],
    owner: ScopeEditorOwner<'_>,
    output_profile: ScopeOutputProfile,
) -> Option<crate::target_xml_type::Action> {
    lookup_admission::edit(
        ui,
        scope,
        graph,
        source_paths,
        owner.lookup_context,
        |ui, scope| {
            show_scope_editor_inner(
                ui,
                scope,
                graph,
                source_paths,
                target_fields,
                owner,
                output_profile,
            )
        },
    )
}

fn show_scope_editor_inner(
    ui: &mut Ui,
    scope: &mut Scope,
    graph: &Graph,
    source_paths: &SourcePathCatalog,
    target_fields: &[String],
    owner: ScopeEditorOwner<'_>,
    output_profile: ScopeOutputProfile,
) -> Option<crate::target_xml_type::Action> {
    let policy = lookup_admission::Policy::for_scope(source_paths, scope, owner.lookup_context);
    ui.strong(if scope.target_field.is_empty() {
        "Root scope".to_string()
    } else {
        format!("Scope · {}", scope.target_field)
    });

    if matches!(scope.construction, ScopeConstruction::CollectDocuments) {
        ui.label(
            "This scope collects ordered documents; its saved grouping and children are read-only.",
        );
        return None;
    }
    if matches!(scope.construction, ScopeConstruction::CopyCurrentRows) {
        ui.label("This scope writes whole CSV row blocks to named documents; its saved construction is read-only.");
        return None;
    }

    if let ScopeIteration::OwnedSource { source, .. } = &scope.iteration
        && let Some(dynamic) = source_paths.ownership().owned_dynamic_driver(&source.owner)
    {
        ui.label("This scope loads an owned dynamic input; this saved scope is read-only.");
        ui.monospace(format!(
            "loads: {}",
            mapping::describe_owned_collection(source)
        ));
        if let Some(driver) = dynamic.owned_driver() {
            ui.monospace(format!(
                "driver: {}",
                mapping::describe_owned_collection(driver)
            ));
        }
        ui.monospace(format!("document path node: {}", dynamic.node));
        return None;
    }
    if let ScopeIteration::OwnedSource {
        source,
        output_path,
    } = &scope.iteration
        && !source_iteration::owned_editable(scope)
    {
        ui.label("This owned source iteration's construction is not authorable; this saved scope is read-only.");
        ui.monospace(mapping::describe_owned_collection(source));
        if let Some(output_path) = output_path {
            ui.monospace(format!("output path node: {output_path}"));
        }
        if let ScopeConstruction::XmlMixedContent { elements } = &scope.construction {
            ui.monospace(join_view::owned_mixed_construction_label(elements));
        }
        return None;
    }
    if let Some(condition) = scope.presence() {
        ui.label("Constructs zero or one group in the parent item; item controls do not apply.");
        ui.monospace(format!("presence condition node: {condition}"));
        return None;
    }
    if let Some(lines) = scope
        .join()
        .and_then(|(id, plan)| computed_join_lines(id, plan))
    {
        ui.label("Computed join keys are not editable yet; this saved scope is read-only.");
        for line in lines {
            ui.monospace(line);
        }
        return None;
    }
    if let Some((id, plan)) = scope.iteration.owned_join() {
        ui.label("Owned join iteration is unavailable; this saved scope is read-only.");
        ui.monospace(format!("join id: {}", id.get()));
        for (index, source) in plan.sources().enumerate() {
            ui.monospace(format!(
                "input {}: {}",
                index + 1,
                mapping::describe_owned_collection(source.collection())
            ));
        }
        return None;
    }
    let whole_group_copy = matches!(scope.construction, ScopeConstruction::CopyCurrentSource);
    if whole_group_copy {
        copy_controls::show_reason(ui);
    }
    let type_action = crate::target_xml_type::show(
        ui,
        graph,
        scope,
        owner.target_xml_types,
        owner.target_xml_default,
        owner.target_type_editable
            && scope.construction == ScopeConstruction::Constructed
            && scope.concatenated().is_none(),
    );

    output_controls::show(ui, scope, output_profile);

    match &scope.iteration {
        ScopeIteration::OwnedInnerJoin { .. } | ScopeIteration::OptionalPresence { .. } => {
            return None;
        }
        ScopeIteration::Sequence(sequence) => {
            ui.horizontal(|ui| {
                ui.label("Iteration");
                ui.label(format!(
                    "generated ({})",
                    join_view::generated_sequence_label(sequence)
                ));
            });
        }
        ScopeIteration::InnerJoin { id, plan } => {
            join_view::show_inner_join(ui, *id, plan);
        }
        ScopeIteration::Concatenate(segments) => {
            ui.horizontal(|ui| {
                ui.label("Iteration");
                ui.label(format!("{} ordered row segments", segments.len()));
            });
            return type_action;
        }
        ScopeIteration::None
        | ScopeIteration::Source(_)
        | ScopeIteration::DynamicDocuments { .. }
        | ScopeIteration::OwnedSource { .. } => {
            source_iteration::show(ui, scope, source_paths, owner.nested);
        }
    }

    if let Some(mut output_path) = scope.output_path() {
        ui.horizontal(|ui| {
            ui.label("Output path");
            node_picker_with_policy(
                ui,
                "scope_output_path_node",
                &mut output_path,
                graph,
                policy,
            );
        });
        scope.set_output_path(Some(output_path));
    }

    if scope_iterates(scope) {
        grouping_controls::show(
            ui,
            scope,
            graph,
            source_paths,
            owner.lookup_context,
            whole_group_copy,
            policy,
        );

        let policy = lookup_admission::Policy::for_scope(source_paths, scope, owner.lookup_context);
        sort_controls::show(ui, scope, graph, policy);

        window_controls::show(ui, scope, graph, policy);
    }

    // Controls can change the owner in this UI frame; check the edited scope
    // again before offering root expressions for a new or replacement binding.
    let primary_root_binding = owner.primary_root_bindings
        && !owner.nested
        && crate::primary_root_authoring::flat_binding_scope(scope);
    let policy = lookup_admission::Policy::for_scope(source_paths, scope, owner.lookup_context);
    bindings_controls::show(
        ui,
        scope,
        graph,
        target_fields,
        primary_root_binding,
        policy,
        whole_group_copy,
    );
    type_action
}

#[cfg(test)]
#[path = "scope_editor/primary_root_tests.rs"]
mod primary_root_tests;

#[cfg(test)]
#[path = "scope_editor/ui_tests.rs"]
mod ui_tests;

#[cfg(test)]
#[path = "scope_editor/tests.rs"]
mod tests;
