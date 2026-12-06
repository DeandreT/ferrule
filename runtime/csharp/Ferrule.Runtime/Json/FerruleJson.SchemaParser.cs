using System.Text.Json;

namespace Ferrule.Runtime;

public static partial class FerruleJson
{
    private static JsonSchemaNode ParseSchema(string schemaJson, bool embedded = false)
    {
        try
        {
            var descriptor = embedded
                ? FerruleEmbeddedSchema.Unwrap(schemaJson, MaximumSchemaBytes)
                : new FerruleEmbeddedSchema.Descriptor(schemaJson, false);
            using var parsed = JsonDocument.Parse(
                descriptor.Payload,
                new JsonDocumentOptions
                {
                    MaxDepth = MaximumParsedDepth,
                    CommentHandling = JsonCommentHandling.Disallow,
                    AllowTrailingCommas = false,
                }
            );
            var budget = new NodeBudget();
            var patterns = new JsonPatternSchemaContext();
            var root = ReadSchemaNode(
                parsed.RootElement,
                budget,
                patterns,
                0,
                descriptor.ExactFloatMarkers
            );
            BindRecursiveReferences(root);
            return root;
        }
        catch (FerruleRuntimeException)
        {
            throw;
        }
        catch (Exception error)
            when (error
                    is JsonException
                        or FormatException
                        or InvalidOperationException
                        or OverflowException
            )
        {
            throw Boundary("Embedded JSON schema is invalid.", error);
        }
    }

    private static JsonSchemaNode ReadSchemaNode(
        JsonElement element,
        NodeBudget budget,
        JsonPatternSchemaContext patternContext,
        int depth,
        bool exactFloatMarkers
    )
    {
        budget.Visit(depth);
        RequireKind(element, JsonValueKind.Object, "schema node", "object");
        var name = RequiredString(element, "name");
        var kindElement = RequiredProperty(element, "kind");
        RequireKind(kindElement, JsonValueKind.Object, $"schema node '{name}' kind", "object");
        var kind = RequiredString(kindElement, "kind");
        var repeating = OptionalBoolean(element, "repeating");
        var jsonArrayWrapper = ReadJsonArrayWrapper(name, element, kindElement, kind, repeating);
        if (
            OptionalBoolean(element, "xml_optional")
            && (
                name.Length == 0
                || name is "#text" or "element()" or "attribute()"
                || name.StartsWith('\u001f')
                || repeating
                || OptionalBoolean(element, "attribute")
                || OptionalBoolean(element, "text")
                || kind is not ("scalar" or "group")
            )
        )
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has invalid optional XML occurrence metadata."
            );
        }
        if (
            OptionalBoolean(element, "xml_attribute_required")
            && (
                name.Length == 0
                || name is "#text" or "element()" or "attribute()"
                || name.StartsWith('\u001f')
                || repeating
                || !OptionalBoolean(element, "attribute")
                || OptionalBoolean(element, "text")
                || kind != "scalar"
            )
        )
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has invalid required XML attribute-use metadata."
            );
        }
        var recursiveReference = OptionalString(element, "recursive_ref");
        var jsonTuple = ReadJsonTupleLayout(name, element);
        var jsonUniqueItems = ReadJsonUniqueItems(name, element, repeating);
        var scalarDomain = kind switch
        {
            "scalar" => ScalarDomain(name, RequiredString(kindElement, "ty")),
            "scalar_union" => ReadScalarDomain(name, kindElement),
            "group" => JsonScalarDomain.None,
            _ => throw Boundary($"Embedded JSON schema node '{name}' has unknown kind '{kind}'."),
        };
        var jsonAny = OptionalBoolean(element, "json_any");
        bool? jsonObjectItemNullable = element.TryGetProperty("json_object_item_nullable", out _)
            ? OptionalBoolean(element, "json_object_item_nullable")
            : null;
        if (
            jsonObjectItemNullable is not null
            && (!repeating || kind != "group" || jsonArrayWrapper || jsonAny)
        )
            throw Boundary(
                $"Embedded JSON schema node '{name}' has invalid JSON object-item nullability metadata."
            );
        var nullable = OptionalBoolean(element, "nullable");
        if (
            JsonNullLayers.Contradiction(
                kind != "group",
                repeating,
                nullable,
                OptionalBoolean(element, "container_nullable")
            ) is
            { } contradiction
        )
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has invalid JSON nullability metadata: {contradiction}."
            );
        }
        var jsonFormats = ReadJsonFormats(name, element, scalarDomain, jsonAny);
        var fixedLexical = OptionalString(element, "fixed");
        FerruleValue? fixedValue = null;
        if (fixedLexical is not null)
        {
            if (!IsSingleScalar(scalarDomain) || jsonAny)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' has a fixed value without one concrete scalar type."
                );
            }
            fixedValue = ParseFixed(name, SingleScalar(scalarDomain), fixedLexical);
        }
        var jsonAllowedValues = ReadJsonAllowedValues(
            name,
            element,
            scalarDomain,
            jsonAny,
            nullable,
            fixedValue,
            exactFloatMarkers
        );
        var numericRange = ReadNumericRange(
            name,
            element,
            scalarDomain,
            jsonAny,
            fixedValue,
            exactFloatMarkers
        );
        var jsonMultipleOf = ReadJsonMultipleOf(name, element, scalarDomain, jsonAny, fixedValue);
        var stringLengthRange = ReadStringLengthRange(
            name,
            element,
            scalarDomain,
            jsonAny,
            fixedValue
        );
        var jsonPatterns = ReadJsonPatterns(
            name,
            element,
            scalarDomain,
            jsonAny,
            fixedValue,
            patternContext
        );
        if (
            numericRange is JsonNumberRange
            && IsStringFloatUnion(scalarDomain)
            && (
                jsonAllowedValues is not null
                || jsonMultipleOf is not null
                || stringLengthRange is not null
                || jsonPatterns is not null
            )
        )
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has unsupported constraints on a String-or-Float interval union."
            );
        }
        var itemCountRange = ReadItemCountRange(name, element, repeating);
        var jsonContains = ReadJsonContains(
            name,
            element,
            repeating,
            budget,
            patternContext,
            depth,
            exactFloatMarkers
        );
        var propertyCountRange = ReadPropertyCountRange(
            name,
            element,
            scalarDomain == JsonScalarDomain.None
        );
        var propertyDependencies = ReadJsonPropertyDependencies(
            name,
            element,
            scalarDomain == JsonScalarDomain.None
        );
        var dependentSchemas = ReadJsonDependentSchemas(
            name,
            element,
            scalarDomain == JsonScalarDomain.None,
            budget,
            patternContext,
            depth,
            exactFloatMarkers
        );
        var propertyNames = ReadJsonPropertyNames(
            name,
            element,
            scalarDomain == JsonScalarDomain.None,
            patternContext
        );
        var patternPropertyNames = ReadJsonPatternPropertyNames(
            name,
            element,
            scalarDomain == JsonScalarDomain.None,
            patternContext
        );
        var children = new List<JsonSchemaNode>();
        JsonSchemaNode? dynamic = null;
        var alternatives = new List<JsonAlternative>();
        var required = Array.Empty<string>();
        if (scalarDomain == JsonScalarDomain.None)
        {
            if (kindElement.TryGetProperty("children", out var childElements))
            {
                RequireKind(
                    childElements,
                    JsonValueKind.Array,
                    $"schema node '{name}' children",
                    "array"
                );
                foreach (var child in childElements.EnumerateArray())
                {
                    children.Add(
                        ReadSchemaNode(child, budget, patternContext, depth + 1, exactFloatMarkers)
                    );
                }
            }

            if (
                kindElement.TryGetProperty("dynamic", out var dynamicElement)
                && dynamicElement.ValueKind != JsonValueKind.Null
            )
            {
                dynamic = ReadSchemaNode(
                    dynamicElement,
                    budget,
                    patternContext,
                    depth + 1,
                    exactFloatMarkers
                );
            }

            if (kindElement.TryGetProperty("alternatives", out var alternativeElements))
            {
                RequireKind(
                    alternativeElements,
                    JsonValueKind.Array,
                    $"schema node '{name}' alternatives",
                    "array"
                );
                foreach (var alternative in alternativeElements.EnumerateArray())
                {
                    alternatives.Add(ReadAlternative(alternative, exactFloatMarkers));
                }
            }
            if (kindElement.TryGetProperty("required", out _))
            {
                required = RequiredStrings(kindElement, "required");
                var seen = new HashSet<string>(StringComparer.Ordinal);
                foreach (var field in required)
                {
                    if (field.Length == 0 || !seen.Add(field))
                    {
                        throw Boundary(
                            $"Embedded JSON schema node '{name}' has empty or duplicate required fields."
                        );
                    }
                    if (
                        dynamic is null
                        && !children.Any(child =>
                            string.Equals(child.Name, field, StringComparison.Ordinal)
                        )
                    )
                    {
                        throw Boundary(
                            $"Embedded JSON schema node '{name}' requires undeclared field '{field}'."
                        );
                    }
                }
            }
            if (dynamic is not null && alternatives.Count != 0)
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' combines an open object with closed alternatives."
                );
            }
            ValidatePropertyCountSchema(
                name,
                propertyCountRange,
                children,
                dynamic,
                required,
                alternatives
            );
            ValidatePropertyDependencySchema(
                name,
                propertyDependencies,
                children,
                dynamic,
                required,
                alternatives,
                propertyCountRange
            );
            ValidatePropertyNameSchema(
                name,
                propertyNames,
                children,
                dynamic,
                propertyDependencies,
                required,
                alternatives,
                propertyCountRange
            );
            ValidatePatternPropertyNameSchema(
                name,
                patternPropertyNames,
                children,
                dynamic,
                propertyDependencies,
                required,
                alternatives,
                patternContext
            );
        }
        else if (kindElement.TryGetProperty("required", out _))
        {
            throw Boundary(
                $"Embedded JSON scalar schema node '{name}' cannot declare required object fields."
            );
        }

        var inclusiveAlternatives =
            element.TryGetProperty("alternative_mode", out var mode)
            && mode.ValueKind == JsonValueKind.String
            && string.Equals(mode.GetString(), "inclusive", StringComparison.Ordinal);
        var xmlTypeAlternatives = OptionalBoolean(element, "xml_type_alternatives");
        if (
            xmlTypeAlternatives
            && (
                scalarDomain != JsonScalarDomain.None
                || alternatives.Count == 0
                || inclusiveAlternatives
                || alternatives.Any(alternative =>
                    alternative.Name.Length == 0
                    || alternative.Required.Count != 0
                    || alternative.Constraints.Count != 0
                )
                || (
                    element.TryGetProperty("xml_alternative_kind", out var xmlKind)
                    && (
                        xmlKind.ValueKind != JsonValueKind.String
                        || !string.Equals(xmlKind.GetString(), "xsi_type", StringComparison.Ordinal)
                    )
                )
            )
        )
        {
            throw Boundary(
                $"Embedded JSON schema node '{name}' has invalid XML type alternatives."
            );
        }
        var xmlDefaultType =
            element.TryGetProperty("xml_default_type", out var defaultType)
            && defaultType.ValueKind == JsonValueKind.Null
                ? null
                : OptionalString(element, "xml_default_type");
        if (xmlDefaultType is not null)
        {
            var declared = alternatives.Find(alternative => alternative.Name == xmlDefaultType);
            var restrictedTypes = new HashSet<string>(StringComparer.Ordinal);
            if (kindElement.TryGetProperty("xml_restricted_alternatives", out var restrictionNames))
            {
                if (restrictionNames.ValueKind != JsonValueKind.Array)
                {
                    throw Boundary(
                        $"Embedded JSON schema node '{name}' has invalid XML restriction metadata."
                    );
                }
                foreach (var restriction in restrictionNames.EnumerateArray())
                {
                    if (
                        restriction.ValueKind != JsonValueKind.String
                        || restriction.GetString() is not { Length: > 0 } identity
                        || !restrictedTypes.Add(identity)
                        || !alternatives.Any(type => type.Name == identity)
                    )
                    {
                        throw Boundary(
                            $"Embedded JSON schema node '{name}' has invalid XML restriction metadata."
                        );
                    }
                }
            }
            if (
                !xmlTypeAlternatives
                || declared is null
                || OptionalBoolean(element, "attribute")
                || OptionalBoolean(element, "text")
                || recursiveReference is not null
                || restrictedTypes.Contains(xmlDefaultType)
                || alternatives.Any(alternative =>
                    restrictedTypes.Contains(alternative.Name)
                        ? alternative.Members.Any(member => !declared.Members.Contains(member))
                        : declared.Members.Any(member => !alternative.Members.Contains(member))
                )
            )
            {
                throw Boundary(
                    $"Embedded JSON schema node '{name}' has invalid XML default type metadata."
                );
            }
        }
        if (
            recursiveReference is not null
            && (
                recursiveReference.Length == 0
                || scalarDomain != JsonScalarDomain.None
                || children.Count != 0
                || dynamic is not null
                || alternatives.Count != 0
                || required.Length != 0
                || jsonAny
                || nullable
                || OptionalBoolean(element, "attribute")
                || OptionalBoolean(element, "text")
                || fixedLexical is not null
                || jsonAllowedValues is not null
                || numericRange is not null
                || jsonMultipleOf is not null
                || stringLengthRange is not null
                || jsonPatterns is not null
                || jsonFormats.Length != 0
                || propertyCountRange is not null
                || propertyDependencies.Count != 0
                || dependentSchemas.Count != 0
                || propertyNames is not null
                || patternPropertyNames is not null
                || xmlTypeAlternatives
                || inclusiveAlternatives
                || (
                    OptionalString(element, "alternative_mode") is { } modeName
                    && !string.Equals(modeName, "exclusive", StringComparison.Ordinal)
                )
                || (
                    OptionalString(element, "xml_alternative_kind") is { } xmlMode
                    && !string.Equals(xmlMode, "xsi_type", StringComparison.Ordinal)
                )
                || (
                    kindElement.TryGetProperty("xml_restricted_alternatives", out var restricted)
                    && (
                        restricted.ValueKind != JsonValueKind.Array
                        || restricted.GetArrayLength() != 0
                    )
                )
            )
        )
        {
            throw Boundary(
                $"Embedded JSON recursive reference '{name}' is not an empty group occurrence."
            );
        }

        var node = new JsonSchemaNode(
            name,
            repeating,
            nullable,
            OptionalBoolean(element, "container_nullable"),
            jsonObjectItemNullable,
            jsonArrayWrapper,
            jsonAny,
            jsonFormats,
            scalarDomain,
            fixedLexical,
            fixedValue,
            jsonAllowedValues,
            numericRange,
            jsonMultipleOf,
            stringLengthRange,
            jsonPatterns,
            itemCountRange,
            jsonContains,
            propertyCountRange,
            propertyDependencies,
            dependentSchemas,
            propertyNames,
            patternPropertyNames,
            jsonUniqueItems,
            children,
            dynamic,
            required,
            alternatives,
            inclusiveAlternatives,
            xmlTypeAlternatives,
            recursiveReference,
            jsonTuple
        );
        ValidateJsonTupleFrame(node, element, kindElement);
        return node;
    }

    private static bool ReadJsonArrayWrapper(
        string name,
        JsonElement element,
        JsonElement kindElement,
        string kind,
        bool repeating
    )
    {
        var flags = element
            .EnumerateObject()
            .Where(property => property.NameEquals("json_array_wrapper"))
            .ToArray();
        if (flags.Length == 0)
            return false;
        var invalid = $"Embedded JSON schema node '{name}' has invalid array-wrapper metadata.";
        if (
            flags.Length != 1
            || flags[0].Value.ValueKind is not (JsonValueKind.True or JsonValueKind.False)
        )
            throw Boundary(invalid);
        if (!flags[0].Value.GetBoolean())
            return false;
        if (
            kind != "group"
            || !repeating
            || !kindElement.TryGetProperty("children", out var children)
            || children.ValueKind != JsonValueKind.Array
            || children.GetArrayLength() != 1
        )
            throw Boundary(invalid);
        var item = children[0];
        if (
            item.ValueKind != JsonValueKind.Object
            || OptionalString(item, "name") != "item"
            || !OptionalBoolean(item, "repeating")
        )
            throw Boundary(invalid);
        foreach (var field in kindElement.EnumerateObject())
        {
            if (field.Name is "kind" or "children")
                continue;
            if (field.Name == "dynamic" && field.Value.ValueKind == JsonValueKind.Null)
                continue;
            if (
                (field.Name is "alternatives" or "required" or "xml_restricted_alternatives")
                && field.Value.ValueKind == JsonValueKind.Array
                && field.Value.GetArrayLength() == 0
            )
                continue;
            throw Boundary(invalid);
        }
        foreach (var field in element.EnumerateObject())
        {
            if (
                field.Name
                is "name"
                    or "kind"
                    or "repeating"
                    or "json_array_wrapper"
                    or "container_nullable"
                    or "item_count_range"
                    or "json_contains"
                    or "json_unique_items"
            )
                continue;
            if (
                field.Name
                is "attribute"
                    or "text"
                    or "nillable"
                    or "xml_optional"
                    or "xml_attribute_required"
                    or "nullable"
                    or "json_any"
                    or "xml_type_alternatives"
            )
            {
                if (field.Value.ValueKind == JsonValueKind.False)
                    continue;
                throw Boundary(invalid);
            }
            if (
                field.Name
                is "xml_name_alternatives"
                    or "json_formats"
                    or "xml_repeating_sequences"
                    or "xml_repeating_choices"
            )
            {
                if (
                    field.Value.ValueKind == JsonValueKind.Array
                    && field.Value.GetArrayLength() == 0
                )
                    continue;
                throw Boundary(invalid);
            }
            if (
                field.Name == "alternative_mode"
                    && field.Value.ValueKind == JsonValueKind.String
                    && field.Value.GetString() == "exclusive"
                || field.Name == "xml_alternative_kind"
                    && field.Value.ValueKind == JsonValueKind.String
                    && field.Value.GetString() == "xsi_type"
                || field.Name == "xml_wildcard_process_contents"
                    && field.Value.ValueKind == JsonValueKind.String
                    && field.Value.GetString() == "skip"
            )
                continue;
            if (field.Value.ValueKind == JsonValueKind.Null)
                continue;
            throw Boundary(invalid);
        }
        return true;
    }

    private static void BindRecursiveReferences(JsonSchemaNode root)
    {
        var nodes = new List<JsonSchemaNode>();
        var pending = new Stack<JsonSchemaNode>();
        pending.Push(root);
        while (pending.Count != 0)
        {
            var node = pending.Pop();
            nodes.Add(node);
            foreach (var child in node.Children)
            {
                pending.Push(child);
            }
            if (node.Dynamic is { } dynamic)
            {
                pending.Push(dynamic);
            }
        }

        var anchorsByOccurrence = new Dictionary<JsonSchemaNode, JsonSchemaNode>();
        foreach (var occurrence in nodes)
        {
            if (occurrence.RecursiveReference is not { } reference)
            {
                continue;
            }
            var anchors = nodes
                .Where(node =>
                    node.RecursiveReference is null
                    && !node.IsScalar
                    && string.Equals(node.Name, reference, StringComparison.Ordinal)
                )
                .ToArray();
            if (anchors.Length != 1)
            {
                throw Boundary(
                    $"Embedded JSON recursive reference '{occurrence.Name}' has "
                        + (
                            anchors.Length == 0
                                ? $"no group anchor '{reference}'."
                                : $"ambiguous group anchor '{reference}'."
                        )
                );
            }
            occurrence.BindRecursiveAnchor(anchors[0]);
            anchorsByOccurrence.Add(occurrence, anchors[0]);
        }
        RefuseRecursiveTupleFrames(nodes, anchorsByOccurrence);
    }

    private static string[] RequiredStrings(JsonElement element, string name)
    {
        var values = RequiredProperty(element, name);
        RequireKind(values, JsonValueKind.Array, name, "array");
        return values
            .EnumerateArray()
            .Select(value =>
            {
                if (value.ValueKind != JsonValueKind.String)
                {
                    throw Boundary($"Embedded JSON schema field '{name}' must contain strings.");
                }

                return value.GetString() ?? string.Empty;
            })
            .ToArray();
    }

    private static JsonElement RequiredProperty(JsonElement element, string name)
    {
        JsonElement? value = null;
        foreach (var property in element.EnumerateObject())
        {
            if (!property.NameEquals(name))
            {
                continue;
            }
            if (value is not null)
            {
                throw Boundary($"Embedded JSON schema has duplicate field '{name}'.");
            }
            value = property.Value;
        }
        return value ?? throw Boundary($"Embedded JSON schema is missing field '{name}'.");
    }

    private static string RequiredString(JsonElement element, string name)
    {
        var value = RequiredProperty(element, name);
        return value.ValueKind == JsonValueKind.String
            ? value.GetString() ?? string.Empty
            : throw Boundary($"Embedded JSON schema field '{name}' must be a string.");
    }

    private static string? OptionalString(JsonElement element, string name)
    {
        if (!element.TryGetProperty(name, out var value))
        {
            return null;
        }
        return value.ValueKind == JsonValueKind.String
            ? value.GetString() ?? string.Empty
            : throw Boundary($"Embedded JSON schema field '{name}' must be a string.");
    }

    private static long? OptionalInt64(JsonElement element, string name)
    {
        if (!element.TryGetProperty(name, out var value))
        {
            return null;
        }
        return value.ValueKind == JsonValueKind.Number && TryGetSerdeInt64(value, out var integer)
            ? integer
            : throw Boundary($"Embedded JSON schema field '{name}' must be a signed integer.");
    }

    private static ulong? OptionalUInt64(JsonElement element, string name, bool allowNull)
    {
        if (!element.TryGetProperty(name, out var value))
        {
            return null;
        }
        if (allowNull && value.ValueKind == JsonValueKind.Null)
        {
            return null;
        }
        return value.ValueKind == JsonValueKind.Number && TryGetSerdeUInt64(value, out var integer)
            ? integer
            : throw Boundary(
                $"Embedded JSON schema field '{name}' must be a non-negative integer."
            );
    }

    private static bool OptionalBoolean(JsonElement element, string name) =>
        element.TryGetProperty(name, out var value)
        && value.ValueKind switch
        {
            JsonValueKind.True => true,
            JsonValueKind.False => false,
            _ => throw Boundary($"Embedded JSON schema field '{name}' must be a boolean."),
        };
}
