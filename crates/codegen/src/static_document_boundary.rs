//! Complete static JSON/X12/EDIFACT endpoint admission for physical output.

use std::collections::BTreeSet;
use std::fmt;

use codegen_schema::CodecError;
use ir::SchemaNode;
use mapping::{Project, ScopeIteration};

use crate::{
    MAX_EMBEDDED_JSON_SCHEMA_BYTES, Program, ProgramValidationError, TargetConstruction,
    TargetScope, X12BoundaryOptions, X12BoundaryPolicyError, X12BoundarySide,
};

#[cfg(test)]
mod tests;

/// A codec selected from one endpoint's explicit physical identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentBoundaryFormat {
    Json,
    X12,
    Edifact,
}

/// Failure admitting or validating a static EDIFACT boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdifactBoundaryError {
    message: String,
}

impl EdifactBoundaryError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for EdifactBoundaryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for EdifactBoundaryError {}

/// Host-supplied validator for static EDIFACT endpoints.
pub trait EdifactBoundaryValidator {
    fn validate_source(
        &self,
        schema: &SchemaNode,
        options: &mapping::FormatOptions,
    ) -> Result<(), EdifactBoundaryError>;

    fn validate_target(
        &self,
        schema: &SchemaNode,
        options: &mapping::FormatOptions,
    ) -> Result<(), EdifactBoundaryError>;
}

/// Explicit EDIFACT settings, retained without permitting unrelated adapters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdifactBoundaryOptions(String);

impl EdifactBoundaryOptions {
    /// Capture only explicitly selected, self-contained EDIFACT settings.
    /// Schema-dependent checks run when the complete boundary is admitted.
    pub fn from_format_options(
        options: &mapping::FormatOptions,
    ) -> Result<Self, EdifactBoundaryError> {
        use mapping::{EdiAutocomplete, EdiBoundaryKind, FormatOptions};
        if [
            options.edi_value_constraints.len(),
            options.edi_implied_decimals.len(),
            options.edi_lexical_formats.len(),
        ]
        .into_iter()
        .any(|count| count > 10_000)
        {
            return Err(EdifactBoundaryError::new(
                "EDIFACT options exceed entry limit",
            ));
        }
        let accepted = FormatOptions {
            edi_kind: options
                .edi_kind
                .filter(|kind| *kind == EdiBoundaryKind::Edifact),
            lenient_segments: options.lenient_segments,
            edi_value_constraints: options.edi_value_constraints.clone(),
            edi_implied_decimals: options.edi_implied_decimals.clone(),
            edi_lexical_formats: options.edi_lexical_formats.clone(),
            mfd_decimal_input_names: options.mfd_decimal_input_names.clone(),
            mfd_optional_parser_input_names: options.mfd_optional_parser_input_names.clone(),
            edi_autocomplete: options
                .edi_autocomplete
                .as_ref()
                .filter(|value| matches!(value, EdiAutocomplete::Edifact(_)))
                .cloned(),
            ..FormatOptions::default()
        };
        if *options != accepted {
            return Err(EdifactBoundaryError::new(
                "static EDIFACT boundary has unsupported or unresolved format options",
            ));
        }
        let encoded = serde_json::to_string(options)
            .map_err(|error| EdifactBoundaryError::new(error.to_string()))?;
        if encoded.len() > MAX_EMBEDDED_JSON_SCHEMA_BYTES {
            return Err(EdifactBoundaryError::new(
                "EDIFACT options exceed descriptor byte limit",
            ));
        }
        Ok(Self(encoded))
    }
}

/// Retained physical policy for exactly one declared endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocumentBoundaryOptions {
    Json,
    X12(X12BoundaryOptions),
    Edifact(EdifactBoundaryOptions),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedDocumentBoundaryOptions {
    pub name: String,
    pub options: DocumentBoundaryOptions,
}

/// Names must equal the complete Program declarations in declaration order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticDocumentBoundaryPolicy {
    pub source: DocumentBoundaryOptions,
    pub target: DocumentBoundaryOptions,
    pub extra_sources: Vec<NamedDocumentBoundaryOptions>,
    pub extra_targets: Vec<NamedDocumentBoundaryOptions>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentBoundaryDescriptor {
    pub format: DocumentBoundaryFormat,
    pub descriptor: String,
    /// Raw FormatOptions JSON for EDIFACT; empty for the JSON/X12 descriptors
    /// whose established wire formats already contain all required policy.
    pub options_descriptor: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedDocumentBoundaryDescriptor {
    pub name: String,
    pub boundary: DocumentBoundaryDescriptor,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticDocumentBoundaryProfile {
    pub source: DocumentBoundaryDescriptor,
    pub target: DocumentBoundaryDescriptor,
    pub extra_sources: Vec<NamedDocumentBoundaryDescriptor>,
    pub extra_targets: Vec<NamedDocumentBoundaryDescriptor>,
}

/// Exact endpoint ownership retained around codec and EDI policy causes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StaticDocumentBoundaryOwner {
    Source,
    NamedSource { index: usize, name: String },
    Target,
    NamedTarget { index: usize, name: String },
}

impl StaticDocumentBoundaryOwner {
    fn side(&self) -> X12BoundarySide {
        match self {
            Self::Source | Self::NamedSource { .. } => X12BoundarySide::Source,
            Self::Target | Self::NamedTarget { .. } => X12BoundarySide::Target,
        }
    }
}

#[derive(Debug)]
pub enum StaticDocumentBoundaryError {
    NoX12Boundary,
    PolicyNames {
        field: &'static str,
    },
    ProgramField {
        field: &'static str,
    },
    EmbeddedSchema {
        owner: StaticDocumentBoundaryOwner,
        error: CodecError,
    },
    X12 {
        owner: StaticDocumentBoundaryOwner,
        error: Box<X12BoundaryPolicyError>,
    },
    Edifact {
        owner: StaticDocumentBoundaryOwner,
        error: EdifactBoundaryError,
    },
    Validation(ProgramValidationError),
}

impl fmt::Display for StaticDocumentBoundaryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoX12Boundary => formatter.write_str(
                "static document adapters require at least one declared X12 or EDIFACT endpoint",
            ),
            Self::PolicyNames { field } => write!(
                formatter,
                "static document {field} policy names must exactly match declaration order"
            ),
            Self::ProgramField { field } => write!(
                formatter,
                "static document program field {field} is unsupported"
            ),
            Self::EmbeddedSchema { owner, error } => {
                write!(formatter, "static document {owner:?} descriptor: {error}")
            }
            Self::X12 { owner, error } => {
                write!(formatter, "static document {owner:?} X12 boundary: {error}")
            }
            Self::Edifact { owner, error } => write!(
                formatter,
                "static document {owner:?} EDIFACT boundary: {error}"
            ),
            Self::Validation(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for StaticDocumentBoundaryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::EmbeddedSchema { error, .. } => Some(error),
            Self::X12 { error, .. } => Some(error.as_ref()),
            Self::Edifact { error, .. } => Some(error),
            Self::Validation(error) => Some(error),
            _ => None,
        }
    }
}

struct Endpoint<'a> {
    owner: StaticDocumentBoundaryOwner,
    schema: &'a SchemaNode,
    options: &'a DocumentBoundaryOptions,
}

fn names<'a>(
    declared: impl Iterator<Item = &'a str>,
    policies: &[NamedDocumentBoundaryOptions],
    field: &'static str,
) -> Result<(), StaticDocumentBoundaryError> {
    let declared = declared.collect::<Vec<_>>();
    let mut seen = BTreeSet::new();
    if declared.len() != policies.len()
        || declared
            .iter()
            .zip(policies)
            .any(|(name, policy)| *name != policy.name || !seen.insert(policy.name.as_str()))
    {
        return Err(StaticDocumentBoundaryError::PolicyNames { field });
    }
    Ok(())
}

fn endpoints<'a>(
    source: &'a SchemaNode,
    sources: impl Iterator<Item = (&'a str, &'a SchemaNode)>,
    target: &'a SchemaNode,
    targets: impl Iterator<Item = (&'a str, &'a SchemaNode)>,
    policy: &'a StaticDocumentBoundaryPolicy,
) -> Result<Vec<Endpoint<'a>>, StaticDocumentBoundaryError> {
    let sources = sources.collect::<Vec<_>>();
    let targets = targets.collect::<Vec<_>>();
    names(
        sources.iter().map(|(name, _)| *name),
        &policy.extra_sources,
        "extra_sources",
    )?;
    names(
        targets.iter().map(|(name, _)| *name),
        &policy.extra_targets,
        "extra_targets",
    )?;
    let mut result = vec![Endpoint {
        owner: StaticDocumentBoundaryOwner::Source,
        schema: source,
        options: &policy.source,
    }];
    result.extend(
        sources
            .into_iter()
            .zip(&policy.extra_sources)
            .enumerate()
            .map(|(index, ((name, schema), options))| Endpoint {
                owner: StaticDocumentBoundaryOwner::NamedSource {
                    index,
                    name: name.into(),
                },
                schema,
                options: &options.options,
            }),
    );
    result.push(Endpoint {
        owner: StaticDocumentBoundaryOwner::Target,
        schema: target,
        options: &policy.target,
    });
    result.extend(
        targets
            .into_iter()
            .zip(&policy.extra_targets)
            .enumerate()
            .map(|(index, ((name, schema), options))| Endpoint {
                owner: StaticDocumentBoundaryOwner::NamedTarget {
                    index,
                    name: name.into(),
                },
                schema,
                options: &options.options,
            }),
    );
    if !result.iter().any(|endpoint| {
        matches!(
            endpoint.options,
            DocumentBoundaryOptions::X12(_) | DocumentBoundaryOptions::Edifact(_)
        )
    }) {
        return Err(StaticDocumentBoundaryError::NoX12Boundary);
    }
    Ok(result)
}

fn prepare(
    endpoints: Vec<Endpoint<'_>>,
    edifact_validator: Option<&dyn EdifactBoundaryValidator>,
) -> Result<StaticDocumentBoundaryProfile, StaticDocumentBoundaryError> {
    // Every schema is borrowed and bounded before ordinary validation or any
    // recursive schema copy. The codec's exact depth/size causes stay intact.
    let mut encoded = Vec::with_capacity(endpoints.len());
    for endpoint in &endpoints {
        if matches!(endpoint.options, DocumentBoundaryOptions::X12(_)) {
            crate::x12_boundary::preflight_schema_bounds(endpoint.schema, endpoint.owner.side())
                .map_err(|error| StaticDocumentBoundaryError::X12 {
                    owner: endpoint.owner.clone(),
                    error: Box::new(error),
                })?;
        }
        encoded.push(
            codegen_schema::encode(endpoint.schema, MAX_EMBEDDED_JSON_SCHEMA_BYTES).map_err(
                |error| StaticDocumentBoundaryError::EmbeddedSchema {
                    owner: endpoint.owner.clone(),
                    error,
                },
            )?,
        );
    }
    let mut source = None;
    let mut target = None;
    let mut extra_sources = Vec::new();
    let mut extra_targets = Vec::new();
    for (endpoint, descriptor) in endpoints.into_iter().zip(encoded) {
        let boundary = match endpoint.options {
            DocumentBoundaryOptions::Json => DocumentBoundaryDescriptor {
                format: DocumentBoundaryFormat::Json,
                descriptor,
                options_descriptor: String::new(),
            },
            DocumentBoundaryOptions::X12(options) => DocumentBoundaryDescriptor {
                format: DocumentBoundaryFormat::X12,
                options_descriptor: String::new(),
                descriptor: crate::x12_boundary::descriptor(
                    endpoint.schema,
                    Some(options),
                    endpoint.owner.side(),
                )
                .map_err(|error| StaticDocumentBoundaryError::X12 {
                    owner: endpoint.owner.clone(),
                    error: Box::new(error),
                })?,
            },
            DocumentBoundaryOptions::Edifact(options) => {
                let parsed: mapping::FormatOptions =
                    serde_json::from_str(&options.0).map_err(|error| {
                        StaticDocumentBoundaryError::Edifact {
                            owner: endpoint.owner.clone(),
                            error: EdifactBoundaryError::new(error.to_string()),
                        }
                    })?;
                let validator =
                    edifact_validator.ok_or_else(|| StaticDocumentBoundaryError::Edifact {
                        owner: endpoint.owner.clone(),
                        error: EdifactBoundaryError::new(
                            "static EDIFACT boundary requires a host EDIFACT validator",
                        ),
                    })?;
                let validated = if matches!(
                    endpoint.owner,
                    StaticDocumentBoundaryOwner::Source
                        | StaticDocumentBoundaryOwner::NamedSource { .. }
                ) {
                    validator.validate_source(endpoint.schema, &parsed)
                } else {
                    validator.validate_target(endpoint.schema, &parsed)
                };
                validated.map_err(|error| StaticDocumentBoundaryError::Edifact {
                    owner: endpoint.owner.clone(),
                    error,
                })?;
                let descriptor = serde_json::to_string(endpoint.schema).map_err(|error| {
                    StaticDocumentBoundaryError::Edifact {
                        owner: endpoint.owner.clone(),
                        error: EdifactBoundaryError::new(error.to_string()),
                    }
                })?;
                if descriptor.len() > MAX_EMBEDDED_JSON_SCHEMA_BYTES {
                    return Err(StaticDocumentBoundaryError::Edifact {
                        owner: endpoint.owner.clone(),
                        error: EdifactBoundaryError::new(
                            "EDIFACT schema exceeds descriptor byte limit",
                        ),
                    });
                }
                DocumentBoundaryDescriptor {
                    format: DocumentBoundaryFormat::Edifact,
                    descriptor,
                    options_descriptor: options.0.clone(),
                }
            }
        };
        match endpoint.owner {
            StaticDocumentBoundaryOwner::Source => source = Some(boundary),
            StaticDocumentBoundaryOwner::Target => target = Some(boundary),
            StaticDocumentBoundaryOwner::NamedSource { name, .. } => {
                extra_sources.push(NamedDocumentBoundaryDescriptor { name, boundary })
            }
            StaticDocumentBoundaryOwner::NamedTarget { name, .. } => {
                extra_targets.push(NamedDocumentBoundaryDescriptor { name, boundary })
            }
        }
    }
    Ok(StaticDocumentBoundaryProfile {
        source: source.expect("the complete borrowed endpoint table contains its primary source"),
        target: target.expect("the complete borrowed endpoint table contains its primary target"),
        extra_sources,
        extra_targets,
    })
}

fn single_output(
    schema: &SchemaNode,
    repeating: bool,
    iterating: bool,
) -> Result<(), StaticDocumentBoundaryError> {
    if schema.repeating || repeating || iterating {
        return Err(StaticDocumentBoundaryError::ProgramField {
            field: "document_iteration",
        });
    }
    Ok(())
}

/// Borrow and admit complete Project descriptors before ordinary lowering can
/// recursively validate or copy caller-constructed schemas. Graph validation
/// still belongs to lowering; this function executes no mapping.
///
/// EDIFACT endpoints require [`prepare_static_document_project_boundaries_with`].
pub fn prepare_static_document_project_boundaries(
    project: &Project,
    policy: &StaticDocumentBoundaryPolicy,
) -> Result<StaticDocumentBoundaryProfile, StaticDocumentBoundaryError> {
    prepare_static_document_project_boundaries_inner(project, policy, None)
}

/// Like [`prepare_static_document_project_boundaries`], using `edifact_validator`
/// to validate declared EDIFACT endpoints.
pub fn prepare_static_document_project_boundaries_with(
    project: &Project,
    policy: &StaticDocumentBoundaryPolicy,
    edifact_validator: &dyn EdifactBoundaryValidator,
) -> Result<StaticDocumentBoundaryProfile, StaticDocumentBoundaryError> {
    prepare_static_document_project_boundaries_inner(project, policy, Some(edifact_validator))
}

fn prepare_static_document_project_boundaries_inner(
    project: &Project,
    policy: &StaticDocumentBoundaryPolicy,
    edifact_validator: Option<&dyn EdifactBoundaryValidator>,
) -> Result<StaticDocumentBoundaryProfile, StaticDocumentBoundaryError> {
    let table = endpoints(
        &project.source,
        project
            .extra_sources
            .iter()
            .map(|side| (side.name.as_str(), &side.schema)),
        &project.target,
        project
            .extra_targets
            .iter()
            .map(|side| (side.name.as_str(), &side.schema)),
        policy,
    )?;
    if project
        .extra_sources
        .iter()
        .any(|source| source.dynamic_path.is_some())
    {
        return Err(StaticDocumentBoundaryError::ProgramField {
            field: "dynamic_source",
        });
    }
    single_output(
        &project.target,
        false,
        !matches!(project.root.iteration, ScopeIteration::None),
    )?;
    for target in &project.extra_targets {
        single_output(
            &target.schema,
            false,
            !matches!(target.root.iteration, ScopeIteration::None),
        )?;
    }
    prepare(table, edifact_validator)
}

fn no_dynamic_documents(root: &TargetScope) -> Result<(), StaticDocumentBoundaryError> {
    let mut pending = vec![root];
    while let Some(scope) = pending.pop() {
        if let Some(iteration) = &scope.iteration {
            if iteration.dynamic_document_iteration().is_some() {
                return Err(StaticDocumentBoundaryError::ProgramField {
                    field: "dynamic_target",
                });
            }
            if let Some(segments) = iteration.concatenated() {
                pending.extend(segments.iter());
            }
        }
        pending.extend(scope.children.iter());
        if let TargetConstruction::DynamicGroup { children, .. } = &scope.construction {
            pending.extend(children.iter().map(|child| &child.scope));
        }
    }
    Ok(())
}

/// Prepare every own descriptor and then prove complete ordinary mapping
/// semantics. Unused sources and unselected targets remain mandatory endpoints.
///
/// EDIFACT endpoints require [`prepare_static_document_boundary_with`].
pub fn prepare_static_document_boundary(
    program: &Program,
    policy: &StaticDocumentBoundaryPolicy,
) -> Result<StaticDocumentBoundaryProfile, StaticDocumentBoundaryError> {
    prepare_static_document_boundary_inner(program, policy, None)
}

/// Like [`prepare_static_document_boundary`], using `edifact_validator` to
/// validate declared EDIFACT endpoints.
pub fn prepare_static_document_boundary_with(
    program: &Program,
    policy: &StaticDocumentBoundaryPolicy,
    edifact_validator: &dyn EdifactBoundaryValidator,
) -> Result<StaticDocumentBoundaryProfile, StaticDocumentBoundaryError> {
    prepare_static_document_boundary_inner(program, policy, Some(edifact_validator))
}

fn prepare_static_document_boundary_inner(
    program: &Program,
    policy: &StaticDocumentBoundaryPolicy,
    edifact_validator: Option<&dyn EdifactBoundaryValidator>,
) -> Result<StaticDocumentBoundaryProfile, StaticDocumentBoundaryError> {
    let table = endpoints(
        &program.source,
        program
            .extra_sources
            .iter()
            .map(|side| (side.name.as_str(), &side.source)),
        &program.target,
        program
            .extra_targets
            .iter()
            .map(|side| (side.name.as_str(), &side.target)),
        policy,
    )?;
    if program.xml_boundary.is_some() {
        return Err(StaticDocumentBoundaryError::ProgramField {
            field: "xml_boundary",
        });
    }
    if program
        .extra_sources
        .iter()
        .any(|source| source.dynamic.is_some())
    {
        return Err(StaticDocumentBoundaryError::ProgramField {
            field: "dynamic_source",
        });
    }
    single_output(
        &program.target,
        program.root.repeating,
        program.root.iteration.is_some(),
    )?;
    for target in &program.extra_targets {
        single_output(
            &target.target,
            target.root.repeating,
            target.root.iteration.is_some(),
        )?;
    }
    let profile = prepare(table, edifact_validator)?;
    no_dynamic_documents(&program.root)?;
    for target in &program.extra_targets {
        no_dynamic_documents(&target.root)?;
    }
    crate::validate_program(program).map_err(StaticDocumentBoundaryError::Validation)?;
    Ok(profile)
}
