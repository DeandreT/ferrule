use std::collections::HashSet;

use functions::{AdjacencyTreeError, AdjacencyTreeSpec, build_adjacency_tree};
use ir::Instance;
use mapping::{AdjacencyTreePlan, NodeId, OwnedAdjacencyTreePlan};

use super::EngineError;
use super::eval_expr::{EvalProgram, eval_expr};
use super::resolve::repeated;
use super::sequence::{MAX_GENERATED_SEQUENCE_ITEMS, MAX_RECURSIVE_SEQUENCE_DEPTH};
use super::source_iteration::PositionFrame;

/// The optional root expression, evaluated once in the receiving context.
struct RootExpression<'p, 'c> {
    program: EvalProgram<'p>,
    node: Option<NodeId>,
    context: &'c [&'c Instance],
    positions: &'c [PositionFrame],
}

fn map_error(error: AdjacencyTreeError) -> EngineError {
    match error {
        AdjacencyTreeError::TooLarge { max } => EngineError::AdjacencyTreeTooLarge { max },
        AdjacencyTreeError::DuplicateKey { key } => EngineError::DuplicateAdjacencyKey(key),
        AdjacencyTreeError::InvalidRoot { found } => EngineError::InvalidAdjacencyRoot { found },
        AdjacencyTreeError::RootCount { count } => EngineError::AdjacencyRootCount { count },
        AdjacencyTreeError::Depth { limit } => EngineError::AdjacencyTreeDepth { limit },
        AdjacencyTreeError::Cycle { key } => EngineError::AdjacencyCycle(key),
        AdjacencyTreeError::InvalidField { role, path, found } => {
            EngineError::InvalidAdjacencyField { role, path, found }
        }
    }
}

pub(super) fn construct(
    program: EvalProgram<'_>,
    plan: &AdjacencyTreePlan,
    context: &[&Instance],
    positions: &[PositionFrame],
) -> Result<Instance, EngineError> {
    let collection = repeated(context, plan.collection())
        .ok_or_else(|| EngineError::MissingAdjacencyCollection(plan.collection().join("/")))?;
    build(
        collection,
        AdjacencyTreeSpec {
            key: plan.key(),
            parent: plan.parent(),
            target_key: plan.target_key(),
            target_children: plan.target_children(),
        },
        RootExpression {
            program,
            node: plan.root(),
            context,
            positions,
        },
    )
}

/// Builds from the exact owner's rows in the receiving owned context. An
/// active same-owner frame pins its prefix; otherwise the endpoint root is
/// used. Other owners and legacy frames never supply rows, and the root
/// expression keeps the receiving context.
pub(super) fn construct_owned(
    program: EvalProgram<'_>,
    plan: &OwnedAdjacencyTreePlan,
    state: &crate::owned_context::OwnedContext<'_>,
    context: &[&Instance],
    positions: &[PositionFrame],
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
            position_offset: positions.len(),
            strict_collection: true,
        },
        &budget,
        false,
    )
    .map_err(access)?;
    let rows = selected
        .extensions
        .iter()
        .filter_map(|extension| extension.extension.instances.last().copied())
        .collect::<Vec<_>>();
    build(
        rows,
        AdjacencyTreeSpec {
            key: plan.key(),
            parent: plan.parent(),
            target_key: plan.target_key(),
            target_children: plan.target_children(),
        },
        RootExpression {
            program,
            node: plan.root(),
            context,
            positions,
        },
    )
}

/// Shared by legacy and owned rows: source order, limits and error precedence
/// (rows, then root, then root count and recursion) are identical.
fn build<'a, I>(
    collection: I,
    fields: AdjacencyTreeSpec<'_, String>,
    root: RootExpression<'_, '_>,
) -> Result<Instance, EngineError>
where
    I: IntoIterator<Item = &'a Instance>,
    I::IntoIter: ExactSizeIterator,
{
    build_adjacency_tree(
        collection,
        &fields,
        MAX_GENERATED_SEQUENCE_ITEMS,
        MAX_RECURSIVE_SEQUENCE_DEPTH,
        || {
            root.node
                .map(|node| {
                    let mut in_progress = HashSet::<NodeId>::new();
                    eval_expr(
                        root.program,
                        node,
                        root.context,
                        root.positions,
                        &mut in_progress,
                    )
                })
                .transpose()
        },
        map_error,
    )
}
