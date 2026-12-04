//! Physical X12 boundaries for trusted, generation-time admitted descriptors.
//!
//! The native codec owns scalar conversion, lexical formatting and envelope
//! completion. Additional wire validation prevents its deliberately permissive
//! reader/writer from losing undeclared data or accepting invalid envelope owners.
//! All operations are eager; document/traversal ceilings are not an RSS bound.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt;
use std::sync::Arc;

use ir::{Instance, SchemaKind, SchemaNode, Value};
use mapping::{
    EdiImpliedDecimal, EdiLexicalFormat, EdiLexicalKind, EdiValueConstraint, X12Autocomplete,
    X12DescriptorEnvelope, X12DescriptorSeparators, X12DescriptorView,
};

use crate::descriptor_registry::DescriptorRegistry;
use crate::{ExecutionContext, JsonBoundaryError, RuntimeError, RuntimeValue};
use format_edi::x12::{SchemaCursor, SchemaRole};

mod output;
#[cfg(test)]
mod tests;
mod wire;

pub const MAX_EMBEDDED_X12_SCHEMA_BYTES: usize = 1024 * 1024;
pub const MAX_X12_DOCUMENT_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_X12_SEGMENTS: usize = 100_000;
pub const MAX_X12_NODES: usize = 1_000_000;
pub const MAX_X12_LOOP_INSTANCES: usize = 100_000;
/// Occurrence-weighted names allocated by native reading or the private view.
pub const MAX_X12_MATERIALIZED_NAME_BYTES: usize = 64 * 1024 * 1024;
/// Pre-writer reservation for scalar/default/format/padding expansion.
pub const MAX_X12_PROJECTED_SCALAR_BYTES: usize = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 64;
const MAX_ELEMENTS: usize = 1024;

/// Original causes remain inspectable through their variants and Error::source.
#[derive(Debug)]
pub enum X12BoundaryError {
    Descriptor(String),
    Schema(codegen_schema::CodecError),
    Encoding(std::str::Utf8Error),
    InputLimit {
        bytes: usize,
        maximum: usize,
    },
    OutputLimit {
        bytes: usize,
        maximum: usize,
    },
    Resource {
        resource: &'static str,
        observed: usize,
        maximum: usize,
    },
    Syntax {
        segment: usize,
        reason: &'static str,
    },
    UnsupportedProfile {
        segment: usize,
        reason: &'static str,
    },
    Envelope {
        segment: usize,
        path: String,
        reason: &'static str,
    },
    Value {
        path: String,
        reason: &'static str,
    },
    Native(format_edi::EdiFormatError),
    Json(JsonBoundaryError),
    Mapping(RuntimeError),
}

impl fmt::Display for X12BoundaryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Descriptor(message) => write!(f, "invalid embedded X12 descriptor: {message}"),
            Self::Schema(error) => error.fmt(f),
            Self::Encoding(error) => error.fmt(f),
            Self::InputLimit { bytes, maximum } => {
                write!(f, "X12 input is {bytes} bytes; maximum is {maximum}")
            }
            Self::OutputLimit { bytes, maximum } => {
                write!(f, "X12 output is {bytes} bytes; maximum is {maximum}")
            }
            Self::Resource {
                resource,
                observed,
                maximum,
            } => write!(f, "{resource} is {observed}; maximum is {maximum}"),
            Self::Syntax { segment, reason } => {
                write!(f, "X12 syntax at segment {segment}: {reason}")
            }
            Self::UnsupportedProfile { segment, reason } => {
                write!(f, "X12 profile at segment {segment}: {reason}")
            }
            Self::Envelope {
                segment,
                path,
                reason,
            } => write!(f, "X12 envelope at segment {segment}, {path}: {reason}"),
            Self::Value { path, reason } => write!(f, "X12 value at {path}: {reason}"),
            Self::Native(error) => error.fmt(f),
            Self::Json(error) => error.fmt(f),
            Self::Mapping(error) => error.fmt(f),
        }
    }
}

impl Error for X12BoundaryError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Schema(error) => Some(error),
            Self::Encoding(error) => Some(error),
            Self::Native(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::Mapping(error) => Some(error),
            _ => None,
        }
    }
}

impl From<format_edi::EdiFormatError> for X12BoundaryError {
    fn from(error: format_edi::EdiFormatError) -> Self {
        Self::Native(error)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnvelopeProfile {
    Single,
    Grouped,
    RepeatingEnvelope,
}

struct PathTrie<V> {
    value: Option<V>,
    children: BTreeMap<String, PathTrie<V>>,
}

impl<V> Default for PathTrie<V> {
    fn default() -> Self {
        Self {
            value: None,
            children: BTreeMap::new(),
        }
    }
}

impl<V> PathTrie<V> {
    fn is_empty(&self) -> bool {
        self.value.is_none() && self.children.is_empty()
    }

    fn insert(&mut self, path: &[String], value: V) -> Option<V> {
        let mut node = self;
        for segment in path {
            node = node.children.entry(segment.clone()).or_default();
        }
        node.value.replace(value)
    }

    fn get(&self, path: &[&str]) -> Option<&V> {
        if self.is_empty() {
            return None;
        }
        let mut node = self;
        for segment in path {
            node = node.children.get(*segment)?;
        }
        node.value.as_ref()
    }
}

struct Profile {
    schema: SchemaNode,
    version: &'static str,
    envelope: EnvelopeProfile,
    syntax: Option<wire::Syntax>,
    lenient: bool,
    implied: Vec<EdiImpliedDecimal>,
    lexical: Vec<EdiLexicalFormat>,
    lexical_trie: PathTrie<EdiLexicalKind>,
    lexical_layout_valid: bool,
    constraints: PathTrie<EdiValueConstraint>,
    declared_ids: BTreeSet<String>,
    st_width: Option<usize>,
    wire_nodes: Vec<wire::WireNode>,
    autocomplete: Option<X12Autocomplete>,
    line_ending: mapping::X12SegmentLineEnding,
}

fn check_lexical_layout(schema: &SchemaNode, lexical: &[EdiLexicalFormat]) -> bool {
    let mut seen = BTreeSet::new();
    for format in lexical {
        let path = format.path();
        if !seen.insert(path) {
            return false;
        }
        let mut current = schema;
        for (index, segment) in path.iter().enumerate() {
            match &current.kind {
                SchemaKind::Group { children, .. } => {
                    let Some(next) = children.iter().find(|child| &child.name == segment) else {
                        break;
                    };
                    current = next;
                    if index + 1 == path.len() && matches!(current.kind, SchemaKind::Group { .. }) {
                        return false;
                    }
                }
                _ => return false,
            }
        }
        if path.is_empty() && matches!(current.kind, SchemaKind::Group { .. }) {
            return false;
        }
    }
    true
}

/// Profiles of the descriptor-taking boundaries, decoded once per descriptor
/// and shared by input and output calls. Every call keeps its own document,
/// segment, node, loop and name budgets.
static PROFILES: DescriptorRegistry<Profile> =
    DescriptorRegistry::new(4 * MAX_EMBEDDED_X12_SCHEMA_BYTES);

fn profile(descriptor: &str) -> Result<Arc<Profile>, X12BoundaryError> {
    PROFILES.get_or_prepare(descriptor, Profile::parse)
}

fn descriptor(message: impl Into<String>) -> X12BoundaryError {
    X12BoundaryError::Descriptor(message.into())
}

impl Profile {
    fn is_acknowledgment(&self, path: &[&str]) -> bool {
        if self.envelope != EnvelopeProfile::RepeatingEnvelope || !(3..=4).contains(&path.len()) {
            return false;
        }
        let Some(interchange) = children(&self.schema).first() else {
            return false;
        };
        let Some(group) = children(interchange).get(1) else {
            return false;
        };
        if path[0] != interchange.name || path[1] != group.name {
            return false;
        }
        let owner = if path.len() == 3 {
            group
        } else {
            let Some(message) = children(group).get(1) else {
                return false;
            };
            if path[2] != message.name {
                return false;
            }
            message
        };
        children(owner).last().is_some_and(|branch| {
            branch.name.starts_with("ParserErrors_") && path.last() == Some(&branch.name.as_str())
        })
    }
    fn parse(text: &str) -> Result<Self, X12BoundaryError> {
        if text.len() > MAX_EMBEDDED_X12_SCHEMA_BYTES {
            return Err(descriptor("descriptor exceeds 1 MiB"));
        }
        // RawValue defers member decoding, including its recursion checks.
        // Preserve the original whole-document JSON depth/syntax refusal before
        // schema decoding. No field names or values are interpreted here.
        let _: serde_json::Value =
            serde_json::from_str(text).map_err(|e| descriptor(e.to_string()))?;
        let value: X12DescriptorView =
            serde_json::from_str(text).map_err(|e| descriptor(e.to_string()))?;
        // Membership is checked first, but field decoding must remain staged:
        // an invalid embedded schema precedes malformed version/options, and
        // native schema validation precedes separators and leniency.
        let schema_text = value.schema().map_err(|_| descriptor("missing schema"))?;
        let schema = codegen_schema::decode(&schema_text, MAX_EMBEDDED_X12_SCHEMA_BYTES)
            .map_err(X12BoundaryError::Schema)?;
        let version = value
            .version()
            .map_err(|_| descriptor("unsupported version"))?
            .interchange();
        let envelope = match value
            .envelope_profile()
            .map_err(|_| descriptor("unsupported envelope profile"))?
        {
            None => EnvelopeProfile::Single,
            Some(X12DescriptorEnvelope::GroupedTransactions) => EnvelopeProfile::Grouped,
            Some(X12DescriptorEnvelope::REPEATING_INTERCHANGES) => {
                EnvelopeProfile::RepeatingEnvelope
            }
        };
        let implied = value
            .implied_decimals()
            .map_err(|e| descriptor(e.to_string()))?;
        let lexical = value
            .lexical_formats()
            .map_err(|e| descriptor(e.to_string()))?;
        let autocomplete = value
            .autocomplete()
            .map_err(|e| descriptor(e.to_string()))?;
        let constraints = value.constraints().map_err(|e| descriptor(e.to_string()))?;
        let mut indexed = PathTrie::default();
        for constraint in constraints {
            let path = constraint.path().to_vec();
            if indexed.insert(&path, constraint).is_some() {
                return Err(descriptor("duplicate constraint"));
            }
        }
        let mut lexical_trie = PathTrie::default();
        for format in &lexical {
            lexical_trie.insert(format.path(), format.kind());
        }
        let lexical_layout_valid = check_lexical_layout(&schema, &lexical);
        let mut pending = vec![(&schema, 0)];
        let mut count = 0;
        while let Some((node, depth)) = pending.pop() {
            count += 1;
            if depth > MAX_DEPTH || count > 10_000 {
                return Err(descriptor("schema depth or node limit"));
            }
            if let SchemaKind::Group { children, .. } = &node.kind {
                pending.extend(children.iter().map(|child| (child, depth + 1)));
            }
        }
        validate_native_schema(SchemaCursor::root(&schema))?;
        let declared_ids: BTreeSet<String> = SchemaCursor::root(&schema)
            .segments()
            .filter_map(SchemaCursor::segment_id)
            .map(str::to_owned)
            .collect();
        let st_width = SchemaCursor::root(&schema)
            .segments()
            .find(|node| node.segment_id() == Some("ST"))
            .map(|node| children(node.schema()).len());
        let wire_nodes = wire::compile_wire_nodes(&schema);
        let syntax = wire::Syntax::selected(
            value.separators().map_err(|e| descriptor(e.to_string()))?,
            version,
        )?;
        let lenient = value
            .lenient_segments()
            .map_err(|_| descriptor("missing lenient_segments"))?;
        let line_ending = value
            .segment_line_ending()
            .map_err(|e| descriptor(e.to_string()))?;
        if !line_ending.is_lf() && syntax.is_some_and(|syntax| syntax.native().segment == '\n') {
            return Err(descriptor(
                "CRLF formatting requires a visible segment terminator",
            ));
        }
        Ok(Self {
            schema,
            version,
            envelope,
            syntax,
            lenient,
            implied,
            lexical,
            lexical_trie,
            lexical_layout_valid,
            constraints: indexed,
            declared_ids,
            st_width,
            wire_nodes,
            autocomplete,
            line_ending,
        })
    }
}

/// Parse original strict UTF-8 X12 bytes. Size refusal precedes UTF-8 decoding.
pub fn parse_x12_bytes(descriptor: &str, document: &[u8]) -> Result<Instance, X12BoundaryError> {
    input_size(document.len())?;
    parse_x12(
        descriptor,
        std::str::from_utf8(document).map_err(X12BoundaryError::Encoding)?,
    )
}

/// Parse a complete document, preserving native scalar tags and implied decimals.
pub fn parse_x12(descriptor: &str, document: &str) -> Result<Instance, X12BoundaryError> {
    input_size(document.len())?;
    let profile = profile(descriptor)?;
    if !profile.line_ending.is_lf() {
        return Err(self::descriptor("segment line endings are output-only"));
    }
    parse_admitted(
        &profile,
        document,
        MAX_X12_MATERIALIZED_NAME_BYTES,
        |segments, schema| {
            format_edi::x12::from_borrowed_segments(schema, segments, false)
                .map_err(X12BoundaryError::Native)
        },
    )
}

// A single bridge also lets tiny-budget tests prove that refusal precedes the
// actual native allocation, without constructing an out-of-memory payload.
fn parse_admitted<F>(
    profile: &Profile,
    document: &str,
    name_limit: usize,
    decode: F,
) -> Result<Instance, X12BoundaryError>
where
    F: FnOnce(
        &[format_edi::x12::BorrowedX12Segment<'_>],
        &SchemaNode,
    ) -> Result<Instance, X12BoundaryError>,
{
    let wire = wire::Document::read(document, profile)?;
    // Native leniency may skip a declared segment with a bad fixed qualifier.
    // Keep only validated declared segments and feed them directly to the
    // borrowed native reader without re-tokenizing.
    let segments = wire.validate_and_borrow(profile, name_limit)?;
    let mut instance = decode(&segments, &profile.schema)?;
    format_edi::apply_implied_decimals(&mut instance, &profile.implied)?;
    Ok(instance)
}

/// Format a private view and return one complete document. No caller mutation or I/O.
pub fn serialize_x12(
    descriptor: &str,
    document: &Instance,
    execution: Option<&ExecutionContext<'_>>,
) -> Result<String, X12BoundaryError> {
    output::serialize(&*profile(descriptor)?, document, execution)
}

pub fn serialize_x12_bytes(
    descriptor: &str,
    document: &Instance,
    execution: Option<&ExecutionContext<'_>>,
) -> Result<Vec<u8>, X12BoundaryError> {
    serialize_x12(descriptor, document, execution).map(String::into_bytes)
}

fn input_size(bytes: usize) -> Result<(), X12BoundaryError> {
    if bytes > MAX_X12_DOCUMENT_BYTES {
        Err(X12BoundaryError::InputLimit {
            bytes,
            maximum: MAX_X12_DOCUMENT_BYTES,
        })
    } else {
        Ok(())
    }
}

fn output_size(bytes: usize) -> Result<(), X12BoundaryError> {
    if bytes > MAX_X12_DOCUMENT_BYTES {
        Err(X12BoundaryError::OutputLimit {
            bytes,
            maximum: MAX_X12_DOCUMENT_BYTES,
        })
    } else {
        Ok(())
    }
}

fn resource(
    resource: &'static str,
    observed: usize,
    maximum: usize,
) -> Result<(), X12BoundaryError> {
    if observed > maximum {
        Err(X12BoundaryError::Resource {
            resource,
            observed,
            maximum,
        })
    } else {
        Ok(())
    }
}

fn children(schema: &SchemaNode) -> &[SchemaNode] {
    match &schema.kind {
        SchemaKind::Group { children, .. } => children,
        _ => &[],
    }
}

fn segment_id(name: &str) -> Option<&str> {
    format_edi::x12::schema_segment_id(name)
}

#[derive(Default)]
struct Budget {
    nodes: usize,
    loops: usize,
    name_bytes: usize,
}
impl Budget {
    fn node(&mut self, depth: usize) -> Result<(), X12BoundaryError> {
        resource("x12_depth", depth, MAX_DEPTH)?;
        self.nodes += 1;
        resource("x12_nodes", self.nodes, MAX_X12_NODES)
    }
    fn loops(&mut self, count: usize) -> Result<(), X12BoundaryError> {
        self.loops += count;
        resource("x12_loop_instances", self.loops, MAX_X12_LOOP_INSTANCES)
    }
    fn name(&mut self, name: &str, maximum: usize) -> Result<(), X12BoundaryError> {
        self.name_bytes = match self.name_bytes.checked_add(name.len()) {
            Some(bytes) => bytes,
            None => {
                return Err(X12BoundaryError::Resource {
                    resource: "x12_materialized_name_bytes",
                    observed: usize::MAX,
                    maximum,
                });
            }
        };
        resource("x12_materialized_name_bytes", self.name_bytes, maximum)
    }
}

fn validate_native_schema(node: SchemaCursor<'_>) -> Result<(), X12BoundaryError> {
    fn empty_fixed(schema: &SchemaNode) -> bool {
        schema.fixed.as_deref() == Some("") || children(schema).iter().any(empty_fixed)
    }
    fn nullable(node: SchemaCursor<'_>) -> bool {
        node.segment_id().is_none()
            && matches!(node.schema().kind, SchemaKind::Group { .. })
            && node.children().all(|child| {
                child.schema().repeating
                    && child
                        .schema()
                        .item_count_range
                        .is_none_or(|range| range.minimum() == 0)
                    || nullable(child)
            })
    }
    if let Some(id) = node.segment_id() {
        if id
            .strip_prefix("SG")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(descriptor(
                "SGn wire segment IDs reserved for containers by the native EDI codec",
            ));
        }
        if empty_fixed(node.schema()) {
            return Err(descriptor(
                "empty fixed positional qualifiers in the native EDI reader",
            ));
        }
        return Ok(());
    }
    if node.role() != SchemaRole::Root && !node.schema().repeating && nullable(node) {
        return Err(descriptor(
            "required containers capable of consuming zero physical segments in the native EDI reader",
        ));
    }
    for child in node.children() {
        validate_native_schema(child)?;
    }
    Ok(())
}
