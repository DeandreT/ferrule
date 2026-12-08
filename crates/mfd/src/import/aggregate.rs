use mapping::{AggregateOp, JoinConditions, JoinId, JoinKey, JoinPlan, JoinSource, Node, NodeId};

use super::GraphBuilder;
use super::function::{
    aggregate_op, is_distinct_values as is_distinct_values_component, is_filter,
};
use super::iteration::{compatible_collection, split_at_innermost_repeating};
use super::schema::{ComponentFormat, schema_node_at};
use super::source::SourcePath;

pub(super) mod filtered_count;
pub(super) mod json_count;

// This short-lived route transfers the existing Node without a new heap box.
#[allow(clippy::large_enum_variant)]
pub(super) enum AggregateRoute {
    Existing(Option<Node>),
    PhysicalCount,
    Physical {
        input_count: usize,
        sequence_feed: u32,
        arg_feed: Option<u32>,
        arg: Option<NodeId>,
    },
}

impl GraphBuilder<'_> {
    pub(super) fn unsupported_aggregate_call(&mut self, name: &str, detail: &str) -> Node {
        self.warnings.push(format!(
            "aggregate `{name}` {detail}; imported as its empty-sequence result until the sequence is restored"
        ));
        Node::Const {
            value: match aggregate_op(name) {
                Some(AggregateOp::Count | AggregateOp::ArrayCount | AggregateOp::Sum) => {
                    ir::Value::Int(0)
                }
                Some(AggregateOp::DecimalSum) => ir::Value::decimal(ir::Decimal96::ZERO),
                Some(
                    AggregateOp::Avg
                    | AggregateOp::Min
                    | AggregateOp::Max
                    | AggregateOp::Join
                    | AggregateOp::LastPresentText
                    | AggregateOp::LastDistinctText
                    | AggregateOp::CountDistinctText
                    | AggregateOp::ItemAt,
                )
                | None => ir::Value::Null,
            },
        }
    }

    /// Converts an aggregate component into a physical-collection or joined-
    /// tuple reducer without allowing joined provenance to fall through.
    pub(super) fn aggregate_node(
        &mut self,
        op: AggregateOp,
        idx: usize,
    ) -> Result<Option<Node>, String> {
        self.aggregate_node_inner(op, idx, None)
    }

    fn aggregate_node_inner(
        &mut self,
        op: AggregateOp,
        idx: usize,
        active_anchor: Option<&[String]>,
    ) -> Result<Option<Node>, String> {
        let earlier = match self.aggregate_earlier(op, idx, active_anchor) {
            Ok(route) => route,
            Err(reason) if op == AggregateOp::Count && self.filtered_counts.owns_index(idx) => {
                let node = self.unsupported_aggregate_call(
                    "count",
                    &format!("cannot import its sequence: {reason}"),
                );
                if let Some(&id) = self.fn_nodes.get(&idx) {
                    self.materialized_counts.earlier(idx, id);
                }
                return Ok(Some(node));
            }
            Err(reason) => return Err(reason),
        };
        let (input_count, sequence_feed, arg_feed, arg) = match earlier {
            AggregateRoute::Existing(node) => {
                if node.is_none() && op == AggregateOp::Count && self.owns_filtered_count_index(idx)
                {
                    return Err(self
                        .refuse_filtered_count("unresolved Count sequence has no earlier route"));
                }
                if node.is_some()
                    && self.filtered_counts.owns_index(idx)
                    && let Some(&id) = self.fn_nodes.get(&idx)
                {
                    self.materialized_counts.earlier_proved(idx, id);
                }
                return Ok(node);
            }
            AggregateRoute::PhysicalCount => {
                if active_anchor.is_some() {
                    return Err(self
                        .refuse_filtered_count("anchored Count requested without ReceiverProof"));
                }
                return self.filtered_count_template(idx).map(Some);
            }
            AggregateRoute::Physical {
                input_count,
                sequence_feed,
                arg_feed,
                arg,
            } => (input_count, sequence_feed, arg_feed, arg),
        };
        self.aggregate_physical_legacy(
            op,
            idx,
            active_anchor,
            input_count,
            sequence_feed,
            arg_feed,
            arg,
        )
    }

    pub(super) fn note_enclosing_scope_variable_counts(
        &mut self,
        iterations: &[super::group_projection::TargetIteration],
        target: &super::schema::SchemaComponent,
    ) {
        use std::collections::BTreeSet;

        use super::function::{
            is_distinct_values, is_filter, is_group_adjacent, is_group_ending_with,
            is_group_into_blocks, is_group_starting_with, is_sequence_producer, is_sequence_window,
            is_sort,
        };

        self.enclosing_scope_variable_counts.clear();
        for idx in 0..self.fn_components.len() {
            let component = &self.fn_components[idx];
            if component.kind != 5
                || component.library != "core"
                || component.name != "count"
                || self.owns_filtered_count_index(idx)
                || self.input_feed(idx, 0).is_some()
                || self.input_feed(idx, 2).is_some()
            {
                continue;
            }
            let input_count = component.inputs.len();
            let Some(sequence_feed) = self.input_feed(idx, 1).or_else(|| {
                (input_count == 1)
                    .then(|| self.input_feed(idx, 0))
                    .flatten()
            }) else {
                continue;
            };
            if self.source_abs_path(sequence_feed).is_some() {
                continue;
            }
            let Some(intermediate) = self.intermediate_feed(sequence_feed) else {
                continue;
            };
            if intermediate.suffix.is_empty() {
                continue;
            }
            let mut owners = self
                .intermediates
                .iter()
                .copied()
                .filter(|component| component.output_keys.contains(&sequence_feed));
            let (Some(variable), None) = (owners.next(), owners.next()) else {
                continue;
            };
            if !variable.is_variable
                || variable.is_pass_through
                || !variable.unambiguous_declared_output(sequence_feed)
            {
                continue;
            }
            let Some(output_path) = variable.ports.get(&sequence_feed) else {
                continue;
            };
            if output_path.len() < intermediate.suffix.len() {
                continue;
            }
            let driver_path = &output_path[..output_path.len() - intermediate.suffix.len()];
            let has_deeper_input = variable.ports.iter().any(|(key, candidate_path)| {
                variable.input_keys.contains(key)
                    && self.edge_from.contains_key(key)
                    && output_path.starts_with(candidate_path)
                    && candidate_path.len() > driver_path.len()
            });
            if has_deeper_input {
                continue;
            }
            let Some(seq_source) = self.sequence_source_path(sequence_feed) else {
                continue;
            };
            let matching_iteration = iterations.iter().find(|iteration| {
                if !iteration.additional_feeds.is_empty()
                    || !variable.output_keys.contains(&iteration.feed)
                    || variable.ports.get(&iteration.feed).map(Vec::as_slice) != Some(driver_path)
                {
                    return false;
                }
                let resolved = self.resolve_iteration_feed(iteration.feed);
                if resolved.has_key_grouping
                    || resolved.has_start_grouping
                    || resolved.has_adjacent_grouping
                    || resolved.has_end_grouping
                    || resolved.has_block_grouping
                    || resolved.sequence_component.is_some()
                {
                    return false;
                }
                self.iteration_source_path(&resolved).is_some_and(|owner| {
                    seq_source.source == owner.source
                        && seq_source.path.starts_with(&owner.path)
                        && seq_source.path.len() > owner.path.len()
                })
            });
            let Some(iteration) = matching_iteration else {
                continue;
            };
            let mut pending = component.outputs.clone();
            let mut visited = BTreeSet::new();
            let mut sinks = 0usize;
            let mut scoped = !pending.is_empty();
            while let Some(out_key) = pending.pop() {
                if !visited.insert(out_key) {
                    continue;
                }
                for (&to, &from) in self.edge_from {
                    if from != out_key {
                        continue;
                    }
                    if target.input_keys.contains(&to) {
                        if target.ports.get(&to).is_some_and(|path| {
                            path.starts_with(&iteration.target_path)
                                && path.len() > iteration.target_path.len()
                        }) {
                            sinks += 1;
                        } else {
                            scoped = false;
                            break;
                        }
                        continue;
                    }
                    let consumer = self
                        .fn_components
                        .iter()
                        .find(|candidate| candidate.inputs.iter().flatten().any(|&k| k == to));
                    if let Some(consumer) = consumer
                        && !consumer.outputs.is_empty()
                        && (matches!(consumer.kind, 4 | 23)
                            || (consumer.kind == 5
                                && aggregate_op(&consumer.name).is_none()
                                && !is_filter(consumer)
                                && !is_sort(consumer)
                                && !is_sequence_window(consumer)
                                && !is_sequence_producer(consumer)
                                && !is_distinct_values(consumer)
                                && !is_group_starting_with(consumer)
                                && !is_group_adjacent(consumer)
                                && !is_group_ending_with(consumer)
                                && !is_group_into_blocks(consumer)
                                && consumer.name != "group-by"))
                    {
                        pending.extend(consumer.outputs.iter().copied());
                    } else {
                        scoped = false;
                        break;
                    }
                }
                if !scoped {
                    break;
                }
            }
            if scoped && sinks > 0 {
                self.enclosing_scope_variable_counts.insert(idx);
            }
        }
    }

    pub(super) fn aggregate_node_at_anchor(
        &mut self,
        op: AggregateOp,
        idx: usize,
        active_anchor: &[String],
    ) -> Result<Option<Node>, String> {
        self.aggregate_node_inner(op, idx, Some(active_anchor))
    }

    pub(super) fn aggregate_earlier(
        &mut self,
        op: AggregateOp,
        idx: usize,
        active_anchor: Option<&[String]>,
    ) -> Result<AggregateRoute, String> {
        let input_count = self.fn_components[idx].inputs.len();
        let two_pin_item_at = op == AggregateOp::ItemAt
            && input_count == 2
            && self.input_feed(idx, 0).is_some()
            && self.input_feed(idx, 1).is_some();
        let sequence_feed = if two_pin_item_at {
            self.input_feed(idx, 0)
        } else {
            self.input_feed(idx, 1).or_else(|| {
                (input_count == 1)
                    .then(|| self.input_feed(idx, 0))
                    .flatten()
            })
        };
        let Some(sequence_feed) = sequence_feed else {
            return Ok(AggregateRoute::Existing(None));
        };
        // A distinct-values feed needs its own proof even when its input comes
        // from a group or a generated sequence. Those earlier Count routes
        // describe the upstream cardinality, before deduplication.
        if op == AggregateOp::Count
            && self
                .fn_by_output
                .get(&sequence_feed)
                .is_some_and(|&index| self.fn_components[index].name == "distinct-values")
        {
            let arg_feed = self.input_feed(idx, if two_pin_item_at { 1 } else { 2 });
            if let Some(node) =
                self.distinct_scalar_count(idx, active_anchor, sequence_feed, input_count, arg_feed)
            {
                return Ok(AggregateRoute::Existing(Some(node)));
            }
            return Ok(AggregateRoute::PhysicalCount);
        }
        // Source-path resolution retains provenance, not grouping cardinality.
        // Neither the groups output nor the key output may become a physical
        // record count, including when a projection/forward hides the group-by.
        // Proved group-by distinct-group counts (and cross-document filtered
        // counts whose outer context passes through a grouped variable) lower
        // explicitly; unproved grouped sequences still refuse.
        let arg_feed = self.input_feed(idx, if two_pin_item_at { 1 } else { 2 });
        if op == AggregateOp::Count && self.count_sequence_depends_on_group_by(sequence_feed) {
            if let Some(node) =
                self.group_by_count(idx, active_anchor, sequence_feed, input_count, arg_feed)
            {
                return Ok(AggregateRoute::Existing(Some(node)));
            }
            if self.input_feed(idx, 0).is_some()
                && let Some(node) = self.filtered_json_group_count(
                    idx,
                    active_anchor,
                    sequence_feed,
                    input_count,
                    arg_feed,
                )
            {
                return Ok(AggregateRoute::Existing(Some(node)));
            }
            return Err(
                "group-by output requires a distinct-group count, but scalar grouped reduction is unsupported; supply the distinct group total explicitly instead of counting raw records"
                    .into(),
            );
        }
        if arg_feed.is_some_and(|feed| self.join_dependency_any(feed)) {
            return Err("aggregate argument depends on a joined tuple".to_string());
        }
        if two_pin_item_at
            && let Some(node) = arg_feed
                .and_then(|index_feed| self.sequence_item_at_node(sequence_feed, index_feed))
        {
            return Ok(AggregateRoute::Existing(Some(node)));
        }
        let arg = arg_feed.and_then(|feed| self.value_node(feed));
        if op != AggregateOp::ItemAt
            && let Some(node) = self.sequence_aggregate_node(op, sequence_feed, arg)
        {
            return Ok(AggregateRoute::Existing(Some(node)));
        }

        if let Some((join, plan, expression)) = self.join_aggregate_sequence(sequence_feed)? {
            if expression.is_none() && op != AggregateOp::Count {
                return Err("only count can reduce a raw joined tuple sequence".to_string());
            }
            return Ok(AggregateRoute::Existing(Some(Node::JoinAggregate {
                function: op,
                join,
                plan,
                expression,
                arg,
            })));
        }
        if op == AggregateOp::Count
            && self.input_feed(idx, 0).is_some()
            && let Some(node) = self.filtered_json_group_count(
                idx,
                active_anchor,
                sequence_feed,
                input_count,
                arg_feed,
            )
        {
            return Ok(AggregateRoute::Existing(Some(node)));
        }
        if let Some((join, plan, expression)) =
            self.filtered_equality_join_aggregate(sequence_feed, op != AggregateOp::Count)
        {
            return Ok(AggregateRoute::Existing(Some(Node::JoinAggregate {
                function: op,
                join,
                plan,
                expression,
                arg,
            })));
        }
        if op == AggregateOp::Count
            && let Some(node) = self.filtered_json_group_count(
                idx,
                active_anchor,
                sequence_feed,
                input_count,
                arg_feed,
            )
        {
            return Ok(AggregateRoute::Existing(Some(node)));
        }
        if op == AggregateOp::Count
            && (self.owns_filtered_count_index(idx)
                || self.source_abs_path(sequence_feed).is_none())
            && let Some(node) = self.plain_structured_count(
                idx,
                active_anchor,
                sequence_feed,
                input_count,
                arg_feed,
            )
        {
            return Ok(AggregateRoute::Existing(Some(node)));
        }
        if op != AggregateOp::Count
            && let Some(node) = self.filtered_variable_scalar_aggregate(
                op,
                idx,
                active_anchor,
                sequence_feed,
                input_count,
                arg_feed,
            )
        {
            return Ok(AggregateRoute::Existing(Some(node)));
        }
        if op == AggregateOp::Count && self.owns_filtered_count_index(idx) {
            return Ok(AggregateRoute::PhysicalCount);
        }
        Ok(AggregateRoute::Physical {
            input_count,
            sequence_feed,
            arg_feed,
            arg,
        })
    }

    fn count_sequence_depends_on_group_by(&self, feed: u32) -> bool {
        let mut pending = vec![feed];
        let mut visited = std::collections::BTreeSet::new();
        while let Some(feed) = pending.pop() {
            if !visited.insert(feed) {
                continue;
            }
            if let Some(intermediate) = self.intermediate_feed(feed) {
                pending.push(intermediate.feed);
            }
            // Repeating JSON variables with descendant scalar inputs do not yield
            // an `intermediate_feed`, so also trace matching/enclosing inputs directly.
            for variable in self
                .intermediates
                .iter()
                .copied()
                .filter(|component| component.output_keys.contains(&feed))
            {
                if let Some(output_path) = variable.ports.get(&feed) {
                    for (key, candidate_path) in &variable.ports {
                        if variable.input_keys.contains(key)
                            && output_path.starts_with(candidate_path)
                            && let Some(&upstream) = self.edge_from.get(key)
                        {
                            pending.push(upstream);
                        }
                    }
                }
            }
            let Some(&idx) = self.fn_by_output.get(&feed) else {
                continue;
            };
            let component = &self.fn_components[idx];
            if component.library == "core" && component.kind == 5 && component.name == "group-by" {
                return true;
            }
            // A completed scalar reduction is a value, not a forwarding of
            // its input sequence. Do not cross that cardinality boundary.
            if component.kind == 5 && aggregate_op(&component.name).is_some() {
                continue;
            }
            pending.extend(
                component
                    .inputs
                    .iter()
                    .flatten()
                    .filter_map(|input| self.edge_from.get(input).copied()),
            );
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn aggregate_physical_legacy(
        &mut self,
        op: AggregateOp,
        idx: usize,
        active_anchor: Option<&[String]>,
        input_count: usize,
        sequence_feed: u32,
        arg_feed: Option<u32>,
        arg: Option<NodeId>,
    ) -> Result<Option<Node>, String> {
        if op == AggregateOp::Count
            && let Some(source_path) = self.source_abs_path(sequence_feed)
            && let Some(source) = self.sources.get(source_path.source)
            && source.format == ComponentFormat::Edi
            && schema_node_at(&source.schema, &source_path.path)
                .is_some_and(|node| matches!(node.kind, ir::SchemaKind::Group { .. }))
        {
            if super::constructed_variable_driver::declared_producer_count(sequence_feed, self) != 1
                || !source.unambiguous_declared_output(sequence_feed)
                || self.has_source_node_functions(sequence_feed)
            {
                return Err(
                    "structured EDI count requires one unambiguous physical group feed".into(),
                );
            }
            if input_count > 2 || arg_feed.is_some() {
                return Err("structured EDI count does not accept an extra argument".into());
            }
            if source_path.path.is_empty() {
                return Err("structured EDI count requires a named group occurrence path".into());
            }
            if let Some(context_feed) = self.input_feed(idx, 0) {
                let context = self.sequence_source_path(context_feed).ok_or_else(|| {
                    "structured EDI count has an unresolvable context feed".to_string()
                })?;
                if context.source != source_path.source
                    || !source_path.path.starts_with(&context.path)
                {
                    return Err("structured EDI count context must enclose its group feed".into());
                }
            }
            // Count occurrences of the selected group, not its nearest repeated
            // ancestor. A required segment is one occurrence, an absent optional
            // group has none, and nested repetitions flatten only below the
            // receiving scope's active parent frame. No scalar witness is needed:
            // a present segment still counts when all its elements are Null.
            let collection = match active_anchor {
                Some(anchor)
                    if source_path.source > 0
                        && !anchor.starts_with(&self.context_path(&SourcePath {
                            source: source_path.source,
                            path: Vec::new(),
                        })) =>
                {
                    Some(self.context_path(&source_path))
                }
                Some(anchor) => {
                    self.collection_path_at_anchor(source_path.source, &source_path.path, anchor)
                }
                None => self.collection_path(source_path.source, &source_path.path),
            };
            return Ok(collection.map(|collection| Node::Aggregate {
                function: op,
                collection,
                value: Vec::new(),
                expression: None,
                arg: None,
            }));
        }

        if op == AggregateOp::Count {
            let connected = active_anchor.is_some()
                || self.fn_components[idx]
                    .outputs
                    .iter()
                    .any(|output| self.edge_from.values().any(|from| from == output));
            if connected
                && !self.enclosing_scope_variable_counts.contains(&idx)
                && self.sequence_crosses_filter(sequence_feed)
            {
                return Err("filtered Count requires a proved owner and predicate".into());
            }
            if let Some(node) =
                self.json_array_occurrence_count(idx, sequence_feed, input_count, arg_feed)?
            {
                return Ok(Some(node));
            }
            if let Some(source_path) = self.source_abs_path(sequence_feed)
                && let Some(source) = self.sources.get(source_path.source)
                && source.format == ComponentFormat::Json
                && source.is_source
                && !source.is_variable
                && self.input_feed(idx, 0).is_some()
            {
                let ctx = self.validate_json_count_context(idx, &source_path)?;
                if let Some(json_count::CountContext::OtherSource(outer)) = &ctx
                    && let Some(anchor) = active_anchor
                    && self
                        .repeating_context_path(outer)
                        .is_none_or(|outer_anchor| !anchor.starts_with(&outer_anchor))
                {
                    return Err(
                        "Count context from another source is not an active enclosing owner".into(),
                    );
                }
                if matches!(
                    ctx,
                    Some(
                        json_count::CountContext::OtherSource(_)
                            | json_count::CountContext::SingletonInvocation
                    )
                ) {
                    let is_group = schema_node_at(&source.schema, &source_path.path)
                        .is_some_and(|node| matches!(node.kind, ir::SchemaKind::Group { .. }));
                    let (collection_abs, value) = if is_group {
                        (source_path.path.clone(), Vec::new())
                    } else {
                        split_at_innermost_repeating(&source.schema, &source_path.path)
                    };
                    let collection = self.context_path(&SourcePath {
                        source: source_path.source,
                        path: collection_abs,
                    });
                    return Ok(Some(Node::Aggregate {
                        function: op,
                        collection,
                        value,
                        expression: None,
                        arg,
                    }));
                }
            }
        }

        let ordinary = (|| {
            let (collection_source, collection_abs, value, expression) = if let Some(source_path) =
                self.sequence_source_path(sequence_feed)
            {
                let schema = &self.sources.get(source_path.source)?.schema;
                let (collection, value) = split_at_innermost_repeating(schema, &source_path.path);
                (source_path.source, collection, value, None)
            } else if let Some(context) = self
                .input_feed(idx, 0)
                .and_then(|feed| self.sequence_source_path(feed))
            {
                let frame = self.context_path(&context);
                let expression = self.anchored_value_node_in_collection(sequence_feed, &frame)?;
                (context.source, context.path, Vec::new(), Some(expression))
            } else {
                let source_schema = self.sources.first()?.schema.clone();
                let dependencies = self.sequence_dependency_paths(sequence_feed);
                let collection = compatible_collection(&source_schema, &dependencies)?;
                let expression =
                    self.anchored_value_node_in_collection(sequence_feed, &collection)?;
                (0, collection, Vec::new(), Some(expression))
            };

            let collection = match active_anchor {
                Some(anchor) => {
                    self.collection_path_at_anchor(collection_source, &collection_abs, anchor)?
                }
                None => self.collection_path(collection_source, &collection_abs)?,
            };
            Some(Node::Aggregate {
                function: op,
                collection,
                value,
                expression,
                arg,
            })
        })();
        Ok(ordinary)
    }

    /// Recognizes a computed sequence filtered by equality across two physical
    /// collections. The reference application uses this shape for implicit relational joins;
    /// reducing it as either collection alone leaves the other source frame
    /// unavailable while the aggregate expression is evaluated.
    fn filtered_equality_join_aggregate(
        &mut self,
        sequence_feed: u32,
        needs_expression: bool,
    ) -> Option<(JoinId, JoinPlan, Option<NodeId>)> {
        let filter_index = *self.fn_by_output.get(&sequence_feed)?;
        let filter = self.fn_components.get(filter_index)?;
        if !is_filter(filter)
            || filter.output_pins.first().copied().flatten() != Some(sequence_feed)
        {
            return None;
        }
        let value_feed = self.input_feed(filter_index, 0)?;
        let predicate_feed = self.input_feed(filter_index, 1)?;
        let equal_index = *self.fn_by_output.get(&predicate_feed)?;
        let equal = self.fn_components.get(equal_index)?;
        if equal.library != "core" || equal.kind != 5 || equal.name != "equal" {
            return None;
        }

        let left = self.join_key_source(self.input_feed(equal_index, 0)?)?;
        let right = self.join_key_source(self.input_feed(equal_index, 1)?)?;
        if left.source.source == right.source.source {
            return None;
        }
        let (first, second) = if left.source.source < right.source.source {
            (left, right)
        } else {
            (right, left)
        };
        let first_collection = self.collection_path(first.source.source, &first.collection)?;
        let second_collection = self.collection_path(second.source.source, &second.collection)?;
        if first_collection == second_collection {
            return None;
        }
        let join = JoinId::new((1_u64 << 63) | filter_index as u64);
        let joined_collections = [first_collection.clone(), second_collection.clone()];
        let plan = JoinPlan::new(
            JoinSource::new(first_collection.clone()),
            JoinSource::new(second_collection.clone()),
            JoinConditions::new(JoinKey::new(first_collection, first.value, second.value)),
        )
        .ok()?;

        let expression = if needs_expression {
            let frame_paths =
                [first.source, second.source].map(|source| self.context_path(&source));
            let inserted = frame_paths.map(|frame| {
                let inserted = !frame.is_empty() && self.framed.insert(frame.clone());
                (frame, inserted)
            });
            let expression = self.value_node(value_feed);
            for (frame, was_inserted) in inserted {
                if was_inserted {
                    self.framed.remove(&frame);
                }
            }
            Some(self.join_owned_expression(expression?, join, &joined_collections)?)
        } else {
            None
        };
        Some((join, plan, expression))
    }

    fn join_owned_expression(
        &mut self,
        root: NodeId,
        join: JoinId,
        collections: &[Vec<String>],
    ) -> Option<NodeId> {
        fn lower(
            builder: &mut GraphBuilder<'_>,
            node_id: NodeId,
            join: JoinId,
            collections: &[Vec<String>],
            lowered: &mut std::collections::BTreeMap<NodeId, NodeId>,
        ) -> Option<NodeId> {
            if let Some(existing) = lowered.get(&node_id) {
                return Some(*existing);
            }
            let node = builder.graph.nodes.get(&node_id)?.clone();
            let replacement = match node {
                Node::SourceField {
                    path,
                    frame: Some(frame),
                } if collections.contains(&frame) => builder.alloc(Node::JoinField {
                    join,
                    collection: frame,
                    path,
                }),
                Node::Call { function, args } => {
                    let args = args
                        .into_iter()
                        .map(|arg| lower(builder, arg, join, collections, lowered))
                        .collect::<Option<Vec<_>>>()?;
                    builder.alloc(Node::Call { function, args })
                }
                Node::If {
                    condition,
                    then,
                    else_,
                } => {
                    let condition = lower(builder, condition, join, collections, lowered)?;
                    let then = lower(builder, then, join, collections, lowered)?;
                    let else_ = lower(builder, else_, join, collections, lowered)?;
                    builder.alloc(Node::If {
                        condition,
                        then,
                        else_,
                    })
                }
                Node::ValueMap {
                    input,
                    input_type,
                    table,
                    default,
                } => {
                    let input = lower(builder, input, join, collections, lowered)?;
                    builder.alloc(Node::ValueMap {
                        input,
                        input_type,
                        table,
                        default,
                    })
                }
                Node::SourceField { .. } | Node::Const { .. } | Node::RuntimeValue { .. } => {
                    node_id
                }
                _ => return None,
            };
            lowered.insert(node_id, replacement);
            Some(replacement)
        }

        lower(
            self,
            root,
            join,
            collections,
            &mut std::collections::BTreeMap::new(),
        )
    }

    fn join_key_source(&self, feed: u32) -> Option<AggregateJoinKey> {
        let source = self.source_abs_path(feed)?;
        let component = self.sources.get(source.source)?;
        let (collection, value) = split_at_innermost_repeating(&component.schema, &source.path);
        if collection.is_empty()
            || value.is_empty()
            || !schema_node_at(&component.schema, &source.path)
                .is_some_and(|node| !node.repeating && node.is_scalar())
        {
            return None;
        }
        Some(AggregateJoinKey {
            source: SourcePath {
                source: source.source,
                path: collection.clone(),
            },
            collection,
            value,
        })
    }

    fn sequence_dependency_paths(&self, feed: u32) -> Vec<Vec<String>> {
        fn visit(
            builder: &GraphBuilder<'_>,
            feed: u32,
            visited: &mut std::collections::BTreeSet<u32>,
            paths: &mut Vec<Vec<String>>,
        ) {
            if !visited.insert(feed) {
                return;
            }
            if let Some(path) = builder
                .sequence_source_path(feed)
                .filter(|path| path.source == 0)
            {
                paths.push(path.path);
                return;
            }
            let Some(&idx) = builder.fn_by_output.get(&feed) else {
                return;
            };
            let component = &builder.fn_components[idx];
            if aggregate_op(&component.name).is_some() && component.kind == 5
                || is_distinct_values_component(component)
            {
                return;
            }
            for key in component.inputs.iter().flatten() {
                if let Some(&input_feed) = builder.edge_from.get(key) {
                    visit(builder, input_feed, visited, paths);
                }
            }
        }

        let mut paths = Vec::new();
        visit(
            self,
            feed,
            &mut std::collections::BTreeSet::new(),
            &mut paths,
        );
        paths
    }
}

struct AggregateJoinKey {
    source: SourcePath,
    collection: Vec<String>,
    value: Vec<String>,
}
