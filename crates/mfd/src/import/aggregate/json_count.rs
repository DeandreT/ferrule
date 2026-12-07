use std::collections::BTreeSet;

use ir::{ScalarType, SchemaKind, Value, XML_TEXT_FIELD};
use mapping::{AggregateOp, Node, NodeId};

use super::super::constructed_variable_driver::declared_producer_count;
use super::super::function::{
    SequenceWindowComponent, is_distinct_values, is_filter, map_component_name, parse_constant,
    sequence_window_component,
};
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

#[derive(Clone)]
struct GroupByOrigin {
    row_source: SourcePath,
    row_filters: Vec<(u32, bool)>,
    group_by_idx: usize,
    key_feed: u32,
    through_json_boundary: bool,
}

#[derive(Default)]
struct KeyProvenance {
    determined_feeds: BTreeSet<u32>,
    determined_frames: BTreeSet<(usize, Vec<String>)>,
    key_output: Option<u32>,
}

enum VariableDriver {
    Plain(SourcePath),
    Filtered {
        row_source: SourcePath,
        filters: Vec<(u32, bool)>,
    },
    Grouped {
        group: GroupByOrigin,
        filters: Vec<(u32, bool)>,
    },
}

struct VariableScalarInfo {
    driver: VariableDriver,
    scalar_input: u32,
    is_string: bool,
    nullable: bool,
    xml_nillable: bool,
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
        let (input_key, upstream) =
            self.select_variable_group_input(variable, output_path, Some(feed))?;
        let repeating_json_group = variable.format == ComponentFormat::Json
            && schema_node_at(&variable.schema, output_path).is_some_and(|node| node.repeating);
        if repeating_json_group && is_json_array_container_feed(self, upstream) {
            return None;
        }
        let _ = input_key;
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

    /// Selects the unique structural driver input at `target_path` on `variable`.
    /// For repeating JSON groups, requires a proved `Item` / `ItemObject` role
    /// (matching `output_feed`'s role when provided) and allows at most one
    /// paired `Array` container copy port from the exact same upstream variable
    /// path, refusing competing drivers or standalone array container ports.
    fn select_variable_group_input(
        &self,
        variable: &SchemaComponent,
        target_path: &[String],
        output_feed: Option<u32>,
    ) -> Option<(u32, u32)> {
        let repeating_json_group = variable.format == ComponentFormat::Json
            && schema_node_at(&variable.schema, target_path).is_some_and(|node| node.repeating);
        let inputs: Vec<(u32, u32)> = variable
            .ports
            .iter()
            .filter_map(|(key, path)| {
                (variable.input_keys.contains(key) && path.as_slice() == target_path)
                    .then(|| self.edge_from.get(key).copied().map(|edge| (*key, edge)))
                    .flatten()
            })
            .collect();
        if !repeating_json_group {
            let &[single] = inputs.as_slice() else {
                return None;
            };
            return Some(single);
        }
        let expected_role = match output_feed {
            Some(feed) => {
                let role = variable.json_array_role(feed)?;
                if !matches!(role, JsonArrayRole::Item | JsonArrayRole::ItemObject) {
                    return None;
                }
                Some(role)
            }
            None => None,
        };
        let mut item_input = None;
        let mut array_input = None;
        let mut root_array_input = None;
        let allow_root_array_container =
            target_path.is_empty() && variable.is_variable && variable.schema.repeating;
        for (key, upstream) in inputs {
            if let Some(role) = json_array_input_role(variable, key) {
                match role {
                    JsonArrayRole::Item | JsonArrayRole::ItemObject => {
                        if expected_role.is_some_and(|want| want != role)
                            || item_input.replace((key, upstream)).is_some()
                        {
                            return None;
                        }
                    }
                    JsonArrayRole::Array => {
                        if array_input.replace((key, upstream)).is_some() {
                            return None;
                        }
                    }
                }
            } else if allow_root_array_container && variable.unambiguous_declared_input(key) {
                if root_array_input.replace((key, upstream)).is_some() {
                    return None;
                }
            } else {
                return None;
            }
        }
        if array_input.is_some() && root_array_input.is_some() {
            return None;
        }
        let (item_key, item_upstream) = item_input?;
        if is_json_array_container_feed(self, item_upstream) {
            return None;
        }
        if let Some((array_key, array_upstream)) = root_array_input {
            if !variable
                .input_ancestors
                .get(&item_key)
                .is_some_and(|ancestors| ancestors.contains(&array_key))
            {
                return None;
            }
            array_input = Some((array_key, array_upstream));
        }
        if let Some((_, array_upstream)) = array_input {
            let same_upstream_array = self
                .intermediates
                .iter()
                .chain(self.sources.iter())
                .copied()
                .any(|upstream_comp| {
                    let upstream_is_array = upstream_comp.json_array_role(array_upstream)
                        == Some(JsonArrayRole::Array)
                        || (upstream_comp.is_variable
                            && upstream_comp.schema.repeating
                            && upstream_comp
                                .ports
                                .get(&array_upstream)
                                .is_some_and(Vec::is_empty)
                            && upstream_comp.unambiguous_declared_output(array_upstream)
                            && upstream_comp.json_array_role(array_upstream).is_none()
                            && !upstream_comp.ports.iter().any(|(k, p)| {
                                upstream_comp.output_keys.contains(k)
                                    && p.is_empty()
                                    && upstream_comp.json_array_role(*k)
                                        == Some(JsonArrayRole::Array)
                            }));
                    upstream_comp.format == ComponentFormat::Json
                        && upstream_comp.output_keys.contains(&item_upstream)
                        && upstream_comp.output_keys.contains(&array_upstream)
                        && upstream_comp.ports.get(&item_upstream)
                            == upstream_comp.ports.get(&array_upstream)
                        && upstream_is_array
                        && matches!(
                            upstream_comp.json_array_role(item_upstream),
                            Some(JsonArrayRole::Item | JsonArrayRole::ItemObject)
                        )
                });
            if !same_upstream_array {
                return None;
            }
        }
        Some((item_key, item_upstream))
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
            let has_connected = variable.ports.iter().any(|(key, candidate_path)| {
                variable.input_keys.contains(key)
                    && candidate_path.as_slice() == prefix
                    && self.edge_from.contains_key(key)
            });
            if !has_connected {
                continue;
            }
            let Some((_, driver_feed)) = self.select_variable_group_input(variable, prefix, None)
            else {
                return false;
            };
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

    /// Unwraps a bounded chain of `core:filter` (`kind=3`) components on `feed`,
    /// returning `(base_feed, filters)` ordered from outer to inner.
    /// When `!exclude` and a filter predicate is a guard `filter(constant(true), P).on-true`,
    /// unwraps to `P` so total boolean evaluation matches empty-sequence drop semantics.
    fn unwrap_filter_chain(&self, mut feed: u32) -> Option<(u32, Vec<(u32, bool)>)> {
        let mut filters = Vec::new();
        for _ in 0..MAX_SEQUENCE_HOPS {
            if declared_producer_count(feed, self) != 1 {
                return None;
            }
            let Some(&filter_idx) = self.fn_by_output.get(&feed) else {
                break;
            };
            let filter = self.fn_components.get(filter_idx)?;
            if !is_filter(filter) {
                break;
            }
            let exclude = if filter.output_pins.first().copied().flatten() == Some(feed) {
                false
            } else if filter.output_pins.get(1).copied().flatten() == Some(feed) {
                true
            } else {
                return None;
            };
            let nodes_feed = self.input_feed(filter_idx, 0)?;
            let mut pred_feed = self.input_feed(filter_idx, 1)?;
            if !exclude && let Some(unwrapped) = self.unwrap_true_guard_filter_predicate(pred_feed)
            {
                pred_feed = unwrapped;
            }
            filters.push((pred_feed, exclude));
            feed = nodes_feed;
        }
        Some((feed, filters))
    }

    /// Recognizes `filter(nodes = constant(true), bool = P).on-true`, returning `P`.
    fn unwrap_true_guard_filter_predicate(&self, feed: u32) -> Option<u32> {
        if declared_producer_count(feed, self) != 1 {
            return None;
        }
        let &idx = self.fn_by_output.get(&feed)?;
        let comp = self.fn_components.get(idx)?;
        if !is_filter(comp) || comp.output_pins.first().copied().flatten() != Some(feed) {
            return None;
        }
        let nodes = self.input_feed(idx, 0)?;
        let &const_idx = self.fn_by_output.get(&nodes)?;
        let const_comp = self.fn_components.get(const_idx)?;
        if const_comp.library != "core"
            || const_comp.kind != 2
            || const_comp.name != "constant"
            || !const_comp.raw_single_output_valid
            || const_comp.inputs.iter().any(Option::is_some)
        {
            return None;
        }
        let (text, datatype) = const_comp.constant.as_ref()?;
        if parse_constant(text, datatype) != Value::Bool(true) {
            return None;
        }
        self.input_feed(idx, 1)
    }

    /// Returns true if `feed` is a `first-items` component with default or literal `1` count.
    fn unwrap_single_first_items(&self, feed: u32) -> Option<u32> {
        if declared_producer_count(feed, self) != 1 {
            return None;
        }
        let &idx = self.fn_by_output.get(&feed)?;
        let comp = self.fn_components.get(idx)?;
        if sequence_window_component(comp) != Some(SequenceWindowComponent::First) {
            return None;
        }
        if let Some(count_feed) = self.input_feed(idx, 1) {
            let &const_idx = self.fn_by_output.get(&count_feed)?;
            let const_comp = self.fn_components.get(const_idx)?;
            if const_comp.library != "core"
                || const_comp.kind != 2
                || const_comp.name != "constant"
                || !const_comp.raw_single_output_valid
            {
                return None;
            }
            let (text, datatype) = const_comp.constant.as_ref()?;
            let is_one = match parse_constant(text, datatype) {
                Value::Int(1) => true,
                Value::Float(v) => v == 1.0,
                _ => false,
            };
            if !is_one {
                return None;
            }
        }
        self.input_feed(idx, 0)
    }

    /// Resolves a `group-by` sequence directly or through a bounded chain of
    /// constructed variables (never crossing `first-items` unless `allow_first_member`
    /// is true for scalar-field provenance inside a group, such as a first-member
    /// projection variable).
    fn resolve_group_by_source(
        &self,
        feed: u32,
        allow_first_member: bool,
    ) -> Option<GroupByOrigin> {
        self.resolve_group_by_source_inner(feed, MAX_SEQUENCE_HOPS, false, allow_first_member)
    }

    fn resolve_group_by_source_inner(
        &self,
        feed: u32,
        remaining_hops: usize,
        through_json: bool,
        allow_first_member: bool,
    ) -> Option<GroupByOrigin> {
        if declared_producer_count(feed, self) != 1 || self.has_source_node_functions(feed) {
            return None;
        }
        if remaining_hops == 0 {
            return None;
        }
        if allow_first_member && let Some(inner) = self.unwrap_single_first_items(feed) {
            return self.resolve_group_by_source_inner(
                inner,
                remaining_hops - 1,
                through_json,
                false,
            );
        }
        if let Some(&idx) = self.fn_by_output.get(&feed) {
            let comp = self.fn_components.get(idx)?;
            if comp.library == "core" && comp.kind == 5 && comp.name == "group-by" {
                if comp.inputs.len() != 2 || comp.output_pins.len() != 2 {
                    return None;
                }
                let is_groups_pin = comp.output_pins.first().copied().flatten() == Some(feed);
                let is_key_pin = comp.output_pins.get(1).copied().flatten() == Some(feed);
                if !is_groups_pin && !is_key_pin {
                    return None;
                }
                let rows_feed = self.input_feed(idx, 0)?;
                let key_feed = self.input_feed(idx, 1)?;
                let (base_feed, row_filters) = self.unwrap_filter_chain(rows_feed)?;
                let row_source = self.resolve_plain_source_group(base_feed)?;
                let source = *self.sources.get(row_source.source)?;
                if source.format == ComponentFormat::Json
                    && source.json_array_role(base_feed) == Some(JsonArrayRole::Array)
                {
                    return None;
                }
                let row_node = schema_node_at(&source.schema, &row_source.path)?;
                if !matches!(row_node.kind, SchemaKind::Group { .. })
                    || row_node.json_array_wrapper
                    || row_node.json_any
                    || row_node.recursive_ref.is_some()
                    || row_node.json_tuple_frame().is_some()
                {
                    return None;
                }
                let (repeating, _) = split_at_innermost_repeating(&source.schema, &row_source.path);
                if repeating.is_empty() {
                    return None;
                }
                let repeating_row = SourcePath {
                    source: row_source.source,
                    path: repeating,
                };
                return Some(GroupByOrigin {
                    row_source: repeating_row,
                    row_filters,
                    group_by_idx: idx,
                    key_feed,
                    through_json_boundary: through_json || source.format == ComponentFormat::Json,
                });
            }
            if comp.library == "core"
                && comp.kind == 5
                && comp.name == "string"
                && comp.raw_single_output_valid
                && comp.inputs.len() == 1
            {
                let inner = self.input_feed(idx, 0)?;
                let origin = self.resolve_group_by_source_inner(
                    inner,
                    remaining_hops - 1,
                    through_json,
                    false,
                )?;
                if !origin.through_json_boundary {
                    return None;
                }
                return Some(origin);
            }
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
        let (_, upstream) = self.select_variable_group_input(variable, output_path, Some(feed))?;
        let next_json = through_json || variable.format == ComponentFormat::Json;
        let origin = self.resolve_group_by_source_inner(
            upstream,
            remaining_hops - 1,
            next_json,
            allow_first_member,
        )?;
        // Verify any connected enclosing ancestors on this variable do not contradict row_source.
        for prefix_len in 0..output_path.len() {
            let prefix = &output_path[..prefix_len];
            let has_connected = variable.ports.iter().any(|(key, candidate_path)| {
                variable.input_keys.contains(key)
                    && candidate_path.as_slice() == prefix
                    && self.edge_from.contains_key(key)
            });
            if !has_connected {
                continue;
            }
            let (_, driver_feed) = self.select_variable_group_input(variable, prefix, None)?;
            let ancestor_matches = self
                .resolve_plain_source_group_inner(driver_feed, remaining_hops - 1)
                .is_some_and(|anc| {
                    anc.source == origin.row_source.source
                        && origin.row_source.path.starts_with(&anc.path)
                })
                || self
                    .resolve_group_by_source_inner(
                        driver_feed,
                        remaining_hops - 1,
                        next_json,
                        false,
                    )
                    .is_some_and(|anc| anc.group_by_idx == origin.group_by_idx);
            if !ancestor_matches {
                return None;
            }
        }
        Some(origin)
    }

    /// Resolves a variable or outer-context structural feed to its underlying
    /// physical repeating `SourcePath`, allowing `filter`, `group-by`, and
    /// `first-items(..., 1)` along the variable chain. Used only for outer
    /// `parent-context` (`pos="0"`) and outer scalar field matching where the
    /// receiving scope already owns that active frame.
    fn resolve_outer_context_source(&self, feed: u32) -> Option<SourcePath> {
        self.resolve_outer_context_source_inner(feed, MAX_SEQUENCE_HOPS)
    }

    fn resolve_outer_context_source_inner(
        &self,
        feed: u32,
        remaining_hops: usize,
    ) -> Option<SourcePath> {
        if let Some(plain) = self.resolve_plain_source_group_inner(feed, remaining_hops) {
            return Some(plain);
        }
        if remaining_hops == 0 || declared_producer_count(feed, self) != 1 {
            return None;
        }
        let (base, _) = self.unwrap_filter_chain(feed)?;
        if base != feed {
            return self.resolve_outer_context_source_inner(base, remaining_hops - 1);
        }
        if let Some(inner) = self.unwrap_single_first_items(feed) {
            return self.resolve_outer_context_source_inner(inner, remaining_hops - 1);
        }
        if let Some(&idx) = self.fn_by_output.get(&feed) {
            let comp = self.fn_components.get(idx)?;
            if comp.library == "core"
                && comp.kind == 5
                && comp.name == "group-by"
                && comp.inputs.len() == 2
                && (comp.output_pins.first().copied().flatten() == Some(feed)
                    || comp.output_pins.get(1).copied().flatten() == Some(feed))
            {
                let rows = self.input_feed(idx, 0)?;
                return self.resolve_outer_context_source_inner(rows, remaining_hops - 1);
            }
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
        let (_, upstream) = self.select_variable_group_input(variable, output_path, Some(feed))?;
        self.resolve_outer_context_source_inner(upstream, remaining_hops - 1)
    }

    fn resolve_variable_driver(&self, driver_feed: u32) -> Option<VariableDriver> {
        if let Some(plain) = self.resolve_plain_source_group(driver_feed) {
            return Some(VariableDriver::Plain(plain));
        }
        let (base, filters) = self.unwrap_filter_chain(driver_feed)?;
        if let Some(group) = self.resolve_group_by_source(base, true) {
            return Some(VariableDriver::Grouped { group, filters });
        }
        if !filters.is_empty()
            && let Some(row_source) = self.resolve_plain_source_group(base)
        {
            return Some(VariableDriver::Filtered {
                row_source,
                filters,
            });
        }
        None
    }

    /// Resolves a declared scalar output port on a constructed variable
    /// (plain, filtered, or grouped) to its driver, scalar input feed, and leaf metadata.
    fn resolve_variable_scalar_info(&self, feed: u32) -> Option<VariableScalarInfo> {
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
        let (is_string, nullable, xml_nillable) = match &node.kind {
            SchemaKind::Scalar { ty } if !node.repeating => (
                *ty == ScalarType::String,
                variable.format == ComponentFormat::Json && node.nullable,
                variable.format == ComponentFormat::Xml && node.nillable,
            ),
            SchemaKind::Group { .. }
                if !node.repeating && variable.format == ComponentFormat::Xml =>
            {
                let text = node.child(XML_TEXT_FIELD)?;
                if text.repeating {
                    return None;
                }
                match text.kind {
                    SchemaKind::Scalar { ty } => (ty == ScalarType::String, false, node.nillable),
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
        for prefix_len in (0..output_path.len()).rev() {
            let prefix = &output_path[..prefix_len];
            let has_connected = variable.ports.iter().any(|(key, path)| {
                variable.input_keys.contains(key)
                    && path.as_slice() == prefix
                    && self.edge_from.contains_key(key)
            });
            if !has_connected {
                continue;
            }
            let (_, driver_feed) = self.select_variable_group_input(variable, prefix, None)?;
            let driver = self.resolve_variable_driver(driver_feed)?;
            let row_source = match &driver {
                VariableDriver::Plain(path)
                | VariableDriver::Filtered {
                    row_source: path, ..
                } => path,
                VariableDriver::Grouped { group, .. } => &group.row_source,
            };
            if matches!(driver, VariableDriver::Plain(_))
                && !self.verify_plain_variable_ancestors(
                    variable,
                    prefix,
                    row_source,
                    MAX_SEQUENCE_HOPS.saturating_sub(1),
                )
            {
                return None;
            }
            let src = *self.sources.get(row_source.source)?;
            if !split_at_innermost_repeating(&src.schema, &row_source.path)
                .0
                .is_empty()
            {
                return Some(VariableScalarInfo {
                    driver,
                    scalar_input,
                    is_string,
                    nullable,
                    xml_nillable,
                });
            }
        }
        None
    }

    /// Resolves a declared scalar output port on a plain constructed variable
    /// to `(underlying_row_source_path, scalar_input_feed, variable_leaf_is_string, variable_leaf_nullable)`.
    fn resolve_variable_scalar_port(&self, feed: u32) -> Option<(SourcePath, u32, bool, bool)> {
        let info = self.resolve_variable_scalar_info(feed)?;
        let VariableDriver::Plain(row_source) = info.driver else {
            return None;
        };
        Some((row_source, info.scalar_input, info.is_string, info.nullable))
    }

    /// Validates an explicit `parent-context` (`pos="0"`) input on a structured
    /// Count. Accepts:
    /// - an enclosing path in the same source,
    /// - a singleton invocation root from another ordinary source or `JsonParser`,
    /// - a repeating frame in another ordinary source (directly or through
    ///   constructed-variable forwarding) for correlated cross-document Counts.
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
        let Some(context) = self
            .resolve_plain_source_group(context_feed)
            .or_else(|| self.resolve_outer_context_source(context_feed))
        else {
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
        let mut claimed_fns = Vec::new();
        let mut condition = self.lower_group_scalar_expr(
            predicate_feed,
            &row_source_path,
            outer_ctx.as_ref(),
            ScalarExpectation::Any,
            None,
            0,
            &mut active,
            &mut visited,
            &mut claimed_fns,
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
        self.claim_count_internal_functions(&claimed_fns);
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
        let mut claimed_fns = Vec::new();
        let expr = self.lower_group_scalar_expr(
            scalar_input,
            &repeating_row,
            outer_ctx.as_ref(),
            ScalarExpectation::Any,
            None,
            0,
            &mut active,
            &mut visited,
            &mut claimed_fns,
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
        self.claim_count_internal_functions(&claimed_fns);
        Some(Node::Aggregate {
            function: AggregateOp::Sum,
            collection,
            value: Vec::new(),
            expression: Some(contribution),
            arg: None,
        })
    }

    /// Proves and lowers a `group-by`-derived `Count` (unfiltered or filtered
    /// by provably group-invariant predicates) to `AggregateOp::CountDistinctText`
    /// over the underlying physical collection.
    ///
    /// Preserves legacy XML direct/transparent-forward `group-by` refusals
    /// (requiring a JSON source or JSON variable boundary for unfiltered counts),
    /// and refuses same-source frame-shadowing self-correlations or predicates
    /// reading non-group-invariant member fields.
    pub(super) fn group_by_count(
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
        let (base_feed, group_filters) = self.unwrap_filter_chain(sequence_feed)?;
        let group = self.resolve_group_by_source(base_feed, false)?;
        // Preserve legacy direct/XML-forward unfiltered group-by count refusal contract.
        if !group.through_json_boundary && group_filters.is_empty() {
            return None;
        }
        let ctx = self
            .validate_json_count_context(idx, &group.row_source)
            .ok()?;
        let outer_ctx = match &ctx {
            Some(CountContext::OtherSource(outer)) => Some(outer.clone()),
            _ => None,
        };
        let collection =
            self.count_collection_path(&group.row_source, ctx.as_ref(), active_anchor)?;
        let prov = self.collect_key_provenance(&group);
        for &(pred_feed, _) in &group_filters {
            if !self.is_group_invariant(
                pred_feed,
                &group,
                &prov,
                ctx.as_ref(),
                0,
                &mut BTreeSet::new(),
            ) {
                return None;
            }
        }
        let mut active = BTreeSet::new();
        let mut visited = 0usize;
        let mut claimed_fns = Vec::new();
        let key_expr = self.lower_group_scalar_expr_with_group(
            group.key_feed,
            &group.row_source,
            outer_ctx.as_ref(),
            Some(group.group_by_idx),
            ScalarExpectation::NullableString,
            None,
            0,
            &mut active,
            &mut visited,
            &mut claimed_fns,
        )?;
        let mut combined_cond: Option<NodeId> = None;
        for &(pred_feed, exclude) in group.row_filters.iter().chain(group_filters.iter()) {
            let mut pred_active = BTreeSet::new();
            let mut pred_visited = 0usize;
            let mut cond = self.lower_group_scalar_expr_with_group(
                pred_feed,
                &group.row_source,
                outer_ctx.as_ref(),
                Some(group.group_by_idx),
                ScalarExpectation::Any,
                None,
                0,
                &mut pred_active,
                &mut pred_visited,
                &mut claimed_fns,
            )?;
            if exclude {
                cond = self.alloc(Node::Call {
                    function: "not".into(),
                    args: vec![cond],
                });
            }
            combined_cond = Some(match combined_cond {
                Some(prev) => self.alloc(Node::Call {
                    function: "and".into(),
                    args: vec![prev, cond],
                }),
                None => cond,
            });
        }
        let expr = if let Some(cond) = combined_cond {
            let null = self.alloc(Node::Const { value: Value::Null });
            self.alloc(Node::If {
                condition: cond,
                then: key_expr,
                else_: null,
            })
        } else {
            key_expr
        };
        self.claim_count_internal_functions(&claimed_fns);
        Some(Node::Aggregate {
            function: AggregateOp::CountDistinctText,
            collection,
            value: Vec::new(),
            expression: Some(expr),
            arg: None,
        })
    }

    fn collect_key_provenance(&self, group: &GroupByOrigin) -> KeyProvenance {
        let mut prov = KeyProvenance {
            key_output: self
                .fn_components
                .get(group.group_by_idx)
                .and_then(|c| c.output_pins.get(1).copied().flatten()),
            ..KeyProvenance::default()
        };
        if let Some(key_out) = prov.key_output {
            prov.determined_feeds.insert(key_out);
        }
        let mut visited = BTreeSet::new();
        self.collect_key_provenance_inner(group.key_feed, &mut prov, &mut visited);
        prov
    }

    fn collect_key_provenance_inner(
        &self,
        feed: u32,
        prov: &mut KeyProvenance,
        visited: &mut BTreeSet<u32>,
    ) {
        if visited.len() >= MAX_PREDICATE_NODES || !visited.insert(feed) {
            return;
        }
        prov.determined_feeds.insert(feed);
        if let Some((_, scalar_input, _, _)) = self.resolve_variable_scalar_port(feed) {
            self.collect_key_provenance_inner(scalar_input, prov, visited);
            return;
        }
        let Some(&fn_idx) = self.fn_by_output.get(&feed) else {
            return;
        };
        let Some(comp) = self.fn_components.get(fn_idx) else {
            return;
        };
        if comp.library == "core" && comp.kind == 5 && comp.name == "position" {
            if let Some(pos_feed) = self.input_feed(fn_idx, 0)
                && let Some(pos_source) = self.resolve_plain_source_group(pos_feed)
                && let Some(src) = self.sources.get(pos_source.source)
            {
                let (repeating, suffix) =
                    split_at_innermost_repeating(&src.schema, &pos_source.path);
                if !repeating.is_empty() && suffix.is_empty() {
                    prov.determined_frames
                        .insert((pos_source.source, repeating));
                }
            }
            return;
        }
        if comp.library == "core" && comp.kind == 5 && comp.name == "string" {
            if let Some(arg) = self.input_feed(fn_idx, 0) {
                self.collect_key_provenance_inner(arg, prov, visited);
            }
            return;
        }
        if comp.library == "core" && comp.kind == 5 && comp.name == "concat" {
            let mut operands = Vec::with_capacity(comp.inputs.len());
            for pos in 0..comp.inputs.len() {
                let Some(arg) = self.input_feed(fn_idx, pos) else {
                    return;
                };
                operands.push(arg);
            }
            // Literal-delimited concat: if every non-last variable segment is
            // provably free of its following literal separator, every segment is
            // uniquely recoverable from the concatenated key.
            let non_const: Vec<(usize, u32)> = operands
                .iter()
                .enumerate()
                .filter_map(|(i, &op)| {
                    self.literal_string_constant(op)
                        .is_none()
                        .then_some((i, op))
                })
                .collect();
            if non_const.len() == 1 {
                self.collect_key_provenance_inner(non_const[0].1, prov, visited);
                return;
            }
            let mut separable = !non_const.is_empty();
            for pair in non_const.windows(2) {
                let (left_idx, left_feed) = pair[0];
                let (right_idx, _) = pair[1];
                if right_idx != left_idx + 2 {
                    separable = false;
                    break;
                }
                let Some(sep) = self.literal_string_constant(operands[left_idx + 1]) else {
                    separable = false;
                    break;
                };
                if sep.is_empty()
                    || !self.is_separator_free_segment(left_feed, &sep, 0, &mut BTreeSet::new())
                {
                    separable = false;
                    break;
                }
            }
            if separable {
                for (_, op) in non_const {
                    self.collect_key_provenance_inner(op, prov, visited);
                }
            }
        }
    }

    fn literal_string_constant(&self, feed: u32) -> Option<String> {
        let &idx = self.fn_by_output.get(&feed)?;
        let comp = self.fn_components.get(idx)?;
        if comp.library == "core"
            && comp.kind == 2
            && comp.name == "constant"
            && comp.raw_single_output_valid
            && comp.inputs.iter().all(Option::is_none)
            && let Some((text, datatype)) = comp.constant.as_ref()
            && datatype == "string"
        {
            return Some(text.clone());
        }
        None
    }

    /// Returns true if `feed` can only produce characters from digits/fixed literals
    /// that provably never contain `separator`.
    fn is_separator_free_segment(
        &self,
        feed: u32,
        separator: &str,
        depth: usize,
        active: &mut BTreeSet<u32>,
    ) -> bool {
        if depth > MAX_PREDICATE_DEPTH || !active.insert(feed) {
            return false;
        }
        let result = (|| {
            if let Some(text) = self.literal_string_constant(feed) {
                return !text.contains(separator);
            }
            if let Some((_, scalar_input, _, _)) = self.resolve_variable_scalar_port(feed) {
                return self.is_separator_free_segment(scalar_input, separator, depth + 1, active);
            }
            let Some(&idx) = self.fn_by_output.get(&feed) else {
                return false;
            };
            let Some(comp) = self.fn_components.get(idx) else {
                return false;
            };
            if comp.library == "core" && comp.kind == 5 && comp.name == "position" {
                return separator.bytes().all(|b| !b.is_ascii_digit());
            }
            if comp.library == "core" && comp.kind == 5 && comp.name == "string" {
                return self.input_feed(idx, 0).is_some_and(|arg| {
                    self.is_separator_free_segment(arg, separator, depth + 1, active)
                });
            }
            if comp.library == "core" && comp.kind == 5 && comp.name == "concat" {
                return (0..comp.inputs.len()).all(|pos| {
                    self.input_feed(idx, pos).is_some_and(|arg| {
                        self.is_separator_free_segment(arg, separator, depth + 1, active)
                    })
                });
            }
            false
        })();
        active.remove(&feed);
        result
    }

    /// Returns true when every repeating frame along `repeating` (from the
    /// outermost repeating ancestor down to `repeating`) is either fixed by an
    /// enclosing `SameSource` context or uniquely determined by the `group-by`
    /// key (e.g. via `position(...)` on every enclosing repeating level).
    fn is_frame_determined(
        &self,
        source_index: usize,
        repeating: &[String],
        prov: &KeyProvenance,
        ctx: Option<&CountContext>,
    ) -> bool {
        let Some(source) = self.sources.get(source_index) else {
            return false;
        };
        for prefix_len in 1..=repeating.len() {
            let prefix = &repeating[..prefix_len];
            let Some(node) = schema_node_at(&source.schema, prefix) else {
                return false;
            };
            if !node.repeating {
                continue;
            }
            let fixed_by_ctx = matches!(
                ctx,
                Some(CountContext::SameSource(same))
                    if same.source == source_index && same.path.starts_with(prefix)
            );
            if !fixed_by_ctx
                && !prov
                    .determined_frames
                    .contains(&(source_index, prefix.to_vec()))
            {
                return false;
            }
        }
        true
    }

    /// Returns true when `feed` is provably constant across all member rows
    /// inside every group produced by `group`.
    fn is_group_invariant(
        &self,
        feed: u32,
        group: &GroupByOrigin,
        prov: &KeyProvenance,
        ctx: Option<&CountContext>,
        depth: usize,
        active: &mut BTreeSet<u32>,
    ) -> bool {
        if depth > MAX_PREDICATE_DEPTH || !active.insert(feed) {
            return false;
        }
        let result = (|| {
            if prov.determined_feeds.contains(&feed) {
                return true;
            }
            if let Some(field_path) = self.source_abs_path(feed) {
                let Some(source) = self.sources.get(field_path.source) else {
                    return false;
                };
                let (repeating, _) = split_at_innermost_repeating(&source.schema, &field_path.path);
                if repeating.is_empty() {
                    return true;
                }
                if field_path.source == group.row_source.source {
                    return self.is_frame_determined(field_path.source, &repeating, prov, ctx);
                }
                if let Some(CountContext::OtherSource(outer)) = ctx
                    && field_path.source == outer.source
                    && outer.path.starts_with(&repeating)
                {
                    return true;
                }
                return false;
            }
            if let Some(info) = self.resolve_variable_scalar_info(feed) {
                let matches_outer = |var_row: &SourcePath| {
                    let Some(CountContext::OtherSource(outer)) = ctx else {
                        return false;
                    };
                    if var_row.source != outer.source {
                        return false;
                    }
                    let Some(src) = self.sources.get(var_row.source) else {
                        return false;
                    };
                    let (var_rep, _) = split_at_innermost_repeating(&src.schema, &var_row.path);
                    outer.path.starts_with(&var_rep)
                };
                match &info.driver {
                    VariableDriver::Plain(var_row) => {
                        if matches_outer(var_row) {
                            return true;
                        }
                        if var_row.source == group.row_source.source {
                            return self.is_group_invariant(
                                info.scalar_input,
                                group,
                                prov,
                                ctx,
                                depth + 1,
                                active,
                            );
                        }
                        return false;
                    }
                    VariableDriver::Grouped {
                        group: var_group, ..
                    } => {
                        if var_group.group_by_idx == group.group_by_idx {
                            return self.is_group_invariant(
                                info.scalar_input,
                                group,
                                prov,
                                ctx,
                                depth + 1,
                                active,
                            );
                        }
                        return matches_outer(&var_group.row_source);
                    }
                    VariableDriver::Filtered { row_source, .. } => {
                        return matches_outer(row_source);
                    }
                }
            }
            let Some(&fn_idx) = self.fn_by_output.get(&feed) else {
                return false;
            };
            let Some(comp) = self.fn_components.get(fn_idx) else {
                return false;
            };
            if comp.library == "core" && comp.kind == 2 && comp.name == "constant" {
                return true;
            }
            if comp.library == "core" && comp.kind == 5 && comp.name == "position" {
                let Some(pos_feed) = self.input_feed(fn_idx, 0) else {
                    return false;
                };
                let Some(pos_source) = self.resolve_plain_source_group(pos_feed) else {
                    return false;
                };
                let Some(src) = self.sources.get(pos_source.source) else {
                    return false;
                };
                let (repeating, _) = split_at_innermost_repeating(&src.schema, &pos_source.path);
                if pos_source.source == group.row_source.source {
                    return self.is_frame_determined(pos_source.source, &repeating, prov, ctx);
                }
                return matches!(ctx, Some(CountContext::OtherSource(outer)) if pos_source.source == outer.source && outer.path.starts_with(&repeating));
            }
            if is_filter(comp)
                || (comp.library == "core" && comp.kind == 4 && comp.name == "if-else")
            {
                return (0..comp.inputs.len()).all(|pos| {
                    self.input_feed(fn_idx, pos).is_none_or(|arg| {
                        self.is_group_invariant(arg, group, prov, ctx, depth + 1, active)
                    })
                });
            }
            if comp.kind == 5 && map_component_name(comp).is_some() {
                return (0..comp.inputs.len()).all(|pos| {
                    self.input_feed(fn_idx, pos).is_some_and(|arg| {
                        self.is_group_invariant(arg, group, prov, ctx, depth + 1, active)
                    })
                });
            }
            false
        })();
        active.remove(&feed);
        result
    }

    /// Proves and lowers `count(distinct-values(...))` for:
    /// 1. Constructed intermediate variable scalar fields (XML or JSON, plain,
    ///    filtered, or provably group-invariant grouped variables, optionally
    ///    wrapped in `core:string(...)`, with JSON null/absent excluded) whose
    ///    row driver resolves to one ordinary physical repeating group, and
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

        // Optionally unwrap one `core:string(...)` adapter around a constructed
        // variable scalar port (e.g., `distinct-values(string(var.lineNo))`).
        let (var_port_feed, string_adapter_idx) = if let Some(&str_idx) =
            self.fn_by_output.get(&distinct_input)
            && let Some(str_comp) = self.fn_components.get(str_idx)
            && str_comp.library == "core"
            && str_comp.kind == 5
            && str_comp.name == "string"
            && str_comp.raw_single_output_valid
            && str_comp.inputs.len() == 1
            && declared_producer_count(distinct_input, self) == 1
        {
            (self.input_feed(str_idx, 0)?, Some(str_idx))
        } else {
            (distinct_input, None)
        };
        let coerced_to_string = string_adapter_idx.is_some();

        // Branch A: constructed variable declared scalar output port (plain,
        // filtered, or provably group-invariant grouped variable).
        if let Some(info) = self.resolve_variable_scalar_info(var_port_feed) {
            if !coerced_to_string && !info.is_string {
                return None;
            }
            if coerced_to_string && info.xml_nillable {
                return None;
            }
            let (row_source_path, active_group_idx, filters, post_group_filters, group_origin) =
                match info.driver {
                    VariableDriver::Plain(path) => (path, None, Vec::new(), Vec::new(), None),
                    VariableDriver::Filtered {
                        row_source,
                        filters,
                    } => (row_source, None, filters, Vec::new(), None),
                    VariableDriver::Grouped { group, filters } => {
                        let mut all_filters = group.row_filters.clone();
                        all_filters.extend(filters.iter().copied());
                        let row = group.row_source.clone();
                        let g_idx = group.group_by_idx;
                        (row, Some(g_idx), all_filters, filters, Some(group))
                    }
                };
            let ctx = self
                .validate_json_count_context(idx, &row_source_path)
                .ok()?;
            if let Some(ref group) = group_origin {
                let prov = self.collect_key_provenance(group);
                if !self.is_group_invariant(
                    info.scalar_input,
                    group,
                    &prov,
                    ctx.as_ref(),
                    0,
                    &mut BTreeSet::new(),
                ) {
                    return None;
                }
                for &(pred_feed, _) in &post_group_filters {
                    if !self.is_group_invariant(
                        pred_feed,
                        group,
                        &prov,
                        ctx.as_ref(),
                        0,
                        &mut BTreeSet::new(),
                    ) {
                        return None;
                    }
                }
            }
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
            let mut claimed_fns = Vec::new();
            let raw_expr = self.lower_group_scalar_expr_with_group(
                info.scalar_input,
                &repeating_row,
                outer_ctx.as_ref(),
                active_group_idx,
                if coerced_to_string {
                    ScalarExpectation::Any
                } else {
                    ScalarExpectation::NullableString
                },
                None,
                0,
                &mut active,
                &mut visited,
                &mut claimed_fns,
            )?;
            let text_expr = if let Some(str_idx) = string_adapter_idx {
                let present = self.alloc(Node::Call {
                    function: "exists".into(),
                    args: vec![raw_expr],
                });
                let as_text = self.alloc(Node::Call {
                    function: "string".into(),
                    args: vec![raw_expr],
                });
                let null = self.alloc(Node::Const { value: Value::Null });
                let guarded = self.alloc(Node::If {
                    condition: present,
                    then: as_text,
                    else_: null,
                });
                claimed_fns.push((str_idx, guarded));
                guarded
            } else {
                raw_expr
            };
            let mut combined_cond: Option<NodeId> = None;
            for &(pred_feed, exclude) in &filters {
                let mut pred_active = BTreeSet::new();
                let mut pred_visited = 0usize;
                let mut cond = self.lower_group_scalar_expr_with_group(
                    pred_feed,
                    &repeating_row,
                    outer_ctx.as_ref(),
                    active_group_idx,
                    ScalarExpectation::Any,
                    None,
                    0,
                    &mut pred_active,
                    &mut pred_visited,
                    &mut claimed_fns,
                )?;
                if exclude {
                    cond = self.alloc(Node::Call {
                        function: "not".into(),
                        args: vec![cond],
                    });
                }
                combined_cond = Some(match combined_cond {
                    Some(prev) => self.alloc(Node::Call {
                        function: "and".into(),
                        args: vec![prev, cond],
                    }),
                    None => cond,
                });
            }
            let final_expr = if let Some(cond) = combined_cond {
                let null = self.alloc(Node::Const { value: Value::Null });
                self.alloc(Node::If {
                    condition: cond,
                    then: text_expr,
                    else_: null,
                })
            } else {
                text_expr
            };
            self.claim_count_internal_functions(&claimed_fns);
            return Some(Node::Aggregate {
                function: AggregateOp::CountDistinctText,
                collection,
                value: Vec::new(),
                expression: Some(final_expr),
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
        let mut claimed_fns = Vec::new();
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
                &mut claimed_fns,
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
        self.claim_count_internal_functions(&claimed_fns);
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

    fn claim_count_internal_functions(&mut self, claimed_fns: &[(usize, NodeId)]) {
        for &(fn_idx, node_id) in claimed_fns {
            if !self.fn_nodes.contains_key(&fn_idx) && self.is_count_internal_function(fn_idx) {
                self.fn_nodes.insert(fn_idx, node_id);
            }
        }
    }

    /// Returns true when every downstream consumer of `fn_idx`'s outputs only
    /// reaches `core:count` aggregates (via scalar functions, `filter`,
    /// `distinct-values`, `group-by`, or array-rooted JSON variables) and never
    /// feeds a target, exception, UDF, parser, serializer, or ordinary variable.
    fn is_count_internal_function(&self, fn_idx: usize) -> bool {
        let Some(root) = self.fn_components.get(fn_idx) else {
            return false;
        };
        if (root.library == "core" && root.kind == 2 && root.name == "constant")
            || is_filter(root)
            || is_distinct_values(root)
            || (root.library == "core" && root.kind == 5 && root.name == "group-by")
            || (root.kind == 5 && super::super::function::aggregate_op(&root.name).is_some())
        {
            return false;
        }
        let mut pending: Vec<u32> = root.outputs.clone();
        let mut visited = BTreeSet::new();
        while let Some(out_key) = pending.pop() {
            if visited.len() >= 256 {
                return false;
            }
            if !visited.insert(out_key) {
                continue;
            }
            for (&inp_key, &feed) in self.edge_from {
                if feed != out_key {
                    continue;
                }
                if let Some(consumer_fn) = self
                    .fn_components
                    .iter()
                    .find(|comp| comp.inputs.contains(&Some(inp_key)))
                {
                    if consumer_fn.library == "core"
                        && consumer_fn.kind == 5
                        && consumer_fn.name == "count"
                    {
                        continue;
                    }
                    pending.extend(consumer_fn.outputs.iter().copied());
                    continue;
                }
                if let Some(var) = self.intermediates.iter().copied().find(|comp| {
                    comp.format == ComponentFormat::Json
                        && comp.is_variable
                        && comp.schema.repeating
                        && comp.input_keys.contains(&inp_key)
                }) {
                    pending.extend(var.output_keys.iter().copied());
                    continue;
                }
                return false;
            }
        }
        true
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
        claimed_fns: &mut Vec<(usize, NodeId)>,
    ) -> Option<NodeId> {
        self.lower_group_scalar_expr_with_group(
            feed,
            row,
            outer,
            None,
            expectation,
            guarded_present,
            depth,
            active,
            visited,
            claimed_fns,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_group_scalar_expr_with_group(
        &mut self,
        feed: u32,
        row: &SourcePath,
        outer: Option<&SourcePath>,
        active_group: Option<usize>,
        expectation: ScalarExpectation,
        guarded_present: Option<u32>,
        depth: usize,
        active: &mut BTreeSet<u32>,
        visited: &mut usize,
        claimed_fns: &mut Vec<(usize, NodeId)>,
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
            active_group,
            expectation,
            guarded_present,
            depth,
            active,
            visited,
            claimed_fns,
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
        active_group: Option<usize>,
        expectation: ScalarExpectation,
        guarded_present: Option<u32>,
        depth: usize,
        active: &mut BTreeSet<u32>,
        visited: &mut usize,
        claimed_fns: &mut Vec<(usize, NodeId)>,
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

        // Constructed-variable scalar output (plain, outer filtered/grouped, or
        // inner grouped matching the proved `active_group`).
        if let Some(info) = self.resolve_variable_scalar_info(feed) {
            if expectation == ScalarExpectation::NonNullString && (!info.is_string || info.nullable)
                || expectation == ScalarExpectation::NullableString && !info.is_string
            {
                return None;
            }
            let (var_row, inner_allowed) = match &info.driver {
                VariableDriver::Plain(path) => (path, true),
                VariableDriver::Filtered { row_source, .. } => (row_source, false),
                VariableDriver::Grouped { group, .. } => {
                    (&group.row_source, active_group == Some(group.group_by_idx))
                }
            };
            let var_source = self.sources.get(var_row.source)?;
            let (var_repeating, _) =
                split_at_innermost_repeating(&var_source.schema, &var_row.path);
            let matches_inner = inner_allowed
                && var_row.source == row.source
                && row.path.starts_with(&var_repeating);
            let matches_outer = outer
                .is_some_and(|o| var_row.source == o.source && o.path.starts_with(&var_repeating));
            if !matches_inner && !matches_outer {
                return None;
            }
            return self.lower_group_scalar_expr_with_group(
                info.scalar_input,
                row,
                outer,
                active_group,
                expectation,
                guarded_present,
                depth + 1,
                active,
                visited,
                claimed_fns,
            );
        }

        let &fn_idx = self.fn_by_output.get(&feed)?;
        let component = self.fn_components.get(fn_idx)?;
        if component.library == "core"
            && component.kind == 5
            && component.name == "group-by"
            && active_group == Some(fn_idx)
            && component.output_pins.get(1).copied().flatten() == Some(feed)
        {
            let key_feed = self.input_feed(fn_idx, 1)?;
            return self.lower_group_scalar_expr_with_group(
                key_feed,
                row,
                outer,
                active_group,
                expectation,
                guarded_present,
                depth + 1,
                active,
                visited,
                claimed_fns,
            );
        }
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
            let val = self.lower_group_scalar_expr_with_group(
                val_feed,
                row,
                outer,
                active_group,
                expectation,
                guarded_present,
                depth + 1,
                active,
                visited,
                claimed_fns,
            )?;
            let mut cond = self.lower_group_scalar_expr_with_group(
                pred_feed,
                row,
                outer,
                active_group,
                ScalarExpectation::Any,
                Some(val_feed),
                depth + 1,
                active,
                visited,
                claimed_fns,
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

        // Support `core:if-else` (kind=4) with 1 condition + 1 then + optional else branch.
        if component.library == "core" && component.kind == 4 && component.name == "if-else" {
            if !component.raw_single_output_valid || component.inputs.len() != 3 {
                return None;
            }
            let raw_cond_feed = self.input_feed(fn_idx, 0)?;
            let then_feed = self.input_feed(fn_idx, 1)?;
            let else_feed = self.input_feed(fn_idx, 2);
            if else_feed.is_none() && expectation == ScalarExpectation::NonNullString {
                return None;
            }
            let cond_feed = if else_feed.is_none()
                && let Some(unwrapped) = self.unwrap_true_guard_filter_predicate(raw_cond_feed)
            {
                unwrapped
            } else {
                raw_cond_feed
            };
            let condition = self.lower_group_scalar_expr_with_group(
                cond_feed,
                row,
                outer,
                active_group,
                ScalarExpectation::Any,
                guarded_present,
                depth + 1,
                active,
                visited,
                claimed_fns,
            )?;
            let then = self.lower_group_scalar_expr_with_group(
                then_feed,
                row,
                outer,
                active_group,
                expectation,
                guarded_present,
                depth + 1,
                active,
                visited,
                claimed_fns,
            )?;
            let else_ = match else_feed {
                Some(else_feed) => self.lower_group_scalar_expr_with_group(
                    else_feed,
                    row,
                    outer,
                    active_group,
                    expectation,
                    guarded_present,
                    depth + 1,
                    active,
                    visited,
                    claimed_fns,
                )?,
                None => self.alloc(Node::Const { value: Value::Null }),
            };
            let node_id = self.alloc(Node::If {
                condition,
                then,
                else_,
            });
            claimed_fns.push((fn_idx, node_id));
            return Some(node_id);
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
            let node_id = self.alloc(Node::Position { collection });
            claimed_fns.push((fn_idx, node_id));
            return Some(node_id);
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
                ("core", "and" | "or" | "add" | "subtract" | "multiply") => {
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
                ("core", "substring_before" | "substring_after") => {
                    (component.inputs.len() == 2, true, ScalarExpectation::Any)
                }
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
            args.push(self.lower_group_scalar_expr_with_group(
                arg_feed,
                row,
                outer,
                active_group,
                arg_expectation,
                guarded_present,
                depth + 1,
                active,
                visited,
                claimed_fns,
            )?);
        }
        let node_id = if canonical == "string" && expectation == ScalarExpectation::NullableString {
            let arg = args[0];
            let present = self.alloc(Node::Call {
                function: "exists".into(),
                args: vec![arg],
            });
            let as_text = self.alloc(Node::Call {
                function: canonical,
                args,
            });
            let null = self.alloc(Node::Const { value: Value::Null });
            self.alloc(Node::If {
                condition: present,
                then: as_text,
                else_: null,
            })
        } else {
            self.alloc(Node::Call {
                function: canonical,
                args,
            })
        };
        claimed_fns.push((fn_idx, node_id));
        Some(node_id)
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
