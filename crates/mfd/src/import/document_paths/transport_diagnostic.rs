use std::collections::{BTreeMap, BTreeSet};

use roxmltree::Node;
use serde::Serialize;

use super::{
    allowed_transport_attribute, check_edi_messages, check_edi_settings, parse_u32, transport_text,
    unqualified_transport_element,
};
use crate::import::{csv_document::protocol_namespace_header, schema::is_xml_document_wrapper};

/// Identifies the saved endpoint refused by the raw filename transport gate.
/// Contains no saved names, paths, or control values.
#[derive(Debug, Serialize)]
pub struct FilenameTransportDiagnostic {
    #[serde(skip_serializing_if = "Option::is_none")]
    component_uid: Option<u32>,
    line: u32,
    column: u32,
    format: &'static str,
    direction: Direction,
    unsupported_declarations: BTreeSet<Declaration>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
enum Direction {
    Reader,
    Writer,
    Mixed,
    Unknown,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Declaration {
    Encoding,
    ByteOrder,
    ByteOrderMark,
    Settings,
    Messages,
    FormatNamespace,
    CharacterData,
    ProcessingInstruction,
    OtherAttribute,
    OtherFormatChild,
    OtherDataChild,
}

impl FilenameTransportDiagnostic {
    pub(super) fn read(
        children: Node<'_, '_>,
        component: Node<'_, '_>,
        data: Node<'_, '_>,
        format: Node<'_, '_>,
        is_edi: bool,
        feeds: &BTreeMap<u32, u32>,
    ) -> Self {
        let mut unsupported_declarations = BTreeSet::new();
        if !unqualified_transport_element(format) {
            unsupported_declarations.insert(Declaration::FormatNamespace);
        }
        if transport_text(format) {
            unsupported_declarations.insert(Declaration::CharacterData);
        }
        for attribute in format
            .attributes()
            .filter(|attribute| !allowed_transport_attribute(format, *attribute, is_edi))
        {
            unsupported_declarations.insert(
                match (is_edi, attribute.namespace(), attribute.name()) {
                    (true, None, "encoding") => Declaration::Encoding,
                    (true, None, "byteorder") => Declaration::ByteOrder,
                    (true, None, "byteordermark") => Declaration::ByteOrderMark,
                    _ => Declaration::OtherAttribute,
                },
            );
        }
        let mut settings = 0;
        let mut messages = 0;
        for child in format
            .children()
            .filter(|node| node.is_element() || node.is_pi())
        {
            if child.is_pi() {
                unsupported_declarations.insert(Declaration::ProcessingInstruction);
            } else {
                match (
                    is_edi,
                    unqualified_transport_element(child),
                    child.tag_name().name(),
                ) {
                    (true, true, "settings") => {
                        settings += 1;
                        if settings > 1 || check_edi_settings(child).is_err() {
                            unsupported_declarations.insert(Declaration::Settings);
                        }
                    }
                    (true, true, "messages") => {
                        messages += 1;
                        if messages > 1 || check_edi_messages(format, child).is_err() {
                            unsupported_declarations.insert(Declaration::Messages);
                        }
                    }
                    _ => {
                        unsupported_declarations.insert(Declaration::OtherFormatChild);
                    }
                }
            }
        }
        if data
            .children()
            .any(|node| node.is_element() && node != format && !node.has_tag_name("root"))
        {
            unsupported_declarations.insert(Declaration::OtherDataChild);
        }
        let location = component.document().text_pos_at(component.range().start);
        Self {
            component_uid: parse_u32(component.attribute("uid")),
            line: location.row,
            column: location.col,
            format: match (is_edi, format.attribute("kind")) {
                (false, _) => "json",
                (true, Some("EDIX12")) => "x12",
                (true, Some("EDIHL7")) => "hl7",
                (true, Some("EDIFACT")) => "edifact",
                (true, Some("EDITRADACOMS")) => "tradacoms",
                (true, Some("EDIFIXED")) => "idoc",
                (true, Some("SWIFTMT")) => "swift_mt",
                (true, _) => "edi",
            },
            direction: connected_direction(children, data, feeds),
            unsupported_declarations,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pin {
    Input,
    Output,
    Other,
}

fn filename_wrapper<'a, 'input>(
    root: Node<'a, 'input>,
) -> Option<(Node<'a, 'input>, Node<'a, 'input>)> {
    let mut entries = root
        .children()
        .filter(Node::is_element)
        .filter(|node| !protocol_namespace_header(*node));
    let wrapper = entries.next()?;
    if entries.next().is_some()
        || !wrapper.has_tag_name("entry")
        || wrapper.attribute("name") != Some("FileInstance")
        || wrapper.attribute("type").is_some()
        || !unqualified_transport_element(wrapper)
    {
        return None;
    }
    let mut documents = wrapper
        .children()
        .filter(Node::is_element)
        .filter(|node| !node.has_tag_name("file"));
    let document = documents.next()?;
    (documents.next().is_none()
        && document.attribute("type").is_none()
        && unqualified_transport_element(document)
        && is_xml_document_wrapper(&document, root))
    .then_some((wrapper, document))
}

fn connected_direction<'a, 'input>(
    children: Node<'a, 'input>,
    data: Node<'a, 'input>,
    feeds: &BTreeMap<u32, u32>,
) -> Direction {
    let roots = data
        .children()
        .filter(|node| node.has_tag_name("root"))
        .collect::<Vec<_>>();
    let [root] = roots.as_slice() else {
        return Direction::Unknown;
    };
    let Some((_, document)) = filename_wrapper(*root) else {
        return Direction::Unknown;
    };

    // The feed map alone can contain dangling edges. Require unique declared
    // pins at both ends and exclude the protocol filename wrappers, not data
    // entries that happen to have the same saved name.
    let is_component_child = |node: Node<'a, 'input>| {
        node.parent().is_some_and(|component| {
            component.has_tag_name("component") && component.parent() == Some(children)
        })
    };
    let is_entry = |node: &Node<'a, 'input>| {
        node.has_tag_name("entry") && unqualified_transport_element(*node)
    };
    let filename_wrappers = children
        .children()
        .filter(|node| node.has_tag_name("component"))
        .flat_map(|component| {
            component
                .children()
                .filter(|node| node.has_tag_name("data"))
        })
        .flat_map(|data| data.children().filter(|node| node.has_tag_name("root")))
        .filter_map(filename_wrapper)
        .map(|(wrapper, _)| wrapper)
        .collect::<BTreeSet<_>>();
    let mut declarations = BTreeMap::new();
    for node in children.descendants() {
        let pins: &[(&str, Pin)] = if node.has_tag_name("entry") {
            if is_entry(&node)
                && !filename_wrappers.contains(&node)
                && node
                    .ancestors()
                    .find(|ancestor| !is_entry(ancestor))
                    .filter(|root| root.has_tag_name("root"))
                    .and_then(|root| root.parent())
                    .is_some_and(|data| data.has_tag_name("data") && is_component_child(data))
            {
                &[("inpkey", Pin::Input), ("outkey", Pin::Output)]
            } else {
                &[("inpkey", Pin::Other), ("outkey", Pin::Other)]
            }
        } else if node.has_tag_name("datapoint") {
            match node
                .parent()
                .filter(|parent| is_component_child(*parent) && unqualified_transport_element(node))
                .map(|parent| parent.tag_name().name())
            {
                Some("sources") => &[("key", Pin::Input)],
                Some("targets") => &[("key", Pin::Output)],
                _ => &[("key", Pin::Other)],
            }
        } else {
            continue;
        };
        for &(attribute, pin) in pins {
            if let Some(key) = parse_u32(node.attribute(attribute)) {
                declarations
                    .entry(key)
                    .and_modify(|entry| *entry = None)
                    .or_insert(Some((pin, node)));
            }
        }
    }

    let body_entry = |node: Node<'a, 'input>| {
        node.ancestors()
            .take_while(is_entry)
            .skip(1)
            .any(|ancestor| ancestor == document)
    };
    let mut reader = false;
    let mut writer = false;
    for (input, output) in feeds {
        if let (Some(Some((Pin::Input, target))), Some(Some((Pin::Output, source)))) =
            (declarations.get(input), declarations.get(output))
        {
            reader |= body_entry(*source);
            writer |= body_entry(*target);
        }
    }
    match (reader, writer) {
        (true, false) => Direction::Reader,
        (false, true) => Direction::Writer,
        (true, true) => Direction::Mixed,
        (false, false) => Direction::Unknown,
    }
}
