using System.Text.Json;

namespace Ferrule.Runtime;

public static partial class FerruleJson
{
    private static FerruleInstance ReadNode(
        JsonSchemaNode schema,
        JsonElement element,
        NodeBudget budget,
        int depth
    )
    {
        budget.Visit(depth);
        if (schema.NullLayers.Whole && element.ValueKind == JsonValueKind.Null)
        {
            return FerruleScalar.JsonNull;
        }

        if (schema.Repeating)
        {
            RequireKind(element, JsonValueKind.Array, schema.Name, "array");
            var length = element.GetArrayLength();
            ValidateItemCount(schema, length);
            ValidateUniqueInputItems(schema, element, budget);
            if (length == 0)
            {
                ValidateContainsInputItems(schema, element, budget, depth + 1);
                return FerruleRepeated.Empty;
            }
            var items = new FerruleInstance[length];
            var index = 0;
            foreach (var item in element.EnumerateArray())
            {
                items[index++] = ReadSingleNode(schema, item, budget, depth + 1);
            }
            ValidateContainsInputItems(schema, element, budget, depth + 1);

            return FerruleRepeated.FromOwnedItems(items);
        }

        return ReadSingleNode(schema, element, budget, depth);
    }

    private static FerruleInstance ReadSingleNode(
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
                return ReadSingleNode(resolved, element, budget, depth);
            }
            finally
            {
                budget.ExitRecursiveReference();
            }
        }
        if (schema.JsonArrayWrapper)
        {
            var child = schema.Children[0];
            return new FerruleGroup(
                new[] { new FerruleField(child.Name, ReadNode(child, element, budget, depth + 1)) }
            );
        }
        if (schema.JsonAny)
        {
            return new FerruleScalar(
                FerruleValue.FromString(
                    budget.OutputNormalizedNumbers
                        ? CanonicalizeOutputAnyJson(element)
                        : CanonicalizeAnyJson(element)
                )
            );
        }

        if (schema.NullLayers.Single && element.ValueKind == JsonValueKind.Null)
        {
            return FerruleScalar.JsonNull;
        }

        if (schema.JsonTuple is { } tuple)
        {
            return ReadTuple(schema, tuple, element, budget, depth);
        }

        if (schema.IsScalar)
        {
            return FerruleScalar.FromValue(ReadScalar(schema, element, budget));
        }

        RequireKind(element, JsonValueKind.Object, schema.Name, "object");
        var properties = OrderedProperties(element, out var propertyIndexes);
        ValidatePropertyCount(schema, properties.Count);
        ValidatePropertyNames(schema, properties, budget);
        ValidateRequired(schema, properties);
        ValidateDeclaredProperties(schema, properties);
        ValidatePatternProperties(schema, properties, budget);
        ValidatePropertyDependencies(schema, properties);
        ValidateAlternatives(schema, properties, budget);
        FerruleGroup result;
        if (schema.Dynamic is { } dynamic)
        {
            var fields = new List<FerruleField>(properties.Count + schema.Children.Count);
            for (var index = 0; index < properties.Count; index++)
            {
                var property = properties[index];
                var child = FindChild(schema, property.Name) ?? dynamic;
                fields.Add(
                    new FerruleField(
                        property.Name,
                        ReadNode(child, property.Value, budget, depth + 1)
                    )
                );
            }

            for (var index = 0; index < schema.Children.Count; index++)
            {
                var child = schema.Children[index];
                if (!TryFindProperty(properties, propertyIndexes, child.Name, out _))
                {
                    fields.Add(new FerruleField(child.Name, Missing(child)));
                }
            }
            result = FerruleGroup.FromSchemaFields(fields);
        }
        else
        {
            var fields = new FerruleField[schema.Children.Count];
            for (var index = 0; index < schema.Children.Count; index++)
            {
                var child = schema.Children[index];
                fields[index] = new FerruleField(
                    child.Name,
                    TryFindProperty(properties, propertyIndexes, child.Name, out var property)
                        ? ReadNode(child, property.Value, budget, depth + 1)
                        : Missing(child)
                );
            }
            result = FerruleGroup.FromOwnedFields(fields, schemaDeclarations: true);
        }

        ValidateDependentSchemas(schema, properties, element, budget, depth);
        return result;
    }

    private static FerruleValue ReadScalar(
        JsonSchemaNode schema,
        JsonElement element,
        NodeBudget budget
    )
    {
        FerruleValue value;
        if (element.ValueKind == JsonValueKind.Null && schema.NullLayers.Value)
        {
            value = FerruleValue.JsonNull;
        }
        else
        {
            var domain = schema.ScalarDomain;
            if (
                element.ValueKind == JsonValueKind.String
                && domain.HasFlag(JsonScalarDomain.String)
            )
            {
                value = FerruleValue.FromString(element.GetString() ?? string.Empty);
            }
            else if (
                element.ValueKind == JsonValueKind.Number
                && domain.HasFlag(JsonScalarDomain.Int64)
                && TryGetSerdeInt64(element, out var integer)
            )
            {
                value = FerruleValue.FromInt64(integer);
            }
            else if (
                element.ValueKind == JsonValueKind.Number
                && domain.HasFlag(JsonScalarDomain.Double)
            )
            {
                value = ReadDouble(schema.Name, element, budget.OutputNormalizedNumbers);
            }
            else if (
                element.ValueKind is JsonValueKind.True or JsonValueKind.False
                && domain.HasFlag(JsonScalarDomain.Bool)
            )
            {
                value = FerruleValue.FromBoolean(element.GetBoolean());
            }
            else
            {
                throw Shape(schema.Name, ScalarName(domain), element.ValueKind.ToString());
            }
        }
        if (schema.Fixed is { } expected && value != expected)
        {
            throw Boundary(
                $"JSON scalar '{schema.Name}' requires constant {FixedDisplay(expected)}, got {element.GetRawText()}."
            );
        }
        if (
            value.Kind != FerruleValueKind.JsonNull
            && schema.NumericRange is { } range
            && !NumericRangeContains(schema, range, value)
        )
        {
            throw Boundary(
                $"JSON scalar '{schema.Name}' is outside its numeric range: {element.GetRawText()}."
            );
        }
        ValidateJsonMultipleOf(schema, value);
        ValidateJsonAllowedValues(schema, value);
        ValidateStringLength(schema, value);
        ValidateJsonPatterns(schema, value, budget);
        return value;
    }

    private static FerruleValue ReadDouble(
        string name,
        JsonElement element,
        bool outputNormalizedNumbers
    )
    {
        if (
            element.ValueKind == JsonValueKind.Number
            && TryParseSerdeNumber(element.GetRawText(), out var parsed)
        )
        {
            if (parsed.Kind == SerdeNumberKind.Signed)
            {
                if (TryExactDouble(parsed.SignedValue, out var converted))
                {
                    return FerruleValue.FromDouble(converted);
                }

                throw Shape(name, "number", "integer outside the exact double range");
            }
            if (parsed.Kind == SerdeNumberKind.Unsigned)
            {
                if (TryExactDouble(parsed.UnsignedValue, out var converted))
                {
                    return FerruleValue.FromDouble(converted);
                }

                throw Shape(name, "number", "integer outside the exact double range");
            }
            if (outputNormalizedNumbers)
            {
                if (element.TryGetDouble(out var normalized) && double.IsFinite(normalized))
                {
                    return FerruleValue.FromDouble(normalized);
                }
                throw Shape(name, "finite number", "non-finite number");
            }

            return FerruleValue.FromDouble(parsed.FloatValue);
        }

        if (outputNormalizedNumbers)
        {
            if (element.TryGetDouble(out var normalized) && double.IsFinite(normalized))
            {
                return FerruleValue.FromDouble(normalized);
            }
        }
        throw Shape(name, "finite number", "non-finite number");
    }

    private static FerruleInstance Missing(JsonSchemaNode schema)
    {
        // A missing nullable object or array, or a missing single tuple, is
        // absent, not an empty container.
        if (schema.NullLayers.Whole || IsSingleTupleFrame(schema))
        {
            return FerruleScalar.Null;
        }

        if (schema.Repeating)
        {
            return FerruleRepeated.Empty;
        }

        return schema.IsScalar ? FerruleScalar.Null : FerruleGroup.Empty;
    }

    private static List<JsonProperty> OrderedProperties(JsonElement element) =>
        OrderedProperties(element, out _);

    private static List<JsonProperty> OrderedProperties(
        JsonElement element,
        out Dictionary<string, int>? indexes
    )
    {
        var properties = new List<JsonProperty>();
        indexes = null;
        foreach (var property in element.EnumerateObject())
        {
            var name = property.Name;
            var item = new JsonProperty(name, property.Value);
            if (indexes is not null)
            {
                if (indexes.TryGetValue(name, out var index))
                {
                    properties[index] = item;
                }
                else
                {
                    indexes.Add(name, properties.Count);
                    properties.Add(item);
                }
            }
            else
            {
                var found = -1;
                for (var i = 0; i < properties.Count; i++)
                {
                    if (string.Equals(properties[i].Name, name, StringComparison.Ordinal))
                    {
                        found = i;
                        break;
                    }
                }
                if (found >= 0)
                {
                    properties[found] = item;
                }
                else
                {
                    properties.Add(item);
                    if (properties.Count > 8)
                    {
                        indexes = new Dictionary<string, int>(16, StringComparer.Ordinal);
                        for (var i = 0; i < properties.Count; i++)
                        {
                            indexes[properties[i].Name] = i;
                        }
                    }
                }
            }
        }

        return properties;
    }

    private static bool TryFindProperty(
        List<JsonProperty> properties,
        Dictionary<string, int>? indexes,
        string name,
        out JsonProperty property
    )
    {
        if (indexes is not null)
        {
            if (indexes.TryGetValue(name, out var index))
            {
                property = properties[index];
                return true;
            }
            property = default!;
            return false;
        }
        for (var i = 0; i < properties.Count; i++)
        {
            if (string.Equals(properties[i].Name, name, StringComparison.Ordinal))
            {
                property = properties[i];
                return true;
            }
        }
        property = default!;
        return false;
    }

    private static JsonSchemaNode? FindChild(JsonSchemaNode schema, string name)
    {
        var children = schema.Children;
        for (var i = 0; i < children.Count; i++)
        {
            var child = children[i];
            if (
                ReferenceEquals(child.Name, name)
                || string.Equals(child.Name, name, StringComparison.Ordinal)
            )
            {
                return child;
            }
        }
        return null;
    }

    private static JsonDocument? ParseAnyJson(string value)
    {
        JsonDocument? document = null;
        try
        {
            document = JsonDocument.Parse(
                value,
                new JsonDocumentOptions
                {
                    MaxDepth = MaximumParsedDepth,
                    CommentHandling = JsonCommentHandling.Disallow,
                    AllowTrailingCommas = false,
                }
            );
            ValidateJsonScalars(document.RootElement);
            return document;
        }
        catch (JsonException)
        {
            document?.Dispose();
            return null;
        }
    }
}
