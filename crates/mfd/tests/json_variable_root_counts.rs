use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use ir::{Instance, Value};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ferrule_json_var_root_counts_{label}_{}_{}",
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

const NESTED_SOURCE_SCHEMA: &str = r#"{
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

const WORKING_VAR_SCHEMA: &str = r##"{
  "type": "object",
  "definitions": {
    "detailRow": {
      "type": "object",
      "properties": {
        "packageKey": { "type": "string" },
        "sku": { "type": "string" }
      }
    },
    "groupRow": {
      "type": "object",
      "properties": {
        "groupKey": { "type": "string" }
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
        <xs:element name="RowCount" type="xs:integer"/>
        <xs:element name="DistinctPackageCount" type="xs:integer"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#;

#[test]
fn compute_when_once_json_array_variable_counts_rows_and_distinct_position_keys() {
    let dir = TempDir::new("compute_when_once_counts");
    dir.write("source.schema.json", NESTED_SOURCE_SCHEMA);
    dir.write("working.schema.json", WORKING_VAR_SCHEMA);
    dir.write("summary.xsd", SUMMARY_TARGET_XSD);
    let mfd_path = dir.write(
        "design.mfd",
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
                                              <entry name="sku" type="json-property"><entry name="string" outkey="109"/></entry>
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
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="array" outkey="300">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="301" outkey="302">
                      <entry name="packageKey" type="json-property"><entry name="string" inpkey="303" outkey="304"/></entry>
                      <entry name="sku" type="json-property"><entry name="string" inpkey="305" outkey="306"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/>
                <entry name="object"/>
                <entry name="rows" type="json-property"/>
                <entry name="array"/>
              </root>
            </parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="count" library="core" uid="40" kind="5">
          <sources><datapoint pos="0" key="400"/><datapoint pos="1" key="401"/></sources>
          <targets><datapoint pos="0" key="402"/></targets>
        </component>
        <component name="distinct-values" library="core" uid="41" kind="5">
          <sources><datapoint pos="0" key="410"/></sources>
          <targets><datapoint pos="0" key="411"/></targets>
        </component>
        <component name="count" library="core" uid="42" kind="5">
          <sources><datapoint pos="0" key="420"/><datapoint pos="1" key="421"/></sources>
          <targets><datapoint pos="0" key="422"/></targets>
        </component>

        <component name="Summary" library="xml" uid="50" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Summary">
                    <entry name="RowCount" inpkey="500"/>
                    <entry name="DistinctPackageCount" inpkey="501"/>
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
          <vertex vertexkey="100"><edges><edge vertexkey="400"/><edge vertexkey="420"/></edges></vertex>
          <vertex vertexkey="101"><edges><edge vertexkey="200"/></edges></vertex>
          <vertex vertexkey="201"><edges><edge vertexkey="202"/></edges></vertex>
          <vertex vertexkey="203"><edges><edge vertexkey="209"/></edges></vertex>
          <vertex vertexkey="204"><edges><edge vertexkey="210"/></edges></vertex>
          <vertex vertexkey="104"><edges><edge vertexkey="205"/></edges></vertex>
          <vertex vertexkey="206"><edges><edge vertexkey="207"/></edges></vertex>
          <vertex vertexkey="208"><edges><edge vertexkey="211"/></edges></vertex>
          <vertex vertexkey="108"><edges><edge vertexkey="301"/></edges></vertex>
          <vertex vertexkey="212"><edges><edge vertexkey="303"/></edges></vertex>
          <vertex vertexkey="109"><edges><edge vertexkey="305"/></edges></vertex>
          <vertex vertexkey="302"><edges><edge vertexkey="401"/></edges></vertex>
          <vertex vertexkey="304"><edges><edge vertexkey="410"/></edges></vertex>
          <vertex vertexkey="411"><edges><edge vertexkey="421"/></edges></vertex>
          <vertex vertexkey="402"><edges><edge vertexkey="500"/></edges></vertex>
          <vertex vertexkey="422"><edges><edge vertexkey="501"/></edges></vertex>
        </vertices>
      </graph>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(
        engine::validate(&imported.project).is_empty(),
        "{:?}",
        engine::validate(&imported.project)
    );
    let lowered = codegen::lower(&imported.project).expect("shared lowering should succeed");
    assert!(
        codegen_rust::emit(
            &lowered,
            &codegen_rust::Options {
                package_name: "detail_row_counts".into(),
                runtime_dependency: codegen_rust::RuntimeDependency::Path(
                    "../codegen-runtime".into()
                ),
            },
        )
        .is_ok()
    );
    assert!(codegen_csharp::emit(&lowered).is_ok());

    for (payload, expected_rows, expected_distinct) in [
        (
            r#"{"dispatches":[{"code":"D1","packages":[{"tag":"P1","lines":[{"sku":"A"},{"sku":"B"}]},{"tag":"P2","lines":[{"sku":"C"}]}]},{"code":"D2","packages":[{"tag":"P3","lines":[]},{"tag":"P4","lines":[{"sku":"D"}]}]}]}"#,
            4_i64,
            3_i64,
        ),
        (
            r#"{"dispatches":[{"code":"D1","packages":[{"tag":"P1","lines":[]}]}]}"#,
            0_i64,
            0_i64,
        ),
        (r#"{"dispatches":[]}"#, 0_i64, 0_i64),
    ] {
        let source = format_json::from_str(payload, &imported.project.source).unwrap();
        let output = engine::run(&imported.project, &source).unwrap();
        assert_eq!(
            output.field("RowCount").and_then(Instance::as_scalar),
            Some(&Value::Int(expected_rows)),
            "{payload}"
        );
        assert_eq!(
            output
                .field("DistinctPackageCount")
                .and_then(Instance::as_scalar),
            Some(&Value::Int(expected_distinct)),
            "{payload}"
        );
    }
}

#[test]
fn compute_when_once_json_array_variable_refuses_array_port_and_filtered_driver() {
    let dir = TempDir::new("compute_when_once_refusals");
    dir.write("source.schema.json", NESTED_SOURCE_SCHEMA);
    dir.write("working.schema.json", WORKING_VAR_SCHEMA);
    dir.write("summary.xsd", SUMMARY_TARGET_XSD);

    // 1. Filtering the repeating driver into a JSON array-rooted variable that
    // also has descendant scalar inputs must still refuse under filtered-count
    // soundness instead of dropping the filter.
    let filtered_path = dir.write(
        "filtered.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Dispatches" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" outkey="100">
                <entry name="dispatches" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="102">
                  <entry name="code" type="json-property"><entry name="string" outkey="103"/></entry>
                </entry></entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="source.schema.json" inputinstance="source.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="11" kind="2">
          <targets><datapoint pos="0" key="110"/></targets>
          <data><constant value="D1" datatype="string"/></data>
        </component>
        <component name="equal" library="core" uid="12" kind="5">
          <sources><datapoint pos="0" key="120"/><datapoint pos="1" key="121"/></sources>
          <targets><datapoint pos="0" key="122"/></targets>
        </component>
        <component name="filter" library="core" uid="13" kind="3">
          <sources><datapoint pos="0" key="130"/><datapoint pos="1" key="131"/></sources>
          <targets><datapoint pos="0" key="132"/><datapoint pos="1"/></targets>
        </component>
        <component name="DetailRows" library="json" uid="30" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" outkey="300">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="301" outkey="302">
                      <entry name="sku" type="json-property"><entry name="string" inpkey="305" outkey="306"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root><entry name="root"/><entry name="object"/><entry name="rows" type="json-property"/><entry name="array"/></root>
            </parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>
        <component name="count" library="core" uid="40" kind="5">
          <sources><datapoint pos="0" key="400"/><datapoint pos="1" key="401"/></sources>
          <targets><datapoint pos="0" key="402"/></targets>
        </component>
        <component name="Summary" library="xml" uid="50" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Summary">
              <entry name="RowCount" inpkey="500"/>
              <entry name="DistinctPackageCount" inpkey="501"/>
            </entry></entry></entry></root>
            <document schema="summary.xsd" outputinstance="summary.xml" instanceroot="{}Summary"/>
          </data>
        </component>
      </children>
      <graph><vertices>
        <vertex vertexkey="100"><edges><edge vertexkey="400"/></edges></vertex>
        <vertex vertexkey="102"><edges><edge vertexkey="130"/></edges></vertex>
        <vertex vertexkey="103"><edges><edge vertexkey="120"/><edge vertexkey="305"/></edges></vertex>
        <vertex vertexkey="110"><edges><edge vertexkey="121"/></edges></vertex>
        <vertex vertexkey="122"><edges><edge vertexkey="131"/></edges></vertex>
        <vertex vertexkey="132"><edges><edge vertexkey="301"/></edges></vertex>
        <vertex vertexkey="302"><edges><edge vertexkey="401"/></edges></vertex>
        <vertex vertexkey="402"><edges><edge vertexkey="500"/><edge vertexkey="501"/></edges></vertex>
      </vertices></graph>
    </structure>
  </component>
</mapping>"#,
    );
    assert!(
        import_strict(&filtered_path).is_err(),
        "filtered driver into JSON array variable must refuse rather than drop the filter"
    );

    // 2. Counting the `array` container output port (`300`) instead of `object`
    // (`302`) must not silently lower as an item count.
    let array_port_path = dir.write(
        "array_port.mfd",
        &std::fs::read_to_string(&filtered_path)
            .unwrap()
            .replace(r#"<edge vertexkey="130"/>"#, r#"<edge vertexkey="301"/>"#)
            .replace(
                r#"<vertex vertexkey="132"><edges><edge vertexkey="301"/></edges></vertex>"#,
                "",
            )
            .replace(r#"<vertex vertexkey="302">"#, r#"<vertex vertexkey="300">"#),
    );
    assert!(
        import_strict(&array_port_path).is_err(),
        "array container output port on JSON array variable must not lower as item count"
    );

    // 3. Driving the `array` container input port directly (`inpkey="301"` on
    // `array`) and counting `array` output (`300`) must also refuse.
    let array_to_array_path = dir.write(
        "array_to_array.mfd",
        &std::fs::read_to_string(&array_port_path)
            .unwrap()
            .replace(
                r#"<entry name="array" outkey="300">"#,
                r#"<entry name="array" inpkey="301" outkey="300">"#,
            )
            .replace(
                r#"<entry name="object" inpkey="301" outkey="302">"#,
                r#"<entry name="object" outkey="302">"#,
            ),
    );
    assert!(
        import_strict(&array_to_array_path).is_err(),
        "array-to-array container ports on JSON array variable must not lower as item count"
    );
}

#[test]
fn group_by_through_compute_when_once_json_array_variable_reports_group_by_diagnostic() {
    let dir = TempDir::new("group_by_json_var_count");
    dir.write("source.schema.json", NESTED_SOURCE_SCHEMA);
    dir.write("working.schema.json", WORKING_VAR_SCHEMA);
    dir.write("summary.xsd", SUMMARY_TARGET_XSD);
    let mfd_path = dir.write(
        "grouped.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Dispatches" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" outkey="100">
                <entry name="dispatches" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="102">
                  <entry name="code" type="json-property"><entry name="string" outkey="103"/></entry>
                </entry></entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="source.schema.json" inputinstance="source.json"/>
          </data>
        </component>
        <component name="group-by" library="core" uid="15" kind="5">
          <sources><datapoint pos="0" key="150"/><datapoint pos="1" key="151"/></sources>
          <targets><datapoint pos="0" key="152"/><datapoint pos="1" key="153"/></targets>
        </component>
        <component name="Groups" library="json" uid="30" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" outkey="300">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="301" outkey="302">
                      <entry name="groupKey" type="json-property"><entry name="string" inpkey="303" outkey="304"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root><entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/></root>
            </parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>
        <component name="EarlierGroups" library="json" uid="31" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" inpkey="310">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="311" outkey="312">
                      <entry name="groupKey" type="json-property"><entry name="string" inpkey="313" outkey="314"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root><entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/></root>
            </parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>
        <component name="equal" library="core" uid="32" kind="5">
          <sources><datapoint pos="0" key="320"/><datapoint pos="1" key="321"/></sources>
          <targets><datapoint pos="0" key="322"/></targets>
        </component>
        <component name="filter" library="core" uid="33" kind="3">
          <sources><datapoint pos="0" key="330"/><datapoint pos="1" key="331"/></sources>
          <targets><datapoint pos="0" key="332"/><datapoint pos="1"/></targets>
        </component>
        <component name="count" library="core" uid="40" kind="5">
          <sources><datapoint pos="0" key="400"/><datapoint pos="1" key="401"/></sources>
          <targets><datapoint pos="0" key="402"/></targets>
        </component>
        <component name="Summary" library="xml" uid="50" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Summary">
              <entry name="RowCount" inpkey="500"/>
              <entry name="DistinctPackageCount" inpkey="501"/>
            </entry></entry></entry></root>
            <document schema="summary.xsd" outputinstance="summary.xml" instanceroot="{}Summary"/>
          </data>
        </component>
      </children>
      <graph><vertices>
        <vertex vertexkey="102"><edges><edge vertexkey="150"/></edges></vertex>
        <vertex vertexkey="103"><edges><edge vertexkey="151"/></edges></vertex>
        <vertex vertexkey="152"><edges><edge vertexkey="301"/></edges></vertex>
        <vertex vertexkey="153"><edges><edge vertexkey="303"/></edges></vertex>
        <vertex vertexkey="300"><edges><edge vertexkey="310"/></edges></vertex>
        <vertex vertexkey="302"><edges><edge vertexkey="311"/><edge vertexkey="400"/></edges></vertex>
        <vertex vertexkey="304"><edges><edge vertexkey="313"/><edge vertexkey="321"/></edges></vertex>
        <vertex vertexkey="312"><edges><edge vertexkey="330"/></edges></vertex>
        <vertex vertexkey="314"><edges><edge vertexkey="320"/></edges></vertex>
        <vertex vertexkey="322"><edges><edge vertexkey="331"/></edges></vertex>
        <vertex vertexkey="332"><edges><edge vertexkey="401"/></edges></vertex>
        <vertex vertexkey="402"><edges><edge vertexkey="500"/><edge vertexkey="501"/></edges></vertex>
      </vertices></graph>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = mfd::import(&mfd_path).unwrap();
    assert!(
        imported.warnings.iter().any(|w| {
            w.contains(
                "group-by output requires a distinct-group count, but scalar grouped reduction is unsupported",
            )
        }),
        "expected distinct-group count diagnostic, got {:?}",
        imported.warnings
    );
    assert!(
        !imported
            .warnings
            .iter()
            .any(|w| w.contains("unsupported root selection")),
        "compute-when=once JSON array variables should register cleanly: {:?}",
        imported.warnings
    );
    match import_strict(&mfd_path) {
        Err(mfd::MfdError::IncompatibleImport(report)) => assert!(!report.executable),
        Err(other) => panic!("expected IncompatibleImport for group-by count, got {other}"),
        Ok(_) => panic!("group-by count must not be admitted as executable"),
    }

    // Counting `distinct-values(string(...))` over a group-by-derived variable
    // must refuse publication in both profiles under physical filtered-count
    // authority rather than publishing an unsupported distinct count.
    let distinct_path = dir.write(
        "grouped_distinct.mfd",
        &std::fs::read_to_string(&mfd_path)
            .unwrap()
            .replace(
                r#"<component name="count" library="core" uid="40" kind="5">"#,
                r#"<component name="string" library="core" uid="34" kind="5">
          <sources><datapoint pos="0" key="340"/></sources>
          <targets><datapoint pos="0" key="341"/></targets>
        </component>
        <component name="distinct-values" library="core" uid="35" kind="5">
          <sources><datapoint pos="0" key="350"/></sources>
          <targets><datapoint pos="0" key="351"/></targets>
        </component>
        <component name="count" library="core" uid="40" kind="5">"#,
            )
            .replace(
                r#"<vertex vertexkey="314"><edges><edge vertexkey="320"/></edges></vertex>"#,
                r#"<vertex vertexkey="314"><edges><edge vertexkey="320"/><edge vertexkey="340"/></edges></vertex>"#,
            )
            .replace(
                r#"<vertex vertexkey="332"><edges><edge vertexkey="401"/></edges></vertex>"#,
                r#"<vertex vertexkey="341"><edges><edge vertexkey="350"/></edges></vertex>
        <vertex vertexkey="351"><edges><edge vertexkey="401"/></edges></vertex>"#,
            ),
    );
    for profile in [
        mfd::ImportProfile::default(),
        mfd::ImportProfile::Executable,
    ] {
        match mfd::import_with_profile(
            &distinct_path,
            &mfd::ImportOptions::default().with_package_root(distinct_path.parent().unwrap()),
            profile,
        ) {
            Err(mfd::MfdError::UnsupportedImport(reason)) => assert!(
                reason.contains("physical filtered count"),
                "unexpected refusal reason: {reason}"
            ),
            Err(other) => {
                panic!("expected UnsupportedImport for group-by distinct-values count, got {other}")
            }
            Ok(_) => panic!("group-by distinct-values count must not publish a project"),
        }
    }
}
