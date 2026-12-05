//! Import, export, and project bundling commands.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::ValueEnum;
use serde_json::json;

use super::DiagnosticFormat;

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum MfdExportProfile {
    FerruleExtensions,
    NativeMfd,
}

impl From<MfdExportProfile> for mfd::ExportProfile {
    fn from(profile: MfdExportProfile) -> Self {
        match profile {
            MfdExportProfile::FerruleExtensions => Self::FerruleExtensions,
            MfdExportProfile::NativeMfd => Self::NativeMfd,
        }
    }
}

pub(crate) struct BundleProjectArgs {
    pub(crate) root: PathBuf,
    pub(crate) project: String,
    pub(crate) resources: Vec<String>,
    pub(crate) edi_catalogs: Vec<String>,
    pub(crate) json_schema_catalogs: Vec<String>,
    pub(crate) include_inputs: bool,
    pub(crate) out: PathBuf,
}

pub(crate) fn bundle_project(args: BundleProjectArgs) -> anyhow::Result<ExitCode> {
    let catalogs = args
        .edi_catalogs
        .into_iter()
        .map(|root| cli::BundleCatalog {
            kind: cli::BundleCatalogKind::EdiConfig,
            root,
        })
        .chain(
            args.json_schema_catalogs
                .into_iter()
                .map(|root| cli::BundleCatalog {
                    kind: cli::BundleCatalogKind::JsonSchema,
                    root,
                }),
        )
        .collect();
    let outcome = cli::bundle_project(
        &args.root,
        &args.out,
        &cli::BundleOptions {
            project: args.project,
            resources: args.resources,
            catalogs,
            include_inputs: args.include_inputs,
        },
    )?;
    println!(
        "wrote {} file(s), including {} input file(s), to {}",
        outcome.files_written,
        outcome.input_files,
        outcome.output_directory.display()
    );
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn import_xsd(xsd: &Path) -> anyhow::Result<ExitCode> {
    println!("{}", cli::import_xsd(xsd)?);
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn import_json_schema(schema: &Path) -> anyhow::Result<ExitCode> {
    println!("{}", cli::import_json_schema(schema)?);
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn import_db(db: &Path, table: &str) -> anyhow::Result<ExitCode> {
    println!("{}", cli::import_db(db, table)?);
    Ok(ExitCode::SUCCESS)
}

pub(crate) struct ImportMfdArgs {
    pub(crate) mfd: PathBuf,
    pub(crate) out: PathBuf,
    pub(crate) pipeline: bool,
    pub(crate) filename_document: bool,
    pub(crate) require_executable: bool,
    pub(crate) item_ordered_exceptions: bool,
    pub(crate) package_root: Option<PathBuf>,
    pub(crate) package_manifest: Option<PathBuf>,
    pub(crate) edi_catalog_roots: Vec<PathBuf>,
    pub(crate) json_schema_catalog_roots: Vec<PathBuf>,
}

pub(crate) fn import_mfd(
    diagnostics: DiagnosticFormat,
    args: ImportMfdArgs,
) -> anyhow::Result<ExitCode> {
    let warnings = if args.filename_document {
        let mut transport_diagnostic = None;
        let result = cli::import_mfd_filename_document_with_diagnostic(
            &args.mfd,
            &args.out,
            args.package_root.as_deref(),
            args.package_manifest.as_deref(),
            &args.edi_catalog_roots,
            &args.json_schema_catalog_roots,
            args.item_ordered_exceptions,
            matches!(diagnostics, DiagnosticFormat::Json).then_some(&mut transport_diagnostic),
        );
        if let (Err(error), Some(endpoint)) = (&result, transport_diagnostic) {
            eprintln!(
                "{}",
                json!({
                    "schema_version": 1,
                    "command": "import-mfd",
                    "severity": "error",
                    "message": format!("{error:#}"),
                    "feature": "unsupported_filename_endpoint_transport",
                    "endpoint": endpoint,
                })
            );
            return Ok(ExitCode::FAILURE);
        }
        result?
    } else if args.require_executable && !args.item_ordered_exceptions {
        cli::import_mfd_with_profile(
            &args.mfd,
            &args.out,
            args.package_root.as_deref(),
            args.package_manifest.as_deref(),
            &args.edi_catalog_roots,
            &args.json_schema_catalog_roots,
            mfd::ImportProfile::Executable,
        )?
    } else {
        let import = if args.pipeline {
            cli::import_mfd_pipeline_with_exception_order
        } else {
            cli::import_mfd_with_exception_order
        };
        import(
            &args.mfd,
            &args.out,
            args.package_root.as_deref(),
            args.package_manifest.as_deref(),
            &args.edi_catalog_roots,
            &args.json_schema_catalog_roots,
            args.item_ordered_exceptions,
        )?
    };
    for warning in &warnings {
        diagnostics.warning("import-mfd", warning);
    }
    println!(
        "wrote {} ({} warning(s))",
        args.out.display(),
        warnings.len()
    );
    Ok(ExitCode::SUCCESS)
}

pub(crate) struct ExportMfdArgs {
    pub(crate) project: PathBuf,
    pub(crate) out: PathBuf,
    pub(crate) pipeline: bool,
    pub(crate) profile: mfd::ExportProfile,
    pub(crate) check: bool,
    pub(crate) report_json: bool,
}

pub(crate) fn export_mfd(
    diagnostics: DiagnosticFormat,
    args: ExportMfdArgs,
) -> anyhow::Result<ExitCode> {
    let result = if args.pipeline && args.check {
        cli::preflight_mfd_pipeline_export(&args.project, &args.out)
    } else if args.pipeline {
        cli::export_mfd_pipeline_with_profile(&args.project, &args.out, args.profile)
    } else if args.check {
        cli::preflight_mfd_export(&args.project, &args.out)
    } else {
        cli::export_mfd_with_profile(&args.project, &args.out, args.profile)
    };
    let report = match result {
        Ok(report) => report,
        Err(error) => match error.downcast_ref::<mfd::MfdError>() {
            Some(mfd::MfdError::IncompatibleExport(report)) => (**report).clone(),
            _ => return Err(error),
        },
    };
    let accepted = args.profile != mfd::ExportProfile::NativeMfd || report.is_native_compatible();
    let blocking = !accepted;
    for issue in &report.issues {
        diagnostics.export_issue(issue, blocking);
    }
    for warning in &report.warnings {
        if blocking {
            diagnostics.emit("export-mfd", "error", None, warning);
        } else {
            diagnostics.warning("export-mfd", warning);
        }
    }
    if args.report_json {
        let output = json!({
            "schema_version": 1,
            "command": "export-mfd",
            "profile": args.profile,
            "mode": if args.check { "check" } else { "export" },
            "accepted": accepted,
            "report": report,
        });
        println!("{}", serde_json::to_string_pretty(&output)?);
    } else if args.check {
        println!(
            "{}: {} ({} compatibility issue(s), {} export warning(s))",
            args.out.display(),
            export_compatibility_label(report.compatibility),
            report.issues.len(),
            report.warnings.len()
        );
    } else if accepted {
        println!(
            "wrote {} ({} warning(s)); MFD compatibility: {}",
            args.out.display(),
            report.warnings.len(),
            export_compatibility_label(report.compatibility)
        );
    }
    Ok(if accepted {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn export_compatibility_label(compatibility: mfd::ExportCompatibility) -> &'static str {
    match compatibility {
        mfd::ExportCompatibility::NativeMfd => "native MFD",
        mfd::ExportCompatibility::FerruleExtensions => "Ferrule extensions required",
        mfd::ExportCompatibility::Incomplete => "incomplete",
    }
}
