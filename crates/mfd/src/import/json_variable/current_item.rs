//! Proof for transparent terminal item variables in ordinary JSON mappings.

use std::collections::{BTreeMap, BTreeSet};

use ir::{SchemaKind, SchemaNode};
use roxmltree::Node;

use self::owned::FramePlan;
use super::is_terminal_item;
use crate::import::presence::{json_non_null, json_property_required};
use crate::import::schema::{
    ComponentFormat, SchemaComponent,
    json_variable::{item_refusal, item_schema, plain_selector},
    schema_node_at,
};

pub(super) mod connections;
mod owned;
pub(in crate::import) use owned::OwnedFrames;

pub(super) type Edges = BTreeMap<u32, u32>;
pub(super) type Pins<'doc, 'xml> = BTreeMap<u32, Option<Node<'doc, 'xml>>>;

/// Prove the pending variables as a unit: one may consume another's output.
/// No provisional component reaches ordinary lowering on a failed proof.
pub(in crate::import) fn prove_terminal_items<'doc, 'xml>(
    wrapper: Node<'doc, 'xml>,
    structure: Node<'doc, 'xml>,
    pending: &[(Node<'doc, 'xml>, SchemaComponent)],
    components: &[SchemaComponent],
    edges: &Edges,
) -> Result<(Vec<SchemaNode>, OwnedFrames), &'static str> {
    let pins = saved_pins(wrapper);
    let modes = connections::qualify(wrapper, structure, edges, &pins)?;
    let proof = Proof {
        pins,
        pending,
        components,
        edges,
    };
    let mut frames = OwnedFrames::default();
    let mut dependencies = BTreeSet::new();
    if let Some(schemas) = pending
        .iter()
        .map(|(raw, component)| proof.variable(*raw, component, &mut frames, &mut dependencies))
        .collect::<Option<Vec<_>>>()
    {
        modes.require_direct(&dependencies)?;
        return Ok((schemas, frames));
    }
    if super::validated_item::is_general_candidate(pending, components, edges, &proof.pins) {
        return super::validated_item::prove(pending, components, edges, &proof.pins, &modes)
            .map(|schemas| (schemas, OwnedFrames::default()));
    }
    Err("terminal item requires an explicit item-object feed and matching JSON target frames")
}

struct Proof<'a, 'doc, 'xml> {
    pins: Pins<'doc, 'xml>,
    pending: &'a [(Node<'doc, 'xml>, SchemaComponent)],
    components: &'a [SchemaComponent],
    edges: &'a Edges,
}

struct ObjectPath {
    reader: usize,
    pin: u32,
    path: Vec<String>,
}

impl<'a, 'doc, 'xml> Proof<'a, 'doc, 'xml> {
    fn pin(&self, key: u32, direction: &str) -> Option<Node<'doc, 'xml>> {
        let node = self.pins.get(&key).copied().flatten()?;
        (node.has_tag_name("entry")
            && node.attribute(direction)?.parse::<u32>().ok()? == key
            && node
                .ancestors()
                .filter(|entry| entry.has_tag_name("entry"))
                .all(plain_entry))
        .then_some(node)
    }

    /// Resolve the physical object and the full path before normalization
    /// loses which wrapper actually declared a pin. Nonterminal variables may
    /// forward a declared descendant of an array item. Pending variables may forward a child
    /// item, but must first prove their own root's type and physical owner.
    fn source_object(
        &self,
        key: u32,
        depth: usize,
        dependencies: &mut BTreeSet<u32>,
    ) -> Option<(&SchemaComponent, ObjectPath)> {
        if depth >= 32 {
            return None;
        }
        let raw = self.pin(key, "outkey")?;
        let component = raw
            .ancestors()
            .find(|node| node.has_tag_name("component"))?;
        let owner = self
            .pending
            .iter()
            .map(|(_, component)| component)
            .chain(self.components)
            .find(|component| component.unambiguous_declared_output(key))?;
        let path = owner.ports.get(&key)?;
        let terminal_root = is_terminal_item(owner) && path.is_empty();
        if !terminal_root {
            if is_terminal_item(owner) {
                object_frames(&item_schema(&owner.schema)?, path)?;
            } else {
                object_frames(&owner.schema, path)?;
            }
        }
        if !owner.is_variable {
            if !ordinary_endpoint(owner)
                || !owner.is_source
                || object_at(endpoint_object(component)?, &owner.schema, path)? != raw
            {
                return None;
            }
            return Some((
                owner,
                ObjectPath {
                    reader: component.range().start,
                    pin: key,
                    path: path.clone(),
                },
            ));
        }
        let (object, input, _) = self.variable_root(component, owner)?;
        if object_at(object, &owner.schema, path)? != raw {
            return None;
        }
        dependencies.insert(input);
        let (reader, mut physical) =
            self.source_object(*self.edges.get(&input)?, depth + 1, dependencies)?;
        let mut incoming = schema_node_at(&reader.schema, &physical.path)?.clone();
        incoming.name.clone_from(&owner.schema.name);
        if incoming != owner.schema {
            return None;
        }
        physical.path.extend_from_slice(path);
        object_frames(&reader.schema, &physical.path)?;
        for (depth, name) in physical.path.iter().enumerate() {
            let parent = schema_node_at(&reader.schema, &physical.path[..depth])?;
            if !parent.child(name)?.repeating && !json_property_required(parent, name) {
                return None;
            }
        }
        Some((reader, physical))
    }

    fn variable_root(
        &self,
        raw: Node<'doc, 'xml>,
        component: &SchemaComponent,
    ) -> Option<(Node<'doc, 'xml>, u32, u32)> {
        let object = variable_object(raw)?;
        let input = object.attribute("inpkey")?.parse::<u32>().ok()?;
        let output = object.attribute("outkey")?.parse::<u32>().ok()?;
        if !component.is_variable
            || component.options.json_schema_unresolved_reference.is_some()
            || !component.unambiguous_declared_input(input)
            || !component.unambiguous_declared_output(output)
            || self.pin(input, "inpkey")? != object
            || self.pin(output, "outkey")? != object
            || !component.ports.get(&input)?.is_empty()
            || !component.ports.get(&output)?.is_empty()
            || component
                .input_keys
                .iter()
                .any(|key| *key != input && self.edges.contains_key(key))
        {
            return None;
        }
        Some((object, input, output))
    }

    fn variable(
        &self,
        raw: Node<'doc, 'xml>,
        variable: &SchemaComponent,
        owned_frames: &mut OwnedFrames,
        dependencies: &mut BTreeSet<u32>,
    ) -> Option<SchemaNode> {
        let (object, _, output) = self.variable_root(raw, variable)?;
        let (reader, physical) = self.source_object(output, 0, dependencies)?;
        let frames = object_frames(&reader.schema, &physical.path)?;
        if frames.last().copied() != Some(physical.path.as_slice()) {
            return None;
        }
        let mut driven = false;
        for (&input, &feed) in self.edges {
            if !variable.output_keys.contains(&feed) {
                continue;
            }
            dependencies.insert(input);
            let consumer = self.pin(input, "inpkey")?;
            self.pin(feed, "outkey")?;
            if let Some((raw_consumer, child)) = self
                .pending
                .iter()
                .find(|(_, candidate)| candidate.input_keys.contains(&input))
            {
                let (_, child_input, child_output) = self.variable_root(*raw_consumer, child)?;
                // A descendant item output may feed the next terminal
                // variable, but never an unproved same-row alias or override.
                if feed == output || child_input != input {
                    return None;
                }
                let (_, child_owner) = self.source_object(child_output, 0, dependencies)?;
                if child_owner.reader != physical.reader
                    || !child_owner.path.starts_with(&physical.path)
                    || child_owner.path == physical.path
                {
                    return None;
                }
                continue;
            }
            let target = self
                .components
                .iter()
                .find(|target| target.input_keys.contains(&input))?;
            if !ordinary_endpoint(target)
                || !target.is_target()
                || !target.unambiguous_declared_input(input)
            {
                return None;
            }
            let target_object = endpoint_object(
                consumer
                    .ancestors()
                    .find(|node| node.has_tag_name("component"))?,
            )?;
            let path = target.ports.get(&input)?;
            let row = if feed == output {
                driven = true;
                path.as_slice()
            } else {
                path.split_last()?.1
            };
            let target_frames = object_frames(&target.schema, row)?;
            if target_frames.last().copied() != Some(row) || target_frames.len() != frames.len() {
                return None;
            }
            for (target_frame, source_frame) in target_frames.into_iter().zip(&frames) {
                if !json_non_null(schema_node_at(&target.schema, target_frame)?) {
                    return None;
                }
                let (driver, driver_feed) = self.driver(target, target_frame)?;
                dependencies.insert(driver);
                let pin = self.pin(driver, "inpkey")?;
                if object_at(target_object, &target.schema, target_frame)? != pin
                    || !consumer.ancestors().any(|ancestor| ancestor == pin)
                {
                    return None;
                }
                let (_, owner) = self.source_object(driver_feed, 0, dependencies)?;
                if owner.reader != physical.reader || owner.path.as_slice() != *source_frame {
                    return None;
                }
                if target_frame == row && driver_feed != output {
                    return None;
                }
                if feed == output {
                    owned_frames.record(
                        target_frame,
                        FramePlan {
                            driver,
                            reader_pin: owner.pin,
                            source: source_frame.to_vec(),
                        },
                    )?;
                }
            }
            // A connected singular object or wrapper on this exact target
            // lineage would supply a second context outside the proved loops.
            for parent in consumer
                .ancestors()
                .skip(1)
                .filter_map(|entry| entry.attribute("inpkey")?.parse::<u32>().ok())
            {
                if self.edges.contains_key(&parent)
                    && target.ports.get(&parent).is_none_or(|path| {
                        !schema_node_at(&target.schema, path).is_some_and(|node| node.repeating)
                    })
                {
                    return None;
                }
            }
            if feed == output {
                owned_frames.bind(row, self.row_bindings(variable, object, target, row)?)?;
            } else if !self
                .row_bindings(variable, object, target, row)?
                .contains_key(path.last()?)
            {
                return None;
            }
        }
        if !driven {
            return None;
        }
        item_schema(&variable.schema)
    }

    fn driver(&self, target: &SchemaComponent, path: &[String]) -> Option<(u32, u32)> {
        let mut drivers = target.ports.iter().filter_map(|(&key, port)| {
            if port.as_slice() != path || !target.input_keys.contains(&key) {
                return None;
            }
            Some((key, *self.edges.get(&key)?))
        });
        let (key, feed) = drivers.next()?;
        (drivers.next().is_none() && target.unambiguous_declared_input(key)).then_some((key, feed))
    }

    fn row_bindings(
        &self,
        variable: &SchemaComponent,
        object: Node<'doc, 'xml>,
        target: &SchemaComponent,
        row: &[String],
    ) -> Option<BTreeMap<String, String>> {
        let (driver, _) = self.driver(target, row)?;
        let driver = self.pin(driver, "inpkey")?;
        if driver.descendants().any(|entry| {
            let key = entry.attribute("inpkey").and_then(|key| key.parse().ok());
            key.is_some_and(|key| {
                self.edges.contains_key(&key) && !target.unambiguous_declared_input(key)
            })
        }) {
            return None;
        }
        let mut scalars = BTreeMap::new();
        for (&input, path) in &target.ports {
            let Some(&feed) = self.edges.get(&input) else {
                continue;
            };
            let Some((name, parent)) = path.split_last() else {
                continue;
            };
            if !target.input_keys.contains(&input) || !parent.starts_with(row) {
                continue;
            }
            if object_frames(&target.schema, parent)?.last().copied() != Some(row) {
                continue; // An independently proved child frame owns these fields.
            }
            let field = schema_node_at(&target.schema, path)?;
            if field.repeating {
                continue; // The nested structural driver is not a scalar binding.
            }
            let [member] = variable.ports.get(&feed)?.as_slice() else {
                return None;
            };
            let source = variable.schema.child(member)?;
            let SchemaKind::Scalar { ty } = &source.kind else {
                return None;
            };
            if parent != row
                || !matches!(field.kind, SchemaKind::Scalar { ty: target_type } if target_type == *ty)
                || source.repeating
                || !variable.json_scalar_port(feed, *ty)
                || !target.json_scalar_port(input, *ty)
                || !target.unambiguous_declared_input(input)
                || !variable.unambiguous_declared_output(feed)
                || self.pin(input, "inpkey")?.parent()? != unique_property(driver, name)?
                || self.pin(feed, "outkey")?.parent()? != unique_property(object, member)?
                || scalars.insert(name.clone(), member.clone()).is_some()
            {
                return None;
            }
        }
        (!scalars.is_empty()).then_some(scalars)
    }
}

fn ordinary_endpoint(component: &SchemaComponent) -> bool {
    component.format == ComponentFormat::Json
        && component.json_schema_authoritative
        && !component.is_variable
        && !component.is_pass_through
        && !component.has_target_node_controls
        && component.dynamic_json.is_none()
        && component.options.external_source.is_none()
        && !component.options.json_lines
        && component.options.json5_interchange_dependency.is_none()
}

fn object_frames<'a>(schema: &SchemaNode, path: &'a [String]) -> Option<Vec<&'a [String]>> {
    let mut frames = Vec::new();
    for depth in 0..=path.len() {
        let prefix = &path[..depth];
        let node = schema_node_at(schema, prefix)?;
        if !matches!(node.kind, SchemaKind::Group { .. })
            || (!node.repeating && !json_non_null(node))
            || !node.alternatives().is_empty()
            || node.recursive_ref.is_some()
            || node.json_array_wrapper
            || node.json_tuple.is_some()
        {
            return None;
        }
        if node.repeating {
            if prefix.is_empty() || item_refusal(node).is_some() || node.item_count_range.is_some()
            {
                return None;
            }
            frames.push(prefix);
        }
    }
    Some(frames)
}

/// Keep every saved declaration (including skipped components) in the
/// uniqueness check. Ambiguous keys cannot establish even one direction.
fn saved_pins<'doc, 'xml>(wrapper: Node<'doc, 'xml>) -> Pins<'doc, 'xml> {
    let mut pins = BTreeMap::new();
    for node in wrapper.descendants().filter(Node::is_element) {
        for attribute in node.attributes().filter(|attribute| {
            matches!(attribute.name(), "inpkey" | "outkey")
                || attribute.name() == "key" && node.has_tag_name("datapoint")
        }) {
            if let Ok(key) = attribute.value().parse() {
                pins.entry(key)
                    .and_modify(|pin| *pin = None)
                    .or_insert(Some(node));
            }
        }
    }
    pins
}

fn plain_entry(entry: Node<'_, '_>) -> bool {
    entry.tag_name().namespace().is_none()
        && matches!(
            entry.attribute("type"),
            None | Some("json-property" | "json-item")
        )
        && !(entry.attribute("type").is_none()
            && matches!(
                entry.attribute("name"),
                Some("compute-when" | "parent-context")
            ))
        && entry.attributes().all(|attr| {
            attr.namespace().is_none()
                && matches!(attr.name(), "name" | "type" | "inpkey" | "outkey")
        })
}

/// The normal reader removes wrapper roles. Rewalk a proved object path
/// through the saved tree so a second branch with the same normalized
/// property name cannot act as its structural pin.
fn object_at<'doc, 'xml>(
    mut object: Node<'doc, 'xml>,
    mut schema: &SchemaNode,
    path: &[String],
) -> Option<Node<'doc, 'xml>> {
    for name in path {
        let property = unique_property(object, name)?;
        schema = schema.child(name)?;
        object = if schema.repeating {
            let array = only_entry(property, "array", None)?;
            let item = only_entry(array, "item", Some("json-item"))?;
            only_entry(item, "object", None)?
        } else {
            only_entry(property, "object", None)?
        };
    }
    Some(object)
}

fn unique_property<'doc, 'xml>(object: Node<'doc, 'xml>, name: &str) -> Option<Node<'doc, 'xml>> {
    let mut properties = object.children().filter(|child| {
        child.has_tag_name("entry")
            && child.attribute("type") == Some("json-property")
            && child.attribute("name") == Some(name)
    });
    let property = properties.next()?;
    (properties.next().is_none()).then_some(property)
}

fn only_entry<'doc, 'xml>(
    owner: Node<'doc, 'xml>,
    name: &str,
    role: Option<&str>,
) -> Option<Node<'doc, 'xml>> {
    let mut children = owner.children().filter(Node::is_element);
    let entry = children.next()?;
    (children.next().is_none()
        && entry.has_tag_name("entry")
        && entry.attribute("name") == Some(name)
        && entry.attribute("type") == role)
        .then_some(entry)
}

fn endpoint_object<'doc, 'xml>(component: Node<'doc, 'xml>) -> Option<Node<'doc, 'xml>> {
    let data = crate::import::child_element(component, "data")?;
    let root = crate::import::child_element(data, "root")?;
    let instance = only_entry(root, "FileInstance", None)?;
    let document = only_entry(instance, "document", None)?;
    let root = only_entry(document, "root", None)?;
    only_entry(root, "object", None)
}

fn variable_object<'doc, 'xml>(component: Node<'doc, 'xml>) -> Option<Node<'doc, 'xml>> {
    let data = crate::import::child_element(component, "data")?;
    let [root, parameter, json] =
        ["root", "parameter", "json"].map(|name| crate::import::child_element(data, name));
    let (root, parameter, json) = (root?, parameter?, json?);
    let selection = crate::import::child_element(parameter, "root")?;
    if component.attribute("library") != Some("json")
        || component.attribute("kind") != Some("31")
        || component.children().filter(Node::is_element).count() != 1
        || data.children().filter(Node::is_element).count() != 3
        || data.attributes().len() != 0
        || root.attributes().len() != 0
        || parameter.attribute("usageKind") != Some("variable")
        || parameter.attributes().len() != 1
        || parameter.children().filter(Node::is_element).count() != 1
        || !plain_selector(selection)
        || json.attributes().len() != 1
        || json.attribute("schema").is_none()
        || json.children().any(|node| node.is_element())
        || root
            .descendants()
            .filter(Node::is_element)
            .any(|entry| entry != root && (!entry.has_tag_name("entry") || !plain_entry(entry)))
    {
        return None;
    }
    let document = only_entry(root, "document", None)?;
    if document.attributes().len() != 1 {
        return None;
    }
    only_entry(document, "object", None)
}
