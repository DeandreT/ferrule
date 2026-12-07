use std::error::Error;
use std::path::Path;

use ir::Value;
use mapping::{Scope, ScopeIteration};
use serde_json::json;
use test_support::TempDir;

fn write_x12_856_configs(root: &Path) -> Result<(), std::io::Error> {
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
    )?;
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
  <Data name="F97" type="integer"/>
  <Segment name="ST"><Data ref="F143"/><Data ref="F329"/></Segment>
  <Segment name="BSN"><Data ref="F353"/><Data ref="F396"/></Segment>
  <Segment name="HL"><Data ref="F628"/><Data ref="F734" minOccurs="0"/><Data ref="F735"/></Segment>
  <Segment name="LIN"><Data ref="F350" minOccurs="0"/><Data ref="F235"/><Data ref="F234"/></Segment>
  <Segment name="SN1"><Data ref="F350" minOccurs="0"/><Data ref="F382"/><Data ref="F355"/></Segment>
  <Segment name="REF"><Data ref="F128"/><Data ref="F127" minOccurs="0"/></Segment>
  <Segment name="N9"><Data ref="F128"/><Data ref="F127" minOccurs="0"/></Segment>
  <Segment name="SE"><Data ref="F97"/><Data ref="F329"/></Segment>
</Elements></Config>"#,
    )?;
    std::fs::write(
        root.join("856.Config"),
        r#"<Config><Format standard="X12"/><Include href="X12.Segment"/><Message><MessageType>856</MessageType>
  <Group name="Message_856" maxOccurs="unbounded">
    <Segment ref="ST"><Condition path="F143" value="856"/></Segment>
    <Segment ref="BSN"/>
    <Segment ref="N9" minOccurs="0" maxOccurs="unbounded"/>
    <Group name="LoopHL" maxOccurs="unbounded">
      <Segment ref="HL"/>
      <Segment ref="LIN" minOccurs="0"/>
      <Segment ref="SN1" minOccurs="0"/>
      <Segment ref="REF" minOccurs="0" maxOccurs="unbounded"/>
    </Group>
    <Segment ref="SE"/>
  </Group>
</Message></Config>"#,
    )?;
    Ok(())
}

fn write_dispatch_schema(
    root: &Path,
    order_required: bool,
    order_nullable: bool,
) -> Result<(), std::io::Error> {
    let order_type = if order_nullable {
        json!(["string", "null"])
    } else {
        json!("string")
    };
    let required = if order_required {
        json!(["orderCode", "unitCode", "lines"])
    } else {
        json!(["unitCode", "lines"])
    };
    std::fs::write(
        root.join("dispatch.schema.json"),
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": required,
            "properties": {
                "orderCode": { "type": order_type },
                "unitCode": { "type": "string" },
                "optionalNote": { "type": "string" },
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
                },
                "tags": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["label"],
                        "properties": {
                            "label": { "type": "string" }
                        }
                    }
                }
            }
        })
        .to_string(),
    )
}

const GUARD_PAIR_UDF: &str = r#"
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
  </component>"#;

fn find_scope<'a>(root: &'a Scope, path: &[&str]) -> Option<&'a Scope> {
    let mut current = root;
    for field in path {
        current = current
            .children
            .iter()
            .find(|child| child.target_field == *field)?;
    }
    Some(current)
}

fn envelope_and_sparse_ref_mfd(extra_ref_clone_xml: &str, extra_edges: &str) -> String {
    format!(
        r#"<mapping version="26">
  <component name="defaultmap" uid="1">
    <structure>
      <children>
        <component name="dispatch" library="json" kind="31">
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="orderCode" type="json-property"><entry name="string" outkey="10"/></entry>
              <entry name="unitCode" type="json-property"><entry name="string" outkey="11"/></entry>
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
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="61"/></targets><data><constant value="TEST_ID" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="62"/></targets><data><constant value="" datatype="string"/></data></component>
        <component name="equal" library="core" kind="5">
          <sources><datapoint pos="0" key="63"/><datapoint pos="1" key="64"/></sources>
          <targets><datapoint pos="0" key="65"/></targets>
        </component>
        <component name="if-else" library="core" kind="4">
          <sources><datapoint pos="0" key="66"/><datapoint pos="1" key="67"/><datapoint pos="2" key="68"/></sources>
          <targets><datapoint pos="0" key="69"/></targets>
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
                    <entry name="LoopHL" inpkey="210">
                      <entry name="HL">
                        <entry name="F628" inpkey="211"/>
                        <entry name="F735" inpkey="212"/>
                      </entry>
                      <entry name="REF" inpkey="220">
                        <entry name="F128" inpkey="221"/>
                        <entry name="F127" inpkey="222"/>
                      </entry>
                      {extra_ref_clone_xml}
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
      <edge from="60" to="63"/><edge from="31" to="64"/>
      <edge from="65" to="66"/><edge from="61" to="67"/><edge from="62" to="68"/>
      <edge from="70" to="71"/><edge from="69" to="72"/>
      <edge from="86" to="87"/>
      <edge from="57" to="200"/><edge from="57" to="201"/>
      <edge from="80" to="202"/><edge from="31" to="203"/>
      <edge from="57" to="204"/><edge from="80" to="205"/>
      <edge from="57" to="206"/><edge from="83" to="207"/>
      <edge from="80" to="208"/><edge from="10" to="209"/>
      <edge from="10" to="210"/><edge from="10" to="211"/><edge from="81" to="212"/>
      <edge from="73" to="220"/><edge from="73" to="221"/><edge from="74" to="222"/>
      <edge from="20" to="230"/><edge from="88" to="231"/><edge from="21" to="232"/><edge from="82" to="233"/>
      <edge from="22" to="234"/><edge from="84" to="235"/><edge from="23" to="236"/>
      <edge from="22" to="237"/><edge from="85" to="238"/><edge from="24" to="239"/>
      {extra_edges}
    </connections>
  </component>
  {GUARD_PAIR_UDF}
</mapping>"#
    )
}

#[test]
fn edi_envelope_singular_feeds_and_sole_connected_sparse_ref_clone_lower_cleanly()
-> Result<(), Box<dyn Error>> {
    let dir = TempDir::new("edi_iter_and_sparse_ref")?;
    write_x12_856_configs(dir.path())?;
    write_dispatch_schema(dir.path(), false, false)?;
    let design = dir.path().join("mapping.mfd");
    std::fs::write(
        &design,
        envelope_and_sparse_ref_mfd(r#"<entry name="REF" clone="1"/>"#, ""),
    )?;

    let imported = mfd::import_with_profile(
        &design,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    // Envelope, ISA, Group, and Message_856 all lower to OptionalPresence.
    for path in [
        &["Interchange"][..],
        &["Interchange", "ISA"][..],
        &["Interchange", "Group"][..],
        &["Interchange", "Group", "Message_856"][..],
    ] {
        let scope = find_scope(&imported.project.root, path).expect("envelope scope");
        assert!(
            matches!(scope.iteration, ScopeIteration::OptionalPresence { .. }),
            "expected OptionalPresence at {path:?}, found {:?}",
            scope.iteration
        );
    }

    // LoopHL concatenates two segments; segment 0 owns REF with OptionalPresence, segment 1 has no REF.
    let loop_hl = find_scope(
        &imported.project.root,
        &["Interchange", "Group", "Message_856", "LoopHL"],
    )
    .expect("LoopHL scope");
    let segments: Vec<_> = loop_hl
        .concatenated()
        .expect("concatenated LoopHL")
        .iter()
        .collect();
    assert_eq!(segments.len(), 2);
    let seg0_ref = segments[0]
        .children
        .iter()
        .find(|child| child.target_field == "REF")
        .expect("segment 0 REF");
    assert!(matches!(
        seg0_ref.iteration,
        ScopeIteration::OptionalPresence { .. }
    ));
    assert!(
        !segments[1]
            .children
            .iter()
            .any(|child| child.target_field == "REF")
    );

    let run_case = |json_text: &str, mode: &str| -> Result<ir::Instance, Box<dyn Error>> {
        let source = format_json::from_str(json_text, &imported.project.source)?;
        let mut params = engine::RuntimeParameters::new();
        params.insert("outputDir", Value::String("out/".into()))?;
        params.insert("usageMode", Value::String(mode.into()))?;
        let context = engine::ExecutionContext::new(&design)
            .with_current_datetime("2026-12-06T12:00:00")
            .with_parameters(&params);
        Ok(engine::run_with_context(
            &imported.project,
            &source,
            &context,
        )?)
    };

    // Present orderCode + usageMode="T" -> 1 Interchange, REF*S2*TEST_ID emitted in header LoopHL.
    let present = run_case(
        r#"{"orderCode":"ORD-100","unitCode":"U1","lines":[{"poRef":"PO-1","lineRef":"1","itemCode":"SKU-A","uom":"EA"}]}"#,
        "T",
    )?;
    let interchanges = present
        .field("Interchange")
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => Some(items),
            _ => None,
        })
        .expect("Interchange repeated");
    assert_eq!(interchanges.len(), 1);
    let hl_items = interchanges[0]
        .field("Group")
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => items.first(),
            _ => None,
        })
        .and_then(|g| g.field("Message_856"))
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => items.first(),
            _ => None,
        })
        .and_then(|m| m.field("LoopHL"))
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => Some(items),
            _ => None,
        })
        .expect("LoopHL items");
    assert_eq!(hl_items.len(), 2);
    let refs = hl_items[0]
        .field("REF")
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => Some(items),
            _ => None,
        })
        .expect("header REF repeated");
    assert_eq!(refs.len(), 1);
    assert_eq!(
        refs[0].field("F128").and_then(ir::Instance::as_scalar),
        Some(&Value::String("S2".into()))
    );
    assert_eq!(
        refs[0].field("F127").and_then(ir::Instance::as_scalar),
        Some(&Value::String("TEST_ID".into()))
    );

    // Present orderCode + usageMode="P" -> guard-pair receives empty string -> REF omitted (0 items).
    let omitted_ref = run_case(
        r#"{"orderCode":"ORD-100","unitCode":"U1","lines":[{"poRef":"PO-1","lineRef":"1","itemCode":"SKU-A","uom":"EA"}]}"#,
        "P",
    )?;
    let hl_items_p = omitted_ref
        .field("Interchange")
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => items.first(),
            _ => None,
        })
        .and_then(|ic| ic.field("Group"))
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => items.first(),
            _ => None,
        })
        .and_then(|g| g.field("Message_856"))
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => items.first(),
            _ => None,
        })
        .and_then(|m| m.field("LoopHL"))
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => Some(items),
            _ => None,
        })
        .expect("LoopHL items");
    let refs_p = hl_items_p[0]
        .field("REF")
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => Some(items),
            _ => None,
        })
        .expect("header REF repeated");
    assert!(refs_p.is_empty(), "empty UDF value must omit REF");

    // Absent optional orderCode -> strict concat presence gate emits 0 Interchanges.
    let absent_order = run_case(
        r#"{"unitCode":"U1","lines":[{"poRef":"PO-1","lineRef":"1","itemCode":"SKU-A","uom":"EA"}]}"#,
        "T",
    )?;
    let interchanges_absent = absent_order
        .field("Interchange")
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => Some(items),
            _ => None,
        })
        .expect("Interchange repeated");
    assert!(
        interchanges_absent.is_empty(),
        "absent concat operand must suppress Interchange"
    );
    Ok(())
}

#[test]
fn edi_multiple_driven_ref_clones_and_implicit_enclosing_clones_lower_cleanly()
-> Result<(), Box<dyn Error>> {
    let dir = TempDir::new("edi_multi_and_implicit_clones")?;
    write_x12_856_configs(dir.path())?;
    write_dispatch_schema(dir.path(), true, false)?;

    // 1. Two driven REF clones inside concatenated LoopHL segment 0.
    let multi_ref_design = dir.path().join("multi-ref.mfd");
    let second_ref = r#"
                      <entry name="REF" inpkey="223" clone="1">
                        <entry name="F128" inpkey="224"/>
                        <entry name="F127" inpkey="225"/>
                      </entry>"#;
    let extra_edges =
        r#"<edge from="73" to="223"/><edge from="84" to="224"/><edge from="11" to="225"/>"#;
    std::fs::write(
        &multi_ref_design,
        envelope_and_sparse_ref_mfd(second_ref, extra_edges),
    )?;
    let imported = mfd::import_with_profile(
        &multi_ref_design,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    // 2. Implicit enclosing-frame clones on X12 N9 (JSON root) and LoopHL/REF (JSON array)
    //    beneath an OptionalPresence EDI envelope.
    let implicit_design = dir.path().join("implicit-clones.mfd");
    std::fs::write(
        &implicit_design,
        r#"<mapping version="26">
  <component name="defaultmap" uid="1">
    <structure>
      <children>
        <component name="dispatch" library="json" kind="31">
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="orderCode" type="json-property"><entry name="string" outkey="10"/></entry>
              <entry name="unitCode" type="json-property"><entry name="string" outkey="11"/></entry>
              <entry name="lines" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="20">
                <entry name="poRef" type="json-property"><entry name="string" outkey="21"/></entry>
                <entry name="lineRef" type="json-property"><entry name="string" outkey="22"/></entry>
              </entry></entry></entry></entry>
            </entry></entry></entry></entry></root>
            <json schema="dispatch.schema.json" inputinstance="dispatch.json"/>
          </data>
        </component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="40"/></targets><data><constant value="PREFIX_" datatype="string"/></data></component>
        <component name="concat" library="core" kind="5">
          <sources><datapoint pos="0" key="41"/><datapoint pos="1" key="42"/></sources>
          <targets><datapoint pos="0" key="43"/></targets>
        </component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="50"/></targets><data><constant value="ON" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="51"/></targets><data><constant value="BU" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="52"/></targets><data><constant value="PO" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="53"/></targets><data><constant value="LN" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="54"/></targets><data><constant value="00" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="55"/></targets><data><constant value="I" datatype="string"/></data></component>
        <component name="edi_out" library="text" kind="16">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
              <entry name="Interchange" inpkey="200">
                <entry name="Group" inpkey="201">
                  <entry name="Message_856" inpkey="202">
                    <entry name="BSN"><entry name="F353" inpkey="203"/><entry name="F396" inpkey="204"/></entry>
                    <entry name="N9"><entry name="F128" inpkey="210"/><entry name="F127" inpkey="211"/></entry>
                    <entry name="N9" clone="1"><entry name="F128" inpkey="212"/><entry name="F127" inpkey="213"/></entry>
                    <entry name="LoopHL" inpkey="220">
                      <entry name="HL"><entry name="F628" inpkey="221"/><entry name="F735" inpkey="222"/></entry>
                      <entry name="REF"><entry name="F128" inpkey="223"/><entry name="F127" inpkey="224"/></entry>
                      <entry name="REF" clone="1"><entry name="F128" inpkey="225"/><entry name="F127" inpkey="226"/></entry>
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
      <edge from="40" to="41"/><edge from="10" to="42"/>
      <edge from="43" to="200"/><edge from="43" to="201"/><edge from="43" to="202"/>
      <edge from="54" to="203"/><edge from="10" to="204"/>
      <edge from="50" to="210"/><edge from="10" to="211"/>
      <edge from="51" to="212"/><edge from="11" to="213"/>
      <edge from="20" to="220"/><edge from="22" to="221"/><edge from="55" to="222"/>
      <edge from="52" to="223"/><edge from="21" to="224"/>
      <edge from="53" to="225"/><edge from="22" to="226"/>
    </connections>
  </component>
</mapping>"#,
    )?;
    let imported = mfd::import_with_profile(
        &implicit_design,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    let source = format_json::from_str(
        r#"{"orderCode":"ORD-9","unitCode":"W1","lines":[{"poRef":"PO-9","lineRef":"10","itemCode":"SKU-9","uom":"CS"}]}"#,
        &imported.project.source,
    )?;
    let out = engine::run(&imported.project, &source)?;
    let msg = out
        .field("Interchange")
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => items.first(),
            _ => None,
        })
        .and_then(|ic| ic.field("Group"))
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => items.first(),
            _ => None,
        })
        .and_then(|g| g.field("Message_856"))
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => items.first(),
            _ => None,
        })
        .expect("Message_856");
    let n9s = msg
        .field("N9")
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => Some(items),
            _ => None,
        })
        .expect("N9 repeated");
    assert_eq!(n9s.len(), 2);
    assert_eq!(
        n9s[0].field("F127").and_then(ir::Instance::as_scalar),
        Some(&Value::String("ORD-9".into()))
    );
    assert_eq!(
        n9s[1].field("F127").and_then(ir::Instance::as_scalar),
        Some(&Value::String("W1".into()))
    );
    let refs = msg
        .field("LoopHL")
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => items.first(),
            _ => None,
        })
        .and_then(|hl| hl.field("REF"))
        .and_then(|v| match v {
            ir::Instance::Repeated(items) => Some(items),
            _ => None,
        })
        .expect("LoopHL REF repeated");
    assert_eq!(refs.len(), 2);
    assert_eq!(
        refs[0].field("F127").and_then(ir::Instance::as_scalar),
        Some(&Value::String("PO-9".into()))
    );
    assert_eq!(
        refs[1].field("F127").and_then(ir::Instance::as_scalar),
        Some(&Value::String("10".into()))
    );
    Ok(())
}

#[test]
fn unsupported_edi_feeds_and_incomplete_or_ambiguous_clones_stay_refused()
-> Result<(), Box<dyn Error>> {
    let dir = TempDir::new("edi_iter_and_clones_refusals")?;
    write_x12_856_configs(dir.path())?;
    write_dispatch_schema(dir.path(), true, false)?;

    // 1. Optional runtime parameter without a connected default driving Interchange -> refused.
    let optional_param = dir.path().join("optional-param.mfd");
    std::fs::write(
        &optional_param,
        envelope_and_sparse_ref_mfd(r#"<entry name="REF" clone="1"/>"#, "").replace(
            r#"<parameter usageKind="input" name="outputDir"/>"#,
            r#"<parameter usageKind="input" name="outputDir" optional="1"/>"#,
        ),
    )?;
    let imported = mfd::import(&optional_param)?;
    assert!(
        imported
            .warnings
            .iter()
            .any(|w| w == "iteration into `Interchange` comes from an unsupported feed; skipped"),
        "optional parameter without default must be refused: {:?}",
        imported.warnings
    );

    // 2. core:exists + if-else driving Interchange -> refused.
    let exists_driver = dir.path().join("exists-driver.mfd");
    std::fs::write(
        &exists_driver,
        r#"<mapping version="26"><component name="map"><structure><children>
          <component name="dispatch" library="json" kind="31"><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="orderCode" type="json-property"><entry name="string" outkey="10"/></entry>
            </entry></entry></entry></entry></root>
            <json schema="dispatch.schema.json" inputinstance="dispatch.json"/>
          </data></component>
          <component name="exists" library="core" kind="5"><sources><datapoint pos="0" key="20"/></sources><targets><datapoint pos="0" key="21"/></targets></component>
          <component name="if-else" library="core" kind="4"><sources><datapoint pos="0" key="22"/><datapoint pos="1" key="23"/><datapoint/></sources><targets><datapoint pos="0" key="24"/></targets></component>
          <component name="edi_out" library="text" kind="16"><properties XSLTDefaultOutput="1"/><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
              <entry name="Interchange" inpkey="100"><entry name="Group"><entry name="Message_856">
                <entry name="BSN"><entry name="F396" inpkey="101"/></entry>
              </entry></entry></entry>
            </entry></entry></entry></root>
            <text type="edi" kind="EDIX12" config="Envelope.Config" outputinstance="notice.x12"><messages><message type="856"/></messages></text>
          </data></component>
        </children></structure><connections>
          <edge from="10" to="20"/><edge from="21" to="22"/><edge from="10" to="23"/>
          <edge from="24" to="100"/><edge from="10" to="101"/>
        </connections></component></mapping>"#,
    )?;
    let imported = mfd::import(&exists_driver)?;
    assert!(
        imported
            .warnings
            .iter()
            .any(|w| w == "iteration into `Interchange` comes from an unsupported feed; skipped"),
        "core:exists conditional driver must remain refused: {:?}",
        imported.warnings
    );

    // 3. Competing sibling repeating arrays combined in concat driving Interchange -> refused.
    let sibling_arrays = dir.path().join("sibling-arrays.mfd");
    std::fs::write(
        &sibling_arrays,
        r#"<mapping version="26"><component name="map"><structure><children>
          <component name="dispatch" library="json" kind="31"><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="orderCode" type="json-property"><entry name="string" outkey="10"/></entry>
              <entry name="lines" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object">
                <entry name="poRef" type="json-property"><entry name="string" outkey="11"/></entry>
              </entry></entry></entry></entry>
              <entry name="tags" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object">
                <entry name="label" type="json-property"><entry name="string" outkey="12"/></entry>
              </entry></entry></entry></entry>
            </entry></entry></entry></entry></root>
            <json schema="dispatch.schema.json" inputinstance="dispatch.json"/>
          </data></component>
          <component name="concat" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
          <component name="edi_out" library="text" kind="16"><properties XSLTDefaultOutput="1"/><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
              <entry name="Interchange" inpkey="100"><entry name="Group"><entry name="Message_856">
                <entry name="BSN"><entry name="F396" inpkey="101"/></entry>
              </entry></entry></entry>
            </entry></entry></entry></root>
            <text type="edi" kind="EDIX12" config="Envelope.Config" outputinstance="notice.x12"><messages><message type="856"/></messages></text>
          </data></component>
        </children></structure><connections>
          <edge from="11" to="20"/><edge from="12" to="21"/>
          <edge from="22" to="100"/><edge from="10" to="101"/>
        </connections></component></mapping>"#,
    )?;
    let imported = mfd::import(&sibling_arrays)?;
    assert!(
        imported
            .warnings
            .iter()
            .any(|w| w == "iteration into `Interchange` comes from an unsupported feed; skipped"),
        "unframed sibling repeating arrays in concat must be refused: {:?}",
        imported.warnings
    );

    // 4. Incomplete clones: REF #1 has UDF driver, sibling REF #2 has connected binding with no driver -> refused.
    let incomplete_clone = dir.path().join("incomplete-clone.mfd");
    std::fs::write(
        &incomplete_clone,
        envelope_and_sparse_ref_mfd(
            r#"<entry name="REF" clone="1"><entry name="F128" inpkey="229"/></entry>"#,
            r#"<edge from="84" to="229"/>"#,
        ),
    )?;
    let imported = mfd::import(&incomplete_clone)?;
    assert!(
        imported.warnings.iter().any(|w| {
            w == "declared target clones in `Interchange/Group/Message_856/LoopHL/REF` cannot prove complete enclosing-frame scalar occurrences; lowering skipped"
        }),
        "sibling REF clone with connected binding and no driver must remain refused: {:?}",
        imported.warnings
    );

    // 5a. Implicit root-frame N9 clone with ONLY an optional (not required) root JSON field -> refused.
    let optional_root_clone = dir.path().join("optional-root-clone.mfd");
    std::fs::write(
        &optional_root_clone,
        r#"<mapping version="26"><component name="map"><structure><children>
          <component name="dispatch" library="json" kind="31"><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="orderCode" type="json-property"><entry name="string" outkey="10"/></entry>
              <entry name="optionalNote" type="json-property"><entry name="string" outkey="11"/></entry>
            </entry></entry></entry></entry></root>
            <json schema="dispatch.schema.json" inputinstance="dispatch.json"/>
          </data></component>
          <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="20"/></targets><data><constant value="ON" datatype="string"/></data></component>
          <component name="edi_out" library="text" kind="16"><properties XSLTDefaultOutput="1"/><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
              <entry name="Interchange"><entry name="Group"><entry name="Message_856">
                <entry name="N9"><entry name="F128" inpkey="100"/><entry name="F127" inpkey="101"/></entry>
                <entry name="N9" clone="1"><entry name="F127" inpkey="103"/></entry>
              </entry></entry></entry>
            </entry></entry></entry></root>
            <text type="edi" kind="EDIX12" config="Envelope.Config" outputinstance="notice.x12"><messages><message type="856"/></messages></text>
          </data></component>
        </children></structure><connections>
          <edge from="20" to="100"/><edge from="10" to="101"/>
          <edge from="11" to="103"/>
        </connections></component></mapping>"#,
    )?;
    let imported = mfd::import(&optional_root_clone)?;
    assert!(
        imported.warnings.iter().any(|w| {
            w == "declared target clones in `Interchange/Group/Message_856/N9` cannot prove complete enclosing-frame scalar occurrences; lowering skipped"
        }),
        "optional-only root JSON scalar in implicit clones must remain refused: {:?}",
        imported.warnings
    );

    // 5b. Implicit root-frame N9 clones referencing a nullable root JSON scalar -> refused.
    let nullable_dir = TempDir::new("edi_nullable_root_clone_refusal")?;
    write_x12_856_configs(nullable_dir.path())?;
    write_dispatch_schema(nullable_dir.path(), true, true)?;
    let nullable_root_clone = nullable_dir.path().join("nullable-root-clone.mfd");
    std::fs::write(
        &nullable_root_clone,
        r#"<mapping version="26"><component name="map"><structure><children>
          <component name="dispatch" library="json" kind="31"><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="orderCode" type="json-property"><entry name="string" outkey="10"/></entry>
              <entry name="unitCode" type="json-property"><entry name="string" outkey="11"/></entry>
            </entry></entry></entry></entry></root>
            <json schema="dispatch.schema.json" inputinstance="dispatch.json"/>
          </data></component>
          <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="20"/></targets><data><constant value="ON" datatype="string"/></data></component>
          <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="21"/></targets><data><constant value="BU" datatype="string"/></data></component>
          <component name="edi_out" library="text" kind="16"><properties XSLTDefaultOutput="1"/><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
              <entry name="Interchange"><entry name="Group"><entry name="Message_856">
                <entry name="N9"><entry name="F128" inpkey="100"/><entry name="F127" inpkey="101"/></entry>
                <entry name="N9" clone="1"><entry name="F128" inpkey="102"/><entry name="F127" inpkey="103"/></entry>
              </entry></entry></entry>
            </entry></entry></entry></root>
            <text type="edi" kind="EDIX12" config="Envelope.Config" outputinstance="notice.x12"><messages><message type="856"/></messages></text>
          </data></component>
        </children></structure><connections>
          <edge from="20" to="100"/><edge from="10" to="101"/>
          <edge from="21" to="102"/><edge from="11" to="103"/>
        </connections></component></mapping>"#,
    )?;
    let imported = mfd::import(&nullable_root_clone)?;
    assert!(
        imported.warnings.iter().any(|w| {
            w == "declared target clones in `Interchange/Group/Message_856/N9` cannot prove complete enclosing-frame scalar occurrences; lowering skipped"
        }),
        "nullable root JSON scalar in implicit clones must remain refused: {:?}",
        imported.warnings
    );

    // 6. Implicit root-frame N9 clones referencing an uniterated repeating array scalar -> refused.
    let uniterated_array_clone = dir.path().join("uniterated-array-clone.mfd");
    std::fs::write(
        &uniterated_array_clone,
        r#"<mapping version="26"><component name="map"><structure><children>
          <component name="dispatch" library="json" kind="31"><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="orderCode" type="json-property"><entry name="string" outkey="10"/></entry>
              <entry name="lines" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object">
                <entry name="poRef" type="json-property"><entry name="string" outkey="11"/></entry>
              </entry></entry></entry></entry>
            </entry></entry></entry></entry></root>
            <json schema="dispatch.schema.json" inputinstance="dispatch.json"/>
          </data></component>
          <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="20"/></targets><data><constant value="ON" datatype="string"/></data></component>
          <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="21"/></targets><data><constant value="PO" datatype="string"/></data></component>
          <component name="edi_out" library="text" kind="16"><properties XSLTDefaultOutput="1"/><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
              <entry name="Interchange"><entry name="Group"><entry name="Message_856">
                <entry name="N9"><entry name="F128" inpkey="100"/><entry name="F127" inpkey="101"/></entry>
                <entry name="N9" clone="1"><entry name="F128" inpkey="102"/><entry name="F127" inpkey="103"/></entry>
              </entry></entry></entry>
            </entry></entry></entry></root>
            <text type="edi" kind="EDIX12" config="Envelope.Config" outputinstance="notice.x12"><messages><message type="856"/></messages></text>
          </data></component>
        </children></structure><connections>
          <edge from="20" to="100"/><edge from="10" to="101"/>
          <edge from="21" to="102"/><edge from="11" to="103"/>
        </connections></component></mapping>"#,
    )?;
    let imported = mfd::import(&uniterated_array_clone)?;
    assert!(
        imported.warnings.iter().any(|w| {
            w == "declared target clones in `Interchange/Group/Message_856/N9` cannot prove complete enclosing-frame scalar occurrences; lowering skipped"
        }),
        "uniterated repeating array scalar in root implicit clones must remain refused: {:?}",
        imported.warnings
    );

    // 7. Target node control on an unconnected sibling REF clone -> refused.
    let node_control_clone = dir.path().join("node-control-clone.mfd");
    std::fs::write(
        &node_control_clone,
        envelope_and_sparse_ref_mfd(
            r#"<entry name="REF" clone="1"><entry name="F128"><inputnodefunctions><rule applyto="self"><default value="ZZ"/></rule></inputnodefunctions></entry></entry>"#,
            "",
        ),
    )?;
    let imported = mfd::import(&node_control_clone)?;
    assert!(
        imported.warnings.iter().any(|w| {
            w == "declared target clones in `Interchange/Group/Message_856/LoopHL/REF` cannot prove complete enclosing-frame scalar occurrences; lowering skipped"
        }),
        "target node control on sibling clone must remain refused: {:?}",
        imported.warnings
    );

    // 8. Non-top-level concat wrapped in another scalar function -> refused (Ferrule's builtin
    //    concat coerces Null to "", unlike MapForce empty-sequence propagation).
    let nested_concat = dir.path().join("nested-concat.mfd");
    std::fs::write(
        &nested_concat,
        r#"<mapping version="26"><component name="map"><structure><children>
          <component name="dispatch" library="json" kind="31"><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
              <entry name="orderCode" type="json-property"><entry name="string" outkey="10"/></entry>
              <entry name="optionalNote" type="json-property"><entry name="string" outkey="11"/></entry>
            </entry></entry></entry></entry></root>
            <json schema="dispatch.schema.json" inputinstance="dispatch.json"/>
          </data></component>
          <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="20"/></targets><data><constant value="_X" datatype="string"/></data></component>
          <component name="concat" library="core" kind="5"><sources><datapoint pos="0" key="21"/><datapoint pos="1" key="22"/></sources><targets><datapoint pos="0" key="23"/></targets></component>
          <component name="uppercase" library="lang" kind="5"><sources><datapoint pos="0" key="24"/></sources><targets><datapoint pos="0" key="25"/></targets></component>
          <component name="edi_out" library="text" kind="16"><properties XSLTDefaultOutput="1"/><data>
            <root><entry name="FileInstance"><entry name="document"><entry name="Envelope">
              <entry name="Interchange" inpkey="100"><entry name="Group"><entry name="Message_856">
                <entry name="BSN"><entry name="F396" inpkey="101"/></entry>
              </entry></entry></entry>
            </entry></entry></entry></root>
            <text type="edi" kind="EDIX12" config="Envelope.Config" outputinstance="notice.x12"><messages><message type="856"/></messages></text>
          </data></component>
        </children></structure><connections>
          <edge from="11" to="21"/><edge from="20" to="22"/><edge from="23" to="24"/>
          <edge from="25" to="100"/><edge from="10" to="101"/>
        </connections></component></mapping>"#,
    )?;
    let imported = mfd::import(&nested_concat)?;
    assert!(
        imported
            .warnings
            .iter()
            .any(|w| w == "iteration into `Interchange` comes from an unsupported feed; skipped"),
        "nested concat inside another scalar function must remain refused: {:?}",
        imported.warnings
    );
    Ok(())
}
