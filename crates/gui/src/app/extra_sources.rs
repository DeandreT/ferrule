use super::*;
use crate::new_mapping::SqliteBoundaryDraft;

#[path = "extra_sources/fixed_width.rs"]
mod fixed_width;

impl FerruleApp {
    pub(super) fn begin_extra_source(&mut self) {
        self.extra_source_draft = Some(ExtraSourceDraft::default());
    }

    pub(super) fn stage_extra_source_schema(&mut self, path: PathBuf) {
        if crate::new_mapping::is_flextext_configuration(&path) {
            match crate::new_mapping::FlexTextBoundaryDraft::from_configuration(path) {
                Ok(flextext) => {
                    let Some(draft) = self.extra_source_draft.as_mut() else {
                        return;
                    };
                    if draft.name.trim().is_empty() {
                        draft.name = flextext.layout().root_name().to_owned();
                    }
                    draft.stage_flextext(flextext);
                    self.status = "loaded source FlexText layout".to_owned();
                    self.diagnostics.clear();
                }
                Err(error) => {
                    self.status = "failed to load source FlexText layout".to_owned();
                    self.diagnostics
                        .error("FlexText layout import failed", format!("{error:#}"));
                }
            }
            return;
        }
        if crate::new_mapping::is_protobuf_schema(&path) {
            match crate::new_mapping::ProtobufBoundaryDraft::from_schema(path) {
                Ok(protobuf) => {
                    let Some(draft) = self.extra_source_draft.as_mut() else {
                        return;
                    };
                    draft.stage_protobuf(protobuf);
                    self.status =
                        "loaded source Protocol Buffers schema; choose a root message".to_owned();
                    self.diagnostics.clear();
                }
                Err(error) => {
                    self.status = "failed to load extra source schema".to_owned();
                    self.diagnostics.error(
                        "Protocol Buffers schema import failed",
                        format!("{error:#}"),
                    );
                }
            }
            return;
        }
        let loaded = crate::new_mapping::import_schema(&path).and_then(|mut schema| {
            let pending_options = self
                .extra_source_draft
                .as_ref()
                .and_then(|draft| {
                    draft
                        .protobuf_draft
                        .as_ref()
                        .map(|protobuf| protobuf.options())
                        .or_else(|| {
                            draft
                                .flextext_draft
                                .as_ref()
                                .map(|flextext| flextext.options())
                        })
                })
                .transpose()?;
            if let Some(draft) = self.extra_source_draft.as_ref() {
                if let Some(pending) = &draft.fixed_width_draft {
                    pending
                        .layout_for_schema(&schema)
                        .map_err(anyhow::Error::msg)?;
                } else {
                    if let Some(canonical) = crate::new_mapping::validate_schema_replacement(
                        pending_options.as_ref().unwrap_or(&draft.options),
                        &schema,
                    )? {
                        schema = canonical;
                    }
                    if pending_options.is_none()
                        && let Some(layout) = &draft.options.fixed_width
                    {
                        if draft.schema.as_ref() != Some(&schema) {
                            anyhow::bail!("the saved fixed-width widths belong to the current field order; choose Use path format before replacing this schema");
                        }
                        crate::extra_targets::validate_layout_for_schema(&schema, layout)
                            .map_err(anyhow::Error::msg)?;
                    }
                }
            }
            Ok((schema, pending_options))
        });
        match loaded {
            Ok((schema, pending_options)) => {
                let Some(draft) = self.extra_source_draft.as_mut() else {
                    return;
                };
                if draft.name.trim().is_empty() {
                    draft.name.clone_from(&schema.name);
                }
                draft.set_schema(schema);
                if let Some(options) = pending_options {
                    draft.options = options;
                }
                self.status = if draft.options.protobuf.is_some() {
                    "loaded matching source schema; kept Protocol Buffers format".to_owned()
                } else if draft.options.flextext.is_some() {
                    "loaded matching source schema; kept FlexText format".to_owned()
                } else {
                    format!("loaded extra source schema {}", path.display())
                };
                self.diagnostics.clear();
            }
            Err(error) => {
                self.status = "failed to load extra source schema".to_string();
                self.diagnostics
                    .error("Schema import failed", format!("{error:#}"));
            }
        }
    }

    pub(super) fn stage_extra_source_sqlite_table(&mut self) {
        let Some(draft) = self.extra_source_draft.as_mut() else {
            return;
        };
        if draft.protobuf_draft.is_some()
            || draft.flextext_draft.is_some()
            || draft.fixed_width_draft.is_some()
            || draft.csv_dialect_draft.is_some()
            || !source_uses_sqlite(draft)
        {
            self.status = "SQLite table import blocked".to_owned();
            self.diagnostics.error(
                "SQLite table import blocked",
                "Choose a SQLite database and select Use path format before loading a table; the current input format keeps its own schema.",
            );
            return;
        }
        draft.clear_schema();
        let result = (|| {
            let mut sqlite =
                SqliteBoundaryDraft::source(PathBuf::from(draft.instance_path.trim()))?;
            sqlite.set_table(draft.sqlite_table.clone());
            sqlite.load_schema()?;
            sqlite.schema(false)
        })();
        match result {
            Ok(schema) => {
                if draft.name.trim().is_empty() {
                    draft.name.clone_from(&schema.name);
                }
                draft.set_sqlite_schema(schema);
                self.status = "loaded extra source SQLite table".to_owned();
                self.diagnostics.clear();
            }
            Err(error) => {
                self.status = "failed to load extra source SQLite table".to_owned();
                self.diagnostics
                    .error("SQLite table import failed", format!("{error:#}"));
            }
        }
    }

    pub(super) fn show_extra_source_setup(&mut self, ctx: &egui::Context) {
        let Some(draft) = self.extra_source_draft.as_mut() else {
            return;
        };
        let dialog_idle = self.pending_dialog.is_none();
        let schema_label = draft.protobuf_draft.as_ref().map_or_else(
            || {
                draft.flextext_draft.as_ref().map_or_else(
                    || {
                        draft
                            .schema
                            .as_ref()
                            .map_or_else(|| "Not selected".to_owned(), |schema| schema.name.clone())
                    },
                    |flextext| {
                        flextext
                            .configuration_path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    },
                )
            },
            |protobuf| {
                protobuf
                    .schema_path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            },
        );
        let can_add = !draft.name.trim().is_empty()
            && !draft.instance_path.trim().is_empty()
            && draft.schema_is_ready();
        let sqlite_instance = draft.protobuf_draft.is_none()
            && draft.flextext_draft.is_none()
            && draft.fixed_width_draft.is_none()
            && draft.csv_dialect_draft.is_none()
            && source_uses_sqlite(draft);
        let mut action = None;
        let response =
            crate::ui_kit::dialog(ctx, crate::ui_kit::DialogKind::Modal, "Add extra source")
                .width(crate::ui_kit::DialogWidth::Medium)
                .show(
                    |ui| {
                        crate::ui_kit::form_grid(ui, "extra_source_fields", |form| {
                            form.row("Name", |ui| {
                                let response = ui.add(crate::ui_kit::text_field(
                                    &mut draft.name,
                                    crate::ui_kit::FieldWidth::Large,
                                ));
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::TextInput,
                                        ui.is_enabled(),
                                        "Source name",
                                    )
                                });
                            });

                            form.row("Input file", |ui| {
                                let mut instance_path = draft.instance_path.clone();
                                let response = ui.add(crate::ui_kit::text_field(
                                    &mut instance_path,
                                    crate::ui_kit::FieldWidth::Large,
                                ));
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::TextInput,
                                        ui.is_enabled(),
                                        "Source input file",
                                    )
                                });
                                if response.changed() {
                                    draft.set_instance_path(instance_path);
                                }
                                if ui
                                    .add_enabled(dialog_idle, egui::Button::new("Browse…"))
                                    .clicked()
                                {
                                    action = Some(ExtraSourceAction::ChooseInstance);
                                }
                            });

                            if sqlite_instance {
                                form.row("SQLite table", |ui| {
                                    let mut table = draft.sqlite_table.clone();
                                    if ui
                                        .add(
                                            crate::ui_kit::text_field(
                                                &mut table,
                                                crate::ui_kit::FieldWidth::Large,
                                            )
                                            .char_limit(256)
                                            .hint_text("Existing table name"),
                                        )
                                        .changed()
                                    {
                                        draft.set_sqlite_table(table);
                                    }
                                    if ui
                                        .add_enabled(
                                            dialog_idle && !draft.sqlite_table.trim().is_empty(),
                                            egui::Button::new("Load table"),
                                        )
                                        .clicked()
                                    {
                                        action = Some(ExtraSourceAction::LoadSqliteTable);
                                    }
                                });
                            }

                            form.row("Schema / layout", |ui| {
                                if ui
                                    .add_enabled(dialog_idle, egui::Button::new("Choose schema…"))
                                    .clicked()
                                {
                                    action = Some(ExtraSourceAction::ChooseSchema);
                                }
                                ui.add(
                                    egui::Label::new(egui::RichText::new(&schema_label).weak())
                                        .truncate(),
                                )
                                .on_hover_text(&schema_label);
                            });
                        });
                        if draft.protobuf_draft.is_some() {
                            ui.separator();
                            show_named_source_protobuf(ui, draft);
                        } else if draft.flextext_draft.is_some() {
                            ui.separator();
                            show_named_source_flextext(ui, draft);
                        } else if draft.fixed_width_draft.is_some() {
                            ui.separator();
                            fixed_width::show_options(ui, draft);
                        } else if draft.csv_dialect_draft.is_some() {
                            ui.separator();
                            if let Some(pending) = draft.csv_dialect_draft.as_mut() {
                                super::csv_dialect_ui::show_fields(
                                    ui,
                                    pending,
                                    &draft.instance_path,
                                    true,
                                    "named_source",
                                );
                            }
                            ui.horizontal(|ui| {
                                if ui.button("Abandon CSV changes").clicked() {
                                    draft.abandon_csv_dialect();
                                }
                                if ui.button("Use path format").clicked() {
                                    draft.use_path_format();
                                }
                                if ui.button("Use XML").clicked() {
                                    draft.use_path_format();
                                    draft.options.xml_document = true;
                                }
                                if ui.button("Use JSON").clicked() {
                                    draft.use_path_format();
                                    draft.options.json_document = true;
                                }
                            });
                        } else {
                            if !crate::new_mapping::uses_path_format(
                                &draft.options,
                                &draft.instance_path,
                            ) {
                                ui.separator();
                                show_configured_source_format(ui, draft);
                            }
                            let csv_shape = draft.schema.as_ref().is_some_and(|schema| {
                                crate::extra_targets::flat_scalar_fields(schema).is_ok()
                            });
                            if crate::new_mapping::uses_csv_format(
                                &draft.options,
                                &draft.instance_path,
                            ) {
                                ui.separator();
                                let mut editor = crate::new_mapping::CsvDialectDraft::from_options(
                                    &draft.options,
                                    &draft.instance_path,
                                );
                                if super::csv_dialect_ui::show_fields(
                                    ui,
                                    &mut editor,
                                    &draft.instance_path,
                                    true,
                                    "named_source",
                                ) {
                                    draft.csv_dialect_draft = Some(editor);
                                }
                            } else if csv_shape
                                && crate::new_mapping::csv_path_compatible(&draft.instance_path)
                                && (crate::new_mapping::uses_path_format(
                                    &draft.options,
                                    &draft.instance_path,
                                ) || draft.options.csv_text_repair_dependency.is_some())
                                && ui.button("Configure CSV input").clicked()
                                && let Err(error) = draft.begin_csv_dialect()
                            {
                                ui.colored_label(ui.visuals().error_fg_color, error);
                            }
                            if draft.schema.as_ref().is_some_and(|schema| {
                                crate::extra_targets::flat_scalar_fields(schema).is_ok()
                            }) && ui
                                .add_enabled(
                                    dialog_idle,
                                    egui::Button::new(if draft.options.fixed_width.is_some() {
                                        "Edit fixed-width layout"
                                    } else {
                                        "Configure fixed-width input"
                                    }),
                                )
                                .clicked()
                                && let Err(error) = draft.begin_fixed_width()
                            {
                                ui.colored_label(ui.visuals().error_fg_color, error);
                            }
                        }
                    },
                    |ui| {
                        crate::ui_kit::dialog_buttons(
                            ui,
                            crate::ui_kit::DialogButton::new("Add source")
                                .disabled_if(
                                    !can_add,
                                    "Enter a name, input file and valid schema / layout",
                                )
                                .disabled_if(!dialog_idle, "Finish choosing a file first"),
                            Some(
                                crate::ui_kit::DialogButton::new("Cancel")
                                    .disabled_if(!dialog_idle, "Finish choosing a file first"),
                            ),
                            None,
                        )
                    },
                );
        if response.close_requested && dialog_idle
            || response.footer == Some(crate::ui_kit::DialogAction::Secondary)
        {
            action = Some(ExtraSourceAction::Cancel);
        } else if response.footer == Some(crate::ui_kit::DialogAction::Primary) {
            action = Some(ExtraSourceAction::Add);
        }

        match action {
            Some(ExtraSourceAction::ChooseInstance) => {
                self.pending_dialog = Some((
                    DialogKind::BrowseExtraSourceInstance,
                    pick_file(
                        "input data",
                        &[
                            "csv", "xml", "json", "db", "sqlite", "sqlite3", "edi", "x12",
                            "edifact", "bin", "dat",
                        ],
                    ),
                ));
            }
            Some(ExtraSourceAction::ChooseSchema) => {
                self.pending_dialog = Some((
                    DialogKind::BrowseExtraSourceSchema,
                    pick_file("schema or layout", &["xsd", "json", "proto", "mft"]),
                ));
            }
            Some(ExtraSourceAction::LoadSqliteTable) => {
                self.stage_extra_source_sqlite_table();
            }
            Some(ExtraSourceAction::Cancel) => {
                self.extra_source_draft = None;
                self.status = "extra source cancelled".to_string();
            }
            Some(ExtraSourceAction::Add) => self.finish_extra_source(),
            None => {}
        }
    }

    pub(super) fn finish_extra_source(&mut self) {
        let Some(draft) = self.extra_source_draft.as_ref() else {
            return;
        };
        match draft.clone().build(&self.project.extra_sources) {
            Ok(source) => {
                let before = self.project.clone();
                let action = editor_ui::GraphAction::AddNamedSource {
                    name: source.name.clone(),
                };
                let previous_names = self
                    .project
                    .extra_sources
                    .iter()
                    .map(|source| source.name.clone())
                    .collect::<Vec<_>>();
                self.project.extra_sources.push(source);
                self.queue_project_edit(&before, action);
                self.refresh_source_canvases(&previous_names);
                self.extra_source_draft = None;
                self.status = "extra source added".to_string();
                self.diagnostics.clear();
            }
            Err(error) => {
                self.status = "extra source is incomplete".to_string();
                self.diagnostics
                    .error("Extra source not added", error.to_string());
            }
        }
    }

    pub(super) fn remove_project_extra_source(&mut self, index: usize) {
        let previous_names = self
            .project
            .extra_sources
            .iter()
            .map(|source| source.name.clone())
            .collect::<Vec<_>>();
        let before = self.project.clone();
        let removed = remove_extra_source(&mut self.project.extra_sources, index);
        self.pending_extra_source_removal = None;
        if let Some(source) = removed {
            let action = editor_ui::GraphAction::RemoveNamedSource {
                name: source.name.clone(),
            };
            self.queue_project_edit(&before, action);
            self.refresh_source_canvases(&previous_names);
            self.status = format!("removed extra source {}", source.name);
            let issues = cli::validate(&self.project);
            if issues.is_empty() {
                self.diagnostics.clear();
            } else {
                self.diagnostics.validation(&self.project, issues);
            }
        }
    }

    pub(super) fn show_extra_source_removal_confirmation(&mut self, ctx: &egui::Context) {
        let Some(index) = self.pending_extra_source_removal else {
            return;
        };
        let Some(source) = self.project.extra_sources.get(index) else {
            self.pending_extra_source_removal = None;
            return;
        };
        let name = source.name.clone();
        let response =
            crate::ui_kit::dialog(ctx, crate::ui_kit::DialogKind::Modal, "Remove extra source")
                .show(
                    |ui| {
                        ui.label(format!("Remove {name} from this mapping?"));
                    },
                    |ui| {
                        crate::ui_kit::dialog_buttons(
                            ui,
                            "Cancel".into(),
                            None,
                            Some("Remove source".into()),
                        )
                    },
                );
        match response.footer {
            Some(crate::ui_kit::DialogAction::Destructive) => {
                self.remove_project_extra_source(index)
            }
            Some(_) => self.pending_extra_source_removal = None,
            None if response.close_requested => self.pending_extra_source_removal = None,
            None => (),
        }
    }
}

enum ExtraSourceAction {
    ChooseInstance,
    ChooseSchema,
    LoadSqliteTable,
    Cancel,
    Add,
}

fn show_named_source_flextext(ui: &mut egui::Ui, draft: &mut ExtraSourceDraft) {
    let Some(flextext) = &draft.flextext_draft else {
        return;
    };
    ui.strong("FlexText input");
    flextext.show_summary(ui);
    if ui.button("Use path format").clicked() {
        draft.use_path_format();
    }
}

fn show_named_source_protobuf(ui: &mut egui::Ui, draft: &mut ExtraSourceDraft) {
    let Some(protobuf) = draft.protobuf_draft.as_mut() else {
        return;
    };
    ui.strong("Protocol Buffers input");
    if crate::new_mapping::show_protobuf_root_message(ui, protobuf, "named_source")
        && draft.name.trim().is_empty()
        && let Ok(schema) = protobuf.schema()
    {
        draft.name = schema.name;
    }
    ui.weak("The project keeps the selected schema and its local imports for any data filename.");
    if let Err(error) = protobuf.validate() {
        ui.colored_label(ui.visuals().error_fg_color, format!("{error:#}"));
    }
    if ui.button("Use path format").clicked() {
        draft.use_path_format();
    }
}

fn source_uses_sqlite(draft: &ExtraSourceDraft) -> bool {
    draft.fixed_width_draft.is_none()
        && draft.csv_dialect_draft.is_none()
        && crate::new_mapping::uses_path_format(&draft.options, &draft.instance_path)
        && is_sqlite_instance_path(&draft.instance_path)
}

fn show_configured_source_format(ui: &mut egui::Ui, draft: &mut ExtraSourceDraft) {
    if let Some(protobuf) = &draft.options.protobuf {
        ui.label(format!("Protocol Buffers: {}", protobuf.root_message));
        ui.weak("Binary input uses the embedded schema for any filename.");
    } else {
        let label = crate::new_mapping::configured_layout_label_for_path(
            &draft.options,
            &draft.instance_path,
        )
        .unwrap_or(if draft.options.xml_document {
            "XML"
        } else if draft.options.json_lines {
            "JSON Lines"
        } else {
            "JSON"
        });
        ui.label(format!("Configured input format: {label}"));
    }
    ui.horizontal_wrapped(|ui| {
        if ui.button("Use XML").clicked() {
            draft.use_path_format();
            draft.options.xml_document = true;
        }
        if ui.button("Use JSON").clicked() {
            draft.use_path_format();
            draft.options.json_document = true;
        }
        if ui.button("Use path format").clicked() {
            draft.use_path_format();
        }
    });
}

fn is_sqlite_instance_path(path: &str) -> bool {
    let extension = std::path::Path::new(path.trim())
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or_default();
    matches!(
        extension.to_ascii_lowercase().as_str(),
        "db" | "sqlite" | "sqlite3"
    )
}

#[cfg(test)]
#[path = "extra_sources/fixed_width_tests.rs"]
mod fixed_width_tests;

#[cfg(test)]
#[path = "named_csv_dialect_tests.rs"]
mod named_csv_dialect_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::new_mapping::{CsvBoundaryDraft, CsvColumnDraft, MappingBoundary};

    #[test]
    fn csv_lookup_uses_introspected_named_sqlite_source_after_reopen() -> anyhow::Result<()> {
        let directory =
            std::env::temp_dir().join(format!("ferrule-gui-sqlite-lookup-{}", std::process::id()));
        std::fs::create_dir_all(&directory)?;
        let customers_csv = directory.join("customers.csv");
        let customers_db = directory.join("customers.db");
        let orders_csv = directory.join("orders.csv");
        let output_csv = directory.join("output.csv");
        std::fs::write(&customers_csv, "id,name\n1,Jane\n2,John\n")?;
        std::fs::write(&orders_csv, "customer_id\n2\n1\n")?;

        let columns = vec![
            ir::SchemaNode::scalar("id", ir::ScalarType::Int),
            ir::SchemaNode::scalar("name", ir::ScalarType::String),
        ];
        let mut seed = crate::new_mapping::blank_project();
        seed.source = ir::SchemaNode::group("row", columns.clone());
        seed.target = ir::SchemaNode::group("customers", columns).repeating();
        seed.source_path = Some(customers_csv.to_str().unwrap().to_owned());
        seed.target_path = Some(customers_db.to_str().unwrap().to_owned());
        seed.root.iteration = mapping::ScopeIteration::Source(vec![]);
        for (id, column) in [(1, "id"), (2, "name")] {
            seed.graph.nodes.insert(
                id,
                mapping::Node::SourceField {
                    path: vec![column.to_owned()],
                    frame: None,
                },
            );
            seed.root.bindings.push(mapping::Binding {
                target_field: column.to_owned(),
                node: id,
            });
        }
        let seed_project_path = directory.join("seed.json");
        std::fs::write(&seed_project_path, serde_json::to_vec_pretty(&seed)?)?;
        cli::run_project_with_paths(&seed_project_path, None, None)?;

        let mut app = FerruleApp::default();
        app.begin_new_mapping();
        app.stage_mapping_csv_source(orders_csv.clone());
        let setup = app.new_mapping_setup.as_mut().unwrap();
        let Some(MappingBoundary::Csv(source)) = setup.source.as_mut() else {
            panic!("CSV source was not staged");
        };
        source.columns[0].ty = ir::ScalarType::Int;
        let mut target = CsvBoundaryDraft::target();
        target.path = output_csv.to_str().unwrap().to_owned();
        target.columns = vec![CsvColumnDraft {
            name: "customer_name".to_owned(),
            ty: ir::ScalarType::String,
        }];
        setup.target = Some(MappingBoundary::Csv(target));
        app.finish_new_mapping();

        app.begin_extra_source();
        let draft = app.extra_source_draft.as_mut().unwrap();
        draft.set_instance_path(customers_db.to_str().unwrap().to_owned());
        draft.set_sqlite_table("customers".to_owned());
        app.stage_extra_source_sqlite_table();
        assert_eq!(app.extra_source_draft.as_ref().unwrap().name, "customers");
        app.finish_extra_source();
        assert_eq!(app.project.extra_sources.len(), 1);
        assert!(app.project.extra_sources[0].schema.repeating);
        assert_eq!(
            app.project.extra_sources[0].path,
            customers_db.to_str().unwrap()
        );

        app.project.graph.nodes.insert(
            1,
            mapping::Node::SourceField {
                path: vec!["customer_id".to_owned()],
                frame: None,
            },
        );
        app.project.graph.nodes.insert(
            2,
            mapping::Node::Lookup {
                collection: vec!["customers".to_owned()],
                key: vec!["id".to_owned()],
                matches: 1,
                value: vec!["name".to_owned()],
            },
        );
        app.project.root.iteration = mapping::ScopeIteration::Source(vec![]);
        app.project.root.bindings.push(mapping::Binding {
            target_field: "customer_name".to_owned(),
            node: 2,
        });
        let project_path = directory.join("lookup.json");
        app.save_document_to(&project_path)?;
        app.load_project_from(&project_path);
        assert!(cli::validate(&app.project).is_empty());
        cli::run_project_with_paths(&project_path, None, None)?;
        assert_eq!(
            std::fs::read_to_string(&output_csv)?,
            "customer_name\nJohn\nJane\n"
        );
        std::fs::remove_dir_all(directory)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "extra_sources/protobuf_format_tests.rs"]
mod protobuf_format_tests;

#[cfg(test)]
#[path = "extra_sources/named_protobuf_tests.rs"]
mod named_protobuf_tests;

#[cfg(test)]
#[path = "extra_sources/named_flextext_tests.rs"]
mod named_flextext_tests;
