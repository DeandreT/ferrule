using System.Collections.ObjectModel;
using System.Diagnostics.CodeAnalysis;

namespace Ferrule.Runtime;

/// <summary>
/// Immutable source frames and active collection identities for one scope item.
/// </summary>
public sealed partial class ScopeContext
{
    public FerruleValue ResolveSourceRootXmlTypeEquals(uint node, string identity) =>
        FerruleValue.FromBoolean(FerrulePrimaryRoot.XmlTypeEquals(_primarySource, identity, node));

    public FerruleValue ResolveSourceRootField(uint node, IReadOnlyList<string> path) =>
        FerrulePrimaryRoot.Scalar(_primarySource, path, node);

    public FerruleValue ResolveRequiredSourceRootField(uint node, IReadOnlyList<string> path) =>
        FerrulePrimaryRoot.RequiredScalar(_primarySource, path, node);

    private readonly FerruleInstance _primarySource;
    private readonly IReadOnlyList<FerruleInstance> _frames;
    private IReadOnlyList<FerruleInstance>? _framesView;
    private readonly IReadOnlyList<CollectionIdentity> _collections;
    private readonly FerruleExecutionContext? _executionContext;
    private readonly IFerruleDynamicSourceLoader? _dynamicSourceLoader;
    private readonly FerruleInvocationCounters? _invocationCounters;
    private readonly FerruleFunctions.JsonArrayProjectionState _jsonProjections;

    private ScopeContext(
        FerruleFunctions.JsonArrayProjectionState jsonProjections,
        FerruleInstance primarySource,
        IReadOnlyList<FerruleInstance> frames,
        IReadOnlyList<CollectionIdentity> collections,
        FerruleExecutionContext? executionContext,
        IFerruleDynamicSourceLoader? dynamicSourceLoader = null,
        FerruleFilterMapRunState? filterMapRunState = null,
        FerruleFilterMapBoundary? filterMapBoundary = null,
        int filterMapCallDepth = 0,
        FerruleInvocationCounters? invocationCounters = null
    )
    {
        _primarySource = primarySource;
        ArgumentNullException.ThrowIfNull(jsonProjections);
        // Only actual invocation root factories allocate this state. Requiring
        // it here also covers target-typed new(...) in descendant contexts.
        _jsonProjections = jsonProjections;
        _frames = frames;
        _collections = collections;
        _executionContext = executionContext;
        _dynamicSourceLoader = dynamicSourceLoader;
        _filterMapRunState = filterMapRunState ?? new FerruleFilterMapRunState(executionContext);
        _filterMapBoundary = filterMapBoundary;
        _filterMapCallDepth = filterMapCallDepth;
        _invocationCounters = invocationCounters
            ?? (
                executionContext?.InvocationCounterLimits is { } limits
                    ? new FerruleInvocationCounters(limits.MaximumCount, limits.MaximumTextBytes)
                    : null
            );
    }

    public void RequireInvocationCounters(uint node)
    {
        if (_invocationCounters is null)
            throw new FerruleRuntimeException(
                FerruleRuntimeError.MissingInvocationCounters,
                "invocation counters require explicit host limits",
                node: node
            );
    }

    /// <summary>Shares validated array documents within this main-graph invocation only.</summary>
    public FerruleValue CallJsonArrayProjection(
        uint source,
        string function,
        IReadOnlyList<FerruleValue> arguments
    ) =>
        function switch
        {
            // Generated from the portable scalar catalog (scalar_dispatch test).
            "json_parse_field" => CallJsonParseField(source, arguments),
            "json_parse_object_exists" => CallJsonParseObjectExists(source, arguments),
            "json_parse_array_length" => CallJsonParseArrayLength(source, arguments),
            "json_parse_array_field" => CallJsonParseArrayField(source, arguments),
            _ => FerruleFunctions.Call(function, arguments),
        };

    public FerruleValue CallJsonParseField(uint source, IReadOnlyList<FerruleValue> arguments) =>
        FerruleFunctions.JsonParseField(arguments, _jsonProjections, source);

    public FerruleValue CallJsonParseObjectExists(
        uint source,
        IReadOnlyList<FerruleValue> arguments
    ) => FerruleFunctions.JsonParseObjectExists(arguments, _jsonProjections, source);

    public FerruleValue CallJsonParseArrayLength(
        uint source,
        IReadOnlyList<FerruleValue> arguments
    ) => FerruleFunctions.JsonParseArrayLength(arguments, _jsonProjections, source);

    public FerruleValue CallJsonParseArrayField(
        uint source,
        IReadOnlyList<FerruleValue> arguments
    ) => FerruleFunctions.JsonParseArrayField(arguments, _jsonProjections, source);

    public FerruleValue NextInvocationCounter(
        uint node,
        string key,
        long start,
        long step,
        string? restart
    )
    {
        RequireInvocationCounters(node);
        try
        {
            return FerruleValue.FromInt64(_invocationCounters!.Next(key, start, step, restart));
        }
        catch (FerruleInvocationCounterException error)
        {
            throw new FerruleRuntimeException(
                FerruleRuntimeError.InvocationCounter,
                error.Message,
                error,
                node: node
            );
        }
    }

    public IReadOnlyList<FerruleInstance> Frames =>
        _framesView ??= _frames is FerruleInstance[] array ? Array.AsReadOnly(array) : _frames;

    internal IFerruleDynamicSourceLoader? DynamicSourceLoader => _dynamicSourceLoader;

    /// <summary>Adds the host boundary used to resolve per-driver sources.</summary>
    public ScopeContext WithDynamicSourceLoader(IFerruleDynamicSourceLoader loader)
    {
        ArgumentNullException.ThrowIfNull(loader);
        return new ScopeContext(
            _jsonProjections,
            _primarySource,
            _frames,
            _collections,
            _executionContext,
            loader,
            _filterMapRunState,
            _filterMapBoundary,
            _filterMapCallDepth,
            _invocationCounters
        );
    }

    public static ScopeContext FromSource(
        FerruleInstance source,
        FerruleExecutionContext? executionContext = null
    )
    {
        ArgumentNullException.ThrowIfNull(source);
        return new ScopeContext(
            new FerruleFunctions.JsonArrayProjectionState(),
            source,
            new[] { source },
            Array.Empty<CollectionIdentity>(),
            executionContext
        );
    }

    /// <summary>
    /// Creates a root context with one outer group of named inputs followed by
    /// the primary source. Inner scope items and the primary source therefore
    /// take precedence during ordinary outward fallback.
    /// </summary>
    public static ScopeContext FromSources(
        FerruleInstance source,
        IEnumerable<FerruleField> extraSources,
        FerruleExecutionContext? executionContext = null
    )
    {
        ArgumentNullException.ThrowIfNull(source);
        ArgumentNullException.ThrowIfNull(extraSources);
        var extras = new FerruleGroup(extraSources);
        return new ScopeContext(
            new FerruleFunctions.JsonArrayProjectionState(),
            source,
            new FerruleInstance[] { extras, source },
            Array.Empty<CollectionIdentity>(),
            executionContext
        );
    }

    /// <summary>Returns one exact host value or a typed missing-context error.</summary>
    public FerruleValue ResolveRuntimeValue(FerruleRuntimeValue value)
    {
        var resolved = _executionContext?.GetValue(value);
        if (resolved is null)
        {
            throw new FerruleRuntimeException(
                FerruleRuntimeError.MissingRuntimeValue,
                $"execution context does not provide {value}",
                runtimeValue: value
            );
        }
        return FerruleValue.FromString(resolved);
    }

    /// <summary>Returns one named host scalar after declared-type coercion.</summary>
    public FerruleValue ResolveRuntimeParameter(uint node, string name, FerruleScalarType expected)
    {
        return FerruleExecutionContext.ResolveParameter(_executionContext, node, name, expected);
    }

    /// <summary>Uses the default only when the host omits the parameter.</summary>
    public FerruleValue ResolveRuntimeParameterOrDefault(
        uint node,
        string name,
        FerruleScalarType expected,
        Func<FerruleValue> defaultValue
    )
    {
        ArgumentNullException.ThrowIfNull(name);
        ArgumentNullException.ThrowIfNull(defaultValue);
        var value =
            _executionContext is not null
            && _executionContext.TryGetParameter(name, out var supplied)
                ? supplied
                : defaultValue();
        if (!FerruleValueMaps.TryCoerce(value, expected, out var coerced))
        {
            throw new FerruleRuntimeException(
                FerruleRuntimeError.RuntimeParameterType,
                $"node {node}: runtime parameter '{name}' expected {expected}, got {value.Kind}",
                node: node,
                foundKind: value.Kind,
                expectedScalarType: expected,
                runtimeParameter: name
            );
        }
        return coerced;
    }

    /// <summary>Returns the resolved path of the nearest active source document.</summary>
    public FerruleValue ResolveSourceDocumentPath()
    {
        for (var index = _collections.Count - 1; index >= 0; index--)
        {
            var path = _collections[index].DocumentPath;
            if (path is not null)
            {
                return FerruleValue.FromString(path);
            }
        }
        for (var index = _frames.Count - 1; index >= 0; index--)
        {
            if (_frames[index] is FerruleDocumentSet { Documents.Count: > 0 } documents)
            {
                var document = documents.Documents[0];
                return FerruleValue.FromString(document.ResolvedSourcePath ?? document.Path);
            }
        }
        throw new FerruleRuntimeException(
            FerruleRuntimeError.MissingSourceField,
            "No source document is active in the scope context.",
            detail: "<document-path>"
        );
    }

    /// <summary>
    /// Reads one runtime-named scalar field from an open source object.
    /// Missing objects/properties, structural values, inactive frames, and
    /// non-string keys produce Null; present JSON null remains distinct.
    /// </summary>
    public FerruleValue ResolveDynamicScalar(
        IReadOnlyList<string>? frame,
        IReadOnlyList<string> objectPath,
        FerruleValue key
    )
    {
        ArgumentNullException.ThrowIfNull(objectPath);
        ValidatePath(objectPath);
        if (frame is not null)
        {
            ValidatePath(frame);
        }
        if (key.Kind != FerruleValueKind.String)
        {
            return FerruleValue.Null;
        }

        if (frame is not null)
        {
            for (var index = _collections.Count - 1; index >= 0; index--)
            {
                var collection = _collections[index];
                if (FrameMatches(frame, collection.Path))
                {
                    return TryResolveDynamicScalar(
                        collection.Item,
                        objectPath,
                        key.StringValue,
                        out var framedValue
                    )
                        ? framedValue
                        : FerruleValue.Null;
                }
            }
            return FerruleValue.Null;
        }

        for (var index = _frames.Count - 1; index >= 0; index--)
        {
            if (TryResolveDynamicScalar(_frames[index], objectPath, key.StringValue, out var value))
            {
                return value;
            }
        }
        return FerruleValue.Null;
    }

    private void CopyFrames(FerruleInstance[] destination)
    {
        if (_frames is FerruleInstance[] array)
        {
            Array.Copy(array, destination, array.Length);
        }
        else
        {
            for (var i = 0; i < _frames.Count; i++)
                destination[i] = _frames[i];
        }
    }

    private void CopyCollections(CollectionIdentity[] destination)
    {
        if (_collections is CollectionIdentity[] array)
        {
            Array.Copy(array, destination, array.Length);
        }
        else
        {
            for (var i = 0; i < _collections.Count; i++)
                destination[i] = _collections[i];
        }
    }

    private static bool TryGetField(
        FerruleInstance source,
        string name,
        [NotNullWhen(true)] out FerruleInstance? value
    )
    {
        switch (source)
        {
            case FerruleGroup group:
                return group.TryGetField(name, out value);
            case FerruleDocumentSet { Documents.Count: > 0 } documents:
                return TryGetField(documents.Documents[0].Value, name, out value);
            default:
                value = null;
                return false;
        }
    }

    private static bool StartsWith(IReadOnlyList<string> path, IReadOnlyList<string> prefix)
    {
        if (prefix.Count > path.Count)
        {
            return false;
        }
        for (var index = 0; index < prefix.Count; index++)
        {
            if (!string.Equals(path[index], prefix[index], StringComparison.Ordinal))
            {
                return false;
            }
        }
        return true;
    }

    private static bool FrameMatches(IReadOnlyList<string> frame, IReadOnlyList<string> active) =>
        SamePath(frame, active) || active.Count > 0 && EndsWith(frame, active);

    private static bool SamePath(IReadOnlyList<string> left, IReadOnlyList<string> right) =>
        left.Count == right.Count && EndsWith(left, right);

    private static bool EndsWith(IReadOnlyList<string> path, IReadOnlyList<string> suffix)
    {
        if (suffix.Count > path.Count)
        {
            return false;
        }
        var offset = path.Count - suffix.Count;
        for (var index = 0; index < suffix.Count; index++)
        {
            if (!string.Equals(path[offset + index], suffix[index], StringComparison.Ordinal))
            {
                return false;
            }
        }
        return true;
    }

    private static void ValidatePath(IReadOnlyList<string> path)
    {
        for (var index = 0; index < path.Count; index++)
        {
            ArgumentNullException.ThrowIfNull(path[index]);
        }
    }

    internal sealed record CollectionIdentity(
        IReadOnlyList<string> Path,
        FerruleInstance Item,
        int Index,
        ulong? Join = null,
        int? JoinPosition = null,
        bool Grouped = false,
        string? DocumentPath = null,
        bool BasicGroupMembers = false,
        uint? GeneratedOwner = null,
        int? GeneratedIndex = null
    )
    {
        private int _index = Index;
        public int Index
        {
            get => _index;
            init => _index = value;
        }

        // Used only on a private, unpublished group-operation selection clone.
        internal void SetGroupSelectionRank(int rank) => _index = rank;
    }

    private readonly record struct ScalarResolution(
        bool Found,
        FerruleValue Value,
        bool MissingField = false
    )
    {
        internal static ScalarResolution Missing => default;

        internal static ScalarResolution AbsentField => new(false, FerruleValue.Null, true);

        internal static ScalarResolution Resolved(FerruleValue value) => new(true, value);
    }

    internal int BasicCollectionCount => _collections.Count;
    internal object BasicRunStateIdentity => _filterMapRunState;

    internal IReadOnlyList<string> BasicCollectionPath(int index) => _collections[index].Path;

    internal int BasicCollectionIndex(int index) => _collections[index].Index;

    internal bool IsPrimaryFailureRoot(FerruleInstance primary, FerruleGroup projection) =>
        ReferenceEquals(_primarySource, primary)
        && _frames.Count == 2
        && ReferenceEquals(_frames[0], projection)
        && ReferenceEquals(_frames[1], primary)
        && _collections.Count == 0
        && _dynamicSourceLoader is null
        && _filterMapBoundary is null
        && _filterMapCallDepth == 0;

    internal void RequireBasicContext()
    {
        if (
            _dynamicSourceLoader is not null
            || _filterMapBoundary is not null
            || _filterMapCallDepth != 0
        )
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.UnsupportedBasicContext
            );
        for (var i = 0; i < _collections.Count; i++)
            if (
                _collections[i].Join.HasValue
                || (_collections[i].Grouped && !_collections[i].BasicGroupMembers)
                || _collections[i].DocumentPath is not null
            )
                throw new FerruleBasicSourceBridgeException(
                    FerruleBasicSourceBridgeErrorKind.UnsupportedBasicContext
                );
    }

    internal void SeedBasicLegacy(BasicSourceBudget budget)
    {
        budget.Charge((nuint)_frames.Count);
        budget.Charge((nuint)_collections.Count * 2);
        for (var i = 0; i < _collections.Count; i++)
        {
            budget.Charge((nuint)_collections[i].Path.Count);
            budget.Path(_collections[i].Path);
        }
        // The calling paired view supplies its exact container-descriptor count.
        budget.Charge(1);
    }

    internal static ScopeContext CreateBasicRoot(
        FerruleInstance primary,
        FerruleGroup projection,
        FerruleExecutionContext? execution,
        BasicSourceBudget budget
    )
    {
        budget.Charge(5); // two frame cells, read-only wrapper, legacy view and root helper state
        var frames = new FerruleInstance[] { projection, primary };
        return new ScopeContext(
            new FerruleFunctions.JsonArrayProjectionState(),
            primary,
            new ReadOnlyCollection<FerruleInstance>(frames),
            Array.Empty<CollectionIdentity>(),
            execution
        );
    }

    internal ScopeContext CloneBasicLegacy(
        BasicSourceBudget budget,
        int? slot = null,
        int index = 0
    )
    {
        RequireBasicContext();
        if (slot.HasValue && (uint)slot.Value >= (uint)_collections.Count)
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.InvalidCohortWitness
            );
        budget.Charge((nuint)_frames.Count);
        budget.Charge((nuint)_collections.Count);
        budget.Charge(3); // two exact read-only wrappers and new legacy context
        if (slot.HasValue)
            budget.Charge(1); // replacement association record
        for (var i = 0; i < _collections.Count; i++)
            budget.Path(_collections[i].Path);
        var frames = new FerruleInstance[_frames.Count];
        var collections = new CollectionIdentity[_collections.Count];
        for (var i = 0; i < frames.Length; i++)
            frames[i] = _frames[i];
        for (var i = 0; i < collections.Length; i++)
            collections[i] = _collections[i];
        if (slot.HasValue)
            collections[slot.Value] = collections[slot.Value] with { Index = index };
        return new ScopeContext(
            _jsonProjections,
            _primarySource,
            new ReadOnlyCollection<FerruleInstance>(frames),
            new ReadOnlyCollection<CollectionIdentity>(collections),
            _executionContext,
            _dynamicSourceLoader,
            _filterMapRunState,
            _filterMapBoundary,
            _filterMapCallDepth,
            _invocationCounters
        );
    }

    internal ScopeContext ProjectBasicOwned(
        FerruleOwnedScopeContext observed,
        int inheritedOwnedFrames,
        FerruleInstance terminal,
        IReadOnlyList<string> canonical,
        bool identity,
        BasicSourceBudget budget
    )
    {
        RequireBasicContext();
        if (identity)
            return this;
        var extra = observed.FrameCount - inheritedOwnedFrames;
        if (extra < 0)
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.InvalidCohortWitness
            );
        var plain =
            extra == 0 || observed.FrameAt(observed.FrameCount - 1).Path.Count != canonical.Count;
        var totalFrames = BasicSourceAccounting.Add(
            (nuint)_frames.Count,
            (nuint)extra + (plain ? (nuint)1 : 0)
        );
        var totalCollections = BasicSourceAccounting.Add((nuint)_collections.Count, (nuint)extra);
        BasicSourceAccounting.Limit(
            0,
            totalFrames,
            BasicSourceAccounting.LegacyFrames(observed.Roots.Limits),
            FerruleBasicSourceBridgeComponent.LegacyFrames
        );
        BasicSourceAccounting.Limit(
            0,
            totalCollections,
            observed.Roots.Limits.MaxActiveFrames,
            FerruleBasicSourceBridgeComponent.ActiveFrames
        );
        for (var i = inheritedOwnedFrames; i < observed.FrameCount; i++)
            if (observed.FrameAt(i).Index > int.MaxValue)
                throw new FerruleBasicSourceBridgeException(
                    FerruleBasicSourceBridgeErrorKind.LegacyPositionRange,
                    requested: observed.FrameAt(i).Index,
                    maximum: int.MaxValue
                );
        budget.Charge(BasicSourceAccounting.Add(totalFrames, totalCollections));
        budget.Charge(3);
        for (var i = 0; i < _collections.Count; i++)
            budget.Path(_collections[i].Path);
        // New collection path cells and association objects are admitted individually below.
        var frames = new FerruleInstance[BasicSourceAccounting.ArrayLength(totalFrames)];
        var collections = new CollectionIdentity[
            BasicSourceAccounting.ArrayLength(totalCollections)
        ];
        for (var i = 0; i < _frames.Count; i++)
            frames[i] = _frames[i];
        for (var i = 0; i < _collections.Count; i++)
            collections[i] = _collections[i];
        for (var i = 0; i < extra; i++)
        {
            var f = observed.FrameAt(inheritedOwnedFrames + i);
            // Owned walks publish the actual owner-relative collection, as native does.
            // Ordinary named wrapper paths are retained by the separate legacy walker.
            var length = (nuint)f.Path.Count;
            budget.Charge(BasicSourceAccounting.Add(length, 1));
            budget.Path(f.Path);
            var path = new string[BasicSourceAccounting.ArrayLength(length)];
            for (var j = 0; j < f.Path.Count; j++)
                path[j] = f.Path[j];
            frames[_frames.Count + i] = f.Item;
            collections[_collections.Count + i] = new CollectionIdentity(
                path,
                f.Item,
                checked((int)f.Index)
            );
        }
        if (plain)
            frames[^1] = terminal;
        return new ScopeContext(
            _jsonProjections,
            _primarySource,
            new ReadOnlyCollection<FerruleInstance>(frames),
            new ReadOnlyCollection<CollectionIdentity>(collections),
            _executionContext,
            _dynamicSourceLoader,
            _filterMapRunState,
            _filterMapBoundary,
            _filterMapCallDepth,
            _invocationCounters
        );
    }
}
