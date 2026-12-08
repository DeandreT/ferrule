//! Platform-neutral state for ferrule editor hosts.
//!
//! This crate owns document selection, snapshot history, and editor-document
//! transaction state. Headless edit history, revision tracking, and atomic
//! graph commands live in `edit-ops` and are re-exported here for editor hosts.
//! Rendering, filesystem access, dialogs, and runtime execution remain
//! responsibilities of host crates.

mod command;
mod document;
pub mod mapping_checks;
mod selection;
mod snapshot_history;

pub use command::{EditorCommand, EditorTransaction};
pub use document::{CommandOutcome, EditorDocument, HistoryOutcome};
pub use edit_ops::{
    BindingsChange, CanvasPosition, ChildrenChange, ComponentChange, DocumentOrigin,
    DocumentRevision, EditHistory, GraphAction, GraphCommand, GraphDocument, GraphEditError,
    GraphPatch, HistoryLimit, HistoryRecord, Iteration, LayoutRevision, NodeChange, NodeProperty,
    PartChange, ProjectPart, ProjectParts, RevisionChange, RevisionKeyed, RevisionTracker,
    ScopeFields, ScopeGrouping as Grouping, ScopeLocation, ScopeSetting, ScopeSettingValue,
    ScopeStep, SemanticRevision, SettingChange, Sorting, TargetBinding, TargetId, WireSink,
    is_hidden_input, set_scalar_input,
};
pub use selection::{BoundaryId, GraphNodeSelection, SourceId, WorkspaceSelection};
pub use snapshot_history::{HistoryStep, SnapshotHistory};
