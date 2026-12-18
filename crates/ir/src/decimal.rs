//! Explicit bounded decimal arithmetic backing the boxed decimal scalar.

use std::{cmp::Ordering, error::Error, fmt};

#[path = "decimal_float.rs"]
mod float;
#[path = "decimal_number.rs"]
mod number;

pub const MAX_DECIMAL_LEXICAL_BYTES: usize = 4096;
pub const MAX_DECIMAL_SCALE: u8 = 28;
pub const MAX_DECIMAL_COEFFICIENT: u128 = (1_u128 << 96) - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecimalError {
    InvalidLexical,
    InputTooLong,
    InvalidScale,
    Overflow,
    PrecisionLoss,
    InvalidNumberLexical,
    DivideByZero,
}

impl fmt::Display for DecimalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidLexical => "expected a plain ASCII decimal without whitespace or exponent",
            Self::InputTooLong => "decimal lexical exceeds the byte limit",
            Self::InvalidScale => "decimal scale must not exceed 28",
            Self::Overflow => "decimal coefficient exceeds the 96-bit range",
            Self::PrecisionLoss => "decimal cannot be represented without rounding",
            Self::InvalidNumberLexical => {
                "expected an ASCII decimal number with an optional exponent"
            }
            Self::DivideByZero => "division by zero",
        })
    }
}
impl Error for DecimalError {}

/// A canonical signed coefficient times `10^-scale`. Coefficients are at most
/// 96 bits; scale is at most 28. Zero has no negative sign or scale, and nonzero
/// coefficients have no removable fractional trailing zeroes.
///
/// There are no implicit Int/Float conversions. The boxed scalar has a separate
/// canonical persistence tag; parsing and rounded arithmetic are explicit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Decimal96 {
    negative: bool,
    coefficient: u128,
    scale: u8,
}

impl Decimal96 {
    pub const ZERO: Self = Self {
        negative: false,
        coefficient: 0,
        scale: 0,
    };

    pub const fn from_parts(
        negative: bool,
        coefficient: u128,
        scale: u8,
    ) -> Result<Self, DecimalError> {
        if scale > MAX_DECIMAL_SCALE {
            return Err(DecimalError::InvalidScale);
        }
        if coefficient > MAX_DECIMAL_COEFFICIENT {
            return Err(DecimalError::Overflow);
        }
        if coefficient == 0 {
            return Ok(Self::ZERO);
        }
        let mut result = Self {
            negative,
            coefficient,
            scale,
        };
        while result.scale > 0 && result.coefficient.is_multiple_of(10) {
            result.coefficient /= 10;
            result.scale -= 1;
        }
        Ok(result)
    }

    pub const fn from_i64(value: i64) -> Self {
        Self {
            negative: value < 0,
            coefficient: value.unsigned_abs() as u128,
            scale: 0,
        }
    }

    pub const fn coefficient(self) -> u128 {
        self.coefficient
    }
    pub const fn scale(self) -> u8 {
        self.scale
    }
    pub const fn is_negative(self) -> bool {
        self.negative
    }
    pub const fn is_zero(self) -> bool {
        self.coefficient == 0
    }

    /// Parse `[+-]?(digits[.digits?]?|.digits)` exactly, without trimming.
    pub fn parse_exact(text: &str) -> Result<Self, DecimalError> {
        Self::parse(text, false)
    }

    /// Parse plain decimal text and round once to the most precise representable
    /// scale, nearest with ties to even. Exponents and whitespace are not accepted.
    pub fn parse_rounded(text: &str) -> Result<Self, DecimalError> {
        Self::parse(text, true)
    }

    fn parse(text: &str, rounding: bool) -> Result<Self, DecimalError> {
        if text.len() > MAX_DECIMAL_LEXICAL_BYTES {
            return Err(DecimalError::InputTooLong);
        }
        Self::parse_digits(text, rounding)
    }

    fn parse_digits(text: &str, rounding: bool) -> Result<Self, DecimalError> {
        let negative = text.starts_with('-');
        let text = text.strip_prefix(['-', '+']).unwrap_or(text);
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        if (whole.is_empty() && fraction.is_empty())
            || !whole
                .bytes()
                .chain(fraction.bytes())
                .all(|byte| byte.is_ascii_digit())
        {
            return Err(DecimalError::InvalidLexical);
        }
        let digits = [whole, fraction].concat();
        let mut scale = fraction.len().min(usize::from(MAX_DECIMAL_SCALE));
        loop {
            let keep = digits.len() - (fraction.len() - scale);
            let (kept, discarded) = digits.as_bytes().split_at(keep);
            let coefficient = kept.iter().try_fold(0_u128, |value, digit| {
                value
                    .checked_mul(10)?
                    .checked_add(u128::from(digit - b'0'))
                    .filter(|value| *value <= MAX_DECIMAL_COEFFICIENT)
            });
            if let Some(coefficient) = coefficient {
                let round_up = discarded.first().is_some_and(|digit| {
                    *digit > b'5'
                        || (*digit == b'5'
                            && (coefficient % 2 == 1 || discarded[1..].iter().any(|d| *d != b'0')))
                });
                let rounded = coefficient + u128::from(round_up);
                if rounded <= MAX_DECIMAL_COEFFICIENT {
                    if !rounding && discarded.iter().any(|digit| *digit != b'0') {
                        return Err(DecimalError::PrecisionLoss);
                    }
                    return Self::from_parts(negative, rounded, scale as u8);
                }
            }
            if scale == 0 {
                return Err(DecimalError::Overflow);
            }
            scale -= 1;
        }
    }

    pub const fn negated(self) -> Self {
        Self {
            negative: self.coefficient != 0 && !self.negative,
            ..self
        }
    }

    /// Add exact represented operands, rounding the sum only when its coefficient
    /// cannot fit. The same nearest/ties-to-even rule is used, without a Float.
    pub fn add_rounded(self, other: Self) -> Result<Self, DecimalError> {
        let scale = self.scale.max(other.scale);
        let left = self.aligned(scale);
        let right = other.aligned(scale);
        let (magnitude, negative) = if self.negative == other.negative {
            (left.add(right), self.negative)
        } else if left >= right {
            (left.subtract(right), self.negative)
        } else {
            (right.subtract(left), other.negative)
        };
        Self::round_wide(magnitude, negative, scale)
    }

    pub fn subtract_rounded(self, other: Self) -> Result<Self, DecimalError> {
        self.add_rounded(other.negated())
    }

    /// Multiply exact represented operands, rounding once to the most precise
    /// representable scale with nearest/ties-to-even rounding.
    pub fn multiply_rounded(self, other: Self) -> Result<Self, DecimalError> {
        if self.is_zero() || other.is_zero() {
            return Ok(Self::ZERO);
        }
        let product = Wide::multiply_coefficients(self.coefficient, other.coefficient);
        Self::round_wide(
            product,
            self.negative ^ other.negative,
            self.scale + other.scale,
        )
    }

    /// Divide exact represented operands, rounding once to the most precise
    /// representable scale with nearest/ties-to-even rounding.
    pub fn divide_rounded(self, other: Self) -> Result<Self, DecimalError> {
        if other.is_zero() {
            return Err(DecimalError::DivideByZero);
        }
        if self.is_zero() {
            return Ok(Self::ZERO);
        }
        let negative = self.negative ^ other.negative;
        let divisor = other.coefficient;
        let mut quotient = self.coefficient / divisor;
        let mut remainder = self.coefficient % divisor;
        let mut scale = i32::from(self.scale) - i32::from(other.scale);

        while scale < 0 || (scale < i32::from(MAX_DECIMAL_SCALE) && remainder != 0) {
            let scaled = remainder * 10;
            let digit = scaled / divisor;
            let next_quotient = quotient * 10 + digit;
            if next_quotient > MAX_DECIMAL_COEFFICIENT {
                if scale < 0 {
                    return Err(DecimalError::Overflow);
                }
                break;
            }
            quotient = next_quotient;
            remainder = scaled % divisor;
            scale += 1;
        }

        let twice_remainder = remainder * 2;
        let round_up = twice_remainder > divisor
            || (twice_remainder == divisor && !quotient.is_multiple_of(2));
        if round_up {
            if quotient == MAX_DECIMAL_COEFFICIENT {
                if scale == 0 {
                    return Err(DecimalError::Overflow);
                }
                // MAX_DECIMAL_COEFFICIENT ends in 5 and remainder > 0, so dropping
                // one fractional digit leaves a fractional part strictly above 0.5.
                quotient = quotient / 10 + 1;
                scale -= 1;
            } else {
                quotient += 1;
            }
        }
        Self::from_parts(negative, quotient, scale as u8)
    }

    fn aligned(self, scale: u8) -> Wide {
        let mut value = Wide::from_coefficient(self.coefficient);
        for _ in self.scale..scale {
            value = value.times_ten();
        }
        value
    }

    fn round_wide(mut value: Wide, negative: bool, mut scale: u8) -> Result<Self, DecimalError> {
        if scale <= MAX_DECIMAL_SCALE
            && let Some(coefficient) = value.coefficient()
        {
            return Self::from_parts(negative, coefficient, scale);
        }
        let mut sticky = false;
        while scale > 0 {
            let (quotient, digit) = value.divide_ten();
            value = quotient;
            scale -= 1;
            if scale <= MAX_DECIMAL_SCALE {
                let round_up = digit > 5 || (digit == 5 && (sticky || value.is_odd()));
                let rounded = if round_up {
                    value.add(Wide::from_coefficient(1))
                } else {
                    value
                };
                if let Some(coefficient) = rounded.coefficient() {
                    return Self::from_parts(negative, coefficient, scale);
                }
            }
            sticky |= digit != 0;
        }
        Err(DecimalError::Overflow)
    }
}

impl fmt::Display for Decimal96 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.negative {
            formatter.write_str("-")?;
        }
        let digits = self.coefficient.to_string();
        let scale = usize::from(self.scale);
        if scale == 0 {
            return formatter.write_str(&digits);
        }
        if digits.len() <= scale {
            formatter.write_str("0.")?;
            for _ in digits.len()..scale {
                formatter.write_str("0")?;
            }
            formatter.write_str(&digits)
        } else {
            let (whole, fraction) = digits.split_at(digits.len() - scale);
            write!(formatter, "{whole}.{fraction}")
        }
    }
}

impl Ord for Decimal96 {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.negative != other.negative {
            return other.negative.cmp(&self.negative);
        }
        let scale = self.scale.max(other.scale);
        let result = self.aligned(scale).cmp(&other.aligned(scale));
        if self.negative {
            result.reverse()
        } else {
            result
        }
    }
}
impl PartialOrd for Decimal96 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

// A 96-bit coefficient aligned by at most 28 powers of ten, plus a second such
// value — or the exact product of two 96-bit coefficients — fits in 192 bits.
// All constructors are private and preserve this bound.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Wide([u64; 3]);

impl Wide {
    fn from_coefficient(value: u128) -> Self {
        Self([value as u64, (value >> 64) as u64, 0])
    }
    fn multiply_coefficients(left: u128, right: u128) -> Self {
        let left_lo = left as u64;
        let left_hi = (left >> 64) as u64;
        let right_lo = right as u64;
        let right_hi = (right >> 64) as u64;
        let low = u128::from(left_lo) * u128::from(right_lo);
        let mid = (low >> 64)
            + u128::from(left_lo) * u128::from(right_hi)
            + u128::from(left_hi) * u128::from(right_lo);
        let high = (mid >> 64) + u128::from(left_hi) * u128::from(right_hi);
        debug_assert!(high <= u128::from(u64::MAX));
        Self([low as u64, mid as u64, high as u64])
    }
    fn coefficient(self) -> Option<u128> {
        (self.0[2] == 0 && self.0[1] <= u64::from(u32::MAX))
            .then_some(u128::from(self.0[0]) | (u128::from(self.0[1]) << 64))
    }
    fn is_odd(self) -> bool {
        self.0[0] % 2 == 1
    }
    fn times_ten(self) -> Self {
        let mut result = [0; 3];
        let mut carry = 0_u128;
        for (out, limb) in result.iter_mut().zip(self.0) {
            let product = u128::from(limb) * 10 + carry;
            *out = product as u64;
            carry = product >> 64;
        }
        debug_assert_eq!(carry, 0);
        Self(result)
    }
    fn add(self, other: Self) -> Self {
        let mut result = [0; 3];
        let mut carry = 0_u128;
        for (index, out) in result.iter_mut().enumerate() {
            let sum = u128::from(self.0[index]) + u128::from(other.0[index]) + carry;
            *out = sum as u64;
            carry = sum >> 64;
        }
        debug_assert_eq!(carry, 0);
        Self(result)
    }
    fn subtract(self, other: Self) -> Self {
        debug_assert!(self >= other);
        let mut result = [0; 3];
        let mut borrow = false;
        for (index, out) in result.iter_mut().enumerate() {
            let (value, first) = self.0[index].overflowing_sub(other.0[index]);
            let (value, second) = value.overflowing_sub(u64::from(borrow));
            *out = value;
            borrow = first || second;
        }
        debug_assert!(!borrow);
        Self(result)
    }
    fn divide_ten(self) -> (Self, u8) {
        let mut result = [0; 3];
        let mut remainder = 0_u128;
        for index in (0..3).rev() {
            let value = (remainder << 64) | u128::from(self.0[index]);
            result[index] = (value / 10) as u64;
            remainder = value % 10;
        }
        (Self(result), remainder as u8)
    }
}
impl Ord for Wide {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.iter().rev().cmp(other.0.iter().rev())
    }
}
impl PartialOrd for Wide {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Decimal96 {
        Decimal96::parse_exact(text).unwrap()
    }

    #[test]
    fn from_i64_preserves_exact_signed_64_bit_bounds() {
        let zero = Decimal96::from_i64(0);
        assert_eq!(zero, Decimal96::ZERO);
        assert!(zero.is_zero());
        assert!(!zero.is_negative());

        let min = Decimal96::from_i64(i64::MIN);
        assert_eq!(min.to_string(), "-9223372036854775808");
        assert!(min.is_negative());
        assert_eq!(min.scale(), 0);
        assert_eq!(min.coefficient(), 1_u128 << 63);

        let max = Decimal96::from_i64(i64::MAX);
        assert_eq!(max.to_string(), "9223372036854775807");
        assert!(!max.is_negative());
        assert_eq!(max.scale(), 0);

        assert_eq!(Decimal96::from_i64(-42), parse("-42"));
    }

    #[test]
    fn multiply_rounded_handles_exact_products_scale_rounding_and_overflow() {
        for (left, right, expected) in [
            ("0.09", "15", "1.35"),
            ("0.1", "0.2", "0.02"),
            ("-2.5", "4", "-10"),
            ("-2.5", "-4", "10"),
            ("0", "79228162514264337593543950335", "0"),
            (
                "7922816251426433759354395033.5",
                "10",
                "79228162514264337593543950335",
            ),
            ("0.0000000000000000000000000001", "0.5", "0"),
            (
                "0.0000000000000000000000000003",
                "0.5",
                "0.0000000000000000000000000002",
            ),
            (
                "0.0000000000000000000000000001",
                "0.51",
                "0.0000000000000000000000000001",
            ),
            ("0.00000000000000000001", "0.00000000000000000001", "0"),
            (
                "7922816251426433759354395033.5",
                "0.0000000000000000000000000001",
                "0.7922816251426433759354395034",
            ),
            (
                "7922816251426433759354395032.5",
                "0.0000000000000000000000000001",
                "0.7922816251426433759354395032",
            ),
        ] {
            let a = parse(left);
            let b = parse(right);
            let result = parse(expected);
            assert_eq!(a.multiply_rounded(b), Ok(result), "{left} * {right}");
            assert_eq!(b.multiply_rounded(a), Ok(result), "{right} * {left}");
        }

        let maximum = Decimal96::from_parts(false, MAX_DECIMAL_COEFFICIENT, 0).unwrap();
        for factor in [
            parse("2"),
            parse("-2"),
            parse("1.0000000000000000000000000001"),
        ] {
            assert_eq!(
                maximum.multiply_rounded(factor),
                Err(DecimalError::Overflow),
                "MAX * {factor}"
            );
        }
    }

    #[test]
    fn divide_rounded_handles_exact_repeating_ties_zero_and_overflow() {
        for (left, right, expected) in [
            ("1.2", "0.4", "3"),
            ("0.3", "0.1", "3"),
            ("-1.5", "0.5", "-3"),
            ("-1.5", "-0.5", "3"),
            ("0", "5", "0"),
            ("0", "-5", "0"),
            (
                "1",
                "0.0000000000000000000000000001",
                "10000000000000000000000000000",
            ),
            (
                "15845632502852867518708790067",
                "0.2",
                "79228162514264337593543950335",
            ),
            ("1", "3", "0.3333333333333333333333333333"),
            ("2", "3", "0.6666666666666666666666666667"),
            ("-1", "3", "-0.3333333333333333333333333333"),
            ("0.0000000000000000000000000001", "2", "0"),
            (
                "0.0000000000000000000000000003",
                "2",
                "0.0000000000000000000000000002",
            ),
            (
                "79228162514264337593543950335",
                "2",
                "39614081257132168796771975168",
            ),
            (
                "79228162514264337593543950333",
                "2",
                "39614081257132168796771975166",
            ),
            (
                "55.459713759985036315480765235",
                "7",
                "7.922816251426433759354395034",
            ),
        ] {
            let result = parse(left).divide_rounded(parse(right));
            assert_eq!(result, Ok(parse(expected)), "{left} / {right}");
        }

        assert_eq!(
            parse("1").divide_rounded(Decimal96::ZERO),
            Err(DecimalError::DivideByZero)
        );
        assert_eq!(
            Decimal96::ZERO.divide_rounded(Decimal96::ZERO),
            Err(DecimalError::DivideByZero)
        );

        for (left, right) in [
            ("79228162514264337593543950335", "0.1"),
            ("8", "0.0000000000000000000000000001"),
            ("55459713759985036315480765235", "0.7"),
        ] {
            assert_eq!(
                parse(left).divide_rounded(parse(right)),
                Err(DecimalError::Overflow),
                "{left} / {right}"
            );
        }
    }
}
