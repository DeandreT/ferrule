//! File host for a typed mapping stage graph.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::{Context, bail};
use ir::SchemaNode;
use mapping::{FormatOptions, Pipeline, PipelineInput};

use crate::cancellation::{CancellableHook, check_cancelled};
use crate::read_set::ReadSet;
use crate::route_capability::{HostRoute, InputRole, PlannedPublication, RoutePlan};
use crate::{
    FilesystemPdfReader, OutputDestination, ProjectDynamicSourceLoader, TargetOutput,
    absolute_mapping_path, read_instance_with_pdf_reader, write_target_outputs,
};

/// One explicitly supplied host document. Paths follow the process working
/// directory, as they do for `ferrule run --input`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineHostFile {
    pub name: String,
    pub path: PathBuf,
}

/// One stage target selected for publication. `None` selects the primary
/// target; `Some(name)` selects an independent named target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineOutputFile {
    pub stage: String,
    pub target: Option<String>,
    pub path: PathBuf,
}

/// A host callback for pending writes in a named pipeline stage.
pub type PipelineStageDebugCallback<'a> =
    dyn Fn(&str, &engine::PendingTargetWrite) -> engine::DebugDecision + 'a;

/// A host callback after a graph node succeeds in a named stage.
pub type PipelineStageNodeDebugCallback<'a> =
    dyn Fn(&str, &engine::PendingNodeValue) -> engine::DebugDecision + 'a;

/// A host callback after a reusable-function body node succeeds in a stage.
pub type PipelineStageFunctionNodeDebugCallback<'a> =
    dyn Fn(&str, &engine::PendingFunctionNodeValue) -> engine::DebugDecision + 'a;

/// A host callback after a value reaches one recorded consumer input.
pub type PipelineStageInputDebugCallback<'a> =
    dyn Fn(&str, &engine::PendingNodeInput) -> engine::DebugDecision + 'a;

/// A host callback after a value reaches one reusable-function body input in a stage.
pub type PipelineStageFunctionInputDebugCallback<'a> =
    dyn Fn(&str, &engine::PendingFunctionNodeInput) -> engine::DebugDecision + 'a;

/// A host callback for the first failing main-graph evaluation in a stage.
pub type PipelineStageNodeFailureDebugCallback<'a> =
    dyn Fn(&str, &engine::PendingNodeFailure) -> engine::DebugDecision + 'a;

/// A host callback for the first failing reusable-function body node in a stage.
pub type PipelineStageFunctionFailureDebugCallback<'a> =
    dyn Fn(&str, &engine::PendingFunctionNodeFailure) -> engine::DebugDecision + 'a;

/// An optional exact source-field probe for the active pipeline stage.
pub type PipelineSourceFieldProbeCallback<'a> = dyn Fn(&str) -> Option<(usize, String)> + 'a;

/// A host observer for one interpreter trace event in a named pipeline stage.
pub type PipelineStageTraceCallback<'a> = dyn Fn(&str, engine::TraceEvent) + 'a;

/// Optional host values shared by every stage in one execution.
#[derive(Default)]
pub struct PipelineRunOptions<'a> {
    pub runtime_parameters: Option<&'a engine::RuntimeParameters>,
    /// A live write hook receives the ID of the stage being evaluated.
    pub stage_debug_hook: Option<&'a PipelineStageDebugCallback<'a>>,
    pub stage_node_debug_hook: Option<&'a PipelineStageNodeDebugCallback<'a>>,
    pub stage_function_node_debug_hook: Option<&'a PipelineStageFunctionNodeDebugCallback<'a>>,
    pub stage_input_debug_hook: Option<&'a PipelineStageInputDebugCallback<'a>>,
    pub stage_function_input_debug_hook: Option<&'a PipelineStageFunctionInputDebugCallback<'a>>,
    pub stage_node_failure_debug_hook: Option<&'a PipelineStageNodeFailureDebugCallback<'a>>,
    pub stage_function_failure_debug_hook:
        Option<&'a PipelineStageFunctionFailureDebugCallback<'a>>,
    pub stage_source_field_probe: Option<&'a PipelineSourceFieldProbeCallback<'a>>,
    pub stage_trace_sink: Option<&'a PipelineStageTraceCallback<'a>>,
    /// Optional capacity probe for constructing nested source-row snapshots.
    /// Trace events still reach `stage_trace_sink` when this returns false.
    pub stage_trace_source_row_capacity: Option<&'a dyn Fn() -> bool>,
    /// Called after every stage succeeds, before any selected output is staged.
    pub before_publish: Option<&'a dyn Fn() -> bool>,
    /// Host authority shared by every stage; `None` is the trusted default.
    /// Budgets are counted per stage evaluation.
    pub execution_policy: Option<&'a engine::ExecutionPolicy>,
    /// Host cancellation, independent of tracing and debugging: checked before
    /// each host acquisition, at interpreter control points and before
    /// publication. As for a file run it is admitted as debugging, and it
    /// cannot interrupt one synchronous parser.
    pub cancellation: Option<&'a AtomicBool>,
}

impl<'a> PipelineRunOptions<'a> {
    /// The observer contexts these options request from capability admission.
    pub fn observers(&self) -> engine::SourceOwnershipObservers {
        engine::SourceOwnershipObservers {
            tracing: self.stage_trace_sink.is_some(),
            debugging: self.requests_debug_hook() || self.cancellation.is_some(),
        }
    }

    pub(crate) fn requests_debug_hook(&self) -> bool {
        self.stage_debug_hook.is_some()
            || self.stage_node_debug_hook.is_some()
            || self.stage_function_node_debug_hook.is_some()
            || self.stage_input_debug_hook.is_some()
            || self.stage_function_input_debug_hook.is_some()
            || self.stage_node_failure_debug_hook.is_some()
            || self.stage_function_failure_debug_hook.is_some()
            || self.stage_source_field_probe.is_some()
    }

    pub fn with_stage_debug_hook(mut self, hook: &'a PipelineStageDebugCallback<'a>) -> Self {
        self.stage_debug_hook = Some(hook);
        self
    }

    pub fn with_stage_node_debug_hook(
        mut self,
        hook: &'a PipelineStageNodeDebugCallback<'a>,
    ) -> Self {
        self.stage_node_debug_hook = Some(hook);
        self
    }

    pub fn with_stage_function_node_debug_hook(
        mut self,
        hook: &'a PipelineStageFunctionNodeDebugCallback<'a>,
    ) -> Self {
        self.stage_function_node_debug_hook = Some(hook);
        self
    }

    pub fn with_stage_input_debug_hook(
        mut self,
        hook: &'a PipelineStageInputDebugCallback<'a>,
    ) -> Self {
        self.stage_input_debug_hook = Some(hook);
        self
    }

    pub fn with_stage_function_input_debug_hook(
        mut self,
        hook: &'a PipelineStageFunctionInputDebugCallback<'a>,
    ) -> Self {
        self.stage_function_input_debug_hook = Some(hook);
        self
    }

    pub fn with_stage_node_failure_debug_hook(
        mut self,
        hook: &'a PipelineStageNodeFailureDebugCallback<'a>,
    ) -> Self {
        self.stage_node_failure_debug_hook = Some(hook);
        self
    }

    pub fn with_stage_function_failure_debug_hook(
        mut self,
        hook: &'a PipelineStageFunctionFailureDebugCallback<'a>,
    ) -> Self {
        self.stage_function_failure_debug_hook = Some(hook);
        self
    }

    pub fn with_stage_source_field_probe(
        mut self,
        probe: &'a PipelineSourceFieldProbeCallback<'a>,
    ) -> Self {
        self.stage_source_field_probe = Some(probe);
        self
    }

    pub fn with_stage_trace_sink(mut self, sink: &'a PipelineStageTraceCallback<'a>) -> Self {
        self.stage_trace_sink = Some(sink);
        self
    }

    pub fn with_stage_trace_source_row_capacity(mut self, capacity: &'a dyn Fn() -> bool) -> Self {
        self.stage_trace_source_row_capacity = Some(capacity);
        self
    }

    pub fn with_before_publish(mut self, gate: &'a dyn Fn() -> bool) -> Self {
        self.before_publish = Some(gate);
        self
    }

    pub fn with_execution_policy(mut self, policy: &'a engine::ExecutionPolicy) -> Self {
        self.execution_policy = Some(policy);
        self
    }

    pub fn with_cancellation(mut self, cancellation: &'a AtomicBool) -> Self {
        self.cancellation = Some(cancellation);
        self
    }

    pub(crate) fn policy(&self) -> &'a engine::ExecutionPolicy {
        self.execution_policy
            .unwrap_or(&crate::execution_policy::TRUSTED)
    }
}

pub(crate) struct StageDebugHook<'a> {
    pub(crate) stage: RefCell<String>,
    pub(crate) hook: Option<&'a PipelineStageDebugCallback<'a>>,
    pub(crate) node_hook: Option<&'a PipelineStageNodeDebugCallback<'a>>,
    pub(crate) function_node_hook: Option<&'a PipelineStageFunctionNodeDebugCallback<'a>>,
    pub(crate) input_hook: Option<&'a PipelineStageInputDebugCallback<'a>>,
    pub(crate) function_input_hook: Option<&'a PipelineStageFunctionInputDebugCallback<'a>>,
    pub(crate) node_failure_hook: Option<&'a PipelineStageNodeFailureDebugCallback<'a>>,
    pub(crate) function_failure_hook: Option<&'a PipelineStageFunctionFailureDebugCallback<'a>>,
    pub(crate) probe: Option<&'a PipelineSourceFieldProbeCallback<'a>>,
}

impl engine::DebugHook for StageDebugHook<'_> {
    fn wants_node_values(&self) -> bool {
        self.node_hook.is_some()
    }

    fn wants_function_node_values(&self) -> bool {
        self.function_node_hook.is_some()
    }

    fn wants_node_inputs(&self) -> bool {
        self.input_hook.is_some()
    }

    fn wants_function_node_inputs(&self) -> bool {
        self.function_input_hook.is_some()
    }

    fn wants_node_failures(&self) -> bool {
        self.node_failure_hook.is_some()
    }

    fn wants_function_node_failures(&self) -> bool {
        self.function_failure_hook.is_some()
    }

    fn source_field_probe(&self) -> Option<(usize, String)> {
        self.probe.and_then(|probe| probe(&self.stage.borrow()))
    }

    fn before_target_write(&self, write: &engine::PendingTargetWrite) -> engine::DebugDecision {
        self.hook.map_or(engine::DebugDecision::Resume, |hook| {
            hook(&self.stage.borrow(), write)
        })
    }

    fn after_node_value(&self, node: &engine::PendingNodeValue) -> engine::DebugDecision {
        self.node_hook
            .map_or(engine::DebugDecision::Resume, |hook| {
                hook(&self.stage.borrow(), node)
            })
    }

    fn after_function_node_value(
        &self,
        node: &engine::PendingFunctionNodeValue,
    ) -> engine::DebugDecision {
        self.function_node_hook
            .map_or(engine::DebugDecision::Resume, |hook| {
                hook(&self.stage.borrow(), node)
            })
    }

    fn after_node_input(&self, input: &engine::PendingNodeInput) -> engine::DebugDecision {
        self.input_hook
            .map_or(engine::DebugDecision::Resume, |hook| {
                hook(&self.stage.borrow(), input)
            })
    }

    fn after_function_node_input(
        &self,
        input: &engine::PendingFunctionNodeInput,
    ) -> engine::DebugDecision {
        self.function_input_hook
            .map_or(engine::DebugDecision::Resume, |hook| {
                hook(&self.stage.borrow(), input)
            })
    }

    fn after_node_failure(&self, failure: &engine::PendingNodeFailure) -> engine::DebugDecision {
        self.node_failure_hook
            .map_or(engine::DebugDecision::Resume, |hook| {
                hook(&self.stage.borrow(), failure)
            })
    }

    fn after_function_node_failure(
        &self,
        failure: &engine::PendingFunctionNodeFailure,
    ) -> engine::DebugDecision {
        self.function_failure_hook
            .map_or(engine::DebugDecision::Resume, |hook| {
                hook(&self.stage.borrow(), failure)
            })
    }
}

pub(crate) struct StageTraceSink<'a> {
    pub(crate) stage: RefCell<String>,
    pub(crate) sink: &'a PipelineStageTraceCallback<'a>,
    pub(crate) source_row_capacity: Option<&'a dyn Fn() -> bool>,
}

impl engine::TraceSink for StageTraceSink<'_> {
    fn record(&self, event: engine::TraceEvent) {
        (self.sink)(&self.stage.borrow(), event);
    }

    fn wants_source_row(&self) -> bool {
        self.source_row_capacity.is_none_or(|capacity| capacity())
    }
}

/// One published file. Dynamic document targets may produce several artifacts
/// for a single selected stage target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineArtifact {
    pub stage: String,
    pub target: Option<String>,
    pub path: PathBuf,
    pub records_written: usize,
}

/// The complete stage execution order and only the explicitly published files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineRunOutcome {
    pub stages_executed: Vec<String>,
    pub artifacts: Vec<PipelineArtifact>,
}

/// Load a serialized [`Pipeline`], evaluate every stage, and atomically publish
/// the selected outputs after all stages succeed.
pub fn run_pipeline_file(
    pipeline_path: &Path,
    inputs: &[PipelineHostFile],
    outputs: &[PipelineOutputFile],
) -> anyhow::Result<PipelineRunOutcome> {
    run_pipeline_file_with_options(
        pipeline_path,
        inputs,
        outputs,
        &PipelineRunOptions::default(),
    )
}

/// Like [`run_pipeline_file`], with bounded typed runtime parameters available
/// to mappings in every stage.
pub fn run_pipeline_file_with_options(
    pipeline_path: &Path,
    inputs: &[PipelineHostFile],
    outputs: &[PipelineOutputFile],
    options: &PipelineRunOptions<'_>,
) -> anyhow::Result<PipelineRunOutcome> {
    let json = std::fs::read_to_string(pipeline_path)
        .with_context(|| format!("reading pipeline file {}", pipeline_path.display()))?;
    let pipeline = mapping::pipeline_file::decode_str(&json)
        .with_context(|| format!("parsing pipeline file {}", pipeline_path.display()))?;
    run_pipeline_value_with_options(&pipeline, pipeline_path, inputs, outputs, options)
}

/// Like [`run_pipeline_file_with_options`], with a caller-owned filesystem PDF reader.
pub fn run_pipeline_file_with_options_and_pdf_reader(
    pipeline_path: &Path,
    inputs: &[PipelineHostFile],
    outputs: &[PipelineOutputFile],
    options: &PipelineRunOptions<'_>,
    reader: &dyn FilesystemPdfReader,
) -> anyhow::Result<PipelineRunOutcome> {
    let json = std::fs::read_to_string(pipeline_path)
        .with_context(|| format!("reading pipeline file {}", pipeline_path.display()))?;
    let pipeline = mapping::pipeline_file::decode_str(&json)
        .with_context(|| format!("parsing pipeline file {}", pipeline_path.display()))?;
    run_pipeline_value_with_pdf_reader(
        &pipeline,
        pipeline_path,
        inputs,
        outputs,
        options,
        Some(reader),
    )
}

fn run_pipeline_value_with_options(
    pipeline: &Pipeline,
    pipeline_path: &Path,
    inputs: &[PipelineHostFile],
    outputs: &[PipelineOutputFile],
    options: &PipelineRunOptions<'_>,
) -> anyhow::Result<PipelineRunOutcome> {
    run_pipeline_value_with_pdf_reader(pipeline, pipeline_path, inputs, outputs, options, None)
}

fn run_pipeline_value_with_pdf_reader(
    pipeline: &Pipeline,
    pipeline_path: &Path,
    inputs: &[PipelineHostFile],
    outputs: &[PipelineOutputFile],
    options: &PipelineRunOptions<'_>,
    reader: Option<&dyn FilesystemPdfReader>,
) -> anyhow::Result<PipelineRunOutcome> {
    let PreparedPipeline {
        host_boundaries,
        paths,
        selected,
        plan: _,
    } = prepare_pipeline(pipeline, pipeline_path, inputs, outputs, options)?;
    let policy = options.policy();

    let mut read_set = ReadSet::new(pipeline_path);
    let mut hosts = BTreeMap::new();
    for (name, boundary) in &host_boundaries {
        check_cancelled(options.cancellation)?;
        let path = paths[name];
        let instance =
            read_instance_with_pdf_reader(path, boundary.schema, boundary.options, reader, policy)
                .with_context(|| format!("loading pipeline host input `{name}`"))?;
        read_set.push_source(path, &instance);
        hosts.insert((*name).to_owned(), instance);
    }
    check_cancelled(options.cancellation)?;

    let pipeline_dir = pipeline_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let runtime_path = absolute_mapping_path(pipeline_path)?;
    let main_mapping_path = match &pipeline.main_mapping_path {
        Some(path) => absolute_mapping_path(&pipeline_dir.join(path))?.into_owned(),
        None => runtime_path.to_path_buf(),
    };
    read_set.push(&main_mapping_path);
    let stage_mapping_paths = pipeline
        .stages
        .iter()
        .map(|stage| {
            let path = match &stage.mapping_path {
                Some(path) => absolute_mapping_path(&pipeline_dir.join(path))?.into_owned(),
                None => runtime_path.to_path_buf(),
            };
            Ok((stage.id.as_str(), path))
        })
        .collect::<anyhow::Result<BTreeMap<_, _>>>()?;
    for path in stage_mapping_paths.values() {
        read_set.push(path);
    }
    let current_datetime = jiff::Zoned::now()
        .strftime("%Y-%m-%dT%H:%M:%S%.f%:z")
        .to_string();
    let dynamic_loaders = pipeline
        .stages
        .iter()
        .map(|stage| {
            (
                stage.id.as_str(),
                ProjectDynamicSourceLoader::with_pdf_reader(
                    pipeline_dir,
                    &stage.project.extra_sources,
                    reader,
                )
                .with_execution_policy(policy),
            )
        })
        .collect::<BTreeMap<_, _>>();
    // Cancellation alone attaches a hook with no callbacks, so it reaches the
    // interpreter's control points without invoking a host observer.
    let stage_debug_hook =
        (options.requests_debug_hook() || options.cancellation.is_some()).then(|| StageDebugHook {
            stage: RefCell::new(String::new()),
            hook: options.stage_debug_hook,
            node_hook: options.stage_node_debug_hook,
            function_node_hook: options.stage_function_node_debug_hook,
            input_hook: options.stage_input_debug_hook,
            function_input_hook: options.stage_function_input_debug_hook,
            node_failure_hook: options.stage_node_failure_debug_hook,
            function_failure_hook: options.stage_function_failure_debug_hook,
            probe: options.stage_source_field_probe,
        });
    let stage_debug_hook = stage_debug_hook.as_ref().map(|inner| CancellableHook {
        inner,
        cancellation: options.cancellation,
    });
    let stage_trace_sink = options.stage_trace_sink.map(|sink| StageTraceSink {
        stage: RefCell::new(String::new()),
        sink,
        source_row_capacity: options.stage_trace_source_row_capacity,
    });
    // Only selected targets outlive the run; hosts and other intermediates are
    // dropped after their last reading stage. Preview keeps every stage value.
    let retain = selected
        .iter()
        .map(|selection| engine::PipelineTargetRef {
            stage: &selection.request.stage,
            target: selection.request.target.as_deref(),
        })
        .collect::<Vec<_>>();
    let results = engine::run_pipeline_retaining(pipeline, hosts, &retain, |stage| {
        let mut execution = engine::ExecutionContext::with_main_mapping_file_path(
            &stage_mapping_paths[stage],
            &main_mapping_path,
        )
        .with_current_datetime(&current_datetime)
        .with_dynamic_source_loader(&dynamic_loaders[stage])
        .with_xml_serializer(&crate::FormatXmlSerializer)
        .with_policy(policy);
        if let Some(parameters) = options.runtime_parameters {
            execution = execution.with_parameters(parameters);
        }
        if let Some(hook) = &stage_debug_hook {
            hook.inner.stage.replace(stage.to_owned());
            execution = execution.with_debug_hook(hook);
        }
        if let Some(sink) = &stage_trace_sink {
            sink.stage.replace(stage.to_owned());
            execution = execution.with_trace_sink(sink);
        }
        execution
    })?;
    for loader in dynamic_loaders.values() {
        read_set.push_dynamic_loads(loader);
    }

    let writes = selected
        .iter()
        .map(|selection| {
            let instance = results
                .get(
                    &selection.request.stage,
                    selection.request.target.as_deref(),
                )
                .expect("selected targets are retained");
            TargetOutput {
                destination: &selection.destination,
                name: selection.name,
                schema: selection.schema,
                instance,
                options: selection.options,
                current_datetime: &current_datetime,
                additional: selection.request.target.is_some(),
                row_documents: selection.row_documents,
            }
        })
        .collect::<Vec<_>>();
    let protected_refs = read_set.paths();
    check_cancelled(options.cancellation)?;
    if options.before_publish.is_some_and(|gate| !gate()) {
        return Err(engine::EngineError::DebugCancelled.into());
    }
    let published = write_target_outputs(&writes, &protected_refs, policy)?;
    let artifacts = selected
        .iter()
        .zip(published)
        .flat_map(|(selection, result)| {
            result
                .outputs
                .into_iter()
                .map(move |file| PipelineArtifact {
                    stage: selection.request.stage.clone(),
                    target: selection.request.target.clone(),
                    path: file.path,
                    records_written: file.records_written,
                })
        })
        .collect();
    Ok(PipelineRunOutcome {
        stages_executed: results.stages_executed,
        artifacts,
    })
}

/// Reports what a pipeline run will acquire and publish, applying the same
/// validation, capability and policy checks as [`run_pipeline_file_with_options`]
/// without reading any host input or creating any output.
pub fn plan_pipeline_run(
    pipeline_path: &Path,
    inputs: &[PipelineHostFile],
    outputs: &[PipelineOutputFile],
    options: &PipelineRunOptions<'_>,
) -> anyhow::Result<RoutePlan> {
    let json = std::fs::read_to_string(pipeline_path)
        .with_context(|| format!("reading pipeline file {}", pipeline_path.display()))?;
    let pipeline = mapping::pipeline_file::decode_str(&json)
        .with_context(|| format!("parsing pipeline file {}", pipeline_path.display()))?;
    Ok(prepare_pipeline(&pipeline, pipeline_path, inputs, outputs, options)?.plan)
}

struct PreparedPipeline<'a> {
    host_boundaries: BTreeMap<&'a str, HostBoundary<'a>>,
    paths: BTreeMap<&'a str, &'a Path>,
    selected: Vec<SelectedOutput<'a>>,
    plan: RoutePlan,
}

fn prepare_pipeline<'a>(
    pipeline: &'a Pipeline,
    pipeline_path: &Path,
    inputs: &'a [PipelineHostFile],
    outputs: &'a [PipelineOutputFile],
    options: &PipelineRunOptions<'_>,
) -> anyhow::Result<PreparedPipeline<'a>> {
    let issues = crate::validate_pipeline(pipeline);
    if !issues.is_empty() {
        bail!(
            "pipeline validation failed with {} issue(s):\n{}",
            issues.len(),
            issues
                .iter()
                .map(|issue| format!("  - {issue}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    // Per-stage query acquisition context is not propagated yet.
    for stage in &pipeline.stages {
        crate::sqlite_query::reject_query_inputs(&stage.project, HostRoute::RunPipeline)?;
    }
    let host_boundaries = infer_host_boundaries(pipeline)?;
    let paths = validate_host_inputs(&host_boundaries, inputs)?;
    let selected = select_outputs(pipeline, outputs)?;
    let policy = options.policy();
    for selection in &selected {
        policy.authorize_write(selection.destination.path())?;
    }

    // Admission follows execution's dependency order and includes every target;
    // selected outputs only choose the files to publish.
    engine::check_pipeline_source_ownership_capability_with_observers(
        pipeline,
        options.observers(),
    )?;

    let mut plan = RoutePlan::new(HostRoute::RunPipeline, pipeline_path);
    for (name, boundary) in &host_boundaries {
        plan.acquire_location(
            InputRole::PipelineHost((*name).to_owned()),
            paths[name],
            boundary.options,
        );
    }
    for stage in &pipeline.stages {
        for source in &stage.project.extra_sources {
            if source.dynamic_path.is_some() {
                plan.acquire_dynamic(&format!("{}/{}", stage.id, source.name));
            }
        }
    }
    for selection in &selected {
        let target = format!("{}/{}", selection.request.stage, selection.name);
        plan.publish(match &selection.destination {
            OutputDestination::Static(path) => PlannedPublication::File {
                target,
                path: path.clone(),
            },
            OutputDestination::DynamicBase(base) => PlannedPublication::Documents {
                target,
                base: base.clone(),
            },
        });
    }
    // Every host input is admitted before the first one is acquired.
    plan.authorize_reads(policy, |role| match role {
        InputRole::PipelineHost(name) => Some(format!("loading pipeline host input `{name}`")),
        InputRole::Primary | InputRole::Named(_) => None,
    })?;
    Ok(PreparedPipeline {
        host_boundaries,
        paths,
        selected,
        plan,
    })
}

pub(crate) struct HostBoundary<'a> {
    pub(crate) schema: &'a SchemaNode,
    pub(crate) options: &'a FormatOptions,
}

pub(crate) fn infer_host_boundaries(
    pipeline: &Pipeline,
) -> anyhow::Result<BTreeMap<&str, HostBoundary<'_>>> {
    let mut hosts = BTreeMap::new();
    for stage in &pipeline.stages {
        if let PipelineInput::Host { name } = &stage.source {
            add_host_boundary(
                &mut hosts,
                name,
                &stage.project.source,
                &stage.project.source_options,
            )?;
        }
        for binding in &stage.extra_sources {
            let PipelineInput::Host { name } = &binding.from else {
                continue;
            };
            let source = stage
                .project
                .extra_sources
                .iter()
                .find(|source| source.name == binding.name)
                .expect("named source binding was validated");
            add_host_boundary(&mut hosts, name, &source.schema, &source.options)?;
        }
    }
    Ok(hosts)
}

fn add_host_boundary<'a>(
    hosts: &mut BTreeMap<&'a str, HostBoundary<'a>>,
    name: &'a str,
    schema: &'a SchemaNode,
    options: &'a FormatOptions,
) -> anyhow::Result<()> {
    if let Some(previous) = hosts.get(name)
        && (previous.options != options
            || !host_schema_compatible(previous.schema, schema, options))
    {
        bail!("pipeline host input `{name}` has inconsistent schema or format options");
    }
    hosts.insert(name, HostBoundary { schema, options });
    Ok(())
}

fn host_schema_compatible(
    previous: &SchemaNode,
    schema: &SchemaNode,
    options: &FormatOptions,
) -> bool {
    previous == schema
        || ((options.json_document || options.json_lines) && boundary_compatible(previous, schema))
}

// Instance trees have no root-name field. Match the engine's stage-boundary
// rule so one host value may feed otherwise identical typed boundaries.
fn boundary_compatible(actual: &SchemaNode, expected: &SchemaNode) -> bool {
    if actual == expected {
        return true;
    }
    let mut renamed = actual.clone();
    renamed.name.clone_from(&expected.name);
    renamed == *expected
}

fn validate_host_inputs<'a>(
    required: &BTreeMap<&str, HostBoundary<'_>>,
    inputs: &'a [PipelineHostFile],
) -> anyhow::Result<BTreeMap<&'a str, &'a Path>> {
    let mut paths = BTreeMap::new();
    for input in inputs {
        if !required.contains_key(input.name.as_str()) {
            bail!("host input `{}` is not used by the pipeline", input.name);
        }
        if paths
            .insert(input.name.as_str(), input.path.as_path())
            .is_some()
        {
            bail!("host input `{}` was supplied more than once", input.name);
        }
    }
    for name in required.keys() {
        if !paths.contains_key(name) {
            bail!("host input `{name}` is missing");
        }
    }
    Ok(paths)
}

struct SelectedOutput<'a> {
    request: &'a PipelineOutputFile,
    name: &'a str,
    schema: &'a SchemaNode,
    options: &'a FormatOptions,
    destination: OutputDestination,
    row_documents: bool,
}

fn select_outputs<'a>(
    pipeline: &'a Pipeline,
    requests: &'a [PipelineOutputFile],
) -> anyhow::Result<Vec<SelectedOutput<'a>>> {
    if requests.is_empty() {
        bail!("pipeline run needs at least one selected output");
    }
    let mut selected = BTreeSet::new();
    let mut outputs = Vec::with_capacity(requests.len());
    for request in requests {
        let key = (request.stage.as_str(), request.target.as_deref());
        if !selected.insert(key) {
            bail!(
                "stage `{}` target `{}` was selected more than once",
                request.stage,
                request.target.as_deref().unwrap_or("primary")
            );
        }
        let stage = pipeline
            .stages
            .iter()
            .find(|stage| stage.id == request.stage)
            .with_context(|| format!("selected output has unknown stage `{}`", request.stage))?;
        let (name, schema, options, dynamic, row_documents) = match &request.target {
            None => (
                stage.project.target.name.as_str(),
                &stage.project.target,
                &stage.project.target_options,
                stage.project.root.produces_documents(),
                matches!(
                    stage.project.root.construction,
                    mapping::ScopeConstruction::CopyCurrentRows
                ),
            ),
            Some(name) => {
                let target = stage
                    .project
                    .extra_targets
                    .iter()
                    .find(|target| target.name == *name)
                    .with_context(|| {
                        format!("stage `{}` has no named target `{name}`", request.stage)
                    })?;
                (
                    target.name.as_str(),
                    &target.schema,
                    &target.options,
                    target.root.produces_documents(),
                    matches!(
                        target.root.construction,
                        mapping::ScopeConstruction::CopyCurrentRows
                    ),
                )
            }
        };
        let destination = if dynamic {
            OutputDestination::DynamicBase(request.path.clone())
        } else {
            OutputDestination::Static(request.path.clone())
        };
        outputs.push(SelectedOutput {
            request,
            name,
            schema,
            options,
            destination,
            row_documents,
        });
    }
    Ok(outputs)
}
