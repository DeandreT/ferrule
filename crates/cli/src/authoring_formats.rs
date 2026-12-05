//! Thin authoring-time format helpers exposed through `cli` so `gui` does not
//! depend directly on individual format-adapter crates.

use std::path::Path;

use anyhow::Context as _;
use ir::SchemaNode;
use mapping::{ProtobufOptions, ProtobufSchemaFile, SwiftMtOutputOptions};

/// Returns whether `schema` matches the ANSI X12 EDI dialect.
pub fn schema_is_x12(schema: &SchemaNode) -> bool {
    matches!(format_edi::dialect_of(schema), Ok(format_edi::Dialect::X12))
}

/// Returns the human-readable description for an ANSI X12 segment identifier.
pub fn x12_segment_description(name: &str) -> Option<&'static str> {
    format_edi::x12::segment_description(name)
}

/// Returns `(message_number, refusal)` entries for SWIFT MT target headers that
/// the writer would reject.
pub fn swift_header_refusals(output: &SwiftMtOutputOptions) -> Vec<(usize, String)> {
    format_edi::swift::header_refusals(output)
        .into_iter()
        .map(|(message, refusal)| (message, refusal.to_string()))
        .collect()
}

/// Loaded Protocol Buffers schema graph and local imports ready for root
/// message selection and embedding in a mapping project.
#[derive(Debug, Clone)]
pub struct LoadedProtobufSchema {
    layout: format_protobuf::Layout,
    bundle: format_protobuf::SchemaBundle,
}

impl LoadedProtobufSchema {
    /// Loads `root_path` relative to `base`, confining imports beneath `base`.
    pub fn load_relative(base: &Path, root_path: &str) -> anyhow::Result<Self> {
        let bundle = format_protobuf::SchemaBundle::read_relative(base, root_path)
            .context("loading Protocol Buffers schema and local imports")?;
        let layout = bundle.layout().context("parsing Protocol Buffers schema")?;
        Ok(Self { layout, bundle })
    }

    /// Returns all selectable non-map-entry message full names in the schema.
    pub fn selectable_messages(&self) -> Vec<String> {
        self.layout
            .messages()
            .iter()
            .filter(|message| !message.is_map_entry())
            .map(|message| message.full_name().to_owned())
            .collect()
    }

    /// Projects the selected root message to an IR [`SchemaNode`].
    pub fn project_root(&self, root_message: &str) -> anyhow::Result<SchemaNode> {
        format_protobuf::to_ir_schema(&self.layout, root_message)
            .context("the selected Protocol Buffers root cannot be mapped")
    }

    /// Builds embedded [`ProtobufOptions`] for the selected `root_message`.
    pub fn to_options(&self, root_message: String) -> ProtobufOptions {
        ProtobufOptions {
            schema: self.bundle.root_source().to_owned(),
            root_message,
            schema_path: (!self.bundle.imports().is_empty())
                .then(|| self.bundle.root_path().to_owned()),
            imports: self
                .bundle
                .imports()
                .iter()
                .map(|file| ProtobufSchemaFile {
                    path: file.path().to_owned(),
                    source: file.source().to_owned(),
                })
                .collect(),
        }
    }
}

/// Parses embedded [`ProtobufOptions`] and projects its configured root message
/// to an IR [`SchemaNode`].
pub fn project_embedded_protobuf_schema(options: &ProtobufOptions) -> anyhow::Result<SchemaNode> {
    let layout = crate::protobuf_layout(options)
        .context("the existing Protocol Buffers schema cannot be read")?;
    format_protobuf::to_ir_schema(&layout, &options.root_message)
        .context("the existing Protocol Buffers root cannot be mapped")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x12_helpers_identify_schema_and_segment_descriptions() {
        let x12 = SchemaNode::group(
            "Interchange",
            vec![SchemaNode::group(
                "ISA",
                vec![SchemaNode::scalar("ISA01", ir::ScalarType::String)],
            )],
        );
        let plain = SchemaNode::group(
            "Order",
            vec![SchemaNode::scalar("Id", ir::ScalarType::String)],
        );
        assert!(schema_is_x12(&x12));
        assert!(!schema_is_x12(&plain));
        assert_eq!(x12_segment_description("N1"), Some("Party Identification"));
        assert_eq!(x12_segment_description("UNKNOWN"), None);
    }

    #[test]
    fn embedded_protobuf_schema_projects_root_message() {
        let options = ProtobufOptions {
            schema: r#"syntax = "proto3"; package demo; message Item { string code = 1; }"#.into(),
            root_message: "demo.Item".into(),
            schema_path: None,
            imports: Vec::new(),
        };
        let schema = project_embedded_protobuf_schema(&options).unwrap();
        assert_eq!(schema.name, "Item");
        assert!(schema.child("code").is_some());
    }
}
