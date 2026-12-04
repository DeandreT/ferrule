//! Diagnostic formatting and pre-parse CLI inspection for `--diagnostics`.

use std::ffi::OsString;

use clap::ValueEnum;
use serde_json::json;

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum DiagnosticFormat {
    Human,
    Json,
}

impl DiagnosticFormat {
    pub(crate) fn warning(self, command: &str, message: &str) {
        self.emit(command, "warning", None, message);
    }

    pub(crate) fn validation_error(self, command: &str, issue: &engine::ValidationIssue) {
        self.emit(command, "error", Some(&issue.location), &issue.message);
    }

    pub(crate) fn export_issue(self, issue: &mfd::ExportCompatibilityIssue, blocking: bool) {
        let severity = if blocking { "error" } else { "warning" };
        match self {
            Self::Human => {
                let component = match issue.component_uid {
                    Some(uid) => format!("{} (uid {uid})", issue.component),
                    None => issue.component.clone(),
                };
                eprintln!(
                    "{severity}: MFD compatibility in {component}: {}",
                    issue.message
                );
            }
            Self::Json => {
                eprintln!(
                    "{}",
                    json!({
                        "schema_version": 1,
                        "command": "export-mfd",
                        "severity": severity,
                        "feature": issue.feature,
                        "component": issue.component,
                        "component_uid": issue.component_uid,
                        "message": issue.message,
                    })
                );
            }
        }
    }

    pub(crate) fn error(self, command: &str, error: &anyhow::Error) {
        match self {
            Self::Human => eprintln!("Error: {error:?}"),
            Self::Json => {
                let message = format!("{error:#}");
                self.emit(command, "error", None, &message);
            }
        }
    }

    pub(crate) fn emit(self, command: &str, severity: &str, location: Option<&str>, message: &str) {
        match self {
            Self::Human => match severity {
                "warning" => eprintln!("warning: {message}"),
                "info" => eprintln!("{message}"),
                _ => match location {
                    Some(location) => eprintln!("error: {location}: {message}"),
                    None => eprintln!("Error: {message}"),
                },
            },
            Self::Json => {
                let mut diagnostic = json!({
                    "schema_version": 1,
                    "command": command,
                    "severity": severity,
                    "message": message,
                });
                if let Some(location) = location {
                    diagnostic["location"] = json!(location);
                }
                eprintln!("{diagnostic}");
            }
        }
    }
}

pub(crate) fn json_diagnostics_requested(args: &[OsString]) -> bool {
    args.iter().any(|arg| arg == "--diagnostics=json")
        || args
            .windows(2)
            .any(|pair| pair[0] == "--diagnostics" && pair[1] == "json")
}

pub(crate) fn command_name_from_args(args: &[OsString]) -> Option<&'static str> {
    const COMMANDS: [&str; 13] = [
        "bundle-project",
        "run",
        "run-document",
        "run-rest-json",
        "run-pipeline",
        "validate",
        "generate",
        "import-xsd",
        "import-json-schema",
        "import-db",
        "import-mfd",
        "export-mfd",
        "completions",
    ];
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--diagnostics" {
            args.next();
            continue;
        }
        if arg
            .to_str()
            .is_some_and(|arg| arg.starts_with("--diagnostics="))
        {
            continue;
        }
        if arg.to_str().is_some_and(|arg| arg.starts_with('-')) {
            continue;
        }
        return COMMANDS.into_iter().find(|command| arg == command);
    }
    None
}
