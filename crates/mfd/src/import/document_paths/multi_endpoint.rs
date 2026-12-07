use std::collections::{BTreeMap, BTreeSet};

use ir::{SchemaKind, Value};
use mapping::{Graph, Node, NodeId};
use roxmltree::Node as XmlNode;

use super::{
    admitted_edi_encoding, check_edi_messages, closed_leaf, endpoint_properties, transport_text,
    unqualified_transport_element,
};
use crate::import::{
    csv_document::protocol_namespace_header,
    function::{
        FnComponent, aggregate_op, is_db_where, is_distinct_values, is_filter, is_group_adjacent,
        is_group_ending_with, is_group_into_blocks, is_group_starting_with, is_sequence_window,
        is_sort, parse_constant,
    },
    graph::GraphBuilder,
    schema::{
        ComponentFormat, SchemaComponent, is_xml_document_wrapper, parse_u32, schema_node_at,
    },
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
    exception_throw_inputs: BTreeSet<u32>,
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
            exception_throw_inputs: BTreeSet::new(),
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

        plan.exception_throw_inputs = collect_exception_throw_inputs(structure);
        let consumers_by_feed = build_consumer_index(feeds);
        for (index, raw) in raw_sources.into_iter().enumerate() {
            let Some(RawEndpoint {
                inpkey: Some((inpkey, feed)),
                outkey,
            }) = raw
            else {
                continue;
            };
            let effective_feed = unwrap_exception_gated_root(
                feed,
                feeds,
                &consumers_by_feed,
                fn_components,
                &plan.exception_throw_inputs,
            );
            let mut outkey_rewritten = None;
            if let Some(outkey) = outkey
                && !feed_reads_source_body(effective_feed, sources, fn_components, udf_calls, feeds)
                && let Some(rewrites) = plan_source_outkey_rewrites(
                    outkey,
                    effective_feed,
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
            let (effective_feed, local_feeds) =
                build_endpoint_lowering_feeds(slot.feed, builder, &self.exception_throw_inputs);
            let Some(node) =
                lower_endpoint_expr(builder, effective_feed, local_feeds.as_ref(), true)
            else {
                continue;
            };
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
            let (effective_feed, local_feeds) =
                build_endpoint_lowering_feeds(slot.feed, builder, &self.exception_throw_inputs);
            let Some(node) =
                lower_endpoint_expr(builder, effective_feed, local_feeds.as_ref(), false)
            else {
                continue;
            };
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

    /// Returns `fn_components` indices that feed exclusively into exception-gated
    /// or repeating-lookup `FileInstance` inputs owned by this plan, so eager
    /// body materialization does not lower their un-unwrapped global feeds and
    /// emit spurious warnings before `lower_target_filenames` runs.
    #[inline(never)]
    pub(in crate::import) fn file_instance_only_functions(
        &self,
        builder: &GraphBuilder<'_>,
    ) -> BTreeSet<usize> {
        let base_feeds = builder.edge_from;
        let consumers_by_feed = build_consumer_index(base_feeds);
        let mut gated_inpkeys = BTreeSet::new();
        for (index, slot) in self.source_slots.iter().enumerate() {
            if let Some(slot) = slot
                && self.source_filenames[index].is_some()
            {
                let (effective, local) =
                    build_endpoint_lowering_feeds(slot.feed, builder, &self.exception_throw_inputs);
                if effective != slot.feed || local.is_some() {
                    gated_inpkeys.insert(slot.inpkey);
                }
            }
        }
        for slot in self.target_slots.iter().flatten() {
            let (effective, local) =
                build_endpoint_lowering_feeds(slot.feed, builder, &self.exception_throw_inputs);
            if effective != slot.feed || local.is_some() {
                gated_inpkeys.insert(slot.inpkey);
            }
        }
        if gated_inpkeys.is_empty() {
            return BTreeSet::new();
        }

        let mut skipped = BTreeSet::new();
        for (index, fc) in builder.fn_components.iter().enumerate() {
            if fc.outputs.is_empty() {
                continue;
            }
            let mut visited = BTreeSet::new();
            let mut pending: Vec<u32> = Vec::new();
            let mut valid = true;
            let mut reached_any = false;
            for &out in &fc.outputs {
                if let Some(next) = consumers_by_feed.get(&out) {
                    pending.extend(next.iter().copied());
                } else {
                    valid = false;
                    break;
                }
            }
            while valid && let Some(dst) = pending.pop() {
                if !visited.insert(dst) {
                    continue;
                }
                if gated_inpkeys.contains(&dst) {
                    reached_any = true;
                    continue;
                }
                if let Some(next_fc) = builder
                    .fn_components
                    .iter()
                    .find(|c| c.inputs.iter().flatten().any(|&pin| pin == dst))
                {
                    let mut pushed = false;
                    for &out in &next_fc.outputs {
                        if let Some(next) = consumers_by_feed.get(&out) {
                            pending.extend(next.iter().copied());
                            pushed = true;
                        }
                    }
                    if !pushed {
                        valid = false;
                    }
                    continue;
                }
                if let Some(intermediate) = builder
                    .intermediates
                    .iter()
                    .copied()
                    .find(|c| c.input_keys.contains(&dst))
                    && let Some(in_path) = intermediate.ports.get(&dst)
                {
                    let mut pushed = false;
                    for &out in &intermediate.output_keys {
                        if intermediate
                            .ports
                            .get(&out)
                            .is_some_and(|out_path| out_path.starts_with(in_path))
                            && let Some(next) = consumers_by_feed.get(&out)
                        {
                            pending.extend(next.iter().copied());
                            pushed = true;
                        }
                    }
                    if !pushed {
                        valid = false;
                    }
                    continue;
                }
                valid = false;
            }
            if valid && reached_any {
                skipped.insert(index);
            }
        }
        skipped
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

fn check_multi_endpoint_edi_settings(node: XmlNode<'_, '_>, is_x12: bool) -> bool {
    if transport_text(node) || node.children().any(|child| child.is_pi()) {
        return false;
    }
    let attrs_ok = node.attributes().all(|attribute| {
        attribute.namespace().is_none()
            && match attribute.name() {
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
                | "escapepreceding" => true,
                // MapForce lineend="1" selects LF, matching Ferrule's default X12 segment suffix.
                "lineend" => is_x12 && attribute.value() == "1",
                _ => false,
            }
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
        && !admitted_edi_encoding(text, encoding)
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
    if let Some(lineend) = text.attribute("lineend")
        && !(is_x12 && lineend == "1")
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
                if settings > 1 || !check_multi_endpoint_edi_settings(child, is_x12) {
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

fn is_closed_comment(node: XmlNode<'_, '_>) -> bool {
    if !node.has_tag_name("comment")
        || !unqualified_transport_element(node)
        || node.attributes().len() != 0
        || transport_text(node)
        || node.children().any(|child| child.is_pi())
    {
        return false;
    }
    let mut texts = node.children().filter(XmlNode::is_element);
    let Some(text) = texts.next() else {
        return true;
    };
    texts.next().is_none()
        && text.has_tag_name("text")
        && unqualified_transport_element(text)
        && text.attributes().len() == 0
        && !text
            .children()
            .any(|child| child.is_element() || child.is_pi())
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
    {
        return None;
    }
    let mut comments = 0usize;
    for child in data.children().filter(XmlNode::is_element) {
        if child == *format || child.has_tag_name("root") {
            continue;
        }
        if is_closed_comment(child) {
            comments += 1;
            if comments > 1 {
                return None;
            }
        } else {
            return None;
        }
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
                        | "lineend"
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

fn collect_exception_throw_inputs(structure: XmlNode<'_, '_>) -> BTreeSet<u32> {
    let mut throw_inputs = BTreeSet::new();
    let Some(children) = structure
        .children()
        .find(|node| node.has_tag_name("children"))
    else {
        return throw_inputs;
    };
    for component in children
        .children()
        .filter(|node| node.has_tag_name("component"))
    {
        if component.attribute("library") != Some("core")
            || component.attribute("kind") != Some("18")
        {
            continue;
        }
        if component.children().any(|node| {
            node.has_tag_name("targets") && node.children().any(|child| child.is_element())
        }) {
            continue;
        }
        let has_exception_marker = component
            .children()
            .filter(|node| node.has_tag_name("data"))
            .flat_map(|data| data.children())
            .any(|node| {
                node.has_tag_name("exception")
                    && unqualified_transport_element(node)
                    && node.attributes().len() == 0
                    && closed_leaf(node)
            });
        if !has_exception_marker {
            continue;
        }
        let Some(sources) = component
            .children()
            .find(|node| node.has_tag_name("sources"))
        else {
            continue;
        };
        let throw_pin = sources
            .children()
            .filter(|node| node.has_tag_name("datapoint"))
            .enumerate()
            .find_map(|(physical, point)| {
                let pos = point
                    .attribute("pos")
                    .and_then(|raw| raw.parse::<usize>().ok())
                    .unwrap_or(physical);
                (pos == 0)
                    .then(|| parse_u32(point.attribute("key")))
                    .flatten()
            });
        if let Some(key) = throw_pin
            && key_declarations(structure, key) == 1
        {
            throw_inputs.insert(key);
        }
    }
    throw_inputs
}

fn is_exception_backed_true_gate(
    gate_out: u32,
    feeds: &BTreeMap<u32, u32>,
    consumers_by_feed: &BTreeMap<u32, Vec<u32>>,
    fn_components: &[FnComponent],
    exception_throw_inputs: &BTreeSet<u32>,
) -> bool {
    let Some(gate_fc) = fn_components
        .iter()
        .find(|fc| fc.outputs.contains(&gate_out))
    else {
        return false;
    };
    if gate_fc.library != "core"
        || !is_filter(gate_fc)
        || gate_fc.inputs.len() != 2
        || gate_fc.output_pins.len() < 2
        || gate_fc.output_pins.iter().skip(2).any(Option::is_some)
    {
        return false;
    }
    let (Some(out0), Some(out1)) = (gate_fc.output_pins[0], gate_fc.output_pins[1]) else {
        return false;
    };
    if out0 == out1 {
        return false;
    }
    let throw_out = if out0 == gate_out {
        out1
    } else if out1 == gate_out {
        out0
    } else {
        return false;
    };
    let (Some(val_pin), Some(cond_pin)) = (gate_fc.inputs[0], gate_fc.inputs[1]) else {
        return false;
    };
    if !feeds.contains_key(&cond_pin) {
        return false;
    }
    let Some(&val_feed) = feeds.get(&val_pin) else {
        return false;
    };
    let is_const_true = fn_components.iter().any(|fc| {
        fc.library == "core"
            && fc.kind == 2
            && fc.name == "constant"
            && fc.raw_literal_valid
            && fc.raw_single_output_valid
            && fc.outputs.as_slice() == [val_feed]
            && fc.constant.as_ref().is_some_and(|(value, datatype)| {
                datatype == "boolean" && parse_constant(value, datatype) == Value::Bool(true)
            })
    });
    if !is_const_true {
        return false;
    }
    consumers_by_feed.get(&throw_out).is_some_and(|consumers| {
        consumers
            .iter()
            .any(|dst| exception_throw_inputs.contains(dst))
    })
}

fn unwrap_exception_gated_once(
    feed: u32,
    feeds: &BTreeMap<u32, u32>,
    consumers_by_feed: &BTreeMap<u32, Vec<u32>>,
    fn_components: &[FnComponent],
    exception_throw_inputs: &BTreeSet<u32>,
) -> Option<u32> {
    let fc = fn_components.iter().find(|fc| fc.outputs.contains(&feed))?;
    if fc.library == "core"
        && fc.kind == 4
        && fc.name == "if-else"
        && fc.inputs.len() == 3
        && fc.outputs.as_slice() == [feed]
        && fc.output_pins.first().copied().flatten() == Some(feed)
        && fc.output_pins.iter().skip(1).all(Option::is_none)
    {
        let else_unconnected = fc.inputs[2].is_none_or(|pin| !feeds.contains_key(&pin));
        if !else_unconnected {
            return None;
        }
        let cond_feed = *feeds.get(&fc.inputs[0]?)?;
        let then_feed = *feeds.get(&fc.inputs[1]?)?;
        return is_exception_backed_true_gate(
            cond_feed,
            feeds,
            consumers_by_feed,
            fn_components,
            exception_throw_inputs,
        )
        .then_some(then_feed);
    }
    if fc.library == "core"
        && is_filter(fc)
        && fc.inputs.len() == 2
        && fc.output_pins.first().copied().flatten() == Some(feed)
        && fc.output_pins.iter().skip(2).all(Option::is_none)
    {
        let on_false_unused = fc
            .output_pins
            .get(1)
            .copied()
            .flatten()
            .is_none_or(|pin| !consumers_by_feed.contains_key(&pin));
        if !on_false_unused {
            return None;
        }
        let value_feed = *feeds.get(&fc.inputs[0]?)?;
        let bool_feed = *feeds.get(&fc.inputs[1]?)?;
        return is_exception_backed_true_gate(
            bool_feed,
            feeds,
            consumers_by_feed,
            fn_components,
            exception_throw_inputs,
        )
        .then_some(value_feed);
    }
    None
}

fn unwrap_exception_gated_root(
    mut feed: u32,
    feeds: &BTreeMap<u32, u32>,
    consumers_by_feed: &BTreeMap<u32, Vec<u32>>,
    fn_components: &[FnComponent],
    exception_throw_inputs: &BTreeSet<u32>,
) -> u32 {
    if exception_throw_inputs.is_empty() {
        return feed;
    }
    let mut visited = BTreeSet::new();
    while visited.insert(feed) {
        let Some(inner) = unwrap_exception_gated_once(
            feed,
            feeds,
            consumers_by_feed,
            fn_components,
            exception_throw_inputs,
        ) else {
            break;
        };
        feed = inner;
    }
    feed
}

fn intermediate_input_for_output(
    output_key: u32,
    intermediates: &[&SchemaComponent],
    feeds: &BTreeMap<u32, u32>,
) -> Option<(u32, u32)> {
    for component in intermediates {
        if !component.output_keys.contains(&output_key) {
            continue;
        }
        let output_path = component.ports.get(&output_key)?;
        let candidates = component
            .ports
            .iter()
            .filter(|(key, path)| {
                component.input_keys.contains(key)
                    && feeds.contains_key(key)
                    && output_path.starts_with(path)
            })
            .collect::<Vec<_>>();
        let max_depth = candidates.iter().map(|(_, path)| path.len()).max()?;
        let (input_key, _) = candidates
            .into_iter()
            .rev()
            .find(|(_, path)| path.len() == max_depth)?;
        let feed = *feeds.get(input_key)?;
        return Some((*input_key, feed));
    }
    None
}

fn unwrap_literal_one_first_items(
    feed: u32,
    feeds: &BTreeMap<u32, u32>,
    fn_components: &[FnComponent],
) -> Option<u32> {
    let fc = fn_components.iter().find(|fc| fc.outputs.contains(&feed))?;
    if fc.library != "core"
        || fc.kind != 5
        || fc.name != "first-items"
        || fc.inputs.len() != 2
        || !fc.raw_single_output_valid
        || fc.outputs.as_slice() != [feed]
    {
        return None;
    }
    let items_feed = *feeds.get(&fc.inputs[0]?)?;
    let count_feed = *feeds.get(&fc.inputs[1]?)?;
    let is_literal_one = fn_components.iter().any(|c| {
        c.library == "core"
            && c.kind == 2
            && c.name == "constant"
            && c.inputs.is_empty()
            && c.raw_single_output_valid
            && c.outputs.as_slice() == [count_feed]
            && c.constant.as_ref().is_some_and(|(value, datatype)| {
                (c.raw_literal_valid && matches!(parse_constant(value, datatype), Value::Int(1)))
                    || (datatype == "decimal" && value == "1")
            })
    });
    is_literal_one.then_some(items_feed)
}

/// For a validated field-wired repeating JSON variable whose root is an
/// exception-gated / literal-1 `first-items` equality lookup over one repeating
/// source collection and whose connected descendant inputs copy fields 1:1 from
/// that same collection, return the local root rewrite and identity-copy
/// removals so Ferrule's existing `Node::Lookup` lowering applies at root scope.
fn repeating_json_lookup_variable_rewrite(
    output_key: u32,
    builder: &GraphBuilder<'_>,
    base_feeds: &BTreeMap<u32, u32>,
    consumers_by_feed: &BTreeMap<u32, Vec<u32>>,
    exception_throw_inputs: &BTreeSet<u32>,
) -> Option<(u32, u32, Vec<u32>, u32)> {
    let component = builder.intermediates.iter().copied().find(|component| {
        component.format == ComponentFormat::Json
            && component.is_variable
            && component.schema.repeating
            && component.output_keys.contains(&output_key)
    })?;
    let output_path = component.ports.get(&output_key)?;
    if output_path.is_empty()
        || !schema_node_at(&component.schema, output_path)
            .is_some_and(|node| !node.repeating && node.is_scalar())
    {
        return None;
    }
    let mut root_inputs = Vec::new();
    let mut descendant_inputs = Vec::new();
    for (&key, path) in &component.ports {
        if !component.input_keys.contains(&key) || !base_feeds.contains_key(&key) {
            continue;
        }
        if path.is_empty() {
            root_inputs.push(key);
        } else {
            descendant_inputs.push((key, path.as_slice()));
        }
    }
    let [root_inpkey] = root_inputs.as_slice() else {
        return None;
    };
    let root_feed = *base_feeds.get(root_inpkey)?;
    let after_gate = unwrap_exception_gated_root(
        root_feed,
        base_feeds,
        consumers_by_feed,
        builder.fn_components,
        exception_throw_inputs,
    );
    let inner_filter =
        unwrap_literal_one_first_items(after_gate, base_feeds, builder.fn_components)
            .unwrap_or(after_gate);
    let filter_fc = builder.fn_components.iter().find(|fc| {
        fc.library == "core"
            && is_filter(fc)
            && fc.inputs.len() == 2
            && fc.output_pins.first().copied().flatten() == Some(inner_filter)
    })?;
    let val_feed = *base_feeds.get(&filter_fc.inputs[0]?)?;
    let predicate_feed = *base_feeds.get(&filter_fc.inputs[1]?)?;
    let collection_source = builder.source_abs_path(val_feed)?;
    if !builder
        .schema_node(&collection_source)
        .is_some_and(|node| node.repeating && matches!(node.kind, SchemaKind::Group { .. }))
    {
        return None;
    }
    for &(desc_key, desc_path) in &descendant_inputs {
        let desc_feed = *base_feeds.get(&desc_key)?;
        let desc_source = builder.source_abs_path(desc_feed)?;
        if desc_source.source != collection_source.source
            || desc_source
                .path
                .strip_prefix(collection_source.path.as_slice())
                != Some(desc_path)
        {
            return None;
        }
    }
    let removals = descendant_inputs.into_iter().map(|(key, _)| key).collect();
    Some((*root_inpkey, inner_filter, removals, predicate_feed))
}

fn build_endpoint_lowering_feeds(
    start_feed: u32,
    builder: &GraphBuilder<'_>,
    exception_throw_inputs: &BTreeSet<u32>,
) -> (u32, Option<BTreeMap<u32, u32>>) {
    let base_feeds = builder.edge_from;
    let consumers_by_feed = build_consumer_index(base_feeds);
    let effective_root = unwrap_exception_gated_root(
        start_feed,
        base_feeds,
        &consumers_by_feed,
        builder.fn_components,
        exception_throw_inputs,
    );
    let mut local_rewrites = BTreeMap::new();
    let mut local_removals = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut pending = vec![effective_root];
    while let Some(key) = pending.pop() {
        if !visited.insert(key) {
            continue;
        }
        if let Some((root_inpkey, inner_filter, removals, predicate_feed)) =
            repeating_json_lookup_variable_rewrite(
                key,
                builder,
                base_feeds,
                &consumers_by_feed,
                exception_throw_inputs,
            )
        {
            local_rewrites.insert(root_inpkey, inner_filter);
            local_removals.extend(removals);
            pending.push(predicate_feed);
            continue;
        }
        if let Some((input_pin, feed)) =
            intermediate_input_for_output(key, builder.intermediates, base_feeds)
        {
            let unwrapped = unwrap_exception_gated_root(
                feed,
                base_feeds,
                &consumers_by_feed,
                builder.fn_components,
                exception_throw_inputs,
            );
            if unwrapped != feed {
                local_rewrites.insert(input_pin, unwrapped);
            }
            pending.push(unwrapped);
            continue;
        }
        if let Some(fc) = builder
            .fn_components
            .iter()
            .find(|fc| fc.outputs.contains(&key))
        {
            for &input_pin in fc.inputs.iter().flatten() {
                if let Some(&feed) = base_feeds.get(&input_pin) {
                    let unwrapped = unwrap_exception_gated_root(
                        feed,
                        base_feeds,
                        &consumers_by_feed,
                        builder.fn_components,
                        exception_throw_inputs,
                    );
                    if unwrapped != feed {
                        local_rewrites.insert(input_pin, unwrapped);
                    }
                    pending.push(unwrapped);
                }
            }
            continue;
        }
        if let Some(call) = builder
            .udf_calls
            .iter()
            .find(|call| call.outputs.values().any(|&output| output == key))
        {
            for input_pin in call.input_pins() {
                if let Some(&feed) = base_feeds.get(&input_pin) {
                    let unwrapped = unwrap_exception_gated_root(
                        feed,
                        base_feeds,
                        &consumers_by_feed,
                        builder.fn_components,
                        exception_throw_inputs,
                    );
                    if unwrapped != feed {
                        local_rewrites.insert(input_pin, unwrapped);
                    }
                    pending.push(unwrapped);
                }
            }
            continue;
        }
        if let Some(parser) = builder.json_parsers.iter().find(|parser| {
            parser.outputs.contains_key(&key) || parser.object_outputs.contains_key(&key)
        }) && let Some(&feed) = base_feeds.get(&parser.input)
        {
            let unwrapped = unwrap_exception_gated_root(
                feed,
                base_feeds,
                &consumers_by_feed,
                builder.fn_components,
                exception_throw_inputs,
            );
            if unwrapped != feed {
                local_rewrites.insert(parser.input, unwrapped);
            }
            pending.push(unwrapped);
        }
    }
    if local_rewrites.is_empty() && local_removals.is_empty() {
        return (effective_root, None);
    }
    let mut feeds = base_feeds.clone();
    for key in local_removals {
        feeds.remove(&key);
    }
    for (dst, src) in local_rewrites {
        feeds.insert(dst, src);
    }
    (effective_root, Some(feeds))
}

fn lower_endpoint_expr(
    builder: &mut GraphBuilder<'_>,
    root_feed: u32,
    local_feeds: Option<&BTreeMap<u32, u32>>,
    require_source_independent: bool,
) -> Option<NodeId> {
    if require_source_independent && local_feeds.is_none() && builder.framed.is_empty() {
        let mut candidate = builder.clone();
        let warnings_before = candidate.warnings.len();
        let lowered = candidate.binding_node_at_anchor(root_feed, &[], &[]);
        let node = lowered.filter(|node| {
            candidate.warnings.len() == warnings_before
                && is_valid_endpoint_expr(&candidate.graph, *node, true)
        })?;
        *builder = candidate;
        return Some(node);
    }
    // Lower in an isolated root-context builder so target filename evaluation
    // never inherits scope-framed SourceFields or mutates global exception feeds.
    let warnings_before = builder.warnings.len();
    let mut candidate = GraphBuilder {
        graph: builder.graph.clone(),
        native_decimal_input_names: builder.native_decimal_input_names.clone(),
        optional_parser_input_names: builder.optional_parser_input_names.clone(),
        parser_input_nodes: BTreeMap::new(),
        next_id: builder.next_id,
        fn_nodes: BTreeMap::new(),
        filter_nodes: BTreeMap::new(),
        refused_value_feeds: BTreeSet::new(),
        refused_filter_projections: BTreeSet::new(),
        scope_projection_feeds: BTreeSet::new(),
        enclosing_scope_variable_counts: BTreeSet::new(),
        sequence_items: BTreeMap::new(),
        sequence_scope_components: BTreeSet::new(),
        sequence_predicate_components: BTreeSet::new(),
        warned_sequence_uses: BTreeSet::new(),
        warned_scalar_filters: BTreeSet::new(),
        warned_join_controls: BTreeSet::new(),
        warned_variable_constructions: BTreeSet::new(),
        rejected_join_paths: BTreeSet::new(),
        source_fields: BTreeMap::new(),
        materialized_arguments: builder.materialized_arguments.clone(),
        filtered_counts: builder.filtered_counts,
        materialized_counts: builder.materialized_counts.clone(),
        json_serializer_nodes: BTreeMap::new(),
        xml_serializer_nodes: BTreeMap::new(),
        external_scalar_nodes: BTreeMap::new(),
        external_xslt_nodes: BTreeMap::new(),
        json_parser_nodes: BTreeMap::new(),
        flextext_parser_nodes: BTreeMap::new(),
        source_node_function_nodes: BTreeMap::new(),
        claimed_dynamic_ports: BTreeSet::new(),
        query_scope_sources: BTreeSet::new(),
        warned_unscoped_queries: BTreeSet::new(),
        xml_type_conditions: builder.xml_type_conditions.clone(),
        xml_condition_ports: builder.xml_condition_ports.clone(),
        edge_from: local_feeds.unwrap_or(builder.edge_from),
        csv_occurrence_raw_authority: builder.csv_occurrence_raw_authority,
        sources: builder.sources,
        source_names: builder.source_names,
        intermediates: builder.intermediates,
        json_serializers: builder.json_serializers,
        xml_serializers: builder.xml_serializers,
        external_scalar_recipes: builder.external_scalar_recipes,
        external_xslt_aggregates: builder.external_xslt_aggregates,
        json_parsers: builder.json_parsers,
        flextext_parsers: builder.flextext_parsers,
        source_node_functions: builder.source_node_functions,
        fn_components: builder.fn_components,
        fn_by_output: builder.fn_by_output.clone(),
        udf_nodes: BTreeMap::new(),
        udf_by_output: builder.udf_by_output.clone(),
        udf_calls: builder.udf_calls,
        udf_registry: builder.udf_registry,
        joins: builder.joins.clone(),
        framed: BTreeSet::new(),
        warnings: builder.warnings.clone(),
    };
    let lowered = candidate.binding_node_at_anchor(root_feed, &[], &[]);
    let node = lowered.filter(|node| {
        candidate.warnings.len() == warnings_before
            && is_valid_endpoint_expr(&candidate.graph, *node, require_source_independent)
    })?;
    builder.graph = candidate.graph;
    builder.next_id = candidate.next_id;
    builder.native_decimal_input_names = candidate.native_decimal_input_names;
    builder.optional_parser_input_names = candidate.optional_parser_input_names;
    builder.materialized_arguments = candidate.materialized_arguments;
    builder.materialized_counts = candidate.materialized_counts;
    for (key, value) in candidate.udf_nodes {
        builder.udf_nodes.entry(key).or_insert(value);
    }
    Some(node)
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
        if require_source_independent {
            if !matches!(
                node,
                Node::Const { .. }
                    | Node::RuntimeParameter { .. }
                    | Node::RuntimeParameterDefault { .. }
                    | Node::RuntimeValue { .. }
                    | Node::If { .. }
                    | Node::Call { .. }
                    | Node::ValueMap { .. }
                    | Node::UserFunctionCall { .. }
            ) {
                return false;
            }
        } else if matches!(
            node,
            Node::SourceField { frame: Some(_), .. }
                | Node::DynamicSourceField { frame: Some(_), .. }
                | Node::XmlMixedContent { frame: Some(_), .. }
                | Node::Position { .. }
                | Node::GeneratedPosition { .. }
                | Node::JoinField { .. }
                | Node::JoinPosition { .. }
                | Node::FunctionParameter { .. }
                | Node::OwnedSourceField(_)
                | Node::OwnedPosition(_)
                | Node::OwnedRowDocumentPath(_)
                | Node::OwnedSourceDocumentPath(_)
                | Node::OwnedLookup(_)
                | Node::OwnedCollectionFind(_)
                | Node::OwnedXmlSerialize(_)
                | Node::OwnedAggregate(_)
                | Node::OwnedJoinField(_)
                | Node::OwnedJoinSourcePosition(_)
                | Node::OwnedXmlMixedContent(_)
                | Node::OwnedJoinAggregate(_)
                | Node::OwnedDynamicSourceField(_)
        ) {
            return false;
        }
        pending.extend(node.dependencies());
    }
    true
}
