using System.Buffers;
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
