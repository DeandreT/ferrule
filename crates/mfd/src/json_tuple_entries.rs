//! Physical JSON tuple profile: a required flat object of scalar tuple
//! properties, complete fixed prefixes and an optional typed repeated tail.
use ir::{ScalarType, SchemaKind, SchemaNode};
use mapping::{FormatOptions, Node, Project, Scope, ScopeConstruction, ScopeIteration};
use std::collections::BTreeSet;

pub(crate) fn tuple_boundary(project: &Project) -> Option<&SchemaNode> {
    [&project.source, &project.target]
        .into_iter()
        .chain(project.extra_sources.iter().map(|source| &source.schema))
        .chain(project.extra_targets.iter().map(|target| &target.schema))
        .find(|schema| schema.contains_json_tuple())
}

pub(crate) fn role_name(index: usize, member: &SchemaNode) -> String {
    if member.repeating {
        "rest".to_owned()
    } else {
        index.to_string()
    }
}

pub(crate) fn leaf_name(node: &SchemaNode) -> Option<&'static str> {
    let SchemaKind::Scalar { ty } = node.kind else {
        return None;
    };
    let mut plain = SchemaNode::scalar(&node.name, ty);
    plain.repeating = node.repeating;
    if plain != *node {
        return None;
    }
    match ty {
        ScalarType::String => Some("string"),
        ScalarType::Int => Some("number"),
        _ => None,
    }
}

pub(crate) fn supports_document(schema: &SchemaNode) -> bool {
    let SchemaKind::Group { children, .. } = &schema.kind else {
        return false;
    };
    !schema.repeating
        && !schema.container_nullable
        && schema.json_tuple.is_none()
        && schema.dynamic_fields().is_none()
        && schema.alternatives().is_empty()
        && !children.is_empty()
        && children.len() == schema.required_fields().len()
        && children.iter().all(|node| {
            schema.required_fields().contains(&node.name)
                && !node.repeating
                && !node.container_nullable
                && node.json_tuple_frame().is_some_and(|frame| {
                    frame
                        .layout
                        .length
                        .is_some_and(|n| n.minimum() == frame.members.len() as u64)
                        && frame
                            .members
                            .iter()
                            .chain(frame.rest)
                            .all(|member| leaf_name(member).is_some())
                })
        })
}

/// Reject frame/array ports, shape changes, arbitrary expressions and
/// controls. In particular a repeated tail is a scalar identity *iteration*,
/// never a singleton binding to a collection.
pub(crate) fn supports_projection(project: &Project) -> bool {
    let ordinary = FormatOptions {
        json_document: true,
        ..FormatOptions::default()
    };
    if !supports_document(&project.source)
        || !supports_document(&project.target)
        || ![
            project.source_path.as_deref(),
            project.target_path.as_deref(),
        ]
        .into_iter()
        .all(|path| {
            path.is_some_and(|path| {
                std::path::Path::new(path)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            })
        })
        || project.source_options != ordinary
        || project.target_options != ordinary
        || !project.extra_sources.is_empty()
        || !project.extra_targets.is_empty()
        || !project.user_functions.is_empty()
        || !project.failure_rules.is_empty()
        || project.root
            != (Scope {
                children: project.root.children.clone(),
                ..Scope::default()
            })
    {
        return false;
    }
    let mut properties = BTreeSet::new();
    let mut used = BTreeSet::new();
    for scope in &project.root.children {
        let Some(target) = project.target.child(&scope.target_field) else {
            return false;
        };
        let Some(source) = project.source.child(&scope.target_field) else {
            return false;
        };
        let Some(frame) = target.json_tuple_frame() else {
            return false;
        };
        if source != target
            || !properties.insert(&scope.target_field)
            || scope
                != &(Scope {
                    target_field: scope.target_field.clone(),
                    bindings: scope.bindings.clone(),
                    children: scope.children.clone(),
                    ..Scope::default()
                })
            || scope.bindings.len() != frame.members.len()
        {
            return false;
        }
        let mut targets = BTreeSet::new();
        let mut inputs = BTreeSet::new();
        for binding in &scope.bindings {
            let Some(Node::SourceField { path, frame: owner }) =
                project.graph.nodes.get(&binding.node)
            else {
                return false;
            };
            let [prop, member] = path.as_slice() else {
                return false;
            };
            if owner.as_ref().is_some_and(|o| !o.is_empty())
                || prop != &scope.target_field
                || !inputs.insert(member)
                || !targets.insert(&binding.target_field)
                || !source
                    .child(member)
                    .zip(target.child(&binding.target_field))
                    .is_some_and(|(from, to)| {
                        !from.repeating && !to.repeating && from.kind == to.kind
                    })
            {
                return false;
            }
            used.insert(binding.node);
        }
        match (frame.rest, scope.children.as_slice()) {
            (None, []) => (),
            (Some(rest), [child]) => {
                let ScopeConstruction::Scalar { value } = child.construction else {
                    return false;
                };
                let absolute = vec![scope.target_field.clone(), rest.name.clone()];
                if child
                    != &(Scope {
                        target_field: rest.name.clone(),
                        iteration: ScopeIteration::Source(absolute.clone()),
                        construction: ScopeConstruction::Scalar { value },
                        ..Scope::default()
                    })
                    || !matches!(
                        project.graph.nodes.get(&value),
                        Some(Node::SourceField { path, frame: Some(owner) })
                            if path.is_empty() && owner == &absolute
                    )
                {
                    return false;
                }
                used.insert(value);
            }
            _ => return false,
        }
    }
    properties.len() == project.source.required_fields().len()
        && properties.len() == project.target.required_fields().len()
        && used.len() == project.graph.nodes.len()
}
