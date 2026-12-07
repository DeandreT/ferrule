//! `lang:match-pattern` (and `core:match-pattern`) import as `match_pattern`
//! with full-text anchoring and round-trip natively as `lang:match-pattern`.

use std::path::{Path, PathBuf};

use ir::{Instance, Value};
use mapping::{Node, Project};
use test_support::TempDir;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn write_design(directory: &Path, library: &str) -> Result<PathBuf, std::io::Error> {
    std::fs::write(
        directory.join("source.xsd"),
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Input"><xs:complexType><xs:sequence>
    <xs:element name="Value" type="xs:string" minOccurs="0"/>
    <xs:element name="Pattern" type="xs:string" minOccurs="0"/>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#,
    )?;
    std::fs::write(
        directory.join("target.xsd"),
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Output"><xs:complexType><xs:sequence>
    <xs:element name="Matched" type="xs:boolean"/>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#,
    )?;
    let design = directory.join(format!("{library}.mfd"));
    std::fs::write(
        &design,
        format!(
            r#"<mapping version="26"><component name="map"><properties SelectedLanguage="builtin"/><structure><children>
  <component name="source" library="xml" kind="14"><data>
    <root><entry name="Input"><entry name="Value" outkey="10"/><entry name="Pattern" outkey="11"/></entry></root>
    <document schema="source.xsd" inputinstance="source.xml" instanceroot="{{}}Input"/>
  </data></component>
  <component name="match-pattern" library="{library}" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
  <component name="target" library="xml" kind="14"><properties XSLTDefaultOutput="1"/><data>
    <root><entry name="Output"><entry name="Matched" inpkey="30"/></entry></root>
    <document schema="target.xsd" outputinstance="target.xml" instanceroot="{{}}Output"/>
  </data></component>
</children><graph><vertices>
  <vertex vertexkey="10"><edges><edge vertexkey="20"/></edges></vertex>
  <vertex vertexkey="11"><edges><edge vertexkey="21"/></edges></vertex>
  <vertex vertexkey="22"><edges><edge vertexkey="30"/></edges></vertex>
</vertices></graph></structure></component></mapping>"#
        ),
    )?;
    Ok(design)
}

fn write_udf_design(directory: &Path) -> Result<PathBuf, std::io::Error> {
    std::fs::write(
        directory.join("source.xsd"),
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Input"><xs:complexType><xs:sequence>
    <xs:element name="Value" type="xs:string" minOccurs="0"/>
    <xs:element name="Pattern" type="xs:string" minOccurs="0"/>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#,
    )?;
    std::fs::write(
        directory.join("target.xsd"),
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Output"><xs:complexType><xs:sequence>
    <xs:element name="Matched" type="xs:boolean"/>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#,
    )?;
    let design = directory.join("udf.mfd");
    std::fs::write(
        &design,
        r#"<mapping version="26">
  <component name="map"><properties SelectedLanguage="builtin"/><structure><children>
    <component name="source" library="xml" kind="14"><data>
      <root><entry name="Input"><entry name="Value" outkey="10"/><entry name="Pattern" outkey="11"/></entry></root>
      <document schema="source.xsd" inputinstance="source.xml" instanceroot="{}Input"/>
    </data></component>
    <component name="CheckPattern" library="user" uid="2" kind="19"><data><root><entry name="value" inpkey="20" componentid="1"/><entry name="pattern" inpkey="21" componentid="2"/></root><root rootindex="1"><entry name="result" outkey="22" componentid="4"/></root></data></component>
    <component name="target" library="xml" kind="14"><properties XSLTDefaultOutput="1"/><data>
      <root><entry name="Output"><entry name="Matched" inpkey="30"/></entry></root>
      <document schema="target.xsd" outputinstance="target.xml" instanceroot="{}Output"/>
    </data></component>
  </children><graph><vertices>
    <vertex vertexkey="10"><edges><edge vertexkey="20"/></edges></vertex>
    <vertex vertexkey="11"><edges><edge vertexkey="21"/></edges></vertex>
    <vertex vertexkey="22"><edges><edge vertexkey="30"/></edges></vertex>
  </vertices></graph></structure></component>
  <component name="CheckPattern" library="user" uid="10" kind="19"><structure><children>
    <component name="value" library="core" uid="1" kind="6"><targets><datapoint pos="0" key="1"/></targets><data><input datatype="string"/><parameter usageKind="input" name="value"/></data></component>
    <component name="pattern" library="core" uid="2" kind="6"><targets><datapoint pos="0" key="2"/></targets><data><input datatype="string"/><parameter usageKind="input" name="pattern"/></data></component>
    <component name="match-pattern" library="lang" uid="3" kind="5"><sources><datapoint pos="0" key="3"/><datapoint pos="1" key="4"/></sources><targets><datapoint pos="0" key="5"/></targets></component>
    <component name="result" library="core" uid="4" kind="7"><sources><datapoint pos="0" key="6"/></sources><data><output datatype="boolean"/><parameter usageKind="output" name="result"/></data></component>
  </children><graph><vertices>
    <vertex vertexkey="1"><edges><edge vertexkey="3"/></edges></vertex>
    <vertex vertexkey="2"><edges><edge vertexkey="4"/></edges></vertex>
    <vertex vertexkey="5"><edges><edge vertexkey="6"/></edges></vertex>
  </vertices></graph></structure></component>
</mapping>"#,
    )?;
    Ok(design)
}

fn xml_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn run(project: &Project, value: Option<&str>, pattern: Option<&str>) -> TestResult<Value> {
    let mut body = String::from("<Input>");
    if let Some(value) = value {
        body.push_str("<Value>");
        body.push_str(&xml_text(value));
        body.push_str("</Value>");
    }
    if let Some(pattern) = pattern {
        body.push_str("<Pattern>");
        body.push_str(&xml_text(pattern));
        body.push_str("</Pattern>");
    }
    body.push_str("</Input>");
    let source = format_xml::from_str(&body, &project.source)?;
    let output = engine::run(project, &source)?;
    output
        .field("Matched")
        .and_then(Instance::as_scalar)
        .cloned()
        .ok_or_else(|| "missing Matched".into())
}

fn called_functions(project: &Project) -> Vec<&str> {
    project
        .user_functions
        .values()
        .flat_map(|function| function.body.nodes.values())
        .chain(project.graph.nodes.values())
        .filter_map(|node| match node {
            Node::Call { function, .. } => Some(function.as_str()),
            _ => None,
        })
        .collect()
}

fn assert_csharp_member(project: &Project, member: &str) -> TestResult {
    let program = codegen::lower(project)?;
    let artifacts = codegen_csharp::emit(&program)?;
    let source = artifacts
        .files()
        .iter()
        .find(|file| file.path.as_str() == "GeneratedMapping.cs")
        .expect("mapping source");
    let source = std::str::from_utf8(&source.contents)?;
    assert!(source.contains(&format!("FerruleFunctions.{member}(")));
    Ok(())
}

#[test]
fn lang_and_core_match_pattern_import_execute_and_round_trip() -> TestResult {
    for library in ["lang", "core"] {
        let directory = TempDir::new("mfd_match_pattern")?;
        let imported = mfd::import(&write_design(directory.path(), library)?)?;
        assert!(
            imported.warnings.is_empty(),
            "{library}: {:?}",
            imported.warnings
        );
        assert!(engine::validate(&imported.project).is_empty(), "{library}");
        assert_eq!(called_functions(&imported.project), ["match_pattern"]);

        let exported_path = directory.path().join("roundtrip.mfd");
        let export_warnings = mfd::export(&imported.project, &exported_path)?;
        assert!(export_warnings.is_empty(), "{library}: {export_warnings:?}");
        let exported = std::fs::read_to_string(&exported_path)?;
        assert!(exported.contains("SelectedLanguage=\"builtin\""));
        assert!(exported.contains("name=\"match-pattern\" library=\"lang\""));

        let reimported = mfd::import(&exported_path)?;
        assert!(
            reimported.warnings.is_empty(),
            "{library}: {:?}",
            reimported.warnings
        );
        assert_eq!(called_functions(&reimported.project), ["match_pattern"]);
        assert_csharp_member(&reimported.project, "CallMatchPattern")?;

        for project in [&imported.project, &reimported.project] {
            for (value, pattern, expected) in [
                // Whole-string anchoring vs partial match
                (Some("123456"), Some(r"[0-9]{1,6}"), true),
                (Some("1234567"), Some(r"[0-9]{1,6}"), false),
                (Some("x123"), Some(r"[0-9]+"), false),
                (Some("123x"), Some(r"[0-9]+"), false),
                (Some("123\n"), Some(r"[0-9]+"), false),
                (Some("\n123"), Some(r"[0-9]+"), false),
                // Already-anchored and special regex characters
                (Some("123456"), Some(r"\A[0-9]{1,6}\z"), true),
                (Some("1234567"), Some(r"\A[0-9]{1,6}\z"), false),
                (Some("abc*def"), Some(r"[\s\S]*[\*~\r\n][\s\S]*"), true),
                (Some("abc\ndef"), Some(r"[\s\S]*[\*~\r\n][\s\S]*"), true),
                (Some("abcdef"), Some(r"[\s\S]*[\*~\r\n][\s\S]*"), false),
                (Some("a.b"), Some(r"a\.b"), true),
                (Some("axb"), Some(r"a\.b"), false),
                // Alternation must not leak out of anchors
                (Some("foo"), Some("foo|bar"), true),
                (Some("bar"), Some("foo|bar"), true),
                (Some("foox"), Some("foo|bar"), false),
                (Some("xbar"), Some("foo|bar"), false),
                (Some("ab"), Some("a|ab"), true),
                // Null and empty behavior
                (Some(""), Some(""), true),
                (Some("a"), Some(""), false),
                (None, Some(""), true),
                (None, Some(".*"), true),
                (None, Some("a+"), false),
                (Some(""), None, true),
                (Some("a"), None, false),
            ] {
                assert_eq!(
                    run(project, value, pattern)?,
                    Value::Bool(expected),
                    "{library} value={value:?} pattern={pattern:?}"
                );
            }

            for bad_pattern in ["[", ")", "(abc", "foo)(bar"] {
                let error = run(project, Some("foobar"), Some(bad_pattern))
                    .unwrap_err()
                    .to_string();
                assert!(
                    error.contains("match_pattern") && error.contains("pattern is invalid"),
                    "{library} bad={bad_pattern:?}: {error}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn match_pattern_round_trips_inside_user_defined_function() -> TestResult {
    let directory = TempDir::new("mfd_match_pattern_udf")?;
    let imported = mfd::import(&write_udf_design(directory.path())?)?;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    assert!(engine::validate(&imported.project).is_empty());
    assert!(
        called_functions(&imported.project)
            .iter()
            .all(|name| *name == "match_pattern")
    );
    assert_eq!(
        run(&imported.project, Some("AB"), Some(r"[A-Za-z]{2}"))?,
        Value::Bool(true)
    );
    assert_eq!(
        run(&imported.project, Some("ABC"), Some(r"[A-Za-z]{2}"))?,
        Value::Bool(false)
    );

    let exported_path = directory.path().join("udf-roundtrip.mfd");
    let warnings = mfd::export(&imported.project, &exported_path)?;
    assert!(warnings.is_empty(), "{warnings:?}");
    let reimported = mfd::import(&exported_path)?;
    assert!(reimported.warnings.is_empty(), "{:?}", reimported.warnings);
    assert_eq!(
        run(&reimported.project, Some("AB"), Some(r"[A-Za-z]{2}"))?,
        Value::Bool(true)
    );
    assert_eq!(
        run(&reimported.project, Some("ABC"), Some(r"[A-Za-z]{2}"))?,
        Value::Bool(false)
    );
    assert_csharp_member(&reimported.project, "CallMatchPattern")?;
    Ok(())
}
