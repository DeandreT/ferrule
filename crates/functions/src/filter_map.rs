//! Filter/map limits, budget accounting, strict scalar checks and stage loop
//! shared by the interpreter and Rust runtime.

use std::cell::Cell;

use ir::{ScalarType, Value};
use thiserror::Error;

pub const MAX_FILTER_MAP_SOURCE_ITEMS: u128 = 1_000_000;
pub const MAX_FILTER_MAP_WORK: u128 = 10_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMapBudgetKind {
    SourceItems,
    Work,
}

/// Run-wide ceilings for filter/map subevaluations only. These are not RAM or
/// wall-time limits; legacy sequence and ordinary UDF paths keep their policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterMapLimits {
    source_items: u128,
    work: u128,
}

#[derive(Debug, Clone, Copy, Error, PartialEq, Eq)]
#[error("filter/map {kind:?} limit {requested} exceeds ceiling {max}")]
pub struct FilterMapLimitError {
    pub kind: FilterMapBudgetKind,
    pub requested: u128,
    pub max: u128,
}

impl FilterMapLimits {
    /// A host may lower either ceiling, including to zero, but cannot raise it.
    pub fn new(source_items: u128, work: u128) -> Result<Self, FilterMapLimitError> {
        for (kind, requested, max) in [
            (
                FilterMapBudgetKind::SourceItems,
                source_items,
                MAX_FILTER_MAP_SOURCE_ITEMS,
            ),
            (FilterMapBudgetKind::Work, work, MAX_FILTER_MAP_WORK),
        ] {
            if requested > max {
                return Err(FilterMapLimitError {
                    kind,
                    requested,
                    max,
                });
            }
        }
        Ok(Self { source_items, work })
    }

    pub const fn source_items(self) -> u128 {
        self.source_items
    }

    pub const fn work(self) -> u128 {
        self.work
    }
}

impl Default for FilterMapLimits {
    fn default() -> Self {
        Self {
            source_items: MAX_FILTER_MAP_SOURCE_ITEMS,
            work: MAX_FILTER_MAP_WORK,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMapPhase {
    Source,
    Capture,
    Predicate,
    Mapper,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMapBoundaryKind {
    NodeEvaluation,
    CallEntry,
    SourceReservation,
    StageItem,
    Result,
}

/// Exact pre-work or failure boundary in one descriptor invocation. Function
/// and node IDs remain qualified, and `source_position` is never the dense index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterMapBoundary<F = u64> {
    pub item: u32,
    pub phase: FilterMapPhase,
    pub capture_index: Option<usize>,
    pub source_position: Option<usize>,
    pub function: Option<F>,
    pub node: Option<u32>,
    pub kind: FilterMapBoundaryKind,
}

impl<F> FilterMapBoundary<F> {
    pub const fn new(item: u32, phase: FilterMapPhase) -> Self {
        Self {
            item,
            phase,
            capture_index: None,
            source_position: None,
            function: None,
            node: None,
            kind: FilterMapBoundaryKind::Result,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterMapCounters {
    pub source_items: u128,
    pub work: u128,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMapBudgetError {
    GeneratedSequenceTooLarge {
        requested: u128,
        max: u128,
    },
    Budget {
        kind: FilterMapBudgetKind,
        used: u128,
        requested: u128,
        max: u128,
    },
}

#[derive(Debug, PartialEq)]
pub enum FilterMapValueError {
    ValueType { expected: ScalarType, found: Value },
    NonFinite { bits: u64 },
}

/// Run-wide counter state shared by interpreter and generated Rust filter/map
/// executions.
pub struct FilterMapBudgetState {
    limits: FilterMapLimits,
    source_items: Cell<u128>,
    work: Cell<u128>,
}

impl FilterMapBudgetState {
    pub const fn new(limits: FilterMapLimits) -> Self {
        Self {
            limits,
            source_items: Cell::new(0),
            work: Cell::new(0),
        }
    }

    pub fn counters(&self) -> FilterMapCounters {
        FilterMapCounters {
            source_items: self.source_items.get(),
            work: self.work.get(),
        }
    }

    pub fn charge_work(&self) -> Result<(), FilterMapBudgetError> {
        let used = self.work.get();
        if used >= self.limits.work {
            return Err(FilterMapBudgetError::Budget {
                kind: FilterMapBudgetKind::Work,
                used,
                requested: 1,
                max: self.limits.work,
            });
        }
        self.work.set(used + 1);
        Ok(())
    }

    pub fn reserve_source_items(
        &self,
        requested: u128,
        max_generated_sequence_items: u128,
    ) -> Result<(), FilterMapBudgetError> {
        if requested > max_generated_sequence_items {
            return Err(FilterMapBudgetError::GeneratedSequenceTooLarge {
                requested,
                max: max_generated_sequence_items,
            });
        }
        let items_used = self.source_items.get();
        let work_used = self.work.get();
        for (kind, used, max) in [
            (
                FilterMapBudgetKind::SourceItems,
                items_used,
                self.limits.source_items,
            ),
            (FilterMapBudgetKind::Work, work_used, self.limits.work),
        ] {
            if requested > max - used {
                return Err(FilterMapBudgetError::Budget {
                    kind,
                    used,
                    requested,
                    max,
                });
            }
        }
        // Both limits passed: neither counter changes on a refused reservation.
        self.source_items.set(items_used + requested);
        self.work.set(work_used + requested);
        Ok(())
    }
}

pub fn require_filter_map_value(
    value: &Value,
    expected: ScalarType,
) -> Result<(), FilterMapValueError> {
    let same_tag = matches!(
        (expected, value),
        (ScalarType::Bool, Value::Bool(_))
            | (ScalarType::Int, Value::Int(_))
            | (ScalarType::Float, Value::Float(_))
            | (ScalarType::String, Value::String(_))
    );
    if !same_tag {
        return Err(FilterMapValueError::ValueType {
            expected,
            found: value.clone(),
        });
    }
    if let Value::Float(value) = value
        && !value.is_finite()
    {
        return Err(FilterMapValueError::NonFinite {
            bits: value.to_bits(),
        });
    }
    Ok(())
}

pub const fn filter_map_range_len(lower: i64, upper: i64) -> u128 {
    if lower > upper {
        0
    } else {
        (upper as i128 - lower as i128 + 1) as u128
    }
}

/// Evaluates predicate and mapper stages in 1-based source order with shared
/// stage-item boundary progression and argument assembly.
pub fn run_filter_map_stages<F: Copy, E>(
    item: u32,
    source: Vec<Value>,
    captures: &[Value],
    mut check_stage_item: impl FnMut(FilterMapBoundary<F>) -> Result<(), E>,
    mut run_predicate: impl FnMut(FilterMapBoundary<F>, &[Value]) -> Result<Value, E>,
    mut run_mapper: impl FnMut(FilterMapBoundary<F>, Vec<Value>) -> Result<Value, E>,
) -> Result<Vec<Value>, E> {
    let mut output = Vec::new();
    for (index, value) in source.into_iter().enumerate() {
        let source_position = index + 1;
        let mut at = FilterMapBoundary::new(item, FilterMapPhase::Predicate);
        at.source_position = Some(source_position);
        at.kind = FilterMapBoundaryKind::StageItem;
        check_stage_item(at)?;
        let mut arguments = Vec::with_capacity(captures.len() + 2);
        arguments.push(value);
        arguments.push(Value::Int(source_position as i64));
        arguments.extend(captures.iter().cloned());
        let predicate = run_predicate(at, &arguments)?;
        if !matches!(predicate, Value::Bool(true)) {
            continue;
        }
        at.phase = FilterMapPhase::Mapper;
        let mapped = run_mapper(at, arguments)?;
        output.push(mapped);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_budget_validation_and_stage_driver_preserve_invariants() {
        assert_eq!(
            FilterMapLimits::new(MAX_FILTER_MAP_SOURCE_ITEMS + 1, 1),
            Err(FilterMapLimitError {
                kind: FilterMapBudgetKind::SourceItems,
                requested: MAX_FILTER_MAP_SOURCE_ITEMS + 1,
                max: MAX_FILTER_MAP_SOURCE_ITEMS,
            })
        );
        let state = FilterMapBudgetState::new(FilterMapLimits::new(5, 3).unwrap());
        assert_eq!(
            state.reserve_source_items(4, 1_000_000),
            Err(FilterMapBudgetError::Budget {
                kind: FilterMapBudgetKind::Work,
                used: 0,
                requested: 4,
                max: 3,
            })
        );
        assert_eq!(
            state.counters(),
            FilterMapCounters {
                source_items: 0,
                work: 0,
            }
        );
        state.reserve_source_items(2, 1_000_000).unwrap();
        state.charge_work().unwrap();
        assert_eq!(
            state.charge_work(),
            Err(FilterMapBudgetError::Budget {
                kind: FilterMapBudgetKind::Work,
                used: 3,
                requested: 1,
                max: 3,
            })
        );

        assert_eq!(filter_map_range_len(5, 3), 0);
        assert_eq!(
            filter_map_range_len(i64::MIN, i64::MAX),
            u64::MAX as u128 + 1
        );
        assert_eq!(
            require_filter_map_value(&Value::Float(f64::INFINITY), ScalarType::Float),
            Err(FilterMapValueError::NonFinite {
                bits: f64::INFINITY.to_bits(),
            })
        );
        assert_eq!(
            require_filter_map_value(&Value::Int(1), ScalarType::String),
            Err(FilterMapValueError::ValueType {
                expected: ScalarType::String,
                found: Value::Int(1),
            })
        );

        let output = run_filter_map_stages::<u64, ()>(
            7,
            vec![Value::Int(10), Value::Int(20)],
            &[Value::Int(100)],
            |_| Ok(()),
            |_, args| Ok(Value::Bool(args[1] == Value::Int(2))),
            |at, args| {
                assert_eq!(at.phase, FilterMapPhase::Mapper);
                assert_eq!(at.source_position, Some(2));
                let (Value::Int(item), Value::Int(cap)) = (&args[0], &args[2]) else {
                    unreachable!();
                };
                Ok(Value::Int(item + cap))
            },
        )
        .unwrap();
        assert_eq!(output, vec![Value::Int(120)]);
    }
}
