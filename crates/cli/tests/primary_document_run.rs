//! `ferrule run-document` and the CLI document run library produce the same
//! complete documents and typed failures as the interpreter for every
//! primary filename document cohort case.
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use format_csv::LocalPrimaryFiles;
use ir::{ScalarType, SchemaNode, Value};
use mapping::{Binding, DocumentProject, Graph, Node, Project, Scope, ScopeIteration};
use serde_json::Value as Json;

#[path = "../../../conformance/primary-edi-documents/projects.rs"]
mod edi_projects;
#[path = "../../../conformance/primary-json-documents/projects.rs"]
mod json_projects;
use projects as csv_projects;
#[path = "../../../conformance/primary-fixed-width-documents/projects.rs"]
mod fixed_projects;
#[path = "../../../conformance/primary-filename-documents/projects.rs"]
mod projects;
#[path = "../../../conformance/primary-xml-documents/projects.rs"]
mod xml_projects;

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

struct Cohort {
    name: &'static str,
    cases: &'static str,
    models: &'static [&'static str],
    document: fn(&str) -> DocumentProject,
}

const COHORTS: [Cohort; 4] = [
    Cohort {
        name: "fixed-width",
        cases: include_str!("../../../conformance/primary-fixed-width-documents/cases.json"),
        models: &fixed_projects::MODELS,
        document: fixed_projects::document,
    },
    Cohort {
        name: "csv",
        cases: include_str!("../../../conformance/primary-filename-documents/cases.json"),
        models: &projects::MODELS,
        document: projects::document,
    },
    Cohort {
        name: "xml",
        cases: include_str!("../../../conformance/primary-xml-documents/cases.json"),
        models: &xml_projects::MODELS,
        document: xml_projects::document,
    },
    Cohort {
        name: "json",
        cases: include_str!("../../../conformance/primary-json-documents/cases.json"),
        models: &json_projects::MODELS,
        document: json_projects::document,
    },
];

fn string(name: &str) -> SchemaNode {
    SchemaNode::scalar(name, ScalarType::String)
}

fn int(name: &str) -> SchemaNode {
    SchemaNode::scalar(name, ScalarType::Int)
}

use test_support::TempDir;

fn cases(cohort: &Cohort) -> TestResult<Vec<Json>> {
    let mut cases: Json = serde_json::from_str(cohort.cases)?;
    if cohort.name == "json" {
        for case in cases["cases"].as_array_mut().ok_or("cases")? {
            if let Some(output) = case["expected"]["output"].as_str() {
                let value: Json = serde_json::from_str(output)?;
                case["expected"]["output"] =
                    Json::String(serde_json::to_string_pretty(&value)? + "\n");
            }
        }
    }
    Ok(cases["cases"]
        .as_array()
        .ok_or("cases")?
        .iter()
        .filter(|case| case["unix"] != true || cfg!(unix))
        .cloned()
        .collect())
}

fn materialize(directory: &Path, case: &Json) -> TestResult<()> {
    std::fs::create_dir_all(directory)?;
    for path in case["dirs"].as_array().into_iter().flatten() {
        std::fs::create_dir_all(directory.join(path.as_str().ok_or("dir")?))?;
    }
    for (path, contents) in case["files"].as_object().into_iter().flatten() {
        let path = directory.join(path);
        std::fs::create_dir_all(path.parent().ok_or("parent")?)?;
        std::fs::write(path, contents.as_str().ok_or("contents")?)?;
    }
    #[cfg(unix)]
    for (link, target) in case["symlinks"].as_object().into_iter().flatten() {
        std::os::unix::fs::symlink(target.as_str().ok_or("target")?, directory.join(link))?;
    }
    Ok(())
}

fn parameters(case: &Json) -> TestResult<engine::RuntimeParameters> {
    let mut parameters = engine::RuntimeParameters::new();
    for (name, value) in case["parameters"].as_object().into_iter().flatten() {
        parameters.insert(name, Value::String(value.as_str().ok_or("value")?.into()))?;
    }
    Ok(parameters)
}

fn policy(root: &Path, case: &Json) -> cli::PrimaryDocumentPolicy {
    let mut policy = cli::PrimaryDocumentPolicy::new(root);
    if let Some(limit) = case["max_document_bytes"].as_u64() {
        policy.max_document_bytes = limit;
    }
    policy.max_documents = case["maximum"].as_u64().unwrap_or(16) as usize;
    policy
}

/// The interpreter's complete document, or its failure's display text.
fn interpreter(
    document: &DocumentProject,
    root: &Path,
    case: &Json,
) -> TestResult<Result<Vec<u8>, String>> {
    let policy = policy(root, case);
    let host = LocalPrimaryFiles::new(root)?.with_max_document_bytes(policy.max_document_bytes);
    let parameters = parameters(case)?;
    Ok(cli::execute_primary_document_with_host(
        document,
        Path::new("authored.mapping"),
        &host,
        policy.max_documents,
        Some(&parameters),
    )
    .map(|(bytes, _)| bytes)
    .map_err(|error| error.to_string()))
}

#[test]
fn cli_document_runs_match_the_interpreter_for_every_case() -> TestResult<()> {
    for cohort in &COHORTS {
        run_cohort(cohort)?;
    }
    Ok(())
}

fn run_cohort(cohort: &Cohort) -> TestResult<()> {
    let temp = TempDir::new(cohort.name)?;
    for case in cases(cohort)? {
        let id = case["id"].as_str().ok_or("id")?;
        let model = cohort.models[case["model"].as_u64().ok_or("model")? as usize];
        let document = (cohort.document)(model);
        let root = temp.path().join("trees").join(id);
        materialize(&root, &case)?;
        let expected = interpreter(&document, &root, &case)?;
        let authored = &case["expected"];
        match &expected {
            Ok(bytes) => assert_eq!(
                Some(String::from_utf8(bytes.clone())?.as_str()),
                authored["output"].as_str(),
                "{id}"
            ),
            Err(_) => assert!(authored["error"].is_array(), "{id}"),
        }

        // The library route returns the same typed stage and complete bytes.
        let project_path = temp.path().join("projects").join(format!("{id}.json"));
        std::fs::create_dir_all(project_path.parent().ok_or("parent")?)?;
        std::fs::write(
            &project_path,
            mapping::document_project_file::encode_pretty(&document)?,
        )?;
        let parameters = parameters(&case)?;
        let library = cli::execute_primary_document(
            &document,
            &project_path,
            &policy(&root, &case),
            Some(&parameters),
        );
        match (&expected, library) {
            (Ok(bytes), Ok(output)) => assert_eq!(&output.bytes, bytes, "{id}"),
            (Err(message), Err(error)) => {
                assert_eq!(&error.to_string(), message, "{id}")
            }
            (expected, actual) => panic!("{id}: expected {expected:?}, got {actual:?}"),
        }

        // The command publishes exactly that document or nothing.
        let output = temp.path().join("outputs").join(format!("{id}.out"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_ferrule"));
        command
            .args(["--diagnostics", "json", "run-document", "--project"])
            .arg(&project_path)
            .arg("--input-root")
            .arg(&root)
            .arg("--output")
            .arg(&output);
        let policy = policy(&root, &case);
        command
            .arg("--max-document-bytes")
            .arg(policy.max_document_bytes.to_string())
            .arg("--max-documents")
            .arg(policy.max_documents.to_string());
        for (name, value) in case["parameters"].as_object().into_iter().flatten() {
            command
                .arg("--param")
                .arg(format!("{name}={}", value.as_str().ok_or("value")?));
        }
        let run = command.output()?;
        match &expected {
            Ok(bytes) => {
                assert!(
                    run.status.success(),
                    "{id}: {}",
                    String::from_utf8_lossy(&run.stderr)
                );
                assert_eq!(&std::fs::read(&output)?, bytes, "{id}");
            }
            Err(message) => {
                assert!(!run.status.success(), "{id}");
                assert!(!output.exists(), "{id}: a failed run published output");
                let diagnostic: Json = serde_json::from_slice(
                    run.stderr
                        .split(|byte| *byte == b'\n')
                        .find(|line| !line.is_empty())
                        .ok_or("diagnostic")?,
                )?;
                let reported = diagnostic["message"].as_str().ok_or("message")?;
                assert!(
                    reported.contains(message.as_str()),
                    "{id}: {reported:?} does not report {message:?}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn in_memory_document_create_new_gates_the_complete_output_and_preserves_a_late_competitor()
-> TestResult<()> {
    let temp = TempDir::new("create-new-primary-document")?;
    let document = projects::document("literal_direct");
    let project_path = temp.path().join("unsaved.json");
    let output = temp.path().join("output.csv");
    let input = temp.path().join("orders/input.csv");
    let policy = cli::PrimaryDocumentPolicy::new(temp.path());
    let mut parameters = engine::RuntimeParameters::new();
    parameters.insert("Status", Value::String("ok".into()))?;
    let run = |path: &Path, gate: &dyn Fn() -> bool| {
        cli::run_primary_document_create_new(
            &document,
            &project_path,
            path,
            &policy,
            Some(&parameters),
            gate,
        )
    };
    // No callback on evaluation failure.
    assert!(run(&output, &|| panic!("missing input")).is_err());
    std::fs::create_dir(temp.path().join("orders"))?;
    std::fs::write(&input, "Key,Text,Count\nk1,x,1\n")?;
    for refused in [
        &project_path,
        &input,
        &temp.path().join("absent/output.csv"),
    ] {
        assert!(run(refused, &|| panic!("invalid destination")).is_err());
    }
    let error = run(&output, &|| false).unwrap_err();
    assert!(matches!(
        error.downcast_ref::<engine::EngineError>(),
        Some(engine::EngineError::DebugCancelled)
    ));
    assert!(!output.exists());
    let error = run(&output, &|| {
        std::fs::write(&output, "another writer").unwrap();
        true
    })
    .unwrap_err();
    assert!(format!("{error:#}").contains(&output.display().to_string()));
    assert_eq!(std::fs::read_to_string(&output)?, "another writer");
    std::fs::remove_file(&output)?;
    let result = run(&output, &|| true)?;
    assert_eq!(result.artifacts[0].path, output);
    assert_eq!(
        std::fs::read_to_string(&output)?,
        "Key,Text,Count,Status\nk1,x,1,ok\n"
    );
    assert_eq!(std::fs::read_dir(temp.path())?.count(), 2);
    Ok(())
}

#[test]
fn document_runs_refuse_unrouted_identities_missing_roots_and_input_replacement() -> TestResult<()>
{
    let temp = TempDir::new("refusals")?;
    std::fs::create_dir_all(temp.path().join("orders"))?;
    std::fs::write(
        temp.path().join("orders/input.csv"),
        "Key,Text,Count\nk1,x,1\n",
    )?;
    let document = projects::document("literal_direct");
    let mut json = document.project().clone();
    json.target_options.tabular_kind = None;
    json.target_path = Some("output.json".into());
    let json = mapping::DocumentProject::new(json, document.primary_source().clone());
    let mut parameters = engine::RuntimeParameters::new();
    parameters.insert("Status", Value::String("ok".into()))?;
    assert!(matches!(
        cli::execute_primary_document(
            &json,
            &temp.path().join("project.json"),
            &cli::PrimaryDocumentPolicy::new(temp.path()),
            Some(&parameters),
        ),
        Err(cli::PrimaryDocumentError::Route(
            mapping::PrimaryRouteError::NotAdmitted {
                side: mapping::PrimaryRouteSide::Target,
                format: "JSON"
            }
        ))
    ));
    assert!(matches!(
        cli::execute_primary_document(
            &document,
            &temp.path().join("project.json"),
            &cli::PrimaryDocumentPolicy::new(temp.path().join("absent")),
            Some(&parameters),
        ),
        Err(cli::PrimaryDocumentError::Root(_))
    ));

    let project_path = temp.path().join("project.json");
    std::fs::write(
        &project_path,
        mapping::document_project_file::encode_pretty(&document)?,
    )?;
    for output in [temp.path().join("orders/input.csv"), project_path.clone()] {
        let before = std::fs::read(&output)?;
        let error = cli::run_primary_document_file(
            &project_path,
            Some(&output),
            &cli::PrimaryDocumentPolicy::new(temp.path()),
            Some(&parameters),
        )
        .expect_err("an input or the project is never replaced");
        assert!(error.to_string().contains("would replace"), "{error:#}");
        assert_eq!(std::fs::read(&output)?, before);
    }

    // The saved target path is the default destination; the saved source
    // path is never read.
    let outcome = cli::run_primary_document_file(
        &project_path,
        None,
        &cli::PrimaryDocumentPolicy::new(temp.path()),
        Some(&parameters),
    )?;
    assert_eq!(
        outcome.output_path,
        temp.path().join("never-preview-output.csv")
    );
    assert_eq!(
        std::fs::read_to_string(&outcome.output_path)?,
        "Key,Text,Count,Status\nk1,x,1,ok\n"
    );
    assert_eq!(outcome.records_written, 1);

    // An ordinary project is not a document project, and the reverse.
    let ordinary = temp.path().join("ordinary.json");
    std::fs::write(
        &ordinary,
        mapping::project_file::encode_pretty(document.project())?,
    )?;
    assert!(cli::load_document_project(&ordinary).is_err());
    assert!(cli::load_project(&project_path).is_err());
    Ok(())
}

#[test]
fn run_document_rejects_malformed_x12_bytes_before_publication() -> TestResult<()> {
    let temp = TempDir::new("x12-encoding")?;
    let root = temp.path();
    let document = edi_projects::document("x12_direct");
    let project_path = root.join("project.json");
    std::fs::write(
        &project_path,
        mapping::document_project_file::encode_pretty(&document)?,
    )?;
    std::fs::create_dir(root.join("orders"))?;
    let input = root.join("orders/input.edi");
    let output = root.join("output.edi");
    let policy = cli::PrimaryDocumentPolicy::new(root);
    let mut parameters = engine::RuntimeParameters::new();
    parameters.insert("Status", Value::String("ok".into()))?;
    let run =
        || cli::run_primary_document_file(&project_path, Some(&output), &policy, Some(&parameters));

    let wire = "ISA*00*          *00*          *ZZ*SENDER         *ZZ*RECEIVER       *261025*1200*U*00401*000000001*0*P*:~DTL*a*Café*2~";
    let mut malformed = wire.as_bytes().to_vec();
    let offset = wire.find('é').unwrap();
    malformed[offset] = 0xff;
    std::fs::write(&input, &malformed)?;

    let error = run().unwrap_err();
    let Some(cli::PrimaryDocumentError::Run(engine::PrimaryDocumentRunError::Acquisition(
        document_source::PrimaryAcquisitionError::Input {
            path,
            source: cli::PrimaryInputError::Edi(format_edi::EdiFormatError::Io(cause)),
        },
    ))) = error.downcast_ref::<cli::PrimaryDocumentError>()
    else {
        panic!("expected an input decoding error, got {error}");
    };
    assert_eq!(path, "orders/input.edi");
    assert_eq!(cause.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(
        cause
            .get_ref()
            .and_then(|cause| cause.downcast_ref::<std::str::Utf8Error>())
            .map(std::str::Utf8Error::valid_up_to),
        Some(offset)
    );
    let message = error.to_string();
    assert!(message.contains("primary document input \"orders/input.edi\""));
    assert!(message.to_ascii_lowercase().contains("invalid utf-8"));
    assert!(!message.contains("unsupported schema shape"));
    assert!(!output.exists());

    std::fs::write(&output, b"keep this output")?;
    assert!(run().is_err());
    assert_eq!(std::fs::read(&output)?, b"keep this output");

    std::fs::write(&input, wire)?;
    run()?;
    assert!(std::fs::read_to_string(&output)?.contains("DTL*a*Café*2*ok~"));
    Ok(())
}

#[test]
fn run_document_requires_an_explicit_input_root() -> TestResult<()> {
    let run = Command::new(env!("CARGO_BIN_EXE_ferrule"))
        .args(["run-document", "--project", "document.json"])
        .output()?;
    assert!(!run.status.success());
    assert!(String::from_utf8_lossy(&run.stderr).contains("--input-root"));
    Ok(())
}

struct NeverRead;

impl format_csv::PrimarySourceHost for NeverRead {
    type Error = std::io::Error;
    fn select(
        &self,
        _: &str,
        _: mapping::PrimaryFileSelection,
    ) -> Result<Vec<String>, Self::Error> {
        panic!("a refused route must not select files")
    }
    fn load(&self, _: &str) -> Result<format_csv::CsvSourceData, Self::Error> {
        panic!("a refused route must not load files")
    }
}

#[test]
fn unsupported_endpoints_and_conflicting_options_refuse_before_any_host_call() -> TestResult<()> {
    use mapping::{PrimaryRouteError, PrimaryRouteSide};
    let temp = TempDir::new("preflight_controls")?;
    std::fs::create_dir(temp.path().join("orders"))?;
    std::fs::create_dir(temp.path().join("in"))?;
    let mut parameters = engine::RuntimeParameters::new();
    parameters.insert("Input", Value::String("in/*.xml".into()))?;
    parameters.insert("Status", Value::String("ok".into()))?;
    // A missing direct file and an empty wildcard must not hide route errors.
    for model in ["literal_direct", "parameter_wildcard_map_no_documents"] {
        let base = xml_projects::document(model);
        let control = cli::execute_primary_document(
            &base,
            Path::new("project.json"),
            &cli::PrimaryDocumentPolicy::new(temp.path()),
            Some(&parameters),
        );
        if model == "literal_direct" {
            assert!(matches!(
                control,
                Err(cli::PrimaryDocumentError::Run(
                    engine::PrimaryDocumentRunError::Acquisition(
                        format_csv::PrimaryAcquisitionError::Load {
                            source: format_csv::LocalFileError::Missing { .. },
                            ..
                        }
                    )
                ))
            ));
        } else {
            assert_eq!(
                control?.bytes,
                b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Summary/>"
            );
        }
        let mut variants = Vec::new();
        let mut project = base.project().clone();
        project.extra_sources.push(mapping::NamedSource {
            name: "Other".into(),
            path: "missing.xml".into(),
            schema: project.source.clone(),
            options: project.source_options.clone(),
            dynamic_path: None,
        });
        variants.push((project, PrimaryRouteError::NamedEndpoints));
        let mut project = base.project().clone();
        project.extra_targets.push(mapping::NamedTarget {
            name: "Other".into(),
            path: Some("other.xml".into()),
            schema: project.target.clone(),
            options: project.target_options.clone(),
            root: project.root.clone(),
        });
        variants.push((project, PrimaryRouteError::NamedEndpoints));
        for side in [PrimaryRouteSide::Source, PrimaryRouteSide::Target] {
            for conflict in 0..3 {
                let mut project = base.project().clone();
                let options = if side == PrimaryRouteSide::Source {
                    &mut project.source_options
                } else {
                    &mut project.target_options
                };
                match conflict {
                    0 => options.json_document = true,
                    1 => options.delimiter = Some('|'),
                    _ => options.tabular_kind = Some(mapping::TabularBoundaryKind::Csv),
                }
                variants.push((
                    project,
                    PrimaryRouteError::IncompatibleOptions {
                        side,
                        format: mapping::PrimaryDocumentFormat::Xml,
                    },
                ));
            }
        }
        for (project, expected) in variants {
            let document = DocumentProject::new(project, base.primary_source().clone());
            assert_eq!(document.primary_route(), Err(expected.clone()));
            assert!(
                matches!(cli::execute_primary_document(&document, Path::new("project.json"), &cli::PrimaryDocumentPolicy::new(temp.path()), Some(&parameters)),
                Err(cli::PrimaryDocumentError::Route(error)) if error == expected)
            );
            assert!(
                matches!(cli::execute_primary_document_with_host(&document, Path::new("project.json"), &NeverRead, 4, None),
                Err(cli::PrimaryDocumentError::Route(error)) if error == expected)
            );
            let context = engine::ExecutionContext::new(Path::new("project.json"));
            assert!(
                matches!(engine::run_primary_document(&document, &context, &NeverRead, 4, |_, _| -> Result<ir::Instance, std::io::Error> { panic!("unexpected parse") }),
                Err(engine::PrimaryDocumentRunError::Route(error)) if error == expected)
            );
            // Route preflight also precedes opening the local root itself.
            assert!(
                matches!(cli::execute_primary_document(&document, Path::new("project.json"), &cli::PrimaryDocumentPolicy::new("missing-root"), None),
                Err(cli::PrimaryDocumentError::Route(error)) if error == expected)
            );
        }
    }
    Ok(())
}

#[test]
fn explicit_csv_route_never_redispatches_using_the_output_extension() -> TestResult<()> {
    let temp = TempDir::new("csv_identity")?;
    std::fs::create_dir(temp.path().join("orders"))?;
    std::fs::write(
        temp.path().join("orders/input.csv"),
        "Key,Text,Count\nk1,x,1\n",
    )?;
    let base = projects::document("literal_direct");
    let mut parameters = engine::RuntimeParameters::new();
    parameters.insert("Status", Value::String("ok".into()))?;
    for suffix in ["xlsx", "xml", "json", "unknown"] {
        let mut project = base.project().clone();
        project.target_path = Some(format!("output.{suffix}"));
        let document = DocumentProject::new(project, base.primary_source().clone());
        let path = temp.path().join("project.json");
        std::fs::write(
            &path,
            mapping::document_project_file::encode_pretty(&document)?,
        )?;
        let result = cli::run_primary_document_file(
            &path,
            None,
            &cli::PrimaryDocumentPolicy::new(temp.path()),
            Some(&parameters),
        )?;
        assert_eq!(
            std::fs::read(result.output_path)?,
            b"Key,Text,Count,Status\nk1,x,1,ok\n"
        );
    }
    Ok(())
}
