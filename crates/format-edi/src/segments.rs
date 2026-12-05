//! The dialect-agnostic core shared by X12 and EDIFACT: a tokenized
//! [`Segment`] carries elements that are lists of components, and the
//! schema-guided recursive descent maps them onto the [`SchemaNode`] tree.
//!
//! Schema conventions:
//! - A group named like a segment ID (2-30 uppercase alphanumeric chars,
//!   starting with a letter -- `ISA`, `BEG`, `UNB`, `LIN`) whose children
//!   are scalars and/or groups-of-scalars is a **segment** matcher. Scalar
//!   children map positionally to elements 1..N; a group child is a
//!   **composite** element whose scalar children map positionally to its
//!   components. Extra elements/components in the file are ignored;
//!   missing/empty ones read as `Null`. Declaring a composite element as a
//!   plain scalar reads its raw text (components joined by the component
//!   separator).
//! - Any other group is a **loop/container**: it matches when one of its
//!   leading segment descendants matches the cursor. Leading children marked
//!   `repeating: true` may be absent, so a later required child can also start
//!   the container. `repeating: true` means 0..N occurrences (also the v1
//!   spelling for optional).
//!   Because segments are recognized by their ID-shaped names, container
//!   names must NOT look like segment IDs -- use descriptive names
//!   (`Item`, `Party`, `Loop2000A`).
//! - The schema root is always a container, whatever its name.
//! - Matching is strict and in order by default: every segment in the file
//!   must be consumed by the schema, and a missing non-repeating node is an
//!   error. This doubles as structural validation of the file. In lenient
//!   mode (see [`read_segments`]) unmentioned segments are skipped instead,
//!   so a schema only needs to declare what it binds.

use ir::{Instance, ScalarType, SchemaKind, SchemaNode, Value};

use crate::EdiFormatError;

mod read;
mod value;

pub use read::BorrowedX12Segment;
pub(crate) use read::{
    read_borrowed_x12_segments, read_edifact_segments, read_segments,
    read_segments_with_subcomponent_escape, read_x12_segments,
};

use value::{escape, escape_owned, validate_unescaped, write_component};
pub(crate) use value::{scalar_or_fixed, validate_scalar_or_fixed};

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub id: String,
    /// One entry per element; each element is one or more repeats (X12
    /// 5010's repetition separator -- exactly one repeat when the dialect
    /// or file has no repetition); each repeat is one or more components.
    pub elements: Vec<Vec<Vec<String>>>,
}

/// Structural spelling used around and inside serialized segments.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriteStyle {
    /// `ID+element`-style syntax used by X12 and EDIFACT.
    Delimited {
        line_ending: mapping::X12SegmentLineEnding,
        maximum_bytes: Option<usize>,
    },
    /// EDIFACT selects repetition from each UNB syntax version, retaining an
    /// explicit default for completed or standalone version-4 output.
    Edifact { default_v4: bool },
    /// `ID=element`-style syntax used by TRADACOMS.
    Assigned,
    /// HL7 v2 header and escape spelling, including one subcomponent level.
    Hl7 { subcomponent: char },
}

/// Separators used when serializing; `release` (EDIFACT's `?`) escapes the
/// other separators inside component text, and `repetition` (X12 5010's
/// `^`) joins the occurrences of a `repeating` element.
#[derive(Clone, Copy)]
pub(crate) struct WriteOptions {
    pub element: char,
    pub component: char,
    pub terminator: char,
    pub release: Option<char>,
    pub repetition: Option<char>,
    pub style: WriteStyle,
    /// Five ASCII digits used only when ISA12 is absent from the instance.
    pub interchange_version: Option<[u8; 5]>,
}

pub(crate) fn schema_segment_id(name: &str) -> Option<&str> {
    let candidate = name.strip_prefix("MF_").unwrap_or(name);
    let candidate = candidate
        .rsplit_once('_')
        .filter(|(_, suffix)| {
            !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
        })
        .map_or(candidate, |(base, _)| base);
    if is_edifact_segment_group(candidate) {
        return None;
    }
    (2..=30).contains(&candidate.len()).then_some(())?;
    candidate
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_uppercase())
        .then_some(())?;
    candidate
        .chars()
        .all(|character| character.is_ascii_uppercase() || character.is_ascii_digit())
        .then_some(candidate)
}

fn is_edifact_segment_group(name: &str) -> bool {
    name.strip_prefix("SG").is_some_and(|suffix| {
        !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit())
    })
}

#[cfg(test)]
mod edifact_group_classification_regressions {
    use super::*;
    #[test]
    fn edifact_sgn_containers_keep_literal_wire_and_all_occurrences() {
        fn fields(id: &str, count: usize) -> SchemaNode {
            SchemaNode::group(
                id,
                (1..=count)
                    .map(|at| SchemaNode::scalar(format!("E{at:02}"), ScalarType::String))
                    .collect(),
            )
        }
        fn value(text: &str) -> Instance {
            Instance::Scalar(Value::String(text.into()))
        }
        let wire = "UNB+UNOC:3+ALPHA+BETA+300615:0945+7'\nNAD+one'\nNAD+two'\nUNZ+1+7'\n";
        for name in ["SG1", "MF_SG1_2", "SG10"] {
            let mut unb = fields("UNB", 5);
            if let SchemaKind::Group { children, .. } = &mut unb.kind {
                children[0] = fields("E01", 2);
                children[3] = fields("E04", 2);
            }
            let schema = SchemaNode::group(
                "Envelope",
                vec![
                    unb,
                    SchemaNode::group(name, vec![fields("NAD", 1)]).repeating(),
                    fields("UNZ", 2),
                ],
            );
            let expected = Instance::Group(
                vec![
                    (
                        "UNB".into(),
                        Instance::Group(
                            vec![
                                (
                                    "E01".into(),
                                    Instance::Group(
                                        vec![
                                            ("E01".into(), value("UNOC")),
                                            ("E02".into(), value("3")),
                                        ]
                                        .into(),
                                    ),
                                ),
                                ("E02".into(), value("ALPHA")),
                                ("E03".into(), value("BETA")),
                                (
                                    "E04".into(),
                                    Instance::Group(
                                        vec![
                                            ("E01".into(), value("300615")),
                                            ("E02".into(), value("0945")),
                                        ]
                                        .into(),
                                    ),
                                ),
                                ("E05".into(), value("7")),
                            ]
                            .into(),
                        ),
                    ),
                    (
                        name.into(),
                        Instance::Repeated(
                            ["one", "two"]
                                .into_iter()
                                .map(|text| {
                                    Instance::Group(
                                        vec![(
                                            "NAD".into(),
                                            Instance::Group(
                                                vec![("E01".into(), value(text))].into(),
                                            ),
                                        )]
                                        .into(),
                                    )
                                })
                                .collect(),
                        ),
                    ),
                    (
                        "UNZ".into(),
                        Instance::Group(
                            vec![("E01".into(), value("1")), ("E02".into(), value("7"))].into(),
                        ),
                    ),
                ]
                .into(),
            );
            assert_eq!(
                crate::edifact::from_str(wire, &schema, false).unwrap(),
                expected
            );
            assert_eq!(crate::edifact::to_string(&schema, &expected).unwrap(), wire);
        }
    }
}

#[derive(Clone, Copy)]
enum Shape<'a> {
    Segment(&'a [SchemaNode]),
    Container(&'a [SchemaNode]),
}

fn shape_of(node: &SchemaNode, is_root: bool) -> Result<Shape<'_>, EdiFormatError> {
    let SchemaKind::Group { children, .. } = &node.kind else {
        return Err(EdiFormatError::UnsupportedSchema(node.name.clone()));
    };
    let segment_id = (!is_root).then(|| schema_segment_id(&node.name)).flatten();
    // Configured message bodies can have an all-uppercase type name such as
    // `INVOICE`, while holding only segment groups. Supported interchange
    // segment IDs are at most three characters; longer ID-shaped names with
    // only group children are therefore containers. Long flat names remain
    // valid for IDoc record schemas, which share this shape validator.
    if segment_id.is_some_and(|id| id.len() > 3)
        && children
            .iter()
            .all(|child| matches!(child.kind, SchemaKind::Group { .. }))
    {
        return Ok(Shape::Container(children));
    }
    if segment_id.is_some() {
        let valid_segment = children.iter().all(is_scalar_tree);
        if valid_segment {
            return Ok(Shape::Segment(children));
        }
        return Err(EdiFormatError::UnsupportedSchema(node.name.clone()));
    }
    if children
        .iter()
        .all(|c| matches!(c.kind, SchemaKind::Group { .. }))
    {
        Ok(Shape::Container(children))
    } else {
        Err(EdiFormatError::UnsupportedSchema(node.name.clone()))
    }
}

fn is_scalar_tree(node: &SchemaNode) -> bool {
    match &node.kind {
        SchemaKind::Scalar { .. } => true,
        SchemaKind::ScalarUnion { .. } => false,
        SchemaKind::Group { children, .. } => children.iter().all(is_scalar_tree),
    }
}

/// Called only after the document boundary has bounded depth and node count.
pub(crate) fn validate_document_schema(
    schema: &SchemaNode,
    hl7: bool,
) -> Result<(), EdiFormatError> {
    fn element(node: &SchemaNode, depth: usize, hl7: bool) -> Result<(), EdiFormatError> {
        if depth > 0 && node.repeating || depth > usize::from(hl7) + 1 {
            return Err(EdiFormatError::UnsupportedSchema(node.name.clone()));
        }
        if let SchemaKind::Group { children, .. } = &node.kind {
            for child in children {
                element(child, depth + 1, hl7)?;
            }
        }
        Ok(())
    }
    let mut pending = vec![(schema, true)];
    while let Some((node, root)) = pending.pop() {
        match shape_of(node, root)? {
            Shape::Segment(children) => {
                for child in children {
                    element(child, 0, hl7)?;
                }
            }
            Shape::Container(children) => {
                if children.is_empty() {
                    return Err(EdiFormatError::UnsupportedSchema(node.name.clone()));
                }
                pending.extend(children.iter().map(|child| (child, false)));
            }
        }
    }
    Ok(())
}

/// Segment schemas that can begin `node`. A repeating leading child is also
/// the IR spelling for an optional child, so every following sibling remains
/// a possible start until the first required child is reached.
fn leading_triggers(node: &SchemaNode) -> Result<Vec<&SchemaNode>, EdiFormatError> {
    let mut triggers = Vec::new();
    collect_leading_triggers(node, false, &mut triggers)?;
    if triggers.is_empty() {
        return Err(EdiFormatError::UnsupportedSchema(node.name.clone()));
    }
    Ok(triggers)
}

fn collect_leading_triggers<'a>(
    node: &'a SchemaNode,
    is_root: bool,
    triggers: &mut Vec<&'a SchemaNode>,
) -> Result<(), EdiFormatError> {
    match shape_of(node, is_root)? {
        Shape::Segment(_) => triggers.push(node),
        Shape::Container(children) => {
            if children.is_empty() {
                return Err(EdiFormatError::UnsupportedSchema(node.name.clone()));
            }
            for child in children {
                collect_leading_triggers(child, false, triggers)?;
                if !child.repeating {
                    break;
                }
            }
        }
    }
    Ok(())
}

/// The first segment ID a whole schema expects (the root is always a
/// container, whatever its name) -- used for dialect detection.
pub(crate) fn root_trigger(schema: &SchemaNode) -> Result<&str, EdiFormatError> {
    match shape_of(schema, true)? {
        Shape::Container(children) => {
            let mut triggers = Vec::new();
            for child in children {
                collect_leading_triggers(child, false, &mut triggers)?;
                if !child.repeating {
                    break;
                }
            }
            let trigger = triggers
                .first()
                .ok_or_else(|| EdiFormatError::UnsupportedSchema(schema.name.clone()))?;
            schema_segment_id(&trigger.name)
                .ok_or_else(|| EdiFormatError::UnsupportedSchema(trigger.name.clone()))
        }
        Shape::Segment(_) => Err(EdiFormatError::UnsupportedSchema(schema.name.clone())),
    }
}

pub(crate) fn initial_segment_ids(schema: &SchemaNode) -> Result<Vec<&str>, EdiFormatError> {
    let mut triggers = Vec::new();
    collect_leading_triggers(schema, true, &mut triggers)?;
    triggers
        .into_iter()
        .map(|node| {
            schema_segment_id(&node.name)
                .ok_or_else(|| EdiFormatError::UnsupportedSchema(node.name.clone()))
        })
        .collect()
}

/// Whether `segment` satisfies a segment schema: the IDs must agree and
/// every `fixed` element/component constraint must hold. Fixed values are
/// what disambiguate qualifier-driven loops (e.g. `HL` with `HL03` fixed
/// to `20` vs `22`, or repeated `NM1`s told apart by `NM101`).
fn segment_matches(trigger: &SchemaNode, segment: &Segment) -> bool {
    if schema_segment_id(&trigger.name) != Some(segment.id.as_str()) {
        return false;
    }
    let SchemaKind::Group { children, .. } = &trigger.kind else {
        return false;
    };
    children.iter().enumerate().all(|(i, child)| {
        // Constraints are checked against the first repeat.
        let components = segment.elements.get(i).and_then(|repeats| repeats.first());
        match &child.kind {
            SchemaKind::Scalar { .. } => fixed_holds(child, components.and_then(|c| c.first())),
            SchemaKind::ScalarUnion { .. } => false,
            SchemaKind::Group {
                children: component_schemas,
                ..
            } => component_schemas
                .iter()
                .enumerate()
                .all(|(j, comp)| fixed_holds(comp, components.and_then(|c| c.get(j)))),
        }
    })
}

fn fixed_holds(schema: &SchemaNode, raw: Option<&String>) -> bool {
    schema
        .fixed
        .as_ref()
        .is_none_or(|fixed| raw.is_some_and(|raw| raw == fixed))
}

/// Human-readable description of a trigger for error messages, e.g.
/// `HL(03=22)`.
fn describe_trigger(trigger: &SchemaNode) -> String {
    let SchemaKind::Group { children, .. } = &trigger.kind else {
        return trigger.name.clone();
    };
    let constraints: Vec<String> = children
        .iter()
        .flat_map(|child| match &child.kind {
            SchemaKind::Scalar { .. } => child
                .fixed
                .as_ref()
                .map(|f| format!("{}={f}", child.name))
                .into_iter()
                .collect::<Vec<_>>(),
            SchemaKind::ScalarUnion { .. } => Vec::new(),
            SchemaKind::Group {
                children: component_schemas,
                ..
            } => component_schemas
                .iter()
                .filter_map(|comp| {
                    comp.fixed
                        .as_ref()
                        .map(|f| format!("{}.{}={f}", child.name, comp.name))
                })
                .collect(),
        })
        .collect();
    if constraints.is_empty() {
        trigger.name.clone()
    } else {
        format!("{}({})", trigger.name, constraints.join(","))
    }
}

/// Serializes an [`Instance`] shaped by `schema`, one segment per line.
/// Trailing empty elements/components are trimmed, except for `ISA` whose
/// 16 elements are positional by definition.
pub(crate) fn write_segments(
    schema: &SchemaNode,
    instance: &Instance,
    opts: &WriteOptions,
) -> Result<String, EdiFormatError> {
    write_segments_with_encoding(schema, instance, opts, None)
}

/// A dialect boundary can encode positional fields immediately before writing
/// a segment, without changing the common scalar or escaping conventions.
pub(crate) type SegmentEncoding =
    fn(&str, &mut [String], &WriteOptions) -> Result<(), EdiFormatError>;

pub(crate) fn write_segments_with_encoding(
    schema: &SchemaNode,
    instance: &Instance,
    opts: &WriteOptions,
    encoding: Option<SegmentEncoding>,
) -> Result<String, EdiFormatError> {
    crate::refuse_json_tuple(schema)?;
    validate_instance_shape(schema, instance)?;
    write_segments_with_encoding_validated(schema, instance, opts, encoding)
}

pub(crate) fn write_segments_with_encoding_validated(
    schema: &SchemaNode,
    instance: &Instance,
    opts: &WriteOptions,
    encoding: Option<SegmentEncoding>,
) -> Result<String, EdiFormatError> {
    let mut out = String::new();
    let mut options = *opts;
    write_segments_with_sink_validated(
        schema,
        instance,
        &mut options,
        &mut |segment_id, elements, opts| {
            if let Some(encode) = encoding {
                encode(segment_id, elements, opts)?;
            }
            serialize_segment(segment_id, elements, opts, &mut out)
        },
    )?;
    Ok(out)
}

pub(crate) fn write_segments_with_sink_validated(
    schema: &SchemaNode,
    instance: &Instance,
    opts: &mut WriteOptions,
    on_segment: &mut impl FnMut(&str, &mut Vec<String>, &WriteOptions) -> Result<(), EdiFormatError>,
) -> Result<(), EdiFormatError> {
    let mut cache = WritePlanCache::default();
    let mut elements_scratch = Vec::with_capacity(16);
    write_node(
        schema,
        instance,
        opts,
        true,
        &mut cache,
        &mut elements_scratch,
        on_segment,
    )
}

#[derive(Clone, Copy)]
enum WriteShape<'a> {
    Segment {
        id: &'a str,
        elements: &'a [SchemaNode],
    },
    Container(&'a [SchemaNode]),
}

#[derive(Default)]
struct WritePlanCache<'a> {
    shapes: std::collections::HashMap<(*const SchemaNode, bool), WriteShape<'a>>,
}

impl<'a> WritePlanCache<'a> {
    fn shape(
        &mut self,
        node: &'a SchemaNode,
        is_root: bool,
    ) -> Result<WriteShape<'a>, EdiFormatError> {
        let key = (std::ptr::from_ref(node), is_root);
        if let Some(&shape) = self.shapes.get(&key) {
            return Ok(shape);
        }
        let shape = match shape_of(node, is_root)? {
            Shape::Segment(elements) => {
                let id = schema_segment_id(&node.name)
                    .ok_or_else(|| EdiFormatError::UnsupportedSchema(node.name.clone()))?;
                WriteShape::Segment { id, elements }
            }
            Shape::Container(children) => WriteShape::Container(children),
        };
        self.shapes.insert(key, shape);
        Ok(shape)
    }
}

fn find_field_ordered<'a>(
    fields: &'a [(String, Instance)],
    cursor: &mut usize,
    visited: &mut usize,
    name: &str,
) -> Option<&'a Instance> {
    if *visited == fields.len() {
        return None;
    }
    if let Some((field_name, value)) = fields.get(*cursor)
        && field_name == name
    {
        *cursor += 1;
        *visited += 1;
        return Some(value);
    }
    if let Some((_, value)) = fields.iter().find(|(field_name, _)| field_name == name) {
        *visited += 1;
        return Some(value);
    }
    None
}

/// Serializes already-tokenized segments with the same escaping rules as the
/// schema-guided writer. This is used after bounded envelope completion has
/// inserted or filled control segments.
pub(crate) fn serialize_segments(
    segments: &[Segment],
    opts: &WriteOptions,
) -> Result<String, EdiFormatError> {
    serialize_segments_with_encoding(segments, opts, None)
}

pub(crate) fn serialize_segments_with_encoding(
    segments: &[Segment],
    opts: &WriteOptions,
    encoding: Option<SegmentEncoding>,
) -> Result<String, EdiFormatError> {
    let mut out = String::with_capacity(segments.len().saturating_mul(32));
    let mut options = *opts;
    let opts = &mut options;
    let simple_escape = opts.release.is_none() && !matches!(opts.style, WriteStyle::Hl7 { .. });
    let mut serialized: Vec<String> = Vec::with_capacity(16);
    for segment in segments {
        if let WriteStyle::Edifact { default_v4 } = opts.style
            && segment.id == "UNB"
        {
            let version = segment
                .elements
                .first()
                .and_then(|repeats| repeats.first())
                .and_then(|parts| parts.get(1));
            opts.repetition = edifact_v4(version.map(String::as_str))
                .unwrap_or(default_v4)
                .then_some('*');
        }
        serialized.clear();
        for (index, element) in segment.elements.iter().enumerate() {
            if matches!(opts.style, WriteStyle::Hl7 { .. })
                && matches!(segment.id.as_str(), "FHS" | "BHS" | "MSH")
                && index < 2
            {
                serialized.push(
                    element
                        .first()
                        .and_then(|parts| parts.first())
                        .cloned()
                        .unwrap_or_default(),
                );
                continue;
            }
            let allowed_reserved = match (segment.id.as_str(), index) {
                ("ISA", 10) => opts.repetition,
                ("ISA", 15) => Some(opts.component),
                _ => None,
            };
            if element.len() > 1 && opts.repetition.is_none() {
                return Err(EdiFormatError::UnsupportedSchema(format!(
                    "segment `{}` contains repeated elements, but this dialect has no repetition separator",
                    segment.id
                )));
            }
            if simple_escape && element.len() == 1 && element[0].len() == 1 {
                let text = &element[0][0];
                validate_unescaped(text, &segment.id, opts, allowed_reserved)?;
                serialized.push(text.clone());
                continue;
            }
            let mut joined = String::new();
            for (repeat_index, components) in element.iter().enumerate() {
                if repeat_index > 0 {
                    joined.push(opts.repetition.unwrap_or_default());
                }
                for (comp_index, component) in components.iter().enumerate() {
                    if comp_index > 0 {
                        joined.push(opts.component);
                    }
                    if simple_escape {
                        validate_unescaped(component, &segment.id, opts, allowed_reserved)?;
                        joined.push_str(component);
                    } else {
                        joined.push_str(&escape(component, &segment.id, opts, allowed_reserved)?);
                    }
                }
            }
            serialized.push(joined);
        }
        if let Some(encode) = encoding {
            encode(&segment.id, &mut serialized, opts)?;
        }
        serialize_segment(&segment.id, &serialized, opts, &mut out)?;
    }
    Ok(out)
}

pub(crate) fn validate_instance_shape(
    schema: &SchemaNode,
    instance: &Instance,
) -> Result<(), EdiFormatError> {
    if schema.repeating {
        let Instance::Repeated(items) = instance else {
            return Err(instance_shape_error(schema, "repeating values", instance));
        };
        for item in items {
            validate_single_instance(schema, item)?;
        }
        return Ok(());
    }
    if matches!(instance, Instance::Repeated(_)) {
        return Err(instance_shape_error(schema, "one value", instance));
    }
    validate_single_instance(schema, instance)
}

fn validate_single_instance(
    schema: &SchemaNode,
    instance: &Instance,
) -> Result<(), EdiFormatError> {
    match &schema.kind {
        SchemaKind::Scalar { .. } => {
            let Instance::Scalar(value) = instance else {
                return Err(instance_shape_error(schema, "a scalar", instance));
            };
            validate_scalar_or_fixed(schema, Some(value))
        }
        SchemaKind::ScalarUnion { .. } => Err(EdiFormatError::UnsupportedSchema(format!(
            "EDI node `{}` cannot preserve a heterogeneous scalar union",
            schema.name
        ))),
        SchemaKind::Group { children, .. } => {
            let Instance::Group(fields) = instance else {
                return Err(instance_shape_error(schema, "a group", instance));
            };
            validate_group_fields(schema, children, fields)?;
            let mut cursor = 0usize;
            let mut visited = 0usize;
            for child in children {
                if visited == fields.len() {
                    break;
                }
                if let Some(value) =
                    find_field_ordered(fields, &mut cursor, &mut visited, &child.name)
                {
                    validate_instance_shape(child, value)?;
                }
            }
            Ok(())
        }
    }
}

fn validate_group_fields(
    schema: &SchemaNode,
    children: &[SchemaNode],
    fields: &[(String, Instance)],
) -> Result<(), EdiFormatError> {
    // Fast path: fields are in strictly increasing schema child order (always true
    // for private_view and parsed instances), which proves both declaration and
    // uniqueness in a single linear pass over `children`.
    let mut child_cursor = 0usize;
    let mut ordered_end = 0usize;
    for (index, (name, _)) in fields.iter().enumerate() {
        let mut found = None;
        for (offset, child) in children[child_cursor..].iter().enumerate() {
            if child.name == *name {
                found = Some(child_cursor + offset);
                break;
            }
        }
        if let Some(pos) = found {
            child_cursor = pos + 1;
            ordered_end = index + 1;
        } else {
            break;
        }
    }
    if ordered_end == fields.len() {
        return Ok(());
    }
    for (index, (name, _)) in fields.iter().enumerate().skip(ordered_end) {
        if !children.iter().any(|child| child.name == *name) {
            return Err(EdiFormatError::UnexpectedField {
                group: schema.name.clone(),
                field: name.clone(),
            });
        }
        if fields[..index].iter().any(|(previous, _)| previous == name) {
            return Err(EdiFormatError::DuplicateField {
                group: schema.name.clone(),
                field: name.clone(),
            });
        }
    }
    Ok(())
}

fn instance_shape_error(
    schema: &SchemaNode,
    expected: &'static str,
    instance: &Instance,
) -> EdiFormatError {
    let got = match instance {
        Instance::Scalar(_) => "a scalar",
        Instance::Group(_) => "a group",
        Instance::Repeated(_) => "repeating values",
        Instance::MappedSequence(_) => "a mapped sequence",
        Instance::DocumentSet(_) => "a document set",
    };
    EdiFormatError::InstanceShape {
        name: schema.name.clone(),
        expected,
        got,
    }
}

fn write_node<'s>(
    node: &'s SchemaNode,
    instance: &Instance,
    opts: &mut WriteOptions,
    is_root: bool,
    cache: &mut WritePlanCache<'s>,
    elements_scratch: &mut Vec<String>,
    on_segment: &mut impl FnMut(&str, &mut Vec<String>, &WriteOptions) -> Result<(), EdiFormatError>,
) -> Result<(), EdiFormatError> {
    if let Instance::Repeated(items) = instance {
        for item in items {
            write_node(
                node,
                item,
                opts,
                is_root,
                cache,
                elements_scratch,
                on_segment,
            )?;
        }
        return Ok(());
    }
    match cache.shape(node, is_root)? {
        WriteShape::Segment {
            id: segment_id,
            elements: element_schemas,
        } => {
            if let WriteStyle::Edifact { default_v4 } = opts.style
                && segment_id == "UNB"
            {
                let version = element_schemas
                    .first()
                    .and_then(|syntax| {
                        let SchemaKind::Group { children, .. } = &syntax.kind else {
                            return None;
                        };
                        children.get(1).map(|version| (syntax, version))
                    })
                    .map(|(syntax, version)| {
                        scalar_or_fixed(
                            version,
                            instance
                                .field(&syntax.name)
                                .and_then(|value| value.field(&version.name))
                                .and_then(Instance::as_scalar),
                        )
                    })
                    .transpose()?;
                opts.repetition = edifact_v4(version.as_deref())
                    .unwrap_or(default_v4)
                    .then_some('*');
            }
            if matches!(opts.style, WriteStyle::Hl7 { .. })
                && matches!(segment_id, "FHS" | "BHS" | "MSH")
                && element_schemas.len() < 2
            {
                return Err(EdiFormatError::UnsupportedSchema(format!(
                    "HL7 header `{segment_id}` must declare its separator and encoding fields"
                )));
            }
            elements_scratch.clear();
            let fields_slice = match instance {
                Instance::Group(fields) => fields.as_slice(),
                _ => &[],
            };
            let mut cursor = 0usize;
            let mut visited = 0usize;
            for (index, element) in element_schemas.iter().enumerate() {
                let field_value =
                    find_field_ordered(fields_slice, &mut cursor, &mut visited, &element.name);
                validate_isa_separator(segment_id, index, element, field_value, opts)?;
                let allowed_reserved = match (segment_id, index) {
                    ("ISA", 10) => opts.repetition,
                    ("ISA", 15) => Some(opts.component),
                    _ => None,
                };
                let mut sep_buf = [0u8; 4];
                let separator_default: Option<&str> = match (segment_id, index) {
                    ("ISA", 10) => opts.repetition.map(|v| &*v.encode_utf8(&mut sep_buf)),
                    ("ISA", 11) => opts
                        .interchange_version
                        .as_ref()
                        .and_then(|v| std::str::from_utf8(v).ok()),
                    ("ISA", 15) => Some(opts.component.encode_utf8(&mut sep_buf)),
                    _ => None,
                };
                let value = if matches!(opts.style, WriteStyle::Hl7 { .. })
                    && matches!(segment_id, "FHS" | "BHS" | "MSH")
                    && index < 2
                {
                    write_hl7_header_element(element, instance, index, opts)?
                } else {
                    write_element(
                        element,
                        field_value,
                        opts,
                        allowed_reserved,
                        separator_default,
                    )?
                };
                elements_scratch.push(value);
            }
            if segment_id != "ISA" {
                while elements_scratch.last().is_some_and(String::is_empty) {
                    elements_scratch.pop();
                }
            }
            on_segment(segment_id, elements_scratch, opts)?;
        }
        WriteShape::Container(children) => {
            if let Instance::Group(fields) = instance {
                let mut cursor = 0usize;
                let mut visited = 0usize;
                for child in children {
                    if visited == fields.len() {
                        break;
                    }
                    if let Some(field) =
                        find_field_ordered(fields, &mut cursor, &mut visited, &child.name)
                    {
                        write_node(
                            child,
                            field,
                            opts,
                            false,
                            cache,
                            elements_scratch,
                            on_segment,
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn serialize_segment(
    segment_id: &str,
    elements: &[String],
    opts: &WriteOptions,
    out: &mut String,
) -> Result<(), EdiFormatError> {
    // Check the complete selected segment before expanding the output buffer.
    // Other dialects and legacy entrypoints retain their existing limits/order.
    if let WriteStyle::Delimited {
        line_ending,
        maximum_bytes: Some(maximum),
    } = opts.style
    {
        let suffix = if crate::x12::is_line_break_terminator(opts.terminator) {
            0
        } else {
            line_ending.as_str().len()
        };
        let bytes = elements
            .iter()
            .fold(
                out.len()
                    .checked_add(segment_id.len())
                    .and_then(|n| n.checked_add(opts.terminator.len_utf8()))
                    .and_then(|n| n.checked_add(suffix)),
                |total, element| {
                    total
                        .and_then(|n| n.checked_add(opts.element.len_utf8()))
                        .and_then(|n| n.checked_add(element.len()))
                },
            )
            .ok_or(EdiFormatError::X12OutputLimit {
                bytes: usize::MAX,
                maximum,
            })?;
        if bytes > maximum {
            return Err(EdiFormatError::X12OutputLimit { bytes, maximum });
        }
    }
    out.push_str(segment_id);
    match opts.style {
        WriteStyle::Delimited { .. } | WriteStyle::Edifact { .. } => {
            for element in elements {
                out.push(opts.element);
                out.push_str(element);
            }
        }
        WriteStyle::Assigned => {
            if let Some((first, rest)) = elements.split_first() {
                out.push('=');
                out.push_str(first);
                for element in rest {
                    out.push(opts.element);
                    out.push_str(element);
                }
            }
        }
        WriteStyle::Hl7 { .. } if matches!(segment_id, "FHS" | "BHS" | "MSH") => {
            if let Some(field_separator) = elements.first() {
                out.push_str(field_separator);
            }
            if let Some(encoding) = elements.get(1) {
                out.push_str(encoding);
            }
            for element in elements.iter().skip(2) {
                out.push(opts.element);
                out.push_str(element);
            }
        }
        WriteStyle::Hl7 { .. } => {
            for element in elements {
                out.push(opts.element);
                out.push_str(element);
            }
        }
    }
    out.push(opts.terminator);
    if !matches!(opts.style, WriteStyle::Hl7 { .. })
        && !crate::x12::is_line_break_terminator(opts.terminator)
    {
        match opts.style {
            WriteStyle::Delimited { line_ending, .. } => out.push_str(line_ending.as_str()),
            _ => out.push('\n'),
        }
    }
    Ok(())
}

pub(crate) fn edifact_v4(version: Option<&str>) -> Option<bool> {
    version
        .and_then(|version| version.parse::<u32>().ok())
        .map(|version| version >= 4)
}

fn write_hl7_header_element(
    schema: &SchemaNode,
    instance: &Instance,
    index: usize,
    opts: &WriteOptions,
) -> Result<String, EdiFormatError> {
    let expected = match (index, opts.style) {
        (0, WriteStyle::Hl7 { .. }) => opts.element.to_string(),
        (1, WriteStyle::Hl7 { subcomponent }) => format!(
            "{}{}{}{}",
            opts.component,
            opts.repetition.unwrap_or('~'),
            opts.release.unwrap_or('\\'),
            subcomponent
        ),
        _ => return Err(EdiFormatError::UnsupportedSchema(schema.name.clone())),
    };
    let value = scalar_or_fixed(
        schema,
        instance.field(&schema.name).and_then(Instance::as_scalar),
    )?;
    if !value.is_empty() && value != expected {
        return Err(EdiFormatError::InvalidEnvelopeElement {
            element: schema.name.clone(),
            value,
            reason: "value does not match the configured HL7 separators",
        });
    }
    Ok(expected)
}

fn validate_isa_separator(
    segment: &str,
    index: usize,
    schema: &SchemaNode,
    instance: Option<&Instance>,
    opts: &WriteOptions,
) -> Result<(), EdiFormatError> {
    if segment != "ISA" {
        return Ok(());
    }
    let text = scalar_or_fixed(schema, instance.and_then(Instance::as_scalar))?;
    let expected = match index {
        10 => {
            let mut chars = text.chars();
            let Some(found) = chars.next() else {
                return Ok(());
            };
            // Before ISA12 00402, ISA11 is an alphanumeric standards ID rather
            // than a repetition separator.
            if chars.next().is_some() || found.is_alphanumeric() {
                return Ok(());
            }
            opts.repetition
        }
        15 => Some(opts.component),
        _ => return Ok(()),
    };
    if let Some(expected) = expected
        && !text.is_empty()
        && text != expected.to_string()
    {
        return Err(EdiFormatError::EnvelopeSeparatorMismatch {
            element: schema.name.clone(),
            expected,
            found: text,
        });
    }
    Ok(())
}

fn write_element(
    schema: &SchemaNode,
    instance: Option<&Instance>,
    opts: &WriteOptions,
    allowed_reserved: Option<char>,
    separator_default: Option<&str>,
) -> Result<String, EdiFormatError> {
    if let Some(Instance::Repeated(items)) = instance {
        let Some(repetition) = opts.repetition else {
            return Err(EdiFormatError::UnsupportedSchema(format!(
                "element `{}` repeats, but this dialect has no repetition separator",
                schema.name
            )));
        };
        let repeats = items
            .iter()
            .map(|item| {
                write_one_repeat(
                    schema,
                    Some(item),
                    opts,
                    allowed_reserved,
                    separator_default,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(repeats.join(&repetition.to_string()));
    }
    write_one_repeat(schema, instance, opts, allowed_reserved, separator_default)
}

fn write_one_repeat(
    schema: &SchemaNode,
    instance: Option<&Instance>,
    opts: &WriteOptions,
    allowed_reserved: Option<char>,
    separator_default: Option<&str>,
) -> Result<String, EdiFormatError> {
    match &schema.kind {
        SchemaKind::Scalar { .. } => {
            let mut text = scalar_or_fixed(schema, instance.and_then(Instance::as_scalar))?;
            if text.is_empty()
                && let Some(default) = separator_default
            {
                text.push_str(default);
            }
            escape_owned(text, &schema.name, opts, allowed_reserved)
        }
        SchemaKind::ScalarUnion { .. } => Err(EdiFormatError::UnsupportedSchema(format!(
            "EDI node `{}` cannot preserve a heterogeneous scalar union",
            schema.name
        ))),
        SchemaKind::Group { children, .. } => {
            let mut components: Vec<String> = children
                .iter()
                .map(|child| {
                    write_component(child, instance.and_then(|i| i.field(&child.name)), opts)
                })
                .collect::<Result<_, _>>()?;
            while components.last().is_some_and(String::is_empty) {
                components.pop();
            }
            let mut sep_buf = [0u8; 4];
            let sep = opts.component.encode_utf8(&mut sep_buf);
            Ok(components.join(sep))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_edifact_segment_groups_are_containers() {
        let schema = SchemaNode::group(
            "EDIFACT",
            vec![SchemaNode::group(
                "SG2",
                vec![SchemaNode::group(
                    "NAD",
                    vec![SchemaNode::scalar("3035", ScalarType::String)],
                )],
            )],
        );

        assert_eq!(root_trigger(&schema).unwrap(), "NAD");
    }

    #[test]
    fn mfd_acknowledgement_prefix_is_not_part_of_the_segment_id() {
        let schema = SchemaNode::group(
            "X12",
            vec![SchemaNode::group(
                "ParserErrors",
                vec![SchemaNode::group(
                    "MF_AK9",
                    vec![SchemaNode::scalar("715", ScalarType::String)],
                )],
            )],
        );

        assert_eq!(root_trigger(&schema).unwrap(), "AK9");

        let occurrence = SchemaNode::group(
            "X12",
            vec![SchemaNode::group(
                "REF_8",
                vec![SchemaNode::scalar("128", ScalarType::String)],
            )],
        );
        assert_eq!(root_trigger(&occurrence).unwrap(), "REF");
    }

    #[test]
    fn composite_fixed_values_select_a_segment() {
        let trigger = SchemaNode::group(
            "MHD",
            vec![
                SchemaNode::scalar("Reference", ScalarType::Int),
                SchemaNode::group(
                    "Type",
                    vec![
                        SchemaNode::scalar_fixed("Code", ScalarType::String, "ORDER"),
                        SchemaNode::scalar_fixed("Version", ScalarType::Int, "1"),
                    ],
                ),
            ],
        );
        let segment = Segment {
            id: "MHD".into(),
            elements: vec![
                vec![vec!["1".into()]],
                vec![vec!["ORDER".into(), "1".into()]],
            ],
        };

        assert!(segment_matches(&trigger, &segment));
    }
}
