using System.Collections.ObjectModel;

namespace Ferrule.Runtime;

public sealed partial class ScopeContext
{
    /// <summary>
    /// Follows a source path and returns one context per flattened candidate.
    /// Repeated and document-set boundaries retain their collection identity.
    /// </summary>
    public IReadOnlyList<ScopeContext> IterateSource(params string[] path) =>
        IterateSource((IReadOnlyList<string>)path);

    public IReadOnlyList<ScopeContext> IterateSource(IReadOnlyList<string> path)
    {
        ArgumentNullException.ThrowIfNull(path);
        ValidatePath(path);

        var baseInstance = FindIterationBase(path);
        if (baseInstance is null)
        {
            return Array.Empty<ScopeContext>();
        }

        var groupedEmpty =
            path.Count == 0
            && _collections.Count != 0
            && _collections[^1].Grouped
            && ReferenceEquals(_collections[^1].Item, baseInstance);
        if (
            !groupedEmpty
            && TryWalkLinear(baseInstance, path, skipNullContainers: false, out var fast)
        )
        {
            return fast;
        }

        var prefix = groupedEmpty ? new List<string>(_collections[^1].Path) : new List<string>();
        var output = new List<ScopeContext>();
        Walk(
            baseInstance,
            path,
            0,
            prefix,
            new List<FerruleInstance>(),
            new List<CollectionIdentity>(),
            output
        );
        return new ReadOnlyCollection<ScopeContext>(output);
    }

    private bool TryWalkLinear(
        FerruleInstance baseInstance,
        IReadOnlyList<string> path,
        bool skipNullContainers,
        out IReadOnlyList<ScopeContext> result
    )
    {
        var current = baseInstance;
        for (var i = 0; i < path.Count; i++)
        {
            if (current is FerruleRepeated or FerruleDocumentSet)
            {
                result = Array.Empty<ScopeContext>();
                return false;
            }
            if (!TryGetField(current, path[i], out var next))
            {
                result = Array.Empty<ScopeContext>();
                return true;
            }
            if (
                skipNullContainers
                && next is FerruleScalar scalarNext
                && scalarNext.Value.Kind is FerruleValueKind.Null or FerruleValueKind.JsonNull
            )
            {
                result = Array.Empty<ScopeContext>();
                return true;
            }
            if (next is FerruleRepeated repeatedField)
            {
                if (i + 1 != path.Count)
                {
                    result = Array.Empty<ScopeContext>();
                    return false;
                }
                result = BuildRepeatedContexts(repeatedField.Items, CopyPath(path));
                return true;
            }
            current = next;
        }

        if (current is FerruleDocumentSet)
        {
            result = Array.Empty<ScopeContext>();
            return false;
        }
        if (current is FerruleRepeated terminalRepeated)
        {
            result = BuildRepeatedContexts(terminalRepeated.Items, CopyPath(path));
            return true;
        }
        result = Array.AsReadOnly(new[] { ExtendPlain(current) });
        return true;
    }

    private static string[] CopyPath(IReadOnlyList<string> path)
    {
        if (path.Count == 0)
            return Array.Empty<string>();
        var copy = new string[path.Count];
        for (var i = 0; i < copy.Length; i++)
            copy[i] = path[i];
        return copy;
    }

    private IReadOnlyList<ScopeContext> BuildRepeatedContexts(
        IReadOnlyList<FerruleInstance> items,
        string[] sharedPath
    )
    {
        var count = items.Count;
        if (count == 0)
            return Array.Empty<ScopeContext>();
        var frameCount = _frames.Count;
        var colCount = _collections.Count;
        var output = new ScopeContext[count];
        for (var index = 0; index < count; index++)
        {
            var item = items[index];
            var allFrames = new FerruleInstance[frameCount + 1];
            CopyFrames(allFrames);
            allFrames[frameCount] = item;

            var allCollections = new CollectionIdentity[colCount + 1];
            CopyCollections(allCollections);
            allCollections[colCount] = new CollectionIdentity(sharedPath, item, index + 1);

            output[index] = new ScopeContext(
                _jsonProjections,
                _primarySource,
                allFrames,
                allCollections,
                _executionContext,
                _dynamicSourceLoader,
                _filterMapRunState,
                _filterMapBoundary,
                _filterMapCallDepth,
                _invocationCounters
            );
        }
        return Array.AsReadOnly(output);
    }

    private ScopeContext ExtendPlain(FerruleInstance item)
    {
        var frameCount = _frames.Count;
        var allFrames = new FerruleInstance[frameCount + 1];
        CopyFrames(allFrames);
        allFrames[frameCount] = item;
        return new ScopeContext(
            _jsonProjections,
            _primarySource,
            allFrames,
            _collections,
            _executionContext,
            _dynamicSourceLoader,
            _filterMapRunState,
            _filterMapBoundary,
            _filterMapCallDepth,
            _invocationCounters
        );
    }

    internal IReadOnlyList<ScopeContext> IterateLoadedSource(
        string source,
        FerruleInstance document,
        IReadOnlyList<string> tail
    )
    {
        ArgumentException.ThrowIfNullOrEmpty(source);
        ArgumentNullException.ThrowIfNull(document);
        ArgumentNullException.ThrowIfNull(tail);
        ValidatePath(tail);
        var output = new List<ScopeContext>();
        Walk(
            document,
            tail,
            0,
            new List<string> { source },
            new List<FerruleInstance>(),
            new List<CollectionIdentity>(),
            output
        );
        return new ReadOnlyCollection<ScopeContext>(output);
    }

    /// <summary>
    /// Appends generated scalar items as an empty-path collection while
    /// retaining every parent frame and collection identity.
    /// </summary>
    public IReadOnlyList<ScopeContext> IterateGenerated(
        IReadOnlyList<FerruleValue> values,
        uint? owner = null
    )
    {
        ArgumentNullException.ThrowIfNull(values);
        var output = new ScopeContext[values.Count];
        for (var index = 0; index < values.Count; index++)
        {
            output[index] = GeneratedContext(values[index], index + 1, owner);
        }
        return new ReadOnlyCollection<ScopeContext>(output);
    }

    /// <summary>
    /// Lazily appends generated scalar items, allowing existential reducers to
    /// stop without constructing contexts for later values.
    /// </summary>
    public IEnumerable<ScopeContext> EnumerateGenerated(
        IReadOnlyList<FerruleValue> values,
        uint? owner = null
    )
    {
        ArgumentNullException.ThrowIfNull(values);
        return EnumerateGeneratedCore(values, owner);
    }

    private IEnumerable<ScopeContext> EnumerateGeneratedCore(
        IReadOnlyList<FerruleValue> values,
        uint? owner
    )
    {
        for (var index = 0; index < values.Count; index++)
        {
            yield return GeneratedContext(values[index], index + 1, owner);
        }
    }

    /// <summary>Returns the active collection's 1-based position, or 1.</summary>
    public long Position(params string[] collection) => Position((IReadOnlyList<string>)collection);

    public long Position(IReadOnlyList<string> collection)
    {
        ArgumentNullException.ThrowIfNull(collection);
        ValidatePath(collection);
        for (var index = _collections.Count - 1; index >= 0; index--)
        {
            var active = _collections[index];
            if (collection.Count == 0 || EndsWith(active.Path, collection))
            {
                return active.Index;
            }
        }
        return 1;
    }

    /// <summary>
    /// Returns a context whose innermost active collection has a compacted
    /// output position. Source instances and all outer positions are retained.
    /// </summary>
    public ScopeContext WithCompactedPosition(int index)
    {
        if (index < 1)
        {
            throw new ArgumentOutOfRangeException(nameof(index));
        }
        if (_collections.Count == 0)
        {
            return this;
        }

        var collections = new CollectionIdentity[_collections.Count];
        CopyCollections(collections);
        collections[^1] = collections[^1].JoinPosition.HasValue
            ? collections[^1] with
            {
                JoinPosition = index,
            }
            : collections[^1] with
            {
                Index = index,
            };
        return new ScopeContext(
            _jsonProjections,
            _primarySource,
            _frames,
            collections,
            _executionContext,
            _dynamicSourceLoader,
            _filterMapRunState,
            _filterMapBoundary,
            _filterMapCallDepth,
            _invocationCounters
        );
    }

    /// <summary>Copies exactly the innermost flat row block, without outward fallback.</summary>
    public void ValidateFlatRowsSource()
    {
        if (
            _primarySource is not FerruleRepeated rows
            || rows.Items.Any(row =>
                row is not FerruleGroup group
                || group.Fields.Any(field => field.Value is not FerruleScalar)
            )
        )
            throw new FerruleRuntimeException(
                FerruleRuntimeError.InvalidCurrentRows,
                "copy-current-rows construction requires a repeated collection of flat rows"
            );
    }

    /// <summary>Copies exactly the innermost flat row block, without outward fallback.</summary>
    public FerruleRepeated CopyCurrentRows()
    {
        if (
            _frames.Count == 0
            || _frames[^1] is not FerruleRepeated rows
            || rows.Items.Any(row =>
                row is not FerruleGroup group
                || group.Fields.Any(field => field.Value is not FerruleScalar)
            )
        )
        {
            throw new FerruleRuntimeException(
                FerruleRuntimeError.InvalidCurrentRows,
                "copy-current-rows construction requires a repeated collection of flat rows"
            );
        }
        return (FerruleRepeated)CloneInstance(rows);
    }

    /// <summary>Clones the innermost source group for independent target ownership.</summary>
    public FerruleGroup CopyCurrentGroup()
    {
        if (_frames.Count == 0)
        {
            throw CopyCurrentGroupError("missing context");
        }

        return _frames[^1] switch
        {
            FerruleGroup group => (FerruleGroup)CloneInstance(group),
            FerruleScalar => throw CopyCurrentGroupError("scalar"),
            FerruleRepeated => throw CopyCurrentGroupError("repeated collection"),
            FerruleMappedSequence => throw CopyCurrentGroupError("mapped sequence"),
            FerruleDocumentSet => throw CopyCurrentGroupError("document set"),
            _ => throw CopyCurrentGroupError("unknown instance"),
        };
    }

    private static FerruleRuntimeException CopyCurrentGroupError(string found) =>
        new(
            FerruleRuntimeError.CopyCurrentSourceRequiresGroup,
            $"copy-current-source construction requires a group item, got {found}",
            detail: found
        );

    private static FerruleInstance CloneInstance(FerruleInstance instance) =>
        instance switch
        {
            FerruleScalar scalar => new FerruleScalar(scalar.Value),
            FerruleGroup group => group.ExactCloneFields(
                group.Fields.Select(field => new FerruleField(
                    field.Name,
                    CloneInstance(field.Value)
                ))
            ),
            FerruleRepeated repeated => new FerruleRepeated(repeated.Items.Select(CloneInstance)),
            FerruleMappedSequence mapped => new FerruleMappedSequence(
                mapped.Items.Select(CloneInstance)
            ),
            FerruleDocumentSet documents => new FerruleDocumentSet(
                documents.Documents.Select(document => new FerruleDocument(
                    document.Path,
                    CloneInstance(document.Value),
                    document.ResolvedSourcePath
                ))
            ),
            _ => throw new InvalidOperationException("unknown Ferrule instance type"),
        };

    private FerruleInstance? FindIterationBase(
        IReadOnlyList<string> path,
        BasicWalkObserver? observed = null
    )
    {
        if (path.Count == 0)
        {
            if (_frames.Count == 0)
                return null;
            observed?.SelectedBase(_frames.Count - 1, _frames[^1]);
            return _frames[^1];
        }

        for (var index = _frames.Count - 1; index >= 0; index--)
        {
            observed?.ProbeBase(_frames[index]);
            if (TryGetField(_frames[index], path[0], out _))
            {
                observed?.SelectedBase(index, _frames[index]);
                return _frames[index];
            }
        }

        if (_frames.Count == 0)
            return null;
        observed?.SelectedBase(_frames.Count - 1, _frames[^1]);
        return _frames[^1];
    }

    public FerruleValue GeneratedPosition(uint node, uint item)
    {
        for (var index = _collections.Count - 1; index >= 0; index--)
            if (
                _collections[index].GeneratedOwner == item
                && _collections[index].GeneratedIndex is { } ordinal
            )
                return FerruleValue.FromInt64(ordinal);
        throw new FerruleRuntimeException(
            FerruleRuntimeError.GeneratedPositionUnavailable,
            $"generated position requires active sequence item {item}",
            node: node,
            generatedItem: item
        );
    }

    private ScopeContext GeneratedContext(FerruleValue value, int index, uint? owner = null)
    {
        var item = FerruleScalar.FromValue(value);
        var frameCount = _frames.Count;
        var frames = new FerruleInstance[frameCount + 1];
        CopyFrames(frames);
        frames[frameCount] = item;
        var colCount = _collections.Count;
        var collections = new CollectionIdentity[colCount + 1];
        CopyCollections(collections);
        collections[colCount] = new CollectionIdentity(
            Array.Empty<string>(),
            item,
            index,
            GeneratedOwner: owner,
            GeneratedIndex: owner.HasValue ? index : null
        );
        return new ScopeContext(
            _jsonProjections,
            _primarySource,
            frames,
            collections,
            _executionContext,
            _dynamicSourceLoader,
            _filterMapRunState,
            _filterMapBoundary,
            _filterMapCallDepth,
            _invocationCounters
        );
    }

    private void Walk(
        FerruleInstance current,
        IReadOnlyList<string> path,
        int pathIndex,
        List<string> prefix,
        List<FerruleInstance> frames,
        List<CollectionIdentity> collections,
        ICollection<ScopeContext> output,
        BasicWalkObserver? observed = null,
        bool skipNullContainers = false
    )
    {
        observed?.Enter(current, pathIndex, prefix, frames.Count, collections.Count);
        try
        {
            if (pathIndex < path.Count && current is FerruleRepeated leadingRepeated)
            {
                for (var index = 0; index < leadingRepeated.Items.Count; index++)
                {
                    var item = leadingRepeated.Items[index];
                    PushCollection(
                        item,
                        prefix,
                        index + 1,
                        frames,
                        collections,
                        observed: observed
                    );
                    Walk(
                        item,
                        path,
                        pathIndex,
                        prefix,
                        frames,
                        collections,
                        output,
                        observed,
                        skipNullContainers
                    );
                    PopCollection(frames, collections, observed);
                }
                return;
            }

            if (pathIndex == path.Count)
            {
                switch (current)
                {
                    case FerruleDocumentSet documents:
                        for (var index = 0; index < documents.Documents.Count; index++)
                        {
                            var document = documents.Documents[index];
                            PushCollection(
                                document.Value,
                                prefix,
                                index + 1,
                                frames,
                                collections,
                                document.ResolvedSourcePath ?? document.Path,
                                observed
                            );
                            AddCandidate(frames, collections, output, observed);
                            PopCollection(frames, collections, observed);
                        }
                        return;
                    case FerruleRepeated repeated:
                        for (var index = 0; index < repeated.Items.Count; index++)
                        {
                            var item = repeated.Items[index];
                            PushCollection(
                                item,
                                prefix,
                                index + 1,
                                frames,
                                collections,
                                observed: observed
                            );
                            AddCandidate(frames, collections, output, observed);
                            PopCollection(frames, collections, observed);
                        }
                        return;
                    default:
                        observed?.BeforePlain();
                        if (observed is not null)
                            GrowBasicList(frames, 1, observed);
                        observed?.Plain(current, prefix);
                        frames.Add(current);
                        AddCandidate(frames, collections, output, observed);
                        frames.RemoveAt(frames.Count - 1);
                        observed?.PlainPopped();
                        return;
                }
            }

            if (current is FerruleDocumentSet documentSet)
            {
                for (var index = 0; index < documentSet.Documents.Count; index++)
                {
                    var document = documentSet.Documents[index];
                    PushCollection(
                        document.Value,
                        prefix,
                        index + 1,
                        frames,
                        collections,
                        document.ResolvedSourcePath ?? document.Path,
                        observed
                    );
                    Walk(
                        document.Value,
                        path,
                        pathIndex,
                        prefix,
                        frames,
                        collections,
                        output,
                        observed,
                        skipNullContainers
                    );
                    PopCollection(frames, collections, observed);
                }
                return;
            }

            List<string> nextPrefix;
            if (observed is null)
                nextPrefix = new List<string>(prefix) { path[pathIndex] };
            else
            {
                var capacity = checked(prefix.Count + 1);
                observed.ReserveSlots((nuint)capacity + 1); // exact backing plus nextPrefix descriptor
                observed.ReservePath(prefix, path[pathIndex]);
                nextPrefix = new List<string>(capacity);
                nextPrefix.AddRange(prefix);
                nextPrefix.Add(path[pathIndex]);
            }
            try
            {
                if (!TryGetField(current, path[pathIndex], out var next))
                {
                    return;
                }

                observed?.ConsumedField(path[pathIndex], next);

                if (
                    skipNullContainers
                    && next is FerruleScalar scalarNext
                    && scalarNext.Value.Kind is FerruleValueKind.Null or FerruleValueKind.JsonNull
                )
                {
                    return;
                }

                if (next is FerruleRepeated repeatedField)
                {
                    IReadOnlyList<string>? sharedPath = observed is null
                        ? nextPrefix.ToArray()
                        : null;
                    for (var index = 0; index < repeatedField.Items.Count; index++)
                    {
                        var item = repeatedField.Items[index];
                        PushCollection(
                            item,
                            sharedPath ?? nextPrefix,
                            index + 1,
                            frames,
                            collections,
                            observed: observed,
                            reusePath: sharedPath is not null
                        );
                        if (pathIndex + 1 == path.Count)
                        {
                            AddCandidate(frames, collections, output, observed);
                        }
                        else
                        {
                            Walk(
                                item,
                                path,
                                pathIndex + 1,
                                nextPrefix,
                                frames,
                                collections,
                                output,
                                observed,
                                skipNullContainers
                            );
                        }
                        PopCollection(frames, collections, observed);
                    }
                    return;
                }

                Walk(
                    next,
                    path,
                    pathIndex + 1,
                    nextPrefix,
                    frames,
                    collections,
                    output,
                    observed,
                    skipNullContainers
                );
            }
            finally
            {
                if (observed is not null)
                    observed.ReleaseSlots((nuint)nextPrefix.Capacity + 1);
            }
        }
        finally
        {
            observed?.Leave();
        }
    }

    private void AddCandidate(
        IReadOnlyCollection<FerruleInstance> frames,
        IReadOnlyCollection<CollectionIdentity> collections,
        ICollection<ScopeContext> output,
        BasicWalkObserver? observed = null
    )
    {
        IReadOnlyList<FerruleInstance> frameList;
        IReadOnlyList<CollectionIdentity> collectionList;
        if (observed is not null)
        {
            observed.BeforeCandidate(frames.Count, collections.Count, output.Count);
            observed.ReserveSlots((nuint)checked(_frames.Count + frames.Count));
            observed.ReserveSlots((nuint)checked(_collections.Count + collections.Count));
            observed.ReserveSlots(5); // two Lists, two readonly wrappers and the exact legacy context
            observed.ReserveOutputCell();
            var allFrames = new List<FerruleInstance>(_frames.Count + frames.Count);
            allFrames.AddRange(_frames);
            allFrames.AddRange(frames);
            var allCollections = new List<CollectionIdentity>(
                _collections.Count + collections.Count
            );
            allCollections.AddRange(_collections);
            allCollections.AddRange(collections);
            frameList = new ReadOnlyCollection<FerruleInstance>(allFrames);
            collectionList = new ReadOnlyCollection<CollectionIdentity>(allCollections);
        }
        else
        {
            var allFrames = new FerruleInstance[_frames.Count + frames.Count];
            CopyFrames(allFrames);
            var offset = _frames.Count;
            foreach (var frame in frames)
                allFrames[offset++] = frame;
            frameList = allFrames;

            var totalCollections = _collections.Count + collections.Count;
            if (totalCollections == 0)
            {
                collectionList = Array.Empty<CollectionIdentity>();
            }
            else
            {
                var allCollections = new CollectionIdentity[totalCollections];
                CopyCollections(allCollections);
                var collectionOffset = _collections.Count;
                foreach (var collection in collections)
                    allCollections[collectionOffset++] = collection;
                collectionList = allCollections;
            }
        }
        var candidate = new ScopeContext(
            _jsonProjections,
            _primarySource,
            frameList,
            collectionList,
            _executionContext,
            _dynamicSourceLoader,
            _filterMapRunState,
            _filterMapBoundary,
            _filterMapCallDepth,
            _invocationCounters
        );
        output.Add(candidate);
        observed?.Candidate(candidate, frames.Count, collections.Count);
    }

    private static void PushCollection(
        FerruleInstance item,
        IReadOnlyList<string> path,
        int index,
        ICollection<FerruleInstance> frames,
        ICollection<CollectionIdentity> collections,
        string? documentPath = null,
        BasicWalkObserver? observed = null,
        bool reusePath = false
    )
    {
        if (observed is not null)
        {
            observed.BeforeCollectionPush();
            GrowBasicList((List<FerruleInstance>)frames, 1, observed);
            GrowBasicList((List<CollectionIdentity>)collections, 1, observed);
            observed.ReserveSlots((nuint)path.Count);
            observed.ReservePath(path, null);
            observed.ReserveSlots(1); // exact legacy collection identity object
        }
        frames.Add(item);
        collections.Add(
            new CollectionIdentity(
                reusePath ? path : path.ToArray(),
                item,
                index,
                DocumentPath: documentPath
            )
        );
        observed?.CollectionPushed(item, path, index);
    }

    private static void PopCollection(
        List<FerruleInstance> frames,
        List<CollectionIdentity> collections,
        BasicWalkObserver? observed = null
    )
    {
        var releasedPathSlots = observed is null ? 0 : collections[^1].Path.Count;
        frames.RemoveAt(frames.Count - 1);
        collections.RemoveAt(collections.Count - 1);
        if (observed is not null)
        {
            observed.ReleaseSlots((nuint)releasedPathSlots + 1);
            observed.CollectionPopped();
        }
    }

    // One allocation-free selection, retained by the authentic walk witness and
    // reused after query admission. Unsupported probes are deferred to their old
    // post-query frontier, without selecting a different frame a second time.
    internal readonly record struct BasicSourceSelection(
        int Frame,
        int ProbeFloor,
        bool HasField,
        int Count,
        string? First
    );

    internal BasicSourceSelection PreselectBasicSource(IReadOnlyList<string> path)
    {
        ArgumentNullException.ThrowIfNull(path);
        var count = path.Count;
        var first = count > 0 ? path[0] : null;
        if (count <= 0 || _frames.Count == 0)
            return new(_frames.Count - 1, _frames.Count, false, count, first);
        for (var i = _frames.Count - 1; i >= 0; i--)
        {
            if (_frames[i] is FerruleDocumentSet or FerruleMappedSequence)
                return new(i, i, false, count, first);
            if (first is not null && TryGetField(_frames[i], first, out _))
                return new(i, i, true, count, first);
        }
        return new(_frames.Count - 1, 0, false, count, first);
    }

    internal abstract class BasicWalkObserver
    {
        internal abstract nuint LegacyCapacityMaximum { get; }
        internal abstract void ReserveSlots(nuint slots);
        internal abstract void ReserveOutputCell();
        internal abstract void ReleaseSlots(nuint slots);
        internal abstract void ReservePath(IReadOnlyList<string> path, string? appended);
        internal abstract void ProbeBase(FerruleInstance current);
        internal abstract void SelectedBase(int frameIndex, FerruleInstance current);
        internal virtual IReadOnlyList<string> InitialLegacyPrefix => Array.Empty<string>();
        internal virtual int InitialLegacyPrefixCount => 0;
        internal abstract void Enter(
            FerruleInstance current,
            int consumed,
            IReadOnlyList<string> relativePrefix,
            int frameCount,
            int collectionCount
        );
        internal abstract void Leave();
        internal abstract void ConsumedField(string actualField, FerruleInstance actualChild);
        internal abstract void BeforeCollectionPush();
        internal abstract void BeforePlain();
        internal abstract void CollectionPushed(
            FerruleInstance item,
            IReadOnlyList<string> legacyPath,
            int rawPosition
        );
        internal abstract void CollectionPopped();
        internal abstract void Plain(FerruleInstance item, IReadOnlyList<string> rawPath);
        internal abstract void PlainPopped();
        internal abstract void BeforeCandidate(int newFrames, int newCollections, int count);
        internal abstract void Candidate(ScopeContext actual, int newFrames, int newCollections);
    }

    private static void GrowBasicList<T>(List<T> list, int additional, BasicWalkObserver observed)
    {
        var required = (nuint)list.Count + (nuint)additional;
        OwnedSourceAccounting.Limit(
            0,
            required,
            observed.LegacyCapacityMaximum,
            FerruleOwnedSourceLimitKind.MetadataSlots
        );
        if (required > (nuint)Array.MaxLength)
            throw OwnedSourceAccounting.Overflow(FerruleOwnedSourceLimitKind.MetadataSlots);
        if ((nuint)list.Capacity >= required)
            return;
        var oldCapacity = list.Capacity;
        observed.ReserveSlots(required);
        list.Capacity = (int)required;
        observed.ReleaseSlots((nuint)oldCapacity);
    }

    internal void IterateBasicSource(
        IReadOnlyList<string> path,
        BasicWalkObserver observed,
        ICollection<ScopeContext> output,
        BasicSourceSelection selection
    )
    {
        ArgumentNullException.ThrowIfNull(path);
        ArgumentNullException.ThrowIfNull(observed);
        ValidatePath(path);
        if (selection.Frame < 0)
            return;
        for (var i = _frames.Count - 1; i >= selection.ProbeFloor; i--)
            observed.ProbeBase(_frames[i]);
        var current = _frames[selection.Frame];
        observed.SelectedBase(selection.Frame, current);
        // The opaque holder is the output sink; it never publishes a mutable array.
        observed.ReserveSlots(3);
        var prefixCount = observed.InitialLegacyPrefixCount;
        observed.ReserveSlots((nuint)prefixCount);
        var prefix = new List<string>(prefixCount);
        for (var i = 0; i < prefixCount; i++)
        {
            observed.ReservePath(Array.Empty<string>(), observed.InitialLegacyPrefix[i]);
            prefix.Add(observed.InitialLegacyPrefix[i]);
        }
        var frames = new List<FerruleInstance>();
        var collections = new List<CollectionIdentity>();
        try
        {
            Walk(current, path, 0, prefix, frames, collections, output, observed);
        }
        finally
        {
            observed.ReleaseSlots((nuint)prefix.Capacity + 1);
            observed.ReleaseSlots((nuint)frames.Capacity + 1);
            observed.ReleaseSlots((nuint)collections.Capacity + 1);
        }
    }
}
