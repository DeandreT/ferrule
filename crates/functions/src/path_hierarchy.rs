//! Path-hierarchy tree construction shared by the interpreter and Rust runtime.

use ir::{Instance, Value};

pub const MAX_PATH_HIERARCHY_DEPTH: usize = 256;
pub const MAX_PATH_HIERARCHY_ITEMS: usize = 1_000_000;

/// Generated target field names; they never select source data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathHierarchyOutputFields<'a> {
    pub directories: &'a str,
    pub files: &'a str,
    pub name: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathHierarchyError {
    ValueType { found: &'static str },
    Depth { limit: usize },
    TooLarge { max: usize },
    RootCount { count: usize },
}

#[derive(Debug)]
struct Directory {
    name: String,
    files: Vec<String>,
    directories: Vec<Self>,
}

impl Directory {
    fn new(name: String) -> Self {
        Self {
            name,
            files: Vec::new(),
            directories: Vec::new(),
        }
    }

    fn insert(
        &mut self,
        path: &str,
        separator: &str,
        depth: usize,
        materialized: &mut usize,
    ) -> Result<(), PathHierarchyError> {
        if depth >= MAX_PATH_HIERARCHY_DEPTH {
            return Err(PathHierarchyError::Depth {
                limit: MAX_PATH_HIERARCHY_DEPTH,
            });
        }
        let Some((directory, remainder)) = path.split_once(separator) else {
            reserve_item(materialized)?;
            self.files.push(path.to_string());
            return Ok(());
        };
        let child = match self
            .directories
            .iter()
            .position(|child| child.name == directory)
        {
            Some(index) => &mut self.directories[index],
            None => {
                reserve_item(materialized)?;
                self.directories.push(Self::new(directory.to_string()));
                self.directories
                    .last_mut()
                    .ok_or(PathHierarchyError::TooLarge {
                        max: MAX_PATH_HIERARCHY_ITEMS,
                    })?
            }
        };
        child.insert(remainder, separator, depth + 1, materialized)
    }

    fn into_instance(self, fields: PathHierarchyOutputFields<'_>) -> Instance {
        let files = self
            .files
            .into_iter()
            .map(|name| {
                Instance::Group(
                    (vec![(
                        fields.name.to_string(),
                        Instance::Scalar(Value::String(name)),
                    )])
                    .into(),
                )
            })
            .collect();
        let directories = self
            .directories
            .into_iter()
            .map(|directory| directory.into_instance(fields))
            .collect();
        Instance::Group(
            (vec![
                (fields.files.to_string(), Instance::Repeated(files)),
                (
                    fields.directories.to_string(),
                    Instance::Repeated(directories),
                ),
                (
                    fields.name.to_string(),
                    Instance::Scalar(Value::String(self.name)),
                ),
            ])
            .into(),
        )
    }
}

fn reserve_item(materialized: &mut usize) -> Result<(), PathHierarchyError> {
    *materialized = materialized
        .checked_add(1)
        .ok_or(PathHierarchyError::TooLarge {
            max: MAX_PATH_HIERARCHY_ITEMS,
        })?;
    if *materialized > MAX_PATH_HIERARCHY_ITEMS {
        return Err(PathHierarchyError::TooLarge {
            max: MAX_PATH_HIERARCHY_ITEMS,
        });
    }
    Ok(())
}

/// One collection item's path text; absent and null items are empty paths.
fn path_value(instance: &Instance) -> Result<&str, PathHierarchyError> {
    match instance.as_scalar() {
        Some(Value::String(value)) => Ok(value.as_str()),
        Some(Value::Null | Value::JsonNull(_) | Value::XmlNil(_)) => Ok(""),
        Some(value) => Err(PathHierarchyError::ValueType {
            found: value.type_name(),
        }),
        None => Err(PathHierarchyError::ValueType {
            found: match instance {
                Instance::Group(_) => "group",
                Instance::Repeated(_) => "repeated collection",
                Instance::MappedSequence(_) => "mapped sequence",
                Instance::Scalar(_) => "scalar",
                Instance::DocumentSet(_) => "document set",
            },
        }),
    }
}

/// Builds the single rooted tree from ordered collection items. Item order,
/// limits and error precedence are shared by legacy and owned collections.
pub fn build_path_hierarchy<'a>(
    items: impl IntoIterator<Item = &'a Instance>,
    separator: &str,
    fields: PathHierarchyOutputFields<'_>,
) -> Result<Instance, PathHierarchyError> {
    let mut roots = Vec::<Directory>::new();
    let mut materialized = 0usize;
    for item in items {
        let value = path_value(item)?;
        if value.is_empty() {
            continue;
        }
        let Some((root, remainder)) = value.split_once(separator) else {
            // The public UDF port exposes directory results; direct files at
            // the synthetic top level are intentionally not connected.
            continue;
        };
        let directory = match roots.iter().position(|candidate| candidate.name == root) {
            Some(index) => &mut roots[index],
            None => {
                reserve_item(&mut materialized)?;
                roots.push(Directory::new(root.to_string()));
                roots.last_mut().ok_or(PathHierarchyError::TooLarge {
                    max: MAX_PATH_HIERARCHY_ITEMS,
                })?
            }
        };
        directory.insert(remainder, separator, 1, &mut materialized)?;
    }
    if roots.len() != 1 {
        return Err(PathHierarchyError::RootCount { count: roots.len() });
    }
    let root = roots
        .pop()
        .ok_or(PathHierarchyError::RootCount { count: 0 })?;
    Ok(root.into_instance(fields))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELDS: PathHierarchyOutputFields<'static> = PathHierarchyOutputFields {
        directories: "directories",
        files: "files",
        name: "name",
    };

    #[test]
    fn builds_single_root_and_enforces_type_count_and_depth_limits() {
        let items = [
            Instance::Scalar(Value::Null),
            Instance::Scalar(Value::json_null()),
            Instance::Scalar(Value::xml_nil()),
            Instance::Scalar(Value::String("top.txt".into())),
            Instance::Scalar(Value::String("root/a.txt".into())),
        ];
        let tree = build_path_hierarchy(&items, "/", FIELDS).unwrap();
        assert_eq!(
            tree.field("name").and_then(Instance::as_scalar),
            Some(&Value::String("root".into()))
        );

        let multiple = [
            Instance::Scalar(Value::String("a/1".into())),
            Instance::Scalar(Value::String("b/2".into())),
        ];
        assert_eq!(
            build_path_hierarchy(&multiple, "/", FIELDS),
            Err(PathHierarchyError::RootCount { count: 2 })
        );

        let group = [Instance::Group(Vec::new().into())];
        assert_eq!(
            build_path_hierarchy(&group, "/", FIELDS),
            Err(PathHierarchyError::ValueType { found: "group" })
        );

        let deep = [Instance::Scalar(Value::String(
            std::iter::repeat_n("d", MAX_PATH_HIERARCHY_DEPTH + 1)
                .collect::<Vec<_>>()
                .join("/"),
        ))];
        assert_eq!(
            build_path_hierarchy(&deep, "/", FIELDS),
            Err(PathHierarchyError::Depth {
                limit: MAX_PATH_HIERARCHY_DEPTH,
            })
        );
    }
}
