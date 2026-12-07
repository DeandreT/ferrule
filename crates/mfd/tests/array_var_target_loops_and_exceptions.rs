use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use engine::EngineError;
use ir::{Instance, Value as IrValue};
use mapping::FailureIteration;
use serde_json::{Value, json};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ferrule_mfd_{label}_{}_{}",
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

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn import_strict(mfd_path: &Path) -> Result<mfd::Imported, mfd::MfdError> {
    mfd::import_with_profile(
        mfd_path,
        &mfd::ImportOptions::default().with_package_root(mfd_path.parent().unwrap()),
        mfd::ImportProfile::Executable,
    )
    .map(|outcome| outcome.imported)
}

fn run_json(project: &mapping::Project, input: &str) -> Value {
    let instance = format_json::from_str(input, &project.source).unwrap();
    let output = engine::run(project, &instance).unwrap();
    serde_json::from_str(&format_json::to_string(&project.target, &output).unwrap()).unwrap()
}

const NESTED_ORDERS_SOURCE_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "orders": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "orderNo": { "type": "string" },
          "status": { "type": "string" },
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
        "required": ["orderNo", "status", "lines"]
      }
    }
  },
  "required": ["orders"]
}"#;

const NESTED_GROUPS_TARGET_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "groups": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "orderRef": { "type": "string" },
          "items": {
            "type": "array",
            "items": {
              "type": "object",
              "properties": {
                "part": { "type": "string" },
                "units": { "type": "integer" }
              },
              "required": ["part", "units"]
            }
          }
        },
        "required": ["orderRef", "items"]
      }
    }
  },
  "required": ["groups"]
}"#;

#[test]
fn identity_wired_terminal_item_variables_lower_into_nested_repeating_target_loops() {
    let dir = TempDir::new("identity_nested_loops");
    dir.write("source.schema.json", NESTED_ORDERS_SOURCE_SCHEMA);
    dir.write("target.schema.json", NESTED_GROUPS_TARGET_SCHEMA);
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
                      <entry name="orders" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">
                              <entry name="orderNo" type="json-property"><entry name="string" outkey="101"/></entry>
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
          <data><constant value="ACTIVE" datatype="string"/></data>
        </component>
        <component name="equal" library="core" uid="21" kind="5">
          <sources><datapoint pos="0" key="201"/><datapoint pos="1" key="202"/></sources>
          <targets><datapoint pos="0" key="203"/></targets>
        </component>
        <component name="filter" library="core" uid="22" kind="3">
          <sources><datapoint pos="0" key="204"/><datapoint pos="1" key="205"/></sources>
          <targets><datapoint pos="0" key="206"/><datapoint pos="1" key="207"/></targets>
        </component>

        <component name="CurrentOrders" library="json" uid="30" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="300" outkey="301">
                  <entry name="orderNo" type="json-property" expanded="1"><entry name="string" inpkey="302" outkey="303"/></entry>
                  <entry name="status" type="json-property" expanded="1"><entry name="string" inpkey="304"/></entry>
                  <entry name="lines" type="json-property" expanded="1">
                    <entry name="array" expanded="1">
                      <entry name="item" type="json-item" expanded="1">
                        <entry name="object" expanded="1" inpkey="305" outkey="306">
                          <entry name="sku" type="json-property" expanded="1"><entry name="string" inpkey="307" outkey="308"/></entry>
                          <entry name="qty" type="json-property" expanded="1"><entry name="integer" inpkey="309" outkey="310"/></entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="orders" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>

        <component name="CurrentLines" library="json" uid="31" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="320" outkey="321">
                  <entry name="sku" type="json-property" expanded="1"><entry name="string" inpkey="322" outkey="323"/></entry>
                  <entry name="qty" type="json-property" expanded="1"><entry name="integer" inpkey="324" outkey="325"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="orders" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
                <entry name="lines" type="json-property"/>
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
                      <entry name="groups" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="500">
                              <entry name="orderRef" type="json-property"><entry name="string" inpkey="501"/></entry>
                              <entry name="items" type="json-property">
                                <entry name="array">
                                  <entry name="item" type="json-item">
                                    <entry name="object" inpkey="502">
                                      <entry name="part" type="json-property"><entry name="string" inpkey="503"/></entry>
                                      <entry name="units" type="json-property"><entry name="integer" inpkey="504"/></entry>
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
        <edge from="206" to="300"/>
        <edge from="101" to="302"/>
        <edge from="102" to="304"/>
        <edge from="103" to="305"/>
        <edge from="104" to="307"/>
        <edge from="105" to="309"/>
        <edge from="306" to="320"/>
        <edge from="308" to="322"/>
        <edge from="310" to="324"/>
        <edge from="301" to="500"/>
        <edge from="303" to="501"/>
        <edge from="321" to="502"/>
        <edge from="323" to="503"/>
        <edge from="325" to="504"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported =
        import_strict(&mfd_path).expect("nested identity-wired loops should import cleanly");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(
        engine::validate(&imported.project).is_empty(),
        "{:?}",
        engine::validate(&imported.project)
    );

    let out = run_json(
        &imported.project,
        r#"{
          "orders": [
            { "orderNo": "ORD-1", "status": "CANCELLED", "lines": [{ "sku": "SKIP", "qty": 9 }] },
            { "orderNo": "ORD-2", "status": "ACTIVE", "lines": [{ "sku": "A1", "qty": 3 }, { "sku": "B2", "qty": 5 }] },
            { "orderNo": "ORD-3", "status": "ACTIVE", "lines": [] }
          ]
        }"#,
    );
    assert_eq!(
        out,
        json!({
            "groups": [
                { "orderRef": "ORD-2", "items": [{ "part": "A1", "units": 3 }, { "part": "B2", "units": 5 }] },
                { "orderRef": "ORD-3", "items": [] }
            ]
        })
    );
}

#[test]
fn kind18_exceptions_with_document_level_secondary_terminal_items_and_inline_scalar_filters() {
    let dir = TempDir::new("kind18_terminal_and_secondary");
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
                  "orderNo": { "type": "string" },
                  "active": { "type": "boolean" },
                  "qty": { "type": "integer" },
                  "optDate": { "type": ["string", "null"] }
                },
                "required": ["orderNo", "active", "qty"]
              }
            }
          },
          "required": ["orders"]
        }"#,
    );
    dir.write(
        "ref.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "header": {
              "type": "object",
              "properties": { "orgId": { "type": "string" } },
              "required": ["orgId"]
            },
            "shipFrom": {
              "type": "array",
              "minItems": 1,
              "maxItems": 1,
              "items": {
                "type": "object",
                "properties": { "siteCode": { "type": "string" } },
                "required": ["siteCode"]
              }
            },
            "orders": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "orderNo": { "type": "string" },
                  "billTo": { "type": "string" },
                  "optDate": { "type": ["string", "null"] }
                },
                "required": ["orderNo", "billTo"]
              }
            }
          },
          "required": ["header", "shipFrom", "orders"]
        }"#,
    );
    dir.write(
        "target.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "count": { "type": "integer" }
          },
          "required": ["count"]
        }"#,
    );

    // Strict zero-warning executable design covering:
    //  Rule 1: Document-level FileInstance secondary source (RefData.header.orgId != "")
    //  Rule 2: Singleton count guard (count(RefData.shipFrom) == 1)
    //  Rule 3: FirstItem terminal-item variable (ShipFrom = first-items(RefData.shipFrom, 1))
    //  Rule 4: Inline singleton scalar filter on optional Primary.orders.optDate
    //  Rule 5: FilteredItems terminal-item variable (ActiveOrders = filter(Primary.orders, active))
    let mfd_path = dir.write(
        "design.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="RefFilePath" library="core" uid="5" kind="6">
          <targets><datapoint pos="0" key="50"/></targets>
          <data><input datatype="string"/></data>
        </component>

        <component name="Primary" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="orders" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">
                              <entry name="orderNo" type="json-property"><entry name="string" outkey="101"/></entry>
                              <entry name="active" type="json-property"><entry name="boolean" outkey="102"/></entry>
                              <entry name="qty" type="json-property"><entry name="integer" outkey="103"/></entry>
                              <entry name="optDate" type="json-property"><entry name="string" outkey="104"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="primary.schema.json" inputinstance="primary.json"/>
          </data>
        </component>

        <component name="RefData" library="json" uid="11" kind="31">
          <data>
            <root>
              <entry name="FileInstance" inpkey="110">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="header" type="json-property">
                        <entry name="object">
                          <entry name="orgId" type="json-property"><entry name="string" outkey="111"/></entry>
                        </entry>
                      </entry>
                      <entry name="shipFrom" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="112">
                              <entry name="siteCode" type="json-property"><entry name="string" outkey="113"/></entry>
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

        <component name="constant" library="core" uid="20" kind="2">
          <targets><datapoint pos="0" key="200"/></targets>
          <data><constant value="true" datatype="boolean"/></data>
        </component>
        <component name="constant" library="core" uid="21" kind="2">
          <targets><datapoint pos="0" key="201"/></targets>
          <data><constant value="" datatype="string"/></data>
        </component>
        <component name="constant" library="core" uid="22" kind="2">
          <targets><datapoint pos="0" key="202"/></targets>
          <data><constant value="1" datatype="decimal"/></data>
        </component>
        <component name="constant" library="core" uid="23" kind="2">
          <targets><datapoint pos="0" key="203"/></targets>
          <data><constant value="8" datatype="integer"/></data>
        </component>
        <component name="constant" library="core" uid="24" kind="2">
          <targets><datapoint pos="0" key="204"/></targets>
          <data><constant value="0" datatype="integer"/></data>
        </component>

        <!-- Rule 1: RefData.header.orgId != "" -->
        <component name="not-equal" library="core" uid="30" kind="5">
          <sources><datapoint pos="0" key="300"/><datapoint pos="1" key="301"/></sources>
          <targets><datapoint pos="0" key="302"/></targets>
        </component>
        <component name="filter" library="core" uid="31" kind="3">
          <sources><datapoint pos="0" key="303"/><datapoint pos="1" key="304"/></sources>
          <targets><datapoint pos="0" key="305"/><datapoint pos="1" key="306"/></targets>
        </component>
        <component name="constant" library="core" uid="32" kind="2">
          <targets><datapoint pos="0" key="307"/></targets>
          <data><constant value="orgId required" datatype="string"/></data>
        </component>
        <component name="exc_org" library="core" uid="33" kind="18">
          <sources><datapoint pos="0" key="308"/><datapoint pos="1" key="309"/></sources>
        </component>

        <!-- Rule 2: count(RefData.shipFrom) == 1 -->
        <component name="count" library="core" uid="40" kind="5">
          <sources><datapoint pos="0" key="400"/><datapoint pos="1" key="401"/></sources>
          <targets><datapoint pos="0" key="402"/></targets>
        </component>
        <component name="equal" library="core" uid="41" kind="5">
          <sources><datapoint pos="0" key="403"/><datapoint pos="1" key="404"/></sources>
          <targets><datapoint pos="0" key="405"/></targets>
        </component>
        <component name="filter" library="core" uid="42" kind="3">
          <sources><datapoint pos="0" key="406"/><datapoint pos="1" key="407"/></sources>
          <targets><datapoint pos="0" key="408"/><datapoint pos="1" key="409"/></targets>
        </component>
        <component name="constant" library="core" uid="43" kind="2">
          <targets><datapoint pos="0" key="410"/></targets>
          <data><constant value="need one shipFrom" datatype="string"/></data>
        </component>
        <component name="exc_shipfrom_count" library="core" uid="44" kind="18">
          <sources><datapoint pos="0" key="411"/><datapoint pos="1" key="412"/></sources>
        </component>

        <!-- Rule 3: ShipFrom (FirstItem) -> siteCode != "" -->
        <component name="first-items" library="core" uid="45" kind="5">
          <sources><datapoint pos="0" key="415"/><datapoint pos="1" key="416"/></sources>
          <targets><datapoint pos="0" key="417"/></targets>
        </component>
        <component name="ShipFrom" library="json" uid="47" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="430">
                  <entry name="siteCode" type="json-property" expanded="1"><entry name="string" outkey="432"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="shipFrom" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="ref.schema.json"/>
          </data>
        </component>
        <component name="not-equal" library="core" uid="48" kind="5">
          <sources><datapoint pos="0" key="440"/><datapoint pos="1" key="441"/></sources>
          <targets><datapoint pos="0" key="442"/></targets>
        </component>
        <component name="filter" library="core" uid="49" kind="3">
          <sources><datapoint pos="0" key="443"/><datapoint pos="1" key="444"/></sources>
          <targets><datapoint pos="0" key="445"/><datapoint pos="1" key="446"/></targets>
        </component>
        <component name="constant" library="core" uid="51" kind="2">
          <targets><datapoint pos="0" key="447"/></targets>
          <data><constant value="siteCode required" datatype="string"/></data>
        </component>
        <component name="exc_sitecode" library="core" uid="52" kind="18">
          <sources><datapoint pos="0" key="448"/><datapoint pos="1" key="449"/></sources>
        </component>

        <!-- Rule 4: Inline singleton scalar filter on optional Primary.orders.optDate -->
        <component name="substitute-missing" library="core" uid="70" kind="5">
          <sources><datapoint pos="0" key="700"/><datapoint pos="1" key="701"/></sources>
          <targets><datapoint pos="0" key="702"/></targets>
        </component>
        <component name="left-trim" library="lang" uid="71" kind="5">
          <sources><datapoint pos="0" key="703"/></sources>
          <targets><datapoint pos="0" key="704"/></targets>
        </component>
        <component name="right-trim" library="lang" uid="72" kind="5">
          <sources><datapoint pos="0" key="705"/></sources>
          <targets><datapoint pos="0" key="706"/></targets>
        </component>
        <component name="not-equal" library="core" uid="73" kind="5">
          <sources><datapoint pos="0" key="707"/><datapoint pos="1" key="708"/></sources>
          <targets><datapoint pos="0" key="709"/></targets>
        </component>
        <component name="filter" library="core" uid="74" kind="3">
          <sources><datapoint pos="0" key="710"/><datapoint pos="1" key="711"/></sources>
          <targets><datapoint pos="0" key="712"/><datapoint pos="1" key="713"/></targets>
        </component>
        <component name="string-length" library="core" uid="75" kind="5">
          <sources><datapoint pos="0" key="714"/></sources>
          <targets><datapoint pos="0" key="715"/></targets>
        </component>
        <component name="equal" library="core" uid="76" kind="5">
          <sources><datapoint pos="0" key="716"/><datapoint pos="1" key="717"/></sources>
          <targets><datapoint pos="0" key="718"/></targets>
        </component>
        <component name="filter" library="core" uid="77" kind="3">
          <sources><datapoint pos="0" key="719"/><datapoint pos="1" key="720"/></sources>
          <targets><datapoint pos="0" key="721"/><datapoint pos="1" key="722"/></targets>
        </component>
        <component name="constant" library="core" uid="78" kind="2">
          <targets><datapoint pos="0" key="723"/></targets>
          <data><constant value="optDate must be 8 chars" datatype="string"/></data>
        </component>
        <component name="exc_optdate" library="core" uid="79" kind="18">
          <sources><datapoint pos="0" key="724"/><datapoint pos="1" key="725"/></sources>
        </component>

        <!-- Rule 5: FilteredItems terminal-item variable (ActiveOrders = filter(Primary.orders, active)) -->
        <component name="filter" library="core" uid="80" kind="3">
          <sources><datapoint pos="0" key="800"/><datapoint pos="1" key="801"/></sources>
          <targets><datapoint pos="0" key="802"/><datapoint pos="1" key="803"/></targets>
        </component>
        <component name="ActiveOrders" library="json" uid="81" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="810">
                  <entry name="orderNo" type="json-property" expanded="1"><entry name="string"/></entry>
                  <entry name="active" type="json-property" expanded="1"><entry name="boolean"/></entry>
                  <entry name="qty" type="json-property" expanded="1"><entry name="integer" outkey="814"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="orders" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="primary.schema.json"/>
          </data>
        </component>
        <component name="greater" library="core" uid="82" kind="5">
          <sources><datapoint pos="0" key="820"/><datapoint pos="1" key="821"/></sources>
          <targets><datapoint pos="0" key="822"/></targets>
        </component>
        <component name="filter" library="core" uid="83" kind="3">
          <sources><datapoint pos="0" key="823"/><datapoint pos="1" key="824"/></sources>
          <targets><datapoint pos="0" key="825"/><datapoint pos="1" key="826"/></targets>
        </component>
        <component name="constant" library="core" uid="84" kind="2">
          <targets><datapoint pos="0" key="827"/></targets>
          <data><constant value="active order qty must be positive" datatype="string"/></data>
        </component>
        <component name="exc_active_qty" library="core" uid="85" kind="18">
          <sources><datapoint pos="0" key="828"/><datapoint pos="1" key="829"/></sources>
        </component>

        <!-- Opposite filter-branch consumers -->
        <component name="filter" library="core" uid="901" kind="3">
          <sources><datapoint pos="0" key="910"/><datapoint pos="1" key="911"/></sources>
          <targets><datapoint pos="0" key="912"/><datapoint pos="1"/></targets>
        </component>
        <component name="filter" library="core" uid="902" kind="3">
          <sources><datapoint pos="0" key="913"/><datapoint pos="1" key="914"/></sources>
          <targets><datapoint pos="0" key="915"/><datapoint pos="1"/></targets>
        </component>
        <component name="filter" library="core" uid="903" kind="3">
          <sources><datapoint pos="0" key="916"/><datapoint pos="1" key="917"/></sources>
          <targets><datapoint pos="0" key="918"/><datapoint pos="1"/></targets>
        </component>
        <component name="filter" library="core" uid="904" kind="3">
          <sources><datapoint pos="0" key="919"/><datapoint pos="1" key="920"/></sources>
          <targets><datapoint pos="0" key="921"/><datapoint pos="1"/></targets>
        </component>
        <component name="filter" library="core" uid="905" kind="3">
          <sources><datapoint pos="0" key="922"/><datapoint pos="1" key="923"/></sources>
          <targets><datapoint pos="0" key="924"/><datapoint pos="1"/></targets>
        </component>

        <component name="count" library="core" uid="90" kind="5">
          <sources><datapoint pos="0" key="900"/><datapoint pos="1" key="901"/></sources>
          <targets><datapoint pos="0" key="902"/></targets>
        </component>
        <component name="Target" library="json" uid="95" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="count" type="json-property"><entry name="integer" inpkey="950"/></entry>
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
        <edge from="50" to="110"/>
        <edge from="111" to="300"/><edge from="201" to="301"/>
        <edge from="200" to="303"/><edge from="302" to="304"/>
        <edge from="306" to="308"/><edge from="307" to="309"/>
        <edge from="112" to="401"/><edge from="402" to="403"/><edge from="202" to="404"/>
        <edge from="200" to="406"/><edge from="405" to="407"/>
        <edge from="409" to="411"/><edge from="410" to="412"/>
        <edge from="112" to="415"/><edge from="202" to="416"/><edge from="417" to="430"/>
        <edge from="432" to="440"/><edge from="201" to="441"/>
        <edge from="200" to="443"/><edge from="442" to="444"/>
        <edge from="446" to="448"/><edge from="447" to="449"/>
        <edge from="104" to="700"/><edge from="201" to="701"/>
        <edge from="702" to="703"/><edge from="704" to="705"/>
        <edge from="706" to="707"/><edge from="201" to="708"/>
        <edge from="706" to="710"/><edge from="709" to="711"/>
        <edge from="712" to="714"/><edge from="715" to="716"/><edge from="203" to="717"/>
        <edge from="200" to="719"/><edge from="718" to="720"/>
        <edge from="722" to="724"/><edge from="723" to="725"/>
        <edge from="100" to="800"/><edge from="102" to="801"/>
        <edge from="802" to="810"/>
        <edge from="814" to="820"/><edge from="204" to="821"/>
        <edge from="200" to="823"/><edge from="822" to="824"/>
        <edge from="826" to="828"/><edge from="827" to="829"/>
        <edge from="100" to="910"/><edge from="305" to="911"/>
        <edge from="100" to="913"/><edge from="408" to="914"/>
        <edge from="100" to="916"/><edge from="445" to="917"/>
        <edge from="100" to="919"/><edge from="721" to="920"/>
        <edge from="100" to="922"/><edge from="825" to="923"/>
        <edge from="100" to="901"/><edge from="902" to="950"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported =
        import_strict(&mfd_path).expect("all 5 kind=18 exceptions should import cleanly");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(
        engine::validate(&imported.project).is_empty(),
        "{:?}",
        engine::validate(&imported.project)
    );
    assert_eq!(imported.project.failure_rules.len(), 5);
    assert_eq!(
        imported.project.failure_rules[0].iteration,
        FailureIteration::Source { collection: vec![] }
    );
    assert_eq!(
        imported.project.failure_rules[2].iteration,
        FailureIteration::Source { collection: vec![] }
    );
    assert_eq!(
        imported.project.failure_rules[3].iteration,
        FailureIteration::Source {
            collection: vec!["orders".into()]
        }
    );
    assert_eq!(
        imported.project.failure_rules[4].iteration,
        FailureIteration::Source {
            collection: vec!["orders".into()]
        }
    );

    let extra_name = imported.project.extra_sources[0].name.clone();
    let run_case = |primary_json: &str, ref_json: &str| {
        let primary = format_json::from_str(primary_json, &imported.project.source).unwrap();
        let ref_data =
            format_json::from_str(ref_json, &imported.project.extra_sources[0].schema).unwrap();
        engine::run_with_sources(
            &imported.project,
            &primary,
            vec![(extra_name.clone(), ref_data)],
        )
    };

    // Happy path: inactive order has qty=0 (filtered out by ActiveOrders, must NOT throw!)
    // and optional optDate is blank on O1, valid 8 chars on O2.
    let ok = run_case(
        r#"{"orders":[{"orderNo":"O1","active":false,"qty":0,"optDate":"   "},{"orderNo":"O2","active":true,"qty":4,"optDate":"20261207"}]}"#,
        r#"{"header":{"orgId":"ORG1"},"shipFrom":[{"siteCode":"S1"}],"orders":[]}"#,
    )
    .expect("happy path should pass all 5 failure rules");
    assert_eq!(ok.field("count"), Some(&Instance::Scalar(IrValue::Int(2))));

    assert_eq!(
        run_case(
            r#"{"orders":[]}"#,
            r#"{"header":{"orgId":""},"shipFrom":[{"siteCode":"S1"}],"orders":[]}"#,
        )
        .unwrap_err(),
        EngineError::MappingFailure {
            rule: 1,
            message: Some("orgId required".into()),
        }
    );
    assert_eq!(
        run_case(
            r#"{"orders":[]}"#,
            r#"{"header":{"orgId":"ORG1"},"shipFrom":[{"siteCode":""}],"orders":[]}"#,
        )
        .unwrap_err(),
        EngineError::MappingFailure {
            rule: 3,
            message: Some("siteCode required".into()),
        }
    );
    assert_eq!(
        run_case(
            r#"{"orders":[{"orderNo":"O2","active":true,"qty":2,"optDate":"BAD"}]}"#,
            r#"{"header":{"orgId":"ORG1"},"shipFrom":[{"siteCode":"S1"}],"orders":[]}"#,
        )
        .unwrap_err(),
        EngineError::MappingFailure {
            rule: 4,
            message: Some("optDate must be 8 chars".into()),
        }
    );
    assert_eq!(
        run_case(
            r#"{"orders":[{"orderNo":"O2","active":true,"qty":0,"optDate":null}]}"#,
            r#"{"header":{"orgId":"ORG1"},"shipFrom":[{"siteCode":"S1"}],"orders":[]}"#,
        )
        .unwrap_err(),
        EngineError::MappingFailure {
            rule: 5,
            message: Some("active order qty must be positive".into()),
        }
    );

    // Also verify explicitly identity-wired + assertion-gated FirstItem (`if-else(gate, first-items(...))`)
    // and FirstMatching (`filter(first-items(filter(RefData.orders, orderNo == primary.orderNo), 1), gate)`)
    // plus inline scalar filter over MatchedOrder.optDate lower all 6 FailureRules with 0 skipped-exception
    // warnings, pass full project validation, and enforce exact runtime semantics.
    let gated_mfd = dir.write(
        "gated_identity_exceptions.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="RefFilePath" library="core" uid="5" kind="6">
          <targets><datapoint pos="0" key="50"/></targets>
          <data><input datatype="string"/></data>
        </component>
        <component name="Primary" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="orders" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" outkey="100">
                    <entry name="orderNo" type="json-property"><entry name="string" outkey="101"/></entry>
                    <entry name="active" type="json-property"><entry name="boolean" outkey="102"/></entry>
                    <entry name="qty" type="json-property"><entry name="integer" outkey="103"/></entry>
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
              <entry name="FileInstance" inpkey="110"><entry name="document"><entry name="root"><entry name="object">
                <entry name="header" type="json-property"><entry name="object">
                  <entry name="orgId" type="json-property"><entry name="string" outkey="111"/></entry>
                </entry></entry>
                <entry name="shipFrom" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" outkey="112">
                    <entry name="siteCode" type="json-property"><entry name="string" outkey="113"/></entry>
                  </entry>
                </entry></entry></entry>
                <entry name="orders" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" outkey="114">
                    <entry name="orderNo" type="json-property"><entry name="string" outkey="115"/></entry>
                    <entry name="billTo" type="json-property"><entry name="string" outkey="116"/></entry>
                    <entry name="optDate" type="json-property"><entry name="string" outkey="117"/></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="ref.schema.json" inputinstance="ref.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="20" kind="2"><targets><datapoint pos="0" key="200"/></targets><data><constant value="true" datatype="boolean"/></data></component>
        <component name="constant" library="core" uid="21" kind="2"><targets><datapoint pos="0" key="201"/></targets><data><constant value="" datatype="string"/></data></component>
        <component name="constant" library="core" uid="22" kind="2"><targets><datapoint pos="0" key="202"/></targets><data><constant value="1" datatype="decimal"/></data></component>
        <component name="constant" library="core" uid="23" kind="2"><targets><datapoint pos="0" key="203"/></targets><data><constant value="8" datatype="integer"/></data></component>
        <!-- Rule 1: count(RefData.shipFrom) == 1 (assertion gate 408) -->
        <component name="count" library="core" uid="40" kind="5"><sources><datapoint pos="0" key="400"/><datapoint pos="1" key="401"/></sources><targets><datapoint pos="0" key="402"/></targets></component>
        <component name="equal" library="core" uid="41" kind="5"><sources><datapoint pos="0" key="403"/><datapoint pos="1" key="404"/></sources><targets><datapoint pos="0" key="405"/></targets></component>
        <component name="filter" library="core" uid="42" kind="3"><sources><datapoint pos="0" key="406"/><datapoint pos="1" key="407"/></sources><targets><datapoint pos="0" key="408"/><datapoint pos="1" key="409"/></targets></component>
        <component name="constant" library="core" uid="43" kind="2"><targets><datapoint pos="0" key="410"/></targets><data><constant value="need one shipFrom" datatype="string"/></data></component>
        <component name="exc_shipfrom_count" library="core" uid="44" kind="18"><sources><datapoint pos="0" key="411"/><datapoint pos="1" key="412"/></sources></component>
        <!-- Identity-wired gated ShipFrom (if-else(gate, first-items(shipFrom, 1))) -->
        <component name="first-items" library="core" uid="45" kind="5"><sources><datapoint pos="0" key="415"/><datapoint pos="1" key="416"/></sources><targets><datapoint pos="0" key="417"/></targets></component>
        <component name="if-else" library="core" uid="46" kind="4"><sources><datapoint pos="0" key="418"/><datapoint pos="1" key="419"/><datapoint pos="2" key="420"/></sources><targets><datapoint pos="0" key="421"/></targets></component>
        <component name="ShipFrom" library="json" uid="47" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="430">
                  <entry name="siteCode" type="json-property" expanded="1"><entry name="string" inpkey="431" outkey="432"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="shipFrom" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
            <json schema="ref.schema.json"/>
          </data>
        </component>
        <!-- Rule 2: ShipFrom.siteCode != "" -->
        <component name="not-equal" library="core" uid="48" kind="5"><sources><datapoint pos="0" key="440"/><datapoint pos="1" key="441"/></sources><targets><datapoint pos="0" key="442"/></targets></component>
        <component name="filter" library="core" uid="49" kind="3"><sources><datapoint pos="0" key="443"/><datapoint pos="1" key="444"/></sources><targets><datapoint pos="0" key="445"/><datapoint pos="1" key="446"/></targets></component>
        <component name="constant" library="core" uid="51" kind="2"><targets><datapoint pos="0" key="447"/></targets><data><constant value="siteCode required" datatype="string"/></data></component>
        <component name="exc_sitecode" library="core" uid="52" kind="18"><sources><datapoint pos="0" key="448"/><datapoint pos="1" key="449"/></sources></component>
        <!-- Identity-wired gated MatchedOrder (filter(first-items(filter(RefData.orders, orderNo == primary.orderNo), 1), gate)) -->
        <component name="equal" library="core" uid="60" kind="5"><sources><datapoint pos="0" key="600"/><datapoint pos="1" key="601"/></sources><targets><datapoint pos="0" key="602"/></targets></component>
        <component name="filter" library="core" uid="61" kind="3"><sources><datapoint pos="0" key="603"/><datapoint pos="1" key="604"/></sources><targets><datapoint pos="0" key="605"/><datapoint pos="1" key="606"/></targets></component>
        <component name="first-items" library="core" uid="62" kind="5"><sources><datapoint pos="0" key="607"/><datapoint pos="1" key="608"/></sources><targets><datapoint pos="0" key="609"/></targets></component>
        <component name="filter" library="core" uid="63" kind="3"><sources><datapoint pos="0" key="610"/><datapoint pos="1" key="611"/></sources><targets><datapoint pos="0" key="612"/><datapoint pos="1" key="613"/></targets></component>
        <component name="MatchedOrder" library="json" uid="64" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="620">
                  <entry name="orderNo" type="json-property" expanded="1"><entry name="string" inpkey="621"/></entry>
                  <entry name="billTo" type="json-property" expanded="1"><entry name="string" inpkey="622" outkey="623"/></entry>
                  <entry name="optDate" type="json-property" expanded="1"><entry name="string" inpkey="624" outkey="625"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="orders" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
            <json schema="ref.schema.json"/>
          </data>
        </component>
        <!-- Rule 3: MatchedOrder.billTo != "" -->
        <component name="substitute-missing" library="core" uid="65" kind="5"><sources><datapoint pos="0" key="630"/><datapoint pos="1" key="631"/></sources><targets><datapoint pos="0" key="632"/></targets></component>
        <component name="not-equal" library="core" uid="66" kind="5"><sources><datapoint pos="0" key="633"/><datapoint pos="1" key="634"/></sources><targets><datapoint pos="0" key="635"/></targets></component>
        <component name="filter" library="core" uid="67" kind="3"><sources><datapoint pos="0" key="636"/><datapoint pos="1" key="637"/></sources><targets><datapoint pos="0" key="638"/><datapoint pos="1" key="639"/></targets></component>
        <component name="constant" library="core" uid="68" kind="2"><targets><datapoint pos="0" key="640"/></targets><data><constant value="billTo required" datatype="string"/></data></component>
        <component name="exc_billto" library="core" uid="69" kind="18"><sources><datapoint pos="0" key="641"/><datapoint pos="1" key="642"/></sources></component>
        <!-- Rule 4: Inline singleton scalar filter on MatchedOrder.optDate -->
        <component name="substitute-missing" library="core" uid="70" kind="5"><sources><datapoint pos="0" key="700"/><datapoint pos="1" key="701"/></sources><targets><datapoint pos="0" key="702"/></targets></component>
        <component name="left-trim" library="lang" uid="71" kind="5"><sources><datapoint pos="0" key="703"/></sources><targets><datapoint pos="0" key="704"/></targets></component>
        <component name="right-trim" library="lang" uid="72" kind="5"><sources><datapoint pos="0" key="705"/></sources><targets><datapoint pos="0" key="706"/></targets></component>
        <component name="not-equal" library="core" uid="73" kind="5"><sources><datapoint pos="0" key="707"/><datapoint pos="1" key="708"/></sources><targets><datapoint pos="0" key="709"/></targets></component>
        <component name="filter" library="core" uid="74" kind="3"><sources><datapoint pos="0" key="710"/><datapoint pos="1" key="711"/></sources><targets><datapoint pos="0" key="712"/><datapoint pos="1" key="713"/></targets></component>
        <component name="string-length" library="core" uid="75" kind="5"><sources><datapoint pos="0" key="714"/></sources><targets><datapoint pos="0" key="715"/></targets></component>
        <component name="equal" library="core" uid="76" kind="5"><sources><datapoint pos="0" key="716"/><datapoint pos="1" key="717"/></sources><targets><datapoint pos="0" key="718"/></targets></component>
        <component name="filter" library="core" uid="77" kind="3"><sources><datapoint pos="0" key="719"/><datapoint pos="1" key="720"/></sources><targets><datapoint pos="0" key="721"/><datapoint pos="1" key="722"/></targets></component>
        <component name="constant" library="core" uid="78" kind="2"><targets><datapoint pos="0" key="723"/></targets><data><constant value="optDate must be 8 chars" datatype="string"/></data></component>
        <component name="exc_optdate" library="core" uid="79" kind="18"><sources><datapoint pos="0" key="724"/><datapoint pos="1" key="725"/></sources></component>
        <!-- Opposite filter-branch consumers + Target -->
        <component name="filter" library="core" uid="901" kind="3"><sources><datapoint pos="0" key="910"/><datapoint pos="1" key="911"/></sources><targets><datapoint pos="0" key="912"/><datapoint pos="1"/></targets></component>
        <component name="filter" library="core" uid="902" kind="3"><sources><datapoint pos="0" key="913"/><datapoint pos="1" key="914"/></sources><targets><datapoint pos="0" key="915"/><datapoint pos="1"/></targets></component>
        <component name="filter" library="core" uid="903" kind="3"><sources><datapoint pos="0" key="916"/><datapoint pos="1" key="917"/></sources><targets><datapoint pos="0" key="918"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="90" kind="5"><sources><datapoint pos="0" key="900"/><datapoint pos="1" key="901"/></sources><targets><datapoint pos="0" key="902"/></targets></component>
        <component name="Target" library="json" uid="95" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="count" type="json-property"><entry name="integer" inpkey="950"/></entry>
            </entry></entry></entry></entry></root>
            <json schema="target.schema.json" outputinstance="target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="50" to="110"/>
        <edge from="112" to="401"/><edge from="402" to="403"/><edge from="202" to="404"/>
        <edge from="200" to="406"/><edge from="405" to="407"/>
        <edge from="409" to="411"/><edge from="410" to="412"/>
        <edge from="112" to="415"/><edge from="202" to="416"/>
        <edge from="408" to="418"/><edge from="417" to="419"/>
        <edge from="421" to="430"/><edge from="113" to="431"/>
        <edge from="432" to="440"/><edge from="201" to="441"/>
        <edge from="200" to="443"/><edge from="442" to="444"/>
        <edge from="446" to="448"/><edge from="447" to="449"/>
        <edge from="115" to="600"/><edge from="101" to="601"/>
        <edge from="114" to="603"/><edge from="602" to="604"/>
        <edge from="605" to="607"/><edge from="202" to="608"/>
        <edge from="609" to="610"/><edge from="408" to="611"/>
        <edge from="612" to="620"/><edge from="115" to="621"/><edge from="116" to="622"/><edge from="117" to="624"/>
        <edge from="623" to="630"/><edge from="201" to="631"/>
        <edge from="632" to="633"/><edge from="201" to="634"/>
        <edge from="200" to="636"/><edge from="635" to="637"/>
        <edge from="639" to="641"/><edge from="640" to="642"/>
        <edge from="625" to="700"/><edge from="201" to="701"/>
        <edge from="702" to="703"/><edge from="704" to="705"/>
        <edge from="706" to="707"/><edge from="201" to="708"/>
        <edge from="706" to="710"/><edge from="709" to="711"/>
        <edge from="712" to="714"/><edge from="715" to="716"/><edge from="203" to="717"/>
        <edge from="200" to="719"/><edge from="718" to="720"/>
        <edge from="722" to="724"/><edge from="723" to="725"/>
        <edge from="100" to="910"/><edge from="445" to="911"/>
        <edge from="100" to="913"/><edge from="638" to="914"/>
        <edge from="100" to="916"/><edge from="721" to="917"/>
        <edge from="100" to="901"/><edge from="902" to="950"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    let gated = mfd::import(&gated_mfd).unwrap();
    assert!(
        !gated
            .warnings
            .iter()
            .any(|w| w.contains("skipped exception")),
        "all 4 gated identity-wired exceptions should lower cleanly: {:?}",
        gated.warnings
    );
    assert!(
        engine::validate(&gated.project).is_empty(),
        "{:?}",
        engine::validate(&gated.project)
    );
    assert_eq!(gated.project.failure_rules.len(), 4);
    let gated_extra = gated.project.extra_sources[0].name.clone();
    let run_gated = |primary_json: &str, ref_json: &str| {
        let primary = format_json::from_str(primary_json, &gated.project.source).unwrap();
        let ref_data =
            format_json::from_str(ref_json, &gated.project.extra_sources[0].schema).unwrap();
        engine::run_with_sources(
            &gated.project,
            &primary,
            vec![(gated_extra.clone(), ref_data)],
        )
    };
    let ok = run_gated(
        r#"{"orders":[{"orderNo":"O1","active":true,"qty":1},{"orderNo":"O2","active":true,"qty":2}]}"#,
        r#"{"header":{"orgId":"ORG1"},"shipFrom":[{"siteCode":"S1"}],"orders":[{"orderNo":"O1","billTo":"B1","optDate":"   "},{"orderNo":"O2","billTo":"B2","optDate":"20261207"}]}"#,
    )
    .expect("gated identity-wired happy path should succeed");
    assert_eq!(ok.field("count"), Some(&Instance::Scalar(IrValue::Int(2))));
    assert_eq!(
        run_gated(
            r#"{"orders":[{"orderNo":"O2","active":true,"qty":2}]}"#,
            r#"{"header":{"orgId":"ORG1"},"shipFrom":[{"siteCode":"S1"}],"orders":[{"orderNo":"O1","billTo":"B1"},{"orderNo":"O2","billTo":""}]}"#,
        )
        .unwrap_err(),
        EngineError::MappingFailure {
            rule: 3,
            message: Some("billTo required".into()),
        }
    );
    assert_eq!(
        run_gated(
            r#"{"orders":[{"orderNo":"O2","active":true,"qty":2}]}"#,
            r#"{"header":{"orgId":"ORG1"},"shipFrom":[{"siteCode":"S1"}],"orders":[{"orderNo":"O2","billTo":"B2","optDate":"SHORT"}]}"#,
        )
        .unwrap_err(),
        EngineError::MappingFailure {
            rule: 4,
            message: Some("optDate must be 8 chars".into()),
        }
    );
}

#[test]
fn filter_after_single_first_items_lowers_with_exact_first_then_filter_semantics() {
    let dir = TempDir::new("filter_after_first_items");
    dir.write(
        "source.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "shipments": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "id": { "type": "string" },
                  "refs": {
                    "type": "array",
                    "items": {
                      "type": "object",
                      "properties": { "tracking": { "type": "string" } },
                      "required": ["tracking"]
                    }
                  }
                },
                "required": ["id", "refs"]
              }
            }
          },
          "required": ["shipments"]
        }"#,
    );
    dir.write(
        "target.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "messages": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": {
                  "id": { "type": "string" },
                  "notes": {
                    "type": "array",
                    "items": {
                      "type": "object",
                      "properties": {
                        "qual": { "type": "string" },
                        "val": { "type": "string" }
                      },
                      "required": ["qual", "val"]
                    }
                  }
                },
                "required": ["id", "notes"]
              }
            }
          },
          "required": ["messages"]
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
                      <entry name="shipments" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">
                              <entry name="id" type="json-property"><entry name="string" outkey="101"/></entry>
                              <entry name="refs" type="json-property">
                                <entry name="array">
                                  <entry name="item" type="json-item">
                                    <entry name="object" outkey="102">
                                      <entry name="tracking" type="json-property"><entry name="string" outkey="103"/></entry>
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

        <component name="constant" library="core" uid="20" kind="2">
          <targets><datapoint pos="0" key="200"/></targets>
          <data><constant value="1" datatype="decimal"/></data>
        </component>
        <component name="constant" library="core" uid="21" kind="2">
          <targets><datapoint pos="0" key="201"/></targets>
          <data><constant value="" datatype="string"/></data>
        </component>
        <component name="constant" library="core" uid="22" kind="2">
          <targets><datapoint pos="0" key="202"/></targets>
          <data><constant value="TRK" datatype="string"/></data>
        </component>
        <component name="first-items" library="core" uid="23" kind="5">
          <sources><datapoint pos="0" key="210"/><datapoint pos="1" key="211"/></sources>
          <targets><datapoint pos="0" key="212"/></targets>
        </component>
        <component name="left-trim" library="lang" uid="24" kind="5">
          <sources><datapoint pos="0" key="213"/></sources>
          <targets><datapoint pos="0" key="214"/></targets>
        </component>
        <component name="right-trim" library="lang" uid="25" kind="5">
          <sources><datapoint pos="0" key="215"/></sources>
          <targets><datapoint pos="0" key="216"/></targets>
        </component>
        <component name="not-equal" library="core" uid="26" kind="5">
          <sources><datapoint pos="0" key="217"/><datapoint pos="1" key="218"/></sources>
          <targets><datapoint pos="0" key="219"/></targets>
        </component>
        <component name="filter" library="core" uid="27" kind="3">
          <sources><datapoint pos="0" key="220"/><datapoint pos="1" key="221"/></sources>
          <targets><datapoint pos="0" key="222"/><datapoint pos="1" key="223"/></targets>
        </component>

        <component name="Target" library="json" uid="50" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="messages" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="500">
                              <entry name="id" type="json-property"><entry name="string" inpkey="501"/></entry>
                              <entry name="notes" type="json-property">
                                <entry name="array">
                                  <entry name="item" type="json-item">
                                    <entry name="object" inpkey="502">
                                      <entry name="qual" type="json-property"><entry name="string" inpkey="503"/></entry>
                                      <entry name="val" type="json-property"><entry name="string" inpkey="504"/></entry>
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
        <edge from="100" to="500"/>
        <edge from="101" to="501"/>
        <edge from="103" to="210"/>
        <edge from="200" to="211"/>
        <edge from="212" to="213"/>
        <edge from="214" to="215"/>
        <edge from="216" to="217"/>
        <edge from="201" to="218"/>
        <edge from="212" to="220"/>
        <edge from="219" to="221"/>
        <edge from="222" to="502"/>
        <edge from="202" to="503"/>
        <edge from="212" to="504"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );

    let imported = import_strict(&mfd_path)
        .expect("filter after single first-items should lower cleanly with 0 warnings");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(
        engine::validate(&imported.project).is_empty(),
        "{:?}",
        engine::validate(&imported.project)
    );

    // Crucial semantic check:
    //  S1: first ref is blank ("   "), second ref is non-blank ("TRK-2") -> MUST emit 0 notes!
    //  S2: first ref is non-blank ("TRK-1"), second is also non-blank ("TRK-2") -> emits 1 note ("TRK-1").
    //  S3: empty refs -> emits 0 notes.
    let out = run_json(
        &imported.project,
        r#"{
          "shipments": [
            { "id": "S1", "refs": [{ "tracking": "   " }, { "tracking": "TRK-2" }] },
            { "id": "S2", "refs": [{ "tracking": "TRK-1" }, { "tracking": "TRK-2" }] },
            { "id": "S3", "refs": [] }
          ]
        }"#,
    );
    assert_eq!(
        out,
        json!({
            "messages": [
                { "id": "S1", "notes": [] },
                { "id": "S2", "notes": [{ "qual": "TRK", "val": "TRK-1" }] },
                { "id": "S3", "notes": [] }
            ]
        })
    );
}

#[test]
fn negative_refusal_controls_preserve_soundness_boundaries() {
    let dir = TempDir::new("negative_controls");
    dir.write("source.schema.json", NESTED_ORDERS_SOURCE_SCHEMA);
    dir.write(
        "leak_target.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "groups": {
              "type": "array",
              "items": {
                "type": "object",
                "properties": { "orderRef": { "type": "string" } }
              }
            },
            "leakedOrder": { "type": "string" }
          }
        }"#,
    );

    // 1. Identity-wired filtered terminal-item variable whose descendant output
    //    leaks to a target field OUTSIDE its driven repeating target loop MUST
    //    retain `repeating = true` and refuse under strict import.
    let leak_mfd = dir.write(
        "leak.mfd",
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
                      <entry name="orders" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">
                              <entry name="orderNo" type="json-property"><entry name="string" outkey="101"/></entry>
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
          <data><constant value="ACTIVE" datatype="string"/></data>
        </component>
        <component name="equal" library="core" uid="21" kind="5">
          <sources><datapoint pos="0" key="201"/><datapoint pos="1" key="202"/></sources>
          <targets><datapoint pos="0" key="203"/></targets>
        </component>
        <component name="filter" library="core" uid="22" kind="3">
          <sources><datapoint pos="0" key="204"/><datapoint pos="1" key="205"/></sources>
          <targets><datapoint pos="0" key="206"/><datapoint pos="1" key="207"/></targets>
        </component>
        <component name="LeakedOrders" library="json" uid="30" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="300" outkey="301">
                  <entry name="orderNo" type="json-property" expanded="1"><entry name="string" inpkey="302" outkey="303"/></entry>
                  <entry name="status" type="json-property" expanded="1"><entry name="string" inpkey="304"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="orders" type="json-property"/>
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
                      <entry name="groups" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="500">
                              <entry name="orderRef" type="json-property"><entry name="string" inpkey="501"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                      <entry name="leakedOrder" type="json-property"><entry name="string" inpkey="502"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="leak_target.schema.json" outputinstance="target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="102" to="201"/>
        <edge from="200" to="202"/>
        <edge from="100" to="204"/>
        <edge from="203" to="205"/>
        <edge from="206" to="300"/>
        <edge from="101" to="302"/>
        <edge from="102" to="304"/>
        <edge from="301" to="500"/>
        <edge from="303" to="501"/>
        <edge from="303" to="502"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    let leak_imported = mfd::import(&leak_mfd).unwrap();
    assert!(
        leak_imported
            .warnings
            .iter()
            .any(|w| w.contains("LeakedOrders") && w.contains("connected descendant overrides")),
        "expected leaked descendant to keep descendant-override guard: {:?}",
        leak_imported.warnings
    );
    assert!(import_strict(&leak_mfd).is_err());

    // 2. filter after first-items(..., 2) (count != 1) MUST still warn rather
    //    than mis-lowering as position() == 1.
    let first2_mfd = dir.write(
        "first2.mfd",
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
                      <entry name="orders" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">
                              <entry name="orderNo" type="json-property"><entry name="string" outkey="101"/></entry>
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
          <data><constant value="2" datatype="decimal"/></data>
        </component>
        <component name="constant" library="core" uid="21" kind="2">
          <targets><datapoint pos="0" key="201"/></targets>
          <data><constant value="ACTIVE" datatype="string"/></data>
        </component>
        <component name="first-items" library="core" uid="22" kind="5">
          <sources><datapoint pos="0" key="210"/><datapoint pos="1" key="211"/></sources>
          <targets><datapoint pos="0" key="212"/></targets>
        </component>
        <component name="equal" library="core" uid="23" kind="5">
          <sources><datapoint pos="0" key="213"/><datapoint pos="1" key="214"/></sources>
          <targets><datapoint pos="0" key="215"/></targets>
        </component>
        <component name="filter" library="core" uid="24" kind="3">
          <sources><datapoint pos="0" key="216"/><datapoint pos="1" key="217"/></sources>
          <targets><datapoint pos="0" key="218"/><datapoint pos="1" key="219"/></targets>
        </component>
        <component name="Target" library="json" uid="50" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="groups" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="500">
                              <entry name="orderRef" type="json-property"><entry name="string" inpkey="501"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="leak_target.schema.json" outputinstance="target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="100" to="210"/>
        <edge from="200" to="211"/>
        <edge from="102" to="213"/>
        <edge from="201" to="214"/>
        <edge from="212" to="216"/>
        <edge from="215" to="217"/>
        <edge from="218" to="500"/>
        <edge from="101" to="501"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    let first2_imported = mfd::import(&first2_mfd).unwrap();
    assert!(
        first2_imported
            .warnings
            .iter()
            .any(|w| w.contains("applies filter after first-items")),
        "filter after first-items(..., 2) must keep order warning: {:?}",
        first2_imported.warnings
    );

    // 3. group-by-backed terminal-item variable driving a kind=18 exception
    //    MUST still be refused as an unsupported sequence control.
    let groupby_exc_mfd = dir.write(
        "groupby_exc.mfd",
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
                      <entry name="orders" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">
                              <entry name="orderNo" type="json-property"><entry name="string" outkey="101"/></entry>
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
        <component name="group-by" library="core" uid="15" kind="5">
          <sources><datapoint pos="0" key="150"/><datapoint pos="1" key="151"/></sources>
          <targets><datapoint pos="0" key="152"/><datapoint pos="1" key="153"/></targets>
        </component>
        <component name="GroupedOrder" library="json" uid="16" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="160">
                  <entry name="orderNo" type="json-property" expanded="1"><entry name="string" inpkey="161" outkey="162"/></entry>
                  <entry name="status" type="json-property" expanded="1"><entry name="string" inpkey="163"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="orders" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="20" kind="2">
          <targets><datapoint pos="0" key="200"/></targets>
          <data><constant value="true" datatype="boolean"/></data>
        </component>
        <component name="constant" library="core" uid="21" kind="2">
          <targets><datapoint pos="0" key="201"/></targets>
          <data><constant value="" datatype="string"/></data>
        </component>
        <component name="not-equal" library="core" uid="22" kind="5">
          <sources><datapoint pos="0" key="202"/><datapoint pos="1" key="203"/></sources>
          <targets><datapoint pos="0" key="204"/></targets>
        </component>
        <component name="filter" library="core" uid="23" kind="3">
          <sources><datapoint pos="0" key="205"/><datapoint pos="1" key="206"/></sources>
          <targets><datapoint pos="0" key="207"/><datapoint pos="1" key="208"/></targets>
        </component>
        <component name="exc_grouped" library="core" uid="24" kind="18">
          <sources><datapoint pos="0" key="209"/></sources>
        </component>
        <component name="Target" library="json" uid="50" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="leakedOrder" type="json-property"><entry name="string" inpkey="500"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="leak_target.schema.json" outputinstance="target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="100" to="150"/>
        <edge from="102" to="151"/>
        <edge from="152" to="160"/>
        <edge from="101" to="161"/>
        <edge from="102" to="163"/>
        <edge from="162" to="202"/>
        <edge from="201" to="203"/>
        <edge from="200" to="205"/>
        <edge from="204" to="206"/>
        <edge from="208" to="209"/>
        <edge from="207" to="500"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    let grouped_imported = mfd::import(&groupby_exc_mfd).unwrap();
    assert!(grouped_imported.project.failure_rules.is_empty());
    assert!(
        grouped_imported
            .warnings
            .iter()
            .any(|w| w.contains("skipped exception `exc_grouped`")
                && w.contains("unsupported sequence control")),
        "group-by exception must stay refused: {:?}",
        grouped_imported.warnings
    );
}
