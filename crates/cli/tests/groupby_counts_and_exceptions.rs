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

fn write_grouped_counts_design(dir: &FixtureDir) -> PathBuf {
    dir.write(
        "source.schema.json",
        r#"{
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
}"#,
    );
    dir.write(
        "working.schema.json",
        r##"{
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
}"##,
    );
    dir.write(
        "summary.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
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
</xs:schema>"#,
    );
    dir.write(
        "grouped-counts.mfd",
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
          <vertex vertexkey="332"><edges><edge vertexkey="351"/></edges></vertex>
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
</mapping>"#,
    )
}

fn write_cross_doc_grouped_design(dir: &FixtureDir) -> PathBuf {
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
    dir.write(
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
    )
}

fn write_first_items_xml_design(dir: &FixtureDir) -> PathBuf {
    dir.write(
        "first-src.xsd",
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
        "first-dst.xsd",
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
    dir.write(
        "xml-first.mfd",
        r#"<mapping version="26">
  <component name="map" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="src" library="xml" uid="2" kind="14">
          <data>
            <root><entry name="Root"><entry name="Batch" outkey="10"><entry name="Id" outkey="11"/><entry name="Item" outkey="12"><entry name="Code" outkey="13"/></entry></entry></entry></root>
            <document schema="first-src.xsd" inputinstance="src.xml" instanceroot="{}Root"/>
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
            <document schema="first-dst.xsd" outputinstance="dst.xml" instanceroot="{}Out"/>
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
    )
}

fn write_first_items_json_design(dir: &FixtureDir) -> PathBuf {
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
    dir.write(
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
    )
}

fn write_kind18_exceptions_design(dir: &FixtureDir) -> PathBuf {
    dir.write(
        "exc-src.xsd",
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
        "exc-dst.xsd",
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
    dir.write(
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
            <document schema="exc-src.xsd" inputinstance="src.xml" instanceroot="{}Order"/>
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
            <document schema="exc-dst.xsd" outputinstance="dst.xml" instanceroot="{}Receipt"/>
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
        <edge from="12" to="71"/><edge from="30" to="72"/>
        <edge from="12" to="74"/><edge from="45" to="75"/>
        <edge from="12" to="77"/><edge from="66" to="78"/>
        <edge from="11" to="80"/><edge from="24" to="81"/>
        <edge from="12" to="82"/><edge from="13" to="83"/><edge from="14" to="84"/>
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
                other => panic!("unexpected scalar in parity fixture: {other:?}"),
            },
        }),
        other => panic!("unexpected instance in parity fixture: {other:?}"),
    }
}

#[test]
fn groupby_counts_first_items_and_exceptions_emit_rust_and_csharp() {
    let dir = FixtureDir::new("groupby_counts_exc_emit");
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime");

    for (label, path) in [
        ("grouped-counts", write_grouped_counts_design(&dir)),
        ("cross-grouped", write_cross_doc_grouped_design(&dir)),
        ("xml-first-items", write_first_items_xml_design(&dir)),
        ("json-first-items", write_first_items_json_design(&dir)),
        ("kind18-exceptions", write_kind18_exceptions_design(&dir)),
    ] {
        let imported = import_strict(&path);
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
fn groupby_counts_first_items_and_exceptions_match_interpreter_rust_and_csharp()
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

    let root = FixtureDir::new("groupby_counts_exc_parity");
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

    // Suite 1: group-by Counts over compute-when=once JSON array variables.
    {
        let design = write_grouped_counts_design(&root);
        let imported = import_strict(&design);
        let mut cases = Vec::new();
        for (name, payload) in [
            (
                "populated_with_nulls",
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
            ),
            ("empty_dispatches", r#"{"dispatches":[]}"#),
        ] {
            let input = format_json::from_str(payload, &imported.project.source)?;
            let expected = engine::run(&imported.project, &input)?;
            cases.push(json!({
                "name": name,
                "input": encode_instance(&input),
                "expected_instance": encode_instance(&expected),
            }));
        }
        verify_project("grouped_counts", &imported.project, cases, false)?;
    }

    // Suite 2: cross-document filtered Count with grouped-variable outer context.
    {
        let design = write_cross_doc_grouped_design(&root);
        let imported = import_strict(&design);
        let extra_name = imported.project.extra_sources[0].name.clone();
        let orders = format_json::from_str(
            r#"{"lines":[{"orderNo":"O1","bucket":"A"},{"orderNo":"O1","bucket":"A"},{"orderNo":"O2","bucket":"B"}]}"#,
            &imported.project.source,
        )?;
        let catalog = format_json::from_str(
            r#"{"entries":[{"orderNo":"O1","bucket":"A"},{"orderNo":"O1","bucket":"A"},{"orderNo":"O1","bucket":"Z"}]}"#,
            &imported.project.extra_sources[0].schema,
        )?;
        let expected = engine::run_with_sources(
            &imported.project,
            &orders,
            vec![(extra_name.clone(), catalog.clone())],
        )?;
        let cases = vec![json!({
            "name": "cross_doc_grouped_outer",
            "input": encode_instance(&orders),
            "extra_sources": [{"name": extra_name, "instance": encode_instance(&catalog)}],
            "expected_instance": encode_instance(&expected),
        })];
        verify_project("cross_doc_grouped", &imported.project, cases, false)?;
    }

    // Suite 3: first-items(..., constant(1)) on XML (decimal) and JSON (integer).
    {
        let xml_design = write_first_items_xml_design(&root);
        let xml_imported = import_strict(&xml_design);
        let xml_input = format_xml::from_str(
            "<Root><Batch><Id>B1</Id><Item><Code>C1</Code></Item><Item><Code>C2</Code></Item></Batch><Batch><Id>B2</Id></Batch></Root>",
            &xml_imported.project.source,
        )?;
        let xml_expected = engine::run(&xml_imported.project, &xml_input)?;
        verify_project(
            "first_items_xml",
            &xml_imported.project,
            vec![json!({
                "name": "xml_decimal_one",
                "input": encode_instance(&xml_input),
                "expected_instance": encode_instance(&xml_expected),
            })],
            false,
        )?;

        let json_design = write_first_items_json_design(&root);
        let json_imported = import_strict(&json_design);
        let json_input = format_json::from_str(
            r#"{"batches":[{"id":"B1","items":[{"code":"X1"},{"code":"X2"}]},{"id":"B2","items":[]}]}"#,
            &json_imported.project.source,
        )?;
        let json_output = engine::run(&json_imported.project, &json_input)?;
        let expected_json: Value = serde_json::from_str(&format_json::to_string(
            &json_imported.project.target,
            &json_output,
        )?)?;
        assert_eq!(
            expected_json,
            json!({"batches": [{"id": "B1", "primaryItem": {"code": "X1"}}, {"id": "B2"}]})
        );
        verify_project(
            "first_items_json",
            &json_imported.project,
            vec![json!({
                "name": "json_integer_one",
                "input": encode_instance(&json_input),
                "expected_json": expected_json,
            })],
            true,
        )?;
    }

    // Suite 4: kind=18 singleton root, per-item constant(true), and optional scalar-guarded exceptions.
    {
        let design = write_kind18_exceptions_design(&root);
        let imported = import_strict(&design);
        let mut cases = Vec::new();
        for (name, xml) in [
            (
                "happy_absent_and_ok_note",
                "<Order><HeaderId>H1</HeaderId><Line><Code>A</Code><Qty>2</Qty></Line><Line><Code>B</Code><Qty>5</Qty><Note>OK</Note></Line></Order>",
            ),
            (
                "singleton_no_lines",
                "<Order><HeaderId>H1</HeaderId></Order>",
            ),
            (
                "per_item_bad_qty",
                "<Order><HeaderId>H1</HeaderId><Line><Code>A</Code><Qty>2</Qty></Line><Line><Code>B</Code><Qty>0</Qty></Line></Order>",
            ),
            (
                "per_item_reject_note",
                "<Order><HeaderId>H1</HeaderId><Line><Code>A</Code><Qty>2</Qty><Note>REJECT</Note></Line></Order>",
            ),
        ] {
            let input = format_xml::from_str(xml, &imported.project.source)?;
            match engine::run(&imported.project, &input) {
                Ok(expected) => cases.push(json!({
                    "name": name,
                    "input": encode_instance(&input),
                    "expected_instance": encode_instance(&expected),
                })),
                Err(engine::EngineError::MappingFailure { rule, message }) => cases.push(json!({
                    "name": name,
                    "input": encode_instance(&input),
                    "expected_error": { "rule": rule, "message": message },
                })),
                Err(other) => panic!("unexpected engine error for {name}: {other:?}"),
            }
        }
        verify_project("kind18_exceptions", &imported.project, cases, false)?;
    }

    Ok(())
}
