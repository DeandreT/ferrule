use std::path::{Path, PathBuf};

fn directory(case: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/physical-distinct-count")
        .join(case)
}

#[test]
fn physical_distinct_counts_preserve_document_and_batch_totals() {
    for case in ["control", "filtered", "nil"] {
        check_complete_output(case);
    }
}

#[test]
fn current_item_distinct_count_skips_nil_and_absent_but_counts_empty_text() {
    check_complete_output("current-item");
}

fn check_complete_output(case: &str) {
    let dir = directory(case);
    let project = saved_project(&dir.join("probe.mfd"));
    assert!(
        project.graph.nodes.values().any(|node| matches!(
            node,
            mapping::Node::Aggregate {
                function: mapping::AggregateOp::CountDistinctText,
                expression: Some(_),
                ..
            }
        )),
        "{case}"
    );
    let input = format_xml::from_str(
        &std::fs::read_to_string(dir.join("input.xml")).unwrap(),
        &project.source,
    )
    .unwrap();
    let actual = engine::run(&project, &input).unwrap();
    let expected = format_xml::from_str(
        &std::fs::read_to_string(dir.join("expected.xml")).unwrap(),
        &project.target,
    )
    .unwrap();
    assert_eq!(actual, expected, "{case}");
}

fn saved_project(path: &Path) -> mapping::Project {
    let outcome = mfd::import_with_profile(
        path,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )
    .unwrap();
    assert!(outcome.report.executable);
    assert!(outcome.imported.warnings.is_empty());
    let saved = mapping::project_file::encode_pretty(&outcome.imported.project).unwrap();
    let project = mapping::project_file::decode_str(&saved).unwrap();
    assert_eq!(
        mapping::project_file::encode_pretty(&project).unwrap(),
        saved
    );
    project
}

#[test]
fn invalid_distinct_inputs_and_ambiguous_owners_cannot_publish_a_project() {
    let dir = directory("control");
    let original = std::fs::read_to_string(dir.join("probe.mfd")).unwrap();
    let tmp = test_support::TempDir::new("physical-distinct-refusal").unwrap();
    for name in ["input.xml", "input.xsd", "results.xsd"] {
        std::fs::copy(dir.join(name), tmp.path().join(name)).unwrap();
    }
    let path = tmp.path().join("changed.mfd");
    let computed = original
        .replace("</children>", r#"<component name="trim" library="core" kind="5"><sources><datapoint pos="0" key="80"/></sources><targets><datapoint pos="0" key="81"/></targets></component></children>"#)
        .replace(r#"<edge vertexkey="30" />"#, r#"<edge vertexkey="80"/>"#)
        .replace("</vertices>", r#"<vertex vertexkey="81"><edges><edge vertexkey="30"/></edges></vertex></vertices>"#);
    let grouped = original
        .replace("</children>", r#"<component name="group-by" library="core" kind="5"><sources><datapoint pos="0" key="80"/><datapoint pos="1" key="81"/></sources><targets><datapoint pos="0" key="82"/><datapoint pos="1" key="83"/></targets></component></children>"#)
        .replace(r#"<edge vertexkey="30" />"#, r#"<edge vertexkey="81"/>"#)
        .replace("</vertices>", r#"<vertex vertexkey="11"><edges><edge vertexkey="80"/></edges></vertex><vertex vertexkey="83"><edges><edge vertexkey="30"/></edges></vertex></vertices>"#);
    for (case, changed) in [
        (
            "competing owners",
            original.replace(r#"name="Row" outkey="11""#, r#"name="Row" outkey="12""#),
        ),
        (
            "missing key",
            original.replace(r#"<edge vertexkey="30" />"#, r#"<edge vertexkey="3000" />"#),
        ),
        (
            "group key",
            original.replace(r#"<vertex vertexkey="12">"#, r#"<vertex vertexkey="11">"#),
        ),
        ("computed key", computed),
        ("grouped key", grouped),
        (
            "invalid pin position",
            original.replace(r#"pos="0" key="30""#, r#"pos="1" key="30""#),
        ),
        (
            "foreign definition",
            original.replace(
                r#"name="distinct-values" library="core""#,
                r#"name="distinct-values" library="unknown""#,
            ),
        ),
        (
            "custom comparison",
            original.replace(
                r#"name="distinct-values" library="core""#,
                r#"name="distinct-values" comparator="numeric" library="core""#,
            ),
        ),
    ] {
        assert_ne!(original, changed, "{case}");
        std::fs::write(&path, changed).unwrap();
        for profile in [
            mfd::ImportProfile::default(),
            mfd::ImportProfile::Executable,
        ] {
            let result = mfd::import_with_profile(&path, &mfd::ImportOptions::default(), profile);
            match result {
                Err(mfd::MfdError::UnsupportedImport(reason)) => assert!(
                    reason.contains("physical filtered count"),
                    "{case}: {reason}"
                ),
                Err(other) => panic!("{case}: unexpected refusal: {other}"),
                Ok(_) => panic!("{case}: published an unsupported distinct count"),
            }
        }
    }
}

#[test]
fn filtered_distinct_counts_guard_missing_values_before_computed_predicates_in_each_frame() {
    let filtered = directory("filtered");
    let tmp = test_support::TempDir::new("physical-distinct-filtered-rows").unwrap();
    std::fs::copy(filtered.join("input.xsd"), tmp.path().join("input.xsd")).unwrap();
    std::fs::copy(
        directory("current-item").join("results.xsd"),
        tmp.path().join("results.xsd"),
    )
    .unwrap();
    let design = std::fs::read_to_string(filtered.join("probe.mfd")).unwrap()
        .replace(r#"<entry name="Total" inpkey="22" />"#, r#"<entry name="Total" inpkey="22"/><entry name="Row" inpkey="23"><entry name="Total" inpkey="24"/></entry>"#)
        .replace(r#"<edge vertexkey="22" />"#, r#"<edge vertexkey="22"/><edge vertexkey="24"/>"#)
        .replace(r#"<edge vertexkey="50" />"#, r#"<edge vertexkey="80"/>"#)
        .replace("</children>", r#"<component name="trim" library="core" kind="5"><sources><datapoint pos="0" key="80"/></sources><targets><datapoint pos="0" key="81"/></targets></component></children>"#)
        .replace("</vertices>", r#"<vertex vertexkey="81"><edges><edge vertexkey="50"/></edges></vertex><vertex vertexkey="11"><edges><edge vertexkey="23"/></edges></vertex></vertices>"#);
    let path = tmp.path().join("probe.mfd");
    std::fs::write(&path, design).unwrap();
    let input = "<Input><Batch><Row/><Row><Value> x </Value></Row><Row><Value>x</Value></Row><Row><Value>x</Value></Row></Batch><Batch><Row><Value>X</Value></Row></Batch></Input>";
    std::fs::write(tmp.path().join("input.xml"), input).unwrap();
    let project = saved_project(&path);
    let input = format_xml::from_str(input, &project.source).unwrap();
    let expected = format_xml::from_str(
        "<Results><Total>2</Total><Batch><Total>2</Total><Row><Total>0</Total></Row><Row><Total>1</Total></Row><Row><Total>1</Total></Row><Row><Total>1</Total></Row></Batch><Batch><Total>0</Total><Row><Total>0</Total></Row></Batch></Results>",
        &project.target,
    ).unwrap();
    assert_eq!(engine::run(&project, &input).unwrap(), expected);
}

#[test]
fn repeating_scalar_counts_reduce_all_values_in_the_current_row() {
    let dir = directory("current-item");
    let tmp = test_support::TempDir::new("physical-distinct-repeated-value").unwrap();
    for name in ["probe.mfd", "results.xsd"] {
        std::fs::copy(dir.join(name), tmp.path().join(name)).unwrap();
    }
    let schema = std::fs::read_to_string(dir.join("input.xsd")).unwrap();
    let repeated = schema.replace(
        r#"name="Value" minOccurs="0""#,
        r#"name="Value" minOccurs="0" maxOccurs="unbounded""#,
    );
    assert_ne!(schema, repeated);
    std::fs::write(tmp.path().join("input.xsd"), repeated).unwrap();
    let input = r#"<Input xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><Batch><Row><Value>a</Value><Value>a</Value><Value>b</Value><Value xsi:nil="true"/></Row><Row><Value>b</Value><Value>c</Value></Row></Batch><Batch><Row><Value>x</Value></Row></Batch></Input>"#;
    std::fs::write(tmp.path().join("input.xml"), input).unwrap();
    let project = saved_project(&tmp.path().join("probe.mfd"));
    let actual = engine::run(
        &project,
        &format_xml::from_str(input, &project.source).unwrap(),
    )
    .unwrap();
    let expected = format_xml::from_str("<Results><Total>4</Total><Batch><Total>3</Total><Row><Total>2</Total></Row><Row><Total>2</Total></Row></Batch><Batch><Total>1</Total><Row><Total>1</Total></Row></Batch></Results>", &project.target).unwrap();
    assert_eq!(actual, expected);
}

#[test]
fn distinct_count_export_refuses_before_writing_files() {
    let project = saved_project(&directory("control").join("probe.mfd"));
    let tmp = test_support::TempDir::new("physical-distinct-export").unwrap();
    let path = tmp.path().join("probe.mfd");
    for result in [
        mfd::preflight_export(&project, &path).map(|_| ()),
        mfd::export(&project, &path).map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(mfd::MfdError::Unsupported(reason)) if reason.contains("distinct text count"))
        );
    }
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
}
