namespace Ferrule.Runtime;

internal interface BasicSourceIds
{
    int Count { get; }
    nuint SourceIdAt(int index);
}

internal interface BasicPhaseIndices
{
    int Count { get; }
    nuint IndexAt(int index);
}

internal interface BasicCompleteRows : BasicSourceIds
{
    FerruleBasicSourceCandidate At(int index);
    FerruleRetainedSourceCohort.Witness SourceWitness { get; }
}

/// <summary>A complete original source walk with read-only candidate access.</summary>
public sealed partial class FerruleRetainedSourceCohort
    : IReadOnlyList<FerruleBasicSourceCandidate>,
        BasicCompleteRows
{
    private FerruleBasicSourceCandidate[] _items = Array.Empty<FerruleBasicSourceCandidate>();
    private int _count;
    private bool _sealed;
    private readonly Witness _witness;

    private FerruleRetainedSourceCohort(
        FerruleBasicScopeContext parent,
        BasicSourceBudget budget,
        bool primaryFailureRows = false
    )
    {
        _witness = new Witness(this, parent, budget, primaryFailureRows);
    }

    public int Count
    {
        get
        {
            RequireSealed();
            return _count;
        }
    }
    public FerruleBasicSourceCandidate this[int index]
    {
        get
        {
            RequireSealed();
            return (uint)index < (uint)_count
                ? _items[index]
                : throw new ArgumentOutOfRangeException(nameof(index));
        }
    }

    private void RequireSealed()
    {
        if (!_sealed)
            throw new InvalidOperationException("Source cohort is not published.");
    }
#if FERRULE_COMPONENT_ORACLES
    // CR-REQUEST ONLY: guarded negative-fixture seam, not a production API.
    // Corrupt a fresh three-row walk without updating its authenticated witness.
    internal void StartingWitnessFaultForTests(int fault, FerruleBasicSourceCandidate? donor = null)
    {
        RequireSealed();
        if (_count != 3)
            throw new InvalidOperationException("Expected the literal three-row fixture.");
        var c = _items[1];
        switch (fault)
        {
            case 0:
                _items[1] = new(
                    c.Context,
                    c.SourceWitness,
                    _items[0].SourceId,
                    c.Cursor,
                    c.GroupTerminal
                );
                break;
            case 1:
                _count--;
                break;
            case 2:
                (_items[0], _items[1]) = (_items[1], _items[0]);
                break;
            case 3:
                _items[1] = new(
                    c.Context,
                    c.SourceWitness,
                    c.SourceId,
                    c.Cursor,
                    c.GroupTerminal!.Value with
                    {
                        OriginCut = int.MaxValue,
                    }
                );
                break;
            case 4:
                _items[1] = new(c.Context, c.SourceWitness, c.SourceId, c.Cursor);
                break;
            case 5:
                _items[1] = new(
                    c.Context,
                    donor!.SourceWitness,
                    c.SourceId,
                    c.Cursor,
                    c.GroupTerminal
                );
                break;
            default:
                throw new ArgumentOutOfRangeException(nameof(fault));
        }
    }
#endif

    FerruleBasicSourceCandidate BasicCompleteRows.At(int index) => this[index];

    nuint BasicSourceIds.SourceIdAt(int index) => this[index].SourceId;

    Witness BasicCompleteRows.SourceWitness => _witness;

    public IEnumerator<FerruleBasicSourceCandidate> GetEnumerator()
    {
        RequireSealed();
        for (var i = 0; i < _count; i++)
            yield return _items[i];
    }

    System.Collections.IEnumerator System.Collections.IEnumerable.GetEnumerator() =>
        GetEnumerator();

    internal Witness SourceWitness => _witness;
    internal int RetainedCapacity => _items.Length;

    internal static FerruleRetainedSourceCohort Walk(
        FerruleBasicScopeContext parent,
        IReadOnlyList<string> path,
        FerruleOwnedSourceOwner? owner
    ) => Walk(parent, path, owner, false);

    private static FerruleRetainedSourceCohort Walk(
        FerruleBasicScopeContext parent,
        IReadOnlyList<string> path,
        FerruleOwnedSourceOwner? owner,
        bool primaryFailureRows
    )
    {
        if (owner.HasValue && parent.LoadingFor(owner.Value) is { } loading)
            return WalkLoaded(parent, loading, owner.Value, path);
        var budget = parent.Begin();
        budget.Charge(2); // original holder and shared per-walk witness, replacing the native output containers
        var result = new FerruleRetainedSourceCohort(parent, budget, primaryFailureRows);
        try
        {
            if (owner.HasValue)
                _ = parent.OwnedView.IterateBasicSource(owner.Value, path, result._witness);
            else
            {
                result._witness.SetLegacyQuery(path);
                parent.LegacyView.IterateBasicSource(
                    path,
                    result._witness,
                    result._witness,
                    result._witness.LegacySelection
                );
            }
            result._sealed = true;
            result._witness.Seal(result._count);
            return result;
        }
        finally
        {
            result._witness.ReleaseScratch();
        }
    }

    internal static void VisitPrimaryFailureRows(
        FerruleBasicScopeContext parent,
        IReadOnlyList<string> path,
        Action<FerruleBasicScopeContext> visit
    )
    {
        if (
            path.Count != 1
            || string.IsNullOrEmpty(path[0])
            || !parent.IsPrimaryFailureRoot()
            || parent.HasPrimaryFailureNamedFallback(path[0])
        )
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.UnsupportedPrimaryFailureContext
            );
        // Refuse an actually supplied named fallback before acquiring work, as
        // native does. This negative guard is not a provenance witness: the
        // observed legacy SelectedBase still independently authenticates Primary.
        // This purpose-bound holder never escapes. In particular a specialized
        // repeated terminal can exist in its complete metadata but is never
        // published through a public cohort or passed to caller code.
        var rows = Walk(parent, path, null, true);
        try
        {
            for (var i = 0; i < rows.Count; i++)
            {
                var context = rows[i].Context;
                var terminal = context.LegacyView.Frames[^1];
                if (terminal is FerruleDocumentSet or FerruleMappedSequence)
                    throw new FerruleBasicSourceBridgeException(
                        FerruleBasicSourceBridgeErrorKind.UnsupportedBasicContext,
                        found: terminal is FerruleDocumentSet
                            ? FerruleOwnedSourceInstanceKind.DocumentSet
                            : FerruleOwnedSourceInstanceKind.MappedSequence
                    );
                visit(context);
            }
        }
        finally
        {
            GC.KeepAlive(rows);
        }
    }

    private void ReserveOutput(BasicSourceBudget budget)
    {
        BasicSourceAccounting.Limit(
            0,
            (nuint)_count + 1,
            _witness.Parent.Roots.Limits.MaxWalkContexts,
            FerruleBasicSourceBridgeComponent.WalkContexts
        );
        if (_count < _items.Length)
            return;
        var capacity = (nuint)_count + 1;
        budget.Charge(capacity);
        var next = new FerruleBasicSourceCandidate[BasicSourceAccounting.ArrayLength(capacity)];
        Array.Copy(_items, next, _count);
        var old = _items.Length;
        _items = next;
        budget.Release((nuint)old);
    }

    private void Append(
        FerruleBasicScopeContext context,
        BasicOccurrenceCursor? cursor,
        BasicSourceBudget budget,
        BasicGroupTerminal terminal
    )
    {
        budget.Charge(1);
        _items[_count] = new FerruleBasicSourceCandidate(
            context,
            _witness,
            (nuint)_count,
            cursor,
            terminal
        );
        _count++;
    }

    internal sealed class Witness
        : ScopeContext.BasicWalkObserver,
            FerruleOwnedScopeContext.BasicOwnedWalkObserver,
            ICollection<ScopeContext>
    {
        private FerruleRetainedSourceCohort? _building;
        private readonly BasicSourceBudget _budget;

        private readonly record struct State(
            int Owner,
            IReadOnlyList<string> Canonical,
            bool CanonicalOwned,
            bool Projection,
            FerruleInstance? Plain,
            int ScratchDepth,
            string? Redirect
        );

        private State[] _states = Array.Empty<State>();
        private int _stateDepth;
        private FerruleOwnedScopeContext.Observation[] _scratch =
            Array.Empty<FerruleOwnedScopeContext.Observation>();
        private int _scratchCount;
        private int _inheritedOwned;
        private int _owner;
        private IReadOnlyList<string> _canonical = Array.Empty<string>();
        private bool _projection;
        private bool _canonicalOwned;
        private FerruleInstance? _plain;
        private ScopeContext? _pendingLegacy;
        private OwnedQuery? _query;
        private bool _finished;
        private readonly bool _primaryFailureRows;
        private IReadOnlyList<string> _initialPrefix = Array.Empty<string>();
        private int _initialPrefixCount,
            _plainRawCount,
            _identityOwnedSlot;
        private string? _plainRawFirst,
            _redirect;
        private ScopeContext.BasicSourceSelection _legacySelection;
        private int _selectedAliasOwner = -1;
        internal ScopeContext.BasicSourceSelection LegacySelection => _legacySelection;
        internal override IReadOnlyList<string> InitialLegacyPrefix => _initialPrefix;
        internal override int InitialLegacyPrefixCount => _initialPrefixCount;

        internal Witness(
            FerruleRetainedSourceCohort building,
            FerruleBasicScopeContext parent,
            BasicSourceBudget budget,
            bool primaryFailureRows
        )
        {
            _building = building;
            Parent = parent;
            _budget = budget;
            _primaryFailureRows = primaryFailureRows;
        }

        internal FerruleBasicScopeContext Parent { get; }
        internal int OriginalCount { get; private set; }
        internal int SelectionCalls { get; private set; }
        internal bool IsComplete => _finished;

        internal void Seal(int count)
        {
            OriginalCount = count;
            _finished = true;
            _building = null;
        }

        internal void SetLegacyQuery(IReadOnlyList<string> path)
        {
            _legacySelection = Parent.LegacyView.PreselectBasicSource(path);
            var suffix = _legacySelection.Count < 0 ? 0 : _legacySelection.Count;
            nuint canonical = 0;
            var redirects = false;
            if (_legacySelection.Frame >= 0)
            {
                var origin = Parent.OriginAt(_legacySelection.Frame);
                canonical = (nuint)origin.Canonical.Count;
                if (_legacySelection.HasField && _legacySelection.First is not null)
                {
                    if (
                        origin.Projection
                        && ReferenceEquals(
                            Parent.LegacyView.Frames[_legacySelection.Frame],
                            Parent.Roots.Projection
                        )
                    )
                    {
                        _selectedAliasOwner = Parent.Roots.ProjectionKey(_legacySelection.First);
                        canonical = 0;
                        redirects = true;
                    }
                    else
                        redirects =
                            origin.Kind == BasicOriginKind.GroupWrapper
                            && StringComparer.Ordinal.Equals(
                                _legacySelection.First,
                                origin.WrapperField
                            );
                }
            }
            if (redirects)
                suffix--;
            var rawMaximum = redirects
                ? BasicSourceAccounting.Add(Parent.Roots.Limits.MaxPathSegments, 1)
                : Parent.Roots.Limits.MaxPathSegments;
            var completeCanonical = BasicSourceAccounting.Add(canonical, (nuint)suffix);
            // Preserve original OwnedSource raw-P and Unicode admission first.
            // Only a real preselected alias/redirect receives Q; full canonical
            // prefix admission then precedes all query byte charges.
            _query = Parent.Query(
                _budget,
                FerruleOwnedSourceOwner.Primary,
                path,
                legacyPathMaximum: rawMaximum,
                canonicalSelectorLength: completeCanonical
            );
            _inheritedOwned = Parent.OwnedView.FrameCount;
            _budget.Charge((nuint)_inheritedOwned);
            for (var i = 0; i < _inheritedOwned; i++)
            {
                var f = Parent.OwnedView.FrameAt(i);
                _budget.Charge((nuint)f.Path.Count);
                _budget.Path(f.Path);
            }
            _scratch = new FerruleOwnedScopeContext.Observation[_inheritedOwned];
            for (var i = 0; i < _scratch.Length; i++)
                _scratch[i] = Parent.OwnedView.FrameAt(i);
            _scratchCount = _inheritedOwned;
        }

        internal override nuint LegacyCapacityMaximum =>
            BasicSourceAccounting.LegacyFrames(Parent.Roots.Limits);

        internal override void ReserveSlots(nuint slots) => _budget.Charge(slots);

        internal override void ReleaseSlots(nuint slots) => _budget.Release(slots);

        internal override void ReserveOutputCell() => _building!.ReserveOutput(_budget);

        internal override void ReservePath(IReadOnlyList<string> path, string? appended)
        {
            _budget.Path(path);
            if (appended is not null)
                _budget.Text(OwnedSourceAccounting.Text(appended));
        }

        internal override void ProbeBase(FerruleInstance current)
        {
            if (current is FerruleDocumentSet or FerruleMappedSequence)
                throw new FerruleBasicSourceBridgeException(
                    _primaryFailureRows
                        ? FerruleBasicSourceBridgeErrorKind.UnsupportedPrimaryFailureContext
                        : FerruleBasicSourceBridgeErrorKind.UnsupportedBasicContext,
                    found: _primaryFailureRows ? null : InstanceKind(current)
                );
        }

        internal override void SelectedBase(int frameIndex, FerruleInstance current)
        {
            SelectionCalls++;
            var origin = Parent.OriginAt(frameIndex);
            // The selected legacy BASE, not its child payload, must be the
            // actual Primary Group. A named projection cannot authenticate it,
            // even when the named payload aliases the primary source tree.
            if (
                _primaryFailureRows
                && (
                    current is not FerruleGroup
                    || !ReferenceEquals(current, Parent.Roots.OwnedRoots.Instance(0))
                    || origin.OwnerKey != 0
                    || origin.Canonical.Count != 0
                    || origin.Projection
                )
            )
                throw new FerruleBasicSourceBridgeException(
                    FerruleBasicSourceBridgeErrorKind.UnsupportedPrimaryFailureContext
                );
            _owner = origin.OwnerKey;
            _canonical = origin.Canonical;
            _canonicalOwned = false;
            _projection = origin.Projection;
            if (origin.Kind != BasicOriginKind.Ordinary)
            {
                _initialPrefix = Parent.LegacyView.BasicCollectionPath(origin.GroupCollection);
                _initialPrefixCount =
                    _initialPrefix.Count - (origin.Kind == BasicOriginKind.GroupWrapper ? 1 : 0);
                _redirect =
                    origin.Kind == BasicOriginKind.GroupWrapper ? origin.WrapperField : null;
            }
        }

        private static FerruleOwnedSourceInstanceKind InstanceKind(FerruleInstance current) =>
            current switch
            {
                FerruleScalar => FerruleOwnedSourceInstanceKind.Scalar,
                FerruleGroup => FerruleOwnedSourceInstanceKind.Group,
                FerruleRepeated => FerruleOwnedSourceInstanceKind.Repeated,
                FerruleDocumentSet => FerruleOwnedSourceInstanceKind.DocumentSet,
                FerruleMappedSequence => FerruleOwnedSourceInstanceKind.MappedSequence,
                _ => throw new InvalidOperationException("Unknown immutable source kind."),
            };

        internal override void Enter(
            FerruleInstance current,
            int consumed,
            IReadOnlyList<string> relativePrefix,
            int frameCount,
            int collectionCount
        )
        {
            if (current is FerruleDocumentSet or FerruleMappedSequence)
                throw new FerruleBasicSourceBridgeException(
                    FerruleBasicSourceBridgeErrorKind.UnsupportedBasicContext,
                    found: InstanceKind(current)
                );
            BasicSourceAccounting.Limit(
                (nuint)_stateDepth,
                1,
                BasicSourceAccounting.Recursion(Parent.Roots.Limits),
                FerruleBasicSourceBridgeComponent.RecursionDepth
            );
            if (_stateDepth == _states.Length)
            {
                var capacity = (nuint)_stateDepth + 1;
                _budget.Charge(capacity);
                var next = new State[BasicSourceAccounting.ArrayLength(capacity)];
                Array.Copy(_states, next, _stateDepth);
                var old = _states.Length;
                _states = next;
                _budget.Release((nuint)old);
            }
            _states[_stateDepth++] = new(
                _owner,
                _canonical,
                _canonicalOwned,
                _projection,
                _plain,
                _scratchCount,
                _redirect
            );
        }

        internal override void Leave()
        {
            var state = _states[--_stateDepth];
            _states[_stateDepth] = default;
            var released =
                _canonicalOwned && !ReferenceEquals(_canonical, state.Canonical)
                    ? (nuint)_canonical.Count
                    : 0;
            _owner = state.Owner;
            _canonical = state.Canonical;
            _canonicalOwned = state.CanonicalOwned;
            _projection = state.Projection;
            _plain = state.Plain;
            _redirect = state.Redirect;
            if (released != 0)
                _budget.Release(released);
            // The collection push/pop callbacks own occurrence lifetime; this is the recursion state only.
        }

        private IReadOnlyList<string> CopyCanonical(IReadOnlyList<string> path)
        {
            BasicSourceAccounting.Limit(
                0,
                (nuint)path.Count,
                Parent.Roots.Limits.MaxPathSegments,
                FerruleBasicSourceBridgeComponent.PathSegments
            );
            _budget.Charge((nuint)path.Count);
            _budget.Path(path);
            var copy = new string[path.Count];
            for (var i = 0; i < copy.Length; i++)
                copy[i] = path[i];
            return copy;
        }

        internal override void ConsumedField(string actualField, FerruleInstance actualChild)
        {
            if (_redirect is not null)
            {
                if (!StringComparer.Ordinal.Equals(actualField, _redirect))
                    throw BasicPhaseAdmission.Invalid(0);
                _redirect = null;
                return;
            }
            if (_projection)
            {
                if (
                    _selectedAliasOwner <= 0
                    || !StringComparer.Ordinal.Equals(actualField, _legacySelection.First)
                )
                    throw BasicPhaseAdmission.Invalid(0);
                _owner = _selectedAliasOwner;
                _canonical = Array.Empty<string>();
                _canonicalOwned = false;
                _projection = false;
                return;
            }
            var count = BasicSourceAccounting.Add((nuint)_canonical.Count, 1);
            BasicSourceAccounting.Limit(
                0,
                count,
                Parent.Roots.Limits.MaxPathSegments,
                FerruleBasicSourceBridgeComponent.PathSegments
            );
            _budget.Charge(count);
            _budget.Path(_canonical);
            _budget.Text(OwnedSourceAccounting.Text(actualField));
            var path = new string[BasicSourceAccounting.ArrayLength(count)];
            for (var i = 0; i < _canonical.Count; i++)
                path[i] = _canonical[i];
            path[^1] = actualField;
            _canonical = path;
            _canonicalOwned = true;
        }

        internal override void BeforeCollectionPush()
        {
            BasicSourceAccounting.Limit(
                (nuint)_scratchCount,
                1,
                Parent.Roots.Limits.MaxActiveFrames,
                FerruleBasicSourceBridgeComponent.ActiveFrames
            );
            BasicSourceAccounting.Limit(
                0,
                (nuint)Parent.OriginCount + (nuint)(_scratchCount - _inheritedOwned) + 1,
                LegacyCapacityMaximum,
                FerruleBasicSourceBridgeComponent.LegacyFrames
            );
        }

        internal override void BeforePlain()
        {
            BasicSourceAccounting.Limit(
                0,
                (nuint)Parent.OriginCount + (nuint)(_scratchCount - _inheritedOwned) + 1,
                LegacyCapacityMaximum,
                FerruleBasicSourceBridgeComponent.LegacyFrames
            );
        }

        internal override void CollectionPushed(
            FerruleInstance item,
            IReadOnlyList<string> legacyPath,
            int rawPosition
        )
        {
            BasicSourceAccounting.Limit(
                (nuint)_scratchCount,
                1,
                Parent.Roots.Limits.MaxActiveFrames,
                FerruleBasicSourceBridgeComponent.ActiveFrames
            );
            if (_scratchCount == _scratch.Length)
            {
                var capacity = (nuint)_scratchCount + 1;
                _budget.Charge(capacity);
                var next = new FerruleOwnedScopeContext.Observation[
                    BasicSourceAccounting.ArrayLength(capacity)
                ];
                Array.Copy(_scratch, next, _scratchCount);
                var old = _scratch.Length;
                _scratch = next;
                _budget.Release((nuint)old);
            }
            _scratch[_scratchCount++] = new(
                _owner,
                CopyCanonical(_canonical),
                item,
                (nuint)rawPosition
            );
        }

        internal override void CollectionPopped()
        {
            var f = _scratch[--_scratchCount];
            _scratch[_scratchCount] = default;
            _budget.Release((nuint)f.Path.Count);
        }

        internal override void Plain(FerruleInstance item, IReadOnlyList<string> rawPath)
        {
            _plain = item;
            _plainRawCount = rawPath.Count;
            _plainRawFirst = rawPath.Count == 0 ? null : rawPath[0];
        }

        internal override void PlainPopped() => _plain = null;

        internal override void BeforeCandidate(int newFrames, int newCollections, int count)
        {
            BasicSourceAccounting.Limit(
                0,
                (nuint)count + 1,
                Parent.Roots.Limits.MaxWalkContexts,
                FerruleBasicSourceBridgeComponent.WalkContexts
            );
            BasicSourceAccounting.Limit(
                0,
                (nuint)Parent.OriginCount + (nuint)newFrames,
                LegacyCapacityMaximum,
                FerruleBasicSourceBridgeComponent.LegacyFrames
            );
        }

        internal override void Candidate(ScopeContext actual, int newFrames, int newCollections)
        {
            if (!ReferenceEquals(_pendingLegacy, actual))
                throw BasicPhaseAdmission.Invalid(0);
            var q = _query!;
            var owned = FerruleOwnedScopeContext.FromBasicObserved(
                Parent.Roots.OwnedRoots,
                _scratch.AsSpan(0, _scratchCount),
                q
            );
            var origins = CopyOrigins(newFrames, owned, _plain is not null, _canonical);
            _budget.Charge(1);
            var paired = FerruleBasicScopeContext.Create(Parent.Roots, actual, owned, origins, 4);
            BasicOccurrenceCursor? cursor =
                newCollections == 0
                    ? null
                    : new(
                        owned.FrameCount - 1,
                        actual.BasicCollectionCount - 1,
                        _owner,
                        owned.FrameAt(owned.FrameCount - 1).Path,
                        owned.FrameAt(owned.FrameCount - 1).Index
                    );
            var terminalPath = _plain is not null
                ? origins[^1].Canonical
                : owned.FrameAt(owned.FrameCount - 1).Path;
            var terminal = _plain ?? owned.FrameAt(owned.FrameCount - 1).Item;
            var terminalFrame = _plain is null && newCollections > 0;
            var raw = terminalFrame
                ? actual.BasicCollectionPath(actual.BasicCollectionCount - 1)
                : terminalPath;
            var rawCount = terminalFrame ? raw.Count : _plainRawCount;
            var alias = !terminalFrame && rawCount > terminalPath.Count ? _plainRawFirst : null;
            var offset = terminalFrame
                ? 0
                : terminalPath.Count - (rawCount - (alias is null ? 0 : 1));
            var proof = new BasicGroupTerminal(
                _owner,
                terminal,
                terminalPath,
                raw,
                offset,
                rawCount,
                alias,
                owned.FrameCount - (terminalFrame ? 1 : 0),
                actual.Frames.Count - 1,
                origins.Length - 1,
                actual.BasicCollectionCount - (terminalFrame ? 1 : 0),
                rawCount == 0
                    ? null
                    : (
                        terminalFrame ? raw[^1]
                        : terminalPath.Count == 0 ? alias
                        : terminalPath[^1]
                    )
            );
            _building!.Append(paired, cursor, _budget, proof);
            _pendingLegacy = null;
        }

        private BasicFrameOrigin[] CopyOrigins(
            int extraFrames,
            FerruleOwnedScopeContext owned,
            bool plain,
            IReadOnlyList<string> terminal
        )
        {
            var total = BasicSourceAccounting.Add((nuint)Parent.OriginCount, (nuint)extraFrames);
            _budget.Charge(total);
            var result = new BasicFrameOrigin[BasicSourceAccounting.ArrayLength(total)];
            for (var i = 0; i < Parent.OriginCount; i++)
            {
                var o = Parent.OriginAt(i);
                _budget.Charge((nuint)o.Canonical.Count);
                _budget.Path(o.Canonical);
                result[i] = o;
            }
            var extraOwned = owned.FrameCount - Parent.OwnedView.FrameCount;
            for (var i = 0; i < extraOwned; i++)
            {
                var f = owned.FrameAt(Parent.OwnedView.FrameCount + i);
                result[Parent.OriginCount + i] = new(f.Owner, CopyCanonical(f.Path), f.Index);
            }
            if (plain)
                result[^1] = new(_owner, CopyCanonical(terminal));
            return result;
        }

        OwnedQuery FerruleOwnedScopeContext.BasicOwnedWalkObserver.CreateQuery(
            FerruleOwnedScopeContext current,
            FerruleOwnedSourceOwner owner,
            IReadOnlyList<string> path
        )
        {
            _inheritedOwned = current.FrameCount;
            return _query = Parent.Query(_budget, owner, path);
        }

        void FerruleOwnedScopeContext.BasicOwnedWalkObserver.BeforeWalkBuffers() =>
            _budget.Charge(3);

        void FerruleOwnedScopeContext.BasicOwnedWalkObserver.SelectedBase(
            int ownerKey,
            FerruleInstance actual,
            int consumed,
            bool identity,
            int selectedSlot
        )
        {
            SelectionCalls++;
            _owner = ownerKey;
            _identityOwnedSlot = selectedSlot;
        }

        void FerruleOwnedScopeContext.BasicOwnedWalkObserver.BeforePublication(
            int frameCount,
            FerruleInstance terminal,
            IReadOnlyList<string> canonical,
            bool identity
        ) => _building!.ReserveOutput(_budget);

        void FerruleOwnedScopeContext.BasicOwnedWalkObserver.Published(
            FerruleOwnedScopeContext actual,
            FerruleInstance terminal,
            IReadOnlyList<string> canonical,
            bool identity
        )
        {
            var extraOwned = actual.FrameCount - _inheritedOwned;
            // A fresh named singleton root does not introduce a legacy traversal
            // frame. Its owned root stays authentic; relative reads retain the parent.
            var suppressFreshNamedRoot =
                !identity
                && _owner != 0
                && canonical.Count == 0
                && extraOwned == 0
                && terminal is FerruleGroup;
            var legacyProjectionIdentity = identity || suppressFreshNamedRoot;
            var legacy = Parent.LegacyView.ProjectBasicOwned(
                actual,
                _inheritedOwned,
                terminal,
                canonical,
                legacyProjectionIdentity,
                _budget
            );
            var plain =
                !legacyProjectionIdentity
                && (
                    extraOwned == 0
                    || actual.FrameAt(actual.FrameCount - 1).Path.Count != canonical.Count
                );
            var origins = legacyProjectionIdentity
                ? CopyOrigins(0, actual, false, canonical)
                : CopyOrigins(extraOwned + (plain ? 1 : 0), actual, plain, canonical);
            _budget.Charge(1);
            var paired = FerruleBasicScopeContext.Create(
                Parent.Roots,
                legacy,
                actual,
                origins,
                legacyProjectionIdentity ? Parent.LegacyContainerCost : 2
            );
            BasicOccurrenceCursor? cursor =
                identity || extraOwned == 0
                    ? null
                    : new(
                        actual.FrameCount - 1,
                        legacy.BasicCollectionCount - 1,
                        _owner,
                        actual.FrameAt(actual.FrameCount - 1).Path,
                        actual.FrameAt(actual.FrameCount - 1).Index
                    );
            var newTerminal =
                !identity
                && extraOwned > 0
                && actual.FrameAt(actual.FrameCount - 1).Path.Count == canonical.Count;
            var terminalPath =
                newTerminal ? actual.FrameAt(actual.FrameCount - 1).Path
                : !legacyProjectionIdentity ? origins[^1].Canonical
                : canonical.Count == 0 ? Array.Empty<string>()
                : actual.FrameAt(_identityOwnedSlot).Path;
            var proof = new BasicGroupTerminal(
                _owner,
                terminal,
                terminalPath,
                terminalPath,
                0,
                terminalPath.Count,
                null,
                actual.FrameCount - (newTerminal ? 1 : 0),
                legacy.Frames.Count - (legacyProjectionIdentity ? 0 : 1),
                origins.Length - (legacyProjectionIdentity ? 0 : 1),
                legacy.BasicCollectionCount - (newTerminal ? 1 : 0),
                terminalPath.Count == 0 ? null : terminalPath[^1]
            );
            _building!.Append(paired, cursor, _budget, proof);
        }

        int ICollection<ScopeContext>.Count => _building?._count ?? OriginalCount;
        bool ICollection<ScopeContext>.IsReadOnly => true;

        void ICollection<ScopeContext>.Add(ScopeContext item)
        {
            if (_finished)
                throw new NotSupportedException("Source cohort is immutable.");
            _pendingLegacy = item;
        }

        void ICollection<ScopeContext>.Clear() =>
            throw new NotSupportedException("Source cohort is immutable.");

        bool ICollection<ScopeContext>.Remove(ScopeContext item) =>
            throw new NotSupportedException("Source cohort is immutable.");

        bool ICollection<ScopeContext>.Contains(ScopeContext item) => false;

        void ICollection<ScopeContext>.CopyTo(ScopeContext[] array, int arrayIndex) =>
            throw new NotSupportedException("Source cohort is opaque.");

        IEnumerator<ScopeContext> IEnumerable<ScopeContext>.GetEnumerator() =>
            throw new NotSupportedException("Source cohort is opaque.");

        System.Collections.IEnumerator System.Collections.IEnumerable.GetEnumerator() =>
            throw new NotSupportedException("Source cohort is opaque.");

        internal void ReleaseScratch()
        {
            nuint released = (nuint)_states.Length + (nuint)_scratch.Length;
            for (var i = 0; i < _scratchCount; i++)
                released = BasicSourceAccounting.Add(released, (nuint)_scratch[i].Path.Count);
            if (_canonicalOwned)
                released = BasicSourceAccounting.Add(released, (nuint)_canonical.Count);
            _pendingLegacy = null;
            _query = null;
            _canonical = Array.Empty<string>();
            _canonicalOwned = false;
            _plain = null;
            _states = Array.Empty<State>();
            _scratch = Array.Empty<FerruleOwnedScopeContext.Observation>();
            _stateDepth = 0;
            _scratchCount = 0;
            if (released != 0)
                _budget.Release(released);
        }
    }
}
