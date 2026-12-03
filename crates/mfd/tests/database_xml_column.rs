#[path = "support/private_corpus.rs"]
mod private_corpus;

use std::path::{Path, PathBuf};

use ir::{Instance, ScalarType, SchemaKind, SchemaNode, Value};
use mapping::{Binding, Node};
use rusqlite::Connection;

use test_support::TempDir;

struct TestXmlSerializer;

impl engine::XmlSerializer for TestXmlSerializer {
    fn serialize_xml(
        &self,
        schema: &SchemaNode,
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

fn run_with_xml(
    project: &mapping::Project,
    source: &Instance,
) -> Result<Instance, engine::EngineError> {
    let context = engine::ExecutionContext::bare().with_xml_serializer(&TestXmlSerializer);
    engine::run_with_context(project, source, &context)
}

fn payloads(output: &Instance) -> Vec<&str> {
    output
        .as_repeated()
        .unwrap()
        .iter()
        .map(|row| {
            let value = row.field("payload").and_then(Instance::as_scalar).unwrap();
            let Value::String(value) = value else {
                panic!("expected XML text, got {value:?}");
            };
            value.as_str()
        })
        .collect()
}

fn write_packaged_mapping(
    package: &Path,
    database_xml_schema: &str,
) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let maps = package.join("maps/orders");
    let schemas = package.join("schemas");
    let data = package.join("data");
    std::fs::create_dir_all(&maps)?;
    std::fs::create_dir_all(&schemas)?;
    std::fs::create_dir_all(&data)?;
    std::fs::write(
        schemas.join("source.xsd"),
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Catalog"><xs:complexType><xs:sequence>
    <xs:element name="Item" maxOccurs="unbounded"><xs:complexType><xs:sequence>
      <xs:element name="Name" type="xs:string"/>
    </xs:sequence><xs:attribute name="sku" type="xs:string"/></xs:complexType></xs:element>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#,
    )?;
    std::fs::write(
        schemas.join("catalog.xsd"),
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Item"><xs:complexType><xs:sequence>
    <xs:element name="Name" type="xs:string"/>
  </xs:sequence><xs:attribute name="sku" type="xs:string"/></xs:complexType></xs:element>
</xs:schema>"#,
    )?;
    let database = data.join("inventory.sqlite");
    let connection = Connection::open(&database)?;
    connection.execute("CREATE TABLE Inventory (payload TEXT NOT NULL)", [])?;
    drop(connection);

    let mapping = maps.join("mapping.mfd");
    let design = r#"<mapping><resources><datasources><datasource name="inventory"><database_connection name="inventory" ConnectionString="..\..\data\inventory.sqlite" database_kind="SQLite" import_kind="SQLite"/></datasource></datasources></resources>
<component name="map"><structure><children>
  <component name="catalog" library="xml" kind="14"><data><root><entry name="document"><entry name="Catalog" outkey="10"><entry name="Item" outkey="11"/></entry></entry></root><document schema="..\..\schemas\source.xsd" inputinstance="catalog.xml" instanceroot="{}Catalog"/></data></component>
  <component name="inventory" library="db" kind="15"><properties XSLTDefaultOutput="1"/><data><root><entry name="document"><entry name="Inventory" type="table" inpkey="20"><entry name="payload"><entry name="document" type="doc-xml"><document schemafile="DATABASE_XML_SCHEMA" root="Item" encoding="UTF-8"/><entry name="Item" inpkey="21"/></entry></entry></entry></entry></root><database ref="inventory"/></data></component>
</children><graph><edges><edge edgekey="100"><data><dataconnection type="2"/></data></edge></edges><vertices>
  <vertex vertexkey="11"><edges><edge vertexkey="20"/><edge vertexkey="21" edgekey="100"/></edges></vertex>
</vertices></graph></structure></component></mapping>"#
        .replace("DATABASE_XML_SCHEMA", database_xml_schema);
    std::fs::write(&mapping, design)?;
    Ok(mapping)
}

#[test]
fn embedded_xml_database_columns_execute_compactly_and_round_trip() {
    let dir = TempDir::new("database_xml_column").unwrap();
    dir.write("catalog.xsd", r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Item"><xs:complexType><xs:sequence><xs:element name="Name" type="xs:string"/></xs:sequence><xs:attribute name="sku" type="xs:string"/></xs:complexType></xs:element>
  <xs:element name="Catalog"><xs:complexType><xs:sequence><xs:element ref="Item" maxOccurs="unbounded"/></xs:sequence></xs:complexType></xs:element>
</xs:schema>"#).unwrap();
    let database = dir.path().join("inventory.sqlite");
    let connection = Connection::open(&database).unwrap();
    connection
        .execute("CREATE TABLE Inventory (payload TEXT NOT NULL)", [])
        .unwrap();
    drop(connection);
    dir.write("mapping.mfd", r#"<mapping><resources><datasources><datasource name="inventory"><database_connection name="inventory" ConnectionString="inventory.sqlite" database_kind="SQLite" import_kind="SQLite"/></datasource></datasources></resources>
<component name="map"><structure><children>
  <component name="catalog" library="xml" kind="14"><data><root><entry name="document"><entry name="Catalog" outkey="10"><entry name="Item" outkey="11"/></entry></entry></root><document schema="catalog.xsd" inputinstance="catalog.xml" instanceroot="{}Catalog"/></data></component>
  <component name="inventory" library="db" kind="15"><properties XSLTDefaultOutput="1"/><data><root><entry name="document"><entry name="Inventory" type="table" inpkey="20"><entry name="payload"><entry name="document" type="doc-xml"><document schemafile="catalog.xsd" root="Item" encoding="UTF-8"/><entry name="Item" inpkey="21"/></entry></entry></entry></entry></root><database ref="inventory"/></data></component>
</children><graph><edges><edge edgekey="100"><data><dataconnection type="2"/></data></edge></edges><vertices>
  <vertex vertexkey="11"><edges><edge vertexkey="20"/><edge vertexkey="21" edgekey="100"/></edges></vertex>
</vertices></graph></structure></component></mapping>"#).unwrap();

    let imported = mfd::import(&dir.path().join("mapping.mfd")).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());
    assert!(imported.project.graph.nodes.values().any(|node| matches!(
        node,
        Node::XmlSerialize {
            declaration: false,
            indent: false,
            ..
        }
    )));
    let input = format_xml::from_str(
        r#"<Catalog><Item sku="A-1"><Name>Alpha &amp; Beta</Name></Item><Item sku="B-2"><Name>Gamma</Name></Item></Catalog>"#,
        &imported.project.source,
    )
    .unwrap();
    let output = run_with_xml(&imported.project, &input).unwrap();
    assert_eq!(
        payloads(&output),
        [
            r#"<Item sku="A-1"><Name>Alpha &amp; Beta</Name></Item>"#,
            r#"<Item sku="B-2"><Name>Gamma</Name></Item>"#,
        ]
    );
    format_db::write_instance(&database, &imported.project.target, &output).unwrap();
    let connection = Connection::open(&database).unwrap();
    let stored = connection
        .prepare("SELECT payload FROM Inventory ORDER BY rowid")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(stored, payloads(&output));

    let exported_path = dir.path().join("roundtrip.mfd");
    let native_report = mfd::preflight_export(&imported.project, &exported_path).unwrap();
    assert!(native_report.is_native_compatible(), "{native_report}");
    assert!(native_report.warnings.is_empty());
    assert!(native_report.issues.is_empty());
    let published = mfd::export_with_profile(
        &imported.project,
        &exported_path,
        mfd::ExportProfile::NativeMfd,
    )
    .unwrap();
    assert_eq!(published, native_report);
    let exported = std::fs::read_to_string(&exported_path).unwrap();
    assert!(exported.contains(r#"type="doc-xml""#));
    assert!(exported.contains(r#"<entry name="payload" datatype="string">"#));
    assert!(exported.contains(r#"schemafile="roundtrip-target-database-xml-0.xsd""#));
    assert!(!exported.contains("ferrule-indent"));
    assert!(!exported.contains("stringserialize"));
    assert!(
        dir.path()
            .join("roundtrip-target-database-xml-0.xsd")
            .is_file()
    );
    let reimported = mfd::import(&exported_path).unwrap();
    assert!(reimported.warnings.is_empty(), "{:?}", reimported.warnings);
    assert!(engine::validate(&reimported.project).is_empty());
    let roundtrip = run_with_xml(&reimported.project, &input).unwrap();
    assert_eq!(payloads(&roundtrip), payloads(&output));
    format_db::write_instance(&database, &reimported.project.target, &roundtrip).unwrap();
    let connection = Connection::open(&database).unwrap();
    let roundtrip_stored = connection
        .prepare("SELECT payload FROM Inventory ORDER BY rowid")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(roundtrip_stored, stored);

    // Portable exports retain the column type even when the SQLite file is
    // not available beside the exported mapping.
    let mut detached = imported.project.clone();
    detached.target_path = Some("missing.sqlite".into());
    let detached_path = dir.path().join("detached.mfd");
    assert!(
        mfd::preflight_export(&detached, &detached_path)
            .unwrap()
            .is_native_compatible()
    );
    mfd::export_with_profile(&detached, &detached_path, mfd::ExportProfile::NativeMfd).unwrap();
    assert!(!dir.path().join("missing.sqlite").exists());
    let detached_import = mfd::import(&detached_path).unwrap();
    assert!(
        detached_import.warnings.is_empty(),
        "{:?}",
        detached_import.warnings
    );
    assert!(matches!(
        detached_import
            .project
            .target
            .child("payload")
            .map(|field| &field.kind),
        Some(SchemaKind::Scalar {
            ty: ScalarType::String
        })
    ));
    let detached_output = run_with_xml(&detached_import.project, &input).unwrap();
    assert_eq!(payloads(&detached_output), payloads(&output));

    // Another live consumer needs the serialized string, so the native
    // database-column fold cannot replace this node with a group port.
    let mut shared = imported.project.clone();
    let serializer = *shared
        .graph
        .nodes
        .iter()
        .find_map(|(id, node)| matches!(node, Node::XmlSerialize { .. }).then_some(id))
        .unwrap();
    let consumer = shared.graph.nodes.keys().next_back().copied().unwrap() + 1;
    shared.graph.nodes.insert(
        consumer,
        Node::Call {
            function: "concat".into(),
            args: vec![serializer, serializer],
        },
    );
    let SchemaKind::Group { children, .. } = &mut shared.target.kind else {
        panic!("database target is a table");
    };
    children.push(SchemaNode::scalar("backup", ScalarType::String));
    shared.root.bindings.push(Binding {
        target_field: "backup".into(),
        node: consumer,
    });
    assert!(engine::validate(&shared).is_empty());
    let shared_report = mfd::preflight_export(&shared, &dir.path().join("shared.mfd")).unwrap();
    assert!(
        shared_report.issues.iter().any(|issue| {
            issue.feature == mfd::ExportCompatibilityFeature::XmlSerializationIndent
        })
    );
}

#[test]
#[ignore = "needs the local ReferenceSamples corpus; informational only"]
fn local_xml_to_sqlite_field_strict_export_preserves_sqlite_payloads()
-> Result<(), Box<dyn std::error::Error>> {
    private_corpus::require(&[&private_corpus::root()]);
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../samples/ReferenceSamples/Tutorial/XmlToSqliteField.mfd");
    let imported = mfd::import(&sample)?;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let input_file = sample.parent().unwrap().join("books.xml");
    let input = format_xml::from_str(
        &std::fs::read_to_string(input_file)?,
        &imported.project.source,
    )?;
    let original = run_with_xml(&imported.project, &input)?;

    let directory = TempDir::new("database_xml_column").unwrap();
    let original_db = directory.path().join("original.sqlite");
    format_db::write_instance(&original_db, &imported.project.target, &original)?;
    let mut project = imported.project.clone();
    project.target_path = Some(original_db.to_string_lossy().into_owned());
    let exported_path = directory.path().join("strict.mfd");
    let report = mfd::preflight_export(&project, &exported_path)?;
    assert!(report.is_native_compatible(), "{report}");
    mfd::export_with_profile(&project, &exported_path, mfd::ExportProfile::NativeMfd)?;
    let reimported = mfd::import(&exported_path)?;
    assert!(reimported.warnings.is_empty(), "{:?}", reimported.warnings);
    let roundtrip = run_with_xml(&reimported.project, &input)?;

    let roundtrip_db = directory.path().join("roundtrip.sqlite");
    format_db::write_instance(&roundtrip_db, &reimported.project.target, &roundtrip)?;
    let read_payloads = |database: &Path| -> Result<Vec<String>, rusqlite::Error> {
        let connection = Connection::open(database)?;
        let mut query = connection.prepare("SELECT metadata FROM BOOKS ORDER BY rowid")?;
        query
            .query_map([], |row| row.get::<_, String>(0))?
            .collect()
    };
    assert_eq!(read_payloads(&roundtrip_db)?, read_payloads(&original_db)?);
    Ok(())
}

#[test]
fn relocated_package_resolves_windows_parent_database_xml_schema_and_executes()
-> Result<(), Box<dyn std::error::Error>> {
    let directory = TempDir::new("database_xml_column").unwrap();
    let original = directory.path().join("original");
    let mapping = write_packaged_mapping(&original, r"..\..\schemas\catalog.xsd")?;
    let relocated = directory.path().join("relocated");
    std::fs::rename(&original, &relocated)?;
    let relocated_mapping = relocated.join(mapping.strip_prefix(&original)?);
    let options = mfd::ImportOptions::default().with_package_root(&relocated);

    let imported = mfd::import_with_options(&relocated_mapping, &options)?;

    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());
    std::fs::remove_dir_all(relocated.join("schemas"))?;
    let input = format_xml::from_str(
        r#"<Catalog><Item sku="A-1"><Name>Portable</Name></Item></Catalog>"#,
        &imported.project.source,
    )?;
    let output = run_with_xml(&imported.project, &input)?;
    assert_eq!(
        payloads(&output),
        [r#"<Item sku="A-1"><Name>Portable</Name></Item>"#]
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn database_xml_schema_symlink_cannot_escape_selected_package()
-> Result<(), Box<dyn std::error::Error>> {
    use std::os::unix::fs::symlink;

    let directory = TempDir::new("database_xml_column").unwrap();
    let package = directory.path().join("package");
    let mapping = write_packaged_mapping(&package, r"..\..\schemas\catalog.xsd")?;
    let outside = directory.path().join("outside.xsd");
    std::fs::write(
        &outside,
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"><xs:element name="Item" type="xs:string"/></xs:schema>"#,
    )?;
    let linked = package.join("schemas/catalog.xsd");
    std::fs::remove_file(&linked)?;
    symlink(&outside, &linked)?;
    let options = mfd::ImportOptions::default().with_package_root(&package);

    let imported = mfd::import_with_options(&mapping, &options)?;

    assert!(imported.warnings.iter().any(|warning| {
        warning.contains("database component `inventory` XML column `payload` is unsupported")
            && warning.contains("database XML column schema")
            && warning.contains("resolves outside package root")
    }));
    assert!(
        !imported
            .project
            .graph
            .nodes
            .values()
            .any(|node| matches!(node, Node::XmlSerialize { .. }))
    );
    Ok(())
}
