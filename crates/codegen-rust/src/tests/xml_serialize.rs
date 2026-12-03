use std::collections::BTreeMap;

use ir::{
    Instance, XML_MIXED_CONTENT_FIELD, XML_MIXED_CONTENT_VALUE_FIELD, XML_NODE_NAME_FIELD,
    XML_TYPE_FIELD, XmlRepeatingChoice,
};
use mapping::{
    Binding as MappingBinding, Graph, Node, Project, Scope, ScopeConstruction, ScopeIteration,
};

use super::*;

fn field(name: &str, value: Instance) -> (String, Instance) {
    (name.into(), value)
}

fn group(fields: impl IntoIterator<Item = (String, Instance)>) -> Instance {
    Instance::Group((fields.into_iter().collect::<Vec<_>>()).into())
}

fn repeated(items: impl IntoIterator<Item = Instance>) -> Instance {
    Instance::Repeated(items.into_iter().collect())
}

fn scalar(value: Value) -> Instance {
    Instance::Scalar(value)
}

fn string(value: &str) -> Value {
    Value::String(value.into())
}

fn item_schema() -> SchemaNode {
    let mut child = SchemaNode::recursive_group("Child", "Item");
    child.nillable = true;
    let mut schema = SchemaNode::group(
        "Item",
        vec![
            SchemaNode::scalar("id", ScalarType::String).attribute(),
            SchemaNode::scalar("Name", ScalarType::String),
            SchemaNode::group(
                "Details",
                vec![SchemaNode::scalar("Code", ScalarType::String)],
            ),
            SchemaNode::scalar("Optional", ScalarType::String),
            SchemaNode::scalar("Nil", ScalarType::String).nillable(),
            SchemaNode::scalar("Tag", ScalarType::String).repeating(),
            address_schema(),
            SchemaNode::scalar("ChoiceCode", ScalarType::String).repeating(),
            SchemaNode::scalar("ChoiceAmount", ScalarType::Int).repeating(),
            child,
        ],
    );
    assert!(schema.set_xml_repeating_choices(vec![XmlRepeatingChoice {
        required: false,
        repeating: true,
        members: vec!["ChoiceCode".into(), "ChoiceAmount".into()],
    }]));
    schema
}

fn address_schema() -> SchemaNode {
    let alternatives = vec![
        ir::GroupAlternative {
            name: "{urn:ferrule:types}Domestic".into(),
            members: vec!["Name".into(), "State".into(), "Zip".into()],
            required: vec!["State".into(), "Zip".into()],
            constraints: Vec::new(),
        },
        ir::GroupAlternative {
            name: "{urn:ferrule:types}International".into(),
            members: vec!["Name".into(), "Postcode".into()],
            required: vec!["Postcode".into()],
            constraints: Vec::new(),
        },
    ];
    let Some(schema) = SchemaNode::group(
        "Address",
        vec![
            SchemaNode::scalar("Name", ScalarType::String),
            SchemaNode::scalar("State", ScalarType::String),
            SchemaNode::scalar("Zip", ScalarType::Int),
            SchemaNode::scalar("Postcode", ScalarType::String),
        ],
    )
    .with_alternatives(alternatives) else {
        panic!("test XML type alternatives are valid");
    };
    schema
}

fn project() -> Project {
    let item = item_schema();
    Project {
        execution_contract: None,
        source: SchemaNode::group(
            "Source",
            vec![SchemaNode::group("Rows", vec![item.clone()]).repeating()],
        ),
        target: SchemaNode::group(
            "Target",
            vec![
                SchemaNode::group(
                    "Row",
                    vec![
                        SchemaNode::scalar("Pretty", ScalarType::String),
                        SchemaNode::scalar("Compact", ScalarType::String),
                    ],
                )
                .repeating(),
            ],
        ),
        source_path: None,
        target_path: None,
        source_options: Default::default(),
        target_options: Default::default(),
        extra_sources: Vec::new(),
        extra_targets: Vec::new(),
        failure_rules: Vec::new(),
        user_functions: BTreeMap::new(),
        graph: Graph {
            nodes: BTreeMap::from([
                (
                    1,
                    Node::XmlSerialize {
                        path: vec!["Item".into()],
                        frame: Some(vec!["Rows".into()]),
                        schema: Box::new(item.clone()),
                        declaration: true,
                        indent: true,
                        namespace: Some("urn:ferrule:test".into()),
                    },
                ),
                (
                    2,
                    Node::XmlSerialize {
                        path: vec!["Item".into()],
                        frame: Some(vec!["Rows".into()]),
                        schema: Box::new(item),
                        declaration: false,
                        indent: false,
                        namespace: None,
                    },
                ),
            ]),
        },
        root: Scope {
            children: vec![Scope {
                target_field: "Row".into(),
                iteration: ScopeIteration::Source(vec!["Rows".into()]),
                construction: ScopeConstruction::Constructed,
                bindings: vec![
                    MappingBinding {
                        target_field: "Pretty".into(),
                        node: 1,
                    },
                    MappingBinding {
                        target_field: "Compact".into(),
                        node: 2,
                    },
                ],
                ..Scope::default()
            }],
            ..Scope::default()
        },
    }
}

fn source() -> Instance {
    group([field(
        "Rows",
        repeated([group([field(
            "Item",
            group([
                field("id", scalar(string("A&\"1\n"))),
                field("Name", scalar(string("Alpha & \"Beta\""))),
                field("Details", group([field("Code", scalar(string("D<1")))])),
                field("Optional", scalar(Value::Null)),
                field("Nil", scalar(Value::xml_nil())),
                field(
                    "Tag",
                    repeated([scalar(string("one")), scalar(string("two"))]),
                ),
                field(
                    "Address",
                    group([
                        field(
                            XML_TYPE_FIELD,
                            scalar(string("{urn:ferrule:types}Domestic")),
                        ),
                        field("Name", scalar(string("Ada"))),
                        field("State", scalar(string("WA"))),
                        field("Zip", scalar(Value::Int(98101))),
                        field("Postcode", scalar(Value::Null)),
                    ]),
                ),
                field(
                    "ChoiceCode",
                    repeated([scalar(string("A")), scalar(string("B"))]),
                ),
                field("ChoiceAmount", repeated([scalar(Value::Int(2))])),
                field(
                    XML_MIXED_CONTENT_FIELD,
                    repeated([
                        group([
                            field(XML_NODE_NAME_FIELD, scalar(string("Name"))),
                            field(
                                XML_MIXED_CONTENT_VALUE_FIELD,
                                scalar(string("Alpha & \"Beta\"")),
                            ),
                        ]),
                        group([
                            field(XML_NODE_NAME_FIELD, scalar(string("Details"))),
                            field(
                                XML_MIXED_CONTENT_VALUE_FIELD,
                                group([field("Code", scalar(string("D<1")))]),
                            ),
                        ]),
                        group([
                            field(XML_NODE_NAME_FIELD, scalar(string("Nil"))),
                            field(XML_MIXED_CONTENT_VALUE_FIELD, scalar(Value::xml_nil())),
                        ]),
                        group([
                            field(XML_NODE_NAME_FIELD, scalar(string("Tag"))),
                            field(XML_MIXED_CONTENT_VALUE_FIELD, scalar(string("one"))),
                        ]),
                        group([
                            field(XML_NODE_NAME_FIELD, scalar(string("Tag"))),
                            field(XML_MIXED_CONTENT_VALUE_FIELD, scalar(string("two"))),
                        ]),
                        group([
                            field(XML_NODE_NAME_FIELD, scalar(string("Address"))),
                            field(
                                XML_MIXED_CONTENT_VALUE_FIELD,
                                group([
                                    field(
                                        XML_TYPE_FIELD,
                                        scalar(string("{urn:ferrule:types}Domestic")),
                                    ),
                                    field("Name", scalar(string("Ada"))),
                                    field("State", scalar(string("WA"))),
                                    field("Zip", scalar(Value::Int(98101))),
                                    field("Postcode", scalar(Value::Null)),
                                ]),
                            ),
                        ]),
                        group([
                            field(XML_NODE_NAME_FIELD, scalar(string("ChoiceCode"))),
                            field(XML_MIXED_CONTENT_VALUE_FIELD, scalar(string("A"))),
                        ]),
                        group([
                            field(XML_NODE_NAME_FIELD, scalar(string("ChoiceAmount"))),
                            field(XML_MIXED_CONTENT_VALUE_FIELD, scalar(Value::Int(2))),
                        ]),
                        group([
                            field(XML_NODE_NAME_FIELD, scalar(string("ChoiceCode"))),
                            field(XML_MIXED_CONTENT_VALUE_FIELD, scalar(string("B"))),
                        ]),
                        group([
                            field(XML_NODE_NAME_FIELD, scalar(string("Child"))),
                            field(
                                XML_MIXED_CONTENT_VALUE_FIELD,
                                group([field("Name", scalar(string("Nested")))]),
                            ),
                        ]),
                    ]),
                ),
                field("Child", group([field("Name", scalar(string("Nested")))])),
            ]),
        )])]),
    )])
}

fn expected(output: &Instance, field_name: &str) -> String {
    output
        .field("Row")
        .and_then(Instance::as_repeated)
        .and_then(|rows| rows.first())
        .and_then(|row| row.field(field_name))
        .and_then(Instance::as_scalar)
        .and_then(|value| match value {
            Value::String(value) => Some(value.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("engine output contains {field_name}"))
}

#[test]
fn generated_xml_serialization_matches_engine_and_retains_typed_errors() {
    let project = project();
    let input = source();
    struct TestXmlSerializer;
    impl engine::XmlSerializer for TestXmlSerializer {
        fn serialize_xml(
            &self,
            schema: &ir::SchemaNode,
            instance: &ir::Instance,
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
    let context = engine::ExecutionContext::bare().with_xml_serializer(&TestXmlSerializer);
    let engine_output =
        engine::run_with_context(&project, &input, &context).expect("interpreter serializes XML");
    let pretty = expected(&engine_output, "Pretty");
    let compact = expected(&engine_output, "Compact");
    assert!(pretty.contains("\n    <Code>D&lt;1</Code>"), "{pretty}");
    assert!(pretty.contains("<Child>"), "{pretty}");
    assert!(pretty.contains("xsi:type=\"ft:Domestic\""), "{pretty}");
    assert!(
        pretty.contains("xmlns:ft=\"urn:ferrule:types\""),
        "{pretty}"
    );
    assert!(
        pretty.find("<ChoiceCode>A</ChoiceCode>") < pretty.find("<ChoiceAmount>2</ChoiceAmount>")
            && pretty.find("<ChoiceAmount>2</ChoiceAmount>")
                < pretty.find("<ChoiceCode>B</ChoiceCode>"),
        "{pretty}"
    );
    assert!(!pretty.contains("<Item>\n    <Name>Nested"), "{pretty}");

    let program = codegen::lower(&project).expect("XML project lowers");
    let runtime_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../codegen-runtime")
        .canonicalize()
        .expect("runtime path is canonical");
    let output = TempDir::new("rust_xml_serialize_codegen").unwrap();
    let artifacts = emit(
        &program,
        &Options {
            package_name: "xml-serialize-map".into(),
            runtime_dependency: RuntimeDependency::Path(
                runtime_path.to_string_lossy().into_owned(),
            ),
        },
    )
    .expect("XML serializer emits");
    write_artifacts(output.path(), &artifacts);
    fs::write(
        output.path().join("src/main.rs"),
        r#"use codegen_runtime::{Instance, RuntimeError, SourcePathError, Value, field, group, repeated, scalar, string};

fn source() -> Instance {
    group([field(
        "Rows",
        repeated([group([field(
            "Item",
            group([
                field("id", scalar(string("A&\"1\n"))),
                field("Name", scalar(string("Alpha & \"Beta\""))),
                field("Details", group([field("Code", scalar(string("D<1")))])),
                field("Optional", scalar(Value::Null)),
                field("Nil", scalar(Value::xml_nil())),
                field("Tag", repeated([scalar(string("one")), scalar(string("two"))])),
                field("Address", group([
                    field("\u{1f}ferrule-xml-type", scalar(string("{urn:ferrule:types}Domestic"))),
                    field("Name", scalar(string("Ada"))),
                    field("State", scalar(string("WA"))),
                    field("Zip", scalar(Value::Int(98101))),
                    field("Postcode", scalar(Value::Null)),
                ])),
                field("ChoiceCode", repeated([
                    scalar(string("A")),
                    scalar(string("B")),
                ])),
                field("ChoiceAmount", repeated([scalar(Value::Int(2))])),
                field("\u{1f}ferrule-xml-mixed-content", repeated([
                    group([
                        field("NodeName", scalar(string("Name"))),
                        field("\u{1f}ferrule-xml-mixed-value", scalar(string("Alpha & \"Beta\""))),
                    ]),
                    group([
                        field("NodeName", scalar(string("Details"))),
                        field("\u{1f}ferrule-xml-mixed-value", group([
                            field("Code", scalar(string("D<1"))),
                        ])),
                    ]),
                    group([
                        field("NodeName", scalar(string("Nil"))),
                        field("\u{1f}ferrule-xml-mixed-value", scalar(Value::xml_nil())),
                    ]),
                    group([
                        field("NodeName", scalar(string("Tag"))),
                        field("\u{1f}ferrule-xml-mixed-value", scalar(string("one"))),
                    ]),
                    group([
                        field("NodeName", scalar(string("Tag"))),
                        field("\u{1f}ferrule-xml-mixed-value", scalar(string("two"))),
                    ]),
                    group([
                        field("NodeName", scalar(string("Address"))),
                        field("\u{1f}ferrule-xml-mixed-value", group([
                            field("\u{1f}ferrule-xml-type", scalar(string("{urn:ferrule:types}Domestic"))),
                            field("Name", scalar(string("Ada"))),
                            field("State", scalar(string("WA"))),
                            field("Zip", scalar(Value::Int(98101))),
                            field("Postcode", scalar(Value::Null)),
                        ])),
                    ]),
                    group([
                        field("NodeName", scalar(string("ChoiceCode"))),
                        field("\u{1f}ferrule-xml-mixed-value", scalar(string("A"))),
                    ]),
                    group([
                        field("NodeName", scalar(string("ChoiceAmount"))),
                        field("\u{1f}ferrule-xml-mixed-value", scalar(Value::Int(2))),
                    ]),
                    group([
                        field("NodeName", scalar(string("ChoiceCode"))),
                        field("\u{1f}ferrule-xml-mixed-value", scalar(string("B"))),
                    ]),
                    group([
                        field("NodeName", scalar(string("Child"))),
                        field("\u{1f}ferrule-xml-mixed-value", group([
                            field("Name", scalar(string("Nested"))),
                        ])),
                    ]),
                ])),
                field("Child", group([field("Name", scalar(string("Nested")))])),
            ]),
        )])]),
    )])
}

fn value<'a>(output: &'a Instance, name: &str) -> &'a str {
    let rows = output.field("Row").and_then(Instance::as_repeated).unwrap();
    match rows[0].field(name).and_then(Instance::as_scalar) {
        Some(Value::String(value)) => value,
        _ => panic!("missing output {name}"),
    }
}

fn main() {
    let output = xml_serialize_map::execute(&source()).unwrap();
    assert_eq!(value(&output, "Pretty"), std::env::var("EXPECTED_PRETTY").unwrap());
    assert_eq!(value(&output, "Compact"), std::env::var("EXPECTED_COMPACT").unwrap());

    let missing = group([field("Rows", repeated([group(Vec::new())]))]);
    assert!(matches!(
        xml_serialize_map::execute(&missing),
        Err(RuntimeError::SourcePath(SourcePathError::MissingField { .. }))
    ));

    let malformed = group([field("Rows", repeated([group([field(
        "Item",
        group([field("Details", scalar(Value::Null))]),
    )])]))]);
    assert!(matches!(
        xml_serialize_map::execute(&malformed),
        Err(RuntimeError::XmlSerialization { node: 1, .. })
    ));
}
"#,
    )
    .expect("generated executable is written");
    let result = Command::new("cargo")
        .args(["run", "--quiet"])
        .env("EXPECTED_PRETTY", pretty)
        .env("EXPECTED_COMPACT", compact)
        .current_dir(output.path())
        .generated_host_output(output.path())
        .expect("generated package runs");
    assert!(
        result.status.success(),
        "generated XML package failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn rejects_malformed_xml_program_before_artifact_creation() {
    let mut program = codegen::lower(&project()).expect("fixture lowers");
    let Expression::XmlSerialize { namespace, .. } = &mut program.expressions[0].expression else {
        panic!("fixture contains XML serialization");
    };
    *namespace = Some(String::new());

    assert!(matches!(
        emit(
            &program,
            &Options {
                package_name: "invalid-xml".into(),
                runtime_dependency: RuntimeDependency::Version("1".into()),
            }
        ),
        Err(EmitError::InvalidProgram(
            ProgramValidationError::EmptyXmlSerializeNamespace { node: 1 }
        ))
    ));
}
