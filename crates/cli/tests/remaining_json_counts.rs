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
            "ferrule_cli_rem_counts_{label}_{}_{}",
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

const WAREHOUSE_SOURCE_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "batches": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "code": { "type": "string" },
          "bins": {
            "type": "array",
            "items": {
              "type": "object",
              "properties": {
                "label": { "type": "string" },
                "entries": {
                  "type": "array",
                  "items": {
                    "type": "object",
                    "properties": {
                      "rawSlot": { "type": ["string", "null"] },
                      "rawLineNo": { "type": ["integer", "null"] },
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
  "required": ["batches"]
}"#;

const WORKING_SCHEMA: &str = r##"{
  "type": "object",
  "definitions": {
    "detailRow": {
      "type": "object",
      "properties": {
        "batchCode": { "type": "string" },
        "binKey": { "type": "string" },
        "slot": { "type": "string" },
        "lineNo": { "type": ["integer", "null"] },
        "sku": { "type": "string" }
      }
    },
    "groupRow": {
      "type": "object",
      "properties": {
        "batchCode": { "type": "string" },
        "binKey": { "type": "string" },
        "slot": { "type": "string" },
        "seq": { "type": "number" },
        "offset": { "type": "number" },
        "assignedNo": { "type": "number" },
        "rows": {
          "type": "array",
          "items": { "$ref": "#/definitions/detailRow" }
        }
      }
    }
  },
  "properties": {
    "details": {
      "type": "array",
      "items": { "$ref": "#/definitions/detailRow" }
    },
    "groups": {
      "type": "array",
      "items": { "$ref": "#/definitions/groupRow" }
    }
  }
}"##;

fn write_self_correlated_grouped_design(dir: &FixtureDir) -> PathBuf {
    dir.write("source.schema.json", WAREHOUSE_SOURCE_SCHEMA);
    dir.write("working.schema.json", WORKING_SCHEMA);
    dir.write(
        "report.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Report">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Batch" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Code" type="xs:string"/>
              <xs:element name="ValidGroups" type="xs:integer"/>
              <xs:element name="Entry" minOccurs="0" maxOccurs="unbounded">
                <xs:complexType>
                  <xs:sequence>
                    <xs:element name="Sku" type="xs:string"/>
                    <xs:element name="Offset" type="xs:integer"/>
                    <xs:element name="SameAssigned" type="xs:integer"/>
                    <xs:element name="DistinctLines" type="xs:integer"/>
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
        "self_correlated_grouped.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Warehouse" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" outkey="100">
                <entry name="batches" type="json-property"><entry name="array"><entry name="item" type="json-item" outkey="101"><entry name="object" outkey="102">
                  <entry name="code" type="json-property"><entry name="string" outkey="103"/></entry>
                  <entry name="bins" type="json-property"><entry name="array"><entry name="item" type="json-item" outkey="104"><entry name="object" outkey="105">
                    <entry name="entries" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="106">
                      <entry name="rawSlot" type="json-property"><entry name="string" outkey="107"/></entry>
                      <entry name="rawLineNo" type="json-property"><entry name="number" outkey="108"/></entry>
                      <entry name="sku" type="json-property"><entry name="string" outkey="109"/></entry>
                    </entry></entry></entry></entry>
                  </entry></entry></entry></entry>
                </entry></entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="source.schema.json" inputinstance="source.json"/>
          </data>
        </component>

        <component name="position" library="core" uid="20" kind="5"><sources><datapoint pos="0" key="200"/></sources><targets><datapoint pos="0" key="201"/></targets></component>
        <component name="string" library="core" uid="21" kind="5"><sources><datapoint pos="0" key="202"/></sources><targets><datapoint pos="0" key="203"/></targets></component>
        <component name="position" library="core" uid="22" kind="5"><sources><datapoint pos="0" key="204"/></sources><targets><datapoint pos="0" key="205"/></targets></component>
        <component name="string" library="core" uid="23" kind="5"><sources><datapoint pos="0" key="206"/></sources><targets><datapoint pos="0" key="207"/></targets></component>
        <component name="constant" library="core" uid="24" kind="2"><targets><datapoint pos="0" key="208"/></targets><data><constant value=":" datatype="string"/></data></component>
        <component name="concat" library="core" uid="25" kind="5"><sources><datapoint pos="0" key="209"/><datapoint pos="1" key="210"/><datapoint pos="2" key="211"/></sources><targets><datapoint pos="0" key="212"/></targets></component>

        <component name="constant" library="core" uid="26" kind="2"><targets><datapoint pos="0" key="213"/></targets><data><constant value="" datatype="string"/></data></component>
        <component name="substitute-missing" library="core" uid="27" kind="5"><sources><datapoint pos="0" key="214"/><datapoint pos="1" key="215"/></sources><targets><datapoint pos="0" key="216"/></targets></component>
        <component name="constant" library="core" uid="28" kind="2"><targets><datapoint pos="0" key="217"/></targets><data><constant value="\A[0-9]{1,4}\z" datatype="string"/></data></component>
        <component name="match-pattern" library="lang" uid="29" kind="5"><sources><datapoint pos="0" key="218"/><datapoint pos="1" key="219"/></sources><targets><datapoint pos="0" key="220"/></targets></component>
        <component name="constant" library="core" uid="30" kind="2"><targets><datapoint pos="0" key="221"/></targets><data><constant value="true" datatype="boolean"/></data></component>
        <component name="filter" library="core" uid="31" kind="3"><sources><datapoint pos="0" key="222"/><datapoint pos="1" key="223"/></sources><targets><datapoint pos="0" key="224"/><datapoint pos="1"/></targets></component>
        <component name="if-else" library="core" uid="32" kind="4"><sources><datapoint pos="0" key="225"/><datapoint pos="1" key="226"/><datapoint pos="2"/></sources><targets><datapoint pos="0" key="227"/></targets></component>

        <component name="exists" library="core" uid="33" kind="5"><sources><datapoint pos="0" key="228"/></sources><targets><datapoint pos="0" key="229"/></targets></component>
        <component name="filter" library="core" uid="34" kind="3"><sources><datapoint pos="0" key="230"/><datapoint pos="1" key="231"/></sources><targets><datapoint pos="0" key="232"/><datapoint pos="1"/></targets></component>
        <component name="if-else" library="core" uid="35" kind="4"><sources><datapoint pos="0" key="233"/><datapoint pos="1" key="234"/><datapoint pos="2"/></sources><targets><datapoint pos="0" key="235"/></targets></component>

        <component name="DetailRows" library="json" uid="40" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" outkey="400">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="401" outkey="402">
                      <entry name="batchCode" type="json-property"><entry name="string" inpkey="403" outkey="404"/></entry>
                      <entry name="binKey" type="json-property"><entry name="string" inpkey="405" outkey="406"/></entry>
                      <entry name="slot" type="json-property"><entry name="string" inpkey="407" outkey="408"/></entry>
                      <entry name="lineNo" type="json-property"><entry name="number" inpkey="409" outkey="410"/></entry>
                      <entry name="sku" type="json-property"><entry name="string" inpkey="411" outkey="412"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="details" type="json-property"/><entry name="array"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="concat" library="core" uid="45" kind="5"><sources><datapoint pos="0" key="450"/><datapoint pos="1" key="451"/><datapoint pos="2" key="452"/></sources><targets><datapoint pos="0" key="453"/></targets></component>
        <component name="group-by" library="core" uid="46" kind="5"><sources><datapoint pos="0" key="460"/><datapoint pos="1" key="461"/></sources><targets><datapoint pos="0" key="462"/><datapoint pos="1" key="463"/></targets></component>
        <component name="constant" library="core" uid="47" kind="2"><targets><datapoint pos="0" key="470"/></targets><data><constant value="1" datatype="decimal"/></data></component>
        <component name="first-items" library="core" uid="48" kind="5"><sources><datapoint pos="0" key="480"/><datapoint pos="1" key="481"/></sources><targets><datapoint pos="0" key="482"/></targets></component>

        <component name="FirstMember" library="json" uid="49" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1">
                <entry name="object" inpkey="490" outkey="491">
                  <entry name="batchCode" type="json-property"><entry name="string" inpkey="492" outkey="493"/></entry>
                  <entry name="binKey" type="json-property"><entry name="string" inpkey="494" outkey="495"/></entry>
                  <entry name="slot" type="json-property"><entry name="string" inpkey="496" outkey="497"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="details" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="substring-before" library="core" uid="50" kind="5"><sources><datapoint pos="0" key="500"/><datapoint pos="1" key="501"/></sources><targets><datapoint pos="0" key="502"/></targets></component>
        <component name="substring-after" library="core" uid="51" kind="5"><sources><datapoint pos="0" key="503"/><datapoint pos="1" key="504"/></sources><targets><datapoint pos="0" key="505"/></targets></component>
        <component name="number" library="core" uid="52" kind="5"><sources><datapoint pos="0" key="506"/></sources><targets><datapoint pos="0" key="507"/></targets></component>
        <component name="number" library="core" uid="53" kind="5"><sources><datapoint pos="0" key="508"/></sources><targets><datapoint pos="0" key="509"/></targets></component>
        <component name="constant" library="core" uid="54" kind="2"><targets><datapoint pos="0" key="510"/></targets><data><constant value="1000" datatype="decimal"/></data></component>
        <component name="multiply" library="core" uid="55" kind="5"><sources><datapoint pos="0" key="511"/><datapoint pos="1" key="512"/></sources><targets><datapoint pos="0" key="513"/></targets></component>
        <component name="add" library="core" uid="56" kind="5"><sources><datapoint pos="0" key="514"/><datapoint pos="1" key="515"/></sources><targets><datapoint pos="0" key="516"/></targets></component>

        <component name="Groups" library="json" uid="60" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" outkey="600">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="601" outkey="602">
                      <entry name="batchCode" type="json-property"><entry name="string" inpkey="603" outkey="604"/></entry>
                      <entry name="slot" type="json-property"><entry name="string" inpkey="605" outkey="606"/></entry>
                      <entry name="seq" type="json-property"><entry name="number" inpkey="607" outkey="608"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="EarlierGroups" library="json" uid="61" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" inpkey="620">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="621" outkey="622">
                      <entry name="batchCode" type="json-property"><entry name="string" inpkey="623" outkey="624"/></entry>
                      <entry name="slot" type="json-property"><entry name="string" inpkey="625" outkey="626"/></entry>
                      <entry name="seq" type="json-property"><entry name="number" inpkey="627" outkey="628"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="equal" library="core" uid="62" kind="5"><sources><datapoint pos="0" key="630"/><datapoint pos="1" key="631"/></sources><targets><datapoint pos="0" key="632"/></targets></component>
        <component name="equal" library="core" uid="63" kind="5"><sources><datapoint pos="0" key="633"/><datapoint pos="1" key="634"/></sources><targets><datapoint pos="0" key="635"/></targets></component>
        <component name="less" library="core" uid="64" kind="5"><sources><datapoint pos="0" key="636"/><datapoint pos="1" key="637"/></sources><targets><datapoint pos="0" key="638"/></targets></component>
        <component name="logical-and" library="core" uid="65" kind="5"><sources><datapoint pos="0" key="639"/><datapoint pos="1" key="640"/><datapoint pos="2" key="641"/></sources><targets><datapoint pos="0" key="642"/></targets></component>
        <component name="filter" library="core" uid="66" kind="3"><sources><datapoint pos="0" key="643"/><datapoint pos="1" key="644"/></sources><targets><datapoint pos="0" key="645"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="67" kind="5"><sources><datapoint pos="0" key="646"/><datapoint pos="1" key="647"/></sources><targets><datapoint pos="0" key="648"/></targets></component>

        <component name="number" library="core" uid="68" kind="5"><sources><datapoint pos="0" key="650"/></sources><targets><datapoint pos="0" key="651"/></targets></component>
        <component name="add" library="core" uid="69" kind="5"><sources><datapoint pos="0" key="652"/><datapoint pos="1" key="653"/></sources><targets><datapoint pos="0" key="654"/></targets></component>
        <component name="constant" library="core" uid="70" kind="2"><targets><datapoint pos="0" key="655"/></targets><data><constant value="9999" datatype="decimal"/></data></component>
        <component name="equal-or-less" library="core" uid="71" kind="5"><sources><datapoint pos="0" key="656"/><datapoint pos="1" key="657"/></sources><targets><datapoint pos="0" key="658"/></targets></component>
        <component name="filter" library="core" uid="72" kind="3"><sources><datapoint pos="0" key="659"/><datapoint pos="1" key="660"/></sources><targets><datapoint pos="0" key="661"/><datapoint pos="1"/></targets></component>
        <component name="if-else" library="core" uid="73" kind="4"><sources><datapoint pos="0" key="662"/><datapoint pos="1" key="663"/><datapoint pos="2"/></sources><targets><datapoint pos="0" key="664"/></targets></component>

        <component name="Assigned" library="json" uid="75" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" outkey="700">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="701" outkey="702">
                      <entry name="batchCode" type="json-property"><entry name="string" inpkey="703" outkey="704"/></entry>
                      <entry name="slot" type="json-property"><entry name="string" inpkey="705" outkey="706"/></entry>
                      <entry name="offset" type="json-property"><entry name="number" inpkey="707" outkey="708"/></entry>
                      <entry name="assignedNo" type="json-property"><entry name="number" inpkey="709" outkey="710"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="AssignedCopy" library="json" uid="76" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" inpkey="720">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="721" outkey="722">
                      <entry name="batchCode" type="json-property"><entry name="string" inpkey="723" outkey="724"/></entry>
                      <entry name="assignedNo" type="json-property"><entry name="number" inpkey="725" outkey="726"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <component name="equal" library="core" uid="77" kind="5"><sources><datapoint pos="0" key="730"/><datapoint pos="1" key="731"/></sources><targets><datapoint pos="0" key="732"/></targets></component>
        <component name="equal" library="core" uid="78" kind="5"><sources><datapoint pos="0" key="733"/><datapoint pos="1" key="734"/></sources><targets><datapoint pos="0" key="735"/></targets></component>
        <component name="logical-and" library="core" uid="79" kind="5"><sources><datapoint pos="0" key="736"/><datapoint pos="1" key="737"/></sources><targets><datapoint pos="0" key="738"/></targets></component>
        <component name="filter" library="core" uid="80" kind="3"><sources><datapoint pos="0" key="739"/><datapoint pos="1" key="740"/></sources><targets><datapoint pos="0" key="741"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="81" kind="5"><sources><datapoint pos="0" key="742"/><datapoint pos="1" key="743"/></sources><targets><datapoint pos="0" key="744"/></targets></component>

        <component name="Candidates" library="json" uid="82" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" inpkey="750">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="751" outkey="752">
                      <entry name="batchCode" type="json-property"><entry name="string" inpkey="753" outkey="754"/></entry>
                      <entry name="slot" type="json-property"><entry name="string" inpkey="755" outkey="756"/></entry>
                      <entry name="lineNo" type="json-property"><entry name="number" inpkey="757" outkey="758"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="details" type="json-property"/><entry name="array"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>
        <component name="equal" library="core" uid="83" kind="5"><sources><datapoint pos="0" key="760"/><datapoint pos="1" key="761"/></sources><targets><datapoint pos="0" key="762"/></targets></component>
        <component name="equal" library="core" uid="84" kind="5"><sources><datapoint pos="0" key="763"/><datapoint pos="1" key="764"/></sources><targets><datapoint pos="0" key="765"/></targets></component>
        <component name="logical-and" library="core" uid="85" kind="5"><sources><datapoint pos="0" key="766"/><datapoint pos="1" key="767"/></sources><targets><datapoint pos="0" key="768"/></targets></component>
        <component name="filter" library="core" uid="86" kind="3"><sources><datapoint pos="0" key="769"/><datapoint pos="1" key="770"/></sources><targets><datapoint pos="0" key="771"/><datapoint pos="1"/></targets></component>
        <component name="MatchedDetails" library="json" uid="87" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1">
                <entry name="object" inpkey="772" outkey="773">
                  <entry name="lineNo" type="json-property"><entry name="number" inpkey="774" outkey="775"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="details" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>
        <component name="string" library="core" uid="88" kind="5"><sources><datapoint pos="0" key="776"/></sources><targets><datapoint pos="0" key="777"/></targets></component>
        <component name="distinct-values" library="core" uid="89" kind="5"><sources><datapoint pos="0" key="778"/></sources><targets><datapoint pos="0" key="779"/></targets></component>
        <component name="count" library="core" uid="90" kind="5"><sources><datapoint pos="0" key="780"/><datapoint pos="1" key="781"/></sources><targets><datapoint pos="0" key="782"/></targets></component>

        <component name="equal" library="core" uid="91" kind="5"><sources><datapoint pos="0" key="790"/><datapoint pos="1" key="791"/></sources><targets><datapoint pos="0" key="792"/></targets></component>
        <component name="equal" library="core" uid="92" kind="5"><sources><datapoint pos="0" key="793"/><datapoint pos="1" key="794"/></sources><targets><datapoint pos="0" key="795"/></targets></component>
        <component name="logical-and" library="core" uid="93" kind="5"><sources><datapoint pos="0" key="796"/><datapoint pos="1" key="797"/></sources><targets><datapoint pos="0" key="798"/></targets></component>
        <component name="filter" library="core" uid="94" kind="3"><sources><datapoint pos="0" key="799"/><datapoint pos="1" key="800"/></sources><targets><datapoint pos="0" key="801"/><datapoint pos="1"/></targets></component>
        <component name="filter" library="core" uid="95" kind="3"><sources><datapoint pos="0" key="802"/><datapoint pos="1" key="803"/></sources><targets><datapoint pos="0" key="804"/><datapoint pos="1"/></targets></component>
        <component name="equal" library="core" uid="96" kind="5"><sources><datapoint pos="0" key="805"/><datapoint pos="1" key="806"/></sources><targets><datapoint pos="0" key="807"/></targets></component>
        <component name="filter" library="core" uid="97" kind="3"><sources><datapoint pos="0" key="808"/><datapoint pos="1" key="809"/></sources><targets><datapoint pos="0" key="810"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="98" kind="5"><sources><datapoint pos="0" key="811"/><datapoint pos="1" key="812"/></sources><targets><datapoint pos="0" key="813"/></targets></component>

        <component name="Report" library="xml" uid="99" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Report">
              <entry name="Batch" inpkey="900">
                <entry name="Code" inpkey="901"/>
                <entry name="ValidGroups" inpkey="902"/>
                <entry name="Entry" inpkey="903">
                  <entry name="Sku" inpkey="904"/>
                  <entry name="Offset" inpkey="905"/>
                  <entry name="SameAssigned" inpkey="906"/>
                  <entry name="DistinctLines" inpkey="907"/>
                </entry>
              </entry>
            </entry></entry></entry></root>
            <document schema="report.xsd" outputinstance="report.xml" instanceroot="{}Report"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="101" to="200"/><edge from="201" to="202"/>
        <edge from="104" to="204"/><edge from="205" to="206"/>
        <edge from="203" to="209"/><edge from="208" to="210"/><edge from="207" to="211"/>
        <edge from="107" to="214"/><edge from="213" to="215"/>
        <edge from="216" to="218"/><edge from="217" to="219"/>
        <edge from="221" to="222"/><edge from="220" to="223"/>
        <edge from="224" to="225"/><edge from="216" to="226"/>
        <edge from="108" to="228"/><edge from="221" to="230"/><edge from="229" to="231"/>
        <edge from="232" to="233"/><edge from="108" to="234"/>
        <edge from="106" to="401"/><edge from="103" to="403"/><edge from="212" to="405"/>
        <edge from="227" to="407"/><edge from="235" to="409"/><edge from="109" to="411"/>
        <edge from="406" to="450"/><edge from="208" to="451"/><edge from="408" to="452"/>
        <edge from="402" to="460"/><edge from="453" to="461"/>
        <edge from="462" to="480"/><edge from="470" to="481"/>
        <edge from="482" to="490"/><edge from="404" to="492"/><edge from="406" to="494"/><edge from="408" to="496"/>
        <edge from="495" to="500"/><edge from="208" to="501"/>
        <edge from="495" to="503"/><edge from="208" to="504"/>
        <edge from="502" to="506"/><edge from="505" to="508"/>
        <edge from="507" to="511"/><edge from="510" to="512"/>
        <edge from="513" to="514"/><edge from="509" to="515"/>
        <edge from="463" to="601"/><edge from="493" to="603"/><edge from="497" to="605"/><edge from="516" to="607"/>
        <edge from="600" to="620"/><edge from="602" to="621"/><edge from="604" to="623"/>
        <edge from="606" to="625"/><edge from="608" to="627"/>
        <edge from="624" to="630"/><edge from="604" to="631"/>
        <edge from="626" to="633"/><edge from="606" to="634"/>
        <edge from="628" to="636"/><edge from="608" to="637"/>
        <edge from="632" to="639"/><edge from="635" to="640"/><edge from="638" to="641"/>
        <edge from="622" to="643"/><edge from="642" to="644"/>
        <edge from="602" to="646"/><edge from="645" to="647"/>
        <edge from="606" to="650"/><edge from="651" to="652"/><edge from="648" to="653"/>
        <edge from="654" to="656"/><edge from="655" to="657"/>
        <edge from="221" to="659"/><edge from="658" to="660"/>
        <edge from="661" to="662"/><edge from="654" to="663"/>
        <edge from="602" to="701"/><edge from="604" to="703"/><edge from="606" to="705"/>
        <edge from="648" to="707"/><edge from="664" to="709"/>
        <edge from="700" to="720"/><edge from="702" to="721"/><edge from="704" to="723"/><edge from="710" to="725"/>
        <edge from="724" to="730"/><edge from="704" to="731"/>
        <edge from="726" to="733"/><edge from="710" to="734"/>
        <edge from="732" to="736"/><edge from="735" to="737"/>
        <edge from="722" to="739"/><edge from="738" to="740"/>
        <edge from="702" to="742"/><edge from="741" to="743"/>
        <edge from="400" to="750"/><edge from="402" to="751"/><edge from="404" to="753"/>
        <edge from="408" to="755"/><edge from="410" to="757"/>
        <edge from="754" to="760"/><edge from="704" to="761"/>
        <edge from="756" to="763"/><edge from="706" to="764"/>
        <edge from="762" to="766"/><edge from="765" to="767"/>
        <edge from="752" to="769"/><edge from="768" to="770"/>
        <edge from="771" to="772"/><edge from="758" to="774"/>
        <edge from="775" to="776"/><edge from="777" to="778"/>
        <edge from="702" to="780"/><edge from="779" to="781"/>
        <edge from="744" to="790"/><edge from="470" to="791"/>
        <edge from="782" to="793"/><edge from="470" to="794"/>
        <edge from="792" to="796"/><edge from="795" to="797"/>
        <edge from="221" to="799"/><edge from="798" to="800"/>
        <edge from="702" to="802"/><edge from="801" to="803"/>
        <edge from="704" to="805"/><edge from="103" to="806"/>
        <edge from="804" to="808"/><edge from="807" to="809"/>
        <edge from="102" to="811"/><edge from="810" to="812"/>
        <edge from="102" to="900"/><edge from="103" to="901"/><edge from="813" to="902"/>
        <edge from="106" to="903"/><edge from="109" to="904"/>
        <edge from="648" to="905"/><edge from="744" to="906"/><edge from="782" to="907"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    )
}

fn write_chained_terminal_cross_doc_design(dir: &FixtureDir) -> PathBuf {
    dir.write("source.schema.json", WAREHOUSE_SOURCE_SCHEMA);
    dir.write("working.schema.json", WORKING_SCHEMA);
    dir.write(
        "reference.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "lines": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "batch": { "type": "string" },
          "lineText": { "type": "string" }
        },
        "required": ["batch", "lineText"]
      }
    }
  },
  "required": ["lines"]
}"#,
    );
    dir.write(
        "cross_out.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Result">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Item" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Sku" type="xs:string"/>
              <xs:element name="RefMatches" type="xs:integer"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    dir.write(
        "chained_terminal.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Warehouse" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" outkey="100">
                <entry name="batches" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="102">
                  <entry name="code" type="json-property"><entry name="string" outkey="103"/></entry>
                  <entry name="bins" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="105">
                    <entry name="entries" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="106">
                      <entry name="rawSlot" type="json-property"><entry name="string" outkey="107"/></entry>
                      <entry name="rawLineNo" type="json-property"><entry name="number" outkey="108"/></entry>
                      <entry name="sku" type="json-property"><entry name="string" outkey="109"/></entry>
                    </entry></entry></entry></entry>
                  </entry></entry></entry></entry>
                </entry></entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="source.schema.json" inputinstance="source.json"/>
          </data>
        </component>
        <component name="Reference" library="json" uid="11" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" outkey="110">
                <entry name="lines" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="111">
                  <entry name="batch" type="json-property"><entry name="string" outkey="112"/></entry>
                  <entry name="lineText" type="json-property"><entry name="string" outkey="113"/></entry>
                </entry></entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="reference.schema.json" inputinstance="reference.json"/>
          </data>
        </component>
        <component name="DetailRows" library="json" uid="20" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" outkey="200">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="201" outkey="202">
                      <entry name="batchCode" type="json-property"><entry name="string" inpkey="203" outkey="204"/></entry>
                      <entry name="slot" type="json-property"><entry name="string" inpkey="205" outkey="206"/></entry>
                      <entry name="lineNo" type="json-property"><entry name="number" inpkey="207" outkey="208"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="details" type="json-property"/><entry name="array"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>
        <component name="group-by" library="core" uid="25" kind="5"><sources><datapoint pos="0" key="250"/><datapoint pos="1" key="251"/></sources><targets><datapoint pos="0" key="252"/><datapoint pos="1" key="253"/></targets></component>
        <component name="Groups" library="json" uid="30" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" outkey="300">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="301" outkey="302">
                      <entry name="rows" type="json-property"><entry name="array" outkey="303"><entry name="item" type="json-item"><entry name="object" inpkey="304" outkey="305">
                        <entry name="batchCode" type="json-property"><entry name="string" inpkey="306" outkey="307"/></entry>
                        <entry name="lineNo" type="json-property"><entry name="number" inpkey="308" outkey="309"/></entry>
                      </entry></entry></entry></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>
        <component name="CurrentGroup" library="json" uid="31" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1">
                <entry name="object" inpkey="310" outkey="311">
                  <entry name="rows" type="json-property"><entry name="array" inpkey="312"><entry name="item" type="json-item"><entry name="object" inpkey="313" outkey="314">
                    <entry name="batchCode" type="json-property"><entry name="string" inpkey="315" outkey="316"/></entry>
                    <entry name="lineNo" type="json-property"><entry name="number" inpkey="317" outkey="318"/></entry>
                  </entry></entry></entry></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>
        <component name="CurrentDetail" library="json" uid="32" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1">
                <entry name="object" inpkey="320" outkey="321">
                  <entry name="batchCode" type="json-property"><entry name="string" inpkey="322" outkey="323"/></entry>
                  <entry name="lineNo" type="json-property"><entry name="number" inpkey="324" outkey="325"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="details" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>
        <component name="number" library="core" uid="40" kind="5"><sources><datapoint pos="0" key="400"/></sources><targets><datapoint pos="0" key="401"/></targets></component>
        <component name="equal" library="core" uid="41" kind="5"><sources><datapoint pos="0" key="402"/><datapoint pos="1" key="403"/></sources><targets><datapoint pos="0" key="404"/></targets></component>
        <component name="equal" library="core" uid="42" kind="5"><sources><datapoint pos="0" key="405"/><datapoint pos="1" key="406"/></sources><targets><datapoint pos="0" key="407"/></targets></component>
        <component name="logical-and" library="core" uid="43" kind="5"><sources><datapoint pos="0" key="408"/><datapoint pos="1" key="409"/></sources><targets><datapoint pos="0" key="410"/></targets></component>
        <component name="filter" library="core" uid="44" kind="3"><sources><datapoint pos="0" key="411"/><datapoint pos="1" key="412"/></sources><targets><datapoint pos="0" key="413"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="45" kind="5"><sources><datapoint pos="0" key="414"/><datapoint pos="1" key="415"/></sources><targets><datapoint pos="0" key="416"/></targets></component>
        <component name="Out" library="xml" uid="50" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Result">
              <entry name="Item" inpkey="500">
                <entry name="Sku" inpkey="501"/>
                <entry name="RefMatches" inpkey="502"/>
              </entry>
            </entry></entry></entry></root>
            <document schema="cross_out.xsd" outputinstance="out.xml" instanceroot="{}Result"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="106" to="201"/><edge from="103" to="203"/><edge from="107" to="205"/><edge from="108" to="207"/>
        <edge from="202" to="250"/><edge from="206" to="251"/>
        <edge from="253" to="301"/><edge from="202" to="304"/><edge from="204" to="306"/><edge from="208" to="308"/>
        <edge from="302" to="310"/><edge from="303" to="312"/><edge from="305" to="313"/><edge from="307" to="315"/><edge from="309" to="317"/>
        <edge from="314" to="320"/><edge from="316" to="322"/><edge from="318" to="324"/>
        <edge from="113" to="400"/>
        <edge from="112" to="402"/><edge from="323" to="403"/>
        <edge from="401" to="405"/><edge from="325" to="406"/>
        <edge from="404" to="408"/><edge from="407" to="409"/>
        <edge from="111" to="411"/><edge from="410" to="412"/>
        <edge from="321" to="414"/><edge from="413" to="415"/>
        <edge from="106" to="500"/><edge from="109" to="501"/><edge from="416" to="502"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    )
}

fn write_non_grouped_self_correlated_design(dir: &FixtureDir) -> PathBuf {
    dir.write(
        "rows.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "rows": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "kind": { "type": "string" },
          "rank": { "type": "integer" }
        },
        "required": ["kind", "rank"]
      }
    }
  },
  "required": ["rows"]
}"#,
    );
    dir.write(
        "rows_out.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Summary">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Row" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Kind" type="xs:string"/>
              <xs:element name="EarlierSameKind" type="xs:integer"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    dir.write(
        "non_grouped.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Src" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" outkey="100">
                <entry name="rows" type="json-property"><entry name="array" outkey="101"><entry name="item" type="json-item"><entry name="object" outkey="102">
                  <entry name="kind" type="json-property"><entry name="string" outkey="103"/></entry>
                  <entry name="rank" type="json-property"><entry name="number" outkey="104"/></entry>
                </entry></entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="rows.schema.json" inputinstance="rows.json"/>
          </data>
        </component>
        <component name="RowsCopy" library="json" uid="20" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="compute-when" ns="1"><setting value="once"/></entry>
              <entry name="document" ns="1">
                <entry name="array" inpkey="200">
                  <entry name="item" type="json-item">
                    <entry name="object" inpkey="201" outkey="202">
                      <entry name="kind" type="json-property"><entry name="string" inpkey="203" outkey="204"/></entry>
                      <entry name="rank" type="json-property"><entry name="number" inpkey="205" outkey="206"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="rows" type="json-property"/><entry name="array"/></root></parameter>
            <json schema="rows.schema.json"/>
          </data>
        </component>
        <component name="equal" library="core" uid="21" kind="5"><sources><datapoint pos="0" key="210"/><datapoint pos="1" key="211"/></sources><targets><datapoint pos="0" key="212"/></targets></component>
        <component name="less" library="core" uid="22" kind="5"><sources><datapoint pos="0" key="213"/><datapoint pos="1" key="214"/></sources><targets><datapoint pos="0" key="215"/></targets></component>
        <component name="logical-and" library="core" uid="23" kind="5"><sources><datapoint pos="0" key="216"/><datapoint pos="1" key="217"/></sources><targets><datapoint pos="0" key="218"/></targets></component>
        <component name="filter" library="core" uid="24" kind="3"><sources><datapoint pos="0" key="219"/><datapoint pos="1" key="220"/></sources><targets><datapoint pos="0" key="221"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="25" kind="5"><sources><datapoint pos="0" key="222"/><datapoint pos="1" key="223"/></sources><targets><datapoint pos="0" key="224"/></targets></component>
        <component name="Out" library="xml" uid="30" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Summary">
              <entry name="Row" inpkey="300">
                <entry name="Kind" inpkey="301"/>
                <entry name="EarlierSameKind" inpkey="302"/>
              </entry>
            </entry></entry></entry></root>
            <document schema="rows_out.xsd" outputinstance="out.xml" instanceroot="{}Summary"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="101" to="200"/><edge from="102" to="201"/><edge from="103" to="203"/><edge from="104" to="205"/>
        <edge from="204" to="210"/><edge from="103" to="211"/>
        <edge from="206" to="213"/><edge from="104" to="214"/>
        <edge from="212" to="216"/><edge from="215" to="217"/>
        <edge from="202" to="219"/><edge from="218" to="220"/>
        <edge from="102" to="222"/><edge from="221" to="223"/>
        <edge from="102" to="300"/><edge from="103" to="301"/><edge from="224" to="302"/>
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
fn remaining_json_counts_designs_import_validate_and_lower() {
    let root = FixtureDir::new("import_lower");
    for path in [
        write_self_correlated_grouped_design(&root),
        write_chained_terminal_cross_doc_design(&root),
        write_non_grouped_self_correlated_design(&root),
    ] {
        let imported = import_strict(&path);
        let lowered = codegen::lower(&imported.project).expect("shared lowering should succeed");
        assert!(
            codegen_rust::emit(
                &lowered,
                &codegen_rust::Options {
                    package_name: "remaining_json_counts".into(),
                    runtime_dependency: codegen_rust::RuntimeDependency::Path(
                        "../codegen-runtime".into()
                    ),
                },
            )
            .is_ok()
        );
        assert!(codegen_csharp::emit(&lowered).is_ok());
    }
}

#[cfg(feature = "codegen-tests")]
#[test]
fn remaining_json_counts_match_interpreter_rust_and_csharp()
-> Result<(), Box<dyn std::error::Error>> {
    use std::process::Command;

    use cli::{GenerateTarget, generate_project};

    const RUST_HOST: &str = r#"use codegen_runtime::{NamedInput, RuntimeError};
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
        let result: Result<Instance, RuntimeError> = if extras.is_empty() {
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
        let output = result.unwrap_or_else(|err| panic!("rust unexpected error {name}: {err:?}"));
        assert_eq!(encode(&output), case["expected_instance"], "rust instance parity {name}");
    }
}
"#;

    const CSHARP_HOST: &str = r#"using System.Text.Json;
using System.Text.Json.Nodes;
using Ferrule.Generated;
using Ferrule.Runtime;

using var cases = JsonDocument.Parse(File.ReadAllText("cases.json"));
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
    var output = extras.Count == 0
        ? GeneratedMapping.Execute(input)
        : GeneratedMapping.ExecuteWithSources(input, extras);
    var expectedInst = JsonNode.Parse(test.GetProperty("expected_instance").GetRawText())!;
    var actualInst = Encode(output);
    if (!JsonNode.DeepEquals(actualInst, expectedInst))
    {
        throw new Exception($"C# instance parity mismatch for {name}:\nexpected: {expectedInst.ToJsonString()}\nactual:   {actualInst.ToJsonString()}");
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

    // Suite 1: Same-source self-correlated grouped counts, distinct-values(string(terminal_item)),
    // match-pattern, nested-concat key provenance, and enclosing same-source nested counts.
    {
        let design = write_self_correlated_grouped_design(&root);
        let imported = import_strict(&design);
        let mut cases = Vec::new();
        for (name, payload) in [
            (
                "multi_batch_collisions_and_distinct_lines",
                r#"{"batches":[
                  {"code":"B1","bins":[
                    {"label":"K1","entries":[
                      {"rawSlot":"10","rawLineNo":100,"sku":"S1"},
                      {"rawSlot":"10","rawLineNo":100,"sku":"S2"}
                    ]},
                    {"label":"K2","entries":[
                      {"rawSlot":"10","rawLineNo":100,"sku":"S3"},
                      {"rawSlot":"11","rawLineNo":200,"sku":"S4"}
                    ]}
                  ]},
                  {"code":"B2","bins":[
                    {"label":"K1","entries":[
                      {"rawSlot":"5","rawLineNo":1,"sku":"S5"},
                      {"rawSlot":"5","rawLineNo":2,"sku":"S6"}
                    ]},
                    {"label":"K2","entries":[
                      {"rawSlot":"9","rawLineNo":7,"sku":"S7"}
                    ]}
                  ]}
                ]}"#,
            ),
            ("empty_batches", r#"{"batches":[]}"#),
        ] {
            let input = format_json::from_str(payload, &imported.project.source)?;
            let expected = engine::run(&imported.project, &input)?;
            cases.push(json!({
                "name": name,
                "input": encode_instance(&input),
                "expected_instance": encode_instance(&expected),
            }));
        }
        verify_project("self_correlated_grouped", &imported.project, cases)?;
    }

    // Suite 2: Cross-document filtered Count with chained terminal-item JSON variable outer context.
    {
        let design = write_chained_terminal_cross_doc_design(&root);
        let imported = import_strict(&design);
        let extra_name = imported.project.extra_sources[0].name.clone();
        let primary = format_json::from_str(
            r#"{"batches":[
              {"code":"B1","bins":[{"label":"K1","entries":[
                {"rawSlot":"1","rawLineNo":10,"sku":"S1"},
                {"rawSlot":"1","rawLineNo":20,"sku":"S2"}
              ]}]},
              {"code":"B2","bins":[{"label":"K2","entries":[
                {"rawSlot":"2","rawLineNo":10,"sku":"S3"}
              ]}]}
            ]}"#,
            &imported.project.source,
        )?;
        let reference = format_json::from_str(
            r#"{"lines":[
              {"batch":"B1","lineText":"10"},
              {"batch":"B1","lineText":"10"},
              {"batch":"B2","lineText":"10"}
            ]}"#,
            &imported.project.extra_sources[0].schema,
        )?;
        let expected = engine::run_with_sources(
            &imported.project,
            &primary,
            vec![(extra_name.clone(), reference.clone())],
        )?;
        verify_project(
            "chained_terminal_cross_doc",
            &imported.project,
            vec![json!({
                "name": "chained_terminal_outer",
                "input": encode_instance(&primary),
                "extra_sources": [{"name": extra_name, "instance": encode_instance(&reference)}],
                "expected_instance": encode_instance(&expected),
            })],
        )?;
    }

    // Suite 3: Non-grouped same-source self-correlated filtered Count.
    {
        let design = write_non_grouped_self_correlated_design(&root);
        let imported = import_strict(&design);
        let input = format_json::from_str(
            r#"{"rows":[{"kind":"A","rank":10},{"kind":"B","rank":5},{"kind":"A","rank":20},{"kind":"A","rank":15}]}"#,
            &imported.project.source,
        )?;
        let expected = engine::run(&imported.project, &input)?;
        verify_project(
            "non_grouped_self_correlated",
            &imported.project,
            vec![json!({
                "name": "earlier_same_kind",
                "input": encode_instance(&input),
                "expected_instance": encode_instance(&expected),
            })],
        )?;
    }

    Ok(())
}
