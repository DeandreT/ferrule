using System.Globalization;

namespace Ferrule.Runtime;

public static partial class FerruleX12
{
    internal static FerruleValue FormatDocumentLexical(
        FerruleValue value,
        string kind,
        byte minimum,
        byte maximum,
        byte characters
    ) => FormatLexical(value, new LexicalFormat(kind, minimum, maximum, characters), null);

    private static bool HasOutputLexical(Node node) => node.HasLexicalSubtree;

    private static FerruleInstance FormatOutputView(
        Node node,
        FerruleInstance instance,
        List<PathEntry> path,
        Budget budget,
        int depth
    )
    {
        budget.Visit(depth);
        if (node.Type is not null)
        {
            if (node.Lexical is null)
                return instance;
            if (instance is not FerruleScalar scalar)
                throw LexicalFailure(path);
            FerruleValue value = scalar.Value;
            if (value.Kind is FerruleValueKind.Null or FerruleValueKind.JsonNull)
                return instance;
            RequireUtf8(
                value.Kind == FerruleValueKind.String ? value.StringValue : "",
                MaximumDocumentBytes,
                "X12 field"
            );
            FerruleValue formatted = FormatLexical(value, node.Lexical, path);
            return formatted.Equals(value) ? instance : new FerruleScalar(formatted);
        }
        if (instance is not FerruleGroup group)
            return instance;
        IReadOnlyList<FerruleField> groupFields = group.Fields;
        if (!node.HasLexicalSubtree && node.CachedSegmentId is not null && !node.HasRepeatingChild)
        {
            for (int index = 0; index < groupFields.Count; index++)
                budget.Visit(depth + 1);
            return instance;
        }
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
            path.Add(new(child.Name));
            FerruleInstance value = field.Value;
            FerruleInstance formattedValue;
            if (child.Repeating && value is FerruleRepeated or FerruleMappedSequence)
            {
                IReadOnlyList<FerruleInstance> items = value is FerruleRepeated repeated
                    ? repeated.Items
                    : ((FerruleMappedSequence)value).Items;
                if (items.Count > MaximumLoopInstances)
                    throw Limit("X12 output loop instance limit exceeded.");
                FerruleInstance[]? formattedItems = null;
                for (int itemIndex = 0; itemIndex < items.Count; itemIndex++)
                {
                    budget.Loop();
                    FerruleInstance item = items[itemIndex];
                    FerruleInstance formattedItem = FormatOutputView(
                        child,
                        item,
                        path,
                        budget,
                        depth + 1
                    );
                    if (formattedItems is not null)
                        formattedItems[itemIndex] = formattedItem;
                    else if (!ReferenceEquals(formattedItem, item))
                    {
                        formattedItems = new FerruleInstance[items.Count];
                        for (int copyIndex = 0; copyIndex < itemIndex; copyIndex++)
                            formattedItems[copyIndex] = items[copyIndex];
                        formattedItems[itemIndex] = formattedItem;
                    }
                }
                formattedValue =
                    formattedItems is null ? value
                    : value is FerruleRepeated ? FerruleRepeated.FromOwnedItems(formattedItems)
                    : new FerruleMappedSequence(formattedItems);
            }
            else
                formattedValue = FormatOutputView(child, value, path, budget, depth + 1);
            path.RemoveAt(path.Count - 1);
            if (updatedFields is not null)
                updatedFields[fieldIndex] = ReferenceEquals(formattedValue, value)
                    ? field
                    : new FerruleField(field.Name, formattedValue);
            else if (!ReferenceEquals(formattedValue, value))
            {
                updatedFields = new FerruleField[groupFields.Count];
                for (int copyIndex = 0; copyIndex < fieldIndex; copyIndex++)
                    updatedFields[copyIndex] = groupFields[copyIndex];
                updatedFields[fieldIndex] = new FerruleField(field.Name, formattedValue);
            }
        }
        return updatedFields is null ? instance : group.CloneOwnedFields(updatedFields);
    }

    private static int Int64TextLength(long value)
    {
        int length = value < 0 ? 1 : 0;
        ulong magnitude = value < 0 ? unchecked((ulong)(-value)) : (ulong)value;
        do
        {
            length++;
            magnitude /= 10;
        } while (magnitude != 0);
        return length;
    }

    private static FerruleValue FormatLexical(
        FerruleValue value,
        LexicalFormat format,
        List<PathEntry>? path
    )
    {
        if (format.Kind == "decimal")
        {
            if (value.Kind == FerruleValueKind.String)
            {
                string text = value.StringValue.Trim();
                if (
                    !PlainDecimal(text)
                    || !double.TryParse(
                        text,
                        NumberStyles.AllowLeadingSign | NumberStyles.AllowDecimalPoint,
                        CultureInfo.InvariantCulture,
                        out double number
                    )
                    || !double.IsFinite(number)
                )
                    throw LexicalFailure(path);
                if (text.Length <= format.MaximumChars)
                    return ReferenceEquals(text, value.StringValue)
                        ? value
                        : FerruleValue.FromString(text);
                if (FerruleValueMaps.RustFloatText(number) != text)
                    throw LexicalFailure(path);
                text = FerruleValueMaps.RustFloatText(
                    CanonicalDecimal(number, format.MaximumChars, path)
                );
                if (text.Length > format.MaximumChars)
                    throw LexicalFailure(path);
                return FerruleValue.FromString(text);
            }
            if (value.Kind == FerruleValueKind.Int64)
            {
                if (Int64TextLength(value.Int64Value) > format.MaximumChars)
                    throw LexicalFailure(path);
                return value;
            }
            if (value.Kind == FerruleValueKind.Double)
                return FerruleValue.FromDouble(
                    CanonicalDecimal(value.DoubleValue, format.MaximumChars, path)
                );
            throw LexicalFailure(path);
        }
        if (value.Kind != FerruleValueKind.String)
            throw LexicalFailure(path);
        string? output = format.Kind switch
        {
            "compact_date6" => CompactDate(value.StringValue, shortDate: true),
            "compact_date8" => CompactDate(value.StringValue, shortDate: false),
            "compact_time" => CompactTime(
                value.StringValue,
                format.MinimumDigits,
                format.MaximumDigits
            ),
            _ => null,
        };
        if (output is null)
            throw LexicalFailure(path);
        return ReferenceEquals(output, value.StringValue) ? value : FerruleValue.FromString(output);
    }

    private static FerruleX12Exception LexicalFailure(List<PathEntry>? path) =>
        Failure(
            FerruleX12Error.Value,
            "X12 lexical value cannot be formatted.",
            path: path is null ? "" : FormatPath(path)
        );

    private static bool PlainDecimal(string value)
    {
        if (value.Length == 0)
            return false;
        int start = value[0] is '+' or '-' ? 1 : 0;
        int dot = value.IndexOf('.', start);
        if (dot < 0)
            return start < value.Length
                && value.AsSpan(start).IndexOfAnyExceptInRange('0', '9') < 0;
        return dot + 1 < value.Length
            && value.AsSpan(start, dot - start).IndexOfAnyExceptInRange('0', '9') < 0
            && value.AsSpan(dot + 1).IndexOfAnyExceptInRange('0', '9') < 0;
    }

    private static double CanonicalDecimal(double number, int maximumChars, List<PathEntry>? path)
    {
        if (!double.IsFinite(number))
            throw LexicalFailure(path);
        if (FerruleValueMaps.RustFloatText(number).Length <= maximumChars)
            return number;
        const double MachineEpsilon = 2.220446049250313e-16;
        double tolerance = MachineEpsilon * Math.Max(Math.Abs(number), 1.0) * 8.0;
        for (int places = 0; places <= 15; places++)
        {
            string text = number.ToString("F" + places, CultureInfo.InvariantCulture);
            if (text.Contains('.', StringComparison.Ordinal))
                text = text.TrimEnd('0').TrimEnd('.');
            if (
                text.Length <= maximumChars
                && double.TryParse(
                    text,
                    NumberStyles.AllowLeadingSign | NumberStyles.AllowDecimalPoint,
                    CultureInfo.InvariantCulture,
                    out double parsed
                )
                && Math.Abs(parsed - number) <= tolerance
            )
                return parsed;
        }
        throw LexicalFailure(path);
    }

    private static bool Digits(string value) =>
        value.Length > 0 && value.AsSpan().IndexOfAnyExceptInRange('0', '9') < 0;

    private static bool Digits(ReadOnlySpan<char> value) =>
        value.Length > 0 && value.IndexOfAnyExceptInRange('0', '9') < 0;

    private static int ParseTwoDigits(ReadOnlySpan<char> span) =>
        (span[0] - '0') * 10 + (span[1] - '0');

    private static int ParseFourDigits(ReadOnlySpan<char> span) =>
        (span[0] - '0') * 1000 + (span[1] - '0') * 100 + (span[2] - '0') * 10 + (span[3] - '0');

    private static string? CompactDate(string value, bool shortDate)
    {
        int width = shortDate ? 6 : 8;
        ReadOnlySpan<char> span = value.AsSpan();
        if (span.Length == width && Digits(span))
            return value;
        if (
            span.Length < 10
            || span[4] != '-'
            || span[7] != '-'
            || !Digits(span[..4])
            || !Digits(span.Slice(5, 2))
            || !Digits(span.Slice(8, 2))
            || !ValidTimezone(span[10..])
        )
            return null;
        int year = ParseFourDigits(span[..4]);
        int month = ParseTwoDigits(span.Slice(5, 2));
        int day = ParseTwoDigits(span.Slice(8, 2));
        bool leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        int maximumDay = month switch
        {
            1 or 3 or 5 or 7 or 8 or 10 or 12 => 31,
            4 or 6 or 9 or 11 => 30,
            2 => leap ? 29 : 28,
            _ => 0,
        };
        if (day < 1 || day > maximumDay)
            return null;
        return string.Create(width, (value, shortDate), static (destination, state) =>
        {
            ReadOnlySpan<char> source = state.value.AsSpan();
            if (state.shortDate)
            {
                destination[0] = source[2];
                destination[1] = source[3];
                destination[2] = source[5];
                destination[3] = source[6];
                destination[4] = source[8];
                destination[5] = source[9];
            }
            else
            {
                destination[0] = source[0];
                destination[1] = source[1];
                destination[2] = source[2];
                destination[3] = source[3];
                destination[4] = source[5];
                destination[5] = source[6];
                destination[6] = source[8];
                destination[7] = source[9];
            }
        });
    }

    private static string? CompactTime(string value, int minimum, int maximum)
    {
        ReadOnlySpan<char> span = value.AsSpan();
        if (span.Length >= minimum && span.Length <= maximum && Digits(span))
            return ValidCompactClock(span) ? value : null;
        if (
            span.Length < 5
            || span[2] != ':'
            || !Digits(span[..2])
            || !Digits(span.Slice(3, 2))
            || ParseTwoDigits(span[..2]) > 23
            || ParseTwoDigits(span.Slice(3, 2)) > 59
        )
            return null;
        int cursor = 5;
        int secondStart = -1;
        if (cursor < span.Length && span[cursor] == ':')
        {
            if (span.Length < cursor + 3 || !Digits(span.Slice(cursor + 1, 2)))
                return null;
            secondStart = cursor + 1;
            if (ParseTwoDigits(span.Slice(secondStart, 2)) > 59)
                return null;
            cursor += 3;
        }
        int fractionStart = cursor;
        bool fractional = cursor < span.Length && span[cursor] == '.';
        if (fractional)
        {
            fractionStart = ++cursor;
            while (cursor < span.Length && char.IsAsciiDigit(span[cursor]))
                cursor++;
        }
        if (!ValidTimezone(span[cursor..]))
            return null;
        ReadOnlySpan<char> fraction = fractional ? span[fractionStart..cursor] : [];
        ReadOnlySpan<char> secondSpan = secondStart >= 0 ? span.Slice(secondStart, 2) : "00";
        int baseLen;
        int retained = 0;
        if (maximum == 4)
        {
            if (
                (secondSpan[0] != '0' || secondSpan[1] != '0')
                || fraction.IndexOfAnyExcept('0') >= 0
            )
                return null;
            baseLen = 4;
        }
        else
        {
            retained = Math.Min(fraction.Length, Math.Max(0, maximum - 6));
            if (fraction[retained..].IndexOfAnyExcept('0') >= 0)
                return null;
            baseLen = 6 + retained;
        }
        int finalLen = Math.Max(baseLen, minimum);
        if (finalLen > maximum)
            return null;
        return string.Create(
            finalLen,
            (value, secondStart, fractionStart, retained, maximum),
            static (destination, state) =>
            {
                ReadOnlySpan<char> source = state.value.AsSpan();
                destination[0] = source[0];
                destination[1] = source[1];
                destination[2] = source[3];
                destination[3] = source[4];
                int pos = 4;
                if (state.maximum != 4)
                {
                    if (state.secondStart >= 0)
                    {
                        destination[4] = source[state.secondStart];
                        destination[5] = source[state.secondStart + 1];
                    }
                    else
                    {
                        destination[4] = '0';
                        destination[5] = '0';
                    }
                    pos = 6;
                    if (state.retained > 0)
                    {
                        source.Slice(state.fractionStart, state.retained).CopyTo(destination[6..]);
                        pos += state.retained;
                    }
                }
                while (pos < destination.Length)
                    destination[pos++] = '0';
            }
        );
    }

    private static bool ValidCompactClock(ReadOnlySpan<char> value) =>
        value.Length >= 4
        && Digits(value)
        && ParseTwoDigits(value[..2]) <= 23
        && ParseTwoDigits(value.Slice(2, 2)) <= 59
        && (value.Length < 6 || ParseTwoDigits(value.Slice(4, 2)) <= 59);

    private static bool ValidTimezone(ReadOnlySpan<char> value)
    {
        if (value.Length == 0 || value.Length == 1 && value[0] == 'Z')
            return true;
        if (
            value.Length != 6
            || value[0] is not ('+' or '-')
            || value[3] != ':'
            || !Digits(value.Slice(1, 2))
            || !Digits(value.Slice(4, 2))
        )
            return false;
        int hour = ParseTwoDigits(value.Slice(1, 2));
        int minute = ParseTwoDigits(value.Slice(4, 2));
        return hour <= 14 && minute <= 59 && (hour != 14 || minute == 0);
    }
}
