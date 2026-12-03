use ir::{Instance, Value};
use mapping::Node;
use mfd::{ExportCompatibility, ExportCompatibilityFeature, ExportProfile};

use test_support::TempDir;

struct TestXmlSerializer;

impl engine::XmlSerializer for TestXmlSerializer {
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

fn run_with_xml(project: &mapping::Project, source: &Instance) -> Instance {
    let context = engine::ExecutionContext::bare().with_xml_serializer(&TestXmlSerializer);
    engine::run_with_context(project, source, &context).unwrap()
}

fn input() -> Instance {
    Instance::Group(
        (vec![(
            "Person".into(),
            Instance::Repeated(vec![Instance::Group(
                (vec![
                    ("active".into(), Instance::Scalar(Value::Bool(true))),
                    (
                        "Name".into(),
                        Instance::Scalar(Value::String("A & B".into())),
                    ),
                    (
                        "Code".into(),
                        Instance::Scalar(Value::String("external".into())),
                    ),
                    (
                        "Tag".into(),
                        Instance::Repeated(vec![
                            Instance::Scalar(Value::String("x".into())),
                            Instance::Scalar(Value::String("y".into())),
                        ]),
                    ),
                ])
                .into(),
            )]),
        )])
        .into(),
    )
}

fn payload(output: &Instance) -> &str {
    let value = output
        .field("Row")
        .and_then(Instance::as_repeated)
        .and_then(|rows| rows.first())
        .and_then(|row| row.field("Payload"))
        .and_then(Instance::as_scalar)
        .unwrap();
    let Value::String(value) = value else {
        panic!("expected a string payload, got {value:?}");
    };
    value
}

#[test]
fn imports_executes_and_exports_structured_xml_string_serializer() {
    let dir = TempDir::new("xml_string_serializer").unwrap();
    dir.write("metadata.xsd", r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:metadata"><xs:element name="Code" type="xs:string"/></xs:schema>"#).unwrap();
    dir.write("source.xsd", r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" targetNamespace="urn:company" xmlns:c="urn:company" xmlns:m="urn:metadata" elementFormDefault="qualified">
  <xs:import namespace="urn:metadata" schemaLocation="metadata.xsd"/>
  <xs:element name="Person"><xs:complexType><xs:sequence><xs:element name="Name" type="xs:string"/><xs:element ref="m:Code"/><xs:element name="Tag" type="xs:string" maxOccurs="unbounded"/></xs:sequence><xs:attribute name="active" type="xs:boolean"/></xs:complexType></xs:element>
  <xs:element name="Company"><xs:complexType><xs:sequence><xs:element ref="c:Person" maxOccurs="unbounded"/></xs:sequence></xs:complexType></xs:element>
</xs:schema>"#).unwrap();
    dir.write("target.xsd", r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"><xs:element name="Target"><xs:complexType><xs:sequence><xs:element name="Row" maxOccurs="unbounded"><xs:complexType><xs:sequence><xs:element name="Payload" type="xs:string"/></xs:sequence></xs:complexType></xs:element></xs:sequence></xs:complexType></xs:element></xs:schema>"#).unwrap();
    dir.write("mapping.mfd", r#"<mapping><component name="map"><structure><children>
  <component name="source" library="xml" kind="14"><data><root><entry name="Company"><entry name="Person" outkey="10"><entry name="active"/><entry name="Name"/><entry name="Code"/><entry name="Tag"/></entry></entry></root><document schema="source.xsd" inputinstance="source.xml" instanceroot="{urn:company}Company"/></data></component>
  <component name="serialize" library="xml" kind="14"><properties XSLTTargetEncoding="UTF-8" WriteXMLDeclaration="0"/><data><root><entry name="FileInstance" outkey="20"><entry name="document"><entry name="Person" inpkey="21"><entry name="active"/><entry name="Name"/><entry name="Code"/><entry name="Tag"/></entry></entry></entry></root><document schema="source.xsd" instanceroot="{urn:company}Person"/><parameter usageKind="stringserialize"/></data></component>
  <component name="target" library="xml" kind="14"><properties XSLTDefaultOutput="1"/><data><root><entry name="Target"><entry name="Row" inpkey="30"><entry name="Payload" inpkey="31"/></entry></entry></root><document schema="target.xsd" outputinstance="target.xml" instanceroot="{}Target"/></data></component>
</children><graph><vertices>
  <vertex vertexkey="10"><edges><edge vertexkey="21" type="2"/><edge vertexkey="30"/></edges></vertex>
  <vertex vertexkey="20"><edges><edge vertexkey="31"/></edges></vertex>
</vertices></graph></structure></component></mapping>"#).unwrap();

    let imported = mfd::import(&dir.path().join("mapping.mfd")).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());
    assert!(imported.project.graph.nodes.values().any(|node| matches!(
        node,
        Node::XmlSerialize {
            declaration: false,
            indent: true,
            ..
        }
    )));

    let output = run_with_xml(&imported.project, &input());
    assert_eq!(
        payload(&output),
        "<Person xmlns=\"urn:company\" active=\"true\">\n  <Name>A &amp; B</Name>\n  <Code xmlns=\"urn:metadata\">external</Code>\n  <Tag>x</Tag>\n  <Tag>y</Tag>\n</Person>"
    );

    let exported_path = dir.path().join("roundtrip.mfd");
    let report = mfd::preflight_export(&imported.project, &exported_path).unwrap();
    assert_eq!(
        report.compatibility,
        ExportCompatibility::NativeMfd,
        "{report}"
    );
    assert!(report.is_native_compatible());
    assert!(!exported_path.exists());
    let published =
        mfd::export_with_profile(&imported.project, &exported_path, ExportProfile::NativeMfd)
            .unwrap();
    assert_eq!(published, report);
    let exported = std::fs::read_to_string(&exported_path).unwrap();
    assert!(exported.contains(r#"WriteXMLDeclaration="0""#));
    assert!(!exported.contains("ferrule-indent"));
    assert!(dir.path().join("roundtrip-serializer-0.xsd").is_file());
    assert!(dir.path().join("roundtrip-serializer-0-ns1.xsd").is_file());
    assert!(dir.path().join("roundtrip-source-ns1.xsd").is_file());

    let roundtrip = mfd::import(&exported_path).unwrap();
    assert!(roundtrip.warnings.is_empty(), "{:?}", roundtrip.warnings);
    assert!(engine::validate(&roundtrip.project).is_empty());
    let roundtrip_output = run_with_xml(&roundtrip.project, &input());
    assert_eq!(payload(&roundtrip_output), payload(&output));
    assert!(
        roundtrip
            .project
            .graph
            .nodes
            .values()
            .any(|node| matches!(node, Node::XmlSerialize { indent: true, .. }))
    );

    let mut compact_project = imported.project.clone();
    let compact_indent = compact_project
        .graph
        .nodes
        .values_mut()
        .find_map(|node| match node {
            Node::XmlSerialize { indent, .. } => Some(indent),
            _ => None,
        })
        .expect("imported serializer");
    *compact_indent = false;
    let compact_output = run_with_xml(&compact_project, &input());
    assert!(!payload(&compact_output).contains('\n'));

    let compact_path = dir.path().join("compact.mfd");
    let compact_report = mfd::preflight_export(&compact_project, &compact_path).unwrap();
    assert_eq!(
        compact_report.compatibility,
        ExportCompatibility::FerruleExtensions
    );
    assert!(compact_report.warnings.is_empty());
    assert_eq!(compact_report.issues.len(), 1);
    assert_eq!(
        compact_report.issues[0].feature,
        ExportCompatibilityFeature::XmlSerializationIndent
    );
    let error = mfd::export_with_profile(&compact_project, &compact_path, ExportProfile::NativeMfd)
        .unwrap_err();
    let mfd::MfdError::IncompatibleExport(rejected_report) = error else {
        panic!("expected native-profile rejection, got {error}");
    };
    assert_eq!(*rejected_report, compact_report);
    assert!(!compact_path.exists());
    assert!(!std::fs::read_dir(dir.path()).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("compact-")
    }));

    assert!(
        mfd::export(&compact_project, &compact_path)
            .unwrap()
            .is_empty()
    );
    assert!(
        std::fs::read_to_string(&compact_path)
            .unwrap()
            .contains(r#"ferrule-indent="0""#)
    );
    let compact_roundtrip = mfd::import(&compact_path).unwrap();
    assert!(
        compact_roundtrip.warnings.is_empty(),
        "{:?}",
        compact_roundtrip.warnings
    );
    assert!(engine::validate(&compact_roundtrip.project).is_empty());
    assert!(
        compact_roundtrip
            .project
            .graph
            .nodes
            .values()
            .any(|node| matches!(node, Node::XmlSerialize { indent: false, .. }))
    );
    let compact_roundtrip_output = run_with_xml(&compact_roundtrip.project, &input());
    assert_eq!(payload(&compact_roundtrip_output), payload(&compact_output));
    let mapping = dir.path().join("mapping.mfd");
    let original = std::fs::read_to_string(&mapping).unwrap();
    for mode in ["suppress-cast-in-subtree", "unknown-mode"] {
        assert_eq!(original.matches("<entry name=\"document\">").count(), 1);
        std::fs::write(
            &mapping,
            original.replace(
                "<entry name=\"document\">",
                &format!("<entry name=\"document\" casttotargettypemode=\"{mode}\">"),
            ),
        )
        .unwrap();
        let error = mfd::import(&mapping)
            .err()
            .expect("suppressed serializer refused")
            .to_string();
        assert!(
            error.contains("transformed or unidentified component"),
            "{error}"
        );
    }
}
