namespace Ferrule.Runtime;

/// <summary>An immutable paired basic view; it cannot be reconstructed from an arbitrary legacy view.</summary>
public sealed partial class FerruleBasicScopeContext
{
    private readonly BasicFrameOrigin[] _origins;

    // The documents a loading scope requested; only that scope's own walk of
    // their owner consults them.
    private FerruleOwnedDynamicDocuments.Loaded? _loading;
    private readonly int _legacyContainers;
    private readonly FerruleOwnedScopeContext _owned;

    private FerruleBasicScopeContext(
        FerruleBasicSourceRoots roots,
        ScopeContext legacy,
        FerruleOwnedScopeContext owned,
        BasicFrameOrigin[] origins,
        int legacyContainers
    )
    {
        Roots = roots;
        LegacyView = legacy;
        _owned = owned;
        _origins = origins;
        _legacyContainers = legacyContainers;
    }

    internal static FerruleBasicScopeContext Create(
        FerruleBasicSourceRoots roots,
        ScopeContext legacy,
        FerruleOwnedScopeContext owned,
        BasicFrameOrigin[] origins,
        int legacyContainers
    ) => new(roots, legacy, owned, origins, legacyContainers);

    public ScopeContext LegacyView { get; }
    internal FerruleBasicSourceRoots Roots { get; }
    internal FerruleOwnedScopeContext OwnedView => _owned;
    internal int OriginCount => _origins.Length;
    internal int LegacyContainerCost => _legacyContainers;

    internal BasicFrameOrigin OriginAt(int index) => _origins[index];

    internal bool IsPrimaryFailureRoot()
    {
        var primary = Roots.OwnedRoots.Instance(0);
        return primary is FerruleGroup
            && ReferenceEquals(_owned.Roots, Roots.OwnedRoots)
            && _owned.FrameCount == 0
            && LegacyView.IsPrimaryFailureRoot(primary, Roots.Projection)
            && _origins.Length == 2
            && _origins[0].Projection
            && _origins[0].OwnerKey == -1
            && _origins[0].Canonical.Count == 0
            && _origins[0].RawOrdinal is null
            && !_origins[1].Projection
            && _origins[1].OwnerKey == 0
            && _origins[1].Canonical.Count == 0
            && _origins[1].RawOrdinal is null;
    }

    internal bool HasPrimaryFailureNamedFallback(string collection) =>
        Roots.OwnedRoots.Instance(0) is FerruleGroup primary
        && !primary.TryGetField(collection, out _)
        && Roots.Projection.TryGetField(collection, out _);

    internal void Seed(BasicSourceBudget budget)
    {
        LegacyView.RequireBasicContext();
        budget.Charge(2); // paired and owned view descriptors
        budget.Charge((nuint)_owned.FrameCount);
        for (var i = 0; i < _owned.FrameCount; i++)
        {
            var f = _owned.FrameAt(i);
            budget.Charge((nuint)f.Path.Count);
            budget.Path(f.Path);
        }
        budget.Charge((nuint)_origins.Length);
        for (var i = 0; i < _origins.Length; i++)
        {
            budget.Charge((nuint)_origins[i].Canonical.Count);
            budget.Path(_origins[i].Canonical);
        }
        LegacyView.SeedBasicLegacy(budget);
        budget.Charge((nuint)_legacyContainers);
    }

    internal BasicSourceBudget Begin(bool phase = false)
    {
        var budget = new BasicSourceBudget(Roots.Limits, phase);
        Roots.Seed(budget);
        Seed(budget);
        return budget;
    }

    internal OwnedQuery Query(
        BasicSourceBudget budget,
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path,
        IReadOnlyList<string>? frame = null,
        nuint? legacyPathMaximum = null,
        nuint? canonicalSelectorLength = null
    ) =>
        new(
            _owned,
            owner,
            path,
            frame,
            budget.Slots,
            budget.Bytes,
            legacyPathMaximum,
            canonicalSelectorLength
        );

    public FerruleValue ResolveOwnedField(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path,
        IReadOnlyList<string>? frame = null
    )
    {
        try
        {
            var b = Begin();
            return _owned.ResolveBasicField(owner, path, frame, Query(b, owner, path, frame));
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

    /// <summary>Reads an explicit root pin using the generated exact-owner schema proof.</summary>
    public FerruleValue ResolveOwnedFieldWithRootPin(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path,
        IReadOnlyList<string>? frame,
        bool declaredNonrepeating
    )
    {
        try
        {
            var budget = Begin();
            return _owned.ResolveBasicFieldWithRootPin(
                owner,
                path,
                frame,
                Query(budget, owner, path, frame),
                declaredNonrepeating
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

    public nuint OwnedPosition(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string>? collection = null
    )
    {
        try
        {
            var b = Begin();
            return _owned.BasicPosition(
                owner,
                collection,
                Query(b, owner, collection ?? Array.Empty<string>())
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

    public FerruleValue OwnedRowDocumentPath(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string>? collection = null
    )
    {
        try
        {
            var budget = Begin();
            return _owned.BasicRowDocumentPath(
                owner,
                collection,
                Query(budget, owner, collection ?? Array.Empty<string>())
            );
        }
        catch (FerruleOwnedSourceException error)
        {
            throw FerruleRuntimeException.FromOwnedSource(error);
        }
        catch (FerruleBasicSourceBridgeException error)
        {
            throw FerruleRuntimeException.FromBasicSourceBridge(error);
        }
    }

    public FerruleValue ResolveLegacyField(
        IReadOnlyList<string> path,
        IReadOnlyList<string>? frame = null
    )
    {
        try
        {
            var b = Begin();
            _ = Query(b, FerruleOwnedSourceOwner.Primary, path, frame);
            return frame is null
                ? LegacyView.ResolveBasicSourceField(path)
                : LegacyView.ResolveBasicSourceFieldInFrame(frame, path);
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

    public long LegacyPosition(IReadOnlyList<string> collection)
    {
        try
        {
            var b = Begin();
            _ = Query(b, FerruleOwnedSourceOwner.Primary, collection);
            return LegacyView.Position(collection);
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

    public IReadOnlyList<FerruleBasicSourceCandidate> IterateSource(IReadOnlyList<string> path) =>
        WalkSourceCohort(path);

    public IReadOnlyList<FerruleBasicSourceCandidate> IterateOwnedSource(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path
    ) => WalkOwnedSourceCohort(owner, path);

    public FerruleRetainedSourceCohort WalkSourceCohort(IReadOnlyList<string> path)
    {
        try
        {
            return FerruleRetainedSourceCohort.Walk(this, path, null);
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

    public FerruleRetainedSourceCohort WalkOwnedSourceCohort(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path
    )
    {
        try
        {
            return FerruleRetainedSourceCohort.Walk(this, path, owner);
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

    /// <summary>
    /// Visits authenticated static primary failure rows after complete walk admission.
    /// Unsupported terminal rows are refused only when reached, before the callback.
    /// </summary>
    public void VisitPrimaryFailureRows(
        IReadOnlyList<string> path,
        Action<FerruleBasicScopeContext> visit
    )
    {
        ArgumentNullException.ThrowIfNull(path);
        ArgumentNullException.ThrowIfNull(visit);
        try
        {
            FerruleRetainedSourceCohort.VisitPrimaryFailureRows(this, path, visit);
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

    internal FerruleBasicScopeContext CloneBudgeted(
        BasicSourceBudget budget,
        BasicOccurrenceCursor? cursor = null,
        nuint index = 0
    )
    {
        var owner =
            cursor.HasValue && cursor.Value.OwnerKey != 0
                ? FerruleOwnedSourceOwner.Named(Roots.OwnedRoots.Name(cursor.Value.OwnerKey)!)
                : FerruleOwnedSourceOwner.Primary;
        var q = Query(budget, owner, Array.Empty<string>());
        var owned = _owned.CloneBasicObserved(q, cursor?.OwnedSlot, index);
        var legacy = LegacyView.CloneBasicLegacy(
            budget,
            cursor?.LegacySlot,
            cursor.HasValue ? (int)index : 0
        );
        budget.Charge((nuint)_origins.Length + 1);
        var origins = new BasicFrameOrigin[_origins.Length];
        for (var i = 0; i < origins.Length; i++)
        {
            budget.Charge((nuint)_origins[i].Canonical.Count);
            budget.Path(_origins[i].Canonical);
            origins[i] = _origins[i];
        }
        return new FerruleBasicScopeContext(Roots, legacy, owned, origins, 2)
        {
            _loading = _loading,
        };
    }

    public FerruleBasicScopeContext CloneView()
    {
        try
        {
            var budget = Begin();
            return CloneBudgeted(budget);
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

    internal BasicSortCopyCost SortCopyCost(bool hasCursor, string? ownerName)
    {
        var slots = BasicSourceAccounting.Add(Roots.OwnedRoots.AmbiguityReservationCount, 2);
        var ownerBytes = ownerName is null ? (nuint)0 : OwnedSourceAccounting.Text(ownerName);
        var bytes = OwnedSourceAccounting.Add(
            ownerBytes,
            ownerBytes,
            FerruleOwnedSourceLimitKind.MetadataBytes
        );
        slots = BasicSourceAccounting.Add(slots, (nuint)_owned.FrameCount + 1);
        for (var i = 0; i < _owned.FrameCount; i++)
        {
            var path = _owned.FrameAt(i).Path;
            slots = BasicSourceAccounting.Add(slots, (nuint)path.Count);
            bytes = OwnedSourceAccounting.Add(
                bytes,
                OwnedSourceAccounting.PathText(path),
                FerruleOwnedSourceLimitKind.MetadataBytes
            );
        }
        slots = BasicSourceAccounting.Add(slots, (nuint)LegacyView.Frames.Count);
        slots = BasicSourceAccounting.Add(
            slots,
            (nuint)LegacyView.BasicCollectionCount + 3 + (hasCursor ? (nuint)1 : 0)
        );
        for (var i = 0; i < LegacyView.BasicCollectionCount; i++)
            bytes = OwnedSourceAccounting.Add(
                bytes,
                OwnedSourceAccounting.PathText(LegacyView.BasicCollectionPath(i)),
                FerruleOwnedSourceLimitKind.MetadataBytes
            );
        slots = BasicSourceAccounting.Add(slots, (nuint)_origins.Length + 1);
        for (var i = 0; i < _origins.Length; i++)
        {
            slots = BasicSourceAccounting.Add(slots, (nuint)_origins[i].Canonical.Count);
            bytes = OwnedSourceAccounting.Add(
                bytes,
                OwnedSourceAccounting.PathText(_origins[i].Canonical),
                FerruleOwnedSourceLimitKind.MetadataBytes
            );
        }
        return new(BasicSourceAccounting.Add(slots, 1), bytes); // the copied candidate
    }

    /// <summary>Sorts one authentic original cohort under one bounded operation.</summary>
    public IReadOnlyList<FerruleInstance> SortRetainedSource(
        FerruleRetainedSourceCohort original,
        IReadOnlyList<FerruleSortKey<FerruleBasicScopeContext>> keys,
        bool filterBeforeSort,
        Func<FerruleBasicScopeContext, bool>? predicate,
        Func<FerruleBasicScopeContext, FerruleInstance> target
    )
    {
        try
        {
            return FerruleBasicSortOperation.Run(
                this,
                original,
                keys,
                filterBeforeSort,
                predicate,
                target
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

    /// <summary>Applies ordered windows to an authentic cohort under one cumulative phase ledger.</summary>
    public IReadOnlyList<FerruleInstance> VisitWindowedSourceCohort(
        FerruleRetainedSourceCohort original,
        IReadOnlyList<FerruleSortKey<FerruleBasicScopeContext>> keys,
        bool filterBeforeSort,
        Func<FerruleBasicScopeContext, bool>? predicate,
        IReadOnlyList<Func<FerruleBasicScopeContext, FerruleSequenceWindow>> bounds,
        bool implicitFirst,
        Func<FerruleBasicScopeContext, FerruleInstance> target
    )
    {
        try
        {
            return FerruleBasicWindowOperation.Run(
                this,
                original,
                keys,
                filterBeforeSort,
                predicate,
                bounds,
                implicitFirst,
                target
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

    public FerruleCompletePhaseCohort ReindexRetainedPhase(
        FerruleRetainedSourceCohort original,
        FerrulePhaseSelection selection
    )
    {
        try
        {
            return FerruleCompletePhaseCohort.Reindex(this, original, selection);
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

    public FerruleBasicFilterPhase BeginRetainedFilterPhase(FerruleRetainedSourceCohort original)
    {
        try
        {
            return FerruleBasicFilterPhase.Begin(this, original);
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
}
