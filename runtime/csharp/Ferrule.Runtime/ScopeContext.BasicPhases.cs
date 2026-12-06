namespace Ferrule.Runtime;

/// <summary>One witnessed source candidate; source ordinals are separate from effective phase positions.</summary>
public sealed class FerruleBasicSourceCandidate
{
    private readonly BasicOccurrenceCursor? _cursor;

    internal FerruleBasicSourceCandidate(
        FerruleBasicScopeContext context,
        FerruleRetainedSourceCohort.Witness witness,
        nuint sourceId,
        BasicOccurrenceCursor? cursor
    )
        : this(context, witness, sourceId, cursor, null) { }

    internal FerruleBasicSourceCandidate(
        FerruleBasicScopeContext context,
        FerruleRetainedSourceCohort.Witness witness,
        nuint sourceId,
        BasicOccurrenceCursor? cursor,
        BasicGroupTerminal? terminal
    )
    {
        Context = context;
        SourceWitness = witness;
        SourceId = sourceId;
        _cursor = cursor;
        GroupTerminal = terminal;
    }

    public FerruleBasicScopeContext Context { get; }
    internal FerruleRetainedSourceCohort.Witness SourceWitness { get; }
    internal nuint SourceId { get; }
    internal nuint? RawSourceOrdinal => _cursor?.RawOrdinal;
    internal bool HasNewCursor => _cursor.HasValue;
    internal BasicOccurrenceCursor? Cursor => _cursor;
    internal BasicGroupTerminal? GroupTerminal { get; }

    internal FerruleBasicSourceCandidate Copy(BasicSourceBudget budget, nuint position)
    {
        if (position == 0)
        {
            var owner =
                _cursor.HasValue && _cursor.Value.OwnerKey != 0
                    ? FerruleOwnedSourceOwner.Named(
                        Context.Roots.OwnedRoots.Name(_cursor.Value.OwnerKey)!
                    )
                    : FerruleOwnedSourceOwner.Primary;
            throw Context
                .Query(budget, owner, Array.Empty<string>())
                .Error(FerruleOwnedSourceErrorKind.InvalidPosition, index: position);
        }
        if (position > int.MaxValue)
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.LegacyPositionRange,
                requested: position,
                maximum: int.MaxValue
            );
        var context = Context.CloneBudgeted(budget, _cursor, position);
        budget.Charge(1);
        return new FerruleBasicSourceCandidate(
            context,
            SourceWitness,
            SourceId,
            _cursor,
            GroupTerminal
        );
    }

    internal BasicSortCopyCost SortCopyCost()
    {
        var name =
            _cursor.HasValue && _cursor.Value.OwnerKey != 0
                ? Context.Roots.OwnedRoots.Name(_cursor.Value.OwnerKey)
                : null;
        return Context.SortCopyCost(_cursor.HasValue, name);
    }

    /// <summary>
    /// Copies this explicitly supplied candidate and its parent. This legacy
    /// convenience does not account for source or prior cohorts retained elsewhere.
    /// Use ReindexRetainedPhase when the complete original/current holders coexist.
    /// </summary>
    public FerruleBasicSourceCandidate WithPhasePosition(nuint oneBased)
    {
        try
        {
            var budget = SourceWitness.Parent.Begin();
            Context.Seed(budget);
            return Copy(budget, oneBased);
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

internal static class BasicPhaseAdmission
{
    internal static void ValidateIds(
        int originalCount,
        BasicSourceIds original,
        BasicSourceIds current,
        BasicPhaseIndices indices
    )
    {
        // This is also the strict internal corrupted-ID test boundary. Production
        // uses allocation-free accessors over its private complete candidate arrays.
        for (var i = 0; i < original.Count; i++)
        {
            var id = original.SourceIdAt(i);
            for (var j = 0; j < i; j++)
                if (original.SourceIdAt(j) == id)
                    throw Duplicate((nuint)i, id);
            if (id != (nuint)i || id >= (nuint)originalCount)
                throw Invalid((nuint)i);
        }
        if (original.Count != originalCount)
            throw Invalid((nuint)original.Count);
        for (var i = 0; i < current.Count; i++)
        {
            var id = current.SourceIdAt(i);
            for (var j = 0; j < i; j++)
                if (current.SourceIdAt(j) == id)
                    throw Duplicate((nuint)i, id);
            if (id >= (nuint)originalCount)
                throw Invalid((nuint)i);
        }
        for (var i = 0; i < indices.Count; i++)
        {
            var index = indices.IndexAt(i);
            if (index >= (nuint)current.Count)
                throw Invalid((nuint)i);
            var id = current.SourceIdAt((int)index);
            for (var j = 0; j < i; j++)
                if (current.SourceIdAt((int)indices.IndexAt(j)) == id)
                    throw Duplicate((nuint)i, id);
        }
    }

    internal static FerruleBasicSourceBridgeException Invalid(nuint input) =>
        new(FerruleBasicSourceBridgeErrorKind.InvalidCohortWitness, inputOrdinal: input);

    internal static FerruleBasicSourceBridgeException Duplicate(nuint input, nuint candidate) =>
        new(
            FerruleBasicSourceBridgeErrorKind.DuplicatePhaseCandidate,
            inputOrdinal: input,
            candidateOrdinal: candidate
        );
}

/// <summary>Immutable ordered indices into one complete original or current phase holder.</summary>
public sealed class FerrulePhaseSelection : BasicPhaseIndices
{
    private readonly nuint[] _indices;
    private readonly BasicCompleteRows _current;

    private FerrulePhaseSelection(BasicCompleteRows current, nuint[] indices)
    {
        _current = current;
        _indices = indices;
    }

    internal BasicCompleteRows Current => _current;
    internal int Count => _indices.Length;

    internal nuint Index(int index) => _indices[index];

    int BasicPhaseIndices.Count => _indices.Length;

    nuint BasicPhaseIndices.IndexAt(int index) => _indices[index];

    public static FerrulePhaseSelection FromOriginal(
        FerruleRetainedSourceCohort current,
        ReadOnlySpan<nuint> indices
    ) => Capture(current, indices);

    public static FerrulePhaseSelection FromPhase(
        FerruleCompletePhaseCohort current,
        ReadOnlySpan<nuint> indices
    ) => Capture(current, indices);

    private static FerrulePhaseSelection Capture(
        BasicCompleteRows current,
        ReadOnlySpan<nuint> indices
    )
    {
        ArgumentNullException.ThrowIfNull(current);
        try
        {
            var witness = current.SourceWitness;
            var budget = new BasicSourceBudget(witness.Parent.Roots.Limits, true);
            var maximum = witness.Parent.Roots.Limits.MaxWalkContexts;
            BasicSourceAccounting.Limit(
                0,
                (nuint)indices.Length,
                maximum,
                FerruleBasicSourceBridgeComponent.WalkContexts
            );
            BasicSourceAccounting.Limit(
                0,
                (nuint)current.Count,
                maximum,
                FerruleBasicSourceBridgeComponent.WalkContexts
            );
            if (!witness.IsComplete)
                throw BasicPhaseAdmission.Invalid(0);
            witness.Parent.Roots.Seed(budget);
            witness.Parent.Seed(budget);
            budget.Charge((nuint)current.Count + 2); // current backing, witness and current holder
            for (var i = 0; i < current.Count; i++)
            {
                current.At(i).Context.Seed(budget);
                budget.Charge(1);
            }
            budget.Charge(BasicSourceAccounting.Multiply(2, (nuint)indices.Length));
            budget.Charge(1);
            var snapshot = new nuint[BasicSourceAccounting.ArrayLength((nuint)indices.Length)];
            indices.CopyTo(snapshot);
            // Validate exactly the completed private snapshot, never the mutable caller's span.
            for (var i = 0; i < snapshot.Length; i++)
            {
                if (snapshot[i] >= (nuint)current.Count)
                    throw BasicPhaseAdmission.Invalid((nuint)i);
                var id = current.At((int)snapshot[i]).SourceId;
                for (var j = 0; j < i; j++)
                    if (current.At((int)snapshot[j]).SourceId == id)
                        throw BasicPhaseAdmission.Duplicate((nuint)i, id);
            }
            return new FerrulePhaseSelection(current, snapshot);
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

/// <summary>One complete immutable phase output, retaining its original source witness.</summary>
public sealed class FerruleCompletePhaseCohort
    : IReadOnlyList<FerruleBasicSourceCandidate>,
        BasicCompleteRows
{
    private readonly FerruleBasicSourceCandidate[] _items;
    private readonly FerruleRetainedSourceCohort.Witness _witness;

    private FerruleCompletePhaseCohort(
        FerruleBasicSourceCandidate[] items,
        FerruleRetainedSourceCohort.Witness witness
    )
    {
        _items = items;
        _witness = witness;
    }

    public int Count => _items.Length;
    public FerruleBasicSourceCandidate this[int index] => _items[index];

    FerruleBasicSourceCandidate BasicCompleteRows.At(int index) => _items[index];

    nuint BasicSourceIds.SourceIdAt(int index) => _items[index].SourceId;

    FerruleRetainedSourceCohort.Witness BasicCompleteRows.SourceWitness => _witness;

    public IEnumerator<FerruleBasicSourceCandidate> GetEnumerator()
    {
        for (var i = 0; i < _items.Length; i++)
            yield return _items[i];
    }

    System.Collections.IEnumerator System.Collections.IEnumerable.GetEnumerator() =>
        GetEnumerator();

    internal static FerruleCompletePhaseCohort Reindex(
        FerruleBasicScopeContext parent,
        FerruleRetainedSourceCohort original,
        FerrulePhaseSelection selection
    )
    {
        ArgumentNullException.ThrowIfNull(original);
        ArgumentNullException.ThrowIfNull(selection);
        var current = selection.Current;
        var witness = original.SourceWitness;
        var limits = parent.Roots.Limits;
        var budget = new BasicSourceBudget(limits, true);
        if (
            !ReferenceEquals(parent.Roots, witness.Parent.Roots)
            || !ReferenceEquals(parent.Roots, current.SourceWitness.Parent.Roots)
        )
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.RegistryMismatch
            );
        if (
            !ReferenceEquals(parent, witness.Parent)
            || !ReferenceEquals(witness, current.SourceWitness)
        )
            throw BasicPhaseAdmission.Invalid(0);
        BasicSourceAccounting.Limit(
            0,
            (nuint)original.Count,
            limits.MaxWalkContexts,
            FerruleBasicSourceBridgeComponent.WalkContexts
        );
        BasicSourceAccounting.Limit(
            0,
            (nuint)current.Count,
            limits.MaxWalkContexts,
            FerruleBasicSourceBridgeComponent.WalkContexts
        );
        BasicSourceAccounting.Limit(
            0,
            (nuint)selection.Count,
            limits.MaxWalkContexts,
            FerruleBasicSourceBridgeComponent.WalkContexts
        );
        // Upfront opaque checks require no membership set or second ID snapshot.
        for (var i = 0; i < original.Count; i++)
            if (!ReferenceEquals(original[i].SourceWitness, witness))
                throw BasicPhaseAdmission.Invalid((nuint)i);
        for (var i = 0; i < current.Count; i++)
            if (!ReferenceEquals(current.At(i).SourceWitness, witness))
                throw BasicPhaseAdmission.Invalid((nuint)i);
        if (!witness.IsComplete)
            throw BasicPhaseAdmission.Invalid(0);
        BasicPhaseAdmission.ValidateIds(witness.OriginalCount, original, current, selection);
        parent.Roots.Seed(budget);
        parent.Seed(budget);
        budget.Charge(5); // complete original/current/output holders, witness and selection
        budget.Charge((nuint)original.Count + (nuint)current.Count + (nuint)selection.Count);
        for (var i = 0; i < original.Count; i++)
        {
            original[i].Context.Seed(budget);
            budget.Charge(1);
        }
        for (var i = 0; i < current.Count; i++)
        {
            current.At(i).Context.Seed(budget);
            budget.Charge(1);
        }
        // Both explicitly held logical sets are charged, even when their immutable backing aliases.
        budget.Charge((nuint)selection.Count);
        var output = new FerruleBasicSourceCandidate[selection.Count];
        for (var i = 0; i < output.Length; i++)
            output[i] = current.At((int)selection.Index(i)).Copy(budget, (nuint)i + 1);
        return new FerruleCompletePhaseCohort(output, witness);
    }
}

/// <summary>
/// One streaming filter operation retaining its complete original source cohort.
/// Predicate contexts remain original; Produce returns the next compact output
/// context without retaining accepted candidates or resetting the copy budget.
/// </summary>
public sealed class FerruleBasicFilterPhase
{
    private readonly FerruleRetainedSourceCohort _original;
    private readonly BasicSourceBudget _budget;
    private nuint _accepted;
    private nuint? _last;

    private FerruleBasicFilterPhase(FerruleRetainedSourceCohort original, BasicSourceBudget budget)
    {
        _original = original;
        _budget = budget;
    }

    internal static FerruleBasicFilterPhase Begin(
        FerruleBasicScopeContext parent,
        FerruleRetainedSourceCohort original
    )
    {
        ArgumentNullException.ThrowIfNull(original);
        var witness = original.SourceWitness;
        if (!ReferenceEquals(parent.Roots, witness.Parent.Roots))
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.RegistryMismatch
            );
        if (!ReferenceEquals(parent, witness.Parent) || !witness.IsComplete)
            throw BasicPhaseAdmission.Invalid(0);
        var count = original.Count;
        if (count != witness.OriginalCount)
            throw BasicPhaseAdmission.Invalid((nuint)count);
        BasicSourceAccounting.Limit(
            0,
            (nuint)count,
            parent.Roots.Limits.MaxWalkContexts,
            FerruleBasicSourceBridgeComponent.WalkContexts
        );
        for (var i = 0; i < count; i++)
        {
            var candidate = original[i];
            if (
                !ReferenceEquals(candidate.SourceWitness, witness)
                || !ReferenceEquals(candidate.Context.Roots, parent.Roots)
                || candidate.SourceId != (nuint)i
            )
                throw BasicPhaseAdmission.Invalid((nuint)i);
        }
        var budget = new BasicSourceBudget(parent.Roots.Limits, true);
        parent.Roots.Seed(budget);
        parent.Seed(budget);
        budget.Charge(3); // original holder, its witness, and this streaming phase
        budget.Charge((nuint)count); // one complete original backing, no current/selection holder
        for (var i = 0; i < count; i++)
        {
            original[i].Context.Seed(budget);
            budget.Charge(1);
        }
        return new FerruleBasicFilterPhase(original, budget);
    }

    public FerruleBasicSourceCandidate Produce(nuint originalIndex)
    {
        try
        {
            if (originalIndex >= (nuint)_original.Count)
                throw BasicPhaseAdmission.Invalid(originalIndex);
            if (_last.HasValue && originalIndex == _last.Value)
                throw BasicPhaseAdmission.Duplicate(
                    originalIndex,
                    _original[(int)originalIndex].SourceId
                );
            if (_last.HasValue && originalIndex < _last.Value)
                throw BasicPhaseAdmission.Invalid(originalIndex);
            BasicSourceAccounting.Limit(
                _accepted,
                1,
                _original.SourceWitness.Parent.Roots.Limits.MaxWalkContexts,
                FerruleBasicSourceBridgeComponent.WalkContexts
            );
            var position = BasicSourceAccounting.Add(_accepted, 1);
            // Copy changes only this source walk's introduced cursor. Its original
            // owner/raw ordinal and every enclosing phase remain authenticated.
            var result = _original[(int)originalIndex].Copy(_budget, position);
            _accepted = position;
            _last = originalIndex;
            return result;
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

internal readonly record struct BasicSortCopyCost(nuint Slots, nuint Bytes);

// Sort owns all tickets; none escape or transfer admission to another row.
internal sealed class FerruleBasicSortOperation
{
    private readonly FerruleRetainedSourceCohort _original;
    private readonly BasicSourceBudget _budget;
    private readonly byte[] _copies;

    private FerruleBasicSortOperation(
        FerruleRetainedSourceCohort original,
        BasicSourceBudget budget,
        byte copies
    )
    {
        _original = original;
        _budget = budget;
        _copies = new byte[original.Count];
        for (var i = 0; i < _copies.Length; i++)
            _copies[i] = copies;
    }

    private FerruleBasicSourceCandidate Copy(int originalId, nuint position)
    {
        if ((uint)originalId >= (uint)_copies.Length || _copies[originalId] == 0)
            throw BasicPhaseAdmission.Invalid((nuint)originalId);
        var original = _original[originalId];
        var cost = original.SortCopyCost();
        _copies[originalId]--;
        var beforeSlots = _budget.Slots.Used;
        var beforeBytes = _budget.Bytes.Used;
        // Consume only this exact prepaid copy. Normal Copy keeps all its guards
        // and charges the same counters before any predicate or target resumes.
        _budget.Slots.Release(cost.Slots);
        _budget.Bytes.Release(cost.Bytes);
        var result = original.Copy(_budget, position);
        if (_budget.Slots.Used != beforeSlots || _budget.Bytes.Used != beforeBytes)
            throw BasicPhaseAdmission.Invalid((nuint)originalId);
        return result;
    }

    internal static void ValidateOriginalIds(int originalCount, BasicSourceIds original)
    {
        for (var i = 0; i < original.Count; i++)
        {
            var id = original.SourceIdAt(i);
            if (id < (nuint)i)
                throw BasicPhaseAdmission.Duplicate((nuint)i, id);
            if (id != (nuint)i || id >= (nuint)originalCount)
                throw BasicPhaseAdmission.Invalid((nuint)i);
        }
        if (original.Count != originalCount)
            throw BasicPhaseAdmission.Invalid((nuint)original.Count);
    }

    internal static IReadOnlyList<FerruleInstance> Run(
        FerruleBasicScopeContext parent,
        FerruleRetainedSourceCohort original,
        IReadOnlyList<FerruleSortKey<FerruleBasicScopeContext>> keys,
        bool filterBeforeSort,
        Func<FerruleBasicScopeContext, bool>? predicate,
        Func<FerruleBasicScopeContext, FerruleInstance> target
    )
    {
        ArgumentNullException.ThrowIfNull(original);
        ArgumentNullException.ThrowIfNull(keys);
        ArgumentNullException.ThrowIfNull(target);
        var witness = original.SourceWitness;
        if (!ReferenceEquals(parent.Roots, witness.Parent.Roots))
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.RegistryMismatch
            );
        if (!ReferenceEquals(parent, witness.Parent) || !witness.IsComplete)
            throw BasicPhaseAdmission.Invalid(0);
        var count = original.Count;
        var keyCount = keys.Count;
        if (keyCount < 0)
            throw BasicSourceAccounting.Overflow();
        BasicSourceAccounting.Limit(
            0,
            (nuint)count,
            parent.Roots.Limits.MaxWalkContexts,
            FerruleBasicSourceBridgeComponent.WalkContexts
        );
        for (var i = 0; i < count; i++)
            if (
                !ReferenceEquals(original[i].SourceWitness, witness)
                || !ReferenceEquals(original[i].Context.Roots, parent.Roots)
            )
                throw BasicPhaseAdmission.Invalid((nuint)i);
        ValidateOriginalIds(witness.OriginalCount, original);
        var budget = new BasicSourceBudget(parent.Roots.Limits, true);
        parent.Roots.Seed(budget);
        parent.Seed(budget);
        budget.Charge((nuint)count + 3); // complete original backing, holder, witness and operation
        for (var i = 0; i < count; i++)
        {
            original[i].Context.Seed(budget);
            budget.Charge(1);
        }
        var cells = BasicSourceAccounting.Multiply((nuint)count, (nuint)keyCount);
        var keyCapacity = BasicSourceAccounting.ArrayLength(cells);
        _ = BasicSourceAccounting.ArrayLength((nuint)count);
        _ = BasicSourceAccounting.ArrayLength((nuint)keyCount);
        // Cache plus StableSort's duplicate key cells; bounded IDs/output/tickets,
        // decorated records, backing, scratch, snapshots, closures and wrappers.
        var workspace = BasicSourceAccounting.Add(
            BasicSourceAccounting.Multiply(2, cells),
            BasicSourceAccounting.Add(
                BasicSourceAccounting.Multiply(12, (nuint)count),
                BasicSourceAccounting.Add(BasicSourceAccounting.Multiply(10, (nuint)keyCount), 16)
            )
        );
        budget.Charge(workspace);
        var copies = filterBeforeSort ? (byte)1 : (byte)2;
        for (var i = 0; i < count; i++)
        {
            var cost = original[i].SortCopyCost();
            for (var j = 0; j < copies; j++)
            {
                budget.Charge(cost.Slots);
                budget.Text(cost.Bytes);
            }
        }
        // Caller key collection is read only once before any callback can mutate it.
        var snapshot = new FerruleSortKey<FerruleBasicScopeContext>[keyCount];
        for (var i = 0; i < snapshot.Length; i++)
        {
            snapshot[i] = keys[i];
            ArgumentNullException.ThrowIfNull(snapshot[i].Selector);
        }
        var cached = new FerruleValue[keyCapacity];
        var acceptedIds = new List<int>(count);
        var operation = new FerruleBasicSortOperation(original, budget, copies);
        var output = new List<FerruleInstance>(count);
        if (filterBeforeSort)
        {
            // This whole predicate pass must precede every key and target.
            for (var i = 0; i < count; i++)
                if (predicate is null || predicate(original[i].Context))
                    acceptedIds.Add(i);
        }
        else
            for (var i = 0; i < count; i++)
                acceptedIds.Add(i);
        for (var row = 0; row < acceptedIds.Count; row++)
        {
            var id = acceptedIds[row];
            for (var key = 0; key < snapshot.Length; key++)
            {
                var value = snapshot[key].Selector(original[id].Context);
                if (value.Kind == FerruleValueKind.String)
                    budget.Text(OwnedSourceAccounting.Text(value.StringValue));
                cached[checked(id * keyCount + key)] = value;
            }
        }
        var cachedKeys = new FerruleSortKey<int>[keyCount];
        for (var key = 0; key < cachedKeys.Length; key++)
        {
            var capturedKey = key; // each selector owns this immutable key index
            cachedKeys[key] = new(
                id => cached[checked(id * keyCount + capturedKey)],
                snapshot[key].Descending
            );
        }
        var sortedIds = FerruleSequences.StableSort(acceptedIds, cachedKeys);
        for (var rank = 0; rank < sortedIds.Count; rank++)
        {
            var id = sortedIds[rank];
            var sorted = operation.Copy(id, (nuint)rank + 1);
            if (!filterBeforeSort && predicate is not null && !predicate(sorted.Context))
                continue;
            var produced = filterBeforeSort ? sorted : operation.Copy(id, (nuint)output.Count + 1);
            output.Add(target(produced.Context)); // complete before the next predicate
        }
        GC.KeepAlive(original);
        return output;
    }
}

// Windows own their complete original cohort and every phase under one ledger.
// No input tree is copied and no phase helper can reset admission mid-operation.
internal sealed class FerruleBasicWindowOperation
{
    private readonly FerruleRetainedSourceCohort _original;
    private readonly BasicSourceBudget _budget;
    private readonly byte[] _copies;

    private FerruleBasicWindowOperation(
        FerruleRetainedSourceCohort original,
        BasicSourceBudget budget,
        byte copies
    )
    {
        _original = original;
        _budget = budget;
        _copies = new byte[original.Count];
        for (var i = 0; i < _copies.Length; i++)
            _copies[i] = copies;
    }

    private FerruleBasicSourceCandidate Copy(int id, nuint position)
    {
        if ((uint)id >= (uint)_copies.Length || _copies[id] == 0)
            throw BasicPhaseAdmission.Invalid((nuint)id);
        var original = _original[id];
        var cost = original.SortCopyCost();
        _copies[id]--;
        var slots = _budget.Slots.Used;
        var bytes = _budget.Bytes.Used;
        _budget.Slots.Release(cost.Slots);
        _budget.Bytes.Release(cost.Bytes);
        var result = original.Copy(_budget, position);
        if (_budget.Slots.Used != slots || _budget.Bytes.Used != bytes)
            throw BasicPhaseAdmission.Invalid((nuint)id);
        return result;
    }

    internal static IReadOnlyList<FerruleInstance> Run(
        FerruleBasicScopeContext parent,
        FerruleRetainedSourceCohort original,
        IReadOnlyList<FerruleSortKey<FerruleBasicScopeContext>> keys,
        bool filterBeforeSort,
        Func<FerruleBasicScopeContext, bool>? predicate,
        IReadOnlyList<Func<FerruleBasicScopeContext, FerruleSequenceWindow>> bounds,
        bool implicitFirst,
        Func<FerruleBasicScopeContext, FerruleInstance> target
    )
    {
        ArgumentNullException.ThrowIfNull(original);
        ArgumentNullException.ThrowIfNull(keys);
        ArgumentNullException.ThrowIfNull(bounds);
        ArgumentNullException.ThrowIfNull(target);
        var witness = original.SourceWitness;
        if (!ReferenceEquals(parent.Roots, witness.Parent.Roots))
            throw new FerruleBasicSourceBridgeException(
                FerruleBasicSourceBridgeErrorKind.RegistryMismatch
            );
        if (!ReferenceEquals(parent, witness.Parent) || !witness.IsComplete)
            throw BasicPhaseAdmission.Invalid(0);
        var count = original.Count;
        var keyCount = keys.Count;
        var boundCount = bounds.Count;
        if (keyCount < 0 || boundCount < 0)
            throw BasicSourceAccounting.Overflow();
        BasicSourceAccounting.Limit(
            0,
            (nuint)count,
            parent.Roots.Limits.MaxWalkContexts,
            FerruleBasicSourceBridgeComponent.WalkContexts
        );
        for (var i = 0; i < count; i++)
            if (
                !ReferenceEquals(original[i].SourceWitness, witness)
                || !ReferenceEquals(original[i].Context.Roots, parent.Roots)
            )
                throw BasicPhaseAdmission.Invalid((nuint)i);
        FerruleBasicSortOperation.ValidateOriginalIds(witness.OriginalCount, original);
        var windowCount = BasicSourceAccounting.Add(
            (nuint)boundCount,
            implicitFirst ? (nuint)1 : 0
        );
        var keyCells = BasicSourceAccounting.Multiply((nuint)count, (nuint)keyCount);
        var keyCapacity = BasicSourceAccounting.ArrayLength(keyCells);
        var windowCapacity = BasicSourceAccounting.ArrayLength(windowCount);
        _ = BasicSourceAccounting.ArrayLength((nuint)count);
        _ = BasicSourceAccounting.ArrayLength((nuint)keyCount);
        var hasSort = keyCount != 0;
        var preFilter = hasSort && filterBeforeSort;
        var sortedPredicates = hasSort && !preFilter && predicate is not null;
        var copies = sortedPredicates ? (byte)2 : (byte)1;
        var budget = new BasicSourceBudget(parent.Roots.Limits, true);
        parent.Roots.Seed(budget);
        parent.Seed(budget);
        budget.Charge((nuint)count + 3); // original backing, holder, witness, operation
        for (var i = 0; i < count; i++)
        {
            original[i].Context.Seed(budget);
            budget.Charge(1);
        }
        // Complete bounded ID/key/sort/output/ticket storage, callback snapshots,
        // evaluated windows, and the maximum backing produced by each window.
        var workspace = BasicSourceAccounting.Add(
            BasicSourceAccounting.Multiply(2, keyCells),
            BasicSourceAccounting.Add(
                BasicSourceAccounting.Multiply(14, (nuint)count),
                BasicSourceAccounting.Add(
                    BasicSourceAccounting.Multiply(10, (nuint)keyCount),
                    BasicSourceAccounting.Add(BasicSourceAccounting.Multiply(3, windowCount), 20)
                )
            )
        );
        workspace = BasicSourceAccounting.Add(
            workspace,
            BasicSourceAccounting.Multiply((nuint)count, windowCount)
        );
        budget.Charge(workspace);
        for (var i = 0; i < count; i++)
        {
            var cost = original[i].SortCopyCost();
            for (var copy = 0; copy < copies; copy++)
            {
                budget.Charge(cost.Slots);
                budget.Text(cost.Bytes);
            }
        }
        // Snapshot every caller-owned descriptor before invoking any effectful callback.
        var keySnapshot = new FerruleSortKey<FerruleBasicScopeContext>[keyCount];
        for (var i = 0; i < keyCount; i++)
        {
            keySnapshot[i] = keys[i];
            ArgumentNullException.ThrowIfNull(keySnapshot[i].Selector);
        }
        var boundSnapshot = new Func<FerruleBasicScopeContext, FerruleSequenceWindow>[boundCount];
        for (var i = 0; i < boundCount; i++)
        {
            boundSnapshot[i] = bounds[i];
            ArgumentNullException.ThrowIfNull(boundSnapshot[i]);
        }
        var cached = new FerruleValue[keyCapacity];
        var ids = new List<int>(count);
        var operation = new FerruleBasicWindowOperation(original, budget, copies);
        var output = new List<FerruleInstance>(count);
        if (preFilter)
        {
            for (var i = 0; i < count; i++)
                if (predicate is null || predicate(original[i].Context))
                    ids.Add(i);
        }
        else
            for (var i = 0; i < count; i++)
                ids.Add(i);
        if (hasSort)
        {
            for (var row = 0; row < ids.Count; row++)
            {
                var id = ids[row];
                for (var key = 0; key < keyCount; key++)
                {
                    var value = keySnapshot[key].Selector(original[id].Context);
                    if (value.Kind == FerruleValueKind.String)
                        budget.Text(OwnedSourceAccounting.Text(value.StringValue));
                    cached[checked(id * keyCount + key)] = value;
                }
            }
            var cachedKeys = new FerruleSortKey<int>[keyCount];
            for (var key = 0; key < keyCount; key++)
            {
                var captured = key;
                cachedKeys[key] = new(
                    id => cached[checked(id * keyCount + captured)],
                    keySnapshot[key].Descending
                );
            }
            ids = new List<int>(FerruleSequences.StableSort(ids, cachedKeys));
        }
        // This frontier is after the pre-filter/keys/sort and before the selection
        // predicate batch. Every bound is evaluated once in the authentic parent,
        // even on an empty cohort or after an earlier First(0).
        var evaluated = new FerruleSequenceWindow[windowCapacity];
        for (var i = 0; i < boundCount; i++)
            evaluated[i] = boundSnapshot[i](parent);
        if (implicitFirst)
            evaluated[^1] = FerruleSequenceWindow.First(1);
        if (!preFilter && predicate is not null)
        {
            var selected = new List<int>(count);
            for (var rank = 0; rank < ids.Count; rank++)
            {
                var id = ids[rank];
                var context = hasSort
                    ? operation.Copy(id, (nuint)rank + 1).Context
                    : original[id].Context;
                if (predicate(context))
                    selected.Add(id);
            }
            ids = selected;
        }
        var finalIds = FerruleSequences.ApplyWindows(ids, evaluated);
        for (var i = 0; i < finalIds.Count; i++)
            output.Add(target(operation.Copy(finalIds[i], (nuint)i + 1).Context));
        GC.KeepAlive(original);
        return output;
    }
}
