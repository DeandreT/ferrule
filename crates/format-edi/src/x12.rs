//! ANSI X12 tokenizing plus schema-guided read/write (the schema
//! conventions live in [`crate::segments`]).
//!
//! Separators are discovered from each ISA envelope on read: element
//! separator from byte 3, component separator from ISA16, segment
//! terminator from the character after ISA16, and the repetition separator
//! from ISA11 when ISA12 is 00402 or newer. Writing uses the standard
//! `*`/`:`/`~`/`^` with one segment per line unless the mapping boundary
//! selects other separators; an LF or CR segment terminator is written
//! alone, without the extra line break. A schema that writes X12
//! must declare all 16 ISA elements, since re-reading depends on them.

use std::path::Path;

use ir::{Instance, SchemaKind, SchemaNode, Value};
pub use mapping::X12SegmentLineEnding;

use crate::autocomplete as envelope;
pub use crate::segments::BorrowedX12Segment;
use crate::segments::{
    Segment, WriteOptions, WriteStyle, read_borrowed_x12_segments, read_x12_segments,
    serialize_segment, serialize_segments_with_encoding, validate_instance_shape,
    write_segments_with_encoding_validated, write_segments_with_sink_validated,
};
use crate::{EdiFormatError, read_bounded_input};

#[path = "x12/encoding.rs"]
mod encoding;

#[path = "x12/tokenizer.rs"]
mod tokenizer;

#[path = "x12/segment_descriptions.rs"]
mod segment_descriptions;

pub use encoding::X12OutputEncoding;
pub use segment_descriptions::segment_description;

#[cfg(test)]
#[path = "x12/document_role_tests.rs"]
mod document_role_tests;
#[cfg(test)]
#[path = "x12/interchange_syntax_tests.rs"]
mod interchange_syntax_tests;
#[cfg(test)]
#[path = "x12/isa_encoding_tests.rs"]
mod isa_encoding_tests;
#[cfg(test)]
#[path = "x12/line_ending_tests.rs"]
mod line_ending_tests;

pub(crate) const FIRST_REPETITION_VERSION: &str = "00402";

const WRITE_OPTIONS: WriteOptions = WriteOptions {
    element: '*',
    component: ':',
    terminator: '~',
    release: None,
    repetition: Some('^'),
    style: WriteStyle::Delimited {
        line_ending: X12SegmentLineEnding::Lf,
        maximum_bytes: None,
    },
    interchange_version: None,
};

/// Separators selected by an X12 mapping boundary.
///
/// `element`, `component`, `segment`, and (from ISA12 00402) `repetition` are
/// reflected by the ISA envelope. `release` is mapping metadata because it
/// cannot be discovered from the interchange itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Separators {
    pub element: char,
    pub component: char,
    pub segment: char,
    pub repetition: Option<char>,
    pub release: Option<char>,
}

/// Stable run data used when an X12 target requests envelope completion.
#[derive(Debug, Clone, Copy)]
pub struct Autocomplete<'a> {
    pub current_datetime: &'a str,
    pub request_acknowledgement: bool,
    pub transaction_set: Option<&'a str>,
}

/// Explicit X12 writer configuration. Existing entrypoints retain LF defaults.
#[derive(Debug, Clone, Copy, Default)]
pub struct OutputOptions<'a> {
    separators: Separators,
    interchange_version: Option<&'a str>,
    autocomplete: Option<Autocomplete<'a>>,
    line_ending: X12SegmentLineEnding,
    maximum_bytes: Option<usize>,
    pub output_encoding: X12OutputEncoding,
}

impl<'a> OutputOptions<'a> {
    pub fn with_separators(mut self, value: Separators) -> Self {
        self.separators = value;
        self
    }
    pub fn with_interchange_version(mut self, value: Option<&'a str>) -> Self {
        self.interchange_version = value;
        self
    }
    pub fn with_autocomplete(mut self, value: Option<Autocomplete<'a>>) -> Self {
        self.autocomplete = value;
        self
    }
    pub fn with_segment_line_ending(mut self, value: X12SegmentLineEnding) -> Self {
        self.line_ending = value;
        self
    }
    /// Optional byte ceiling. `to_string*` entrypoints check UTF-8 bytes before
    /// each segment is appended; `to_bytes*` entrypoints enforce the ceiling on
    /// the encoded output bytes under `output_encoding`.
    pub fn with_maximum_bytes(mut self, value: usize) -> Self {
        self.maximum_bytes = Some(value);
        self
    }
    /// Selects the wire character encoding used by `to_bytes_with_output_options`
    /// and `to_document_bytes_with_output_options`. `to_string*` entrypoints
    /// always return UTF-8 strings.
    pub fn with_output_encoding(mut self, encoding: X12OutputEncoding) -> Self {
        self.output_encoding = encoding;
        self
    }
}

pub fn to_string_with_output_options(
    schema: &SchemaNode,
    instance: &Instance,
    options: OutputOptions<'_>,
) -> Result<String, EdiFormatError> {
    to_string_with_selected_options(schema, instance, options, false)
}

pub fn to_document_string_with_output_options(
    schema: &SchemaNode,
    instance: &Instance,
    options: OutputOptions<'_>,
) -> Result<String, EdiFormatError> {
    to_string_with_selected_options(schema, instance, options, true)
}

pub fn to_bytes_with_output_options(
    schema: &SchemaNode,
    instance: &Instance,
    options: OutputOptions<'_>,
) -> Result<Vec<u8>, EdiFormatError> {
    to_bytes_with_selected_options(schema, instance, options, false)
}

pub fn to_document_bytes_with_output_options(
    schema: &SchemaNode,
    instance: &Instance,
    options: OutputOptions<'_>,
) -> Result<Vec<u8>, EdiFormatError> {
    to_bytes_with_selected_options(schema, instance, options, true)
}

/// A node's physical X12 role, determined by its parent, never its label alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaRole<'a> {
    Root,
    Container,
    Segment(&'a str),
    Element { segment: &'a str, index: usize },
    Component,
}

/// Borrowed traversal of a container-root X12 document. Positional fields stop
/// segment discovery, even when their labels are ISA, ST, GE or IEA.
#[derive(Clone, Copy)]
pub struct SchemaCursor<'a> {
    schema: &'a SchemaNode,
    role: SchemaRole<'a>,
}

pub fn schema_segment_id(name: &str) -> Option<&str> {
    let name = name.strip_prefix("MF_").unwrap_or(name);
    let name = name
        .rsplit_once('_')
        .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map_or(name, |(id, _)| id);
    ((2..=3).contains(&name.len())
        && name.as_bytes()[0].is_ascii_uppercase()
        && name
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
    .then_some(name)
}

impl<'a> SchemaCursor<'a> {
    pub fn schema(self) -> &'a SchemaNode {
        self.schema
    }
    pub fn role(self) -> SchemaRole<'a> {
        self.role
    }
    pub fn root(schema: &'a SchemaNode) -> Self {
        Self {
            schema,
            role: SchemaRole::Root,
        }
    }
    pub fn segment_id(self) -> Option<&'a str> {
        match self.role {
            SchemaRole::Segment(id) => Some(id),
            _ => None,
        }
    }
    pub fn children(self) -> impl DoubleEndedIterator<Item = Self> + 'a {
        let children = match &self.schema.kind {
            SchemaKind::Group { children, .. } => children.as_slice(),
            _ => &[],
        };
        children.iter().enumerate().map(move |(index, schema)| {
            let role = match self.role {
                SchemaRole::Root | SchemaRole::Container => match schema.kind {
                    SchemaKind::Group { .. } => schema_segment_id(&schema.name)
                        .map_or(SchemaRole::Container, SchemaRole::Segment),
                    _ => SchemaRole::Component,
                },
                SchemaRole::Segment(segment) => SchemaRole::Element { segment, index },
                SchemaRole::Element { .. } | SchemaRole::Component => SchemaRole::Component,
            };
            Self { schema, role }
        })
    }
    pub fn segments(self) -> impl Iterator<Item = Self> + 'a {
        let mut pending = vec![self];
        std::iter::from_fn(move || {
            while let Some(node) = pending.pop() {
                if node.segment_id().is_some() {
                    return Some(node);
                }
                if matches!(node.role, SchemaRole::Root | SchemaRole::Container) {
                    pending.extend(node.children().rev());
                }
            }
            None
        })
    }
}

impl Default for Separators {
    fn default() -> Self {
        Self {
            element: WRITE_OPTIONS.element,
            component: WRITE_OPTIONS.component,
            segment: WRITE_OPTIONS.terminator,
            repetition: WRITE_OPTIONS.repetition,
            release: WRITE_OPTIONS.release,
        }
    }
}

/// LF and CR end a segment on their own. The writer appends no line break
/// after them, unlike the one-segment-per-line layout after a visible
/// terminator, so an LF-terminated interchange writes back byte for byte.
/// A two-character CR LF terminator cannot be represented.
pub(crate) fn is_line_break_terminator(character: char) -> bool {
    matches!(character, '\n' | '\r')
}

impl Separators {
    fn write_options(self) -> Result<WriteOptions, EdiFormatError> {
        self.validate()?;
        Ok(WriteOptions {
            element: self.element,
            component: self.component,
            terminator: self.segment,
            release: self.release,
            repetition: self.repetition,
            style: WriteStyle::Delimited {
                line_ending: X12SegmentLineEnding::Lf,
                maximum_bytes: None,
            },
            interchange_version: None,
        })
    }

    pub(crate) fn validate(self) -> Result<(), EdiFormatError> {
        let visible = |character: char| {
            !(character.is_alphanumeric() || character.is_control() || character.is_whitespace())
        };
        if !(visible(self.segment) || is_line_break_terminator(self.segment)) {
            return Err(EdiFormatError::InvalidX12Separators(
                "the segment terminator must be LF, CR, or a non-alphanumeric, visible character"
                    .to_string(),
            ));
        }
        let mut characters = vec![self.element, self.component];
        characters.extend(self.repetition);
        characters.extend(self.release);
        if !characters.iter().copied().all(visible) {
            return Err(EdiFormatError::InvalidX12Separators(
                "element, component, repetition, and release separators must be \
                 non-alphanumeric, visible characters"
                    .to_string(),
            ));
        }
        characters.push(self.segment);
        characters.sort_unstable();
        if characters.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(EdiFormatError::InvalidX12Separators(
                "separator characters must be distinct".to_string(),
            ));
        }
        Ok(())
    }
}

/// Splits raw X12 text into segments (elements split into repeats, repeats
/// into components), discovering each interchange's separators from its ISA.
pub fn tokenize(text: &str) -> Result<Vec<Segment>, EdiFormatError> {
    tokenize_with_component_separator(text, None).map(|(segments, _)| segments)
}

fn tokenize_with_component_separator(
    text: &str,
    configured: Option<Separators>,
) -> Result<(Vec<Segment>, char), EdiFormatError> {
    let tokenized = tokenizer::tokenize(text, configured)?;
    Ok((tokenized.segments, tokenized.first_component))
}

fn split_unescaped(
    text: &str,
    separator: char,
    release: Option<char>,
) -> Result<Vec<&str>, EdiFormatError> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut characters = text.char_indices();
    while let Some((index, character)) = characters.next() {
        if Some(character) == release {
            if characters.next().is_none() {
                return Err(EdiFormatError::NotX12(
                    "dangling release character at end of interchange",
                ));
            }
        } else if character == separator {
            parts.push(&text[start..index]);
            start = index + separator.len_utf8();
        }
    }
    parts.push(&text[start..]);
    Ok(parts)
}

fn decode_release(text: &str, release: Option<char>) -> Result<String, EdiFormatError> {
    let Some(release) = release else {
        return Ok(text.to_string());
    };
    let mut decoded = String::with_capacity(text.len());
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character == release {
            let Some(escaped) = characters.next() else {
                return Err(EdiFormatError::NotX12(
                    "dangling release character at end of interchange",
                ));
            };
            decoded.push(escaped);
        } else {
            decoded.push(character);
        }
    }
    Ok(decoded)
}

pub(crate) fn validate_isa_repetition_header(
    isa11: &str,
    isa12: &str,
) -> Result<(), EdiFormatError> {
    repetition_separator(isa11, isa12).map(|_| ())
}

fn repetition_separator(isa11: &str, isa12: &str) -> Result<Option<char>, EdiFormatError> {
    if isa12.len() != 5 || !isa12.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(EdiFormatError::InvalidEnvelopeElement {
            element: "ISA12".into(),
            value: isa12.to_string(),
            reason: "expected a five-digit X12 version such as 00401 or 00501",
        });
    }
    if isa12 < FIRST_REPETITION_VERSION {
        if isa11.is_empty() || !isa11.chars().all(char::is_alphanumeric) {
            return Err(EdiFormatError::InvalidEnvelopeElement {
                element: "ISA11".into(),
                value: isa11.to_string(),
                reason: "envelopes before 00402 require an alphanumeric standards identifier",
            });
        }
        return Ok(None);
    }

    let mut characters = isa11.chars();
    let separator = characters.next().filter(|found| !found.is_alphanumeric());
    match (separator, characters.next()) {
        (Some(separator), None) => Ok(Some(separator)),
        _ => Err(EdiFormatError::InvalidEnvelopeElement {
            element: "ISA11".into(),
            value: isa11.to_string(),
            reason: "00402 and newer envelopes require one non-alphanumeric repetition separator",
        }),
    }
}

/// Reads an X12 file into an [`Instance`] tree shaped by `schema`. With
/// `lenient`, segments the schema doesn't mention are skipped (bounded by
/// the schema's own expectations) instead of erroring.
pub fn read(path: &Path, schema: &SchemaNode, lenient: bool) -> Result<Instance, EdiFormatError> {
    read_with_separators(path, schema, lenient, None)
}

/// Reads X12 text into an [`Instance`] tree shaped by `schema`.
pub fn from_str(
    text: &str,
    schema: &SchemaNode,
    lenient: bool,
) -> Result<Instance, EdiFormatError> {
    from_str_with_separators(text, schema, lenient, None)
}

/// Reads X12 using retained boundary syntax. Declared separators are checked
/// against every ISA envelope, and the optional release character is decoded.
pub fn read_with_separators(
    path: &Path,
    schema: &SchemaNode,
    lenient: bool,
    separators: Option<Separators>,
) -> Result<Instance, EdiFormatError> {
    let bytes = read_bounded_input(
        path,
        EdiFormatError::NotX12("input exceeds the 64 MiB limit"),
    )?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| EdiFormatError::NotX12("input is not UTF-8"))?;
    from_str_with_separators(text, schema, lenient, separators)
}

/// Reads X12 text using retained boundary syntax.
pub fn from_str_with_separators(
    text: &str,
    schema: &SchemaNode,
    lenient: bool,
    separators: Option<Separators>,
) -> Result<Instance, EdiFormatError> {
    from_str_with_constraints(text, schema, lenient, separators, &[])
}

/// Reads pre-split borrowed X12 segments directly into an [`Instance`] tree
/// shaped by `schema`, avoiding redundant tokenization and intermediate owned
/// token allocations when the caller has already validated wire segments.
pub fn from_borrowed_segments(
    schema: &SchemaNode,
    segments: &[BorrowedX12Segment<'_>],
    lenient: bool,
) -> Result<Instance, EdiFormatError> {
    crate::refuse_json_tuple(schema)?;
    read_borrowed_x12_segments(schema, segments, lenient, &[])
}

pub(crate) fn from_str_with_constraints(
    text: &str,
    schema: &SchemaNode,
    lenient: bool,
    separators: Option<Separators>,
    constraints: &[mapping::EdiValueConstraint],
) -> Result<Instance, EdiFormatError> {
    crate::refuse_json_tuple(schema)?;
    if separators.is_none_or(|s| s.release.is_none()) {
        let tokenized = tokenizer::tokenize_borrowed(text, separators)?;
        let borrowed = tokenized.as_borrowed_segments();
        return read_borrowed_x12_segments(schema, &borrowed, lenient, constraints);
    }
    let tokenized = tokenizer::tokenize(text, separators)?;
    read_x12_segments(
        schema,
        &tokenized.segments,
        &tokenized.component_joins,
        lenient,
        constraints,
    )
}

/// Writes an [`Instance`] tree shaped by `schema` as X12.
pub fn write(path: &Path, schema: &SchemaNode, instance: &Instance) -> Result<(), EdiFormatError> {
    write_with_separators(path, schema, instance, Separators::default())
}

/// Serializes an [`Instance`] tree shaped by `schema` as X12 text.
pub fn to_string(schema: &SchemaNode, instance: &Instance) -> Result<String, EdiFormatError> {
    to_string_with_separators(schema, instance, Separators::default())
}

/// Writes X12 with separators retained by the owning mapping boundary.
pub fn write_with_separators(
    path: &Path,
    schema: &SchemaNode,
    instance: &Instance,
    separators: Separators,
) -> Result<(), EdiFormatError> {
    std::fs::write(
        path,
        to_string_with_separators(schema, instance, separators)?,
    )?;
    Ok(())
}

/// Serializes X12 text with separators retained by the owning mapping boundary.
pub fn to_string_with_separators(
    schema: &SchemaNode,
    instance: &Instance,
    separators: Separators,
) -> Result<String, EdiFormatError> {
    to_string_with_syntax(schema, instance, separators, None)
}

/// Writes X12 with retained separators and an optional ISA12 version used
/// when the mapping leaves that envelope field unbound.
pub fn write_with_syntax(
    path: &Path,
    schema: &SchemaNode,
    instance: &Instance,
    separators: Separators,
    interchange_version: Option<&str>,
) -> Result<(), EdiFormatError> {
    std::fs::write(
        path,
        to_string_with_syntax(schema, instance, separators, interchange_version)?,
    )?;
    Ok(())
}

/// Serializes X12 text with retained separators and an optional ISA12 version.
pub fn to_string_with_syntax(
    schema: &SchemaNode,
    instance: &Instance,
    separators: Separators,
    interchange_version: Option<&str>,
) -> Result<String, EdiFormatError> {
    to_string_with_syntax_inner(
        schema,
        instance,
        separators,
        interchange_version,
        None,
        false,
    )
}

/// Write an explicitly container-root document, preserving its declared root
/// and field labels in diagnostics. Legacy fragment APIs retain their lookup
/// behavior; generated strict document adapters should use this entry point.
pub fn to_document_string_with_syntax(
    schema: &SchemaNode,
    instance: &Instance,
    separators: Separators,
    interchange_version: Option<&str>,
    autocomplete: Option<Autocomplete<'_>>,
) -> Result<String, EdiFormatError> {
    to_string_with_syntax_inner(
        schema,
        instance,
        separators,
        interchange_version,
        autocomplete,
        true,
    )
}

/// Writes X12 and derives missing envelope dates, identifiers, counts, and
/// trailers from one stable mapping-run timestamp.
pub fn write_with_syntax_and_autocomplete(
    path: &Path,
    schema: &SchemaNode,
    instance: &Instance,
    separators: Separators,
    interchange_version: Option<&str>,
    autocomplete: Autocomplete<'_>,
) -> Result<(), EdiFormatError> {
    std::fs::write(
        path,
        to_string_with_syntax_and_autocomplete(
            schema,
            instance,
            separators,
            interchange_version,
            autocomplete,
        )?,
    )?;
    Ok(())
}

/// Serializes X12 text and derives missing envelope values from one stable
/// mapping-run timestamp.
pub fn to_string_with_syntax_and_autocomplete(
    schema: &SchemaNode,
    instance: &Instance,
    separators: Separators,
    interchange_version: Option<&str>,
    autocomplete: Autocomplete<'_>,
) -> Result<String, EdiFormatError> {
    to_string_with_syntax_inner(
        schema,
        instance,
        separators,
        interchange_version,
        Some(autocomplete),
        false,
    )
}

fn to_string_with_syntax_inner(
    schema: &SchemaNode,
    instance: &Instance,
    separators: Separators,
    interchange_version: Option<&str>,
    autocomplete: Option<Autocomplete<'_>>,
    document_root: bool,
) -> Result<String, EdiFormatError> {
    to_string_with_selected_options(
        schema,
        instance,
        OutputOptions::default()
            .with_separators(separators)
            .with_interchange_version(interchange_version)
            .with_autocomplete(autocomplete),
        document_root,
    )
}

fn to_bytes_with_selected_options(
    schema: &SchemaNode,
    instance: &Instance,
    options: OutputOptions<'_>,
    document_root: bool,
) -> Result<Vec<u8>, EdiFormatError> {
    let encoding = options.output_encoding;
    let maximum_bytes = options.maximum_bytes;
    if encoding == X12OutputEncoding::Utf8 {
        return to_string_with_selected_options(schema, instance, options, document_root)
            .map(String::into_bytes);
    }
    let string_options = OutputOptions {
        // Every scalar emits at least one encoded byte and at most four UTF-8
        // bytes, so `4 * limit` bounds intermediate allocation without
        // rejecting payloads whose encoded form fits within `limit`.
        maximum_bytes: maximum_bytes.and_then(|limit| limit.checked_mul(4)),
        ..options
    };
    let text = to_string_with_selected_options(schema, instance, string_options, document_root)
        .map_err(|error| match (error, maximum_bytes) {
            (EdiFormatError::X12OutputLimit { bytes, .. }, Some(maximum)) => {
                EdiFormatError::X12OutputLimit {
                    bytes: bytes.div_ceil(4),
                    maximum,
                }
            }
            (error, _) => error,
        })?;
    encoding::encode_x12_bytes(&text, encoding, maximum_bytes)
}

fn to_string_with_selected_options(
    schema: &SchemaNode,
    instance: &Instance,
    selected: OutputOptions<'_>,
    document_root: bool,
) -> Result<String, EdiFormatError> {
    let OutputOptions {
        separators,
        interchange_version,
        autocomplete,
        line_ending,
        maximum_bytes,
        output_encoding: _,
    } = selected;
    crate::refuse_json_tuple(schema)?;
    validate_instance_shape(schema, instance)?;
    let mut options = separators.write_options()?;
    if !line_ending.is_lf() && is_line_break_terminator(separators.segment) {
        return Err(EdiFormatError::InvalidX12Separators(
            "CRLF formatting requires a visible segment terminator".into(),
        ));
    }
    options.style = WriteStyle::Delimited {
        line_ending,
        maximum_bytes,
    };
    options.interchange_version = interchange_version
        .map(parse_interchange_version)
        .transpose()?;
    let options = if document_root {
        match find_document_instance(SchemaCursor::root(schema), instance, "ISA") {
            Some((isa, value)) => write_options_for_isa(isa, value, options)?,
            None => options,
        }
    } else {
        write_options(schema, instance, options)?
    };
    // IEA02 repeats ISA13, which is fixed-width only when the schema declares
    // a complete ISA; partial schemas keep both controls as supplied.
    let encode: fn(&str, &mut [String], &WriteOptions) -> Result<(), EdiFormatError> =
        if if document_root {
            SchemaCursor::root(schema).segments().any(|node| node.segment_id() == Some("ISA") && matches!(&node.schema.kind, SchemaKind::Group { children, .. } if children.len() == 16))
        } else {
            declares_complete_isa(schema)
        } {
            encode_envelope_controls
        } else {
            encode_isa_controls
        };
    // Completion consumes the mapped lexicals before physical encoding. Its
    // existing date/time/control normalization must run before width checks.
    if let Some(autocomplete) = autocomplete {
        if separators.release.is_none() {
            let mut completer = envelope::X12StreamCompleter::new(
                autocomplete.current_datetime,
                autocomplete.request_acknowledgement,
                autocomplete.transaction_set,
            )?;
            let mut out = String::with_capacity(4096);
            let mut stream_opts = options;
            let final_opts = options;
            let mut emit =
                |segment_id: &str, elements: &mut [String]| -> Result<(), EdiFormatError> {
                    encode(segment_id, elements, &final_opts)?;
                    serialize_segment(segment_id, elements, &final_opts, &mut out)
                };
            write_segments_with_sink_validated(
                schema,
                instance,
                &mut stream_opts,
                &mut |segment_id, elements, _| {
                    completer.push_segment(segment_id, elements, &mut emit)
                },
            )?;
            completer.finish(&mut emit)?;
            return Ok(out);
        }
        // Release-character escaping uses the legacy intermediate path so
        // escaped envelope lexicals (e.g. `10?:30?:00`) decode before completion.
        let intermediate = WriteOptions {
            style: WriteStyle::Delimited {
                line_ending: X12SegmentLineEnding::Lf,
                maximum_bytes: None,
            },
            ..options
        };
        let out = write_segments_with_encoding_validated(schema, instance, &intermediate, None)?;
        let (segments, _) = tokenize_with_component_separator(&out, Some(separators))?;
        let completed = envelope::x12(
            segments,
            autocomplete.current_datetime,
            autocomplete.request_acknowledgement,
            autocomplete.transaction_set,
        )?;
        return serialize_segments_with_encoding(&completed, &options, Some(encode));
    }
    write_segments_with_encoding_validated(schema, instance, &options, Some(encode))
}

/// Encodes fixed-width interchange controls immediately before a segment is
/// written: the complete ISA and the IEA02 copy of its nine-digit ISA13.
fn encode_envelope_controls(
    segment: &str,
    elements: &mut [String],
    syntax: &WriteOptions,
) -> Result<(), EdiFormatError> {
    match segment {
        "ISA" => encode_complete_isa(elements, syntax),
        "IEA" => {
            pad_interchange_trailer_control(elements);
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Encodes only the complete ISA when the schema's ISA is partial.
fn encode_isa_controls(
    segment: &str,
    elements: &mut [String],
    syntax: &WriteOptions,
) -> Result<(), EdiFormatError> {
    match segment {
        "ISA" => encode_complete_isa(elements, syntax),
        _ => Ok(()),
    }
}

/// Whether the schema declares an ISA segment with all 16 elements.
fn declares_complete_isa(schema: &SchemaNode) -> bool {
    let SchemaKind::Group { children, .. } = &schema.kind else {
        return false;
    };
    (schema.name == "ISA" && children.len() == 16) || children.iter().any(declares_complete_isa)
}

/// IEA02 repeats the fixed nine-digit ISA13 control. A numeric control,
/// including a typed number whose leading zeros were not retained, is
/// zero-padded to nine digits exactly as completion pads ISA13. Other text
/// remains supplied data.
fn pad_interchange_trailer_control(elements: &mut [String]) {
    if let Some(control) = elements.get_mut(1)
        && (1..9).contains(&control.len())
        && control.bytes().all(|byte| byte.is_ascii_digit())
    {
        *control = format!("{control:0>9}");
    }
}

/// Encodes a complete ISA's fixed ASCII positions. Partial schemas retain
/// their existing positional serialization; controls are never synthesized.
fn encode_complete_isa(
    elements: &mut [String],
    syntax: &WriteOptions,
) -> Result<(), EdiFormatError> {
    if elements.len() != 16 {
        return Ok(());
    }
    if !syntax.element.is_ascii()
        || !syntax.component.is_ascii()
        || !syntax.terminator.is_ascii()
        || syntax.repetition.is_some_and(|value| !value.is_ascii())
    {
        return Err(EdiFormatError::InvalidX12Separators(
            "complete ISA encoding requires ASCII syntax separators".into(),
        ));
    }
    let widths = [2, 10, 2, 10, 2, 15, 2, 15, 6, 4, 1, 5, 9, 1, 1, 1];
    for (index, (value, width)) in elements.iter_mut().zip(widths).enumerate() {
        let invalid_text = value.bytes().any(|byte| !(b' '..=b'~').contains(&byte))
            || value.chars().any(|character| {
                character == syntax.element
                    || character == syntax.terminator
                    || Some(character) == syntax.release
                    || (index != 15 && character == syntax.component)
                    || (index != 10 && Some(character) == syntax.repetition)
            });
        let padded = matches!(index, 1 | 3 | 5 | 7);
        if invalid_text || value.len() > width || (!padded && value.len() != width) {
            return Err(EdiFormatError::InvalidEnvelopeElement {
                element: format!("ISA{:02}", index + 1),
                value: value.clone(),
                reason: "fixed-width ISA fields require printable ASCII without reserved syntax; text fields may be space-padded and other fields must have their exact width",
            });
        }
        if padded {
            value.extend(std::iter::repeat_n(' ', width - value.len()));
        }
    }
    Ok(())
}

fn parse_interchange_version(value: &str) -> Result<[u8; 5], EdiFormatError> {
    value
        .as_bytes()
        .try_into()
        .ok()
        .filter(|value: &&[u8; 5]| value.iter().all(u8::is_ascii_digit))
        .copied()
        .ok_or_else(|| EdiFormatError::InvalidEnvelopeElement {
            element: "ISA12".to_string(),
            value: value.to_string(),
            reason: "configured interchange version must contain exactly five ASCII digits",
        })
}

fn write_options(
    schema: &SchemaNode,
    instance: &Instance,
    options: WriteOptions,
) -> Result<WriteOptions, EdiFormatError> {
    let Some((isa_schema, isa_instance)) = find_schema_instance(schema, instance, "ISA") else {
        return Ok(options);
    };
    write_options_for_isa(isa_schema, isa_instance, options)
}

fn write_options_for_isa(
    isa_schema: &SchemaNode,
    isa_instance: &Instance,
    mut options: WriteOptions,
) -> Result<WriteOptions, EdiFormatError> {
    let isa11_schema = isa_element(isa_schema, 10);
    let isa12_schema = isa_element(isa_schema, 11);
    let isa11 = isa11_schema
        .and_then(|element| envelope_value(isa_instance, element))
        .unwrap_or_default();
    let instance_isa12 = isa12_schema
        .and_then(|element| envelope_value(isa_instance, element))
        .unwrap_or_default();
    let configured_isa12 = options
        .interchange_version
        .map(|value| String::from_utf8_lossy(&value).into_owned());
    if !instance_isa12.is_empty()
        && let Some(configured) = configured_isa12.as_deref()
        && instance_isa12 != configured
    {
        return Err(EdiFormatError::InvalidEnvelopeElement {
            element: isa12_schema.map_or_else(|| "ISA12".into(), |element| element.name.clone()),
            value: instance_isa12.to_string(),
            reason: "value does not match the configured interchange version",
        });
    }
    let isa12 = if instance_isa12.is_empty() {
        configured_isa12.as_deref().unwrap_or_default()
    } else {
        instance_isa12
    };

    if isa12.len() != 5 || !isa12.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(EdiFormatError::InvalidEnvelopeElement {
            element: isa12_schema.map_or_else(|| "ISA12".into(), |element| element.name.clone()),
            value: isa12.to_string(),
            reason: "expected a five-digit X12 version such as 00401 or 00501",
        });
    }

    if isa12 < FIRST_REPETITION_VERSION {
        if isa11.is_empty() || !isa11.chars().all(char::is_alphanumeric) {
            return Err(EdiFormatError::InvalidEnvelopeElement {
                element: isa11_schema
                    .map_or_else(|| "ISA11".into(), |element| element.name.clone()),
                value: isa11.to_string(),
                reason: "envelopes before 00402 require an alphanumeric standards identifier",
            });
        }
        options.repetition = None;
    } else {
        let expected = options.repetition.ok_or_else(|| {
            EdiFormatError::InvalidX12Separators(
                "00402 and newer envelopes require a repetition separator".to_string(),
            )
        })?;
        let mut characters = isa11.chars();
        let valid_separator = isa11.is_empty()
            || (characters
                .next()
                .is_some_and(|found| found == expected && !found.is_alphanumeric())
                && characters.next().is_none());
        if !valid_separator {
            return Err(EdiFormatError::EnvelopeSeparatorMismatch {
                element: isa11_schema
                    .map_or_else(|| "ISA11".into(), |element| element.name.clone()),
                expected,
                found: isa11.to_string(),
            });
        }
    }
    Ok(options)
}

fn find_document_instance<'a>(
    node: SchemaCursor<'a>,
    instance: &'a Instance,
    id: &str,
) -> Option<(&'a SchemaNode, &'a Instance)> {
    let instance = match instance {
        Instance::Repeated(items) => items.first()?,
        other => other,
    };
    if node.segment_id().is_some() {
        return (node.segment_id() == Some(id)).then_some((node.schema, instance));
    }
    if !matches!(node.role, SchemaRole::Root | SchemaRole::Container) {
        return None;
    }
    node.children().find_map(|child| {
        instance
            .field(&child.schema.name)
            .and_then(|value| find_document_instance(child, value, id))
    })
}

fn find_schema_instance<'a>(
    schema: &'a SchemaNode,
    instance: &'a Instance,
    name: &str,
) -> Option<(&'a SchemaNode, &'a Instance)> {
    let instance = match instance {
        Instance::Repeated(items) => items.first()?,
        other => other,
    };
    if schema.name == name {
        return Some((schema, instance));
    }
    let SchemaKind::Group { children, .. } = &schema.kind else {
        return None;
    };
    children.iter().find_map(|child| {
        instance
            .field(&child.name)
            .and_then(|child_instance| find_schema_instance(child, child_instance, name))
    })
}

fn isa_element(schema: &SchemaNode, index: usize) -> Option<&SchemaNode> {
    match &schema.kind {
        SchemaKind::Group { children, .. } => children.get(index),
        SchemaKind::Scalar { .. } | SchemaKind::ScalarUnion { .. } => None,
    }
}

fn envelope_value<'a>(isa: &'a Instance, schema: &'a SchemaNode) -> Option<&'a str> {
    isa.field(&schema.name)
        .and_then(Instance::as_scalar)
        .and_then(|value| match value {
            Value::String(text) if !text.is_empty() => Some(text.as_str()),
            _ => None,
        })
        .or(schema.fixed.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::ScalarType;

    fn segment(name: &str, elements: &[(&str, ScalarType)]) -> SchemaNode {
        SchemaNode::group(
            name,
            elements
                .iter()
                .map(|(n, ty)| SchemaNode::scalar(*n, *ty))
                .collect(),
        )
    }

    fn write_temp(name: &str, contents: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("ferrule_x12_{name}_{}", std::process::id()));
        std::fs::write(&path, contents).unwrap();
        path
    }

    fn set_scalar(instance: &mut Instance, segment: &str, element: &str, value: &str) {
        let Instance::Group(fields) = instance else {
            panic!("test interchange is a group");
        };
        let (_, segment) = fields.iter_mut().find(|(name, _)| name == segment).unwrap();
        let Instance::Group(fields) = segment else {
            panic!("test segment is a group");
        };
        let (_, element) = fields.iter_mut().find(|(name, _)| name == element).unwrap();
        *element = Instance::Scalar(Value::String(value.into()));
    }

    const PO_850: &str = "\
ISA*00*          *00*          *ZZ*SENDERID       *ZZ*RECEIVERID     *260702*1200*U*00401*000000001*0*P*:~
GS*PO*SENDERID*RECEIVERID*20260702*1200*1*X*004010~
ST*850*0001~
BEG*00*SA*PO12345~
PO1*1*10*EA*7.99~
PID*F***HAMMER~
PO1*2*4*EA*3.49~
SE*6*0001~
GE*1*1~
IEA*1*000000001~
";

    const CUSTOM_PO_850: &str = "\
ISA+00+          +00+          +ZZ+SENDERID       +ZZ+RECEIVERID     +260702+1200+!+00501+000000001+0+P+:'
GS+PO+SENDERID+RECEIVERID+20260702+1200+1+X+005010'
ST+850+0001'
BEG+00+SA+PO12345'
PO1+1+10+EA+7.99'
PID+F+++HAMMER'
PO1+2+4+EA+3.49'
SE+6+0001'
GE+1+1'
IEA+1+000000001'
";

    const CUSTOM_SEPARATORS: Separators = Separators {
        element: '+',
        component: ':',
        segment: '\'',
        repetition: Some('!'),
        release: Some('?'),
    };

    /// ISA must declare all 16 elements if the schema is ever used to
    /// *write* X12 -- separator discovery on re-read depends on them.
    fn isa_segment() -> SchemaNode {
        let elements: Vec<(String, ScalarType)> = (1..=16)
            .map(|i| (format!("{i:02}"), ScalarType::String))
            .collect();
        SchemaNode::group(
            "ISA",
            elements
                .into_iter()
                .map(|(n, ty)| SchemaNode::scalar(n, ty))
                .collect(),
        )
    }

    fn descriptively_named_isa_segment() -> SchemaNode {
        let names = [
            "authorization_qualifier",
            "authorization_information",
            "security_qualifier",
            "security_information",
            "sender_qualifier",
            "sender_id",
            "receiver_qualifier",
            "receiver_id",
            "date",
            "time",
            "standards_or_repetition",
            "version",
            "control_number",
            "acknowledgement_requested",
            "usage_indicator",
            "component_separator",
        ];
        SchemaNode::group(
            "ISA",
            names
                .into_iter()
                .map(|name| SchemaNode::scalar(name, ScalarType::String))
                .collect(),
        )
    }

    fn po_schema() -> SchemaNode {
        SchemaNode::group(
            "X12",
            vec![
                isa_segment(),
                segment("GS", &[]),
                segment("ST", &[("01", ScalarType::String)]),
                segment(
                    "BEG",
                    &[
                        ("01", ScalarType::String),
                        ("02", ScalarType::String),
                        ("03", ScalarType::String),
                    ],
                ),
                SchemaNode::group(
                    "Item",
                    vec![
                        segment(
                            "PO1",
                            &[
                                ("01", ScalarType::Int),
                                ("02", ScalarType::Int),
                                ("03", ScalarType::String),
                                ("04", ScalarType::Float),
                            ],
                        ),
                        segment(
                            "PID",
                            &[
                                ("01", ScalarType::String),
                                ("02", ScalarType::String),
                                ("03", ScalarType::String),
                                ("04", ScalarType::String),
                            ],
                        )
                        .repeating(),
                    ],
                )
                .repeating(),
                segment("SE", &[]),
                segment("GE", &[]),
                segment("IEA", &[]),
            ],
        )
    }

    #[test]
    fn configured_separators_escape_data_and_complete_isa_syntax() {
        let source = write_temp("custom_separators_src", CUSTOM_PO_850);
        let mut instance =
            read_with_separators(&source, &po_schema(), false, Some(CUSTOM_SEPARATORS)).unwrap();
        std::fs::remove_file(source).unwrap();
        set_scalar(&mut instance, "ISA", "11", "");
        set_scalar(&mut instance, "ISA", "12", "");
        set_scalar(&mut instance, "ISA", "16", "");
        set_scalar(&mut instance, "BEG", "03", "A+B:C!D'E?F");

        let output = std::env::temp_dir().join(format!(
            "ferrule_x12_custom_separators_out_{}.edi",
            std::process::id()
        ));
        write_with_syntax(
            &output,
            &po_schema(),
            &instance,
            CUSTOM_SEPARATORS,
            Some("00501"),
        )
        .unwrap();
        let encoded = std::fs::read_to_string(&output).unwrap();
        assert!(encoded.starts_with("ISA+"));
        assert!(encoded.contains("+!+00501+"));
        assert!(encoded.contains("+P+:'"));
        assert!(encoded.contains("BEG+00+SA+A?+B?:C?!D?'E??F'"));

        let decoded =
            read_with_separators(&output, &po_schema(), false, Some(CUSTOM_SEPARATORS)).unwrap();
        std::fs::remove_file(output).unwrap();
        set_scalar(&mut instance, "ISA", "11", "!");
        set_scalar(&mut instance, "ISA", "12", "00501");
        set_scalar(&mut instance, "ISA", "16", ":");
        assert_eq!(decoded, instance);
    }

    #[test]
    fn tokenize_discovers_separators_from_isa() {
        // Nonstandard separators: `|` for elements, `>` component, `!` terminator.
        let text = "ISA|00|          |00|          |ZZ|S              |ZZ|R              |260702|1200|U|00401|000000001|0|P|>!ST|850|0001!SV3|AD>D4342!";
        let segments = tokenize(text).unwrap();
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].id, "ISA");
        // ISA16 must survive as the raw component-separator character.
        assert_eq!(segments[0].elements[15], vec![vec![">"]]);
        assert_eq!(
            segments[1].elements,
            vec![vec![vec!["850"]], vec![vec!["0001"]]]
        );
        // Composite element split on the discovered component separator.
        assert_eq!(segments[2].elements, vec![vec![vec!["AD", "D4342"]]]);
    }

    /// A 5010-style ISA11 (`^`) splits element repeats; a 4010-style ISA11
    /// (`U`, the standards identifier) must not.
    #[test]
    fn tokenize_discovers_the_repetition_separator() {
        let with_rep = "ISA*00*          *00*          *ZZ*S              *ZZ*R              *110530*1549*^*00501*000000001*1*P*:~EB*1**1^33^35~";
        let segments = tokenize(with_rep).unwrap();
        assert_eq!(
            segments[1].elements[2],
            vec![vec!["1"], vec!["33"], vec!["35"]]
        );

        let without_rep = "ISA*00*          *00*          *ZZ*S              *ZZ*R              *260702*1200*U*00401*000000001*0*P*:~EB*1**1^33^35~";
        let segments = tokenize(without_rep).unwrap();
        assert_eq!(segments[1].elements[2], vec![vec!["1^33^35"]]);
    }

    #[test]
    fn tokenize_keeps_every_interchange_header_unsplit() {
        let isa = "ISA*00*          *00*          *ZZ*S              *ZZ*R              *110530*1549*^*00501*000000001*1*P*:~";
        let text = format!("{isa}EB*1**1^33^35~IEA*0*000000001~{isa}EB*2**4^5~");
        let segments = tokenize(&text).unwrap();
        let headers = segments
            .iter()
            .filter(|segment| segment.id == "ISA")
            .collect::<Vec<_>>();
        assert_eq!(headers.len(), 2);
        for header in headers {
            assert_eq!(header.elements.len(), 16);
            assert_eq!(header.elements[10], vec![vec!["^"]]);
            assert_eq!(header.elements[15], vec![vec![":"]]);
        }
        assert_eq!(segments[4].elements[2], vec![vec!["4"], vec!["5"]]);
    }

    #[test]
    fn tokenize_rejects_isa11_values_that_contradict_isa12() {
        let legacy_with_separator = "ISA*00*          *00*          *ZZ*S              *ZZ*R              *260702*1200*^*00401*000000001*0*P*:~";
        let modern_with_identifier = "ISA*00*          *00*          *ZZ*S              *ZZ*R              *260702*1200*U*00501*000000001*0*P*:~";

        for text in [legacy_with_separator, modern_with_identifier] {
            assert!(matches!(
                tokenize(text),
                Err(EdiFormatError::InvalidEnvelopeElement { ref element, .. })
                    if element == "ISA11"
            ));
        }
    }

    #[test]
    fn trailing_element_spaces_survive_formatting_whitespace_and_roundtrip() {
        let text = PO_850.replace("PO12345~", "PO12345   ~");
        let path = write_temp("trailing_spaces", &text);
        let instance = read(&path, &po_schema(), false).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            instance
                .field("BEG")
                .and_then(|segment| segment.field("03"))
                .and_then(Instance::as_scalar),
            Some(&Value::String("PO12345   ".into()))
        );

        let out_path = std::env::temp_dir().join(format!(
            "ferrule_x12_trailing_spaces_out_{}.edi",
            std::process::id()
        ));
        write(&out_path, &po_schema(), &instance).unwrap();
        let read_back = read(&out_path, &po_schema(), false).unwrap();
        std::fs::remove_file(&out_path).unwrap();
        assert_eq!(read_back, instance);
    }

    /// A schema element child marked `repeating` reads every repeat --
    /// the HIPAA 271 pattern (EB03 service type codes).
    #[test]
    fn repeating_element_reads_all_repeats_and_roundtrips() {
        let text = "ISA*00*          *00*          *ZZ*S              *ZZ*R              *110530*1549*^*00501*000000001*1*P*:~EB*1**1^33^35~";
        let schema = SchemaNode::group(
            "X12",
            vec![
                descriptively_named_isa_segment(),
                SchemaNode::group(
                    "EB",
                    vec![
                        SchemaNode::scalar("01", ScalarType::String),
                        SchemaNode::scalar("02", ScalarType::String),
                        SchemaNode::scalar("03", ScalarType::Int).repeating(),
                    ],
                ),
            ],
        );

        let path = write_temp("repeats", text);
        let instance = read(&path, &schema, false).unwrap();
        std::fs::remove_file(&path).unwrap();

        let codes = instance
            .field("EB")
            .and_then(|eb| eb.field("03"))
            .and_then(Instance::as_repeated)
            .unwrap();
        assert_eq!(
            codes,
            &[
                Instance::Scalar(Value::Int(1)),
                Instance::Scalar(Value::Int(33)),
                Instance::Scalar(Value::Int(35)),
            ]
        );

        let out_path = std::env::temp_dir().join(format!(
            "ferrule_x12_repeats_out_{}.edi",
            std::process::id()
        ));
        write(&out_path, &schema, &instance).unwrap();
        let read_back = read(&out_path, &schema, false).unwrap();
        std::fs::remove_file(&out_path).unwrap();
        assert_eq!(read_back, instance);
    }

    #[test]
    fn legacy_4010_envelopes_reject_repeating_elements_on_write() {
        let text = "ISA*00*          *00*          *ZZ*S              *ZZ*R              *260702*1200*U*00401*000000001*0*P*:~EB*1**33~";
        let schema = SchemaNode::group(
            "X12",
            vec![
                descriptively_named_isa_segment(),
                SchemaNode::group(
                    "EB",
                    vec![
                        SchemaNode::scalar("01", ScalarType::String),
                        SchemaNode::scalar("02", ScalarType::String),
                        SchemaNode::scalar("03", ScalarType::Int).repeating(),
                    ],
                ),
            ],
        );
        let path = write_temp("legacy_repeats", text);
        let instance = read(&path, &schema, false).unwrap();
        std::fs::remove_file(&path).unwrap();
        let out_path = std::env::temp_dir().join(format!(
            "ferrule_x12_legacy_repeats_out_{}.edi",
            std::process::id()
        ));

        let error = write(&out_path, &schema, &instance).unwrap_err();
        assert!(matches!(
            error,
            EdiFormatError::UnsupportedSchema(ref message)
                if message.contains("this dialect has no repetition separator")
        ));
        assert!(!out_path.exists());
    }

    #[test]
    fn reads_loops_with_typed_elements_and_empty_optionals() {
        let path = write_temp("read", PO_850);
        let instance = read(&path, &po_schema(), false).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(
            instance
                .field("BEG")
                .and_then(|beg| beg.field("03"))
                .and_then(Instance::as_scalar),
            Some(&Value::String("PO12345".into()))
        );

        let items = instance
            .field("Item")
            .and_then(Instance::as_repeated)
            .unwrap();
        assert_eq!(items.len(), 2);

        let po1 = items[0].field("PO1").unwrap();
        assert_eq!(
            po1.field("02").and_then(Instance::as_scalar),
            Some(&Value::Int(10))
        );
        assert_eq!(
            po1.field("04").and_then(Instance::as_scalar),
            Some(&Value::Float(7.99))
        );

        let pids = items[0]
            .field("PID")
            .and_then(Instance::as_repeated)
            .unwrap();
        // PID*F***HAMMER: elements 2 and 3 are empty -> Null.
        assert_eq!(
            pids[0].field("02").and_then(Instance::as_scalar),
            Some(&Value::Null)
        );
        assert_eq!(
            pids[0].field("04").and_then(Instance::as_scalar),
            Some(&Value::String("HAMMER".into()))
        );

        // The second item has no PID at all -> empty loop.
        assert_eq!(items[1].field("PID"), Some(&Instance::Repeated(vec![])));
    }

    /// An 837-style claim line: `SV3*AD:D4342:::::desc*150~` -- element 1
    /// is a composite (schema group), element 2 a plain scalar, and a
    /// scalar declaration of a composite element captures its raw text.
    #[test]
    fn reads_composite_elements() {
        let text = "\
ISA*00*          *00*          *ZZ*S              *ZZ*R              *110530*1549*^*00501*000000001*1*P*:~
SV3*AD:D4342:::::One quadrant*150~
SV3*AD:D4341*450~
";
        let schema = SchemaNode::group(
            "X12",
            vec![
                segment("ISA", &[]),
                SchemaNode::group(
                    "SV3",
                    vec![
                        SchemaNode::group(
                            "01",
                            vec![
                                SchemaNode::scalar("qualifier", ScalarType::String),
                                SchemaNode::scalar("code", ScalarType::String),
                                SchemaNode::scalar("c3", ScalarType::String),
                                SchemaNode::scalar("c4", ScalarType::String),
                                SchemaNode::scalar("c5", ScalarType::String),
                                SchemaNode::scalar("c6", ScalarType::String),
                                SchemaNode::scalar("description", ScalarType::String),
                            ],
                        ),
                        SchemaNode::scalar("02", ScalarType::Float),
                    ],
                )
                .repeating(),
            ],
        );

        let path = write_temp("composite", text);
        let instance = read(&path, &schema, false).unwrap();
        std::fs::remove_file(&path).unwrap();

        let claims = instance
            .field("SV3")
            .and_then(Instance::as_repeated)
            .unwrap();
        let first = claims[0].field("01").unwrap();
        assert_eq!(
            first.field("code").and_then(Instance::as_scalar),
            Some(&Value::String("D4342".into()))
        );
        assert_eq!(
            first.field("description").and_then(Instance::as_scalar),
            Some(&Value::String("One quadrant".into()))
        );
        assert_eq!(
            claims[0].field("02").and_then(Instance::as_scalar),
            Some(&Value::Float(150.0))
        );
        // Second SV3's composite only has 2 of 7 components -> rest Null.
        assert_eq!(
            claims[1]
                .field("01")
                .unwrap()
                .field("description")
                .and_then(Instance::as_scalar),
            Some(&Value::Null)
        );
    }

    #[test]
    fn scalar_composites_preserve_the_discovered_separator() {
        let text = "ISA|00|          |00|          |ZZ|S              |ZZ|R              |260702|1200|U|00401|000000001|0|P|>!NTE|A>B!";
        let schema = SchemaNode::group(
            "X12",
            vec![
                segment("ISA", &[]),
                segment("NTE", &[("01", ScalarType::String)]),
            ],
        );

        let path = write_temp("custom_component_scalar", text);
        let instance = read(&path, &schema, false).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(
            instance
                .field("NTE")
                .and_then(|segment| segment.field("01"))
                .and_then(Instance::as_scalar),
            Some(&Value::String("A>B".into()))
        );
    }

    #[test]
    fn unexpected_segment_is_reported_with_position() {
        let text = PO_850.replace("SE*6*0001~\n", "");
        let path = write_temp("missing_se", &text);
        let err = read(&path, &po_schema(), false).unwrap_err();
        std::fs::remove_file(&path).unwrap();
        assert!(
            matches!(err, EdiFormatError::UnexpectedSegment { ref expected, ref found, .. }
                if expected == "SE" && found == "GE")
        );
    }

    #[test]
    fn write_then_read_roundtrips() {
        let path = write_temp("roundtrip_src", PO_850);
        let instance = read(&path, &po_schema(), false).unwrap();
        std::fs::remove_file(&path).unwrap();

        let out_path = std::env::temp_dir().join(format!(
            "ferrule_x12_roundtrip_out_{}.edi",
            std::process::id()
        ));
        write(&out_path, &po_schema(), &instance).unwrap();
        let read_back = read(&out_path, &po_schema(), false).unwrap();
        std::fs::remove_file(&out_path).unwrap();

        assert_eq!(read_back, instance);
    }

    #[test]
    fn writer_validates_shape_before_inspecting_envelope_values() {
        let path = std::env::temp_dir().join(format!(
            "ferrule_x12_invalid_shape_out_{}.edi",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);

        assert!(matches!(
            write(&path, &po_schema(), &Instance::Scalar(Value::Null)),
            Err(EdiFormatError::InstanceShape {
                ref name,
                expected: "a group",
                got: "a scalar",
            }) if name == "X12"
        ));
        assert!(!path.exists());
    }

    #[test]
    fn fixed_envelope_conflicts_precede_separator_inference() {
        let isa_elements = (1..=16)
            .map(|index| {
                if index == 12 {
                    SchemaNode::scalar_fixed(index.to_string(), ScalarType::String, "00401")
                } else {
                    SchemaNode::scalar(index.to_string(), ScalarType::String)
                }
            })
            .collect();
        let schema = SchemaNode::group("X12", vec![SchemaNode::group("ISA", isa_elements)]);
        let instance = Instance::Group(
            (vec![(
                "ISA".into(),
                Instance::Group(
                    (vec![
                        ("11".into(), Instance::Scalar(Value::String("U".into()))),
                        ("12".into(), Instance::Scalar(Value::String("00501".into()))),
                    ])
                    .into(),
                ),
            )])
            .into(),
        );
        let path = std::env::temp_dir().join(format!(
            "ferrule_x12_fixed_envelope_conflict_{}.edi",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);

        assert!(matches!(
            write(&path, &schema, &instance),
            Err(EdiFormatError::FixedValueMismatch {
                ref element,
                ref expected,
                ref found,
            }) if element == "12" && expected == "00401" && found == "00501"
        ));
        assert!(!path.exists());
    }

    #[test]
    fn writing_reserved_delimiters_without_a_release_character_is_rejected() {
        let text = PO_850.replace("*U*00401*", "*^*00501*");
        let path = write_temp("reserved_src", &text);
        let instance = read(&path, &po_schema(), false).unwrap();
        std::fs::remove_file(&path).unwrap();
        let out_path = std::env::temp_dir().join(format!(
            "ferrule_x12_reserved_out_{}.edi",
            std::process::id()
        ));

        for delimiter in ['*', ':', '^', '~'] {
            let mut invalid = instance.clone();
            set_scalar(&mut invalid, "BEG", "03", &format!("A{delimiter}B"));
            let error = write(&out_path, &po_schema(), &invalid).unwrap_err();
            assert!(matches!(
                error,
                EdiFormatError::UnescapableDelimiter {
                    ref element,
                    delimiter: found,
                } if element == "03" && found == delimiter
            ));
        }
        assert!(!out_path.exists());
    }

    #[test]
    fn isa_separator_declarations_must_match_writer_options() {
        let path = write_temp("separator_mismatch_src", PO_850);
        let instance = read(&path, &po_schema(), false).unwrap();
        std::fs::remove_file(&path).unwrap();
        let out_path = std::env::temp_dir().join(format!(
            "ferrule_x12_separator_mismatch_out_{}.edi",
            std::process::id()
        ));

        let mut component_mismatch = instance.clone();
        set_scalar(&mut component_mismatch, "ISA", "16", ">");
        let error = write(&out_path, &po_schema(), &component_mismatch).unwrap_err();
        assert!(matches!(
            error,
            EdiFormatError::EnvelopeSeparatorMismatch {
                ref element,
                expected: ':',
                ref found,
            } if element == "16" && found == ">"
        ));

        let mut repetition_mismatch = instance;
        set_scalar(&mut repetition_mismatch, "ISA", "12", "00501");
        set_scalar(&mut repetition_mismatch, "ISA", "11", "!");
        let error = write(&out_path, &po_schema(), &repetition_mismatch).unwrap_err();
        assert!(matches!(
            error,
            EdiFormatError::EnvelopeSeparatorMismatch {
                ref element,
                expected: '^',
                ref found,
            } if element == "11" && found == "!"
        ));
        assert!(!out_path.exists());
    }

    #[test]
    fn isa12_version_selects_legacy_or_repetition_mode() {
        let path = write_temp("version_mode_src", PO_850);
        let instance = read(&path, &po_schema(), false).unwrap();
        std::fs::remove_file(&path).unwrap();
        let out_path = std::env::temp_dir().join(format!(
            "ferrule_x12_version_mode_out_{}.edi",
            std::process::id()
        ));

        let mut modern_with_legacy_isa11 = instance.clone();
        set_scalar(&mut modern_with_legacy_isa11, "ISA", "12", "00501");
        let error = write(&out_path, &po_schema(), &modern_with_legacy_isa11).unwrap_err();
        assert!(matches!(
            error,
            EdiFormatError::EnvelopeSeparatorMismatch {
                ref element,
                expected: '^',
                ref found,
            } if element == "11" && found == "U"
        ));

        let mut empty_legacy_isa11 = instance;
        set_scalar(&mut empty_legacy_isa11, "ISA", "11", "");
        let error = write(&out_path, &po_schema(), &empty_legacy_isa11).unwrap_err();
        assert!(matches!(
            error,
            EdiFormatError::InvalidEnvelopeElement {
                ref element,
                ref value,
                ..
            } if element == "11" && value.is_empty()
        ));
        assert!(!out_path.exists());
    }

    /// The HIPAA pattern: sibling loops both triggered by `HL`, told apart
    /// only by a `fixed` qualifier on `HL03` (20 = billing provider, 22 =
    /// subscriber), and repeated `NM1` segments told apart by `NM101`.
    #[test]
    fn fixed_qualifiers_disambiguate_shared_triggers() {
        let text = "\
ISA*00*          *00*          *ZZ*S              *ZZ*R              *110530*1549*^*00501*000000001*1*P*:~
HL*1**20*1~
NM1*85*1*MOLAR*SARA~
HL*2*1*22*0~
NM1*IL*1*PATIENT*PAT~
NM1*PR*2*ACME DENTAL~
HL*3*1*22*0~
NM1*IL*1*OTHER*OLIVER~
IEA*1*000000001~
";
        let hl = |qualifier: &str| {
            SchemaNode::group(
                "HL",
                vec![
                    SchemaNode::scalar("01", ScalarType::Int),
                    SchemaNode::scalar("02", ScalarType::String),
                    SchemaNode::scalar_fixed("03", ScalarType::String, qualifier),
                ],
            )
        };
        let nm1 = |qualifier: &str| {
            SchemaNode::group(
                "NM1",
                vec![
                    SchemaNode::scalar_fixed("01", ScalarType::String, qualifier),
                    SchemaNode::scalar("02", ScalarType::String),
                    SchemaNode::scalar("03", ScalarType::String),
                ],
            )
        };
        let schema = SchemaNode::group(
            "X12",
            vec![
                segment("ISA", &[]),
                SchemaNode::group("Provider", vec![hl("20"), nm1("85")]),
                SchemaNode::group(
                    "Subscriber",
                    vec![
                        hl("22"),
                        SchemaNode::group("Patient", vec![nm1("IL")]),
                        SchemaNode::group("Payer", vec![nm1("PR")]).repeating(),
                    ],
                )
                .repeating(),
                segment("IEA", &[]),
            ],
        );

        let path = write_temp("qualifiers", text);
        let instance = read(&path, &schema, false).unwrap();
        std::fs::remove_file(&path).unwrap();

        let last_name = |group: &Instance, container: &str| {
            group
                .field(container)
                .and_then(|c| c.field("NM1"))
                .and_then(|n| n.field("03"))
                .and_then(Instance::as_scalar)
                .cloned()
        };

        assert_eq!(
            instance
                .field("Provider")
                .and_then(|p| p.field("NM1"))
                .and_then(|n| n.field("03"))
                .and_then(Instance::as_scalar),
            Some(&Value::String("MOLAR".into()))
        );
        let subscribers = instance
            .field("Subscriber")
            .and_then(Instance::as_repeated)
            .unwrap();
        assert_eq!(subscribers.len(), 2);
        assert_eq!(
            last_name(&subscribers[0], "Patient"),
            Some(Value::String("PATIENT".into()))
        );
        // The first subscriber has a payer NM1, the second doesn't.
        assert_eq!(
            subscribers[0]
                .field("Payer")
                .and_then(Instance::as_repeated)
                .map(<[Instance]>::len),
            Some(1)
        );
        assert_eq!(
            subscribers[1]
                .field("Payer")
                .and_then(Instance::as_repeated)
                .map(<[Instance]>::len),
            Some(0)
        );
        assert_eq!(
            last_name(&subscribers[1], "Patient"),
            Some(Value::String("OTHER".into()))
        );
    }

    /// A `fixed` mismatch on a required segment is a positioned error that
    /// names the constraint.
    #[test]
    fn fixed_mismatch_is_reported_with_the_constraint() {
        let text = "\
ISA*00*          *00*          *ZZ*S              *ZZ*R              *110530*1549*^*00501*000000001*1*P*:~
HL*1**99*1~
IEA*1*000000001~
";
        let schema = SchemaNode::group(
            "X12",
            vec![
                segment("ISA", &[]),
                SchemaNode::group(
                    "HL",
                    vec![
                        SchemaNode::scalar("01", ScalarType::Int),
                        SchemaNode::scalar("02", ScalarType::String),
                        SchemaNode::scalar_fixed("03", ScalarType::String, "20"),
                    ],
                ),
                segment("IEA", &[]),
            ],
        );
        let path = write_temp("fixed_mismatch", text);
        let err = read(&path, &schema, false).unwrap_err();
        std::fs::remove_file(&path).unwrap();
        assert!(
            matches!(err, EdiFormatError::UnexpectedSegment { ref expected, ref found, .. }
                if expected == "HL(03=20)" && found == "HL")
        );
    }

    /// Lenient mode: the schema declares only the segments it cares about;
    /// everything else (GS, BHT, PER, N3, N4, trailing envelope) is
    /// skipped -- but only segments matching no current or upcoming
    /// expectation, so declared loops and their next iterations are never
    /// swallowed.
    #[test]
    fn lenient_mode_skips_unmentioned_segments() {
        let text = "\
ISA*00*          *00*          *ZZ*S              *ZZ*R              *110530*1549*^*00501*000000001*1*P*:~
GS*HC*S*R*20110530*1549*1*X*005010~
ST*837*0001~
BHT*0019*00*0123*20110530*1549*CH~
NM1*41*2*CLEARINGHOUSE~
PER*IC*JERRY~
HL*1**20*1~
NM1*85*1*DOE*MEGAN~
N3*123 TOOTH DRIVE~
N4*MIAMI*FL*33411~
HL*2*1*22*0~
NM1*IL*1*SMITH*JANE~
N3*236 N MAIN STREET~
CLM*SMITH878*1250~
LX*1~
SV3*AD:D4342*150~
LX*2~
SV3*AD:D4341*450~
SE*18*0001~
GE*1*1~
IEA*1*000000001~
";
        // Only ISA, the two qualifier-split NM1s, CLM, and the LX/SV3
        // service lines are declared.
        let nm1 = |qualifier: &str| {
            SchemaNode::group(
                "NM1",
                vec![
                    SchemaNode::scalar_fixed("01", ScalarType::String, qualifier),
                    SchemaNode::scalar("02", ScalarType::String),
                    SchemaNode::scalar("03", ScalarType::String),
                ],
            )
        };
        let schema = SchemaNode::group(
            "X12",
            vec![
                segment("ISA", &[]),
                SchemaNode::group("Provider", vec![nm1("85")]),
                SchemaNode::group(
                    "Subscriber",
                    vec![
                        nm1("IL"),
                        segment("CLM", &[("01", ScalarType::String)]),
                        SchemaNode::group(
                            "ServiceLine",
                            vec![
                                segment("LX", &[("01", ScalarType::Int)]),
                                segment(
                                    "SV3",
                                    &[("01", ScalarType::String), ("02", ScalarType::Float)],
                                ),
                            ],
                        )
                        .repeating(),
                    ],
                )
                .repeating(),
            ],
        );

        let path = write_temp("lenient", text);
        // Strict mode must reject the same schema/file pair.
        assert!(read(&path, &schema, false).is_err());
        let instance = read(&path, &schema, true).unwrap();
        std::fs::remove_file(&path).unwrap();

        assert_eq!(
            instance
                .field("Provider")
                .and_then(|p| p.field("NM1"))
                .and_then(|n| n.field("03"))
                .and_then(Instance::as_scalar),
            Some(&Value::String("DOE".into()))
        );
        let subscribers = instance
            .field("Subscriber")
            .and_then(Instance::as_repeated)
            .unwrap();
        assert_eq!(subscribers.len(), 1);
        let lines = subscribers[0]
            .field("ServiceLine")
            .and_then(Instance::as_repeated)
            .unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines[1]
                .field("SV3")
                .and_then(|s| s.field("02"))
                .and_then(Instance::as_scalar),
            Some(&Value::Float(450.0))
        );
    }

    /// Writing emits `fixed` values for elements the instance doesn't
    /// provide, so qualifier elements need no explicit bindings.
    #[test]
    fn write_emits_fixed_values_as_defaults() {
        let schema = SchemaNode::group(
            "X12",
            vec![SchemaNode::group(
                "BEG",
                vec![
                    SchemaNode::scalar_fixed("01", ScalarType::String, "00"),
                    SchemaNode::scalar_fixed("02", ScalarType::String, "SA"),
                    SchemaNode::scalar("03", ScalarType::String),
                ],
            )],
        );
        let instance = Instance::Group(
            (vec![(
                "BEG".into(),
                Instance::Group(
                    (vec![("03".into(), Instance::Scalar(Value::String("PO1".into())))]).into(),
                ),
            )])
            .into(),
        );

        let out_path = std::env::temp_dir().join(format!(
            "ferrule_x12_fixed_write_{}.edi",
            std::process::id()
        ));
        write(&out_path, &schema, &instance).unwrap();
        let written = std::fs::read_to_string(&out_path).unwrap();
        std::fs::remove_file(&out_path).unwrap();

        assert_eq!(written, "BEG*00*SA*PO1~\n");
    }
}
