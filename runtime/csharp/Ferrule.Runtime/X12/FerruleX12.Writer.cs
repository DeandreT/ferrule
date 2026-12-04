using System.Globalization;

namespace Ferrule.Runtime;

public static partial class FerruleX12
{
    private static bool HasUndeclaredField(Node node, FerruleGroup group)
    {
        IReadOnlyList<FerruleField> fields = group.Fields;
        for (int index = 0; index < fields.Count; index++)
            if (node.FindChildIndex(fields[index].Name) < 0)
                return true;
        return false;
    }

    private static void WriteContainer(
        Node node,
        FerruleInstance instance,
        Profile profile,
        List<PathEntry> path,
        List<Segment> segments,
        Budget budget,
        int depth,
        bool root = false
    )
    {
        budget.Visit(depth);
        if (instance is not FerruleGroup group)
            throw Failure(
                FerruleX12Error.Value,
                "X12 requires a group instance.",
                path: FormatPath(path)
            );
        if (HasUndeclaredField(node, group))
            throw Failure(
                FerruleX12Error.Value,
                "X12 instance contains an undeclared field.",
                path: FormatPath(path)
            );
        string? id = root ? null : node.CachedSegmentId;
        if (id is not null)
        {
            if (segments.Count == MaximumSegments)
                throw Limit("X12 output segment limit exceeded.");
            Syntax syntax = profile.OutputSyntax;
            bool repeatingEnvelope = profile.RepeatingEnvelope is not null;
            int control = id switch
            {
                "ISA" => 12,
                "GS" => 5,
                "ST" or "SE" or "GE" or "IEA" => 1,
                _ => -1,
            };
            // Interchange controls may be typed, completed on the wire, or refused by final validation.
            if (
                !repeatingEnvelope
                && control >= 0
                && (
                    !group.TryGetField(node.Children[control].Name, out FerruleInstance? supplied)
                    || supplied is not FerruleScalar { Value.Kind: FerruleValueKind.String } scalar
                    || scalar.Value.StringValue.Length == 0
                )
            )
                throw Failure(
                    FerruleX12Error.Envelope,
                    "X12 control numbers must be supplied explicitly.",
                    path: FormatPath(path)
                );
            Node[] children = node.Children;
            var elements = new string[children.Length];
            long textBytes = 0;
            int lineBreakBytes = syntax.Segment == '\n' ? 0 : 1;
            long wireBytes = id.Length + 1 + lineBreakBytes;
            bool isIsa = id == "ISA";
            bool isEnvelopeSegment = repeatingEnvelope && IsEnvelope(id);
            bool hasAutocomplete = repeatingEnvelope && profile.Autocomplete is not null;
            for (int index = 0; index < elements.Length; index++)
            {
                Node child = children[index];
                FerruleInstance? value = group.TryGetField(
                    child.Name,
                    out FerruleInstance? suppliedValue
                )
                    ? suppliedValue
                    : null;
                // A modern ISA11 default is the explicitly selected physical
                // syntax, never inferred from a supplied nonempty value.
                if (
                    isIsa
                    && index == 10
                    && syntax.Repetition is { } repetition
                    && Unsupplied(value)
                )
                    value = new FerruleScalar(
                        FerruleValue.FromString(
                            child.Fixed is { Length: > 0 } fixedValue
                                ? fixedValue
                                : repetition.ToString()
                        )
                    );
                // Like the native writer, Repeating interchanges take an empty
                // ISA12 from the selected version and an empty ISA16 from the syntax.
                if (repeatingEnvelope && isIsa && index is 11 or 15 && Unsupplied(value))
                    value = new FerruleScalar(
                        FerruleValue.FromString(
                            child.Fixed is { Length: > 0 } fixedDefault ? fixedDefault
                            : index == 11 ? profile.SelectedVersion.Interchange
                            : syntax.Component.ToString()
                        )
                    );
                long remaining = Math.Max(
                    0,
                    budget.RemainingOutput - id.Length - 1 - lineBreakBytes - textBytes - index - 1
                );
                path.Add(new(child.Name));
                string text = child.Repeating
                    ? WriteRepeatedElement(
                        child,
                        value,
                        profile,
                        path,
                        budget,
                        depth + 1,
                        remaining
                    )
                    : WriteElement(
                        child,
                        value,
                        syntax,
                        path,
                        budget,
                        depth + 1,
                        isIsa && index == 15,
                        remaining,
                        isIsa && index == 10,
                        deferEmpty: hasAutocomplete && RepeatingEnvelopeCompletionField(id, index)
                    );
                // Typed controls become integer wire text; completion and
                // final validation never reinterpret a signed or fractional number.
                if (
                    isEnvelopeSegment
                    && child.Type is "int" or "float"
                    && text.Length > 0
                    && !Digits(text)
                )
                    throw Failure(
                        FerruleX12Error.Value,
                        "Numeric X12 envelope controls must be non-negative integers.",
                        path: FormatPath(path)
                    );
                path.RemoveAt(path.Count - 1);
                elements[index] = text;
                textBytes += StrictUtf8.GetByteCount(text);
                if (isIsa && index is 1 or 3 or 5 or 7)
                    textBytes += Math.Max(0, IsaWidths[index] - text.Length);
                // Trailing empty body elements are omitted, but internal empty
                // positions and every ISA delimiter still occupy wire bytes.
                if (isIsa || text.Length > 0)
                    wireBytes = id.Length + 1 + lineBreakBytes + textBytes + index + 1;
                budget.CheckOutput(wireBytes);
            }
            budget.AddOutput(wireBytes);
            segments.Add(new(id, elements, node.RepeatingMask));
            return;
        }
        bool indexedPaths = profile.IndexedPaths;
        RepeatingEnvelopeShape? repeatingShape = profile.RepeatingEnvelope;
        Node[] containerChildren = node.Children;
        for (int childIndex = 0; childIndex < containerChildren.Length; childIndex++)
        {
            Node child = containerChildren[childIndex];
            group.TryGetField(child.Name, out FerruleInstance? value);
            if (child.Repeating)
            {
                IReadOnlyList<FerruleInstance> items;
                if (value is null)
                    items = [];
                else if (value is FerruleRepeated repeated)
                    items = repeated.Items;
                else if (value is FerruleMappedSequence sequence)
                    items = sequence.Items;
                else
                {
                    path.Add(new(child.Name));
                    throw Failure(
                        FerruleX12Error.Value,
                        "X12 repeating fields require an ordered collection.",
                        path: FormatPath(path)
                    );
                }
                if (items.Count > MaximumLoopInstances)
                    throw Limit("X12 output loop instance limit exceeded.");
                if (child.Count is not null)
                {
                    path.Add(new(child.Name));
                    ValidateCount(child, items.Count, path);
                    path.RemoveAt(path.Count - 1);
                }
                // Each interchange or group occurrence owns exactly one header
                // and at most one trailer; completion never merges owners.
                if (repeatingShape is not null)
                {
                    if (
                        (child == repeatingShape.Isa || child == repeatingShape.Gs)
                        && items.Count != 1
                    )
                    {
                        path.Add(new(child.Name));
                        throw Failure(
                            FerruleX12Error.Envelope,
                            "Repeating-interchange X12 output requires exactly one header per owner.",
                            segments.Count,
                            FormatPath(path)
                        );
                    }
                    if (
                        (
                            child == repeatingShape.Ge
                            || child == repeatingShape.Iea
                            || child == repeatingShape.Se
                        )
                        && items.Count > 1
                    )
                    {
                        path.Add(new(child.Name));
                        throw Failure(
                            FerruleX12Error.Envelope,
                            "Repeating-interchange X12 output permits at most one trailer per owner.",
                            segments.Count,
                            FormatPath(path)
                        );
                    }
                }
                for (int itemIndex = 0; itemIndex < items.Count; itemIndex++)
                {
                    budget.Loop();
                    path.Add(indexedPaths ? new(child.Name, itemIndex) : new(child.Name));
                    WriteContainer(
                        child,
                        items[itemIndex],
                        profile,
                        path,
                        segments,
                        budget,
                        depth + 1
                    );
                    path.RemoveAt(path.Count - 1);
                }
            }
            else
            {
                // Selected completion creates a missing SE, as the native wire completion does.
                if (
                    value is null
                    && profile.Autocomplete is not null
                    && repeatingShape is not null
                    && child == repeatingShape.Se
                )
                    value = new FerruleGroup([]);
                path.Add(new(child.Name));
                WriteContainer(
                    child,
                    value
                        ?? throw Failure(
                            FerruleX12Error.Value,
                            "X12 output is missing a required group.",
                            path: FormatPath(path)
                        ),
                    profile,
                    path,
                    segments,
                    budget,
                    depth + 1
                );
                path.RemoveAt(path.Count - 1);
            }
        }
    }

    private static bool Unsupplied(FerruleInstance? value) =>
        value
            is null
                or FerruleScalar { Value.Kind: FerruleValueKind.Null or FerruleValueKind.JsonNull }
        || value is FerruleScalar { Value.Kind: FerruleValueKind.String } empty
            && empty.Value.StringValue.Length == 0;

    // A missing or Null repeating element has no occurrences. Each occurrence
    // keeps the ordinary scalar or composite rules before repetition joins it.
    private static string WriteRepeatedElement(
        Node node,
        FerruleInstance? instance,
        Profile profile,
        List<PathEntry> path,
        Budget budget,
        int depth,
        long maximumBytes
    )
    {
        budget.Visit(depth);
        IReadOnlyList<FerruleInstance> items = instance switch
        {
            null
            or FerruleScalar { Value.Kind: FerruleValueKind.Null or FerruleValueKind.JsonNull } =>
            [],
            FerruleRepeated repeated => repeated.Items,
            FerruleMappedSequence sequence => sequence.Items,
            _ => throw Failure(
                FerruleX12Error.Value,
                "X12 repeating fields require an ordered collection.",
                path: FormatPath(path)
            ),
        };
        if (items.Count > MaximumLoopInstances)
            throw Limit("X12 output loop instance limit exceeded.");
        Syntax syntax = profile.OutputSyntax;
        char repetition = syntax.Repetition
            ?? throw Failure(
                FerruleX12Error.UnsupportedProfile,
                "Modern X12 output requires a selected repetition separator."
            );
        if (items.Count == 0)
            return "";
        var occurrences = new string[items.Count];
        long bytes = 0;
        int pathIndex = path.Count - 1;
        PathEntry original = path[pathIndex];
        bool indexedPaths = profile.IndexedPaths;
        for (int index = 0; index < items.Count; index++)
        {
            budget.Loop();
            if (indexedPaths)
                path[pathIndex] = new(original.Name, index);
            string text = WriteElement(
                node,
                items[index],
                syntax,
                path,
                budget,
                depth + 1,
                maximumBytes: Math.Max(0, maximumBytes - bytes - (index > 0 ? 1 : 0))
            );
            bytes += StrictUtf8.GetByteCount(text) + (index > 0 ? 1 : 0);
            if (bytes > maximumBytes)
                throw Limit("X12 repeated element byte limit exceeded.");
            occurrences[index] = text;
        }
        if (indexedPaths)
            path[pathIndex] = original;
        return string.Join(repetition, occurrences);
    }

    // A deferred empty field is completion-owned: its constraints apply to the
    // supplied value only, as native lexical validation precedes completion.
    private static string WriteElement(
        Node node,
        FerruleInstance? instance,
        Syntax syntax,
        List<PathEntry> path,
        Budget budget,
        int depth,
        bool isaComponent = false,
        long maximumBytes = MaximumDocumentBytes,
        bool isaRepetition = false,
        bool deferEmpty = false
    )
    {
        budget.Visit(depth);
        if (node.Type is null)
        {
            if (instance is not null && instance is not FerruleGroup)
                throw Failure(
                    FerruleX12Error.Value,
                    "X12 composite requires a group.",
                    path: FormatPath(path)
                );
            var group = instance as FerruleGroup;
            if (group is not null && HasUndeclaredField(node, group))
                throw Failure(
                    FerruleX12Error.Value,
                    "X12 composite contains an undeclared field.",
                    path: FormatPath(path)
                );
            Node[] children = node.Children;
            var components = new string[children.Length];
            int lastNonEmpty = -1;
            for (int index = 0; index < children.Length; index++)
            {
                Node child = children[index];
                FerruleInstance? childValue =
                    group is not null && group.TryGetField(child.Name, out FerruleInstance? value)
                        ? value
                        : null;
                path.Add(new(child.Name));
                string component = WriteElement(child, childValue, syntax, path, budget, depth + 1);
                path.RemoveAt(path.Count - 1);
                components[index] = component;
                if (component.Length > 0)
                    lastNonEmpty = index;
            }
            if (lastNonEmpty < 0)
                return "";
            int count = lastNonEmpty + 1;
            long bytes = count - 1;
            for (int index = 0; index < count; index++)
            {
                bytes += StrictUtf8.GetByteCount(components[index]);
                if (bytes > maximumBytes)
                    throw Limit("X12 composite byte limit exceeded.");
            }
            return count == 1 ? components[0] : string.Join(syntax.Component, components, 0, count);
        }
        if (instance is not null && instance is not FerruleScalar)
            throw Failure(
                FerruleX12Error.Value,
                "X12 leaf requires a scalar.",
                path: FormatPath(path)
            );
        FerruleValue scalar = instance is FerruleScalar leaf ? leaf.Value : FerruleValue.Null;
        string text;
        if (
            scalar.Kind is FerruleValueKind.Null or FerruleValueKind.JsonNull
            || scalar.Kind == FerruleValueKind.String
                && scalar.StringValue.Length == 0
                && node.Fixed is not null
        )
            text = node.Fixed ?? "";
        else if (node.Type == "string" && scalar.Kind == FerruleValueKind.String)
            text = scalar.StringValue;
        else if (node.Type == "int" && scalar.Kind == FerruleValueKind.Int64)
            text = scalar.Int64Value.ToString(CultureInfo.InvariantCulture);
        else if (
            node.Type == "float"
            && scalar.Kind is FerruleValueKind.Double or FerruleValueKind.Int64
        )
        {
            double number =
                scalar.Kind == FerruleValueKind.Double ? scalar.DoubleValue : scalar.Int64Value;
            if (!double.IsFinite(number))
                throw Failure(
                    FerruleX12Error.Value,
                    "X12 numbers must be finite.",
                    path: FormatPath(path)
                );
            text = FerruleValueMaps.RustFloatText(number);
        }
        else
            throw Failure(
                FerruleX12Error.Value,
                "X12 scalar type does not match the schema.",
                path: FormatPath(path)
            );
        if (
            node.Fixed is { } fixedText
            && text != fixedText
            && node.Type is not null and not "string"
        )
        {
            FerruleValue fixedValue = ReadScalar(node, fixedText, path);
            bool same =
                node.Type == "int"
                    ? long.TryParse(
                        text,
                        NumberStyles.AllowLeadingSign,
                        CultureInfo.InvariantCulture,
                        out long integer
                    )
                        && fixedValue.Kind == FerruleValueKind.Int64
                        && fixedValue.Int64Value == integer
                    : double.TryParse(
                        text,
                        NumberStyles.Float,
                        CultureInfo.InvariantCulture,
                        out double number
                    )
                        && fixedValue.Kind == FerruleValueKind.Double
                        && fixedValue.DoubleValue == number;
            if (same)
                text = fixedText;
        }
        RequireUtf8(text, MaximumDocumentBytes, "X12 field");
        if (!deferEmpty || text.Length > 0)
            ValidateText(node, text, path);
        if (isaComponent && text.Length == 1 && text[0] == syntax.Component)
            return text;
        if (
            isaRepetition
            && syntax.Repetition is { } repetition
            && text.Length == 1
            && text[0] == repetition
        )
            return text;
        foreach (char character in text)
            if (
                char.IsControl(character)
                || character == syntax.Element
                || character == syntax.Component
                || character == syntax.Segment
                || character == syntax.Repetition
            )
                throw Failure(
                    FerruleX12Error.Value,
                    "X12 scalar contains an unrepresentable delimiter.",
                    path: FormatPath(path)
                );
        return text;
    }
}
