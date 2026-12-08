use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(feature = "codegen-tests")]
use ir::{Instance, Value as IrValue};
#[cfg(feature = "codegen-tests")]
use serde_json::{Value, json};

struct FixtureDir(PathBuf);

impl FixtureDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ferrule_cli_wave7_{label}_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, contents: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, contents).unwrap();
        path
    }
}

impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn import_strict(mfd_path: &Path) -> mfd::Imported {
    let imported = mfd::import_with_profile(
        mfd_path,
        &mfd::ImportOptions::default().with_package_root(mfd_path.parent().unwrap()),
        mfd::ImportProfile::Executable,
    )
    .expect("fixture should import cleanly under executable profile")
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(
        engine::validate(&imported.project).is_empty(),
        "{:?}",
        engine::validate(&imported.project)
    );
    imported
}

fn write_gated_lookup_and_first_scalar_design(dir: &FixtureDir) -> PathBuf {
    dir.write(
        "primary.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "orders": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "orderId": { "type": "string" },
                  "packages": {
                    "type": "array",
                    "items": {
                      "type": "object",
                      "properties": {
                        "tracking": { "type": "string" }
                      }
                    }
                  }
                },
                "required": ["orderId", "packages"]
              }
            }
          },
          "required": ["orders"]
        }"#,
    );
    dir.write(
        "refdata.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "warehouse": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": { "code": { "type": "string" } },
                "required": ["code"]
              }
            },
            "orders": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "orderId": { "type": "string" },
                  "tier": { "type": "string" }
                },
                "required": ["orderId", "tier"]
              }
            }
          },
          "required": ["warehouse", "orders"]
        }"#,
    );
    dir.write(
        "lookup_target.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "results": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "orderId": { "type": "string" },
                  "warehouseCode": { "type": "string" },
                  "tier": { "type": "string" },
                  "firstTracking": { "type": "string" }
                },
                "required": ["orderId", "warehouseCode", "tier", "firstTracking"]
              }
            }
          },
          "required": ["results"]
        }"#,
    );
    dir.write(
        "gated_lookup.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Primary" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" outkey="100">
                <entry name="orders" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" outkey="101">
                    <entry name="orderId" type="json-property"><entry name="string" outkey="102"/></entry>
                    <entry name="packages" type="json-property"><entry name="array"><entry name="item" type="json-item">
                      <entry name="object" outkey="105">
                        <entry name="tracking" type="json-property"><entry name="string" outkey="106"/></entry>
                      </entry>
                    </entry></entry></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="primary.schema.json" inputinstance="primary.json"/>
          </data>
        </component>
        <component name="RefData" library="json" uid="11" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="warehouse" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" outkey="110">
                    <entry name="code" type="json-property"><entry name="string" outkey="111"/></entry>
                  </entry>
                </entry></entry></entry>
                <entry name="orders" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" outkey="112">
                    <entry name="orderId" type="json-property"><entry name="string" outkey="113"/></entry>
                    <entry name="tier" type="json-property"><entry name="string" outkey="114"/></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="refdata.schema.json" inputinstance="refdata.json"/>
          </data>
        </component>

        <component name="constant" library="core" uid="20" kind="2"><targets><datapoint pos="0" key="200"/></targets><data><constant value="true" datatype="boolean"/></data></component>
        <component name="constant" library="core" uid="21" kind="2"><targets><datapoint pos="0" key="201"/></targets><data><constant value="1" datatype="integer"/></data></component>
        <component name="constant" library="core" uid="22" kind="2"><targets><datapoint pos="0" key="202"/></targets><data><constant value="" datatype="string"/></data></component>
        <component name="constant" library="core" uid="23" kind="2"><targets><datapoint pos="0" key="203"/></targets><data><constant value="NONE" datatype="string"/></data></component>
        <component name="constant" library="core" uid="24" kind="2"><targets><datapoint pos="0" key="204"/></targets><data><constant value="ref order count mismatch" datatype="string"/></data></component>
        <component name="constant" library="core" uid="25" kind="2"><targets><datapoint pos="0" key="205"/></targets><data><constant value="warehouse count mismatch" datatype="string"/></data></component>
        <component name="constant" library="core" uid="27" kind="2"><targets><datapoint pos="0" key="207"/></targets><data><constant value="tier required" datatype="string"/></data></component>

        <component name="not-equal" library="core" uid="28" kind="5"><sources><datapoint pos="0" key="210"/><datapoint pos="1" key="211"/></sources><targets><datapoint pos="0" key="212"/></targets></component>
        <component name="filter" library="core" uid="29" kind="3"><sources><datapoint pos="0" key="213"/><datapoint pos="1" key="214"/></sources><targets><datapoint pos="0" key="215"/><datapoint pos="1" key="216"/></targets></component>
        <component name="exc_tier" library="core" uid="30" kind="18"><sources><datapoint pos="0" key="217"/><datapoint pos="1" key="218"/></sources></component>
        <component name="if-else" library="core" uid="31" kind="4"><sources><datapoint pos="0" key="219"/><datapoint pos="1" key="220"/><datapoint/></sources><targets><datapoint pos="0" key="221"/></targets></component>

        <component name="equal" library="core" uid="32" kind="5"><sources><datapoint pos="0" key="230"/><datapoint pos="1" key="231"/></sources><targets><datapoint pos="0" key="232"/></targets></component>
        <component name="filter" library="core" uid="33" kind="3"><sources><datapoint pos="0" key="233"/><datapoint pos="1" key="234"/></sources><targets><datapoint pos="0" key="235"/><datapoint/></targets></component>
        <component name="first-items" library="core" uid="34" kind="5"><sources><datapoint pos="0" key="236"/><datapoint pos="1" key="237"/></sources><targets><datapoint pos="0" key="238"/></targets></component>
        <component name="count" library="core" uid="35" kind="5"><sources><datapoint pos="0" key="239"/><datapoint pos="1" key="240"/></sources><targets><datapoint pos="0" key="241"/></targets></component>
        <component name="equal" library="core" uid="36" kind="5"><sources><datapoint pos="0" key="242"/><datapoint pos="1" key="243"/></sources><targets><datapoint pos="0" key="244"/></targets></component>
        <component name="filter" library="core" uid="37" kind="3"><sources><datapoint pos="0" key="245"/><datapoint pos="1" key="246"/></sources><targets><datapoint pos="0" key="247"/><datapoint pos="1" key="248"/></targets></component>
        <component name="exc_order_ref" library="core" uid="38" kind="18"><sources><datapoint pos="0" key="249"/><datapoint pos="1" key="250"/></sources></component>
        <component name="filter" library="core" uid="39" kind="3"><sources><datapoint pos="0" key="251"/><datapoint pos="1" key="252"/></sources><targets><datapoint pos="0" key="253"/><datapoint/></targets></component>
        <component name="MatchedOrder" library="json" uid="40" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="260">
                  <entry name="orderId" type="json-property" expanded="1"><entry name="string" inpkey="261"/></entry>
                  <entry name="tier" type="json-property" expanded="1"><entry name="string" inpkey="262" outkey="263"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root><entry name="root"/><entry name="object"/><entry name="orders" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root>
            </parameter>
            <json schema="refdata.schema.json"/>
          </data>
        </component>

        <component name="count" library="core" uid="41" kind="5"><sources><datapoint pos="0" key="270"/><datapoint pos="1" key="271"/></sources><targets><datapoint pos="0" key="272"/></targets></component>
        <component name="equal" library="core" uid="42" kind="5"><sources><datapoint pos="0" key="273"/><datapoint pos="1" key="274"/></sources><targets><datapoint pos="0" key="275"/></targets></component>
        <component name="filter" library="core" uid="43" kind="3"><sources><datapoint pos="0" key="276"/><datapoint pos="1" key="277"/></sources><targets><datapoint pos="0" key="278"/><datapoint pos="1" key="279"/></targets></component>
        <component name="exc_wh" library="core" uid="44" kind="18"><sources><datapoint pos="0" key="280"/><datapoint pos="1" key="281"/></sources></component>
        <component name="first-items" library="core" uid="45" kind="5"><sources><datapoint pos="0" key="282"/><datapoint pos="1" key="283"/></sources><targets><datapoint pos="0" key="284"/></targets></component>
        <component name="if-else" library="core" uid="46" kind="4"><sources><datapoint pos="0" key="285"/><datapoint pos="1" key="286"/><datapoint/></sources><targets><datapoint pos="0" key="287"/></targets></component>
        <component name="Warehouse" library="json" uid="47" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="290">
                  <entry name="code" type="json-property" expanded="1"><entry name="string" inpkey="291" outkey="292"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root><entry name="root"/><entry name="object"/><entry name="warehouse" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root>
            </parameter>
            <json schema="refdata.schema.json"/>
          </data>
        </component>

        <component name="first-items" library="core" uid="55" kind="5"><sources><datapoint pos="0" key="330"/><datapoint pos="1" key="331"/></sources><targets><datapoint pos="0" key="332"/></targets></component>
        <component name="normalize-space" library="core" uid="56" kind="5"><sources><datapoint pos="0" key="333"/></sources><targets><datapoint pos="0" key="334"/></targets></component>
        <component name="not-equal" library="core" uid="57" kind="5"><sources><datapoint pos="0" key="335"/><datapoint pos="1" key="336"/></sources><targets><datapoint pos="0" key="337"/></targets></component>
        <component name="filter" library="core" uid="58" kind="3"><sources><datapoint pos="0" key="338"/><datapoint pos="1" key="339"/></sources><targets><datapoint pos="0" key="340"/><datapoint/></targets></component>
        <component name="substitute-missing" library="core" uid="59" kind="5"><sources><datapoint pos="0" key="341"/><datapoint pos="1" key="342"/></sources><targets><datapoint pos="0" key="343"/></targets></component>

        <component name="Target" library="json" uid="60" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="results" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" inpkey="500">
                    <entry name="orderId" type="json-property"><entry name="string" inpkey="501"/></entry>
                    <entry name="warehouseCode" type="json-property"><entry name="string" inpkey="502"/></entry>
                    <entry name="tier" type="json-property"><entry name="string" inpkey="503"/></entry>
                    <entry name="firstTracking" type="json-property"><entry name="string" inpkey="505"/></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="lookup_target.schema.json" outputinstance="target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="113" to="230"/><edge from="102" to="231"/>
        <edge from="112" to="233"/><edge from="232" to="234"/>
        <edge from="235" to="236"/><edge from="201" to="237"/>
        <edge from="101" to="239"/><edge from="235" to="240"/>
        <edge from="241" to="242"/><edge from="201" to="243"/>
        <edge from="200" to="245"/><edge from="244" to="246"/>
        <edge from="248" to="249"/><edge from="204" to="250"/>
        <edge from="238" to="251"/><edge from="247" to="252"/>
        <edge from="253" to="260"/><edge from="113" to="261"/><edge from="114" to="262"/>

        <edge from="263" to="210"/><edge from="202" to="211"/>
        <edge from="200" to="213"/><edge from="212" to="214"/>
        <edge from="216" to="217"/><edge from="207" to="218"/>
        <edge from="215" to="219"/><edge from="263" to="220"/>

        <edge from="100" to="270"/><edge from="110" to="271"/>
        <edge from="272" to="273"/><edge from="201" to="274"/>
        <edge from="200" to="276"/><edge from="275" to="277"/>
        <edge from="279" to="280"/><edge from="205" to="281"/>
        <edge from="110" to="282"/><edge from="201" to="283"/>
        <edge from="278" to="285"/><edge from="284" to="286"/>
        <edge from="287" to="290"/><edge from="111" to="291"/>

        <edge from="106" to="330"/><edge from="201" to="331"/>
        <edge from="332" to="333"/>
        <edge from="334" to="335"/><edge from="202" to="336"/>
        <edge from="332" to="338"/><edge from="337" to="339"/>
        <edge from="340" to="341"/><edge from="203" to="342"/>

        <edge from="101" to="500"/>
        <edge from="102" to="501"/>
        <edge from="292" to="502"/>
        <edge from="221" to="503"/>
        <edge from="343" to="505"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    )
}

fn write_constructed_array_loops_and_sum_design(dir: &FixtureDir) -> PathBuf {
    dir.write(
        "shipment.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "shipments": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "orderNo": { "type": "string" },
                  "cartons": {
                    "type": "array",
                    "items": {
                      "type": "object",
                      "properties": {
                        "sscc": { "type": "string" },
                        "items": {
                          "type": "array",
                          "items": {
                            "type": "object",
                            "properties": {
                              "lineKey": { "type": "string" },
                              "sku": { "type": "string" },
                              "qty": { "type": "integer" }
                            },
                            "required": ["lineKey", "sku", "qty"]
                          }
                        }
                      },
                      "required": ["sscc", "items"]
                    }
                  }
                },
                "required": ["orderNo", "cartons"]
              }
            }
          },
          "required": ["shipments"]
        }"#,
    );
    dir.write(
        "working.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "rows": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "order": { "type": "string" },
                  "cartonKey": { "type": "string" },
                  "lineKey": { "type": "string" },
                  "sscc": { "type": "string" },
                  "sku": { "type": "string" },
                  "qty": { "type": "integer" }
                },
                "required": ["order", "cartonKey", "lineKey", "sscc", "sku", "qty"]
              }
            },
            "groups": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "order": { "type": "string" },
                  "cartonKey": { "type": "string" },
                  "lineKey": { "type": "string" },
                  "sscc": { "type": "string" },
                  "rows": {
                    "type": "array",
                    "items": {
                      "type": "object",
                      "properties": {
                        "order": { "type": "string" },
                        "cartonKey": { "type": "string" },
                        "lineKey": { "type": "string" },
                        "sscc": { "type": "string" },
                        "sku": { "type": "string" },
                        "qty": { "type": "integer" }
                      },
                      "required": ["order", "cartonKey", "lineKey", "sscc", "sku", "qty"]
                    }
                  }
                },
                "required": ["order", "cartonKey", "lineKey", "sscc", "rows"]
              }
            }
          }
        }"#,
    );
    dir.write(
        "summary.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "orders": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "orderNo": { "type": "string" },
                  "totalQty": { "type": "integer" },
                  "packs": {
                    "type": "array",
                    "items": {
                      "type": "object",
                      "properties": {
                        "sscc": { "type": "string" },
                        "lineKey": { "type": "string" },
                        "lines": {
                          "type": "array",
                          "items": {
                            "type": "object",
                            "properties": {
                              "sku": { "type": "string" },
                              "qty": { "type": "integer" }
                            },
                            "required": ["sku", "qty"]
                          }
                        }
                      },
                      "required": ["sscc", "lineKey", "lines"]
                    }
                  }
                },
                "required": ["orderNo", "totalQty", "packs"]
              }
            }
          },
          "required": ["orders"]
        }"#,
    );
    dir.write(
        "constructed_loops_sum.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Source" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="shipments" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" outkey="100">
                    <entry name="orderNo" type="json-property"><entry name="string" outkey="101"/></entry>
                    <entry name="cartons" type="json-property"><entry name="array"><entry name="item" type="json-item">
                      <entry name="object" outkey="102">
                        <entry name="sscc" type="json-property"><entry name="string" outkey="103"/></entry>
                        <entry name="items" type="json-property"><entry name="array"><entry name="item" type="json-item">
                          <entry name="object" outkey="104">
                            <entry name="lineKey" type="json-property"><entry name="string" outkey="105"/></entry>
                            <entry name="sku" type="json-property"><entry name="string" outkey="106"/></entry>
                            <entry name="qty" type="json-property"><entry name="number" outkey="107"/></entry>
                          </entry>
                        </entry></entry></entry>
                      </entry>
                    </entry></entry></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="shipment.schema.json" inputinstance="shipment.json"/>
          </data>
        </component>

        <component name="constant" library="core" uid="15" kind="2"><targets><datapoint pos="0" key="150"/></targets><data><constant value=":" datatype="string"/></data></component>
        <component name="constant" library="core" uid="16" kind="2"><targets><datapoint pos="0" key="151"/></targets><data><constant value="1" datatype="integer"/></data></component>
        <component name="constant" library="core" uid="17" kind="2"><targets><datapoint pos="0" key="152"/></targets><data><constant value="true" datatype="boolean"/></data></component>
        <component name="constant" library="core" uid="18" kind="2"><targets><datapoint pos="0" key="153"/></targets><data><constant value="" datatype="string"/></data></component>
        <component name="constant" library="core" uid="19" kind="2"><targets><datapoint pos="0" key="154"/></targets><data><constant value="sscc required" datatype="string"/></data></component>

        <component name="position" library="core" uid="20" kind="5"><sources><datapoint pos="0" key="200"/></sources><targets><datapoint pos="0" key="201"/></targets></component>
        <component name="string" library="core" uid="21" kind="5"><sources><datapoint pos="0" key="202"/></sources><targets><datapoint pos="0" key="203"/></targets></component>
        <component name="position" library="core" uid="22" kind="5"><sources><datapoint pos="0" key="204"/></sources><targets><datapoint pos="0" key="205"/></targets></component>
        <component name="string" library="core" uid="23" kind="5"><sources><datapoint pos="0" key="206"/></sources><targets><datapoint pos="0" key="207"/></targets></component>
        <component name="concat" library="core" uid="24" kind="5"><sources><datapoint pos="0" key="208"/><datapoint pos="1" key="209"/><datapoint pos="2" key="210"/></sources><targets><datapoint pos="0" key="211"/></targets></component>

        <component name="DetailRows" library="json" uid="30" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="array" expanded="1">
                  <entry name="item" type="json-item" expanded="1">
                    <entry name="object" expanded="1" inpkey="300" outkey="310">
                      <entry name="order" type="json-property" expanded="1"><entry name="string" inpkey="301" outkey="311"/></entry>
                      <entry name="cartonKey" type="json-property" expanded="1"><entry name="string" inpkey="302" outkey="312"/></entry>
                      <entry name="lineKey" type="json-property" expanded="1"><entry name="string" inpkey="303" outkey="313"/></entry>
                      <entry name="sscc" type="json-property" expanded="1"><entry name="string" inpkey="304" outkey="314"/></entry>
                      <entry name="sku" type="json-property" expanded="1"><entry name="string" inpkey="305" outkey="315"/></entry>
                      <entry name="qty" type="json-property" expanded="1"><entry name="number" inpkey="306" outkey="316"/></entry>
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

        <component name="equal" library="core" uid="31" kind="5"><sources><datapoint pos="0" key="320"/><datapoint pos="1" key="321"/></sources><targets><datapoint pos="0" key="322"/></targets></component>
        <component name="filter" library="core" uid="32" kind="3"><sources><datapoint pos="0" key="323"/><datapoint pos="1" key="324"/></sources><targets><datapoint pos="0" key="325"/><datapoint/></targets></component>
        <component name="OrderTotalDetails" library="json" uid="33" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="330">
                  <entry name="order" type="json-property" expanded="1"><entry name="string" inpkey="331"/></entry>
                  <entry name="cartonKey" type="json-property" expanded="1"><entry name="string" inpkey="332"/></entry>
                  <entry name="lineKey" type="json-property" expanded="1"><entry name="string" inpkey="333"/></entry>
                  <entry name="sscc" type="json-property" expanded="1"><entry name="string" inpkey="334"/></entry>
                  <entry name="sku" type="json-property" expanded="1"><entry name="string" inpkey="335"/></entry>
                  <entry name="qty" type="json-property" expanded="1"><entry name="number" inpkey="336" outkey="337"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root><entry name="root"/><entry name="object"/><entry name="rows" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root>
            </parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>
        <component name="sum" library="core" uid="34" kind="5"><sources><datapoint pos="0" key="340"/><datapoint pos="1" key="341"/></sources><targets><datapoint pos="0" key="342"/></targets></component>

        <component name="concat" library="core" uid="35" kind="5"><sources><datapoint pos="0" key="350"/><datapoint pos="1" key="351"/><datapoint pos="2" key="352"/></sources><targets><datapoint pos="0" key="353"/></targets></component>
        <component name="group-by" library="core" uid="36" kind="5"><sources><datapoint pos="0" key="354"/><datapoint pos="1" key="355"/></sources><targets><datapoint pos="0" key="356"/><datapoint pos="1" key="357"/></targets></component>
        <component name="first-items" library="core" uid="37" kind="5"><sources><datapoint pos="0" key="358"/><datapoint pos="1" key="359"/></sources><targets><datapoint pos="0" key="360"/></targets></component>
        <component name="FirstGroupDetail" library="json" uid="38" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="361">
                  <entry name="order" type="json-property" expanded="1"><entry name="string" inpkey="362" outkey="372"/></entry>
                  <entry name="cartonKey" type="json-property" expanded="1"><entry name="string" inpkey="363" outkey="373"/></entry>
                  <entry name="lineKey" type="json-property" expanded="1"><entry name="string" inpkey="364" outkey="374"/></entry>
                  <entry name="sscc" type="json-property" expanded="1"><entry name="string" inpkey="365" outkey="375"/></entry>
                  <entry name="sku" type="json-property" expanded="1"><entry name="string" inpkey="366"/></entry>
                  <entry name="qty" type="json-property" expanded="1"><entry name="number" inpkey="367"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root><entry name="root"/><entry name="object"/><entry name="rows" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root>
            </parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="ContainerGroups" library="json" uid="39" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="array" expanded="1">
                  <entry name="item" type="json-item" expanded="1">
                    <entry name="object" expanded="1" inpkey="380" outkey="400">
                      <entry name="order" type="json-property" expanded="1"><entry name="string" inpkey="381" outkey="401"/></entry>
                      <entry name="cartonKey" type="json-property" expanded="1"><entry name="string" inpkey="382" outkey="402"/></entry>
                      <entry name="lineKey" type="json-property" expanded="1"><entry name="string" inpkey="383" outkey="403"/></entry>
                      <entry name="sscc" type="json-property" expanded="1"><entry name="string" inpkey="384" outkey="404"/></entry>
                      <entry name="rows" type="json-property" expanded="1">
                        <entry name="array" expanded="1">
                          <entry name="item" type="json-item" expanded="1">
                            <entry name="object" expanded="1" inpkey="385" outkey="405">
                              <entry name="order" type="json-property" expanded="1"><entry name="string" inpkey="386" outkey="406"/></entry>
                              <entry name="cartonKey" type="json-property" expanded="1"><entry name="string" inpkey="387" outkey="407"/></entry>
                              <entry name="lineKey" type="json-property" expanded="1"><entry name="string" inpkey="388" outkey="408"/></entry>
                              <entry name="sscc" type="json-property" expanded="1"><entry name="string" inpkey="389" outkey="409"/></entry>
                              <entry name="sku" type="json-property" expanded="1"><entry name="string" inpkey="390" outkey="410"/></entry>
                              <entry name="qty" type="json-property" expanded="1"><entry name="number" inpkey="391" outkey="411"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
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

        <component name="equal" library="core" uid="40" kind="5"><sources><datapoint pos="0" key="420"/><datapoint pos="1" key="421"/></sources><targets><datapoint pos="0" key="422"/></targets></component>
        <component name="filter" library="core" uid="41" kind="3"><sources><datapoint pos="0" key="423"/><datapoint pos="1" key="424"/></sources><targets><datapoint pos="0" key="425"/><datapoint/></targets></component>
        <component name="CurrentOrderGroups" library="json" uid="42" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="430" outkey="450">
                  <entry name="order" type="json-property" expanded="1"><entry name="string" inpkey="431"/></entry>
                  <entry name="cartonKey" type="json-property" expanded="1"><entry name="string" inpkey="432"/></entry>
                  <entry name="lineKey" type="json-property" expanded="1"><entry name="string" inpkey="433" outkey="453"/></entry>
                  <entry name="sscc" type="json-property" expanded="1"><entry name="string" inpkey="434" outkey="454"/></entry>
                  <entry name="rows" type="json-property" expanded="1">
                    <entry name="array" expanded="1">
                      <entry name="item" type="json-item" expanded="1">
                        <entry name="object" expanded="1" inpkey="435" outkey="455">
                          <entry name="order" type="json-property" expanded="1"><entry name="string" inpkey="436" outkey="456"/></entry>
                          <entry name="cartonKey" type="json-property" expanded="1"><entry name="string" inpkey="437" outkey="457"/></entry>
                          <entry name="lineKey" type="json-property" expanded="1"><entry name="string" inpkey="438" outkey="458"/></entry>
                          <entry name="sscc" type="json-property" expanded="1"><entry name="string" inpkey="439" outkey="459"/></entry>
                          <entry name="sku" type="json-property" expanded="1"><entry name="string" inpkey="440" outkey="460"/></entry>
                          <entry name="qty" type="json-property" expanded="1"><entry name="number" inpkey="441" outkey="461"/></entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root><entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root>
            </parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="CurrentGroupDetails" library="json" uid="43" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="470" outkey="480">
                  <entry name="order" type="json-property" expanded="1"><entry name="string" inpkey="471"/></entry>
                  <entry name="cartonKey" type="json-property" expanded="1"><entry name="string" inpkey="472"/></entry>
                  <entry name="lineKey" type="json-property" expanded="1"><entry name="string" inpkey="473"/></entry>
                  <entry name="sscc" type="json-property" expanded="1"><entry name="string" inpkey="474"/></entry>
                  <entry name="sku" type="json-property" expanded="1"><entry name="string" inpkey="475" outkey="485"/></entry>
                  <entry name="qty" type="json-property" expanded="1"><entry name="number" inpkey="476" outkey="486"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root><entry name="root"/><entry name="object"/><entry name="rows" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root>
            </parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="not-equal" library="core" uid="44" kind="5"><sources><datapoint pos="0" key="490"/><datapoint pos="1" key="491"/></sources><targets><datapoint pos="0" key="492"/></targets></component>
        <component name="filter" library="core" uid="45" kind="3"><sources><datapoint pos="0" key="493"/><datapoint pos="1" key="494"/></sources><targets><datapoint pos="0" key="495"/><datapoint pos="1" key="496"/></targets></component>
        <component name="exc_sscc" library="core" uid="46" kind="18"><sources><datapoint pos="0" key="497"/><datapoint pos="1" key="498"/></sources></component>
        <component name="if-else" library="core" uid="47" kind="4"><sources><datapoint pos="0" key="499"/><datapoint pos="1" key="500"/><datapoint/></sources><targets><datapoint pos="0" key="501"/></targets></component>

        <component name="Target" library="json" uid="50" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="orders" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" inpkey="600">
                    <entry name="orderNo" type="json-property"><entry name="string" inpkey="601"/></entry>
                    <entry name="totalQty" type="json-property"><entry name="number" inpkey="602"/></entry>
                    <entry name="packs" type="json-property"><entry name="array"><entry name="item" type="json-item">
                      <entry name="object" inpkey="603">
                        <entry name="sscc" type="json-property"><entry name="string" inpkey="604"/></entry>
                        <entry name="lineKey" type="json-property"><entry name="string" inpkey="605"/></entry>
                        <entry name="lines" type="json-property"><entry name="array"><entry name="item" type="json-item">
                          <entry name="object" inpkey="606">
                            <entry name="sku" type="json-property"><entry name="string" inpkey="607"/></entry>
                            <entry name="qty" type="json-property"><entry name="number" inpkey="608"/></entry>
                          </entry>
                        </entry></entry></entry>
                      </entry>
                    </entry></entry></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="summary.schema.json" outputinstance="summary.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="100" to="200"/><edge from="201" to="202"/>
        <edge from="102" to="204"/><edge from="205" to="206"/>
        <edge from="203" to="208"/><edge from="150" to="209"/><edge from="207" to="210"/>

        <edge from="104" to="300"/>
        <edge from="101" to="301"/><edge from="211" to="302"/><edge from="105" to="303"/>
        <edge from="103" to="304"/><edge from="106" to="305"/><edge from="107" to="306"/>

        <edge from="311" to="320"/><edge from="101" to="321"/>
        <edge from="310" to="323"/><edge from="322" to="324"/>
        <edge from="325" to="330"/>
        <edge from="311" to="331"/><edge from="312" to="332"/><edge from="313" to="333"/>
        <edge from="314" to="334"/><edge from="315" to="335"/><edge from="316" to="336"/>
        <edge from="100" to="340"/><edge from="337" to="341"/>

        <edge from="312" to="350"/><edge from="150" to="351"/><edge from="313" to="352"/>
        <edge from="310" to="354"/><edge from="353" to="355"/>
        <edge from="310" to="358"/><edge from="151" to="359"/>
        <edge from="360" to="361"/>
        <edge from="311" to="362"/><edge from="312" to="363"/><edge from="313" to="364"/>
        <edge from="314" to="365"/><edge from="315" to="366"/><edge from="316" to="367"/>
        <edge from="356" to="380"/>
        <edge from="372" to="381"/><edge from="373" to="382"/><edge from="374" to="383"/><edge from="375" to="384"/>
        <edge from="310" to="385"/>
        <edge from="311" to="386"/><edge from="312" to="387"/><edge from="313" to="388"/>
        <edge from="314" to="389"/><edge from="315" to="390"/><edge from="316" to="391"/>

        <edge from="401" to="420"/><edge from="101" to="421"/>
        <edge from="400" to="423"/><edge from="422" to="424"/>
        <edge from="425" to="430"/>
        <edge from="401" to="431"/><edge from="402" to="432"/><edge from="403" to="433"/><edge from="404" to="434"/>
        <edge from="405" to="435"/>
        <edge from="406" to="436"/><edge from="407" to="437"/><edge from="408" to="438"/>
        <edge from="409" to="439"/><edge from="410" to="440"/><edge from="411" to="441"/>

        <edge from="455" to="470"/>
        <edge from="456" to="471"/><edge from="457" to="472"/><edge from="458" to="473"/>
        <edge from="459" to="474"/><edge from="460" to="475"/><edge from="461" to="476"/>

        <edge from="454" to="490"/><edge from="153" to="491"/>
        <edge from="152" to="493"/><edge from="492" to="494"/>
        <edge from="496" to="497"/><edge from="154" to="498"/>
        <edge from="495" to="499"/><edge from="454" to="500"/>

        <edge from="100" to="600"/><edge from="101" to="601"/><edge from="342" to="602"/>
        <edge from="450" to="603"/><edge from="501" to="604"/><edge from="453" to="605"/>
        <edge from="480" to="606"/><edge from="485" to="607"/><edge from="486" to="608"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    )
}

#[cfg(feature = "codegen-tests")]
fn encode_instance(instance: &Instance) -> Value {
    match instance {
        Instance::Group(fields) => json!({
            "kind": "group",
            "fields": fields
                .iter()
                .map(|(name, value)| json!({ "name": name, "value": encode_instance(value) }))
                .collect::<Vec<_>>(),
        }),
        Instance::Repeated(items) => json!({
            "kind": "repeated",
            "items": items.iter().map(encode_instance).collect::<Vec<_>>(),
        }),
        Instance::MappedSequence(items) => json!({
            "kind": "mapped_sequence",
            "items": items.iter().map(encode_instance).collect::<Vec<_>>(),
        }),
        Instance::Scalar(IrValue::JsonNull(_)) => json!({ "kind": "json_null" }),
        Instance::Scalar(value) => json!({
            "kind": "scalar",
            "value": match value {
                IrValue::Null => Value::Null,
                IrValue::String(text) => Value::String(text.clone()),
                IrValue::Int(number) => json!(number),
                IrValue::Bool(flag) => Value::Bool(*flag),
                other => panic!("unexpected scalar: {other:?}"),
            },
        }),
        other => panic!("unexpected instance: {other:?}"),
    }
}

#[test]
fn wave7_patterns_emit_rust_and_csharp() {
    let dir = FixtureDir::new("emit");
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime");
    for (label, mfd_path) in [
        (
            "gated_lookup_first",
            write_gated_lookup_and_first_scalar_design(&dir),
        ),
        (
            "constructed_loops_sum",
            write_constructed_array_loops_and_sum_design(&dir),
        ),
    ] {
        let imported = import_strict(&mfd_path);
        let program = codegen::lower(&imported.project)
            .unwrap_or_else(|err| panic!("{label}: codegen::lower failed: {err}"));
        codegen_rust::emit(
            &program,
            &codegen_rust::Options {
                package_name: format!("wave7-{label}"),
                runtime_dependency: codegen_rust::RuntimeDependency::Path(
                    runtime.display().to_string(),
                ),
            },
        )
        .unwrap_or_else(|err| panic!("{label}: codegen_rust::emit failed: {err}"));
        codegen_csharp::emit(&program)
            .unwrap_or_else(|err| panic!("{label}: codegen_csharp::emit failed: {err}"));
    }
}

#[cfg(feature = "codegen-tests")]
#[test]
fn wave7_patterns_match_interpreter_rust_and_csharp() -> Result<(), Box<dyn std::error::Error>> {
    use std::process::Command;

    use cli::{GenerateTarget, generate_project};

    const RUST_HOST: &str = r#"use codegen_runtime::{NamedInput, RuntimeError, serialize_json};
use ferrule_generated_mapping::{execute, execute_with_sources};
use ir::{Instance, Value};
use serde_json::{Value as JsonValue, json};

fn decode(node: &JsonValue) -> Instance {
    match node["kind"].as_str().unwrap() {
        "group" => Instance::Group(
            node["fields"]
                .as_array()
                .unwrap()
                .iter()
                .map(|field| (field["name"].as_str().unwrap().to_string(), decode(&field["value"])))
                .collect::<Vec<_>>()
                .into(),
        ),
        "repeated" => Instance::Repeated(
            node["items"].as_array().unwrap().iter().map(decode).collect(),
        ),
        "mapped_sequence" => Instance::MappedSequence(
            node["items"].as_array().unwrap().iter().map(decode).collect(),
        ),
        "json_null" => Instance::Scalar(Value::json_null()),
        "scalar" => Instance::Scalar(match &node["value"] {
            JsonValue::Null => Value::Null,
            JsonValue::String(text) => Value::String(text.clone()),
            JsonValue::Number(num) => Value::Int(num.as_i64().unwrap()),
            JsonValue::Bool(flag) => Value::Bool(*flag),
            other => panic!("unsupported scalar: {other:?}"),
        }),
        other => panic!("unsupported kind: {other}"),
    }
}

fn main() {
    let cases: Vec<JsonValue> =
        serde_json::from_slice(&std::fs::read("cases.json").unwrap()).unwrap();
    let target_schema = std::fs::read_to_string("target-schema.json").unwrap();
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let input = decode(&case["input"]);
        let extras: Vec<(String, Instance)> = case["extra_sources"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .map(|item| {
                        (
                            item["name"].as_str().unwrap().to_string(),
                            decode(&item["instance"]),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let result = if extras.is_empty() {
            execute(&input)
        } else {
            let named: Vec<NamedInput<'_>> = extras
                .iter()
                .map(|(name, instance)| NamedInput {
                    name: name.as_str(),
                    instance,
                })
                .collect();
            execute_with_sources(&input, &named)
        };
        if let Some(expected_err) = case.get("expected_error").filter(|v| !v.is_null()) {
            let expected_rule = expected_err["rule"].as_u64().unwrap() as usize;
            let expected_msg = expected_err["message"].as_str().map(str::to_string);
            assert_eq!(
                result,
                Err(RuntimeError::MappingFailure {
                    rule: expected_rule,
                    message: expected_msg,
                }),
                "rust failure parity {name}"
            );
        } else {
            let output = result.unwrap_or_else(|err| panic!("rust unexpected error {name}: {err:?}"));
            let actual: JsonValue =
                serde_json::from_str(&serialize_json(&target_schema, &output).unwrap()).unwrap();
            assert_eq!(&actual, &case["expected_json"], "rust json parity {name}");
        }
    }
    let _ = json!(null);
}
"#;

    const CSHARP_HOST: &str = r#"using System.Text.Json;
using System.Text.Json.Nodes;
using Ferrule.Generated;
using Ferrule.Runtime;

using var cases = JsonDocument.Parse(File.ReadAllText("cases.json"));
var targetSchema = File.ReadAllText("target-schema.json");
foreach (var test in cases.RootElement.EnumerateArray())
{
    var name = test.GetProperty("name").GetString()!;
    var input = Decode(test.GetProperty("input"));
    var extras = new List<NamedInput>();
    if (test.TryGetProperty("extra_sources", out var extraProp) && extraProp.ValueKind == JsonValueKind.Array)
    {
        foreach (var item in extraProp.EnumerateArray())
        {
            extras.Add(new NamedInput(item.GetProperty("name").GetString()!, Decode(item.GetProperty("instance"))));
        }
    }
    var hasExpectedError = test.TryGetProperty("expected_error", out var errProp) && errProp.ValueKind == JsonValueKind.Object;
    if (hasExpectedError)
    {
        var expectedRule = errProp.GetProperty("rule").GetInt32();
        var expectedMsg = errProp.TryGetProperty("message", out var msgProp) && msgProp.ValueKind == JsonValueKind.String
            ? msgProp.GetString()
            : null;
        try
        {
            _ = extras.Count == 0
                ? GeneratedMapping.Execute(input)
                : GeneratedMapping.ExecuteWithSources(input, extras);
        }
        catch (FerruleRuntimeException ex) when (
            ex.Error == FerruleRuntimeError.MappingFailure &&
            ex.FailureRule == expectedRule &&
            ex.MappingFailureMessage == expectedMsg)
        {
            continue;
        }
        throw new Exception($"C# failure parity mismatch for {name}: expected rule={expectedRule} message={expectedMsg}");
    }
    var output = extras.Count == 0
        ? GeneratedMapping.Execute(input)
        : GeneratedMapping.ExecuteWithSources(input, extras);
    var expectedJson = JsonNode.Parse(test.GetProperty("expected_json").GetRawText())!;
    var actualJson = JsonNode.Parse(FerruleJson.Serialize(targetSchema, output))!;
    if (!JsonNode.DeepEquals(actualJson, expectedJson))
    {
        throw new Exception($"C# JSON parity mismatch for {name}:\nexpected: {expectedJson.ToJsonString()}\nactual:   {actualJson.ToJsonString()}");
    }
}

static FerruleInstance Decode(JsonElement node) => node.GetProperty("kind").GetString() switch
{
    "group" => new FerruleGroup(node.GetProperty("fields").EnumerateArray().Select(field =>
        new FerruleField(field.GetProperty("name").GetString()!, Decode(field.GetProperty("value"))))),
    "repeated" => new FerruleRepeated(node.GetProperty("items").EnumerateArray().Select(Decode)),
    "mapped_sequence" => new FerruleMappedSequence(node.GetProperty("items").EnumerateArray().Select(Decode)),
    "json_null" => new FerruleScalar(FerruleValue.JsonNull),
    "scalar" => new FerruleScalar(node.GetProperty("value").ValueKind switch
    {
        JsonValueKind.Null => FerruleValue.Null,
        JsonValueKind.String => FerruleValue.FromString(node.GetProperty("value").GetString()!),
        JsonValueKind.Number => FerruleValue.FromInt64(node.GetProperty("value").GetInt64()),
        JsonValueKind.True => FerruleValue.FromBoolean(true),
        JsonValueKind.False => FerruleValue.FromBoolean(false),
        _ => throw new Exception("Unsupported scalar"),
    }),
    _ => throw new Exception("Unsupported instance kind"),
};
"#;

    let root = FixtureDir::new("parity");
    let host_target = std::env::var_os("FERRULE_CODEGEN_HOST_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.0.join("cargo-target"));
    let dotnet_home = root.0.join(".dotnet-home");
    let nuget_packages = root.0.join(".nuget-packages");
    std::fs::create_dir_all(&dotnet_home)?;
    std::fs::create_dir_all(&nuget_packages)?;

    let verify_project = |label: &str,
                          project: &mapping::Project,
                          cases: Vec<Value>|
     -> Result<(), Box<dyn std::error::Error>> {
        let sub = root.0.join(label);
        std::fs::create_dir_all(&sub)?;
        let project_path = sub.join("project.json");
        std::fs::write(
            &project_path,
            mapping::project_file::encode_pretty(project)?,
        )?;
        let cases_bytes = serde_json::to_vec_pretty(&cases)?;
        let target_schema_bytes = serde_json::to_vec_pretty(&project.target)?;

        // 1. Compiled Rust execution parity.
        let rust_output = sub.join("rust");
        generate_project(
            &project_path,
            &rust_output,
            GenerateTarget::Rust {
                runtime_path: Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime"),
            },
        )?;
        let manifest_path = rust_output.join("Cargo.toml");
        let manifest = std::fs::read_to_string(&manifest_path)?;
        let ir_dep = serde_json::to_string(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../ir")
                .to_string_lossy()
                .replace('\\', "/"),
        )?;
        std::fs::write(
            manifest_path,
            manifest.replacen(
                "\n[workspace]",
                &format!(
                    "\nserde_json = {{ version = \"1\", features = [\"preserve_order\"] }}\nir = {{ path = {ir_dep} }}\n\n[workspace]"
                ),
                1,
            ),
        )?;
        std::fs::write(rust_output.join("cases.json"), &cases_bytes)?;
        std::fs::write(rust_output.join("target-schema.json"), &target_schema_bytes)?;
        std::fs::write(rust_output.join("src/main.rs"), RUST_HOST)?;
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let rust = Command::new(cargo)
            .args(["run", "--quiet"])
            .current_dir(&rust_output)
            .env("CARGO_BUILD_BUILD_DIR", &host_target)
            .env("CARGO_TARGET_DIR", &host_target)
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env("RUSTFLAGS", "-Dwarnings")
            .output()?;
        assert!(
            rust.status.success(),
            "generated Rust failed for {label}:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&rust.stdout),
            String::from_utf8_lossy(&rust.stderr)
        );

        // 2. Compiled C# execution parity.
        let csharp_output = sub.join("csharp");
        generate_project(&project_path, &csharp_output, GenerateTarget::CSharp)?;
        std::fs::write(csharp_output.join("cases.json"), &cases_bytes)?;
        std::fs::write(
            csharp_output.join("target-schema.json"),
            &target_schema_bytes,
        )?;
        let harness = csharp_output.join("Harness");
        std::fs::create_dir(&harness)?;
        std::fs::write(
            harness.join("Harness.csproj"),
            r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net10.0</TargetFramework>
    <ImplicitUsings>enable</ImplicitUsings>
    <Nullable>enable</Nullable>
    <TreatWarningsAsErrors>true</TreatWarningsAsErrors>
    <InvariantGlobalization>true</InvariantGlobalization>
    <NuGetAudit>false</NuGetAudit>
  </PropertyGroup>
  <ItemGroup><ProjectReference Include="../Ferrule.Generated.csproj" /></ItemGroup>
</Project>
"#,
        )?;
        std::fs::write(harness.join("Program.cs"), CSHARP_HOST)?;
        let csharp = Command::new("dotnet")
            .args([
                "run",
                "--project",
                "Harness/Harness.csproj",
                "--configuration",
                "Release",
                "-p:UseSharedCompilation=false",
            ])
            .current_dir(&csharp_output)
            .env("DOTNET_ADD_GLOBAL_TOOLS_TO_PATH", "false")
            .env("DOTNET_CLI_HOME", &dotnet_home)
            .env("DOTNET_SKIP_FIRST_TIME_EXPERIENCE", "1")
            .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
            .env("DOTNET_NOLOGO", "1")
            .env("NUGET_PACKAGES", &nuget_packages)
            .env("MSBUILDDISABLENODEREUSE", "1")
            .env("DOTNET_CLI_DO_NOT_USE_MSBUILD_SERVER", "1")
            .output()?;
        assert!(
            csharp.status.success(),
            "generated C# failed for {label}:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&csharp.stdout),
            String::from_utf8_lossy(&csharp.stderr)
        );
        Ok(())
    };

    // Suite 1: Gated lookup variables, true-gated if-else, single-first scalar reduction, and out-of-order exception gates.
    {
        let design = write_gated_lookup_and_first_scalar_design(&root);
        let imported = import_strict(&design);
        let ref_name = imported.project.extra_sources[0].name.clone();
        let ref_schema = &imported.project.extra_sources[0].schema;
        let mut cases = Vec::new();
        for (name, primary_json, ref_json) in [
            (
                "valid_present_blank_empty_packages",
                r#"{"orders":[{"orderId":"O1","packages":[{},{"tracking":"TRK-2"}]},{"orderId":"O2","packages":[{"tracking":"   "},{"tracking":"LATER"}]},{"orderId":"O3","packages":[]}]}"#,
                r#"{"warehouse":[{"code":"WH-01"}],"orders":[{"orderId":"O1","tier":"GOLD"},{"orderId":"O2","tier":"SILVER"},{"orderId":"O3","tier":"BRONZE"}]}"#,
            ),
            (
                "missing_tier_triggers_out_of_order_exception",
                r#"{"orders":[{"orderId":"O1","packages":[]}]}"#,
                r#"{"warehouse":[{"code":"WH-01"}],"orders":[{"orderId":"O1","tier":""}]}"#,
            ),
            (
                "missing_warehouse_triggers_gate_exception",
                r#"{"orders":[{"orderId":"O1","packages":[]}]}"#,
                r#"{"warehouse":[],"orders":[{"orderId":"O1","tier":"GOLD"}]}"#,
            ),
        ] {
            let primary = format_json::from_str(primary_json, &imported.project.source)?;
            let extra = format_json::from_str(ref_json, ref_schema)?;
            let extras = vec![(ref_name.clone(), extra.clone())];
            let run = engine::run_with_sources(&imported.project, &primary, extras);
            match run {
                Ok(output) => {
                    let expected_json: Value = serde_json::from_str(&format_json::to_string(
                        &imported.project.target,
                        &output,
                    )?)?;
                    cases.push(json!({
                        "name": name,
                        "input": encode_instance(&primary),
                        "extra_sources": [{"name": ref_name, "instance": encode_instance(&extra)}],
                        "expected_json": expected_json,
                    }));
                }
                Err(engine::EngineError::MappingFailure { rule, message }) => {
                    cases.push(json!({
                        "name": name,
                        "input": encode_instance(&primary),
                        "extra_sources": [{"name": ref_name, "instance": encode_instance(&extra)}],
                        "expected_error": {"rule": rule, "message": message},
                    }));
                }
                Err(other) => return Err(other.into()),
            }
        }
        verify_project("gated_lookup_first", &imported.project, cases)?;
    }

    // Suite 2: Constructed compute-when=once JSON array variables feeding grouped + member loops, filtered sum, and group-invariant exception.
    {
        let design = write_constructed_array_loops_and_sum_design(&root);
        let imported = import_strict(&design);
        let mut cases = Vec::new();
        for (name, payload) in [
            (
                "multi_order_grouped_and_summed",
                r#"{"shipments":[{"orderNo":"ORD-1","cartons":[{"sscc":"SSCC-A","items":[{"lineKey":"L1","sku":"S1","qty":2},{"lineKey":"L1","sku":"S2","qty":3},{"lineKey":"L2","sku":"S3","qty":5}]}]},{"orderNo":"ORD-2","cartons":[{"sscc":"SSCC-B","items":[{"lineKey":"L1","sku":"S9","qty":7}]}]}]}"#,
            ),
            ("empty_shipments", r#"{"shipments":[]}"#),
            (
                "blank_sscc_triggers_group_invariant_exception",
                r#"{"shipments":[{"orderNo":"ORD-1","cartons":[{"sscc":"","items":[{"lineKey":"L1","sku":"S1","qty":1}]}]}]}"#,
            ),
        ] {
            let input = format_json::from_str(payload, &imported.project.source)?;
            let run = engine::run(&imported.project, &input);
            match run {
                Ok(output) => {
                    let expected_json: Value = serde_json::from_str(&format_json::to_string(
                        &imported.project.target,
                        &output,
                    )?)?;
                    cases.push(json!({
                        "name": name,
                        "input": encode_instance(&input),
                        "expected_json": expected_json,
                    }));
                }
                Err(engine::EngineError::MappingFailure { rule, message }) => {
                    cases.push(json!({
                        "name": name,
                        "input": encode_instance(&input),
                        "expected_error": {"rule": rule, "message": message},
                    }));
                }
                Err(other) => return Err(other.into()),
            }
        }
        verify_project("constructed_loops_sum", &imported.project, cases)?;
    }

    Ok(())
}
