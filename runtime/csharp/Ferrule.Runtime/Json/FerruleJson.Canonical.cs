/*
 * The binary64 number parser below adapts the default parser behavior from
 * serde_json 1.0.150 by Erick Tryzelaar and David Tolnay (MIT OR Apache-2.0).
 * The adapted portion is distributed under serde_json's MIT terms:
 *
 * Permission is hereby granted, free of charge, to any
 * person obtaining a copy of this software and associated
 * documentation files (the "Software"), to deal in the
 * Software without restriction, including without
 * limitation the rights to use, copy, modify, merge,
 * publish, distribute, sublicense, and/or sell copies of
 * the Software, and to permit persons to whom the
 * Software is furnished to do so, subject to the following
 * conditions:
 *
 * The above copyright notice and this permission notice
 * shall be included in all copies or substantial portions
 * of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
 * ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
 * TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
 * PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
 * SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
 * CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
 * OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
 * IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
 * DEALINGS IN THE SOFTWARE.
 */

using System.Buffers;
using System.Buffers.Text;
using System.Globalization;
using System.Text;
using System.Text.Json;

namespace Ferrule.Runtime;

public static partial class FerruleJson
{
    // Retain serde-compatible integer tags and correctly rounded finite floats
    // across boundary leaves, embedded metadata, and arbitrary-JSON graph text.
    // Lexical string coercion and shortest-decimal formatting remain separate.

    private sealed class CanonicalNumberOutOfRangeException : Exception;

    private enum SerdeNumberKind
    {
        Unsigned,
        Signed,
        Float,
    }

    private readonly record struct SerdeParsedNumber(
        SerdeNumberKind Kind,
        ulong UnsignedValue,
        long SignedValue,
        double FloatValue
    )
    {
        public static SerdeParsedNumber Unsigned(ulong value) =>
            new(SerdeNumberKind.Unsigned, value, 0, 0);

        public static SerdeParsedNumber Signed(long value) =>
            new(SerdeNumberKind.Signed, 0, value, 0);

        public static SerdeParsedNumber Float(double value) =>
            new(SerdeNumberKind.Float, 0, 0, value);

        public double AsDouble() =>
            Kind switch
            {
                SerdeNumberKind.Unsigned => (double)UnsignedValue,
                SerdeNumberKind.Signed => (double)SignedValue,
                _ => FloatValue,
            };
    }

    private static readonly SearchValues<char> NumberPunctuation = SearchValues.Create(".eE");
    private static readonly SearchValues<char> ExponentChars = SearchValues.Create("eE");
    private static readonly SearchValues<byte> Utf8NumberPunctuation = SearchValues.Create(".eE"u8);
    private static readonly SearchValues<byte> Utf8ExponentChars = SearchValues.Create("eE"u8);

    private static bool TryParseSerdeNumber(string token, out SerdeParsedNumber parsed)
    {
        try
        {
            parsed = ParseSerdeNumber(token);
            return true;
        }
        catch (CanonicalNumberOutOfRangeException)
        {
            parsed = default;
            return false;
        }
    }

    private static bool TryParseSerdeNumberUtf8(
        ReadOnlySpan<byte> token,
        out SerdeParsedNumber parsed
    )
    {
        if (token.IsEmpty)
        {
            parsed = default;
            return false;
        }
        var negative = token[0] == (byte)'-';
        if (token.IndexOfAny(Utf8NumberPunctuation) < 0)
        {
            if (
                !negative
                && ulong.TryParse(
                    token,
                    NumberStyles.None,
                    CultureInfo.InvariantCulture,
                    out var unsigned
                )
            )
            {
                parsed = SerdeParsedNumber.Unsigned(unsigned);
                return true;
            }
            if (
                negative
                && long.TryParse(
                    token,
                    NumberStyles.AllowLeadingSign,
                    CultureInfo.InvariantCulture,
                    out var signed
                )
            )
            {
                parsed =
                    signed == 0 ? SerdeParsedNumber.Float(-0.0) : SerdeParsedNumber.Signed(signed);
                return true;
            }
        }

        var mantissaEnd = token.IndexOfAny(Utf8ExponentChars);
        if (mantissaEnd < 0)
        {
            mantissaEnd = token.Length;
        }
        var nonzero = false;
        for (var offset = negative ? 1 : 0; offset < mantissaEnd; offset++)
        {
            if (token[offset] is >= (byte)'1' and <= (byte)'9')
            {
                nonzero = true;
                break;
            }
        }
        if (!nonzero)
        {
            parsed = SerdeParsedNumber.Float(negative ? -0.0 : 0.0);
            return true;
        }

        if (
            !double.TryParse(
                token,
                NumberStyles.Float,
                CultureInfo.InvariantCulture,
                out var number
            ) || !double.IsFinite(number)
        )
        {
            parsed = default;
            return false;
        }

        parsed = SerdeParsedNumber.Float(number);
        return true;
    }

    private static bool TryGetSerdeInt64(JsonElement element, out long value)
    {
        if (
            element.ValueKind == JsonValueKind.Number
            && TryParseSerdeNumber(element.GetRawText(), out var parsed)
        )
        {
            if (parsed.Kind == SerdeNumberKind.Signed)
            {
                value = parsed.SignedValue;
                return true;
            }
            if (parsed.Kind == SerdeNumberKind.Unsigned && parsed.UnsignedValue <= long.MaxValue)
            {
                value = (long)parsed.UnsignedValue;
                return true;
            }
        }
        value = 0;
        return false;
    }

    private static bool TryGetSerdeUInt64(JsonElement element, out ulong value)
    {
        if (
            element.ValueKind == JsonValueKind.Number
            && TryParseSerdeNumber(element.GetRawText(), out var parsed)
        )
        {
            if (parsed.Kind == SerdeNumberKind.Unsigned)
            {
                value = parsed.UnsignedValue;
                return true;
            }
            if (parsed.Kind == SerdeNumberKind.Signed && parsed.SignedValue >= 0)
            {
                value = (ulong)parsed.SignedValue;
                return true;
            }
        }
        value = 0;
        return false;
    }

    private static string CanonicalizeAnyJson(JsonElement element)
    {
        try
        {
            return CanonicalizeAnyJsonUnchecked(element);
        }
        catch (CanonicalNumberOutOfRangeException error)
        {
            throw Boundary("JSON number is out of range.", error);
        }
    }

    private static bool TryValidateAnyJsonNumbers(JsonElement element)
    {
        switch (element.ValueKind)
        {
            case JsonValueKind.Number:
                return TryParseSerdeNumber(element.GetRawText(), out _);
            case JsonValueKind.Array:
                foreach (var item in element.EnumerateArray())
                {
                    if (!TryValidateAnyJsonNumbers(item))
                    {
                        return false;
                    }
                }
                return true;
            case JsonValueKind.Object:
                foreach (var property in element.EnumerateObject())
                {
                    if (!TryValidateAnyJsonNumbers(property.Value))
                    {
                        return false;
                    }
                }
                return true;
            default:
                return true;
        }
    }

    private static string CanonicalizeAnyJsonUnchecked(JsonElement element)
    {
        var text = new StringBuilder();
        AppendCanonicalAnyJson(text, element, preserveNumbers: false);
        return text.ToString();
    }

    // Output predicates inspect an already-normalized Value. Retain its
    // numeric tokens without another parse/format pass; only strings and
    // object keys need canonical escaping here.
    private static string CanonicalizeOutputAnyJson(JsonElement element)
    {
        var text = new StringBuilder();
        AppendCanonicalAnyJson(text, element, preserveNumbers: true);
        return text.ToString();
    }

    private static void AppendCanonicalAnyJson(
        StringBuilder text,
        JsonElement element,
        bool preserveNumbers
    )
    {
        switch (element.ValueKind)
        {
            case JsonValueKind.Null:
                text.Append("null");
                return;
            case JsonValueKind.True:
                text.Append("true");
                return;
            case JsonValueKind.False:
                text.Append("false");
                return;
            case JsonValueKind.String:
                AppendSerdeString(text, element.GetString() ?? string.Empty);
                return;
            case JsonValueKind.Number:
                text.Append(
                    preserveNumbers
                        ? element.GetRawText()
                        : CanonicalSerdeNumber(element.GetRawText())
                );
                return;
            case JsonValueKind.Array:
                text.Append('[');
                var firstItem = true;
                foreach (var item in element.EnumerateArray())
                {
                    if (!firstItem)
                    {
                        text.Append(',');
                    }
                    firstItem = false;
                    AppendCanonicalAnyJson(text, item, preserveNumbers);
                }
                text.Append(']');
                return;
            case JsonValueKind.Object:
                text.Append('{');
                // serde_json's preserve_order map keeps the first key position
                // when a later duplicate replaces its value.
                var firstProperty = true;
                foreach (var property in OrderedProperties(element))
                {
                    if (!firstProperty)
                    {
                        text.Append(',');
                    }
                    firstProperty = false;
                    AppendSerdeString(text, property.Name);
                    text.Append(':');
                    AppendCanonicalAnyJson(text, property.Value, preserveNumbers);
                }
                text.Append('}');
                return;
            default:
                throw Boundary("JSON arbitrary value is invalid.");
        }
    }

    internal static void AppendSerdeString(StringBuilder text, string value)
    {
        // serde_json leaves every valid non-ASCII scalar literal, including
        // supplementary characters and U+2028/U+2029; only JSON's required
        // ASCII escapes and C0 controls are transformed.
        const string hex = "0123456789abcdef";
        text.Append('"');
        foreach (var character in value)
        {
            switch (character)
            {
                case '"':
                    text.Append("\\\"");
                    break;
                case '\\':
                    text.Append("\\\\");
                    break;
                case '\b':
                    text.Append("\\b");
                    break;
                case '\t':
                    text.Append("\\t");
                    break;
                case '\n':
                    text.Append("\\n");
                    break;
                case '\f':
                    text.Append("\\f");
                    break;
                case '\r':
                    text.Append("\\r");
                    break;
                case < ' ':
                    text.Append("\\u00");
                    text.Append(hex[character >> 4]);
                    text.Append(hex[character & 15]);
                    break;
                default:
                    text.Append(character);
                    break;
            }
        }
        text.Append('"');
    }

    /// <summary>
    /// Single-pass canonical UTF-8 JSON writer matching serde_json's escaping,
    /// number formatting, and two-space pretty or compact layout directly without
    /// intermediate Utf8JsonWriter, Utf8JsonReader, or StringBuilder passes.
    /// </summary>
    private sealed class CanonicalJsonWriter : IDisposable
    {
        private const byte FrameObject = 1;
        private const byte FrameHasItems = 2;
        private const byte FrameAwaitingValue = 4;
        private const int MaxPooledBufferBytes = 4 * 1024 * 1024;

        private static readonly SearchValues<char> JsonAsciiEscapeChars = SearchValues.Create(
            "\u0000\u0001\u0002\u0003\u0004\u0005\u0006\u0007\u0008\u0009\u000A\u000B\u000C\u000D\u000E\u000F"
                + "\u0010\u0011\u0012\u0013\u0014\u0015\u0016\u0017\u0018\u0019\u001A\u001B\u001C\u001D\u001E\u001F\"\\"
        );

        private static readonly byte[] HexLower = "0123456789abcdef"u8.ToArray();

        private readonly bool _compact;
        private readonly bool _usePool;
        private readonly int _maxBufferBytes;
        private readonly string? _limitLabel;
        private byte[] _buffer;
        private bool _bufferRented;
        private int _written;
        private byte[] _frames;
        private int _depth;
        private bool _rootWritten;

        public CanonicalJsonWriter(
            bool compact = false,
            int initialCapacity = 4096,
            int maxBufferBytes = int.MaxValue,
            string? limitLabel = null,
            bool usePool = false
        )
        {
            _compact = compact;
            _usePool = usePool;
            _maxBufferBytes = maxBufferBytes;
            _limitLabel = limitLabel;
            var initial = Math.Min(initialCapacity, maxBufferBytes);
            if (usePool && initial <= MaxPooledBufferBytes)
            {
                _buffer = ArrayPool<byte>.Shared.Rent(initial);
                _bufferRented = true;
            }
            else
            {
                _buffer = new byte[initial];
                _bufferRented = false;
            }
            _frames = new byte[32];
        }

        public void Dispose()
        {
            if (_bufferRented)
            {
                _bufferRented = false;
                var rented = _buffer;
                _buffer = Array.Empty<byte>();
                ArrayPool<byte>.Shared.Return(rented, clearArray: false);
            }
        }

        public int WrittenCount => _written;
        public ReadOnlySpan<byte> WrittenSpan => _buffer.AsSpan(0, _written);
        public ReadOnlyMemory<byte> WrittenMemory => _buffer.AsMemory(0, _written);

        public string ToText() => StrictUtf8.GetString(_buffer, 0, _written);

        public byte[] ToBytes()
        {
            var copy = GC.AllocateUninitializedArray<byte>(_written);
            _buffer.AsSpan(0, _written).CopyTo(copy);
            return copy;
        }

        private void EnsureCapacity(int additional)
        {
            var needed = (long)_written + additional;
            if (needed > _maxBufferBytes)
            {
                throw Boundary(
                    _limitLabel is not null
                        ? $"{_limitLabel} exceeds the {_maxBufferBytes}-byte limit."
                        : $"JSON output is {needed} bytes; maximum is {_maxBufferBytes}."
                );
            }
            if (needed <= _buffer.Length)
            {
                return;
            }
            var doubled = Math.Min((long)_buffer.Length * 2, Array.MaxLength);
            var target = checked((int)Math.Min((long)_maxBufferBytes, Math.Max(needed, doubled)));
            if (_usePool && target <= MaxPooledBufferBytes)
            {
                var next = ArrayPool<byte>.Shared.Rent(target);
                _buffer.AsSpan(0, _written).CopyTo(next);
                if (_bufferRented)
                {
                    ArrayPool<byte>.Shared.Return(_buffer, clearArray: false);
                }
                _buffer = next;
                _bufferRented = true;
            }
            else if (_bufferRented)
            {
                var next = GC.AllocateUninitializedArray<byte>(target);
                _buffer.AsSpan(0, _written).CopyTo(next);
                ArrayPool<byte>.Shared.Return(_buffer, clearArray: false);
                _buffer = next;
                _bufferRented = false;
            }
            else
            {
                Array.Resize(ref _buffer, target);
            }
        }

        private void WriteByte(byte value)
        {
            EnsureCapacity(1);
            _buffer[_written++] = value;
        }

        private void WriteRawUtf8(ReadOnlySpan<byte> bytes)
        {
            EnsureCapacity(bytes.Length);
            bytes.CopyTo(_buffer.AsSpan(_written));
            _written += bytes.Length;
        }

        private void WriteIndent(int depth)
        {
            var spaces = checked(depth * 2);
            if (spaces == 0)
            {
                return;
            }
            EnsureCapacity(spaces);
            _buffer.AsSpan(_written, spaces).Fill((byte)' ');
            _written += spaces;
        }

        private void WriteSeparator(bool hasItems)
        {
            if (_compact)
            {
                if (hasItems)
                {
                    WriteByte((byte)',');
                }
                return;
            }
            var spaces = checked(_depth * 2);
            EnsureCapacity((hasItems ? 2 : 1) + spaces);
            if (hasItems)
            {
                _buffer[_written++] = (byte)',';
            }
            _buffer[_written++] = (byte)'\n';
            if (spaces > 0)
            {
                _buffer.AsSpan(_written, spaces).Fill((byte)' ');
                _written += spaces;
            }
        }

        private void BeginValue()
        {
            if (_depth == 0)
            {
                if (_rootWritten)
                {
                    throw Boundary("JSON output contains more than one root value.");
                }
                _rootWritten = true;
                return;
            }
            var frame = _frames[_depth - 1];
            if ((frame & FrameObject) != 0)
            {
                if ((frame & FrameAwaitingValue) == 0)
                {
                    throw Boundary("JSON output contains an unnamed object value.");
                }
                _frames[_depth - 1] = (byte)(frame & ~FrameAwaitingValue);
            }
            else
            {
                WriteSeparator((frame & FrameHasItems) != 0);
                _frames[_depth - 1] = (byte)(frame | FrameHasItems);
            }
        }

        private void PushFrame(byte kind)
        {
            if (_depth == _frames.Length)
            {
                Array.Resize(ref _frames, checked(_frames.Length * 2));
            }
            _frames[_depth++] = kind;
        }

        public void WriteStartObject()
        {
            BeginValue();
            WriteByte((byte)'{');
            PushFrame(FrameObject);
        }

        public void WriteEndObject()
        {
            if (_depth == 0)
            {
                throw Boundary("JSON output has an unmatched container end.");
            }
            var finished = _frames[--_depth];
            if ((finished & FrameAwaitingValue) != 0 || (finished & FrameObject) == 0)
            {
                throw Boundary("JSON output has an invalid container end.");
            }
            if ((finished & FrameHasItems) != 0 && !_compact)
            {
                WriteByte((byte)'\n');
                WriteIndent(_depth);
            }
            WriteByte((byte)'}');
        }

        public void WriteStartArray()
        {
            BeginValue();
            WriteByte((byte)'[');
            PushFrame(0);
        }

        public void WriteEndArray()
        {
            if (_depth == 0)
            {
                throw Boundary("JSON output has an unmatched container end.");
            }
            var finished = _frames[--_depth];
            if ((finished & FrameAwaitingValue) != 0 || (finished & FrameObject) != 0)
            {
                throw Boundary("JSON output has an invalid container end.");
            }
            if ((finished & FrameHasItems) != 0 && !_compact)
            {
                WriteByte((byte)'\n');
                WriteIndent(_depth);
            }
            WriteByte((byte)']');
        }

        public void WritePropertyName(string name)
        {
            if (_depth == 0)
            {
                throw Boundary("JSON output has a property outside an object.");
            }
            var owner = _frames[_depth - 1];
            if ((owner & FrameObject) == 0 || (owner & FrameAwaitingValue) != 0)
            {
                throw Boundary("JSON output has a property outside an object.");
            }
            WriteSeparator((owner & FrameHasItems) != 0);
            WriteEscapedString(name);
            if (_compact)
            {
                WriteByte((byte)':');
            }
            else
            {
                EnsureCapacity(2);
                _buffer[_written++] = (byte)':';
                _buffer[_written++] = (byte)' ';
            }
            _frames[_depth - 1] = (byte)(owner | FrameHasItems | FrameAwaitingValue);
        }

        public void WriteStringValue(string value)
        {
            BeginValue();
            WriteEscapedString(value);
        }

        public void WriteNumberValue(long value)
        {
            BeginValue();
            EnsureCapacity(24);
            if (!Utf8Formatter.TryFormat(value, _buffer.AsSpan(_written), out var written))
            {
                throw Boundary("JSON output number formatting failed.");
            }
            _written += written;
        }

        public void WriteFiniteDouble(double value)
        {
            BeginValue();
            WriteSerdeFloat(value);
        }

        public void WriteBooleanValue(bool value)
        {
            BeginValue();
            WriteRawUtf8(value ? "true"u8 : "false"u8);
        }

        public void WriteNullValue()
        {
            BeginValue();
            WriteRawUtf8("null"u8);
        }

        public void WriteRawAscii(string ascii)
        {
            BeginValue();
            var span = ascii.AsSpan();
            EnsureCapacity(span.Length);
            if (
                Ascii.FromUtf16(span, _buffer.AsSpan(_written), out var written)
                != OperationStatus.Done
            )
            {
                throw Boundary("JSON output contains non-ASCII syntax outside a string.");
            }
            _written += written;
        }

        public void WriteRawCanonicalValue(ReadOnlySpan<byte> utf8)
        {
            BeginValue();
            WriteRawUtf8(utf8);
        }

        public void WriteJsonElement(JsonElement element, bool preserveNumbers)
        {
            switch (element.ValueKind)
            {
                case JsonValueKind.Null:
                    WriteNullValue();
                    return;
                case JsonValueKind.True:
                    WriteBooleanValue(true);
                    return;
                case JsonValueKind.False:
                    WriteBooleanValue(false);
                    return;
                case JsonValueKind.String:
                    WriteStringValue(element.GetString() ?? string.Empty);
                    return;
                case JsonValueKind.Number:
                    WriteRawAscii(
                        preserveNumbers
                            ? element.GetRawText()
                            : CanonicalSerdeNumber(element.GetRawText())
                    );
                    return;
                case JsonValueKind.Array:
                    WriteStartArray();
                    foreach (var item in element.EnumerateArray())
                    {
                        WriteJsonElement(item, preserveNumbers);
                    }
                    WriteEndArray();
                    return;
                case JsonValueKind.Object:
                    WriteStartObject();
                    foreach (var property in OrderedProperties(element))
                    {
                        WritePropertyName(property.Name);
                        WriteJsonElement(property.Value, preserveNumbers);
                    }
                    WriteEndObject();
                    return;
                default:
                    throw Boundary("JSON output contains an unsupported token.");
            }
        }

        public void FinishDocument()
        {
            if (!_rootWritten || _depth != 0)
            {
                throw Boundary("JSON output is incomplete.");
            }
            if (!_compact)
            {
                WriteByte((byte)'\n');
            }
        }

        private void WriteEscapedString(string value)
        {
            var span = value.AsSpan();
            if (Ascii.IsValid(span) && span.IndexOfAny(JsonAsciiEscapeChars) < 0)
            {
                EnsureCapacity(span.Length + 2);
                _buffer[_written++] = (byte)'"';
                if (!span.IsEmpty)
                {
                    Ascii.FromUtf16(span, _buffer.AsSpan(_written), out var written);
                    _written += written;
                }
                _buffer[_written++] = (byte)'"';
                return;
            }

            EnsureCapacity(span.Length + 2);
            _buffer[_written++] = (byte)'"';
            var index = 0;
            while (index < span.Length)
            {
                var runStart = index;
                while (index < span.Length)
                {
                    var ch = span[index];
                    if (ch < ' ' || ch > 0x7f || ch == '"' || ch == '\\')
                    {
                        break;
                    }
                    index++;
                }
                if (index > runStart)
                {
                    var run = span.Slice(runStart, index - runStart);
                    EnsureCapacity(run.Length);
                    Ascii.FromUtf16(run, _buffer.AsSpan(_written), out var written);
                    _written += written;
                    if (index == span.Length)
                    {
                        break;
                    }
                }

                var character = span[index];
                if (character <= 0x7f)
                {
                    switch (character)
                    {
                        case '"':
                            WriteRawUtf8("\\\""u8);
                            break;
                        case '\\':
                            WriteRawUtf8("\\\\"u8);
                            break;
                        case '\b':
                            WriteRawUtf8("\\b"u8);
                            break;
                        case '\t':
                            WriteRawUtf8("\\t"u8);
                            break;
                        case '\n':
                            WriteRawUtf8("\\n"u8);
                            break;
                        case '\f':
                            WriteRawUtf8("\\f"u8);
                            break;
                        case '\r':
                            WriteRawUtf8("\\r"u8);
                            break;
                        default:
                            EnsureCapacity(6);
                            _buffer[_written++] = (byte)'\\';
                            _buffer[_written++] = (byte)'u';
                            _buffer[_written++] = (byte)'0';
                            _buffer[_written++] = (byte)'0';
                            _buffer[_written++] = HexLower[character >> 4];
                            _buffer[_written++] = HexLower[character & 15];
                            break;
                    }
                    index++;
                }
                else if (character <= 0x7ff)
                {
                    EnsureCapacity(2);
                    _buffer[_written++] = (byte)(0xc0 | (character >> 6));
                    _buffer[_written++] = (byte)(0x80 | (character & 0x3f));
                    index++;
                }
                else if (char.IsHighSurrogate(character))
                {
                    if (index + 1 >= span.Length || !char.IsLowSurrogate(span[index + 1]))
                    {
                        _ = StrictUtf8.GetByteCount(span.Slice(index, 1));
                        throw Boundary("JSON output contains an unpaired UTF-16 surrogate.");
                    }
                    var scalar = char.ConvertToUtf32(character, span[index + 1]);
                    EnsureCapacity(4);
                    _buffer[_written++] = (byte)(0xf0 | (scalar >> 18));
                    _buffer[_written++] = (byte)(0x80 | ((scalar >> 12) & 0x3f));
                    _buffer[_written++] = (byte)(0x80 | ((scalar >> 6) & 0x3f));
                    _buffer[_written++] = (byte)(0x80 | (scalar & 0x3f));
                    index += 2;
                }
                else if (char.IsLowSurrogate(character))
                {
                    _ = StrictUtf8.GetByteCount(span.Slice(index, 1));
                    throw Boundary("JSON output contains an unpaired UTF-16 surrogate.");
                }
                else
                {
                    EnsureCapacity(3);
                    _buffer[_written++] = (byte)(0xe0 | (character >> 12));
                    _buffer[_written++] = (byte)(0x80 | ((character >> 6) & 0x3f));
                    _buffer[_written++] = (byte)(0x80 | (character & 0x3f));
                    index++;
                }
            }
            WriteByte((byte)'"');
        }

        private void WriteSerdeFloat(double number)
        {
            if (!double.IsFinite(number))
            {
                throw new CanonicalNumberOutOfRangeException();
            }
            if (number == 0)
            {
                WriteRawUtf8(BitConverter.DoubleToInt64Bits(number) < 0 ? "-0.0"u8 : "0.0"u8);
                return;
            }

            Span<char> lexical = stackalloc char[40];
            if (
                !Math.Abs(number)
                    .TryFormat(lexical, out var lexicalLen, "R", CultureInfo.InvariantCulture)
            )
            {
                var fallback = FormatSerdeFloat(number);
                EnsureCapacity(fallback.Length);
                Ascii.FromUtf16(
                    fallback.AsSpan(),
                    _buffer.AsSpan(_written),
                    out var fallbackWritten
                );
                _written += fallbackWritten;
                return;
            }

            var lexicalSpan = lexical.Slice(0, lexicalLen);
            var exponentMarker = lexicalSpan.IndexOfAny(ExponentChars);
            var decimalPower =
                exponentMarker < 0
                    ? 0
                    : int.Parse(
                        lexicalSpan.Slice(exponentMarker + 1),
                        CultureInfo.InvariantCulture
                    );
            var mantissaEnd = exponentMarker < 0 ? lexicalLen : exponentMarker;

            Span<byte> digits = stackalloc byte[32];
            var digitCount = 0;
            var beforePoint = 0;
            var seenPoint = false;
            for (var index = 0; index < mantissaEnd; index++)
            {
                var ch = lexicalSpan[index];
                if (ch == '.')
                {
                    seenPoint = true;
                }
                else
                {
                    digits[digitCount++] = (byte)ch;
                    if (!seenPoint)
                    {
                        beforePoint++;
                    }
                }
            }

            decimalPower += beforePoint - digitCount;
            var start = 0;
            while (digitCount - start > 1 && digits[start] == (byte)'0')
            {
                start++;
            }
            var end = digitCount;
            while (end - start > 1 && digits[end - 1] == (byte)'0')
            {
                end--;
                decimalPower++;
            }

            var sigLen = end - start;
            var adjustedExponent = decimalPower + sigLen - 1;
            var sig = digits.Slice(start, sigLen);
            if (number < 0)
            {
                WriteByte((byte)'-');
            }
            if (adjustedExponent is >= -5 and <= 15)
            {
                var point = sigLen + decimalPower;
                if (point <= 0)
                {
                    var leadingZeros = -point;
                    EnsureCapacity(2 + leadingZeros + sigLen);
                    _buffer[_written++] = (byte)'0';
                    _buffer[_written++] = (byte)'.';
                    if (leadingZeros > 0)
                    {
                        _buffer.AsSpan(_written, leadingZeros).Fill((byte)'0');
                        _written += leadingZeros;
                    }
                    sig.CopyTo(_buffer.AsSpan(_written));
                    _written += sigLen;
                }
                else if (point >= sigLen)
                {
                    var trailingZeros = point - sigLen;
                    EnsureCapacity(sigLen + trailingZeros + 2);
                    sig.CopyTo(_buffer.AsSpan(_written));
                    _written += sigLen;
                    if (trailingZeros > 0)
                    {
                        _buffer.AsSpan(_written, trailingZeros).Fill((byte)'0');
                        _written += trailingZeros;
                    }
                    _buffer[_written++] = (byte)'.';
                    _buffer[_written++] = (byte)'0';
                }
                else
                {
                    EnsureCapacity(sigLen + 1);
                    sig.Slice(0, point).CopyTo(_buffer.AsSpan(_written));
                    _written += point;
                    _buffer[_written++] = (byte)'.';
                    sig.Slice(point).CopyTo(_buffer.AsSpan(_written));
                    _written += sigLen - point;
                }
            }
            else
            {
                EnsureCapacity(sigLen + 16);
                _buffer[_written++] = sig[0];
                if (sigLen > 1)
                {
                    _buffer[_written++] = (byte)'.';
                    sig.Slice(1).CopyTo(_buffer.AsSpan(_written));
                    _written += sigLen - 1;
                }
                _buffer[_written++] = (byte)'e';
                _buffer[_written++] = adjustedExponent >= 0 ? (byte)'+' : (byte)'-';
                Utf8Formatter.TryFormat(
                    Math.Abs(adjustedExponent),
                    _buffer.AsSpan(_written),
                    out var expWritten
                );
                _written += expWritten;
            }
        }
    }

    private static string CanonicalSerdeNumber(string token)
    {
        var parsed = ParseSerdeNumber(token);
        return parsed.Kind switch
        {
            SerdeNumberKind.Unsigned => parsed.UnsignedValue.ToString(CultureInfo.InvariantCulture),
            SerdeNumberKind.Signed => parsed.SignedValue.ToString(CultureInfo.InvariantCulture),
            _ => FormatSerdeFloat(parsed.FloatValue),
        };
    }

    private static SerdeParsedNumber ParseSerdeNumber(string token)
    {
        // Callers supply a complete number token from validated JSON. Keep
        // integer tags exact before rounding decimal/exponent tokens to binary64.
        var negative = token[0] == '-';
        if (token.AsSpan().IndexOfAny(NumberPunctuation) < 0)
        {
            if (
                !negative
                && ulong.TryParse(
                    token,
                    NumberStyles.None,
                    CultureInfo.InvariantCulture,
                    out var unsigned
                )
            )
            {
                return SerdeParsedNumber.Unsigned(unsigned);
            }
            if (
                negative
                && long.TryParse(
                    token,
                    NumberStyles.AllowLeadingSign,
                    CultureInfo.InvariantCulture,
                    out var signed
                )
            )
            {
                return signed == 0
                    ? SerdeParsedNumber.Float(-0.0)
                    : SerdeParsedNumber.Signed(signed);
            }
        }

        // Zero remains finite even with an arbitrarily large exponent. Inspect
        // every mantissa digit rather than a truncated significand.
        var mantissaEnd = token.AsSpan().IndexOfAny(ExponentChars);
        if (mantissaEnd < 0)
        {
            mantissaEnd = token.Length;
        }
        var nonzero = false;
        for (var offset = negative ? 1 : 0; offset < mantissaEnd; offset++)
        {
            nonzero |= token[offset] is >= '1' and <= '9';
        }
        if (!nonzero)
        {
            return SerdeParsedNumber.Float(negative ? -0.0 : 0.0);
        }

        // .NET's full-token conversion rounds once, including midpoint tails,
        // subnormals and saturated exponents. Reject overflow explicitly because
        // TryParse can successfully return infinity for an out-of-range token.
        if (
            !double.TryParse(
                token,
                NumberStyles.Float,
                CultureInfo.InvariantCulture,
                out var number
            ) || !double.IsFinite(number)
        )
        {
            throw new CanonicalNumberOutOfRangeException();
        }
        return SerdeParsedNumber.Float(number == 0 && negative ? -0.0 : number);
    }

    internal static string FormatSerdeFloat(double number)
    {
        if (!double.IsFinite(number))
        {
            throw new CanonicalNumberOutOfRangeException();
        }
        if (number == 0)
        {
            return BitConverter.DoubleToInt64Bits(number) < 0 ? "-0.0" : "0.0";
        }

        var negative = number < 0;
        var lexical = Math.Abs(number).ToString("R", CultureInfo.InvariantCulture);
        var exponentMarker = lexical.IndexOfAny(['E', 'e']);
        var decimalPower =
            exponentMarker < 0
                ? 0
                : int.Parse(lexical.AsSpan(exponentMarker + 1), CultureInfo.InvariantCulture);
        var mantissaEnd = exponentMarker < 0 ? lexical.Length : exponentMarker;
        var digits = new StringBuilder(mantissaEnd);
        var beforePoint = 0;
        var seenPoint = false;
        for (var index = 0; index < mantissaEnd; index++)
        {
            if (lexical[index] == '.')
            {
                seenPoint = true;
            }
            else
            {
                digits.Append(lexical[index]);
                if (!seenPoint)
                {
                    beforePoint++;
                }
            }
        }

        decimalPower += beforePoint - digits.Length;
        while (digits.Length > 1 && digits[0] == '0')
        {
            digits.Remove(0, 1);
        }
        while (digits.Length > 1 && digits[^1] == '0')
        {
            digits.Length--;
            decimalPower++;
        }

        var adjustedExponent = decimalPower + digits.Length - 1;
        string result;
        if (adjustedExponent is >= -5 and <= 15)
        {
            var point = digits.Length + decimalPower;
            result =
                point <= 0 ? "0." + new string('0', -point) + digits
                : point >= digits.Length ? digits + new string('0', point - digits.Length) + ".0"
                : digits.ToString(0, point) + "." + digits.ToString(point, digits.Length - point);
        }
        else
        {
            result =
                digits.Length == 1
                    ? digits.ToString()
                    : digits[0] + "." + digits.ToString(1, digits.Length - 1);
            result += adjustedExponent >= 0 ? "e+" : "e-";
            result += Math.Abs(adjustedExponent).ToString(CultureInfo.InvariantCulture);
        }
        return negative ? "-" + result : result;
    }
}
