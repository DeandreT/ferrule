//! In-memory format dispatch and mapping execution for browser hosts.

use std::fmt;

use ir::Instance;
use mapping::Project;

mod admission;
pub use admission::UnsupportedContractFamily;
use admission::admit_boundary;

/// Instance document formats supported by the browser runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataFormat {
    Xml,
    Json,
    Csv,
    Xbrl,
}

impl fmt::Display for DataFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Xml => "XML",
            Self::Json => "JSON",
            Self::Csv => "CSV",
            Self::Xbrl => "XBRL",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataSide {
    Source,
    Target,
}

impl fmt::Display for DataSide {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Source => "source",
            Self::Target => "target",
        })
    }
}

/// A failure from one stage of browser-side mapping execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    InvalidProject(Vec<String>),
    FixedWidthNotExecutable {
        side: DataSide,
    },
    UnsupportedBoundaryContract {
        side: DataSide,
        family: UnsupportedContractFamily,
    },
    XbrlFormatRequired {
        side: DataSide,
    },
    XbrlBoundaryRequired {
        side: DataSide,
    },
    XbrlExtraSourceNotExecutable {
        name: String,
    },
    Parse {
        format: DataFormat,
        message: String,
    },
    Execute(String),
    Serialize {
        format: DataFormat,
        message: String,
    },
    CsvTargetNotRepeated,
    CsvFormatRequired {
        side: DataSide,
    },
    XmlSchemaHintsFormatRequired,
    CsvRepairDependency {
        side: DataSide,
        dependency: mapping::CsvTextRepairDependency,
    },
    Json5InterchangeDependency {
        side: DataSide,
        dependency: mapping::Json5InterchangeDependency,
    },
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FixedWidthNotExecutable { side } => write!(
                formatter,
                "the project {side} has a fixed-width layout, which the browser demo cannot execute; run this project with native Ferrule instead"
            ),
            Self::UnsupportedBoundaryContract { side, family } => write!(
                formatter,
                "the project {side} declares an unsupported browser contract ({family}); run this project with native Ferrule instead"
            ),
            Self::InvalidProject(issues) => {
                write!(
                    formatter,
                    "project has {} validation issue(s)",
                    issues.len()
                )
            }
            Self::XbrlFormatRequired { side } => {
                write!(
                    formatter,
                    "the project {side} is XBRL; select the XBRL format"
                )
            }
            Self::XbrlBoundaryRequired { side } => write!(
                formatter,
                "the XBRL {side} format requires XBRL boundary metadata in the project"
            ),
            Self::XbrlExtraSourceNotExecutable { name } => write!(
                formatter,
                "extra source `{name}` is an XBRL boundary and is not executable in the web demo"
            ),
            Self::Parse { format, message } => {
                write!(formatter, "could not parse {format} source: {message}")
            }
            Self::Execute(message) => write!(formatter, "mapping failed: {message}"),
            Self::Serialize { format, message } => {
                write!(formatter, "could not serialize {format} target: {message}")
            }
            Self::CsvRepairDependency { side, dependency } => {
                write!(formatter, "the project {side} requires {dependency}")
            }
            Self::Json5InterchangeDependency { side, dependency } => {
                write!(formatter, "the project {side}: {dependency}")
            }
            Self::CsvFormatRequired { side } => {
                write!(
                    formatter,
                    "the project {side} has CSV settings; select the CSV format"
                )
            }
            Self::XmlSchemaHintsFormatRequired => formatter
                .write_str("the project target requests XML schema hints; select the XML format"),
            Self::CsvTargetNotRepeated => {
                formatter.write_str("mapping did not produce a repeating row set for a CSV target")
            }
        }
    }
}

impl std::error::Error for RuntimeError {}

/// Parses one source document entirely in memory using the project's source
/// schema and format options.
pub fn parse_source(
    project: &Project,
    text: &str,
    format: DataFormat,
) -> Result<Instance, RuntimeError> {
    admit_boundary(&project.source_options, DataSide::Source)?;
    if (project.source_options.csv_preserve_empty_strings || project.source_options.csv_utf8_bom)
        && format != DataFormat::Csv
    {
        return Err(RuntimeError::CsvFormatRequired {
            side: DataSide::Source,
        });
    }
    let xml_options = xml_read_options(project, format)?;
    validate_xbrl_format(
        project.source_options.xbrl.is_some(),
        format,
        DataSide::Source,
    )?;
    match format {
        DataFormat::Xml => {
            let parsed = match &project.source_options.wsdl {
                Some(wsdl) => {
                    format_xml::from_wsdl_message_str(text, &project.source, wsdl.operation())
                }
                None => format_xml::from_str_with_options(text, &project.source, &xml_options),
            };
            parsed.map_err(|error| RuntimeError::Parse {
                format,
                message: error.to_string(),
            })
        }
        DataFormat::Json => {
            let parsed = if project.source_options.json_lines {
                format_json::from_lines(text, &project.source)
            } else if project.source_options.json5 {
                format_json::from_json5_str(text, &project.source)
            } else {
                format_json::from_str(text, &project.source)
            };
            parsed.map_err(|error| RuntimeError::Parse {
                format,
                message: error.to_string(),
            })
        }
        DataFormat::Csv => format_csv::from_str_with_options(
            text,
            &project.source,
            &format_csv::CsvReadOptions::from(&project.source_options),
        )
        .map(Instance::Repeated)
        .map_err(|error| RuntimeError::Parse {
            format,
            message: error.to_string(),
        }),
        DataFormat::Xbrl => {
            let options =
                project
                    .source_options
                    .xbrl
                    .as_ref()
                    .ok_or(RuntimeError::XbrlBoundaryRequired {
                        side: DataSide::Source,
                    })?;
            format_xbrl::from_str_with_options(text, &project.source, options).map_err(|error| {
                RuntimeError::Parse {
                    format,
                    message: error.to_string(),
                }
            })
        }
    }
}

/// Serializes one target document entirely in memory using the project's
/// target schema and format options.
pub fn serialize_target(
    project: &Project,
    target: &Instance,
    format: DataFormat,
) -> Result<String, RuntimeError> {
    admit_boundary(&project.target_options, DataSide::Target)?;
    if (project.target_options.csv_preserve_empty_strings || project.target_options.csv_utf8_bom)
        && format != DataFormat::Csv
    {
        return Err(RuntimeError::CsvFormatRequired {
            side: DataSide::Target,
        });
    }
    if project.target_options.xml_allow_inactive_root_type_members
        || project.target_options.xml_root_view_read_policy
    {
        return Err(RuntimeError::InvalidProject(vec![
            "XML root read policies are source-only".into(),
        ]));
    }
    validate_xbrl_format(
        project.target_options.xbrl.is_some(),
        format,
        DataSide::Target,
    )?;
    validate_xml_schema_hint_format(project, format)?;
    if project.target_options.xml_scalar_output.is_some() && format != DataFormat::Xml {
        return Err(RuntimeError::InvalidProject(vec![
            "explicit XML scalar output requires XML output".into(),
        ]));
    }
    project
        .target_options
        .validate_xml_schema_hint_options(true)
        .map_err(|message| RuntimeError::InvalidProject(vec![message]))?;
    match format {
        // Hints are emitted as root attributes only; their locations are
        // never resolved, so browser output needs no network access.
        DataFormat::Xml => format_xml::to_string_with_options(
            &project.target,
            target,
            &format_xml::XmlWriteOptions {
                scalar_output: project.target_options.xml_scalar_output.clone(),
                schema_hints: project.target_options.xml_schema_hints.clone(),
                ..Default::default()
            },
        )
        .map_err(|error| RuntimeError::Serialize {
            format,
            message: error.to_string(),
        }),
        DataFormat::Json => {
            let serialized = if project.target_options.json_lines {
                format_json::to_lines(&project.target, target)
            } else if project.target_options.json5 {
                format_json::to_json5_string(&project.target, target)
            } else {
                format_json::to_string(&project.target, target)
            };
            serialized.map_err(|error| RuntimeError::Serialize {
                format,
                message: error.to_string(),
            })
        }
        DataFormat::Csv => {
            let rows = target
                .as_repeated()
                .ok_or(RuntimeError::CsvTargetNotRepeated)?;
            format_csv::to_string_with_options(
                &project.target,
                rows,
                &format_csv::CsvWriteOptions::from(&project.target_options),
            )
            .map_err(|error| RuntimeError::Serialize {
                format,
                message: error.to_string(),
            })
        }
        DataFormat::Xbrl => {
            let options =
                project
                    .target_options
                    .xbrl
                    .as_ref()
                    .ok_or(RuntimeError::XbrlBoundaryRequired {
                        side: DataSide::Target,
                    })?;
            format_xbrl::to_string(&project.target, target, options).map_err(|error| {
                RuntimeError::Serialize {
                    format,
                    message: error.to_string(),
                }
            })
        }
    }
}

/// Validates and runs a project against source text, returning target text.
pub fn run(
    project: &Project,
    source_text: &str,
    source_format: DataFormat,
    target_format: DataFormat,
) -> Result<String, RuntimeError> {
    reject_xbrl_extra_sources(project)?;
    // Admit both boundaries before parsing or executing: even a valid source
    // must not hide an unsupported target behind a parse or mapping failure.
    admit_boundary(&project.source_options, DataSide::Source)?;
    admit_boundary(&project.target_options, DataSide::Target)?;
    validate_xbrl_format(
        project.source_options.xbrl.is_some(),
        source_format,
        DataSide::Source,
    )?;
    validate_xbrl_format(
        project.target_options.xbrl.is_some(),
        target_format,
        DataSide::Target,
    )?;
    validate_xml_schema_hint_format(project, target_format)?;
    let issues: Vec<String> = engine::validate(project)
        .into_iter()
        .map(|issue| issue.to_string())
        .collect();
    if !issues.is_empty() {
        return Err(RuntimeError::InvalidProject(issues));
    }
    let source = parse_source(project, source_text, source_format)?;
    let execution = engine::ExecutionContext::bare().with_xml_serializer(&WebXmlSerializer);
    let target = engine::run_with_context(project, &source, &execution)
        .map_err(|error| RuntimeError::Execute(error.to_string()))?;
    serialize_target(project, &target, target_format)
}

struct WebXmlSerializer;

impl engine::XmlSerializer for WebXmlSerializer {
    fn serialize_xml(
        &self,
        schema: &ir::SchemaNode,
        instance: &Instance,
        options: engine::XmlSerializeOptions<'_>,
    ) -> Result<String, String> {
        let write_options = format_xml::XmlWriteOptions {
            scalar_output: None,
            declaration: options.declaration,
            indent: options.indent,
            default_namespace: options.default_namespace.map(str::to_owned),
            schema_hints: None,
        };
        format_xml::to_string_with_options(schema, instance, &write_options)
            .map_err(|error| error.to_string())
    }
}

fn xml_read_options(
    project: &Project,
    format: DataFormat,
) -> Result<format_xml::XmlReadOptions, RuntimeError> {
    let options = &project.source_options;
    let read = format_xml::XmlReadOptions {
        allow_inactive_root_type_members: options.xml_allow_inactive_root_type_members,
        root_view_policy: options.xml_root_view_read_policy,
    };
    if !read.allow_inactive_root_type_members && !read.root_view_policy {
        return Ok(read);
    }
    let accepted = mapping::FormatOptions {
        xml_document: true,
        xml_allow_inactive_root_type_members: true,
        xml_root_view_read_policy: read.root_view_policy,
        ..Default::default()
    };
    let remote = project.source_path.as_deref().is_some_and(|path| {
        path.split_once("://").is_some_and(|(scheme, _)| {
            scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")
        })
    });
    // Direct parse_source callers bypass graph validation, but the opt-in
    // boundary must still obey the same closed profile as validated runs.
    if format != DataFormat::Xml
        || options != &accepted
        || remote
        || !ir::xml_inactive_root_type_members_are_supported(&project.source)
        || (read.root_view_policy && !ir::xml_root_view_read_policy_is_supported(&project.source))
    {
        return Err(RuntimeError::InvalidProject(vec![
            "XML root read policies require a closed flat typed local XML source, XML selection and no other format options".into(),
        ]));
    }
    Ok(read)
}

fn reject_xbrl_extra_sources(project: &Project) -> Result<(), RuntimeError> {
    if let Some(source) = project
        .extra_sources
        .iter()
        .find(|source| source.options.xbrl.is_some())
    {
        return Err(RuntimeError::XbrlExtraSourceNotExecutable {
            name: source.name.clone(),
        });
    }
    Ok(())
}

fn validate_xml_schema_hint_format(
    project: &Project,
    format: DataFormat,
) -> Result<(), RuntimeError> {
    if project.target_options.xml_schema_hints.is_some() && format != DataFormat::Xml {
        return Err(RuntimeError::XmlSchemaHintsFormatRequired);
    }
    Ok(())
}

fn validate_xbrl_format(
    has_boundary: bool,
    format: DataFormat,
    side: DataSide,
) -> Result<(), RuntimeError> {
    match (has_boundary, format == DataFormat::Xbrl) {
        (true, false) => Err(RuntimeError::XbrlFormatRequired { side }),
        (false, true) => Err(RuntimeError::XbrlBoundaryRequired { side }),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod fixed_width_tests;

#[cfg(test)]
mod xml_schema_hint_tests;

#[cfg(test)]
mod xml_root_policy_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{ScalarType, SchemaNode, Value, XML_TEXT_FIELD};
    use mapping::{
        Binding, FormatOptions, Graph, NamedSource, Node, Scope, ScopeIteration,
        WsdlMessageOptions, XbrlBoundaryOptions, XbrlNamespaceBinding,
    };

    const XBRLI: &str = "http://www.xbrl.org/2003/instance";

    fn scalar_project(iterate_rows: bool) -> Project {
        let source = SchemaNode::group(
            "Source",
            vec![
                SchemaNode::scalar("name", ScalarType::String),
                SchemaNode::scalar("age", ScalarType::Int),
            ],
        );
        let target = SchemaNode::group(
            "Target",
            vec![
                SchemaNode::scalar("name", ScalarType::String),
                SchemaNode::scalar("age", ScalarType::Int),
            ],
        );
        let mut graph = Graph::default();
        graph.nodes.insert(
            0,
            Node::SourceField {
                path: vec!["name".into()],
                frame: None,
            },
        );
        graph.nodes.insert(
            1,
            Node::SourceField {
                path: vec!["age".into()],
                frame: None,
            },
        );
        Project {
            execution_contract: None,
            source,
            target,
            source_path: None,
            target_path: None,
            source_options: FormatOptions::default(),
            target_options: FormatOptions::default(),
            extra_sources: Vec::new(),
            extra_targets: Vec::new(),
            failure_rules: Vec::new(),
            user_functions: Default::default(),
            graph,
            root: Scope {
                iteration: if iterate_rows {
                    ScopeIteration::Source(Vec::new())
                } else {
                    ScopeIteration::None
                },
                bindings: vec![
                    Binding {
                        target_field: "name".into(),
                        node: 0,
                    },
                    Binding {
                        target_field: "age".into(),
                        node: 1,
                    },
                ],
                ..Scope::default()
            },
        }
    }

    #[test]
    fn direct_codecs_refuse_json5_metadata_before_any_format_dispatch() {
        for internal in [false, true] {
            let mut project = scalar_project(false);
            let dependency =
                mapping::Json5InterchangeDependency::ComponentSetting { value: "1".into() };
            for options in [&mut project.source_options, &mut project.target_options] {
                if internal {
                    options.mfd_json5_string_dependencies.push(
                        mapping::Json5StringInterchangeDependency {
                            component: "adapter".into(),
                            kind: mapping::Json5StringComponentKind::Parser,
                            dependency: dependency.clone(),
                            input_instance: None,
                            output_instance: None,
                        },
                    );
                } else {
                    options.json5_interchange_dependency = Some(dependency.clone());
                }
            }
            for format in [
                DataFormat::Json,
                DataFormat::Xml,
                DataFormat::Csv,
                DataFormat::Xbrl,
            ] {
                assert_eq!(
                    parse_source(&project, "not input", format),
                    Err(RuntimeError::Json5InterchangeDependency {
                        side: DataSide::Source,
                        dependency: dependency.clone()
                    })
                );
                assert_eq!(
                    serialize_target(&project, &Instance::Scalar(Value::Null), format),
                    Err(RuntimeError::Json5InterchangeDependency {
                        side: DataSide::Target,
                        dependency: dependency.clone()
                    })
                );
            }
        }
    }

    fn xbrl_source_project() -> Result<Project, Box<dyn std::error::Error>> {
        let mut source_row = SchemaNode::group(
            "rows",
            vec![
                SchemaNode::group(
                    "period",
                    vec![SchemaNode::scalar("instant", ScalarType::String)],
                ),
                SchemaNode::scalar("Amount", ScalarType::Int),
            ],
        );
        source_row.repeating = true;
        let mut target_row =
            SchemaNode::group("row", vec![SchemaNode::scalar("Amount", ScalarType::Int)]);
        target_row.repeating = true;

        let mut graph = Graph::default();
        graph.nodes.insert(
            0,
            Node::SourceField {
                path: vec!["Amount".into()],
                frame: Some(vec!["rows".into()]),
            },
        );
        let mut project = scalar_project(false);
        project.source = SchemaNode::group("xbrl", vec![source_row]);
        project.target = SchemaNode::group("Result", vec![target_row]);
        project.source_options.xbrl = Some(
            XbrlBoundaryOptions::external_source("taxonomy.xsd")?.with_namespace_bindings(vec![
                XbrlNamespaceBinding::new(vec!["rows".into(), "period".into()], XBRLI)?,
                XbrlNamespaceBinding::new(
                    vec!["rows".into(), "period".into(), "instant".into()],
                    XBRLI,
                )?,
                XbrlNamespaceBinding::new(vec!["rows".into(), "Amount".into()], "urn:facts")?,
            ])?,
        );
        project.graph = graph;
        project.root = Scope {
            children: vec![Scope {
                target_field: "row".into(),
                iteration: ScopeIteration::Source(vec!["rows".into()]),
                bindings: vec![Binding {
                    target_field: "Amount".into(),
                    node: 0,
                }],
                ..Scope::default()
            }],
            ..Scope::default()
        };
        Ok(project)
    }

    fn xbrl_target_project() -> Result<Project, Box<dyn std::error::Error>> {
        let mut source_row = SchemaNode::group(
            "row",
            vec![
                SchemaNode::scalar("Entity", ScalarType::String),
                SchemaNode::scalar("Instant", ScalarType::String),
                SchemaNode::scalar("Label", ScalarType::String),
            ],
        );
        source_row.repeating = true;
        let mut target_row = SchemaNode::group(
            "rows",
            vec![
                SchemaNode::group(
                    "identifier",
                    vec![
                        SchemaNode::scalar("scheme", ScalarType::String).attribute(),
                        SchemaNode::scalar(XML_TEXT_FIELD, ScalarType::String).text(),
                    ],
                ),
                SchemaNode::group(
                    "period",
                    vec![SchemaNode::scalar("instant", ScalarType::String)],
                ),
                SchemaNode::scalar("Label", ScalarType::String),
            ],
        );
        target_row.repeating = true;

        let mut graph = Graph::default();
        for (id, field) in [(0, "Entity"), (1, "Instant"), (2, "Label")] {
            graph.nodes.insert(
                id,
                Node::SourceField {
                    path: vec![field.into()],
                    frame: Some(vec!["row".into()]),
                },
            );
        }
        graph.nodes.insert(
            3,
            Node::Const {
                value: Value::String("urn:web-demo".into()),
            },
        );

        let mut project = scalar_project(false);
        project.source = SchemaNode::group("Source", vec![source_row]);
        project.target = SchemaNode::group("xbrl", vec![target_row]);
        project.target_options.xbrl = Some(
            XbrlBoundaryOptions::external_target("taxonomy.xsd", None)?.with_namespace_bindings(
                vec![
                    XbrlNamespaceBinding::new(vec!["rows".into(), "identifier".into()], XBRLI)?,
                    XbrlNamespaceBinding::new(vec!["rows".into(), "period".into()], XBRLI)?,
                    XbrlNamespaceBinding::new(vec!["rows".into(), "Label".into()], "urn:facts")?,
                ],
            )?,
        );
        project.graph = graph;
        project.root = Scope {
            children: vec![Scope {
                target_field: "rows".into(),
                iteration: ScopeIteration::Source(vec!["row".into()]),
                bindings: vec![Binding {
                    target_field: "Label".into(),
                    node: 2,
                }],
                children: vec![
                    Scope {
                        target_field: "identifier".into(),
                        bindings: vec![
                            Binding {
                                target_field: "scheme".into(),
                                node: 3,
                            },
                            Binding {
                                target_field: XML_TEXT_FIELD.into(),
                                node: 0,
                            },
                        ],
                        ..Scope::default()
                    },
                    Scope {
                        target_field: "period".into(),
                        bindings: vec![Binding {
                            target_field: "instant".into(),
                            node: 1,
                        }],
                        ..Scope::default()
                    },
                ],
                ..Scope::default()
            }],
            ..Scope::default()
        };
        Ok(project)
    }

    #[test]
    fn runs_xml_source_to_json_target() {
        let project = scalar_project(false);

        let output = run(
            &project,
            "<Source><name>Ada</name><age>37</age></Source>",
            DataFormat::Xml,
            DataFormat::Json,
        )
        .unwrap();

        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&output).unwrap(),
            serde_json::json!({"name": "Ada", "age": 37})
        );
    }

    #[test]
    fn parses_wsdl_soap_source_in_memory() -> Result<(), Box<dyn std::error::Error>> {
        let mut project = scalar_project(false);
        project.source = SchemaNode::group(
            "LookupSoapIn",
            vec![SchemaNode::group(
                "parameters",
                vec![SchemaNode::scalar("city", ScalarType::String)],
            )],
        );
        project.source_options.xml_document = true;
        project.source_options.wsdl = Some(WsdlMessageOptions::request(
            "lookup.wsdl",
            "{urn:test}LookupService",
            "LookupPort",
            "{urn:test}Lookup",
        )?);

        let source = parse_source(
            &project,
            r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/">
                <s:Body><Lookup><city>Boston</city></Lookup></s:Body>
            </s:Envelope>"#,
            DataFormat::Xml,
        )?;

        assert_eq!(
            source,
            Instance::Group(
                (vec![(
                    "parameters".into(),
                    Instance::Group(
                        (vec![(
                            "city".into(),
                            Instance::Scalar(Value::String("Boston".into())),
                        )])
                        .into()
                    ),
                )])
                .into()
            )
        );
        Ok(())
    }

    #[test]
    fn json_lines_options_apply_to_browser_input_and_output() {
        let mut project = scalar_project(true);
        project.source_options.json_lines = true;
        project.target_options.json_lines = true;

        let output = run(
            &project,
            "{\"name\":\"Ada\",\"age\":37}\n{\"name\":\"Grace\",\"age\":42}\n",
            DataFormat::Json,
            DataFormat::Json,
        )
        .unwrap();

        assert_eq!(
            output,
            "{\"name\":\"Ada\",\"age\":37}\n{\"name\":\"Grace\",\"age\":42}\n"
        );
    }

    #[test]
    fn json5_options_apply_to_browser_input_and_output() {
        let mut project = scalar_project(false);
        project.source_options.json5 = true;
        project.target_options.json5 = true;

        let output = run(
            &project,
            "{name: 'Ada', age: 37,}",
            DataFormat::Json,
            DataFormat::Json,
        )
        .unwrap();

        assert!(output.contains("name"));
        let parsed = format_json::from_json5_str(&output, &project.target).unwrap();
        let expected =
            format_json::from_str(r#"{"name":"Ada","age":37}"#, &project.target).unwrap();
        assert_eq!(parsed, expected);
    }

    #[test]
    fn csv_options_and_repeated_rows_apply_to_both_sides() {
        let mut project = scalar_project(true);
        project.source_options.delimiter = Some(';');
        project.target_options.delimiter = Some('|');
        project.target_options.has_header_row = Some(false);

        let output = run(
            &project,
            "name;age\nAda;37\nGrace;42\n",
            DataFormat::Csv,
            DataFormat::Csv,
        )
        .unwrap();

        assert_eq!(output, "Ada|37\nGrace|42\n");
    }

    #[test]
    fn persisted_csv_repairs_reject_all_browser_format_selections() {
        let dependency =
            mapping::CsvTextRepairDependency::new(mapping::CsvTextRepairCause::Encoding);
        let mut project = scalar_project(true);
        project.source_options.csv_text_repair_dependency = Some(dependency);
        project = mapping::project_file::decode_str(
            &mapping::project_file::encode_pretty(&project).unwrap(),
        )
        .unwrap();
        for format in [
            DataFormat::Csv,
            DataFormat::Json,
            DataFormat::Xml,
            DataFormat::Xbrl,
        ] {
            assert_eq!(
                parse_source(&project, "not a document", format),
                Err(RuntimeError::CsvRepairDependency {
                    side: DataSide::Source,
                    dependency
                })
            );
        }
        project.source_options.csv_text_repair_dependency = None;
        let source = parse_source(&project, "name,age\nAda,37\n", DataFormat::Csv).unwrap();
        let target = engine::run(&project, &source).unwrap();
        project.target_options.csv_text_repair_dependency = Some(dependency);
        for format in [
            DataFormat::Csv,
            DataFormat::Json,
            DataFormat::Xml,
            DataFormat::Xbrl,
        ] {
            assert_eq!(
                serialize_target(&project, &target, format),
                Err(RuntimeError::CsvRepairDependency {
                    side: DataSide::Target,
                    dependency
                })
            );
        }
        project.target_options.csv_text_repair_dependency = None;
        assert_eq!(
            serialize_target(&project, &target, DataFormat::Csv).unwrap(),
            "name,age\nAda,37\n"
        );
    }

    #[test]
    fn browser_csv_output_text_carries_exact_utf8_bom_bytes() {
        let mut project = scalar_project(true);
        project.target_options.csv_utf8_bom = true;
        let output = run(
            &project,
            "name,age\nAda,37\n",
            DataFormat::Csv,
            DataFormat::Csv,
        )
        .unwrap();
        assert_eq!(output.as_bytes(), b"\xef\xbb\xbfname,age\nAda,37\n");
        project.source_options.csv_utf8_bom = true;
        assert_eq!(
            run(
                &project,
                "\u{feff}name,age\nAda,37\n",
                DataFormat::Csv,
                DataFormat::Csv,
            )
            .unwrap()
            .as_bytes(),
            output.as_bytes()
        );
        assert_eq!(
            parse_source(&project, "{}", DataFormat::Json),
            Err(RuntimeError::CsvFormatRequired {
                side: DataSide::Source
            })
        );
    }

    #[test]
    fn browser_csv_retains_empty_text_and_complete_quote_dialect() {
        let mut project = scalar_project(true);
        project.source_options.csv_preserve_empty_strings = true;
        project.source_options.csv_quote = Some('\'');
        project.target_options.csv_quote = Some('\'');
        let text = "name,age\n'',37\n'O''Neil, Jr.',42\n";
        assert_eq!(
            run(&project, text, DataFormat::Csv, DataFormat::Csv).unwrap(),
            "name,age\n,37\n'O''Neil, Jr.',42\n"
        );
        let source = parse_source(&project, text, DataFormat::Csv).unwrap();
        assert_eq!(
            source.as_repeated().unwrap()[0]
                .field("name")
                .and_then(Instance::as_scalar),
            Some(&Value::String(String::new()))
        );
        assert_eq!(
            parse_source(&project, "{}", DataFormat::Json),
            Err(RuntimeError::CsvFormatRequired {
                side: DataSide::Source
            })
        );
        project.source_options.csv_quote = None;
        project.target_options.csv_quote = None;
        project.source_options.csv_quote_disabled = true;
        project.target_options.csv_quote_disabled = true;
        let text = "name,age\n\"Ada\",37\n";
        assert_eq!(
            run(&project, text, DataFormat::Csv, DataFormat::Csv).unwrap(),
            text
        );
        // Writers retain the same typed quoting failures as filesystem hosts.
        let source = parse_source(&project, text, DataFormat::Csv).unwrap();
        let ir::Instance::Repeated(mut rows) = source else {
            panic!("expected rows")
        };
        let ir::Instance::Group(fields) = &mut rows[0] else {
            panic!("expected row")
        };
        fields[0].1 = Instance::Scalar(Value::String("a,b".into()));
        assert!(serialize_target(&project, &Instance::Repeated(rows), DataFormat::Csv).is_err());
    }

    #[test]
    fn csv_target_requires_a_repeated_row_set() {
        let project = scalar_project(false);

        let error = run(
            &project,
            r#"{"name":"Ada","age":37}"#,
            DataFormat::Json,
            DataFormat::Csv,
        )
        .unwrap_err();

        assert_eq!(error, RuntimeError::CsvTargetNotRepeated);
    }

    #[test]
    fn xbrl_boundaries_and_selected_formats_must_agree() -> Result<(), Box<dyn std::error::Error>> {
        let project = xbrl_source_project()?;

        assert_eq!(
            parse_source(&project, "not,csv", DataFormat::Csv),
            Err(RuntimeError::XbrlFormatRequired {
                side: DataSide::Source,
            })
        );
        let project = scalar_project(false);
        assert_eq!(
            parse_source(&project, "<xbrl/>", DataFormat::Xbrl),
            Err(RuntimeError::XbrlBoundaryRequired {
                side: DataSide::Source,
            })
        );
        let mut project = scalar_project(false);
        project.target_options.xbrl =
            Some(XbrlBoundaryOptions::external_target("taxonomy.xsd", None)?);
        assert_eq!(
            serialize_target(
                &project,
                &Instance::Group((Vec::new()).into()),
                DataFormat::Xml
            ),
            Err(RuntimeError::XbrlFormatRequired {
                side: DataSide::Target,
            })
        );
        project.target_options.xbrl = None;
        assert_eq!(
            serialize_target(
                &project,
                &Instance::Group((Vec::new()).into()),
                DataFormat::Xbrl
            ),
            Err(RuntimeError::XbrlBoundaryRequired {
                side: DataSide::Target,
            })
        );
        Ok(())
    }

    #[test]
    fn runs_xbrl_source_to_json_target() -> Result<(), Box<dyn std::error::Error>> {
        let project = xbrl_source_project()?;
        let source = r#"<xbrli:xbrl xmlns:xbrli="http://www.xbrl.org/2003/instance" xmlns:f="urn:facts">
          <xbrli:context id="c"><xbrli:entity><xbrli:identifier scheme="urn:id">Entity</xbrli:identifier></xbrli:entity><xbrli:period><xbrli:instant>2026-06-30</xbrli:instant></xbrli:period></xbrli:context>
          <f:Amount contextRef="c">11</f:Amount>
        </xbrli:xbrl>"#;

        let output = run(&project, source, DataFormat::Xbrl, DataFormat::Json)?;

        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&output)?,
            serde_json::json!({"row": [{"Amount": 11}]})
        );
        Ok(())
    }

    #[test]
    fn runs_json_source_to_xbrl_target() -> Result<(), Box<dyn std::error::Error>> {
        let project = xbrl_target_project()?;
        let output = run(
            &project,
            r#"{"row":[{"Entity":"Entity","Instant":"2026-06-30","Label":"Ready"}]}"#,
            DataFormat::Json,
            DataFormat::Xbrl,
        )?;

        assert!(output.contains("<xbrli:identifier scheme=\"urn:web-demo\">Entity"));
        assert!(output.contains("<xbrli:instant>2026-06-30</xbrli:instant>"));
        assert!(output.contains("contextRef=\"c1\">Ready"));
        Ok(())
    }

    #[test]
    fn xbrl_extra_source_rejects_before_execution() -> Result<(), Box<dyn std::error::Error>> {
        let mut project = scalar_project(false);
        project.extra_sources.push(NamedSource {
            name: "filing".to_owned(),
            path: "filing.xbrl".to_owned(),
            schema: SchemaNode::group("Filing", Vec::new()),
            options: FormatOptions {
                xbrl: Some(XbrlBoundaryOptions::external_source("taxonomy.xsd")?),
                ..FormatOptions::default()
            },
            dynamic_path: None,
        });

        assert_eq!(
            run(
                &project,
                "not valid JSON",
                DataFormat::Json,
                DataFormat::Xml,
            ),
            Err(RuntimeError::XbrlExtraSourceNotExecutable {
                name: "filing".to_owned(),
            })
        );
        Ok(())
    }

    #[test]
    fn match_pattern_builtin_runs_in_browser_runtime() {
        let mut project = scalar_project(false);
        project.target = SchemaNode::group(
            "Target",
            vec![SchemaNode::scalar("matched", ScalarType::Bool)],
        );
        project.graph.nodes.insert(
            2,
            Node::Const {
                value: Value::String(r"[A-Z]+-\d+".into()),
            },
        );
        project.graph.nodes.insert(
            3,
            Node::Call {
                function: "match_pattern".into(),
                args: vec![0, 2],
            },
        );
        project.root.bindings = vec![Binding {
            target_field: "matched".into(),
            node: 3,
        }];

        let matched = run(
            &project,
            r#"{"name":"AB-12","age":1}"#,
            DataFormat::Json,
            DataFormat::Json,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&matched).unwrap(),
            serde_json::json!({"matched": true})
        );

        let partial = run(
            &project,
            r#"{"name":"AB-12-extra","age":1}"#,
            DataFormat::Json,
            DataFormat::Json,
        )
        .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&partial).unwrap(),
            serde_json::json!({"matched": false})
        );
    }
}
