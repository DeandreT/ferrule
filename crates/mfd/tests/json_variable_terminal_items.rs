use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ferrule_json_var_terminal_items_{label}_{}_{}",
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

fn run_json(project: &mapping::Project, input: Value) -> Value {
    let source = format_json::from_str(&input.to_string(), &project.source).unwrap();
    let result = engine::run(project, &source).unwrap();
    serde_json::from_str(&format_json::to_string(&project.target, &result).unwrap()).unwrap()
}

const ORDERS_SOURCE_SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "required": ["batches", "catalog", "facility"],
  "properties": {
    "batches": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["code", "status", "lines"],
        "properties": {
          "code": { "type": "string" },
          "status": { "type": "string" },
          "lines": {
            "type": "array",
            "items": {
              "type": "object",
              "additionalProperties": false,
              "required": ["sku", "qty"],
              "properties": {
                "sku": { "type": "string" },
                "qty": { "type": "integer" }
              }
            }
          }
        }
      }
    },
    "catalog": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["sku", "label"],
        "properties": {
          "sku": { "type": "string" },
          "label": { "type": "string" }
        }
      }
    },
    "facility": {
      "type": "array",
      "minItems": 1,
      "maxItems": 1,
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["siteCode", "region"],
        "properties": {
          "siteCode": { "type": "string" },
          "region": { "type": "string" }
        }
      }
    }
  }
}"#;

const ORDERS_TARGET_SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "properties": {
    "firstBatch": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "properties": {
          "code": { "type": "string" }
        }
      }
    },
    "shipments": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "properties": {
          "code": { "type": "string" },
          "items": {
            "type": "array",
            "items": {
              "type": "object",
              "additionalProperties": false,
              "properties": {
                "sku": { "type": "string" },
                "label": { "type": "string" },
                "qty": { "type": "integer" }
              }
            }
          }
        }
      }
    }
  }
}"#;

#[test]
fn terminal_item_filtered_windowed_nested_and_contextual_variables_execute() {
    let dir = TempDir::new("filtered_nested_contextual");
    dir.write("source.schema.json", ORDERS_SOURCE_SCHEMA);
    dir.write("target.schema.json", ORDERS_TARGET_SCHEMA);
    let mfd_path = dir.write(
        "design.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Source" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="batches" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">
                              <entry name="code" type="json-property"><entry name="string" outkey="101"/></entry>
                              <entry name="status" type="json-property"><entry name="string" outkey="102"/></entry>
                              <entry name="lines" type="json-property">
                                <entry name="array">
                                  <entry name="item" type="json-item">
                                    <entry name="object" outkey="103">
                                      <entry name="sku" type="json-property"><entry name="string" outkey="104"/></entry>
                                      <entry name="qty" type="json-property"><entry name="integer" outkey="105"/></entry>
                                    </entry>
                                  </entry>
                                </entry>
                              </entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                      <entry name="catalog" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="110">
                              <entry name="sku" type="json-property"><entry name="string" outkey="111"/></entry>
                              <entry name="label" type="json-property"><entry name="string" outkey="112"/></entry>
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

        <component name="constant" library="core" uid="20" kind="2">
          <targets><datapoint pos="0" key="200"/></targets>
          <data><constant value="ready" datatype="string"/></data>
        </component>
        <component name="equal" library="core" uid="21" kind="5">
          <sources><datapoint pos="0" key="201"/><datapoint pos="1" key="202"/></sources>
          <targets><datapoint pos="0" key="203"/></targets>
        </component>
        <component name="filter" library="core" uid="22" kind="3">
          <sources><datapoint pos="0" key="204"/><datapoint pos="1" key="205"/></sources>
          <targets><datapoint pos="0" key="206"/><datapoint pos="1" key="207"/></targets>
        </component>
        <component name="constant" library="core" uid="23" kind="2">
          <targets><datapoint pos="0" key="208"/></targets>
          <data><constant value="1" datatype="decimal"/></data>
        </component>
        <component name="first-items" library="core" uid="24" kind="5">
          <sources><datapoint pos="0" key="209"/><datapoint pos="1" key="210"/></sources>
          <targets><datapoint pos="0" key="211"/></targets>
        </component>

        <component name="FirstReadyBatch" library="json" uid="30" kind="31">
          <properties XSLTTargetEncoding="UTF-8"/>
          <view ltx="100" lty="100" rbx="300" rby="200"/>
          <data>
            <root>
              <header>
                <namespaces>
                  <namespace/>
                  <namespace uid="http://www.altova.com/mapforce"/>
                </namespaces>
              </header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="300" outkey="301">
                  <entry name="code" type="json-property" expanded="1">
                    <entry name="string" expanded="1" outkey="302"/>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/>
                <entry name="object"/>
                <entry name="batches" type="json-property"/>
                <entry name="array"/>
                <entry name="item" type="json-item"/>
                <entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
            <comment><text>FirstReadyBatch</text></comment>
          </data>
        </component>

        <component name="ReadyBatches" library="json" uid="31" kind="31">
          <data>
            <root>
              <header>
                <namespaces>
                  <namespace/>
                  <namespace uid="http://www.altova.com/mapforce"/>
                </namespaces>
              </header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="310" outkey="311">
                  <entry name="code" type="json-property" expanded="1">
                    <entry name="string" expanded="1" outkey="312"/>
                  </entry>
                  <entry name="lines" type="json-property" expanded="1">
                    <entry name="array" expanded="1">
                      <entry name="item" type="json-item" expanded="1">
                        <entry name="object" expanded="1" outkey="313"/>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/>
                <entry name="object"/>
                <entry name="batches" type="json-property"/>
                <entry name="array"/>
                <entry name="item" type="json-item"/>
                <entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>

        <component name="CurrentBatchLines" library="json" uid="32" kind="31">
          <data>
            <root>
              <entry name="document">
                <entry name="object" inpkey="320" outkey="321">
                  <entry name="sku" type="json-property"><entry name="string" outkey="322"/></entry>
                  <entry name="qty" type="json-property"><entry name="integer" outkey="323"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/>
                <entry name="object"/>
                <entry name="batches" type="json-property"/>
                <entry name="array"/>
                <entry name="item" type="json-item"/>
                <entry name="object"/>
                <entry name="lines" type="json-property"/>
                <entry name="array"/>
                <entry name="item" type="json-item"/>
                <entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>

        <component name="equal" library="core" uid="40" kind="5">
          <sources><datapoint pos="0" key="400"/><datapoint pos="1" key="401"/></sources>
          <targets><datapoint pos="0" key="402"/></targets>
        </component>
        <component name="filter" library="core" uid="41" kind="3">
          <sources><datapoint pos="0" key="403"/><datapoint pos="1" key="404"/></sources>
          <targets><datapoint pos="0" key="405"/><datapoint pos="1" key="406"/></targets>
        </component>
        <component name="MatchedCatalog" library="json" uid="42" kind="31">
          <data>
            <root>
              <entry name="document">
                <entry name="object" inpkey="410">
                  <entry name="label" type="json-property"><entry name="string" outkey="411"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/>
                <entry name="object"/>
                <entry name="catalog" type="json-property"/>
                <entry name="array"/>
                <entry name="item" type="json-item"/>
                <entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="43" kind="2">
          <targets><datapoint pos="0" key="420"/></targets>
          <data><constant value="UNCATALOGED" datatype="string"/></data>
        </component>
        <component name="substitute-missing" library="core" uid="44" kind="5">
          <sources><datapoint pos="0" key="421"/><datapoint pos="1" key="422"/></sources>
          <targets><datapoint pos="0" key="423"/></targets>
        </component>

        <component name="Target" library="json" uid="50" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="firstBatch" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="500">
                              <entry name="code" type="json-property"><entry name="string" inpkey="501"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                      <entry name="shipments" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="510">
                              <entry name="code" type="json-property"><entry name="string" inpkey="511"/></entry>
                              <entry name="items" type="json-property">
                                <entry name="array">
                                  <entry name="item" type="json-item">
                                    <entry name="object" inpkey="512">
                                      <entry name="sku" type="json-property"><entry name="string" inpkey="513"/></entry>
                                      <entry name="label" type="json-property"><entry name="string" inpkey="514"/></entry>
                                      <entry name="qty" type="json-property"><entry name="integer" inpkey="515"/></entry>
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
            <json schema="target.schema.json" outputinstance="target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="102" to="201"/>
        <edge from="200" to="202"/>
        <edge from="100" to="204"/>
        <edge from="203" to="205"/>
        <edge from="206" to="209"/>
        <edge from="208" to="210"/>
        <edge from="211" to="300"/>
        <edge from="301" to="500"/>
        <edge from="302" to="501"/>
        <edge from="206" to="310"/>
        <edge from="311" to="510"/>
        <edge from="312" to="511"/>
        <edge from="313" to="320"/>
        <edge from="321" to="512"/>
        <edge from="322" to="513"/>
        <edge from="323" to="515"/>
        <edge from="111" to="400"/>
        <edge from="104" to="401"/>
        <edge from="110" to="403"/>
        <edge from="402" to="404"/>
        <edge from="405" to="410"/>
        <edge from="411" to="421"/>
        <edge from="420" to="422"/>
        <edge from="423" to="514"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    let input = json!({
        "batches": [
            {"code": "B1", "status": "hold", "lines": [{"sku": "S1", "qty": 9}]},
            {"code": "B2", "status": "ready", "lines": [{"sku": "S1", "qty": 2}, {"sku": "S9", "qty": 4}]},
            {"code": "B3", "status": "ready", "lines": [{"sku": "S2", "qty": 5}]}
        ],
        "catalog": [
            {"sku": "S1", "label": "Widget"},
            {"sku": "S2", "label": "Sprocket"}
        ],
        "facility": [{"siteCode": "WEST-1", "region": "US"}]
    });
    let expected = json!({
        "firstBatch": [{"code": "B2"}],
        "shipments": [
            {
                "code": "B2",
                "items": [
                    {"sku": "S1", "label": "Widget", "qty": 2},
                    {"sku": "S9", "label": "UNCATALOGED", "qty": 4}
                ]
            },
            {
                "code": "B3",
                "items": [
                    {"sku": "S2", "label": "Sprocket", "qty": 5}
                ]
            }
        ]
    });
    assert_eq!(run_json(&imported.project, input), expected);

    let empty = json!({
        "batches": [{"code": "B1", "status": "hold", "lines": []}],
        "catalog": [],
        "facility": [{"siteCode": "WEST-1", "region": "US"}]
    });
    assert_eq!(
        run_json(&imported.project, empty),
        json!({"firstBatch": [], "shipments": []})
    );
}

#[test]
fn singleton_bounded_terminal_item_variable_executes_into_target_loop() {
    let dir = TempDir::new("singleton_bounded_item");
    dir.write("source.schema.json", ORDERS_SOURCE_SCHEMA);
    dir.write(
        "target.schema.json",
        r#"{
          "type": "object",
          "additionalProperties": false,
          "properties": {
            "sites": {
              "type": "array",
              "items": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                  "code": { "type": "string" },
                  "region": { "type": "string" }
                }
              }
            }
          }
        }"#,
    );
    let mfd_path = dir.write(
        "design.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Source" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="facility" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100"/>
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
        <component name="constant" library="core" uid="11" kind="2">
          <targets><datapoint pos="0" key="110"/></targets>
          <data><constant value="1" datatype="decimal"/></data>
        </component>
        <component name="first-items" library="core" uid="12" kind="5">
          <sources><datapoint pos="0" key="120"/><datapoint pos="1" key="121"/></sources>
          <targets><datapoint pos="0" key="122"/></targets>
        </component>
        <component name="PrimaryFacility" library="json" uid="20" kind="31">
          <data>
            <root>
              <entry name="document">
                <entry name="object" inpkey="200" outkey="201">
                  <entry name="siteCode" type="json-property"><entry name="string" outkey="202"/></entry>
                  <entry name="region" type="json-property"><entry name="string" outkey="203"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/>
                <entry name="object"/>
                <entry name="facility" type="json-property"/>
                <entry name="array"/>
                <entry name="item" type="json-item"/>
                <entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>
        <component name="Target" library="json" uid="30" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="sites" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="300">
                              <entry name="code" type="json-property"><entry name="string" inpkey="301"/></entry>
                              <entry name="region" type="json-property"><entry name="string" inpkey="302"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="target.schema.json" outputinstance="target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="100" to="120"/>
        <edge from="110" to="121"/>
        <edge from="122" to="200"/>
        <edge from="201" to="300"/>
        <edge from="202" to="301"/>
        <edge from="203" to="302"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());
    let output = run_json(
        &imported.project,
        json!({
            "batches": [],
            "catalog": [],
            "facility": [{"siteCode": "HUB-01", "region": "NA"}]
        }),
    );
    assert_eq!(
        output,
        json!({"sites": [{"code": "HUB-01", "region": "NA"}]})
    );
}

#[test]
fn identity_wired_terminal_items_register_cleanly_without_bypassing_root_filters() {
    let dir = TempDir::new("identity_wired_terminal_items");
    dir.write("source.schema.json", ORDERS_SOURCE_SCHEMA);
    dir.write(
        "target.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "rows": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": { "code": { "type": "string" } }
              }
            },
            "site": { "type": "string" }
          }
        }"#,
    );
    let mfd_path = dir.write(
        "design.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Source" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="batches" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">
                              <entry name="code" type="json-property"><entry name="string" outkey="101"/></entry>
                              <entry name="status" type="json-property"><entry name="string" outkey="102"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                      <entry name="facility" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="110">
                              <entry name="siteCode" type="json-property"><entry name="string" outkey="111"/></entry>
                              <entry name="region" type="json-property"><entry name="string" outkey="112"/></entry>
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

        <component name="CachedBatches" library="json" uid="15" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="array" expanded="1">
                  <entry name="item" type="json-item" expanded="1">
                    <entry name="object" expanded="1" inpkey="150" outkey="151">
                      <entry name="code" type="json-property" expanded="1"><entry name="string" inpkey="152" outkey="153"/></entry>
                      <entry name="status" type="json-property" expanded="1"><entry name="string" inpkey="154" outkey="155"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="batches" type="json-property"/><entry name="array"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>

        <component name="constant" library="core" uid="20" kind="2">
          <targets><datapoint pos="0" key="200"/></targets>
          <data><constant value="ready" datatype="string"/></data>
        </component>
        <component name="equal" library="core" uid="21" kind="5">
          <sources><datapoint pos="0" key="201"/><datapoint pos="1" key="202"/></sources>
          <targets><datapoint pos="0" key="203"/></targets>
        </component>
        <component name="filter" library="core" uid="22" kind="3">
          <sources><datapoint pos="0" key="204"/><datapoint pos="1" key="205"/></sources>
          <targets><datapoint pos="0" key="206"/><datapoint pos="1" key="207"/></targets>
        </component>

        <component name="FilteredBatches" library="json" uid="30" kind="31">
          <properties XSLTTargetEncoding="UTF-8"/>
          <view ltx="0" lty="0" rbx="100" rby="100"/>
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="300" outkey="301">
                  <entry name="code" type="json-property" expanded="1"><entry name="string" inpkey="302" outkey="303"/></entry>
                  <entry name="status" type="json-property" expanded="1"><entry name="string" inpkey="304"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="batches" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
            <comment><text>FilteredBatches</text></comment>
          </data>
        </component>

        <component name="constant" library="core" uid="40" kind="2">
          <targets><datapoint pos="0" key="400"/></targets>
          <data><constant value="true" datatype="boolean"/></data>
        </component>
        <component name="constant" library="core" uid="41" kind="2">
          <targets><datapoint pos="0" key="401"/></targets>
          <data><constant value="1" datatype="decimal"/></data>
        </component>
        <component name="first-items" library="core" uid="42" kind="5">
          <sources><datapoint pos="0" key="402"/><datapoint pos="1" key="403"/></sources>
          <targets><datapoint pos="0" key="404"/></targets>
        </component>
        <component name="if-else" library="core" uid="43" kind="4">
          <sources><datapoint pos="0" key="405"/><datapoint pos="1" key="406"/><datapoint pos="2" key="407"/></sources>
          <targets><datapoint pos="0" key="408"/></targets>
        </component>

        <component name="SelectedFacility" library="json" uid="44" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="410">
                  <entry name="siteCode" type="json-property" expanded="1"><entry name="string" inpkey="411" outkey="412"/></entry>
                  <entry name="region" type="json-property" expanded="1"><entry name="string" inpkey="413"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="facility" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>

        <component name="Target" library="json" uid="50" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="rows" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="500">
                              <entry name="code" type="json-property"><entry name="string" inpkey="501"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                      <entry name="site" type="json-property"><entry name="string" inpkey="502"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="target.schema.json" outputinstance="target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="100" to="150"/>
        <edge from="101" to="152"/>
        <edge from="102" to="154"/>
        <edge from="155" to="201"/>
        <edge from="200" to="202"/>
        <edge from="151" to="204"/>
        <edge from="203" to="205"/>
        <edge from="206" to="300"/>
        <edge from="153" to="302"/>
        <edge from="155" to="304"/>
        <edge from="301" to="500"/>
        <edge from="303" to="501"/>
        <edge from="110" to="402"/>
        <edge from="401" to="403"/>
        <edge from="400" to="405"/>
        <edge from="404" to="406"/>
        <edge from="408" to="410"/>
        <edge from="111" to="411"/>
        <edge from="112" to="413"/>
        <edge from="412" to="502"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    // Best-effort import registers both terminal-item variables cleanly (zero
    // `unsupported root selection` warnings). `FilteredBatches` drives
    // repeating target `rows` with all descendant consumers enclosed so it no
    // longer hits the terminal-item descendant-override guard, while
    // `SelectedFacility` (no repeating target driver) and `CachedBatches`
    // (repeating array variable) still refuse rather than bypassing controls.
    let imported = mfd::import(&mfd_path).unwrap();
    assert!(
        !imported
            .warnings
            .iter()
            .any(|warning| warning.contains("unsupported root selection")),
        "expected both terminal-item JSON variables to register cleanly: {:?}",
        imported.warnings
    );
    assert!(
        !imported
            .warnings
            .iter()
            .any(|warning| warning.contains("FilteredBatches")
                && warning.contains("connected descendant overrides")),
        "repeating-target identity-wired FilteredBatches should clear descendant-override guard: {:?}",
        imported.warnings
    );
    assert!(
        imported
            .warnings
            .iter()
            .any(|warning| warning.contains("binding for `site` comes from an unsupported feed")),
        "expected scalar-only identity-wired SelectedFacility to keep soundness guard: {:?}",
        imported.warnings
    );
    // Strict import still refuses incomplete lowering rather than silently
    // dropping the root filter or conditional first-items control.
    assert!(import_strict(&mfd_path).is_err());
}

const SIMPLE_BASE_MFD: &str = r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Source" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="batches" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">
                              <entry name="code" type="json-property"><entry name="string" outkey="101"/></entry>
                              <entry name="status" type="json-property"><entry name="string" outkey="102"/></entry>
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
        <component name="constant" library="core" uid="20" kind="2">
          <targets><datapoint pos="0" key="200"/></targets>
          <data><constant value="ready" datatype="string"/></data>
        </component>
        <component name="equal" library="core" uid="21" kind="5">
          <sources><datapoint pos="0" key="201"/><datapoint pos="1" key="202"/></sources>
          <targets><datapoint pos="0" key="203"/></targets>
        </component>
        <component name="filter" library="core" uid="22" kind="3">
          <sources><datapoint pos="0" key="204"/><datapoint pos="1" key="205"/></sources>
          <targets><datapoint pos="0" key="206"/><datapoint pos="1" key="207"/></targets>
        </component>
        <component name="ReadyBatches" library="json" uid="30" kind="31">
          <data>
            <root>
              <entry name="document">
                <entry name="object" inpkey="300" outkey="301">
                  <entry name="code" type="json-property"><entry name="string" outkey="302"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/>
                <entry name="object"/>
                <entry name="batches" type="json-property"/>
                <entry name="array"/>
                <entry name="item" type="json-item"/>
                <entry name="object"/>
              </root>
            </parameter>
            <json schema="var.schema.json"/>
          </data>
        </component>
        <component name="Target" library="json" uid="50" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="shipments" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="500">
                              <entry name="code" type="json-property"><entry name="string" inpkey="501"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="target.schema.json" outputinstance="target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="102" to="201"/>
        <edge from="200" to="202"/>
        <edge from="100" to="204"/>
        <edge from="203" to="205"/>
        <edge from="206" to="300"/>
        <edge from="301" to="500"/>
        <edge from="302" to="501"/>
      </connections>
    </structure>
  </component>
</mapping>"#;

#[test]
fn terminal_item_refuses_unsound_controls_container_mismatches_and_malformed_paths() {
    let assert_refused = |label: &str, mfd: String, var_schema: &str, expected: &str| {
        let dir = TempDir::new(label);
        dir.write("source.schema.json", ORDERS_SOURCE_SCHEMA);
        dir.write("var.schema.json", var_schema);
        dir.write("target.schema.json", ORDERS_TARGET_SCHEMA);
        let path = dir.write("design.mfd", &mfd);
        let err = import_strict(&path)
            .err()
            .unwrap_or_else(|| panic!("{label}: expected refusal containing `{expected}`"));
        assert!(
            err.to_string().contains(expected),
            "{label}: expected `{expected}`, got `{err}`"
        );
    };

    // Baseline succeeds cleanly.
    {
        let dir = TempDir::new("baseline");
        dir.write("source.schema.json", ORDERS_SOURCE_SCHEMA);
        dir.write("var.schema.json", ORDERS_SOURCE_SCHEMA);
        dir.write("target.schema.json", ORDERS_TARGET_SCHEMA);
        let path = dir.write("design.mfd", SIMPLE_BASE_MFD);
        let imported = import_strict(&path).unwrap();
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    }

    // 1. Dynamic compute-when and parent-context controls remain strictly refused.
    let var_doc = r#"<entry name="document">
                <entry name="object" inpkey="300""#;
    for (label, replacement) in [
        (
            "dynamic_compute_when",
            r#"<entry name="compute-when" inpkey="999"/><entry name="document">
                <entry name="object" inpkey="300""#,
        ),
        (
            "per_item_compute_when",
            r#"<entry name="compute-when"><setting value="per-item"/></entry><entry name="document">
                <entry name="object" inpkey="300""#,
        ),
        (
            "static_once_on_terminal_item",
            r#"<entry name="compute-when"><setting value="once"/></entry><entry name="document">
                <entry name="object" inpkey="300""#,
        ),
        (
            "parent_context",
            r#"<entry name="parent-context" inpkey="999"/><entry name="document">
                <entry name="object" inpkey="300""#,
        ),
    ] {
        let mfd = SIMPLE_BASE_MFD.replace(var_doc, replacement);
        assert_ne!(mfd, SIMPLE_BASE_MFD, "{label}");
        assert_refused(label, mfd, ORDERS_SOURCE_SCHEMA, "separate scope contract");
    }

    // 2. Raw array container port fed through filter into terminal-item object.
    {
        let mfd = SIMPLE_BASE_MFD.replace(
            r#"<entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">"#,
            r#"<entry name="array" outkey="100">
                          <entry name="item" type="json-item">
                            <entry name="object">"#,
        );
        assert_ne!(mfd, SIMPLE_BASE_MFD);
        assert_refused(
            "array_container_feed",
            mfd,
            ORDERS_SOURCE_SCHEMA,
            "raw array container port",
        );
    }

    // 3. Malformed selector paths.
    for (label, from, to, expected) in [
        (
            "array_without_item",
            r#"<entry name="item" type="json-item"/>"#,
            "",
            "canonical item role",
        ),
        (
            "wrong_item_role",
            r#"<entry name="item" type="json-item"/>"#,
            r#"<entry name="element" type="json-item"/>"#,
            "canonical item role",
        ),
        (
            "nested_selector_entry",
            r#"<entry name="object"/>
              </root>"#,
            r#"<entry name="object"><entry name="extra"/></entry>
              </root>"#,
            "one flat declared path",
        ),
    ] {
        let mfd = SIMPLE_BASE_MFD.replace(from, to);
        assert_ne!(mfd, SIMPLE_BASE_MFD, "{label}");
        assert_refused(label, mfd, ORDERS_SOURCE_SCHEMA, expected);
    }

    // 4. Multi-item array assertions and schema mismatch remain refused.
    {
        let mut with_max: Value = serde_json::from_str(ORDERS_SOURCE_SCHEMA).unwrap();
        with_max["properties"]["batches"]["maxItems"] = json!(2);
        assert_refused(
            "multi_item_max_items",
            SIMPLE_BASE_MFD.to_owned(),
            &with_max.to_string(),
            "array assertions",
        );
    }
    {
        let mut mismatched: Value = serde_json::from_str(ORDERS_SOURCE_SCHEMA).unwrap();
        mismatched["properties"]["batches"]["items"]["properties"]["code"]["type"] =
            json!("integer");
        assert_refused(
            "schema_mismatch",
            SIMPLE_BASE_MFD.to_owned(),
            &mismatched.to_string(),
            "schema does not match its upstream item object",
        );
    }

    // 5. Non-identity descendant override alongside a root filter driver.
    {
        let mfd = SIMPLE_BASE_MFD
            .replace(
                r#"<entry name="code" type="json-property"><entry name="string" outkey="302"/></entry>"#,
                r#"<entry name="code" type="json-property"><entry name="string" inpkey="305" outkey="302"/></entry>"#,
            )
            .replace(
                "</connections>",
                r#"<edge from="200" to="305"/></connections>"#,
            );
        assert_refused(
            "non_identity_descendant_override",
            mfd,
            ORDERS_SOURCE_SCHEMA,
            "descendant inputs must match the upstream item fields",
        );
    }

    // 6. Copy-All on terminal-item feed wire.
    {
        let mfd = SIMPLE_BASE_MFD.replace(
            r#"<edge from="206" to="300"/>"#,
            r#"<edge from="206" to="300"><data type="2"/></edge>"#,
        );
        assert_refused("copy_all_item_feed", mfd, ORDERS_SOURCE_SCHEMA, "Copy-All");
    }

    // 7. Unknown attribute on terminal-item entry declaration.
    {
        let mfd = SIMPLE_BASE_MFD.replace(
            r#"<entry name="object" inpkey="300" outkey="301">"#,
            r#"<entry name="object" inpkey="300" outkey="301" custom="1">"#,
        );
        assert_refused(
            "unknown_entry_attribute",
            mfd,
            ORDERS_SOURCE_SCHEMA,
            "unsupported component declaration",
        );
    }

    // 8. Disconnected root object input.
    {
        let mfd = SIMPLE_BASE_MFD.replace(r#"<edge from="206" to="300"/>"#, "");
        assert_refused(
            "disconnected_root_input",
            mfd,
            ORDERS_SOURCE_SCHEMA,
            "requires an explicit item-object feed",
        );
    }

    // 9. Scalar group-by key output (pos=1) fed to terminal-item object.
    {
        let mfd = SIMPLE_BASE_MFD
            .replace(
                r#"<component name="filter" library="core" uid="22" kind="3">
          <sources><datapoint pos="0" key="204"/><datapoint pos="1" key="205"/></sources>
          <targets><datapoint pos="0" key="206"/><datapoint pos="1" key="207"/></targets>
        </component>"#,
                r#"<component name="group-by" library="core" uid="22" kind="5">
          <sources><datapoint pos="0" key="204"/><datapoint pos="1" key="205"/></sources>
          <targets><datapoint pos="0" key="206"/><datapoint pos="1" key="207"/></targets>
        </component>"#,
            )
            .replace(
                r#"<edge from="206" to="300"/>"#,
                r#"<edge from="207" to="300"/>"#,
            );
        assert_refused(
            "group_by_scalar_key_feed",
            mfd,
            ORDERS_SOURCE_SCHEMA,
            "originate from a declared JSON item object",
        );
    }
}

#[test]
fn terminal_item_variable_feeds_xml_target_and_scalar_functions() {
    let dir = TempDir::new("xml_target_and_functions");
    dir.write("source.schema.json", ORDERS_SOURCE_SCHEMA);
    dir.write(
        "report.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Report">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Batch" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Tag" type="xs:string"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    let mfd_path = dir.write(
        "design.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Source" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="batches" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">
                              <entry name="code" type="json-property"><entry name="string" outkey="101"/></entry>
                              <entry name="status" type="json-property"><entry name="string" outkey="102"/></entry>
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
        <component name="BatchItem" library="json" uid="20" kind="31">
          <data>
            <root>
              <entry name="document">
                <entry name="object" inpkey="200" outkey="201">
                  <entry name="code" type="json-property"><entry name="string" outkey="202"/></entry>
                  <entry name="status" type="json-property"><entry name="string" outkey="203"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="batches" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="21" kind="2">
          <targets><datapoint pos="0" key="210"/></targets>
          <data><constant value=":" datatype="string"/></data>
        </component>
        <component name="concat" library="core" uid="22" kind="5" growable="1" growablebasename="value">
          <sources>
            <datapoint pos="0" key="220"/>
            <datapoint pos="1" key="221"/>
            <datapoint pos="2" key="222"/>
          </sources>
          <targets><datapoint pos="0" key="223"/></targets>
        </component>
        <component name="Report" library="xml" uid="30" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="Report">
                    <entry name="Batch" inpkey="300">
                      <entry name="Tag" inpkey="301"/>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <document schema="report.xsd" outputinstance="report.xml"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="100" to="200"/>
        <edge from="201" to="300"/>
        <edge from="202" to="220"/>
        <edge from="210" to="221"/>
        <edge from="203" to="222"/>
        <edge from="223" to="301"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());
    let input = format_json::from_str(
        &json!({
            "batches": [
                {"code": "A1", "status": "ready", "lines": []},
                {"code": "B2", "status": "hold", "lines": []}
            ],
            "catalog": [],
            "facility": [{"siteCode": "HUB", "region": "NA"}]
        })
        .to_string(),
        &imported.project.source,
    )
    .unwrap();
    let result = engine::run(&imported.project, &input).unwrap();
    let xml = format_xml::to_string(&imported.project.target, &result).unwrap();
    assert!(xml.contains("<Tag>A1:ready</Tag>"), "{xml}");
    assert!(xml.contains("<Tag>B2:hold</Tag>"), "{xml}");
}
