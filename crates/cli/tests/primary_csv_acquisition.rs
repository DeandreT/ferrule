use std::{cell::Cell, path::Path, rc::Rc};

use engine::{
    EngineError, ExecutionContext, ExecutionPurpose, PrimaryFilenameEvaluationError,
    RuntimeParameters,
};
use format_csv::{CsvAcquisitionError, CsvByteDecodingPolicy, CsvSourceData};
use ir::{Instance, ScalarType, SchemaNode, Value};
use mapping::{Binding, DocumentProject, Graph, Node, PrimarySourcePlan, Project, Scope};

fn document() -> DocumentProject {
    DocumentProject::new(
        Project {
            execution_contract: None,
            source: SchemaNode::group(
                "Input",
                vec![SchemaNode::scalar("Text", ScalarType::String)],
            ),
            target: SchemaNode::group(
                "Output",
                vec![SchemaNode::scalar("Text", ScalarType::String)],
            ),
            source_path: Some("must-not-read-preview.csv".into()),
            target_path: Some("must-not-write-output.csv".into()),
            source_options: Default::default(),
            target_options: Default::default(),
            extra_sources: vec![],
            extra_targets: vec![],
            failure_rules: vec![],
            user_functions: Default::default(),
            graph: Graph {
                nodes: [(
                    17,
                    Node::RuntimeParameter {
                        name: "Input".into(),
                        ty: ScalarType::String,
                        preview: Some("must-not-use-parameter-preview.csv".into()),
                    },
                )]
                .into(),
            },
            // Deliberately invalid mapping body: acquisition must not execute it.
            root: Scope {
                bindings: vec![Binding {
                    target_field: "Text".into(),
                    node: 999,
                }],
                ..Default::default()
            },
        },
        PrimarySourcePlan::new(17),
    )
}

#[test]
fn interpreter_acquisition_uses_host_filename_and_reads_complete_files()
-> Result<(), Box<dyn std::error::Error>> {
    let document = document();
    let root = std::env::temp_dir().join(format!(
        "ferrule-primary-csv-acquisition-{}",
        std::process::id()
    ));
    std::fs::create_dir(&root)?;
    std::fs::write(root.join("one.csv"), "Text\nfirst\nsecond\n")?;
    std::fs::write(root.join("two.csv"), "Text\nthird\n")?;
    let mut parameters = RuntimeParameters::new();
    parameters.insert("Input", Value::String(" selected *.csv ".into()))?;
    let context = ExecutionContext::new(Path::new("authored.mfd")).with_parameters(&parameters);
    let rows = cli::acquire_primary_csv(
        &document,
        &context,
        |name| {
            assert_eq!(name, " selected *.csv ");
            Ok(["one.csv", "two.csv"]
                .into_iter()
                .map(|name| Ok::<_, std::io::Error>(name.into())))
        },
        |name| {
            Ok(CsvSourceData {
                bytes: std::fs::read(root.join(name))?,
                resolved_path: Some(root.join(name).display().to_string()),
            })
        },
        CsvByteDecodingPolicy::StrictUtf8,
        2,
    )?;
    let rows = rows.collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        rows.iter()
            .map(|row| row
                .value()
                .field("Text")
                .and_then(Instance::as_scalar)
                .unwrap()
                .clone())
            .collect::<Vec<_>>(),
        [
            Value::String("first".into()),
            Value::String("second".into()),
            Value::String("third".into())
        ]
    );
    assert_eq!(
        rows.iter().map(|row| row.position()).collect::<Vec<_>>(),
        [1, 2, 1]
    );
    assert!(rows[0].document().same_document(rows[1].document()));
    assert!(!rows[0].document().same_document(rows[2].document()));
    std::fs::remove_file(root.join("one.csv"))?;
    std::fs::remove_file(root.join("two.csv"))?;
    std::fs::remove_dir(root)?;
    Ok(())
}

#[test]
fn missing_binding_never_uses_a_preview_or_calls_the_host() {
    let document = document();
    let calls = Rc::new(Cell::new(0));
    let selected = calls.clone();
    let context =
        ExecutionContext::new(Path::new("authored.mfd")).with_purpose(ExecutionPurpose::Preview);
    let mut rows = cli::acquire_primary_csv(
        &document,
        &context,
        move |_| {
            selected.set(selected.get() + 1);
            Ok(std::iter::empty::<Result<String, std::io::Error>>())
        },
        |_| -> Result<CsvSourceData, std::io::Error> { panic!("unexpected load") },
        CsvByteDecodingPolicy::StrictUtf8,
        1,
    )
    .unwrap();
    assert_eq!(calls.get(), 0);
    assert!(matches!(
        rows.next(),
        Some(Err(CsvAcquisitionError::Filename(
            PrimaryFilenameEvaluationError::Parameter(EngineError::MissingRuntimeParameter {
                node: 17,
                ..
            })
        )))
    ));
    assert_eq!(calls.get(), 0);
    assert!(rows.next().is_none());
}

struct UnreachableHost;

impl format_csv::PrimarySourceHost for UnreachableHost {
    type Error = std::io::Error;

    fn select(
        &self,
        _: &str,
        _: mapping::PrimaryFileSelection,
    ) -> Result<Vec<String>, std::io::Error> {
        panic!("selected for an invalid mapping")
    }

    fn load(&self, _: &str) -> Result<CsvSourceData, std::io::Error> {
        panic!("loaded for an invalid mapping")
    }
}

#[test]
fn an_invalid_mapping_is_refused_before_any_filename_selection_or_load() {
    let document = document();
    let mut parameters = RuntimeParameters::new();
    parameters
        .insert("Input", Value::String("input.csv".into()))
        .unwrap();
    let context = ExecutionContext::new(Path::new("authored.mfd")).with_parameters(&parameters);
    assert!(matches!(
        cli::run_primary_csv_document(
            &document,
            &context,
            &UnreachableHost,
            CsvByteDecodingPolicy::StrictUtf8,
            1,
        ),
        Err(engine::PrimaryDocumentRunError::Invalid(issues)) if !issues.is_empty()
    ));
}

#[derive(Default)]
struct PrimaryCsvProbe {
    selections: Cell<usize>,
    loads: Cell<usize>,
}

impl document_source::PrimarySourceHost for PrimaryCsvProbe {
    type Error = &'static str;

    fn select(
        &self,
        filename: &str,
        _: mapping::PrimaryFileSelection,
    ) -> Result<Vec<String>, Self::Error> {
        self.selections.set(self.selections.get() + 1);
        Ok(vec![filename.into()])
    }

    fn load(&self, _: &str) -> Result<document_source::SourceData, Self::Error> {
        self.loads.set(self.loads.get() + 1);
        Ok(document_source::SourceData {
            bytes: b"Text\nvalue\n".to_vec(),
            resolved_path: None,
        })
    }
}

#[test]
fn guarded_csv_wrappers_refuse_rows_and_invalid_models_before_selection_or_load() {
    use document_source::PrimarySourceHost;
    use mapping::{ExecutionContract, SourceContractReason as Reason};

    let project = Project {
        execution_contract: Some(ExecutionContract::ClosedPrimarySourceV1),
        source: SchemaNode::group(
            "Input",
            vec![SchemaNode::scalar("Text", ScalarType::String)],
        ),
        target: SchemaNode::group(
            "Output",
            vec![SchemaNode::scalar("Result", ScalarType::String)],
        ),
        source_path: Some("input.csv".into()),
        target_path: Some("output.csv".into()),
        source_options: Default::default(),
        target_options: Default::default(),
        extra_sources: vec![],
        extra_targets: vec![],
        failure_rules: vec![],
        user_functions: Default::default(),
        graph: Graph {
            nodes: [
                (
                    0,
                    Node::SourceField {
                        path: vec!["Text".into()],
                        frame: None,
                    },
                ),
                (
                    9,
                    Node::Const {
                        value: Value::String("input.csv".into()),
                    },
                ),
            ]
            .into(),
        },
        root: Scope {
            bindings: vec![Binding {
                target_field: "Result".into(),
                node: 0,
            }],
            ..Default::default()
        },
    };
    assert!(project.validate_execution_contract().unwrap().is_some());
    let mut parameters = RuntimeParameters::new();
    parameters
        .insert("unexpected", Value::String("PRIVATE".into()))
        .unwrap();
    let empty = ExecutionContext::new(Path::new("guarded.json"));
    let supplied = empty.with_parameters(&parameters);
    for invalid_model in [false, true] {
        let mut project = project.clone();
        let without_parameters = if invalid_model {
            project.graph.nodes.insert(
                0,
                Node::SourceField {
                    path: vec!["Missing".into()],
                    frame: None,
                },
            );
            Reason::UnprovedOwner
        } else {
            Reason::UnsupportedModel
        };
        let document = DocumentProject::new(project, PrimarySourcePlan::new(9));
        let route = document.primary_route().unwrap();
        assert_eq!(route.format, mapping::PrimaryDocumentFormat::Csv);
        assert_eq!(route.shape, mapping::PrimaryDocumentShape::Rows);
        for (context, expected) in [
            (&empty, without_parameters),
            (&supplied, Reason::UnexpectedParameter),
        ] {
            let host = PrimaryCsvProbe::default();
            let result = cli::acquire_primary_csv(
                &document,
                context,
                |filename| {
                    Ok(host
                        .select(filename, document.primary_source().selection)?
                        .into_iter()
                        .map(Ok))
                },
                |request| host.load(request),
                CsvByteDecodingPolicy::StrictUtf8,
                1,
            );
            let Err(CsvAcquisitionError::Filename(PrimaryFilenameEvaluationError::Parameter(
                EngineError::SourceContractViolation(error),
            ))) = result
            else {
                panic!("guarded CSV acquisition must refuse before returning an iterator");
            };
            assert_eq!(error.reason, expected);
            assert_eq!((host.selections.get(), host.loads.get()), (0, 0));

            let result = cli::run_primary_csv_document(
                &document,
                context,
                &host,
                CsvByteDecodingPolicy::StrictUtf8,
                1,
            );
            let Err(engine::PrimaryDocumentRunError::Mapping(
                EngineError::SourceContractViolation(error),
            )) = result
            else {
                panic!("guarded CSV document run must refuse before acquisition");
            };
            assert_eq!(error.reason, expected);
            assert_eq!((host.selections.get(), host.loads.get()), (0, 0));
        }
    }
}
