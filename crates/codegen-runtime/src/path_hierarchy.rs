pub use functions::{MAX_PATH_HIERARCHY_DEPTH, MAX_PATH_HIERARCHY_ITEMS};
use functions::{PathHierarchyError, PathHierarchyOutputFields, build_path_hierarchy};

use crate::{BasicScopeContext, Instance, RuntimeError, ScopeContext, SourceOwnerRef};

fn map_error(error: PathHierarchyError) -> RuntimeError {
    match error {
        PathHierarchyError::ValueType { found } => RuntimeError::PathHierarchyValueType { found },
        PathHierarchyError::Depth { limit } => RuntimeError::PathHierarchyDepth { limit },
        PathHierarchyError::TooLarge { max } => RuntimeError::PathHierarchyTooLarge { max },
        PathHierarchyError::RootCount { count } => RuntimeError::PathHierarchyRootCount { count },
    }
}

/// Builds one recursively nested directory tree from a repeated scalar path.
pub fn path_hierarchy(
    context: &ScopeContext<'_>,
    collection: &[&str],
    separator: &str,
    directories_field: &str,
    files_field: &str,
    name_field: &str,
) -> Result<Instance, RuntimeError> {
    let candidates = context.walk_source(collection);
    build_path_hierarchy(
        candidates
            .iter()
            .filter_map(|candidate| candidate.current_instance()),
        separator,
        PathHierarchyOutputFields {
            directories: directories_field,
            files: files_field,
            name: name_field,
        },
    )
    .map_err(map_error)
}

/// Builds the same tree from one exact owner's collection. A same-owner frame
/// pins its prefix; other owners and legacy frames never supply the items.
pub fn owned_path_hierarchy(
    context: &BasicScopeContext<'_>,
    owner: SourceOwnerRef<'_>,
    collection: &[&str],
    separator: &str,
    directories_field: &str,
    files_field: &str,
    name_field: &str,
) -> Result<Instance, RuntimeError> {
    let candidates = context.walk_owned_source(owner, collection)?;
    build_path_hierarchy(
        candidates
            .iter()
            .filter_map(|candidate| candidate.context().legacy_view().current_instance()),
        separator,
        PathHierarchyOutputFields {
            directories: directories_field,
            files: files_field,
            name: name_field,
        },
    )
    .map_err(map_error)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Value;

    fn source(values: impl IntoIterator<Item = Value>) -> Instance {
        Instance::Group(
            (vec![(
                "Paths".to_string(),
                Instance::Repeated(values.into_iter().map(Instance::Scalar).collect::<Vec<_>>()),
            )])
            .into(),
        )
    }

    #[test]
    fn preserves_first_seen_order_and_duplicate_files() {
        let source = source([
            Value::String("root/b/b.txt".to_string()),
            Value::String("root/a.txt".to_string()),
            Value::String("root/b/b.txt".to_string()),
            Value::Null,
            Value::String("top-level.txt".to_string()),
        ]);

        let actual = path_hierarchy(
            &ScopeContext::new(&source),
            &["Paths"],
            "/",
            "directories",
            "files",
            "name",
        );

        assert_eq!(
            actual,
            Ok(Instance::Group(
                (vec![
                    (
                        "files".to_string(),
                        Instance::Repeated(vec![Instance::Group(
                            (vec![(
                                "name".to_string(),
                                Instance::Scalar(Value::String("a.txt".to_string())),
                            )])
                            .into()
                        )]),
                    ),
                    (
                        "directories".to_string(),
                        Instance::Repeated(vec![Instance::Group(
                            (vec![
                                (
                                    "files".to_string(),
                                    Instance::Repeated(vec![
                                        Instance::Group(
                                            (vec![(
                                                "name".to_string(),
                                                Instance::Scalar(Value::String(
                                                    "b.txt".to_string()
                                                )),
                                            )])
                                            .into()
                                        ),
                                        Instance::Group(
                                            (vec![(
                                                "name".to_string(),
                                                Instance::Scalar(Value::String(
                                                    "b.txt".to_string()
                                                )),
                                            )])
                                            .into()
                                        ),
                                    ]),
                                ),
                                ("directories".to_string(), Instance::Repeated(Vec::new())),
                                (
                                    "name".to_string(),
                                    Instance::Scalar(Value::String("b".to_string())),
                                ),
                            ])
                            .into()
                        )]),
                    ),
                    (
                        "name".to_string(),
                        Instance::Scalar(Value::String("root".to_string())),
                    ),
                ])
                .into()
            ))
        );
    }

    fn files(paths: &[Value]) -> Instance {
        Instance::Group(
            (vec![(
                "Files".to_string(),
                Instance::Group(
                    (vec![(
                        "Paths".to_string(),
                        Instance::Repeated(paths.iter().cloned().map(Instance::Scalar).collect()),
                    )])
                    .into(),
                ),
            )])
            .into(),
        )
    }

    fn owned(
        context: &crate::BasicScopeContext<'_>,
        owner: SourceOwnerRef<'_>,
    ) -> Result<Instance, RuntimeError> {
        owned_path_hierarchy(
            context,
            owner,
            &["Files", "Paths"],
            "/",
            "directories",
            "files",
            "name",
        )
    }

    fn tree_name(instance: &Instance) -> Option<&Value> {
        match instance.field("name") {
            Some(Instance::Scalar(value)) => Some(value),
            _ => None,
        }
    }

    #[test]
    fn owned_collections_read_only_their_exact_endpoint() {
        let limits = crate::OwnedSourceLimits {
            max_roots: 8,
            max_active_frames: 8,
            max_path_segments: 8,
            max_metadata_bytes: 4096,
            max_walk_contexts: 64,
        };
        let primary = files(&[Value::String("p/a".into())]);
        let audit = files(&[
            Value::Null,
            Value::String("top".into()),
            Value::String("n/x/y".into()),
        ]);
        let alias = files(&[Value::String("alias/q".into())]);
        let declared = [
            crate::DeclaredNamedSourceRoot {
                name: "audit",
                instance: Some(&audit),
            },
            crate::DeclaredNamedSourceRoot {
                name: "Files",
                instance: Some(&alias),
            },
            crate::DeclaredNamedSourceRoot {
                name: "missing",
                instance: None,
            },
        ];
        let roots = crate::BasicSourceRoots::try_new(&primary, &declared, limits).unwrap();
        let context = roots.root_context().unwrap();
        let tree = owned(&context, SourceOwnerRef::Primary).unwrap();
        assert_eq!(tree_name(&tree), Some(&Value::String("p".into())));
        let named = owned(&context, SourceOwnerRef::Named("audit")).unwrap();
        assert_eq!(tree_name(&named), Some(&Value::String("n".into())));
        let directories = named.field("directories").and_then(Instance::as_repeated);
        assert_eq!(directories.map(<[Instance]>::len), Some(1));
        let aliased = owned(&context, SourceOwnerRef::Named("Files")).unwrap();
        assert_eq!(tree_name(&aliased), Some(&Value::String("alias".into())));
        assert!(matches!(
            owned(&context, SourceOwnerRef::Named("missing")),
            Err(RuntimeError::OwnedSource(
                crate::OwnedSourceError::SourceUnavailable { .. }
            ))
        ));

        let empty = files(&[]);
        let roots = crate::BasicSourceRoots::try_new(&empty, &[], limits).unwrap();
        assert_eq!(
            owned(&roots.root_context().unwrap(), SourceOwnerRef::Primary),
            Err(RuntimeError::PathHierarchyRootCount { count: 0 })
        );
        let invalid = files(&[Value::String("r/a".into()), Value::Bool(true)]);
        let roots = crate::BasicSourceRoots::try_new(&invalid, &[], limits).unwrap();
        assert_eq!(
            owned(&roots.root_context().unwrap(), SourceOwnerRef::Primary),
            Err(RuntimeError::PathHierarchyValueType { found: "bool" })
        );
    }

    #[test]
    fn reports_multiple_roots_and_non_string_values() {
        let multiple = source([
            Value::String("one/a.txt".to_string()),
            Value::String("two/b.txt".to_string()),
        ]);
        assert_eq!(
            path_hierarchy(
                &ScopeContext::new(&multiple),
                &["Paths"],
                "/",
                "directories",
                "files",
                "name",
            ),
            Err(RuntimeError::PathHierarchyRootCount { count: 2 })
        );

        let invalid = source([Value::Int(1)]);
        assert_eq!(
            path_hierarchy(
                &ScopeContext::new(&invalid),
                &["Paths"],
                "/",
                "directories",
                "files",
                "name",
            ),
            Err(RuntimeError::PathHierarchyValueType { found: "int" })
        );
    }
}
