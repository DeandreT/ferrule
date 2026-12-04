//! Static pipeline graph validation and deterministic stage planning.

use std::collections::{BTreeMap, BTreeSet};

use ir::SchemaNode;
use mapping::{Pipeline, PipelineInput};

use crate::{FormatValidationRegistry, validate_with};

/// A problem with one stage graph or one of its complete mappings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineValidationIssue {
    pub stage: Option<String>,
    pub message: String,
}

impl std::fmt::Display for PipelineValidationIssue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.stage {
            Some(stage) => write!(formatter, "stage `{stage}`: {}", self.message),
            None => formatter.write_str(&self.message),
        }
    }
}

/// A validated stage execution order and its required host input names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelinePlan {
    pub order: Vec<usize>,
    pub hosts: BTreeSet<String>,
}

const MAX_PIPELINE_STAGES: usize = 1_024;

/// Validate every mapping and input edge before executing any stage.
pub fn validate_pipeline(pipeline: &Pipeline) -> Vec<PipelineValidationIssue> {
    validate_pipeline_with(pipeline, FormatValidationRegistry::empty())
}

/// Like [`validate_pipeline`], running host-supplied format validators on every
/// stage project.
pub fn validate_pipeline_with(
    pipeline: &Pipeline,
    validators: FormatValidationRegistry<'_>,
) -> Vec<PipelineValidationIssue> {
    match plan_pipeline_with(pipeline, validators) {
        Ok(_) => Vec::new(),
        Err(issues) => issues,
    }
}

/// Validate a pipeline and produce its deterministic stage execution plan.
pub fn plan_pipeline(pipeline: &Pipeline) -> Result<PipelinePlan, Vec<PipelineValidationIssue>> {
    plan_pipeline_with(pipeline, FormatValidationRegistry::empty())
}

/// Like [`plan_pipeline`], running host-supplied format validators on every
/// stage project.
pub fn plan_pipeline_with(
    pipeline: &Pipeline,
    validators: FormatValidationRegistry<'_>,
) -> Result<PipelinePlan, Vec<PipelineValidationIssue>> {
    let mut issues = Vec::new();
    if let Some(path) = &pipeline.main_mapping_path
        && (path.is_empty() || path.contains('\0') || path.len() > 4096)
    {
        issues.push(issue(
            None,
            "main mapping path must be nonempty, at most 4096 bytes, and contain no NUL",
        ));
    }
    if pipeline.stages.is_empty() {
        issues.push(issue(None, "pipeline has no stages"));
    }
    if pipeline.stages.len() > MAX_PIPELINE_STAGES {
        issues.push(issue(
            None,
            format!("pipeline exceeds {MAX_PIPELINE_STAGES} stages"),
        ));
    }

    let mut ids = BTreeMap::new();
    for (index, stage) in pipeline.stages.iter().enumerate() {
        if stage.project.uses_xml_scalar_output() {
            issues.push(issue(
                Some(stage.id.clone()),
                "XML scalar output v1 does not support pipeline stages",
            ));
        }
        if stage.id.is_empty() || stage.id.contains('\0') || stage.id.len() > 256 {
            issues.push(issue(
                Some(stage.id.clone()),
                "stage ID must be nonempty, at most 256 bytes, and contain no NUL",
            ));
        }
        if ids.insert(stage.id.as_str(), index).is_some() {
            issues.push(issue(Some(stage.id.clone()), "stage ID is duplicated"));
        }
        if let Some(path) = &stage.mapping_path
            && (path.is_empty() || path.contains('\0') || path.len() > 4096)
        {
            issues.push(issue(
                Some(stage.id.clone()),
                "mapping path must be nonempty, at most 4096 bytes, and contain no NUL",
            ));
        }
        issues.extend(
            validate_with(&stage.project, validators)
                .into_iter()
                .map(|finding| {
                    issue(
                        Some(stage.id.clone()),
                        format!("{}: {}", finding.location, finding.message),
                    )
                }),
        );
    }

    let mut builder = PlanBuilder {
        pipeline,
        ids,
        dependencies: vec![BTreeSet::new(); pipeline.stages.len()],
        hosts: BTreeMap::new(),
        issues,
    };
    for (index, stage) in pipeline.stages.iter().enumerate() {
        builder.check_input(index, &stage.source, &stage.project.source);
        let declared: BTreeMap<_, _> = stage
            .project
            .extra_sources
            .iter()
            .map(|source| (source.name.as_str(), source))
            .collect();
        let mut bound = BTreeSet::new();
        for binding in &stage.extra_sources {
            if !bound.insert(binding.name.as_str()) {
                builder.issues.push(issue(
                    Some(stage.id.clone()),
                    format!("named source `{}` is bound more than once", binding.name),
                ));
            }
            let Some(source) = declared.get(binding.name.as_str()) else {
                builder.issues.push(issue(
                    Some(stage.id.clone()),
                    format!("named source `{}` is not declared", binding.name),
                ));
                continue;
            };
            if source.dynamic_path.is_some() {
                builder.issues.push(issue(
                    Some(stage.id.clone()),
                    format!(
                        "dynamic named source `{}` cannot have a static pipeline binding",
                        binding.name
                    ),
                ));
                continue;
            }
            builder.check_input(index, &binding.from, &source.schema);
        }
        for source in &stage.project.extra_sources {
            if source.dynamic_path.is_none() && !bound.contains(source.name.as_str()) {
                builder.issues.push(issue(
                    Some(stage.id.clone()),
                    format!(
                        "static named source `{}` has no pipeline binding",
                        source.name
                    ),
                ));
            }
        }
    }

    let mut remaining = builder.dependencies;
    let mut ready: BTreeSet<_> = remaining
        .iter()
        .enumerate()
        .filter(|(_, deps)| deps.is_empty())
        .map(|(index, _)| index)
        .collect();
    let mut order = Vec::with_capacity(pipeline.stages.len());
    while let Some(index) = ready.pop_first() {
        order.push(index);
        for (dependent, deps) in remaining.iter_mut().enumerate() {
            if deps.remove(&index) && deps.is_empty() {
                ready.insert(dependent);
            }
        }
    }
    if order.len() != pipeline.stages.len() {
        builder
            .issues
            .push(issue(None, "pipeline stage dependencies contain a cycle"));
    }
    if builder.issues.is_empty() {
        Ok(PipelinePlan {
            order,
            hosts: builder
                .hosts
                .keys()
                .map(|name| (*name).to_string())
                .collect(),
        })
    } else {
        Err(builder.issues)
    }
}

struct PlanBuilder<'a> {
    pipeline: &'a Pipeline,
    ids: BTreeMap<&'a str, usize>,
    dependencies: Vec<BTreeSet<usize>>,
    hosts: BTreeMap<&'a str, &'a SchemaNode>,
    issues: Vec<PipelineValidationIssue>,
}

impl<'a> PlanBuilder<'a> {
    fn check_input(
        &mut self,
        stage_index: usize,
        input: &'a PipelineInput,
        expected: &'a SchemaNode,
    ) {
        let stage = &self.pipeline.stages[stage_index];
        match input {
            PipelineInput::Host { name } => {
                if name.is_empty() || name.contains('\0') {
                    self.issues.push(issue(
                        Some(stage.id.clone()),
                        "host input name must be nonempty and contain no NUL",
                    ));
                }
                if let Some(previous) = self.hosts.insert(name, expected)
                    && !boundary_compatible(previous, expected)
                {
                    self.issues.push(issue(
                        Some(stage.id.clone()),
                        format!("host input `{name}` is used with incompatible schemas"),
                    ));
                }
            }
            PipelineInput::StageTarget {
                stage: from,
                target,
            } => {
                let Some(&producer_index) = self.ids.get(from.as_str()) else {
                    self.issues.push(issue(
                        Some(stage.id.clone()),
                        format!("input refers to unknown stage `{from}`"),
                    ));
                    return;
                };
                self.dependencies[stage_index].insert(producer_index);
                let producer = &self.pipeline.stages[producer_index].project;
                let actual = match target {
                    None => Some(&producer.target),
                    Some(name) => producer
                        .extra_targets
                        .iter()
                        .find(|target| target.name == *name)
                        .map(|target| &target.schema),
                };
                let Some(actual) = actual else {
                    self.issues.push(issue(
                        Some(stage.id.clone()),
                        format!(
                            "stage `{from}` has no named target `{}`",
                            target.as_deref().unwrap_or_default()
                        ),
                    ));
                    return;
                };
                if !boundary_compatible(actual, expected) {
                    self.issues.push(issue(
                        Some(stage.id.clone()),
                        format!(
                            "stage `{from}` target schema does not match the bound input schema"
                        ),
                    ));
                }
            }
        }
    }
}

/// Instance trees do not carry their root schema name. A stage may therefore
/// pass an otherwise identical value to a differently named input boundary.
fn boundary_compatible(actual: &SchemaNode, expected: &SchemaNode) -> bool {
    if actual == expected {
        return true;
    }
    let mut renamed = actual.clone();
    renamed.name.clone_from(&expected.name);
    renamed == *expected
}

fn issue(stage: Option<String>, message: impl Into<String>) -> PipelineValidationIssue {
    PipelineValidationIssue {
        stage,
        message: message.into(),
    }
}
