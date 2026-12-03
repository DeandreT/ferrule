use super::validate;
use ir::{ScalarType, SchemaKind, SchemaNode, Value};
use mapping::{
    Binding, DynamicBinding, DynamicSourcePath, Graph, NamedSource, Node, PdfCapture, PdfCommand,
    PdfLayout, PdfPageSelection, PdfRegion, Project, Scope, ScopeConstruction, SequenceExpr,
    SequenceWindow, WsdlMessageOptions, XbrlBoundaryOptions, XlsxRow, XlsxWorksheetSetLayout,
};
use std::num::NonZeroU32;

fn native_idoc_fixture() -> (mapping::IdocNativeConfig, SchemaNode, mapping::IdocLayout) {
    let field = mapping::IdocNativeField::new(
        "name",
        "Name",
        mapping::IdocNativeFieldType::Character,
        NonZeroU32::new(4).unwrap(),
        NonZeroU32::new(1).unwrap(),
        NonZeroU32::new(12).unwrap(),
        NonZeroU32::new(15).unwrap(),
        Vec::new(),
    )
    .unwrap();
    let segment = mapping::IdocNativeSegment::new(
        "HEADER0001",
        "E1HEADER",
        false,
        NonZeroU32::new(1).unwrap(),
        mapping::IdocNativeStatus::Mandatory,
        1,
        1,
        vec![field],
    )
    .unwrap();
    let descriptor =
        mapping::IdocNativeConfig::new("ORDERS01", vec![mapping::IdocNativeNode::Segment(segment)])
            .unwrap();
    let (schema, layout) = descriptor.project().unwrap();
    (descriptor, schema, layout)
}

fn native_idoc_options(
    descriptor: mapping::IdocNativeConfig,
    layout: mapping::IdocLayout,
) -> mapping::FormatOptions {
    mapping::FormatOptions {
        edi_kind: Some(mapping::EdiBoundaryKind::Idoc),
        idoc: Some(layout),
        idoc_native_config: Some(descriptor),
        ..mapping::FormatOptions::default()
    }
}

pub(super) fn valid_project() -> Project {
    let mut graph = Graph::default();
    graph.nodes.insert(
        0,
        Node::SourceField {
            frame: None,
            path: vec!["name".into()],
        },
    );
    Project {
        execution_contract: None,
        source: SchemaNode::group("row", vec![SchemaNode::scalar("name", ScalarType::String)]),
        target: SchemaNode::group("row", vec![SchemaNode::scalar("name", ScalarType::String)]),
        source_path: None,
        target_path: None,
        source_options: Default::default(),
        target_options: Default::default(),
        extra_sources: Vec::new(),
        extra_targets: Vec::new(),
        failure_rules: Vec::new(),
        user_functions: Default::default(),
        graph,
        root: Scope {
            iteration: mapping::ScopeIteration::Source(Vec::new()),
            bindings: vec![Binding {
                target_field: "name".into(),
                node: 0,
            }],
            ..Scope::default()
        },
    }
}

fn target_name(project: &mut Project) -> &mut SchemaNode {
    let SchemaKind::Group { children, .. } = &mut project.target.kind else {
        panic!("test target must be a group");
    };
    let Some(target) = children.iter_mut().find(|child| child.name == "name") else {
        panic!("test target field must exist");
    };
    target
}

#[test]
fn accepts_a_valid_project_and_relative_source_paths() {
    let mut project = valid_project();
    project.extra_sources.push(NamedSource {
        name: "reference".into(),
        path: "reference.json".into(),
        schema: SchemaNode::group(
            "records",
            vec![SchemaNode::scalar("code", ScalarType::String)],
        ),
        options: Default::default(),
        dynamic_path: None,
    });
    project.graph.nodes.insert(
        1,
        Node::SourceField {
            frame: None,
            path: vec!["reference".into(), "code".into()],
        },
    );

    assert!(validate(&project).is_empty());
}

#[test]
fn json5_documents_reject_lines_and_other_format_options() {
    let mut project = valid_project();
    project.source_options.json_document = true;
    project.source_options.json5 = true;
    assert!(validate(&project).is_empty());

    project.source_options.json_lines = true;
    project.target_options.json5 = true;
    project.target_options.xml_document = true;
    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "source format options"
            && issue.message.contains("cannot be combined with JSON Lines")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "target format options"
            && issue.message.contains("another format's options")
    }));
}

#[test]
fn validates_flat_xlsx_header_and_update_options_before_execution() {
    let mut project = valid_project();
    project.source_options.xlsx_update_existing = true;
    project.target_options.xlsx_headers = vec!["first".into(), "extra".into()];
    project.target_options.xlsx_rows = vec![1];

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "source format options"
            && issue.message.contains("valid only for mapping targets")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "target format options"
            && issue.message.contains("only with a flat XLSX table")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "target format options"
            && issue
                .message
                .contains("2 value(s) for 1 flat schema field(s)")
    }));
}

#[test]
fn update_existing_accepts_hierarchical_targets_and_refuses_other_retained_layouts() {
    let row = XlsxRow::new(1).unwrap();
    let mut project = valid_project();
    project.target_options.xlsx_update_existing = true;
    project.target_options.xlsx_hierarchical = Some(mapping::XlsxHierarchicalLayout {
        worksheets_path: vec!["Sheets".into()],
        worksheet_name_path: vec!["Name".into()],
        ranges: Vec::new(),
    });
    assert!(validate(&project).is_empty(), "{:?}", validate(&project));

    let table = mapping::XlsxTableRegion {
        path: vec!["Rows".into()],
        sheet: None,
        start_row: row,
        columns: Vec::new(),
        has_header: true,
        row_number_field: None,
    };
    let refused = [
        (
            "a transposed",
            mapping::FormatOptions {
                xlsx_rows: vec![1],
                ..Default::default()
            },
        ),
        (
            "a composite",
            mapping::FormatOptions {
                xlsx_composite: Some(mapping::XlsxCompositeLayout {
                    table: Some(table),
                    additional_tables: Vec::new(),
                    records: Vec::new(),
                    grids: Vec::new(),
                }),
                ..Default::default()
            },
        ),
        (
            "a grid",
            mapping::FormatOptions {
                xlsx_grid: Some(mapping::XlsxGridLayout {
                    sheet: None,
                    header_row: row,
                    data_start_row: XlsxRow::new(2).unwrap(),
                    header_value_field: "Header".into(),
                    header_position_field: "Column".into(),
                    rows_field: "Rows".into(),
                    cells_field: "Cells".into(),
                    cell_value_field: "Value".into(),
                    cell_position_field: "Position".into(),
                    fixed_cells: Vec::new(),
                }),
                ..Default::default()
            },
        ),
        (
            "a worksheet-set",
            mapping::FormatOptions {
                xlsx_worksheet_set: Some(XlsxWorksheetSetLayout {
                    worksheets_path: vec!["Sheets".into()],
                    worksheet_name_path: vec!["Name".into()],
                    rows_path: vec!["Rows".into()],
                    row_number_path: None,
                    start_row: row,
                    columns: Vec::new(),
                    has_header: false,
                }),
                ..Default::default()
            },
        ),
    ];
    for (layout, options) in refused {
        let mut project = valid_project();
        project.target_options = mapping::FormatOptions {
            xlsx_update_existing: true,
            ..options
        };
        let expected = format!(
            "`xlsx_update_existing` cannot update {layout} XLSX layout; only flat tables and hierarchical layouts update existing workbooks"
        );
        let issues = validate(&project);
        assert!(
            issues.iter().any(|issue| {
                issue.location == "target format options" && issue.message == expected
            }),
            "{layout}: {issues:?}"
        );
        assert!(
            !issues
                .iter()
                .any(|issue| issue.message.contains("cannot be combined with flat")),
            "{layout}: {issues:?}"
        );
    }
}

#[test]
fn transposed_xlsx_targets_validate_rows_schema_and_flat_options() {
    let mut project = valid_project();
    project.target = SchemaNode::group(
        "row",
        vec![
            SchemaNode::scalar("name", ScalarType::String),
            SchemaNode::scalar("n", ScalarType::Int),
        ],
    );
    project.target_options = mapping::FormatOptions {
        tabular_kind: Some(mapping::TabularBoundaryKind::Xlsx),
        has_header_row: Some(false),
        xlsx_rows: vec![2],
        ..Default::default()
    };
    assert!(validate(&project).is_empty(), "{:?}", validate(&project));

    let target_messages = |project: &Project| {
        validate(project)
            .into_iter()
            .filter(|issue| issue.location == "target format options")
            .map(|issue| issue.message)
            .collect::<Vec<_>>()
    };
    let mut flat = project.clone();
    flat.target_options.has_header_row = Some(true);
    flat.target_options.xlsx_start_row = Some(3);
    assert_eq!(
        target_messages(&flat),
        [
            "a transposed XLSX target writes no header row; leave `has_header_row` unset or false",
            "a transposed XLSX target places fields by `xlsx_rows` and records by column; `xlsx_start_row` and `xlsx_columns` cannot be used with it",
        ]
    );
    let mut columns = project.clone();
    columns.target_options.xlsx_columns = vec![1];
    assert_eq!(
        target_messages(&columns),
        [
            "a transposed XLSX target places fields by `xlsx_rows` and records by column; `xlsx_start_row` and `xlsx_columns` cannot be used with it"
        ]
    );
    let mut headers = project.clone();
    headers.target_options.xlsx_headers = vec!["Name".into(), "n".into()];
    assert!(
        target_messages(&headers)
            .iter()
            .any(|msg| msg == "`xlsx_headers` can be used only with a flat XLSX table")
    );

    let mut rows = project.clone();
    rows.target_options.xlsx_rows = vec![0];
    assert_eq!(
        target_messages(&rows),
        ["transposed XLSX target rows must be distinct worksheet rows from 1 to 1048576"]
    );
    rows.target_options.xlsx_rows = vec![2, 2];
    assert_eq!(
        target_messages(&rows),
        [
            "transposed XLSX target rows must be distinct worksheet rows from 1 to 1048576",
            "a transposed XLSX target has 2 row selector(s) for 1 data field(s)",
        ]
    );

    let mut position = project.clone();
    position.target = SchemaNode::group(
        "row",
        vec![
            SchemaNode::scalar("name", ScalarType::String),
            SchemaNode::scalar("n", ScalarType::String),
        ],
    );
    assert!(target_messages(&position).iter().any(
        |msg| msg == "a transposed XLSX target's `n` field must be one integer column position"
    ));
    let mut nested = project.clone();
    nested.target = SchemaNode::group(
        "row",
        vec![SchemaNode::group(
            "name",
            vec![SchemaNode::scalar("value", ScalarType::String)],
        )],
    );
    assert!(
        target_messages(&nested)
            .iter()
            .any(|msg| msg
                == "a transposed XLSX target needs a non-repeating group of scalar fields")
    );

    // The same layout on the source side keeps its read-time checks.
    let mut source = valid_project();
    source.source_options = mapping::FormatOptions {
        xlsx_rows: vec![1],
        has_header_row: Some(true),
        ..Default::default()
    };
    assert!(
        !validate(&source)
            .iter()
            .any(|issue| issue.message.contains("transposed XLSX target"))
    );
}

#[test]
fn validates_worksheet_set_direction_and_layout_exclusivity() {
    let mut project = valid_project();
    project.target_options.xlsx_sheet = Some("Legacy".into());
    project.target_options.xlsx_worksheet_set = Some(XlsxWorksheetSetLayout {
        worksheets_path: vec!["Sheets".into()],
        worksheet_name_path: vec!["Name".into()],
        rows_path: vec!["Rows".into()],
        row_number_path: None,
        start_row: XlsxRow::new(1).unwrap(),
        columns: Vec::new(),
        has_header: false,
    });

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target format options"
            && issue.message.contains("valid only for mapping sources")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "target format options"
            && issue.message.contains("cannot be combined with flat")
    }));
}

#[test]
fn local_xml_file_sets_are_source_only() {
    let mut project = valid_project();
    let file_set = mapping::FormatOptions {
        xml_document: true,
        local_xml_file_set: true,
        ..Default::default()
    };
    project.target_options = file_set.clone();
    project.extra_targets.push(mapping::NamedTarget {
        name: "archive".into(),
        path: Some("archive.xml".into()),
        schema: project.target.clone(),
        options: file_set,
        root: project.root.clone(),
    });

    let rejected = validate(&project)
        .into_iter()
        .filter(|issue| issue.message == "local XML file sets are valid only for mapping sources")
        .map(|issue| issue.location)
        .collect::<Vec<_>>();
    assert_eq!(
        rejected,
        [
            "target format options",
            "extra target `archive` format options"
        ]
    );
}

#[test]
fn validates_wsdl_roles_xml_identity_and_format_exclusivity() {
    let mut project = valid_project();
    project.source_options.wsdl = Some(
        WsdlMessageOptions::response("contract.wsdl", "Service", "Port", "Operation").unwrap(),
    );
    project.source_options.json_document = true;
    project.target_options.wsdl =
        Some(WsdlMessageOptions::request("contract.wsdl", "Service", "Port", "Operation").unwrap());

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "source format options" && issue.message.contains("must be a request")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "source format options"
            && issue.message.contains("requires XML document identity")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "source format options"
            && issue.message.contains("another format identity")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "target format options" && issue.message.contains("response or fault")
    }));
}

#[test]
fn accepts_scalar_paths_through_recursive_schema_anchors() {
    let mut project = valid_project();
    let section = SchemaNode::group(
        "MainSection",
        vec![
            SchemaNode::scalar("Trademark", ScalarType::String).repeating(),
            SchemaNode::recursive_group("SubSection", "MainSection").repeating(),
        ],
    );
    project.source = SchemaNode::group(
        "Page",
        vec![SchemaNode::group("Item", vec![section]).repeating()],
    );
    project.graph.nodes.insert(
        0,
        Node::SourceField {
            frame: Some(vec!["Item".into()]),
            path: vec![
                "MainSection".into(),
                "SubSection".into(),
                "Trademark".into(),
            ],
        },
    );
    project.root.set_source(Some(vec!["Item".into()]));

    assert!(validate(&project).is_empty());
}

#[test]
fn validates_dynamic_extra_source_ownership() {
    let mut project = valid_project();
    project.extra_sources.push(NamedSource {
        name: "reference".into(),
        path: String::new(),
        schema: SchemaNode::group("records", Vec::new()),
        options: Default::default(),
        dynamic_path: Some(DynamicSourcePath::legacy(99, vec!["missing".into()])),
    });

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "extra source `reference`" && issue.message.contains("missing node 99")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "extra source `reference`"
            && issue.message.contains("matches no source path")
    }));
}

#[test]
fn rejects_http_transport_metadata_on_a_target() {
    let mut project = valid_project();
    project.target_options.http_get = Some(mapping::HttpGetOptions::default());

    assert!(validate(&project).iter().any(|issue| {
        issue.location == "target format options"
            && issue.message.contains("only for mapping sources")
    }));
}

#[test]
fn csv_quote_must_be_a_distinct_single_byte_character() {
    let mut project = valid_project();
    project.source_options.csv_quote = Some('é');
    project.target_options.csv_quote = Some(',');
    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "source format options" && issue.message.contains("CSV quote must be one")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "target format options"
            && issue
                .message
                .contains("CSV delimiter and quote must be different")
    }));
    project.source_options.csv_quote_disabled = true;
    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "source format options"
            && issue
                .message
                .contains("quote cannot be set while quoting is disabled")
    }));
}

#[test]
fn validates_idoc_output_and_structured_edi_format_exclusivity() {
    let field = mapping::IdocFieldLayout::new(
        "value",
        NonZeroU32::new(12).unwrap(),
        NonZeroU32::new(20).unwrap(),
    )
    .unwrap();
    let segment = mapping::IdocSegmentLayout::new("HEADER0001", vec![field]).unwrap();
    let layout = mapping::IdocLayout::new(vec![segment]).unwrap();

    let mut source = valid_project();
    source.source_options.idoc = Some(layout.clone());
    source.source_options.delimiter = Some('|');
    assert!(validate(&source).iter().any(|issue| {
        issue.location == "source format options"
            && issue.message.contains("`idoc` cannot be combined")
    }));

    let mut swift_source = valid_project();
    swift_source.source_options.swift_mt = Some(
        mapping::SwiftMtLayout::new(vec![mapping::SwiftMessageLayout::new("MT950", Vec::new())])
            .unwrap(),
    );
    swift_source.source_options.fixed_width = Some(
        mapping::FixedWidthLayout::new(
            vec![mapping::FixedFieldWidth::new(1).unwrap()],
            ' ',
            true,
            true,
        )
        .unwrap(),
    );
    assert!(validate(&swift_source).iter().any(|issue| {
        issue.location == "source format options"
            && issue.message.contains("`swift_mt` cannot be combined")
    }));

    let mut target = valid_project();
    target.target_options.idoc = Some(layout.clone());
    assert!(validate(&target).is_empty());

    target.target_options.delimiter = Some('|');
    assert!(validate(&target).iter().any(|issue| {
        issue.location == "target format options"
            && issue.message.contains("`idoc` cannot be combined")
    }));

    let mut swift_target = valid_project();
    swift_target.target_options.swift_mt = Some(
        mapping::SwiftMtLayout::new(vec![mapping::SwiftMessageLayout::new("MT950", Vec::new())])
            .unwrap(),
    );
    assert!(
        super::swift_tests::validate(&swift_target)
            .iter()
            .any(|issue| {
                issue.location == "target format options"
                    && issue
                        .message
                        .contains("no `swift_mt_output` message headers")
            })
    );
}

#[test]
fn accepts_matching_native_idoc_metadata_on_primary_and_named_boundaries() {
    let (descriptor, schema, layout) = native_idoc_fixture();
    let options = native_idoc_options(descriptor, layout);
    let mut project = valid_project();
    project.source = schema.clone();
    project.target = schema.clone();
    project.source_options = options.clone();
    project.target_options = options.clone();
    project.graph.nodes.insert(
        0,
        Node::SourceField {
            frame: None,
            path: vec!["HEADER0001".into(), "name".into()],
        },
    );
    project.root.bindings.clear();
    project.root.children.push(Scope {
        target_field: "HEADER0001".into(),
        bindings: vec![Binding {
            target_field: "name".into(),
            node: 0,
        }],
        ..Scope::default()
    });
    project.extra_sources.push(NamedSource {
        name: "reference".into(),
        path: "reference.idoc".into(),
        schema: schema.clone(),
        options: options.clone(),
        dynamic_path: None,
    });
    project.extra_targets.push(mapping::NamedTarget {
        name: "archive".into(),
        path: Some("archive.idoc".into()),
        schema,
        options,
        root: project.root.clone(),
    });

    let issues = validate(&project);
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn native_idoc_metadata_requires_dialect_layout_and_resolved_configuration() {
    let (descriptor, schema, layout) = native_idoc_fixture();
    let mut project = valid_project();
    project.source = schema.clone();
    project.source_options = native_idoc_options(descriptor.clone(), layout.clone());
    project.source_options.edi_kind = Some(mapping::EdiBoundaryKind::X12);
    project.target_options = native_idoc_options(descriptor.clone(), layout.clone());
    project.target_options.edi_kind = None;
    project.target_options.idoc = None;
    project.extra_sources.push(NamedSource {
        name: "reference".into(),
        path: "reference.idoc".into(),
        schema,
        options: mapping::FormatOptions {
            edi_config_reference: Some("old/parser.txt".into()),
            ..native_idoc_options(descriptor, layout)
        },
        dynamic_path: None,
    });

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "source format options"
            && issue.message.contains("requires `edi_kind` to be `idoc`")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "target format options"
            && issue.message.contains("requires an embedded `idoc` layout")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "extra source `reference` format options"
            && issue
                .message
                .contains("unresolved EDI configuration dependency")
    }));
}

#[test]
fn native_idoc_metadata_rejects_stale_schema_and_layout_on_named_target() {
    let (descriptor, schema, layout) = native_idoc_fixture();
    let other_field = mapping::IdocFieldLayout::new(
        "name",
        NonZeroU32::new(16).unwrap(),
        NonZeroU32::new(19).unwrap(),
    )
    .unwrap();
    let other_layout = mapping::IdocLayout::new(vec![
        mapping::IdocSegmentLayout::new("HEADER0001", vec![other_field]).unwrap(),
    ])
    .unwrap();
    let mut project = valid_project();
    project.extra_targets.push(mapping::NamedTarget {
        name: "archive".into(),
        path: Some("archive.idoc".into()),
        schema: SchemaNode::group("stale", Vec::new()),
        options: native_idoc_options(descriptor, other_layout),
        root: Scope::default(),
    });
    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "extra target `archive` format options"
            && issue.message.contains("does not match the boundary schema")
    }));
    assert!(issues.iter().any(|issue| {
        issue.location == "extra target `archive` format options"
            && issue
                .message
                .contains("does not match the embedded `idoc` layout")
    }));

    project.extra_targets[0].schema = schema;
    project.extra_targets[0].options.idoc = Some(layout);
    assert!(
        !validate(&project)
            .iter()
            .any(|issue| issue.message.contains("idoc_native_config"))
    );
}

#[test]
fn validates_typed_edi_configuration_dependencies() {
    let mut missing_kind = valid_project();
    missing_kind.source_options.edi_config_reference =
        Some(mapping::EdiConfigDependency::MissingConfiguration);
    assert!(validate(&missing_kind).iter().any(|issue| {
        issue.location == "source format options" && issue.message.contains("requires `edi_kind`")
    }));

    missing_kind.source_options.edi_kind = Some(mapping::EdiBoundaryKind::X12);
    assert!(validate(&missing_kind).is_empty());

    let mut conflicting_layout = missing_kind;
    conflicting_layout.source_options.edi_kind = Some(mapping::EdiBoundaryKind::SwiftMt);
    let Ok(layout) =
        mapping::SwiftMtLayout::new(vec![mapping::SwiftMessageLayout::new("MT950", Vec::new())])
    else {
        panic!("test SWIFT layout should be structurally valid");
    };
    conflicting_layout.source_options.swift_mt = Some(layout);
    assert!(validate(&conflicting_layout).iter().any(|issue| {
        issue.location == "source format options"
            && issue
                .message
                .contains("cannot be combined with an embedded EDI layout")
    }));
}

#[test]
fn validates_xbrl_boundary_side_and_format_exclusivity() -> Result<(), Box<dyn std::error::Error>> {
    let mut valid_source = valid_project();
    valid_source.source_options.xbrl = Some(XbrlBoundaryOptions::external_source("source.xsd")?);
    assert!(validate(&valid_source).is_empty());

    let mut valid_target = valid_project();
    valid_target.target_options.xbrl = Some(XbrlBoundaryOptions::external_target(
        "target.xsd",
        Some("table.sps"),
    )?);
    assert!(validate(&valid_target).is_empty());

    let mut wrong_sides = valid_project();
    wrong_sides.source_options.xbrl =
        Some(XbrlBoundaryOptions::external_target("target.xsd", None)?);
    wrong_sides.target_options.xbrl = Some(XbrlBoundaryOptions::external_source("source.xsd")?);
    let side_issues = validate(&wrong_sides);
    assert_eq!(
        side_issues
            .iter()
            .filter(|issue| issue.message.contains("boundary mode"))
            .count(),
        2
    );

    let mut conflict = valid_project();
    conflict.source_options.xbrl = Some(XbrlBoundaryOptions::external_source("source.xsd")?);
    conflict.source_options.delimiter = Some('|');
    assert!(validate(&conflict).iter().any(|issue| {
        issue.location == "source format options" && issue.message.contains("cannot be combined")
    }));

    let mut extra = valid_project();
    extra.extra_sources.push(NamedSource {
        name: "taxonomy".to_owned(),
        path: "instance.xbrl".to_owned(),
        schema: SchemaNode::group("instance", Vec::new()),
        options: mapping::FormatOptions {
            xbrl: Some(XbrlBoundaryOptions::external_target("taxonomy.xsd", None)?),
            ..mapping::FormatOptions::default()
        },
        dynamic_path: None,
    });
    assert!(validate(&extra).iter().any(|issue| {
        issue.location == "extra source `taxonomy` format options"
            && issue.message.contains("boundary mode")
    }));
    Ok(())
}

#[test]
fn validates_pdf_direction_and_source_schema() {
    let layout = PdfLayout::new(
        "row",
        PdfPageSelection::First,
        vec![PdfCommand::Capture(PdfCapture {
            name: "name".into(),
            region: PdfRegion::full(),
            algorithm: Default::default(),
        })],
    )
    .unwrap();
    let mut source = valid_project();
    source.source_options.pdf = Some(layout.clone());
    assert!(validate(&source).is_empty());

    source.source = SchemaNode::group("row", vec![SchemaNode::scalar("other", ScalarType::String)]);
    assert!(validate(&source).iter().any(|issue| {
        issue.location == "source format options"
            && issue.message.contains("does not match the source schema")
    }));

    let mut target = valid_project();
    target.target_options.pdf = Some(layout);
    assert!(validate(&target).iter().any(|issue| {
        issue.location == "target format options"
            && issue.message.contains("only for mapping sources")
    }));
}

#[test]
fn validates_copy_current_source_construction_invariants() {
    let mut valid = valid_project();
    valid.root.set_source(None);
    valid.root.bindings.clear();
    valid.root.construction = ScopeConstruction::CopyCurrentSource;
    assert!(validate(&valid).is_empty());

    let mut content = valid.clone();
    content.root.bindings.push(Binding {
        target_field: "name".into(),
        node: 0,
    });
    content
        .root
        .dynamic_bindings
        .push(DynamicBinding { key: 0, value: 0 });
    content.root.children.push(Scope {
        target_field: "child".into(),
        ..Scope::default()
    });
    content.root.group_by = Some(0);
    let content_issues = validate(&content);
    assert!(content_issues.iter().any(|issue| {
        issue
            .message
            .contains("cannot contain bindings, child scopes, or dynamic target content")
    }));
    assert!(
        content_issues
            .iter()
            .any(|issue| { issue.message.contains("cannot use grouping controls") })
    );

    let mut scalar_source = valid.clone();
    scalar_source.root.set_source(Some(vec!["name".into()]));
    assert!(
        validate(&scalar_source)
            .iter()
            .any(|issue| { issue.message.contains("requires a group source item") })
    );

    let mut scalar_target = valid.clone();
    scalar_target.target = SchemaNode::scalar("result", ScalarType::String);
    assert!(
        validate(&scalar_target)
            .iter()
            .any(|issue| { issue.message.contains("requires a group target schema") })
    );

    let mut mismatched_target = valid.clone();
    mismatched_target.target =
        SchemaNode::group("row", vec![SchemaNode::scalar("name", ScalarType::Int)]);
    assert!(validate(&mismatched_target).iter().any(|issue| {
        issue
            .message
            .contains("requires matching source and target group fields")
    }));

    let mut generated = valid;
    generated.graph.nodes.insert(
        1,
        Node::SourceField {
            path: Vec::new(),
            frame: None,
        },
    );
    generated.root.set_sequence(Some(SequenceExpr::Generate {
        from: None,
        to: 0,
        item: 1,
    }));
    assert!(validate(&generated).iter().any(|issue| {
        issue
            .message
            .contains("cannot iterate a generated sequence")
    }));
}

#[test]
fn rejects_inconsistent_deserialized_group_alternatives() {
    let mut project = valid_project();
    let SchemaKind::Group { alternatives, .. } = &mut project.target.kind else {
        panic!("test target must be a group");
    };
    *alternatives = vec![ir::GroupAlternative {
        name: "broken".into(),
        members: vec!["missing".into()],
        required: vec!["missing".into()],
        constraints: Vec::new(),
    }];

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema" && issue.message.contains("group alternative metadata")
    }));
}

#[test]
fn rejects_inconsistent_required_field_metadata() {
    let mut project = valid_project();
    let SchemaKind::Group { required, .. } = &mut project.target.kind else {
        panic!("test target must be a group");
    };
    required.push("missing".into());

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema" && issue.message.contains("required-field metadata")
    }));
}

#[test]
fn rejects_programmatically_invalid_fixed_union_metadata() {
    let mut project = valid_project();
    let Some(types) = ir::ScalarTypeSet::new([ir::ScalarType::String, ir::ScalarType::Int]) else {
        panic!("test scalar union members must be distinct");
    };
    let target = target_name(&mut project);
    target.kind = SchemaKind::ScalarUnion { types };
    target.fixed = Some("ambiguous".into());

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("fixed-value metadata")
            && issue.message.contains("name")
    }));
}

#[test]
fn rejects_programmatically_invalid_numeric_range_metadata() {
    let mut project = valid_project();
    let Some(range) = ir::IntegerRange::new(Some(1), Some(9)) else {
        panic!("test integer range is valid");
    };
    target_name(&mut project).numeric_range = Some(ir::NumericRange::Integer(range));

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("numeric-range metadata")
            && issue.message.contains("name")
    }));
}

#[test]
fn rejects_programmatically_invalid_item_count_metadata() {
    let mut project = valid_project();
    let Some(range) = ir::ItemCountRange::new(1, Some(3)) else {
        panic!("test item-count range is valid");
    };
    target_name(&mut project).item_count_range = Some(range);

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("item-count metadata")
            && issue.message.contains("name")
    }));
}

#[test]
fn rejects_programmatically_invalid_contains_metadata() {
    let mut project = valid_project();
    let Some(range) = ir::ItemCountRange::new(1, None) else {
        panic!("test contains range is valid");
    };
    let Some(constraints) = ir::JsonContainsConstraints::new([ir::JsonContainsConstraint::new(
        ir::JsonContainsPredicate::schema(SchemaNode::scalar("item", ir::ScalarType::String)),
        range,
    )]) else {
        panic!("test contains constraints are valid");
    };
    target_name(&mut project).json_contains = Some(constraints);

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("contains metadata")
            && issue.message.contains("name")
    }));
}

#[test]
fn rejects_programmatically_invalid_dependent_schema_metadata() {
    let mut project = valid_project();
    let Some(constraints) =
        ir::JsonDependentSchemaConstraints::new([ir::JsonDependentSchemaConstraint::new(
            "trigger",
            ir::JsonSchemaPredicate::never(),
        )])
    else {
        panic!("test dependent schema constraints are valid");
    };
    target_name(&mut project).json_dependent_schemas = Some(constraints);

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("dependent-schema metadata")
            && issue.message.contains("name")
    }));
}

#[test]
fn rejects_lossy_unique_items_inside_programmatic_dependent_predicates() {
    let mut project = valid_project();
    let Some(unique_numbers) = SchemaNode::scalar("values", ir::ScalarType::Float)
        .repeating()
        .with_json_unique_items()
    else {
        panic!("test array has valid ordinary uniqueItems metadata");
    };
    let Some(constraints) =
        ir::JsonDependentSchemaConstraints::new([ir::JsonDependentSchemaConstraint::new(
            "trigger",
            ir::JsonSchemaPredicate::schema(SchemaNode::group("predicate", vec![unique_numbers])),
        )])
    else {
        panic!("test dependent schema constraints are locally canonical");
    };
    project.target.json_dependent_schemas = Some(constraints);

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("dependent-schema metadata")
            && issue.message.contains("arbitrary-precision")
    }));
}

#[test]
fn rejects_programmatically_invalid_property_count_metadata() {
    let mut project = valid_project();
    let Some(range) = ir::PropertyCountRange::new(1, Some(3)) else {
        panic!("test property-count range is valid");
    };
    target_name(&mut project).property_count_range = Some(range);

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("property-count metadata")
            && issue.message.contains("name")
    }));
}

#[test]
fn rejects_programmatically_invalid_property_dependency_metadata() {
    let mut project = valid_project();
    let Ok(dependencies) = ir::JsonPropertyDependencies::new(
        [("name".to_string(), vec!["other".to_string()])]
            .into_iter()
            .collect(),
    ) else {
        panic!("test property dependencies are valid");
    };
    target_name(&mut project).json_property_dependencies = Some(dependencies);

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("property-dependency metadata")
            && issue.message.contains("name")
    }));
}

#[test]
fn rejects_programmatically_invalid_property_name_metadata() {
    let mut project = valid_project();
    target_name(&mut project).json_property_names = Some(ir::JsonPropertyNameConstraints::never());

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("property-name metadata")
            && issue.message.contains("name")
    }));
}

#[test]
fn rejects_programmatically_invalid_string_length_metadata() {
    let mut project = valid_project();
    let Some(range) = ir::StringLengthRange::new(1, Some(3)) else {
        panic!("test string-length range is valid");
    };
    let target = target_name(&mut project);
    target.kind = SchemaKind::Scalar {
        ty: ScalarType::Int,
    };
    target.string_length_range = Some(range);

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("string-length metadata")
            && issue.message.contains("name")
    }));
}

#[test]
fn rejects_invalid_and_schema_wide_json_pattern_metadata() {
    let Ok(patterns) = ir::JsonPatternConstraints::new([["^A$"]]) else {
        panic!("test pattern is valid");
    };
    let mut wrong_domain = valid_project();
    let target = target_name(&mut wrong_domain);
    target.kind = SchemaKind::Scalar {
        ty: ScalarType::Int,
    };
    target.json_patterns = Some(patterns);
    assert!(validate(&wrong_domain).iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("JSON pattern metadata")
            && issue.message.contains("name")
    }));

    let mut over_budget = valid_project();
    over_budget.source = SchemaNode::group(
        "Source",
        (0..=ir::MAX_DISTINCT_JSON_PATTERNS)
            .map(|index| {
                let Ok(patterns) = ir::JsonPatternConstraints::new([[format!("^value-{index}$")]])
                else {
                    panic!("test pattern is valid");
                };
                let Some(node) = SchemaNode::scalar(format!("field-{index}"), ScalarType::String)
                    .with_json_patterns(patterns)
                else {
                    panic!("test pattern matches a string field");
                };
                node
            })
            .collect(),
    );
    assert!(validate(&over_budget).iter().any(|issue| {
        issue.location == "source schema"
            && issue.message.contains("schema-wide")
            && issue.message.contains("pattern")
    }));
}

#[test]
fn rejects_programmatically_invalid_json_format_metadata() {
    let mut project = valid_project();
    let Ok(formats) = ir::JsonFormatAnnotations::new(["email".to_string()]) else {
        panic!("test format annotation is bounded");
    };
    let target = target_name(&mut project);
    target.kind = SchemaKind::Scalar {
        ty: ScalarType::Int,
    };
    target.json_formats = formats;

    let issues = validate(&project);
    assert!(issues.iter().any(|issue| {
        issue.location == "target schema"
            && issue.message.contains("JSON format metadata")
            && issue.message.contains("name")
    }));
}

#[test]
fn rejects_every_programmatically_invalid_schema_metadata_family() {
    let mut cases = Vec::new();

    let mut recursive = valid_project();
    target_name(&mut recursive).recursive_ref = Some("row".into());
    cases.push(("recursive-reference metadata", recursive));

    let mut generated = valid_project();
    let target = target_name(&mut generated);
    target.repeating = true;
    target.value_generation = Some(ir::ValueGeneration::MaxNumber);
    cases.push(("generated-value metadata", generated));

    let mut defaulted = valid_project();
    let target = target_name(&mut defaulted);
    target.repeating = true;
    target.default = Some("value".into());
    cases.push(("default-value metadata", defaulted));

    let mut mode = valid_project();
    target_name(&mut mode).alternative_mode = ir::GroupAlternativeMode::Inclusive;
    cases.push(("alternative-mode metadata", mode));

    let mut xml_kind = valid_project();
    target_name(&mut xml_kind).xml_alternative_kind = ir::XmlAlternativeKind::SubstitutionGroup;
    cases.push(("XML alternative-kind metadata", xml_kind));

    let mut relation = valid_project();
    target_name(&mut relation).database_relation = Some(ir::DatabaseRelation {
        parent_column: "parent_id".into(),
        child_column: "child_id".into(),
        foreign_key_side: ir::DatabaseForeignKeySide::Child,
    });
    cases.push(("database-relation metadata", relation));

    let mut nullable = valid_project();
    nullable.target.nullable = true;
    cases.push(("scalar nullability metadata", nullable));

    let mut container_nullable = valid_project();
    target_name(&mut container_nullable).container_nullable = true;
    cases.push(("container-nullability metadata", container_nullable));

    let mut arbitrary_json = valid_project();
    let target = target_name(&mut arbitrary_json);
    target.kind = SchemaKind::Scalar {
        ty: ScalarType::Int,
    };
    target.json_any = true;
    cases.push(("arbitrary-JSON metadata", arbitrary_json));

    for (expected, project) in cases {
        let issues = validate(&project);
        assert!(
            issues.iter().any(|issue| {
                issue.location == "target schema" && issue.message.contains(expected)
            }),
            "missing `{expected}` issue in {issues:?}"
        );
    }
}

#[test]
fn reports_dangling_references_paths_unknown_functions_and_cycles() {
    let mut project = valid_project();
    project.graph.nodes.insert(
        1,
        Node::Call {
            function: "mystery".into(),
            args: vec![99],
        },
    );
    project.graph.nodes.insert(
        2,
        Node::Call {
            function: "concat".into(),
            args: vec![2],
        },
    );
    project.graph.nodes.insert(
        3,
        Node::SourceField {
            frame: None,
            path: vec!["missing".into()],
        },
    );
    project.graph.nodes.insert(
        4,
        Node::Const {
            value: Value::String("unused".into()),
        },
    );
    project.graph.nodes.insert(
        5,
        Node::Call {
            function: "replace".into(),
            args: vec![4, 4],
        },
    );
    project.graph.nodes.insert(
        6,
        Node::Call {
            function: "json_serialize_object".into(),
            args: vec![4, 4, 4, 4],
        },
    );
    project.root.set_source(None);
    project.root.filter = Some(88);
    project.root.group_by = Some(89);
    project.root.group_adjacent_by = Some(94);
    project.root.group_starting_with = Some(92);
    project.root.group_ending_with = Some(95);
    project.root.group_into_blocks = Some(93);
    project.root.sort_by = Some(90);
    project.root.windows = vec![SequenceWindow::First { count: 91 }];
    project.root.bindings.push(Binding {
        target_field: "missing".into(),
        node: 77,
    });
    project.root.children.push(Scope {
        target_field: "absent".into(),
        ..Scope::default()
    });

    let rendered: Vec<String> = validate(&project)
        .into_iter()
        .map(|issue| issue.to_string())
        .collect();
    for expected in [
        "unknown function `mystery`",
        "function `replace` expects 3 to 4 argument(s), got 2",
        "function `json_serialize_object` expects 3 argument(s), then complete groups of 3, got 4",
        "argument 0 references missing node 99",
        "cycle reaches node 2",
        "source field `missing` matches no scalar",
        "filter references missing node 88",
        "group-by key references missing node 89",
        "group-adjacent-by key references missing node 94",
        "group-starting-with predicate references missing node 92",
        "group-ending-with predicate references missing node 95",
        "group block size references missing node 93",
        "group-adjacent-by key has no iterated source",
        "group-starting-with predicate has no iterated source",
        "group-ending-with predicate has no iterated source",
        "group block size has no iterated source",
        "scope grouping modes are mutually exclusive",
        "sort key references missing node 90",
        "sequence window 1 references missing bound node 91",
        "filter has no iterated source",
        "sort key has no iterated source",
        "sequence window has no iterated source",
        "binding target `missing` does not exist",
        "binding for `missing` references missing node 77",
        "target scope does not exist",
    ] {
        assert!(
            rendered.iter().any(|issue| issue.contains(expected)),
            "missing `{expected}` in {rendered:#?}"
        );
    }
}

#[path = "tests/primary_root_named.rs"]
mod primary_root_named;

#[path = "tests/json_array_wrappers.rs"]
mod json_array_wrappers;

#[path = "tests/json_tuple_frames.rs"]
mod json_tuple_frames;
