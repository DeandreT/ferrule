/// Stable functional area used to group built-ins in authoring surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BuiltinCategory {
    Boolean,
    String,
    Numeric,
    DateTime,
    Path,
    Json,
    FlexText,
    Generator,
    Conversion,
    Validation,
    Internal,
}

/// Scalar value domain accepted or returned by a built-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScalarDomain {
    Any,
    Decimal,
    String,
    Boolean,
    Numeric,
    Integer,
    Date,
    Time,
    DateTime,
    Duration,
    Path,
    JsonText,
    FlexText,
    XmlNil,
}

/// One named scalar input in a built-in signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BuiltinParameter {
    pub name: &'static str,
    pub domain: ScalarDomain,
}

/// Invariant-preserving accepted argument counts for a built-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BuiltinArity(BuiltinArityKind);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum BuiltinArityKind {
    Fixed(usize),
    Range {
        minimum: usize,
        maximum: usize,
    },
    /// `step` supports repeated argument groups such as JSON path/type/value
    /// triples. Ordinary variadics use a step of one.
    Variadic {
        minimum: usize,
        step: usize,
    },
}

impl BuiltinArity {
    pub const fn fixed(count: usize) -> Self {
        Self(BuiltinArityKind::Fixed(count))
    }

    pub const fn range(minimum: usize, maximum: usize) -> Self {
        assert!(minimum <= maximum, "arity range minimum exceeds maximum");
        Self(BuiltinArityKind::Range { minimum, maximum })
    }

    pub const fn variadic(minimum: usize, step: usize) -> Self {
        assert!(step > 0, "variadic arity step must be positive");
        Self(BuiltinArityKind::Variadic { minimum, step })
    }

    pub const fn minimum(self) -> usize {
        match self.0 {
            BuiltinArityKind::Fixed(count) => count,
            BuiltinArityKind::Range { minimum, .. }
            | BuiltinArityKind::Variadic { minimum, .. } => minimum,
        }
    }

    pub const fn maximum(self) -> Option<usize> {
        match self.0 {
            BuiltinArityKind::Fixed(count) => Some(count),
            BuiltinArityKind::Range { maximum, .. } => Some(maximum),
            BuiltinArityKind::Variadic { .. } => None,
        }
    }

    pub const fn step(self) -> Option<usize> {
        match self.0 {
            BuiltinArityKind::Variadic { step, .. } => Some(step),
            BuiltinArityKind::Fixed(_) | BuiltinArityKind::Range { .. } => None,
        }
    }

    pub const fn is_fixed(self) -> bool {
        matches!(self.0, BuiltinArityKind::Fixed(_))
    }

    pub const fn is_range(self) -> bool {
        matches!(self.0, BuiltinArityKind::Range { .. })
    }

    pub const fn is_variadic(self) -> bool {
        matches!(self.0, BuiltinArityKind::Variadic { .. })
    }

    pub const fn accepts(self, count: usize) -> bool {
        match self.0 {
            BuiltinArityKind::Fixed(expected) => count == expected,
            BuiltinArityKind::Range { minimum, maximum } => count >= minimum && count <= maximum,
            BuiltinArityKind::Variadic { minimum, step } => {
                count >= minimum && (count - minimum).is_multiple_of(step)
            }
        }
    }
}

/// Whether a built-in belongs in ordinary mapping authoring surfaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuiltinExposure {
    Authoring,
    Internal,
}

/// MFD spellings for name lookup. Component kind, library and argument-dependent
/// semantics are checked by the importer and exporter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MfdFunctionName {
    pub export_name: &'static str,
    pub library: &'static str,
    /// Only these spellings import by name alone, even if the export name differs.
    pub import_aliases: &'static [&'static str],
}

/// Authoritative metadata and dispatch identity for one scalar built-in.
#[derive(Debug, Clone, Copy)]
pub struct BuiltinDefinition {
    pub native_name: &'static str,
    pub display_name: &'static str,
    pub category: BuiltinCategory,
    pub parameters: &'static [BuiltinParameter],
    pub arity: BuiltinArity,
    pub return_domain: ScalarDomain,
    pub pure: bool,
    pub deterministic: bool,
    pub documentation: &'static str,
    pub exposure: BuiltinExposure,
    /// Name-only interchange metadata, independent of authoring and portable lowering.
    pub mfd: Option<MfdFunctionName>,
    pub(crate) id: BuiltinId,
}

impl BuiltinDefinition {
    pub const fn accepts_arity(self, count: usize) -> bool {
        self.arity.accepts(count)
    }
}

// Most interchange names are symmetric. An explicit alias list replaces the
// default; an empty list means the component cannot be imported by name alone.
macro_rules! mfd_name {
    ($library:literal, $name:literal) => {
        mfd_name!($library, $name, [$name])
    };
    ($library:literal, $name:literal, [$($alias:literal),*]) => {
        Some(MfdFunctionName {
            export_name: $name,
            library: $library,
            import_aliases: &[$($alias),*],
        })
    };
}

// The enum and array are emitted in the same (authoring) order, so a dispatch
// identity always indexes its own signature, including in catalog-only builds.
macro_rules! define_builtins {
    (portable [$($portable:ident),+ $(,)?];
     specialized [$($specialized:ident),* $(,)?];
     $($id:ident(
        $native:literal, $mfd:expr, $display:literal, $category:ident, $parameters:expr,
        $arity:expr, $returns:ident, $pure:literal, $deterministic:literal,
        $exposure:ident, $documentation:literal
    )),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub(crate) enum BuiltinId { $($id),+ }

        impl BuiltinId {
            pub(crate) const fn definition(self) -> &'static BuiltinDefinition {
                &BUILTINS[self as usize]
            }
        }

        static BUILTINS: &[BuiltinDefinition] = &[$(BuiltinDefinition {
            id: BuiltinId::$id,
            native_name: $native,
            mfd: $mfd,
            display_name: $display,
            category: BuiltinCategory::$category,
            parameters: $parameters,
            arity: $arity,
            return_domain: ScalarDomain::$returns,
            pure: $pure,
            deterministic: $deterministic,
            exposure: BuiltinExposure::$exposure,
            documentation: $documentation,
        }),+];

        pub fn find(name: &str) -> Option<&'static BuiltinDefinition> {
            let id = match name {
                $($native => BuiltinId::$id,)+
                _ => return None,
            };
            Some(id.definition())
        }

        /// Scalar calls that every code-generation backend must implement.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum ScalarFunction { $($portable),+ }

        impl ScalarFunction {
            pub const ALL: &'static [Self] = &[$(Self::$portable),+];

            /// Statically bound member on the C# scalar runtime.
            pub const fn csharp_method(self) -> &'static str {
                match self { $(Self::$portable => concat!("Call", stringify!($portable))),+ }
            }

            pub const fn as_str(self) -> &'static str {
                let id = match self { $(Self::$portable => BuiltinId::$portable),+ };
                id.definition().native_name
            }

            pub fn from_name(name: &str) -> Option<Self> {
                match find(name)?.id {
                    $(BuiltinId::$portable => Some(Self::$portable),)+
                    $(BuiltinId::$specialized => None,)*
                }
            }
        }
    };
}

impl ScalarFunction {
    /// Main-graph calls with a source node can share the invocation's parsed JSON.
    pub const fn uses_json_projection(self) -> bool {
        matches!(
            self,
            Self::JsonParseArrayLength
                | Self::JsonParseArrayField
                | Self::JsonParseField
                | Self::JsonParseObjectExists
        )
    }
}

const fn parameter(name: &'static str, domain: ScalarDomain) -> BuiltinParameter {
    BuiltinParameter { name, domain }
}

use ScalarDomain::*;

define_builtins! {
    // ScalarFunction::ALL and Ord use this public order. The definition rows
    // below keep the independent editor display order. An exhaustive match
    // above requires each new ID to choose ordinary or specialized lowering.
    portable [
        And, Or, Not, Exists, IsEmpty, StartsWith, EndsWith, Contains, Matches, MatchPattern,
        Replace, ReplaceLiteral, Concat, Upper, Lower, NormalizeSpace, Trim, Left, Right, LeftTrim,
        RightTrim, Length, SubstringBefore, SubstringAfter, Translate, String, IsNumeric,
        ToNumber, DecimalFromNullableText, Boolean, Positive, Floor, CreateGuid, Random,
        JsonParseField, JsonParseObjectExists, JsonParseArrayLength, JsonParseArrayField,
        JsonSerializeObject, FormatNumber, SubstituteMissing, SubstituteMissingWithXmlNil,
        IsXmlNil, GetFolder, RemoveFolder, GetFileext, ResolveFilepath, Substring, SqlLike,
        PadStringLeft, PadStringRight, FormatGuidString, Isbn10ToIsbn13, Round,
        RoundHalfCeiling, DelayPassthrough, DateFromDatetime, YearFromDatetime,
        MonthFromDatetime, DayFromDatetime, Weekday, HoursFromDatetime, MinutesFromDatetime,
        TimeFromDatetime, DatetimeFromDateAndTime, DatetimeFromParts, DurationFromParts,
        CoerceDatetime, CoerceFloat, ParseDate, ParseDatetime, ParseTime, FormatDate,
        FormatDatetime, FormatTime, DatetimeAdd, EdifactToDatetime, Add, Subtract, Multiply,
        SqliteMultiply, Divide, Equal, NotEqual, LessThan, GreaterThan, LessOrEqual, GreaterOrEqual,
    ];
    // The FlexText parser needs its layout and lowers to a dedicated expression.
    specialized [FlextextParseField];

    Concat(
        "concat",
        mfd_name!("core", "concat"),
        "Concat",
        String,
        &[parameter("value", Any)],
        BuiltinArity::variadic(0, 1),
        String,
        true,
        true,
        Authoring,
        "Concatenates scalar lexical values."
    ),
    Upper(
        "upper",
        mfd_name!("lang", "uppercase", ["upper-case", "uppercase"]),
        "Uppercase",
        String,
        &[parameter("value", String)],
        BuiltinArity::fixed(1),
        String,
        true,
        true,
        Authoring,
        "Converts text to uppercase."
    ),
    Lower(
        "lower",
        mfd_name!("lang", "lowercase", ["lower-case", "lowercase"]),
        "Lowercase",
        String,
        &[parameter("value", String)],
        BuiltinArity::fixed(1),
        String,
        true,
        true,
        Authoring,
        "Converts text to lowercase."
    ),
    NormalizeSpace(
        "normalize_space",
        mfd_name!("core", "normalize-space"),
        "Normalize Space",
        String,
        &[parameter("value", String)],
        BuiltinArity::fixed(1),
        String,
        true,
        true,
        Authoring,
        "Collapses XML whitespace runs."
    ),
    IsEmpty(
        "is_empty",
        mfd_name!("lang", "empty"),
        "Is Empty",
        String,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        Boolean,
        true,
        true,
        Authoring,
        "Tests whether lexical text is empty."
    ),
    Trim(
        "trim",
        mfd_name!("core", "trim"),
        "Trim",
        String,
        &[parameter("value", String)],
        BuiltinArity::fixed(1),
        String,
        true,
        true,
        Authoring,
        "Removes surrounding whitespace."
    ),
    Left(
        "left",
        mfd_name!("lang", "left"),
        "Left",
        String,
        &[parameter("value", String), parameter("count", Numeric)],
        BuiltinArity::fixed(2),
        String,
        true,
        true,
        Authoring,
        "Returns leading Unicode characters."
    ),
    Right(
        "right",
        mfd_name!("lang", "right"),
        "Right",
        String,
        &[parameter("value", String), parameter("count", Numeric)],
        BuiltinArity::fixed(2),
        String,
        true,
        true,
        Authoring,
        "Returns trailing Unicode characters."
    ),
    LeftTrim(
        "left_trim",
        mfd_name!("lang", "left-trim"),
        "Trim Left",
        String,
        &[parameter("value", String)],
        BuiltinArity::fixed(1),
        String,
        true,
        true,
        Authoring,
        "Removes leading XML whitespace."
    ),
    RightTrim(
        "right_trim",
        mfd_name!("lang", "right-trim"),
        "Trim Right",
        String,
        &[parameter("value", String)],
        BuiltinArity::fixed(1),
        String,
        true,
        true,
        Authoring,
        "Removes trailing XML whitespace."
    ),
    Length(
        "length",
        mfd_name!("core", "string-length"),
        "Length",
        String,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        Integer,
        true,
        true,
        Authoring,
        "Counts Unicode characters."
    ),
    StartsWith(
        "starts_with",
        mfd_name!("core", "starts-with"),
        "Starts With",
        String,
        &[parameter("value", Any), parameter("prefix", Any)],
        BuiltinArity::fixed(2),
        Boolean,
        true,
        true,
        Authoring,
        "Tests a lexical prefix."
    ),
    EndsWith(
        "ends_with",
        mfd_name!("core", "ends-with"),
        "Ends With",
        String,
        &[parameter("value", Any), parameter("suffix", Any)],
        BuiltinArity::fixed(2),
        Boolean,
        true,
        true,
        Authoring,
        "Tests a lexical suffix."
    ),
    Contains(
        "contains",
        mfd_name!("core", "contains"),
        "Contains",
        String,
        &[parameter("value", Any), parameter("needle", Any)],
        BuiltinArity::fixed(2),
        Boolean,
        true,
        true,
        Authoring,
        "Tests for a lexical substring."
    ),
    Matches(
        "matches",
        mfd_name!("core", "matches"),
        "Regex Matches",
        String,
        &[
            parameter("value", Any),
            parameter("pattern", Any),
            parameter("flags", Any)
        ],
        BuiltinArity::range(2, 3),
        Boolean,
        true,
        true,
        Authoring,
        "Tests a bounded regular expression."
    ),
    MatchPattern(
        "match_pattern",
        mfd_name!("lang", "match-pattern"),
        "Match Pattern",
        String,
        &[parameter("value", Any), parameter("pattern", Any)],
        BuiltinArity::fixed(2),
        Boolean,
        true,
        true,
        Authoring,
        "Tests whether a bounded regular expression matches the whole lexical text."
    ),
    Replace(
        "replace",
        mfd_name!("core", "replace"),
        "Regex Replace",
        String,
        &[
            parameter("value", Any),
            parameter("pattern", Any),
            parameter("replacement", Any),
            parameter("flags", Any)
        ],
        BuiltinArity::range(3, 4),
        String,
        true,
        true,
        Authoring,
        "Performs bounded regular-expression replacement."
    ),
    ReplaceLiteral(
        "replace_literal",
        mfd_name!("lang", "replace", []),
        "Replace Text",
        String,
        &[
            parameter("value", Any),
            parameter("search", Any),
            parameter("replacement", Any)
        ],
        BuiltinArity::fixed(3),
        String,
        true,
        true,
        Authoring,
        "Replaces each occurrence of non-empty search text with the replacement text, without pattern or escape syntax."
    ),
    SqlLike(
        "sql_like",
        mfd_name!("ferrule", "sql_like", []),
        "SQL Like",
        String,
        &[parameter("value", String), parameter("pattern", String)],
        BuiltinArity::fixed(2),
        Boolean,
        true,
        true,
        Authoring,
        "Matches bounded SQLite-style LIKE wildcards with ASCII case folding and NUL termination."
    ),
    PadStringLeft(
        "pad_string_left",
        mfd_name!("lang", "pad-string-left"),
        "Pad Left",
        String,
        &[
            parameter("value", Any),
            parameter("length", Numeric),
            parameter("padding", Any)
        ],
        BuiltinArity::fixed(3),
        String,
        true,
        true,
        Authoring,
        "Left-pads text to a bounded length."
    ),
    PadStringRight(
        "pad_string_right",
        mfd_name!("lang", "pad-string-right"),
        "Pad Right",
        String,
        &[
            parameter("value", Any),
            parameter("length", Numeric),
            parameter("padding", Any)
        ],
        BuiltinArity::fixed(3),
        String,
        true,
        true,
        Authoring,
        "Right-pads text to a bounded length."
    ),
    FormatGuidString(
        "format_guid_string",
        mfd_name!("lang", "format-guid-string"),
        "Format GUID",
        String,
        &[parameter("unformatted_guid", String)],
        BuiltinArity::fixed(1),
        String,
        true,
        true,
        Authoring,
        "Formats exactly 32 ASCII hexadecimal characters as a case-preserving GUID."
    ),
    Add(
        "add",
        mfd_name!("core", "add"),
        "Add",
        Numeric,
        &[parameter("left", Numeric), parameter("right", Numeric)],
        BuiltinArity::variadic(2, 1),
        Numeric,
        true,
        true,
        Authoring,
        "Adds two or more numeric values."
    ),
    Subtract(
        "subtract",
        mfd_name!("core", "subtract"),
        "Subtract",
        Numeric,
        &[parameter("left", Numeric), parameter("right", Numeric)],
        BuiltinArity::variadic(2, 1),
        Numeric,
        true,
        true,
        Authoring,
        "Subtracts each following numeric value from the first."
    ),
    Multiply(
        "multiply",
        mfd_name!("core", "multiply"),
        "Multiply",
        Numeric,
        &[parameter("left", Numeric), parameter("right", Numeric)],
        BuiltinArity::variadic(2, 1),
        Numeric,
        true,
        true,
        Authoring,
        "Multiplies two or more numeric values."
    ),
    Divide(
        "divide",
        mfd_name!("core", "divide"),
        "Divide",
        Numeric,
        &[parameter("left", Numeric), parameter("right", Numeric)],
        BuiltinArity::fixed(2),
        Numeric,
        true,
        true,
        Authoring,
        "Divides two numeric values."
    ),
    Equal(
        "equal",
        mfd_name!("core", "equal"),
        "Equal",
        Boolean,
        &[parameter("left", Any), parameter("right", Any)],
        BuiltinArity::fixed(2),
        Boolean,
        true,
        true,
        Authoring,
        "Tests scalar equality."
    ),
    NotEqual(
        "not_equal",
        mfd_name!("core", "not-equal"),
        "Not Equal",
        Boolean,
        &[parameter("left", Any), parameter("right", Any)],
        BuiltinArity::fixed(2),
        Boolean,
        true,
        true,
        Authoring,
        "Tests scalar inequality."
    ),
    LessThan(
        "less_than",
        mfd_name!("core", "less"),
        "Less Than",
        Boolean,
        &[parameter("left", Any), parameter("right", Any)],
        BuiltinArity::fixed(2),
        Boolean,
        true,
        true,
        Authoring,
        "Tests scalar ordering."
    ),
    GreaterThan(
        "greater_than",
        mfd_name!("core", "greater"),
        "Greater Than",
        Boolean,
        &[parameter("left", Any), parameter("right", Any)],
        BuiltinArity::fixed(2),
        Boolean,
        true,
        true,
        Authoring,
        "Tests scalar ordering."
    ),
    LessOrEqual(
        "less_or_equal",
        mfd_name!("core", "equal-or-less", ["less-equal", "less-or-equal", "equal-or-less"]),
        "Less or Equal",
        Boolean,
        &[parameter("left", Any), parameter("right", Any)],
        BuiltinArity::fixed(2),
        Boolean,
        true,
        true,
        Authoring,
        "Tests scalar ordering."
    ),
    GreaterOrEqual(
        "greater_or_equal",
        mfd_name!("core", "equal-or-greater", ["greater-equal", "greater-or-equal", "equal-or-greater"]),
        "Greater or Equal",
        Boolean,
        &[parameter("left", Any), parameter("right", Any)],
        BuiltinArity::fixed(2),
        Boolean,
        true,
        true,
        Authoring,
        "Tests scalar ordering."
    ),
    And(
        "and",
        mfd_name!("core", "logical-and"),
        "And",
        Boolean,
        &[parameter("left", Boolean), parameter("right", Boolean)],
        BuiltinArity::variadic(2, 1),
        Boolean,
        true,
        true,
        Authoring,
        "Computes conjunction of two or more Boolean values."
    ),
    Or(
        "or",
        mfd_name!("core", "logical-or"),
        "Or",
        Boolean,
        &[parameter("left", Boolean), parameter("right", Boolean)],
        BuiltinArity::variadic(2, 1),
        Boolean,
        true,
        true,
        Authoring,
        "Computes disjunction of two or more Boolean values."
    ),
    Not(
        "not",
        mfd_name!("core", "logical-not"),
        "Not",
        Boolean,
        &[parameter("value", Boolean)],
        BuiltinArity::fixed(1),
        Boolean,
        true,
        true,
        Authoring,
        "Negates a boolean."
    ),
    Substring(
        "substring",
        mfd_name!("core", "substring"),
        "Substring",
        String,
        &[
            parameter("value", String),
            parameter("start", Numeric),
            parameter("length", Numeric)
        ],
        BuiltinArity::range(2, 3),
        String,
        true,
        true,
        Authoring,
        "Extracts an XPath-style substring."
    ),
    SubstringBefore(
        "substring_before",
        mfd_name!("core", "substring-before"),
        "Substring Before",
        String,
        &[parameter("value", String), parameter("separator", String)],
        BuiltinArity::fixed(2),
        String,
        true,
        true,
        Authoring,
        "Returns text before a separator."
    ),
    SubstringAfter(
        "substring_after",
        mfd_name!("core", "substring-after"),
        "Substring After",
        String,
        &[parameter("value", String), parameter("separator", String)],
        BuiltinArity::fixed(2),
        String,
        true,
        true,
        Authoring,
        "Returns text after a separator."
    ),
    Translate(
        "translate",
        mfd_name!("core", "translate"),
        "Translate",
        String,
        &[
            parameter("value", Any),
            parameter("search", Any),
            parameter("replacement", Any)
        ],
        BuiltinArity::fixed(3),
        String,
        true,
        true,
        Authoring,
        "Replaces each search character with the replacement character at the same position, removing characters that have none."
    ),
    String(
        "string",
        mfd_name!("core", "string"),
        "To String",
        Conversion,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        String,
        true,
        true,
        Authoring,
        "Converts a scalar to lexical text."
    ),
    IsNumeric(
        "is_numeric",
        mfd_name!("lang", "numeric"),
        "Is Numeric",
        Validation,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        Boolean,
        true,
        true,
        Authoring,
        "Tests finite numeric lexical form."
    ),
    ToNumber(
        "to_number",
        mfd_name!("ferrule", "to_number", ["number"]),
        "To Number",
        Conversion,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        Numeric,
        true,
        true,
        Authoring,
        "Converts a scalar to a finite number."
    ),
    DecimalFromNullableText(
        "decimal_from_nullable_text",
        None,
        "Decimal from Nullable Text",
        Conversion,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        Decimal,
        true,
        true,
        Internal,
        "Parses bounded decimal numeric text, using zero for missing or JSON null. Plain decimal and exponent conversion policies remain distinct."
    ),
    CoerceFloat(
        "coerce_float",
        mfd_name!("ferrule", "coerce_float", []),
        "Coerce Float Text",
        Conversion,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        Any,
        true,
        true,
        Internal,
        "Parses finite floating-point text while leaving other scalar tags to their existing target policy."
    ),
    Boolean(
        "boolean",
        mfd_name!("core", "boolean"),
        "To Boolean",
        Conversion,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        Boolean,
        true,
        true,
        Authoring,
        "Computes effective boolean value."
    ),
    Positive(
        "positive",
        mfd_name!("core", "positive"),
        "Positive",
        Numeric,
        &[parameter("value", Numeric)],
        BuiltinArity::fixed(1),
        Numeric,
        true,
        true,
        Authoring,
        "Applies numeric unary plus."
    ),
    Floor(
        "floor",
        mfd_name!("core", "floor"),
        "Floor",
        Numeric,
        &[parameter("value", Numeric)],
        BuiltinArity::fixed(1),
        Numeric,
        true,
        true,
        Authoring,
        "Rounds a number toward negative infinity."
    ),
    Random(
        "random",
        mfd_name!("lang", "random"),
        "Random",
        Numeric,
        &[],
        BuiltinArity::fixed(0),
        Numeric,
        false,
        false,
        Authoring,
        "Generates a pseudorandom floating-point value from zero inclusive to one exclusive."
    ),
    CreateGuid(
        "create_guid",
        mfd_name!("lang", "create-guid"),
        "Create GUID",
        Generator,
        &[],
        BuiltinArity::fixed(0),
        String,
        false,
        false,
        Authoring,
        "Generates a random compact UUID."
    ),
    FormatNumber(
        "format_number",
        mfd_name!("core", "format-number"),
        "Format Number",
        Numeric,
        &[
            parameter("value", Numeric),
            parameter("picture", String),
            parameter("decimal_separator", String),
            parameter("grouping_separator", String)
        ],
        BuiltinArity::range(2, 4),
        String,
        true,
        true,
        Authoring,
        "Formats a number with a picture."
    ),
    Exists(
        "exists",
        mfd_name!("core", "exists"),
        "Exists",
        Validation,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        Boolean,
        true,
        true,
        Authoring,
        "Tests whether a value is present."
    ),
    Round(
        "round",
        None,
        "Round",
        Numeric,
        &[parameter("value", Numeric), parameter("precision", Numeric)],
        BuiltinArity::range(1, 2),
        Numeric,
        true,
        true,
        Authoring,
        "Rounds a number with optional precision; exact halves round away from zero."
    ),
    RoundHalfCeiling(
        "round_half_ceiling",
        // Native export chooses round or round-precision by arity.
        mfd_name!("core", "round_half_ceiling", ["round", "round-precision"]),
        "Round Half Ceiling",
        Numeric,
        &[parameter("value", Numeric), parameter("precision", Numeric)],
        BuiltinArity::range(1, 2),
        Numeric,
        true,
        true,
        Authoring,
        "Rounds a decimal with optional precision; exact halves round toward positive infinity."
    ),
    DateFromDatetime(
        "date_from_datetime",
        mfd_name!("lang", "date-from-datetime"),
        "Date from DateTime",
        DateTime,
        &[parameter("value", DateTime)],
        BuiltinArity::fixed(1),
        Date,
        true,
        true,
        Authoring,
        "Extracts an ISO date."
    ),
    YearFromDatetime(
        "year_from_datetime",
        mfd_name!("lang", "year-from-datetime"),
        "Year from DateTime",
        DateTime,
        &[parameter("value", DateTime)],
        BuiltinArity::fixed(1),
        Integer,
        true,
        true,
        Authoring,
        "Extracts the local year."
    ),
    MonthFromDatetime(
        "month_from_datetime",
        mfd_name!("lang", "month-from-datetime"),
        "Month from DateTime",
        DateTime,
        &[parameter("value", DateTime)],
        BuiltinArity::fixed(1),
        Integer,
        true,
        true,
        Authoring,
        "Extracts the local month."
    ),
    DayFromDatetime(
        "day_from_datetime",
        mfd_name!("lang", "day-from-datetime"),
        "Day from DateTime",
        DateTime,
        &[parameter("value", DateTime)],
        BuiltinArity::fixed(1),
        Integer,
        true,
        true,
        Authoring,
        "Extracts the local day."
    ),
    Weekday(
        "weekday",
        mfd_name!("lang", "weekday"),
        "Weekday",
        DateTime,
        &[parameter("value", Date)],
        BuiltinArity::fixed(1),
        Integer,
        true,
        true,
        Authoring,
        "Returns the ISO weekday."
    ),
    HoursFromDatetime(
        "hours_from_datetime",
        mfd_name!("lang", "hour-from-datetime", ["hour-from-datetime", "hours-from-datetime"]),
        "Hours from DateTime",
        DateTime,
        &[parameter("value", DateTime)],
        BuiltinArity::fixed(1),
        Integer,
        true,
        true,
        Authoring,
        "Extracts the local hour."
    ),
    MinutesFromDatetime(
        "minutes_from_datetime",
        mfd_name!("lang", "minute-from-datetime", ["minute-from-datetime", "minutes-from-datetime"]),
        "Minutes from DateTime",
        DateTime,
        &[parameter("value", DateTime)],
        BuiltinArity::fixed(1),
        Integer,
        true,
        true,
        Authoring,
        "Extracts the local minute."
    ),
    TimeFromDatetime(
        "time_from_datetime",
        mfd_name!("lang", "time-from-datetime"),
        "Time from DateTime",
        DateTime,
        &[parameter("value", DateTime)],
        BuiltinArity::fixed(1),
        Time,
        true,
        true,
        Authoring,
        "Extracts an ISO time."
    ),
    DatetimeFromDateAndTime(
        "datetime_from_date_and_time",
        mfd_name!("lang", "datetime-from-date-and-time"),
        "DateTime from Date and Time",
        DateTime,
        &[parameter("date", Date), parameter("time", Time)],
        BuiltinArity::range(1, 2),
        DateTime,
        true,
        true,
        Authoring,
        "Combines ISO date and time values."
    ),
    DatetimeFromParts(
        "datetime_from_parts",
        mfd_name!("lang", "datetime-from-parts"),
        "DateTime from Parts",
        DateTime,
        &[
            parameter("year", Integer),
            parameter("month", Integer),
            parameter("day", Integer),
            parameter("hour", Integer),
            parameter("minute", Integer),
            parameter("second", Integer),
            parameter("millisecond", Numeric),
            parameter("timezone_minutes", Integer)
        ],
        BuiltinArity::range(3, 8),
        DateTime,
        true,
        true,
        Authoring,
        "Constructs an ISO dateTime."
    ),
    DurationFromParts(
        "duration_from_parts",
        mfd_name!("lang", "duration-from-parts"),
        "Duration from Parts",
        DateTime,
        &[
            parameter("years", Integer),
            parameter("months", Integer),
            parameter("days", Integer),
            parameter("hours", Integer),
            parameter("minutes", Integer),
            parameter("seconds", Integer),
            parameter("milliseconds", Numeric),
            parameter("negative", Boolean)
        ],
        BuiltinArity::range(3, 8),
        Duration,
        true,
        true,
        Authoring,
        "Constructs an ISO duration."
    ),
    DatetimeAdd(
        "datetime_add",
        mfd_name!("lang", "datetime-add"),
        "Add Duration",
        DateTime,
        &[
            parameter("value", DateTime),
            parameter("duration", Duration)
        ],
        BuiltinArity::variadic(2, 1),
        DateTime,
        true,
        true,
        Authoring,
        "Adds one or more durations to a date or dateTime."
    ),
    ParseDate(
        "parse_date",
        mfd_name!("core", "parse-date"),
        "Parse Date",
        DateTime,
        &[parameter("value", String), parameter("picture", String)],
        BuiltinArity::fixed(2),
        Date,
        true,
        true,
        Authoring,
        "Parses a date picture."
    ),
    ParseDatetime(
        "parse_datetime",
        mfd_name!("core", "parse-dateTime"),
        "Parse DateTime",
        DateTime,
        &[parameter("value", String), parameter("picture", String)],
        BuiltinArity::fixed(2),
        DateTime,
        true,
        true,
        Authoring,
        "Parses a dateTime picture."
    ),
    ParseTime(
        "parse_time",
        mfd_name!("core", "parse-time"),
        "Parse Time",
        DateTime,
        &[parameter("value", String), parameter("picture", String)],
        BuiltinArity::fixed(2),
        Time,
        true,
        true,
        Authoring,
        "Parses a time picture."
    ),
    FormatDate(
        "format_date",
        mfd_name!("core", "format-date"),
        "Format Date",
        DateTime,
        &[
            parameter("value", Date),
            parameter("picture", String),
            parameter("language", String),
            parameter("calendar", String),
            parameter("place", String)
        ],
        BuiltinArity::range(2, 5),
        String,
        true,
        true,
        Authoring,
        "Formats an ISO date picture."
    ),
    FormatDatetime(
        "format_datetime",
        mfd_name!("core", "format-dateTime"),
        "Format DateTime",
        DateTime,
        &[
            parameter("value", DateTime),
            parameter("picture", String),
            parameter("language", String),
            parameter("calendar", String),
            parameter("place", String)
        ],
        BuiltinArity::range(2, 5),
        String,
        true,
        true,
        Authoring,
        "Formats an ISO dateTime picture."
    ),
    FormatTime(
        "format_time",
        mfd_name!("core", "format-time"),
        "Format Time",
        DateTime,
        &[
            parameter("value", Time),
            parameter("picture", String),
            parameter("language", String),
            parameter("calendar", String),
            parameter("place", String)
        ],
        BuiltinArity::range(2, 5),
        String,
        true,
        true,
        Authoring,
        "Formats an ISO time picture."
    ),
    EdifactToDatetime(
        "edifact_to_datetime",
        mfd_name!("edifact", "to-datetime", ["edifact-to-datetime"]),
        "EDIFACT to DateTime",
        DateTime,
        &[parameter("value", String), parameter("format_code", String)],
        BuiltinArity::fixed(2),
        DateTime,
        true,
        true,
        Authoring,
        "Converts an EDIFACT 2379 date/time."
    ),
    SubstituteMissing(
        "substitute_missing",
        mfd_name!("core", "substitute-missing", ["substitute-missing", "substitute-null"]),
        "Substitute Missing",
        Conversion,
        &[parameter("value", Any), parameter("replacement", Any)],
        BuiltinArity::fixed(2),
        Any,
        true,
        true,
        Authoring,
        "Replaces an absent or nil value."
    ),
    SubstituteMissingWithXmlNil(
        "substitute_missing_with_xml_nil",
        mfd_name!("core", "substitute-missing-with-xsi-nil"),
        "Missing to XML Nil",
        Conversion,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        XmlNil,
        true,
        true,
        Authoring,
        "Converts absence to XML nil."
    ),
    GetFolder(
        "get_folder",
        mfd_name!("core", "get-folder"),
        "Get Folder",
        Path,
        &[parameter("path", Path)],
        BuiltinArity::fixed(1),
        Path,
        true,
        true,
        Authoring,
        "Returns a path's folder prefix."
    ),
    RemoveFolder(
        "remove_folder",
        mfd_name!("core", "remove-folder"),
        "Remove Folder",
        Path,
        &[parameter("path", Path)],
        BuiltinArity::fixed(1),
        Path,
        true,
        true,
        Authoring,
        "Returns a path's final component."
    ),
    GetFileext(
        "get_fileext",
        mfd_name!("core", "get-fileext"),
        "Get File Extension",
        Path,
        &[parameter("path", Path)],
        BuiltinArity::fixed(1),
        String,
        true,
        true,
        Authoring,
        "Returns a path's file extension."
    ),
    ResolveFilepath(
        "resolve_filepath",
        mfd_name!("core", "resolve-filepath"),
        "Resolve File Path",
        Path,
        &[parameter("base", Path), parameter("path", Path)],
        BuiltinArity::fixed(2),
        Path,
        true,
        true,
        Authoring,
        "Resolves a lexical relative path."
    ),
    IsXmlNil(
        "is_xml_nil",
        mfd_name!("core", "is-xsi-nil"),
        "Is XML Nil",
        Validation,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        Boolean,
        true,
        true,
        Authoring,
        "Tests for explicit XML nil."
    ),
    Isbn10ToIsbn13(
        "isbn10_to_isbn13",
        mfd_name!("ferrule", "isbn10_to_isbn13", ["convertToISBN13", "convertToEAN"]),
        "ISBN-10 to ISBN-13",
        Validation,
        &[parameter("isbn", String)],
        BuiltinArity::fixed(1),
        String,
        true,
        true,
        Authoring,
        "Converts and validates an ISBN-10."
    ),
    SqliteMultiply(
        "sqlite_multiply",
        mfd_name!("ferrule", "sqlite_multiply", []),
        "SQLite Multiply",
        Internal,
        &[parameter("left", Numeric), parameter("right", Numeric)],
        BuiltinArity::fixed(2),
        Numeric,
        true,
        true,
        Internal,
        "Multiplies nullable SQLite values."
    ),
    JsonSerializeObject(
        "json_serialize_object",
        mfd_name!("ferrule", "json_serialize_object", []),
        "Serialize JSON Object",
        Json,
        &[
            parameter("path", String),
            parameter("scalar_type", String),
            parameter("value", Any)
        ],
        BuiltinArity::variadic(3, 3),
        JsonText,
        true,
        true,
        Internal,
        "Serializes repeated path/type/value triples."
    ),
    JsonParseField(
        "json_parse_field",
        mfd_name!("ferrule", "json_parse_field", []),
        "Parse JSON Field",
        Json,
        &[
            parameter("input", JsonText),
            parameter("schema", JsonText),
            parameter("path", JsonText)
        ],
        BuiltinArity::fixed(3),
        Any,
        true,
        true,
        Internal,
        "Projects a typed field from JSON text."
    ),
    JsonParseObjectExists(
        "json_parse_object_exists",
        mfd_name!("ferrule", "json_parse_object_exists", []),
        "JSON Object Exists",
        Json,
        &[
            parameter("input", JsonText),
            parameter("schema", JsonText),
            parameter("path", JsonText)
        ],
        BuiltinArity::fixed(3),
        Boolean,
        true,
        true,
        Internal,
        "Tests ordinary object presence after validating the complete JSON document."
    ),
    JsonParseArrayLength(
        "json_parse_array_length",
        mfd_name!("ferrule", "json_parse_array_length", []),
        "JSON Array Length",
        Json,
        &[
            parameter("input", JsonText),
            parameter("schema", JsonText),
            parameter("array", JsonText)
        ],
        BuiltinArity::fixed(3),
        Integer,
        true,
        true,
        Internal,
        "Counts array items after validating the complete JSON document."
    ),
    JsonParseArrayField(
        "json_parse_array_field",
        mfd_name!("ferrule", "json_parse_array_field", []),
        "JSON Array Field",
        Json,
        &[
            parameter("input", JsonText),
            parameter("schema", JsonText),
            parameter("array", JsonText),
            parameter("path", JsonText),
            parameter("index", Integer)
        ],
        BuiltinArity::fixed(5),
        Any,
        true,
        true,
        Internal,
        "Projects a typed field from a one-based JSON array item."
    ),
    FlextextParseField(
        "flextext_parse_field",
        mfd_name!("ferrule", "flextext_parse_field", []),
        "Parse FlexText Field",
        FlexText,
        &[
            parameter("input", FlexText),
            parameter("layout", JsonText),
            parameter("path", JsonText)
        ],
        BuiltinArity::fixed(3),
        Any,
        true,
        true,
        Internal,
        "Projects a field from embedded FlexText."
    ),
    DelayPassthrough(
        "delay_passthrough",
        mfd_name!("lang", "sleep"),
        "Delay Passthrough",
        Internal,
        &[parameter("value", Any), parameter("seconds", Numeric)],
        BuiltinArity::fixed(2),
        Any,
        true,
        true,
        Internal,
        "Validates a captured delay dependency."
    ),
    CoerceDatetime(
        "coerce_datetime",
        mfd_name!("ferrule", "coerce_datetime", []),
        "Coerce DateTime",
        DateTime,
        &[parameter("value", Any)],
        BuiltinArity::fixed(1),
        DateTime,
        true,
        true,
        Internal,
        "Normalizes a date or dateTime lexical value."
    ),
}

pub fn catalog() -> &'static [BuiltinDefinition] {
    BUILTINS
}

/// Compatibility iterator for authoring-only native names.
#[derive(Debug, Clone, Copy)]
pub struct BuiltinNames;

pub struct BuiltinNameIter {
    inner: std::slice::Iter<'static, BuiltinDefinition>,
}

impl Iterator for BuiltinNameIter {
    type Item = &'static &'static str;

    fn next(&mut self) -> Option<Self::Item> {
        self.inner
            .find(|builtin| builtin.exposure == BuiltinExposure::Authoring)
            .map(|builtin| &builtin.native_name)
    }
}

impl IntoIterator for BuiltinNames {
    type Item = &'static &'static str;
    type IntoIter = BuiltinNameIter;

    fn into_iter(self) -> Self::IntoIter {
        BuiltinNameIter {
            inner: BUILTINS.iter(),
        }
    }
}

#[cfg(all(test, feature = "runtime"))]
mod tests;
