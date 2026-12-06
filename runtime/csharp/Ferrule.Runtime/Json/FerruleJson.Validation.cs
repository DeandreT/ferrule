using System.Globalization;
using System.Numerics;
using System.Text;
using System.Text.Json;

namespace Ferrule.Runtime;

public static partial class FerruleJson
{
    private static void ValidateRequired(
        JsonSchemaNode schema,
        IReadOnlyList<JsonProperty> properties
    )
    {
        foreach (var required in schema.Required)
        {
            if (
                !properties.Any(property =>
                    string.Equals(property.Name, required, StringComparison.Ordinal)
                )
            )
            {
                throw Boundary($"JSON object '{schema.Name}' requires property '{required}'.");
            }
        }
    }

    private static void ValidateOutputRequired(JsonSchemaNode schema, FerruleGroup group)
    {
        var requiredFields = schema.Required;
        for (var index = 0; index < requiredFields.Count; index++)
        {
            var required = requiredFields[index];
            var child = schema.Child(required) ?? schema.Dynamic;
            if (
                child is null
                || !group.TryGetField(required, out var value)
                || BoundaryAbsence(child, value)
            )
            {
                throw Boundary($"JSON object '{schema.Name}' requires property '{required}'.");
            }
        }
    }

    private static void ValidateAlternatives(
        JsonSchemaNode schema,
        IReadOnlyList<JsonProperty> properties,
        NodeBudget budget
    )
    {
        if (schema.Alternatives.Count == 0)
        {
            return;
        }

        var matches = schema
            .Alternatives.Where(alternative =>
                alternative.Required.All(required =>
                {
                    var property = properties.FirstOrDefault(candidate =>
                        string.Equals(candidate.Name, required, StringComparison.Ordinal)
                    );
                    return property is not null
                        && (
                            property.Value.ValueKind != JsonValueKind.Null
                            || schema.Child(required)?.NullLayers.Value == true
                        );
                })
                && properties.All(property =>
                    alternative.Members.Contains(property.Name, StringComparer.Ordinal)
                )
                && alternative.Constraints.All(constraint =>
                {
                    var property = properties.FirstOrDefault(candidate =>
                        string.Equals(candidate.Name, constraint.Member, StringComparison.Ordinal)
                    );
                    return property is null
                        || ConstraintMatches(
                            constraint,
                            property.Value,
                            budget.OutputNormalizedNumbers
                        );
                })
            )
            .ToArray();
        if (matches.Length == 0)
        {
            throw Boundary($"JSON object '{schema.Name}' matches no declared schema alternative.");
        }

        if (
            matches.Length > 1
            && !schema.InclusiveAlternatives
            && (!schema.XmlTypeAlternatives || !HasUniqueNarrowestXmlType(matches))
        )
        {
            throw Boundary(
                $"JSON object '{schema.Name}' matches more than one declared schema alternative."
            );
        }
    }

    private static void ValidateOutputAlternatives(JsonSchemaNode schema, FerruleGroup group)
    {
        if (schema.Alternatives.Count == 0)
        {
            return;
        }

        var fields = new List<OutputProperty>();
        foreach (var child in schema.Children)
        {
            if (group.TryGetField(child.Name, out var value) && !BoundaryAbsence(child, value))
            {
                fields.Add(new OutputProperty(child, value));
            }
        }

        var matches = schema
            .Alternatives.Where(alternative =>
                alternative.Required.All(required =>
                    fields.Any(field =>
                        string.Equals(field.Schema.Name, required, StringComparison.Ordinal)
                        && (!IsExplicitJsonNull(field.Value) || field.Schema.NullLayers.Value)
                    )
                )
                && fields.All(field =>
                    alternative.Members.Contains(field.Schema.Name, StringComparer.Ordinal)
                )
                && alternative.Constraints.All(constraint =>
                {
                    var field = fields.FirstOrDefault(candidate =>
                        string.Equals(
                            candidate.Schema.Name,
                            constraint.Member,
                            StringComparison.Ordinal
                        )
                    );
                    return field is null
                        || OutputConstraintMatches(constraint, field.Schema, field.Value);
                })
            )
            .ToArray();
        if (matches.Length == 0)
        {
            throw Boundary($"JSON object '{schema.Name}' matches no declared schema alternative.");
        }

        if (
            matches.Length > 1
            && !schema.InclusiveAlternatives
            && (!schema.XmlTypeAlternatives || !HasUniqueNarrowestXmlType(matches))
        )
        {
            throw Boundary(
                $"JSON object '{schema.Name}' matches more than one declared schema alternative."
            );
        }
    }

    private static bool HasUniqueNarrowestXmlType(IReadOnlyList<JsonAlternative> matches)
    {
        for (var candidateIndex = 0; candidateIndex < matches.Count; candidateIndex++)
        {
            var members = matches[candidateIndex].Members;
            var narrowest = true;
            for (var otherIndex = 0; otherIndex < matches.Count; otherIndex++)
            {
                if (candidateIndex == otherIndex)
                {
                    continue;
                }
                var otherMembers = matches[otherIndex].Members;
                if (
                    members.Count >= otherMembers.Count
                    || members.Any(member => !otherMembers.Contains(member, StringComparer.Ordinal))
                )
                {
                    narrowest = false;
                    break;
                }
            }
            if (narrowest)
            {
                return true;
            }
        }
        return false;
    }

    private static bool OutputConstraintMatches(
        JsonConstraint constraint,
        JsonSchemaNode schema,
        FerruleInstance instance
    )
    {
        if (!schema.Repeating && instance is FerruleMappedSequence { Items.Count: 1 } mapped)
        {
            instance = mapped.Items[0];
        }
        if (instance is not FerruleScalar scalar)
        {
            return false;
        }

        var value = scalar.Value;
        if (constraint.Type == "json_null")
        {
            return value.Kind == FerruleValueKind.JsonNull
                && (schema.NullLayers.Value || schema.NullLayers.Whole);
        }

        if (!schema.IsScalar)
        {
            return false;
        }

        if (schema.IsScalarUnion)
        {
            try
            {
                return TaggedConstraintMatches(constraint, NormalizeScalarUnion(schema, value));
            }
            catch (FerruleRuntimeException)
            {
                return false;
            }
        }

        var domain = schema.ScalarDomain;
        return constraint.Type switch
        {
            "string" when domain.HasFlag(JsonScalarDomain.String) => TryOutputString(
                value,
                out var actualString
            )
                && string.Equals(
                    actualString,
                    constraint.Expected.GetString(),
                    StringComparison.Ordinal
                ),
            "int" when domain.HasFlag(JsonScalarDomain.Int64) => TryOutputInt64(
                value,
                out var actualInteger
            )
                && TryGetSerdeInt64(constraint.Expected, out var expectedInteger)
                && actualInteger == expectedInteger,
            "float" when domain.HasFlag(JsonScalarDomain.Double) => TryOutputDouble(
                value,
                out var actualNumber
            )
                && constraint.ExpectedFloat is { } expectedNumber
                && actualNumber == expectedNumber,
            "bool" when domain.HasFlag(JsonScalarDomain.Bool) => TryOutputBoolean(
                value,
                out var actualBoolean
            )
                && constraint.Expected.ValueKind is JsonValueKind.True or JsonValueKind.False
                && actualBoolean == constraint.Expected.GetBoolean(),
            _ => false,
        };
    }

    private static bool TaggedConstraintMatches(JsonConstraint constraint, FerruleValue value) =>
        (constraint.Type, value.Kind) switch
        {
            ("string", FerruleValueKind.String) => string.Equals(
                value.StringValue,
                constraint.Expected.GetString(),
                StringComparison.Ordinal
            ),
            ("int", FerruleValueKind.Int64) => TryGetSerdeInt64(
                constraint.Expected,
                out var expectedInteger
            )
                && value.Int64Value == expectedInteger,
            ("float", FerruleValueKind.Double) => constraint.ExpectedFloat is { } expectedNumber
                && value.DoubleValue == expectedNumber,
            ("bool", FerruleValueKind.Bool) => constraint.Expected.ValueKind
                is JsonValueKind.True
                    or JsonValueKind.False
                && value.BooleanValue == constraint.Expected.GetBoolean(),
            _ => false,
        };

    private static bool TryOutputString(FerruleValue value, out string output)
    {
        output = value.Kind switch
        {
            FerruleValueKind.String => value.StringValue,
            FerruleValueKind.Bool => value.BooleanValue ? "true" : "false",
            FerruleValueKind.Int64 => value.Int64Value.ToString(CultureInfo.InvariantCulture),
            FerruleValueKind.Double when double.IsFinite(value.DoubleValue) =>
                FerruleValueMaps.RustFloatText(value.DoubleValue),
            _ => string.Empty,
        };
        return value.Kind
                is FerruleValueKind.String
                    or FerruleValueKind.Bool
                    or FerruleValueKind.Int64
            || value.Kind == FerruleValueKind.Double && double.IsFinite(value.DoubleValue);
    }

    private static bool TryOutputInt64(FerruleValue value, out long output)
    {
        if (value.Kind == FerruleValueKind.Int64)
        {
            output = value.Int64Value;
            return true;
        }

        output = 0;
        return value.Kind == FerruleValueKind.String
            && TryExactDecimalInt64(value.StringValue.AsSpan(), out output);
    }

    // Match the XML writer's exact decimal-string output conversion without
    // passing through double or decimal, either of which can lose i64 precision.
    private static bool TryExactDecimalInt64(ReadOnlySpan<char> source, out long output)
    {
        output = 0;
        var text = source.Trim();
        if (
            long.TryParse(
                text,
                NumberStyles.AllowLeadingSign,
                CultureInfo.InvariantCulture,
                out output
            )
        )
        {
            return true;
        }
        if (text.IsEmpty)
        {
            return false;
        }

        var negative = text[0] == '-';
        var unsigned = text[0] is '-' or '+' ? text[1..] : text;
        var exponentMarker = -1;
        for (var index = 0; index < unsigned.Length; index++)
        {
            if (unsigned[index] is 'e' or 'E')
            {
                if (exponentMarker >= 0)
                {
                    return false;
                }
                exponentMarker = index;
            }
        }
        var mantissa = exponentMarker >= 0 ? unsigned[..exponentMarker] : unsigned;
        var exponent = 0L;
        if (
            exponentMarker >= 0
            && !long.TryParse(
                unsigned[(exponentMarker + 1)..],
                NumberStyles.AllowLeadingSign,
                CultureInfo.InvariantCulture,
                out exponent
            )
        )
        {
            return false;
        }

        var dot = -1;
        for (var index = 0; index < mantissa.Length; index++)
        {
            if (mantissa[index] == '.')
            {
                if (dot >= 0)
                {
                    return false;
                }
                dot = index;
            }
        }
        var whole = dot >= 0 ? mantissa[..dot] : mantissa;
        var fraction = dot >= 0 ? mantissa[(dot + 1)..] : ReadOnlySpan<char>.Empty;
        var totalDigits = whole.Length + fraction.Length;
        if (totalDigits == 0)
        {
            return false;
        }
        var firstNonzero = -1;
        for (var index = 0; index < totalDigits; index++)
        {
            var digit = DecimalDigitAt(whole, fraction, index);
            if (digit is < '0' or > '9')
            {
                return false;
            }
            if (firstNonzero < 0 && digit != '0')
            {
                firstNonzero = index;
            }
        }
        if (firstNonzero < 0)
        {
            return true;
        }

        long scale;
        try
        {
            scale = checked((long)fraction.Length - exponent);
        }
        catch (OverflowException)
        {
            return false;
        }
        var significantDigits = totalDigits - firstNonzero;
        var keptDigits = significantDigits;
        var appendedZeros = 0;
        if (scale > 0)
        {
            if (scale > significantDigits)
            {
                return false;
            }
            for (var index = totalDigits - (int)scale; index < totalDigits; index++)
            {
                if (DecimalDigitAt(whole, fraction, index) != '0')
                {
                    return false;
                }
            }
            keptDigits -= (int)scale;
        }
        else if (scale < 0)
        {
            if (scale < -19)
            {
                return false;
            }
            appendedZeros = (int)-scale;
        }
        if (keptDigits + appendedZeros > 19)
        {
            return false;
        }

        var limit = negative ? (ulong)long.MaxValue + 1UL : (ulong)long.MaxValue;
        var magnitude = 0UL;
        for (var index = firstNonzero; index < firstNonzero + keptDigits; index++)
        {
            var digit = (ulong)(DecimalDigitAt(whole, fraction, index) - '0');
            if (magnitude > (limit - digit) / 10UL)
            {
                return false;
            }
            magnitude = magnitude * 10UL + digit;
        }
        for (var index = 0; index < appendedZeros; index++)
        {
            if (magnitude > limit / 10UL)
            {
                return false;
            }
            magnitude *= 10UL;
        }
        output = negative
            ? magnitude == (ulong)long.MaxValue + 1UL
                ? long.MinValue
                : -(long)magnitude
            : (long)magnitude;
        return true;
    }

    private static char DecimalDigitAt(
        ReadOnlySpan<char> whole,
        ReadOnlySpan<char> fraction,
        int index
    ) => index < whole.Length ? whole[index] : fraction[index - whole.Length];

    private static bool TryOutputDouble(FerruleValue value, out double output)
    {
        if (value.Kind == FerruleValueKind.Int64 && TryExactDouble(value.Int64Value, out output))
        {
            return true;
        }
        if (value.Kind == FerruleValueKind.Double && double.IsFinite(value.DoubleValue))
        {
            output = value.DoubleValue;
            return true;
        }

        output = 0;
        return value.Kind == FerruleValueKind.String
            && double.TryParse(
                value.StringValue.Trim(),
                NumberStyles.Float,
                CultureInfo.InvariantCulture,
                out output
            )
            && double.IsFinite(output);
    }

    private static bool TryReadExactDouble(
        JsonElement value,
        bool outputNormalizedNumbers,
        out double output
    )
    {
        output = 0;
        if (value.ValueKind != JsonValueKind.Number)
        {
            return false;
        }
        if (TryGetSerdeInt64(value, out var integer))
        {
            return TryExactDouble(integer, out output);
        }
        if (TryGetSerdeUInt64(value, out var unsignedInteger))
        {
            return TryExactDouble(unsignedInteger, out output);
        }

        if (outputNormalizedNumbers)
        {
            return value.TryGetDouble(out output) && double.IsFinite(output);
        }

        if (
            !TryParseSerdeNumber(value.GetRawText(), out var parsed)
            || parsed.Kind != SerdeNumberKind.Float
        )
        {
            return false;
        }
        output = parsed.FloatValue;
        return true;
    }

    // Embedded f64 metadata follows Rust's typed scalar deserializer, which
    // rounds integer tokens. Runtime integer-to-number adaptation remains exact.
    private static bool TryReadFiniteMetadataDouble(JsonElement value, out double output)
    {
        output = 0;
        if (
            value.ValueKind != JsonValueKind.Number
            || !TryParseSerdeNumber(value.GetRawText(), out var parsed)
        )
        {
            return false;
        }
        output = parsed.AsDouble();
        return double.IsFinite(output);
    }

    private static bool TryReadFiniteMetadataDouble(
        JsonElement value,
        bool exactFloatMarkers,
        out double output
    ) =>
        exactFloatMarkers
            ? FerruleEmbeddedSchema.TryReadFloat(value, out output)
            : TryReadFiniteMetadataDouble(value, out output);

    private static bool TryExactDouble(long value, out double output)
    {
        output = value;
        return output >= (double)long.MinValue
            && output < -(double)long.MinValue
            && (long)output == value;
    }

    private static bool TryExactDouble(ulong value, out double output)
    {
        output = value;
        return output < 18446744073709551616.0 && (ulong)output == value;
    }

    private static bool TryOutputBoolean(FerruleValue value, out bool output)
    {
        if (value.Kind == FerruleValueKind.Bool)
        {
            output = value.BooleanValue;
            return true;
        }
        if (
            value.Kind == FerruleValueKind.String
            && string.Equals(value.StringValue.Trim(), "true", StringComparison.Ordinal)
        )
        {
            output = true;
            return true;
        }
        if (
            value.Kind == FerruleValueKind.String
            && string.Equals(value.StringValue.Trim(), "false", StringComparison.Ordinal)
        )
        {
            output = false;
            return true;
        }

        output = false;
        return false;
    }

    private static bool IsExplicitJsonNull(FerruleInstance instance) =>
        instance
            is FerruleScalar { Value.Kind: FerruleValueKind.JsonNull }
                or FerruleMappedSequence
                {
                    Items: [FerruleScalar { Value.Kind: FerruleValueKind.JsonNull }],
                };

    private static bool ConstraintMatches(
        JsonConstraint constraint,
        JsonElement value,
        bool outputNormalizedNumbers
    ) =>
        constraint.Type switch
        {
            "string" => value.ValueKind == JsonValueKind.String
                && string.Equals(
                    constraint.Expected.GetString(),
                    value.GetString(),
                    StringComparison.Ordinal
                ),
            "int" => value.ValueKind == JsonValueKind.Number
                && TryGetSerdeInt64(value, out var actualInteger)
                && TryGetSerdeInt64(constraint.Expected, out var expectedInteger)
                && actualInteger == expectedInteger,
            "float" => value.ValueKind == JsonValueKind.Number
                && TryReadExactDouble(value, outputNormalizedNumbers, out var actualNumber)
                && constraint.ExpectedFloat is { } expectedNumber
                && actualNumber == expectedNumber,
            "bool" => value.ValueKind is JsonValueKind.True or JsonValueKind.False
                && constraint.Expected.ValueKind is JsonValueKind.True or JsonValueKind.False
                && value.GetBoolean() == constraint.Expected.GetBoolean(),
            "json_null" => value.ValueKind == JsonValueKind.Null,
            _ => false,
        };

    private static void RequireKind(
        JsonElement element,
        JsonValueKind expected,
        string name,
        string expectedName
    )
    {
        if (element.ValueKind != expected)
        {
            throw Shape(name, expectedName, element.ValueKind.ToString());
        }
    }

    private static void RequireUtf8Limit(string value, int maximum, string label)
    {
        int bytes;
        try
        {
            bytes = StrictUtf8.GetByteCount(value);
        }
        catch (EncoderFallbackException error)
        {
            throw Boundary($"{label} contains an unpaired UTF-16 surrogate.", error);
        }
        if (bytes > maximum)
        {
            throw Boundary($"{label} is {bytes} bytes; maximum is {maximum}.");
        }
    }

    // JsonDocument defers decoding strings and permits numbers outside the
    // finite double range. Validate the complete syntax tree before projecting
    // fields or collapsing duplicates, matching the Rust JSON value boundary.
    private static void ValidateJsonScalars(JsonElement element)
    {
        try
        {
            switch (element.ValueKind)
            {
                case JsonValueKind.String:
                    _ = element.GetString();
                    break;
                case JsonValueKind.Number:
                    if (!TryParseSerdeNumber(element.GetRawText(), out _))
                    {
                        throw new JsonException("JSON number is outside the finite number range.");
                    }
                    break;
                case JsonValueKind.Array:
                    foreach (var item in element.EnumerateArray())
                    {
                        ValidateJsonScalars(item);
                    }
                    break;
                case JsonValueKind.Object:
                    foreach (var property in element.EnumerateObject())
                    {
                        _ = property.Name;
                        ValidateJsonScalars(property.Value);
                    }
                    break;
            }
        }
        catch (Exception error)
            when (error is InvalidOperationException or FormatException or OverflowException)
        {
            throw new JsonException("JSON scalar is invalid.", error);
        }
    }

    private static void ValidateUtf8JsonScalars(ReadOnlySpan<byte> utf8)
    {
        try
        {
            var reader = new Utf8JsonReader(
                utf8,
                new JsonReaderOptions
                {
                    MaxDepth = MaximumParsedDepth,
                    CommentHandling = JsonCommentHandling.Disallow,
                    AllowTrailingCommas = false,
                }
            );
            while (reader.Read())
            {
                switch (reader.TokenType)
                {
                    case JsonTokenType.String:
                    case JsonTokenType.PropertyName:
                        if (reader.HasValueSequence || reader.ValueSpan.IndexOf((byte)'\\') >= 0)
                        {
                            _ = reader.GetString();
                        }
                        break;
                    case JsonTokenType.Number:
                        if (!TryParseSerdeNumberUtf8(reader.ValueSpan, out _))
                        {
                            throw new JsonException(
                                "JSON number is outside the finite number range."
                            );
                        }
                        break;
                }
            }
        }
        catch (Exception error)
            when (error is InvalidOperationException or FormatException or OverflowException)
        {
            throw new JsonException("JSON scalar is invalid.", error);
        }
    }

    private static void ValidateInputJsonScalarsUtf8(
        JsonSchemaNode schema,
        JsonElement element,
        ReadOnlySpan<byte> utf8
    )
    {
        var hasUniqueItems = ContainsJsonUniqueItems(schema);
        var checkedUniqueItems = hasUniqueItems && ContainsJsonTuple(schema);
        if (checkedUniqueItems)
        {
            ValidateInputRawUniqueItems(schema, element);
        }
        try
        {
            ValidateUtf8JsonScalars(utf8);
        }
        catch (JsonException)
        {
            if (hasUniqueItems && !checkedUniqueItems)
            {
                ValidateInputRawUniqueItems(schema, element);
            }
            throw;
        }
    }

    private static void ValidateInputJsonScalars(JsonSchemaNode schema, JsonElement element)
    {
        // Native tuple reads validate raw uniqueItems before any positional
        // conversion. Keep that precedence, including the unwrapped error,
        // rather than letting an earlier tuple field fail first.
        var hasUniqueItems = ContainsJsonUniqueItems(schema);
        var checkedUniqueItems = hasUniqueItems && ContainsJsonTuple(schema);
        if (checkedUniqueItems)
        {
            ValidateInputRawUniqueItems(schema, element);
        }
        try
        {
            ValidateJsonScalars(element);
        }
        catch (JsonException)
        {
            // Rust checks exact raw uniqueItems before decoding JSON numbers.
            // Preserve that error precedence without repeating uniqueness work
            // for valid documents or consuming additional pattern-match work.
            if (hasUniqueItems && !checkedUniqueItems)
            {
                ValidateInputRawUniqueItems(schema, element);
            }
            throw;
        }
    }

    private static void ValidateInputRawUniqueItems(JsonSchemaNode schema, JsonElement element)
    {
        var budget = new NodeBudget();
        if (
            !schema.Repeating
            && !schema.IsScalar
            && !schema.JsonAny
            && schema.JsonTuple is null
            && element.ValueKind == JsonValueKind.Array
        )
        {
            foreach (var row in element.EnumerateArray())
            {
                ValidateRawUniqueSingle(schema, row, budget, 1);
            }
        }
        else
        {
            ValidateRawUniqueNode(schema, element, budget, 0);
        }
    }

    private static void ValidateRawUniqueNode(
        JsonSchemaNode schema,
        JsonElement element,
        NodeBudget budget,
        int depth
    )
    {
        budget.Visit(depth);
        if (schema.NullLayers.Whole && element.ValueKind == JsonValueKind.Null)
        {
            return;
        }
        if (schema.Repeating && element.ValueKind == JsonValueKind.Array)
        {
            ValidateUniqueInputItems(schema, element, budget);
            foreach (var item in element.EnumerateArray())
            {
                ValidateRawUniqueSingle(schema, item, budget, depth + 1);
            }
        }
        else if (!schema.Repeating)
        {
            ValidateRawUniqueSingle(schema, element, budget, depth);
        }
    }

    private static void ValidateRawUniqueSingle(
        JsonSchemaNode schema,
        JsonElement element,
        NodeBudget budget,
        int depth
    )
    {
        if (schema.RecursiveReference is not null)
        {
            var resolved = schema.ResolvedRecursiveSchema
                ?? throw Boundary(
                    $"Embedded JSON recursive reference '{schema.Name}' has no group anchor."
                );
            budget.EnterRecursiveReference();
            try
            {
                ValidateRawUniqueSingle(resolved, element, budget, depth);
            }
            finally
            {
                budget.ExitRecursiveReference();
            }
            return;
        }
        if (schema.JsonArrayWrapper)
        {
            ValidateRawUniqueNode(schema.Children[0], element, budget, depth + 1);
            return;
        }
        if (schema.JsonTuple is not null)
        {
            if (element.ValueKind == JsonValueKind.Array)
            {
                var position = 0;
                foreach (var item in element.EnumerateArray())
                {
                    position++;
                    var itemSchema =
                        position <= schema.TupleMembers.Count
                            ? schema.TupleMembers[position - 1]
                            : schema.TupleRest;
                    if (itemSchema is not null)
                    {
                        ValidateRawUniqueSingle(itemSchema, item, budget, depth + 1);
                    }
                }
            }
            return;
        }
        if (schema.JsonAny || schema.IsScalar || element.ValueKind != JsonValueKind.Object)
        {
            return;
        }
        foreach (var child in schema.Children)
        {
            if (element.TryGetProperty(child.Name, out var value))
            {
                ValidateRawUniqueNode(child, value, budget, depth + 1);
            }
        }
        if (schema.Dynamic is { } dynamic)
        {
            foreach (
                var property in OrderedProperties(element)
                    .OrderBy(property => property.Name, Comparer<string>.Create(CompareUtf8Ordinal))
            )
            {
                if (schema.Child(property.Name) is null)
                {
                    ValidateRawUniqueNode(dynamic, property.Value, budget, depth + 1);
                }
            }
        }
    }
}
