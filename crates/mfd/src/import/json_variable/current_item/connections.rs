//! Saved connection proof for terminal items only. The ordinary reader still
//! selects and normalizes connections as before.

use std::collections::{BTreeMap, BTreeSet};

use roxmltree::Node;

use super::{Edges, Pins};
use crate::import::schema::parse_u32;

const CONTAINER: &str = "terminal item requires exactly one canonical connection container";
const DECLARATION: &str = "terminal item has a noncanonical saved connection declaration";
const MODE: &str = "terminal item proof wire has unsupported or ambiguous connection metadata";
const COPY_ALL: &str = "terminal item proof wire uses Copy-All; a direct connection is required";
const DIRECTION: &str =
    "terminal item connections require one saved output pin and one saved input pin";
const FEEDS: &str =
    "terminal item saved connections must match the imported feeds without duplicates";

#[derive(Clone, Copy)]
enum Mode {
    Direct,
    CopyAll,
    Unproved,
}

#[derive(Default)]
pub(in crate::import::json_variable) struct SavedModes(BTreeMap<u32, Mode>);

impl SavedModes {
    pub(in crate::import::json_variable) fn require_direct(
        &self,
        inputs: &BTreeSet<u32>,
    ) -> Result<(), &'static str> {
        for input in inputs {
            match self.0.get(input) {
                Some(Mode::Direct) => {}
                Some(Mode::CopyAll) => return Err(COPY_ALL),
                Some(Mode::Unproved) | None => return Err(MODE),
            }
        }
        Ok(())
    }
}

pub(super) fn qualify(
    wrapper: Node<'_, '_>,
    structure: Node<'_, '_>,
    feeds: &Edges,
    pins: &Pins<'_, '_>,
) -> Result<SavedModes, &'static str> {
    // Admit one vocabulary at one established location. Mixed declarations
    // are outside this proof, even if normalization treats them as identical.
    let mut containers = wrapper.descendants().filter(|node| {
        node.is_element() && matches!(node.tag_name().name(), "graph" | "connections")
    });
    let container = containers.next().ok_or(CONTAINER)?;
    let modern = container.has_tag_name("graph");
    if containers.next().is_some()
        || structure.parent() != Some(wrapper)
        || !(container.parent() == Some(structure)
            || !modern && container.parent() == Some(wrapper))
    {
        return Err(CONTAINER);
    }
    let range = container.range();
    if wrapper.descendants().any(|node| {
        node.is_element()
            && matches!(
                node.tag_name().name(),
                "vertex" | "vertices" | "edge" | "edges" | "dataconnection"
            )
            && !range.contains(&node.range().start)
    }) {
        return Err(CONTAINER);
    }

    let mut inputs = BTreeSet::new();
    let mut claim = |source, target| {
        if !declares(pins, source, "outkey", "targets")
            || !declares(pins, target, "inpkey", "sources")
        {
            return Err(DIRECTION);
        }
        if feeds.get(&target) != Some(&source) || !inputs.insert(target) {
            return Err(FEEDS);
        }
        Ok(())
    };
    let modes = if modern {
        read_modern(container, &mut claim)?
    } else {
        if !plain(container, &[]) {
            return Err(CONTAINER);
        }
        let mut modes = SavedModes::default();
        for edge in elements(container) {
            if !edge.has_tag_name("edge") || !plain(edge, &["from", "to"]) {
                return Err(DECLARATION);
            }
            let target = key(edge, "to")?;
            claim(key(edge, "from")?, target)?;
            let mode = if elements(edge).next().is_none() {
                Mode::Direct
            } else {
                let data = only_child(edge, "data").ok_or(DECLARATION)?;
                if elements(data).next().is_some() {
                    return Err(DECLARATION);
                }
                connection_mode(data)
            };
            modes.0.insert(target, mode);
        }
        modes
    };
    (inputs.len() == feeds.len()).then_some(modes).ok_or(FEEDS)
}

fn read_modern(
    graph: Node<'_, '_>,
    claim: &mut impl FnMut(u32, u32) -> Result<(), &'static str>,
) -> Result<SavedModes, &'static str> {
    if !plain(graph, &["directed"]) || !matches!(graph.attribute("directed"), None | Some("1")) {
        return Err(CONTAINER);
    }
    let mut vertices = None;
    let mut annotations = None;
    for child in elements(graph) {
        match child.tag_name().name() {
            "vertices" if vertices.is_none() && plain(child, &[]) => vertices = Some(child),
            "edges" if annotations.is_none() && plain(child, &[]) => annotations = Some(child),
            _ => return Err(DECLARATION),
        }
    }
    let mut definitions = BTreeMap::new();
    for edge in annotations.into_iter().flat_map(elements) {
        if !edge.has_tag_name("edge") || !plain(edge, &["edgekey"]) {
            return Err(DECLARATION);
        }
        let data = only_child(edge, "data")
            .filter(|node| plain(*node, &[]))
            .ok_or(DECLARATION)?;
        let connection = only_child(data, "dataconnection").ok_or(DECLARATION)?;
        if elements(connection).next().is_some() {
            return Err(DECLARATION);
        }
        definitions
            .entry(key(edge, "edgekey")?)
            .and_modify(|mode| *mode = Mode::Unproved)
            .or_insert_with(|| connection_mode(connection));
    }

    let mut producers = BTreeSet::new();
    let mut references = BTreeMap::new();
    let mut modes = SavedModes::default();
    for vertex in elements(vertices.ok_or(DECLARATION)?) {
        if !vertex.has_tag_name("vertex") || !plain(vertex, &["vertexkey"]) {
            return Err(DECLARATION);
        }
        let source = key(vertex, "vertexkey")?;
        if !producers.insert(source) {
            return Err(FEEDS);
        }
        let mut children = elements(vertex);
        let edges = children.next().ok_or(DECLARATION)?;
        if !edges.has_tag_name("edges") || !plain(edges, &[]) || children.next().is_some() {
            return Err(DECLARATION);
        }
        for edge in elements(edges) {
            if !edge.has_tag_name("edge")
                || !plain(edge, &["vertexkey", "edgekey"])
                || elements(edge).next().is_some()
            {
                return Err(DECLARATION);
            }
            let target = key(edge, "vertexkey")?;
            claim(source, target)?;
            let mode = match edge.attribute("edgekey") {
                None => Mode::Direct,
                Some(reference) => match parse_u32(Some(reference)) {
                    Some(reference) => {
                        if let Some(previous) = references.insert(reference, target) {
                            modes.0.insert(previous, Mode::Unproved);
                            Mode::Unproved
                        } else {
                            definitions
                                .get(&reference)
                                .copied()
                                .unwrap_or(Mode::Unproved)
                        }
                    }
                    None => Mode::Unproved,
                },
            };
            modes.0.insert(target, mode);
        }
    }
    Ok(modes)
}

fn connection_mode(node: Node<'_, '_>) -> Mode {
    if !plain(node, &["type", "name", "starting_location"])
        || !matches!(node.attribute("starting_location"), None | Some("0"))
    {
        return Mode::Unproved;
    }
    match node.attribute("type") {
        None if node.attribute("name").is_some() => Mode::Direct,
        Some("2") => Mode::CopyAll,
        _ => Mode::Unproved,
    }
}

fn declares(pins: &Pins<'_, '_>, key: u32, entry_attr: &str, point_parent: &str) -> bool {
    pins.get(&key).copied().flatten().is_some_and(|pin| {
        pin.tag_name().namespace().is_none()
            && (pin.has_tag_name("entry") && parse_u32(pin.attribute(entry_attr)) == Some(key)
                || pin.has_tag_name("datapoint")
                    && parse_u32(pin.attribute("key")) == Some(key)
                    && pin.parent().is_some_and(|parent| {
                        parent.has_tag_name(point_parent) && parent.tag_name().namespace().is_none()
                    }))
    })
}

fn key(node: Node<'_, '_>, attribute: &str) -> Result<u32, &'static str> {
    parse_u32(node.attribute(attribute)).ok_or(DECLARATION)
}

fn elements<'doc, 'xml>(node: Node<'doc, 'xml>) -> impl Iterator<Item = Node<'doc, 'xml>> {
    node.children().filter(Node::is_element)
}

fn only_child<'doc, 'xml>(node: Node<'doc, 'xml>, name: &str) -> Option<Node<'doc, 'xml>> {
    let mut children = elements(node);
    let child = children.next()?;
    (child.has_tag_name(name) && children.next().is_none()).then_some(child)
}

fn plain(node: Node<'_, '_>, attributes: &[&str]) -> bool {
    node.tag_name().namespace().is_none()
        && node.attributes().all(|attribute| {
            attribute.namespace().is_none() && attributes.contains(&attribute.name())
        })
        && !node.children().any(|child| {
            child.is_text() && child.text().is_some_and(|text| !text.trim().is_empty())
        })
}

#[cfg(test)]
mod tests {
    use super::super::saved_pins;
    use super::*;
    use crate::import::graph::read_edges;

    const GRAPH: &str = r#"<graph directed="1"><edges/><vertices><vertex vertexkey="10"><edges><edge vertexkey="20"/></edges></vertex></vertices></graph>"#;
    const LEGACY: &str = r#"<connections><edge from="10" to="20"/></connections>"#;

    fn check(local: &str, parent: &str) -> Result<(), &'static str> {
        let text = format!(
            r#"<component><structure><children><entry outkey="10"/><entry inpkey="20" outkey="21"/><entry inpkey="30"/></children>{local}</structure>{parent}</component>"#
        );
        let doc = roxmltree::Document::parse(&text).unwrap();
        let wrapper = doc.root_element();
        let structure = wrapper.first_element_child().unwrap();
        let feeds = read_edges(&structure, Some(&wrapper));
        qualify(wrapper, structure, &feeds, &saved_pins(wrapper))?
            .require_direct(&BTreeSet::from([20]))
    }

    #[test]
    fn accepts_one_direct_connection_layout_at_its_saved_location() {
        assert_eq!(check(GRAPH, ""), Ok(()));
        assert_eq!(check(LEGACY, ""), Ok(()));
        assert_eq!(check("", LEGACY), Ok(()));
        assert_eq!(check("", ""), Err(CONTAINER));
        assert_eq!(check("", GRAPH), Err(CONTAINER));
    }

    #[test]
    fn refuses_additional_containers_and_duplicate_claims() {
        for (local, parent) in [
            (format!("{GRAPH}{GRAPH}"), ""),
            (format!("{LEGACY}{LEGACY}"), ""),
            (GRAPH.to_owned(), LEGACY),
            (LEGACY.to_owned(), LEGACY),
            (String::new(), "<connections/><connections/>"),
            (format!("{GRAPH}<extension>{LEGACY}</extension>"), ""),
        ] {
            assert_eq!(check(&local, parent), Err(CONTAINER));
        }
        let vertices = GRAPH.replace("</vertices>", "</vertices><vertices/>");
        assert_eq!(check(&vertices, ""), Err(DECLARATION));
        let annotations = GRAPH.replace(
            "<edges/>",
            r#"<edges/><edges><edge edgekey="90"><data><dataconnection type="2"/></data></edge></edges>"#,
        );
        assert_eq!(check(&annotations, ""), Err(DECLARATION));
        let claims = LEGACY.replace(
            "</connections>",
            r#"<edge from="10" to="20"/></connections>"#,
        );
        assert_eq!(check(&claims, ""), Err(FEEDS));
    }

    #[test]
    fn refuses_unproved_modes_and_requires_the_exact_pin_directions() {
        let copy = GRAPH.replace(
            "<edges/>",
            r#"<edges><edge edgekey="90"><data><dataconnection type="2"/></data></edge></edges>"#,
        ).replace(r#"<edge vertexkey="20"/>"#, r#"<edge vertexkey="20" edgekey="90"/>"#);
        assert_eq!(check(&copy, ""), Err(COPY_ALL));
        assert_eq!(
            check(&copy.replace(r#"type="2""#, r#"type="99""#), ""),
            Err(MODE)
        );
        let keyed = GRAPH.replace(
            r#"<edge vertexkey="20"/>"#,
            r#"<edge vertexkey="20" edgekey="90"/>"#,
        );
        assert_eq!(check(&keyed, ""), Err(MODE));
        let legacy_copy = LEGACY.replace("/>", r#"><data type="2"/></edge>"#);
        assert_eq!(check(&legacy_copy, ""), Err(COPY_ALL));
        assert_eq!(
            check(
                r#"<connections><edge from="20" to="21"/></connections>"#,
                ""
            ),
            Err(DIRECTION)
        );
    }

    #[test]
    fn resolves_metadata_to_the_exact_proof_wire() {
        let named = r#"<edge edgekey="90"><data><dataconnection name="row source" starting_location="0"/></data></edge>"#;
        let graph = GRAPH
            .replace("<edges/>", &format!("<edges>{named}</edges>"))
            .replace(
                r#"<edge vertexkey="20"/>"#,
                r#"<edge vertexkey="20" edgekey="90"/>"#,
            );
        assert_eq!(check(&graph, ""), Ok(()));
        // Without a type, only a name identifies an ordinary direct wire.
        let bare = r#"<edge edgekey="90"><data><dataconnection/></data></edge>"#;
        assert_eq!(check(&graph.replace(named, bare), ""), Err(MODE));
        assert_eq!(
            check(&graph.replace(named, &format!("{named}{named}")), ""),
            Err(MODE)
        );
        let copy_all = r#"<edge edgekey="91"><data><dataconnection type="2"/></data></edge>"#;
        let disjoint = graph
            .replace(named, &format!("{named}{copy_all}"))
            .replace("</vertices>", r#"<vertex vertexkey="21"><edges><edge vertexkey="30" edgekey="91"/></edges></vertex></vertices>"#);
        assert_eq!(check(&disjoint, ""), Ok(()));
        let shared = disjoint.replace(
            r#"vertexkey="30" edgekey="91""#,
            r#"vertexkey="30" edgekey="90""#,
        );
        assert_eq!(check(&shared, ""), Err(MODE));
    }
}
