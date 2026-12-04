using System.Globalization;
using System.Text;

namespace Ferrule.Runtime;

/// <summary>The scalar tags supported by Ferrule mappings.</summary>
public enum FerruleValueKind
{
    Null,
    JsonNull,
    XmlNil,
    Bool,
    Int64,
    Double,
    String,
    Decimal,
}

/// <summary>
/// A closed tagged scalar value. The private constructor prevents a tag from
/// being paired with the wrong payload; the default value is valid Null.
/// </summary>
public readonly struct FerruleValue : IEquatable<FerruleValue>
{
    private readonly long _bits;
    private readonly object? _payload;

    private FerruleValue(FerruleValueKind kind, long bits)
    {
        Kind = kind;
        _bits = bits;
        _payload = null;
    }

    private FerruleValue(FerruleValueKind kind, object? payload)
    {
        Kind = kind;
        _bits = 0;
        _payload = payload;
    }

    public FerruleValueKind Kind { get; }

    public static FerruleValue Null => default;

    public static FerruleValue JsonNull => new(FerruleValueKind.JsonNull, 0L);

    public static FerruleValue XmlNil => new(FerruleValueKind.XmlNil, 0L);

    public static FerruleValue FromBoolean(bool value) =>
        new(FerruleValueKind.Bool, value ? 1L : 0L);

    public static FerruleValue FromInt64(long value) => new(FerruleValueKind.Int64, value);

    /// <summary>Preserves the full IEEE-754 domain used by Rust <c>ir::Value</c>.</summary>
    public static FerruleValue FromDouble(double value) =>
        new(FerruleValueKind.Double, BitConverter.DoubleToInt64Bits(value));

    public static FerruleValue FromDecimal(FerruleDecimal96 value) =>
        new(FerruleValueKind.Decimal, (object)value);

    public static FerruleValue FromString(string value)
    {
        ArgumentNullException.ThrowIfNull(value);
        FerruleUnicode.RequireWellFormed(value, nameof(value));
        return new(FerruleValueKind.String, (object)value);
    }

    public bool BooleanValue =>
        Kind == FerruleValueKind.Bool ? _bits != 0 : throw KindMismatch(FerruleValueKind.Bool);

    public long Int64Value =>
        Kind == FerruleValueKind.Int64 ? _bits : throw KindMismatch(FerruleValueKind.Int64);

    public double DoubleValue =>
        Kind == FerruleValueKind.Double
            ? BitConverter.Int64BitsToDouble(_bits)
            : throw KindMismatch(FerruleValueKind.Double);

    public string StringValue => Payload<string>(FerruleValueKind.String);

    public FerruleDecimal96 DecimalValue => Payload<FerruleDecimal96>(FerruleValueKind.Decimal);

    public bool Equals(FerruleValue other) =>
        Kind == other.Kind
        && Kind switch
        {
            FerruleValueKind.Null or FerruleValueKind.JsonNull or FerruleValueKind.XmlNil => true,
            FerruleValueKind.Bool => BooleanValue == other.BooleanValue,
            FerruleValueKind.Int64 => Int64Value == other.Int64Value,
            FerruleValueKind.Double => DoubleValue == other.DoubleValue,
            FerruleValueKind.String => string.Equals(
                StringValue,
                other.StringValue,
                StringComparison.Ordinal
            ),
            FerruleValueKind.Decimal => DecimalValue.Equals(other.DecimalValue),
            _ => false,
        };

    public override bool Equals(object? obj) => obj is FerruleValue other && Equals(other);

    public override int GetHashCode()
    {
        unchecked
        {
            var payloadHash = Kind switch
            {
                FerruleValueKind.Null or FerruleValueKind.JsonNull or FerruleValueKind.XmlNil => 0,
                FerruleValueKind.Bool => BooleanValue ? 1 : 0,
                FerruleValueKind.Int64 => Fold64(Int64Value),
                FerruleValueKind.Double => DoubleValue == 0.0
                    ? 0
                    : Fold64(BitConverter.DoubleToInt64Bits(DoubleValue)),
                FerruleValueKind.String => StableStringHash(StringValue),
                FerruleValueKind.Decimal => StableStringHash(DecimalValue.ToString()),
                _ => 0,
            };
            return ((int)Kind * 397) ^ payloadHash;
        }
    }

    public override string ToString() =>
        Kind switch
        {
            FerruleValueKind.Null => "null",
            FerruleValueKind.JsonNull => "null",
            FerruleValueKind.XmlNil => "xml:nil",
            FerruleValueKind.Bool => BooleanValue ? "true" : "false",
            FerruleValueKind.Int64 => Int64Value.ToString(CultureInfo.InvariantCulture),
            FerruleValueKind.Double => DoubleValue.ToString("R", CultureInfo.InvariantCulture),
            FerruleValueKind.String => StringValue,
            FerruleValueKind.Decimal => DecimalValue.ToString(),
            _ => string.Empty,
        };

    public static bool operator ==(FerruleValue left, FerruleValue right) => left.Equals(right);

    public static bool operator !=(FerruleValue left, FerruleValue right) => !left.Equals(right);

    private FerruleRuntimeException KindMismatch(FerruleValueKind expected) =>
        new(FerruleRuntimeError.ValueKindMismatch, $"Expected a {expected} value, found {Kind}.");

    private T Payload<T>(FerruleValueKind expected)
    {
        if (Kind != expected || _payload is not T payload)
        {
            throw KindMismatch(expected);
        }

        return payload;
    }

    private static int Fold64(long value) => unchecked((int)value ^ (int)(value >> 32));

    private static int StableStringHash(string value)
    {
        unchecked
        {
            var hash = 2166136261U;
            foreach (var character in value)
            {
                hash = (hash ^ character) * 16777619U;
            }

            return (int)hash;
        }
    }
}

/// <summary>Checks the UTF-16 strings accepted by the public C# value model.</summary>
internal static class FerruleUnicode
{
    internal static bool IsWellFormed(string value)
    {
        var firstSurrogate = value.AsSpan().IndexOfAnyInRange('\uD800', '\uDFFF');
        if (firstSurrogate < 0)
        {
            return true;
        }
        for (var index = firstSurrogate; index < value.Length; index++)
        {
            var character = value[index];
            if (char.IsHighSurrogate(character))
            {
                if (index + 1 >= value.Length || !char.IsLowSurrogate(value[index + 1]))
                {
                    return false;
                }
                index++;
            }
            else if (char.IsLowSurrogate(character))
            {
                return false;
            }
        }
        return true;
    }

    internal static void RequireWellFormed(string value, string parameterName)
    {
        if (!IsWellFormed(value))
        {
            throw new ArgumentException(
                "Text must contain valid Unicode scalar values.",
                parameterName
            );
        }
    }

    // Rust's Path::to_string_lossy replaces invalid OS-path text only when it
    // becomes a runtime string value. Preserve the original C# context path.
    internal static string ReplaceMalformed(string value)
    {
        if (IsWellFormed(value))
        {
            return value;
        }

        var result = new StringBuilder(value.Length);
        for (var index = 0; index < value.Length; index++)
        {
            var character = value[index];
            if (
                char.IsHighSurrogate(character)
                && index + 1 < value.Length
                && char.IsLowSurrogate(value[index + 1])
            )
            {
                result.Append(character);
                result.Append(value[++index]);
            }
            else if (char.IsSurrogate(character))
            {
                result.Append('\uFFFD');
            }
            else
            {
                result.Append(character);
            }
        }
        return result.ToString();
    }
}
