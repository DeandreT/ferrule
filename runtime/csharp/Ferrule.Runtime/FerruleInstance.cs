using System.Collections.ObjectModel;
using System.Diagnostics.CodeAnalysis;

namespace Ferrule.Runtime;

/// <summary>A typed Ferrule instance tree node.</summary>
public abstract class FerruleInstance
{
    private protected FerruleInstance() { }
}

public sealed class FerruleScalar : FerruleInstance
{
    internal static readonly FerruleScalar Null = new(FerruleValue.Null);
    internal static readonly FerruleScalar JsonNull = new(FerruleValue.JsonNull);
    internal static readonly FerruleScalar True = new(FerruleValue.FromBoolean(true));
    internal static readonly FerruleScalar False = new(FerruleValue.FromBoolean(false));
    internal static readonly FerruleScalar EmptyString = new(FerruleValue.FromString(string.Empty));
    private static readonly FerruleScalar[] SmallInt64Cache = CreateSmallInt64Cache();

    private static FerruleScalar[] CreateSmallInt64Cache()
    {
        var cache = new FerruleScalar[256];
        for (var i = 0; i < cache.Length; i++)
        {
            cache[i] = new FerruleScalar(FerruleValue.FromInt64(i));
        }
        return cache;
    }

    public FerruleScalar(FerruleValue value)
    {
        Value = value;
    }

    internal static FerruleScalar FromInt64(long value) =>
        (ulong)value < (ulong)SmallInt64Cache.Length
            ? SmallInt64Cache[value]
            : new FerruleScalar(FerruleValue.FromInt64(value));

    internal static FerruleScalar FromValue(FerruleValue value) =>
        value.Kind switch
        {
            FerruleValueKind.Null => Null,
            FerruleValueKind.JsonNull => JsonNull,
            FerruleValueKind.Bool => value.BooleanValue ? True : False,
            FerruleValueKind.Int64 => FromInt64(value.Int64Value),
            FerruleValueKind.String when value.StringValue.Length == 0 => EmptyString,
            _ => new FerruleScalar(value),
        };

    public FerruleValue Value { get; }
}

public sealed class FerruleField
{
    public FerruleField(string name, FerruleInstance value)
    {
        ArgumentNullException.ThrowIfNull(name);
        FerruleUnicode.RequireWellFormed(name, nameof(name));
        Name = name;
        Value = value ?? throw new ArgumentNullException(nameof(value));
    }

    public string Name { get; }

    public FerruleInstance Value { get; }
}

/// <summary>An insertion-ordered group whose public construction requires unique field names.</summary>
public sealed class FerruleGroup : FerruleInstance
{
    private const int SmallGroupThreshold = 24;

    internal static readonly FerruleGroup Empty = new(
        ReadOnlyCollection<FerruleField>.Empty,
        Array.Empty<FerruleField>(),
        null,
        false,
        null,
        null
    );

    private IReadOnlyList<FerruleField>? _fields;
    private readonly FerruleField[]? _array;
    private Dictionary<string, FerruleInstance>? _fieldsByName;
    private readonly bool _schemaDeclarations;
    private readonly FerruleXmlTypeOrigin? _origin;
    private readonly FerruleSourceRowOrigin? _sourceOrigin;

    public FerruleGroup(IEnumerable<FerruleField> fields)
        : this(fields, schemaDeclarations: false) { }

    // Closed native schemas may declare the same field more than once. Their
    // ordered typed slots remain distinct; path lookup resolves the first slot.
    internal static FerruleGroup FromSchemaFields(IEnumerable<FerruleField> fields) =>
        new(fields, schemaDeclarations: true);

    internal static FerruleGroup FromOwnedFields(
        FerruleField[] fields,
        bool schemaDeclarations = false
    ) =>
        fields.Length == 0 && !schemaDeclarations
            ? Empty
            : new(
                fields,
                schemaDeclarations,
                origin: null,
                sourceOrigin: null,
                takeOwnership: true
            );

    internal FerruleGroup RebuildFields(IEnumerable<FerruleField> fields) =>
        new(fields, _schemaDeclarations);

    internal FerruleGroup CloneFields(IEnumerable<FerruleField> fields) =>
        new(fields, _schemaDeclarations, _origin);

    internal FerruleGroup CloneOwnedFields(FerruleField[] fields) =>
        new(fields, _schemaDeclarations, _origin, sourceOrigin: null, takeOwnership: true);

    internal FerruleGroup ExactCloneFields(IEnumerable<FerruleField> fields) =>
        new(fields, _schemaDeclarations, _origin, _sourceOrigin);

    [System.Text.Json.Serialization.JsonIgnore]
    public FerruleSourceRowOrigin? SourceOrigin => _sourceOrigin;

    public FerruleGroup WithSourceOrigin(FerruleSourceRowOrigin origin)
    {
        ArgumentNullException.ThrowIfNull(origin);
        return new(_fields, _array, _fieldsByName, _schemaDeclarations, _origin, origin);
    }

    [System.Text.Json.Serialization.JsonIgnore]
    public FerruleXmlTypeOrigin XmlTypeOrigin => _origin ?? FerruleXmlTypeOrigin.Unknown;

    /// <summary>Attach an actual-reader fact at a trusted host boundary.</summary>
    public FerruleGroup WithXmlTypeOrigin(FerruleXmlTypeOrigin origin)
    {
        ArgumentNullException.ThrowIfNull(origin);
        return new(_fields, _array, _fieldsByName, _schemaDeclarations, origin, _sourceOrigin);
    }

    private FerruleGroup(
        IReadOnlyList<FerruleField>? fields,
        FerruleField[]? array,
        Dictionary<string, FerruleInstance>? fieldsByName,
        bool schemaDeclarations,
        FerruleXmlTypeOrigin? origin,
        FerruleSourceRowOrigin? sourceOrigin
    )
    {
        _fields = fields;
        _array = array;
        _fieldsByName = fieldsByName;
        _schemaDeclarations = schemaDeclarations;
        _origin = origin?.Kind == FerruleXmlTypeOriginKind.Unknown ? null : origin;
        _sourceOrigin = sourceOrigin;
    }

    private FerruleGroup(
        FerruleField[] fields,
        bool schemaDeclarations,
        FerruleXmlTypeOrigin? origin,
        FerruleSourceRowOrigin? sourceOrigin,
        bool takeOwnership
    )
    {
        _schemaDeclarations = schemaDeclarations;
        _origin = origin?.Kind == FerruleXmlTypeOriginKind.Unknown ? null : origin;
        _sourceOrigin = sourceOrigin;
        if (fields.Length == 0)
        {
            _fields = ReadOnlyCollection<FerruleField>.Empty;
            _array = Array.Empty<FerruleField>();
            _fieldsByName = null;
            return;
        }

        FerruleField[] owned = takeOwnership ? fields : new FerruleField[fields.Length];
        if (!takeOwnership)
            Array.Copy(fields, owned, fields.Length);
        InitializeFromOwnedArray(
            owned,
            schemaDeclarations,
            out _fields,
            out _array,
            out _fieldsByName
        );
    }

    private FerruleGroup(
        IEnumerable<FerruleField> fields,
        bool schemaDeclarations,
        FerruleXmlTypeOrigin? origin = null,
        FerruleSourceRowOrigin? sourceOrigin = null
    )
    {
        ArgumentNullException.ThrowIfNull(fields);
        _schemaDeclarations = schemaDeclarations;
        _origin = origin?.Kind == FerruleXmlTypeOriginKind.Unknown ? null : origin;
        _sourceOrigin = sourceOrigin;

        FerruleField[] owned;
        if (fields is FerruleField[] sourceArray)
        {
            if (sourceArray.Length == 0)
            {
                _fields = ReadOnlyCollection<FerruleField>.Empty;
                _array = Array.Empty<FerruleField>();
                _fieldsByName = null;
                return;
            }
            owned = new FerruleField[sourceArray.Length];
            Array.Copy(sourceArray, owned, sourceArray.Length);
        }
        else if (fields is List<FerruleField> sourceList)
        {
            if (sourceList.Count == 0)
            {
                _fields = ReadOnlyCollection<FerruleField>.Empty;
                _array = Array.Empty<FerruleField>();
                _fieldsByName = null;
                return;
            }
            owned = new FerruleField[sourceList.Count];
            sourceList.CopyTo(owned);
        }
        else if (fields is ReadOnlyCollection<FerruleField> sourceReadOnly)
        {
            if (sourceReadOnly.Count == 0)
            {
                _fields = ReadOnlyCollection<FerruleField>.Empty;
                _array = Array.Empty<FerruleField>();
                _fieldsByName = null;
                return;
            }
            owned = new FerruleField[sourceReadOnly.Count];
            sourceReadOnly.CopyTo(owned, 0);
        }
        else
        {
            var ordered = fields.TryGetNonEnumeratedCount(out var hint)
                ? new List<FerruleField>(hint)
                : new List<FerruleField>();
            foreach (var field in fields)
                ordered.Add(field);
            if (ordered.Count == 0)
            {
                _fields = ReadOnlyCollection<FerruleField>.Empty;
                _array = Array.Empty<FerruleField>();
                _fieldsByName = null;
                return;
            }
            owned = ordered.ToArray();
        }

        InitializeFromOwnedArray(
            owned,
            schemaDeclarations,
            out _fields,
            out _array,
            out _fieldsByName
        );
    }

    private static void InitializeFromOwnedArray(
        FerruleField[] owned,
        bool schemaDeclarations,
        out IReadOnlyList<FerruleField>? fields,
        out FerruleField[]? array,
        out Dictionary<string, FerruleInstance>? fieldsByName
    )
    {
        if (schemaDeclarations)
        {
            for (var i = 0; i < owned.Length; i++)
            {
                ArgumentNullException.ThrowIfNull(owned[i]);
            }
            fields = null;
            array = owned;
            fieldsByName = null;
            return;
        }

        if (owned.Length <= SmallGroupThreshold)
        {
            for (var i = 0; i < owned.Length; i++)
            {
                var field = owned[i];
                ArgumentNullException.ThrowIfNull(field);
                var fieldName = field.Name;
                for (var j = 0; j < i; j++)
                {
                    var otherName = owned[j].Name;
                    if (
                        ReferenceEquals(otherName, fieldName)
                        || string.Equals(otherName, fieldName, StringComparison.Ordinal)
                    )
                    {
                        throw new FerruleRuntimeException(
                            FerruleRuntimeError.DuplicateField,
                            $"Ferrule group field '{fieldName}' is duplicated."
                        );
                    }
                }
            }

            fields = null;
            array = owned;
            fieldsByName = null;
            return;
        }

        var byName = new Dictionary<string, FerruleInstance>(owned.Length, StringComparer.Ordinal);
        for (var i = 0; i < owned.Length; i++)
        {
            var field = owned[i];
            ArgumentNullException.ThrowIfNull(field);
            if (!byName.TryAdd(field.Name, field.Value))
            {
                throw new FerruleRuntimeException(
                    FerruleRuntimeError.DuplicateField,
                    $"Ferrule group field '{field.Name}' is duplicated."
                );
            }
        }

        fields = null;
        array = owned;
        fieldsByName = byName;
    }

    // The basic source bridge owns and admits every projection slot. This seam
    // makes one exact immutable snapshot without growing legacy collections.
    internal static FerruleGroup FromBasicSourceProjection(
        ReadOnlySpan<FerruleField> fields,
        nuint maximumFields,
        OwnedCounter slots
    )
    {
        ArgumentNullException.ThrowIfNull(slots);
        var count = (nuint)fields.Length;
        OwnedSourceAccounting.Limit(0, count, maximumFields, FerruleOwnedSourceLimitKind.Roots);
        if (fields.Length > Array.MaxLength)
            throw OwnedSourceAccounting.Overflow(FerruleOwnedSourceLimitKind.MetadataSlots);
        for (var i = 0; i < fields.Length; i++)
        {
            ArgumentNullException.ThrowIfNull(fields[i]);
            for (var j = 0; j < i; j++)
            {
                if (StringComparer.Ordinal.Equals(fields[j].Name, fields[i].Name))
                    throw new FerruleRuntimeException(
                        FerruleRuntimeError.DuplicateField,
                        "Ferrule basic source projection has a duplicate field."
                    );
            }
        }

        // Snapshot slots coexist with the caller's admitted field backing.
        // Both wrappers are admitted before the first allocation as well.
        slots.Charge(
            OwnedSourceAccounting.Add(count, 2, FerruleOwnedSourceLimitKind.MetadataSlots)
        );
        var snapshot = new FerruleField[fields.Length];
        fields.CopyTo(snapshot);
        var view = new ReadOnlyCollection<FerruleField>(snapshot);
        return new FerruleGroup(view, snapshot);
    }

    private FerruleGroup(ReadOnlyCollection<FerruleField> projection, FerruleField[] array)
    {
        _fields = projection;
        _array = array;
        _fieldsByName = null;
        _schemaDeclarations = false;
        _origin = null;
        _sourceOrigin = null;
    }

    internal static FerruleGroup FromBasicGroupWrapper(
        string name,
        FerruleRepeated members,
        BasicGroupPrefixTemplate admission
    )
    {
        admission.ConsumeWrapper();
        var fields = new FerruleField[1];
        fields[0] = new FerruleField(name, members);
        return new FerruleGroup(new ReadOnlyCollection<FerruleField>(fields), fields);
    }

    public IReadOnlyList<FerruleField> Fields =>
        _fields ??= _array is { Length: > 0 } array
            ? new ReadOnlyCollection<FerruleField>(array)
            : ReadOnlyCollection<FerruleField>.Empty;

    public bool TryGetField(string name, [NotNullWhen(true)] out FerruleInstance? value)
    {
        var byName = _fieldsByName;
        if (byName is not null)
            return byName.TryGetValue(name, out value);
        ArgumentNullException.ThrowIfNull(name, "key");
        if (_array is { } array)
        {
            if (array.Length > SmallGroupThreshold)
            {
                byName = BuildLookup(array);
                _fieldsByName = byName;
                return byName.TryGetValue(name, out value);
            }
            for (var i = 0; i < array.Length; i++)
            {
                var field = array[i];
                if (
                    ReferenceEquals(field.Name, name)
                    || string.Equals(field.Name, name, StringComparison.Ordinal)
                )
                {
                    value = field.Value;
                    return true;
                }
            }
        }
        else if (_fields is { } fields)
        {
            for (var i = 0; i < fields.Count; i++)
            {
                var field = fields[i];
                if (
                    ReferenceEquals(field.Name, name)
                    || string.Equals(field.Name, name, StringComparison.Ordinal)
                )
                {
                    value = field.Value;
                    return true;
                }
            }
        }

        value = null;
        return false;
    }

    private static Dictionary<string, FerruleInstance> BuildLookup(FerruleField[] array)
    {
        var lookup = new Dictionary<string, FerruleInstance>(array.Length, StringComparer.Ordinal);
        for (var i = 0; i < array.Length; i++)
        {
            lookup.TryAdd(array[i].Name, array[i].Value);
        }
        return lookup;
    }
}

public sealed class FerruleRepeated : FerruleInstance
{
    internal static readonly FerruleRepeated Empty = new(ReadOnlyCollection<FerruleInstance>.Empty);

    private FerruleRepeated(ReadOnlyCollection<FerruleInstance> admitted)
    {
        Items = admitted;
    }

    internal static FerruleRepeated FromOwnedItems(FerruleInstance[] items)
    {
        if (items.Length == 0)
            return Empty;
        for (var i = 0; i < items.Length; i++)
            ArgumentNullException.ThrowIfNull(items[i]);
        return new FerruleRepeated(new ReadOnlyCollection<FerruleInstance>(items));
    }

    internal static FerruleRepeated FromBasicGroupMembers(
        FerruleInstance[] admitted,
        BasicGroupPrefixTemplate admission
    )
    {
        admission.ConsumeMembers(admitted.Length);
        return new FerruleRepeated(new ReadOnlyCollection<FerruleInstance>(admitted));
    }

    public FerruleRepeated(IEnumerable<FerruleInstance> items)
    {
        Items = InstanceCollection.Copy(items, nameof(items));
    }

    public IReadOnlyList<FerruleInstance> Items { get; }
}

public sealed class FerruleMappedSequence : FerruleInstance
{
    public FerruleMappedSequence(IEnumerable<FerruleInstance> items)
    {
        Items = InstanceCollection.Copy(items, nameof(items));
    }

    public IReadOnlyList<FerruleInstance> Items { get; }
}

public sealed class FerruleDocument
{
    public FerruleDocument(string path, FerruleInstance value, string? resolvedSourcePath = null)
    {
        if (
            string.IsNullOrEmpty(path)
            || resolvedSourcePath is not null && resolvedSourcePath.Length == 0
        )
        {
            throw new FerruleRuntimeException(
                FerruleRuntimeError.InvalidDocumentPath,
                "Ferrule document paths must not be empty."
            );
        }

        if (
            !FerruleUnicode.IsWellFormed(path)
            || resolvedSourcePath is not null && !FerruleUnicode.IsWellFormed(resolvedSourcePath)
        )
        {
            throw new FerruleRuntimeException(
                FerruleRuntimeError.InvalidDocumentPath,
                "Ferrule document paths must contain valid Unicode scalar values."
            );
        }

        ArgumentNullException.ThrowIfNull(value);
        if (value is FerruleDocumentSet)
        {
            throw new FerruleRuntimeException(
                FerruleRuntimeError.NestedDocumentSet,
                "A Ferrule document cannot contain another document set."
            );
        }

        Path = path;
        ResolvedSourcePath = resolvedSourcePath;
        Value = value;
    }

    public string Path { get; }

    public string? ResolvedSourcePath { get; }

    public FerruleInstance Value { get; }
}

public sealed class FerruleDocumentSet : FerruleInstance
{
    private readonly IReadOnlyList<FerruleDocument> _documents;

    public FerruleDocumentSet(IEnumerable<FerruleDocument> documents)
    {
        ArgumentNullException.ThrowIfNull(documents);
        var copy = new List<FerruleDocument>();
        foreach (var document in documents)
        {
            ArgumentNullException.ThrowIfNull(document);
            copy.Add(document);
        }

        _documents = new ReadOnlyCollection<FerruleDocument>(copy);
    }

    public IReadOnlyList<FerruleDocument> Documents => _documents;
}

internal static class InstanceCollection
{
    public static IReadOnlyList<FerruleInstance> Copy(
        IEnumerable<FerruleInstance> items,
        string parameterName
    )
    {
        ArgumentNullException.ThrowIfNull(items, parameterName);
        if (items is List<FerruleInstance> list)
        {
            if (list.Count == 0)
                return ReadOnlyCollection<FerruleInstance>.Empty;
            var array = new FerruleInstance[list.Count];
            for (var i = 0; i < array.Length; i++)
            {
                var item = list[i];
                ArgumentNullException.ThrowIfNull(item);
                array[i] = item;
            }
            return new ReadOnlyCollection<FerruleInstance>(array);
        }
        if (items is FerruleInstance[] sourceArray)
        {
            if (sourceArray.Length == 0)
                return ReadOnlyCollection<FerruleInstance>.Empty;
            var array = new FerruleInstance[sourceArray.Length];
            for (var i = 0; i < array.Length; i++)
            {
                var item = sourceArray[i];
                ArgumentNullException.ThrowIfNull(item);
                array[i] = item;
            }
            return new ReadOnlyCollection<FerruleInstance>(array);
        }
        if (items is ReadOnlyCollection<FerruleInstance> readOnly)
        {
            if (readOnly.Count == 0)
                return ReadOnlyCollection<FerruleInstance>.Empty;
            var array = new FerruleInstance[readOnly.Count];
            for (var i = 0; i < array.Length; i++)
            {
                var item = readOnly[i];
                ArgumentNullException.ThrowIfNull(item);
                array[i] = item;
            }
            return new ReadOnlyCollection<FerruleInstance>(array);
        }

        var copy = items.TryGetNonEnumeratedCount(out var hint)
            ? new List<FerruleInstance>(hint)
            : new List<FerruleInstance>();
        foreach (var item in items)
        {
            ArgumentNullException.ThrowIfNull(item);
            copy.Add(item);
        }
        if (copy.Count == 0)
            return ReadOnlyCollection<FerruleInstance>.Empty;

        return new ReadOnlyCollection<FerruleInstance>(copy);
    }
}
