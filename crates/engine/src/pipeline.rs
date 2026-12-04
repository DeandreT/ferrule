//! In-memory execution of typed, ordered mapping stages.

mod lifetimes;
mod live_values;
#[cfg(test)]
mod release_tests;

use std::borrow::Cow;
use std::collections::BTreeMap;

use ir::Instance;
use mapping::Pipeline;
use thiserror::Error;
use validate::{PipelinePlan as Plan, plan_pipeline};
pub use validate::{PipelineValidationIssue, validate_pipeline, validate_pipeline_with};

use self::lifetimes::{PipelineValue, ReleaseSchedule, Retention, Transfer, ValueLifetimes};
use self::live_values::{LiveValues, StageSlots};
use crate::{
    EngineError, ExecutionContext, ExecutionOutputs, run_outputs_with_sources_and_context,
};

/// A complete mapping result, identified by its stage.
#[derive(Debug, Clone)]
pub struct PipelineStageOutput {
    pub id: String,
    pub outputs: ExecutionOutputs,
}

/// Stage results in their deterministic execution order.
#[derive(Debug, Clone)]
pub struct PipelineOutputs {
    pub stages: Vec<PipelineStageOutput>,
}

impl PipelineOutputs {
    pub fn stage(&self, id: &str) -> Option<&ExecutionOutputs> {
        self.stages
            .iter()
            .find(|stage| stage.id == id)
            .map(|stage| &stage.outputs)
    }
}

/// One stage target kept by [`run_pipeline_retaining`]. `None` selects the
/// primary target; `Some(name)` selects a named target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PipelineTargetRef<'a> {
    pub stage: &'a str,
    pub target: Option<&'a str>,
}

/// The complete execution order and only the stage targets a caller retained.
#[derive(Debug, Clone)]
pub struct PipelineRetainedOutputs {
    pub stages_executed: Vec<String>,
    retained: BTreeMap<(String, Option<String>), Instance>,
}

impl PipelineRetainedOutputs {
    pub fn get(&self, stage: &str, target: Option<&str>) -> Option<&Instance> {
        self.retained
            .get(&(stage.to_owned(), target.map(str::to_owned)))
    }
}

#[derive(Debug, Error)]
pub enum PipelineError {
    #[error("pipeline validation failed: {0:?}")]
    Invalid(Vec<PipelineValidationIssue>),
    #[error("host input `{name}` is missing")]
    MissingHostInput { name: String },
    #[error("host input `{name}` is not used by the pipeline")]
    UnexpectedHostInput { name: String },
    #[error("cannot retain stage `{stage}` target {}: no such target", target.as_deref().unwrap_or("primary"))]
    UnknownRetainedTarget {
        stage: String,
        target: Option<String>,
    },
    #[error("stage `{stage}` failed: {source}")]
    StageExecution {
        stage: String,
        #[source]
        source: EngineError,
    },
}

/// Evaluate a stage DAG entirely in memory. Results are returned only after
/// all stages succeed, so a later failure cannot expose partial output as a
/// successful run. External effects inside a stage's dynamic loader remain the
/// host's responsibility.
pub fn run_pipeline_with_context(
    pipeline: &Pipeline,
    hosts: &BTreeMap<String, Instance>,
    execution: &ExecutionContext<'_>,
) -> Result<PipelineOutputs, PipelineError> {
    let observers = crate::SourceOwnershipObservers {
        tracing: execution.trace_sink.is_some(),
        debugging: execution.debug_hook.is_some(),
    };
    if observers.tracing || observers.debugging {
        let plan = plan_pipeline(pipeline).map_err(PipelineError::Invalid)?;
        validate_hosts(&plan, hosts)?;
        check_plan_source_ownership_capability(
            pipeline,
            &plan,
            observers,
            execution.owned_source_limits,
        )?;
    }
    run_pipeline_with_stage_contexts(pipeline, hosts, |_| *execution)
}

/// Admit every stage in dependency order without acquiring host inputs.
/// Each project includes all primary/named target roots; publication selection
/// is not an execution filter.
pub fn check_pipeline_source_ownership_capability(
    pipeline: &Pipeline,
) -> Result<(), PipelineError> {
    check_pipeline_source_ownership_capability_with_observers(
        pipeline,
        crate::SourceOwnershipObservers::default(),
    )
}

/// Admits every stage and target closure with the host's observer requests
/// before any stage can acquire inputs or invoke callbacks.
pub fn check_pipeline_source_ownership_capability_with_observers(
    pipeline: &Pipeline,
    observers: crate::SourceOwnershipObservers,
) -> Result<(), PipelineError> {
    let plan = plan_pipeline(pipeline).map_err(PipelineError::Invalid)?;
    check_plan_source_ownership_capability(
        pipeline,
        &plan,
        observers,
        crate::OwnedSourceLimits::default(),
    )
}

fn check_plan_source_ownership_capability(
    pipeline: &Pipeline,
    plan: &Plan,
    observers: crate::SourceOwnershipObservers,
    limits: crate::OwnedSourceLimits,
) -> Result<(), PipelineError> {
    for &index in &plan.order {
        let stage = &pipeline.stages[index];
        observers
            .admit(&stage.project, None, limits)
            .map_err(|source| PipelineError::StageExecution {
                stage: stage.id.clone(),
                source,
            })?;
    }
    Ok(())
}

/// Evaluate a stage DAG with a separate host context for each mapping. The
/// provider is called in dependency order after graph and host validation.
/// This lets stages resolve local dynamic source names independently while
/// callers can still share one clock, parameter set, and top-level path.
pub fn run_pipeline_with_stage_contexts<'a>(
    pipeline: &Pipeline,
    hosts: &BTreeMap<String, Instance>,
    context_for_stage: impl FnMut(&str) -> ExecutionContext<'a>,
) -> Result<PipelineOutputs, PipelineError> {
    run_retaining_all(pipeline, hosts, context_for_stage).map(|(outputs, _)| outputs)
}

/// Like [`run_pipeline_with_stage_contexts`], but takes ownership of the host
/// inputs and keeps only the `retain` targets. Every other host or stage value
/// is dropped as soon as its last reader in the deterministic sequential order
/// has run, and a named-source binding that is a value's final reader takes it
/// without a copy. Execution order, context calls, failures, and the retained
/// values are identical to the retain-all run.
pub fn run_pipeline_retaining<'a>(
    pipeline: &Pipeline,
    hosts: BTreeMap<String, Instance>,
    retain: &[PipelineTargetRef<'_>],
    context_for_stage: impl FnMut(&str) -> ExecutionContext<'a>,
) -> Result<PipelineRetainedOutputs, PipelineError> {
    run_retaining_selected(pipeline, hosts, retain, context_for_stage).map(|(outputs, _)| outputs)
}

/// Retains every value; returns the outputs and the peak number of live values.
fn run_retaining_all<'a>(
    pipeline: &Pipeline,
    hosts: &BTreeMap<String, Instance>,
    context_for_stage: impl FnMut(&str) -> ExecutionContext<'a>,
) -> Result<(PipelineOutputs, usize), PipelineError> {
    let plan = plan_pipeline(pipeline).map_err(PipelineError::Invalid)?;
    validate_hosts(&plan, hosts)?;
    let lifetimes = ValueLifetimes::analyze(pipeline, &plan.order);
    let schedule = lifetimes.schedule(Retention::All);
    let mut live = LiveValues::new(
        hosts
            .iter()
            .map(|(name, instance)| (name.clone(), Cow::Borrowed(instance))),
    );
    execute(
        pipeline,
        &plan,
        &lifetimes,
        &schedule,
        &mut live,
        context_for_stage,
    )?;
    let stages = plan
        .order
        .iter()
        .map(|&index| PipelineStageOutput {
            id: pipeline.stages[index].id.clone(),
            outputs: live
                .stages
                .remove(&index)
                .and_then(StageSlots::into_outputs)
                .expect("a retain-all run keeps every stage output"),
        })
        .collect();
    Ok((PipelineOutputs { stages }, live.peak))
}

/// Retains only `retain`; returns the outputs and the peak number of live values.
fn run_retaining_selected<'a>(
    pipeline: &Pipeline,
    hosts: BTreeMap<String, Instance>,
    retain: &[PipelineTargetRef<'_>],
    context_for_stage: impl FnMut(&str) -> ExecutionContext<'a>,
) -> Result<(PipelineRetainedOutputs, usize), PipelineError> {
    let plan = plan_pipeline(pipeline).map_err(PipelineError::Invalid)?;
    validate_hosts(&plan, &hosts)?;
    let requests = retain
        .iter()
        .map(|request| {
            let key = (request.stage.to_owned(), request.target.map(str::to_owned));
            Ok((retained_value(pipeline, request)?, key))
        })
        .collect::<Result<BTreeMap<_, _>, PipelineError>>()?;
    let retained = requests.keys().copied().collect();
    let lifetimes = ValueLifetimes::analyze(pipeline, &plan.order);
    let schedule = lifetimes.schedule(Retention::Selected(&retained));
    let mut live = LiveValues::new(
        hosts
            .into_iter()
            .map(|(name, instance)| (name, Cow::Owned(instance))),
    );
    execute(
        pipeline,
        &plan,
        &lifetimes,
        &schedule,
        &mut live,
        context_for_stage,
    )?;
    let retained = requests
        .into_iter()
        .map(|(value, key)| (key, live.take(value)))
        .collect();
    Ok((
        PipelineRetainedOutputs {
            stages_executed: plan
                .order
                .iter()
                .map(|&index| pipeline.stages[index].id.clone())
                .collect(),
            retained,
        },
        live.peak,
    ))
}

fn retained_value<'p>(
    pipeline: &'p Pipeline,
    request: &PipelineTargetRef<'_>,
) -> Result<PipelineValue<'p>, PipelineError> {
    let unknown = || PipelineError::UnknownRetainedTarget {
        stage: request.stage.to_owned(),
        target: request.target.map(str::to_owned),
    };
    let (index, stage) = pipeline
        .stages
        .iter()
        .enumerate()
        .find(|(_, stage)| stage.id == request.stage)
        .ok_or_else(unknown)?;
    let target = match request.target {
        None => None,
        Some(name) => Some(
            stage
                .project
                .extra_targets
                .iter()
                .find(|target| target.name == name)
                .ok_or_else(unknown)?
                .name
                .as_str(),
        ),
    };
    Ok(PipelineValue::Stage {
        stage: index,
        target,
    })
}

/// Runs every stage in plan order, applying one release schedule.
fn execute<'a>(
    pipeline: &Pipeline,
    plan: &Plan,
    lifetimes: &ValueLifetimes<'_>,
    schedule: &ReleaseSchedule<'_>,
    live: &mut LiveValues<'_>,
    mut context_for_stage: impl FnMut(&str) -> ExecutionContext<'a>,
) -> Result<(), PipelineError> {
    for (step, &index) in plan.order.iter().enumerate() {
        let stage = &pipeline.stages[index];
        let execution = context_for_stage(&stage.id);
        let reads = lifetimes.reads(step);
        let release = &schedule.steps[step];
        let extras = reads
            .extras
            .iter()
            .zip(&release.transfers)
            .map(|((name, value), transfer)| {
                let instance = match transfer {
                    Transfer::Clone => live.get(*value).clone(),
                    Transfer::Move => live.take(*value),
                };
                ((*name).to_owned(), instance)
            })
            .collect();
        let outputs = run_outputs_with_sources_and_context(
            &stage.project,
            live.get(reads.source),
            extras,
            &execution,
        )
        .map_err(|source| PipelineError::StageExecution {
            stage: stage.id.clone(),
            source,
        })?;
        live.insert(index, outputs);
        for value in &release.release {
            live.release(*value);
        }
    }
    Ok(())
}

fn validate_hosts(plan: &Plan, hosts: &BTreeMap<String, Instance>) -> Result<(), PipelineError> {
    for name in &plan.hosts {
        if !hosts.contains_key(name) {
            return Err(PipelineError::MissingHostInput { name: name.clone() });
        }
    }
    for name in hosts.keys() {
        if !plan.hosts.contains(name) {
            return Err(PipelineError::UnexpectedHostInput { name: name.clone() });
        }
    }
    Ok(())
}

/// The usual hostless run contract, for mappings that do not read clock,
/// path, parameter, or dynamic-source values.
pub fn run_pipeline(
    pipeline: &Pipeline,
    hosts: &BTreeMap<String, Instance>,
) -> Result<PipelineOutputs, PipelineError> {
    run_pipeline_with_context(
        pipeline,
        hosts,
        &ExecutionContext::new(std::path::Path::new(".")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use ir::{ScalarType, SchemaNode, Value};
    use mapping::{
        Binding, Graph, NamedSource, NamedTarget, Node, PipelineInput, PipelineNamedInput,
        PipelineStage, RuntimeValue, Scope, ScopeConstruction,
    };
    use std::path::Path;

    fn schema(ty: ScalarType) -> SchemaNode {
        SchemaNode::group("Record", vec![SchemaNode::scalar("Value", ty)])
    }

    fn input(value: &str) -> Instance {
        Instance::Group(
            (vec![(
                "Value".into(),
                Instance::Scalar(Value::String(value.into())),
            )])
            .into(),
        )
    }

    fn copy_project(ty: ScalarType) -> mapping::Project {
        let schema = schema(ty);
        mapping::Project {
            execution_contract: None,
            source: schema.clone(),
            target: schema,
            source_path: None,
            target_path: None,
            source_options: Default::default(),
            target_options: Default::default(),
            extra_sources: Vec::new(),
            extra_targets: Vec::new(),
            failure_rules: Vec::new(),
            user_functions: Default::default(),
            graph: Graph::default(),
            root: Scope {
                construction: ScopeConstruction::CopyCurrentSource,
                ..Scope::default()
            },
        }
    }

    fn host(name: &str) -> PipelineInput {
        PipelineInput::Host { name: name.into() }
    }

    fn output(stage: &str, target: Option<&str>) -> PipelineInput {
        PipelineInput::StageTarget {
            stage: stage.into(),
            target: target.map(str::to_string),
        }
    }

    fn stage(id: &str, project: mapping::Project, source: PipelineInput) -> PipelineStage {
        PipelineStage {
            id: id.into(),
            mapping_path: None,
            project,
            source,
            extra_sources: Vec::new(),
        }
    }

    #[test]
    fn forward_references_and_named_output_bindings_run_in_dependency_order() {
        let mut producer = copy_project(ScalarType::String);
        producer.graph.nodes.insert(
            0,
            Node::Const {
                value: Value::String("named value".into()),
            },
        );
        producer.extra_targets.push(NamedTarget {
            name: "shadow".into(),
            path: None,
            schema: schema(ScalarType::String),
            options: Default::default(),
            root: Scope {
                bindings: vec![Binding {
                    target_field: "Value".into(),
                    node: 0,
                }],
                ..Scope::default()
            },
        });

        let mut consumer = copy_project(ScalarType::String);
        consumer.root = Scope {
            bindings: vec![Binding {
                target_field: "Value".into(),
                node: 0,
            }],
            ..Scope::default()
        };
        consumer.graph.nodes.insert(
            0,
            Node::SourceField {
                path: vec!["lookup".into(), "Value".into()],
                frame: None,
            },
        );
        consumer.extra_sources.push(NamedSource {
            name: "lookup".into(),
            path: String::new(),
            schema: schema(ScalarType::String),
            options: Default::default(),
            dynamic_path: None,
        });

        // The consumer is deliberately declared before its producer.
        let pipeline = Pipeline {
            main_mapping_path: None,
            stages: vec![
                PipelineStage {
                    extra_sources: vec![PipelineNamedInput {
                        name: "lookup".into(),
                        from: output("producer", Some("shadow")),
                    }],
                    ..stage("consumer", consumer, output("producer", None))
                },
                stage("producer", producer, host("main")),
            ],
        };
        assert!(validate_pipeline(&pipeline).is_empty());
        let hosts = BTreeMap::from([("main".to_string(), input("host value"))]);
        let result = run_pipeline(&pipeline, &hosts).unwrap();
        assert_eq!(
            result
                .stages
                .iter()
                .map(|stage| stage.id.as_str())
                .collect::<Vec<_>>(),
            vec!["producer", "consumer"]
        );
        assert_eq!(
            result.stage("producer").unwrap().primary,
            input("host value")
        );
        assert_eq!(
            result.stage("consumer").unwrap().primary,
            input("named value")
        );
    }

    #[test]
    fn dependency_cycles_missing_targets_and_schema_mismatches_are_rejected() {
        let mut pipeline = Pipeline {
            main_mapping_path: None,
            stages: vec![
                stage(
                    "first",
                    copy_project(ScalarType::String),
                    output("second", None),
                ),
                stage(
                    "second",
                    copy_project(ScalarType::String),
                    output("first", None),
                ),
            ],
        };
        assert!(
            validate_pipeline(&pipeline)
                .iter()
                .any(|issue| issue.message.contains("cycle"))
        );

        pipeline.stages[0].source = output("second", Some("missing"));
        assert!(
            validate_pipeline(&pipeline)
                .iter()
                .any(|issue| issue.message.contains("no named target `missing`"))
        );

        pipeline.stages[0].source = output("second", None);
        pipeline.stages[1].source = host("main");
        pipeline.stages[1].project = copy_project(ScalarType::Int);
        assert!(
            validate_pipeline(&pipeline)
                .iter()
                .any(|issue| issue.message.contains("schema does not match"))
        );
    }

    #[test]
    fn identical_in_memory_shapes_can_connect_across_different_root_names() {
        let producer = copy_project(ScalarType::String);
        let mut consumer = copy_project(ScalarType::String);
        consumer.source.name = "RenamedInput".into();
        let pipeline = Pipeline {
            main_mapping_path: None,
            stages: vec![
                stage("producer", producer, host("main")),
                stage("consumer", consumer, output("producer", None)),
            ],
        };
        assert!(validate_pipeline(&pipeline).is_empty());
        let result = run_pipeline(
            &pipeline,
            &BTreeMap::from([("main".to_string(), input("same value"))]),
        )
        .unwrap();
        assert_eq!(
            result.stage("consumer").unwrap().primary,
            input("same value")
        );
    }

    #[test]
    fn host_contract_and_later_stage_failure_do_not_return_partial_success() {
        let mut failing = copy_project(ScalarType::String);
        failing.root = Scope {
            bindings: vec![Binding {
                target_field: "Value".into(),
                node: 0,
            }],
            ..Scope::default()
        };
        failing.graph.nodes.insert(
            0,
            Node::RuntimeParameter {
                name: "required".into(),
                ty: ScalarType::String,
                preview: None,
            },
        );
        let pipeline = Pipeline {
            main_mapping_path: None,
            stages: vec![
                stage("first", copy_project(ScalarType::String), host("main")),
                stage("failing", failing, output("first", None)),
            ],
        };
        assert!(matches!(
            run_pipeline(&pipeline, &BTreeMap::new()),
            Err(PipelineError::MissingHostInput { name }) if name == "main"
        ));
        let hosts = BTreeMap::from([("main".to_string(), input("host value"))]);
        assert!(matches!(
            run_pipeline(&pipeline, &hosts),
            Err(PipelineError::StageExecution { stage, .. }) if stage == "failing"
        ));
    }

    #[test]
    fn stage_contexts_keep_active_and_main_mapping_paths_distinct() {
        let mut first = copy_project(ScalarType::String);
        first.graph.nodes.insert(
            0,
            Node::RuntimeValue {
                value: RuntimeValue::MappingFilePath,
            },
        );
        first.root = Scope {
            bindings: vec![Binding {
                target_field: "Value".into(),
                node: 0,
            }],
            ..Scope::default()
        };
        let mut second = first.clone();
        second.graph.nodes.insert(
            0,
            Node::RuntimeValue {
                value: RuntimeValue::MainMappingFilePath,
            },
        );
        let pipeline = Pipeline {
            main_mapping_path: None,
            stages: vec![
                stage("first", first, host("main")),
                stage("second", second, output("first", None)),
            ],
        };
        let results = run_pipeline_with_stage_contexts(
            &pipeline,
            &BTreeMap::from([("main".to_string(), input("unused"))]),
            |stage| {
                let active = match stage {
                    "first" => Path::new("/maps/first.ferrule.json"),
                    "second" => Path::new("/maps/second.ferrule.json"),
                    _ => unreachable!(),
                };
                ExecutionContext::with_main_mapping_file_path(
                    active,
                    Path::new("/maps/pipeline.json"),
                )
            },
        )
        .unwrap();
        assert_eq!(
            results.stage("first").unwrap().primary,
            input("/maps/first.ferrule.json")
        );
        assert_eq!(
            results.stage("second").unwrap().primary,
            input("/maps/pipeline.json")
        );
    }

    #[test]
    fn invalid_stage_mapping_paths_are_rejected_before_execution() {
        let mut pipeline = Pipeline {
            main_mapping_path: None,
            stages: vec![stage(
                "first",
                copy_project(ScalarType::String),
                host("main"),
            )],
        };
        for path in [String::new(), "bad\0path".into(), "x".repeat(4097)] {
            pipeline.stages[0].mapping_path = Some(path);
            assert!(
                validate_pipeline(&pipeline)
                    .iter()
                    .any(|issue| issue.message.contains("mapping path"))
            );
        }
        pipeline.stages[0].mapping_path = Some("stages/first.json".into());
        assert!(validate_pipeline(&pipeline).is_empty());
        for path in [String::new(), "bad\0path".into(), "x".repeat(4097)] {
            pipeline.main_mapping_path = Some(path);
            assert!(
                validate_pipeline(&pipeline)
                    .iter()
                    .any(|issue| issue.message.contains("main mapping path"))
            );
        }
        pipeline.main_mapping_path = Some("maps/main.mfd".into());
        assert!(validate_pipeline(&pipeline).is_empty());
    }
}
