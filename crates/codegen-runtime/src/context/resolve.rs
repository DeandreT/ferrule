use std::fmt;

use crate::{Instance, Value};
use ir::OwnedSourceLimitKind;

use super::{ScopeContext, has_prefix, has_suffix, same_path};

/// The structural kind encountered while resolving a scalar source path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceKind {
    Scalar,
    Group,
    Repeated,
    DocumentSet,
    MappedSequence,
}

impl InstanceKind {
    fn of(instance: &Instance) -> Self {
        match instance {
            Instance::Scalar(_) => Self::Scalar,
            Instance::Group(_) => Self::Group,
            Instance::Repeated(_) => Self::Repeated,
            Instance::DocumentSet(_) => Self::DocumentSet,
            Instance::MappedSequence(_) => Self::MappedSequence,
        }
    }
}

impl fmt::Display for InstanceKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Scalar => "scalar",
            Self::Group => "group",
            Self::Repeated => "repeated value",
            Self::DocumentSet => "document set",
            Self::MappedSequence => "mapped sequence",
        })
    }
}

/// Failure to resolve a generated mapping's static scalar source path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourcePathError {
    /// A current-document-path expression had no active document boundary.
    MissingDocumentPath,
    /// A lookup collection path was absent or did not end in a repetition.
    MissingCollection { path: Vec<String> },
    /// A structured source path was absent or selected an empty repetition.
    MissingInstance { path: Vec<String> },
    /// A join-owned scalar field was evaluated outside its exact tuple frame.
    MissingJoinField {
        join: u64,
        collection: Vec<String>,
        path: Vec<String>,
    },
    /// A flattened join position was evaluated outside its owning tuple.
    MissingJoinPosition { join: u64 },
    /// A frame-pinned source field was evaluated without its collection active.
    MissingFrame {
        frame: Vec<String>,
        path: Vec<String>,
    },
    /// A named field was absent from the current group or first document.
    MissingField {
        path: Vec<String>,
        segment: usize,
        field: String,
    },
    /// A path segment attempted to traverse a scalar or unsupported sequence.
    CannotTraverse {
        path: Vec<String>,
        segment: usize,
        found: InstanceKind,
    },
    /// The complete path selected a structural value instead of a scalar.
    ExpectedScalar {
        path: Vec<String>,
        found: InstanceKind,
    },
}

impl fmt::Display for SourcePathError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDocumentPath => {
                formatter.write_str("no source document is active in the scope context")
            }
            Self::MissingCollection { path } => write!(
                formatter,
                "source collection {} does not exist in the active scope context",
                display_path(path)
            ),
            Self::MissingInstance { path } => write!(
                formatter,
                "structured source {} does not exist in the active scope context",
                display_path(path)
            ),
            Self::MissingJoinField {
                join,
                collection,
                path,
            } => write!(
                formatter,
                "join {join} has no active field {}/{}",
                display_path(collection),
                display_path(path)
            ),
            Self::MissingJoinPosition { join } => {
                write!(formatter, "join {join} has no active tuple position")
            }
            Self::MissingFrame { frame, path } => write!(
                formatter,
                "source frame {} is not active while resolving {}",
                display_path(frame),
                display_path(path)
            ),
            Self::MissingField {
                path,
                segment,
                field,
            } => write!(
                formatter,
                "source path {} is missing field {field:?} at segment {segment}",
                display_path(path)
            ),
            Self::CannotTraverse {
                path,
                segment,
                found,
            } => write!(
                formatter,
                "source path {} cannot traverse {found} at segment {segment}",
                display_path(path)
            ),
            Self::ExpectedScalar { path, found } => write!(
                formatter,
                "source path {} resolved to {found}, expected scalar",
                display_path(path)
            ),
        }
    }
}

impl std::error::Error for SourcePathError {}

impl ScopeContext<'_> {
    /// Resolves a complete structured source using active collection identity
    /// before ordinary innermost-to-outermost fallback.
    ///
    /// The deepest active collection owning the path's prefix is
    /// authoritative: its absent optional group is an error rather than a
    /// fallback to another item's group through an outer frame.
    pub fn resolve_instance(&self, path: &[&str]) -> Result<&Instance, SourcePathError> {
        for frame in self.frames.iter().rev() {
            let Some(collection) = &frame.collection else {
                continue;
            };
            let prefix = collection.path();
            if prefix.is_empty() || !has_prefix(path, prefix) {
                continue;
            }
            return resolve_instance_in(
                frame.instance,
                &path[prefix.len()..],
                &[],
                path,
                prefix.len(),
            );
        }

        let mut first_failure: Option<(&Instance, &[&str], usize)> = None;
        for frame in self.frames.iter().rev() {
            if let Some(instance) = probe_instance_in(frame.instance, path) {
                return Ok(instance);
            }
            first_failure.get_or_insert((frame.instance, path, 0));
        }

        if let Some((name, rest)) = path.split_first()
            && let Some(input) = self.named_input(name)
        {
            if let Some(instance) = probe_instance_in(input, rest) {
                return Ok(instance);
            }
            first_failure.get_or_insert((input, rest, 1));
        }

        match first_failure {
            Some((source, suffix, offset)) => {
                resolve_instance_in(source, suffix, &[], path, offset)
            }
            None => Err(SourcePathError::MissingInstance {
                path: owned_path(path),
            }),
        }
    }

    /// Resolves a complete structured source only within one active frame.
    pub fn resolve_instance_in_frame(
        &self,
        frame: &[&str],
        path: &[&str],
    ) -> Result<&Instance, SourcePathError> {
        let Some(owner) = self.frames.iter().rev().find(|scope_frame| {
            scope_frame.collection.as_ref().is_some_and(|collection| {
                same_path(frame, collection.path())
                    || !collection.path().is_empty() && has_suffix(frame, collection.path())
            })
        }) else {
            return Err(SourcePathError::MissingFrame {
                frame: owned_path(frame),
                path: owned_path(path),
            });
        };
        resolve_instance_in(owner.instance, path, frame, path, frame.len())
    }

    /// Selects the framed or ordinary structured source used by generated XML
    /// serialization expressions.
    pub fn resolve_xml_instance(
        &self,
        frame: Option<&[&str]>,
        path: &[&str],
    ) -> Result<&Instance, SourcePathError> {
        match frame {
            Some(frame) => self.resolve_instance_in_frame(frame, path),
            None => self.resolve_instance(path),
        }
    }

    /// Resolves a scalar using active collection identity before ordinary
    /// innermost-to-outermost fallback.
    ///
    /// Uniterated repetitions contribute their first item. An empty
    /// repetition resolves to `Null` immediately and therefore shadows an
    /// outer field with the same path.
    pub fn resolve_scalar(&self, path: &[&str]) -> Result<Value, SourcePathError> {
        let mut first_failure: Option<(&Instance, &[&str], usize)> = None;

        for frame in self.frames.iter().rev() {
            let Some(collection) = &frame.collection else {
                continue;
            };
            let prefix = collection.path();
            if prefix.is_empty() || !has_prefix(path, prefix) {
                continue;
            }
            let suffix = &path[prefix.len()..];
            if let Ok(value) = probe_scalar_in(frame.instance, suffix) {
                return Ok(value);
            }
            first_failure.get_or_insert((frame.instance, suffix, prefix.len()));
        }

        for frame in self.frames.iter().rev() {
            if let Ok(value) = probe_scalar_in(frame.instance, path) {
                return Ok(value);
            }
            first_failure.get_or_insert((frame.instance, path, 0));
        }

        if let Some((name, rest)) = path.split_first()
            && let Some(input) = self.named_input(name)
        {
            if let Ok(value) = probe_scalar_in(input, rest) {
                return Ok(value);
            }
            first_failure.get_or_insert((input, rest, 1));
        }

        match first_failure {
            Some((source, suffix, offset)) => resolve_scalar_in(source, suffix, &[], path, offset),
            None => Err(SourcePathError::ExpectedScalar {
                path: owned_path(path),
                found: InstanceKind::Group,
            }),
        }
    }

    /// Reads a statically validated SourceField expression. An absolute path
    /// owned by the active collection cannot borrow a value from another item.
    /// Ordinary relative paths retain innermost-to-outermost broadcast lookup.
    pub fn resolve_source_field(&self, path: &[&str]) -> Result<Value, SourcePathError> {
        for frame in self.frames.iter().rev() {
            let Some(collection) = &frame.collection else {
                continue;
            };
            let prefix = collection.path();
            if !prefix.is_empty() && has_prefix(path, prefix) {
                return resolve_source_field_in(
                    frame.instance,
                    &path[prefix.len()..],
                    &[],
                    path,
                    prefix.len(),
                );
            }
        }

        let mut first_owner = None;
        let mut first_absence = None;
        for frame in self.frames.iter().rev() {
            match probe_scalar_in(frame.instance, path) {
                Ok(value) => return Ok(value),
                Err(missing_field) => {
                    let owns_path = path.is_empty()
                        || first_repeated(frame.instance)
                            .is_some_and(|instance| instance.field(path[0]).is_some());
                    if owns_path && first_owner.is_none() {
                        first_owner = Some((frame.instance, path, 0));
                    }
                    if missing_field && first_absence.is_none() {
                        first_absence = Some((frame.instance, path, 0));
                    }
                }
            }
        }
        if let Some((name, rest)) = path.split_first()
            && let Some(input) = self.named_input(name)
        {
            match probe_scalar_in(input, rest) {
                Ok(value) => return Ok(value),
                Err(_) if first_owner.is_none() => first_owner = Some((input, rest, 1)),
                Err(_) => {}
            }
        }
        match first_owner.or(first_absence) {
            Some((instance, suffix, offset)) => {
                resolve_source_field_in(instance, suffix, &[], path, offset)
            }
            None => self.resolve_scalar(path),
        }
    }

    /// Reads a statically validated field only in its exact active frame.
    /// Missing groups and intermediate Null/JsonNull are absence; malformed non-null
    /// values and inactive frames retain the strict traversal errors.
    pub fn resolve_source_field_in_frame(
        &self,
        frame: &[&str],
        path: &[&str],
    ) -> Result<Value, SourcePathError> {
        let Some(owner) = self.frames.iter().rev().find(|scope_frame| {
            scope_frame.collection.as_ref().is_some_and(|collection| {
                same_path(frame, collection.path())
                    || !collection.path().is_empty() && has_suffix(frame, collection.path())
            })
        }) else {
            return Err(SourcePathError::MissingFrame {
                frame: owned_path(frame),
                path: owned_path(path),
            });
        };
        resolve_source_field_in(owner.instance, path, frame, path, frame.len())
    }

    /// Resolves `path` only against the innermost active collection matching
    /// the absolute `frame` path.
    ///
    /// Nested scopes can retain collection paths relative to their parent, so
    /// an absolute frame also matches a non-empty active suffix. Unlike
    /// [`Self::resolve_scalar`], a pinned lookup never falls back to another
    /// source frame.
    pub fn resolve_scalar_in_frame(
        &self,
        frame: &[&str],
        path: &[&str],
    ) -> Result<Value, SourcePathError> {
        let Some(owner) = self.frames.iter().rev().find(|scope_frame| {
            scope_frame.collection.as_ref().is_some_and(|collection| {
                same_path(frame, collection.path())
                    || !collection.path().is_empty() && has_suffix(frame, collection.path())
            })
        }) else {
            return Err(SourcePathError::MissingFrame {
                frame: owned_path(frame),
                path: owned_path(path),
            });
        };

        resolve_scalar_in(owner.instance, path, frame, path, frame.len())
    }
}

/// Resolves one scalar without outward context fallback or scalar coercion.
///
/// Every uniterated [`Instance::Repeated`] in the path contributes its first
/// item. [`Instance::DocumentSet`] traversal remains transparent through
/// [`Instance::field`], which selects its first document. An empty path is
/// valid only when `source` itself is scalar.
pub fn resolve_scalar(source: &Instance, path: &[&str]) -> Result<Value, SourcePathError> {
    ScopeContext::new(source).resolve_scalar(path)
}

/// Resolves and clones one scalar value for independent target ownership.
pub fn clone_scalar(source: &Instance, path: &[&str]) -> Result<Value, SourcePathError> {
    resolve_scalar(source, path)
}

fn first_repeated(instance: &Instance) -> Option<&Instance> {
    match instance {
        Instance::Repeated(items) => items.first(),
        _ => Some(instance),
    }
}

/// Allocation-free scalar probe. `Err(true)` means a missing named field on a
/// group or document set; `Err(false)` means a structural/traversal mismatch.
fn probe_scalar_in(source: &Instance, path: &[&str]) -> Result<Value, bool> {
    let mut current = source;
    for field_name in path {
        let Some(next) = first_repeated(current) else {
            return Ok(Value::Null);
        };
        current = next;
        let Some(next) = current.field(field_name) else {
            return Err(matches!(
                current,
                Instance::Group(_) | Instance::DocumentSet(_)
            ));
        };
        current = next;
    }

    let Some(current) = first_repeated(current) else {
        return Ok(Value::Null);
    };
    current.as_scalar().cloned().ok_or(false)
}

fn probe_instance_in<'a>(source: &'a Instance, path: &[&str]) -> Option<&'a Instance> {
    let mut current = source;
    for field_name in path {
        current = first_repeated(current)?;
        current = current.field(field_name)?;
    }
    first_repeated(current)
}

fn combined_owned_path(prefix: &[&str], path: &[&str]) -> Vec<String> {
    let mut out = Vec::with_capacity(prefix.len() + path.len());
    out.extend(prefix.iter().map(|segment| (*segment).to_string()));
    out.extend(path.iter().map(|segment| (*segment).to_string()));
    out
}

fn resolve_scalar_in(
    source: &Instance,
    path: &[&str],
    error_prefix: &[&str],
    error_path: &[&str],
    segment_offset: usize,
) -> Result<Value, SourcePathError> {
    let mut current = source;
    for (segment, field_name) in path.iter().enumerate() {
        let Some(next) = first_repeated(current) else {
            return Ok(Value::Null);
        };
        current = next;
        current = current.field(field_name).ok_or_else(|| {
            let found = InstanceKind::of(current);
            if matches!(found, InstanceKind::Group | InstanceKind::DocumentSet) {
                SourcePathError::MissingField {
                    path: combined_owned_path(error_prefix, error_path),
                    segment: segment_offset + segment,
                    field: field_name.to_string(),
                }
            } else {
                SourcePathError::CannotTraverse {
                    path: combined_owned_path(error_prefix, error_path),
                    segment: segment_offset + segment,
                    found,
                }
            }
        })?;
    }

    let Some(current) = first_repeated(current) else {
        return Ok(Value::Null);
    };
    current
        .as_scalar()
        .cloned()
        .ok_or_else(|| SourcePathError::ExpectedScalar {
            path: combined_owned_path(error_prefix, error_path),
            found: InstanceKind::of(current),
        })
}

// Absence is lenient only for generated SourceField expressions. The public
// strict scalar and complete-instance traversal helpers keep their contracts.
fn resolve_source_field_in(
    source: &Instance,
    path: &[&str],
    error_prefix: &[&str],
    error_path: &[&str],
    segment_offset: usize,
) -> Result<Value, SourcePathError> {
    let mut current = source;
    for (segment, field_name) in path.iter().enumerate() {
        let Some(next) = first_repeated(current) else {
            return Ok(Value::Null);
        };
        current = next;
        if matches!(current, Instance::Scalar(Value::Null | Value::JsonNull(_))) {
            return Ok(Value::Null);
        }
        let Some(next) = current.field(field_name) else {
            let found = InstanceKind::of(current);
            return if matches!(found, InstanceKind::Group | InstanceKind::DocumentSet) {
                Ok(Value::Null)
            } else {
                Err(SourcePathError::CannotTraverse {
                    path: combined_owned_path(error_prefix, error_path),
                    segment: segment_offset + segment,
                    found,
                })
            };
        };
        current = next;
    }
    let Some(current) = first_repeated(current) else {
        return Ok(Value::Null);
    };
    current
        .as_scalar()
        .cloned()
        .ok_or_else(|| SourcePathError::ExpectedScalar {
            path: combined_owned_path(error_prefix, error_path),
            found: InstanceKind::of(current),
        })
}

fn resolve_instance_in<'a>(
    source: &'a Instance,
    path: &[&str],
    error_prefix: &[&str],
    error_path: &[&str],
    segment_offset: usize,
) -> Result<&'a Instance, SourcePathError> {
    let mut current = source;
    for (segment, field_name) in path.iter().enumerate() {
        current = first_repeated(current).ok_or_else(|| SourcePathError::MissingInstance {
            path: combined_owned_path(error_prefix, error_path),
        })?;
        current = current.field(field_name).ok_or_else(|| {
            let found = InstanceKind::of(current);
            if matches!(found, InstanceKind::Group | InstanceKind::DocumentSet) {
                SourcePathError::MissingField {
                    path: combined_owned_path(error_prefix, error_path),
                    segment: segment_offset + segment,
                    field: field_name.to_string(),
                }
            } else {
                SourcePathError::CannotTraverse {
                    path: combined_owned_path(error_prefix, error_path),
                    segment: segment_offset + segment,
                    found,
                }
            }
        })?;
    }
    first_repeated(current).ok_or_else(|| SourcePathError::MissingInstance {
        path: combined_owned_path(error_prefix, error_path),
    })
}

fn owned_path(path: &[&str]) -> Vec<String> {
    path.iter().map(|segment| (*segment).to_string()).collect()
}

fn display_path(path: &[String]) -> String {
    if path.is_empty() {
        "<current>".to_string()
    } else {
        path.join("/")
    }
}

/// Exact source endpoint copied only after owned metadata admission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OwnedSourceIdentity {
    Primary,
    Named(String),
}

/// Failures specific to the additive owned runtime core.
#[derive(Debug, PartialEq, Eq)]
pub enum OwnedSourceError {
    InvalidNamedOwner,
    UnknownOwner {
        name: String,
    },
    AmbiguousOwner {
        name: String,
        declarations: Vec<usize>,
    },
    SourceUnavailable {
        name: String,
    },
    InactiveSourceFrame {
        owner: OwnedSourceIdentity,
        collection: Option<Vec<String>>,
    },
    MissingRowDocumentPath {
        owner: OwnedSourceIdentity,
        collection: Option<Vec<String>>,
    },
    MissingDocumentPath {
        owner: OwnedSourceIdentity,
    },
    IncompatibleFramePath {
        owner: OwnedSourceIdentity,
        frame: Vec<String>,
        path: Vec<String>,
    },
    UniteratedRepetition {
        owner: OwnedSourceIdentity,
        path: Vec<String>,
        segment: usize,
    },
    UnsupportedSourceKind {
        owner: OwnedSourceIdentity,
        path: Vec<String>,
        found: InstanceKind,
    },
    Traversal {
        owner: OwnedSourceIdentity,
        source: SourcePathError,
    },
    InvalidPosition {
        index: usize,
    },
    MetadataLimit {
        kind: OwnedSourceLimitKind,
        used: usize,
        requested: usize,
        max: usize,
    },
    MetadataArithmeticOverflow {
        kind: OwnedSourceLimitKind,
    },
}

impl fmt::Display for OwnedSourceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidNamedOwner => formatter.write_str("owned named source cannot be empty"),
            Self::UnknownOwner { name } => {
                write!(formatter, "owned source {name:?} is not declared")
            }
            Self::AmbiguousOwner { name, declarations } => write!(
                formatter,
                "owned source {name:?} is ambiguous at declarations {declarations:?}"
            ),
            Self::SourceUnavailable { name } => {
                write!(formatter, "owned source {name:?} has no supplied root")
            }
            Self::InactiveSourceFrame { owner, collection } => write!(
                formatter,
                "owned source frame {owner:?} {collection:?} is not active"
            ),
            Self::MissingRowDocumentPath { owner, collection } => write!(
                formatter,
                "owned source {owner:?} {collection:?} has no physical row document path"
            ),
            Self::MissingDocumentPath { owner } => write!(
                formatter,
                "owned source {owner:?} has no active document path"
            ),
            Self::IncompatibleFramePath { owner, frame, path } => write!(
                formatter,
                "owned source frame {owner:?} {frame:?} does not prefix field {path:?}"
            ),
            Self::UniteratedRepetition {
                owner,
                path,
                segment,
            } => write!(
                formatter,
                "owned source {owner:?} {path:?} crosses an uniterated repetition at segment {segment}"
            ),
            Self::UnsupportedSourceKind { owner, path, found } => write!(
                formatter,
                "owned source {owner:?} {path:?} does not support {found}"
            ),
            Self::Traversal { owner, source } => {
                write!(formatter, "owned source {owner:?}: {source:?}")
            }
            Self::InvalidPosition { index } => {
                write!(formatter, "owned source position {index} is not one-based")
            }
            Self::MetadataLimit {
                kind,
                used,
                requested,
                max,
            } => write!(
                formatter,
                "owned source metadata {kind:?} exceeds {max}: used {used}, requested {requested}"
            ),
            Self::MetadataArithmeticOverflow { kind } => write!(
                formatter,
                "owned source metadata {kind:?} accounting overflow"
            ),
        }
    }
}

impl std::error::Error for OwnedSourceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Traversal { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl super::OwnedScopeContext<'_> {
    /// Reads only the requested owner and its authoritative occurrence.
    /// Full paths are endpoint-relative, including with an explicit frame.
    pub fn owned_field(
        &self,
        owner: super::SourceOwnerRef<'_>,
        path: &[&str],
        frame: Option<&[&str]>,
    ) -> Result<Value, OwnedSourceError> {
        self.owned_field_with_root_pin(owner, path, frame, false)
    }

    // Only the Basic bridge opts in with the emitter's declared schema flag.
    // Generic readers retain their existing explicit-frame requirement.
    pub(super) fn owned_field_with_root_pin(
        &self,
        owner: super::SourceOwnerRef<'_>,
        path: &[&str],
        frame: Option<&[&str]>,
        declared_nonrepeating: bool,
    ) -> Result<Value, OwnedSourceError> {
        self.query_budget(owner, path, frame)?;
        let (key, root) = self.resolve_owned_owner(owner)?;
        let selected = if let Some(frame) = frame {
            if !path.starts_with(frame) {
                return Err(OwnedSourceError::IncompatibleFramePath {
                    owner: self.owned_identity(key),
                    frame: super::owned_string_path(frame),
                    path: super::owned_string_path(path),
                });
            }
            let active = self.owned_frame_index(key, Some(frame));
            if frame.is_empty()
                && ((declared_nonrepeating && !matches!(root, Instance::Repeated(_)))
                    || active.is_some_and(|index| {
                        self.frames[index].kind == super::OwnedOccurrenceKind::GroupMembers
                    }))
            {
                // A root member-container pin selects the immutable endpoint, not its
                // representative. Only the latest exact-owner empty frame can
                // grant that exception; a newer Item keeps ordinary pinning.
                None
            } else {
                let index = active.ok_or_else(|| OwnedSourceError::InactiveSourceFrame {
                    owner: self.owned_identity(key),
                    collection: Some(super::owned_string_path(frame)),
                })?;
                Some(&self.frames[index])
            }
        } else {
            self.owned_base(key, path)
        };
        let (mut current, offset) =
            selected.map_or((root, 0), |frame| (frame.instance, frame.collection.len()));
        if selected.is_some_and(|frame| frame.kind == super::OwnedOccurrenceKind::GroupMembers) {
            let Instance::Repeated(members) = current else {
                unreachable!("private group-members occurrence owns its member collection")
            };
            let Some(first) = members.first() else {
                return Ok(Value::Null);
            };
            current = first;
        }
        for segment in offset..=path.len() {
            match current {
                Instance::Repeated(_) => {
                    return Err(OwnedSourceError::UniteratedRepetition {
                        owner: self.owned_identity(key),
                        path: super::owned_string_path(path),
                        segment,
                    });
                }
                Instance::DocumentSet(_) | Instance::MappedSequence(_) => {
                    return Err(OwnedSourceError::UnsupportedSourceKind {
                        owner: self.owned_identity(key),
                        path: super::owned_string_path(path),
                        found: super::owned_instance_kind(current),
                    });
                }
                _ => {}
            }
            if segment == path.len() {
                return current
                    .as_scalar()
                    .cloned()
                    .ok_or_else(|| OwnedSourceError::Traversal {
                        owner: self.owned_identity(key),
                        source: SourcePathError::ExpectedScalar {
                            path: super::owned_string_path(path),
                            found: super::owned_instance_kind(current),
                        },
                    });
            }
            match current {
                Instance::Scalar(Value::Null | Value::JsonNull(_)) => return Ok(Value::Null),
                Instance::Group(_) => {
                    let Some(next) = current.field(path[segment]) else {
                        return Ok(Value::Null);
                    };
                    current = next;
                }
                _ => {
                    return Err(OwnedSourceError::Traversal {
                        owner: self.owned_identity(key),
                        source: SourcePathError::CannotTraverse {
                            path: super::owned_string_path(path),
                            segment,
                            found: super::owned_instance_kind(current),
                        },
                    });
                }
            }
        }
        unreachable!("owned scalar resolution returns at the complete path")
    }
}
