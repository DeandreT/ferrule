use std::num::NonZeroU32;

use mapping::{
    DelimitedDialect, DelimitedRecordField, FixedWidthRecordField, FlexCommand, FlexLineEnding,
    FlexTextLayout, Node,
};

use crate::DelimitedTextField;

use super::*;

#[test]
fn lowers_exact_numeric_and_delay_scalar_calls() {
    let cases = [
        ("trim", ScalarFunction::Trim, vec![20]),
        ("left", ScalarFunction::Left, vec![20, 10]),
        ("right", ScalarFunction::Right, vec![20, 10]),
        ("upper", ScalarFunction::Upper, vec![20]),
        ("lower", ScalarFunction::Lower, vec![20]),
        ("matches", ScalarFunction::Matches, vec![20, 20]),
        ("match_pattern", ScalarFunction::MatchPattern, vec![20, 20]),
        ("replace", ScalarFunction::Replace, vec![20, 20, 20]),
        (
            "replace_literal",
            ScalarFunction::ReplaceLiteral,
            vec![20, 20, 20],
        ),
        ("translate", ScalarFunction::Translate, vec![20, 20, 20]),
        ("is_numeric", ScalarFunction::IsNumeric, vec![20]),
        ("to_number", ScalarFunction::ToNumber, vec![20]),
        ("create_guid", ScalarFunction::CreateGuid, vec![]),
        ("random", ScalarFunction::Random, vec![]),
        (
            "format_guid_string",
            ScalarFunction::FormatGuidString,
            vec![20],
        ),
        (
            "json_parse_field",
            ScalarFunction::JsonParseField,
            vec![20, 20, 20],
        ),
        (
            "json_parse_object_exists",
            ScalarFunction::JsonParseObjectExists,
            vec![20, 20, 20],
        ),
        (
            "json_serialize_object",
            ScalarFunction::JsonSerializeObject,
            vec![20, 20, 20],
        ),
        (
            "json_parse_array_length",
            ScalarFunction::JsonParseArrayLength,
            vec![20, 20, 20],
        ),
        (
            "json_parse_array_field",
            ScalarFunction::JsonParseArrayField,
            vec![20, 20, 20, 20, 10],
        ),
        ("format_number", ScalarFunction::FormatNumber, vec![10, 20]),
        (
            "round_half_ceiling",
            ScalarFunction::RoundHalfCeiling,
            vec![10, 10],
        ),
        (
            "substitute_missing_with_xml_nil",
            ScalarFunction::SubstituteMissingWithXmlNil,
            vec![20],
        ),
        ("get_fileext", ScalarFunction::GetFileext, vec![20]),
        ("weekday", ScalarFunction::Weekday, vec![20]),
        (
            "delay_passthrough",
            ScalarFunction::DelayPassthrough,
            vec![20, 10],
        ),
    ];

    for (index, (name, expected, args)) in cases.into_iter().enumerate() {
        let node = 40 + index as u32;
        let mut project = supported_project();
        project.graph.nodes.insert(
            node,
            Node::Call {
                function: name.to_string(),
                args: args.clone(),
            },
        );
        project.root.bindings[0].node = node;

        let program = lower(&project).expect("the exact scalar call is portable");
        let expression = program
            .expressions
            .iter()
            .find(|expression| expression.id == node)
            .expect("reachable call is retained");
        assert_eq!(
            expression.expression,
            Expression::Call {
                function: expected,
                args,
            }
        );
    }
}

#[test]
fn newly_supported_names_are_closed_and_canonical() {
    for (name, expected) in [
        ("trim", ScalarFunction::Trim),
        ("left", ScalarFunction::Left),
        ("right", ScalarFunction::Right),
        ("upper", ScalarFunction::Upper),
        ("lower", ScalarFunction::Lower),
        ("matches", ScalarFunction::Matches),
        ("match_pattern", ScalarFunction::MatchPattern),
        ("replace", ScalarFunction::Replace),
        ("replace_literal", ScalarFunction::ReplaceLiteral),
        ("translate", ScalarFunction::Translate),
        ("is_numeric", ScalarFunction::IsNumeric),
        ("to_number", ScalarFunction::ToNumber),
        ("create_guid", ScalarFunction::CreateGuid),
        ("random", ScalarFunction::Random),
        ("format_guid_string", ScalarFunction::FormatGuidString),
        ("json_parse_field", ScalarFunction::JsonParseField),
        (
            "json_parse_object_exists",
            ScalarFunction::JsonParseObjectExists,
        ),
        ("json_serialize_object", ScalarFunction::JsonSerializeObject),
        (
            "json_parse_array_length",
            ScalarFunction::JsonParseArrayLength,
        ),
        (
            "json_parse_array_field",
            ScalarFunction::JsonParseArrayField,
        ),
        ("format_number", ScalarFunction::FormatNumber),
        ("round_half_ceiling", ScalarFunction::RoundHalfCeiling),
        (
            "substitute_missing_with_xml_nil",
            ScalarFunction::SubstituteMissingWithXmlNil,
        ),
        ("get_fileext", ScalarFunction::GetFileext),
        ("weekday", ScalarFunction::Weekday),
        ("delay_passthrough", ScalarFunction::DelayPassthrough),
    ] {
        assert_eq!(ScalarFunction::from_name(name), Some(expected));
        assert_eq!(expected.as_str(), name);
        assert!(SUPPORTED_SCALAR_CALLS.contains(&expected));
    }

    assert_eq!(ScalarFunction::from_name("sleep"), None);
}

#[test]
fn lowers_literal_delimited_flextext_fields_to_a_validated_profile() {
    let layout = FlexTextLayout::new(
        "Root",
        FlexCommand::DelimitedRecords {
            name: "Row".into(),
            dialect: DelimitedDialect::new_with_field_separator("*#*", "\r\n", '"', '"')
                .expect("test dialect is valid"),
            fields: vec![
                DelimitedRecordField::new("Name", ScalarType::String).expect("test field is valid"),
                DelimitedRecordField::new("Count", ScalarType::Int).expect("test field is valid"),
            ],
        },
        FlexLineEnding::Crlf,
        false,
    )
    .expect("test layout is valid");
    let layout = serde_json::to_string(&layout).expect("test layout serializes");
    let path = r#"["Row","Count"]"#;
    let mut project = supported_project();
    project.graph.nodes.insert(
        21,
        Node::Const {
            value: Value::String(layout.clone()),
        },
    );
    project.graph.nodes.insert(
        22,
        Node::Const {
            value: Value::String(path.into()),
        },
    );
    project.graph.nodes.insert(
        23,
        Node::Call {
            function: "flextext_parse_field".into(),
            args: vec![20, 21, 22],
        },
    );
    project.root.bindings[0].node = 23;

    let program = lower(&project).expect("literal delimited FlexText projection is portable");
    let expression = program
        .expressions
        .iter()
        .find(|expression| expression.id == 23)
        .expect("projection is reachable");
    assert_eq!(
        expression.expression,
        Expression::DelimitedTextField {
            input: 20,
            parser: DelimitedTextField::from_descriptors(&layout, path)
                .expect("test descriptors are portable"),
        }
    );
}

#[test]
fn lowers_literal_fixed_width_flextext_fields_to_a_validated_profile() {
    let layout = FlexTextLayout::new(
        "Root",
        FlexCommand::FixedWidthRecords {
            name: "Row".into(),
            fields: vec![
                FixedWidthRecordField::new(
                    "Name",
                    ScalarType::String,
                    NonZeroU32::new(12).expect("test width is nonzero"),
                )
                .expect("test field is valid"),
                FixedWidthRecordField::new(
                    "Count",
                    ScalarType::Int,
                    NonZeroU32::new(4).expect("test width is nonzero"),
                )
                .expect("test field is valid"),
            ],
            fill_char: '_',
            record_delimiters: true,
            treat_empty_as_absent: false,
        },
        FlexLineEnding::Lf,
        false,
    )
    .expect("test layout is valid");
    let layout = serde_json::to_string(&layout).expect("test layout serializes");
    let path = r#"["Row","Count"]"#;
    let mut project = supported_project();
    project.graph.nodes.insert(
        21,
        Node::Const {
            value: Value::String(layout.clone()),
        },
    );
    project.graph.nodes.insert(
        22,
        Node::Const {
            value: Value::String(path.into()),
        },
    );
    project.graph.nodes.insert(
        23,
        Node::Call {
            function: "flextext_parse_field".into(),
            args: vec![20, 21, 22],
        },
    );
    project.root.bindings[0].node = 23;

    let program = lower(&project).expect("literal fixed-width FlexText projection is portable");
    let expression = program
        .expressions
        .iter()
        .find(|expression| expression.id == 23)
        .expect("projection is reachable");
    assert_eq!(
        expression.expression,
        Expression::DelimitedTextField {
            input: 20,
            parser: DelimitedTextField::from_descriptors(&layout, path)
                .expect("test descriptors are portable"),
        }
    );
}

#[test]
fn lowers_datetime_composition_calls_without_backend_specific_state() {
    for (index, (name, expected, args)) in [
        (
            "datetime_from_date_and_time",
            ScalarFunction::DatetimeFromDateAndTime,
            vec![10, 20],
        ),
        (
            "datetime_from_parts",
            ScalarFunction::DatetimeFromParts,
            vec![10, 20, 10],
        ),
        (
            "duration_from_parts",
            ScalarFunction::DurationFromParts,
            vec![10, 20, 10],
        ),
        ("coerce_datetime", ScalarFunction::CoerceDatetime, vec![20]),
    ]
    .into_iter()
    .enumerate()
    {
        let node = 60 + index as u32;
        let mut project = supported_project();
        project.graph.nodes.insert(
            node,
            Node::Call {
                function: name.to_string(),
                args: args.clone(),
            },
        );
        project.root.bindings[0].node = node;

        let program = lower(&project).expect("the datetime composition call is portable");
        let expression = program
            .expressions
            .iter()
            .find(|expression| expression.id == node)
            .expect("reachable call is retained");
        assert_eq!(
            expression.expression,
            Expression::Call {
                function: expected,
                args,
            }
        );
    }
}

#[test]
fn lowers_datetime_picture_calls_without_backend_specific_state() {
    for (index, (name, expected)) in [
        ("parse_date", ScalarFunction::ParseDate),
        ("parse_datetime", ScalarFunction::ParseDatetime),
        ("parse_time", ScalarFunction::ParseTime),
        ("format_date", ScalarFunction::FormatDate),
        ("format_datetime", ScalarFunction::FormatDatetime),
        ("format_time", ScalarFunction::FormatTime),
    ]
    .into_iter()
    .enumerate()
    {
        let node = 70 + index as u32;
        let mut project = supported_project();
        project.graph.nodes.insert(
            node,
            Node::Call {
                function: name.to_string(),
                args: vec![10, 20],
            },
        );
        project.root.bindings[0].node = node;

        let program = lower(&project).expect("the datetime picture call is portable");
        let expression = program
            .expressions
            .iter()
            .find(|expression| expression.id == node)
            .expect("reachable call is retained");
        assert_eq!(
            expression.expression,
            Expression::Call {
                function: expected,
                args: vec![10, 20],
            }
        );
        assert_eq!(ScalarFunction::from_name(name), Some(expected));
        assert_eq!(expected.as_str(), name);
    }
}

#[test]
fn lowers_datetime_arithmetic_and_edifact_calls_without_backend_specific_state() {
    for (index, (name, expected, args)) in [
        (
            "datetime_add",
            ScalarFunction::DatetimeAdd,
            vec![10, 20, 10],
        ),
        (
            "edifact_to_datetime",
            ScalarFunction::EdifactToDatetime,
            vec![10, 20],
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let node = 80 + index as u32;
        let mut project = supported_project();
        project.graph.nodes.insert(
            node,
            Node::Call {
                function: name.to_string(),
                args: args.clone(),
            },
        );
        project.root.bindings[0].node = node;

        let program = lower(&project).expect("the date-time scalar call is portable");
        let expression = program
            .expressions
            .iter()
            .find(|expression| expression.id == node)
            .expect("reachable call is retained");
        assert_eq!(
            expression.expression,
            Expression::Call {
                function: expected,
                args,
            }
        );
        assert_eq!(ScalarFunction::from_name(name), Some(expected));
        assert_eq!(expected.as_str(), name);
    }
}
