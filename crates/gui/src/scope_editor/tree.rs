//! Scope tree navigation, static child scope mutations, and tree UI.

use egui::Ui;
use ir::{SchemaKind, SchemaNode};
use mapping::{Scope, ScopeConstruction};

use super::copy_controls;

/// Path of child-indices from the project root to the scope being edited.
pub type ScopePath = Vec<usize>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticChildScopeCandidate {
    pub target_field: String,
    pub repeating: bool,
}

/// A bulk expansion changes only ordinary static child scopes. Repeating
/// targets still need their source iteration configured by the author.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScopeExpansion {
    pub created: usize,
    pub repeating_unconfigured: usize,
    pub skipped_incompatible: usize,
}

pub(super) const MAX_SUBTREE_EXPANSION_GROUPS: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScopeTreeError {
    InvalidScopePath(ScopePath),
    TargetScopeMissing(Vec<String>),
    TargetScopeNotGroup(Vec<String>),
    TargetChildMissing {
        parent: Vec<String>,
        target_field: String,
    },
    TargetChildNotGroup {
        parent: Vec<String>,
        target_field: String,
    },
    TargetChildAlreadyRepresented {
        parent: Vec<String>,
        target_field: String,
    },
    CannotExpandScope(Vec<String>),
    WholeGroupCopyContent(Vec<String>),
    ExpansionLimitExceeded(usize),
    CannotRemoveRoot,
    DocumentCollectionContent,
}

impl std::fmt::Display for ScopeTreeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn path_label(path: &[String]) -> String {
            if path.is_empty() {
                "root".to_string()
            } else {
                path.join("/")
            }
        }

        match self {
            Self::InvalidScopePath(path) => write!(formatter, "invalid scope path {path:?}"),
            Self::TargetScopeMissing(path) => write!(
                formatter,
                "target scope {} does not exist in the target schema",
                path_label(path)
            ),
            Self::TargetScopeNotGroup(path) => write!(
                formatter,
                "target scope {} is not a group",
                path_label(path)
            ),
            Self::TargetChildMissing {
                parent,
                target_field,
            } => write!(
                formatter,
                "target group {} has no child named {target_field}",
                path_label(parent)
            ),
            Self::TargetChildNotGroup {
                parent,
                target_field,
            } => write!(
                formatter,
                "target child {}/{} is not a group",
                path_label(parent),
                target_field
            ),
            Self::TargetChildAlreadyRepresented {
                parent,
                target_field,
            } => write!(
                formatter,
                "target child {}/{} already has a scope",
                path_label(parent),
                target_field
            ),
            Self::CannotExpandScope(path) => write!(
                formatter,
                "target scope {} uses a construction or iteration mode that cannot contain an expanded subtree",
                path_label(path)
            ),
            Self::WholeGroupCopyContent(path) => write!(
                formatter,
                "target scope {} belongs to a whole source group copy; individual child scopes cannot be added",
                path_label(path)
            ),
            Self::ExpansionLimitExceeded(limit) => write!(
                formatter,
                "target subtree exceeds the {limit}-group expansion limit; select a smaller subtree"
            ),
            Self::CannotRemoveRoot => formatter.write_str("the root scope cannot be removed"),
            Self::DocumentCollectionContent => {
                formatter.write_str("document collection scopes are read-only")
            }
        }
    }
}

impl std::error::Error for ScopeTreeError {}

pub fn scope_at_mut<'a>(root: &'a mut Scope, path: &[usize]) -> &'a mut Scope {
    let mut scope = root;
    for &i in path {
        scope = &mut scope.children[i];
    }
    scope
}

pub(super) fn scope_at<'a>(root: &'a Scope, path: &[usize]) -> Option<&'a Scope> {
    let mut scope = root;
    for &index in path {
        scope = scope.children.get(index)?;
    }
    Some(scope)
}

pub(crate) fn has_document_collector(root: &Scope, path: &[usize]) -> bool {
    let mut scope = root;
    for index in path.iter().copied().map(Some).chain(std::iter::once(None)) {
        if matches!(scope.construction, ScopeConstruction::CollectDocuments) {
            return true;
        }
        let Some(child) = index.and_then(|i| scope.children.get(i)) else {
            break;
        };
        scope = child;
    }
    false
}

fn scope_at_checked_mut<'a>(root: &'a mut Scope, path: &[usize]) -> Option<&'a mut Scope> {
    let Some((index, rest)) = path.split_first() else {
        return Some(root);
    };
    scope_at_checked_mut(root.children.get_mut(*index)?, rest)
}

pub(super) fn target_scope_for_path<'a>(
    root: &Scope,
    target: &'a SchemaNode,
    path: &[usize],
) -> Result<(&'a SchemaNode, Vec<String>), ScopeTreeError> {
    let mut scope = root;
    let mut target_scope = target;
    let mut target_chain = Vec::new();
    for &index in path {
        let child = scope
            .children
            .get(index)
            .ok_or_else(|| ScopeTreeError::InvalidScopePath(path.to_vec()))?;
        target_chain.push(child.target_field.clone());
        target_scope = target_scope
            .child(&child.target_field)
            .ok_or_else(|| ScopeTreeError::TargetScopeMissing(target_chain.clone()))?;
        if !matches!(target_scope.kind, SchemaKind::Group { .. }) {
            return Err(ScopeTreeError::TargetScopeNotGroup(target_chain));
        }
        scope = child;
    }
    if !matches!(target_scope.kind, SchemaKind::Group { .. }) {
        return Err(ScopeTreeError::TargetScopeNotGroup(target_chain));
    }
    Ok((target_scope, target_chain))
}

pub fn available_static_child_scopes(
    root: &Scope,
    target: &SchemaNode,
    parent_path: &[usize],
) -> Result<Vec<StaticChildScopeCandidate>, ScopeTreeError> {
    if has_document_collector(root, parent_path) {
        return Err(ScopeTreeError::DocumentCollectionContent);
    }
    let parent = scope_at(root, parent_path)
        .ok_or_else(|| ScopeTreeError::InvalidScopePath(parent_path.to_vec()))?;
    let (target_parent, target_chain) = target_scope_for_path(root, target, parent_path)?;
    if copy_controls::copied_ancestor_at_path(root, parent_path).is_some() {
        return Err(ScopeTreeError::WholeGroupCopyContent(target_chain));
    }
    let SchemaKind::Group { children, .. } = &target_parent.kind else {
        return Ok(Vec::new());
    };
    Ok(children
        .iter()
        .filter(|child| matches!(child.kind, SchemaKind::Group { .. }))
        .filter(|child| {
            !parent
                .children
                .iter()
                .any(|scope| scope.target_field == child.name)
        })
        .map(|child| StaticChildScopeCandidate {
            target_field: child.name.clone(),
            repeating: child.repeating,
        })
        .collect())
}

pub fn create_static_child_scope(
    root: &mut Scope,
    target: &SchemaNode,
    parent_path: &[usize],
    target_field: &str,
) -> Result<ScopePath, ScopeTreeError> {
    if has_document_collector(root, parent_path) {
        return Err(ScopeTreeError::DocumentCollectionContent);
    }
    let parent = scope_at(root, parent_path)
        .ok_or_else(|| ScopeTreeError::InvalidScopePath(parent_path.to_vec()))?;
    let (target_parent, target_chain) = target_scope_for_path(root, target, parent_path)?;
    if copy_controls::copied_ancestor_at_path(root, parent_path).is_some() {
        return Err(ScopeTreeError::WholeGroupCopyContent(target_chain));
    }
    if parent
        .children
        .iter()
        .any(|scope| scope.target_field == target_field)
    {
        return Err(ScopeTreeError::TargetChildAlreadyRepresented {
            parent: target_chain,
            target_field: target_field.to_string(),
        });
    }
    let target_child =
        target_parent
            .child(target_field)
            .ok_or_else(|| ScopeTreeError::TargetChildMissing {
                parent: target_chain.clone(),
                target_field: target_field.to_string(),
            })?;
    if !matches!(target_child.kind, SchemaKind::Group { .. }) {
        return Err(ScopeTreeError::TargetChildNotGroup {
            parent: target_chain,
            target_field: target_field.to_string(),
        });
    }

    let parent = scope_at_checked_mut(root, parent_path)
        .ok_or_else(|| ScopeTreeError::InvalidScopePath(parent_path.to_vec()))?;
    let index = parent.children.len();
    parent.children.push(Scope {
        target_field: target_field.to_string(),
        ..Scope::default()
    });
    let mut created = parent_path.to_vec();
    created.push(index);
    Ok(created)
}

/// Adds every missing schema-declared group below `parent_path` without
/// changing existing scopes, graph nodes, bindings, or source iteration. An
/// incompatible existing branch is left intact and reported in the result.
/// Work is applied from a clone so over-budget expansion is atomic.
pub fn expand_static_target_subtree(
    root: &mut Scope,
    target: &SchemaNode,
    parent_path: &[usize],
) -> Result<ScopeExpansion, ScopeTreeError> {
    if has_document_collector(root, parent_path) {
        return Err(ScopeTreeError::DocumentCollectionContent);
    }
    let selected = scope_at(root, parent_path)
        .ok_or_else(|| ScopeTreeError::InvalidScopePath(parent_path.to_vec()))?;
    let (target_parent, target_chain) = target_scope_for_path(root, target, parent_path)?;
    if !can_expand_scope(selected) {
        return Err(ScopeTreeError::CannotExpandScope(target_chain));
    }
    if copy_controls::copied_ancestor_at_path(root, parent_path).is_some() {
        return Err(ScopeTreeError::WholeGroupCopyContent(target_chain));
    }
    let mut expanded = selected.clone();
    let mut visited = 0;
    let mut result = ScopeExpansion::default();
    expand_schema_groups(&mut expanded, target_parent, &mut visited, &mut result)?;
    if result.created > 0 {
        let selected = scope_at_checked_mut(root, parent_path)
            .ok_or_else(|| ScopeTreeError::InvalidScopePath(parent_path.to_vec()))?;
        *selected = expanded;
    }
    Ok(result)
}

fn can_expand_scope(scope: &Scope) -> bool {
    matches!(scope.construction, ScopeConstruction::Constructed) && scope.concatenated().is_none()
}

fn expand_schema_groups(
    scope: &mut Scope,
    schema: &SchemaNode,
    visited: &mut usize,
    result: &mut ScopeExpansion,
) -> Result<(), ScopeTreeError> {
    let SchemaKind::Group { children, .. } = &schema.kind else {
        return Ok(());
    };
    for child in children
        .iter()
        .filter(|child| matches!(child.kind, SchemaKind::Group { .. }))
    {
        *visited += 1;
        if *visited > MAX_SUBTREE_EXPANSION_GROUPS {
            return Err(ScopeTreeError::ExpansionLimitExceeded(
                MAX_SUBTREE_EXPANSION_GROUPS,
            ));
        }
        let mut matches = scope
            .children
            .iter()
            .enumerate()
            .filter(|(_, existing)| existing.target_field == child.name);
        let first = matches.next().map(|(index, _)| index);
        if matches.next().is_some() {
            result.skipped_incompatible += 1;
            continue;
        }
        let index = match first {
            Some(index) => index,
            None => {
                scope.children.push(Scope {
                    target_field: child.name.clone(),
                    ..Scope::default()
                });
                result.created += 1;
                result.repeating_unconfigured += usize::from(child.repeating);
                scope.children.len() - 1
            }
        };
        let nested = &mut scope.children[index];
        if can_expand_scope(nested) {
            expand_schema_groups(nested, child, visited, result)?;
        } else {
            result.skipped_incompatible += 1;
        }
    }
    Ok(())
}

pub fn remove_child_scope(
    root: &mut Scope,
    selected_path: &[usize],
) -> Result<ScopePath, ScopeTreeError> {
    if has_document_collector(root, selected_path) {
        return Err(ScopeTreeError::DocumentCollectionContent);
    }
    let Some((&child_index, parent_path)) = selected_path.split_last() else {
        return Err(ScopeTreeError::CannotRemoveRoot);
    };
    let parent = scope_at_checked_mut(root, parent_path)
        .ok_or_else(|| ScopeTreeError::InvalidScopePath(selected_path.to_vec()))?;
    if child_index >= parent.children.len() {
        return Err(ScopeTreeError::InvalidScopePath(selected_path.to_vec()));
    }
    parent.children.remove(child_index);
    Ok(parent_path.to_vec())
}

pub fn scope_target_chain(root: &Scope, path: &[usize]) -> Vec<String> {
    let mut scope = root;
    let mut chain = Vec::new();
    for &index in path {
        let Some(child) = scope.children.get(index) else {
            break;
        };
        if !child.target_field.is_empty() {
            chain.push(child.target_field.clone());
        }
        scope = child;
    }
    chain
}

pub fn binding_target_fields(target: &SchemaNode, chain: &[String]) -> Vec<String> {
    let mut node = target;
    for segment in chain {
        let Some(child) = node.child(segment) else {
            return Vec::new();
        };
        node = child;
    }
    match &node.kind {
        SchemaKind::Scalar { .. } | SchemaKind::ScalarUnion { .. } => Vec::new(),
        SchemaKind::Group { children, .. } => {
            let mut fields: Vec<_> = children
                .iter()
                .filter(|child| {
                    matches!(
                        child.kind,
                        SchemaKind::Scalar { .. } | SchemaKind::ScalarUnion { .. }
                    )
                })
                .map(|child| child.name.clone())
                .collect();
            if !crate::target_xml_type::choices(node).is_empty() {
                fields.push(ir::XML_TYPE_FIELD.to_string());
            }
            fields
        }
    }
}

/// Renders the scope tree as clickable labels; returns the newly selected
/// path, if the user clicked one.
pub fn show_scope_tree(
    ui: &mut Ui,
    root: &Scope,
    selected: &ScopePath,
    reveal_selected: bool,
) -> Option<ScopePath> {
    let mut new_selection = None;
    show_scope_node(
        ui,
        root,
        &mut vec![],
        &mut vec![],
        selected,
        reveal_selected,
        &mut new_selection,
    );
    new_selection
}

fn show_scope_node(
    ui: &mut Ui,
    scope: &Scope,
    path: &mut ScopePath,
    target_path: &mut Vec<String>,
    selected: &ScopePath,
    reveal_selected: bool,
    new_selection: &mut Option<ScopePath>,
) {
    let label = target_path.last().map_or("Root scope", String::as_str);
    let is_selected = path == selected;
    let id = ui.make_persistent_id(("scope_disclosure", path.clone()));
    let mut state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, true);
    if reveal_selected && selected.starts_with(path) {
        state.set_open(true);
    }
    let row = ui.horizontal(|ui| {
        if scope.children.is_empty() {
            ui.add_space(ui.spacing().indent);
        } else {
            state.show_toggle_button(ui, egui::collapsing_header::paint_default_icon);
        }
        let response = ui
            .add_sized(
                [ui.available_width(), crate::theme::METRICS.control_height],
                egui::Button::selectable(is_selected, "")
                    .left_text(label)
                    .wrap_mode(egui::TextWrapMode::Truncate),
            )
            .on_hover_text(if target_path.is_empty() {
                "Root scope".to_owned()
            } else {
                target_path.join(" / ")
            });
        if response.clicked() {
            *new_selection = Some(path.clone());
        }
        if is_selected && reveal_selected {
            response.scroll_to_me(None);
        }
    });
    if !scope.children.is_empty() {
        let body = |ui: &mut Ui| {
            for (i, child) in scope.children.iter().enumerate() {
                path.push(i);
                let child_label = if child.target_field.is_empty() {
                    format!("Child {}", i + 1)
                } else {
                    child.target_field.clone()
                };
                target_path.push(child_label.clone());
                show_scope_node(
                    ui,
                    child,
                    path,
                    target_path,
                    selected,
                    reveal_selected,
                    new_selection,
                );
                path.pop();
                target_path.pop();
            }
        };
        // Keep disclosure and selection reachable in deeply nested mappings.
        // The full target path remains available on every row's tooltip.
        if ui.available_width() > 180.0 {
            state.show_body_indented(&row.response, ui, body);
        } else {
            state.show_body_unindented(ui, body);
        }
    }
}
