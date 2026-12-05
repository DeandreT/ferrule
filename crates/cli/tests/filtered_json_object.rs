use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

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

fn write_filtered_singular_design(root: &Path) -> PathBuf {
    let data = |prefix: &str, count| {
        (1..=count)
            .map(|index| format!(r#"<Data name="{prefix}{index:02}" type="string"/>"#))
            .collect::<String>()
    };
    std::fs::write(
        root.join("Envelope.Config"),
        format!(
            r#"<Config><Format standard="X12"/><Group name="Envelope">
            <Segment name="ISA">{}<Condition path="ISA12" value="00501"/></Segment>
            <Group name="Group" maxOccurs="unbounded">
            <Segment name="GS">{}<Condition path="GS08" value="005010"/></Segment>
            <Select field="ST/ST01"/>
            <Segment name="GE">{}</Segment></Group>
            <Segment name="IEA">{}</Segment></Group></Config>"#,
            data("ISA", 16),
            data("GS", 8),
            data("GE", 2),
            data("IEA", 2)
        ),
    )
    .unwrap();
    std::fs::write(
        root.join("940.Config"),
        r#"<Config><Format standard="X12"/><Message><MessageType>940</MessageType>
        <Group name="Transaction">
        <Segment name="ST"><Data name="ST01" type="string"/><Data name="ST02" type="string"/><Condition path="ST01" value="940"/></Segment>
        <Group name="Party" minOccurs="0" maxOccurs="unbounded">
            <Segment name="N1"><Data name="N101" type="string"/><Data name="N102" type="string"/></Segment>
            <Segment name="N3" minOccurs="0"><Data name="N301" type="string"/></Segment>
        </Group>
        <Segment name="SE"><Data name="SE01" type="string"/><Data name="SE02" type="string"/></Segment>
        </Group></Message></Config>"#,
    )
    .unwrap();
    std::fs::write(
        root.join("target.schema.json"),
        json!({
            "type": "object",
            "properties": {
                "shipTo": {
                    "type": "object",
                    "properties": {
                        "address": {
                            "type": "object",
                            "properties": {
                                "name": {"type": "string"},
                                "street": {"type": "string"}
                            }
                        }
                    }
                },
                "markFor": {
                    "type": "object",
                    "properties": {
                        "address": {
                            "type": "object",
                            "properties": {
                                "name": {"type": "string"},
                                "street": {"type": "string"}
                            }
                        }
                    }
                },
                "status": {"type": "string"}
            }
        })
        .to_string(),
    )
    .unwrap();
    let design = root.join("mapping.mfd");
    std::fs::write(
        &design,
        r#"<mapping version="26"><component name="map"><structure><children>
        <component name="source" library="text" kind="16"><data><root><entry name="document"><entry name="Envelope"><entry name="Group"><entry name="Message"><entry name="Party" outkey="10"><entry name="N1" outkey="13"><entry name="N101" outkey="11"/><entry name="N102" outkey="12"/></entry><entry name="N3"><entry name="N301" outkey="15"/></entry></entry></entry></entry></entry></entry></root><text type="edi" kind="EDIX12" config="940.Config" inputinstance="source.x12"/></data></component>
        <component name="target" library="json" kind="31"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
            <entry name="shipTo" type="json-property"><entry name="object"><entry name="address" type="json-property"><entry name="object" inpkey="40"><entry name="name" type="json-property"><entry name="string" inpkey="41"/></entry><entry name="street" type="json-property"><entry name="string" inpkey="42"/></entry></entry></entry></entry></entry>
            <entry name="markFor" type="json-property"><entry name="object" inpkey="55"><entry name="address" type="json-property"><entry name="object" inpkey="50"><entry name="name" type="json-property"><entry name="string" inpkey="51"/></entry><entry name="street" type="json-property"><entry name="string" inpkey="52"/></entry></entry></entry></entry></entry>
            <entry name="status" type="json-property"><entry name="string" inpkey="43"/></entry>
        </entry></entry></entry></entry></root><json schema="target.schema.json" outputinstance="target.json"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint key="100"/></targets><data><constant value="ST" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint key="101"/></targets><data><constant value="MF" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint key="102"/></targets><data><constant value="OK" datatype="string"/></data></component>
        <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
        <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources><targets><datapoint pos="0" key="32"/></targets></component>
        <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="23"/><datapoint pos="1" key="24"/></sources><targets><datapoint pos="0" key="25"/></targets></component>
        <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="33"/><datapoint pos="1" key="34"/></sources><targets><datapoint pos="0" key="35"/></targets></component>
        </children><connections>
        <edge from="13" to="30"/><edge from="11" to="20"/><edge from="100" to="21"/><edge from="22" to="31"/>
        <edge from="13" to="33"/><edge from="11" to="23"/><edge from="101" to="24"/><edge from="25" to="34"/>
        <edge from="32" to="40"/><edge from="12" to="41"/><edge from="15" to="42"/>
        <edge from="35" to="55"/><edge from="35" to="50"/><edge from="12" to="51"/><edge from="15" to="52"/>
        <edge from="102" to="43"/>
        </connections></structure></component></mapping>"#,
    )
    .unwrap();
    design
}

fn parity_cases() -> Vec<Value> {
    let wrap_x12 = |segments: &str| {
        let count = segments.matches('~').count() + 2;
        format!(
            "ISA*00*          *00*          *ZZ*GENERIC-SENDER *ZZ*GENERIC-RECEIVE*261111*1200*^*00501*000000001*0*P*:~GS*OW*GENERIC*GENERIC*20261111*1200*1*X*005010~ST*940*0001~{segments}SE*{count}*0001~GE*1*1~IEA*1*000000001~"
        )
    };
    vec![
        json!({
            "name": "empty_match",
            "wire": wrap_x12("N1*BT*BILL PARTY~N3*100 BILL WAY~"),
            "expected": {"shipTo": {}, "status": "OK"}
        }),
        json!({
            "name": "single_match",
            "wire": wrap_x12("N1*BT*BILL PARTY~N1*ST*SHIP ONE~N3*10 MAIN ST~N1*MF*MARK ONE~N3*20 DOCK RD~"),
            "expected": {
                "shipTo": {"address": {"name": "SHIP ONE", "street": "10 MAIN ST"}},
                "markFor": {"address": {"name": "MARK ONE", "street": "20 DOCK RD"}},
                "status": "OK"
            }
        }),
        json!({
            "name": "multiple_matches_selects_first",
            "wire": wrap_x12("N1*ST*FIRST SHIP~N3*1 FIRST AVE~N1*ST*SECOND SHIP~N3*2 SECOND AVE~N1*MF*FIRST MARK~N3*3 THIRD BLVD~N1*MF*SECOND MARK~N3*4 FOURTH CT~"),
            "expected": {
                "shipTo": {"address": {"name": "FIRST SHIP", "street": "1 FIRST AVE"}},
                "markFor": {"address": {"name": "FIRST MARK", "street": "3 THIRD BLVD"}},
                "status": "OK"
            }
        }),
    ]
}

#[test]
fn filtered_singular_json_objects_emit_rust_and_csharp_and_run_in_interpreter() {
    let dir = FixtureDir::new("filtered_json_object_emit");
    let design = write_filtered_singular_design(&dir.0);
    let imported = mfd::import_with_profile(
        &design,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )
    .unwrap()
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    for case in &parity_cases() {
        let input = format_edi::x12::from_str(
            case["wire"].as_str().unwrap(),
            &imported.project.source,
            imported.project.source_options.lenient_segments,
        )
        .unwrap();
        let output = engine::run(&imported.project, &input).unwrap();
        let actual: Value = serde_json::from_str(
            &format_json::to_string(&imported.project.target, &output).unwrap(),
        )
        .unwrap();
        assert_eq!(actual, case["expected"], "interpreter {}", case["name"]);
    }

    let program = codegen::lower(&imported.project).unwrap();
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime");
    codegen_rust::emit(
        &program,
        &codegen_rust::Options {
            package_name: "filtered-json-object-emit".into(),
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
fn filtered_singular_json_objects_match_interpreter_rust_and_csharp()
-> Result<(), Box<dyn std::error::Error>> {
    use std::process::Command;

    use cli::{GenerateTarget, generate_project};

    const RUST_HOST: &str = r#"use codegen_runtime::serialize_json;
use ferrule_generated_mapping::execute;
use ir::SchemaNode;

fn main() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read("cases.json").unwrap()).unwrap();
    let source_schema: SchemaNode =
        serde_json::from_slice(&std::fs::read("source-schema.json").unwrap()).unwrap();
    let target_schema = std::fs::read_to_string("target-schema.json").unwrap();
    for case in &cases {
        let wire = case["wire"].as_str().unwrap();
        let input = format_edi::x12::from_str(wire, &source_schema, true).unwrap();
        let output = execute(&input).unwrap();
        let actual: serde_json::Value =
            serde_json::from_str(&serialize_json(&target_schema, &output).unwrap()).unwrap();
        assert_eq!(actual, case["expected"], "case {}", case["name"]);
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
    var expected = JsonNode.Parse(test.GetProperty("expected").GetRawText())!;
    var actual = JsonNode.Parse(FerruleJson.Serialize(targetSchema, GeneratedMapping.Execute(input)))!;
    if (!JsonNode.DeepEquals(actual, expected))
    {
        throw new Exception($"Mismatch for {name}:\nexpected: {expected.ToJsonString()}\nactual:   {actual.ToJsonString()}");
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
"#;

    fn encode_instance(instance: &ir::Instance) -> Value {
        match instance {
            ir::Instance::Group(fields) => json!({
                "kind": "group",
                "fields": fields.iter().map(|(name, value)| json!({
                    "name": name,
                    "value": encode_instance(value),
                })).collect::<Vec<_>>(),
            }),
            ir::Instance::Repeated(items) => json!({
                "kind": "repeated",
                "items": items.iter().map(encode_instance).collect::<Vec<_>>(),
            }),
            ir::Instance::Scalar(value) => json!({
                "kind": "scalar",
                "value": match value {
                    ir::Value::Null => Value::Null,
                    ir::Value::String(text) => Value::String(text.clone()),
                    ir::Value::Int(number) => json!(number),
                    ir::Value::Bool(flag) => Value::Bool(*flag),
                    other => panic!("unexpected scalar value in X12 fixture: {other:?}"),
                }
            }),
            other => panic!("unexpected instance in X12 fixture: {other:?}"),
        }
    }

    let directory = FixtureDir::new("filtered_json_object_parity");
    let host_target = std::env::var_os("FERRULE_CODEGEN_HOST_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| directory.0.join("cargo-target"));
    let design = write_filtered_singular_design(&directory.0);
    let imported = mfd::import_with_profile(
        &design,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);

    let mut cases = parity_cases();
    for case in &mut cases {
        let input = format_edi::x12::from_str(
            case["wire"].as_str().unwrap(),
            &imported.project.source,
            imported.project.source_options.lenient_segments,
        )?;
        case["instance"] = encode_instance(&input);
    }
    let project_path = directory.0.join("project.json");
    std::fs::write(
        &project_path,
        mapping::project_file::encode_pretty(&imported.project)?,
    )?;
    let cases_bytes = serde_json::to_vec_pretty(&cases)?;
    let source_schema_bytes = serde_json::to_vec_pretty(&imported.project.source)?;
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
                "\nserde_json = {{ version = \"1\", features = [\"preserve_order\"] }}\nir = {{ path = {} }}\nformat-edi = {{ path = {} }}\n\n[workspace]",
                dependency("ir")?,
                dependency("format-edi")?
            ),
            1,
        ),
    )?;
    std::fs::write(rust_output.join("cases.json"), &cases_bytes)?;
    std::fs::write(rust_output.join("source-schema.json"), &source_schema_bytes)?;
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
