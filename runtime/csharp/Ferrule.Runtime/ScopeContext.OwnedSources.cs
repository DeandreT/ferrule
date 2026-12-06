using System.Collections.ObjectModel;

namespace Ferrule.Runtime;

/// <summary>An exact static source-owner query; names are never normalized.</summary>
public readonly struct FerruleOwnedSourceOwner
{
    private FerruleOwnedSourceOwner(string name)
    {
        Name = name;
    }

    public static FerruleOwnedSourceOwner Primary => default;

    public static FerruleOwnedSourceOwner Named(string exactName)
    {
        ArgumentNullException.ThrowIfNull(exactName);
        FerruleUnicode.RequireWellFormed(exactName, nameof(exactName));
        return new(exactName);
    }

    public string? Name { get; }
    public bool IsPrimary => Name is null;
}

/// <summary>A declared name and optional supplied immutable instance.</summary>
public sealed class FerruleDeclaredNamedSourceRoot
{
    public FerruleDeclaredNamedSourceRoot(string exactName, FerruleInstance? instance)
    {
        ArgumentNullException.ThrowIfNull(exactName);
        FerruleUnicode.RequireWellFormed(exactName, nameof(exactName));
        Name = exactName;
        Instance = instance;
    }

    public string Name { get; }
    public FerruleInstance? Instance { get; }
}

/// <summary>Host-selected owned-source ceilings. Zero is valid in every unit.</summary>
public readonly record struct FerruleOwnedSourceLimits(
    nuint MaxRoots,
    nuint MaxActiveFrames,
    nuint MaxPathSegments,
    nuint MaxMetadataBytes,
    nuint MaxWalkContexts
)
{
    /// <summary>The interpreter's policy, available to callers of generated mappings.</summary>
    public static FerruleOwnedSourceLimits Default { get; } =
        new(
            MaxRoots: 4_096,
            MaxActiveFrames: 256,
            MaxPathSegments: 256,
            MaxMetadataBytes: 16 * 1024 * 1024,
            MaxWalkContexts: 1_000_000
        );
}

public enum FerruleOwnedSourceErrorKind
{
    InvalidNamedOwner,
    UnknownOwner,
    AmbiguousOwner,
    SourceUnavailable,
    InactiveSourceFrame,
    IncompatibleFramePath,
    UniteratedRepetition,
    UnsupportedSourceKind,
    Traversal,
    InvalidPosition,
    MetadataLimit,
    MetadataArithmeticOverflow,
    MissingRowDocumentPath,
    MissingDocumentPath,
}

public enum FerruleOwnedSourceLimitKind
{
    Roots,
    Frames,
    PathSegments,
    MetadataBytes,
    WalkContexts,
    MetadataSlots,
}

public enum FerruleOwnedSourceInstanceKind
{
    Scalar,
    Group,
    Repeated,
    DocumentSet,
    MappedSequence,
}

public enum FerruleOwnedSourceTraversalKind
{
    CannotTraverse,
    ExpectedScalar,
    MissingInstance,
}

public sealed class FerruleOwnedSourceIdentity
{
    internal FerruleOwnedSourceIdentity(string? name)
    {
        Name = name;
    }

    public bool IsPrimary => Name is null;
    public string? Name { get; }
}

public sealed class FerruleOwnedSourceTraversalException : Exception
{
    internal FerruleOwnedSourceTraversalException(
        FerruleOwnedSourceTraversalKind error,
        IReadOnlyList<string> path,
        nuint? segment,
        FerruleOwnedSourceInstanceKind found
    )
        : base("Owned source traversal failed.")
    {
        Error = error;
        Path = path;
        Segment = segment;
        Found = found;
    }

    public FerruleOwnedSourceTraversalKind Error { get; }
    public IReadOnlyList<string> Path { get; }
    public nuint? Segment { get; }
    public FerruleOwnedSourceInstanceKind Found { get; }
}

public sealed class FerruleOwnedSourceException : Exception
{
    internal FerruleOwnedSourceException(
        FerruleOwnedSourceErrorKind error,
        FerruleOwnedSourceIdentity? owner = null,
        string? requestedName = null,
        IReadOnlyList<int>? declarationIndices = null,
        IReadOnlyList<string>? path = null,
        IReadOnlyList<string>? frame = null,
        IReadOnlyList<string>? collection = null,
        nuint? segment = null,
        FerruleOwnedSourceInstanceKind? found = null,
        nuint? index = null,
        FerruleOwnedSourceLimitKind? limit = null,
        nuint? used = null,
        nuint? requested = null,
        nuint? maximum = null,
        FerruleOwnedSourceTraversalException? cause = null
    )
        : base("Owned source operation failed.", cause)
    {
        Error = error;
        Owner = owner;
        RequestedName = requestedName;
        DeclarationIndices = declarationIndices;
        Path = path;
        Frame = frame;
        Collection = collection;
        Segment = segment;
        FoundInstance = found;
        RequestedIndex = index;
        LimitKind = limit;
        Used = used;
        Requested = requested;
        Maximum = maximum;
    }

    public FerruleOwnedSourceErrorKind Error { get; }
    public FerruleOwnedSourceIdentity? Owner { get; }
    public string? RequestedName { get; }
    public IReadOnlyList<int>? DeclarationIndices { get; }
    public IReadOnlyList<string>? Path { get; }
    public IReadOnlyList<string>? Frame { get; }
    public IReadOnlyList<string>? Collection { get; }
    public nuint? Segment { get; }
    public FerruleOwnedSourceInstanceKind? FoundInstance { get; }
    public nuint? RequestedIndex { get; }
    public FerruleOwnedSourceLimitKind? LimitKind { get; }
    public nuint? Used { get; }
    public nuint? Requested { get; }
    public nuint? Maximum { get; }
}

// Counts are logical metadata slots and UTF-8 payload, never allocator/RSS bytes.
internal static class OwnedSourceAccounting
{
    internal static FerruleOwnedSourceException Overflow(FerruleOwnedSourceLimitKind kind) =>
        new(FerruleOwnedSourceErrorKind.MetadataArithmeticOverflow, limit: kind);

    internal static nuint Add(nuint left, nuint right, FerruleOwnedSourceLimitKind kind)
    {
        if (right > nuint.MaxValue - left)
            throw Overflow(kind);
        return left + right;
    }

    internal static nuint Multiply(nuint left, nuint right)
    {
        if (left != 0 && right > nuint.MaxValue / left)
            throw Overflow(FerruleOwnedSourceLimitKind.MetadataSlots);
        return left * right;
    }

    internal static nuint CoreSlots(FerruleOwnedSourceLimits l)
    {
        var k = FerruleOwnedSourceLimitKind.MetadataSlots;
        var wf = Multiply(l.MaxWalkContexts, l.MaxActiveFrames);
        var af = Add(wf, Multiply(2, l.MaxActiveFrames), k);
        var fs = Multiply(af, l.MaxPathSegments);
        var tasks = Multiply(2, Add(l.MaxActiveFrames, 1, k));
        var rr = Multiply(2, l.MaxRoots);
        var diagnostics = Add(Multiply(2, l.MaxPathSegments), 2, k);
        var total = Add(rr, 1, k);
        total = Add(total, af, k);
        total = Add(total, fs, k);
        total = Add(total, tasks, k);
        total = Add(total, l.MaxWalkContexts, k);
        return Add(total, diagnostics, k);
    }

    internal static nuint CSharpSlots(FerruleOwnedSourceLimits l)
    {
        var k = FerruleOwnedSourceLimitKind.MetadataSlots;
        var total = CoreSlots(l);
        total = Add(total, Multiply(2, l.MaxWalkContexts), k);
        total = Add(total, l.MaxActiveFrames, k);
        total = Add(total, Multiply(l.MaxActiveFrames, l.MaxPathSegments), k);
        return Add(total, Multiply(2, Add(l.MaxActiveFrames, 1, k)), k);
    }

    internal static nuint Tasks(FerruleOwnedSourceLimits l) =>
        Multiply(2, Add(l.MaxActiveFrames, 1, FerruleOwnedSourceLimitKind.MetadataSlots));

    internal static void Limit(
        nuint used,
        nuint requested,
        nuint maximum,
        FerruleOwnedSourceLimitKind kind
    )
    {
        if (Add(used, requested, kind) > maximum)
            throw new FerruleOwnedSourceException(
                FerruleOwnedSourceErrorKind.MetadataLimit,
                limit: kind,
                used: used,
                requested: requested,
                maximum: maximum
            );
    }

    internal static nuint Text(string text)
    {
        // Count without an int-sized encoded buffer or Encoding byte-count overflow.
        FerruleUnicode.RequireWellFormed(text, nameof(text));
        nuint bytes = 0;
        for (var i = 0; i < text.Length; i++)
        {
            var ch = text[i];
            nuint count =
                ch <= 0x7f ? (nuint)1
                : ch <= 0x7ff ? (nuint)2
                : (nuint)3;
            if (char.IsHighSurrogate(ch))
            {
                count = 4;
                i++;
            }
            bytes = Add(bytes, count, FerruleOwnedSourceLimitKind.MetadataBytes);
        }
        return bytes;
    }

    internal static nuint PathText(IReadOnlyList<string> path)
    {
        nuint value = 0;
        for (var i = 0; i < path.Count; i++)
            value = Add(value, Text(path[i]), FerruleOwnedSourceLimitKind.MetadataBytes);
        return value;
    }
}

internal sealed class OwnedCounter
{
    internal OwnedCounter(nuint maximum, FerruleOwnedSourceLimitKind kind)
    {
        Maximum = maximum;
        Kind = kind;
    }

    internal nuint Used { get; private set; }
    internal nuint Maximum { get; }
    internal FerruleOwnedSourceLimitKind Kind { get; }

    internal void Charge(nuint count)
    {
        OwnedSourceAccounting.Limit(Used, count, Maximum, Kind);
        Used = OwnedSourceAccounting.Add(Used, count, Kind);
    }

    internal void Release(nuint count)
    {
        if (count > Used)
            throw OwnedSourceAccounting.Overflow(Kind);
        Used -= count;
    }
}

/// <summary>Immutable metadata snapshot sharing the supplied immutable source trees.</summary>
public sealed class FerruleOwnedSourceRoots
{
    private readonly Binding[] _named;
    private readonly FerruleInstance _primary;

    private readonly record struct Binding(string Name, FerruleInstance? Instance);

    internal FerruleOwnedSourceLimits Limits { get; }
    internal nuint SlotMaximum { get; }
    internal nuint RegistryCount => (nuint)_named.Length + 1;
    private readonly nuint _normalizationBackingSlots;
    internal nuint RegistryStorageCount => RegistryCount + _normalizationBackingSlots;
    internal nuint AmbiguityReservationCount =>
        _normalizationBackingSlots == 0 ? RegistryCount : (nuint)_named.Length;
    internal nuint RegistryText { get; }

    private FerruleOwnedSourceRoots(
        FerruleInstance primary,
        Binding[] named,
        FerruleOwnedSourceLimits limits,
        nuint slots,
        nuint text,
        nuint normalizationBackingSlots = 0
    )
    {
        _primary = primary;
        _named = named;
        Limits = limits;
        SlotMaximum = slots;
        RegistryText = text;
        _normalizationBackingSlots = normalizationBackingSlots;
    }

    public static FerruleOwnedSourceRoots Create(
        FerruleInstance primary,
        IReadOnlyList<FerruleDeclaredNamedSourceRoot> named,
        FerruleOwnedSourceLimits limits
    )
    {
        ArgumentNullException.ThrowIfNull(primary);
        ArgumentNullException.ThrowIfNull(named);
        // All derived products precede registry allocation, even when actual inputs are small.
        var slots = OwnedSourceAccounting.CSharpSlots(limits);
        var roots = OwnedSourceAccounting.Add(
            (nuint)named.Count,
            1,
            FerruleOwnedSourceLimitKind.Roots
        );
        OwnedSourceAccounting.Limit(0, roots, limits.MaxRoots, FerruleOwnedSourceLimitKind.Roots);
        nuint bytes = 0;
        for (var i = 0; i < named.Count; i++)
        {
            ArgumentNullException.ThrowIfNull(named[i]);
            bytes = OwnedSourceAccounting.Add(
                bytes,
                OwnedSourceAccounting.Text(named[i].Name),
                FerruleOwnedSourceLimitKind.MetadataBytes
            );
        }
        OwnedSourceAccounting.Limit(
            0,
            bytes,
            limits.MaxMetadataBytes,
            FerruleOwnedSourceLimitKind.MetadataBytes
        );
        OwnedSourceAccounting.Limit(0, roots, slots, FerruleOwnedSourceLimitKind.MetadataSlots);
        if (named.Count > Array.MaxLength)
            throw OwnedSourceAccounting.Overflow(FerruleOwnedSourceLimitKind.MetadataSlots);
        var copy = new Binding[named.Count];
        for (var i = 0; i < copy.Length; i++)
            copy[i] = new(named[i].Name, named[i].Instance);
        return new(primary, copy, limits, slots, bytes);
    }

    // The final array is the registry table. No intermediate declaration list is made.
    internal static FerruleOwnedSourceRoots FromNamedInputs<T, TAccessor>(
        FerruleInstance primary,
        ReadOnlySpan<FerruleBasicNamedSourceDeclaration> catalogue,
        IReadOnlyList<T> supplied,
        TAccessor accessor,
        FerruleOwnedSourceLimits limits,
        out BasicSourceBudget budget
    )
        where TAccessor : struct, IFerruleNamedSourceInputAccessor<T>
    {
        Binding[] named;
        nuint core,
            text,
            backing;
        try
        {
            var policy = PreflightNamedInputs(catalogue, limits);
            core = policy.Core;
            text = policy.Text;
            backing = policy.Backing;
            budget = new BasicSourceBudget(limits, false);
            budget.Charge(policy.Peak);
            budget.Text(text);
            var length = catalogue.Length;
            named = length == 0 ? Array.Empty<Binding>() : new Binding[length];
            for (var i = 0; i < named.Length; i++)
                named[i] = new(catalogue[i].Name, null);
        }
        catch (FerruleOwnedSourceException e)
        {
            throw FerruleRuntimeException.FromOwnedSource(e);
        }
        catch (FerruleBasicSourceBridgeException e)
        {
            throw FerruleRuntimeException.FromBasicSourceBridge(e);
        }

        // Caller code executes outside ownership lifting, including a caller-thrown typed cause.
        var suppliedCount = supplied.Count;
        if (suppliedCount < 0)
            throw new ArgumentOutOfRangeException(
                nameof(supplied),
                suppliedCount,
                "Count cannot be negative."
            );
        for (var ordinal = 0; ordinal < suppliedCount; ordinal++)
        {
            var item = supplied[ordinal];
            var input = accessor.Read(item);
            try
            {
                var name = input.Name;
                var instance = input.Instance;
                if (name is null || instance is null)
                    throw new ArgumentNullException(nameof(supplied));
                FerruleUnicode.RequireWellFormed(name, nameof(supplied));
                var found = -1;
                for (var i = 0; i < named.Length; i++)
                    if (
                        StringComparer.Ordinal.Equals(named[i].Name, name)
                        && catalogue[i].Mode != FerruleBasicNamedSourceMode.ReservedUnavailable
                    )
                    {
                        found = i;
                        break;
                    }
                if (found < 0)
                {
                    budget.Text(OwnedSourceAccounting.Text(name));
                    throw new FerruleRuntimeException(
                        FerruleRuntimeError.UnexpectedNamedSource,
                        "named source is not declared by this mapping",
                        detail: name
                    );
                }
                if (named[found].Instance is not null)
                    throw new FerruleRuntimeException(
                        FerruleRuntimeError.DuplicateNamedSource,
                        "named source was supplied more than once",
                        detail: named[found].Name
                    );
                named[found] = new(named[found].Name, instance);
            }
            catch (FerruleOwnedSourceException e)
            {
                throw FerruleRuntimeException.FromOwnedSource(e);
            }
            catch (FerruleBasicSourceBridgeException e)
            {
                throw FerruleRuntimeException.FromBasicSourceBridge(e);
            }
        }
        for (var i = 0; i < named.Length; i++)
            if (
                catalogue[i].Mode == FerruleBasicNamedSourceMode.RequiredLegacy
                && named[i].Instance is null
            )
                throw new FerruleRuntimeException(
                    FerruleRuntimeError.MissingNamedSource,
                    "named source is required by this mapping",
                    detail: named[i].Name
                );
        // Only the two counters remain live during the shared projection factory.
        budget.Release(3);
        return new(primary, named, limits, core, text, backing);
    }

    internal readonly record struct NamedInputPreflight(
        nuint Core,
        nuint Paired,
        nuint Text,
        nuint Backing,
        nuint Peak
    );

    // Shared pure policy/catalogue proof. Preserve the typed factory's original
    // order and payloads; no roots, counters, projection or registry is created.
    internal static NamedInputPreflight PreflightNamedInputs(
        ReadOnlySpan<FerruleBasicNamedSourceDeclaration> catalogue,
        FerruleOwnedSourceLimits limits
    )
    {
        var core = OwnedSourceAccounting.CSharpSlots(limits);
        var paired = BasicSourceAccounting.Maximum(limits, false);
        var count = OwnedSourceAccounting.Add(
            (nuint)catalogue.Length,
            1,
            FerruleOwnedSourceLimitKind.Roots
        );
        OwnedSourceAccounting.Limit(0, count, limits.MaxRoots, FerruleOwnedSourceLimitKind.Roots);
        var length = BasicSourceAccounting.ArrayLength((nuint)catalogue.Length);
        var backing = length == 0 ? (nuint)0 : (nuint)1;
        var storage = OwnedSourceAccounting.Add(
            count,
            backing,
            FerruleOwnedSourceLimitKind.MetadataSlots
        );
        // One current value, two counters and two complete error envelopes.
        var peak = OwnedSourceAccounting.Add(storage, 5, FerruleOwnedSourceLimitKind.MetadataSlots);
        OwnedSourceAccounting.Limit(0, peak, core, FerruleOwnedSourceLimitKind.MetadataSlots);
        nuint text = 0;
        for (var i = 0; i < length; i++)
        {
            var declaration = catalogue[i];
            var name = declaration.Name;
            if (name is null)
                throw new ArgumentNullException(nameof(catalogue));
            FerruleUnicode.RequireWellFormed(name, nameof(catalogue));
            if (name.Length == 0)
                throw new FerruleOwnedSourceException(
                    FerruleOwnedSourceErrorKind.InvalidNamedOwner
                );
            if (
                declaration.Mode
                is not (
                    FerruleBasicNamedSourceMode.Optional
                    or FerruleBasicNamedSourceMode.RequiredLegacy
                    or FerruleBasicNamedSourceMode.ReservedUnavailable
                )
            )
                throw new FerruleBasicSourceBridgeException(
                    FerruleBasicSourceBridgeErrorKind.InvalidDeclarationWitness,
                    declarationIndex: (nuint)i,
                    declaredCount: (nuint)length
                );
            for (var j = 0; j < i; j++)
                if (StringComparer.Ordinal.Equals(catalogue[j].Name, name))
                    throw new FerruleBasicSourceBridgeException(
                        FerruleBasicSourceBridgeErrorKind.InvalidDeclarationWitness,
                        declarationIndex: (nuint)i,
                        declaredCount: (nuint)length
                    );
            var size = OwnedSourceAccounting.Text(name);
            OwnedSourceAccounting.Limit(
                text,
                size,
                limits.MaxMetadataBytes,
                FerruleOwnedSourceLimitKind.MetadataBytes
            );
            text = OwnedSourceAccounting.Add(text, size, FerruleOwnedSourceLimitKind.MetadataBytes);
        }
        return new(core, paired, text, backing, peak);
    }

    public FerruleOwnedScopeContext RootContext() => FerruleOwnedScopeContext.CreateRoot(this);

    internal int Resolve(FerruleOwnedSourceOwner owner, OwnedQuery query)
    {
        if (owner.IsPrimary)
            return 0;
        var name = owner.Name!;
        if (name.Length == 0)
            throw new FerruleOwnedSourceException(FerruleOwnedSourceErrorKind.InvalidNamedOwner);
        var found = -1;
        var count = 0;
        for (var i = 0; i < _named.Length; i++)
            if (string.Equals(_named[i].Name, name, StringComparison.Ordinal))
            {
                found = i;
                count++;
            }
        if (count == 0)
            throw query.Error(FerruleOwnedSourceErrorKind.UnknownOwner);
        if (count > 1)
        {
            // Query already reserved every possible matching declaration index.
            var indices = new int[count];
            var target = 0;
            for (var i = 0; i < _named.Length; i++)
                if (string.Equals(_named[i].Name, name, StringComparison.Ordinal))
                    indices[target++] = i;
            throw query.Error(
                FerruleOwnedSourceErrorKind.AmbiguousOwner,
                declarations: Array.AsReadOnly(indices)
            );
        }
        if (_named[found].Instance is null)
            throw query.Error(FerruleOwnedSourceErrorKind.SourceUnavailable);
        return found + 1;
    }

    /// <summary>Like <see cref="Resolve"/>, also returning a declared but unsupplied owner.</summary>
    internal int ResolveDeclared(FerruleOwnedSourceOwner owner, OwnedQuery query, out bool supplied)
    {
        supplied = true;
        if (owner.IsPrimary)
            return 0;
        var name = owner.Name!;
        if (name.Length == 0)
            return Resolve(owner, query);
        var found = -1;
        for (var i = 0; i < _named.Length; i++)
            if (string.Equals(_named[i].Name, name, StringComparison.Ordinal))
            {
                found = i;
                break;
            }
        if (found < 0 || _named[found].Instance is not null)
            return Resolve(owner, query);
        // Ambiguity and empty names keep their exact original refusals.
        for (var i = found + 1; i < _named.Length; i++)
            if (string.Equals(_named[i].Name, name, StringComparison.Ordinal))
                return Resolve(owner, query);
        supplied = false;
        return found + 1;
    }

    internal FerruleInstance Instance(int key) => key == 0 ? _primary : _named[key - 1].Instance!;

    internal FerruleInstance? SuppliedInstance(int key) =>
        key == 0 ? _primary : _named[key - 1].Instance;

    internal string? Name(int key) => key == 0 ? null : _named[key - 1].Name;
}

internal sealed class OwnedQuery
{
    internal OwnedQuery(
        FerruleOwnedScopeContext context,
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path,
        IReadOnlyList<string>? frame
    )
    {
        Roots = context.Roots;
        Owner = owner;
        Slots = new(Roots.SlotMaximum, FerruleOwnedSourceLimitKind.MetadataSlots);
        Bytes = new(Roots.Limits.MaxMetadataBytes, FerruleOwnedSourceLimitKind.MetadataBytes);
        Slots.Charge(Roots.RegistryStorageCount);
        Slots.Charge(1);
        Bytes.Charge(Roots.RegistryText);
        for (var i = 0; i < context.FrameCount; i++)
        {
            var item = context.FrameAt(i);
            Slots.Charge((nuint)item.Path.Count + 1);
            Bytes.Charge(OwnedSourceAccounting.PathText(item.Path));
        }
        CheckPath(path);
        if (frame is not null)
            CheckPath(frame);
        // Query/error/ambiguity reserves precede namespace resolution and diagnostic copies.
        Slots.Charge(Roots.AmbiguityReservationCount);
        Slots.Charge(
            OwnedSourceAccounting.Add(
                OwnedSourceAccounting.Add(
                    (nuint)path.Count,
                    (nuint)(frame?.Count ?? 0),
                    FerruleOwnedSourceLimitKind.MetadataSlots
                ),
                2,
                FerruleOwnedSourceLimitKind.MetadataSlots
            )
        );
        var text = OwnedSourceAccounting.Add(
            OwnedSourceAccounting.PathText(path),
            frame is null ? 0 : OwnedSourceAccounting.PathText(frame),
            FerruleOwnedSourceLimitKind.MetadataBytes
        );
        if (owner.Name is not null)
            text = OwnedSourceAccounting.Add(
                text,
                OwnedSourceAccounting.Text(owner.Name),
                FerruleOwnedSourceLimitKind.MetadataBytes
            );
        Bytes.Charge(text);
        Bytes.Charge(text);
        nuint longest = 0;
        for (var i = 0; i < path.Count; i++)
        {
            var size = OwnedSourceAccounting.Text(path[i]);
            if (size > longest)
                longest = size;
        }
        Bytes.Charge(longest);
    }

    // The basic adapter admits its complete paired registry/current footprint
    // before allocating this query. Query and diagnostic payload reserves use
    // those same per-call counters; no per-view or per-output reset is allowed.
    internal OwnedQuery(
        FerruleOwnedScopeContext context,
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path,
        IReadOnlyList<string>? frame,
        OwnedCounter slots,
        OwnedCounter bytes,
        nuint? legacyPathMaximum = null,
        nuint? canonicalSelectorLength = null
    )
    {
        Roots = context.Roots;
        Owner = owner;
        Slots = slots;
        Bytes = bytes;
        CheckPath(path, legacyPathMaximum);
        if (frame is not null)
            CheckPath(frame);
        if (canonicalSelectorLength.HasValue)
            BasicSourceAccounting.Limit(
                0,
                canonicalSelectorLength.Value,
                Roots.Limits.MaxPathSegments,
                FerruleBasicSourceBridgeComponent.PathSegments
            );
        Slots.Charge(Roots.AmbiguityReservationCount);
        Slots.Charge(
            OwnedSourceAccounting.Add(
                OwnedSourceAccounting.Add(
                    (nuint)path.Count,
                    (nuint)(frame?.Count ?? 0),
                    FerruleOwnedSourceLimitKind.MetadataSlots
                ),
                2,
                FerruleOwnedSourceLimitKind.MetadataSlots
            )
        );
        var text = OwnedSourceAccounting.Add(
            OwnedSourceAccounting.PathText(path),
            frame is null ? 0 : OwnedSourceAccounting.PathText(frame),
            FerruleOwnedSourceLimitKind.MetadataBytes
        );
        if (owner.Name is not null)
            text = OwnedSourceAccounting.Add(
                text,
                OwnedSourceAccounting.Text(owner.Name),
                FerruleOwnedSourceLimitKind.MetadataBytes
            );
        Bytes.Charge(text);
        Bytes.Charge(text);
        nuint longest = 0;
        for (var i = 0; i < path.Count; i++)
        {
            var size = OwnedSourceAccounting.Text(path[i]);
            if (size > longest)
                longest = size;
        }
        Bytes.Charge(longest);
    }

    internal FerruleOwnedSourceRoots Roots { get; }
    internal FerruleOwnedSourceOwner Owner { get; }
    internal OwnedCounter Slots { get; }
    internal OwnedCounter Bytes { get; }

    private void CheckPath(IReadOnlyList<string> path, nuint? maximum = null)
    {
        ArgumentNullException.ThrowIfNull(path);
        OwnedSourceAccounting.Limit(
            0,
            (nuint)path.Count,
            maximum ?? Roots.Limits.MaxPathSegments,
            FerruleOwnedSourceLimitKind.PathSegments
        );
        if (path.Count > Array.MaxLength)
            throw OwnedSourceAccounting.Overflow(FerruleOwnedSourceLimitKind.MetadataSlots);
        for (var i = 0; i < path.Count; i++)
        {
            ArgumentNullException.ThrowIfNull(path[i]);
            FerruleUnicode.RequireWellFormed(path[i], nameof(path));
        }
    }

    internal static IReadOnlyList<string> Copy(IReadOnlyList<string> path)
    {
        var value = new string[path.Count];
        for (var i = 0; i < value.Length; i++)
            value[i] = path[i];
        return Array.AsReadOnly(value);
    }

    internal FerruleOwnedSourceException Error(
        FerruleOwnedSourceErrorKind error,
        IReadOnlyList<string>? path = null,
        IReadOnlyList<string>? frame = null,
        IReadOnlyList<string>? collection = null,
        nuint? segment = null,
        FerruleOwnedSourceInstanceKind? found = null,
        nuint? index = null,
        IReadOnlyList<int>? declarations = null,
        FerruleOwnedSourceTraversalKind? traversal = null
    )
    {
        var copiedPath = path is null ? null : Copy(path);
        var cause = traversal.HasValue
            ? new FerruleOwnedSourceTraversalException(
                traversal.Value,
                copiedPath!,
                segment,
                found!.Value
            )
            : null;
        return new(
            error,
            new FerruleOwnedSourceIdentity(Owner.Name),
            Owner.Name,
            declarations,
            copiedPath,
            frame is null ? null : Copy(frame),
            collection is null ? null : Copy(collection),
            segment,
            found,
            index,
            cause: cause
        );
    }
}

// Bounded storage counts capacity, including old/new arrays during growth.
internal sealed class OwnedBuffer<T>
{
    private T[] _items = Array.Empty<T>();
    private readonly OwnedCounter _slots;
    private readonly nuint _maximum;
    private readonly FerruleOwnedSourceLimitKind _kind;

    internal OwnedBuffer(OwnedCounter slots, nuint maximum, FerruleOwnedSourceLimitKind kind)
    {
        _slots = slots;
        _maximum = maximum;
        _kind = kind;
    }

    internal int Count { get; private set; }
    internal bool NeedsGrowth => Count == _items.Length;
    internal T this[int index]
    {
        get => _items[index];
        set => _items[index] = value;
    }

    internal void Push(T item)
    {
        OwnedSourceAccounting.Limit((nuint)Count, 1, _maximum, _kind);
        if (NeedsGrowth)
        {
            var old = (nuint)_items.Length;
            var desired = old == 0 ? (nuint)1 : OwnedSourceAccounting.Multiply(old, 2);
            var capacity = desired < _maximum ? desired : _maximum;
            if (capacity > (nuint)Array.MaxLength)
                throw OwnedSourceAccounting.Overflow(FerruleOwnedSourceLimitKind.MetadataSlots);
            _slots.Charge(capacity);
            var replacement = new T[(int)capacity];
            Array.Copy(_items, replacement, Count);
            _items = replacement;
            _slots.Release(old);
        }
        _items[Count++] = item;
    }

    internal T Pop()
    {
        var item = _items[--Count];
        _items[Count] = default!;
        // Cleared reusable cells remain charged until their backing storage is released.
        return item;
    }

    internal void ReleaseStorage()
    {
        _slots.Release((nuint)_items.Length);
        _items = Array.Empty<T>();
        Count = 0;
    }

    internal IReadOnlyList<T> Retain() => new Result(_items, Count);

    private sealed class Result(T[] items, int count) : IReadOnlyList<T>
    {
        public int Count => count;
        public T this[int index] =>
            (uint)index < (uint)count
                ? items[index]
                : throw new ArgumentOutOfRangeException(nameof(index));

        public IEnumerator<T> GetEnumerator()
        {
            for (var i = 0; i < count; i++)
                yield return items[i];
        }

        System.Collections.IEnumerator System.Collections.IEnumerable.GetEnumerator() =>
            GetEnumerator();
    }
}
