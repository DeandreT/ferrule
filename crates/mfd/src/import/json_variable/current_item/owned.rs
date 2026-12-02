use std::collections::{BTreeMap, btree_map::Entry};

use mapping::{
    Node, OwnedSourceField, OwnedSourceRef, Project, Scope, ScopeIteration, SourceOwner,
};

use crate::import::schema::SchemaComponent;

#[derive(Default)]
pub(in crate::import) struct OwnedFrames(BTreeMap<Vec<String>, PlannedScope>);

#[derive(PartialEq, Eq)]
pub(super) struct FramePlan {
    pub(super) driver: u32,
    pub(super) reader_pin: u32,
    pub(super) source: Vec<String>,
}

struct PlannedScope {
    frame: FramePlan,
    bindings: BTreeMap<String, String>,
}

impl OwnedFrames {
    pub(super) fn record(&mut self, target: &[String], frame: FramePlan) -> Option<()> {
        match self.0.entry(target.to_vec()) {
            Entry::Occupied(scope) if scope.get().frame == frame => Some(()),
            Entry::Occupied(_) => None,
            Entry::Vacant(slot) => {
                slot.insert(PlannedScope {
                    frame,
                    bindings: BTreeMap::new(),
                });
                Some(())
            }
        }
    }

    pub(super) fn bind(
        &mut self,
        target: &[String],
        bindings: BTreeMap<String, String>,
    ) -> Option<()> {
        let scope = self.0.get_mut(target)?;
        if !scope.bindings.is_empty() {
            return None;
        }
        scope.bindings = bindings;
        Some(())
    }

    /// Check ordinary lowering against the saved proof, then give the proved
    /// scopes absolute owned paths. Ancestors sort before descendants.
    pub(in crate::import) fn apply(
        self,
        project: &mut Project,
        primary: &SchemaComponent,
        target: &SchemaComponent,
    ) -> Option<()> {
        let mut last_node = project
            .graph
            .nodes
            .last_key_value()
            .map_or(0, |(&id, _)| id);
        for (path, planned) in self.0 {
            let FramePlan {
                driver,
                reader_pin,
                source,
            } = planned.frame;
            if !primary.output_keys.contains(&reader_pin) || !target.input_keys.contains(&driver) {
                return None;
            }
            let mut scope = &mut project.root;
            let mut relative = source.as_slice();
            for name in path {
                if !plain_scope(scope) {
                    return None;
                }
                match &scope.iteration {
                    ScopeIteration::None => {}
                    ScopeIteration::OwnedSource {
                        source: parent,
                        output_path: None,
                    } if parent.owner == SourceOwner::Primary => {
                        relative = source.strip_prefix(parent.path.as_slice())?;
                    }
                    _ => return None,
                }
                let mut children = scope
                    .children
                    .iter_mut()
                    .filter(|child| child.target_field == name);
                scope = children.next()?;
                if children.next().is_some() {
                    return None;
                }
            }
            if !plain_scope(scope)
                || !matches!(&scope.iteration, ScopeIteration::Source(path) if path.as_slice() == relative)
                || (!planned.bindings.is_empty() && planned.bindings.len() != scope.bindings.len())
            {
                return None;
            }
            let mut bindings = planned.bindings;
            for binding in &mut scope.bindings {
                let Some(member) = bindings.remove(&binding.target_field) else {
                    continue;
                };
                let Node::SourceField {
                    path,
                    frame: Some(frame),
                } = project.graph.nodes.get(&binding.node)?
                else {
                    return None;
                };
                if path.as_slice() != [member.as_str()] || *frame != source {
                    return None;
                }
                let mut field_path = source.clone();
                field_path.push(member);
                // The original node may still be used by a legacy sibling.
                last_node = last_node.checked_add(1)?;
                project.graph.nodes.insert(
                    last_node,
                    Node::OwnedSourceField(OwnedSourceField {
                        source: primary_path(field_path),
                        frame: Some(source.clone()),
                    }),
                );
                binding.node = last_node;
            }
            if !bindings.is_empty() {
                return None;
            }
            scope.iteration = ScopeIteration::OwnedSource {
                source: primary_path(source),
                output_path: None,
            };
        }
        Some(())
    }
}

fn primary_path(path: Vec<String>) -> OwnedSourceRef {
    OwnedSourceRef {
        owner: SourceOwner::Primary,
        path,
    }
}

fn plain_scope(scope: &Scope) -> bool {
    scope.construction == Default::default()
        && scope.iteration_output == Default::default()
        && scope.filter.is_none()
        && scope.post_group_filter.is_none()
        && !scope.has_grouping()
        && !scope.has_sort()
        && scope.windows.is_empty()
        && scope.dynamic_bindings.is_empty()
        && scope.dynamic_children.is_empty()
        && !scope.merge_dynamic_fields
}
