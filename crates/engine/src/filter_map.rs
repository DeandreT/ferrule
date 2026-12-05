use std::collections::HashSet;

pub use functions::{
    FilterMapBoundaryKind, FilterMapBudgetKind, FilterMapLimitError, FilterMapLimits,
    FilterMapPhase, MAX_FILTER_MAP_SOURCE_ITEMS, MAX_FILTER_MAP_WORK,
};
use functions::{
    FilterMapBudgetError, FilterMapBudgetState, FilterMapValueError, filter_map_range_len,
    require_filter_map_value, run_filter_map_stages,
};
use ir::{Instance, ScalarType, Value};
use mapping::{FilterMapV1, FunctionId, NodeId, SequenceExpr};

use crate::eval_expr::EvalProgram;
use crate::sequence::{MAX_GENERATED_SEQUENCE_ITEMS, eval_sequence_arg, sequence_integer};
use crate::source_iteration::PositionFrame;
use crate::{EngineError, user_function};

/// Exact pre-work or failure boundary in one descriptor invocation. Function
/// and node IDs remain qualified, and source_position is never the dense index.
pub type FilterMapBoundary = functions::FilterMapBoundary<FunctionId>;

/// A synchronous run-owned checker. It is consulted before charged work and
/// source reservation/allocation; it does not interrupt a builtin in progress.
pub trait FilterMapCancellation {
    fn is_cancelled(&self, boundary: &FilterMapBoundary) -> bool;
}

// Synchronous borrowed observations exist only in engine unit-test builds.
// SourceVectorConstruction is a code-point marker, not allocator telemetry.
#[cfg(test)]
pub(crate) enum FilterMapTestObservation<'a> {
    ReservationRequested {
        boundary: FilterMapBoundary,
        requested: u128,
        counters: (u128, u128),
    },
    SourceVectorConstruction {
        boundary: FilterMapBoundary,
        requested: u128,
        counters: (u128, u128),
    },
    CaptureEntered {
        boundary: FilterMapBoundary,
    },
    CaptureValue {
        boundary: FilterMapBoundary,
        value: &'a Value,
    },
    StageEntered {
        boundary: FilterMapBoundary,
        arguments: &'a [Value],
    },
    StageValueBeforeStrict {
        boundary: FilterMapBoundary,
        value: &'a Value,
    },
}

#[cfg(test)]
pub(crate) trait FilterMapTestSink {
    fn observe(&self, observation: FilterMapTestObservation<'_>);
}

pub(crate) struct FilterMapRunState<'a> {
    budget: FilterMapBudgetState,
    cancellation: Option<&'a dyn FilterMapCancellation>,
    #[cfg(test)]
    test_sink: Option<&'a dyn FilterMapTestSink>,
}

fn map_budget_error(boundary: FilterMapBoundary, error: FilterMapBudgetError) -> EngineError {
    wrap(
        boundary,
        match error {
            FilterMapBudgetError::GeneratedSequenceTooLarge { requested, max } => {
                EngineError::GeneratedSequenceTooLarge { requested, max }
            }
            FilterMapBudgetError::Budget {
                kind,
                used,
                requested,
                max,
            } => EngineError::FilterMapBudget {
                kind,
                used,
                requested,
                max,
            },
        },
    )
}

impl<'a> FilterMapRunState<'a> {
    pub(crate) fn new(
        limits: FilterMapLimits,
        cancellation: Option<&'a dyn FilterMapCancellation>,
    ) -> Self {
        Self {
            budget: FilterMapBudgetState::new(limits),
            cancellation,
            #[cfg(test)]
            test_sink: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn counters(&self) -> (u128, u128) {
        let counters = self.budget.counters();
        (counters.source_items, counters.work)
    }

    #[cfg(test)]
    pub(crate) fn with_test_sink(mut self, sink: &'a dyn FilterMapTestSink) -> Self {
        self.test_sink = Some(sink);
        self
    }

    #[cfg(test)]
    fn test_record(&self, observation: FilterMapTestObservation<'_>) {
        if let Some(sink) = self.test_sink {
            sink.observe(observation);
        }
    }

    fn check(&self, boundary: FilterMapBoundary) -> Result<(), EngineError> {
        if self
            .cancellation
            .is_some_and(|checker| checker.is_cancelled(&boundary))
        {
            return Err(wrap(boundary, EngineError::FilterMapCancelled));
        }
        Ok(())
    }

    fn charge(&self, boundary: FilterMapBoundary) -> Result<(), EngineError> {
        self.check(boundary)?;
        self.budget
            .charge_work()
            .map_err(|error| map_budget_error(boundary, error))
    }

    fn reserve(&self, boundary: FilterMapBoundary, requested: u128) -> Result<(), EngineError> {
        #[cfg(test)]
        self.test_record(FilterMapTestObservation::ReservationRequested {
            boundary,
            requested,
            counters: self.counters(),
        });
        self.check(boundary)?;
        self.budget
            .reserve_source_items(requested, MAX_GENERATED_SEQUENCE_ITEMS)
            .map_err(|error| map_budget_error(boundary, error))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FilterMapWork<'a> {
    pub(crate) state: &'a FilterMapRunState<'a>,
    pub(crate) boundary: FilterMapBoundary,
}

impl FilterMapWork<'_> {
    pub(crate) fn at_node(mut self, function: Option<FunctionId>, node: NodeId) -> Self {
        self.boundary.function = function;
        self.boundary.node = Some(node);
        self.boundary.kind = FilterMapBoundaryKind::NodeEvaluation;
        self
    }

    pub(crate) fn call(mut self, function: FunctionId) -> Result<(), EngineError> {
        self.boundary.function = Some(function);
        self.boundary.node = None;
        self.boundary.kind = FilterMapBoundaryKind::CallEntry;
        self.state.charge(self.boundary)
    }

    pub(crate) fn charge(self) -> Result<(), EngineError> {
        self.state.charge(self.boundary)
    }

    pub(crate) fn wrap(self, error: EngineError) -> EngineError {
        wrap(self.boundary, error)
    }
}

fn wrap(boundary: FilterMapBoundary, source: EngineError) -> EngineError {
    // Preserve the first, most specific envelope and its complete original cause.
    // Restricted budget failures stay unwrapped so hosts always see them typed.
    if matches!(
        source,
        EngineError::FilterMapRuntime { .. } | EngineError::ExecutionBudgetExceeded { .. }
    ) {
        source
    } else {
        EngineError::FilterMapRuntime {
            boundary,
            source: Box::new(source),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn evaluate(
    program: EvalProgram<'_>,
    descriptor: &FilterMapV1,
    consumer: Option<NodeId>,
    context: &[&Instance],
    positions: &[PositionFrame],
    in_progress: &mut HashSet<NodeId>,
) -> Result<Vec<Value>, EngineError> {
    // Internal expression-only callers have no public run. Public runs always
    // install one state that survives all reached scopes and selected targets.
    if let Some(state) = program.filter_map_run_state {
        evaluate_with_state(
            program,
            descriptor,
            consumer,
            context,
            positions,
            in_progress,
            state,
        )
    } else {
        let state = FilterMapRunState::new(FilterMapLimits::default(), None);
        evaluate_with_state(
            program,
            descriptor,
            consumer,
            context,
            positions,
            in_progress,
            &state,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_with_state<'a>(
    program: EvalProgram<'a>,
    descriptor: &FilterMapV1,
    consumer: Option<NodeId>,
    context: &[&Instance],
    positions: &[PositionFrame],
    in_progress: &mut HashSet<NodeId>,
    state: &'a FilterMapRunState<'a>,
) -> Result<Vec<Value>, EngineError> {
    let program = program.with_filter_map_run_state(state);
    let source_work = FilterMapWork {
        state,
        boundary: FilterMapBoundary::new(descriptor.item, FilterMapPhase::Source),
    };
    let source = source_values(
        program.with_filter_map_work(source_work),
        descriptor,
        consumer,
        context,
        positions,
        in_progress,
        source_work,
    )?;
    let mut captures = Vec::with_capacity(descriptor.captures.len());
    for (index, capture) in descriptor.captures.iter().enumerate() {
        let mut at = FilterMapBoundary::new(descriptor.item, FilterMapPhase::Capture);
        at.capture_index = Some(index);
        at.node = Some(capture.node);
        let work = FilterMapWork {
            state,
            boundary: at,
        };
        #[cfg(test)]
        state.test_record(FilterMapTestObservation::CaptureEntered { boundary: at });
        let value = match consumer {
            Some(consumer) => crate::eval_expr::eval_node_input(
                program.with_filter_map_work(work),
                consumer,
                capture.node,
                descriptor.source.inputs().len() + index,
                context,
                positions,
                in_progress,
            ),
            None => crate::eval_expr::eval_expr(
                program.with_filter_map_work(work),
                capture.node,
                context,
                positions,
                in_progress,
            ),
        }?;
        #[cfg(test)]
        state.test_record(FilterMapTestObservation::CaptureValue {
            boundary: at,
            value: &value,
        });
        require_value(work, &value, capture.ty)?;
        captures.push(value);
    }
    run_filter_map_stages(
        descriptor.item,
        source,
        &captures,
        |at| state.check(at),
        |at, arguments| {
            stage(
                program,
                descriptor.predicate,
                arguments.to_vec(),
                positions,
                FilterMapWork {
                    state,
                    boundary: at,
                },
            )
        },
        |at, arguments| {
            stage(
                program,
                descriptor.mapper,
                arguments,
                positions,
                FilterMapWork {
                    state,
                    boundary: at,
                },
            )
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn source_values(
    program: EvalProgram<'_>,
    descriptor: &FilterMapV1,
    consumer: Option<NodeId>,
    context: &[&Instance],
    positions: &[PositionFrame],
    in_progress: &mut HashSet<NodeId>,
    work: FilterMapWork<'_>,
) -> Result<Vec<Value>, EngineError> {
    let SequenceExpr::Generate { from, to, .. } = descriptor.source.as_ref() else {
        return Err(work.wrap(EngineError::UnsupportedSequenceComposition {
            item: descriptor.item,
        }));
    };
    let from_value = match from {
        Some(node) => {
            match eval_sequence_arg(program, consumer, *node, 0, context, positions, in_progress)? {
                Some(value) => Some(value),
                None => {
                    reserve_empty(work)?;
                    return Ok(Vec::new());
                }
            }
        }
        None => None,
    };
    let Some(to_value) = eval_sequence_arg(
        program,
        consumer,
        *to,
        usize::from(from.is_some()),
        context,
        positions,
        in_progress,
    )?
    else {
        reserve_empty(work)?;
        return Ok(Vec::new());
    };
    // Preserve complete bound evaluation before lower/upper coercion.
    let lower = from_value
        .map_or(Ok(1), |value| sequence_integer(value, "generate-sequence"))
        .map_err(|error| {
            let mut at = work.boundary;
            at.node = *from;
            wrap(at, error)
        })?;
    let upper = sequence_integer(to_value, "generate-sequence").map_err(|error| {
        let mut at = work.boundary;
        at.node = Some(*to);
        wrap(at, error)
    })?;
    let requested = filter_map_range_len(lower, upper);
    let mut at = work.boundary;
    at.kind = FilterMapBoundaryKind::SourceReservation;
    work.state.reserve(at, requested)?;
    #[cfg(test)]
    work.state
        .test_record(FilterMapTestObservation::SourceVectorConstruction {
            boundary: at,
            requested,
            counters: work.state.counters(),
        });
    let mut values = Vec::with_capacity(requested as usize);
    if requested != 0 {
        values.extend((lower..=upper).map(Value::Int));
    }
    Ok(values)
}

fn reserve_empty(work: FilterMapWork<'_>) -> Result<(), EngineError> {
    let mut at = work.boundary;
    at.kind = FilterMapBoundaryKind::SourceReservation;
    work.state.reserve(at, 0)
}

fn stage(
    program: EvalProgram<'_>,
    function: FunctionId,
    arguments: Vec<Value>,
    positions: &[PositionFrame],
    mut work: FilterMapWork<'_>,
) -> Result<Value, EngineError> {
    work.boundary.function = Some(function);
    work.boundary.kind = FilterMapBoundaryKind::Result;
    let definition = program
        .user_functions
        .get(&function)
        .ok_or(EngineError::MissingUserFunction { function })
        .map_err(|error| work.wrap(error))?;
    work.boundary.node = Some(definition.output);
    #[cfg(test)]
    work.state
        .test_record(FilterMapTestObservation::StageEntered {
            boundary: work.boundary,
            arguments: &arguments,
        });
    let value = user_function::evaluate(
        program.user_functions,
        function,
        arguments,
        None,
        program.trace_sink,
        program.debug_hook,
        program.first_failure_reported,
        positions,
        program.purpose(),
        Some(work),
        program.budget,
    )
    .map_err(|error| work.wrap(error))?;
    #[cfg(test)]
    work.state
        .test_record(FilterMapTestObservation::StageValueBeforeStrict {
            boundary: work.boundary,
            value: &value,
        });
    require_value(work, &value, definition.output_type)?;
    Ok(value)
}

fn require_value(
    work: FilterMapWork<'_>,
    value: &Value,
    expected: ScalarType,
) -> Result<(), EngineError> {
    require_filter_map_value(value, expected).map_err(|error| {
        work.wrap(match error {
            FilterMapValueError::ValueType { expected, found } => {
                EngineError::FilterMapValueType { expected, found }
            }
            FilterMapValueError::NonFinite { bits } => EngineError::FilterMapNonFinite { bits },
        })
    })
}
