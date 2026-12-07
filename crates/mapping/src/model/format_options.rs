use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{
    CsvTextRepairDependency, EdiAutocomplete, EdiBoundaryKind, EdiImpliedDecimal, EdiLexicalFormat,
    EdiValueConstraint, ExternalSourceOptions, FixedWidthLayout, FlexTextLayout, HttpGetOptions,
    IdocLayout, IdocNativeConfig, IdocNativeTextSettings, NodeId, PdfLayout, ProtobufOptions,
    SqliteReadProfile, SwiftMtLayout, SwiftMtOutputOptions, TabularBoundaryKind,
    WsdlMessageOptions, X12SegmentLineEnding, X12Separators, XbrlBoundaryOptions,
    XlsxHierarchicalLayout, is_false,
};

macro_rules! xlsx_coordinate {
    ($name:ident, $max:expr, $label:literal) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
        #[serde(transparent)]
        pub struct $name(u32);

        impl $name {
            pub const MAX: u32 = $max;

            pub const fn new(value: u32) -> Option<Self> {
                if value >= 1 && value <= Self::MAX {
                    Some(Self(value))
                } else {
                    None
                }
            }

            pub const fn get(self) -> u32 {
                self.0
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: serde::Deserializer<'de>,
            {
                let value = u32::deserialize(deserializer)?;
                Self::new(value).ok_or_else(|| {
                    serde::de::Error::custom(format_args!(
                        "XLSX {} must be between 1 and {}",
                        $label,
                        Self::MAX
                    ))
                })
            }
        }
    };
}

xlsx_coordinate!(XlsxRow, 1_048_576, "row");
xlsx_coordinate!(XlsxColumn, 16_384, "column");

/// An EDI boundary whose executable schema could not be compiled during import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EdiConfigDependency {
    /// The design named an external configuration that was unavailable or invalid.
    ExternalReference(String),
    /// The design supplied neither a typed embedded schema nor a configuration.
    MissingConfiguration,
}

impl EdiConfigDependency {
    pub fn external_reference(reference: impl Into<String>) -> Self {
        Self::ExternalReference(reference.into())
    }

    pub const fn missing_configuration() -> Self {
        Self::MissingConfiguration
    }

    pub fn reference(&self) -> Option<&str> {
        match self {
            Self::ExternalReference(reference) => Some(reference),
            Self::MissingConfiguration => None,
        }
    }
}

impl From<String> for EdiConfigDependency {
    fn from(reference: String) -> Self {
        Self::ExternalReference(reference)
    }
}

impl From<&str> for EdiConfigDependency {
    fn from(reference: &str) -> Self {
        Self::ExternalReference(reference.to_string())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EdiConfigDependencyKind {
    MissingConfiguration,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EdiConfigDependencyState {
    kind: EdiConfigDependencyKind,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum EdiConfigDependencyWire {
    Reference(String),
    State(EdiConfigDependencyState),
}

impl Serialize for EdiConfigDependency {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::ExternalReference(reference) => serializer.serialize_str(reference),
            Self::MissingConfiguration => EdiConfigDependencyState {
                kind: EdiConfigDependencyKind::MissingConfiguration,
            }
            .serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for EdiConfigDependency {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        match EdiConfigDependencyWire::deserialize(deserializer)? {
            EdiConfigDependencyWire::Reference(reference) => Ok(Self::ExternalReference(reference)),
            EdiConfigDependencyWire::State(EdiConfigDependencyState {
                kind: EdiConfigDependencyKind::MissingConfiguration,
            }) => Ok(Self::MissingConfiguration),
        }
    }
}

/// One repeated row table inside a composite XLSX workbook source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XlsxTableRegion {
    /// Absolute path to a repeating flat group in the source schema.
    pub path: Vec<String>,
    /// Named worksheet; the first worksheet is used when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    pub start_row: XlsxRow,
    /// Columns aligned with the table group's scalar children. Empty means
    /// consecutive columns beginning at A.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<XlsxColumn>,
    pub has_header: bool,
    /// Optional direct integer field populated with the one-based physical
    /// worksheet row number. It is not included in `columns`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_number_field: Option<String>,
}

/// One scalar field read from a fixed worksheet coordinate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XlsxFixedCell {
    /// Path relative to the owning fixed record group.
    pub path: Vec<String>,
    pub row: XlsxRow,
    pub column: XlsxColumn,
}

/// One schema-shaped singleton record assembled from fixed worksheet cells.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XlsxFixedRecord {
    /// Absolute path to a group in the source schema; empty means the root.
    pub path: Vec<String>,
    /// Named worksheet; the first worksheet is used when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    pub cells: Vec<XlsxFixedCell>,
}

/// One header-driven worksheet grid inside a composite XLSX source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XlsxGridRegion {
    /// Absolute path to the repeating group that receives one record per
    /// non-empty header cell.
    pub path: Vec<String>,
    /// The grid's worksheet, rows and fields. Field names and fixed-cell
    /// paths are relative to one header record.
    pub layout: XlsxGridLayout,
}

/// Composite XLSX source layout with repeated tables, header-driven grids,
/// and fixed records read into one root instance. `table` remains the first
/// table for serialized-project compatibility; a composite without tables
/// omits it and needs at least one grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XlsxCompositeLayout {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<XlsxTableRegion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_tables: Vec<XlsxTableRegion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub records: Vec<XlsxFixedRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grids: Vec<XlsxGridRegion>,
}

impl XlsxCompositeLayout {
    /// Every table region in order: `table` first, then `additional_tables`.
    pub fn tables(&self) -> impl Iterator<Item = &XlsxTableRegion> {
        self.table.iter().chain(&self.additional_tables)
    }

    /// Checks the region counts that serde cannot express: at least one table
    /// or grid, and additional tables only after a first table.
    pub fn validate_regions(&self) -> Result<(), &'static str> {
        if self.table.is_none() && !self.additional_tables.is_empty() {
            return Err("`additional_tables` requires a first `table`");
        }
        if self.table.is_none() && self.grids.is_empty() {
            return Err("a composite XLSX layout needs at least one table or grid");
        }
        Ok(())
    }
}

/// Input layout that materializes every worksheet as a repeated group, with
/// a nested repeated row table for each sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XlsxWorksheetSetLayout {
    /// Absolute path to the repeating worksheet group.
    pub worksheets_path: Vec<String>,
    /// Path relative to one worksheet containing its name.
    pub worksheet_name_path: Vec<String>,
    /// Path relative to one worksheet containing its repeating row group.
    pub rows_path: Vec<String>,
    /// Optional path relative to one row containing its one-based physical
    /// worksheet row number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_number_path: Option<Vec<String>>,
    pub start_row: XlsxRow,
    /// Columns aligned with the row group's ordinary scalar children. Empty
    /// means consecutive columns beginning at A.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<XlsxColumn>,
    pub has_header: bool,
}

/// One two-dimensional worksheet grid exposed as header records containing
/// the complete nested row/cell matrix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct XlsxGridLayout {
    /// Named worksheet; the first worksheet is used when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    /// One-based row whose non-empty cells drive the outer records.
    pub header_row: XlsxRow,
    /// One-based first physical row in the nested data matrix.
    pub data_start_row: XlsxRow,
    /// Direct root scalar containing the current header cell value.
    pub header_value_field: String,
    /// Direct root integer scalar containing the header's physical column.
    pub header_position_field: String,
    /// Direct root repeating group containing the data rows.
    pub rows_field: String,
    /// Direct repeating group below each row containing its physical cells.
    pub cells_field: String,
    /// Direct scalar below each cell containing its value.
    pub cell_value_field: String,
    /// Direct integer scalar below each cell containing its physical column.
    pub cell_position_field: String,
    /// Root-relative scalar fields read from fixed worksheet coordinates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixed_cells: Vec<XlsxFixedCell>,
}

/// Per-side format knobs. This is deliberately one flat bag of optional
/// settings rather than per-format sub-structs: each format adapter reads
/// only the fields that concern it, `mapping` stays free of format-crate
/// dependencies, and old project files load unchanged (everything
/// defaults).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FormatOptions {
    /// EDI: skip segments the schema doesn't mention instead of erroring
    /// on them. Skipping is bounded by the schema's own expectations, so
    /// declared segments are never swallowed.
    #[serde(default)]
    pub lenient_segments: bool,
    /// EDI document family retained independently of the instance extension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edi_kind: Option<EdiBoundaryKind>,
    /// Typed unresolved EDI configuration state retained for design round-trips.
    /// Legacy project files encode exact external references as strings. Runtime
    /// adapters never reopen the path; executable projects embed compiled schemas
    /// and layouts separately.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edi_config_reference: Option<EdiConfigDependency>,
    /// EDI decimal leaves whose wire values have fixed implied fractional
    /// places. Paths are compiled from the owning external configuration.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edi_implied_decimals: Vec<EdiImpliedDecimal>,
    /// EDI leaves whose declared configuration compacts XML date/time lexical
    /// forms for the wire representation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edi_lexical_formats: Vec<EdiLexicalFormat>,
    /// EDI leaf length and code-list constraints compiled from the owning
    /// external configuration.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edi_value_constraints: Vec<EdiValueConstraint>,
    /// Dialect-specific trailer and control-count completion retained from
    /// an EDI target boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edi_autocomplete: Option<EdiAutocomplete>,
    /// ANSI X12 syntax retained from the mapping boundary. These separators
    /// override the writer defaults and provide the optional release character
    /// that cannot be discovered from an ISA envelope.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x12_separators: Option<X12Separators>,
    /// ANSI X12 interchange version used to complete an unbound ISA12 field.
    /// When present it is exactly five ASCII digits retained from the mapping
    /// boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x12_interchange_version: Option<String>,
    /// Target-only X12 segment formatting. LF preserves all legacy bytes.
    #[serde(default, skip_serializing_if = "X12SegmentLineEnding::is_lf")]
    pub x12_segment_line_ending: X12SegmentLineEnding,
    /// SAP IDoc: embedded fixed-record layout compiled from the external
    /// parser configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idoc: Option<IdocLayout>,
    /// Certified native IDoc configuration metadata. Its projected schema and
    /// layout must exactly match this boundary's executable schema and layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idoc_native_config: Option<IdocNativeConfig>,
    /// Certified native IDoc text codes, separators, and validation actions.
    /// This records provenance only; runtime I/O keeps its legacy behavior.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idoc_native_text_settings: Option<IdocNativeTextSettings>,
    /// SWIFT MT: embedded selected-message field grammar. This mode takes
    /// precedence over the file extension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swift_mt: Option<SwiftMtLayout>,
    /// SWIFT MT targets: the direction and per-message header values that
    /// the mapped instance does not carry. Required to write `swift_mt`
    /// output; invalid on sources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swift_mt_output: Option<SwiftMtOutputOptions>,
    /// XML document identity retained when no instance filename is available
    /// to carry an `.xml` extension.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub xml_document: bool,
    /// Target-only explicit lexical XML schema-location hints. They are emitted
    /// on the document root without opening or resolving any schema location.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xml_schema_hints: Option<ir::XmlSchemaHints>,
    /// Explicit target-only XML scalar policy; never inferred from a filename.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xml_scalar_output: Option<ir::XmlScalarOutputPolicy>,
    /// XML input: retain declared flat-root attributes outside the explicitly
    /// selected type's member set. This requires one closed typed XML document.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub xml_allow_inactive_root_type_members: bool,
    /// Source-only observed flat String root-view annotation/nil policy.
    /// Requires XML document identity and the explicit inactive-member option.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub xml_root_view_read_policy: bool,
    /// WSDL operation and message identity retained for canonical kind-17
    /// request, response, or fault component export. Runtime I/O remains XML.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wsdl: Option<WsdlMessageOptions>,
    /// XML: the source path names a bounded local wildcard file set rather
    /// than one document. Hosts expand it beneath their declared input base
    /// and present the documents as one ordered source sequence.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub local_xml_file_set: bool,
    /// JSON component identity retained when no instance filename is available
    /// to carry a `.json`, `.jsonl`, or `.ndjson` extension.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub json_document: bool,
    /// Original JSON Schema reference when MFD import had to use the entry
    /// tree because that schema was unavailable. This is provenance only:
    /// runtime JSON I/O uses the embedded schema and never opens this path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json_schema_unresolved_reference: Option<String>,
    /// Original names of connected native decimal input components, keyed by
    /// the lowered numeric-conversion node. Only `Project::source_options`
    /// carries this .mfd provenance. It never creates host parameters or
    /// changes how the graph executes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mfd_decimal_input_names: BTreeMap<NodeId, String>,
    /// Optional global String parser inputs with no authored connected default,
    /// keyed by their parser-only absence adapter. This .mfd provenance prevents
    /// export from inventing an authored Null default connection.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub mfd_optional_parser_input_names: BTreeMap<NodeId, String>,
    /// JSON5 instance syntax. JSON schemas remain ordinary JSON. This can be
    /// selected independently of the instance filename extension.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub json5: bool,
    /// Native JSON5 component metadata retained for repair, separately from
    /// executable `json5` syntax. All execution and faithful export must refuse
    /// this dependency until an equivalent interchange profile is established.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json5_interchange_dependency: Option<crate::Json5InterchangeDependency>,
    /// MFD-wide internal JSON string adapters whose settings are retained even
    /// after the adapter becomes graph expressions. Stored on the primary source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mfd_json5_string_dependencies: Vec<crate::Json5StringInterchangeDependency>,
    /// Flat tabular component family retained when an instance filename has
    /// no recognized format extension. Explicit extensions and embedded
    /// format adapters take precedence over this fallback identity.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tabular_kind: Option<TabularBoundaryKind>,
    /// CSV: the field delimiter (default `,`).
    #[serde(default)]
    pub delimiter: Option<char>,
    /// CSV: the quoting character (default `"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csv_quote: Option<char>,
    /// CSV: disable quote recognition and emission. Mutually exclusive with
    /// `csv_quote`; old projects default to ordinary `"` quoting.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub csv_quote_disabled: bool,
    /// CSV UTF-8 output: emit a leading byte order mark. The option also
    /// retains the native text-component setting on imported source sides;
    /// CSV input already accepts either UTF-8 form.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub csv_utf8_bom: bool,
    /// CSV input: retain physically present empty string cells. Missing trailing
    /// columns and empty numeric/boolean cells remain Null. Old projects keep
    /// treating empty text as absent.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub csv_preserve_empty_strings: bool,
    /// Unsupported native CSV text settings retained on an editable repair draft.
    /// Configured byte readers/writers and faithful export must reject this marker.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csv_text_repair_dependency: Option<CsvTextRepairDependency>,
    /// CSV: whether the file's first row is a header (default true).
    #[serde(default)]
    pub has_header_row: Option<bool>,
    /// Fixed-width text layout. When set, CSV delimiter/header options do
    /// not apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_width: Option<FixedWidthLayout>,
    /// FlexText-style recursive structured text layout. This mode takes
    /// precedence over the file extension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flextext: Option<FlexTextLayout>,
    /// PDF visual extraction layout. This mode is input-only and takes
    /// precedence over the file extension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf: Option<PdfLayout>,
    /// Static HTTP GET transport policy. The request URL remains the owning
    /// source path so callers can still override it with a local file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_get: Option<HttpGetOptions>,
    /// Typed value captured outside ferrule from an opaque UDF or HTTP POST.
    /// A local response file is executable; ferrule never invokes the owner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_source: Option<ExternalSourceOptions>,
    /// JSON: read and write one root value per line instead of one enclosing
    /// JSON document.
    #[serde(default, skip_serializing_if = "is_false")]
    pub json_lines: bool,
    /// Protocol Buffers: embedded proto2/proto3 schema and selected message.
    /// This mode takes precedence over the file extension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protobuf: Option<ProtobufOptions>,
    /// XBRL taxonomy and table contract metadata used by the runtime adapter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xbrl: Option<XbrlBoundaryOptions>,
    /// XLSX: worksheet name. The first sheet is used when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_sheet: Option<String>,
    /// XLSX: one-based row where the table starts (default 1). When a
    /// header is enabled, this is the header row and data begins below it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_start_row: Option<u32>,
    /// XLSX: one-based worksheet columns aligned with the schema fields.
    /// Empty means consecutive columns starting at A.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xlsx_columns: Vec<u32>,
    /// XLSX: optional physical header text aligned with the schema fields.
    /// This permits distinct field identifiers to address duplicate headers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xlsx_headers: Vec<String>,
    /// XLSX: replace the selected table in an existing workbook while
    /// preserving all cells and worksheets outside that table.
    #[serde(default, skip_serializing_if = "is_false")]
    pub xlsx_update_existing: bool,
    /// XLSX: one-based worksheet rows to transpose into schema fields.
    /// Empty selects the ordinary row-oriented table layout.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xlsx_rows: Vec<u32>,
    /// XLSX: one repeated table plus schema-shaped records read from fixed
    /// worksheet cells. This mode is mutually exclusive with the legacy
    /// flat/transposed XLSX fields above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_composite: Option<XlsxCompositeLayout>,
    /// XLSX: all worksheets exposed as named groups with nested row tables.
    /// This mode is input-only and mutually exclusive with every other XLSX
    /// layout option.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_worksheet_set: Option<XlsxWorksheetSetLayout>,
    /// XLSX: a two-dimensional matrix repeated once per non-empty header
    /// cell. This mode is input-only and mutually exclusive with every
    /// other XLSX layout option.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_grid: Option<XlsxGridLayout>,
    /// XLSX: repeated runtime-named worksheets containing ordered output row
    /// ranges. This mode is output-only and mutually exclusive with every
    /// other XLSX layout option.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_hierarchical: Option<XlsxHierarchicalLayout>,
    /// SQLite: a declared read-only single-table query selected explicitly
    /// for a primary or static named source. It is never combined with other
    /// options and never falls back to an ordinary table read. Saved files
    /// carrying it require the `sqlite_read_v1` file capability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sqlite_read: Option<SqliteReadProfile>,
    /// Optional graph expression computing this endpoint's runtime filename
    /// from a connected `FileInstance` input port.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_filename: Option<NodeId>,
}

fn deserialize_node_id_map<'de, D>(deserializer: D) -> Result<BTreeMap<NodeId, String>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(PartialEq, Eq, PartialOrd, Ord)]
    struct NodeIdKey(NodeId);

    impl<'de> Deserialize<'de> for NodeIdKey {
        fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
            struct KeyVisitor;

            impl serde::de::Visitor<'_> for KeyVisitor {
                type Value = NodeIdKey;

                fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                    formatter.write_str("a node ID integer or decimal string")
                }

                fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Self::Value, E> {
                    NodeId::try_from(value)
                        .map(NodeIdKey)
                        .map_err(|_| E::custom("node ID out of u32 range"))
                }

                fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                    value
                        .parse::<NodeId>()
                        .map(NodeIdKey)
                        .map_err(|_| E::custom("invalid node ID key"))
                }
            }

            deserializer.deserialize_any(KeyVisitor)
        }
    }

    // `#[serde(flatten)]` buffers map keys through `serde`'s `Content`
    // deserializer, which does not parse JSON string keys into integer map keys
    // automatically.
    let raw = BTreeMap::<NodeIdKey, String>::deserialize(deserializer)?;
    Ok(raw.into_iter().map(|(key, value)| (key.0, value)).collect())
}

/// Import provenance and repair-draft dependency markers carried alongside
/// runtime codec options on a [`FormatOptions`] boundary.
///
/// Field names and `skip_serializing_if` rules mirror the flat
/// [`FormatOptions`] JSON wire format 1:1 so this sub-struct is directly
/// compatible with `#[serde(flatten)]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatImportProvenance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edi_config_reference: Option<EdiConfigDependency>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idoc_native_text_settings: Option<IdocNativeTextSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json_schema_unresolved_reference: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "deserialize_node_id_map"
    )]
    pub mfd_decimal_input_names: BTreeMap<NodeId, String>,
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        deserialize_with = "deserialize_node_id_map"
    )]
    pub mfd_optional_parser_input_names: BTreeMap<NodeId, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json5_interchange_dependency: Option<crate::Json5InterchangeDependency>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mfd_json5_string_dependencies: Vec<crate::Json5StringInterchangeDependency>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csv_text_repair_dependency: Option<CsvTextRepairDependency>,
}

impl FormatImportProvenance {
    /// Whether no import provenance or repair-dependency markers are present.
    pub fn is_empty(&self) -> bool {
        self.edi_config_reference.is_none()
            && self.idoc_native_text_settings.is_none()
            && self.json_schema_unresolved_reference.is_none()
            && self.mfd_decimal_input_names.is_empty()
            && self.mfd_optional_parser_input_names.is_empty()
            && self.json5_interchange_dependency.is_none()
            && self.mfd_json5_string_dependencies.is_empty()
            && self.csv_text_repair_dependency.is_none()
    }

    /// Whether any runtime-blocking repair dependency is recorded.
    pub fn has_repair_dependencies(&self) -> bool {
        self.edi_config_reference.is_some()
            || self.json5_interchange_dependency.is_some()
            || !self.mfd_json5_string_dependencies.is_empty()
            || self.csv_text_repair_dependency.is_some()
    }
}

/// Typed bundle of the XLSX-specific fields carried on [`FormatOptions`].
///
/// Field names and `skip_serializing_if` rules mirror the flat
/// [`FormatOptions`] JSON wire format 1:1 so this sub-struct is directly
/// compatible with `#[serde(flatten)]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct XlsxOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_sheet: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_start_row: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xlsx_columns: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xlsx_headers: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub xlsx_update_existing: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xlsx_rows: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_composite: Option<XlsxCompositeLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_worksheet_set: Option<XlsxWorksheetSetLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_grid: Option<XlsxGridLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xlsx_hierarchical: Option<XlsxHierarchicalLayout>,
}

impl XlsxOptions {
    /// Whether no XLSX-specific layout or update options are configured.
    pub fn is_empty(&self) -> bool {
        self.xlsx_sheet.is_none()
            && self.xlsx_start_row.is_none()
            && self.xlsx_columns.is_empty()
            && self.xlsx_headers.is_empty()
            && !self.xlsx_update_existing
            && self.xlsx_rows.is_empty()
            && self.xlsx_composite.is_none()
            && self.xlsx_worksheet_set.is_none()
            && self.xlsx_grid.is_none()
            && self.xlsx_hierarchical.is_none()
    }
}

/// Borrowed view of the mutually exclusive XLSX layout declared on
/// [`FormatOptions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XlsxLayoutRef<'a> {
    Flat {
        sheet: Option<&'a str>,
        start_row: u32,
        columns: &'a [u32],
        headers: &'a [String],
        has_header: bool,
        update_existing: bool,
    },
    Transposed {
        sheet: Option<&'a str>,
        rows: &'a [u32],
    },
    Composite(&'a XlsxCompositeLayout),
    WorksheetSet(&'a XlsxWorksheetSetLayout),
    Grid(&'a XlsxGridLayout),
    Hierarchical {
        layout: &'a XlsxHierarchicalLayout,
        update_existing: bool,
    },
}

/// Contradictory XLSX layout option combination detected on [`FormatOptions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XlsxLayoutConflict {
    /// More than one retained layout (`xlsx_composite`, `xlsx_worksheet_set`,
    /// `xlsx_grid`, `xlsx_hierarchical`) is configured simultaneously.
    MultipleRetainedLayouts,
    /// A retained layout is combined with flat or transposed table options.
    RetainedWithLegacyOptions,
    /// `xlsx_update_existing` is set on a layout that cannot update in place.
    UpdateExistingUnsupportedLayout(&'static str),
    /// Transposed `xlsx_rows` is combined with flat table options.
    TransposedWithFlatOptions,
}

impl fmt::Display for XlsxLayoutConflict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MultipleRetainedLayouts => formatter.write_str(
                "retained XLSX composite, worksheet-set, grid, and hierarchical layouts are mutually exclusive",
            ),
            Self::RetainedWithLegacyOptions => formatter.write_str(
                "a retained XLSX layout cannot be combined with flat or transposed XLSX options",
            ),
            Self::UpdateExistingUnsupportedLayout(layout) => write!(
                formatter,
                "`xlsx_update_existing` cannot update {layout} XLSX layout; only flat tables and hierarchical layouts update existing workbooks"
            ),
            Self::TransposedWithFlatOptions => formatter.write_str(
                "transposed XLSX layout cannot be combined with flat header, start-row, or column options",
            ),
        }
    }
}

impl std::error::Error for XlsxLayoutConflict {}

/// Bitmask of active runtime format-option families present on
/// [`FormatOptions`].
///
/// Import provenance and repair-draft markers are intentionally excluded so
/// format cross-exclusion checks operate strictly on runtime codec options.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FormatOptionFamilies(u32);

impl FormatOptionFamilies {
    pub const EMPTY: Self = Self(0);
    pub const LENIENT_SEGMENTS: Self = Self(1 << 0);
    pub const EDI_KIND: Self = Self(1 << 1);
    pub const IDOC: Self = Self(1 << 2);
    pub const SWIFT_MT: Self = Self(1 << 3);
    pub const CSV_DIALECT: Self = Self(1 << 4);
    pub const HEADER_ROW: Self = Self(1 << 5);
    pub const FIXED_WIDTH: Self = Self(1 << 6);
    pub const FLEXTEXT: Self = Self(1 << 7);
    pub const PDF: Self = Self(1 << 8);
    pub const PROTOBUF: Self = Self(1 << 9);
    pub const XBRL: Self = Self(1 << 10);
    pub const XLSX: Self = Self(1 << 11);
    pub const XML_DOCUMENT: Self = Self(1 << 12);
    pub const LOCAL_XML_FILE_SET: Self = Self(1 << 13);
    pub const JSON: Self = Self(1 << 14);
    pub const HTTP_GET: Self = Self(1 << 15);
    pub const EXTERNAL_SOURCE: Self = Self(1 << 16);

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn has_other_than(self, allowed: Self) -> bool {
        !self.without(allowed).is_empty()
    }
}

impl FormatOptions {
    /// Whether any XLSX-specific layout or update option is configured
    /// (excluding the shared `has_header_row` flag).
    pub fn has_xlsx_options(&self) -> bool {
        self.xlsx_sheet.is_some()
            || self.xlsx_start_row.is_some()
            || !self.xlsx_columns.is_empty()
            || !self.xlsx_headers.is_empty()
            || self.xlsx_update_existing
            || !self.xlsx_rows.is_empty()
            || self.xlsx_composite.is_some()
            || self.xlsx_worksheet_set.is_some()
            || self.xlsx_grid.is_some()
            || self.xlsx_hierarchical.is_some()
    }

    /// Flat and transposed table options, including `has_header_row`.
    /// `xlsx_update_existing` is excluded because hierarchical targets allow it.
    pub fn has_flat_xlsx_layout(&self) -> bool {
        self.xlsx_sheet.is_some()
            || self.xlsx_start_row.is_some()
            || !self.xlsx_columns.is_empty()
            || !self.xlsx_headers.is_empty()
            || !self.xlsx_rows.is_empty()
            || self.has_header_row.is_some()
    }

    /// Flat/transposed table options plus `xlsx_update_existing`.
    pub fn has_legacy_xlsx_layout(&self) -> bool {
        self.has_flat_xlsx_layout() || self.xlsx_update_existing
    }

    /// Any XLSX layout option, including retained layouts and `has_header_row`.
    pub fn has_any_xlsx_layout(&self) -> bool {
        self.has_xlsx_options() || self.has_header_row.is_some()
    }

    /// Extracts the XLSX-specific fields into a typed [`XlsxOptions`] sub-struct.
    pub fn xlsx_options(&self) -> XlsxOptions {
        XlsxOptions {
            xlsx_sheet: self.xlsx_sheet.clone(),
            xlsx_start_row: self.xlsx_start_row,
            xlsx_columns: self.xlsx_columns.clone(),
            xlsx_headers: self.xlsx_headers.clone(),
            xlsx_update_existing: self.xlsx_update_existing,
            xlsx_rows: self.xlsx_rows.clone(),
            xlsx_composite: self.xlsx_composite.clone(),
            xlsx_worksheet_set: self.xlsx_worksheet_set.clone(),
            xlsx_grid: self.xlsx_grid.clone(),
            xlsx_hierarchical: self.xlsx_hierarchical.clone(),
        }
    }

    /// Applies a typed [`XlsxOptions`] sub-struct onto this [`FormatOptions`].
    pub fn set_xlsx_options(&mut self, xlsx: XlsxOptions) {
        self.xlsx_sheet = xlsx.xlsx_sheet;
        self.xlsx_start_row = xlsx.xlsx_start_row;
        self.xlsx_columns = xlsx.xlsx_columns;
        self.xlsx_headers = xlsx.xlsx_headers;
        self.xlsx_update_existing = xlsx.xlsx_update_existing;
        self.xlsx_rows = xlsx.xlsx_rows;
        self.xlsx_composite = xlsx.xlsx_composite;
        self.xlsx_worksheet_set = xlsx.xlsx_worksheet_set;
        self.xlsx_grid = xlsx.xlsx_grid;
        self.xlsx_hierarchical = xlsx.xlsx_hierarchical;
    }

    /// Resolves the mutually exclusive XLSX layout configured on these options.
    ///
    /// Rejects multiple retained layouts, retained layouts combined with flat
    /// or transposed options, `xlsx_update_existing` on unsupported layouts,
    /// and transposed `xlsx_rows` combined with flat table options.
    pub fn xlsx_layout(&self) -> Result<XlsxLayoutRef<'_>, XlsxLayoutConflict> {
        let retained_count = usize::from(self.xlsx_composite.is_some())
            + usize::from(self.xlsx_worksheet_set.is_some())
            + usize::from(self.xlsx_grid.is_some())
            + usize::from(self.xlsx_hierarchical.is_some());
        if retained_count > 1 {
            return Err(XlsxLayoutConflict::MultipleRetainedLayouts);
        }
        if let Some(layout) = &self.xlsx_hierarchical {
            if self.has_flat_xlsx_layout() {
                return Err(XlsxLayoutConflict::RetainedWithLegacyOptions);
            }
            return Ok(XlsxLayoutRef::Hierarchical {
                layout,
                update_existing: self.xlsx_update_existing,
            });
        }
        if let Some(layout) = &self.xlsx_grid {
            if self.has_flat_xlsx_layout() {
                return Err(XlsxLayoutConflict::RetainedWithLegacyOptions);
            }
            if self.xlsx_update_existing {
                return Err(XlsxLayoutConflict::UpdateExistingUnsupportedLayout(
                    "a grid",
                ));
            }
            return Ok(XlsxLayoutRef::Grid(layout));
        }
        if let Some(layout) = &self.xlsx_worksheet_set {
            if self.has_flat_xlsx_layout() {
                return Err(XlsxLayoutConflict::RetainedWithLegacyOptions);
            }
            if self.xlsx_update_existing {
                return Err(XlsxLayoutConflict::UpdateExistingUnsupportedLayout(
                    "a worksheet-set",
                ));
            }
            return Ok(XlsxLayoutRef::WorksheetSet(layout));
        }
        if let Some(layout) = &self.xlsx_composite {
            if self.has_flat_xlsx_layout() {
                return Err(XlsxLayoutConflict::RetainedWithLegacyOptions);
            }
            if self.xlsx_update_existing {
                let kind = if layout.grids.is_empty() {
                    "a composite"
                } else {
                    "a grid"
                };
                return Err(XlsxLayoutConflict::UpdateExistingUnsupportedLayout(kind));
            }
            return Ok(XlsxLayoutRef::Composite(layout));
        }
        if !self.xlsx_rows.is_empty() {
            if self.xlsx_update_existing {
                return Err(XlsxLayoutConflict::UpdateExistingUnsupportedLayout(
                    "a transposed",
                ));
            }
            if self.has_header_row == Some(true)
                || self.xlsx_start_row.is_some()
                || !self.xlsx_columns.is_empty()
                || !self.xlsx_headers.is_empty()
            {
                return Err(XlsxLayoutConflict::TransposedWithFlatOptions);
            }
            return Ok(XlsxLayoutRef::Transposed {
                sheet: self.xlsx_sheet.as_deref(),
                rows: &self.xlsx_rows,
            });
        }
        Ok(XlsxLayoutRef::Flat {
            sheet: self.xlsx_sheet.as_deref(),
            start_row: self.xlsx_start_row.unwrap_or(1),
            columns: &self.xlsx_columns,
            headers: &self.xlsx_headers,
            has_header: self.has_header_row.unwrap_or(true),
            update_existing: self.xlsx_update_existing,
        })
    }

    /// Whether any CSV-specific dialect option is configured (excluding the
    /// shared `has_header_row` flag).
    pub fn has_csv_dialect_options(&self) -> bool {
        self.delimiter.is_some()
            || self.csv_quote.is_some()
            || self.csv_quote_disabled
            || self.csv_utf8_bom
            || self.csv_preserve_empty_strings
    }

    /// Returns the bitmask of active runtime format-option families on this
    /// boundary, excluding import provenance and repair-draft markers.
    pub fn format_families(&self) -> FormatOptionFamilies {
        let mut families = FormatOptionFamilies::EMPTY;
        if self.lenient_segments {
            families = families.union(FormatOptionFamilies::LENIENT_SEGMENTS);
        }
        if self.edi_kind.is_some() {
            families = families.union(FormatOptionFamilies::EDI_KIND);
        }
        if self.idoc.is_some() {
            families = families.union(FormatOptionFamilies::IDOC);
        }
        if self.swift_mt.is_some() {
            families = families.union(FormatOptionFamilies::SWIFT_MT);
        }
        if self.has_csv_dialect_options() {
            families = families.union(FormatOptionFamilies::CSV_DIALECT);
        }
        if self.has_header_row.is_some() {
            families = families.union(FormatOptionFamilies::HEADER_ROW);
        }
        if self.fixed_width.is_some() {
            families = families.union(FormatOptionFamilies::FIXED_WIDTH);
        }
        if self.flextext.is_some() {
            families = families.union(FormatOptionFamilies::FLEXTEXT);
        }
        if self.pdf.is_some() {
            families = families.union(FormatOptionFamilies::PDF);
        }
        if self.protobuf.is_some() {
            families = families.union(FormatOptionFamilies::PROTOBUF);
        }
        if self.xbrl.is_some() {
            families = families.union(FormatOptionFamilies::XBRL);
        }
        if self.has_xlsx_options() {
            families = families.union(FormatOptionFamilies::XLSX);
        }
        if self.xml_document {
            families = families.union(FormatOptionFamilies::XML_DOCUMENT);
        }
        if self.local_xml_file_set {
            families = families.union(FormatOptionFamilies::LOCAL_XML_FILE_SET);
        }
        if self.json_document || self.json5 || self.json_lines {
            families = families.union(FormatOptionFamilies::JSON);
        }
        if self.http_get.is_some() {
            families = families.union(FormatOptionFamilies::HTTP_GET);
        }
        if self.external_source.is_some() {
            families = families.union(FormatOptionFamilies::EXTERNAL_SOURCE);
        }
        families
    }

    /// Extracts all import provenance and repair-dependency markers into a
    /// typed [`FormatImportProvenance`] sub-struct.
    pub fn import_provenance(&self) -> FormatImportProvenance {
        FormatImportProvenance {
            edi_config_reference: self.edi_config_reference.clone(),
            idoc_native_text_settings: self.idoc_native_text_settings.clone(),
            json_schema_unresolved_reference: self.json_schema_unresolved_reference.clone(),
            mfd_decimal_input_names: self.mfd_decimal_input_names.clone(),
            mfd_optional_parser_input_names: self.mfd_optional_parser_input_names.clone(),
            json5_interchange_dependency: self.json5_interchange_dependency.clone(),
            mfd_json5_string_dependencies: self.mfd_json5_string_dependencies.clone(),
            csv_text_repair_dependency: self.csv_text_repair_dependency,
        }
    }

    /// Applies a typed [`FormatImportProvenance`] sub-struct onto this
    /// [`FormatOptions`].
    pub fn set_import_provenance(&mut self, provenance: FormatImportProvenance) {
        self.edi_config_reference = provenance.edi_config_reference;
        self.idoc_native_text_settings = provenance.idoc_native_text_settings;
        self.json_schema_unresolved_reference = provenance.json_schema_unresolved_reference;
        self.mfd_decimal_input_names = provenance.mfd_decimal_input_names;
        self.mfd_optional_parser_input_names = provenance.mfd_optional_parser_input_names;
        self.json5_interchange_dependency = provenance.json5_interchange_dependency;
        self.mfd_json5_string_dependencies = provenance.mfd_json5_string_dependencies;
        self.csv_text_repair_dependency = provenance.csv_text_repair_dependency;
    }

    /// Whether any import provenance or repair-dependency marker is present.
    pub fn has_import_provenance(&self) -> bool {
        self.edi_config_reference.is_some()
            || self.idoc_native_text_settings.is_some()
            || self.json_schema_unresolved_reference.is_some()
            || !self.mfd_decimal_input_names.is_empty()
            || !self.mfd_optional_parser_input_names.is_empty()
            || self.json5_interchange_dependency.is_some()
            || !self.mfd_json5_string_dependencies.is_empty()
            || self.csv_text_repair_dependency.is_some()
    }

    /// Clears non-codec MFD input name provenance maps.
    pub fn clear_mfd_input_provenance(&mut self) {
        self.mfd_decimal_input_names.clear();
        self.mfd_optional_parser_input_names.clear();
    }

    /// Whether an input-only XLSX grid is configured, either as the single
    /// grid layout or as a region of a composite layout.
    pub fn has_xlsx_grid(&self) -> bool {
        self.xlsx_grid.is_some()
            || self
                .xlsx_composite
                .as_ref()
                .is_some_and(|composite| !composite.grids.is_empty())
    }

    /// Validates the deliberately bounded, target-only XML hint profile.
    pub fn validate_xml_schema_hint_options(&self, output: bool) -> Result<(), String> {
        let Some(hints) = &self.xml_schema_hints else {
            return Ok(());
        };
        // Establish the token/pair bounds before constructing the comparison profile.
        hints.validate().map_err(|error| error.to_string())?;
        // Hints annotate the written document root, so they combine with the
        // target's scalar output policy.
        let accepted = Self {
            xml_document: true,
            xml_schema_hints: Some(hints.clone()),
            xml_scalar_output: self.xml_scalar_output.clone(),
            ..Default::default()
        };
        if !output || *self != accepted {
            return Err("`xml_schema_hints` requires an XML target with `xml_document` and no format options other than XML scalar output".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CsvTextRepairCause, IdocNativeValidationAction, IdocNativeValidationCase,
        IdocNativeValidationKind, Json5InterchangeDependency, Json5StringComponentKind,
        Json5StringInterchangeDependency, XlsxCellKind, XlsxOutputColumn, XlsxOutputRange,
        XlsxRangeStart,
    };

    #[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    struct FlattenedWireSample {
        #[serde(default, skip_serializing_if = "is_false")]
        xml_document: bool,
        #[serde(default)]
        has_header_row: Option<bool>,
        #[serde(flatten)]
        provenance: FormatImportProvenance,
        #[serde(flatten)]
        xlsx: XlsxOptions,
    }

    fn sample_idoc_text_settings() -> IdocNativeTextSettings {
        IdocNativeTextSettings::new_observed_profile(
            false,
            true,
            false,
            IdocNativeValidationKind::ALL
                .into_iter()
                .map(|kind| IdocNativeValidationCase::new(kind, IdocNativeValidationAction::Stop))
                .collect(),
        )
        .unwrap()
    }

    fn sample_provenance() -> FormatImportProvenance {
        FormatImportProvenance {
            edi_config_reference: Some(EdiConfigDependency::external_reference("X12/850.Config")),
            idoc_native_text_settings: Some(sample_idoc_text_settings()),
            json_schema_unresolved_reference: Some("schemas/order.schema.json".into()),
            mfd_decimal_input_names: BTreeMap::from([(7, "Amount".into())]),
            mfd_optional_parser_input_names: BTreeMap::from([(9, "OptionalHeader".into())]),
            json5_interchange_dependency: Some(Json5InterchangeDependency::ComponentSetting {
                value: "1".into(),
            }),
            mfd_json5_string_dependencies: vec![Json5StringInterchangeDependency {
                component: "Parser1".into(),
                kind: Json5StringComponentKind::Parser,
                dependency: Json5InterchangeDependency::InstanceExtension {},
                input_instance: Some("sample.json5".into()),
                output_instance: None,
            }],
            csv_text_repair_dependency: Some(
                CsvTextRepairDependency::new(CsvTextRepairCause::Encoding)
                    .with_cause(CsvTextRepairCause::Separator),
            ),
        }
    }

    fn sample_composite() -> XlsxCompositeLayout {
        XlsxCompositeLayout {
            table: Some(XlsxTableRegion {
                path: vec!["Rows".into()],
                sheet: Some("Data".into()),
                start_row: XlsxRow::new(2).unwrap(),
                columns: vec![XlsxColumn::new(1).unwrap()],
                has_header: true,
                row_number_field: None,
            }),
            additional_tables: Vec::new(),
            records: Vec::new(),
            grids: Vec::new(),
        }
    }

    fn sample_grid() -> XlsxGridLayout {
        XlsxGridLayout {
            sheet: Some("Matrix".into()),
            header_row: XlsxRow::new(1).unwrap(),
            data_start_row: XlsxRow::new(2).unwrap(),
            header_value_field: "Header".into(),
            header_position_field: "HeaderCol".into(),
            rows_field: "Rows".into(),
            cells_field: "Cells".into(),
            cell_value_field: "Value".into(),
            cell_position_field: "Col".into(),
            fixed_cells: Vec::new(),
        }
    }

    fn sample_worksheet_set() -> XlsxWorksheetSetLayout {
        XlsxWorksheetSetLayout {
            worksheets_path: vec!["Sheets".into()],
            worksheet_name_path: vec!["Name".into()],
            rows_path: vec!["Rows".into()],
            row_number_path: None,
            start_row: XlsxRow::new(1).unwrap(),
            columns: Vec::new(),
            has_header: true,
        }
    }

    fn sample_hierarchical() -> XlsxHierarchicalLayout {
        XlsxHierarchicalLayout {
            worksheets_path: vec!["Sheets".into()],
            worksheet_name_path: vec!["Name".into()],
            ranges: vec![XlsxOutputRange {
                path: vec!["Rows".into()],
                start: XlsxRangeStart::Absolute {
                    row: XlsxRow::new(1).unwrap(),
                },
                count: None,
                has_header: true,
                columns: vec![XlsxOutputColumn {
                    path: vec!["Code".into()],
                    column: XlsxColumn::new(1).unwrap(),
                    header: Some("Code".into()),
                    kind: XlsxCellKind::String,
                }],
            }],
        }
    }

    #[test]
    fn provenance_and_xlsx_substructs_match_legacy_flat_json_wire_format() {
        let provenance = sample_provenance();
        let xlsx = XlsxOptions {
            xlsx_sheet: Some("Orders".into()),
            xlsx_start_row: Some(3),
            xlsx_columns: vec![1, 4],
            xlsx_headers: vec!["Id".into(), "Total".into()],
            xlsx_update_existing: true,
            ..XlsxOptions::default()
        };

        let mut options = FormatOptions {
            has_header_row: Some(true),
            ..FormatOptions::default()
        };
        options.set_import_provenance(provenance.clone());
        options.set_xlsx_options(xlsx.clone());

        assert_eq!(options.import_provenance(), provenance);
        assert_eq!(options.xlsx_options(), xlsx);
        assert!(options.has_import_provenance());
        assert!(provenance.has_repair_dependencies());
        assert!(!provenance.is_empty());
        assert!(!xlsx.is_empty());

        let flat_json = serde_json::to_value(&options).unwrap();
        let flattened = FlattenedWireSample {
            xml_document: false,
            has_header_row: Some(true),
            provenance: provenance.clone(),
            xlsx: xlsx.clone(),
        };
        let flattened_json = serde_json::to_value(&flattened).unwrap();

        for key in [
            "edi_config_reference",
            "idoc_native_text_settings",
            "json_schema_unresolved_reference",
            "mfd_decimal_input_names",
            "mfd_optional_parser_input_names",
            "json5_interchange_dependency",
            "mfd_json5_string_dependencies",
            "csv_text_repair_dependency",
            "xlsx_sheet",
            "xlsx_start_row",
            "xlsx_columns",
            "xlsx_headers",
            "xlsx_update_existing",
        ] {
            assert_eq!(
                flat_json.get(key),
                flattened_json.get(key),
                "wire mismatch for key `{key}`"
            );
            assert!(
                flat_json.get(key).is_some(),
                "expected key `{key}` to be serialized"
            );
        }

        // Legacy flat JSON round-trips identically through both types.
        let decoded_options: FormatOptions = serde_json::from_value(flat_json.clone()).unwrap();
        assert_eq!(decoded_options, options);
        assert_eq!(serde_json::to_value(&decoded_options).unwrap(), flat_json);

        let decoded_flattened: FlattenedWireSample =
            serde_json::from_value(flattened_json.clone()).unwrap();
        assert_eq!(decoded_flattened, flattened);
        let flattened_str = serde_json::to_string(&flattened).unwrap();
        let decoded_flattened_str: FlattenedWireSample =
            serde_json::from_str(&flattened_str).unwrap();
        assert_eq!(decoded_flattened_str, flattened);
        assert_eq!(
            serde_json::to_value(&decoded_flattened).unwrap(),
            flattened_json
        );

        // Empty provenance and empty XLSX options omit all optional keys.
        let empty_provenance = serde_json::to_value(FormatImportProvenance::default()).unwrap();
        assert_eq!(empty_provenance, serde_json::json!({}));
        let empty_xlsx = serde_json::to_value(XlsxOptions::default()).unwrap();
        assert_eq!(empty_xlsx, serde_json::json!({}));
    }

    #[test]
    fn xlsx_layout_resolves_every_variant_and_rejects_conflicts() {
        let flat = FormatOptions {
            xlsx_sheet: Some("Sheet1".into()),
            xlsx_start_row: Some(2),
            xlsx_columns: vec![1, 3],
            xlsx_headers: vec!["A".into(), "C".into()],
            has_header_row: Some(false),
            xlsx_update_existing: true,
            ..FormatOptions::default()
        };
        assert_eq!(
            flat.xlsx_layout(),
            Ok(XlsxLayoutRef::Flat {
                sheet: Some("Sheet1"),
                start_row: 2,
                columns: &[1, 3],
                headers: &flat.xlsx_headers,
                has_header: false,
                update_existing: true,
            })
        );

        let transposed = FormatOptions {
            xlsx_sheet: Some("Pivot".into()),
            xlsx_rows: vec![2, 4],
            has_header_row: Some(false),
            ..FormatOptions::default()
        };
        assert_eq!(
            transposed.xlsx_layout(),
            Ok(XlsxLayoutRef::Transposed {
                sheet: Some("Pivot"),
                rows: &[2, 4],
            })
        );

        let composite = FormatOptions {
            xlsx_composite: Some(sample_composite()),
            ..FormatOptions::default()
        };
        assert!(matches!(
            composite.xlsx_layout(),
            Ok(XlsxLayoutRef::Composite(_))
        ));

        let worksheet_set = FormatOptions {
            xlsx_worksheet_set: Some(sample_worksheet_set()),
            ..FormatOptions::default()
        };
        assert!(matches!(
            worksheet_set.xlsx_layout(),
            Ok(XlsxLayoutRef::WorksheetSet(_))
        ));

        let grid = FormatOptions {
            xlsx_grid: Some(sample_grid()),
            ..FormatOptions::default()
        };
        assert!(matches!(grid.xlsx_layout(), Ok(XlsxLayoutRef::Grid(_))));

        let hierarchical = FormatOptions {
            xlsx_hierarchical: Some(sample_hierarchical()),
            xlsx_update_existing: true,
            ..FormatOptions::default()
        };
        assert!(matches!(
            hierarchical.xlsx_layout(),
            Ok(XlsxLayoutRef::Hierarchical {
                update_existing: true,
                ..
            })
        ));

        let multiple_retained = FormatOptions {
            xlsx_grid: Some(sample_grid()),
            xlsx_composite: Some(sample_composite()),
            ..FormatOptions::default()
        };
        assert_eq!(
            multiple_retained.xlsx_layout(),
            Err(XlsxLayoutConflict::MultipleRetainedLayouts)
        );

        let retained_with_legacy = FormatOptions {
            xlsx_hierarchical: Some(sample_hierarchical()),
            xlsx_sheet: Some("Sheet1".into()),
            ..FormatOptions::default()
        };
        assert_eq!(
            retained_with_legacy.xlsx_layout(),
            Err(XlsxLayoutConflict::RetainedWithLegacyOptions)
        );

        let update_transposed = FormatOptions {
            xlsx_rows: vec![1],
            xlsx_update_existing: true,
            ..FormatOptions::default()
        };
        assert_eq!(
            update_transposed.xlsx_layout(),
            Err(XlsxLayoutConflict::UpdateExistingUnsupportedLayout(
                "a transposed"
            ))
        );

        let transposed_with_flat = FormatOptions {
            xlsx_rows: vec![1],
            xlsx_headers: vec!["A".into()],
            ..FormatOptions::default()
        };
        assert_eq!(
            transposed_with_flat.xlsx_layout(),
            Err(XlsxLayoutConflict::TransposedWithFlatOptions)
        );
    }

    #[test]
    fn format_families_ignore_import_provenance_and_isolate_runtime_bits() {
        let mut provenance_only = FormatOptions::default();
        provenance_only.set_import_provenance(sample_provenance());
        assert_eq!(
            provenance_only.format_families(),
            FormatOptionFamilies::EMPTY
        );

        let xml_and_json = FormatOptions {
            xml_document: true,
            json5: true,
            ..FormatOptions::default()
        };
        let families = xml_and_json.format_families();
        assert!(families.contains(FormatOptionFamilies::XML_DOCUMENT));
        assert!(families.contains(FormatOptionFamilies::JSON));
        assert!(families.has_other_than(FormatOptionFamilies::XML_DOCUMENT));
        assert!(
            !families.has_other_than(
                FormatOptionFamilies::XML_DOCUMENT.union(FormatOptionFamilies::JSON)
            )
        );
    }
}
