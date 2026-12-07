use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use ir::{Instance, Value as IrValue};
#[cfg(feature = "codegen-tests")]
use serde_json::Value;
use serde_json::json;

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
}

impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_x12_856_configs(root: &Path) {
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
        root.join("X12.Segment"),
        r#"<Config><Format standard="X12"/><Elements>
  <Data name="F143" type="string"/>
  <Data name="F329" type="string"/>
  <Data name="F353" type="string"/>
  <Data name="F396" type="string"/>
  <Data name="F628" type="string"/>
  <Data name="F734" type="string"/>
  <Data name="F735" type="string"/>
  <Data name="F128" type="string"/>
  <Data name="F127" type="string"/>
  <Data name="F350" type="string"/>
  <Data name="F235" type="string"/>
  <Data name="F234" type="string"/>
  <Data name="F382" type="integer"/>
  <Data name="F355" type="string"/>
  <Data name="F98" type="string"/>
  <Data name="F93" type="string"/>
  <Data name="F97" type="integer"/>
  <Segment name="ST"><Data ref="F143"/><Data ref="F329"/></Segment>
  <Segment name="BSN"><Data ref="F353"/><Data ref="F396"/></Segment>
  <Segment name="N9"><Data ref="F128"/><Data ref="F127" minOccurs="0"/></Segment>
  <Segment name="N1"><Data ref="F98"/><Data ref="F93" minOccurs="0"/></Segment>
  <Segment name="HL"><Data ref="F628"/><Data ref="F734" minOccurs="0"/><Data ref="F735"/></Segment>
  <Segment name="LIN"><Data ref="F350" minOccurs="0"/><Data ref="F235"/><Data ref="F234"/></Segment>
  <Segment name="SN1"><Data ref="F350" minOccurs="0"/><Data ref="F382"/><Data ref="F355"/></Segment>
  <Segment name="REF"><Data ref="F128"/><Data ref="F127" minOccurs="0"/></Segment>
  <Segment name="SE"><Data ref="F97"/><Data ref="F329"/></Segment>
</Elements></Config>"#,
    )
    .unwrap();
    std::fs::write(
        root.join("856.Config"),
        r#"<Config><Format standard="X12"/><Include href="X12.Segment"/><Message><MessageType>856</MessageType>
  <Group name="Message_856" maxOccurs="unbounded">
    <Segment ref="ST"><Condition path="F143" value="856"/></Segment>
    <Segment ref="BSN"/>
    <Segment ref="N9" minOccurs="0" maxOccurs="unbounded"/>
    <Group name="LoopN1" minOccurs="0" maxOccurs="unbounded">
      <Segment ref="N1"/>
      <Segment ref="REF" minOccurs="0" maxOccurs="unbounded"/>
    </Group>
    <Group name="LoopHL" maxOccurs="unbounded">
      <Segment ref="HL"/>
      <Segment ref="LIN" minOccurs="0"/>
      <Segment ref="SN1" minOccurs="0"/>
      <Segment ref="REF" minOccurs="0" maxOccurs="unbounded"/>
    </Group>
    <Segment ref="SE"/>
  </Group>
</Message></Config>"#,
    )
    .unwrap();
    std::fs::write(
        root.join("dispatch.schema.json"),
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["orderCode", "unitCode", "parties", "lines"],
            "properties": {
                "orderCode": { "type": "string" },
                "unitCode": { "type": "string" },
                "parties": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["role", "name", "primaryRef", "secondaryRef"],
                        "properties": {
                            "role": { "type": "string" },
                            "name": { "type": "string" },
                            "primaryRef": { "type": "string" },
                            "secondaryRef": { "type": "string" }
                        }
                    }
                },
                "lines": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["poRef", "lineRef", "itemCode", "uom"],
                        "properties": {
                            "poRef": { "type": "string" },
                            "lineRef": { "type": "string" },
                            "itemCode": { "type": "string" },
                            "uom": { "type": "string" }
                        }
                    }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
}

fn write_combined_edi_design(root: &Path) -> PathBuf {
    write_x12_856_configs(root);
    let design = root.join("combined.mfd");
    std::fs::write(
        &design,
        r#"<mapping version="26">
  <component name="defaultmap" uid="1">
    <structure>
      <children>
        <component name="dispatch" library="json" kind="31">
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="orderCode" type="json-property"><entry name="string" outkey="10"/></entry>
              <entry name="unitCode" type="json-property"><entry name="string" outkey="11"/></entry>
              <entry name="parties" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="12">
                <entry name="role" type="json-property"><entry name="string" outkey="13"/></entry>
                <entry name="name" type="json-property"><entry name="string" outkey="14"/></entry>
                <entry name="primaryRef" type="json-property"><entry name="string" outkey="15"/></entry>
                <entry name="secondaryRef" type="json-property"><entry name="string" outkey="16"/></entry>
              </entry></entry></entry></entry>
              <entry name="lines" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="20">
                <entry name="poRef" type="json-property"><entry name="string" outkey="21"/></entry>
                <entry name="lineRef" type="json-property"><entry name="string" outkey="22"/></entry>
                <entry name="itemCode" type="json-property"><entry name="string" outkey="23"/></entry>
                <entry name="uom" type="json-property"><entry name="string" outkey="24"/></entry>
              </entry></entry></entry></entry>
            </entry></entry></entry></entry></root>
            <json schema="dispatch.schema.json" inputinstance="dispatch.json"/>
          </data>
        </component>
        <component name="outputDir" library="core" kind="6">
          <sources><datapoint/></sources>
          <targets><datapoint pos="0" key="30"/></targets>
          <data><input datatype="string"/><parameter usageKind="input" name="outputDir"/></data>
        </component>
        <component name="usageMode" library="core" kind="6">
          <sources><datapoint/></sources>
          <targets><datapoint pos="0" key="31"/></targets>
          <data><input datatype="string"/><parameter usageKind="input" name="usageMode"/></data>
        </component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="40"/></targets><data><constant value="856" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="41"/></targets><data><constant value="_" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="42"/></targets><data><constant value=".x12" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="43"/></targets><data><constant value="[Y][M,2-2][D,2-2]" datatype="string"/></data></component>
        <component name="now" library="lang" kind="5"><targets><datapoint pos="0" key="44"/></targets></component>
        <component name="format-dateTime" library="core" kind="5">
          <sources><datapoint pos="0" key="45"/><datapoint pos="1" key="46"/><datapoint/></sources>
          <targets><datapoint pos="0" key="47"/></targets>
        </component>
        <component name="concat" library="core" kind="5" growable="1" growablebasename="value">
          <sources>
            <datapoint pos="0" key="50"/><datapoint pos="1" key="51"/><datapoint pos="2" key="52"/>
            <datapoint pos="3" key="53"/><datapoint pos="4" key="54"/><datapoint pos="5" key="55"/>
            <datapoint pos="6" key="56"/>
          </sources>
          <targets><datapoint pos="0" key="57"/></targets>
        </component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="60"/></targets><data><constant value="T" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="61"/></targets><data><constant value="P" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="62"/></targets><data><constant value="TEST_ID" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="63"/></targets><data><constant value="PROD_ID" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="64"/></targets><data><constant value="" datatype="string"/></data></component>
        <component name="equal" library="core" kind="5">
          <sources><datapoint pos="0" key="160"/><datapoint pos="1" key="161"/></sources>
          <targets><datapoint pos="0" key="162"/></targets>
        </component>
        <component name="equal" library="core" kind="5">
          <sources><datapoint pos="0" key="163"/><datapoint pos="1" key="164"/></sources>
          <targets><datapoint pos="0" key="165"/></targets>
        </component>
        <component name="if-else" library="core" kind="4">
          <sources><datapoint pos="0" key="166"/><datapoint pos="1" key="167"/><datapoint pos="2" key="168"/></sources>
          <targets><datapoint pos="0" key="169"/></targets>
        </component>
        <component name="if-else" library="core" kind="4">
          <sources><datapoint pos="0" key="170"/><datapoint pos="1" key="171"/><datapoint pos="2" key="172"/></sources>
          <targets><datapoint pos="0" key="173"/></targets>
        </component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="70"/></targets><data><constant value="S2" datatype="string"/></data></component>
        <component name="guard-pair" library="custom" kind="19">
          <data>
            <root>
              <entry name="inQual" inpkey="71" componentid="901"/>
              <entry name="inValue" inpkey="72" componentid="902"/>
            </root>
            <root>
              <entry name="outQual" outkey="73" componentid="907"/>
              <entry name="outValue" outkey="74" componentid="908"/>
            </root>
          </data>
        </component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="80"/></targets><data><constant value="00" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="81"/></targets><data><constant value="S" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="82"/></targets><data><constant value="I" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="83"/></targets><data><constant value="0001" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="84"/></targets><data><constant value="MG" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="85"/></targets><data><constant value="0" datatype="integer"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="86"/></targets><data><constant value="1" datatype="integer"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="90"/></targets><data><constant value="ON" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="91"/></targets><data><constant value="BU" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="92"/></targets><data><constant value="IA" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="93"/></targets><data><constant value="DP" datatype="string"/></data></component>
        <component name="auto-number" library="core" kind="5">
          <sources><datapoint/><datapoint/><datapoint pos="2" key="87"/><datapoint/></sources>
          <targets><datapoint pos="0" key="88"/></targets>
        </component>
        <component name="edi_out" library="text" kind="16">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
              <entry name="Interchange" inpkey="200">
                <entry name="ISA" inpkey="201">
                  <entry name="ISA05" inpkey="202"/>
                  <entry name="ISA15" inpkey="203"/>
                </entry>
                <entry name="Group" inpkey="204">
                  <entry name="GS"><entry name="GS01" inpkey="205"/></entry>
                  <entry name="Message_856" inpkey="206">
                    <entry name="ST"><entry name="F329" inpkey="207"/></entry>
                    <entry name="BSN">
                      <entry name="F353" inpkey="208"/>
                      <entry name="F396" inpkey="209"/>
                    </entry>
                    <entry name="N9">
                      <entry name="F128" inpkey="250"/>
                      <entry name="F127" inpkey="251"/>
                    </entry>
                    <entry name="N9" clone="1">
                      <entry name="F128" inpkey="252"/>
                      <entry name="F127" inpkey="253"/>
                    </entry>
                    <entry name="LoopN1" inpkey="260">
                      <entry name="N1">
                        <entry name="F98" inpkey="261"/>
                        <entry name="F93" inpkey="262"/>
                      </entry>
                      <entry name="REF">
                        <entry name="F128" inpkey="263"/>
                        <entry name="F127" inpkey="264"/>
                      </entry>
                      <entry name="REF" clone="1">
                        <entry name="F128" inpkey="265"/>
                        <entry name="F127" inpkey="266"/>
                      </entry>
                    </entry>
                    <entry name="LoopHL" inpkey="210">
                      <entry name="HL">
                        <entry name="F628" inpkey="211"/>
                        <entry name="F735" inpkey="212"/>
                      </entry>
                      <entry name="REF" inpkey="220">
                        <entry name="F128" inpkey="221"/>
                        <entry name="F127" inpkey="222"/>
                      </entry>
                      <entry name="REF" clone="1"/>
                      <entry name="REF" clone="1"/>
                    </entry>
                    <entry name="LoopHL" inpkey="230" clone="1">
                      <entry name="HL">
                        <entry name="F628" inpkey="231"/>
                        <entry name="F734" inpkey="232"/>
                        <entry name="F735" inpkey="233"/>
                      </entry>
                      <entry name="LIN">
                        <entry name="F350" inpkey="234"/>
                        <entry name="F235" inpkey="235"/>
                        <entry name="F234" inpkey="236"/>
                      </entry>
                      <entry name="SN1">
                        <entry name="F350" inpkey="237"/>
                        <entry name="F382" inpkey="238"/>
                        <entry name="F355" inpkey="239"/>
                      </entry>
                      <entry name="REF"/>
                      <entry name="REF" clone="1"/>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </entry></entry></entry></root>
            <text type="edi" kind="EDIX12" config="Envelope.Config" outputinstance="notice.x12">
              <messages><message type="856"/></messages>
              <settings interchangecontrolversionnumber="00401"/>
            </text>
          </data>
        </component>
      </children>
    </structure>
    <connections>
      <edge from="44" to="45"/><edge from="43" to="46"/>
      <edge from="30" to="50"/><edge from="40" to="51"/><edge from="41" to="52"/>
      <edge from="47" to="53"/><edge from="41" to="54"/><edge from="10" to="55"/>
      <edge from="42" to="56"/>
      <edge from="60" to="160"/><edge from="31" to="161"/>
      <edge from="61" to="163"/><edge from="31" to="164"/>
      <edge from="165" to="166"/><edge from="63" to="167"/><edge from="64" to="168"/>
      <edge from="162" to="170"/><edge from="62" to="171"/><edge from="169" to="172"/>
      <edge from="70" to="71"/><edge from="173" to="72"/>
      <edge from="86" to="87"/>
      <edge from="57" to="200"/><edge from="57" to="201"/>
      <edge from="80" to="202"/><edge from="31" to="203"/>
      <edge from="57" to="204"/><edge from="80" to="205"/>
      <edge from="57" to="206"/><edge from="83" to="207"/>
      <edge from="80" to="208"/><edge from="10" to="209"/>
      <edge from="90" to="250"/><edge from="10" to="251"/>
      <edge from="91" to="252"/><edge from="11" to="253"/>
      <edge from="12" to="260"/><edge from="13" to="261"/><edge from="14" to="262"/>
      <edge from="92" to="263"/><edge from="15" to="264"/>
      <edge from="93" to="265"/><edge from="16" to="266"/>
      <edge from="10" to="210"/><edge from="10" to="211"/><edge from="81" to="212"/>
      <edge from="73" to="220"/><edge from="73" to="221"/><edge from="74" to="222"/>
      <edge from="20" to="230"/><edge from="88" to="231"/><edge from="21" to="232"/><edge from="82" to="233"/>
      <edge from="22" to="234"/><edge from="84" to="235"/><edge from="23" to="236"/>
      <edge from="22" to="237"/><edge from="85" to="238"/><edge from="24" to="239"/>
    </connections>
  </component>
  <component name="guard-pair" library="custom" uid="900" inline="1">
    <structure>
      <children>
        <component name="inQual" library="core" uid="901" kind="6">
          <sources><datapoint/></sources>
          <targets><datapoint pos="0" key="1"/></targets>
          <data><input datatype="string"/><parameter usageKind="input" name="inQual"/></data>
        </component>
        <component name="inValue" library="core" uid="902" kind="6">
          <sources><datapoint/></sources>
          <targets><datapoint pos="0" key="2"/></targets>
          <data><input datatype="string"/><parameter usageKind="input" name="inValue"/></data>
        </component>
        <component name="is-null" library="db" uid="903" kind="5">
          <sources><datapoint pos="0" key="3"/></sources>
          <targets><datapoint pos="0" key="4"/></targets>
        </component>
        <component name="empty" library="lang" uid="904" kind="5">
          <sources><datapoint pos="0" key="5"/></sources>
          <targets><datapoint pos="0" key="6"/></targets>
        </component>
        <component name="logical-or" library="core" uid="905" kind="5">
          <sources><datapoint pos="0" key="7"/><datapoint pos="1" key="8"/></sources>
          <targets><datapoint pos="0" key="9"/></targets>
        </component>
        <component name="if-else" library="core" uid="906" kind="4">
          <sources><datapoint pos="0" key="10"/><datapoint/><datapoint pos="2" key="11"/></sources>
          <targets><datapoint pos="0" key="12"/></targets>
        </component>
        <component name="outQual" library="core" uid="907" kind="7">
          <sources><datapoint pos="0" key="13"/></sources>
          <data><output datatype="string"/><parameter usageKind="output" name="outQual"/></data>
        </component>
        <component name="outValue" library="core" uid="908" kind="7">
          <sources><datapoint pos="0" key="14"/></sources>
          <data><output datatype="string"/><parameter usageKind="output" name="outValue"/></data>
        </component>
      </children>
    </structure>
    <connections>
      <edge from="1" to="11"/>
      <edge from="2" to="3"/>
      <edge from="2" to="5"/>
      <edge from="2" to="14"/>
      <edge from="4" to="7"/>
      <edge from="6" to="8"/>
      <edge from="9" to="10"/>
      <edge from="12" to="13"/>
    </connections>
  </component>
</mapping>"#,
    )
    .unwrap();
    design
}

#[cfg(feature = "codegen-tests")]
fn encode_instance(instance: &Instance) -> Value {
    match instance {
        Instance::Group(fields) => json!({
            "kind": "group",
            "fields": fields.iter().map(|(name, value)| json!({
                "name": name,
                "value": encode_instance(value),
            })).collect::<Vec<_>>(),
        }),
        Instance::Repeated(items) => json!({
            "kind": "repeated",
            "items": items.iter().map(encode_instance).collect::<Vec<_>>(),
        }),
        Instance::Scalar(value) => json!({
            "kind": "scalar",
            "value": match value {
                IrValue::Null => Value::Null,
                IrValue::String(text) => Value::String(text.clone()),
                IrValue::Int(number) => json!(number),
                IrValue::Bool(flag) => Value::Bool(*flag),
                other => panic!("unexpected scalar value in fixture: {other:?}"),
            }
        }),
        other => panic!("unexpected instance in fixture: {other:?}"),
    }
}

fn parity_cases() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    let payload = r#"{
        "orderCode": "ORD-77",
        "unitCode": "WH-01",
        "parties": [
            {"role": "WH", "name": "DEPOT-1", "primaryRef": "ACC-1", "secondaryRef": "DEPT-A"}
        ],
        "lines": [
            {"poRef": "PO-10", "lineRef": "1", "itemCode": "ITEM-A", "uom": "EA"},
            {"poRef": "PO-10", "lineRef": "2", "itemCode": "ITEM-B", "uom": "CS"}
        ]
    }"#;
    vec![
        ("test_mode_emits_ref", payload, "out/", "T"),
        ("prod_mode_emits_ref", payload, "out/", "P"),
        ("empty_mode_omits_ref", payload, "out/", "E"),
    ]
}

#[test]
fn edi_target_iteration_and_clones_emit_rust_and_csharp_and_run_in_interpreter() {
    let dir = FixtureDir::new("edi_iter_clones_emit");
    let design = write_combined_edi_design(&dir.0);
    let imported = mfd::import_with_profile(
        &design,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )
    .unwrap()
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    for (name, payload, output_dir, mode) in parity_cases() {
        let source = format_json::from_str(payload, &imported.project.source).unwrap();
        let mut params = engine::RuntimeParameters::new();
        params
            .insert("outputDir", IrValue::String(output_dir.into()))
            .unwrap();
        params
            .insert("usageMode", IrValue::String(mode.into()))
            .unwrap();
        let context = engine::ExecutionContext::new(&design)
            .with_current_datetime("2026-12-06T12:00:00")
            .with_parameters(&params);
        let out = engine::run_with_context(&imported.project, &source, &context).unwrap();
        let msg = out
            .field("Interchange")
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .and_then(|ic| ic.field("Group"))
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .and_then(|g| g.field("Message_856"))
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{name}: missing Message_856"));
        let n9s = match msg.field("N9").unwrap() {
            Instance::Repeated(items) => items,
            other => panic!("{name}: unexpected N9 {other:?}"),
        };
        assert_eq!(n9s.len(), 2, "{name}");
        let n1_refs = match msg.field("LoopN1").unwrap() {
            Instance::Repeated(items) => match items[0].field("REF").unwrap() {
                Instance::Repeated(refs) => refs,
                other => panic!("{name}: unexpected LoopN1/REF {other:?}"),
            },
            other => panic!("{name}: unexpected LoopN1 {other:?}"),
        };
        assert_eq!(n1_refs.len(), 2, "{name}");
        let hl_items = match msg.field("LoopHL").unwrap() {
            Instance::Repeated(items) => items,
            other => panic!("{name}: unexpected LoopHL {other:?}"),
        };
        assert_eq!(hl_items.len(), 3, "{name}");
        let header_refs = match hl_items[0].field("REF").unwrap() {
            Instance::Repeated(items) => items,
            other => panic!("{name}: unexpected header REF {other:?}"),
        };
        match mode {
            "T" => {
                assert_eq!(header_refs.len(), 1, "{name}");
                assert_eq!(
                    header_refs[0].field("F127").and_then(Instance::as_scalar),
                    Some(&IrValue::String("TEST_ID".into()))
                );
            }
            "P" => {
                assert_eq!(header_refs.len(), 1, "{name}");
                assert_eq!(
                    header_refs[0].field("F127").and_then(Instance::as_scalar),
                    Some(&IrValue::String("PROD_ID".into()))
                );
            }
            "E" => {
                assert!(header_refs.is_empty(), "{name}: expected omitted REF");
            }
            _ => unreachable!(),
        }
    }

    let program = codegen::lower(&imported.project).unwrap();
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime");
    codegen_rust::emit(
        &program,
        &codegen_rust::Options {
            package_name: "edi-iter-clones-emit".into(),
            runtime_dependency: codegen_rust::RuntimeDependency::Path(
                runtime.display().to_string(),
            ),
        },
    )
    .unwrap();
    codegen_csharp::emit(&program).unwrap();
}

#[cfg(feature = "codegen-tests")]
#[test]
fn edi_target_iteration_and_clones_match_interpreter_rust_and_csharp()
-> Result<(), Box<dyn std::error::Error>> {
    use std::process::Command;

    use cli::{GenerateTarget, generate_project};

    const RUST_HOST: &str = r#"use std::path::Path;

use codegen_runtime::{ExecutionContext, RuntimeParameters, parse_json};
use ferrule_generated_mapping::execute_with_context;
use ir::{Instance, Value};
use serde_json::{Value as JsonValue, json};

fn encode(instance: &Instance) -> JsonValue {
    match instance {
        Instance::Group(fields) => json!({
            "kind": "group",
            "fields": fields.iter().map(|(name, value)| json!({
                "name": name,
                "value": encode(value),
            })).collect::<Vec<_>>(),
        }),
        Instance::Repeated(items) => json!({
            "kind": "repeated",
            "items": items.iter().map(encode).collect::<Vec<_>>(),
        }),
        Instance::Scalar(value) => json!({
            "kind": "scalar",
            "value": match value {
                Value::Null => JsonValue::Null,
                Value::String(text) => JsonValue::String(text.clone()),
                Value::Int(number) => json!(number),
                Value::Bool(flag) => JsonValue::Bool(*flag),
                other => panic!("unexpected scalar: {other:?}"),
            }
        }),
        other => panic!("unexpected instance: {other:?}"),
    }
}

fn main() {
    let cases: Vec<JsonValue> =
        serde_json::from_slice(&std::fs::read("cases.json").unwrap()).unwrap();
    let source_schema = std::fs::read_to_string("source-schema.json").unwrap();
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let input = parse_json(&source_schema, case["input_json"].as_str().unwrap()).unwrap();
        let mut params = RuntimeParameters::new();
        params
            .insert(
                "outputDir",
                Value::String(case["output_dir"].as_str().unwrap().into()),
            )
            .unwrap();
        params
            .insert(
                "usageMode",
                Value::String(case["usage_mode"].as_str().unwrap().into()),
            )
            .unwrap();
        let execution = ExecutionContext::new(Path::new("combined.mfd"))
            .with_current_datetime("2026-12-06T12:00:00")
            .with_parameters(&params);
        let actual = execute_with_context(&input, &execution).unwrap();
        assert_eq!(encode(&actual), case["expected_instance"], "rust {name}");
    }
}
"#;

    const CSHARP_HOST: &str = r#"using System.Text.Json;
using System.Text.Json.Nodes;
using Ferrule.Generated;
using Ferrule.Runtime;

using var cases = JsonDocument.Parse(File.ReadAllText("cases.json"));
var sourceSchema = File.ReadAllText("source-schema.json");
foreach (var test in cases.RootElement.EnumerateArray())
{
    var name = test.GetProperty("name").GetString()!;
    var input = FerruleJson.Parse(sourceSchema, test.GetProperty("input_json").GetString()!);
    var parameters = new FerruleRuntimeParameters(new[]
    {
        new KeyValuePair<string, FerruleValue>("outputDir", FerruleValue.FromString(test.GetProperty("output_dir").GetString()!)),
        new KeyValuePair<string, FerruleValue>("usageMode", FerruleValue.FromString(test.GetProperty("usage_mode").GetString()!)),
    });
    var context = new FerruleExecutionContext(
        "combined.mfd",
        "combined.mfd",
        "2026-12-06T12:00:00",
        parameters);
    var actual = Encode(GeneratedMapping.Execute(input, context));
    var expected = JsonNode.Parse(test.GetProperty("expected_instance").GetRawText())!;
    if (!JsonNode.DeepEquals(actual, expected))
    {
        throw new Exception($"C# mismatch for {name}:\nexpected: {expected.ToJsonString()}\nactual:   {actual.ToJsonString()}");
    }
}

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

    let directory = FixtureDir::new("edi_iter_clones_parity");
    let host_target = std::env::var_os("FERRULE_CODEGEN_HOST_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| directory.0.join("cargo-target"));
    let design = write_combined_edi_design(&directory.0);
    let imported = mfd::import_with_profile(
        &design,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);

    let mut cases = Vec::new();
    for (name, payload, output_dir, mode) in parity_cases() {
        let input = format_json::from_str(payload, &imported.project.source)?;
        let mut params = engine::RuntimeParameters::new();
        params.insert("outputDir", IrValue::String(output_dir.into()))?;
        params.insert("usageMode", IrValue::String(mode.into()))?;
        let context = engine::ExecutionContext::new(&design)
            .with_current_datetime("2026-12-06T12:00:00")
            .with_parameters(&params);
        let output = engine::run_with_context(&imported.project, &input, &context)?;
        cases.push(json!({
            "name": name,
            "input_json": payload,
            "output_dir": output_dir,
            "usage_mode": mode,
            "expected_instance": encode_instance(&output),
        }));
    }

    let project_path = directory.0.join("project.json");
    std::fs::write(
        &project_path,
        mapping::project_file::encode_pretty(&imported.project)?,
    )?;
    let cases_bytes = serde_json::to_vec_pretty(&cases)?;
    let source_schema_bytes = serde_json::to_vec_pretty(&imported.project.source)?;

    // 1. Generated Rust execution parity.
    let rust_output = directory.0.join("rust");
    generate_project(
        &project_path,
        &rust_output,
        GenerateTarget::Rust {
            runtime_path: Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime"),
        },
    )?;
    let manifest_path = rust_output.join("Cargo.toml");
    let manifest = std::fs::read_to_string(&manifest_path)?;
    let dependency = |name: &str| -> Result<String, Box<dyn std::error::Error>> {
        Ok(serde_json::to_string(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../{name}"))
                .to_string_lossy()
                .replace('\\', "/"),
        )?)
    };
    std::fs::write(
        manifest_path,
        manifest.replacen(
            "\n[workspace]",
            &format!(
                "\nserde_json = {{ version = \"1\", features = [\"preserve_order\"] }}\nir = {{ path = {} }}\n\n[workspace]",
                dependency("ir")?,
            ),
            1,
        ),
    )?;
    std::fs::write(rust_output.join("cases.json"), &cases_bytes)?;
    std::fs::write(rust_output.join("source-schema.json"), &source_schema_bytes)?;
    std::fs::write(rust_output.join("src/main.rs"), RUST_HOST)?;
    let rust = Command::new("cargo")
        .args(["run", "--quiet"])
        .current_dir(&rust_output)
        .env("CARGO_BUILD_BUILD_DIR", &host_target)
        .env("CARGO_TARGET_DIR", &host_target)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env("RUSTFLAGS", "-Dwarnings")
        .output()?;
    assert!(
        rust.status.success(),
        "generated Rust failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&rust.stdout),
        String::from_utf8_lossy(&rust.stderr)
    );

    // 2. Generated C# execution parity.
    let csharp_output = directory.0.join("csharp");
    generate_project(&project_path, &csharp_output, GenerateTarget::CSharp)?;
    std::fs::write(csharp_output.join("cases.json"), &cases_bytes)?;
    std::fs::write(
        csharp_output.join("source-schema.json"),
        &source_schema_bytes,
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
    let dotnet_home = csharp_output.join(".dotnet-home");
    let nuget_packages = csharp_output.join(".nuget-packages");
    std::fs::create_dir_all(&dotnet_home)?;
    std::fs::create_dir_all(&nuget_packages)?;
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
        "generated C# failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&csharp.stdout),
        String::from_utf8_lossy(&csharp.stderr)
    );
    Ok(())
}
