//! Target field binding controls for a scope.

use egui::Ui;
use mapping::{Binding, Graph, Scope};

use super::lookup_admission;
use super::node_picker::{binding_node_ids_with_policy, binding_node_picker};

pub(super) fn show(
    ui: &mut Ui,
    scope: &mut Scope,
    graph: &Graph,
    target_fields: &[String],
    primary_root_binding: bool,
    policy: lookup_admission::Policy<'_>,
    whole_group_copy: bool,
) {
    let first_binding_node =
        binding_node_ids_with_policy(graph, primary_root_binding, policy).next();
    crate::ui_kit::section(ui, "Bindings", |_| {});
    ui.add_enabled_ui(!whole_group_copy, |ui| {
        if scope.bindings.is_empty() {
            crate::ui_kit::help(ui, "Connect a target field to a graph expression.");
        }
        // A binding added by the keyboard takes focus on its first frame:
        // its fields are the next thing to set, and Add binding is disabled
        // once every target field is bound.
        let focus_new_binding = ui.scope_id().with("focus_new_binding");
        let focus_binding = ui.data_mut(|data| data.remove_temp::<usize>(focus_new_binding));
        let mut remove_idx = None;
        for (i, binding) in scope.bindings.iter_mut().enumerate() {
            ui.push_id(("binding", i), |ui| {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(format!("Binding {}", i + 1));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if crate::ui_kit::icon_button(
                                ui,
                                lucide_icons::Icon::Trash2,
                                "Remove binding",
                                None,
                            )
                            .clicked()
                            {
                                remove_idx = Some(i);
                            }
                        });
                    });
                    crate::ui_kit::form_grid(ui, "binding_fields", |form| {
                        form.row("Target field", |ui| {
                            let target = egui::ComboBox::from_id_salt(("binding_target", i))
                                .selected_text(if binding.target_field.is_empty() {
                                    "Choose field…"
                                } else {
                                    crate::target_xml_type::field_label(&binding.target_field)
                                })
                                .width(ui.available_width().max(80.0))
                                .wrap_mode(egui::TextWrapMode::Truncate)
                                .show_ui(ui, |ui| {
                                    for field in target_fields {
                                        ui.selectable_value(
                                            &mut binding.target_field,
                                            field.clone(),
                                            crate::target_xml_type::field_label(field),
                                        );
                                    }
                                });
                            if focus_binding == Some(i) {
                                target.response.request_focus();
                            }
                        });
                        form.row("Expression", |ui| {
                            binding_node_picker(
                                ui,
                                format!("binding_{i}"),
                                &mut binding.node,
                                graph,
                                primary_root_binding,
                                policy,
                            );
                        });
                    });
                });
            });
        }
        if let Some(i) = remove_idx {
            scope.bindings.remove(i);
        }
        let next_target = target_fields
            .iter()
            .find(|field| {
                field.as_str() != ir::XML_TYPE_FIELD
                    && !scope
                        .bindings
                        .iter()
                        .any(|binding| binding.target_field.as_str() == field.as_str())
            })
            .cloned();
        let add = ui
            .add_enabled(
                first_binding_node.is_some() && next_target.is_some(),
                egui::Button::new("Add binding"),
            )
            .on_disabled_hover_text(if first_binding_node.is_none() {
                "Add a graph expression available to this target before creating a binding"
            } else {
                "Every scalar target field already has a binding"
            });
        if add.clicked()
            && let (Some(node), Some(target_field)) = (first_binding_node, next_target)
        {
            if add.has_focus() {
                let index = scope.bindings.len();
                ui.data_mut(|data| data.insert_temp(focus_new_binding, index));
                ui.ctx().request_repaint();
            }
            scope.bindings.push(Binding { target_field, node });
        }
    });
}
