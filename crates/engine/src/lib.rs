//! Interprets a mapping graph against a source instance to produce a target instance.

use std::cell::{Cell, RefCell};

pub use functions::{InvocationCounterError, InvocationCounterLimits};
use std::collections::BTreeMap;
use std::path::Path;

use ir::{Instance, ScalarType, Value};
pub use ir::{OwnedSourceLimitKind, OwnedSourceLimits};
use mapping::{FunctionId, FunctionParameterId, JoinId, NodeId, Project, RuntimeValue};
#[cfg(test)]
use mapping::{Graph, IterationOutput, Node, Scope, ScopeConstruction};
use thiserror::Error;

mod adjacency_tree;
mod aggregate;
mod context;
mod debug;
mod dynamic_field_owned;
mod dynamic_source;
mod dynamic_target;
mod eval_expr;
mod eval_scope;
mod failure;
mod filter_map;
mod frame_view;
mod grouping;
mod iteration_output;
mod join;
mod owned_aggregate;
mod owned_context;
mod owned_join_aggregate;
mod owned_join_tuple;
mod owned_search;
#[cfg(test)]
mod owned_source_context;
mod owned_xml_mixed_content;
mod path_hierarchy;
mod pipeline;
mod policy;
mod primary_document;
mod primary_filename;
mod recursive_collect_owned;
mod recursive_filter;
mod required_sources;
mod resolve;
mod sequence;
mod source_iteration;
mod source_ownership;
mod trace;
mod user_function;

pub(crate) use validate::scope_slots;

#[cfg(test)]
use aggregate::aggregate;
use context::{runtime_field, runtime_parameter_field};
use eval_scope::eval_scope;

pub use debug::{
    DebugAnnotationText, DebugDecision, DebugDraftField, DebugErrorPreview, DebugHook,
    DebugInstancePreview, DebugPrimaryRootOrigin, DebugScopeDraft, DebugSourceContext,
    DebugSourceFieldProbe, DebugSourceFrame, PendingFunctionNodeFailure, PendingFunctionNodeInput,
    PendingFunctionNodeValue, PendingNodeFailure, PendingNodeInput, PendingNodeValue,
    PendingTargetWrite,
};
pub use dynamic_source::{
    DynamicSourceCategory, DynamicSourceCause, DynamicSourceCodecKind, DynamicSourceDiagnostic,
    DynamicSourceFault, DynamicSourceLoadFailure, DynamicSourceLoader, DynamicSourcePhase,
    DynamicSourceRefusal, DynamicSourceResource, DynamicSourceResourceLimit,
    LegacyDynamicSourceMessage, RestrictedDynamicSourceError,
};
pub use filter_map::{
    FilterMapBoundary, FilterMapBoundaryKind, FilterMapBudgetKind, FilterMapCancellation,
    FilterMapLimitError, FilterMapLimits, FilterMapPhase, MAX_FILTER_MAP_SOURCE_ITEMS,
    MAX_FILTER_MAP_WORK,
};
pub use owned_context::OwnedSourceError;

pub use pipeline::{
    PipelineError, PipelineOutputs, PipelineRetainedOutputs, PipelineStageOutput,
    PipelineTargetRef, PipelineValidationIssue, check_pipeline_source_ownership_capability,
    check_pipeline_source_ownership_capability_with_observers, run_pipeline,
    run_pipeline_retaining, run_pipeline_with_context, run_pipeline_with_stage_contexts,
    validate_pipeline, validate_pipeline_with,
};
pub use policy::{
    DynamicSourceLoadError, ExecutionBudgetKind, ExecutionBudgets, ExecutionPolicy, PathAccess,
    PolicyConfigError, PolicyRefusal, RestrictedCapability, RestrictedPolicy, RootAccess,
};
pub use primary_document::{
    PrimaryDocumentRunError, admit_primary_document_source_contract, run_primary_document,
};
pub use primary_filename::{
    EndpointFilenames, PrimaryFilenameEvaluationError, evaluate_output_filename,
    evaluate_primary_filename, evaluate_source_endpoint_filenames,
    evaluate_target_endpoint_filenames,
};
pub use trace::{
    TraceEvent, TraceFilterPhase, TraceGrouping, TraceIteration, TraceOutputKind,
    TraceOwnedContextError, TraceOwnedDomain, TraceOwnedFrame, TraceOwnedFrameRef,
    TraceOwnedLocation, TraceOwnedOrigin, TraceOwnedOriginRef, TraceOwnedOwner, TraceOwnedOwnerRef,
    TraceOwnedPath, TraceOwnedPhase, TraceOwnedPosition, TraceOwnedPositionRef, TraceOwnedRoot,
    TraceOwnedRootRef, TraceOwnedSnapshot, TraceOwnedValue, TraceOwnedWitness,
    TraceOwnedWitnessError, TracePosition, TraceScope, TraceSink, TraceSortKey, TraceSourceField,
    TraceSourceRow, TraceSourceTree, TraceTarget, TraceTargetFieldBinding, TraceValue, TraceWindow,
};
pub use validate::{
    BoundarySide, BoundaryValidationContext, FormatValidationRegistry, FormatValidator,
    ValidationEndpoint, ValidationIssue, ValidationOwner, ValidationSchemaLocation,
    ValidationSchemaStep, ValidationScopeLocation, ValidationScopeStep, validate,
    validate_primary_document, validate_primary_document_with, validate_with,
};

/// One additional named target value produced by a project run.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedOutput {
    pub name: String,
    pub instance: Instance,
}

/// Every target value produced by one project run.
#[derive(Debug, Clone)]
pub struct ExecutionOutputs {
    pub primary: Instance,
    pub extras: Vec<NamedOutput>,
}

/// One project target selected for isolated evaluation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetSelection<'a> {
    Primary,
    Named(&'a str),
}

/// The value produced by isolated evaluation of one selected target.
#[derive(Debug, Clone, PartialEq)]
pub enum SelectedTargetOutput {
    Primary(Instance),
    Named(NamedOutput),
}

/// Secondary inputs reachable during isolated evaluation of one target.
///
/// Both collections retain declaration order and contain the declarations
/// themselves, so hosts do not need to repeat name-based resolution.
#[derive(Debug, Clone)]
pub struct RequiredTargetSources<'a> {
    pub static_sources: Vec<&'a mapping::NamedSource>,
    pub dynamic_sources: Vec<&'a mapping::NamedSource>,
}

/// Returns every secondary input that isolated target evaluation can reach,
/// including sources used by always-run failure rules and dynamic path
/// expressions.
pub fn required_sources_for_target<'a>(
    project: &'a Project,
    selection: TargetSelection<'_>,
) -> Result<RequiredTargetSources<'a>, EngineError> {
    required_sources::required_for_target(project, selection)
}

/// Refuses unsupported owned operations in the potential selected target closure.
/// None selects all target roots. Legacy expressions and lazy evaluation are unchanged.
pub fn check_source_ownership_capability(
    project: &Project,
    selection: Option<TargetSelection<'_>>,
) -> Result<(), EngineError> {
    check_source_ownership_capability_with_observers(
        project,
        selection,
        SourceOwnershipObservers::default(),
    )
}

/// Observer contexts requested by a host before it acquires mapping inputs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SourceOwnershipObservers {
    pub tracing: bool,
    pub debugging: bool,
}

impl SourceOwnershipObservers {
    fn admit(
        self,
        project: &Project,
        selection: Option<TargetSelection<'_>>,
        limits: OwnedSourceLimits,
    ) -> Result<(), EngineError> {
        // Trace and debug currently admit the same closure as an unobserved run.
        source_ownership::admit_project_with_limits(project, selection, limits).map(|_| ())
    }
}

/// Admits the complete potential target closure and its requested observers
/// without acquiring inputs or invoking callbacks.
///
/// Trace and debug hooks are supported for the admitted Basic profile. Requesting
/// observers does not widen the owned-source execution domains admitted here.
pub fn check_source_ownership_capability_with_observers(
    project: &Project,
    selection: Option<TargetSelection<'_>>,
    observers: SourceOwnershipObservers,
) -> Result<(), EngineError> {
    observers.admit(project, selection, OwnedSourceLimits::default())
}

/// Preflight the selected owned-source closure using the same ceilings that
/// will be passed to [`ExecutionContext::with_owned_source_limits`].
pub fn check_source_ownership_capability_with_limits(
    project: &Project,
    selection: Option<TargetSelection<'_>>,
    limits: OwnedSourceLimits,
) -> Result<(), EngineError> {
    SourceOwnershipObservers::default().admit(project, selection, limits)
}

/// The typed-resolution step shared by graph evaluation of required runtime
/// parameters and host acquisition bindings. Null stays Null.
pub fn resolve_runtime_parameter(value: &Value, ty: ScalarType) -> Option<Value> {
    eval_expr::coerce_value_map_input(value, ty)
}

pub const MAX_RUNTIME_PARAMETERS: usize = 1_024;
pub const MAX_RUNTIME_PARAMETER_STRING_BYTES: usize = 8 * 1024 * 1024;

/// Immutable, bounded named scalar inputs supplied by an execution host.
#[derive(Debug, Clone, Default)]
pub struct RuntimeParameters {
    values: BTreeMap<String, Value>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RuntimeParameterError {
    #[error("runtime parameter name cannot be empty")]
    EmptyName,
    #[error("runtime parameter name cannot contain NUL")]
    NameContainsNul,
    #[error("runtime parameter name exceeds {limit} UTF-8 bytes")]
    NameTooLong { limit: usize },
    #[error("runtime parameter `{name}` is duplicated")]
    Duplicate { name: String },
    #[error("runtime parameter count exceeds {limit}")]
    TooMany { limit: usize },
    #[error("runtime parameter `{name}` string value exceeds {limit} UTF-8 bytes")]
    StringTooLong { name: String, limit: usize },
}

impl RuntimeParameters {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(
        &mut self,
        name: impl Into<String>,
        value: Value,
    ) -> Result<(), RuntimeParameterError> {
        let name = name.into();
        if name.is_empty() {
            return Err(RuntimeParameterError::EmptyName);
        }
        if name.contains('\0') {
            return Err(RuntimeParameterError::NameContainsNul);
        }
        if name.len() > mapping::MAX_RUNTIME_PARAMETER_NAME_BYTES {
            return Err(RuntimeParameterError::NameTooLong {
                limit: mapping::MAX_RUNTIME_PARAMETER_NAME_BYTES,
            });
        }
        if self.values.contains_key(&name) {
            return Err(RuntimeParameterError::Duplicate { name });
        }
        if self.values.len() >= MAX_RUNTIME_PARAMETERS {
            return Err(RuntimeParameterError::TooMany {
                limit: MAX_RUNTIME_PARAMETERS,
            });
        }
        if matches!(&value, Value::String(text) if text.len() > MAX_RUNTIME_PARAMETER_STRING_BYTES)
        {
            return Err(RuntimeParameterError::StringTooLong {
                name,
                limit: MAX_RUNTIME_PARAMETER_STRING_BYTES,
            });
        }
        self.values.insert(name, value);
        Ok(())
    }

    /// Resolves one supplied value to a declared scalar type with the same
    /// coercion graph evaluation applies to `Node::RuntimeParameter`. `None`
    /// means the name was not supplied; `Err` returns the uncoercible value.
    pub fn resolve(&self, name: &str, ty: ScalarType) -> Option<Result<Value, &Value>> {
        let value = self.values.get(name)?;
        Some(resolve_runtime_parameter(value, ty).ok_or(value))
    }

    fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.values
            .iter()
            .map(|(name, value)| (name.as_str(), value))
    }
}

/// Execution-domain identity carried by owned-source capability errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OwnedCapabilityContext {
    Basic,
    IsolatedFunction,
    FailureRule,
    GeneratedItem,
    Grouping,
    Join,
    AggregateLookup,
    XmlOperator,
    TreeOperator,
    DynamicOwner,
    DynamicLoader,
    Document,
    DynamicTarget,
    Concatenate,
    OptionalPresence,
    SpecialConstruction,
    Tracing,
    Debugging,
}

#[derive(Debug, Error, PartialEq)]
pub enum EngineError {
    #[error(transparent)]
    SourceContractViolation(#[from] mapping::SourceContractViolation),
    #[error(transparent)]
    XmlScalarOutput(#[from] mapping::XmlScalarOutputAdmissionError),
    #[error("graph node {node}: invocation counters require explicit host limits")]
    MissingInvocationCounters { node: NodeId },
    #[error("graph node {node}: counter {operand} expected {expected}, got {found}")]
    InvocationCounterOperand {
        node: NodeId,
        operand: &'static str,
        expected: &'static str,
        found: &'static str,
    },
    #[error("graph node {node}: {source}")]
    InvocationCounter {
        node: NodeId,
        source: functions::InvocationCounterError,
    },
    #[error("owned source access (node {node:?}, scope {scope:?}): {source}")]
    OwnedSourceAccess {
        node: Option<NodeId>,
        scope: Option<Box<mapping::SourceScopeLocation>>,
        source: OwnedSourceError,
    },
    #[error(
        "owned source context {context:?} is unsupported (node {node:?}, function {function:?}, scope {scope:?})"
    )]
    UnsupportedOwnedContext {
        node: Option<NodeId>,
        function: Option<FunctionId>,
        scope: Option<mapping::SourceScopeLocation>,
        context: OwnedCapabilityContext,
    },
    #[error("owned source iteration at {scope:?} is not supported")]
    UnsupportedSourceIteration { scope: mapping::SourceScopeLocation },
    #[error("source ownership for {kind} node {node} (function {function:?}) is not supported")]
    UnsupportedSourceOwnership {
        node: NodeId,
        function: Option<FunctionId>,
        kind: &'static str,
    },
    #[error("project has no named target `{name}`")]
    UnknownTarget { name: String },
    #[error("project has more than one named target `{name}`")]
    AmbiguousTarget { name: String },
    #[error("mapping graph has no node with id {0}")]
    MissingNode(NodeId),
    #[error("cycle detected while evaluating node {0}")]
    Cycle(NodeId),
    #[error("function parameter node {node} cannot be evaluated in the main mapping graph")]
    FunctionParameterOutsideFunction { node: NodeId },
    #[error("user-defined function {} does not exist", .function.get())]
    MissingUserFunction { function: FunctionId },
    #[error(
        "user-defined function {} expected {expected} argument(s), got {found}",
        .function.get()
    )]
    UserFunctionArity {
        function: FunctionId,
        expected: usize,
        found: usize,
    },
    #[error(
        "user-defined function {} parameter {} expected {expected:?}, got {found}",
        .function.get(),
        .parameter.get()
    )]
    UserFunctionParameterType {
        function: FunctionId,
        parameter: FunctionParameterId,
        expected: ir::ScalarType,
        found: &'static str,
    },
    #[error(
        "user-defined function {} output expected {expected:?}, got {found}",
        .function.get()
    )]
    UserFunctionOutputType {
        function: FunctionId,
        expected: ir::ScalarType,
        found: &'static str,
    },
    #[error(
        "user-defined function {} references unavailable parameter {}",
        .function.get(),
        .parameter.get()
    )]
    MissingUserFunctionParameter {
        function: FunctionId,
        parameter: FunctionParameterId,
    },
    #[error("user-defined function {} has no body node {node}", .function.get())]
    MissingUserFunctionNode { function: FunctionId, node: NodeId },
    #[error(
        "user-defined function {} contains unsupported body node {node}",
        .function.get()
    )]
    UnsupportedUserFunctionNode { function: FunctionId, node: NodeId },
    #[error(
        "cycle detected in user-defined function {} at body node {node}",
        .function.get()
    )]
    UserFunctionNodeCycle { function: FunctionId, node: NodeId },
    #[error(
        "user-defined function {} body node {node} expected a bool, got {found}",
        .function.get()
    )]
    UserFunctionNotABool {
        function: FunctionId,
        node: NodeId,
        found: &'static str,
    },
    #[error("user-defined function {} body node {node}: {source}", .function.get())]
    UserFunctionBuiltin {
        function: FunctionId,
        node: NodeId,
        #[source]
        source: functions::FunctionError,
    },
    #[error("recursive user-defined function call reaches function {}", .function.get())]
    UserFunctionCycle { function: FunctionId },
    #[error("user-defined function calls exceed the nesting limit of {limit}")]
    UserFunctionDepth { limit: usize },
    #[error("no source field found at path `{0}`")]
    MissingSourceField(String),
    #[error("primary-root node {node}: {source}")]
    PrimaryRoot {
        node: NodeId,
        #[source]
        source: ir::PrimaryRootError,
    },
    #[error("node {node}: XML serialization requires a host XML serializer")]
    MissingXmlSerializer { node: NodeId },
    #[error("node {node}: XML serialization failed: {message}")]
    XmlSerialization { node: NodeId, message: String },
    #[error("node {node}: expected a bool, got {found}")]
    NotABool { node: NodeId, found: &'static str },
    #[error("node {node}: expected an item count, got {found}")]
    NotAnItemCount { node: NodeId, found: &'static str },
    #[error("node {node}: group block size must be greater than zero")]
    InvalidBlockSize { node: NodeId },
    #[error("a scope cannot combine multiple grouping modes")]
    ConflictingGroupingModes,
    #[error("node {node}: value-map lookup missed and there's no default")]
    ValueMapMiss { node: NodeId },
    #[error("execution context does not provide {0:?}")]
    MissingRuntimeValue(RuntimeValue),
    #[error("graph node {node}: execution context does not provide runtime parameter `{name}`")]
    MissingRuntimeParameter { node: NodeId, name: String },
    #[error("graph node {node}: runtime parameter `{name}` expected {expected:?}, got {found}")]
    RuntimeParameterType {
        node: NodeId,
        name: String,
        expected: ScalarType,
        found: &'static str,
    },
    #[error("graph node {node}: runtime parameter `{name}` preview exceeds {limit} UTF-8 bytes")]
    RuntimeParameterPreviewTooLong {
        node: NodeId,
        name: String,
        limit: usize,
    },
    #[error("dynamic source `{source_name}` requires a host source loader")]
    MissingDynamicSourceLoader { source_name: String },
    #[error("dynamic source `{source_name}` path expression produced {found}, expected a string")]
    DynamicSourcePath {
        source_name: String,
        found: &'static str,
    },
    #[error("node {node}: dynamic target path produced {found}, expected a string")]
    DynamicTargetPath { node: NodeId, found: &'static str },
    #[error("node {node}: dynamic target path cannot be empty")]
    EmptyDynamicTargetPath { node: NodeId },
    #[error("loading dynamic source `{source_name}` from `{path}` failed: {message}")]
    DynamicSourceLoad {
        source_name: String,
        path: String,
        message: String,
    },
    /// A tagged host failure. It renders the same text as
    /// [`Self::DynamicSourceLoad`] and keeps the fault off the `source()` chain;
    /// see [`DynamicSourceLoadFailure`].
    #[error("{0}")]
    DynamicSourceFailure(Box<DynamicSourceLoadFailure>),
    /// A restricted-policy refusal; its `source()` is the typed [`PolicyRefusal`].
    #[error(transparent)]
    DynamicSourceRefused(Box<DynamicSourceRefusal>),
    #[error("restricted execution {kind:?} budget of {limit} is exhausted")]
    ExecutionBudgetExceeded {
        kind: ExecutionBudgetKind,
        limit: u64,
    },
    #[error("a scope with `filter` but no `source` filtered out its only item")]
    FilteredNonRepeatingScope,
    #[error("node {node}: dynamic target property name must be a string, got {found}")]
    DynamicPropertyName { node: NodeId, found: &'static str },
    #[error("dynamic target object contains duplicate or fixed-colliding property `{0}`")]
    DuplicateDynamicProperty(String),
    #[error("debug run cancelled before target field insertion")]
    DebugCancelled,
    #[error("a dynamic object merge can contain only object property fragments")]
    InvalidDynamicPropertyFragment,
    #[error("first-item output requires an iterating scope")]
    FirstOutputWithoutIteration,
    #[error("dynamic object merging requires repeated iteration output")]
    ConflictingIterationOutput,
    #[error("mapped-sequence output cannot populate a computed target property")]
    MappedSequenceDynamicTarget,
    #[error("copy-current-source construction requires a group item, got {found}")]
    CopyCurrentSourceRequiresGroup { found: &'static str },
    #[error("copy-current-rows construction requires a repeated collection of flat rows")]
    InvalidCurrentRows,
    #[error("concatenated scope segment produced {found} instead of a group or repeated groups")]
    InvalidConcatenatedScopeItem { found: &'static str },
    #[error("document collection requires document sets, found {found}")]
    InvalidDocumentCollectionItem { found: &'static str },
    #[error("generate-sequence requested {requested} items; maximum is {max}")]
    GeneratedSequenceTooLarge { requested: u128, max: u128 },
    #[error("node {node}: generated position requires active sequence item {item}")]
    GeneratedPositionUnavailable { node: NodeId, item: NodeId },
    #[error(transparent)]
    FilterMapAdmission(#[from] Box<mapping::FilterMapAdmissionError>),
    #[error("filter/map private item context admission failed: {issues:?}")]
    FilterMapContext { issues: Vec<ValidationIssue> },
    #[error("filter/map sequence item {item} is not supported by native execution")]
    UnsupportedSequenceComposition { item: u32 },
    #[error("filter/map {boundary:?}: {source}")]
    FilterMapRuntime {
        boundary: FilterMapBoundary,
        #[source]
        source: Box<EngineError>,
    },
    #[error("filter/map expected {expected:?}, got {found:?}")]
    FilterMapValueType { expected: ScalarType, found: Value },
    #[error("filter/map output is non-finite (binary64 bits {bits:016x})")]
    FilterMapNonFinite { bits: u64 },
    #[error("filter/map {kind:?} budget used {used}, requested {requested}, maximum {max}")]
    FilterMapBudget {
        kind: FilterMapBudgetKind,
        used: u128,
        requested: u128,
        max: u128,
    },
    #[error("filter/map cancelled before work")]
    FilterMapCancelled,
    #[error("recursive sequence exceeds the {limit}-group depth limit")]
    RecursiveSequenceDepth { limit: usize },
    #[error("recursive sequence produced more than {max} items")]
    RecursiveSequenceTooLarge { max: u128 },
    #[error("tokenize-regexp pattern is {bytes} bytes; maximum is {max}")]
    TokenizeRegexPatternTooLarge { bytes: usize, max: usize },
    #[error("tokenize-regexp flags `{flags}` contain an unsupported flag")]
    InvalidTokenizeRegexFlags { flags: String },
    #[error("tokenize-regexp pattern is invalid: {message}")]
    InvalidTokenizeRegex { message: String },
    #[error("tokenize-regexp pattern matches a zero-width string")]
    ZeroWidthTokenizeRegex,
    #[error("tokenize-regexp produced more than {max} items")]
    TokenizeRegexTooLarge { max: u128 },
    #[error("recursive filter exceeds the {limit}-group depth limit")]
    RecursiveFilterDepth { limit: usize },
    #[error("recursive filter requires a group item, got {found}")]
    RecursiveFilterRequiresGroup { found: &'static str },
    #[error("recursive filter field `{field}` requires a repeated collection, got {found}")]
    RecursiveFilterRequiresCollection { field: String, found: &'static str },
    #[error("path hierarchy input requires string values, got {found}")]
    PathHierarchyValueType { found: &'static str },
    #[error("path hierarchy exceeds the {limit}-directory depth limit")]
    PathHierarchyDepth { limit: usize },
    #[error("path hierarchy produced more than {max} directory and file items")]
    PathHierarchyTooLarge { max: usize },
    #[error("path hierarchy requires exactly one root directory, got {count}")]
    PathHierarchyRootCount { count: usize },
    #[error("adjacency-tree collection `{0}` is missing")]
    MissingAdjacencyCollection(String),
    #[error("adjacency tree produced more than {max} items")]
    AdjacencyTreeTooLarge { max: u128 },
    #[error("adjacency-tree key `{0}` occurs more than once")]
    DuplicateAdjacencyKey(String),
    #[error("adjacency-tree root requires a string or absent value, got {found}")]
    InvalidAdjacencyRoot { found: &'static str },
    #[error("adjacency tree requires exactly one selected root row, got {count}")]
    AdjacencyRootCount { count: usize },
    #[error("adjacency tree exceeds the {limit}-group depth limit")]
    AdjacencyTreeDepth { limit: usize },
    #[error("adjacency tree contains a cycle at key `{0}`")]
    AdjacencyCycle(String),
    #[error("adjacency-tree {role} field `{path}` requires a string or absent value, got {found}")]
    InvalidAdjacencyField {
        role: &'static str,
        path: String,
        found: &'static str,
    },
    #[error("join {} is not active in the current scope", .join.get())]
    MissingJoinContext { join: JoinId },
    #[error("inner-join iteration cannot be combined with grouping controls")]
    JoinGroupingUnsupported,
    /// A user-authored failure rule selected at least one item. Rule numbers
    /// are one-based and follow declaration order.
    #[error(
        "mapping failure rule {rule}: {text}",
        text = message.as_deref().unwrap_or("mapping exception was raised")
    )]
    MappingFailure {
        rule: usize,
        message: Option<String>,
    },
    /// A graph expression raised an exception at this exact node. This is
    /// independent of the ordered pre-target failure-rule scan.
    #[error(
        "node {node}: mapping exception: {text}",
        text = message.as_deref().unwrap_or("mapping exception was raised")
    )]
    MappingException {
        node: NodeId,
        message: Option<String>,
    },
    #[error("{function:?} aggregate overflowed the integer range")]
    AggregateIntegerOverflow { function: mapping::AggregateOp },
    #[error("{function:?} aggregate encountered or produced a non-finite number")]
    AggregateNonFinite { function: mapping::AggregateOp },
    #[error("{function:?} aggregate cannot accept a {found} value")]
    AggregateUnsupportedScalar {
        function: mapping::AggregateOp,
        found: &'static str,
    },
    #[error("{function:?} aggregate: {source}")]
    AggregateDecimal {
        function: mapping::AggregateOp,
        source: ir::DecimalError,
    },
    #[error(transparent)]
    Function(#[from] functions::FunctionError),
}

impl From<mapping::FilterMapAdmissionError> for EngineError {
    fn from(error: mapping::FilterMapAdmissionError) -> Self {
        Self::FilterMapAdmission(Box::new(error))
    }
}

/// Runs `project`'s scope tree against `source`, producing one target
/// instance.
pub fn run(project: &Project, source: &Instance) -> Result<Instance, EngineError> {
    Ok(run_outputs_internal(project, source, Vec::new(), None)?.primary)
}

/// Runs every target declared by `project`.
pub fn run_outputs(project: &Project, source: &Instance) -> Result<ExecutionOutputs, EngineError> {
    run_outputs_internal(project, source, Vec::new(), None)
}

/// Evaluates only one selected target.
pub fn run_selected_target(
    project: &Project,
    source: &Instance,
    selection: TargetSelection<'_>,
) -> Result<SelectedTargetOutput, EngineError> {
    run_selected_target_internal(project, source, Vec::new(), None, selection)
}

/// Whether interpreter evaluation may use retained host-input previews.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ExecutionPurpose {
    /// Uses supplied host values and connected defaults, ignoring previews.
    #[default]
    Run,
    /// Uses each host node's preview when its named host value is absent.
    Preview,
}

/// Options forwarded to a host XML serializer when evaluating
/// `Node::XmlSerialize` or `Node::OwnedXmlSerialize`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XmlSerializeOptions<'a> {
    pub declaration: bool,
    pub indent: bool,
    pub default_namespace: Option<&'a str>,
}

/// Host-supplied XML serializer used when a mapping graph evaluates
/// `Node::XmlSerialize` or `Node::OwnedXmlSerialize`.
pub trait XmlSerializer {
    fn serialize_xml(
        &self,
        schema: &ir::SchemaNode,
        instance: &Instance,
        options: XmlSerializeOptions<'_>,
    ) -> Result<String, String>;
}

/// Host values and explicit purpose available to runtime graph nodes.
#[derive(Clone, Copy)]
pub struct ExecutionContext<'a> {
    mapping_file_path: Option<&'a Path>,
    main_mapping_file_path: Option<&'a Path>,
    current_datetime: Option<&'a str>,
    parameters: Option<&'a RuntimeParameters>,
    purpose: ExecutionPurpose,
    dynamic_source_loader: Option<&'a dyn DynamicSourceLoader>,
    xml_serializer: Option<&'a dyn XmlSerializer>,
    format_validators: FormatValidationRegistry<'a>,
    trace_sink: Option<&'a dyn TraceSink>,
    debug_hook: Option<&'a dyn DebugHook>,
    owned_source_limits: OwnedSourceLimits,
    filter_map_limits: FilterMapLimits,
    filter_map_cancellation: Option<&'a dyn FilterMapCancellation>,
    policy: &'a ExecutionPolicy,
    invocation_counter_limits: Option<functions::InvocationCounterLimits>,
}

static TRUSTED: ExecutionPolicy = ExecutionPolicy::Trusted;
impl<'a> ExecutionContext<'a> {
    /// Context carrying no mapping file paths, useful for hosts that supply
    /// callbacks (such as an XML serializer) without path runtime values.
    pub fn bare() -> Self {
        Self {
            mapping_file_path: None,
            main_mapping_file_path: None,
            current_datetime: None,
            parameters: None,
            purpose: ExecutionPurpose::Run,
            dynamic_source_loader: None,
            xml_serializer: None,
            format_validators: FormatValidationRegistry::empty(),
            trace_sink: None,
            debug_hook: None,
            owned_source_limits: OwnedSourceLimits::default(),
            filter_map_limits: FilterMapLimits::default(),
            filter_map_cancellation: None,
            policy: &TRUSTED,
            invocation_counter_limits: None,
        }
    }

    /// Uses one path for both the active and top-level mapping.
    pub fn new(mapping_file_path: &'a Path) -> Self {
        Self::with_main_mapping_file_path(mapping_file_path, mapping_file_path)
    }

    /// Distinguishes a reusable mapping's path from its top-level caller.
    pub fn with_main_mapping_file_path(
        mapping_file_path: &'a Path,
        main_mapping_file_path: &'a Path,
    ) -> Self {
        Self {
            mapping_file_path: Some(mapping_file_path),
            main_mapping_file_path: Some(main_mapping_file_path),
            ..Self::bare()
        }
    }

    /// Supplies one stable XML `dateTime` lexical value for the run.
    pub fn with_current_datetime(mut self, current_datetime: &'a str) -> Self {
        self.current_datetime = Some(current_datetime);
        self
    }

    /// Supplies bounded named scalar inputs for runtime-parameter nodes.
    pub fn with_parameters(mut self, parameters: &'a RuntimeParameters) -> Self {
        self.parameters = Some(parameters);
        self
    }

    /// Enables bounded counters; each mapping call still creates fresh state.
    pub fn with_invocation_counter_limits(
        mut self,
        limits: functions::InvocationCounterLimits,
    ) -> Self {
        self.invocation_counter_limits = Some(limits);
        self
    }

    /// Selects whether host nodes may use their retained lexical previews.
    /// Supplied host values, including Null, always take precedence.
    pub fn with_purpose(mut self, purpose: ExecutionPurpose) -> Self {
        self.purpose = purpose;
        self
    }

    pub const fn purpose(&self) -> ExecutionPurpose {
        self.purpose
    }

    /// Supplies lazy typed-source loading for dynamic secondary inputs.
    pub fn with_dynamic_source_loader(mut self, loader: &'a dyn DynamicSourceLoader) -> Self {
        self.dynamic_source_loader = Some(loader);
        self
    }

    /// Supplies the XML serializer used by `XmlSerialize` and `OwnedXmlSerialize` nodes.
    pub fn with_xml_serializer(mut self, serializer: &'a dyn XmlSerializer) -> Self {
        self.xml_serializer = Some(serializer);
        self
    }

    /// Supplies host format validators checked before primary-document execution.
    pub fn with_format_validators(mut self, validators: FormatValidationRegistry<'a>) -> Self {
        self.format_validators = validators;
        self
    }

    /// Supplies an optional synchronous observer for successful graph values.
    pub fn with_trace_sink(mut self, sink: &'a dyn TraceSink) -> Self {
        self.trace_sink = Some(sink);
        self
    }

    /// Supplies an optional synchronous hook before ordinary target-field
    /// insertions. A host may pause in the callback and cancel the run.
    pub fn with_debug_hook(mut self, hook: &'a dyn DebugHook) -> Self {
        self.debug_hook = Some(hook);
        self
    }

    /// Supplies the owned-source metadata limits for both admission and evaluation.
    pub fn with_owned_source_limits(mut self, limits: OwnedSourceLimits) -> Self {
        self.owned_source_limits = limits;
        self
    }

    /// Lowers filter/map's run-wide item/work ceilings. This does not affect
    /// ordinary generator paths or add a project-serialized setting.
    pub fn with_filter_map_limits(mut self, limits: FilterMapLimits) -> Self {
        self.filter_map_limits = limits;
        self
    }

    /// Checks cancellation before filter/map work only, including reached UDF
    /// calls. A checker does not forcibly interrupt an in-progress builtin.
    pub fn with_filter_map_cancellation(mut self, checker: &'a dyn FilterMapCancellation) -> Self {
        self.filter_map_cancellation = Some(checker);
        self
    }

    /// Selects the host authority profile. Trusted is the default; see
    /// `docs/design/execution-profiles.md` for what restricted governs.
    pub fn with_policy(mut self, policy: &'a ExecutionPolicy) -> Self {
        self.policy = policy;
        self
    }

    fn value(self, value: RuntimeValue) -> Option<Value> {
        match value {
            RuntimeValue::MappingFilePath => self
                .mapping_file_path
                .map(|path| Value::String(path.to_string_lossy().into_owned())),
            RuntimeValue::MainMappingFilePath => self
                .main_mapping_file_path
                .map(|path| Value::String(path.to_string_lossy().into_owned())),
            RuntimeValue::CurrentDateTime => self
                .current_datetime
                .map(|value| Value::String(value.to_string())),
        }
    }
}

/// Like [`run`], with host-provided runtime values.
pub fn run_with_context(
    project: &Project,
    source: &Instance,
    execution: &ExecutionContext<'_>,
) -> Result<Instance, EngineError> {
    Ok(run_outputs_internal(project, source, Vec::new(), Some(execution))?.primary)
}

/// Like [`run`], with named secondary sources. They form the outermost
/// context frame, so scope source paths and field paths reach them by name
/// through the usual outward fallback -- while anything the primary source
/// (or an inner scope item) defines still wins.
pub fn run_with_sources(
    project: &Project,
    source: &Instance,
    extras: Vec<(String, Instance)>,
) -> Result<Instance, EngineError> {
    Ok(run_outputs_internal(project, source, extras, None)?.primary)
}

/// Like [`run_with_sources`], with host-provided runtime values.
pub fn run_with_sources_and_context(
    project: &Project,
    source: &Instance,
    extras: Vec<(String, Instance)>,
    execution: &ExecutionContext<'_>,
) -> Result<Instance, EngineError> {
    Ok(run_outputs_internal(project, source, extras, Some(execution))?.primary)
}

/// Like [`run_outputs`], with named secondary sources and host values.
pub fn run_outputs_with_sources_and_context(
    project: &Project,
    source: &Instance,
    extras: Vec<(String, Instance)>,
    execution: &ExecutionContext<'_>,
) -> Result<ExecutionOutputs, EngineError> {
    run_outputs_internal(project, source, extras, Some(execution))
}

/// Like [`run_selected_target`], with named secondary sources and host values.
pub fn run_selected_target_with_sources_and_context(
    project: &Project,
    source: &Instance,
    extras: Vec<(String, Instance)>,
    execution: &ExecutionContext<'_>,
    selection: TargetSelection<'_>,
) -> Result<SelectedTargetOutput, EngineError> {
    run_selected_target_internal(project, source, extras, Some(execution), selection)
}

fn run_outputs_internal(
    project: &Project,
    source: &Instance,
    extras: Vec<(String, Instance)>,
    execution: Option<&ExecutionContext<'_>>,
) -> Result<ExecutionOutputs, EngineError> {
    admit_source_contract(project, source, extras.len(), execution)?;
    let preserve_scalars = project.validate_xml_scalar_output()?;
    let admission =
        source_ownership::admit_project_with_limits(project, None, owned_source_limits(execution))?;
    evaluate_run(
        project,
        source,
        extras,
        execution,
        admission.used_owned,
        |program, context| {
            let primary = eval_scope::eval_scope_with_scalar_output(
                program,
                &project.root,
                Some(&project.target),
                context,
                &[],
                &project.extra_sources,
                execution.and_then(|execution| execution.dynamic_source_loader),
                &TraceScope::primary(),
                preserve_scalars,
            )?;
            let mut targets = Vec::with_capacity(project.extra_targets.len());
            for (index, target) in project.extra_targets.iter().enumerate() {
                targets.push(NamedOutput {
                    name: target.name.clone(),
                    instance: eval_scope(
                        program,
                        &target.root,
                        Some(&target.schema),
                        context,
                        &[],
                        &project.extra_sources,
                        execution.and_then(|execution| execution.dynamic_source_loader),
                        &TraceScope::named(&target.name, index),
                    )?,
                });
            }
            Ok(ExecutionOutputs {
                primary,
                extras: targets,
            })
        },
    )
}

fn run_selected_target_internal(
    project: &Project,
    source: &Instance,
    extras: Vec<(String, Instance)>,
    execution: Option<&ExecutionContext<'_>>,
    selection: TargetSelection<'_>,
) -> Result<SelectedTargetOutput, EngineError> {
    admit_source_contract(project, source, extras.len(), execution)?;
    let preserve_scalars = project.validate_xml_scalar_output()?;
    let named_target = required_sources::selected_target(project, selection)?;
    let admission = source_ownership::admit_project_with_limits(
        project,
        Some(selection),
        owned_source_limits(execution),
    )?;
    evaluate_run(
        project,
        source,
        extras,
        execution,
        admission.used_owned,
        |program, context| match named_target {
            None => eval_scope::eval_scope_with_scalar_output(
                program,
                &project.root,
                Some(&project.target),
                context,
                &[],
                &project.extra_sources,
                execution.and_then(|execution| execution.dynamic_source_loader),
                &TraceScope::primary(),
                preserve_scalars,
            )
            .map(SelectedTargetOutput::Primary),
            Some(target) => {
                let index = project
                    .extra_targets
                    .iter()
                    .position(|candidate| std::ptr::eq(candidate, target))
                    .expect("selected target belongs to this project");
                eval_scope(
                    program,
                    &target.root,
                    Some(&target.schema),
                    context,
                    &[],
                    &project.extra_sources,
                    execution.and_then(|execution| execution.dynamic_source_loader),
                    &TraceScope::named(&target.name, index),
                )
                .map(|instance| {
                    SelectedTargetOutput::Named(NamedOutput {
                        name: target.name.clone(),
                        instance,
                    })
                })
            }
        },
    )
}

fn admit_source_contract(
    project: &Project,
    source: &Instance,
    supplied_extras: usize,
    execution: Option<&ExecutionContext<'_>>,
) -> Result<(), EngineError> {
    if let Some(plan) = admit_source_contract_bindings(project, supplied_extras, execution)? {
        plan.validate_input(source, 0, 0)?;
    }
    Ok(())
}

fn admit_source_contract_bindings(
    project: &Project,
    supplied_extras: usize,
    execution: Option<&ExecutionContext<'_>>,
) -> Result<Option<mapping::ClosedPrimarySourcePlan>, EngineError> {
    if project.execution_contract.is_some() {
        // Reject supplied bindings independently of declared extras. Do not
        // construct runtime frames, load sources, evaluate failures or trace values.
        if supplied_extras != 0 {
            return Err(mapping::SourceContractViolation {
                path: Vec::new(),
                reason: mapping::SourceContractReason::UnexpectedBinding,
            }
            .into());
        }
        if execution
            .and_then(|context| context.parameters)
            .is_some_and(|parameters| !parameters.values.is_empty())
        {
            return Err(mapping::SourceContractViolation {
                path: Vec::new(),
                reason: mapping::SourceContractReason::UnexpectedParameter,
            }
            .into());
        }
        return Ok(project.validate_execution_contract()?);
    }
    Ok(None)
}

fn owned_source_limits(execution: Option<&ExecutionContext<'_>>) -> OwnedSourceLimits {
    execution
        .map(|context| context.owned_source_limits)
        .unwrap_or_default()
}

fn evaluate_run<R>(
    project: &Project,
    source: &Instance,
    extras: Vec<(String, Instance)>,
    execution: Option<&ExecutionContext<'_>>,
    used_owned: bool,
    evaluate: impl FnOnce(eval_expr::EvalProgram<'_>, &[&Instance]) -> Result<R, EngineError>,
) -> Result<R, EngineError> {
    project.validate_filter_map_v1()?;
    let issues = validate::validate_filter_map_contexts(project);
    if !issues.is_empty() {
        return Err(EngineError::FilterMapContext { issues });
    }
    let runtime_frame = Instance::Group(
        (execution
            .into_iter()
            .flat_map(|execution| {
                [
                    RuntimeValue::MappingFilePath,
                    RuntimeValue::MainMappingFilePath,
                    RuntimeValue::CurrentDateTime,
                ]
                .into_iter()
                .filter_map(|value| {
                    execution.value(value).map(|instance| {
                        (runtime_field(value).to_string(), Instance::Scalar(instance))
                    })
                })
            })
            .chain(execution.into_iter().flat_map(|execution| {
                execution
                    .parameters
                    .into_iter()
                    .flat_map(RuntimeParameters::iter)
                    .map(|(name, value)| {
                        (
                            runtime_parameter_field(name),
                            Instance::Scalar(value.clone()),
                        )
                    })
            }))
            .collect::<Vec<_>>())
        .into(),
    );
    let extras_frame = Instance::Group((extras).into());
    let context = [&runtime_frame, &extras_frame, source];
    let roots = used_owned
        .then(|| {
            owned_context::SourceRoots::new(
                project,
                source,
                &extras_frame,
                owned_source_limits(execution),
            )
        })
        .transpose()
        .map_err(|source| EngineError::OwnedSourceAccess {
            node: None,
            scope: None,
            source,
        })?;
    let owned = roots.as_ref().map(owned_context::OwnedContext::new);
    let owned_trace_registry = roots
        .as_ref()
        .map(|roots| trace::TraceOwnedRegistry::new(project, roots));
    let first_failure_reported = Cell::new(false);
    // One state per execution, not per reusable project or host context.
    #[cfg(any(feature = "json-projections", test))]
    let json_projections = RefCell::new(functions::JsonArrayProjections::default());
    let invocation_counters = execution
        .and_then(|execution| execution.invocation_counter_limits)
        .map(|limits| RefCell::new(functions::InvocationCounters::new(limits)));
    let filter_map_run_state = filter_map::FilterMapRunState::new(
        execution.map_or_else(FilterMapLimits::default, |execution| {
            execution.filter_map_limits
        }),
        execution.and_then(|execution| execution.filter_map_cancellation),
    );
    let restricted = execution.and_then(|execution| execution.policy.restricted());
    let budget = restricted.map(|policy| policy::BudgetMeter::new(policy.budgets()));
    let program = eval_expr::EvalProgram::new(
        &project.graph,
        &project.user_functions,
        execution.and_then(|execution| execution.trace_sink),
        &first_failure_reported,
    )
    .with_filter_map_run_state(&filter_map_run_state)
    .with_invocation_counters(invocation_counters.as_ref())
    .with_primary_source(source)
    .with_debug_hook(execution.and_then(|execution| execution.debug_hook))
    .with_xml_serializer(execution.and_then(|execution| execution.xml_serializer))
    .with_purpose(execution.map_or(ExecutionPurpose::Run, ExecutionContext::purpose))
    .with_restricted_policy(restricted, budget.as_ref());
    #[cfg(any(feature = "json-projections", test))]
    let program = program.with_json_projections(&json_projections);
    let program = match owned.as_ref() {
        Some(owned) => program.with_owned_context(owned),
        None => program,
    };
    let program = match owned_trace_registry.as_ref() {
        Some(registry) => program.with_owned_trace_registry(registry),
        None => program,
    };
    failure::evaluate(program, &project.failure_rules, &context)?;
    evaluate(program, &context)
}

#[cfg(test)]
#[path = "tests/source_ownership.rs"]
mod source_ownership_tests;

#[cfg(test)]
#[path = "tests/adjacency_tree.rs"]
mod adjacency_tree_tests;
#[cfg(test)]
#[path = "tests/aggregate.rs"]
mod aggregate_tests;
#[cfg(test)]
#[path = "tests/anchored_join.rs"]
mod anchored_join_tests;
#[cfg(test)]
#[path = "tests/collection.rs"]
mod collection_tests;
#[cfg(test)]
#[path = "tests/core.rs"]
mod core_tests;
#[cfg(test)]
#[path = "tests/debug.rs"]
mod debug_tests;
#[cfg(test)]
#[path = "tests/dynamic_document_output.rs"]
mod dynamic_document_output_tests;

#[cfg(test)]
#[path = "tests/computed_join.rs"]
mod computed_join_tests;
#[cfg(test)]
#[path = "tests/document_collections.rs"]
mod document_collection_tests;
#[cfg(test)]
#[path = "tests/dynamic_source_fault.rs"]
mod dynamic_source_fault_tests;
#[cfg(test)]
#[path = "tests/dynamic_source.rs"]
mod dynamic_source_tests;
#[cfg(test)]
#[path = "tests/dynamic_target.rs"]
mod dynamic_target_tests;
#[cfg(test)]
#[path = "tests/failure.rs"]
mod failure_tests;
#[cfg(test)]
#[path = "tests/filter_map_model.rs"]
mod filter_map_model_tests;
#[cfg(test)]
#[path = "tests/filter_map.rs"]
mod filter_map_tests;
#[cfg(test)]
#[path = "tests/frame_view.rs"]
mod frame_view_tests;
#[cfg(test)]
#[path = "tests/group_blocks.rs"]
mod group_blocks_tests;
#[cfg(test)]
#[path = "tests/group_boundaries.rs"]
mod group_boundaries_tests;
#[cfg(test)]
#[path = "tests/group_multihop.rs"]
mod group_multihop_tests;
#[cfg(test)]
#[path = "tests/group_starting.rs"]
mod group_starting_tests;
#[cfg(test)]
#[path = "tests/identity_iteration.rs"]
mod identity_iteration_tests;
#[cfg(test)]
#[path = "tests/iteration_output.rs"]
mod iteration_output_tests;
#[cfg(test)]
#[path = "tests/join.rs"]
mod join_tests;
#[cfg(test)]
#[path = "tests/json_tuple_frames.rs"]
mod json_tuple_frame_tests;
#[cfg(test)]
#[path = "tests/optional_presence.rs"]
mod optional_presence_tests;

#[cfg(test)]
#[path = "tests/owned_adjacency_tree.rs"]
mod owned_adjacency_tree_tests;
#[cfg(test)]
#[path = "tests/owned_join_aggregates.rs"]
mod owned_join_aggregate_tests;
#[cfg(test)]
#[path = "tests/owned_join.rs"]
mod owned_join_tests;
#[cfg(test)]
#[path = "tests/owned_join_tuples.rs"]
mod owned_join_tuple_tests;
#[cfg(test)]
#[path = "tests/owned_path_hierarchy.rs"]
mod owned_path_hierarchy_tests;
#[cfg(test)]
#[path = "tests/owned_xml_mixed_construction.rs"]
mod owned_xml_mixed_construction_tests;
#[cfg(test)]
#[path = "tests/owned_xml_mixed_content.rs"]
mod owned_xml_mixed_content_tests;
#[cfg(test)]
#[path = "tests/owned_xml_serialize.rs"]
mod owned_xml_serialize_tests;
#[cfg(test)]
#[path = "tests/path_hierarchy.rs"]
mod path_hierarchy_tests;
#[cfg(test)]
#[path = "tests/raise.rs"]
mod raise_tests;
#[cfg(test)]
#[path = "tests/recursive_filter.rs"]
mod recursive_filter_tests;
#[cfg(test)]
#[path = "tests/repeated_scalar.rs"]
mod repeated_scalar_tests;
#[cfg(test)]
#[path = "tests/runtime_parameters.rs"]
mod runtime_parameter_tests;
#[cfg(test)]
#[path = "tests/scalar_sequence_saved_design203_internal.rs"]
mod scalar_sequence_saved_design203_internal_tests;
#[cfg(test)]
#[path = "tests/scalar_union.rs"]
mod scalar_union_tests;
#[cfg(test)]
#[path = "tests/sequence_aggregate.rs"]
mod sequence_aggregate_tests;
#[cfg(test)]
#[path = "tests/sequence_context.rs"]
mod sequence_context_tests;
#[cfg(test)]
#[path = "tests/sequence_exists.rs"]
mod sequence_exists_tests;
#[cfg(test)]
#[path = "tests/sequence_item_at.rs"]
mod sequence_item_at_tests;
#[cfg(test)]
#[path = "tests/sequence_windows.rs"]
mod sequence_windows_tests;
#[cfg(test)]
#[path = "tests/singleton_frames.rs"]
mod singleton_frames_tests;
#[cfg(test)]
#[path = "tests/singleton_join.rs"]
mod singleton_join_tests;
#[cfg(test)]
#[path = "tests/target_selection.rs"]
mod target_selection_tests;
#[cfg(test)]
#[path = "tests/trace_source_rows.rs"]
mod trace_source_row_tests;
#[cfg(test)]
#[path = "tests/trace.rs"]
mod trace_tests;
#[cfg(test)]
#[path = "tests/user_function.rs"]
mod user_function_tests;
#[cfg(test)]
#[path = "tests/xml_owned_absence.rs"]
mod xml_owned_absence_tests;

#[cfg(test)]
#[path = "tests/owned_collection.rs"]
mod owned_collection_tests;

#[cfg(test)]
#[path = "tests/owned_source_basic.rs"]
mod owned_source_basic_tests;

#[cfg(test)]
#[path = "tests/owned_group_by.rs"]
mod owned_group_by_tests;

#[cfg(test)]
#[path = "tests/owned_group_adjacent_by.rs"]
mod owned_group_adjacent_by_tests;

#[cfg(test)]
#[path = "tests/owned_group_starting_with.rs"]
mod owned_group_starting_with_tests;

#[cfg(test)]
#[path = "tests/owned_sequence_item_at.rs"]
mod owned_sequence_item_at_tests;

#[cfg(test)]
#[path = "tests/owned_document_path.rs"]
mod owned_document_path_tests;
#[cfg(test)]
#[path = "tests/owned_dynamic_field.rs"]
mod owned_dynamic_field_tests;
#[cfg(test)]
#[path = "tests/owned_dynamic_loading.rs"]
mod owned_dynamic_loading_tests;
#[cfg(test)]
#[path = "tests/owned_failure_iteration.rs"]
mod owned_failure_iteration_tests;

#[cfg(test)]
#[path = "tests/owned_sequence_exists.rs"]
mod owned_sequence_exists_tests;

#[cfg(test)]
#[path = "tests/owned_collection_aggregates.rs"]
mod owned_collection_aggregates_tests;
#[cfg(test)]
#[path = "tests/owned_lookup_find.rs"]
mod owned_lookup_find_tests;

#[cfg(test)]
#[path = "tests/owned_sequence_aggregate.rs"]
mod owned_sequence_aggregate_tests;

#[cfg(test)]
#[path = "tests/owned_recursive_collect.rs"]
mod owned_recursive_collect_tests;
#[cfg(test)]
#[path = "tests/owned_recursive_filter.rs"]
mod owned_recursive_filter_tests;
#[cfg(test)]
#[path = "tests/owned_source_context.rs"]
mod owned_source_context_tests;

#[cfg(test)]
#[path = "tests/primary_root_named.rs"]
mod primary_root_named_tests;
