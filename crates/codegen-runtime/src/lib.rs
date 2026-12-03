//! Runtime primitives used by generated Rust mappings.
//!
//! This crate intentionally contains only construction, source-context
//! traversal, and scalar builtin operations. Scope orchestration and expression
//! control flow belong in generated code, not in a second mapping interpreter.

#![forbid(unsafe_code)]

#[cfg(feature = "json-projection-instrumentation")]
pub use functions::{json_projection_full_parse_count, reset_json_projection_full_parse_count};

mod adjacency_tree;
mod aggregate;
mod context;
mod csv;
mod csv_documents;
pub use csv_documents::{serialize_mapped_csv_documents, serialize_mapped_csv_documents_bytes};
mod descriptor_registry;
mod dynamic_document;
mod dynamic_source;
mod dynamic_target;
mod failure;
mod filter_map;
#[cfg(test)]
mod filter_map_tests;
mod generated_sequence;
mod invocation_counter;
mod iteration;
mod json;
mod json5;
mod json_source;
mod path_hierarchy;
mod primary_document;
mod recursive_filter;
mod runtime_value;
mod source_contract;
mod user_function;
mod value_map;
mod x12;
mod xml;
mod xml_boundary;
mod xml_mixed_content;

use std::fmt;

/// Source identity of this runtime package, as computed by `identity.rs`.
/// Generated mappings with a compatibility manifest record the identity they
/// require and check it through [`runtime_identity_matches`].
pub const RUNTIME_IDENTITY: &str = env!("FERRULE_RUNTIME_IDENTITY");

/// Whether this runtime has the `required` identity. It is usable in constant
/// evaluation, so a mapping bound to another runtime fails to compile.
pub const fn runtime_identity_matches(required: &str) -> bool {
    let (available, required) = (RUNTIME_IDENTITY.as_bytes(), required.as_bytes());
    if available.len() != required.len() {
        return false;
    }
    let mut index = 0;
    while index < available.len() {
        if available[index] != required[index] {
            return false;
        }
        index += 1;
    }
    true
}

pub use adjacency_tree::{
    AdjacencyTreeFields, AdjacencyTreeRoot, OwnedAdjacencyTreeRoot, adjacency_tree,
    owned_adjacency_tree,
};
pub use aggregate::{AggregateFunction, aggregate, collect_aggregate_value};
pub use context::{
    BasicGroupByControls, BasicGroupByMetadata, BasicGroupEndingWithControls,
    BasicGroupIntoBlocksControls, BasicGroupStartingWithControls, BasicNamedSourceDeclaration,
    BasicNamedSourceInput, BasicNamedSourceMode, BasicScopeContext, BasicSourceBridgeError,
    BasicSourceCandidate, BasicSourceRoots, CompletePhaseCohort, OwnedDynamicDocuments,
    OwnedJoinKey, OwnedJoinSource, OwnedJoinStage, PhaseSelection, RetainedSourceCohort,
};
pub use context::{
    BasicJsonDocumentRef, BasicJsonInputAdmission, BasicJsonParsedInputs,
    BasicNamedJsonDocumentRef, admit_basic_json_inputs,
};
pub use context::{
    DeclaredNamedSourceRoot, OwnedScopeContext, OwnedSourceError, OwnedSourceIdentity,
    OwnedSourceLimitKind, OwnedSourceLimits, SourceOwnerRef, SourceRoots,
};
pub use context::{
    GeneratedItems, GroupedItems, InnerJoinCondition, InnerJoinKey, InnerJoinLeft, InnerJoinSource,
    InnerJoinSourceStage, InnerJoinStage, InstanceKind, NamedInput, ScopeContext, SourcePathError,
    clone_scalar, resolve_scalar,
};
pub use csv::{
    CsvBoundaryError, CsvDocumentError, MAX_CSV_DOCUMENT_BYTES, PrimaryCsvDocumentError,
    serialize_csv, serialize_csv_bytes,
};
pub use csv_documents::{
    CsvDocumentOutputError, serialize_csv_documents, serialize_csv_documents_bytes,
};
pub use document_source::{
    DEFAULT_LOCAL_DOCUMENT_BYTES, LocalFileError, LocalPrimaryFiles, MAX_SOURCE_DOCUMENTS,
    MAX_SOURCE_PATH_BYTES, PrimaryAcquisitionError, PrimaryAssemblyError, PrimaryDocument,
    PrimarySourceHost, SourceData, acquire_primary_documents, assemble_primary_documents,
};
pub use dynamic_document::{collect_documents, dynamic_document};
pub use dynamic_source::{
    DynamicJsonSourceLoader, DynamicSourceCategory, DynamicSourceCause, DynamicSourceCodecKind,
    DynamicSourceDiagnostic, DynamicSourceFault, DynamicSourceItems, DynamicSourceLoadFailure,
    DynamicSourceLoader, DynamicSourcePhase, DynamicSourceResource, DynamicSourceResourceLimit,
    JsonDynamicSourceAdapter, LegacyDynamicSourceMessage, MAX_DYNAMIC_SOURCE_BYTES,
    MAX_DYNAMIC_SOURCE_LOADS, MAX_DYNAMIC_SOURCE_PATH_BYTES, MAX_DYNAMIC_SOURCE_TOTAL_BYTES,
    TaggedDynamicBytesLoader, TaggedDynamicSourceLoader, TaggedLoaderAdapter,
    UndeclaredDynamicSource,
};
pub use dynamic_target::{dynamic_property_name, insert_dynamic_field, merge_dynamic_fragments};
pub use failure::{mapping_exception, mapping_failure};
pub use filter_map::{
    FilterMapBoundary, FilterMapBoundaryKind, FilterMapBudgetKind, FilterMapCallGuard,
    FilterMapCancellation, FilterMapCapture, FilterMapCounters, FilterMapDescriptor,
    FilterMapExecution, FilterMapFunction, FilterMapInput, FilterMapLimitError, FilterMapLimits,
    FilterMapPhase, FilterMapRun, MAX_FILTER_MAP_FUNCTION_DEPTH, MAX_FILTER_MAP_SOURCE_ITEMS,
    MAX_FILTER_MAP_WORK, filter_map_sequence,
};
pub use format_csv::{
    CsvAcquisitionError, CsvByteDecodingPolicy, CsvDocumentRows, CsvFormatError, CsvReadError,
    CsvReadLimit, CsvReadOptions, CsvRowOccurrence, CsvSourceAcquisition, CsvSourceData,
    CsvSourceDocument, CsvSourceError, CsvSourceLoadError, CsvSourceRows, CsvWriteOptions,
    MAX_CSV_SOURCE_DOCUMENTS, MAX_CSV_SOURCE_PATH_BYTES, acquire_primary_csv_rows,
    from_bytes_with_decoding_policy_bounded as parse_csv_rows_bytes_with_decoding_policy,
    from_bytes_with_options_bounded as parse_csv_rows_bytes,
    from_str_with_options_bounded as parse_csv_rows,
};
pub use format_csv::{CsvBytesDocument, CsvTextDocument};
pub use format_edi::EdiFormatError;
pub use format_json::source_document::{
    JsonSourceDocument, JsonSourceError, JsonSourceKind, JsonSourceLimits, JsonSourceValue,
    MAX_JSON_SOURCE_BYTES, MAX_JSON_SOURCE_DEPTH, MAX_JSON_SOURCE_IDENTITY_BYTES,
    MAX_JSON_SOURCE_VALUES,
};
pub use functions::{
    FunctionError, InvocationCounterError, InvocationCounterLimits, InvocationCounters,
};
pub use generated_sequence::{
    MAX_GENERATED_SEQUENCE_ITEMS, MAX_RECURSIVE_SEQUENCE_DEPTH, RecursiveCollectPaths,
    generate_sequence, owned_recursive_collect, recursive_collect, recursive_sequence_parameter,
    tokenize, tokenize_by_length, tokenize_regex,
};
pub use invocation_counter::{invocation_counter_integer, invocation_counter_restart};
pub use ir::SchemaNode;
pub use ir::{
    Decimal96, DocumentMember, Instance, InstanceGroup, MAX_SOURCE_ORIGIN_PATH_BYTES,
    PrimaryRootError, ScalarType, SourceDocumentOrigin, SourceOriginError, SourceRowOrigin, Value,
    XmlTypeOrigin, XmlTypeOriginError,
};
pub use iteration::{
    SequenceWindow, SortDirection, apply_sequence_windows, item_count, positive_block_size,
    sort_candidates,
};
pub use json::{
    JsonBoundaryError, JsonDocumentError, MAX_EMBEDDED_JSON_SCHEMA_BYTES, MAX_JSON_DOCUMENT_BYTES,
    PreparedJsonSchema, parse_json, parse_json_bytes, parse_json_bytes_with_utf8_cause,
    parse_json_with_format_cause, serialize_json, serialize_json_bytes, serialize_json_compact,
    serialize_json_compact_bytes,
};
pub use json_source::{
    JsonSourceDocuments, JsonSourceLoadError, JsonSourceOccurrence, MAX_JSON_SOURCE_DOCUMENTS,
};
pub use json5::{
    Json5BoundaryError, Json5BoundaryResource, Json5SyntaxError, Json5SyntaxKind,
    Json5SyntaxResource, JsonFormatError, map_json5_bytes_with, map_json5_with,
};
pub use mapping::{ClosedPrimarySourcePlan, SourceContractReason, SourceContractViolation};
pub use mapping::{EmptyFileSelection, PrimaryDocumentShape, PrimaryFileSelection};
pub use mapping::{FixedFieldWidth, FixedWidthLayout};
pub use path_hierarchy::{
    MAX_PATH_HIERARCHY_DEPTH, MAX_PATH_HIERARCHY_ITEMS, owned_path_hierarchy, path_hierarchy,
};
pub use primary_document::PrimaryXmlDocumentError;
pub use source_contract::validate_source_contract_bindings;
mod edi_document;
mod fixed_width;
pub use edi_document::{
    EdiBoundaryError, EdiDocumentBoundary, EdiInputBudget, PrimaryEdiDocumentError, PrimaryEdiKind,
    validate_edifact_envelope, validate_filename_endpoint,
};
pub use fixed_width::{
    FixedWidthBoundaryError, FixedWidthInputBudget, MAX_FIXED_WIDTH_DOCUMENT_BYTES,
    MAX_FIXED_WIDTH_TOTAL_BYTES, PrimaryFixedWidthDocumentError, parse_fixed_width_bytes,
    parse_fixed_width_document, serialize_fixed_width_bytes, serialize_fixed_width_document,
};
mod primary_json_document;
pub use primary_json_document::{
    MAX_PRIMARY_JSON_INPUT_BYTES, PrimaryJsonDocumentError, PrimaryJsonInputBudget,
};
pub use recursive_filter::{
    OwnedRecursiveFilterPredicate, RecursiveFilterPredicate, owned_recursive_filter,
    recursive_filter,
};
pub use runtime_value::{
    ExecutionContext, MAX_RUNTIME_PARAMETER_NAME_BYTES, MAX_RUNTIME_PARAMETER_STRING_BYTES,
    MAX_RUNTIME_PARAMETERS, RuntimeParameterError, RuntimeParameters, RuntimeValue,
};
pub use user_function::adapt_user_function_value;
pub use value_map::{value_map, value_map_user_function};
pub use x12::{
    MAX_EMBEDDED_X12_SCHEMA_BYTES, MAX_X12_DOCUMENT_BYTES, MAX_X12_LOOP_INSTANCES,
    MAX_X12_MATERIALIZED_NAME_BYTES, MAX_X12_NODES, MAX_X12_PROJECTED_SCALAR_BYTES,
    MAX_X12_SEGMENTS, X12BoundaryError, parse_x12, parse_x12_bytes, serialize_x12,
    serialize_x12_bytes,
};
pub use xml::{MAX_EMBEDDED_XML_SCHEMA_BYTES, MAX_SERIALIZED_XML_BYTES, serialize_xml};
pub use xml_boundary::{
    DynamicXmlSourceLoader, MAX_XML_DOCUMENT_BYTES, MAX_XML_HINT_DESCRIPTOR_BYTES,
    MAX_XML_INPUT_ARTIFACTS, MAX_XML_INPUT_SET_BYTES, MAX_XML_OUTPUT_ARTIFACTS,
    MAX_XML_OUTPUT_SET_BYTES, NamedXmlDocumentSet, XmlBoundaryError, XmlBoundaryErrorKind,
    XmlDocumentExecutionError, XmlDocumentOutputOwner, XmlDocumentOutputsBudget,
    XmlDocumentOutputsExecutionError, XmlDocumentOutputsOwner, XmlDocumentSetBudget,
    XmlDocumentSetInputError, XmlDocumentSetMember, XmlDocumentSetMemberOwner, XmlDocumentSetText,
    XmlDynamicInputDocumentExecutionError, XmlDynamicInputDocumentOutputsExecutionError,
    XmlDynamicInputDocumentOutputsOwner, XmlDynamicInputDocumentOwner, XmlDynamicInputRequest,
    XmlDynamicSourceAdapter, XmlDynamicSourcePolicy, XmlExecutionError,
    XmlInputDocumentExecutionError, XmlInputDocumentOutputsExecutionError,
    XmlInputDocumentOutputsOwner, XmlInputDocumentOwner, XmlInputSetBudget,
    XmlInputSetResourceError, XmlInputSource, XmlOutputSetBudget, XmlOutputSetError,
    XmlOutputSetResourceError, XmlOutputTarget, admit_xml_document_set_names, parse_structured_xml,
    parse_structured_xml_bytes, parse_xml, parse_xml_bytes, parse_xml_document_set,
    preflight_xml_document_sets, preflight_xml_input_sizes, preflight_xml_input_sizes_with_budget,
    serialize_xml_document, serialize_xml_document_with_scalar_output, xml_input_indices,
};
pub use xml_mixed_content::{
    OwnedXmlMixedContentExpression, OwnedXmlMixedContentReplacement, XmlMixedContentElement,
    XmlMixedContentReplacement, preserve_xml_mixed_content, xml_mixed_content,
};

/// Selects the primary target or one exact declared target name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetSelection<'a> {
    Primary,
    Named(&'a str),
}

/// Failure produced while executing generated mapping code.
#[derive(Debug, PartialEq)]
pub enum RuntimeError {
    SourceContractViolation(SourceContractViolation),
    MissingInvocationCounters {
        node: u32,
    },
    InvocationCounterOperand {
        node: u32,
        operand: &'static str,
        expected: &'static str,
        found: &'static str,
    },
    InvocationCounter {
        node: u32,
        source: InvocationCounterError,
    },
    FilterMapRuntime {
        boundary: FilterMapBoundary,
        source: Box<RuntimeError>,
    },
    FilterMapBudget {
        kind: FilterMapBudgetKind,
        used: u128,
        requested: u128,
        max: u128,
    },
    FilterMapValueType {
        expected: ScalarType,
        found: Value,
    },
    FilterMapNonFinite {
        bits: u64,
    },
    FilterMapCancelled,
    UserFunctionCycle {
        function: u64,
    },
    UserFunctionDepth {
        limit: usize,
    },
    UserFunctionArity {
        function: u64,
        expected: usize,
        found: usize,
    },
    SourcePath(SourcePathError),
    OwnedSource(OwnedSourceError),
    BasicSourceBridge(BasicSourceBridgeError),
    /// An owned source failure reached by one public generated expression.
    OwnedSourceAtNode {
        node: u32,
        source: OwnedSourceError,
    },
    /// A paired source bridge failure reached by one public generated expression.
    BasicSourceBridgeAtNode {
        node: u32,
        source: BasicSourceBridgeError,
    },
    PrimaryRoot {
        node: u32,
        source: ir::PrimaryRootError,
    },
    Function(FunctionError),
    AggregateIntegerOverflow {
        function: AggregateFunction,
    },
    AggregateNonFinite {
        function: AggregateFunction,
    },
    AggregateUnsupportedScalar {
        function: AggregateFunction,
        found: &'static str,
    },
    AggregateDecimal {
        function: AggregateFunction,
        source: ir::DecimalError,
    },
    CopyCurrentSourceRequiresGroup {
        found: &'static str,
    },
    InvalidCurrentRows,
    RecursiveFilterDepth {
        limit: usize,
    },
    RecursiveFilterRequiresGroup {
        found: &'static str,
    },
    RecursiveFilterRequiresCollection {
        field: String,
        found: &'static str,
    },
    PathHierarchyValueType {
        found: &'static str,
    },
    PathHierarchyDepth {
        limit: usize,
    },
    PathHierarchyTooLarge {
        max: usize,
    },
    PathHierarchyRootCount {
        count: usize,
    },
    MissingAdjacencyCollection {
        path: String,
    },
    AdjacencyTreeTooLarge {
        max: u128,
    },
    DuplicateAdjacencyKey {
        key: String,
    },
    InvalidAdjacencyRoot {
        found: &'static str,
    },
    AdjacencyRootCount {
        count: usize,
    },
    AdjacencyTreeDepth {
        limit: usize,
    },
    AdjacencyCycle {
        key: String,
    },
    InvalidAdjacencyField {
        role: &'static str,
        path: String,
        found: &'static str,
    },
    GeneratedSequenceTooLarge {
        requested: u128,
        max: u128,
    },
    GeneratedPositionUnavailable {
        node: u32,
        item: u32,
    },
    RecursiveSequenceDepth {
        limit: usize,
    },
    RecursiveSequenceTooLarge {
        max: u128,
    },
    TokenizeRegexPatternTooLarge {
        bytes: usize,
        max: usize,
    },
    InvalidTokenizeRegexFlags {
        flags: String,
    },
    InvalidTokenizeRegex {
        message: String,
    },
    ZeroWidthTokenizeRegex,
    TokenizeRegexTooLarge {
        max: u128,
    },
    MissingRuntimeValue {
        value: RuntimeValue,
    },
    MissingRuntimeParameter {
        node: u32,
        name: String,
    },
    RuntimeParameterType {
        node: u32,
        name: String,
        expected: ScalarType,
        found: &'static str,
    },
    PrimaryFilenameType {
        node: u32,
        found: &'static str,
    },
    InvalidFilenameEndpoint {
        node: u32,
    },
    UnknownTarget {
        name: String,
    },
    MissingNamedSource {
        name: &'static str,
    },
    DuplicateNamedSource {
        name: &'static str,
    },
    UnexpectedNamedSource {
        name: String,
    },
    MissingDynamicSourceLoader {
        source: &'static str,
    },
    DynamicSourcePath {
        source: &'static str,
        node: u32,
        found: &'static str,
    },
    DynamicSourcePathTooLong {
        source: &'static str,
        maximum: usize,
    },
    DynamicSourceTooMany {
        source: &'static str,
        maximum: usize,
    },
    DynamicSourceLoad {
        source: &'static str,
        path: String,
        message: String,
    },
    /// A tagged load failure retaining its original fault and cause.
    /// Legacy string failures keep [`Self::DynamicSourceLoad`].
    DynamicSourceFailure(DynamicSourceLoadFailure),
    /// A generated mapping failure selected at least one item. Rule numbers
    /// are one-based and follow declaration order.
    MappingFailure {
        rule: usize,
        message: Option<String>,
    },
    /// A reached graph Raise expression, distinct from a global failure rule.
    MappingException {
        node: u32,
        message: Option<String>,
    },
    NotABool {
        node: u32,
        found: &'static str,
    },
    NotAnItemCount {
        node: u32,
        found: &'static str,
    },
    InvalidBlockSize {
        node: u32,
    },
    DynamicTargetPath {
        node: u32,
        found: &'static str,
    },
    EmptyDynamicTargetPath {
        node: u32,
    },
    DynamicPropertyName {
        node: u32,
        found: &'static str,
    },
    DuplicateDynamicProperty(String),
    InvalidDynamicPropertyFragment,
    InvalidDocumentCollectionItem {
        found: &'static str,
    },
    UserFunctionType {
        function: u64,
        parameter: Option<u64>,
        expected: ScalarType,
        found: &'static str,
    },
    XmlSerialization {
        node: u32,
        message: String,
    },
}

impl RuntimeError {
    /// Adds a reached owned leaf's node to a bare owned or bridge failure.
    /// Existing nodes and all other errors retain their original cause and form.
    pub fn with_owned_source_node(self, node: u32) -> Self {
        match self {
            Self::OwnedSource(source) => Self::OwnedSourceAtNode { node, source },
            Self::BasicSourceBridge(source) => Self::BasicSourceBridgeAtNode { node, source },
            error => error,
        }
    }
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SourceContractViolation(error) => error.fmt(formatter),
            Self::FilterMapRuntime { boundary, source } => {
                write!(formatter, "filter/map {boundary:?}: {source}")
            }
            Self::FilterMapBudget {
                kind,
                used,
                requested,
                max,
            } => write!(
                formatter,
                "filter/map {kind:?} used {used}, requested {requested}; maximum {max}"
            ),
            Self::FilterMapValueType { expected, found } => write!(
                formatter,
                "filter/map expected {expected:?}, found {found:?}"
            ),
            Self::FilterMapNonFinite { bits } => {
                write!(formatter, "filter/map non-finite float bits {bits:016x}")
            }
            Self::FilterMapCancelled => formatter.write_str("filter/map cancelled before work"),
            Self::UserFunctionCycle { function } => {
                write!(formatter, "user function {function} call cycle")
            }
            Self::UserFunctionDepth { limit } => {
                write!(formatter, "user function depth exceeds {limit}")
            }
            Self::UserFunctionArity {
                function,
                expected,
                found,
            } => write!(
                formatter,
                "user function {function} expected {expected} arguments, found {found}"
            ),
            Self::SourcePath(error) => error.fmt(formatter),
            Self::OwnedSource(error) => error.fmt(formatter),
            Self::BasicSourceBridge(error) => error.fmt(formatter),
            Self::OwnedSourceAtNode { node, source } => write!(formatter, "node {node}: {source}"),
            Self::BasicSourceBridgeAtNode { node, source } => {
                write!(formatter, "node {node}: {source}")
            }
            Self::PrimaryRoot { node, source } => write!(formatter, "node {node}: {source}"),
            Self::Function(error) => error.fmt(formatter),
            Self::AggregateIntegerOverflow { function } => {
                write!(
                    formatter,
                    "{function:?} aggregate overflowed the integer range"
                )
            }
            Self::AggregateNonFinite { function } => write!(
                formatter,
                "{function:?} aggregate encountered or produced a non-finite number"
            ),
            Self::AggregateDecimal { function, source } => {
                write!(formatter, "{function:?} aggregate: {source}")
            }
            Self::AggregateUnsupportedScalar { function, found } => write!(
                formatter,
                "{function:?} aggregate cannot accept a {found} value"
            ),
            Self::CopyCurrentSourceRequiresGroup { found } => write!(
                formatter,
                "copy-current-source construction requires a group item, got {found}"
            ),
            Self::InvalidCurrentRows => formatter.write_str(
                "copy-current-rows construction requires a repeated collection of flat rows",
            ),
            Self::RecursiveFilterDepth { limit } => write!(
                formatter,
                "recursive filter exceeds the {limit}-group depth limit"
            ),
            Self::RecursiveFilterRequiresGroup { found } => write!(
                formatter,
                "recursive filter requires a group item, got {found}"
            ),
            Self::RecursiveFilterRequiresCollection { field, found } => write!(
                formatter,
                "recursive filter field {field:?} must be a repeated collection, got {found}"
            ),
            Self::PathHierarchyValueType { found } => write!(
                formatter,
                "path-hierarchy input values must be strings, got {found}"
            ),
            Self::PathHierarchyDepth { limit } => write!(
                formatter,
                "path hierarchy exceeds the {limit}-directory depth limit"
            ),
            Self::PathHierarchyTooLarge { max } => write!(
                formatter,
                "path hierarchy materializes more than {max} directory and file items"
            ),
            Self::PathHierarchyRootCount { count } => write!(
                formatter,
                "path hierarchy requires exactly one root directory, found {count}"
            ),
            Self::MissingAdjacencyCollection { path } => {
                write!(formatter, "adjacency-tree collection {path:?} is missing")
            }
            Self::AdjacencyTreeTooLarge { max } => {
                write!(formatter, "adjacency tree produced more than {max} items")
            }
            Self::DuplicateAdjacencyKey { key } => {
                write!(
                    formatter,
                    "adjacency-tree key {key:?} occurs more than once"
                )
            }
            Self::InvalidAdjacencyRoot { found } => write!(
                formatter,
                "adjacency-tree root requires a string or absent value, got {found}"
            ),
            Self::AdjacencyRootCount { count } => write!(
                formatter,
                "adjacency tree requires exactly one selected root row, got {count}"
            ),
            Self::AdjacencyTreeDepth { limit } => write!(
                formatter,
                "adjacency tree exceeds the {limit}-group depth limit"
            ),
            Self::AdjacencyCycle { key } => {
                write!(formatter, "adjacency tree contains a cycle at key {key:?}")
            }
            Self::InvalidAdjacencyField { role, path, found } => write!(
                formatter,
                "adjacency-tree {role} field {path:?} requires a string or absent value, got {found}"
            ),
            Self::GeneratedPositionUnavailable { node, item } => write!(
                formatter,
                "node {node}: generated position requires active sequence item {item}"
            ),
            Self::GeneratedSequenceTooLarge { requested, max } => write!(
                formatter,
                "generate-sequence requested {requested} items; maximum is {max}"
            ),
            Self::RecursiveSequenceDepth { limit } => {
                write!(
                    formatter,
                    "recursive sequence exceeds the {limit}-group depth limit"
                )
            }
            Self::RecursiveSequenceTooLarge { max } => {
                write!(
                    formatter,
                    "recursive sequence produced more than {max} items"
                )
            }
            Self::TokenizeRegexPatternTooLarge { bytes, max } => {
                write!(
                    formatter,
                    "tokenize-regexp pattern is {bytes} bytes; maximum is {max}"
                )
            }
            Self::InvalidTokenizeRegexFlags { flags } => {
                write!(
                    formatter,
                    "tokenize-regexp flags `{flags}` contain an unsupported flag"
                )
            }
            Self::InvalidTokenizeRegex { message } => {
                write!(formatter, "tokenize-regexp pattern is invalid: {message}")
            }
            Self::ZeroWidthTokenizeRegex => {
                formatter.write_str("tokenize-regexp pattern matches a zero-width string")
            }
            Self::TokenizeRegexTooLarge { max } => {
                write!(formatter, "tokenize-regexp produced more than {max} items")
            }
            Self::MissingRuntimeValue { value } => {
                write!(formatter, "execution context does not provide {value:?}")
            }
            Self::MissingInvocationCounters { node } => write!(
                formatter,
                "node {node}: invocation counters require explicit host limits"
            ),
            Self::InvocationCounterOperand {
                node,
                operand,
                expected,
                found,
            } => write!(
                formatter,
                "node {node}: counter {operand} expected {expected}, got {found}"
            ),
            Self::InvocationCounter { node, source } => write!(formatter, "node {node}: {source}"),
            Self::MissingRuntimeParameter { node, name } => write!(
                formatter,
                "node {node}: execution context does not provide runtime parameter `{name}`"
            ),
            Self::RuntimeParameterType {
                node,
                name,
                expected,
                found,
            } => write!(
                formatter,
                "node {node}: runtime parameter `{name}` expected {expected:?}, got {found}"
            ),
            Self::PrimaryFilenameType { node, found } => write!(
                formatter,
                "primary filename node {node} must produce a string, got {found}"
            ),
            Self::InvalidFilenameEndpoint { node } => write!(
                formatter,
                "filename endpoint node {node} requires nonempty text without wildcards or control characters"
            ),
            Self::UnknownTarget { name } => {
                write!(formatter, "project has no named target `{name}`")
            }
            Self::MissingNamedSource { name } => {
                write!(formatter, "required named source {name:?} was not supplied")
            }
            Self::DuplicateNamedSource { name } => {
                write!(
                    formatter,
                    "named source {name:?} was supplied more than once"
                )
            }
            Self::UnexpectedNamedSource { name } => {
                write!(
                    formatter,
                    "named source {name:?} is not declared by this mapping"
                )
            }
            Self::MissingDynamicSourceLoader { source } => write!(
                formatter,
                "dynamic source {source:?} requires a host source loader"
            ),
            Self::DynamicSourcePath {
                source,
                node,
                found,
            } => write!(
                formatter,
                "node {node}: dynamic source {source:?} path expected a string or absent value, got {found}"
            ),
            Self::DynamicSourcePathTooLong { source, maximum } => write!(
                formatter,
                "dynamic source {source:?} path exceeds the {maximum}-byte limit"
            ),
            Self::DynamicSourceTooMany { source, maximum } => write!(
                formatter,
                "dynamic source {source:?} requested more than {maximum} documents"
            ),
            Self::DynamicSourceLoad {
                source,
                path,
                message,
            } => write!(
                formatter,
                "dynamic source {source:?} could not load {path:?}: {message}"
            ),
            Self::DynamicSourceFailure(failure) => failure.fmt(formatter),
            Self::MappingFailure { rule, message } => write!(
                formatter,
                "mapping failure rule {rule}: {}",
                message.as_deref().unwrap_or("mapping exception was raised")
            ),
            Self::MappingException { node, message } => write!(
                formatter,
                "node {node}: mapping exception: {}",
                message.as_deref().unwrap_or("mapping exception was raised")
            ),
            Self::NotABool { node, found } => {
                write!(formatter, "node {node}: expected a bool, got {found}")
            }
            Self::NotAnItemCount { node, found } => {
                write!(
                    formatter,
                    "node {node}: expected an item count, got {found}"
                )
            }
            Self::InvalidBlockSize { node } => {
                write!(formatter, "node {node}: group block size must be positive")
            }
            Self::DynamicTargetPath { node, found } => write!(
                formatter,
                "node {node}: dynamic target path expected a string, got {found}"
            ),
            Self::EmptyDynamicTargetPath { node } => {
                write!(
                    formatter,
                    "node {node}: dynamic target path must not be empty"
                )
            }
            Self::DynamicPropertyName { node, found } => write!(
                formatter,
                "node {node}: dynamic target property name must be a string, got {found}"
            ),
            Self::DuplicateDynamicProperty(name) => write!(
                formatter,
                "dynamic target object contains duplicate or fixed-colliding property {name:?}"
            ),
            Self::InvalidDynamicPropertyFragment => formatter
                .write_str("a dynamic object merge can contain only object property fragments"),
            Self::InvalidDocumentCollectionItem { found } => {
                write!(
                    formatter,
                    "document collection requires document sets, found {found}"
                )
            }
            Self::UserFunctionType {
                function,
                parameter,
                expected,
                found,
            } => match parameter {
                Some(parameter) => write!(
                    formatter,
                    "user function {function} parameter {parameter}: expected {expected:?}, got {found}"
                ),
                None => write!(
                    formatter,
                    "user function {function} output: expected {expected:?}, got {found}"
                ),
            },
            Self::XmlSerialization { node, message } => {
                write!(
                    formatter,
                    "node {node}: XML serialization failed: {message}"
                )
            }
        }
    }
}

impl std::error::Error for RuntimeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::SourceContractViolation(error) => Some(error),
            Self::FilterMapRuntime { source, .. } => Some(source.as_ref()),
            Self::SourcePath(error) => Some(error),
            Self::OwnedSource(error) => Some(error),
            Self::BasicSourceBridge(error) => Some(error),
            Self::OwnedSourceAtNode { source, .. } => Some(source),
            Self::BasicSourceBridgeAtNode { source, .. } => Some(source),
            Self::PrimaryRoot { source, .. } => Some(source),
            Self::Function(error) => Some(error),
            Self::AggregateDecimal { source, .. } => Some(source),
            Self::DynamicSourceFailure(failure) => Some(&failure.fault),
            Self::InvocationCounter { source, .. } => Some(source),
            Self::FilterMapBudget { .. }
            | Self::FilterMapValueType { .. }
            | Self::FilterMapNonFinite { .. }
            | Self::FilterMapCancelled
            | Self::UserFunctionCycle { .. }
            | Self::UserFunctionDepth { .. }
            | Self::UserFunctionArity { .. }
            | Self::AggregateIntegerOverflow { .. }
            | Self::AggregateNonFinite { .. }
            | Self::AggregateUnsupportedScalar { .. }
            | Self::CopyCurrentSourceRequiresGroup { .. }
            | Self::InvalidCurrentRows
            | Self::RecursiveFilterDepth { .. }
            | Self::RecursiveFilterRequiresGroup { .. }
            | Self::RecursiveFilterRequiresCollection { .. }
            | Self::PathHierarchyValueType { .. }
            | Self::PathHierarchyDepth { .. }
            | Self::PathHierarchyTooLarge { .. }
            | Self::PathHierarchyRootCount { .. }
            | Self::MissingAdjacencyCollection { .. }
            | Self::AdjacencyTreeTooLarge { .. }
            | Self::DuplicateAdjacencyKey { .. }
            | Self::InvalidAdjacencyRoot { .. }
            | Self::AdjacencyRootCount { .. }
            | Self::AdjacencyTreeDepth { .. }
            | Self::AdjacencyCycle { .. }
            | Self::InvalidAdjacencyField { .. }
            | Self::GeneratedSequenceTooLarge { .. }
            | Self::GeneratedPositionUnavailable { .. }
            | Self::RecursiveSequenceDepth { .. }
            | Self::RecursiveSequenceTooLarge { .. }
            | Self::TokenizeRegexPatternTooLarge { .. }
            | Self::InvalidTokenizeRegexFlags { .. }
            | Self::InvalidTokenizeRegex { .. }
            | Self::ZeroWidthTokenizeRegex
            | Self::TokenizeRegexTooLarge { .. }
            | Self::MissingRuntimeValue { .. }
            | Self::MissingInvocationCounters { .. }
            | Self::InvocationCounterOperand { .. }
            | Self::MissingRuntimeParameter { .. }
            | Self::RuntimeParameterType { .. }
            | Self::PrimaryFilenameType { .. }
            | Self::InvalidFilenameEndpoint { .. }
            | Self::UnknownTarget { .. }
            | Self::MissingNamedSource { .. }
            | Self::DuplicateNamedSource { .. }
            | Self::UnexpectedNamedSource { .. }
            | Self::MissingDynamicSourceLoader { .. }
            | Self::DynamicSourcePath { .. }
            | Self::DynamicSourcePathTooLong { .. }
            | Self::DynamicSourceTooMany { .. }
            | Self::DynamicSourceLoad { .. }
            | Self::MappingFailure { .. }
            | Self::MappingException { .. }
            | Self::NotABool { .. }
            | Self::NotAnItemCount { .. }
            | Self::InvalidBlockSize { .. }
            | Self::DynamicTargetPath { .. }
            | Self::EmptyDynamicTargetPath { .. }
            | Self::DynamicPropertyName { .. }
            | Self::DuplicateDynamicProperty(_)
            | Self::InvalidDynamicPropertyFragment
            | Self::InvalidDocumentCollectionItem { .. }
            | Self::UserFunctionType { .. }
            | Self::XmlSerialization { .. } => None,
        }
    }
}

impl From<OwnedSourceError> for RuntimeError {
    fn from(error: OwnedSourceError) -> Self {
        Self::OwnedSource(error)
    }
}

impl From<BasicSourceBridgeError> for RuntimeError {
    fn from(error: BasicSourceBridgeError) -> Self {
        Self::BasicSourceBridge(error)
    }
}

impl From<SourcePathError> for RuntimeError {
    fn from(error: SourcePathError) -> Self {
        Self::SourcePath(error)
    }
}

impl From<FunctionError> for RuntimeError {
    fn from(error: FunctionError) -> Self {
        Self::Function(error)
    }
}

/// Dispatches one scalar builtin while retaining its typed failure.
pub fn call(function: &str, args: &[Value]) -> Result<Value, RuntimeError> {
    functions::call(function, args).map_err(RuntimeError::from)
}

/// Extracts the boolean condition required by a generated conditional.
pub fn require_bool(node: u32, value: Value) -> Result<bool, RuntimeError> {
    match value {
        Value::Bool(value) => Ok(value),
        value => Err(RuntimeError::NotABool {
            node,
            found: value.type_name(),
        }),
    }
}

/// Applies collection-find's nullable predicate rule.
///
/// `Null` and XML nil skip the current candidate, while any other non-boolean
/// value retains the interpreter's typed predicate failure.
pub fn collection_find_selected(node: u32, value: Value) -> Result<bool, RuntimeError> {
    match value {
        Value::Bool(value) => Ok(value),
        Value::Null | Value::XmlNil(_) => Ok(false),
        value => Err(RuntimeError::NotABool {
            node,
            found: value.type_name(),
        }),
    }
}

/// One ordered field supplied to [`group`].
pub type GroupField = (String, Instance);

/// Creates one named group field.
pub fn field(name: impl Into<String>, value: Instance) -> GroupField {
    (name.into(), value)
}

/// Creates a group while retaining the input iterator's field order.
pub fn group(fields: impl IntoIterator<Item = GroupField>) -> Instance {
    Instance::Group((fields.into_iter().collect::<Vec<_>>()).into())
}

/// Creates a scalar instance.
pub fn scalar(value: Value) -> Instance {
    Instance::Scalar(value)
}

/// Creates a repeated instance while retaining item order.
pub fn repeated(items: impl IntoIterator<Item = Instance>) -> Instance {
    Instance::Repeated(items.into_iter().collect())
}

/// Creates an absent scalar value.
pub const fn null() -> Value {
    Value::Null
}

/// Creates a boolean scalar value.
pub const fn boolean(value: bool) -> Value {
    Value::Bool(value)
}

/// Creates a signed integer scalar value.
pub const fn integer(value: i64) -> Value {
    Value::Int(value)
}

/// Creates a finite or non-finite floating-point scalar value without coercion.
pub const fn float(value: f64) -> Value {
    Value::Float(value)
}

/// Creates a string scalar value.
pub fn string(value: impl Into<String>) -> Value {
    Value::String(value.into())
}

/// Creates a present XML `xsi:nil` scalar value.
pub fn xml_nil() -> Value {
    Value::xml_nil()
}

/// Applies the scalar coercions performed when an expression is bound to a
/// numeric target field. Values that cannot be converted exactly are kept in
/// their original representation.
pub fn adapt_target_value(value: Value, expected: ScalarType) -> Value {
    match (expected, value) {
        (ScalarType::Int, Value::Float(value))
            if value.is_finite()
                && value.fract() == 0.0
                && value >= i64::MIN as f64
                && value < -(i64::MIN as f64) =>
        {
            Value::Int(value as i64)
        }
        (ScalarType::Float, Value::Int(value)) => {
            let converted = value as f64;
            if (converted as i128) == i128::from(value) {
                Value::Float(converted)
            } else {
                Value::Int(value)
            }
        }
        (_, value) => value,
    }
}

/// Applies target-boundary numeric adaptation for a heterogeneous scalar
/// domain while preserving every already-admitted runtime scalar tag.
pub fn adapt_union_target_value(value: Value, expected: &[ScalarType]) -> Value {
    let actual = match value {
        Value::String(_) => Some(ScalarType::String),
        Value::Int(_) => Some(ScalarType::Int),
        Value::Float(_) => Some(ScalarType::Float),
        Value::Bool(_) => Some(ScalarType::Bool),
        Value::Null | Value::JsonNull(_) | Value::XmlNil(_) | Value::Decimal(_) => None,
    };
    if actual.is_some_and(|ty| expected.contains(&ty)) {
        return value;
    }
    match value {
        value @ Value::Int(_) if expected.contains(&ScalarType::Float) => {
            adapt_target_value(value, ScalarType::Float)
        }
        value @ Value::Float(_) if expected.contains(&ScalarType::Int) => {
            adapt_target_value(value, ScalarType::Int)
        }
        value => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{DocumentMember, SchemaNode};

    #[test]
    fn resolves_nested_group_fields_and_empty_scalar_path() {
        let source = group([field("Order", group([field("Id", scalar(integer(42)))]))]);

        assert_eq!(
            resolve_scalar(&source, &["Order", "Id"]),
            Ok(Value::Int(42))
        );
        assert_eq!(
            resolve_scalar(&scalar(boolean(true)), &[]),
            Ok(Value::Bool(true))
        );
    }

    #[test]
    fn reads_first_item_when_crossing_uniterated_repetition() {
        let source = group([field(
            "Rows",
            repeated([
                group([field("Name", scalar(string("first")))]),
                group([field("Name", scalar(string("second")))]),
            ]),
        )]);

        assert_eq!(
            clone_scalar(&source, &["Rows", "Name"]),
            Ok(Value::String("first".to_string()))
        );
    }

    #[test]
    fn source_walk_handles_empty_nonrepeating_and_document_collections() {
        let row = |name: &str| group([field("Name", scalar(string(name)))]);
        let rows = repeated([row("first"), row("second")]);
        let empty_context = ScopeContext::new(&rows).walk_source(&[]);
        assert_eq!(empty_context.len(), 2);
        assert_eq!(
            empty_context[1].resolve_scalar(&["Name"]),
            Ok(string("second"))
        );

        let profile_source = group([field("Profile", row("only"))]);
        let profile_context = ScopeContext::new(&profile_source).walk_source(&["Profile"]);
        assert_eq!(profile_context.len(), 1);
        assert_eq!(
            profile_context[0].resolve_scalar(&["Name"]),
            Ok(string("only"))
        );

        let Some(first) = DocumentMember::new("first.xml", row("document one")) else {
            panic!("valid first document member")
        };
        let Some(second) = DocumentMember::new("second.xml", row("document two")) else {
            panic!("valid second document member")
        };
        let documents = Instance::DocumentSet(vec![first, second]);
        let document_contexts = ScopeContext::new(&documents).walk_source(&[]);
        assert_eq!(document_contexts.len(), 2);
        assert_eq!(
            document_contexts[1].resolve_scalar(&["Name"]),
            Ok(string("document two"))
        );
    }

    #[test]
    fn source_document_path_tracks_active_documents_and_root_fallback() {
        let document = |name: &str| {
            group([field(
                "Rows",
                repeated([group([field("Name", scalar(string(name)))])]),
            )])
        };
        let Some(first) = DocumentMember::new_source(
            "portable/first.xml",
            "/inputs/first.xml",
            document("first"),
        ) else {
            panic!("valid first document member")
        };
        let Some(second) = DocumentMember::new("portable/second.xml", document("second")) else {
            panic!("valid second document member")
        };
        let documents = Instance::DocumentSet(vec![first, second]);
        let root = ScopeContext::new(&documents);

        assert_eq!(root.source_document_path(), Ok(string("/inputs/first.xml")));
        let document_contexts = root.walk_source(&[]);
        assert_eq!(
            document_contexts[0].source_document_path(),
            Ok(string("/inputs/first.xml"))
        );
        assert_eq!(
            document_contexts[1].source_document_path(),
            Ok(string("portable/second.xml"))
        );

        let row_contexts = document_contexts[1].walk_source(&["Rows"]);
        assert_eq!(row_contexts.len(), 1);
        assert_eq!(
            row_contexts[0].source_document_path(),
            Ok(string("portable/second.xml"))
        );

        let grouped = GroupedItems::by(
            document_contexts
                .into_iter()
                .enumerate()
                .map(|(index, context)| (context, integer(index as i64)))
                .collect(),
            None,
        );
        let grouped_contexts = grouped.contexts();
        assert_eq!(
            grouped_contexts[0].source_document_path(),
            Ok(string("/inputs/first.xml"))
        );
        assert_eq!(
            grouped_contexts[1].source_document_path(),
            Ok(string("portable/second.xml"))
        );
        assert_eq!(
            ScopeContext::new(&group([])).source_document_path(),
            Err(SourcePathError::MissingDocumentPath)
        );
    }

    #[test]
    fn generated_items_retain_parent_fallback_and_independent_positions() {
        let source = group([field(
            "Rows",
            repeated([
                group([field("Name", scalar(string("first")))]),
                group([field("Name", scalar(string("second")))]),
            ]),
        )]);
        let rows = ScopeContext::new(&source).walk_source(&["Rows"]);
        let generated = GeneratedItems::new(vec![integer(10), integer(20)]);
        let items = rows[1].generated_items(&generated);

        assert_eq!(items.len(), 2);
        assert_eq!(items[1].resolve_scalar(&[]), Ok(integer(20)));
        assert_eq!(items[1].resolve_scalar(&["Name"]), Ok(string("second")));
        assert_eq!(items[1].position(&[]), 2);
        assert_eq!(items[1].position(&["Rows"]), 2);

        let compact = items[1].with_compact_last_position(7);
        assert_eq!(compact.resolve_scalar(&[]), Ok(integer(20)));
        assert_eq!(compact.position(&[]), 7);
        assert_eq!(compact.position(&["Rows"]), 2);
    }

    #[test]
    fn generated_item_contexts_iterate_with_parent_fallback_and_raw_positions() {
        let source = group([field(
            "Rows",
            repeated([
                group([field("Name", scalar(string("first")))]),
                group([field("Name", scalar(string("second")))]),
            ]),
        )]);
        let rows = ScopeContext::new(&source).walk_source(&["Rows"]);
        let generated = GeneratedItems::new(vec![integer(10), integer(20)]);
        let mut items = rows[1].generated_item_contexts(&generated);

        let Some(first) = items.next() else {
            panic!("first generated item context")
        };
        assert_eq!(first.resolve_scalar(&[]), Ok(integer(10)));
        assert_eq!(first.resolve_scalar(&["Name"]), Ok(string("second")));
        assert_eq!(first.position(&[]), 1);
        assert_eq!(first.position(&["Rows"]), 2);

        let Some(second) = items.next() else {
            panic!("second generated item context")
        };
        assert_eq!(second.resolve_scalar(&[]), Ok(integer(20)));
        assert_eq!(second.position(&[]), 2);
        assert!(items.next().is_none());
    }

    #[test]
    fn active_collection_prefixes_select_current_multi_hop_items() {
        let child = |name: &str| group([field("Name", scalar(string(name)))]);
        let parent = |id: i64, children: Vec<Instance>| {
            group([
                field("Id", scalar(integer(id))),
                field("Children", repeated(children)),
            ])
        };
        let source = group([field(
            "Parents",
            repeated([
                parent(1, vec![child("a"), child("b")]),
                parent(2, vec![child("c")]),
            ]),
        )]);

        let contexts = ScopeContext::new(&source).walk_source(&["Parents", "Children"]);

        assert_eq!(contexts.len(), 3);
        assert_eq!(
            contexts[1].resolve_scalar(&["Parents", "Id"]),
            Ok(integer(1))
        );
        assert_eq!(
            contexts[1].resolve_scalar(&["Parents", "Children", "Name"]),
            Ok(string("b"))
        );
        assert_eq!(
            contexts[2].resolve_scalar(&["Parents", "Id"]),
            Ok(integer(2))
        );
    }

    #[test]
    fn pinned_fields_positions_and_compact_views_select_exact_collection_frames() {
        let child = |name: &str| group([field("Name", scalar(string(name)))]);
        let parent = |id: i64, children: Vec<Instance>| {
            group([
                field("Id", scalar(integer(id))),
                field("Children", repeated(children)),
            ])
        };
        let source = group([field(
            "Parents",
            repeated([
                parent(1, vec![child("a"), child("b")]),
                parent(2, vec![child("c")]),
            ]),
        )]);

        let parents = ScopeContext::new(&source).walk_source(&["Parents"]);
        let children = parents[0].walk_source(&["Children"]);
        let second = &children[1];

        assert_eq!(
            second.resolve_scalar_in_frame(&["Parents"], &["Id"]),
            Ok(integer(1))
        );
        assert_eq!(
            second.resolve_scalar_in_frame(&["Parents", "Children"], &["Name"]),
            Ok(string("b"))
        );
        assert_eq!(second.position(&["Parents"]), 1);
        assert_eq!(second.position(&["Children"]), 2);
        assert_eq!(second.position(&[]), 2);
        assert_eq!(second.position(&["Inactive"]), 1);

        let compact = second.with_compact_last_position(7);
        assert_eq!(second.position(&["Children"]), 2);
        assert_eq!(compact.position(&["Children"]), 7);
        assert_eq!(compact.position(&["Parents"]), 1);

        assert_eq!(
            second.resolve_scalar_in_frame(&["Inactive"], &["Name"]),
            Err(SourcePathError::MissingFrame {
                frame: vec!["Inactive".to_string()],
                path: vec!["Name".to_string()],
            })
        );
    }

    #[test]
    fn pinned_structured_sources_select_the_innermost_matching_collection() {
        let row = |name: &str| group([field("Name", scalar(string(name)))]);
        let source = group([field(
            "Rows",
            repeated([group([
                field("Name", scalar(string("outer"))),
                field("Rows", repeated([row("inner-first"), row("inner-second")])),
            ])]),
        )]);

        let outer = ScopeContext::new(&source).walk_source(&["Rows"]);
        let inner = outer[0].walk_source(&["Rows"]);

        assert_eq!(inner.len(), 2);
        assert_eq!(
            inner[1]
                .resolve_xml_instance(Some(&["Rows"]), &[])
                .and_then(|instance| resolve_scalar(instance, &["Name"])),
            Ok(string("inner-second"))
        );
    }

    #[test]
    fn owned_structured_source_absence_is_authoritative() {
        let details = |code: &str| group([field("Code", scalar(string(code)))]);
        let source = group([
            field("Details", details("root")),
            field("Header", details("header")),
            field(
                "Rows",
                repeated([
                    group([field("Details", details("first"))]),
                    group(Vec::<(String, Instance)>::new()),
                ]),
            ),
        ]);
        let rows = ScopeContext::new(&source).walk_source(&["Rows"]);
        let code = |context: &ScopeContext<'_>, frame: Option<&[&str]>, path: &[&str]| {
            context
                .resolve_xml_instance(frame, path)
                .and_then(|instance| resolve_scalar(instance, &["Code"]))
        };

        assert_eq!(
            code(&rows[0], None, &["Rows", "Details"]),
            Ok(string("first"))
        );
        let missing = Err(SourcePathError::MissingField {
            path: vec!["Rows".to_string(), "Details".to_string()],
            segment: 1,
            field: "Details".to_string(),
        });
        assert_eq!(code(&rows[1], None, &["Rows", "Details"]), missing);
        assert_eq!(code(&rows[1], Some(&["Rows"]), &["Details"]), missing);
        // Paths without an active owner keep innermost-to-outermost fallback.
        assert_eq!(code(&rows[1], None, &["Header"]), Ok(string("header")));
        assert_eq!(code(&rows[1], None, &["Details"]), Ok(string("root")));
    }

    #[test]
    fn innermost_fallback_and_empty_repetition_shadowing_match_the_engine() {
        let source = group([
            field(
                "Rows",
                repeated([group([field("Name", scalar(string("outer")))])]),
            ),
            field(
                "Inner",
                group([
                    field("Rows", repeated(Vec::<Instance>::new())),
                    field("Local", scalar(string("inner"))),
                ]),
            ),
        ]);
        let contexts = ScopeContext::new(&source).walk_source(&["Inner"]);

        assert_eq!(contexts.len(), 1);
        assert_eq!(contexts[0].resolve_scalar(&["Local"]), Ok(string("inner")));
        assert_eq!(
            contexts[0].resolve_scalar(&["Rows", "Name"]),
            Ok(Value::Null)
        );
        assert!(matches!(
            contexts[0].resolve_scalar(&["Missing"]),
            Err(SourcePathError::MissingField { field, .. }) if field == "Missing"
        ));
    }

    #[test]
    fn first_document_is_transparent_to_field_traversal() {
        let first = DocumentMember::new("first.xml", group([field("Code", scalar(string("A")))]));
        let second = DocumentMember::new("second.xml", group([field("Code", scalar(string("B")))]));
        let documents = Instance::DocumentSet([first, second].into_iter().flatten().collect());

        assert_eq!(clone_scalar(&documents, &["Code"]), Ok(string("A")));
    }

    #[test]
    fn missing_and_group_terminal_paths_are_typed_errors() {
        let source = group([field("Nested", group([]))]);

        assert_eq!(
            resolve_scalar(&source, &["Missing"]),
            Err(SourcePathError::MissingField {
                path: vec!["Missing".to_string()],
                segment: 0,
                field: "Missing".to_string(),
            })
        );
        assert_eq!(
            resolve_scalar(&source, &["Nested"]),
            Err(SourcePathError::ExpectedScalar {
                path: vec!["Nested".to_string()],
                found: InstanceKind::Group,
            })
        );
    }

    #[test]
    fn empty_repetition_resolves_to_null() {
        let source = group([field("Rows", repeated([]))]);

        assert_eq!(resolve_scalar(&source, &["Rows", "Name"]), Ok(Value::Null));
        assert_eq!(resolve_scalar(&repeated([]), &[]), Ok(Value::Null));
    }

    #[test]
    fn mapped_sequences_are_not_implicitly_crossed() {
        let source =
            Instance::MappedSequence(vec![group([field("Name", scalar(string("first")))])]);

        assert_eq!(
            resolve_scalar(&source, &["Name"]),
            Err(SourcePathError::CannotTraverse {
                path: vec!["Name".to_string()],
                segment: 0,
                found: InstanceKind::MappedSequence,
            })
        );
        assert_eq!(
            resolve_scalar(&source, &[]),
            Err(SourcePathError::ExpectedScalar {
                path: Vec::new(),
                found: InstanceKind::MappedSequence,
            })
        );
    }

    #[test]
    fn cloning_preserves_null_and_xml_nil() {
        let source = group([
            field("Absent", scalar(null())),
            field("Nil", scalar(xml_nil())),
        ]);

        assert_eq!(clone_scalar(&source, &["Absent"]), Ok(Value::Null));
        assert_eq!(clone_scalar(&source, &["Nil"]), Ok(Value::xml_nil()));
    }

    #[test]
    fn current_group_copy_uses_only_the_innermost_frame() {
        let first = group([field("Id", scalar(integer(1)))]);
        let second = group([
            field("Id", scalar(integer(2))),
            field("Nested", group([field("Value", scalar(null()))])),
        ]);
        let source = group([field("Rows", repeated([first, second.clone()]))]);
        let rows = ScopeContext::new(&source).walk_source(&["Rows"]);

        assert_eq!(rows[1].copy_current_group(), Ok(second));
        assert_eq!(
            ScopeContext::new(&scalar(integer(9))).copy_current_group(),
            Err(RuntimeError::CopyCurrentSourceRequiresGroup { found: "scalar" })
        );
    }

    #[test]
    fn group_helper_preserves_declared_field_order() {
        let value = group([
            field("third", scalar(integer(3))),
            field("first", scalar(integer(1))),
            field("second", scalar(integer(2))),
        ]);
        let Instance::Group(fields) = value else {
            panic!("group helper must return a group");
        };

        assert_eq!(
            fields
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["third", "first", "second"]
        );
    }

    #[test]
    fn target_numeric_adaptation_requires_exact_values() {
        assert_eq!(
            adapt_target_value(Value::Float(42.0), ScalarType::Int),
            Value::Int(42)
        );
        assert_eq!(
            adapt_target_value(Value::Float(42.5), ScalarType::Int),
            Value::Float(42.5)
        );
        assert_eq!(
            adapt_target_value(Value::Int(42), ScalarType::Float),
            Value::Float(42.0)
        );
        let imprecise = 9_007_199_254_740_993_i64;
        assert_eq!(
            adapt_target_value(Value::Int(imprecise), ScalarType::Float),
            Value::Int(imprecise)
        );
    }

    #[test]
    fn union_target_adaptation_preserves_admitted_tags_and_requires_exact_numbers() {
        let numeric = [ScalarType::Int, ScalarType::Float];
        assert_eq!(
            adapt_union_target_value(Value::Int(7), &numeric),
            Value::Int(7)
        );
        assert_eq!(
            adapt_union_target_value(Value::Float(7.0), &numeric),
            Value::Float(7.0)
        );

        let float_or_bool = [ScalarType::Float, ScalarType::Bool];
        let exact_above_two_to_53 = (1_i64 << 53) + 2;
        assert_eq!(
            adapt_union_target_value(Value::Int(exact_above_two_to_53), &float_or_bool),
            Value::Float(exact_above_two_to_53 as f64)
        );
        let inexact_above_two_to_53 = (1_i64 << 53) + 1;
        assert_eq!(
            adapt_union_target_value(Value::Int(inexact_above_two_to_53), &float_or_bool),
            Value::Int(inexact_above_two_to_53)
        );

        let int_or_string = [ScalarType::Int, ScalarType::String];
        assert_eq!(
            adapt_union_target_value(Value::Float(42.0), &int_or_string),
            Value::Int(42)
        );
        assert_eq!(
            adapt_union_target_value(Value::Float(42.5), &int_or_string),
            Value::Float(42.5)
        );
        assert_eq!(
            adapt_union_target_value(Value::Bool(true), &int_or_string),
            Value::Bool(true)
        );
    }

    #[test]
    fn aggregate_items_flatten_multi_hop_collections_and_retain_positions() {
        let row = |value: i64| {
            group([field(
                "Payload",
                group([field("Value", scalar(integer(value)))]),
            )])
        };
        let bucket = |rows| group([field("Rows", repeated(rows))]);
        let department = |buckets| group([field("Buckets", repeated(buckets))]);
        let source = group([field(
            "Departments",
            repeated([
                department(vec![bucket(vec![row(10)])]),
                department(vec![bucket(vec![row(20), row(21)]), bucket(vec![row(22)])]),
            ]),
        )]);
        let departments = ScopeContext::new(&source).walk_source(&["Departments"]);

        let items = departments[1].aggregate_items(&["Buckets", "Rows"]);

        assert_eq!(items.len(), 3);
        assert_eq!(
            items
                .iter()
                .map(|item| item.aggregate_current_scalar(&["Payload", "Value"]))
                .collect::<Vec<_>>(),
            [integer(20), integer(21), integer(22)]
        );
        assert_eq!(
            items
                .iter()
                .map(|item| item.position(&["Departments"]))
                .collect::<Vec<_>>(),
            [2, 2, 2]
        );
        assert_eq!(
            items
                .iter()
                .map(|item| item.position(&["Buckets"]))
                .collect::<Vec<_>>(),
            [1, 1, 2]
        );
        assert_eq!(
            items
                .iter()
                .map(|item| item.position(&["Rows"]))
                .collect::<Vec<_>>(),
            [1, 2, 1]
        );
    }

    #[test]
    fn aggregate_items_support_empty_scalar_and_document_collections() {
        let values = repeated([scalar(integer(4)), scalar(integer(7))]);
        let items = ScopeContext::new(&values).aggregate_items(&[]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].aggregate_current_scalar(&[]), integer(4));
        assert_eq!(items[1].aggregate_current_scalar(&[]), integer(7));
        assert_eq!(items[0].position(&[]), 1);
        assert_eq!(items[1].position(&[]), 2);

        let Some(first) =
            DocumentMember::new("first.xml", group([field("Value", scalar(integer(11)))]))
        else {
            panic!("valid first aggregate document")
        };
        let Some(second) =
            DocumentMember::new("second.xml", group([field("Value", scalar(integer(12)))]))
        else {
            panic!("valid second aggregate document")
        };
        let documents = Instance::DocumentSet(vec![first, second]);
        let items = ScopeContext::new(&documents).aggregate_items(&[]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].aggregate_current_scalar(&["Value"]), integer(11));
        assert_eq!(items[1].aggregate_current_scalar(&["Value"]), integer(12));
        assert_eq!(items[1].position(&[]), 2);
    }

    #[test]
    fn aggregate_lookup_uses_the_innermost_owner_without_value_fallback() {
        let line = |value: i64| {
            group([
                field("Value", scalar(integer(value))),
                field("Structural", group(Vec::new())),
            ])
        };
        let source = group([
            field("OuterValue", scalar(integer(99))),
            field("Lines", repeated([line(1)])),
            field(
                "Containers",
                repeated([group([field("Lines", repeated([line(7), line(8)]))])]),
            ),
        ]);
        let containers = ScopeContext::new(&source).walk_source(&["Containers"]);

        let items = containers[0].aggregate_items(&["Lines"]);

        assert_eq!(items.len(), 2);
        assert_eq!(items[0].aggregate_current_scalar(&["Value"]), integer(7));
        assert_eq!(items[1].aggregate_current_scalar(&["Value"]), integer(8));
        assert_eq!(items[0].resolve_scalar(&["OuterValue"]), Ok(integer(99)));
        assert_eq!(
            items[0].aggregate_current_scalar(&["OuterValue"]),
            Value::Null
        );
        assert_eq!(
            items[0].aggregate_current_scalar(&["Structural"]),
            Value::Null
        );
        assert_eq!(items[0].aggregate_current_scalar(&["Missing"]), Value::Null);
        assert!(containers[0].aggregate_items(&["Missing"]).is_empty());
    }

    #[test]
    fn array_count_and_null_containers_distinguish_empty_absent_null_and_items() {
        let catalog = group([field(
            "Rows",
            repeated([
                group([field("Bags", repeated([group([]), group([])]))]),
                group([field("Bags", repeated([]))]),
                group([field("Bags", scalar(Value::json_null()))]),
                group([field("Bags", scalar(Value::Null))]),
                scalar(Value::json_null()),
            ]),
        )]);
        let primary = group([field("Bags", repeated([group([])]))]);
        let named = [NamedInput {
            name: "Catalog",
            instance: &catalog,
        }];
        let root = ScopeContext::with_named_inputs(&primary, &named);

        assert_eq!(root.count_present_arrays(&["Catalog", "Rows", "Bags"]), 2);
        let rows = root.aggregate_items(&["Catalog", "Rows"]);
        assert_eq!(rows.len(), 5);
        assert_eq!(
            rows.iter()
                .map(|row| row.count_present_arrays(&["Catalog", "Rows", "Bags"]))
                .collect::<Vec<_>>(),
            [1, 1, 0, 0, 0]
        );
        assert_eq!(
            rows[..4]
                .iter()
                .map(|row| row.aggregate_items(&["Bags"]).len())
                .collect::<Vec<_>>(),
            [2, 0, 0, 0]
        );
    }

    #[test]
    fn lookup_is_strict_first_match_outward_and_flattens_repeated_ancestors() {
        let row = |key: Value, value: Option<Value>| {
            let mut fields = vec![field("Key", scalar(key))];
            if let Some(value) = value {
                fields.push(field("Value", scalar(value)));
            }
            group(fields)
        };
        let outer = repeated([row(integer(1), Some(string("outer")))]);
        let inner = repeated([
            row(integer(1), Some(string("first"))),
            row(integer(1), Some(string("second"))),
            row(float(1.0), Some(string("float"))),
            group([field("Value", scalar(string("missing key")))]),
            row(Value::Null, Some(string("explicit null"))),
            row(string("missing value"), None),
            row(string("missing value"), Some(string("later"))),
        ]);
        let source = group([
            field("Catalog", outer),
            field(
                "Rows",
                repeated([
                    group([field("Catalog", inner)]),
                    group([field("Catalog", scalar(string("not repeated")))]),
                ]),
            ),
        ]);
        let rows = ScopeContext::new(&source).walk_source(&["Rows"]);

        assert_eq!(
            rows[0].lookup(&["Catalog"], &["Key"], &integer(1), &["Value"]),
            Ok(string("first"))
        );
        assert_eq!(
            rows[0].lookup(&["Catalog"], &["Key"], &float(1.0), &["Value"]),
            Ok(string("float"))
        );
        assert_eq!(
            rows[0].lookup(&["Catalog"], &["Key"], &Value::Null, &["Value"]),
            Ok(string("explicit null"))
        );
        assert_eq!(
            rows[0].lookup(&["Catalog"], &["Key"], &string("missing value"), &["Value"]),
            Ok(Value::Null)
        );
        assert_eq!(
            rows[1].lookup(&["Catalog"], &["Key"], &integer(1), &["Value"]),
            Ok(Value::Null)
        );
        let scalars = repeated([scalar(string("first")), scalar(string("second"))]);
        assert_eq!(
            ScopeContext::new(&scalars).lookup(&[], &[], &string("first"), &[]),
            Ok(string("first"))
        );

        let multi_hop = group([field(
            "Groups",
            repeated([
                group([field(
                    "Catalog",
                    repeated([row(string("B"), Some(string("first ancestor")))]),
                )]),
                group([field(
                    "Catalog",
                    repeated([row(string("A"), Some(string("flattened")))]),
                )]),
            ]),
        )]);
        assert_eq!(
            ScopeContext::new(&multi_hop).lookup(
                &["Groups", "Catalog"],
                &["Key"],
                &string("A"),
                &["Value"]
            ),
            Ok(string("flattened"))
        );

        let nested_shadowing = group([
            field(
                "Directory",
                group([field(
                    "Catalog",
                    repeated([row(string("A"), Some(string("outer nested")))]),
                )]),
            ),
            field(
                "Rows",
                repeated([group([field("Directory", group(Vec::new()))])]),
            ),
        ]);
        let inner_context = ScopeContext::new(&nested_shadowing).walk_source(&["Rows"]);
        assert_eq!(
            inner_context[0].lookup(
                &["Directory", "Catalog"],
                &["Key"],
                &string("A"),
                &["Value"]
            ),
            Ok(Value::Null)
        );
    }

    #[test]
    fn scalar_calls_preserve_typed_function_failures() {
        assert_eq!(
            call("add", &[Value::Int(4), Value::Int(5)]),
            Ok(Value::Int(9))
        );
        assert_eq!(
            call("divide", &[Value::Int(1), Value::Int(0)]),
            Err(RuntimeError::Function(FunctionError::DivideByZero))
        );
    }

    #[test]
    fn scalar_calls_parse_schema_typed_json_fields() {
        let schema = SchemaNode::group(
            "Payload",
            vec![SchemaNode::group(
                "Leaves",
                vec![SchemaNode::scalar("Total", ScalarType::Float)],
            )],
        );
        let schema = serde_json::to_string(&schema).expect("test schema serializes");
        assert_eq!(
            call(
                "json_parse_field",
                &[
                    Value::String(r#"{"Leaves":{"Total":3.5}}"#.into()),
                    Value::String(schema),
                    Value::String(r#"["Leaves","Total"]"#.into()),
                ],
            ),
            Ok(Value::Float(3.5))
        );
    }

    #[test]
    fn scalar_calls_serialize_typed_json_objects() {
        assert_eq!(
            call(
                "json_serialize_object",
                &[
                    Value::String(r#"["Order","Number"]"#.into()),
                    Value::String("integer".into()),
                    Value::String("7".into()),
                    Value::String(r#"["Order","Active"]"#.into()),
                    Value::String("boolean".into()),
                    Value::String("true".into()),
                ],
            ),
            Ok(Value::String(
                r#"{"Order":{"Number":7,"Active":true}}"#.into()
            ))
        );
    }

    #[test]
    fn boolean_requirements_retain_the_condition_node() {
        assert_eq!(require_bool(12, Value::Bool(true)), Ok(true));
        assert_eq!(
            require_bool(12, Value::String("not a bool".to_string())),
            Err(RuntimeError::NotABool {
                node: 12,
                found: "string",
            })
        );
    }
}
