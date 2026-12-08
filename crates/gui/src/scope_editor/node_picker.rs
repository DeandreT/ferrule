//! Graph expression node selection helpers and combo box widgets.

use egui::Ui;
use mapping::{Graph, NodeId, Scope, ScopeConstruction};

use crate::path_picker::SourcePathCatalog;

use super::lookup_admission;

pub(crate) fn first_node_id(graph: &Graph) -> Option<NodeId> {
    binding_node_ids(graph, false).next()
}

pub(super) fn binding_node_ids(
    graph: &Graph,
    primary_root_binding: bool,
) -> impl Iterator<Item = NodeId> + '_ {
    binding_node_ids_with_policy(
        graph,
        primary_root_binding,
        lookup_admission::Policy::default(),
    )
}

pub(super) fn binding_node_ids_with_policy<'a>(
    graph: &'a Graph,
    primary_root_binding: bool,
    policy: lookup_admission::Policy<'a>,
) -> impl Iterator<Item = NodeId> + 'a {
    let unavailable =
        (!primary_root_binding).then(|| crate::primary_root_authoring::dependent_nodes(graph));
    graph.nodes.iter().filter_map(move |(&id, node)| {
        (!matches!(node, mapping::Node::Unconnected)
            && policy.allows(graph, id)
            && unavailable
                .as_ref()
                .is_none_or(|nodes| !nodes.contains(&id)))
        .then_some(id)
    })
}

/// Choices for an explicit replacement outside the inspector. Use its same
/// expression and ownership gates, with ancestors resolved by typed index.
pub(crate) fn binding_replacement_choices(
    project: &mapping::Project,
    ancestors: &[&Scope],
    primary_root: bool,
) -> Vec<NodeId> {
    let Some(scope) = ancestors.last() else {
        return Vec::new();
    };
    if ancestors.iter().any(|scope| {
        matches!(
            scope.construction,
            ScopeConstruction::CollectDocuments
                | ScopeConstruction::CopyCurrentSource
                | ScopeConstruction::CopyCurrentRows
        )
    }) {
        return Vec::new();
    }
    let paths = SourcePathCatalog::new(&project.source, &project.extra_sources)
        .with_primary_source_options(&project.source_options)
        .with_project_ownership(project);
    let receiving = ancestors
        .iter()
        .all(|scope| paths.lookup_binding_supported(scope, &[]));
    let policy = lookup_admission::Policy::for_scope(&paths, scope, receiving);
    if !policy.scope_allowed(&project.graph, scope) {
        return Vec::new();
    }
    binding_node_ids_with_policy(
        &project.graph,
        primary_root && crate::primary_root_authoring::available(project),
        policy,
    )
    .collect()
}

pub(crate) fn node_picker(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    node_id: &mut NodeId,
    graph: &Graph,
) {
    node_picker_with_policy(
        ui,
        id_salt,
        node_id,
        graph,
        lookup_admission::Policy::default(),
    );
}

pub(super) fn node_picker_with_policy(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    node_id: &mut NodeId,
    graph: &Graph,
    policy: lookup_admission::Policy<'_>,
) {
    binding_node_picker(ui, id_salt, node_id, graph, false, policy);
}

pub(super) fn binding_node_picker(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    node_id: &mut NodeId,
    graph: &Graph,
    primary_root_binding: bool,
    policy: lookup_admission::Policy<'_>,
) {
    let current_label = graph.nodes.get(node_id).map_or_else(
        || egui::WidgetText::from("Missing expression"),
        |node| picker_label(ui, node, *node_id),
    );
    if !policy.allows(graph, *node_id) {
        ui.label(current_label)
            .on_hover_text(lookup_admission::READ_ONLY);
        return;
    }
    egui::ComboBox::from_id_salt(id_salt)
        .selected_text(current_label)
        .width(ui.available_width().max(80.0))
        .wrap_mode(egui::TextWrapMode::Truncate)
        .show_ui(ui, |ui| {
            let unavailable = (!primary_root_binding)
                .then(|| crate::primary_root_authoring::dependent_nodes(graph));
            for (&id, node) in &graph.nodes {
                if matches!(node, mapping::Node::Unconnected) {
                    continue;
                }
                let label = picker_label(ui, node, id);
                let allowed = policy.allows(graph, id)
                    && unavailable
                        .as_ref()
                        .is_none_or(|nodes| !nodes.contains(&id));
                let response = ui
                    .add_enabled_ui(allowed, |ui| ui.selectable_value(node_id, id, label))
                    .inner;
                if !allowed {
                    response.on_disabled_hover_text(if !policy.allows(graph, id) {
                        "Owned Lookup expressions require an ungrouped ordinary receiving context."
                    } else {
                        "Primary root expressions can only feed static fields on the flat primary target root"
                    });
                }
            }
        });
}

pub(super) fn node_label(node: &mapping::Node) -> String {
    crate::graph_viewer::readable_node_label(node)
}

pub(super) fn picker_label(ui: &Ui, node: &mapping::Node, id: NodeId) -> egui::WidgetText {
    let font_id = egui::TextStyle::Body.resolve(ui.style());
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &node_label(node),
        0.0,
        egui::TextFormat {
            font_id: font_id.clone(),
            color: ui.visuals().text_color(),
            ..Default::default()
        },
    );
    job.append(
        &format!(" · #{id}"),
        0.0,
        egui::TextFormat {
            font_id,
            color: ui.visuals().weak_text_color(),
            ..Default::default()
        },
    );
    job.into()
}
