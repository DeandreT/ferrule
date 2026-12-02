use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Output};

use test_support::TempDir;

const SAVED: &str = include_str!("fixtures/x12-segment-constructor/design.mfd");
const COPY_SEGMENT: &str = r#"<edge from="53" to="43"><data type="2"/></edge>"#;

fn fixture(design: &str) -> TempDir {
    let directory = TempDir::new("x12-segment-constructor").unwrap();
    directory.write("design.mfd", design).unwrap();
    for (name, bytes) in [
        (
            "Envelope.Config",
            &include_bytes!("fixtures/x12-segment-constructor/Envelope.Config")[..],
        ),
        (
            "945.Config",
            &include_bytes!("fixtures/x12-segment-constructor/945.Config")[..],
        ),
        (
            "Segments.Segment",
            &include_bytes!("fixtures/x12-segment-constructor/Segments.Segment")[..],
        ),
        (
            "input.schema.json",
            &include_bytes!("fixtures/x12-segment-constructor/input.schema.json")[..],
        ),
        (
            "package.schema.json",
            &include_bytes!("fixtures/x12-segment-constructor/package.schema.json")[..],
        ),
        (
            "input.json",
            &include_bytes!("fixtures/x12-segment-constructor/input.json")[..],
        ),
    ] {
        directory.write(name, bytes).unwrap();
    }
    directory
}

fn cli(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ferrule"))
        .current_dir(directory)
        .args(args)
        .output()
        .unwrap()
}

fn strict_import(directory: &Path) -> Output {
    cli(
        directory,
        &[
            "import-mfd",
            "--diagnostics",
            "json",
            "--require-executable",
            "--package-root",
            ".",
            "--mfd",
            "design.mfd",
            "--out",
            "result.json",
        ],
    )
}

// Encode the same saved claims in the graph syntax, including its separate
// Copy-All definitions. Keeping both forms tests concordance, not precedence.
fn graph_form(saved: &str, keep_connections: bool) -> String {
    let doc = roxmltree::Document::parse(saved).unwrap();
    let structure = doc
        .descendants()
        .find(|node| node.has_tag_name("structure"))
        .unwrap();
    let connections = doc
        .descendants()
        .find(|node| node.has_tag_name("connections"))
        .unwrap();
    let mut vertices = String::new();
    let mut definitions = String::new();
    for (index, edge) in connections
        .children()
        .filter(|node| node.has_tag_name("edge"))
        .enumerate()
    {
        let from = edge.attribute("from").unwrap();
        let to = edge.attribute("to").unwrap();
        let key = 1000 + index;
        write!(vertices, r#"<vertex vertexkey="{from}"><edges><edge vertexkey="{to}" edgekey="{key}"/></edges></vertex>"#).unwrap();
        if let Some(data) = edge.children().find(|node| node.has_tag_name("data")) {
            write!(
                definitions,
                r#"<edge edgekey="{key}"><data><dataconnection"#
            )
            .unwrap();
            for attribute in data.attributes() {
                write!(
                    definitions,
                    r#" {}="{}""#,
                    attribute.name(),
                    attribute.value()
                )
                .unwrap();
            }
            definitions.push_str("/></data></edge>");
        }
    }
    let mut result = saved.to_string();
    if !keep_connections {
        result.replace_range(connections.range(), "");
    }
    let end = structure.range().end - "</structure>".len();
    result.insert_str(
        end,
        &format!("<graph><edges>{definitions}</edges><vertices>{vertices}</vertices></graph>"),
    );
    result
}

fn check_wire(design: &str, expected: &str) {
    let directory = fixture(design);
    let imported = strict_import(directory.path());
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    assert!(imported.stderr.is_empty(), "{imported:?}");
    let output = cli(
        directory.path(),
        &[
            "run",
            "--diagnostics",
            "json",
            "--project",
            "result.json",
            "--input",
            "input.json",
            "--output",
            "result.x12",
        ],
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(
        std::fs::read(directory.path().join("result.x12")).unwrap(),
        expected.as_bytes()
    );
}

#[test]
fn strict_import_writes_a_constructed_segment_once_per_loop_item() {
    let captioned_copy = replace_once(
        SAVED,
        COPY_SEGMENT,
        r#"<edge from="53" to="43"><data type="2" name="Package mark" starting_location="0"/></edge>"#,
    );
    let annotated = replace_once(
        &replace_once(
            &captioned_copy,
            r#"<edge from="100" to="200"/>"#,
            r#"<edge from="100" to="200"><data name="Header caption" starting_location="0"/></edge>"#,
        ),
        r#"<edge from="101" to="201"/>"#,
        r#"<edge from="101" to="201"><data type="2"/></edge>"#,
    );
    let disjoint_mode = replace_once(
        &graph_form(SAVED, true),
        r#"<edge from="100" to="200"/>"#,
        r#"<edge from="100" to="200"><data name="Header caption" type="2"/></edge>"#,
    );
    let expected =
        include_str!("fixtures/x12-segment-constructor/expected.x12").replace("\r\n", "\n");
    for design in [
        SAVED.to_string(),
        graph_form(SAVED, false),
        graph_form(&annotated, false),
        graph_form(&annotated, true),
        annotated,
        disjoint_mode,
    ] {
        check_wire(&design, &expected);
    }
}

#[test]
fn matching_scope_hints_keep_the_constructor_and_unrelated_hints_restore_normally() {
    let design = replace_once(
        SAVED,
        r#"<entry name="Loop0300" inpkey="73"/>"#,
        r#"<entry name="Loop0300" inpkey="73"/>
           <entry name="Loop0400" inpkey="74"><entry name="LX"><entry name="LX01" inpkey="75"/></entry></entry>"#,
    );
    let design = replace_once(
        &design,
        "</children>",
        r#"<component name="constant" library="core" kind="2">
             <targets><datapoint key="127"/></targets>
             <data><constant value="2" datatype="string"/></data>
           </component></children>"#,
    );
    let design = replace_once(
        &design,
        "</connections>",
        r#"<edge from="13" to="74"/><edge from="127" to="75"/></connections>"#,
    );
    let design = scope_hints(
        &design,
        r#"
        <scope targetkey="70" source='["Transactions"]'/>
        <scope targetkey="73" source='["Batches","Packages"]'/>
        <scope targetkey="74" source='["Batches","Samples"]'/>"#,
    );
    // The other loop now follows Samples (2, 1, 0). The constructor's
    // Packages loop and its four MAN values must stay on the proved rows.
    let expected = include_str!("fixtures/x12-segment-constructor/expected.x12")
        .replace("\r\n", "\n")
        .replace("SE*8*0041~", "LX*2~\nLX*2~\nSE*10*0041~")
        .replace("SE*2*0042~", "LX*2~\nSE*3*0042~");
    check_wire(&design, &expected);
}

// Generated X12 companions admit the repeating-interchange grammar only when
// its envelope segments are optional; the constructed body is unchanged.
const OPTIONAL_ENVELOPE: [(&str, &str); 4] = [
    (
        r#"<Segment ref="ISA"/>"#,
        r#"<Segment ref="ISA" minOccurs="0"/>"#,
    ),
    (
        r#"<Segment ref="GS"/>"#,
        r#"<Segment ref="GS" minOccurs="0"/>"#,
    ),
    (
        r#"<Segment ref="GE"/>"#,
        r#"<Segment ref="GE" minOccurs="0"/>"#,
    ),
    (
        r#"<Segment ref="IEA"/>"#,
        r#"<Segment ref="IEA" minOccurs="0"/>"#,
    ),
];

const RUST_HOST: &str = r#"fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let input = std::fs::read_to_string(&args[1]).map_err(|e| e.to_string())?;
    let context = codegen_runtime::ExecutionContext::new(std::path::Path::new("design.mfd"))
        .with_current_datetime("2030-11-22T10:15:00Z");
    let text = ferrule_generated_mapping::execute_json_to_x12_with_context(&input, &context)
        .map_err(|e| format!("{e:?}"))?;
    std::fs::write(&args[2], text).map_err(|e| e.to_string())?;
    let bytes = ferrule_generated_mapping::execute_json_to_x12_bytes_with_context(
        input.as_bytes(),
        &context,
    )
    .map_err(|e| format!("{e:?}"))?;
    std::fs::write(&args[3], bytes).map_err(|e| e.to_string())
}
"#;

const CSHARP_PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings><Nullable>enable</Nullable><TreatWarningsAsErrors>true</TreatWarningsAsErrors><NuGetAudit>false</NuGetAudit></PropertyGroup><ItemGroup><ProjectReference Include="../csharp/Ferrule.Generated.csproj" /></ItemGroup></Project>
"#;

const CSHARP_HOST: &str = r#"using System.Text;
using Ferrule.Generated;
using Ferrule.Runtime;

var utf8 = new UTF8Encoding(false, true);
string input = File.ReadAllText(args[0]);
var context = new FerruleExecutionContext("design.mfd", "design.mfd", "2030-11-22T10:15:00Z");
File.WriteAllText(args[1], GeneratedMapping.ExecuteJsonToX12(input, context), utf8);
File.WriteAllBytes(args[2], GeneratedMapping.ExecuteJsonToX12Bytes(utf8.GetBytes(input), context));
"#;

fn succeeded(output: &Output, label: &str) {
    assert!(
        output.status.success(),
        "{label} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[cfg_attr(
    not(feature = "codegen-tests"),
    ignore = "builds generated Rust and .NET hosts; enable codegen-tests"
)]
fn generated_rust_and_csharp_write_each_constructed_segment() {
    let directory = fixture(SAVED);
    let root = directory.path();
    let mut config = String::from_utf8(
        include_bytes!("fixtures/x12-segment-constructor/Envelope.Config").to_vec(),
    )
    .unwrap();
    for (before, after) in OPTIONAL_ENVELOPE {
        config = replace_once(&config, before, after);
    }
    directory
        .write("Envelope.Config", config.as_bytes())
        .unwrap();
    let imported = strict_import(root);
    succeeded(&imported, "strict import");
    assert!(imported.stderr.is_empty(), "{imported:?}");
    let expected =
        include_str!("fixtures/x12-segment-constructor/expected.x12").replace("\r\n", "\n");
    let interpreted = cli(
        root,
        &[
            "run",
            "--project",
            "result.json",
            "--input",
            "input.json",
            "--output",
            "interpreted.x12",
        ],
    );
    succeeded(&interpreted, "interpreter");
    assert_eq!(
        std::fs::read(root.join("interpreted.x12")).unwrap(),
        expected.as_bytes()
    );

    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    for language in ["rust", "csharp"] {
        let mut args = vec![
            "generate",
            "--project",
            "result.json",
            "--language",
            language,
            "--out",
            language,
            "--x12-adapters",
            "--x12-target-envelope-profile",
            "repeating-interchanges",
        ];
        let runtime = manifest.join("../codegen-runtime");
        if language == "rust" {
            args.extend(["--rust-runtime-path", runtime.to_str().unwrap()]);
        }
        succeeded(&cli(root, &args), &format!("{language} generation"));
    }

    // Reuse the workspace lock so the host resolves the runtime's pinned dependencies.
    std::fs::copy(
        manifest.join("../../Cargo.lock"),
        root.join("rust/Cargo.lock"),
    )
    .unwrap();
    directory.write("rust/src/main.rs", RUST_HOST).unwrap();
    let target = match std::env::var_os("FERRULE_CODEGEN_HOST_TARGET_DIR") {
        Some(path) => {
            assert!(!path.is_empty(), "generated host target must not be empty");
            std::env::current_dir().unwrap().join(path)
        }
        None => root.join("cargo-target"),
    };
    let rust = Command::new("cargo")
        .args(["run", "--offline", "--quiet", "--"])
        .arg(root.join("input.json"))
        .arg(root.join("rust.x12"))
        .arg(root.join("rust-bytes.x12"))
        .current_dir(root.join("rust"))
        .env("CARGO_TARGET_DIR", &target)
        .env("CARGO_BUILD_BUILD_DIR", &target)
        .output()
        .unwrap();
    succeeded(&rust, "generated Rust host");

    directory
        .write("Harness/Harness.csproj", CSHARP_PROJECT)
        .unwrap();
    directory.write("Harness/Program.cs", CSHARP_HOST).unwrap();
    directory
        .write(
            "NuGet.Config",
            "<configuration><packageSources><clear /></packageSources></configuration>\n",
        )
        .unwrap();
    let dotnet = std::env::var_os("FERRULE_DOTNET_EXE").unwrap_or_else(|| "dotnet".into());
    let isolated = |command: &mut Command| {
        command
            .current_dir(root)
            .env("DOTNET_CLI_HOME", root.join(".dotnet-home"))
            .env("NUGET_PACKAGES", root.join(".nuget-packages"))
            .env("DOTNET_ADD_GLOBAL_TOOLS_TO_PATH", "false")
            .env("DOTNET_SKIP_FIRST_TIME_EXPERIENCE", "1")
            .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
            .env("DOTNET_NOLOGO", "1")
            .env("DOTNET_CLI_DO_NOT_USE_MSBUILD_SERVER", "1")
            .env("MSBUILDDISABLENODEREUSE", "1")
            .output()
            .unwrap()
    };
    let built = isolated(Command::new(&dotnet).args([
        "msbuild",
        "Harness/Harness.csproj",
        "-t:Restore;Build",
        "-nologo",
        "-m:1",
        "-nr:false",
        "-p:UseSharedCompilation=false",
        "-p:BuildInParallel=false",
    ]));
    succeeded(&built, "generated C# host build");
    let csharp = isolated(
        Command::new(&dotnet)
            .arg(root.join("Harness/bin/Debug/net10.0/Harness.dll"))
            .arg(root.join("input.json"))
            .arg(root.join("csharp.x12"))
            .arg(root.join("csharp-bytes.x12")),
    );
    succeeded(&csharp, "generated C# host");

    for output in [
        "rust.x12",
        "rust-bytes.x12",
        "csharp.x12",
        "csharp-bytes.x12",
    ] {
        assert_eq!(
            std::fs::read(root.join(output)).unwrap(),
            expected.as_bytes(),
            "{output}"
        );
    }
}

fn scope_hints(design: &str, hints: &str) -> String {
    replace_once(
        design,
        "</structure>",
        &format!(
            r#"<ferrule-scope-sources version="1">{hints}</ferrule-scope-sources></structure>"#
        ),
    )
}

fn replace_once(source: &str, before: &str, after: &str) -> String {
    assert_eq!(source.matches(before).count(), 1, "{before}");
    source.replacen(before, after, 1)
}

#[test]
fn strict_import_refuses_unproved_segment_construction_before_publication() {
    let plain_segment = r#"<edge from="53" to="43"/>"#;
    let catalog_parent = r#"<entry name="Loop0300"/><entry name="MAN"/>"#;
    let cases = [
        (
            replace_once(
                &replace_once(
                    SAVED,
                    r#"<entry name="MAN02" inpkey="52"/>"#,
                    r#"<entry name="MAN02" inpkey="52" outkey="54"/>"#,
                ),
                COPY_SEGMENT,
                r#"<edge from="54" to="43"><data type="2"/></edge>"#,
            ),
            "Loop0300/MAN` is unsupported: a compiled segment input requires a compatible segment producer",
        ),
        (
            replace_once(SAVED, COPY_SEGMENT, plain_segment),
            "require an explicit Copy-All",
        ),
        (
            replace_once(&graph_form(SAVED, true), COPY_SEGMENT, plain_segment),
            "saved edges disagree",
        ),
        (
            replace_once(
                SAVED,
                COPY_SEGMENT,
                r#"<edge from="53" to="43"><data type="2" starting_location="1"/></edge>"#,
            ),
            "unsupported metadata",
        ),
        (
            replace_once(
                &replace_once(SAVED, COPY_SEGMENT, ""),
                "</connections>",
                &format!("</connections><connections>{COPY_SEGMENT}</connections>"),
            ),
            "one canonical layout",
        ),
        (
            replace_once(
                &graph_form(&replace_once(SAVED, COPY_SEGMENT, ""), false),
                "</structure>",
                r#"<graph><vertices><vertex vertexkey="53"><edges><edge vertexkey="43"/></edges></vertex></vertices></graph></structure>"#,
            ),
            "one canonical layout",
        ),
        (
            replace_once(&graph_form(SAVED, true), COPY_SEGMENT, ""),
            "connection claims are incomplete or ambiguous",
        ),
        (
            replace_once(
                SAVED,
                COPY_SEGMENT,
                &format!("{COPY_SEGMENT}{COPY_SEGMENT}"),
            ),
            "connection claims are incomplete or ambiguous",
        ),
        (
            replace_once(
                SAVED,
                COPY_SEGMENT,
                r#"<edge to="43"><data type="2"/></edge>"#,
            ),
            "connection claims are incomplete or ambiguous",
        ),
        (
            replace_once(
                SAVED,
                COPY_SEGMENT,
                r#"<edge from="90" to="43"><data type="2"/></edge>"#,
            ),
            "connection claims are incomplete or ambiguous",
        ),
        (
            scope_hints(
                SAVED,
                r#"<scope targetkey="73" source='["Batches","Samples"]'/>"#,
            ),
            "saved scope source hint changes",
        ),
        (
            scope_hints(
                SAVED,
                r#"<scope targetkey="70" source='["Transactions","Batches"]'/>"#,
            ),
            "saved scope source hint changes",
        ),
        (
            scope_hints(
                SAVED,
                r#"<scope targetkey="73" source='["Batches","Samples"]'/>
                <scope targetkey="73" source='["Batches","Packages"]'/>"#,
            ),
            "saved scope source hint changes",
        ),
        (
            replace_once(
                SAVED,
                catalog_parent,
                r#"<entry name="Loop0400"/><entry name="MAN"/>"#,
            ),
            "same compiled segment and parent",
        ),
        (
            replace_once(
                SAVED,
                r#"<edge from="32" to="52"/>"#,
                r#"<edge from="16" to="52"/>"#,
            ),
            "scalar assignments in the current item",
        ),
        (
            replace_once(SAVED, r#"<edge from="126" to="51"/>"#, ""),
            "with an independent literal",
        ),
        (
            replace_once(
                &replace_once(
                    SAVED,
                    r#"<edge from="32" to="52"/>"#,
                    r#"<edge from="32" to="130"/><edge from="32" to="131"/><edge from="132" to="52"/>"#,
                ),
                "</children>",
                r#"<component name="concat" library="core" kind="1"><sources><datapoint pos="0" key="130"/><datapoint pos="1" key="131"/></sources><targets><datapoint pos="0" key="132"/></targets></component></children>"#,
            ),
            "scalar assignments in the current item",
        ),
        (
            replace_once(
                SAVED,
                r#"<entry name="Packages" type="json-property"><entry name="array"><entry name="item" type="json-item"><entry name="object" outkey="13">"#,
                r#"<entry name="Packages" type="json-property"><entry name="array" outkey="13"><entry name="item" type="json-item"><entry name="object">"#,
            ),
            "one plain current JSON item",
        ),
        (
            replace_once(
                SAVED,
                r#"<entry name="ST02" inpkey="72"/>"#,
                r#"<entry name="ST02" inpkey="72" outkey="32"/>"#,
            ),
            "scalar assignments in the current item",
        ),
        (
            replace_once(
                &replace_once(
                    SAVED,
                    r#"<entry name="MAN" inpkey="43"/>"#,
                    r#"<entry name="MAN" inpkey="43"><entry name="MAN02" inpkey="44"/></entry>"#,
                ),
                COPY_SEGMENT,
                &format!("{COPY_SEGMENT}<edge from=\"14\" to=\"44\"/>"),
            ),
            "competing or misplaced child inputs",
        ),
    ];
    for (design, reason) in cases {
        let directory = fixture(&design);
        let path = directory.path().join("result.json");
        for existing in [false, true] {
            if existing {
                directory
                    .write("result.json", b"unchanged destination")
                    .unwrap();
            }
            let refused = strict_import(directory.path());
            assert_eq!(refused.status.code(), Some(1), "{refused:?}");
            let diagnostic: serde_json::Value = serde_json::from_slice(&refused.stderr).unwrap();
            assert_eq!(diagnostic["command"], "import-mfd");
            assert_eq!(diagnostic["severity"], "error");
            let message = diagnostic["message"].as_str().unwrap();
            assert!(message.contains("X12 segment construction"), "{message}");
            assert!(message.contains(reason), "{message}");
            if existing {
                assert_eq!(std::fs::read(&path).unwrap(), b"unchanged destination");
            } else {
                assert!(!path.exists());
            }
        }
    }
}
