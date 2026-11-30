using System.Globalization;
using System.Text.Json;
using Ferrule.Runtime;

namespace Ferrule.Runtime.SmokeTests;

internal static partial class Program
{
    private static void PortableCatalogDispatch()
    {
        var path = Path.Combine(AppContext.BaseDirectory, "portable-dispatch.tsv");
        var context = ScopeContext.FromSource(Group());
        foreach (var line in File.ReadLines(path).Skip(1))
        {
            var columns = line.Split('\t');
            var name = columns[0];
            var typed = typeof(FerruleFunctions)
                .GetMethod(
                    "Call"
                        + string.Concat(
                            name.Split('_')
                                .Select(part => char.ToUpperInvariant(part[0]) + part[1..])
                        ),
                    [typeof(IReadOnlyList<FerruleValue>)]
                )!
                .CreateDelegate<Func<IReadOnlyList<FerruleValue>, FerruleValue>>();
            var minimum = int.Parse(columns[1], CultureInfo.InvariantCulture);
            var step = int.Parse(columns[3], CultureInfo.InvariantCulture);
            using var input = JsonDocument.Parse(columns[4]);
            var sample = input.RootElement.EnumerateArray().Select(CatalogValue).ToArray();
            var maximum =
                columns[2] == "*"
                    ? (int?)null
                    : int.Parse(columns[2], CultureInfo.InvariantCulture);
            var lastCount = maximum + 1 ?? sample.Length + step - 1;

            for (var count = 0; count <= lastCount; count++)
            {
                var arguments = new FerruleValue[count];
                Array.Copy(sample, arguments, Math.Min(sample.Length, count));
                try
                {
                    if (
                        count >= minimum
                        && (maximum is null || count <= maximum)
                        && (count - minimum) % step == 0
                    )
                    {
                        var actual = FerruleFunctions.Call(name, arguments);
                        var typedResult = typed(arguments);
                        if (count == sample.Length)
                        {
                            AssertCatalogResult(name, columns[5], actual);
                            AssertCatalogResult(name, columns[5], typedResult);
                        }
                    }
                    else if (name == "json_serialize_object")
                    {
                        // Incomplete triples have their own public diagnostic.
                        AssertInvalidArgument(
                            name,
                            "expected path, scalar type, and value triples",
                            arguments
                        );
                    }
                    else
                    {
                        AssertFunctionArity(name, minimum, arguments);
                    }
                }
                catch (Exception error)
                {
                    throw new InvalidOperationException(
                        $"{name} with {count} arguments: {error.Message}",
                        error
                    );
                }
            }
        }

        foreach (
            var name in new[]
            {
                "flextext_parse_field",
                "uppercase",
                "Upper",
                "not_a_ferrule_builtin",
            }
        )
        {
            var error = Error(FerruleRuntimeError.UnknownFunction, () =>
                FerruleFunctions.Call(name, [])
            );
            Equal(name, error.Function);
            Equal(
                name,
                Error(FerruleRuntimeError.UnknownFunction, () =>
                    context.CallJsonArrayProjection(0, name, [])
                ).Function
            );
        }

        Equal(Text("VALUE"), context.CallJsonArrayProjection(0, "upper", [Text("value")]));
        Equal(
            "substring",
            Error(FerruleRuntimeError.FunctionType, () =>
                FerruleFunctions.CallSubstring([FerruleValue.Null])
            ).Function
        );
        Equal(
            "format_number",
            Error(FerruleRuntimeError.FunctionType, () =>
                FerruleFunctions.CallFormatNumber(new FerruleValue[5])
            ).Function
        );
        Equal(
            "json_serialize_object",
            Error(FerruleRuntimeError.FunctionInvalidArgument, () =>
                FerruleFunctions.CallJsonSerializeObject([Text("[]")])
            ).Function
        );
        Equal(
            "json_parse_field",
            Error(FerruleRuntimeError.FunctionArity, () =>
                context.CallJsonParseField(0, [Bool(true)])
            ).Function
        );
    }

    private static void AssertCatalogResult(string name, string result, FerruleValue actual)
    {
        switch (name, result)
        {
            case ("create_guid", "guid"):
                Equal(true, Guid.TryParseExact(actual.StringValue, "N", out _));
                return;
            case ("random", "random"):
                Equal(true, actual.DoubleValue is >= 0 and < 1);
                return;
        }
        using var expected = JsonDocument.Parse(result);
        Equal(CatalogValue(expected.RootElement), actual);
    }

    // The fixture uses the native ir::Value scalar representation.
    private static FerruleValue CatalogValue(JsonElement value) =>
        value.ValueKind switch
        {
            JsonValueKind.Null => FerruleValue.Null,
            JsonValueKind.True or JsonValueKind.False => Bool(value.GetBoolean()),
            JsonValueKind.String => Text(value.GetString()!),
            JsonValueKind.Number when value.TryGetInt64(out var integer) => FerruleValue.FromInt64(
                integer
            ),
            JsonValueKind.Number => FerruleValue.FromDouble(value.GetDouble()),
            JsonValueKind.Object
                when value.TryGetProperty("$xml_nil", out var nil) && nil.GetBoolean() =>
                FerruleValue.XmlNil,
            JsonValueKind.Object when value.TryGetProperty("$decimal96", out var number) =>
                FerruleValue.FromDecimal(FerruleDecimal96.ParseDecimalText(number.GetString()!)),
            _ => throw new InvalidDataException($"Unexpected catalog scalar: {value}"),
        };
}
