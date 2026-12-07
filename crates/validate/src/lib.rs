//! Static structural validation for ferrule projects, primary documents, and pipelines.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use mapping::{Project, XbrlBoundaryMode};

/// Maximum nesting depth permitted for user-defined function calls.
pub const MAX_USER_FUNCTION_DEPTH: usize = 64;

mod adjacency_tree;
mod copy_rows;
mod dynamic_loading;
mod generated_positions;
mod graph;
mod join;
mod mixed_content;
mod node_inputs;
mod options;
mod owner;
mod pipeline;
mod presence;
mod primary_root;
mod schema;
mod scope;
pub mod scope_slots;
mod sequence_contexts;
mod sequences;
mod sqlite_read;
mod swift_options;
mod user_function;

pub use pipeline::{
    PipelinePlan, PipelineValidationIssue, plan_pipeline, plan_pipeline_with, validate_pipeline,
    validate_pipeline_with,
};

use graph::{validate_cycles, validate_graph};
use options::{
    validate_csv_dialect_options, validate_external_source_options, validate_idoc_native_options,
    validate_inactive_root_xml_read_options, validate_json5_options,
    validate_structured_edi_options, validate_target_options, validate_wsdl_options,
    validate_xbrl_options, validate_xlsx_options, validate_xml_schema_hint_options,
};
use schema::validate_schema;
use scope::{ScopeSchemas, validate_scope};
use swift_options::{SwiftSide, validate_swift_options};
use user_function::validate_user_functions;

pub use owner::{
    ValidationEndpoint, ValidationOwner, ValidationSchemaLocation, ValidationSchemaStep,
    ValidationScopeLocation, ValidationScopeStep,
};

/// One actionable problem found before a mapping is executed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    pub location: String,
    pub message: String,
    /// Optional machine-readable owner; display text remains unchanged.
    pub owner: Option<ValidationOwner>,
}

impl ValidationIssue {
    pub fn new(location: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            location: location.into(),
            message: message.into(),
            owner: None,
        }
    }

    pub(crate) fn with_owner(mut self, owner: ValidationOwner) -> Self {
        self.owner = Some(owner);
        self
    }
}

/// Apply an enclosing owner without replacing a more specific nested owner.
pub(crate) fn own_issues(issues: &mut [ValidationIssue], owner: ValidationOwner) {
    for issue in issues {
        if issue.owner.is_none() {
            issue.owner = Some(owner.clone());
        }
    }
}

impl fmt::Display for ValidationIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.location, self.message)
    }
}

pub(crate) fn validate_builtin_call(
    location: &str,
    function: &str,
    argument_count: usize,
    issues: &mut Vec<ValidationIssue>,
) {
    let Some(definition) = functions::builtin(function) else {
        issues.push(ValidationIssue::new(
            location,
            format!("unknown function `{function}`"),
        ));
        return;
    };
    if definition.accepts_arity(argument_count) {
        return;
    }

    let arity = definition.arity;
    let expected = match (arity.maximum(), arity.step()) {
        (Some(maximum), _) if arity.minimum() == maximum => {
            format!("exactly {} argument(s)", arity.minimum())
        }
        (Some(maximum), _) => format!("{} to {maximum} argument(s)", arity.minimum()),
        (None, Some(1)) => format!("at least {} argument(s)", arity.minimum()),
        (None, Some(step)) => format!(
            "{} argument(s), then complete groups of {step}",
            arity.minimum()
        ),
        (None, None) => format!("at least {} argument(s)", arity.minimum()),
    };
    issues.push(ValidationIssue::new(
        location,
        format!("function `{function}` expects {expected}, got {argument_count}"),
    ));
}

pub(crate) fn validate_runtime_parameter_name(
    location: &str,
    name: &str,
    issues: &mut Vec<ValidationIssue>,
) {
    if name.is_empty() {
        issues.push(ValidationIssue::new(
            location,
            "runtime parameter name cannot be empty",
        ));
    } else if name.contains('\0') {
        issues.push(ValidationIssue::new(
            location,
            "runtime parameter name cannot contain NUL",
        ));
    } else if name.len() > mapping::MAX_RUNTIME_PARAMETER_NAME_BYTES {
        issues.push(ValidationIssue::new(
            location,
            format!(
                "runtime parameter name exceeds {} UTF-8 bytes",
                mapping::MAX_RUNTIME_PARAMETER_NAME_BYTES
            ),
        ));
    }
}

/// Check only lexical references to the new filter/map owner identities.
/// Structural descriptor admission runs first at the public execution boundary.
/// This does not enable unrelated legacy graph/schema/UDF validation at runtime.
pub fn validate_filter_map_contexts(project: &Project) -> Vec<ValidationIssue> {
    let items = project
        .filter_map_v1_descriptors()
        .into_iter()
        .flat_map(|descriptor| [descriptor.source.item(), descriptor.item])
        .collect();
    let mut issues = Vec::new();
    sequences::validate_project(project, &items, &mut issues);
    sequences::validate_filter_map_item_at(project, &items, &mut issues);
    issues
}

/// Whether a boundary validated by a [`FormatValidator`] is a source or target.
#[derive(Clone, Copy)]
pub enum BoundarySide<'a> {
    Source,
    Target(&'a mapping::Scope),
}

/// Endpoint details passed to a host-supplied [`FormatValidator`].
#[derive(Clone, Copy)]
pub struct BoundaryValidationContext<'a> {
    pub location: &'a str,
    pub schema: &'a ir::SchemaNode,
    pub options: &'a mapping::FormatOptions,
    pub path: Option<&'a str>,
    pub side: BoundarySide<'a>,
}

/// Host-supplied format validation hook invoked by [`validate_with`] and
/// [`validate_primary_document_with`].
pub trait FormatValidator: Sync {
    fn validate_boundary(
        &self,
        _context: &BoundaryValidationContext<'_>,
        _issues: &mut Vec<ValidationIssue>,
    ) {
    }

    fn validate_primary_document(
        &self,
        _document: &mapping::DocumentProject,
        _issues: &mut Vec<ValidationIssue>,
    ) {
    }
}

/// Host-supplied registry of format validators invoked during validation.
#[derive(Clone, Copy, Default)]
pub struct FormatValidationRegistry<'a> {
    validators: &'a [&'a dyn FormatValidator],
}

impl<'a> FormatValidationRegistry<'a> {
    pub const fn empty() -> Self {
        Self { validators: &[] }
    }

    pub const fn new(validators: &'a [&'a dyn FormatValidator]) -> Self {
        Self { validators }
    }

    fn validate_boundary(
        self,
        context: &BoundaryValidationContext<'_>,
        issues: &mut Vec<ValidationIssue>,
    ) {
        for validator in self.validators {
            validator.validate_boundary(context, issues);
        }
    }

    fn validate_primary_document(
        self,
        document: &mapping::DocumentProject,
        issues: &mut Vec<ValidationIssue>,
    ) {
        for validator in self.validators {
            validator.validate_primary_document(document, issues);
        }
    }
}

/// Checks owned endpoint schema identities without opening execution capability.
/// Checks graph integrity, source/target paths, scope references, builtin
/// names and arities, and cycles without reading input data or evaluating
/// expressions.
pub fn validate(project: &Project) -> Vec<ValidationIssue> {
    validate_with(project, FormatValidationRegistry::empty())
}

/// Like [`validate`], additionally running every host-supplied format validator
/// in `validators` against each source and target boundary.
pub fn validate_with(
    project: &Project,
    validators: FormatValidationRegistry<'_>,
) -> Vec<ValidationIssue> {
    validate_in_document_context(project, false, validators)
}

/// Validate a filename plan's mapping with its explicitly selected document-set
/// context. Ordinary projects keep their existing source-path admission rules.
pub fn validate_primary_document(document: &mapping::DocumentProject) -> Vec<ValidationIssue> {
    validate_primary_document_with(document, FormatValidationRegistry::empty())
}

/// Like [`validate_primary_document`], additionally running every host-supplied
/// format validator in `validators`.
pub fn validate_primary_document_with(
    document: &mapping::DocumentProject,
    validators: FormatValidationRegistry<'_>,
) -> Vec<ValidationIssue> {
    if document.project().execution_contract.is_some()
        && document
            .primary_route()
            .is_ok_and(|route| route.shape != mapping::PrimaryDocumentShape::Document)
    {
        return vec![ValidationIssue::new(
            "execution contract",
            mapping::SourceContractViolation {
                path: Vec::new(),
                reason: mapping::SourceContractReason::UnsupportedModel,
            }
            .to_string(),
        )];
    }
    let document_set = document.primary_route().is_ok_and(|route| {
        matches!(
            route.format,
            mapping::PrimaryDocumentFormat::Json | mapping::PrimaryDocumentFormat::Edi(_)
        ) && route.shape == mapping::PrimaryDocumentShape::DocumentSet
    });
    // Bound format-specific document schemas before recursive mapping validation.
    let mut issues = Vec::new();
    validators.validate_primary_document(document, &mut issues);
    if issues.is_empty() {
        validate_in_document_context(document.project(), document_set, validators)
    } else {
        issues
    }
}

fn validate_in_document_context(
    project: &Project,
    document_set: bool,
    validators: FormatValidationRegistry<'_>,
) -> Vec<ValidationIssue> {
    if let Err(error) = project.validate_execution_contract() {
        return vec![ValidationIssue::new(
            "execution contract",
            error.to_string(),
        )];
    }
    let mut issues = Vec::new();
    if let Err(error) = project.validate_xml_scalar_output() {
        issues.push(ValidationIssue::new("XML scalar output", error.to_string()));
    }
    if project.root.produces_documents() && project.target_path.is_some() {
        issues.push(
            ValidationIssue::new(
                "target path",
                "a dynamic target path cannot be combined with a stored target path",
            )
            .with_owner(ValidationOwner::Endpoint(ValidationEndpoint::Target)),
        );
    }
    let source_options_start = issues.len();
    validate_xml_schema_hint_options(
        "source format options",
        &project.source_options,
        false,
        &mut issues,
    );
    validate_inactive_root_xml_read_options(
        "source format options",
        &project.source_options,
        &project.source,
        project.source_path.as_deref(),
        true,
        &mut issues,
    );
    validate_csv_dialect_options(
        "source format options",
        &project.source_options,
        &mut issues,
    );
    validate_json5_options(
        "source format options",
        &project.source_options,
        &mut issues,
    );
    validate_xbrl_options(
        "source format options",
        &project.source_options,
        XbrlBoundaryMode::ExternalSource,
        &mut issues,
    );
    validate_external_source_options(
        "source format options",
        &project.source_options,
        true,
        &mut issues,
    );
    validate_structured_edi_options(
        "source format options",
        &project.source_options,
        &mut issues,
    );
    validate_idoc_native_options(
        "source format options",
        &project.source_options,
        &project.source,
        &mut issues,
    );
    validate_endpoint_filename(
        project,
        "source format options",
        project.source_options.endpoint_filename,
        true,
        false,
        &mut issues,
    );
    validate_swift_options(
        "source format options",
        &project.source_options,
        SwiftSide::Source,
        &mut issues,
    );
    validators.validate_boundary(
        &BoundaryValidationContext {
            location: "source format options",
            schema: &project.source,
            options: &project.source_options,
            path: project.source_path.as_deref(),
            side: BoundarySide::Source,
        },
        &mut issues,
    );
    validate_xlsx_options(
        "source format options",
        &project.source_options,
        &project.source,
        true,
        &mut issues,
    );
    validate_wsdl_options(
        "source format options",
        &project.source_options,
        true,
        &mut issues,
    );
    own_issues(
        &mut issues[source_options_start..],
        ValidationOwner::Endpoint(ValidationEndpoint::Source),
    );
    let target_options_start = issues.len();
    validate_inactive_root_xml_read_options(
        "target format options",
        &project.target_options,
        &project.target,
        project.target_path.as_deref(),
        false,
        &mut issues,
    );
    validate_csv_dialect_options(
        "target format options",
        &project.target_options,
        &mut issues,
    );
    validate_target_options(
        "target format options",
        &project.target_options,
        &mut issues,
    );
    validate_idoc_native_options(
        "target format options",
        &project.target_options,
        &project.target,
        &mut issues,
    );
    validate_swift_options(
        "target format options",
        &project.target_options,
        SwiftSide::Target(&project.root),
        &mut issues,
    );
    validators.validate_boundary(
        &BoundaryValidationContext {
            location: "target format options",
            schema: &project.target,
            options: &project.target_options,
            path: project.target_path.as_deref(),
            side: BoundarySide::Target(&project.root),
        },
        &mut issues,
    );
    validate_xlsx_options(
        "target format options",
        &project.target_options,
        &project.target,
        false,
        &mut issues,
    );
    validate_wsdl_options(
        "target format options",
        &project.target_options,
        false,
        &mut issues,
    );
    validate_endpoint_filename(
        project,
        "target format options",
        project.target_options.endpoint_filename,
        false,
        project.root.produces_documents(),
        &mut issues,
    );
    own_issues(
        &mut issues[target_options_start..],
        ValidationOwner::Endpoint(ValidationEndpoint::Target),
    );
    if let Some(layout) = &project.source_options.pdf
        && layout.schema() != project.source
    {
        issues.push(
            ValidationIssue::new(
                "source format options",
                "PDF extraction layout does not match the source schema",
            )
            .with_owner(ValidationOwner::Endpoint(ValidationEndpoint::Source)),
        );
    }
    validate_schema(
        "source schema",
        &project.source,
        &ValidationSchemaLocation::root(ValidationEndpoint::Source),
        &mut Vec::new(),
        &mut issues,
    );
    validate_schema(
        "target schema",
        &project.target,
        &ValidationSchemaLocation::root(ValidationEndpoint::Target),
        &mut Vec::new(),
        &mut issues,
    );
    let mut target_names = BTreeSet::new();
    for (index, target) in project.extra_targets.iter().enumerate() {
        let start = issues.len();
        let endpoint = ValidationEndpoint::NamedTarget {
            index,
            name: target.name.clone(),
        };
        let name = target.name.trim();
        if name.is_empty() {
            issues.push(ValidationIssue::new(
                "extra target",
                "extra target name cannot be empty",
            ));
        } else if !target_names.insert(name) {
            issues.push(ValidationIssue::new(
                format!("extra target `{name}`"),
                "extra target name is duplicated",
            ));
        }
        validate_csv_dialect_options(
            &format!("extra target `{name}` format options"),
            &target.options,
            &mut issues,
        );
        validate_inactive_root_xml_read_options(
            &format!("extra target `{name}` format options"),
            &target.options,
            &target.schema,
            target.path.as_deref(),
            false,
            &mut issues,
        );
        validate_target_options(
            &format!("extra target `{name}` format options"),
            &target.options,
            &mut issues,
        );
        validate_idoc_native_options(
            &format!("extra target `{name}` format options"),
            &target.options,
            &target.schema,
            &mut issues,
        );
        let target_options_location = format!("extra target `{name}` format options");
        validate_swift_options(
            &target_options_location,
            &target.options,
            SwiftSide::Target(&target.root),
            &mut issues,
        );
        validators.validate_boundary(
            &BoundaryValidationContext {
                location: &target_options_location,
                schema: &target.schema,
                options: &target.options,
                path: target.path.as_deref(),
                side: BoundarySide::Target(&target.root),
            },
            &mut issues,
        );
        validate_xlsx_options(
            &format!("extra target `{name}` format options"),
            &target.options,
            &target.schema,
            false,
            &mut issues,
        );
        validate_wsdl_options(
            &format!("extra target `{name}` format options"),
            &target.options,
            false,
            &mut issues,
        );
        validate_schema(
            &format!("extra target `{name}` schema"),
            &target.schema,
            &ValidationSchemaLocation::root(endpoint.clone()),
            &mut Vec::new(),
            &mut issues,
        );
        if target.root.produces_documents() && target.path.is_some() {
            issues.push(ValidationIssue::new(
                format!("extra target `{name}` path"),
                "a dynamic target path cannot be combined with a stored target path",
            ));
        }
        validate_endpoint_filename(
            project,
            &format!("extra target `{name}` format options"),
            target.options.endpoint_filename,
            false,
            target.root.produces_documents(),
            &mut issues,
        );
        own_issues(&mut issues[start..], ValidationOwner::Endpoint(endpoint));
    }
    let mut source_names = BTreeSet::new();
    for (index, source) in project.extra_sources.iter().enumerate() {
        let start = issues.len();
        let endpoint = ValidationEndpoint::NamedSource {
            index,
            name: source.name.clone(),
        };
        let name = source.name.trim();
        let location = format!("extra source `{name}`");
        if name.is_empty() {
            issues.push(ValidationIssue::new(
                "extra source",
                "extra source name cannot be empty",
            ));
        } else if !source_names.insert(name) {
            issues.push(ValidationIssue::new(
                &location,
                "extra source name is duplicated",
            ));
        }
        validate_xml_schema_hint_options(
            &format!("{location} format options"),
            &source.options,
            false,
            &mut issues,
        );
        validate_inactive_root_xml_read_options(
            &format!("{location} format options"),
            &source.options,
            &source.schema,
            Some(&source.path),
            true,
            &mut issues,
        );
        validate_csv_dialect_options(
            &format!("{location} format options"),
            &source.options,
            &mut issues,
        );
        validate_xbrl_options(
            &format!("{location} format options"),
            &source.options,
            XbrlBoundaryMode::ExternalSource,
            &mut issues,
        );
        validate_json5_options(
            &format!("{location} format options"),
            &source.options,
            &mut issues,
        );
        validate_external_source_options(
            &format!("{location} format options"),
            &source.options,
            true,
            &mut issues,
        );
        validate_structured_edi_options(
            &format!("{location} format options"),
            &source.options,
            &mut issues,
        );
        validate_idoc_native_options(
            &format!("{location} format options"),
            &source.options,
            &source.schema,
            &mut issues,
        );
        let source_options_location = format!("{location} format options");
        validate_swift_options(
            &source_options_location,
            &source.options,
            SwiftSide::Source,
            &mut issues,
        );
        validators.validate_boundary(
            &BoundaryValidationContext {
                location: &source_options_location,
                schema: &source.schema,
                options: &source.options,
                path: Some(&source.path),
                side: BoundarySide::Source,
            },
            &mut issues,
        );
        validate_xlsx_options(
            &format!("{location} format options"),
            &source.options,
            &source.schema,
            true,
            &mut issues,
        );
        validate_wsdl_options(
            &format!("{location} format options"),
            &source.options,
            true,
            &mut issues,
        );
        if let Some(layout) = &source.options.pdf
            && layout.schema() != source.schema
        {
            issues.push(ValidationIssue::new(
                format!("{location} format options"),
                "PDF extraction layout does not match the extra-source schema",
            ));
        }
        validate_schema(
            &format!("{location} schema"),
            &source.schema,
            &ValidationSchemaLocation::root(endpoint.clone()),
            &mut Vec::new(),
            &mut issues,
        );
        if let Some(dynamic) = &source.dynamic_path {
            if !project.graph.nodes.contains_key(&dynamic.node) {
                issues.push(ValidationIssue::new(
                    &location,
                    format!(
                        "dynamic path expression references missing node {}",
                        dynamic.node
                    ),
                ));
            }
            dynamic_loading::validate_driver(project, source, dynamic, &location, &mut issues);
        }
        validate_endpoint_filename(
            project,
            &format!("{location} format options"),
            source.options.endpoint_filename,
            true,
            source.dynamic_path.is_some(),
            &mut issues,
        );
        own_issues(&mut issues[start..], ValidationOwner::Endpoint(endpoint));
    }
    dynamic_loading::validate_references(project, &mut issues);
    sqlite_read::validate_sqlite_read(project, &mut issues);
    validate_user_functions(project, &mut issues);
    validate_graph(project, document_set, &mut issues);
    validate_cycles(&project.graph, &mut issues);
    validate_scope(
        project,
        &project.root,
        ScopeSchemas {
            target: Some(&project.target),
            parent_source: Some(&project.source),
            owner: &ValidationScopeLocation::root(ValidationEndpoint::Target),
            rooted: &[],
            document_root: true,
        },
        &mut Vec::new(),
        &[],
        &mut BTreeMap::new(),
        &mut issues,
    );
    for (index, target) in project.extra_targets.iter().enumerate() {
        validate_scope(
            project,
            &target.root,
            ScopeSchemas {
                target: Some(&target.schema),
                parent_source: Some(&project.source),
                owner: &ValidationScopeLocation::root(ValidationEndpoint::NamedTarget {
                    index,
                    name: target.name.clone(),
                }),
                rooted: &[],
                document_root: true,
            },
            &mut Vec::new(),
            &[],
            &mut BTreeMap::new(),
            &mut issues,
        );
    }
    issues
}

fn validate_endpoint_filename(
    project: &Project,
    location: &str,
    node: Option<mapping::NodeId>,
    is_source: bool,
    conflicts_with_dynamic: bool,
    issues: &mut Vec<ValidationIssue>,
) {
    let Some(node_id) = node else {
        return;
    };
    if conflicts_with_dynamic {
        issues.push(ValidationIssue::new(
            location,
            if is_source {
                "endpoint filename cannot be combined with a dynamic source path"
            } else {
                "endpoint filename cannot be combined with dynamic document output"
            },
        ));
    }
    let Some(root) = project.graph.nodes.get(&node_id) else {
        issues.push(ValidationIssue::new(
            location,
            format!("endpoint filename expression references missing node {node_id}"),
        ));
        return;
    };
    if let mapping::Node::Const { value } = root {
        match value {
            ir::Value::String(text) => {
                if let Err(error) = mapping::DocumentProject::validate_endpoint_text(node_id, text)
                {
                    issues.push(ValidationIssue::new(location, error.to_string()));
                }
            }
            _ => {
                issues.push(ValidationIssue::new(
                    location,
                    format!("endpoint filename node {node_id} must be a string"),
                ));
            }
        }
    }
    if is_source && !is_source_independent_expression(project, node_id) {
        issues.push(ValidationIssue::new(
            location,
            format!(
                "source endpoint filename node {node_id} cannot depend on source document data"
            ),
        ));
    }
}

fn is_source_independent_expression(project: &Project, root: mapping::NodeId) -> bool {
    let mut visited = BTreeSet::new();
    let mut visited_functions = BTreeSet::new();
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        let Some(node) = project.graph.nodes.get(&id) else {
            return false;
        };
        if let mapping::Node::UserFunctionCall { function, .. } = node
            && !is_source_independent_user_function(project, *function, &mut visited_functions)
        {
            return false;
        }
        let allowed = matches!(
            node,
            mapping::Node::Const { .. }
                | mapping::Node::RuntimeParameter { .. }
                | mapping::Node::RuntimeParameterDefault { .. }
                | mapping::Node::RuntimeValue { .. }
                | mapping::Node::If { .. }
                | mapping::Node::Call { .. }
                | mapping::Node::ValueMap { .. }
                | mapping::Node::UserFunctionCall { .. }
        );
        if !allowed {
            return false;
        }
        pending.extend(node.dependencies());
    }
    true
}

fn is_source_independent_user_function(
    project: &Project,
    id: mapping::FunctionId,
    visited: &mut BTreeSet<mapping::FunctionId>,
) -> bool {
    if !visited.insert(id) {
        return true;
    }
    let Some(function) = project.user_functions.get(&id) else {
        return false;
    };
    for node in function.body.nodes.values() {
        if let mapping::Node::UserFunctionCall {
            function: callee, ..
        } = node
            && !is_source_independent_user_function(project, *callee, visited)
        {
            return false;
        }
        let allowed = matches!(
            node,
            mapping::Node::Const { .. }
                | mapping::Node::FunctionParameter { .. }
                | mapping::Node::RuntimeParameter { .. }
                | mapping::Node::RuntimeParameterDefault { .. }
                | mapping::Node::RuntimeValue { .. }
                | mapping::Node::If { .. }
                | mapping::Node::Raise { .. }
                | mapping::Node::Call { .. }
                | mapping::Node::ValueMap { .. }
                | mapping::Node::UserFunctionCall { .. }
        );
        if !allowed {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod swift_tests;

#[cfg(test)]
mod owner_tests;

#[cfg(test)]
mod xlsx_grid_tests;
