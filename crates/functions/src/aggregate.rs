//! Scalar aggregate reductions shared by the interpreter and Rust runtime.

use ir::Value;

use crate::FunctionError;
use crate::ordering::compare_int_float;

/// A scalar reduction over one source collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AggregateFunction {
    Count,
    ArrayCount,
    Sum,
    Avg,
    Min,
    Max,
    Join,
    ItemAt,
    DecimalSum,
    LastPresentText,
    LastDistinctText,
    CountDistinctText,
}

#[derive(Debug, PartialEq)]
pub enum AggregateError {
    IntegerOverflow,
    NonFinite,
    UnsupportedScalar { found: &'static str },
    Decimal { source: ir::DecimalError },
    Function(FunctionError),
}

/// Append an ordinary aggregate operand, or advance a decimal fold immediately.
/// Decimal projection failures and arithmetic failures therefore keep input
/// order. A failed append leaves the previously collected values unchanged.
pub fn collect_aggregate_value(
    function: AggregateFunction,
    values: &mut Vec<Value>,
    value: Value,
) -> Result<(), AggregateError> {
    if function == AggregateFunction::DecimalSum {
        let total = aggregate(function, values.len(), values, None)?;
        let total = aggregate(function, 2, &[total, value], None)?;
        values.clear();
        values.push(total);
    } else {
        values.push(value);
    }
    Ok(())
}

/// Applies one aggregate over the per-item values of a collection.
/// `item_count` counts items, not non-null values.
pub fn aggregate(
    function: AggregateFunction,
    item_count: usize,
    values: &[Value],
    arg: Option<Value>,
) -> Result<Value, AggregateError> {
    match function {
        AggregateFunction::CountDistinctText => {
            if arg.is_some() {
                return Err(AggregateError::Function(FunctionError::InvalidArgument {
                    function: "count_distinct_text",
                    message: "does not accept an argument",
                }));
            }
            let mut seen = std::collections::HashSet::new();
            for value in values {
                match value {
                    Value::Null | Value::XmlNil(_) => {}
                    Value::String(s) => {
                        if seen.len() == 4096 && !seen.contains(s.as_str()) {
                            return Err(AggregateError::Function(FunctionError::InvalidArgument {
                                function: "count_distinct_text",
                                message: "exceeds 4096 distinct values",
                            }));
                        }
                        seen.insert(s.as_str());
                    }
                    other => {
                        return Err(AggregateError::UnsupportedScalar {
                            found: other.type_name(),
                        });
                    }
                }
            }
            Ok(Value::Int(seen.len() as i64))
        }
        AggregateFunction::LastPresentText | AggregateFunction::LastDistinctText => {
            if arg.is_some() {
                return Err(AggregateError::Function(FunctionError::InvalidArgument {
                    function: if function == AggregateFunction::LastPresentText {
                        "last_present_text"
                    } else {
                        "last_distinct_text"
                    },
                    message: "does not accept an argument",
                }));
            }
            let distinct = function == AggregateFunction::LastDistinctText;
            let mut seen = std::collections::HashSet::new();
            let mut selected = None;
            for value in values {
                if matches!(value, Value::Null) {
                    continue;
                }
                let Value::String(text) = value else {
                    return Err(AggregateError::UnsupportedScalar {
                        found: value.type_name(),
                    });
                };
                if !distinct || seen.insert(text.as_str()) {
                    selected = Some(text.clone());
                }
            }
            Ok(selected.map_or(Value::Null, Value::String))
        }
        AggregateFunction::DecimalSum => {
            if arg.is_some() {
                return Err(AggregateError::Function(FunctionError::InvalidArgument {
                    function: "decimal_sum",
                    message: "does not accept an argument",
                }));
            }
            let mut total = ir::Decimal96::ZERO;
            for value in values {
                let Value::Decimal(decimal) = value else {
                    return Err(AggregateError::UnsupportedScalar {
                        found: value.type_name(),
                    });
                };
                total = total
                    .add_rounded(**decimal)
                    .map_err(|source| AggregateError::Decimal { source })?;
            }
            Ok(Value::decimal(total))
        }
        AggregateFunction::Count => Ok(Value::Int(item_count as i64)),
        AggregateFunction::ArrayCount => {
            Err(AggregateError::Function(FunctionError::InvalidArgument {
                function: "array_count",
                message: "is only supported on direct collection aggregates",
            }))
        }
        AggregateFunction::Sum => {
            let numbers = numeric_values(values)?;
            if numbers.iter().all(|number| number.is_int()) {
                numbers
                    .iter()
                    .try_fold(0_i64, |sum, number| {
                        let NumericValue::Int(value) = number else {
                            return Ok(sum);
                        };
                        sum.checked_add(*value)
                            .ok_or(AggregateError::IntegerOverflow)
                    })
                    .map(Value::Int)
            } else {
                finite_float(compensated_sum(&numbers)?).map(Value::Float)
            }
        }
        AggregateFunction::Avg => {
            let numbers = numeric_values(values)?;
            if numbers.is_empty() {
                return Ok(Value::Null);
            }
            finite_float(compensated_average(&numbers)?).map(Value::Float)
        }
        AggregateFunction::Min | AggregateFunction::Max => {
            let numbers = numeric_values(values)?;
            let want = if function == AggregateFunction::Min {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            };
            let mut best: Option<NumericValue> = None;
            for value in numbers {
                match best {
                    None => best = Some(value),
                    Some(current) if value.cmp(current) == want => best = Some(value),
                    Some(_) => {}
                }
            }
            Ok(best.map_or(Value::Null, NumericValue::into_value))
        }
        AggregateFunction::Join => {
            let separator = arg.map(|value| value_text(&value)).unwrap_or_default();
            Ok(Value::String(
                values
                    .iter()
                    .filter(|value| !matches!(value, Value::Null | Value::JsonNull(_)))
                    .map(value_text)
                    .collect::<Vec<_>>()
                    .join(&separator),
            ))
        }
        AggregateFunction::ItemAt => {
            if matches!(arg, Some(Value::Decimal(_))) {
                return Err(AggregateError::UnsupportedScalar { found: "decimal" });
            }
            // 1-based, XPath style; anything out of range is Null.
            let index = arg.as_ref().and_then(|value| match value {
                Value::Int(value) => Some(*value),
                Value::Float(value) => Some(value.round() as i64),
                Value::String(value) => value.trim().parse().ok(),
                Value::Null
                | Value::JsonNull(_)
                | Value::XmlNil(_)
                | Value::Bool(_)
                | Value::Decimal(_) => None,
            });
            Ok(match index {
                Some(index) if index >= 1 => values
                    .get(index as usize - 1)
                    .cloned()
                    .unwrap_or(Value::Null),
                _ => Value::Null,
            })
        }
    }
}

#[derive(Clone, Copy)]
enum NumericValue {
    Int(i64),
    Float(f64),
}

impl NumericValue {
    const fn is_int(self) -> bool {
        matches!(self, Self::Int(_))
    }

    fn as_float(self) -> f64 {
        match self {
            Self::Int(value) => value as f64,
            Self::Float(value) => value,
        }
    }

    const fn into_value(self) -> Value {
        match self {
            Self::Int(value) => Value::Int(value),
            Self::Float(value) => Value::Float(value),
        }
    }

    fn cmp(self, other: Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Int(left), Self::Int(right)) => left.cmp(&right),
            (Self::Float(left), Self::Float(right)) => left
                .partial_cmp(&right)
                .unwrap_or(std::cmp::Ordering::Equal),
            (Self::Int(left), Self::Float(right)) => compare_int_float(left, right),
            (Self::Float(left), Self::Int(right)) => compare_int_float(right, left).reverse(),
        }
    }
}

/// Parses numeric values without routing integers through `f64`. Strings from
/// untyped sources parse; everything else is omitted from numeric reductions.
fn numeric_value(value: &Value) -> Result<Option<NumericValue>, ()> {
    match value {
        Value::Int(value) => Ok(Some(NumericValue::Int(*value))),
        Value::Float(value) if value.is_finite() => Ok(Some(NumericValue::Float(*value))),
        Value::Float(_) | Value::Decimal(_) => Err(()),
        Value::String(value) => {
            let value = value.trim();
            if let Ok(value) = value.parse::<i64>() {
                return Ok(Some(NumericValue::Int(value)));
            }
            match value.parse::<f64>() {
                Ok(value) if value.is_finite() => Ok(Some(NumericValue::Float(value))),
                Ok(_) => Err(()),
                Err(_) => Ok(None),
            }
        }
        Value::Null | Value::JsonNull(_) | Value::XmlNil(_) | Value::Bool(_) => Ok(None),
    }
}

fn numeric_values(values: &[Value]) -> Result<Vec<NumericValue>, AggregateError> {
    let mut numbers = Vec::new();
    for value in values {
        if matches!(value, Value::Decimal(_)) {
            return Err(AggregateError::UnsupportedScalar { found: "decimal" });
        }
        if let Some(number) = numeric_value(value).map_err(|()| AggregateError::NonFinite)? {
            numbers.push(number);
        }
    }
    Ok(numbers)
}

fn finite_float(value: f64) -> Result<f64, AggregateError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(AggregateError::NonFinite)
    }
}

fn compensated_sum(values: &[NumericValue]) -> Result<f64, AggregateError> {
    let scale = values
        .iter()
        .map(|value| value.as_float().abs())
        .fold(0.0_f64, f64::max);
    if scale == 0.0 {
        return Ok(0.0);
    }

    let mut sum = 0.0;
    let mut correction = 0.0;
    for value in values {
        let value = value.as_float() / scale;
        let next = finite_float(sum + value)?;
        correction += if sum.abs() >= value.abs() {
            (sum - next) + value
        } else {
            (value - next) + sum
        };
        correction = finite_float(correction)?;
        sum = next;
    }
    let normalized = finite_float(sum + correction)?;
    finite_float(normalized * scale)
}

fn compensated_average(values: &[NumericValue]) -> Result<f64, AggregateError> {
    let mut sum = 0.0;
    let mut correction = 0.0;
    let mut unscaled = true;
    for value in values {
        let value = value.as_float();
        let next = sum + value;
        if !next.is_finite() {
            unscaled = false;
            break;
        }
        correction += if sum.abs() >= value.abs() {
            (sum - next) + value
        } else {
            (value - next) + sum
        };
        if !correction.is_finite() {
            unscaled = false;
            break;
        }
        sum = next;
    }
    if unscaled {
        let total = sum + correction;
        let mean = total / values.len() as f64;
        if mean.is_finite() {
            return Ok(mean);
        }
    }

    // Scaling keeps averages such as (MAX + MAX) / 2 finite when an
    // ordinary compensated sum would overflow before division.
    let scale = values
        .iter()
        .map(|value| value.as_float().abs())
        .fold(0.0_f64, f64::max);
    if scale == 0.0 {
        return Ok(0.0);
    }

    let mut sum = 0.0;
    let mut correction = 0.0;
    for value in values {
        let value = value.as_float() / scale;
        let next = finite_float(sum + value)?;
        correction += if sum.abs() >= value.abs() {
            (sum - next) + value
        } else {
            (value - next) + sum
        };
        correction = finite_float(correction)?;
        sum = next;
    }
    let normalized = finite_float(sum + correction)?;
    let mean = finite_float(normalized / values.len() as f64)?;
    finite_float(mean * scale)
}

fn value_text(value: &Value) -> String {
    match value {
        Value::Null | Value::JsonNull(_) | Value::XmlNil(_) => String::new(),
        Value::Bool(value) => value.to_string(),
        Value::Int(value) => value.to_string(),
        Value::Float(value) => value.to_string(),
        Value::Decimal(value) => value.to_string(),
        Value::String(value) => value.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_aggregate_kernel_preserves_numeric_text_and_decimal_contracts() {
        assert_eq!(
            aggregate(AggregateFunction::Count, 3, &[], None),
            Ok(Value::Int(3))
        );
        assert_eq!(
            aggregate(
                AggregateFunction::Sum,
                2,
                &[Value::Int(i64::MAX), Value::Int(1)],
                None
            ),
            Err(AggregateError::IntegerOverflow)
        );
        assert_eq!(
            aggregate(
                AggregateFunction::Avg,
                2,
                &[Value::Float(f64::MAX), Value::Float(f64::MAX)],
                None
            ),
            Ok(Value::Float(f64::MAX))
        );
        assert_eq!(
            aggregate(
                AggregateFunction::Min,
                2,
                &[
                    Value::Int(9_007_199_254_740_993),
                    Value::Float(9_007_199_254_740_992.0)
                ],
                None
            ),
            Ok(Value::Float(9_007_199_254_740_992.0))
        );
        let mut folded = Vec::new();
        collect_aggregate_value(
            AggregateFunction::DecimalSum,
            &mut folded,
            Value::decimal(ir::Decimal96::parse_exact("1.25").unwrap()),
        )
        .unwrap();
        collect_aggregate_value(
            AggregateFunction::DecimalSum,
            &mut folded,
            Value::decimal(ir::Decimal96::parse_exact("2.75").unwrap()),
        )
        .unwrap();
        assert_eq!(
            folded,
            vec![Value::decimal(ir::Decimal96::parse_exact("4.00").unwrap())]
        );
    }
}
