use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use ir::{Instance, Value};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ferrule_cross_doc_counts_{label}_{}_{}",
            std::process::id(),
            id
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, contents).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn import_strict(mfd_path: &std::path::Path) -> Result<mfd::Imported, mfd::MfdError> {
    mfd::import_with_profile(
        mfd_path,
        &mfd::ImportOptions::default().with_package_root(mfd_path.parent().unwrap()),
        mfd::ImportProfile::Executable,
    )
    .map(|outcome| outcome.imported)
}

#[test]
fn xml_filtered_and_distinct_counts_admit_comments_and_explicit_pos0_contexts() {
    let dir = TempDir::new("xml_comments_pos0");
    dir.write(
        "input.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Input">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Batch" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Row" minOccurs="0" maxOccurs="unbounded">
                <xs:complexType>
                  <xs:sequence>
                    <xs:element name="Code" type="xs:string"/>
                  </xs:sequence>
                </xs:complexType>
              </xs:element>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    dir.write(
        "results.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Results">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="TotalActive" type="xs:integer"/>
        <xs:element name="TotalDistinct" type="xs:integer"/>
        <xs:element name="Batch" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="BatchActive" type="xs:integer"/>
              <xs:element name="BatchDistinct" type="xs:integer"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );

    let design = r#"<?xml version="1.0" encoding="UTF-8"?>
<mapping version="26">
  <component name="defaultmap" uid="1">
    <structure>
      <children>
        <component name="input" library="xml" uid="2" kind="14">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Input" outkey="10">
                    <entry name="Batch" outkey="11">
                      <entry name="Row">
                        <entry name="Code" outkey="12"/>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="input.xsd" inputinstance="input.xml" instanceroot="{}Input"/>
          </data>
        </component>
        <component name="constant" library="core" uid="3" kind="2">
          <targets><datapoint pos="0" key="20"/></targets>
          <data><constant value="OK" datatype="string"/></data>
        </component>
        <component name="equal" library="core" uid="4" kind="5">
          <sources><datapoint pos="0" key="21"/><datapoint pos="1" key="22"/></sources>
          <targets><datapoint pos="0" key="23"/></targets>
          <data><comment><text>Match active status</text></comment></data>
        </component>
        <component name="filter" library="core" uid="5" kind="3">
          <sources><datapoint pos="0" key="24"/><datapoint pos="1" key="25"/></sources>
          <targets><datapoint pos="0" key="26"/><datapoint pos="1" key="27"/></targets>
          <data><comment><text>Active rows only</text></comment></data>
        </component>
        <component name="distinct-values" library="core" uid="6" kind="5">
          <sources><datapoint pos="0" key="28"/></sources>
          <targets><datapoint pos="0" key="29"/></targets>
          <data><comment><text>Deduplicate codes</text></comment></data>
        </component>
        <component name="count" library="core" uid="7" kind="5">
          <sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources>
          <targets><datapoint pos="0" key="32"/></targets>
          <data><comment><text>Document active count</text></comment></data>
        </component>
        <component name="count" library="core" uid="8" kind="5">
          <sources><datapoint pos="0" key="33"/><datapoint pos="1" key="34"/></sources>
          <targets><datapoint pos="0" key="35"/></targets>
          <data><comment><text>Document distinct count</text></comment></data>
        </component>
        <component name="count" library="core" uid="9" kind="5">
          <sources><datapoint pos="0" key="36"/><datapoint pos="1" key="37"/></sources>
          <targets><datapoint pos="0" key="38"/></targets>
          <data><comment><text>Per-batch active count</text></comment></data>
        </component>
        <component name="count" library="core" uid="10" kind="5">
          <sources><datapoint pos="0" key="39"/><datapoint pos="1" key="40"/></sources>
          <targets><datapoint pos="0" key="41"/></targets>
          <data><comment><text>Per-batch distinct count</text></comment></data>
        </component>
        <component name="results" library="xml" uid="11" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Results">
                    <entry name="TotalActive" inpkey="50"/>
                    <entry name="TotalDistinct" inpkey="51"/>
                    <entry name="Batch" inpkey="52">
                      <entry name="BatchActive" inpkey="53"/>
                      <entry name="BatchDistinct" inpkey="54"/>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="results.xsd" outputinstance="results.xml" instanceroot="{}Results"/>
          </data>
        </component>
      </children>
      <graph>
        <vertices>
          <vertex vertexkey="10"><edges><edge vertexkey="30"/><edge vertexkey="33"/></edges></vertex>
          <vertex vertexkey="11"><edges><edge vertexkey="36"/><edge vertexkey="39"/><edge vertexkey="52"/></edges></vertex>
          <vertex vertexkey="12"><edges><edge vertexkey="21"/><edge vertexkey="24"/><edge vertexkey="28"/></edges></vertex>
          <vertex vertexkey="20"><edges><edge vertexkey="22"/></edges></vertex>
          <vertex vertexkey="23"><edges><edge vertexkey="25"/></edges></vertex>
          <vertex vertexkey="26"><edges><edge vertexkey="31"/><edge vertexkey="37"/></edges></vertex>
          <vertex vertexkey="29"><edges><edge vertexkey="34"/><edge vertexkey="40"/></edges></vertex>
          <vertex vertexkey="32"><edges><edge vertexkey="50"/></edges></vertex>
          <vertex vertexkey="35"><edges><edge vertexkey="51"/></edges></vertex>
          <vertex vertexkey="38"><edges><edge vertexkey="53"/></edges></vertex>
          <vertex vertexkey="41"><edges><edge vertexkey="54"/></edges></vertex>
        </vertices>
      </graph>
    </structure>
  </component>
</mapping>"#;

    let mfd_path = dir.write("probe.mfd", design);
    let imported = import_strict(&mfd_path).expect("commented pos=0 counts should import");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let issues = engine::validate(&imported.project);
    assert!(issues.is_empty(), "{issues:?}");

    let xml = "<Input>\
      <Batch><Row><Code>OK</Code></Row><Row><Code>NO</Code></Row><Row><Code>OK</Code></Row></Batch>\
      <Batch><Row><Code>A</Code></Row><Row><Code>B</Code></Row></Batch>\
    </Input>";
    let input = format_xml::from_str(xml, &imported.project.source).unwrap();
    let output = engine::run(&imported.project, &input).unwrap();
    assert_eq!(
        output.field("TotalActive").and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );
    assert_eq!(
        output.field("TotalDistinct").and_then(Instance::as_scalar),
        Some(&Value::Int(4))
    );
    let batches = output
        .field("Batch")
        .and_then(Instance::as_repeated)
        .unwrap();
    assert_eq!(batches.len(), 2);
    assert_eq!(
        batches[0]
            .field("BatchActive")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );
    assert_eq!(
        batches[0]
            .field("BatchDistinct")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );
    assert_eq!(
        batches[1]
            .field("BatchActive")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(0))
    );
    assert_eq!(
        batches[1]
            .field("BatchDistinct")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );

    // Mismatched explicit pos="0" context (Batch context bound at root) must refuse.
    let bad_ctx = design.replace(
        r#"<vertex vertexkey="10"><edges><edge vertexkey="30"/><edge vertexkey="33"/></edges></vertex>"#,
        r#"<vertex vertexkey="10"><edges><edge vertexkey="33"/></edges></vertex>"#,
    ).replace(
        r#"<vertex vertexkey="11"><edges><edge vertexkey="36"/><edge vertexkey="39"/><edge vertexkey="52"/></edges></vertex>"#,
        r#"<vertex vertexkey="11"><edges><edge vertexkey="30"/><edge vertexkey="36"/><edge vertexkey="39"/><edge vertexkey="52"/></edges></vertex>"#,
    );
    let bad_ctx_path = dir.write("bad-ctx.mfd", &bad_ctx);
    assert!(import_strict(&bad_ctx_path).is_err());

    // Non-comment <data> child on Count must refuse.
    let bad_data = design.replace(
        "<data><comment><text>Document active count</text></comment></data>",
        "<data><custom/></data>",
    );
    let bad_data_path = dir.write("bad-data.mfd", &bad_data);
    assert!(import_strict(&bad_data_path).is_err());
}

#[test]
fn cross_document_correlated_filtered_count_joins_active_outer_owner_and_emits_rust_and_csharp() {
    let dir = TempDir::new("cross_doc_correlated");
    dir.write(
        "shipments.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "orders": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "orderNo": { "type": "string" },
          "lineNo": { "type": "integer" }
        },
        "required": ["orderNo", "lineNo"]
      }
    }
  },
  "required": ["orders"]
}"#,
    );
    dir.write(
        "catalog.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "entries": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "order": { "type": "string" },
          "lineText": { "type": "string" }
        },
        "required": ["order", "lineText"]
      }
    }
  },
  "required": ["entries"]
}"#,
    );
    dir.write(
        "out.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Report">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Order" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="OrderNo" type="xs:string"/>
              <xs:element name="Matches" type="xs:integer"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );

    let mfd_path = dir.write(
        "cross-doc.mfd",
        r#"<?xml version="1.0" encoding="UTF-8"?>
<mapping version="26">
  <component name="defaultmap" uid="1">
    <structure>
      <children>
        <component name="Shipments" library="json" uid="2" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="orders" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="10">
                              <entry name="orderNo" type="json-property"><entry name="string" outkey="11"/></entry>
                              <entry name="lineNo" type="json-property"><entry name="number" outkey="12"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="shipments.schema.json" inputinstance="shipments.json"/>
          </data>
        </component>
        <component name="ReferenceCatalog" library="json" uid="3" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="entries" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="20">
                              <entry name="order" type="json-property"><entry name="string" outkey="21"/></entry>
                              <entry name="lineText" type="json-property"><entry name="string" outkey="22"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="catalog.schema.json" inputinstance="catalog.json"/>
          </data>
        </component>
        <component name="equal" library="core" uid="4" kind="5">
          <sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources>
          <targets><datapoint pos="0" key="32"/></targets>
        </component>
        <component name="number" library="core" uid="5" kind="5">
          <sources><datapoint pos="0" key="33"/></sources>
          <targets><datapoint pos="0" key="34"/></targets>
        </component>
        <component name="equal" library="core" uid="6" kind="5">
          <sources><datapoint pos="0" key="35"/><datapoint pos="1" key="36"/></sources>
          <targets><datapoint pos="0" key="37"/></targets>
        </component>
        <component name="logical-and" library="core" uid="7" kind="5">
          <sources><datapoint pos="0" key="38"/><datapoint pos="1" key="39"/></sources>
          <targets><datapoint pos="0" key="40"/></targets>
        </component>
        <component name="filter" library="core" uid="8" kind="3">
          <sources><datapoint pos="0" key="41"/><datapoint pos="1" key="42"/></sources>
          <targets><datapoint pos="0" key="43"/><datapoint pos="1" key="44"/></targets>
        </component>
        <component name="count" library="core" uid="9" kind="5">
          <sources><datapoint pos="0" key="45"/><datapoint pos="1" key="46"/></sources>
          <targets><datapoint pos="0" key="47"/></targets>
        </component>
        <component name="Report" library="xml" uid="10" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Report">
                    <entry name="Order" inpkey="50">
                      <entry name="OrderNo" inpkey="51"/>
                      <entry name="Matches" inpkey="52"/>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="out.xsd" outputinstance="out.xml" instanceroot="{}Report"/>
          </data>
        </component>
      </children>
      <graph>
        <vertices>
          <vertex vertexkey="10"><edges><edge vertexkey="45"/><edge vertexkey="50"/></edges></vertex>
          <vertex vertexkey="11"><edges><edge vertexkey="31"/><edge vertexkey="51"/></edges></vertex>
          <vertex vertexkey="12"><edges><edge vertexkey="36"/></edges></vertex>
          <vertex vertexkey="20"><edges><edge vertexkey="41"/></edges></vertex>
          <vertex vertexkey="21"><edges><edge vertexkey="30"/></edges></vertex>
          <vertex vertexkey="22"><edges><edge vertexkey="33"/></edges></vertex>
          <vertex vertexkey="32"><edges><edge vertexkey="38"/></edges></vertex>
          <vertex vertexkey="34"><edges><edge vertexkey="35"/></edges></vertex>
          <vertex vertexkey="37"><edges><edge vertexkey="39"/></edges></vertex>
          <vertex vertexkey="40"><edges><edge vertexkey="42"/></edges></vertex>
          <vertex vertexkey="43"><edges><edge vertexkey="46"/></edges></vertex>
          <vertex vertexkey="47"><edges><edge vertexkey="52"/></edges></vertex>
        </vertices>
      </graph>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path).expect("cross-document count should import");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let issues = engine::validate(&imported.project);
    assert!(issues.is_empty(), "{issues:?}");

    let shipments_json = r#"{"orders":[
      {"orderNo":"ORD-1","lineNo":10},
      {"orderNo":"ORD-2","lineNo":20},
      {"orderNo":"ORD-3","lineNo":30}
    ]}"#;
    let catalog_json = r#"{"entries":[
      {"order":"ORD-1","lineText":"10"},
      {"order":"ORD-1","lineText":"10"},
      {"order":"ORD-1","lineText":"99"},
      {"order":"ORD-3","lineText":"30"}
    ]}"#;
    let primary = format_json::from_str(shipments_json, &imported.project.source).unwrap();
    let catalog =
        format_json::from_str(catalog_json, &imported.project.extra_sources[0].schema).unwrap();
    let output = engine::run_with_sources(
        &imported.project,
        &primary,
        vec![(imported.project.extra_sources[0].name.clone(), catalog)],
    )
    .unwrap();
    let orders = output
        .field("Order")
        .and_then(Instance::as_repeated)
        .unwrap();
    assert_eq!(orders.len(), 3);
    let got: Vec<(String, i64)> = orders
        .iter()
        .map(|o| {
            let id = match o.field("OrderNo").and_then(Instance::as_scalar) {
                Some(Value::String(s)) => s.clone(),
                other => panic!("unexpected OrderNo: {other:?}"),
            };
            let matches = match o.field("Matches").and_then(Instance::as_scalar) {
                Some(Value::Int(n)) => *n,
                other => panic!("unexpected Matches: {other:?}"),
            };
            (id, matches)
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("ORD-1".into(), 2),
            ("ORD-2".into(), 0),
            ("ORD-3".into(), 1),
        ]
    );

    let lowered = codegen::lower(&imported.project).expect("shared lowering should succeed");
    let rust_artifacts = codegen_rust::emit(
        &lowered,
        &codegen_rust::Options {
            package_name: "cross-doc-count".into(),
            runtime_dependency: codegen_rust::RuntimeDependency::Path("../codegen-runtime".into()),
        },
    )
    .expect("Rust codegen should succeed");
    assert!(
        rust_artifacts
            .files()
            .iter()
            .any(|f| f.path.as_str() == "src/lib.rs")
    );
    let cs_artifacts = codegen_csharp::emit(&lowered).expect("C# codegen should succeed");
    assert!(
        cs_artifacts
            .files()
            .iter()
            .any(|f| f.path.as_str() == "GeneratedMapping.cs")
    );
}

#[test]
fn json_parser_context_and_constructed_variable_distinct_counts_preserve_semantics() {
    let dir = TempDir::new("var_and_parser_counts");
    dir.write(
        "vars.schema.json",
        r#"{"type":"object","properties":{"tag":{"type":"string"}},"required":["tag"],"additionalProperties":false}"#,
    );
    dir.write(
        "payload.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "orders": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "orderNo": { "type": "string" },
          "items": {
            "type": "array",
            "items": {
              "type": "object",
              "properties": {
                "sku": { "type": "string" }
              },
              "required": ["sku"]
            }
          }
        },
        "required": ["orderNo", "items"]
      }
    }
  },
  "required": ["orders"]
}"#,
    );
    dir.write(
        "mat.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Root">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Order" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="OrderNo" type="xs:string"/>
              <xs:element name="Item" minOccurs="0" maxOccurs="unbounded">
                <xs:complexType>
                  <xs:sequence>
                    <xs:element name="Sku" type="xs:string"/>
                  </xs:sequence>
                </xs:complexType>
              </xs:element>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    dir.write(
        "work.schema.json",
        r#"{
  "type": "array",
  "items": {
    "type": "object",
    "properties": {
      "key": { "type": "string" }
    },
    "required": ["key"]
  }
}"#,
    );
    dir.write(
        "summary.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Summary">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="NonEmptyOrders" type="xs:integer"/>
        <xs:element name="DistinctOrders" type="xs:integer"/>
        <xs:element name="DistinctPositions" type="xs:integer"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );

    let mfd_path = dir.write(
        "var-counts.mfd",
        r#"<?xml version="1.0" encoding="UTF-8"?>
<mapping version="26">
  <component name="defaultmap" uid="1">
    <structure>
      <children>
        <component name="EnvInput" library="core" uid="2" kind="6">
          <targets><datapoint pos="0" key="1"/></targets>
          <data>
            <input datatype="string"/>
            <parameter usageKind="input" name="EnvInput"/>
          </data>
        </component>
        <component name="ParsedVars" library="json" uid="3" kind="31">
          <data>
            <root>
              <entry name="FileInstance" inpkey="2">
                <entry name="document">
                  <entry name="root">
                    <entry name="object" outkey="3">
                      <entry name="tag" type="json-property"><entry name="string" outkey="4"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="stringparse"/>
            <json schema="vars.schema.json"/>
          </data>
        </component>
        <component name="Payload" library="json" uid="4" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object" outkey="10">
                      <entry name="orders" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="11">
                              <entry name="orderNo" type="json-property"><entry name="string" outkey="12"/></entry>
                              <entry name="items" type="json-property">
                                <entry name="array">
                                  <entry name="item" type="json-item">
                                    <entry name="object" outkey="13">
                                      <entry name="sku" type="json-property"><entry name="string" outkey="14"/></entry>
                                    </entry>
                                  </entry>
                                </entry>
                              </entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="payload.schema.json" inputinstance="payload.json"/>
          </data>
        </component>
        <component name="OrderView" library="xml" uid="5" kind="14">
          <data>
            <root>
              <entry name="document">
                <entry name="Root" inpkey="20" outkey="25">
                  <entry name="Order" inpkey="21" outkey="26">
                    <entry name="OrderNo" inpkey="22" outkey="27"/>
                    <entry name="Item" inpkey="23" outkey="28">
                      <entry name="Sku" inpkey="24" outkey="29"/>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="mat.xsd" instanceroot="{}Root"/>
            <parameter usageKind="variable"/>
          </data>
        </component>
        <component name="DetailRows" library="json" uid="6" kind="31">
          <data>
            <root>
              <entry name="document">
                <entry name="array">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="30" outkey="32">
                      <entry name="key" type="json-property"><entry name="string" inpkey="31" outkey="33"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="array"/></root></parameter>
            <json schema="work.schema.json"/>
          </data>
        </component>
        <component name="count" library="core" uid="7" kind="5">
          <sources><datapoint pos="0" key="40"/><datapoint pos="1" key="41"/></sources>
          <targets><datapoint pos="0" key="42"/></targets>
        </component>
        <component name="constant" library="core" uid="8" kind="2">
          <targets><datapoint pos="0" key="43"/></targets>
          <data><constant value="0" datatype="integer"/></data>
        </component>
        <component name="greater" library="core" uid="9" kind="5">
          <sources><datapoint pos="0" key="44"/><datapoint pos="1" key="45"/></sources>
          <targets><datapoint pos="0" key="46"/></targets>
        </component>
        <component name="filter" library="core" uid="10" kind="3">
          <sources><datapoint pos="0" key="47"/><datapoint pos="1" key="48"/></sources>
          <targets><datapoint pos="0" key="49"/><datapoint pos="1" key="50"/></targets>
        </component>
        <component name="count" library="core" uid="11" kind="5">
          <sources><datapoint pos="0" key="51"/><datapoint pos="1" key="52"/></sources>
          <targets><datapoint pos="0" key="53"/></targets>
          <data><comment><text>Non-empty orders in parser invocation context</text></comment></data>
        </component>
        <component name="distinct-values" library="core" uid="12" kind="5">
          <sources><datapoint pos="0" key="60"/></sources>
          <targets><datapoint pos="0" key="61"/></targets>
        </component>
        <component name="count" library="core" uid="13" kind="5">
          <sources><datapoint pos="0" key="62"/><datapoint pos="1" key="63"/></sources>
          <targets><datapoint pos="0" key="64"/></targets>
        </component>
        <component name="position" library="core" uid="14" kind="5">
          <sources><datapoint pos="0" key="70"/></sources>
          <targets><datapoint pos="0" key="71"/></targets>
        </component>
        <component name="string" library="core" uid="15" kind="5">
          <sources><datapoint pos="0" key="72"/></sources>
          <targets><datapoint pos="0" key="73"/></targets>
        </component>
        <component name="constant" library="core" uid="16" kind="2">
          <targets><datapoint pos="0" key="74"/></targets>
          <data><constant value=":" datatype="string"/></data>
        </component>
        <component name="position" library="core" uid="17" kind="5">
          <sources><datapoint pos="0" key="75"/></sources>
          <targets><datapoint pos="0" key="76"/></targets>
        </component>
        <component name="string" library="core" uid="18" kind="5">
          <sources><datapoint pos="0" key="77"/></sources>
          <targets><datapoint pos="0" key="78"/></targets>
        </component>
        <component name="concat" library="core" uid="19" kind="5">
          <sources><datapoint pos="0" key="79"/><datapoint pos="1" key="80"/><datapoint pos="2" key="81"/></sources>
          <targets><datapoint pos="0" key="82"/></targets>
        </component>
        <component name="distinct-values" library="core" uid="20" kind="5">
          <sources><datapoint pos="0" key="83"/></sources>
          <targets><datapoint pos="0" key="84"/></targets>
        </component>
        <component name="count" library="core" uid="21" kind="5">
          <sources><datapoint pos="0" key="85"/><datapoint pos="1" key="86"/></sources>
          <targets><datapoint pos="0" key="87"/></targets>
        </component>
        <component name="Summary" library="xml" uid="22" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Summary">
                    <entry name="NonEmptyOrders" inpkey="90"/>
                    <entry name="DistinctOrders" inpkey="91"/>
                    <entry name="DistinctPositions" inpkey="92"/>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="summary.xsd" outputinstance="summary.xml" instanceroot="{}Summary"/>
          </data>
        </component>
      </children>
      <graph>
        <vertices>
          <vertex vertexkey="1"><edges><edge vertexkey="2"/></edges></vertex>
          <vertex vertexkey="3"><edges><edge vertexkey="51"/></edges></vertex>
          <vertex vertexkey="10"><edges><edge vertexkey="20"/></edges></vertex>
          <vertex vertexkey="11"><edges><edge vertexkey="21"/><edge vertexkey="40"/><edge vertexkey="47"/></edges></vertex>
          <vertex vertexkey="12"><edges><edge vertexkey="22"/></edges></vertex>
          <vertex vertexkey="13"><edges><edge vertexkey="23"/><edge vertexkey="41"/></edges></vertex>
          <vertex vertexkey="14"><edges><edge vertexkey="24"/></edges></vertex>
          <vertex vertexkey="25"><edges><edge vertexkey="62"/><edge vertexkey="85"/></edges></vertex>
          <vertex vertexkey="26"><edges><edge vertexkey="70"/></edges></vertex>
          <vertex vertexkey="27"><edges><edge vertexkey="60"/></edges></vertex>
          <vertex vertexkey="28"><edges><edge vertexkey="30"/><edge vertexkey="75"/></edges></vertex>
          <vertex vertexkey="33"><edges><edge vertexkey="83"/></edges></vertex>
          <vertex vertexkey="42"><edges><edge vertexkey="44"/></edges></vertex>
          <vertex vertexkey="43"><edges><edge vertexkey="45"/></edges></vertex>
          <vertex vertexkey="46"><edges><edge vertexkey="48"/></edges></vertex>
          <vertex vertexkey="49"><edges><edge vertexkey="52"/></edges></vertex>
          <vertex vertexkey="53"><edges><edge vertexkey="90"/></edges></vertex>
          <vertex vertexkey="61"><edges><edge vertexkey="63"/></edges></vertex>
          <vertex vertexkey="64"><edges><edge vertexkey="91"/></edges></vertex>
          <vertex vertexkey="71"><edges><edge vertexkey="72"/></edges></vertex>
          <vertex vertexkey="73"><edges><edge vertexkey="79"/></edges></vertex>
          <vertex vertexkey="74"><edges><edge vertexkey="80"/></edges></vertex>
          <vertex vertexkey="76"><edges><edge vertexkey="77"/></edges></vertex>
          <vertex vertexkey="78"><edges><edge vertexkey="81"/></edges></vertex>
          <vertex vertexkey="82"><edges><edge vertexkey="31"/></edges></vertex>
          <vertex vertexkey="84"><edges><edge vertexkey="86"/></edges></vertex>
          <vertex vertexkey="87"><edges><edge vertexkey="92"/></edges></vertex>
        </vertices>
      </graph>
    </structure>
  </component>
</mapping>"#,
    );

    let imported =
        import_strict(&mfd_path).expect("parser context & variable distinct counts should import");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let issues = engine::validate(&imported.project);
    assert!(issues.is_empty(), "{issues:?}");

    let payload_json = r#"{"orders":[
      {"orderNo":"A","items":[{"sku":"S1"},{"sku":"S2"}]},
      {"orderNo":"A","items":[]},
      {"orderNo":"B","items":[{"sku":"S3"}]}
    ]}"#;
    let source = format_json::from_str(payload_json, &imported.project.source).unwrap();
    let output = engine::run(&imported.project, &source).unwrap();
    assert_eq!(
        output.field("NonEmptyOrders").and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );
    assert_eq!(
        output.field("DistinctOrders").and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );
    assert_eq!(
        output
            .field("DistinctPositions")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(3))
    );
}

#[test]
fn ambiguous_self_join_and_non_string_json_distinct_counts_refuse_before_publication() {
    let dir = TempDir::new("refusal_cases");
    dir.write(
        "nullable.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "rows": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "code": { "type": ["string", "null"] },
          "rank": { "type": ["integer", "null"] }
        },
        "required": ["code"]
      }
    }
  },
  "required": ["rows"]
}"#,
    );
    dir.write(
        "summary.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Summary">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Total" type="xs:integer"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );

    // 1. Non-string JSON scalar fed to distinct-values Count must refuse.
    let non_string_mfd = dir.write(
        "non-string-distinct.mfd",
        r#"<?xml version="1.0" encoding="UTF-8"?>
<mapping version="26">
  <component name="defaultmap" uid="1">
    <structure>
      <children>
        <component name="Src" library="json" uid="2" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object" outkey="10">
                      <entry name="rows" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="11">
                              <entry name="rank" type="json-property"><entry name="number" outkey="12"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="nullable.schema.json" inputinstance="in.json"/>
          </data>
        </component>
        <component name="distinct-values" library="core" uid="3" kind="5">
          <sources><datapoint pos="0" key="20"/></sources>
          <targets><datapoint pos="0" key="21"/></targets>
        </component>
        <component name="count" library="core" uid="4" kind="5">
          <sources><datapoint pos="0" key="22"/><datapoint pos="1" key="23"/></sources>
          <targets><datapoint pos="0" key="24"/></targets>
        </component>
        <component name="Out" library="xml" uid="5" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Summary">
                    <entry name="Total" inpkey="30"/>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="summary.xsd" outputinstance="out.xml" instanceroot="{}Summary"/>
          </data>
        </component>
      </children>
      <graph>
        <vertices>
          <vertex vertexkey="10"><edges><edge vertexkey="22"/></edges></vertex>
          <vertex vertexkey="12"><edges><edge vertexkey="20"/></edges></vertex>
          <vertex vertexkey="21"><edges><edge vertexkey="23"/></edges></vertex>
          <vertex vertexkey="24"><edges><edge vertexkey="30"/></edges></vertex>
        </vertices>
      </graph>
    </structure>
  </component>
</mapping>"#,
    );
    assert!(import_strict(&non_string_mfd).is_err());

    // 2. Same-source non-enclosing context (self-join) on filtered Count must refuse.
    let self_join_mfd = dir.write(
        "self-join.mfd",
        r#"<?xml version="1.0" encoding="UTF-8"?>
<mapping version="26">
  <component name="defaultmap" uid="1">
    <structure>
      <children>
        <component name="Src" library="json" uid="2" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object" outkey="10">
                      <entry name="rows" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="11">
                              <entry name="code" type="json-property"><entry name="string" outkey="12"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="nullable.schema.json" inputinstance="in.json"/>
          </data>
        </component>
        <component name="equal" library="core" uid="3" kind="5">
          <sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources>
          <targets><datapoint pos="0" key="22"/></targets>
        </component>
        <component name="filter" library="core" uid="4" kind="3">
          <sources><datapoint pos="0" key="23"/><datapoint pos="1" key="24"/></sources>
          <targets><datapoint pos="0" key="25"/><datapoint pos="1" key="26"/></targets>
        </component>
        <component name="count" library="core" uid="5" kind="5">
          <sources><datapoint pos="0" key="27"/><datapoint pos="1" key="28"/></sources>
          <targets><datapoint pos="0" key="29"/></targets>
        </component>
        <component name="Out" library="xml" uid="6" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Summary">
                    <entry name="Total" inpkey="30"/>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="summary.xsd" outputinstance="out.xml" instanceroot="{}Summary"/>
          </data>
        </component>
      </children>
      <graph>
        <vertices>
          <vertex vertexkey="11"><edges><edge vertexkey="23"/><edge vertexkey="27"/></edges></vertex>
          <vertex vertexkey="12"><edges><edge vertexkey="20"/><edge vertexkey="21"/></edges></vertex>
          <vertex vertexkey="22"><edges><edge vertexkey="24"/></edges></vertex>
          <vertex vertexkey="25"><edges><edge vertexkey="28"/></edges></vertex>
          <vertex vertexkey="29"><edges><edge vertexkey="30"/></edges></vertex>
        </vertices>
      </graph>
    </structure>
  </component>
</mapping>"#,
    );
    assert!(import_strict(&self_join_mfd).is_err());
}
