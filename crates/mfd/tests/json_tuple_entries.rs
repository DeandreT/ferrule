use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

use format_json::JsonFormatError;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/conformance/fixtures/json-tuple-entries")
}

fn executable(path: &Path) -> Result<mapping::Project, mfd::MfdError> {
    Ok(mfd::import_with_profile(
        path,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )?
    .imported
    .project)
}

#[test]
fn tuple_swap_and_tail_survive_native_export_and_reimport() -> Result<(), Box<dyn Error>> {
    let dir = test_support::TempDir::new("tuple-entries")?;
    let design = fixture().join("mapping.mfd");
    let project = executable(&design)?;
    let exported = dir.path().join("roundtrip.mfd");
    let report = mfd::export_with_profile(&project, &exported, mfd::ExportProfile::NativeMfd)?;
    assert!(report.is_native_compatible(), "{report}");
    for path in [&design, &exported] {
        assert_tuple_wires(&fs::read_to_string(path)?)?;
    }
    let roundtrip = executable(&exported)?;
    for model in [&project, &roundtrip] {
        assert!(model.source.contains_json_tuple() && model.target.contains_json_tuple());
        for (input, expected) in [
            (
                include_str!("../../../docs/conformance/fixtures/json-tuple-entries/input.json"),
                include_str!("../../../docs/conformance/fixtures/json-tuple-entries/expected.json"),
            ),
            (
                r#"{"Closed":["first","second",37],"Open":["head",41]}"#,
                r#"{"Closed":["second","first",37],"Open":["head",41]}"#,
            ),
        ] {
            let result = engine::run(model, &format_json::from_str(input, &model.source)?)?;
            let actual: serde_json::Value =
                serde_json::from_str(&format_json::to_string(&model.target, &result)?)?;
            assert_eq!(actual, serde_json::from_str::<serde_json::Value>(expected)?);
        }
        for (bad, frame, position, field, expected, got) in [
            (
                r#"{"Closed":["first",45,37],"Open":["head",41,43,43,47]}"#,
                "Closed",
                2,
                "item2",
                "string",
                "number",
            ),
            (
                r#"{"Closed":["first","second",37],"Open":["head",41,"bad-tail",43,47]}"#,
                "Open",
                3,
                "rest",
                "integer",
                "string",
            ),
        ] {
            let error = format_json::from_str(bad, &model.source).unwrap_err();
            let JsonFormatError::TuplePosition {
                name,
                position: at,
                error,
            } = error
            else {
                panic!("expected a positional type error, got {error}");
            };
            assert_eq!((name.as_str(), at), (frame, position));
            assert!(
                matches!(*error, JsonFormatError::Shape { ref name, expected: ty, got: actual }
                if (name.as_str(), ty, actual) == (field, expected, got)),
                "{error}"
            );
        }
        for (bad, length) in [
            (r#"{"Closed":["first","second",37],"Open":["head"]}"#, 1),
            (
                r#"{"Closed":["first","second",37],"Open":["head",41,43,43,47,51]}"#,
                6,
            ),
        ] {
            let error = format_json::from_str(bad, &model.source).unwrap_err();
            assert!(
                matches!(error, JsonFormatError::TupleLengthMismatch { ref name, ref range, got }
                if name == "Open" && range == "between 2 and 5" && got == length),
                "{error}"
            );
        }
    }
    Ok(())
}

/// Read the serialized port owners and edges without using the importer's path
/// projection: a symmetric mistake in import and export must not pass.
fn assert_tuple_wires(xml: &str) -> Result<(), Box<dyn Error>> {
    let doc = roxmltree::Document::parse(xml)?;
    let mut sources = BTreeMap::new();
    let mut targets = BTreeMap::new();
    for role in doc
        .descendants()
        .filter(|n| n.attribute("type") == Some("json-item"))
    {
        let array = role.parent_element().unwrap();
        let property = array.parent_element().unwrap();
        assert_eq!(array.attribute("name"), Some("array"));
        assert_eq!(property.attribute("type"), Some("json-property"));
        assert!(role.attribute("outkey").is_none() && role.attribute("inpkey").is_none());
        let mut leaves = role.children().filter(|n| n.is_element());
        let leaf = leaves.next().unwrap();
        assert!(leaf.has_tag_name("entry") && leaves.next().is_none());
        let owner = format!(
            "{}/{}/{}",
            property.attribute("name").unwrap(),
            role.attribute("name").unwrap(),
            leaf.attribute("name").unwrap()
        );
        let component = role
            .ancestors()
            .find(|n| n.has_tag_name("component"))
            .unwrap();
        assert_eq!(component.attribute("library"), Some("json"));
        let boundary = component
            .descendants()
            .find(|n| n.has_tag_name("json"))
            .unwrap();
        let (key, pins) = match (leaf.attribute("outkey"), leaf.attribute("inpkey")) {
            (Some(key), None) if boundary.attribute("inputinstance") == Some("input.json") => {
                (key, &mut sources)
            }
            (None, Some(key)) if boundary.attribute("outputinstance") == Some("output.json") => {
                (key, &mut targets)
            }
            _ => panic!("expected one port on {owner}"),
        };
        assert!(pins.insert(key, owner).is_none());
    }
    assert_eq!((sources.len(), targets.len()), (6, 6));
    assert!(sources.keys().all(|key| !targets.contains_key(key)));
    let mut wires = Vec::new();
    for vertex in doc.descendants().filter(|n| n.has_tag_name("vertex")) {
        for edge in vertex.descendants().filter(|n| n.has_tag_name("edge")) {
            wires.push((
                sources[vertex.attribute("vertexkey").unwrap()].as_str(),
                targets[edge.attribute("vertexkey").unwrap()].as_str(),
            ));
        }
    }
    wires.sort_unstable();
    assert_eq!(
        wires,
        [
            ("Closed/0/string", "Closed/1/string"),
            ("Closed/1/string", "Closed/0/string"),
            ("Closed/2/number", "Closed/2/number"),
            ("Open/0/string", "Open/0/string"),
            ("Open/1/number", "Open/1/number"),
            ("Open/rest/number", "Open/rest/number"),
        ]
    );
    Ok(())
}

#[test]
fn ambiguous_positions_or_tail_are_not_executable() -> Result<(), Box<dyn Error>> {
    let dir = test_support::TempDir::new("tuple-entry-refusal")?;
    fs::copy(
        fixture().join("point.schema.json"),
        dir.path().join("point.schema.json"),
    )?;
    let original = fs::read_to_string(fixture().join("mapping.mfd"))?;
    for (from, to, reason) in [
        (
            "name=\"1\" type=\"json-item\"",
            "name=\"0\" type=\"json-item\"",
            "contains a JSON tuple frame",
        ),
        (
            "name=\"rest\" type=\"json-item\"",
            "name=\"2\" type=\"json-item\"",
            "contains a JSON tuple frame",
        ),
        (
            "name=\"number\" outkey=\"16\"",
            "name=\"integer\" outkey=\"16\"",
            "contains a JSON tuple frame",
        ),
        (
            "name=\"string\" inpkey=\"17\"",
            "name=\"string\" inpkey=\"18\"",
            "contains a JSON tuple frame",
        ),
        (
            r#"<edge vertexkey="22"/>"#,
            "",
            "complete direct positional projection",
        ),
        (
            r#"<edge vertexkey="19"/>"#,
            r#"<edge vertexkey="19"/><edge vertexkey="22"/>"#,
            "conflicting source feeds",
        ),
    ] {
        let malformed = original.replacen(from, to, 1);
        assert_ne!(malformed, original);
        let path = dir.path().join("mapping.mfd");
        fs::write(&path, malformed)?;
        let error = executable(&path).unwrap_err();
        let mfd::MfdError::IncompatibleImport(report) = error else {
            panic!("unexpected error for {from}: {error}");
        };
        assert!(
            report
                .issues
                .iter()
                .any(|issue| issue.kind == mfd::ImportIssueKind::ImportWarning
                    && issue.message.contains(reason)),
            "{report}"
        );
    }
    Ok(())
}

#[test]
fn tuple_selection_accounts_for_stripped_wrappers() -> Result<(), Box<dyn Error>> {
    let dir = test_support::TempDir::new("tuple-wrapper-ownership")?;
    fs::copy(
        fixture().join("point.schema.json"),
        dir.path().join("point.schema.json"),
    )?;
    let path = dir.path().join("mapping.mfd");
    let original = fs::read_to_string(fixture().join("mapping.mfd"))?.replace("\r\n", "\n");
    let split = original.find("<component name=\"Target\"").unwrap();
    for (side, src) in [("Source", true), ("Target", false)] {
        let (source, target) = original.split_at(split);
        let part = if src { source } else { target };
        for (from, to, reason) in [
            (
                "</root>",
                "<entry name=\"FileInstance\"/></root>",
                "does not have exactly one document branch",
            ),
            (
                "</entry>\n            </root>",
                "<entry name=\"document\"/></entry>\n            </root>",
                "does not have exactly one document branch",
            ),
            (
                "<entry name=\"root\">",
                "<!-- document branch -->\n<entry name=\"root\">",
                "",
            ),
            (
                "name=\"FileInstance\"",
                "name=\"FileInstance\" outkey=\"91\"",
                "has its own port or clone",
            ),
            (
                "name=\"document\"",
                "name=\"document\" clone=\"1\"",
                "has its own port or clone",
            ),
            (
                "<entry name=\"FileInstance\">",
                "<entry name=\"document\">",
                "does not follow FileInstance/document/root",
            ),
            (
                "<root>",
                "<root><header><entry name=\"unexpected\" outkey=\"91\"/></header>",
                "header contains a port or entry",
            ),
        ] {
            assert_eq!(part.matches(from).count(), 1);
            let revised = part.replace(from, to);
            let design = if src {
                revised + target
            } else {
                source.to_string() + &revised
            };
            fs::write(&path, design)?;
            if reason.is_empty() {
                executable(&path)?;
                continue;
            }
            let mfd::MfdError::IncompatibleImport(report) = executable(&path).unwrap_err() else {
                panic!("expected executable refusal");
            };
            assert!(
                report
                    .issues
                    .iter()
                    .any(|i| i.kind == mfd::ImportIssueKind::ImportWarning
                        && i.message.contains(&format!("component `{side}`:"))
                        && i.message.contains(&format!("JSON tuple wrapper {reason}"))),
                "{report}"
            );
        }
    }
    Ok(())
}

#[test]
fn tuple_xml_requires_unqualified_roles_and_element_only_content() -> Result<(), Box<dyn Error>> {
    let dir = test_support::TempDir::new("tuple-xml-grammar")?;
    fs::copy(
        fixture().join("point.schema.json"),
        dir.path().join("point.schema.json"),
    )?;
    let path = dir.path().join("mapping.mfd");
    let base = fs::read_to_string(fixture().join("mapping.mfd"))?.replace(
        "<mapping version=",
        "<mapping xmlns:f=\"urn:tuple-control\" version=",
    );
    let out = r#"<entry name="number" outkey="16"/>"#;
    let inp = r#"<entry name="string" inpkey="17"/>"#;
    let wrapper = r#"<entry name="FileInstance">"#;
    for (owner, from, to, reason) in [
        (
            "Source",
            out,
            r#"<f:entry name="number" outkey="16" />"#,
            "a namespaced element",
        ),
        (
            "Source",
            wrapper,
            r#"<entry name="FileInstance" f:expanded="1">"#,
            "a namespaced attribute",
        ),
        (
            "Target",
            inp,
            r#"<entry name="string" f:inpkey="17" />"#,
            "a namespaced attribute",
        ),
        (
            "Source",
            out,
            r#"<entry name="number" outkey="16" f:name="other" />"#,
            "a namespaced attribute",
        ),
        (
            "Target",
            inp,
            r#"<entry name="string" inpkey="17">unexpected</entry>"#,
            "non-whitespace character data",
        ),
        (
            "Source",
            out,
            r#"<entry name="number" outkey="16" />&#xa0;"#,
            "non-whitespace character data",
        ),
        (
            "Source",
            out,
            r#"<?tuple ignored?><entry name="number" outkey="16" />"#,
            "a processing instruction",
        ),
    ] {
        let design = base.replacen(from, to, 1);
        assert_ne!(design, base);
        fs::write(&path, design)?;
        let err = executable(&path).expect_err("tuple XML must refuse executable import");
        let mfd::MfdError::IncompatibleImport(report) = err else {
            panic!("unexpected error: {err}");
        };
        let message = format!(
            "component `{owner}`: could not read schema `point.schema.json` (JSON tuple entry tree contains {reason}); falling back to the entry tree"
        );
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.kind == mfd::ImportIssueKind::ImportWarning && i.message == message),
            "{report}"
        );
    }

    // An unused prefix declaration, ordinary XML whitespace and a comment
    // do not change the leaf identity or the order/multiplicity of the tail.
    fs::write(
        &path,
        base.replace(out, &format!("\r\n\t<!-- tail --> {out}\n")),
    )?;
    let p = executable(&path)?;
    let input = fs::read_to_string(fixture().join("input.json"))?;
    let expected: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(fixture().join("expected.json"))?)?;
    let output = engine::run(&p, &format_json::from_str(&input, &p.source)?)?;
    assert_eq!(format_json::to_value(&p.target, &output)?, expected);
    Ok(())
}
