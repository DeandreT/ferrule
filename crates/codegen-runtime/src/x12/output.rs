use super::*;
mod reserve;
#[cfg(test)]
pub(super) use reserve::completion_stats;
pub(super) use reserve::{OutputLimits, preflight};

pub(super) fn serialize(
    profile: &Profile,
    document: &Instance,
    execution: Option<&ExecutionContext<'_>>,
) -> Result<String, X12BoundaryError> {
    serialize_with(
        profile,
        document,
        execution,
        OutputLimits::default(),
        native_write,
    )
}

pub(super) fn serialize_with<F>(
    profile: &Profile,
    document: &Instance,
    execution: Option<&ExecutionContext<'_>>,
    limits: OutputLimits,
    write: F,
) -> Result<String, X12BoundaryError>
where
    F: FnOnce(
        &Profile,
        &Instance,
        Option<&ExecutionContext<'_>>,
    ) -> Result<String, X12BoundaryError>,
{
    // Finish occurrence-weighted reservations before any private tree clone,
    // default materialization or eager native writer allocation.
    preflight(profile, document, limits)?;
    // Inspect before cloning or calling the eager native formatter/writer.
    let mut path = Vec::with_capacity(16);
    let mut first_lexical_err = None;
    let mut view = private_view(
        profile,
        SchemaCursor::root(&profile.schema),
        document,
        &mut Budget::default(),
        &mut 0,
        0,
        &mut path,
        false,
        &mut first_lexical_err,
    )?;
    if profile.lexical_layout_valid {
        if let Some(error) = first_lexical_err {
            return Err(X12BoundaryError::Native(error));
        }
    } else {
        format_edi::apply_output_lexical_formats(&mut view, &profile.lexical)?;
    }
    let text = write(profile, &view, execution)?;
    output_size(text.len())?;
    wire::Document::read(&text, profile)?.validate(profile)?;
    Ok(text)
}

fn native_write(
    profile: &Profile,
    view: &Instance,
    execution: Option<&ExecutionContext<'_>>,
) -> Result<String, X12BoundaryError> {
    let syntax = wire::Syntax::output(profile).native();
    let datetime = profile
        .autocomplete
        .as_ref()
        .and(execution)
        .and_then(|context| context.value(RuntimeValue::CurrentDateTime));
    let autocomplete = if let Some(completion) = &profile.autocomplete {
        let Some(Value::String(datetime)) = datetime.as_ref() else {
            return Err(X12BoundaryError::Envelope {
                segment: 0,
                path: "autocomplete".into(),
                reason: "completion requires the host execution-context current dateTime",
            });
        };
        Some(format_edi::x12::Autocomplete {
            current_datetime: datetime,
            request_acknowledgement: completion.request_acknowledgement,
            transaction_set: completion.transaction_set.as_deref(),
        })
    } else {
        None
    };
    if !profile.line_ending.is_lf() {
        return format_edi::x12::to_document_string_with_output_options(
            &profile.schema,
            view,
            format_edi::x12::OutputOptions::default()
                .with_separators(syntax)
                .with_interchange_version(Some(profile.version))
                .with_autocomplete(autocomplete)
                .with_segment_line_ending(profile.line_ending)
                .with_maximum_bytes(MAX_X12_DOCUMENT_BYTES),
        )
        .map_err(|error| match error {
            format_edi::EdiFormatError::X12OutputLimit { bytes, maximum } => {
                X12BoundaryError::OutputLimit { bytes, maximum }
            }
            error => X12BoundaryError::Native(error),
        });
    }
    format_edi::x12::to_document_string_with_syntax(
        &profile.schema,
        view,
        syntax,
        Some(profile.version),
        autocomplete,
    )
    .map_err(X12BoundaryError::Native)
}

#[allow(clippy::too_many_arguments)]
fn private_view<'s>(
    profile: &Profile,
    node: SchemaCursor<'s>,
    instance: &Instance,
    budget: &mut Budget,
    text: &mut usize,
    depth: usize,
    path: &mut Vec<&'s str>,
    item: bool,
    first_lexical_err: &mut Option<format_edi::EdiFormatError>,
) -> Result<Instance, X12BoundaryError> {
    let schema = node.schema();
    let fail = |reason| X12BoundaryError::Value {
        path: path.join("/"),
        reason,
    };
    if schema.repeating && node.role() != SchemaRole::Root && !item {
        let items = match instance {
            Instance::Repeated(items) | Instance::MappedSequence(items) => items,
            _ => {
                budget.node(depth)?;
                return Err(fail("repeating output requires a collection"));
            }
        };
        if matches!(
            node.role(),
            SchemaRole::Element { .. } | SchemaRole::Component
        ) {
            budget.node(depth)?;
        }
        budget.loops(items.len())?;
        wire::cardinality(schema, items.len(), path)?;
        if profile.envelope == EnvelopeProfile::RepeatingEnvelope {
            match node.segment_id() {
                Some("ISA" | "GS") if items.len() != 1 => {
                    return Err(fail("each envelope owner requires exactly one header"));
                }
                Some("SE" | "GE" | "IEA") if items.len() > 1 => {
                    return Err(fail("each envelope owner permits at most one trailer"));
                }
                _ => {}
            }
        }
        return items
            .iter()
            .map(|value| {
                private_view(
                    profile,
                    node,
                    value,
                    budget,
                    text,
                    depth + 1,
                    path,
                    true,
                    first_lexical_err,
                )
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Instance::Repeated);
    }
    budget.node(depth)?;
    match (&schema.kind, instance) {
        (SchemaKind::Scalar { .. }, Instance::Scalar(value)) => {
            if let Value::String(value) = value {
                *text = text
                    .checked_add(value.len())
                    .ok_or_else(|| fail("output text count overflow"))?;
                resource("x12_output_scalar_bytes", *text, MAX_X12_DOCUMENT_BYTES)?;
                if value.chars().any(char::is_control) {
                    return Err(fail("output scalar contains control text"));
                }
            }
            if profile.lexical_layout_valid
                && let Some(&kind) = profile.lexical_trie.get(path)
            {
                match format_edi::format_output_lexical_scalar(value, kind, path) {
                    Ok(formatted) => return Ok(Instance::Scalar(formatted)),
                    Err(err) => {
                        first_lexical_err.get_or_insert(err);
                    }
                }
            }
            Ok(instance.clone())
        }
        (SchemaKind::Group { children, .. }, Instance::Group(fields)) => {
            // Fast path: fields in strictly increasing schema child order prove both
            // declaration and uniqueness in one linear pass over `children`.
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
            if ordered_end < fields.len() {
                if fields.len() <= 12 {
                    for (index, (name, _)) in fields.iter().enumerate().skip(ordered_end) {
                        if fields[..index].iter().any(|(prev, _)| prev == name)
                            || !children.iter().any(|child| child.name == *name)
                        {
                            return Err(fail("undeclared or duplicate output field"));
                        }
                    }
                } else {
                    let mut names = std::collections::BTreeSet::new();
                    for (name, _) in fields.iter() {
                        if !names.insert(name) || !children.iter().any(|child| child.name == *name)
                        {
                            return Err(fail("undeclared or duplicate output field"));
                        }
                    }
                }
            }
            let segment = node.segment_id().is_some();
            let mut output = Vec::with_capacity(fields.len());
            let mut field_cursor = 0usize;
            let mut visited = 0usize;
            for child_node in node.children() {
                let child = child_node.schema();
                let value = if visited == fields.len() {
                    None
                } else if let Some((field_name, field_value)) = fields.get(field_cursor)
                    && field_name == &child.name
                {
                    field_cursor += 1;
                    visited += 1;
                    Some(field_value)
                } else if let Some((_, field_value)) = fields
                    .iter()
                    .find(|(field_name, _)| field_name == &child.name)
                {
                    visited += 1;
                    Some(field_value)
                } else {
                    None
                };
                let id = child_node.segment_id();
                if value.is_none()
                    && child.repeating
                    && child.item_count_range.is_none()
                    && !(profile.envelope == EnvelopeProfile::RepeatingEnvelope
                        && matches!(id, Some("ISA" | "GS")))
                {
                    continue;
                }
                path.push(child.name.as_str());
                let completion_trailer =
                    profile.autocomplete.is_some() && matches!(id, Some("SE" | "GE" | "IEA"));
                let step = match value {
                    Some(value) => private_view(
                        profile,
                        child_node,
                        value,
                        budget,
                        text,
                        depth + 1,
                        path,
                        false,
                        first_lexical_err,
                    )
                    .map(|mapped| {
                        output.push((child.name.clone(), mapped));
                    }),
                    None if child.repeating => {
                        if profile.envelope == EnvelopeProfile::RepeatingEnvelope
                            && matches!(id, Some("ISA" | "GS"))
                        {
                            Err(X12BoundaryError::Value {
                                path: path.join("/"),
                                reason: "missing header for a repeating-interchange owner",
                            })
                        } else if !completion_trailer {
                            wire::cardinality(child, 0, path)
                        } else {
                            Ok(())
                        }
                    }
                    None if !segment
                        && matches!(child.kind, SchemaKind::Group { .. })
                        && !completion_trailer =>
                    {
                        Err(X12BoundaryError::Value {
                            path: path.join("/"),
                            reason: "missing required output group",
                        })
                    }
                    None => budget.node(depth + 1),
                };
                path.pop();
                step?;
            }
            Ok(Instance::Group(output.into()))
        }
        _ => Err(fail("output instance does not match its X12 schema")),
    }
}
