use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use ir::{Instance, Value};
use mfd::{ImportOptions, ImportProfile};

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ferrule_empty_comparison_{label}_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, content: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scalar_field<'a>(instance: &'a Instance, name: &str) -> Option<&'a Value> {
    instance.field(name).and_then(Instance::as_scalar)
}

fn import_executable(path: &Path) -> mapping::Project {
    let outcome =
        mfd::import_with_profile(path, &ImportOptions::default(), ImportProfile::Executable)
            .unwrap();
    assert!(
        outcome.imported.warnings.is_empty(),
        "unexpected import warnings: {:?}",
        outcome.imported.warnings
    );
    assert!(
        engine::validate(&outcome.imported.project).is_empty(),
        "validation issues: {:?}",
        engine::validate(&outcome.imported.project)
    );
    outcome.imported.project
}

fn run_xml(project: &mapping::Project, input_xml: &str) -> (Instance, String) {
    let source = format_xml::from_str(input_xml, &project.source).unwrap();
    let output = engine::run(project, &source).unwrap();
    let written = format_xml::to_string(&project.target, &output).unwrap();
    (output, written)
}

#[test]
fn missing_xml_mode_propagates_empty_through_or_and_if_else_and_roundtrips() {
    let dir = TempDir::new("xml_or_if_else");
    dir.write(
        "source.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Source">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Mode" type="xs:string" minOccurs="0"/>
        <xs:element name="Primary" type="xs:string" minOccurs="0"/>
        <xs:element name="Fallback" type="xs:string" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    dir.write(
        "target.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Target">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Result" type="xs:string" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    let design = dir.write(
        "design.mfd",
        r#"<mapping version="26"><component name="map"><structure><children>
  <component name="source" library="xml" kind="14"><data><root><entry name="FileInstance"><entry name="document"><entry name="Source">
    <entry name="Mode" outkey="1"/>
    <entry name="Primary" outkey="2"/>
    <entry name="Fallback" outkey="3"/>
  </entry></entry></entry></root><document schema="source.xsd" instanceroot="{}Source"/></data></component>
  <component name="target" library="xml" kind="14"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="Target">
    <entry name="Result" inpkey="50"/>
  </entry></entry></entry></root><document schema="target.xsd" instanceroot="{}Target"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="10"/></targets><data><constant value="A" datatype="string"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="11"/></targets><data><constant value="B" datatype="string"/></data></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="23"/><datapoint pos="1" key="24"/></sources><targets><datapoint pos="0" key="25"/></targets></component>
  <component name="logical-or" library="core" kind="5"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources><targets><datapoint pos="0" key="32"/></targets></component>
  <component name="if-else" library="core" kind="4"><sources><datapoint pos="0" key="40"/><datapoint pos="1" key="41"/><datapoint pos="2" key="42"/></sources><targets><datapoint pos="0" key="43"/></targets></component>
</children><connections>
  <edge from="1" to="20"/><edge from="10" to="21"/>
  <edge from="1" to="23"/><edge from="11" to="24"/>
  <edge from="22" to="30"/><edge from="25" to="31"/>
  <edge from="32" to="40"/><edge from="2" to="41"/><edge from="3" to="42"/>
  <edge from="43" to="50"/>
</connections></structure></component></mapping>"#,
    );

    let assert_behavior = |project: &mapping::Project, label: &str| {
        for (input_xml, expected) in [
            (
                "<Source><Mode>A</Mode><Primary>p</Primary><Fallback>f</Fallback></Source>",
                Some("p"),
            ),
            (
                "<Source><Mode>B</Mode><Primary>p</Primary><Fallback>f</Fallback></Source>",
                Some("p"),
            ),
            (
                "<Source><Mode>C</Mode><Primary>p</Primary><Fallback>f</Fallback></Source>",
                Some("f"),
            ),
            (
                "<Source><Primary>p</Primary><Fallback>f</Fallback></Source>",
                None,
            ),
        ] {
            let (output, xml) = run_xml(project, input_xml);
            match expected {
                Some(text) => {
                    assert_eq!(
                        scalar_field(&output, "Result"),
                        Some(&Value::String(text.into())),
                        "{label}: {input_xml}"
                    );
                    assert!(
                        xml.contains(&format!("<Result>{text}</Result>")),
                        "{label}: {xml}"
                    );
                }
                None => {
                    assert_eq!(
                        scalar_field(&output, "Result"),
                        Some(&Value::Null),
                        "{label}: {input_xml}"
                    );
                    assert!(!xml.contains("<Result>"), "{label}: {xml}");
                }
            }
        }
    };

    let original = import_executable(&design);
    assert_behavior(&original, "original");

    let exported1 = dir.path().join("roundtrip1.mfd");
    let warnings1 = mfd::export(&original, &exported1).unwrap();
    assert!(
        warnings1.is_empty(),
        "export cycle 1 warnings: {warnings1:?}"
    );
    let reimported1 = import_executable(&exported1);
    assert_behavior(&reimported1, "reimported1");

    let exported2 = dir.path().join("roundtrip2.mfd");
    let warnings2 = mfd::export(&reimported1, &exported2).unwrap();
    assert!(
        warnings2.is_empty(),
        "export cycle 2 warnings: {warnings2:?}"
    );
    let reimported2 = import_executable(&exported2);
    assert_behavior(&reimported2, "reimported2");
}

#[test]
fn missing_json_mode_propagates_empty_through_or_and_if_else() {
    let dir = TempDir::new("json_or_if_else");
    dir.write(
        "source.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "Mode": { "type": "string" },
    "Primary": { "type": "string" },
    "Fallback": { "type": "string" }
  }
}"#,
    );
    dir.write(
        "target.schema.json",
        r#"{
  "type": "object",
  "properties": {
    "Result": { "type": "string" }
  }
}"#,
    );
    let design = dir.write(
        "design.mfd",
        r#"<mapping version="26"><component name="map"><structure><children>
  <component name="source" library="json" kind="31"><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
    <entry name="Mode" type="json-property"><entry name="string" outkey="1"/></entry>
    <entry name="Primary" type="json-property"><entry name="string" outkey="2"/></entry>
    <entry name="Fallback" type="json-property"><entry name="string" outkey="3"/></entry>
  </entry></entry></entry></entry></root><json schema="source.schema.json"/></data></component>
  <component name="target" library="json" kind="31"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
    <entry name="Result" type="json-property"><entry name="string" inpkey="50"/></entry>
  </entry></entry></entry></entry></root><json schema="target.schema.json"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="10"/></targets><data><constant value="A" datatype="string"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="11"/></targets><data><constant value="B" datatype="string"/></data></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="23"/><datapoint pos="1" key="24"/></sources><targets><datapoint pos="0" key="25"/></targets></component>
  <component name="logical-or" library="core" kind="5"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources><targets><datapoint pos="0" key="32"/></targets></component>
  <component name="if-else" library="core" kind="4"><sources><datapoint pos="0" key="40"/><datapoint pos="1" key="41"/><datapoint pos="2" key="42"/></sources><targets><datapoint pos="0" key="43"/></targets></component>
</children><connections>
  <edge from="1" to="20"/><edge from="10" to="21"/>
  <edge from="1" to="23"/><edge from="11" to="24"/>
  <edge from="22" to="30"/><edge from="25" to="31"/>
  <edge from="32" to="40"/><edge from="2" to="41"/><edge from="3" to="42"/>
  <edge from="43" to="50"/>
</connections></structure></component></mapping>"#,
    );

    let project = import_executable(&design);
    for (input_json, expected) in [
        (r#"{"Mode":"A","Primary":"p","Fallback":"f"}"#, Some("p")),
        (r#"{"Mode":"B","Primary":"p","Fallback":"f"}"#, Some("p")),
        (r#"{"Mode":"C","Primary":"p","Fallback":"f"}"#, Some("f")),
        (r#"{"Primary":"p","Fallback":"f"}"#, None),
    ] {
        let source = format_json::from_str(input_json, &project.source).unwrap();
        let output = engine::run(&project, &source).unwrap();
        let rendered: serde_json::Value =
            serde_json::from_str(&format_json::to_string(&project.target, &output).unwrap())
                .unwrap();
        match expected {
            Some(text) => assert_eq!(
                rendered,
                serde_json::json!({"Result": text}),
                "{input_json}"
            ),
            None => assert_eq!(rendered, serde_json::json!({}), "{input_json}"),
        }
    }
}

#[test]
fn all_comparisons_propagate_empty_for_missing_operands() {
    let dir = TempDir::new("all_comparisons");
    dir.write(
        "source.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Source">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Left" type="xs:integer" minOccurs="0"/>
        <xs:element name="Right" type="xs:integer" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    dir.write(
        "target.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Target">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Eq" type="xs:boolean" minOccurs="0"/>
        <xs:element name="Ne" type="xs:boolean" minOccurs="0"/>
        <xs:element name="Lt" type="xs:boolean" minOccurs="0"/>
        <xs:element name="Gt" type="xs:boolean" minOccurs="0"/>
        <xs:element name="Le" type="xs:boolean" minOccurs="0"/>
        <xs:element name="Ge" type="xs:boolean" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    let design = dir.write(
        "design.mfd",
        r#"<mapping version="26"><component name="map"><structure><children>
  <component name="source" library="xml" kind="14"><data><root><entry name="FileInstance"><entry name="document"><entry name="Source">
    <entry name="Left" outkey="1"/>
    <entry name="Right" outkey="2"/>
  </entry></entry></entry></root><document schema="source.xsd" instanceroot="{}Source"/></data></component>
  <component name="target" library="xml" kind="14"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="Target">
    <entry name="Eq" inpkey="101"/>
    <entry name="Ne" inpkey="102"/>
    <entry name="Lt" inpkey="103"/>
    <entry name="Gt" inpkey="104"/>
    <entry name="Le" inpkey="105"/>
    <entry name="Ge" inpkey="106"/>
  </entry></entry></entry></root><document schema="target.xsd" instanceroot="{}Target"/></data></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="10"/><datapoint pos="1" key="11"/></sources><targets><datapoint pos="0" key="12"/></targets></component>
  <component name="not-equal" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
  <component name="less" library="core" kind="5"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources><targets><datapoint pos="0" key="32"/></targets></component>
  <component name="greater" library="core" kind="5"><sources><datapoint pos="0" key="40"/><datapoint pos="1" key="41"/></sources><targets><datapoint pos="0" key="42"/></targets></component>
  <component name="equal-or-less" library="core" kind="5"><sources><datapoint pos="0" key="50"/><datapoint pos="1" key="51"/></sources><targets><datapoint pos="0" key="52"/></targets></component>
  <component name="equal-or-greater" library="core" kind="5"><sources><datapoint pos="0" key="60"/><datapoint pos="1" key="61"/></sources><targets><datapoint pos="0" key="62"/></targets></component>
</children><connections>
  <edge from="1" to="10"/><edge from="2" to="11"/><edge from="12" to="101"/>
  <edge from="1" to="20"/><edge from="2" to="21"/><edge from="22" to="102"/>
  <edge from="1" to="30"/><edge from="2" to="31"/><edge from="32" to="103"/>
  <edge from="1" to="40"/><edge from="2" to="41"/><edge from="42" to="104"/>
  <edge from="1" to="50"/><edge from="2" to="51"/><edge from="52" to="105"/>
  <edge from="1" to="60"/><edge from="2" to="61"/><edge from="62" to="106"/>
</connections></structure></component></mapping>"#,
    );

    let project = import_executable(&design);
    let fields = ["Eq", "Ne", "Lt", "Gt", "Le", "Ge"];

    let (present_lt, _) = run_xml(&project, "<Source><Left>3</Left><Right>5</Right></Source>");
    for (field, expected) in fields.iter().zip([false, true, true, false, true, false]) {
        assert_eq!(
            scalar_field(&present_lt, field),
            Some(&Value::Bool(expected)),
            "{field}"
        );
    }

    let (present_eq, _) = run_xml(&project, "<Source><Left>5</Left><Right>5</Right></Source>");
    for (field, expected) in fields.iter().zip([true, false, false, false, true, true]) {
        assert_eq!(
            scalar_field(&present_eq, field),
            Some(&Value::Bool(expected)),
            "{field}"
        );
    }

    let (present_gt, _) = run_xml(&project, "<Source><Left>7</Left><Right>5</Right></Source>");
    for (field, expected) in fields.iter().zip([false, true, false, true, false, true]) {
        assert_eq!(
            scalar_field(&present_gt, field),
            Some(&Value::Bool(expected)),
            "{field}"
        );
    }

    for absent_xml in [
        "<Source><Right>5</Right></Source>",
        "<Source><Left>3</Left></Source>",
        "<Source/>",
    ] {
        let (output, xml) = run_xml(&project, absent_xml);
        for field in fields {
            assert_eq!(
                scalar_field(&output, field),
                Some(&Value::Null),
                "{absent_xml}: {field}"
            );
            assert!(!xml.contains(&format!("<{field}>")), "{absent_xml}: {xml}");
        }
    }
}

#[test]
fn logical_combinators_propagate_empty_without_type_mismatch() {
    let dir = TempDir::new("logical_combinators");
    dir.write(
        "source.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Source">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Mode" type="xs:string" minOccurs="0"/>
        <xs:element name="FlagA" type="xs:boolean" minOccurs="0"/>
        <xs:element name="FlagB" type="xs:boolean" minOccurs="0"/>
        <xs:element name="FlagC" type="xs:boolean" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    dir.write(
        "target.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Target">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="NotEq" type="xs:boolean" minOccurs="0"/>
        <xs:element name="AndTwo" type="xs:boolean" minOccurs="0"/>
        <xs:element name="OrTwo" type="xs:boolean" minOccurs="0"/>
        <xs:element name="OrThree" type="xs:boolean" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    let design = dir.write(
        "design.mfd",
        r#"<mapping version="26"><component name="map"><structure><children>
  <component name="source" library="xml" kind="14"><data><root><entry name="FileInstance"><entry name="document"><entry name="Source">
    <entry name="Mode" outkey="1"/>
    <entry name="FlagA" outkey="2"/>
    <entry name="FlagB" outkey="3"/>
    <entry name="FlagC" outkey="4"/>
  </entry></entry></entry></root><document schema="source.xsd" instanceroot="{}Source"/></data></component>
  <component name="target" library="xml" kind="14"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="Target">
    <entry name="NotEq" inpkey="101"/>
    <entry name="AndTwo" inpkey="102"/>
    <entry name="OrTwo" inpkey="103"/>
    <entry name="OrThree" inpkey="104"/>
  </entry></entry></entry></root><document schema="target.xsd" instanceroot="{}Target"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="10"/></targets><data><constant value="A" datatype="string"/></data></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
  <component name="logical-not" library="core" kind="5"><sources><datapoint pos="0" key="25"/></sources><targets><datapoint pos="0" key="26"/></targets></component>
  <component name="logical-and" library="core" kind="5"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources><targets><datapoint pos="0" key="32"/></targets></component>
  <component name="logical-or" library="core" kind="5"><sources><datapoint pos="0" key="40"/><datapoint pos="1" key="41"/></sources><targets><datapoint pos="0" key="42"/></targets></component>
  <component name="logical-or" library="core" kind="5"><sources><datapoint pos="0" key="50"/><datapoint pos="1" key="51"/><datapoint pos="2" key="52"/></sources><targets><datapoint pos="0" key="53"/></targets></component>
</children><connections>
  <edge from="1" to="20"/><edge from="10" to="21"/><edge from="22" to="25"/><edge from="26" to="101"/>
  <edge from="2" to="30"/><edge from="3" to="31"/><edge from="32" to="102"/>
  <edge from="2" to="40"/><edge from="3" to="41"/><edge from="42" to="103"/>
  <edge from="2" to="50"/><edge from="3" to="51"/><edge from="4" to="52"/><edge from="53" to="104"/>
</connections></structure></component></mapping>"#,
    );

    let project = import_executable(&design);

    let (present, _) = run_xml(
        &project,
        "<Source><Mode>A</Mode><FlagA>true</FlagA><FlagB>false</FlagB><FlagC>false</FlagC></Source>",
    );
    assert_eq!(scalar_field(&present, "NotEq"), Some(&Value::Bool(false)));
    assert_eq!(scalar_field(&present, "AndTwo"), Some(&Value::Bool(false)));
    assert_eq!(scalar_field(&present, "OrTwo"), Some(&Value::Bool(true)));
    assert_eq!(scalar_field(&present, "OrThree"), Some(&Value::Bool(true)));

    let (other_mode, _) = run_xml(
        &project,
        "<Source><Mode>C</Mode><FlagA>true</FlagA><FlagB>true</FlagB><FlagC>false</FlagC></Source>",
    );
    assert_eq!(scalar_field(&other_mode, "NotEq"), Some(&Value::Bool(true)));
    assert_eq!(
        scalar_field(&other_mode, "AndTwo"),
        Some(&Value::Bool(true))
    );

    let (partial, _) = run_xml(&project, "<Source><FlagA>true</FlagA></Source>");
    assert_eq!(scalar_field(&partial, "NotEq"), Some(&Value::Null));
    assert_eq!(scalar_field(&partial, "AndTwo"), Some(&Value::Null));
    assert_eq!(scalar_field(&partial, "OrTwo"), Some(&Value::Null));
    assert_eq!(scalar_field(&partial, "OrThree"), Some(&Value::Null));

    let (missing_third, _) = run_xml(
        &project,
        "<Source><FlagA>false</FlagA><FlagB>true</FlagB></Source>",
    );
    assert_eq!(
        scalar_field(&missing_third, "OrTwo"),
        Some(&Value::Bool(true))
    );
    assert_eq!(scalar_field(&missing_third, "OrThree"), Some(&Value::Null));
}

#[test]
fn multi_branch_if_else_propagates_empty_while_direct_bool_field_keeps_not_a_bool() {
    let dir = TempDir::new("if_else_contracts");
    dir.write(
        "source.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Source">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Mode" type="xs:string" minOccurs="0"/>
        <xs:element name="Flag" type="xs:boolean" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    dir.write(
        "target.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Target">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Label" type="xs:string" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );

    let multi_branch = dir.write(
        "multi.mfd",
        r#"<mapping version="26"><component name="map"><structure><children>
  <component name="source" library="xml" kind="14"><data><root><entry name="FileInstance"><entry name="document"><entry name="Source">
    <entry name="Mode" outkey="1"/>
  </entry></entry></entry></root><document schema="source.xsd" instanceroot="{}Source"/></data></component>
  <component name="target" library="xml" kind="14"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="Target">
    <entry name="Label" inpkey="90"/>
  </entry></entry></entry></root><document schema="target.xsd" instanceroot="{}Target"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="10"/></targets><data><constant value="A" datatype="string"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="11"/></targets><data><constant value="B" datatype="string"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="12"/></targets><data><constant value="one" datatype="string"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="13"/></targets><data><constant value="two" datatype="string"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="14"/></targets><data><constant value="other" datatype="string"/></data></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="23"/><datapoint pos="1" key="24"/></sources><targets><datapoint pos="0" key="25"/></targets></component>
  <component name="if-else" library="core" kind="4"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/><datapoint pos="2" key="32"/><datapoint pos="3" key="33"/><datapoint pos="4" key="34"/></sources><targets><datapoint pos="0" key="35"/></targets></component>
</children><connections>
  <edge from="1" to="20"/><edge from="10" to="21"/>
  <edge from="1" to="23"/><edge from="11" to="24"/>
  <edge from="22" to="30"/><edge from="12" to="31"/>
  <edge from="25" to="32"/><edge from="13" to="33"/>
  <edge from="14" to="34"/>
  <edge from="35" to="90"/>
</connections></structure></component></mapping>"#,
    );
    let multi_project = import_executable(&multi_branch);
    for (input_xml, expected) in [
        (
            "<Source><Mode>A</Mode></Source>",
            Value::String("one".into()),
        ),
        (
            "<Source><Mode>B</Mode></Source>",
            Value::String("two".into()),
        ),
        (
            "<Source><Mode>C</Mode></Source>",
            Value::String("other".into()),
        ),
        ("<Source/>", Value::Null),
    ] {
        let (output, _) = run_xml(&multi_project, input_xml);
        assert_eq!(
            scalar_field(&output, "Label"),
            Some(&expected),
            "{input_xml}"
        );
    }

    let direct_bool = dir.write(
        "direct_bool.mfd",
        r#"<mapping version="26"><component name="map"><structure><children>
  <component name="source" library="xml" kind="14"><data><root><entry name="FileInstance"><entry name="document"><entry name="Source">
    <entry name="Flag" outkey="1"/>
  </entry></entry></entry></root><document schema="source.xsd" instanceroot="{}Source"/></data></component>
  <component name="target" library="xml" kind="14"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="Target">
    <entry name="Label" inpkey="90"/>
  </entry></entry></entry></root><document schema="target.xsd" instanceroot="{}Target"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="10"/></targets><data><constant value="yes" datatype="string"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="11"/></targets><data><constant value="no" datatype="string"/></data></component>
  <component name="if-else" library="core" kind="4"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/><datapoint pos="2" key="32"/></sources><targets><datapoint pos="0" key="33"/></targets></component>
</children><connections>
  <edge from="1" to="30"/><edge from="10" to="31"/><edge from="11" to="32"/>
  <edge from="33" to="90"/>
</connections></structure></component></mapping>"#,
    );
    let direct_project = import_executable(&direct_bool);
    let (present_true, _) = run_xml(&direct_project, "<Source><Flag>true</Flag></Source>");
    assert_eq!(
        scalar_field(&present_true, "Label"),
        Some(&Value::String("yes".into()))
    );
    let missing = format_xml::from_str("<Source/>", &direct_project.source).unwrap();
    let err = engine::run(&direct_project, &missing).unwrap_err();
    assert!(
        matches!(err, engine::EngineError::NotABool { found: "null", .. }),
        "expected strict NotABool for direct missing boolean field, got {err:?}"
    );
}

#[test]
fn filters_with_nullable_comparison_predicates_handle_absent_fields_cleanly() {
    let dir = TempDir::new("nullable_filters");
    dir.write(
        "source.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Source">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Row" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Name" type="xs:string"/>
              <xs:element name="Mode" type="xs:string" minOccurs="0"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
        <xs:element name="SingleValue" type="xs:string" minOccurs="0"/>
        <xs:element name="SingleMode" type="xs:string" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    dir.write(
        "target.xsd",
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">
  <xs:element name="Target">
    <xs:complexType>
      <xs:sequence>
        <xs:element name="Matched" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Name" type="xs:string"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
        <xs:element name="Unmatched" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Name" type="xs:string"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
        <xs:element name="Either" minOccurs="0" maxOccurs="unbounded">
          <xs:complexType>
            <xs:sequence>
              <xs:element name="Name" type="xs:string"/>
            </xs:sequence>
          </xs:complexType>
        </xs:element>
        <xs:element name="SingleOut" type="xs:string" minOccurs="0"/>
      </xs:sequence>
    </xs:complexType>
  </xs:element>
</xs:schema>"#,
    );
    let design = dir.write(
        "design.mfd",
        r#"<mapping version="26"><component name="map"><structure><children>
  <component name="source" library="xml" kind="14"><data><root><entry name="FileInstance"><entry name="document"><entry name="Source">
    <entry name="Row" outkey="1">
      <entry name="Name" outkey="2"/>
      <entry name="Mode" outkey="3"/>
    </entry>
    <entry name="SingleValue" outkey="4"/>
    <entry name="SingleMode" outkey="5"/>
  </entry></entry></entry></root><document schema="source.xsd" instanceroot="{}Source"/></data></component>
  <component name="target" library="xml" kind="14"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="Target">
    <entry name="Matched" inpkey="201"><entry name="Name" inpkey="202"/></entry>
    <entry name="Unmatched" inpkey="211"><entry name="Name" inpkey="212"/></entry>
    <entry name="Either" inpkey="221"><entry name="Name" inpkey="222"/></entry>
    <entry name="SingleOut" inpkey="231"/>
  </entry></entry></entry></root><document schema="target.xsd" instanceroot="{}Target"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="10"/></targets><data><constant value="A" datatype="string"/></data></component>
  <component name="constant" library="core" kind="2"><targets><datapoint pos="0" key="11"/></targets><data><constant value="B" datatype="string"/></data></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="23"/><datapoint pos="1" key="24"/></sources><targets><datapoint pos="0" key="25"/></targets></component>
  <component name="logical-or" library="core" kind="5"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources><targets><datapoint pos="0" key="32"/></targets></component>
  <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="40"/><datapoint pos="1" key="41"/></sources><targets><datapoint pos="0" key="42"/><datapoint pos="1" key="43"/></targets></component>
  <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="50"/><datapoint pos="1" key="51"/></sources><targets><datapoint pos="0" key="52"/><datapoint pos="1" key="53"/></targets></component>
  <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="60"/><datapoint pos="1" key="61"/></sources><targets><datapoint pos="0" key="62"/></targets></component>
  <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="70"/><datapoint pos="1" key="71"/></sources><targets><datapoint pos="0" key="72"/><datapoint pos="1" key="73"/></targets></component>
</children><connections>
  <edge from="3" to="20"/><edge from="10" to="21"/>
  <edge from="3" to="23"/><edge from="11" to="24"/>
  <edge from="22" to="30"/><edge from="25" to="31"/>
  <edge from="1" to="40"/><edge from="22" to="41"/>
  <edge from="42" to="201"/><edge from="2" to="202"/>
  <edge from="43" to="211"/><edge from="2" to="212"/>
  <edge from="1" to="50"/><edge from="32" to="51"/>
  <edge from="52" to="221"/><edge from="2" to="222"/>
  <edge from="5" to="60"/><edge from="10" to="61"/>
  <edge from="4" to="70"/><edge from="62" to="71"/>
  <edge from="72" to="231"/>
</connections></structure></component></mapping>"#,
    );

    let project = import_executable(&design);

    let (output, _) = run_xml(
        &project,
        "<Source>
  <Row><Name>r1</Name><Mode>A</Mode></Row>
  <Row><Name>r2</Name><Mode>B</Mode></Row>
  <Row><Name>r3</Name></Row>
  <SingleValue>kept</SingleValue>
</Source>",
    );
    let names = |group: &str| -> Vec<String> {
        output
            .field(group)
            .and_then(Instance::as_repeated)
            .unwrap()
            .iter()
            .map(|row| match scalar_field(row, "Name") {
                Some(Value::String(s)) => s.clone(),
                other => panic!("expected Name string in {group}, got {other:?}"),
            })
            .collect()
    };
    assert_eq!(names("Matched"), vec!["r1"]);
    assert_eq!(names("Unmatched"), vec!["r2", "r3"]);
    assert_eq!(names("Either"), vec!["r1", "r2"]);
    assert_eq!(scalar_field(&output, "SingleOut"), Some(&Value::Null));

    let (present_single, _) = run_xml(
        &project,
        "<Source><SingleValue>kept</SingleValue><SingleMode>A</SingleMode></Source>",
    );
    assert_eq!(
        scalar_field(&present_single, "SingleOut"),
        Some(&Value::String("kept".into()))
    );
}
