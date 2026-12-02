use std::collections::{BTreeMap, BTreeSet};

use roxmltree::Node;

use crate::import::schema::parse_u32;

const LAYOUT: &str =
    "saved connections require one canonical layout or matching graph and connections layouts";
pub(super) const CLAIMS: &str = "saved connection claims are incomplete or ambiguous";
pub(super) const MODE: &str =
    "saved edges disagree about the feed or Copy-All mode, or have unsupported metadata";

/// A discovery view only. Scan before choosing containers so a declaration in
/// an ignored container can still make the constructor reachable for refusal.
#[derive(Default)]
pub(super) struct Claims {
    feeds: BTreeMap<u32, BTreeSet<Option<u32>>>,
    outputs: BTreeSet<u32>,
}

impl Claims {
    pub(super) fn read(structure: Node<'_, '_>) -> Self {
        let mut claims = Self::default();
        if let Some(wrapper) = structure.parent() {
            for node in wrapper.descendants().filter(Node::is_element) {
                if node.attribute("outkey").is_some() {
                    claims.outputs.extend(key(node, "outkey"));
                } else if node.has_tag_name("datapoint")
                    && node
                        .parent()
                        .is_some_and(|node| node.has_tag_name("targets"))
                {
                    claims.outputs.extend(key(node, "key"));
                }
                if !node.has_tag_name("edge") {
                    continue;
                }
                let (input, output) = if node.attribute("to").is_some() {
                    (key(node, "to"), key(node, "from"))
                } else {
                    (
                        key(node, "vertexkey"),
                        node.ancestors()
                            .find(|parent| parent.has_tag_name("vertex"))
                            .and_then(|vertex| key(vertex, "vertexkey")),
                    )
                };
                if let Some(input) = input {
                    claims.feeds.entry(input).or_default().insert(output);
                }
            }
        }
        claims
    }

    pub(super) fn connected(&self, input: u32) -> bool {
        self.feeds.contains_key(&input)
    }

    pub(super) fn outputs(&self, input: u32) -> impl Iterator<Item = u32> + '_ {
        self.feeds
            .get(&input)
            .into_iter()
            .flatten()
            .filter_map(|output| *output)
    }

    pub(super) fn incomplete(&self, input: u32) -> bool {
        self.feeds.get(&input).is_some_and(|outputs| {
            outputs
                .iter()
                .any(|output| output.is_none_or(|key| !self.outputs.contains(&key)))
        })
    }
}

pub(super) struct Design<'doc, 'xml> {
    pins: BTreeMap<u32, Option<Node<'doc, 'xml>>>,
    edges: Wires,
    children: Node<'doc, 'xml>,
}

impl<'doc, 'xml> Design<'doc, 'xml> {
    pub(super) fn read(
        structure: Node<'doc, 'xml>,
        feeds: &BTreeMap<u32, u32>,
        copies: &BTreeSet<u32>,
    ) -> Result<Self, &'static str> {
        let wrapper = structure.parent().ok_or(LAYOUT)?;
        let children = one_child(structure, "children").ok_or(LAYOUT)?;
        if one_child(wrapper, "structure") != Some(structure) {
            return Err(LAYOUT);
        }
        let mut edges = edges(structure, wrapper)?;
        for (input, (output, mode)) in &mut edges {
            if feeds.get(input) != Some(&*output)
                || (*mode).is_some_and(|copy| copies.contains(input) != copy)
            {
                *mode = None;
            }
        }
        let mut pins = BTreeMap::new();
        // Include declarations the schema readers omit, as well as function pins.
        for node in structure.document().root_element().descendants() {
            for attribute in node.attributes().filter(|attribute| {
                matches!(attribute.name(), "inpkey" | "outkey")
                    || node.has_tag_name("datapoint") && attribute.name() == "key"
            }) {
                if let Ok(key) = attribute.value().parse::<u32>() {
                    pins.entry(key)
                        .and_modify(|pin| *pin = None)
                        .or_insert(Some(node));
                }
            }
        }
        Ok(Self {
            pins,
            edges,
            children,
        })
    }

    pub(super) fn edge(&self, input: u32, copy: bool) -> Option<u32> {
        let (output, saved_copy) = self.wire(input).ok()?;
        (saved_copy == copy).then_some(output)
    }

    pub(super) fn wire(&self, input: u32) -> Result<(u32, bool), &'static str> {
        match self.edges.get(&input) {
            Some(&(output, Some(copy))) => Ok((output, copy)),
            Some(_) => Err(MODE),
            None => Err(CLAIMS),
        }
    }

    pub(super) fn entry(&self, key: u32, direction: &str) -> Option<Node<'doc, 'xml>> {
        let entry = self.pins.get(&key).copied().flatten()?;
        if parse_u32(entry.attribute(direction)) != Some(key) {
            return None;
        }
        self.component(entry)?;
        for entry in entry
            .ancestors()
            .take_while(|node| node.has_tag_name("entry"))
        {
            let name = entry.attribute("name")?;
            if !attributes(
                entry,
                &["name", "type", "inpkey", "outkey", "ns", "expanded"],
            ) || entry
                .parent()?
                .children()
                .filter(|other| {
                    other.has_tag_name("entry") && other.attribute("name") == Some(name)
                })
                .count()
                != 1
            {
                return None;
            }
        }
        entry.has_tag_name("entry").then_some(entry)
    }

    pub(super) fn component(&self, node: Node<'doc, 'xml>) -> Option<Node<'doc, 'xml>> {
        let component = node
            .ancestors()
            .find(|parent| parent.has_tag_name("component"))?;
        (component.parent() == Some(self.children) && component.tag_name().namespace().is_none())
            .then_some(component)
    }

    pub(super) fn literal(&self, key: u32) -> bool {
        self.pins.get(&key).copied().flatten().is_some_and(|pin| {
            pin.has_tag_name("datapoint")
                && pin
                    .parent()
                    .is_some_and(|parent| parent.has_tag_name("targets"))
                && self.component(pin).is_some_and(|component| {
                    component.attribute("library") == Some("core")
                        && component.attribute("kind") == Some("2")
                        && component.attribute("name") == Some("constant")
                })
        })
    }
}

pub(super) fn attributes(node: Node<'_, '_>, allowed: &[&str]) -> bool {
    node.tag_name().namespace().is_none()
        && node
            .attributes()
            .all(|attribute| attribute.namespace().is_none() && allowed.contains(&attribute.name()))
        && !node.children().any(|child| {
            child.is_text() && child.text().is_some_and(|text| !text.trim().is_empty())
        })
}

pub(super) fn named<'doc, 'xml>(
    node: Node<'doc, 'xml>,
    name: &'static str,
) -> impl Iterator<Item = Node<'doc, 'xml>> {
    node.children()
        .filter(move |child| child.has_tag_name(name))
}

pub(super) fn one_child<'doc, 'xml>(
    node: Node<'doc, 'xml>,
    name: &'static str,
) -> Option<Node<'doc, 'xml>> {
    let mut children = named(node, name);
    let first = children.next()?;
    children.next().is_none().then_some(first)
}

fn sole_element<'doc, 'xml>(
    node: Node<'doc, 'xml>,
    name: &'static str,
) -> Option<Node<'doc, 'xml>> {
    let child = one_child(node, name)?;
    (node.children().filter(Node::is_element).count() == 1).then_some(child)
}

fn no_elements(node: Node<'_, '_>) -> bool {
    !node.children().any(|child| child.is_element())
}

fn key(node: Node<'_, '_>, name: &str) -> Option<u32> {
    parse_u32(node.attribute(name))
}

// None is an unresolved mode, not a missing edge. It blocks only a proof
// that actually uses this input. A descriptive name changes neither mode.
type Wires = BTreeMap<u32, (u32, Option<bool>)>;

fn record(
    edges: &mut Wires,
    input: u32,
    output: u32,
    mode: Option<bool>,
) -> Result<(), &'static str> {
    if edges.insert(input, (output, mode)).is_some() {
        return Err(CLAIMS);
    }
    Ok(())
}

fn edges(structure: Node<'_, '_>, wrapper: Node<'_, '_>) -> Result<Wires, &'static str> {
    let mut legacy = None;
    let mut modern = None;
    for node in wrapper.descendants().filter(Node::is_element) {
        match node.tag_name().name() {
            "connections"
                if legacy.is_none()
                    && (node.parent() == Some(structure) || node.parent() == Some(wrapper))
                    && attributes(node, &[]) =>
            {
                legacy = Some(node)
            }
            "graph"
                if modern.is_none()
                    && node.parent() == Some(structure)
                    && attributes(node, &["directed"])
                    && matches!(node.attribute("directed"), None | Some("1")) =>
            {
                modern = Some(node)
            }
            "connections" | "graph" => return Err(LAYOUT),
            _ => {}
        }
    }
    // Extra structural records, including those inside annotation payloads,
    // are not part of either vocabulary. Do not confuse modes with structure.
    if wrapper.descendants().filter(Node::is_element).any(|node| {
        matches!(
            node.tag_name().name(),
            "vertex" | "vertices" | "edge" | "edges"
        ) && !structural_record(node, legacy, modern)
    }) {
        return Err(LAYOUT);
    }
    match (legacy, modern) {
        (None, None) => Err(LAYOUT),
        (Some(connections), None) => read_connections(connections),
        (None, Some(graph)) => read_graph(graph),
        (Some(connections), Some(graph)) => {
            let mut legacy = read_connections(connections)?;
            let modern = read_graph(graph)?;
            if legacy.len() != modern.len() {
                return Err(CLAIMS);
            }
            for (input, (output, mode)) in &mut legacy {
                let &(other_output, other_mode) = modern.get(input).ok_or(CLAIMS)?;
                if *output != other_output {
                    return Err(CLAIMS);
                }
                if *mode != other_mode {
                    *mode = None;
                }
            }
            Ok(legacy)
        }
    }
}

fn structural_record<'doc, 'xml>(
    node: Node<'doc, 'xml>,
    legacy: Option<Node<'doc, 'xml>>,
    modern: Option<Node<'doc, 'xml>>,
) -> bool {
    let mut path = Vec::new();
    for ancestor in node.ancestors().take(5) {
        if Some(ancestor) == legacy {
            return path == ["edge"];
        }
        if Some(ancestor) == modern {
            return matches!(
                path.as_slice(),
                ["vertices"]
                    | ["vertex", "vertices"]
                    | ["edges"]
                    | ["edge", "edges"]
                    | ["edges", "vertex", "vertices"]
                    | ["edge", "edges", "vertex", "vertices"]
            );
        }
        path.push(ancestor.tag_name().name());
    }
    false
}

fn read_connections(connections: Node<'_, '_>) -> Result<Wires, &'static str> {
    let mut wires = Wires::new();
    for edge in connections.children().filter(Node::is_element) {
        if !edge.has_tag_name("edge") || edge.tag_name().namespace().is_some() {
            return Err(CLAIMS);
        }
        let mode = if !attributes(edge, &["from", "to"]) {
            None
        } else if no_elements(edge) {
            Some(false)
        } else {
            sole_element(edge, "data").and_then(connection_mode)
        };
        record(
            &mut wires,
            key(edge, "to").ok_or(CLAIMS)?,
            key(edge, "from").ok_or(CLAIMS)?,
            mode,
        )?;
    }
    Ok(wires)
}

fn connection_mode(node: Node<'_, '_>) -> Option<bool> {
    if !no_elements(node)
        || !attributes(node, &["type", "name", "starting_location"])
        || !matches!(node.attribute("starting_location"), None | Some("0"))
    {
        return None;
    }
    match node.attribute("type") {
        Some("2") => Some(true),
        None if node.attribute("name").is_some() => Some(false),
        _ => None,
    }
}

fn read_graph(graph: Node<'_, '_>) -> Result<Wires, &'static str> {
    let mut vertices = None;
    let mut definitions = None;
    for node in graph.children().filter(Node::is_element) {
        match node.tag_name().name() {
            "vertices" if vertices.is_none() && attributes(node, &[]) => vertices = Some(node),
            "edges" if definitions.is_none() && attributes(node, &[]) => definitions = Some(node),
            _ => return Err(LAYOUT),
        }
    }
    let mut modes = BTreeMap::new();
    for edge in definitions
        .into_iter()
        .flat_map(|node| node.children().filter(Node::is_element))
    {
        if !edge.has_tag_name("edge") || edge.tag_name().namespace().is_some() {
            return Err(CLAIMS);
        }
        let mode = attributes(edge, &["edgekey"])
            .then(|| sole_element(edge, "data"))
            .flatten()
            .filter(|data| attributes(*data, &[]))
            .and_then(|data| sole_element(data, "dataconnection"))
            .and_then(connection_mode);
        modes
            .entry(key(edge, "edgekey").ok_or(CLAIMS)?)
            .and_modify(|mode| *mode = None)
            .or_insert(mode);
    }
    let mut wires = Wires::new();
    let mut references = BTreeMap::new();
    for vertex in vertices.ok_or(LAYOUT)?.children().filter(Node::is_element) {
        if !vertex.has_tag_name("vertex") || !attributes(vertex, &["vertexkey"]) {
            return Err(CLAIMS);
        }
        let source = key(vertex, "vertexkey").ok_or(CLAIMS)?;
        if no_elements(vertex) {
            continue;
        }
        let edges = sole_element(vertex, "edges")
            .filter(|node| attributes(*node, &[]))
            .ok_or(LAYOUT)?;
        for edge in edges.children().filter(Node::is_element) {
            if !edge.has_tag_name("edge") || edge.tag_name().namespace().is_some() {
                return Err(CLAIMS);
            }
            let target = key(edge, "vertexkey").ok_or(CLAIMS)?;
            let mode = match edge.attribute("edgekey") {
                None => Some(false),
                Some(reference) => match parse_u32(Some(reference)) {
                    Some(reference) => {
                        if let Some(previous) = references.insert(reference, target) {
                            if let Some(previous) = wires.get_mut(&previous) {
                                previous.1 = None;
                            }
                            None
                        } else {
                            modes.get(&reference).copied().unwrap_or(Some(false))
                        }
                    }
                    None => None,
                },
            };
            let mode =
                mode.filter(|_| attributes(edge, &["vertexkey", "edgekey"]) && no_elements(edge));
            record(&mut wires, target, source, mode)?;
        }
    }
    Ok(wires)
}
