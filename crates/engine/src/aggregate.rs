use functions::{AggregateError, AggregateFunction};
use ir::Value;

use crate::EngineError;

const fn to_function(function: mapping::AggregateOp) -> AggregateFunction {
    use mapping::AggregateOp;
    match function {
        AggregateOp::Count => AggregateFunction::Count,
        AggregateOp::ArrayCount => AggregateFunction::ArrayCount,
        AggregateOp::Sum => AggregateFunction::Sum,
        AggregateOp::Avg => AggregateFunction::Avg,
        AggregateOp::Min => AggregateFunction::Min,
        AggregateOp::Max => AggregateFunction::Max,
        AggregateOp::Join => AggregateFunction::Join,
        AggregateOp::ItemAt => AggregateFunction::ItemAt,
        AggregateOp::DecimalSum => AggregateFunction::DecimalSum,
        AggregateOp::LastPresentText => AggregateFunction::LastPresentText,
        AggregateOp::LastDistinctText => AggregateFunction::LastDistinctText,
        AggregateOp::CountDistinctText => AggregateFunction::CountDistinctText,
    }
}

fn map_error(function: mapping::AggregateOp, error: AggregateError) -> EngineError {
    match error {
        AggregateError::IntegerOverflow => EngineError::AggregateIntegerOverflow { function },
        AggregateError::NonFinite => EngineError::AggregateNonFinite { function },
        AggregateError::UnsupportedScalar { found } => {
            EngineError::AggregateUnsupportedScalar { function, found }
        }
        AggregateError::Decimal { source } => EngineError::AggregateDecimal { function, source },
        AggregateError::Function(error) => EngineError::Function(error),
    }
}

/// Decimal folds advance before another projected operand is evaluated. Other
/// reductions retain their existing eager value collection.
pub(crate) fn collect_value(
    function: mapping::AggregateOp,
    values: &mut Vec<Value>,
    value: Value,
) -> Result<(), EngineError> {
    functions::collect_aggregate_value(to_function(function), values, value)
        .map_err(|error| map_error(function, error))
}

/// Applies one aggregate over the per-item values of a collection.
/// `item_count` counts items, not non-null values.
pub(crate) fn aggregate(
    function: mapping::AggregateOp,
    item_count: usize,
    values: &[Value],
    arg: Option<Value>,
) -> Result<Value, EngineError> {
    functions::aggregate(to_function(function), item_count, values, arg)
        .map_err(|error| map_error(function, error))
}

/// Total scalar order used by scope sorting.
pub(crate) fn sort_value_ordering(left: &Value, right: &Value) -> std::cmp::Ordering {
    functions::compare_scope_sort_values(left, right)
}

#[cfg(test)]
mod text_selection_tests {
    use super::*;
    use mapping::AggregateOp;

    fn text(value: &str) -> Value {
        Value::String(value.into())
    }

    #[test]
    fn distinct_count_reports_typed_errors_and_resets_between_reductions() {
        let op = AggregateOp::CountDistinctText;
        let count = |values: &[Value]| aggregate(op, values.len(), values, None);
        for value in [Value::Bool(false), Value::json_null()] {
            assert!(matches!(count(std::slice::from_ref(&value)),
                Err(EngineError::AggregateUnsupportedScalar { function, found })
                if function == op && found == value.type_name()));
        }
        assert!(matches!(
            aggregate(op, 0, &[], Some(Value::Null)),
            Err(EngineError::Function(
                functions::FunctionError::InvalidArgument {
                    function: "count_distinct_text",
                    message: "does not accept an argument",
                }
            ))
        ));
        let mut keys: Vec<_> = (0..4096).map(|i| Value::String(i.to_string())).collect();
        keys.push(keys[0].clone());
        assert_eq!(count(&keys).unwrap(), Value::Int(4096));
        keys.push(text("extra"));
        assert!(matches!(
            count(&keys),
            Err(EngineError::Function(
                functions::FunctionError::InvalidArgument {
                    function: "count_distinct_text",
                    message: "exceeds 4096 distinct values",
                }
            ))
        ));
        let values = [
            text("é"),
            text("e\u{301}"),
            Value::xml_nil(),
            text(""),
            Value::Null,
            text("é"),
        ];
        assert_eq!(count(&values).unwrap(), Value::Int(3));
    }

    #[test]
    fn ordered_text_selection_keeps_distinct_order_and_presence() {
        let cases = [
            (vec![], Value::Null, Value::Null),
            (vec![Value::Null], Value::Null, Value::Null),
            (vec![text("A"), text("B"), text("A")], text("A"), text("B")),
            (
                vec![text("A"), Value::Null, text("B"), Value::Null],
                text("B"),
                text("B"),
            ),
            (vec![text("A"), text(""), text("A")], text("A"), text("")),
            (
                vec![text(" X "), text("X"), text(" X ")],
                text(" X "),
                text("X"),
            ),
            (
                vec![text("é"), text("e\u{301}"), text("é")],
                text("é"),
                text("e\u{301}"),
            ),
        ];
        for (values, last, distinct) in cases {
            assert_eq!(
                aggregate(AggregateOp::LastPresentText, values.len(), &values, None).unwrap(),
                last
            );
            assert_eq!(
                aggregate(AggregateOp::LastDistinctText, values.len(), &values, None).unwrap(),
                distinct
            );
        }
    }

    #[test]
    fn ordered_text_selection_refuses_other_kinds_without_retaining_failed_state() {
        for function in [AggregateOp::LastPresentText, AggregateOp::LastDistinctText] {
            for invalid in [
                Value::json_null(),
                Value::xml_nil(),
                Value::Int(1),
                Value::Float(0.25),
                Value::Bool(true),
                Value::decimal(ir::Decimal96::ZERO),
            ] {
                let expected_kind = invalid.type_name();
                for position in 0..3 {
                    let mut values = vec![text("A"), text("B"), text("A")];
                    values[position] = invalid.clone();
                    assert!(
                        matches!(aggregate(function, values.len(), &values, None), Err(EngineError::AggregateUnsupportedScalar { function: actual, found }) if actual == function && found == expected_kind)
                    );
                    let expected = if function == AggregateOp::LastPresentText {
                        text("A")
                    } else {
                        text("B")
                    };
                    assert_eq!(
                        aggregate(function, 3, &[text("A"), text("B"), text("A")], None).unwrap(),
                        expected
                    );
                }
            }
            let expected_function = if function == AggregateOp::LastPresentText {
                "last_present_text"
            } else {
                "last_distinct_text"
            };
            assert!(matches!(
                aggregate(function, 1, &[text("A")], Some(Value::Null)),
                Err(EngineError::Function(
                    functions::FunctionError::InvalidArgument { function, .. }
                )) if function == expected_function
            ));
        }
    }
}

#[cfg(test)]
mod decimal_tests {
    use super::*;

    #[test]
    fn decimal_numeric_aggregates_fail_without_dropping_any_position() {
        for function in [
            mapping::AggregateOp::Sum,
            mapping::AggregateOp::Avg,
            mapping::AggregateOp::Min,
            mapping::AggregateOp::Max,
        ] {
            for index in 0..3 {
                let mut values = vec![Value::Int(1), Value::Int(2), Value::Int(3)];
                values[index] = Value::decimal(ir::Decimal96::parse_exact("0.1").unwrap());
                assert!(matches!(
                    aggregate(function, 3, &values, None),
                    Err(EngineError::AggregateUnsupportedScalar {
                        found: "decimal",
                        ..
                    })
                ));
            }
        }
        let decimal = Value::decimal(ir::Decimal96::parse_exact("9007199254740993").unwrap());
        assert_eq!(
            aggregate(
                mapping::AggregateOp::Count,
                1,
                std::slice::from_ref(&decimal),
                None
            )
            .unwrap(),
            Value::Int(1)
        );
        assert_eq!(
            aggregate(
                mapping::AggregateOp::ItemAt,
                1,
                std::slice::from_ref(&decimal),
                Some(Value::Int(1))
            )
            .unwrap(),
            decimal
        );
        assert_eq!(
            aggregate(
                mapping::AggregateOp::Join,
                1,
                std::slice::from_ref(&decimal),
                None
            )
            .unwrap(),
            Value::String("9007199254740993".into())
        );
        assert!(matches!(
            aggregate(
                mapping::AggregateOp::ItemAt,
                1,
                &[Value::Int(1)],
                Some(decimal)
            ),
            Err(EngineError::AggregateUnsupportedScalar { .. })
        ));
    }

    #[test]
    fn decimal_sorting_keeps_a_separate_exact_domain() {
        let a = Value::decimal(ir::Decimal96::parse_exact("9007199254740992").unwrap());
        let b = Value::decimal(ir::Decimal96::parse_exact("9007199254740993").unwrap());
        assert_eq!(sort_value_ordering(&a, &b), std::cmp::Ordering::Less);
        assert_eq!(
            sort_value_ordering(&a, &Value::Int(9007199254740992)),
            std::cmp::Ordering::Greater
        );
        assert_eq!(sort_value_ordering(&a, &a), std::cmp::Ordering::Equal);
    }
}
