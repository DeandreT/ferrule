use std::collections::BTreeSet;

use ir::{SchemaKind, Value};
use mapping::{AggregateOp, Node, NodeId};

use super::super::constructed_variable_driver::declared_producer_count;
use super::super::function::{is_filter, map_component_name, parse_constant};
use super::super::graph::GraphBuilder;
use super::super::iteration::split_at_innermost_repeating;
use super::super::presence;
use super::super::schema::{ComponentFormat, JsonArrayRole, SchemaComponent, schema_node_at};
use super::super::source::SourcePath;

const MAX_PREDICATE_DEPTH: usize = 32;
const MAX_PREDICATE_NODES: usize = 128;

impl GraphBuilder<'_> {
    pub(super) fn sequence_crosses_filter(&self, mut feed: u32) -> bool {
        let mut visited = BTreeSet::new();
        while visited.insert(feed) {
            if self.source_abs_path(feed).is_some() {
                return false;
            }
            if let Some(intermediate) = self.intermediate_feed(feed) {
                feed = intermediate.feed;
                continue;
            }
            let Some(&idx) = self.fn_by_output.get(&feed) else {
                return false;
            };
            let component = &self.fn_components[idx];
            if is_filter(component) {
                return true;
            }
            let Some(next) = self.input_feed(idx, 0) else {
                return false;
            };
            feed = next;
        }
        false
    }

    /// Validates an explicit `parent-context` (`pos="0"`) input on a JSON `Count`.
    /// Accepts either an enclosing path in the same source or a singleton
    /// invocation root from another ordinary source.
    pub(super) fn validate_json_count_context(
        &self,
        idx: usize,
        counted: &SourcePath,
    ) -> Result<Option<SourcePath>, String> {
        let Some(context_feed) = self.input_feed(idx, 0) else {
            return Ok(None);
        };
        if declared_producer_count(context_feed, self) != 1
            || self.has_source_node_functions(context_feed)
        {
            return Err("JSON Count context requires one unambiguous physical source port".into());
        }
        let context = self.source_abs_path(context_feed).ok_or_else(|| {
            "JSON Count context does not resolve to a physical source".to_string()
        })?;
        let ctx_source = self
            .sources
            .get(context.source)
            .ok_or_else(|| "JSON Count context references an unknown source".to_string())?;
        if !ctx_source.unambiguous_declared_output(context_feed) {
            return Err("JSON Count context port is ambiguously declared".into());
        }
        if context.source == counted.source {
            if counted.path.starts_with(&context.path) && context.path.len() < counted.path.len() {
                return Ok(Some(context));
            }
            return Err("JSON Count context must strictly enclose the counted path".into());
        }
        if context.path.is_empty()
            && !ctx_source.schema.repeating
            && ctx_source.is_source
            && !ctx_source.is_variable
            && !ctx_source.is_pass_through
        {
            return Ok(Some(context));
        }
        Err("JSON Count context from another source must be a non-repeating root".into())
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

    /// Proves and lowers a `Count` over a direct `filter` of an ordinary JSON
    /// source group (primary or named) into a conditional `Sum` preserving both
    /// the named owner and the filter predicate. Returns `None` when unproved so
    /// filtered-Count authority refuses publication rather than dropping the filter.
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
        if declared_producer_count(row_feed, self) != 1 || self.has_source_node_functions(row_feed)
        {
            return None;
        }
        let row_source_path = self.source_abs_path(row_feed)?;
        let source = *self.sources.get(row_source_path.source)?;
        if !is_ordinary_json_source(source)
            || !source.unambiguous_declared_output(row_feed)
            || source.json_array_role(row_feed) == Some(JsonArrayRole::Array)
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
        let collection = if ctx
            .as_ref()
            .is_some_and(|ctx| ctx.source != row_source_path.source)
        {
            self.context_path(&row_source_path)
        } else if let Some(anchor) = active_anchor {
            self.collection_path_at_anchor(row_source_path.source, &row_source_path.path, anchor)?
        } else if let Some(ctx) = &ctx {
            let ctx_anchor = self.context_path(ctx);
            self.collection_path_at_anchor(
                row_source_path.source,
                &row_source_path.path,
                &ctx_anchor,
            )?
        } else {
            self.context_path(&row_source_path)
        };
        let predicate_feed = self.input_feed(filter_idx, 1)?;
        let mut active = BTreeSet::new();
        let mut visited = 0usize;
        let mut condition = self.lower_json_group_filter_predicate(
            predicate_feed,
            &row_source_path,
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

    fn lower_json_group_filter_predicate(
        &mut self,
        feed: u32,
        row: &SourcePath,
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
        let result =
            self.lower_json_group_filter_predicate_inner(feed, row, depth, active, visited);
        active.remove(&feed);
        result
    }

    fn lower_json_group_filter_predicate_inner(
        &mut self,
        feed: u32,
        row: &SourcePath,
        depth: usize,
        active: &mut BTreeSet<u32>,
        visited: &mut usize,
    ) -> Option<NodeId> {
        if let Some(field_path) = self.source_abs_path(feed) {
            if field_path.source != row.source || self.has_source_node_functions(feed) {
                return None;
            }
            let source = *self.sources.get(field_path.source)?;
            if !source.unambiguous_declared_output(feed) {
                return None;
            }
            let leaf = schema_node_at(&source.schema, &field_path.path)?;
            if leaf.repeating || !leaf.is_scalar() {
                return None;
            }
            let (repeating, suffix) =
                split_at_innermost_repeating(&source.schema, &field_path.path);
            if !row.path.starts_with(&repeating) {
                return None;
            }
            let frame = if repeating.is_empty() {
                None
            } else {
                Some(self.context_path(&SourcePath {
                    source: field_path.source,
                    path: repeating,
                }))
            };
            let path = if frame.is_some() {
                suffix
            } else {
                self.context_path(&field_path)
            };
            return Some(self.alloc(Node::SourceField { path, frame }));
        }

        let &fn_idx = self.fn_by_output.get(&feed)?;
        let component = self.fn_components.get(fn_idx)?;
        if component.library == "core" && component.kind == 2 && component.name == "constant" {
            if !component.raw_single_output_valid || component.inputs.iter().any(Option::is_some) {
                return None;
            }
            let (text, datatype) = component.constant.as_ref()?;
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

        if component.kind != 5 || !component.raw_single_output_valid {
            return None;
        }

        if component.library == "core" && component.name == "count" {
            let input_count = component.inputs.len();
            if input_count > 2 || self.input_feed(fn_idx, 2).is_some() {
                return None;
            }
            if let Some(ctx_feed) = self.input_feed(fn_idx, 0) {
                if declared_producer_count(ctx_feed, self) != 1
                    || self.has_source_node_functions(ctx_feed)
                {
                    return None;
                }
                let ctx = self.source_abs_path(ctx_feed)?;
                let ctx_source = *self.sources.get(ctx.source)?;
                if ctx.source != row.source
                    || !ctx_source.unambiguous_declared_output(ctx_feed)
                    || !row.path.starts_with(&ctx.path)
                {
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
            if source.json_array_role(seq_feed) == Some(JsonArrayRole::Array) {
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

        let canonical = map_component_name(component)?;
        let expected_arity = match (component.library.as_str(), canonical) {
            (
                "core",
                "equal" | "not_equal" | "less_than" | "less_or_equal" | "greater_than"
                | "greater_or_equal" | "and" | "or",
            ) => 2,
            ("core", "not" | "exists")
            | ("core" | "lang", "is_empty" | "trim" | "normalize_space") => 1,
            _ => return None,
        };
        if component.inputs.len() != expected_arity {
            return None;
        }
        let mut arg_feeds = Vec::with_capacity(expected_arity);
        for pos in 0..expected_arity {
            arg_feeds.push(self.input_feed(fn_idx, pos)?);
        }
        let mut args = Vec::with_capacity(expected_arity);
        for arg_feed in arg_feeds {
            args.push(self.lower_json_group_filter_predicate(
                arg_feed,
                row,
                depth + 1,
                active,
                visited,
            )?);
        }
        Some(self.alloc(Node::Call {
            function: canonical.into(),
            args,
        }))
    }
}

fn is_ordinary_json_source(source: &SchemaComponent) -> bool {
    source.format == ComponentFormat::Json
        && source.is_source
        && !source.is_variable
        && !source.is_pass_through
        && source.compute_when_key.is_none()
        && source.dynamic_json.is_none()
}
