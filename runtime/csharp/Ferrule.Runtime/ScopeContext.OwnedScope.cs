namespace Ferrule.Runtime;

/// <summary>Separate direct owned core; never substitutes for legacy ScopeContext.</summary>
public sealed partial class FerruleOwnedScopeContext
{
    // Authenticated synthetic member containers minted only by paired By,
    // AdjacentBy, StartingWith, EndingWith and IntoBlocks. Nested ordinary occurrences remain Items.
    // A Document roots one document of its owner with its Location: a loaded
    // document of an owned dynamic endpoint inside its loading scope (the logical
    // path that loaded it), or one member of a document-set endpoint inside the
    // scope walking it. It is never a position or an exact occurrence.
    internal readonly record struct Occurrence(
        int Owner,
        IReadOnlyList<string> Path,
        FerruleInstance Item,
        nuint Index,
        bool GroupMembers = false,
        bool Document = false,
        string? Location = null
    );

    internal readonly record struct Observation(
        int Owner,
        IReadOnlyList<string> Path,
        FerruleInstance Item,
        nuint Index,
        bool GroupMembers = false,
        bool Document = false,
        string? Location = null
    );

    private readonly Occurrence[] _frames;

    private FerruleOwnedScopeContext(FerruleOwnedSourceRoots roots, Occurrence[] frames)
    {
        Roots = roots;
        _frames = frames;
    }

    internal static FerruleOwnedScopeContext CreateRoot(FerruleOwnedSourceRoots roots)
    {
        var budget = new OwnedCounter(roots.SlotMaximum, FerruleOwnedSourceLimitKind.MetadataSlots);
        budget.Charge(roots.RegistryStorageCount);
        budget.Charge(1);
        return new(roots, Array.Empty<Occurrence>());
    }

    internal FerruleOwnedSourceRoots Roots { get; }
    internal int FrameCount => _frames.Length;

    internal Observation FrameAt(int index)
    {
        var f = _frames[index];
        return new(f.Owner, f.Path, f.Item, f.Index, f.GroupMembers, f.Document, f.Location);
    }

    private static bool Prefix(IReadOnlyList<string> path, IReadOnlyList<string> prefix)
    {
        if (prefix.Count > path.Count)
            return false;
        for (var i = 0; i < prefix.Count; i++)
            if (!string.Equals(path[i], prefix[i], StringComparison.Ordinal))
                return false;
        return true;
    }

    private int Match(int owner, IReadOnlyList<string>? path, bool exact)
    {
        for (var i = _frames.Length - 1; i >= 0; i--)
            if (
                _frames[i].Owner == owner
                && (!_frames[i].Document || (!exact && path is not null))
                && (
                    path is null
                    || (
                        exact
                            ? path.Count == _frames[i].Path.Count && Prefix(path, _frames[i].Path)
                            : Prefix(path, _frames[i].Path)
                    )
                )
            )
                return i;
        return -1;
    }

    private static FerruleOwnedSourceInstanceKind Kind(FerruleInstance instance) =>
        instance switch
        {
            FerruleScalar => FerruleOwnedSourceInstanceKind.Scalar,
            FerruleGroup => FerruleOwnedSourceInstanceKind.Group,
            FerruleRepeated => FerruleOwnedSourceInstanceKind.Repeated,
            FerruleDocumentSet => FerruleOwnedSourceInstanceKind.DocumentSet,
            FerruleMappedSequence => FerruleOwnedSourceInstanceKind.MappedSequence,
            _ => throw new InvalidOperationException("Unknown immutable source instance kind."),
        };

    private static bool Absent(FerruleInstance value) =>
        value is FerruleScalar { Value.Kind: FerruleValueKind.Null or FerruleValueKind.JsonNull };

    private static bool Unsupported(FerruleInstance value) =>
        value is FerruleDocumentSet or FerruleMappedSequence;

    public FerruleValue ResolveField(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path,
        IReadOnlyList<string>? frame = null
    ) => ResolveFieldCore(owner, path, frame, null);

    internal FerruleValue ResolveBasicField(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path,
        IReadOnlyList<string>? frame,
        OwnedQuery admittedQuery
    ) => ResolveFieldCore(owner, path, frame, admittedQuery);

    internal FerruleValue ResolveBasicFieldWithRootPin(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path,
        IReadOnlyList<string>? frame,
        OwnedQuery admittedQuery,
        bool declaredNonrepeating
    ) => ResolveFieldCore(owner, path, frame, admittedQuery, declaredNonrepeating);

    private FerruleValue ResolveFieldCore(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path,
        IReadOnlyList<string>? frame,
        OwnedQuery? admittedQuery,
        bool declaredNonrepeating = false
    )
    {
        var q = admittedQuery ?? new OwnedQuery(this, owner, path, frame);
        var key = Resolve(owner, q);
        if (frame is not null && !Prefix(path, frame))
            throw q.Error(FerruleOwnedSourceErrorKind.IncompatibleFramePath, path, frame);
        // The Basic path supplies the static exact-owner declaration proof.
        // An explicit empty pin selects the registered nonrepeating root, even
        // when a descendant or another owner has an active occurrence. At [] the
        // latest exact-owner occurrence alone decides member-container vs ordinary Item:
        // a newer member Item shadows its older root group, never another owner's.
        var rootGroup = Match(key, Array.Empty<string>(), true);
        var registeredRoot =
            frame is { Count: 0 }
            && (
                (declaredNonrepeating && RootOf(key) is not FerruleRepeated)
                || (rootGroup >= 0 && _frames[rootGroup].GroupMembers)
            );
        var selected = registeredRoot ? -1 : Match(key, frame ?? path, frame is not null);
        if (frame is not null && selected < 0 && !registeredRoot)
            throw q.Error(FerruleOwnedSourceErrorKind.InactiveSourceFrame, collection: frame);
        var current = selected < 0 ? RootOf(key) : _frames[selected].Item;
        var consumed = selected < 0 ? 0 : _frames[selected].Path.Count;
        if (selected >= 0 && _frames[selected].GroupMembers)
        {
            var members = (FerruleRepeated)current;
            if (members.Items.Count == 0)
                return FerruleValue.Null;
            current = members.Items[0];
        }
        while (true)
        {
            if (current is FerruleRepeated)
                throw q.Error(
                    FerruleOwnedSourceErrorKind.UniteratedRepetition,
                    path,
                    segment: (nuint)consumed
                );
            if (Unsupported(current))
                throw q.Error(
                    FerruleOwnedSourceErrorKind.UnsupportedSourceKind,
                    path,
                    found: Kind(current)
                );
            if (consumed == path.Count)
            {
                if (current is FerruleScalar scalar)
                    return scalar.Value;
                throw q.Error(
                    FerruleOwnedSourceErrorKind.Traversal,
                    path,
                    found: Kind(current),
                    traversal: FerruleOwnedSourceTraversalKind.ExpectedScalar
                );
            }
            if (Absent(current))
                return FerruleValue.Null;
            if (current is not FerruleGroup group)
                throw q.Error(
                    FerruleOwnedSourceErrorKind.Traversal,
                    path,
                    segment: (nuint)consumed,
                    found: Kind(current),
                    traversal: FerruleOwnedSourceTraversalKind.CannotTraverse
                );
            if (!group.TryGetField(path[consumed], out var next))
                return FerruleValue.Null;
            current = next;
            consumed++;
        }
    }

    public nuint Position(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string>? collection = null
    ) => PositionCore(owner, collection, null);

    internal nuint BasicPosition(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string>? collection,
        OwnedQuery admittedQuery
    ) => PositionCore(owner, collection, admittedQuery);

    private nuint PositionCore(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string>? collection,
        OwnedQuery? admittedQuery
    )
    {
        var q = admittedQuery
            ?? new OwnedQuery(this, owner, collection ?? Array.Empty<string>(), null);
        var key = Resolve(owner, q);
        var selected = Match(key, collection, true);
        if (selected < 0)
            throw q.Error(FerruleOwnedSourceErrorKind.InactiveSourceFrame, collection: collection);
        return _frames[selected].Index;
    }

    /// <summary>Reads exact-owner physical row metadata without ancestor or member fallback.</summary>
    public FerruleValue RowDocumentPath(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string>? collection = null
    ) => RowDocumentPathCore(owner, collection, null);

    internal FerruleValue BasicRowDocumentPath(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string>? collection,
        OwnedQuery admittedQuery
    ) => RowDocumentPathCore(owner, collection, admittedQuery);

    private FerruleValue RowDocumentPathCore(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string>? collection,
        OwnedQuery? admittedQuery
    )
    {
        var query = admittedQuery
            ?? new OwnedQuery(this, owner, collection ?? Array.Empty<string>(), null);
        var key = Roots.Resolve(owner, query);
        var selected = collection is { Count: 0 } ? -1 : Match(key, collection, true);
        if (collection is { Count: > 0 } && selected < 0)
            throw query.Error(
                FerruleOwnedSourceErrorKind.InactiveSourceFrame,
                collection: collection
            );
        var current = selected < 0 ? RootOf(key) : _frames[selected].Item;
        if (current is not FerruleGroup group || group.SourceOrigin is null)
            throw query.Error(
                FerruleOwnedSourceErrorKind.MissingRowDocumentPath,
                collection: collection
            );
        return FerruleValue.FromString(group.SourceOrigin.Document.SourcePath);
    }

    public FerruleOwnedScopeContext WithPosition(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string>? collection,
        nuint index
    )
    {
        var q = new OwnedQuery(this, owner, collection ?? Array.Empty<string>(), null);
        var key = Resolve(owner, q);
        var selected = Match(key, collection, true);
        if (selected < 0)
            throw q.Error(FerruleOwnedSourceErrorKind.InactiveSourceFrame, collection: collection);
        if (index == 0)
            throw q.Error(FerruleOwnedSourceErrorKind.InvalidPosition, index: index);
        var copy = CopyFrames(q, _frames);
        copy[selected] = copy[selected] with { Index = index };
        q.Slots.Charge(1);
        return new(Roots, copy);
    }

    public FerruleOwnedScopeContext CloneView()
    {
        var q = new OwnedQuery(this, FerruleOwnedSourceOwner.Primary, Array.Empty<string>(), null);
        var copy = CopyFrames(q, _frames);
        q.Slots.Charge(1);
        return new(Roots, copy);
    }

    private static Occurrence[] CopyFrames(OwnedQuery q, IReadOnlyList<Occurrence> frames)
    {
        nuint slots = (nuint)frames.Count;
        nuint text = 0;
        for (var i = 0; i < frames.Count; i++)
        {
            slots = OwnedSourceAccounting.Add(
                slots,
                (nuint)frames[i].Path.Count,
                FerruleOwnedSourceLimitKind.MetadataSlots
            );
            text = OwnedSourceAccounting.Add(
                text,
                OwnedSourceAccounting.PathText(frames[i].Path),
                FerruleOwnedSourceLimitKind.MetadataBytes
            );
        }
        q.Slots.Charge(slots);
        q.Bytes.Charge(text);
        var copy = new Occurrence[frames.Count];
        for (var i = 0; i < copy.Length; i++)
            copy[i] = frames[i];
        return copy;
    }

    internal static FerruleOwnedScopeContext FromBasicObserved(
        FerruleOwnedSourceRoots roots,
        ReadOnlySpan<Observation> observed,
        OwnedQuery query
    )
    {
        if (!ReferenceEquals(roots, query.Roots))
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.RegistryMismatch
            );
        OwnedSourceAccounting.Limit(
            0,
            (nuint)observed.Length,
            roots.Limits.MaxActiveFrames,
            FerruleOwnedSourceLimitKind.Frames
        );
        nuint cells = (nuint)observed.Length;
        for (var i = 0; i < observed.Length; i++)
        {
            var frame = observed[i];
            if (frame.Owner < 0 || (nuint)frame.Owner >= roots.RegistryCount)
                throw new FerruleBasicSourceBridgeException(
                    FerruleBasicSourceBridgeErrorKind.InvalidDeclarationWitness,
                    declarationIndex: frame.Owner > 0 ? (nuint?)frame.Owner - 1 : null,
                    declaredCount: roots.RegistryCount - 1
                );
            OwnedSourceAccounting.Limit(
                0,
                (nuint)frame.Path.Count,
                roots.Limits.MaxPathSegments,
                FerruleOwnedSourceLimitKind.PathSegments
            );
            cells = BasicSourceAccounting.Add(cells, (nuint)frame.Path.Count);
            query.Bytes.Charge(OwnedSourceAccounting.PathText(frame.Path));
        }
        query.Slots.Charge(BasicSourceAccounting.Add(cells, 1));
        var copy = new Occurrence[observed.Length];
        for (var i = 0; i < copy.Length; i++)
        {
            var f = observed[i];
            // The scratch witness can be dropped after this publication. Each
            // output owns its separately admitted immutable path snapshot.
            var path = new string[f.Path.Count];
            for (var j = 0; j < path.Length; j++)
                path[j] = f.Path[j];
            copy[i] = new(f.Owner, path, f.Item, f.Index, f.GroupMembers, f.Document, f.Location);
        }
        return new FerruleOwnedScopeContext(roots, copy);
    }

    internal FerruleOwnedScopeContext CloneBasicObserved(
        OwnedQuery query,
        int? slot = null,
        nuint index = 0
    )
    {
        if (!ReferenceEquals(Roots, query.Roots))
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.RegistryMismatch
            );
        if (slot.HasValue && (uint)slot.Value >= (uint)_frames.Length)
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.InvalidCohortWitness
            );
        var copy = CopyFrames(query, _frames);
        if (slot.HasValue)
            copy[slot.Value] = copy[slot.Value] with { Index = index };
        query.Slots.Charge(1);
        return new FerruleOwnedScopeContext(Roots, copy);
    }

    private readonly record struct Task(
        FerruleInstance Instance,
        int Consumed,
        int Depth,
        int Next = -1
    );

    public IReadOnlyList<FerruleOwnedScopeContext> IterateSource(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path
    ) => IterateSourceCore(owner, path, null);

    internal IReadOnlyList<FerruleOwnedScopeContext> IterateBasicSource(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path,
        BasicOwnedWalkObserver observed
    ) => IterateSourceCore(owner, path, observed);

    private IReadOnlyList<FerruleOwnedScopeContext> IterateSourceCore(
        FerruleOwnedSourceOwner owner,
        IReadOnlyList<string> path,
        BasicOwnedWalkObserver? observed
    )
    {
        var q = observed is null
            ? new OwnedQuery(this, owner, path, null)
            : observed.CreateQuery(this, owner, path);
        var key = Resolve(owner, q);
        var identity = Match(key, path, true);
        if (identity >= 0 && !_frames[identity].GroupMembers)
        {
            var identityItem = _frames[identity].Item;
            observed?.SelectedBase(key, identityItem, _frames[identity].Path.Count, true, identity);
            // Legacy source walking can witness null occurrences. Only the paired
            // bridge can transfer those; it must prune before the identity shortcut.
            if (observed is not null && Absent(identityItem))
                return Array.Empty<FerruleOwnedScopeContext>();
            observed?.BeforePublication(_frames.Length, identityItem, path, true);
            OwnedSourceAccounting.Limit(
                0,
                1,
                Roots.Limits.MaxWalkContexts,
                FerruleOwnedSourceLimitKind.WalkContexts
            );
            var copy = CopyFrames(q, _frames);
            q.Slots.Charge(observed is null ? (nuint)2 : 1);
            var identityContext = new FerruleOwnedScopeContext(Roots, copy);
            observed?.Published(identityContext, identityItem, path, true);
            return observed is null
                ? Array.AsReadOnly(new[] { identityContext })
                : Array.Empty<FerruleOwnedScopeContext>();
        }
        var selected = Match(key, path, false);
        var current = selected < 0 ? RootOf(key) : _frames[selected].Item;
        var consumed = selected < 0 ? 0 : _frames[selected].Path.Count;
        observed?.SelectedBase(key, current, consumed, false, selected);
        observed?.BeforeWalkBuffers();
        var frames = new OwnedBuffer<Occurrence>(
            q.Slots,
            Roots.Limits.MaxActiveFrames,
            FerruleOwnedSourceLimitKind.Frames
        );
        var tasks = new OwnedBuffer<Task>(
            q.Slots,
            OwnedSourceAccounting.Tasks(Roots.Limits),
            FerruleOwnedSourceLimitKind.MetadataSlots
        );
        var output = new OwnedBuffer<FerruleOwnedScopeContext>(
            q.Slots,
            Roots.Limits.MaxWalkContexts,
            FerruleOwnedSourceLimitKind.WalkContexts
        );
        void PushFrame(Occurrence item)
        {
            OwnedSourceAccounting.Limit(
                (nuint)frames.Count,
                1,
                Roots.Limits.MaxActiveFrames,
                FerruleOwnedSourceLimitKind.Frames
            );
            if (frames.NeedsGrowth)
                for (var i = 0; i < frames.Count; i++)
                    q.Bytes.Charge(OwnedSourceAccounting.PathText(frames[i].Path));
            q.Slots.Charge((nuint)item.Path.Count);
            q.Bytes.Charge(OwnedSourceAccounting.PathText(item.Path));
            frames.Push(item);
        }
        void Truncate(int depth)
        {
            while (frames.Count > depth)
            {
                var item = frames.Pop();
                q.Slots.Release((nuint)item.Path.Count);
            }
        }
        void Emit(FerruleInstance actualTerminal)
        {
            observed?.BeforePublication(frames.Count, actualTerminal, path, false);
            OwnedSourceAccounting.Limit(
                (nuint)output.Count,
                1,
                Roots.Limits.MaxWalkContexts,
                FerruleOwnedSourceLimitKind.WalkContexts
            );
            nuint slots = (nuint)frames.Count;
            nuint text = 0;
            for (var i = 0; i < frames.Count; i++)
            {
                slots = OwnedSourceAccounting.Add(
                    slots,
                    (nuint)frames[i].Path.Count,
                    FerruleOwnedSourceLimitKind.MetadataSlots
                );
                text = OwnedSourceAccounting.Add(
                    text,
                    OwnedSourceAccounting.PathText(frames[i].Path),
                    FerruleOwnedSourceLimitKind.MetadataBytes
                );
            }
            q.Slots.Charge(slots);
            q.Bytes.Charge(text);
            q.Slots.Charge(1);
            var snapshot = new Occurrence[frames.Count];
            for (var i = 0; i < snapshot.Length; i++)
                snapshot[i] = frames[i];
            var actualContext = new FerruleOwnedScopeContext(Roots, snapshot);
            output.Push(actualContext);
            observed?.Published(actualContext, actualTerminal, path, false);
        }
        try
        {
            for (var i = 0; i < _frames.Length; i++)
                PushFrame(_frames[i]);
            tasks.Push(new(current, consumed, frames.Count));
            while (tasks.Count != 0)
            {
                var task = tasks.Pop();
                Truncate(task.Depth);
                var item = task.Instance;
                var offset = task.Consumed;
                if (task.Next >= 0)
                {
                    var repeated = (FerruleRepeated)item;
                    if (task.Next == repeated.Items.Count)
                        continue;
                    tasks.Push(task with { Next = task.Next + 1 });
                    // Frame/path admission precedes the new retained path array.
                    OwnedSourceAccounting.Limit(
                        (nuint)frames.Count,
                        1,
                        Roots.Limits.MaxActiveFrames,
                        FerruleOwnedSourceLimitKind.Frames
                    );
                    q.Slots.Charge((nuint)offset);
                    nuint text = 0;
                    for (var i = 0; i < offset; i++)
                        text = OwnedSourceAccounting.Add(
                            text,
                            OwnedSourceAccounting.Text(path[i]),
                            FerruleOwnedSourceLimitKind.MetadataBytes
                        );
                    q.Bytes.Charge(text);
                    var prefix = new string[offset];
                    for (var i = 0; i < offset; i++)
                        prefix[i] = path[i];
                    // Prefix slots/text already charged; only capacity/growth costs remain.
                    if (frames.NeedsGrowth)
                        for (var i = 0; i < frames.Count; i++)
                            q.Bytes.Charge(OwnedSourceAccounting.PathText(frames[i].Path));
                    frames.Push(
                        new(
                            key,
                            Array.AsReadOnly(prefix),
                            repeated.Items[task.Next],
                            (nuint)task.Next + 1
                        )
                    );
                    tasks.Push(new(repeated.Items[task.Next], offset, frames.Count));
                    continue;
                }
                while (true)
                {
                    if (Absent(item))
                        break;
                    if (Unsupported(item))
                        throw q.Error(
                            FerruleOwnedSourceErrorKind.UnsupportedSourceKind,
                            path,
                            found: Kind(item)
                        );
                    if (item is FerruleRepeated)
                    {
                        tasks.Push(new(item, offset, frames.Count, 0));
                        break;
                    }
                    if (offset == path.Count)
                    {
                        Emit(item);
                        break;
                    }
                    if (item is not FerruleGroup group)
                        throw q.Error(
                            FerruleOwnedSourceErrorKind.Traversal,
                            path,
                            segment: (nuint)offset,
                            found: Kind(item),
                            traversal: FerruleOwnedSourceTraversalKind.CannotTraverse
                        );
                    if (!group.TryGetField(path[offset], out var next))
                        break;
                    item = next;
                    offset++;
                }
            }
            return observed is null ? output.Retain() : Array.Empty<FerruleOwnedScopeContext>();
        }
        finally
        {
            Truncate(0);
            frames.ReleaseStorage();
            tasks.ReleaseStorage();
            if (observed is not null)
                output.ReleaseStorage();
        }
    }

    internal interface BasicOwnedWalkObserver
    {
        OwnedQuery CreateQuery(
            FerruleOwnedScopeContext current,
            FerruleOwnedSourceOwner owner,
            IReadOnlyList<string> path
        );
        void BeforeWalkBuffers();
        void SelectedBase(
            int ownerKey,
            FerruleInstance actual,
            int consumed,
            bool identity,
            int selectedSlot
        );
        void BeforePublication(
            int frameCount,
            FerruleInstance actualTerminal,
            IReadOnlyList<string> fullCanonicalPath,
            bool identity
        );
        void Published(
            FerruleOwnedScopeContext actualContext,
            FerruleInstance actualTerminal,
            IReadOnlyList<string> fullCanonicalPath,
            bool identity
        );
    }
}
