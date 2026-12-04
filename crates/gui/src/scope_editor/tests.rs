use super::*;
use ir::{ScalarType, ScalarTypeSet, Value};

fn scope_management_target() -> SchemaNode {
    SchemaNode::group(
        "root",
        vec![
            SchemaNode::scalar("Id", ir::ScalarType::Int),
            SchemaNode::group(
                "Orders",
                vec![
                    SchemaNode::scalar("Number", ir::ScalarType::String),
                    SchemaNode::group(
                        "Lines",
                        vec![SchemaNode::scalar("Sku", ir::ScalarType::String)],
                    )
                    .repeating(),
                ],
            ),
            SchemaNode::group(
                "Customer",
                vec![SchemaNode::scalar("Name", ir::ScalarType::String)],
            ),
        ],
    )
}

#[test]
fn document_collector_cannot_be_expanded_into_ordinary_fields() {
    let target = scope_management_target();
    let mut root = Scope {
        construction: ScopeConstruction::CollectDocuments,
        ..Scope::default()
    };
    let before = root.clone();
    assert!(available_static_child_scopes(&root, &target, &[]).is_err());
    assert!(create_static_child_scope(&mut root, &target, &[], "Orders").is_err());
    assert!(expand_static_target_subtree(&mut root, &target, &[]).is_err());
    root.children.push(Scope::default());
    assert!(has_document_collector(&root, &[0]));
    assert_eq!(
        remove_child_scope(&mut root, &[0]),
        Err(ScopeTreeError::DocumentCollectionContent)
    );
    assert!(check_static_binding(&root, &["Orders".into()], "Number").is_err());
    root.children.clear();
    assert_eq!(root, before);
}

#[test]
fn static_child_candidates_are_unrepresented_target_groups() {
    let root = Scope {
        children: vec![Scope {
            target_field: "Orders".into(),
            ..Scope::default()
        }],
        ..Scope::default()
    };
    let target = scope_management_target();

    assert_eq!(
        available_static_child_scopes(&root, &target, &[]),
        Ok(vec![StaticChildScopeCandidate {
            target_field: "Customer".into(),
            repeating: false,
        }])
    );
    assert_eq!(
        available_static_child_scopes(&root, &target, &[0]),
        Ok(vec![StaticChildScopeCandidate {
            target_field: "Lines".into(),
            repeating: true,
        }])
    );
    assert_eq!(
        available_static_child_scopes(&root, &target, &[7]),
        Err(ScopeTreeError::InvalidScopePath(vec![7]))
    );

    let missing_target = Scope {
        children: vec![Scope {
            target_field: "Missing".into(),
            ..Scope::default()
        }],
        ..Scope::default()
    };
    assert_eq!(
        available_static_child_scopes(&missing_target, &target, &[0]),
        Err(ScopeTreeError::TargetScopeMissing(vec!["Missing".into()]))
    );
    let scalar_target = Scope {
        children: vec![Scope {
            target_field: "Id".into(),
            ..Scope::default()
        }],
        ..Scope::default()
    };
    assert_eq!(
        available_static_child_scopes(&scalar_target, &target, &[0]),
        Err(ScopeTreeError::TargetScopeNotGroup(vec!["Id".into()]))
    );
}

#[test]
fn union_leaves_are_available_as_binding_targets() {
    let Some(types) = ScalarTypeSet::new([ScalarType::String, ScalarType::Bool]) else {
        panic!("test union is valid");
    };
    let target = SchemaNode::group(
        "root",
        vec![
            SchemaNode::scalar("single", ScalarType::String),
            SchemaNode::scalar_union("union", types),
            SchemaNode::group("nested", Vec::new()),
        ],
    );

    assert_eq!(
        binding_target_fields(&target, &[]),
        ["single".to_string(), "union".to_string()]
    );
}

#[test]
fn creating_static_children_validates_schema_and_duplicates() {
    let mut root = Scope {
        children: vec![Scope {
            target_field: "Orders".into(),
            ..Scope::default()
        }],
        ..Scope::default()
    };
    let target = scope_management_target();

    assert_eq!(
        create_static_child_scope(&mut root, &target, &[0], "Lines"),
        Ok(vec![0, 0])
    );
    let created = &root.children[0].children[0];
    assert_eq!(created.target_field, "Lines");
    assert!(!created.iterates());
    assert!(created.bindings.is_empty());
    assert_eq!(
        create_static_child_scope(&mut root, &target, &[0], "Lines"),
        Err(ScopeTreeError::TargetChildAlreadyRepresented {
            parent: vec!["Orders".into()],
            target_field: "Lines".into(),
        })
    );
    assert_eq!(root.children[0].children.len(), 1);
    assert_eq!(
        create_static_child_scope(&mut root, &target, &[], "Id"),
        Err(ScopeTreeError::TargetChildNotGroup {
            parent: Vec::new(),
            target_field: "Id".into(),
        })
    );
    assert_eq!(
        create_static_child_scope(&mut root, &target, &[], "Missing"),
        Err(ScopeTreeError::TargetChildMissing {
            parent: Vec::new(),
            target_field: "Missing".into(),
        })
    );
    assert_eq!(
        create_static_child_scope(&mut root, &target, &[9], "Lines"),
        Err(ScopeTreeError::InvalidScopePath(vec![9]))
    );
}

#[test]
fn target_subtree_expansion_preserves_configured_scopes_and_is_idempotent() {
    let configured_order = Scope {
        target_field: "Orders".into(),
        iteration: ScopeIteration::Source(vec!["SourceOrders".into()]),
        bindings: vec![Binding {
            target_field: "Number".into(),
            node: 7,
        }],
        ..Scope::default()
    };
    let mut root = Scope {
        children: vec![configured_order.clone()],
        ..Scope::default()
    };
    let target = scope_management_target();

    assert_eq!(
        expand_static_target_subtree(&mut root, &target, &[]),
        Ok(ScopeExpansion {
            created: 2,
            repeating_unconfigured: 1,
            skipped_incompatible: 0,
        })
    );
    assert_eq!(root.children[0].source(), configured_order.source());
    assert_eq!(root.children[0].bindings.len(), 1);
    assert_eq!(root.children[0].bindings[0].target_field, "Number");
    assert_eq!(root.children[0].bindings[0].node, 7);
    assert_eq!(root.children[0].children[0].target_field, "Lines");
    assert!(!root.children[0].children[0].iterates());
    assert_eq!(root.children[1].target_field, "Customer");
    let snapshot = root.clone();
    assert_eq!(
        expand_static_target_subtree(&mut root, &target, &[]),
        Ok(ScopeExpansion::default())
    );
    assert_eq!(
        serde_json::to_value(&root).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
}

#[test]
fn target_subtree_expansion_skips_incompatible_branches() {
    let target = SchemaNode::group(
        "root",
        vec![
            SchemaNode::group("Locked", vec![SchemaNode::group("Nested", vec![])]),
            SchemaNode::group("Sequence", vec![SchemaNode::group("Nested", vec![])]),
            SchemaNode::group("Open", vec![SchemaNode::group("Nested", vec![])]),
        ],
    );
    let locked = Scope {
        target_field: "Locked".into(),
        construction: ScopeConstruction::CopyCurrentSource,
        ..Scope::default()
    };
    let sequence = Scope {
        target_field: "Sequence".into(),
        iteration: ScopeIteration::Concatenate(mapping::ScopeSequence::new(
            Scope::default(),
            Vec::new(),
        )),
        ..Scope::default()
    };
    let mut root = Scope {
        children: vec![locked.clone(), sequence.clone()],
        ..Scope::default()
    };

    assert_eq!(
        expand_static_target_subtree(&mut root, &target, &[]),
        Ok(ScopeExpansion {
            created: 2,
            repeating_unconfigured: 0,
            skipped_incompatible: 2,
        })
    );
    assert_eq!(
        serde_json::to_value(&root.children[0]).unwrap(),
        serde_json::to_value(&locked).unwrap()
    );
    assert_eq!(
        serde_json::to_value(&root.children[1]).unwrap(),
        serde_json::to_value(&sequence).unwrap()
    );
    assert_eq!(root.children[2].target_field, "Open");
    assert_eq!(root.children[2].children[0].target_field, "Nested");
    let snapshot = root.clone();
    assert_eq!(
        expand_static_target_subtree(&mut root, &target, &[0]),
        Err(ScopeTreeError::CannotExpandScope(vec!["Locked".into()]))
    );
    assert_eq!(
        serde_json::to_value(&root).unwrap(),
        serde_json::to_value(&snapshot).unwrap()
    );
}

#[test]
fn target_subtree_expansion_limit_is_atomic() {
    let target = SchemaNode::group(
        "root",
        (0..=MAX_SUBTREE_EXPANSION_GROUPS)
            .map(|index| SchemaNode::group(format!("Group{index}"), vec![]))
            .collect(),
    );
    let mut root = Scope::default();
    assert_eq!(
        expand_static_target_subtree(&mut root, &target, &[]),
        Err(ScopeTreeError::ExpansionLimitExceeded(
            MAX_SUBTREE_EXPANSION_GROUPS
        ))
    );
    assert!(root.children.is_empty());
}

#[test]
fn removing_a_child_returns_its_parent_and_protects_root() {
    let mut root = Scope {
        children: vec![
            Scope {
                target_field: "Orders".into(),
                children: vec![
                    Scope {
                        target_field: "Lines".into(),
                        ..Scope::default()
                    },
                    Scope {
                        target_field: "Summary".into(),
                        ..Scope::default()
                    },
                ],
                ..Scope::default()
            },
            Scope {
                target_field: "Customer".into(),
                ..Scope::default()
            },
        ],
        ..Scope::default()
    };

    assert_eq!(
        remove_child_scope(&mut root, &[]),
        Err(ScopeTreeError::CannotRemoveRoot)
    );
    assert_eq!(root.children.len(), 2);
    assert_eq!(remove_child_scope(&mut root, &[0, 0]), Ok(vec![0]));
    assert_eq!(root.children[0].children.len(), 1);
    assert_eq!(root.children[0].children[0].target_field, "Summary");
    assert_eq!(
        remove_child_scope(&mut root, &[3]),
        Err(ScopeTreeError::InvalidScopePath(vec![3]))
    );
    assert_eq!(root.children.len(), 2);
}

#[test]
fn scope_references_default_to_an_existing_node_only() {
    let mut graph = Graph::default();
    assert_eq!(first_node_id(&graph), None);
    graph
        .nodes
        .insert(7, mapping::Node::Const { value: Value::Null });
    assert_eq!(first_node_id(&graph), Some(7));
}

#[test]
fn grouping_mode_switches_clear_every_other_grouping_expression() {
    let mut scope = Scope::default();

    for mode in [
        GroupingMode::ByKey,
        GroupingMode::AdjacentBy,
        GroupingMode::StartingWith,
        GroupingMode::EndingWith,
        GroupingMode::IntoBlocks,
        GroupingMode::None,
    ] {
        set_grouping_mode(&mut scope, mode, Some(7));

        assert_eq!(grouping_mode(&scope), mode);
        let selected = [
            scope.group_by,
            scope.group_adjacent_by,
            scope.group_starting_with,
            scope.group_ending_with,
            scope.group_into_blocks,
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        if mode == GroupingMode::None {
            assert!(selected.is_empty());
        } else {
            assert_eq!(selected, [7]);
        }
    }
}

#[test]
fn selected_scope_chain_drives_schema_backed_binding_choices() {
    let root = Scope {
        children: vec![Scope {
            target_field: "Orders".into(),
            children: vec![Scope {
                target_field: "Order".into(),
                ..Scope::default()
            }],
            ..Scope::default()
        }],
        ..Scope::default()
    };
    let target = SchemaNode::group(
        "root",
        vec![SchemaNode::group(
            "Orders",
            vec![SchemaNode::group(
                "Order",
                vec![
                    SchemaNode::scalar("Id", ir::ScalarType::Int),
                    SchemaNode::group(
                        "Details",
                        vec![SchemaNode::scalar("Name", ir::ScalarType::String)],
                    ),
                ],
            )],
        )],
    );

    let chain = scope_target_chain(&root, &[0, 0]);
    assert_eq!(chain, ["Orders", "Order"]);
    assert_eq!(binding_target_fields(&target, &chain), ["Id"]);
    assert!(binding_target_fields(&target, &["Missing".into()]).is_empty());
}

#[test]
fn generated_sequences_are_named_and_count_as_iteration() {
    let mut scope = Scope {
        iteration: ScopeIteration::Sequence(mapping::SequenceExpr::Tokenize {
            input: 1,
            delimiter: 2,
            item: 3,
        }),
        ..Default::default()
    };
    assert!(scope_iterates(&scope));
    assert_eq!(
        generated_sequence_label(scope.sequence().expect("sequence exists")),
        "Split text"
    );

    scope.set_sequence(Some(mapping::SequenceExpr::TokenizeByLength {
        input: 1,
        length: 2,
        item: 3,
    }));
    assert_eq!(
        generated_sequence_label(scope.sequence().expect("sequence exists")),
        "Fixed-length text"
    );

    scope.set_sequence(Some(mapping::SequenceExpr::Generate {
        from: Some(1),
        to: 2,
        item: 3,
    }));
    assert_eq!(
        generated_sequence_label(scope.sequence().expect("sequence exists")),
        "Integer range"
    );

    scope.set_sequence(None);
    assert!(!scope_iterates(&scope));
    scope.set_source(Some(Vec::new()));
    assert!(scope_iterates(&scope));
}

#[test]
fn joins_are_named_and_count_as_iteration() {
    let orders = mapping::JoinSource::new(vec!["orders".into()]);
    let products = mapping::JoinSource::new(vec!["products".into()]);
    let condition = mapping::JoinConditions::new(mapping::JoinKey::new(
        vec!["orders".into()],
        vec!["sku".into()],
        vec!["sku".into()],
    ));
    let plan = mapping::JoinPlan::new(orders, products, condition).unwrap();
    let scope = Scope {
        iteration: ScopeIteration::InnerJoin {
            id: mapping::JoinId::new(12),
            plan,
        },
        ..Scope::default()
    };

    assert!(scope_iterates(&scope));
    let Some((id, plan)) = scope.join() else {
        panic!("expected join iteration");
    };
    assert_eq!(
        join_summary(id, plan),
        "inner join #12 (2 sources, 1 conditions)"
    );
    let (source, conditions) = plan.stages().next().expect("join has one stage");
    assert_eq!(
        join_condition_label(source, conditions.iter().next().expect("stage has a key")),
        "orders/sku = products/sku"
    );
}

#[test]
fn owned_joins_render_read_only_and_stay_unchanged() {
    use crate::test_ui::ContextExt as _;

    let rows = |owner| mapping::OwnedSourceRef {
        owner,
        path: vec!["Rows".into()],
    };
    let named = || mapping::SourceOwner::Named {
        name: "lookup".into(),
    };
    let plan = mapping::OwnedJoinPlan::new(
        mapping::OwnedJoinSource::new(rows(mapping::SourceOwner::Primary)),
        mapping::OwnedJoinSource::new(rows(named())),
        mapping::OwnedJoinConditions::new(mapping::OwnedJoinKey::new(
            rows(mapping::SourceOwner::Primary),
            vec!["id".into()],
            vec!["id".into()],
        )),
    )
    .unwrap();
    let original = Scope {
        target_field: "Row".into(),
        iteration: ScopeIteration::OwnedInnerJoin {
            id: mapping::JoinId::new(9),
            plan,
        },
        ..Scope::default()
    };
    let mut scope = original.clone();
    let schema = ir::SchemaNode::group("Input", vec![]);
    let catalog = SourcePathCatalog::new(&schema, &[]);
    let context = egui::Context::default();
    let mut action = None;
    let _ = context.run_test_ui(Default::default(), |ui| {
        action = show_scope_editor(
            ui,
            &mut scope,
            &Graph::default(),
            &catalog,
            &[],
            ScopeEditorOwner {
                lookup_context: true,
                nested: true,
                primary_root_bindings: false,
                target_xml_types: &[],
                target_xml_default: None,
                target_type_editable: false,
            },
            ScopeOutputProfile::XmlElements,
        );
    });
    assert!(action.is_none());
    assert_eq!(
        serde_json::to_value(&scope).unwrap(),
        serde_json::to_value(&original).unwrap()
    );
    assert!(scope_iterates(&scope));
}

#[test]
fn owned_dynamic_loading_scopes_render_read_only_and_stay_unchanged() {
    use crate::test_ui::ContextExt as _;

    let docs = mapping::SourceOwner::Named {
        name: "Docs".into(),
    };
    let original = Scope {
        target_field: "Docs".into(),
        iteration: ScopeIteration::OwnedSource {
            source: mapping::OwnedSourceRef {
                owner: docs,
                path: Vec::new(),
            },
            output_path: None,
        },
        bindings: vec![mapping::Binding {
            target_field: "Title".into(),
            node: 2,
        }],
        ..Scope::default()
    };
    assert!(source_iteration::owned_editable(&original));
    let schema = ir::SchemaNode::group(
        "Input",
        vec![
            ir::SchemaNode::group(
                "Files",
                vec![ir::SchemaNode::scalar("Path", ir::ScalarType::String)],
            )
            .repeating(),
        ],
    );
    let sources = [mapping::NamedSource {
        name: "Docs".into(),
        path: String::new(),
        schema: ir::SchemaNode::group(
            "Doc",
            vec![ir::SchemaNode::scalar("Title", ir::ScalarType::String)],
        ),
        options: Default::default(),
        dynamic_path: Some(mapping::DynamicSourcePath::owned(
            1,
            mapping::OwnedSourceRef {
                owner: mapping::SourceOwner::Primary,
                path: vec!["Files".into()],
            },
        )),
    }];
    let catalog = SourcePathCatalog::new(&schema, &sources);
    let mut scope = original.clone();
    let context = egui::Context::default();
    let mut action = None;
    let _ = context.run_test_ui(Default::default(), |ui| {
        action = show_scope_editor(
            ui,
            &mut scope,
            &Graph::default(),
            &catalog,
            &[],
            ScopeEditorOwner {
                lookup_context: true,
                nested: true,
                primary_root_bindings: false,
                target_xml_types: &[],
                target_xml_default: None,
                target_type_editable: false,
            },
            ScopeOutputProfile::XmlElements,
        );
    });
    assert!(action.is_none());
    assert_eq!(
        serde_json::to_value(&scope).unwrap(),
        serde_json::to_value(&original).unwrap()
    );
}

#[test]
fn optional_presence_has_no_item_controls_and_stays_unchanged() {
    use crate::test_ui::ContextExt as _;

    let original = Scope {
        target_field: "Record".into(),
        iteration: ScopeIteration::OptionalPresence { condition: 4 },
        bindings: vec![mapping::Binding {
            target_field: "Type".into(),
            node: 2,
        }],
        ..Scope::default()
    };
    let mut scope = original.clone();
    let schema = ir::SchemaNode::group("Input", vec![]);
    let catalog = SourcePathCatalog::new(&schema, &[]);
    let context = egui::Context::default();
    let mut action = None;
    let _ = context.run_test_ui(Default::default(), |ui| {
        action = show_scope_editor(
            ui,
            &mut scope,
            &Graph::default(),
            &catalog,
            &[],
            ScopeEditorOwner {
                lookup_context: true,
                nested: true,
                primary_root_bindings: false,
                target_xml_types: &[],
                target_xml_default: None,
                target_type_editable: true,
            },
            ScopeOutputProfile::XmlElements,
        );
    });
    assert!(action.is_none());
    assert_eq!(
        serde_json::to_value(&scope).unwrap(),
        serde_json::to_value(&original).unwrap()
    );
}
