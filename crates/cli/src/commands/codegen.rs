//! Code generation command (`generate`) and CLI profile enums.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, bail};
use clap::ValueEnum;

use crate::generate_args;

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum CodegenLanguage {
    Rust,
    Csharp,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum CodegenX12EnvelopeProfile {
    SingleTransaction,
    GroupedTransactions,
    #[value(name = "repeating-interchanges", alias = "mapforce-interchanges")]
    RepeatingInterchanges,
}

impl From<CodegenX12EnvelopeProfile> for codegen::X12EnvelopeProfile {
    fn from(profile: CodegenX12EnvelopeProfile) -> Self {
        match profile {
            CodegenX12EnvelopeProfile::SingleTransaction => Self::SingleTransaction,
            CodegenX12EnvelopeProfile::GroupedTransactions => Self::GroupedTransactions,
            CodegenX12EnvelopeProfile::RepeatingInterchanges => Self::REPEATING_INTERCHANGES,
        }
    }
}

pub(crate) struct GenerateArgs {
    pub(crate) project: PathBuf,
    pub(crate) language: CodegenLanguage,
    pub(crate) out: PathBuf,
    pub(crate) rust_runtime_path: Option<PathBuf>,
    pub(crate) csv_output: bool,
    pub(crate) csv_document_output: bool,
    pub(crate) json5_adapters: bool,
    pub(crate) x12_adapters: bool,
    pub(crate) x12_source_envelope_profile: Option<CodegenX12EnvelopeProfile>,
    pub(crate) x12_target_envelope_profile: Option<CodegenX12EnvelopeProfile>,
    pub(crate) static_document_adapters: bool,
    pub(crate) csv_x12_adapters: bool,
    pub(crate) csv_x12_target_envelope_profile: Option<CodegenX12EnvelopeProfile>,
    pub(crate) csv_json_adapters: bool,
    pub(crate) csv_document_adapters: bool,
    pub(crate) primary_documents: bool,
    pub(crate) primary_mapped_csv_documents: Option<String>,
    pub(crate) raw_delimited_crlf: bool,
    pub(crate) identity: generate_args::GenerateIdentityArgs,
}

pub(crate) fn generate(args: GenerateArgs) -> anyhow::Result<ExitCode> {
    if args.csv_json_adapters && matches!(args.language, CodegenLanguage::Rust) {
        bail!("--csv-json-adapters requires --language csharp");
    }
    if args.csv_x12_adapters && matches!(args.language, CodegenLanguage::Rust) {
        bail!("--csv-x12-adapters requires --language csharp");
    }
    if args.static_document_adapters && matches!(args.language, CodegenLanguage::Rust) {
        bail!("--static-document-adapters currently requires --language csharp");
    }
    let target = match args.language {
        CodegenLanguage::Rust => cli::GenerateTarget::Rust {
            runtime_path: args.rust_runtime_path.context(
                "--rust-runtime-path is required for --language rust until the runtime crate is published",
            )?,
        },
        CodegenLanguage::Csharp => {
            if args.rust_runtime_path.is_some() {
                bail!("--rust-runtime-path applies only to --language rust");
            }
            cli::GenerateTarget::CSharp
        }
    };
    let settings = args
        .identity
        .settings(matches!(args.language, CodegenLanguage::Rust))?;
    let profile = if let Some(rows_field) = args.primary_mapped_csv_documents {
        if args.raw_delimited_crlf {
            cli::GenerateProfile::PrimaryMappedRawDelimitedDocument { rows_field }
        } else {
            cli::GenerateProfile::PrimaryMappedCsvDocument { rows_field }
        }
    } else if args.primary_documents {
        if args.raw_delimited_crlf {
            cli::GenerateProfile::PrimaryRawDelimitedDocument
        } else {
            cli::GenerateProfile::PrimaryDocument
        }
    } else if args.csv_document_adapters {
        if args.raw_delimited_crlf {
            cli::GenerateProfile::RawDelimitedDocument
        } else {
            cli::GenerateProfile::CsvDocument
        }
    } else if args.csv_json_adapters {
        cli::GenerateProfile::CsvJson
    } else if args.csv_x12_adapters {
        cli::GenerateProfile::CsvX12 {
            target_envelope: args.csv_x12_target_envelope_profile.map(Into::into),
        }
    } else if args.static_document_adapters {
        cli::GenerateProfile::StaticDocuments {
            source_envelope: args.x12_source_envelope_profile.map(Into::into),
            target_envelope: args.x12_target_envelope_profile.map(Into::into),
        }
    } else if args.x12_adapters {
        cli::GenerateProfile::X12 {
            source_envelope: args.x12_source_envelope_profile.map(Into::into),
            target_envelope: args.x12_target_envelope_profile.map(Into::into),
        }
    } else if args.json5_adapters {
        cli::GenerateProfile::Json5
    } else if args.csv_output {
        cli::GenerateProfile::CsvOutput
    } else if args.csv_document_output {
        cli::GenerateProfile::CsvDocumentOutput
    } else {
        cli::GenerateProfile::Ordinary
    };
    let outcome =
        cli::generate_project_with_settings(&args.project, &args.out, target, profile, &settings)?;
    println!(
        "generated {} file(s) in {}",
        outcome.files_written,
        outcome.output_directory.display()
    );
    Ok(ExitCode::SUCCESS)
}
