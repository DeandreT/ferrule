//! Pipeline execution command (`run-pipeline`).

use std::path::PathBuf;
use std::process::ExitCode;

use super::parse_runtime_parameters;

pub(crate) struct RunPipelineArgs {
    pub(crate) pipeline: PathBuf,
    pub(crate) inputs: Vec<String>,
    pub(crate) outputs: Vec<String>,
    pub(crate) named_outputs: Vec<String>,
    pub(crate) parameters: Vec<String>,
    pub(crate) restricted_policy: Option<PathBuf>,
}

pub(crate) fn run_pipeline(args: RunPipelineArgs) -> anyhow::Result<ExitCode> {
    let execution_policy = args
        .restricted_policy
        .as_deref()
        .map(cli::load_execution_policy_file)
        .transpose()?;
    let inputs = args
        .inputs
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| cli::PipelineHostFile {
            name: pair[0].clone(),
            path: PathBuf::from(&pair[1]),
        })
        .collect::<Vec<_>>();
    let mut publications = args
        .outputs
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| cli::PipelineOutputFile {
            stage: pair[0].clone(),
            target: None,
            path: PathBuf::from(&pair[1]),
        })
        .collect::<Vec<_>>();
    publications.extend(args.named_outputs.as_chunks::<3>().0.iter().map(|triple| {
        cli::PipelineOutputFile {
            stage: triple[0].clone(),
            target: Some(triple[1].clone()),
            path: PathBuf::from(&triple[2]),
        }
    }));
    let parameters = parse_runtime_parameters(&args.parameters)?;
    let outcome = cli::run_pipeline_file_with_options(
        &args.pipeline,
        &inputs,
        &publications,
        &cli::PipelineRunOptions {
            runtime_parameters: Some(&parameters),
            execution_policy: execution_policy.as_ref(),
            ..cli::PipelineRunOptions::default()
        },
    )?;
    for artifact in &outcome.artifacts {
        let target = artifact.target.as_deref().unwrap_or("primary");
        println!(
            "wrote {} record(s) from stage `{}` target `{target}` to {}",
            artifact.records_written,
            artifact.stage,
            artifact.path.display()
        );
    }
    println!(
        "completed {} stage(s); published {} artifact(s)",
        outcome.stages_executed.len(),
        outcome.artifacts.len()
    );
    Ok(ExitCode::SUCCESS)
}
