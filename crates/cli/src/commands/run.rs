//! Execution commands: `run`, `run-document`, and `run-rest-json`.

use std::io::{BufReader, BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context;

use super::{DiagnosticFormat, parse_runtime_parameters};

pub(crate) struct RunArgs {
    pub(crate) project: Option<PathBuf>,
    pub(crate) project_positional: Option<PathBuf>,
    pub(crate) input: Option<PathBuf>,
    pub(crate) input_positional: Option<PathBuf>,
    pub(crate) output: Option<PathBuf>,
    pub(crate) output_positional: Option<PathBuf>,
    pub(crate) target: Option<String>,
    pub(crate) trace_json: Option<PathBuf>,
    pub(crate) parameters: Vec<String>,
    pub(crate) pdf_worker: bool,
    pub(crate) keep_pdf_evidence: bool,
    pub(crate) restricted_policy: Option<PathBuf>,
}

pub(crate) fn run(diagnostics: DiagnosticFormat, args: RunArgs) -> anyhow::Result<ExitCode> {
    let project = args
        .project
        .or(args.project_positional)
        .context("missing project path")?;
    let input = args.input.or(args.input_positional);
    let output = args.output.or(args.output_positional);
    // Route arguments are refused before the policy, design, or any
    // input is read and before the trace stage is created.
    let route = cli::select_run_route(&cli::RunRouteArgs {
        input_path: input.as_deref(),
        output_path: output.as_deref(),
        pdf_worker: args.pdf_worker,
        trace_path: args.trace_json.as_deref(),
    })?;
    let execution_policy = args
        .restricted_policy
        .as_deref()
        .map(cli::load_execution_policy_file)
        .transpose()?;
    let parameters = parse_runtime_parameters(&args.parameters)?;
    let protected_output_paths = args.trace_json.as_deref().into_iter().collect::<Vec<_>>();
    let target = args.target.as_deref().map(|target| {
        if target == "primary" {
            cli::TargetSelection::Primary
        } else {
            cli::TargetSelection::Named(target)
        }
    });
    let design = cli::load_project(&project)?;
    let request = cli::RunRequest {
        input_path: input.as_deref(),
        output_path: output.as_deref(),
        target,
        runtime_parameters: Some(&parameters),
        protected_output_paths: &protected_output_paths,
        execution_policy: execution_policy.as_ref(),
        observers: cli::SourceOwnershipObservers {
            tracing: args.trace_json.is_some(),
            debugging: false,
        },
    };
    if route == cli::HostRoute::StandardStreams {
        let prepared = cli::PreparedStreamRun::prepare(&design, &project, request)?;
        let trace = args
            .trace_json
            .as_deref()
            .map(cli::JsonTraceFile::create)
            .transpose()?;
        let mut stdin = BufReader::new(std::io::stdin().lock());
        let mut stdout = BufWriter::new(std::io::stdout().lock());
        let outcome = prepared.execute(
            &mut stdin,
            trace.as_ref().map(|trace| trace as &dyn cli::TraceSink),
        )?;
        if let Some(trace) = trace {
            // Streamed artifacts are never published to their logical paths.
            trace.finish(&[])?;
        }
        let artifact = outcome
            .artifacts
            .first()
            .context("standard-stream run produced no output artifact")?;
        stdout
            .write_all(&artifact.bytes)
            .context("writing mapping artifact to stdout")?;
        stdout
            .flush()
            .context("flushing mapping artifact to stdout")?;
    } else {
        let prepared = cli::PreparedFileRun::prepare(&design, &project, request)?;
        let trace = args
            .trace_json
            .as_deref()
            .map(cli::JsonTraceFile::create)
            .transpose()?;
        let observers = cli::RunObservers {
            trace_sink: trace.as_ref().map(|trace| trace as &dyn cli::TraceSink),
            ..cli::RunObservers::default()
        };
        let outcome = if args.pdf_worker {
            let policy = if args.keep_pdf_evidence {
                cli::FilesystemRunPolicy::with_retained_pdf_evidence()
            } else {
                cli::FilesystemRunPolicy::new()
            };
            let result = prepared.execute_with_pdf_reader(&observers, &policy);
            for path in policy.retained_pdf_evidence() {
                diagnostics.emit(
                    "run",
                    "info",
                    None,
                    &format!(
                        "successful PDF worker evidence retained at {}",
                        path.display()
                    ),
                );
            }
            result?
        } else {
            prepared.execute(&observers)?
        };
        if let Some(trace) = trace {
            trace.finish(&outcome.artifacts)?;
        }
        println!(
            "wrote {} record(s) to {}",
            outcome.records_written,
            outcome.output_path.display()
        );
        for output in outcome.primary_outputs {
            println!(
                "wrote {} record(s) for {} to {}",
                output.records_written,
                output.name,
                output.path.display()
            );
        }
        for output in outcome.extra_outputs {
            println!(
                "wrote {} record(s) for {} to {}",
                output.records_written,
                output.name,
                output.path.display()
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) struct RunDocumentArgs {
    pub(crate) project: PathBuf,
    pub(crate) input_root: PathBuf,
    pub(crate) output: Option<PathBuf>,
    pub(crate) max_document_bytes: u64,
    pub(crate) max_documents: usize,
    pub(crate) parameters: Vec<String>,
}

pub(crate) fn run_document(args: RunDocumentArgs) -> anyhow::Result<ExitCode> {
    let parameters = parse_runtime_parameters(&args.parameters)?;
    let policy = cli::PrimaryDocumentPolicy {
        input_root: args.input_root,
        max_document_bytes: args.max_document_bytes,
        max_documents: args.max_documents,
    };
    let outcome = cli::run_primary_document_file(
        &args.project,
        args.output.as_deref(),
        &policy,
        Some(&parameters),
    )?;
    println!(
        "wrote {} record(s) to {}",
        outcome.records_written,
        outcome.output_path.display()
    );
    Ok(ExitCode::SUCCESS)
}

pub(crate) struct RunRestJsonArgs {
    pub(crate) project: PathBuf,
    pub(crate) request: PathBuf,
    pub(crate) header_values: Option<PathBuf>,
    pub(crate) allow_live_rest: bool,
    pub(crate) allow_insecure_http: bool,
    pub(crate) response_identity: PathBuf,
    pub(crate) output_identity: PathBuf,
    pub(crate) parameters: Vec<String>,
}

pub(crate) fn run_rest_json(args: RunRestJsonArgs) -> anyhow::Result<ExitCode> {
    let policy = if args.allow_live_rest {
        cli::RestExecutionPolicy::AllowSingleRequest {
            allow_insecure_http: args.allow_insecure_http,
        }
    } else {
        cli::RestExecutionPolicy::Deny
    };
    // Denial precedes request-file reads and parameter diagnostics.
    if policy == cli::RestExecutionPolicy::Deny {
        return Err(cli::RestJsonError::Disabled.into());
    }
    let parameters = parse_runtime_parameters(&args.parameters)?;
    let mut options =
        cli::RestJsonMappingOptions::new(&args.response_identity, &args.output_identity);
    options.runtime_parameters = Some(&parameters);
    let outcome = cli::run_project_rest_json_request_file_payloads(
        &args.project,
        &args.request,
        args.header_values.as_deref(),
        policy,
        &options,
    )?;
    let artifact = outcome
        .artifacts
        .first()
        .context("REST mapping returned no artifact")?;
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(&artifact.bytes)?;
    stdout.flush()?;
    Ok(ExitCode::SUCCESS)
}
