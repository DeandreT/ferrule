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
            "ferrule_cli_{label}_{}_{}",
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

fn write_nested_identity_loops_design(dir: &FixtureDir) -> PathBuf {
    dir.write(
        "nested_source.schema.json",
        r#"{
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
        }"#,
    );
    dir.write(
        "nested_target.schema.json",
        r#"{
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
        }"#,
    );
    dir.write(
        "nested_loops.mfd",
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
                    <entry name="orderNo" type="json-property"><entry name="string" outkey="101"/></entry>
                    <entry name="status" type="json-property"><entry name="string" outkey="102"/></entry>
                    <entry name="lines" type="json-property"><entry name="array"><entry name="item" type="json-item">
                      <entry name="object" outkey="103">
                        <entry name="sku" type="json-property"><entry name="string" outkey="104"/></entry>
                        <entry name="qty" type="json-property"><entry name="integer" outkey="105"/></entry>
                      </entry>
                    </entry></entry></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="nested_source.schema.json" inputinstance="nested_source.json"/>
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
                  <entry name="lines" type="json-property" expanded="1"><entry name="array" expanded="1"><entry name="item" type="json-item" expanded="1">
                    <entry name="object" expanded="1" inpkey="305" outkey="306">
                      <entry name="sku" type="json-property" expanded="1"><entry name="string" inpkey="307" outkey="308"/></entry>
                      <entry name="qty" type="json-property" expanded="1"><entry name="integer" inpkey="309" outkey="310"/></entry>
                    </entry>
                  </entry></entry></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="orders" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
            <json schema="nested_source.schema.json"/>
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
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="orders" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/><entry name="lines" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
            <json schema="nested_source.schema.json"/>
          </data>
        </component>
        <component name="Target" library="json" uid="50" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="groups" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" inpkey="500">
                    <entry name="orderRef" type="json-property"><entry name="string" inpkey="501"/></entry>
                    <entry name="items" type="json-property"><entry name="array"><entry name="item" type="json-item">
                      <entry name="object" inpkey="502">
                        <entry name="part" type="json-property"><entry name="string" inpkey="503"/></entry>
                        <entry name="units" type="json-property"><entry name="integer" inpkey="504"/></entry>
                      </entry>
                    </entry></entry></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="nested_target.schema.json" outputinstance="nested_target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="102" to="201"/><edge from="200" to="202"/>
        <edge from="100" to="204"/><edge from="203" to="205"/>
        <edge from="206" to="300"/><edge from="101" to="302"/><edge from="102" to="304"/>
        <edge from="103" to="305"/><edge from="104" to="307"/><edge from="105" to="309"/>
        <edge from="306" to="320"/><edge from="308" to="322"/><edge from="310" to="324"/>
        <edge from="301" to="500"/><edge from="303" to="501"/>
        <edge from="321" to="502"/><edge from="323" to="503"/><edge from="325" to="504"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    )
}

fn write_kind18_exceptions_design(dir: &FixtureDir) -> PathBuf {
    dir.write(
        "exc_primary.schema.json",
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
        "exc_ref.schema.json",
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
            }
          },
          "required": ["header", "shipFrom"]
        }"#,
    );
    dir.write(
        "exc_target.schema.json",
        r#"{
          "type": "object",
          "properties": {
            "count": { "type": "integer" }
          },
          "required": ["count"]
        }"#,
    );
    dir.write(
        "exc_design.mfd",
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
                    <entry name="optDate" type="json-property"><entry name="string" outkey="104"/></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="exc_primary.schema.json" inputinstance="exc_primary.json"/>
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
              </entry></entry></entry></entry>
            </root>
            <json schema="exc_ref.schema.json" inputinstance="exc_ref.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="20" kind="2"><targets><datapoint pos="0" key="200"/></targets><data><constant value="true" datatype="boolean"/></data></component>
        <component name="constant" library="core" uid="21" kind="2"><targets><datapoint pos="0" key="201"/></targets><data><constant value="" datatype="string"/></data></component>
        <component name="constant" library="core" uid="22" kind="2"><targets><datapoint pos="0" key="202"/></targets><data><constant value="1" datatype="decimal"/></data></component>
        <component name="constant" library="core" uid="23" kind="2"><targets><datapoint pos="0" key="203"/></targets><data><constant value="8" datatype="integer"/></data></component>
        <component name="constant" library="core" uid="24" kind="2"><targets><datapoint pos="0" key="204"/></targets><data><constant value="0" datatype="integer"/></data></component>
        <!-- Rule 1: RefData.header.orgId != "" -->
        <component name="not-equal" library="core" uid="30" kind="5"><sources><datapoint pos="0" key="300"/><datapoint pos="1" key="301"/></sources><targets><datapoint pos="0" key="302"/></targets></component>
        <component name="filter" library="core" uid="31" kind="3"><sources><datapoint pos="0" key="303"/><datapoint pos="1" key="304"/></sources><targets><datapoint pos="0" key="305"/><datapoint pos="1" key="306"/></targets></component>
        <component name="constant" library="core" uid="32" kind="2"><targets><datapoint pos="0" key="307"/></targets><data><constant value="orgId required" datatype="string"/></data></component>
        <component name="exc_org" library="core" uid="33" kind="18"><sources><datapoint pos="0" key="308"/><datapoint pos="1" key="309"/></sources></component>
        <!-- Rule 2: ShipFrom = first-items(RefData.shipFrom, 1) -> siteCode != "" -->
        <component name="first-items" library="core" uid="45" kind="5"><sources><datapoint pos="0" key="415"/><datapoint pos="1" key="416"/></sources><targets><datapoint pos="0" key="417"/></targets></component>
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
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="shipFrom" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
            <json schema="exc_ref.schema.json"/>
          </data>
        </component>
        <component name="not-equal" library="core" uid="48" kind="5"><sources><datapoint pos="0" key="440"/><datapoint pos="1" key="441"/></sources><targets><datapoint pos="0" key="442"/></targets></component>
        <component name="filter" library="core" uid="49" kind="3"><sources><datapoint pos="0" key="443"/><datapoint pos="1" key="444"/></sources><targets><datapoint pos="0" key="445"/><datapoint pos="1" key="446"/></targets></component>
        <component name="constant" library="core" uid="51" kind="2"><targets><datapoint pos="0" key="447"/></targets><data><constant value="siteCode required" datatype="string"/></data></component>
        <component name="exc_sitecode" library="core" uid="52" kind="18"><sources><datapoint pos="0" key="448"/><datapoint pos="1" key="449"/></sources></component>
        <!-- Rule 3: inline singleton scalar filter on Primary.orders.optDate -->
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
        <!-- Rule 4: FilteredItems terminal-item variable ActiveOrders -> qty > 0 -->
        <component name="filter" library="core" uid="80" kind="3"><sources><datapoint pos="0" key="800"/><datapoint pos="1" key="801"/></sources><targets><datapoint pos="0" key="802"/><datapoint pos="1" key="803"/></targets></component>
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
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="orders" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
            <json schema="exc_primary.schema.json"/>
          </data>
        </component>
        <component name="greater" library="core" uid="82" kind="5"><sources><datapoint pos="0" key="820"/><datapoint pos="1" key="821"/></sources><targets><datapoint pos="0" key="822"/></targets></component>
        <component name="filter" library="core" uid="83" kind="3"><sources><datapoint pos="0" key="823"/><datapoint pos="1" key="824"/></sources><targets><datapoint pos="0" key="825"/><datapoint pos="1" key="826"/></targets></component>
        <component name="constant" library="core" uid="84" kind="2"><targets><datapoint pos="0" key="827"/></targets><data><constant value="active order qty must be positive" datatype="string"/></data></component>
        <component name="exc_active_qty" library="core" uid="85" kind="18"><sources><datapoint pos="0" key="828"/><datapoint pos="1" key="829"/></sources></component>
        <!-- Opposite filter consumers + Target -->
        <component name="filter" library="core" uid="901" kind="3"><sources><datapoint pos="0" key="910"/><datapoint pos="1" key="911"/></sources><targets><datapoint pos="0" key="912"/><datapoint pos="1"/></targets></component>
        <component name="filter" library="core" uid="902" kind="3"><sources><datapoint pos="0" key="913"/><datapoint pos="1" key="914"/></sources><targets><datapoint pos="0" key="915"/><datapoint pos="1"/></targets></component>
        <component name="filter" library="core" uid="903" kind="3"><sources><datapoint pos="0" key="916"/><datapoint pos="1" key="917"/></sources><targets><datapoint pos="0" key="918"/><datapoint pos="1"/></targets></component>
        <component name="filter" library="core" uid="904" kind="3"><sources><datapoint pos="0" key="919"/><datapoint pos="1" key="920"/></sources><targets><datapoint pos="0" key="921"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="90" kind="5"><sources><datapoint pos="0" key="900"/><datapoint pos="1" key="901"/></sources><targets><datapoint pos="0" key="902"/></targets></component>
        <component name="Target" library="json" uid="95" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="count" type="json-property"><entry name="integer" inpkey="950"/></entry>
            </entry></entry></entry></entry></root>
            <json schema="exc_target.schema.json" outputinstance="exc_target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="50" to="110"/>
        <edge from="111" to="300"/><edge from="201" to="301"/>
        <edge from="200" to="303"/><edge from="302" to="304"/>
        <edge from="306" to="308"/><edge from="307" to="309"/>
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
        <edge from="100" to="800"/><edge from="102" to="801"/><edge from="802" to="810"/>
        <edge from="814" to="820"/><edge from="204" to="821"/>
        <edge from="200" to="823"/><edge from="822" to="824"/>
        <edge from="826" to="828"/><edge from="827" to="829"/>
        <edge from="100" to="910"/><edge from="305" to="911"/>
        <edge from="100" to="913"/><edge from="445" to="914"/>
        <edge from="100" to="916"/><edge from="721" to="917"/>
        <edge from="100" to="919"/><edge from="825" to="920"/>
        <edge from="100" to="901"/><edge from="902" to="950"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    )
}

fn write_filter_after_first_items_design(dir: &FixtureDir) -> PathBuf {
    dir.write(
        "first_source.schema.json",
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
        "first_target.schema.json",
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
    dir.write(
        "filter_after_first.mfd",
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
                    <entry name="id" type="json-property"><entry name="string" outkey="101"/></entry>
                    <entry name="refs" type="json-property"><entry name="array"><entry name="item" type="json-item">
                      <entry name="object" outkey="102">
                        <entry name="tracking" type="json-property"><entry name="string" outkey="103"/></entry>
                      </entry>
                    </entry></entry></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="first_source.schema.json" inputinstance="first_source.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="20" kind="2"><targets><datapoint pos="0" key="200"/></targets><data><constant value="1" datatype="decimal"/></data></component>
        <component name="constant" library="core" uid="21" kind="2"><targets><datapoint pos="0" key="201"/></targets><data><constant value="" datatype="string"/></data></component>
        <component name="constant" library="core" uid="22" kind="2"><targets><datapoint pos="0" key="202"/></targets><data><constant value="TRK" datatype="string"/></data></component>
        <component name="first-items" library="core" uid="23" kind="5"><sources><datapoint pos="0" key="210"/><datapoint pos="1" key="211"/></sources><targets><datapoint pos="0" key="212"/></targets></component>
        <component name="left-trim" library="lang" uid="24" kind="5"><sources><datapoint pos="0" key="213"/></sources><targets><datapoint pos="0" key="214"/></targets></component>
        <component name="right-trim" library="lang" uid="25" kind="5"><sources><datapoint pos="0" key="215"/></sources><targets><datapoint pos="0" key="216"/></targets></component>
        <component name="not-equal" library="core" uid="26" kind="5"><sources><datapoint pos="0" key="217"/><datapoint pos="1" key="218"/></sources><targets><datapoint pos="0" key="219"/></targets></component>
        <component name="filter" library="core" uid="27" kind="3"><sources><datapoint pos="0" key="220"/><datapoint pos="1" key="221"/></sources><targets><datapoint pos="0" key="222"/><datapoint pos="1" key="223"/></targets></component>
        <component name="Target" library="json" uid="50" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
                <entry name="messages" type="json-property"><entry name="array"><entry name="item" type="json-item">
                  <entry name="object" inpkey="500">
                    <entry name="id" type="json-property"><entry name="string" inpkey="501"/></entry>
                    <entry name="notes" type="json-property"><entry name="array"><entry name="item" type="json-item">
                      <entry name="object" inpkey="502">
                        <entry name="qual" type="json-property"><entry name="string" inpkey="503"/></entry>
                        <entry name="val" type="json-property"><entry name="string" inpkey="504"/></entry>
                      </entry>
                    </entry></entry></entry>
                  </entry>
                </entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="first_target.schema.json" outputinstance="first_target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="100" to="500"/><edge from="101" to="501"/>
        <edge from="103" to="210"/><edge from="200" to="211"/>
        <edge from="212" to="213"/><edge from="214" to="215"/>
        <edge from="216" to="217"/><edge from="201" to="218"/>
        <edge from="212" to="220"/><edge from="219" to="221"/>
        <edge from="222" to="502"/><edge from="202" to="503"/><edge from="212" to="504"/>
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
fn array_var_loops_exceptions_and_filter_after_first_emit_rust_and_csharp() {
    let dir = FixtureDir::new("loops_exc_first_emit");
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime");
    for (label, mfd_path) in [
        (
            "nested_identity_loops",
            write_nested_identity_loops_design(&dir),
        ),
        ("kind18_exceptions", write_kind18_exceptions_design(&dir)),
        (
            "filter_after_first_items",
            write_filter_after_first_items_design(&dir),
        ),
    ] {
        let imported = import_strict(&mfd_path);
        let program = codegen::lower(&imported.project)
            .unwrap_or_else(|err| panic!("{label}: codegen::lower failed: {err}"));
        codegen_rust::emit(
            &program,
            &codegen_rust::Options {
                package_name: format!("parity-{label}"),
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
fn array_var_loops_exceptions_and_filter_after_first_match_interpreter_rust_and_csharp()
-> Result<(), Box<dyn std::error::Error>> {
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

fn encode(instance: &Instance) -> JsonValue {
    match instance {
        Instance::Group(fields) => json!({
            "kind": "group",
            "fields": fields
                .iter()
                .map(|(name, value)| json!({ "name": name, "value": encode(value) }))
                .collect::<Vec<_>>(),
        }),
        Instance::Repeated(items) => json!({
            "kind": "repeated",
            "items": items.iter().map(encode).collect::<Vec<_>>(),
        }),
        Instance::MappedSequence(items) => json!({
            "kind": "mapped_sequence",
            "items": items.iter().map(encode).collect::<Vec<_>>(),
        }),
        Instance::Scalar(Value::JsonNull(_)) => json!({ "kind": "json_null" }),
        Instance::Scalar(value) => json!({
            "kind": "scalar",
            "value": match value {
                Value::Null => JsonValue::Null,
                Value::String(text) => JsonValue::String(text.clone()),
                Value::Int(number) => json!(number),
                Value::Bool(flag) => JsonValue::Bool(*flag),
                other => panic!("unexpected scalar: {other:?}"),
            },
        }),
        other => panic!("unexpected instance: {other:?}"),
    }
}

fn main() {
    let cases: Vec<JsonValue> =
        serde_json::from_slice(&std::fs::read("cases.json").unwrap()).unwrap();
    let target_schema = std::fs::read_to_string("target-schema.json").ok();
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
            if let Some(expected_json) = case.get("expected_json").filter(|v| !v.is_null()) {
                let actual: JsonValue = serde_json::from_str(
                    &serialize_json(target_schema.as_deref().unwrap(), &output).unwrap(),
                )
                .unwrap();
                assert_eq!(&actual, expected_json, "rust json parity {name}");
            } else {
                assert_eq!(encode(&output), case["expected_instance"], "rust instance parity {name}");
            }
        }
    }
}
"#;

    const CSHARP_HOST: &str = r#"using System.Text.Json;
using System.Text.Json.Nodes;
using Ferrule.Generated;
using Ferrule.Runtime;

using var cases = JsonDocument.Parse(File.ReadAllText("cases.json"));
var targetSchema = File.Exists("target-schema.json") ? File.ReadAllText("target-schema.json") : null;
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
    if (test.TryGetProperty("expected_json", out var expectedJsonProp) && expectedJsonProp.ValueKind != JsonValueKind.Null)
    {
        var expectedJson = JsonNode.Parse(expectedJsonProp.GetRawText())!;
        var actualJson = JsonNode.Parse(FerruleJson.Serialize(targetSchema!, output))!;
        if (!JsonNode.DeepEquals(actualJson, expectedJson))
        {
            throw new Exception($"C# JSON parity mismatch for {name}:\nexpected: {expectedJson.ToJsonString()}\nactual:   {actualJson.ToJsonString()}");
        }
    }
    else
    {
        var expectedInst = JsonNode.Parse(test.GetProperty("expected_instance").GetRawText())!;
        var actualInst = Encode(output);
        if (!JsonNode.DeepEquals(actualInst, expectedInst))
        {
            throw new Exception($"C# instance parity mismatch for {name}:\nexpected: {expectedInst.ToJsonString()}\nactual:   {actualInst.ToJsonString()}");
        }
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

static JsonNode Encode(FerruleInstance instance) => instance switch
{
    FerruleGroup group => new JsonObject
    {
        ["kind"] = "group",
        ["fields"] = new JsonArray(group.Fields.Select(f => (JsonNode)new JsonObject
        {
            ["name"] = f.Name,
            ["value"] = Encode(f.Value),
        }).ToArray()),
    },
    FerruleRepeated repeated => new JsonObject
    {
        ["kind"] = "repeated",
        ["items"] = new JsonArray(repeated.Items.Select(Encode).ToArray()),
    },
    FerruleMappedSequence mapped => new JsonObject
    {
        ["kind"] = "mapped_sequence",
        ["items"] = new JsonArray(mapped.Items.Select(Encode).ToArray()),
    },
    FerruleScalar scalar when scalar.Value.Kind == FerruleValueKind.JsonNull => new JsonObject
    {
        ["kind"] = "json_null",
    },
    FerruleScalar scalar => new JsonObject
    {
        ["kind"] = "scalar",
        ["value"] = scalar.Value.Kind switch
        {
            FerruleValueKind.Null => null,
            FerruleValueKind.String => JsonValue.Create(scalar.Value.StringValue),
            FerruleValueKind.Int64 => JsonValue.Create(scalar.Value.Int64Value),
            FerruleValueKind.Bool => JsonValue.Create(scalar.Value.BooleanValue),
            _ => throw new Exception($"Unexpected scalar kind: {scalar.Value.Kind}"),
        },
    },
    _ => throw new Exception($"Unexpected instance type: {instance.GetType().FullName}"),
};
"#;

    let root = FixtureDir::new("loops_exc_first_parity");
    let host_target = std::env::var_os("FERRULE_CODEGEN_HOST_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.0.join("cargo-target"));
    let dotnet_home = root.0.join(".dotnet-home");
    let nuget_packages = root.0.join(".nuget-packages");
    std::fs::create_dir_all(&dotnet_home)?;
    std::fs::create_dir_all(&nuget_packages)?;

    let verify_project = |label: &str,
                          project: &mapping::Project,
                          cases: Vec<Value>,
                          serialize_target_json: bool|
     -> Result<(), Box<dyn std::error::Error>> {
        let sub = root.0.join(label);
        std::fs::create_dir_all(&sub)?;
        let project_path = sub.join("project.json");
        std::fs::write(
            &project_path,
            mapping::project_file::encode_pretty(project)?,
        )?;
        let cases_bytes = serde_json::to_vec_pretty(&cases)?;
        let target_schema_bytes = serialize_target_json
            .then(|| serde_json::to_vec_pretty(&project.target))
            .transpose()?;

        // 1. Generated Rust execution parity.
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
        if let Some(schema_bytes) = &target_schema_bytes {
            std::fs::write(rust_output.join("target-schema.json"), schema_bytes)?;
        }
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

        // 2. Generated C# execution parity.
        let csharp_output = sub.join("csharp");
        generate_project(&project_path, &csharp_output, GenerateTarget::CSharp)?;
        std::fs::write(csharp_output.join("cases.json"), &cases_bytes)?;
        if let Some(schema_bytes) = &target_schema_bytes {
            std::fs::write(csharp_output.join("target-schema.json"), schema_bytes)?;
        }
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

    // Suite 1: Chained identity-wired terminal-item JSON variables driving nested repeating target loops.
    {
        let design = write_nested_identity_loops_design(&root);
        let imported = import_strict(&design);
        let mut cases = Vec::new();
        for (name, payload) in [
            (
                "filtered_and_nested",
                r#"{"orders":[{"orderNo":"O1","status":"SKIP","lines":[{"sku":"X","qty":9}]},{"orderNo":"O2","status":"ACTIVE","lines":[{"sku":"A1","qty":3},{"sku":"B2","qty":5}]},{"orderNo":"O3","status":"ACTIVE","lines":[]}]}"#,
            ),
            (
                "all_filtered_out",
                r#"{"orders":[{"orderNo":"O1","status":"HOLD","lines":[{"sku":"X","qty":1}]}]}"#,
            ),
            ("empty_orders", r#"{"orders":[]}"#),
        ] {
            let input = format_json::from_str(payload, &imported.project.source)?;
            let output = engine::run(&imported.project, &input)?;
            let expected_json: Value =
                serde_json::from_str(&format_json::to_string(&imported.project.target, &output)?)?;
            cases.push(json!({
                "name": name,
                "input": encode_instance(&input),
                "expected_json": expected_json,
            }));
        }
        verify_project("nested_identity_loops", &imported.project, cases, true)?;
    }

    // Suite 2: kind=18 exceptions (document-level FileInstance secondary source, FirstItem, inline scalar filter, FilteredItems).
    {
        let design = write_kind18_exceptions_design(&root);
        let imported = import_strict(&design);
        let extra_name = imported.project.extra_sources[0].name.clone();
        let mut cases = Vec::new();
        for (name, primary_json, ref_json) in [
            (
                "happy_inactive_zero_and_blank_opt_date",
                r#"{"orders":[{"orderNo":"O1","active":false,"qty":0,"optDate":"   "},{"orderNo":"O2","active":true,"qty":4,"optDate":"20261207"}]}"#,
                r#"{"header":{"orgId":"ORG1"},"shipFrom":[{"siteCode":"S1"}]}"#,
            ),
            (
                "fail_rule1_empty_org_id",
                r#"{"orders":[]}"#,
                r#"{"header":{"orgId":""},"shipFrom":[{"siteCode":"S1"}]}"#,
            ),
            (
                "fail_rule2_empty_ship_from_site_code",
                r#"{"orders":[]}"#,
                r#"{"header":{"orgId":"ORG1"},"shipFrom":[{"siteCode":""}]}"#,
            ),
            (
                "fail_rule3_bad_opt_date_length",
                r#"{"orders":[{"orderNo":"O2","active":true,"qty":2,"optDate":"BAD"}]}"#,
                r#"{"header":{"orgId":"ORG1"},"shipFrom":[{"siteCode":"S1"}]}"#,
            ),
            (
                "fail_rule4_active_zero_qty",
                r#"{"orders":[{"orderNo":"O2","active":true,"qty":0,"optDate":null}]}"#,
                r#"{"header":{"orgId":"ORG1"},"shipFrom":[{"siteCode":"S1"}]}"#,
            ),
        ] {
            let input = format_json::from_str(primary_json, &imported.project.source)?;
            let ref_data =
                format_json::from_str(ref_json, &imported.project.extra_sources[0].schema)?;
            match engine::run_with_sources(
                &imported.project,
                &input,
                vec![(extra_name.clone(), ref_data.clone())],
            ) {
                Ok(expected) => cases.push(json!({
                    "name": name,
                    "input": encode_instance(&input),
                    "extra_sources": [{"name": extra_name, "instance": encode_instance(&ref_data)}],
                    "expected_instance": encode_instance(&expected),
                })),
                Err(engine::EngineError::MappingFailure { rule, message }) => cases.push(json!({
                    "name": name,
                    "input": encode_instance(&input),
                    "extra_sources": [{"name": extra_name, "instance": encode_instance(&ref_data)}],
                    "expected_error": { "rule": rule, "message": message },
                })),
                Err(other) => panic!("unexpected engine error for {name}: {other:?}"),
            }
        }
        verify_project("kind18_exceptions", &imported.project, cases, false)?;
    }

    // Suite 3: filter-after-first-items(1) nested repeating target emission.
    {
        let design = write_filter_after_first_items_design(&root);
        let imported = import_strict(&design);
        let payload = r#"{
          "shipments": [
            { "id": "S1", "refs": [{ "tracking": "   " }, { "tracking": "TRK-2" }] },
            { "id": "S2", "refs": [{ "tracking": "TRK-1" }, { "tracking": "TRK-2" }] },
            { "id": "S3", "refs": [] }
          ]
        }"#;
        let input = format_json::from_str(payload, &imported.project.source)?;
        let output = engine::run(&imported.project, &input)?;
        let expected_json: Value =
            serde_json::from_str(&format_json::to_string(&imported.project.target, &output)?)?;
        assert_eq!(
            expected_json,
            json!({
                "messages": [
                    { "id": "S1", "notes": [] },
                    { "id": "S2", "notes": [{ "qual": "TRK", "val": "TRK-1" }] },
                    { "id": "S3", "notes": [] }
                ]
            })
        );
        verify_project(
            "filter_after_first_items",
            &imported.project,
            vec![json!({
                "name": "first_blank_emits_zero_while_first_valid_emits_one",
                "input": encode_instance(&input),
                "expected_json": expected_json,
            })],
            true,
        )?;
    }

    Ok(())
}
