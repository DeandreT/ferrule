use ir::Value;

pub(crate) fn sum(values: &[Value]) -> Option<f64> {
    fold(values, ExactDecimal::add)?.to_f64()
}

pub(crate) fn difference(values: &[Value]) -> Option<f64> {
    fold(values, ExactDecimal::subtract)?.to_f64()
}

pub(crate) fn product(values: &[Value]) -> Option<f64> {
    fold(values, ExactDecimal::multiply)?.to_f64()
}

pub(crate) fn quotient(left: &Value, right: &Value) -> Option<f64> {
    let left = ExactDecimal::from_value(left)?;
    let right = ExactDecimal::from_value(right)?;
    left.divide_exact(right)?.to_f64()
}

fn fold(
    values: &[Value],
    op: impl Fn(ExactDecimal, ExactDecimal) -> Option<ExactDecimal>,
) -> Option<ExactDecimal> {
    let mut values = values.iter();
    let first = ExactDecimal::from_value(values.next()?)?;
    values.try_fold(first, |acc, value| {
        op(acc, ExactDecimal::from_value(value)?)
    })
}

#[derive(Clone, Copy)]
struct ExactDecimal {
    coefficient: i128,
    exponent: i32,
}

impl ExactDecimal {
    fn to_f64(self) -> Option<f64> {
        let value = format!("{}e{}", self.coefficient, self.exponent)
            .parse::<f64>()
            .ok()?;
        value.is_finite().then_some(value)
    }

    fn from_value(value: &Value) -> Option<Self> {
        let lexical = match value {
            Value::Int(value) => value.to_string(),
            Value::Float(value) if value == &0.0 && value.is_sign_negative() => return None,
            Value::Float(value) if value.is_finite() => value.to_string(),
            Value::String(value) => {
                let value = value.trim();
                if let Ok(value) = value.parse::<i64>() {
                    value.to_string()
                } else {
                    let value = value.parse::<f64>().ok()?;
                    if !value.is_finite() || value == 0.0 && value.is_sign_negative() {
                        return None;
                    }
                    value.to_string()
                }
            }
            Value::Null
            | Value::JsonNull(_)
            | Value::XmlNil(_)
            | Value::Bool(_)
            | Value::Decimal(_)
            | Value::Float(_) => return None,
        };
        Self::parse(&lexical)
    }

    fn parse(lexical: &str) -> Option<Self> {
        let (mantissa, scientific_exponent) = match lexical.split_once(['e', 'E']) {
            Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().ok()?),
            None => (lexical, 0),
        };
        let (negative, mantissa) = mantissa
            .strip_prefix('-')
            .map_or((false, mantissa), |mantissa| (true, mantissa));
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        if whole.is_empty()
            || !whole.bytes().all(|byte| byte.is_ascii_digit())
            || !fraction.bytes().all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        let mut digits = String::with_capacity(whole.len() + fraction.len());
        digits.push_str(whole);
        digits.push_str(fraction);
        let mut coefficient = digits.parse::<i128>().ok()?;
        if negative {
            coefficient = coefficient.checked_neg()?;
        }
        let fraction_digits = i32::try_from(fraction.len()).ok()?;
        let exponent = scientific_exponent.checked_sub(fraction_digits)?;
        Some(
            Self {
                coefficient,
                exponent,
            }
            .normalized(),
        )
    }

    fn add(self, other: Self) -> Option<Self> {
        self.combine(other, false)
    }

    fn subtract(self, other: Self) -> Option<Self> {
        self.combine(other, true)
    }

    fn combine(self, other: Self, subtract: bool) -> Option<Self> {
        if other.coefficient == 0 {
            return Some(self);
        }
        if self.coefficient == 0 {
            let coefficient = if subtract {
                other.coefficient.checked_neg()?
            } else {
                other.coefficient
            };
            return Some(Self {
                coefficient,
                exponent: other.exponent,
            });
        }
        let (left, right, exponent) = if self.exponent >= other.exponent {
            let shift = u32::try_from(i64::from(self.exponent) - i64::from(other.exponent)).ok()?;
            (
                scale_ten(self.coefficient, shift)?,
                other.coefficient,
                other.exponent,
            )
        } else {
            let shift = u32::try_from(i64::from(other.exponent) - i64::from(self.exponent)).ok()?;
            (
                self.coefficient,
                scale_ten(other.coefficient, shift)?,
                self.exponent,
            )
        };
        let coefficient = if subtract {
            left.checked_sub(right)?
        } else {
            left.checked_add(right)?
        };
        Some(
            Self {
                coefficient,
                exponent,
            }
            .normalized(),
        )
    }

    fn multiply(self, other: Self) -> Option<Self> {
        Some(
            Self {
                coefficient: self.coefficient.checked_mul(other.coefficient)?,
                exponent: self.exponent.checked_add(other.exponent)?,
            }
            .normalized(),
        )
    }

    fn divide_exact(self, other: Self) -> Option<Self> {
        // Let IEEE-754 division handle zero dividend (preserving -0.0) and zero divisor.
        if self.coefficient == 0 || other.coefficient == 0 {
            return None;
        }
        let negative = (self.coefficient < 0) ^ (other.coefficient < 0);
        let left_mag = self.coefficient.unsigned_abs();
        let right_mag = other.coefficient.unsigned_abs();
        let common = gcd_u128(left_mag, right_mag);
        let mut numerator = left_mag / common;
        let mut denominator = right_mag / common;

        let twos = denominator.trailing_zeros();
        denominator >>= twos;
        let mut fives = 0_u32;
        while denominator.is_multiple_of(5) {
            denominator /= 5;
            fives += 1;
        }
        if denominator != 1 {
            return None;
        }

        let (scale, factor, extra) = if twos >= fives {
            (twos, 5_u128, twos - fives)
        } else {
            (fives, 2_u128, fives - twos)
        };
        let limit = if negative {
            1_u128 << 127
        } else {
            (1_u128 << 127) - 1
        };
        for _ in 0..extra {
            if numerator > limit / factor {
                return None;
            }
            numerator *= factor;
        }
        if numerator > limit {
            return None;
        }
        let coefficient = if negative {
            if numerator == (1_u128 << 127) {
                i128::MIN
            } else {
                -(numerator as i128)
            }
        } else {
            numerator as i128
        };
        let exponent = self
            .exponent
            .checked_sub(other.exponent)?
            .checked_sub(i32::try_from(scale).ok()?)?;
        Some(
            Self {
                coefficient,
                exponent,
            }
            .normalized(),
        )
    }

    fn normalized(mut self) -> Self {
        if self.coefficient == 0 {
            return Self {
                coefficient: 0,
                exponent: 0,
            };
        }
        while self.coefficient % 10 == 0 {
            self.coefficient /= 10;
            self.exponent += 1;
        }
        self
    }
}

fn scale_ten(value: i128, shift: u32) -> Option<i128> {
    if shift == 0 {
        return Some(value);
    }
    if shift > 38 {
        return None;
    }
    value.checked_mul(10_i128.pow(shift))
}

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    a
}
