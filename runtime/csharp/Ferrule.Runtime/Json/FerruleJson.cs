using System.Buffers;
using System.Globalization;
using System.Numerics;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;

namespace Ferrule.Runtime;

/// <summary>Bounded schema-shaped JSON parsing and serialization for generated mappings.</summary>
public static partial class FerruleJson
{
    public const int MaximumSchemaBytes = 1024 * 1024;
    public const int MaximumDocumentBytes = 64 * 1024 * 1024;
    public const int MaximumDepth = 256;

    // Retained for keyword-specific validation and source compatibility;
    // ordinary schema/document traversal has no general node-count cap.
    public const int MaximumNodes = 1_000_000;

    // serde_json's default reader permits 127 nested JSON containers. Keep
    // syntax parsing separate from constructed-instance/output traversal.
    private const int MaximumParsedDepth = 127;

    private const int MaximumJsonFormats = 64;
    private const int MaximumJsonFormatBytes = 1024;
    private const int MaximumJsonFormatTotalBytes = 16 * 1024;
    private const int MaximumJsonPatternAlternatives = 32;
    private const int MaximumJsonPatternTerms = 64;
    private const int MaximumDistinctJsonPatterns = 64;
    private const int MaximumJsonPatternSourceBytes = 256 * 1024;
    private const int MaximumJsonPatternInstructions = 65_536;
    private const int MaximumRecursiveReferences = 64;

    private static readonly JsonSerializerOptions CanonicalJsonOptions = new()
    {
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    private static readonly UTF8Encoding StrictUtf8 = new(false, true);

    public static FerruleInstance ParseBytes(string schemaJson, byte[] document) =>
        ParseBytesCore(schemaJson, document, embedded: false);

    /// <summary>Parses a generated host document with a versioned embedded schema.</summary>
    public static FerruleInstance ParseEmbeddedBytes(string descriptor, byte[] document) =>
        ParseBytesCore(descriptor, document, embedded: true);

    private static FerruleInstance ParseBytesCore(string schemaJson, byte[] document, bool embedded)
    {
        ArgumentNullException.ThrowIfNull(schemaJson);
        ArgumentNullException.ThrowIfNull(document);
        if (document.Length > MaximumDocumentBytes)
        {
            throw Boundary(
                $"JSON input is {document.Length} bytes; maximum is {MaximumDocumentBytes}."
            );
        }

        if (!System.Text.Unicode.Utf8.IsValid(document))
        {
            try
            {
                _ = StrictUtf8.GetCharCount(document);
            }
            catch (DecoderFallbackException error)
            {
                throw Boundary("JSON input is not UTF-8.", error);
            }
            throw Boundary("JSON input is not UTF-8.");
        }

        var preparedTable = embedded ? PreparedEmbeddedSchemas : PreparedPlainSchemas;
        if (!preparedTable.TryGetValue(schemaJson, out var schema))
        {
            RequireUtf8Limit(schemaJson, MaximumSchemaBytes, "embedded JSON schema");
            schema = PreparedSchema(schemaJson, embedded);
        }

        var utf8 =
            document.Length >= 3
            && document[0] == 0xEF
            && document[1] == 0xBB
            && document[2] == 0xBF
                ? document.AsMemory(3)
                : document.AsMemory();
        try
        {
#if FERRULE_JSON_PROJECTION_INSTRUMENTATION
            Interlocked.Increment(ref _documentDomDecodeAttempts);
#endif
            if (
                GetFastReadPlan(schema) is { } fastPlan
                && fastPlan.TryRead(utf8.Span, out var fastInstance)
            )
            {
                return fastInstance;
            }
            using var parsed = JsonDocument.Parse(
                utf8,
                new JsonDocumentOptions
                {
                    MaxDepth = MaximumParsedDepth,
                    CommentHandling = JsonCommentHandling.Disallow,
                    AllowTrailingCommas = false,
                }
            );
            ValidateInputJsonScalarsUtf8(schema, parsed.RootElement, utf8.Span);
            return ReadParsedDocument(schema, parsed.RootElement);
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
            throw Boundary("JSON input is invalid.", error);
        }
    }

    private static FerruleInstance ReadParsedDocument(JsonSchemaNode schema, JsonElement root)
    {
        var budget = new NodeBudget();
        // A non-repeating tuple root is itself the array, not root rows.
        if (
            !schema.Repeating
            && !schema.IsScalar
            && !schema.JsonAny
            && schema.JsonTuple is null
            && root.ValueKind == JsonValueKind.Array
        )
        {
            budget.Visit(0);
            var length = root.GetArrayLength();
            if (length == 0)
            {
                return FerruleRepeated.Empty;
            }
            var rows = new FerruleInstance[length];
            var index = 0;
            foreach (var row in root.EnumerateArray())
            {
                budget.Visit(1);
                rows[index++] = ReadSingleNode(schema, row, budget, 1);
            }

            return FerruleRepeated.FromOwnedItems(rows);
        }

        return ReadNode(schema, root, budget, 0);
    }

    public static FerruleInstance Parse(string schemaJson, string document) =>
        ParseCore(schemaJson, document, enforceHostLimits: true, embedded: false);

    /// <summary>Parses a generated host document with a versioned embedded schema.</summary>
    public static FerruleInstance ParseEmbedded(string descriptor, string document) =>
        ParseCore(descriptor, document, enforceHostLimits: true, embedded: true);

    // Graph-level json_parse_field receives ordinary runtime strings, not a
    // generated JSON host document. Native format_json::from_str has no
    // general byte or mapped-node cap for this function.
    internal static FerruleInstance ParseFunctionInput(string schemaJson, string document) =>
        ParseCore(schemaJson, document, enforceHostLimits: false, embedded: false);

#if FERRULE_JSON_PROJECTION_INSTRUMENTATION
    // Test-only, per-thread input DOM attempts. Schema decoders and raw
    // keyword-validation prepasses are deliberately not included.
    [ThreadStatic]
    private static int _documentDomDecodeAttempts;
    public static int DocumentDomDecodeAttemptCount => _documentDomDecodeAttempts;

    public static void ResetDocumentDomDecodeAttemptCount() => _documentDomDecodeAttempts = 0;
#endif

    private static FerruleInstance ParseCore(
        string schemaJson,
        string document,
        bool enforceHostLimits,
        bool embedded
    )
    {
        ArgumentNullException.ThrowIfNull(schemaJson);
        ArgumentNullException.ThrowIfNull(document);
        var preparedTable =
            embedded ? PreparedEmbeddedSchemas
            : enforceHostLimits ? PreparedPlainSchemas
            : PreparedFunctionSchemas;
        if (!preparedTable.TryGetValue(schemaJson, out var schema))
        {
            if (enforceHostLimits)
            {
                RequireUtf8Limit(schemaJson, MaximumSchemaBytes, "embedded JSON schema");
            }
            schema = PreparedSchema(schemaJson, embedded, enforceHostLimits);
        }
        if (enforceHostLimits)
        {
            RequireUtf8Limit(document, MaximumDocumentBytes, "JSON input");
        }
        try
        {
            var input = document.Length > 0 && document[0] == '\uFEFF' ? document[1..] : document;
#if FERRULE_JSON_PROJECTION_INSTRUMENTATION
            Interlocked.Increment(ref _documentDomDecodeAttempts);
#endif
            if (input.Length <= 4_000_000 && GetFastReadPlan(schema) is { } fastPlan)
            {
                var maxUtf8 = Encoding.UTF8.GetMaxByteCount(input.Length);
                var rented = ArrayPool<byte>.Shared.Rent(maxUtf8);
                try
                {
                    var written = StrictUtf8.GetBytes(input, rented);
                    if (fastPlan.TryRead(rented.AsSpan(0, written), out var fastInstance))
                    {
                        return fastInstance;
                    }
                }
                catch (EncoderFallbackException)
                {
                    // Fall through to JsonDocument/ValidateInputJsonScalars for identical errors.
                }
                finally
                {
                    ArrayPool<byte>.Shared.Return(rented);
                }
            }
            using var parsed = JsonDocument.Parse(
                input,
                new JsonDocumentOptions
                {
                    MaxDepth = MaximumParsedDepth,
                    CommentHandling = JsonCommentHandling.Disallow,
                    AllowTrailingCommas = false,
                }
            );
            ValidateInputJsonScalars(schema, parsed.RootElement);
            return ReadParsedDocument(schema, parsed.RootElement);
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
            throw Boundary("JSON input is invalid.", error);
        }
    }

    internal static void ValidateSchema(string schemaJson)
    {
        ArgumentNullException.ThrowIfNull(schemaJson);
        RequireUtf8Limit(schemaJson, MaximumSchemaBytes, "embedded JSON schema");
        _ = ParseSchema(schemaJson);
    }

    /// <summary>
    /// Validates a graph-level function schema and reports whether it contains
    /// a tuple frame, which those functions refuse.
    /// </summary>
    internal static bool FunctionSchemaContainsJsonTuple(string schemaJson)
    {
        ArgumentNullException.ThrowIfNull(schemaJson);
        return ContainsJsonTuple(ParseSchema(schemaJson));
    }

    internal static bool IsOrdinaryFunctionObjectPath(string schemaJson, IReadOnlyList<string> path)
    {
        var current = ParseSchema(schemaJson);
        static bool Ordinary(JsonSchemaNode node) =>
            !node.IsScalar
            && !node.Repeating
            && !node.JsonArrayWrapper
            && !node.JsonAny
            && node.Dynamic is null
            && node.Alternatives.Count == 0;
        foreach (var segment in path)
        {
            if (!Ordinary(current) || current.Child(segment) is not { } child)
            {
                return false;
            }
            current = child;
        }
        return Ordinary(current);
    }

    private static JsonSchemaNode? FunctionPath(
        JsonSchemaNode current,
        IReadOnlyList<string> path,
        bool arrayItem = false
    )
    {
        for (var index = 0; index < path.Count; index++)
        {
            if (
                current.IsScalar
                || (current.Repeating && !(arrayItem && index == 0))
                || current.Child(path[index]) is not { } child
            )
                return null;
            current = child;
        }
        return current;
    }

    internal static bool IsFunctionArrayPath(string schemaJson, IReadOnlyList<string> path) =>
        FunctionPath(ParseSchema(schemaJson), path) is { Repeating: true };

    internal static bool IsFunctionArrayScalarPath(
        string schemaJson,
        IReadOnlyList<string> arrayPath,
        IReadOnlyList<string> fieldPath
    )
    {
        var array = FunctionPath(ParseSchema(schemaJson), arrayPath);
        if (array is not { Repeating: true })
            return false;
        if (fieldPath.Count == 0)
            return array.IsScalar;
        return FunctionPath(array, fieldPath, arrayItem: true)
            is { IsScalar: true, Repeating: false };
    }

    public static string Serialize(string schemaJson, FerruleInstance instance) =>
        SerializeCore(schemaJson, instance, embedded: false, compact: false, static writer =>
            writer.ToText()
        );

    /// <summary>Serializes a generated host result with a versioned embedded schema.</summary>
    public static string SerializeEmbedded(string descriptor, FerruleInstance instance) =>
        SerializeCore(descriptor, instance, embedded: true, compact: false, static writer =>
            writer.ToText()
        );

    /// <summary>Serializes a generated host result as compact JSON without a trailing newline.</summary>
    public static string SerializeEmbeddedCompact(string descriptor, FerruleInstance instance) =>
        SerializeCore(descriptor, instance, embedded: true, compact: true, static writer =>
            writer.ToText()
        );

    /// <summary>
    /// Writes canonical UTF-8 JSON directly in one pass, including the pretty
    /// layout's final newline, and applies the output byte limit before any
    /// route materializes the returned array or string.
    /// </summary>
    private static T SerializeCore<T>(
        string schemaJson,
        FerruleInstance instance,
        bool embedded,
        bool compact,
        Func<CanonicalJsonWriter, T> finish
    )
    {
        ArgumentNullException.ThrowIfNull(schemaJson);
        ArgumentNullException.ThrowIfNull(instance);
        if (!embedded || !PreparedEmbeddedSchemas.TryGetValue(schemaJson, out var schema))
        {
            RequireUtf8Limit(schemaJson, MaximumSchemaBytes, "embedded JSON schema");
            schema = PreparedSchema(schemaJson, embedded);
        }
        try
        {
            using var writer = new CanonicalJsonWriter(compact: compact, usePool: true);
            var budget = new NodeBudget();
            if (instance is FerruleRepeated repeated && !schema.Repeating)
            {
                if (schema.JsonTuple is not null)
                {
                    throw TupleRootRows(schema);
                }
                budget.Visit(0);
                writer.WriteStartArray();
                foreach (var item in repeated.Items)
                {
                    WriteSingleNode(writer, schema, item, budget, 1);
                }

                writer.WriteEndArray();
            }
            else
            {
                WriteNode(writer, schema, instance, budget, 0);
            }

            writer.FinishDocument();
            var outputBytes = writer.WrittenCount;
            if (outputBytes > MaximumDocumentBytes)
            {
                throw Boundary(
                    $"JSON output is {outputBytes} bytes; maximum is {MaximumDocumentBytes}."
                );
            }

            return finish(writer);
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
                        or EncoderFallbackException
            )
        {
            throw Boundary("JSON output is invalid.", error);
        }
    }

    public static byte[] SerializeBytes(string schemaJson, FerruleInstance instance) =>
        SerializeCore(schemaJson, instance, embedded: false, compact: false, static writer =>
            writer.ToBytes()
        );

    /// <summary>Serializes a generated host result as UTF-8 bytes.</summary>
    public static byte[] SerializeEmbeddedBytes(string descriptor, FerruleInstance instance) =>
        SerializeCore(descriptor, instance, embedded: true, compact: false, static writer =>
            writer.ToBytes()
        );

    /// <summary>Serializes a generated host result as compact UTF-8 bytes without a newline or BOM.</summary>
    public static byte[] SerializeEmbeddedCompactBytes(
        string descriptor,
        FerruleInstance instance
    ) =>
        SerializeCore(descriptor, instance, embedded: true, compact: true, static writer =>
            writer.ToBytes()
        );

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

    private static FerruleRuntimeException Shape(string name, string expected, string found) =>
        Boundary($"JSON field '{name}' expected {expected}, got {found}.");

    private static FerruleRuntimeException Boundary(string message) =>
        new(FerruleRuntimeError.JsonBoundary, message, detail: message);

    private static FerruleRuntimeException Boundary(string message, Exception innerException) =>
        new(FerruleRuntimeError.JsonBoundary, message, innerException, detail: message);

    private static string ScalarName(JsonScalarType scalar) =>
        scalar switch
        {
            JsonScalarType.String => "string",
            JsonScalarType.Int64 => "integer",
            JsonScalarType.Double => "number",
            JsonScalarType.Bool => "bool",
            _ => "scalar",
        };

    private static string ScalarName(JsonScalarDomain domain) =>
        IsSingleScalar(domain) ? ScalarName(SingleScalar(domain)) : "declared scalar union";

    private static JsonScalarType SingleScalar(JsonScalarDomain domain) =>
        domain switch
        {
            JsonScalarDomain.String => JsonScalarType.String,
            JsonScalarDomain.Int64 => JsonScalarType.Int64,
            JsonScalarDomain.Double => JsonScalarType.Double,
            JsonScalarDomain.Bool => JsonScalarType.Bool,
            _ => throw Boundary("Embedded JSON schema scalar domain is invalid."),
        };

    private static JsonScalarDomain? ValueDomain(FerruleValueKind kind) =>
        kind switch
        {
            FerruleValueKind.String => JsonScalarDomain.String,
            FerruleValueKind.Int64 => JsonScalarDomain.Int64,
            FerruleValueKind.Double => JsonScalarDomain.Double,
            FerruleValueKind.Bool => JsonScalarDomain.Bool,
            _ => null,
        };

    private static bool IsSingleScalar(JsonScalarDomain domain)
    {
        var bits = (int)domain;
        return bits != 0 && (bits & (bits - 1)) == 0;
    }

    private static bool IsStringIntUnion(JsonScalarDomain domain) =>
        domain == (JsonScalarDomain.String | JsonScalarDomain.Int64);

    private static bool IsStringFloatUnion(JsonScalarDomain domain) =>
        domain == (JsonScalarDomain.String | JsonScalarDomain.Double);

    private static bool NumericRangeContains(
        JsonSchemaNode schema,
        JsonNumericRange range,
        FerruleValue value
    ) =>
        (
            value.Kind == FerruleValueKind.String
            && (
                (IsStringIntUnion(schema.ScalarDomain) && range is JsonIntegerRange)
                || (IsStringFloatUnion(schema.ScalarDomain) && range is JsonNumberRange)
            )
        ) || range.Contains(value);

    private static string InstanceKind(FerruleInstance instance) =>
        instance switch
        {
            FerruleScalar scalar => scalar.Value.Kind.ToString(),
            FerruleGroup => "object",
            FerruleRepeated => "array",
            FerruleMappedSequence => "mapped sequence",
            FerruleDocumentSet => "document set",
            _ => "unknown",
        };

    private enum JsonScalarType
    {
        String,
        Int64,
        Double,
        Bool,
    }

    [Flags]
    private enum JsonScalarDomain
    {
        None = 0,
        String = 1 << 0,
        Int64 = 1 << 1,
        Double = 1 << 2,
        Bool = 1 << 3,
    }

    private sealed record JsonProperty(string Name, JsonElement Value);

    private sealed record OutputProperty(JsonSchemaNode Schema, FerruleInstance Value);

    private sealed record JsonConstraint(
        string Member,
        string Type,
        JsonElement Expected,
        double? ExpectedFloat
    );

    private sealed record JsonAlternative(
        string Name,
        IReadOnlyList<string> Members,
        IReadOnlyList<string> Required,
        IReadOnlyList<JsonConstraint> Constraints
    );

    private abstract record JsonNumericRange
    {
        public abstract bool Contains(FerruleValue value);
    }

    private sealed record JsonIntegerRange(long? Minimum, long? Maximum) : JsonNumericRange
    {
        public override bool Contains(FerruleValue value) =>
            value.Kind == FerruleValueKind.Int64
            && (Minimum is null || value.Int64Value >= Minimum)
            && (Maximum is null || value.Int64Value <= Maximum);
    }

    private sealed record JsonNumberBound(double Value, bool Exclusive);

    private sealed record JsonNumberRange(JsonNumberBound? Minimum, JsonNumberBound? Maximum)
        : JsonNumericRange
    {
        public override bool Contains(FerruleValue value)
        {
            if (value.Kind != FerruleValueKind.Double || !double.IsFinite(value.DoubleValue))
            {
                return false;
            }
            var number = value.DoubleValue;
            return (
                    Minimum is null
                    || number > Minimum.Value
                    || !Minimum.Exclusive && number == Minimum.Value
                )
                && (
                    Maximum is null
                    || number < Maximum.Value
                    || !Maximum.Exclusive && number == Maximum.Value
                );
        }
    }

    private sealed record JsonItemCountRange(ulong Minimum, ulong? Maximum)
    {
        public bool Contains(int count)
        {
            var value = (ulong)count;
            return value >= Minimum && (Maximum is null || value <= Maximum);
        }
    }

    private sealed record JsonStringLengthRange(ulong Minimum, ulong? Maximum)
    {
        public bool Contains(string name, string value)
        {
            ulong count = 0;
            var remaining = value.AsSpan();
            while (!remaining.IsEmpty)
            {
                var status = Rune.DecodeFromUtf16(remaining, out _, out var charsConsumed);
                if (status != OperationStatus.Done)
                {
                    throw Boundary($"JSON string '{name}' contains an unpaired UTF-16 surrogate.");
                }
                count = checked(count + 1);
                remaining = remaining[charsConsumed..];
            }
            return count >= Minimum && (Maximum is null || count <= Maximum);
        }
    }

    private sealed record JsonPatternAlternative(
        IReadOnlyList<string> Sources,
        IReadOnlyList<FerruleJsonPattern> Terms
    );

    private sealed record JsonPatternConstraints(IReadOnlyList<JsonPatternAlternative> AnyOf)
    {
        public bool IsMatch(string value, ref ulong remainingWork)
        {
            foreach (var alternative in AnyOf)
            {
                var matches = true;
                foreach (var pattern in alternative.Terms)
                {
                    if (!pattern.IsMatch(value, ref remainingWork))
                    {
                        matches = false;
                        break;
                    }
                }
                if (matches)
                {
                    return true;
                }
            }
            return false;
        }
    }

    private sealed class JsonPatternSchemaContext
    {
        private readonly Dictionary<string, FerruleJsonPattern> _compiled = new(
            StringComparer.Ordinal
        );
        private int _sourceBytes;
        private int _instructions;
        private ulong _remainingFixedPatternWork = FerruleJsonPattern.MaximumBoundaryWork;

        public FerruleJsonPattern GetOrCompile(string nodeName, string source)
        {
            if (_compiled.TryGetValue(source, out var existing))
            {
                return existing;
            }
            if (_compiled.Count == MaximumDistinctJsonPatterns)
            {
                throw Boundary(
                    $"Embedded JSON schema exceeds the {MaximumDistinctJsonPatterns}-distinct-pattern limit at node '{nodeName}'."
                );
            }

            var compiled = FerruleJsonPattern.Compile(source);
            _sourceBytes = checked(_sourceBytes + StrictUtf8.GetByteCount(source));
            _instructions = checked(_instructions + compiled.InstructionCount);
            if (_sourceBytes > MaximumJsonPatternSourceBytes)
            {
                throw Boundary(
                    $"Embedded JSON schema JSON pattern sources exceed the {MaximumJsonPatternSourceBytes}-byte limit."
                );
            }
            if (_instructions > MaximumJsonPatternInstructions)
            {
                throw Boundary(
                    $"Embedded JSON schema JSON patterns exceed the {MaximumJsonPatternInstructions}-instruction limit."
                );
            }

            _compiled.Add(source, compiled);
            return compiled;
        }

        public bool FixedMatches(JsonPatternConstraints constraints, string value) =>
            constraints.IsMatch(value, ref _remainingFixedPatternWork);

        public bool FixedMatches(JsonPatternPropertyNames selectors, string value) =>
            selectors.IsMatch(value, ref _remainingFixedPatternWork);
    }

    private sealed class NodeBudget
    {
        private readonly PatternWorkBudget _patternWork;
        private readonly bool _outputNormalizedNumbers;
        private int _recursiveReferences;
        private bool _fatalTraversalLimit;
        private NodeBudget? _matcher;
        private NodeBudget? _outputMatcher;

        public NodeBudget()
            : this(new PatternWorkBudget(), false) { }

        private NodeBudget(PatternWorkBudget patternWork, bool outputNormalizedNumbers)
        {
            _patternWork = patternWork;
            _outputNormalizedNumbers = outputNormalizedNumbers;
        }

        public bool OutputNormalizedNumbers => _outputNormalizedNumbers;

        public bool HasFatalLimit => _fatalTraversalLimit || _patternWork.HasFatalLimit;

        public NodeBudget Matcher() =>
            _matcher ??= new NodeBudget(_patternWork, _outputNormalizedNumbers);

        public NodeBudget OutputMatcher() => _outputMatcher ??= new NodeBudget(_patternWork, true);

        public void MarkFatalTraversalLimit()
        {
            _fatalTraversalLimit = true;
        }

        public void EnterRecursiveReference()
        {
            if (_recursiveReferences >= MaximumRecursiveReferences)
            {
                _fatalTraversalLimit = true;
                throw Boundary(
                    $"JSON recursive references exceed the {MaximumRecursiveReferences}-level limit."
                );
            }
            _recursiveReferences++;
        }

        public void ExitRecursiveReference()
        {
            _recursiveReferences--;
        }

        public void Visit(int depth)
        {
            if (depth > MaximumDepth)
            {
                _fatalTraversalLimit = true;
                throw Boundary($"JSON nesting exceeds the {MaximumDepth}-level limit.");
            }
        }

        public bool Matches(JsonPatternConstraints constraints, string value) =>
            _patternWork.Matches(constraints, value);

        public bool Matches(FerruleJsonPattern pattern, string value) =>
            _patternWork.Matches(pattern, value);
    }

    private sealed class PatternWorkBudget
    {
        private ulong _remaining = FerruleJsonPattern.MaximumBoundaryWork;

        public bool HasFatalLimit { get; private set; }

        public bool Matches(JsonPatternConstraints constraints, string value)
        {
            try
            {
                return constraints.IsMatch(value, ref _remaining);
            }
            catch (FerruleRuntimeException)
            {
                HasFatalLimit = true;
                throw;
            }
        }

        public bool Matches(FerruleJsonPattern pattern, string value)
        {
            try
            {
                return pattern.IsMatch(value, ref _remaining);
            }
            catch (FerruleRuntimeException)
            {
                HasFatalLimit = true;
                throw;
            }
        }
    }
}
