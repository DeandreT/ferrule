use std::error::Error;
use std::path::Path;

use ir::Value;
use serde_json::json;
use test_support::TempDir;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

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
        root.join("hl7.Config"),
        r#"<Config><Format standard="HL7"/><Elements>
  <Data name="Value" type="string"/>
  <Segment name="ABC"><Data ref="Value"/></Segment>
</Elements><Message><MessageType>DOC</MessageType>
  <Group name="DOC"><Segment ref="ABC"/></Group>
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

/// Multi-source JSON (exception-gated primary `if-else` FileInstance and 3 extra
/// JSON readers with `<comment>`), XML intermediates (`MaterializedDispatch`,
/// `RouteEnvelope`), and a field-wired repeating JSON lookup variable (`MatchedItem`)
/// feeding an X12 EDI target (`lineend="1"`, exception-gated `filter` FileInstance).
fn conditional_multi_source_json_to_edi_design() -> String {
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

  <!-- Primary JSON source: ValidatedDispatch gated by exception-backed if-else -->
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
      <comment><text>Validated dispatch input gated by pre-read guard</text></comment>
    </data>
  </component>

  <!-- Extra JSON source 1: RawDispatch -->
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
      <comment><text>Raw dispatch source for status guard</text></comment>
    </data>
  </component>

  <!-- Extra JSON source 2: CatalogRef -->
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
      <comment><text>Catalog reference lookup data</text></comment>
    </data>
  </component>

  <!-- Extra JSON source 3: AuditCatalogRef -->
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
      <comment><text>Secondary catalog reference</text></comment>
    </data>
  </component>

  <!-- Source guard: RawDispatch.status == "OK" -> filter(true, cond) -> if-else(cond, inputFile, unconnected) -->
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
    <data><comment><text>Status guard exception</text></comment><exception/></data>
  </component>
  <component name="if-else" library="core" kind="4" uid="209">
    <sources><datapoint pos="0" key="209"/><datapoint pos="1" key="210"/><datapoint pos="2" key="211"/></sources>
    <targets><datapoint pos="0" key="212"/></targets>
  </component>

  <!-- XML intermediate 1: MaterializedDispatch (compute-when=once) -->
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

  <!-- Field-wired repeating JSON lookup variable: MatchedItem -->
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

  <!-- Conditional tag selection: if(sub_missing(MatchedItem.label, "") != "") then sub_missing(MatchedItem.routeTag, "") else MaterializedDispatch.FallbackTag -->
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
  <!-- Nested exception-gated filter around selected tag -->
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

  <!-- Date formatting + concat -->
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

  <!-- XML intermediate 2: RouteEnvelope -->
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
      <comment><text>Per-dispatch filename route variable</text></comment>
    </data>
  </component>

  <!-- Outer exception-gated filter feeding OutboundEdi FileInstance -->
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

  <!-- EDI X12 target: OutboundEdi with lineend="1" and <comment> -->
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
      <comment><text>Outbound X12 dispatch document</text></comment>
    </data>
  </component>
</children></structure><connections>
  <edge from="1" to="10"/>
  <!-- Source FileInstance wiring -->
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
  <!-- MaterializedDispatch -->
  <edge from="101" to="300"/>
  <edge from="102" to="302"/>
  <edge from="103" to="304"/>
  <edge from="104" to="306"/>
  <!-- MatchedItem lookup -->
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
  <!-- Conditional tag selection + nested exception gate -->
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
  <!-- Concat filename -->
  <edge from="540" to="541"/>
  <edge from="27" to="542"/>
  <edge from="13" to="550"/>
  <edge from="24" to="551"/>
  <edge from="528" to="552"/>
  <edge from="25" to="553"/>
  <edge from="544" to="554"/>
  <edge from="26" to="555"/>
  <!-- RouteEnvelope -->
  <edge from="301" to="600"/>
  <edge from="301" to="601"/>
  <edge from="556" to="603"/>
  <edge from="305" to="605"/>
  <!-- Outer exception gate -> OutboundEdi FileInstance -->
  <edge from="20" to="650"/>
  <edge from="202" to="651"/>
  <edge from="653" to="654"/>
  <edge from="30" to="655"/>
  <edge from="604" to="656"/>
  <edge from="652" to="657"/>
  <edge from="658" to="700"/>
  <!-- EDI body bindings -->
  <edge from="111" to="701"/>
  <edge from="301" to="702"/>
  <edge from="28" to="703"/>
  <edge from="303" to="704"/>
  <edge from="606" to="705"/>
  <edge from="307" to="706"/>
</connections></component></mapping>"#.to_string()
}

fn direct_if_else_source_design() -> String {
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

fn x12_filename_document_design(config: &str, text_attrs: &str, text_children: &str) -> String {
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

#[test]
fn conditional_source_and_xml_intermediate_multi_source_json_to_edi_admits_all_ports() -> TestResult
{
    let dir = TempDir::new("mfd-file-instance-conditional")?;
    write_synthetic_schemas(dir.path())?;
    let mfd_path = dir.path().join("conditional-multi.mfd");
    std::fs::write(&mfd_path, conditional_multi_source_json_to_edi_design())?;

    let result = mfd::import_with_profile(
        &mfd_path,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?;
    assert!(
        result.imported.warnings.is_empty(),
        "unexpected warnings: {:?}",
        result.imported.warnings
    );

    let project = result.imported.project;
    let issues = engine::validate(&project);
    assert!(issues.is_empty(), "validation issues: {issues:?}");
    assert!(project.source_path.is_none());
    assert!(project.target_path.is_none());
    assert!(project.source_options.endpoint_filename.is_some());
    assert!(project.target_options.endpoint_filename.is_some());
    assert_eq!(project.extra_sources.len(), 3);
    for extra in &project.extra_sources {
        assert!(
            extra.path.is_empty(),
            "extra {} path not cleared",
            extra.name
        );
        assert!(
            extra.options.endpoint_filename.is_some(),
            "extra {} missing endpoint_filename",
            extra.name
        );
    }
    assert!(
        !project.failure_rules.is_empty(),
        "exception guards must remain lowered in failure_rules"
    );

    let cfg_json = json!({
        "inputFile": "inbound/dispatch-01.json",
        "catalogFile": "ref/catalog.json",
        "outDir": "outbox/"
    })
    .to_string();
    let mut params = engine::RuntimeParameters::new();
    params.insert("RunConfig", Value::String(cfg_json))?;
    let exec = engine::ExecutionContext::new(&mfd_path)
        .with_parameters(&params)
        .with_current_datetime("2026-12-07T14:30:00Z");

    let source_names = engine::evaluate_source_endpoint_filenames(&project, &exec)?;
    assert_eq!(
        source_names.primary.as_deref(),
        Some("inbound/dispatch-01.json")
    );
    assert_eq!(
        source_names.extras,
        vec![
            ("RawDispatch".into(), "inbound/dispatch-01.json".into()),
            ("CatalogRef".into(), "ref/catalog.json".into()),
            ("AuditCatalogRef".into(), "ref/catalog.json".into()),
        ]
    );

    let catalog_json = r#"{"entries":[
        {"code":"A100","label":"First","routeTag":"RT-FIRST"},
        {"code":"B200","label":"Matched","routeTag":"RT-SECOND"},
        {"code":"C300","label":"","routeTag":"RT-UNUSED"}
    ]}"#;
    let catalog_inst = format_json::from_str(catalog_json, &project.extra_sources[1].schema)?;
    let audit_inst = format_json::from_str(catalog_json, &project.extra_sources[2].schema)?;

    // Case 1: code "B200" matches second catalog entry with non-empty label -> uses RT-SECOND.
    let dispatch_matched = format_json::from_str(
        r#"{"status":"OK","dispatches":[{"code":"B200","fallbackTag":"FB-200","units":4}]}"#,
        &project.source,
    )?;
    let raw_ok = format_json::from_str(
        r#"{"status":"OK","dispatches":[{"code":"B200","fallbackTag":"FB-200","units":4}]}"#,
        &project.extra_sources[0].schema,
    )?;
    let target_names = engine::evaluate_target_endpoint_filenames(
        &project,
        &dispatch_matched,
        &[
            ("RawDispatch", &raw_ok),
            ("CatalogRef", &catalog_inst),
            ("AuditCatalogRef", &audit_inst),
        ],
        &exec,
    )?;
    assert_eq!(
        target_names.primary.as_deref(),
        Some("outbox/DISPATCH_RT-SECOND_20261207.edi")
    );

    let outputs = engine::run_outputs_with_sources_and_context(
        &project,
        &dispatch_matched,
        vec![
            ("RawDispatch".into(), raw_ok),
            ("CatalogRef".into(), catalog_inst.clone()),
            ("AuditCatalogRef".into(), audit_inst.clone()),
        ],
        &exec,
    )?;
    assert!(format!("{:?}", outputs.primary).contains("B200"));

    // Case 2: code "C300" matches entry with empty label -> falls back to FB-300.
    let dispatch_fallback = format_json::from_str(
        r#"{"status":"OK","dispatches":[{"code":"C300","fallbackTag":"FB-300","units":2}]}"#,
        &project.source,
    )?;
    let raw_ok2 = format_json::from_str(
        r#"{"status":"OK","dispatches":[{"code":"C300","fallbackTag":"FB-300","units":2}]}"#,
        &project.extra_sources[0].schema,
    )?;
    let fallback_names = engine::evaluate_target_endpoint_filenames(
        &project,
        &dispatch_fallback,
        &[
            ("RawDispatch", &raw_ok2),
            ("CatalogRef", &catalog_inst),
            ("AuditCatalogRef", &audit_inst),
        ],
        &exec,
    )?;
    assert_eq!(
        fallback_names.primary.as_deref(),
        Some("outbox/DISPATCH_FB-300_20261207.edi")
    );

    // Case 3: fail-closed status guard triggers exception when status != "OK".
    let dispatch_bad = format_json::from_str(
        r#"{"status":"ERR","dispatches":[{"code":"B200","fallbackTag":"FB-200","units":4}]}"#,
        &project.source,
    )?;
    let err = engine::run_outputs_with_sources_and_context(
        &project,
        &dispatch_bad,
        vec![
            ("RawDispatch".into(), raw_ok2),
            ("CatalogRef".into(), catalog_inst),
            ("AuditCatalogRef".into(), audit_inst),
        ],
        &exec,
    )
    .unwrap_err();
    assert!(
        err.to_string().contains("dispatch status must be OK")
            || err.to_string().contains("guard failed"),
        "expected lowered exception guard failure, got: {err}"
    );

    // Secondary-source guard variant: all 5 FileInstance ports still admit cleanly.
    let secondary_guard_path = dir.path().join("conditional-secondary-guard.mfd");
    std::fs::write(
        &secondary_guard_path,
        conditional_multi_source_json_to_edi_design().replace(
            r#"<edge from="105" to="200"/>"#,
            r#"<edge from="111" to="200"/>"#,
        ),
    )?;
    let sec_imported = mfd::import(&secondary_guard_path)?;
    assert!(
        sec_imported
            .warnings
            .iter()
            .all(|w| !w.contains("FileInstance") && !w.contains("connected run-time path")),
        "unexpected FileInstance warnings on secondary-source guard: {:?}",
        sec_imported.warnings
    );
    assert!(
        sec_imported
            .project
            .source_options
            .endpoint_filename
            .is_some()
    );
    assert!(
        sec_imported
            .project
            .target_options
            .endpoint_filename
            .is_some()
    );
    assert!(
        sec_imported
            .project
            .extra_sources
            .iter()
            .all(|source| source.options.endpoint_filename.is_some())
    );
    Ok(())
}

#[test]
fn direct_source_independent_if_else_file_instance_evaluates_both_branches() -> TestResult {
    let dir = TempDir::new("mfd-file-instance-direct-ifelse")?;
    write_synthetic_schemas(dir.path())?;
    let mfd_path = dir.path().join("direct-ifelse.mfd");
    std::fs::write(&mfd_path, direct_if_else_source_design())?;

    let result = mfd::import_with_profile(
        &mfd_path,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?;
    assert!(
        result.imported.warnings.is_empty(),
        "{:?}",
        result.imported.warnings
    );
    let project = result.imported.project;
    assert!(engine::validate(&project).is_empty());
    assert!(project.source_options.endpoint_filename.is_some());
    assert!(project.target_options.endpoint_filename.is_some());

    for (mode, expected) in [("prod", "prod/in.json"), ("stage", "stage/in.json")] {
        let mut params = engine::RuntimeParameters::new();
        params.insert("Mode", Value::String(mode.into()))?;
        params.insert("ProdPath", Value::String("prod/in.json".into()))?;
        params.insert("StagePath", Value::String("stage/in.json".into()))?;
        params.insert("OutPath", Value::String("out/report.json".into()))?;
        let exec = engine::ExecutionContext::new(&mfd_path).with_parameters(&params);
        let src_names = engine::evaluate_source_endpoint_filenames(&project, &exec)?;
        assert_eq!(src_names.primary.as_deref(), Some(expected));
    }
    Ok(())
}

#[test]
fn bounded_edi_encoding_metadata_x12_filename_document_admits_utf8_and_ascii_and_refuses_others()
-> TestResult {
    let dir = TempDir::new("mfd-x12-encoding-1182")?;
    write_synthetic_schemas(dir.path())?;
    let mfd_path = dir.path().join("x12-doc.mfd");

    let base_text = x12_filename_document_design(
        "Envelope.Config",
        "",
        r#"<messages><message type="701"/></messages>"#,
    );
    std::fs::write(&mfd_path, &base_text)?;
    let baseline = mapping::document_project_file::encode_pretty(
        &mfd::import_filename_document(&mfd_path)?.document,
    )?;

    for attrs in [
        r#" encoding="1000""#,
        r#" encoding="1""#,
        r#" encoding="1000" byteorder="1" byteordermark="0""#,
        r#" encoding="1" byteorder="1" byteordermark="0""#,
    ] {
        std::fs::write(
            &mfd_path,
            x12_filename_document_design(
                "Envelope.Config",
                attrs,
                r#"<messages><message type="701"/></messages>"#,
            ),
        )?;
        let imported = mfd::import_filename_document(&mfd_path)?;
        assert_eq!(
            mapping::document_project_file::encode_pretty(&imported.document)?,
            baseline,
            "attrs={attrs}"
        );
    }

    // Refused X12 encodings, byte orders, and BOMs, with exact transport diagnostics.
    for (attrs, expected_decl, expected_substr) in [
        (r#" encoding="52""#, "encoding", "code `52`"),
        (r#" encoding="1001""#, "encoding", "code `1001`"),
        (r#" encoding="2""#, "encoding", "code `2`"),
        (r#" encoding="""#, "encoding", "code ``"),
        (
            r#" encoding="1" byteordermark="1""#,
            "byte_order_mark",
            "byteordermark code `1`",
        ),
        (
            r#" encoding="1" byteorder="2""#,
            "byte_order",
            "byteorder code `2`",
        ),
    ] {
        std::fs::write(
            &mfd_path,
            x12_filename_document_design(
                "Envelope.Config",
                attrs,
                r#"<messages><message type="701"/></messages>"#,
            ),
        )?;
        let mut diag = None;
        let err = mfd::import_filename_document_with_diagnostic(
            &mfd_path,
            &mfd::ImportOptions::default(),
            &mut diag,
        )
        .err()
        .ok_or("expected transport refusal")?;
        assert!(
            err.to_string().contains(expected_substr),
            "attrs={attrs}: got {err}"
        );
        let diag_json = serde_json::to_value(diag.expect("expected transport diagnostic"))?;
        assert_eq!(diag_json["format"], "x12");
        assert_eq!(
            diag_json["unsupported_declarations"],
            json!([expected_decl]),
            "attrs={attrs}: {diag_json}"
        );
    }

    // Unconsumed message selector on standalone config and multiple selectors stay refused.
    for (config, children) in [
        (
            "701.Config",
            r#"<messages><message type="702"/></messages>"#,
        ),
        (
            "Envelope.Config",
            r#"<messages><message type="701"/><message type="702"/></messages>"#,
        ),
    ] {
        std::fs::write(
            &mfd_path,
            x12_filename_document_design(config, r#" encoding="1""#, children),
        )?;
        assert!(
            mfd::import_filename_document(&mfd_path).is_err(),
            "config={config} children={children} must refuse"
        );
    }

    // Non-X12 (HL7) still refuses encoding="1".
    let hl7_mfd = dir.path().join("hl7-doc.mfd");
    std::fs::write(
        &hl7_mfd,
        r#"<mapping version="26"><component name="defaultmap" uid="1"><structure><children>
  <component name="s" library="core" kind="6" uid="2"><targets><datapoint pos="0" key="1"/></targets><data><input datatype="string" required="1"/><parameter usageKind="input" name="S"/></data></component>
  <component name="t" library="core" kind="6" uid="3"><targets><datapoint pos="0" key="2"/></targets><data><input datatype="string" required="1"/><parameter usageKind="input" name="T"/></data></component>
  <component name="edi" library="text" kind="16" uid="4"><properties DynamicFilenames="1"/><data><root><entry name="FileInstance" inpkey="10"><entry name="document"><entry name="DOC"><entry name="ABC"><entry name="Value" outkey="11"/></entry></entry></entry></entry></root><text type="edi" kind="EDIHL7" config="hl7.Config" encoding="1" inputinstance="in.hl7"/></data></component>
  <component name="out" library="json" kind="31" uid="5"><properties XSLTDefaultOutput="1" DynamicFilenames="1"/><data><root><entry name="FileInstance" inpkey="20"><entry name="document"><entry name="root"><entry name="object"><entry name="parcelCode" type="json-property"><entry name="string" inpkey="21"/></entry></entry></entry></entry></entry></root><json schema="report.schema.json"/></data></component>
</children></structure><connections><edge from="1" to="10"/><edge from="2" to="20"/><edge from="11" to="21"/></connections></component></mapping>"#,
    )?;
    let mut diag = None;
    let err = mfd::import_filename_document_with_diagnostic(
        &hl7_mfd,
        &mfd::ImportOptions::default(),
        &mut diag,
    )
    .err()
    .ok_or("expected HL7 encoding refusal")?;
    assert!(
        err.to_string().contains("code `1` is not supported"),
        "{err}"
    );
    let diag_json = serde_json::to_value(diag.expect("expected HL7 diagnostic"))?;
    assert_eq!(diag_json["format"], "hl7");
    assert_eq!(diag_json["unsupported_declarations"], json!(["encoding"]));
    Ok(())
}

#[test]
fn negative_refusal_controls_for_conditional_gates_comments_lineend_and_lookup_overrides()
-> TestResult {
    let dir = TempDir::new("mfd-file-instance-negatives")?;
    write_synthetic_schemas(dir.path())?;
    let base = conditional_multi_source_json_to_edi_design();

    let mutations: Vec<(&str, String, &str)> = vec![
        // 1. Source if-else whose gate filter has no kind=18 exception on its false branch.
        (
            "source_gate_without_exception",
            base.replace(r#"<edge from="206" to="207"/>"#, ""),
            "ValidatedDispatch",
        ),
        // 2. Source if-else with connected else branch (not a pure fail-closed guard).
        (
            "source_gate_with_connected_else",
            base.replace(
                r#"<edge from="11" to="210"/>"#,
                r#"<edge from="11" to="210"/><edge from="12" to="211"/>"#,
            ),
            "ValidatedDispatch",
        ),
        // 3. Source if-else whose gate filter value is constant(false) instead of constant(true).
        (
            "source_gate_const_false",
            base.replace(
                r#"<constant value="true" datatype="boolean"/>"#,
                r#"<constant value="false" datatype="boolean"/>"#,
            ),
            "ValidatedDispatch",
        ),
        // 4. Source if-else whose `then` branch reads source body data.
        (
            "source_gate_then_reads_source_body",
            base.replace(
                r#"<edge from="11" to="210"/>"#,
                r#"<edge from="111" to="210"/>"#,
            ),
            "ValidatedDispatch",
        ),
        // 5. Malformed comment with unexpected attribute.
        (
            "malformed_comment_attribute",
            base.replace(
                r#"<comment><text>Raw dispatch source for status guard</text></comment>"#,
                r#"<comment lang="en"><text>Raw dispatch source for status guard</text></comment>"#,
            ),
            "RawDispatch",
        ),
        // 6. Malformed comment with unknown child element.
        (
            "malformed_comment_child",
            base.replace(
                r#"<comment><text>Secondary catalog reference</text></comment>"#,
                r#"<comment><note>x</note></comment>"#,
            ),
            "AuditCatalogRef",
        ),
        // 7. Duplicate comment elements inside <data>.
        (
            "duplicate_comment",
            base.replace(
                r#"<comment><text>Catalog reference lookup data</text></comment>"#,
                r#"<comment><text>a</text></comment><comment><text>b</text></comment>"#,
            ),
            "CatalogRef",
        ),
        // 8. Unsupported EDI lineend="0" (CRLF/default) on <text>.
        (
            "unsupported_edi_text_lineend_0",
            base.replace(
                r#"config="Envelope.Config" lineend="1""#,
                r#"config="Envelope.Config" lineend="0""#,
            ),
            "OutboundEdi",
        ),
        // 9. Unsupported EDI lineend="2" (CR) on <settings>.
        (
            "unsupported_edi_settings_lineend_2",
            base.replace(
                r#"requestacknowledgement="true" lineend="1""#,
                r#"requestacknowledgement="true" lineend="2""#,
            ),
            "OutboundEdi",
        ),
        // 10. Repeating JSON lookup variable with first-items count != 1.
        (
            "lookup_first_items_count_2",
            base.replace(
                r#"<constant value="1" datatype="decimal"/>"#,
                r#"<constant value="2" datatype="decimal"/>"#,
            ),
            "OutboundEdi",
        ),
        // 11. Repeating JSON lookup variable with non-identity descendant input.
        (
            "lookup_non_identity_descendant",
            base.replace(
                r#"<edge from="124" to="424"/>"#,
                r#"<edge from="24" to="424"/>"#,
            ),
            "OutboundEdi",
        ),
        // 12. Target outer filter whose on-false branch is connected (not unused).
        (
            "target_outer_filter_on_false_connected",
            base.replace(
                r#"<targets><datapoint pos="0" key="658"/><datapoint pos="1"/></targets>"#,
                r#"<targets><datapoint pos="0" key="658"/><datapoint pos="1" key="659"/></targets>"#,
            )
            .replace(
                r#"<edge from="658" to="700"/>"#,
                r#"<edge from="658" to="700"/><edge from="659" to="211"/>"#,
            ),
            "OutboundEdi",
        ),
    ];

    for (label, text, expected_component) in mutations {
        let path = dir.path().join(format!("{label}.mfd"));
        std::fs::write(&path, &text)?;
        let imported = mfd::import(&path)?;
        assert!(
            imported.warnings.iter().any(|w| {
                w.contains(expected_component) && w.contains("has connected FileInstance")
            }),
            "case `{label}` expected FileInstance refusal for `{expected_component}`, got warnings: {:?}",
            imported.warnings
        );
    }

    // Source-body-dependent plain if-else (no exception gate) on primary source must refuse.
    let bad_source_if = direct_if_else_source_design()
        .replace(r#"<edge from="1" to="6"/>"#, r#"<edge from="21" to="6"/>"#);
    let bad_path = dir.path().join("source-body-ifelse.mfd");
    std::fs::write(&bad_path, &bad_source_if)?;
    let imported = mfd::import(&bad_path)?;
    assert!(
        imported.warnings.iter().any(
            |w| w.contains("`src`") && w.contains("has connected FileInstance input port `20`")
        ),
        "source-body if-else must refuse: {:?}",
        imported.warnings
    );
    assert!(imported.project.source_options.endpoint_filename.is_none());

    // Non-X12 (HL7) with lineend="1" must refuse in multi-endpoint mode.
    let hl7_lineend = dir.path().join("hl7-lineend.mfd");
    std::fs::write(
        &hl7_lineend,
        r#"<mapping version="26"><component name="defaultmap" uid="1"><structure><children>
  <component name="s" library="core" kind="6" uid="2"><targets><datapoint pos="0" key="1"/></targets><data><input datatype="string" required="1"/><parameter usageKind="input" name="S"/></data></component>
  <component name="edi" library="text" kind="16" uid="4"><properties DynamicFilenames="1"/><data><root><entry name="FileInstance" inpkey="10"><entry name="document"><entry name="DOC"><entry name="ABC"><entry name="Value" outkey="11"/></entry></entry></entry></entry></root><text type="edi" kind="EDIHL7" config="hl7.Config" encoding="1000" lineend="1" inputinstance="in.hl7"/></data></component>
  <component name="out" library="json" kind="31" uid="5"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object"><entry name="parcelCode" type="json-property"><entry name="string" inpkey="21"/></entry></entry></entry></entry></entry></root><json schema="report.schema.json"/></data></component>
</children></structure><connections><edge from="1" to="10"/><edge from="11" to="21"/></connections></component></mapping>"#,
    )?;
    let imported = mfd::import(&hl7_lineend)?;
    assert!(
        imported.warnings.iter().any(
            |w| w.contains("`edi`") && w.contains("has connected FileInstance input port `10`")
        ),
        "HL7 lineend=1 must refuse: {:?}",
        imported.warnings
    );
    Ok(())
}
