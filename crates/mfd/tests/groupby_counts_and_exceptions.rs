use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use engine::EngineError;
use ir::{Instance, Value};
use mapping::{AggregateOp, FailureIteration, FailureSelection, IterationOutput, Node};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ferrule_groupby_counts_exc_{label}_{}_{}",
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

const DISPATCH_SOURCE_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "dispatches": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "code": { "type": "string" },
          "packages": {
            "type": "array",
            "items": {
              "type": "object",
              "properties": {
                "tag": { "type": "string" },
                "lines": {
                  "type": "array",
                  "items": {
                    "type": "object",
                    "properties": {
                      "lineNo": { "type": ["integer", "null"] },
                      "category": { "type": ["string", "null"] },
                      "sku": { "type": "string" }
                    }
                  }
                }
              }
            }
          }
        }
      }
    }
  },
  "required": ["dispatches"]
}"#;

const WORKING_SCHEMA: &str = r##"{
  "type": "object",
  "definitions": {
    "detailRow": {
      "type": "object",
      "properties": {
        "dispatchCode": { "type": "string" },
        "packageKey": { "type": "string" },
        "category": { "type": ["string", "null"] },
        "lineNo": { "type": ["integer", "null"] },
        "sku": { "type": "string" }
      }
    },
    "groupRow": {
      "type": "object",
      "properties": {
        "dispatchCode": { "type": "string" },
        "packageKey": { "type": "string" },
        "category": { "type": ["string", "null"] },
        "firstSku": { "type": "string" }
      }
    }
  },
  "properties": {
    "rows": {
      "type": "array",
      "items": { "$ref": "#/definitions/detailRow" }
    },
    "groups": {
      "type": "array",
      "items": { "$ref": "#/definitions/groupRow" }
    }
  }
}"##;

const SUMMARY_TARGET_XSD: &str = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Summary">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="GroupCount" type="xs:integer"/>
        <xs:element name="FilteredGroupCount" type="xs:integer"/>
        <xs:element name="DistinctLineNumbers" type="xs:integer"/>
        <xs:element name="DistinctGroupCategories" type="xs:integer"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#;

fn grouped_counts_mfd() -> &'static str {
    r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Dispatches" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object" outkey="100">
                      <entry name="dispatches" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item" outkey="101">
                            <entry name="object" outkey="102">
                              <entry name="code" type="json-property"><entry name="string" outkey="103"/></entry>
                              <entry name="packages" type="json-property">
                                <entry name="array">
                                  <entry name="item" type="json-item" outkey="104">
                                    <entry name="object" outkey="105">
                                      <entry name="tag" type="json-property"><entry name="string" outkey="106"/></entry>
                                      <entry name="lines" type="json-property">
                                        <entry name="array">
                                          <entry name="item" type="json-item" outkey="107">
                                            <entry name="object" outkey="108">
                                              <entry name="lineNo" type="json-property"><entry name="number" outkey="109"/></entry>
                                              <entry name="category" type="json-property"><entry name="string" outkey="110"/></entry>
                                              <entry name="sku" type="json-property"><entry name="string" outkey="111"/></entry>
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
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="source.schema.json" inputinstance="source.json"/>
          </data>
        </component>

        <component name="position" library="core" uid="20" kind="5">
          <sources><datapoint pos="0" key="200"/></sources>
          <targets><datapoint pos="0" key="201"/></targets>
        </component>
        <component name="string" library="core" uid="21" kind="5">
          <sources><datapoint pos="0" key="202"/></sources>
          <targets><datapoint pos="0" key="203"/></targets>
        </component>
        <component name="constant" library="core" uid="22" kind="2">
          <targets><datapoint pos="0" key="204"/></targets>
          <data><constant value=":" datatype="string"/></data>
        </component>
        <component name="position" library="core" uid="23" kind="5">
          <sources><datapoint pos="0" key="205"/></sources>
          <targets><datapoint pos="0" key="206"/></targets>
        </component>
        <component name="string" library="core" uid="24" kind="5">
          <sources><datapoint pos="0" key="207"/></sources>
          <targets><datapoint pos="0" key="208"/></targets>
        </component>
        <component name="concat" library="core" uid="25" kind="5" growable="1" growablebasename="value">
          <sources>
            <datapoint pos="0" key="209"/>
            <datapoint pos="1" key="210"/>
            <datapoint pos="2" key="211"/>
          </sources>
          <targets><datapoint pos="0" key="212"/></targets>
        </component>

        <component name="DetailRows" library="json" uid="30" kind="31">
          <data>
            <root>
              <header>
                <namespaces>
                  <namespace/>
                  <namespace uid="http://www.altova.com/mapforce"/>
                </namespaces>
              </header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1" expanded="1">
                <entry name="array" outkey="300">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="301" outkey="302">
                      <entry name="dispatchCode" type="json-property"><entry name="string" inpkey="303" outkey="304"/></entry>
                      <entry name="packageKey" type="json-property"><entry name="string" inpkey="305" outkey="306"/></entry>
                      <entry name="category" type="json-property"><entry name="string" inpkey="307" outkey="308"/></entry>
                      <entry name="lineNo" type="json-property"><entry name="number" inpkey="309" outkey="310"/></entry>
                      <entry name="sku" type="json-property"><entry name="string" inpkey="311" outkey="312"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/><entry name="rows" type="json-property"/><entry name="array"/>
              </root>
            </parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="constant" library="core" uid="31" kind="2">
          <targets><datapoint pos="0" key="320"/></targets>
          <data><constant value="|" datatype="string"/></data>
        </component>
        <component name="concat" library="core" uid="32" kind="5" growable="1" growablebasename="value">
          <sources>
            <datapoint pos="0" key="321"/>
            <datapoint pos="1" key="322"/>
            <datapoint pos="2" key="323"/>
          </sources>
          <targets><datapoint pos="0" key="324"/></targets>
        </component>
        <component name="group-by" library="core" uid="33" kind="5">
          <sources><datapoint pos="0" key="330"/><datapoint pos="1" key="331"/></sources>
          <targets><datapoint pos="0" key="332"/><datapoint pos="1" key="333"/></targets>
        </component>

        <component name="Groups" library="json" uid="35" kind="31">
          <data>
            <root>
              <header>
                <namespaces>
                  <namespace/>
                  <namespace uid="http://www.altova.com/mapforce"/>
                </namespaces>
              </header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1" expanded="1">
                <entry name="array" outkey="350">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="351" outkey="352">
                      <entry name="dispatchCode" type="json-property"><entry name="string" inpkey="353" outkey="354"/></entry>
                      <entry name="packageKey" type="json-property"><entry name="string" inpkey="355" outkey="356"/></entry>
                      <entry name="category" type="json-property"><entry name="string" inpkey="357" outkey="358"/></entry>
                      <entry name="firstSku" type="json-property"><entry name="string" inpkey="359" outkey="360"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/>
              </root>
            </parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="GroupsCopy" library="json" uid="36" kind="31">
          <data>
            <root>
              <header>
                <namespaces>
                  <namespace/>
                  <namespace uid="http://www.altova.com/mapforce"/>
                </namespaces>
              </header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1" expanded="1">
                <entry name="array" inpkey="370">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="371" outkey="372">
                      <entry name="dispatchCode" type="json-property"><entry name="string" inpkey="373" outkey="374"/></entry>
                      <entry name="packageKey" type="json-property"><entry name="string" inpkey="375" outkey="376"/></entry>
                      <entry name="category" type="json-property"><entry name="string" inpkey="377" outkey="378"/></entry>
                      <entry name="firstSku" type="json-property"><entry name="string" inpkey="379" outkey="380"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/>
              </root>
            </parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="constant" library="core" uid="40" kind="2">
          <targets><datapoint pos="0" key="400"/></targets>
          <data><constant value="D1" datatype="string"/></data>
        </component>
        <component name="equal" library="core" uid="41" kind="5">
          <sources><datapoint pos="0" key="401"/><datapoint pos="1" key="402"/></sources>
          <targets><datapoint pos="0" key="403"/></targets>
        </component>
        <component name="constant" library="core" uid="42" kind="2">
          <targets><datapoint pos="0" key="404"/></targets>
          <data><constant value="ALPHA" datatype="string"/></data>
        </component>
        <component name="equal" library="core" uid="43" kind="5">
          <sources><datapoint pos="0" key="405"/><datapoint pos="1" key="406"/></sources>
          <targets><datapoint pos="0" key="407"/></targets>
        </component>
        <component name="logical-and" library="core" uid="44" kind="5">
          <sources><datapoint pos="0" key="408"/><datapoint pos="1" key="409"/></sources>
          <targets><datapoint pos="0" key="410"/></targets>
        </component>
        <component name="filter" library="core" uid="45" kind="3">
          <sources><datapoint pos="0" key="411"/><datapoint pos="1" key="412"/></sources>
          <targets><datapoint pos="0" key="413"/><datapoint pos="1" key="414"/></targets>
        </component>

        <component name="count" library="core" uid="50" kind="5">
          <sources><datapoint pos="0" key="500"/><datapoint pos="1" key="501"/></sources>
          <targets><datapoint pos="0" key="502"/></targets>
        </component>
        <component name="count" library="core" uid="51" kind="5">
          <sources><datapoint pos="0" key="510"/><datapoint pos="1" key="511"/></sources>
          <targets><datapoint pos="0" key="512"/></targets>
        </component>
        <component name="string" library="core" uid="52" kind="5">
          <sources><datapoint pos="0" key="520"/></sources>
          <targets><datapoint pos="0" key="521"/></targets>
        </component>
        <component name="distinct-values" library="core" uid="53" kind="5">
          <sources><datapoint pos="0" key="522"/></sources>
          <targets><datapoint pos="0" key="523"/></targets>
        </component>
        <component name="count" library="core" uid="54" kind="5">
          <sources><datapoint pos="0" key="524"/><datapoint pos="1" key="525"/></sources>
          <targets><datapoint pos="0" key="526"/></targets>
        </component>
        <component name="string" library="core" uid="55" kind="5">
          <sources><datapoint pos="0" key="530"/></sources>
          <targets><datapoint pos="0" key="531"/></targets>
        </component>
        <component name="distinct-values" library="core" uid="56" kind="5">
          <sources><datapoint pos="0" key="532"/></sources>
          <targets><datapoint pos="0" key="533"/></targets>
        </component>
        <component name="count" library="core" uid="57" kind="5">
          <sources><datapoint pos="0" key="534"/><datapoint pos="1" key="535"/></sources>
          <targets><datapoint pos="0" key="536"/></targets>
        </component>

        <component name="Summary" library="xml" uid="60" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Summary">
                    <entry name="GroupCount" inpkey="600"/>
                    <entry name="FilteredGroupCount" inpkey="601"/>
                    <entry name="DistinctLineNumbers" inpkey="602"/>
                    <entry name="DistinctGroupCategories" inpkey="603"/>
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
          <vertex vertexkey="100"><edges><edge vertexkey="500"/><edge vertexkey="510"/><edge vertexkey="524"/><edge vertexkey="534"/></edges></vertex>
          <vertex vertexkey="101"><edges><edge vertexkey="200"/></edges></vertex>
          <vertex vertexkey="201"><edges><edge vertexkey="202"/></edges></vertex>
          <vertex vertexkey="203"><edges><edge vertexkey="209"/></edges></vertex>
          <vertex vertexkey="204"><edges><edge vertexkey="210"/></edges></vertex>
          <vertex vertexkey="104"><edges><edge vertexkey="205"/></edges></vertex>
          <vertex vertexkey="206"><edges><edge vertexkey="207"/></edges></vertex>
          <vertex vertexkey="208"><edges><edge vertexkey="211"/></edges></vertex>
          <vertex vertexkey="108"><edges><edge vertexkey="301"/></edges></vertex>
          <vertex vertexkey="103"><edges><edge vertexkey="303"/></edges></vertex>
          <vertex vertexkey="212"><edges><edge vertexkey="305"/></edges></vertex>
          <vertex vertexkey="110"><edges><edge vertexkey="307"/></edges></vertex>
          <vertex vertexkey="109"><edges><edge vertexkey="309"/></edges></vertex>
          <vertex vertexkey="111"><edges><edge vertexkey="311"/></edges></vertex>
          <vertex vertexkey="302"><edges><edge vertexkey="330"/></edges></vertex>
          <vertex vertexkey="306"><edges><edge vertexkey="321"/><edge vertexkey="355"/></edges></vertex>
          <vertex vertexkey="320"><edges><edge vertexkey="322"/></edges></vertex>
          <vertex vertexkey="308"><edges><edge vertexkey="323"/><edge vertexkey="357"/></edges></vertex>
          <vertex vertexkey="324"><edges><edge vertexkey="331"/></edges></vertex>
          <vertex vertexkey="333"><edges><edge vertexkey="351"/></edges></vertex>
          <vertex vertexkey="304"><edges><edge vertexkey="353"/></edges></vertex>
          <vertex vertexkey="312"><edges><edge vertexkey="359"/></edges></vertex>
          <vertex vertexkey="350"><edges><edge vertexkey="370"/></edges></vertex>
          <vertex vertexkey="352"><edges><edge vertexkey="371"/><edge vertexkey="501"/></edges></vertex>
          <vertex vertexkey="354"><edges><edge vertexkey="373"/></edges></vertex>
          <vertex vertexkey="356"><edges><edge vertexkey="375"/></edges></vertex>
          <vertex vertexkey="358"><edges><edge vertexkey="377"/></edges></vertex>
          <vertex vertexkey="360"><edges><edge vertexkey="379"/></edges></vertex>
          <vertex vertexkey="372"><edges><edge vertexkey="411"/></edges></vertex>
          <vertex vertexkey="374"><edges><edge vertexkey="401"/></edges></vertex>
          <vertex vertexkey="400"><edges><edge vertexkey="402"/></edges></vertex>
          <vertex vertexkey="378"><edges><edge vertexkey="405"/><edge vertexkey="530"/></edges></vertex>
          <vertex vertexkey="404"><edges><edge vertexkey="406"/></edges></vertex>
          <vertex vertexkey="403"><edges><edge vertexkey="408"/></edges></vertex>
          <vertex vertexkey="407"><edges><edge vertexkey="409"/></edges></vertex>
          <vertex vertexkey="410"><edges><edge vertexkey="412"/></edges></vertex>
          <vertex vertexkey="413"><edges><edge vertexkey="511"/></edges></vertex>
          <vertex vertexkey="310"><edges><edge vertexkey="520"/></edges></vertex>
          <vertex vertexkey="521"><edges><edge vertexkey="522"/></edges></vertex>
          <vertex vertexkey="523"><edges><edge vertexkey="525"/></edges></vertex>
          <vertex vertexkey="531"><edges><edge vertexkey="532"/></edges></vertex>
          <vertex vertexkey="533"><edges><edge vertexkey="535"/></edges></vertex>
          <vertex vertexkey="502"><edges><edge vertexkey="600"/></edges></vertex>
          <vertex vertexkey="512"><edges><edge vertexkey="601"/></edges></vertex>
          <vertex vertexkey="526"><edges><edge vertexkey="602"/></edges></vertex>
          <vertex vertexkey="536"><edges><edge vertexkey="603"/></edges></vertex>
        </vertices>
      </graph>
    </structure>
  </component>
</mapping>"#
}

#[test]
fn group_by_json_variable_counts_distinct_groups_filtered_and_distinct_string_values() {
    let dir = TempDir::new("groupby_counts");
    dir.write("source.schema.json", DISPATCH_SOURCE_SCHEMA);
    dir.write("working.schema.json", WORKING_SCHEMA);
    dir.write("summary.xsd", SUMMARY_TARGET_XSD);
    let mfd_path = dir.write("grouped.mfd", grouped_counts_mfd());

    let imported = import_strict(&mfd_path).expect("group-by counts should import cleanly");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(
        engine::validate(&imported.project).is_empty(),
        "{:?}",
        engine::validate(&imported.project)
    );
    let distinct_aggregates = imported
        .project
        .graph
        .nodes
        .values()
        .filter(|node| {
            matches!(
                node,
                Node::Aggregate {
                    function: AggregateOp::CountDistinctText,
                    expression: Some(_),
                    ..
                }
            )
        })
        .count();
    assert_eq!(distinct_aggregates, 4);

    let lowered = codegen::lower(&imported.project).expect("shared lowering should succeed");
    assert!(
        codegen_rust::emit(
            &lowered,
            &codegen_rust::Options {
                package_name: "groupby_counts".into(),
                runtime_dependency: codegen_rust::RuntimeDependency::Path(
                    "../codegen-runtime".into()
                ),
            },
        )
        .is_ok()
    );
    assert!(codegen_csharp::emit(&lowered).is_ok());

    for (payload, groups, filtered, distinct_lines, distinct_cats) in [
        // 5 raw lines:
        // D1/P1: (1:1|ALPHA) x2 (sku S1, S2), (1:1|BETA) x1
        // D1/P2: (1:2|ALPHA) x1
        // D2/P1: (2:1|ALPHA) x1 (lineNo null)
        // Total distinct (pkg, cat) groups = 4; D1 & ALPHA groups = 2;
        // distinct non-null lineNos = {10, 20, 30} => 3; distinct categories = {ALPHA, BETA} => 2
        (
            r#"{"dispatches":[
              {"code":"D1","packages":[
                {"tag":"P1","lines":[
                  {"lineNo":10,"category":"ALPHA","sku":"S1"},
                  {"lineNo":10,"category":"ALPHA","sku":"S2"},
                  {"lineNo":20,"category":"BETA","sku":"S3"}
                ]},
                {"tag":"P2","lines":[
                  {"lineNo":30,"category":"ALPHA","sku":"S4"}
                ]}
              ]},
              {"code":"D2","packages":[
                {"tag":"P1","lines":[
                  {"lineNo":null,"category":"ALPHA","sku":"S5"}
                ]}
              ]}
            ]}"#,
            4_i64,
            2_i64,
            3_i64,
            2_i64,
        ),
        (r#"{"dispatches":[]}"#, 0_i64, 0_i64, 0_i64, 0_i64),
    ] {
        let source = format_json::from_str(payload, &imported.project.source).unwrap();
        let output = engine::run(&imported.project, &source).unwrap();
        assert_eq!(
            output.field("GroupCount").and_then(Instance::as_scalar),
            Some(&Value::Int(groups)),
            "{payload}"
        );
        assert_eq!(
            output
                .field("FilteredGroupCount")
                .and_then(Instance::as_scalar),
            Some(&Value::Int(filtered)),
            "{payload}"
        );
        assert_eq!(
            output
                .field("DistinctLineNumbers")
                .and_then(Instance::as_scalar),
            Some(&Value::Int(distinct_lines)),
            "{payload}"
        );
        assert_eq!(
            output
                .field("DistinctGroupCategories")
                .and_then(Instance::as_scalar),
            Some(&Value::Int(distinct_cats)),
            "{payload}"
        );
    }
}

#[test]
fn cross_document_filtered_count_accepts_grouped_variable_outer_context() {
    let dir = TempDir::new("cross_doc_grouped_outer");
    dir.write(
        "orders.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "lines": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "orderNo": { "type": "string" },
          "bucket": { "type": "string" }
        },
        "required": ["orderNo", "bucket"]
      }
    }
  },
  "required": ["lines"]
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
          "orderNo": { "type": "string" },
          "bucket": { "type": "string" }
        },
        "required": ["orderNo", "bucket"]
      }
    }
  },
  "required": ["entries"]
}"#,
    );
    dir.write(
        "groups.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "groups": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "orderNo": { "type": "string" },
          "bucket": { "type": "string" }
        }
      }
    }
  }
}"#,
    );
    dir.write(
        "report.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Report">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Group" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Key" type="xs:string"/>
              <xs:element name="CatalogMatches" type="xs:integer"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    let mfd_path = dir.write(
        "cross-grouped.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Orders" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="lines" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="100">
                  <entry name="orderNo" type="json-property"><entry name="string" outkey="101"/></entry>
                  <entry name="bucket" type="json-property"><entry name="string" outkey="102"/></entry>
                </entry></entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="orders.schema.json" inputinstance="orders.json"/>
          </data>
        </component>
        <component name="Catalog" library="json" uid="11" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="entries" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="200">
                  <entry name="orderNo" type="json-property"><entry name="string" outkey="201"/></entry>
                  <entry name="bucket" type="json-property"><entry name="string" outkey="202"/></entry>
                </entry></entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="catalog.schema.json" inputinstance="catalog.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="12" kind="2">
          <targets><datapoint pos="0" key="120"/></targets>
          <data><constant value=":" datatype="string"/></data>
        </component>
        <component name="concat" library="core" uid="13" kind="5" growable="1">
          <sources><datapoint pos="0" key="130"/><datapoint pos="1" key="131"/><datapoint pos="2" key="132"/></sources>
          <targets><datapoint pos="0" key="133"/></targets>
        </component>
        <component name="group-by" library="core" uid="14" kind="5">
          <sources><datapoint pos="0" key="140"/><datapoint pos="1" key="141"/></sources>
          <targets><datapoint pos="0" key="142"/><datapoint pos="1" key="143"/></targets>
        </component>
        <component name="GroupedOrders" library="json" uid="15" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="150" outkey="151">
                      <entry name="orderNo" type="json-property"><entry name="string" inpkey="152" outkey="153"/></entry>
                      <entry name="bucket" type="json-property"><entry name="string" inpkey="154" outkey="155"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root><entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/></root>
            </parameter>
            <json schema="groups.schema.json"/>
          </data>
        </component>
        <component name="equal" library="core" uid="20" kind="5">
          <sources><datapoint pos="0" key="210"/><datapoint pos="1" key="211"/></sources>
          <targets><datapoint pos="0" key="212"/></targets>
        </component>
        <component name="equal" library="core" uid="21" kind="5">
          <sources><datapoint pos="0" key="213"/><datapoint pos="1" key="214"/></sources>
          <targets><datapoint pos="0" key="215"/></targets>
        </component>
        <component name="logical-and" library="core" uid="22" kind="5">
          <sources><datapoint pos="0" key="216"/><datapoint pos="1" key="217"/></sources>
          <targets><datapoint pos="0" key="218"/></targets>
        </component>
        <component name="filter" library="core" uid="23" kind="3">
          <sources><datapoint pos="0" key="220"/><datapoint pos="1" key="221"/></sources>
          <targets><datapoint pos="0" key="222"/><datapoint pos="1" key="223"/></targets>
        </component>
        <component name="count" library="core" uid="24" kind="5">
          <sources><datapoint pos="0" key="230"/><datapoint pos="1" key="231"/></sources>
          <targets><datapoint pos="0" key="232"/></targets>
        </component>
        <component name="Report" library="xml" uid="30" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="Report">
                <entry name="Group" inpkey="300">
                  <entry name="Key" inpkey="301"/>
                  <entry name="CatalogMatches" inpkey="302"/>
                </entry>
              </entry></entry></entry>
            </root>
            <document schema="report.xsd" outputinstance="report.xml" instanceroot="{}Report"/>
          </data>
        </component>
      </children>
      <graph><vertices>
        <vertex vertexkey="100"><edges><edge vertexkey="140"/></edges></vertex>
        <vertex vertexkey="101"><edges><edge vertexkey="130"/><edge vertexkey="152"/></edges></vertex>
        <vertex vertexkey="120"><edges><edge vertexkey="131"/></edges></vertex>
        <vertex vertexkey="102"><edges><edge vertexkey="132"/><edge vertexkey="154"/></edges></vertex>
        <vertex vertexkey="133"><edges><edge vertexkey="141"/></edges></vertex>
        <vertex vertexkey="142"><edges><edge vertexkey="150"/><edge vertexkey="300"/></edges></vertex>
        <vertex vertexkey="143"><edges><edge vertexkey="301"/></edges></vertex>
        <vertex vertexkey="151"><edges><edge vertexkey="230"/></edges></vertex>
        <vertex vertexkey="153"><edges><edge vertexkey="211"/></edges></vertex>
        <vertex vertexkey="155"><edges><edge vertexkey="214"/></edges></vertex>
        <vertex vertexkey="200"><edges><edge vertexkey="220"/></edges></vertex>
        <vertex vertexkey="201"><edges><edge vertexkey="210"/></edges></vertex>
        <vertex vertexkey="202"><edges><edge vertexkey="213"/></edges></vertex>
        <vertex vertexkey="212"><edges><edge vertexkey="216"/></edges></vertex>
        <vertex vertexkey="215"><edges><edge vertexkey="217"/></edges></vertex>
        <vertex vertexkey="218"><edges><edge vertexkey="221"/></edges></vertex>
        <vertex vertexkey="222"><edges><edge vertexkey="231"/></edges></vertex>
        <vertex vertexkey="232"><edges><edge vertexkey="302"/></edges></vertex>
      </vertices></graph>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path).expect("cross-doc grouped outer count should import");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    let orders = format_json::from_str(
        r#"{"lines":[{"orderNo":"O1","bucket":"A"},{"orderNo":"O1","bucket":"A"},{"orderNo":"O2","bucket":"B"}]}"#,
        &imported.project.source,
    )
    .unwrap();
    let catalog = format_json::from_str(
        r#"{"entries":[{"orderNo":"O1","bucket":"A"},{"orderNo":"O1","bucket":"A"},{"orderNo":"O1","bucket":"Z"}]}"#,
        &imported.project.extra_sources[0].schema,
    )
    .unwrap();
    let output = engine::run_with_sources(
        &imported.project,
        &orders,
        vec![(imported.project.extra_sources[0].name.clone(), catalog)],
    )
    .unwrap();
    let groups = output
        .field("Group")
        .and_then(Instance::as_repeated)
        .unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(
        groups[0].field("Key").and_then(Instance::as_scalar),
        Some(&Value::String("O1:A".into()))
    );
    assert_eq!(
        groups[0]
            .field("CatalogMatches")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );
    assert_eq!(
        groups[1].field("Key").and_then(Instance::as_scalar),
        Some(&Value::String("O2:B".into()))
    );
    assert_eq!(
        groups[1]
            .field("CatalogMatches")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(0))
    );
}

#[test]
fn item_context_first_items_with_explicit_literal_one_lowers_on_xml_and_json_targets() {
    // 1. XML target child group driven by first-items(Item, constant(1, "decimal")) inside Batch.
    let dir = TempDir::new("first_items_literal_one");
    dir.write(
        "src.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Root"><xs:complexType><xs:sequence>
    <xs:element name="Batch" minOccurs="0" maxOccurs="unbounded"><xs:complexType><xs:sequence>
      <xs:element name="Id" type="xs:string"/>
      <xs:element name="Item" minOccurs="0" maxOccurs="unbounded"><xs:complexType><xs:sequence>
        <xs:element name="Code" type="xs:string"/>
      </xs:sequence></xs:complexType></xs:element>
    </xs:sequence></xs:complexType></xs:element>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#,
    );
    dir.write(
        "dst.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Out"><xs:complexType><xs:sequence>
    <xs:element name="Batch" minOccurs="0" maxOccurs="unbounded"><xs:complexType><xs:sequence>
      <xs:element name="Id" type="xs:string"/>
      <xs:element name="PrimaryItem" minOccurs="0"><xs:complexType><xs:sequence>
        <xs:element name="Code" minOccurs="0" type="xs:string"/>
      </xs:sequence></xs:complexType></xs:element>
    </xs:sequence></xs:complexType></xs:element>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#,
    );
    let xml_mfd = dir.write(
        "xml-first.mfd",
        r#"<mapping version="26">
  <component name="map" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="src" library="xml" uid="2" kind="14">
          <data>
            <root><entry name="Root"><entry name="Batch" outkey="10"><entry name="Id" outkey="11"/><entry name="Item" outkey="12"><entry name="Code" outkey="13"/></entry></entry></entry></root>
            <document schema="src.xsd" inputinstance="src.xml" instanceroot="{}Root"/>
          </data>
        </component>
        <component name="constant" library="core" uid="3" kind="2">
          <targets><datapoint pos="0" key="20"/></targets>
          <data><constant value="1" datatype="decimal"/></data>
        </component>
        <component name="first-items" library="core" uid="4" kind="5">
          <sources><datapoint pos="0" key="21"/><datapoint pos="1" key="22"/></sources>
          <targets><datapoint pos="0" key="23"/></targets>
        </component>
        <component name="dst" library="xml" uid="5" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="Out"><entry name="Batch" inpkey="30"><entry name="Id" inpkey="31"/><entry name="PrimaryItem" inpkey="32"><entry name="Code" inpkey="33"/></entry></entry></entry></root>
            <document schema="dst.xsd" outputinstance="dst.xml" instanceroot="{}Out"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="10" to="30"/><edge from="11" to="31"/>
        <edge from="12" to="21"/><edge from="20" to="22"/>
        <edge from="23" to="32"/><edge from="13" to="33"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    let imported = import_strict(&xml_mfd).expect("XML first-items(1) should import cleanly");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());
    let primary_scope = &imported.project.root.children[0].children[0];
    assert_eq!(primary_scope.iteration_output, IterationOutput::First);

    let input = format_xml::from_str(
        "<Root><Batch><Id>B1</Id><Item><Code>C1</Code></Item><Item><Code>C2</Code></Item></Batch><Batch><Id>B2</Id></Batch></Root>",
        &imported.project.source,
    )
    .unwrap();
    let out = engine::run(&imported.project, &input).unwrap();
    let batches = out.field("Batch").and_then(Instance::as_repeated).unwrap();
    assert_eq!(batches.len(), 2);
    assert_eq!(
        batches[0]
            .field("PrimaryItem")
            .and_then(|g| g.field("Code"))
            .and_then(Instance::as_scalar),
        Some(&Value::String("C1".into()))
    );
    assert_eq!(
        batches[1].field("PrimaryItem"),
        Some(&Instance::Group(Vec::new().into()))
    );

    // 2. JSON target non-repeating child object driven by first-items(items, constant(1)).
    dir.write(
        "json-src.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "batches": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "id": { "type": "string" },
          "items": {
            "type": "array",
            "items": {
              "type": "object",
              "properties": {
                "code": { "type": "string" }
              }
            }
          }
        }
      }
    }
  }
}"#,
    );
    dir.write(
        "json-dst.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "batches": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "id": { "type": "string" },
          "primaryItem": {
            "type": "object",
            "properties": {
              "code": { "type": "string" }
            }
          }
        }
      }
    }
  }
}"#,
    );
    let json_mfd = dir.write(
        "json-first.mfd",
        r#"<mapping version="26">
  <component name="map" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="src" library="json" uid="2" kind="31">
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="batches" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="10">
                <entry name="id" type="json-property"><entry name="string" outkey="11"/></entry>
                <entry name="items" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="12">
                  <entry name="code" type="json-property"><entry name="string" outkey="13"/></entry>
                </entry></entry></entry></entry>
              </entry></entry></entry></entry>
            </entry></entry></entry></entry></root>
            <json schema="json-src.schema.json" inputinstance="in.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="3" kind="2">
          <targets><datapoint pos="0" key="20"/></targets>
          <data><constant value="1" datatype="integer"/></data>
        </component>
        <component name="first-items" library="core" uid="4" kind="5">
          <sources><datapoint pos="0" key="21"/><datapoint pos="1" key="22"/></sources>
          <targets><datapoint pos="0" key="23"/></targets>
        </component>
        <component name="dst" library="json" uid="5" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="batches" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" inpkey="30">
                <entry name="id" type="json-property"><entry name="string" inpkey="31"/></entry>
                <entry name="primaryItem" type="json-property"><entry name="object" inpkey="32">
                  <entry name="code" type="json-property"><entry name="string" inpkey="33"/></entry>
                </entry></entry>
              </entry></entry></entry></entry>
            </entry></entry></entry></entry></root>
            <json schema="json-dst.schema.json" outputinstance="out.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="10" to="30"/><edge from="11" to="31"/>
        <edge from="12" to="21"/><edge from="20" to="22"/>
        <edge from="23" to="32"/><edge from="13" to="33"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    let json_imported = import_strict(&json_mfd).expect("JSON first-items(1) should import");
    assert!(
        json_imported.warnings.is_empty(),
        "{:?}",
        json_imported.warnings
    );
    assert!(engine::validate(&json_imported.project).is_empty());

    let j_in = format_json::from_str(
        r#"{"batches":[{"id":"B1","items":[{"code":"X1"},{"code":"X2"}]},{"id":"B2","items":[]}]}"#,
        &json_imported.project.source,
    )
    .unwrap();
    let j_out = engine::run(&json_imported.project, &j_in).unwrap();
    let j_text = format_json::to_string(&json_imported.project.target, &j_out).unwrap();
    let j_val: serde_json::Value = serde_json::from_str(&j_text).unwrap();
    assert_eq!(
        j_val,
        serde_json::json!({
            "batches": [
                {"id": "B1", "primaryItem": {"code": "X1"}},
                {"id": "B2"}
            ]
        })
    );
}

#[test]
fn scalar_filter_and_singleton_kind18_exceptions_lower_and_enforce_runtime_guards() {
    let dir = TempDir::new("kind18_exceptions");
    dir.write(
        "src.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Order"><xs:complexType><xs:sequence>
    <xs:element name="HeaderId" type="xs:string"/>
    <xs:element name="Line" minOccurs="0" maxOccurs="unbounded"><xs:complexType><xs:sequence>
      <xs:element name="Code" type="xs:string"/>
      <xs:element name="Qty" type="xs:integer"/>
      <xs:element name="Note" minOccurs="0" type="xs:string"/>
    </xs:sequence></xs:complexType></xs:element>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#,
    );
    dir.write(
        "dst.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Receipt"><xs:complexType><xs:sequence>
    <xs:element name="HeaderId" type="xs:string"/>
    <xs:element name="LineCount" type="xs:integer"/>
    <xs:element name="Line" minOccurs="0" maxOccurs="unbounded"><xs:complexType><xs:sequence>
      <xs:element name="Code" type="xs:string"/>
      <xs:element name="Qty" type="xs:integer"/>
    </xs:sequence></xs:complexType></xs:element>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#,
    );
    // 3 kind=18 exceptions:
    // 1. Singleton document-level guard: filter(constant(true), count(Order, Line) > 0) -> on-false throws "no lines"
    // 2. Per-item constant(true) guard: filter(constant(true), Line.Qty > 0) -> on-false throws concat("bad qty:", Line.Code)
    // 3. Per-item optional scalar guard: filter(Line.Note, Line.Note != "REJECT") -> on-false throws "bad note"
    let mfd_path = dir.write(
        "exceptions.mfd",
        r#"<mapping version="26">
  <component name="map" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="src" library="xml" uid="2" kind="14">
          <data>
            <root><entry name="Order" outkey="10">
              <entry name="HeaderId" outkey="11"/>
              <entry name="Line" outkey="12">
                <entry name="Code" outkey="13"/>
                <entry name="Qty" outkey="14"/>
                <entry name="Note" outkey="15"/>
              </entry>
            </entry></root>
            <document schema="src.xsd" inputinstance="src.xml" instanceroot="{}Order"/>
          </data>
        </component>
        <component name="constant" library="core" uid="3" kind="2">
          <targets><datapoint pos="0" key="20"/></targets>
          <data><constant value="true" datatype="boolean"/></data>
        </component>
        <component name="constant" library="core" uid="4" kind="2">
          <targets><datapoint pos="0" key="21"/></targets>
          <data><constant value="0" datatype="integer"/></data>
        </component>
        <component name="count" library="core" uid="5" kind="5">
          <sources><datapoint pos="0" key="22"/><datapoint pos="1" key="23"/></sources>
          <targets><datapoint pos="0" key="24"/></targets>
        </component>
        <component name="greater" library="core" uid="6" kind="5">
          <sources><datapoint pos="0" key="25"/><datapoint pos="1" key="26"/></sources>
          <targets><datapoint pos="0" key="27"/></targets>
        </component>
        <component name="filter" library="core" uid="7" kind="3">
          <sources><datapoint pos="0" key="28"/><datapoint pos="1" key="29"/></sources>
          <targets><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></targets>
        </component>
        <component name="constant" library="core" uid="8" kind="2">
          <targets><datapoint pos="0" key="32"/></targets>
          <data><constant value="no lines" datatype="string"/></data>
        </component>
        <component name="require-lines" library="core" uid="9" kind="18">
          <sources><datapoint pos="0" key="33"/><datapoint pos="1" key="34"/></sources>
          <data><exception/></data>
        </component>

        <component name="greater" library="core" uid="10" kind="5">
          <sources><datapoint pos="0" key="40"/><datapoint pos="1" key="41"/></sources>
          <targets><datapoint pos="0" key="42"/></targets>
        </component>
        <component name="filter" library="core" uid="11" kind="3">
          <sources><datapoint pos="0" key="43"/><datapoint pos="1" key="44"/></sources>
          <targets><datapoint pos="0" key="45"/><datapoint pos="1" key="46"/></targets>
        </component>
        <component name="constant" library="core" uid="12" kind="2">
          <targets><datapoint pos="0" key="47"/></targets>
          <data><constant value="bad qty:" datatype="string"/></data>
        </component>
        <component name="concat" library="core" uid="13" kind="5" growable="1">
          <sources><datapoint pos="0" key="48"/><datapoint pos="1" key="49"/></sources>
          <targets><datapoint pos="0" key="50"/></targets>
        </component>
        <component name="require-qty" library="core" uid="14" kind="18">
          <sources><datapoint pos="0" key="51"/><datapoint pos="1" key="52"/></sources>
          <data><exception/></data>
        </component>

        <component name="constant" library="core" uid="15" kind="2">
          <targets><datapoint pos="0" key="60"/></targets>
          <data><constant value="REJECT" datatype="string"/></data>
        </component>
        <component name="not-equal" library="core" uid="16" kind="5">
          <sources><datapoint pos="0" key="61"/><datapoint pos="1" key="62"/></sources>
          <targets><datapoint pos="0" key="63"/></targets>
        </component>
        <component name="filter" library="core" uid="17" kind="3">
          <sources><datapoint pos="0" key="64"/><datapoint pos="1" key="65"/></sources>
          <targets><datapoint pos="0" key="66"/><datapoint pos="1" key="67"/></targets>
        </component>
        <component name="constant" library="core" uid="18" kind="2">
          <targets><datapoint pos="0" key="68"/></targets>
          <data><constant value="bad note" datatype="string"/></data>
        </component>
        <component name="reject-note" library="core" uid="19" kind="18">
          <sources><datapoint pos="0" key="69"/><datapoint pos="1" key="70"/></sources>
          <data><exception/></data>
        </component>

        <component name="filter" library="core" uid="20" kind="3">
          <sources><datapoint pos="0" key="71"/><datapoint pos="1" key="72"/></sources>
          <targets><datapoint pos="0" key="73"/><datapoint pos="1"/></targets>
        </component>
        <component name="filter" library="core" uid="21" kind="3">
          <sources><datapoint pos="0" key="74"/><datapoint pos="1" key="75"/></sources>
          <targets><datapoint pos="0" key="76"/><datapoint pos="1"/></targets>
        </component>
        <component name="filter" library="core" uid="22" kind="3">
          <sources><datapoint pos="0" key="77"/><datapoint pos="1" key="78"/></sources>
          <targets><datapoint pos="0" key="79"/><datapoint pos="1"/></targets>
        </component>

        <component name="dst" library="xml" uid="30" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="Receipt">
              <entry name="HeaderId" inpkey="80"/>
              <entry name="LineCount" inpkey="81"/>
              <entry name="Line" inpkey="82">
                <entry name="Code" inpkey="83"/>
                <entry name="Qty" inpkey="84"/>
              </entry>
            </entry></root>
            <document schema="dst.xsd" outputinstance="dst.xml" instanceroot="{}Receipt"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="10" to="22"/><edge from="12" to="23"/>
        <edge from="24" to="25"/><edge from="21" to="26"/>
        <edge from="20" to="28"/><edge from="27" to="29"/>
        <edge from="31" to="33"/><edge from="32" to="34"/>
        <edge from="14" to="40"/><edge from="21" to="41"/>
        <edge from="20" to="43"/><edge from="42" to="44"/>
        <edge from="46" to="51"/><edge from="47" to="48"/><edge from="13" to="49"/><edge from="50" to="52"/>
        <edge from="15" to="61"/><edge from="60" to="62"/>
        <edge from="15" to="64"/><edge from="63" to="65"/>
        <edge from="67" to="69"/><edge from="68" to="70"/>
        <!-- Connect the on-true guard branches as opposite filter branch consumers -->
        <edge from="12" to="71"/><edge from="30" to="72"/>
        <edge from="12" to="74"/><edge from="45" to="75"/>
        <edge from="12" to="77"/><edge from="66" to="78"/>
        <edge from="11" to="80"/><edge from="24" to="81"/>
        <edge from="12" to="82"/><edge from="13" to="83"/><edge from="14" to="84"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path).expect("scalar/singleton exceptions should import");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());
    assert_eq!(imported.project.failure_rules.len(), 3);
    assert_eq!(
        imported.project.failure_rules[0].iteration,
        FailureIteration::Source {
            collection: Vec::new()
        }
    );
    assert!(matches!(
        imported.project.failure_rules[0].selection,
        FailureSelection::WhenFalse { .. }
    ));
    assert_eq!(
        imported.project.failure_rules[1].iteration,
        FailureIteration::Source {
            collection: vec!["Line".into()]
        }
    );
    assert_eq!(
        imported.project.failure_rules[2].iteration,
        FailureIteration::Source {
            collection: vec!["Line".into()]
        }
    );
    assert!(matches!(
        imported.project.failure_rules[2].selection,
        FailureSelection::WhenTrue { .. }
    ));

    // Happy path with absent optional Note (must NOT trigger rule 3) and OK Note.
    let ok_xml = "<Order><HeaderId>H1</HeaderId><Line><Code>A</Code><Qty>2</Qty></Line><Line><Code>B</Code><Qty>5</Qty><Note>OK</Note></Line></Order>";
    let ok_out = engine::run(
        &imported.project,
        &format_xml::from_str(ok_xml, &imported.project.source).unwrap(),
    )
    .unwrap();
    assert_eq!(
        ok_out.field("LineCount").and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );

    // Rule 1: singleton root exception fires on 0 lines.
    let empty_err = engine::run(
        &imported.project,
        &format_xml::from_str(
            "<Order><HeaderId>H1</HeaderId></Order>",
            &imported.project.source,
        )
        .unwrap(),
    )
    .unwrap_err();
    assert_eq!(
        empty_err,
        EngineError::MappingFailure {
            rule: 1,
            message: Some("no lines".into())
        }
    );

    // Rule 2: per-item constant(true) exception fires with item-scoped message.
    let qty_err = engine::run(
        &imported.project,
        &format_xml::from_str(
            "<Order><HeaderId>H1</HeaderId><Line><Code>A</Code><Qty>2</Qty></Line><Line><Code>B</Code><Qty>0</Qty></Line></Order>",
            &imported.project.source,
        )
        .unwrap(),
    )
    .unwrap_err();
    assert_eq!(
        qty_err,
        EngineError::MappingFailure {
            rule: 2,
            message: Some("bad qty:B".into())
        }
    );

    // Rule 3: optional scalar-guarded exception fires only when Note is present and equals "REJECT".
    let note_err = engine::run(
        &imported.project,
        &format_xml::from_str(
            "<Order><HeaderId>H1</HeaderId><Line><Code>A</Code><Qty>2</Qty><Note>REJECT</Note></Line></Order>",
            &imported.project.source,
        )
        .unwrap(),
    )
    .unwrap_err();
    assert_eq!(
        note_err,
        EngineError::MappingFailure {
            rule: 3,
            message: Some("bad note".into())
        }
    );
}

#[test]
fn negative_refusal_controls_block_non_invariant_groupby_and_unsafe_exceptions() {
    let dir = TempDir::new("negative_refusals");
    dir.write("source.schema.json", DISPATCH_SOURCE_SCHEMA);
    dir.write("working.schema.json", WORKING_SCHEMA);
    dir.write("summary.xsd", SUMMARY_TARGET_XSD);

    // 1. Non-group-invariant predicate on a grouped variable (filtering GroupsCopy by `firstSku`,
    //    which can differ across rows in the same `(packageKey, category)` group) MUST REFUSE.
    let non_inv_filter = grouped_counts_mfd().replace(
        r#"<vertex vertexkey="374"><edges><edge vertexkey="401"/></edges></vertex>"#,
        r#"<vertex vertexkey="380"><edges><edge vertexkey="401"/></edges></vertex>"#,
    );
    let non_inv_path = dir.write("non-inv-filter.mfd", &non_inv_filter);
    assert!(
        import_strict(&non_inv_path).is_err(),
        "non-group-invariant filter on grouped variable must refuse"
    );

    // 2. Non-group-invariant distinct-values over a grouped variable (`firstSku`) MUST REFUSE.
    let non_inv_distinct = grouped_counts_mfd().replace(
        r#"<vertex vertexkey="378"><edges><edge vertexkey="405"/><edge vertexkey="530"/></edges></vertex>"#,
        r#"<vertex vertexkey="378"><edges><edge vertexkey="405"/></edges></vertex>
          <vertex vertexkey="380"><edges><edge vertexkey="530"/></edges></vertex>"#,
    );
    let non_inv_distinct_path = dir.write("non-inv-distinct.mfd", &non_inv_distinct);
    assert!(
        import_strict(&non_inv_distinct_path).is_err(),
        "non-group-invariant distinct-values over grouped variable must refuse"
    );

    // 2b. Nested `position(packages)` WITHOUT enclosing `position(dispatches)` in the
    //     group-by key does NOT uniquely identify `dispatches` (two dispatches can both
    //     have a package at position 1), so filtering by `dispatchCode` MUST REFUSE.
    let ungrounded_pos = grouped_counts_mfd().replace(
        r#"<vertex vertexkey="212"><edges><edge vertexkey="305"/></edges></vertex>"#,
        r#"<vertex vertexkey="208"><edges><edge vertexkey="305"/></edges></vertex>"#,
    );
    let ungrounded_pos_path = dir.write("ungrounded-pos.mfd", &ungrounded_pos);
    assert!(
        import_strict(&ungrounded_pos_path).is_err(),
        "nested position without enclosing repeating position must not prove parent frame invariance"
    );

    // 3. Exception predicate crossing an unrelated repeating sibling collection MUST REFUSE.
    dir.write(
        "siblings.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Doc"><xs:complexType><xs:sequence>
    <xs:element name="Left" minOccurs="0" maxOccurs="unbounded"><xs:complexType><xs:sequence><xs:element name="V" type="xs:string"/></xs:sequence></xs:complexType></xs:element>
    <xs:element name="Right" minOccurs="0" maxOccurs="unbounded"><xs:complexType><xs:sequence><xs:element name="V" type="xs:string"/></xs:sequence></xs:complexType></xs:element>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#,
    );
    dir.write(
        "out.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Out"><xs:complexType><xs:sequence><xs:element name="Flag" type="xs:string"/></xs:sequence></xs:complexType></xs:element>
</xs:schema>"#,
    );
    let sibling_exc = dir.write(
        "sibling-exc.mfd",
        r#"<mapping version="26">
  <component name="map" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="src" library="xml" uid="2" kind="14">
          <data>
            <root><entry name="Doc">
              <entry name="Left" outkey="10"><entry name="V" outkey="11"/></entry>
              <entry name="Right" outkey="12"><entry name="V" outkey="13"/></entry>
            </entry></root>
            <document schema="siblings.xsd" inputinstance="s.xml" instanceroot="{}Doc"/>
          </data>
        </component>
        <component name="constant" library="core" uid="3" kind="2">
          <targets><datapoint pos="0" key="20"/></targets>
          <data><constant value="true" datatype="boolean"/></data>
        </component>
        <component name="equal" library="core" uid="4" kind="5">
          <sources><datapoint pos="0" key="21"/><datapoint pos="1" key="22"/></sources>
          <targets><datapoint pos="0" key="23"/></targets>
        </component>
        <component name="filter" library="core" uid="5" kind="3">
          <sources><datapoint pos="0" key="24"/><datapoint pos="1" key="25"/></sources>
          <targets><datapoint pos="0" key="26"/><datapoint pos="1" key="27"/></targets>
        </component>
        <component name="bad-exc" library="core" uid="6" kind="18">
          <sources><datapoint pos="0" key="28"/><datapoint pos="1"/></sources>
          <data><exception/></data>
        </component>
        <component name="filter" library="core" uid="7" kind="3">
          <sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources>
          <targets><datapoint pos="0" key="32"/><datapoint pos="1"/></targets>
        </component>
        <component name="dst" library="xml" uid="8" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="Out"><entry name="Flag" inpkey="40"/></entry></root>
            <document schema="out.xsd" outputinstance="o.xml" instanceroot="{}Out"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="11" to="21"/><edge from="13" to="22"/>
        <edge from="20" to="24"/><edge from="23" to="25"/>
        <edge from="27" to="28"/>
        <edge from="10" to="30"/><edge from="26" to="31"/>
        <edge from="11" to="40"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    let sibling_imported = mfd::import(&sibling_exc).unwrap();
    assert!(sibling_imported.project.failure_rules.is_empty());
    assert!(
        sibling_imported
            .warnings
            .iter()
            .any(|w| w.contains("multiple unrelated repeating collections")),
        "{:?}",
        sibling_imported.warnings
    );
    assert!(import_strict(&sibling_exc).is_err());
}
