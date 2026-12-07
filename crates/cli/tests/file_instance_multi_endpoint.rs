use std::error::Error;
use std::path::Path;
use std::process::Command;

use ir::{Instance, ScalarType, SchemaNode, Value};
use mapping::{Binding, FormatOptions, Graph, Node, Project, Scope};
use serde_json::{Value as JsonValue, json};
use test_support::TempDir;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

fn write_x12_and_json_schemas(root: &Path) -> TestResult {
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
    Ok(())
}

fn edi_to_json_and_997_mfd() -> &'static str {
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
</vertices></graph></structure></component></mapping>"#
}

fn multi_json_to_edi_mfd() -> &'static str {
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
</vertices></graph></structure></component></mapping>"#
}

fn non_string_endpoint_project() -> Project {
    Project {
        execution_contract: None,
        source: SchemaNode::group("Src", vec![SchemaNode::scalar("Flag", ScalarType::Bool)]),
        target: SchemaNode::group("Dst", vec![SchemaNode::scalar("Out", ScalarType::String)]),
        source_path: None,
        target_path: None,
        source_options: FormatOptions {
            endpoint_filename: Some(1),
            ..FormatOptions::default()
        },
        target_options: FormatOptions {
            endpoint_filename: Some(2),
            ..FormatOptions::default()
        },
        extra_sources: Vec::new(),
        extra_targets: Vec::new(),
        failure_rules: Vec::new(),
        user_functions: Default::default(),
        graph: Graph {
            nodes: [
                (
                    0,
                    Node::Const {
                        value: Value::String("ok".into()),
                    },
                ),
                (
                    1,
                    Node::RuntimeParameter {
                        name: "SrcParam".into(),
                        ty: ScalarType::Bool,
                        preview: None,
                    },
                ),
                (
                    2,
                    Node::SourceField {
                        path: vec!["Flag".into()],
                        frame: None,
                    },
                ),
            ]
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
fn multi_endpoint_file_instance_cli_import_validate_and_codegen_emission() -> TestResult {
    let dir = TempDir::new("cli-file-instance-multi-endpoint")?;
    write_x12_and_json_schemas(dir.path())?;
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime");

    for (name, mfd_text) in [
        ("edi-to-json-997", edi_to_json_and_997_mfd()),
        ("multi-json-to-edi", multi_json_to_edi_mfd()),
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
            package_name: format!("ferrule-ep-{name}"),
            runtime_dependency: codegen_rust::RuntimeDependency::Path(
                runtime.display().to_string(),
            ),
        };
        let rust_a = codegen_rust::emit_with_endpoint_filenames(&endpoints, &rust_opts)?;
        let rust_b = codegen_rust::emit_with_endpoint_filenames(&endpoints, &rust_opts)?;
        assert_eq!(rust_a, rust_b, "{name} Rust emission must be deterministic");

        let csharp_a = codegen_csharp::emit_with_endpoint_filenames(&endpoints)?;
        let csharp_b = codegen_csharp::emit_with_endpoint_filenames(&endpoints)?;
        assert_eq!(
            csharp_a, csharp_b,
            "{name} C# emission must be deterministic"
        );
    }

    // Also verify non-string endpoint project emits cleanly for Rust and C#.
    let non_str = non_string_endpoint_project();
    let endpoints = codegen::lower_with_endpoint_filenames(&non_str)?;
    codegen_rust::emit_with_endpoint_filenames(
        &endpoints,
        &codegen_rust::Options {
            package_name: "ferrule-ep-non-string".into(),
            runtime_dependency: codegen_rust::RuntimeDependency::Path(
                runtime.display().to_string(),
            ),
        },
    )?;
    codegen_csharp::emit_with_endpoint_filenames(&endpoints)?;

    // Verify CLI refuses a negative control without overwriting an existing destination.
    let bad_mfd = dir.path().join("bad-cast.mfd");
    let keep_out = dir.path().join("keep.json");
    std::fs::write(
        &bad_mfd,
        edi_to_json_and_997_mfd().replace(
            r#"casttotargettypemode="cast-in-subtree""#,
            r#"casttotargettypemode="suppress-cast-in-subtree""#,
        ),
    )?;
    std::fs::write(&keep_out, b"keep-existing")?;
    let refused = Command::new(env!("CARGO_BIN_EXE_ferrule"))
        .args(["import-mfd", "--require-executable", "--mfd"])
        .arg(&bad_mfd)
        .arg("--out")
        .arg(&keep_out)
        .output()?;
    assert!(!refused.status.success(), "bad cast mode must refuse");
    assert_eq!(std::fs::read(&keep_out)?, b"keep-existing");
    Ok(())
}

#[cfg(feature = "codegen-tests")]
#[test]
fn multi_endpoint_file_instance_parity_across_interpreter_rust_and_csharp() -> TestResult {
    use std::path::PathBuf;

    let dir = TempDir::new("cli-file-instance-parity")?;
    write_x12_and_json_schemas(dir.path())?;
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

    // --- Scenario 1: Multi-target EDI -> JSON (cast-in-subtree) + 997 with outkey propagation ---
    {
        let mfd_path = dir.path().join("s1.mfd");
        std::fs::write(&mfd_path, edi_to_json_and_997_mfd())?;
        let project = mfd::import_with_profile(
            &mfd_path,
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )?
        .imported
        .project;

        let source_instance = Instance::Group(
            vec![(
                "Interchange".into(),
                Instance::Repeated(vec![Instance::Group(
                    vec![
                        (
                            "ISA".into(),
                            Instance::Group(
                                vec![(
                                    "ISA13".into(),
                                    Instance::Scalar(Value::String("000000321".into())),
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
                                                                "0009".into(),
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
                                                                "ORD-321".into(),
                                                            )),
                                                        ),
                                                        (
                                                            "F380".into(),
                                                            Instance::Scalar(Value::Int(42)),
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
        );

        let mut params = engine::RuntimeParameters::new();
        params.insert("InputEdi", Value::String("in/order-321.edi".into()))?;
        params.insert("OutputDir", Value::String("out".into()))?;
        let exec = engine::ExecutionContext::new(&mfd_path).with_parameters(&params);

        let expected_src = engine::evaluate_source_endpoint_filenames(&project, &exec)?;
        let expected_tgt =
            engine::evaluate_target_endpoint_filenames(&project, &source_instance, &[], &exec)?;
        let expected_outputs = engine::run_outputs_with_sources_and_context(
            &project,
            &source_instance,
            vec![],
            &exec,
        )?;
        let expected_json: JsonValue = serde_json::from_str(&format_json::to_string(
            &project.target,
            &expected_outputs.primary,
        )?)?;
        assert_eq!(expected_src.primary.as_deref(), Some("in/order-321.edi"));
        assert_eq!(
            expected_tgt.primary.as_deref(),
            Some("in/order-321.edi.json")
        );
        assert_eq!(
            expected_tgt.extras,
            vec![("ack-997".into(), "out/ack-000000321.edi".into())]
        );
        assert_eq!(
            expected_json,
            json!({
                "orderNumber": "ORD-321",
                "quantity": 42,
                "sourceFile": "in/order-321.edi"
            })
        );

        let endpoints = codegen::lower_with_endpoint_filenames(&project)?;
        let target_schema_bytes = serde_json::to_vec(&project.target)?;

        // Rust parity for Scenario 1
        let rust_dir = dir.path().join("s1-rust");
        let rust_artifacts = codegen_rust::emit_with_endpoint_filenames(
            &endpoints,
            &codegen_rust::Options {
                package_name: "s1_endpoints".into(),
                runtime_dependency: codegen_rust::RuntimeDependency::Path(
                    runtime_path.display().to_string(),
                ),
            },
        )?;
        write_artifacts(&rust_dir, &rust_artifacts)?;
        std::fs::write(rust_dir.join("target-schema.json"), &target_schema_bytes)?;
        let s1_rust_host = r#"use codegen_runtime::{ExecutionContext, NamedInput, RuntimeError, RuntimeParameters, serialize_json};
use ir::{Instance, Value};
use s1_endpoints::{
    EndpointFilenames, evaluate_source_endpoint_filenames, evaluate_target_endpoint_filenames,
    execute_outputs_with_context,
};
use serde_json::{Value as JsonValue, json};

fn sample_source() -> Instance {
    Instance::Group(vec![(
        "Interchange".into(),
        Instance::Repeated(vec![Instance::Group(vec![
            ("ISA".into(), Instance::Group(vec![("ISA13".into(), Instance::Scalar(Value::String("000000321".into())))].into())),
            ("Group".into(), Instance::Repeated(vec![Instance::Group(vec![(
                "Message_940".into(),
                Instance::Repeated(vec![Instance::Group(vec![
                    ("ST".into(), Instance::Group(vec![
                        ("F143".into(), Instance::Scalar(Value::String("940".into()))),
                        ("F329".into(), Instance::Scalar(Value::String("0009".into()))),
                    ].into())),
                    ("W05".into(), Instance::Group(vec![
                        ("F285".into(), Instance::Scalar(Value::String("ORD-321".into()))),
                        ("F380".into(), Instance::Scalar(Value::Int(42))),
                    ].into())),
                ].into())]),
            )].into())])),
        ].into())]),
    )].into())
}

fn main() {
    let source = sample_source();
    let mut params = RuntimeParameters::new();
    params.insert("InputEdi", Value::String("in/order-321.edi".into())).unwrap();
    params.insert("OutputDir", Value::String("out".into())).unwrap();
    let exec = ExecutionContext::new(std::path::Path::new("map.mfd")).with_parameters(&params);

    assert_eq!(
        evaluate_source_endpoint_filenames(&exec).unwrap(),
        EndpointFilenames {
            primary: Some("in/order-321.edi".into()),
            extras: vec![],
        }
    );
    assert_eq!(
        evaluate_target_endpoint_filenames(&source, &[], &exec).unwrap(),
        EndpointFilenames {
            primary: Some("in/order-321.edi.json".into()),
            extras: vec![("ack-997".into(), "out/ack-000000321.edi".into())],
        }
    );

    let outputs = execute_outputs_with_context(&source, &exec).unwrap();
    let schema = std::fs::read_to_string("target-schema.json").unwrap();
    let actual_json: JsonValue = serde_json::from_str(&serialize_json(&schema, &outputs.primary).unwrap()).unwrap();
    assert_eq!(
        actual_json,
        json!({"orderNumber": "ORD-321", "quantity": 42, "sourceFile": "in/order-321.edi"})
    );
    assert_eq!(outputs.extras.len(), 1);
    assert_eq!(outputs.extras[0].name, "ack-997");
    let ack_debug = format!("{:?}", outputs.extras[0].instance);
    assert!(ack_debug.contains("000000321") && ack_debug.contains("0009"), "{ack_debug}");

    // Negative controls: missing required parameter (no preview fallback).
    let empty_exec = ExecutionContext::new(std::path::Path::new("map.mfd"));
    assert!(matches!(
        evaluate_source_endpoint_filenames(&empty_exec),
        Err(RuntimeError::MissingRuntimeParameter { ref name, .. }) if name == "InputEdi"
    ));

    // Negative controls: empty, wildcard, control character on source and target.
    for bad in ["", "*.edi", "order?.edi", "bad\nname.edi"] {
        let mut bad_params = RuntimeParameters::new();
        bad_params.insert("InputEdi", Value::String(bad.into())).unwrap();
        bad_params.insert("OutputDir", Value::String("out".into())).unwrap();
        let bad_exec = ExecutionContext::new(std::path::Path::new("map.mfd")).with_parameters(&bad_params);
        assert!(matches!(
            evaluate_source_endpoint_filenames(&bad_exec),
            Err(RuntimeError::InvalidFilenameEndpoint { .. })
        ));
    }
    for bad in ["out/*", "out/a?b", "out/\tbad"] {
        let mut bad_params = RuntimeParameters::new();
        bad_params.insert("InputEdi", Value::String("ok.edi".into())).unwrap();
        bad_params.insert("OutputDir", Value::String(bad.into())).unwrap();
        let bad_exec = ExecutionContext::new(std::path::Path::new("map.mfd")).with_parameters(&bad_params);
        assert!(matches!(
            evaluate_target_endpoint_filenames(&source, &[], &bad_exec),
            Err(RuntimeError::InvalidFilenameEndpoint { .. })
        ));
    }

    // Negative control: unexpected named input.
    let extra = Instance::Group(Default::default());
    assert!(matches!(
        evaluate_target_endpoint_filenames(&source, &[NamedInput { name: "unexpected", instance: &extra }], &exec),
        Err(RuntimeError::UnexpectedNamedSource { ref name }) if name == "unexpected"
    ));
}
"#;
        run_rust(&rust_dir, s1_rust_host)?;

        // C# parity for Scenario 1
        let csharp_dir = dir.path().join("s1-csharp");
        let csharp_artifacts = codegen_csharp::emit_with_endpoint_filenames(&endpoints)?;
        write_artifacts(&csharp_dir, &csharp_artifacts)?;
        std::fs::write(csharp_dir.join("target-schema.json"), &target_schema_bytes)?;
        let s1_csharp_host = r#"using System.Text.Json.Nodes;
using Ferrule.Generated;
using Ferrule.Runtime;

static FerruleInstance G(params (string Name, FerruleInstance Value)[] fields) =>
    new FerruleGroup(fields.Select(f => new FerruleField(f.Name, f.Value)));
static FerruleInstance R(params FerruleInstance[] items) => new FerruleRepeated(items);
static FerruleInstance S(string s) => new FerruleScalar(FerruleValue.FromString(s));
static FerruleInstance I(long n) => new FerruleScalar(FerruleValue.FromInt64(n));

var source = G(("Interchange", R(G(
    ("ISA", G(("ISA13", S("000000321")))),
    ("Group", R(G(("Message_940", R(G(
        ("ST", G(("F143", S("940")), ("F329", S("0009")))),
        ("W05", G(("F285", S("ORD-321")), ("F380", I(42))))
    ))))))
))));

static FerruleExecutionContext Exec(params (string Name, FerruleValue Value)[] items) =>
    FerruleExecutionContext.WithParameters(
        "map.mfd",
        new FerruleRuntimeParameters(items.Select(i => new KeyValuePair<string, FerruleValue>(i.Name, i.Value))));

var exec = Exec(
    ("InputEdi", FerruleValue.FromString("in/order-321.edi")),
    ("OutputDir", FerruleValue.FromString("out")));

var srcNames = GeneratedMapping.EvaluateSourceEndpointFilenames(exec);
if (srcNames.Primary != "in/order-321.edi" || srcNames.Extras.Count != 0)
    throw new Exception($"Source filename mismatch: {srcNames}");

var tgtNames = GeneratedMapping.EvaluateTargetEndpointFilenames(source, Array.Empty<NamedInput>(), exec);
if (tgtNames.Primary != "in/order-321.edi.json"
    || tgtNames.Extras.Count != 1
    || tgtNames.Extras[0].Name != "ack-997"
    || tgtNames.Extras[0].Path != "out/ack-000000321.edi")
    throw new Exception($"Target filename mismatch: {tgtNames}");

var outputs = GeneratedMapping.ExecuteOutputs(source, exec);
var schema = File.ReadAllText("target-schema.json");
var actualJson = JsonNode.Parse(FerruleJson.Serialize(schema, outputs.Primary))!;
var expectedJson = JsonNode.Parse("""{"orderNumber":"ORD-321","quantity":42,"sourceFile":"in/order-321.edi"}""")!;
if (!JsonNode.DeepEquals(actualJson, expectedJson))
    throw new Exception($"Primary JSON mismatch: {actualJson.ToJsonString()}");
if (outputs.Extras.Count != 1 || outputs.Extras[0].Name != "ack-997")
    throw new Exception("Missing ack-997 output");

// Negative control: missing required parameter (no preview fallback).
try
{
    GeneratedMapping.EvaluateSourceEndpointFilenames(Exec());
    throw new Exception("Expected MissingRuntimeParameter");
}
catch (FerruleRuntimeException ex) when (ex.Error == FerruleRuntimeError.MissingRuntimeParameter && ex.RuntimeParameter == "InputEdi") { }

// Negative controls: empty, wildcard, control character on source and target.
foreach (var bad in new[] { "", "*.edi", "order?.edi", "bad\nname.edi" })
{
    var badExec = Exec(("InputEdi", FerruleValue.FromString(bad)), ("OutputDir", FerruleValue.FromString("out")));
    try
    {
        GeneratedMapping.EvaluateSourceEndpointFilenames(badExec);
        throw new Exception($"Expected invalid source filename failure for {bad}");
    }
    catch (InvalidOperationException) { }
}
foreach (var bad in new[] { "out/*", "out/a?b", "out/\tbad" })
{
    var badExec = Exec(("InputEdi", FerruleValue.FromString("ok.edi")), ("OutputDir", FerruleValue.FromString(bad)));
    try
    {
        GeneratedMapping.EvaluateTargetEndpointFilenames(source, Array.Empty<NamedInput>(), badExec);
        throw new Exception($"Expected invalid target filename failure for {bad}");
    }
    catch (InvalidOperationException) { }
}

// Negative control: unexpected named source.
try
{
    GeneratedMapping.EvaluateTargetEndpointFilenames(source, new[] { new NamedInput("unexpected", G()) }, exec);
    throw new Exception("Expected UnexpectedNamedSource");
}
catch (FerruleRuntimeException ex) when (ex.Error == FerruleRuntimeError.UnexpectedNamedSource) { }
"#;
        run_csharp(&csharp_dir, s1_csharp_host)?;
    }

    // --- Scenario 2: Multi-JSON (primary + extra source) -> EDI target ---
    {
        let mfd_path = dir.path().join("s2.mfd");
        std::fs::write(&mfd_path, multi_json_to_edi_mfd())?;
        let project = mfd::import_with_profile(
            &mfd_path,
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )?
        .imported
        .project;

        let mut params = engine::RuntimeParameters::new();
        params.insert("BaseDir", Value::String("in".into()))?;
        params.insert("OrderFile", Value::String("ord-55.json".into()))?;
        params.insert("PartnerFile", Value::String("in/partner.json".into()))?;
        params.insert("OutDir", Value::String("out".into()))?;
        let exec = engine::ExecutionContext::new(&mfd_path).with_parameters(&params);

        let primary_src =
            format_json::from_str(r#"{"orderNumber":"ORD-55","quantity":9}"#, &project.source)?;
        let partner_src = format_json::from_str(
            r#"{"partnerCode":"ACME01"}"#,
            &project.extra_sources[0].schema,
        )?;
        let expected_src = engine::evaluate_source_endpoint_filenames(&project, &exec)?;
        let expected_tgt = engine::evaluate_target_endpoint_filenames(
            &project,
            &primary_src,
            &[("partner-in", &partner_src)],
            &exec,
        )?;
        assert_eq!(expected_src.primary.as_deref(), Some("in/ord-55.json"));
        assert_eq!(
            expected_src.extras,
            vec![("partner-in".into(), "in/partner.json".into())]
        );
        assert_eq!(
            expected_tgt.primary.as_deref(),
            Some("out/ORD-55-ACME01.edi")
        );

        let endpoints = codegen::lower_with_endpoint_filenames(&project)?;

        // Rust parity for Scenario 2
        let rust_dir = dir.path().join("s2-rust");
        let rust_artifacts = codegen_rust::emit_with_endpoint_filenames(
            &endpoints,
            &codegen_rust::Options {
                package_name: "s2_endpoints".into(),
                runtime_dependency: codegen_rust::RuntimeDependency::Path(
                    runtime_path.display().to_string(),
                ),
            },
        )?;
        write_artifacts(&rust_dir, &rust_artifacts)?;
        let s2_rust_host = r#"use codegen_runtime::{ExecutionContext, NamedInput, RuntimeError, RuntimeParameters};
use ir::{Instance, Value};
use s2_endpoints::{
    EndpointFilenames, evaluate_source_endpoint_filenames, evaluate_target_endpoint_filenames,
    execute_outputs_with_sources_and_context,
};

fn main() {
    let mut params = RuntimeParameters::new();
    params.insert("BaseDir", Value::String("in".into())).unwrap();
    params.insert("OrderFile", Value::String("ord-55.json".into())).unwrap();
    params.insert("PartnerFile", Value::String("in/partner.json".into())).unwrap();
    params.insert("OutDir", Value::String("out".into())).unwrap();
    let exec = ExecutionContext::new(std::path::Path::new("map.mfd")).with_parameters(&params);

    assert_eq!(
        evaluate_source_endpoint_filenames(&exec).unwrap(),
        EndpointFilenames {
            primary: Some("in/ord-55.json".into()),
            extras: vec![("partner-in".into(), "in/partner.json".into())],
        }
    );

    let primary_src = Instance::Group(vec![
        ("orderNumber".into(), Instance::Scalar(Value::String("ORD-55".into()))),
        ("quantity".into(), Instance::Scalar(Value::Int(9))),
    ].into());
    let partner_src = Instance::Group(vec![
        ("partnerCode".into(), Instance::Scalar(Value::String("ACME01".into()))),
    ].into());
    let extras = [NamedInput { name: "partner-in", instance: &partner_src }];

    assert_eq!(
        evaluate_target_endpoint_filenames(&primary_src, &extras, &exec).unwrap(),
        EndpointFilenames {
            primary: Some("out/ORD-55-ACME01.edi".into()),
            extras: vec![],
        }
    );

    let outputs = execute_outputs_with_sources_and_context(&primary_src, &extras, &exec).unwrap();
    let debug = format!("{:?}", outputs.primary);
    assert!(debug.contains("ORD-55") && debug.contains("ACME01"), "{debug}");

    // Negative control: missing required named source.
    assert!(matches!(
        evaluate_target_endpoint_filenames(&primary_src, &[], &exec),
        Err(RuntimeError::MissingNamedSource { name: "partner-in" })
    ));

    // Negative control: wildcard inside partner field feeding target filename.
    let bad_partner = Instance::Group(vec![
        ("partnerCode".into(), Instance::Scalar(Value::String("BAD*CODE".into()))),
    ].into());
    assert!(matches!(
        evaluate_target_endpoint_filenames(&primary_src, &[NamedInput { name: "partner-in", instance: &bad_partner }], &exec),
        Err(RuntimeError::InvalidFilenameEndpoint { .. })
    ));

    // Negative control: missing extra source parameter.
    let mut missing_partner = RuntimeParameters::new();
    missing_partner.insert("BaseDir", Value::String("in".into())).unwrap();
    missing_partner.insert("OrderFile", Value::String("ord-55.json".into())).unwrap();
    let missing_exec = ExecutionContext::new(std::path::Path::new("map.mfd")).with_parameters(&missing_partner);
    assert!(matches!(
        evaluate_source_endpoint_filenames(&missing_exec),
        Err(RuntimeError::MissingRuntimeParameter { ref name, .. }) if name == "PartnerFile"
    ));
}
"#;
        run_rust(&rust_dir, s2_rust_host)?;

        // C# parity for Scenario 2
        let csharp_dir = dir.path().join("s2-csharp");
        let csharp_artifacts = codegen_csharp::emit_with_endpoint_filenames(&endpoints)?;
        write_artifacts(&csharp_dir, &csharp_artifacts)?;
        let s2_csharp_host = r#"using Ferrule.Generated;
using Ferrule.Runtime;

static FerruleInstance G(params (string Name, FerruleInstance Value)[] fields) =>
    new FerruleGroup(fields.Select(f => new FerruleField(f.Name, f.Value)));
static FerruleInstance S(string s) => new FerruleScalar(FerruleValue.FromString(s));
static FerruleInstance I(long n) => new FerruleScalar(FerruleValue.FromInt64(n));
static FerruleExecutionContext Exec(params (string Name, FerruleValue Value)[] items) =>
    FerruleExecutionContext.WithParameters(
        "map.mfd",
        new FerruleRuntimeParameters(items.Select(i => new KeyValuePair<string, FerruleValue>(i.Name, i.Value))));

var exec = Exec(
    ("BaseDir", FerruleValue.FromString("in")),
    ("OrderFile", FerruleValue.FromString("ord-55.json")),
    ("PartnerFile", FerruleValue.FromString("in/partner.json")),
    ("OutDir", FerruleValue.FromString("out")));

var srcNames = GeneratedMapping.EvaluateSourceEndpointFilenames(exec);
if (srcNames.Primary != "in/ord-55.json"
    || srcNames.Extras.Count != 1
    || srcNames.Extras[0].Name != "partner-in"
    || srcNames.Extras[0].Path != "in/partner.json")
    throw new Exception($"Multi-JSON source filenames mismatch: {srcNames}");

var primarySrc = G(("orderNumber", S("ORD-55")), ("quantity", I(9)));
var partnerSrc = G(("partnerCode", S("ACME01")));
var extras = new[] { new NamedInput("partner-in", partnerSrc) };

var tgtNames = GeneratedMapping.EvaluateTargetEndpointFilenames(primarySrc, extras, exec);
if (tgtNames.Primary != "out/ORD-55-ACME01.edi" || tgtNames.Extras.Count != 0)
    throw new Exception($"Multi-JSON target filename mismatch: {tgtNames}");

var outputs = GeneratedMapping.ExecuteOutputsWithSources(primarySrc, extras, exec);
if (outputs.Primary is not FerruleGroup)
    throw new Exception("Expected EDI group output");

// Negative control: missing named extra source.
try
{
    GeneratedMapping.EvaluateTargetEndpointFilenames(primarySrc, Array.Empty<NamedInput>(), exec);
    throw new Exception("Expected MissingNamedSource");
}
catch (FerruleRuntimeException ex) when (ex.Error == FerruleRuntimeError.MissingNamedSource) { }

// Negative control: wildcard in partner field feeding target filename.
try
{
    var badPartner = G(("partnerCode", S("BAD*CODE")));
    GeneratedMapping.EvaluateTargetEndpointFilenames(primarySrc, new[] { new NamedInput("partner-in", badPartner) }, exec);
    throw new Exception("Expected InvalidOperationException for wildcard");
}
catch (InvalidOperationException) { }

// Negative control: missing PartnerFile parameter.
try
{
    var partialExec = Exec(("BaseDir", FerruleValue.FromString("in")), ("OrderFile", FerruleValue.FromString("ord-55.json")));
    GeneratedMapping.EvaluateSourceEndpointFilenames(partialExec);
    throw new Exception("Expected MissingRuntimeParameter");
}
catch (FerruleRuntimeException ex) when (ex.Error == FerruleRuntimeError.MissingRuntimeParameter && ex.RuntimeParameter == "PartnerFile") { }
"#;
        run_csharp(&csharp_dir, s2_csharp_host)?;
    }

    // --- Scenario 3: Non-string endpoint filename expression (Bool / Null) ---
    {
        let project = non_string_endpoint_project();
        let mut params = engine::RuntimeParameters::new();
        params.insert("SrcParam", Value::Bool(true))?;
        let exec = engine::ExecutionContext::new(dir.path()).with_parameters(&params);
        let src =
            Instance::Group(vec![("Flag".into(), Instance::Scalar(Value::Bool(false)))].into());
        assert!(matches!(
            engine::evaluate_source_endpoint_filenames(&project, &exec),
            Err(engine::PrimaryFilenameEvaluationError::NonStringResult {
                node: 1,
                found: "bool"
            })
        ));
        assert!(matches!(
            engine::evaluate_target_endpoint_filenames(&project, &src, &[], &exec),
            Err(engine::PrimaryFilenameEvaluationError::NonStringResult {
                node: 2,
                found: "bool"
            })
        ));

        let endpoints = codegen::lower_with_endpoint_filenames(&project)?;

        let rust_dir = dir.path().join("s3-rust");
        let rust_artifacts = codegen_rust::emit_with_endpoint_filenames(
            &endpoints,
            &codegen_rust::Options {
                package_name: "s3_endpoints".into(),
                runtime_dependency: codegen_rust::RuntimeDependency::Path(
                    runtime_path.display().to_string(),
                ),
            },
        )?;
        write_artifacts(&rust_dir, &rust_artifacts)?;
        let s3_rust_host = r#"use codegen_runtime::{ExecutionContext, RuntimeError, RuntimeParameters};
use ir::{Instance, Value};
use s3_endpoints::{evaluate_source_endpoint_filenames, evaluate_target_endpoint_filenames};

fn main() {
    let mut params = RuntimeParameters::new();
    params.insert("SrcParam", Value::Bool(true)).unwrap();
    let exec = ExecutionContext::new(std::path::Path::new("map.mfd")).with_parameters(&params);
    assert!(matches!(
        evaluate_source_endpoint_filenames(&exec),
        Err(RuntimeError::PrimaryFilenameType { node: 1, found: "bool" })
    ));
    let src = Instance::Group(vec![("Flag".into(), Instance::Scalar(Value::Bool(false)))].into());
    assert!(matches!(
        evaluate_target_endpoint_filenames(&src, &[], &exec),
        Err(RuntimeError::PrimaryFilenameType { node: 2, found: "bool" })
    ));
    let missing_flag = Instance::Group(Default::default());
    assert!(matches!(
        evaluate_target_endpoint_filenames(&missing_flag, &[], &exec),
        Err(RuntimeError::PrimaryFilenameType { node: 2, found: "null" })
    ));
}
"#;
        run_rust(&rust_dir, s3_rust_host)?;

        let csharp_dir = dir.path().join("s3-csharp");
        let csharp_artifacts = codegen_csharp::emit_with_endpoint_filenames(&endpoints)?;
        write_artifacts(&csharp_dir, &csharp_artifacts)?;
        let s3_csharp_host = r#"using Ferrule.Generated;
using Ferrule.Runtime;

var exec = FerruleExecutionContext.WithParameters(
    "map.mfd",
    new FerruleRuntimeParameters(new[] { new KeyValuePair<string, FerruleValue>("SrcParam", FerruleValue.FromBoolean(true)) }));

try
{
    GeneratedMapping.EvaluateSourceEndpointFilenames(exec);
    throw new Exception("Expected PrimaryFilenameType on source");
}
catch (FerruleRuntimeException ex) when (ex.Error == FerruleRuntimeError.PrimaryFilenameType && ex.Node == 1u && ex.FoundKind == FerruleValueKind.Bool) { }

var src = new FerruleGroup(new[] { new FerruleField("Flag", new FerruleScalar(FerruleValue.FromBoolean(false))) });
try
{
    GeneratedMapping.EvaluateTargetEndpointFilenames(src, Array.Empty<NamedInput>(), exec);
    throw new Exception("Expected PrimaryFilenameType on target bool");
}
catch (FerruleRuntimeException ex) when (ex.Error == FerruleRuntimeError.PrimaryFilenameType && ex.Node == 2u && ex.FoundKind == FerruleValueKind.Bool) { }

var empty = new FerruleGroup(Array.Empty<FerruleField>());
try
{
    GeneratedMapping.EvaluateTargetEndpointFilenames(empty, Array.Empty<NamedInput>(), exec);
    throw new Exception("Expected PrimaryFilenameType on target null");
}
catch (FerruleRuntimeException ex) when (ex.Error == FerruleRuntimeError.PrimaryFilenameType && ex.Node == 2u && ex.FoundKind == FerruleValueKind.Null) { }
"#;
        run_csharp(&csharp_dir, s3_csharp_host)?;
    }

    Ok(())
}
