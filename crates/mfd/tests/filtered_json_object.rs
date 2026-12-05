//! Self-authored X12 fixtures for filtered sources into non-repeating JSON objects.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use ir::{Instance, Value as IrValue};
use mapping::{IterationOutput, Node, SequenceWindow};
use serde_json::{Value, json};

struct Fixture(PathBuf);

impl Fixture {
    fn new(repeating: bool) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "ferrule_filtered_json_object_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        let data = |prefix: &str, count| {
            (1..=count)
                .map(|index| format!(r#"<Data name="{prefix}{index:02}" type="string"/>"#))
                .collect::<String>()
        };
        std::fs::write(
            path.join("Envelope.Config"),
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
            path.join("940.Config"),
            r#"<Config><Format standard="X12"/><Message><MessageType>940</MessageType>
            <Group name="Transaction">
            <Segment name="ST"><Data name="ST01" type="string"/><Data name="ST02" type="string"/><Condition path="ST01" value="940"/></Segment>
            <Group name="Party" minOccurs="0" maxOccurs="unbounded"><Segment name="N1"><Data name="N101" type="string"/><Data name="N102" type="string"/></Segment></Group>
            <Segment name="SE"><Data name="SE01" type="string"/><Data name="SE02" type="string"/></Segment>
            </Group></Message></Config>"#,
        )
        .unwrap();
        let object = json!({"type":"object", "properties":{
            "name":{"type":"string"}, "qualifier":{"type":"string"}
        }});
        let deliver_to = if repeating {
            json!({"type":"array", "items":object})
        } else {
            object
        };
        std::fs::write(
            path.join("target.schema.json"),
            json!({"type":"object", "properties":{
                "deliverTo":deliver_to, "status":{"type":"string"}
            }})
            .to_string(),
        )
        .unwrap();
        let object_entry = r#"<entry name="object" inpkey="40"><entry name="name" type="json-property"><entry name="string" inpkey="41"/></entry><entry name="qualifier" type="json-property"><entry name="string" inpkey="42"/></entry></entry>"#;
        let selection = if repeating {
            format!(
                r#"<entry name="array"><entry name="item" type="json-item">{object_entry}</entry></entry>"#
            )
        } else {
            object_entry.to_string()
        };
        std::fs::write(
            path.join("mapping.mfd"),
            format!(
                r#"<mapping version="26"><component name="map"><structure><children>
                <component name="source" library="text" kind="16"><data><root><entry name="document"><entry name="Envelope"><entry name="Group"><entry name="Message"><entry name="Party" outkey="10"><entry name="N1"><entry name="N101" outkey="11"/><entry name="N102" outkey="12"/></entry></entry></entry></entry></entry></entry></root><text type="edi" kind="EDIX12" config="940.Config" inputinstance="source.x12"/></data></component>
                <component name="target" library="json" kind="31"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object"><entry name="deliverTo" type="json-property">{selection}</entry><entry name="status" type="json-property"><entry name="string" inpkey="43"/></entry></entry></entry></entry></entry></root><json schema="target.schema.json" outputinstance="target.json"/></data></component>
                <component name="constant" library="core" kind="2"><targets><datapoint key="100"/></targets><data><constant value="ST" datatype="string"/></data></component>
                <component name="constant" library="core" kind="2"><targets><datapoint key="101"/></targets><data><constant value="KEPT" datatype="string"/></data></component>
                <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
                <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources><targets><datapoint pos="0" key="32"/><datapoint pos="1" key="33"/></targets></component>
                </children><connections>
                <edge from="10" to="30"/><edge from="11" to="20"/><edge from="100" to="21"/><edge from="22" to="31"/>
                <edge from="32" to="40"/><edge from="12" to="41"/><edge from="11" to="42"/><edge from="101" to="43"/>
                </connections></structure></component></mapping>"#
            ),
        )
        .unwrap();
        Self(path)
    }

    fn rewrite(&self, from: &str, to: &str) {
        let path = self.0.join("mapping.mfd");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "missing replacement: {from}");
        std::fs::write(path, text.replace(from, to)).unwrap();
    }

    fn import(&self) -> mfd::Imported {
        mfd::import(&self.0.join("mapping.mfd")).unwrap()
    }

    fn executable(&self) -> Result<mfd::ImportOutcome, mfd::MfdError> {
        mfd::import_with_profile(
            &self.0.join("mapping.mfd"),
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_result(project: &mapping::Project, segments: &str) -> Result<Instance, engine::EngineError> {
    assert!(
        engine::validate(project).is_empty(),
        "{:?}",
        engine::validate(project)
    );
    let count = segments.matches('~').count() + 2;
    let wire = format!(
        "ISA*00*          *00*          *ZZ*GENERIC-SENDER *ZZ*GENERIC-RECEIVE*261111*1200*^*00501*000000001*0*P*:~GS*OW*GENERIC*GENERIC*20261111*1200*1*X*005010~ST*940*0001~{segments}SE*{count}*0001~GE*1*1~IEA*1*000000001~"
    );
    let input = format_edi::x12::from_str(
        &wire,
        &project.source,
        project.source_options.lenient_segments,
    )
    .unwrap();
    engine::run(project, &input)
}

fn run(project: &mapping::Project, segments: &str) -> Instance {
    run_result(project, segments).unwrap()
}

fn json_output(project: &mapping::Project, output: &Instance) -> Value {
    serde_json::from_str(&format_json::to_string(&project.target, output).unwrap()).unwrap()
}

fn assert_refused(fixture: &Fixture, expected_fragment: &str) -> mfd::Imported {
    let imported = fixture.import();
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    assert!(
        imported.warnings[0].contains(expected_fragment),
        "expected `{expected_fragment}` in {:?}",
        imported.warnings
    );
    assert!(!mfd::assess_import(&imported).executable);
    match fixture.executable() {
        Err(mfd::MfdError::IncompatibleImport(report)) => {
            assert!(!report.executable);
            assert_eq!(report.issues.len(), 1, "{report:?}");
            assert_eq!(report.issues[0].kind, mfd::ImportIssueKind::ImportWarning);
            assert_eq!(report.issues[0].message, imported.warnings[0]);
        }
        Err(error) => panic!("unexpected refusal: {error}"),
        Ok(_) => panic!("unsupported filtered singular JSON object was unexpectedly executable"),
    }
    imported
}

#[test]
fn singular_filtered_object_omits_empty_matches_and_selects_first_match() {
    for branch in [32, 33] {
        let fixture = Fixture::new(false);
        fixture.rewrite(
            r#"<edge from="32" to="40"/>"#,
            &format!(r#"<edge from="{branch}" to="40"/>"#),
        );
        let imported = fixture.executable().unwrap().imported;
        assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
        let scope = &imported.project.root.children[0];
        assert!(scope.iterates());
        assert!(scope.filter.is_some());
        assert_eq!(scope.iteration_output, IterationOutput::MappedSequence);
        assert_eq!(scope.windows.len(), 1);
        let SequenceWindow::First { count } = scope.windows[0] else {
            panic!("expected SequenceWindow::First, got {:?}", scope.windows);
        };
        assert!(matches!(
            imported.project.graph.nodes.get(&count),
            Some(Node::Const {
                value: IrValue::Int(1),
            })
        ));
        for (segments, selected, rejected) in [
            (
                "N1*BT*BILL PARTY~N1*ST*SHIP PARTY~",
                json!({"deliverTo":{"name":"SHIP PARTY","qualifier":"ST"},"status":"KEPT"}),
                json!({"deliverTo":{"name":"BILL PARTY","qualifier":"BT"},"status":"KEPT"}),
            ),
            (
                "N1*BT*BILL PARTY~",
                json!({"status":"KEPT"}),
                json!({"deliverTo":{"name":"BILL PARTY","qualifier":"BT"},"status":"KEPT"}),
            ),
            (
                "N1*ST*SHIP FIRST~N1*ST*SHIP SECOND~",
                json!({"deliverTo":{"name":"SHIP FIRST","qualifier":"ST"},"status":"KEPT"}),
                json!({"status":"KEPT"}),
            ),
            ("", json!({"status":"KEPT"}), json!({"status":"KEPT"})),
        ] {
            let output = run(&imported.project, segments);
            let expected = if branch == 32 { selected } else { rejected };
            assert_eq!(json_output(&imported.project, &output), expected);
        }
    }
}

#[test]
fn array_control_retains_filter_branch_and_all_selected_objects_in_order() {
    for branch in [32, 33] {
        let fixture = Fixture::new(true);
        fixture.rewrite(
            r#"<edge from="32" to="40"/>"#,
            &format!(r#"<edge from="{branch}" to="40"/>"#),
        );
        let imported = fixture.executable().unwrap().imported;
        assert!(imported.warnings.is_empty());
        let scope = &imported.project.root.children[0];
        assert!(scope.iterates());
        assert!(scope.filter.is_some());
        assert_eq!(scope.iteration_output, IterationOutput::Repeated);
        for (segments, selected, rejected) in [
            (
                "N1*BT*BILL PARTY~N1*ST*SHIP PARTY~",
                json!([{"name":"SHIP PARTY","qualifier":"ST"}]),
                json!([{"name":"BILL PARTY","qualifier":"BT"}]),
            ),
            (
                "N1*BT*BILL PARTY~",
                json!([]),
                json!([{"name":"BILL PARTY","qualifier":"BT"}]),
            ),
            (
                "N1*ST*SHIP FIRST~N1*ST*SHIP SECOND~",
                json!([{"name":"SHIP FIRST","qualifier":"ST"},{"name":"SHIP SECOND","qualifier":"ST"}]),
                json!([]),
            ),
            ("", json!([]), json!([])),
        ] {
            let output = run(&imported.project, segments);
            let expected = if branch == 32 { selected } else { rejected };
            assert_eq!(
                json_output(&imported.project, &output),
                json!({"deliverTo":expected,"status":"KEPT"})
            );
        }
    }
}

#[test]
fn missing_or_non_boolean_predicate_cannot_restore_unfiltered_singular_children() {
    let missing = Fixture::new(false);
    missing.rewrite(r#"<edge from="22" to="31"/>"#, "");
    let imported = assert_refused(
        &missing,
        "filter feeding `deliverTo` has a missing or unsupported predicate; iteration skipped",
    );
    let output = run(&imported.project, "N1*BT*BILL PARTY~N1*ST*SHIP PARTY~");
    assert_eq!(
        json_output(&imported.project, &output),
        json!({"status":"KEPT"})
    );

    let non_bool = Fixture::new(false);
    non_bool.rewrite(
        r#"<edge from="22" to="31"/>"#,
        r#"<edge from="11" to="31"/>"#,
    );
    let imported = non_bool.executable().unwrap().imported;
    let error = run_result(&imported.project, "N1*BT*BILL PARTY~N1*ST*SHIP PARTY~").unwrap_err();
    assert!(
        matches!(error, engine::EngineError::NotABool { .. }),
        "expected NotABool, got {error:?}"
    );
}

#[test]
fn nested_filtered_objects_support_unwired_parent_same_feed_and_child_repetition() {
    let fixture = Fixture::new(false);
    std::fs::write(
        fixture.0.join("940.Config"),
        r#"<Config><Format standard="X12"/><Message><MessageType>940</MessageType>
        <Group name="Transaction">
        <Segment name="ST"><Data name="ST01" type="string"/><Data name="ST02" type="string"/><Condition path="ST01" value="940"/></Segment>
        <Group name="Party" minOccurs="0" maxOccurs="unbounded">
            <Segment name="N1"><Data name="N101" type="string"/><Data name="N102" type="string"/></Segment>
            <Segment name="N3" minOccurs="0" maxOccurs="unbounded"><Data name="N301" type="string"/><Data name="N302" type="string"/></Segment>
        </Group>
        <Segment name="SE"><Data name="SE01" type="string"/><Data name="SE02" type="string"/></Segment>
        </Group></Message></Config>"#,
    )
    .unwrap();
    std::fs::write(
        fixture.0.join("target.schema.json"),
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
                "nestedChild": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "primaryLine": {
                            "type": "object",
                            "properties": {
                                "street": {"type": "string"}
                            }
                        }
                    }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    // Covers three nested shapes in one self-authored MFD:
    // 1. shipTo (no inpkey) -> address (filtered non-repeating N1 inside Party)
    // 2. markFor (inpkey="55") -> address (inpkey="50" < 55, same filter feed)
    // 3. nestedChild (filtered Party) -> primaryLine (filtered child repeating N3)
    std::fs::write(
        fixture.0.join("mapping.mfd"),
        r#"<mapping version="26"><component name="map"><structure><children>
        <component name="source" library="text" kind="16"><data><root><entry name="document"><entry name="Envelope"><entry name="Group"><entry name="Message"><entry name="Party" outkey="10"><entry name="N1" outkey="13"><entry name="N101" outkey="11"/><entry name="N102" outkey="12"/></entry><entry name="N3" outkey="14"><entry name="N301" outkey="15"/><entry name="N302" outkey="16"/></entry></entry></entry></entry></entry></entry></root><text type="edi" kind="EDIX12" config="940.Config" inputinstance="source.x12"/></data></component>
        <component name="target" library="json" kind="31"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object">
            <entry name="shipTo" type="json-property"><entry name="object"><entry name="address" type="json-property"><entry name="object" inpkey="40"><entry name="name" type="json-property"><entry name="string" inpkey="41"/></entry><entry name="street" type="json-property"><entry name="string" inpkey="42"/></entry></entry></entry></entry></entry>
            <entry name="markFor" type="json-property"><entry name="object" inpkey="55"><entry name="address" type="json-property"><entry name="object" inpkey="50"><entry name="name" type="json-property"><entry name="string" inpkey="51"/></entry><entry name="street" type="json-property"><entry name="string" inpkey="52"/></entry></entry></entry></entry></entry>
            <entry name="nestedChild" type="json-property"><entry name="object" inpkey="60"><entry name="name" type="json-property"><entry name="string" inpkey="61"/></entry><entry name="primaryLine" type="json-property"><entry name="object" inpkey="62"><entry name="street" type="json-property"><entry name="string" inpkey="63"/></entry></entry></entry></entry></entry>
        </entry></entry></entry></entry></root><json schema="target.schema.json" outputinstance="target.json"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint key="100"/></targets><data><constant value="ST" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint key="101"/></targets><data><constant value="MF" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint key="102"/></targets><data><constant value="PRIMARY" datatype="string"/></data></component>
        <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
        <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources><targets><datapoint pos="0" key="32"/></targets></component>
        <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="23"/><datapoint pos="1" key="24"/></sources><targets><datapoint pos="0" key="25"/></targets></component>
        <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="33"/><datapoint pos="1" key="34"/></sources><targets><datapoint pos="0" key="35"/></targets></component>
        <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="26"/><datapoint pos="1" key="27"/></sources><targets><datapoint pos="0" key="28"/></targets></component>
        <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="36"/><datapoint pos="1" key="37"/></sources><targets><datapoint pos="0" key="38"/></targets></component>
        </children><connections>
        <edge from="13" to="30"/><edge from="11" to="20"/><edge from="100" to="21"/><edge from="22" to="31"/>
        <edge from="13" to="33"/><edge from="11" to="23"/><edge from="101" to="24"/><edge from="25" to="34"/>
        <edge from="14" to="36"/><edge from="16" to="26"/><edge from="102" to="27"/><edge from="28" to="37"/>
        <edge from="32" to="40"/><edge from="12" to="41"/><edge from="15" to="42"/>
        <edge from="35" to="55"/><edge from="35" to="50"/><edge from="12" to="51"/><edge from="15" to="52"/>
        <edge from="32" to="60"/><edge from="12" to="61"/><edge from="38" to="62"/><edge from="15" to="63"/>
        </connections></structure></component></mapping>"#,
    )
    .unwrap();
    let imported = fixture.executable().unwrap().imported;
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);

    // No matches at all: shipTo remains {} (unwired parent), markFor and nestedChild omitted.
    let output = run(&imported.project, "N1*BT*BILL PARTY~N3*100 BILL WAY~");
    assert_eq!(
        json_output(&imported.project, &output),
        json!({"shipTo":{}})
    );

    // Multiple matches for both ST and MF, and multiple N3 lines under the first ST party.
    let output = run(
        &imported.project,
        "N1*ST*SHIP ONE~N3*10 ALT RD*ALT~N3*20 MAIN ST*PRIMARY~N3*30 SECOND ST*PRIMARY~N1*ST*SHIP TWO~N3*99 IGNORE~N1*MF*MARK ONE~N3*40 DOCK LN~N1*MF*MARK TWO~N3*50 EXTRA~",
    );
    assert_eq!(
        json_output(&imported.project, &output),
        json!({
            "shipTo": {"address": {"name": "SHIP ONE", "street": "10 ALT RD"}},
            "markFor": {"address": {"name": "MARK ONE", "street": "40 DOCK LN"}},
            "nestedChild": {"name": "SHIP ONE", "primaryLine": {"street": "20 MAIN ST"}}
        })
    );

    // ST matches, but no N3 matches PRIMARY: nestedChild stays present with primaryLine omitted.
    let output = run(&imported.project, "N1*ST*SHIP ONLY~N3*10 ALT RD*ALT~");
    assert_eq!(
        json_output(&imported.project, &output),
        json!({
            "shipTo": {"address": {"name": "SHIP ONLY", "street": "10 ALT RD"}},
            "nestedChild": {"name": "SHIP ONLY"}
        })
    );
}

#[test]
fn filtered_root_and_conflicting_nested_same_source_filter_stay_refused() {
    // 1. Filtered source directly into root JSON object stays refused.
    let root_fixture = Fixture::new(false);
    std::fs::write(
        root_fixture.0.join("target.schema.json"),
        json!({"type":"object","properties":{"name":{"type":"string"}}}).to_string(),
    )
    .unwrap();
    std::fs::write(
        root_fixture.0.join("mapping.mfd"),
        r#"<mapping version="26"><component name="map"><structure><children>
        <component name="source" library="text" kind="16"><data><root><entry name="document"><entry name="Envelope"><entry name="Group"><entry name="Message"><entry name="Party" outkey="10"><entry name="N1"><entry name="N101" outkey="11"/><entry name="N102" outkey="12"/></entry></entry></entry></entry></entry></entry></root><text type="edi" kind="EDIX12" config="940.Config" inputinstance="source.x12"/></data></component>
        <component name="target" library="json" kind="31"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" inpkey="40"><entry name="name" type="json-property"><entry name="string" inpkey="41"/></entry></entry></entry></entry></entry></root><json schema="target.schema.json" outputinstance="target.json"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint key="100"/></targets><data><constant value="ST" datatype="string"/></data></component>
        <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
        <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources><targets><datapoint pos="0" key="32"/></targets></component>
        </children><connections>
        <edge from="10" to="30"/><edge from="11" to="20"/><edge from="100" to="21"/><edge from="22" to="31"/>
        <edge from="32" to="40"/><edge from="12" to="41"/>
        </connections></structure></component></mapping>"#,
    )
    .unwrap();
    let imported = assert_refused(
        &root_fixture,
        "filtered source into non-repeating JSON object `<root>` is unsupported",
    );
    assert!(imported.project.root.bindings.is_empty());

    // 2. Child non-repeating JSON object with a DIFFERENT filter on the same source collection stays refused.
    let conflict = Fixture::new(false);
    std::fs::write(
        conflict.0.join("target.schema.json"),
        json!({
            "type": "object",
            "properties": {
                "outer": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "inner": {
                            "type": "object",
                            "properties": {"otherName": {"type": "string"}}
                        }
                    }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        conflict.0.join("mapping.mfd"),
        r#"<mapping version="26"><component name="map"><structure><children>
        <component name="source" library="text" kind="16"><data><root><entry name="document"><entry name="Envelope"><entry name="Group"><entry name="Message"><entry name="Party" outkey="10"><entry name="N1"><entry name="N101" outkey="11"/><entry name="N102" outkey="12"/></entry></entry></entry></entry></entry></entry></root><text type="edi" kind="EDIX12" config="940.Config" inputinstance="source.x12"/></data></component>
        <component name="target" library="json" kind="31"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object"><entry name="outer" type="json-property"><entry name="object" inpkey="40"><entry name="name" type="json-property"><entry name="string" inpkey="41"/></entry><entry name="inner" type="json-property"><entry name="object" inpkey="42"><entry name="otherName" type="json-property"><entry name="string" inpkey="43"/></entry></entry></entry></entry></entry></entry></entry></entry></entry></root><json schema="target.schema.json" outputinstance="target.json"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint key="100"/></targets><data><constant value="ST" datatype="string"/></data></component>
        <component name="constant" library="core" kind="2"><targets><datapoint key="101"/></targets><data><constant value="BT" datatype="string"/></data></component>
        <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="20"/><datapoint pos="1" key="21"/></sources><targets><datapoint pos="0" key="22"/></targets></component>
        <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="30"/><datapoint pos="1" key="31"/></sources><targets><datapoint pos="0" key="32"/></targets></component>
        <component name="equal" library="core" kind="5"><sources><datapoint pos="0" key="23"/><datapoint pos="1" key="24"/></sources><targets><datapoint pos="0" key="25"/></targets></component>
        <component name="filter" library="core" kind="3"><sources><datapoint pos="0" key="33"/><datapoint pos="1" key="34"/></sources><targets><datapoint pos="0" key="35"/></targets></component>
        </children><connections>
        <edge from="10" to="30"/><edge from="11" to="20"/><edge from="100" to="21"/><edge from="22" to="31"/>
        <edge from="10" to="33"/><edge from="11" to="23"/><edge from="101" to="24"/><edge from="25" to="34"/>
        <edge from="32" to="40"/><edge from="12" to="41"/>
        <edge from="35" to="42"/><edge from="12" to="43"/>
        </connections></structure></component></mapping>"#,
    )
    .unwrap();
    let imported = assert_refused(
        &conflict,
        "filtered source into non-repeating JSON object `outer/inner` is unsupported: filtered source does not descend from the enclosing iteration context",
    );
    let output = run(&imported.project, "N1*BT*BILL PARTY~N1*ST*SHIP PARTY~");
    assert_eq!(
        json_output(&imported.project, &output),
        json!({"outer":{"name":"SHIP PARTY"}})
    );
}
