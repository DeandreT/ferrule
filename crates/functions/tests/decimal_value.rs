use functions::{FunctionError, call};
use ir::{Decimal96, DecimalError, Value};

fn dec(text: &str) -> Value {
    Value::decimal(Decimal96::parse_exact(text).unwrap())
}

#[test]
fn decimal_text_is_exact_and_unsupported_legacy_calls_refuse_it() {
    let value = dec("9007199254740993.1");
    assert_eq!(
        call("string", std::slice::from_ref(&value)),
        Ok(Value::String("9007199254740993.1".into()))
    );
    assert_eq!(
        call("concat", &[value.clone(), Value::String("!".into())]),
        Ok(Value::String("9007199254740993.1!".into()))
    );
    assert_eq!(
        call("is_numeric", std::slice::from_ref(&value)),
        Ok(Value::Bool(true))
    );
    for function in ["to_number", "boolean", "positive", "floor"] {
        assert!(
            matches!(
                call(function, std::slice::from_ref(&value)),
                Err(FunctionError::TypeMismatch { got: "decimal", .. })
            ),
            "{function}"
        );
    }
    for arguments in [
        vec![value.clone(), Value::Int(1)],
        vec![Value::Int(1), value.clone()],
    ] {
        assert_eq!(
            call("sqlite_multiply", &arguments),
            Err(FunctionError::TypeMismatch {
                function: "sqlite_multiply",
                got: "decimal"
            })
        );
    }
    for absent in [Value::Null, Value::json_null()] {
        for arguments in [
            vec![value.clone(), absent.clone()],
            vec![absent, value.clone()],
        ] {
            assert_eq!(
                call("sqlite_multiply", &arguments),
                Err(FunctionError::TypeMismatch {
                    function: "sqlite_multiply",
                    got: "decimal"
                })
            );
        }
    }
}

#[test]
fn decimal_arithmetic_is_exact_supports_int_promotion_and_refuses_other_types() {
    assert_eq!(call("add", &[dec("0.1"), dec("0.2")]), Ok(dec("0.3")));
    assert_eq!(
        call("add", &[dec("9007199254740993.1"), Value::Int(1)]),
        Ok(dec("9007199254740994.1"))
    );
    assert_eq!(
        call("add", &[Value::Int(1), dec("9007199254740993.1")]),
        Ok(dec("9007199254740994.1"))
    );
    assert_eq!(
        call("add", &[dec("0.1"), Value::Int(2), dec("0.2")]),
        Ok(dec("2.3"))
    );

    assert_eq!(
        call("subtract", &[dec("100000000"), dec("100000000.01")]),
        Ok(dec("-0.01"))
    );
    assert_eq!(
        call("subtract", &[Value::Int(100_000_000), dec("0.01")]),
        Ok(dec("99999999.99"))
    );
    assert_eq!(
        call("subtract", &[dec("10"), Value::Int(3), dec("0.5")]),
        Ok(dec("6.5"))
    );

    assert_eq!(
        call("multiply", &[dec("0.09"), Value::Int(15)]),
        Ok(dec("1.35"))
    );
    assert_eq!(
        call("multiply", &[Value::Int(15), dec("0.09")]),
        Ok(dec("1.35"))
    );
    assert_eq!(
        call("multiply", &[dec("0.09"), Value::Int(15), dec("2")]),
        Ok(dec("2.7"))
    );

    assert_eq!(call("divide", &[dec("0.3"), dec("0.1")]), Ok(dec("3")));
    assert_eq!(
        call("divide", &[dec("1"), Value::Int(3)]),
        Ok(dec("0.3333333333333333333333333333"))
    );
    assert_eq!(
        call("divide", &[Value::Int(2), dec("3")]),
        Ok(dec("0.6666666666666666666666666667"))
    );

    for arguments in [
        [dec("1"), dec("0")],
        [dec("1"), Value::Int(0)],
        [Value::Int(1), dec("0")],
    ] {
        assert_eq!(call("divide", &arguments), Err(FunctionError::DivideByZero));
    }

    let max = dec("79228162514264337593543950335");
    for (function, arguments) in [
        ("add", vec![max.clone(), Value::Int(1)]),
        (
            "subtract",
            vec![dec("-79228162514264337593543950335"), Value::Int(1)],
        ),
        ("multiply", vec![max.clone(), Value::Int(2)]),
        ("divide", vec![max.clone(), dec("0.1")]),
    ] {
        assert_eq!(
            call(function, &arguments),
            Err(FunctionError::DecimalConversion {
                function,
                source: DecimalError::Overflow,
            }),
            "{function}"
        );
    }

    // All operands are validated left-to-right before folding.
    assert_eq!(
        call("add", &[max, Value::Int(1), Value::Float(0.5)]),
        Err(FunctionError::TypeMismatch {
            function: "add",
            got: "float",
        })
    );

    for function in ["add", "subtract", "multiply", "divide"] {
        for other in [
            Value::Float(1.0),
            Value::String("1".into()),
            Value::Bool(true),
            Value::Null,
            Value::json_null(),
            Value::xml_nil(),
        ] {
            let expected_got = other.type_name();
            for arguments in [[dec("1"), other.clone()], [other, dec("1")]] {
                assert_eq!(
                    call(function, &arguments),
                    Err(FunctionError::TypeMismatch {
                        function,
                        got: expected_got,
                    }),
                    "{function} with {expected_got}"
                );
            }
        }
    }
}

#[test]
fn decimal_comparisons_are_exact_preserve_null_false_and_refuse_other_domains() {
    let high = dec("9007199254740993");
    let low = dec("9007199254740992");
    assert_eq!(
        call("equal", &[high.clone(), high.clone()]),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        call("equal", &[high.clone(), low.clone()]),
        Ok(Value::Bool(false))
    );
    assert_eq!(
        call("not_equal", &[high.clone(), low.clone()]),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        call("greater_than", &[high.clone(), low.clone()]),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        call("less_than", &[low.clone(), high.clone()]),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        call("less_or_equal", &[low.clone(), high.clone()]),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        call("greater_or_equal", &[high.clone(), high.clone()]),
        Ok(Value::Bool(true))
    );

    assert_eq!(
        call("equal", &[high.clone(), Value::Int(9_007_199_254_740_993)]),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        call(
            "greater_than",
            &[high.clone(), Value::Int(9_007_199_254_740_992)]
        ),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        call(
            "less_than",
            &[Value::Int(9_007_199_254_740_992), high.clone()]
        ),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        call(
            "equal",
            &[Value::Int(i64::MIN), dec("-9223372036854775808")]
        ),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        call("equal", &[dec("9223372036854775807"), Value::Int(i64::MAX)]),
        Ok(Value::Bool(true))
    );
    assert_eq!(
        call("equal", &[dec("1.00"), Value::Int(1)]),
        Ok(Value::Bool(true))
    );

    for function in [
        "equal",
        "not_equal",
        "less_than",
        "greater_than",
        "less_or_equal",
        "greater_or_equal",
    ] {
        for absent in [Value::Null, Value::json_null(), Value::xml_nil()] {
            for arguments in [[high.clone(), absent.clone()], [absent, high.clone()]] {
                assert_eq!(
                    call(function, &arguments),
                    Ok(Value::Bool(false)),
                    "{function}"
                );
            }
        }
        for other in [
            Value::Float(1.0),
            Value::String("9007199254740993".into()),
            Value::Bool(true),
        ] {
            for arguments in [[high.clone(), other.clone()], [other, high.clone()]] {
                assert_eq!(
                    call(function, &arguments),
                    Err(FunctionError::TypeMismatch {
                        function,
                        got: "decimal",
                    }),
                    "{function}"
                );
            }
        }
    }
}

#[test]
fn format_number_formats_decimals_without_binary_float_conversion() {
    assert_eq!(
        call(
            "format_number",
            &[
                dec("9007199254740993.125"),
                Value::String("#,##0.00".into())
            ]
        ),
        Ok(Value::String("9,007,199,254,740,993.13".into()))
    );
    assert_eq!(
        call(
            "format_number",
            &[dec("9007199254740993.125"), Value::String("0.000".into())]
        ),
        Ok(Value::String("9007199254740993.125".into()))
    );
    assert_eq!(
        call(
            "format_number",
            &[
                dec("-1234.567"),
                Value::String("#,##0.00;(#,##0.00)".into())
            ]
        ),
        Ok(Value::String("(1,234.57)".into()))
    );
    assert_eq!(
        call(
            "format_number",
            &[dec("0.125"), Value::String("0.0%".into())]
        ),
        Ok(Value::String("12.5%".into()))
    );
    assert_eq!(
        call("format_number", &[dec("0"), Value::String("0.00".into())]),
        Ok(Value::String("0.00".into()))
    );
    assert_eq!(
        call(
            "format_number",
            &[
                dec("79228162514264337593543950335"),
                Value::String("#,##0".into())
            ]
        ),
        Ok(Value::String(
            "79,228,162,514,264,337,593,543,950,335".into()
        ))
    );
}
