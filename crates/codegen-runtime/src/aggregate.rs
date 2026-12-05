use functions::AggregateError;
pub use functions::AggregateFunction;

use crate::{RuntimeError, Value};

fn map_error(function: AggregateFunction, error: AggregateError) -> RuntimeError {
    match error {
        AggregateError::IntegerOverflow => RuntimeError::AggregateIntegerOverflow { function },
        AggregateError::NonFinite => RuntimeError::AggregateNonFinite { function },
        AggregateError::UnsupportedScalar { found } => {
            RuntimeError::AggregateUnsupportedScalar { function, found }
        }
        AggregateError::Decimal { source } => RuntimeError::AggregateDecimal { function, source },
        AggregateError::Function(error) => RuntimeError::Function(error),
    }
}

/// Append an ordinary aggregate operand, or advance a decimal fold immediately.
/// Decimal projection failures and arithmetic failures therefore keep input
/// order. A failed append leaves the previously collected values unchanged.
pub fn collect_aggregate_value(
    function: AggregateFunction,
    values: &mut Vec<Value>,
    value: Value,
) -> Result<(), RuntimeError> {
    functions::collect_aggregate_value(function, values, value)
        .map_err(|error| map_error(function, error))
}

/// Applies one aggregate after generated code has evaluated every item value.
pub fn aggregate(
    function: AggregateFunction,
    values: &[Value],
    arg: Option<Value>,
) -> Result<Value, RuntimeError> {
    functions::aggregate(function, values.len(), values, arg)
        .map_err(|error| map_error(function, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_values_are_never_skipped_by_legacy_numeric_aggregates() {
        for function in [
            AggregateFunction::Sum,
            AggregateFunction::Avg,
            AggregateFunction::Min,
            AggregateFunction::Max,
        ] {
            for index in 0..3 {
                let mut values = vec![Value::Int(1), Value::Int(2), Value::Int(3)];
                values[index] = Value::decimal(ir::Decimal96::parse_exact("0.1").unwrap());
                assert_eq!(
                    aggregate(function, &values, None),
                    Err(RuntimeError::AggregateUnsupportedScalar {
                        function,
                        found: "decimal"
                    })
                );
            }
        }
        let decimal = Value::decimal(ir::Decimal96::parse_exact("9007199254740993").unwrap());
        assert_eq!(
            aggregate(
                AggregateFunction::Count,
                std::slice::from_ref(&decimal),
                None
            ),
            Ok(Value::Int(1))
        );
        assert_eq!(
            aggregate(
                AggregateFunction::ItemAt,
                std::slice::from_ref(&decimal),
                Some(Value::Int(1))
            ),
            Ok(decimal.clone())
        );
        assert_eq!(
            aggregate(
                AggregateFunction::Join,
                std::slice::from_ref(&decimal),
                None
            ),
            Ok(Value::String("9007199254740993".into()))
        );
        assert_eq!(
            aggregate(AggregateFunction::ItemAt, &[Value::Int(1)], Some(decimal)),
            Err(RuntimeError::AggregateUnsupportedScalar {
                function: AggregateFunction::ItemAt,
                found: "decimal"
            })
        );
    }

    #[test]
    fn exact_integer_and_mixed_numeric_reductions_match_engine_contracts() {
        assert_eq!(
            aggregate(
                AggregateFunction::Sum,
                &[Value::Int(9_007_199_254_740_992), Value::Int(1)],
                None,
            ),
            Ok(Value::Int(9_007_199_254_740_993))
        );
        assert_eq!(
            aggregate(
                AggregateFunction::Sum,
                &[Value::Int(i64::MAX), Value::Int(1)],
                None,
            ),
            Err(RuntimeError::AggregateIntegerOverflow {
                function: AggregateFunction::Sum,
            })
        );
        let precise = [
            Value::Int(9_007_199_254_740_993),
            Value::Float(9_007_199_254_740_992.0),
        ];
        assert_eq!(
            aggregate(AggregateFunction::Min, &precise, None),
            Ok(Value::Float(9_007_199_254_740_992.0))
        );
        assert_eq!(
            aggregate(AggregateFunction::Max, &precise, None),
            Ok(Value::Int(9_007_199_254_740_993))
        );
    }

    #[test]
    fn finite_compensation_empty_values_and_text_operations_match_engine_contracts() {
        assert_eq!(
            aggregate(
                AggregateFunction::Avg,
                &[Value::Float(f64::MAX), Value::Float(f64::MAX)],
                None,
            ),
            Ok(Value::Float(f64::MAX))
        );
        assert_eq!(
            aggregate(AggregateFunction::Count, &[], None),
            Ok(Value::Int(0))
        );
        assert_eq!(
            aggregate(AggregateFunction::Sum, &[], None),
            Ok(Value::Int(0))
        );
        assert_eq!(
            aggregate(AggregateFunction::Avg, &[], None),
            Ok(Value::Null)
        );
        assert_eq!(
            aggregate(
                AggregateFunction::Join,
                &[
                    Value::String("a".into()),
                    Value::Null,
                    Value::xml_nil(),
                    Value::String("b".into()),
                ],
                Some(Value::String("|".into())),
            ),
            Ok(Value::String("a||b".into()))
        );
        assert_eq!(
            aggregate(
                AggregateFunction::ItemAt,
                &[Value::String("a".into()), Value::String("b".into())],
                Some(Value::Float(1.5)),
            ),
            Ok(Value::String("b".into()))
        );
    }

    #[test]
    fn non_finite_values_and_results_remain_typed() {
        for function in [
            AggregateFunction::Sum,
            AggregateFunction::Avg,
            AggregateFunction::Min,
            AggregateFunction::Max,
        ] {
            assert_eq!(
                aggregate(function, &[Value::String("inf".into())], None),
                Err(RuntimeError::AggregateNonFinite { function })
            );
        }
        assert_eq!(
            aggregate(
                AggregateFunction::Sum,
                &[Value::Float(f64::MAX), Value::Float(f64::MAX)],
                None,
            ),
            Err(RuntimeError::AggregateNonFinite {
                function: AggregateFunction::Sum,
            })
        );
    }

    #[test]
    fn equal_signed_zero_preserves_the_first_numeric_value() {
        for values in [
            [Value::Float(-0.0), Value::Float(0.0), Value::Int(0)],
            [Value::Float(0.0), Value::Float(-0.0), Value::Int(0)],
        ] {
            let Value::Float(first) = values[0] else {
                panic!("first value is a float");
            };
            for function in [AggregateFunction::Min, AggregateFunction::Max] {
                let Ok(Value::Float(value)) = aggregate(function, &values, None) else {
                    panic!("aggregate returns the first equal float");
                };
                assert_eq!(value.to_bits(), first.to_bits());
            }
        }
    }
}
