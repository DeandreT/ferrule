//! Closed scalar-message profile emitted from host-lowered Protobuf descriptors.

use std::collections::BTreeSet;

use ir::{ScalarType, SchemaKind, SchemaNode};
use mapping::{FormatOptions, Project};

use crate::{composition::ClassPart, literal};

const MAX_PROTOBUF_FIELDS: usize = 256;
const MAX_PROTOBUF_FIELD_NUMBER: u32 = 536_870_911;

/// Wire scalar kind admitted by the static Protobuf byte profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtobufFieldKind {
    Text,
    Int64,
    Bool,
}

impl ProtobufFieldKind {
    fn csharp_variant(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Int64 => "Int64",
            Self::Bool => "Bool",
        }
    }

    fn ir_scalar(self) -> ScalarType {
        match self {
            Self::Text => ScalarType::String,
            Self::Int64 => ScalarType::Int,
            Self::Bool => ScalarType::Bool,
        }
    }
}

/// One flat scalar field descriptor in a static Protobuf message boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtobufFieldDescriptor {
    pub name: String,
    pub number: u32,
    pub kind: ProtobufFieldKind,
    pub required: bool,
}

/// Lowered flat scalar message descriptor for one static Protobuf endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtobufMessageDescriptor {
    pub fields: Vec<ProtobufFieldDescriptor>,
}

fn render_descriptor(
    schema: &SchemaNode,
    options: &FormatOptions,
    describe: &mut impl FnMut(&SchemaNode, &FormatOptions) -> Result<ProtobufMessageDescriptor, String>,
) -> Result<String, String> {
    let pb = options
        .protobuf
        .as_ref()
        .ok_or("missing saved protobuf boundary")?;
    if options
        != &(FormatOptions {
            protobuf: Some(pb.clone()),
            ..Default::default()
        })
    {
        return Err("mixed protobuf boundary settings".into());
    }
    let descriptor = describe(schema, options)?;
    if descriptor.fields.len() > MAX_PROTOBUF_FIELDS {
        return Err("protobuf field limit".into());
    }
    let SchemaKind::Group { children, .. } = &schema.kind else {
        return Err("saved protobuf root does not describe mapping schema".into());
    };
    if schema.repeating || children.len() != descriptor.fields.len() {
        return Err("saved protobuf root does not describe mapping schema".into());
    }
    let mut seen_numbers = BTreeSet::new();
    let mut seen_names = BTreeSet::new();
    let mut fields = Vec::with_capacity(descriptor.fields.len());
    for (field, child) in descriptor.fields.iter().zip(children) {
        if field.name.is_empty()
            || !seen_names.insert(field.name.as_str())
            || field.number == 0
            || field.number > MAX_PROTOBUF_FIELD_NUMBER
            || (19_000..=19_999).contains(&field.number)
            || !seen_numbers.insert(field.number)
        {
            return Err("invalid protobuf field descriptor".into());
        }
        if child.repeating
            || child.name != field.name
            || child.kind
                != (SchemaKind::Scalar {
                    ty: field.kind.ir_scalar(),
                })
        {
            return Err("saved protobuf root does not describe mapping schema".into());
        }
        fields.push(format!(
            "new({}, {}, PbKind.{}, {})",
            literal::string(&field.name),
            field.number,
            field.kind.csharp_variant(),
            field.required
        ));
    }
    Ok(format!("[{}]", fields.join(", ")))
}

/// Emits bounded protobuf byte entry points for static primary and named scalar messages.
///
/// The host supplies `describe_endpoint` to lower each saved endpoint's embedded Protobuf
/// schema into a [`ProtobufMessageDescriptor`]. No descriptor, filename, or root message
/// is supplied at execution time.
pub fn emit_with_protobuf_bytes(
    project: &Project,
    mut describe_endpoint: impl FnMut(
        &SchemaNode,
        &FormatOptions,
    ) -> Result<ProtobufMessageDescriptor, String>,
) -> Result<codegen::ArtifactSet, String> {
    if project.extra_sources.len() > 63
        || project.extra_targets.len() > 63
        || project.root.output_path().is_some()
        || project
            .extra_sources
            .iter()
            .any(|s| s.dynamic_path.is_some())
        || project
            .extra_targets
            .iter()
            .any(|t| t.root.output_path().is_some())
    {
        return Err("protobuf requires a bounded static endpoint set".into());
    }
    let sources: Vec<(&SchemaNode, &FormatOptions)> =
        std::iter::once((&project.source, &project.source_options))
            .chain(
                project
                    .extra_sources
                    .iter()
                    .map(|s| (&s.schema, &s.options)),
            )
            .collect();
    let targets: Vec<(&SchemaNode, &FormatOptions)> =
        std::iter::once((&project.target, &project.target_options))
            .chain(
                project
                    .extra_targets
                    .iter()
                    .map(|t| (&t.schema, &t.options)),
            )
            .collect();
    let mut render_all = |pairs: Vec<(&SchemaNode, &FormatOptions)>| {
        pairs
            .into_iter()
            .map(|(schema, options)| render_descriptor(schema, options, &mut describe_endpoint))
            .collect::<Result<Vec<_>, _>>()
            .map(|entries| entries.join(",\n"))
    };
    let mut members = format!(
        "private static readonly PbField[][] PbInputs = [{}];\nprivate static readonly PbField[][] PbOutputs = [{}];\nprivate static readonly string[] PbNames = [{}];\n",
        render_all(sources)?,
        render_all(targets)?,
        project
            .extra_sources
            .iter()
            .map(|s| literal::string(&s.name))
            .collect::<Vec<_>>()
            .join(",")
    );
    members.push_str(include_str!("protobuf_bytes.cs.inc"));
    let program = codegen::lower(project).map_err(|e| e.to_string())?;
    let mut library = crate::library(&program).map_err(|e| e.to_string())?;
    library.add_companion("GeneratedMapping.Protobuf.cs", ClassPart::members(members));
    library.into_artifacts().map_err(|e| e.to_string())
}
