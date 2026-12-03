//! Design-time compilation of bounded .mfd-style EDI configuration files.
//!
//! The configuration is a library of positional data, composite, and
//! segment definitions plus a message/envelope tree. Import expands that
//! library into ferrule's ordinary EDI [`SchemaNode`] representation so the
//! original configuration is not needed at execution time.
//!
//! Runtime schemas remain owned by [`ir`] and serialized constraints and
//! layouts by [`mapping`]. This crate does not form part of the runtime codec
//! dependency graph; execute its embedded results with `format-edi`.

mod definitions;
mod files;
pub mod idoc;
mod parser;
pub mod swift;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod test_support;

use std::path::{Path, PathBuf};

use definitions::{Definitions, compiled_config, load_definitions, load_root_definitions};
pub use files::EdiConfigByteReader;
use files::{Files, parse_document};
use ir::SchemaNode;
use mapping::{EdiImpliedDecimal, EdiLexicalFormat, EdiValueConstraint};
use parser::{MessageName, build_envelope, build_message};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("could not read EDI configuration `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not parse EDI configuration `{path}`: {source}")]
    Xml {
        path: PathBuf,
        #[source]
        source: roxmltree::Error,
    },
    #[error("invalid EDI configuration: {0}")]
    Invalid(String),
    #[error("EDI configuration exceeds the {0} limit")]
    Limit(&'static str),
}

/// A compiled EDI configuration whose schema and formatting metadata no
/// longer depend on the source configuration files.
pub struct CompiledConfig {
    pub schema: SchemaNode,
    pub implied_decimals: Vec<EdiImpliedDecimal>,
    pub lexical_formats: Vec<EdiLexicalFormat>,
    pub value_constraints: Vec<EdiValueConstraint>,
    /// A selected message type that a message configuration does not declare.
    /// A message configuration names its own message, so compilation ignores
    /// the selection; callers that require it to be consumed can refuse.
    pub unconsumed_selection: Option<String>,
}

/// Imports one complete EDI configuration.
///
/// A message configuration is wrapped in its sibling `Envelope.Config`.
/// An envelope configuration uses `selected_messages` to resolve and embed
/// each concrete message selected by the `.mfd` component.
pub fn import_config(
    path: &Path,
    selected_messages: &[String],
) -> Result<CompiledConfig, ConfigError> {
    let authorization_root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    import_config_confined(path, authorization_root, selected_messages)
}

/// Imports one complete EDI configuration while confining every transitive
/// include and sibling message to `authorization_root`.
pub fn import_config_confined(
    path: &Path,
    authorization_root: &Path,
    selected_messages: &[String],
) -> Result<CompiledConfig, ConfigError> {
    import_config_with_files(path, selected_messages, Files::new(authorization_root)?)
}

/// Imports the exact host-supplied immutable bytes for the root, definitions,
/// and selected messages. No filesystem reopen or content-discovery fallback
/// occurs in this mode. The host reader owns root authorization and hash pins.
pub fn import_config_with_byte_reader(
    path: &Path,
    authorization_root: &Path,
    selected_messages: &[String],
    reader: std::rc::Rc<dyn EdiConfigByteReader>,
) -> Result<CompiledConfig, ConfigError> {
    if selected_messages.len() > 32 {
        return Err(ConfigError::Limit("selected message count"));
    }
    import_config_with_files(
        path,
        selected_messages,
        Files::supplied(authorization_root, reader)?,
    )
}

fn import_config_with_files(
    path: &Path,
    selected_messages: &[String],
    mut files: Files,
) -> Result<CompiledConfig, ConfigError> {
    let path = files.confined_file(path)?;
    let mut definitions = Definitions::default();
    load_definitions(&path, &mut files, &mut definitions)?;

    let main_text = files.read(&path)?;
    let main_doc = parse_document(&path, &main_text)?;
    let root = main_doc.root_element();
    let standard = root
        .children()
        .find(|node| node.has_tag_name("Format"))
        .and_then(|node| node.attribute("standard"))
        .ok_or_else(|| ConfigError::Invalid("configuration has no Format/@standard".into()))?;
    let mut schema_nodes = 0usize;

    if let Some(message_layout) = root.children().find(|node| node.has_tag_name("Message")) {
        // A message configuration already names its one message and does not
        // consume a component selection. Report a disagreeing selection so a
        // strict caller can refuse it; ordinary compilation is unchanged.
        let unconsumed_selection = selected_messages
            .iter()
            .find(|selected| selected_layout(&main_doc, selected).is_none())
            .cloned();
        let mut message = build_message(
            message_layout,
            &definitions,
            MessageName::Canonical,
            None,
            &mut schema_nodes,
        )?;
        if standard.eq_ignore_ascii_case("HL7") {
            let message_type = message_layout
                .children()
                .find(|node| node.has_tag_name("MessageType"))
                .and_then(|node| node.text())
                .ok_or_else(|| ConfigError::Invalid("HL7 Message has no MessageType".into()))?;
            message.name = message_type.to_string();
            let mut compiled = compiled_config(message, &definitions);
            compiled.unconsumed_selection = unconsumed_selection;
            return Ok(compiled);
        }
        let envelope_path = files.resolve_sibling(&path, "Envelope.Config")?;
        load_definitions(&envelope_path, &mut files, &mut definitions)?;
        let envelope_text = files.read(&envelope_path)?;
        let envelope_doc = parse_document(&envelope_path, &envelope_text)?;
        let schema = build_envelope(
            envelope_doc.root_element(),
            standard,
            vec![message],
            &definitions,
            &mut schema_nodes,
        )?;
        let mut compiled = compiled_config(schema, &definitions);
        compiled.unconsumed_selection = unconsumed_selection;
        return Ok(compiled);
    }

    let envelope = root
        .children()
        .find(|node| node.has_tag_name("Group"))
        .ok_or_else(|| {
            ConfigError::Invalid("configuration has no Message or Group layout".into())
        })?;
    if selected_messages.is_empty() {
        return Err(ConfigError::Invalid(
            "envelope configuration has no selected message types".into(),
        ));
    }

    let select = envelope
        .descendants()
        .find(|node| node.has_tag_name("Select"))
        .ok_or_else(|| ConfigError::Invalid("envelope has no message Select".into()))?;
    let discriminator = select.attribute("field").map(str::to_string);
    let mut messages = Vec::with_capacity(selected_messages.len());
    for selected in selected_messages {
        let message_path = files.resolve_message(&path, selected)?;
        let new_message = !files.contains(&message_path);
        let message_text = files.read(&message_path)?;
        let message_doc = parse_document(&message_path, &message_text)?;
        let message = selected_layout(&message_doc, selected).ok_or_else(|| {
            ConfigError::Invalid(format!(
                "expected one Message layout declaring selected type `{selected}`"
            ))
        })?;
        if new_message {
            load_root_definitions(
                &message_path,
                message_doc.root_element(),
                &mut files,
                &mut definitions,
            )?;
        }
        messages.push(build_message(
            message,
            &definitions,
            MessageName::Declared,
            discriminator
                .as_deref()
                .map(|path| (path, selected.as_str())),
            &mut schema_nodes,
        )?);
    }
    let schema = build_envelope(root, standard, messages, &definitions, &mut schema_nodes)?;
    Ok(compiled_config(schema, &definitions))
}

/// Discovery and compilation must agree about which layout owns the type.
/// A filename, group name or discriminator value is not a type declaration.
fn selected_layout<'a, 'input>(
    document: &'a roxmltree::Document<'input>,
    selected: &str,
) -> Option<roxmltree::Node<'a, 'input>> {
    let root = document.root_element();
    if root.tag_name().name() != "Config" || root.tag_name().namespace().is_some() {
        return None;
    }
    let mut layouts = root.children().filter(|n| n.has_tag_name("Message"));
    let layout = layouts.next()?;
    let mut types = layout.children().filter(|n| n.has_tag_name("MessageType"));
    let ty = types.next()?;
    // Comments and processing instructions can split one XML string value
    // across text nodes. Compare its bytes exactly, without trimming or copying.
    let text = ty
        .children()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .flat_map(str::bytes);
    (layouts.next().is_none()
        && types.next().is_none()
        && layout.tag_name().namespace().is_none()
        && ty.tag_name().namespace().is_none()
        && !selected.is_empty()
        && !ty.children().any(|n| n.is_element())
        && text.eq(selected.bytes()))
    .then_some(layout)
}
