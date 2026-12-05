use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use ir::{Instance, Value};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ferrule_count_outer_nullable_transitive_{label}_{}_{}",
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
fn non_repeating_child_outer_context_and_unkeyed_filter_target_pin_count_accurately() {
    let dir = TempDir::new("non_repeating_outer");
    dir.write(
        "envelopes.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "envelopes": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "detail": {
            "type": ["object", "null"],
            "properties": {
              "docId": { "type": ["string", "null"] },
              "stops": {
                "type": "array",
                "items": {
                  "type": "object",
                  "properties": {
                    "code": { "type": ["string", "null"] }
                  }
                }
              }
            }
          }
        }
      }
    }
  },
  "required": ["envelopes"]
}"#,
    );
    dir.write(
        "ref.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "entries": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "docId": { "type": "string" }
        },
        "required": ["docId"]
      }
    }
  },
  "required": ["entries"]
}"#,
    );
    dir.write(
        "mat.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Root">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Envelope" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Detail" minOccurs="0">
                <xs:complexType>
                  <xs:sequence>
                    <xs:element name="DocId" type="xs:string" minOccurs="0"/>
                    <xs:element name="Stop" minOccurs="0" maxOccurs="unbounded">
                      <xs:complexType>
                        <xs:sequence>
                          <xs:element name="Code" type="xs:string" minOccurs="0"/>
                        </xs:sequence>
                      </xs:complexType>
                    </xs:element>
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
        "out.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Report">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Row" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="RefMatches" type="xs:integer"/>
              <xs:element name="StopCount" type="xs:integer"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );

    let mfd_path = dir.write(
        "map.mfd",
        r#"<?xml version="1.0" encoding="UTF-8"?>
<mapping version="26">
  <component name="defaultmap" uid="1">
    <structure>
      <children>
        <component name="Envelopes" library="json" uid="2" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object" outkey="10">
                      <entry name="envelopes" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="11">
                              <entry name="detail" type="json-property">
                                <entry name="object" outkey="12">
                                  <entry name="docId" type="json-property"><entry name="string" outkey="13"/></entry>
                                  <entry name="stops" type="json-property">
                                    <entry name="array">
                                      <entry name="item" type="json-item">
                                        <entry name="object" outkey="14">
                                          <entry name="code" type="json-property"><entry name="string" outkey="15"/></entry>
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
            <json schema="envelopes.schema.json" inputinstance="envelopes.json"/>
          </data>
        </component>
        <component name="RefData" library="json" uid="3" kind="31">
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
                              <entry name="docId" type="json-property"><entry name="string" outkey="21"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="ref.schema.json" inputinstance="ref.json"/>
          </data>
        </component>
        <component name="Materialized" library="xml" uid="4" kind="14">
          <data>
            <root>
              <entry name="document">
                <entry name="Root" inpkey="30" outkey="35">
                  <entry name="Envelope" inpkey="31" outkey="36">
                    <entry name="Detail" inpkey="32" outkey="37">
                      <entry name="DocId" inpkey="33" outkey="38"/>
                      <entry name="Stop" inpkey="34" outkey="39">
                        <entry name="Code" inpkey="40" outkey="41"/>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="mat.xsd" instanceroot="{}Root"/>
            <parameter usageKind="variable"/>
          </data>
        </component>
        <component name="equal" library="core" uid="5" kind="5">
          <sources><datapoint pos="0" key="50"/><datapoint pos="1" key="51"/></sources>
          <targets><datapoint pos="0" key="52"/></targets>
        </component>
        <component name="filter" library="core" uid="6" kind="3">
          <sources><datapoint pos="0" key="53"/><datapoint pos="1" key="54"/></sources>
          <targets><datapoint pos="0" key="55"/><datapoint pos="1"/></targets>
        </component>
        <component name="count" library="core" uid="7" kind="5">
          <sources><datapoint pos="0" key="56"/><datapoint pos="1" key="57"/></sources>
          <targets><datapoint pos="0" key="58"/></targets>
        </component>
        <component name="count" library="core" uid="8" kind="5">
          <sources><datapoint pos="0" key="60"/><datapoint pos="1" key="61"/></sources>
          <targets><datapoint pos="0" key="62"/></targets>
        </component>
        <component name="Out" library="xml" uid="9" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Report">
                    <entry name="Row" inpkey="70">
                      <entry name="RefMatches" inpkey="71"/>
                      <entry name="StopCount" inpkey="72"/>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="out.xsd" outputinstance="out.xml" instanceroot="{}Report"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="10" to="30"/>
        <edge from="11" to="31"/>
        <edge from="12" to="32"/>
        <edge from="13" to="33"/>
        <edge from="14" to="34"/>
        <edge from="15" to="40"/>
        <edge from="21" to="50"/>
        <edge from="38" to="51"/>
        <edge from="20" to="53"/>
        <edge from="52" to="54"/>
        <edge from="37" to="56"/>
        <edge from="55" to="57"/>
        <edge from="37" to="60"/>
        <edge from="39" to="61"/>
        <edge from="11" to="70"/>
        <edge from="58" to="71"/>
        <edge from="62" to="72"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path)
        .expect("non-repeating child outer context and unkeyed filter pin should import");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let issues = engine::validate(&imported.project);
    assert!(issues.is_empty(), "{issues:?}");

    let primary = format_json::from_str(
        r#"{"envelopes":[
          {"detail":{"docId":"D1","stops":[{"code":"S1"},{"code":"S2"}]}},
          {"detail":{"docId":"D2","stops":[]}},
          {"detail":{"docId":"D3","stops":[{"code":"S3"}]}}
        ]}"#,
        &imported.project.source,
    )
    .unwrap();
    let ref_source = imported
        .project
        .extra_sources
        .iter()
        .find(|s| s.name == "RefData")
        .unwrap();
    let ref_inst = format_json::from_str(
        r#"{"entries":[{"docId":"D1"},{"docId":"D1"},{"docId":"D3"}]}"#,
        &ref_source.schema,
    )
    .unwrap();
    let output = engine::run_with_sources(
        &imported.project,
        &primary,
        vec![("RefData".into(), ref_inst)],
    )
    .unwrap();
    let rows = output.field("Row").and_then(Instance::as_repeated).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0].field("RefMatches").and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );
    assert_eq!(
        rows[0].field("StopCount").and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );
    assert_eq!(
        rows[1].field("RefMatches").and_then(Instance::as_scalar),
        Some(&Value::Int(0))
    );
    assert_eq!(
        rows[1].field("StopCount").and_then(Instance::as_scalar),
        Some(&Value::Int(0))
    );
    assert_eq!(
        rows[2].field("RefMatches").and_then(Instance::as_scalar),
        Some(&Value::Int(1))
    );
    assert_eq!(
        rows[2].field("StopCount").and_then(Instance::as_scalar),
        Some(&Value::Int(1))
    );

    // Negative control: using the non-repeating child outer context at the
    // non-enclosing document root must still refuse.
    let bad_root_mfd = dir.write(
        "bad-root-outer.mfd",
        &std::fs::read_to_string(&mfd_path)
            .unwrap()
            .replace(r#"<entry name="Row" inpkey="70">"#, r#"<entry name="Row">"#)
            .replace(r#"<edge from="11" to="70"/>"#, ""),
    );
    assert!(import_strict(&bad_root_mfd).is_err());
}

#[test]
fn nullable_json_scalar_distinct_values_excludes_null_and_absent_items() {
    let dir = TempDir::new("nullable_distinct");
    dir.write(
        "items.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "items": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "wrapper": {
            "type": ["object", "null"],
            "properties": {
              "tag": { "type": ["string", "null"] }
            }
          }
        }
      }
    }
  },
  "required": ["items"]
}"#,
    );
    dir.write(
        "mat.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Root">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Item" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Wrapper" minOccurs="0">
                <xs:complexType>
                  <xs:sequence>
                    <xs:element name="Tag" type="xs:string" minOccurs="0"/>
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
        "summary.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Summary">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="ViaVariable" type="xs:integer"/>
        <xs:element name="DirectNullable" type="xs:integer"/>
        <xs:element name="FilteredNonBlank" type="xs:integer"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );

    let mfd_path = dir.write(
        "map.mfd",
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
                      <entry name="items" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="11">
                              <entry name="wrapper" type="json-property">
                                <entry name="object" outkey="12">
                                  <entry name="tag" type="json-property"><entry name="string" outkey="13"/></entry>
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
            <json schema="items.schema.json" inputinstance="items.json"/>
          </data>
        </component>
        <component name="Mat" library="xml" uid="3" kind="14">
          <data>
            <root>
              <entry name="document">
                <entry name="Root" inpkey="20" outkey="24">
                  <entry name="Item" inpkey="21" outkey="25">
                    <entry name="Wrapper" inpkey="22" outkey="26">
                      <entry name="Tag" inpkey="23" outkey="27"/>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="mat.xsd" instanceroot="{}Root"/>
            <parameter usageKind="variable"/>
          </data>
        </component>
        <component name="distinct-values" library="core" uid="4" kind="5">
          <sources><datapoint pos="0" key="30"/></sources>
          <targets><datapoint pos="0" key="31"/></targets>
        </component>
        <component name="count" library="core" uid="5" kind="5">
          <sources><datapoint pos="0" key="32"/><datapoint pos="1" key="33"/></sources>
          <targets><datapoint pos="0" key="34"/></targets>
        </component>
        <component name="distinct-values" library="core" uid="6" kind="5">
          <sources><datapoint pos="0" key="40"/></sources>
          <targets><datapoint pos="0" key="41"/></targets>
        </component>
        <component name="count" library="core" uid="7" kind="5">
          <sources><datapoint pos="0" key="42"/><datapoint pos="1" key="43"/></sources>
          <targets><datapoint pos="0" key="44"/></targets>
        </component>
        <component name="normalize-space" library="core" uid="8" kind="5">
          <sources><datapoint pos="0" key="50"/></sources>
          <targets><datapoint pos="0" key="51"/></targets>
        </component>
        <component name="constant" library="core" uid="9" kind="2">
          <targets><datapoint pos="0" key="52"/></targets>
          <data><constant value="" datatype="string"/></data>
        </component>
        <component name="not-equal" library="core" uid="10" kind="5">
          <sources><datapoint pos="0" key="53"/><datapoint pos="1" key="54"/></sources>
          <targets><datapoint pos="0" key="55"/></targets>
        </component>
        <component name="filter" library="core" uid="11" kind="3">
          <sources><datapoint pos="0" key="56"/><datapoint pos="1" key="57"/></sources>
          <targets><datapoint pos="0" key="58"/><datapoint pos="1"/></targets>
        </component>
        <component name="distinct-values" library="core" uid="12" kind="5">
          <sources><datapoint pos="0" key="59"/></sources>
          <targets><datapoint pos="0" key="60"/></targets>
        </component>
        <component name="count" library="core" uid="13" kind="5">
          <sources><datapoint pos="0" key="61"/><datapoint pos="1" key="62"/></sources>
          <targets><datapoint pos="0" key="63"/></targets>
        </component>
        <component name="Out" library="xml" uid="14" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Summary">
                    <entry name="ViaVariable" inpkey="70"/>
                    <entry name="DirectNullable" inpkey="71"/>
                    <entry name="FilteredNonBlank" inpkey="72"/>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="summary.xsd" outputinstance="summary.xml" instanceroot="{}Summary"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="10" to="20"/>
        <edge from="11" to="21"/>
        <edge from="12" to="22"/>
        <edge from="13" to="23"/>
        <edge from="24" to="32"/>
        <edge from="27" to="30"/>
        <edge from="31" to="33"/>
        <edge from="34" to="70"/>
        <edge from="10" to="42"/>
        <edge from="13" to="40"/>
        <edge from="41" to="43"/>
        <edge from="44" to="71"/>
        <edge from="13" to="50"/>
        <edge from="51" to="53"/>
        <edge from="52" to="54"/>
        <edge from="13" to="56"/>
        <edge from="55" to="57"/>
        <edge from="58" to="59"/>
        <edge from="10" to="61"/>
        <edge from="60" to="62"/>
        <edge from="63" to="72"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path)
        .expect("nullable JSON scalar distinct-values counts should import cleanly");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let issues = engine::validate(&imported.project);
    assert!(issues.is_empty(), "{issues:?}");

    // Mixed non-null duplicates, explicit JSON null, absent property, null wrapper, and empty/blank strings.
    let mixed = format_json::from_str(
        r#"{"items":[
          {"wrapper":{"tag":"A"}},
          {"wrapper":{"tag":"A"}},
          {"wrapper":{"tag":null}},
          {"wrapper":{}},
          {"wrapper":null},
          {"wrapper":{"tag":""}},
          {"wrapper":{"tag":"   "}},
          {"wrapper":{"tag":"B"}}
        ]}"#,
        &imported.project.source,
    )
    .unwrap();
    let out = engine::run(&imported.project, &mixed).unwrap();
    // Distinct present strings: "A", "", "   ", "B" => 4 (null and absent excluded).
    assert_eq!(
        out.field("ViaVariable").and_then(Instance::as_scalar),
        Some(&Value::Int(4))
    );
    assert_eq!(
        out.field("DirectNullable").and_then(Instance::as_scalar),
        Some(&Value::Int(4))
    );
    // Filtered non-blank distinct present strings: "A", "B" => 2 (no TypeMismatch on null/absent).
    assert_eq!(
        out.field("FilteredNonBlank").and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );

    // All-null/absent case yields 0 across all three counts.
    let all_null = format_json::from_str(
        r#"{"items":[{"wrapper":{"tag":null}},{"wrapper":{}},{"wrapper":null}]}"#,
        &imported.project.source,
    )
    .unwrap();
    let out_null = engine::run(&imported.project, &all_null).unwrap();
    assert_eq!(
        out_null.field("ViaVariable").and_then(Instance::as_scalar),
        Some(&Value::Int(0))
    );
    assert_eq!(
        out_null
            .field("DirectNullable")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(0))
    );
    assert_eq!(
        out_null
            .field("FilteredNonBlank")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(0))
    );
}

#[test]
fn transitive_filter_claimed_plain_variable_counts_import_and_refuse_filtered_ancestors() {
    let dir = TempDir::new("transitive_plain_counts");
    dir.write(
        "payload.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "batches": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "batchId": { "type": "string" },
          "proCode": { "type": ["string", "null"] },
          "packages": {
            "type": "array",
            "items": {
              "type": "object",
              "properties": {
                "tracking": { "type": ["string", "null"] },
                "lines": {
                  "type": "array",
                  "items": {
                    "type": "object",
                    "properties": {
                      "sku": { "type": "string" }
                    },
                    "required": ["sku"]
                  }
                }
              }
            }
          }
        },
        "required": ["batchId"]
      }
    }
  },
  "required": ["batches"]
}"#,
    );
    dir.write(
        "mat.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Root">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Batch" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="BatchId" type="xs:string" minOccurs="0"/>
              <xs:element name="Package" minOccurs="0" maxOccurs="unbounded">
                <xs:complexType>
                  <xs:sequence>
                    <xs:element name="EffectiveTracking" type="xs:string" minOccurs="0"/>
                    <xs:element name="Line" minOccurs="0" maxOccurs="unbounded">
                      <xs:complexType>
                        <xs:sequence>
                          <xs:element name="Sku" type="xs:string" minOccurs="0"/>
                        </xs:sequence>
                      </xs:complexType>
                    </xs:element>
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
        "rows.schema.json",
        r#"{
  "type": "array",
  "items": {
    "type": "object",
    "properties": {
      "sku": { "type": "string" }
    }
  }
}"#,
    );
    dir.write(
        "summary.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Summary">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="BatchCount" type="xs:integer"/>
        <xs:element name="TwoHopLineCount" type="xs:integer"/>
        <xs:element name="PackageCount" type="xs:integer"/>
        <xs:element name="TrackingPresentCount" type="xs:integer"/>
        <xs:element name="CountsEqual" type="xs:boolean"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );

    // Here `filter` (uid=12) feeds `substitute-missing` (uid=13) into `Mat.EffectiveTracking`
    // (inpkey=25), so negative routing conservatively claims every Count reading `Mat` or
    // downstream `FlatLines` (BatchCount, TwoHopLineCount, PackageCount, TrackingPresentCount).
    // All four must lower cleanly via `plain_structured_count` without hitting `PhysicalCount`.
    let mfd_path = dir.write(
        "map.mfd",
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
                      <entry name="batches" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="11">
                              <entry name="batchId" type="json-property"><entry name="string" outkey="12"/></entry>
                              <entry name="proCode" type="json-property"><entry name="string" outkey="13"/></entry>
                              <entry name="packages" type="json-property">
                                <entry name="array">
                                  <entry name="item" type="json-item">
                                    <entry name="object" outkey="14">
                                      <entry name="tracking" type="json-property"><entry name="string" outkey="15"/></entry>
                                      <entry name="lines" type="json-property">
                                        <entry name="array">
                                          <entry name="item" type="json-item">
                                            <entry name="object" outkey="16">
                                              <entry name="sku" type="json-property"><entry name="string" outkey="17"/></entry>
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
            <json schema="payload.schema.json" inputinstance="payload.json"/>
          </data>
        </component>
        <component name="normalize-space" library="core" uid="9" kind="5">
          <sources><datapoint pos="0" key="100"/></sources>
          <targets><datapoint pos="0" key="101"/></targets>
        </component>
        <component name="constant" library="core" uid="10" kind="2">
          <targets><datapoint pos="0" key="102"/></targets>
          <data><constant value="" datatype="string"/></data>
        </component>
        <component name="not-equal" library="core" uid="11" kind="5">
          <sources><datapoint pos="0" key="103"/><datapoint pos="1" key="104"/></sources>
          <targets><datapoint pos="0" key="105"/></targets>
        </component>
        <component name="filter" library="core" uid="12" kind="3">
          <sources><datapoint pos="0" key="106"/><datapoint pos="1" key="107"/></sources>
          <targets><datapoint pos="0" key="108"/><datapoint pos="1"/></targets>
        </component>
        <component name="substitute-missing" library="core" uid="13" kind="5">
          <sources><datapoint pos="0" key="109"/><datapoint pos="1" key="110"/></sources>
          <targets><datapoint pos="0" key="111"/></targets>
        </component>
        <component name="Mat" library="xml" uid="3" kind="14">
          <data>
            <root>
              <entry name="document">
                <entry name="Root" inpkey="20" outkey="30">
                  <entry name="Batch" inpkey="21" outkey="31">
                    <entry name="BatchId" inpkey="22" outkey="32"/>
                    <entry name="Package" inpkey="23" outkey="33">
                      <entry name="EffectiveTracking" inpkey="25" outkey="35"/>
                      <entry name="Line" inpkey="24" outkey="34">
                        <entry name="Sku" inpkey="26" outkey="36"/>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="mat.xsd" instanceroot="{}Root"/>
            <parameter usageKind="variable"/>
          </data>
        </component>
        <component name="FlatLines" library="json" uid="4" kind="31">
          <data>
            <root>
              <entry name="document">
                <entry name="array">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="40" outkey="42">
                      <entry name="sku" type="json-property"><entry name="string" inpkey="41" outkey="43"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="array"/></root></parameter>
            <json schema="rows.schema.json"/>
          </data>
        </component>
        <component name="count" library="core" uid="5" kind="5">
          <sources><datapoint pos="0" key="50"/><datapoint pos="1" key="51"/></sources>
          <targets><datapoint pos="0" key="52"/></targets>
        </component>
        <component name="count" library="core" uid="6" kind="5">
          <sources><datapoint pos="0" key="53"/><datapoint pos="1" key="54"/></sources>
          <targets><datapoint pos="0" key="55"/></targets>
        </component>
        <component name="count" library="core" uid="7" kind="5">
          <sources><datapoint pos="0" key="56"/><datapoint pos="1" key="57"/></sources>
          <targets><datapoint pos="0" key="58"/></targets>
        </component>
        <component name="count" library="core" uid="8" kind="5">
          <sources><datapoint pos="0" key="59"/><datapoint pos="1" key="60"/></sources>
          <targets><datapoint pos="0" key="61"/></targets>
        </component>
        <component name="equal" library="core" uid="14" kind="5">
          <sources><datapoint pos="0" key="62"/><datapoint pos="1" key="63"/></sources>
          <targets><datapoint pos="0" key="64"/></targets>
        </component>
        <component name="Out" library="xml" uid="15" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Summary">
                    <entry name="BatchCount" inpkey="70"/>
                    <entry name="TwoHopLineCount" inpkey="71"/>
                    <entry name="PackageCount" inpkey="72"/>
                    <entry name="TrackingPresentCount" inpkey="73"/>
                    <entry name="CountsEqual" inpkey="74"/>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="summary.xsd" outputinstance="summary.xml" instanceroot="{}Summary"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="10" to="20"/>
        <edge from="11" to="21"/>
        <edge from="12" to="22"/>
        <edge from="14" to="23"/>
        <edge from="16" to="24"/>
        <edge from="17" to="26"/>
        <edge from="13" to="100"/>
        <edge from="101" to="103"/>
        <edge from="102" to="104"/>
        <edge from="13" to="106"/>
        <edge from="105" to="107"/>
        <edge from="108" to="109"/>
        <edge from="15" to="110"/>
        <edge from="111" to="25"/>
        <edge from="34" to="40"/>
        <edge from="36" to="41"/>
        <edge from="30" to="50"/>
        <edge from="31" to="51"/>
        <edge from="30" to="53"/>
        <edge from="42" to="54"/>
        <edge from="30" to="56"/>
        <edge from="33" to="57"/>
        <edge from="30" to="59"/>
        <edge from="35" to="60"/>
        <edge from="58" to="62"/>
        <edge from="61" to="63"/>
        <edge from="52" to="70"/>
        <edge from="55" to="71"/>
        <edge from="58" to="72"/>
        <edge from="61" to="73"/>
        <edge from="64" to="74"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path)
        .expect("transitive filter-claimed plain variable counts should import cleanly");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let issues = engine::validate(&imported.project);
    assert!(issues.is_empty(), "{issues:?}");

    // Batch 1 has non-blank proCode (overrides missing/null tracking on both packages).
    // Batch 2 has blank proCode: pkg 1 has tracking "T3", pkg 2 has null tracking => 3 of 4 present.
    let payload = format_json::from_str(
        r#"{"batches":[
          {
            "batchId":"B1",
            "proCode":"PRO-9",
            "packages":[
              {"tracking":null,"lines":[{"sku":"X1"},{"sku":"X2"}]},
              {"lines":[{"sku":"X3"}]}
            ]
          },
          {
            "batchId":"B2",
            "proCode":"   ",
            "packages":[
              {"tracking":"T3","lines":[{"sku":"Y1"}]},
              {"tracking":null,"lines":[]}
            ]
          }
        ]}"#,
        &imported.project.source,
    )
    .unwrap();
    let out = engine::run(&imported.project, &payload).unwrap();
    assert_eq!(
        out.field("BatchCount").and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );
    assert_eq!(
        out.field("TwoHopLineCount").and_then(Instance::as_scalar),
        Some(&Value::Int(4))
    );
    assert_eq!(
        out.field("PackageCount").and_then(Instance::as_scalar),
        Some(&Value::Int(4))
    );
    assert_eq!(
        out.field("TrackingPresentCount")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(3))
    );
    assert_eq!(
        out.field("CountsEqual").and_then(Instance::as_scalar),
        Some(&Value::Bool(false))
    );

    // Negative soundness control: when an enclosing structural ancestor of the
    // variable (`Mat.Batch`, inpkey=21) is driven by a `filter`, counting the
    // child `Mat.Package` (33) must NOT silently drop the ancestor filter!
    let filtered_ancestor_mfd = dir.write(
        "filtered-ancestor.mfd",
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
                      <entry name="batches" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="11">
                              <entry name="batchId" type="json-property"><entry name="string" outkey="12"/></entry>
                              <entry name="packages" type="json-property">
                                <entry name="array">
                                  <entry name="item" type="json-item">
                                    <entry name="object" outkey="14"/>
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
        <component name="constant" library="core" uid="3" kind="2">
          <targets><datapoint pos="0" key="90"/></targets>
          <data><constant value="B1" datatype="string"/></data>
        </component>
        <component name="equal" library="core" uid="4" kind="5">
          <sources><datapoint pos="0" key="91"/><datapoint pos="1" key="92"/></sources>
          <targets><datapoint pos="0" key="93"/></targets>
        </component>
        <component name="filter" library="core" uid="5" kind="3">
          <sources><datapoint pos="0" key="94"/><datapoint pos="1" key="95"/></sources>
          <targets><datapoint pos="0" key="96"/><datapoint pos="1"/></targets>
        </component>
        <component name="Mat" library="xml" uid="6" kind="14">
          <data>
            <root>
              <entry name="document">
                <entry name="Root" inpkey="20" outkey="30">
                  <entry name="Batch" inpkey="21" outkey="31">
                    <entry name="Package" inpkey="23" outkey="33"/>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="mat.xsd" instanceroot="{}Root"/>
            <parameter usageKind="variable"/>
          </data>
        </component>
        <component name="count" library="core" uid="7" kind="5">
          <sources><datapoint pos="0" key="56"/><datapoint pos="1" key="57"/></sources>
          <targets><datapoint pos="0" key="58"/></targets>
        </component>
        <component name="Out" library="xml" uid="8" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Summary">
                    <entry name="PackageCount" inpkey="72"/>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="summary.xsd" outputinstance="summary.xml" instanceroot="{}Summary"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="10" to="20"/>
        <edge from="12" to="91"/>
        <edge from="90" to="92"/>
        <edge from="11" to="94"/>
        <edge from="93" to="95"/>
        <edge from="96" to="21"/>
        <edge from="14" to="23"/>
        <edge from="30" to="56"/>
        <edge from="33" to="57"/>
        <edge from="58" to="72"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    assert!(
        import_strict(&filtered_ancestor_mfd).is_err(),
        "counting a child of a filtered variable ancestor must refuse rather than drop the ancestor filter"
    );
}
