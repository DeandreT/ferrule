use std::collections::BTreeMap;

use ir::{ScalarType, ScalarTypeSet, SchemaKind, SchemaNode, Value};
use mapping::{
    Binding as MappingBinding, Graph, NamedTarget, Node, Project, Scope, ScopeConstruction,
    ScopeIteration,
};

use crate::{
    Diagnostic, Expression, GeneratedSequence, IterationPlan, ProgramValidationError,
    SUPPORTED_SCALAR_CALLS, ScalarFunction, ScopeFeature, SourceIteration, lower, validate_program,
};

mod adjacency_tree;
mod artifacts;
mod collection_find;
mod concatenate;
mod document_collections;
mod dynamic_documents;
mod dynamic_targets;
mod embedded_projection_reachability;
mod extra_sources;
mod failures;
mod filter_map_model;
mod grouping;
mod joins;
mod optional_presence;
mod owned_adjacency_tree;
mod owned_admission;
mod owned_collection_aggregates;
mod owned_dynamic_field;
mod owned_dynamic_loading;
mod owned_failure_sources;
mod owned_group_adjacent_by;
mod owned_group_by;
mod owned_lookup_find;
mod owned_path_hierarchy;
mod owned_recursive_collect;
mod owned_recursive_filter;
mod owned_row_failures;
mod owned_sequence_aggregate;
mod owned_sequence_exists;
mod owned_sequence_item_at;
mod owned_xml_mixed_content;
mod owned_xml_serialize;
mod path_hierarchy;
mod raise;
mod recursive_filter;
mod scalar_functions;
mod sequence_context;
mod sequences;
mod source_document_path;
mod structured_xml_transport;
mod user_functions;
mod xml_document_boundary;
mod xml_dynamic_input_document_outputs;
mod xml_dynamic_input_document_sets;
mod xml_dynamic_inputs;
mod xml_dynamic_named_outputs;
mod xml_dynamic_outputs;
mod xml_input_document_outputs;
mod xml_input_document_sets;
mod xml_input_sets;
mod xml_mixed_content;
mod xml_multiple_dynamic_named_outputs;
mod xml_output_sets;
mod xml_serialize;

fn scalar(name: &str) -> SchemaNode {
    SchemaNode::scalar(name, ScalarType::String)
}

fn typed_scalar(name: &str, ty: ScalarType) -> SchemaNode {
    SchemaNode::scalar(name, ty)
}

fn supported_project() -> Project {
    Project {
        execution_contract: None,
        source: SchemaNode::group(
            "Source",
            vec![scalar("First"), scalar("Second"), scalar("NestedValue")],
        ),
        target: SchemaNode::group(
            "Target",
            vec![
                typed_scalar("SecondOut", ScalarType::Int).repeating(),
                scalar("FirstOut"),
                SchemaNode::group("Details", vec![scalar("Value")]).repeating(),
            ],
        ),
        source_path: None,
        target_path: None,
        source_options: Default::default(),
        target_options: Default::default(),
        extra_sources: Vec::new(),
        extra_targets: Vec::new(),
        user_functions: BTreeMap::new(),
        failure_rules: Vec::new(),
        graph: Graph {
            nodes: BTreeMap::from([
                (
                    30,
                    Node::SourceField {
                        path: vec!["NestedValue".into()],
                        frame: None,
                    },
                ),
                (
                    20,
                    Node::SourceField {
                        path: vec!["First".into()],
                        frame: None,
                    },
                ),
                (
                    10,
                    Node::Const {
                        value: Value::Int(7),
                    },
                ),
            ]),
        },
        root: Scope {
            bindings: vec![
                MappingBinding {
                    target_field: "SecondOut".into(),
                    node: 10,
                },
                MappingBinding {
                    target_field: "FirstOut".into(),
                    node: 20,
                },
            ],
            children: vec![Scope {
                target_field: "Details".into(),
                bindings: vec![MappingBinding {
                    target_field: "Value".into(),
                    node: 30,
                }],
                ..Scope::default()
            }],
            ..Scope::default()
        },
    }
}

fn scalar_union(name: &str) -> SchemaNode {
    let Some(types) = ScalarTypeSet::new([ScalarType::String, ScalarType::Int]) else {
        panic!("test union must contain two distinct types");
    };
    SchemaNode::scalar_union(name, types)
}

#[test]
fn program_validation_rejects_invalid_schema_metadata_on_every_boundary() {
    let Ok(program) = lower(&supported_project()) else {
        panic!("supported project should lower");
    };
    let Some(numeric) = ir::IntegerRange::new(Some(1), Some(2)).map(ir::NumericRange::Integer)
    else {
        panic!("test numeric range is valid");
    };
    let Some(items) = ir::ItemCountRange::new(1, Some(2)) else {
        panic!("test item-count range is valid");
    };
    let Some(string_length) = ir::StringLengthRange::new(1, Some(2)) else {
        panic!("test string-length range is valid");
    };
    let Ok(patterns) = ir::JsonPatternConstraints::new([["^A$"]]) else {
        panic!("test JSON pattern is valid");
    };
    let Some(divisor) = ir::JsonMultipleOf::from_decimal_lexical("2") else {
        panic!("test multipleOf divisor is valid");
    };
    let Ok(multiples) = ir::JsonMultipleOfConstraints::new([[divisor]]) else {
        panic!("test multipleOf constraints are valid");
    };

    let mut primary_source = program.clone();
    primary_source.source.numeric_range = Some(numeric);
    assert!(matches!(
        validate_program(&primary_source),
        Err(ProgramValidationError::InvalidSchemaMetadata {
            ref boundary,
            ..
        }) if boundary == "source"
    ));

    let mut primary_target = program.clone();
    primary_target.target.item_count_range = Some(items);
    assert!(matches!(
        validate_program(&primary_target),
        Err(ProgramValidationError::InvalidSchemaMetadata {
            ref boundary,
            ..
        }) if boundary == "target"
    ));

    let Ok(formats) = ir::JsonFormatAnnotations::new(["email".to_string()]) else {
        panic!("test format annotation is bounded");
    };
    let mut format_source = program.clone();
    format_source.source.json_formats = formats;
    assert!(matches!(
        validate_program(&format_source),
        Err(ProgramValidationError::InvalidSchemaMetadata {
            ref boundary,
            ..
        }) if boundary == "source"
    ));

    let mut length_source = program.clone();
    length_source.source.string_length_range = Some(string_length);
    assert!(matches!(
        validate_program(&length_source),
        Err(ProgramValidationError::InvalidSchemaMetadata {
            ref boundary,
            ..
        }) if boundary == "source"
    ));

    let mut pattern_source = program.clone();
    pattern_source.source.json_patterns = Some(patterns);
    assert!(matches!(
        validate_program(&pattern_source),
        Err(ProgramValidationError::InvalidSchemaMetadata {
            ref boundary,
            ..
        }) if boundary == "source"
    ));

    let mut multiple_source = program.clone();
    multiple_source.source.json_multiple_of = Some(multiples);
    assert!(matches!(
        validate_program(&multiple_source),
        Err(ProgramValidationError::InvalidSchemaMetadata {
            ref boundary,
            ..
        }) if boundary == "source"
    ));

    let mut named_source = program.clone();
    let mut invalid_source = SchemaNode::scalar("Value", ScalarType::String);
    invalid_source.item_count_range = Some(items);
    named_source.extra_sources.push(crate::NamedSourceProgram {
        name: "catalog".into(),
        source: invalid_source,
        dynamic: None,
    });
    assert!(matches!(
        validate_program(&named_source),
        Err(ProgramValidationError::InvalidSchemaMetadata {
            ref boundary,
            ..
        }) if boundary.contains("catalog")
    ));

    let mut named_target = program;
    let mut invalid_target = SchemaNode::scalar("Value", ScalarType::String);
    invalid_target.numeric_range = Some(numeric);
    let invalid_root = named_target.root.clone();
    named_target.extra_targets.push(crate::NamedTargetProgram {
        name: "audit".into(),
        target: invalid_target,
        root: invalid_root,
    });
    assert!(matches!(
        validate_program(&named_target),
        Err(ProgramValidationError::InvalidSchemaMetadata {
            ref boundary,
            ..
        }) if boundary.contains("audit")
    ));
}

#[test]
fn lowering_preserves_scalar_union_boundaries_and_target_domains() {
    let mut project = supported_project();
    let SchemaKind::Group { children, .. } = &mut project.source.kind else {
        panic!("supported project source is a group");
    };
    children[0] = scalar_union("First");
    let SchemaKind::Group { children, .. } = &mut project.target.kind else {
        panic!("supported project target is a group");
    };
    children[1] = scalar_union("FirstOut");

    let program = lower(&project).expect("scalar union boundaries lower");
    let SchemaKind::Group { children, .. } = &program.target.kind else {
        panic!("lowered target is a group");
    };
    let SchemaKind::ScalarUnion { types } = children[1].kind else {
        panic!("lowered target field retains its scalar union");
    };
    assert_eq!(
        program.root.bindings[1].target_domain,
        crate::ScalarTargetDomain::Union(types)
    );
}

#[test]
fn lowers_static_constructed_scopes_in_declaration_order() {
    let project = supported_project();

    let program = lower(&project).expect("the supported subset lowers");

    assert_eq!(program.source, project.source);
    assert_eq!(program.target, project.target);
    assert_eq!(
        program
            .expressions
            .iter()
            .map(|node| node.id)
            .collect::<Vec<_>>(),
        vec![10, 20, 30]
    );
    assert_eq!(
        program
            .root
            .bindings
            .iter()
            .map(|binding| (binding.target_field.as_str(), binding.expression))
            .collect::<Vec<_>>(),
        vec![("SecondOut", 10), ("FirstOut", 20)]
    );
    assert_eq!(
        program.root.bindings[0].target_domain,
        crate::ScalarTargetDomain::Single(ScalarType::Int)
    );
    assert!(program.root.bindings[0].repeating);
    assert_eq!(
        program.root.bindings[1].target_domain,
        crate::ScalarTargetDomain::Single(ScalarType::String)
    );
    assert!(!program.root.bindings[1].repeating);
    assert_eq!(program.root.children[0].target_field, "Details");
    assert!(!program.root.repeating);
    assert!(program.root.children[0].repeating);
    assert_eq!(program.root.children[0].bindings[0].expression, 30);
    assert!(matches!(
        program.expressions[0].expression,
        Expression::Const {
            value: Value::Int(7)
        }
    ));
}

#[test]
fn lowers_named_targets_in_order_with_one_reachable_expression_set() {
    let mut project = supported_project();
    project.graph.nodes.extend([
        (
            40,
            Node::Const {
                value: Value::String(" suffix".into()),
            },
        ),
        (
            50,
            Node::Call {
                function: "concat".into(),
                args: vec![20, 40],
            },
        ),
        (
            90,
            Node::Const {
                value: Value::String("unreachable".into()),
            },
        ),
    ]);
    project.extra_targets = vec![
        NamedTarget {
            name: "Audit".into(),
            path: None,
            schema: SchemaNode::group("Audit", vec![scalar("Label")]),
            options: Default::default(),
            root: Scope {
                bindings: vec![MappingBinding {
                    target_field: "Label".into(),
                    node: 50,
                }],
                ..Scope::default()
            },
        },
        NamedTarget {
            name: "Summary".into(),
            path: None,
            schema: SchemaNode::group("Summary", vec![typed_scalar("Count", ScalarType::Int)]),
            options: Default::default(),
            root: Scope {
                bindings: vec![MappingBinding {
                    target_field: "Count".into(),
                    node: 10,
                }],
                ..Scope::default()
            },
        },
    ];

    let program = lower(&project).expect("named targets are part of the neutral program");

    assert_eq!(
        program
            .expressions
            .iter()
            .map(|expression| expression.id)
            .collect::<Vec<_>>(),
        vec![10, 20, 30, 40, 50]
    );
    assert_eq!(
        program
            .extra_targets
            .iter()
            .map(|target| target.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Audit", "Summary"]
    );
    assert_eq!(
        program.extra_targets[0].target,
        project.extra_targets[0].schema
    );
    assert_eq!(program.extra_targets[0].root.bindings[0].expression, 50);
    assert_eq!(program.extra_targets[1].root.bindings[0].expression, 10);
}

#[test]
fn lowers_exact_whole_current_source_group_copy() {
    let source = SchemaNode::group(
        "Source",
        vec![
            typed_scalar("Id", ScalarType::Int),
            SchemaNode::group("Items", vec![scalar("Name")]).repeating(),
        ],
    );
    let mut target = source.clone();
    target.name = "Target".into();
    let project = Project {
        execution_contract: None,
        source,
        target,
        source_path: None,
        target_path: None,
        source_options: Default::default(),
        target_options: Default::default(),
        extra_sources: Vec::new(),
        extra_targets: Vec::new(),
        user_functions: BTreeMap::new(),
        failure_rules: Vec::new(),
        graph: Graph::default(),
        root: Scope {
            construction: ScopeConstruction::CopyCurrentSource,
            ..Scope::default()
        },
    };

    let program = lower(&project).expect("whole current source group copy lowers");
    assert_eq!(
        program.root.construction,
        crate::TargetConstruction::CopyCurrentSource
    );
    assert!(program.expressions.is_empty());
}

#[test]
fn lowers_copy_current_source_with_dynamic_target_paths() {
    let source = SchemaNode::group("Source", vec![scalar("Value")]).repeating();
    let mut target = source.clone();
    target.name = "Target".into();
    let mut root = Scope {
        iteration: ScopeIteration::Source(Vec::new()),
        construction: ScopeConstruction::CopyCurrentSource,
        ..Scope::default()
    };
    assert!(root.set_output_path(Some(1)));
    let project = Project {
        execution_contract: None,
        source,
        target,
        source_path: None,
        target_path: None,
        source_options: Default::default(),
        target_options: Default::default(),
        extra_sources: Vec::new(),
        extra_targets: Vec::new(),
        user_functions: BTreeMap::new(),
        failure_rules: Vec::new(),
        graph: Graph {
            nodes: BTreeMap::from([(
                1,
                Node::Const {
                    value: Value::String("item.xml".into()),
                },
            )]),
        },
        root,
    };

    let program = lower(&project).expect("dynamic document output is portable");
    let dynamic = program
        .root
        .iteration
        .as_ref()
        .and_then(IterationPlan::dynamic_document_iteration)
        .expect("dynamic iteration is retained");
    assert_eq!(dynamic.output_path(), 1);
    assert_eq!(
        program.root.construction,
        crate::TargetConstruction::CopyCurrentSource
    );
}

#[test]
fn unused_unsupported_nodes_do_not_block_lowering() {
    let mut project = supported_project();
    project.graph.nodes.extend([
        (
            90,
            Node::Const {
                value: Value::String("unused".into()),
            },
        ),
        (
            91,
            Node::Const {
                value: Value::String("not a FlexText layout".into()),
            },
        ),
        (
            92,
            Node::Const {
                value: Value::String("not a field path".into()),
            },
        ),
        (
            99,
            Node::Call {
                function: "flextext_parse_field".into(),
                args: vec![90, 91, 92],
            },
        ),
    ]);

    let program = lower(&project).expect("unreachable nodes are outside the generated program");

    assert_eq!(
        program
            .expressions
            .iter()
            .map(|node| node.id)
            .collect::<Vec<_>>(),
        vec![10, 20, 30]
    );
}

#[test]
fn reports_each_reachable_unsupported_function_by_name() {
    let mut project = supported_project();
    project.graph.nodes.insert(
        40,
        Node::Call {
            function: "flextext_parse_field".into(),
            args: vec![10, 20, 30],
        },
    );
    project.root.bindings[0].node = 40;

    let diagnostics = lower(&project)
        .expect_err("flextext_parse_field is outside the portable call whitelist")
        .into_diagnostics();

    assert_eq!(
        diagnostics,
        vec![Diagnostic::UnsupportedFunction {
            node: 40,
            function: "flextext_parse_field".into(),
        }]
    );
    assert_eq!(
        diagnostics[0].to_string(),
        "graph node 40: code generation does not support function `flextext_parse_field`"
    );
}

#[test]
fn scalar_call_whitelist_is_closed_and_name_addressable() {
    let expected = [
        "and",
        "or",
        "not",
        "exists",
        "is_empty",
        "starts_with",
        "ends_with",
        "contains",
        "matches",
        "match_pattern",
        "replace",
        "replace_literal",
        "concat",
        "upper",
        "lower",
        "normalize_space",
        "trim",
        "left",
        "right",
        "left_trim",
        "right_trim",
        "length",
        "substring_before",
        "substring_after",
        "translate",
        "string",
        "is_numeric",
        "to_number",
        "decimal_from_nullable_text",
        "boolean",
        "positive",
        "floor",
        "create_guid",
        "random",
        "json_parse_field",
        "json_parse_object_exists",
        "json_parse_array_length",
        "json_parse_array_field",
        "json_serialize_object",
        "format_number",
        "substitute_missing",
        "substitute_missing_with_xml_nil",
        "is_xml_nil",
        "get_folder",
        "remove_folder",
        "get_fileext",
        "resolve_filepath",
        "substring",
        "sql_like",
        "pad_string_left",
        "pad_string_right",
        "format_guid_string",
        "isbn10_to_isbn13",
        "round",
        "round_half_ceiling",
        "delay_passthrough",
        "date_from_datetime",
        "year_from_datetime",
        "month_from_datetime",
        "day_from_datetime",
        "weekday",
        "hours_from_datetime",
        "minutes_from_datetime",
        "time_from_datetime",
        "datetime_from_date_and_time",
        "datetime_from_parts",
        "duration_from_parts",
        "coerce_datetime",
        "coerce_float",
        "parse_date",
        "parse_datetime",
        "parse_time",
        "format_date",
        "format_datetime",
        "format_time",
        "datetime_add",
        "edifact_to_datetime",
        "add",
        "subtract",
        "multiply",
        "sqlite_multiply",
        "divide",
        "equal",
        "not_equal",
        "less_than",
        "greater_than",
        "less_or_equal",
        "greater_or_equal",
    ];

    assert_eq!(
        SUPPORTED_SCALAR_CALLS
            .iter()
            .copied()
            .map(ScalarFunction::as_str)
            .collect::<Vec<_>>(),
        expected
    );
    for (name, function) in expected.into_iter().zip(SUPPORTED_SCALAR_CALLS) {
        assert_eq!(ScalarFunction::from_name(name), Some(*function));
    }
    assert_eq!(ScalarFunction::from_name("sleep"), None);
}

#[test]
fn lowers_direct_calls_with_ordered_arguments() {
    let mut project = supported_project();
    project.graph.nodes.insert(
        40,
        Node::Call {
            function: "multiply".into(),
            args: vec![20, 10, 20],
        },
    );
    project.root.bindings[0].node = 40;

    let program = lower(&project).expect("whitelisted calls lower");

    assert_eq!(
        program.expressions,
        vec![
            crate::ExpressionNode {
                id: 10,
                expression: Expression::Const {
                    value: Value::Int(7),
                },
            },
            crate::ExpressionNode {
                id: 20,
                expression: Expression::SourceField {
                    frame: None,
                    path: vec!["First".into()],
                },
            },
            crate::ExpressionNode {
                id: 30,
                expression: Expression::SourceField {
                    frame: None,
                    path: vec!["NestedValue".into()],
                },
            },
            crate::ExpressionNode {
                id: 40,
                expression: Expression::Call {
                    function: ScalarFunction::Multiply,
                    args: vec![20, 10, 20],
                },
            },
        ]
    );
}

#[test]
fn lowers_all_runtime_values_as_dependency_free_expressions() {
    let mut project = supported_project();
    project.graph.nodes = BTreeMap::from([
        (
            1,
            Node::RuntimeValue {
                value: mapping::RuntimeValue::MappingFilePath,
            },
        ),
        (
            2,
            Node::RuntimeValue {
                value: mapping::RuntimeValue::MainMappingFilePath,
            },
        ),
        (
            3,
            Node::RuntimeValue {
                value: mapping::RuntimeValue::CurrentDateTime,
            },
        ),
    ]);
    project.root.bindings[0].node = 1;
    project.root.bindings[1].node = 2;
    project.root.children[0].bindings[0].node = 3;

    let program = lower(&project).expect("runtime values are portable host inputs");

    assert_eq!(
        program
            .expressions
            .iter()
            .map(|node| (&node.expression, node.id))
            .collect::<Vec<_>>(),
        vec![
            (
                &Expression::RuntimeValue {
                    value: crate::RuntimeValue::MappingFilePath,
                },
                1,
            ),
            (
                &Expression::RuntimeValue {
                    value: crate::RuntimeValue::MainMappingFilePath,
                },
                2,
            ),
            (
                &Expression::RuntimeValue {
                    value: crate::RuntimeValue::CurrentDateTime,
                },
                3,
            ),
        ]
    );
}

#[test]
fn lowers_typed_runtime_parameters_as_dependency_free_expressions() {
    let mut project = supported_project();
    project.graph.nodes.insert(
        10,
        Node::RuntimeParameter {
            name: "control_number".into(),
            ty: ScalarType::Int,
            preview: None,
        },
    );
    project.graph.nodes.insert(
        20,
        Node::RuntimeParameter {
            name: "correlation_id".into(),
            ty: ScalarType::String,
            preview: None,
        },
    );

    let program = lower(&project).expect("runtime parameters are portable host inputs");

    assert_eq!(
        program
            .expressions
            .iter()
            .filter_map(|node| match &node.expression {
                expression @ Expression::RuntimeParameter { .. } => {
                    Some((expression, node.id))
                }
                _ => None,
            })
            .collect::<Vec<_>>(),
        vec![
            (
                &Expression::RuntimeParameter {
                    name: "control_number".into(),
                    ty: ScalarType::Int,
                },
                10,
            ),
            (
                &Expression::RuntimeParameter {
                    name: "correlation_id".into(),
                    ty: ScalarType::String,
                },
                20,
            ),
        ]
    );
}

#[test]
fn optional_runtime_parameter_default_is_a_validated_graph_dependency() {
    let mut project = supported_project();
    project.graph.nodes.insert(
        40,
        Node::Const {
            value: Value::String("7".into()),
        },
    );
    project.graph.nodes.insert(
        41,
        Node::RuntimeParameterDefault {
            name: "control".into(),
            ty: ScalarType::Int,
            default: 40,
            preview: None,
        },
    );
    project.root.bindings[0].node = 41;
    let mut program = lower(&project).expect("optional default lowers with its expression");
    assert!(validate_program(&program).is_ok());
    assert!(program.expressions.iter().any(|expression| {
        expression.id == 41
            && expression.expression
                == Expression::RuntimeParameterDefault {
                    name: "control".into(),
                    ty: ScalarType::Int,
                    default: 40,
                }
    }));

    program.expressions.retain(|expression| expression.id != 40);
    assert_eq!(
        validate_program(&program),
        Err(ProgramValidationError::MissingDependency {
            node: 41,
            dependency: 40,
        })
    );
}

#[test]
fn lowering_ignores_raw_preview_metadata_for_required_and_default_inputs() {
    let mut project = supported_project();
    project.graph.nodes.insert(
        40,
        Node::RuntimeParameter {
            name: "default_input".into(),
            ty: ScalarType::String,
            preview: None,
        },
    );
    project.graph.nodes.insert(
        41,
        Node::RuntimeParameterDefault {
            name: "control".into(),
            ty: ScalarType::String,
            default: 40,
            preview: None,
        },
    );
    project.root.bindings[0].node = 41;
    let normal = lower(&project).unwrap();
    for (node, lexical) in [
        (40, ""),
        (41, "a preview cannot become a generated default"),
    ] {
        match project.graph.nodes.get_mut(&node).unwrap() {
            Node::RuntimeParameter { preview, .. }
            | Node::RuntimeParameterDefault { preview, .. } => *preview = Some(lexical.into()),
            _ => panic!("host input"),
        }
    }
    assert_eq!(lower(&project).unwrap(), normal);
}

#[test]
fn nested_calls_and_if_retain_every_dependency_deterministically() {
    let mut project = supported_project();
    project.graph.nodes.extend([
        (
            40,
            Node::Const {
                value: Value::Int(5),
            },
        ),
        (
            50,
            Node::Call {
                function: "add".into(),
                args: vec![10, 40],
            },
        ),
        (
            60,
            Node::Call {
                function: "greater_than".into(),
                args: vec![10, 40],
            },
        ),
        (
            70,
            Node::If {
                condition: 60,
                then: 50,
                else_: 10,
            },
        ),
    ]);
    project.root.bindings[0].node = 70;

    let first = lower(&project).expect("nested supported expressions lower");
    let second = lower(&project).expect("lowering is deterministic");

    assert_eq!(first, second);
    assert_eq!(
        first
            .expressions
            .iter()
            .map(|node| node.id)
            .collect::<Vec<_>>(),
        vec![10, 20, 30, 40, 50, 60, 70]
    );
    assert!(matches!(
        first.expressions[4].expression,
        Expression::Call {
            function: ScalarFunction::Add,
            ref args,
        } if args == &[10, 40]
    ));
    assert!(matches!(
        first.expressions[5].expression,
        Expression::Call {
            function: ScalarFunction::GreaterThan,
            ref args,
        } if args == &[10, 40]
    ));
    assert!(matches!(
        first.expressions[6].expression,
        Expression::If {
            condition: 60,
            then: 50,
            else_: 10,
        }
    ));
}

#[test]
fn lowers_ordered_value_maps_without_normalizing_rows_or_defaults() {
    let mut project = supported_project();
    project.graph.nodes.insert(
        40,
        Node::ValueMap {
            input: 10,
            input_type: Some(ScalarType::Float),
            table: vec![
                (Value::Float(7.0), Value::String("first".into())),
                (Value::Float(7.0), Value::String("second".into())),
                (Value::Null, Value::Float(f64::INFINITY)),
            ],
            default: Some(Value::xml_nil()),
        },
    );
    project.root.bindings[0].node = 40;

    let program = lower(&project).expect("value maps are portable expressions");

    assert!(matches!(
        program.expressions.last().map(|node| &node.expression),
        Some(Expression::ValueMap {
            input: 10,
            input_type: Some(ScalarType::Float),
            table,
            default: Some(Value::XmlNil(_)),
        }) if table.len() == 3
            && table[0] == (Value::Float(7.0), Value::String("first".into()))
            && table[1] == (Value::Float(7.0), Value::String("second".into()))
            && matches!(table[2].1, Value::Float(value) if value.is_infinite())
    ));
}

#[test]
fn lowers_primary_source_lookups_with_only_the_match_dependency() {
    let mut project = supported_project();
    project.source = SchemaNode::group(
        "Source",
        vec![
            scalar("First"),
            scalar("NestedValue"),
            scalar("Needle"),
            SchemaNode::group("Catalog", vec![scalar("Code"), scalar("Label")]).repeating(),
        ],
    );
    project.graph.nodes.insert(
        10,
        Node::SourceField {
            path: vec!["Needle".into()],
            frame: None,
        },
    );
    project.graph.nodes.insert(
        40,
        Node::Lookup {
            collection: vec!["Catalog".into()],
            key: vec!["Code".into()],
            matches: 10,
            value: vec!["Label".into()],
        },
    );
    project.root.bindings[1].node = 40;

    let program = lower(&project).expect("primary-source lookups are portable expressions");

    assert!(matches!(
        program.expressions.last().map(|node| &node.expression),
        Some(Expression::Lookup {
            collection,
            key,
            matches: 10,
            value,
        }) if collection == &["Catalog"] && key == &["Code"] && value == &["Label"]
    ));
    assert_eq!(
        program
            .expressions
            .iter()
            .map(|node| node.id)
            .collect::<Vec<_>>(),
        vec![10, 30, 40]
    );
}

#[test]
fn lowers_dynamic_source_fields_with_only_the_key_dependency() {
    let mut project = supported_project();
    let Some(properties) =
        SchemaNode::group("Properties", Vec::new()).with_dynamic_fields(scalar("*"))
    else {
        panic!("a group schema accepts dynamic fields");
    };
    project.source = SchemaNode::group(
        "Source",
        vec![
            scalar("First"),
            scalar("Second"),
            scalar("NestedValue"),
            properties,
        ],
    );
    project.graph.nodes.insert(
        40,
        Node::DynamicSourceField {
            object: vec!["Properties".into()],
            frame: None,
            key: 50,
        },
    );
    project.graph.nodes.insert(
        50,
        Node::Const {
            value: Value::String("selected".into()),
        },
    );
    project.root.bindings[1].node = 40;

    let program = lower(&project).expect("open source-object reads are portable expressions");

    assert!(matches!(
        program.expressions.iter().find(|node| node.id == 40),
        Some(crate::ExpressionNode {
            expression: Expression::DynamicSourceField {
                object,
                frame: None,
                key: 50,
            },
            ..
        }) if object == &["Properties"]
    ));
    assert_eq!(
        program
            .expressions
            .iter()
            .map(|node| node.id)
            .collect::<Vec<_>>(),
        vec![10, 30, 40, 50]
    );
}

#[test]
fn preserves_non_finite_constant_bits_during_shared_lowering() {
    let mut project = supported_project();
    project.graph.nodes.insert(
        40,
        Node::Const {
            value: Value::Float(f64::INFINITY),
        },
    );
    project.root.bindings[0].node = 40;

    let program = lower(&project).expect("IEEE-754 literals are portable by exact bits");

    assert!(matches!(
        program
            .expressions
            .iter()
            .find(|node| node.id == 40)
            .map(|node| &node.expression),
        Some(Expression::Const {
            value: Value::Float(value)
        }) if value.to_bits() == f64::INFINITY.to_bits()
    ));
}

#[test]
fn converts_engine_validation_failures_before_subset_analysis() {
    let mut project = supported_project();
    project.root.bindings[0].node = 404;

    let diagnostics = lower(&project)
        .expect_err("missing graph references fail validation")
        .into_diagnostics();

    assert!(diagnostics.iter().any(|diagnostic| matches!(
        diagnostic,
        Diagnostic::Validation { message, .. } if message.contains("404")
    )));
}

#[test]
fn lowers_source_iteration_at_the_static_target_path() {
    let mut project = supported_project();
    project.root.children[0].iteration = ScopeIteration::Source(Vec::new());

    let program = lower(&project).expect("source iteration is supported");

    assert_eq!(
        program.root.children[0].iteration,
        Some(IterationPlan::source(Vec::new()))
    );
}

#[test]
fn lowers_complete_source_iteration_controls_and_reachability() {
    let mut project = supported_project();
    project.source = SchemaNode::group(
        "Source",
        vec![
            scalar("First"),
            scalar("Second"),
            scalar("NestedValue"),
            SchemaNode::group(
                "Rows",
                vec![
                    typed_scalar("Keep", ScalarType::Bool),
                    typed_scalar("Score", ScalarType::Int),
                    scalar("Tie"),
                ],
            )
            .repeating(),
        ],
    );
    project.graph.nodes.extend([
        (
            40,
            Node::SourceField {
                path: vec!["Keep".into()],
                frame: None,
            },
        ),
        (
            41,
            Node::SourceField {
                path: vec!["Score".into()],
                frame: None,
            },
        ),
        (
            42,
            Node::SourceField {
                path: vec!["Tie".into()],
                frame: None,
            },
        ),
        (
            43,
            Node::Const {
                value: Value::Int(1),
            },
        ),
        (
            44,
            Node::Const {
                value: Value::Int(2),
            },
        ),
        (
            45,
            Node::Const {
                value: Value::Int(3),
            },
        ),
        (
            46,
            Node::Const {
                value: Value::Int(4),
            },
        ),
        (
            47,
            Node::Const {
                value: Value::Int(5),
            },
        ),
    ]);
    project.root.children[0] = Scope {
        target_field: "Details".into(),
        iteration: ScopeIteration::Source(vec!["Rows".into()]),
        filter: Some(40),
        sort_by: Some(41),
        sort_descending: true,
        sort_then_by: vec![mapping::SortKey {
            node: 42,
            descending: false,
        }],
        sort_filter_order: mapping::SortFilterOrder::FilterThenSort,
        windows: vec![
            mapping::SequenceWindow::SkipFirst { count: 43 },
            mapping::SequenceWindow::First { count: 44 },
            mapping::SequenceWindow::From { position: 45 },
            mapping::SequenceWindow::FromTo {
                first: 46,
                last: 47,
            },
            mapping::SequenceWindow::Last { count: 43 },
        ],
        bindings: vec![MappingBinding {
            target_field: "Value".into(),
            node: 30,
        }],
        ..Scope::default()
    };

    let program = lower(&project).expect("all source iteration controls lower together");
    assert_eq!(
        program
            .expressions
            .iter()
            .map(|node| node.id)
            .collect::<Vec<_>>(),
        vec![10, 20, 30, 40, 41, 42, 43, 44, 45, 46, 47]
    );
    assert_eq!(
        program.root.children[0].iteration,
        Some(crate::IterationPlan::new(
            crate::SourceIteration::new(vec!["Rows".into()]),
            Some(40),
            Some(crate::SortPlan::new(
                crate::SortKey {
                    expression: 41,
                    descending: true,
                },
                vec![crate::SortKey {
                    expression: 42,
                    descending: false,
                }],
                crate::SortFilterOrder::FilterThenSort,
            )),
            vec![
                crate::SequenceWindow::SkipFirst { count: 43 },
                crate::SequenceWindow::First { count: 44 },
                crate::SequenceWindow::From { position: 45 },
                crate::SequenceWindow::FromTo {
                    first: 46,
                    last: 47,
                },
                crate::SequenceWindow::Last { count: 43 },
            ],
            crate::IterationOutput::Repeated,
        ))
    );
}

#[test]
fn lowers_framed_fields_positions_and_filter_dependencies() {
    let mut project = supported_project();
    project.source = SchemaNode::group(
        "Source",
        vec![
            scalar("First"),
            scalar("Second"),
            scalar("NestedValue"),
            SchemaNode::group(
                "Rows",
                vec![scalar("Name"), typed_scalar("Keep", ScalarType::Bool)],
            )
            .repeating(),
        ],
    );
    project.target = SchemaNode::group(
        "Target",
        vec![
            typed_scalar("SecondOut", ScalarType::Int).repeating(),
            scalar("FirstOut"),
            SchemaNode::group(
                "Details",
                vec![
                    scalar("Value"),
                    typed_scalar("Position", ScalarType::Int),
                    typed_scalar("InnerPosition", ScalarType::Int),
                ],
            )
            .repeating(),
        ],
    );
    project.graph.nodes.extend([
        (
            40,
            Node::SourceField {
                path: vec!["Name".into()],
                frame: Some(vec!["Rows".into()]),
            },
        ),
        (
            41,
            Node::Position {
                collection: vec!["Rows".into()],
            },
        ),
        (
            42,
            Node::SourceField {
                path: vec!["Keep".into()],
                frame: Some(vec!["Rows".into()]),
            },
        ),
        (
            43,
            Node::Const {
                value: Value::Bool(true),
            },
        ),
        (
            44,
            Node::Call {
                function: "equal".into(),
                args: vec![42, 43],
            },
        ),
        (
            45,
            Node::Position {
                collection: Vec::new(),
            },
        ),
    ]);
    project.root.children[0] = Scope {
        target_field: "Details".into(),
        iteration: ScopeIteration::Source(vec!["Rows".into()]),
        filter: Some(44),
        bindings: vec![
            MappingBinding {
                target_field: "Value".into(),
                node: 40,
            },
            MappingBinding {
                target_field: "Position".into(),
                node: 41,
            },
            MappingBinding {
                target_field: "InnerPosition".into(),
                node: 45,
            },
        ],
        ..Scope::default()
    };

    let program = lower(&project).expect("framed fields, positions, and source filters lower");
    let details = &program.root.children[0];

    assert_eq!(
        program
            .expressions
            .iter()
            .map(|node| node.id)
            .collect::<Vec<_>>(),
        vec![10, 20, 40, 41, 42, 43, 44, 45]
    );
    assert_eq!(
        details.iteration,
        Some(IterationPlan::new(
            crate::SourceIteration::new(vec!["Rows".into()]),
            Some(44),
            None,
            Vec::new(),
            crate::IterationOutput::Repeated,
        ))
    );
    assert_eq!(
        program.expressions[2],
        crate::ExpressionNode {
            id: 40,
            expression: Expression::SourceField {
                frame: Some(vec!["Rows".into()]),
                path: vec!["Name".into()],
            },
        }
    );
    assert_eq!(
        program.expressions[3],
        crate::ExpressionNode {
            id: 41,
            expression: Expression::Position {
                collection: vec!["Rows".into()],
            },
        }
    );
    assert_eq!(
        program.expressions[6],
        crate::ExpressionNode {
            id: 44,
            expression: Expression::Call {
                function: ScalarFunction::Equal,
                args: vec![42, 43],
            },
        }
    );
    assert_eq!(
        program.expressions[7],
        crate::ExpressionNode {
            id: 45,
            expression: Expression::Position {
                collection: Vec::new(),
            },
        }
    );
}

#[test]
fn lowers_all_ordinary_aggregate_inputs_without_ignored_state() {
    use mapping::AggregateOp;

    let mut project = supported_project();
    project.source = SchemaNode::group(
        "Source",
        vec![
            SchemaNode::group(
                "Rows",
                vec![typed_scalar("Amount", ScalarType::Int), scalar("Label")],
            )
            .repeating(),
        ],
    );
    project.target = SchemaNode::group(
        "Target",
        vec![
            typed_scalar("Direct", ScalarType::Int),
            typed_scalar("Computed", ScalarType::Int),
            scalar("Joined"),
        ],
    );
    project.graph.nodes = BTreeMap::from([
        (
            1,
            Node::Aggregate {
                function: AggregateOp::Sum,
                collection: vec!["Rows".into()],
                value: vec!["Amount".into()],
                expression: None,
                arg: None,
            },
        ),
        (
            2,
            Node::SourceField {
                frame: Some(vec!["Rows".into()]),
                path: vec!["Amount".into()],
            },
        ),
        (
            3,
            Node::Const {
                value: Value::Int(2),
            },
        ),
        (
            4,
            Node::Call {
                function: "multiply".into(),
                args: vec![2, 3],
            },
        ),
        (
            5,
            Node::Aggregate {
                function: AggregateOp::Sum,
                collection: vec!["Rows".into()],
                value: vec!["ignored".into()],
                expression: Some(4),
                arg: None,
            },
        ),
        (
            6,
            Node::Const {
                value: Value::String(" | ".into()),
            },
        ),
        (
            7,
            Node::Aggregate {
                function: AggregateOp::Join,
                collection: vec!["Rows".into()],
                value: vec!["Label".into()],
                expression: None,
                arg: Some(6),
            },
        ),
    ]);
    project.root = Scope {
        bindings: vec![
            MappingBinding {
                target_field: "Direct".into(),
                node: 1,
            },
            MappingBinding {
                target_field: "Computed".into(),
                node: 5,
            },
            MappingBinding {
                target_field: "Joined".into(),
                node: 7,
            },
        ],
        ..Scope::default()
    };

    let program = lower(&project).expect("ordinary aggregates lower");

    assert_eq!(
        program
            .expressions
            .iter()
            .map(|expression| expression.id)
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5, 6, 7]
    );
    assert_eq!(
        program.expressions[0].expression,
        Expression::Aggregate {
            function: crate::AggregateFunction::Sum,
            collection: vec!["Rows".into()],
            value: crate::AggregateValue::Path(vec!["Amount".into()]),
            arg: None,
        }
    );
    assert_eq!(
        program.expressions[4].expression,
        Expression::Aggregate {
            function: crate::AggregateFunction::Sum,
            collection: vec!["Rows".into()],
            value: crate::AggregateValue::Expression(4),
            arg: None,
        }
    );
    assert_eq!(
        program.expressions[6].expression,
        Expression::Aggregate {
            function: crate::AggregateFunction::Join,
            collection: vec!["Rows".into()],
            value: crate::AggregateValue::Path(vec!["Label".into()]),
            arg: Some(6),
        }
    );
}

#[test]
fn rejects_filters_without_iteration_before_subset_lowering() {
    let mut project = supported_project();
    project.graph.nodes.insert(
        40,
        Node::Const {
            value: Value::Bool(true),
        },
    );
    project.root.filter = Some(40);

    let diagnostics = lower(&project)
        .expect_err("filters require engine-valid iteration")
        .into_diagnostics();

    assert_eq!(
        diagnostics,
        vec![Diagnostic::Validation {
            location: "root scope".into(),
            message: "filter has no iterated source".into(),
        }]
    );
}

mod xml_mixed_named_outputs;

fn owned_source_test_node(position: bool) -> Node {
    if position {
        Node::OwnedPosition(mapping::OwnedPosition {
            owner: mapping::SourceOwner::Primary,
            collection: Some(vec![]),
        })
    } else {
        Node::OwnedSourceField(mapping::OwnedSourceField {
            source: mapping::OwnedSourceRef {
                owner: mapping::SourceOwner::Primary,
                path: vec!["First".into()],
            },
            frame: None,
        })
    }
}

#[test]
fn owned_lowering_is_closed_only_at_existing_reachable_visits() {
    for (position, kind) in [
        (false, crate::UnsupportedNodeKind::OwnedSourceField),
        (true, crate::UnsupportedNodeKind::OwnedPosition),
    ] {
        let mut project = supported_project();
        project
            .graph
            .nodes
            .insert(99, owned_source_test_node(position));
        assert!(engine::validate(&project).is_empty());
        let program = lower(&project).unwrap();
        assert!(
            !program
                .expressions
                .iter()
                .any(|expression| expression.id == 99)
        );
        project.root.bindings[1].node = 99;
        let result = lower(&project);
        eprintln!("A-V07 reached project={project:#?} lower={result:#?}");
        let program = result.unwrap();
        let actual = &program
            .expressions
            .iter()
            .find(|node| node.id == 99)
            .unwrap()
            .expression;
        match (position, actual) {
            (false, Expression::OwnedSourceField(field)) => assert_eq!(
                field,
                &mapping::OwnedSourceField {
                    source: mapping::OwnedSourceRef {
                        owner: mapping::SourceOwner::Primary,
                        path: vec!["First".into()]
                    },
                    frame: None
                }
            ),
            (true, Expression::OwnedPosition(position)) => assert_eq!(
                position,
                &mapping::OwnedPosition {
                    owner: mapping::SourceOwner::Primary,
                    collection: Some(vec![])
                }
            ),
            _ => panic!("exact retained owned kind {kind:?}: {actual:?}"),
        }
        let gate = crate::validate_owned_emission(&program);
        eprintln!("A-V07 complete closed gate={gate:#?}");
        let query = if position {
            crate::OwnedSourceDiagnosticRequest::Position {
                owner: crate::OwnedSourceDiagnosticOwner::Primary,
                collection: Some(vec![]),
            }
        } else {
            crate::OwnedSourceDiagnosticRequest::Field {
                owner: crate::OwnedSourceDiagnosticOwner::Primary,
                path: vec!["First".into()],
                frame: None,
            }
        };
        assert_eq!(
            gate,
            Err(ProgramValidationError::OwnedSource {
                diagnostic: crate::OwnedSourceDiagnostic::Capability {
                    location: crate::OwnedSourceDiagnosticLocation::Expression {
                        namespace: crate::OwnedSourceNamespace::Main,
                        node: 99,
                        scope: None
                    },
                    request: Some(query),
                    reason: crate::OwnedSourceCapabilityReason::UnsupportedBasicContext,
                    origin: crate::OwnedSourceCapabilityOrigin::RetainedExpression {
                        namespace: crate::OwnedSourceNamespace::Main,
                        node: 99
                    },
                }
                .into()
            })
        );
    }
}

#[test]
fn owned_lowering_called_function_and_dynamic_path_roots_preserve_namespace() {
    let mut project = supported_project();
    let id = mapping::FunctionId::new(7);
    project.user_functions.insert(
        id,
        mapping::UserFunction {
            library: "tests".into(),
            name: "owned_source".into(),
            description: None,
            parameters: vec![],
            output_name: "value".into(),
            output_type: ScalarType::String,
            body: Graph {
                nodes: BTreeMap::from([
                    (
                        20,
                        Node::Const {
                            value: Value::String("dead owner".into()),
                        },
                    ),
                    (99, owned_source_test_node(false)),
                ]),
            },
            output: 20,
        },
    );
    project.graph.nodes.insert(
        40,
        Node::UserFunctionCall {
            function: id,
            args: vec![],
        },
    );
    project.root.bindings[1].node = 40;
    assert!(lower(&project).is_ok());
    project.user_functions.get_mut(&id).unwrap().output = 99;
    let result = lower(&project);
    eprintln!("A516 called function complete project={project:#?} result={result:#?}");
    assert_eq!(
        result.unwrap_err().diagnostics(),
        [Diagnostic::OwnedSource {
            diagnostic: crate::OwnedSourceDiagnostic::Capability {
                location: crate::OwnedSourceDiagnosticLocation::Expression {
                    namespace: crate::OwnedSourceNamespace::Function(id),
                    node: 99,
                    scope: None
                },
                request: Some(crate::OwnedSourceDiagnosticRequest::Field {
                    owner: crate::OwnedSourceDiagnosticOwner::Primary,
                    path: vec!["First".into()],
                    frame: None
                }),
                reason: crate::OwnedSourceCapabilityReason::IsolatedFunction,
                origin: crate::OwnedSourceCapabilityOrigin::FunctionBody { function: id },
            }
            .into()
        }]
    );
    project.root.bindings[1].node = 20;
    assert!(lower(&project).is_ok());
    project.extra_sources.push(mapping::NamedSource {
        name: "UnusedDynamic".into(),
        path: "unused.json".into(),
        schema: SchemaNode::group("Other", vec![scalar("Value")]),
        options: Default::default(),
        dynamic_path: Some(mapping::DynamicSourcePath::legacy(99, vec![])),
    });
    project
        .graph
        .nodes
        .insert(99, owned_source_test_node(false));
    // Lowering deliberately roots every stored dynamic path, unlike engine demand.
    let result = lower(&project);
    eprintln!("A516 stored dynamic complete project={project:#?} result={result:#?}");
    assert_eq!(
        result.unwrap_err().diagnostics(),
        [Diagnostic::OwnedSource {
            diagnostic: crate::OwnedSourceDiagnostic::Capability {
                location: crate::OwnedSourceDiagnosticLocation::Expression {
                    namespace: crate::OwnedSourceNamespace::Main,
                    node: 99,
                    scope: None
                },
                request: Some(crate::OwnedSourceDiagnosticRequest::Field {
                    owner: crate::OwnedSourceDiagnosticOwner::Primary,
                    path: vec!["First".into()],
                    frame: None
                }),
                reason: crate::OwnedSourceCapabilityReason::DynamicLoader,
                origin: crate::OwnedSourceCapabilityOrigin::DynamicSource {
                    index: 0,
                    name: "UnusedDynamic".into()
                },
            }
            .into()
        }]
    );
}

#[test]
fn owned_metadata_is_not_a_new_reachability_edge() {
    let mut project = supported_project();
    project.root.bindings.truncate(1);
    project.root.bindings[0].node = 40;
    project.root.children.clear();
    project
        .graph
        .nodes
        .insert(99, owned_source_test_node(false));
    project.graph.nodes.insert(
        41,
        Node::Const {
            value: Value::String(r#"["Value"]"#.into()),
        },
    );
    project.graph.nodes.insert(
        40,
        Node::Call {
            function: "flextext_parse_field".into(),
            args: vec![20, 99, 41],
        },
    );
    let metadata_only_project = project.clone();
    let metadata_only_result = lower(&metadata_only_project);
    let runtime_input_reachable =
        crate::lower::owned_test_reachable_nodes(&metadata_only_project.graph, [40]);
    let explicit_roots_reachable =
        crate::lower::owned_test_reachable_nodes(&metadata_only_project.graph, [40, 99]);
    project.root.bindings.push(MappingBinding {
        target_field: "FirstOut".into(),
        node: 99,
    });
    let runtime_bound_result = lower(&project);
    eprintln!(
        "A-V metadata-only complete Project={metadata_only_project:#?} Result={metadata_only_result:#?} runtime-input reachable={runtime_input_reachable:#?} explicit-roots reachable={explicit_roots_reachable:#?}; runtime-bound complete Project={project:#?} Result={runtime_bound_result:#?}"
    );
    assert!(runtime_input_reachable.contains(&20));
    assert!(!runtime_input_reachable.contains(&99));
    assert!(!runtime_input_reachable.contains(&41));
    assert!(explicit_roots_reachable.contains(&99));
    // The nonliteral layout descriptor keeps the old exact function refusal.
    // Binding the now-supported owned field adds no obsolete node refusal.
    let expected = [Diagnostic::UnsupportedFunction {
        node: 40,
        function: "flextext_parse_field".into(),
    }];
    assert_eq!(metadata_only_result.unwrap_err().diagnostics(), &expected);
    assert_eq!(runtime_bound_result.unwrap_err().diagnostics(), &expected);
}

#[test]
fn lower_document_with_runs_host_format_validators() {
    struct RejectPrimaryEdi;

    impl crate::FormatValidator for RejectPrimaryEdi {
        fn validate_primary_document(
            &self,
            _document: &mapping::DocumentProject,
            issues: &mut Vec<::validate::ValidationIssue>,
        ) {
            issues.push(::validate::ValidationIssue::new(
                "target EDI boundary",
                "rejected by host validator",
            ));
        }
    }

    let mut project = supported_project();
    project.source_options.edi_kind = Some(mapping::EdiBoundaryKind::X12);
    project.target_options.edi_kind = Some(mapping::EdiBoundaryKind::X12);
    project.graph.nodes.insert(
        99,
        Node::Const {
            value: Value::String("input.x12".into()),
        },
    );
    let document = mapping::DocumentProject::new(project, mapping::PrimarySourcePlan::new(99));
    assert!(crate::lower_document(&document).is_ok());

    static VALIDATORS: &[&dyn crate::FormatValidator] = &[&RejectPrimaryEdi];
    let error =
        crate::lower_document_with(&document, crate::FormatValidationRegistry::new(VALIDATORS))
            .expect_err("host validator issue should reject lowering");
    assert!(matches!(
        error,
        crate::DocumentLowerError::Mapping(ref lower_error)
            if lower_error.diagnostics()
                == [Diagnostic::Validation {
                    location: "target EDI boundary".into(),
                    message: "rejected by host validator".into(),
                }]
    ));
}

mod owned_collection;

mod owned_join;

mod owned_join_aggregates;

mod owned_basic;

mod basic_owned_emission;
