using System.Globalization;

namespace Ferrule.Runtime;

public static partial class FerruleX12
{
    private sealed class Cursor(List<Segment> segments, Syntax syntax, Profile profile)
    {
        internal List<Segment> Segments { get; } = segments;
        internal Syntax Syntax =>
            Position < Segments.Count ? Segments[Position].ReadSyntax ?? syntax : syntax;
        internal Profile Profile { get; } = profile;
        internal HashSet<string> DeclaredIds { get; } =
            profile.DeclaredIds
            ?? new(DeclaredSegmentIds(profile.Root, root: true), StringComparer.Ordinal);
        internal int Position { get; set; }
        internal int Loops { get; set; }
        internal Budget Budget { get; } = new();
    }

    private static IEnumerable<string> DeclaredSegmentIds(Node node, bool root = false)
    {
        if (!root && SegmentId(node.Name) is { } id)
        {
            yield return id;
            yield break;
        }
        foreach (Node child in node.Children)
        foreach (string childId in DeclaredSegmentIds(child))
            yield return childId;
    }

    private static bool Matches(Node node, Segment segment, Syntax syntax)
    {
        if (node.CachedSegmentId != segment.Id)
            return false;
        if (!node.HasFixedConstraint)
            return true;
        Node[] children = node.Children;
        string[] elements = segment.Elements;
        for (int index = 0; index < children.Length; index++)
        {
            Node element = children[index];
            if (!element.HasFixedConstraint)
                continue;
            string raw = index < elements.Length ? elements[index] : "";
            if (element.Type is not null)
            {
                if (element.Fixed is not null && raw != element.Fixed)
                    return false;
            }
            else
            {
                string[] components = raw.Split(syntax.Component);
                Node[] subChildren = element.Children;
                for (int at = 0; at < subChildren.Length; at++)
                    if (
                        subChildren[at].Fixed is { } fixedValue
                        && (at < components.Length ? components[at] : "") != fixedValue
                    )
                        return false;
            }
        }
        return true;
    }

    private static bool AnyTriggerMatches(Node[] triggers, Segment segment, Syntax syntax)
    {
        for (int index = 0; index < triggers.Length; index++)
            if (Matches(triggers[index], segment, syntax))
                return true;
        return false;
    }

    private static void SkipUnmatched(Cursor cursor, Node[] expectations)
    {
        while (cursor.Position < cursor.Segments.Count)
        {
            Segment segment = cursor.Segments[cursor.Position];
            // A known segment ID with a malformed qualifier remains declared
            // data. Matches selects its owner; leniency never discards it.
            if (cursor.DeclaredIds.Contains(segment.Id))
                return;
            for (int index = 0; index < expectations.Length; index++)
                if (expectations[index].CachedSegmentId == segment.Id)
                    return;
            cursor.Position++;
        }
    }

    private static Node[] CombineTriggers(Node[] first, Node[] second)
    {
        if (first.Length == 0)
            return second;
        if (second.Length == 0)
            return first;
        var combined = new Node[first.Length + second.Length];
        Array.Copy(first, 0, combined, 0, first.Length);
        Array.Copy(second, 0, combined, first.Length, second.Length);
        return combined;
    }

    private static Node[] BuildChildFollow(Node[] siblings, int startIndex, Node[] follow)
    {
        int total = follow.Length;
        for (int index = startIndex; index < siblings.Length; index++)
            total += siblings[index].CachedTriggers.Length;
        if (total == 0)
            return [];
        var result = new Node[total];
        int offset = 0;
        for (int index = startIndex; index < siblings.Length; index++)
        {
            Node[] triggers = siblings[index].CachedTriggers;
            Array.Copy(triggers, 0, result, offset, triggers.Length);
            offset += triggers.Length;
        }
        Array.Copy(follow, 0, result, offset, follow.Length);
        return result;
    }

    private static FerruleInstance ReadContainer(
        Node node,
        Cursor cursor,
        List<PathEntry> path,
        int depth,
        Node[] follow,
        bool root = false
    )
    {
        cursor.Budget.Visit(depth);
        if (!root && node.CachedSegmentId is not null)
        {
            if (cursor.Position >= cursor.Segments.Count)
                throw Failure(
                    FerruleX12Error.Schema,
                    "Missing required X12 segment.",
                    cursor.Position
                );
            Segment segment = cursor.Segments[cursor.Position];
            Syntax syntax = cursor.Syntax;
            if (!Matches(node, segment, syntax))
                throw Failure(
                    FerruleX12Error.Schema,
                    "X12 segment or fixed qualifier does not match the schema.",
                    cursor.Position
                );
            if (segment.Elements.Length > node.Children.Length)
                throw Failure(
                    FerruleX12Error.Schema,
                    "X12 segment contains undeclared elements.",
                    cursor.Position
                );
            Node[] childrenNodes = node.Children;
            var fields = new FerruleField[childrenNodes.Length];
            bool isIsa = segment.Id == "ISA";
            for (int index = 0; index < childrenNodes.Length; index++)
            {
                Node element = childrenNodes[index];
                string? raw = index < segment.Elements.Length ? segment.Elements[index] : null;
                path.Add(new(element.Name));
                if (element.Repeating)
                {
                    fields[index] = new(
                        element.Name,
                        ReadRepeatedElement(element, raw, cursor, path, depth + 1)
                    );
                }
                else
                {
                    if (
                        raw is not null
                        && !isIsa
                        && syntax.Repetition is { } repetition
                        && raw.Contains(repetition)
                    )
                        throw Failure(
                            FerruleX12Error.UnsupportedProfile,
                            "Repeated X12 element values are outside the selected profile.",
                            cursor.Position
                        );
                    fields[index] = new(
                        element.Name,
                        ReadElement(
                            element,
                            raw ?? "",
                            cursor,
                            path,
                            depth + 1,
                            isIsa && index == 15
                        )
                    );
                }
                path.RemoveAt(path.Count - 1);
            }
            cursor.Position++;
            return FerruleGroup.FromOwnedFields(fields);
        }
        Node[] childNodes = node.Children;
        var children = new FerruleField[childNodes.Length];
        bool lenient = cursor.Profile.LenientSegments;
        bool indexedPaths = cursor.Profile.IndexedPaths;
        RepeatingEnvelopeShape? repeatingShape = cursor.Profile.RepeatingEnvelope;
        for (int index = 0; index < childNodes.Length; index++)
        {
            Node child = childNodes[index];
            Node[] triggers = child.CachedTriggers;
            Node[] childFollow = lenient ? BuildChildFollow(childNodes, index + 1, follow) : [];
            Node[] expectations = lenient ? CombineTriggers(triggers, childFollow) : [];
            if (child.Repeating)
            {
                // All possible starts of the next iteration remain expected
                // while reading its optional prefixes and mandatory content.
                Node[] nestedFollow = expectations;
                List<FerruleInstance>? items = null;
                while (true)
                {
                    if (lenient)
                        SkipUnmatched(cursor, expectations);
                    if (
                        cursor.Position >= cursor.Segments.Count
                        || !AnyTriggerMatches(
                            triggers,
                            cursor.Segments[cursor.Position],
                            cursor.Syntax
                        )
                    )
                        break;
                    if (++cursor.Loops > MaximumLoopInstances)
                        throw Limit("X12 loop instance limit exceeded.");
                    int before = cursor.Position;
                    int occurrence = items?.Count ?? 0;
                    // Source acknowledgment branches always read as empty collections.
                    if (
                        repeatingShape is not null
                        && (
                            ReferenceEquals(child, repeatingShape.GroupAcknowledgment)
                            || ReferenceEquals(child, repeatingShape.MessageAcknowledgment)
                        )
                    )
                    {
                        path.Add(new(child.Name));
                        throw AcknowledgmentFailure(cursor.Position, FormatPath(path));
                    }
                    path.Add(indexedPaths ? new(child.Name, occurrence) : new(child.Name));
                    FerruleInstance item = ReadContainer(
                        child,
                        cursor,
                        path,
                        depth + 1,
                        nestedFollow
                    );
                    path.RemoveAt(path.Count - 1);
                    if (before == cursor.Position)
                        throw Failure(
                            FerruleX12Error.Schema,
                            "An X12 loop failed to consume a segment.",
                            cursor.Position
                        );
                    items ??= new List<FerruleInstance>();
                    items.Add(item);
                }
                int count = items?.Count ?? 0;
                if (child.Count is not null)
                {
                    path.Add(new(child.Name));
                    ValidateCount(child, count, path);
                    path.RemoveAt(path.Count - 1);
                }
                children[index] = new(
                    child.Name,
                    items is null ? FerruleRepeated.Empty : new FerruleRepeated(items)
                );
            }
            else
            {
                if (lenient)
                    SkipUnmatched(cursor, expectations);
                path.Add(new(child.Name));
                children[index] = new(
                    child.Name,
                    ReadContainer(child, cursor, path, depth + 1, childFollow)
                );
                path.RemoveAt(path.Count - 1);
            }
        }
        return FerruleGroup.FromOwnedFields(children);
    }

    // Mirrors native reading: an absent position has no occurrences, while a
    // present element, even when empty, has one occurrence per repetition part.
    private static FerruleRepeated ReadRepeatedElement(
        Node node,
        string? raw,
        Cursor cursor,
        List<PathEntry> path,
        int depth
    )
    {
        cursor.Budget.Visit(depth);
        if (raw is null)
            return FerruleRepeated.Empty;
        string[] parts = raw.Split(
            cursor.Syntax.Repetition
                ?? throw Failure(
                    FerruleX12Error.UnsupportedProfile,
                    "Repeated X12 element values are outside the selected profile.",
                    cursor.Position
                )
        );
        var items = new FerruleInstance[parts.Length];
        int pathIndex = path.Count - 1;
        PathEntry original = path[pathIndex];
        bool indexedPaths = cursor.Profile.IndexedPaths;
        for (int index = 0; index < parts.Length; index++)
        {
            if (++cursor.Loops > MaximumLoopInstances)
                throw Limit("X12 loop instance limit exceeded.");
            if (indexedPaths)
                path[pathIndex] = new(original.Name, index);
            items[index] = ReadElement(node, parts[index], cursor, path, depth + 1);
        }
        if (indexedPaths)
            path[pathIndex] = original;
        return FerruleRepeated.FromOwnedItems(items);
    }

    private static FerruleInstance ReadElement(
        Node node,
        string raw,
        Cursor cursor,
        List<PathEntry> path,
        int depth,
        bool isaComponent = false
    )
    {
        cursor.Budget.Visit(depth);
        Syntax syntax = cursor.Syntax;
        if (node.Type is not null)
        {
            if (!isaComponent && raw.Contains(syntax.Component))
                throw Failure(
                    FerruleX12Error.Schema,
                    "X12 scalar contains undeclared composite syntax.",
                    cursor.Position,
                    FormatPath(path)
                );
            return new FerruleScalar(ApplyImpliedDecimals(node, ReadScalar(node, raw, path), path));
        }
        int separatorCount = 0;
        for (int index = 0; index < raw.Length; index++)
            if (raw[index] == syntax.Component)
                separatorCount++;
        if (separatorCount >= node.Children.Length)
            throw Failure(
                FerruleX12Error.Schema,
                "X12 composite contains undeclared components.",
                cursor.Position,
                FormatPath(path)
            );
        string[] components = separatorCount == 0 ? [raw] : raw.Split(syntax.Component);
        Node[] children = node.Children;
        var fields = new FerruleField[children.Length];
        for (int index = 0; index < children.Length; index++)
        {
            Node child = children[index];
            path.Add(new(child.Name));
            fields[index] = new FerruleField(
                child.Name,
                ReadElement(
                    child,
                    index < components.Length ? components[index] : "",
                    cursor,
                    path,
                    depth + 1
                )
            );
            path.RemoveAt(path.Count - 1);
        }
        return FerruleGroup.FromOwnedFields(fields);
    }

    private static FerruleValue ReadScalar(Node node, string raw, List<PathEntry> path)
    {
        ValidateText(node, raw, path, emptyIsNull: true);
        if (raw.Length == 0)
            return FerruleValue.Null;
        if (node.Type == "string")
            return FerruleValue.FromString(raw);
        if (
            node.Type == "int"
            && long.TryParse(
                raw,
                NumberStyles.AllowLeadingSign,
                CultureInfo.InvariantCulture,
                out long integer
            )
        )
            return FerruleValue.FromInt64(integer);
        if (
            node.Type == "float"
            && raw == raw.Trim()
            && double.TryParse(
                raw,
                NumberStyles.Float,
                CultureInfo.InvariantCulture,
                out double number
            )
            && double.IsFinite(number)
        )
            return FerruleValue.FromDouble(number);
        throw Failure(
            FerruleX12Error.Value,
            "X12 scalar has an invalid numeric representation.",
            path: FormatPath(path)
        );
    }
}
