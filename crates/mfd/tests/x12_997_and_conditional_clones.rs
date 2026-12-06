use std::error::Error;
use std::path::{Path, PathBuf};

use ir::{Instance, Value};
use serde_json::{Value as JsonValue, json};
use test_support::TempDir;

fn write_x12_configs(root: &Path) -> Result<(), std::io::Error> {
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
    )?;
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
    )?;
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
    )?;
    Ok(())
}

fn write_json_notes_schema(root: &Path) -> Result<(), std::io::Error> {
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
}

fn ack_997_mfd(
    target_version: &str,
    c030_edge_data: &str,
    ak5_edge_data: &str,
    ak9_edge_data: &str,
    source_ak9_name: &str,
    with_primary_json: bool,
) -> String {
    let json_component = if with_primary_json {
        r#"
    <component name="orders_json" library="json" kind="31">
      <properties XSLTDefaultOutput="1"/>
      <data>
        <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
          <entry name="orders" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" inpkey="500">
            <entry name="orderId" type="json-property"><entry name="string" inpkey="501"/></entry>
          </entry></entry></entry></entry>
        </entry></entry></entry></entry></root>
        <json schema="notes.schema.json" outputinstance="orders.json"/>
      </data>
    </component>"#
    } else {
        ""
    };
    let json_edges = if with_primary_json {
        r#"<edge from="20" to="500"/><edge from="22" to="501"/>"#
    } else {
        ""
    };
    let ack_default = if with_primary_json {
        ""
    } else {
        r#"<properties XSLTDefaultOutput="1"/>"#
    };
    format!(
        r#"<mapping version="26"><component name="map"><structure><children>
    <component name="inbound_940" library="text" kind="16">
      <data>
        <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
          <entry name="Interchange" outkey="10">
            <entry name="Group" outkey="11">
              <entry name="Message_940" outkey="20">
                <entry name="ST" outkey="21"/>
                <entry name="W05"><entry name="F285" outkey="22"/></entry>
                <entry name="ParserErrors_Message">
                  <entry name="LoopMF_AK3" outkey="30">
                    <entry name="MF_AK3" outkey="31">
                      <entry name="F721" outkey="32"/>
                      <entry name="F719" outkey="33"/>
                      <entry name="F447" outkey="34"/>
                      <entry name="F720" outkey="35"/>
                    </entry>
                    <entry name="MF_AK4" outkey="36">
                      <entry name="C030" outkey="37"/>
                      <entry name="F725" outkey="38"/>
                      <entry name="F723" outkey="39"/>
                      <entry name="F724" outkey="40"/>
                    </entry>
                  </entry>
                  <entry name="MF_AK5" outkey="41"/>
                </entry>
              </entry>
              <entry name="ParserErrors_Group">
                <entry name="{source_ak9_name}" outkey="42"/>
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
    <component name="ack_997" library="text" kind="16">
      {ack_default}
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
                      <entry name="F447" inpkey="134"/>
                      <entry name="F720" inpkey="135"/>
                    </entry>
                    <entry name="AK4" inpkey="136">
                      <entry name="C030" inpkey="137"/>
                      <entry name="F725" inpkey="138"/>
                      <entry name="F723" inpkey="139"/>
                      <entry name="F724" inpkey="140"/>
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
          <settings interchangecontrolversionnumber="{target_version}"/>
        </text>
      </data>
    </component>{json_component}
  </children><connections>
    <edge from="10" to="110"/>
    <edge from="11" to="111"/>
    <edge from="11" to="112"/>
    <edge from="20" to="120"/>
    <edge from="21" to="121"><data type="2"/></edge>
    <edge from="30" to="130"/>
    <edge from="31" to="131"/>
    <edge from="32" to="132"/>
    <edge from="33" to="133"/>
    <edge from="34" to="134"/>
    <edge from="35" to="135"/>
    <edge from="36" to="136"/>
    <edge from="37" to="137">{c030_edge_data}</edge>
    <edge from="38" to="138"/>
    <edge from="39" to="139"/>
    <edge from="40" to="140"/>
    <edge from="41" to="141">{ak5_edge_data}</edge>
    <edge from="42" to="142">{ak9_edge_data}</edge>
    {json_edges}
  </connections></structure></component></mapping>"#
    )
}

fn conditional_clones_mfd(
    order_edge: &str,
    clone1_if_attrs: &str,
    clone1_then_source: &str,
    clone1_else_pin: &str,
) -> String {
    format!(
        r#"<mapping version="26"><component name="map"><structure><children>
    <component name="inbound_940" library="text" kind="16">
      <data>
        <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
          <entry name="Interchange">
            <entry name="Group">
              <entry name="Message_940" outkey="20">
                <entry name="W05"><entry name="F285" outkey="21"/></entry>
                <entry name="NTE" outkey="22">
                  <entry name="F363" outkey="23"/>
                  <entry name="F352" outkey="24"/>
                </entry>
              </entry>
            </entry>
          </entry>
        </entry></entry></entry></root>
        <text type="edi" kind="EDIX12" config="Envelope.Config" inputinstance="inbound.x12">
          <messages><message type="940"/></messages>
          <settings interchangecontrolversionnumber="00501"/>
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
                <entry name="object" inpkey="230" clone="1">
                  <entry name="kind" type="json-property"><entry name="string" inpkey="231"/></entry>
                  <entry name="seq" type="json-property"><entry name="string" inpkey="232"/></entry>
                  <entry name="text" type="json-property"><entry name="string" inpkey="233"/></entry>
                </entry>
              </entry></entry></entry>
            </entry></entry>
          </entry></entry></entry></entry>
        </entry></entry></entry></entry></root>
        <json schema="notes.schema.json" outputinstance="orders.json"/>
      </data>
    </component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="301"/></targets><data><constant value="GEN" datatype="string"/><wsdl/></data></component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="302"/></targets><data><constant value="PKG" datatype="string"/><wsdl/></data></component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="303"/></targets><data><constant value="SHP" datatype="string"/><wsdl/></data></component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="311"/></targets><data><constant value="GENERAL" datatype="string"/><wsdl/></data></component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="312"/></targets><data><constant value="PACK" datatype="string"/><wsdl/></data></component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="313"/></targets><data><constant value="SHIP" datatype="string"/><wsdl/></data></component>
    <component name="constant" library="core" kind="2"><targets><datapoint key="320"/></targets><data><constant value="1" datatype="integer"/></data></component>
    <component name="auto-number" library="core" kind="5">
      <sources><datapoint/><datapoint pos="1" key="321"/><datapoint pos="2" key="322"/><datapoint pos="3" key="323"/></sources>
      <targets><datapoint pos="0" key="324"/></targets>
    </component>
    <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="401"/><datapoint pos="1" key="402"/></sources><targets><datapoint pos="0" key="403"/></targets></component>
    <component name="if-else" library="core" kind="4"{clone1_if_attrs}><sources><datapoint pos="0" key="411"/><datapoint pos="1" key="412"/>{clone1_else_pin}</sources><targets><datapoint pos="0" key="413"/></targets></component>
    <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="421"/><datapoint pos="1" key="422"/></sources><targets><datapoint pos="0" key="423"/></targets></component>
    <component name="if-else" library="core" kind="4"><sources><datapoint pos="0" key="431"/><datapoint pos="1" key="432"/><datapoint/></sources><targets><datapoint pos="0" key="433"/></targets></component>
    <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="441"/><datapoint pos="1" key="442"/></sources><targets><datapoint pos="0" key="443"/></targets></component>
    <component name="if-else" library="core" kind="4"><sources><datapoint pos="0" key="451"/><datapoint pos="1" key="452"/><datapoint/></sources><targets><datapoint pos="0" key="453"/></targets></component>
  </children><connections>
    {order_edge}
    <edge from="21" to="201"/>
    <edge from="320" to="321"/><edge from="320" to="322"/><edge from="21" to="323"/>
    <edge from="23" to="401"/><edge from="301" to="402"/><edge from="403" to="411"/><edge from="{clone1_then_source}" to="412"/>
    <edge from="23" to="421"/><edge from="302" to="422"/><edge from="423" to="431"/><edge from="24" to="432"/>
    <edge from="23" to="441"/><edge from="303" to="442"/><edge from="443" to="451"/><edge from="24" to="452"/>
    <edge from="413" to="210"/><edge from="311" to="211"/><edge from="324" to="212"/><edge from="413" to="213"/>
    <edge from="433" to="220"/><edge from="312" to="221"/><edge from="324" to="222"/><edge from="433" to="223"/>
    <edge from="453" to="230"/><edge from="313" to="231"/><edge from="324" to="232"/><edge from="453" to="233"/>
  </connections></structure></component></mapping>"#
    )
}

fn populated_940_instance() -> Instance {
    let grp = |fields: Vec<(&str, Instance)>| {
        Instance::Group(
            fields
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect::<Vec<_>>()
                .into(),
        )
    };
    let s = |v: &str| Instance::Scalar(Value::String(v.into()));
    let i = |v: i64| Instance::Scalar(Value::Int(v));
    grp(vec![(
        "Interchange",
        Instance::Repeated(vec![grp(vec![(
            "Group",
            Instance::Repeated(vec![grp(vec![
                (
                    "Message_940",
                    Instance::Repeated(vec![grp(vec![
                        ("ST", grp(vec![("F143", s("940")), ("F329", s("0001"))])),
                        ("W05", grp(vec![("F285", s("ORD-1"))])),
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
                                                ("F447", s("0100")),
                                                ("F720", s("8")),
                                            ])]),
                                        ),
                                        (
                                            "MF_AK4",
                                            Instance::Repeated(vec![grp(vec![
                                                (
                                                    "C030",
                                                    grp(vec![("F722", i(3)), ("F1528", i(1))]),
                                                ),
                                                ("F725", s("285")),
                                                ("F723", s("1")),
                                                ("F724", s("BAD")),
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
    )])
}

fn run_json_output(project: &mapping::Project, wire: &str) -> Result<JsonValue, Box<dyn Error>> {
    let input = format_edi::x12::from_str(
        wire,
        &project.source,
        project.source_options.lenient_segments,
    )?;
    let output = engine::run(project, &input)?;
    Ok(serde_json::from_str(&format_json::to_string(
        &project.target,
        &output,
    )?)?)
}

fn wrap_x12_940(body_segments: &str) -> String {
    let count = body_segments.matches('~').count() + 2;
    format!(
        "ISA*00*          *00*          *ZZ*SENDER         *ZZ*RECEIVER       *261111*1200*^*00501*000000001*0*P*:~GS*OW*SENDER*RECEIVER*20261111*1200*1*X*005010~ST*940*0001~{body_segments}SE*{count}*0001~GE*1*1~IEA*1*000000001~"
    )
}

#[test]
fn virtual_parser_error_copy_all_wires_lower_cleanly_for_primary_and_extra_997_targets()
-> Result<(), Box<dyn Error>> {
    for with_primary_json in [false, true] {
        let dir = TempDir::new("x12_997_copy_all")?;
        write_x12_configs(dir.path())?;
        write_json_notes_schema(dir.path())?;
        let design = dir.join("mapping.mfd");
        std::fs::write(
            &design,
            ack_997_mfd(
                "00501",
                r#"<data type="2"/>"#,
                r#"<data type="2"/>"#,
                r#"<data type="2"/>"#,
                "MF_AK9",
                with_primary_json,
            ),
        )?;

        let imported = mfd::import_with_profile(
            &design,
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )?
        .imported;
        assert!(
            imported.warnings.is_empty(),
            "with_primary_json={with_primary_json}: {:?}",
            imported.warnings
        );
        assert!(
            engine::validate(&imported.project).is_empty(),
            "{:?}",
            engine::validate(&imported.project)
        );

        // Source schema retains trailing repeating ParserErrors branches with recovered non-repeating groups.
        let group = imported
            .project
            .source
            .child("Interchange")
            .and_then(|n| n.child("Group"))
            .unwrap();
        let ak9 = group
            .child("ParserErrors_Group")
            .and_then(|n| n.child("MF_AK9"))
            .unwrap();
        assert!(!ak9.repeating);
        assert!(ak9.child("F715").is_some() && ak9.child("F97").is_some());
        let msg_errors = group
            .child("Message_940")
            .and_then(|n| n.child("ParserErrors_Message"))
            .unwrap();
        let ak5 = msg_errors.child("MF_AK5").unwrap();
        assert!(!ak5.repeating && ak5.child("F717").is_some());
        let c030 = msg_errors
            .child("LoopMF_AK3")
            .and_then(|n| n.child("MF_AK4"))
            .and_then(|n| n.child("C030"))
            .unwrap();
        assert!(!c030.repeating && c030.child("F722").is_some() && c030.child("F1528").is_some());

        // Repeating-envelope X12 boundary admission accepts the recovered source schema.
        let program = codegen::lower(&imported.project)?;
        if !with_primary_json {
            let mut source_opts =
                codegen::X12BoundaryOptions::from_format_options(&imported.project.source_options)?;
            source_opts.envelope_profile = codegen::X12EnvelopeProfile::REPEATING_INTERCHANGES;
            codegen::prepare_x12_boundary(
                &program,
                &codegen::X12BoundaryPolicy {
                    source: Some(source_opts),
                    target: None,
                },
            )?;
        }

        // Rust and C# emitters succeed.
        let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime");
        codegen_rust::emit(
            &program,
            &codegen_rust::Options {
                package_name: "x12-997-parser-errors".into(),
                runtime_dependency: codegen_rust::RuntimeDependency::Path(
                    runtime.display().to_string(),
                ),
            },
        )?;
        codegen_csharp::emit(&program)?;

        // Execute on both clean X12 wire input and populated ParserErrors instance.
        let clean_input =
            format_edi::x12::from_str(&wrap_x12_940("W05*ORD-1~"), &imported.project.source, true)?;
        let clean_outputs = engine::run_outputs(&imported.project, &clean_input)?;
        let populated_outputs = engine::run_outputs(&imported.project, &populated_940_instance())?;

        let ack_populated = if with_primary_json {
            &populated_outputs.extras[0].instance
        } else {
            &populated_outputs.primary
        };
        let msg_997 = ack_populated
            .field("Interchange")
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .and_then(|v| v.field("Group"))
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .and_then(|v| v.field("Message_997"))
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            msg_997
                .field("AK9")
                .and_then(|n| n.field("F715"))
                .and_then(Instance::as_scalar),
            Some(&Value::String("E".into()))
        );
        assert_eq!(
            msg_997
                .field("AK9")
                .and_then(|n| n.field("F97"))
                .and_then(Instance::as_scalar),
            Some(&Value::Int(1))
        );
        let loop_ak2 = msg_997
            .field("LoopAK2")
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            loop_ak2
                .field("AK5")
                .and_then(|n| n.field("F717"))
                .and_then(Instance::as_scalar),
            Some(&Value::String("E".into()))
        );
        let c030_out = loop_ak2
            .field("LoopAK3")
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .and_then(|v| v.field("AK4"))
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .and_then(|v| v.field("C030"))
            .unwrap();
        assert_eq!(
            c030_out.field("F722").and_then(Instance::as_scalar),
            Some(&Value::Int(3))
        );
        assert_eq!(
            c030_out.field("F1528").and_then(Instance::as_scalar),
            Some(&Value::Int(1))
        );
        // Clean input produces empty LoopAK3 and absent/null AK5/AK9 fields.
        let ack_clean = if with_primary_json {
            &clean_outputs.extras[0].instance
        } else {
            &clean_outputs.primary
        };
        let clean_msg = ack_clean
            .field("Interchange")
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .and_then(|v| v.field("Group"))
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .and_then(|v| v.field("Message_997"))
            .and_then(|v| match v {
                Instance::Repeated(items) => items.first(),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            clean_msg
                .field("AK9")
                .and_then(|n| n.field("F715"))
                .and_then(Instance::as_scalar),
            Some(&Value::Null)
        );

        // Round-trip MFD export/re-import preserves zero warnings and identical results.
        if !with_primary_json {
            let exported = dir.join("roundtrip.mfd");
            let export_warnings = mfd::export(&imported.project, &exported)?;
            assert!(export_warnings.is_empty(), "{export_warnings:?}");
            let reimported = mfd::import(&exported)?;
            assert!(reimported.warnings.is_empty(), "{:?}", reimported.warnings);
            assert_eq!(
                engine::run(&reimported.project, &populated_940_instance())?,
                populated_outputs.primary
            );
        }
    }
    Ok(())
}

#[test]
fn invalid_parser_error_wires_and_short_isa12_remain_refused() -> Result<(), Box<dyn Error>> {
    let dir = TempDir::new("x12_997_refusals")?;
    write_x12_configs(dir.path())?;

    // 1. Non-copy-all edge (missing type="2") stays ignored.
    let non_copy_all = dir.join("non_copy_all.mfd");
    std::fs::write(
        &non_copy_all,
        ack_997_mfd(
            "00501",
            r#"<data type="2"/>"#,
            r#"<data type="2"/>"#,
            "",
            "MF_AK9",
            false,
        ),
    )?;
    let imported = mfd::import(&non_copy_all)?;
    assert!(
        imported.warnings.iter().any(|w| {
            w == "connection into non-repeating group `Interchange/Group/Message_997/AK9` ignored"
        }),
        "{:?}",
        imported.warnings
    );

    // 2. Mismatched segment name (MF_AK5 -> AK9) stays ignored.
    let mismatched = dir.join("mismatched.mfd");
    std::fs::write(
        &mismatched,
        ack_997_mfd(
            "00501",
            r#"<data type="2"/>"#,
            r#"<data type="2"/>"#,
            r#"<data type="2"/>"#,
            "MF_AK5",
            false,
        ),
    )?;
    let imported = mfd::import(&mismatched)?;
    assert!(
        imported.warnings.iter().any(|w| {
            w == "connection into non-repeating group `Interchange/Group/Message_997/AK9` ignored"
        }),
        "{:?}",
        imported.warnings
    );

    // 3. Invalid 4-digit ISA12 ("0501") remains refused.
    let short_isa12 = dir.join("short_isa12.mfd");
    std::fs::write(
        &short_isa12,
        ack_997_mfd(
            "0501",
            r#"<data type="2"/>"#,
            r#"<data type="2"/>"#,
            r#"<data type="2"/>"#,
            "MF_AK9",
            false,
        ),
    )?;
    let imported = mfd::import(&short_isa12)?;
    assert!(
        imported
            .warnings
            .iter()
            .any(|w| { w.contains("has invalid X12 interchange version `0501`") }),
        "{:?}",
        imported.warnings
    );
    assert!(
        mfd::import_with_profile(
            &short_isa12,
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )
        .is_err()
    );

    // 4. Compiled scalar leaf (W05/F285) copy-all into AK9 stays ignored.
    let compiled_scalar = dir.join("compiled_scalar.mfd");
    let raw = ack_997_mfd(
        "00501",
        r#"<data type="2"/>"#,
        r#"<data type="2"/>"#,
        r#"<data type="2"/>"#,
        "MF_AK9",
        false,
    )
    .replace(
        r#"<edge from="42" to="142"><data type="2"/></edge>"#,
        r#"<edge from="22" to="142"><data type="2"/></edge>"#,
    );
    std::fs::write(&compiled_scalar, raw)?;
    let imported = mfd::import(&compiled_scalar)?;
    assert!(
        imported.warnings.iter().any(|w| {
            w == "connection into non-repeating group `Interchange/Group/Message_997/AK9` ignored"
        }),
        "{:?}",
        imported.warnings
    );

    // 5. Competing target shapes on the same virtual leaf stay refused.
    let alt_dir = dir.join("alt");
    std::fs::create_dir_all(&alt_dir)?;
    write_x12_configs(&alt_dir)?;
    std::fs::write(
        alt_dir.join("997.Config"),
        r#"<Config><Format standard="X12"/><Include href="X12.Segment"/><Message><MessageType>997</MessageType>
  <Group name="Message_997" maxOccurs="unbounded">
    <Segment ref="ST"><Condition path="F143" value="997"/></Segment>
    <Segment name="AK9"><Data name="F715" type="string"/></Segment>
    <Segment ref="SE"/>
  </Group>
</Message></Config>"#,
    )?;
    let competing = dir.join("competing.mfd");
    let base = ack_997_mfd(
        "00501",
        r#"<data type="2"/>"#,
        r#"<data type="2"/>"#,
        r#"<data type="2"/>"#,
        "MF_AK9",
        false,
    );
    let extra_target = r#"
    <component name="ack_alt" library="text" kind="16">
      <data>
        <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
          <entry name="Interchange" inpkey="610">
            <entry name="Group" inpkey="611">
              <entry name="Message_997" inpkey="612">
                <entry name="AK9" inpkey="642"/>
              </entry>
            </entry>
          </entry>
        </entry></entry></entry></root>
        <text type="edi" kind="EDIX12" config="alt/Envelope.Config" outputinstance="alt.x12">
          <messages><message type="997"/></messages>
          <settings interchangecontrolversionnumber="00501"/>
        </text>
      </data>
    </component>"#;
    let competing_mfd = base
        .replace("</children>", &format!("{extra_target}</children>"))
        .replace(
            "</connections>",
            r#"<edge from="10" to="610"/><edge from="11" to="611"/><edge from="11" to="612"/><edge from="42" to="642"><data type="2"/></edge></connections>"#,
        );
    std::fs::write(&competing, competing_mfd)?;
    let imported = mfd::import(&competing)?;
    assert!(
        imported.warnings.iter().any(|w| {
            w == "connection into non-repeating group `Interchange/Group/Message_997/AK9` ignored"
        }),
        "{:?}",
        imported.warnings
    );

    Ok(())
}

#[test]
fn deeper_repeating_conditional_clones_filter_and_emit_cleanly() -> Result<(), Box<dyn Error>> {
    let dir = TempDir::new("x12_conditional_clones")?;
    write_x12_configs(dir.path())?;
    write_json_notes_schema(dir.path())?;
    let design = dir.join("mapping.mfd");
    std::fs::write(
        &design,
        conditional_clones_mfd(r#"<edge from="20" to="200"/>"#, "", "24", "<datapoint/>"),
    )?;

    let imported = mfd::import_with_profile(
        &design,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(
        engine::validate(&imported.project).is_empty(),
        "{:?}",
        engine::validate(&imported.project)
    );

    // 1. No NTE segments -> empty array.
    assert_eq!(
        run_json_output(&imported.project, &wrap_x12_940("W05*ORD-0~"))?,
        json!({"orders": [{"orderId": "ORD-0", "notes": {"entries": []}}]})
    );

    // 2. Non-matching and absent-text NTE segments are omitted; matching ones keep clone order + per-clone seq.
    let wire = wrap_x12_940(
        "W05*ORD-1~NTE*OTH*skip~NTE*PKG*pack-a~NTE*GEN*note-1~NTE*GEN~NTE*SHP*ship-a~NTE*GEN*note-2~NTE*PKG*pack-b~",
    );
    assert_eq!(
        run_json_output(&imported.project, &wire)?,
        json!({
            "orders": [{
                "orderId": "ORD-1",
                "notes": {
                    "entries": [
                        {"kind": "GENERAL", "seq": "1", "text": "note-1"},
                        {"kind": "GENERAL", "seq": "2", "text": "note-2"},
                        {"kind": "PACK", "seq": "1", "text": "pack-a"},
                        {"kind": "PACK", "seq": "2", "text": "pack-b"},
                        {"kind": "SHIP", "seq": "1", "text": "ship-a"}
                    ]
                }
            }]
        })
    );

    // Codegen lower + Rust & C# emission succeed.
    let program = codegen::lower(&imported.project)?;
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime");
    codegen_rust::emit(
        &program,
        &codegen_rust::Options {
            package_name: "x12-conditional-clones".into(),
            runtime_dependency: codegen_rust::RuntimeDependency::Path(
                runtime.display().to_string(),
            ),
        },
    )?;
    codegen_csharp::emit(&program)?;
    Ok(())
}

#[test]
fn invalid_deeper_repeating_conditional_clones_remain_refused() -> Result<(), Box<dyn Error>> {
    let dir = TempDir::new("x12_conditional_clones_refusals")?;
    write_x12_configs(dir.path())?;
    write_json_notes_schema(dir.path())?;

    let cases: &[(&str, &str, &str, &str, &str)] = &[
        (
            "priority_context",
            r#"<edge from="20" to="200"/>"#,
            r#" prioritycontext="5""#,
            "24",
            "<datapoint/>",
        ),
        (
            "structural_group_operand",
            r#"<edge from="20" to="200"/>"#,
            "",
            "22",
            "<datapoint/>",
        ),
        (
            "keyed_unconnected_else",
            r#"<edge from="20" to="200"/>"#,
            "",
            "24",
            r#"<datapoint pos="2" key="499"/>"#,
        ),
        ("uniterated_repeating_parent", "", "", "24", "<datapoint/>"),
    ];

    for (label, order_edge, if_attrs, then_source, else_pin) in cases {
        let design: PathBuf = dir.join(format!("{label}.mfd"));
        std::fs::write(
            &design,
            conditional_clones_mfd(order_edge, if_attrs, then_source, else_pin),
        )?;
        let imported = mfd::import(&design)?;
        assert!(
            imported.warnings.iter().any(|w| {
                w.starts_with(
                    "declared target clones in `orders/notes/entries` cannot prove conditional scalar presence",
                )
            }),
            "{label}: {:?}",
            imported.warnings
        );
        assert!(
            mfd::import_with_profile(
                &design,
                &mfd::ImportOptions::default(),
                mfd::ImportProfile::Executable,
            )
            .is_err(),
            "{label} must fail executable import"
        );
    }

    Ok(())
}
