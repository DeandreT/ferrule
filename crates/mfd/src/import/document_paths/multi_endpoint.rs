use std::collections::{BTreeMap, BTreeSet};

use ir::Value;
use mapping::{Graph, Node, NodeId};
use roxmltree::Node as XmlNode;

use super::{
    check_edi_messages, closed_leaf, endpoint_properties, transport_text,
    unqualified_transport_element,
};
use crate::import::{
    csv_document::protocol_namespace_header,
    function::{
        FnComponent, aggregate_op, is_db_where, is_distinct_values, is_filter, is_group_adjacent,
        is_group_ending_with, is_group_into_blocks, is_group_starting_with, is_sequence_window,
        is_sort,
    },
    graph::GraphBuilder,
    schema::{SchemaComponent, is_xml_document_wrapper, parse_u32, schema_node_at},
    udf::Call as UdfCall,
};

pub(in crate::import) struct Candidate<'doc, 'input> {
    pub(in crate::import) schema_index: usize,
    pub(in crate::import) component: XmlNode<'doc, 'input>,
    pub(in crate::import) is_edi: bool,
    pub(in crate::import) unconsumed_edi_selection: Option<String>,
}

struct SourceSlot {
    inpkey: u32,
    feed: u32,
    outkey_rewritten: Option<u32>,
    deferred_to_dynamic_path: bool,
}

struct TargetSlot {
    inpkey: u32,
    feed: u32,
}

struct RawEndpoint {
    inpkey: Option<(u32, u32)>,
    outkey: Option<u32>,
}

pub(in crate::import) struct MultiEndpointPlan {
    source_slots: Vec<Option<SourceSlot>>,
    target_slots: Vec<Option<TargetSlot>>,
    source_filenames: Vec<Option<NodeId>>,
    target_filenames: Vec<Option<NodeId>>,
    admitted_inputs: BTreeSet<u32>,
    admitted_outputs: BTreeSet<u32>,
    rewrites: BTreeMap<u32, u32>,
}

impl MultiEndpointPlan {
    #[inline(never)]
    pub(in crate::import) fn empty(source_count: usize, target_count: usize) -> Box<Self> {
        Box::new(Self {
            source_slots: (0..source_count).map(|_| None).collect(),
            target_slots: (0..target_count).map(|_| None).collect(),
            source_filenames: vec![None; source_count],
            target_filenames: vec![None; target_count],
            admitted_inputs: BTreeSet::new(),
            admitted_outputs: BTreeSet::new(),
            rewrites: BTreeMap::new(),
        })
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(in crate::import) fn prepare(
        structure: XmlNode<'_, '_>,
        candidates: &[Candidate<'_, '_>],
        schema_components: &[SchemaComponent],
        sources: &[&SchemaComponent],
        connected_targets: &[&SchemaComponent],
        fn_components: &[FnComponent],
        udf_calls: &[UdfCall],
        feeds: &BTreeMap<u32, u32>,
        edges_complete: bool,
        has_conflicts: bool,
    ) -> Box<Self> {
        let mut plan = Self::empty(sources.len(), connected_targets.len());
        if !edges_complete || has_conflicts {
            return plan;
        }
        let connected_outputs: BTreeSet<u32> = feeds.values().copied().collect();
        let mut raw_sources: Vec<Option<RawEndpoint>> = (0..sources.len()).map(|_| None).collect();
        let mut raw_targets: Vec<Option<RawEndpoint>> =
            (0..connected_targets.len()).map(|_| None).collect();

        for candidate in candidates {
            let Some(sc) = schema_components.get(candidate.schema_index) else {
                continue;
            };
            let Some(raw) = inspect_raw_endpoint(
                structure,
                candidate.component,
                candidate.is_edi,
                candidate.unconsumed_edi_selection.as_deref(),
                feeds,
                &connected_outputs,
            ) else {
                continue;
            };
            if let Some(index) = sources.iter().position(|source| std::ptr::eq(*source, sc)) {
                raw_sources[index] = Some(raw);
            } else if let Some(index) = connected_targets
                .iter()
                .position(|target| std::ptr::eq(*target, sc))
            {
                raw_targets[index] = Some(raw);
            }
        }

        let target_inpkeys: BTreeSet<u32> = raw_targets
            .iter()
            .flatten()
            .filter_map(|raw| raw.inpkey.map(|(inpkey, _)| inpkey))
            .collect();

        for (index, raw) in raw_targets.into_iter().enumerate() {
            if let Some(RawEndpoint {
                inpkey: Some((inpkey, feed)),
                ..
            }) = raw
            {
                plan.target_slots[index] = Some(TargetSlot { inpkey, feed });
            }
        }

        let consumers_by_feed = build_consumer_index(feeds);
        for (index, raw) in raw_sources.into_iter().enumerate() {
            let Some(RawEndpoint {
                inpkey: Some((inpkey, feed)),
                outkey,
            }) = raw
            else {
                continue;
            };
            let mut outkey_rewritten = None;
            if let Some(outkey) = outkey
                && !feed_reads_source_body(feed, sources, fn_components, udf_calls, feeds)
                && let Some(rewrites) = plan_source_outkey_rewrites(
                    outkey,
                    feed,
                    &consumers_by_feed,
                    feeds,
                    fn_components,
                    udf_calls,
                    connected_targets,
                    &target_inpkeys,
                )
            {
                plan.rewrites.extend(rewrites);
                outkey_rewritten = Some(outkey);
            }
            plan.source_slots[index] = Some(SourceSlot {
                inpkey,
                feed,
                outkey_rewritten,
                deferred_to_dynamic_path: false,
            });
        }

        // Apply any source-outkey rewrites that directly target a target
        // FileInstance input port so `lower_target_filenames` lowers the
        // rewritten feed rather than the raw `FileInstance.outkey` or `group-by`
        // key output pin.
        for slot in plan.target_slots.iter_mut().flatten() {
            if let Some(&rewritten) = plan.rewrites.get(&slot.inpkey) {
                slot.feed = rewritten;
            }
        }

        plan
    }

    #[inline(never)]
    pub(in crate::import) fn rewritten_feeds(
        &self,
        edge_from: &BTreeMap<u32, u32>,
    ) -> Option<BTreeMap<u32, u32>> {
        if self.rewrites.is_empty() {
            return None;
        }
        let mut feeds = edge_from.clone();
        for (&dst, &src) in &self.rewrites {
            feeds.insert(dst, src);
        }
        Some(feeds)
    }

    #[inline(never)]
    pub(in crate::import) fn lower_source_filenames(&mut self, builder: &mut GraphBuilder<'_>) {
        for (index, slot) in self.source_slots.iter_mut().enumerate() {
            let Some(slot) = slot.as_mut() else {
                continue;
            };
            // Extra sources driven by a repeating primary-source collection keep
            // their per-item `NamedSource.dynamic_path` lowering.
            if index >= 1 && builder.computed_iteration_source(slot.feed).is_some() {
                slot.deferred_to_dynamic_path = true;
                continue;
            }
            let mut candidate = builder.clone();
            let warnings_before = candidate.warnings.len();
            let lowered = candidate.binding_node_at_anchor(slot.feed, &[], &[]);
            let Some(node) = lowered.filter(|node| {
                candidate.warnings.len() == warnings_before
                    && is_valid_endpoint_expr(&candidate.graph, *node, true)
            }) else {
                continue;
            };
            *builder = candidate;
            self.source_filenames[index] = Some(node);
            self.admitted_inputs.insert(slot.inpkey);
            if let Some(outkey) = slot.outkey_rewritten {
                self.admitted_outputs.insert(outkey);
            }
        }
    }

    pub(in crate::import) fn handles_extra_source(&self, index: usize) -> bool {
        self.source_filenames
            .get(index)
            .copied()
            .flatten()
            .is_some()
    }

    pub(in crate::import) fn mark_dynamic_extra_source_admitted(&mut self, index: usize) {
        if let Some(Some(slot)) = self.source_slots.get(index)
            && slot.deferred_to_dynamic_path
        {
            self.admitted_inputs.insert(slot.inpkey);
            if let Some(outkey) = slot.outkey_rewritten {
                self.admitted_outputs.insert(outkey);
            }
        }
    }

    #[inline(never)]
    pub(in crate::import) fn lower_target_filenames(
        &mut self,
        primary_produces_documents: bool,
        extra_targets: &mut [mapping::NamedTarget],
        builder: &mut GraphBuilder<'_>,
    ) {
        let produces_documents = std::iter::once(primary_produces_documents)
            .chain(
                extra_targets
                    .iter()
                    .map(|extra| extra.root.produces_documents()),
            )
            .collect::<Vec<_>>();
        for (index, slot) in self.target_slots.iter().enumerate() {
            let Some(slot) = slot.as_ref() else {
                continue;
            };
            if produces_documents.get(index).copied().unwrap_or(false) {
                continue;
            }
            let mut candidate = builder.clone();
            let warnings_before = candidate.warnings.len();
            let lowered = candidate.binding_node_at_anchor(slot.feed, &[], &[]);
            let Some(node) = lowered.filter(|node| {
                candidate.warnings.len() == warnings_before
                    && is_valid_endpoint_expr(&candidate.graph, *node, false)
            }) else {
                continue;
            };
            *builder = candidate;
            self.target_filenames[index] = Some(node);
            self.admitted_inputs.insert(slot.inpkey);
        }
        for (index, extra) in extra_targets.iter_mut().enumerate() {
            if let Some(node) = self.target_filename(index + 1) {
                extra.options.endpoint_filename = Some(node);
                extra.path = None;
            }
        }
    }

    #[inline(never)]
    pub(in crate::import) fn warn_unadmitted_ports(
        &self,
        candidates: &[Candidate<'_, '_>],
        feeds: &BTreeMap<u32, u32>,
        warnings: &mut Vec<String>,
    ) {
        for candidate in candidates {
            super::warn_with_admitted_ports(
                candidate.component,
                feeds,
                if candidate.is_edi { "EDI" } else { "JSON" },
                &self.admitted_inputs,
                &self.admitted_outputs,
                true,
                warnings,
            );
        }
    }

    pub(in crate::import) fn source_filename(&self, index: usize) -> Option<NodeId> {
        self.source_filenames.get(index).copied().flatten()
    }

    pub(in crate::import) fn target_filename(&self, index: usize) -> Option<NodeId> {
        self.target_filenames.get(index).copied().flatten()
    }
}

fn key_declarations(structure: XmlNode<'_, '_>, key: u32) -> usize {
    structure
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
        .count()
}

fn check_multi_endpoint_edi_settings(node: XmlNode<'_, '_>) -> bool {
    if transport_text(node) || node.children().any(|child| child.is_pi()) {
        return false;
    }
    let attrs_ok = node.attributes().all(|attribute| {
        attribute.namespace().is_none()
            && matches!(
                attribute.name(),
                "unpackedformat"
                    | "autocompletedata"
                    | "terminatewithlinefeed"
                    | "interchangecontrolversionnumber"
                    | "requestacknowledgement"
                    | "syntaxversionnumber"
                    | "controllingagency"
                    | "syntaxlevel"
                    | "writeuna"
                    | "isidoc"
                    | "usexml"
                    | "releasecharacter"
                    | "escapepreceding"
            )
    });
    if !attrs_ok {
        return false;
    }
    let mut separators = 0usize;
    let mut validation = 0usize;
    for child in node.children().filter(XmlNode::is_element) {
        if !unqualified_transport_element(child) {
            return false;
        }
        match child.tag_name().name() {
            "separators" => {
                separators += 1;
                if separators > 1
                    || !closed_leaf(child)
                    || child
                        .attributes()
                        .any(|attribute| attribute.namespace().is_some())
                {
                    return false;
                }
            }
            "validation" => {
                validation += 1;
                if validation > 1
                    || child.attributes().len() != 0
                    || transport_text(child)
                    || child.children().any(|node| node.is_pi())
                    || child.children().filter(XmlNode::is_element).any(|case| {
                        !unqualified_transport_element(case)
                            || !case.has_tag_name("case")
                            || !closed_leaf(case)
                            || case.attribute("kind").is_none_or(str::is_empty)
                            || case.attribute("action").is_none_or(str::is_empty)
                            || case.attributes().any(|attribute| {
                                attribute.namespace().is_some()
                                    || !matches!(attribute.name(), "kind" | "action")
                            })
                    })
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

fn check_multi_endpoint_edi_transport(
    text: XmlNode<'_, '_>,
    unconsumed_edi_selection: Option<&str>,
) -> bool {
    if unconsumed_edi_selection.is_some() {
        return false;
    }
    let is_x12 = text.attribute("kind") == Some("EDIX12");
    if let Some(encoding) = text.attribute("encoding")
        && !(encoding == "1000" || (is_x12 && encoding == "1"))
    {
        return false;
    }
    if let Some(byteorder) = text.attribute("byteorder")
        && byteorder != "1"
    {
        return false;
    }
    if let Some(bom) = text.attribute("byteordermark")
        && bom != "0"
    {
        return false;
    }
    let mut settings = 0usize;
    let mut messages = 0usize;
    for child in text.children().filter(XmlNode::is_element) {
        if !unqualified_transport_element(child) {
            return false;
        }
        match child.tag_name().name() {
            "settings" => {
                settings += 1;
                if settings > 1 || !check_multi_endpoint_edi_settings(child) {
                    return false;
                }
            }
            "messages" => {
                messages += 1;
                if messages > 1 || check_edi_messages(text, child).is_err() {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

fn inspect_raw_endpoint(
    structure: XmlNode<'_, '_>,
    component: XmlNode<'_, '_>,
    is_edi: bool,
    unconsumed_edi_selection: Option<&str>,
    feeds: &BTreeMap<u32, u32>,
    connected_outputs: &BTreeSet<u32>,
) -> Option<RawEndpoint> {
    if component.attribute("kind") != Some(if is_edi { "16" } else { "31" }) {
        return None;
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
        return None;
    }
    let data = component
        .children()
        .filter(|node| node.has_tag_name("data"))
        .collect::<Vec<_>>();
    let [data] = data.as_slice() else {
        return None;
    };
    if data.attributes().len() != 0
        || transport_text(*data)
        || data.children().any(|node| node.is_pi())
    {
        return None;
    }
    let formats = data
        .children()
        .filter(|node| node.has_tag_name(if is_edi { "text" } else { "json" }))
        .collect::<Vec<_>>();
    let [format] = formats.as_slice() else {
        return None;
    };
    if !unqualified_transport_element(*format)
        || transport_text(*format)
        || format.children().any(|node| node.is_pi())
        || data
            .children()
            .any(|node| node.is_element() && node != *format && !node.has_tag_name("root"))
    {
        return None;
    }
    if is_edi {
        if format.attributes().any(|attribute| {
            attribute.namespace().is_some()
                || !matches!(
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
        }) || !check_multi_endpoint_edi_transport(*format, unconsumed_edi_selection)
        {
            return None;
        }
    } else if format.attributes().any(|attribute| {
        attribute.namespace().is_some()
            || !matches!(
                attribute.name(),
                "schema" | "inputinstance" | "outputinstance"
            )
    }) || format.children().any(|node| node.is_element())
    {
        return None;
    }

    let roots = data
        .children()
        .filter(|node| node.has_tag_name("root"))
        .collect::<Vec<_>>();
    let [root] = roots.as_slice() else {
        return None;
    };
    if root.attributes().any(|attribute| {
        attribute.namespace().is_some()
            || attribute.name() != "scrollposition"
            || parse_u32(Some(attribute.value())).is_none()
    }) || root
        .children()
        .filter(|node| node.has_tag_name("header"))
        .count()
        > 1
    {
        return None;
    }
    let entries = root
        .children()
        .filter(XmlNode::is_element)
        .filter(|node| !protocol_namespace_header(*node))
        .collect::<Vec<_>>();
    let [wrapper] = entries.as_slice() else {
        return None;
    };
    if !wrapper.has_tag_name("entry")
        || !unqualified_transport_element(*wrapper)
        || wrapper.attribute("name") != Some("FileInstance")
        || wrapper.attributes().any(|attribute| {
            attribute.namespace().is_some()
                || !matches!(
                    attribute.name(),
                    "name" | "ns" | "inpkey" | "outkey" | "expanded"
                )
        })
    {
        return None;
    }

    let mut seen_roles = BTreeSet::new();
    let files = wrapper
        .children()
        .filter(|node| node.has_tag_name("file"))
        .collect::<Vec<_>>();
    if files.len() > 2
        || files.iter().any(|file| {
            let role = file.attribute("role");
            !matches!(role, Some("inputinstance" | "outputinstance"))
                || !seen_roles.insert(role.unwrap_or_default())
                || file.attribute("name").is_none()
                || file.attributes().any(|attribute| {
                    attribute.namespace().is_some() || !matches!(attribute.name(), "role" | "name")
                })
                || file.children().any(|node| node.is_element())
        })
    {
        return None;
    }

    let documents = wrapper
        .children()
        .filter(XmlNode::is_element)
        .filter(|node| !node.has_tag_name("file"))
        .collect::<Vec<_>>();
    let [document] = documents.as_slice() else {
        return None;
    };
    if !document.has_tag_name("entry")
        || document.attribute("name") != Some("document")
        || !is_xml_document_wrapper(document, *root)
    {
        return None;
    }
    if document.attributes().any(|attribute| {
        attribute.namespace().is_some()
            || !(matches!(
                attribute.name(),
                "name" | "ns" | "expanded" | "inpkey" | "outkey"
            ) || (!is_edi
                && attribute.name() == "casttotargettypemode"
                && attribute.value() == "cast-in-subtree"))
    }) {
        return None;
    }
    if !is_edi
        && document.descendants().skip(1).any(|node| {
            node.attributes()
                .any(|attribute| attribute.name() == "casttotargettypemode")
        })
    {
        return None;
    }

    let inpkey = match wrapper.attribute("inpkey") {
        Some(raw) => {
            let key = raw.parse::<u32>().ok()?;
            if key_declarations(structure, key) != 1 {
                return None;
            }
            feeds.get(&key).copied().map(|feed| (key, feed))
        }
        None => None,
    };
    let outkey = match wrapper.attribute("outkey") {
        Some(raw) => {
            let key = raw.parse::<u32>().ok()?;
            if key_declarations(structure, key) != 1 {
                return None;
            }
            connected_outputs.contains(&key).then_some(key)
        }
        None => None,
    };

    if inpkey.is_none() && outkey.is_none() {
        return None;
    }
    Some(RawEndpoint { inpkey, outkey })
}

fn build_consumer_index(feeds: &BTreeMap<u32, u32>) -> BTreeMap<u32, Vec<u32>> {
    let mut consumers: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (&input, &output) in feeds {
        consumers.entry(output).or_default().push(input);
    }
    consumers
}

fn feed_reads_source_body(
    feed: u32,
    sources: &[&SchemaComponent],
    fn_components: &[FnComponent],
    udf_calls: &[UdfCall],
    feeds: &BTreeMap<u32, u32>,
) -> bool {
    let mut visited = BTreeSet::new();
    let mut pending = vec![feed];
    while let Some(key) = pending.pop() {
        if !visited.insert(key) {
            continue;
        }
        if sources
            .iter()
            .any(|source| source.ports.contains_key(&key) || source.output_keys.contains(&key))
        {
            return true;
        }
        if let Some(fc) = fn_components.iter().find(|fc| fc.outputs.contains(&key)) {
            for input in fc.inputs.iter().flatten() {
                if let Some(&upstream) = feeds.get(input) {
                    pending.push(upstream);
                }
            }
        }
        if let Some(call) = udf_calls
            .iter()
            .find(|call| call.outputs.values().any(|&output| output == key))
        {
            for input in call.input_pins() {
                if let Some(&upstream) = feeds.get(&input) {
                    pending.push(upstream);
                }
            }
        }
    }
    false
}

fn is_scalar_consumer_function(fc: &FnComponent) -> bool {
    !(fc.name == "auto-number"
        || is_filter(fc)
        || is_db_where(fc)
        || is_sort(fc)
        || is_sequence_window(fc)
        || is_group_adjacent(fc)
        || is_group_starting_with(fc)
        || is_group_ending_with(fc)
        || is_group_into_blocks(fc)
        || is_distinct_values(fc)
        || fc.name == "group-by"
        || fc.name == "join"
        || fc.name == "exception"
        || aggregate_op(&fc.name).is_some())
}

fn reaches_only_target_file_instance(
    start_input: u32,
    consumers_by_feed: &BTreeMap<u32, Vec<u32>>,
    fn_components: &[FnComponent],
    target_inpkeys: &BTreeSet<u32>,
) -> bool {
    let mut visited = BTreeSet::new();
    let mut pending = vec![start_input];
    let mut reached_any = false;
    while let Some(input) = pending.pop() {
        if !visited.insert(input) {
            continue;
        }
        if target_inpkeys.contains(&input) {
            reached_any = true;
            continue;
        }
        let Some(fc) = fn_components
            .iter()
            .find(|fc| fc.inputs.iter().flatten().any(|&pin| pin == input))
        else {
            return false;
        };
        if !is_scalar_consumer_function(fc) || fc.outputs.is_empty() {
            return false;
        }
        for &output in &fc.outputs {
            let Some(next_inputs) = consumers_by_feed.get(&output) else {
                return false;
            };
            pending.extend(next_inputs.iter().copied());
        }
    }
    reached_any
}

#[allow(clippy::too_many_arguments)]
fn plan_source_outkey_rewrites(
    outkey: u32,
    inpkey_feed: u32,
    consumers_by_feed: &BTreeMap<u32, Vec<u32>>,
    feeds: &BTreeMap<u32, u32>,
    fn_components: &[FnComponent],
    udf_calls: &[UdfCall],
    connected_targets: &[&SchemaComponent],
    target_inpkeys: &BTreeSet<u32>,
) -> Option<Vec<(u32, u32)>> {
    let consumers = consumers_by_feed.get(&outkey)?;
    if consumers.is_empty() {
        return None;
    }
    let mut rewrites = Vec::new();
    for &dst in consumers {
        // Pattern A: `group-by(items = FileInstance.outkey, key = K)` whose
        // group output is unused and whose distinct key feeds target filename(s).
        if let Some(gb) = fn_components.iter().find(|fc| {
            fc.library == "core"
                && fc.kind == 5
                && fc.name == "group-by"
                && fc.inputs.first().copied().flatten() == Some(dst)
        }) {
            let group_out_used = gb
                .output_pins
                .first()
                .copied()
                .flatten()
                .is_some_and(|key| consumers_by_feed.contains_key(&key));
            let key_out = gb.output_pins.get(1).copied().flatten()?;
            let key_in = gb.inputs.get(1).copied().flatten()?;
            let key_feed = *feeds.get(&key_in)?;
            if group_out_used {
                return None;
            }
            let key_consumers = consumers_by_feed.get(&key_out)?;
            if key_consumers.is_empty()
                || !key_consumers.iter().all(|&consumer| {
                    reaches_only_target_file_instance(
                        consumer,
                        consumers_by_feed,
                        fn_components,
                        target_inpkeys,
                    )
                })
            {
                return None;
            }
            let effective_key_feed = if key_feed == outkey {
                inpkey_feed
            } else {
                key_feed
            };
            for &consumer in key_consumers {
                rewrites.push((consumer, effective_key_feed));
            }
            continue;
        }

        // Pattern B: direct target FileInstance input, scalar target leaf,
        // pure scalar function input, or UDF call argument.
        let is_target_file = target_inpkeys.contains(&dst);
        let is_scalar_target = connected_targets.iter().any(|target| {
            target
                .ports
                .get(&dst)
                .and_then(|path| schema_node_at(&target.schema, path))
                .is_some_and(|node| node.is_scalar())
        });
        let is_scalar_fn = fn_components.iter().any(|fc| {
            is_scalar_consumer_function(fc) && fc.inputs.iter().flatten().any(|&pin| pin == dst)
        });
        let is_udf_input = udf_calls
            .iter()
            .any(|call| call.scalar_input_pins().any(|pin| pin == dst));
        if !(is_target_file || is_scalar_target || is_scalar_fn || is_udf_input) {
            return None;
        }
        rewrites.push((dst, inpkey_feed));
    }
    Some(rewrites)
}

fn is_valid_endpoint_expr(graph: &Graph, root: NodeId, require_source_independent: bool) -> bool {
    let Some(root_node) = graph.nodes.get(&root) else {
        return false;
    };
    if let Node::Const { value } = root_node {
        let Value::String(text) = value else {
            return false;
        };
        if mapping::DocumentProject::validate_endpoint_text(root, text).is_err() {
            return false;
        }
    }
    let mut visited = BTreeSet::new();
    let mut pending = vec![root];
    while let Some(id) = pending.pop() {
        if !visited.insert(id) {
            continue;
        }
        let Some(node) = graph.nodes.get(&id) else {
            return false;
        };
        if matches!(node, Node::Unconnected) {
            return false;
        }
        if require_source_independent
            && !matches!(
                node,
                Node::Const { .. }
                    | Node::RuntimeParameter { .. }
                    | Node::RuntimeParameterDefault { .. }
                    | Node::RuntimeValue { .. }
                    | Node::If { .. }
                    | Node::Call { .. }
                    | Node::ValueMap { .. }
                    | Node::UserFunctionCall { .. }
            )
        {
            return false;
        }
        pending.extend(node.dependencies());
    }
    true
}
