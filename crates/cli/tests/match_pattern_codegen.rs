//! Full execution parity for `match_pattern` across the interpreter,
//! compiled Rust, and compiled C#.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use cli::{GenerateTarget, generate_project};
use ir::{Instance, ScalarType, SchemaNode, Value};
use mapping::{Binding, Graph, Node, Project, Scope};
use test_support::{DotnetTemp, TempDir};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn match_pattern_project() -> Project {
    let source = SchemaNode::group(
        "Input",
        vec![
            SchemaNode::scalar("Text", ScalarType::String),
            SchemaNode::scalar("Pattern", ScalarType::String),
            SchemaNode::scalar("Number", ScalarType::Int),
            SchemaNode::scalar("OptionalText", ScalarType::String),
        ],
    );
    let target = SchemaNode::group(
        "Output",
        vec![
            SchemaNode::scalar("TextMatched", ScalarType::Bool),
            SchemaNode::scalar("NumberMatched", ScalarType::Bool),
            SchemaNode::scalar("OptionalMatched", ScalarType::Bool),
        ],
    );
    let nodes = BTreeMap::from([
        (
            1,
            Node::SourceField {
                path: vec!["Text".into()],
                frame: None,
            },
        ),
        (
            2,
            Node::SourceField {
                path: vec!["Pattern".into()],
                frame: None,
            },
        ),
        (
            3,
            Node::Call {
                function: "match_pattern".into(),
                args: vec![1, 2],
            },
        ),
        (
            4,
            Node::SourceField {
                path: vec!["Number".into()],
                frame: None,
            },
        ),
        (
            5,
            Node::Call {
                function: "match_pattern".into(),
                args: vec![4, 2],
            },
        ),
        (
            6,
            Node::SourceField {
                path: vec!["OptionalText".into()],
                frame: None,
            },
        ),
        (
            7,
            Node::Call {
                function: "match_pattern".into(),
                args: vec![6, 2],
            },
        ),
    ]);
    Project {
        execution_contract: None,
        source,
        target,
        source_path: Some("input.json".into()),
        target_path: Some("output.json".into()),
        source_options: Default::default(),
        target_options: Default::default(),
        extra_sources: Vec::new(),
        extra_targets: Vec::new(),
        failure_rules: Vec::new(),
        user_functions: BTreeMap::new(),
        graph: Graph { nodes },
        root: Scope {
            bindings: vec![
                Binding {
                    target_field: "TextMatched".into(),
                    node: 3,
                },
                Binding {
                    target_field: "NumberMatched".into(),
                    node: 5,
                },
                Binding {
                    target_field: "OptionalMatched".into(),
                    node: 7,
                },
            ],
            ..Scope::default()
        },
    }
}

fn source_instance(text: &str, pattern: &str, number: i64, optional: Value) -> Instance {
    Instance::Group(
        vec![
            ("Text".into(), Instance::Scalar(Value::String(text.into()))),
            (
                "Pattern".into(),
                Instance::Scalar(Value::String(pattern.into())),
            ),
            ("Number".into(), Instance::Scalar(Value::Int(number))),
            ("OptionalText".into(), Instance::Scalar(optional)),
        ]
        .into(),
    )
}

fn expected_instance(text: bool, number: bool, optional: bool) -> Instance {
    Instance::Group(
        vec![
            ("TextMatched".into(), Instance::Scalar(Value::Bool(text))),
            (
                "NumberMatched".into(),
                Instance::Scalar(Value::Bool(number)),
            ),
            (
                "OptionalMatched".into(),
                Instance::Scalar(Value::Bool(optional)),
            ),
        ]
        .into(),
    )
}

type MatchCase<'a> = (&'a str, &'a str, i64, Value, (bool, bool, bool));

#[test]
fn match_pattern_parity_across_interpreter_rust_and_csharp() -> TestResult {
    let project = match_pattern_project();
    let issues = engine::validate(&project);
    assert!(issues.is_empty(), "validation issues: {issues:#?}");

    // Verify interpreter results on every case, including whole-string anchoring,
    // newlines, alternation, special characters, inline flags, Unicode, and nulls.
    let ok_cases: &[MatchCase<'_>] = &[
        (
            "123456",
            r"[0-9]{1,6}",
            42,
            Value::Null,
            (true, true, false),
        ),
        (
            "1234567",
            r"[0-9]{1,6}",
            1234567,
            Value::Null,
            (false, false, false),
        ),
        ("x123", r"[0-9]+", 123, Value::Null, (false, true, false)),
        ("123\n", r"[0-9]+", 123, Value::Null, (false, true, false)),
        ("\n123", r"[0-9]+", 123, Value::Null, (false, true, false)),
        (
            "abc\ndef",
            r"(?m)^abc$",
            0,
            Value::Null,
            (false, false, false),
        ),
        ("abc\ndef", r".*", 0, Value::Null, (false, true, true)),
        ("abc\ndef", r"(?s).*", 0, Value::Null, (true, true, true)),
        (
            "abc*def",
            r"[\s\S]*[\*~\r\n][\s\S]*",
            0,
            Value::Null,
            (true, false, false),
        ),
        (
            "abc\ndef",
            r"[\s\S]*[\*~\r\n][\s\S]*",
            0,
            Value::Null,
            (true, false, false),
        ),
        (
            "abcdef",
            r"[\s\S]*[\*~\r\n][\s\S]*",
            0,
            Value::Null,
            (false, false, false),
        ),
        (
            "123456",
            r"\A[0-9]{1,6}\z",
            123,
            Value::Null,
            (true, true, false),
        ),
        (
            "foo",
            "foo|bar",
            0,
            Value::String("bar".into()),
            (true, false, true),
        ),
        (
            "foox",
            "foo|bar",
            0,
            Value::String("xbar".into()),
            (false, false, false),
        ),
        (
            "ab",
            "a|ab",
            0,
            Value::String("abc".into()),
            (true, false, false),
        ),
        (
            "a.b",
            r"a\.b",
            0,
            Value::String("axb".into()),
            (true, false, false),
        ),
        (
            "ABC",
            "(?i)abc",
            0,
            Value::String("AbC".into()),
            (true, false, true),
        ),
        (
            "ab",
            "(?x) a b # comment",
            0,
            Value::String("ab\n".into()),
            (true, false, false),
        ),
        (
            "🙂",
            ".",
            7,
            Value::String(String::new()),
            (true, true, false),
        ),
        ("", "", 0, Value::Null, (true, false, true)),
        ("a", "", 0, Value::Null, (false, false, true)),
    ];
    for (text, pattern, number, optional, (t, n, o)) in ok_cases {
        let actual = engine::run(
            &project,
            &source_instance(text, pattern, *number, optional.clone()),
        )?;
        assert_eq!(
            actual,
            expected_instance(*t, *n, *o),
            "interpreter mismatch for text={text:?} pattern={pattern:?}"
        );
    }

    for bad_pattern in ["[", ")", "(abc", "foo)(bar"] {
        let error = engine::run(
            &project,
            &source_instance("foobar", bad_pattern, 0, Value::Null),
        )
        .expect_err("invalid pattern must fail in interpreter");
        assert!(
            matches!(
                error,
                engine::EngineError::Function(codegen_runtime::FunctionError::InvalidArgument {
                    function: "match_pattern",
                    ..
                })
            ),
            "unexpected interpreter error for {bad_pattern:?}: {error:?}"
        );
    }

    // Generate and run compiled Rust and compiled C# hosts for full parity.
    let directory = TempDir::new("match_pattern_codegen")?;
    let project_path = directory.path().join("project.json");
    std::fs::write(&project_path, serde_json::to_vec_pretty(&project)?)?;

    let rust_dir = directory.path().join("rust");
    generate_project(
        &project_path,
        &rust_dir,
        GenerateTarget::Rust {
            runtime_path: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../codegen-runtime")
                .canonicalize()?,
        },
    )?;
    std::fs::write(rust_dir.join("src/main.rs"), RUST_HARNESS)?;
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock"),
        rust_dir.join("Cargo.lock"),
    )?;
    let rust_target = directory.path().join("cargo-target");
    let rust = Command::new("cargo")
        .args(["run", "--quiet", "--offline", "--jobs", "1"])
        .current_dir(&rust_dir)
        .env("CARGO_BUILD_BUILD_DIR", &rust_target)
        .env("CARGO_TARGET_DIR", &rust_target)
        .env("CARGO_INCREMENTAL", "0")
        .env("RUSTFLAGS", "-Dwarnings")
        .output()?;
    assert!(
        rust.status.success(),
        "compiled Rust host failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&rust.stdout),
        String::from_utf8_lossy(&rust.stderr)
    );

    let csharp_dir = directory.path().join("csharp");
    generate_project(&project_path, &csharp_dir, GenerateTarget::CSharp)?;
    let harness_dir = csharp_dir.join("Harness");
    std::fs::create_dir(&harness_dir)?;
    std::fs::write(harness_dir.join("Host.csproj"), CSHARP_CSPROJ)?;
    std::fs::write(harness_dir.join("Program.cs"), CSHARP_HARNESS)?;
    std::fs::write(
        csharp_dir.join("NuGet.Config"),
        "<configuration><packageSources><clear /></packageSources></configuration>\n",
    )?;
    let build = Command::new("dotnet")
        .dotnet_temp(&csharp_dir)
        .env("DOTNET_ADD_GLOBAL_TOOLS_TO_PATH", "false")
        .env("MSBuildEnableWorkloadResolver", "false")
        .env("DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE", "true")
        .env("DOTNET_CLI_USE_MSBUILD_SERVER", "0")
        .env("MSBUILDDISABLENODEREUSE", "1")
        .current_dir(&csharp_dir)
        .args([
            "msbuild",
            "Harness/Host.csproj",
            "-t:Restore;Build",
            "-nologo",
            "-m:1",
            "-nr:false",
            "-p:UseSharedCompilation=false",
            "-p:BuildInParallel=false",
            "-p:NuGetAudit=false",
            "-p:EnableTargetingPackDownload=false",
            "-p:EnableRuntimePackDownload=false",
        ])
        .output()?;
    assert!(
        build.status.success(),
        "compiled C# build failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new("dotnet")
        .dotnet_temp(&csharp_dir)
        .env("DOTNET_ADD_GLOBAL_TOOLS_TO_PATH", "false")
        .current_dir(&csharp_dir)
        .arg(csharp_dir.join("Harness/bin/Debug/net10.0/Host.dll"))
        .output()?;
    assert!(
        run.status.success(),
        "compiled C# host failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    Ok(())
}

const RUST_HARNESS: &str = r#"use codegen_runtime::{FunctionError, Instance, RuntimeError, Value, field, group, scalar};
use ferrule_generated_mapping::execute;

fn source(text: &str, pattern: &str, number: i64, optional: Value) -> Instance {
    group([
        field("Text", scalar(Value::String(text.into()))),
        field("Pattern", scalar(Value::String(pattern.into()))),
        field("Number", scalar(Value::Int(number))),
        field("OptionalText", scalar(optional)),
    ])
}

fn expected(text: bool, number: bool, optional: bool) -> Instance {
    group([
        field("TextMatched", scalar(Value::Bool(text))),
        field("NumberMatched", scalar(Value::Bool(number))),
        field("OptionalMatched", scalar(Value::Bool(optional))),
    ])
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ok_cases: &[(&str, &str, i64, Value, (bool, bool, bool))] = &[
        ("123456", r"[0-9]{1,6}", 42, Value::Null, (true, true, false)),
        ("1234567", r"[0-9]{1,6}", 1234567, Value::Null, (false, false, false)),
        ("x123", r"[0-9]+", 123, Value::Null, (false, true, false)),
        ("123\n", r"[0-9]+", 123, Value::Null, (false, true, false)),
        ("\n123", r"[0-9]+", 123, Value::Null, (false, true, false)),
        ("abc\ndef", r"(?m)^abc$", 0, Value::Null, (false, false, false)),
        ("abc\ndef", r".*", 0, Value::Null, (false, true, true)),
        ("abc\ndef", r"(?s).*", 0, Value::Null, (true, true, true)),
        ("abc*def", r"[\s\S]*[\*~\r\n][\s\S]*", 0, Value::Null, (true, false, false)),
        ("abc\ndef", r"[\s\S]*[\*~\r\n][\s\S]*", 0, Value::Null, (true, false, false)),
        ("abcdef", r"[\s\S]*[\*~\r\n][\s\S]*", 0, Value::Null, (false, false, false)),
        ("123456", r"\A[0-9]{1,6}\z", 123, Value::Null, (true, true, false)),
        ("foo", "foo|bar", 0, Value::String("bar".into()), (true, false, true)),
        ("foox", "foo|bar", 0, Value::String("xbar".into()), (false, false, false)),
        ("ab", "a|ab", 0, Value::String("abc".into()), (true, false, false)),
        ("a.b", r"a\.b", 0, Value::String("axb".into()), (true, false, false)),
        ("ABC", "(?i)abc", 0, Value::String("AbC".into()), (true, false, true)),
        ("ab", "(?x) a b # comment", 0, Value::String("ab\n".into()), (true, false, false)),
        ("🙂", ".", 7, Value::String(String::new()), (true, true, false)),
        ("", "", 0, Value::Null, (true, false, true)),
        ("a", "", 0, Value::Null, (false, false, true)),
    ];
    for (text, pattern, number, optional, (t, n, o)) in ok_cases {
        let actual = execute(&source(text, pattern, *number, optional.clone()))?;
        assert_eq!(actual, expected(*t, *n, *o), "text={text:?} pattern={pattern:?}");
    }
    for bad_pattern in ["[", ")", "(abc", "foo)(bar"] {
        let error = execute(&source("foobar", bad_pattern, 0, Value::Null))
            .expect_err("invalid pattern must fail");
        assert!(
            matches!(
                error,
                RuntimeError::Function(FunctionError::InvalidArgument {
                    function: "match_pattern",
                    ..
                })
            ),
            "bad={bad_pattern:?}: {error:?}"
        );
    }
    Ok(())
}
"#;

const CSHARP_CSPROJ: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net10.0</TargetFramework>
    <ImplicitUsings>enable</ImplicitUsings>
    <Nullable>enable</Nullable>
    <TreatWarningsAsErrors>true</TreatWarningsAsErrors>
    <InvariantGlobalization>true</InvariantGlobalization>
    <NuGetAudit>false</NuGetAudit>
  </PropertyGroup>
  <ItemGroup>
    <ProjectReference Include="../Ferrule.Generated.csproj" />
  </ItemGroup>
</Project>
"#;

const CSHARP_HARNESS: &str = r#"using Ferrule.Generated;
using Ferrule.Runtime;

static FerruleGroup Source(string text, string pattern, long number, FerruleValue optional) =>
    new(new FerruleField[]
    {
        new("Text", new FerruleScalar(FerruleValue.FromString(text))),
        new("Pattern", new FerruleScalar(FerruleValue.FromString(pattern))),
        new("Number", new FerruleScalar(FerruleValue.FromInt64(number))),
        new("OptionalText", new FerruleScalar(optional)),
    });

static bool BoolField(FerruleGroup group, string name) =>
    ((FerruleScalar)group.Fields.Single(field => field.Name == name).Value).Value.BooleanValue;

var okCases = new (string Text, string Pattern, long Number, FerruleValue Optional, bool T, bool N, bool O)[]
{
    ("123456", @"[0-9]{1,6}", 42, FerruleValue.Null, true, true, false),
    ("1234567", @"[0-9]{1,6}", 1234567, FerruleValue.Null, false, false, false),
    ("x123", @"[0-9]+", 123, FerruleValue.Null, false, true, false),
    ("123\n", @"[0-9]+", 123, FerruleValue.Null, false, true, false),
    ("\n123", @"[0-9]+", 123, FerruleValue.Null, false, true, false),
    ("abc\ndef", @"(?m)^abc$", 0, FerruleValue.Null, false, false, false),
    ("abc\ndef", ".*", 0, FerruleValue.Null, false, true, true),
    ("abc\ndef", "(?s).*", 0, FerruleValue.Null, true, true, true),
    ("abc*def", @"[\s\S]*[\*~\r\n][\s\S]*", 0, FerruleValue.Null, true, false, false),
    ("abc\ndef", @"[\s\S]*[\*~\r\n][\s\S]*", 0, FerruleValue.Null, true, false, false),
    ("abcdef", @"[\s\S]*[\*~\r\n][\s\S]*", 0, FerruleValue.Null, false, false, false),
    ("123456", @"\A[0-9]{1,6}\z", 123, FerruleValue.Null, true, true, false),
    ("foo", "foo|bar", 0, FerruleValue.FromString("bar"), true, false, true),
    ("foox", "foo|bar", 0, FerruleValue.FromString("xbar"), false, false, false),
    ("ab", "a|ab", 0, FerruleValue.FromString("abc"), true, false, false),
    ("a.b", @"a\.b", 0, FerruleValue.FromString("axb"), true, false, false),
    ("ABC", "(?i)abc", 0, FerruleValue.FromString("AbC"), true, false, true),
    ("ab", "(?x) a b # comment", 0, FerruleValue.FromString("ab\n"), true, false, false),
    ("\U0001F642", ".", 7, FerruleValue.FromString(""), true, true, false),
    ("", "", 0, FerruleValue.Null, true, false, true),
    ("a", "", 0, FerruleValue.Null, false, false, true),
};

foreach (var c in okCases)
{
    var output = (FerruleGroup)GeneratedMapping.Execute(Source(c.Text, c.Pattern, c.Number, c.Optional));
    var actual = (BoolField(output, "TextMatched"), BoolField(output, "NumberMatched"), BoolField(output, "OptionalMatched"));
    if (actual != (c.T, c.N, c.O))
    {
        throw new InvalidOperationException($"Mismatch for {c.Text} / {c.Pattern}: got {actual}, expected {(c.T, c.N, c.O)}");
    }
}

foreach (var badPattern in new[] { "[", ")", "(abc", "foo)(bar" })
{
    try
    {
        GeneratedMapping.Execute(Source("foobar", badPattern, 0, FerruleValue.Null));
        throw new InvalidOperationException($"Expected failure for {badPattern}");
    }
    catch (FerruleRuntimeException error) when (
        error.Error == FerruleRuntimeError.FunctionInvalidArgument &&
        error.Function == "match_pattern")
    {
    }
}
"#;
