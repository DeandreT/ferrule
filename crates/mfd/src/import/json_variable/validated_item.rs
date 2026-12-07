//! Validation for general terminal JSON item variables (filtered, windowed,
//! grouped, contextual, chained, and explicitly identity-wired item views).

use std::collections::{BTreeMap, BTreeSet};

use ir::{JsonNullability, SchemaKind, SchemaNode};
use roxmltree::Node;

use super::current_item::{Edges, Pins, connections::SavedModes};
use crate::import::schema::{
    ComponentFormat, JsonArrayRole, SchemaComponent,
    json_variable::{item_schema, plain_selector, protocol_namespace_matches},
    parse_u32, schema_node_at,
};

const INVALID_STRUCTURE: &str = "terminal item has an unsupported component declaration";
const MISSING_FEED: &str = "terminal item requires one explicit item-object input feed";
const ARRAY_CONTAINER: &str = "terminal item cannot be fed by a raw array container port";
const UNSUPPORTED_FEED: &str = "terminal item feed must originate from a declared JSON item object";
const SCHEMA_MISMATCH: &str = "terminal item schema does not match its upstream item object";
const DESCENDANT_OVERRIDE: &str =
    "terminal item descendant inputs must match the upstream item fields";
const MAX_FEED_DEPTH: usize = 32;

/// Returns `true` when the pending terminal items go beyond the direct
/// transparent JSON-source-to-JSON-target `OwnedFrames` subset.
pub(super) fn is_general_candidate<'doc, 'xml>(
    pending: &[(Node<'doc, 'xml>, SchemaComponent)],
    components: &[SchemaComponent],
    edges: &Edges,
    pins: &Pins<'doc, 'xml>,
) -> bool {
    pending.iter().any(|(raw, variable)| {
        if variable.schema.item_count_range.is_some() {
            return true;
        }
        let root_input =
            root_object_entry(*raw).and_then(|object| parse_u32(object.attribute("inpkey")));
        if let Some(root_input) = root_input {
            if variable.ports.iter().any(|(&key, _)| {
                key != root_input && variable.input_keys.contains(&key) && edges.contains_key(&key)
            }) {
                return true;
            }
            if let Some(&feed) = edges.get(&root_input)
                && let Some(pin) = pins.get(&feed).copied().flatten()
            {
                if pin
                    .ancestors()
                    .find(|node| node.has_tag_name("component"))
                    .is_some_and(is_supported_core_sequence_control)
                {
                    return true;
                }
                if components.iter().any(|component| {
                    component.is_variable
                        && component.schema.repeating
                        && component.output_keys.contains(&feed)
                }) {
                    return true;
                }
            }
        }
        edges.iter().any(|(&dst, &src)| {
            if !variable.output_keys.contains(&src) {
                return false;
            }
            if pending
                .iter()
                .any(|(_, candidate)| candidate.input_keys.contains(&dst))
            {
                return false;
            }
            if let Some(pin) = pins.get(&dst).copied().flatten()
                && pin
                    .ancestors()
                    .find(|node| node.has_tag_name("component"))
                    .is_some_and(|component| component.attribute("library") == Some("core"))
            {
                return true;
            }
            let Some(consumer) = components
                .iter()
                .find(|component| component.input_keys.contains(&dst))
            else {
                return false;
            };
            if consumer.format != ComponentFormat::Json || consumer.is_variable {
                return true;
            }
            consumer.ports.get(&dst).is_some_and(|path| {
                !(1..=path.len()).any(|depth| {
                    schema_node_at(&consumer.schema, &path[..depth])
                        .is_some_and(|node| node.repeating)
                })
            })
        })
    })
}

pub(super) fn prove<'doc, 'xml>(
    pending: &[(Node<'doc, 'xml>, SchemaComponent)],
    components: &[SchemaComponent],
    edges: &Edges,
    pins: &Pins<'doc, 'xml>,
    modes: &SavedModes,
) -> Result<Vec<SchemaNode>, &'static str> {
    let mut outgoing: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (&dst, &src) in edges {
        outgoing.entry(src).or_default().push(dst);
    }
    let mut validator = Validator {
        pending,
        components,
        edges,
        outgoing,
        pins,
        dependencies: BTreeSet::new(),
        proved: vec![None; pending.len()],
        active: BTreeSet::new(),
    };
    for index in 0..pending.len() {
        validator.prove_pending(index)?;
    }
    modes.require_direct(&validator.dependencies)?;
    validator
        .proved
        .into_iter()
        .collect::<Option<Vec<_>>>()
        .ok_or(INVALID_STRUCTURE)
}

struct Validator<'a, 'doc, 'xml> {
    pending: &'a [(Node<'doc, 'xml>, SchemaComponent)],
    components: &'a [SchemaComponent],
    edges: &'a Edges,
    outgoing: BTreeMap<u32, Vec<u32>>,
    pins: &'a Pins<'doc, 'xml>,
    dependencies: BTreeSet<u32>,
    proved: Vec<Option<SchemaNode>>,
    active: BTreeSet<usize>,
}

struct UpstreamItem<'a> {
    unique_source: Option<(usize, &'a SchemaComponent, Vec<String>)>,
    item_schema: SchemaNode,
}

impl<'a, 'doc, 'xml> Validator<'a, 'doc, 'xml> {
    fn prove_pending(&mut self, index: usize) -> Result<(), &'static str> {
        if self.proved[index].is_some() {
            return Ok(());
        }
        if !self.active.insert(index) {
            return Err(UNSUPPORTED_FEED);
        }
        let result = self.prove_pending_inner(index);
        self.active.remove(&index);
        self.proved[index] = Some(result?);
        Ok(())
    }

    fn prove_pending_inner(&mut self, index: usize) -> Result<SchemaNode, &'static str> {
        let (raw, variable) = &self.pending[index];
        let root_input = self.validate_root(*raw, variable)?;
        self.dependencies.insert(root_input);
        let root_feed = *self.edges.get(&root_input).ok_or(MISSING_FEED)?;
        let upstream = self.resolve_upstream_item(root_feed, 0, &mut BTreeSet::new())?;
        if !compatible_item_schema(&upstream.item_schema, &variable.schema) {
            return Err(SCHEMA_MISMATCH);
        }

        let mut descendant_inputs: Vec<(u32, &[String])> = Vec::new();
        for &key in &variable.input_keys {
            if key == root_input || !self.edges.contains_key(&key) {
                continue;
            }
            let path = variable
                .ports
                .get(&key)
                .map(Vec::as_slice)
                .ok_or(DESCENDANT_OVERRIDE)?;
            descendant_inputs.push((key, path));
        }

        for (&dst, &src) in self.edges {
            if !variable.output_keys.contains(&src) {
                continue;
            }
            self.dependencies.insert(dst);
            if self.components.iter().any(|component| {
                component.input_keys.contains(&dst)
                    && component.format == ComponentFormat::Json
                    && component.options.json_lines
            }) {
                return Err(UNSUPPORTED_FEED);
            }
        }

        if descendant_inputs.is_empty() {
            return item_schema(&variable.schema).ok_or(INVALID_STRUCTURE);
        }

        // Explicitly field-wired terminal items must copy every connected
        // descendant field 1:1 from the exact same upstream item. Lower as a
        // non-repeating item when the root either carries no sequence control
        // or drives repeating target loops that enclose every target consumer
        // of its descendant outputs; otherwise keep `repeating = true` so
        // ordinary lowering never bypasses a root control through a descendant
        // wire.
        let (owner_start, owner, base_path) = upstream.unique_source.ok_or(DESCENDANT_OVERRIDE)?;
        for (desc_key, rel_path) in descendant_inputs {
            if rel_path.is_empty() || !variable.unambiguous_declared_input(desc_key) {
                return Err(DESCENDANT_OVERRIDE);
            }
            self.dependencies.insert(desc_key);
            let desc_pin = self
                .pins
                .get(&desc_key)
                .copied()
                .flatten()
                .ok_or(DESCENDANT_OVERRIDE)?;
            let src_key = *self.edges.get(&desc_key).ok_or(DESCENDANT_OVERRIDE)?;
            let src_pin = self
                .pins
                .get(&src_key)
                .copied()
                .flatten()
                .ok_or(DESCENDANT_OVERRIDE)?;
            let src_component = src_pin
                .ancestors()
                .find(|node| node.has_tag_name("component"))
                .ok_or(DESCENDANT_OVERRIDE)?;
            if !src_pin.has_tag_name("entry")
                || src_component.range().start != owner_start
                || !owner.unambiguous_declared_output(src_key)
            {
                return Err(DESCENDANT_OVERRIDE);
            }
            let mut expected_path = base_path.clone();
            expected_path.extend_from_slice(rel_path);
            if owner.ports.get(&src_key).map(Vec::as_slice) != Some(expected_path.as_slice())
                || src_pin.attribute("name") != desc_pin.attribute("name")
                || src_pin.attribute("type") != desc_pin.attribute("type")
            {
                return Err(DESCENDANT_OVERRIDE);
            }
        }
        if self.identity_item_lowers_transparently(*raw, variable, root_feed) {
            return item_schema(&variable.schema).ok_or(INVALID_STRUCTURE);
        }
        Ok(variable.schema.clone())
    }

    fn identity_item_lowers_transparently(
        &self,
        raw: Node<'doc, 'xml>,
        variable: &SchemaComponent,
        root_feed: u32,
    ) -> bool {
        // Direct entry-to-entry identity views introduce no local sequence
        // control; any upstream variable control keeps its own guard.
        if self
            .pins
            .get(&root_feed)
            .copied()
            .flatten()
            .is_some_and(|pin| pin.has_tag_name("entry"))
        {
            return true;
        }
        if !self.root_feed_uses_only_iteration_controls(root_feed) {
            return false;
        }
        let Some(root_output) =
            root_object_entry(raw).and_then(|object| parse_u32(object.attribute("outkey")))
        else {
            return false;
        };
        let mut driven_target_pins = Vec::new();
        for &dst in self.outgoing.get(&root_output).into_iter().flatten() {
            let Some(dst_pin) = self.pins.get(&dst).copied().flatten() else {
                return false;
            };
            let Some(dst_comp) = dst_pin
                .ancestors()
                .find(|node| node.has_tag_name("component"))
            else {
                return false;
            };
            if dst_pin.has_tag_name("entry") {
                let mut matches = self
                    .components
                    .iter()
                    .filter(|candidate| candidate.unambiguous_declared_input(dst));
                let (Some(target), None) = (matches.next(), matches.next()) else {
                    return false;
                };
                if !target.is_target() || target.is_variable {
                    return false;
                }
                let Some(path) = target.ports.get(&dst) else {
                    return false;
                };
                if !schema_node_at(&target.schema, path).is_some_and(|node| {
                    node.repeating && matches!(node.kind, SchemaKind::Group { .. })
                }) {
                    return false;
                }
                driven_target_pins.push(dst_pin);
            } else if dst_pin.has_tag_name("datapoint")
                && dst_comp.attribute("library") == Some("core")
                && dst_comp.attribute("kind") == Some("5")
                && matches!(
                    dst_comp.attribute("name"),
                    Some("count" | "sum" | "min" | "max" | "avg" | "string-join")
                )
            {
                // Aggregates on `root_output` read the controlled root feed directly.
            } else {
                return false;
            }
        }
        if driven_target_pins.is_empty() {
            return false;
        }

        let mut queue: Vec<u32> = Vec::new();
        for &out in &variable.output_keys {
            if out == root_output {
                continue;
            }
            if let Some(targets) = self.outgoing.get(&out) {
                queue.extend(targets.iter().copied());
            }
        }
        let mut visited = BTreeSet::new();
        while let Some(dst) = queue.pop() {
            if visited.len() >= 4096 {
                return false;
            }
            if !visited.insert(dst) {
                continue;
            }
            let Some(dst_pin) = self.pins.get(&dst).copied().flatten() else {
                return false;
            };
            let Some(dst_comp) = dst_pin
                .ancestors()
                .find(|node| node.has_tag_name("component"))
            else {
                return false;
            };
            if dst_pin.has_tag_name("entry") {
                if let Some(target) = self
                    .components
                    .iter()
                    .find(|candidate| candidate.input_keys.contains(&dst))
                {
                    if !target.is_target() || target.is_variable {
                        return false;
                    }
                    let enclosed = driven_target_pins.iter().any(|&owner| {
                        dst_pin != owner && dst_pin.ancestors().any(|ancestor| ancestor == owner)
                    });
                    if !enclosed {
                        return false;
                    }
                    continue;
                }
                if let Some((_, next_var)) = self
                    .pending
                    .iter()
                    .find(|(_, candidate)| candidate.input_keys.contains(&dst))
                {
                    for &out in &next_var.output_keys {
                        if let Some(targets) = self.outgoing.get(&out) {
                            queue.extend(targets.iter().copied());
                        }
                    }
                    continue;
                }
                return false;
            }
            if dst_pin.has_tag_name("datapoint") {
                if dst_comp.attribute("library") == Some("core")
                    && dst_comp.attribute("kind") == Some("18")
                {
                    // Exception lowering inspects enclosing terminal-item root feeds directly.
                    continue;
                }
                if matches!(
                    dst_comp.attribute("kind"),
                    Some("2" | "3" | "4" | "5" | "23")
                ) {
                    if let Some(targets_el) = dst_comp
                        .children()
                        .find(|child| child.has_tag_name("targets"))
                    {
                        for dp in targets_el
                            .children()
                            .filter(|child| child.has_tag_name("datapoint"))
                        {
                            if let Some(out_key) = parse_u32(dp.attribute("key"))
                                && let Some(nexts) = self.outgoing.get(&out_key)
                            {
                                queue.extend(nexts.iter().copied());
                            }
                        }
                    }
                    continue;
                }
            }
            return false;
        }
        true
    }

    fn root_feed_uses_only_iteration_controls(&self, mut feed: u32) -> bool {
        let mut seen = BTreeSet::new();
        for _ in 0..MAX_FEED_DEPTH {
            if !seen.insert(feed) {
                return false;
            }
            let Some(pin) = self.pins.get(&feed).copied().flatten() else {
                return false;
            };
            if pin.has_tag_name("entry") {
                return true;
            }
            if !pin.has_tag_name("datapoint") {
                return false;
            }
            let Some(comp) = pin.ancestors().find(|node| node.has_tag_name("component")) else {
                return false;
            };
            if comp.attribute("library") != Some("core") {
                return false;
            }
            let supported = matches!(
                (comp.attribute("kind"), comp.attribute("name")),
                (Some("3"), Some("filter"))
                    | (
                        Some("5"),
                        Some(
                            "first-items"
                                | "skip-first-items"
                                | "last-items"
                                | "items-from-till"
                                | "sort"
                                | "group-by"
                                | "group-adjacent"
                                | "group-starting-with"
                                | "group-ending-with"
                                | "group-into-blocks"
                        )
                    )
            );
            if !supported {
                return false;
            }
            let Some(seq_in) = source_datapoint_key(comp, "0") else {
                return false;
            };
            let Some(&upstream) = self.edges.get(&seq_in) else {
                return false;
            };
            feed = upstream;
        }
        false
    }

    fn validate_root(
        &self,
        raw: Node<'doc, 'xml>,
        component: &SchemaComponent,
    ) -> Result<u32, &'static str> {
        if raw.attribute("library") != Some("json")
            || raw.attribute("kind") != Some("31")
            || !component.is_variable
            || component.options.json_schema_unresolved_reference.is_some()
            || component.options.json_lines
            || component.options.json5_interchange_dependency.is_some()
        {
            return Err(INVALID_STRUCTURE);
        }
        let mut data = None;
        for child in raw.children().filter(Node::is_element) {
            if child.tag_name().namespace().is_some() {
                return Err(INVALID_STRUCTURE);
            }
            match child.tag_name().name() {
                "data" if data.is_none() => data = Some(child),
                "properties" | "view" | "description" => {}
                _ => return Err(INVALID_STRUCTURE),
            }
        }
        let data = data.ok_or(INVALID_STRUCTURE)?;
        if data.attributes().len() != 0 {
            return Err(INVALID_STRUCTURE);
        }
        let (mut root, mut parameter, mut json, mut comment_count) = (None, None, None, 0usize);
        for child in data.children().filter(Node::is_element) {
            if child.tag_name().namespace().is_some() {
                return Err(INVALID_STRUCTURE);
            }
            match child.tag_name().name() {
                "root" if root.is_none() => root = Some(child),
                "parameter" if parameter.is_none() => parameter = Some(child),
                "json" if json.is_none() => json = Some(child),
                "comment" if comment_count == 0 => comment_count += 1,
                _ => return Err(INVALID_STRUCTURE),
            }
        }
        let (root, parameter, json) = (
            root.ok_or(INVALID_STRUCTURE)?,
            parameter.ok_or(INVALID_STRUCTURE)?,
            json.ok_or(INVALID_STRUCTURE)?,
        );
        if !root
            .attributes()
            .all(|attr| attr.namespace().is_none() && attr.name() == "scrollposition")
            || parameter.attribute("usageKind") != Some("variable")
            || parameter.attributes().len() != 1
            || parameter.children().filter(Node::is_element).count() != 1
            || json.attribute("schema").is_none()
            || !json
                .attributes()
                .all(|attr| attr.namespace().is_none() && attr.name() == "schema")
            || json.children().any(|node| node.is_element())
        {
            return Err(INVALID_STRUCTURE);
        }
        let selection = crate::import::child_element(parameter, "root").ok_or(INVALID_STRUCTURE)?;
        if !plain_selector(selection) {
            return Err(INVALID_STRUCTURE);
        }

        let mut header_count = 0usize;
        let mut document = None;
        for child in root.children().filter(Node::is_element) {
            if child.tag_name().namespace().is_some() {
                return Err(INVALID_STRUCTURE);
            }
            match child.tag_name().name() {
                "header" if header_count == 0 => {
                    validate_header(child)?;
                    header_count += 1;
                }
                "entry" if document.is_none() && child.attribute("name") == Some("document") => {
                    document = Some(child);
                }
                _ => return Err(INVALID_STRUCTURE),
            }
        }
        let document = document.ok_or(INVALID_STRUCTURE)?;
        if document.attribute("inpkey").is_some()
            || document.attribute("outkey").is_some()
            || !valid_variable_entry(root, document)
        {
            return Err(INVALID_STRUCTURE);
        }
        let mut doc_children = document.children().filter(Node::is_element);
        let object = doc_children.next().ok_or(INVALID_STRUCTURE)?;
        if doc_children.next().is_some()
            || !object.has_tag_name("entry")
            || object.attribute("name") != Some("object")
            || object.attribute("type").is_some()
        {
            return Err(INVALID_STRUCTURE);
        }
        if object
            .descendants()
            .filter(Node::is_element)
            .any(|entry| !entry.has_tag_name("entry") || !valid_variable_entry(root, entry))
        {
            return Err(INVALID_STRUCTURE);
        }

        let root_input = parse_u32(object.attribute("inpkey")).ok_or(MISSING_FEED)?;
        if !component.unambiguous_declared_input(root_input)
            || !component.ports.get(&root_input).is_some_and(Vec::is_empty)
            || self.pins.get(&root_input).copied().flatten() != Some(object)
            || !self.edges.contains_key(&root_input)
        {
            return Err(MISSING_FEED);
        }
        if component.ports.iter().any(|(&key, path)| {
            key != root_input
                && path.is_empty()
                && component.input_keys.contains(&key)
                && self.edges.contains_key(&key)
        }) {
            return Err(MISSING_FEED);
        }
        if let Some(raw_output) = object.attribute("outkey") {
            let root_output = parse_u32(Some(raw_output)).ok_or(INVALID_STRUCTURE)?;
            if !component.unambiguous_declared_output(root_output)
                || !component.ports.get(&root_output).is_some_and(Vec::is_empty)
                || self.pins.get(&root_output).copied().flatten() != Some(object)
            {
                return Err(INVALID_STRUCTURE);
            }
        }
        Ok(root_input)
    }

    fn resolve_upstream_item(
        &mut self,
        feed: u32,
        depth: usize,
        active_feeds: &mut BTreeSet<u32>,
    ) -> Result<UpstreamItem<'a>, &'static str> {
        if depth >= MAX_FEED_DEPTH || !active_feeds.insert(feed) {
            return Err(UNSUPPORTED_FEED);
        }
        let result = self.resolve_upstream_item_inner(feed, depth, active_feeds);
        active_feeds.remove(&feed);
        result
    }

    fn resolve_upstream_item_inner(
        &mut self,
        feed: u32,
        depth: usize,
        active_feeds: &mut BTreeSet<u32>,
    ) -> Result<UpstreamItem<'a>, &'static str> {
        let raw_pin = self
            .pins
            .get(&feed)
            .copied()
            .flatten()
            .ok_or(UNSUPPORTED_FEED)?;
        let component = raw_pin
            .ancestors()
            .find(|node| node.has_tag_name("component"))
            .ok_or(UNSUPPORTED_FEED)?;

        if raw_pin.has_tag_name("entry") {
            if parse_u32(raw_pin.attribute("outkey")) != Some(feed) {
                return Err(UNSUPPORTED_FEED);
            }
            let pending_matches: Vec<(usize, &'a SchemaComponent)> = self
                .pending
                .iter()
                .enumerate()
                .filter_map(|(idx, (_, candidate))| {
                    candidate
                        .unambiguous_declared_output(feed)
                        .then_some((idx, candidate))
                })
                .collect();
            let component_matches: Vec<&'a SchemaComponent> = self
                .components
                .iter()
                .filter(|candidate| candidate.unambiguous_declared_output(feed))
                .collect();
            let (pending_index, owner) =
                match (pending_matches.as_slice(), component_matches.as_slice()) {
                    ([(idx, owner)], []) => (Some(*idx), *owner),
                    ([], [owner]) => (None, *owner),
                    _ => return Err(UNSUPPORTED_FEED),
                };
            if owner.format != ComponentFormat::Json
                || owner.options.json_lines
                || owner.options.json_schema_unresolved_reference.is_some()
            {
                return Err(UNSUPPORTED_FEED);
            }
            if raw_pin.attribute("name") == Some("array")
                || owner.json_array_role(feed) == Some(JsonArrayRole::Array)
            {
                return Err(ARRAY_CONTAINER);
            }
            let owner_path = owner.ports.get(&feed).ok_or(UNSUPPORTED_FEED)?;
            if let Some(pending_idx) = pending_index {
                self.prove_pending(pending_idx)?;
                if owner_path.is_empty() {
                    if raw_pin.attribute("name") != Some("object")
                        || raw_pin.attribute("type").is_some()
                    {
                        return Err(UNSUPPORTED_FEED);
                    }
                    return Ok(UpstreamItem {
                        unique_source: Some((component.range().start, owner, Vec::new())),
                        item_schema: owner.schema.clone(),
                    });
                }
            }
            if !matches!(
                owner.json_array_role(feed),
                Some(JsonArrayRole::ItemObject | JsonArrayRole::Item)
            ) {
                return Err(UNSUPPORTED_FEED);
            }
            let node = schema_node_at(&owner.schema, owner_path).ok_or(UNSUPPORTED_FEED)?;
            if !valid_item_array_schema(node) {
                return Err(UNSUPPORTED_FEED);
            }
            return Ok(UpstreamItem {
                unique_source: Some((component.range().start, owner, owner_path.clone())),
                item_schema: node.clone(),
            });
        }

        if !raw_pin.has_tag_name("datapoint")
            || !raw_pin
                .parent()
                .is_some_and(|parent| parent.has_tag_name("targets"))
            || component.attribute("library") != Some("core")
        {
            return Err(UNSUPPORTED_FEED);
        }

        match (component.attribute("kind"), component.attribute("name")) {
            (Some("3"), Some("filter")) => {
                if !matches!(raw_pin.attribute("pos"), Some("0" | "1")) {
                    return Err(UNSUPPORTED_FEED);
                }
                let seq_in = source_datapoint_key(component, "0").ok_or(UNSUPPORTED_FEED)?;
                let pred_in = source_datapoint_key(component, "1").ok_or(UNSUPPORTED_FEED)?;
                if !self.edges.contains_key(&pred_in) {
                    return Err(UNSUPPORTED_FEED);
                }
                let upstream_feed = *self.edges.get(&seq_in).ok_or(UNSUPPORTED_FEED)?;
                self.dependencies.insert(seq_in);
                self.dependencies.insert(pred_in);
                self.resolve_upstream_item(upstream_feed, depth + 1, active_feeds)
            }
            (
                Some("5"),
                Some(
                    "first-items"
                    | "skip-first-items"
                    | "last-items"
                    | "items-from-till"
                    | "sort"
                    | "group-by"
                    | "group-adjacent"
                    | "group-starting-with"
                    | "group-ending-with"
                    | "group-into-blocks",
                ),
            ) => {
                if raw_pin.attribute("pos") != Some("0") {
                    return Err(UNSUPPORTED_FEED);
                }
                let seq_in = source_datapoint_key(component, "0").ok_or(UNSUPPORTED_FEED)?;
                let upstream_feed = *self.edges.get(&seq_in).ok_or(UNSUPPORTED_FEED)?;
                self.dependencies.insert(seq_in);
                self.resolve_upstream_item(upstream_feed, depth + 1, active_feeds)
            }
            (Some("4"), Some("if-else")) => {
                if raw_pin.attribute("pos") != Some("0") {
                    return Err(UNSUPPORTED_FEED);
                }
                let cond_in = source_datapoint_key(component, "0").ok_or(UNSUPPORTED_FEED)?;
                if !self.edges.contains_key(&cond_in) {
                    return Err(UNSUPPORTED_FEED);
                }
                self.dependencies.insert(cond_in);
                let branches: Vec<(u32, u32)> = component
                    .children()
                    .find(|child| child.has_tag_name("sources"))
                    .into_iter()
                    .flat_map(|sources| sources.children().filter(|n| n.has_tag_name("datapoint")))
                    .filter_map(|dp| {
                        let pos = dp.attribute("pos")?.parse::<usize>().ok()?;
                        if pos == 0 {
                            return None;
                        }
                        let key = parse_u32(dp.attribute("key"))?;
                        let feed = *self.edges.get(&key)?;
                        Some((key, feed))
                    })
                    .collect();
                if branches.is_empty() {
                    return Err(UNSUPPORTED_FEED);
                }
                let mut merged: Option<UpstreamItem<'a>> = None;
                for (branch_in, branch_feed) in branches {
                    self.dependencies.insert(branch_in);
                    let branch =
                        self.resolve_upstream_item(branch_feed, depth + 1, active_feeds)?;
                    match &mut merged {
                        None => merged = Some(branch),
                        Some(existing) => {
                            if !compatible_item_schema(&existing.item_schema, &branch.item_schema) {
                                return Err(SCHEMA_MISMATCH);
                            }
                            let same_origin = match (&existing.unique_source, &branch.unique_source)
                            {
                                (Some((a_start, _, a_path)), Some((b_start, _, b_path))) => {
                                    a_start == b_start && a_path == b_path
                                }
                                _ => false,
                            };
                            if !same_origin {
                                existing.unique_source = None;
                            }
                        }
                    }
                }
                merged.ok_or(UNSUPPORTED_FEED)
            }
            _ => Err(UNSUPPORTED_FEED),
        }
    }
}

fn is_supported_core_sequence_control(component: Node<'_, '_>) -> bool {
    component.attribute("library") == Some("core")
        && matches!(
            (component.attribute("kind"), component.attribute("name")),
            (Some("3"), Some("filter"))
                | (Some("4"), Some("if-else"))
                | (
                    Some("5"),
                    Some(
                        "first-items"
                            | "skip-first-items"
                            | "last-items"
                            | "items-from-till"
                            | "sort"
                            | "group-by"
                            | "group-adjacent"
                            | "group-starting-with"
                            | "group-ending-with"
                            | "group-into-blocks"
                    )
                )
        )
}

fn root_object_entry<'doc, 'xml>(component: Node<'doc, 'xml>) -> Option<Node<'doc, 'xml>> {
    let data = crate::import::child_element(component, "data")?;
    let root = crate::import::child_element(data, "root")?;
    let document = root
        .children()
        .find(|child| child.has_tag_name("entry") && child.attribute("name") == Some("document"))?;
    document
        .children()
        .find(|child| child.has_tag_name("entry") && child.attribute("name") == Some("object"))
}

fn source_datapoint_key(component: Node<'_, '_>, pos: &str) -> Option<u32> {
    let sources = component
        .children()
        .find(|child| child.has_tag_name("sources"))?;
    let dp = sources
        .children()
        .find(|child| child.has_tag_name("datapoint") && child.attribute("pos") == Some(pos))?;
    parse_u32(dp.attribute("key"))
}

fn validate_header(header: Node<'_, '_>) -> Result<(), &'static str> {
    if header.attributes().len() != 0 {
        return Err(INVALID_STRUCTURE);
    }
    let children: Vec<_> = header.children().filter(Node::is_element).collect();
    let [namespaces] = children.as_slice() else {
        return Err(INVALID_STRUCTURE);
    };
    if !namespaces.has_tag_name("namespaces")
        || namespaces.tag_name().namespace().is_some()
        || namespaces.attributes().len() != 0
    {
        return Err(INVALID_STRUCTURE);
    }
    for ns in namespaces.children().filter(Node::is_element) {
        if !ns.has_tag_name("namespace")
            || ns.tag_name().namespace().is_some()
            || ns.children().any(|node| node.is_element())
            || !ns
                .attributes()
                .all(|attr| attr.namespace().is_none() && attr.name() == "uid")
        {
            return Err(INVALID_STRUCTURE);
        }
    }
    Ok(())
}

fn valid_variable_entry(root: Node<'_, '_>, entry: Node<'_, '_>) -> bool {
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
        && protocol_namespace_matches(root, entry)
        && entry.attributes().all(|attr| {
            attr.namespace().is_none()
                && match attr.name() {
                    "name" | "type" | "inpkey" | "outkey" | "ns" => true,
                    "expanded" => matches!(attr.value(), "0" | "1"),
                    "casttotargettypemode" => attr.value() == "cast-in-subtree",
                    _ => false,
                }
        })
}

fn valid_item_array_schema(node: &SchemaNode) -> bool {
    node.repeating
        && matches!(node.kind, SchemaKind::Group { .. })
        && !node.json_array_wrapper
        && node.json_tuple.is_none()
        && node.alternatives().is_empty()
        && node.recursive_ref.is_none()
        && matches!(
            node.effective_json_nullability(),
            Ok(JsonNullability::Array { .. })
        )
}

fn compatible_item_schema(upstream: &SchemaNode, variable: &SchemaNode) -> bool {
    let normalize = |node: &SchemaNode| {
        let mut copy = node.clone();
        copy.name.clear();
        copy.repeating = false;
        copy.item_count_range = None;
        copy.container_nullable = false;
        copy
    };
    normalize(upstream) == normalize(variable)
}
