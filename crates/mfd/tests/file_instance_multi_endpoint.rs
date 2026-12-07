use std::collections::BTreeMap;
use std::error::Error;
use std::path::Path;

use ir::{Instance, ScalarType, SchemaNode, Value};
use mapping::{
    Binding, DynamicSourcePath, FormatOptions, FunctionId, FunctionParameter, FunctionParameterId,
    Graph, NamedSource, NamedTarget, Node, OwnedSourceField, OwnedSourceRef, Project, Scope,
    ScopeConstruction, SourceOwner, UserFunction,
};
use serde_json::json;
use test_support::TempDir;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

fn write_x12_configs(root: &Path) -> TestResult {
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
  <Data name="F715" type="string"/>
  <Data name="F97" type="integer"/>
  <Segment name="ST"><Data ref="F143"/><Data ref="F329"/></Segment>
  <Segment name="W05"><Data ref="F285"/><Data ref="F380"/></Segment>
  <Segment name="AK1"><Data ref="F143"/><Data ref="F329"/></Segment>
  <Segment name="AK9"><Data ref="F715"/><Data ref="F97"/></Segment>
  <Segment name="SE"><Data ref="F97"/><Data ref="F329"/></Segment>
</Elements></Config>"#,
    )?;
    std::fs::write(
        root.join("940.Config"),
        r#"<Config><Format standard="X12"/><Include href="X12.Segment"/><Message><MessageType>940</MessageType>
  <Group name="Message_940" maxOccurs="unbounded">
    <Segment ref="ST"><Condition path="F143" value="940"/></Segment>
    <Segment ref="W05"/>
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
    <Segment ref="AK9"/>
    <Segment ref="SE"/>
  </Group>
</Message></Config>"#,
    )?;
    std::fs::write(
        root.join("order.schema.json"),
        serde_json::to_string(&json!({
            "type": "object",
            "properties": {
                "orderNumber": { "type": "string" },
                "quantity": { "type": "integer" },
                "sourceFile": { "type": "string" }
            },
            "required": ["orderNumber", "quantity", "sourceFile"],
            "additionalProperties": false
        }))?,
    )?;
    std::fs::write(
        root.join("partner.schema.json"),
        serde_json::to_string(&json!({
            "type": "object",
            "properties": {
                "partnerCode": { "type": "string" }
            },
            "required": ["partnerCode"],
            "additionalProperties": false
        }))?,
    )?;
    std::fs::write(
        root.join("order_input.schema.json"),
        serde_json::to_string(&json!({
            "type": "object",
            "properties": {
                "orderNumber": { "type": "string" },
                "quantity": { "type": "integer" }
            },
            "required": ["orderNumber", "quantity"],
            "additionalProperties": false
        }))?,
    )?;
    std::fs::write(
        root.join("hl7.Config"),
        r#"<Config><Format standard="HL7"/><Elements><Data name="Value" type="string"/><Segment name="ABC"><Data ref="Value"/></Segment></Elements><Message><MessageType>DOC</MessageType><Group name="DOC"><Segment ref="ABC"/></Group></Message></Config>"#,
    )?;
    Ok(())
}

fn edi_to_json_and_997_design() -> String {
    r#"<mapping version="26"><component name="map"><structure><children>
  <component name="input-edi" library="core" kind="6">
    <sources><datapoint/></sources>
    <targets><datapoint pos="0" key="1"/></targets>
    <data><input datatype="string" required="1" previewvalue="preview-in.edi" usepreviewvalue="1"/><parameter usageKind="input" name="InputEdi"/></data>
  </component>
  <component name="output-dir" library="core" kind="6">
    <sources><datapoint pos="0"/></sources>
    <targets><datapoint pos="0" key="2"/></targets>
    <data><input datatype="string" required="1" previewvalue="preview-out" usepreviewvalue="1"/><parameter usageKind="input" name="OutputDir"/></data>
  </component>
  <component name="const-json-ext" library="core" kind="2">
    <targets><datapoint pos="0" key="3"/></targets>
    <data><constant value=".json" datatype="string"/></data>
  </component>
  <component name="const-ack-prefix" library="core" kind="2">
    <targets><datapoint pos="0" key="4"/></targets>
    <data><constant value="/ack-" datatype="string"/></data>
  </component>
  <component name="const-edi-ext" library="core" kind="2">
    <targets><datapoint pos="0" key="5"/></targets>
    <data><constant value=".edi" datatype="string"/></data>
  </component>
  <component name="const-accept" library="core" kind="2">
    <targets><datapoint pos="0" key="6"/></targets>
    <data><constant value="A" datatype="string"/></data>
  </component>
  <component name="const-one" library="core" kind="2">
    <targets><datapoint pos="0" key="7"/></targets>
    <data><constant value="1" datatype="integer"/></data>
  </component>
  <component name="concat" library="core" kind="5" growable="1" growablebasename="value">
    <sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources>
    <targets><datapoint pos="0" key="22"/></targets>
  </component>
  <component name="concat" library="core" kind="5" growable="1" growablebasename="value">
    <sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/><datapoint pos="2" key="32"/><datapoint pos="3" key="33"/></sources>
    <targets><datapoint pos="0" key="34"/></targets>
  </component>
  <component name="group-by" library="core" kind="5">
    <sources><datapoint pos="0" key="40"/><datapoint pos="1" key="41"/></sources>
    <targets><datapoint pos="0" key="42"/><datapoint pos="1" key="43"/></targets>
  </component>
  <component name="edi-source" library="text" kind="16">
    <properties DynamicFilenames="1"/>
    <data>
      <root scrollposition="1">
        <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="FileInstance" ns="1" inpkey="100" outkey="101" expanded="1">
          <file role="inputinstance" name="preview-in.edi"/>
          <entry name="document" ns="1" expanded="1">
            <entry name="Envelope">
              <entry name="Interchange" outkey="102">
                <entry name="ISA"><entry name="ISA13" outkey="103"/></entry>
                <entry name="Group" outkey="104">
                  <entry name="Message_940" outkey="105">
                    <entry name="ST"><entry name="F143" outkey="106"/><entry name="F329" outkey="107"/></entry>
                    <entry name="W05"><entry name="F285" outkey="108"/><entry name="F380" outkey="109"/></entry>
                  </entry>
                </entry>
              </entry>
            </entry>
          </entry>
        </entry>
      </root>
      <text type="edi" kind="EDIX12" config="Envelope.Config" encoding="1" byteorder="1" byteordermark="0" inputinstance="preview-in.edi">
        <settings autocompletedata="false" terminatewithlinefeed="true" interchangecontrolversionnumber="00501">
          <separators dataelement="*" component=":" segment="~"/>
          <validation><case kind="1" action="stop"/></validation>
        </settings>
        <messages><message type="940"/></messages>
      </text>
    </data>
  </component>
  <component name="order-json" library="json" kind="31">
    <properties XSLTDefaultOutput="1" DynamicFilenames="1" XSLTTargetEncoding="UTF-8"/>
    <data>
      <root scrollposition="1">
        <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="FileInstance" ns="1" inpkey="200" expanded="1">
          <file role="outputinstance" name="preview-order.json"/>
          <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
            <entry name="root">
              <entry name="orderNumber" type="json-property" inpkey="201"/>
              <entry name="quantity" type="json-property" inpkey="202"/>
              <entry name="sourceFile" type="json-property" inpkey="203"/>
            </entry>
          </entry>
        </entry>
      </root>
      <json schema="order.schema.json" outputinstance="preview-order.json"/>
    </data>
  </component>
  <component name="ack-997" library="text" kind="16">
    <properties DynamicFilenames="1"/>
    <data>
      <root scrollposition="1">
        <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
        <entry name="FileInstance" ns="1" inpkey="300" expanded="1">
          <file role="outputinstance" name="preview-997.edi"/>
          <entry name="document" ns="1" expanded="1">
            <entry name="Envelope">
              <entry name="Interchange" inpkey="301">
                <entry name="ISA"><entry name="ISA13" inpkey="302"/></entry>
                <entry name="Group" inpkey="303">
                  <entry name="Message_997" inpkey="304">
                    <entry name="AK1"><entry name="F143" inpkey="305"/><entry name="F329" inpkey="306"/></entry>
                    <entry name="AK9"><entry name="F715" inpkey="307"/><entry name="F97" inpkey="308"/></entry>
                  </entry>
                </entry>
              </entry>
            </entry>
          </entry>
        </entry>
      </root>
      <text type="edi" kind="EDIX12" config="Envelope.Config" encoding="1" byteorder="1" byteordermark="0" outputinstance="preview-997.edi">
        <settings autocompletedata="true" terminatewithlinefeed="true" interchangecontrolversionnumber="00501">
          <separators dataelement="*" component=":" segment="~"/>
        </settings>
        <messages><message type="997"/></messages>
      </text>
    </data>
  </component>
</children><graph><vertices>
  <vertex vertexkey="1"><edges><edge vertexkey="100"/></edges></vertex>
  <vertex vertexkey="101"><edges><edge vertexkey="20"/><edge vertexkey="203"/><edge vertexkey="40"/></edges></vertex>
  <vertex vertexkey="3"><edges><edge vertexkey="21"/></edges></vertex>
  <vertex vertexkey="22"><edges><edge vertexkey="200"/></edges></vertex>
  <vertex vertexkey="2"><edges><edge vertexkey="30"/></edges></vertex>
  <vertex vertexkey="4"><edges><edge vertexkey="31"/></edges></vertex>
  <vertex vertexkey="103"><edges><edge vertexkey="32"/><edge vertexkey="302"/></edges></vertex>
  <vertex vertexkey="5"><edges><edge vertexkey="33"/></edges></vertex>
  <vertex vertexkey="34"><edges><edge vertexkey="41"/></edges></vertex>
  <vertex vertexkey="43"><edges><edge vertexkey="300"/></edges></vertex>
  <vertex vertexkey="108"><edges><edge vertexkey="201"/></edges></vertex>
  <vertex vertexkey="109"><edges><edge vertexkey="202"/></edges></vertex>
  <vertex vertexkey="102"><edges><edge vertexkey="301"/></edges></vertex>
  <vertex vertexkey="104"><edges><edge vertexkey="303"/></edges></vertex>
  <vertex vertexkey="105"><edges><edge vertexkey="304"/></edges></vertex>
  <vertex vertexkey="106"><edges><edge vertexkey="305"/></edges></vertex>
  <vertex vertexkey="107"><edges><edge vertexkey="306"/></edges></vertex>
  <vertex vertexkey="6"><edges><edge vertexkey="307"/></edges></vertex>
  <vertex vertexkey="7"><edges><edge vertexkey="308"/></edges></vertex>
</vertices></graph></structure></component></mapping>"#.to_string()
}

fn multi_json_to_edi_design() -> String {
    r#"<mapping version="26"><component name="map"><structure><children>
  <component name="base-dir" library="core" kind="6">
    <targets><datapoint pos="0" key="1"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="BaseDir"/></data>
  </component>
  <component name="order-file" library="core" kind="6">
    <targets><datapoint pos="0" key="2"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="OrderFile"/></data>
  </component>
  <component name="partner-file" library="core" kind="6">
    <targets><datapoint pos="0" key="3"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="PartnerFile"/></data>
  </component>
  <component name="out-dir" library="core" kind="6">
    <targets><datapoint pos="0" key="4"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="OutDir"/></data>
  </component>
  <component name="slash" library="core" kind="2">
    <targets><datapoint pos="0" key="5"/></targets>
    <data><constant value="/" datatype="string"/></data>
  </component>
  <component name="dash" library="core" kind="2">
    <targets><datapoint pos="0" key="6"/></targets>
    <data><constant value="-" datatype="string"/></data>
  </component>
  <component name="ext" library="core" kind="2">
    <targets><datapoint pos="0" key="7"/></targets>
    <data><constant value=".edi" datatype="string"/></data>
  </component>
  <component name="st-code" library="core" kind="2">
    <targets><datapoint pos="0" key="8"/></targets>
    <data><constant value="940" datatype="string"/></data>
  </component>
  <component name="concat" library="core" kind="5" growable="1" growablebasename="value">
    <sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/><datapoint pos="2" key="22"/></sources>
    <targets><datapoint pos="0" key="23"/></targets>
  </component>
  <component name="concat" library="core" kind="5" growable="1" growablebasename="value">
    <sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/><datapoint pos="2" key="32"/><datapoint pos="3" key="33"/><datapoint pos="4" key="34"/><datapoint pos="5" key="35"/></sources>
    <targets><datapoint pos="0" key="36"/></targets>
  </component>
  <component name="order-in" library="json" kind="31">
    <properties DynamicFilenames="1"/>
    <data>
      <root scrollposition="1">
        <entry name="FileInstance" inpkey="100" expanded="1">
          <file role="inputinstance" name="preview-order.json"/>
          <entry name="document" expanded="1">
            <entry name="root">
              <entry name="orderNumber" type="json-property" outkey="101"/>
              <entry name="quantity" type="json-property" outkey="102"/>
            </entry>
          </entry>
        </entry>
      </root>
      <json schema="order_input.schema.json" inputinstance="preview-order.json"/>
    </data>
  </component>
  <component name="partner-in" library="json" kind="31">
    <properties DynamicFilenames="1"/>
    <data>
      <root scrollposition="1">
        <entry name="FileInstance" inpkey="110" expanded="1">
          <file role="inputinstance" name="preview-partner.json"/>
          <entry name="document" expanded="1">
            <entry name="root">
              <entry name="partnerCode" type="json-property" outkey="111"/>
            </entry>
          </entry>
        </entry>
      </root>
      <json schema="partner.schema.json" inputinstance="preview-partner.json"/>
    </data>
  </component>
  <component name="edi-out" library="text" kind="16">
    <properties XSLTDefaultOutput="1" DynamicFilenames="1"/>
    <data>
      <root scrollposition="1">
        <entry name="FileInstance" inpkey="200" expanded="1">
          <file role="outputinstance" name="preview-out.edi"/>
          <entry name="document" expanded="1">
            <entry name="Envelope">
              <entry name="Interchange">
                <entry name="ISA"><entry name="ISA06" inpkey="201"/></entry>
                <entry name="Group">
                  <entry name="Message_940">
                    <entry name="ST"><entry name="F143" inpkey="202"/><entry name="F329" inpkey="203"/></entry>
                    <entry name="W05"><entry name="F285" inpkey="204"/><entry name="F380" inpkey="205"/></entry>
                  </entry>
                </entry>
              </entry>
            </entry>
          </entry>
        </entry>
      </root>
      <text type="edi" kind="EDIX12" config="Envelope.Config" encoding="1" byteorder="1" byteordermark="0" outputinstance="preview-out.edi">
        <settings autocompletedata="true" terminatewithlinefeed="true" interchangecontrolversionnumber="00501">
          <separators dataelement="*" component=":" segment="~"/>
        </settings>
        <messages><message type="940"/></messages>
      </text>
    </data>
  </component>
</children><graph><vertices>
  <vertex vertexkey="1"><edges><edge vertexkey="20"/></edges></vertex>
  <vertex vertexkey="5"><edges><edge vertexkey="21"/><edge vertexkey="31"/></edges></vertex>
  <vertex vertexkey="2"><edges><edge vertexkey="22"/></edges></vertex>
  <vertex vertexkey="23"><edges><edge vertexkey="100"/></edges></vertex>
  <vertex vertexkey="3"><edges><edge vertexkey="110"/></edges></vertex>
  <vertex vertexkey="4"><edges><edge vertexkey="30"/></edges></vertex>
  <vertex vertexkey="101"><edges><edge vertexkey="32"/><edge vertexkey="203"/><edge vertexkey="204"/></edges></vertex>
  <vertex vertexkey="6"><edges><edge vertexkey="33"/></edges></vertex>
  <vertex vertexkey="111"><edges><edge vertexkey="34"/><edge vertexkey="201"/></edges></vertex>
  <vertex vertexkey="7"><edges><edge vertexkey="35"/></edges></vertex>
  <vertex vertexkey="36"><edges><edge vertexkey="200"/></edges></vertex>
  <vertex vertexkey="8"><edges><edge vertexkey="202"/></edges></vertex>
  <vertex vertexkey="102"><edges><edge vertexkey="205"/></edges></vertex>
</vertices></graph></structure></component></mapping>"#.to_string()
}

fn sample_edi_source_instance() -> Instance {
    Instance::Group(
        vec![(
            "Interchange".into(),
            Instance::Repeated(vec![Instance::Group(
                vec![
                    (
                        "ISA".into(),
                        Instance::Group(
                            vec![(
                                "ISA13".into(),
                                Instance::Scalar(Value::String("000000142".into())),
                            )]
                            .into(),
                        ),
                    ),
                    (
                        "Group".into(),
                        Instance::Repeated(vec![Instance::Group(
                            vec![(
                                "Message_940".into(),
                                Instance::Repeated(vec![Instance::Group(
                                    vec![
                                        (
                                            "ST".into(),
                                            Instance::Group(
                                                vec![
                                                    (
                                                        "F143".into(),
                                                        Instance::Scalar(Value::String(
                                                            "940".into(),
                                                        )),
                                                    ),
                                                    (
                                                        "F329".into(),
                                                        Instance::Scalar(Value::String(
                                                            "0001".into(),
                                                        )),
                                                    ),
                                                ]
                                                .into(),
                                            ),
                                        ),
                                        (
                                            "W05".into(),
                                            Instance::Group(
                                                vec![
                                                    (
                                                        "F285".into(),
                                                        Instance::Scalar(Value::String(
                                                            "ORD-77".into(),
                                                        )),
                                                    ),
                                                    (
                                                        "F380".into(),
                                                        Instance::Scalar(Value::Int(12)),
                                                    ),
                                                ]
                                                .into(),
                                            ),
                                        ),
                                    ]
                                    .into(),
                                )]),
                            )]
                            .into(),
                        )]),
                    ),
                ]
                .into(),
            )]),
        )]
        .into(),
    )
}

#[test]
fn edi_to_json_and_997_multi_target_admits_file_instance_and_outkey_propagation() -> TestResult {
    let dir = TempDir::new("mfd-file-instance-edi-multi-target")?;
    write_x12_configs(dir.path())?;
    let design_path = dir.path().join("edi-to-json-997.mfd");
    std::fs::write(&design_path, edi_to_json_and_997_design())?;

    let result = mfd::import_with_profile(
        &design_path,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?;
    assert!(
        result.imported.warnings.is_empty(),
        "unexpected warnings: {:?}",
        result.imported.warnings
    );

    let project = result.imported.project;
    assert!(engine::validate(&project).is_empty());
    assert!(project.source_path.is_none());
    assert!(project.target_path.is_none());
    assert!(project.source_options.endpoint_filename.is_some());
    assert!(project.target_options.endpoint_filename.is_some());
    assert_eq!(project.extra_targets.len(), 1);
    assert_eq!(project.extra_targets[0].name, "ack-997");
    assert!(project.extra_targets[0].path.is_none());
    assert!(project.extra_targets[0].options.endpoint_filename.is_some());

    // Persistence and unreachable-node pruning preserve every endpoint filename root.
    let mut roundtrip =
        mapping::project_file::decode_str(&mapping::project_file::encode_pretty(&project)?)?;
    roundtrip.prune_unreachable_nodes();
    assert!(engine::validate(&roundtrip).is_empty());
    assert_eq!(
        roundtrip.source_options.endpoint_filename,
        project.source_options.endpoint_filename
    );
    assert_eq!(
        roundtrip.target_options.endpoint_filename,
        project.target_options.endpoint_filename
    );
    assert_eq!(
        roundtrip.extra_targets[0].options.endpoint_filename,
        project.extra_targets[0].options.endpoint_filename
    );

    let mut params = engine::RuntimeParameters::new();
    params.insert("InputEdi", Value::String("inbound/order-77.edi".into()))?;
    params.insert("OutputDir", Value::String("outbound".into()))?;
    let exec = engine::ExecutionContext::new(&design_path).with_parameters(&params);

    let source_names = engine::evaluate_source_endpoint_filenames(&roundtrip, &exec)?;
    assert_eq!(
        source_names.primary.as_deref(),
        Some("inbound/order-77.edi")
    );
    assert!(source_names.extras.is_empty());

    let source_instance = sample_edi_source_instance();
    let target_names =
        engine::evaluate_target_endpoint_filenames(&roundtrip, &source_instance, &[], &exec)?;
    assert_eq!(
        target_names.primary.as_deref(),
        Some("inbound/order-77.edi.json")
    );
    assert_eq!(
        target_names.extras,
        vec![(
            "ack-997".to_string(),
            "outbound/ack-000000142.edi".to_string()
        )]
    );

    let outputs =
        engine::run_outputs_with_sources_and_context(&roundtrip, &source_instance, vec![], &exec)?;
    let primary_json: serde_json::Value = serde_json::from_str(&format_json::to_string(
        &roundtrip.target,
        &outputs.primary,
    )?)?;
    assert_eq!(
        primary_json,
        json!({
            "orderNumber": "ORD-77",
            "quantity": 12,
            "sourceFile": "inbound/order-77.edi"
        })
    );
    assert_eq!(outputs.extras.len(), 1);
    assert_eq!(outputs.extras[0].name, "ack-997");
    let ack_str = format!("{:?}", outputs.extras[0].instance);
    assert!(ack_str.contains("000000142"), "{ack_str}");
    assert!(ack_str.contains("0001"), "{ack_str}");
    Ok(())
}

#[test]
fn multi_json_sources_to_edi_target_admits_all_endpoint_filenames() -> TestResult {
    let dir = TempDir::new("mfd-file-instance-multi-json")?;
    write_x12_configs(dir.path())?;
    let design_path = dir.path().join("multi-json-to-edi.mfd");
    std::fs::write(&design_path, multi_json_to_edi_design())?;

    let result = mfd::import_with_profile(
        &design_path,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?;
    assert!(
        result.imported.warnings.is_empty(),
        "unexpected warnings: {:?}",
        result.imported.warnings
    );

    let project = result.imported.project;
    assert!(engine::validate(&project).is_empty());
    assert!(project.source_path.is_none());
    assert!(project.target_path.is_none());
    assert!(project.source_options.endpoint_filename.is_some());
    assert!(project.target_options.endpoint_filename.is_some());
    assert_eq!(project.extra_sources.len(), 1);
    assert_eq!(project.extra_sources[0].name, "partner-in");
    assert!(project.extra_sources[0].path.is_empty());
    assert!(project.extra_sources[0].options.endpoint_filename.is_some());

    let mut params = engine::RuntimeParameters::new();
    params.insert("BaseDir", Value::String("incoming".into()))?;
    params.insert("OrderFile", Value::String("ord-99.json".into()))?;
    params.insert("PartnerFile", Value::String("incoming/partner.json".into()))?;
    params.insert("OutDir", Value::String("outbox".into()))?;
    let exec = engine::ExecutionContext::new(&design_path).with_parameters(&params);

    let source_names = engine::evaluate_source_endpoint_filenames(&project, &exec)?;
    assert_eq!(
        source_names.primary.as_deref(),
        Some("incoming/ord-99.json")
    );
    assert_eq!(
        source_names.extras,
        vec![(
            "partner-in".to_string(),
            "incoming/partner.json".to_string()
        )]
    );

    let primary_src =
        format_json::from_str(r#"{"orderNumber":"ORD-99","quantity":5}"#, &project.source)?;
    let extra_src = format_json::from_str(
        r#"{"partnerCode":"PARTNERA"}"#,
        &project.extra_sources[0].schema,
    )?;
    let target_names = engine::evaluate_target_endpoint_filenames(
        &project,
        &primary_src,
        &[("partner-in", &extra_src)],
        &exec,
    )?;
    assert_eq!(
        target_names.primary.as_deref(),
        Some("outbox/ORD-99-PARTNERA.edi")
    );
    assert!(target_names.extras.is_empty());

    let outputs = engine::run_outputs_with_sources_and_context(
        &project,
        &primary_src,
        vec![("partner-in".to_string(), extra_src)],
        &exec,
    )?;
    let edi_debug = format!("{:?}", outputs.primary);
    assert!(edi_debug.contains("PARTNERA"), "{edi_debug}");
    assert!(edi_debug.contains("ORD-99"), "{edi_debug}");
    Ok(())
}

#[test]
fn source_outkey_direct_target_file_instance_and_udf_scalar_input_propagate() -> TestResult {
    let dir = TempDir::new("mfd-file-instance-outkey-udf")?;
    write_x12_configs(dir.path())?;
    let design = r#"<mapping version="26">
<component name="map" uid="1"><structure><children>
  <component name="in-path" library="core" kind="6">
    <targets><datapoint pos="0" key="1"/></targets>
    <data><input datatype="string" required="1"/><parameter usageKind="input" name="InPath"/></data>
  </component>
  <component name="tag-path" library="user" kind="19"><data>
    <root><entry name="raw" inpkey="10" componentid="601"/></root>
    <root rootindex="1"><entry name="result" outkey="11" componentid="602"/></root>
  </data></component>
  <component name="src" library="json" kind="31">
    <properties DynamicFilenames="1"/>
    <data>
      <root><entry name="FileInstance" inpkey="20" outkey="21"><entry name="document"><entry name="root">
        <entry name="orderNumber" type="json-property" outkey="22"/>
        <entry name="quantity" type="json-property" outkey="23"/>
      </entry></entry></entry></root>
      <json schema="order_input.schema.json" inputinstance="preview-in.json"/>
    </data>
  </component>
  <component name="dst" library="json" kind="31">
    <properties XSLTDefaultOutput="1" DynamicFilenames="1" XSLTTargetEncoding="UTF-8"/>
    <data>
      <root><entry name="FileInstance" inpkey="30"><entry name="document" casttotargettypemode="cast-in-subtree"><entry name="root">
        <entry name="orderNumber" type="json-property" inpkey="31"/>
        <entry name="quantity" type="json-property" inpkey="32"/>
        <entry name="sourceFile" type="json-property" inpkey="33"/>
      </entry></entry></entry></root>
      <json schema="order.schema.json" outputinstance="preview-out.json"/>
    </data>
  </component>
</children><graph><vertices>
  <vertex vertexkey="1"><edges><edge vertexkey="20"/></edges></vertex>
  <vertex vertexkey="21"><edges><edge vertexkey="30"/><edge vertexkey="10"/></edges></vertex>
  <vertex vertexkey="11"><edges><edge vertexkey="33"/></edges></vertex>
  <vertex vertexkey="22"><edges><edge vertexkey="31"/></edges></vertex>
  <vertex vertexkey="23"><edges><edge vertexkey="32"/></edges></vertex>
</vertices></graph></structure></component>
<component name="tag-path" library="user" editable="1">
  <structure><children>
    <component name="raw" library="core" uid="601" kind="6">
      <targets><datapoint pos="0" key="1"/></targets>
      <data><input datatype="string"/><parameter usageKind="input" name="raw"/></data>
    </component>
    <component name="prefix" library="core" uid="603" kind="2">
      <targets><datapoint pos="0" key="2"/></targets>
      <data><constant value="src:" datatype="string"/></data>
    </component>
    <component name="concat" library="core" uid="604" kind="5" growable="1" growablebasename="value">
      <sources><datapoint pos="0" key="3"/><datapoint pos="1" key="4"/></sources>
      <targets><datapoint pos="0" key="5"/></targets>
    </component>
    <component name="result" library="core" uid="602" kind="7">
      <sources><datapoint pos="0" key="6"/></sources>
      <data><output datatype="string"/><parameter usageKind="output" name="result"/></data>
    </component>
  </children><graph><vertices>
    <vertex vertexkey="2"><edges><edge vertexkey="3"/></edges></vertex>
    <vertex vertexkey="1"><edges><edge vertexkey="4"/></edges></vertex>
    <vertex vertexkey="5"><edges><edge vertexkey="6"/></edges></vertex>
  </vertices></graph></structure>
</component>
</mapping>"#;
    let design_path = dir.path().join("outkey-udf.mfd");
    std::fs::write(&design_path, design)?;

    let project = mfd::import_with_profile(
        &design_path,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?
    .imported
    .project;
    assert!(engine::validate(&project).is_empty());

    let mut params = engine::RuntimeParameters::new();
    params.insert("InPath", Value::String("work/direct.json".into()))?;
    let exec = engine::ExecutionContext::new(&design_path).with_parameters(&params);

    let source_names = engine::evaluate_source_endpoint_filenames(&project, &exec)?;
    assert_eq!(source_names.primary.as_deref(), Some("work/direct.json"));

    let src_inst = format_json::from_str(r#"{"orderNumber":"D1","quantity":3}"#, &project.source)?;
    let target_names = engine::evaluate_target_endpoint_filenames(&project, &src_inst, &[], &exec)?;
    assert_eq!(target_names.primary.as_deref(), Some("work/direct.json"));

    let outputs = engine::run_outputs_with_sources_and_context(&project, &src_inst, vec![], &exec)?;
    let actual: serde_json::Value =
        serde_json::from_str(&format_json::to_string(&project.target, &outputs.primary)?)?;
    assert_eq!(
        actual,
        json!({
            "orderNumber": "D1",
            "quantity": 3,
            "sourceFile": "src:work/direct.json"
        })
    );
    Ok(())
}

fn make_base_project_helper() -> Project {
    Project {
        execution_contract: None,
        source: SchemaNode::group("Src", vec![SchemaNode::scalar("Code", ScalarType::String)]),
        target: SchemaNode::group("Dst", vec![SchemaNode::scalar("Out", ScalarType::String)]),
        source_path: None,
        target_path: None,
        source_options: FormatOptions::default(),
        target_options: FormatOptions::default(),
        extra_sources: Vec::new(),
        extra_targets: Vec::new(),
        failure_rules: Vec::new(),
        user_functions: BTreeMap::new(),
        graph: Graph {
            nodes: [(
                0,
                Node::SourceField {
                    path: vec!["Code".into()],
                    frame: None,
                },
            )]
            .into(),
        },
        root: Scope {
            bindings: vec![Binding {
                target_field: "Out".into(),
                node: 0,
            }],
            ..Default::default()
        },
    }
}

#[test]
fn negative_refusal_controls_block_unsupported_metadata_wiring_and_runtime_values() -> TestResult {
    let dir = TempDir::new("mfd-file-instance-refusals")?;
    write_x12_configs(dir.path())?;
    let base = edi_to_json_and_997_design();

    let refuse_cases: Vec<(&str, String, &str)> = vec![
        (
            "dynamic_filenames_without_connected_input",
            base.replace(r#"<vertex vertexkey="1"><edges><edge vertexkey="100"/></edges></vertex>"#, ""),
            "DynamicFilenames=\"1\" without a connected FileInstance input port",
        ),
        (
            "malformed_inpkey",
            base.replace(r#"inpkey="100""#, r#"inpkey="not-a-number""#),
            "malformed FileInstance input port `not-a-number`",
        ),
        (
            "malformed_outkey",
            base.replace(r#"outkey="101""#, r#"outkey="bad""#),
            "malformed FileInstance output port `bad`",
        ),
        (
            "target_outkey_connected",
            base.replace(r#"inpkey="200""#, r#"inpkey="200" outkey="299""#)
                .replace(
                    r#"<edge vertexkey="203"/>"#,
                    "",
                )
                .replace(
                    "</vertices>",
                    r#"<vertex vertexkey="299"><edges><edge vertexkey="203"/></edges></vertex></vertices>"#,
                ),
            "JSON component `order-json` has connected FileInstance output port `299`",
        ),
        (
            "group_by_group_output_used",
            base.replace(
                r#"<edge vertexkey="203"/>"#,
                "",
            )
            .replace(
                "</vertices>",
                r#"<vertex vertexkey="42"><edges><edge vertexkey="203"/></edges></vertex></vertices>"#,
            ),
            "EDI component `edi-source` has connected FileInstance output port `101`",
        ),
        (
            "unsupported_edi_encoding_52",
            base.replace(r#"encoding="1""#, r#"encoding="52""#),
            "EDI component `edi-source` has connected FileInstance input port `100`",
        ),
        (
            "unsupported_edi_byteorder_2",
            base.replace(r#"byteorder="1""#, r#"byteorder="2""#),
            "EDI component `edi-source` has connected FileInstance input port `100`",
        ),
        (
            "unsupported_edi_bom_1",
            base.replace(r#"byteordermark="0""#, r#"byteordermark="1""#),
            "EDI component `edi-source` has connected FileInstance input port `100`",
        ),
        (
            "json_suppress_cast_in_subtree",
            base.replace(
                r#"casttotargettypemode="cast-in-subtree""#,
                r#"casttotargettypemode="suppress-cast-in-subtree""#,
            ),
            "JSON component `order-json` has connected FileInstance input port `200`",
        ),
        (
            "json_descendant_cast_mode",
            base.replace(
                r#"<entry name="orderNumber" type="json-property" inpkey="201"/>"#,
                r#"<entry name="orderNumber" type="json-property" inpkey="201" casttotargettypemode="cast-in-subtree"/>"#,
            ),
            "JSON component `order-json` has connected FileInstance input port `200`",
        ),
        (
            "edi_document_cast_mode",
            base.replacen(
                r#"<entry name="document" ns="1" expanded="1">"#,
                r#"<entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">"#,
                1,
            ),
            "EDI component `edi-source` has connected FileInstance input port `100`",
        ),
        (
            "json_lines_unsupported",
            base.replace(
                r#"<json schema="order.schema.json""#,
                r#"<json jsonlines="1" schema="order.schema.json""#,
            ),
            "JSON component `order-json` has connected FileInstance input port `200`",
        ),
        (
            "json_target_encoding_utf16",
            base.replace(r#"XSLTTargetEncoding="UTF-8""#, r#"XSLTTargetEncoding="UTF-16""#),
            "JSON component `order-json` has connected FileInstance input port `200`",
        ),
        (
            "edi_target_encoding_utf8_refused",
            base.replace(
                r#"<properties DynamicFilenames="1"/>"#,
                r#"<properties DynamicFilenames="1" XSLTTargetEncoding="UTF-8"/>"#,
            ),
            "EDI component `edi-source` has connected FileInstance input port `100`",
        ),
        (
            "dynamic_filenames_zero_refused",
            base.replacen(r#"DynamicFilenames="1""#, r#"DynamicFilenames="0""#, 1),
            "EDI component `edi-source` has connected FileInstance input port `100`",
        ),
        (
            "primary_source_cyclic_body_dependency",
            base.replace(
                r#"<vertex vertexkey="1"><edges><edge vertexkey="100"/></edges></vertex>"#,
                "",
            )
            .replace(
                r#"<vertex vertexkey="108"><edges><edge vertexkey="201"/></edges></vertex>"#,
                r#"<vertex vertexkey="108"><edges><edge vertexkey="201"/><edge vertexkey="100"/></edges></vertex>"#,
            ),
            "EDI component `edi-source` has connected FileInstance input port `100`",
        ),
        (
            "wildcard_literal_endpoint",
            base.replace(
                r#"<component name="input-edi" library="core" kind="6">
    <sources><datapoint/></sources>
    <targets><datapoint pos="0" key="1"/></targets>
    <data><input datatype="string" required="1" previewvalue="preview-in.edi" usepreviewvalue="1"/><parameter usageKind="input" name="InputEdi"/></data>
  </component>"#,
                r#"<component name="const-wild" library="core" kind="2">
    <targets><datapoint pos="0" key="1"/></targets>
    <data><constant value="inbound/*.edi" datatype="string"/></data>
  </component>"#,
            ),
            "EDI component `edi-source` has connected FileInstance input port `100`",
        ),
    ];

    for (label, text, expected_warning) in refuse_cases {
        let path = dir.path().join(format!("refuse-{label}.mfd"));
        std::fs::write(&path, &text)?;
        let imported = mfd::import(&path)?;
        assert!(
            imported
                .warnings
                .iter()
                .any(|w| w.contains(expected_warning)),
            "{label}: expected `{expected_warning}` in {:?}",
            imported.warnings
        );
        let err = mfd::import_with_profile(
            &path,
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )
        .err()
        .unwrap_or_else(|| panic!("{label}: must refuse executable profile"));
        assert!(
            err.to_string().contains(expected_warning),
            "{label}: error `{err}` did not contain `{expected_warning}`"
        );
    }

    // Non-X12 (HL7) EDI must refuse `encoding="1"` and unconsumed `<messages>` selection.
    let hl7_enc1 = r#"<mapping version="26"><component name="map"><structure><children>
      <component name="p" library="core" kind="6"><targets><datapoint pos="0" key="1"/></targets><data><input datatype="string" required="1"/><parameter usageKind="input" name="P"/></data></component>
      <component name="src" library="text" kind="16"><properties DynamicFilenames="1"/><data><root><entry name="FileInstance" inpkey="10"><entry name="document"><entry name="DOC"><entry name="ABC"><entry name="Value" outkey="11"/></entry></entry></entry></entry></root><text type="edi" kind="EDIHL7" config="hl7.Config" encoding="1" inputinstance="in.hl7"/></data></component>
      <component name="dst" library="json" kind="31"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="partnerCode" type="json-property" inpkey="20"/></entry></entry></entry></root><json schema="partner.schema.json" outputinstance="out.json"/></data></component>
    </children><graph><vertices>
      <vertex vertexkey="1"><edges><edge vertexkey="10"/></edges></vertex>
      <vertex vertexkey="11"><edges><edge vertexkey="20"/></edges></vertex>
    </vertices></graph></structure></component></mapping>"#;
    let hl7_unconsumed = hl7_enc1.replace(
        r#"encoding="1" inputinstance="in.hl7"/>"#,
        r#"encoding="1000" inputinstance="in.hl7"><messages><message type="OTHER"/></messages></text>"#,
    );
    for (label, text) in [("hl7-enc1", hl7_enc1), ("hl7-unconsumed", &hl7_unconsumed)] {
        let hl7_path = dir.path().join(format!("{label}.mfd"));
        std::fs::write(&hl7_path, text)?;
        let hl7_err = mfd::import_with_profile(
            &hl7_path,
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )
        .err()
        .unwrap_or_else(|| panic!("{label} must refuse"));
        assert!(
            hl7_err
                .to_string()
                .contains("EDI component `src` has connected FileInstance input port `10`"),
            "{label}: {hl7_err}"
        );
    }

    // Runtime interpreter refusal controls on a valid imported project.
    let valid_path = dir.path().join("valid-runtime.mfd");
    std::fs::write(&valid_path, &base)?;
    let valid_project = mfd::import_with_profile(
        &valid_path,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?
    .imported
    .project;
    let src_inst = sample_edi_source_instance();

    // Missing required parameter never falls back to preview value.
    let empty_exec = engine::ExecutionContext::new(&valid_path);
    assert!(matches!(
        engine::evaluate_source_endpoint_filenames(&valid_project, &empty_exec),
        Err(engine::PrimaryFilenameEvaluationError::Parameter(
            engine::EngineError::MissingRuntimeParameter { ref name, .. }
        )) if name == "InputEdi"
    ));

    for bad_text in ["", "*.edi", "order?.edi", "bad\nname.edi"] {
        let mut params = engine::RuntimeParameters::new();
        params.insert("InputEdi", Value::String(bad_text.into()))?;
        params.insert("OutputDir", Value::String("out".into()))?;
        let exec = engine::ExecutionContext::new(&valid_path).with_parameters(&params);
        assert!(
            matches!(
                engine::evaluate_source_endpoint_filenames(&valid_project, &exec),
                Err(engine::PrimaryFilenameEvaluationError::Plan(
                    mapping::PrimaryFilenameError::InvalidEndpointText { .. }
                ))
            ),
            "expected InvalidEndpointText for `{bad_text:?}`"
        );
    }

    for bad_dir in ["out/*", "out/a?b", "out/\tbad"] {
        let mut params = engine::RuntimeParameters::new();
        params.insert("InputEdi", Value::String("ok.edi".into()))?;
        params.insert("OutputDir", Value::String(bad_dir.into()))?;
        let exec = engine::ExecutionContext::new(&valid_path).with_parameters(&params);
        assert!(
            matches!(
                engine::evaluate_target_endpoint_filenames(&valid_project, &src_inst, &[], &exec),
                Err(engine::PrimaryFilenameEvaluationError::Plan(
                    mapping::PrimaryFilenameError::InvalidEndpointText { .. }
                ))
            ),
            "expected target InvalidEndpointText for `{bad_dir:?}`"
        );
    }
    // Also verify empty target filename is refused when target expression evaluates to "".
    let mut empty_target = make_base_project_helper();
    empty_target.graph.nodes.insert(
        1,
        Node::RuntimeParameter {
            name: "OutPath".into(),
            ty: ScalarType::String,
            preview: None,
        },
    );
    empty_target.target_options.endpoint_filename = Some(1);
    let mut empty_target_params = engine::RuntimeParameters::new();
    empty_target_params.insert("OutPath", Value::String(String::new()))?;
    let empty_target_exec =
        engine::ExecutionContext::new(&valid_path).with_parameters(&empty_target_params);
    assert!(matches!(
        engine::evaluate_target_endpoint_filenames(
            &empty_target,
            &Instance::Group(Default::default()),
            &[],
            &empty_target_exec
        ),
        Err(engine::PrimaryFilenameEvaluationError::Plan(
            mapping::PrimaryFilenameError::InvalidEndpointText { node: 1 }
        ))
    ));

    // Validation-time refusals on hand-built invalid projects.
    let make_base_project = make_base_project_helper;

    // 1. Source endpoint depending on SourceField.
    let mut source_dep = make_base_project();
    source_dep.source_options.endpoint_filename = Some(0);
    assert!(
        engine::validate(&source_dep)
            .iter()
            .any(|i| i.message.contains("cannot depend on source document data"))
    );

    // 2. Source endpoint calling a UserFunction whose body reads OwnedSourceField.
    let mut udf_source_dep = make_base_project();
    let fn_id = FunctionId::new(1);
    let param_id = FunctionParameterId::new(1);
    udf_source_dep.user_functions.insert(
        fn_id,
        UserFunction {
            library: "user".into(),
            name: "read_owned".into(),
            description: None,
            parameters: vec![FunctionParameter {
                id: param_id,
                name: "x".into(),
                ty: ScalarType::String,
            }],
            output_name: "result".into(),
            output_type: ScalarType::String,
            output: 1,
            body: Graph {
                nodes: [(
                    1,
                    Node::OwnedSourceField(OwnedSourceField {
                        source: OwnedSourceRef {
                            owner: SourceOwner::Primary,
                            path: vec!["Code".into()],
                        },
                        frame: None,
                    }),
                )]
                .into(),
            },
        },
    );
    udf_source_dep.graph.nodes.insert(
        1,
        Node::Const {
            value: Value::String("x".into()),
        },
    );
    udf_source_dep.graph.nodes.insert(
        2,
        Node::UserFunctionCall {
            function: fn_id,
            args: vec![1],
        },
    );
    udf_source_dep.source_options.endpoint_filename = Some(2);
    assert!(
        engine::validate(&udf_source_dep)
            .iter()
            .any(|i| i.message.contains("cannot depend on source document data"))
    );

    // 3. Extra source combining dynamic_path and endpoint_filename.
    let mut conflict_src = make_base_project();
    conflict_src.graph.nodes.insert(
        1,
        Node::Const {
            value: Value::String("extra.json".into()),
        },
    );
    conflict_src.extra_sources.push(NamedSource {
        name: "extra".into(),
        path: String::new(),
        schema: SchemaNode::group("Extra", vec![]),
        options: FormatOptions {
            endpoint_filename: Some(1),
            ..FormatOptions::default()
        },
        dynamic_path: Some(DynamicSourcePath::legacy(1, vec![])),
    });
    assert!(engine::validate(&conflict_src).iter().any(|i| {
        i.message
            .contains("cannot be combined with a dynamic source path")
    }));

    // 4. Target combining produces_documents() and endpoint_filename.
    let mut conflict_tgt = make_base_project();
    conflict_tgt.graph.nodes.insert(
        1,
        Node::Const {
            value: Value::String("doc.json".into()),
        },
    );
    conflict_tgt.extra_targets.push(NamedTarget {
        name: "docs".into(),
        path: None,
        schema: SchemaNode::group("Docs", vec![]),
        options: FormatOptions {
            endpoint_filename: Some(1),
            ..FormatOptions::default()
        },
        root: Scope {
            construction: ScopeConstruction::CollectDocuments,
            ..Default::default()
        },
    });
    assert!(engine::validate(&conflict_tgt).iter().any(|i| {
        i.message
            .contains("cannot be combined with dynamic document output")
    }));

    // 5. Non-string runtime expression fails with NonStringResult.
    let mut non_string = make_base_project();
    non_string.graph.nodes.insert(
        1,
        Node::RuntimeParameter {
            name: "Flag".into(),
            ty: ScalarType::Bool,
            preview: None,
        },
    );
    non_string.source_options.endpoint_filename = Some(1);
    assert!(engine::validate(&non_string).is_empty());
    let mut params = engine::RuntimeParameters::new();
    params.insert("Flag", Value::Bool(true))?;
    let exec = engine::ExecutionContext::new(&valid_path).with_parameters(&params);
    assert!(matches!(
        engine::evaluate_source_endpoint_filenames(&non_string, &exec),
        Err(engine::PrimaryFilenameEvaluationError::NonStringResult {
            node: 1,
            found: "bool"
        })
    ));
    Ok(())
}
