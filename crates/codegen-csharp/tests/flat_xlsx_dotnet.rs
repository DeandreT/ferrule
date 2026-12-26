use std::process::Command;
use test_support::{DotnetTemp, TempDir};

fn project() -> mapping::Project {
    serde_json::from_str(r#"{"source":{"name":"Row","kind":{"kind":"group","children":[{"name":"item","kind":{"kind":"scalar","ty":"string"}},{"name":"qty","kind":{"kind":"scalar","ty":"int"}}]}},"target":{"name":"Row","kind":{"kind":"group","children":[{"name":"label","kind":{"kind":"scalar","ty":"string"}},{"name":"quantity","kind":{"kind":"scalar","ty":"int"}}]}},"source_options":{"json_document":true},"target_options":{"tabular_kind":"xlsx","xlsx_sheet":"Order","has_header_row":true},"graph":{"nodes":{"1":{"kind":"source_field","path":["item"]},"2":{"kind":"source_field","path":["qty"]}}},"root":{"target_field":"","bindings":[{"target_field":"label","node":1},{"target_field":"quantity","node":2}],"children":[]}}"#).unwrap()
}
#[test]
fn generated_workbook_decodes_to_interpreted_row() {
    compare_workbooks(project(), "label");
}

#[test]
fn admitted_header_preserves_literal_ooxml_escape() {
    let json = serde_json::to_string(&project()).unwrap();
    let p = serde_json::from_str(&json.replace("\"label\"", "\"field_x0041_\"")).unwrap();
    compare_workbooks(p, "field_x0041_");
}

fn compare_workbooks(p: mapping::Project, header: &str) {
    let dir = TempDir::new("xlsx-byte-output").unwrap();
    let input_json = r#"{"item":"=1+2","qty":17}"#;
    let input = format_json::from_str(input_json, &p.source).unwrap();
    let expected = engine::run(&p, &input).unwrap();
    let native = format_xlsx::to_bytes(
        &p.target,
        std::slice::from_ref(&expected),
        Some("Order"),
        1,
        &[],
        true,
    )
    .unwrap();
    std::fs::write(dir.path().join("native.xlsx"), native).unwrap();
    dir.write("input.json", input_json).unwrap();
    for f in codegen_csharp::emit_with_flat_xlsx_output(&p)
        .unwrap()
        .files()
    {
        dir.write(f.path.as_str(), &f.contents).unwrap();
    }
    dir.write("Harness/Harness.csproj",r#"<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings></PropertyGroup><ItemGroup><ProjectReference Include="../Ferrule.Generated.csproj" /></ItemGroup></Project>"#).unwrap();
    dir.write("Harness/Program.cs",r#"using System.IO.Compression;
using System.Xml.Linq;
using Ferrule.Generated;
using Ferrule.Runtime;
var ctx = new FerruleExecutionContext("unused");
byte[] Run(byte[] input) => GeneratedMapping.ExecuteJsonToXlsxBytes(input,ctx);
var input=File.ReadAllBytes("input.json"); var first=Run(input);
foreach (var bad in new[]{new byte[65537], "{\"item\":\"X\",\"qty\":9999999999999999}"u8.ToArray()}) {
 try {Run(bad); throw new Exception("expected refusal");} catch(InvalidDataException) {} }
if (!first.SequenceEqual(Run(input))) throw new Exception("unstable");
XNamespace s="http://schemas.openxmlformats.org/spreadsheetml/2006/main";
string Cell(ZipArchive zip, string addr) {
 XElement Part(string path) { using var stream=zip.GetEntry(path)!.Open(); return XElement.Load(stream); }
 var c=Part("xl/worksheets/sheet1.xml").Descendants(s+"c").Single(x=>(string?)x.Attribute("r")==addr);
 if(c.Element(s+"f")!=null) throw new Exception("Unexpected formula at "+addr);
 return (string?)c.Attribute("t") switch {
  "s" => string.Concat(Part("xl/sharedStrings.xml").Elements(s+"si").ElementAt((int)c.Element(s+"v")!).Descendants(s+"t").Select(t=>t.Value)),
  "inlineStr" => (string)c.Element(s+"is")!.Element(s+"t")!,
  _ => throw new Exception("Expected literal text at "+addr)
 };
}
using var reference=ZipFile.OpenRead("native.xlsx");
using var book=new ZipArchive(new MemoryStream(first),ZipArchiveMode.Read);
foreach(var path in book.Entries.Where(e=>e.FullName.EndsWith(".rels"))) {
 using var stream=path.Open();
 if(XElement.Load(stream).Elements().Any(r=>string.Equals((string?)r.Attribute("TargetMode"),"External",StringComparison.OrdinalIgnoreCase)))
  throw new Exception("Unexpected external relationship");
}
if(Cell(reference,"A2")!="=1+2" || Cell(book,"A2")!="=1+2") throw new Exception("Formula-like text changed");
var nativeHeader=Cell(reference,"A1"); var generatedHeader=Cell(book,"A1");
var expectedHeader=args[0]=="field_x0041_" ? "field_x005F_x0041_" : args[0];
if(nativeHeader!=expectedHeader || generatedHeader!=nativeHeader)
 throw new Exception($"A1 literal: expected {expectedHeader}, native {nativeHeader}, generated {generatedHeader}");
Console.OpenStandardOutput().Write(first);"#).unwrap();
    let result = Command::new("dotnet")
        .dotnet_temp(dir.path())
        .env("DOTNET_ADD_GLOBAL_TOOLS_TO_PATH", "false")
        .current_dir(dir.path())
        .args(["build", "-c", "Release", "Harness/Harness.csproj"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    let run = Command::new("dotnet")
        .dotnet_temp(dir.path())
        .env("DOTNET_ADD_GLOBAL_TOOLS_TO_PATH", "false")
        .current_dir(dir.path())
        .arg(dir.path().join("Harness/bin/Release/net10.0/Harness.dll"))
        .arg(header)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let bytes = run.stdout;
    assert_eq!(
        format_xlsx::from_bytes_bounded(
            &bytes,
            &p.target,
            Some("Order"),
            1,
            &[],
            true,
            &Default::default()
        )
        .unwrap(),
        std::slice::from_ref(&expected)
    );
    assert_eq!(
        bytes,
        format_xlsx::to_flat_package(&p.target, &[expected], "Order").unwrap()
    );
}
#[test]
fn update_existing_is_not_a_new_document() {
    let mut p = project();
    p.target_options.xlsx_update_existing = true;
    assert!(codegen_csharp::emit_with_flat_xlsx_output(&p).is_err());
}
