use super::*;
use ir::ScalarType;
use std::cell::Cell;

#[test]
fn selected_crlf_reaches_native_writer_and_preserves_legacy_error_precedence() {
    let profile = test_profile(fields("NTE", 1).repeating());
    let legacy = descriptor_for(&profile);
    let input = parse_x12(&legacy, WIRE).unwrap();
    let before = input.clone();
    let mut value: serde_json::Value = serde_json::from_str(&legacy).unwrap();
    value["segment_line_ending"] = "crlf".into();
    let selected = value.to_string();
    let expected = "ISA*00*          *00*          *ZZ*ALPHA          *ZZ*BETA           *300615*0945*U*00401*000000123*0*T*:~\r\nGS*PO*ALPHA*BETA*20300615*0945*7*X*004010~\r\nST*850*0007~\r\nNTE*one~\r\nNTE*two~\r\nSE*4*0007~\r\nGE*1*7~\r\nIEA*1*000000123~\r\n";
    for _ in 0..2 {
        assert_eq!(serialize_x12(&selected, &input, None).unwrap(), expected);
        assert_eq!(
            serialize_x12_bytes(&selected, &input, None).unwrap(),
            expected.as_bytes()
        );
        assert_eq!(serialize_x12(&legacy, &input, None).unwrap(), WIRE);
    }
    assert!(matches!(
        parse_x12(&selected, WIRE),
        Err(X12BoundaryError::Descriptor(_))
    ));
    for raw in [
        serde_json::Value::Null,
        serde_json::json!({"lf":null}),
        true.into(),
        "CRLF".into(),
    ] {
        value["segment_line_ending"] = raw;
        assert!(matches!(
            serialize_x12(&value.to_string(), &input, None),
            Err(X12BoundaryError::Descriptor(_))
        ));
    }
    value["schema"] = "invalid".into();
    let failure = serialize_x12(&value.to_string(), &input, None).unwrap_err();
    assert!(matches!(failure, X12BoundaryError::Schema(_)));
    assert_eq!(input, before);
}

const WIRE: &str = "ISA*00*          *00*          *ZZ*ALPHA          *ZZ*BETA           *300615*0945*U*00401*000000123*0*T*:~\nGS*PO*ALPHA*BETA*20300615*0945*7*X*004010~\nST*850*0007~\nNTE*one~\nNTE*two~\nSE*4*0007~\nGE*1*7~\nIEA*1*000000123~\n";

fn fields(name: &str, count: usize) -> SchemaNode {
    SchemaNode::group(
        name,
        (1..=count)
            .map(|index| SchemaNode::scalar(format!("E{index:02}"), ScalarType::String))
            .collect(),
    )
}
fn test_profile(note: SchemaNode) -> Profile {
    let schema = SchemaNode::group(
        "Envelope",
        vec![
            fields("ISA", 16),
            fields("GS", 8),
            fields("ST", 2),
            note,
            fields("SE", 2),
            fields("GE", 2),
            fields("IEA", 2),
        ],
    );
    let declared_ids = SchemaCursor::root(&schema)
        .segments()
        .filter_map(SchemaCursor::segment_id)
        .map(str::to_owned)
        .collect();
    let st_width = SchemaCursor::root(&schema)
        .segments()
        .find(|node| node.segment_id() == Some("ST"))
        .map(|node| children(node.schema()).len());
    let wire_nodes = wire::compile_wire_nodes(&schema);
    Profile {
        line_ending: mapping::X12SegmentLineEnding::Lf,
        schema,
        version: "00401",
        envelope: EnvelopeProfile::Single,
        syntax: None,
        lenient: false,
        implied: Vec::new(),
        lexical: Vec::new(),
        lexical_trie: PathTrie::default(),
        lexical_layout_valid: true,
        constraints: PathTrie::default(),
        declared_ids,
        st_width,
        wire_nodes,
        autocomplete: None,
    }
}
fn native(
    text: &str,
    schema: &SchemaNode,
    syntax: format_edi::x12::Separators,
) -> Result<Instance, X12BoundaryError> {
    format_edi::x12::from_str_with_separators(text, schema, false, Some(syntax))
        .map_err(X12BoundaryError::Native)
}
fn native_borrowed(
    segments: &[format_edi::x12::BorrowedX12Segment<'_>],
    schema: &SchemaNode,
) -> Result<Instance, X12BoundaryError> {
    format_edi::x12::from_borrowed_segments(schema, segments, false)
        .map_err(X12BoundaryError::Native)
}
fn descriptor_for(profile: &Profile) -> String {
    serde_json::json!({"schema":codegen_schema::encode(&profile.schema,MAX_EMBEDDED_X12_SCHEMA_BYTES).unwrap(),"version":"004010","separators":null,"lenient_segments":false,"constraints":[],"implied_decimals":[],"lexical_formats":[],"autocomplete":null}).to_string()
}

fn descriptor_boundary_errors(text: &str) -> [X12BoundaryError; 2] {
    [
        parse_x12(text, WIRE).unwrap_err(),
        serialize_x12(text, &Instance::Group(Vec::new().into()), None).unwrap_err(),
    ]
}

#[test]
fn descriptor_refuses_noncanonical_shapes_and_duplicate_members_at_both_boundaries() {
    let base: serde_json::Value =
        serde_json::from_str(&descriptor_for(&test_profile(fields("NTE", 1).repeating()))).unwrap();
    let positional =
        serde_json::Value::Array(base.as_object().unwrap().values().cloned().collect());
    for error in descriptor_boundary_errors(&positional.to_string()) {
        assert!(matches!(error, X12BoundaryError::Descriptor(_)), "{error}");
    }
    for (field, malformed) in [
        ("version", serde_json::json!({"004010": null})),
        (
            "envelope_profile",
            serde_json::json!({"grouped_transactions": null}),
        ),
        (
            "envelope_profile",
            serde_json::json!({"mapforce_interchanges": null}),
        ),
        ("separators", serde_json::json!(["*", ":", "~", "^"])),
    ] {
        let mut value = base.clone();
        value[field] = malformed;
        for error in descriptor_boundary_errors(&value.to_string()) {
            assert!(matches!(error, X12BoundaryError::Descriptor(_)), "{error}");
        }
    }
    for version in ["004010", "005010", "006040"] {
        for repetition in [serde_json::Value::Null, true.into(), "^^".into()] {
            let mut value = base.clone();
            value["version"] = version.into();
            value["separators"] = serde_json::json!({
                "element":"*", "component":":", "segment":"~", "repetition":repetition,
            });
            for error in descriptor_boundary_errors(&value.to_string()) {
                assert!(matches!(error, X12BoundaryError::Descriptor(_)), "{error}");
            }
        }
    }
    let mut value = base.clone();
    value["separators"] = serde_json::json!({
        "element":"*", "component":":", "segment":"~", "repetition":"^",
    });
    let text = value.to_string();
    for text in [
        text.replacen("{", r#"{"version":"004010","#, 1),
        text.replacen(r#""element":"*""#, r#""element":"*","element":"*""#, 1),
        text.replacen(
            r#""repetition":"^""#,
            r#""repetition":"^","repetition":"^""#,
            1,
        ),
    ] {
        for error in descriptor_boundary_errors(&text) {
            assert!(matches!(error, X12BoundaryError::Descriptor(_)), "{error}");
            assert!(error.to_string().contains("duplicate field"), "{error}");
        }
    }
}

#[test]
fn descriptor_preserves_optional_separator_and_repetition_behavior() {
    let base: serde_json::Value =
        serde_json::from_str(&descriptor_for(&test_profile(fields("NTE", 1).repeating()))).unwrap();
    for version in ["004010", "005010", "006040"] {
        let mut value = base.clone();
        value["version"] = version.into();
        let wire = WIRE
            .replace("00401", &version[..5])
            .replace("004010", version);
        // In modern profiles ISA11 is the selected repetition separator.
        let wire = if version == "004010" {
            wire
        } else {
            wire.replace("*U*", "*^*")
        };
        // Omission and null both mean discovery/defaults for the outer member.
        value.as_object_mut().unwrap().remove("separators");
        for separators in [
            None,
            Some(serde_json::Value::Null),
            Some(serde_json::json!({
                "element":"*", "component":":", "segment":"~", "extra":true,
            })),
            Some(serde_json::json!({
                "element":"*", "component":":", "segment":"~", "repetition":"^",
            })),
        ] {
            if let Some(separators) = separators {
                value["separators"] = separators;
            }
            let text = value.to_string();
            let parsed = parse_x12(&text, &wire).unwrap();
            let output = serialize_x12(&text, &parsed, None);
            if version != "004010"
                && value["separators"].is_object()
                && value["separators"].get("repetition").is_none()
            {
                // Omission is admitted, but the native writer still requires a
                // repetition character in explicitly selected modern syntax.
                assert!(matches!(
                    output,
                    Err(X12BoundaryError::Native(
                        format_edi::EdiFormatError::InvalidX12Separators(_)
                    ))
                ));
            } else {
                assert_eq!(output.unwrap(), wire);
            }
        }
    }
}

#[test]
fn descriptor_schema_errors_precede_malformed_or_missing_option_values() {
    let mut base: serde_json::Value =
        serde_json::from_str(&descriptor_for(&test_profile(fields("NTE", 1).repeating()))).unwrap();
    base["schema"] = "not an embedded schema".into();
    let schema_error =
        codegen_schema::decode("not an embedded schema", MAX_EMBEDDED_X12_SCHEMA_BYTES)
            .unwrap_err()
            .to_string();
    for field in [
        "version",
        "envelope_profile",
        "implied_decimals",
        "lexical_formats",
        "autocomplete",
        "constraints",
        "separators",
        "lenient_segments",
    ] {
        for missing in [false, true] {
            let mut value = base.clone();
            if missing {
                value.as_object_mut().unwrap().remove(field);
            } else {
                value[field] = false.into();
            }
            for error in descriptor_boundary_errors(&value.to_string()) {
                assert!(
                    matches!(error, X12BoundaryError::Schema(_)),
                    "{field}: {error}"
                );
                assert_eq!(error.to_string(), schema_error);
                assert!(error.source().is_some());
            }
        }
    }
    base["extra"] = true.into();
    for error in descriptor_boundary_errors(&base.to_string()) {
        assert!(matches!(error, X12BoundaryError::Descriptor(_)), "{error}");
        assert!(error.to_string().contains("unknown field"), "{error}");
    }
    base.as_object_mut().unwrap().remove("extra");
    // Raw member capture must not defer the whole-JSON depth limit past schema
    // decoding (nor accept a deeper descriptor than the original Value parser).
    let text = base.to_string().replacen(
        r#""constraints":[]"#,
        &format!(r#""constraints":{}0{}"#, "[".repeat(130), "]".repeat(130)),
        1,
    );
    for error in descriptor_boundary_errors(&text) {
        assert!(matches!(error, X12BoundaryError::Descriptor(_)), "{error}");
        assert!(error.to_string().contains("recursion limit"), "{error}");
    }
}

#[test]
fn descriptor_retains_validation_order_after_schema_decoding_and_size_before_json() {
    let mut value: serde_json::Value =
        serde_json::from_str(&descriptor_for(&test_profile(fields("NTE", 1).repeating()))).unwrap();
    value["version"] = "unsupported".into();
    value["envelope_profile"] = "unsupported".into();
    value["implied_decimals"] = true.into();
    value["lexical_formats"] = 1.into();
    value["autocomplete"] = "invalid".into();
    value["constraints"] = false.into();
    value["separators"] = false.into();
    value["lenient_segments"] = "invalid".into();
    for (field, replacement, expected) in [
        ("version", "004010".into(), "unsupported version"),
        (
            "envelope_profile",
            "grouped_transactions".into(),
            "unsupported envelope profile",
        ),
        ("implied_decimals", serde_json::json!([]), "boolean `true`"),
        ("lexical_formats", serde_json::json!([]), "integer `1`"),
        (
            "autocomplete",
            serde_json::Value::Null,
            "string \"invalid\"",
        ),
        ("constraints", serde_json::json!([]), "boolean `false`"),
        ("separators", serde_json::Value::Null, "boolean `false`"),
        ("lenient_segments", false.into(), "missing lenient_segments"),
    ] {
        for error in descriptor_boundary_errors(&value.to_string()) {
            assert!(matches!(error, X12BoundaryError::Descriptor(_)), "{error}");
            assert!(error.to_string().contains(expected), "{field}: {error}");
        }
        value[field] = replacement;
    }
    let profile = test_profile(fields("SG1", 1).repeating());
    // The native schema refusal must still precede malformed separator/lenient
    // fields, even though both now have shared typed deserializers.
    let mut value: serde_json::Value = serde_json::from_str(&descriptor_for(&profile)).unwrap();
    value["separators"] = false.into();
    value["lenient_segments"] = "invalid".into();
    for error in descriptor_boundary_errors(&value.to_string()) {
        assert!(
            error.to_string().contains("SGn wire segment IDs"),
            "{error}"
        );
    }
    // A duplicate constraint also precedes native schema/separator validation.
    let constraint =
        EdiValueConstraint::new(vec!["NTE".into(), "E01".into()], 0, 10, Vec::new()).unwrap();
    value["constraints"] = serde_json::to_value([&constraint, &constraint]).unwrap();
    for error in descriptor_boundary_errors(&value.to_string()) {
        assert!(
            error.to_string().contains("duplicate constraint"),
            "{error}"
        );
    }
    // Invalid JSON larger than the descriptor ceiling must be refused by size.
    let oversized = "[".repeat(MAX_EMBEDDED_X12_SCHEMA_BYTES + 1);
    for error in descriptor_boundary_errors(&oversized) {
        assert!(
            error.to_string().contains("descriptor exceeds 1 MiB"),
            "{error}"
        );
    }
}

#[test]
fn materialized_names_count_each_occurrence_and_synthesized_slots_before_native() {
    let note = SchemaNode::group(
        "NTE",
        vec![
            SchemaNode::scalar("longname", ScalarType::String),
            SchemaNode::scalar("E02", ScalarType::String),
            SchemaNode::group(
                "Composite",
                vec![
                    SchemaNode::scalar("A", ScalarType::String),
                    SchemaNode::scalar("B", ScalarType::String),
                ],
            ),
        ],
    )
    .repeating();
    let mut profile = test_profile(note);
    if let SchemaKind::Group { children, .. } = &mut profile.schema.kind {
        children.push(SchemaNode::group("OtherLoop", vec![fields("XYZ", 1)]).repeating());
    }
    profile.wire_nodes = wire::compile_wire_nodes(&profile.schema);
    // 26 root slots + 96 envelope field bytes + 2*(8+3+9+1+1)
    // includes missing E02/composite members and the empty OtherLoop collection.
    let expected = 166;
    let called = Cell::new(false);
    let result = parse_admitted(&profile, WIRE, expected - 1, |_, _| {
        called.set(true);
        panic!("native allocation must not occur")
    });
    assert!(!called.get());
    assert!(
        matches!(result,Err(X12BoundaryError::Resource{resource:"x12_materialized_name_bytes",observed,maximum}) if observed==expected && maximum==expected-1)
    );
    let parsed = parse_admitted(&profile, WIRE, expected, native_borrowed).unwrap();
    fn names(instance: &Instance) -> usize {
        match instance {
            Instance::Group(fields) => fields
                .iter()
                .map(|(name, value)| name.len() + names(value))
                .sum(),
            Instance::Repeated(items) => items.iter().map(names).sum(),
            _ => 0,
        }
    }
    assert_eq!(names(&parsed), expected);
    assert_eq!(parse_x12(&descriptor_for(&profile), WIRE).unwrap(), parsed);
}

#[test]
fn fixed_defaults_are_reserved_per_empty_output_occurrence_before_writer() {
    let mut note = fields("NTE", 1).repeating();
    if let SchemaKind::Group { children, .. } = &mut note.kind {
        children[0].fixed = Some("abcdefgh".into());
    }
    let profile = test_profile(note);
    // Parse only to prepare small envelope values, not an expected writer result.
    let plain = test_profile(fields("NTE", 1).repeating());
    let mut input = native(WIRE, &plain.schema, wire::Syntax::output(&plain).native()).unwrap();
    let Instance::Group(fields) = &mut input else {
        panic!("root")
    };
    // Native encoding pads these supplied fields. The reservation must count
    // their physical widths, not just the shorter caller-owned strings.
    if let Instance::Group(isa) = &mut fields.iter_mut().find(|(name, _)| name == "ISA").unwrap().1
    {
        isa.iter_mut().find(|(name, _)| name == "E06").unwrap().1 =
            Instance::Scalar(Value::String("ALPHA".into()));
        isa.iter_mut().find(|(name, _)| name == "E08").unwrap().1 =
            Instance::Scalar(Value::String("BETA".into()));
    }
    if let Instance::Group(iea) = &mut fields.iter_mut().find(|(name, _)| name == "IEA").unwrap().1
    {
        iea[1].1 = Instance::Scalar(Value::String("123".into()));
    }
    fields.iter_mut().find(|(name, _)| name == "NTE").unwrap().1 = Instance::Repeated(vec![
        Instance::Group(Vec::new().into()),
        Instance::Group(Vec::new().into()),
    ]);
    // The literal envelope contains 141 scalar bytes; 2*8 defaults add 16.
    let limits = output::OutputLimits {
        names: 1024,
        projected: 157,
    };
    output::preflight(&profile, &input, limits).unwrap();
    let called = Cell::new(false);
    let result = output::serialize_with(
        &profile,
        &input,
        None,
        output::OutputLimits {
            projected: 156,
            ..limits
        },
        |_, _, _| {
            called.set(true);
            panic!("eager writer must not occur")
        },
    );
    assert!(!called.get());
    assert!(matches!(
        result,
        Err(X12BoundaryError::Resource {
            resource: "x12_projected_scalar_bytes",
            observed: 157,
            maximum: 156
        })
    ));
    let expected = WIRE
        .replace("NTE*one~", "NTE*abcdefgh~")
        .replace("NTE*two~", "NTE*abcdefgh~");
    assert_eq!(output::serialize(&profile, &input, None).unwrap(), expected);
    for value in [Value::Null, Value::String(String::new())] {
        let mut supplied = input.clone();
        let Instance::Group(fields) = &mut supplied else {
            panic!("root")
        };
        fields.iter_mut().find(|(name, _)| name == "NTE").unwrap().1 = Instance::Repeated(
            (0..2)
                .map(|_| {
                    Instance::Group(vec![("E01".into(), Instance::Scalar(value.clone()))].into())
                })
                .collect(),
        );
        assert!(matches!(
            output::preflight(
                &profile,
                &supplied,
                output::OutputLimits {
                    projected: 156,
                    ..limits
                }
            ),
            Err(X12BoundaryError::Resource {
                resource: "x12_projected_scalar_bytes",
                observed: 157,
                ..
            })
        ));
        assert_eq!(
            output::serialize(&profile, &supplied, None).unwrap(),
            expected
        );
    }
}

#[test]
fn absent_composites_reserve_fixed_components_and_padding_checked_arithmetic() {
    let mut component = SchemaNode::scalar("A", ScalarType::String);
    component.fixed = Some("abcdefgh".into());
    let profile = test_profile(
        SchemaNode::group("NTE", vec![SchemaNode::group("E01", vec![component])]).repeating(),
    );
    let plain = test_profile(fields("NTE", 1).repeating());
    let mut input = native(WIRE, &plain.schema, wire::Syntax::output(&plain).native()).unwrap();
    let Instance::Group(fields) = &mut input else {
        panic!("root")
    };
    fields.iter_mut().find(|(name, _)| name == "NTE").unwrap().1 = Instance::Repeated(vec![
        Instance::Group(Vec::new().into()),
        Instance::Group(Vec::new().into()),
    ]);
    assert!(matches!(
        output::preflight(
            &profile,
            &input,
            output::OutputLimits {
                names: 1024,
                projected: 156
            }
        ),
        Err(X12BoundaryError::Resource {
            resource: "x12_projected_scalar_bytes",
            observed: 157,
            ..
        })
    ));
    let mut budget = Budget {
        name_bytes: usize::MAX,
        ..Default::default()
    };
    assert!(matches!(
        budget.name("x", 4),
        Err(X12BoundaryError::Resource {
            observed: usize::MAX,
            ..
        })
    ));
}

#[test]
fn unproved_native_reader_shapes_are_refused_by_runtime_helpers() {
    let mut cases = Vec::new();
    let mut fixed = fields("NTE", 2).repeating();
    if let SchemaKind::Group { children, .. } = &mut fixed.kind {
        children[1].fixed = Some(String::new());
    }
    cases.push(test_profile(fixed));
    cases.push(test_profile(SchemaNode::group(
        "OptionalBody",
        vec![fields("NTE", 1).repeating()],
    )));
    cases.push(test_profile(fields("SG1", 1).repeating()));
    for profile in cases {
        let descriptor = descriptor_for(&profile);
        assert!(matches!(
            parse_x12(&descriptor, WIRE),
            Err(X12BoundaryError::Descriptor(_))
        ));
        assert!(matches!(
            serialize_x12(&descriptor, &Instance::Group(Vec::new().into()), None),
            Err(X12BoundaryError::Descriptor(_))
        ));
    }
}

#[test]
fn positive_minimum_proves_a_required_container_cannot_be_zero_width() {
    let mut note = fields("NTE", 1).repeating();
    note.item_count_range = ir::ItemCountRange::new(1, Some(3));
    let profile = test_profile(SchemaNode::group("OptionalBody", vec![note]));
    let descriptor = descriptor_for(&profile);
    let parsed = parse_x12(&descriptor, WIRE).unwrap();
    assert_eq!(serialize_x12(&descriptor, &parsed, None).unwrap(), WIRE);
    let empty = WIRE
        .replace("NTE*one~\nNTE*two~\n", "")
        .replace("SE*4*", "SE*2*");
    assert!(matches!(
        parse_x12(&descriptor, &empty),
        Err(X12BoundaryError::Value {
            reason: "declared item count interval failed",
            ..
        })
    ));
}

#[test]
fn created_repeating_trailers_reserve_exact_text_ids_and_nodes_before_writer() {
    let simple = test_profile(fields("NTE", 1).repeating());
    let parsed = native(WIRE, &simple.schema, wire::Syntax::output(&simple).native()).unwrap();
    let field = |name: &str| parsed.field(name).unwrap().clone();
    let mut gs = field("GS");
    if let Instance::Group(fields) = &mut gs {
        fields[4].1 = Instance::Scalar(Value::String("094500".into()));
    }
    let repeated = |value| Instance::Repeated(vec![value]);
    let group = |fields: Vec<(&str, Instance)>| {
        Instance::Group(
            fields
                .into_iter()
                .map(|(name, value)| (name.into(), value))
                .collect::<Vec<_>>()
                .into(),
        )
    };
    let mut profile = test_profile(fields("NTE", 1).repeating());
    profile.envelope = EnvelopeProfile::RepeatingEnvelope;
    profile.autocomplete = Some(X12Autocomplete {
        request_acknowledgement: false,
        transaction_set: Some("850".into()),
    });
    profile.schema = SchemaNode::group(
        "ST",
        vec![
            SchemaNode::group(
                "Interchanges",
                vec![
                    fields("ISA", 16).repeating(),
                    SchemaNode::group(
                        "Groups",
                        vec![
                            fields("GS", 8).repeating(),
                            SchemaNode::group(
                                "Messages",
                                vec![
                                    fields("ST", 2),
                                    fields("NTE", 1).repeating(),
                                    fields("SE", 2).repeating(),
                                ],
                            )
                            .repeating(),
                            fields("GE", 2).repeating(),
                        ],
                    )
                    .repeating(),
                    fields("IEA", 2).repeating(),
                ],
            )
            .repeating(),
        ],
    );
    profile.wire_nodes = wire::compile_wire_nodes(&profile.schema);
    let execution = ExecutionContext::new(std::path::Path::new("authored.mfd"))
        .with_current_datetime("2030-06-15T09:45:00Z");
    for present in [false, true] {
        let mut message = vec![("ST", field("ST")), ("NTE", field("NTE"))];
        let mut groups = vec![("GS", repeated(gs.clone()))];
        if present {
            message.push(("SE", Instance::Repeated(Vec::new())));
        }
        groups.push(("Messages", repeated(group(message))));
        if present {
            groups.push(("GE", Instance::Repeated(Vec::new())));
        }
        let mut interchange = vec![
            ("ISA", repeated(field("ISA"))),
            ("Groups", repeated(group(groups))),
        ];
        if present {
            interchange.push(("IEA", Instance::Repeated(Vec::new())));
        }
        let value = group(vec![("Interchanges", repeated(group(interchange)))]);
        // 132 supplied/padded scalar bytes + 5(SE) + 2(GE) + 10(IEA).
        let limits = output::OutputLimits {
            names: 4096,
            projected: 149,
        };
        assert_eq!(
            output::completion_stats(&profile, &value, limits).unwrap(),
            (149, 17, 9, 7)
        );
        let entered = Cell::new(false);
        let refused = output::serialize_with(
            &profile,
            &value,
            Some(&execution),
            output::OutputLimits {
                projected: 148,
                ..limits
            },
            |_, _, _| {
                entered.set(true);
                panic!("writer entered beyond projected ceiling")
            },
        );
        assert!(!entered.get());
        assert!(matches!(
            refused,
            Err(X12BoundaryError::Resource {
                resource: "x12_projected_scalar_bytes",
                observed: 149,
                maximum: 148
            })
        ));
        assert_eq!(
            output::serialize(&profile, &value, Some(&execution)).unwrap(),
            WIRE.replace("*20300615*0945*", "*20300615*094500*")
        );
    }
}

#[test]
fn only_the_segment_terminator_may_be_lf_and_lf_round_trips() {
    let profile = test_profile(fields("NTE", 1).repeating());
    let with = |separators: serde_json::Value| {
        let mut descriptor: serde_json::Value =
            serde_json::from_str(&descriptor_for(&profile)).unwrap();
        descriptor["separators"] = separators;
        descriptor.to_string()
    };
    let lf = with(serde_json::json!({"element":"*","component":":","segment":"\n"}));
    let wire = WIRE.replace("~\n", "\n");
    let parsed = parse_x12(&lf, &wire).unwrap();
    assert_eq!(parsed, parse_x12(&descriptor_for(&profile), WIRE).unwrap());
    assert_eq!(serialize_x12(&lf, &parsed, None).unwrap(), wire);
    for separators in [
        serde_json::json!({"element":"*","component":":","segment":"\r"}),
        serde_json::json!({"element":"\n","component":":","segment":"~"}),
        serde_json::json!({"element":"*","component":"\n","segment":"\n"}),
    ] {
        assert!(matches!(
            parse_x12(&with(separators), WIRE),
            Err(X12BoundaryError::Syntax { segment: 0, .. })
        ));
    }
}

#[test]
fn empty_elements_read_as_null_without_lexical_constraint_checks() {
    // Matches the native source validator: a lexical constraint applies only to
    // present text and adds no requiredness rule for an absent or empty element.
    let profile = test_profile(fields("NTE", 3).repeating());
    let plain = descriptor_for(&profile);
    let mut value: serde_json::Value = serde_json::from_str(&plain).unwrap();
    let constraint =
        EdiValueConstraint::new(vec!["NTE".into(), "E02".into()], 2, 2, vec!["AB".into()]).unwrap();
    value["constraints"] = serde_json::to_value([&constraint]).unwrap();
    let constrained = value.to_string();
    let wire =
        |first: &str, second: &str| WIRE.replace("NTE*one~", first).replace("NTE*two~", second);
    for (first, second) in [("NTE*one~", "NTE*two~"), ("NTE*one**x~", "NTE*two*AB~")] {
        let text = wire(first, second);
        assert_eq!(
            parse_x12(&constrained, &text).unwrap(),
            parse_x12(&plain, &text).unwrap()
        );
    }
    for second in ["NTE*two*A~", "NTE*two*ABC~", "NTE*two*CD~"] {
        assert!(matches!(
            parse_x12(&constrained, &wire("NTE*one~", second)),
            Err(X12BoundaryError::Value {
                reason: "lexical length or code-list constraint failed",
                ..
            })
        ));
    }
}

#[test]
fn borrowed_path_constraints_lexical_reserve_and_lazy_error_paths_preserve_diagnostics() {
    let mut nte = fields("NTE", 2).repeating();
    if let SchemaKind::Group { children, .. } = &mut nte.kind {
        children[1] = SchemaNode::scalar("E02", ScalarType::Int);
    }
    let profile = test_profile(nte);
    let mut desc_val: serde_json::Value = serde_json::from_str(&descriptor_for(&profile)).unwrap();
    let constraint =
        EdiValueConstraint::new(vec!["NTE".into(), "E01".into()], 2, 4, vec!["one".into()])
            .unwrap();
    desc_val["constraints"] = serde_json::to_value([&constraint]).unwrap();
    desc_val["lexical_formats"] = serde_json::json!([
        { "path": ["NTE", "E02"], "kind": { "decimal": { "max_chars": 4 } } }
    ]);
    let desc = desc_val.to_string();

    // Failing constraint on second repeating item reports occurrence-indexed owner path.
    let bad_wire = WIRE
        .replace("NTE*one~", "NTE*one*12~")
        .replace("NTE*two~", "NTE*bad*34~");
    let err = parse_x12(&desc, &bad_wire).unwrap_err();
    assert!(matches!(
        &err,
        X12BoundaryError::Value {
            path,
            reason: "lexical length or code-list constraint failed"
        } if path == "NTE[1]/E01"
    ));

    // Direct lexical scalar reservation rejects oversized integer with exact path.
    let ok_wire = WIRE
        .replace("NTE*one~", "NTE*one*12~")
        .replace("NTE*two~", "NTE*one*34~");
    let mut parsed = parse_x12(&desc, &ok_wire).unwrap();
    assert_eq!(serialize_x12(&desc, &parsed, None).unwrap(), ok_wire);
    if let Instance::Group(root) = &mut parsed
        && let Some((_, Instance::Repeated(items))) = root.iter_mut().find(|(n, _)| n == "NTE")
        && let Instance::Group(second) = &mut items[1]
    {
        second[1].1 = Instance::Scalar(Value::Int(12345));
    }
    let lex_err = serialize_x12(&desc, &parsed, None).unwrap_err();
    assert!(matches!(
        &lex_err,
        X12BoundaryError::Native(format_edi::EdiFormatError::LexicalFormatValue { path, .. })
            if path == "NTE/E02"
    ));

    // Lazy error path construction in ScopeContext::resolve_source_field_in_frame preserves exact frame/path.
    let scope = crate::ScopeContext::new(&parsed);
    let miss = scope
        .resolve_source_field_in_frame(&["NTE"], &["E01"])
        .unwrap_err();
    assert!(matches!(
        miss,
        crate::SourcePathError::MissingFrame { frame, path }
            if frame == vec!["NTE".to_string()] && path == vec!["E01".to_string()]
    ));
}

#[test]
fn large_sparse_x12_absent_repeating_children_do_not_exhaust_node_budget() {
    // 10,000 loop iterations with 110 absent optional repeating sibling segments
    // (= 1,100,000 absent repeating children > MAX_X12_NODES = 1,000,000) must
    // pass preflight, serialization, and parsing because absent repeating children
    // are not materialized on output or charged against the node budget.
    let mut loop_children = Vec::with_capacity(111);
    loop_children.push(fields("NTE", 1));
    for idx in 0..110 {
        let mut sibling = fields("REF", 1).repeating();
        sibling.name = format!("REF_{idx}");
        loop_children.push(sibling);
    }
    let profile = test_profile(SchemaNode::group("LoopNTE", loop_children).repeating());
    let plain = test_profile(fields("NTE", 1).repeating());
    let base = native(WIRE, &plain.schema, wire::Syntax::output(&plain).native()).unwrap();
    let field = |name: &str| base.field(name).unwrap().clone();
    let loops: Vec<Instance> = (0..10_000)
        .map(|_| {
            Instance::Group(
                vec![(
                    "NTE".into(),
                    Instance::Group(
                        vec![("E01".into(), Instance::Scalar(Value::String("x".into())))].into(),
                    ),
                )]
                .into(),
            )
        })
        .collect();
    let mut se = field("SE");
    if let Instance::Group(se_fields) = &mut se {
        se_fields[0].1 = Instance::Scalar(Value::String("10002".into()));
    }
    let document = Instance::Group(
        vec![
            ("ISA".into(), field("ISA")),
            ("GS".into(), field("GS")),
            ("ST".into(), field("ST")),
            ("LoopNTE".into(), Instance::Repeated(loops)),
            ("SE".into(), se),
            ("GE".into(), field("GE")),
            ("IEA".into(), field("IEA")),
        ]
        .into(),
    );
    let descriptor = descriptor_for(&profile);
    output::preflight(&profile, &document, output::OutputLimits::default()).unwrap();
    let wire = serialize_x12(&descriptor, &document, None).unwrap();
    assert!(wire.contains("SE*10002*0007~"));
    let reparsed = parse_x12(&descriptor, &wire).unwrap();
    let Some(Instance::Repeated(reparsed_loops)) = reparsed.field("LoopNTE") else {
        panic!("expected LoopNTE repeated group");
    };
    assert_eq!(reparsed_loops.len(), 10_000);
}
