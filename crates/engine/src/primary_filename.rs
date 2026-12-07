//! Source-independent evaluation; selection, loading and parsing stay host-owned.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use ir::{Instance, ScalarType, Value};
use mapping::{
    DocumentProject, GlobalFilename, NodeId, PrimaryFilenameError, Project, RuntimeValue,
};
use thiserror::Error;

use crate::{EngineError, ExecutionContext, ExecutionPurpose, RuntimeParameters};

/// Evaluated runtime filenames for one project's primary and named endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointFilenames {
    pub primary: Option<String>,
    pub extras: Vec<(String, String)>,
}

#[derive(Debug, Error, PartialEq)]
pub enum PrimaryFilenameEvaluationError {
    #[error(transparent)]
    Plan(#[from] PrimaryFilenameError),
    #[error(transparent)]
    Parameter(#[from] EngineError),
    #[error("primary filename node {node} must produce a string, got {found}")]
    NonStringResult { node: NodeId, found: &'static str },
}

/// Evaluate a literal or global parameter before acquiring any source document.
///
/// Retained preview values are never used, even when the execution context is
/// configured for preview. This function preserves the selected text exactly;
/// it does not interpret paths, enumerate files, parse content or run the mapper.
/// Success is not validation or admission of the embedded mapping body.
pub fn evaluate_primary_filename(
    document: &DocumentProject,
    execution: &ExecutionContext<'_>,
) -> Result<String, PrimaryFilenameEvaluationError> {
    crate::admit_source_contract_bindings(document.project(), 0, Some(execution))?;
    evaluate_filename(
        document.global_filename()?,
        document.primary_source().filename,
        execution,
    )
}

/// Resolve the explicit output transport without opening or publishing a file.
pub fn evaluate_output_filename(
    document: &DocumentProject,
    execution: &ExecutionContext<'_>,
) -> Result<Option<String>, PrimaryFilenameEvaluationError> {
    crate::admit_source_contract_bindings(document.project(), 0, Some(execution))?;
    document
        .global_output_filename()?
        .map(|filename| {
            evaluate_filename(
                filename,
                document.output_filename().expect("output filename"),
                execution,
            )
        })
        .transpose()
}

fn evaluate_filename(
    filename: GlobalFilename<'_>,
    node: NodeId,
    execution: &ExecutionContext<'_>,
) -> Result<String, PrimaryFilenameEvaluationError> {
    match filename {
        GlobalFilename::Literal(text) => Ok(text.to_string()),
        GlobalFilename::Parameter(name) => {
            let value = execution
                .parameters
                .and_then(|parameters| parameters.values.get(name))
                .ok_or_else(|| EngineError::MissingRuntimeParameter {
                    node,
                    name: name.to_string(),
                })?;
            let coerced = crate::eval_expr::coerce_value_map_input(value, ScalarType::String)
                .ok_or_else(|| EngineError::RuntimeParameterType {
                    node,
                    name: name.to_string(),
                    expected: ScalarType::String,
                    found: value.type_name(),
                })?;
            match coerced {
                Value::String(text) => Ok(text),
                _ => Err(PrimaryFilenameEvaluationError::NonStringResult {
                    node,
                    found: value.type_name(),
                }),
            }
        }
    }
}

/// Evaluates all source `endpoint_filename` expressions (primary + extra
/// sources) without requiring any parsed source document.
pub fn evaluate_source_endpoint_filenames(
    project: &Project,
    execution: &ExecutionContext<'_>,
) -> Result<EndpointFilenames, PrimaryFilenameEvaluationError> {
    let empty = Instance::Group(Default::default());
    let primary = project
        .source_options
        .endpoint_filename
        .map(|node| evaluate_endpoint_node(project, node, &empty, &[], execution))
        .transpose()?;
    let mut extras = Vec::new();
    for source in &project.extra_sources {
        if let Some(node) = source.options.endpoint_filename {
            let path = evaluate_endpoint_node(project, node, &empty, &[], execution)?;
            extras.push((source.name.clone(), path));
        }
    }
    Ok(EndpointFilenames { primary, extras })
}

/// Evaluates all target `endpoint_filename` expressions (primary + extra
/// targets) against the loaded source instance(s) and shared execution context.
pub fn evaluate_target_endpoint_filenames(
    project: &Project,
    source: &Instance,
    extra_sources: &[(&str, &Instance)],
    execution: &ExecutionContext<'_>,
) -> Result<EndpointFilenames, PrimaryFilenameEvaluationError> {
    let primary = project
        .target_options
        .endpoint_filename
        .map(|node| evaluate_endpoint_node(project, node, source, extra_sources, execution))
        .transpose()?;
    let mut extras = Vec::new();
    for target in &project.extra_targets {
        if let Some(node) = target.options.endpoint_filename {
            let path = evaluate_endpoint_node(project, node, source, extra_sources, execution)?;
            extras.push((target.name.clone(), path));
        }
    }
    Ok(EndpointFilenames { primary, extras })
}

fn evaluate_endpoint_node(
    project: &Project,
    node: NodeId,
    source: &Instance,
    extra_sources: &[(&str, &Instance)],
    execution: &ExecutionContext<'_>,
) -> Result<String, PrimaryFilenameEvaluationError> {
    if !project.graph.nodes.contains_key(&node) {
        return Err(PrimaryFilenameError::MissingNode { node }.into());
    }
    let runtime_frame = Instance::Group(
        [
            RuntimeValue::MappingFilePath,
            RuntimeValue::MainMappingFilePath,
            RuntimeValue::CurrentDateTime,
        ]
        .into_iter()
        .filter_map(|value| {
            execution
                .value(value)
                .map(|v| (crate::runtime_field(value).to_string(), Instance::Scalar(v)))
        })
        .chain(
            execution
                .parameters
                .into_iter()
                .flat_map(RuntimeParameters::iter)
                .map(|(name, value)| {
                    (
                        crate::runtime_parameter_field(name),
                        Instance::Scalar(value.clone()),
                    )
                }),
        )
        .collect::<Vec<_>>()
        .into(),
    );
    let extras_frame = Instance::Group(
        extra_sources
            .iter()
            .map(|(name, instance)| ((*name).to_string(), (*instance).clone()))
            .collect::<Vec<_>>()
            .into(),
    );
    let context = [&runtime_frame, &extras_frame, source];
    let first_failure_reported = Cell::new(false);
    #[cfg(any(feature = "json-projections", test))]
    let json_projections = RefCell::new(functions::JsonArrayProjections::default());
    let invocation_counters = execution
        .invocation_counter_limits
        .map(|limits| RefCell::new(functions::InvocationCounters::new(limits)));
    let restricted = execution.policy.restricted();
    let budget = restricted.map(|policy| crate::policy::BudgetMeter::new(policy.budgets()));
    let program = crate::eval_expr::EvalProgram::new(
        &project.graph,
        &project.user_functions,
        execution.trace_sink,
        &first_failure_reported,
    )
    .with_invocation_counters(invocation_counters.as_ref())
    .with_primary_source(source)
    .with_xml_serializer(execution.xml_serializer)
    .with_purpose(ExecutionPurpose::Run)
    .with_restricted_policy(restricted, budget.as_ref());
    #[cfg(any(feature = "json-projections", test))]
    let program = program.with_json_projections(&json_projections);
    let mut in_progress = HashSet::new();
    let value = crate::eval_expr::eval_expr(program, node, &context, &[], &mut in_progress)?;
    match value {
        Value::String(text) => {
            DocumentProject::validate_endpoint_text(node, &text)?;
            Ok(text)
        }
        other => Err(PrimaryFilenameEvaluationError::NonStringResult {
            node,
            found: other.type_name(),
        }),
    }
}
