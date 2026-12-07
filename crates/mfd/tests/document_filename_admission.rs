use std::error::Error;

struct TempDir(test_support::TempDir);

impl TempDir {
    fn new() -> std::io::Result<Self> {
        let path = test_support::TempDir::new("mfd-document-filename-admission")?;
        std::fs::write(
            path.join("document.xsd"),
            r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"><xs:element name="Document"><xs:complexType><xs:sequence><xs:element name="Value" type="xs:string"/></xs:sequence></xs:complexType></xs:element></xs:schema>"#,
        )?;
        std::fs::write(
            path.join("document.json"),
            r#"{"type":"object","properties":{"Value":{"type":"string"}},"required":["Value"]}"#,
        )?;
        std::fs::write(
            path.join("message.Config"),
            r#"<Config><Format standard="HL7"/><Elements><Data name="Value" type="string"/><Segment name="ABC"><Data ref="Value"/></Segment></Elements><Message><MessageType>DOC</MessageType><Group name="DOC"><Segment ref="ABC"/></Group></Message></Config>"#,
        )?;
        Ok(Self(path))
    }
}

fn design(format: &str, edges: &str) -> String {
    let component = |name: &str, source: bool| {
        let (library, kind, content, settings) = match format {
            "JSON" => (
                "json",
                "31",
                format!(
                    r#"<entry name="root"><entry name="Value" type="json-property" {}="{}"/></entry>"#,
                    if source { "outkey" } else { "inpkey" },
                    if source { 11 } else { 21 }
                ),
                r#"<json schema="document.json"/>"#,
            ),
            "EDI" => (
                "text",
                "16",
                format!(
                    r#"<entry name="DOC"><entry name="ABC"><entry name="Value" {}="{}"/></entry></entry>"#,
                    if source { "outkey" } else { "inpkey" },
                    if source { 11 } else { 21 }
                ),
                r#"<text type="edi" kind="EDIHL7" config="message.Config"/>"#,
            ),
            _ => (
                "xml",
                "14",
                format!(
                    r#"<entry name="Document"><entry name="Value" {}="{}"/></entry>"#,
                    if source { "outkey" } else { "inpkey" },
                    if source { 11 } else { 21 }
                ),
                r#"<document schema="document.xsd" instanceroot="{}Document"/>"#,
            ),
        };
        let settings = settings.replace(
            "/>",
            &format!(
                " {}=\"preview.dat\"/>",
                if source {
                    "inputinstance"
                } else {
                    "outputinstance"
                }
            ),
        );
        format!(
            r#"<component name="{name}" library="{library}" kind="{kind}">{}<data><root><entry name="FileInstance" inpkey="{}" outkey="{}"><file role="{}" name="preview.dat"/><entry name="document">{content}</entry></entry></root>{settings}</data></component>"#,
            if source {
                ""
            } else {
                r#"<properties XSLTDefaultOutput="1"/>"#
            },
            if source { 13 } else { 23 },
            if source { 14 } else { 24 },
            if source {
                "inputinstance"
            } else {
                "outputinstance"
            }
        )
    };
    format!(
        r#"<mapping version="26"><component name="map"><structure><children>
      <component name="path" library="core" kind="6"><targets><datapoint key="1"/></targets><data><input datatype="string" required="1"/><parameter usageKind="input" name="FilePath"/></data></component>
      {}{}
      </children></structure><connections><edge from="11" to="21"/>{edges}</connections></component></mapping>"#,
        component("source", true),
        component("target", false)
    )
}

#[test]
fn json_and_edi_wrapper_connections_admit_inputs_and_refuse_unadmitted_outputs()
-> Result<(), Box<dyn Error>> {
    let directory = TempDir::new()?;
    for format in ["JSON", "EDI"] {
        for (name, port, edge) in [
            ("source", 13, r#"<edge from="1" to="13"/>"#),
            ("target", 23, r#"<edge from="1" to="23"/>"#),
        ] {
            let path = directory.0.join(format!("{format}-{port}.mfd"));
            let text = design(format, edge);
            std::fs::write(&path, &text)?;
            let result = mfd::import_with_profile(
                &path,
                &mfd::ImportOptions::default(),
                mfd::ImportProfile::Executable,
            )?;
            assert!(
                result.imported.warnings.is_empty(),
                "{format}/{name}: {:?}",
                result.imported.warnings
            );
            assert!(engine::validate(&result.imported.project).is_empty());
            if name == "source" {
                assert!(
                    result
                        .imported
                        .project
                        .source_options
                        .endpoint_filename
                        .is_some()
                );
                assert!(result.imported.project.source_path.is_none());
                assert_eq!(
                    result.imported.project.target_path.as_deref(),
                    Some("preview.dat")
                );
            } else {
                assert!(
                    result
                        .imported
                        .project
                        .target_options
                        .endpoint_filename
                        .is_some()
                );
                assert!(result.imported.project.target_path.is_none());
                assert_eq!(
                    result.imported.project.source_path.as_deref(),
                    Some("preview.dat")
                );
            }
            assert_eq!(std::fs::read_to_string(path)?, text);
        }
        for (name, direction, port, edge) in [
            ("source", "output", 14, r#"<edge from="14" to="21"/>"#),
            ("target", "output", 24, r#"<edge from="24" to="21"/>"#),
        ] {
            let path = directory.0.join(format!("{format}-{port}.mfd"));
            let text = design(format, edge).replace(r#"<edge from="11" to="21"/>"#, "");
            std::fs::write(&path, &text)?;
            let expected = format!(
                "{format} component `{name}` has connected FileInstance {direction} port `{port}`; filename-driven documents are unsupported"
            );
            let imported = mfd::import(&path)?;
            assert!(
                imported.warnings.contains(&expected),
                "{:?}",
                imported.warnings
            );
            let error = mfd::import_with_profile(
                &path,
                &mfd::ImportOptions::default(),
                mfd::ImportProfile::Executable,
            )
            .err()
            .ok_or("filename connection admitted")?;
            assert!(error.to_string().contains(&expected), "{error}");
            assert_eq!(std::fs::read_to_string(path)?, text);
        }
    }
    Ok(())
}

#[test]
fn unconnected_wrappers_and_same_named_payload_fields_are_executable() -> Result<(), Box<dyn Error>>
{
    let directory = TempDir::new()?;
    for format in ["JSON", "EDI", "XML"] {
        let path = directory.0.join(format!("{format}.mfd"));
        std::fs::write(&path, design(format, ""))?;
        let result = mfd::import_with_profile(
            &path,
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )?;
        assert_eq!(
            result.imported.project.source_path.as_deref(),
            Some("preview.dat")
        );
        assert_eq!(
            result.imported.project.target_path.as_deref(),
            Some("preview.dat")
        );
        assert_eq!(
            result.imported.project.graph.nodes.len(),
            1,
            "{format}: {:?}",
            result.imported.project.root
        );
        let document = if format == "EDI" {
            r#"{"ABC":{"Value":"retained"}}"#
        } else {
            r#"{"Value":"retained"}"#
        };
        let source = format_json::from_str(document, &result.imported.project.source)?;
        let expected = format_json::from_str(document, &result.imported.project.target)?;
        assert_eq!(
            engine::run(&result.imported.project, &source)?,
            expected,
            "{format}"
        );
    }
    let path = directory.0.join("payload-name.mfd");
    std::fs::write(
        directory.0.join("document.json"),
        r#"{"type":"object","properties":{"FileInstance":{"type":"string"}},"required":["FileInstance"]}"#,
    )?;
    std::fs::write(
        &path,
        design("JSON", "").replace("name=\"Value\"", "name=\"FileInstance\""),
    )?;
    mfd::import_with_profile(
        &path,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?;
    Ok(())
}

#[test]
fn xml_runtime_paths_cannot_fall_back_to_preview_paths() -> Result<(), Box<dyn Error>> {
    let directory = TempDir::new()?;
    for (port, expected) in [
        (
            13,
            "primary source `source` has connected FileInstance input port `13`; runtime filename acquisition is unsupported",
        ),
        (
            23,
            "target `target` has a connected FileInstance path without a supported document driver; dynamic document output was skipped",
        ),
    ] {
        let path = directory.0.join(format!("xml-{port}.mfd"));
        let text = design("XML", &format!(r#"<edge from="1" to="{port}"/>"#));
        std::fs::write(&path, &text)?;
        let imported = mfd::import(&path)?;
        assert!(
            imported.warnings.iter().any(|w| w == expected),
            "{:?}",
            imported.warnings
        );
        assert!(engine::validate(&imported.project).is_empty());
        let error = mfd::import_with_profile(
            &path,
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )
        .err()
        .ok_or("runtime path lost without a refusal")?;
        assert!(error.to_string().contains(expected));
        assert_eq!(std::fs::read_to_string(path)?, text);
    }
    Ok(())
}
