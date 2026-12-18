use std::collections::{BTreeMap, BTreeSet};

use ir::{ScalarType, Value};
use mapping::{AggregateOp, Node, NodeId, RuntimeValue};

use super::function::{
    aggregate_op, is_lang_positive, map_component_name, parse_constant,
    value_map_input_mode_warning,
};
use super::graph::GraphBuilder;
use super::iteration::split_at_innermost_repeating;
use super::schema::{ComponentFormat, JsonDynamicPort, schema_node_at, split_json_dynamic_port};
use super::source::SourcePath;

impl GraphBuilder<'_> {
    pub(super) fn fn_node(&mut self, idx: usize) -> NodeId {
        if let Some(&id) = self.fn_nodes.get(&idx) {
            return id;
        }
        if let Some(id) = self.lazy_string_substitution_node(idx) {
            return id;
        }
        // Reserve the id first so cycles cannot recurse forever.
        let id = self.next_id;
        self.next_id += 1;
        self.fn_nodes.insert(idx, id);

        // Aggregates take a sequence connection, not scalar arguments, so
        // they must not materialize their feeds as SourceFields.
        let name = self.fn_components[idx].name.clone();
        if name == "exists"
            && self.fn_components[idx].library == "core"
            && self.fn_components[idx].kind == 5
        {
            if let Some(node) = self.sequence_exists_node(idx) {
                self.graph.nodes.insert(id, node);
                return id;
            }
            if let Some(node) = self.source_collection_exists_node(idx) {
                self.graph.nodes.insert(id, node);
                return id;
            }
        }
        if let Some(op) = aggregate_op(&name).filter(|_| self.fn_components[idx].kind == 5) {
            let node = match self.aggregate_node(op, idx) {
                Ok(Some(node)) => node,
                Ok(None) => {
                    self.unsupported_aggregate_call(&name, "has an unresolvable sequence input")
                }
                Err(reason) if self.owns_filtered_count_index(idx) => {
                    self.refuse_filtered_count(&reason);
                    Node::Unconnected
                }
                Err(reason) => self.unsupported_aggregate_call(
                    &name,
                    &format!("cannot import its sequence: {reason}"),
                ),
            };
            self.graph.nodes.insert(id, node);
            return id;
        }
        if name == "position" && self.fn_components[idx].kind == 5 {
            let generator = self.input_feed(idx, 0).and_then(|feed| {
                let owner = *self.fn_by_output.get(&feed)?;
                let component = &self.fn_components[owner];
                (component.library == "core"
                    && component.kind == 5
                    && matches!(
                        component.name.as_str(),
                        "generate-sequence" | "tokenize" | "tokenize-by-length" | "tokenize-regexp"
                    ))
                .then_some(owner)
            });
            let node = if let Some(node) = self.join_position_node(idx) {
                node
            } else if let Some(generator) = generator {
                Node::GeneratedPosition {
                    item: self.sequence_item(generator),
                }
            } else {
                Node::Position {
                    collection: self.position_collection(idx),
                }
            };
            self.graph.nodes.insert(id, node);
            return id;
        }
        if name == "auto-number" && self.fn_components[idx].kind == 5 {
            let node = self.auto_number_node(idx);
            self.graph.nodes.insert(id, node);
            return id;
        }
        if name == "logical-and"
            && self.fn_components[idx].kind == 5
            && let Some(node) = self.dynamic_boolean_property_node(idx)
        {
            self.graph.nodes.insert(id, node);
            return id;
        }
        if self.fn_components[idx].library == "db"
            && self.fn_components[idx].kind == 5
            && matches!(name.as_str(), "is-null" | "is-not-null")
        {
            let node = self.db_null_predicate_node(idx, &name);
            self.graph.nodes.insert(id, node);
            return id;
        }
        if self.fn_components[idx].library == "xbrl"
            && self.fn_components[idx].kind == 5
            && matches!(
                name.as_str(),
                "xbrl-measure-currency" | "xbrl-measure-shares"
            )
        {
            let node = self.xbrl_measure_node(idx, &name);
            self.graph.nodes.insert(id, node);
            return id;
        }
        if self.fn_components[idx].library == "core"
            && self.fn_components[idx].kind == 4
            && self.fn_components[idx].name == "if-else"
            && let Some(node) = super::json_variable::scalar_lowering::lower_true_gated_if_else_node(
                self, idx, None,
            )
        {
            self.graph.nodes.insert(id, node);
            return id;
        }
        let fc = &self.fn_components[idx];
        let numeric_inputs = matches!(fc.name.as_str(), "add" | "subtract" | "multiply" | "divide");

        let mut input_ids = Vec::with_capacity(fc.inputs.len());
        for input in fc.inputs.clone() {
            let feed = input.and_then(|k| self.edge_from.get(&k).copied());
            let node = feed.and_then(|from| {
                numeric_inputs
                    .then(|| self.numeric_string_constant(from))
                    .flatten()
                    .or_else(|| self.value_node(from))
            });
            input_ids.push(node);
        }
        let input_or_null = |builder: &mut Self, i: usize| {
            input_ids
                .get(i)
                .copied()
                .flatten()
                .unwrap_or_else(|| builder.const_null())
        };

        let node = match (fc.name.as_str(), fc.kind) {
            ("constant", _) => {
                let (value, datatype) = fc.constant.clone().unwrap_or_default();
                Node::Const {
                    value: parse_constant(&value, &datatype),
                }
            }
            ("mfd-filepath", _) => Node::RuntimeValue {
                value: RuntimeValue::MappingFilePath,
            },
            ("main-mfd-filepath", _) => Node::RuntimeValue {
                value: RuntimeValue::MainMappingFilePath,
            },
            ("now", _) => Node::RuntimeValue {
                value: RuntimeValue::CurrentDateTime,
            },
            ("current-dateTime", 5) if fc.library == "xpath2" => Node::RuntimeValue {
                value: RuntimeValue::CurrentDateTime,
            },
            ("set-empty", _) => Node::Const { value: Value::Null },
            ("set-xsi-nil", _) => Node::Const {
                value: Value::xml_nil(),
            },
            ("not-exists", 5) if fc.library == "core" => {
                let input = input_or_null(self, 0);
                let exists = self.alloc(Node::Call {
                    function: "exists".to_string(),
                    args: vec![input],
                });
                Node::Call {
                    function: "not".to_string(),
                    args: vec![exists],
                }
            }
            _ if is_lang_positive(fc) => {
                let input = input_or_null(self, 0);
                let zero = self.alloc(Node::Const {
                    value: Value::Int(0),
                });
                let number = self.alloc(Node::Call {
                    function: "add".to_string(),
                    args: vec![input, zero],
                });
                Node::Call {
                    function: "greater_than".to_string(),
                    args: vec![number, zero],
                }
            }
            ("if-else", _) => self.if_else_node(&input_ids),
            ("value-map", _) => {
                let value_map = fc.valuemap.clone().unwrap_or_default();
                if value_map.unsupported_reason().is_some() {
                    let warning = value_map_input_mode_warning(&fc.library, &fc.name);
                    if !self.warnings.contains(&warning) {
                        self.warnings.push(warning);
                    }
                }
                let input = input_or_null(self, 0);
                let map = Node::ValueMap {
                    input,
                    input_type: value_map.input_type,
                    table: value_map.table,
                    default: value_map.default,
                };
                if value_map.pass_through_input {
                    let map = self.alloc(map);
                    Node::Call {
                        function: "substitute_missing".to_string(),
                        args: vec![map, input],
                    }
                } else {
                    map
                }
            }
            (name, _) => {
                let function = match map_component_name(fc) {
                    Some(mapped) => mapped.to_string(),
                    None => {
                        self.warnings.push(format!(
                            "function `{name}` has no ferrule equivalent; imported \
                             as-is and will fail at run time until replaced"
                        ));
                        if matches!(name, "random" | "format_guid_string") {
                            format!("unsupported:{}:{}:{name}", fc.library, fc.kind)
                        } else {
                            name.to_string()
                        }
                    }
                };
                if let Some(definition) = functions::builtin(&function)
                    && let Some(position) = (0..definition.arity.minimum())
                        .find(|&position| input_ids.get(position).copied().flatten().is_none())
                {
                    let state = if fc
                        .inputs
                        .get(position)
                        .copied()
                        .flatten()
                        .is_some_and(|input| self.edge_from.contains_key(&input))
                    {
                        "connected but could not be resolved"
                    } else {
                        "not connected"
                    };
                    self.warnings.push(format!(
                        "function `{name}` required input {} is {state}; function call is unsupported",
                        position + 1,
                    ));
                    let args = input_ids.iter().filter_map(|input| *input).collect();
                    self.graph.nodes.insert(
                        id,
                        Node::Call {
                            function: format!(
                                "unsupported:required-input:{}:{name}:{}",
                                fc.library,
                                position + 1
                            ),
                            args,
                        },
                    );
                    return id;
                }
                // The reference application declares the function's full optional pin set even
                // when callers leave its trailing optional arguments unwired.
                // Keep interior pin positions, but do not turn unused trailing
                // pins into ferrule arguments.
                let arity = input_ids.iter().rposition(Option::is_some).map_or(
                    usize::from(!matches!(function.as_str(), "create_guid" | "random")),
                    |last| last + 1,
                );
                let args: Vec<NodeId> = (0..arity)
                    .map(|i| {
                        input_ids.get(i).copied().flatten().unwrap_or_else(|| {
                            if function == "format_number" && i == 2 {
                                self.alloc(Node::Const {
                                    value: Value::String(".".into()),
                                })
                            } else {
                                self.const_null()
                            }
                        })
                    })
                    .collect();
                if is_null_propagating_boolean_call(&function) {
                    let nullable = self.nullable_args(&args);
                    let call = Node::Call { function, args };
                    self.wrap_nullable_guards(&nullable, call)
                } else {
                    Node::Call { function, args }
                }
            }
        };
        self.graph.nodes.insert(id, node);
        id
    }

    fn if_else_node(&mut self, inputs: &[Option<NodeId>]) -> Node {
        let paired_len = inputs.len() - inputs.len() % 2;
        if paired_len < 2 {
            return Node::Const { value: Value::Null };
        }
        let input_or_null = |builder: &mut Self, index: usize| {
            inputs
                .get(index)
                .copied()
                .flatten()
                .unwrap_or_else(|| builder.const_null())
        };
        let mut otherwise = if inputs.len() % 2 == 1 {
            input_or_null(self, inputs.len() - 1)
        } else {
            self.const_null()
        };
        for condition in (2..paired_len).step_by(2).rev() {
            let then = input_or_null(self, condition + 1);
            let condition = input_or_null(self, condition);
            let then = self.strip_proved_null_guards(condition, then);
            let branch = self.guard_if_condition(condition, then, otherwise);
            otherwise = self.alloc(branch);
        }
        let condition = input_or_null(self, 0);
        let then = input_or_null(self, 1);
        // Avoid duplicating an `if exists(x) { ... } else { null }` guard when
        // reimporting an exported guarded expression or hand-guarded MFD.
        if inputs.len() == 3
            && let Some(guarded) = self.exists_argument(condition)
            && matches!(
                self.graph.nodes.get(&otherwise),
                Some(Node::Const { value: Value::Null })
            )
            && self.null_guard_chain_covers(then, guarded, 0)
            && let Some(existing) = self.graph.nodes.get(&then).cloned()
        {
            return existing;
        }
        let then = self.strip_proved_null_guards(condition, then);
        self.guard_if_condition(condition, then, otherwise)
    }

    fn strip_proved_null_guards(&self, condition: NodeId, mut then: NodeId) -> NodeId {
        let mut proved = BTreeSet::new();
        self.collect_proved_present_nodes(condition, 0, &mut proved);
        if proved.is_empty() {
            return then;
        }
        let mut depth = 0;
        while depth < 16 {
            let Some(Node::If {
                condition: guard_condition,
                then: inner,
                else_,
            }) = self.graph.nodes.get(&then)
            else {
                break;
            };
            if !matches!(
                self.graph.nodes.get(else_),
                Some(Node::Const { value: Value::Null })
            ) {
                break;
            }
            let Some(guarded) = self.exists_argument(*guard_condition) else {
                break;
            };
            if !proved.contains(&guarded) {
                break;
            }
            then = *inner;
            depth += 1;
        }
        then
    }

    fn collect_proved_present_nodes(
        &self,
        id: NodeId,
        depth: usize,
        proved: &mut BTreeSet<NodeId>,
    ) {
        if depth >= 32 {
            return;
        }
        match self.graph.nodes.get(&id) {
            Some(Node::Call { function, args }) if function == "exists" && args.len() == 1 => {
                proved.insert(args[0]);
            }
            Some(Node::Call { function, args }) if function == "and" => {
                for &arg in args {
                    self.collect_proved_present_nodes(arg, depth + 1, proved);
                }
            }
            _ => {}
        }
    }

    pub(super) fn exists_argument(&self, id: NodeId) -> Option<NodeId> {
        match self.graph.nodes.get(&id) {
            Some(Node::Call { function, args }) if function == "exists" && args.len() == 1 => {
                Some(args[0])
            }
            _ => None,
        }
    }

    fn null_guard_chain_covers(&self, id: NodeId, target: NodeId, depth: usize) -> bool {
        if depth >= 8 {
            return false;
        }
        let Some(Node::If {
            condition,
            then,
            else_,
        }) = self.graph.nodes.get(&id)
        else {
            return false;
        };
        if !matches!(
            self.graph.nodes.get(else_),
            Some(Node::Const { value: Value::Null })
        ) {
            return false;
        }
        let Some(guarded) = self.exists_argument(*condition) else {
            return false;
        };
        if guarded == target {
            return true;
        }
        matches!(
            self.graph.nodes.get(&guarded),
            Some(Node::SourceField { .. } | Node::Const { .. })
        ) && self.null_guard_chain_covers(*then, target, depth + 1)
    }

    fn guard_if_condition(&mut self, condition: NodeId, then: NodeId, else_: NodeId) -> Node {
        let conditional = Node::If {
            condition,
            then,
            else_,
        };
        // Direct source-field conditions retain strict NotABool behavior for
        // existing strict-conditional proofs and constructed-variable fixtures.
        if self.is_guaranteed_present(condition)
            || matches!(
                self.graph.nodes.get(&condition),
                Some(Node::SourceField { .. })
            )
        {
            return conditional;
        }
        self.wrap_nullable_guards(&[condition], conditional)
    }

    fn nullable_args(&self, args: &[NodeId]) -> Vec<NodeId> {
        let mut nullable = Vec::new();
        for &arg in args {
            if !self.is_guaranteed_present(arg) && !nullable.contains(&arg) {
                nullable.push(arg);
            }
        }
        nullable
    }

    fn wrap_nullable_guards(&mut self, nullable: &[NodeId], mut node: Node) -> Node {
        for &arg in nullable.iter().rev() {
            let inner = self.alloc(node);
            let present = self.alloc(Node::Call {
                function: "exists".to_string(),
                args: vec![arg],
            });
            let absent = self.const_null();
            node = Node::If {
                condition: present,
                then: inner,
                else_: absent,
            };
        }
        node
    }

    pub(super) fn is_guaranteed_present(&self, id: NodeId) -> bool {
        let mut visiting = BTreeSet::new();
        let mut memo = BTreeMap::new();
        self.is_guaranteed_present_inner(id, 0, &mut visiting, &mut memo)
    }

    fn is_guaranteed_present_inner(
        &self,
        id: NodeId,
        depth: usize,
        visiting: &mut BTreeSet<NodeId>,
        memo: &mut BTreeMap<NodeId, bool>,
    ) -> bool {
        if let Some(&cached) = memo.get(&id) {
            return cached;
        }
        if depth >= 512 || !visiting.insert(id) {
            return false;
        }
        let present = match self.graph.nodes.get(&id) {
            Some(Node::Const { value }) => !matches!(value, Value::Null | Value::JsonNull(_)),
            Some(
                Node::Position { .. }
                | Node::GeneratedPosition { .. }
                | Node::JoinPosition { .. }
                | Node::RuntimeValue { .. }
                | Node::SequenceExists { .. }
                | Node::SourceDocumentPath
                | Node::Aggregate {
                    function: AggregateOp::Count,
                    ..
                }
                | Node::SequenceAggregate {
                    function: AggregateOp::Count,
                    ..
                }
                | Node::JoinAggregate {
                    function: AggregateOp::Count,
                    ..
                },
            ) => true,
            Some(Node::Call { function, .. }) => matches!(
                function.as_str(),
                "exists"
                    | "is_empty"
                    | "is_xml_nil"
                    | "is_json_null"
                    | "equal"
                    | "not_equal"
                    | "less_than"
                    | "greater_than"
                    | "less_or_equal"
                    | "greater_or_equal"
                    | "and"
                    | "or"
                    | "not"
            ),
            Some(Node::If {
                condition,
                then,
                else_,
            }) => {
                if self.is_guaranteed_present_inner(*then, depth + 1, visiting, memo)
                    && self.is_guaranteed_present_inner(*else_, depth + 1, visiting, memo)
                {
                    true
                } else {
                    matches!(
                        self.graph.nodes.get(condition),
                        Some(Node::Call { function, args })
                            if function == "exists" && args.as_slice() == [*then]
                    ) && self.is_guaranteed_present_inner(*else_, depth + 1, visiting, memo)
                }
            }
            Some(Node::SourceField { path, frame }) => {
                self.source_field_guaranteed_present(path, frame.as_deref())
            }
            _ => false,
        };
        visiting.remove(&id);
        memo.insert(id, present);
        present
    }

    fn source_field_guaranteed_present(&self, path: &[String], frame: Option<&[String]>) -> bool {
        let frame_slice = frame.unwrap_or_default();
        let first = frame_slice.first().or_else(|| path.first());
        let named_source = first.and_then(|head| {
            self.source_names
                .iter()
                .enumerate()
                .skip(1)
                .find_map(|(index, name)| (name == head).then_some(index))
        });
        let (source_index, frame_abs, rel_path) = match named_source {
            Some(index) if !frame_slice.is_empty() => (index, &frame_slice[1..], path),
            Some(index) => (index, frame_slice, path.get(1..).unwrap_or_default()),
            None => (0, frame_slice, path),
        };
        if rel_path.is_empty() {
            return false;
        }
        let Some(source) = self.sources.get(source_index) else {
            return false;
        };
        if !matches!(source.format, ComponentFormat::Xml | ComponentFormat::Json) {
            return false;
        }
        let Some(mut current) = schema_node_at(&source.schema, frame_abs) else {
            return false;
        };
        for segment in rel_path {
            if !current.alternatives().is_empty() || current.json_tuple.is_some() {
                return false;
            }
            let Some(child) = current.child(segment) else {
                return false;
            };
            if child.repeating
                || child.text
                || child.nillable
                || child.nullable
                || child.container_nullable
                || child.json_any
                || child.xml_wildcard_namespace.is_some()
            {
                return false;
            }
            match source.format {
                ComponentFormat::Xml => {
                    if child.xml_optional || (child.attribute && !child.xml_attribute_required) {
                        return false;
                    }
                }
                ComponentFormat::Json => {
                    if !super::presence::json_property_required(current, segment) {
                        return false;
                    }
                }
                _ => return false,
            }
            current = child;
        }
        true
    }

    fn source_collection_exists_node(&mut self, idx: usize) -> Option<Node> {
        let feed = self.input_feed(idx, 0)?;
        let mut source_path = self.source_abs_path(feed)?;
        if let Some(type_name) = self.xml_type_conditions.get(&feed).cloned()
            && self.schema_node(&source_path).is_some_and(|node| {
                node.alternatives()
                    .iter()
                    .any(|alternative| alternative.name == type_name)
            })
        {
            source_path.path.push(ir::XML_TYPE_FIELD.to_string());
            let marker = self.source_field_at(&source_path)?;
            let expected = self.alloc(Node::Const {
                value: Value::String(type_name),
            });
            return Some(Node::Call {
                function: "equal".to_string(),
                args: vec![marker, expected],
            });
        }
        if !self
            .schema_node(&source_path)
            .is_some_and(|node| node.repeating)
        {
            return None;
        }
        let collection = self.collection_path(source_path.source, &source_path.path)?;
        let count = self.alloc(Node::Aggregate {
            function: AggregateOp::Count,
            collection,
            value: Vec::new(),
            expression: None,
            arg: None,
        });
        let zero = self.alloc(Node::Const {
            value: Value::Int(0),
        });
        Some(Node::Call {
            function: "greater_than".to_string(),
            args: vec![count, zero],
        })
    }

    fn db_null_predicate_node(&mut self, idx: usize, name: &str) -> Node {
        let valid_pins = matches!(self.fn_components[idx].inputs.as_slice(), [Some(_)])
            && matches!(self.fn_components[idx].output_pins.as_slice(), [Some(_)]);
        if !valid_pins {
            self.warnings.push(format!(
                "database null predicate `{name}` has malformed pins; imported as Null (expected one input and one output)"
            ));
            return Node::Const { value: Value::Null };
        }
        let input = self
            .input_feed(idx, 0)
            .and_then(|feed| self.value_node(feed))
            .unwrap_or_else(|| self.const_null());
        let exists = Node::Call {
            function: "exists".to_string(),
            args: vec![input],
        };
        if name == "is-not-null" {
            exists
        } else {
            let exists = self.alloc(exists);
            Node::Call {
                function: "not".to_string(),
                args: vec![exists],
            }
        }
    }

    fn auto_number_node(&mut self, idx: usize) -> Node {
        if self.input_feed(idx, 0).is_some() || self.input_feed(idx, 3).is_some() {
            return Node::Const { value: Value::Null };
        }
        self.auto_number_arithmetic(idx, Vec::new())
    }

    pub(super) fn auto_number_node_at_anchor(
        &mut self,
        idx: usize,
        active_anchor: &[String],
    ) -> NodeId {
        if self.input_feed(idx, 0).is_some() {
            // Keep one placeholder identity for every use of this component.
            // Diagnose it only if it survives final project reachability pruning;
            // eager function materialization also visits unused components.
            return self.fn_node(idx);
        }
        let Some(restart_feed) = self.input_feed(idx, 3) else {
            return self.fn_node(idx);
        };
        let restart_collection = self.source_abs_path(restart_feed).and_then(|source_path| {
            let source = self.sources.get(source_path.source)?;
            let collection = split_at_innermost_repeating(&source.schema, &source_path.path).0;
            (!collection.is_empty()).then(|| {
                self.context_path(&SourcePath {
                    source: source_path.source,
                    path: collection,
                })
            })
        });
        // A distinct related scope evaluates its own item sequence under the
        // same parent context, so its innermost position resets at that boundary.
        if restart_collection.as_ref().is_some_and(|collection| {
            collection != active_anchor
                && collection
                    .iter()
                    .zip(active_anchor)
                    .take_while(|(restart, active)| restart == active)
                    .count()
                    > 0
        }) {
            let node = self.auto_number_arithmetic(idx, Vec::new());
            return self.alloc(node);
        }
        self.warnings.push(
            "auto-number restart-on-change is not isolated by a distinct related scope; imported as Null"
                .to_string(),
        );
        self.const_null()
    }

    fn auto_number_arithmetic(&mut self, idx: usize, collection: Vec<String>) -> Node {
        let start = self
            .input_feed(idx, 1)
            .and_then(|feed| self.value_node(feed))
            .unwrap_or_else(|| {
                self.alloc(Node::Const {
                    value: Value::Int(1),
                })
            });
        let increment = self
            .input_feed(idx, 2)
            .and_then(|feed| self.value_node(feed))
            .unwrap_or_else(|| {
                self.alloc(Node::Const {
                    value: Value::Int(1),
                })
            });
        let position = self.alloc(Node::Position { collection });
        let one = self.alloc(Node::Const {
            value: Value::Int(1),
        });
        let zero_based = self.alloc(Node::Call {
            function: "subtract".to_string(),
            args: vec![position, one],
        });
        let offset = self.alloc(Node::Call {
            function: "multiply".to_string(),
            args: vec![zero_based, increment],
        });
        Node::Call {
            function: "add".to_string(),
            args: vec![start, offset],
        }
    }

    fn dynamic_boolean_property_node(&mut self, idx: usize) -> Option<Node> {
        let feeds = [self.input_feed(idx, 0)?, self.input_feed(idx, 1)?];
        for (equality_feed, value_feed) in [(feeds[0], feeds[1]), (feeds[1], feeds[0])] {
            let Some((value_source, JsonDynamicPort::Value(ScalarType::Bool))) =
                self.json_dynamic_source_port(value_feed)
            else {
                continue;
            };
            let Some((name_source, key, name_port)) =
                self.dynamic_property_name_equality(equality_feed)
            else {
                continue;
            };
            if value_source != name_source {
                continue;
            }
            self.claimed_dynamic_ports.insert(name_port);
            self.claimed_dynamic_ports.insert(value_feed);
            let source = self.sources.get(value_source.source)?;
            let object =
                self.suffix_after_framed(value_source.source, &source.schema, &value_source.path);
            let frame =
                self.frame_for_field(value_source.source, &source.schema, &value_source.path);
            let field = self.alloc(Node::DynamicSourceField { object, frame, key });
            let exists = self.alloc(Node::Call {
                function: "exists".to_string(),
                args: vec![field],
            });
            let false_value = self.alloc(Node::Const {
                value: Value::Bool(false),
            });
            return Some(Node::If {
                condition: exists,
                then: field,
                else_: false_value,
            });
        }
        None
    }

    pub(super) fn dynamic_property_name_equality(
        &mut self,
        feed: u32,
    ) -> Option<(SourcePath, NodeId, u32)> {
        let index = *self.fn_by_output.get(&feed)?;
        let component = self.fn_components.get(index)?;
        if component.kind != 5 || component.name != "equal" {
            return None;
        }
        let feeds = [self.input_feed(index, 0)?, self.input_feed(index, 1)?];
        for (name_feed, key_feed) in [(feeds[0], feeds[1]), (feeds[1], feeds[0])] {
            let Some((source, name_port)) = self.dynamic_property_name_source(name_feed) else {
                continue;
            };
            let key = self.value_node(key_feed)?;
            return Some((source, key, name_port));
        }
        None
    }

    fn dynamic_property_name_source(&self, feed: u32) -> Option<(SourcePath, u32)> {
        if let Some((source, JsonDynamicPort::Name)) = self.json_dynamic_source_port(feed) {
            return Some((source, feed));
        }
        let index = *self.fn_by_output.get(&feed)?;
        let component = self.fn_components.get(index)?;
        if component.kind != 5 || component.name != "string" {
            return None;
        }
        let input = self.input_feed(index, 0)?;
        let (source, JsonDynamicPort::Name) = self.json_dynamic_source_port(input)? else {
            return None;
        };
        Some((source, input))
    }

    pub(super) fn json_dynamic_source_port(
        &self,
        key: u32,
    ) -> Option<(SourcePath, JsonDynamicPort)> {
        self.sources
            .iter()
            .enumerate()
            .find_map(|(source, component)| {
                let path = component.ports.get(&key)?;
                let (owner, port) = split_json_dynamic_port(path)?;
                Some((
                    SourcePath {
                        source,
                        path: owner.to_vec(),
                    },
                    port,
                ))
            })
    }

    fn xbrl_measure_node(&mut self, idx: usize, name: &str) -> Node {
        const CURRENCY_NAMESPACE: &str = "http://www.xbrl.org/2003/iso4217";
        const INSTANCE_NAMESPACE: &str = "http://www.xbrl.org/2003/instance";

        let valid_output = matches!(self.fn_components[idx].output_pins.as_slice(), [Some(_)]);
        let valid_inputs = match name {
            "xbrl-measure-currency" => {
                matches!(self.fn_components[idx].inputs.as_slice(), [Some(_)])
            }
            "xbrl-measure-shares" => self.fn_components[idx].inputs.is_empty(),
            _ => false,
        };
        if !valid_output || !valid_inputs {
            self.warnings.push(format!(
                "XBRL helper `{name}` has malformed pins; imported as Null"
            ));
            return Node::Const { value: Value::Null };
        }
        if name == "xbrl-measure-shares" {
            return Node::Const {
                value: Value::String(format!("{{{INSTANCE_NAMESPACE}}}xbrli:shares")),
            };
        }
        // Ferrule has no QName scalar yet. The established `{uri}prefix:local`
        // string convention retains both QName identity and the lexical prefix
        // until a native XBRL runtime can consume a typed representation.
        let namespace = self.alloc(Node::Const {
            value: Value::String(format!("{{{CURRENCY_NAMESPACE}}}iso4217:")),
        });
        let iso_code = self
            .input_feed(idx, 0)
            .and_then(|feed| self.value_node(feed))
            .unwrap_or_else(|| self.const_null());
        Node::Call {
            function: "concat".to_string(),
            args: vec![namespace, iso_code],
        }
    }

    fn numeric_string_constant(&mut self, feed: u32) -> Option<NodeId> {
        let component = self
            .fn_by_output
            .get(&feed)
            .and_then(|index| self.fn_components.get(*index))?;
        let (text, datatype) = component.constant.as_ref()?;
        if datatype != "string" {
            return None;
        }
        let value = text
            .trim()
            .parse::<i64>()
            .map(Value::Int)
            .or_else(|_| text.trim().parse::<f64>().map(Value::Float))
            .ok()
            .filter(|value| !matches!(value, Value::Float(value) if !value.is_finite()))?;
        Some(self.alloc(Node::Const { value }))
    }
}

fn is_null_propagating_boolean_call(function: &str) -> bool {
    matches!(
        function,
        "equal"
            | "not_equal"
            | "less_than"
            | "greater_than"
            | "less_or_equal"
            | "greater_or_equal"
            | "and"
            | "or"
            | "not"
    )
}

pub(super) fn is_nullable_guarded_node(graph: &mapping::Graph, id: NodeId) -> bool {
    matches!(
        graph.nodes.get(&id),
        Some(Node::If { else_, .. })
            if matches!(graph.nodes.get(else_), Some(Node::Const { value: Value::Null }))
    )
}

/// Peels up to `max_guards` nested `If(exists(arg), inner, Null)` wrappers
/// emitted by [`GraphBuilder::wrap_nullable_guards`], returning the guarded
/// operand node IDs alongside the unwrapped inner node ID.
pub(super) fn unwrap_nullable_guard(
    graph: &mapping::Graph,
    mut node: NodeId,
    max_guards: usize,
) -> (Vec<NodeId>, NodeId) {
    let mut guarded = Vec::new();
    while guarded.len() < max_guards {
        let Some(Node::If {
            condition,
            then,
            else_,
        }) = graph.nodes.get(&node)
        else {
            break;
        };
        if !matches!(
            graph.nodes.get(else_),
            Some(Node::Const { value: Value::Null })
        ) {
            break;
        }
        let Some(Node::Call { function, args }) = graph.nodes.get(condition) else {
            break;
        };
        if function != "exists" || args.len() != 1 {
            break;
        }
        guarded.push(args[0]);
        node = *then;
    }
    (guarded, node)
}
