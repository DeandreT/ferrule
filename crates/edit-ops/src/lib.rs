//! Ferrule-owned, deterministic edits for native and WebAssembly hosts.
//! Operations plan graph commands; native file bytes are never patched.

mod edit_history;
mod graph_command;
mod graph_edit;
mod history;
mod identity;
mod node_input;
mod operation;
mod planner;
mod project_command;
mod project_edit;
mod revision;
mod scalar;
mod scope_command;
mod scope_setting;

pub use edit_history::{EditHistory, HistoryLimit, HistoryRecord};
pub use graph_command::{
    CanvasPosition, GraphAction, GraphCommand, NodeProperty, TargetBinding, WireSink,
};
pub use graph_edit::{
    BindingsChange, ChildrenChange, GraphDocument, GraphEditError, GraphPatch, NodeChange,
    ScopeLocation, ScopeStep, SettingChange, TargetId,
};
pub use history::EditSession;
pub use identity::{FunctionId, Index, NodeId};
pub use node_input::{is_hidden_input, set_scalar_input};
pub use operation::*;
pub use planner::plan;
pub use project_edit::{PartChange, ProjectPart, ProjectParts};
pub use revision::{
    ComponentChange, DocumentOrigin, DocumentRevision, LayoutRevision, RevisionChange,
    RevisionKeyed, RevisionTracker, SemanticRevision,
};
pub use scalar::Scalar;
pub use scope_setting::{
    Grouping as ScopeGrouping, Iteration, ScopeFields, ScopeSetting, ScopeSettingValue, Sorting,
};

#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error("invalid scalar {scalar:?}")]
    InvalidScalar { scalar: Scalar },
    #[error("node {0:?} does not exist")]
    MissingNode(NodeId),
    #[error("node identity {0:?} is already occupied")]
    OccupiedNode(NodeId),
    #[error("node {node:?} has no editable input {input:?}")]
    Input { node: NodeId, input: Index },
    #[error("connecting {source_node:?} to {node:?} would create a cycle")]
    Cycle { node: NodeId, source_node: NodeId },
    #[error("unknown builtin function {function}")]
    UnknownFunction { function: String },
    #[error("builtin {function} does not accept {count} arguments")]
    Arity { function: String, count: usize },
    #[error("failure rule {0:?} does not exist")]
    MissingRule(Index),
    #[error("scope does not exist: {0:?}")]
    MissingScope(ScopeRef),
    #[error("binding does not exist: {0:?}")]
    MissingBinding(BindingRef),
    #[error("edit rejected: {0}")]
    Invalid(String),
    #[error(transparent)]
    Command(#[from] GraphEditError),
    #[error("operation {index:?}: {source}")]
    Replay {
        index: Index,
        #[source]
        source: Box<EditError>,
    },
}
