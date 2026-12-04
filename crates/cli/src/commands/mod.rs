//! Command implementations for the `ferrule` CLI binary.

use anyhow::Context;

pub(crate) mod codegen;
pub(crate) mod diagnostics;
pub(crate) mod import_export;
pub(crate) mod pipeline;
pub(crate) mod run;
pub(crate) mod validate;

#[cfg(test)]
mod codegen_flag_tests;
#[cfg(test)]
mod run_flag_tests;

pub(crate) use diagnostics::DiagnosticFormat;

pub(super) fn parse_runtime_parameters(
    values: &[String],
) -> anyhow::Result<engine::RuntimeParameters> {
    let mut parameters = engine::RuntimeParameters::new();
    for value in values {
        let (name, value) = value
            .split_once('=')
            .with_context(|| format!("runtime parameter `{value}` must use NAME=VALUE"))?;
        parameters
            .insert(name, ir::Value::String(value.to_string()))
            .with_context(|| format!("invalid runtime parameter `{name}`"))?;
    }
    Ok(parameters)
}
