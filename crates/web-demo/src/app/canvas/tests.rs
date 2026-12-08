use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Endpoint {
    Graph(NodeId),
    Target,
}

fn endpoint(node: &CanvasNode) -> Endpoint {
    match node {
        CanvasNode::Graph(id) => Endpoint::Graph(*id),
        CanvasNode::Target => Endpoint::Target,
    }
}

fn project(definitions: &[(&str, NodeId)]) -> mapping::Project {
    let mut project = super::super::sample::demo_project();
    project.target = ir::SchemaNode::group(
        "Target",
        definitions
            .iter()
            .map(|(name, _)| ir::SchemaNode::scalar(*name, ir::ScalarType::String))
            .collect(),
    );
    project.graph = Graph::default();
    project.graph.nodes.insert(
        0,
        Node::Const {
            value: Value::String("left".into()),
        },
    );
    project.graph.nodes.insert(
        1,
        Node::Const {
            value: Value::String("right".into()),
        },
    );
    project.graph.nodes.insert(
        2,
        Node::Call {
            function: "concat".into(),
            args: vec![0, 1],
        },
    );
    project.graph.nodes.insert(3, Node::Unconnected);
    project.root = Scope {
        bindings: definitions
            .iter()
            .map(|(name, node)| mapping::Binding {
                target_field: (*name).into(),
                node: *node,
            })
            .collect(),
        ..Scope::default()
    };
    project
}

fn check_both_layouts(definitions: &[(&str, NodeId)], target_wires: &[(NodeId, usize)]) {
    for compact in [false, true] {
        let mut project = project(definitions);
        let original = serde_json::to_value(&project).unwrap();
        let mut bindings = Vec::new();
        flat_bindings(&project.root, "", &mut bindings);
        let expected_bindings: Vec<_> = definitions
            .iter()
            .map(|(name, node)| ((*name).to_string(), *node))
            .collect();
        // Keep the complete incomplete Project and inputs in the original test
        // output even when the baseline builder panics before returning a canvas.
        eprintln!(
            "canvas target original: compact={compact}; project={original:#?}; bindings={bindings:?}"
        );
        let snarl = build_snarl(&project, &bindings, compact);
        let mut actual_nodes: Vec<_> = snarl
            .node_ids()
            .map(|(id, node)| {
                let info = snarl.get_node_info(id).unwrap();
                (endpoint(node), info.pos, info.open)
            })
            .collect();
        actual_nodes.sort_by_key(|(node, _, _)| *node);
        let mut actual_wires: Vec<_> = snarl
            .wires()
            .map(|(from, to)| {
                (
                    endpoint(&snarl[from.node]),
                    from.output,
                    endpoint(&snarl[to.node]),
                    to.input,
                )
            })
            .collect();
        actual_wires.sort();
        let mut expected_wires = vec![
            (Endpoint::Graph(0), 0, Endpoint::Graph(2), 0),
            (Endpoint::Graph(1), 0, Endpoint::Graph(2), 1),
        ];
        expected_wires.extend(
            target_wires
                .iter()
                .map(|(from, input)| (Endpoint::Graph(*from), 0, Endpoint::Target, *input)),
        );
        expected_wires.sort();
        let expected_nodes = vec![
            (Endpoint::Graph(0), egui::pos2(20.0, 30.0), true),
            (Endpoint::Graph(1), egui::pos2(20.0, 120.0), true),
            (
                Endpoint::Graph(2),
                if compact {
                    egui::pos2(220.0, 30.0)
                } else {
                    egui::pos2(180.0, 80.0)
                },
                true,
            ),
            (
                Endpoint::Target,
                if compact {
                    egui::pos2(120.0, 390.0)
                } else {
                    egui::pos2(330.0, 60.0)
                },
                true,
            ),
        ];
        let mut run_pending = false;
        let mut project_changed = false;
        let mut edited_constant = None;
        let mut focused_constant = None;
        let mut viewer = DemoViewer::new(
            &mut project.graph,
            &project.target.name,
            &bindings,
            &mut run_pending,
            &mut project_changed,
            &mut edited_constant,
            &mut focused_constant,
        );
        let actual_target_title = viewer.title(&CanvasNode::Target);
        let actual_pin_counts = (
            viewer.inputs(&CanvasNode::Target),
            viewer.outputs(&CanvasNode::Target),
            viewer.inputs(&CanvasNode::Graph(2)),
        );
        let restored = serde_json::to_value(&project).unwrap();
        eprintln!(
            "canvas target returned: nodes={actual_nodes:?}; wires={actual_wires:?}; pins={actual_pin_counts:?}; project={restored:#?}; pending={run_pending}; changed={project_changed}"
        );
        assert_eq!(bindings, expected_bindings);
        // Compare complete endpoint tuples with their multiplicity, not counts.
        assert_eq!(actual_wires, expected_wires);
        // The missing and deliberately unconnected nodes create no placeholders.
        assert_eq!(actual_nodes, expected_nodes);
        assert_eq!(actual_target_title, "Target (target)");
        assert_eq!(actual_pin_counts, (definitions.len(), 0, 2));
        assert_eq!(restored, original);
        assert!(!run_pending && !project_changed);
        assert_eq!(edited_constant, None);
        assert_eq!(focused_constant, None);
    }
}

#[test]
fn valid_browser_target_bindings_preserve_every_wire_and_input_index() {
    check_both_layouts(
        &[("left", 0), ("right", 1), ("joined", 2), ("again", 0)],
        &[(0, 0), (1, 1), (2, 2), (0, 3)],
    );
}

#[test]
fn missing_browser_target_bindings_remain_disconnected() {
    check_both_layouts(&[("missing", 999), ("unconnected", 3)], &[]);
}

#[test]
fn mixed_browser_target_bindings_keep_gaps_and_duplicate_source_wires() {
    check_both_layouts(
        &[
            ("missing", 999),
            ("left", 0),
            ("unconnected", 3),
            ("joined", 2),
            ("also_missing", 1000),
            ("right", 1),
            ("again", 0),
        ],
        &[(0, 1), (2, 3), (1, 5), (0, 6)],
    );
}

#[test]
fn empty_browser_target_bindings_keep_the_graph_and_zero_target_inputs() {
    check_both_layouts(&[], &[]);
}

#[test]
fn recent_owned_sequence_and_match_pattern_nodes_render_and_label_pins_cleanly() {
    let mut project = super::super::sample::demo_project();
    let owned_collection = mapping::OwnedSourceRef {
        owner: mapping::SourceOwner::Primary,
        path: vec!["Order".into()],
    };
    project.graph = Graph::default();
    project.graph.nodes.insert(
        0,
        Node::Const {
            value: Value::String("A-1".into()),
        },
    );
    project.graph.nodes.insert(
        1,
        Node::Const {
            value: Value::String(r"[A-Z]-\d".into()),
        },
    );
    project.graph.nodes.insert(
        2,
        Node::Call {
            function: "match_pattern".into(),
            args: vec![0, 1],
        },
    );
    project.graph.nodes.insert(
        3,
        Node::OwnedLookup(mapping::OwnedLookup {
            collection: owned_collection.clone(),
            key: vec!["Id".into()],
            matches: 0,
            value: vec!["Id".into()],
        }),
    );
    project.graph.nodes.insert(
        4,
        Node::CollectionFind {
            collection: vec!["Order".into()],
            predicate: 2,
            value: 0,
        },
    );
    project.graph.nodes.insert(
        5,
        Node::OwnedCollectionFind(mapping::OwnedCollectionFind {
            collection: owned_collection.clone(),
            predicate: 2,
            value: 0,
        }),
    );
    project.graph.nodes.insert(
        6,
        Node::SequenceAggregate {
            function: mapping::AggregateOp::Join,
            sequence: mapping::SequenceExpr::Tokenize {
                input: 0,
                delimiter: 1,
                item: 90,
            },
            predicate: Some(2),
            expression: Some(0),
            arg: Some(1),
        },
    );
    project.graph.nodes.insert(
        7,
        Node::OwnedAggregate(mapping::OwnedAggregate {
            function: mapping::AggregateOp::Join,
            collection: owned_collection.clone(),
            value: mapping::OwnedAggregateValue::Path(vec!["Id".into()]),
            arg: Some(1),
        }),
    );
    project.graph.nodes.insert(
        8,
        Node::OwnedAggregate(mapping::OwnedAggregate {
            function: mapping::AggregateOp::Join,
            collection: owned_collection,
            value: mapping::OwnedAggregateValue::Expression(0),
            arg: Some(1),
        }),
    );

    let bindings = vec![
        ("matched".into(), 2),
        ("lookup".into(), 3),
        ("found".into(), 4),
        ("owned_found".into(), 5),
        ("seq_join".into(), 6),
        ("owned_path_join".into(), 7),
        ("owned_expr_join".into(), 8),
    ];
    let snarl = build_snarl(&project, &bindings, false);
    assert_eq!(snarl.node_ids().count(), project.graph.nodes.len() + 1);

    assert_eq!(node_title(&project.graph.nodes[&2]), "match_pattern");
    assert_eq!(
        node_title(&project.graph.nodes[&3]),
        "owned lookup Primary [\"Order\"]; read-only"
    );
    assert_eq!(node_title(&project.graph.nodes[&4]), "find · Order");
    assert_eq!(
        node_title(&project.graph.nodes[&5]),
        "owned find Primary [\"Order\"]; read-only"
    );
    assert_eq!(node_title(&project.graph.nodes[&6]), "join · tokenize");

    assert_eq!(input_pin_label(&project.graph.nodes[&2], 0), "arg 0");
    assert_eq!(input_pin_label(&project.graph.nodes[&2], 1), "arg 1");
    assert_eq!(input_pin_label(&project.graph.nodes[&3], 0), "matches");
    assert_eq!(input_pin_label(&project.graph.nodes[&4], 0), "predicate");
    assert_eq!(input_pin_label(&project.graph.nodes[&4], 1), "value");
    assert_eq!(input_pin_label(&project.graph.nodes[&5], 0), "predicate");
    assert_eq!(input_pin_label(&project.graph.nodes[&5], 1), "value");
    assert_eq!(input_pin_label(&project.graph.nodes[&6], 0), "input");
    assert_eq!(input_pin_label(&project.graph.nodes[&6], 1), "delimiter");
    assert_eq!(input_pin_label(&project.graph.nodes[&6], 2), "predicate");
    assert_eq!(input_pin_label(&project.graph.nodes[&6], 3), "expr");
    assert_eq!(input_pin_label(&project.graph.nodes[&6], 4), "arg");
    assert_eq!(input_pin_label(&project.graph.nodes[&7], 0), "arg");
    assert_eq!(input_pin_label(&project.graph.nodes[&8], 0), "expr");
    assert_eq!(input_pin_label(&project.graph.nodes[&8], 1), "arg");
}
