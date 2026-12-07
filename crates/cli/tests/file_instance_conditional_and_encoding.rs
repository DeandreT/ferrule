use std::cell::RefCell;
use std::error::Error;
use std::path::Path;
use std::process::Command;

use document_source::{PrimarySourceHost, SourceData};
use ir::Value;
use mapping::PrimaryFileSelection;
use serde_json::{Value as JsonValue, json};
use test_support::TempDir;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const X12_ASCII_WIRE: &str = "ISA*00*          *00*          *ZZ*SENDER         *ZZ*RECEIVER       *261207*1430*^*00501*000000001*0*T*:~GS*SH*SENDER*RECEIVER*20261207*1430*1*X*005010~ST*701*0001~W05*PARCEL-701*3~SE*3*0001~GE*1*1~IEA*1*000000001~";
const EXPECTED_REPORT_JSON: &str = "{\n  \"parcelCode\": \"PARCEL-701\"\n}\n";

fn write_synthetic_schemas(root: &Path) -> TestResult {
    let data = |prefix: &str, count| {
        (1..=count)
            .map(|index| format!(r#"<Data name="{prefix}{index:02}" type="string"/>"#))
            .collect::<String>()
    };
    std::fs::write(
        root.join("Envelope.Config"),
        format!(
            r#"<Config><Format standard="X12"/><Group name="Envelope">
  <Group name="Interchange" maxOccurs="unbounded">
    <Segment name="ISA" minOccurs="0">{isa}<Condition path="ISA12" value="00501"/></Segment>
    <Group name="Group" maxOccurs="unbounded">
      <Segment name="GS" minOccurs="0">{gs}<Condition path="GS08" value="005010"/></Segment>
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
    )?;
    std::fs::write(
        root.join("X12.Segment"),
        r#"<Config><Format standard="X12"/><Elements>
  <Data name="F143" type="string"/>
  <Data name="F329" type="string"/>
  <Data name="F285" type="string"/>
  <Data name="F380" type="integer"/>
  <Data name="F97" type="integer"/>
  <Segment name="ST"><Data ref="F143"/><Data ref="F329"/></Segment>
  <Segment name="W05"><Data ref="F285"/><Data ref="F380"/></Segment>
  <Segment name="SE"><Data ref="F97"/><Data ref="F329"/></Segment>
</Elements></Config>"#,
    )?;
    std::fs::write(
        root.join("701.Config"),
        r#"<Config><Format standard="X12"/><Include href="X12.Segment"/><Message><MessageType>701</MessageType>
  <Group name="Message_701" maxOccurs="unbounded">
    <Segment ref="ST"><Condition path="F143" value="701"/></Segment>
    <Segment ref="W05"/>
    <Segment ref="SE"/>
  </Group>
</Message></Config>"#,
    )?;
    std::fs::write(
        root.join("config.schema.json"),
        serde_json::to_string(&json!({
            "type": "object",
            "properties": {
                "inputFile": { "type": "string" },
                "catalogFile": { "type": "string" },
                "outDir": { "type": "string" }
            },
            "required": ["inputFile", "catalogFile", "outDir"],
            "additionalProperties": false
        }))?,
    )?;
    std::fs::write(
        root.join("dispatch.schema.json"),
        serde_json::to_string(&json!({
            "type": "object",
            "properties": {
                "status": { "type": "string" },
                "dispatches": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "code": { "type": "string" },
                            "fallbackTag": { "type": "string" },
                            "units": { "type": "integer" }
                        },
                        "required": ["code", "fallbackTag", "units"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["status", "dispatches"],
            "additionalProperties": false
        }))?,
    )?;
    std::fs::write(
        root.join("catalog.schema.json"),
        serde_json::to_string(&json!({
            "type": "object",
            "properties": {
                "entries": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "code": { "type": "string" },
                            "label": { "type": "string" },
                            "routeTag": { "type": "string" }
                        },
                        "required": ["code", "label", "routeTag"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["entries"],
            "additionalProperties": false
        }))?,
    )?;
    std::fs::write(
        root.join("report.schema.json"),
        serde_json::to_string(&json!({
            "type": "object",
            "properties": {
                "parcelCode": { "type": "string" }
            },
            "required": ["parcelCode"],
            "additionalProperties": false
        }))?,
    )?;
    std::fs::write(
        root.join("materialized.xsd"),
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="MatRoot">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Dispatch" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Code" type="xs:string"/>
              <xs:element name="FallbackTag" type="xs:string"/>
              <xs:element name="Units" type="xs:integer"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    )?;
    std::fs::write(
        root.join("route.xsd"),
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="RouteEnvelope">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Filename" type="xs:string" minOccurs="0"/>
        <xs:element name="SelectedTag" type="xs:string" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    )?;
    Ok(())
}

fn conditional_multi_source_json_to_edi_mfd() -> String {
    r#"<mapping version="26"><component name="defaultmap" uid="1"><structure><children>
  <component name="RunConfig" library="core" kind="6" uid="10">
    <targets><datapoint pos="0" key="1"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="RunConfig"/></data>
  </component>
  <component name="ConfigParser" library="json" kind="31" uid="11">
    <properties XSLTTargetEncoding="UTF-8"/>
    <data>
      <root><header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="FileInstance" ns="1" inpkey="10" expanded="1">
          <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
            <entry name="root" expanded="1"><entry name="object" expanded="1">
              <entry name="inputFile" type="json-property" expanded="1"><entry name="string" outkey="11"/></entry>
              <entry name="catalogFile" type="json-property" expanded="1"><entry name="string" outkey="12"/></entry>
              <entry name="outDir" type="json-property" expanded="1"><entry name="string" outkey="13"/></entry>
            </entry></entry>
          </entry>
        </entry>
      </root>
      <parameter usageKind="stringparse"/>
      <json schema="config.schema.json"/>
    </data>
  </component>
  <component name="const-true" library="core" kind="2" uid="20">
    <targets><datapoint pos="0" key="20"/></targets>
    <data><constant value="true" datatype="boolean"/></data>
  </component>
  <component name="const-ok" library="core" kind="2" uid="21">
    <targets><datapoint pos="0" key="21"/></targets>
    <data><constant value="OK" datatype="string"/></data>
  </component>
  <component name="const-one" library="core" kind="2" uid="22">
    <targets><datapoint pos="0" key="22"/></targets>
    <data><constant value="1" datatype="decimal"/></data>
  </component>
  <component name="const-empty" library="core" kind="2" uid="23">
    <targets><datapoint pos="0" key="23"/></targets>
    <data><constant value="" datatype="string"/></data>
  </component>
  <component name="const-prefix" library="core" kind="2" uid="24">
    <targets><datapoint pos="0" key="24"/></targets>
    <data><constant value="DISPATCH_" datatype="string"/></data>
  </component>
  <component name="const-sep" library="core" kind="2" uid="25">
    <targets><datapoint pos="0" key="25"/></targets>
    <data><constant value="_" datatype="string"/></data>
  </component>
  <component name="const-ext" library="core" kind="2" uid="26">
    <targets><datapoint pos="0" key="26"/></targets>
    <data><constant value=".edi" datatype="string"/></data>
  </component>
  <component name="const-pic" library="core" kind="2" uid="27">
    <targets><datapoint pos="0" key="27"/></targets>
    <data><constant value="[Y,4-4][M,2-2][D,2-2]" datatype="string"/></data>
  </component>
  <component name="const-st" library="core" kind="2" uid="28">
    <targets><datapoint pos="0" key="28"/></targets>
    <data><constant value="701" datatype="string"/></data>
  </component>
  <component name="const-err-src" library="core" kind="2" uid="29">
    <targets><datapoint pos="0" key="29"/></targets>
    <data><constant value="dispatch status must be OK" datatype="string"/></data>
  </component>
  <component name="const-err-tgt" library="core" kind="2" uid="30">
    <targets><datapoint pos="0" key="30"/></targets>
    <data><constant value="target guard failed" datatype="string"/></data>
  </component>
  <component name="const-err-match" library="core" kind="2" uid="31">
    <targets><datapoint pos="0" key="31"/></targets>
    <data><constant value="lookup guard failed" datatype="string"/></data>
  </component>
  <component name="ValidatedDispatch" library="json" kind="31" uid="100">
    <properties XSLTTargetEncoding="UTF-8" DynamicFilenames="1"/>
    <data>
      <root><header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="FileInstance" ns="1" inpkey="100" expanded="1">
          <file role="inputinstance" name="preview-dispatch.json"/>
          <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
            <entry name="root" expanded="1"><entry name="object" expanded="1">
              <entry name="status" type="json-property" expanded="1"><entry name="string" outkey="105"/></entry>
              <entry name="dispatches" type="json-property" expanded="1"><entry name="array" expanded="1"><entry name="item" type="json-item" expanded="1">
                <entry name="object" outkey="101" expanded="1">
                  <entry name="code" type="json-property" expanded="1"><entry name="string" outkey="102"/></entry>
                  <entry name="fallbackTag" type="json-property" expanded="1"><entry name="string" outkey="103"/></entry>
                  <entry name="units" type="json-property" expanded="1"><entry name="number" outkey="104"/></entry>
                </entry>
              </entry></entry></entry>
            </entry></entry>
          </entry>
        </entry>
      </root>
      <json schema="dispatch.schema.json"/>
      <comment><text>Validated dispatch input</text></comment>
    </data>
  </component>
  <component name="RawDispatch" library="json" kind="31" uid="110">
    <properties XSLTTargetEncoding="UTF-8" DynamicFilenames="1"/>
    <data>
      <root><header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="FileInstance" ns="1" inpkey="110" expanded="1">
          <file role="inputinstance" name="preview-dispatch.json"/>
          <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
            <entry name="root" expanded="1"><entry name="object" expanded="1">
              <entry name="status" type="json-property" expanded="1"><entry name="string" outkey="111"/></entry>
            </entry></entry>
          </entry>
        </entry>
      </root>
      <json schema="dispatch.schema.json"/>
      <comment><text>Raw dispatch source</text></comment>
    </data>
  </component>
  <component name="CatalogRef" library="json" kind="31" uid="120">
    <properties XSLTTargetEncoding="UTF-8" DynamicFilenames="1"/>
    <data>
      <root><header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="FileInstance" ns="1" inpkey="120" expanded="1">
          <file role="inputinstance" name="preview-catalog.json"/>
          <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
            <entry name="root" expanded="1"><entry name="object" expanded="1">
              <entry name="entries" type="json-property" expanded="1"><entry name="array" expanded="1"><entry name="item" type="json-item" expanded="1">
                <entry name="object" outkey="121" expanded="1">
                  <entry name="code" type="json-property" expanded="1"><entry name="string" outkey="122"/></entry>
                  <entry name="label" type="json-property" expanded="1"><entry name="string" outkey="123"/></entry>
                  <entry name="routeTag" type="json-property" expanded="1"><entry name="string" outkey="124"/></entry>
                </entry>
              </entry></entry></entry>
            </entry></entry>
          </entry>
        </entry>
      </root>
      <json schema="catalog.schema.json"/>
      <comment><text>Catalog reference source</text></comment>
    </data>
  </component>
  <component name="AuditCatalogRef" library="json" kind="31" uid="130">
    <properties XSLTTargetEncoding="UTF-8" DynamicFilenames="1"/>
    <data>
      <root><header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="FileInstance" ns="1" inpkey="130" expanded="1">
          <file role="inputinstance" name="preview-catalog.json"/>
          <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
            <entry name="root" expanded="1"><entry name="object" expanded="1">
              <entry name="entries" type="json-property" expanded="1"><entry name="array" expanded="1"><entry name="item" type="json-item" expanded="1">
                <entry name="object" outkey="131" expanded="1">
                  <entry name="code" type="json-property" expanded="1"><entry name="string" outkey="132"/></entry>
                </entry>
              </entry></entry></entry>
            </entry></entry>
          </entry>
        </entry>
      </root>
      <json schema="catalog.schema.json"/>
      <comment><text>Audit catalog reference</text></comment>
    </data>
  </component>
  <component name="equal" library="core" kind="5" uid="200">
    <sources><datapoint pos="0" key="200"/><datapoint pos="1" key="201"/></sources>
    <targets><datapoint pos="0" key="202"/></targets>
  </component>
  <component name="filter" library="core" kind="3" uid="203">
    <sources><datapoint pos="0" key="203"/><datapoint pos="1" key="204"/></sources>
    <targets><datapoint pos="0" key="205"/><datapoint pos="1" key="206"/></targets>
  </component>
  <component name="exception" library="core" kind="18" uid="207">
    <sources><datapoint pos="0" key="207"/><datapoint pos="1" key="208"/></sources>
    <data><comment><text>Status guard</text></comment><exception/></data>
  </component>
  <component name="if-else" library="core" kind="4" uid="209">
    <sources><datapoint pos="0" key="209"/><datapoint pos="1" key="210"/><datapoint pos="2" key="211"/></sources>
    <targets><datapoint pos="0" key="212"/></targets>
  </component>
  <component name="MaterializedDispatch" library="xml" kind="14" uid="300">
    <properties XSLTTargetEncoding="UTF-8"/>
    <data>
      <root><header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="compute-when" ns="1"><setting value="once"/></entry>
        <entry name="document" ns="1" expanded="1">
          <entry name="MatRoot" expanded="1">
            <entry name="Dispatch" inpkey="300" outkey="301" expanded="1">
              <entry name="Code" inpkey="302" outkey="303"/>
              <entry name="FallbackTag" inpkey="304" outkey="305"/>
              <entry name="Units" inpkey="306" outkey="307"/>
            </entry>
          </entry>
        </entry>
      </root>
      <document schema="materialized.xsd" instanceroot="{}MatRoot"/>
      <parameter usageKind="variable"><root><entry name="MatRoot"/></root></parameter>
    </data>
  </component>
  <component name="equal" library="core" kind="5" uid="400">
    <sources><datapoint pos="0" key="400"/><datapoint pos="1" key="401"/></sources>
    <targets><datapoint pos="0" key="402"/></targets>
  </component>
  <component name="filter" library="core" kind="3" uid="403">
    <sources><datapoint pos="0" key="403"/><datapoint pos="1" key="404"/></sources>
    <targets><datapoint pos="0" key="405"/><datapoint pos="1" key="406"/></targets>
  </component>
  <component name="first-items" library="core" kind="5" uid="407">
    <sources><datapoint pos="0" key="407"/><datapoint pos="1" key="408"/></sources>
    <targets><datapoint pos="0" key="409"/></targets>
  </component>
  <component name="filter" library="core" kind="3" uid="410">
    <sources><datapoint pos="0" key="410"/><datapoint pos="1" key="411"/></sources>
    <targets><datapoint pos="0" key="412"/><datapoint pos="1" key="413"/></targets>
  </component>
  <component name="exception" library="core" kind="18" uid="414">
    <sources><datapoint pos="0" key="414"/><datapoint pos="1" key="415"/></sources>
    <data><exception/></data>
  </component>
  <component name="filter" library="core" kind="3" uid="416">
    <sources><datapoint pos="0" key="416"/><datapoint pos="1" key="417"/></sources>
    <targets><datapoint pos="0" key="418"/><datapoint pos="1"/></targets>
  </component>
  <component name="MatchedItem" library="json" kind="31" uid="420">
    <properties XSLTTargetEncoding="UTF-8"/>
    <data>
      <root><header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
          <entry name="object" inpkey="420" expanded="1">
            <entry name="code" type="json-property" expanded="1"><entry name="string" inpkey="421"/></entry>
            <entry name="label" type="json-property" expanded="1"><entry name="string" inpkey="422" outkey="423"/></entry>
            <entry name="routeTag" type="json-property" expanded="1"><entry name="string" inpkey="424" outkey="425"/></entry>
          </entry>
        </entry>
      </root>
      <parameter usageKind="variable"><root><entry name="root"/><entry name="object"/><entry name="entries" type="json-property"/><entry name="array"/><entry name="item" type="json-item"/><entry name="object"/></root></parameter>
      <json schema="catalog.schema.json"/>
    </data>
  </component>
  <component name="substitute-missing" library="core" kind="5" uid="500">
    <sources><datapoint pos="0" key="500"/><datapoint pos="1" key="501"/></sources>
    <targets><datapoint pos="0" key="502"/></targets>
  </component>
  <component name="not-equal" library="core" kind="5" uid="503">
    <sources><datapoint pos="0" key="503"/><datapoint pos="1" key="504"/></sources>
    <targets><datapoint pos="0" key="505"/></targets>
  </component>
  <component name="substitute-missing" library="core" kind="5" uid="506">
    <sources><datapoint pos="0" key="506"/><datapoint pos="1" key="507"/></sources>
    <targets><datapoint pos="0" key="508"/></targets>
  </component>
  <component name="if-else" library="core" kind="4" uid="509">
    <sources><datapoint pos="0" key="509"/><datapoint pos="1" key="510"/><datapoint pos="2" key="511"/></sources>
    <targets><datapoint pos="0" key="512"/></targets>
  </component>
  <component name="filter" library="core" kind="3" uid="520">
    <sources><datapoint pos="0" key="520"/><datapoint pos="1" key="521"/></sources>
    <targets><datapoint pos="0" key="522"/><datapoint pos="1" key="523"/></targets>
  </component>
  <component name="exception" library="core" kind="18" uid="524">
    <sources><datapoint pos="0" key="524"/><datapoint pos="1" key="525"/></sources>
    <data><exception/></data>
  </component>
  <component name="filter" library="core" kind="3" uid="526">
    <sources><datapoint pos="0" key="526"/><datapoint pos="1" key="527"/></sources>
    <targets><datapoint pos="0" key="528"/><datapoint pos="1"/></targets>
  </component>
  <component name="now" library="lang" kind="5" uid="540">
    <sources/>
    <targets><datapoint pos="0" key="540"/></targets>
  </component>
  <component name="format-dateTime" library="core" kind="5" uid="541">
    <sources><datapoint pos="0" key="541"/><datapoint pos="1" key="542"/><datapoint pos="2" key="543"/></sources>
    <targets><datapoint pos="0" key="544"/></targets>
  </component>
  <component name="concat" library="core" kind="5" growable="1" growablebasename="value" uid="550">
    <sources>
      <datapoint pos="0" key="550"/><datapoint pos="1" key="551"/><datapoint pos="2" key="552"/>
      <datapoint pos="3" key="553"/><datapoint pos="4" key="554"/><datapoint pos="5" key="555"/>
    </sources>
    <targets><datapoint pos="0" key="556"/></targets>
  </component>
  <component name="RouteEnvelope" library="xml" kind="14" uid="600">
    <properties XSLTTargetEncoding="UTF-8"/>
    <data>
      <root><header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="compute-when" ns="1" inpkey="600"/>
        <entry name="document" ns="1" expanded="1">
          <entry name="RouteEnvelope" inpkey="601" outkey="602" expanded="1">
            <entry name="Filename" inpkey="603" outkey="604"/>
            <entry name="SelectedTag" inpkey="605" outkey="606"/>
          </entry>
        </entry>
      </root>
      <document schema="route.xsd" instanceroot="{}RouteEnvelope"/>
      <parameter usageKind="variable"><root><entry name="RouteEnvelope"/></root></parameter>
      <comment><text>Per-dispatch filename route</text></comment>
    </data>
  </component>
  <component name="filter" library="core" kind="3" uid="650">
    <sources><datapoint pos="0" key="650"/><datapoint pos="1" key="651"/></sources>
    <targets><datapoint pos="0" key="652"/><datapoint pos="1" key="653"/></targets>
  </component>
  <component name="exception" library="core" kind="18" uid="654">
    <sources><datapoint pos="0" key="654"/><datapoint pos="1" key="655"/></sources>
    <data><exception/></data>
  </component>
  <component name="filter" library="core" kind="3" uid="656">
    <sources><datapoint pos="0" key="656"/><datapoint pos="1" key="657"/></sources>
    <targets><datapoint pos="0" key="658"/><datapoint pos="1"/></targets>
  </component>
  <component name="OutboundEdi" library="text" kind="16" uid="700">
    <properties XSLTDefaultOutput="1" DynamicFilenames="1"/>
    <data>
      <root><header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="FileInstance" ns="1" inpkey="700" expanded="1">
          <entry name="document" ns="1" expanded="1">
            <entry name="Envelope" expanded="1">
              <entry name="Interchange" expanded="1">
                <entry name="ISA"><entry name="ISA06" inpkey="701"/></entry>
                <entry name="Group" expanded="1">
                  <entry name="Message_701" inpkey="702" expanded="1">
                    <entry name="ST"><entry name="F143" inpkey="703"/><entry name="F329" inpkey="704"/></entry>
                    <entry name="W05"><entry name="F285" inpkey="705"/><entry name="F380" inpkey="706"/></entry>
                  </entry>
                </entry>
              </entry>
            </entry>
          </entry>
        </entry>
      </root>
      <text type="edi" encoding="1000" byteorder="1" byteordermark="0" kind="EDIX12" config="Envelope.Config" lineend="1">
        <settings unpackedformat="false" autocompletedata="true" terminatewithlinefeed="true" interchangecontrolversionnumber="00501" requestacknowledgement="true" lineend="1">
          <separators dataelement="*" component=":" segment="~"/>
          <validation><case kind="undefined" action="stop"/></validation>
        </settings>
        <messages><message type="701"/></messages>
      </text>
      <comment><text>Outbound X12 document</text></comment>
    </data>
  </component>
</children></structure><connections>
  <edge from="1" to="10"/>
  <edge from="11" to="110"/>
  <edge from="12" to="120"/>
  <edge from="12" to="130"/>
  <edge from="105" to="200"/>
  <edge from="21" to="201"/>
  <edge from="20" to="203"/>
  <edge from="202" to="204"/>
  <edge from="206" to="207"/>
  <edge from="29" to="208"/>
  <edge from="205" to="209"/>
  <edge from="11" to="210"/>
  <edge from="212" to="100"/>
  <edge from="101" to="300"/>
  <edge from="102" to="302"/>
  <edge from="103" to="304"/>
  <edge from="104" to="306"/>
  <edge from="122" to="400"/>
  <edge from="303" to="401"/>
  <edge from="121" to="403"/>
  <edge from="402" to="404"/>
  <edge from="405" to="407"/>
  <edge from="22" to="408"/>
  <edge from="20" to="410"/>
  <edge from="202" to="411"/>
  <edge from="413" to="414"/>
  <edge from="31" to="415"/>
  <edge from="409" to="416"/>
  <edge from="412" to="417"/>
  <edge from="418" to="420"/>
  <edge from="122" to="421"/>
  <edge from="123" to="422"/>
  <edge from="124" to="424"/>
  <edge from="423" to="500"/>
  <edge from="23" to="501"/>
  <edge from="502" to="503"/>
  <edge from="23" to="504"/>
  <edge from="425" to="506"/>
  <edge from="23" to="507"/>
  <edge from="505" to="509"/>
  <edge from="508" to="510"/>
  <edge from="305" to="511"/>
  <edge from="20" to="520"/>
  <edge from="202" to="521"/>
  <edge from="523" to="524"/>
  <edge from="30" to="525"/>
  <edge from="512" to="526"/>
  <edge from="522" to="527"/>
  <edge from="540" to="541"/>
  <edge from="27" to="542"/>
  <edge from="13" to="550"/>
  <edge from="24" to="551"/>
  <edge from="528" to="552"/>
  <edge from="25" to="553"/>
  <edge from="544" to="554"/>
  <edge from="26" to="555"/>
  <edge from="301" to="600"/>
  <edge from="301" to="601"/>
  <edge from="556" to="603"/>
  <edge from="305" to="605"/>
  <edge from="20" to="650"/>
  <edge from="202" to="651"/>
  <edge from="653" to="654"/>
  <edge from="30" to="655"/>
  <edge from="604" to="656"/>
  <edge from="652" to="657"/>
  <edge from="658" to="700"/>
  <edge from="111" to="701"/>
  <edge from="301" to="702"/>
  <edge from="28" to="703"/>
  <edge from="303" to="704"/>
  <edge from="606" to="705"/>
  <edge from="307" to="706"/>
</connections></component></mapping>"#.to_string()
}

fn direct_if_else_source_mfd() -> String {
    r#"<mapping version="26"><component name="defaultmap" uid="1"><structure><children>
  <component name="Mode" library="core" kind="6" uid="1">
    <targets><datapoint pos="0" key="1"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="Mode"/></data>
  </component>
  <component name="ProdPath" library="core" kind="6" uid="2">
    <targets><datapoint pos="0" key="2"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="ProdPath"/></data>
  </component>
  <component name="StagePath" library="core" kind="6" uid="3">
    <targets><datapoint pos="0" key="3"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="StagePath"/></data>
  </component>
  <component name="OutPath" library="core" kind="6" uid="4">
    <targets><datapoint pos="0" key="4"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="OutPath"/></data>
  </component>
  <component name="const-prod" library="core" kind="2" uid="5">
    <targets><datapoint pos="0" key="5"/></targets>
    <data><constant value="prod" datatype="string"/></data>
  </component>
  <component name="equal" library="core" kind="5" uid="6">
    <sources><datapoint pos="0" key="6"/><datapoint pos="1" key="7"/></sources>
    <targets><datapoint pos="0" key="8"/></targets>
  </component>
  <component name="if-else" library="core" kind="4" uid="7">
    <sources><datapoint pos="0" key="9"/><datapoint pos="1" key="10"/><datapoint pos="2" key="11"/></sources>
    <targets><datapoint pos="0" key="12"/></targets>
  </component>
  <component name="src" library="json" kind="31" uid="8">
    <properties DynamicFilenames="1"/>
    <data>
      <root><entry name="FileInstance" inpkey="20"><file role="inputinstance" name="preview.json"/><entry name="document"><entry name="root"><entry name="object"><entry name="status" type="json-property"><entry name="string" outkey="21"/></entry></entry></entry></entry></entry></root>
      <json schema="dispatch.schema.json"/>
    </data>
  </component>
  <component name="dst" library="json" kind="31" uid="9">
    <properties XSLTDefaultOutput="1" XSLTTargetEncoding="UTF-8" DynamicFilenames="1"/>
    <data>
      <root><entry name="FileInstance" inpkey="30"><file role="outputinstance" name="preview-out.json"/><entry name="document" casttotargettypemode="cast-in-subtree"><entry name="root"><entry name="object"><entry name="parcelCode" type="json-property"><entry name="string" inpkey="31"/></entry></entry></entry></entry></entry></root>
      <json schema="report.schema.json"/>
    </data>
  </component>
</children></structure><connections>
  <edge from="1" to="6"/>
  <edge from="5" to="7"/>
  <edge from="8" to="9"/>
  <edge from="2" to="10"/>
  <edge from="3" to="11"/>
  <edge from="12" to="20"/>
  <edge from="4" to="30"/>
  <edge from="21" to="31"/>
</connections></component></mapping>"#.to_string()
}

fn x12_filename_document_mfd(config: &str, text_attrs: &str, text_children: &str) -> String {
    let body = if config == "Envelope.Config" {
        r#"<entry name="Envelope"><entry name="Interchange"><entry name="Group"><entry name="Message_701"><entry name="W05"><entry name="F285" outkey="111"/></entry></entry></entry></entry></entry>"#
    } else {
        r#"<entry name="Message_701"><entry name="W05"><entry name="F285" outkey="111"/></entry></entry>"#
    };
    format!(
        r#"<mapping version="26"><component name="defaultmap" uid="1"><structure><children>
  <component name="source-path" library="core" kind="6" uid="2">
    <sources><datapoint/></sources>
    <targets><datapoint pos="0" key="101"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="SourcePath"/></data>
  </component>
  <component name="target-path" library="core" kind="6" uid="3">
    <sources><datapoint/></sources>
    <targets><datapoint pos="0" key="102"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="TargetPath"/></data>
  </component>
  <component name="packets" library="text" kind="16" uid="4">
    <properties DynamicFilenames="1"/>
    <data>
      <root><entry name="FileInstance" inpkey="110"><file role="inputinstance" name="unused.edi"/><entry name="document">{body}</entry></entry></root>
      <text type="edi" kind="EDIX12" config="{config}"{text_attrs} inputinstance="unused.edi">{text_children}</text>
    </data>
  </component>
  <component name="report" library="json" kind="31" uid="5">
    <properties XSLTDefaultOutput="1" XSLTTargetEncoding="UTF-8" DynamicFilenames="1"/>
    <data>
      <root><entry name="FileInstance" inpkey="120"><file role="outputinstance" name="unused.json"/><entry name="document" casttotargettypemode="cast-in-subtree"><entry name="root"><entry name="object"><entry name="parcelCode" type="json-property"><entry name="string" inpkey="121"/></entry></entry></entry></entry></entry></root>
      <json schema="report.schema.json" outputinstance="unused.json"/>
    </data>
  </component>
</children></structure><connections>
  <edge from="101" to="110"/>
  <edge from="102" to="120"/>
  <edge from="111" to="121"/>
</connections></component></mapping>"#
    )
}

struct BytesHost {
    bytes: Vec<u8>,
    calls: RefCell<Vec<String>>,
}

impl BytesHost {
    fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            bytes: bytes.into(),
            calls: RefCell::new(Vec::new()),
        }
    }
}

impl PrimarySourceHost for BytesHost {
    type Error = std::io::Error;
    fn select(&self, name: &str, selection: PrimaryFileSelection) -> std::io::Result<Vec<String>> {
        assert_eq!(selection, PrimaryFileSelection::Direct);
        self.calls.borrow_mut().push(format!("select:{name}"));
        Ok(vec![name.to_string()])
    }
    fn load(&self, name: &str) -> std::io::Result<SourceData> {
        self.calls.borrow_mut().push(format!("load:{name}"));
        Ok(SourceData {
            bytes: self.bytes.clone(),
            resolved_path: None,
        })
    }
}

#[test]
fn conditional_and_x12_encoding_cli_import_validate_and_diagnostics() -> TestResult {
    let dir = TempDir::new("cli-file-instance-cond-enc")?;
    write_synthetic_schemas(dir.path())?;
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime");

    for (name, mfd_text) in [
        (
            "conditional-multi",
            conditional_multi_source_json_to_edi_mfd(),
        ),
        ("direct-ifelse", direct_if_else_source_mfd()),
    ] {
        let mfd_path = dir.path().join(format!("{name}.mfd"));
        let proj_path = dir.path().join(format!("{name}.project.json"));
        std::fs::write(&mfd_path, mfd_text)?;

        let import_out = Command::new(env!("CARGO_BIN_EXE_ferrule"))
            .args(["import-mfd", "--require-executable", "--mfd"])
            .arg(&mfd_path)
            .arg("--out")
            .arg(&proj_path)
            .output()?;
        assert!(
            import_out.status.success(),
            "{name} import-mfd failed:\n{}",
            String::from_utf8_lossy(&import_out.stderr)
        );

        let validate_out = Command::new(env!("CARGO_BIN_EXE_ferrule"))
            .args(["validate", "--project"])
            .arg(&proj_path)
            .output()?;
        assert!(
            validate_out.status.success(),
            "{name} validate failed:\n{}",
            String::from_utf8_lossy(&validate_out.stderr)
        );

        let project = mapping::project_file::decode_str(&std::fs::read_to_string(&proj_path)?)?;
        let endpoints = codegen::lower_with_endpoint_filenames(&project)?;
        let rust_opts = codegen_rust::Options {
            package_name: format!("ferrule-cond-{name}"),
            runtime_dependency: codegen_rust::RuntimeDependency::Path(
                runtime.display().to_string(),
            ),
        };
        assert_eq!(
            codegen_rust::emit_with_endpoint_filenames(&endpoints, &rust_opts)?,
            codegen_rust::emit_with_endpoint_filenames(&endpoints, &rust_opts)?
        );
        assert_eq!(
            codegen_csharp::emit_with_endpoint_filenames(&endpoints)?,
            codegen_csharp::emit_with_endpoint_filenames(&endpoints)?
        );
    }

    // Bounded #1182 X12 filename-document route: ASCII (code 1) and UTF-8 (code 1000)
    // match verbatim; BOM bytes fail at runtime; UTF-16/BOM metadata refuses cleanly.
    let mut plans = Vec::new();
    for (tag, attrs) in [
        ("ascii", r#" encoding="1" byteorder="1" byteordermark="0""#),
        (
            "utf8",
            r#" encoding="1000" byteorder="1" byteordermark="0""#,
        ),
    ] {
        let mfd_path = dir.path().join(format!("x12-{tag}.mfd"));
        let plan_path = dir.path().join(format!("x12-{tag}.plan.json"));
        std::fs::write(
            &mfd_path,
            x12_filename_document_mfd(
                "Envelope.Config",
                attrs,
                r#"<messages><message type="701"/></messages>"#,
            ),
        )?;
        let out = Command::new(env!("CARGO_BIN_EXE_ferrule"))
            .args([
                "import-mfd",
                "--filename-document",
                "--diagnostics",
                "json",
                "--mfd",
            ])
            .arg(&mfd_path)
            .arg("--out")
            .arg(&plan_path)
            .output()?;
        assert!(
            out.status.success(),
            "x12-{tag} import failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stderr.is_empty());
        let plan_text = std::fs::read_to_string(&plan_path)?;
        plans.push(plan_text);

        let document = cli::load_document_project(&plan_path)?;
        let mut params = engine::RuntimeParameters::new();
        params.insert("SourcePath", Value::String("in/packet.edi".into()))?;
        params.insert("TargetPath", Value::String("out/report.json".into()))?;

        let host = BytesHost::new(X12_ASCII_WIRE.as_bytes());
        let (bytes, records) = cli::execute_primary_document_with_host(
            &document,
            &plan_path,
            &host,
            1,
            Some(&params),
        )?;
        assert_eq!(bytes, EXPECTED_REPORT_JSON.as_bytes());
        assert_eq!(records, 1);

        // Leading UTF-8 BOM on X12 wire must fail before publication.
        let mut bom_wire = vec![0xEF, 0xBB, 0xBF];
        bom_wire.extend_from_slice(X12_ASCII_WIRE.as_bytes());
        let bom_host = BytesHost::new(bom_wire);
        assert!(
            cli::execute_primary_document_with_host(
                &document,
                &plan_path,
                &bom_host,
                1,
                Some(&params)
            )
            .is_err(),
            "X12 input with UTF-8 BOM must refuse"
        );
    }
    assert_eq!(
        plans[0], plans[1],
        "X12 ASCII and UTF-8 plans must match identically"
    );

    // Refused metadata leaves existing destination untouched and emits JSON diagnostic.
    for (tag, config, attrs, children, expected_decl) in [
        (
            "utf16",
            "Envelope.Config",
            r#" encoding="1001" byteorder="1" byteordermark="0""#,
            r#"<messages><message type="701"/></messages>"#,
            Some("encoding"),
        ),
        (
            "bom",
            "Envelope.Config",
            r#" encoding="1" byteorder="1" byteordermark="1""#,
            r#"<messages><message type="701"/></messages>"#,
            Some("byte_order_mark"),
        ),
        (
            "unconsumed-msg",
            "701.Config",
            r#" encoding="1" byteorder="1" byteordermark="0""#,
            r#"<messages><message type="702"/></messages>"#,
            None,
        ),
    ] {
        let mfd_path = dir.path().join(format!("refuse-{tag}.mfd"));
        let keep_path = dir.path().join(format!("keep-{tag}.json"));
        std::fs::write(
            &mfd_path,
            x12_filename_document_mfd(config, attrs, children),
        )?;
        std::fs::write(&keep_path, b"keep-existing")?;
        let out = Command::new(env!("CARGO_BIN_EXE_ferrule"))
            .args([
                "import-mfd",
                "--filename-document",
                "--diagnostics",
                "json",
                "--mfd",
            ])
            .arg(&mfd_path)
            .arg("--out")
            .arg(&keep_path)
            .output()?;
        assert!(!out.status.success(), "{tag} must refuse");
        assert_eq!(std::fs::read(&keep_path)?, b"keep-existing");
        let diag: JsonValue = serde_json::from_slice(&out.stderr)?;
        if let Some(decl) = expected_decl {
            assert_eq!(
                diag["endpoint"]["unsupported_declarations"],
                json!([decl]),
                "{tag}: {diag}"
            );
        }
    }
    Ok(())
}

#[cfg(feature = "codegen-tests")]
#[test]
fn conditional_file_instance_and_x12_encoding_parity_across_interpreter_rust_and_csharp()
-> TestResult {
    use std::path::PathBuf;

    let dir = TempDir::new("cli-file-instance-cond-parity")?;
    write_synthetic_schemas(dir.path())?;
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_lock = manifest_dir.join("../../Cargo.lock");
    let runtime_path = manifest_dir.join("../codegen-runtime");
    let ir_path = manifest_dir.join("../ir");
    let host_target = std::env::var_os("FERRULE_CODEGEN_HOST_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.path().join("cargo-target"));
    let cargo_bin = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());

    let write_artifacts = |root: &Path, artifacts: &codegen::ArtifactSet| -> TestResult {
        for file in artifacts.files() {
            let dest = root.join(file.path.as_str());
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(dest, &file.contents)?;
        }
        Ok(())
    };

    let run_rust = |root: &Path, main_rs: &str| -> TestResult {
        let manifest_path = root.join("Cargo.toml");
        let manifest = std::fs::read_to_string(&manifest_path)?;
        let ir_dep = serde_json::to_string(&ir_path.to_string_lossy().replace('\\', "/"))?;
        std::fs::write(
            &manifest_path,
            manifest.replacen(
                "\n[workspace]",
                &format!(
                    "\nserde_json = {{ version = \"1\", features = [\"preserve_order\"] }}\nir = {{ path = {ir_dep} }}\n\n[workspace]"
                ),
                1,
            ),
        )?;
        std::fs::copy(&workspace_lock, root.join("Cargo.lock"))?;
        std::fs::write(root.join("src/main.rs"), main_rs)?;
        let out = Command::new(&cargo_bin)
            .args(["run", "--quiet", "--offline"])
            .current_dir(root)
            .env("CARGO_BUILD_BUILD_DIR", &host_target)
            .env("CARGO_TARGET_DIR", &host_target)
            .env("CARGO_INCREMENTAL", "0")
            .env("CARGO_PROFILE_DEV_DEBUG", "0")
            .env_remove("CARGO_ENCODED_RUSTFLAGS")
            .env("RUSTFLAGS", "-Dwarnings")
            .output()?;
        assert!(
            out.status.success(),
            "generated Rust failed in {}:\nstdout:\n{}\nstderr:\n{}",
            root.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(())
    };

    let run_csharp = |root: &Path, program_cs: &str| -> TestResult {
        let harness = root.join("Harness");
        std::fs::create_dir_all(&harness)?;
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
        std::fs::write(harness.join("Program.cs"), program_cs)?;
        let dotnet_home = root.join(".dotnet-home");
        let nuget_packages = root.join(".nuget-packages");
        std::fs::create_dir_all(&dotnet_home)?;
        std::fs::create_dir_all(&nuget_packages)?;
        let out = Command::new("dotnet")
            .args([
                "run",
                "--project",
                "Harness/Harness.csproj",
                "--configuration",
                "Release",
                "-p:UseSharedCompilation=false",
            ])
            .current_dir(root)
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
            out.status.success(),
            "generated C# failed in {}:\nstdout:\n{}\nstderr:\n{}",
            root.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(())
    };

    // --- Scenario 1: Multi-source JSON (exception-gated if-else) + XML intermediate -> EDI ---
    {
        let mfd_path = dir.path().join("s1-cond.mfd");
        std::fs::write(&mfd_path, conditional_multi_source_json_to_edi_mfd())?;
        let project = mfd::import_with_profile(
            &mfd_path,
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )?
        .imported
        .project;

        let cfg_str = json!({
            "inputFile": "inbound/dispatch.json",
            "catalogFile": "ref/catalog.json",
            "outDir": "outbox/"
        })
        .to_string();
        let mut params = engine::RuntimeParameters::new();
        params.insert("RunConfig", Value::String(cfg_str))?;
        let exec = engine::ExecutionContext::new(&mfd_path)
            .with_parameters(&params)
            .with_current_datetime("2026-12-07T14:30:00Z");

        let catalog_json = r#"{"entries":[
            {"code":"A100","label":"First","routeTag":"RT-FIRST"},
            {"code":"B200","label":"Matched","routeTag":"RT-SECOND"},
            {"code":"C300","label":"","routeTag":"RT-UNUSED"}
        ]}"#;
        let catalog = format_json::from_str(catalog_json, &project.extra_sources[1].schema)?;
        let audit = format_json::from_str(catalog_json, &project.extra_sources[2].schema)?;
        let dispatch_matched = format_json::from_str(
            r#"{"status":"OK","dispatches":[{"code":"B200","fallbackTag":"FB-200","units":4}]}"#,
            &project.source,
        )?;
        let raw_ok = format_json::from_str(
            r#"{"status":"OK","dispatches":[{"code":"B200","fallbackTag":"FB-200","units":4}]}"#,
            &project.extra_sources[0].schema,
        )?;
        let dispatch_fallback = format_json::from_str(
            r#"{"status":"OK","dispatches":[{"code":"C300","fallbackTag":"FB-300","units":2}]}"#,
            &project.source,
        )?;

        assert_eq!(
            engine::evaluate_source_endpoint_filenames(&project, &exec)?
                .primary
                .as_deref(),
            Some("inbound/dispatch.json")
        );
        assert_eq!(
            engine::evaluate_target_endpoint_filenames(
                &project,
                &dispatch_matched,
                &[
                    ("RawDispatch", &raw_ok),
                    ("CatalogRef", &catalog),
                    ("AuditCatalogRef", &audit)
                ],
                &exec,
            )?
            .primary
            .as_deref(),
            Some("outbox/DISPATCH_RT-SECOND_20261207.edi")
        );
        assert_eq!(
            engine::evaluate_target_endpoint_filenames(
                &project,
                &dispatch_fallback,
                &[
                    ("RawDispatch", &raw_ok),
                    ("CatalogRef", &catalog),
                    ("AuditCatalogRef", &audit)
                ],
                &exec,
            )?
            .primary
            .as_deref(),
            Some("outbox/DISPATCH_FB-300_20261207.edi")
        );

        let endpoints = codegen::lower_with_endpoint_filenames(&project)?;

        // Rust parity for Scenario 1
        let rust_dir = dir.path().join("s1-rust");
        let rust_artifacts = codegen_rust::emit_with_endpoint_filenames(
            &endpoints,
            &codegen_rust::Options {
                package_name: "s1_cond_ep".into(),
                runtime_dependency: codegen_rust::RuntimeDependency::Path(
                    runtime_path.display().to_string(),
                ),
            },
        )?;
        write_artifacts(&rust_dir, &rust_artifacts)?;
        let s1_rust_host = r##"use codegen_runtime::{ExecutionContext, NamedInput, RuntimeError, RuntimeParameters};
use ir::{Instance, Value};
use s1_cond_ep::{
    EndpointFilenames, evaluate_source_endpoint_filenames, evaluate_target_endpoint_filenames,
    execute_outputs_with_sources_and_context,
};

fn dispatch(status: &str, code: &str, fallback: &str, units: i64) -> Instance {
    Instance::Group(vec![
        ("status".into(), Instance::Scalar(Value::String(status.into()))),
        ("dispatches".into(), Instance::Repeated(vec![Instance::Group(vec![
            ("code".into(), Instance::Scalar(Value::String(code.into()))),
            ("fallbackTag".into(), Instance::Scalar(Value::String(fallback.into()))),
            ("units".into(), Instance::Scalar(Value::Int(units))),
        ].into())])),
    ].into())
}

fn catalog() -> Instance {
    let row = |code: &str, label: &str, tag: &str| {
        Instance::Group(vec![
            ("code".into(), Instance::Scalar(Value::String(code.into()))),
            ("label".into(), Instance::Scalar(Value::String(label.into()))),
            ("routeTag".into(), Instance::Scalar(Value::String(tag.into()))),
        ].into())
    };
    Instance::Group(vec![(
        "entries".into(),
        Instance::Repeated(vec![
            row("A100", "First", "RT-FIRST"),
            row("B200", "Matched", "RT-SECOND"),
            row("C300", "", "RT-UNUSED"),
        ]),
    )].into())
}

fn main() {
    let mut params = RuntimeParameters::new();
    params.insert(
        "RunConfig",
        Value::String(r#"{"inputFile":"inbound/dispatch.json","catalogFile":"ref/catalog.json","outDir":"outbox/"}"#.into()),
    ).unwrap();
    let exec = ExecutionContext::new(std::path::Path::new("s1.mfd"))
        .with_parameters(&params)
        .with_current_datetime("2026-12-07T14:30:00Z");

    assert_eq!(
        evaluate_source_endpoint_filenames(&exec).unwrap(),
        EndpointFilenames {
            primary: Some("inbound/dispatch.json".into()),
            extras: vec![
                ("RawDispatch".into(), "inbound/dispatch.json".into()),
                ("CatalogRef".into(), "ref/catalog.json".into()),
                ("AuditCatalogRef".into(), "ref/catalog.json".into()),
            ],
        }
    );

    let cat = catalog();
    let raw_ok = dispatch("OK", "B200", "FB-200", 4);
    let matched = dispatch("OK", "B200", "FB-200", 4);
    let fallback = dispatch("OK", "C300", "FB-300", 2);
    let extras = [
        NamedInput { name: "RawDispatch", instance: &raw_ok },
        NamedInput { name: "CatalogRef", instance: &cat },
        NamedInput { name: "AuditCatalogRef", instance: &cat },
    ];

    assert_eq!(
        evaluate_target_endpoint_filenames(&matched, &extras, &exec).unwrap(),
        EndpointFilenames {
            primary: Some("outbox/DISPATCH_RT-SECOND_20261207.edi".into()),
            extras: vec![],
        }
    );
    assert_eq!(
        evaluate_target_endpoint_filenames(&fallback, &extras, &exec).unwrap(),
        EndpointFilenames {
            primary: Some("outbox/DISPATCH_FB-300_20261207.edi".into()),
            extras: vec![],
        }
    );

    let outputs = execute_outputs_with_sources_and_context(&matched, &extras, &exec).unwrap();
    let debug = format!("{:?}", outputs.primary);
    assert!(debug.contains("B200") && debug.contains("FB-200"), "{debug}");

    // Fail-closed status guard exception triggers when status != OK.
    let bad_dispatch = dispatch("ERR", "B200", "FB-200", 4);
    assert!(matches!(
        execute_outputs_with_sources_and_context(&bad_dispatch, &extras, &exec),
        Err(RuntimeError::MappingFailure { .. })
    ));

    // Wildcard inside outDir refuses before host side effects.
    let mut bad_params = RuntimeParameters::new();
    bad_params.insert(
        "RunConfig",
        Value::String(r#"{"inputFile":"inbound/dispatch.json","catalogFile":"ref/catalog.json","outDir":"outbox/*/"}"#.into()),
    ).unwrap();
    let bad_exec = ExecutionContext::new(std::path::Path::new("s1.mfd"))
        .with_parameters(&bad_params)
        .with_current_datetime("2026-12-07T14:30:00Z");
    assert!(matches!(
        evaluate_target_endpoint_filenames(&matched, &extras, &bad_exec),
        Err(RuntimeError::InvalidFilenameEndpoint { .. })
    ));
}
"##;
        run_rust(&rust_dir, s1_rust_host)?;

        // C# parity for Scenario 1
        let csharp_dir = dir.path().join("s1-csharp");
        let csharp_artifacts = codegen_csharp::emit_with_endpoint_filenames(&endpoints)?;
        write_artifacts(&csharp_dir, &csharp_artifacts)?;
        let s1_csharp_host = r#"using Ferrule.Generated;
using Ferrule.Runtime;

static FerruleInstance G(params (string Name, FerruleInstance Value)[] fields) =>
    new FerruleGroup(fields.Select(f => new FerruleField(f.Name, f.Value)));
static FerruleInstance R(params FerruleInstance[] items) => new FerruleRepeated(items);
static FerruleInstance S(string s) => new FerruleScalar(FerruleValue.FromString(s));
static FerruleInstance I(long n) => new FerruleScalar(FerruleValue.FromInt64(n));

static FerruleInstance Dispatch(string status, string code, string fallback, long units) =>
    G(
        ("status", S(status)),
        ("dispatches", R(G(("code", S(code)), ("fallbackTag", S(fallback)), ("units", I(units)))))
    );

static FerruleInstance Catalog() =>
    G(("entries", R(
        G(("code", S("A100")), ("label", S("First")), ("routeTag", S("RT-FIRST"))),
        G(("code", S("B200")), ("label", S("Matched")), ("routeTag", S("RT-SECOND"))),
        G(("code", S("C300")), ("label", S("")), ("routeTag", S("RT-UNUSED")))
    )));

static FerruleExecutionContext Exec(string cfgJson) =>
    new FerruleExecutionContext(
        "s1.mfd",
        "s1.mfd",
        "2026-12-07T14:30:00Z",
        new FerruleRuntimeParameters(new[]
        {
            new KeyValuePair<string, FerruleValue>("RunConfig", FerruleValue.FromString(cfgJson))
        }));

var exec = Exec("""{"inputFile":"inbound/dispatch.json","catalogFile":"ref/catalog.json","outDir":"outbox/"}""");
var srcNames = GeneratedMapping.EvaluateSourceEndpointFilenames(exec);
if (srcNames.Primary != "inbound/dispatch.json"
    || srcNames.Extras.Count != 3
    || srcNames.Extras[0].Path != "inbound/dispatch.json"
    || srcNames.Extras[1].Path != "ref/catalog.json"
    || srcNames.Extras[2].Path != "ref/catalog.json")
    throw new Exception($"Source filenames mismatch: {srcNames}");

var cat = Catalog();
var rawOk = Dispatch("OK", "B200", "FB-200", 4);
var matched = Dispatch("OK", "B200", "FB-200", 4);
var fallback = Dispatch("OK", "C300", "FB-300", 2);
var extras = new[]
{
    new NamedInput("RawDispatch", rawOk),
    new NamedInput("CatalogRef", cat),
    new NamedInput("AuditCatalogRef", cat)
};

var tgtMatched = GeneratedMapping.EvaluateTargetEndpointFilenames(matched, extras, exec);
if (tgtMatched.Primary != "outbox/DISPATCH_RT-SECOND_20261207.edi")
    throw new Exception($"Matched target mismatch: {tgtMatched}");

var tgtFallback = GeneratedMapping.EvaluateTargetEndpointFilenames(fallback, extras, exec);
if (tgtFallback.Primary != "outbox/DISPATCH_FB-300_20261207.edi")
    throw new Exception($"Fallback target mismatch: {tgtFallback}");

var outputs = GeneratedMapping.ExecuteOutputsWithSources(matched, extras, exec);
if (outputs.Primary is not FerruleGroup)
    throw new Exception("Expected EDI group output");

// Fail-closed status guard exception triggers when status != OK.
var badDispatch = Dispatch("ERR", "B200", "FB-200", 4);
try
{
    GeneratedMapping.ExecuteOutputsWithSources(badDispatch, extras, exec);
    throw new Exception("Expected MappingFailure on status != OK");
}
catch (FerruleRuntimeException ex) when (ex.Error == FerruleRuntimeError.MappingFailure) { }

// Wildcard inside outDir refuses.
var badExec = Exec("""{"inputFile":"inbound/dispatch.json","catalogFile":"ref/catalog.json","outDir":"outbox/*/"}""");
try
{
    GeneratedMapping.EvaluateTargetEndpointFilenames(matched, extras, badExec);
    throw new Exception("Expected wildcard refusal");
}
catch (InvalidOperationException) { }
"#;
        run_csharp(&csharp_dir, s1_csharp_host)?;
    }

    // --- Scenario 2: Direct source-independent if-else FileInstance across all 3 engines ---
    {
        let mfd_path = dir.path().join("s2-ifelse.mfd");
        std::fs::write(&mfd_path, direct_if_else_source_mfd())?;
        let project = mfd::import_with_profile(
            &mfd_path,
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )?
        .imported
        .project;
        let endpoints = codegen::lower_with_endpoint_filenames(&project)?;

        let rust_dir = dir.path().join("s2-rust");
        let rust_artifacts = codegen_rust::emit_with_endpoint_filenames(
            &endpoints,
            &codegen_rust::Options {
                package_name: "s2_ifelse_ep".into(),
                runtime_dependency: codegen_rust::RuntimeDependency::Path(
                    runtime_path.display().to_string(),
                ),
            },
        )?;
        write_artifacts(&rust_dir, &rust_artifacts)?;
        let s2_rust_host = r#"use codegen_runtime::{ExecutionContext, RuntimeParameters};
use ir::Value;
use s2_ifelse_ep::evaluate_source_endpoint_filenames;

fn main() {
    for (mode, expected) in [("prod", "prod/in.json"), ("stage", "stage/in.json")] {
        let mut params = RuntimeParameters::new();
        params.insert("Mode", Value::String(mode.into())).unwrap();
        params.insert("ProdPath", Value::String("prod/in.json".into())).unwrap();
        params.insert("StagePath", Value::String("stage/in.json".into())).unwrap();
        params.insert("OutPath", Value::String("out/report.json".into())).unwrap();
        let exec = ExecutionContext::new(std::path::Path::new("s2.mfd")).with_parameters(&params);
        assert_eq!(evaluate_source_endpoint_filenames(&exec).unwrap().primary.as_deref(), Some(expected));
    }
}
"#;
        run_rust(&rust_dir, s2_rust_host)?;

        let csharp_dir = dir.path().join("s2-csharp");
        let csharp_artifacts = codegen_csharp::emit_with_endpoint_filenames(&endpoints)?;
        write_artifacts(&csharp_dir, &csharp_artifacts)?;
        let s2_csharp_host = r#"using Ferrule.Generated;
using Ferrule.Runtime;

foreach (var (mode, expected) in new[] { ("prod", "prod/in.json"), ("stage", "stage/in.json") })
{
    var exec = FerruleExecutionContext.WithParameters(
        "s2.mfd",
        new FerruleRuntimeParameters(new[]
        {
            new KeyValuePair<string, FerruleValue>("Mode", FerruleValue.FromString(mode)),
            new KeyValuePair<string, FerruleValue>("ProdPath", FerruleValue.FromString("prod/in.json")),
            new KeyValuePair<string, FerruleValue>("StagePath", FerruleValue.FromString("stage/in.json")),
            new KeyValuePair<string, FerruleValue>("OutPath", FerruleValue.FromString("out/report.json")),
        }));
    var names = GeneratedMapping.EvaluateSourceEndpointFilenames(exec);
    if (names.Primary != expected)
        throw new Exception($"Mode={mode}: expected {expected}, got {names.Primary}");
}
"#;
        run_csharp(&csharp_dir, s2_csharp_host)?;
    }

    // --- Scenario 3: #1182 X12 ASCII (encoding="1") filename-document parity across all 3 engines ---
    {
        let mfd_path = dir.path().join("s3-x12-ascii.mfd");
        std::fs::write(
            &mfd_path,
            x12_filename_document_mfd(
                "Envelope.Config",
                r#" encoding="1" byteorder="1" byteordermark="0""#,
                r#"<messages><message type="701"/></messages>"#,
            ),
        )?;
        let document = mfd::import_filename_document(&mfd_path)?.document;
        let program = codegen::lower_document(&document)?;

        // Interpreter check
        let mut params = engine::RuntimeParameters::new();
        params.insert("SourcePath", Value::String("in/ascii.edi".into()))?;
        params.insert("TargetPath", Value::String("out/report.json".into()))?;
        let host = BytesHost::new(X12_ASCII_WIRE.as_bytes());
        let (interp_bytes, records) =
            cli::execute_primary_document_with_host(&document, &mfd_path, &host, 1, Some(&params))?;
        assert_eq!(records, 1);
        assert_eq!(interp_bytes, EXPECTED_REPORT_JSON.as_bytes());

        // Rust parity for Scenario 3
        let rust_dir = dir.path().join("s3-rust");
        let rust_artifacts = codegen_rust::emit_with_primary_edi_documents(
            &program,
            &codegen_rust::Options {
                package_name: "s3_x12_ascii".into(),
                runtime_dependency: codegen_rust::RuntimeDependency::Path(
                    runtime_path.display().to_string(),
                ),
            },
        )?;
        write_artifacts(&rust_dir, &rust_artifacts)?;
        let s3_rust_host = format!(
            r#"use codegen_runtime::{{ExecutionContext, PrimaryFileSelection, PrimarySourceHost, RuntimeParameters, SourceData}};
use ir::Value;
use s3_x12_ascii::{{evaluate_output_filename, evaluate_primary_filename, execute_primary_edi_document_bytes}};

struct Host(Vec<u8>);
impl PrimarySourceHost for Host {{
    type Error = std::io::Error;
    fn select(&self, name: &str, selection: PrimaryFileSelection) -> std::io::Result<Vec<String>> {{
        assert_eq!(selection, PrimaryFileSelection::Direct);
        Ok(vec![name.into()])
    }}
    fn load(&self, _name: &str) -> std::io::Result<SourceData> {{
        Ok(SourceData {{ bytes: self.0.clone(), resolved_path: None }})
    }}
}}

fn main() {{
    let mut params = RuntimeParameters::new();
    params.insert("SourcePath", Value::String("in/ascii.edi".into())).unwrap();
    params.insert("TargetPath", Value::String("out/report.json".into())).unwrap();
    let exec = ExecutionContext::new(std::path::Path::new("s3.mfd")).with_parameters(&params);
    assert_eq!(evaluate_primary_filename(&exec).unwrap(), "in/ascii.edi");
    assert_eq!(evaluate_output_filename(&exec).unwrap(), "out/report.json");
    let wire = {wire:?}.as_bytes().to_vec();
    let bytes = execute_primary_edi_document_bytes(&exec, &Host(wire.clone()), 1).unwrap();
    assert_eq!(bytes, {expected:?}.as_bytes());
    let mut bom = vec![0xEF, 0xBB, 0xBF];
    bom.extend_from_slice(&wire);
    assert!(execute_primary_edi_document_bytes(&exec, &Host(bom), 1).is_err());
}}
"#,
            wire = X12_ASCII_WIRE,
            expected = EXPECTED_REPORT_JSON,
        );
        run_rust(&rust_dir, &s3_rust_host)?;

        // C# parity for Scenario 3
        let csharp_dir = dir.path().join("s3-csharp");
        let csharp_artifacts = codegen_csharp::emit_with_primary_edi_documents(&program)?;
        write_artifacts(&csharp_dir, &csharp_artifacts)?;
        let s3_csharp_host = format!(
            r#"using System.Text;
using Ferrule.Generated;
using Ferrule.Runtime;

var exec = FerruleExecutionContext.WithParameters(
    "s3.mfd",
    new FerruleRuntimeParameters(new[]
    {{
        new KeyValuePair<string, FerruleValue>("SourcePath", FerruleValue.FromString("in/ascii.edi")),
        new KeyValuePair<string, FerruleValue>("TargetPath", FerruleValue.FromString("out/report.json")),
    }}));

if (GeneratedMapping.EvaluatePrimaryFilename(exec) != "in/ascii.edi")
    throw new Exception("Primary filename mismatch");
if (GeneratedMapping.EvaluateOutputFilename(exec) != "out/report.json")
    throw new Exception("Output filename mismatch");

var wire = Encoding.UTF8.GetBytes({wire:?});
var bytes = GeneratedMapping.ExecutePrimaryEdiDocumentBytes(exec, new BytesHost(wire), 1);
var actual = Encoding.UTF8.GetString(bytes);
if (actual != {expected:?})
    throw new Exception($"Output mismatch: {{actual}}");

var bom = new byte[] {{ 0xEF, 0xBB, 0xBF }}.Concat(wire).ToArray();
try
{{
    GeneratedMapping.ExecutePrimaryEdiDocumentBytes(exec, new BytesHost(bom), 1);
    throw new Exception("Expected BOM refusal");
}}
catch (Exception) {{ }}

sealed class BytesHost(byte[] bytes) : IFerrulePrimarySourceHost
{{
    public IReadOnlyList<string> Select(string name, FerrulePrimaryFileSelection selection) =>
        selection == FerrulePrimaryFileSelection.Direct ? new[] {{ name }} : throw new Exception("Expected Direct");
    public FerruleCsvSourceData Load(string request) => new(bytes);
}}
"#,
            wire = X12_ASCII_WIRE,
            expected = EXPECTED_REPORT_JSON,
        );
        run_csharp(&csharp_dir, &s3_csharp_host)?;
    }

    Ok(())
}
