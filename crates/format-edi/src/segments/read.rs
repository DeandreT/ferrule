//! Schema-guided segment descent, including source lexical validation.
use std::borrow::Cow;
use std::collections::HashMap;

use super::*;
use crate::source_validation::SourceValidation;
use mapping::EdiValueConstraint;

/// A borrowed X12 wire segment whose element slices reference the original input text.
#[derive(Debug, Clone, Copy)]
pub struct BorrowedX12Segment<'a> {
    pub id: &'a str,
    pub elements: &'a [&'a str],
    pub component: char,
    pub repetition: Option<char>,
}

trait SegmentView {
    fn id(&self) -> &str;
    fn matches_trigger(&self, trigger: &SchemaNode) -> bool;
    fn read_element(
        &self,
        element_schema: &SchemaNode,
        element_index: usize,
        syntax: ReadSyntax,
        validation: &mut SourceValidation<'_>,
    ) -> Result<Instance, EdiFormatError>;
}

impl SegmentView for Segment {
    fn id(&self) -> &str {
        self.id.as_str()
    }

    fn matches_trigger(&self, trigger: &SchemaNode) -> bool {
        segment_matches(trigger, self)
    }

    fn read_element(
        &self,
        element_schema: &SchemaNode,
        element_index: usize,
        syntax: ReadSyntax,
        validation: &mut SourceValidation<'_>,
    ) -> Result<Instance, EdiFormatError> {
        static EMPTY_REPEATS: Vec<Vec<String>> = Vec::new();
        static EMPTY_COMPONENTS: Vec<String> = Vec::new();
        let repeats = self.elements.get(element_index).unwrap_or(&EMPTY_REPEATS);
        if element_schema.repeating {
            let mut items = Vec::with_capacity(repeats.len());
            for (index, components) in repeats.iter().enumerate() {
                let mark = validation.enter(&element_schema.name, Some(index + 1));
                let item = read_one_repeat(
                    element_schema,
                    components,
                    &self.id,
                    element_index,
                    syntax,
                    validation,
                );
                validation.leave(mark);
                items.push(item?);
            }
            Ok(Instance::Repeated(items))
        } else {
            let components = repeats.first().unwrap_or(&EMPTY_COMPONENTS);
            let mark = validation.enter(&element_schema.name, None);
            let item = read_one_repeat(
                element_schema,
                components,
                &self.id,
                element_index,
                syntax,
                validation,
            );
            validation.leave(mark);
            item
        }
    }
}

impl SegmentView for BorrowedX12Segment<'_> {
    fn id(&self) -> &str {
        self.id
    }

    fn matches_trigger(&self, trigger: &SchemaNode) -> bool {
        if schema_segment_id(&trigger.name) != Some(self.id) {
            return false;
        }
        let SchemaKind::Group { children, .. } = &trigger.kind else {
            return false;
        };
        let is_isa = self.id == "ISA";
        children.iter().enumerate().all(|(i, child)| {
            let raw_elem = self.elements.get(i).copied();
            let first_repeat = raw_elem.map(|elem| {
                if is_isa {
                    elem
                } else if let Some(rep) = self.repetition {
                    elem.split(rep).next().unwrap_or("")
                } else {
                    elem
                }
            });
            match &child.kind {
                SchemaKind::Scalar { .. } => {
                    let first_comp = first_repeat.map(|rep| {
                        if is_isa {
                            rep
                        } else {
                            rep.split(self.component).next().unwrap_or("")
                        }
                    });
                    child
                        .fixed
                        .as_deref()
                        .is_none_or(|fixed| first_comp == Some(fixed))
                }
                SchemaKind::ScalarUnion { .. } => false,
                SchemaKind::Group {
                    children: component_schemas,
                    ..
                } => component_schemas.iter().enumerate().all(|(j, comp)| {
                    let raw_comp = first_repeat.and_then(|rep| {
                        if is_isa {
                            (j == 0).then_some(rep)
                        } else {
                            rep.split(self.component).nth(j)
                        }
                    });
                    comp.fixed
                        .as_deref()
                        .is_none_or(|fixed| raw_comp == Some(fixed))
                }),
            }
        })
    }

    fn read_element(
        &self,
        element_schema: &SchemaNode,
        element_index: usize,
        syntax: ReadSyntax,
        validation: &mut SourceValidation<'_>,
    ) -> Result<Instance, EdiFormatError> {
        let is_isa = self.id == "ISA";
        let raw_elem = self.elements.get(element_index).copied();
        if element_schema.repeating {
            let Some(raw) = raw_elem else {
                return Ok(Instance::Repeated(Vec::new()));
            };
            let mut items = Vec::new();
            if let Some(rep) = self.repetition.filter(|_| !is_isa) {
                for (index, repeat_raw) in raw.split(rep).enumerate() {
                    let mark = validation.enter(&element_schema.name, Some(index + 1));
                    let item = read_one_repeat_borrowed(
                        element_schema,
                        repeat_raw,
                        false,
                        self.component,
                        self.id,
                        element_index,
                        syntax,
                        validation,
                    );
                    validation.leave(mark);
                    items.push(item?);
                }
            } else {
                let mark = validation.enter(&element_schema.name, Some(1));
                let item = read_one_repeat_borrowed(
                    element_schema,
                    raw,
                    is_isa,
                    self.component,
                    self.id,
                    element_index,
                    syntax,
                    validation,
                );
                validation.leave(mark);
                items.push(item?);
            }
            Ok(Instance::Repeated(items))
        } else {
            let first_repeat = match raw_elem {
                None => "",
                Some(raw) if is_isa => raw,
                Some(raw) => match self.repetition {
                    Some(rep) => raw.split(rep).next().unwrap_or(""),
                    None => raw,
                },
            };
            let mark = validation.enter(&element_schema.name, None);
            let item = read_one_repeat_borrowed(
                element_schema,
                first_repeat,
                is_isa,
                self.component,
                self.id,
                element_index,
                syntax,
                validation,
            );
            validation.leave(mark);
            item
        }
    }
}

#[derive(Clone, Copy)]
struct TriggerPlan<'a> {
    node: &'a SchemaNode,
    segment_id: &'a str,
    has_fixed: bool,
}

fn trigger_has_fixed(node: &SchemaNode) -> bool {
    let SchemaKind::Group { children, .. } = &node.kind else {
        return false;
    };
    children.iter().any(|child| {
        child.fixed.is_some()
            || matches!(
                &child.kind,
                SchemaKind::Group { children, .. } if children.iter().any(|c| c.fixed.is_some())
            )
    })
}

fn segment_matches_plan<S: SegmentView>(trigger: TriggerPlan<'_>, segment: &S) -> bool {
    if trigger.segment_id != segment.id() {
        return false;
    }
    if !trigger.has_fixed {
        return true;
    }
    segment.matches_trigger(trigger.node)
}

#[derive(Default)]
struct ReadPlanCache<'a> {
    shapes: HashMap<(*const SchemaNode, bool), Shape<'a>>,
    triggers: HashMap<*const SchemaNode, Vec<TriggerPlan<'a>>>,
}

impl<'a> ReadPlanCache<'a> {
    fn shape(&mut self, node: &'a SchemaNode, is_root: bool) -> Result<Shape<'a>, EdiFormatError> {
        let key = (std::ptr::from_ref(node), is_root);
        if let Some(&shape) = self.shapes.get(&key) {
            return Ok(shape);
        }
        let shape = shape_of(node, is_root)?;
        self.shapes.insert(key, shape);
        Ok(shape)
    }

    fn triggers(&mut self, node: &'a SchemaNode) -> Result<&[TriggerPlan<'a>], EdiFormatError> {
        let key = std::ptr::from_ref(node);
        if let std::collections::hash_map::Entry::Vacant(entry) = self.triggers.entry(key) {
            let raw = leading_triggers(node)?;
            let mut plans = Vec::with_capacity(raw.len());
            for trigger in raw {
                let Some(segment_id) = schema_segment_id(&trigger.name) else {
                    return Err(EdiFormatError::UnsupportedSchema(trigger.name.clone()));
                };
                plans.push(TriggerPlan {
                    node: trigger,
                    segment_id,
                    has_fixed: trigger_has_fixed(trigger),
                });
            }
            entry.insert(plans);
        }
        Ok(self.triggers[&key].as_slice())
    }
}

struct Cursor<'a, 's, S> {
    segments: &'a [S],
    component_joins: Option<&'a [char]>,
    pos: usize,
    validation: SourceValidation<'a>,
    plan: ReadPlanCache<'s>,
}

impl<S> Cursor<'_, '_, S> {
    fn peek(&self) -> Option<&S> {
        self.segments.get(self.pos)
    }
}

/// Maps tokenized segments onto the existing schema grammar. Unmentioned
/// segments are skipped only when none of the current/ancestor expectations
/// can consume them. `component_join` reconstructs a scalar-declared composite.
pub(crate) fn read_segments(
    schema: &SchemaNode,
    segments: &[Segment],
    component_join: char,
    subcomponent: Option<char>,
    lenient: bool,
    constraints: &[EdiValueConstraint],
) -> Result<Instance, EdiFormatError> {
    read_segments_with_syntax(
        schema,
        segments,
        ReadSyntax {
            component_join,
            subcomponent,
            subcomponent_escape: None,
        },
        lenient,
        None,
        constraints,
    )
}

/// EDIFACT can declare a different component separator in each interchange.
pub(crate) fn read_edifact_segments(
    schema: &SchemaNode,
    segments: &[Segment],
    component_joins: &[char],
    lenient: bool,
    constraints: &[EdiValueConstraint],
) -> Result<Instance, EdiFormatError> {
    if component_joins.len() != segments.len() {
        return Err(EdiFormatError::NotEdifact(
            "incomplete segment syntax metadata",
        ));
    }
    read_segments_with_syntax(
        schema,
        segments,
        ReadSyntax {
            component_join: ':',
            subcomponent: None,
            subcomponent_escape: None,
        },
        lenient,
        Some(component_joins),
        constraints,
    )
}

/// Scalar reconstruction uses the syntax of the supplying X12 interchange.
pub(crate) fn read_x12_segments(
    schema: &SchemaNode,
    segments: &[Segment],
    component_joins: &[char],
    lenient: bool,
    constraints: &[EdiValueConstraint],
) -> Result<Instance, EdiFormatError> {
    if component_joins.len() != segments.len() {
        return Err(EdiFormatError::NotX12("incomplete segment syntax metadata"));
    }
    read_segments_with_syntax(
        schema,
        segments,
        ReadSyntax {
            component_join: ':',
            subcomponent: None,
            subcomponent_escape: None,
        },
        lenient,
        Some(component_joins),
        constraints,
    )
}

/// Reads pre-split borrowed X12 wire segments without intermediate owned token trees.
pub(crate) fn read_borrowed_x12_segments(
    schema: &SchemaNode,
    segments: &[BorrowedX12Segment<'_>],
    lenient: bool,
    constraints: &[EdiValueConstraint],
) -> Result<Instance, EdiFormatError> {
    read_segments_with_syntax(
        schema,
        segments,
        ReadSyntax {
            component_join: ':',
            subcomponent: None,
            subcomponent_escape: None,
        },
        lenient,
        None,
        constraints,
    )
}

/// HL7 literal subcomponent escapes are decoded after structural splitting.
pub(crate) fn read_segments_with_subcomponent_escape(
    schema: &SchemaNode,
    segments: &[Segment],
    component_join: char,
    subcomponent: char,
    escape: char,
    lenient: bool,
    constraints: &[EdiValueConstraint],
) -> Result<Instance, EdiFormatError> {
    read_segments_with_syntax(
        schema,
        segments,
        ReadSyntax {
            component_join,
            subcomponent: Some(subcomponent),
            subcomponent_escape: Some(escape),
        },
        lenient,
        None,
        constraints,
    )
}

#[derive(Clone, Copy)]
struct ReadSyntax {
    component_join: char,
    subcomponent: Option<char>,
    subcomponent_escape: Option<char>,
}

fn read_segments_with_syntax<S: SegmentView>(
    schema: &SchemaNode,
    segments: &[S],
    syntax: ReadSyntax,
    lenient: bool,
    component_joins: Option<&[char]>,
    constraints: &[EdiValueConstraint],
) -> Result<Instance, EdiFormatError> {
    let mut cursor = Cursor {
        segments,
        component_joins,
        pos: 0,
        validation: SourceValidation::new(constraints),
        plan: ReadPlanCache::default(),
    };
    let instance = read_node(schema, &mut cursor, syntax, true, lenient, &[]);
    // A violation already observed on decoded wire text remains a validation
    // error even if conversion of that same field subsequently fails.
    let trailing =
        cursor
            .peek()
            .filter(|_| !lenient)
            .map(|segment| EdiFormatError::TrailingSegment {
                index: cursor.pos,
                id: segment.id().to_string(),
            });
    cursor.validation.finish()?;
    let instance = instance?;
    if let Some(error) = trailing {
        return Err(error);
    }
    Ok(instance)
}

fn skip_unmatched<S: SegmentView>(
    cursor: &mut Cursor<'_, '_, S>,
    expectations: &[TriggerPlan<'_>],
) {
    while let Some(segment) = cursor.peek() {
        if expectations
            .iter()
            .any(|t| segment_matches_plan(*t, segment))
        {
            return;
        }
        cursor.pos += 1;
    }
}

fn read_node<'s, S: SegmentView>(
    node: &'s SchemaNode,
    cursor: &mut Cursor<'_, 's, S>,
    syntax: ReadSyntax,
    is_root: bool,
    lenient: bool,
    follow: &[TriggerPlan<'s>],
) -> Result<Instance, EdiFormatError> {
    match cursor.plan.shape(node, is_root)? {
        Shape::Segment(elements) => read_segment(node, elements, cursor, syntax),
        Shape::Container(children) => {
            let mut fields = Vec::with_capacity(children.len());
            for (i, child) in children.iter().enumerate() {
                // Validate/cache triggers for this child (and later siblings when lenient).
                let triggers_len = cursor.plan.triggers(child)?.len();
                let (child_follow, expectations, nested_follow) = if lenient {
                    let triggers = cursor.plan.triggers(child)?.to_vec();
                    let mut child_follow = Vec::with_capacity(follow.len() + children.len() - i);
                    for sibling in &children[i + 1..] {
                        child_follow.extend_from_slice(cursor.plan.triggers(sibling)?);
                    }
                    child_follow.extend_from_slice(follow);
                    let mut expectations = Vec::with_capacity(triggers.len() + child_follow.len());
                    expectations.extend_from_slice(&triggers);
                    expectations.extend_from_slice(&child_follow);
                    let nested_follow = if child.repeating {
                        expectations.clone()
                    } else {
                        Vec::new()
                    };
                    (child_follow, expectations, nested_follow)
                } else {
                    let _ = triggers_len;
                    (Vec::new(), Vec::new(), Vec::new())
                };
                if child.repeating {
                    let mut items = Vec::new();
                    loop {
                        if lenient {
                            skip_unmatched(cursor, &expectations);
                        }
                        let matched = cursor.peek().is_some_and(|segment| {
                            let triggers = &cursor.plan.triggers[&std::ptr::from_ref(child)];
                            triggers
                                .iter()
                                .any(|trigger| segment_matches_plan(*trigger, segment))
                        });
                        if !matched {
                            break;
                        }
                        let mark = cursor.validation.enter(&child.name, Some(items.len() + 1));
                        let item = read_node(child, cursor, syntax, false, lenient, &nested_follow);
                        cursor.validation.leave(mark);
                        items.push(item?);
                    }
                    fields.push((child.name.clone(), Instance::Repeated(items)));
                } else {
                    if lenient {
                        skip_unmatched(cursor, &expectations);
                    }
                    let matched = cursor.peek().is_some_and(|segment| {
                        let triggers = &cursor.plan.triggers[&std::ptr::from_ref(child)];
                        triggers
                            .iter()
                            .any(|trigger| segment_matches_plan(*trigger, segment))
                    });
                    if matched {
                        let mark = cursor.validation.enter(&child.name, None);
                        let item = read_node(child, cursor, syntax, false, lenient, &child_follow);
                        cursor.validation.leave(mark);
                        fields.push((child.name.clone(), item?));
                    } else {
                        let triggers = &cursor.plan.triggers[&std::ptr::from_ref(child)];
                        return Err(EdiFormatError::UnexpectedSegment {
                            index: cursor.pos,
                            expected: triggers
                                .iter()
                                .map(|trigger| describe_trigger(trigger.node))
                                .collect::<Vec<_>>()
                                .join(" or "),
                            found: cursor.peek().map_or_else(
                                || "end of interchange".to_string(),
                                |s| s.id().to_string(),
                            ),
                        });
                    }
                }
            }
            Ok(Instance::Group(fields.into()))
        }
    }
}

fn read_segment<S: SegmentView>(
    node: &SchemaNode,
    element_schemas: &[SchemaNode],
    cursor: &mut Cursor<'_, '_, S>,
    syntax: ReadSyntax,
) -> Result<Instance, EdiFormatError> {
    let syntax = ReadSyntax {
        component_join: cursor
            .component_joins
            .and_then(|values| values.get(cursor.pos))
            .copied()
            .unwrap_or(syntax.component_join),
        ..syntax
    };
    let segment =
        cursor
            .segments
            .get(cursor.pos)
            .ok_or_else(|| EdiFormatError::UnexpectedSegment {
                index: cursor.pos,
                expected: describe_trigger(node),
                found: "end of interchange".to_string(),
            })?;
    if schema_segment_id(&node.name) != Some(segment.id()) {
        return Err(EdiFormatError::UnexpectedSegment {
            index: cursor.pos,
            expected: describe_trigger(node),
            found: segment.id().to_string(),
        });
    }
    let mut fields = Vec::with_capacity(element_schemas.len());
    for (i, element_schema) in element_schemas.iter().enumerate() {
        let instance = segment.read_element(element_schema, i, syntax, &mut cursor.validation)?;
        fields.push((element_schema.name.clone(), instance));
    }
    cursor.pos += 1;
    Ok(Instance::Group(fields.into()))
}

#[allow(clippy::too_many_arguments)]
fn read_one_repeat_borrowed(
    element_schema: &SchemaNode,
    repeat_raw: &str,
    is_isa: bool,
    component_sep: char,
    segment_id: &str,
    element_index: usize,
    syntax: ReadSyntax,
    validation: &mut SourceValidation<'_>,
) -> Result<Instance, EdiFormatError> {
    match &element_schema.kind {
        SchemaKind::Scalar { ty } => {
            // For X12 without a release character, splitting on component_sep
            // and re-joining with component_sep reproduces `repeat_raw` verbatim.
            validation.check(repeat_raw);
            Ok(Instance::Scalar(parse_element(
                segment_id,
                element_index + 1,
                *ty,
                repeat_raw,
            )?))
        }
        SchemaKind::ScalarUnion { .. } => Err(EdiFormatError::UnsupportedSchema(format!(
            "EDI element `{}` cannot preserve a heterogeneous scalar union",
            element_schema.name
        ))),
        SchemaKind::Group { children, .. } => {
            let mut parts = Vec::with_capacity(children.len());
            if is_isa {
                for (j, component_schema) in children.iter().enumerate() {
                    let raw = if j == 0 { repeat_raw } else { "" };
                    let mark = validation.enter(&component_schema.name, None);
                    let item = read_nested_component(
                        component_schema,
                        raw,
                        syntax.subcomponent,
                        syntax,
                        segment_id,
                        element_index,
                        validation,
                    );
                    validation.leave(mark);
                    parts.push((component_schema.name.clone(), item?));
                }
            } else {
                let mut components = repeat_raw.split(component_sep);
                for component_schema in children {
                    let raw = components.next().unwrap_or("");
                    let mark = validation.enter(&component_schema.name, None);
                    let item = read_nested_component(
                        component_schema,
                        raw,
                        syntax.subcomponent,
                        syntax,
                        segment_id,
                        element_index,
                        validation,
                    );
                    validation.leave(mark);
                    parts.push((component_schema.name.clone(), item?));
                }
            }
            Ok(Instance::Group(parts.into()))
        }
    }
}

fn read_one_repeat(
    element_schema: &SchemaNode,
    components: &[String],
    segment_id: &str,
    element_index: usize,
    syntax: ReadSyntax,
    validation: &mut SourceValidation<'_>,
) -> Result<Instance, EdiFormatError> {
    match &element_schema.kind {
        SchemaKind::Scalar { ty } => {
            let raw: Cow<'_, str> = if components.len() > 1 {
                let mut sep_buf = [0u8; 4];
                let sep = syntax.component_join.encode_utf8(&mut sep_buf);
                Cow::Owned(components.join(sep))
            } else {
                Cow::Borrowed(components.first().map_or("", String::as_str))
            };
            let raw = decode_preserved_subcomponent(raw.as_ref(), syntax);
            validation.check(raw.as_ref());
            Ok(Instance::Scalar(parse_element(
                segment_id,
                element_index + 1,
                *ty,
                raw.as_ref(),
            )?))
        }
        SchemaKind::ScalarUnion { .. } => Err(EdiFormatError::UnsupportedSchema(format!(
            "EDI element `{}` cannot preserve a heterogeneous scalar union",
            element_schema.name
        ))),
        SchemaKind::Group { children, .. } => {
            let mut parts = Vec::with_capacity(children.len());
            for (j, component_schema) in children.iter().enumerate() {
                let raw = components.get(j).map_or("", String::as_str);
                let mark = validation.enter(&component_schema.name, None);
                let item = read_nested_component(
                    component_schema,
                    raw,
                    syntax.subcomponent,
                    syntax,
                    segment_id,
                    element_index,
                    validation,
                );
                validation.leave(mark);
                parts.push((component_schema.name.clone(), item?));
            }
            Ok(Instance::Group(parts.into()))
        }
    }
}

fn read_nested_component(
    schema: &SchemaNode,
    raw: &str,
    separator: Option<char>,
    syntax: ReadSyntax,
    segment_id: &str,
    element_index: usize,
    validation: &mut SourceValidation<'_>,
) -> Result<Instance, EdiFormatError> {
    match &schema.kind {
        SchemaKind::Scalar { ty } => {
            let raw = decode_preserved_subcomponent(raw, syntax);
            validation.check(raw.as_ref());
            Ok(Instance::Scalar(parse_element(
                segment_id,
                element_index + 1,
                *ty,
                raw.as_ref(),
            )?))
        }
        SchemaKind::ScalarUnion { .. } => Err(EdiFormatError::UnsupportedSchema(format!(
            "EDI component `{}` cannot preserve a heterogeneous scalar union",
            schema.name
        ))),
        SchemaKind::Group { children, .. } => {
            let parts = separator
                .map(|separator| raw.split(separator).collect::<Vec<_>>())
                .unwrap_or_else(|| vec![raw]);
            let mut fields = Vec::with_capacity(children.len());
            for (index, child) in children.iter().enumerate() {
                let mark = validation.enter(&child.name, None);
                let item = read_nested_component(
                    child,
                    parts.get(index).copied().unwrap_or_default(),
                    None,
                    syntax,
                    segment_id,
                    element_index,
                    validation,
                );
                validation.leave(mark);
                fields.push((child.name.clone(), item?));
            }
            Ok(Instance::Group(fields.into()))
        }
    }
}

fn decode_preserved_subcomponent(raw: &str, syntax: ReadSyntax) -> std::borrow::Cow<'_, str> {
    let (Some(separator), Some(escape)) = (syntax.subcomponent, syntax.subcomponent_escape) else {
        return std::borrow::Cow::Borrowed(raw);
    };
    let encoded = format!("{escape}T{escape}");
    if raw.contains(&encoded) {
        std::borrow::Cow::Owned(raw.replace(&encoded, &separator.to_string()))
    } else {
        std::borrow::Cow::Borrowed(raw)
    }
}

fn parse_element(
    segment: &str,
    element: usize,
    ty: ScalarType,
    raw: &str,
) -> Result<Value, EdiFormatError> {
    if raw.is_empty() {
        return Ok(Value::Null);
    }
    let bad = || EdiFormatError::ElementParse {
        segment: segment.to_string(),
        element,
        expected: ty,
        value: raw.to_string(),
    };
    Ok(match ty {
        ScalarType::String => Value::String(raw.to_string()),
        ScalarType::Int => Value::Int(raw.parse().map_err(|_| bad())?),
        ScalarType::Float => {
            let value = raw.parse::<f64>().map_err(|_| bad())?;
            if !value.is_finite() {
                return Err(bad());
            }
            Value::Float(value)
        }
        ScalarType::Bool => Value::Bool(raw.parse().map_err(|_| bad())?),
    })
}
