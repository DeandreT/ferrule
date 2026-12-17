use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ir::{SchemaKind, SchemaNode};
use mapping::{
    EdiAutocomplete, EdiBoundaryKind, EdiConfigDependency, EdifactAutocomplete, FormatOptions,
    IdocNativeConfig, X12Autocomplete, X12Separators,
};

use crate::resource::ResourceResolver;

use super::{ComponentFormat, SchemaComponent, schema_node_at};

pub(in crate::import) struct EdiComponentRead {
    pub(in crate::import) component: SchemaComponent,
    pub(in crate::import) virtual_parser_error_leaf_outputs: BTreeSet<u32>,
    pub(in crate::import) authoritative_schema: bool,
    pub(in crate::import) unconsumed_edi_selection: Option<String>,
}

#[path = "edi/config_source.rs"]
mod config_source;
#[path = "edi/idoc_text.rs"]
mod idoc_text;
#[path = "edi/variable.rs"]
mod variable;

/// Adds design-only ports exposed through transparent components after the
/// reachable graph is known. The unresolved configuration reference remains
/// the runtime gate; inferred descendants carry no executable EDI metadata.
pub(super) fn enrich_unresolved_source_schemas(project: &mut mapping::Project) {
    let mut paths = vec![BTreeMap::<Vec<String>, bool>::new(); project.extra_sources.len() + 1];
    for node in project.graph.nodes.values() {
        let mapping::Node::SourceField { path, frame } = node else {
            continue;
        };
        let mut absolute = frame.clone().unwrap_or_default();
        absolute.extend(path.iter().cloned());
        if absolute.is_empty() {
            continue;
        }
        let (owner, local) = absolute
            .first()
            .and_then(|name| {
                project
                    .extra_sources
                    .iter()
                    .position(|source| source.name == *name)
                    .map(|index| (index + 1, absolute[1..].to_vec()))
            })
            .unwrap_or((0, absolute));
        if local.is_empty() {
            continue;
        }
        paths[owner]
            .entry(local)
            .and_modify(|pinned| *pinned |= frame.is_some())
            .or_insert(frame.is_some());
    }

    if project.source_options.edi_config_reference.is_some() {
        enrich_schema(&mut project.source, &paths[0]);
    }
    for (index, source) in project.extra_sources.iter_mut().enumerate() {
        if source.options.edi_config_reference.is_some() {
            enrich_schema(&mut source.schema, &paths[index + 1]);
        }
    }
}

fn enrich_schema(schema: &mut SchemaNode, paths: &BTreeMap<Vec<String>, bool>) {
    for (path, pinned) in paths {
        if schema.descendant(path).is_some() || (!pinned && schema_has_suffix(schema, path)) {
            continue;
        }
        insert_opaque_string_path(schema, path);
    }
}

fn schema_has_suffix(schema: &SchemaNode, suffix: &[String]) -> bool {
    fn walk(node: &SchemaNode, path: &mut Vec<String>, suffix: &[String]) -> bool {
        let SchemaKind::Group { children, .. } = &node.kind else {
            return false;
        };
        children.iter().any(|child| {
            path.push(child.name.clone());
            let matches = path.ends_with(suffix) || walk(child, path, suffix);
            path.pop();
            matches
        })
    }
    walk(schema, &mut Vec::new(), suffix)
}

fn insert_opaque_string_path(schema: &mut SchemaNode, path: &[String]) {
    let Some((name, rest)) = path.split_first() else {
        return;
    };
    let SchemaKind::Group { children, .. } = &mut schema.kind else {
        return;
    };
    let index = children.iter().position(|child| child.name == *name);
    let child = match index {
        Some(index) => &mut children[index],
        None => {
            children.push(if rest.is_empty() {
                SchemaNode::scalar(name, ir::ScalarType::String)
            } else {
                SchemaNode::group(name, Vec::new())
            });
            let Some(child) = children.last_mut() else {
                return;
            };
            child
        }
    };
    if !rest.is_empty() {
        insert_opaque_string_path(child, rest);
    }
}

pub(super) fn read(
    component: &roxmltree::Node,
    mfd_path: &Path,
    resources: Option<&ResourceResolver>,
    warnings: &mut Vec<String>,
    runtime_boundary: bool,
) -> Option<SchemaComponent> {
    read_with_provenance(component, mfd_path, resources, warnings, runtime_boundary)
        .map(|read| read.component)
}

pub(super) fn read_with_provenance(
    component: &roxmltree::Node,
    mfd_path: &Path,
    resources: Option<&ResourceResolver>,
    warnings: &mut Vec<String>,
    runtime_boundary: bool,
) -> Option<EdiComponentRead> {
    let name = component.attribute("name").unwrap_or_default().to_string();
    let data = component
        .children()
        .find(|node| node.has_tag_name("data"))?;
    let is_variable = data.children().any(|node| {
        node.has_tag_name("parameter") && node.attribute("usageKind") == Some("variable")
    });
    let runtime_boundary = runtime_boundary && !is_variable;
    let text = data
        .children()
        .find(|node| node.has_tag_name("text") && node.attribute("type") == Some("edi"))?;
    let kind = text.attribute("kind").unwrap_or_default();
    let x12_separators = (!is_variable && kind == "EDIX12")
        .then(|| read_x12_separators(&text, &name, warnings))
        .flatten();
    let x12_interchange_version = (!is_variable && kind == "EDIX12")
        .then(|| read_x12_interchange_version(&text, &name, warnings))
        .flatten();
    let edi_autocomplete = (!is_variable)
        .then(|| read_autocomplete(&text, kind, &name, warnings))
        .flatten();
    let root = data.children().find(|node| node.has_tag_name("root"))?;
    let mut entry = root.children().find(|node| node.has_tag_name("entry"))?;
    while matches!(
        entry.attribute("name"),
        Some("FileInstance") | Some("document")
    ) {
        entry = entry.children().find(|node| node.has_tag_name("entry"))?;
    }

    let embedded_schema = typed_entry_tree_schema(&entry, true);
    let has_embedded_schema = embedded_schema.is_some();
    let mut fallback_schema = embedded_schema.or_else(|| entry_tree_schema(&entry, true, false))?;
    if !has_embedded_schema {
        fallback_schema.name = match kind {
            "EDIX12" => "MFD-X12",
            "EDIFACT" => "MFD-EDIFACT",
            "EDIHL7" => "HL7",
            "EDIFIXED" => "IDOC",
            "SWIFTMT" => "SWIFT",
            "EDITRADACOMS" => "TRADACOMS",
            _ if kind.is_empty() => "EDI",
            other => other,
        }
        .to_string();
    }

    let selected_messages = text
        .children()
        .find(|node| node.has_tag_name("messages"))
        .into_iter()
        .flat_map(|messages| messages.children())
        .filter(|node| node.has_tag_name("message"))
        .filter_map(|node| node.attribute("type"))
        .map(str::to_string)
        .collect::<Vec<_>>();
    let (embedded_idoc, embedded_swift_mt) = embedded_runtime_layout(&text, kind, &name, warnings);
    let embedded_idoc_native = embedded_idoc_native_config(&text, kind, &name, warnings);
    let embedded_implied_decimals = embedded_implied_decimals(&text, &name, warnings);
    let embedded_lexical_formats = embedded_lexical_formats(&text, &name, warnings);
    let embedded_value_constraints = embedded_value_constraints(&text, &name, warnings);
    let config = text.attribute("config");
    let retained_unresolved_config = if runtime_boundary {
        match (
            text.attribute("ferrule-unresolved-config"),
            config.is_some(),
        ) {
            (Some("1"), true) => true,
            (Some("1"), false) => {
                warnings.push(format!(
                    "EDI component `{name}` has ferrule-unresolved-config metadata without an \
                     external configuration reference; the metadata was ignored"
                ));
                false
            }
            (Some(value), _) => {
                warnings.push(format!(
                    "EDI component `{name}` has invalid ferrule-unresolved-config metadata \
                     `{value}`; the external configuration will be resolved normally"
                ));
                false
            }
            (None, _) => false,
        }
    } else {
        false
    };
    let retained_missing_config = if runtime_boundary {
        match (text.attribute("ferrule-missing-config"), config.is_none()) {
            (Some("1"), true) => true,
            (Some("1"), false) => {
                warnings.push(format!(
                    "EDI component `{name}` has ferrule-missing-config metadata despite having an \
                     external configuration reference; the marker was ignored"
                ));
                false
            }
            (Some(value), _) => {
                warnings.push(format!(
                    "EDI component `{name}` has invalid ferrule-missing-config metadata `{value}`; \
                     missing configuration state will be inferred normally"
                ));
                false
            }
            (None, _) => false,
        }
    } else {
        false
    };
    let supported_dialect = matches!(
        kind,
        "EDIX12" | "EDIFACT" | "EDIHL7" | "EDITRADACOMS" | "EDIFIXED" | "SWIFTMT"
    );
    let mut config_resolved = false;
    let compiled = if (runtime_boundary || is_variable) && supported_dialect {
        config.and_then(|declared| {
            match config_source::resolve(mfd_path, resources, declared).and_then(|resolved| {
                config_resolved = true;
                if let Some(package) = resolved.package()
                    && matches!(kind, "EDIFIXED" | "SWIFTMT")
                {
                    return Err(package
                        .refuse(crate::PackageError::FilesystemResource)
                        .to_string());
                }
                if let Some(bound) = resolved.bound()
                    && matches!(kind, "EDIFIXED" | "SWIFTMT")
                {
                    return Err(bound
                        .fail("this EDI dialect has no supplied-byte binding backend")
                        .to_string());
                }
                let result = match kind {
                    "EDIFIXED" => format_edi_config::idoc::import_config(resolved.path())
                        .map(|compiled| {
                            (
                                compiled.schema,
                                Some(compiled.layout),
                                compiled.native,
                                None,
                                Vec::new(),
                                Vec::new(),
                                Vec::new(),
                                None,
                            )
                        })
                        .map_err(|error| error.to_string()),
                    "SWIFTMT" => {
                        format_edi_config::swift::import_config_confined(
                            resolved.path(),
                            resolved.authorization_root(),
                            &selected_messages,
                        )
                    }
                    .map(|compiled| {
                        (
                            compiled.schema,
                            None,
                            None,
                            Some(compiled.layout),
                            Vec::new(),
                            Vec::new(),
                            Vec::new(),
                            None,
                        )
                    })
                    .map_err(|error| error.to_string()),
                    _ => if let Some(package) = resolved.package() {
                        format_edi_config::import_config_with_byte_reader(
                            resolved.path(),
                            resolved.authorization_root(),
                            &selected_messages,
                            package.clone(),
                        )
                    } else {
                        match resolved.bound() {
                            Some(reader) => format_edi_config::import_config_with_byte_reader(
                                resolved.path(),
                                resolved.authorization_root(),
                                &selected_messages,
                                reader.clone(),
                            ),
                            None => format_edi_config::import_config_confined(
                                resolved.path(),
                                resolved.authorization_root(),
                                &selected_messages,
                            ),
                        }
                    }
                    .map(|compiled| {
                        if let (Some(resources), Some(selected)) =
                            (resources, compiled.unconsumed_selection.as_deref())
                        {
                            resources.record_unconsumed_edi_selection(selected);
                        }
                        (
                            compiled.schema,
                            None,
                            None,
                            None,
                            compiled.implied_decimals,
                            compiled.lexical_formats,
                            compiled.value_constraints,
                            compiled.unconsumed_selection,
                        )
                    })
                    .map_err(|error| error.to_string()),
                };
                match resolved.bound() {
                    Some(bound) => bound.finish(result),
                    None => result,
                }
            }) {
                Ok(compiled) => Some(compiled),
                Err(error) => {
                    if runtime_boundary && !retained_unresolved_config {
                        warnings.push(format!(
                            "EDI component `{name}` could not compile external configuration \
                         `{declared}` ({error}); its mapping graph was imported, but execution is \
                         disabled until a complete EDI schema is supplied"
                        ));
                    }
                    None
                }
            }
        })
    } else {
        None
    };
    let has_compiled_schema = compiled.is_some();
    if is_variable && !has_compiled_schema {
        let reason = if config.is_none() {
            "no configuration declared"
        } else if !supported_dialect {
            "unsupported EDI dialect"
        } else if !config_resolved {
            "configuration reference could not be resolved"
        } else {
            "resolved configuration could not compile"
        };
        warnings.push(format!(
            "EDI variable `{name}` requires a complete compiled configuration; skipped ({reason})"
        ));
        return None;
    }
    let edi_config_dependency = if has_compiled_schema || !runtime_boundary {
        None
    } else if retained_missing_config {
        Some(EdiConfigDependency::missing_configuration())
    } else if let Some(reference) = config {
        Some(EdiConfigDependency::external_reference(reference))
    } else if !has_embedded_schema {
        Some(EdiConfigDependency::missing_configuration())
    } else {
        None
    };
    let (
        mut schema,
        idoc,
        compiled_idoc_native,
        swift_mt,
        edi_implied_decimals,
        edi_lexical_formats,
        edi_value_constraints,
        unconsumed_edi_selection,
    ) = compiled.unwrap_or((
        fallback_schema,
        embedded_idoc,
        None,
        embedded_swift_mt,
        embedded_implied_decimals,
        embedded_lexical_formats,
        embedded_value_constraints,
        None,
    ));
    let mut occurrence_authoritative = has_compiled_schema && !is_variable && kind == "EDIX12";
    if is_variable {
        schema = match variable::select(data, &schema) {
            Ok(selected) => selected,
            Err(reason) => {
                warnings.push(format!(
                    "EDI variable `{name}` has an unsupported root selection: {reason}; skipped"
                ));
                return None;
            }
        };
    }
    let mut virtual_parser_error_leaf_outputs = BTreeSet::new();
    if !is_variable && has_compiled_schema && kind == "EDIX12" {
        // Occurrence proof cannot use virtual entries merged after compilation.
        let compiled_schema = schema.clone();
        merge_parser_error_entries(&entry, &mut schema, &mut virtual_parser_error_leaf_outputs);
        occurrence_authoritative &= schema == compiled_schema;
    }
    // External configuration compilation is authoritative. Embedded Ferrule
    // provenance is usable only when the file has no external config reference
    // and both executable boundary halves were already retained independently.
    let idoc_native_config = if has_compiled_schema {
        compiled_idoc_native
    } else if config.is_none() && kind == "EDIFIXED" && has_embedded_schema {
        embedded_idoc_native.and_then(|descriptor| {
            let Some(layout) = idoc.as_ref() else {
                warnings.push(format!(
                    "EDI component `{name}` has IDoc native configuration metadata without an \
                     independently typed schema and layout; the metadata was ignored"
                ));
                return None;
            };
            if descriptor
                .project()
                .is_ok_and(|projected| projected == (schema.clone(), layout.clone()))
            {
                Some(descriptor)
            } else {
                warnings.push(format!(
                    "EDI component `{name}` has IDoc native configuration metadata that does not \
                     match its typed schema and embedded layout; the metadata was ignored"
                ));
                None
            }
        })
    } else {
        if embedded_idoc_native.is_some() {
            warnings.push(format!(
                "EDI component `{name}` has IDoc native configuration metadata without an \
                 independently typed schema and layout, or alongside an external configuration; \
                 the metadata was ignored"
            ));
        }
        None
    };
    let idoc_native_text_settings = (runtime_boundary && kind == "EDIFIXED")
        .then(|| idoc_text::read(&text, idoc_native_config.is_some(), &name, warnings))
        .flatten();

    let mut ports = BTreeMap::new();
    let mut out_count = 0usize;
    let mut in_count = 0usize;
    let (input_keys, output_keys) = super::entry_key_sets(&root);
    let ancestry = super::input_port_ancestry(&entry, &input_keys);
    let input_ancestors = ancestry.ancestors;
    let mut declarations = super::PortDeclarationCensus::default();
    if occurrence_authoritative {
        declarations.mark_complete_x12_config();
    }
    declarations.record(entry, &[]);
    super::record_entry_keys(&entry, &[], &mut ports, &mut out_count, &mut in_count);
    super::collect_entry_ports_with_declarations(
        &entry,
        &mut Vec::new(),
        &mut ports,
        &mut out_count,
        &mut in_count,
        Some(&mut declarations),
    );
    if is_variable
        && kind == "EDIX12"
        && let Err(reason) = variable::validate_parser_error_ports(&schema, &ports)
    {
        warnings.push(format!("EDI variable `{name}` {reason}; skipped"));
        return None;
    }
    if out_count == 0 && in_count == 0 {
        warnings.push(format!("component `{name}` has no connected ports"));
    }

    if runtime_boundary && config.is_none() && !has_embedded_schema && !retained_missing_config {
        warnings.push(format!(
            "EDI component `{name}` uses an entry-tree schema inferred without an external `{kind}` \
             configuration; its mapping graph was imported, but execution is disabled until a schema \
             with element positions, scalar types, fixed qualifiers, and cardinalities is supplied"
        ));
    }
    if runtime_boundary && !supported_dialect {
        warnings.push(format!(
            "EDI component `{name}` uses runtime dialect `{kind}`; its mapping graph was imported, \
             but ferrule currently executes only EDIX12, EDIFACT, EDIHL7, EDITRADACOMS, EDIFIXED, and SWIFTMT instances"
        ));
    }

    Some(EdiComponentRead {
        component: SchemaComponent {
            name,
            format: ComponentFormat::Edi,
            schema,
            input_instance: text
                .attribute("inputinstance")
                .map(str::to_string)
                .or_else(|| super::nested_file_instance(&root, "inputinstance")),
            output_instance: text
                .attribute("outputinstance")
                .map(str::to_string)
                .or_else(|| super::nested_file_instance(&root, "outputinstance")),
            options: if is_variable {
                FormatOptions::default()
            } else {
                FormatOptions {
                    lenient_segments: true,
                    edi_kind: match kind {
                        "EDIX12" => Some(EdiBoundaryKind::X12),
                        "EDIFACT" => Some(EdiBoundaryKind::Edifact),
                        "EDIHL7" => Some(EdiBoundaryKind::Hl7),
                        "EDITRADACOMS" => Some(EdiBoundaryKind::Tradacoms),
                        "EDIFIXED" => Some(EdiBoundaryKind::Idoc),
                        "SWIFTMT" => Some(EdiBoundaryKind::SwiftMt),
                        _ => None,
                    },
                    edi_config_reference: edi_config_dependency,
                    edi_implied_decimals,
                    edi_lexical_formats,
                    edi_value_constraints,
                    edi_autocomplete,
                    x12_separators,
                    x12_interchange_version,
                    idoc,
                    idoc_native_config,
                    idoc_native_text_settings,
                    swift_mt,
                    ..FormatOptions::default()
                }
            },
            is_source: out_count >= in_count,
            is_default_output: super::is_default_output(component),
            is_variable,
            is_pass_through: false,
            compute_when_key: None,
            ports,
            input_keys,
            output_keys,
            input_ancestors,
            input_branch_paths: ancestry.branches,
            ambiguous_branch_inputs: ancestry.ambiguous_inputs,
            has_target_node_controls: super::has_target_node_controls(component),
            json_schema_authoritative: false,
            port_declarations: Some(declarations.finish(root)),
            db_queries: Vec::new(),
            db_xml_columns: BTreeMap::new(),
            dynamic_json: None,
            target_schema_hints: None,
        },
        virtual_parser_error_leaf_outputs,
        authoritative_schema: has_compiled_schema || has_embedded_schema,
        unconsumed_edi_selection,
    })
}

fn embedded_implied_decimals(
    text: &roxmltree::Node<'_, '_>,
    component_name: &str,
    warnings: &mut Vec<String>,
) -> Vec<mapping::EdiImpliedDecimal> {
    let Some(metadata) = text
        .children()
        .find(|node| node.has_tag_name("ferrule-implied-decimals"))
    else {
        return Vec::new();
    };
    match serde_json::from_str(metadata.text().unwrap_or_default()) {
        Ok(formats) => formats,
        Err(error) => {
            warnings.push(format!(
                "EDI component `{component_name}` has invalid embedded implied-decimal metadata \
                 ({error}); EDI implied-decimal scaling was disabled"
            ));
            Vec::new()
        }
    }
}

fn embedded_lexical_formats(
    text: &roxmltree::Node<'_, '_>,
    component_name: &str,
    warnings: &mut Vec<String>,
) -> Vec<mapping::EdiLexicalFormat> {
    let Some(metadata) = text
        .children()
        .find(|node| node.has_tag_name("ferrule-lexical-formats"))
    else {
        return Vec::new();
    };
    match serde_json::from_str(metadata.text().unwrap_or_default()) {
        Ok(formats) => formats,
        Err(error) => {
            warnings.push(format!(
                "EDI component `{component_name}` has invalid embedded lexical-format metadata \
                 ({error}); EDI date/time output compaction was disabled"
            ));
            Vec::new()
        }
    }
}

fn embedded_value_constraints(
    text: &roxmltree::Node<'_, '_>,
    component_name: &str,
    warnings: &mut Vec<String>,
) -> Vec<mapping::EdiValueConstraint> {
    let Some(metadata) = text
        .children()
        .find(|node| node.has_tag_name("ferrule-value-constraints"))
    else {
        return Vec::new();
    };
    match serde_json::from_str(metadata.text().unwrap_or_default()) {
        Ok(constraints) => constraints,
        Err(error) => {
            warnings.push(format!(
                "EDI component `{component_name}` has invalid embedded value-constraint metadata \
                 ({error}); EDI value validation was disabled"
            ));
            Vec::new()
        }
    }
}

fn read_autocomplete(
    text: &roxmltree::Node<'_, '_>,
    kind: &str,
    component_name: &str,
    warnings: &mut Vec<String>,
) -> Option<EdiAutocomplete> {
    let settings = text.children().find(|node| node.has_tag_name("settings"))?;
    let value = settings.attribute("autocompletedata")?;
    if matches!(value, "false" | "0") {
        return None;
    }
    if !matches!(value, "true" | "1") {
        warnings.push(format!(
            "EDI component `{component_name}` has invalid autocomplete setting `{value}`; \
             runtime envelope completion was disabled"
        ));
        return None;
    }
    match kind {
        "EDIX12" => Some(EdiAutocomplete::X12(X12Autocomplete {
            request_acknowledgement: text
                .children()
                .find(|node| node.has_tag_name("settings"))
                .and_then(|settings| settings.attribute("requestacknowledgement"))
                .is_some_and(|value| matches!(value, "true" | "1")),
            transaction_set: settings
                .attribute("ferruletransactionset")
                .map(str::to_string)
                .or_else(|| selected_edi_message(text)),
        })),
        "EDIFACT" => {
            let selected_message = settings
                .attribute("ferrulemessagetype")
                .map(str::to_string)
                .or_else(|| selected_edi_message(text));
            let configured_message = text.attribute("config").and_then(|config| {
                let normalized = config.replace('\\', "/");
                Path::new(&normalized)
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .filter(|stem| !stem.eq_ignore_ascii_case("Envelope"))
                    .map(str::to_string)
            });
            Some(EdiAutocomplete::Edifact(EdifactAutocomplete {
                syntax_level: settings.attribute("syntaxlevel").map(str::to_string),
                syntax_version: settings
                    .attribute("syntaxversionnumber")
                    .map(str::to_string),
                controlling_agency: settings.attribute("controllingagency").map(str::to_string),
                message_type: selected_message.or(configured_message),
            }))
        }
        "EDIHL7" => Some(EdiAutocomplete::Hl7),
        "EDITRADACOMS" => Some(EdiAutocomplete::Tradacoms),
        "EDIFIXED" => Some(EdiAutocomplete::Idoc),
        "SWIFTMT" => Some(EdiAutocomplete::SwiftMt),
        _ => None,
    }
}

fn selected_edi_message(text: &roxmltree::Node<'_, '_>) -> Option<String> {
    text.children()
        .find(|node| node.has_tag_name("messages"))
        .and_then(|messages| {
            messages
                .children()
                .find(|node| node.has_tag_name("message"))
        })
        .and_then(|message| message.attribute("type"))
        .map(str::to_string)
        .or_else(|| {
            let normalized = text.attribute("config")?.replace('\\', "/");
            Path::new(&normalized)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .filter(|stem| !stem.eq_ignore_ascii_case("Envelope"))
                .map(str::to_string)
        })
}

fn read_x12_interchange_version(
    text: &roxmltree::Node<'_, '_>,
    component_name: &str,
    warnings: &mut Vec<String>,
) -> Option<String> {
    let value = text
        .children()
        .find(|node| node.has_tag_name("settings"))?
        .attribute("interchangecontrolversionnumber")?;
    if value.len() == 5 && value.bytes().all(|byte| byte.is_ascii_digit()) {
        Some(value.to_string())
    } else {
        warnings.push(format!(
            "EDI component `{component_name}` has invalid X12 interchange version `{value}`; \
             ISA12 must be mapped explicitly for runtime output"
        ));
        None
    }
}

fn read_x12_separators(
    text: &roxmltree::Node<'_, '_>,
    component_name: &str,
    warnings: &mut Vec<String>,
) -> Option<X12Separators> {
    let settings = text.children().find(|node| node.has_tag_name("settings"))?;
    let separators = settings
        .children()
        .find(|node| node.has_tag_name("separators"))?;
    let required = |attribute: &'static str| -> Result<char, String> {
        one_separator(separators.attribute(attribute))
            .ok_or_else(|| format!("`{attribute}` must contain exactly one character"))
    };
    let parsed = (|| {
        let syntax = X12Separators {
            element: required("dataelement")?,
            component: required("component")?,
            segment: required("segment")?,
            repetition: optional_separator(separators.attribute("repetition"))?,
            release: optional_separator(separators.attribute("escape"))?,
        };
        let visible = |character: char| {
            !(character.is_alphanumeric() || character.is_control() || character.is_whitespace())
        };
        // An LF or CR terminator is written alone, so a line feed requested
        // after it (CR LF, or a blank line after LF) cannot be represented.
        if matches!(syntax.segment, '\n' | '\r') {
            if settings.attribute("terminatewithlinefeed") == Some("true") {
                return Err(
                    "an LF or CR segment terminator followed by a line feed cannot be represented"
                        .to_string(),
                );
            }
        } else if !visible(syntax.segment) {
            return Err(
                "the segment terminator must be LF, CR, or non-alphanumeric and visible"
                    .to_string(),
            );
        }
        let mut characters = vec![syntax.element, syntax.component];
        characters.extend(syntax.repetition);
        characters.extend(syntax.release);
        if !characters.iter().copied().all(visible) {
            return Err("separator characters must be non-alphanumeric and visible".to_string());
        }
        characters.push(syntax.segment);
        characters.sort_unstable();
        if characters.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err("separator characters must be distinct".to_string());
        }
        Ok(syntax)
    })();
    match parsed {
        Ok(syntax) => Some(syntax),
        Err(reason) => {
            warnings.push(format!(
                "EDI component `{component_name}` has invalid X12 separator settings ({reason}); \
                 the mapping was retained with standard runtime separators"
            ));
            None
        }
    }
}

fn one_separator(value: Option<&str>) -> Option<char> {
    let value = value?;
    if let Some(encoded) = value.strip_prefix('%')
        && encoded.len() == 2
        && let Ok(byte) = u8::from_str_radix(encoded, 16)
    {
        return Some(char::from(byte));
    }
    let mut characters = value.chars();
    let character = characters.next()?;
    characters.next().is_none().then_some(character)
}

fn optional_separator(value: Option<&str>) -> Result<Option<char>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    if value.is_empty() || value == "%20" || value == " " {
        return Ok(None);
    }
    one_separator(Some(value))
        .map(Some)
        .ok_or_else(|| "optional separator must contain zero or one visible character".to_string())
}

fn embedded_runtime_layout(
    text: &roxmltree::Node<'_, '_>,
    component_kind: &str,
    component_name: &str,
    warnings: &mut Vec<String>,
) -> (Option<mapping::IdocLayout>, Option<mapping::SwiftMtLayout>) {
    let Some(layout) = text
        .children()
        .find(|node| node.has_tag_name("ferrule-layout"))
    else {
        return (None, None);
    };
    let declared_kind = layout.attribute("kind").unwrap_or_default();
    let contents = layout.text().unwrap_or_default();
    match (component_kind, declared_kind) {
        ("EDIFIXED", "idoc") => match serde_json::from_str(contents) {
            Ok(layout) => (Some(layout), None),
            Err(error) => {
                warnings.push(format!(
                    "EDI component `{component_name}` has invalid embedded IDoc layout metadata \
                     ({error}); its typed entry tree was retained, but IDoc execution is disabled"
                ));
                (None, None)
            }
        },
        ("SWIFTMT", "swift_mt") => match serde_json::from_str(contents) {
            Ok(layout) => (None, Some(layout)),
            Err(error) => {
                warnings.push(format!(
                    "EDI component `{component_name}` has invalid embedded SWIFT MT layout metadata \
                     ({error}); its typed entry tree was retained, but SWIFT execution is disabled"
                ));
                (None, None)
            }
        },
        _ => {
            warnings.push(format!(
                "EDI component `{component_name}` has embedded `{declared_kind}` layout metadata \
                 that does not match component dialect `{component_kind}`; the layout was ignored"
            ));
            (None, None)
        }
    }
}

const MAX_EMBEDDED_IDOC_DESCRIPTOR_JSON_BYTES: usize = 32 * 1024 * 1024;

fn embedded_idoc_native_config(
    text: &roxmltree::Node<'_, '_>,
    component_kind: &str,
    component_name: &str,
    warnings: &mut Vec<String>,
) -> Option<IdocNativeConfig> {
    let mut descriptors = text
        .children()
        .filter(|node| node.has_tag_name("ferrule-idoc-native-config"));
    let descriptor = descriptors.next()?;
    if descriptors.next().is_some() {
        warnings.push(format!(
            "EDI component `{component_name}` has duplicate IDoc native configuration \
             metadata; the metadata was ignored"
        ));
        return None;
    }
    if component_kind != "EDIFIXED"
        || descriptor.attribute("kind") != Some("idoc")
        || descriptor.attribute("version") != Some("1")
        || descriptor
            .attributes()
            .any(|attribute| !matches!(attribute.name(), "kind" | "version"))
    {
        warnings.push(format!(
            "EDI component `{component_name}` has IDoc native configuration metadata with an \
             unsupported dialect, version, or attribute; the metadata was ignored"
        ));
        return None;
    }
    let mut children = descriptor.children();
    let Some(body) = children.next() else {
        warnings.push(format!(
            "EDI component `{component_name}` has invalid IDoc native configuration metadata \
             content; the metadata was ignored"
        ));
        return None;
    };
    if children.next().is_some() {
        warnings.push(format!(
            "EDI component `{component_name}` has mixed IDoc native configuration metadata \
             content; the metadata was ignored"
        ));
        return None;
    }
    let Some(contents) = body.text().filter(|_| body.is_text()) else {
        warnings.push(format!(
            "EDI component `{component_name}` has non-text IDoc native configuration metadata; \
             the metadata was ignored"
        ));
        return None;
    };
    if contents.len() > MAX_EMBEDDED_IDOC_DESCRIPTOR_JSON_BYTES {
        warnings.push(format!(
            "EDI component `{component_name}` has oversized IDoc native configuration metadata; \
             the metadata was ignored"
        ));
        return None;
    }
    match serde_json::from_str::<IdocNativeConfig>(contents) {
        Ok(descriptor) => Some(descriptor),
        Err(error) => {
            warnings.push(format!(
                "EDI component `{component_name}` has invalid IDoc native configuration \
                 metadata ({error}); the metadata was ignored"
            ));
            None
        }
    }
}

/// Reads ferrule's portable, self-describing EDI entry metadata. The typed
/// form is accepted only when every node declares cardinality and every leaf
/// has a supported scalar type, so ordinary vendor entry-tree fallbacks keep
/// their existing warning and conservative string shape.
fn typed_entry_tree_schema(entry: &roxmltree::Node<'_, '_>, is_root: bool) -> Option<SchemaNode> {
    let name = entry.attribute("name")?;
    if name.is_empty() {
        return None;
    }
    let repeating = match entry.attribute("ferrule-repeating")? {
        "0" => false,
        "1" => true,
        _ => return None,
    };
    if is_root && repeating {
        return None;
    }
    let entries = entry
        .children()
        .filter(|node| node.has_tag_name("entry"))
        .collect::<Vec<_>>();
    let declared_kind = entry.attribute("ferrule-kind");
    let mut node = match (declared_kind, entries.is_empty()) {
        (Some("group"), _) | (None, false) => {
            if entry.attribute("datatype").is_some() {
                return None;
            }
            SchemaNode::group(
                name,
                entries
                    .iter()
                    .map(|child| typed_entry_tree_schema(child, false))
                    .collect::<Option<Vec<_>>>()?,
            )
        }
        (Some("scalar") | None, true) => {
            let ty = match entry.attribute("datatype")? {
                "string" => ir::ScalarType::String,
                "integer" => ir::ScalarType::Int,
                "decimal" => ir::ScalarType::Float,
                "boolean" => ir::ScalarType::Bool,
                _ => return None,
            };
            SchemaNode::scalar(name, ty)
        }
        _ => return None,
    };
    node.repeating = repeating;
    node.fixed = entry.attribute("ferrule-fixed").map(str::to_string);
    Some(node)
}

/// Virtual X12 `ParserErrors_*` entries have no external configuration
/// definition, so an unexpanded copy-all source entry stays a placeholder
/// string leaf during entry-tree inference. When a copy-all edge connects it
/// to one matching non-repeating group on a typed X12 target (such as `C030`,
/// `MF_AK5 -> AK5`, or `MF_AK9 -> AK9`) with no descendant bindings or
/// competing target shape, recover its group structure from that target.
pub(super) fn refine_copied_parser_error_source_shapes(
    components: &mut [SchemaComponent],
    edge_from: &BTreeMap<u32, u32>,
    copy_all_targets: &BTreeSet<u32>,
    virtual_edi_parser_error_outputs: &BTreeSet<u32>,
    authoritative_edi_target_inputs: &BTreeSet<u32>,
) {
    if virtual_edi_parser_error_outputs.is_empty() || authoritative_edi_target_inputs.is_empty() {
        return;
    }
    let mut inferred = BTreeMap::<(usize, Vec<String>), Option<SchemaNode>>::new();
    let mut rejected = BTreeSet::<(usize, Vec<String>)>::new();
    for target in components.iter().filter(|component| {
        component.format == ComponentFormat::Edi
            && component.is_target()
            && component.options.edi_kind == Some(EdiBoundaryKind::X12)
    }) {
        for (input, target_path) in &target.ports {
            if target_path.is_empty()
                || !copy_all_targets.contains(input)
                || !authoritative_edi_target_inputs.contains(input)
            {
                continue;
            }
            let Some(feed) = edge_from
                .get(input)
                .filter(|feed| virtual_edi_parser_error_outputs.contains(feed))
            else {
                continue;
            };
            let Some(target_group) = schema_node_at(&target.schema, target_path)
                .filter(|node| !node.repeating && matches!(node.kind, SchemaKind::Group { .. }))
            else {
                continue;
            };
            if target.ports.iter().any(|(descendant, path)| {
                path.len() > target_path.len()
                    && path.starts_with(target_path)
                    && edge_from.contains_key(descendant)
            }) {
                continue;
            }
            let mut owners = components.iter().enumerate().filter_map(|(index, source)| {
                (source.format == ComponentFormat::Edi
                    && source.is_source
                    && !source.is_variable
                    && source.options.edi_kind == Some(EdiBoundaryKind::X12)
                    && source.output_keys.contains(feed))
                .then_some((index, source))
            });
            let Some((source_index, source)) = owners.next() else {
                continue;
            };
            if owners.next().is_some() {
                continue;
            }
            let Some(source_path) = source.ports.get(feed) else {
                continue;
            };
            let Some(source_node) = schema_node_at(&source.schema, source_path) else {
                continue;
            };
            if !is_plain_virtual_parser_error_leaf(source_node)
                || !parser_error_source_matches_target(&source_node.name, &target_group.name)
            {
                continue;
            }
            if source.output_keys.iter().any(|output| {
                source.ports.get(output).is_some_and(|path| {
                    path.len() > source_path.len() && path.starts_with(source_path)
                })
            }) {
                continue;
            }
            let Some(replacement) =
                sanitize_virtual_parser_error_group(&source_node.name, target_group, 0)
            else {
                continue;
            };
            let key = (source_index, source_path.clone());
            inferred
                .entry(key.clone())
                .and_modify(|candidate| {
                    if candidate.as_ref() != Some(&replacement) {
                        *candidate = None;
                        rejected.insert(key.clone());
                    }
                })
                .or_insert(Some(replacement));
        }
    }
    for ((source_index, source_path), replacement) in inferred {
        if rejected.contains(&(source_index, source_path.clone())) {
            continue;
        }
        let Some(replacement) = replacement else {
            continue;
        };
        if let Some(source) = components
            .get_mut(source_index)
            .and_then(|component| schema_node_at_mut(&mut component.schema, &source_path))
        {
            *source = replacement;
        }
    }
}

fn is_plain_virtual_parser_error_leaf(node: &SchemaNode) -> bool {
    !node.repeating
        && matches!(
            node.kind,
            SchemaKind::Scalar {
                ty: ir::ScalarType::String
            }
        )
        && node.fixed.is_none()
        && node.default.is_none()
        && node.value_generation.is_none()
}

fn parser_error_source_matches_target(source_name: &str, target_name: &str) -> bool {
    if source_name.starts_with("ParserErrors_")
        || target_name.starts_with("ParserErrors_")
        || is_x12_envelope_segment(target_name)
    {
        return false;
    }
    source_name == target_name
        || is_inferred_segment(source_name) && source_name.strip_prefix("MF_") == Some(target_name)
}

fn is_x12_envelope_segment(name: &str) -> bool {
    let segment = name.strip_prefix("MF_").unwrap_or(name);
    matches!(segment, "ISA" | "GS" | "ST" | "SE" | "GE" | "IEA")
}

fn sanitize_virtual_parser_error_group(
    name: &str,
    target_group: &SchemaNode,
    depth: usize,
) -> Option<SchemaNode> {
    if depth > 8 || target_group.repeating || is_x12_envelope_segment(name) {
        return None;
    }
    let SchemaKind::Group {
        children,
        dynamic: None,
        ..
    } = &target_group.kind
    else {
        return None;
    };
    if children.is_empty() {
        return None;
    }
    let mut sanitized = Vec::with_capacity(children.len());
    for child in children {
        if child.repeating
            || child.name.starts_with("ParserErrors_")
            || is_x12_envelope_segment(&child.name)
        {
            return None;
        }
        let next = match &child.kind {
            SchemaKind::Scalar { ty } => SchemaNode::scalar(child.name.clone(), *ty),
            SchemaKind::Group { .. } => {
                sanitize_virtual_parser_error_group(&child.name, child, depth + 1)?
            }
            SchemaKind::ScalarUnion { .. } => return None,
        };
        sanitized.push(next);
    }
    Some(SchemaNode::group(name, sanitized))
}

fn schema_node_at_mut<'a>(
    mut schema: &'a mut SchemaNode,
    path: &[String],
) -> Option<&'a mut SchemaNode> {
    for segment in path {
        let SchemaKind::Group { children, .. } = &mut schema.kind else {
            return None;
        };
        schema = children.iter_mut().find(|child| child.name == *segment)?;
    }
    Some(schema)
}

/// The reference application exposes parser-generated acknowledgement details as virtual X12
/// entry branches. They are not part of the message configuration, but their
/// connected scalar ports still need schema identities for graph validation.
fn merge_parser_error_entries(
    entry: &roxmltree::Node,
    schema: &mut SchemaNode,
    virtual_leaf_outputs: &mut BTreeSet<u32>,
) {
    let SchemaKind::Group { children, .. } = &mut schema.kind else {
        return;
    };
    let parent_is_segment = entry.attribute("name").is_some_and(is_inferred_segment);
    for child_entry in entry.children().filter(|node| node.has_tag_name("entry")) {
        let name = child_entry.attribute("name").unwrap_or_default();
        if name.starts_with("ParserErrors_") {
            if children.iter().all(|child| child.name != name)
                && let Some(parser_errors) =
                    entry_tree_schema(&child_entry, false, parent_is_segment)
            {
                for member in child_entry
                    .children()
                    .filter(|node| node.has_tag_name("entry"))
                {
                    collect_virtual_leaf_outkeys(&member, virtual_leaf_outputs);
                }
                children.push(parser_errors);
            }
            continue;
        }
        if let Some(child_schema) = children.iter_mut().find(|child| child.name == name) {
            merge_parser_error_entries(&child_entry, child_schema, virtual_leaf_outputs);
        }
    }
}

fn collect_virtual_leaf_outkeys(entry: &roxmltree::Node, outkeys: &mut BTreeSet<u32>) {
    let mut has_child_entry = false;
    for child in entry.children().filter(|node| node.has_tag_name("entry")) {
        has_child_entry = true;
        collect_virtual_leaf_outkeys(&child, outkeys);
    }
    if !has_child_entry
        && let Some(key) = entry.attribute("outkey").and_then(|key| key.parse().ok())
    {
        outkeys.insert(key);
    }
}

fn entry_tree_schema(
    entry: &roxmltree::Node,
    is_root: bool,
    parent_is_segment: bool,
) -> Option<SchemaNode> {
    let name = entry.attribute("name").unwrap_or("EDI");
    let is_segment = is_inferred_segment(name);
    let child_entries = entry
        .children()
        .filter(|node| node.has_tag_name("entry"))
        .collect::<Vec<_>>();
    let children = child_entries
        .iter()
        .filter_map(|child| entry_tree_schema(child, false, is_segment))
        .collect::<Vec<_>>();
    let connected = entry.attribute("inpkey").is_some() || entry.attribute("outkey").is_some();

    if child_entries.is_empty() {
        return connected.then(|| SchemaNode::scalar(name, ir::ScalarType::String));
    }
    if children.is_empty() && !connected && !is_root {
        return None;
    }

    let node = SchemaNode::group(name, children);
    if !is_root && !parent_is_segment && (connected || !is_segment) {
        Some(node.repeating())
    } else {
        Some(node)
    }
}

fn is_inferred_segment(name: &str) -> bool {
    let name = name.strip_prefix("MF_").unwrap_or(name);
    (2..=3).contains(&name.len())
        && name
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_uppercase())
        && name
            .chars()
            .all(|character| character.is_ascii_uppercase() || character.is_ascii_digit())
        && !name.strip_prefix("SG").is_some_and(|suffix| {
            !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
        })
}
