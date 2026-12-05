using System.Text;

namespace Ferrule.Runtime;

public static partial class FerruleFunctions
{
    private static FerruleValue FormatGuidString(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("format_guid_string", arguments, 1);
        var text = RequireString(arguments[0], "format_guid_string");
        if (
            text.Length != 32
            || text.Any(character =>
                character
                    is not (>= '0' and <= '9')
                        and not (>= 'A' and <= 'F')
                        and not (>= 'a' and <= 'f')
            )
        )
        {
            throw InvalidArgument(
                "format_guid_string",
                "requires exactly 32 ASCII hexadecimal characters"
            );
        }
        return FerruleValue.FromString(
            text[..8]
                + "-"
                + text[8..12]
                + "-"
                + text[12..16]
                + "-"
                + text[16..20]
                + "-"
                + text[20..]
        );
    }

    // Match the bundled SQLite LIKE pattern cap before NUL truncation.
    private const int MaxSqlLikePatternUtf8Bytes = 50_000;

    // Shared with Rust: cap value-rune by pattern-rune DP cell updates.
    private const long MaxSqlLikeWorkCells = 100_000_000;

    private static FerruleValue Concat(IReadOnlyList<FerruleValue> arguments)
    {
        var count = arguments.Count;
        if (count == 0)
        {
            return FerruleValue.FromString(string.Empty);
        }
        if (count == 1)
        {
            return FerruleValue.FromString(ConcatPart(arguments[0]));
        }
        if (count == 2)
        {
            var a = ConcatPart(arguments[0]);
            var b = ConcatPart(arguments[1]);
            if (a.Length == 0)
                return FerruleValue.FromString(b);
            if (b.Length == 0)
                return FerruleValue.FromString(a);
            return FerruleValue.FromString(string.Concat(a, b));
        }
        if (count == 3)
        {
            return FerruleValue.FromString(
                string.Concat(
                    ConcatPart(arguments[0]),
                    ConcatPart(arguments[1]),
                    ConcatPart(arguments[2])
                )
            );
        }
        if (count == 4)
        {
            return FerruleValue.FromString(
                string.Concat(
                    ConcatPart(arguments[0]),
                    ConcatPart(arguments[1]),
                    ConcatPart(arguments[2]),
                    ConcatPart(arguments[3])
                )
            );
        }

        var result = new StringBuilder();
        for (var i = 0; i < count; i++)
        {
            var part = ConcatPart(arguments[i]);
            if (part.Length != 0)
            {
                result.Append(part);
            }
        }

        return FerruleValue.FromString(result.ToString());
    }

    private static string ConcatPart(FerruleValue argument) =>
        argument.Kind
            is FerruleValueKind.Null
                or FerruleValueKind.JsonNull
                or FerruleValueKind.XmlNil
            ? string.Empty
            : ScalarText(argument);

    private static FerruleValue UnaryString(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        Func<string, string> operation
    )
    {
        RequireArity(function, arguments, 1);
        return FerruleValue.FromString(operation(RequireString(arguments[0], function)));
    }

    private static FerruleValue Length(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("length", arguments, 1);
        long length = 0;
        foreach (var _ in ScalarText(arguments[0]).EnumerateRunes())
        {
            length++;
        }

        return FerruleValue.FromInt64(length);
    }

    private static FerruleValue EdgeCharacters(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        bool left
    )
    {
        RequireArity(function, arguments, 2);
        var value = RequireString(arguments[0], function);
        var count = arguments[1].Kind switch
        {
            FerruleValueKind.Int64 => arguments[1].Int64Value,
            FerruleValueKind.Double when double.IsFinite(arguments[1].DoubleValue) =>
                SaturatingInt64(arguments[1].DoubleValue),
            FerruleValueKind.Double => throw InvalidArgument(
                function,
                "requires a finite character count"
            ),
            _ => throw Type(function, arguments[1]),
        };
        if (count <= 0)
        {
            return FerruleValue.FromString(string.Empty);
        }

        var runes = Runes(value);
        if (count >= runes.Count)
        {
            return FerruleValue.FromString(value);
        }
        var offset = left ? 0 : runes.Count - (int)count;
        var result = new StringBuilder();
        foreach (var rune in runes.Skip(offset).Take((int)count))
        {
            result.Append(rune.ToString());
        }
        return FerruleValue.FromString(result.ToString());
    }

    private static FerruleValue Substring(IReadOnlyList<FerruleValue> arguments)
    {
        if (arguments.Count > 0 && arguments[0].Kind != FerruleValueKind.String)
        {
            throw Type("substring", arguments[0]);
        }
        if (arguments.Count is not (2 or 3))
        {
            throw Arity("substring", 2, arguments.Count);
        }

        var value = arguments[0].StringValue;
        var start = SaturatingInt64(RustRound(NumberArgument(arguments[1], "substring")));
        long? end =
            arguments.Count == 3
                ? SaturatingAdd(
                    start,
                    SaturatingInt64(RustRound(NumberArgument(arguments[2], "substring")))
                )
                : null;
        var result = new StringBuilder(value.Length);
        long position = 1;
        foreach (var rune in value.EnumerateRunes())
        {
            if (position >= start && (!end.HasValue || position < end.Value))
            {
                result.Append(rune.ToString());
            }
            position++;
        }
        return FerruleValue.FromString(result.ToString());
    }

    private static bool SqlLike(string value, string pattern)
    {
        if (Encoding.UTF8.GetByteCount(pattern) > MaxSqlLikePatternUtf8Bytes)
        {
            throw InvalidArgument("sql_like", "pattern exceeds 50000 UTF-8 bytes");
        }
        var valueNul = value.IndexOf('\0');
        var patternNul = pattern.IndexOf('\0');
        var visibleValue = value.AsSpan(0, valueNul < 0 ? value.Length : valueNul);
        var visiblePattern = pattern.AsSpan(0, patternNul < 0 ? pattern.Length : patternNul);
        var tokens = new List<Rune>();
        foreach (var token in visiblePattern.EnumerateRunes())
        {
            if (token.Value != '%' || tokens.Count == 0 || tokens[^1].Value != '%')
            {
                tokens.Add(token);
            }
        }
        var valueRuneCount = 0;
        foreach (var _ in visibleValue.EnumerateRunes())
        {
            valueRuneCount++;
        }
        if ((long)valueRuneCount * tokens.Count > MaxSqlLikeWorkCells)
        {
            throw InvalidArgument("sql_like", "matching work exceeds 100000000 cell updates");
        }

        var states = new bool[tokens.Count + 1];
        states[0] = true;
        for (var index = 0; index < tokens.Count; index++)
        {
            if (tokens[index].Value == '%')
            {
                states[index + 1] = states[index];
            }
        }
        foreach (var character in visibleValue.EnumerateRunes())
        {
            var diagonal = states[0];
            states[0] = false;
            for (var index = 0; index < tokens.Count; index++)
            {
                var previous = states[index + 1];
                if (tokens[index].Value == '%')
                {
                    states[index + 1] = previous || states[index];
                }
                else if (tokens[index].Value == '_')
                {
                    states[index + 1] = diagonal;
                }
                else
                {
                    states[index + 1] =
                        diagonal && EqualIgnoringAsciiCase(character, tokens[index]);
                }
                diagonal = previous;
            }
        }
        return states[tokens.Count];
    }

    private static FerruleValue PadString(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        bool left
    )
    {
        RequireArity(function, arguments, 3);
        var desiredLength = arguments[1].Kind switch
        {
            FerruleValueKind.Int64 => arguments[1].Int64Value,
            FerruleValueKind.Double when double.IsFinite(arguments[1].DoubleValue) =>
                SaturatingInt64(arguments[1].DoubleValue),
            FerruleValueKind.Double => throw InvalidArgument(
                function,
                "requires a finite desired length"
            ),
            _ => throw Type(function, arguments[1]),
        };
        if (desiredLength > 1_000_000)
        {
            throw InvalidArgument(function, "requested output exceeds 1000000 characters");
        }

        var padArg = ScalarText(arguments[2]);
        if (!TrySingleRune(padArg, out var padRune))
        {
            throw InvalidArgument(function, "requires one padding character");
        }

        var value = ScalarText(arguments[0]);
        var valueLength = RuneCount(value);
        var paddingCount = desiredLength > valueLength ? (int)(desiredLength - valueLength) : 0;
        if (paddingCount == 0)
        {
            return FerruleValue.FromString(value);
        }
        if (padRune.IsBmp)
        {
            var padChar = (char)padRune.Value;
            return FerruleValue.FromString(
                string.Create(
                    checked(value.Length + paddingCount),
                    (value, padChar, paddingCount, left),
                    static (dest, state) =>
                    {
                        if (state.left)
                        {
                            dest[..state.paddingCount].Fill(state.padChar);
                            state.value.AsSpan().CopyTo(dest[state.paddingCount..]);
                        }
                        else
                        {
                            state.value.AsSpan().CopyTo(dest);
                            dest[state.value.Length..].Fill(state.padChar);
                        }
                    }
                )
            );
        }

        Span<char> padChars = stackalloc char[2];
        var padLen = padRune.EncodeToUtf16(padChars);
        var totalChars = checked(value.Length + paddingCount * padLen);
        var padStr = padArg;
        return FerruleValue.FromString(
            string.Create(totalChars, (value, padStr, paddingCount, left), static (dest, state) =>
            {
                var padSpan = state.padStr.AsSpan();
                var offset = 0;
                if (!state.left)
                {
                    state.value.AsSpan().CopyTo(dest);
                    offset = state.value.Length;
                }
                for (var i = 0; i < state.paddingCount; i++)
                {
                    padSpan.CopyTo(dest[offset..]);
                    offset += padSpan.Length;
                }
                if (state.left)
                {
                    state.value.AsSpan().CopyTo(dest[offset..]);
                }
            })
        );
    }

    private static bool TrySingleRune(string text, out Rune rune)
    {
        if (text.Length == 1 && !char.IsSurrogate(text[0]))
        {
            rune = new Rune(text[0]);
            return true;
        }
        if (
            text.Length > 0
            && Rune.DecodeFromUtf16(text, out rune, out var consumed)
                == System.Buffers.OperationStatus.Done
            && consumed == text.Length
        )
        {
            return true;
        }
        rune = default;
        return false;
    }

    private static FerruleValue Round(IReadOnlyList<FerruleValue> arguments)
    {
        if (arguments.Count == 1 && arguments[0].Kind == FerruleValueKind.Int64)
        {
            return arguments[0];
        }
        if (arguments.Count == 1)
        {
            return FerruleValue.FromDouble(RustRound(NumberArgument(arguments[0], "round")));
        }
        if (arguments.Count == 2)
        {
            var value = NumberArgument(arguments[0], "round");
            var digits = SaturatingInt32(RustRound(NumberArgument(arguments[1], "round")));
            var factor = PowInteger(10.0, digits);
            return FerruleValue.FromDouble(RustRound(value * factor) / factor);
        }
        throw Arity("round", 1, arguments.Count);
    }

    private static string DateFromDateTime(string value)
    {
        var separator = value.IndexOf('T');
        var date = separator >= 0 ? value[..separator] : value;
        var start = 0;
        while (start < date.Length && IsRustWhitespace(date[start]))
        {
            start++;
        }
        var end = date.Length;
        while (end > start && IsRustWhitespace(date[end - 1]))
        {
            end--;
        }
        return date[start..end];
    }

    private static FerruleValue Isbn10ToIsbn13(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("isbn10_to_isbn13", arguments, 1);
        var input = RequireString(arguments[0], "isbn10_to_isbn13");
        var normalized = new StringBuilder(10);
        foreach (var character in input)
        {
            if (character is not (' ' or '-'))
            {
                normalized.Append(character);
            }
        }

        var isbn = normalized.ToString();
        if (
            isbn.Length != 10
            || isbn[..9].Any(character => character is < '0' or > '9')
            || !(isbn[9] is >= '0' and <= '9' or 'X' or 'x')
        )
        {
            throw InvalidArgument(
                "isbn10_to_isbn13",
                "expected a 10-character ISBN with an optional final X check digit"
            );
        }

        var isbn10Sum = 0;
        for (var index = 0; index < 9; index++)
        {
            isbn10Sum += (isbn[index] - '0') * (10 - index);
        }
        isbn10Sum += isbn[9] is 'X' or 'x' ? 10 : isbn[9] - '0';
        if (isbn10Sum % 11 != 0)
        {
            throw InvalidArgument("isbn10_to_isbn13", "ISBN-10 check digit is invalid");
        }

        var output = "978" + isbn[..9];
        var weighted = 0;
        for (var index = 0; index < output.Length; index++)
        {
            weighted += (output[index] - '0') * (index % 2 == 0 ? 1 : 3);
        }
        var checkDigit = (char)('0' + ((10 - weighted % 10) % 10));
        return FerruleValue.FromString(output + checkDigit);
    }

    private static FerruleValue SplitString(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        bool before
    )
    {
        RequireArity(function, arguments, 2);
        var value = RequireString(arguments[0], function);
        var separator = RequireString(arguments[1], function);
        var index = value.IndexOf(separator, StringComparison.Ordinal);
        if (index < 0)
        {
            return FerruleValue.FromString(string.Empty);
        }

        var result = before ? value[..index] : value[(index + separator.Length)..];
        return FerruleValue.FromString(result);
    }

    // XPath fn:translate over Unicode scalars: the first occurrence of a search
    // scalar wins, and search scalars without a replacement are removed.
    private static FerruleValue Translate(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("translate", arguments, 3);
        var replacement = new List<Rune>();
        foreach (var rune in ScalarText(arguments[2]).EnumerateRunes())
        {
            replacement.Add(rune);
        }
        var table = new Dictionary<Rune, Rune?>();
        var index = 0;
        foreach (var rune in ScalarText(arguments[1]).EnumerateRunes())
        {
            table.TryAdd(rune, index < replacement.Count ? replacement[index] : null);
            index++;
        }
        var result = new StringBuilder();
        foreach (var rune in ScalarText(arguments[0]).EnumerateRunes())
        {
            if (!table.TryGetValue(rune, out var mapped))
            {
                result.Append(rune.ToString());
            }
            else if (mapped is { } output)
            {
                result.Append(output.ToString());
            }
        }
        return FerruleValue.FromString(result.ToString());
    }

    // Ordinal, non-overlapping, left to right; an empty search is an error.
    // The result shares the regex replacement's 64 MiB UTF-8 bound.
    private static FerruleValue ReplaceLiteral(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("replace_literal", arguments, 3);
        var value = ScalarText(arguments[0]);
        var search = ScalarText(arguments[1]);
        if (search.Length == 0)
        {
            throw InvalidArgument("replace_literal", "search text is empty");
        }
        var replacement = ScalarText(arguments[2]);
        var result = new StringBuilder();
        var resultBytes = 0;
        var end = 0;
        for (
            var start = value.IndexOf(search, StringComparison.Ordinal);
            start >= 0;
            start = value.IndexOf(search, end, StringComparison.Ordinal)
        )
        {
            AppendLiteralReplacement(result, value[end..start], ref resultBytes);
            AppendLiteralReplacement(result, replacement, ref resultBytes);
            end = start + search.Length;
        }
        AppendLiteralReplacement(result, value[end..], ref resultBytes);
        return FerruleValue.FromString(result.ToString());
    }

    private static void AppendLiteralReplacement(
        StringBuilder output,
        string value,
        ref int outputBytes
    )
    {
        var added = Encoding.UTF8.GetByteCount(value);
        if (added > MaximumRegexResultBytes - outputBytes)
        {
            throw InvalidArgument("replace_literal", "result exceeds 64 MiB");
        }
        output.Append(value);
        outputBytes += added;
    }

    private static FerruleValue StringValue(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("string", arguments, 1);
        return FerruleValue.FromString(ScalarText(arguments[0]));
    }

    private static FerruleValue SubstituteMissing(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("substitute_missing", arguments, 2);
        return
            arguments[0].Kind
                is FerruleValueKind.Null
                    or FerruleValueKind.JsonNull
                    or FerruleValueKind.XmlNil
            ? arguments[1]
            : arguments[0];
    }

    private static FerruleValue SubstituteMissingWithXmlNil(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("substitute_missing_with_xml_nil", arguments, 1);
        return arguments[0].Kind is FerruleValueKind.Null or FerruleValueKind.JsonNull
            ? FerruleValue.XmlNil
            : arguments[0];
    }

    private static FerruleValue IsXmlNil(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("is_xml_nil", arguments, 1);
        return FerruleValue.FromBoolean(arguments[0].Kind == FerruleValueKind.XmlNil);
    }

    private static string NormalizeXmlSpace(string value)
    {
        var result = new StringBuilder(value.Length);
        var pendingSeparator = false;
        foreach (var character in value)
        {
            if (IsXmlWhitespace(character))
            {
                pendingSeparator = result.Length > 0;
                continue;
            }

            if (pendingSeparator)
            {
                result.Append(' ');
                pendingSeparator = false;
            }
            result.Append(character);
        }

        return result.ToString();
    }

    private static string TrimRustWhitespace(string value)
    {
        var start = 0;
        while (start < value.Length && IsRustWhitespace(value[start]))
        {
            start++;
        }

        var end = value.Length;
        while (end > start && IsRustWhitespace(value[end - 1]))
        {
            end--;
        }
        return start == 0 && end == value.Length ? value : value[start..end];
    }

    private static ReadOnlySpan<char> TrimRustWhitespaceSpan(ReadOnlySpan<char> value)
    {
        var start = 0;
        while (start < value.Length && IsRustWhitespace(value[start]))
        {
            start++;
        }
        var end = value.Length;
        while (end > start && IsRustWhitespace(value[end - 1]))
        {
            end--;
        }
        return value[start..end];
    }

    private static int CountLeadingXmlWhitespace(string value)
    {
        var count = 0;
        while (count < value.Length && IsXmlWhitespace(value[count]))
        {
            count++;
        }
        return count;
    }

    private static int CountTrailingXmlWhitespace(string value)
    {
        var count = 0;
        while (count < value.Length && IsXmlWhitespace(value[^(count + 1)]))
        {
            count++;
        }
        return count;
    }

    private static bool IsXmlWhitespace(char character) => character is ' ' or '\t' or '\r' or '\n';

    private static string GetFolder(string path)
    {
        var separator = LastSeparator(path);
        return separator >= 0 ? path[..(separator + 1)] : string.Empty;
    }

    private static string RemoveFolder(string path)
    {
        var separator = LastSeparator(path);
        return separator >= 0 ? path[(separator + 1)..] : path;
    }

    private static string GetFileExtension(string path)
    {
        var separator = LastSeparator(path);
        var dot = path.LastIndexOf('.');
        return dot > separator ? path[dot..] : string.Empty;
    }

    private static FerruleValue ResolveFilePath(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("resolve_filepath", arguments, 2);
        var basePath = RequireString(arguments[0], "resolve_filepath");
        var path = RequireString(arguments[1], "resolve_filepath");
        if (IsAbsolute(path))
        {
            return FerruleValue.FromString(path);
        }

        var delimiter = CommonSeparator(basePath, path);
        var folder = basePath;
        if (folder.Length > 0 && !EndsWithSeparator(folder))
        {
            folder += delimiter;
        }

        var relative = StripCurrentDirectories(path);
        while (TryParentRemainder(relative, out var remainder))
        {
            folder = ParentFolder(folder, delimiter);
            relative = remainder;
        }

        return FerruleValue.FromString(folder + relative);
    }

    private static int LastSeparator(string path) => path.LastIndexOfAny(['/', '\\']);

    private static char? PathSeparator(string path)
    {
        var forward = path.Contains('/');
        var backward = path.Contains('\\');
        return (forward, backward) switch
        {
            (true, false) => '/',
            (false, true) => '\\',
            _ => null,
        };
    }

    private static char CommonSeparator(string basePath, string path)
    {
        var left = PathSeparator(basePath);
        var right = PathSeparator(path);
        if (left.HasValue && right.HasValue && left == right)
        {
            return left.Value;
        }
        if (left.HasValue && !right.HasValue)
        {
            return left.Value;
        }
        if (!left.HasValue && right.HasValue)
        {
            return right.Value;
        }
        return '\\';
    }

    private static bool IsAbsolute(string path) => StartsWithSeparator(path) || path.Contains(':');

    private static string StripCurrentDirectories(string path)
    {
        while (true)
        {
            if (path == ".")
            {
                return string.Empty;
            }
            if (
                path.StartsWith("./", StringComparison.Ordinal)
                || path.StartsWith(".\\", StringComparison.Ordinal)
            )
            {
                path = path[2..];
                continue;
            }
            return path;
        }
    }

    private static bool TryParentRemainder(string path, out string remainder)
    {
        if (path == "..")
        {
            remainder = string.Empty;
            return true;
        }
        if (
            path.StartsWith("../", StringComparison.Ordinal)
            || path.StartsWith("..\\", StringComparison.Ordinal)
        )
        {
            remainder = path[3..];
            return true;
        }

        remainder = string.Empty;
        return false;
    }

    private static string ParentFolder(string folder, char delimiter)
    {
        var trimmed = folder.TrimEnd('/', '\\');
        if (trimmed.Length == 0 && StartsWithSeparator(folder))
        {
            return delimiter.ToString();
        }
        if (IsDrivePrefix(trimmed))
        {
            return trimmed + delimiter;
        }

        var separator = LastSeparator(trimmed);
        if (separator >= 0)
        {
            return trimmed[..(separator + 1)];
        }
        return trimmed.Length == 0 ? $"..{delimiter}" : string.Empty;
    }

    private static bool StartsWithSeparator(string path) =>
        path.Length > 0 && path[0] is '/' or '\\';

    private static bool EndsWithSeparator(string path) =>
        path.Length > 0 && path[^1] is '/' or '\\';

    private static bool IsDrivePrefix(string path) =>
        path.Length == 2
        && ((path[0] is >= 'a' and <= 'z') || (path[0] is >= 'A' and <= 'Z'))
        && path[1] == ':';
}
