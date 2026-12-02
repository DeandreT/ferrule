use std::fmt::Write;
use std::path::{Path, PathBuf};

use mapping::{Node, OwnedSourceField, OwnedSourceRef, Project, ScopeIteration, SourceOwner};
use serde_json::{Value, json};

const DESIGN: &str = include_str!("fixtures/json-variable-current-item/mapping.mfd");
const SOURCE: &str = include_str!("fixtures/json-variable-current-item/source.schema.json");
const VIEW: &str = include_str!("fixtures/json-variable-current-item/view.schema.json");
const REPORT: &str = include_str!("fixtures/json-variable-current-item/report.schema.json");

fn strict(path: &Path) -> Result<mfd::Imported, mfd::MfdError> {
    mfd::import_with_profile(
        path,
        &mfd::ImportOptions::default(),
        mfd::ImportProfile::Executable,
    )
    .map(|outcome| outcome.imported)
}

#[test]
fn terminal_item_keeps_order_and_each_parent_frame() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/json-variable-current-item/mapping.mfd");
    let imported = strict(&path).unwrap();
    assert!(imported.warnings.is_empty(), "{:?}", imported.warnings);
    let project = imported.project;
    assert!(engine::validate(&project).is_empty());

    let [reports] = project.root.children.as_slice() else {
        panic!("expected one outer scope");
    };
    assert_eq!(reports.target_field, "Reports");
    assert_eq!(reports.iteration, owned_iteration(&["Boards"]));
    let parents = reports
        .children
        .iter()
        .find(|scope| scope.target_field == "Results")
        .unwrap();
    let foreign = reports
        .children
        .iter()
        .find(|scope| scope.target_field == "Foreign")
        .unwrap();
    assert_eq!(
        parents.iteration,
        owned_iteration(&["Boards", "Table", "Batches"])
    );
    assert_eq!(
        foreign.iteration,
        ScopeIteration::Source(vec!["Table".into(), "Other".into()])
    );
    let [rows] = parents.children.as_slice() else {
        panic!("expected one item scope");
    };
    assert_eq!(rows.target_field, "Items");
    let frame = ["Boards", "Table", "Batches", "Rows"];
    assert_eq!(rows.iteration, owned_iteration(&frame));
    let [text] = rows.bindings.as_slice() else {
        panic!("expected one item binding");
    };
    assert_eq!(text.target_field, "Text");
    let Node::OwnedSourceField(OwnedSourceField {
        source,
        frame: Some(item_frame),
    }) = &project.graph.nodes[&text.node]
    else {
        panic!("expected an owned item field");
    };
    assert_eq!(
        *source,
        owned_path(&["Boards", "Table", "Batches", "Rows", "Value"])
    );
    assert_eq!(*item_frame, frame.map(str::to_owned).to_vec());

    for (input, expected) in [
        (
            json!({"Boards":[{"Table":{
                "Batches":[
                    {"Name":"P2","Rows":[{"Value":"z"},{"Value":"a"}]},
                    {"Name":"P0","Rows":[]},
                    {"Name":"P1","Rows":[{"Value":"m"}]}
                ],
                "Other":[{"Name":"D","Rows":[{"Value":"foreign"}]}]
            }}]}),
            json!({"Reports":[{
                "Results":[
                    {"Label":"P2","Items":[{"Text":"z"},{"Text":"a"}]},
                    {"Label":"P0","Items":[]},
                    {"Label":"P1","Items":[{"Text":"m"}]}
                ],
                "Foreign":[{"Label":"D","Items":[{"Text":"foreign"}]}]
            }]}),
        ),
        (json!({"Boards":[]}), json!({"Reports":[]})),
    ] {
        assert_eq!(run(&project, input), expected);
    }
    let null_item = json!({"Boards":[{"Table":{"Batches":[{"Rows":[null]}],"Other":[]}}]});
    assert!(format_json::from_str(&null_item.to_string(), &project.source).is_err());
}

fn owned_path(path: &[&str]) -> OwnedSourceRef {
    OwnedSourceRef {
        owner: SourceOwner::Primary,
        path: path.iter().map(|name| (*name).to_owned()).collect(),
    }
}

fn owned_iteration(path: &[&str]) -> ScopeIteration {
    ScopeIteration::OwnedSource {
        source: owned_path(path),
        output_path: None,
    }
}

fn run(project: &Project, input: Value) -> Value {
    let source = format_json::from_str(&input.to_string(), &project.source).unwrap();
    let value = engine::run(project, &source).unwrap();
    serde_json::from_str(&format_json::to_string(&project.target, &value).unwrap()).unwrap()
}

fn write_variant(design: &str, source: &str, view: &str) -> (test_support::TempDir, PathBuf) {
    let dir = test_support::TempDir::new("terminal-item").unwrap();
    dir.write("source.schema.json", source).unwrap();
    dir.write("view.schema.json", view).unwrap();
    dir.write("report.schema.json", REPORT).unwrap();
    let path = dir.write("mapping.mfd", design).unwrap();
    (dir, path)
}

fn import_variant(design: &str, source: &str, view: &str) -> Result<mfd::Imported, mfd::MfdError> {
    let (_dir, path) = write_variant(design, source, view);
    strict(&path)
}

const PROOF: &str =
    "terminal item requires an explicit item-object feed and matching JSON target frames";
const CONTAINER: &str = "terminal item requires exactly one canonical connection container";
const DECLARATION: &str = "terminal item has a noncanonical saved connection declaration";
const DIRECTION: &str =
    "terminal item connections require one saved output pin and one saved input pin";
const FEEDS: &str =
    "terminal item saved connections must match the imported feeds without duplicates";
const LOWERING: &str =
    "terminal item lowering did not preserve the proved source frames and target bindings";

/// Every pending terminal item reports the one reason its unit proof failed.
fn skipped(reason: &str) -> String {
    format!("selected root is an array; {reason}; skipped")
}

fn assert_refused(design: &str, source: &str, view: &str, diagnostic: &str) {
    let error = import_variant(design, source, view)
        .err()
        .expect("unsupported item view was admitted");
    assert!(
        matches!(error, mfd::MfdError::IncompatibleImport(_)),
        "{error}"
    );
    assert!(error.to_string().contains(diagnostic), "{error}");
}

#[test]
fn terminal_item_skips_missing_arrays_null_arrays_and_null_items_at_both_hops() {
    let mut source: Value = serde_json::from_str(SOURCE).unwrap();
    let mut batches = source["$defs"]["Batches"].clone();
    batches["type"] = json!(["array", "null"]);
    batches["items"]["type"] = json!(["object", "null"]);
    let batch_item = &mut batches["items"];
    batch_item["required"] = json!([]);
    let rows = &mut batch_item["properties"]["Rows"];
    rows["type"] = json!(["array", "null"]);
    rows["items"]["type"] = json!(["object", "null"]);
    let source_table = source
        .pointer_mut("/properties/Boards/items/properties/Table")
        .unwrap();
    source_table["required"] = json!(["Other"]);
    source_table["properties"]["Batches"] = batches.clone();
    let mut view: Value = serde_json::from_str(VIEW).unwrap();
    view["properties"]["Batches"] = batches;

    let project = import_variant(DESIGN, &source.to_string(), &view.to_string())
        .unwrap()
        .project;
    let batches = project
        .source
        .child("Boards")
        .unwrap()
        .child("Table")
        .unwrap()
        .child("Batches")
        .unwrap();
    for collection in [batches, batches.child("Rows").unwrap()] {
        assert_eq!(
            collection.effective_json_nullability().unwrap(),
            ir::JsonNullability::Array {
                container_null: true,
                item_null: true
            }
        );
    }

    assert_eq!(
        run(
            &project,
            json!({"Boards":[
                {"Table":{"Batches":[
                    {"Name":"P2","Rows":[{"Value":"z"},null,{},{"Value":"a"}]},
                    null,
                    {"Name":"P0","Rows":[]},
                    {"Name":"PN","Rows":null},
                    {"Name":"PM"},
                    {"Name":"P1","Rows":[{"Value":"m"}]}
                ],"Other":[{"Name":"D","Rows":[{"Value":"foreign"}]}]}},
                {"Table":{"Batches":null,"Other":[{"Name":"E","Rows":[{"Value":"second board"}]}]}},
                {"Table":{"Other":[]}},
                {"Table":{"Batches":[],"Other":[]}}
            ]})
        ),
        json!({"Reports":[
            {"Results":[
                {"Label":"P2","Items":[{"Text":"z"},{},{"Text":"a"}]},
                {"Label":"P0","Items":[]},
                {"Label":"PN","Items":[]},
                {"Label":"PM","Items":[]},
                {"Label":"P1","Items":[{"Text":"m"}]}
            ],"Foreign":[{"Label":"D","Items":[{"Text":"foreign"}]}]},
            {"Results":[],"Foreign":[{"Label":"E","Items":[{"Text":"second board"}]}]},
            {"Results":[],"Foreign":[]},
            {"Results":[],"Foreign":[]}
        ]})
    );
}

#[test]
fn terminal_item_refuses_collection_missing_and_cross_wired_owners() {
    // Move the very same key onto the array wrapper. The graph and
    // normalized path are unchanged, and both wrappers are array frames.
    let collection = DESIGN.replace(
        r#"<entry name="Rows" type="json-property"><entry name="array">
                <entry name="item" type="json-item"><entry name="object" outkey="13"/>"#,
        r#"<entry name="Rows" type="json-property"><entry name="array" outkey="13">
                <entry name="item" type="json-item"><entry name="object"/>"#,
    );
    assert_ne!(collection, DESIGN);
    assert_refused(&collection, SOURCE, VIEW, &skipped(PROOF));

    let row_feed = r#"<vertex vertexkey="13"><edges><edge vertexkey="20"/></edges></vertex>"#;
    let text_feed = r#"<vertex vertexkey="22"><edges><edge vertexkey="33"/></edges></vertex>"#;
    for (edits, reason) in [
        (vec![(r#"<edge vertexkey="20"/>"#, "")], PROOF),
        // Same item shape, loop driven by a sibling's rows.
        (
            vec![
                (row_feed, ""),
                (
                    r#"<edge vertexkey="36"/>"#,
                    r#"<edge vertexkey="36"/><edge vertexkey="20"/>"#,
                ),
            ],
            PROOF,
        ),
        // Keep the loop; bind its scalar to an independently framed sibling.
        (
            vec![
                (text_feed, ""),
                (
                    r#"<edge vertexkey="37"/>"#,
                    r#"<edge vertexkey="37"/><edge vertexkey="33"/>"#,
                ),
            ],
            PROOF,
        ),
        // A second producer vertex for one saved output is not one wire.
        (vec![(r#"vertexkey="13""#, r#"vertexkey="16""#)], FEEDS),
        // An alternate structural producer for the same saved input is ambiguous.
        (
            vec![(
                r#"<edge vertexkey="30"/>"#,
                r#"<edge vertexkey="30"/><edge vertexkey="20"/>"#,
            )],
            FEEDS,
        ),
        // An unused declaration must not shadow the physical item key.
        (
            vec![(r#"inpkey="7" outkey="8""#, r#"inpkey="7" outkey="13""#)],
            DIRECTION,
        ),
        // Distinct raw property chains still alias the same normalized path.
        (
            vec![(
                r#"<entry name="Table" type="json-property"><entry name="object" outkey="6"/></entry>"#,
                r#"<entry name="Table" type="json-property"><entry name="object" outkey="6"/></entry><entry name="Table" type="json-property"><entry name="object" outkey="60"/></entry>"#,
            )],
            PROOF,
        ),
        // A second spelling of the item wire is a mixed connection layout.
        (
            vec![(
                "</graph>",
                r#"</graph><connections><edge from="13" to="20"><data type="2"/></edge></connections>"#,
            )],
            CONTAINER,
        ),
        // Saved graph containers admit no unknown metadata.
        (
            vec![("<graph><vertices>", r#"<graph><vertices note="1">"#)],
            DECLARATION,
        ),
    ] {
        let design = edits
            .into_iter()
            .fold(DESIGN.to_owned(), |design, (from, to)| {
                assert!(design.contains(from), "{from}");
                design.replace(from, to)
            });
        assert_refused(&design, SOURCE, VIEW, &skipped(reason));
    }
}

#[test]
fn terminal_item_refuses_schema_mismatch_cardinality_and_controls() {
    let mut view: Value = serde_json::from_str(VIEW).unwrap();
    let path = "/properties/Batches/items/properties/Rows";
    view.pointer_mut(path).unwrap()["maxItems"] = json!(2);
    assert_refused(DESIGN, SOURCE, &view.to_string(), "array assertions");
    view.pointer_mut(path)
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("maxItems");
    view.pointer_mut(path).unwrap()["items"]["type"] = json!(["object", "null"]);
    assert_refused(DESIGN, SOURCE, &view.to_string(), &skipped(PROOF));
    let mut optional: Value = serde_json::from_str(SOURCE).unwrap();
    optional["properties"]["Boards"]["items"]["required"] = json!([]);
    assert_refused(DESIGN, &optional.to_string(), VIEW, &skipped(PROOF));
    let controlled = DESIGN.replace(
        "<root><entry name=\"document\"><entry name=\"object\" inpkey=\"20\"",
        "<root><entry name=\"parent-context\" inpkey=\"90\"/><entry name=\"document\"><entry name=\"object\" inpkey=\"20\"",
    );
    assert_ne!(controlled, DESIGN);
    assert_refused(&controlled, SOURCE, VIEW, "separate scope contract");
}

#[test]
fn terminal_item_qualifies_one_saved_direct_layout_and_keeps_best_effort() {
    let doc = roxmltree::Document::parse(DESIGN).unwrap();
    let raw_graph = doc
        .descendants()
        .find(|node| node.has_tag_name("graph"))
        .unwrap();
    let mut connections = String::from("<connections>");
    for edge in raw_graph
        .descendants()
        .filter(|node| node.has_tag_name("edge"))
    {
        let vertex = edge.parent().unwrap().parent().unwrap();
        let source = vertex.attribute("vertexkey").unwrap();
        let target = edge.attribute("vertexkey").unwrap();
        write!(connections, r#"<edge from="{source}" to="{target}"/>"#).unwrap();
    }
    connections.push_str("</connections>");
    let legacy = DESIGN.replace(&DESIGN[raw_graph.range()], &connections);
    let modern = import_variant(DESIGN, SOURCE, VIEW).unwrap().project;
    for design in [
        legacy,
        DESIGN
            .replace(&DESIGN[raw_graph.range()], "")
            .replace("</structure>", &format!("</structure>{connections}")),
    ] {
        let project = import_variant(&design, SOURCE, VIEW).unwrap().project;
        assert_eq!(project.root, modern.root);
    }

    // The graph's direct edge and a second spelling are not one saved layout.
    let mixed = DESIGN.replace(
        "</graph>",
        "</graph><connections><edge from=\"13\" to=\"20\"/></connections>",
    );
    let reason = CONTAINER;
    assert_refused(&mixed, SOURCE, VIEW, &skipped(reason));
    let (_dir, path) = write_variant(&mixed, SOURCE, VIEW);
    let repaired = mfd::import(&path).unwrap();
    assert!(
        repaired
            .warnings
            .iter()
            .any(|warning| warning.contains(reason))
    );
    let [reports] = repaired.project.root.children.as_slice() else {
        panic!("expected the independently wired outer scope");
    };
    assert_eq!(
        reports.iteration,
        ScopeIteration::Source(vec!["Boards".into()])
    );
    assert!(
        reports
            .children
            .iter()
            .any(|scope| scope.target_field == "Foreign")
    );
}

#[test]
fn terminal_item_preserves_a_named_sibling_and_an_independent_copy_all() {
    let design = DESIGN
        .replace(
            r#"<entry name="object" outkey="6"/>"#,
            r#"<entry name="object" outkey="6"><entry name="Summary" type="json-property"><entry name="object" outkey="50"/></entry></entry>"#,
        )
        .replace(
            r#"<entry name="Foreign" type="json-property">"#,
            r#"<entry name="Copied" type="json-property"><entry name="object" inpkey="51"/></entry><entry name="Foreign" type="json-property">"#,
        )
        .replace(
            "<graph><vertices>",
            r#"<graph><edges>
              <edge edgekey="90"><data><dataconnection name="independent sibling"/></data></edge>
              <edge edgekey="91"><data><dataconnection type="2"/></data></edge>
            </edges><vertices>"#,
        )
        .replace(r#"<edge vertexkey="34"/>"#, r#"<edge vertexkey="34" edgekey="90"/>"#)
        .replace(
            "</vertices>",
            r#"<vertex vertexkey="50"><edges><edge vertexkey="51" edgekey="91"/></edges></vertex></vertices>"#,
        );
    let summary = json!({
        "type":"object", "properties":{"Code":{"type":"string"}}, "additionalProperties":false
    });
    let mut source: Value = serde_json::from_str(SOURCE).unwrap();
    source
        .pointer_mut("/properties/Boards/items/properties/Table/properties")
        .unwrap()["Summary"] = summary.clone();
    let mut report: Value = serde_json::from_str(REPORT).unwrap();
    report
        .pointer_mut("/properties/Reports/items/properties")
        .unwrap()["Copied"] = summary;
    let (dir, path) = write_variant(&design, &source.to_string(), VIEW);
    dir.write("report.schema.json", report.to_string()).unwrap();
    let project = strict(&path).unwrap().project;
    assert_eq!(
        run(
            &project,
            json!({"Boards":[{"Table":{
                "Batches":[{"Name":"P","Rows":[{"Value":"z"},{"Value":"a"}]}],
                "Other":[{"Name":"D","Rows":[{"Value":"foreign"}]}],
                "Summary":{"Code":"kept"}
            }}]})
        ),
        json!({"Reports":[{
            "Results":[{"Label":"P","Items":[{"Text":"z"},{"Text":"a"}]}],
            "Foreign":[{"Label":"D","Items":[{"Text":"foreign"}]}],
            "Copied":{"Code":"kept"}
        }]})
    );
}

#[test]
fn terminal_item_checks_connection_mode_on_each_proof_dependency() {
    let base = DESIGN.replace(
        "<graph><vertices>",
        r#"<graph><edges><edge edgekey="90"><data><dataconnection type="2"/></data></edge></edges><vertices>"#,
    );
    // The upstream descendant, both terminal inputs, the enclosing loop, and
    // the direct target loops and bindings each require a direct connection.
    for input in [7, 18, 20, 40, 30, 32, 31, 33] {
        let design = base.replace(
            &format!(r#"<edge vertexkey="{input}"/>"#),
            &format!(r#"<edge vertexkey="{input}" edgekey="90"/>"#),
        );
        assert_ne!(design, base);
        assert_refused(
            &design,
            SOURCE,
            VIEW,
            "terminal item proof wire uses Copy-All",
        );
    }
}

#[test]
fn terminal_item_refuses_item_types_outside_one_declared_object() {
    let rows = "/properties/Batches/items/properties/Rows";
    let object = json!({
        "type":"object", "properties":{"Value":{"type":"string"}}, "additionalProperties":false
    });
    let other = json!({
        "type":"object", "properties":{"Code":{"type":"string"}}, "additionalProperties":false
    });
    // A nested array wrapper, a tuple frame and item alternatives each leave
    // the saved item role without one structural view, so selection refuses
    // them before an item view exists.
    let expected = "JSON variable `row_view` has an unsupported root selection: selection has an unsupported structural view; skipped";
    let mut mismatches = Vec::new();
    for collection in [
        json!({"type":"array", "items":{"type":"array", "items":object}}),
        json!({"type":"array", "prefixItems":[other], "items":object}),
        json!({"type":"array", "items":{"oneOf":[object, other]}}),
    ] {
        let mut view: Value = serde_json::from_str(VIEW).unwrap();
        *view.pointer_mut(rows).unwrap() = collection.clone();
        match import_variant(DESIGN, SOURCE, &view.to_string()) {
            Err(error @ mfd::MfdError::IncompatibleImport(_))
                if error.to_string().contains(expected) => {}
            other => mismatches.push(format!("{collection}: {:?}", other.err())),
        }
    }
    assert!(mismatches.is_empty(), "{mismatches:#?}");
}

#[test]
fn terminal_item_requires_its_declared_schema() {
    let unresolved = DESIGN.replace(
        r#"<json schema="view.schema.json"/>"#,
        r#"<json schema="view.schema.json" ferrule-unresolved-json-schema="original.schema.json"/>"#,
    );
    assert_ne!(unresolved, DESIGN);
    assert_refused(
        &unresolved,
        SOURCE,
        VIEW,
        &skipped("a terminal item requires its declared JSON Schema"),
    );
}

#[test]
fn terminal_item_requires_ordinary_json_endpoints() {
    // JSON Lines changes the physical document on either side of the proof.
    for (from, to) in [
        (
            r#"<json schema="source.schema.json" inputinstance="input.json"/>"#,
            r#"<json schema="source.schema.json" inputinstance="input.json" jsonlines="1"/>"#,
        ),
        (
            r#"<json schema="report.schema.json" outputinstance="output.json"/>"#,
            r#"<json schema="report.schema.json" outputinstance="output.json" jsonlines="1"/>"#,
        ),
    ] {
        let design = DESIGN.replace(from, to);
        assert_ne!(design, DESIGN);
        assert_refused(&design, SOURCE, VIEW, &skipped(PROOF));
    }
}

#[test]
fn terminal_item_skips_all_items_when_lowering_moves_the_proved_target() {
    // The proof binds the report, but ordinary lowering selects another
    // default output, so the proved frames cannot be applied to it.
    let design = DESIGN
        .replace(r#"<properties XSLTDefaultOutput="1"/>"#, "")
        .replace(
            "</children>",
            r#"<component name="decoy" library="json" kind="31"><properties XSLTDefaultOutput="1"/><data><root><entry name="FileInstance"><entry name="document"><entry name="root"><entry name="object" inpkey="70"/></entry></entry></entry></root><json schema="report.schema.json" outputinstance="decoy.json"/></data></component></children>"#,
        );
    assert_ne!(design, DESIGN);
    assert_refused(&design, SOURCE, VIEW, &skipped(LOWERING));
    let (_dir, path) = write_variant(&design, SOURCE, VIEW);
    let imported = mfd::import(&path).unwrap();
    for name in ["batch_view", "row_view"] {
        let expected = format!(
            "JSON variable `{name}` has an unsupported root selection: {}",
            skipped(LOWERING)
        );
        assert!(
            imported.warnings.contains(&expected),
            "{:?}",
            imported.warnings
        );
    }
}
