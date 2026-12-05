//! Flat string-keyed adjacency-tree construction shared by the interpreter and
//! Rust runtime.

use std::collections::BTreeMap;

use ir::{Instance, Value};

/// Row-relative key/parent paths and generated target names; none of them
/// selects a source.
#[derive(Debug, Clone, Copy)]
pub struct AdjacencyTreeSpec<'a, S> {
    pub key: &'a [S],
    pub parent: &'a [S],
    pub target_key: &'a str,
    pub target_children: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdjacencyTreeError {
    TooLarge {
        max: u128,
    },
    DuplicateKey {
        key: String,
    },
    InvalidRoot {
        found: &'static str,
    },
    RootCount {
        count: usize,
    },
    Depth {
        limit: usize,
    },
    Cycle {
        key: String,
    },
    InvalidField {
        role: &'static str,
        path: String,
        found: &'static str,
    },
}

struct Row {
    key: String,
}

/// Shared by legacy and owned rows: source order, limits and error precedence
/// (rows, then root, then root count and recursion) are identical.
pub fn build_adjacency_tree<'a, I, S, E>(
    collection: I,
    fields: &AdjacencyTreeSpec<'_, S>,
    max_items: u128,
    max_depth: usize,
    eval_root: impl FnOnce() -> Result<Option<Value>, E>,
    map_error: impl Fn(AdjacencyTreeError) -> E,
) -> Result<Instance, E>
where
    I: IntoIterator<Item = &'a Instance>,
    I::IntoIter: ExactSizeIterator,
    S: AsRef<str>,
{
    let collection = collection.into_iter();
    if collection.len() as u128 > max_items {
        return Err(map_error(AdjacencyTreeError::TooLarge { max: max_items }));
    }

    let mut rows = Vec::with_capacity(collection.len());
    let mut by_key = BTreeMap::new();
    let mut by_parent: BTreeMap<Option<String>, Vec<usize>> = BTreeMap::new();
    for (index, instance) in collection.enumerate() {
        let key = string_field(instance, fields.key, "key").map_err(&map_error)?;
        if by_key.insert(key.clone(), index).is_some() {
            return Err(map_error(AdjacencyTreeError::DuplicateKey { key }));
        }
        let parent =
            optional_string_field(instance, fields.parent, "parent").map_err(&map_error)?;
        by_parent.entry(parent).or_default().push(index);
        rows.push(Row { key });
    }

    let selected_root = match eval_root()? {
        Some(Value::Null | Value::JsonNull(_)) | None => None,
        Some(Value::String(value)) => Some(value),
        Some(value) => {
            return Err(map_error(AdjacencyTreeError::InvalidRoot {
                found: value.type_name(),
            }));
        }
    };
    let roots = by_parent
        .get(&selected_root)
        .map(Vec::as_slice)
        .unwrap_or_default();
    if roots.len() != 1 {
        return Err(map_error(AdjacencyTreeError::RootCount {
            count: roots.len(),
        }));
    }
    let mut active = Vec::new();
    build_row(
        roots[0],
        &rows,
        &by_parent,
        fields.target_key,
        fields.target_children,
        max_depth,
        0,
        &mut active,
    )
    .map_err(map_error)
}

#[allow(clippy::too_many_arguments)]
fn build_row(
    index: usize,
    rows: &[Row],
    by_parent: &BTreeMap<Option<String>, Vec<usize>>,
    target_key: &str,
    target_children: &str,
    max_depth: usize,
    depth: usize,
    active: &mut Vec<usize>,
) -> Result<Instance, AdjacencyTreeError> {
    if depth >= max_depth {
        return Err(AdjacencyTreeError::Depth { limit: max_depth });
    }
    if active.contains(&index) {
        return Err(AdjacencyTreeError::Cycle {
            key: rows[index].key.clone(),
        });
    }
    active.push(index);
    let row = &rows[index];
    let child_indices = by_parent
        .get(&Some(row.key.clone()))
        .map(Vec::as_slice)
        .unwrap_or_default();
    let children = child_indices
        .iter()
        .map(|child| {
            build_row(
                *child,
                rows,
                by_parent,
                target_key,
                target_children,
                max_depth,
                depth + 1,
                active,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    active.pop();
    Ok(Instance::Group(
        (vec![
            (
                target_key.to_string(),
                Instance::Scalar(Value::String(row.key.clone())),
            ),
            (target_children.to_string(), Instance::Repeated(children)),
        ])
        .into(),
    ))
}

fn string_field<S: AsRef<str>>(
    instance: &Instance,
    path: &[S],
    role: &'static str,
) -> Result<String, AdjacencyTreeError> {
    match field_scalar(instance, path) {
        Some(Value::String(value)) => Ok(value.clone()),
        Some(value) => Err(AdjacencyTreeError::InvalidField {
            role,
            path: join_path(path),
            found: value.type_name(),
        }),
        None => Err(AdjacencyTreeError::InvalidField {
            role,
            path: join_path(path),
            found: "missing value",
        }),
    }
}

fn optional_string_field<S: AsRef<str>>(
    instance: &Instance,
    path: &[S],
    role: &'static str,
) -> Result<Option<String>, AdjacencyTreeError> {
    match field_scalar(instance, path) {
        Some(Value::Null | Value::JsonNull(_)) | None => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(value) => Err(AdjacencyTreeError::InvalidField {
            role,
            path: join_path(path),
            found: value.type_name(),
        }),
    }
}

fn field_scalar<'a, S: AsRef<str>>(instance: &'a Instance, path: &[S]) -> Option<&'a Value> {
    let mut current = instance;
    for segment in path {
        current = current.field(segment.as_ref())?;
    }
    current.as_scalar()
}

fn join_path<S: AsRef<str>>(path: &[S]) -> String {
    let mut joined = String::new();
    for (index, segment) in path.iter().enumerate() {
        if index > 0 {
            joined.push('/');
        }
        joined.push_str(segment.as_ref());
    }
    joined
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn row(key: Value, parent: Value) -> Instance {
        Instance::Group(
            (vec![
                ("Key".to_string(), Instance::Scalar(key)),
                ("Parent".to_string(), Instance::Scalar(parent)),
            ])
            .into(),
        )
    }

    const SPEC: AdjacencyTreeSpec<'static, &'static str> = AdjacencyTreeSpec {
        key: &["Key"],
        parent: &["Parent"],
        target_key: "name",
        target_children: "children",
    };

    #[test]
    fn enforces_row_before_root_precedence_and_bounds() {
        let root_called = Cell::new(false);
        let duplicate = [
            row(Value::String("A".into()), Value::Null),
            row(Value::String("A".into()), Value::String("A".into())),
        ];
        let result = build_adjacency_tree(
            &duplicate,
            &SPEC,
            10,
            4,
            || {
                root_called.set(true);
                Ok(None)
            },
            |error| error,
        );
        assert_eq!(
            result,
            Err(AdjacencyTreeError::DuplicateKey { key: "A".into() })
        );
        assert!(!root_called.get());

        let xml_nil_parent = [row(Value::String("A".into()), Value::xml_nil())];
        assert_eq!(
            build_adjacency_tree(&xml_nil_parent, &SPEC, 10, 4, || Ok(None), |error| error),
            Err(AdjacencyTreeError::InvalidField {
                role: "parent",
                path: "Parent".into(),
                found: "xml nil",
            })
        );

        let too_many = [
            row(Value::String("A".into()), Value::Null),
            row(Value::String("B".into()), Value::String("A".into())),
        ];
        assert_eq!(
            build_adjacency_tree(&too_many, &SPEC, 1, 4, || Ok(None), |error| error),
            Err(AdjacencyTreeError::TooLarge { max: 1 })
        );
        assert_eq!(
            build_adjacency_tree(&too_many, &SPEC, 10, 1, || Ok(None), |error| error),
            Err(AdjacencyTreeError::Depth { limit: 1 })
        );
        assert_eq!(
            build_adjacency_tree(
                &too_many,
                &SPEC,
                10,
                4,
                || Ok(Some(Value::Int(1))),
                |error| error
            ),
            Err(AdjacencyTreeError::InvalidRoot { found: "int" })
        );
    }
}
