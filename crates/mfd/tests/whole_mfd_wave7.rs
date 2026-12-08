use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use ir::{Instance, Value};

struct FixtureDir(PathBuf);

impl FixtureDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ferrule_wave7_{label}_{}_{}",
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

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn import_executable(mfd_path: &Path) -> mfd::Imported {
    let imported = mfd::import_with_profile(
        mfd_path,
        &mfd::ImportOptions::default().with_package_root(mfd_path.parent().unwrap()),
        mfd::ImportProfile::Executable,
    )
    .unwrap_or_else(|err| {
        panic!(
            "expected executable import for {}: {err}",
            mfd_path.display()
        )
    })
    .imported;
    assert!(
        imported.warnings.is_empty(),
        "unexpected warnings: {:?}",
        imported.warnings
    );
    let issues = engine::validate(&imported.project);
    assert!(issues.is_empty(), "validation issues: {issues:?}");
    imported
}

#[test]
fn true_gated_if_else_single_first_scalar_and_lookup_variables() {
    let dir = FixtureDir::new("gated_lookup_first");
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
                  "addresses": {
                    "type": "array",
                    "items": {
                      "type": "object",
                      "properties": {
                        "city": { "type": "string" }
                      },
                      "required": ["city"]
                    }
                  },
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
                "required": ["orderId", "addresses", "packages"]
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
                "properties": {
                  "code": { "type": "string" }
                },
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
        "address.xsd",
        r#"<?xml version="1.0" encoding="UTF-8"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Addr">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="city" type="xs:string" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    dir.write(
        "target.schema.json",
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
                  "city": { "type": "string" },
                  "firstTracking": { "type": "string" }
                },
                "required": ["orderId", "warehouseCode", "tier", "city", "firstTracking"]
              }
            }
          },
          "required": ["results"]
        }"#,
    );
    let mfd_path = dir.write(
        "design.mfd",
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
                    <entry name="addresses" type="json-property"><entry name="array"><entry name="item" type="json-item">
                      <entry name="object" outkey="103">
                        <entry name="city" type="json-property"><entry name="string" outkey="104"/></entry>
                      </entry>
                    </entry></entry></entry>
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
        <component name="constant" library="core" uid="26" kind="2"><targets><datapoint pos="0" key="206"/></targets><data><constant value="address count mismatch" datatype="string"/></data></component>
        <component name="constant" library="core" uid="27" kind="2"><targets><datapoint pos="0" key="207"/></targets><data><constant value="tier required" datatype="string"/></data></component>

        <!-- Out-of-order exception BEFORE gate-defining exception -->
        <component name="not-equal" library="core" uid="28" kind="5"><sources><datapoint pos="0" key="210"/><datapoint pos="1" key="211"/></sources><targets><datapoint pos="0" key="212"/></targets></component>
        <component name="filter" library="core" uid="29" kind="3"><sources><datapoint pos="0" key="213"/><datapoint pos="1" key="214"/></sources><targets><datapoint pos="0" key="215"/><datapoint pos="1" key="216"/></targets></component>
        <component name="exc_tier" library="core" uid="30" kind="18"><sources><datapoint pos="0" key="217"/><datapoint pos="1" key="218"/></sources></component>
        <component name="if-else" library="core" uid="31" kind="4"><sources><datapoint pos="0" key="219"/><datapoint pos="1" key="220"/><datapoint/></sources><targets><datapoint pos="0" key="221"/></targets></component>

        <!-- MatchedOrder terminal-item JSON lookup variable gated by filter(true, count == 1) -->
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

        <!-- Warehouse terminal-item variable gated by if-else(filter(true, count == 1), first-items) -->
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

        <!-- PrimaryAddr XML lookup variable gated by filter(true, count(addresses) == 1) -->
        <component name="count" library="core" uid="48" kind="5"><sources><datapoint pos="0" key="300"/><datapoint pos="1" key="301"/></sources><targets><datapoint pos="0" key="302"/></targets></component>
        <component name="equal" library="core" uid="49" kind="5"><sources><datapoint pos="0" key="303"/><datapoint pos="1" key="304"/></sources><targets><datapoint pos="0" key="305"/></targets></component>
        <component name="filter" library="core" uid="50" kind="3"><sources><datapoint pos="0" key="306"/><datapoint pos="1" key="307"/></sources><targets><datapoint pos="0" key="308"/><datapoint pos="1" key="309"/></targets></component>
        <component name="exc_addr" library="core" uid="51" kind="18"><sources><datapoint pos="0" key="310"/><datapoint pos="1" key="311"/></sources></component>
        <component name="first-items" library="core" uid="52" kind="5"><sources><datapoint pos="0" key="312"/><datapoint pos="1" key="313"/></sources><targets><datapoint pos="0" key="314"/></targets></component>
        <component name="filter" library="core" uid="53" kind="3"><sources><datapoint pos="0" key="315"/><datapoint pos="1" key="316"/></sources><targets><datapoint pos="0" key="317"/><datapoint/></targets></component>
        <component name="PrimaryAddr" library="xml" uid="54" kind="14">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1">
                <entry name="Addr" expanded="1" inpkey="320">
                  <entry name="city" inpkey="321" outkey="322"/>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="Addr"/></root></parameter>
            <document schema="address.xsd" instanceroot="{}Addr"/>
          </data>
        </component>

        <!-- first-items(packages/tracking, 1) -> filter(normalize-space != "") -> substitute-missing(..., "NONE") -->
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
                    <entry name="city" type="json-property"><entry name="string" inpkey="504"/></entry>
                    <entry name="firstTracking" type="json-property"><entry name="string" inpkey="505"/></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="target.schema.json" outputinstance="target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <!-- MatchedOrder -->
        <edge from="113" to="230"/><edge from="102" to="231"/>
        <edge from="112" to="233"/><edge from="232" to="234"/>
        <edge from="235" to="236"/><edge from="201" to="237"/>
        <edge from="101" to="239"/><edge from="235" to="240"/>
        <edge from="241" to="242"/><edge from="201" to="243"/>
        <edge from="200" to="245"/><edge from="244" to="246"/>
        <edge from="248" to="249"/><edge from="204" to="250"/>
        <edge from="238" to="251"/><edge from="247" to="252"/>
        <edge from="253" to="260"/><edge from="113" to="261"/><edge from="114" to="262"/>

        <!-- Out-of-order tier guard & true-gated if-else -->
        <edge from="263" to="210"/><edge from="202" to="211"/>
        <edge from="200" to="213"/><edge from="212" to="214"/>
        <edge from="216" to="217"/><edge from="207" to="218"/>
        <edge from="215" to="219"/><edge from="263" to="220"/>

        <!-- Warehouse -->
        <edge from="100" to="270"/><edge from="110" to="271"/>
        <edge from="272" to="273"/><edge from="201" to="274"/>
        <edge from="200" to="276"/><edge from="275" to="277"/>
        <edge from="279" to="280"/><edge from="205" to="281"/>
        <edge from="110" to="282"/><edge from="201" to="283"/>
        <edge from="278" to="285"/><edge from="284" to="286"/>
        <edge from="287" to="290"/><edge from="111" to="291"/>

        <!-- PrimaryAddr XML lookup -->
        <edge from="101" to="300"/><edge from="103" to="301"/>
        <edge from="302" to="303"/><edge from="201" to="304"/>
        <edge from="200" to="306"/><edge from="305" to="307"/>
        <edge from="309" to="310"/><edge from="206" to="311"/>
        <edge from="103" to="312"/><edge from="201" to="313"/>
        <edge from="314" to="315"/><edge from="308" to="316"/>
        <edge from="317" to="320"/><edge from="104" to="321"/>

        <!-- first-items(tracking, 1) -> filter -> substitute-missing -->
        <edge from="106" to="330"/><edge from="201" to="331"/>
        <edge from="332" to="333"/>
        <edge from="334" to="335"/><edge from="202" to="336"/>
        <edge from="332" to="338"/><edge from="337" to="339"/>
        <edge from="340" to="341"/><edge from="203" to="342"/>

        <!-- Target bindings -->
        <edge from="101" to="500"/>
        <edge from="102" to="501"/>
        <edge from="292" to="502"/>
        <edge from="221" to="503"/>
        <edge from="322" to="504"/>
        <edge from="343" to="505"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_executable(&mfd_path);
    assert_eq!(imported.project.failure_rules.len(), 4);

    let ref_schema = &imported.project.extra_sources[0].schema;
    let ref_inst = format_json::from_str(
        r#"{"warehouse":[{"code":"WH-01"}],"orders":[{"orderId":"O1","tier":"GOLD"},{"orderId":"O2","tier":"SILVER"},{"orderId":"O3","tier":"BRONZE"}]}"#,
        ref_schema,
    )
    .unwrap();
    let extras = vec![(imported.project.extra_sources[0].name.clone(), ref_inst)];

    let primary_inst = format_json::from_str(
        r#"{
          "orders": [
            {"orderId":"O1","addresses":[{"city":"Reno"}],"packages":[{},{"tracking":"TRK-2"}]},
            {"orderId":"O2","addresses":[{"city":"Boise"}],"packages":[{"tracking":"   "},{"tracking":"TRK-LATER"}]},
            {"orderId":"O3","addresses":[{"city":"Denver"}],"packages":[]}
          ]
        }"#,
        &imported.project.source,
    )
    .unwrap();

    let out = engine::run_with_sources(&imported.project, &primary_inst, extras).unwrap();
    let json_out: serde_json::Value =
        serde_json::from_str(&format_json::to_string(&imported.project.target, &out).unwrap())
            .unwrap();
    assert_eq!(
        json_out,
        serde_json::json!({
            "results": [
                {"orderId":"O1","warehouseCode":"WH-01","tier":"GOLD","city":"Reno","firstTracking":"TRK-2"},
                {"orderId":"O2","warehouseCode":"WH-01","tier":"SILVER","city":"Boise","firstTracking":"NONE"},
                {"orderId":"O3","warehouseCode":"WH-01","tier":"BRONZE","city":"Denver","firstTracking":"NONE"}
            ]
        })
    );

    // Out-of-order exception must fire when matched tier is blank.
    let bad_ref = format_json::from_str(
        r#"{"warehouse":[{"code":"WH-01"}],"orders":[{"orderId":"O1","tier":""}]}"#,
        ref_schema,
    )
    .unwrap();
    let bad_primary = format_json::from_str(
        r#"{"orders":[{"orderId":"O1","addresses":[{"city":"Reno"}],"packages":[]}]}"#,
        &imported.project.source,
    )
    .unwrap();
    let err = engine::run_with_sources(
        &imported.project,
        &bad_primary,
        vec![(imported.project.extra_sources[0].name.clone(), bad_ref)],
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("tier required"),
        "expected tier required exception, got: {err}"
    );
}

#[test]
fn constructed_array_variable_sum_and_grouped_member_loops() {
    let dir = FixtureDir::new("constructed_array_loops_sum");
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
    let mfd_path = dir.write(
        "constructed_loops.mfd",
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

        <!-- DetailRows (compute-when=once) -->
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

        <!-- OrderTotalDetails -> sum(qty) filtered by order == outer.orderNo -->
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

        <!-- GroupBy (cartonKey:lineKey) -> FirstGroupDetail -> ContainerGroups -->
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

        <!-- CurrentOrderGroups -> Loop + CurrentGroupDetails -> Member Loop -->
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

        <!-- Group-invariant exception over CurrentOrderGroups.sscc (determined by cartonKey position!) -->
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
        <!-- cartonKey = pos(shipments):pos(cartons) -->
        <edge from="100" to="200"/><edge from="201" to="202"/>
        <edge from="102" to="204"/><edge from="205" to="206"/>
        <edge from="203" to="208"/><edge from="150" to="209"/><edge from="207" to="210"/>

        <!-- DetailRows -->
        <edge from="104" to="300"/>
        <edge from="101" to="301"/><edge from="211" to="302"/><edge from="105" to="303"/>
        <edge from="103" to="304"/><edge from="106" to="305"/><edge from="107" to="306"/>

        <!-- OrderTotalDetails -> sum -->
        <edge from="311" to="320"/><edge from="101" to="321"/>
        <edge from="310" to="323"/><edge from="322" to="324"/>
        <edge from="325" to="330"/>
        <edge from="311" to="331"/><edge from="312" to="332"/><edge from="313" to="333"/>
        <edge from="314" to="334"/><edge from="315" to="335"/><edge from="316" to="336"/>
        <edge from="100" to="340"/><edge from="337" to="341"/>

        <!-- GroupBy -> FirstGroupDetail -> ContainerGroups -->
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

        <!-- CurrentOrderGroups -->
        <edge from="401" to="420"/><edge from="101" to="421"/>
        <edge from="400" to="423"/><edge from="422" to="424"/>
        <edge from="425" to="430"/>
        <edge from="401" to="431"/><edge from="402" to="432"/><edge from="403" to="433"/><edge from="404" to="434"/>
        <edge from="405" to="435"/>
        <edge from="406" to="436"/><edge from="407" to="437"/><edge from="408" to="438"/>
        <edge from="409" to="439"/><edge from="410" to="440"/><edge from="411" to="441"/>

        <!-- CurrentGroupDetails -->
        <edge from="455" to="470"/>
        <edge from="456" to="471"/><edge from="457" to="472"/><edge from="458" to="473"/>
        <edge from="459" to="474"/><edge from="460" to="475"/><edge from="461" to="476"/>

        <!-- Group-invariant exception on sscc -->
        <edge from="454" to="490"/><edge from="153" to="491"/>
        <edge from="152" to="493"/><edge from="492" to="494"/>
        <edge from="496" to="497"/><edge from="154" to="498"/>
        <edge from="495" to="499"/><edge from="454" to="500"/>

        <!-- Target -->
        <edge from="100" to="600"/><edge from="101" to="601"/><edge from="342" to="602"/>
        <edge from="450" to="603"/><edge from="501" to="604"/><edge from="453" to="605"/>
        <edge from="480" to="606"/><edge from="485" to="607"/><edge from="486" to="608"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_executable(&mfd_path);
    assert_eq!(imported.project.failure_rules.len(), 1);

    let input = format_json::from_str(
        r#"{
          "shipments": [
            {
              "orderNo": "ORD-1",
              "cartons": [
                {
                  "sscc": "SSCC-A",
                  "items": [
                    {"lineKey": "L1", "sku": "S1", "qty": 2},
                    {"lineKey": "L1", "sku": "S2", "qty": 3},
                    {"lineKey": "L2", "sku": "S3", "qty": 5}
                  ]
                }
              ]
            },
            {
              "orderNo": "ORD-2",
              "cartons": [
                {
                  "sscc": "SSCC-B",
                  "items": [
                    {"lineKey": "L1", "sku": "S9", "qty": 7}
                  ]
                }
              ]
            }
          ]
        }"#,
        &imported.project.source,
    )
    .unwrap();
    let out = engine::run(&imported.project, &input).unwrap();
    let json_out: serde_json::Value =
        serde_json::from_str(&format_json::to_string(&imported.project.target, &out).unwrap())
            .unwrap();
    assert_eq!(
        json_out,
        serde_json::json!({
            "orders": [
                {
                    "orderNo": "ORD-1",
                    "totalQty": 10,
                    "packs": [
                        {
                            "sscc": "SSCC-A",
                            "lineKey": "L1",
                            "lines": [
                                {"sku": "S1", "qty": 2},
                                {"sku": "S2", "qty": 3}
                            ]
                        },
                        {
                            "sscc": "SSCC-A",
                            "lineKey": "L2",
                            "lines": [
                                {"sku": "S3", "qty": 5}
                            ]
                        }
                    ]
                },
                {
                    "orderNo": "ORD-2",
                    "totalQty": 7,
                    "packs": [
                        {
                            "sscc": "SSCC-B",
                            "lineKey": "L1",
                            "lines": [
                                {"sku": "S9", "qty": 7}
                            ]
                        }
                    ]
                }
            ]
        })
    );

    // Group-invariant exception fires when sscc is empty.
    let bad = format_json::from_str(
        r#"{"shipments":[{"orderNo":"ORD-1","cartons":[{"sscc":"","items":[{"lineKey":"L1","sku":"S1","qty":1}]}]}]}"#,
        &imported.project.source,
    )
    .unwrap();
    let err = engine::run(&imported.project, &bad).unwrap_err();
    assert!(
        err.to_string().contains("sscc required"),
        "expected sscc required exception, got: {err}"
    );
}

fn write_minimal_x12_945_configs(dir: &Path) {
    let data = |prefix: &str, count| {
        (1..=count)
            .map(|index| format!(r#"<Data name="{prefix}{index:02}" type="string"/>"#))
            .collect::<String>()
    };
    std::fs::write(
        dir.join("Envelope.Config"),
        format!(
            r#"<Config><Format standard="X12"/><Group name="Envelope">
  <Group name="Interchange" maxOccurs="unbounded">
    <Segment name="ISA" minOccurs="0">{isa}<Condition path="ISA12" value="00401"/></Segment>
    <Group name="Group" maxOccurs="unbounded">
      <Segment name="GS" minOccurs="0">{gs}<Condition path="GS08" value="004010"/></Segment>
      <Select field="ST/F143"/>
      <Segment name="GE" minOccurs="0">{ge}</Segment>
    </Group>
    <Segment name="IEA" minOccurs="0">{iea}</Segment>
  </Group>
</Group></Config>"#,
            isa = data("ISA", 16),
            gs = data("GS", 8),
            ge = data("GE", 2),
            iea = data("IEA", 2),
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("X12.Segment"),
        r#"<Config><Format standard="X12"/><Elements>
  <Data name="F143" type="string"/>
  <Data name="F329" type="string"/>
  <Data name="F98_1" type="string"/>
  <Data name="F93" type="string"/>
  <Data name="F166_1" type="string"/>
  <Data name="F88_1" type="string"/>
  <Data name="F87_1" type="string"/>
  <Data name="F97" type="integer"/>
  <Segment name="ST"><Data ref="F143"/><Data ref="F329"/></Segment>
  <Segment name="N1"><Data ref="F98_1"/><Data ref="F93" minOccurs="0"/></Segment>
  <Segment name="N3"><Data ref="F166_1"/></Segment>
  <Segment name="MAN"><Data ref="F88_1"/><Data ref="F87_1"/></Segment>
  <Segment name="SE"><Data ref="F97"/><Data ref="F329"/></Segment>
</Elements></Config>"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("945.Config"),
        r#"<Config><Format standard="X12"/><Include href="X12.Segment"/><Message><MessageType>945</MessageType>
  <Group name="Message_945" maxOccurs="unbounded">
    <Segment ref="ST"><Condition path="F143" value="945"/></Segment>
    <Group name="Loop0100" minOccurs="0" maxOccurs="unbounded">
      <Segment ref="N1"/>
      <Segment ref="N3" minOccurs="0" maxOccurs="unbounded"/>
    </Group>
    <Segment ref="MAN" minOccurs="0" maxOccurs="unbounded"/>
    <Segment ref="SE"/>
  </Group>
</Message></Config>"#,
    )
    .unwrap();
}

#[test]
fn edi_declared_clones_with_distributed_optional_presence_children() {
    let dir = FixtureDir::new("edi_declared_clones_dist");
    write_minimal_x12_945_configs(dir.path());
    dir.write(
        "source.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "orders": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "orderId": { "type": "string" },
                  "shipFromName": { "type": "string" },
                  "shipFromAddr": { "type": "string" },
                  "billToName": { "type": "string" },
                  "shipToName": { "type": "string" },
                  "shipToAddr": { "type": "string" },
                  "palletId": { "type": "string" },
                  "cartonId": { "type": "string" }
                },
                "required": ["orderId", "shipFromName", "billToName", "shipToName"]
              }
            }
          },
          "required": ["orders"]
        }"#,
    );
    let mfd_path = dir.write(
        "edi_clones.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Source" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="orders" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" outkey="100">
                    <entry name="orderId" type="json-property"><entry name="string" outkey="101"/></entry>
                    <entry name="shipFromName" type="json-property"><entry name="string" outkey="102"/></entry>
                    <entry name="shipFromAddr" type="json-property"><entry name="string" outkey="103"/></entry>
                    <entry name="billToName" type="json-property"><entry name="string" outkey="104"/></entry>
                    <entry name="shipToName" type="json-property"><entry name="string" outkey="105"/></entry>
                    <entry name="shipToAddr" type="json-property"><entry name="string" outkey="106"/></entry>
                    <entry name="palletId" type="json-property"><entry name="string" outkey="107"/></entry>
                    <entry name="cartonId" type="json-property"><entry name="string" outkey="108"/></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="source.schema.json" inputinstance="source.json"/>
          </data>
        </component>

        <component name="constant" library="core" uid="20" kind="2"><targets><datapoint pos="0" key="200"/></targets><data><constant value="0001" datatype="string"/></data></component>
        <component name="constant" library="core" uid="21" kind="2"><targets><datapoint pos="0" key="201"/></targets><data><constant value="SF" datatype="string"/></data></component>
        <component name="constant" library="core" uid="22" kind="2"><targets><datapoint pos="0" key="202"/></targets><data><constant value="BT" datatype="string"/></data></component>
        <component name="constant" library="core" uid="23" kind="2"><targets><datapoint pos="0" key="203"/></targets><data><constant value="ST" datatype="string"/></data></component>
        <component name="constant" library="core" uid="24" kind="2"><targets><datapoint pos="0" key="204"/></targets><data><constant value="N3" datatype="string"/></data></component>
        <component name="constant" library="core" uid="25" kind="2"><targets><datapoint pos="0" key="205"/></targets><data><constant value="" datatype="string"/></data></component>
        <component name="constant" library="core" uid="26" kind="2"><targets><datapoint pos="0" key="206"/></targets><data><constant value="PT" datatype="string"/></data></component>
        <component name="constant" library="core" uid="27" kind="2"><targets><datapoint pos="0" key="207"/></targets><data><constant value="CT" datatype="string"/></data></component>
        <component name="constant" library="core" uid="28" kind="2"><targets><datapoint pos="0" key="208"/></targets><data><constant value="true" datatype="boolean"/></data></component>
        <component name="constant" library="core" uid="29" kind="2"><targets><datapoint pos="0" key="209"/></targets><data><constant value="12" datatype="string"/></data></component>
        <component name="constant" library="core" uid="30" kind="2"><targets><datapoint pos="0" key="210"/></targets><data><constant value="SW" datatype="string"/></data></component>

        <!-- Filtered Message_945 -->
        <component name="not-equal" library="core" uid="31" kind="5"><sources><datapoint pos="0" key="220"/><datapoint pos="1" key="221"/></sources><targets><datapoint pos="0" key="222"/></targets></component>
        <component name="filter" library="core" uid="32" kind="3"><sources><datapoint pos="0" key="223"/><datapoint pos="1" key="224"/></sources><targets><datapoint pos="0" key="225"/><datapoint/></targets></component>

        <!-- SF N3 optional presence via filter(const("N3"), addr != "") -->
        <component name="not-equal" library="core" uid="33" kind="5"><sources><datapoint pos="0" key="230"/><datapoint pos="1" key="231"/></sources><targets><datapoint pos="0" key="232"/></targets></component>
        <component name="filter" library="core" uid="34" kind="3"><sources><datapoint pos="0" key="233"/><datapoint pos="1" key="234"/></sources><targets><datapoint pos="0" key="235"/><datapoint/></targets></component>

        <!-- ST N3 optional presence via filter(const("N3"), addr != "") -->
        <component name="not-equal" library="core" uid="35" kind="5"><sources><datapoint pos="0" key="240"/><datapoint pos="1" key="241"/></sources><targets><datapoint pos="0" key="242"/></targets></component>
        <component name="filter" library="core" uid="36" kind="3"><sources><datapoint pos="0" key="243"/><datapoint pos="1" key="244"/></sources><targets><datapoint pos="0" key="245"/><datapoint/></targets></component>

        <!-- MAN[0] driven by scalar filter(palletId, palletId != "") -->
        <component name="not-equal" library="core" uid="37" kind="5"><sources><datapoint pos="0" key="250"/><datapoint pos="1" key="251"/></sources><targets><datapoint pos="0" key="252"/></targets></component>
        <component name="filter" library="core" uid="38" kind="3"><sources><datapoint pos="0" key="253"/><datapoint pos="1" key="254"/></sources><targets><datapoint pos="0" key="255"/><datapoint/></targets></component>

        <!-- MAN[1] driven by true-gated if-else(filter(true, cartonId != ""), cartonId) -->
        <component name="not-equal" library="core" uid="39" kind="5"><sources><datapoint pos="0" key="260"/><datapoint pos="1" key="261"/></sources><targets><datapoint pos="0" key="262"/></targets></component>
        <component name="filter" library="core" uid="40" kind="3"><sources><datapoint pos="0" key="263"/><datapoint pos="1" key="264"/></sources><targets><datapoint pos="0" key="265"/><datapoint/></targets></component>
        <component name="if-else" library="core" uid="41" kind="4"><sources><datapoint pos="0" key="266"/><datapoint pos="1" key="267"/><datapoint/></sources><targets><datapoint pos="0" key="268"/></targets></component>

        <component name="EdiOut" library="text" uid="50" kind="16">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="Envelope">
                <entry name="Interchange">
                  <entry name="ISA"><entry name="ISA05" inpkey="500"/><entry name="ISA06" inpkey="501"/></entry>
                  <entry name="Group">
                    <entry name="GS"><entry name="GS01" inpkey="502"/></entry>
                    <entry name="Message_945" inpkey="503">
                      <entry name="ST"><entry name="F329" inpkey="504"/></entry>
                      <entry name="Loop0100">
                        <entry name="N1"><entry name="F98_1" inpkey="510"/><entry name="F93" inpkey="511"/></entry>
                        <entry name="N3" inpkey="512"><entry name="F166_1" inpkey="513"/></entry>
                      </entry>
                      <entry name="Loop0100" clone="1">
                        <entry name="N1"><entry name="F98_1" inpkey="520"/><entry name="F93" inpkey="521"/></entry>
                      </entry>
                      <entry name="Loop0100" clone="1">
                        <entry name="N1"><entry name="F98_1" inpkey="530"/><entry name="F93" inpkey="531"/></entry>
                        <entry name="N3" inpkey="532"><entry name="F166_1" inpkey="533"/></entry>
                      </entry>
                      <entry name="MAN" inpkey="540"><entry name="F88_1" inpkey="541"/><entry name="F87_1" inpkey="542"/></entry>
                      <entry name="MAN" clone="1" inpkey="550"><entry name="F88_1" inpkey="551"/><entry name="F87_1" inpkey="552"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry></entry></entry>
            </root>
            <text type="edi" kind="EDIX12" config="Envelope.Config" outputinstance="out.x12">
              <messages><message type="945"/></messages>
            </text>
          </data>
        </component>
      </children>
      <connections>
        <edge from="101" to="220"/><edge from="205" to="221"/>
        <edge from="100" to="223"/><edge from="222" to="224"/>

        <edge from="103" to="230"/><edge from="205" to="231"/>
        <edge from="204" to="233"/><edge from="232" to="234"/>

        <edge from="106" to="240"/><edge from="205" to="241"/>
        <edge from="204" to="243"/><edge from="242" to="244"/>

        <edge from="107" to="250"/><edge from="205" to="251"/>
        <edge from="107" to="253"/><edge from="252" to="254"/>

        <edge from="108" to="260"/><edge from="205" to="261"/>
        <edge from="208" to="263"/><edge from="262" to="264"/>
        <edge from="265" to="266"/><edge from="108" to="267"/>

        <edge from="209" to="500"/><edge from="209" to="501"/><edge from="210" to="502"/>
        <edge from="225" to="503"/><edge from="200" to="504"/>

        <edge from="201" to="510"/><edge from="102" to="511"/><edge from="235" to="512"/><edge from="103" to="513"/>
        <edge from="202" to="520"/><edge from="104" to="521"/>
        <edge from="203" to="530"/><edge from="105" to="531"/><edge from="245" to="532"/><edge from="106" to="533"/>

        <edge from="255" to="540"/><edge from="206" to="541"/><edge from="107" to="542"/>
        <edge from="268" to="550"/><edge from="207" to="551"/><edge from="268" to="552"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_executable(&mfd_path);
    let input = format_json::from_str(
        r#"{
          "orders": [
            {
              "orderId": "O1",
              "shipFromName": "Origin A",
              "shipFromAddr": "100 Main St",
              "billToName": "Payer A",
              "shipToName": "Dest A",
              "shipToAddr": "",
              "palletId": "PAL-1",
              "cartonId": "CTN-1"
            },
            {
              "orderId": "O2",
              "shipFromName": "Origin B",
              "shipFromAddr": "",
              "billToName": "Payer B",
              "shipToName": "Dest B",
              "shipToAddr": "200 Oak Ave",
              "palletId": "",
              "cartonId": "CTN-2"
            }
          ]
        }"#,
        &imported.project.source,
    )
    .unwrap();
    let out = engine::run(&imported.project, &input).unwrap();

    // Navigate Interchange -> Group -> Message_945 (2 messages)
    let interchanges = match out.field("Interchange").unwrap() {
        Instance::Repeated(items) => items,
        other => panic!("expected repeated Interchange, got {other:?}"),
    };
    let groups = match interchanges[0].field("Group").unwrap() {
        Instance::Repeated(items) => items,
        other => panic!("expected repeated Group, got {other:?}"),
    };
    let messages = match groups[0].field("Message_945").unwrap() {
        Instance::Repeated(items) => items,
        other => panic!("expected repeated Message_945, got {other:?}"),
    };
    assert_eq!(messages.len(), 2);

    // Order 1: SF has N3, BT has no N3, ST omits N3 (blank addr); both PT & CT MAN present.
    let loops1 = match messages[0].field("Loop0100").unwrap() {
        Instance::Repeated(items) => items,
        other => panic!("expected repeated Loop0100, got {other:?}"),
    };
    assert_eq!(loops1.len(), 3);
    assert_eq!(
        loops1[0]
            .field("N1")
            .unwrap()
            .field("F98_1")
            .unwrap()
            .as_scalar(),
        Some(&Value::String("SF".into()))
    );
    assert!(matches!(loops1[0].field("N3"), Some(Instance::Repeated(n3)) if n3.len() == 1));
    assert_eq!(
        loops1[1]
            .field("N1")
            .unwrap()
            .field("F98_1")
            .unwrap()
            .as_scalar(),
        Some(&Value::String("BT".into()))
    );
    assert!(loops1[1].field("N3").is_none());
    assert_eq!(
        loops1[2]
            .field("N1")
            .unwrap()
            .field("F98_1")
            .unwrap()
            .as_scalar(),
        Some(&Value::String("ST".into()))
    );
    assert!(
        loops1[2]
            .field("N3")
            .is_none_or(|n| matches!(n, Instance::Repeated(n3) if n3.is_empty()))
    );

    let man1 = match messages[0].field("MAN").unwrap() {
        Instance::Repeated(items) => items,
        other => panic!("expected repeated MAN, got {other:?}"),
    };
    assert_eq!(man1.len(), 2);
    assert_eq!(
        man1[0].field("F88_1").unwrap().as_scalar(),
        Some(&Value::String("PT".into()))
    );
    assert_eq!(
        man1[1].field("F88_1").unwrap().as_scalar(),
        Some(&Value::String("CT".into()))
    );

    // Order 2: SF omits N3, ST has N3; only CT MAN present.
    let loops2 = match messages[1].field("Loop0100").unwrap() {
        Instance::Repeated(items) => items,
        other => panic!("expected repeated Loop0100, got {other:?}"),
    };
    assert!(
        loops2[0]
            .field("N3")
            .is_none_or(|n| matches!(n, Instance::Repeated(n3) if n3.is_empty()))
    );
    assert!(matches!(loops2[2].field("N3"), Some(Instance::Repeated(n3)) if n3.len() == 1));
    let man2 = match messages[1].field("MAN").unwrap() {
        Instance::Repeated(items) => items,
        other => panic!("expected repeated MAN, got {other:?}"),
    };
    assert_eq!(man2.len(), 1);
    assert_eq!(
        man2[0].field("F88_1").unwrap().as_scalar(),
        Some(&Value::String("CT".into()))
    );
}

#[test]
fn wave7_negative_refusal_controls() {
    let dir = FixtureDir::new("wave7_negatives");
    write_minimal_x12_945_configs(dir.path());
    dir.write(
        "source.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "orders": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "orderId": { "type": "string" },
                  "optionalName": { "type": "string" }
                },
                "required": ["orderId"]
              }
            }
          },
          "required": ["orders"]
        }"#,
    );

    // 1. Declared EDI clones where a clone has NO constant presence (only optional scalar) must stay refused.
    let no_const_clone = dir.write(
        "no_const_clone.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Source" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="orders" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" outkey="100">
                    <entry name="orderId" type="json-property"><entry name="string" outkey="101"/></entry>
                    <entry name="optionalName" type="json-property"><entry name="string" outkey="102"/></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="source.schema.json" inputinstance="source.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="20" kind="2"><targets><datapoint pos="0" key="200"/></targets><data><constant value="SF" datatype="string"/></data></component>
        <component name="EdiOut" library="text" uid="50" kind="16">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="Envelope">
                <entry name="Interchange"><entry name="Group">
                  <entry name="Message_945" inpkey="500">
                    <entry name="Loop0100">
                      <entry name="N1"><entry name="F98_1" inpkey="510"/><entry name="F93" inpkey="511"/></entry>
                    </entry>
                    <entry name="Loop0100" clone="1">
                      <entry name="N1"><entry name="F93" inpkey="520"/></entry>
                    </entry>
                  </entry>
                </entry></entry>
              </entry></entry></entry>
            </root>
            <text type="edi" kind="EDIX12" config="Envelope.Config" outputinstance="out.x12">
              <messages><message type="945"/></messages>
            </text>
          </data>
        </component>
      </children>
      <connections>
        <edge from="100" to="500"/>
        <edge from="200" to="510"/><edge from="101" to="511"/>
        <edge from="102" to="520"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    let imported = mfd::import(&no_const_clone).unwrap();
    assert!(
        imported.warnings.iter().any(|w| w.contains(
            "declared target clones in `Interchange/Group/Message_945/Loop0100` cannot prove complete enclosing-frame scalar occurrences"
        )),
        "EDI clone without constant presence must stay refused: {:?}",
        imported.warnings
    );

    // 2. Plain `core:exists` + `if-else` (not `filter(true, pred)`) driving a repeating EDI segment must stay refused.
    let exists_man = dir.write(
        "exists_man.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Source" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="orders" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" outkey="100">
                    <entry name="orderId" type="json-property"><entry name="string" outkey="101"/></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="source.schema.json" inputinstance="source.json"/>
          </data>
        </component>
        <component name="exists" library="core" uid="20" kind="5"><sources><datapoint pos="0" key="200"/></sources><targets><datapoint pos="0" key="201"/></targets></component>
        <component name="if-else" library="core" uid="21" kind="4"><sources><datapoint pos="0" key="202"/><datapoint pos="1" key="203"/><datapoint/></sources><targets><datapoint pos="0" key="204"/></targets></component>
        <component name="EdiOut" library="text" uid="50" kind="16">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="Envelope">
                <entry name="Interchange"><entry name="Group">
                  <entry name="Message_945" inpkey="500">
                    <entry name="MAN" inpkey="510"><entry name="F87_1" inpkey="511"/></entry>
                  </entry>
                </entry></entry>
              </entry></entry></entry>
            </root>
            <text type="edi" kind="EDIX12" config="Envelope.Config" outputinstance="out.x12">
              <messages><message type="945"/></messages>
            </text>
          </data>
        </component>
      </children>
      <connections>
        <edge from="100" to="500"/>
        <edge from="101" to="200"/><edge from="201" to="202"/><edge from="101" to="203"/>
        <edge from="204" to="510"/><edge from="101" to="511"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    let imported = mfd::import(&exists_man).unwrap();
    assert!(
        imported.warnings.iter().any(|w| w.contains(
            "iteration into `Interchange/Group/Message_945/MAN` comes from an unsupported feed"
        )),
        "plain core:exists conditional EDI driver must stay refused: {:?}",
        imported.warnings
    );
}
