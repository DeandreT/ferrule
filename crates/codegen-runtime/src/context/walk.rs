use std::sync::Arc;

use crate::{Instance, Value};

use super::{
    CollectionIdentity, ScopeContext, ScopeFrame, SourcePathError, collection_frame,
    document_frame, shared_path_from_strings, shared_path_from_strs,
};

impl<'a> ScopeContext<'a> {
    pub(crate) fn repeated_source(&self, path: &[&str]) -> Option<&'a [Instance]> {
        for frame in self.frames.iter().rev() {
            let mut current = frame.instance;
            let mut found = true;
            for segment in path {
                let Some(next) = current.field(segment) else {
                    found = false;
                    break;
                };
                current = next;
            }
            if found && let Some(items) = current.as_repeated() {
                return Some(items);
            }
        }
        if let Some((name, rest)) = path.split_first()
            && let Some(input) = self.named_input(name)
        {
            let mut current = input;
            for segment in rest {
                current = current.field(segment)?;
            }
            return current.as_repeated();
        }
        None
    }

    /// Produces one child context for every item selected by `path`.
    ///
    /// The path is evaluated from the innermost frame that owns its first
    /// field, falling back to the current frame. An empty path iterates the
    /// current repeated/document value, or selects one ordinary current
    /// value. Repetition crossed at any depth branches in source order.
    pub fn walk_source(&self, path: &[&str]) -> Vec<Self> {
        // Fast path for non-observed walks: resolve linear group chains straight
        // to the target repetition without allocating scratch Vecs or per-step
        // String paths, falling back to the general traversal on nested
        // repetitions, document sets, or grouped empty paths.
        if let Some(contexts) = self.try_walk_source_fast(path) {
            return contexts;
        }
        let mut observer = LegacyNoop { context: self };
        match walk_source_observed(self, path, &mut observer) {
            Ok(contexts) => contexts,
            Err(impossible) => match impossible {},
        }
    }

    fn try_walk_source_fast(&self, path: &[&str]) -> Option<Vec<Self>> {
        let selected = legacy_source_selection(self, path)?;
        let (mut current, rest, named_prefix) = match selected {
            LegacySelected::Frame(index) => {
                let base = &self.frames[index];
                if path.is_empty()
                    && base
                        .collection
                        .as_ref()
                        .is_some_and(CollectionIdentity::is_grouped)
                {
                    return None;
                }
                (base.instance, path, None)
            }
            LegacySelected::NamedBinding(index) => {
                let input = &self.named_inputs[index];
                (input.instance, &path[1..], Some(input.name))
            }
        };

        for (step, segment) in rest.iter().enumerate() {
            if matches!(current, Instance::Repeated(_) | Instance::DocumentSet(_)) {
                return None;
            }
            let Some(next) = current.field(segment) else {
                return Some(Vec::new());
            };
            if let Instance::Repeated(items) = next {
                if step + 1 != rest.len() {
                    return None;
                }
                if items.is_empty() {
                    return Some(Vec::new());
                }
                let shared_path = match named_prefix {
                    Some(_) => shared_path_from_strs(path),
                    None => shared_path_from_strs(rest),
                };
                return Some(self.extend_repeated_items(items, shared_path));
            }
            current = next;
        }

        match current {
            Instance::DocumentSet(_) => None,
            Instance::Repeated(items) => {
                if items.is_empty() {
                    return Some(Vec::new());
                }
                let shared_path = match named_prefix {
                    Some(_) => shared_path_from_strs(path),
                    None => shared_path_from_strs(rest),
                };
                Some(self.extend_repeated_items(items, shared_path))
            }
            _ => Some(vec![self.extend_one(ScopeFrame::plain(current))]),
        }
    }

    fn extend_repeated_items(
        &self,
        items: &'a [Instance],
        shared_path: Arc<[String]>,
    ) -> Vec<Self> {
        let mut output = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            output.push(self.extend_one(collection_frame(
                item,
                CollectionIdentity::Repeated {
                    path: Arc::clone(&shared_path),
                    index: index + 1,
                },
            )));
        }
        output
    }

    /// Appends source frames from one host-loaded dynamic document while
    /// retaining the exact driver context used to compute its path.
    pub(crate) fn walk_loaded_source<'b>(
        &'b self,
        source: &str,
        document: &'b Instance,
        tail: &[&str],
    ) -> Vec<ScopeContext<'b>>
    where
        'a: 'b,
    {
        let prefix = [source.to_string()];
        let mut acc = Vec::new();
        let mut output = Vec::new();
        walk_source_frames_into(document, tail, &prefix, &mut acc, false, &mut |extension| {
            let mut frames = Vec::with_capacity(self.frames.len() + extension.len());
            frames.extend(self.frames.iter().map(ScopeFrame::reborrow));
            frames.extend(extension.iter().cloned());
            output.push(ScopeContext {
                primary_source: self.primary_source,
                frames,
                named_inputs: self.named_inputs,
                execution: self.execution,
                dynamic_source_loader: self.dynamic_source_loader,
                filter_map: self.filter_map.clone(),
                invocation_counters: self.invocation_counters.clone(),
                json_projections: self.json_projections.clone(),
            });
        });
        output
    }

    /// Enumerates collection items with the engine's aggregate root-selection
    /// rules.
    ///
    /// A named path starts at the innermost frame that owns its first segment.
    /// An empty path starts at the innermost repeated or document-set frame.
    /// When no such frame exists the collection is empty; this operation never
    /// falls back to an unrelated ordinary frame.
    pub fn aggregate_items(&self, path: &[&str]) -> Vec<Self> {
        let base = match path.first() {
            Some(first) => self
                .frames
                .iter()
                .rev()
                .find(|frame| frame.instance.field(first).is_some()),
            None => self.frames.iter().rev().find(|frame| {
                matches!(
                    frame.instance,
                    Instance::Repeated(_) | Instance::DocumentSet(_)
                )
            }),
        };
        let mut acc = Vec::new();
        let mut output = Vec::new();
        if let Some(base) = base {
            let prefix = if path.is_empty()
                && base
                    .collection
                    .as_ref()
                    .is_some_and(CollectionIdentity::is_grouped)
            {
                base.collection
                    .as_ref()
                    .map(CollectionIdentity::path)
                    .unwrap_or_default()
            } else {
                &[]
            };
            walk_source_frames_into(base.instance, path, prefix, &mut acc, true, &mut |ext| {
                output.push(self.extend_slice(ext));
            });
        } else if let Some((name, rest)) = path.split_first()
            && let Some(input) = self.named_input(name)
        {
            let prefix = [(*name).to_string()];
            walk_source_frames_into(input, rest, &prefix, &mut acc, true, &mut |ext| {
                output.push(self.extend_slice(ext));
            });
        }

        output
    }

    /// Counts present repeated containers (`Instance::Repeated`) at `path`.
    /// An empty or non-empty array contributes 1; missing or null containers contribute 0.
    pub fn count_present_arrays(&self, path: &[&str]) -> i64 {
        if path.is_empty() {
            return i64::from(
                self.frames
                    .iter()
                    .rev()
                    .any(|frame| matches!(frame.instance, Instance::Repeated(_))),
            );
        }
        let mut cursor = 0usize;
        let mut matched_frame = false;
        let mut active_owner: Option<&Instance> = None;
        for frame in &self.frames {
            let Some(collection) = frame.collection.as_ref().map(CollectionIdentity::path) else {
                continue;
            };
            if collection.is_empty() || collection.len() >= path.len() {
                continue;
            }
            let matches_at = |offset: usize| {
                offset + collection.len() < path.len()
                    && collection
                        .iter()
                        .zip(&path[offset..])
                        .all(|(left, right)| left == right)
            };
            if matches_at(cursor) {
                cursor += collection.len();
                matched_frame = true;
                active_owner = Some(frame.instance);
            } else if collection.len() > cursor && matches_at(0) {
                cursor = collection.len();
                matched_frame = true;
                active_owner = Some(frame.instance);
            }
        }
        let (base, suffix) = if matched_frame {
            let Some(owner) = active_owner else {
                return 0;
            };
            (owner, &path[cursor..])
        } else if let Some(frame) = self
            .frames
            .iter()
            .rev()
            .find(|frame| frame.instance.field(path[0]).is_some())
        {
            (frame.instance, path)
        } else if let Some((name, rest)) = path.split_first()
            && let Some(input) = self.named_input(name)
        {
            return count_present_arrays_from(input, rest);
        } else {
            return 0;
        };
        count_present_arrays_from(base, suffix)
    }

    /// Enumerates collection-find candidates with the interpreter's strict
    /// root selection and repeated-only traversal semantics.
    ///
    /// Unlike aggregate traversal, a missing collection is an error and an
    /// empty path can start only at an active [`Instance::Repeated`] frame.
    /// Document sets remain ordinary values here; they are not expanded into
    /// document candidates.
    pub fn collection_find_items(&self, path: &[&str]) -> Result<Vec<Self>, SourcePathError> {
        let base = match path.first() {
            Some(first) => self
                .frames
                .iter()
                .rev()
                .find(|frame| frame.instance.field(first).is_some())
                .map(|frame| (frame.instance, path, Vec::new())),
            None => self
                .frames
                .iter()
                .rev()
                .find(|frame| matches!(frame.instance, Instance::Repeated(_)))
                .map(|frame| (frame.instance, path, Vec::new())),
        }
        .or_else(|| {
            let (name, rest) = path.split_first()?;
            self.named_input(name)
                .map(|input| (input, rest, vec![(*name).to_string()]))
        })
        .ok_or_else(|| SourcePathError::MissingCollection {
            path: path.iter().map(|segment| (*segment).to_string()).collect(),
        })?;

        let mut acc = Vec::new();
        let mut output = Vec::new();
        visit_collection_find_frames(base.0, base.1, &base.2, 0, &mut acc, &mut |extension| {
            output.push(self.extend_slice(extension))
        });
        Ok(output)
    }

    /// Reads a direct aggregate value path from only the current terminal
    /// frame. Missing and structural values reduce as `Null`; enclosing frames
    /// are never consulted.
    pub fn aggregate_current_scalar(&self, path: &[&str]) -> Value {
        self.frames
            .last()
            .and_then(|frame| direct_scalar(frame.instance, path))
            .cloned()
            .unwrap_or(Value::Null)
    }

    /// Scans one resolved repeated collection in source order.
    /// Repeated ancestors are flattened left-to-right, while row fields never
    /// fall back to an enclosing source frame.
    pub fn lookup(
        &self,
        collection: &[&str],
        key: &[&str],
        needle: &Value,
        value: &[&str],
    ) -> Result<Value, SourcePathError> {
        if let Some((first, rest)) = collection.split_first() {
            for frame in self.frames.iter().rev() {
                let Some(base) = frame.instance.field(first) else {
                    continue;
                };
                return Ok(find_lookup_match(base, rest, key, needle, value).unwrap_or(Value::Null));
            }
            if let Some(input) = self.named_input(first) {
                return Ok(
                    find_lookup_match(input, rest, key, needle, value).unwrap_or(Value::Null)
                );
            }
        } else if let Some(Instance::Repeated(items)) = self
            .frames
            .iter()
            .rev()
            .map(|frame| frame.instance)
            .find(|instance| matches!(instance, Instance::Repeated(_)))
        {
            return Ok(items
                .iter()
                .find_map(|item| {
                    direct_scalar(item, key)
                        .is_some_and(|candidate| candidate == needle)
                        .then(|| direct_scalar(item, value).cloned().unwrap_or(Value::Null))
                })
                .unwrap_or(Value::Null));
        }
        Err(SourcePathError::MissingCollection {
            path: collection
                .iter()
                .map(|segment| (*segment).to_string())
                .collect(),
        })
    }

    fn extend_one(&self, frame: ScopeFrame<'a>) -> Self {
        let mut frames = Vec::with_capacity(self.frames.len() + 1);
        frames.extend(self.frames.iter().cloned());
        frames.push(frame);
        Self {
            primary_source: self.primary_source,
            frames,
            named_inputs: self.named_inputs,
            execution: self.execution,
            dynamic_source_loader: self.dynamic_source_loader,
            filter_map: self.filter_map.clone(),
            invocation_counters: self.invocation_counters.clone(),
            json_projections: self.json_projections.clone(),
        }
    }

    fn extend_slice(&self, extension: &[ScopeFrame<'a>]) -> Self {
        let mut frames = Vec::with_capacity(self.frames.len() + extension.len());
        frames.extend(self.frames.iter().cloned());
        frames.extend(extension.iter().cloned());
        Self {
            primary_source: self.primary_source,
            frames,
            named_inputs: self.named_inputs,
            execution: self.execution,
            dynamic_source_loader: self.dynamic_source_loader,
            filter_map: self.filter_map.clone(),
            invocation_counters: self.invocation_counters.clone(),
            json_projections: self.json_projections.clone(),
        }
    }
}

fn find_lookup_match(
    current: &Instance,
    path: &[&str],
    key: &[&str],
    needle: &Value,
    value: &[&str],
) -> Option<Value> {
    if let Instance::Repeated(items) = current {
        if path.is_empty() {
            for item in items {
                if direct_scalar(item, key).is_some_and(|candidate| candidate == needle) {
                    return Some(direct_scalar(item, value).cloned().unwrap_or(Value::Null));
                }
            }
        } else {
            for item in items {
                if let Some(found) = find_lookup_match(item, path, key, needle, value) {
                    return Some(found);
                }
            }
        }
        return None;
    }
    if let Some((first, rest)) = path.split_first()
        && let Some(next) = current.field(first)
    {
        return find_lookup_match(next, rest, key, needle, value);
    }
    None
}

fn count_present_arrays_from(current: &Instance, path: &[&str]) -> i64 {
    let Some((segment, rest)) = path.split_first() else {
        return i64::from(matches!(current, Instance::Repeated(_)));
    };
    match current {
        Instance::Repeated(items) => items
            .iter()
            .map(|item| count_present_arrays_from(item, path))
            .sum(),
        Instance::DocumentSet(documents) => documents
            .iter()
            .map(|doc| count_present_arrays_from(doc.value(), path))
            .sum(),
        Instance::Group(_) => match current.field(segment) {
            Some(next) if rest.is_empty() => i64::from(matches!(next, Instance::Repeated(_))),
            Some(next) => count_present_arrays_from(next, rest),
            None => 0,
        },
        Instance::Scalar(_) | Instance::MappedSequence(_) => 0,
    }
}

fn walk_source_frames_into<'a>(
    base: &'a Instance,
    path: &[&str],
    prefix: &[String],
    acc: &mut Vec<ScopeFrame<'a>>,
    skip_null_containers: bool,
    emit: &mut impl FnMut(&[ScopeFrame<'a>]),
) {
    if !path.is_empty()
        && let Instance::Repeated(items) = base
    {
        if items.is_empty() {
            return;
        }
        let shared = shared_path_from_strings(prefix);
        for (index, item) in items.iter().enumerate() {
            acc.push(collection_frame(
                item,
                CollectionIdentity::Repeated {
                    path: Arc::clone(&shared),
                    index: index + 1,
                },
            ));
            walk_source_frames_into(item, path, prefix, acc, skip_null_containers, emit);
            acc.pop();
        }
        return;
    }

    match path.split_first() {
        None => match base {
            Instance::DocumentSet(documents) => {
                if documents.is_empty() {
                    return;
                }
                let shared = shared_path_from_strings(prefix);
                for (index, document) in documents.iter().enumerate() {
                    acc.push(document_frame(
                        document.value(),
                        CollectionIdentity::Document {
                            path: Arc::clone(&shared),
                            index: index + 1,
                        },
                        document.source_path(),
                    ));
                    emit(acc);
                    acc.pop();
                }
            }
            Instance::Repeated(items) => {
                if items.is_empty() {
                    return;
                }
                let shared = shared_path_from_strings(prefix);
                for (index, item) in items.iter().enumerate() {
                    acc.push(collection_frame(
                        item,
                        CollectionIdentity::Repeated {
                            path: Arc::clone(&shared),
                            index: index + 1,
                        },
                    ));
                    emit(acc);
                    acc.pop();
                }
            }
            _ => {
                acc.push(ScopeFrame::plain(base));
                emit(acc);
                acc.pop();
            }
        },
        Some((segment, rest)) => {
            if let Instance::DocumentSet(documents) = base {
                if documents.is_empty() {
                    return;
                }
                let shared = shared_path_from_strings(prefix);
                for (index, document) in documents.iter().enumerate() {
                    acc.push(document_frame(
                        document.value(),
                        CollectionIdentity::Document {
                            path: Arc::clone(&shared),
                            index: index + 1,
                        },
                        document.source_path(),
                    ));
                    walk_source_frames_into(
                        document.value(),
                        path,
                        prefix,
                        acc,
                        skip_null_containers,
                        emit,
                    );
                    acc.pop();
                }
                return;
            }

            let Some(child) = base.field(segment) else {
                return;
            };
            if skip_null_containers
                && matches!(child, Instance::Scalar(Value::Null | Value::JsonNull(_)))
            {
                return;
            }
            let mut collection_path = Vec::with_capacity(prefix.len() + 1);
            collection_path.extend(prefix.iter().cloned());
            collection_path.push((*segment).to_string());
            match child {
                Instance::Repeated(items) => {
                    if items.is_empty() {
                        return;
                    }
                    let shared: Arc<[String]> = Arc::from(collection_path.as_slice());
                    for (index, item) in items.iter().enumerate() {
                        acc.push(collection_frame(
                            item,
                            CollectionIdentity::Repeated {
                                path: Arc::clone(&shared),
                                index: index + 1,
                            },
                        ));
                        if rest.is_empty() {
                            emit(acc);
                        } else {
                            walk_source_frames_into(
                                item,
                                rest,
                                &collection_path,
                                acc,
                                skip_null_containers,
                                emit,
                            );
                        }
                        acc.pop();
                    }
                }
                other => walk_source_frames_into(
                    other,
                    rest,
                    &collection_path,
                    acc,
                    skip_null_containers,
                    emit,
                ),
            }
        }
    }
}

fn visit_collection_find_frames<'a>(
    current: &'a Instance,
    path: &[&str],
    prefix: &[String],
    consumed: usize,
    acc: &mut Vec<ScopeFrame<'a>>,
    emit: &mut impl FnMut(&[ScopeFrame<'a>]),
) {
    if let Instance::Repeated(items) = current {
        if items.is_empty() {
            return;
        }
        let mut collection_path = Vec::with_capacity(prefix.len() + consumed);
        collection_path.extend(prefix.iter().cloned());
        collection_path.extend(
            path[..consumed]
                .iter()
                .map(|segment| (*segment).to_string()),
        );
        let shared: Arc<[String]> = Arc::from(collection_path);
        for (index, item) in items.iter().enumerate() {
            acc.push(collection_frame(
                item,
                CollectionIdentity::Repeated {
                    path: Arc::clone(&shared),
                    index: index + 1,
                },
            ));
            visit_collection_find_frames(item, path, prefix, consumed, acc, emit);
            acc.pop();
        }
        return;
    }

    if let Some(segment) = path.get(consumed) {
        if let Some(next) = current.field(segment) {
            visit_collection_find_frames(next, path, prefix, consumed + 1, acc, emit);
        }
        return;
    }

    emit(acc);
}

fn direct_scalar<'a>(source: &'a Instance, path: &[&str]) -> Option<&'a Value> {
    let mut current = source;
    for segment in path {
        current = current.field(segment)?;
    }
    current.as_scalar()
}

// Internal witnesses are produced by this traversal, never reconstructed
// from a requested name, a second walk, or source pointer equality.
#[derive(Clone, Copy)]
pub(super) enum LegacySelected {
    Frame(usize),
    NamedBinding(usize),
}

pub(super) trait LegacyWalkObserver<'a> {
    type Error;
    type Output;
    fn selected(&mut self, selected: LegacySelected, prefix_len: usize) -> Result<(), Self::Error>;
    fn enter(&mut self, instance: &'a Instance, depth: usize) -> Result<(), Self::Error>;
    fn field_consumed(
        &mut self,
        parent: &'a Instance,
        child: &'a Instance,
        segment: &str,
    ) -> Result<(), Self::Error>;
    fn reserve(&mut self) -> Result<(), Self::Error>;
    fn stack_capacity(&self) -> usize;
    fn output_capacity(&self) -> usize;
    fn path_copy(&mut self, path: &[String], segment: Option<&str>) -> Result<(), Self::Error>;
    fn path_drop(&mut self, segments: usize);
    fn frame_push(
        &mut self,
        acc: &[ScopeFrame<'a>],
        path: Option<&[String]>,
    ) -> Result<(), Self::Error>;
    fn frame_drop(&mut self, path: Option<&[String]>);
    fn publish(
        &mut self,
        acc: &[ScopeFrame<'a>],
        terminal: &'a Instance,
        terminal_path: &[String],
    ) -> Result<Self::Output, Self::Error>;
}

struct LegacyNoop<'c, 'a> {
    context: &'c ScopeContext<'a>,
}
impl<'a> LegacyWalkObserver<'a> for LegacyNoop<'_, 'a> {
    type Error = std::convert::Infallible;
    type Output = ScopeContext<'a>;
    fn selected(&mut self, _: LegacySelected, _: usize) -> Result<(), Self::Error> {
        Ok(())
    }
    fn enter(&mut self, _: &'a Instance, _: usize) -> Result<(), Self::Error> {
        Ok(())
    }
    fn field_consumed(
        &mut self,
        _: &'a Instance,
        _: &'a Instance,
        _: &str,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    fn reserve(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn stack_capacity(&self) -> usize {
        0
    }
    fn output_capacity(&self) -> usize {
        0
    }
    fn path_copy(&mut self, _: &[String], _: Option<&str>) -> Result<(), Self::Error> {
        Ok(())
    }
    fn path_drop(&mut self, _: usize) {}
    fn frame_push(
        &mut self,
        _: &[ScopeFrame<'a>],
        _: Option<&[String]>,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    fn frame_drop(&mut self, _: Option<&[String]>) {}
    fn publish(
        &mut self,
        acc: &[ScopeFrame<'a>],
        _: &'a Instance,
        _: &[String],
    ) -> Result<Self::Output, Self::Error> {
        Ok(self.context.extend_slice(acc))
    }
}

/// The literal legacy selector decision, without walking or allocating. Paired
/// callers use this same decision to admit the complete canonical suffix first.
pub(super) fn legacy_source_selection(
    context: &ScopeContext<'_>,
    path: &[&str],
) -> Option<LegacySelected> {
    context
        .frames
        .iter()
        .enumerate()
        .rev()
        .find(|(_, frame)| match path.first() {
            Some(first) => frame.instance.field(first).is_some(),
            None => true,
        })
        .map(|(index, _)| LegacySelected::Frame(index))
        .or_else(|| {
            path.first().and_then(|name| {
                context
                    .named_inputs
                    .iter()
                    .position(|input| input.name == *name)
                    .map(LegacySelected::NamedBinding)
            })
        })
        .or_else(|| {
            context
                .frames
                .len()
                .checked_sub(1)
                .map(LegacySelected::Frame)
        })
}

pub(super) fn walk_source_observed<'a, O: LegacyWalkObserver<'a>>(
    context: &ScopeContext<'a>,
    path: &[&str],
    observer: &mut O,
) -> Result<Vec<O::Output>, O::Error> {
    let selected = legacy_source_selection(context, path);
    walk_source_observed_selected(context, path, selected, observer)
}

/// Uses the already selected immutable frame/binding; no second selector or
/// source walk can disagree with the paired caller's admission decision.
pub(super) fn walk_source_observed_selected<'a, O: LegacyWalkObserver<'a>>(
    context: &ScopeContext<'a>,
    path: &[&str],
    selected: Option<LegacySelected>,
    observer: &mut O,
) -> Result<Vec<O::Output>, O::Error> {
    #[cfg(test)]
    super::basic::record_walk_entry();
    let selected = if let Some(LegacySelected::Frame(index)) = selected {
        let base = &context.frames[index];
        let prefix = if path.is_empty()
            && base
                .collection
                .as_ref()
                .is_some_and(CollectionIdentity::is_grouped)
        {
            base.collection
                .as_ref()
                .map(CollectionIdentity::path)
                .unwrap_or_default()
        } else {
            &[]
        };
        observer.selected(LegacySelected::Frame(index), prefix.len())?;
        Some((base.instance, path, prefix, None))
    } else if let Some(LegacySelected::NamedBinding(index)) = selected {
        let input = &context.named_inputs[index];
        let rest = &path[1..];
        observer.selected(LegacySelected::NamedBinding(index), 1)?;
        Some((input.instance, rest, &[][..], Some(input.name)))
    } else {
        None
    };
    let Some((instance, path, prefix, named_prefix)) = selected else {
        return Ok(Vec::new());
    };
    observer.reserve()?;
    let mut acc = Vec::with_capacity(observer.stack_capacity());
    let mut output = Vec::with_capacity(observer.output_capacity());
    if let Some(name) = named_prefix {
        observer.path_copy(&[], Some(name))?;
        let owned_prefix = vec![name.to_string()];
        observed_source_frames(
            instance,
            path,
            &owned_prefix,
            &mut acc,
            &mut output,
            observer,
            0,
        )?;
        drop(owned_prefix);
        observer.path_drop(1);
    } else {
        observed_source_frames(instance, path, prefix, &mut acc, &mut output, observer, 0)?;
    }
    Ok(output)
}

fn observed_source_frames<'a, O: LegacyWalkObserver<'a>>(
    base: &'a Instance,
    path: &[&str],
    prefix: &[String],
    acc: &mut Vec<ScopeFrame<'a>>,
    output: &mut Vec<O::Output>,
    observer: &mut O,
    depth: usize,
) -> Result<(), O::Error> {
    observer.enter(base, depth)?;
    if !path.is_empty()
        && let Instance::Repeated(items) = base
    {
        if !items.is_empty() {
            let shared = shared_path_from_strings(prefix);
            for (index, item) in items.iter().enumerate() {
                observer.frame_push(acc, Some(prefix))?;
                acc.push(collection_frame(
                    item,
                    CollectionIdentity::Repeated {
                        path: Arc::clone(&shared),
                        index: index + 1,
                    },
                ));
                observed_source_frames(item, path, prefix, acc, output, observer, depth + 1)?;
                drop(acc.pop());
                observer.frame_drop(Some(prefix));
            }
        }
        return Ok(());
    }
    match path.split_first() {
        None => match base {
            Instance::DocumentSet(documents) => {
                if !documents.is_empty() {
                    let shared = shared_path_from_strings(prefix);
                    for (index, document) in documents.iter().enumerate() {
                        observer.frame_push(acc, Some(prefix))?;
                        acc.push(document_frame(
                            document.value(),
                            CollectionIdentity::Document {
                                path: Arc::clone(&shared),
                                index: index + 1,
                            },
                            document.source_path(),
                        ));
                        output.push(observer.publish(acc, document.value(), prefix)?);
                        drop(acc.pop());
                        observer.frame_drop(Some(prefix));
                    }
                }
            }
            Instance::Repeated(items) => {
                if !items.is_empty() {
                    let shared = shared_path_from_strings(prefix);
                    for (index, item) in items.iter().enumerate() {
                        observer.frame_push(acc, Some(prefix))?;
                        acc.push(collection_frame(
                            item,
                            CollectionIdentity::Repeated {
                                path: Arc::clone(&shared),
                                index: index + 1,
                            },
                        ));
                        output.push(observer.publish(acc, item, prefix)?);
                        drop(acc.pop());
                        observer.frame_drop(Some(prefix));
                    }
                }
            }
            _ => {
                observer.frame_push(acc, None)?;
                acc.push(ScopeFrame::plain(base));
                output.push(observer.publish(acc, base, prefix)?);
                drop(acc.pop());
                observer.frame_drop(None);
            }
        },
        Some((segment, rest)) => {
            if let Instance::DocumentSet(documents) = base {
                if !documents.is_empty() {
                    let shared = shared_path_from_strings(prefix);
                    for (index, document) in documents.iter().enumerate() {
                        observer.frame_push(acc, Some(prefix))?;
                        acc.push(document_frame(
                            document.value(),
                            CollectionIdentity::Document {
                                path: Arc::clone(&shared),
                                index: index + 1,
                            },
                            document.source_path(),
                        ));
                        observed_source_frames(
                            document.value(),
                            path,
                            prefix,
                            acc,
                            output,
                            observer,
                            depth + 1,
                        )?;
                        drop(acc.pop());
                        observer.frame_drop(Some(prefix));
                    }
                }
                return Ok(());
            }
            observer.path_copy(prefix, Some(segment))?;
            let mut collection_path = Vec::with_capacity(prefix.len() + 1);
            collection_path.extend(prefix.iter().cloned());
            collection_path.push((*segment).to_string());
            let selected_child = base.field(segment);
            if let Some(child) = selected_child {
                observer.field_consumed(base, child, segment)?;
            }
            match selected_child {
                None => {}
                Some(Instance::Repeated(items)) => {
                    if !items.is_empty() {
                        let shared: Arc<[String]> = Arc::from(collection_path.as_slice());
                        for (index, item) in items.iter().enumerate() {
                            observer.frame_push(acc, Some(&collection_path))?;
                            acc.push(collection_frame(
                                item,
                                CollectionIdentity::Repeated {
                                    path: Arc::clone(&shared),
                                    index: index + 1,
                                },
                            ));
                            if rest.is_empty() {
                                output.push(observer.publish(acc, item, &collection_path)?);
                            } else {
                                observed_source_frames(
                                    item,
                                    rest,
                                    &collection_path,
                                    acc,
                                    output,
                                    observer,
                                    depth + 1,
                                )?;
                            }
                            drop(acc.pop());
                            observer.frame_drop(Some(&collection_path));
                        }
                    }
                }
                Some(other) => observed_source_frames(
                    other,
                    rest,
                    &collection_path,
                    acc,
                    output,
                    observer,
                    depth + 1,
                )?,
            }
            let segments = collection_path.len();
            drop(collection_path);
            observer.path_drop(segments);
        }
    }
    Ok(())
}

pub(super) trait OwnedWalkObserver<'a> {
    type Error: From<super::OwnedSourceError>;
    type Output;
    fn selected(
        &mut self,
        key: super::OwnedOwnerKey,
        base: &'a Instance,
        identity: bool,
    ) -> Result<bool, Self::Error>;
    fn field_consumed(
        &mut self,
        parent: &'a Instance,
        child: &'a Instance,
        segment: &str,
    ) -> Result<(), Self::Error>;
    fn copy_frames(&mut self, frames: &[super::OwnedSourceFrame<'a>]) -> Result<(), Self::Error>;
    fn push_frame(&mut self, path: &[&str]) -> Result<(), Self::Error>;
    fn publish(
        &mut self,
        context: super::OwnedScopeContext<'a>,
        terminal: &'a Instance,
        path: &[&str],
        identity: bool,
    ) -> Result<Self::Output, Self::Error>;
}
struct OwnedNoop;
impl<'a> OwnedWalkObserver<'a> for OwnedNoop {
    type Error = super::OwnedSourceError;
    type Output = super::OwnedScopeContext<'a>;
    fn selected(
        &mut self,
        _: super::OwnedOwnerKey,
        _: &'a Instance,
        _: bool,
    ) -> Result<bool, Self::Error> {
        Ok(true)
    }
    fn field_consumed(
        &mut self,
        _: &'a Instance,
        _: &'a Instance,
        _: &str,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    fn copy_frames(&mut self, _: &[super::OwnedSourceFrame<'a>]) -> Result<(), Self::Error> {
        Ok(())
    }
    fn push_frame(&mut self, _: &[&str]) -> Result<(), Self::Error> {
        Ok(())
    }
    fn publish(
        &mut self,
        context: super::OwnedScopeContext<'a>,
        _: &'a Instance,
        _: &[&str],
        _: bool,
    ) -> Result<Self::Output, Self::Error> {
        Ok(context)
    }
}

// One cursor per active repeated ancestor; never enqueue all source items.
enum OwnedWalkTask<'a> {
    Visit {
        instance: &'a Instance,
        consumed: usize,
        restore: usize,
    },
    Repeated {
        items: &'a [Instance],
        consumed: usize,
        next: usize,
        restore: usize,
    },
}

impl<'a> super::OwnedScopeContext<'a> {
    /// Walks an exact static source owner with canonical endpoint-relative paths.
    /// Every repeated boundary records its actual item and one-based position.
    pub fn walk_owned_source(
        &self,
        owner: super::SourceOwnerRef<'_>,
        path: &[&str],
    ) -> Result<Vec<Self>, super::OwnedSourceError> {
        self.walk_owned_source_observed(owner, path, &mut OwnedNoop)
    }

    pub(super) fn walk_owned_source_observed<O: OwnedWalkObserver<'a>>(
        &self,
        owner: super::SourceOwnerRef<'_>,
        path: &[&str],
        observer: &mut O,
    ) -> Result<Vec<O::Output>, O::Error> {
        use super::{OwnedSourceError, OwnedSourceLimitKind};

        #[cfg(test)]
        super::basic::record_walk_entry();
        let mut budget = self.query_budget(owner, path, None)?;
        let (key, root) = self.resolve_owned_owner(owner)?;
        let base = self.owned_base(key, path);
        let identity = base.is_some_and(|frame| {
            frame.collection.len() == path.len() && frame.kind == super::OwnedOccurrenceKind::Item
        });
        let selected = base.map_or(root, |frame| frame.instance);
        if !observer.selected(key, selected, identity)? {
            return Ok(Vec::new());
        }
        if identity {
            super::owned_charge(
                OwnedSourceLimitKind::WalkContexts,
                0,
                1,
                self.registry.limits.max_walk_contexts,
            )?;
            budget.slots.charge(1)?;
            observer.copy_frames(&self.frames)?;
            let copied = Self {
                registry: std::sync::Arc::clone(&self.registry),
                frames: self.copy_owned_frames(&self.frames, &mut budget)?,
            };
            return Ok(vec![observer.publish(copied, selected, path, true)?]);
        }
        let (instance, consumed) =
            base.map_or((root, 0), |frame| (frame.instance, frame.collection.len()));
        observer.copy_frames(&self.frames)?;
        let mut frames = self.copy_owned_frames(&self.frames, &mut budget)?;
        budget.slots.charge(1)?; // Current task reservation, retained through the walk.
        budget.slots.charge(1)?; // Initial pending Visit cursor.
        let mut pending = vec![OwnedWalkTask::Visit {
            instance,
            consumed,
            restore: frames.len(),
        }];
        let mut output = Vec::new();
        while let Some(task) = pending.pop() {
            budget.slots.release(1)?;
            match task {
                OwnedWalkTask::Repeated {
                    items,
                    consumed,
                    next,
                    restore,
                } => {
                    for frame in &frames[restore..] {
                        budget.slots.release(1)?;
                        budget.slots.release(frame.collection.len())?;
                    }
                    frames.truncate(restore);
                    let Some(item) = items.get(next) else {
                        continue;
                    };
                    let index = next.checked_add(1).ok_or(
                        OwnedSourceError::MetadataArithmeticOverflow {
                            kind: OwnedSourceLimitKind::WalkContexts,
                        },
                    )?;
                    super::owned_charge(
                        OwnedSourceLimitKind::Frames,
                        frames.len(),
                        1,
                        self.registry.limits.max_active_frames,
                    )?;
                    budget.slots.charge(1)?;
                    budget.slots.charge(consumed)?;
                    budget.borrowed_path(&path[..consumed])?;
                    observer.push_frame(&path[..consumed])?;
                    frames.push(super::OwnedSourceFrame {
                        owner: key,
                        collection: super::owned_string_path(&path[..consumed]),
                        instance: item,
                        index,
                        kind: super::OwnedOccurrenceKind::Item,
                    });
                    budget.slots.charge(2)?;
                    pending.push(OwnedWalkTask::Repeated {
                        items,
                        consumed,
                        next: index,
                        restore,
                    });
                    pending.push(OwnedWalkTask::Visit {
                        instance: item,
                        consumed,
                        restore: frames.len(),
                    });
                }
                OwnedWalkTask::Visit {
                    mut instance,
                    mut consumed,
                    restore,
                } => {
                    for frame in &frames[restore..] {
                        budget.slots.release(1)?;
                        budget.slots.release(frame.collection.len())?;
                    }
                    frames.truncate(restore);
                    loop {
                        match instance {
                            Instance::Scalar(Value::Null | Value::JsonNull(_)) => break,
                            Instance::Repeated(items) => {
                                budget.slots.charge(1)?;
                                pending.push(OwnedWalkTask::Repeated {
                                    items,
                                    consumed,
                                    next: 0,
                                    restore: frames.len(),
                                });
                                break;
                            }
                            Instance::DocumentSet(_) | Instance::MappedSequence(_) => {
                                return Err(OwnedSourceError::UnsupportedSourceKind {
                                    owner: self.owned_identity(key),
                                    path: super::owned_string_path(path),
                                    found: super::owned_instance_kind(instance),
                                }
                                .into());
                            }
                            _ => {}
                        }
                        if consumed == path.len() {
                            super::owned_charge(
                                OwnedSourceLimitKind::WalkContexts,
                                output.len(),
                                1,
                                self.registry.limits.max_walk_contexts,
                            )?;
                            budget.slots.charge(1)?;
                            observer.copy_frames(&frames)?;
                            let copied = Self {
                                registry: std::sync::Arc::clone(&self.registry),
                                frames: self.copy_owned_frames(&frames, &mut budget)?,
                            };
                            output.push(observer.publish(copied, instance, path, false)?);
                            break;
                        }
                        match instance {
                            Instance::Group(_) => {
                                let Some(next) = instance.field(path[consumed]) else {
                                    break;
                                };
                                observer.field_consumed(instance, next, path[consumed])?;
                                instance = next;
                                consumed += 1;
                            }
                            _ => {
                                return Err(OwnedSourceError::Traversal {
                                    owner: self.owned_identity(key),
                                    source: SourcePathError::CannotTraverse {
                                        path: super::owned_string_path(path),
                                        segment: consumed,
                                        found: super::owned_instance_kind(instance),
                                    },
                                }
                                .into());
                            }
                        }
                    }
                }
            }
        }
        Ok(output)
    }
}
