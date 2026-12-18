use std::collections::{BTreeMap, BTreeSet};

use ir::{SchemaKind, Value};
use mapping::{Node, NodeId};

use super::function::{
    aggregate_op, is_db_where, is_distinct_values, is_filter, is_group_adjacent,
    is_group_ending_with, is_group_into_blocks, is_group_starting_with, is_input,
    is_sequence_window,
};
use super::graph::GraphBuilder;

impl GraphBuilder<'_> {
    pub(super) fn scalar_node_at_anchor(
        &mut self,
        key: u32,
        active_anchor: &[String],
    ) -> Option<NodeId> {
        if self.value_feed_is_refused(key) {
            return None;
        }
        let node = self
            .anchored_scalar_node(key, active_anchor, None, &mut BTreeSet::new())
            .or_else(|| self.value_node(key));
        if self.value_feed_is_refused(key) {
            None
        } else {
            node
        }
    }

    pub(super) fn binding_scalar_node_at_anchor(
        &mut self,
        key: u32,
        active_anchor: &[String],
        target: &[String],
    ) -> Option<NodeId> {
        if self.value_feed_is_refused(key) {
            return None;
        }
        let node = self
            .anchored_scalar_node(key, active_anchor, Some(target), &mut BTreeSet::new())
            .or_else(|| self.value_node(key));
        if self.value_feed_is_refused(key) {
            None
        } else {
            node
        }
    }

    fn anchored_scalar_node(
        &mut self,
        key: u32,
        active_anchor: &[String],
        target: Option<&[String]>,
        active: &mut BTreeSet<u32>,
    ) -> Option<NodeId> {
        if !active.insert(key) {
            return None;
        }
        let result = self.anchored_scalar_node_inner(key, active_anchor, target, active);
        active.remove(&key);
        result
    }

    fn anchored_scalar_node_inner(
        &mut self,
        key: u32,
        active_anchor: &[String],
        target: Option<&[String]>,
        active: &mut BTreeSet<u32>,
    ) -> Option<NodeId> {
        if let Some(source_path) = self.source_abs_path(key) {
            let source_path = self.source_value_path(source_path.source, source_path.path);
            let ty = self
                .schema_node(&source_path)
                .and_then(|node| match &node.kind {
                    SchemaKind::Scalar { ty } => Some(*ty),
                    SchemaKind::ScalarUnion { .. } | SchemaKind::Group { .. } => None,
                });
            let input = self.source_field_at_anchor(&source_path, active_anchor)?;
            return Some(match ty {
                Some(ty) if self.has_source_node_functions(key) => {
                    self.apply_source_node_functions(key, ty, input)
                }
                Some(_) | None => input,
            });
        }

        if let Some(node) = super::json_variable::scalar_lowering::lower_lookup_variable_scalar(
            self,
            key,
            Some(active_anchor),
        ) {
            return Some(node);
        }
        if let Some(scalar_input) = self.constructed_array_scalar_input(key) {
            return self.anchored_scalar_node(scalar_input, active_anchor, target, active);
        }

        if let Some(intermediate) = self.intermediate_feed(key) {
            if let Some(target) = target
                && let Some(node) = self.scope_projected_binding_node(key, active_anchor, target)
            {
                return Some(node);
            }
            if intermediate.suffix.is_empty() {
                if super::json_variable::scalar_lowering::needs_direct_anchored_lowering(
                    self,
                    intermediate.feed,
                ) {
                    return self.anchored_scalar_node(
                        intermediate.feed,
                        active_anchor,
                        target,
                        active,
                    );
                }
                // Preserve the ordinary cached expression for transparent
                // scalar forwards (notably collection reductions).
                return None;
            }
            return self.projected_value_node_at_anchor(
                intermediate.feed,
                &intermediate.suffix,
                active_anchor,
            );
        }
        let index = *self.fn_by_output.get(&key)?;
        if self.fn_components[index].kind == 4
            && let Some(target) = target
            && let Some(node) = self.explicit_lookup_key_binding(key, active_anchor, target)
        {
            return Some(node);
        }
        if self.fn_components[index].kind == 4
            && let Some(node) = super::json_variable::scalar_lowering::lower_true_gated_if_else(
                self,
                index,
                Some(active_anchor),
            )
        {
            return Some(node);
        }
        if is_filter(self.fn_components.get(index)?) {
            if let Some(node) = self.scalar_filter_lookup_at_anchor(index, key, &[], active_anchor)
            {
                return Some(node);
            }
            if super::json_variable::scalar_lowering::needs_direct_anchored_lowering(self, key)
                && let Some(node) = self.singleton_filter_at_anchor(index, key, &[], active_anchor)
            {
                return Some(node);
            }
        }
        if is_sequence_window(self.fn_components.get(index)?)
            && let Some(node) = super::json_variable::scalar_lowering::lower_single_first_scalar(
                self,
                index,
                Some(active_anchor),
            )
        {
            return Some(node);
        }
        let function = self.fn_components.get(index)?;
        if self.json_parser_array_filter(index) {
            return self.json_parser_lookup_at_anchor(index, key, active_anchor, target);
        }
        if function.name == "group-by"
            && function.output_pins.get(1).copied().flatten() == Some(key)
            && let Some(node) = self.group_by_key_node(index, active_anchor)
        {
            return Some(node);
        }
        if function.kind == 5 && function.name == "auto-number" {
            return Some(self.auto_number_node_at_anchor(index, active_anchor));
        }
        if function.kind == 5 && function.name == "count" && self.owns_filtered_count_index(index) {
            match self.aggregate_node_at_anchor(mapping::AggregateOp::Count, index, active_anchor) {
                Ok(Some(node)) => {
                    let node = self.alloc(node);
                    self.materialized_counts.earlier(index, node);
                    return Some(node);
                }
                Ok(None) | Err(_) => {
                    self.refuse_filtered_count("Count consumer lacks a direct receiver proof");
                    return Some(self.alloc(Node::Unconnected));
                }
            }
        }
        if function.kind == 5
            && let Some(op) = aggregate_op(&function.name)
            && let Some(node) = self
                .aggregate_node_at_anchor(op, index, active_anchor)
                .ok()
                .flatten()
        {
            return Some(self.alloc(node));
        }
        let inputs = self.fn_components.get(index)?.inputs.clone();
        let input_feeds = inputs
            .iter()
            .map(|input| input.and_then(|input| self.edge_from.get(&input)).copied())
            .collect::<Vec<_>>();
        let original_id = self.value_node(key)?;
        let original = self.graph.nodes.get(&original_id)?.clone();

        let mut remap = |position: usize, original: NodeId| {
            let feed = input_feeds.get(position).copied().flatten()?;
            if self.value_node(feed) != Some(original) {
                return None;
            }
            self.anchored_scalar_node(feed, active_anchor, target, active)
                .filter(|remapped| *remapped != original)
        };
        let mut remap_or_original =
            |position: usize, original: NodeId| remap(position, original).unwrap_or(original);
        let node = match original {
            Node::Call { function, args } => {
                let remapped = args
                    .iter()
                    .enumerate()
                    .map(|(position, original)| remap_or_original(position, *original))
                    .collect::<Vec<_>>();
                (remapped != args).then_some(Node::Call {
                    function,
                    args: remapped,
                })
            }
            Node::If { .. } => {
                let mut replacements = BTreeMap::new();
                let mut stop_nodes = BTreeSet::new();
                for feed in input_feeds.iter().flatten().copied() {
                    let Some(original_input) = self.value_node(feed) else {
                        continue;
                    };
                    if let Some(remapped) = self
                        .anchored_scalar_node(feed, active_anchor, target, active)
                        .filter(|remapped| *remapped != original_input)
                    {
                        replacements.insert(original_input, remapped);
                    } else {
                        stop_nodes.insert(original_input);
                    }
                }
                if replacements.is_empty() {
                    return None;
                }
                return self.remap_if_subtree(original_id, &replacements, &stop_nodes, 0);
            }
            Node::ValueMap {
                input,
                input_type,
                table,
                default,
            } => {
                let remapped = remap_or_original(0, input);
                (remapped != input).then_some(Node::ValueMap {
                    input: remapped,
                    input_type,
                    table,
                    default,
                })
            }
            _ => {
                let component = self.fn_components.get(index)?;
                let position = if is_filter(component)
                    || is_db_where(component)
                    || is_input(component)
                    || is_distinct_values(component)
                    || is_sequence_window(component)
                    || is_group_into_blocks(component)
                    || is_group_starting_with(component)
                    || is_group_ending_with(component)
                {
                    0
                } else if component.name == "group-by" || is_group_adjacent(component) {
                    usize::from(component.output_pins.get(1).copied().flatten() == Some(key))
                } else {
                    return None;
                };
                let passthrough = input_feeds.get(position).copied().flatten()?;
                if self.value_node(passthrough) != Some(original_id) {
                    return None;
                }
                return self.anchored_scalar_node(passthrough, active_anchor, target, active);
            }
        }?;
        Some(self.alloc(node))
    }

    fn remap_if_subtree(
        &mut self,
        id: NodeId,
        replacements: &BTreeMap<NodeId, NodeId>,
        stop_nodes: &BTreeSet<NodeId>,
        depth: usize,
    ) -> Option<NodeId> {
        if let Some(&remapped) = replacements.get(&id) {
            return Some(remapped);
        }
        if stop_nodes.contains(&id) || depth >= 16 {
            return None;
        }
        let node = self.graph.nodes.get(&id)?.clone();
        match node {
            Node::If {
                condition,
                then,
                else_,
            } => {
                // Drop a synthetic null-propagation guard once anchor remapping
                // proves the guarded operand is present in the receiving frame.
                if let Some(guarded) = self.exists_argument(condition)
                    && matches!(
                        self.graph.nodes.get(&else_),
                        Some(Node::Const { value: Value::Null })
                    )
                    && let Some(&remapped_guarded) = replacements.get(&guarded)
                    && self.is_guaranteed_present(remapped_guarded)
                {
                    let t = self.remap_if_subtree(then, replacements, stop_nodes, depth + 1);
                    return Some(t.unwrap_or(then));
                }
                let c = self.remap_if_subtree(condition, replacements, stop_nodes, depth + 1);
                let t = self.remap_if_subtree(then, replacements, stop_nodes, depth + 1);
                let e = self.remap_if_subtree(else_, replacements, stop_nodes, depth + 1);
                if c.is_none() && t.is_none() && e.is_none() {
                    return None;
                }
                Some(self.alloc(Node::If {
                    condition: c.unwrap_or(condition),
                    then: t.unwrap_or(then),
                    else_: e.unwrap_or(else_),
                }))
            }
            Node::Call { function, args } => {
                let mut changed = false;
                let remapped = args
                    .iter()
                    .map(|&arg| {
                        if let Some(next) =
                            self.remap_if_subtree(arg, replacements, stop_nodes, depth + 1)
                        {
                            changed = true;
                            next
                        } else {
                            arg
                        }
                    })
                    .collect();
                changed.then(|| {
                    self.alloc(Node::Call {
                        function,
                        args: remapped,
                    })
                })
            }
            _ => None,
        }
    }
}
