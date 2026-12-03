using System.Globalization;

namespace Ferrule.Runtime;

public static partial class FerruleX12
{
    private sealed record CompletionSegment(Node Node, FerruleGroup Group);

    private sealed record CompletionTimestamp(
        string Date8,
        string Date6,
        string Time4,
        string Time6
    );

    private static FerruleInstance CompleteOutputView(
        Profile profile,
        FerruleInstance document,
        FerruleExecutionContext? executionContext
    )
    {
        if (profile.Grouped is not null)
            return CompleteGroupedOutputView(profile, document, executionContext);
        CompletionTimestamp timestamp = ReadCompletionTimestamp(executionContext?.CurrentDateTime);
        var segments = new List<CompletionSegment>();
        FerruleInstance populated = PopulateTrailerGroups(
            profile.Root,
            document,
            segments,
            new Budget(),
            0,
            root: true
        );
        var replacements = new Dictionary<Node, FerruleGroup>();
        CompletionSegment? isa = null,
            gs = null,
            st = null,
            se = null,
            ge = null,
            iea = null;
        int stPosition = -1,
            sePosition = -1;
        for (int index = 0; index < segments.Count; index++)
        {
            CompletionSegment segment = segments[index];
            switch (segment.Node.CachedSegmentId)
            {
                case "ISA":
                    isa = segment;
                    break;
                case "GS":
                    gs = segment;
                    break;
                case "ST":
                    st = segment;
                    stPosition = index;
                    break;
                case "SE":
                    se = segment;
                    sePosition = index;
                    break;
                case "GE":
                    ge = segment;
                    break;
                case "IEA":
                    iea = segment;
                    break;
            }
        }
        if (isa is null || gs is null || st is null)
            return populated;

        FerruleGroup isaGroup = isa.Group;
        string[] isaDefaults =
        [
            "00",
            "          ",
            "00",
            "          ",
            "ZZ",
            "",
            "ZZ",
            "",
            timestamp.Date6,
            timestamp.Time4,
            "",
            "",
            "000000000",
            profile.Autocomplete!.RequestAcknowledgement ? "1" : "0",
            "P",
            "",
        ];
        for (int index = 0; index < isaDefaults.Length; index++)
            isaGroup = FillCompletionField(isa.Node, isaGroup, index, isaDefaults[index]);
        isaGroup = NormalizeCompletionDate(isa.Node, isaGroup, 8, shortDate: true);
        isaGroup = NormalizeCompletionTime(isa.Node, isaGroup, 9, shortTime: true);
        replacements.Add(isa.Node, isaGroup);

        FerruleGroup gsGroup = FillCompletionField(gs.Node, gs.Group, 3, timestamp.Date8);
        gsGroup = FillCompletionField(gs.Node, gsGroup, 4, timestamp.Time6);
        gsGroup = NormalizeCompletionDate(gs.Node, gsGroup, 3, shortDate: false);
        gsGroup = NormalizeCompletionTime(gs.Node, gsGroup, 4, shortTime: false);
        gsGroup = FillCompletionField(gs.Node, gsGroup, 5, "1");
        replacements.Add(gs.Node, gsGroup);

        FerruleGroup stGroup = FillCompletionField(
            st.Node,
            st.Group,
            0,
            profile.Autocomplete.TransactionSet ?? ""
        );
        stGroup = FillCompletionField(st.Node, stGroup, 1, "0001");
        replacements.Add(st.Node, stGroup);

        if (se is not null)
        {
            int count = sePosition - stPosition + 1;
            FerruleGroup group = FillCompletionField(
                se.Node,
                se.Group,
                0,
                count.ToString(CultureInfo.InvariantCulture)
            );
            replacements.Add(
                se.Node,
                FillCompletionField(se.Node, group, 1, CompletionText(st.Node, stGroup, 1))
            );
        }
        if (ge is not null)
        {
            FerruleGroup group = FillCompletionField(ge.Node, ge.Group, 0, "1");
            replacements.Add(
                ge.Node,
                FillCompletionField(ge.Node, group, 1, CompletionText(gs.Node, gsGroup, 5))
            );
        }
        if (iea is not null)
        {
            FerruleGroup group = FillCompletionField(iea.Node, iea.Group, 0, "1");
            replacements.Add(
                iea.Node,
                FillCompletionField(iea.Node, group, 1, CompletionText(isa.Node, isaGroup, 12))
            );
        }
        return ReplaceCompletionGroups(
            profile.Root,
            populated,
            replacements,
            new Budget(),
            0,
            root: true
        );
    }

    // Steps address declared slots and collection occurrences, including absent
    // trailer slots. Neither caller object identity nor wire positions select an owner.
    private readonly record struct CompletionStep(bool RepeatedItem, int Index);

    private sealed class CompletionOccurrence(CompletionStep[] value)
        : IEquatable<CompletionOccurrence>
    {
        private readonly CompletionStep[] steps = value;

        internal CompletionOccurrence Child(int index) => new([.. steps, new(false, index)]);

        internal CompletionOccurrence Item(int index) => new([.. steps, new(true, index)]);

        internal CompletionOccurrence Parent(int count = 1) => new(steps[..^count]);

        public bool Equals(CompletionOccurrence? other) =>
            other is not null && steps.AsSpan().SequenceEqual(other.steps);

        public override bool Equals(object? other) =>
            other is CompletionOccurrence occurrence && Equals(occurrence);

        public override int GetHashCode()
        {
            var hash = new HashCode();
            foreach (CompletionStep step in steps)
                hash.Add(step);
            return hash.ToHashCode();
        }
    }

    private sealed record GroupedCompletionSegment(
        Node Node,
        FerruleGroup Group,
        CompletionOccurrence Key,
        int Position
    );

    private static FerruleInstance CompleteGroupedOutputView(
        Profile profile,
        FerruleInstance document,
        FerruleExecutionContext? executionContext
    )
    {
        CompletionTimestamp timestamp = ReadCompletionTimestamp(executionContext?.CurrentDateTime);
        var segments = new List<GroupedCompletionSegment>();
        var rootKey = new CompletionOccurrence([]);
        FerruleInstance populated = PopulateGroupedTrailerGroups(
            profile.Root,
            document,
            rootKey,
            segments,
            new Budget(),
            0,
            root: true
        );
        var replacements = new Dictionary<CompletionOccurrence, FerruleGroup>();
        var groupOwners =
            new Dictionary<
                CompletionOccurrence,
                (GroupedCompletionSegment Header, FerruleGroup Value)
            >();
        var transactionOwners =
            new Dictionary<
                CompletionOccurrence,
                (GroupedCompletionSegment Header, FerruleGroup Value)
            >();
        var groupTransactionCounts = new Dictionary<CompletionOccurrence, int>();
        FerruleGroup? isaValue = null;
        Node? isaNode = null;
        int groupOrdinal = 0,
            transactionOrdinal = 0;
        foreach (GroupedCompletionSegment segment in segments)
        {
            switch (segment.Node.CachedSegmentId)
            {
                case "ISA":
                    isaValue = segment.Group;
                    isaNode = segment.Node;
                    string[] isaDefaults =
                    [
                        "00",
                        "          ",
                        "00",
                        "          ",
                        "ZZ",
                        "",
                        "ZZ",
                        "",
                        timestamp.Date6,
                        timestamp.Time4,
                        "",
                        "",
                        "000000000",
                        profile.Autocomplete!.RequestAcknowledgement ? "1" : "0",
                        "P",
                        "",
                    ];
                    for (int index = 0; index < isaDefaults.Length; index++)
                        isaValue = FillCompletionField(
                            segment.Node,
                            isaValue,
                            index,
                            isaDefaults[index]
                        );
                    isaValue = NormalizeCompletionDate(segment.Node, isaValue, 8, shortDate: true);
                    isaValue = NormalizeCompletionTime(segment.Node, isaValue, 9, shortTime: true);
                    replacements.Add(segment.Key, isaValue);
                    break;
                case "GS":
                    FerruleGroup gs = FillCompletionField(
                        segment.Node,
                        segment.Group,
                        3,
                        timestamp.Date8
                    );
                    gs = FillCompletionField(segment.Node, gs, 4, timestamp.Time6);
                    gs = NormalizeCompletionDate(segment.Node, gs, 3, shortDate: false);
                    gs = NormalizeCompletionTime(segment.Node, gs, 4, shortTime: false);
                    gs = FillCompletionField(
                        segment.Node,
                        gs,
                        5,
                        (++groupOrdinal).ToString(CultureInfo.InvariantCulture)
                    );
                    groupOwners.Add(segment.Key.Parent(), (segment, gs));
                    replacements.Add(segment.Key, gs);
                    break;
                case "ST":
                    FerruleGroup st = FillCompletionField(
                        segment.Node,
                        segment.Group,
                        0,
                        profile.Autocomplete!.TransactionSet ?? ""
                    );
                    st = FillCompletionField(
                        segment.Node,
                        st,
                        1,
                        (++transactionOrdinal).ToString("D4", CultureInfo.InvariantCulture)
                    );
                    CompletionOccurrence transactionKey = segment.Key.Parent();
                    transactionOwners.Add(transactionKey, (segment, st));
                    CompletionOccurrence groupKey = transactionKey.Parent(2);
                    groupTransactionCounts[groupKey] =
                        groupTransactionCounts.GetValueOrDefault(groupKey) + 1;
                    replacements.Add(segment.Key, st);
                    break;
            }
        }
        foreach (GroupedCompletionSegment segment in segments)
        {
            switch (segment.Node.CachedSegmentId)
            {
                case "SE"
                    when transactionOwners.TryGetValue(segment.Key.Parent(), out var transaction):
                    int count = segment.Position - transaction.Header.Position + 1;
                    FerruleGroup se = FillCompletionField(
                        segment.Node,
                        segment.Group,
                        0,
                        count.ToString(CultureInfo.InvariantCulture)
                    );
                    se = FillCompletionField(
                        segment.Node,
                        se,
                        1,
                        CompletionText(transaction.Header.Node, transaction.Value, 1)
                    );
                    replacements.Add(segment.Key, se);
                    break;
                case "GE" when groupOwners.TryGetValue(segment.Key.Parent(), out var group):
                    int transactions = groupTransactionCounts.GetValueOrDefault(
                        segment.Key.Parent()
                    );
                    FerruleGroup ge = FillCompletionField(
                        segment.Node,
                        segment.Group,
                        0,
                        transactions.ToString(CultureInfo.InvariantCulture)
                    );
                    ge = FillCompletionField(
                        segment.Node,
                        ge,
                        1,
                        CompletionText(group.Header.Node, group.Value, 5)
                    );
                    replacements.Add(segment.Key, ge);
                    break;
                case "IEA" when isaNode is not null && isaValue is not null:
                    FerruleGroup iea = FillCompletionField(
                        segment.Node,
                        segment.Group,
                        0,
                        groupOwners.Count.ToString(CultureInfo.InvariantCulture)
                    );
                    iea = FillCompletionField(
                        segment.Node,
                        iea,
                        1,
                        CompletionText(isaNode, isaValue, 12)
                    );
                    replacements.Add(segment.Key, iea);
                    break;
            }
        }
        return ReplaceGroupedCompletionGroups(
            profile.Root,
            populated,
            rootKey,
            replacements,
            new Budget(),
            0,
            root: true
        );
    }

    private static FerruleInstance PopulateGroupedTrailerGroups(
        Node node,
        FerruleInstance instance,
        CompletionOccurrence key,
        List<GroupedCompletionSegment> segments,
        Budget budget,
        int depth,
        bool root = false
    )
    {
        budget.Visit(depth);
        if (node.Type is not null || instance is not FerruleGroup group)
            return instance;
        string? id = root ? null : node.CachedSegmentId;
        if (id is not null)
        {
            if (segments.Count == MaximumSegments)
                throw Limit("X12 output segment limit exceeded.");
            if (IsEnvelope(id))
                for (int index = 0; index < group.Fields.Count; index++)
                    budget.Visit(depth + 1);
            segments.Add(new(node, group, key, segments.Count));
            return instance;
        }
        IReadOnlyList<FerruleField> groupFields = group.Fields;
        for (int index = 0; index < groupFields.Count; index++)
            if (node.FindChildIndex(groupFields[index].Name) < 0)
                budget.Visit(depth + 1);
        Dictionary<string, FerruleInstance>? replacements = null;
        Node[] children = node.Children;
        bool trackKeys = node.HasEnvelopeSubtree;
        for (int childIndex = 0; childIndex < children.Length; childIndex++)
        {
            Node child = children[childIndex];
            bool present = group.TryGetField(child.Name, out FerruleInstance? value);
            bool materialized = false;
            if (!present && child.CanMaterializeTrailerCached)
            {
                value = new FerruleGroup([]);
                materialized = true;
            }
            if (value is null)
            {
                budget.Visit(depth + 1);
                continue;
            }
            CompletionOccurrence childKey = trackKeys ? key.Child(childIndex) : key;
            FerruleInstance updated;
            if (child.Repeating && value is FerruleRepeated or FerruleMappedSequence)
            {
                IReadOnlyList<FerruleInstance> items = value is FerruleRepeated repeated
                    ? repeated.Items
                    : ((FerruleMappedSequence)value).Items;
                if (items.Count > MaximumLoopInstances)
                    throw Limit("X12 output loop instance limit exceeded.");
                FerruleInstance[]? completedItems = null;
                bool trackItemKeys = child.HasEnvelopeSubtree;
                for (int itemIndex = 0; itemIndex < items.Count; itemIndex++)
                {
                    budget.Loop();
                    FerruleInstance item = items[itemIndex];
                    FerruleInstance completedItem = PopulateGroupedTrailerGroups(
                        child,
                        item,
                        trackItemKeys ? childKey.Item(itemIndex) : childKey,
                        segments,
                        budget,
                        depth + 1
                    );
                    if (completedItems is not null)
                        completedItems[itemIndex] = completedItem;
                    else if (!ReferenceEquals(completedItem, item))
                    {
                        completedItems = new FerruleInstance[items.Count];
                        for (int copyIndex = 0; copyIndex < itemIndex; copyIndex++)
                            completedItems[copyIndex] = items[copyIndex];
                        completedItems[itemIndex] = completedItem;
                    }
                }
                updated =
                    completedItems is null ? value
                    : value is FerruleRepeated ? FerruleRepeated.FromOwnedItems(completedItems)
                    : new FerruleMappedSequence(completedItems);
            }
            else
                updated = PopulateGroupedTrailerGroups(
                    child,
                    value,
                    childKey,
                    segments,
                    budget,
                    depth + 1
                );
            if (materialized || !ReferenceEquals(updated, value))
            {
                replacements ??= new Dictionary<string, FerruleInstance>(StringComparer.Ordinal);
                replacements[child.Name] = updated;
            }
        }
        if (replacements is null)
            return instance;
        var fields = new List<FerruleField>(groupFields.Count + replacements.Count);
        for (int index = 0; index < groupFields.Count; index++)
        {
            FerruleField field = groupFields[index];
            fields.Add(
                replacements.TryGetValue(field.Name, out FerruleInstance? replacement)
                    ? new FerruleField(field.Name, replacement)
                    : field
            );
        }
        for (int index = 0; index < children.Length; index++)
        {
            Node child = children[index];
            if (
                !group.TryGetField(child.Name, out _)
                && replacements.TryGetValue(child.Name, out FerruleInstance? value)
            )
                fields.Add(new FerruleField(child.Name, value));
        }
        return group.CloneFields(fields);
    }

    private static FerruleInstance ReplaceGroupedCompletionGroups(
        Node node,
        FerruleInstance instance,
        CompletionOccurrence key,
        Dictionary<CompletionOccurrence, FerruleGroup> replacements,
        Budget budget,
        int depth,
        bool root = false
    )
    {
        budget.Visit(depth);
        if (!root && replacements.TryGetValue(key, out FerruleGroup? replacement))
            return replacement;
        if (
            !node.HasEnvelopeSubtree
            || node.Type is not null
            || instance is not FerruleGroup group
            || !root && node.CachedSegmentId is not null
        )
            return instance;
        IReadOnlyList<FerruleField> groupFields = group.Fields;
        FerruleField[]? updatedFields = null;
        for (int fieldIndex = 0; fieldIndex < groupFields.Count; fieldIndex++)
        {
            FerruleField field = groupFields[fieldIndex];
            int childIndex = node.FindChildIndex(field.Name);
            if (childIndex < 0)
            {
                budget.Visit(depth + 1);
                if (updatedFields is not null)
                    updatedFields[fieldIndex] = field;
                continue;
            }
            Node child = node.Children[childIndex];
            if (!child.HasEnvelopeSubtree)
            {
                if (updatedFields is not null)
                    updatedFields[fieldIndex] = field;
                continue;
            }
            CompletionOccurrence childKey = key.Child(childIndex);
            FerruleInstance value = field.Value;
            FerruleInstance updatedValue;
            if (child.Repeating && value is FerruleRepeated or FerruleMappedSequence)
            {
                IReadOnlyList<FerruleInstance> items = value is FerruleRepeated repeated
                    ? repeated.Items
                    : ((FerruleMappedSequence)value).Items;
                if (items.Count > MaximumLoopInstances)
                    throw Limit("X12 output loop instance limit exceeded.");
                FerruleInstance[]? completedItems = null;
                for (int itemIndex = 0; itemIndex < items.Count; itemIndex++)
                {
                    budget.Loop();
                    FerruleInstance item = items[itemIndex];
                    FerruleInstance completedItem = ReplaceGroupedCompletionGroups(
                        child,
                        item,
                        childKey.Item(itemIndex),
                        replacements,
                        budget,
                        depth + 1
                    );
                    if (completedItems is not null)
                        completedItems[itemIndex] = completedItem;
                    else if (!ReferenceEquals(completedItem, item))
                    {
                        completedItems = new FerruleInstance[items.Count];
                        for (int copyIndex = 0; copyIndex < itemIndex; copyIndex++)
                            completedItems[copyIndex] = items[copyIndex];
                        completedItems[itemIndex] = completedItem;
                    }
                }
                updatedValue =
                    completedItems is null ? value
                    : value is FerruleRepeated ? FerruleRepeated.FromOwnedItems(completedItems)
                    : new FerruleMappedSequence(completedItems);
            }
            else
                updatedValue = ReplaceGroupedCompletionGroups(
                    child,
                    value,
                    childKey,
                    replacements,
                    budget,
                    depth + 1
                );
            if (updatedFields is not null)
                updatedFields[fieldIndex] = ReferenceEquals(updatedValue, value)
                    ? field
                    : new FerruleField(field.Name, updatedValue);
            else if (!ReferenceEquals(updatedValue, value))
            {
                updatedFields = new FerruleField[groupFields.Count];
                for (int copyIndex = 0; copyIndex < fieldIndex; copyIndex++)
                    updatedFields[copyIndex] = groupFields[copyIndex];
                updatedFields[fieldIndex] = new FerruleField(field.Name, updatedValue);
            }
        }
        return updatedFields is null ? instance : group.CloneOwnedFields(updatedFields);
    }

    private static CompletionTimestamp ReadCompletionTimestamp(string? value)
    {
        if (value is null)
            throw Failure(
                FerruleX12Error.Envelope,
                "X12 completion requires a supplied current dateTime."
            );
        RequireUtf8(value, MaximumDocumentBytes, "X12 completion context");
        ReadOnlySpan<char> span = value.AsSpan();
        bool valid =
            span.Length >= 19
            && span[4] == '-'
            && span[7] == '-'
            && span[10] == 'T'
            && span[13] == ':'
            && span[16] == ':'
            && Digits(span[..4])
            && Digits(span.Slice(5, 2))
            && Digits(span.Slice(8, 2))
            && Digits(span.Slice(11, 2))
            && Digits(span.Slice(14, 2))
            && Digits(span.Slice(17, 2));
        int cursor = 19;
        if (valid && cursor < span.Length && span[cursor] == '.')
        {
            int first = ++cursor;
            while (cursor < span.Length && char.IsAsciiDigit(span[cursor]))
                cursor++;
            valid = cursor > first;
        }
        valid =
            valid
            && ValidTimezone(span[cursor..])
            && DateOnly.TryParseExact(
                span[..10],
                "yyyy-MM-dd",
                CultureInfo.InvariantCulture,
                DateTimeStyles.None,
                out _
            )
            && ParseTwoDigits(span.Slice(11, 2)) <= 23
            && ParseTwoDigits(span.Slice(14, 2)) <= 59
            && ParseTwoDigits(span.Slice(17, 2)) <= 59;
        if (!valid)
            throw Failure(
                FerruleX12Error.Envelope,
                "X12 completion requires a valid supplied current dateTime."
            );
        return new(
            value[..4] + value[5..7] + value[8..10],
            value[2..4] + value[5..7] + value[8..10],
            value[11..13] + value[14..16],
            value[11..13] + value[14..16] + value[17..19]
        );
    }

    private static FerruleInstance PopulateTrailerGroups(
        Node node,
        FerruleInstance instance,
        List<CompletionSegment> segments,
        Budget budget,
        int depth,
        bool root = false
    )
    {
        budget.Visit(depth);
        if (node.Type is not null || instance is not FerruleGroup group)
            return instance;
        string? id = root ? null : node.CachedSegmentId;
        if (id is not null)
        {
            if (segments.Count == MaximumSegments)
                throw Limit("X12 output segment limit exceeded.");
            if (IsEnvelope(id))
                for (int index = 0; index < group.Fields.Count; index++)
                    budget.Visit(depth + 1);
            segments.Add(new(node, group));
            return instance;
        }
        IReadOnlyList<FerruleField> groupFields = group.Fields;
        for (int index = 0; index < groupFields.Count; index++)
            if (node.FindChildIndex(groupFields[index].Name) < 0)
                budget.Visit(depth + 1);
        Dictionary<string, FerruleInstance>? replacements = null;
        Node[] children = node.Children;
        for (int childIndex = 0; childIndex < children.Length; childIndex++)
        {
            Node child = children[childIndex];
            bool present = group.TryGetField(child.Name, out FerruleInstance? value);
            bool materialized = false;
            if (!present && child.CanMaterializeTrailerCached)
            {
                value = new FerruleGroup([]);
                materialized = true;
            }
            if (value is null)
                continue;
            FerruleInstance updated;
            if (child.Repeating && value is FerruleRepeated or FerruleMappedSequence)
            {
                IReadOnlyList<FerruleInstance> items = value is FerruleRepeated repeated
                    ? repeated.Items
                    : ((FerruleMappedSequence)value).Items;
                if (items.Count > MaximumLoopInstances)
                    throw Limit("X12 output loop instance limit exceeded.");
                FerruleInstance[]? completedItems = null;
                for (int itemIndex = 0; itemIndex < items.Count; itemIndex++)
                {
                    budget.Loop();
                    FerruleInstance item = items[itemIndex];
                    FerruleInstance completedItem = PopulateTrailerGroups(
                        child,
                        item,
                        segments,
                        budget,
                        depth + 1
                    );
                    if (completedItems is not null)
                        completedItems[itemIndex] = completedItem;
                    else if (!ReferenceEquals(completedItem, item))
                    {
                        completedItems = new FerruleInstance[items.Count];
                        for (int copyIndex = 0; copyIndex < itemIndex; copyIndex++)
                            completedItems[copyIndex] = items[copyIndex];
                        completedItems[itemIndex] = completedItem;
                    }
                }
                updated =
                    completedItems is null ? value
                    : value is FerruleRepeated ? FerruleRepeated.FromOwnedItems(completedItems)
                    : new FerruleMappedSequence(completedItems);
            }
            else
                updated = PopulateTrailerGroups(child, value, segments, budget, depth + 1);
            if (materialized || !ReferenceEquals(updated, value))
            {
                replacements ??= new Dictionary<string, FerruleInstance>(StringComparer.Ordinal);
                replacements[child.Name] = updated;
            }
        }
        if (replacements is null)
            return instance;
        var fields = new List<FerruleField>(groupFields.Count + replacements.Count);
        for (int index = 0; index < groupFields.Count; index++)
        {
            FerruleField field = groupFields[index];
            fields.Add(
                replacements.TryGetValue(field.Name, out FerruleInstance? replacement)
                    ? new FerruleField(field.Name, replacement)
                    : field
            );
        }
        for (int index = 0; index < children.Length; index++)
        {
            Node child = children[index];
            if (
                !group.TryGetField(child.Name, out _)
                && replacements.TryGetValue(child.Name, out FerruleInstance? value)
            )
                fields.Add(new FerruleField(child.Name, value));
        }
        return group.CloneFields(fields);
    }

    private static FerruleInstance ReplaceCompletionGroups(
        Node node,
        FerruleInstance instance,
        Dictionary<Node, FerruleGroup> replacements,
        Budget budget,
        int depth,
        bool root = false
    )
    {
        budget.Visit(depth);
        if (!root && replacements.TryGetValue(node, out FerruleGroup? replacement))
            return replacement;
        if (
            !node.HasEnvelopeSubtree
            || node.Type is not null
            || instance is not FerruleGroup group
            || !root && node.CachedSegmentId is not null
        )
            return instance;
        IReadOnlyList<FerruleField> groupFields = group.Fields;
        FerruleField[]? updatedFields = null;
        for (int fieldIndex = 0; fieldIndex < groupFields.Count; fieldIndex++)
        {
            FerruleField field = groupFields[fieldIndex];
            Node? child = node.TryFindChild(field.Name);
            if (child is null)
            {
                budget.Visit(depth + 1);
                if (updatedFields is not null)
                    updatedFields[fieldIndex] = field;
                continue;
            }
            if (!child.HasEnvelopeSubtree)
            {
                if (updatedFields is not null)
                    updatedFields[fieldIndex] = field;
                continue;
            }
            FerruleInstance value = field.Value;
            FerruleInstance updatedValue;
            if (child.Repeating && value is FerruleRepeated or FerruleMappedSequence)
            {
                IReadOnlyList<FerruleInstance> items = value is FerruleRepeated repeated
                    ? repeated.Items
                    : ((FerruleMappedSequence)value).Items;
                if (items.Count > MaximumLoopInstances)
                    throw Limit("X12 output loop instance limit exceeded.");
                FerruleInstance[]? completedItems = null;
                for (int itemIndex = 0; itemIndex < items.Count; itemIndex++)
                {
                    budget.Loop();
                    FerruleInstance item = items[itemIndex];
                    FerruleInstance completedItem = ReplaceCompletionGroups(
                        child,
                        item,
                        replacements,
                        budget,
                        depth + 1
                    );
                    if (completedItems is not null)
                        completedItems[itemIndex] = completedItem;
                    else if (!ReferenceEquals(completedItem, item))
                    {
                        completedItems = new FerruleInstance[items.Count];
                        for (int copyIndex = 0; copyIndex < itemIndex; copyIndex++)
                            completedItems[copyIndex] = items[copyIndex];
                        completedItems[itemIndex] = completedItem;
                    }
                }
                updatedValue =
                    completedItems is null ? value
                    : value is FerruleRepeated ? FerruleRepeated.FromOwnedItems(completedItems)
                    : new FerruleMappedSequence(completedItems);
            }
            else
                updatedValue = ReplaceCompletionGroups(
                    child,
                    value,
                    replacements,
                    budget,
                    depth + 1
                );
            if (updatedFields is not null)
                updatedFields[fieldIndex] = ReferenceEquals(updatedValue, value)
                    ? field
                    : new FerruleField(field.Name, updatedValue);
            else if (!ReferenceEquals(updatedValue, value))
            {
                updatedFields = new FerruleField[groupFields.Count];
                for (int copyIndex = 0; copyIndex < fieldIndex; copyIndex++)
                    updatedFields[copyIndex] = groupFields[copyIndex];
                updatedFields[fieldIndex] = new FerruleField(field.Name, updatedValue);
            }
        }
        return updatedFields is null ? instance : group.CloneOwnedFields(updatedFields);
    }

    private static FerruleGroup FillCompletionField(
        Node node,
        FerruleGroup group,
        int index,
        string fallback
    )
    {
        string name = node.Children[index].Name;
        if (
            group.TryGetField(name, out FerruleInstance? instance)
            && instance
                is not FerruleScalar
                {
                    Value.Kind: FerruleValueKind.Null or FerruleValueKind.JsonNull
                }
            && instance
                is not FerruleScalar
                {
                    Value.Kind: FerruleValueKind.String,
                    Value.StringValue.Length: 0
                }
        )
            return group;
        return SetCompletionField(group, name, fallback);
    }

    private static string CompletionText(Node node, FerruleGroup group, int index)
    {
        Node child = node.Children[index];
        if (
            !group.TryGetField(child.Name, out FerruleInstance? instance)
            || instance
                is FerruleScalar { Value.Kind: FerruleValueKind.Null or FerruleValueKind.JsonNull }
        )
            return child.Fixed ?? "";
        return instance is FerruleScalar { Value.Kind: FerruleValueKind.String } scalar
            ? scalar.Value.StringValue
            : "";
    }

    private static FerruleGroup SetCompletionField(FerruleGroup group, string name, string value)
    {
        var scalar = new FerruleScalar(FerruleValue.FromString(value));
        var fields = group
            .Fields.Select(field => field.Name == name ? new FerruleField(name, scalar) : field)
            .ToList();
        if (!group.TryGetField(name, out _))
            fields.Add(new FerruleField(name, scalar));
        return group.CloneFields(fields);
    }

    private static FerruleGroup NormalizeCompletionDate(
        Node node,
        FerruleGroup group,
        int index,
        bool shortDate
    ) =>
        SetCompletionField(
            group,
            node.Children[index].Name,
            CompletionDate(CompletionText(node, group, index), shortDate)
        );

    private static FerruleGroup NormalizeCompletionTime(
        Node node,
        FerruleGroup group,
        int index,
        bool shortTime
    ) =>
        SetCompletionField(
            group,
            node.Children[index].Name,
            CompletionTime(CompletionText(node, group, index), shortTime)
        );

    private static string CompletionDate(string value, bool shortDate)
    {
        RequireUtf8(value, MaximumDocumentBytes, "X12 field");
        if (value.Length == 10 && value[4] == '-' && value[7] == '-')
            value = value[..4] + value[5..7] + value[8..10];
        if (shortDate && value.Length == 8)
            value = value[2..];
        if (value.Length != (shortDate ? 6 : 8) || !Digits(value))
            throw CompletionHeaderFailure();
        return value;
    }

    private static string CompletionTime(string value, bool shortTime)
    {
        RequireUtf8(value, MaximumDocumentBytes, "X12 field");
        var compact = new System.Text.StringBuilder();
        foreach (char character in value)
        {
            if (character is '+' or '-' or 'Z')
                break;
            if (char.IsAsciiDigit(character))
            {
                if (compact.Length == (shortTime ? 6 : 8))
                    throw CompletionHeaderFailure();
                compact.Append(character);
            }
            else if (character is not (':' or '?'))
                throw CompletionHeaderFailure();
        }
        if (shortTime && compact.Length == 6)
            compact.Length = 4;
        // GS05 permits HHMM, HHMMSS, HHMMSSD or HHMMSSDD, never partial seconds.
        if (shortTime ? compact.Length != 4 : compact.Length is not (4 or 6 or 7 or 8))
            throw CompletionHeaderFailure();
        return compact.ToString();
    }

    // Native completion owns every ISA field, GS04-GS06, ST01-ST02 and both
    // trailer fields; their supplied empty values are deferred to completion.
    private static bool RepeatingEnvelopeCompletionField(string id, int index) =>
        id switch
        {
            "ISA" => true,
            "GS" => index is 3 or 4 or 5,
            "ST" or "SE" or "GE" or "IEA" => index is 0 or 1,
            _ => false,
        };

    // Port of native X12 wire completion over the written interchange segments:
    // ISA defaults and nine-digit ISA13, document-global GS06/ST02 ordinals,
    // per-owner SE01/GE01/IEA01 counts and creation of absent trailers.
    // Nonempty supplied text is retained for final envelope validation.
    private static List<Segment> CompleteRepeatingEnvelopeSegments(
        Profile profile,
        List<Segment> segments,
        FerruleExecutionContext? executionContext
    )
    {
        CompletionTimestamp timestamp = ReadCompletionTimestamp(executionContext?.CurrentDateTime);
        Autocomplete selected = profile.Autocomplete!;
        var output = new List<Segment>(segments.Count + 8);
        bool interchangeOpen = false,
            groupOpen = false,
            transactionOpen = false;
        string interchangeReference = "",
            groupReference = "",
            transactionReference = "";
        int interchangeGroups = 0,
            groupMessages = 0,
            transactionStart = 0,
            groupOrdinal = 0,
            transactionOrdinal = 0;
        for (int index = 0; index < segments.Count; index++)
        {
            Segment segment = segments[index];
            switch (segment.Id)
            {
                case "ISA":
                    FinishTransaction(null, index);
                    FinishGroup(null, index);
                    FinishInterchange(null, index);
                    string[] defaults =
                    [
                        "00",
                        "          ",
                        "00",
                        "          ",
                        "ZZ",
                        "",
                        "ZZ",
                        "",
                        timestamp.Date6,
                        timestamp.Time4,
                        "",
                        "",
                        "000000000",
                        selected.RequestAcknowledgement ? "1" : "0",
                        "P",
                        "",
                    ];
                    for (int position = 0; position < defaults.Length; position++)
                        Ensure(segment, position, defaults[position]);
                    segment.Elements[8] = CompletionDate(segment.Elements[8], shortDate: true);
                    segment.Elements[9] = CompletionTime(segment.Elements[9], shortTime: true);
                    // ISA13 is a fixed nine-digit control; final validation refuses other text.
                    if (Digits(segment.Elements[12], 1, 9))
                        segment.Elements[12] = segment.Elements[12].PadLeft(9, '0');
                    interchangeReference = segment.Elements[12];
                    interchangeOpen = true;
                    interchangeGroups = 0;
                    Push(segment);
                    break;
                case "GS":
                    FinishTransaction(null, index);
                    FinishGroup(null, index);
                    if (!interchangeOpen)
                        throw OutsideOwner(index);
                    groupOrdinal++;
                    Ensure(segment, 3, timestamp.Date8);
                    Ensure(segment, 4, timestamp.Time6);
                    segment.Elements[3] = CompletionDate(segment.Elements[3], shortDate: false);
                    segment.Elements[4] = CompletionTime(segment.Elements[4], shortTime: false);
                    groupReference = Ensure(
                        segment,
                        5,
                        groupOrdinal.ToString(CultureInfo.InvariantCulture)
                    );
                    groupOpen = true;
                    groupMessages = 0;
                    Push(segment);
                    break;
                case "ST":
                    FinishTransaction(null, index);
                    if (!groupOpen)
                        throw OutsideOwner(index);
                    transactionOrdinal++;
                    Ensure(segment, 0, selected.TransactionSet ?? "");
                    transactionReference = Ensure(
                        segment,
                        1,
                        transactionOrdinal.ToString("D4", CultureInfo.InvariantCulture)
                    );
                    transactionStart = output.Count;
                    Push(segment);
                    transactionOpen = true;
                    break;
                case "SE":
                    FinishTransaction(segment, index);
                    break;
                case "GE":
                    FinishTransaction(null, index);
                    FinishGroup(segment, index);
                    break;
                case "IEA":
                    FinishTransaction(null, index);
                    FinishGroup(null, index);
                    FinishInterchange(segment, index);
                    break;
                default:
                    Push(segment);
                    break;
            }
        }
        FinishTransaction(null, segments.Count);
        FinishGroup(null, segments.Count);
        FinishInterchange(null, segments.Count);
        return output;

        void Push(Segment segment)
        {
            if (output.Count == MaximumSegments)
                throw Limit("X12 output segment limit exceeded.");
            output.Add(segment);
        }
        void FinishTransaction(Segment? trailer, int index)
        {
            if (!transactionOpen)
            {
                if (trailer is not null)
                    throw OutsideOwner(index);
                return;
            }
            transactionOpen = false;
            Segment se = trailer ?? new Segment("SE", ["", ""]);
            Ensure(
                se,
                0,
                (output.Count - transactionStart + 1).ToString(CultureInfo.InvariantCulture)
            );
            Ensure(se, 1, transactionReference);
            Push(se);
            if (!groupOpen)
                throw OutsideOwner(index);
            groupMessages++;
        }
        void FinishGroup(Segment? trailer, int index)
        {
            if (!groupOpen)
            {
                if (trailer is not null)
                    throw OutsideOwner(index);
                return;
            }
            groupOpen = false;
            Segment ge = trailer ?? new Segment("GE", ["", ""]);
            Ensure(ge, 0, groupMessages.ToString(CultureInfo.InvariantCulture));
            Ensure(ge, 1, groupReference);
            Push(ge);
            if (!interchangeOpen)
                throw OutsideOwner(index);
            interchangeGroups++;
        }
        void FinishInterchange(Segment? trailer, int index)
        {
            if (!interchangeOpen)
            {
                if (trailer is not null)
                    throw OutsideOwner(index);
                return;
            }
            interchangeOpen = false;
            Segment iea = trailer ?? new Segment("IEA", ["", ""]);
            Ensure(iea, 0, interchangeGroups.ToString(CultureInfo.InvariantCulture));
            Ensure(iea, 1, interchangeReference);
            Push(iea);
        }
        static string Ensure(Segment segment, int position, string fallback)
        {
            if (segment.Elements[position].Length == 0)
                segment.Elements[position] = fallback;
            return segment.Elements[position];
        }
        static FerruleX12Exception OutsideOwner(int index) =>
            Failure(
                FerruleX12Error.Envelope,
                "X12 completion found an envelope segment outside its owner.",
                index
            );
    }

    private static FerruleX12Exception CompletionHeaderFailure() =>
        Failure(FerruleX12Error.Envelope, "X12 completion requires valid header dates and times.");
}
