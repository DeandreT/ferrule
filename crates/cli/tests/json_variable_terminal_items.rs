use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

struct FixtureDir(PathBuf);

impl FixtureDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ferrule_cli_terminal_items_{label}_{}_{}",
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

fn write_terminal_item_design(root: &Path) -> PathBuf {
    std::fs::write(
        root.join("source.schema.json"),
        r#"{
  "type": "object",
  "additionalProperties": false,
  "required": ["batches", "catalog", "facility"],
  "properties": {
    "batches": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["code", "status", "lines"],
        "properties": {
          "code": { "type": "string" },
          "status": { "type": "string" },
          "lines": {
            "type": "array",
            "items": {
              "type": "object",
              "additionalProperties": false,
              "required": ["sku", "qty"],
              "properties": {
                "sku": { "type": "string" },
                "qty": { "type": "integer" }
              }
            }
          }
        }
      }
    },
    "catalog": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["sku", "label"],
        "properties": {
          "sku": { "type": "string" },
          "label": { "type": "string" }
        }
      }
    },
    "facility": {
      "type": "array",
      "minItems": 1,
      "maxItems": 1,
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["siteCode", "region"],
        "properties": {
          "siteCode": { "type": "string" },
          "region": { "type": "string" }
        }
      }
    }
  }
}"#,
    )
    .unwrap();

    std::fs::write(
        root.join("target.schema.json"),
        r#"{
  "type": "object",
  "additionalProperties": false,
  "properties": {
    "sites": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "properties": {
          "siteCode": { "type": "string" },
          "region": { "type": "string" }
        }
      }
    },
    "firstBatch": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "properties": {
          "code": { "type": "string" }
        }
      }
    },
    "shipments": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "properties": {
          "code": { "type": "string" },
          "items": {
            "type": "array",
            "items": {
              "type": "object",
              "additionalProperties": false,
              "properties": {
                "sku": { "type": "string" },
                "label": { "type": "string" },
                "qty": { "type": "integer" }
              }
            }
          }
        }
      }
    }
  }
}"#,
    )
    .unwrap();

    let design = root.join("design.mfd");
    std::fs::write(
        &design,
        r#"<mapping version="26">
  <component name="defaultmap" library="core" uid="1" kind="0">
    <structure>
      <children>
        <component name="Source" library="json" uid="10" kind="31">
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="batches" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="100">
                              <entry name="code" type="json-property"><entry name="string" outkey="101"/></entry>
                              <entry name="status" type="json-property"><entry name="string" outkey="102"/></entry>
                              <entry name="lines" type="json-property">
                                <entry name="array">
                                  <entry name="item" type="json-item">
                                    <entry name="object" outkey="103">
                                      <entry name="sku" type="json-property"><entry name="string" outkey="104"/></entry>
                                      <entry name="qty" type="json-property"><entry name="integer" outkey="105"/></entry>
                                    </entry>
                                  </entry>
                                </entry>
                              </entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                      <entry name="catalog" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="110">
                              <entry name="sku" type="json-property"><entry name="string" outkey="111"/></entry>
                              <entry name="label" type="json-property"><entry name="string" outkey="112"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                      <entry name="facility" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" outkey="120"/>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="source.schema.json" inputinstance="source.json"/>
          </data>
        </component>

        <component name="constant" library="core" uid="20" kind="2">
          <targets><datapoint pos="0" key="200"/></targets>
          <data><constant value="ready" datatype="string"/></data>
        </component>
        <component name="equal" library="core" uid="21" kind="5">
          <sources><datapoint pos="0" key="201"/><datapoint pos="1" key="202"/></sources>
          <targets><datapoint pos="0" key="203"/></targets>
        </component>
        <component name="filter" library="core" uid="22" kind="3">
          <sources><datapoint pos="0" key="204"/><datapoint pos="1" key="205"/></sources>
          <targets><datapoint pos="0" key="206"/><datapoint pos="1" key="207"/></targets>
        </component>
        <component name="constant" library="core" uid="23" kind="2">
          <targets><datapoint pos="0" key="208"/></targets>
          <data><constant value="1" datatype="decimal"/></data>
        </component>
        <component name="first-items" library="core" uid="24" kind="5">
          <sources><datapoint pos="0" key="209"/><datapoint pos="1" key="210"/></sources>
          <targets><datapoint pos="0" key="211"/></targets>
        </component>
        <component name="first-items" library="core" uid="25" kind="5">
          <sources><datapoint pos="0" key="220"/><datapoint pos="1" key="221"/></sources>
          <targets><datapoint pos="0" key="222"/></targets>
        </component>

        <component name="PrimaryFacility" library="json" uid="29" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="290" outkey="291">
                  <entry name="siteCode" type="json-property" expanded="1"><entry name="string" expanded="1" outkey="292"/></entry>
                  <entry name="region" type="json-property" expanded="1"><entry name="string" expanded="1" outkey="293"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="facility" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>

        <component name="FirstReadyBatch" library="json" uid="30" kind="31">
          <data>
            <root>
              <header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>
              <entry name="document" ns="1" expanded="1" casttotargettypemode="cast-in-subtree">
                <entry name="object" expanded="1" inpkey="300" outkey="301">
                  <entry name="code" type="json-property" expanded="1"><entry name="string" expanded="1" outkey="302"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="batches" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>

        <component name="ReadyBatches" library="json" uid="31" kind="31">
          <data>
            <root>
              <entry name="document">
                <entry name="object" inpkey="310" outkey="311">
                  <entry name="code" type="json-property"><entry name="string" outkey="312"/></entry>
                  <entry name="lines" type="json-property">
                    <entry name="array">
                      <entry name="item" type="json-item">
                        <entry name="object" outkey="313"/>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="batches" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>

        <component name="CurrentBatchLines" library="json" uid="32" kind="31">
          <data>
            <root>
              <entry name="document">
                <entry name="object" inpkey="320" outkey="321">
                  <entry name="sku" type="json-property"><entry name="string" outkey="322"/></entry>
                  <entry name="qty" type="json-property"><entry name="integer" outkey="323"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="batches" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
                <entry name="lines" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>

        <component name="equal" library="core" uid="40" kind="5">
          <sources><datapoint pos="0" key="400"/><datapoint pos="1" key="401"/></sources>
          <targets><datapoint pos="0" key="402"/></targets>
        </component>
        <component name="filter" library="core" uid="41" kind="3">
          <sources><datapoint pos="0" key="403"/><datapoint pos="1" key="404"/></sources>
          <targets><datapoint pos="0" key="405"/><datapoint pos="1" key="406"/></targets>
        </component>
        <component name="MatchedCatalog" library="json" uid="42" kind="31">
          <data>
            <root>
              <entry name="document">
                <entry name="object" inpkey="410">
                  <entry name="label" type="json-property"><entry name="string" outkey="411"/></entry>
                </entry>
              </entry>
            </root>
            <parameter usageKind="variable">
              <root>
                <entry name="root"/><entry name="object"/>
                <entry name="catalog" type="json-property"/>
                <entry name="array"/><entry name="item" type="json-item"/><entry name="object"/>
              </root>
            </parameter>
            <json schema="source.schema.json"/>
          </data>
        </component>
        <component name="constant" library="core" uid="43" kind="2">
          <targets><datapoint pos="0" key="420"/></targets>
          <data><constant value="MISSING" datatype="string"/></data>
        </component>
        <component name="substitute-missing" library="core" uid="44" kind="5">
          <sources><datapoint pos="0" key="421"/><datapoint pos="1" key="422"/></sources>
          <targets><datapoint pos="0" key="423"/></targets>
        </component>

        <component name="Target" library="json" uid="50" kind="31">
          <properties XSLTDefaultOutput="1"/>
          <data>
            <root>
              <entry name="FileInstance">
                <entry name="document">
                  <entry name="root">
                    <entry name="object">
                      <entry name="sites" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="490">
                              <entry name="siteCode" type="json-property"><entry name="string" inpkey="491"/></entry>
                              <entry name="region" type="json-property"><entry name="string" inpkey="492"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                      <entry name="firstBatch" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="500">
                              <entry name="code" type="json-property"><entry name="string" inpkey="501"/></entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                      <entry name="shipments" type="json-property">
                        <entry name="array">
                          <entry name="item" type="json-item">
                            <entry name="object" inpkey="510">
                              <entry name="code" type="json-property"><entry name="string" inpkey="511"/></entry>
                              <entry name="items" type="json-property">
                                <entry name="array">
                                  <entry name="item" type="json-item">
                                    <entry name="object" inpkey="512">
                                      <entry name="sku" type="json-property"><entry name="string" inpkey="513"/></entry>
                                      <entry name="label" type="json-property"><entry name="string" inpkey="514"/></entry>
                                      <entry name="qty" type="json-property"><entry name="integer" inpkey="515"/></entry>
                                    </entry>
                                  </entry>
                                </entry>
                              </entry>
                            </entry>
                          </entry>
                        </entry>
                      </entry>
                    </entry>
                  </entry>
                </entry>
              </entry>
            </root>
            <json schema="target.schema.json" outputinstance="target.json"/>
          </data>
        </component>
      </children>
      <connections>
        <edge from="120" to="220"/>
        <edge from="208" to="221"/>
        <edge from="222" to="290"/>
        <edge from="291" to="490"/>
        <edge from="292" to="491"/>
        <edge from="293" to="492"/>
        <edge from="102" to="201"/>
        <edge from="200" to="202"/>
        <edge from="100" to="204"/>
        <edge from="203" to="205"/>
        <edge from="206" to="209"/>
        <edge from="208" to="210"/>
        <edge from="211" to="300"/>
        <edge from="301" to="500"/>
        <edge from="302" to="501"/>
        <edge from="206" to="310"/>
        <edge from="311" to="510"/>
        <edge from="312" to="511"/>
        <edge from="313" to="320"/>
        <edge from="321" to="512"/>
        <edge from="322" to="513"/>
        <edge from="323" to="515"/>
        <edge from="111" to="400"/>
        <edge from="104" to="401"/>
        <edge from="110" to="403"/>
        <edge from="402" to="404"/>
        <edge from="405" to="410"/>
        <edge from="411" to="421"/>
        <edge from="420" to="422"/>
        <edge from="423" to="514"/>
      </connections>
    </structure>
  </component>
</mapping>"#,
    )
    .unwrap();
    design
}

fn parity_cases() -> Vec<Value> {
    vec![
        json!({
            "name": "filtered_nested_and_contextual_hits_and_misses",
            "input": {
                "batches": [
                    {"code": "B1", "status": "hold", "lines": [{"sku": "S1", "qty": 9}]},
                    {"code": "B2", "status": "ready", "lines": [{"sku": "S1", "qty": 2}, {"sku": "S9", "qty": 4}]},
                    {"code": "B3", "status": "ready", "lines": [{"sku": "S2", "qty": 5}]}
                ],
                "catalog": [
                    {"sku": "S1", "label": "Widget"},
                    {"sku": "S2", "label": "Sprocket"}
                ],
                "facility": [{"siteCode": "HUB-01", "region": "NA"}]
            },
            "expected": {
                "sites": [{"siteCode": "HUB-01", "region": "NA"}],
                "firstBatch": [{"code": "B2"}],
                "shipments": [
                    {
                        "code": "B2",
                        "items": [
                            {"sku": "S1", "label": "Widget", "qty": 2},
                            {"sku": "S9", "label": "MISSING", "qty": 4}
                        ]
                    },
                    {
                        "code": "B3",
                        "items": [
                            {"sku": "S2", "label": "Sprocket", "qty": 5}
                        ]
                    }
                ]
            }
        }),
        json!({
            "name": "all_batches_filtered_out",
            "input": {
                "batches": [
                    {"code": "B1", "status": "hold", "lines": [{"sku": "S1", "qty": 1}]}
                ],
                "catalog": [{"sku": "S1", "label": "Widget"}],
                "facility": [{"siteCode": "HUB-02", "region": "EU"}]
            },
            "expected": {
                "sites": [{"siteCode": "HUB-02", "region": "EU"}],
                "firstBatch": [],
                "shipments": []
            }
        }),
        json!({
            "name": "empty_batches_and_lines",
            "input": {
                "batches": [
                    {"code": "B4", "status": "ready", "lines": []}
                ],
                "catalog": [],
                "facility": [{"siteCode": "HUB-03", "region": "APAC"}]
            },
            "expected": {
                "sites": [{"siteCode": "HUB-03", "region": "APAC"}],
                "firstBatch": [{"code": "B4"}],
                "shipments": [
                    {"code": "B4", "items": []}
                ]
            }
        }),
    ]
}

#[test]
fn terminal_item_json_variables_emit_rust_and_csharp_and_run_in_interpreter() {
    let dir = FixtureDir::new("emit");
    let design = write_terminal_item_design(&dir.0);
    let imported = mfd::import_with_profile(
        &design,
        &mfd::ImportOptions::default().with_package_root(&dir.0),
        mfd::ImportProfile::Executable,
    )
    .unwrap()
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    for case in &parity_cases() {
        let input =
            format_json::from_str(&case["input"].to_string(), &imported.project.source).unwrap();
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
            package_name: "terminal-item-json-vars-emit".into(),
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
fn terminal_item_json_variables_match_interpreter_rust_and_csharp()
-> Result<(), Box<dyn std::error::Error>> {
    use std::process::Command;

    use cli::{GenerateTarget, generate_project};

    const RUST_HOST: &str = r#"use codegen_runtime::{parse_json, serialize_json};
use ferrule_generated_mapping::execute;

fn main() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read("cases.json").unwrap()).unwrap();
    let source_schema = std::fs::read_to_string("source-schema.json").unwrap();
    let target_schema = std::fs::read_to_string("target-schema.json").unwrap();
    for case in &cases {
        let input = parse_json(&source_schema, &case["input"].to_string()).unwrap();
        let output = execute(&input).unwrap();
        let actual: serde_json::Value =
            serde_json::from_str(&serialize_json(&target_schema, &output).unwrap()).unwrap();
        assert_eq!(actual, case["expected"], "rust case {}", case["name"]);
    }
}
"#;

    const CSHARP_HOST: &str = r#"using System.Text.Json;
using System.Text.Json.Nodes;
using Ferrule.Generated;
using Ferrule.Runtime;

using var cases = JsonDocument.Parse(File.ReadAllText("cases.json"));
var sourceSchema = File.ReadAllText("source-schema.json");
var targetSchema = File.ReadAllText("target-schema.json");
foreach (var test in cases.RootElement.EnumerateArray())
{
    var name = test.GetProperty("name").GetString()!;
    var input = FerruleJson.Parse(sourceSchema, test.GetProperty("input").GetRawText());
    var expected = JsonNode.Parse(test.GetProperty("expected").GetRawText())!;
    var actual = JsonNode.Parse(FerruleJson.Serialize(targetSchema, GeneratedMapping.Execute(input)))!;
    if (!JsonNode.DeepEquals(actual, expected))
    {
        throw new Exception($"Mismatch for {name}:\nexpected: {expected.ToJsonString()}\nactual:   {actual.ToJsonString()}");
    }
}
"#;

    let directory = FixtureDir::new("parity");
    let host_target = std::env::var_os("FERRULE_CODEGEN_HOST_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| directory.0.join("cargo-target"));
    let design = write_terminal_item_design(&directory.0);
    let imported = mfd::import_with_profile(
        &design,
        &mfd::ImportOptions::default().with_package_root(&directory.0),
        mfd::ImportProfile::Executable,
    )?
    .imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());

    let cases = parity_cases();
    // 0. Interpreter parity check.
    for case in &cases {
        let input = format_json::from_str(&case["input"].to_string(), &imported.project.source)?;
        let output = engine::run(&imported.project, &input)?;
        let actual: Value =
            serde_json::from_str(&format_json::to_string(&imported.project.target, &output)?)?;
        assert_eq!(actual, case["expected"], "interpreter {}", case["name"]);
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
    std::fs::write(
        manifest_path,
        manifest.replacen(
            "\n[workspace]",
            "\nserde_json = { version = \"1\", features = [\"preserve_order\"] }\n\n[workspace]",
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
        csharp_output.join("source-schema.json"),
        &source_schema_bytes,
    )?;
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
