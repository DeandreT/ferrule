use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use ir::{Instance, Value as IrValue};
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
}

impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_x12_configs(root: &Path) {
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
    )
    .unwrap();
    std::fs::write(
        root.join("X12.Segment"),
        r#"<Config><Format standard="X12"/><Elements>
  <Data name="F143" type="string"/>
  <Data name="F329" type="string"/>
  <Data name="F285" type="string"/>
  <Data name="F363" type="string"/>
  <Data name="F352" type="string"/>
  <Data name="F721" type="string"/>
  <Data name="F719" type="integer"/>
  <Data name="F447" type="string"/>
  <Data name="F720" type="string"/>
  <Data name="F722" type="integer"/>
  <Data name="F1528" type="integer"/>
  <Data name="F725" type="string"/>
  <Data name="F723" type="string"/>
  <Data name="F724" type="string"/>
  <Data name="F717" type="string"/>
  <Data name="F718" type="string"/>
  <Data name="F715" type="string"/>
  <Data name="F97" type="integer"/>
  <Data name="F123" type="integer"/>
  <Data name="F2" type="integer"/>
  <Data name="F716" type="string"/>
  <Composite name="C030"><Data ref="F722"/><Data ref="F1528" minOccurs="0"/></Composite>
  <Segment name="ST"><Data ref="F143"/><Data ref="F329"/></Segment>
  <Segment name="W05"><Data ref="F285"/></Segment>
  <Segment name="NTE"><Data ref="F363" minOccurs="0"/><Data ref="F352" minOccurs="0"/></Segment>
  <Segment name="AK1"><Data ref="F143"/><Data ref="F329"/></Segment>
  <Segment name="AK2"><Data ref="F143"/><Data ref="F329"/></Segment>
  <Segment name="AK3"><Data ref="F721"/><Data ref="F719"/><Data ref="F447" minOccurs="0"/><Data ref="F720" minOccurs="0"/></Segment>
  <Segment name="AK4"><Composite ref="C030"/><Data ref="F725" minOccurs="0"/><Data ref="F723"/><Data ref="F724" minOccurs="0"/></Segment>
  <Segment name="AK5"><Data ref="F717"/><Data ref="F718" minOccurs="0" mergedEntries="2"/></Segment>
  <Segment name="AK9"><Data ref="F715"/><Data ref="F97"/><Data ref="F123"/><Data ref="F2"/><Data ref="F716" minOccurs="0" mergedEntries="2"/></Segment>
  <Segment name="SE"><Data ref="F97"/><Data ref="F329"/></Segment>
</Elements></Config>"#,
    )
    .unwrap();
    std::fs::write(
        root.join("940.Config"),
        r#"<Config><Format standard="X12"/><Include href="X12.Segment"/><Message><MessageType>940</MessageType>
  <Group name="Message_940" maxOccurs="unbounded">
    <Segment ref="ST"><Condition path="F143" value="940"/></Segment>
    <Segment ref="W05"/>
    <Segment ref="NTE" minOccurs="0" maxOccurs="unbounded"/>
    <Segment ref="SE"/>
  </Group>
</Message></Config>"#,
    )
    .unwrap();
    std::fs::write(
        root.join("997.Config"),
        r#"<Config><Format standard="X12"/><Include href="X12.Segment"/><Message><MessageType>997</MessageType>
  <Group name="Message_997" maxOccurs="unbounded">
    <Segment ref="ST"><Condition path="F143" value="997"/></Segment>
    <Segment ref="AK1"/>
    <Group name="LoopAK2" minOccurs="0" maxOccurs="unbounded">
      <Segment ref="AK2"/>
      <Group name="LoopAK3" minOccurs="0" maxOccurs="unbounded">
        <Segment ref="AK3"/>
        <Segment ref="AK4" minOccurs="0" maxOccurs="99"/>
      </Group>
      <Segment ref="AK5"/>
    </Group>
    <Segment ref="AK9"/>
    <Segment ref="SE"/>
  </Group>
</Message></Config>"#,
    )
    .unwrap();
    std::fs::write(
        root.join("notes.schema.json"),
        json!({
            "type": "object",
            "properties": {
                "orders": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "orderId": {"type": "string"},
                            "notes": {
                                "type": "object",
                                "properties": {
                                    "entries": {
                                        "type": "array",
                                        "items": {
                                            "type": "object",
                                            "properties": {
                                                "kind": {"type": "string"},
                                                "seq": {"type": "string"},
                                                "text": {"type": "string"}
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
}

fn write_combined_design(root: &Path) -> PathBuf {
    write_x12_configs(root);
    let design = root.join("combined.mfd");
    std::fs::write(
        &design,
        r#"<mapping version="26"><component name="map"><structure><children>
    <component name="inbound_940" library="text" kind="16">
      <data>
        <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
          <entry name="Interchange" outkey="10">
            <entry name="Group" outkey="11">
              <entry name="Message_940" outkey="20">
                <entry name="ST" outkey="21"/>
                <entry name="W05"><entry name="F285" outkey="22"/></entry>
                <entry name="NTE">
                  <entry name="F363" outkey="23"/>
                  <entry name="F352" outkey="24"/>
                </entry>
                <entry name="ParserErrors_Message">
                  <entry name="LoopMF_AK3" outkey="30">
                    <entry name="MF_AK3" outkey="31">
                      <entry name="F721" outkey="32"/>
                      <entry name="F719" outkey="33"/>
                    </entry>
                    <entry name="MF_AK4" outkey="36">
                      <entry name="C030" outkey="37"/>
                      <entry name="F723" outkey="39"/>
                    </entry>
                  </entry>
                  <entry name="MF_AK5" outkey="41"/>
                </entry>
              </entry>
              <entry name="ParserErrors_Group">
                <entry name="MF_AK9" outkey="42"/>
              </entry>
            </entry>
          </entry>
        </entry></entry></entry></root>
        <text type="edi" kind="EDIX12" config="Envelope.Config" inputinstance="inbound.x12">
          <messages><message type="940"/></messages>
          <settings interchangecontrolversionnumber="00501" requestacknowledgement="true"/>
        </text>
      </data>
    </component>
    <component name="orders_json" library="json" kind="31">
      <properties XSLTDefaultOutput="1"/>
      <data>
        <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
          <entry name="orders" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" inpkey="200">
            <entry name="orderId" type="json-property"><entry name="string" inpkey="201"/></entry>
            <entry name="notes" type="json-property"><entry name="object">
              <entry name="entries" type="json-property"><entry name="array"><entry name="item" type="json-item">
                <entry name="object" inpkey="210">
                  <entry name="kind" type="json-property"><entry name="string" inpkey="211"/></entry>
                  <entry name="seq" type="json-property"><entry name="string" inpkey="212"/></entry>
                  <entry name="text" type="json-property"><entry name="string" inpkey="213"/></entry>
                </entry>
                <entry name="object" inpkey="220" clone="1">
                  <entry name="kind" type="json-property"><entry name="string" inpkey="221"/></entry>
                  <entry name="seq" type="json-property"><entry name="string" inpkey="222"/></entry>
                  <entry name="text" type="json-property"><entry name="string" inpkey="223"/></entry>
                </entry>
              </entry></entry></entry>
            </entry></entry>
          </entry></entry></entry></entry>
        </entry></entry></entry></entry></root>
        <json schema="notes.schema.json" outputinstance="orders.json"/>
      </data>
    </component>
    <component name="ack_997" library="text" kind="16">
      <data>
        <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
          <entry name="Interchange" inpkey="110">
            <entry name="Group" inpkey="111">
              <entry name="Message_997" inpkey="112">
                <entry name="LoopAK2" inpkey="120">
                  <entry name="AK2" inpkey="121"/>
                  <entry name="LoopAK3" inpkey="130">
                    <entry name="AK3" inpkey="131">
                      <entry name="F721" inpkey="132"/>
                      <entry name="F719" inpkey="133"/>
                    </entry>
                    <entry name="AK4" inpkey="136">
                      <entry name="C030" inpkey="137"/>
                      <entry name="F723" inpkey="139"/>
                    </entry>
                  </entry>
                  <entry name="AK5" inpkey="141"/>
                </entry>
                <entry name="AK9" inpkey="142"/>
              </entry>
            </entry>
          </entry>
        </entry></entry></entry></root>
        <text type="edi" kind="EDIX12" config="Envelope.Config" outputinstance="ack.x12">
          <messages><message type="997"/></messages>
          <settings interchangecontrolversionnumber="00501"/>
        </text>
      </data>
    </component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="301"/></targets><data><constant value="GEN" datatype="string"/><wsdl/></data></component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="302"/></targets><data><constant value="PKG" datatype="string"/><wsdl/></data></component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="311"/></targets><data><constant value="GENERAL" datatype="string"/><wsdl/></data></component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="312"/></targets><data><constant value="PACK" datatype="string"/><wsdl/></data></component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="320"/></targets><data><constant value="1" datatype="integer"/></data></component>
    <component name="auto-number" library="core" kind="5">
      <sources><datapoint/><datapoint pos="1" key="321"/><datapoint pos="2" key="322"/><datapoint pos="3" key="323"/></sources>
      <targets><datapoint pos="0" key="324"/></targets>
    </component>
    <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="401"/><datapoint pos="1" key="402"/></sources><targets><datapoint pos="0" key="403"/></targets></component>
    <component name="if-else" library="core" kind="4"><sources><datapoint pos="0" key="411"/><datapoint pos="1" key="412"/><datapoint/></sources><targets><datapoint pos="0" key="413"/></targets></component>
    <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="421"/><datapoint pos="1" key="422"/></sources><targets><datapoint pos="0" key="423"/></targets></component>
    <component name="if-else" library="core" kind="4"><sources><datapoint pos="0" key="431"/><datapoint pos="1" key="432"/><datapoint/></sources><targets><datapoint pos="0" key="433"/></targets></component>
  </children><connections>
    <edge from="20" to="200"/><edge from="22" to="201"/>
    <edge from="320" to="321"/><edge from="320" to="322"/><edge from="22" to="323"/>
    <edge from="23" to="401"/><edge from="301" to="402"/><edge from="403" to="411"/><edge from="24" to="412"/>
    <edge from="23" to="421"/><edge from="302" to="422"/><edge from="423" to="431"/><edge from="24" to="432"/>
    <edge from="413" to="210"/><edge from="311" to="211"/><edge from="324" to="212"/><edge from="413" to="213"/>
    <edge from="433" to="220"/><edge from="312" to="221"/><edge from="324" to="222"/><edge from="433" to="223"/>
    <edge from="10" to="110"/><edge from="11" to="111"/><edge from="11" to="112"/><edge from="20" to="120"/>
    <edge from="21" to="121"><data type="2"/></edge>
    <edge from="30" to="130"/><edge from="31" to="131"/><edge from="32" to="132"/><edge from="33" to="133"/>
    <edge from="36" to="136"/><edge from="37" to="137"><data type="2"/></edge><edge from="39" to="139"/>
    <edge from="41" to="141"><data type="2"/></edge>
    <edge from="42" to="142"><data type="2"/></edge>
  </connections></structure></component></mapping>"#,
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

fn parity_inputs() -> Vec<(&'static str, Instance)> {
    let grp = |fields: Vec<(&str, Instance)>| {
        Instance::Group(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect::<Vec<_>>()
                .into(),
        )
    };
    let s = |v: &str| Instance::Scalar(IrValue::String(v.into()));
    let i = |v: i64| Instance::Scalar(IrValue::Int(v));

    let clean = grp(vec![(
        "Interchange",
        Instance::Repeated(vec![grp(vec![(
            "Group",
            Instance::Repeated(vec![grp(vec![
                (
                    "Message_940",
                    Instance::Repeated(vec![grp(vec![
                        ("ST", grp(vec![("F143", s("940")), ("F329", s("0001"))])),
                        ("W05", grp(vec![("F285", s("ORD-CLEAN"))])),
                        (
                            "NTE",
                            Instance::Repeated(vec![
                                grp(vec![("F363", s("OTH")), ("F352", s("skip"))]),
                                grp(vec![("F363", s("GEN"))]),
                            ]),
                        ),
                        ("ParserErrors_Message", Instance::Repeated(vec![])),
                    ])]),
                ),
                ("ParserErrors_Group", Instance::Repeated(vec![])),
            ])]),
        )])]),
    )]);

    let populated = grp(vec![(
        "Interchange",
        Instance::Repeated(vec![grp(vec![(
            "Group",
            Instance::Repeated(vec![grp(vec![
                (
                    "Message_940",
                    Instance::Repeated(vec![grp(vec![
                        ("ST", grp(vec![("F143", s("940")), ("F329", s("0002"))])),
                        ("W05", grp(vec![("F285", s("ORD-POP"))])),
                        (
                            "NTE",
                            Instance::Repeated(vec![
                                grp(vec![("F363", s("PKG")), ("F352", s("pack-1"))]),
                                grp(vec![("F363", s("GEN")), ("F352", s("note-1"))]),
                                grp(vec![("F363", s("GEN")), ("F352", s("note-2"))]),
                            ]),
                        ),
                        (
                            "ParserErrors_Message",
                            Instance::Repeated(vec![grp(vec![
                                (
                                    "LoopMF_AK3",
                                    Instance::Repeated(vec![grp(vec![
                                        (
                                            "MF_AK3",
                                            Instance::Repeated(vec![grp(vec![
                                                ("F721", s("W05")),
                                                ("F719", i(2)),
                                            ])]),
                                        ),
                                        (
                                            "MF_AK4",
                                            Instance::Repeated(vec![grp(vec![
                                                (
                                                    "C030",
                                                    grp(vec![("F722", i(3)), ("F1528", i(1))]),
                                                ),
                                                ("F723", s("1")),
                                            ])]),
                                        ),
                                    ])]),
                                ),
                                ("MF_AK5", grp(vec![("F717", s("E")), ("F718", s("5"))])),
                            ])]),
                        ),
                    ])]),
                ),
                (
                    "ParserErrors_Group",
                    Instance::Repeated(vec![grp(vec![(
                        "MF_AK9",
                        grp(vec![
                            ("F715", s("E")),
                            ("F97", i(1)),
                            ("F123", i(1)),
                            ("F2", i(0)),
                            ("F716", s("5")),
                        ]),
                    )])]),
                ),
            ])]),
        )])]),
    )]);

    vec![
        ("clean_and_absent_note", clean),
        ("populated_notes_and_997", populated),
    ]
}

#[test]
fn x12_997_and_conditional_clones_emit_rust_and_csharp_and_run_in_interpreter() {
    let dir = FixtureDir::new("x12_997_cond_clones_emit");
    let design = write_combined_design(&dir.0);
    let imported = mfd::import_with_profile(
        &design,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )
    .unwrap()
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    let inputs = parity_inputs();
    let clean_out = engine::run_outputs(&imported.project, &inputs[0].1).unwrap();
    let clean_json: Value = serde_json::from_str(
        &format_json::to_string(&imported.project.target, &clean_out.primary).unwrap(),
    )
    .unwrap();
    assert_eq!(
        clean_json,
        json!({"orders": [{"orderId": "ORD-CLEAN", "notes": {"entries": []}}]})
    );

    let pop_out = engine::run_outputs(&imported.project, &inputs[1].1).unwrap();
    let pop_json: Value = serde_json::from_str(
        &format_json::to_string(&imported.project.target, &pop_out.primary).unwrap(),
    )
    .unwrap();
    assert_eq!(
        pop_json,
        json!({
            "orders": [{
                "orderId": "ORD-POP",
                "notes": {
                    "entries": [
                        {"kind": "GENERAL", "seq": "1", "text": "note-1"},
                        {"kind": "GENERAL", "seq": "2", "text": "note-2"},
                        {"kind": "PACK", "seq": "1", "text": "pack-1"}
                    ]
                }
            }]
        })
    );

    let program = codegen::lower(&imported.project).unwrap();
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime");
    codegen_rust::emit(
        &program,
        &codegen_rust::Options {
            package_name: "x12-997-cond-clones-emit".into(),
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
fn x12_997_and_conditional_clones_match_interpreter_rust_and_csharp()
-> Result<(), Box<dyn std::error::Error>> {
    use std::process::Command;

    use cli::{GenerateTarget, generate_project};

    const RUST_HOST: &str = r#"use codegen_runtime::serialize_json;
use ferrule_generated_mapping::execute_outputs;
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
        "scalar" => Instance::Scalar(match &node["value"] {
            JsonValue::Null => Value::Null,
            JsonValue::String(text) => Value::String(text.clone()),
            JsonValue::Number(num) => Value::Int(num.as_i64().unwrap()),
            JsonValue::Bool(flag) => Value::Bool(*flag),
            _ => panic!("unsupported scalar"),
        }),
        other => panic!("unsupported kind: {other}"),
    }
}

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
    let target_schema = std::fs::read_to_string("target-schema.json").unwrap();
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let input = decode(&case["instance"]);
        let outputs = execute_outputs(&input).unwrap();
        let actual_json: JsonValue =
            serde_json::from_str(&serialize_json(&target_schema, &outputs.primary).unwrap())
                .unwrap();
        assert_eq!(actual_json, case["expected_primary_json"], "rust primary {name}");
        assert_eq!(
            encode(&outputs.extras[0].instance),
            case["expected_ack_instance"],
            "rust ack {name}"
        );
    }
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
    var input = Decode(test.GetProperty("instance"));
    var outputs = GeneratedMapping.ExecuteOutputs(input);
    var expectedJson = JsonNode.Parse(test.GetProperty("expected_primary_json").GetRawText())!;
    var actualJson = JsonNode.Parse(FerruleJson.Serialize(targetSchema, outputs.Primary))!;
    if (!JsonNode.DeepEquals(actualJson, expectedJson))
    {
        throw new Exception($"Primary JSON mismatch for {name}:\nexpected: {expectedJson.ToJsonString()}\nactual:   {actualJson.ToJsonString()}");
    }
    var expectedAck = JsonNode.Parse(test.GetProperty("expected_ack_instance").GetRawText())!;
    var actualAck = Encode(outputs.Extras[0].Instance);
    if (!JsonNode.DeepEquals(actualAck, expectedAck))
    {
        throw new Exception($"Ack instance mismatch for {name}:\nexpected: {expectedAck.ToJsonString()}\nactual:   {actualAck.ToJsonString()}");
    }
}

static FerruleInstance Decode(JsonElement node) => node.GetProperty("kind").GetString() switch
{
    "group" => new FerruleGroup(node.GetProperty("fields").EnumerateArray().Select(field =>
        new FerruleField(field.GetProperty("name").GetString()!, Decode(field.GetProperty("value"))))),
    "repeated" => new FerruleRepeated(node.GetProperty("items").EnumerateArray().Select(Decode)),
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

    let directory = FixtureDir::new("x12_997_cond_clones_parity");
    let host_target = std::env::var_os("FERRULE_CODEGEN_HOST_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| directory.0.join("cargo-target"));
    let design = write_combined_design(&directory.0);
    let imported = mfd::import_with_profile(
        &design,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);

    let mut cases = Vec::new();
    for (name, input) in parity_inputs() {
        let outputs = engine::run_outputs(&imported.project, &input)?;
        let primary_json: Value = serde_json::from_str(&format_json::to_string(
            &imported.project.target,
            &outputs.primary,
        )?)?;
        cases.push(json!({
            "name": name,
            "instance": encode_instance(&input),
            "expected_primary_json": primary_json,
            "expected_ack_instance": encode_instance(&outputs.extras[0].instance),
        }));
    }

    let project_path = directory.0.join("project.json");
    std::fs::write(
        &project_path,
        mapping::project_file::encode_pretty(&imported.project)?,
    )?;
    let cases_bytes = serde_json::to_vec_pretty(&cases)?;
    let target_schema_bytes = serde_json::to_vec_pretty(&imported.project.target)?;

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
    std::fs::write(rust_output.join("target-schema.json"), &target_schema_bytes)?;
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
