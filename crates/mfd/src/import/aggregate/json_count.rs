use std::collections::BTreeSet;

use ir::{ScalarType, SchemaKind, Value, XML_TEXT_FIELD};
use mapping::{AggregateOp, Node, NodeId};

use super::super::constructed_variable_driver::declared_producer_count;
use super::super::function::{is_distinct_values, is_filter, map_component_name, parse_constant};
use super::super::graph::GraphBuilder;
use super::super::iteration::split_at_innermost_repeating;
use super::super::presence;
use super::super::schema::{ComponentFormat, JsonArrayRole, SchemaComponent, schema_node_at};
use super::super::source::{MAX_SEQUENCE_HOPS, SourcePath};

const MAX_PREDICATE_DEPTH: usize = 32;
const MAX_PREDICATE_NODES: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum CountContext {
    SameSource(SourcePath),
    OtherSource(SourcePath),
    SingletonInvocation,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScalarExpectation {
    Any,
    NonNullString,
    NullableString,
}

impl GraphBuilder<'_> {
    pub(super) fn sequence_crosses_filter(&self, feed: u32) -> bool {
        let mut pending = vec![feed];
        let mut visited = BTreeSet::new();
        while let Some(feed) = pending.pop() {
            if !visited.insert(feed) || self.source_abs_path(feed).is_some() {
                continue;
            }
            if let Some(intermediate) = self.intermediate_feed(feed) {
                pending.push(intermediate.feed);
            }
            let mut matched_variable = false;
            for variable in self
                .intermediates
                .iter()
                .copied()
                .filter(|component| component.output_keys.contains(&feed))
            {
                matched_variable = true;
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
            if matched_variable {
                continue;
            }
            let Some(&idx) = self.fn_by_output.get(&feed) else {
                continue;
            };
            let component = &self.fn_components[idx];
            if is_filter(component) {
                return true;
            }
            if let Some(next) = self.input_feed(idx, 0) {
                pending.push(next);
            }
        }
        false
    }

    fn is_singleton_json_parser_root(&self, feed: u32) -> bool {
        let object_matches = self
            .json_parsers
            .iter()
            .filter(|parser| parser.object_outputs.contains_key(&feed))
            .count();
        declared_producer_count(feed, self) == 0
            && object_matches == 1
            && self.json_parsers.iter().any(|parser| {
                !parser.schema.repeating
                    && parser.object_outputs.get(&feed).is_some_and(Vec::is_empty)
            })
    }

    /// Resolves a physical source group/root or a bounded acyclic chain of
    /// plain 1:1 constructed intermediate variable structural forwards to its
    /// underlying ordinary JSON/XML source path. Never crosses `filter`,
    /// `group-by`, `first-items`, or ambiguous drivers, including on enclosing
    /// structural ancestors of the variable.
    fn resolve_plain_source_group(&self, feed: u32) -> Option<SourcePath> {
        self.resolve_plain_source_group_inner(feed, MAX_SEQUENCE_HOPS)
    }

    fn resolve_plain_source_group_inner(
        &self,
        feed: u32,
        remaining_hops: usize,
    ) -> Option<SourcePath> {
        if declared_producer_count(feed, self) != 1 || self.has_source_node_functions(feed) {
            return None;
        }
        if let Some(source_path) = self.source_abs_path(feed) {
            let source = *self.sources.get(source_path.source)?;
            if is_ordinary_structured_source(source) && source.unambiguous_declared_output(feed) {
                return Some(source_path);
            }
            return None;
        }
        if remaining_hops == 0 {
            return None;
        }
        let mut owners = self
            .intermediates
            .iter()
            .copied()
            .filter(|component| component.output_keys.contains(&feed));
        let variable = owners.next()?;
        if owners.next().is_some()
            || !variable.is_variable
            || variable.is_pass_through
            || variable.compute_when_key.is_some()
            || variable.dynamic_json.is_some()
            || !variable.unambiguous_declared_output(feed)
        {
            return None;
        }
        let output_path = variable.ports.get(&feed)?;
        let repeating_json_group = variable.format == ComponentFormat::Json
            && schema_node_at(&variable.schema, output_path).is_some_and(|node| node.repeating);
        let mut matching_inputs = variable.ports.iter().filter_map(|(key, path)| {
            (variable.input_keys.contains(key) && path == output_path)
                .then(|| self.edge_from.get(key).copied().map(|edge| (*key, edge)))
                .flatten()
        });
        let (input_key, upstream) = matching_inputs.next()?;
        if matching_inputs.next().is_some() {
            return None;
        }
        // Keep array-container ports distinct from item/object ports on repeating JSON variables
        // and require a proved item/object role on both sides (never a raw array container).
        if repeating_json_group {
            let output_role = variable.json_array_role(feed);
            if !matches!(
                output_role,
                Some(JsonArrayRole::Item | JsonArrayRole::ItemObject)
            ) || output_role != json_array_input_role(variable, input_key)
                || is_json_array_container_feed(self, upstream)
            {
                return None;
            }
        }
        let resolved = self.resolve_plain_source_group_inner(upstream, remaining_hops - 1)?;
        if !self.verify_plain_variable_ancestors(
            variable,
            output_path,
            &resolved,
            remaining_hops - 1,
        ) {
            return None;
        }
        Some(resolved)
    }

    fn verify_plain_variable_ancestors(
        &self,
        variable: &SchemaComponent,
        path: &[String],
        resolved: &SourcePath,
        remaining_hops: usize,
    ) -> bool {
        for prefix_len in 0..path.len() {
            let prefix = &path[..prefix_len];
            let mut drivers = variable.ports.iter().filter_map(|(key, candidate_path)| {
                (variable.input_keys.contains(key) && candidate_path.as_slice() == prefix)
                    .then(|| self.edge_from.get(key).copied().map(|edge| (*key, edge)))
                    .flatten()
            });
            let Some((driver_key, driver_feed)) = drivers.next() else {
                continue;
            };
            if drivers.next().is_some() {
                return false;
            }
            if variable.format == ComponentFormat::Json
                && schema_node_at(&variable.schema, prefix).is_some_and(|node| node.repeating)
                && (!matches!(
                    json_array_input_role(variable, driver_key),
                    Some(JsonArrayRole::Item | JsonArrayRole::ItemObject)
                ) || is_json_array_container_feed(self, driver_feed))
            {
                return false;
            }
            let Some(ancestor) = self.resolve_plain_source_group_inner(driver_feed, remaining_hops)
            else {
                return false;
            };
            if ancestor.source != resolved.source || !resolved.path.starts_with(&ancestor.path) {
                return false;
            }
        }
        true
    }

    /// Resolves a declared scalar output port on a plain constructed variable
    /// to `(underlying_row_source_path, scalar_input_feed, variable_leaf_is_string, variable_leaf_nullable)`.
    fn resolve_variable_scalar_port(&self, feed: u32) -> Option<(SourcePath, u32, bool, bool)> {
        if declared_producer_count(feed, self) != 1 || self.has_source_node_functions(feed) {
            return None;
        }
        let mut owners = self
            .intermediates
            .iter()
            .copied()
            .filter(|component| component.output_keys.contains(&feed));
        let variable = owners.next()?;
        if owners.next().is_some()
            || !variable.is_variable
            || variable.is_pass_through
            || variable.compute_when_key.is_some()
            || variable.dynamic_json.is_some()
            || !matches!(
                variable.format,
                ComponentFormat::Json | ComponentFormat::Xml
            )
            || !variable.unambiguous_declared_output(feed)
        {
            return None;
        }
        let output_path = variable.ports.get(&feed)?;
        let node = schema_node_at(&variable.schema, output_path)?;
        let (is_string, nullable) = match &node.kind {
            SchemaKind::Scalar { ty } if !node.repeating => (
                *ty == ScalarType::String,
                variable.format == ComponentFormat::Json && node.nullable,
            ),
            SchemaKind::Group { .. }
                if !node.repeating && variable.format == ComponentFormat::Xml =>
            {
                let text = node.child(XML_TEXT_FIELD)?;
                if text.repeating {
                    return None;
                }
                match text.kind {
                    SchemaKind::Scalar { ty } => (ty == ScalarType::String, false),
                    _ => return None,
                }
            }
            _ => return None,
        };
        let mut matching_inputs = variable.ports.iter().filter_map(|(key, path)| {
            (variable.input_keys.contains(key) && path == output_path)
                .then(|| self.edge_from.get(key).copied())
                .flatten()
        });
        let scalar_input = matching_inputs.next()?;
        if matching_inputs.next().is_some() {
            return None;
        }
        // Locate the nearest enclosing structural row driver on the variable.
        let mut row_source = None;
        for prefix_len in (0..output_path.len()).rev() {
            let prefix = &output_path[..prefix_len];
            let mut drivers = variable.ports.iter().filter_map(|(key, path)| {
                (variable.input_keys.contains(key) && path.as_slice() == prefix)
                    .then(|| self.edge_from.get(key).copied().map(|edge| (*key, edge)))
                    .flatten()
            });
            let Some((driver_key, driver_feed)) = drivers.next() else {
                continue;
            };
            if drivers.next().is_some() {
                return None;
            }
            if variable.format == ComponentFormat::Json
                && schema_node_at(&variable.schema, prefix).is_some_and(|node| node.repeating)
                && (!matches!(
                    json_array_input_role(variable, driver_key),
                    Some(JsonArrayRole::Item | JsonArrayRole::ItemObject)
                ) || is_json_array_container_feed(self, driver_feed))
            {
                return None;
            }
            let resolved = self.resolve_plain_source_group(driver_feed)?;
            if !self.verify_plain_variable_ancestors(
                variable,
                prefix,
                &resolved,
                MAX_SEQUENCE_HOPS.saturating_sub(1),
            ) {
                return None;
            }
            let src = *self.sources.get(resolved.source)?;
            if !split_at_innermost_repeating(&src.schema, &resolved.path)
                .0
                .is_empty()
            {
                row_source = Some(resolved);
                break;
            }
        }
        let row_source = row_source?;
        Some((row_source, scalar_input, is_string, nullable))
    }

    /// Validates an explicit `parent-context` (`pos="0"`) input on a structured
    /// Count. Accepts:
    /// - an enclosing path in the same source,
    /// - a singleton invocation root from another ordinary source or `JsonParser`,
    /// - a repeating frame in another ordinary source (directly or through plain
    ///   1:1 constructed-variable forwarding) for correlated cross-document Counts.
    pub(super) fn validate_json_count_context(
        &self,
        idx: usize,
        counted: &SourcePath,
    ) -> Result<Option<CountContext>, String> {
        let Some(context_feed) = self.input_feed(idx, 0) else {
            return Ok(None);
        };
        if self.is_singleton_json_parser_root(context_feed) {
            return Ok(Some(CountContext::SingletonInvocation));
        }
        let Some(context) = self.resolve_plain_source_group(context_feed) else {
            return Err(
                "Count context does not resolve to an unambiguous source or variable".into(),
            );
        };
        let ctx_source = self
            .sources
            .get(context.source)
            .ok_or_else(|| "Count context references an unknown source".to_string())?;
        if context.source == counted.source {
            if counted.path.starts_with(&context.path) && context.path.len() < counted.path.len() {
                return Ok(Some(CountContext::SameSource(context)));
            }
            return Err("Count context must strictly enclose the counted path".into());
        }
        if context.path.is_empty() && !ctx_source.schema.repeating {
            return Ok(Some(CountContext::SingletonInvocation));
        }
        let ctx_node = schema_node_at(&ctx_source.schema, &context.path)
            .ok_or_else(|| "Count context path is absent from its schema".to_string())?;
        if matches!(ctx_node.kind, SchemaKind::Group { .. })
            && !split_at_innermost_repeating(&ctx_source.schema, &context.path)
                .0
                .is_empty()
        {
            return Ok(Some(CountContext::OtherSource(context)));
        }
        Err(
            "Count context from another source must be a non-repeating root or repeating group"
                .into(),
        )
    }

    fn collection_shadowed_by_outer(&self, collection: &[String], outer: &SourcePath) -> bool {
        let Some(first) = collection.first() else {
            return true;
        };
        let Some(outer_source) = self.sources.get(outer.source) else {
            return true;
        };
        for len in 0..=outer.path.len() {
            let Some(node) = schema_node_at(&outer_source.schema, &outer.path[..len]) else {
                return true;
            };
            if (len == 0 || node.repeating) && node.child(first).is_some() {
                return true;
            }
        }
        false
    }

    fn unframed_field_shadowed_by_row(&self, field_path: &[String], row: &SourcePath) -> bool {
        let Some(first) = field_path.first() else {
            return true;
        };
        let Some(row_source) = self.sources.get(row.source) else {
            return true;
        };
        for len in 0..=row.path.len() {
            let Some(node) = schema_node_at(&row_source.schema, &row.path[..len]) else {
                return true;
            };
            if (len == 0 || node.repeating) && node.child(first).is_some() {
                return true;
            }
        }
        false
    }

    /// Lowers `Count` over a JSON `<entry name="array">` container port into
    /// `AggregateOp::ArrayCount`, preserving container presence (`1` for `[]` or
    /// `[...]`, `0` for absent or explicit JSON `null`).
    pub(super) fn json_array_occurrence_count(
        &self,
        idx: usize,
        sequence_feed: u32,
        input_count: usize,
        arg_feed: Option<u32>,
    ) -> Result<Option<Node>, String> {
        let Some(source_path) = self.source_abs_path(sequence_feed) else {
            return Ok(None);
        };
        let Some(source) = self.sources.get(source_path.source) else {
            return Ok(None);
        };
        if !is_ordinary_json_source(source)
            || source.json_array_role(sequence_feed) != Some(JsonArrayRole::Array)
        {
            return Ok(None);
        }
        let Some(node) = schema_node_at(&source.schema, &source_path.path) else {
            return Err("JSON array Count target path is absent from schema".into());
        };
        if !node.repeating {
            return Err("JSON array Count port does not address a repeating array".into());
        }
        let has_context = self.input_feed(idx, 0).is_some();
        // Legacy hand-authored fixtures leave context unconnected on non-nullable
        // array ports and expect item counting.
        if !node.container_nullable && !has_context {
            return Ok(None);
        }
        if declared_producer_count(sequence_feed, self) != 1
            || self.has_source_node_functions(sequence_feed)
        {
            return Err("JSON array Count requires one unambiguous physical array port".into());
        }
        if input_count > 2 || arg_feed.is_some() {
            return Err("JSON array Count does not accept an extra argument".into());
        }
        if node.json_array_wrapper
            || node.json_any
            || node.recursive_ref.is_some()
            || node.json_tuple_frame().is_some()
        {
            return Err(
                "JSON array occurrence Count does not support nested array wrappers, tuples, or arbitrary JSON"
                    .into(),
            );
        }
        self.validate_json_count_context(idx, &source_path)?;
        if !node.container_nullable {
            let unambiguous = match source_path.path.split_last() {
                None => true,
                Some((name, parent_path)) => schema_node_at(&source.schema, parent_path)
                    .is_some_and(|parent| presence::json_property_required(parent, name)),
            };
            if !unambiguous {
                return Err(
                    "JSON array occurrence Count requires a container-nullable or required array so absence is distinct from an empty array"
                        .into(),
                );
            }
        }
        Ok(Some(Node::Aggregate {
            function: AggregateOp::ArrayCount,
            collection: self.context_path(&source_path),
            value: Vec::new(),
            expression: None,
            arg: None,
        }))
    }

    /// Proves and lowers a `Count` over a direct `filter` of an ordinary JSON or
    /// XML source repeating group (directly or through plain 1:1 constructed
    /// variables), supporting both same-owner and correlated cross-document
    /// predicates. Returns `None` when unproved so filtered-Count authority
    /// refuses publication rather than dropping the filter.
    pub(super) fn filtered_json_group_count(
        &mut self,
        idx: usize,
        active_anchor: Option<&[String]>,
        sequence_feed: u32,
        input_count: usize,
        arg_feed: Option<u32>,
    ) -> Option<Node> {
        if input_count > 2
            || arg_feed.is_some()
            || declared_producer_count(sequence_feed, self) != 1
        {
            return None;
        }
        let filter_idx = *self.fn_by_output.get(&sequence_feed)?;
        let filter = self.fn_components.get(filter_idx)?;
        if !is_filter(filter) {
            return None;
        }
        let exclude = if filter.output_pins.first().copied().flatten() == Some(sequence_feed) {
            false
        } else if filter.output_pins.get(1).copied().flatten() == Some(sequence_feed) {
            true
        } else {
            return None;
        };
        let row_feed = self.input_feed(filter_idx, 0)?;
        let row_source_path = self.resolve_plain_source_group(row_feed)?;
        let source = *self.sources.get(row_source_path.source)?;
        if source.format == ComponentFormat::Json
            && source.json_array_role(row_feed) == Some(JsonArrayRole::Array)
        {
            return None;
        }
        let row_node = schema_node_at(&source.schema, &row_source_path.path)?;
        if !matches!(row_node.kind, SchemaKind::Group { .. })
            || row_node.json_array_wrapper
            || row_node.json_any
            || row_node.recursive_ref.is_some()
            || row_node.json_tuple_frame().is_some()
        {
            return None;
        }
        if split_at_innermost_repeating(&source.schema, &row_source_path.path)
            .0
            .is_empty()
        {
            return None;
        }
        let ctx = self
            .validate_json_count_context(idx, &row_source_path)
            .ok()?;
        // Single-source direct XML filtered counts remain owned by
        // `filtered_count` (`PhysicalCount`) so its exact refusal profile is preserved.
        if source.format == ComponentFormat::Xml
            && self.source_abs_path(row_feed).is_some()
            && !matches!(
                ctx,
                Some(CountContext::OtherSource(_) | CountContext::SingletonInvocation)
            )
        {
            return None;
        }
        let outer_ctx = match &ctx {
            Some(CountContext::OtherSource(outer)) => Some(outer.clone()),
            _ => None,
        };
        let collection =
            self.count_collection_path(&row_source_path, ctx.as_ref(), active_anchor)?;
        let predicate_feed = self.input_feed(filter_idx, 1)?;
        let mut active = BTreeSet::new();
        let mut visited = 0usize;
        let mut condition = self.lower_group_scalar_expr(
            predicate_feed,
            &row_source_path,
            outer_ctx.as_ref(),
            ScalarExpectation::Any,
            None,
            0,
            &mut active,
            &mut visited,
        )?;
        if exclude {
            condition = self.alloc(Node::Call {
                function: "not".into(),
                args: vec![condition],
            });
        }
        let one = self.alloc(Node::Const {
            value: Value::Int(1),
        });
        let zero = self.alloc(Node::Const {
            value: Value::Int(0),
        });
        let contribution = self.alloc(Node::If {
            condition,
            then: one,
            else_: zero,
        });
        Some(Node::Aggregate {
            function: AggregateOp::Sum,
            collection,
            value: Vec::new(),
            expression: Some(contribution),
            arg: None,
        })
    }

    /// Proves and lowers an unfiltered `Count` over:
    /// 1. A plain 1:1 constructed intermediate variable repeating group or an
    ///    ordinary JSON physical repeating group (not a JSON array container), or
    /// 2. A plain constructed intermediate variable scalar port (counting rows
    ///    where the lowered scalar value is present, excluding missing/JSON null).
    ///
    /// This recovers plain Counts that were transitively marked by negative
    /// filter routing (for example downstream of a gated `FileInstance` input)
    /// while refusing any sequence whose variable ancestry crosses a `filter`,
    /// `group-by`, or ambiguous producer. Direct XML/EDI physical Counts stay on
    /// their existing authority paths.
    pub(super) fn plain_structured_count(
        &mut self,
        idx: usize,
        active_anchor: Option<&[String]>,
        sequence_feed: u32,
        input_count: usize,
        arg_feed: Option<u32>,
    ) -> Option<Node> {
        if input_count > 2
            || arg_feed.is_some()
            || declared_producer_count(sequence_feed, self) != 1
            || self.has_source_node_functions(sequence_feed)
        {
            return None;
        }

        // Case 1: Plain repeating group (constructed variable or ordinary JSON source).
        if let Some(row_source_path) = self.resolve_plain_source_group(sequence_feed) {
            let source = *self.sources.get(row_source_path.source)?;
            if self.source_abs_path(sequence_feed).is_some()
                && (source.format != ComponentFormat::Json
                    || source.json_array_role(sequence_feed) == Some(JsonArrayRole::Array))
            {
                return None;
            }
            let row_node = schema_node_at(&source.schema, &row_source_path.path)?;
            if !matches!(row_node.kind, SchemaKind::Group { .. })
                || !row_node.repeating
                || row_node.json_array_wrapper
                || row_node.json_any
                || row_node.recursive_ref.is_some()
                || row_node.json_tuple_frame().is_some()
            {
                return None;
            }
            let ctx = self
                .validate_json_count_context(idx, &row_source_path)
                .ok()?;
            let collection =
                self.count_collection_path(&row_source_path, ctx.as_ref(), active_anchor)?;
            return Some(Node::Aggregate {
                function: AggregateOp::Count,
                collection,
                value: Vec::new(),
                expression: None,
                arg: None,
            });
        }

        // Case 2: Plain constructed variable scalar output port (presence count).
        let (row_source_path, scalar_input, _, _) =
            self.resolve_variable_scalar_port(sequence_feed)?;
        let source = *self.sources.get(row_source_path.source)?;
        let row_node = schema_node_at(&source.schema, &row_source_path.path)?;
        if !matches!(row_node.kind, SchemaKind::Group { .. })
            || row_node.json_array_wrapper
            || row_node.json_any
            || row_node.recursive_ref.is_some()
            || row_node.json_tuple_frame().is_some()
        {
            return None;
        }
        let (repeating, _) = split_at_innermost_repeating(&source.schema, &row_source_path.path);
        if repeating.is_empty() {
            return None;
        }
        let repeating_row = SourcePath {
            source: row_source_path.source,
            path: repeating,
        };
        let ctx = self.validate_json_count_context(idx, &repeating_row).ok()?;
        let outer_ctx = match &ctx {
            Some(CountContext::OtherSource(outer)) => Some(outer.clone()),
            _ => None,
        };
        let collection = self.count_collection_path(&repeating_row, ctx.as_ref(), active_anchor)?;
        let mut active = BTreeSet::new();
        let mut visited = 0usize;
        let expr = self.lower_group_scalar_expr(
            scalar_input,
            &repeating_row,
            outer_ctx.as_ref(),
            ScalarExpectation::Any,
            None,
            0,
            &mut active,
            &mut visited,
        )?;
        let present = self.alloc(Node::Call {
            function: "exists".into(),
            args: vec![expr],
        });
        let one = self.alloc(Node::Const {
            value: Value::Int(1),
        });
        let zero = self.alloc(Node::Const {
            value: Value::Int(0),
        });
        let contribution = self.alloc(Node::If {
            condition: present,
            then: one,
            else_: zero,
        });
        Some(Node::Aggregate {
            function: AggregateOp::Sum,
            collection,
            value: Vec::new(),
            expression: Some(contribution),
            arg: None,
        })
    }

    /// Proves and lowers `count(distinct-values(...))` for:
    /// 1. Plain constructed intermediate variable String fields (XML or JSON,
    ///    including nullable JSON String feeds with JSON null/absent excluded)
    ///    whose row driver resolves to one ordinary physical repeating group, and
    /// 2. Direct JSON physical String sequences (nullable or non-nullable,
    ///    optionally filtered, excluding JSON null and absent items).
    ///
    /// Single-source direct XML physical scalar distinct counts remain owned by
    /// `filtered_count` (`PhysicalCount`) so its exact refusal profile is preserved.
    pub(super) fn distinct_scalar_count(
        &mut self,
        idx: usize,
        active_anchor: Option<&[String]>,
        sequence_feed: u32,
        input_count: usize,
        arg_feed: Option<u32>,
    ) -> Option<Node> {
        if input_count > 2
            || arg_feed.is_some()
            || declared_producer_count(sequence_feed, self) != 1
        {
            return None;
        }
        let distinct_idx = *self.fn_by_output.get(&sequence_feed)?;
        let head = self.fn_components.get(distinct_idx)?;
        if !is_distinct_values(head)
            || !head.raw_filtered_count_pins_valid
            || !head.raw_single_output_valid
        {
            return None;
        }
        let distinct_input = self.input_feed(distinct_idx, 0)?;

        // Branch A: constructed variable declared String output port.
        if let Some((row_source_path, scalar_input, is_string, _nullable)) =
            self.resolve_variable_scalar_port(distinct_input)
        {
            if !is_string {
                return None;
            }
            let ctx = self
                .validate_json_count_context(idx, &row_source_path)
                .ok()?;
            let outer_ctx = match &ctx {
                Some(CountContext::OtherSource(outer)) => Some(outer.clone()),
                _ => None,
            };
            let source = *self.sources.get(row_source_path.source)?;
            let (repeating, _) =
                split_at_innermost_repeating(&source.schema, &row_source_path.path);
            if repeating.is_empty() {
                return None;
            }
            let repeating_row = SourcePath {
                source: row_source_path.source,
                path: repeating,
            };
            let collection =
                self.count_collection_path(&repeating_row, ctx.as_ref(), active_anchor)?;
            let mut active = BTreeSet::new();
            let mut visited = 0usize;
            let expr = self.lower_group_scalar_expr(
                scalar_input,
                &repeating_row,
                outer_ctx.as_ref(),
                ScalarExpectation::NullableString,
                None,
                0,
                &mut active,
                &mut visited,
            )?;
            return Some(Node::Aggregate {
                function: AggregateOp::CountDistinctText,
                collection,
                value: Vec::new(),
                expression: Some(expr),
                arg: None,
            });
        }

        // Branch B: direct JSON string sequence (nullable or non-nullable, optionally filtered).
        let (selected_feed, predicate_feed, exclude) = if let Some(&filter_idx) =
            self.fn_by_output.get(&distinct_input)
            && let Some(filter) = self.fn_components.get(filter_idx)
            && is_filter(filter)
            && filter.raw_filtered_count_pins_valid
        {
            let exclude = if filter.output_pins.first().copied().flatten() == Some(distinct_input) {
                false
            } else if filter.output_pins.get(1).copied().flatten() == Some(distinct_input) {
                true
            } else {
                return None;
            };
            (
                self.input_feed(filter_idx, 0)?,
                Some(self.input_feed(filter_idx, 1)?),
                exclude,
            )
        } else {
            (distinct_input, None, false)
        };

        if declared_producer_count(selected_feed, self) != 1
            || self.has_source_node_functions(selected_feed)
        {
            return None;
        }
        let selected_path = self.source_abs_path(selected_feed)?;
        let source = *self.sources.get(selected_path.source)?;
        if !is_ordinary_json_source(source) || !source.unambiguous_declared_output(selected_feed) {
            return None;
        }
        let leaf = schema_node_at(&source.schema, &selected_path.path)?;
        if !matches!(
            leaf.kind,
            SchemaKind::Scalar {
                ty: ScalarType::String
            }
        ) {
            return None;
        }
        let (repeating, suffix) = split_at_innermost_repeating(&source.schema, &selected_path.path);
        if repeating.is_empty() {
            return None;
        }
        let row_source_path = SourcePath {
            source: selected_path.source,
            path: repeating,
        };
        let ctx = self
            .validate_json_count_context(idx, &row_source_path)
            .ok()?;
        let outer_ctx = match &ctx {
            Some(CountContext::OtherSource(outer)) => Some(outer.clone()),
            _ => None,
        };
        let collection =
            self.count_collection_path(&row_source_path, ctx.as_ref(), active_anchor)?;
        let field = self.alloc(Node::SourceField {
            frame: Some(self.context_path(&row_source_path)),
            path: suffix,
        });
        let normalized = if leaf.nullable {
            let null = self.alloc(Node::Const { value: Value::Null });
            self.alloc(Node::Call {
                function: "substitute_missing".into(),
                args: vec![field, null],
            })
        } else {
            field
        };
        let selected_expr = if let Some(pred_feed) = predicate_feed {
            let mut active = BTreeSet::new();
            let mut visited = 0usize;
            let mut cond = self.lower_group_scalar_expr(
                pred_feed,
                &row_source_path,
                outer_ctx.as_ref(),
                ScalarExpectation::Any,
                Some(selected_feed),
                0,
                &mut active,
                &mut visited,
            )?;
            if exclude {
                cond = self.alloc(Node::Call {
                    function: "not".into(),
                    args: vec![cond],
                });
            }
            let null = self.alloc(Node::Const { value: Value::Null });
            let selected = self.alloc(Node::If {
                condition: cond,
                then: normalized,
                else_: null,
            });
            let present = self.alloc(Node::Call {
                function: "exists".into(),
                args: vec![field],
            });
            self.alloc(Node::If {
                condition: present,
                then: selected,
                else_: null,
            })
        } else {
            normalized
        };
        Some(Node::Aggregate {
            function: AggregateOp::CountDistinctText,
            collection,
            value: Vec::new(),
            expression: Some(selected_expr),
            arg: None,
        })
    }

    pub(super) fn repeating_context_path(&self, ctx: &SourcePath) -> Option<Vec<String>> {
        let source = self.sources.get(ctx.source)?;
        let (repeating, _) = split_at_innermost_repeating(&source.schema, &ctx.path);
        Some(self.context_path(&SourcePath {
            source: ctx.source,
            path: repeating,
        }))
    }

    fn count_collection_path(
        &self,
        row_source_path: &SourcePath,
        ctx: Option<&CountContext>,
        active_anchor: Option<&[String]>,
    ) -> Option<Vec<String>> {
        match ctx {
            Some(CountContext::OtherSource(outer)) => {
                if let Some(anchor) = active_anchor {
                    let outer_anchor = self.repeating_context_path(outer)?;
                    if !anchor.starts_with(&outer_anchor) {
                        return None;
                    }
                }
                let collection = self.context_path(row_source_path);
                if self.collection_shadowed_by_outer(&collection, outer) {
                    return None;
                }
                Some(collection)
            }
            Some(CountContext::SingletonInvocation) => Some(self.context_path(row_source_path)),
            Some(CountContext::SameSource(same)) => {
                let source = self.sources.get(same.source)?;
                let (same_repeating, _) = split_at_innermost_repeating(&source.schema, &same.path);
                let ctx_anchor = self.context_path(&SourcePath {
                    source: same.source,
                    path: same_repeating.clone(),
                });
                if let Some(anchor) = active_anchor {
                    if !same_repeating.is_empty() && !anchor.starts_with(&ctx_anchor) {
                        return None;
                    }
                    self.collection_path_at_anchor(
                        row_source_path.source,
                        &row_source_path.path,
                        anchor,
                    )
                } else {
                    self.collection_path_at_anchor(
                        row_source_path.source,
                        &row_source_path.path,
                        &ctx_anchor,
                    )
                }
            }
            None => {
                if let Some(anchor) = active_anchor {
                    self.collection_path_at_anchor(
                        row_source_path.source,
                        &row_source_path.path,
                        anchor,
                    )
                } else {
                    self.collection_path(row_source_path.source, &row_source_path.path)
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_group_scalar_expr(
        &mut self,
        feed: u32,
        row: &SourcePath,
        outer: Option<&SourcePath>,
        expectation: ScalarExpectation,
        guarded_present: Option<u32>,
        depth: usize,
        active: &mut BTreeSet<u32>,
        visited: &mut usize,
    ) -> Option<NodeId> {
        *visited += 1;
        if depth > MAX_PREDICATE_DEPTH
            || *visited > MAX_PREDICATE_NODES
            || !active.insert(feed)
            || declared_producer_count(feed, self) != 1
        {
            return None;
        }
        let result = self.lower_group_scalar_expr_inner(
            feed,
            row,
            outer,
            expectation,
            guarded_present,
            depth,
            active,
            visited,
        );
        active.remove(&feed);
        result
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_group_scalar_expr_inner(
        &mut self,
        feed: u32,
        row: &SourcePath,
        outer: Option<&SourcePath>,
        expectation: ScalarExpectation,
        guarded_present: Option<u32>,
        depth: usize,
        active: &mut BTreeSet<u32>,
        visited: &mut usize,
    ) -> Option<NodeId> {
        if let Some(field_path) = self.source_abs_path(feed) {
            if self.has_source_node_functions(feed) {
                return None;
            }
            let source = *self.sources.get(field_path.source)?;
            if !is_ordinary_structured_source(source) || !source.unambiguous_declared_output(feed) {
                return None;
            }
            let resolved_field = self.source_value_path(field_path.source, field_path.path);
            let leaf = schema_node_at(&source.schema, &resolved_field.path)?;
            if leaf.repeating || !leaf.is_scalar() {
                return None;
            }
            let is_nullable_json_string = source.format == ComponentFormat::Json && leaf.nullable;
            if expectation != ScalarExpectation::Any {
                let is_str = matches!(
                    leaf.kind,
                    SchemaKind::Scalar {
                        ty: ScalarType::String
                    }
                );
                if !is_str {
                    return None;
                }
                if expectation == ScalarExpectation::NonNullString
                    && is_nullable_json_string
                    && guarded_present != Some(feed)
                {
                    return None;
                }
            }
            let (repeating, suffix) =
                split_at_innermost_repeating(&source.schema, &resolved_field.path);
            if resolved_field.source == row.source {
                if !row.path.starts_with(&repeating) {
                    return None;
                }
            } else if let Some(outer) = outer
                && resolved_field.source == outer.source
            {
                if !outer.path.starts_with(&repeating) {
                    return None;
                }
            } else {
                return None;
            }
            let frame = if repeating.is_empty() {
                None
            } else {
                Some(self.context_path(&SourcePath {
                    source: resolved_field.source,
                    path: repeating,
                }))
            };
            let path = if frame.is_some() {
                suffix
            } else {
                let unframed = self.context_path(&resolved_field);
                if resolved_field.source != row.source
                    && self.unframed_field_shadowed_by_row(&unframed, row)
                {
                    return None;
                }
                unframed
            };
            let field = self.alloc(Node::SourceField { path, frame });
            if expectation == ScalarExpectation::NullableString && is_nullable_json_string {
                let null = self.alloc(Node::Const { value: Value::Null });
                return Some(self.alloc(Node::Call {
                    function: "substitute_missing".into(),
                    args: vec![field, null],
                }));
            }
            return Some(field);
        }

        // Plain 1:1 constructed-variable scalar output (e.g. an outer variable
        // key field or inner row variable field).
        if let Some((var_row, scalar_input, is_string, nullable)) =
            self.resolve_variable_scalar_port(feed)
        {
            if expectation == ScalarExpectation::NonNullString && (!is_string || nullable)
                || expectation == ScalarExpectation::NullableString && !is_string
            {
                return None;
            }
            let var_source = self.sources.get(var_row.source)?;
            let (var_repeating, _) =
                split_at_innermost_repeating(&var_source.schema, &var_row.path);
            let allowed = (var_row.source == row.source && row.path.starts_with(&var_repeating))
                || outer.is_some_and(|o| {
                    var_row.source == o.source && o.path.starts_with(&var_repeating)
                });
            if !allowed {
                return None;
            }
            return self.lower_group_scalar_expr(
                scalar_input,
                row,
                outer,
                expectation,
                guarded_present,
                depth + 1,
                active,
                visited,
            );
        }

        let &fn_idx = self.fn_by_output.get(&feed)?;
        let component = self.fn_components.get(fn_idx)?;
        if component.library == "core" && component.kind == 2 && component.name == "constant" {
            if !component.raw_single_output_valid || component.inputs.iter().any(Option::is_some) {
                return None;
            }
            let (text, datatype) = component.constant.as_ref()?;
            if expectation != ScalarExpectation::Any && datatype != "string" {
                return None;
            }
            let valid = match datatype.as_str() {
                "string" => true,
                "integer" | "int" | "long" => text.parse::<i64>().is_ok(),
                "decimal" | "double" | "float" => text.parse::<f64>().is_ok_and(f64::is_finite),
                "boolean" => matches!(text.as_str(), "true" | "false" | "1" | "0"),
                _ => false,
            };
            if !valid {
                return None;
            }
            return Some(self.alloc(Node::Const {
                value: parse_constant(text, datatype),
            }));
        }

        // Scalar `core:filter` (kind=3): yields the guarded scalar value when
        // present and matching the predicate, or `Value::Null` otherwise.
        if is_filter(component) {
            if expectation == ScalarExpectation::NonNullString || component.inputs.len() != 2 {
                return None;
            }
            let exclude = if component.output_pins.first().copied().flatten() == Some(feed) {
                false
            } else if component.output_pins.get(1).copied().flatten() == Some(feed) {
                true
            } else {
                return None;
            };
            let val_feed = self.input_feed(fn_idx, 0)?;
            let pred_feed = self.input_feed(fn_idx, 1)?;
            let val = self.lower_group_scalar_expr(
                val_feed,
                row,
                outer,
                expectation,
                guarded_present,
                depth + 1,
                active,
                visited,
            )?;
            let mut cond = self.lower_group_scalar_expr(
                pred_feed,
                row,
                outer,
                ScalarExpectation::Any,
                Some(val_feed),
                depth + 1,
                active,
                visited,
            )?;
            if exclude {
                cond = self.alloc(Node::Call {
                    function: "not".into(),
                    args: vec![cond],
                });
            }
            let null = self.alloc(Node::Const { value: Value::Null });
            let selected = self.alloc(Node::If {
                condition: cond,
                then: val,
                else_: null,
            });
            let present = self.alloc(Node::Call {
                function: "exists".into(),
                args: vec![val],
            });
            return Some(self.alloc(Node::If {
                condition: present,
                then: selected,
                else_: null,
            }));
        }

        // Support `core:if-else` (kind=4) with 1 condition + 1 then + 1 else branch.
        if component.library == "core" && component.kind == 4 && component.name == "if-else" {
            if !component.raw_single_output_valid || component.inputs.len() != 3 {
                return None;
            }
            let cond_feed = self.input_feed(fn_idx, 0)?;
            let then_feed = self.input_feed(fn_idx, 1)?;
            let else_feed = self.input_feed(fn_idx, 2)?;
            let condition = self.lower_group_scalar_expr(
                cond_feed,
                row,
                outer,
                ScalarExpectation::Any,
                guarded_present,
                depth + 1,
                active,
                visited,
            )?;
            let then = self.lower_group_scalar_expr(
                then_feed,
                row,
                outer,
                expectation,
                guarded_present,
                depth + 1,
                active,
                visited,
            )?;
            let else_ = self.lower_group_scalar_expr(
                else_feed,
                row,
                outer,
                expectation,
                guarded_present,
                depth + 1,
                active,
                visited,
            )?;
            return Some(self.alloc(Node::If {
                condition,
                then,
                else_,
            }));
        }

        if component.kind != 5 || !component.raw_single_output_valid {
            return None;
        }

        if component.library == "core" && component.name == "position" {
            if expectation != ScalarExpectation::Any || component.inputs.len() != 1 {
                return None;
            }
            let pos_feed = self.input_feed(fn_idx, 0)?;
            let pos_source = self.resolve_plain_source_group(pos_feed)?;
            let pos_schema = &self.sources.get(pos_source.source)?.schema;
            let (repeating, suffix) = split_at_innermost_repeating(pos_schema, &pos_source.path);
            if repeating.is_empty() || !suffix.is_empty() {
                return None;
            }
            let in_scope = (pos_source.source == row.source && row.path.starts_with(&repeating))
                || outer.is_some_and(|o| {
                    pos_source.source == o.source && o.path.starts_with(&repeating)
                });
            if !in_scope {
                return None;
            }
            let collection = self.context_path(&SourcePath {
                source: pos_source.source,
                path: repeating,
            });
            return Some(self.alloc(Node::Position { collection }));
        }

        if component.library == "core" && component.name == "count" {
            if expectation != ScalarExpectation::Any {
                return None;
            }
            let input_count = component.inputs.len();
            if input_count > 2 || self.input_feed(fn_idx, 2).is_some() {
                return None;
            }
            if let Some(ctx_feed) = self.input_feed(fn_idx, 0) {
                let ctx = self.resolve_plain_source_group(ctx_feed)?;
                if ctx.source != row.source || !row.path.starts_with(&ctx.path) {
                    return None;
                }
            }
            let seq_feed = self.input_feed(fn_idx, 1)?;
            if declared_producer_count(seq_feed, self) != 1
                || self.has_source_node_functions(seq_feed)
            {
                return None;
            }
            let child = self.source_abs_path(seq_feed)?;
            if child.source != row.source
                || !child.path.starts_with(&row.path)
                || child.path.len() <= row.path.len()
            {
                return None;
            }
            let source = *self.sources.get(child.source)?;
            if !source.unambiguous_declared_output(seq_feed) {
                return None;
            }
            if source.format == ComponentFormat::Json
                && source.json_array_role(seq_feed) == Some(JsonArrayRole::Array)
            {
                let node = self
                    .json_array_occurrence_count(fn_idx, seq_feed, input_count, None)
                    .ok()??;
                return Some(self.alloc(node));
            }
            let child_node = schema_node_at(&source.schema, &child.path)?;
            if !child_node.repeating
                || child_node.json_array_wrapper
                || child_node.json_any
                || child_node.recursive_ref.is_some()
                || child_node.json_tuple_frame().is_some()
            {
                return None;
            }
            return Some(self.alloc(Node::Aggregate {
                function: AggregateOp::Count,
                collection: child.path[row.path.len()..].to_vec(),
                value: Vec::new(),
                expression: None,
                arg: None,
            }));
        }

        let canonical = map_component_name(component)?.to_string();
        let (arity_ok, produces_string, arg_expectation) =
            match (component.library.as_str(), canonical.as_str()) {
                (
                    "core",
                    "equal" | "not_equal" | "less_than" | "less_or_equal" | "greater_than"
                    | "greater_or_equal",
                ) => (component.inputs.len() == 2, false, ScalarExpectation::Any),
                ("core", "and" | "or") => {
                    (component.inputs.len() >= 2, false, ScalarExpectation::Any)
                }
                ("core", "not" | "exists") | ("core" | "lang", "is_empty") => {
                    (component.inputs.len() == 1, false, ScalarExpectation::Any)
                }
                ("core", "to_number") => {
                    (component.inputs.len() == 1, false, ScalarExpectation::Any)
                }
                ("core", "string") => (component.inputs.len() == 1, true, ScalarExpectation::Any),
                ("core", "concat") => (!component.inputs.is_empty(), true, ScalarExpectation::Any),
                ("core" | "lang", "trim" | "left_trim" | "right_trim" | "normalize_space") => (
                    component.inputs.len() == 1,
                    true,
                    ScalarExpectation::NonNullString,
                ),
                ("core" | "db", "substitute_missing") => (
                    component.inputs.len() == 2,
                    expectation != ScalarExpectation::Any,
                    expectation,
                ),
                _ => return None,
            };
        if !arity_ok || (expectation != ScalarExpectation::Any && !produces_string) {
            return None;
        }
        let arity = component.inputs.len();
        let mut arg_feeds = Vec::with_capacity(arity);
        for pos in 0..arity {
            arg_feeds.push(self.input_feed(fn_idx, pos)?);
        }
        let mut args = Vec::with_capacity(arity);
        for arg_feed in arg_feeds {
            args.push(self.lower_group_scalar_expr(
                arg_feed,
                row,
                outer,
                arg_expectation,
                guarded_present,
                depth + 1,
                active,
                visited,
            )?);
        }
        Some(self.alloc(Node::Call {
            function: canonical,
            args,
        }))
    }
}

fn json_array_input_role(variable: &SchemaComponent, key: u32) -> Option<JsonArrayRole> {
    variable.unambiguous_declared_input(key).then(|| {
        variable
            .port_declarations
            .as_ref()
            .and_then(|facts| facts.json_array_role(key))
    })?
}

fn is_json_array_container_feed(builder: &GraphBuilder<'_>, feed: u32) -> bool {
    builder.source_abs_path(feed).is_some_and(|source_path| {
        builder
            .sources
            .get(source_path.source)
            .is_some_and(|source| {
                source.format == ComponentFormat::Json
                    && source.json_array_role(feed) == Some(JsonArrayRole::Array)
            })
    })
}

fn is_ordinary_json_source(source: &SchemaComponent) -> bool {
    source.format == ComponentFormat::Json && is_ordinary_structured_source(source)
}

fn is_ordinary_structured_source(source: &SchemaComponent) -> bool {
    matches!(source.format, ComponentFormat::Json | ComponentFormat::Xml)
        && source.is_source
        && !source.is_variable
        && !source.is_pass_through
        && source.compute_when_key.is_none()
        && source.dynamic_json.is_none()
}
