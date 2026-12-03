use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ferrule_json_array_count_{label}_{}_{}",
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
fn json_array_occurrence_and_item_counts_stay_distinct_across_empty_null_absent_and_multi_item() {
    let dir = TempDir::new("array_vs_item");
    dir.write(
        "source.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "batches": {
      "type": ["array", "null"],
      "items": {
        "type": ["object", "null"],
        "properties": {
          "id": { "type": "string" },
          "bags": {
            "type": ["array", "null"],
            "items": {
              "type": ["object", "null"],
              "properties": {
                "code": { "type": ["string", "null"] }
              }
            }
          },
          "mandatory": {
            "type": "array",
            "items": {
              "type": "object",
              "properties": {
                "code": { "type": "string" }
              }
            }
          }
        },
        "required": ["id", "mandatory"]
      }
    }
  }
}"#,
    );
    dir.write(
        "target.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Report">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Batch" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Id" type="xs:string"/>
              <xs:element name="BagArrays" type="xs:integer"/>
              <xs:element name="BagItems" type="xs:integer"/>
              <xs:element name="MandatoryArrays" type="xs:integer"/>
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
        r#"<?xml version="1.0" encoding="utf-8"?>
<mapping version="38">
  <resources/>
  <component name="defaultmap" uid="1">
    <properties SelectedLanguage="builtin"/>
    <structure>
      <children>
        <component name="Source" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document" casttotargettypemode="cast-in-subtree">
                  <entry name="root">
                    <entry name="object" outkey="100">
                      <entry name="batches" type="json-property">
                        <entry name="array" outkey="101">
                          <entry name="item" type="json-item" outkey="102">
                            <entry name="object" outkey="103">
                              <entry name="id" type="json-property">
                                <entry name="string" outkey="104"/>
                              </entry>
                              <entry name="bags" type="json-property">
                                <entry name="array" outkey="105">
                                  <entry name="item" type="json-item" outkey="106">
                                    <entry name="object" outkey="107">
                                      <entry name="code" type="json-property">
                                        <entry name="string"/>
                                      </entry>
                                    </entry>
                                  </entry>
                                </entry>
                              </entry>
                              <entry name="mandatory" type="json-property">
                                <entry name="array" outkey="108">
                                  <entry name="item" type="json-item" outkey="109">
                                    <entry name="object"/>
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
            <json schema="source.schema.json"/>
          </data>
        </component>
        <component name="count" library="core" uid="20" kind="5">
          <sources><datapoint pos="0" key="200"/><datapoint pos="1" key="201"/></sources>
          <targets><datapoint pos="0" key="202"/></targets>
        </component>
        <component name="count" library="core" uid="21" kind="5">
          <sources><datapoint pos="0" key="210"/><datapoint pos="1" key="211"/></sources>
          <targets><datapoint pos="0" key="212"/></targets>
        </component>
        <component name="count" library="core" uid="22" kind="5">
          <sources><datapoint pos="0" key="220"/><datapoint pos="1" key="221"/></sources>
          <targets><datapoint pos="0" key="222"/></targets>
        </component>
        <component name="Report" library="xml" uid="30" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="Report">
                <entry name="Batch" inpkey="300">
                  <entry name="Id" inpkey="301"/>
                  <entry name="BagArrays" inpkey="302"/>
                  <entry name="BagItems" inpkey="303"/>
                  <entry name="MandatoryArrays" inpkey="304"/>
                </entry>
              </entry>
            </root>
            <document schema="target.xsd" instanceroot="{}Report" outputinstance="out.xml"/>
          </data>
        </component>
      </children>
    </structure>
    <connections>
      <edge from="103" to="200"/><edge from="105" to="201"/>
      <edge from="103" to="210"/><edge from="106" to="211"/>
      <edge from="103" to="220"/><edge from="108" to="221"/>
      <edge from="103" to="300"/><edge from="104" to="301"/>
      <edge from="202" to="302"/><edge from="212" to="303"/><edge from="222" to="304"/>
    </connections>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    let input_json = r#"{
      "batches": [
        {"id": "two", "bags": [{"code": "a"}, {"code": "b"}], "mandatory": [{"code": "x"}]},
        {"id": "empty", "bags": [], "mandatory": []},
        {"id": "null", "bags": null, "mandatory": []},
        {"id": "absent", "mandatory": []},
        {"id": "nullable-item", "bags": [null, {"code": "c"}], "mandatory": []}
      ]
    }"#;
    let instance = format_json::from_str(input_json, &imported.project.source).unwrap();
    let output = engine::run(&imported.project, &instance).unwrap();
    let actual_xml = format_xml::to_string(&imported.project.target, &output).unwrap();
    let expected_xml = r#"<Report>
      <Batch><Id>two</Id><BagArrays>1</BagArrays><BagItems>2</BagItems><MandatoryArrays>1</MandatoryArrays></Batch>
      <Batch><Id>empty</Id><BagArrays>1</BagArrays><BagItems>0</BagItems><MandatoryArrays>1</MandatoryArrays></Batch>
      <Batch><Id>null</Id><BagArrays>0</BagArrays><BagItems>0</BagItems><MandatoryArrays>1</MandatoryArrays></Batch>
      <Batch><Id>absent</Id><BagArrays>0</BagArrays><BagItems>0</BagItems><MandatoryArrays>1</MandatoryArrays></Batch>
      <Batch><Id>nullable-item</Id><BagArrays>1</BagArrays><BagItems>2</BagItems><MandatoryArrays>1</MandatoryArrays></Batch>
    </Report>"#;
    assert_eq!(
        format_xml::from_str(&actual_xml, &imported.project.target).unwrap(),
        format_xml::from_str(expected_xml, &imported.project.target).unwrap(),
        "{actual_xml}"
    );

    // Optional non-nullable array cannot distinguish absence from `[]`: refuse executable import.
    dir.write(
        "source.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "batches": {
      "type": ["array", "null"],
      "items": {
        "type": "object",
        "properties": {
          "id": { "type": "string" },
          "bags": {
            "type": ["array", "null"],
            "items": { "type": "object", "properties": { "code": { "type": "string" } } }
          },
          "mandatory": {
            "type": "array",
            "items": { "type": "object", "properties": { "code": { "type": "string" } } }
          }
        },
        "required": ["id"]
      }
    }
  }
}"#,
    );
    assert!(import_strict(&mfd_path).is_err());
}

#[test]
fn named_json_reader_filtered_group_count_preserves_owner_and_predicate_and_emits_rust_and_csharp()
{
    let dir = TempDir::new("named_filtered_group");
    dir.write(
        "control.schema.json",
        r#"{
  "type": "object",
  "required": ["runId"],
  "properties": {
    "runId": { "type": "string" },
    "bags": { "type": ["array", "null"], "items": { "type": "string" } }
  }
}"#,
    );
    dir.write(
        "catalog.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "batches": {
      "type": ["array", "null"],
      "items": {
        "type": ["object", "null"],
        "properties": {
          "header": {
            "type": ["object", "null"],
            "properties": {
              "rows": {
                "type": ["array", "null"],
                "items": {
                  "type": ["object", "null"],
                  "properties": {
                    "bags": {
                      "type": ["array", "null"],
                      "items": {
                        "type": ["object", "null"],
                        "properties": { "sku": { "type": ["string", "null"] } }
                      }
                    }
                  }
                }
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
        "report.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Summary">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Matching" type="xs:integer"/>
        <xs:element name="Excluded" type="xs:integer"/>
        <xs:element name="Total" type="xs:integer"/>
        <xs:element name="AllValid" type="xs:boolean"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    let mfd_path = dir.write(
        "map.mfd",
        r#"<?xml version="1.0" encoding="utf-8"?>
<mapping version="38">
  <resources/>
  <component name="defaultmap" uid="1">
    <properties SelectedLanguage="builtin"/>
    <structure>
      <children>
        <component name="Control" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document" casttotargettypemode="cast-in-subtree">
                  <entry name="root">
                    <entry name="object" outkey="100">
                      <entry name="runId" type="json-property"><entry name="string" outkey="101"/></entry>
                      <entry name="bags" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="string"/></entry></entry></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="control.schema.json"/>
          </data>
        </component>
        <component name="Catalog" library="json" uid="11" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document" casttotargettypemode="cast-in-subtree">
                  <entry name="root">
                    <entry name="object" outkey="110">
                      <entry name="batches" type="json-property">
                        <entry name="array" outkey="111">
                          <entry name="item" type="json-item" outkey="112">
                            <entry name="object" outkey="113">
                              <entry name="header" type="json-property">
                                <entry name="object" outkey="114">
                                  <entry name="rows" type="json-property">
                                    <entry name="array" outkey="115">
                                      <entry name="item" type="json-item" outkey="116">
                                        <entry name="object" outkey="117">
                                          <entry name="bags" type="json-property">
                                            <entry name="array" outkey="118">
                                              <entry name="item" type="json-item" outkey="119">
                                                <entry name="object" outkey="120">
                                                  <entry name="sku" type="json-property"><entry name="string"/></entry>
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
                </entry>
                <file role="inputinstance" name="catalog.json"/>
              </entry>
            </root>
            <json schema="catalog.schema.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="20" kind="2">
          <targets><datapoint pos="0" key="200"/></targets>
          <data><constant value="1" datatype="decimal"/></data>
        </component>
        <component name="count" library="core" uid="21" kind="5">
          <sources><datapoint pos="0" key="210"/><datapoint pos="1" key="211"/></sources>
          <targets><datapoint pos="0" key="212"/></targets>
        </component>
        <component name="count" library="core" uid="22" kind="5">
          <sources><datapoint pos="0" key="220"/><datapoint pos="1" key="221"/></sources>
          <targets><datapoint pos="0" key="222"/></targets>
        </component>
        <component name="equal" library="core" uid="23" kind="5">
          <sources><datapoint pos="0" key="230"/><datapoint pos="1" key="231"/></sources>
          <targets><datapoint pos="0" key="232"/></targets>
        </component>
        <component name="filter" library="core" uid="24" kind="3">
          <sources><datapoint pos="0" key="240"/><datapoint pos="1" key="241"/></sources>
          <targets><datapoint pos="0" key="242"/><datapoint pos="1" key="243"/></targets>
        </component>
        <component name="count" library="core" uid="25" kind="5">
          <sources><datapoint pos="0" key="250"/><datapoint pos="1" key="251"/></sources>
          <targets><datapoint pos="0" key="252"/></targets>
        </component>
        <component name="count" library="core" uid="26" kind="5">
          <sources><datapoint pos="0" key="260"/><datapoint pos="1" key="261"/></sources>
          <targets><datapoint pos="0" key="262"/></targets>
        </component>
        <component name="equal" library="core" uid="27" kind="5">
          <sources><datapoint pos="0" key="270"/><datapoint pos="1" key="271"/></sources>
          <targets><datapoint pos="0" key="272"/></targets>
        </component>
        <component name="Summary" library="xml" uid="30" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="Summary">
                <entry name="Matching" inpkey="300"/>
                <entry name="Excluded" inpkey="301"/>
                <entry name="Total" inpkey="302"/>
                <entry name="AllValid" inpkey="303"/>
              </entry>
            </root>
            <document schema="report.xsd" instanceroot="{}Summary" outputinstance="summary.xml"/>
          </data>
        </component>
      </children>
    </structure>
    <connections>
      <edge from="100" to="210"/><edge from="117" to="211"/>
      <edge from="117" to="220"/><edge from="118" to="221"/>
      <edge from="222" to="230"/><edge from="200" to="231"/>
      <edge from="117" to="240"/><edge from="232" to="241"/>
      <edge from="100" to="250"/><edge from="242" to="251"/>
      <edge from="100" to="260"/><edge from="243" to="261"/>
      <edge from="252" to="270"/><edge from="212" to="271"/>
      <edge from="252" to="300"/><edge from="262" to="301"/>
      <edge from="212" to="302"/><edge from="272" to="303"/>
    </connections>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    let primary = format_json::from_str(
        r#"{"runId": "r1", "bags": ["decoy"]}"#,
        &imported.project.source,
    )
    .unwrap();
    let catalog_schema = &imported.project.extra_sources[0].schema;

    let cases = [
        (
            "all-valid-empty-and-two-items",
            r#"{"batches": [{"header": {"rows": [{"bags": [{"sku": "a"}, {"sku": "b"}]}, {"bags": []}]}}]}"#,
            (2, 0, 2, true),
        ),
        (
            "single-missing-array",
            r#"{"batches": [{"header": {"rows": [{}]}}]}"#,
            (0, 1, 1, false),
        ),
        (
            "unequal-batches-with-null-and-absent",
            r#"{"batches": [{"header": {"rows": [{"bags": [{"sku": "a"}]}, {"bags": null}]}}, {"header": {"rows": [{}, {"bags": []}]}}]}"#,
            (2, 2, 4, false),
        ),
        ("empty-batches", r#"{"batches": []}"#, (0, 0, 0, true)),
    ];

    for (label, catalog_json, (matching, excluded, total, valid)) in cases {
        let catalog = format_json::from_str(catalog_json, catalog_schema).unwrap();
        let extras = vec![("Catalog".to_string(), catalog)];
        let output = engine::run_with_sources(&imported.project, &primary, extras).unwrap();
        let xml = format_xml::to_string(&imported.project.target, &output).unwrap();
        let expected = format!(
            "<Summary><Matching>{matching}</Matching><Excluded>{excluded}</Excluded><Total>{total}</Total><AllValid>{valid}</AllValid></Summary>"
        );
        assert_eq!(
            format_xml::from_str(&xml, &imported.project.target).unwrap(),
            format_xml::from_str(&expected, &imported.project.target).unwrap(),
            "{label}: {xml}"
        );
    }

    // Verify shared lowering and both Rust and C# code generation accept the imported project.
    let lowered = codegen::lower(&imported.project).unwrap();
    let rust = codegen_rust::emit(
        &lowered,
        &codegen_rust::Options {
            package_name: "filtered-json-count".into(),
            runtime_dependency: codegen_rust::RuntimeDependency::Path("../codegen-runtime".into()),
        },
    )
    .unwrap();
    let rust_lib = rust
        .files()
        .iter()
        .find(|file| file.path.as_str() == "src/lib.rs")
        .unwrap();
    assert!(
        String::from_utf8_lossy(&rust_lib.contents).contains("count_present_arrays"),
        "expected Rust ArrayCount emission"
    );
    let csharp = codegen_csharp::emit(&lowered).unwrap();
    let csharp_mapping = csharp
        .files()
        .iter()
        .find(|file| file.path.as_str() == "GeneratedMapping.cs")
        .unwrap();
    assert!(
        String::from_utf8_lossy(&csharp_mapping.contents).contains("CountPresentArrays"),
        "expected C# ArrayCount emission"
    );
}

#[test]
fn unproved_filtered_json_group_counts_and_bad_contexts_refuse_before_publication() {
    let dir = TempDir::new("unproved_refusals");
    dir.write(
        "control.schema.json",
        r#"{"type":"object","properties":{"runId":{"type":"string"},"entries":{"type":"array","items":{"type":"object","properties":{"id":{"type":"string"}}}}}}"#,
    );
    dir.write(
        "catalog.schema.json",
        r#"{"type":"object","properties":{"rows":{"type":["array","null"],"items":{"type":"object","properties":{"name":{"type":"string"}}}}}}"#,
    );
    dir.write(
        "out.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"><xs:element name="Out"><xs:complexType><xs:sequence><xs:element name="Total" type="xs:integer"/></xs:sequence></xs:complexType></xs:element></xs:schema>"#,
    );

    let base = r#"<?xml version="1.0" encoding="utf-8"?>
<mapping version="38"><resources/><component name="defaultmap" uid="1"><properties SelectedLanguage="builtin"/><structure><children>
  <component name="Control" library="json" uid="10" kind="31"><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" outkey="100"><entry name="runId" type="json-property"><entry name="string" outkey="101"/></entry><entry name="entries" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="102"/></entry></entry></entry></entry></entry></entry></entry></root><json schema="control.schema.json"/></data></component>
  <component name="Catalog" library="json" uid="11" kind="31"><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" outkey="110"><entry name="rows" type="json-property"><entry name="array" outkey="111"><entry name="item" type="json-item" outkey="112"><entry name="object" outkey="113"><entry name="name" type="json-property"><entry name="string" outkey="114"/></entry></entry></entry></entry></entry></entry></entry></entry><file role="inputinstance" name="catalog.json"/></entry></root><json schema="catalog.schema.json"/></data></component>
  <component name="filter" library="core" uid="20" kind="3"><sources><datapoint pos="0" key="200"/><datapoint pos="1" key="201"/></sources><targets><datapoint pos="0" key="202"/><datapoint pos="1" key="203"/></targets></component>
  <component name="count" library="core" uid="21" kind="5"><sources><datapoint pos="0" key="210"/><datapoint pos="1" key="211"/></sources><targets><datapoint pos="0" key="212"/></targets></component>
  <component name="equal" library="core" uid="22" kind="5"><sources><datapoint pos="0" key="220"/><datapoint pos="1" key="221"/></sources><targets><datapoint pos="0" key="222"/></targets></component>
  <component name="Out" library="xml" uid="30" kind="14"><properties XSLTDefaultOutput="1"/><data><root><entry name="Out"><entry name="Total" inpkey="300"/></entry></root><document schema="out.xsd" instanceroot="{}Out" outputinstance="out.xml"/></data></component>
</children></structure><connections>EDGES</connections></component></mapping>"#;

    let cases = [
        (
            "missing-filter-predicate",
            r#"<edge from="113" to="200"/><edge from="100" to="210"/><edge from="202" to="211"/><edge from="212" to="300"/>"#,
        ),
        (
            "cross-owner-predicate-field",
            r#"<edge from="114" to="220"/><edge from="101" to="221"/><edge from="113" to="200"/><edge from="222" to="201"/><edge from="100" to="210"/><edge from="202" to="211"/><edge from="212" to="300"/>"#,
        ),
        (
            "cross-owner-repeating-context",
            r#"<edge from="114" to="220"/><edge from="114" to="221"/><edge from="113" to="200"/><edge from="222" to="201"/><edge from="102" to="210"/><edge from="202" to="211"/><edge from="212" to="300"/>"#,
        ),
    ];

    for (label, edges) in cases {
        let path = dir.write(&format!("{label}.mfd"), &base.replace("EDGES", edges));
        let strict = import_strict(&path);
        assert!(
            strict.is_err(),
            "{label}: strict import unexpectedly succeeded"
        );
        let normal = mfd::import_with_options(
            &path,
            &mfd::ImportOptions::default().with_package_root(&dir.0),
        );
        assert!(
            normal.is_err(),
            "{label}: normal import unexpectedly succeeded"
        );
    }
}

#[test]
fn large_deep_structure_raw_count_census_stays_within_construction_quota() {
    let dir = TempDir::new("raw_census_scale");
    dir.write(
        "source.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"><xs:element name="Source"><xs:complexType><xs:sequence><xs:element name="Row" minOccurs="0" maxOccurs="unbounded"><xs:complexType><xs:sequence><xs:element name="Text" type="xs:string"/></xs:sequence></xs:complexType></xs:element></xs:sequence></xs:complexType></xs:element></xs:schema>"#,
    );
    dir.write(
        "target.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"><xs:element name="Results"><xs:complexType><xs:sequence><xs:element name="Total" type="xs:integer"/></xs:sequence></xs:complexType></xs:element></xs:schema>"#,
    );

    // Build >3,500 deep nested elements (~18 deep) and shared fan-out edges so
    // an O(N*depth) ancestor walk or O(d^2) edge scan would blow the 65,536
    // Count construction work quota, while a single bounded traversal succeeds.
    let mut deep_subtree = String::from(r#"<entry name="Leaf"/>"#);
    for level in 0..16 {
        deep_subtree = format!(r#"<entry name="L{level}">{deep_subtree}</entry>"#);
    }
    let mut extra_components = String::new();
    let mut extra_edges = String::new();
    for i in 0..220 {
        let out_key = 50_000 + i;
        let in_key = 60_000 + i;
        extra_components.push_str(&format!(
            r#"<component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="{out_key}"/></targets><data><constant value="v" datatype="string"/></data></component>"#
        ));
        extra_components.push_str(&format!(
            r#"<component name="trim" library="lang" kind="5"><sources><datapoint pos="0" key="{in_key}"/></sources><targets><datapoint pos="0" key="{}"/></targets><data>{deep_subtree}</data></component>"#,
            70_000 + i
        ));
        extra_edges.push_str(&format!(r#"<edge from="20" to="{in_key}"/>"#));
    }

    let design = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<mapping version="38"><resources/><component name="defaultmap" uid="1"><properties SelectedLanguage="builtin"/><structure><children>
  <component name="source" library="xml" kind="14"><data><root><entry name="Source"><entry name="Row" outkey="10"><entry name="Text" outkey="11"/></entry></entry></root><document schema="source.xsd" instanceroot="{{}}Source"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="20"/></targets><data><constant value="keep" datatype="string"/></data></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources><targets><datapoint pos="0" key="32"/></targets></component>
  <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="40"/><datapoint pos="1" key="41"/></sources><targets><datapoint pos="0" key="42"/><datapoint pos="1" key="43"/></targets></component>
  <component name="count" library="core" kind="5"><sources><datapoint/><datapoint pos="1" key="50"/></sources><targets><datapoint pos="0" key="51"/></targets></component>
  <component name="target" library="xml" kind="14"><properties XSLTDefaultOutput="1"/><data><root><entry name="Results"><entry name="Total" inpkey="100"/></entry></root><document schema="target.xsd" instanceroot="{{}}Results" outputinstance="out.xml"/></data></component>
  {extra_components}
</children></structure><connections>
  <edge from="11" to="30"/><edge from="20" to="31"/>
  <edge from="11" to="40"/><edge from="32" to="41"/>
  <edge from="42" to="50"/><edge from="51" to="100"/>
  {extra_edges}
</connections></component></mapping>"#
    );

    let path = dir.write("large.mfd", &design);
    let imported = import_strict(&path).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let input = format_xml::from_str(
        "<Source><Row><Text>keep</Text></Row><Row><Text>drop</Text></Row><Row><Text>keep</Text></Row></Source>",
        &imported.project.source,
    )
    .unwrap();
    let output = engine::run(&imported.project, &input).unwrap();
    let xml = format_xml::to_string(&imported.project.target, &output).unwrap();
    assert_eq!(
        format_xml::from_str(&xml, &imported.project.target).unwrap(),
        format_xml::from_str(
            "<Results><Total>2</Total></Results>",
            &imported.project.target
        )
        .unwrap()
    );

    // Duplicate saved edge is still rejected by the indexed set.
    let duplicate = dir.write(
        "duplicate.mfd",
        &design.replace(
            r#"<edge from="51" to="100"/>"#,
            r#"<edge from="51" to="100"/><edge from="51" to="100"/>"#,
        ),
    );
    assert!(import_strict(&duplicate).is_err());
}
