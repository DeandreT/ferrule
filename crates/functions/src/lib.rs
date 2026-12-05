//! Built-in function library (string, math, date, aggregate, node-set) used
//! by mapping graphs, plus hooks for user-defined functions.
//!
//! Covers the string/math/comparison/boolean core plus the scalar helpers
//! .mfd designs lean on (substring family, exists, round, ISO
//! date/time component extraction), along with pure execution kernels shared
//! by the interpreter and Rust runtime (scalar ordering, aggregates,
//! filter/map, path hierarchy, and adjacency trees) under the `runtime`
//! feature.

#[cfg(feature = "runtime")]
use ir::Value;
use thiserror::Error;

#[cfg(feature = "runtime")]
mod adjacency_tree;
#[cfg(feature = "runtime")]
mod aggregate;
#[cfg(feature = "runtime")]
mod builtins;
#[cfg(feature = "runtime")]
mod casing;
mod catalog;
#[cfg(feature = "runtime")]
mod datetime;
#[cfg(feature = "runtime")]
mod datetime_add;
#[cfg(feature = "runtime")]
mod decimal;
#[cfg(feature = "runtime")]
mod decimal_value;
#[cfg(feature = "runtime")]
mod filepath;
#[cfg(feature = "runtime")]
mod filter_map;
#[cfg(feature = "flextext-projections")]
mod flextext;
#[cfg(feature = "runtime")]
mod format_number;
#[cfg(feature = "runtime")]
mod invocation_counters;
#[cfg(feature = "runtime")]
mod json;
#[cfg(feature = "runtime")]
mod ordering;
#[cfg(feature = "runtime")]
mod path_hierarchy;
#[cfg(feature = "runtime")]
mod scalar;

#[cfg(feature = "runtime")]
pub use adjacency_tree::{AdjacencyTreeError, AdjacencyTreeSpec, build_adjacency_tree};
#[cfg(feature = "runtime")]
pub use aggregate::{AggregateError, AggregateFunction, aggregate, collect_aggregate_value};
pub use catalog::{
    BuiltinArity, BuiltinCategory, BuiltinDefinition, BuiltinExposure, BuiltinNames,
    BuiltinParameter, MfdFunctionName, ScalarDomain, ScalarFunction, catalog as builtin_catalog,
    find as builtin,
};
#[cfg(feature = "runtime")]
pub use filter_map::{
    FilterMapBoundary, FilterMapBoundaryKind, FilterMapBudgetError, FilterMapBudgetKind,
    FilterMapBudgetState, FilterMapCounters, FilterMapLimitError, FilterMapLimits, FilterMapPhase,
    FilterMapValueError, MAX_FILTER_MAP_SOURCE_ITEMS, MAX_FILTER_MAP_WORK, filter_map_range_len,
    require_filter_map_value, run_filter_map_stages,
};
#[cfg(feature = "runtime")]
pub use invocation_counters::{
    InvocationCounterError, InvocationCounterLimits, InvocationCounters,
};
#[cfg(feature = "json-projections")]
pub use json::projection::{JsonArrayProjections, JsonProjectionOwner};
#[cfg(feature = "json-projection-instrumentation")]
pub use json::projection::{
    json_projection_full_parse_count, reset_json_projection_full_parse_count,
};
#[cfg(feature = "runtime")]
pub use ordering::compare_scope_sort_values;
#[cfg(feature = "runtime")]
pub use path_hierarchy::{
    MAX_PATH_HIERARCHY_DEPTH, MAX_PATH_HIERARCHY_ITEMS, PathHierarchyError,
    PathHierarchyOutputFields, build_path_hierarchy,
};

#[derive(Debug, Error, PartialEq)]
pub enum FunctionError {
    #[error("unknown function `{0}`")]
    UnknownFunction(String),
    #[error("`{function}` expected {expected} argument(s), got {got}")]
    ArityMismatch {
        function: &'static str,
        expected: usize,
        got: usize,
    },
    #[error("`{function}` cannot accept a {got} argument")]
    TypeMismatch {
        function: &'static str,
        got: &'static str,
    },
    #[error("division by zero")]
    DivideByZero,
    #[error("`{function}` integer arithmetic overflowed")]
    IntegerOverflow { function: &'static str },
    #[error("`{function}`: {source}")]
    DecimalConversion {
        function: &'static str,
        source: ir::DecimalError,
    },
    #[error("`{function}` {message}")]
    InvalidArgument {
        function: &'static str,
        message: &'static str,
    },
}

/// Authoring builtin names in stable editor display order.
pub const BUILTIN_NAMES: BuiltinNames = BuiltinNames;

/// Whether `name` identifies a scalar builtin in the authoritative catalogue.
pub fn is_known(name: &str) -> bool {
    builtin(name).is_some()
}

/// Dispatches a built-in function call by name.
#[cfg(feature = "runtime")]
pub fn call(name: &str, args: &[Value]) -> Result<Value, FunctionError> {
    let Some(definition) = builtin(name) else {
        return Err(FunctionError::UnknownFunction(name.to_string()));
    };
    if !definition.accepts_arity(args.len()) {
        return Err(FunctionError::ArityMismatch {
            function: definition.native_name,
            expected: definition.arity.minimum(),
            got: args.len(),
        });
    }
    builtins::call_builtin(definition, args)
}

#[cfg(all(test, feature = "runtime", not(feature = "json-projections")))]
#[test]
fn json_projections_require_feature_when_disabled() {
    let args = [
        Value::String("{}".into()),
        Value::String("{}".into()),
        Value::String("[]".into()),
    ];
    assert_eq!(
        call("json_parse_field", &args),
        Err(FunctionError::InvalidArgument {
            function: "json_parse_field",
            message: "JSON projection builtins require the `json-projections` feature",
        })
    );
}

#[cfg(all(test, feature = "runtime", not(feature = "flextext-projections")))]
#[test]
fn flextext_projections_require_feature_when_disabled() {
    let args = [
        Value::String("".into()),
        Value::String("{}".into()),
        Value::String("[]".into()),
    ];
    assert_eq!(
        call("flextext_parse_field", &args),
        Err(FunctionError::InvalidArgument {
            function: "flextext_parse_field",
            message: "FlexText projection builtins require the `flextext-projections` feature",
        })
    );
}
