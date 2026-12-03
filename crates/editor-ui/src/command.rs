use mapping::Project;

use crate::{GraphCommand, GraphEditError, WorkspaceSelection};

/// One atomic editor operation.
///
/// Commands operate on an isolated draft. Returning an error discards every
/// project and selection change. Calling [`EditorTransaction::project_mut`]
/// declares a semantic project edit and therefore creates an undo entry when
/// the command succeeds.
pub trait EditorCommand {
    type Error;

    fn label(&self) -> &str;

    fn apply(self, transaction: &mut EditorTransaction<'_>) -> Result<(), Self::Error>;
}

/// Mutable draft exposed while an [`EditorCommand`] is being applied.
pub struct EditorTransaction<'a> {
    original_project: &'a Project,
    changed_project: Option<Project>,
    selection: &'a mut WorkspaceSelection,
}

impl<'a> EditorTransaction<'a> {
    pub(crate) fn new(project: &'a Project, selection: &'a mut WorkspaceSelection) -> Self {
        Self {
            original_project: project,
            changed_project: None,
            selection,
        }
    }

    pub fn project(&self) -> &Project {
        self.changed_project
            .as_ref()
            .unwrap_or(self.original_project)
    }

    /// Returns the project draft and marks this command as history-worthy.
    pub fn project_mut(&mut self) -> &mut Project {
        self.changed_project
            .get_or_insert_with(|| self.original_project.clone())
    }

    pub fn selection(&self) -> &WorkspaceSelection {
        self.selection
    }

    pub fn set_selection(&mut self, selection: WorkspaceSelection) {
        *self.selection = selection;
    }

    pub fn clear_selection(&mut self) {
        *self.selection = WorkspaceSelection::None;
    }

    pub(crate) fn into_changed_project(self) -> Option<Project> {
        self.changed_project
    }
}

impl EditorCommand for GraphCommand {
    type Error = GraphEditError;

    fn label(&self) -> &str {
        Self::label(self)
    }

    fn apply(self, transaction: &mut EditorTransaction<'_>) -> Result<(), Self::Error> {
        self.apply_to(transaction.project_mut())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use ir::{ScalarType, SchemaNode, Value};
    use mapping::{Binding, Graph, Node, Project, Scope};

    use crate::{
        CanvasPosition, DocumentOrigin, EditorDocument, GraphAction, GraphCommand, GraphDocument,
        GraphPatch, TargetId,
    };

    fn same_node(left: &Node, right: &Node) -> bool {
        format!("{left:?}") == format!("{right:?}")
    }

    fn project() -> Project {
        let mut graph = Graph::default();
        graph.nodes.insert(
            0,
            Node::SourceField {
                path: vec!["a".into()],
                frame: None,
            },
        );
        graph.nodes.insert(
            1,
            Node::Const {
                value: Value::String("x".into()),
            },
        );
        Project {
            execution_contract: None,
            source: SchemaNode::group("Root", vec![SchemaNode::scalar("a", ScalarType::String)]),
            target: SchemaNode::group("Out", vec![SchemaNode::scalar("a", ScalarType::String)]),
            source_path: None,
            target_path: None,
            source_options: Default::default(),
            target_options: Default::default(),
            extra_sources: Vec::new(),
            extra_targets: Vec::new(),
            failure_rules: Vec::new(),
            user_functions: Default::default(),
            graph,
            root: Scope {
                bindings: vec![Binding {
                    target_field: "a".into(),
                    node: 1,
                }],
                ..Default::default()
            },
        }
    }

    #[test]
    fn editor_documents_execute_graph_commands_atomically_with_undo() {
        let base = project();
        let mut with_node = base.clone();
        with_node.graph.nodes.insert(
            2,
            Node::Const {
                value: Value::String("new".into()),
            },
        );
        let insert_patch = GraphPatch::between(
            (&base.graph, &base.root),
            (&with_node.graph, &with_node.root),
            same_node,
        )
        .expect("node 2 diff");
        let insert = GraphCommand::new(
            GraphDocument::Target(TargetId::Primary),
            GraphAction::InsertNode {
                node: 2,
                position: CanvasPosition { x: 10.0, y: 20.0 },
            },
            insert_patch,
        )
        .expect("node 2 insertion");

        let mut document = EditorDocument::new(base.clone(), DocumentOrigin::Saved);
        assert!(document.execute(insert).is_ok());
        assert_eq!(document.undo_label(), Some("Insert node"));
        assert!(document.project().graph.nodes.contains_key(&2));
        assert!(document.undo().is_some());
        assert!(!document.project().graph.nodes.contains_key(&2));
        assert!(!document.is_dirty());

        let mut without_node = base.clone();
        without_node.graph.nodes.remove(&1);
        without_node.root.bindings.clear();
        let remove_cmd = || {
            let patch = GraphPatch::between(
                (&base.graph, &base.root),
                (&without_node.graph, &without_node.root),
                same_node,
            )
            .expect("node 1 diff");
            GraphCommand::new(
                GraphDocument::Target(TargetId::Primary),
                GraphAction::RemoveNodes {
                    requested: BTreeSet::from([1]),
                },
                patch,
            )
            .expect("node 1 removal")
        };
        assert!(document.execute(remove_cmd()).is_ok());
        assert!(document.is_dirty());
        assert_eq!(document.undo_label(), Some("Remove node"));
        assert!(!document.project().graph.nodes.contains_key(&1));
        assert!(document.execute(remove_cmd()).is_err());
        assert_eq!(document.undo_len(), 1);
        assert!(document.undo().is_some());
        assert!(document.project().graph.nodes.contains_key(&1));
        assert!(!document.is_dirty());
    }
}
