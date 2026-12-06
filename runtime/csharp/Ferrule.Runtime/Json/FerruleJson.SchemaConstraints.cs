using System.Globalization;
using System.Text;
using System.Text.Json;

namespace Ferrule.Runtime;

public static partial class FerruleJson
{
    private static string[] ReadJsonFormats(
        string name,
        JsonElement element,
        JsonScalarDomain scalarDomain,
        bool jsonAny
    )
    {
        if (!element.TryGetProperty("json_formats", out var formatsElement))
        {
            return Array.Empty<string>();
        }
        RequireKind(
            formatsElement,
            JsonValueKind.Array,
            $"schema node '{name}' JSON formats",
            "array"
        );
        var formats = new List<string>();
        var seen = new HashSet<string>(StringComparer.Ordinal);
        var totalBytes = 0;
        foreach (var formatElement in formatsElement.EnumerateArray())
        {
            if (formatElement.ValueKind != JsonValueKind.String)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' JSON formats must contain strings."
                );
            }
            if (formats.Count == MaximumJsonFormats)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' has more than {MaximumJsonFormats} JSON format annotations."
                );
            }

            var format = formatElement.GetString() ?? string.Empty;
            var bytes = Encoding.UTF8.GetByteCount(format);
            if (bytes > MaximumJsonFormatBytes)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' JSON format annotation is {bytes} UTF-8 bytes; maximum is {MaximumJsonFormatBytes}."
                );
            }
            totalBytes = checked(totalBytes + bytes);
            if (totalBytes > MaximumJsonFormatTotalBytes)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' JSON format annotations total {totalBytes} UTF-8 bytes; maximum is {MaximumJsonFormatTotalBytes}."
                );
            }
            if (!seen.Add(format))
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' has duplicate JSON format annotation '{format}'."
                );
            }
            formats.Add(format);
        }
        if (formats.Count != 0 && (!scalarDomain.HasFlag(JsonScalarDomain.String) || jsonAny))
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has JSON format annotations without a declared string domain or on json_any."
            );
        }
        return formats.ToArray();
    }

    private static JsonItemCountRange? ReadItemCountRange(
        string name,
        JsonElement element,
        bool repeating
    )
    {
        if (
            !element.TryGetProperty("item_count_range", out var rangeElement)
            || rangeElement.ValueKind == JsonValueKind.Null
        )
        {
            return null;
        }
        RequireKind(
            rangeElement,
            JsonValueKind.Object,
            $"schema node '{name}' item-count range",
            "object"
        );
        foreach (var property in rangeElement.EnumerateObject())
        {
            if (property.Name is not ("minimum" or "maximum"))
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' item-count range has unknown field '{property.Name}'."
                );
            }
        }
        var minimum = OptionalUInt64(rangeElement, "minimum", false) ?? 0;
        var maximum = OptionalUInt64(rangeElement, "maximum", true);
        if (
            !repeating
            || minimum == 0 && maximum is null
            || maximum is { } upper && minimum > upper
        )
        {
            throw Boundary($"Embedded JSON schema node '{name}' has invalid item-count metadata.");
        }
        return new JsonItemCountRange(minimum, maximum);
    }

    private static JsonStringLengthRange? ReadStringLengthRange(
        string name,
        JsonElement element,
        JsonScalarDomain scalarDomain,
        bool jsonAny,
        FerruleValue? fixedValue
    )
    {
        if (
            !element.TryGetProperty("string_length_range", out var rangeElement)
            || rangeElement.ValueKind == JsonValueKind.Null
        )
        {
            return null;
        }
        RequireKind(
            rangeElement,
            JsonValueKind.Object,
            $"schema node '{name}' string-length range",
            "object"
        );
        var fields = new HashSet<string>(StringComparer.Ordinal);
        foreach (var property in rangeElement.EnumerateObject())
        {
            if (property.Name is not ("minimum" or "maximum") || !fields.Add(property.Name))
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' string-length range has an unknown or duplicate field '{property.Name}'."
                );
            }
        }
        var minimum = OptionalUInt64(rangeElement, "minimum", false) ?? 0;
        var maximum = OptionalUInt64(rangeElement, "maximum", true);
        if (
            !scalarDomain.HasFlag(JsonScalarDomain.String)
            || jsonAny
            || minimum == 0 && maximum is null
            || maximum is { } upper && minimum > upper
        )
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has invalid string-length metadata."
            );
        }

        var range = new JsonStringLengthRange(minimum, maximum);
        if (
            fixedValue is { Kind: FerruleValueKind.String } fixedString
            && !range.Contains(name, fixedString.StringValue)
        )
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has a fixed string outside its string-length range."
            );
        }
        return range;
    }

    private static JsonPatternConstraints? ReadJsonPatterns(
        string name,
        JsonElement element,
        JsonScalarDomain scalarDomain,
        bool jsonAny,
        FerruleValue? fixedValue,
        JsonPatternSchemaContext context
    )
    {
        JsonElement? declaredPatterns = null;
        foreach (var property in element.EnumerateObject())
        {
            if (!string.Equals(property.Name, "json_patterns", StringComparison.Ordinal))
            {
                continue;
            }
            if (declaredPatterns is not null)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' has duplicate JSON pattern metadata."
                );
            }
            declaredPatterns = property.Value;
        }
        if (
            declaredPatterns is not { } patternsElement
            || patternsElement.ValueKind == JsonValueKind.Null
        )
        {
            return null;
        }
        RequireKind(
            patternsElement,
            JsonValueKind.Object,
            $"schema node '{name}' JSON patterns",
            "object"
        );

        var sawAnyOf = false;
        foreach (var property in patternsElement.EnumerateObject())
        {
            if (!string.Equals(property.Name, "any_of", StringComparison.Ordinal) || sawAnyOf)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' JSON patterns have an unknown or duplicate field '{property.Name}'."
                );
            }
            sawAnyOf = true;
        }
        if (!sawAnyOf)
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' JSON patterns are missing field 'any_of'."
            );
        }
        if (!scalarDomain.HasFlag(JsonScalarDomain.String) || jsonAny)
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has JSON patterns without a declared string domain or on json_any."
            );
        }

        var alternativesElement = RequiredProperty(patternsElement, "any_of");
        RequireKind(
            alternativesElement,
            JsonValueKind.Array,
            $"schema node '{name}' JSON pattern alternatives",
            "array"
        );
        var alternatives = new List<JsonPatternAlternative>();
        var canonicalSources = new List<string[]>();
        var distinctSources = new HashSet<string>(StringComparer.Ordinal);
        var sourceBytes = 0;
        var instructions = 0;
        var terms = 0;
        foreach (var alternativeElement in alternativesElement.EnumerateArray())
        {
            if (alternatives.Count == MaximumJsonPatternAlternatives)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' has more than {MaximumJsonPatternAlternatives} JSON pattern alternatives."
                );
            }
            RequireKind(
                alternativeElement,
                JsonValueKind.Array,
                $"schema node '{name}' JSON pattern alternative",
                "array"
            );

            var sources = new List<string>();
            var compiledTerms = new List<FerruleJsonPattern>();
            foreach (var termElement in alternativeElement.EnumerateArray())
            {
                terms = checked(terms + 1);
                if (terms > MaximumJsonPatternTerms)
                {
                    throw Boundary(
                        $"Embedded JSON schema node '{name}' has more than {MaximumJsonPatternTerms} JSON pattern terms."
                    );
                }
                if (termElement.ValueKind != JsonValueKind.String)
                {
                    throw Boundary(
                        $"Embedded JSON schema node '{name}' JSON pattern terms must be strings."
                    );
                }

                var source = termElement.GetString() ?? string.Empty;
                if (sources.Contains(source, StringComparer.Ordinal))
                {
                    throw Boundary(
                        $"Embedded JSON schema node '{name}' has a duplicate JSON pattern term."
                    );
                }

                var compiled = context.GetOrCompile(name, source);
                if (distinctSources.Add(source))
                {
                    sourceBytes = checked(sourceBytes + StrictUtf8.GetByteCount(source));
                    instructions = checked(instructions + compiled.InstructionCount);
                    if (
                        distinctSources.Count > MaximumDistinctJsonPatterns
                        || sourceBytes > MaximumJsonPatternSourceBytes
                        || instructions > MaximumJsonPatternInstructions
                    )
                    {
                        throw Boundary(
                            $"Embedded JSON schema node '{name}' exceeds a local JSON pattern metadata limit."
                        );
                    }
                }
                sources.Add(source);
                compiledTerms.Add(compiled);
            }
            if (sources.Count == 0)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' has an empty JSON pattern alternative."
                );
            }
            if (sources.Count != 1 && sources.Contains(string.Empty, StringComparer.Ordinal))
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' has a noncanonical tautological JSON pattern alternative."
                );
            }
            if (
                canonicalSources.Any(previous =>
                    previous.SequenceEqual(sources, StringComparer.Ordinal)
                )
            )
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' has a duplicate JSON pattern alternative."
                );
            }

            canonicalSources.Add(sources.ToArray());
            alternatives.Add(new JsonPatternAlternative(sources.ToArray(), compiledTerms));
        }
        if (alternatives.Count == 0)
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has empty JSON pattern constraints."
            );
        }
        if (
            canonicalSources.Count != 1
            && canonicalSources.Any(sources => sources.Length == 1 && sources[0].Length == 0)
        )
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has noncanonical tautological JSON pattern constraints."
            );
        }

        var constraints = new JsonPatternConstraints(alternatives);
        if (fixedValue is { Kind: FerruleValueKind.String } fixedString)
        {
            if (!context.FixedMatches(constraints, fixedString.StringValue))
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' has a fixed string outside its JSON pattern constraints."
                );
            }
        }
        return constraints;
    }

    private static JsonNumericRange? ReadNumericRange(
        string name,
        JsonElement element,
        JsonScalarDomain scalarDomain,
        bool jsonAny,
        FerruleValue? fixedValue,
        bool exactFloatMarkers
    )
    {
        if (
            !element.TryGetProperty("numeric_range", out var rangeElement)
            || rangeElement.ValueKind == JsonValueKind.Null
        )
        {
            return null;
        }
        RequireKind(
            rangeElement,
            JsonValueKind.Object,
            $"schema node '{name}' numeric range",
            "object"
        );
        if (
            (
                !IsSingleScalar(scalarDomain)
                && !IsStringIntUnion(scalarDomain)
                && !IsStringFloatUnion(scalarDomain)
            ) || jsonAny
        )
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has a numeric range without one concrete numeric scalar type."
            );
        }

        var kind = RequiredString(rangeElement, "kind");
        var bounds = RequiredProperty(rangeElement, "bounds");
        RequireKind(bounds, JsonValueKind.Object, $"schema node '{name}' numeric bounds", "object");
        JsonNumericRange range = kind switch
        {
            "integer"
                when scalarDomain == JsonScalarDomain.Int64 || IsStringIntUnion(scalarDomain) =>
                ReadIntegerRange(name, bounds),
            "number"
                when scalarDomain == JsonScalarDomain.Double || IsStringFloatUnion(scalarDomain) =>
                ReadNumberRange(name, bounds, exactFloatMarkers),
            "integer" or "number" => throw Boundary(
                $"Embedded JSON schema node '{name}' numeric range does not match its scalar type."
            ),
            _ => throw Boundary(
                $"Embedded JSON schema node '{name}' has unknown numeric range kind '{kind}'."
            ),
        };
        if (fixedValue is { } constrained && !range.Contains(constrained))
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has a fixed value outside its numeric range."
            );
        }
        return range;
    }

    private static JsonIntegerRange ReadIntegerRange(string name, JsonElement bounds)
    {
        var minimum = OptionalInt64(bounds, "minimum");
        var maximum = OptionalInt64(bounds, "maximum");
        if (
            minimum is null && maximum is null
            || minimum is { } lower && maximum is { } upper && lower > upper
        )
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has an empty or unordered integer range."
            );
        }
        return new JsonIntegerRange(minimum, maximum);
    }

    private static JsonNumberRange ReadNumberRange(
        string name,
        JsonElement bounds,
        bool exactFloatMarkers
    )
    {
        var minimum = OptionalNumberBound(name, bounds, "minimum", exactFloatMarkers);
        var maximum = OptionalNumberBound(name, bounds, "maximum", exactFloatMarkers);
        if (minimum is null && maximum is null)
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has an empty number range declaration."
            );
        }
        var first = minimum switch
        {
            { Exclusive: true, Value: double.MaxValue } => double.PositiveInfinity,
            { Exclusive: true } bound => double.BitIncrement(bound.Value),
            { } bound => bound.Value,
            null => -double.MaxValue,
        };
        var last = maximum switch
        {
            { Exclusive: true, Value: -double.MaxValue } => double.NegativeInfinity,
            { Exclusive: true } bound => double.BitDecrement(bound.Value),
            { } bound => bound.Value,
            null => double.MaxValue,
        };
        if (!double.IsFinite(first) || !double.IsFinite(last) || first > last)
        {
            throw Boundary($"Embedded JSON schema node '{name}' has an empty number range.");
        }
        return new JsonNumberRange(minimum, maximum);
    }

    private static JsonNumberBound? OptionalNumberBound(
        string name,
        JsonElement bounds,
        string property,
        bool exactFloatMarkers
    )
    {
        if (!bounds.TryGetProperty(property, out var element))
        {
            return null;
        }
        RequireKind(
            element,
            JsonValueKind.Object,
            $"schema node '{name}' number {property}",
            "object"
        );
        var valueElement = RequiredProperty(element, "value");
        if (!TryReadFiniteMetadataDouble(valueElement, exactFloatMarkers, out var value))
        {
            throw Boundary($"Embedded JSON schema node '{name}' number {property} must be finite.");
        }
        return new JsonNumberBound(value, OptionalBoolean(element, "exclusive"));
    }

    private static JsonScalarDomain ReadScalarDomain(string nodeName, JsonElement kindElement)
    {
        var typeElements = RequiredProperty(kindElement, "types");
        RequireKind(
            typeElements,
            JsonValueKind.Array,
            $"schema node '{nodeName}' scalar union types",
            "array"
        );
        var domain = JsonScalarDomain.None;
        var previousOrder = -1;
        var count = 0;
        foreach (var typeElement in typeElements.EnumerateArray())
        {
            if (typeElement.ValueKind != JsonValueKind.String)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{nodeName}' scalar union types must contain strings."
                );
            }

            var typeName = typeElement.GetString() ?? string.Empty;
            var scalar = ScalarDomain(nodeName, typeName);
            var order = ScalarOrder(scalar);
            if (domain.HasFlag(scalar))
            {
                throw Boundary(
                    $"Embedded JSON schema node '{nodeName}' scalar union contains duplicate type '{typeName}'."
                );
            }
            if (order <= previousOrder)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{nodeName}' scalar union types are not in canonical order."
                );
            }

            domain |= scalar;
            previousOrder = order;
            count = checked(count + 1);
        }

        if (count < 2)
        {
            throw Boundary(
                $"Embedded JSON schema node '{nodeName}' scalar union must contain at least two distinct types."
            );
        }

        return domain;
    }

    private static JsonScalarDomain ScalarDomain(string nodeName, string typeName) =>
        typeName switch
        {
            "string" => JsonScalarDomain.String,
            "int" => JsonScalarDomain.Int64,
            "float" => JsonScalarDomain.Double,
            "bool" => JsonScalarDomain.Bool,
            _ => throw Boundary(
                $"Embedded JSON schema node '{nodeName}' has unknown scalar type '{typeName}'."
            ),
        };

    private static int ScalarOrder(JsonScalarDomain scalar) =>
        scalar switch
        {
            JsonScalarDomain.String => 0,
            JsonScalarDomain.Int64 => 1,
            JsonScalarDomain.Double => 2,
            JsonScalarDomain.Bool => 3,
            _ => throw Boundary("Embedded JSON schema scalar domain is invalid."),
        };

    private static JsonAlternative ReadAlternative(JsonElement element, bool exactFloatMarkers)
    {
        RequireKind(element, JsonValueKind.Object, "schema alternative", "object");
        var name = element.TryGetProperty("name", out _)
            ? RequiredString(element, "name")
            : string.Empty;
        var members = RequiredStrings(element, "members");
        var required = element.TryGetProperty("required", out _)
            ? RequiredStrings(element, "required")
            : Array.Empty<string>();
        var constraints = new List<JsonConstraint>();
        if (element.TryGetProperty("constraints", out var constraintElements))
        {
            RequireKind(constraintElements, JsonValueKind.Array, "schema constraints", "array");
            foreach (var constraint in constraintElements.EnumerateArray())
            {
                var member = RequiredString(constraint, "member");
                var value = RequiredProperty(constraint, "value");
                var type = RequiredString(value, "type");
                var expected = value.TryGetProperty("value", out var expectedValue)
                    ? expectedValue.Clone()
                    : default;
                double? expectedFloat = null;
                if (
                    type == "float"
                    && TryReadFiniteMetadataDouble(expected, exactFloatMarkers, out var number)
                )
                {
                    expectedFloat = number;
                }
                var validExpected = type switch
                {
                    "string" => HasValidJsonStringScalar(expected),
                    "int" => TryGetSerdeInt64(expected, out _),
                    "float" => expectedFloat.HasValue,
                    "bool" => expected.ValueKind is JsonValueKind.True or JsonValueKind.False,
                    "json_null" => expected.ValueKind
                        is JsonValueKind.Undefined
                            or JsonValueKind.Null,
                    _ => false,
                };
                if (!validExpected)
                {
                    throw Boundary(
                        $"Embedded JSON alternative has an invalid '{type}' constraint value."
                    );
                }
                constraints.Add(new JsonConstraint(member, type, expected, expectedFloat));
            }
        }

        return new JsonAlternative(name, members, required, constraints);
    }

    private static bool HasValidJsonStringScalar(JsonElement element)
    {
        if (
            element.ValueKind != JsonValueKind.String
            || !FerruleUnicode.IsWellFormed(element.GetString() ?? string.Empty)
        )
        {
            return false;
        }

        // JsonDocument can replace an escaped lone surrogate while decoding a
        // string. Rust rejects that schema text, so inspect the original JSON
        // escape sequence before accepting a discriminator.
        var source = element.GetRawText();
        for (var index = 1; index < source.Length - 1; )
        {
            if (source[index] != '\\')
            {
                index++;
                continue;
            }
            if (source[index + 1] != 'u')
            {
                index += 2;
                continue;
            }
            if (
                !ushort.TryParse(
                    source.AsSpan(index + 2, 4),
                    NumberStyles.HexNumber,
                    CultureInfo.InvariantCulture,
                    out var first
                )
            )
            {
                return false;
            }
            index += 6;
            if (char.IsLowSurrogate((char)first))
            {
                return false;
            }
            if (!char.IsHighSurrogate((char)first))
            {
                continue;
            }
            if (
                index + 6 > source.Length - 1
                || source[index] != '\\'
                || source[index + 1] != 'u'
                || !ushort.TryParse(
                    source.AsSpan(index + 2, 4),
                    NumberStyles.HexNumber,
                    CultureInfo.InvariantCulture,
                    out var second
                )
                || !char.IsLowSurrogate((char)second)
            )
            {
                return false;
            }
            index += 6;
        }
        return true;
    }
}
