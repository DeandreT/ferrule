use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use ir::{Instance, Value};
use mapping::{AggregateOp, Node};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ferrule_remaining_counts_{label}_{}_{}",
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
        "firstSku": { "type": "string" },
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

const REPORT_TARGET_XSD: &str = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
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
</xs:schema>"#;

fn self_correlated_warehouse_mfd() -> &'static str {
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

        <!-- binKey = concat(string(position(batches)), ":", string(position(bins))) -->
        <component name="position" library="core" uid="20" kind="5"><sources><datapoint pos="0" key="200"/></sources><targets><datapoint pos="0" key="201"/></targets></component>
        <component name="string" library="core" uid="21" kind="5"><sources><datapoint pos="0" key="202"/></sources><targets><datapoint pos="0" key="203"/></targets></component>
        <component name="position" library="core" uid="22" kind="5"><sources><datapoint pos="0" key="204"/></sources><targets><datapoint pos="0" key="205"/></targets></component>
        <component name="string" library="core" uid="23" kind="5"><sources><datapoint pos="0" key="206"/></sources><targets><datapoint pos="0" key="207"/></targets></component>
        <component name="constant" library="core" uid="24" kind="2"><targets><datapoint pos="0" key="208"/></targets><data><constant value=":" datatype="string"/></data></component>
        <component name="concat" library="core" uid="25" kind="5"><sources><datapoint pos="0" key="209"/><datapoint pos="1" key="210"/><datapoint pos="2" key="211"/></sources><targets><datapoint pos="0" key="212"/></targets></component>

        <!-- slot = if-else(filter(true, match-pattern(substitute-missing(rawSlot, ""), "\A[0-9]{1,4}\z")), substitute-missing(rawSlot, "")) -->
        <component name="constant" library="core" uid="26" kind="2"><targets><datapoint pos="0" key="213"/></targets><data><constant value="" datatype="string"/></data></component>
        <component name="substitute-missing" library="core" uid="27" kind="5"><sources><datapoint pos="0" key="214"/><datapoint pos="1" key="215"/></sources><targets><datapoint pos="0" key="216"/></targets></component>
        <component name="constant" library="core" uid="28" kind="2"><targets><datapoint pos="0" key="217"/></targets><data><constant value="\A[0-9]{1,4}\z" datatype="string"/></data></component>
        <component name="match-pattern" library="lang" uid="29" kind="5"><sources><datapoint pos="0" key="218"/><datapoint pos="1" key="219"/></sources><targets><datapoint pos="0" key="220"/></targets></component>
        <component name="constant" library="core" uid="30" kind="2"><targets><datapoint pos="0" key="221"/></targets><data><constant value="true" datatype="boolean"/></data></component>
        <component name="filter" library="core" uid="31" kind="3"><sources><datapoint pos="0" key="222"/><datapoint pos="1" key="223"/></sources><targets><datapoint pos="0" key="224"/><datapoint pos="1"/></targets></component>
        <component name="if-else" library="core" uid="32" kind="4"><sources><datapoint pos="0" key="225"/><datapoint pos="1" key="226"/><datapoint pos="2"/></sources><targets><datapoint pos="0" key="227"/></targets></component>

        <!-- lineNo = if-else(filter(true, exists(rawLineNo)), rawLineNo) -->
        <component name="exists" library="core" uid="33" kind="5"><sources><datapoint pos="0" key="228"/></sources><targets><datapoint pos="0" key="229"/></targets></component>
        <component name="filter" library="core" uid="34" kind="3"><sources><datapoint pos="0" key="230"/><datapoint pos="1" key="231"/></sources><targets><datapoint pos="0" key="232"/><datapoint pos="1"/></targets></component>
        <component name="if-else" library="core" uid="35" kind="4"><sources><datapoint pos="0" key="233"/><datapoint pos="1" key="234"/><datapoint pos="2"/></sources><targets><datapoint pos="0" key="235"/></targets></component>

        <!-- DetailRows (compute-when=once JSON array variable) -->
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

        <!-- group-by key = concat(DetailRows.binKey, ":", DetailRows.slot) (nested concat with same separator) -->
        <component name="concat" library="core" uid="45" kind="5"><sources><datapoint pos="0" key="450"/><datapoint pos="1" key="451"/><datapoint pos="2" key="452"/></sources><targets><datapoint pos="0" key="453"/></targets></component>
        <component name="group-by" library="core" uid="46" kind="5"><sources><datapoint pos="0" key="460"/><datapoint pos="1" key="461"/></sources><targets><datapoint pos="0" key="462"/><datapoint pos="1" key="463"/></targets></component>
        <component name="constant" library="core" uid="47" kind="2"><targets><datapoint pos="0" key="470"/></targets><data><constant value="1" datatype="decimal"/></data></component>
        <component name="first-items" library="core" uid="48" kind="5"><sources><datapoint pos="0" key="480"/><datapoint pos="1" key="481"/></sources><targets><datapoint pos="0" key="482"/></targets></component>

        <!-- FirstMember (terminal-item JSON variable) -->
        <component name="FirstMember" library="json" uid="49" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1">
                <entry name="object" inpkey="490" outkey="491">
                  <entry name="batchCode" type="json-property"><entry name="string" inpkey="492" outkey="493"/></entry>
                  <entry name="binKey" type="json-property"><entry name="string" inpkey="494" outkey="495"/></entry>
                  <entry name="slot" type="json-property"><entry name="string" inpkey="496" outkey="497"/></entry>
                  <entry name="sku" type="json-property"><entry name="string" inpkey="498" outkey="499"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="details" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <!-- seq = add(multiply(number(substring-before(FirstMember.binKey, ":")), 1000), number(substring-after(FirstMember.binKey, ":"))) -->
        <component name="substring-before" library="core" uid="50" kind="5"><sources><datapoint pos="0" key="500"/><datapoint pos="1" key="501"/></sources><targets><datapoint pos="0" key="502"/></targets></component>
        <component name="substring-after" library="core" uid="51" kind="5"><sources><datapoint pos="0" key="503"/><datapoint pos="1" key="504"/></sources><targets><datapoint pos="0" key="505"/></targets></component>
        <component name="number" library="core" uid="52" kind="5"><sources><datapoint pos="0" key="506"/></sources><targets><datapoint pos="0" key="507"/></targets></component>
        <component name="number" library="core" uid="53" kind="5"><sources><datapoint pos="0" key="508"/></sources><targets><datapoint pos="0" key="509"/></targets></component>
        <component name="constant" library="core" uid="54" kind="2"><targets><datapoint pos="0" key="510"/></targets><data><constant value="1000" datatype="decimal"/></data></component>
        <component name="multiply" library="core" uid="55" kind="5"><sources><datapoint pos="0" key="511"/><datapoint pos="1" key="512"/></sources><targets><datapoint pos="0" key="513"/></targets></component>
        <component name="add" library="core" uid="56" kind="5"><sources><datapoint pos="0" key="514"/><datapoint pos="1" key="515"/></sources><targets><datapoint pos="0" key="516"/></targets></component>

        <!-- Groups (compute-when=once JSON array variable) -->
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
                      <entry name="firstSku" type="json-property"><entry name="string" inpkey="609" outkey="610"/></entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="groups" type="json-property"/><entry name="array"/></root></parameter>
            <json schema="working.schema.json"/>
          </data>
        </component>

        <!-- EarlierGroups (compute-when=once copy variable of Groups) -->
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

        <!-- Count A: offset = count(p0=Groups, p1=filter(EarlierGroups, batch==batch && slot==slot && seq<seq)) -->
        <component name="equal" library="core" uid="62" kind="5"><sources><datapoint pos="0" key="630"/><datapoint pos="1" key="631"/></sources><targets><datapoint pos="0" key="632"/></targets></component>
        <component name="equal" library="core" uid="63" kind="5"><sources><datapoint pos="0" key="633"/><datapoint pos="1" key="634"/></sources><targets><datapoint pos="0" key="635"/></targets></component>
        <component name="less" library="core" uid="64" kind="5"><sources><datapoint pos="0" key="636"/><datapoint pos="1" key="637"/></sources><targets><datapoint pos="0" key="638"/></targets></component>
        <component name="logical-and" library="core" uid="65" kind="5"><sources><datapoint pos="0" key="639"/><datapoint pos="1" key="640"/><datapoint pos="2" key="641"/></sources><targets><datapoint pos="0" key="642"/></targets></component>
        <component name="filter" library="core" uid="66" kind="3"><sources><datapoint pos="0" key="643"/><datapoint pos="1" key="644"/></sources><targets><datapoint pos="0" key="645"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="67" kind="5"><sources><datapoint pos="0" key="646"/><datapoint pos="1" key="647"/></sources><targets><datapoint pos="0" key="648"/></targets></component>

        <!-- assignedNo = if-else(filter(true, add(number(Groups.slot), offset) <= 9999), add(number(Groups.slot), offset)) -->
        <component name="number" library="core" uid="68" kind="5"><sources><datapoint pos="0" key="650"/></sources><targets><datapoint pos="0" key="651"/></targets></component>
        <component name="add" library="core" uid="69" kind="5"><sources><datapoint pos="0" key="652"/><datapoint pos="1" key="653"/></sources><targets><datapoint pos="0" key="654"/></targets></component>
        <component name="constant" library="core" uid="70" kind="2"><targets><datapoint pos="0" key="655"/></targets><data><constant value="9999" datatype="decimal"/></data></component>
        <component name="equal-or-less" library="core" uid="71" kind="5"><sources><datapoint pos="0" key="656"/><datapoint pos="1" key="657"/></sources><targets><datapoint pos="0" key="658"/></targets></component>
        <component name="filter" library="core" uid="72" kind="3"><sources><datapoint pos="0" key="659"/><datapoint pos="1" key="660"/></sources><targets><datapoint pos="0" key="661"/><datapoint pos="1"/></targets></component>
        <component name="if-else" library="core" uid="73" kind="4"><sources><datapoint pos="0" key="662"/><datapoint pos="1" key="663"/><datapoint pos="2"/></sources><targets><datapoint pos="0" key="664"/></targets></component>

        <!-- Assigned (compute-when=once JSON array variable) -->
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

        <!-- AssignedCopy (compute-when=once copy variable of Assigned) -->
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

        <!-- Count B: sameAssignedCount = count(p0=Assigned, p1=filter(AssignedCopy, batch==batch && assignedNo==assignedNo)) -->
        <component name="equal" library="core" uid="77" kind="5"><sources><datapoint pos="0" key="730"/><datapoint pos="1" key="731"/></sources><targets><datapoint pos="0" key="732"/></targets></component>
        <component name="equal" library="core" uid="78" kind="5"><sources><datapoint pos="0" key="733"/><datapoint pos="1" key="734"/></sources><targets><datapoint pos="0" key="735"/></targets></component>
        <component name="logical-and" library="core" uid="79" kind="5"><sources><datapoint pos="0" key="736"/><datapoint pos="1" key="737"/></sources><targets><datapoint pos="0" key="738"/></targets></component>
        <component name="filter" library="core" uid="80" kind="3"><sources><datapoint pos="0" key="739"/><datapoint pos="1" key="740"/></sources><targets><datapoint pos="0" key="741"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="81" kind="5"><sources><datapoint pos="0" key="742"/><datapoint pos="1" key="743"/></sources><targets><datapoint pos="0" key="744"/></targets></component>

        <!-- Candidates (compute-when=once copy of DetailRows) -> filter -> MatchedDetails (terminal-item) -> Count C -->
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

        <!-- Count D: enclosing same-source filtered group-by count over Assigned with nested counts B and C -->
        <component name="equal" library="core" uid="91" kind="5"><sources><datapoint pos="0" key="790"/><datapoint pos="1" key="791"/></sources><targets><datapoint pos="0" key="792"/></targets></component>
        <component name="equal" library="core" uid="92" kind="5"><sources><datapoint pos="0" key="793"/><datapoint pos="1" key="794"/></sources><targets><datapoint pos="0" key="795"/></targets></component>
        <component name="logical-and" library="core" uid="93" kind="5"><sources><datapoint pos="0" key="796"/><datapoint pos="1" key="797"/></sources><targets><datapoint pos="0" key="798"/></targets></component>
        <component name="filter" library="core" uid="94" kind="3"><sources><datapoint pos="0" key="799"/><datapoint pos="1" key="800"/></sources><targets><datapoint pos="0" key="801"/><datapoint pos="1"/></targets></component>
        <component name="filter" library="core" uid="95" kind="3"><sources><datapoint pos="0" key="802"/><datapoint pos="1" key="803"/></sources><targets><datapoint pos="0" key="804"/><datapoint pos="1"/></targets></component>
        <component name="equal" library="core" uid="96" kind="5"><sources><datapoint pos="0" key="805"/><datapoint pos="1" key="806"/></sources><targets><datapoint pos="0" key="807"/></targets></component>
        <component name="filter" library="core" uid="97" kind="3"><sources><datapoint pos="0" key="808"/><datapoint pos="1" key="809"/></sources><targets><datapoint pos="0" key="810"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="98" kind="5"><sources><datapoint pos="0" key="811"/><datapoint pos="1" key="812"/></sources><targets><datapoint pos="0" key="813"/></targets></component>

        <!-- Report target -->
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
        <!-- binKey -->
        <edge from="101" to="200"/><edge from="201" to="202"/>
        <edge from="104" to="204"/><edge from="205" to="206"/>
        <edge from="203" to="209"/><edge from="208" to="210"/><edge from="207" to="211"/>
        <!-- slot -->
        <edge from="107" to="214"/><edge from="213" to="215"/>
        <edge from="216" to="218"/><edge from="217" to="219"/>
        <edge from="221" to="222"/><edge from="220" to="223"/>
        <edge from="224" to="225"/><edge from="216" to="226"/>
        <!-- lineNo -->
        <edge from="108" to="228"/><edge from="221" to="230"/><edge from="229" to="231"/>
        <edge from="232" to="233"/><edge from="108" to="234"/>
        <!-- DetailRows -->
        <edge from="106" to="401"/><edge from="103" to="403"/><edge from="212" to="405"/>
        <edge from="227" to="407"/><edge from="235" to="409"/><edge from="109" to="411"/>
        <!-- group-by + FirstMember -->
        <edge from="406" to="450"/><edge from="208" to="451"/><edge from="408" to="452"/>
        <edge from="402" to="460"/><edge from="453" to="461"/>
        <edge from="462" to="480"/><edge from="470" to="481"/>
        <edge from="482" to="490"/><edge from="404" to="492"/><edge from="406" to="494"/>
        <edge from="408" to="496"/><edge from="412" to="498"/>
        <!-- seq -->
        <edge from="495" to="500"/><edge from="208" to="501"/>
        <edge from="495" to="503"/><edge from="208" to="504"/>
        <edge from="502" to="506"/><edge from="505" to="508"/>
        <edge from="507" to="511"/><edge from="510" to="512"/>
        <edge from="513" to="514"/><edge from="509" to="515"/>
        <!-- Groups + EarlierGroups -->
        <edge from="463" to="601"/><edge from="493" to="603"/><edge from="497" to="605"/>
        <edge from="516" to="607"/><edge from="499" to="609"/>
        <edge from="600" to="620"/><edge from="602" to="621"/><edge from="604" to="623"/>
        <edge from="606" to="625"/><edge from="608" to="627"/>
        <!-- Count A -->
        <edge from="624" to="630"/><edge from="604" to="631"/>
        <edge from="626" to="633"/><edge from="606" to="634"/>
        <edge from="628" to="636"/><edge from="608" to="637"/>
        <edge from="632" to="639"/><edge from="635" to="640"/><edge from="638" to="641"/>
        <edge from="622" to="643"/><edge from="642" to="644"/>
        <edge from="602" to="646"/><edge from="645" to="647"/>
        <!-- assignedNo -->
        <edge from="606" to="650"/><edge from="651" to="652"/><edge from="648" to="653"/>
        <edge from="654" to="656"/><edge from="655" to="657"/>
        <edge from="221" to="659"/><edge from="658" to="660"/>
        <edge from="661" to="662"/><edge from="654" to="663"/>
        <!-- Assigned + AssignedCopy -->
        <edge from="602" to="701"/><edge from="604" to="703"/><edge from="606" to="705"/>
        <edge from="648" to="707"/><edge from="664" to="709"/>
        <edge from="700" to="720"/><edge from="702" to="721"/><edge from="704" to="723"/><edge from="710" to="725"/>
        <!-- Count B -->
        <edge from="724" to="730"/><edge from="704" to="731"/>
        <edge from="726" to="733"/><edge from="710" to="734"/>
        <edge from="732" to="736"/><edge from="735" to="737"/>
        <edge from="722" to="739"/><edge from="738" to="740"/>
        <edge from="702" to="742"/><edge from="741" to="743"/>
        <!-- Candidates + MatchedDetails + Count C -->
        <edge from="400" to="750"/><edge from="402" to="751"/><edge from="404" to="753"/>
        <edge from="408" to="755"/><edge from="410" to="757"/>
        <edge from="754" to="760"/><edge from="704" to="761"/>
        <edge from="756" to="763"/><edge from="706" to="764"/>
        <edge from="762" to="766"/><edge from="765" to="767"/>
        <edge from="752" to="769"/><edge from="768" to="770"/>
        <edge from="771" to="772"/><edge from="758" to="774"/>
        <edge from="775" to="776"/><edge from="777" to="778"/>
        <edge from="702" to="780"/><edge from="779" to="781"/>
        <!-- Count D -->
        <edge from="744" to="790"/><edge from="470" to="791"/>
        <edge from="782" to="793"/><edge from="470" to="794"/>
        <edge from="792" to="796"/><edge from="795" to="797"/>
        <edge from="221" to="799"/><edge from="798" to="800"/>
        <edge from="702" to="802"/><edge from="801" to="803"/>
        <edge from="704" to="805"/><edge from="103" to="806"/>
        <edge from="804" to="808"/><edge from="807" to="809"/>
        <edge from="102" to="811"/><edge from="810" to="812"/>
        <!-- Report bindings -->
        <edge from="102" to="900"/><edge from="103" to="901"/><edge from="813" to="902"/>
        <edge from="106" to="903"/><edge from="109" to="904"/>
        <edge from="648" to="905"/><edge from="744" to="906"/><edge from="782" to="907"/>
      </connections>
    </structure>
  </component>
</mapping>"#
}

#[test]
fn same_source_self_correlated_grouped_and_distinct_counts_lower_and_execute() {
    let dir = TempDir::new("self_correlated_grouped");
    dir.write("source.schema.json", WAREHOUSE_SOURCE_SCHEMA);
    dir.write("working.schema.json", WORKING_SCHEMA);
    dir.write("report.xsd", REPORT_TARGET_XSD);
    let mfd_path = dir.write("warehouse.mfd", self_correlated_warehouse_mfd());

    let imported = import_strict(&mfd_path).expect("self-correlated counts should import cleanly");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(
        engine::validate(&imported.project).is_empty(),
        "{:?}",
        engine::validate(&imported.project)
    );

    let seq_distinct_count = imported
        .project
        .graph
        .nodes
        .values()
        .filter(|node| {
            matches!(
                node,
                Node::SequenceAggregate {
                    function: AggregateOp::CountDistinctText,
                    ..
                }
            )
        })
        .count();
    assert!(
        seq_distinct_count >= 4,
        "expected self-correlated CountDistinctText SequenceAggregates, got {seq_distinct_count}"
    );

    let lowered = codegen::lower(&imported.project).expect("shared lowering should succeed");
    assert!(
        codegen_rust::emit(
            &lowered,
            &codegen_rust::Options {
                package_name: "remaining_counts".into(),
                runtime_dependency: codegen_rust::RuntimeDependency::Path(
                    "../codegen-runtime".into()
                ),
            },
        )
        .is_ok()
    );
    assert!(codegen_csharp::emit(&lowered).is_ok());

    // Batch B1:
    //   Bin 1: slot "10" (2 rows, both lineNo=100 -> 1 distinct group, offset=0, assignedNo=10, distinctLines=1)
    //   Bin 2: slot "10" (1 row, lineNo=100 -> 2nd group for slot "10", offset=1, assignedNo=11, distinctLines=1)
    //          slot "11" (1 row, lineNo=200 -> offset=0, assignedNo=11 -> COLLIDES with Bin 2 slot "10" => sameAssigned=2!)
    //   Valid groups in B1: ONLY Bin 1 slot "10" (sameAssigned=1, distinctLines=1) => ValidGroups = 1!
    // Batch B2:
    //   Bin 1: slot "5" (2 rows, lineNo=1 and lineNo=2 -> distinctLines=2 => invalid!)
    //   Bin 2: slot "9" (1 row, lineNo=7 -> offset=0, assignedNo=9, sameAssigned=1, distinctLines=1 => valid!)
    //   Valid groups in B2: 1!
    let payload = r#"{"batches":[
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
    ]}"#;

    let source = format_json::from_str(payload, &imported.project.source).unwrap();
    let output = engine::run(&imported.project, &source).unwrap();
    let batches = output
        .field("Batch")
        .and_then(Instance::as_repeated)
        .unwrap();
    assert_eq!(batches.len(), 2);

    // Batch B1
    assert_eq!(
        batches[0].field("Code").and_then(Instance::as_scalar),
        Some(&Value::String("B1".into()))
    );
    assert_eq!(
        batches[0]
            .field("ValidGroups")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(1))
    );
    let b1_entries = batches[0]
        .field("Entry")
        .and_then(Instance::as_repeated)
        .unwrap();
    let b1_tuples: Vec<_> = b1_entries
        .iter()
        .map(|entry| {
            (
                entry.field("Sku").and_then(Instance::as_scalar).cloned(),
                entry.field("Offset").and_then(Instance::as_scalar).cloned(),
                entry
                    .field("SameAssigned")
                    .and_then(Instance::as_scalar)
                    .cloned(),
                entry
                    .field("DistinctLines")
                    .and_then(Instance::as_scalar)
                    .cloned(),
            )
        })
        .collect();
    assert_eq!(
        b1_tuples,
        vec![
            (
                Some(Value::String("S1".into())),
                Some(Value::Int(0)),
                Some(Value::Int(1)),
                Some(Value::Int(1))
            ),
            (
                Some(Value::String("S2".into())),
                Some(Value::Int(0)),
                Some(Value::Int(1)),
                Some(Value::Int(1))
            ),
            (
                Some(Value::String("S3".into())),
                Some(Value::Int(1)),
                Some(Value::Int(2)),
                Some(Value::Int(1))
            ),
            (
                Some(Value::String("S4".into())),
                Some(Value::Int(0)),
                Some(Value::Int(2)),
                Some(Value::Int(1))
            ),
        ]
    );

    // Batch B2
    assert_eq!(
        batches[1].field("Code").and_then(Instance::as_scalar),
        Some(&Value::String("B2".into()))
    );
    assert_eq!(
        batches[1]
            .field("ValidGroups")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(1))
    );
    let b2_entries = batches[1]
        .field("Entry")
        .and_then(Instance::as_repeated)
        .unwrap();
    assert_eq!(
        b2_entries[0]
            .field("DistinctLines")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(2))
    );
    assert_eq!(
        b2_entries[2]
            .field("DistinctLines")
            .and_then(Instance::as_scalar),
        Some(&Value::Int(1))
    );

    // Empty batches payload
    let empty_src = format_json::from_str(r#"{"batches":[]}"#, &imported.project.source).unwrap();
    let empty_out = engine::run(&imported.project, &empty_src).unwrap();
    assert!(
        empty_out
            .field("Batch")
            .and_then(Instance::as_repeated)
            .is_none_or(<[Instance]>::is_empty)
    );
}

#[test]
fn cross_document_filtered_count_with_chained_terminal_item_outer_context() {
    let dir = TempDir::new("chained_terminal_outer");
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
        "out.xsd",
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
    let mfd_path = dir.write(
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

        <!-- Terminal-item CurrentGroup (from Groups) -> Terminal-item CurrentDetail (from CurrentGroup.rows) -->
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

        <!-- Cross-document filtered count anchored at CurrentDetail -->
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
            <document schema="out.xsd" outputinstance="out.xml" instanceroot="{}Result"/>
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
    );

    let imported =
        import_strict(&mfd_path).expect("chained terminal-item cross-doc count should import");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(
        engine::validate(&imported.project).is_empty(),
        "{:?}",
        engine::validate(&imported.project)
    );
    assert_eq!(imported.project.extra_sources.len(), 1);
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
    )
    .unwrap();
    let reference = format_json::from_str(
        r#"{"lines":[
          {"batch":"B1","lineText":"10"},
          {"batch":"B1","lineText":"10"},
          {"batch":"B2","lineText":"10"}
        ]}"#,
        &imported.project.extra_sources[0].schema,
    )
    .unwrap();
    let output =
        engine::run_with_sources(&imported.project, &primary, vec![(extra_name, reference)])
            .unwrap();
    let items = output
        .field("Item")
        .and_then(Instance::as_repeated)
        .unwrap();
    let results: Vec<_> = items
        .iter()
        .map(|it| {
            (
                it.field("Sku").and_then(Instance::as_scalar).cloned(),
                it.field("RefMatches")
                    .and_then(Instance::as_scalar)
                    .cloned(),
            )
        })
        .collect();
    assert_eq!(
        results,
        vec![
            (Some(Value::String("S1".into())), Some(Value::Int(2))),
            (Some(Value::String("S2".into())), Some(Value::Int(0))),
            (Some(Value::String("S3".into())), Some(Value::Int(1))),
        ]
    );
}

#[test]
fn non_grouped_same_source_self_correlated_filtered_count_and_pruned_earlier_count() {
    let dir = TempDir::new("non_grouped_self_corr");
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
        "out.xsd",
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
    let mfd_path = dir.write(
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
            <document schema="out.xsd" outputinstance="out.xml" instanceroot="{}Summary"/>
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
    );

    let imported = import_strict(&mfd_path).expect("non-grouped self-correlated count must import");
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(
        engine::validate(&imported.project).is_empty(),
        "{:?}",
        engine::validate(&imported.project)
    );
    assert!(imported.project.graph.nodes.values().any(|node| matches!(
        node,
        Node::SequenceAggregate {
            function: AggregateOp::Count,
            ..
        }
    )));

    let src = format_json::from_str(
        r#"{"rows":[{"kind":"A","rank":10},{"kind":"B","rank":5},{"kind":"A","rank":20},{"kind":"A","rank":15}]}"#,
        &imported.project.source,
    )
    .unwrap();
    let out = engine::run(&imported.project, &src).unwrap();
    let rows = out.field("Row").and_then(Instance::as_repeated).unwrap();
    let got: Vec<_> = rows
        .iter()
        .map(|row| {
            row.field("EarlierSameKind")
                .and_then(Instance::as_scalar)
                .cloned()
        })
        .collect();
    assert_eq!(
        got,
        vec![
            Some(Value::Int(0)),
            Some(Value::Int(0)),
            Some(Value::Int(2)),
            Some(Value::Int(1)),
        ]
    );

    // Proved earlier Count whose only consumer is an unconnected/dead function
    // (pruned by `prune_unreachable_nodes`) must not fail `CountProofTable::audit`.
    let pruned_mfd = dir.write(
        "pruned_earlier.mfd",
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Src" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" outkey="100">
                <entry name="rows" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="102">
                  <entry name="kind" type="json-property"><entry name="string" outkey="103"/></entry>
                </entry></entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="rows.schema.json" inputinstance="rows.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="12" kind="2"><targets><datapoint pos="0" key="120"/></targets><data><constant value="A" datatype="string"/></data></component>
        <component name="equal" library="core" uid="13" kind="5"><sources><datapoint pos="0" key="130"/><datapoint pos="1" key="131"/></sources><targets><datapoint pos="0" key="132"/></targets></component>
        <component name="filter" library="core" uid="14" kind="3"><sources><datapoint pos="0" key="140"/><datapoint pos="1" key="141"/></sources><targets><datapoint pos="0" key="142"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="15" kind="5"><sources><datapoint pos="0" key="150"/><datapoint pos="1" key="151"/></sources><targets><datapoint pos="0" key="152"/></targets></component>
        <!-- Consumes count output 152 so negative routing marks count as connected, but not wired to any target -->
        <component name="equal" library="core" uid="16" kind="5"><sources><datapoint pos="0" key="160"/><datapoint pos="1" key="161"/></sources><targets><datapoint pos="0" key="162"/></targets></component>
        <component name="constant" library="core" uid="17" kind="2"><targets><datapoint pos="0" key="170"/></targets><data><constant value="1" datatype="integer"/></data></component>
        <component name="Out" library="xml" uid="30" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Summary">
              <entry name="Row" inpkey="300">
                <entry name="Kind" inpkey="301"/>
                <entry name="EarlierSameKind" inpkey="302"/>
              </entry>
            </entry></entry></entry></root>
            <document schema="out.xsd" outputinstance="out.xml" instanceroot="{}Summary"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="103" to="130"/><edge from="120" to="131"/>
        <edge from="102" to="140"/><edge from="132" to="141"/>
        <edge from="100" to="150"/><edge from="142" to="151"/>
        <edge from="152" to="160"/><edge from="170" to="161"/>
        <edge from="102" to="300"/><edge from="103" to="301"/><edge from="170" to="302"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    let pruned_imported = import_strict(&pruned_mfd)
        .expect("proved earlier Count whose consumer is pruned must still audit cleanly");
    assert!(
        pruned_imported.warnings.is_empty(),
        "{:?}",
        pruned_imported.warnings
    );
}

#[test]
fn negative_refusal_controls_for_self_correlated_counts() {
    let dir = TempDir::new("self_corr_refusals");
    dir.write("source.schema.json", WAREHOUSE_SOURCE_SCHEMA);
    dir.write("working.schema.json", WORKING_SCHEMA);
    dir.write("report.xsd", REPORT_TARGET_XSD);

    // 1. Non-group-invariant predicate field (`firstSku` instead of `slot`) inside
    //    self-correlated grouped Count MUST REFUSE.
    let non_inv = self_correlated_warehouse_mfd().replace(
        r#"<edge from="606" to="625"/>"#,
        r#"<edge from="610" to="625"/>"#,
    );
    let non_inv_path = dir.write("non-inv-self-corr.mfd", &non_inv);
    assert!(
        import_strict(&non_inv_path).is_err(),
        "non-group-invariant predicate on self-correlated grouped Count must refuse"
    );

    // 2. Same component on BOTH p0 (`602`) and filter.nodes (`643`) without a
    //    disjoint copy variable MUST REFUSE.
    let same_var = self_correlated_warehouse_mfd().replace(
        r#"<edge from="622" to="643"/>"#,
        r#"<edge from="602" to="643"/>"#,
    );
    let same_var_path = dir.write("same-var-self-corr.mfd", &same_var);
    assert!(
        import_strict(&same_var_path).is_err(),
        "same variable on both p0 and filter.nodes must refuse as ambiguous"
    );

    // 3. Shadowed collection (`rows` containing a nested child also named `rows`)
    //    on same-source self-correlated Count MUST REFUSE.
    dir.write(
        "shadowed.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "rows": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "kind": { "type": "string" },
          "rows": { "type": "string" }
        },
        "required": ["kind"]
      }
    }
  },
  "required": ["rows"]
}"#,
    );
    dir.write(
        "shadowed_out.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Summary">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Row" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Count" type="xs:integer"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    let shadowed_path = dir.write(
        "shadowed.mfd",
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
                </entry></entry></entry></entry>
              </entry></entry></entry></entry>
            </root>
            <json schema="shadowed.schema.json" inputinstance="shadowed.json"/>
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
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="rows" type="json-property"/><entry name="array"/></root></parameter>
            <json schema="shadowed.schema.json"/>
          </data>
        </component>
        <component name="equal" library="core" uid="21" kind="5"><sources><datapoint pos="0" key="210"/><datapoint pos="1" key="211"/></sources><targets><datapoint pos="0" key="212"/></targets></component>
        <component name="filter" library="core" uid="24" kind="3"><sources><datapoint pos="0" key="219"/><datapoint pos="1" key="220"/></sources><targets><datapoint pos="0" key="221"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="25" kind="5"><sources><datapoint pos="0" key="222"/><datapoint pos="1" key="223"/></sources><targets><datapoint pos="0" key="224"/></targets></component>
        <component name="Out" library="xml" uid="30" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Summary">
              <entry name="Row" inpkey="300">
                <entry name="Count" inpkey="301"/>
              </entry>
            </entry></entry></entry></root>
            <document schema="shadowed_out.xsd" outputinstance="out.xml" instanceroot="{}Summary"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="101" to="200"/><edge from="102" to="201"/><edge from="103" to="203"/>
        <edge from="204" to="210"/><edge from="103" to="211"/>
        <edge from="202" to="219"/><edge from="212" to="220"/>
        <edge from="102" to="222"/><edge from="221" to="223"/>
        <edge from="102" to="300"/><edge from="224" to="301"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    assert!(
        import_strict(&shadowed_path).is_err(),
        "shadowed same-source collection self-correlation must refuse"
    );

    // 4. Self-correlated Count bound at document root outside its repeating outer
    //    frame MUST REFUSE (no unanchored cached SequenceAggregate leakage).
    dir.write(
        "root_only.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Total" type="xs:integer"/>
</xs:schema>"#,
    );
    let root_bound_path = dir.write(
        "root_bound.mfd",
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
        <component name="filter" library="core" uid="24" kind="3"><sources><datapoint pos="0" key="219"/><datapoint pos="1" key="220"/></sources><targets><datapoint pos="0" key="221"/><datapoint pos="1"/></targets></component>
        <component name="count" library="core" uid="25" kind="5"><sources><datapoint pos="0" key="222"/><datapoint pos="1" key="223"/></sources><targets><datapoint pos="0" key="224"/></targets></component>
        <component name="Out" library="xml" uid="30" kind="14">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Total" inpkey="300"/></entry></entry></root>
            <document schema="root_only.xsd" outputinstance="out.xml" instanceroot="{}Total"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="101" to="200"/><edge from="102" to="201"/><edge from="103" to="203"/>
        <edge from="204" to="210"/><edge from="103" to="211"/>
        <edge from="202" to="219"/><edge from="212" to="220"/>
        <edge from="102" to="222"/><edge from="221" to="223"/>
        <edge from="224" to="300"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    );
    dir.write(
        "rows.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "rows": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": { "kind": { "type": "string" } },
        "required": ["kind"]
      }
    }
  },
  "required": ["rows"]
}"#,
    );
    assert!(
        import_strict(&root_bound_path).is_err(),
        "self-correlated Count bound outside its outer repeating frame must refuse"
    );
}
