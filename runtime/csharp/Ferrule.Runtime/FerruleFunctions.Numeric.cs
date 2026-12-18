using System.Globalization;
using System.Numerics;
using System.Text;

namespace Ferrule.Runtime;

public static partial class FerruleFunctions
{
    private static FerruleValue IsNumeric(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("is_numeric", arguments, 1);
        var numeric = arguments[0].Kind switch
        {
            FerruleValueKind.Int64 or FerruleValueKind.Decimal => true,
            FerruleValueKind.Double => double.IsFinite(arguments[0].DoubleValue),
            FerruleValueKind.String => TryFiniteDouble(arguments[0].StringValue, out _),
            _ => false,
        };
        return FerruleValue.FromBoolean(numeric);
    }

    private static FerruleValue ToNumber(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("to_number", arguments, 1);
        var value = arguments[0];
        if (value.Kind == FerruleValueKind.Decimal)
        {
            throw Type("to_number", value);
        }
        if (value.Kind is FerruleValueKind.Null or FerruleValueKind.JsonNull)
        {
            return value;
        }
        if (value.Kind == FerruleValueKind.Int64)
        {
            return value;
        }
        if (value.Kind == FerruleValueKind.Double && double.IsFinite(value.DoubleValue))
        {
            return value;
        }
        if (value.Kind == FerruleValueKind.String)
        {
            var text = TrimRustWhitespaceSpan(value.StringValue.AsSpan());
            if (
                long.TryParse(
                    text,
                    NumberStyles.AllowLeadingSign,
                    CultureInfo.InvariantCulture,
                    out var integer
                )
            )
            {
                return FerruleValue.FromInt64(integer);
            }
            if (TryFiniteDoubleSpan(text, out var number))
            {
                return FerruleValue.FromDouble(number);
            }
        }

        throw InvalidArgument("to_number", "requires a finite numeric value");
    }

    private static FerruleValue EffectiveBoolean(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("boolean", arguments, 1);
        var value = arguments[0];
        return FerruleValue.FromBoolean(
            value.Kind switch
            {
                FerruleValueKind.Null or FerruleValueKind.JsonNull or FerruleValueKind.XmlNil =>
                    false,
                FerruleValueKind.Bool => value.BooleanValue,
                FerruleValueKind.Int64 => value.Int64Value != 0,
                FerruleValueKind.Double => value.DoubleValue != 0.0
                    && !double.IsNaN(value.DoubleValue),
                FerruleValueKind.String => value.StringValue.Length != 0,
                FerruleValueKind.Decimal => throw Type("boolean", value),
                _ => false,
            }
        );
    }

    private static FerruleValue CoerceFloat(IReadOnlyList<FerruleValue> arguments)
    {
        const string function = "coerce_float";
        RequireArity(function, arguments, 1);
        var value = arguments[0];
        if (value.Kind != FerruleValueKind.String)
        {
            return value;
        }
        if (TryFiniteDouble(value.StringValue, out var number))
        {
            return FerruleValue.FromDouble(number);
        }
        throw InvalidArgument(function, "requires finite floating-point text");
    }

    private static FerruleValue Positive(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("positive", arguments, 1);
        var operand = NumericOperand.From(arguments[0], "positive");
        return operand.IsDouble
            ? FerruleValue.FromDouble(operand.Double)
            : FerruleValue.FromInt64(operand.Integer);
    }

    private static FerruleValue Floor(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("floor", arguments, 1);
        var operand = NumericOperand.From(arguments[0], "floor");
        if (!operand.IsDouble)
        {
            return FerruleValue.FromInt64(operand.Integer);
        }
        if (!double.IsFinite(operand.Double))
        {
            throw InvalidArgument("floor", "requires a finite numeric value");
        }
        return FerruleValue.FromDouble(Math.Floor(operand.Double));
    }

    private static FerruleValue DelayPassthrough(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("delay_passthrough", arguments, 2);
        var duration = NumberArgument(arguments[1], "delay_passthrough");
        if (!double.IsFinite(duration) || duration < 0.0)
        {
            throw InvalidArgument("delay_passthrough", "requires a finite nonnegative duration");
        }
        return arguments[0];
    }

    private static bool TryFiniteDouble(string value, out double number) =>
        TryFiniteDoubleSpan(TrimRustWhitespaceSpan(value.AsSpan()), out number);

    private static bool TryFiniteDoubleSpan(ReadOnlySpan<char> trimmed, out double number) =>
        double.TryParse(trimmed, NumberStyles.Float, CultureInfo.InvariantCulture, out number)
        && double.IsFinite(number);

    private static FerruleValue Numeric(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        NumericOperation operation
    )
    {
        var count = arguments.Count;
        if (count < 2)
        {
            throw Arity(function, 2, count);
        }

        if (HasDecimal(arguments))
        {
            return DecimalNumeric(function, arguments, operation);
        }

        if (count == 2)
        {
            var left = NumericOperand.From(arguments[0], function);
            var right = NumericOperand.From(arguments[1], function);
            if (left.IsDouble || right.IsDouble)
            {
                if (TryExactDecimalNumeric(operation, arguments, out var exact))
                {
                    return FerruleValue.FromDouble(exact);
                }
                var l = left.AsDouble();
                var r = right.AsDouble();
                var result = operation switch
                {
                    NumericOperation.Add => l + r,
                    NumericOperation.Subtract => l - r,
                    NumericOperation.Multiply => l * r,
                    _ => l,
                };
                return FerruleValue.FromDouble(result);
            }

            try
            {
                var integerResult = operation switch
                {
                    NumericOperation.Add => checked(left.Integer + right.Integer),
                    NumericOperation.Subtract => checked(left.Integer - right.Integer),
                    NumericOperation.Multiply => checked(left.Integer * right.Integer),
                    _ => left.Integer,
                };
                return FerruleValue.FromInt64(integerResult);
            }
            catch (OverflowException exception)
            {
                throw new FerruleRuntimeException(
                    FerruleRuntimeError.IntegerOverflow,
                    $"`{function}` integer arithmetic overflowed.",
                    exception,
                    function: function
                );
            }
        }

        // Validate all operands in order before reducing; check whether any is double.
        var anyDouble = false;
        for (var i = 0; i < count; i++)
        {
            if (NumericOperand.From(arguments[i], function).IsDouble)
            {
                anyDouble = true;
            }
        }

        if (anyDouble)
        {
            if (TryExactDecimalNumeric(operation, arguments, out var exact))
            {
                return FerruleValue.FromDouble(exact);
            }

            var result = NumericOperand.From(arguments[0], function).AsDouble();
            for (var index = 1; index < count; index++)
            {
                var operand = NumericOperand.From(arguments[index], function).AsDouble();
                result = operation switch
                {
                    NumericOperation.Add => result + operand,
                    NumericOperation.Subtract => result - operand,
                    NumericOperation.Multiply => result * operand,
                    _ => result,
                };
            }

            return FerruleValue.FromDouble(result);
        }

        var integer = NumericOperand.From(arguments[0], function).Integer;
        try
        {
            for (var index = 1; index < count; index++)
            {
                var next = NumericOperand.From(arguments[index], function).Integer;
                integer = operation switch
                {
                    NumericOperation.Add => checked(integer + next),
                    NumericOperation.Subtract => checked(integer - next),
                    NumericOperation.Multiply => checked(integer * next),
                    _ => integer,
                };
            }
        }
        catch (OverflowException exception)
        {
            throw new FerruleRuntimeException(
                FerruleRuntimeError.IntegerOverflow,
                $"`{function}` integer arithmetic overflowed.",
                exception,
                function: function
            );
        }

        return FerruleValue.FromInt64(integer);
    }

    private static bool HasDecimal(IReadOnlyList<FerruleValue> arguments)
    {
        for (var i = 0; i < arguments.Count; i++)
        {
            if (arguments[i].Kind == FerruleValueKind.Decimal)
            {
                return true;
            }
        }
        return false;
    }

    private static FerruleDecimal96 DecimalOperand(FerruleValue value, string function) =>
        value.Kind switch
        {
            FerruleValueKind.Decimal => value.DecimalValue,
            FerruleValueKind.Int64 => FerruleDecimal96.FromInt64(value.Int64Value),
            _ => throw Type(function, value),
        };

    private static FerruleRuntimeException DecimalArithmeticError(
        string function,
        FerruleDecimalException error
    ) =>
        error.Error == FerruleDecimalError.DivideByZero
            ? new FerruleRuntimeException(FerruleRuntimeError.DivideByZero, "Division by zero.")
            : new FerruleRuntimeException(
                FerruleRuntimeError.DecimalConversion,
                $"`{function}`: {error.Message}",
                error,
                function: function,
                detail: error.Error.ToString()
            );

    private static FerruleValue DecimalNumeric(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        NumericOperation operation
    )
    {
        var count = arguments.Count;
        var operands = new FerruleDecimal96[count];
        for (var i = 0; i < count; i++)
        {
            operands[i] = DecimalOperand(arguments[i], function);
        }

        var result = operands[0];
        try
        {
            for (var i = 1; i < count; i++)
            {
                result = operation switch
                {
                    NumericOperation.Add => result.AddRounded(operands[i]),
                    NumericOperation.Subtract => result.SubtractRounded(operands[i]),
                    NumericOperation.Multiply => result.MultiplyRounded(operands[i]),
                    _ => result,
                };
            }
        }
        catch (FerruleDecimalException error)
        {
            throw DecimalArithmeticError(function, error);
        }

        return FerruleValue.FromDecimal(result);
    }

    private static FerruleValue SqliteMultiply(IReadOnlyList<FerruleValue> arguments)
    {
        const string function = "sqlite_multiply";
        RequireArity(function, arguments, 2);
        if (arguments.Any(value => value.Kind == FerruleValueKind.Decimal))
        {
            throw Type(function, arguments.First(value => value.Kind == FerruleValueKind.Decimal));
        }
        if (
            arguments.Any(value => value.Kind is FerruleValueKind.Null or FerruleValueKind.JsonNull)
        )
        {
            return FerruleValue.Null;
        }

        var left = NumericOperand.From(arguments[0], function);
        var right = NumericOperand.From(arguments[1], function);
        if (left.IsDouble || right.IsDouble)
        {
            return FerruleValue.FromDouble(left.AsDouble() * right.AsDouble());
        }
        try
        {
            return FerruleValue.FromInt64(checked(left.Integer * right.Integer));
        }
        catch (OverflowException)
        {
            return FerruleValue.FromDouble((double)left.Integer * right.Integer);
        }
    }

    private static FerruleValue Divide(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("divide", arguments, 2);
        if (
            arguments[0].Kind == FerruleValueKind.Decimal
            || arguments[1].Kind == FerruleValueKind.Decimal
        )
        {
            var leftDecimal = DecimalOperand(arguments[0], "divide");
            var rightDecimal = DecimalOperand(arguments[1], "divide");
            try
            {
                return FerruleValue.FromDecimal(leftDecimal.DivideRounded(rightDecimal));
            }
            catch (FerruleDecimalException error)
            {
                throw DecimalArithmeticError("divide", error);
            }
        }

        var left = NumericOperand.From(arguments[0], "divide").AsDouble();
        var right = NumericOperand.From(arguments[1], "divide").AsDouble();
        if (right == 0.0)
        {
            throw new FerruleRuntimeException(
                FerruleRuntimeError.DivideByZero,
                "Division by zero."
            );
        }

        if (TryExactDecimalQuotient(arguments[0], arguments[1], out var exact))
        {
            return FerruleValue.FromDouble(exact);
        }

        return FerruleValue.FromDouble(left / right);
    }

    private static FerruleValue Comparison(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        Func<int, bool> matches
    )
    {
        RequireArity(function, arguments, 2);
        var left = arguments[0];
        var right = arguments[1];
        if (
            left.Kind
                is FerruleValueKind.Null
                    or FerruleValueKind.JsonNull
                    or FerruleValueKind.XmlNil
            || right.Kind
                is FerruleValueKind.Null
                    or FerruleValueKind.JsonNull
                    or FerruleValueKind.XmlNil
        )
        {
            return FerruleValue.FromBoolean(false);
        }

        var ordering = ValueOrdering(left, right);
        if (ordering is null)
        {
            throw Type(function, left.Kind == FerruleValueKind.Decimal ? left : right);
        }

        return FerruleValue.FromBoolean(matches(ordering.Value));
    }

    private static int? ValueOrdering(FerruleValue left, FerruleValue right)
    {
        if (left.Kind == FerruleValueKind.Decimal && right.Kind == FerruleValueKind.Decimal)
        {
            return left.DecimalValue.CompareTo(right.DecimalValue);
        }
        if (left.Kind == FerruleValueKind.Decimal && right.Kind == FerruleValueKind.Int64)
        {
            return left.DecimalValue.CompareTo(FerruleDecimal96.FromInt64(right.Int64Value));
        }
        if (left.Kind == FerruleValueKind.Int64 && right.Kind == FerruleValueKind.Decimal)
        {
            return FerruleDecimal96.FromInt64(left.Int64Value).CompareTo(right.DecimalValue);
        }
        if (left.Kind == FerruleValueKind.Decimal || right.Kind == FerruleValueKind.Decimal)
        {
            return null;
        }
        if (left.Kind == FerruleValueKind.Int64 && right.Kind == FerruleValueKind.Int64)
        {
            return left.Int64Value.CompareTo(right.Int64Value);
        }
        if (left.Kind == FerruleValueKind.Double && right.Kind == FerruleValueKind.Double)
        {
            return PartialDoubleComparison(left.DoubleValue, right.DoubleValue);
        }
        if (left.Kind == FerruleValueKind.Int64 && right.Kind == FerruleValueKind.Double)
        {
            return PartialDoubleComparison(left.Int64Value, right.DoubleValue);
        }
        if (left.Kind == FerruleValueKind.Double && right.Kind == FerruleValueKind.Int64)
        {
            return PartialDoubleComparison(left.DoubleValue, right.Int64Value);
        }
        if (left.Kind == FerruleValueKind.String && right.Kind == FerruleValueKind.String)
        {
            return CompareUnicodeScalars(left.StringValue, right.StringValue);
        }
        if (left.Kind == FerruleValueKind.String)
        {
            return CompareUnicodeScalars(left.StringValue, ScalarText(right));
        }
        if (right.Kind == FerruleValueKind.String)
        {
            return CompareUnicodeScalars(ScalarText(left), right.StringValue);
        }
        if (left.Kind == FerruleValueKind.Bool && right.Kind == FerruleValueKind.Bool)
        {
            return left.BooleanValue.CompareTo(right.BooleanValue);
        }

        return null;
    }

    private static int? PartialDoubleComparison(double left, double right) =>
        double.IsNaN(left) || double.IsNaN(right) ? null : left.CompareTo(right);

    private static int CompareUnicodeScalars(string left, string right)
    {
        var leftRunes = left.EnumerateRunes().GetEnumerator();
        var rightRunes = right.EnumerateRunes().GetEnumerator();
        while (true)
        {
            var hasLeft = leftRunes.MoveNext();
            var hasRight = rightRunes.MoveNext();
            if (!hasLeft || !hasRight)
            {
                return hasLeft.CompareTo(hasRight);
            }

            var comparison = leftRunes.Current.Value.CompareTo(rightRunes.Current.Value);
            if (comparison != 0)
            {
                return comparison;
            }
        }
    }

    private static List<Rune> Runes(string value)
    {
        var runes = new List<Rune>(value.Length);
        foreach (var rune in value.EnumerateRunes())
        {
            runes.Add(rune);
        }
        return runes;
    }

    private static int RuneCount(string value)
    {
        if (value.AsSpan().IndexOfAnyInRange('\uD800', '\uDFFF') < 0)
        {
            return value.Length;
        }
        var count = 0;
        foreach (var _ in value.EnumerateRunes())
        {
            count++;
        }
        return count;
    }

    private static bool EqualIgnoringAsciiCase(Rune left, Rune right) =>
        AsciiLower(left.Value) == AsciiLower(right.Value);

    private static int AsciiLower(int value) =>
        value is >= 'A' and <= 'Z' ? value + ('a' - 'A') : value;

    private const string RoundHalfCeilingName = "round_half_ceiling";
    private const string RoundHalfCeilingNotFinite = "requires a finite numeric value";

    // Mirrors the Rust `round_half_ceiling`: decimal digits, halves toward positive infinity.
    // Doubles contribute their shortest round-trip text, as Rust's `{:e}` does.
    private static FerruleValue RoundHalfCeiling(IReadOnlyList<FerruleValue> arguments)
    {
        if (arguments.Count is < 1 or > 2)
        {
            throw Arity(RoundHalfCeilingName, 1, arguments.Count);
        }
        var precision = arguments.Count == 2 ? HalfCeilingPrecision(arguments[1]) : 0;
        var value = arguments[0];
        switch (value.Kind)
        {
            case FerruleValueKind.Int64:
                return FerruleValue.FromInt64(HalfCeilingInteger(value.Int64Value, precision));
            case FerruleValueKind.Double when !double.IsFinite(value.DoubleValue):
                return value;
            case FerruleValueKind.Double:
                return FerruleValue.FromDouble(
                    HalfCeilingDigits
                        .ParseOrThrow(value.DoubleValue.ToString("R", CultureInfo.InvariantCulture))
                        .Round(precision)
                        .ToDouble()
                );
            case FerruleValueKind.String:
                var text = TrimRustWhitespace(value.StringValue);
                if (
                    long.TryParse(
                        text,
                        NumberStyles.AllowLeadingSign,
                        CultureInfo.InvariantCulture,
                        out var integer
                    )
                )
                {
                    return FerruleValue.FromInt64(HalfCeilingInteger(integer, precision));
                }
                if (!TryFiniteDouble(text, out _))
                {
                    throw InvalidArgument(RoundHalfCeilingName, RoundHalfCeilingNotFinite);
                }
                return FerruleValue.FromDouble(
                    HalfCeilingDigits.ParseOrThrow(text).Round(precision).ToDouble()
                );
            default:
                throw Type(RoundHalfCeilingName, value);
        }
    }

    private static int HalfCeilingPrecision(FerruleValue value)
    {
        switch (value.Kind)
        {
            case FerruleValueKind.Int64:
                return (int)Math.Clamp(value.Int64Value, int.MinValue, int.MaxValue);
            case FerruleValueKind.Double:
                return SaturatingInt32(RustRound(value.DoubleValue));
            case FerruleValueKind.String:
                var text = TrimRustWhitespace(value.StringValue);
                if (
                    long.TryParse(
                        text,
                        NumberStyles.AllowLeadingSign,
                        CultureInfo.InvariantCulture,
                        out var integer
                    )
                )
                {
                    return (int)Math.Clamp(integer, int.MinValue, int.MaxValue);
                }
                if (TryFiniteDouble(text, out var number))
                {
                    return SaturatingInt32(RustRound(number));
                }
                throw InvalidArgument(RoundHalfCeilingName, RoundHalfCeilingNotFinite);
            default:
                throw Type(RoundHalfCeilingName, value);
        }
    }

    private static long HalfCeilingInteger(long integer, int precision)
    {
        if (precision >= 0)
        {
            return integer;
        }
        var rounded = HalfCeilingDigits
            .ParseOrThrow(integer.ToString(CultureInfo.InvariantCulture))
            .Round(precision);
        if (rounded.Digits.Length == 0)
        {
            return 0;
        }
        // A nonzero result has at least `-precision` trailing zeros.
        var magnitude =
            rounded.Exponent > 19
                ? BigInteger.Pow(10, 20)
                : BigInteger.Parse(rounded.Digits, CultureInfo.InvariantCulture)
                    * BigInteger.Pow(10, (int)rounded.Exponent);
        var signed = rounded.Negative ? -magnitude : magnitude;
        if (signed < long.MinValue || signed > long.MaxValue)
        {
            throw new FerruleRuntimeException(
                FerruleRuntimeError.IntegerOverflow,
                $"`{RoundHalfCeilingName}` integer arithmetic overflowed.",
                function: RoundHalfCeilingName
            );
        }
        return (long)signed;
    }

    /// <summary>
    /// <c>Digits * 10^Exponent</c> with no leading or trailing zeros; zero has
    /// no digits and no sign.
    /// </summary>
    private sealed class HalfCeilingDigits
    {
        private const long ExponentLimit = 1_000_000_000_000;
        private const long FloatMagnitudeLimit = 400;

        private HalfCeilingDigits(bool negative, string digits, long exponent)
        {
            var leading = 0;
            while (leading < digits.Length && digits[leading] == '0')
            {
                leading++;
            }
            var end = digits.Length;
            while (end > leading && digits[end - 1] == '0')
            {
                end--;
            }
            Digits = digits[leading..end];
            Exponent = Digits.Length == 0 ? 0 : exponent + (digits.Length - end);
            Negative = Digits.Length != 0 && negative;
        }

        public bool Negative { get; }
        public string Digits { get; }
        public long Exponent { get; }

        public static HalfCeilingDigits ParseOrThrow(string text) =>
            Parse(text) ?? throw InvalidArgument(RoundHalfCeilingName, RoundHalfCeilingNotFinite);

        // `[+-]?(d+(.d*)?|.d+)([eE][+-]?d+)?`
        private static HalfCeilingDigits? Parse(string text)
        {
            var mantissa = text;
            long exponent = 0;
            var exponentIndex = text.IndexOfAny(['e', 'E']);
            if (exponentIndex >= 0)
            {
                mantissa = text[..exponentIndex];
                if (!TryParseExponent(text[(exponentIndex + 1)..], out exponent))
                {
                    return null;
                }
            }
            var negative = mantissa.StartsWith('-');
            if (mantissa.StartsWith('-') || mantissa.StartsWith('+'))
            {
                mantissa = mantissa[1..];
            }
            var point = mantissa.IndexOf('.');
            var whole = point < 0 ? mantissa : mantissa[..point];
            var fraction = point < 0 ? string.Empty : mantissa[(point + 1)..];
            if (
                (whole.Length == 0 && fraction.Length == 0)
                || !whole.All(char.IsAsciiDigit)
                || !fraction.All(char.IsAsciiDigit)
            )
            {
                return null;
            }
            return new HalfCeilingDigits(negative, whole + fraction, exponent - fraction.Length);
        }

        private static bool TryParseExponent(string text, out long exponent)
        {
            exponent = 0;
            var negative = text.StartsWith('-');
            var digits = text.StartsWith('-') || text.StartsWith('+') ? text[1..] : text;
            if (digits.Length == 0 || !digits.All(char.IsAsciiDigit))
            {
                return false;
            }
            foreach (var digit in digits)
            {
                exponent = Math.Min(exponent * 10 + (digit - '0'), ExponentLimit);
            }
            if (negative)
            {
                exponent = -exponent;
            }
            return true;
        }

        public HalfCeilingDigits Round(int precision)
        {
            var last = -(long)precision;
            if (Digits.Length == 0 || Exponent >= last)
            {
                return this;
            }
            var dropped = last - Exponent;
            var kept = (int)Math.Max(Digits.Length - dropped, 0);
            // Below the first dropped place every digit is an implicit zero.
            var first = dropped > Digits.Length ? 0 : Digits[kept] - '0';
            var rest = dropped <= Digits.Length && Digits.AsSpan(kept + 1).ContainsAnyExcept('0');
            var up = first > 5 || (first == 5 && (rest || !Negative));
            var digits = Digits[..kept];
            if (up)
            {
                digits = Increment(digits);
            }
            return new HalfCeilingDigits(Negative, digits, last);
        }

        public double ToDouble()
        {
            if (Digits.Length == 0)
            {
                return 0.0;
            }
            var magnitude = Exponent + Digits.Length;
            var value =
                magnitude > FloatMagnitudeLimit ? double.PositiveInfinity
                : magnitude < -FloatMagnitudeLimit ? 0.0
                : double.Parse(
                    $"{Digits}e{Exponent.ToString(CultureInfo.InvariantCulture)}",
                    NumberStyles.Float,
                    CultureInfo.InvariantCulture
                );
            return Negative ? -value : value;
        }

        private static string Increment(string digits)
        {
            var result = digits.ToCharArray();
            for (var index = result.Length - 1; index >= 0; index--)
            {
                if (result[index] != '9')
                {
                    result[index]++;
                    return new string(result);
                }
                result[index] = '0';
            }
            return "1" + new string(result);
        }
    }

    private static double NumberArgument(FerruleValue value, string function) =>
        value.Kind switch
        {
            FerruleValueKind.Int64 => value.Int64Value,
            FerruleValueKind.Double => value.DoubleValue,
            _ => throw Type(function, value),
        };

    private static double RustRound(double value) =>
        Math.Round(value, MidpointRounding.AwayFromZero);

    private static long SaturatingInt64(double value)
    {
        if (double.IsNaN(value))
        {
            return 0;
        }
        if (value >= -(double)long.MinValue)
        {
            return long.MaxValue;
        }
        if (value <= long.MinValue)
        {
            return long.MinValue;
        }
        return (long)Math.Truncate(value);
    }

    private static int SaturatingInt32(double value)
    {
        if (double.IsNaN(value))
        {
            return 0;
        }
        if (value >= int.MaxValue)
        {
            return int.MaxValue;
        }
        if (value <= int.MinValue)
        {
            return int.MinValue;
        }
        return (int)Math.Truncate(value);
    }

    private static long SaturatingAdd(long left, long right)
    {
        if (right > 0 && left > long.MaxValue - right)
        {
            return long.MaxValue;
        }
        if (right < 0 && left < long.MinValue - right)
        {
            return long.MinValue;
        }
        return left + right;
    }

    private static double PowInteger(double value, int exponent)
    {
        var reciprocal = exponent < 0;
        var result = 1.0;
        while (true)
        {
            if ((exponent & 1) != 0)
            {
                result *= value;
            }
            exponent /= 2;
            if (exponent == 0)
            {
                break;
            }
            value *= value;
        }
        return reciprocal ? 1.0 / result : result;
    }

    private static bool IsRustWhitespace(char character) =>
        character
            is >= '\u0009'
                and <= '\u000D'
                or '\u0020'
                or '\u0085'
                or '\u00A0'
                or '\u1680'
                or >= '\u2000'
                and <= '\u200A'
                or '\u2028'
                or '\u2029'
                or '\u202F'
                or '\u205F'
                or '\u3000';

    internal static string ScalarText(FerruleValue value) =>
        value.Kind switch
        {
            FerruleValueKind.Null or FerruleValueKind.JsonNull or FerruleValueKind.XmlNil =>
                string.Empty,
            FerruleValueKind.Bool => value.BooleanValue ? "true" : "false",
            FerruleValueKind.Int64 => value.Int64Value.ToString(CultureInfo.InvariantCulture),
            FerruleValueKind.Double => DoubleText(value.DoubleValue),
            FerruleValueKind.String => value.StringValue,
            FerruleValueKind.Decimal => value.DecimalValue.ToString(),
            _ => string.Empty,
        };

    private static string DoubleText(double value)
    {
        if (double.IsNaN(value))
        {
            return "NaN";
        }
        if (double.IsPositiveInfinity(value))
        {
            return "inf";
        }
        if (double.IsNegativeInfinity(value))
        {
            return "-inf";
        }

        var text = value.ToString("R", CultureInfo.InvariantCulture);
        var exponentMarker = text.IndexOfAny(['E', 'e']);
        if (exponentMarker < 0)
        {
            return text;
        }

        var mantissa = text[..exponentMarker];
        var exponent = int.Parse(text[(exponentMarker + 1)..], CultureInfo.InvariantCulture);
        var negative = mantissa.StartsWith("-", StringComparison.Ordinal);
        if (negative)
        {
            mantissa = mantissa[1..];
        }
        var decimalPoint = mantissa.IndexOf('.');
        var digitsBeforePoint = decimalPoint < 0 ? mantissa.Length : decimalPoint;
        var digits = mantissa.Replace(".", string.Empty, StringComparison.Ordinal);
        var targetPoint = digitsBeforePoint + exponent;
        var expanded = targetPoint switch
        {
            <= 0 => "0." + new string('0', -targetPoint) + digits,
            _ when targetPoint >= digits.Length => digits
                + new string('0', targetPoint - digits.Length),
            _ => digits.Insert(targetPoint, "."),
        };
        return negative ? "-" + expanded : expanded;
    }

    private static bool TryExactDecimalNumeric(
        NumericOperation operation,
        IReadOnlyList<FerruleValue> values,
        out double result
    )
    {
        result = 0.0;
        if (!ExactDecimal.TryFrom(values[0], out var accumulated))
        {
            return false;
        }
        for (var index = 1; index < values.Count; index++)
        {
            if (!ExactDecimal.TryFrom(values[index], out var operand))
            {
                return false;
            }
            var ok = operation switch
            {
                NumericOperation.Add => accumulated.TryAdd(operand, out accumulated),
                NumericOperation.Subtract => accumulated.TrySubtract(operand, out accumulated),
                NumericOperation.Multiply => accumulated.TryMultiply(operand, out accumulated),
                _ => false,
            };
            if (!ok)
            {
                return false;
            }
        }

        return accumulated.TryToDouble(out result);
    }

    private static bool TryExactDecimalQuotient(
        FerruleValue leftValue,
        FerruleValue rightValue,
        out double result
    )
    {
        result = 0.0;
        return ExactDecimal.TryFrom(leftValue, out var left)
            && ExactDecimal.TryFrom(rightValue, out var right)
            && left.TryDivideExact(right, out var quotient)
            && quotient.TryToDouble(out result);
    }

    private enum NumericOperation
    {
        Add,
        Subtract,
        Multiply,
    }

    private readonly struct NumericOperand
    {
        private NumericOperand(long integer)
        {
            Integer = integer;
            Double = default;
            IsDouble = false;
        }

        private NumericOperand(double value)
        {
            Integer = default;
            Double = value;
            IsDouble = true;
        }

        internal long Integer { get; }

        internal double Double { get; }

        internal bool IsDouble { get; }

        internal double AsDouble() => IsDouble ? Double : Integer;

        internal static NumericOperand From(FerruleValue value, string function)
        {
            if (value.Kind == FerruleValueKind.Int64)
            {
                return new NumericOperand(value.Int64Value);
            }
            if (value.Kind == FerruleValueKind.Double)
            {
                return new NumericOperand(value.DoubleValue);
            }
            if (value.Kind == FerruleValueKind.String)
            {
                var text = value.StringValue.AsSpan().Trim();
                if (
                    long.TryParse(
                        text,
                        NumberStyles.Integer,
                        CultureInfo.InvariantCulture,
                        out var integer
                    )
                )
                {
                    return new NumericOperand(integer);
                }
                if (
                    double.TryParse(
                        text,
                        NumberStyles.Float,
                        CultureInfo.InvariantCulture,
                        out var number
                    ) && double.IsFinite(number)
                )
                {
                    return new NumericOperand(number);
                }
            }

            throw Type(function, value);
        }
    }

    private readonly struct ExactDecimal
    {
        private ExactDecimal(Int128 coefficient, int exponent)
        {
            Coefficient = coefficient;
            Exponent = exponent;
        }

        internal Int128 Coefficient { get; }

        internal int Exponent { get; }

        internal static bool TryFrom(FerruleValue value, out ExactDecimal result)
        {
            switch (value.Kind)
            {
                case FerruleValueKind.Int64:
                    result = Normalize(value.Int64Value, 0);
                    return true;
                case FerruleValueKind.Double:
                {
                    var number = value.DoubleValue;
                    if (!double.IsFinite(number) || (number == 0.0 && double.IsNegative(number)))
                    {
                        result = default;
                        return false;
                    }
                    return TryFromFiniteNonNegativeZeroDouble(number, out result);
                }
                case FerruleValueKind.String:
                {
                    var text = value.StringValue.AsSpan().Trim();
                    if (
                        long.TryParse(
                            text,
                            NumberStyles.Integer,
                            CultureInfo.InvariantCulture,
                            out var integer
                        )
                    )
                    {
                        result = Normalize(integer, 0);
                        return true;
                    }
                    if (
                        double.TryParse(
                            text,
                            NumberStyles.Float,
                            CultureInfo.InvariantCulture,
                            out var number
                        )
                        && double.IsFinite(number)
                        && !(number == 0.0 && double.IsNegative(number))
                    )
                    {
                        return TryFromFiniteNonNegativeZeroDouble(number, out result);
                    }
                    result = default;
                    return false;
                }
                default:
                    result = default;
                    return false;
            }
        }

        private static bool TryFromFiniteNonNegativeZeroDouble(
            double number,
            out ExactDecimal result
        )
        {
            Span<char> buf = stackalloc char[64];
            if (!number.TryFormat(buf, out var len, "R", CultureInfo.InvariantCulture))
            {
                result = default;
                return false;
            }
            return TryParseSpan(buf[..len], out result);
        }

        internal bool TryToDouble(out double result)
        {
            result = 0.0;
            Span<char> buffer = stackalloc char[64];
            if (
                !Coefficient.TryFormat(
                    buffer,
                    out var coefLen,
                    default,
                    CultureInfo.InvariantCulture
                )
                || coefLen >= buffer.Length - 2
            )
            {
                return false;
            }
            buffer[coefLen] = 'e';
            if (
                !Exponent.TryFormat(
                    buffer[(coefLen + 1)..],
                    out var expLen,
                    default,
                    CultureInfo.InvariantCulture
                )
            )
            {
                return false;
            }

            return double.TryParse(
                    buffer[..(coefLen + 1 + expLen)],
                    NumberStyles.Float,
                    CultureInfo.InvariantCulture,
                    out result
                ) && double.IsFinite(result);
        }

        internal bool TryAdd(ExactDecimal other, out ExactDecimal result) =>
            TryCombine(other, subtract: false, out result);

        internal bool TrySubtract(ExactDecimal other, out ExactDecimal result) =>
            TryCombine(other, subtract: true, out result);

        private bool TryCombine(ExactDecimal other, bool subtract, out ExactDecimal result)
        {
            if (other.Coefficient == 0)
            {
                result = this;
                return true;
            }
            if (Coefficient == 0)
            {
                if (subtract)
                {
                    if (other.Coefficient == Int128.MinValue)
                    {
                        result = default;
                        return false;
                    }
                    result = new ExactDecimal(-other.Coefficient, other.Exponent);
                    return true;
                }
                result = other;
                return true;
            }

            Int128 left;
            Int128 right;
            int exponent;
            if (Exponent >= other.Exponent)
            {
                var shift = (long)Exponent - other.Exponent;
                if (!TryScaleTen(Coefficient, shift, out left))
                {
                    result = default;
                    return false;
                }
                right = other.Coefficient;
                exponent = other.Exponent;
            }
            else
            {
                var shift = (long)other.Exponent - Exponent;
                if (!TryScaleTen(other.Coefficient, shift, out right))
                {
                    result = default;
                    return false;
                }
                left = Coefficient;
                exponent = Exponent;
            }

            Int128 combined;
            if (subtract)
            {
                if (!TrySubtractInt128(left, right, out combined))
                {
                    result = default;
                    return false;
                }
            }
            else if (!TryAddInt128(left, right, out combined))
            {
                result = default;
                return false;
            }

            result = Normalize(combined, exponent);
            return true;
        }

        internal bool TryMultiply(ExactDecimal other, out ExactDecimal result)
        {
            var exponent = (long)Exponent + other.Exponent;
            if (exponent is < int.MinValue or > int.MaxValue)
            {
                result = default;
                return false;
            }
            if (Coefficient == 0 || other.Coefficient == 0)
            {
                result = new ExactDecimal(0, 0);
                return true;
            }

            var negative = (Coefficient < 0) ^ (other.Coefficient < 0);
            var magA = UnsignedAbs(Coefficient);
            var magB = UnsignedAbs(other.Coefficient);
            UInt128 limit = negative ? ((UInt128)1 << 127) : (((UInt128)1 << 127) - 1);
            if (magB > limit / magA)
            {
                result = default;
                return false;
            }
            var productMag = magA * magB;
            result = Normalize(SignedMagnitude(negative, productMag), (int)exponent);
            return true;
        }

        internal bool TryDivideExact(ExactDecimal other, out ExactDecimal result)
        {
            // Let IEEE-754 division handle zero dividend (preserving -0.0) and zero divisor.
            if (Coefficient == 0 || other.Coefficient == 0)
            {
                result = default;
                return false;
            }

            var negative = (Coefficient < 0) ^ (other.Coefficient < 0);
            var leftMag = UnsignedAbs(Coefficient);
            var rightMag = UnsignedAbs(other.Coefficient);
            var common = Gcd(leftMag, rightMag);
            var numerator = leftMag / common;
            var denominator = rightMag / common;

            var twos = 0;
            while ((denominator & 1) == 0)
            {
                denominator >>= 1;
                twos++;
            }
            var fives = 0;
            while (denominator % 5 == 0)
            {
                denominator /= 5;
                fives++;
            }
            if (denominator != 1)
            {
                result = default;
                return false;
            }

            int scale;
            UInt128 factor;
            int extra;
            if (twos >= fives)
            {
                scale = twos;
                factor = 5;
                extra = twos - fives;
            }
            else
            {
                scale = fives;
                factor = 2;
                extra = fives - twos;
            }

            UInt128 limit = negative ? ((UInt128)1 << 127) : (((UInt128)1 << 127) - 1);
            for (var i = 0; i < extra; i++)
            {
                if (numerator > limit / factor)
                {
                    result = default;
                    return false;
                }
                numerator *= factor;
            }
            if (numerator > limit)
            {
                result = default;
                return false;
            }

            var exponent = (long)Exponent - other.Exponent - scale;
            if (exponent is < int.MinValue or > int.MaxValue)
            {
                result = default;
                return false;
            }

            result = Normalize(SignedMagnitude(negative, numerator), (int)exponent);
            return true;
        }

        private static UInt128 UnsignedAbs(Int128 value) =>
            value < 0 ? (UInt128)(-(value + 1)) + 1 : (UInt128)value;

        private static Int128 SignedMagnitude(bool negative, UInt128 magnitude) =>
            negative
                ? (magnitude == ((UInt128)1 << 127) ? Int128.MinValue : -(Int128)magnitude)
                : (Int128)magnitude;

        private static bool TryScaleTen(Int128 value, long shift, out Int128 scaled)
        {
            if (shift == 0)
            {
                scaled = value;
                return true;
            }
            if (shift > 38)
            {
                scaled = default;
                return false;
            }
            var negative = value < 0;
            var magnitude = UnsignedAbs(value);
            UInt128 limit = negative ? ((UInt128)1 << 127) : (((UInt128)1 << 127) - 1);
            for (var i = 0; i < shift; i++)
            {
                if (magnitude > limit / 10)
                {
                    scaled = default;
                    return false;
                }
                magnitude *= 10;
            }
            scaled = SignedMagnitude(negative, magnitude);
            return true;
        }

        private static bool TryAddInt128(Int128 left, Int128 right, out Int128 result)
        {
            if (
                (right > 0 && left > Int128.MaxValue - right)
                || (right < 0 && left < Int128.MinValue - right)
            )
            {
                result = default;
                return false;
            }
            result = left + right;
            return true;
        }

        private static bool TrySubtractInt128(Int128 left, Int128 right, out Int128 result)
        {
            if (
                (right < 0 && left > Int128.MaxValue + right)
                || (right > 0 && left < Int128.MinValue + right)
            )
            {
                result = default;
                return false;
            }
            result = left - right;
            return true;
        }

        private static UInt128 Gcd(UInt128 a, UInt128 b)
        {
            while (b != 0)
            {
                var remainder = a % b;
                a = b;
                b = remainder;
            }
            return a;
        }

        private static bool TryParseSpan(ReadOnlySpan<char> lexical, out ExactDecimal result)
        {
            result = default;
            if (lexical.IsEmpty)
            {
                return false;
            }
            var exponentMarker = lexical.IndexOfAny('e', 'E');
            var mantissa = exponentMarker < 0 ? lexical : lexical[..exponentMarker];
            var scientificExponent = 0;
            if (
                exponentMarker >= 0
                && !int.TryParse(
                    lexical[(exponentMarker + 1)..],
                    NumberStyles.Integer,
                    CultureInfo.InvariantCulture,
                    out scientificExponent
                )
            )
            {
                return false;
            }
            var negative = mantissa.Length > 0 && mantissa[0] == '-';
            if (negative)
            {
                mantissa = mantissa[1..];
            }
            var dot = mantissa.IndexOf('.');
            var whole = dot < 0 ? mantissa : mantissa[..dot];
            var fraction = dot < 0 ? ReadOnlySpan<char>.Empty : mantissa[(dot + 1)..];
            if (whole.Length == 0)
            {
                return false;
            }

            UInt128 limit = negative ? ((UInt128)1 << 127) : (((UInt128)1 << 127) - 1);
            UInt128 magnitude = 0;
            for (var i = 0; i < whole.Length; i++)
            {
                var c = whole[i];
                if (c is < '0' or > '9')
                {
                    return false;
                }
                var digit = (UInt128)(c - '0');
                if (magnitude > (limit - digit) / 10)
                {
                    return false;
                }
                magnitude = magnitude * 10 + digit;
            }
            for (var i = 0; i < fraction.Length; i++)
            {
                var c = fraction[i];
                if (c is < '0' or > '9')
                {
                    return false;
                }
                var digit = (UInt128)(c - '0');
                if (magnitude > (limit - digit) / 10)
                {
                    return false;
                }
                magnitude = magnitude * 10 + digit;
            }

            Int128 coefficient = negative
                ? (magnitude == ((UInt128)1 << 127) ? Int128.MinValue : -(Int128)magnitude)
                : (Int128)magnitude;
            var exponent = (long)scientificExponent - fraction.Length;
            if (exponent is < int.MinValue or > int.MaxValue)
            {
                return false;
            }
            result = Normalize(coefficient, (int)exponent);
            return true;
        }

        private static ExactDecimal Normalize(Int128 coefficient, int exponent)
        {
            if (coefficient == 0)
            {
                return new ExactDecimal(0, 0);
            }
            while (coefficient % 10 == 0)
            {
                coefficient /= 10;
                exponent++;
            }
            return new ExactDecimal(coefficient, exponent);
        }
    }
}
