//! Saved primary filename document projects: the explicit local filesystem
//! host, one interpreter run over every selected document, and staged
//! publication of the one complete output document in the route's format.
//!
//! The project's saved source path is never read. Filenames resolve only
//! beneath the host-selected input root, and no network source is reachable.

use std::cell::RefCell;
use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, bail};
use document_source::{
    DEFAULT_LOCAL_DOCUMENT_BYTES, LocalFileError, LocalPrimaryFiles, PrimarySourceHost, SourceData,
};
use format_csv::{
    CsvAcquisitionError, CsvByteDecodingPolicy, CsvReadOptions, CsvSourceAcquisition,
    CsvSourceError,
};
use mapping::{
    DocumentProject, PrimaryDocumentFormat, PrimaryDocumentShape, PrimaryFileSelection,
    PrimaryRouteError, PrimaryRouteSide,
};

use crate::output_documents::{
    Publication, attach_new_file, check_destination, reject_protected_files,
};
use crate::{RunOutcome, WrittenOutput, absolute_mapping_path, resolve_run_path};

/// Default number of documents one run may select.
pub const DEFAULT_MAX_PRIMARY_DOCUMENTS: usize = 1024;
/// Upper bound of one complete output document.
pub const MAX_PRIMARY_DOCUMENT_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

/// Host policy of one primary document run: where documents load from and
/// how many and how large they may be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimaryDocumentPolicy {
    pub input_root: PathBuf,
    pub max_document_bytes: u64,
    pub max_documents: usize,
}

impl PrimaryDocumentPolicy {
    pub fn new(input_root: impl Into<PathBuf>) -> Self {
        Self {
            input_root: input_root.into(),
            max_document_bytes: DEFAULT_LOCAL_DOCUMENT_BYTES,
            max_documents: DEFAULT_MAX_PRIMARY_DOCUMENTS,
        }
    }
}

/// A failure reported by a shared format reader or writer, with its context.
#[derive(Debug)]
pub struct DocumentFormatError(anyhow::Error);

impl fmt::Display for DocumentFormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#}", self.0)
    }
}

impl std::error::Error for DocumentFormatError {}

/// Why one loaded primary document could not be read.
#[derive(Debug)]
pub enum PrimaryInputError {
    EdiBoundary(Box<codegen_runtime::EdiBoundaryError>),
    Edi(format_edi::EdiFormatError),
    FixedWidth(Box<codegen_runtime::FixedWidthBoundaryError>),
    Csv(CsvSourceError),
    Json(Box<codegen_runtime::JsonBoundaryError>),
    Document(DocumentFormatError),
}

impl fmt::Display for PrimaryInputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EdiBoundary(error) => error.fmt(f),
            Self::Edi(error) => error.fmt(f),
            Self::FixedWidth(error) => error.fmt(f),
            Self::Csv(error) => error.fmt(f),
            Self::Json(error) => error.fmt(f),
            Self::Document(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for PrimaryInputError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::EdiBoundary(error) => Some(error.as_ref()),
            Self::Edi(error) => Some(error),
            Self::FixedWidth(error) => Some(error.as_ref()),
            Self::Csv(error) => Some(error),
            Self::Json(error) => Some(error.as_ref()),
            Self::Document(error) => Some(error),
        }
    }
}

/// Typed failure of one primary document run before publication; `E` is the
/// host's failure.
#[derive(Debug)]
pub enum PrimaryDocumentError<E = LocalFileError> {
    EdiOutput(format_edi::EdiFormatError),
    FixedWidthOutput(Box<codegen_runtime::FixedWidthBoundaryError>),
    /// The saved formats have no primary document route.
    Route(PrimaryRouteError),
    /// The input root is unavailable.
    Root(LocalFileError),
    Run(engine::PrimaryDocumentRunError<E, PrimaryInputError>),
    /// The mapped target cannot be written in the route's format.
    Output(DocumentFormatError),
    JsonOutput(Box<codegen_runtime::JsonBoundaryError>),
    /// The complete output exceeds its byte limit.
    OutputTooLarge {
        maximum: usize,
    },
}

impl<E: fmt::Display> fmt::Display for PrimaryDocumentError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EdiOutput(error) => error.fmt(f),
            Self::FixedWidthOutput(error) => error.fmt(f),
            Self::Route(error) => error.fmt(f),
            Self::Root(error) => error.fmt(f),
            Self::Run(error) => error.fmt(f),
            Self::Output(error) => error.fmt(f),
            Self::JsonOutput(error) => error.fmt(f),
            Self::OutputTooLarge { maximum } => {
                write!(f, "the primary document output exceeds {maximum} bytes")
            }
        }
    }
}

impl<E: std::error::Error + 'static> std::error::Error for PrimaryDocumentError<E> {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::EdiOutput(error) => Some(error),
            Self::FixedWidthOutput(error) => Some(error.as_ref()),
            Self::Route(error) => Some(error),
            Self::Root(error) => Some(error),
            Self::Run(error) => Some(error),
            Self::Output(error) => Some(error),
            Self::JsonOutput(error) => Some(error.as_ref()),
            Self::OutputTooLarge { .. } => None,
        }
    }
}

/// One complete output document and the documents that produced it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrimaryDocumentOutput {
    pub bytes: Vec<u8>,
    pub records: usize,
    /// Logical requests loaded, in load order.
    pub documents: Vec<String>,
    /// Resolved locations of the loaded documents, in load order.
    pub locations: Vec<PathBuf>,
}

/// Reads a saved primary filename document project.
pub fn load_document_project(path: &Path) -> anyhow::Result<DocumentProject> {
    let bytes = std::fs::read(path)
        .with_context(|| format!("reading document project {}", path.display()))?;
    mapping::document_project_file::decode_bytes(&bytes)
        .with_context(|| format!("parsing document project {}", path.display()))
}

/// The CSV side whose identity is neither an explicit CSV kind nor, without
/// any kind, a saved `.csv` path. Shared with CSV document generation.
pub(crate) fn csv_document_identity(project: &mapping::Project) -> Result<(), &'static str> {
    for (side, path, options) in [
        (
            "source",
            project.source_path.as_deref(),
            &project.source_options,
        ),
        (
            "target",
            project.target_path.as_deref(),
            &project.target_options,
        ),
    ] {
        let kind = options.tabular_kind;
        let extension = path
            .and_then(|p| Path::new(p).extension())
            .and_then(|s| s.to_str());
        if kind != Some(mapping::TabularBoundaryKind::Csv)
            && (kind.is_some() || !extension.is_some_and(|s| s.eq_ignore_ascii_case("csv")))
        {
            return Err(side);
        }
    }
    Ok(())
}

/// Acquire primary CSV row occurrences, without running a mapping. The host
/// chooses path/wildcard/URI policy and performs every physical load. Filename
/// evaluation and callbacks are deferred until iteration, with no preview fallback.
pub fn acquire_primary_csv<'a, E: 'a, I, Select, Load>(
    document: &'a DocumentProject,
    execution: &engine::ExecutionContext<'a>,
    select: Select,
    load: Load,
    decoding: CsvByteDecodingPolicy,
    maximum: usize,
) -> Result<
    CsvSourceAcquisition<'a, engine::PrimaryFilenameEvaluationError, E>,
    CsvAcquisitionError<engine::PrimaryFilenameEvaluationError, E>,
>
where
    I: Iterator<Item = Result<String, E>> + 'a,
    Select: FnOnce(&str) -> Result<I, E> + 'a,
    Load: FnMut(&str) -> Result<SourceData, E> + 'a,
{
    if document.project().execution_contract.is_some() {
        engine::admit_primary_document_source_contract(document.project(), execution)
            .map_err(|error| CsvAcquisitionError::Filename(error.into()))?;
        // Row acquisition cannot supply the contract's singular primary group.
        return Err(CsvAcquisitionError::Filename(
            engine::EngineError::from(mapping::SourceContractViolation {
                path: Vec::new(),
                reason: mapping::SourceContractReason::UnsupportedModel,
            })
            .into(),
        ));
    }
    let execution = *execution;
    CsvSourceAcquisition::new(
        move || engine::evaluate_primary_filename(document, &execution),
        select,
        load,
        &document.project().source,
        CsvReadOptions::from(&document.project().source_options),
        decoding,
        maximum,
    )
}

/// [`engine::run_primary_document`] for a CSV route, parsing each document with
/// the project's CSV dialect and `decoding`. Every row keeps its own document
/// origin and local position.
pub fn run_primary_csv_document<H: PrimarySourceHost>(
    document: &DocumentProject,
    execution: &engine::ExecutionContext<'_>,
    host: &H,
    decoding: CsvByteDecodingPolicy,
    maximum: usize,
) -> Result<ir::Instance, engine::PrimaryDocumentRunError<H::Error, CsvSourceError>> {
    engine::admit_primary_document_source_contract(document.project(), execution)
        .map_err(engine::PrimaryDocumentRunError::Mapping)?;
    match document.primary_route() {
        Ok(route) if route.format != PrimaryDocumentFormat::Csv => {
            return Err(engine::PrimaryDocumentRunError::Route(
                PrimaryRouteError::NotAdmitted {
                    side: PrimaryRouteSide::Source,
                    format: route.format.name(),
                },
            ));
        }
        _ => {}
    }
    engine::run_primary_document(
        document,
        execution,
        host,
        maximum,
        format_csv::primary_csv_parser(document.project(), decoding),
    )
}

/// The refusals of a document run that need no input: the route, the
/// filename plan and the embedded mapping.
pub fn check_primary_document(document: &DocumentProject) -> anyhow::Result<()> {
    document.primary_route()?;
    document.global_filename()?;
    document.global_output_filename()?;
    let issues = engine::validate_primary_document_with(document, crate::format_validators());
    if !issues.is_empty() {
        bail!(
            "primary document mapping has {} validation issue(s)",
            issues.len()
        );
    }
    Ok(())
}

/// The payload identity a route's documents are read and written under, so
/// a request's own extension never selects another format.
fn route_identity(format: PrimaryDocumentFormat) -> &'static Path {
    Path::new(match format {
        PrimaryDocumentFormat::Edi(_) => "document.edi",
        PrimaryDocumentFormat::FixedWidth => "document.dat",
        PrimaryDocumentFormat::Csv => "document.csv",
        PrimaryDocumentFormat::Xml => "document.xml",
        PrimaryDocumentFormat::Json => "document.json",
    })
}

struct RecordingHost {
    files: LocalPrimaryFiles,
    documents: RefCell<Vec<(String, PathBuf)>>,
}

impl PrimarySourceHost for RecordingHost {
    type Error = LocalFileError;

    fn select(
        &self,
        filename: &str,
        selection: PrimaryFileSelection,
    ) -> Result<Vec<String>, LocalFileError> {
        self.files.select(filename, selection)
    }

    fn load(&self, request: &str) -> Result<SourceData, LocalFileError> {
        let data = self.files.load(request)?;
        if let Some(location) = &data.resolved_path {
            self.documents
                .borrow_mut()
                .push((request.to_owned(), PathBuf::from(location)));
        }
        Ok(data)
    }
}

/// Runs `document` once over every document its filename selects beneath the
/// policy's input root and serializes the one complete output in the route's
/// format. Nothing is published. `project_path` is the active mapping path
/// seen by the mapping.
pub fn execute_primary_document(
    document: &DocumentProject,
    project_path: &Path,
    policy: &PrimaryDocumentPolicy,
    runtime_parameters: Option<&engine::RuntimeParameters>,
) -> Result<PrimaryDocumentOutput, PrimaryDocumentError> {
    document
        .primary_route()
        .map_err(PrimaryDocumentError::Route)?;
    document.global_filename().map_err(|error| {
        PrimaryDocumentError::Run(engine::PrimaryDocumentRunError::Acquisition(
            document_source::PrimaryAcquisitionError::Filename(error.into()),
        ))
    })?;
    let issues = engine::validate_primary_document_with(document, crate::format_validators());
    if !issues.is_empty() {
        return Err(PrimaryDocumentError::Run(
            engine::PrimaryDocumentRunError::Invalid(issues),
        ));
    }
    let host = RecordingHost {
        files: LocalPrimaryFiles::new(&policy.input_root)
            .map_err(PrimaryDocumentError::Root)?
            .with_max_document_bytes(policy.max_document_bytes),
        documents: RefCell::new(Vec::new()),
    };
    let (bytes, records) = execute_primary_document_with_host(
        document,
        project_path,
        &host,
        policy.max_documents,
        runtime_parameters,
    )?;
    let (documents, locations) = host.documents.into_inner().into_iter().unzip();
    Ok(PrimaryDocumentOutput {
        bytes,
        records,
        documents,
        locations,
    })
}

/// [`execute_primary_document`] through an explicit host. Returns the
/// complete output and its record count.
pub fn execute_primary_document_with_host<H: PrimarySourceHost>(
    document: &DocumentProject,
    project_path: &Path,
    host: &H,
    max_documents: usize,
    runtime_parameters: Option<&engine::RuntimeParameters>,
) -> Result<(Vec<u8>, usize), PrimaryDocumentError<H::Error>> {
    let project = document.project();
    let route = document
        .primary_route()
        .map_err(PrimaryDocumentError::Route)?;
    let current_datetime = jiff::Zoned::now()
        .strftime("%Y-%m-%dT%H:%M:%S%.f%:z")
        .to_string();
    let mut execution = engine::ExecutionContext::new(project_path)
        .with_current_datetime(&current_datetime)
        .with_xml_serializer(&crate::FormatXmlSerializer)
        .with_format_validators(crate::format_validators());
    if let Some(parameters) = runtime_parameters {
        execution = execution.with_parameters(parameters);
    }
    let identity = route_identity(route.format);
    // Each member of a document set is one ordinary document of the source.
    let mut member_options = project.source_options.clone();
    member_options.local_xml_file_set = false;
    let mut csv = format_csv::primary_csv_parser(project, CsvByteDecodingPolicy::StrictUtf8);
    let mut json_budget = codegen_runtime::PrimaryJsonInputBudget::default();
    let mut edi_budget = codegen_runtime::EdiInputBudget::default();
    let mut fixed_budget = codegen_runtime::FixedWidthInputBudget::default();
    let output = engine::run_primary_document(
        document,
        &execution,
        host,
        max_documents,
        |request, data| match route.format {
            PrimaryDocumentFormat::Edi(kind) => {
                edi_budget
                    .charge(data.bytes.len())
                    .map_err(|error| PrimaryInputError::EdiBoundary(Box::new(error)))?;
                format_edi::document::parse(&project.source, &member_options, kind, &data.bytes)
                    .map_err(PrimaryInputError::Edi)
            }
            PrimaryDocumentFormat::FixedWidth => {
                let layout = project
                    .source_options
                    .fixed_width
                    .as_ref()
                    .expect("admitted fixed-width layout");
                fixed_budget
                    .charge(data.bytes.len())
                    .and_then(|()| {
                        codegen_runtime::parse_fixed_width_bytes(
                            &project.source,
                            layout,
                            request,
                            data.resolved_path.as_deref(),
                            &data.bytes,
                        )
                    })
                    .map_err(|error| PrimaryInputError::FixedWidth(Box::new(error)))
            }
            PrimaryDocumentFormat::Csv => csv(request, data).map_err(PrimaryInputError::Csv),
            PrimaryDocumentFormat::Json => {
                parse_primary_json(&project.source, &mut json_budget, &data.bytes)
                    .map_err(|error| PrimaryInputError::Json(Box::new(error)))
            }
            PrimaryDocumentFormat::Xml => crate::PayloadDocument::new(identity, &data.bytes)
                .and_then(|payload| {
                    crate::payload::read_payload(payload, &project.source, &member_options)
                })
                .map_err(|error| PrimaryInputError::Document(DocumentFormatError(error))),
        },
    )
    .map_err(PrimaryDocumentError::Run)?;
    let output_route = if document.output_filename().is_some() {
        mapping::PrimaryDocumentRoute {
            format: PrimaryDocumentFormat::Json,
            shape: PrimaryDocumentShape::Document,
        }
    } else {
        route
    };
    render_primary_output(
        output_route,
        &project.target,
        &project.target_options,
        &output,
        &current_datetime,
        MAX_PRIMARY_DOCUMENT_OUTPUT_BYTES,
    )
}

fn parse_primary_json(
    schema: &ir::SchemaNode,
    budget: &mut codegen_runtime::PrimaryJsonInputBudget,
    bytes: &[u8],
) -> Result<ir::Instance, codegen_runtime::JsonBoundaryError> {
    budget.charge(bytes.len())?;
    let schema = serde_json::to_string(schema).map_err(|error| {
        codegen_runtime::JsonBoundaryError::InvalidEmbeddedSchema {
            message: error.to_string(),
        }
    })?;
    codegen_runtime::parse_json_bytes(&schema, bytes)
}

fn render_primary_output<E>(
    route: mapping::PrimaryDocumentRoute,
    target: &ir::SchemaNode,
    options: &mapping::FormatOptions,
    output: &ir::Instance,
    current_datetime: &str,
    maximum: usize,
) -> Result<(Vec<u8>, usize), PrimaryDocumentError<E>> {
    if let PrimaryDocumentFormat::Edi(kind) = route.format {
        let bytes =
            format_edi::document::serialize(target, options, kind, output, current_datetime)
                .map_err(PrimaryDocumentError::EdiOutput)?;
        if bytes.len() > maximum {
            return Err(PrimaryDocumentError::OutputTooLarge { maximum });
        }
        return Ok((bytes, 1));
    }
    if route.format == PrimaryDocumentFormat::FixedWidth {
        let layout = options
            .fixed_width
            .as_ref()
            .expect("admitted fixed-width output layout");
        let rows = output.as_repeated().ok_or_else(|| {
            PrimaryDocumentError::FixedWidthOutput(Box::new(
                codegen_runtime::FixedWidthBoundaryError::RootShape,
            ))
        })?;
        let bytes = format_csv::to_bytes_fixed_width_bounded(target, rows, layout, maximum)
            .map_err(|error| match error {
                format_csv::CsvBoundedError::Format(error) => {
                    PrimaryDocumentError::FixedWidthOutput(Box::new(
                        codegen_runtime::FixedWidthBoundaryError::Format(error),
                    ))
                }
                format_csv::CsvBoundedError::OutputTooLarge { maximum } => {
                    PrimaryDocumentError::OutputTooLarge { maximum }
                }
            })?;
        return Ok((bytes, rows.len()));
    }
    if route.format == PrimaryDocumentFormat::Json {
        let schema = serde_json::to_string(target).map_err(|error| {
            PrimaryDocumentError::JsonOutput(Box::new(
                codegen_runtime::JsonBoundaryError::InvalidEmbeddedSchema {
                    message: error.to_string(),
                },
            ))
        })?;
        let bytes = codegen_runtime::serialize_json_bytes(&schema, output)
            .map_err(|error| PrimaryDocumentError::JsonOutput(Box::new(error)))?;
        if bytes.len() > maximum {
            return Err(PrimaryDocumentError::OutputTooLarge { maximum });
        }
        let records = output.as_repeated().map_or(1, |rows| rows.len());
        return Ok((bytes, records));
    }
    if route.format == PrimaryDocumentFormat::Csv {
        let rows = output.as_repeated().ok_or_else(|| {
            PrimaryDocumentError::Output(DocumentFormatError(anyhow::anyhow!(
                "mapping did not produce a repeating row set for a CSV output"
            )))
        })?;
        let bytes = format_csv::to_bytes_with_options_bounded(
            target,
            rows,
            &format_csv::CsvWriteOptions::from(options),
            maximum,
        )
        .map_err(|error| match error {
            format_csv::CsvBoundedError::OutputTooLarge { maximum } => {
                PrimaryDocumentError::OutputTooLarge { maximum }
            }
            format_csv::CsvBoundedError::Format(error) => {
                PrimaryDocumentError::Output(DocumentFormatError(error.into()))
            }
        })?;
        return Ok((bytes, rows.len()));
    }
    let (bytes, records) = crate::payload::render_payload(
        route_identity(route.format),
        target,
        output,
        options,
        current_datetime,
    )
    .map_err(|error| PrimaryDocumentError::Output(DocumentFormatError(error)))?;
    if bytes.len() > maximum {
        return Err(PrimaryDocumentError::OutputTooLarge { maximum });
    }
    let records = match (route.shape, output) {
        (PrimaryDocumentShape::Rows, ir::Instance::Repeated(rows)) => rows.len(),
        _ => records,
    };
    Ok((bytes, records))
}

/// Loads a saved document project, runs it and publishes the complete output
/// to `output_path`, or to the project's saved target path when omitted. The
/// output never replaces the project or a document the run read.
pub fn run_primary_document_file(
    project_path: &Path,
    output_path: Option<&Path>,
    policy: &PrimaryDocumentPolicy,
    runtime_parameters: Option<&engine::RuntimeParameters>,
) -> anyhow::Result<RunOutcome> {
    let document = load_document_project(project_path)?;
    run_primary_document_with_publication(
        &document,
        project_path,
        output_path,
        policy,
        runtime_parameters,
        Publication::Replace,
    )
}

/// Runs an in-memory primary document and creates the chosen output in an
/// existing directory only if its name is still unused. A connected output
/// filename cannot be overridden.
/// The gate runs once the complete document is staged, before it is published.
pub fn run_primary_document_create_new(
    document: &DocumentProject,
    project_path: &Path,
    output_path: &Path,
    policy: &PrimaryDocumentPolicy,
    parameters: Option<&engine::RuntimeParameters>,
    before_publish: &dyn Fn() -> bool,
) -> anyhow::Result<RunOutcome> {
    run_primary_document_with_publication(
        document,
        project_path,
        Some(output_path),
        policy,
        parameters,
        Publication::CreateNew(before_publish),
    )
}

fn run_primary_document_with_publication(
    document: &DocumentProject,
    project_path: &Path,
    output_path: Option<&Path>,
    policy: &PrimaryDocumentPolicy,
    runtime_parameters: Option<&engine::RuntimeParameters>,
    publication: Publication<'_>,
) -> anyhow::Result<RunOutcome> {
    let mut execution = engine::ExecutionContext::new(project_path);
    if let Some(parameters) = runtime_parameters {
        execution = execution.with_parameters(parameters);
    }
    let connected_output = engine::evaluate_output_filename(document, &execution)?;
    if connected_output.is_some() && output_path.is_some() {
        bail!(
            "--output cannot override a connected output filename; bind its runtime parameter instead"
        );
    }
    let output_path = resolve_run_path(
        project_path,
        output_path,
        connected_output
            .as_deref()
            .or(document.project().target_path.as_deref()),
        "output",
        "target_path",
        false,
    )?;
    if publication.is_create_new() {
        crate::output_documents::check_new_static_parent(&output_path)?;
    }
    let active = absolute_mapping_path(project_path)?;
    let output = execute_primary_document(document, &active, policy, runtime_parameters)?;
    if publication.is_create_new() {
        let mut protected = vec![project_path];
        protected.extend(output.locations.iter().map(PathBuf::as_path));
        reject_protected_files(
            std::iter::once(output_path.as_path()),
            &protected,
            publication,
        )?;
    } else {
        let destination = comparable(&output_path);
        if destination == comparable(project_path)
            || output
                .locations
                .iter()
                .any(|location| comparable(location) == destination)
        {
            bail!(
                "output {} would replace the project or one of its input documents",
                output_path.display()
            );
        }
    }
    publish(&output_path, &output.bytes, publication)?;
    let written = WrittenOutput {
        name: document.project().target.name.clone(),
        records_written: output.records,
        path: output_path.clone(),
    };
    Ok(RunOutcome {
        records_written: output.records,
        input_path: policy.input_root.clone(),
        output_path,
        primary_outputs: Vec::new(),
        extra_outputs: Vec::new(),
        artifacts: vec![written],
    })
}

/// The canonical form of an existing path, or of its existing parent joined
/// with its file name.
fn comparable(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return canonical;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => {
            let parent = if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            };
            std::fs::canonicalize(parent)
                .map(|parent| parent.join(name))
                .unwrap_or_else(|_| path.to_path_buf())
        }
        _ => path.to_path_buf(),
    }
}

static STAGE: AtomicU64 = AtomicU64::new(0);

/// Writes a complete sibling file before attaching it to the destination.
fn publish(path: &Path, bytes: &[u8], publication: Publication<'_>) -> anyhow::Result<()> {
    check_destination(path, publication)?;
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !publication.is_create_new() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating output directory {}", parent.display()))?;
    }
    let name = path
        .file_name()
        .with_context(|| format!("output {} has no file name", path.display()))?
        .to_string_lossy();
    for _ in 0..64 {
        let staged = parent.join(format!(
            ".{name}.ferrule-stage-{}-{}",
            std::process::id(),
            STAGE.fetch_add(1, Ordering::Relaxed)
        ));
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => {
                return Err(error).with_context(|| format!("staging output {}", staged.display()));
            }
        };
        let write = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        let result = write
            .with_context(|| format!("writing staged output {}", staged.display()))
            .and_then(|()| match publication {
                Publication::Replace => std::fs::rename(&staged, path)
                    .with_context(|| format!("publishing output {}", path.display())),
                Publication::CreateNew(_) => {
                    publication.check_gate()?;
                    attach_new_file(&staged, path)
                }
            });
        if publication.is_create_new() || result.is_err() {
            let _ = std::fs::remove_file(&staged);
        }
        return result;
    }
    bail!("could not reserve a staging file for {}", path.display())
}

#[cfg(test)]
#[path = "primary_document_tests.rs"]
mod tests;
