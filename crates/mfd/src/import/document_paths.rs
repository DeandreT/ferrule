use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::schema::parse_u32;
use super::{
    FilenameImport, ImportOptions, ImportedDocument, StageSelection,
    graph::GraphBuilder,
    schema::{ComponentFormat, SchemaComponent},
};
use crate::MfdError;

mod multi_endpoint;
mod transport_diagnostic;
pub(super) use multi_endpoint::{Candidate, MultiEndpointPlan};
pub use transport_diagnostic::FilenameTransportDiagnostic;

/// Import the bounded, explicit one-EDI-document to one-JSON-document route.
/// Connected filenames remain graph roots; no instance or output file is opened.
pub fn import_filename_document(path: &Path) -> Result<ImportedDocument, MfdError> {
    import_filename_document_with_options(path, &ImportOptions::default())
}

pub fn import_filename_document_with_options(
    path: &Path,
    options: &ImportOptions,
) -> Result<ImportedDocument, MfdError> {
    import_filename_document_inner(path, options, None)
}

/// Like `import_filename_document_with_options`, with structured detail if the
/// raw endpoint transport gate produced the returned error.
pub fn import_filename_document_with_diagnostic(
    path: &Path,
    options: &ImportOptions,
    diagnostic: &mut Option<FilenameTransportDiagnostic>,
) -> Result<ImportedDocument, MfdError> {
    *diagnostic = None;
    import_filename_document_inner(path, options, Some(diagnostic))
}

fn import_filename_document_inner(
    path: &Path,
    options: &ImportOptions,
    diagnostic: Option<&mut Option<FilenameTransportDiagnostic>>,
) -> Result<ImportedDocument, MfdError> {
    let resources = super::resolved_resources(path, options)?.with_strict_edi_message_selection();
    let mut refusal = None;
    let result = super::import_resolved(
        &resources,
        StageSelection::Ordinary,
        options.item_ordered_exceptions,
        FilenameImport::Endpoints(diagnostic.is_some().then_some(&mut refusal)),
    );
    resources.finish_bindings()?;
    if let Some(diagnostic) = diagnostic {
        *diagnostic = refusal;
    }
    // A message configuration declares its own message and ignores the
    // component's selection; this route refuses a selection it would ignore.
    if let Some(selected) = resources.unconsumed_edi_selection() {
        return Err(unsupported(&format!(
            "EDI message selection `{selected}` is not the message type declared by the EDI configuration"
        )));
    }
    let lowered = result?;
    let report = super::assess_import(&lowered.imported);
    if !report.executable {
        return Err(MfdError::IncompatibleImport(Box::new(report)));
    }
    let document = mapping::DocumentProject::new(
        lowered.imported.project,
        mapping::PrimarySourcePlan::new(
            lowered
                .primary_filename
                .ok_or_else(|| unsupported("missing input filename"))?,
        ),
    )
    .with_output_filename(
        lowered
            .output_filename
            .ok_or_else(|| unsupported("missing output filename"))?,
    );
    document
        .primary_route()
        .map_err(|error| unsupported(&error.to_string()))?;
    let issues = validate::validate_primary_document_with(&document, crate::format_validators());
    if !issues.is_empty() {
        return Err(unsupported(
            &issues
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; "),
        ));
    }
    Ok(ImportedDocument {
        document,
        warnings: lowered.imported.warnings,
        mapping_path: lowered.imported.mapping_path,
    })
}

fn unsupported(reason: &str) -> MfdError {
    MfdError::UnsupportedImport(format!("filename endpoints: {reason}"))
}

// Only XML layout whitespace may separate declaration elements. In particular,
// nonbreaking space is data, even when it appears inside a CDATA section.
fn transport_text(node: roxmltree::Node<'_, '_>) -> bool {
    node.children()
        .filter(|child| child.is_text())
        .any(|child| {
            !child
                .text()
                .unwrap_or_default()
                .bytes()
                .all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        })
}

fn empty_filename_sources(component: roxmltree::Node<'_, '_>) -> bool {
    let sources = component
        .children()
        .filter(|node| node.has_tag_name("sources"))
        .collect::<Vec<_>>();
    let [sources] = sources.as_slice() else {
        return sources.is_empty();
    };
    if sources.attributes().len() != 0
        || sources
            .children()
            .any(|node| node.is_text() && !node.text().unwrap_or_default().trim().is_empty())
    {
        return false;
    }
    let points = sources
        .children()
        .filter(roxmltree::Node::is_element)
        .collect::<Vec<_>>();
    match points.as_slice() {
        [] => true,
        // This exact keyless default slot cannot name an edge. A keyed slot,
        // including an unconnected one, needs its own declaration/edge proof.
        [point] if component.attribute("kind") == Some("6") => {
            point.has_tag_name("datapoint")
                && point.tag_name().namespace().is_none()
                && matches!(point.attribute("pos"), None | Some("0"))
                && point
                    .attributes()
                    .all(|attribute| attribute.namespace().is_none() && attribute.name() == "pos")
                && !point.children().any(|node| {
                    node.is_element()
                        || node.is_text() && !node.text().unwrap_or_default().trim().is_empty()
                })
        }
        _ => false,
    }
}

fn endpoint_properties(component: roxmltree::Node<'_, '_>, is_edi: bool) -> bool {
    let properties = component
        .children()
        .filter(|node| node.has_tag_name("properties"))
        .collect::<Vec<_>>();
    properties.len() <= 1
        && properties.iter().all(|properties| {
            !properties.children().any(|node| {
                node.is_element()
                    || node.is_text() && !node.text().unwrap_or_default().trim().is_empty()
            }) && properties.attributes().all(|attribute| {
                attribute.namespace().is_none()
                    && match attribute.name() {
                        "XSLTDefaultOutput" => matches!(attribute.value(), "0" | "1"),
                        // Both endpoints already require a connected, singular
                        // filename root. This marker selects those values,
                        // rather than turning a preview path into a fallback.
                        "DynamicFilenames" => attribute.value() == "1",
                        // JSON publication uses complete UTF-8 bytes. Other
                        // encodings and source-side writer properties are not
                        // represented by this route.
                        "XSLTTargetEncoding" if !is_edi => attribute.value() == "UTF-8",
                        _ => false,
                    }
            })
        })
}

// Inspect the raw declaration before graph lowering can erase a filter, default
// or transparent function. Filename admission must not infer omitted controls.
fn filename_declaration(structure: roxmltree::Node<'_, '_>, feed: u32) -> Result<(), MfdError> {
    let points = structure
        .descendants()
        .filter(|node| {
            node.has_tag_name("datapoint") && parse_u32(node.attribute("key")) == Some(feed)
        })
        .collect::<Vec<_>>();
    let [point] = points.as_slice() else {
        return Err(unsupported(
            "filename must be a literal or required global string parameter",
        ));
    };
    let targets = point
        .parent()
        .ok_or_else(|| unsupported("missing filename declaration"))?;
    let component = targets
        .parent()
        .ok_or_else(|| unsupported("missing filename component"))?;
    if !targets.has_tag_name("targets")
        || targets.attributes().len() != 0
        || !component.has_tag_name("component")
        || component.attribute("library") != Some("core")
        || component.attributes().any(|attribute| {
            attribute.namespace().is_some()
                || !matches!(attribute.name(), "name" | "library" | "kind" | "uid")
        })
        || point.attribute("pos") != Some("0")
        || point.attributes().any(|attribute| {
            attribute.namespace().is_some() || !matches!(attribute.name(), "pos" | "key")
        })
        || point.children().any(|node| node.is_element())
        || targets
            .children()
            .filter(roxmltree::Node::is_element)
            .count()
            != 1
        || component
            .children()
            .filter(|node| node.has_tag_name("targets"))
            .count()
            != 1
        || !empty_filename_sources(component)
        || component
            .children()
            .filter(|node| node.has_tag_name("properties"))
            .count()
            > 1
        || component.children().any(|node| {
            node.is_element()
                && (node.tag_name().namespace().is_some()
                    || match node.tag_name().name() {
                        "data" | "targets" | "view" | "sources" => false,
                        "properties" => {
                            node.attributes().len() != 0
                                || node.children().any(|child| child.is_element())
                        }
                        _ => true,
                    })
        })
    {
        return Err(unsupported(
            "unsupported filename declaration controls or pins",
        ));
    }
    let data = component
        .children()
        .filter(|node| node.has_tag_name("data"))
        .collect::<Vec<_>>();
    let [data] = data.as_slice() else {
        return Err(unsupported("requires one filename data declaration"));
    };
    if data.attributes().len() != 0 {
        return Err(unsupported("unsupported filename data controls"));
    }
    let contents = data
        .children()
        .filter(roxmltree::Node::is_element)
        .filter(|node| {
            !(node.has_tag_name("wsdl")
                && node.attributes().len() == 0
                && !node.children().any(|child| child.is_element()))
        })
        .collect::<Vec<_>>();
    let valid = match (component.attribute("kind"), contents.as_slice()) {
        (Some("2"), [constant]) => {
            constant.has_tag_name("constant")
                && constant.attribute("datatype") == Some("string")
                && constant.attribute("value").is_some()
                && constant.attributes().all(|attribute| {
                    attribute.namespace().is_none()
                        && matches!(attribute.name(), "datatype" | "value")
                })
                && !constant.children().any(|node| node.is_element())
        }
        (Some("6"), [input, parameter]) => {
            input.has_tag_name("input")
                && input.attribute("datatype") == Some("string")
                && input.attributes().all(|attribute| {
                    attribute.namespace().is_none()
                        && match attribute.name() {
                            "datatype" | "previewvalue" => true,
                            "required" => attribute.value() == "1",
                            "usepreviewvalue" => matches!(attribute.value(), "0" | "1"),
                            _ => false,
                        }
                })
                && !input.children().any(|node| node.is_element())
                && parameter.has_tag_name("parameter")
                && parameter.attribute("usageKind") == Some("input")
                && parameter
                    .attribute("name")
                    .is_some_and(|name| !name.is_empty())
                && parameter.attributes().all(|attribute| {
                    attribute.namespace().is_none()
                        && (matches!(attribute.name(), "usageKind" | "name")
                            || attribute.name() == "optional" && attribute.value() == "0")
                })
                && !parameter.children().any(|node| node.is_element())
        }
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(unsupported(
            "filename must be a literal or required global string parameter without defaults",
        ))
    }
}

fn closed_leaf(node: roxmltree::Node<'_, '_>) -> bool {
    !transport_text(node)
        && !node
            .children()
            .any(|child| child.is_element() || child.is_pi())
}

fn check_edi_settings(node: roxmltree::Node<'_, '_>) -> Result<(), MfdError> {
    if !closed_leaf(node) {
        return Err(unsupported("unsupported EDI settings content"));
    }
    for attribute in node.attributes() {
        // Autocompletion is retained as the ordinary EDI boundary
        // option; every other setting needs its own reader policy.
        if attribute.namespace().is_some()
            || attribute.name() != "autocompletedata"
            || !matches!(attribute.value(), "true" | "false" | "1" | "0")
        {
            return Err(unsupported(&format!(
                "unsupported EDI setting `{}`",
                attribute.name()
            )));
        }
    }
    Ok(())
}

fn check_edi_messages(
    text: roxmltree::Node<'_, '_>,
    node: roxmltree::Node<'_, '_>,
) -> Result<(), MfdError> {
    if node.attributes().len() != 0 || transport_text(node) {
        return Err(unsupported("unsupported EDI message selection content"));
    }
    let selected = node
        .children()
        .filter(|child| !child.is_text())
        .collect::<Vec<_>>();
    let [message] = selected.as_slice() else {
        return Err(unsupported(
            "EDI message selection must name exactly one message",
        ));
    };
    if !message.is_element()
        || !message.has_tag_name("message")
        || !unqualified_transport_element(*message)
        || !closed_leaf(*message)
        || message.attribute("type").is_none_or(str::is_empty)
        || message
            .attributes()
            .any(|attribute| attribute.namespace().is_some() || attribute.name() != "type")
    {
        return Err(unsupported("unsupported EDI message selection content"));
    }
    // The selection is consumed only while compiling the external
    // configuration; without one it would select nothing.
    if text.attribute("config").is_none() {
        return Err(unsupported(
            "EDI message selection requires an EDI configuration",
        ));
    }
    Ok(())
}

// The EDI readers decode BOM-free UTF-8 (MapForce code 1000) in big-endian
// code-unit order; X12 also admits ASCII (code 1), whose 7-bit wire bytes
// decode identically without a BOM. Any other text transport is refused by
// value, never ignored.
fn admitted_edi_encoding(text: roxmltree::Node<'_, '_>, value: &str) -> bool {
    value == "1000" || (text.attribute("kind") == Some("EDIX12") && value == "1")
}

fn edi_transport(text: roxmltree::Node<'_, '_>) -> Result<(), MfdError> {
    if let Some(value) = text.attribute("encoding")
        && !admitted_edi_encoding(text, value)
    {
        let meaning = if text.attribute("kind") == Some("EDIX12") {
            "filename X12 EDI documents are read as UTF-8 (code 1000) or ASCII (code 1)"
        } else {
            "filename EDI documents are read as UTF-8 (code 1000)"
        };
        return Err(unsupported(&format!(
            "EDI text encoding code `{value}` is not supported; {meaning}"
        )));
    }
    for (name, admitted, meaning) in [
        (
            "byteorder",
            "1",
            "filename EDI documents use the UTF-8 byte order (code 1)",
        ),
        (
            "byteordermark",
            "0",
            "filename EDI documents are read without a byte order mark (code 0)",
        ),
    ] {
        if let Some(value) = text.attribute(name)
            && value != admitted
        {
            return Err(unsupported(&format!(
                "EDI text {name} code `{value}` is not supported; {meaning}"
            )));
        }
    }
    let mut settings = 0;
    let mut messages = 0;
    for node in text.children().filter(roxmltree::Node::is_element) {
        match node.tag_name().name() {
            "settings" => {
                settings += 1;
                if settings > 1 {
                    return Err(unsupported("unsupported EDI settings content"));
                }
                check_edi_settings(node)?;
            }
            _ => {
                messages += 1;
                if messages > 1 {
                    return Err(unsupported("unsupported EDI message selection content"));
                }
                check_edi_messages(text, node)?;
            }
        }
    }
    Ok(())
}

pub(super) struct Endpoints {
    input: u32,
    output: u32,
    input_feed: u32,
    output_feed: u32,
}

fn unqualified_transport_element(node: roxmltree::Node<'_, '_>) -> bool {
    match node.tag_name().namespace() {
        None => true,
        // roxmltree reports both xmlns="" and a prefix bound to "" as Some("").
        // Only the former spells an unqualified element.
        Some("") => node.document().input_text()[node.range()]
            .strip_prefix('<')
            .and_then(|name| name.strip_prefix(node.tag_name().name()))
            .is_some_and(|tail| tail.starts_with([' ', '\t', '\r', '\n', '/', '>'])),
        Some(_) => false,
    }
}

fn allowed_transport_attribute(
    format: roxmltree::Node<'_, '_>,
    attribute: roxmltree::Attribute<'_, '_>,
    is_edi: bool,
) -> bool {
    attribute.namespace().is_none()
        && match attribute.name() {
            "inputinstance" | "outputinstance" => true,
            "type" | "kind" | "config" => is_edi,
            "encoding" => is_edi && admitted_edi_encoding(format, attribute.value()),
            "byteorder" => is_edi && attribute.value() == "1",
            "byteordermark" => is_edi && attribute.value() == "0",
            "schema" => !is_edi,
            _ => false,
        }
}

impl Endpoints {
    pub(super) fn inputs(&self) -> BTreeSet<u32> {
        [self.input, self.output].into()
    }

    pub(super) fn read(
        structure: roxmltree::Node<'_, '_>,
        feeds: &BTreeMap<u32, u32>,
        diagnostic: Option<&mut Option<FilenameTransportDiagnostic>>,
    ) -> Result<Self, MfdError> {
        let children = structure
            .children()
            .find(|node| node.has_tag_name("children"))
            .ok_or_else(|| unsupported("missing components"))?;
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        for component in children
            .children()
            .filter(|node| node.has_tag_name("component"))
        {
            let is_edi = component.attribute("library") == Some("text")
                && component
                    .descendants()
                    .any(|node| node.has_tag_name("text") && node.attribute("type") == Some("edi"));
            let is_json = component.attribute("library") == Some("json");
            if !is_edi && !is_json {
                continue;
            }
            let data = component
                .children()
                .filter(|node| node.has_tag_name("data"))
                .collect::<Vec<_>>();
            let [data] = data.as_slice() else {
                return Err(unsupported("requires one data declaration per endpoint"));
            };
            // These FileInstance inputs carry values, not filenames. Their
            // existing readers still own admission and every business binding.
            let parameters = data
                .children()
                .filter(|node| node.has_tag_name("parameter"))
                .collect::<Vec<_>>();
            if matches!(parameters.as_slice(), [parameter] if matches!(parameter.attribute("usageKind"), Some("stringparse" | "stringserialize" | "variable")))
            {
                continue;
            }
            if component.attribute("kind") != Some(if is_edi { "16" } else { "31" }) {
                return Err(unsupported("unsupported endpoint component kind"));
            }
            if !endpoint_properties(component, is_edi)
                || component.attributes().any(|attribute| {
                    attribute.namespace().is_some()
                        || !matches!(attribute.name(), "name" | "library" | "kind" | "uid")
                })
                || component.children().any(|node| {
                    node.is_element()
                        && (!unqualified_transport_element(node)
                            || !matches!(node.tag_name().name(), "data" | "view" | "properties"))
                })
            {
                return Err(unsupported("unsupported endpoint component controls"));
            }
            if data.attributes().len() != 0
                || transport_text(*data)
                || data.children().any(|node| node.is_pi())
            {
                return Err(unsupported("unsupported endpoint data controls"));
            }
            let formats = data
                .children()
                .filter(|node| node.has_tag_name(if is_edi { "text" } else { "json" }))
                .collect::<Vec<_>>();
            let [format] = formats.as_slice() else {
                return Err(unsupported("requires one endpoint format declaration"));
            };
            let transport_error = if !unqualified_transport_element(*format)
                || transport_text(*format)
                || format.attributes().any(|attribute| {
                    attribute.namespace().is_some()
                        || !(if is_edi {
                            matches!(
                                attribute.name(),
                                "type"
                                    | "kind"
                                    | "config"
                                    | "inputinstance"
                                    | "outputinstance"
                                    | "encoding"
                                    | "byteorder"
                                    | "byteordermark"
                            )
                        } else {
                            matches!(
                                attribute.name(),
                                "schema" | "inputinstance" | "outputinstance"
                            )
                        })
                })
                || format.children().any(|node| {
                    node.is_pi()
                        || node.is_element()
                            && !(is_edi
                                && unqualified_transport_element(node)
                                && matches!(node.tag_name().name(), "settings" | "messages"))
                })
                || data
                    .children()
                    .any(|node| node.is_element() && node != *format && !node.has_tag_name("root"))
            {
                Some(unsupported("unsupported endpoint transport settings"))
            } else if is_edi {
                edi_transport(*format).err()
            } else {
                None
            };
            if let Some(error) = transport_error {
                if let Some(diagnostic) = diagnostic {
                    *diagnostic = Some(FilenameTransportDiagnostic::read(
                        children, component, *data, *format, is_edi, feeds,
                    ));
                }
                return Err(error);
            }
            let roots = data
                .children()
                .filter(|node| node.has_tag_name("root"))
                .collect::<Vec<_>>();
            let [root] = roots.as_slice() else {
                return Err(unsupported("requires one endpoint root"));
            };
            if root.attributes().len() != 0 {
                return Err(unsupported("unsupported endpoint root controls"));
            }
            if root
                .children()
                .filter(|node| node.has_tag_name("header"))
                .count()
                > 1
            {
                return Err(unsupported("ambiguous namespace headers"));
            }
            let entries = root
                .children()
                .filter(roxmltree::Node::is_element)
                .filter(|node| !super::csv_document::protocol_namespace_header(*node))
                .collect::<Vec<_>>();
            let [wrapper] = entries.as_slice() else {
                return Err(unsupported(
                    "requires one FileInstance wrapper without controls",
                ));
            };
            if !wrapper.has_tag_name("entry")
                || wrapper.attribute("name") != Some("FileInstance")
                || wrapper.attributes().any(|attribute| {
                    attribute.namespace().is_some()
                        || !matches!(
                            attribute.name(),
                            "name" | "ns" | "inpkey" | "outkey" | "expanded"
                        )
                })
            {
                return Err(unsupported("unsupported FileInstance metadata"));
            }
            let files = wrapper
                .children()
                .filter(|node| node.has_tag_name("file"))
                .collect::<Vec<_>>();
            if files.len() > 1
                || files.iter().any(|file| {
                    !matches!(
                        file.attribute("role"),
                        Some("inputinstance" | "outputinstance")
                    ) || file.attribute("name").is_none()
                        || file
                            .attributes()
                            .any(|attribute| !matches!(attribute.name(), "role" | "name"))
                        || file.children().any(|node| node.is_element())
                })
            {
                return Err(unsupported("unsupported preview file metadata"));
            }
            let documents = wrapper
                .children()
                .filter(roxmltree::Node::is_element)
                .filter(|node| !node.has_tag_name("file"))
                .collect::<Vec<_>>();
            if !matches!(documents.as_slice(), [document] if document.has_tag_name("entry") && document.attribute("name") == Some("document"))
            {
                return Err(unsupported(
                    "requires one document without wrapper controls",
                ));
            }
            if documents[0].attributes().any(|attribute| {
                attribute.namespace().is_some()
                    || !(matches!(attribute.name(), "name" | "ns" | "expanded")
                        || (!is_edi
                            && attribute.name() == "casttotargettypemode"
                            && attribute.value() == "cast-in-subtree"))
            }) {
                return Err(unsupported("unsupported document wrapper metadata"));
            }
            if !is_edi
                && documents[0].descendants().skip(1).any(|node| {
                    node.attributes()
                        .any(|attribute| attribute.name() == "casttotargettypemode")
                })
            {
                return Err(unsupported("target casts are not admitted"));
            }
            if !super::schema::is_xml_document_wrapper(&documents[0], *root) {
                return Err(unsupported(
                    "FileInstance namespace is not a protocol namespace",
                ));
            }
            let input = parse_u32(wrapper.attribute("inpkey"))
                .ok_or_else(|| unsupported("missing filename input port"))?;
            let feed = *feeds
                .get(&input)
                .ok_or_else(|| unsupported("filename input must be connected"))?;
            if feeds.contains_key(&feed) {
                return Err(unsupported(
                    "filename expression output cannot have an incoming feed",
                ));
            }
            filename_declaration(structure, feed)?;
            if wrapper.attribute("outkey").is_some_and(|key| {
                key.parse::<u32>()
                    .ok()
                    .is_none_or(|key| feeds.values().any(|feed| *feed == key))
            }) {
                return Err(unsupported(
                    "connected or malformed filename output ports are not admitted",
                ));
            }
            for key in [input, feed] {
                let declarations = structure
                    .descendants()
                    .filter(|node| node.has_tag_name("entry") || node.has_tag_name("datapoint"))
                    .flat_map(|node| {
                        [
                            node.attribute("key"),
                            node.attribute("inpkey"),
                            node.attribute("outkey"),
                        ]
                    })
                    .filter(|value| parse_u32(*value) == Some(key))
                    .count();
                if declarations != 1 {
                    return Err(unsupported("filename port declarations must be unique"));
                }
            }
            if is_edi {
                inputs.push((input, feed));
            } else {
                outputs.push((input, feed));
            }
        }
        let ([(input, input_feed)], [(output, output_feed)]) =
            (inputs.as_slice(), outputs.as_slice())
        else {
            return Err(unsupported("requires one EDI source and one JSON target"));
        };
        Ok(Self {
            input: *input,
            output: *output,
            input_feed: *input_feed,
            output_feed: *output_feed,
        })
    }

    pub(super) fn retain(
        &self,
        source: &SchemaComponent,
        target: &SchemaComponent,
        builder: &mut GraphBuilder<'_>,
    ) -> Result<(mapping::NodeId, mapping::NodeId), MfdError> {
        if source.format != ComponentFormat::Edi || target.format != ComponentFormat::Json {
            return Err(unsupported(
                "selected endpoints must be an EDI source and JSON target",
            ));
        }
        let mut retain = |feed| {
            builder
                .binding_node(feed, &[])
                .ok_or_else(|| unsupported("cannot retain filename feed"))
        };
        Ok((retain(self.input_feed)?, retain(self.output_feed)?))
    }
}

/// These readers retain data ports, but do not lower the enclosing
/// filename inputs or outputs into acquisition and document-output scopes.
pub(super) fn warn_with_admitted_outputs(
    component: roxmltree::Node<'_, '_>,
    feeds: &BTreeMap<u32, u32>,
    format: &str,
    admitted_outputs: &BTreeSet<u32>,
    warnings: &mut Vec<String>,
) {
    warn_with_admitted_ports(
        component,
        feeds,
        format,
        admitted_outputs,
        &BTreeSet::new(),
        false,
        warnings,
    );
}

pub(super) fn warn_with_admitted_ports(
    component: roxmltree::Node<'_, '_>,
    feeds: &BTreeMap<u32, u32>,
    format: &str,
    admitted_inputs: &BTreeSet<u32>,
    admitted_outputs: &BTreeSet<u32>,
    check_unconnected_dynamic: bool,
    warnings: &mut Vec<String>,
) {
    let name = component.attribute("name").unwrap_or_default();
    let outputs = feeds.values().copied().collect::<BTreeSet<_>>();
    let mut connected = BTreeSet::new();
    let mut malformed = BTreeSet::new();
    let mut any_connected_input = false;
    for data in component
        .children()
        .filter(|node| node.has_tag_name("data"))
    {
        for root in data.children().filter(|node| node.has_tag_name("root")) {
            for wrapper in root.children().filter(|node| {
                node.has_tag_name("entry") && node.attribute("name") == Some("FileInstance")
            }) {
                for (attribute, direction) in [("inpkey", "input"), ("outkey", "output")] {
                    let Some(raw) = wrapper.attribute(attribute) else {
                        continue;
                    };
                    let Some(key) = parse_u32(Some(raw)) else {
                        malformed.insert((direction, raw));
                        continue;
                    };
                    if direction == "input" {
                        if feeds.contains_key(&key) {
                            any_connected_input = true;
                            if !admitted_inputs.contains(&key) {
                                connected.insert((direction, key));
                            }
                        }
                    } else if outputs.contains(&key) && !admitted_outputs.contains(&key) {
                        connected.insert((direction, key));
                    }
                }
            }
        }
    }
    for (direction, raw) in malformed {
        warnings.push(format!(
            "{format} component `{name}` has malformed FileInstance {direction} port `{raw}`; filename-driven documents are unsupported"
        ));
    }
    for (direction, key) in connected {
        warnings.push(format!(
            "{format} component `{name}` has connected FileInstance {direction} port `{key}`; filename-driven documents are unsupported"
        ));
    }
    if check_unconnected_dynamic
        && !any_connected_input
        && component.children().any(|node| {
            node.has_tag_name("properties") && node.attribute("DynamicFilenames") == Some("1")
        })
    {
        warnings.push(format!(
            "{format} component `{name}` declares DynamicFilenames=\"1\" without a connected FileInstance input port; filename-driven documents are unsupported"
        ));
    }
}
