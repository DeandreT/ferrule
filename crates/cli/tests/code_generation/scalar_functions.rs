use super::*;

#[derive(Clone, Copy)]
enum ErrorMode {
    None,
    Type,
}

struct GraphBuilder {
    next: u32,
    nodes: BTreeMap<u32, Node>,
}

impl GraphBuilder {
    fn new() -> Self {
        Self {
            next: 1,
            nodes: BTreeMap::new(),
        }
    }

    fn insert(&mut self, node: Node) -> u32 {
        let id = self.next;
        self.next += 1;
        self.nodes.insert(id, node);
        id
    }

    fn literal(&mut self, value: Value) -> u32 {
        self.insert(Node::Const { value })
    }

    fn source(&mut self, field: &str) -> u32 {
        self.insert(Node::SourceField {
            path: vec![field.into()],
            frame: None,
        })
    }

    fn call(&mut self, function: &str, args: Vec<u32>) -> u32 {
        self.insert(Node::Call {
            function: function.into(),
            args,
        })
    }

    fn call_values(&mut self, function: &str, values: Vec<Value>) -> u32 {
        let args = values
            .into_iter()
            .map(|value| self.literal(value))
            .collect();
        self.call(function, args)
    }

    fn if_(&mut self, condition: u32, then: u32, else_: u32) -> u32 {
        self.insert(Node::If {
            condition,
            then,
            else_,
        })
    }
}

fn add_group(
    target: &mut Vec<SchemaNode>,
    scopes: &mut Vec<Scope>,
    name: &str,
    fields: Vec<(&str, ScalarType, u32)>,
) {
    target.push(SchemaNode::group(
        name,
        fields
            .iter()
            .map(|(name, ty, _)| SchemaNode::scalar(*name, *ty))
            .collect(),
    ));
    scopes.push(Scope {
        target_field: name.into(),
        bindings: fields
            .into_iter()
            .map(|(target_field, _, node)| Binding {
                target_field: target_field.into(),
                node,
            })
            .collect(),
        ..Scope::default()
    });
}

fn scalar_function_project() -> Project {
    let mut graph = GraphBuilder::new();
    let mut target = Vec::new();
    let mut scopes = Vec::new();

    let concat_empty = graph.call("concat", Vec::new());
    let concat_mixed = graph.call_values(
        "concat",
        vec![
            Value::Null,
            Value::xml_nil(),
            Value::Bool(false),
            Value::Int(-7),
            Value::Float(1.25),
            Value::String("|done".into()),
        ],
    );
    add_group(
        &mut target,
        &mut scopes,
        "Concat",
        vec![
            ("Empty", ScalarType::String, concat_empty),
            ("Mixed", ScalarType::String, concat_mixed),
        ],
    );

    let upper = graph.call_values("upper", vec![Value::String("alpha Beta é".into())]);
    let lower = graph.call_values("lower", vec![Value::String("MIXED É".into())]);
    add_group(
        &mut target,
        &mut scopes,
        "Case",
        vec![
            ("Upper", ScalarType::String, upper),
            ("Lower", ScalarType::String, lower),
        ],
    );

    let grouped = graph.call_values(
        "format_number",
        vec![Value::Float(12345.678), Value::String("#,##0.00".into())],
    );
    let negative = graph.call_values(
        "format_number",
        vec![Value::Float(-12.5), Value::String("0.0;[0.0]".into())],
    );
    let percent = graph.call_values(
        "format_number",
        vec![Value::Float(0.126), Value::String("0.0%".into())],
    );
    let custom = graph.call_values(
        "format_number",
        vec![
            Value::Float(1234.5),
            Value::String("#.##0,00".into()),
            Value::String(",".into()),
            Value::String(".".into()),
        ],
    );
    let exact_integer = graph.call_values(
        "format_number",
        vec![Value::Int(i64::MIN), Value::String("#,##0".into())],
    );
    add_group(
        &mut target,
        &mut scopes,
        "FormatNumber",
        vec![
            ("Grouped", ScalarType::String, grouped),
            ("Negative", ScalarType::String, negative),
            ("Percent", ScalarType::String, percent),
            ("Custom", ScalarType::String, custom),
            ("ExactInteger", ScalarType::String, exact_integer),
        ],
    );

    let effective_boolean = graph.call_values("boolean", vec![Value::String("false".into())]);
    let positive = graph.call_values("positive", vec![Value::String("2.5".into())]);
    let floor = graph.call_values("floor", vec![Value::Float(-2.1)]);
    let formatted_date = graph.call_values(
        "format_date",
        vec![
            Value::String("2004-11-10+01:00".into()),
            Value::String("[D01] [MNn,3-3] [Y] [Z]".into()),
        ],
    );
    let formatted_datetime = graph.call_values(
        "format_datetime",
        vec![
            Value::String("2010-12-01T15:02:39.25+01:00".into()),
            Value::String("[MN] [D01], [Y] [h01]:[m01]:[s01] [Pn] [z]".into()),
        ],
    );
    let formatted_time = graph.call_values(
        "format_time",
        vec![
            Value::String("09:53:00.125Z".into()),
            Value::String("[H01]:[m01]:[s01].[f]Z".into()),
        ],
    );
    add_group(
        &mut target,
        &mut scopes,
        "InteropScalar",
        vec![
            ("Boolean", ScalarType::Bool, effective_boolean),
            ("Positive", ScalarType::Float, positive),
            ("Floor", ScalarType::Float, floor),
            ("Date", ScalarType::String, formatted_date),
            ("Datetime", ScalarType::String, formatted_datetime),
            ("Time", ScalarType::String, formatted_time),
        ],
    );

    let normalized = graph.call_values(
        "normalize_space",
        vec![Value::String(
            " \talpha\r\n beta\u{000b}gamma\u{00a0} delta ".into(),
        )],
    );
    let left = graph.call_values(
        "left_trim",
        vec![Value::String(" \t\r\n\u{000b}\u{00a0}left \t".into())],
    );
    let right = graph.call_values(
        "right_trim",
        vec![Value::String(" \t right\u{00a0}\u{000b}\r\n ".into())],
    );
    add_group(
        &mut target,
        &mut scopes,
        "Whitespace",
        vec![
            ("Normalized", ScalarType::String, normalized),
            ("Left", ScalarType::String, left),
            ("Right", ScalarType::String, right),
        ],
    );

    let length_unicode = graph.call_values("length", vec![Value::String("Aé🙂e\u{0301}".into())]);
    let length_null = graph.call_values("length", vec![Value::Null]);
    let length_nil = graph.call_values("length", vec![Value::xml_nil()]);
    add_group(
        &mut target,
        &mut scopes,
        "Length",
        vec![
            ("Unicode", ScalarType::Int, length_unicode),
            ("Null", ScalarType::Int, length_null),
            ("Nil", ScalarType::Int, length_nil),
        ],
    );

    let split = |graph: &mut GraphBuilder, function: &str, value: &str, separator: &str| {
        graph.call_values(
            function,
            vec![Value::String(value.into()), Value::String(separator.into())],
        )
    };
    let before_empty = split(&mut graph, "substring_before", "alpha", "");
    let after_empty = split(&mut graph, "substring_after", "alpha", "");
    let before_miss = split(&mut graph, "substring_before", "alpha", "|");
    let after_miss = split(&mut graph, "substring_after", "alpha", "|");
    let before_unicode = split(&mut graph, "substring_before", "head🙂tail🙂end", "🙂");
    let after_unicode = split(&mut graph, "substring_after", "head🙂tail🙂end", "🙂");
    add_group(
        &mut target,
        &mut scopes,
        "Split",
        vec![
            ("BeforeEmpty", ScalarType::String, before_empty),
            ("AfterEmpty", ScalarType::String, after_empty),
            ("BeforeMiss", ScalarType::String, before_miss),
            ("AfterMiss", ScalarType::String, after_miss),
            ("BeforeUnicode", ScalarType::String, before_unicode),
            ("AfterUnicode", ScalarType::String, after_unicode),
        ],
    );

    let translate = |graph: &mut GraphBuilder, value: Value, search: &str, replacement: &str| {
        graph.call_values(
            "translate",
            vec![
                value,
                Value::String(search.into()),
                Value::String(replacement.into()),
            ],
        )
    };
    let translate_positional = translate(&mut graph, Value::String("[12,3]".into()), "[,]", "(.)");
    let translate_removed = translate(
        &mut graph,
        Value::String("38ab8a7a65xkh3".into()),
        "0123456789",
        "",
    );
    let translate_duplicate = translate(&mut graph, Value::String("abcabc".into()), "aba", "xyz");
    let translate_unicode = translate(
        &mut graph,
        Value::String("a🙂b\u{10348}".into()),
        "🙂b",
        "é",
    );
    let translate_empty = translate(&mut graph, Value::String(String::new()), "abc", "x");
    let translate_null = translate(&mut graph, Value::Null, "a", "b");
    add_group(
        &mut target,
        &mut scopes,
        "Translate",
        vec![
            ("Positional", ScalarType::String, translate_positional),
            ("Removed", ScalarType::String, translate_removed),
            ("Duplicate", ScalarType::String, translate_duplicate),
            ("Unicode", ScalarType::String, translate_unicode),
            ("Empty", ScalarType::String, translate_empty),
            ("Null", ScalarType::String, translate_null),
        ],
    );

    let replace_literal =
        |graph: &mut GraphBuilder, value: Value, search: &str, replacement: &str| {
            graph.call_values(
                "replace_literal",
                vec![
                    value,
                    Value::String(search.into()),
                    Value::String(replacement.into()),
                ],
            )
        };
    let replace_metacharacters =
        replace_literal(&mut graph, Value::String("1*2(3)$4\\5".into()), "(", "[");
    let replace_dollar = replace_literal(&mut graph, Value::String("abc".into()), "b", "$0$1\\");
    let replace_overlap = replace_literal(&mut graph, Value::String("aaa".into()), "aa", "b");
    let replace_null = replace_literal(&mut graph, Value::Null, "a", "b");
    add_group(
        &mut target,
        &mut scopes,
        "ReplaceLiteral",
        vec![
            ("Metacharacters", ScalarType::String, replace_metacharacters),
            ("Dollar", ScalarType::String, replace_dollar),
            ("Overlap", ScalarType::String, replace_overlap),
            ("Null", ScalarType::String, replace_null),
        ],
    );

    let match_pattern = |graph: &mut GraphBuilder, value: Value, pattern: &str| {
        graph.call_values("match_pattern", vec![value, Value::String(pattern.into())])
    };
    let match_pattern_whole =
        match_pattern(&mut graph, Value::String("123456".into()), r"[0-9]{1,6}");
    let match_pattern_partial =
        match_pattern(&mut graph, Value::String("1234567".into()), r"[0-9]{1,6}");
    let match_pattern_newline = match_pattern(&mut graph, Value::String("123\n".into()), r"[0-9]+");
    let match_pattern_alternation =
        match_pattern(&mut graph, Value::String("foox".into()), "foo|bar");
    let match_pattern_null = match_pattern(&mut graph, Value::Null, "");
    add_group(
        &mut target,
        &mut scopes,
        "MatchPattern",
        vec![
            ("Whole", ScalarType::Bool, match_pattern_whole),
            ("Partial", ScalarType::Bool, match_pattern_partial),
            ("Newline", ScalarType::Bool, match_pattern_newline),
            ("Alternation", ScalarType::Bool, match_pattern_alternation),
            ("Null", ScalarType::Bool, match_pattern_null),
        ],
    );

    let string_null = graph.call_values("string", vec![Value::Null]);
    let string_nil = graph.call_values("string", vec![Value::xml_nil()]);
    let string_bool = graph.call_values("string", vec![Value::Bool(false)]);
    let string_int = graph.call_values("string", vec![Value::Int(-42)]);
    add_group(
        &mut target,
        &mut scopes,
        "String",
        vec![
            ("Null", ScalarType::String, string_null),
            ("Nil", ScalarType::String, string_nil),
            ("Bool", ScalarType::String, string_bool),
            ("Int", ScalarType::String, string_int),
        ],
    );

    let missing_null = graph.call_values(
        "substitute_missing",
        vec![Value::Null, Value::String("fallback-null".into())],
    );
    let missing_nil = graph.call_values(
        "substitute_missing",
        vec![Value::xml_nil(), Value::String("fallback-nil".into())],
    );
    let missing_empty = graph.call_values(
        "substitute_missing",
        vec![
            Value::String(String::new()),
            Value::String("fallback-empty".into()),
        ],
    );
    let missing_int = graph.call_values("substitute_missing", vec![Value::Int(0), Value::Int(9)]);
    let missing_xml_nil = graph.call_values("substitute_missing_with_xml_nil", vec![Value::Null]);
    add_group(
        &mut target,
        &mut scopes,
        "Missing",
        vec![
            ("Null", ScalarType::String, missing_null),
            ("Nil", ScalarType::String, missing_nil),
            ("Empty", ScalarType::String, missing_empty),
            ("Int", ScalarType::Int, missing_int),
            ("XmlNil", ScalarType::String, missing_xml_nil),
        ],
    );

    let nil_nil = graph.call_values("is_xml_nil", vec![Value::xml_nil()]);
    let nil_null = graph.call_values("is_xml_nil", vec![Value::Null]);
    let nil_empty = graph.call_values("is_xml_nil", vec![Value::String(String::new())]);
    add_group(
        &mut target,
        &mut scopes,
        "Nil",
        vec![
            ("Nil", ScalarType::Bool, nil_nil),
            ("Null", ScalarType::Bool, nil_null),
            ("Empty", ScalarType::Bool, nil_empty),
        ],
    );

    let path = |graph: &mut GraphBuilder, function: &str, values: &[&str]| {
        graph.call_values(
            function,
            values
                .iter()
                .map(|value| Value::String((*value).into()))
                .collect(),
        )
    };
    let mixed_folder = path(&mut graph, "get_folder", &[r"one/two\file.xml"]);
    let mixed_name = path(&mut graph, "remove_folder", &[r"one/two\file.xml"]);
    let extension = path(&mut graph, "get_fileext", &[r"one/two\archive.tar.gz"]);
    let url_folder = path(
        &mut graph,
        "get_folder",
        &["https://example.test/a/file.xml"],
    );
    let drive_folder = path(&mut graph, "get_folder", &[r"C:\work\data\file.xml"]);
    let mixed_base = path(
        &mut graph,
        "resolve_filepath",
        &[r"C:/work\data", "reports/out.xml"],
    );
    let mixed_path = path(
        &mut graph,
        "resolve_filepath",
        &["/var/data", r"reports\out.xml"],
    );
    let windows = path(
        &mut graph,
        "resolve_filepath",
        &[r"C:\work", "reports/out.xml"],
    );
    let url = path(
        &mut graph,
        "resolve_filepath",
        &["/ignored/base", "https://example.test/config.xml"],
    );
    let drive = path(
        &mut graph,
        "resolve_filepath",
        &[r"C:\ignored", r"D:\data\config.xml"],
    );
    let parent = path(
        &mut graph,
        "resolve_filepath",
        &[r"C:\work\data\", r"..\out.xml"],
    );
    add_group(
        &mut target,
        &mut scopes,
        "Paths",
        vec![
            ("MixedFolder", ScalarType::String, mixed_folder),
            ("MixedName", ScalarType::String, mixed_name),
            ("Extension", ScalarType::String, extension),
            ("UrlFolder", ScalarType::String, url_folder),
            ("DriveFolder", ScalarType::String, drive_folder),
            ("MixedBase", ScalarType::String, mixed_base),
            ("MixedPath", ScalarType::String, mixed_path),
            ("Windows", ScalarType::String, windows),
            ("Url", ScalarType::String, url),
            ("Drive", ScalarType::String, drive),
            ("Parent", ScalarType::String, parent),
        ],
    );

    let year = graph.call_values(
        "year_from_datetime",
        vec![Value::String("-0001-12-31T24:00:00.0Z".into())],
    );
    let month = graph.call_values(
        "month_from_datetime",
        vec![Value::String("2000-02-29T24:00:00".into())],
    );
    let day = graph.call_values(
        "day_from_datetime",
        vec![Value::String("1999-12-31T24:00:00".into())],
    );
    let weekday = graph.call_values("weekday", vec![Value::String("1999-12-31T24:00:00".into())]);
    let hour = graph.call_values(
        "hours_from_datetime",
        vec![Value::String("1999-12-31T24:00:00.000-05:00".into())],
    );
    let minute = graph.call_values(
        "minutes_from_datetime",
        vec![Value::String("-0004-02-29T23:59:59.5+14:00".into())],
    );
    let time = graph.call_values(
        "time_from_datetime",
        vec![Value::String("2001-12-17T09:30:02.5+05:00".into())],
    );
    let composed = graph.call_values(
        "datetime_from_date_and_time",
        vec![
            Value::String("2024-02-29+05:30".into()),
            Value::String("09:08:07.125+05:30".into()),
        ],
    );
    let parts = graph.call_values(
        "datetime_from_parts",
        vec![
            Value::String("2024".into()),
            Value::Int(2),
            Value::Float(29.0),
            Value::Int(9),
            Value::Int(8),
            Value::Int(7),
            Value::Float(125.5),
            Value::Int(330),
        ],
    );
    let coerced = graph.call_values(
        "coerce_datetime",
        vec![Value::String("2031-08-17+05:45".into())],
    );
    let parsed_date = graph.call_values(
        "parse_date",
        vec![
            Value::String("315 2004 +01:00".into()),
            Value::String("[d] [Y] [Z]".into()),
        ],
    );
    let parsed_datetime = graph.call_values(
        "parse_datetime",
        vec![
            Value::String("1.December.10 03:2:39 p.m. +01:00".into()),
            Value::String("[D].[MNn].[Y,2-2] [h]:[m]:[s] [P] [Z]".into()),
        ],
    );
    let parsed_time = graph.call_values(
        "parse_time",
        vec![Value::Float(953.0), Value::String("[H,1-1][m,2-2]".into())],
    );
    let added_datetime = graph.call_values(
        "datetime_add",
        vec![
            Value::String("2024-01-31T23:30:00.25Z".into()),
            Value::String("P1M1DT1H30M0.75S".into()),
        ],
    );
    let edifact_datetime = graph.call_values(
        "edifact_to_datetime",
        vec![
            Value::String("202402291305PDT".into()),
            Value::String("303".into()),
        ],
    );
    let null = graph.call_values("month_from_datetime", vec![Value::Null]);
    add_group(
        &mut target,
        &mut scopes,
        "Temporal",
        vec![
            ("Year", ScalarType::Int, year),
            ("Month", ScalarType::Int, month),
            ("Day", ScalarType::Int, day),
            ("Weekday", ScalarType::Int, weekday),
            ("Hour", ScalarType::Int, hour),
            ("Minute", ScalarType::Int, minute),
            ("Time", ScalarType::String, time),
            ("Composed", ScalarType::String, composed),
            ("Parts", ScalarType::String, parts),
            ("Coerced", ScalarType::String, coerced),
            ("ParsedDate", ScalarType::String, parsed_date),
            ("ParsedDatetime", ScalarType::String, parsed_datetime),
            ("ParsedTime", ScalarType::String, parsed_time),
            ("AddedDatetime", ScalarType::String, added_datetime),
            ("EdifactDatetime", ScalarType::String, edifact_datetime),
            ("Null", ScalarType::String, null),
        ],
    );

    let fail_type = graph.source("FailType");
    let bad_type = graph.call_values("normalize_space", vec![Value::Int(9)]);
    let safe_type = graph.literal(Value::String("safe-type".into()));
    let type_probe = graph.if_(fail_type, bad_type, safe_type);
    add_group(
        &mut target,
        &mut scopes,
        "Errors",
        vec![("Type", ScalarType::String, type_probe)],
    );

    Project {
        execution_contract: None,
        source: SchemaNode::group("Source", vec![bool_("FailType")]),
        target: SchemaNode::group("Target", target),
        source_path: None,
        target_path: None,
        source_options: Default::default(),
        target_options: Default::default(),
        extra_sources: Vec::new(),
        extra_targets: Vec::new(),
        failure_rules: Vec::new(),
        user_functions: Default::default(),
        graph: Graph { nodes: graph.nodes },
        root: Scope {
            children: scopes,
            ..Scope::default()
        },
    }
}

fn source(mode: ErrorMode) -> Instance {
    Instance::Group(
        (vec![(
            "FailType".into(),
            Instance::Scalar(Value::Bool(matches!(mode, ErrorMode::Type))),
        )])
        .into(),
    )
}

fn values(fields: Vec<(&str, Value)>) -> Instance {
    Instance::Group(
        (fields
            .into_iter()
            .map(|(name, value)| (name.into(), Instance::Scalar(value)))
            .collect::<Vec<_>>())
        .into(),
    )
}

fn expected() -> Instance {
    Instance::Group(
        (vec![
            (
                "Concat".into(),
                values(vec![
                    ("Empty", Value::String(String::new())),
                    ("Mixed", Value::String("false-71.25|done".into())),
                ]),
            ),
            (
                "Case".into(),
                values(vec![
                    ("Upper", Value::String("ALPHA BETA É".into())),
                    ("Lower", Value::String("mixed é".into())),
                ]),
            ),
            (
                "FormatNumber".into(),
                values(vec![
                    ("Grouped", Value::String("12,345.68".into())),
                    ("Negative", Value::String("[12.5]".into())),
                    ("Percent", Value::String("12.6%".into())),
                    ("Custom", Value::String("1.234,50".into())),
                    (
                        "ExactInteger",
                        Value::String("-9,223,372,036,854,775,808".into()),
                    ),
                ]),
            ),
            (
                "InteropScalar".into(),
                values(vec![
                    ("Boolean", Value::Bool(true)),
                    ("Positive", Value::Float(2.5)),
                    ("Floor", Value::Float(-3.0)),
                    ("Date", Value::String("10 Nov 2004 +01:00".into())),
                    (
                        "Datetime",
                        Value::String("DECEMBER 01, 2010 03:02:39 pm GMT+01:00".into()),
                    ),
                    ("Time", Value::String("09:53:00.125Z".into())),
                ]),
            ),
            (
                "Whitespace".into(),
                values(vec![
                    (
                        "Normalized",
                        Value::String("alpha beta\u{000b}gamma\u{00a0} delta".into()),
                    ),
                    ("Left", Value::String("\u{000b}\u{00a0}left \t".into())),
                    ("Right", Value::String(" \t right\u{00a0}\u{000b}".into())),
                ]),
            ),
            (
                "Length".into(),
                values(vec![
                    ("Unicode", Value::Int(5)),
                    ("Null", Value::Int(0)),
                    ("Nil", Value::Int(0)),
                ]),
            ),
            (
                "Split".into(),
                values(vec![
                    ("BeforeEmpty", Value::String(String::new())),
                    ("AfterEmpty", Value::String("alpha".into())),
                    ("BeforeMiss", Value::String(String::new())),
                    ("AfterMiss", Value::String(String::new())),
                    ("BeforeUnicode", Value::String("head".into())),
                    ("AfterUnicode", Value::String("tail🙂end".into())),
                ]),
            ),
            (
                "Translate".into(),
                values(vec![
                    ("Positional", Value::String("(12.3)".into())),
                    ("Removed", Value::String("abaaxkh".into())),
                    ("Duplicate", Value::String("xycxyc".into())),
                    ("Unicode", Value::String("aé\u{10348}".into())),
                    ("Empty", Value::String(String::new())),
                    ("Null", Value::String(String::new())),
                ]),
            ),
            (
                "ReplaceLiteral".into(),
                values(vec![
                    ("Metacharacters", Value::String("1*2[3)$4\\5".into())),
                    ("Dollar", Value::String("a$0$1\\c".into())),
                    ("Overlap", Value::String("ba".into())),
                    ("Null", Value::String(String::new())),
                ]),
            ),
            (
                "MatchPattern".into(),
                values(vec![
                    ("Whole", Value::Bool(true)),
                    ("Partial", Value::Bool(false)),
                    ("Newline", Value::Bool(false)),
                    ("Alternation", Value::Bool(false)),
                    ("Null", Value::Bool(true)),
                ]),
            ),
            (
                "String".into(),
                values(vec![
                    ("Null", Value::String(String::new())),
                    ("Nil", Value::String(String::new())),
                    ("Bool", Value::String("false".into())),
                    ("Int", Value::String("-42".into())),
                ]),
            ),
            (
                "Missing".into(),
                values(vec![
                    ("Null", Value::String("fallback-null".into())),
                    ("Nil", Value::String("fallback-nil".into())),
                    ("Empty", Value::String(String::new())),
                    ("Int", Value::Int(0)),
                    ("XmlNil", Value::xml_nil()),
                ]),
            ),
            (
                "Nil".into(),
                values(vec![
                    ("Nil", Value::Bool(true)),
                    ("Null", Value::Bool(false)),
                    ("Empty", Value::Bool(false)),
                ]),
            ),
            (
                "Paths".into(),
                values(vec![
                    ("MixedFolder", Value::String("one/two\\".into())),
                    ("MixedName", Value::String("file.xml".into())),
                    ("Extension", Value::String(".gz".into())),
                    ("UrlFolder", Value::String("https://example.test/a/".into())),
                    ("DriveFolder", Value::String("C:\\work\\data\\".into())),
                    (
                        "MixedBase",
                        Value::String("C:/work\\data/reports/out.xml".into()),
                    ),
                    (
                        "MixedPath",
                        Value::String("/var/data\\reports\\out.xml".into()),
                    ),
                    ("Windows", Value::String("C:\\work\\reports/out.xml".into())),
                    (
                        "Url",
                        Value::String("https://example.test/config.xml".into()),
                    ),
                    ("Drive", Value::String("D:\\data\\config.xml".into())),
                    ("Parent", Value::String("C:\\work\\out.xml".into())),
                ]),
            ),
            (
                "Temporal".into(),
                values(vec![
                    ("Year", Value::Int(1)),
                    ("Month", Value::Int(3)),
                    ("Day", Value::Int(1)),
                    ("Weekday", Value::Int(6)),
                    ("Hour", Value::Int(0)),
                    ("Minute", Value::Int(59)),
                    ("Time", Value::String("09:30:02.5+05:00".into())),
                    (
                        "Composed",
                        Value::String("2024-02-29T09:08:07.125+05:30".into()),
                    ),
                    (
                        "Parts",
                        Value::String("2024-02-29T09:08:07.1255+05:30".into()),
                    ),
                    ("Coerced", Value::String("2031-08-17T00:00:00+05:45".into())),
                    ("ParsedDate", Value::String("2004-11-10+01:00".into())),
                    (
                        "ParsedDatetime",
                        Value::String("2010-12-01T15:02:39+01:00".into()),
                    ),
                    ("ParsedTime", Value::String("09:53:00".into())),
                    (
                        "AddedDatetime",
                        Value::String("2024-03-02T01:00:01Z".into()),
                    ),
                    (
                        "EdifactDatetime",
                        Value::String("2024-02-29T13:05:00-09:00".into()),
                    ),
                    ("Null", Value::Null),
                ]),
            ),
            (
                "Errors".into(),
                values(vec![("Type", Value::String("safe-type".into()))]),
            ),
        ])
        .into(),
    )
}

#[test]
fn scalar_function_wrong_arity_is_rejected_before_codegen() {
    let mut project = scalar_function_project();
    let (node_id, args) = project
        .graph
        .nodes
        .iter_mut()
        .find_map(|(&id, node)| match node {
            Node::Call { function, args } if function == "resolve_filepath" && args.len() == 2 => {
                Some((id, args))
            }
            _ => None,
        })
        .expect("scalar function fixture has a valid resolve_filepath call");
    args.pop();

    let issues = engine::validate(&project);
    assert_eq!(issues.len(), 1, "{issues:#?}");
    assert_eq!(issues[0].location, format!("graph node {node_id}"));
    assert_eq!(
        issues[0].message,
        "function `resolve_filepath` expects exactly 2 argument(s), got 1"
    );
}

#[test]
fn scalar_function_batch_matches_engine_and_generated_backends() -> TestResult<()> {
    let project = scalar_function_project();
    let issues = engine::validate(&project);
    assert!(issues.is_empty(), "validation issues: {issues:#?}");
    assert_eq!(engine::run(&project, &source(ErrorMode::None))?, expected());
    let error = engine::run(&project, &source(ErrorMode::Type))
        .expect_err("selected invalid function call must fail");
    assert!(matches!(error, engine::EngineError::Function(_)));
    assert_eq!(
        error.to_string(),
        "`normalize_space` cannot accept a int argument"
    );

    let directory = TempDir::new("scalar_functions")?;
    let project_path = directory.0.join("scalar-functions.json");
    std::fs::write(&project_path, serde_json::to_vec_pretty(&project)?)?;

    let rust_output = directory.0.join("rust");
    generate_project(
        &project_path,
        &rust_output,
        GenerateTarget::Rust {
            runtime_path: Path::new(env!("CARGO_MANIFEST_DIR")).join("../codegen-runtime"),
        },
    )?;
    std::fs::write(
        rust_output.join("src/main.rs"),
        include_str!("fixtures/scalar_functions_rust_harness.rs.txt"),
    )?;
    let rust = Command::new("cargo")
        .args(["run", "--quiet"])
        .current_dir(&rust_output)
        .env("CARGO_BUILD_BUILD_DIR", directory.0.join("cargo-target"))
        .env("CARGO_TARGET_DIR", directory.0.join("cargo-target"))
        .isolated_output()?;
    assert!(
        rust.status.success(),
        "generated Rust scalar functions failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&rust.stdout),
        String::from_utf8_lossy(&rust.stderr)
    );

    let csharp_output = directory.0.join("csharp");
    generate_project(&project_path, &csharp_output, GenerateTarget::CSharp)?;
    let harness = csharp_output.join("Harness");
    std::fs::create_dir(&harness)?;
    std::fs::write(
        harness.join("Harness.csproj"),
        r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net10.0</TargetFramework>
    <ImplicitUsings>enable</ImplicitUsings>
    <Nullable>enable</Nullable>
    <TreatWarningsAsErrors>true</TreatWarningsAsErrors>
    <InvariantGlobalization>true</InvariantGlobalization>
  </PropertyGroup>
  <ItemGroup>
    <ProjectReference Include="../Ferrule.Generated.csproj" />
  </ItemGroup>
</Project>
"#,
    )?;
    std::fs::write(
        harness.join("Program.cs"),
        include_str!("fixtures/scalar_functions_csharp_harness.cs.txt"),
    )?;
    let csharp = dotnet_command(&csharp_output)
        .args([
            "run",
            "--project",
            "Harness/Harness.csproj",
            "--configuration",
            "Release",
        ])
        .current_dir(&csharp_output)
        .isolated_output()?;
    assert!(
        csharp.status.success(),
        "generated C# scalar functions failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&csharp.stdout),
        String::from_utf8_lossy(&csharp.stderr)
    );
    Ok(())
}
