using Ferrule.Runtime;

namespace Ferrule.Runtime.SmokeTests;

internal static partial class Program
{
    private static void DecimalValueIdentity()
    {
        Equal(6, (int)FerruleValueKind.String);
        foreach (
            var text in new[]
            {
                "0",
                "0.1",
                "-1.25",
                "9007199254740993",
                "79228162514264337593543950335",
                "0.0000000000000000000000000001",
            }
        )
        {
            var number = FerruleDecimal96.ParseExact(text);
            var value = FerruleValue.FromDecimal(number);
            Equal(FerruleValueKind.Decimal, value.Kind);
            Equal(number, value.DecimalValue);
            Equal(text, value.ToString());
            Equal(value, FerruleValue.FromDecimal(FerruleDecimal96.ParseExact(text)));
            Equal(value.GetHashCode(), FerruleValue.FromDecimal(number).GetHashCode());
            NotEqual(value, FerruleValue.FromString(text));
            Error(FerruleRuntimeError.ValueKindMismatch, () =>
            {
                _ = value.DoubleValue;
            });
        }
        NotEqual(
            FerruleValue.FromDecimal(FerruleDecimal96.ParseExact("1")),
            FerruleValue.FromInt64(1)
        );
        NotEqual(
            FerruleValue.FromDecimal(FerruleDecimal96.ParseExact("0.1")),
            FerruleValue.FromDouble(0.1)
        );
        Equal(FerruleValueKind.Null, default(FerruleValue).Kind);
        var exact = FerruleValue.FromDecimal(FerruleDecimal96.ParseExact("9007199254740993.1"));
        Equal(
            FerruleValue.FromString("9007199254740993.1"),
            FerruleFunctions.Call("string", new[] { exact })
        );
        Equal(FerruleValue.FromBoolean(true), FerruleFunctions.Call("is_numeric", new[] { exact }));
        foreach (var function in new[] { "to_number", "boolean", "positive", "floor" })
        {
            Error(FerruleRuntimeError.FunctionType, () =>
                FerruleFunctions.Call(function, new[] { exact })
            );
        }
        Error(FerruleRuntimeError.FunctionType, () =>
            FerruleFunctions.Call("sqlite_multiply", new[] { exact, FerruleValue.FromInt64(1) })
        );
        Error(FerruleRuntimeError.FunctionType, () =>
            FerruleFunctions.Call("sqlite_multiply", new[] { FerruleValue.FromInt64(1), exact })
        );
        foreach (
            var operation in new[]
            {
                FerruleAggregateOperation.Sum,
                FerruleAggregateOperation.Avg,
                FerruleAggregateOperation.Min,
                FerruleAggregateOperation.Max,
            }
        )
        {
            for (var index = 0; index < 3; index++)
            {
                var values = new[]
                {
                    FerruleValue.FromInt64(1),
                    FerruleValue.FromInt64(2),
                    FerruleValue.FromInt64(3),
                };
                values[index] = exact;
                Error(FerruleRuntimeError.AggregateUnsupportedScalar, () =>
                    FerruleAggregates.Apply(operation, values)
                );
            }
        }
        Equal(
            exact,
            FerruleAggregates.Apply(
                FerruleAggregateOperation.ItemAt,
                new[] { exact },
                FerruleValue.FromInt64(1)
            )
        );
        Equal(
            FerruleValue.FromInt64(1),
            FerruleAggregates.Apply(FerruleAggregateOperation.Count, new[] { exact })
        );
        Equal(
            FerruleValue.FromString("9007199254740993.1"),
            FerruleAggregates.Apply(FerruleAggregateOperation.Join, new[] { exact })
        );
        Error(FerruleRuntimeError.AggregateUnsupportedScalar, () =>
            FerruleAggregates.Apply(FerruleAggregateOperation.ItemAt, new[] { exact }, exact)
        );
        var sortedValues = new[]
        {
            FerruleValue.FromDecimal(FerruleDecimal96.ParseExact("9007199254740993")),
            FerruleValue.FromDecimal(FerruleDecimal96.ParseExact("9007199254740992")),
            FerruleValue.FromInt64(1),
            FerruleValue.FromDecimal(FerruleDecimal96.ParseExact("9007199254740992")),
        };
        Equal(
            "2,1,3,0",
            string.Join(
                ",",
                FerruleSequences.StableSort(
                    new[] { 0, 1, 2, 3 },
                    new[] { new FerruleSortKey<int>(index => sortedValues[index]) }
                )
            )
        );
        Equal(
            "0,1,3,2",
            string.Join(
                ",",
                FerruleSequences.StableSort(
                    new[] { 0, 1, 2, 3 },
                    new[] { new FerruleSortKey<int>(index => sortedValues[index], true) }
                )
            )
        );
        foreach (var absent in new[] { FerruleValue.Null, FerruleValue.JsonNull })
        {
            Error(FerruleRuntimeError.FunctionType, () =>
                FerruleFunctions.Call("sqlite_multiply", new[] { exact, absent })
            );
            Error(FerruleRuntimeError.FunctionType, () =>
                FerruleFunctions.Call("sqlite_multiply", new[] { absent, exact })
            );
        }
        foreach (
            var scalarType in new[]
            {
                FerruleScalarType.String,
                FerruleScalarType.Int64,
                FerruleScalarType.Double,
                FerruleScalarType.Bool,
            }
        )
        {
            Error(FerruleRuntimeError.UserFunctionType, () =>
                FerruleUserFunctions.Adapt(exact, scalarType, 1, null)
            );
            var row = new FerruleGroup(
                new[] { new FerruleField("Amount", new FerruleScalar(exact)) }
            );
            try
            {
                _ = FerruleCsv.Serialize(
                    new FerruleRepeated(new[] { row }),
                    new[] { new FerruleCsvField("Amount", scalarType) }
                );
                throw new InvalidOperationException(
                    "A decimal must not be admitted by a legacy CSV scalar type."
                );
            }
            catch (FerruleCsvException error)
            {
                Equal(FerruleCsvError.ValueType, error.Error);
                Equal("decimal", error.Got);
            }
        }
    }

    private static void DecimalArithmeticAndComparisons()
    {
        static FerruleValue Dec(string text) =>
            FerruleValue.FromDecimal(FerruleDecimal96.ParseExact(text));

        // Legacy exact base-10 fast paths.
        Equal(
            FerruleValue.FromDouble(0.3),
            FerruleFunctions.Call("add", new[] { FerruleValue.FromDouble(0.1), FerruleValue.FromDouble(0.2) })
        );
        Equal(
            FerruleValue.FromDouble(0.6),
            FerruleFunctions.Call(
                "add",
                new[]
                {
                    FerruleValue.FromDouble(0.1),
                    FerruleValue.FromDouble(0.2),
                    FerruleValue.FromDouble(0.3),
                }
            )
        );
        Equal(
            FerruleValue.FromDouble(99_999_999.99),
            FerruleFunctions.Call(
                "subtract",
                new[] { FerruleValue.FromDouble(100_000_000.0), FerruleValue.FromDouble(0.01) }
            )
        );
        Equal(
            FerruleValue.FromDouble(-0.01),
            FerruleFunctions.Call(
                "subtract",
                new[]
                {
                    FerruleValue.FromDouble(100_000_000.0),
                    FerruleValue.FromDouble(100_000_000.01),
                }
            )
        );
        Equal(
            FerruleValue.FromDouble(0.01),
            FerruleFunctions.Call(
                "subtract",
                new[]
                {
                    FerruleValue.FromDouble(100_000_000.01),
                    FerruleValue.FromDouble(100_000_000.0),
                }
            )
        );
        Equal(
            FerruleValue.FromDouble(3.0),
            FerruleFunctions.Call(
                "divide",
                new[] { FerruleValue.FromDouble(0.3), FerruleValue.FromDouble(0.1) }
            )
        );
        Equal(
            FerruleValue.FromDouble(1.0 / 3.0),
            FerruleFunctions.Call(
                "divide",
                new[] { FerruleValue.FromDouble(1.0), FerruleValue.FromDouble(3.0) }
            )
        );
        Equal(
            FerruleValue.FromInt64(3),
            FerruleFunctions.Call("add", new[] { FerruleValue.FromInt64(1), FerruleValue.FromInt64(2) })
        );
        foreach (
            var (function, left, right) in new[]
            {
                ("add", -0.0, -0.0),
                ("subtract", -0.0, 0.0),
                ("divide", 0.0, -1.0),
                ("divide", -0.0, 1.0),
            }
        )
        {
            var zero = FerruleFunctions.Call(
                function,
                new[] { FerruleValue.FromDouble(left), FerruleValue.FromDouble(right) }
            );
            Equal(true, zero.DoubleValue == 0.0 && double.IsNegative(zero.DoubleValue));
        }
        Equal(
            FerruleValue.FromDouble(1e300),
            FerruleFunctions.Call(
                "add",
                new[] { FerruleValue.FromDouble(1e300), FerruleValue.FromDouble(1e-300) }
            )
        );
        Equal(
            FerruleValue.FromDouble(double.PositiveInfinity),
            FerruleFunctions.Call(
                "add",
                new[] { FerruleValue.FromDouble(double.PositiveInfinity), FerruleValue.FromDouble(1.0) }
            )
        );
        Equal(
            true,
            double.IsNaN(
                FerruleFunctions
                    .Call("add", new[] { FerruleValue.FromDouble(double.NaN), FerruleValue.FromDouble(1.0) })
                    .DoubleValue
            )
        );
        Equal(
            FerruleValue.FromDouble(0.0),
            FerruleFunctions.Call(
                "divide",
                new[] { FerruleValue.FromDouble(1.0), FerruleValue.FromDouble(double.PositiveInfinity) }
            )
        );

        // Native Decimal arithmetic.
        Equal(Dec("0.3"), FerruleFunctions.Call("add", new[] { Dec("0.1"), Dec("0.2") }));
        Equal(
            Dec("9007199254740994.1"),
            FerruleFunctions.Call("add", new[] { Dec("9007199254740993.1"), FerruleValue.FromInt64(1) })
        );
        Equal(
            Dec("9007199254740994.1"),
            FerruleFunctions.Call("add", new[] { FerruleValue.FromInt64(1), Dec("9007199254740993.1") })
        );
        Equal(
            Dec("2.3"),
            FerruleFunctions.Call("add", new[] { Dec("0.1"), FerruleValue.FromInt64(2), Dec("0.2") })
        );
        Equal(
            Dec("-0.01"),
            FerruleFunctions.Call("subtract", new[] { Dec("100000000"), Dec("100000000.01") })
        );
        Equal(
            Dec("6.5"),
            FerruleFunctions.Call("subtract", new[] { Dec("10"), FerruleValue.FromInt64(3), Dec("0.5") })
        );
        Equal(
            Dec("1.35"),
            FerruleFunctions.Call("multiply", new[] { Dec("0.09"), FerruleValue.FromInt64(15) })
        );
        Equal(
            Dec("2.7"),
            FerruleFunctions.Call("multiply", new[] { Dec("0.09"), FerruleValue.FromInt64(15), Dec("2") })
        );
        Equal(Dec("3"), FerruleFunctions.Call("divide", new[] { Dec("0.3"), Dec("0.1") }));
        Equal(
            Dec("0.3333333333333333333333333333"),
            FerruleFunctions.Call("divide", new[] { Dec("1"), FerruleValue.FromInt64(3) })
        );
        Equal(
            Dec("0.6666666666666666666666666667"),
            FerruleFunctions.Call("divide", new[] { FerruleValue.FromInt64(2), Dec("3") })
        );

        foreach (
            var args in new[]
            {
                new[] { Dec("1"), Dec("0") },
                new[] { Dec("1"), FerruleValue.FromInt64(0) },
                new[] { FerruleValue.FromInt64(1), Dec("0") },
            }
        )
        {
            Error(FerruleRuntimeError.DivideByZero, () => FerruleFunctions.Call("divide", args));
        }

        var max = Dec("79228162514264337593543950335");
        foreach (
            var (function, args) in new[]
            {
                ("add", new[] { max, FerruleValue.FromInt64(1) }),
                ("subtract", new[] { Dec("-79228162514264337593543950335"), FerruleValue.FromInt64(1) }),
                ("multiply", new[] { max, FerruleValue.FromInt64(2) }),
                ("divide", new[] { max, Dec("0.1") }),
            }
        )
        {
            var overflow = Error(
                FerruleRuntimeError.DecimalConversion,
                () => FerruleFunctions.Call(function, args)
            );
            Equal(
                true,
                overflow.InnerException
                    is FerruleDecimalException { Error: FerruleDecimalError.Overflow }
            );
        }

        Error(FerruleRuntimeError.FunctionType, () =>
            FerruleFunctions.Call(
                "add",
                new[] { max, FerruleValue.FromInt64(1), FerruleValue.FromDouble(0.5) }
            )
        );
        foreach (var function in new[] { "add", "subtract", "multiply", "divide" })
        {
            foreach (
                var other in new[]
                {
                    FerruleValue.FromDouble(1.0),
                    FerruleValue.FromString("1"),
                    FerruleValue.FromBoolean(true),
                    FerruleValue.Null,
                    FerruleValue.JsonNull,
                    FerruleValue.XmlNil,
                }
            )
            {
                Error(FerruleRuntimeError.FunctionType, () =>
                    FerruleFunctions.Call(function, new[] { Dec("1"), other })
                );
                Error(FerruleRuntimeError.FunctionType, () =>
                    FerruleFunctions.Call(function, new[] { other, Dec("1") })
                );
            }
        }

        // Native Decimal comparisons.
        var high = Dec("9007199254740993");
        var low = Dec("9007199254740992");
        Equal(FerruleValue.FromBoolean(true), FerruleFunctions.Call("equal", new[] { high, high }));
        Equal(FerruleValue.FromBoolean(false), FerruleFunctions.Call("equal", new[] { high, low }));
        Equal(FerruleValue.FromBoolean(true), FerruleFunctions.Call("not_equal", new[] { high, low }));
        Equal(FerruleValue.FromBoolean(true), FerruleFunctions.Call("greater_than", new[] { high, low }));
        Equal(FerruleValue.FromBoolean(true), FerruleFunctions.Call("less_than", new[] { low, high }));
        Equal(FerruleValue.FromBoolean(true), FerruleFunctions.Call("less_or_equal", new[] { low, high }));
        Equal(
            FerruleValue.FromBoolean(true),
            FerruleFunctions.Call("greater_or_equal", new[] { high, high })
        );
        Equal(
            FerruleValue.FromBoolean(true),
            FerruleFunctions.Call("equal", new[] { high, FerruleValue.FromInt64(9_007_199_254_740_993L) })
        );
        Equal(
            FerruleValue.FromBoolean(true),
            FerruleFunctions.Call(
                "greater_than",
                new[] { high, FerruleValue.FromInt64(9_007_199_254_740_992L) }
            )
        );
        Equal(
            FerruleValue.FromBoolean(true),
            FerruleFunctions.Call(
                "less_than",
                new[] { FerruleValue.FromInt64(9_007_199_254_740_992L), high }
            )
        );
        Equal(
            FerruleValue.FromBoolean(true),
            FerruleFunctions.Call(
                "equal",
                new[] { FerruleValue.FromInt64(long.MinValue), Dec("-9223372036854775808") }
            )
        );
        Equal(
            FerruleValue.FromBoolean(true),
            FerruleFunctions.Call(
                "equal",
                new[] { Dec("9223372036854775807"), FerruleValue.FromInt64(long.MaxValue) }
            )
        );
        foreach (
            var function in new[]
            {
                "equal",
                "not_equal",
                "less_than",
                "greater_than",
                "less_or_equal",
                "greater_or_equal",
            }
        )
        {
            foreach (
                var absent in new[]
                {
                    FerruleValue.Null,
                    FerruleValue.JsonNull,
                    FerruleValue.XmlNil,
                }
            )
            {
                Equal(
                    FerruleValue.FromBoolean(false),
                    FerruleFunctions.Call(function, new[] { high, absent })
                );
                Equal(
                    FerruleValue.FromBoolean(false),
                    FerruleFunctions.Call(function, new[] { absent, high })
                );
            }
            foreach (
                var other in new[]
                {
                    FerruleValue.FromDouble(1.0),
                    FerruleValue.FromString("9007199254740993"),
                    FerruleValue.FromBoolean(true),
                }
            )
            {
                Error(FerruleRuntimeError.FunctionType, () =>
                    FerruleFunctions.Call(function, new[] { high, other })
                );
                Error(FerruleRuntimeError.FunctionType, () =>
                    FerruleFunctions.Call(function, new[] { other, high })
                );
            }
        }

        // Native Decimal format_number.
        Equal(
            FerruleValue.FromString("9,007,199,254,740,993.13"),
            FerruleFunctions.Call(
                "format_number",
                new[] { Dec("9007199254740993.125"), FerruleValue.FromString("#,##0.00") }
            )
        );
        Equal(
            FerruleValue.FromString("9007199254740993.125"),
            FerruleFunctions.Call(
                "format_number",
                new[] { Dec("9007199254740993.125"), FerruleValue.FromString("0.000") }
            )
        );
        Equal(
            FerruleValue.FromString("(1,234.57)"),
            FerruleFunctions.Call(
                "format_number",
                new[] { Dec("-1234.567"), FerruleValue.FromString("#,##0.00;(#,##0.00)") }
            )
        );
        Equal(
            FerruleValue.FromString("12.5%"),
            FerruleFunctions.Call(
                "format_number",
                new[] { Dec("0.125"), FerruleValue.FromString("0.0%") }
            )
        );
        Equal(
            FerruleValue.FromString("0.00"),
            FerruleFunctions.Call(
                "format_number",
                new[] { Dec("0"), FerruleValue.FromString("0.00") }
            )
        );
        Equal(
            FerruleValue.FromString("79,228,162,514,264,337,593,543,950,335"),
            FerruleFunctions.Call("format_number", new[] { max, FerruleValue.FromString("#,##0") })
        );
    }
}
