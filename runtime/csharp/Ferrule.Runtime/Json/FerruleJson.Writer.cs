using System.Globalization;
using System.Text;
using System.Text.Json;

namespace Ferrule.Runtime;

public static partial class FerruleJson
{
    private static void WriteNode(
        CanonicalJsonWriter writer,
        JsonSchemaNode schema,
        FerruleInstance instance,
        NodeBudget budget,
        int depth
    )
    {
        budget.Visit(depth);
        if (
            schema.NullLayers.Whole
            && instance is FerruleScalar { Value.Kind: FerruleValueKind.JsonNull }
        )
        {
            writer.WriteNullValue();
            return;
        }

        if (schema.Repeating)
        {
            var items = instance switch
            {
                FerruleRepeated repeated => repeated.Items,
                FerruleMappedSequence mappedArray => mappedArray.Items,
                _ => throw Shape(schema.Name, "array", InstanceKind(instance)),
            };
            ValidateItemCount(schema, items.Count);

            writer.WriteStartArray();
            if (schema.JsonUniqueItems || schema.JsonContains.Count != 0)
            {
                WriteConstrainedOutputItems(writer, schema, items, budget, depth + 1);
            }
            else
            {
                for (var index = 0; index < items.Count; index++)
                {
                    WriteSingleNode(writer, schema, items[index], budget, depth + 1);
                }
            }

            writer.WriteEndArray();
            return;
        }

        WriteSingleNode(writer, schema, instance, budget, depth);
    }

    private static void ValidateItemCount(JsonSchemaNode schema, int count)
    {
        if (schema.ItemCountRange is { } range && !range.Contains(count))
        {
            throw Boundary(
                $"JSON array '{schema.Name}' has {count} items outside its declared item-count range."
            );
        }
    }

    private static void WriteSingleNode(
        CanonicalJsonWriter writer,
        JsonSchemaNode schema,
        FerruleInstance instance,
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
                WriteSingleNode(writer, resolved, instance, budget, depth);
            }
            finally
            {
                budget.ExitRecursiveReference();
            }
            return;
        }
        if (instance is FerruleMappedSequence mapped)
        {
            if (mapped.Items.Count != 1)
            {
                throw Shape(schema.Name, "one mapped item", "mapped sequence");
            }

            instance = mapped.Items[0];
        }

        if (schema.JsonArrayWrapper)
        {
            var child = schema.Children[0];
            if (
                instance is not FerruleGroup wrapperGroup
                || wrapperGroup.Fields.Count != 1
                || !wrapperGroup.TryGetField(child.Name, out var wrapperValue)
            )
                throw Shape(
                    schema.Name,
                    "array item group with one `item` field",
                    InstanceKind(instance)
                );
            WriteNode(writer, child, wrapperValue, budget, depth + 1);
            return;
        }
        if (schema.JsonAny)
        {
            WriteAny(writer, schema, instance);
            return;
        }

        if (
            schema.NullLayers.Single
            && instance is FerruleScalar { Value.Kind: FerruleValueKind.JsonNull }
        )
        {
            writer.WriteNullValue();
            return;
        }

        if (schema.JsonTuple is { } tuple)
        {
            WriteTuple(writer, schema, tuple, instance, budget, depth);
            return;
        }

        if (schema.IsScalar)
        {
            if (instance is not FerruleScalar value)
            {
                throw Shape(schema.Name, ScalarName(schema.ScalarDomain), InstanceKind(instance));
            }

            if (schema.IsScalarUnion)
            {
                WriteScalarUnion(writer, schema, value.Value, budget);
            }
            else
            {
                WriteScalar(writer, schema, SingleScalar(schema.ScalarDomain), value.Value, budget);
            }
            return;
        }

        if (instance is not FerruleGroup group)
        {
            throw Shape(schema.Name, "object", InstanceKind(instance));
        }

        if (schema.Dynamic is null && schema.DuplicateChildren)
        {
            WriteDuplicateDeclarationObject(writer, schema, group, budget, depth);
            return;
        }

        ValidateOutputRequired(schema, group);
        ValidateOutputPropertyNames(schema, group, budget);
        ValidateOutputPatternProperties(schema, group, budget);
        ValidateOutputPropertyDependencies(schema, group);
        ValidateOutputAlternatives(schema, group);
        ValidateOutputPropertyCount(schema, group);
        if (schema.DependentSchemas.Count != 0)
        {
            WriteDependentObject(writer, schema, group, budget, depth);
            return;
        }
        WriteObject(writer, schema, group, budget, depth);
    }

    private static void WriteObject(
        CanonicalJsonWriter writer,
        JsonSchemaNode schema,
        FerruleGroup group,
        NodeBudget budget,
        int depth
    )
    {
        writer.WriteStartObject();
        if (schema.Dynamic is { } dynamic)
        {
            var written = new HashSet<string>(StringComparer.Ordinal);
            foreach (var field in group.Fields)
            {
                if (written.Contains(field.Name))
                {
                    throw Boundary(
                        $"JSON object '{schema.Name}' has duplicate property '{field.Name}'."
                    );
                }
                var child = schema.Child(field.Name) ?? dynamic;
                if (BoundaryAbsence(child, field.Value))
                {
                    continue;
                }

                written.Add(field.Name);
                writer.WritePropertyName(field.Name);
                WriteNode(writer, child, field.Value, budget, depth + 1);
            }
        }
        else
        {
            var children = schema.Children;
            for (var index = 0; index < children.Count; index++)
            {
                var child = children[index];
                if (!group.TryGetField(child.Name, out var value) || BoundaryAbsence(child, value))
                {
                    continue;
                }

                writer.WritePropertyName(child.Name);
                WriteNode(writer, child, value, budget, depth + 1);
            }
        }

        writer.WriteEndObject();
    }

    // Preserve every declaration's validation and work, then project the last
    // assignment while retaining the first property position, as a native JSON map does.
    private static void WriteDuplicateDeclarationObject(
        CanonicalJsonWriter writer,
        JsonSchemaNode schema,
        FerruleGroup group,
        NodeBudget budget,
        int depth
    )
    {
        var names = new List<string>();
        var last = new Dictionary<string, int>(StringComparer.Ordinal);
        for (var index = 0; index < schema.Children.Count; index++)
        {
            var child = schema.Children[index];
            if (!group.TryGetField(child.Name, out var value) || BoundaryAbsence(child, value))
            {
                continue;
            }
            if (last.TryAdd(child.Name, index))
            {
                names.Add(child.Name);
            }
            else
            {
                last[child.Name] = index;
            }
        }

        var values = new Dictionary<string, ReadOnlyMemory<byte>>(StringComparer.Ordinal);
        long retainedBytes = 0;
        for (var index = 0; index < schema.Children.Count; index++)
        {
            var child = schema.Children[index];
            if (!group.TryGetField(child.Name, out var value) || BoundaryAbsence(child, value))
            {
                continue;
            }
            var childWriter = new CanonicalJsonWriter(
                compact: true,
                initialCapacity: 256,
                maxBufferBytes: MaximumEscapedDocumentBytes,
                limitLabel: $"Normalized JSON property '{child.Name}'"
            );
            WriteNode(childWriter, child, value, budget, depth + 1);
            // Earlier assignments still validate, but are never retained. This
            // prevents repeated aliases from multiplying the projected buffer.
            if (last[child.Name] == index)
            {
                retainedBytes = checked(retainedBytes + childWriter.WrittenCount);
                if (retainedBytes > MaximumEscapedDocumentBytes)
                {
                    throw Boundary(
                        $"Normalized JSON object '{schema.Name}' exceeds the bounded output buffer."
                    );
                }
                values.Add(child.Name, childWriter.WrittenMemory);
            }
        }

        using var objectWriter = new CanonicalJsonWriter(
            compact: true,
            initialCapacity: 512,
            maxBufferBytes: MaximumEscapedDocumentBytes,
            limitLabel: $"Normalized JSON object '{schema.Name}'",
            usePool: true
        );
        objectWriter.WriteStartObject();
        foreach (var name in names)
        {
            objectWriter.WritePropertyName(name);
            objectWriter.WriteRawCanonicalValue(values[name].Span);
        }
        objectWriter.WriteEndObject();
        if (objectWriter.WrittenCount > MaximumDocumentBytes)
        {
            throw Boundary(
                $"Normalized JSON object '{schema.Name}' exceeds the {MaximumDocumentBytes}-byte limit."
            );
        }
        using var document = JsonDocument.Parse(
            objectWriter.WrittenMemory,
            new JsonDocumentOptions { MaxDepth = MaximumDepth }
        );
        var properties = OrderedProperties(document.RootElement);
        var matcher = budget.OutputMatcher();
        ValidatePropertyNames(schema, properties, matcher);
        ValidatePatternProperties(schema, properties, matcher);
        ValidateRequired(schema, properties);
        ValidatePropertyDependencies(schema, properties);
        ValidateAlternatives(schema, properties, matcher);
        ValidatePropertyCount(schema, properties.Count);
        ValidateDependentSchemas(schema, properties, document.RootElement, matcher, depth);
        writer.WriteJsonElement(document.RootElement, preserveNumbers: true);
    }

    private static void WriteAny(
        CanonicalJsonWriter writer,
        JsonSchemaNode schema,
        FerruleInstance instance
    )
    {
        if (instance is not FerruleScalar scalar)
        {
            throw Shape(schema.Name, "arbitrary JSON scalar encoding", InstanceKind(instance));
        }

        switch (scalar.Value.Kind)
        {
            case FerruleValueKind.String:
                using (var document = ParseAnyJson(scalar.Value.StringValue))
                {
                    if (document is null || !TryValidateAnyJsonNumbers(document.RootElement))
                    {
                        writer.WriteStringValue(scalar.Value.StringValue);
                    }
                    else
                    {
                        writer.WriteJsonElement(document.RootElement, preserveNumbers: false);
                    }
                }

                break;
            case FerruleValueKind.Bool:
                writer.WriteBooleanValue(scalar.Value.BooleanValue);
                break;
            case FerruleValueKind.Int64:
                writer.WriteNumberValue(scalar.Value.Int64Value);
                break;
            case FerruleValueKind.Double when double.IsFinite(scalar.Value.DoubleValue):
                WriteFiniteDouble(writer, scalar.Value.DoubleValue);
                break;
            case FerruleValueKind.JsonNull:
                writer.WriteNullValue();
                break;
            default:
                throw Shape(schema.Name, "arbitrary JSON value", scalar.Value.Kind.ToString());
        }
    }

    private static void WriteScalar(
        CanonicalJsonWriter writer,
        JsonSchemaNode schema,
        JsonScalarType scalar,
        FerruleValue value,
        NodeBudget budget
    )
    {
        ValidateFixedOutput(schema, scalar, value);
        ValidateNumericRangeOutput(schema, scalar, value);
        ValidateJsonMultipleOfOutput(schema, scalar, value);
        ValidateJsonAllowedValuesOutput(schema, scalar, value);
        if (value.Kind == FerruleValueKind.JsonNull && schema.NullLayers.Value)
        {
            writer.WriteNullValue();
            return;
        }
        if (scalar == JsonScalarType.String)
        {
            if (!TryOutputString(value, out var outputString))
            {
                throw Shape(schema.Name, "string", value.Kind.ToString());
            }
            ValidateStringLength(schema, outputString);
            ValidateJsonPatterns(schema, outputString, budget);
            writer.WriteStringValue(outputString);
            return;
        }

        switch (scalar, value.Kind)
        {
            case (JsonScalarType.Int64, FerruleValueKind.Int64):
                writer.WriteNumberValue(value.Int64Value);
                return;
            case (JsonScalarType.Int64, FerruleValueKind.String)
                when TryOutputInt64(value, out var integer):
                writer.WriteNumberValue(integer);
                return;
            case (JsonScalarType.Double, FerruleValueKind.Int64)
                when TryExactDouble(value.Int64Value, out _):
                writer.WriteNumberValue(value.Int64Value);
                return;
            case (JsonScalarType.Double, FerruleValueKind.Double)
                when double.IsFinite(value.DoubleValue):
                WriteFiniteDouble(writer, value.DoubleValue);
                return;
            case (JsonScalarType.Double, FerruleValueKind.String)
                when double.TryParse(
                    value.StringValue.Trim(),
                    NumberStyles.Float,
                    CultureInfo.InvariantCulture,
                    out var number
                ) && double.IsFinite(number):
                WriteFiniteDouble(writer, number);
                return;
            case (JsonScalarType.Bool, FerruleValueKind.Bool):
                writer.WriteBooleanValue(value.BooleanValue);
                return;
            case (JsonScalarType.Bool, FerruleValueKind.String)
                when string.Equals(value.StringValue.Trim(), "true", StringComparison.Ordinal):
                writer.WriteBooleanValue(true);
                return;
            case (JsonScalarType.Bool, FerruleValueKind.String)
                when string.Equals(value.StringValue.Trim(), "false", StringComparison.Ordinal):
                writer.WriteBooleanValue(false);
                return;
            default:
                throw Shape(schema.Name, ScalarName(scalar), value.Kind.ToString());
        }
    }

    private static void ValidateNumericRangeOutput(
        JsonSchemaNode schema,
        JsonScalarType scalar,
        FerruleValue value
    )
    {
        if (
            schema.NumericRange is not { } range
            || value.Kind == FerruleValueKind.JsonNull && schema.NullLayers.Value
        )
        {
            return;
        }
        FerruleValue normalized;
        if (scalar == JsonScalarType.Int64 && TryOutputInt64(value, out var integer))
        {
            normalized = FerruleValue.FromInt64(integer);
        }
        else if (scalar == JsonScalarType.Double && TryOutputDouble(value, out var number))
        {
            normalized = FerruleValue.FromDouble(number);
        }
        else
        {
            return;
        }
        if (!range.Contains(normalized))
        {
            throw Boundary($"JSON scalar '{schema.Name}' is outside its numeric range: {value}.");
        }
    }

    private static FerruleValue ParseFixed(string name, JsonScalarType scalar, string lexical)
    {
        switch (scalar)
        {
            case JsonScalarType.String:
                return FerruleValue.FromString(lexical);
            case JsonScalarType.Int64
                when long.TryParse(
                    lexical,
                    NumberStyles.AllowLeadingSign,
                    CultureInfo.InvariantCulture,
                    out var integer
                ):
                return FerruleValue.FromInt64(integer);
            case JsonScalarType.Double
                when double.TryParse(
                    lexical,
                    NumberStyles.Float,
                    CultureInfo.InvariantCulture,
                    out var number
                ) && double.IsFinite(number):
                return FerruleValue.FromDouble(number);
            case JsonScalarType.Bool when string.Equals(lexical, "true", StringComparison.Ordinal):
                return FerruleValue.FromBoolean(true);
            case JsonScalarType.Bool when string.Equals(lexical, "false", StringComparison.Ordinal):
                return FerruleValue.FromBoolean(false);
            default:
                throw Boundary(
                    $"Embedded JSON schema node '{name}' has an invalid {ScalarName(scalar)} fixed value."
                );
        }
    }

    private static void ValidateFixedOutput(
        JsonSchemaNode schema,
        JsonScalarType scalar,
        FerruleValue value
    )
    {
        if (schema.Fixed is not { } expected)
        {
            return;
        }
        var matches = scalar switch
        {
            JsonScalarType.String => TryOutputString(value, out var actualString)
                && expected.Kind == FerruleValueKind.String
                && string.Equals(actualString, expected.StringValue, StringComparison.Ordinal),
            JsonScalarType.Int64 => TryOutputInt64(value, out var actualInteger)
                && expected.Kind == FerruleValueKind.Int64
                && actualInteger == expected.Int64Value,
            JsonScalarType.Double => TryOutputDouble(value, out var actualNumber)
                && expected.Kind == FerruleValueKind.Double
                && actualNumber == expected.DoubleValue,
            JsonScalarType.Bool => TryOutputBoolean(value, out var actualBoolean)
                && expected.Kind == FerruleValueKind.Bool
                && actualBoolean == expected.BooleanValue,
            _ => false,
        };
        if (!matches)
        {
            throw Boundary(
                $"JSON scalar '{schema.Name}' requires constant {FixedDisplay(expected)}, got {value}."
            );
        }
    }

    private static string FixedDisplay(FerruleValue value) =>
        value.Kind == FerruleValueKind.String
            ? JsonSerializer.Serialize(value.StringValue, CanonicalJsonOptions)
            : value.ToString();

    private static void WriteScalarUnion(
        CanonicalJsonWriter writer,
        JsonSchemaNode schema,
        FerruleValue value,
        NodeBudget budget
    )
    {
        if (
            value.Kind == FerruleValueKind.Int64
            && !schema.ScalarDomain.HasFlag(JsonScalarDomain.Int64)
            && schema.ScalarDomain.HasFlag(JsonScalarDomain.Double)
            && TryExactDouble(value.Int64Value, out var converted)
        )
        {
            ValidateJsonMultipleOf(schema, FerruleValue.FromDouble(converted));
            ValidateJsonAllowedValues(schema, FerruleValue.FromDouble(converted));
            writer.WriteNumberValue(value.Int64Value);
            return;
        }

        var normalized = NormalizeScalarUnion(schema, value);
        ValidateJsonAllowedValues(schema, normalized);
        if (normalized.Kind == FerruleValueKind.JsonNull)
        {
            writer.WriteNullValue();
            return;
        }
        if (schema.NumericRange is { } range && !NumericRangeContains(schema, range, normalized))
        {
            throw Boundary(
                $"JSON scalar '{schema.Name}' is outside its numeric range: {normalized}."
            );
        }
        ValidateJsonMultipleOf(schema, normalized);
        ValidateStringLength(schema, normalized);
        ValidateJsonPatterns(schema, normalized, budget);

        WriteAdmittedScalar(writer, schema, normalized);
    }

    private static void ValidateStringLength(JsonSchemaNode schema, FerruleValue value)
    {
        if (value.Kind == FerruleValueKind.String)
        {
            ValidateStringLength(schema, value.StringValue);
        }
    }

    private static void ValidateStringLength(JsonSchemaNode schema, string value)
    {
        if (schema.StringLengthRange is { } range && !range.Contains(schema.Name, value))
        {
            throw Boundary(
                $"JSON string '{schema.Name}' is outside its declared string-length range."
            );
        }
    }

    private static void ValidateJsonPatterns(
        JsonSchemaNode schema,
        FerruleValue value,
        NodeBudget budget
    )
    {
        if (value.Kind == FerruleValueKind.String)
        {
            ValidateJsonPatterns(schema, value.StringValue, budget);
        }
    }

    private static void ValidateJsonPatterns(JsonSchemaNode schema, string value, NodeBudget budget)
    {
        if (schema.JsonPatterns is { } patterns && !budget.Matches(patterns, value))
        {
            throw Boundary(
                $"JSON string '{schema.Name}' does not match its declared JSON patterns."
            );
        }
    }

    private static FerruleValue NormalizeScalarUnion(JsonSchemaNode schema, FerruleValue value)
    {
        var domain = schema.ScalarDomain;
        if (
            value.Kind == FerruleValueKind.JsonNull && schema.NullLayers.Value
            || ValueDomain(value.Kind) is { } valueDomain && domain.HasFlag(valueDomain)
        )
        {
            return value;
        }
        if (value.Kind == FerruleValueKind.Int64 && domain.HasFlag(JsonScalarDomain.Double))
        {
            if (TryExactDouble(value.Int64Value, out var converted))
            {
                return FerruleValue.FromDouble(converted);
            }

            throw Shape(schema.Name, "number", "int outside the exact double range");
        }

        if (value.Kind == FerruleValueKind.String && !domain.HasFlag(JsonScalarDomain.String))
        {
            var converted = FerruleValue.Null;
            var conversions = 0;
            var text = value.StringValue.Trim();
            if (
                domain.HasFlag(JsonScalarDomain.Int64)
                && long.TryParse(
                    text,
                    NumberStyles.AllowLeadingSign,
                    CultureInfo.InvariantCulture,
                    out var integer
                )
            )
            {
                converted = FerruleValue.FromInt64(integer);
                conversions++;
            }
            if (
                domain.HasFlag(JsonScalarDomain.Double)
                && double.TryParse(
                    text,
                    NumberStyles.Float,
                    CultureInfo.InvariantCulture,
                    out var number
                )
                && double.IsFinite(number)
            )
            {
                converted = FerruleValue.FromDouble(number);
                conversions++;
            }
            if (
                domain.HasFlag(JsonScalarDomain.Bool)
                && string.Equals(text, "true", StringComparison.Ordinal)
            )
            {
                converted = FerruleValue.FromBoolean(true);
                conversions++;
            }
            else if (
                domain.HasFlag(JsonScalarDomain.Bool)
                && string.Equals(text, "false", StringComparison.Ordinal)
            )
            {
                converted = FerruleValue.FromBoolean(false);
                conversions++;
            }

            if (conversions == 1)
            {
                return converted;
            }
            if (conversions > 1)
            {
                throw Shape(schema.Name, "unambiguous declared scalar union", "String");
            }
        }

        throw Shape(schema.Name, "declared scalar union", value.Kind.ToString());
    }

    private static void WriteAdmittedScalar(
        CanonicalJsonWriter writer,
        JsonSchemaNode schema,
        FerruleValue value
    )
    {
        switch (value.Kind)
        {
            case FerruleValueKind.String:
                writer.WriteStringValue(value.StringValue);
                return;
            case FerruleValueKind.Int64:
                writer.WriteNumberValue(value.Int64Value);
                return;
            case FerruleValueKind.Double when double.IsFinite(value.DoubleValue):
                WriteFiniteDouble(writer, value.DoubleValue);
                return;
            case FerruleValueKind.Bool:
                writer.WriteBooleanValue(value.BooleanValue);
                return;
            default:
                throw Shape(schema.Name, "declared scalar union", value.Kind.ToString());
        }
    }

    private static void WriteFiniteDouble(CanonicalJsonWriter writer, double value)
    {
        writer.WriteFiniteDouble(value);
    }

    private static bool BoundaryAbsence(JsonSchemaNode schema, FerruleInstance instance)
    {
        if (instance is FerruleMappedSequence { Items.Count: 0 })
        {
            return !schema.Repeating || schema.ItemCountRange is { Minimum: > 0 };
        }
        if (
            instance is FerruleRepeated { Items.Count: 0 }
            && schema.ItemCountRange is { Minimum: > 0 }
        )
        {
            return true;
        }
        // A Null single tuple is absent like a Null nullable container.
        return instance is FerruleScalar { Value.Kind: FerruleValueKind.Null }
            && (
                schema.NullLayers.Whole
                || !schema.Repeating && schema.IsScalar
                || IsSingleTupleFrame(schema)
            );
    }
}
