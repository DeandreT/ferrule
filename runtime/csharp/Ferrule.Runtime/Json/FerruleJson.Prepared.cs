using System.Buffers;
using System.Runtime.CompilerServices;
using System.Text;
using System.Text.Json;

namespace Ferrule.Runtime;

public static partial class FerruleJson
{
    // Generated mappings pass their schema descriptors as string constants,
    // which the runtime interns, so each descriptor object is prepared once per
    // process and shared by repeated and concurrent calls. The tables compare
    // keys by reference and do not keep them alive: a descriptor built at run
    // time is prepared once per string object and released with it.
    //
    // A prepared schema graph is never modified after BindRecursiveReferences.
    // Every call keeps its own NodeBudget, so depth, recursion and pattern work
    // are accounted per document. Only successful preparations are retained; a
    // rejected schema is parsed again by every call and throws its original
    // error at its original point.
    private static readonly ConditionalWeakTable<string, JsonSchemaNode> PreparedPlainSchemas =
        new();
    private static readonly ConditionalWeakTable<string, JsonSchemaNode> PreparedEmbeddedSchemas =
        new();
    private static readonly ConditionalWeakTable<string, JsonSchemaNode> PreparedFunctionSchemas =
        new();
    private static readonly ConditionalWeakTable<JsonSchemaNode, FastReadPlanHolder> FastReadPlans =
        new();

    private static JsonSchemaNode PreparedSchema(
        string schemaJson,
        bool embedded,
        bool enforceHostLimits = true
    )
    {
        var prepared =
            embedded ? PreparedEmbeddedSchemas
            : enforceHostLimits ? PreparedPlainSchemas
            : PreparedFunctionSchemas;
        if (prepared.TryGetValue(schemaJson, out var schema))
        {
            return schema;
        }

        var parsed = ParseSchema(schemaJson, embedded);
        // A concurrent first call may have prepared the same descriptor; keep
        // the first published graph.
        return prepared.GetValue(schemaJson, _ => parsed);
    }

    private static FastReadPlan? GetFastReadPlan(JsonSchemaNode schema)
    {
        if (FastReadPlans.TryGetValue(schema, out var holder))
        {
            return holder.Plan;
        }
        var compiled = new FastReadPlanHolder(FastReadPlan.TryCompile(schema));
        return FastReadPlans.GetValue(schema, _ => compiled).Plan;
    }

    private sealed class FastReadPlanHolder(FastReadPlan? plan)
    {
        public FastReadPlan? Plan { get; } = plan;
    }

    private sealed class FastReadNode
    {
        public required string Name { get; init; }
        public required byte[] Utf8Name { get; init; }
        public required bool Repeating { get; init; }
        public required JsonNullLayers NullLayers { get; init; }
        public required bool IsScalar { get; init; }
        public required JsonScalarDomain ScalarDomain { get; init; }
        public required FerruleInstance MissingValue { get; init; }
        public FastReadNode[]? Children { get; init; }
        public int[]? RequiredIndices { get; init; }
        public Dictionary<string, int>? ChildIndexByName { get; init; }

        public int FindChildUtf8(ReadOnlySpan<byte> utf8)
        {
            var children = Children!;
            var len = utf8.Length;
            var first = len > 0 ? utf8[0] : (byte)0;
            for (var i = 0; i < children.Length; i++)
            {
                var candidate = children[i].Utf8Name;
                if (
                    candidate.Length == len
                    && (len == 0 || candidate[0] == first)
                    && utf8.SequenceEqual(candidate)
                )
                {
                    return i;
                }
            }
            return -1;
        }

        public int FindChildString(string name)
        {
            if (ChildIndexByName is { } map)
            {
                return map.TryGetValue(name, out var idx) ? idx : -1;
            }
            var children = Children!;
            for (var i = 0; i < children.Length; i++)
            {
                if (string.Equals(children[i].Name, name, StringComparison.Ordinal))
                {
                    return i;
                }
            }
            return -1;
        }
    }

    /// <summary>
    /// Precompiled schema view enabling single-pass <see cref="Utf8JsonReader"/>
    /// parsing directly into <see cref="FerruleInstance"/> without allocating a
    /// <see cref="JsonDocument"/>, property lists, or per-object dictionaries.
    /// Any syntax or validation failure falls back to the general reader path so
    /// error types, messages, and precedence remain unchanged.
    /// </summary>
    private sealed class FastReadPlan
    {
        private readonly FastReadNode _root;

        private FastReadPlan(FastReadNode root)
        {
            _root = root;
        }

        public static FastReadPlan? TryCompile(JsonSchemaNode schema) =>
            TryCompileNode(schema) is { } root ? new FastReadPlan(root) : null;

        private static FastReadNode? TryCompileNode(JsonSchemaNode schema)
        {
            if (
                schema.RecursiveReference is not null
                || schema.JsonArrayWrapper
                || schema.JsonAny
                || schema.JsonTuple is not null
                || schema.Fixed is not null
                || schema.JsonAllowedValues is not null
                || schema.NumericRange is not null
                || schema.JsonMultipleOf is not null
                || schema.StringLengthRange is not null
                || schema.JsonPatterns is not null
                || schema.ItemCountRange is not null
                || schema.JsonContains.Count != 0
                || schema.JsonUniqueItems
                || schema.PropertyCountRange is not null
                || schema.PropertyDependencies.Count != 0
                || schema.DependentSchemas.Count != 0
                || schema.PropertyNames is not null
                || schema.PatternPropertyNames is not null
                || schema.Dynamic is not null
                || schema.Alternatives.Count != 0
                || schema.DuplicateChildren
            )
            {
                return null;
            }

            var nullLayers = schema.NullLayers;
            FerruleInstance missingValue =
                nullLayers.Whole ? FerruleScalar.Null
                : schema.Repeating ? FerruleRepeated.Empty
                : schema.IsScalar ? FerruleScalar.Null
                : FerruleGroup.Empty;

            FastReadNode[]? children = null;
            int[]? requiredIndices = null;
            Dictionary<string, int>? byName = null;
            if (!schema.IsScalar)
            {
                var childCount = schema.Children.Count;
                children = new FastReadNode[childCount];
                for (var i = 0; i < childCount; i++)
                {
                    var compiledChild = TryCompileNode(schema.Children[i]);
                    if (compiledChild is null)
                    {
                        return null;
                    }
                    children[i] = compiledChild;
                }
                if (childCount > 16)
                {
                    byName = new Dictionary<string, int>(childCount, StringComparer.Ordinal);
                    for (var i = 0; i < childCount; i++)
                    {
                        byName[children[i].Name] = i;
                    }
                }
                if (schema.Required.Count != 0)
                {
                    requiredIndices = new int[schema.Required.Count];
                    for (var i = 0; i < schema.Required.Count; i++)
                    {
                        var reqName = schema.Required[i];
                        var found = -1;
                        for (var j = 0; j < childCount; j++)
                        {
                            if (string.Equals(children[j].Name, reqName, StringComparison.Ordinal))
                            {
                                found = j;
                                break;
                            }
                        }
                        if (found < 0)
                        {
                            return null;
                        }
                        requiredIndices[i] = found;
                    }
                }
            }

            return new FastReadNode
            {
                Name = schema.Name,
                Utf8Name = Encoding.UTF8.GetBytes(schema.Name),
                Repeating = schema.Repeating,
                NullLayers = nullLayers,
                IsScalar = schema.IsScalar,
                ScalarDomain = schema.ScalarDomain,
                MissingValue = missingValue,
                Children = children,
                RequiredIndices = requiredIndices,
                ChildIndexByName = byName,
            };
        }

        public bool TryRead(ReadOnlySpan<byte> utf8, out FerruleInstance result)
        {
            var slotBuffer = ArrayPool<FerruleInstance?>.Shared.Rent(64);
            var itemBuffer = ArrayPool<FerruleInstance>.Shared.Rent(64);
            var slotTop = 0;
            var itemTop = 0;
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
                if (!reader.Read())
                {
                    result = null!;
                    return false;
                }

                bool ok;
                if (
                    !_root.Repeating
                    && !_root.IsScalar
                    && reader.TokenType == JsonTokenType.StartArray
                )
                {
                    ok = TryReadArrayItems(
                        ref reader,
                        _root,
                        ref slotBuffer,
                        ref slotTop,
                        ref itemBuffer,
                        ref itemTop,
                        depth: 1,
                        out result
                    );
                }
                else
                {
                    ok = TryReadNode(
                        ref reader,
                        _root,
                        ref slotBuffer,
                        ref slotTop,
                        ref itemBuffer,
                        ref itemTop,
                        depth: 0,
                        out result
                    );
                }

                if (!ok || reader.Read())
                {
                    result = null!;
                    return false;
                }
                return true;
            }
            catch (Exception error)
                when (error
                        is JsonException
                            or InvalidOperationException
                            or FormatException
                            or OverflowException
                )
            {
                result = null!;
                return false;
            }
            finally
            {
                Array.Clear(slotBuffer, 0, slotTop);
                ArrayPool<FerruleInstance?>.Shared.Return(slotBuffer);
                Array.Clear(itemBuffer, 0, itemTop);
                ArrayPool<FerruleInstance>.Shared.Return(itemBuffer);
            }
        }

        private static bool TryReadNode(
            ref Utf8JsonReader reader,
            FastReadNode node,
            ref FerruleInstance?[] slotBuffer,
            ref int slotTop,
            ref FerruleInstance[] itemBuffer,
            ref int itemTop,
            int depth,
            out FerruleInstance result
        )
        {
            if (depth > MaximumDepth)
            {
                result = null!;
                return false;
            }
            if (node.NullLayers.Whole && reader.TokenType == JsonTokenType.Null)
            {
                result = FerruleScalar.JsonNull;
                return true;
            }
            if (node.Repeating)
            {
                if (reader.TokenType != JsonTokenType.StartArray)
                {
                    result = null!;
                    return false;
                }
                return TryReadArrayItems(
                    ref reader,
                    node,
                    ref slotBuffer,
                    ref slotTop,
                    ref itemBuffer,
                    ref itemTop,
                    depth + 1,
                    out result
                );
            }
            return TryReadSingle(
                ref reader,
                node,
                ref slotBuffer,
                ref slotTop,
                ref itemBuffer,
                ref itemTop,
                depth,
                out result
            );
        }

        private static bool TryReadArrayItems(
            ref Utf8JsonReader reader,
            FastReadNode node,
            ref FerruleInstance?[] slotBuffer,
            ref int slotTop,
            ref FerruleInstance[] itemBuffer,
            ref int itemTop,
            int depth,
            out FerruleInstance result
        )
        {
            if (depth > MaximumDepth)
            {
                result = null!;
                return false;
            }
            if (!reader.Read())
            {
                result = null!;
                return false;
            }
            if (reader.TokenType == JsonTokenType.EndArray)
            {
                result = FerruleRepeated.Empty;
                return true;
            }

            var itemBase = itemTop;
            try
            {
                while (true)
                {
                    if (
                        !TryReadSingle(
                            ref reader,
                            node,
                            ref slotBuffer,
                            ref slotTop,
                            ref itemBuffer,
                            ref itemTop,
                            depth,
                            out var item
                        )
                    )
                    {
                        result = null!;
                        return false;
                    }
                    if (itemTop == itemBuffer.Length)
                    {
                        var bigger = ArrayPool<FerruleInstance>.Shared.Rent(itemBuffer.Length * 2);
                        Array.Copy(itemBuffer, bigger, itemTop);
                        Array.Clear(itemBuffer, 0, itemTop);
                        ArrayPool<FerruleInstance>.Shared.Return(itemBuffer);
                        itemBuffer = bigger;
                    }
                    itemBuffer[itemTop++] = item;
                    if (!reader.Read())
                    {
                        result = null!;
                        return false;
                    }
                    if (reader.TokenType == JsonTokenType.EndArray)
                    {
                        var count = itemTop - itemBase;
                        var owned = new FerruleInstance[count];
                        Array.Copy(itemBuffer, itemBase, owned, 0, count);
                        result = FerruleRepeated.FromOwnedItems(owned);
                        return true;
                    }
                }
            }
            finally
            {
                Array.Clear(itemBuffer, itemBase, itemTop - itemBase);
                itemTop = itemBase;
            }
        }

        private static bool TryReadSingle(
            ref Utf8JsonReader reader,
            FastReadNode node,
            ref FerruleInstance?[] slotBuffer,
            ref int slotTop,
            ref FerruleInstance[] itemBuffer,
            ref int itemTop,
            int depth,
            out FerruleInstance result
        )
        {
            if (node.NullLayers.Single && reader.TokenType == JsonTokenType.Null)
            {
                result = FerruleScalar.JsonNull;
                return true;
            }
            if (node.IsScalar)
            {
                return TryReadScalar(ref reader, node, out result);
            }
            if (reader.TokenType != JsonTokenType.StartObject)
            {
                result = null!;
                return false;
            }
            return TryReadObject(
                ref reader,
                node,
                ref slotBuffer,
                ref slotTop,
                ref itemBuffer,
                ref itemTop,
                depth,
                out result
            );
        }

        private static bool TryReadObject(
            ref Utf8JsonReader reader,
            FastReadNode node,
            ref FerruleInstance?[] slotBuffer,
            ref int slotTop,
            ref FerruleInstance[] itemBuffer,
            ref int itemTop,
            int depth,
            out FerruleInstance result
        )
        {
            var children = node.Children!;
            var childCount = children.Length;
            var slotBase = slotTop;
            var nextTop = slotBase + childCount;
            if (nextTop > slotBuffer.Length)
            {
                var bigger = ArrayPool<FerruleInstance?>.Shared.Rent(
                    Math.Max(nextTop, slotBuffer.Length * 2)
                );
                Array.Copy(slotBuffer, bigger, slotTop);
                Array.Clear(slotBuffer, 0, slotTop);
                ArrayPool<FerruleInstance?>.Shared.Return(slotBuffer);
                slotBuffer = bigger;
            }
            slotTop = nextTop;

            try
            {
                while (true)
                {
                    if (!reader.Read())
                    {
                        result = null!;
                        return false;
                    }
                    if (reader.TokenType == JsonTokenType.EndObject)
                    {
                        break;
                    }
                    if (reader.TokenType != JsonTokenType.PropertyName)
                    {
                        result = null!;
                        return false;
                    }

                    int childIndex;
                    if (reader.ValueIsEscaped || reader.HasValueSequence || childCount > 24)
                    {
                        var key = reader.GetString();
                        if (key is null)
                        {
                            result = null!;
                            return false;
                        }
                        childIndex = node.FindChildString(key);
                    }
                    else
                    {
                        childIndex = node.FindChildUtf8(reader.ValueSpan);
                    }

                    if (childIndex < 0 || !reader.Read())
                    {
                        result = null!;
                        return false;
                    }

                    if (
                        !TryReadNode(
                            ref reader,
                            children[childIndex],
                            ref slotBuffer,
                            ref slotTop,
                            ref itemBuffer,
                            ref itemTop,
                            depth + 1,
                            out var value
                        )
                    )
                    {
                        result = null!;
                        return false;
                    }
                    slotBuffer[slotBase + childIndex] = value;
                }

                if (node.RequiredIndices is { } required)
                {
                    for (var i = 0; i < required.Length; i++)
                    {
                        if (slotBuffer[slotBase + required[i]] is null)
                        {
                            result = null!;
                            return false;
                        }
                    }
                }

                if (childCount == 0)
                {
                    result = FerruleGroup.Empty;
                    return true;
                }

                var fields = new FerruleField[childCount];
                for (var i = 0; i < childCount; i++)
                {
                    var child = children[i];
                    fields[i] = new FerruleField(
                        child.Name,
                        slotBuffer[slotBase + i] ?? child.MissingValue
                    );
                }
                result = FerruleGroup.FromOwnedFields(fields, schemaDeclarations: true);
                return true;
            }
            finally
            {
                Array.Clear(slotBuffer, slotBase, childCount);
                slotTop = slotBase;
            }
        }

        private static bool TryReadScalar(
            ref Utf8JsonReader reader,
            FastReadNode node,
            out FerruleInstance result
        )
        {
            var tokenType = reader.TokenType;
            if (tokenType == JsonTokenType.Null && node.NullLayers.Value)
            {
                result = FerruleScalar.JsonNull;
                return true;
            }
            var domain = node.ScalarDomain;
            if (tokenType == JsonTokenType.String && domain.HasFlag(JsonScalarDomain.String))
            {
                if (!reader.ValueIsEscaped && !reader.HasValueSequence && reader.ValueSpan.IsEmpty)
                {
                    result = FerruleScalar.EmptyString;
                    return true;
                }
                var text = reader.GetString() ?? string.Empty;
                result =
                    text.Length == 0
                        ? FerruleScalar.EmptyString
                        : new FerruleScalar(FerruleValue.FromString(text));
                return true;
            }
            if (tokenType == JsonTokenType.Number)
            {
                if (reader.HasValueSequence)
                {
                    result = null!;
                    return false;
                }
                if (!TryParseSerdeNumberUtf8(reader.ValueSpan, out var parsed))
                {
                    result = null!;
                    return false;
                }
                if (domain.HasFlag(JsonScalarDomain.Int64))
                {
                    if (parsed.Kind == SerdeNumberKind.Signed)
                    {
                        result = FerruleScalar.FromInt64(parsed.SignedValue);
                        return true;
                    }
                    if (
                        parsed.Kind == SerdeNumberKind.Unsigned
                        && parsed.UnsignedValue <= long.MaxValue
                    )
                    {
                        result = FerruleScalar.FromInt64((long)parsed.UnsignedValue);
                        return true;
                    }
                }
                if (domain.HasFlag(JsonScalarDomain.Double))
                {
                    if (parsed.Kind == SerdeNumberKind.Signed)
                    {
                        if (!TryExactDouble(parsed.SignedValue, out var converted))
                        {
                            result = null!;
                            return false;
                        }
                        result = new FerruleScalar(FerruleValue.FromDouble(converted));
                        return true;
                    }
                    if (parsed.Kind == SerdeNumberKind.Unsigned)
                    {
                        if (!TryExactDouble(parsed.UnsignedValue, out var converted))
                        {
                            result = null!;
                            return false;
                        }
                        result = new FerruleScalar(FerruleValue.FromDouble(converted));
                        return true;
                    }
                    result = new FerruleScalar(FerruleValue.FromDouble(parsed.FloatValue));
                    return true;
                }
                result = null!;
                return false;
            }
            if (tokenType == JsonTokenType.True && domain.HasFlag(JsonScalarDomain.Bool))
            {
                result = FerruleScalar.True;
                return true;
            }
            if (tokenType == JsonTokenType.False && domain.HasFlag(JsonScalarDomain.Bool))
            {
                result = FerruleScalar.False;
                return true;
            }
            result = null!;
            return false;
        }
    }
}
