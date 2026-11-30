//! Name-only MFD interchange. Component reading owns library/kind checks,
//! EDIFACT normalization and literal replacement. Native export owns
//! arity-dependent rounding and semantic refusals.

fn names() -> impl Iterator<Item = (&'static str, functions::MfdFunctionName)> {
    functions::builtin_catalog()
        .iter()
        .filter_map(|definition| definition.mfd.map(|mfd| (definition.native_name, mfd)))
}

pub(crate) fn map_name(name: &str) -> Option<&'static str> {
    names().find_map(|(native, mfd)| mfd.import_aliases.contains(&name).then_some(native))
}

pub(crate) fn unmap_function_name(name: &str) -> String {
    functions::builtin(name)
        .and_then(|definition| definition.mfd)
        .map_or(name, |mfd| mfd.export_name)
        .to_string()
}

pub(crate) fn function_library(name: &str) -> &'static str {
    functions::builtin(name)
        .and_then(|definition| definition.mfd)
        .map_or("core", |mfd| mfd.library)
}

#[cfg(test)]
pub(crate) fn export_names() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    names().map(|(native, mfd)| (native, mfd.export_name, mfd.library))
}

#[cfg(test)]
mod tests;
