//! Project validation command (`validate`).

use std::path::Path;
use std::process::ExitCode;

use anyhow::bail;

use super::DiagnosticFormat;

pub(crate) fn validate(diagnostics: DiagnosticFormat, project: &Path) -> anyhow::Result<ExitCode> {
    let issues = cli::validate_project(project)?;
    if issues.is_empty() {
        println!("{} is valid", project.display());
        return Ok(ExitCode::SUCCESS);
    }
    for issue in &issues {
        diagnostics.validation_error("validate", issue);
    }
    if matches!(diagnostics, DiagnosticFormat::Json) {
        return Ok(ExitCode::FAILURE);
    }
    bail!("project has {} validation issue(s)", issues.len())
}
