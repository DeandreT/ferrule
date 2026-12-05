use functions::{PathHierarchyError, PathHierarchyOutputFields, build_path_hierarchy};
use ir::Instance;
use mapping::{OwnedPathHierarchyPlan, PathHierarchyPlan};

use crate::EngineError;
use crate::source_iteration::walk;

fn map_error(error: PathHierarchyError) -> EngineError {
    match error {
        PathHierarchyError::ValueType { found } => EngineError::PathHierarchyValueType { found },
        PathHierarchyError::Depth { limit } => EngineError::PathHierarchyDepth { limit },
        PathHierarchyError::TooLarge { max } => EngineError::PathHierarchyTooLarge { max },
        PathHierarchyError::RootCount { count } => EngineError::PathHierarchyRootCount { count },
    }
}

pub(super) fn build(
    plan: &PathHierarchyPlan,
    context: &[&Instance],
) -> Result<Instance, EngineError> {
    let base = context
        .iter()
        .rev()
        .find(|frame| {
            plan.collection()
                .first()
                .is_none_or(|first| frame.field(first).is_some())
        })
        .copied()
        .or_else(|| context.last().copied());
    let items = base
        .into_iter()
        .flat_map(|base| walk(base, plan.collection(), &[], &[], &[]))
        .filter_map(|extension| extension.instances.last().copied());
    build_path_hierarchy(
        items,
        plan.separator(),
        PathHierarchyOutputFields {
            directories: plan.directories(),
            files: plan.files(),
            name: plan.name(),
        },
    )
    .map_err(map_error)
}

/// Builds from the exact owner's collection in the receiving owned context.
/// An active same-owner frame pins its prefix; otherwise the endpoint root is
/// used. Other owners and legacy frames never supply the collection.
pub(super) fn build_owned(
    plan: &OwnedPathHierarchyPlan,
    state: &crate::owned_context::OwnedContext<'_>,
    position_offset: usize,
    scope: &mapping::SourceScopeLocation,
) -> Result<Instance, EngineError> {
    use crate::source_iteration::{ObservedWalkRequest, select_observed};
    let access = |source| match source {
        crate::OwnedSourceError::UnsupportedSourceDomain { found } => {
            EngineError::UnsupportedOwnedContext {
                node: None,
                function: None,
                scope: Some(scope.clone()),
                context: if found == "a document set" {
                    crate::OwnedCapabilityContext::Document
                } else {
                    crate::OwnedCapabilityContext::GeneratedItem
                },
            }
        }
        source => EngineError::OwnedSourceAccess {
            node: None,
            scope: Some(Box::new(scope.clone())),
            source,
        },
    };
    let (owner, base, prefix, tail, budget) = state.select(plan.collection()).map_err(access)?;
    let selected = select_observed(
        ObservedWalkRequest {
            base,
            path: tail,
            raw_prefix: prefix,
            canonical_prefix: prefix,
            owner: Some(owner),
            context: state,
            position_offset,
            strict_collection: true,
        },
        &budget,
        false,
    )
    .map_err(access)?;
    build_path_hierarchy(
        selected
            .extensions
            .iter()
            .filter_map(|extension| extension.extension.instances.last().copied()),
        plan.separator(),
        PathHierarchyOutputFields {
            directories: plan.directories(),
            files: plan.files(),
            name: plan.name(),
        },
    )
    .map_err(map_error)
}
