use super::*;
use ir::ScalarType;

const EXPECTED_DEFAULT: &str = include_str!("fixtures/isa-4010-default.x12");
const EXPECTED_LF: &str = include_str!("fixtures/isa-4010-lf.x12");
const EXPECTED_CUSTOM: &str = include_str!("fixtures/isa-5010-custom.x12");
const EXPECTED_PARTIAL: &str = include_str!("fixtures/isa-4010-partial.x12");
const EXPECTED_AUTOCOMPLETE: &str = include_str!("fixtures/isa-4010-autocomplete.x12");

fn segment(name: &str, values: &[&str]) -> (SchemaNode, (String, Instance)) {
    let names = (1..=values.len())
        .map(|index| format!("{index:02}"))
        .collect::<Vec<_>>();
    (
        SchemaNode::group(
            name,
            names
                .iter()
                .map(|name| SchemaNode::scalar(name, ScalarType::String))
                .collect(),
        ),
        (
            name.into(),
            Instance::Group(
                names
                    .into_iter()
                    .zip(
                        values
                            .iter()
                            .map(|value| Instance::Scalar(Value::String((*value).into()))),
                    )
                    .collect::<Vec<_>>()
                    .into(),
            ),
        ),
    )
}

fn example() -> (SchemaNode, Instance) {
    let pairs = [
        segment(
            "ISA",
            &[
                "00",
                "",
                "00",
                "",
                "ZZ",
                "SENDER-01",
                "ZZ",
                "RECEIVER-01",
                "261009",
                "1030",
                "U",
                "00401",
                "000000321",
                "0",
                "P",
                ":",
            ],
        ),
        segment(
            "GS",
            &[
                "OW",
                "SENDER-01",
                "RECEIVER-01",
                "20261009",
                "1030",
                "00321",
                "X",
                "004010",
            ],
        ),
        segment("ST", &["940", "0009"]),
        segment("W05", &["N", "DEMO-ORDER-0042"]),
        segment("SE", &["3", "0009"]),
        segment("GE", &["1", "00321"]),
        segment("IEA", &["1", "000000321"]),
    ];
    let (schemas, fields): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
    (
        SchemaNode::group("Interchange", schemas),
        Instance::Group(fields.into()),
    )
}

fn change(instance: &mut Instance, segment: &str, element: &str, value: &str) {
    let Instance::Group(fields) = instance else {
        panic!("example root");
    };
    let (_, Instance::Group(elements)) =
        fields.iter_mut().find(|(name, _)| name == segment).unwrap()
    else {
        panic!("example segment");
    };
    let (_, target) = elements
        .iter_mut()
        .find(|(name, _)| name == element)
        .unwrap();
    *target = Instance::Scalar(Value::String(value.into()));
}

static EVIDENCE_USERS: std::sync::Mutex<usize> = std::sync::Mutex::new(0);

/// Held by each test that writes evidence. The last holder removes the default per-process
/// root on drop, including after a panic; `FERRULE_X12_ISA_EVIDENCE_DIR` is retained.
struct EvidenceUse;

impl EvidenceUse {
    fn acquire() -> Self {
        *EVIDENCE_USERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        Self
    }
}

impl Drop for EvidenceUse {
    fn drop(&mut self) {
        let mut users = EVIDENCE_USERS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *users -= 1;
        if *users == 0 && std::env::var_os("FERRULE_X12_ISA_EVIDENCE_DIR").is_none() {
            let _ = std::fs::remove_dir_all(evidence_root());
        }
    }
}

fn evidence_root() -> std::path::PathBuf {
    std::env::var_os("FERRULE_X12_ISA_EVIDENCE_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::env::temp_dir().join(format!("ferrule_native_isa_{}", std::process::id()))
        })
}

fn retain(
    name: &str,
    schema: &SchemaNode,
    instance: &Instance,
    result: &Result<String, EdiFormatError>,
) {
    let root = evidence_root();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join(format!("{name}-input.debug.txt")),
        format!("{schema:#?}\n{instance:#?}\n"),
    )
    .unwrap();
    std::fs::write(
        root.join(format!("{name}-result.debug.txt")),
        format!("{result:#?}\n"),
    )
    .unwrap();
    if let Ok(output) = result {
        std::fs::write(root.join(format!("{name}-output.x12")), output.as_bytes()).unwrap();
    }
}

fn assert_physical_isa(output: &str, element: u8, component: u8, terminator: u8) {
    let bytes = output.as_bytes();
    assert_eq!(&bytes[..3], b"ISA");
    for index in [
        3, 6, 17, 20, 31, 34, 50, 53, 69, 76, 81, 83, 89, 99, 101, 103,
    ] {
        assert_eq!(bytes[index], element, "element delimiter offset {index}");
    }
    assert_eq!(bytes[104], component);
    assert_eq!(bytes[105], terminator);
    assert!(bytes[..106].is_ascii());
}

#[test]
fn complete_isa_unpadded_and_padded_inputs_match_independent_bytes() {
    let _evidence = EvidenceUse::acquire();
    let (schema, mut instance) = example();
    for (name, padded) in [("unpadded-default", false), ("padded-default", true)] {
        if padded {
            change(&mut instance, "ISA", "02", "          ");
            change(&mut instance, "ISA", "04", "          ");
            change(&mut instance, "ISA", "06", "SENDER-01      ");
            change(&mut instance, "ISA", "08", "RECEIVER-01    ");
        }
        let result = to_string(&schema, &instance);
        retain(name, &schema, &instance, &result);
        let output = result.unwrap();
        assert_eq!(output.as_bytes(), EXPECTED_DEFAULT.as_bytes());
        assert_physical_isa(&output, b'*', b':', b'~');
    }
}

#[test]
fn complete_isa_lf_input_and_custom_5010_preserve_selected_syntax() {
    let _evidence = EvidenceUse::acquire();
    let (schema, mut instance) = example();
    change(&mut instance, "ISA", "16", ">");
    let lf = Separators {
        component: '>',
        segment: '\n',
        repetition: None,
        ..Separators::default()
    };
    assert_physical_isa(EXPECTED_LF, b'*', b'>', b'\n');
    let input = from_str(EXPECTED_LF, &schema, false);
    std::fs::create_dir_all(evidence_root()).unwrap();
    std::fs::write(
        evidence_root().join("lf-input-result.debug.txt"),
        format!("{input:#?}\n"),
    )
    .unwrap();
    assert!(input.is_ok());
    let result = to_string_with_separators(&schema, &instance, lf);
    retain("lf-4010", &schema, &instance, &result);
    let output = result.unwrap();
    assert_eq!(output.as_bytes(), EXPECTED_LF.as_bytes());
    assert_physical_isa(&output, b'*', b'>', b'\n');
    change(&mut instance, "ISA", "11", "^");
    change(&mut instance, "ISA", "12", "00501");
    change(&mut instance, "GS", "08", "005010");
    let custom = Separators {
        element: '|',
        component: '>',
        segment: '!',
        repetition: Some('^'),
        release: None,
    };
    let result = to_string_with_syntax(&schema, &instance, custom, Some("00501"));
    retain("custom-5010", &schema, &instance, &result);
    let output = result.unwrap();
    assert_eq!(output.as_bytes(), EXPECTED_CUSTOM.as_bytes());
    assert_physical_isa(&output, b'|', b'>', b'!');
}

#[test]
fn isa11_repetition_starts_at_interchange_version_00402() {
    let (mut schema, _) = example();
    let legacy = EXPECTED_DEFAULT
        .replace("DEMO-ORDER-0042", "LEFT^RIGHT")
        .replace("*004010~", "*005010~");
    let defaults = Separators::default();
    let value = from_str_with_separators(&legacy, &schema, false, Some(defaults)).unwrap();
    assert_eq!(
        value.field("W05").unwrap().field("02").unwrap().as_scalar(),
        Some(&Value::String("LEFT^RIGHT".into()))
    );
    assert_eq!(to_string(&schema, &value).unwrap(), legacy);

    let SchemaKind::Group { children, .. } = &mut schema.kind else {
        unreachable!()
    };
    let SchemaKind::Group { children, .. } = &mut children[3].kind else {
        unreachable!()
    };
    children[1].repeating = true;
    let expected = |version, repetition| {
        EXPECTED_DEFAULT
            .replace("*U*00401*", &format!("*{repetition}*{version}*"))
            .replace("DEMO-ORDER-0042", &format!("LEFT{repetition}RIGHT"))
    };
    // Build the writer input from a control with known repetition support.
    let mut output = from_str(&expected("00501", '^'), &schema, false).unwrap();
    for (version, repetition) in [("00402", '^'), ("00403", '!'), ("00501", '^')] {
        let wire = expected(version, repetition);
        let syntax = Separators {
            repetition: Some(repetition),
            ..defaults
        };
        let found = from_str(&wire, &schema, false).unwrap();
        let with_syntax = from_str_with_separators(&wire, &schema, false, Some(syntax)).unwrap();
        assert_eq!(found, with_syntax);
        assert_eq!(
            found.field("W05").unwrap().field("02"),
            Some(&Instance::Repeated(vec![
                Instance::Scalar(Value::String("LEFT".into())),
                Instance::Scalar(Value::String("RIGHT".into())),
            ])),
        );
        change(&mut output, "ISA", "11", &repetition.to_string());
        change(&mut output, "ISA", "12", version);
        assert_eq!(
            to_string_with_syntax(&schema, &output, syntax, Some(version)).unwrap(),
            wire
        );

        let other = Separators {
            repetition: Some('+'),
            ..defaults
        };
        assert!(matches!(
            from_str_with_separators(&wire, &schema, false, Some(other)),
            Err(EdiFormatError::X12SeparatorMismatch {
                kind: "repetition",
                expected: '+',
                found,
            }) if found == repetition
        ));
        assert!(matches!(
            to_string_with_syntax(&schema, &output, other, Some(version)),
            Err(EdiFormatError::EnvelopeSeparatorMismatch { element, expected: '+', found })
                if element == "11" && found == repetition.to_string()
        ));
        assert!(matches!(
            from_str(&expected(version, 'U'), &schema, false),
            Err(EdiFormatError::InvalidEnvelopeElement { element, value, .. })
                if element == "ISA11" && value == "U"
        ));
        change(&mut output, "ISA", "11", "U");
        assert!(matches!(
            to_string_with_syntax(&schema, &output, syntax, Some(version)),
            Err(EdiFormatError::EnvelopeSeparatorMismatch { element, expected, found })
                if element == "11" && expected == repetition && found == "U"
        ));
    }
}

#[test]
fn fixed_isa11_agreement_starts_at_interchange_version_00402() {
    use mapping::{EdiBoundaryKind, FormatOptions, X12Separators};

    let (mut schema, _) = example();
    let SchemaKind::Group { children, .. } = &mut schema.kind else {
        unreachable!()
    };
    let SchemaKind::Group { children, .. } = &mut children[0].kind else {
        unreachable!()
    };
    children[10].fixed = Some("U".into());
    let mut options = FormatOptions {
        x12_interchange_version: Some("00401".into()),
        x12_separators: Some(X12Separators {
            element: '*',
            component: ':',
            segment: '~',
            repetition: Some('^'),
            release: None,
        }),
        ..FormatOptions::default()
    };
    crate::document::validate(&schema, &options, EdiBoundaryKind::X12).unwrap();
    options.x12_interchange_version = Some("00402".into());
    assert!(matches!(
        crate::document::validate(&schema, &options, EdiBoundaryKind::X12),
        Err(EdiFormatError::UnsupportedSchema(message))
            if message == "fixed ISA11 conflicts with the selected repetition separator"
    ));
}

#[test]
fn complete_isa_refuses_unrepresentable_fields_and_preserves_destination() {
    let _evidence = EvidenceUse::acquire();
    for (name, field, value) in [
        ("authorization-overflow", "02", "ABCDEFGHIJK"),
        ("security-overflow", "04", "ABCDEFGHIJK"),
        ("sender-overflow", "06", "ABCDEFGHIJKLMNOP"),
        ("receiver-overflow", "08", "ABCDEFGHIJKLMNOP"),
        ("qualifier-short", "01", "0"),
        ("qualifier-long", "01", "000"),
        ("date-short", "09", "26100"),
        ("time-short", "10", "103"),
        ("control-short", "13", "321"),
        ("control-missing", "13", ""),
        ("control-long", "13", "0000000321"),
        ("standards-long", "11", "UU"),
        ("sender-unicode", "06", "CAFÉ"),
        ("authorization-unicode", "02", "é"),
        ("sender-control", "06", "ABC\tDEF"),
    ] {
        let (schema, mut instance) = example();
        change(&mut instance, "ISA", field, value);
        let result = to_string(&schema, &instance);
        retain(name, &schema, &instance, &result);
        assert!(
            matches!(result, Err(EdiFormatError::InvalidEnvelopeElement { .. })),
            "{name}: {result:?}"
        );
        let destination = evidence_root().join(format!("{name}-destination.x12"));
        std::fs::write(&destination, b"existing destination").unwrap();
        let result = write(&destination, &schema, &instance);
        std::fs::write(
            evidence_root().join(format!("{name}-file-result.debug.txt")),
            format!("{result:#?}\n"),
        )
        .unwrap();
        assert!(result.is_err());
        assert_eq!(
            std::fs::read(&destination).unwrap(),
            b"existing destination"
        );
    }
}

#[test]
fn complete_isa_refuses_release_escaped_reserved_data_and_non_ascii_syntax() {
    let _evidence = EvidenceUse::acquire();
    for (name, value) in [
        ("element-reserved", "S*ENDER"),
        ("component-reserved", "S:ENDER"),
        ("terminator-reserved", "S~ENDER"),
        ("release-literal", "S?ENDER"),
    ] {
        let (schema, mut instance) = example();
        change(&mut instance, "ISA", "06", value);
        let result = to_string_with_separators(
            &schema,
            &instance,
            Separators {
                release: Some('?'),
                ..Separators::default()
            },
        );
        retain(name, &schema, &instance, &result);
        assert!(
            matches!(result, Err(EdiFormatError::InvalidEnvelopeElement { .. })),
            "{name}: {result:?}"
        );
    }
    let (schema, instance) = example();
    let result = to_string_with_separators(
        &schema,
        &instance,
        Separators {
            element: '§',
            ..Separators::default()
        },
    );
    retain("non-ascii-syntax", &schema, &instance, &result);
    assert!(matches!(
        result,
        Err(EdiFormatError::InvalidX12Separators(_))
    ));
}

#[test]
fn isa_partial_schema_keeps_existing_positional_output() {
    let _evidence = EvidenceUse::acquire();
    let (schema, instance) = example();
    let SchemaKind::Group { mut children, .. } = schema.kind else {
        unreachable!();
    };
    let Instance::Group(mut fields) = instance else {
        unreachable!();
    };
    let SchemaKind::Group {
        children: elements, ..
    } = &mut children[0].kind
    else {
        unreachable!();
    };
    elements.truncate(12);
    let Instance::Group(elements) = &mut fields[0].1 else {
        unreachable!();
    };
    elements.truncate(12);
    let schema = SchemaNode::group("Interchange", vec![children.remove(0), children.remove(2)]);
    let instance = Instance::Group(vec![fields.remove(0), fields.remove(2)].into());
    let result = to_string(&schema, &instance);
    retain("partial-4010", &schema, &instance, &result);
    assert_eq!(result.unwrap().as_bytes(), EXPECTED_PARTIAL.as_bytes());
}

/// Retypes `IEA02` and supplies one control value in that type.
fn with_iea02(ty: ScalarType, value: Value) -> (SchemaNode, Instance) {
    let (mut schema, mut instance) = example();
    let SchemaKind::Group { children, .. } = &mut schema.kind else {
        unreachable!();
    };
    let SchemaKind::Group { children, .. } = &mut children[6].kind else {
        unreachable!();
    };
    children[1].kind = SchemaKind::Scalar { ty };
    let Instance::Group(fields) = &mut instance else {
        unreachable!();
    };
    let Instance::Group(elements) = &mut fields[6].1 else {
        unreachable!();
    };
    elements[1].1 = Instance::Scalar(value);
    (schema, instance)
}

/// Completion consumes `HH:MM:SS` GS05 text, so the writer needs a release
/// character for the component separator inside it.
fn released() -> Separators {
    Separators {
        release: Some('?'),
        ..Separators::default()
    }
}

fn completion() -> Autocomplete<'static> {
    Autocomplete {
        current_datetime: "2026-10-09T10:30:00Z",
        request_acknowledgement: false,
        transaction_set: Some("940"),
    }
}

#[test]
fn numeric_iea02_is_zero_padded_like_isa13_with_and_without_completion() {
    let _evidence = EvidenceUse::acquire();
    for (name, ty, value) in [
        (
            "iea02-string",
            ScalarType::String,
            Value::String("321".into()),
        ),
        ("iea02-int", ScalarType::Int, Value::Int(321)),
        ("iea02-float", ScalarType::Float, Value::Float(321.0)),
        (
            "iea02-padded",
            ScalarType::String,
            Value::String("000000321".into()),
        ),
    ] {
        let (schema, mut instance) = with_iea02(ty, value);
        let result = to_string(&schema, &instance);
        retain(name, &schema, &instance, &result);
        assert_eq!(
            result.unwrap().as_bytes(),
            EXPECTED_DEFAULT.as_bytes(),
            "{name}"
        );

        change(&mut instance, "GS", "05", "10:30:00");
        let result = to_string_with_syntax_and_autocomplete(
            &schema,
            &instance,
            released(),
            Some("00401"),
            completion(),
        );
        retain(&format!("{name}-completed"), &schema, &instance, &result);
        assert_eq!(
            result.unwrap().as_bytes(),
            EXPECTED_AUTOCOMPLETE.as_bytes(),
            "{name} completed"
        );
    }
}

#[test]
fn partial_isa_keeps_iea02_as_supplied() {
    let isa = SchemaNode::group(
        "ISA",
        (1..=13)
            .map(|index| SchemaNode::scalar(format!("{index:02}"), ScalarType::String))
            .collect(),
    );
    let iea = SchemaNode::group(
        "IEA",
        vec![
            SchemaNode::scalar("01", ScalarType::String),
            SchemaNode::scalar("02", ScalarType::String),
        ],
    );
    let schema = SchemaNode::group("X12", vec![isa, iea]);
    let isa_values = [
        "00", "", "00", "", "ZZ", "S", "ZZ", "R", "260702", "1200", "U", "00401", "321",
    ];
    let instance = Instance::Group(
        vec![
            (
                "ISA".to_string(),
                Instance::Group(
                    isa_values
                        .iter()
                        .enumerate()
                        .map(|(index, value)| {
                            (
                                format!("{:02}", index + 1),
                                Instance::Scalar(Value::String((*value).into())),
                            )
                        })
                        .collect::<Vec<_>>()
                        .into(),
                ),
            ),
            (
                "IEA".to_string(),
                Instance::Group(
                    vec![
                        (
                            "01".to_string(),
                            Instance::Scalar(Value::String("1".into())),
                        ),
                        (
                            "02".to_string(),
                            Instance::Scalar(Value::String("321".into())),
                        ),
                    ]
                    .into(),
                ),
            ),
        ]
        .into(),
    );
    let output = to_string(&schema, &instance).unwrap();
    assert!(output.contains("*00401*321~"), "{output}");
    assert!(output.contains("IEA*1*321~"), "{output}");
}

#[test]
fn non_numeric_or_full_width_iea02_remains_supplied_text() {
    let _evidence = EvidenceUse::acquire();
    for (name, value) in [
        ("iea02-text", "CTRL321"),
        ("iea02-signed", "-321"),
        ("iea02-ten-digits", "0000000321"),
    ] {
        let (schema, mut instance) = example();
        change(&mut instance, "IEA", "02", value);
        let result = to_string(&schema, &instance);
        retain(name, &schema, &instance, &result);
        assert_eq!(
            result.unwrap(),
            EXPECTED_DEFAULT.replace("IEA*1*000000321~", &format!("IEA*1*{value}~")),
            "{name}"
        );
    }
    // A completed trailer copies the already padded ISA13 reference.
    let (schema, mut instance) = example();
    let Instance::Group(fields) = &mut instance else {
        unreachable!();
    };
    fields.retain(|(name, _)| name != "IEA");
    change(&mut instance, "GS", "05", "10:30:00");
    change(&mut instance, "ISA", "13", "321");
    let result = to_string_with_syntax_and_autocomplete(
        &schema,
        &instance,
        released(),
        Some("00401"),
        completion(),
    );
    retain("iea-created", &schema, &instance, &result);
    assert_eq!(result.unwrap().as_bytes(), EXPECTED_AUTOCOMPLETE.as_bytes());
}

#[test]
fn complete_isa_autocomplete_keeps_its_existing_lexical_conversion() {
    let _evidence = EvidenceUse::acquire();
    let (schema, mut instance) = example();
    change(&mut instance, "ISA", "09", "2026-10-09");
    change(&mut instance, "ISA", "10", "10:30:00");
    change(&mut instance, "ISA", "13", "321");
    let result = to_string_with_syntax_and_autocomplete(
        &schema,
        &instance,
        Separators {
            release: Some('?'),
            ..Separators::default()
        },
        Some("00401"),
        Autocomplete {
            current_datetime: "2026-10-09T10:30:00Z",
            request_acknowledgement: false,
            transaction_set: Some("940"),
        },
    );
    retain("autocomplete-4010", &schema, &instance, &result);
    let output = result.unwrap();
    assert_eq!(output, EXPECTED_AUTOCOMPLETE.replace("*103000*", "*1030*"));
    assert_physical_isa(&output, b'*', b':', b'~');
    change(&mut instance, "GS", "05", "10:30:00");
    let result = to_string_with_syntax_and_autocomplete(
        &schema,
        &instance,
        Separators {
            release: Some('?'),
            ..Separators::default()
        },
        Some("00401"),
        Autocomplete {
            current_datetime: "2026-10-09T10:30:00Z",
            request_acknowledgement: false,
            transaction_set: Some("940"),
        },
    );
    retain("autocomplete-valid-4010", &schema, &instance, &result);
    let output = result.unwrap();
    assert_eq!(output.as_bytes(), EXPECTED_AUTOCOMPLETE.as_bytes());
    assert_physical_isa(&output, b'*', b':', b'~');
}

#[test]
fn autocomplete_preserves_gs05_compact_widths_and_fills_only_an_absent_time() {
    let _evidence = EvidenceUse::acquire();
    for value in ["1237", "123709", "1237091", "12370912", ""] {
        let (schema, mut instance) = example();
        change(&mut instance, "GS", "05", value);
        let result = to_string_with_syntax_and_autocomplete(
            &schema,
            &instance,
            released(),
            Some("00401"),
            completion(),
        );
        retain(
            &format!("gs05-width-{}", value.len()),
            &schema,
            &instance,
            &result,
        );
        let expected_time = if value.is_empty() { "103000" } else { value };
        let expected = EXPECTED_AUTOCOMPLETE.replace("*103000*", &format!("*{expected_time}*"));
        let output = result.unwrap();
        assert_eq!(output.as_bytes(), expected.as_bytes(), "GS05 {value:?}");
        assert_physical_isa(&output, b'*', b':', b'~');
    }
}

#[test]
fn autocomplete_defaults_missing_and_null_gs05_and_preserves_isa_seconds_truncation() {
    for missing in [true, false] {
        let (schema, mut instance) = example();
        let Instance::Group(fields) = &mut instance else {
            unreachable!()
        };
        let (_, Instance::Group(elements)) =
            fields.iter_mut().find(|(name, _)| name == "GS").unwrap()
        else {
            unreachable!()
        };
        if missing {
            elements.retain(|(name, _)| name != "05");
        } else {
            elements
                .iter_mut()
                .find(|(name, _)| name == "05")
                .unwrap()
                .1 = Instance::Scalar(Value::Null);
        }
        let output = to_string_with_syntax_and_autocomplete(
            &schema,
            &instance,
            released(),
            Some("00401"),
            completion(),
        )
        .unwrap();
        assert_eq!(output.as_bytes(), EXPECTED_AUTOCOMPLETE.as_bytes());
    }
    let (schema, mut instance) = example();
    change(&mut instance, "ISA", "10", "123709");
    change(&mut instance, "GS", "05", "12370912");
    let output = to_string_with_syntax_and_autocomplete(
        &schema,
        &instance,
        released(),
        Some("00401"),
        completion(),
    )
    .unwrap();
    let expected = EXPECTED_AUTOCOMPLETE
        .replace("*1030*", "*1237*")
        .replace("*103000*", "*12370912*");
    assert_eq!(output.as_bytes(), expected.as_bytes());
    assert_physical_isa(&output, b'*', b':', b'~');
}

#[test]
fn autocomplete_refuses_invalid_time_widths_before_replacing_a_destination() {
    let _evidence = EvidenceUse::acquire();
    for (segment, field, values) in [
        (
            "GS",
            "05",
            &["123", "12370", "123709123", "12x7", "１２３７"][..],
        ),
        ("ISA", "10", &["123", "12370", "1237091", "12370912"][..]),
    ] {
        for (index, value) in values.iter().enumerate() {
            let (schema, mut instance) = example();
            change(&mut instance, segment, field, value);
            let result = to_string_with_syntax_and_autocomplete(
                &schema,
                &instance,
                released(),
                Some("00401"),
                completion(),
            );
            let name = format!("invalid-time-{segment}-{index}");
            retain(&name, &schema, &instance, &result);
            let error = result.unwrap_err();
            assert!(matches!(
                &error,
                EdiFormatError::InvalidEnvelopeElement { element, .. }
                    if element == &format!("{segment}{field}")
            ));
            assert!(error.to_string().starts_with(&format!(
                "envelope element `{segment}{field}` has invalid value"
            )));
            let destination = evidence_root().join(format!("{name}-destination.x12"));
            std::fs::write(&destination, b"existing destination").unwrap();
            assert!(matches!(
                write_with_syntax_and_autocomplete(
                    &destination,
                    &schema,
                    &instance,
                    released(),
                    Some("00401"),
                    completion(),
                ),
                Err(EdiFormatError::InvalidEnvelopeElement { .. })
            ));
            assert_eq!(std::fs::read(destination).unwrap(), b"existing destination");
        }
    }
}

#[test]
fn autocomplete_rejects_present_invalid_dates_without_panicking_or_using_the_clock() {
    let _evidence = EvidenceUse::acquire();
    for (segment, field, values) in [
        (
            "ISA",
            "09",
            &[
                "a€1234",
                "xx300615",
                "x030-06-15",
                "00000615",
                "19000229",
                "2100-02-29",
                "300231",
                "301301",
                "300100",
                "300001",
                "20300431",
            ][..],
        ),
        (
            "GS",
            "04",
            &[
                "a€1234",
                "xx300615",
                "x030-06-15",
                "00000615",
                "19000229",
                "2100-02-29",
                "300615",
                "20301301",
                "20300100",
                "20300001",
                "20300431",
            ][..],
        ),
    ] {
        for (index, value) in values.iter().enumerate() {
            let (schema, mut instance) = example();
            change(&mut instance, "GS", "05", "10:30:00");
            change(&mut instance, segment, field, value);
            let name = format!("invalid-date-{segment}-{index}");
            let result = to_string_with_syntax_and_autocomplete(
                &schema,
                &instance,
                released(),
                Some("00401"),
                completion(),
            );
            retain(&name, &schema, &instance, &result);
            assert!(
                matches!(&result, Err(EdiFormatError::InvalidEnvelopeElement { element, value: original, .. })
                    if element == &format!("{segment}{field}") && original.as_str() == *value),
                "{segment}{field} {value:?}: {result:?}"
            );
            let destination = evidence_root().join(format!("{name}-destination.x12"));
            std::fs::write(&destination, b"existing destination").unwrap();
            let result = write_with_syntax_and_autocomplete(
                &destination,
                &schema,
                &instance,
                released(),
                Some("00401"),
                completion(),
            );
            assert!(matches!(
                result,
                Err(EdiFormatError::InvalidEnvelopeElement { .. })
            ));
            assert_eq!(std::fs::read(destination).unwrap(), b"existing destination");
        }
    }
}

#[test]
fn autocomplete_preserves_valid_gregorian_dates_and_stable_datetime_defaults() {
    for (isa_date, gs_date, expected_short, expected_long) in [
        ("300615", "20300615", "300615", "20300615"),
        ("20300615", "2030-06-15", "300615", "20300615"),
        ("2030-06-15", "20300615", "300615", "20300615"),
        ("000229", "20000229", "000229", "20000229"),
        ("2000-02-29", "2000-02-29", "000229", "20000229"),
        ("24000229", "2400-02-29", "000229", "24000229"),
        ("1900-02-28", "19000228", "000228", "19000228"),
    ] {
        let (schema, mut instance) = example();
        change(&mut instance, "ISA", "09", isa_date);
        change(&mut instance, "GS", "04", gs_date);
        change(&mut instance, "GS", "05", "10:30:00");
        let output = to_string_with_syntax_and_autocomplete(
            &schema,
            &instance,
            released(),
            Some("00401"),
            completion(),
        )
        .unwrap();
        let expected = EXPECTED_AUTOCOMPLETE
            .replace("*261009*", &format!("*{expected_short}*"))
            .replace("*20261009*", &format!("*{expected_long}*"));
        assert_eq!(output, expected, "{isa_date} / {gs_date}");
        assert_physical_isa(&output, b'*', b':', b'~');
    }

    for datetime in ["2030-06-15T09:45:12Z", "2030-06-15T09:45:12-07:00"] {
        let (schema, mut instance) = example();
        for (segment, field) in [("ISA", "09"), ("ISA", "10"), ("GS", "04"), ("GS", "05")] {
            change(&mut instance, segment, field, "");
        }
        let output = to_string_with_syntax_and_autocomplete(
            &schema,
            &instance,
            released(),
            Some("00401"),
            Autocomplete {
                current_datetime: datetime,
                ..completion()
            },
        )
        .unwrap();
        let expected = EXPECTED_AUTOCOMPLETE
            .replace("*261009*1030*", "*300615*0945*")
            .replace("*20261009*103000*", "*20300615*094512*");
        assert_eq!(output, expected, "{datetime}");
    }
}

fn line_break(segment: char) -> Separators {
    Separators {
        component: '>',
        segment,
        repetition: None,
        ..Separators::default()
    }
}

#[test]
fn lf_and_cr_terminated_interchanges_write_back_byte_identical() {
    let _evidence = EvidenceUse::acquire();
    let (schema, _) = example();
    for (name, terminator) in [("lf-round-trip", '\n'), ("cr-round-trip", '\r')] {
        let wire = EXPECTED_LF.replace('\n', &terminator.to_string());
        let separators = line_break(terminator);
        let instance = from_str_with_separators(&wire, &schema, false, Some(separators)).unwrap();
        assert_eq!(instance, from_str(&wire, &schema, false).unwrap(), "{name}");
        let result = to_string_with_separators(&schema, &instance, separators);
        retain(name, &schema, &instance, &result);
        let output = result.unwrap();
        assert_eq!(output.as_bytes(), wire.as_bytes(), "{name}");
        assert_physical_isa(&output, b'*', b'>', terminator as u8);

        let destination = evidence_root().join(format!("{name}.x12"));
        write_with_separators(&destination, &schema, &instance, separators).unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), wire.as_bytes());
    }
}

#[test]
fn a_cr_boundary_reads_cr_lf_and_writes_the_single_cr_terminator() {
    let (schema, _) = example();
    let crlf = EXPECTED_LF.replace('\n', "\r\n");
    let error =
        from_str_with_separators(&crlf, &schema, false, Some(line_break('\n'))).unwrap_err();
    assert!(matches!(
        error,
        EdiFormatError::X12SeparatorMismatch {
            kind: "segment",
            expected: '\n',
            found: '\r',
        }
    ));
    assert_eq!(
        error.to_string(),
        "configured X12 segment separator `\\n` does not match interchange separator `\\r`"
    );
    let instance = from_str_with_separators(&crlf, &schema, false, Some(line_break('\r'))).unwrap();
    assert_eq!(
        to_string_with_separators(&schema, &instance, line_break('\r')).unwrap(),
        EXPECTED_LF.replace('\n', "\r")
    );
}

#[test]
fn line_break_terminators_complete_envelopes_without_blank_lines() {
    let (schema, mut instance) = example();
    change(&mut instance, "ISA", "16", ">");
    change(&mut instance, "GS", "05", "10:30:00");
    let output = to_string_with_syntax_and_autocomplete(
        &schema,
        &instance,
        line_break('\n'),
        Some("00401"),
        completion(),
    )
    .unwrap();
    assert_eq!(
        output,
        EXPECTED_AUTOCOMPLETE
            .replace("*P*:~", "*P*>~")
            .replace("~\n", "\n")
    );
}

#[test]
fn line_break_terminators_refuse_reserved_data_before_writing() {
    let _evidence = EvidenceUse::acquire();
    for (name, terminator) in [("lf-reserved", '\n'), ("cr-reserved", '\r')] {
        let separators = line_break(terminator);
        let destination = evidence_root().join(format!("{name}-destination.x12"));
        std::fs::create_dir_all(evidence_root()).unwrap();
        std::fs::write(&destination, b"existing destination").unwrap();

        let (schema, mut instance) = example();
        change(&mut instance, "ISA", "16", ">");
        change(
            &mut instance,
            "W05",
            "02",
            &format!("DEMO{terminator}ORDER"),
        );
        let error =
            write_with_separators(&destination, &schema, &instance, separators).unwrap_err();
        assert!(
            matches!(
                error,
                EdiFormatError::UnescapableDelimiter {
                    ref element,
                    delimiter,
                } if element == "02" && delimiter == terminator
            ),
            "{name}: {error:?}"
        );
        assert!(!error.to_string().contains(terminator), "{name}: {error}");

        // A configured release character escapes the terminator exactly as
        // it escapes the other separators, except in the fixed-width ISA.
        let released = Separators {
            release: Some('?'),
            ..separators
        };
        let (schema, mut instance) = example();
        change(&mut instance, "ISA", "16", ">");
        change(&mut instance, "ISA", "06", &format!("SENDER{terminator}"));
        let result = write_with_separators(&destination, &schema, &instance, released);
        assert!(
            matches!(result, Err(EdiFormatError::InvalidEnvelopeElement { .. })),
            "{name}: {result:?}"
        );
        assert_eq!(
            std::fs::read(&destination).unwrap(),
            b"existing destination"
        );

        let (schema, mut instance) = example();
        change(&mut instance, "ISA", "16", ">");
        change(
            &mut instance,
            "W05",
            "02",
            &format!("DEMO{terminator}ORDER"),
        );
        let output = to_string_with_separators(&schema, &instance, released).unwrap();
        assert!(output.contains(&format!("DEMO?{terminator}ORDER{terminator}")));
        let read = from_str_with_separators(&output, &schema, false, Some(released)).unwrap();
        assert_eq!(
            read.field("W05").and_then(|segment| segment.field("02")),
            instance
                .field("W05")
                .and_then(|segment| segment.field("02"))
        );
    }
}

#[test]
fn only_the_segment_terminator_may_be_a_line_break() {
    let (schema, instance) = example();
    let standard = Separators::default();
    for separators in [
        Separators {
            element: '\n',
            ..standard
        },
        Separators {
            component: '\r',
            ..standard
        },
        Separators {
            repetition: Some('\n'),
            ..standard
        },
        Separators {
            release: Some('\r'),
            ..standard
        },
        Separators {
            element: ' ',
            ..standard
        },
        Separators {
            component: '\t',
            ..standard
        },
        Separators {
            segment: ' ',
            ..standard
        },
        Separators {
            segment: '\t',
            ..standard
        },
        Separators {
            segment: '\u{b}',
            ..standard
        },
        Separators {
            segment: '\u{2028}',
            ..standard
        },
        Separators {
            element: '\n',
            ..line_break('\n')
        },
    ] {
        assert!(
            matches!(
                to_string_with_separators(&schema, &instance, separators),
                Err(EdiFormatError::InvalidX12Separators(_))
            ),
            "{separators:?}"
        );
        assert!(
            matches!(
                from_str_with_separators(EXPECTED_DEFAULT, &schema, false, Some(separators)),
                Err(EdiFormatError::InvalidX12Separators(_))
            ),
            "{separators:?}"
        );
    }
}
