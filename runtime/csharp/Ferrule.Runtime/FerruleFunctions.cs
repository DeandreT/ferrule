namespace Ferrule.Runtime;

/// <summary>Scalar functions supported by generated mappings.</summary>
public static partial class FerruleFunctions
{
    public static FerruleValue Call(string function, IReadOnlyList<FerruleValue> arguments)
    {
        ArgumentNullException.ThrowIfNull(function);
        ArgumentNullException.ThrowIfNull(arguments);
        return function switch
        {
            // Generated from the portable scalar catalog (scalar_dispatch test).
            "and" => CallAnd(arguments),
            "or" => CallOr(arguments),
            "not" => CallNot(arguments),
            "exists" => CallExists(arguments),
            "is_empty" => CallIsEmpty(arguments),
            "starts_with" => CallStartsWith(arguments),
            "ends_with" => CallEndsWith(arguments),
            "contains" => CallContains(arguments),
            "matches" => CallMatches(arguments),
            "match_pattern" => CallMatchPattern(arguments),
            "replace" => CallReplace(arguments),
            "replace_literal" => CallReplaceLiteral(arguments),
            "concat" => CallConcat(arguments),
            "upper" => CallUpper(arguments),
            "lower" => CallLower(arguments),
            "normalize_space" => CallNormalizeSpace(arguments),
            "trim" => CallTrim(arguments),
            "left" => CallLeft(arguments),
            "right" => CallRight(arguments),
            "left_trim" => CallLeftTrim(arguments),
            "right_trim" => CallRightTrim(arguments),
            "length" => CallLength(arguments),
            "substring_before" => CallSubstringBefore(arguments),
            "substring_after" => CallSubstringAfter(arguments),
            "translate" => CallTranslate(arguments),
            "string" => CallString(arguments),
            "is_numeric" => CallIsNumeric(arguments),
            "to_number" => CallToNumber(arguments),
            "decimal_from_nullable_text" => CallDecimalFromNullableText(arguments),
            "boolean" => CallBoolean(arguments),
            "positive" => CallPositive(arguments),
            "floor" => CallFloor(arguments),
            "create_guid" => CallCreateGuid(arguments),
            "random" => CallRandom(arguments),
            "json_parse_field" => CallJsonParseField(arguments),
            "json_parse_object_exists" => CallJsonParseObjectExists(arguments),
            "json_parse_array_length" => CallJsonParseArrayLength(arguments),
            "json_parse_array_field" => CallJsonParseArrayField(arguments),
            "json_serialize_object" => CallJsonSerializeObject(arguments),
            "format_number" => CallFormatNumber(arguments),
            "substitute_missing" => CallSubstituteMissing(arguments),
            "substitute_missing_with_xml_nil" => CallSubstituteMissingWithXmlNil(arguments),
            "is_xml_nil" => CallIsXmlNil(arguments),
            "get_folder" => CallGetFolder(arguments),
            "remove_folder" => CallRemoveFolder(arguments),
            "get_fileext" => CallGetFileext(arguments),
            "resolve_filepath" => CallResolveFilepath(arguments),
            "substring" => CallSubstring(arguments),
            "sql_like" => CallSqlLike(arguments),
            "pad_string_left" => CallPadStringLeft(arguments),
            "pad_string_right" => CallPadStringRight(arguments),
            "format_guid_string" => CallFormatGuidString(arguments),
            "isbn10_to_isbn13" => CallIsbn10ToIsbn13(arguments),
            "round" => CallRound(arguments),
            "round_half_ceiling" => CallRoundHalfCeiling(arguments),
            "delay_passthrough" => CallDelayPassthrough(arguments),
            "date_from_datetime" => CallDateFromDatetime(arguments),
            "year_from_datetime" => CallYearFromDatetime(arguments),
            "month_from_datetime" => CallMonthFromDatetime(arguments),
            "day_from_datetime" => CallDayFromDatetime(arguments),
            "weekday" => CallWeekday(arguments),
            "hours_from_datetime" => CallHoursFromDatetime(arguments),
            "minutes_from_datetime" => CallMinutesFromDatetime(arguments),
            "time_from_datetime" => CallTimeFromDatetime(arguments),
            "datetime_from_date_and_time" => CallDatetimeFromDateAndTime(arguments),
            "datetime_from_parts" => CallDatetimeFromParts(arguments),
            "duration_from_parts" => CallDurationFromParts(arguments),
            "coerce_datetime" => CallCoerceDatetime(arguments),
            "coerce_float" => CallCoerceFloat(arguments),
            "parse_date" => CallParseDate(arguments),
            "parse_datetime" => CallParseDatetime(arguments),
            "parse_time" => CallParseTime(arguments),
            "format_date" => CallFormatDate(arguments),
            "format_datetime" => CallFormatDatetime(arguments),
            "format_time" => CallFormatTime(arguments),
            "datetime_add" => CallDatetimeAdd(arguments),
            "edifact_to_datetime" => CallEdifactToDatetime(arguments),
            "add" => CallAdd(arguments),
            "subtract" => CallSubtract(arguments),
            "multiply" => CallMultiply(arguments),
            "sqlite_multiply" => CallSqliteMultiply(arguments),
            "divide" => CallDivide(arguments),
            "equal" => CallEqual(arguments),
            "not_equal" => CallNotEqual(arguments),
            "less_than" => CallLessThan(arguments),
            "greater_than" => CallGreaterThan(arguments),
            "less_or_equal" => CallLessOrEqual(arguments),
            "greater_or_equal" => CallGreaterOrEqual(arguments),
            _ => throw new FerruleRuntimeException(
                FerruleRuntimeError.UnknownFunction,
                $"Unknown function '{function}'.",
                function: function
            ),
        };
    }

    public static FerruleValue CallDecimalFromNullableText(IReadOnlyList<FerruleValue> arguments) =>
        DecimalFromNullableText(RequireArguments(arguments));

    public static FerruleValue CallConcat(IReadOnlyList<FerruleValue> arguments) =>
        Concat(RequireArguments(arguments));

    public static FerruleValue CallUpper(IReadOnlyList<FerruleValue> arguments) =>
        UnaryString("upper", RequireArguments(arguments), FerruleUnicodeCasing.ToUpper);

    public static FerruleValue CallLower(IReadOnlyList<FerruleValue> arguments) =>
        UnaryString("lower", RequireArguments(arguments), FerruleUnicodeCasing.ToLower);

    public static FerruleValue CallNormalizeSpace(IReadOnlyList<FerruleValue> arguments) =>
        UnaryString("normalize_space", RequireArguments(arguments), NormalizeXmlSpace);

    public static FerruleValue CallTrim(IReadOnlyList<FerruleValue> arguments) =>
        UnaryString("trim", RequireArguments(arguments), TrimRustWhitespace);

    public static FerruleValue CallLeft(IReadOnlyList<FerruleValue> arguments) =>
        EdgeCharacters("left", RequireArguments(arguments), left: true);

    public static FerruleValue CallRight(IReadOnlyList<FerruleValue> arguments) =>
        EdgeCharacters("right", RequireArguments(arguments), left: false);

    public static FerruleValue CallLeftTrim(IReadOnlyList<FerruleValue> arguments) =>
        UnaryString("left_trim", RequireArguments(arguments), static value =>
            value[CountLeadingXmlWhitespace(value)..]
        );

    public static FerruleValue CallRightTrim(IReadOnlyList<FerruleValue> arguments) =>
        UnaryString("right_trim", RequireArguments(arguments), static value =>
            value[..^CountTrailingXmlWhitespace(value)]
        );

    public static FerruleValue CallLength(IReadOnlyList<FerruleValue> arguments) =>
        Length(RequireArguments(arguments));

    public static FerruleValue CallSqlLike(IReadOnlyList<FerruleValue> arguments) =>
        BinaryString("sql_like", RequireArguments(arguments), SqlLike);

    public static FerruleValue CallPadStringLeft(IReadOnlyList<FerruleValue> arguments) =>
        PadString("pad_string_left", RequireArguments(arguments), left: true);

    public static FerruleValue CallPadStringRight(IReadOnlyList<FerruleValue> arguments) =>
        PadString("pad_string_right", RequireArguments(arguments), left: false);

    public static FerruleValue CallFormatGuidString(IReadOnlyList<FerruleValue> arguments) =>
        FormatGuidString(RequireArguments(arguments));

    public static FerruleValue CallSubstring(IReadOnlyList<FerruleValue> arguments) =>
        Substring(RequireArguments(arguments));

    public static FerruleValue CallSubstringBefore(IReadOnlyList<FerruleValue> arguments) =>
        SplitString("substring_before", RequireArguments(arguments), before: true);

    public static FerruleValue CallSubstringAfter(IReadOnlyList<FerruleValue> arguments) =>
        SplitString("substring_after", RequireArguments(arguments), before: false);

    public static FerruleValue CallTranslate(IReadOnlyList<FerruleValue> arguments) =>
        Translate(RequireArguments(arguments));

    public static FerruleValue CallString(IReadOnlyList<FerruleValue> arguments) =>
        StringValue(RequireArguments(arguments));

    public static FerruleValue CallIsNumeric(IReadOnlyList<FerruleValue> arguments) =>
        IsNumeric(RequireArguments(arguments));

    public static FerruleValue CallToNumber(IReadOnlyList<FerruleValue> arguments) =>
        ToNumber(RequireArguments(arguments));

    public static FerruleValue CallBoolean(IReadOnlyList<FerruleValue> arguments) =>
        EffectiveBoolean(RequireArguments(arguments));

    public static FerruleValue CallPositive(IReadOnlyList<FerruleValue> arguments) =>
        Positive(RequireArguments(arguments));

    public static FerruleValue CallFloor(IReadOnlyList<FerruleValue> arguments) =>
        Floor(RequireArguments(arguments));

    public static FerruleValue CallCreateGuid(IReadOnlyList<FerruleValue> arguments) =>
        CreateGuid(RequireArguments(arguments));

    public static FerruleValue CallRandom(IReadOnlyList<FerruleValue> arguments) =>
        RandomNumber(RequireArguments(arguments));

    public static FerruleValue CallJsonParseField(IReadOnlyList<FerruleValue> arguments) =>
        JsonParseField(RequireArguments(arguments));

    public static FerruleValue CallJsonParseObjectExists(IReadOnlyList<FerruleValue> arguments) =>
        JsonParseObjectExists(RequireArguments(arguments));

    public static FerruleValue CallJsonParseArrayLength(IReadOnlyList<FerruleValue> arguments) =>
        JsonParseArrayLength(RequireArguments(arguments));

    public static FerruleValue CallJsonParseArrayField(IReadOnlyList<FerruleValue> arguments) =>
        JsonParseArrayField(RequireArguments(arguments));

    public static FerruleValue CallJsonSerializeObject(IReadOnlyList<FerruleValue> arguments) =>
        JsonSerializeObject(RequireArguments(arguments));

    public static FerruleValue CallFormatNumber(IReadOnlyList<FerruleValue> arguments) =>
        FormatNumber(RequireArguments(arguments));

    public static FerruleValue CallRound(IReadOnlyList<FerruleValue> arguments) =>
        Round(RequireArguments(arguments));

    public static FerruleValue CallRoundHalfCeiling(IReadOnlyList<FerruleValue> arguments) =>
        RoundHalfCeiling(RequireArguments(arguments));

    public static FerruleValue CallDelayPassthrough(IReadOnlyList<FerruleValue> arguments) =>
        DelayPassthrough(RequireArguments(arguments));

    public static FerruleValue CallDateFromDatetime(IReadOnlyList<FerruleValue> arguments) =>
        UnaryString("date_from_datetime", RequireArguments(arguments), DateFromDateTime);

    public static FerruleValue CallYearFromDatetime(IReadOnlyList<FerruleValue> arguments) =>
        YearFromDateTime(RequireArguments(arguments));

    public static FerruleValue CallMonthFromDatetime(IReadOnlyList<FerruleValue> arguments) =>
        MonthFromDateTime(RequireArguments(arguments));

    public static FerruleValue CallDayFromDatetime(IReadOnlyList<FerruleValue> arguments) =>
        DayFromDateTime(RequireArguments(arguments));

    public static FerruleValue CallWeekday(IReadOnlyList<FerruleValue> arguments) =>
        Weekday(RequireArguments(arguments));

    public static FerruleValue CallHoursFromDatetime(IReadOnlyList<FerruleValue> arguments) =>
        HoursFromDateTime(RequireArguments(arguments));

    public static FerruleValue CallMinutesFromDatetime(IReadOnlyList<FerruleValue> arguments) =>
        MinutesFromDateTime(RequireArguments(arguments));

    public static FerruleValue CallTimeFromDatetime(IReadOnlyList<FerruleValue> arguments) =>
        TimeFromDateTime(RequireArguments(arguments));

    public static FerruleValue CallDatetimeFromDateAndTime(IReadOnlyList<FerruleValue> arguments) =>
        DateTimeFromDateAndTime(RequireArguments(arguments));

    public static FerruleValue CallDatetimeFromParts(IReadOnlyList<FerruleValue> arguments) =>
        DateTimeFromParts(RequireArguments(arguments));

    public static FerruleValue CallDurationFromParts(IReadOnlyList<FerruleValue> arguments) =>
        DurationFromParts(RequireArguments(arguments));

    public static FerruleValue CallCoerceDatetime(IReadOnlyList<FerruleValue> arguments) =>
        CoerceDateTime(RequireArguments(arguments));

    public static FerruleValue CallCoerceFloat(IReadOnlyList<FerruleValue> arguments) =>
        CoerceFloat(RequireArguments(arguments));

    public static FerruleValue CallParseDate(IReadOnlyList<FerruleValue> arguments) =>
        ParseDate(RequireArguments(arguments));

    public static FerruleValue CallParseDatetime(IReadOnlyList<FerruleValue> arguments) =>
        ParseDateTime(RequireArguments(arguments));

    public static FerruleValue CallParseTime(IReadOnlyList<FerruleValue> arguments) =>
        ParseTime(RequireArguments(arguments));

    public static FerruleValue CallFormatDate(IReadOnlyList<FerruleValue> arguments) =>
        FormatDate(RequireArguments(arguments));

    public static FerruleValue CallFormatDatetime(IReadOnlyList<FerruleValue> arguments) =>
        FormatDateTime(RequireArguments(arguments));

    public static FerruleValue CallFormatTime(IReadOnlyList<FerruleValue> arguments) =>
        FormatTime(RequireArguments(arguments));

    public static FerruleValue CallDatetimeAdd(IReadOnlyList<FerruleValue> arguments) =>
        DateTimeAdd(RequireArguments(arguments));

    public static FerruleValue CallEdifactToDatetime(IReadOnlyList<FerruleValue> arguments) =>
        EdifactToDateTime(RequireArguments(arguments));

    public static FerruleValue CallSubstituteMissing(IReadOnlyList<FerruleValue> arguments) =>
        SubstituteMissing(RequireArguments(arguments));

    public static FerruleValue CallSubstituteMissingWithXmlNil(
        IReadOnlyList<FerruleValue> arguments
    ) => SubstituteMissingWithXmlNil(RequireArguments(arguments));

    public static FerruleValue CallIsXmlNil(IReadOnlyList<FerruleValue> arguments) =>
        IsXmlNil(RequireArguments(arguments));

    public static FerruleValue CallGetFolder(IReadOnlyList<FerruleValue> arguments) =>
        UnaryString("get_folder", RequireArguments(arguments), GetFolder);

    public static FerruleValue CallRemoveFolder(IReadOnlyList<FerruleValue> arguments) =>
        UnaryString("remove_folder", RequireArguments(arguments), RemoveFolder);

    public static FerruleValue CallGetFileext(IReadOnlyList<FerruleValue> arguments) =>
        UnaryString("get_fileext", RequireArguments(arguments), GetFileExtension);

    public static FerruleValue CallResolveFilepath(IReadOnlyList<FerruleValue> arguments) =>
        ResolveFilePath(RequireArguments(arguments));

    public static FerruleValue CallIsbn10ToIsbn13(IReadOnlyList<FerruleValue> arguments) =>
        Isbn10ToIsbn13(RequireArguments(arguments));

    public static FerruleValue CallAnd(IReadOnlyList<FerruleValue> arguments) =>
        ReduceBooleans("and", RequireArguments(arguments), true, (left, right) => left && right);

    public static FerruleValue CallOr(IReadOnlyList<FerruleValue> arguments) =>
        ReduceBooleans("or", RequireArguments(arguments), false, (left, right) => left || right);

    public static FerruleValue CallNot(IReadOnlyList<FerruleValue> arguments) =>
        UnaryBoolean("not", RequireArguments(arguments), value => !value);

    public static FerruleValue CallExists(IReadOnlyList<FerruleValue> arguments) =>
        Exists(RequireArguments(arguments));

    public static FerruleValue CallIsEmpty(IReadOnlyList<FerruleValue> arguments) =>
        IsEmpty(RequireArguments(arguments));

    public static FerruleValue CallStartsWith(IReadOnlyList<FerruleValue> arguments) =>
        BinaryScalarString("starts_with", RequireArguments(arguments), static (left, right) =>
            left.StartsWith(right, StringComparison.Ordinal)
        );

    public static FerruleValue CallEndsWith(IReadOnlyList<FerruleValue> arguments) =>
        BinaryScalarString("ends_with", RequireArguments(arguments), static (left, right) =>
            left.EndsWith(right, StringComparison.Ordinal)
        );

    public static FerruleValue CallContains(IReadOnlyList<FerruleValue> arguments) =>
        BinaryScalarString("contains", RequireArguments(arguments), static (left, right) =>
            left.Contains(right, StringComparison.Ordinal)
        );

    public static FerruleValue CallMatches(IReadOnlyList<FerruleValue> arguments) =>
        Matches(RequireArguments(arguments));

    public static FerruleValue CallMatchPattern(IReadOnlyList<FerruleValue> arguments) =>
        MatchPattern(RequireArguments(arguments));

    public static FerruleValue CallReplace(IReadOnlyList<FerruleValue> arguments) =>
        Replace(RequireArguments(arguments));

    public static FerruleValue CallReplaceLiteral(IReadOnlyList<FerruleValue> arguments) =>
        ReplaceLiteral(RequireArguments(arguments));

    public static FerruleValue CallAdd(IReadOnlyList<FerruleValue> arguments) =>
        Numeric("add", RequireArguments(arguments), NumericOperation.Add);

    public static FerruleValue CallSubtract(IReadOnlyList<FerruleValue> arguments) =>
        Numeric("subtract", RequireArguments(arguments), NumericOperation.Subtract);

    public static FerruleValue CallMultiply(IReadOnlyList<FerruleValue> arguments) =>
        Numeric("multiply", RequireArguments(arguments), NumericOperation.Multiply);

    public static FerruleValue CallSqliteMultiply(IReadOnlyList<FerruleValue> arguments) =>
        SqliteMultiply(RequireArguments(arguments));

    public static FerruleValue CallDivide(IReadOnlyList<FerruleValue> arguments) =>
        Divide(RequireArguments(arguments));

    public static FerruleValue CallEqual(IReadOnlyList<FerruleValue> arguments) =>
        Comparison("equal", RequireArguments(arguments), ordering => ordering == 0);

    public static FerruleValue CallNotEqual(IReadOnlyList<FerruleValue> arguments) =>
        Comparison("not_equal", RequireArguments(arguments), ordering => ordering != 0);

    public static FerruleValue CallLessThan(IReadOnlyList<FerruleValue> arguments) =>
        Comparison("less_than", RequireArguments(arguments), ordering => ordering < 0);

    public static FerruleValue CallGreaterThan(IReadOnlyList<FerruleValue> arguments) =>
        Comparison("greater_than", RequireArguments(arguments), ordering => ordering > 0);

    public static FerruleValue CallLessOrEqual(IReadOnlyList<FerruleValue> arguments) =>
        Comparison("less_or_equal", RequireArguments(arguments), ordering => ordering <= 0);

    public static FerruleValue CallGreaterOrEqual(IReadOnlyList<FerruleValue> arguments) =>
        Comparison("greater_or_equal", RequireArguments(arguments), ordering => ordering >= 0);

    private static IReadOnlyList<FerruleValue> RequireArguments(
        IReadOnlyList<FerruleValue> arguments
    )
    {
        ArgumentNullException.ThrowIfNull(arguments);
        return arguments;
    }

    private static FerruleValue CreateGuid(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("create_guid", arguments, 0);
        return FerruleValue.FromString(Guid.NewGuid().ToString("N"));
    }

    private static FerruleValue RandomNumber(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("random", arguments, 0);
        return FerruleValue.FromDouble(Random.Shared.NextDouble());
    }

    public static bool RequireBoolean(FerruleValue value, uint conditionNode)
    {
        if (value.Kind != FerruleValueKind.Bool)
        {
            throw new FerruleRuntimeException(
                FerruleRuntimeError.NotABool,
                $"Graph node {conditionNode} expected a bool, found {TypeName(value)}.",
                node: conditionNode,
                foundKind: value.Kind
            );
        }

        return value.BooleanValue;
    }

    private static FerruleValue Exists(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("exists", arguments, 1);
        return FerruleValue.FromBoolean(
            arguments[0].Kind is not (FerruleValueKind.Null or FerruleValueKind.JsonNull)
        );
    }

    private static FerruleValue IsEmpty(IReadOnlyList<FerruleValue> arguments)
    {
        RequireArity("is_empty", arguments, 1);
        return FerruleValue.FromBoolean(ScalarText(arguments[0]).Length == 0);
    }

    private static FerruleValue UnaryBoolean(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        Func<bool, bool> operation
    )
    {
        RequireArity(function, arguments, 1);
        return FerruleValue.FromBoolean(operation(RequireBooleanArgument(arguments[0], function)));
    }

    private static FerruleValue ReduceBooleans(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        bool identity,
        Func<bool, bool, bool> operation
    )
    {
        if (arguments.Count < 2)
        {
            RequireArity(function, arguments, 2);
        }

        // Generated callers evaluate arguments eagerly. Validate the complete
        // list in order before reducing, including operands after a decisive value.
        foreach (var argument in arguments)
        {
            RequireBooleanArgument(argument, function);
        }

        var result = identity;
        foreach (var argument in arguments)
        {
            result = operation(result, argument.BooleanValue);
        }
        return FerruleValue.FromBoolean(result);
    }

    private static FerruleValue BinaryString(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        Func<string, string, bool> operation
    )
    {
        RequireArity(function, arguments, 2);
        var left = RequireString(arguments[0], function);
        var right = RequireString(arguments[1], function);
        return FerruleValue.FromBoolean(operation(left, right));
    }

    private static FerruleValue BinaryScalarString(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        Func<string, string, bool> operation
    )
    {
        RequireArity(function, arguments, 2);
        var left = ScalarText(arguments[0]);
        var right = ScalarText(arguments[1]);
        return FerruleValue.FromBoolean(operation(left, right));
    }

    private static bool RequireBooleanArgument(FerruleValue value, string function)
    {
        if (value.Kind != FerruleValueKind.Bool)
        {
            throw Type(function, value);
        }
        return value.BooleanValue;
    }

    private static string RequireString(FerruleValue value, string function)
    {
        if (value.Kind != FerruleValueKind.String)
        {
            throw Type(function, value);
        }
        return value.StringValue;
    }

    private static void RequireArity(
        string function,
        IReadOnlyList<FerruleValue> arguments,
        int expected
    )
    {
        if (arguments.Count != expected)
        {
            throw Arity(function, expected, arguments.Count);
        }
    }

    private static FerruleRuntimeException Arity(string function, int expected, int actual) =>
        new(
            FerruleRuntimeError.FunctionArity,
            $"`{function}` expected {expected} argument(s), got {actual}.",
            function: function,
            expectedArity: expected,
            actualArity: actual
        );

    private static FerruleRuntimeException Type(string function, FerruleValue value) =>
        new(
            FerruleRuntimeError.FunctionType,
            $"`{function}` cannot accept a {TypeName(value)} argument.",
            function: function,
            foundKind: value.Kind
        );

    private static FerruleRuntimeException InvalidArgument(string function, string detail) =>
        new(
            FerruleRuntimeError.FunctionInvalidArgument,
            $"`{function}` {detail}.",
            function: function,
            detail: detail
        );

    private static string TypeName(FerruleValue value) =>
        value.Kind switch
        {
            FerruleValueKind.Null => "null",
            FerruleValueKind.JsonNull => "json null",
            FerruleValueKind.XmlNil => "xml nil",
            FerruleValueKind.Bool => "bool",
            FerruleValueKind.Int64 => "int",
            FerruleValueKind.Double => "float",
            FerruleValueKind.String => "string",
            FerruleValueKind.Decimal => "decimal",
            _ => "unknown",
        };
}
