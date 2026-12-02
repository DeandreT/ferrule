//! A segment assembled by scalar assignments can be copied once into each
//! occurrence of its enclosing X12 loop. It is not a source-group copy.

use std::collections::{BTreeMap, BTreeSet};

use format_edi::x12::SchemaCursor;
use ir::{ScalarType, SchemaKind, SchemaNode, Value};
use mapping::{EdiBoundaryKind, IterationOutput, Node, ScopeConstruction, ScopeIteration};
use roxmltree::Node as Xml;

use crate::import::{
    constructed_variable_driver::{
        declared_producer_count, direct_scalar_literal, plain_parent_chain,
        uniquely_declared_output,
    },
    graph::GraphBuilder,
    presence::{json_plain_non_null, json_property_required},
    schema::{ComponentFormat, SchemaComponent, TARGET_DOCUMENT_PATH_PORT, schema_node_at},
    scope::{BindingOccurrence, ScopeBuilder, TargetLeaf},
    target_iteration::literal_constant_value,
};

mod saved;
use saved::{Claims, Design, attributes, named, one_child};

pub(super) fn install(
    target: &SchemaComponent,
    structure: Xml<'_, '_>,
    copies: &BTreeSet<u32>,
    builder: &mut GraphBuilder<'_>,
    scopes: &mut ScopeBuilder,
) {
    if target.options.edi_kind != Some(EdiBoundaryKind::X12)
        || !builder
            .intermediates
            .iter()
            .any(|component| component.is_variable && component.format == ComponentFormat::Edi)
    {
        return;
    }
    let claims = Claims::read(structure);
    let (candidates, refusals) = candidates(target, builder, scopes, &claims);
    for (path, reason) in refusals {
        warn(builder, &path, reason);
    }
    if candidates.is_empty() {
        return;
    }
    let design = Design::read(structure, builder.edge_from, copies);
    for candidate in candidates {
        let plan = design
            .as_ref()
            .map_err(|reason| *reason)
            .and_then(|design| {
                Proof {
                    design,
                    target,
                    builder,
                    scopes,
                }
                .plan(&candidate, structure)
            });
        match plan {
            Ok(plan) => plan.install(builder, scopes),
            Err(reason) => warn(
                builder,
                &[candidate.target_path, candidate.child_path].concat(),
                reason,
            ),
        }
    }
}

fn warn(builder: &mut GraphBuilder<'_>, path: &[String], reason: &str) {
    let path = path.join("/");
    builder.warnings.push(format!(
        "X12 segment construction into `{path}` is unsupported: {reason}; segment skipped"
    ));
}

struct Candidate<'a> {
    target_input: u32,
    target_path: &'a [String],
    loop_output: u32,
    loop_component: &'a SchemaComponent,
    child_input: u32,
    child_path: &'a [String],
    segment_output: u32,
    segment: &'a SchemaComponent,
}

type Refusals = BTreeMap<Vec<String>, &'static str>;

fn candidates<'a>(
    target: &'a SchemaComponent,
    builder: &GraphBuilder<'a>,
    scopes: &ScopeBuilder,
    claims: &Claims,
) -> (Vec<Candidate<'a>>, Refusals) {
    let variable = |output| {
        builder.intermediates.iter().copied().find(|component| {
            component.is_variable
                && component.format == ComponentFormat::Edi
                && component.declares_output(output)
        })
    };
    let mut candidates = Vec::new();
    let mut refusals = Refusals::new();
    let compiled = target
        .port_declarations
        .as_ref()
        .is_some_and(|facts| facts.complete_x12_config());
    let target_wires = target
        .ports
        .iter()
        .filter(|(input, path)| target.input_keys.contains(input) && !path.is_empty())
        .flat_map(move |(&input, path)| {
            claims
                .outputs(input)
                .map(move |output| (input, path, output))
        });
    for (target_input, target_path, loop_output) in target_wires {
        let Some(loop_component) = variable(loop_output) else {
            continue;
        };
        let Some(output_path) = loop_component.ports.get(&loop_output) else {
            continue;
        };
        if !group_output(loop_component, output_path) {
            continue;
        }
        let target_loop = compiled
            .then(|| compiled_loop(&target.schema, target_path))
            .flatten();
        for (&child_input, path) in &loop_component.ports {
            let Some(child_path) = path.strip_prefix(output_path.as_slice()) else {
                continue;
            };
            if child_path.is_empty() || !loop_component.input_keys.contains(&child_input) {
                continue;
            }
            let repeated_segment = match (target_loop, child_path) {
                (Some(target_loop), [name]) => segment_child(target_loop, name)
                    .map(SchemaCursor::schema)
                    .filter(|segment| segment.repeating),
                _ => None,
            };
            if claims.incomplete(child_input)
                && (repeated_segment.is_some() || group_output(loop_component, path))
            {
                refusals.insert([target_path.as_slice(), child_path].concat(), saved::CLAIMS);
                continue;
            }
            for segment_output in claims.outputs(child_input) {
                let declaration = variable(segment_output)
                    .and_then(|owner| Some((owner, owner.ports.get(&segment_output)?)));
                let is_group = declaration.is_some_and(|(owner, path)| group_output(owner, path));
                let constructor = declaration.filter(|(owner, path)| {
                    is_group && !forwards_group(owner, path, builder, claims)
                });
                let Some((segment, _)) = constructor else {
                    if let Some(schema) = repeated_segment {
                        let segment_path = [target_path.as_slice(), child_path].concat();
                        if declaration.is_some() && !is_group
                            || builder.edge_from.get(&child_input) != Some(&segment_output)
                            || !ordinary_segment_copy(
                                &segment_path,
                                schema,
                                segment_output,
                                builder,
                                scopes,
                            )
                        {
                            refusals.insert(
                                segment_path,
                                "a compiled segment input requires a compatible segment producer",
                            );
                        }
                    }
                    continue;
                };
                candidates.push(Candidate {
                    target_input,
                    target_path,
                    loop_output,
                    loop_component,
                    child_input,
                    child_path,
                    segment_output,
                    segment,
                });
            }
        }
    }
    (candidates, refusals)
}

fn compiled_loop<'a>(schema: &'a SchemaNode, path: &[String]) -> Option<SchemaCursor<'a>> {
    let mut cursor = SchemaCursor::root(schema);
    for name in path {
        cursor = cursor
            .children()
            .find(|child| child.schema().name == *name)?;
        if cursor.segment_id().is_some() {
            return None;
        }
    }
    cursor.schema().repeating.then_some(cursor)
}

fn segment_child<'a>(parent: SchemaCursor<'a>, name: &str) -> Option<SchemaCursor<'a>> {
    parent
        .children()
        .find(|child| child.schema().name == name && child.segment_id().is_some())
}

fn ordinary_segment_copy(
    path: &[String],
    segment: &SchemaNode,
    output: u32,
    builder: &GraphBuilder<'_>,
    scopes: &ScopeBuilder,
) -> bool {
    // A same-named child scope is insufficient: ordinary whole-group projection
    // can copy a repeated source group even when an unrelated child wire exists.
    let Some(scope) = scopes.scope(path) else {
        return false;
    };
    let ScopeIteration::Source(relative) = &scope.iteration else {
        return false;
    };
    if scope.construction != ScopeConstruction::CopyCurrentSource {
        return false;
    }
    let feed = builder.resolve_iteration_feed(output);
    if feed.computed_source.is_some()
        || feed.db_where_component.is_some()
        || feed.has_filter
        || !feed.udf_filters.is_empty()
        || feed.has_key_grouping
        || feed.has_start_grouping
        || feed.has_adjacent_grouping
        || feed.has_end_grouping
        || feed.has_block_grouping
        || feed.distinct_key.is_some()
        || feed.has_sort
        || feed.has_windows()
        || feed.order_issue.is_some()
        || !feed.projections.is_empty()
    {
        return false;
    }
    builder.iteration_source_path(&feed).is_some_and(|source| {
        let absolute = builder.context_path(&source);
        let parent = scopes.enclosing_anchor(path);
        builder.schema_node(&source).is_some_and(|node| {
            node.repeating && node.name == segment.name && node.kind == segment.kind
        }) && scopes.anchors.get(path) == Some(&absolute)
            && relative.as_slice()
                == absolute
                    .strip_prefix(parent.as_slice())
                    .unwrap_or(&absolute)
    })
}

fn group_output(component: &SchemaComponent, path: &[String]) -> bool {
    schema_node_at(&component.schema, path)
        .is_some_and(|node| matches!(node.kind, SchemaKind::Group { .. }))
}

// Existing physical-group and collection routes retain their ordinary lowering.
fn forwards_group(
    component: &SchemaComponent,
    path: &[String],
    builder: &GraphBuilder<'_>,
    claims: &Claims,
) -> bool {
    let mut has_structural_input = false;
    for (key, input) in &component.ports {
        if !component.input_keys.contains(key) || !claims.connected(*key) {
            continue;
        }
        if input.len() > path.len() && input.starts_with(path) {
            return false;
        }
        has_structural_input |= path.starts_with(input) && builder.edge_from.contains_key(key);
    }
    has_structural_input
}

struct Proof<'a, 'graph, 'doc, 'xml> {
    design: &'a Design<'doc, 'xml>,
    target: &'a SchemaComponent,
    builder: &'a GraphBuilder<'graph>,
    scopes: &'a ScopeBuilder,
}

impl<'doc, 'xml> Proof<'_, '_, 'doc, 'xml> {
    fn plan(
        &self,
        candidate: &Candidate<'_>,
        structure: Xml<'_, '_>,
    ) -> Result<Plan, &'static str> {
        let child = [candidate.target_path, candidate.child_path].concat();
        let [segment_name] = candidate.child_path else {
            return Err("the segment must be a direct child of the copied loop");
        };
        if !self
            .target
            .port_declarations
            .as_ref()
            .is_some_and(|facts| facts.complete_x12_config())
            || self.target.has_target_node_controls
            || self.target.ports.iter().any(|(key, path)| {
                self.builder.edge_from.contains_key(key)
                    && (path.as_slice() == [TARGET_DOCUMENT_PATH_PORT] || path.starts_with(&child))
            })
            || self.scopes.scope(&child).is_some()
            || self
                .target
                .input_branch_paths
                .iter()
                .any(|(_, path)| child.starts_with(path) || path.starts_with(&child))
        {
            return Err(
                "the physical target has unresolved configuration, controls or competing segment bindings",
            );
        }

        let (loop_cursor, segment_cursor) = self
            .target_segments(candidate.target_path, segment_name)
            .ok_or("the compiled target path is not one loop and its direct segment")?;
        if self.design.wire(candidate.target_input)? != (candidate.loop_output, true)
            || self.design.wire(candidate.child_input)? != (candidate.segment_output, true)
        {
            return Err("both the loop and the segment require an explicit Copy-All connection");
        }
        let loop_input = connected_at(self.target, candidate.target_path, self.builder)
            .filter(|key| *key == candidate.target_input)
            .ok_or("the physical loop must have one connected input")?;
        let target_entry = self
            .target_entry(loop_input, candidate.target_path)
            .ok_or("the physical loop pin is not on its declared catalog path")?;
        let writer = self
            .design
            .component(target_entry)
            .ok_or("the physical writer is ambiguous")?;
        let loop_root = self
            .edi_output(
                candidate.loop_component,
                candidate.loop_output,
                loop_cursor.schema(),
                candidate.target_path,
                writer,
            )
            .ok_or("the loop variable does not select the same compiled loop and parent")?;
        let segment_root = self
            .edi_output(
                candidate.segment,
                candidate.segment_output,
                segment_cursor.schema(),
                &child,
                writer,
            )
            .ok_or("the segment variable does not select the same compiled segment and parent")?;
        let child_entry = self.design.entry(candidate.child_input, "inpkey");
        if !candidate
            .loop_component
            .unambiguous_declared_input(candidate.child_input)
            || child_entry.is_none_or(|entry| {
                entry.parent() != Some(loop_root)
                    || entry.attribute("name") != Some(segment_name.as_str())
                    || entry.attribute("type").is_some()
            })
            || connected_at(candidate.loop_component, candidate.child_path, self.builder)
                != Some(candidate.child_input)
            || candidate.loop_component.ports.iter().any(|(key, path)| {
                path.len() > 1
                    && path.starts_with(candidate.child_path)
                    && self.builder.edge_from.contains_key(key)
            })
        {
            return Err("the copied segment has competing or misplaced child inputs");
        }

        let row = self.row(candidate, loop_root, target_entry).ok_or(
            "the loop does not have one plain current JSON item in its enclosing source context",
        )?;
        self.check_scope_hints(structure, &child)?;
        self.assignments(candidate.segment, segment_root, &child, row)
            .ok_or("the segment must have complete scalar assignments in the current item, with an independent literal")
    }

    /// `import.rs` restores versioned hints after this pass. Prove the raw
    /// affected hints before their keys collapse, including ancestor scopes.
    fn check_scope_hints(
        &self,
        structure: Xml<'_, '_>,
        receiver: &[String],
    ) -> Result<(), &'static str> {
        const HINT: &str =
            "saved scope source hint changes or does not prove the loop or ancestor source";
        let mut seen = BTreeSet::new();
        for metadata in named(structure, "ferrule-scope-sources") {
            for hint in metadata.children().filter(Xml::is_element) {
                let Some(path) = hint
                    .attribute("targetkey")
                    .and_then(|key| key.parse::<u32>().ok())
                    .and_then(|key| self.target.ports.get(&key))
                    .filter(|path| receiver.starts_with(path))
                else {
                    continue;
                };
                if metadata.attribute("version") != Some("1")
                    || !attributes(metadata, &["version"])
                    || !hint.has_tag_name("scope")
                    || !attributes(hint, &["targetkey", "source"])
                    || hint.children().any(|node| node.is_element())
                    || !seen.insert(path.as_slice())
                {
                    return Err(HINT);
                }
                let Some(ScopeIteration::Source(expected)) =
                    self.scopes.scope(path).map(|scope| &scope.iteration)
                else {
                    return Err(HINT);
                };
                let source = hint
                    .attribute("source")
                    .filter(|source| source.len() <= 4096)
                    .ok_or(HINT)?;
                if !serde_json::from_str::<Vec<String>>(source)
                    .is_ok_and(|relative| relative == *expected)
                {
                    return Err(HINT);
                }
            }
        }
        Ok(())
    }

    fn target_segments<'a>(
        &'a self,
        path: &[String],
        segment: &str,
    ) -> Option<(SchemaCursor<'a>, SchemaCursor<'a>)> {
        let cursor = compiled_loop(&self.target.schema, path)?;
        let child = segment_child(cursor, segment)?;
        child
            .schema()
            .item_count_range
            .is_none_or(|range| range.contains_count(1))
            .then_some((cursor, child))
    }

    fn target_entry(&self, key: u32, path: &[String]) -> Option<Xml<'doc, 'xml>> {
        let entry = self.design.entry(key, "inpkey")?;
        if self.has_filename_feed(entry) {
            return None;
        }
        let raw_names = entry_names(entry)?;
        let raw_names = raw_names
            .strip_prefix(&["FileInstance"])
            .unwrap_or(&raw_names);
        (self.target.unambiguous_declared_input(key)
            && raw_names.first() == Some(&"document")
            && raw_names.get(1) == Some(&self.target.schema.name.as_str())
            && raw_names[2..]
                .iter()
                .copied()
                .eq(path.iter().map(String::as_str)))
        .then_some(entry)
    }

    fn edi_output(
        &self,
        component: &SchemaComponent,
        output: u32,
        schema: &SchemaNode,
        path: &[String],
        writer: Xml<'doc, 'xml>,
    ) -> Option<Xml<'doc, 'xml>> {
        let entry = self.design.entry(output, "outkey")?;
        let raw = self.design.component(entry)?;
        let data = variable_data(raw, entry, &schema.name)?;
        if data.children().filter(Xml::is_element).count() != 3 {
            return None;
        }
        let parameter = one_child(data, "parameter")?;
        let selector = one_child(parameter, "root")?;
        let mut declared = selector.children().filter(Xml::is_element);
        let identity = std::iter::once(&self.target.schema.name).chain(path);
        if component.schema != *schema
            || !component.ports.get(&output)?.is_empty()
            || component.has_target_node_controls
            || !uniquely_declared_output(output, self.builder)
            || self
                .builder
                .edge_from
                .values()
                .filter(|key| **key == output)
                .count()
                != 1
            || catalog(raw)? != catalog(writer)?
            || !identity.into_iter().all(|name| {
                declared.next().is_some_and(|entry| {
                    entry.has_tag_name("entry")
                        && entry.attribute("name") == Some(name.as_str())
                        && attributes(entry, &["name"])
                        && !entry.children().any(|child| child.is_element())
                })
            })
            || declared.next().is_some()
        {
            return None;
        }
        Some(entry)
    }

    fn row<'a>(
        &'a self,
        candidate: &Candidate<'_>,
        loop_root: Xml<'doc, 'xml>,
        target_entry: Xml<'doc, 'xml>,
    ) -> Option<Row<'a, 'doc, 'xml>> {
        let [source] = self.builder.sources else {
            return None;
        };
        if source.format != ComponentFormat::Json
            || !source.json_schema_authoritative
            || source.options.external_source.is_some()
            || source.options.json_lines
            || source.options.json5_interchange_dependency.is_some()
            || source.dynamic_json.is_some()
            || source.schema.repeating
            || !json_plain_non_null(&source.schema)
            || self.inputs(source).next().is_some()
            || !plain_parent_chain(
                &[candidate.target_path, candidate.child_path].concat(),
                self.scopes,
            )
        {
            return None;
        }
        let loop_key = connected_at(candidate.loop_component, &[], self.builder)?;
        if self.design.entry(loop_key, "inpkey")? != loop_root
            || !candidate
                .loop_component
                .unambiguous_declared_input(loop_key)
        {
            return None;
        }
        let feed = self.design.edge(loop_key, false)?;
        let (row_output, view) = self.object_view(feed)?;
        let row = self.item(source, row_output)?;
        if let Some(view) = &view {
            let item = schema_node_at(&source.schema, row.path)?;
            if view.component.schema.kind != item.kind
                || !json_plain_non_null(&view.component.schema)
            {
                return None;
            }
        }
        let mut anchor: &[String] = &[];
        for length in 0..=candidate.target_path.len() {
            let path = &candidate.target_path[..length];
            let Some(ScopeIteration::Source(relative)) =
                self.scopes.scope(path).map(|scope| &scope.iteration)
            else {
                if self.target.ports.iter().any(|(key, declared)| {
                    declared == path && self.builder.edge_from.contains_key(key)
                }) {
                    return None;
                }
                continue;
            };
            let actual = self.scopes.anchors.get(path)?;
            let at_loop = path == candidate.target_path;
            if actual.len() <= anchor.len()
                || !row.path.starts_with(actual)
                || actual.strip_prefix(anchor)? != relative.as_slice()
                || self.scopes.scope(path)?.iteration_output != IterationOutput::Repeated
                || at_loop != (actual.as_slice() == row.path)
            {
                return None;
            }
            if !at_loop {
                let key = connected_at(self.target, path, self.builder)?;
                let parent = self.target_entry(key, path)?;
                if !target_entry.ancestors().any(|entry| entry == parent)
                    || self.item(source, self.design.edge(key, false)?)?.path != actual.as_slice()
                {
                    return None;
                }
            }
            anchor = actual;
        }
        (anchor == row.path && self.scopes.anchors.contains_key(candidate.target_path)).then_some(
            Row {
                view,
                physical: source,
                item: row,
            },
        )
    }

    fn object_view(&self, feed: u32) -> Option<(u32, Option<View<'_, 'doc, 'xml>>)> {
        let Some(component) = self
            .builder
            .intermediates
            .iter()
            .copied()
            .find(|component| component.declares_output(feed))
        else {
            return Some((feed, None));
        };
        let root = self.design.entry(feed, "outkey")?;
        let raw = self.design.component(root)?;
        let data = variable_data(raw, root, "object")?;
        let input = connected_at(component, &[], self.builder)?;
        let source = self
            .design
            .edge(input, true)
            .or_else(|| self.design.edge(input, false))?;
        if component.format != ComponentFormat::Json
            || component.schema.repeating
            || component.options.json_schema_unresolved_reference.is_some()
            || !ordinary_object_view(data)
            || !component.is_variable
            || component.compute_when_key.is_some()
            || component.has_target_node_controls
            || !component.unambiguous_declared_input(input)
            || !uniquely_declared_output(feed, self.builder)
            || self.design.entry(input, "inpkey")? != root
            || !component.ports.get(&feed)?.is_empty()
            || self.inputs(component).any(|key| key != input)
        {
            return None;
        }
        Some((source, Some(View { component, root })))
    }

    fn item<'a>(&self, source: &'a SchemaComponent, feed: u32) -> Option<Item<'a, 'doc, 'xml>> {
        let pin = self.design.entry(feed, "outkey")?;
        let path = source.ports.get(&feed)?;
        if !source.unambiguous_declared_output(feed)
            || !source.json_array_object_frame_port(feed)
            || pin.attribute("name") != Some("object")
            || declared_producer_count(feed, self.builder) != 1
            || self.builder.has_source_node_functions(feed)
            || self.has_filename_feed(pin)
            || path.is_empty()
        {
            return None;
        }
        let mut schema = &source.schema;
        for name in path {
            if !json_property_required(schema, name) {
                return None;
            }
            schema = schema.child(name)?;
            if !json_plain_non_null(schema)
                || !matches!(schema.kind, SchemaKind::Group { .. })
                || !schema.alternatives().is_empty()
                || schema.json_tuple.is_some()
                || schema.recursive_ref.is_some()
            {
                return None;
            }
        }
        schema.repeating.then_some(Item { path, pin })
    }

    fn has_filename_feed(&self, entry: Xml<'_, '_>) -> bool {
        entry
            .ancestors()
            .take_while(|parent| parent.has_tag_name("entry"))
            .any(|parent| {
                parent.attribute("name") == Some("FileInstance")
                    && parent
                        .attribute("inpkey")
                        .and_then(|key| key.parse::<u32>().ok())
                        .is_some_and(|key| self.builder.edge_from.contains_key(&key))
            })
    }

    fn inputs<'a>(&'a self, component: &'a SchemaComponent) -> impl Iterator<Item = u32> + 'a {
        component
            .input_keys
            .iter()
            .copied()
            .filter(|key| self.builder.edge_from.contains_key(key))
    }

    fn assignments(
        &self,
        segment: &SchemaComponent,
        root: Xml<'doc, 'xml>,
        path: &[String],
        row: Row<'_, 'doc, 'xml>,
    ) -> Option<Plan> {
        let SchemaKind::Group { children, .. } = &segment.schema.kind else {
            return None;
        };
        if children.is_empty()
            || children.len() > 64
            || !children
                .iter()
                .all(|node| node.is_scalar() && !node.repeating && node.alternatives().is_empty())
        {
            return None;
        }
        let mut values = BTreeMap::new();
        let mut present = false;
        for input in self.inputs(segment) {
            let [field] = segment.ports.get(&input)?.as_slice() else {
                return None;
            };
            let entry = self.design.entry(input, "inpkey")?;
            if !segment.unambiguous_declared_input(input)
                || entry.parent() != Some(root)
                || entry.attribute("name") != Some(field.as_str())
                || entry.attribute("type").is_some()
                || entry.children().any(|child| child.is_element())
            {
                return None;
            }
            let SchemaKind::Scalar { ty } = segment.schema.child(field)?.kind else {
                return None;
            };
            let feed = self.design.edge(input, false)?;
            let value = if self.design.literal(feed) && direct_scalar_literal(feed, self.builder) {
                let value = literal_constant_value(feed, self.builder)?;
                if !matches!(
                    (&value, ty),
                    (Value::String(_), ScalarType::String)
                        | (Value::Int(_), ScalarType::Int)
                        | (Value::Bool(_), ScalarType::Bool)
                        | (Value::Float(_), ScalarType::Float)
                ) {
                    return None;
                }
                present |= !matches!(&value, Value::String(text) if text.trim().is_empty());
                Assignment::Literal(value)
            } else {
                Assignment::Field(self.scalar(feed, ty, &row)?)
            };
            let leaf = TargetLeaf::from_path(&[path, std::slice::from_ref(field)].concat())?;
            if values.insert(field, (leaf, value)).is_some() {
                return None;
            }
        }
        // A nonblank literal anchors the segment, so a row whose source fields
        // are all absent still writes it once; field-only segments are refused.
        present.then(|| Plan {
            row: row.item.path.to_vec(),
            assignments: values.into_values().collect(),
        })
    }

    fn scalar(&self, feed: u32, ty: ScalarType, row: &Row<'_, 'doc, 'xml>) -> Option<Vec<String>> {
        let pin = self.design.entry(feed, "outkey")?;
        if self.builder.has_source_node_functions(feed) {
            return None;
        }
        let relative = if let Some(view) = row
            .view
            .as_ref()
            .filter(|view| view.component.declares_output(feed))
        {
            if !uniquely_declared_output(feed, self.builder)
                || !view.component.json_scalar_port(feed, ty)
                || pin.parent()?.parent()? != view.root
            {
                return None;
            }
            view.component.ports.get(&feed)?.as_slice()
        } else {
            if !row.physical.unambiguous_declared_output(feed)
                || !row.physical.json_scalar_port(feed, ty)
                || declared_producer_count(feed, self.builder) != 1
                || pin.parent()?.parent()? != row.item.pin
            {
                return None;
            }
            row.physical.ports.get(&feed)?.strip_prefix(row.item.path)?
        };
        let [field] = relative else { return None };
        let leaf = schema_node_at(&row.physical.schema, row.item.path)?.child(field)?;
        (!leaf.repeating
            && json_plain_non_null(leaf)
            && matches!(leaf.kind, SchemaKind::Scalar { ty: actual } if actual == ty))
        .then(|| relative.to_vec())
    }
}

struct View<'a, 'doc, 'xml> {
    component: &'a SchemaComponent,
    root: Xml<'doc, 'xml>,
}

struct Item<'a, 'doc, 'xml> {
    path: &'a [String],
    pin: Xml<'doc, 'xml>,
}

struct Row<'a, 'doc, 'xml> {
    physical: &'a SchemaComponent,
    item: Item<'a, 'doc, 'xml>,
    view: Option<View<'a, 'doc, 'xml>>,
}

enum Assignment {
    Literal(Value),
    Field(Vec<String>),
}

struct Plan {
    row: Vec<String>,
    assignments: Vec<(TargetLeaf, Assignment)>,
}

impl Plan {
    fn install(self, builder: &mut GraphBuilder<'_>, scopes: &mut ScopeBuilder) {
        for (leaf, value) in self.assignments {
            let node = match value {
                Assignment::Literal(value) => builder.alloc(Node::Const { value }),
                Assignment::Field(path) => builder.source_field(Some(self.row.clone()), path),
            };
            scopes.add_binding(leaf, node, BindingOccurrence::Expression);
        }
    }
}

fn connected_at(
    component: &SchemaComponent,
    path: &[String],
    builder: &GraphBuilder<'_>,
) -> Option<u32> {
    let mut connected = component.ports.iter().filter(|(key, declared)| {
        declared.as_slice() == path
            && component.input_keys.contains(key)
            && builder.edge_from.contains_key(key)
    });
    let (&key, _) = connected.next()?;
    connected.next().is_none().then_some(key)
}

fn entry_names<'doc>(entry: Xml<'doc, '_>) -> Option<Vec<&'doc str>> {
    let mut result = Vec::new();
    for ancestor in entry
        .ancestors()
        .take_while(|node| node.has_tag_name("entry"))
    {
        if ancestor.attribute("type").is_some() {
            return None;
        }
        result.push(ancestor.attribute("name")?);
    }
    result.reverse();
    Some(result)
}

fn variable_data<'doc, 'xml>(
    component: Xml<'doc, 'xml>,
    entry: Xml<'doc, 'xml>,
    root_name: &str,
) -> Option<Xml<'doc, 'xml>> {
    if !component
        .children()
        .filter(Xml::is_element)
        .all(|node| node.has_tag_name("data") || node.has_tag_name("view"))
    {
        return None;
    }
    let data = one_child(component, "data")?;
    let root = one_child(data, "root")?;
    let document = one_child(root, "entry")?;
    let parameter = one_child(data, "parameter")?;
    (attribute_name(document, "document")
        && document.attribute("inpkey").is_none()
        && document.attribute("outkey").is_none()
        && one_child(document, "entry")? == entry
        && attribute_name(entry, root_name)
        && parameter.attribute("usageKind") == Some("variable"))
    .then_some(data)
}

fn attribute_name(entry: Xml<'_, '_>, name: &str) -> bool {
    entry.attribute("name") == Some(name) && entry.attribute("type").is_none()
}

fn ordinary_object_view(data: Xml<'_, '_>) -> bool {
    // The ordinary physical-reader schema flag intentionally excludes variables.
    // Only the existing singular object selector can participate here.
    let Some(json) = one_child(data, "json") else {
        return false;
    };
    let Some(selector) =
        one_child(data, "parameter").and_then(|parameter| one_child(parameter, "root"))
    else {
        return false;
    };
    if !attributes(json, &["schema"])
        || json.attribute("schema").is_none_or(str::is_empty)
        || json.children().any(|child| child.is_element())
        || data.children().filter(Xml::is_element).count() != 3
    {
        return false;
    }
    let steps = selector
        .children()
        .filter(Xml::is_element)
        .collect::<Vec<_>>();
    let [root, object, properties @ ..] = steps.as_slice() else {
        return false;
    };
    let (pairs, remainder) = properties.as_chunks::<2>();
    attribute_name(*root, "root")
        && attribute_name(*object, "object")
        && remainder.is_empty()
        && pairs.iter().all(|[property, value]| {
            property.attribute("type") == Some("json-property") && attribute_name(*value, "object")
        })
        && steps.iter().all(|entry| {
            entry.has_tag_name("entry")
                && attributes(*entry, &["name", "type"])
                && !entry.children().any(|child| child.is_element())
        })
}

fn catalog<'doc>(component: Xml<'doc, '_>) -> Option<(&'doc str, Vec<&'doc str>)> {
    let text = one_child(one_child(component, "data")?, "text")?;
    if text.tag_name().namespace().is_some()
        || text.attribute("type") != Some("edi")
        || text.attribute("kind") != Some("EDIX12")
    {
        return None;
    }
    let messages = one_child(text, "messages")?;
    let selected = named(messages, "message")
        .map(|message| message.attribute("type"))
        .collect::<Option<Vec<_>>>()?;
    Some((text.attribute("config")?, selected))
}
