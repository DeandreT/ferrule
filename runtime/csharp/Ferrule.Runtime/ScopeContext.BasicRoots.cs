using System.Collections.ObjectModel;

namespace Ferrule.Runtime;

public enum FerruleBasicSourceBridgeErrorKind
{
    RegistryMismatch,
    InvalidDeclarationWitness,
    UnsupportedBasicContext,
    PairedMetadataLimit,
    PairedMetadataArithmeticOverflow,
    LegacyPositionRange,
    InvalidCohortWitness,
    DuplicatePhaseCandidate,
    UnsupportedPrimaryFailureContext,
}

public enum FerruleBasicSourceBridgeComponent
{
    MetadataSlots,
    LegacyFrames,
    CanonicalPaths,
    PathSegments,
    RecursionDepth,
    ActiveFrames,
    WalkContexts,
    RootProjection,
    PhaseInput,
    MetadataBytes,
}

public sealed class FerruleBasicSourceBridgeException : Exception
{
    internal FerruleBasicSourceBridgeException(
        FerruleBasicSourceBridgeErrorKind error,
        FerruleBasicSourceBridgeComponent? component = null,
        nuint? used = null,
        nuint? requested = null,
        nuint? maximum = null,
        nuint? inputOrdinal = null,
        nuint? candidateOrdinal = null,
        nuint? declarationIndex = null,
        nuint? declaredCount = null,
        FerruleOwnedSourceInstanceKind? found = null
    )
        : base("basic source bridge refused")
    {
        Error = error;
        Component = component;
        Used = used;
        Requested = requested;
        Maximum = maximum;
        InputOrdinal = inputOrdinal;
        CandidateOrdinal = candidateOrdinal;
        DeclarationIndex = declarationIndex;
        DeclaredCount = declaredCount;
        Found = found;
    }

    public FerruleBasicSourceBridgeErrorKind Error { get; }
    public FerruleBasicSourceBridgeComponent? Component { get; }
    public nuint? Used { get; }
    public nuint? Requested { get; }
    public nuint? Maximum { get; }
    public nuint? InputOrdinal { get; }
    public nuint? CandidateOrdinal { get; }
    public nuint? DeclarationIndex { get; }
    public nuint? DeclaredCount { get; }
    public FerruleOwnedSourceInstanceKind? Found { get; }
}

internal static class BasicSourceAccounting
{
    internal static FerruleBasicSourceBridgeException Overflow() =>
        new(
            FerruleBasicSourceBridgeErrorKind.PairedMetadataArithmeticOverflow,
            FerruleBasicSourceBridgeComponent.MetadataSlots
        );

    internal static nuint Add(nuint left, nuint right)
    {
        if (right > nuint.MaxValue - left)
            throw Overflow();
        return left + right;
    }

    internal static nuint Multiply(nuint left, nuint right)
    {
        if (left != 0 && right > nuint.MaxValue / left)
            throw Overflow();
        return left * right;
    }

    internal static nuint ThreeSets(nuint maximum) => Multiply(3, maximum);

    internal static void Limit(
        nuint used,
        nuint requested,
        nuint maximum,
        FerruleBasicSourceBridgeComponent component
    )
    {
        if (Add(used, requested) > maximum)
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.PairedMetadataLimit,
                component,
                used,
                requested,
                maximum
            );
    }

    internal static int ArrayLength(nuint count)
    {
        if (count > (nuint)Array.MaxLength)
            throw Overflow();
        return (int)count;
    }

    internal static nuint LegacyFrames(FerruleOwnedSourceLimits limits) =>
        Add(Add(Multiply(2, limits.MaxActiveFrames), Multiply(2, limits.MaxPathSegments)), 4);

    internal static nuint Recursion(FerruleOwnedSourceLimits limits) =>
        Add(Add(limits.MaxActiveFrames, limits.MaxPathSegments), 1);

    internal static nuint Maximum(FerruleOwnedSourceLimits limits, bool fullPhase)
    {
        var k = fullPhase ? ThreeSets(limits.MaxWalkContexts) : limits.MaxWalkContexts;
        var f = limits.MaxActiveFrames;
        var s = limits.MaxPathSegments;
        var r = limits.MaxRoots;
        var wf = Multiply(k, f);
        var af = Add(wf, Multiply(2, f));
        var fs = Multiply(af, s);
        var tasks = Multiply(2, Add(f, 1));
        var rr = Multiply(2, r);
        var d = Add(Multiply(2, s), 2);
        var core = Add(Add(Add(Add(Add(Add(rr, 1), af), fs), tasks), k), d);
        var csharpCore = Add(Add(Add(Add(core, Multiply(2, k)), f), Multiply(f, s)), tasks);
        var l = LegacyFrames(limits);
        var a = Recursion(limits);
        var n = Add(k, 1);
        var bl = Multiply(n, l);
        var bo = bl;
        var bp = Multiply(bo, s);
        var lc = Multiply(n, f);
        var lp = Multiply(lc, Add(s, 1));
        var bt = Multiply(5, r);
        var q = Multiply(Multiply(Multiply(2, a), Add(Add(l, f), 2)), Add(s, 2));
        var bc = Multiply(2, n);
        var m = Add(Add(Add(Add(Add(Add(Add(bl, bo), bp), lc), lp), bt), q), bc);
        var j = Add(Add(Add(k, 1), Multiply(4, n)), Add(a, 4));
        var result = Add(Add(Add(csharpCore, m), d), Multiply(2, m));
        if (fullPhase)
            result = Add(Add(result, Multiply(2, limits.MaxWalkContexts)), 5);
        return Add(result, j);
    }

    internal static void Charge(OwnedCounter slots, nuint count)
    {
        try
        {
            slots.Charge(count);
        }
        catch (FerruleOwnedSourceException e)
            when (e.LimitKind == FerruleOwnedSourceLimitKind.MetadataSlots)
        {
            if (e.Error == FerruleOwnedSourceErrorKind.MetadataArithmeticOverflow)
                throw Overflow();
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.PairedMetadataLimit,
                FerruleBasicSourceBridgeComponent.MetadataSlots,
                e.Used,
                e.Requested,
                e.Maximum
            );
        }
    }
}

internal readonly struct BasicSourceBudget
{
    internal BasicSourceBudget(FerruleOwnedSourceLimits limits, nuint maximum)
    {
        Slots = new OwnedCounter(maximum, FerruleOwnedSourceLimitKind.MetadataSlots);
        Bytes = new OwnedCounter(
            limits.MaxMetadataBytes,
            FerruleOwnedSourceLimitKind.MetadataBytes
        );
        Phase = true;
    }

    internal BasicSourceBudget(FerruleOwnedSourceLimits limits, bool phase)
    {
        Slots = new OwnedCounter(
            BasicSourceAccounting.Maximum(limits, phase),
            FerruleOwnedSourceLimitKind.MetadataSlots
        );
        Bytes = new OwnedCounter(
            limits.MaxMetadataBytes,
            FerruleOwnedSourceLimitKind.MetadataBytes
        );
        Phase = phase;
    }

    internal OwnedCounter Slots { get; }
    internal OwnedCounter Bytes { get; }
    internal bool Phase { get; }

    internal void Charge(nuint slots) => BasicSourceAccounting.Charge(Slots, slots);

    internal void Release(nuint slots) => Slots.Release(slots);

    internal void Path(IReadOnlyList<string> path) => Text(OwnedSourceAccounting.PathText(path));

    internal void Text(nuint bytes)
    {
        if (!Phase)
        {
            Bytes.Charge(bytes);
            return;
        }
        try
        {
            Bytes.Charge(bytes);
        }
        catch (FerruleOwnedSourceException e)
            when (e.LimitKind == FerruleOwnedSourceLimitKind.MetadataBytes)
        {
            if (e.Error == FerruleOwnedSourceErrorKind.MetadataArithmeticOverflow)
                throw BasicSourceAccounting.Overflow();
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.PairedMetadataLimit,
                FerruleBasicSourceBridgeComponent.MetadataBytes,
                e.Used,
                e.Requested,
                e.Maximum
            );
        }
    }
}

internal enum BasicOriginKind
{
    Ordinary,
    GroupWrapper,
    GroupMembers,
}

internal readonly record struct BasicFrameOrigin(
    int OwnerKey,
    IReadOnlyList<string> Canonical,
    nuint? RawOrdinal = null,
    bool Projection = false,
    BasicOriginKind Kind = BasicOriginKind.Ordinary,
    string? WrapperField = null,
    int GroupCollection = -1
);

internal readonly record struct BasicOccurrenceCursor(
    int OwnedSlot,
    int LegacySlot,
    int OwnerKey,
    IReadOnlyList<string> Canonical,
    nuint RawOrdinal
);

/// <summary>Static roots for the paired basic source view; limits are supplied by the caller.</summary>
public sealed class FerruleBasicSourceRoots
{
    private readonly FerruleOwnedSourceRoots _owned;
    private readonly FerruleGroup _projection;
    private readonly int[] _supplied;
    private readonly int[] _unique;
    private readonly nuint _retainedSlots;

    private FerruleBasicSourceRoots(
        FerruleOwnedSourceRoots owned,
        FerruleGroup projection,
        int[] supplied,
        int[] unique,
        nuint retainedSlots,
        IFerruleDynamicSourceLoader? dynamicSourceLoader = null
    )
    {
        _owned = owned;
        _projection = projection;
        _supplied = supplied;
        _unique = unique;
        _retainedSlots = retainedSlots;
        DynamicSourceLoader = dynamicSourceLoader;
    }

    /// <summary>The host boundary owned dynamic loading scopes request documents from.</summary>
    internal IFerruleDynamicSourceLoader? DynamicSourceLoader { get; }

    /// <summary>These roots with a host loader for owned dynamic loading scopes.
    /// Generated mappings never access a filesystem or cache documents.</summary>
    public FerruleBasicSourceRoots WithDynamicSourceLoader(IFerruleDynamicSourceLoader loader)
    {
        ArgumentNullException.ThrowIfNull(loader);
        return new(_owned, _projection, _supplied, _unique, _retainedSlots, loader);
    }

    internal FerruleOwnedSourceRoots OwnedRoots => _owned;
    internal FerruleGroup Projection => _projection;
    internal FerruleOwnedSourceLimits Limits => _owned.Limits;
    internal int SuppliedCount => _supplied.Length;

    internal int SuppliedIndex(int index) => _supplied[index];

    internal int UniqueCount => _unique.Length;

    internal int UniqueIndex(int index) => _unique[index];

    public static FerruleBasicSourceRoots Create(
        FerruleInstance primary,
        IReadOnlyList<FerruleDeclaredNamedSourceRoot> declared,
        FerruleOwnedSourceLimits limits
    )
    {
        ArgumentNullException.ThrowIfNull(primary);
        ArgumentNullException.ThrowIfNull(declared);
        try
        {
            // Preserve the direct-core arithmetic precedence before new bridge derivation.
            _ = OwnedSourceAccounting.CSharpSlots(limits);
            var budget = new BasicSourceBudget(limits, false);
            var count = OwnedSourceAccounting.Add(
                (nuint)declared.Count,
                1,
                FerruleOwnedSourceLimitKind.Roots
            );
            OwnedSourceAccounting.Limit(
                0,
                count,
                limits.MaxRoots,
                FerruleOwnedSourceLimitKind.Roots
            );
            budget.Charge(count); // owned immutable binding cells and its roots descriptor
            var owned = FerruleOwnedSourceRoots.Create(primary, declared, limits);
            var suppliedCount = 0;
            var uniqueCount = 0;
            for (var i = 1; (nuint)i < owned.RegistryCount; i++)
            {
                if (owned.Instance(i) is null)
                    continue;
                suppliedCount++;
                var first = true;
                for (var j = 1; j < i; j++)
                    if (
                        owned.Instance(j) is not null
                        && StringComparer.Ordinal.Equals(owned.Name(j), owned.Name(i))
                    )
                    {
                        first = false;
                        break;
                    }
                if (first)
                    uniqueCount++;
            }
            // All arrays have exact capacities. The temporary fields coexist with
            // the factory snapshot; field objects reuse admitted immutable names.
            budget.Charge((nuint)suppliedCount);
            budget.Charge((nuint)uniqueCount * 2);
            var supplied = new int[suppliedCount];
            var unique = new int[uniqueCount];
            var fields = new FerruleField[uniqueCount];
            var a = 0;
            var u = 0;
            for (var i = 1; (nuint)i < owned.RegistryCount; i++)
            {
                var value = owned.Instance(i);
                if (value is null)
                    continue;
                supplied[a++] = i - 1;
                var first = true;
                for (var j = 0; j < u; j++)
                    if (StringComparer.Ordinal.Equals(owned.Name(unique[j] + 1), owned.Name(i)))
                    {
                        first = false;
                        break;
                    }
                if (!first)
                    continue;
                unique[u] = i - 1;
                budget.Charge(1);
                fields[u++] = new FerruleField(owned.Name(i)!, value);
            }
            var projection = FerruleGroup.FromBasicSourceProjection(
                fields,
                count - 1,
                budget.Slots
            );
            fields = Array.Empty<FerruleField>();
            budget.Release((nuint)uniqueCount); // the sole temporary array is no longer retained
            budget.Charge(1);
            return new FerruleBasicSourceRoots(
                owned,
                projection,
                supplied,
                unique,
                budget.Slots.Used
            );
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

    /// <summary>Checks one supplied list against immutable complete program declarations.</summary>
    /// <remarks>The catalogue names, modes and order must remain immutable for this call;
    /// ReadOnlySpan alone does not guarantee immutability. The supplied Count and each reached
    /// item/accessor are consumed once. Limits cover library metadata, not caller allocations,
    /// source trees, execution time or total process memory.</remarks>
    public static FerruleBasicSourceRoots CreateFromNamedInputs<T, TAccessor>(
        FerruleInstance primary,
        ReadOnlySpan<FerruleBasicNamedSourceDeclaration> catalogue,
        IReadOnlyList<T> supplied,
        TAccessor accessor,
        FerruleOwnedSourceLimits limits
    )
        where TAccessor : struct, IFerruleNamedSourceInputAccessor<T>
    {
        ArgumentNullException.ThrowIfNull(primary);
        ArgumentNullException.ThrowIfNull(supplied);
        var owned = FerruleOwnedSourceRoots.FromNamedInputs(
            primary,
            catalogue,
            supplied,
            accessor,
            limits,
            out var budget
        );
        return FromAdmittedInputs(owned, budget);
    }

    private static FerruleBasicSourceRoots FromAdmittedInputs(
        FerruleOwnedSourceRoots owned,
        BasicSourceBudget budget
    )
    {
        try
        {
            var count = owned.RegistryCount;
            var suppliedCount = 0;
            var uniqueCount = 0;
            for (var i = 1; (nuint)i < owned.RegistryCount; i++)
            {
                if (owned.Instance(i) is null)
                    continue;
                suppliedCount++;
                var first = true;
                for (var j = 1; j < i; j++)
                    if (
                        owned.Instance(j) is not null
                        && StringComparer.Ordinal.Equals(owned.Name(j), owned.Name(i))
                    )
                    {
                        first = false;
                        break;
                    }
                if (first)
                    uniqueCount++;
            }
            // All arrays have exact capacities. The temporary fields coexist with
            // the factory snapshot; field objects reuse admitted immutable names.
            budget.Charge((nuint)suppliedCount);
            budget.Charge((nuint)uniqueCount * 2);
            var supplied = new int[suppliedCount];
            var unique = new int[uniqueCount];
            var fields = new FerruleField[uniqueCount];
            var a = 0;
            var u = 0;
            for (var i = 1; (nuint)i < owned.RegistryCount; i++)
            {
                var value = owned.Instance(i);
                if (value is null)
                    continue;
                supplied[a++] = i - 1;
                var first = true;
                for (var j = 0; j < u; j++)
                    if (StringComparer.Ordinal.Equals(owned.Name(unique[j] + 1), owned.Name(i)))
                    {
                        first = false;
                        break;
                    }
                if (!first)
                    continue;
                unique[u] = i - 1;
                budget.Charge(1);
                fields[u++] = new FerruleField(owned.Name(i)!, value);
            }
            var projection = FerruleGroup.FromBasicSourceProjection(
                fields,
                count - 1,
                budget.Slots
            );
            fields = Array.Empty<FerruleField>();
            budget.Release((nuint)uniqueCount); // the sole temporary array is no longer retained
            budget.Charge(1);
            // Counters stay admitted through allocation but are not part of returned roots.
            var retained = budget.Slots.Used;
            if (retained < 2)
                throw BasicSourceAccounting.Overflow();
            return new FerruleBasicSourceRoots(owned, projection, supplied, unique, retained - 2);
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

    public FerruleBasicScopeContext RootContext(FerruleExecutionContext? execution = null)
    {
        try
        {
            var budget = new BasicSourceBudget(Limits, false);
            Seed(budget, includeRootState: false);
            var legacy = ScopeContext.CreateBasicRoot(
                _owned.Instance(0),
                _projection,
                execution,
                budget
            );
            budget.Charge(3); // two origin cells and one paired view
            var origins = new[]
            {
                new BasicFrameOrigin(-1, Array.Empty<string>(), Projection: true),
                new BasicFrameOrigin(0, Array.Empty<string>()),
            };
            budget.Charge(1);
            var owned = FerruleOwnedScopeContext.CreateRoot(_owned);
            return FerruleBasicScopeContext.Create(
                this,
                legacy,
                owned,
                origins,
                legacyContainers: 1
            );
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

    internal void Seed(BasicSourceBudget budget, bool includeRootState = true)
    {
        budget.Charge(_retainedSlots);
        budget.Text(_owned.RegistryText);
        if (includeRootState)
            budget.Charge(1); // the one shared root filter-map state, never charged from projection slack
    }

    internal int ProjectionKey(string actualField)
    {
        for (var i = 0; i < _unique.Length; i++)
            if (StringComparer.Ordinal.Equals(_owned.Name(_unique[i] + 1), actualField))
                return _unique[i] + 1;
        throw new FerruleBasicSourceBridgeException(
            FerruleBasicSourceBridgeErrorKind.InvalidDeclarationWitness,
            declaredCount: _owned.RegistryCount - 1
        );
    }
}
