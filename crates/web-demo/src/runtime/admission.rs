//! Contracts the four browser selectors cannot execute, independently of the
//! selected document syntax. Identity and interchange provenance are not codecs.

use std::fmt;

use mapping::FormatOptions;

use super::{DataSide, RuntimeError};

/// A declared boundary contract unavailable in the in-memory browser runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnsupportedContractFamily {
    FixedWidth,
    FlexText,
    Pdf,
    Protobuf,
    Idoc,
    SwiftMt,
    Xlsx,
    Edi,
    SqliteRead,
    LocalXmlFileSet,
    EdiConfigReference,
    EndpointFilename,
}

impl fmt::Display for UnsupportedContractFamily {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::FixedWidth => "fixed-width layout",
            Self::FlexText => "FlexText layout",
            Self::Pdf => "PDF extraction layout",
            Self::Protobuf => "Protocol Buffers contract",
            Self::Idoc => "IDoc layout",
            Self::SwiftMt => "SWIFT MT contract",
            Self::Xlsx => "XLSX worksheet contract",
            Self::Edi => "EDI runtime policy",
            Self::SqliteRead => "declared SQLite read",
            Self::LocalXmlFileSet => "local XML file set",
            Self::EdiConfigReference => "unresolved EDI configuration",
            Self::EndpointFilename => "connected endpoint filename",
        })
    }
}

// Stable diagnostic precedence within one side. Destructure FormatOptions
// exhaustively so newly added options require an explicit admission decision
// rather than being silently ignored. Manual selectors may still override
// identity-only flags and paths, and host-supplied text does not require
// transport acquisition.
fn unsupported_family(options: &FormatOptions) -> Option<UnsupportedContractFamily> {
    use UnsupportedContractFamily as Family;
    let FormatOptions {
        fixed_width,
        flextext,
        pdf,
        protobuf,
        idoc,
        swift_mt,
        swift_mt_output,
        lenient_segments,
        edi_implied_decimals,
        edi_lexical_formats,
        edi_value_constraints,
        edi_autocomplete,
        x12_separators,
        x12_interchange_version,
        x12_segment_line_ending,
        sqlite_read,
        local_xml_file_set,
        edi_config_reference,
        endpoint_filename,
        // Checked together through `options.has_xlsx_options()`.
        xlsx_sheet: _,
        xlsx_start_row: _,
        xlsx_columns: _,
        xlsx_headers: _,
        xlsx_update_existing: _,
        xlsx_rows: _,
        xlsx_composite: _,
        xlsx_worksheet_set: _,
        xlsx_grid: _,
        xlsx_hierarchical: _,
        // Handled with specific diagnostics in `admit_boundary` before family dispatch.
        json5_interchange_dependency: _,
        mfd_json5_string_dependencies: _,
        csv_text_repair_dependency: _,
        // Supported in-memory syntax, identity-only flags, provenance, or host-supplied transport metadata.
        edi_kind: _,
        idoc_native_config: _,
        idoc_native_text_settings: _,
        xml_document: _,
        xml_schema_hints: _,
        xml_scalar_output: _,
        xml_allow_inactive_root_type_members: _,
        xml_root_view_read_policy: _,
        wsdl: _,
        json_document: _,
        json_schema_unresolved_reference: _,
        mfd_decimal_input_names: _,
        mfd_optional_parser_input_names: _,
        json5: _,
        json_lines: _,
        tabular_kind: _,
        delimiter: _,
        csv_quote: _,
        csv_quote_disabled: _,
        csv_utf8_bom: _,
        csv_preserve_empty_strings: _,
        has_header_row: _,
        http_get: _,
        external_source: _,
        xbrl: _,
    } = options;
    if fixed_width.is_some() {
        Some(Family::FixedWidth)
    } else if flextext.is_some() {
        Some(Family::FlexText)
    } else if pdf.is_some() {
        Some(Family::Pdf)
    } else if protobuf.is_some() {
        Some(Family::Protobuf)
    } else if idoc.is_some() {
        Some(Family::Idoc)
    } else if swift_mt.is_some() || swift_mt_output.is_some() {
        Some(Family::SwiftMt)
    } else if options.has_xlsx_options() {
        Some(Family::Xlsx)
    } else if *lenient_segments
        || !edi_implied_decimals.is_empty()
        || !edi_lexical_formats.is_empty()
        || !edi_value_constraints.is_empty()
        || edi_autocomplete.is_some()
        || x12_separators.is_some()
        || x12_interchange_version.is_some()
        || !x12_segment_line_ending.is_lf()
    {
        Some(Family::Edi)
    } else if sqlite_read.is_some() {
        Some(Family::SqliteRead)
    } else if *local_xml_file_set {
        Some(Family::LocalXmlFileSet)
    } else if edi_config_reference.is_some() {
        Some(Family::EdiConfigReference)
    } else if endpoint_filename.is_some() {
        Some(Family::EndpointFilename)
    } else {
        None
    }
}

pub(super) fn admit_boundary(options: &FormatOptions, side: DataSide) -> Result<(), RuntimeError> {
    // Preserve the actionable dependency diagnostics rather than hiding repair
    // state behind a generic unsupported-family error.
    if let Some(dependency) = options.json5_interchange_blocker() {
        return Err(RuntimeError::Json5InterchangeDependency {
            side,
            dependency: dependency.clone(),
        });
    }
    if let Some(dependency) = options.csv_text_repair_dependency {
        return Err(RuntimeError::CsvRepairDependency { side, dependency });
    }
    match unsupported_family(options) {
        Some(UnsupportedContractFamily::FixedWidth) => {
            Err(RuntimeError::FixedWidthNotExecutable { side })
        }
        Some(family) => Err(RuntimeError::UnsupportedBoundaryContract { side, family }),
        None => Ok(()),
    }
}
