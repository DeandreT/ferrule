//! Closed saved metadata forms, separate from reader/cast compatibility.
#[path = "../../codegen/tests/fixtures/dotnet_temp.rs"]
mod dotnet_temp;

use document_source::{PrimarySourceHost, SourceData};
use dotnet_temp::DotnetTemp;
use ir::Value;
use mapping::{GlobalFilename, PrimaryFileSelection};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    error::Error,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;
const DESIGN: &str = include_str!("fixtures/filename-metadata/design.mfd");
const WIRE: &str = "MSH|^~\\&|\rZRD|café 雪|007\r";
const JSON: &str = "{\n  \"reading\": \"café 雪\",\n  \"count\": \"007\"\n}\n";

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "ferrule-filename-metadata-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&root)?;
        for (name, text) in [
            ("design.mfd", DESIGN),
            (
                "readings.Config",
                include_str!("fixtures/filename-metadata/readings.Config"),
            ),
            (
                "report.schema.json",
                include_str!("fixtures/filename-metadata/report.schema.json"),
            ),
        ] {
            std::fs::write(root.join(name), text)?;
        }
        Ok(Self(root))
    }
    fn import(&self, text: &str) -> Result<mapping::DocumentProject> {
        std::fs::write(self.0.join("design.mfd"), text)?;
        Ok(mfd::import_filename_document(&self.0.join("design.mfd"))?.document)
    }
    fn refuse(&self, text: &str, reason: Option<&str>) -> Result {
        let design = self.0.join("design.mfd");
        std::fs::write(&design, text)?;
        let error = mfd::import_filename_document(&design)
            .err()
            .ok_or("unsupported metadata was admitted")?;
        if let Some(reason) = reason {
            assert!(
                matches!(error, mfd::MfdError::UnsupportedImport(ref message) if message == &format!("filename endpoints: {reason}")),
                "{error}"
            );
        }
        for existing in [false, true] {
            let output = self
                .0
                .join(if existing { "keep.json" } else { "absent.json" });
            if existing {
                std::fs::write(&output, b"existing destination")?;
            }
            let before = files(&self.0)?;
            let outcome =
                cli::import_mfd_filename_document(&design, &output, None, None, &[], &[], false);
            if existing {
                assert_eq!(std::fs::read(&output)?, b"existing destination");
            } else {
                assert!(!output.exists());
            }
            assert_eq!(files(&self.0)?, before);
            assert!(outcome.is_err(), "{text}");
        }
        assert!(!self.0.join("unused-source.hl7").exists());
        assert!(!self.0.join("unused-target.json").exists());
        assert_eq!(std::fs::read_to_string(design)?, text);
        Ok(())
    }
}

fn files(root: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut contents = BTreeMap::new();
    for entry in std::fs::read_dir(root)? {
        let path = entry?.path();
        if path.is_dir() {
            contents.extend(files(&path)?);
        } else {
            let bytes = std::fs::read(&path)?;
            contents.insert(path, bytes);
        }
    }
    Ok(contents)
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if std::env::var_os("FERRULE_CODEGEN_KEEP_ARTIFACTS").is_some_and(|value| value == "1") {
            eprintln!("filename metadata artifacts: {}", self.0.display());
        } else {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn metadata(mask: u8) -> String {
    let mut text = DESIGN.to_string();
    if mask & 1 != 0 {
        text = text.replace(
            "name=\"readings\" library=\"text\" kind=\"16\"><data>",
            "name=\"readings\" library=\"text\" kind=\"16\"><properties DynamicFilenames=\"1\"/><data>",
        );
    }
    if mask & 2 != 0 {
        text = text.replace(
            "<properties XSLTDefaultOutput=\"1\"/>",
            "<properties XSLTDefaultOutput=\"1\" DynamicFilenames=\"1\"/>",
        );
    }
    if mask & 4 != 0 {
        text = text.replace(
            "<properties XSLTDefaultOutput=\"1\"",
            "<properties XSLTDefaultOutput=\"1\" XSLTTargetEncoding=\"UTF-8\"",
        );
    }
    for (bit, name) in [(8, "source-path"), (16, "target-path")] {
        if mask & bit != 0 {
            text = text.replace(
                &format!("name=\"{name}\" library=\"core\" kind=\"6\"><targets>"),
                &format!("name=\"{name}\" library=\"core\" kind=\"6\"><sources><datapoint/></sources><targets>"),
            );
        }
    }
    text
}

#[derive(Default)]
struct Host {
    calls: RefCell<Vec<String>>,
    count: Option<usize>,
}
impl PrimarySourceHost for Host {
    type Error = std::io::Error;
    fn select(&self, name: &str, selection: PrimaryFileSelection) -> std::io::Result<Vec<String>> {
        assert_eq!(selection, PrimaryFileSelection::Direct);
        self.calls.borrow_mut().push(format!("select:{name}"));
        Ok((0..self.count.unwrap_or(1)).map(|_| name.into()).collect())
    }
    fn load(&self, name: &str) -> std::io::Result<SourceData> {
        self.calls.borrow_mut().push(format!("load:{name}"));
        Ok(SourceData {
            bytes: WIRE.as_bytes().into(),
            resolved_path: None,
        })
    }
}
fn parameters(source: Option<&str>, target: Option<&str>) -> Result<engine::RuntimeParameters> {
    let mut parameters = engine::RuntimeParameters::new();
    for (name, value) in [("SourcePath", source), ("TargetPath", target)] {
        if let Some(value) = value {
            parameters.insert(name, Value::String(value.into()))?;
        }
    }
    Ok(parameters)
}

#[test]
fn isolated_and_composed_transport_metadata_preserve_the_complete_plan_and_output() -> Result {
    let fixture = Fixture::new()?;
    let baseline = mapping::document_project_file::encode_pretty(&fixture.import(DESIGN)?)?;
    for mask in 0..32 {
        let text = metadata(mask);
        let mut document = fixture.import(&text)?;
        document.prune_unreachable_nodes();
        assert_eq!(
            document.global_filename()?,
            GlobalFilename::Parameter("SourcePath")
        );
        assert_eq!(
            document.global_output_filename()?,
            Some(GlobalFilename::Parameter("TargetPath"))
        );
        assert_eq!(
            mapping::document_project_file::encode_pretty(&document)?,
            baseline,
            "mask {mask}"
        );
        let host = Host::default();
        let parameters = parameters(Some(" ./雪/source.hl7 "), Some(" ./β/report.json "))?;
        let context = engine::ExecutionContext::new(&fixture.0).with_parameters(&parameters);
        assert_eq!(
            engine::evaluate_output_filename(&document, &context)?,
            Some(" ./β/report.json ".into())
        );
        let (bytes, records) = cli::execute_primary_document_with_host(
            &document,
            &fixture.0.join("design.mfd"),
            &host,
            1,
            Some(&parameters),
        )?;
        assert_eq!(bytes, JSON.as_bytes(), "mask {mask}");
        assert_eq!(records, 1);
        assert_eq!(
            *host.calls.borrow(),
            ["select: ./雪/source.hl7 ", "load: ./雪/source.hl7 "]
        );
        assert_eq!(std::fs::read_to_string(fixture.0.join("design.mfd"))?, text);
        assert!(!fixture.0.join("unused-target.json").exists());
        let ordinary = mfd::import_with_profile(
            &fixture.0.join("design.mfd"),
            &mfd::ImportOptions::default(),
            mfd::ImportProfile::Executable,
        )?;
        assert!(
            ordinary
                .imported
                .project
                .source_options
                .endpoint_filename
                .is_some()
        );
        assert!(
            ordinary
                .imported
                .project
                .target_options
                .endpoint_filename
                .is_some()
        );
        assert!(ordinary.imported.project.source_path.is_none());
        assert!(ordinary.imported.project.target_path.is_none());
    }
    for source in [
        "<sources/>",
        "<sources><datapoint/></sources>",
        "<sources><datapoint pos=\"0\"/></sources>",
    ] {
        let text = metadata(31).replace("<sources><datapoint/></sources>", source);
        assert_eq!(
            mapping::document_project_file::encode_pretty(&fixture.import(&text)?)?,
            baseline
        );
    }
    Ok(())
}

#[test]
fn composed_metadata_keeps_filename_failures_before_host_effects() -> Result {
    let fixture = Fixture::new()?;
    let document = fixture.import(&metadata(31))?;
    for (source, target, input, missing) in [
        (None, Some("report.json"), true, Some("SourcePath")),
        (Some("source.hl7"), None, false, Some("TargetPath")),
        (Some("*.hl7"), Some("report.json"), true, None),
        (Some("source.hl7"), Some("*.json"), false, None),
        (Some(""), Some("report.json"), true, None),
        (Some("source.hl7"), Some(""), false, None),
        (Some("bad\nname.hl7"), Some("report.json"), true, None),
        (Some("source.hl7"), Some("bad\nname.json"), false, None),
    ] {
        let host = Host::default();
        let parameters = parameters(source, target)?;
        let error = cli::execute_primary_document_with_host(
            &document,
            Path::new("mapping.json"),
            &host,
            3,
            Some(&parameters),
        )
        .unwrap_err();
        let cli::PrimaryDocumentError::Run(engine::PrimaryDocumentRunError::Acquisition(
            document_source::PrimaryAcquisitionError::Filename(error),
        )) = error
        else {
            panic!("wrong filename stage: {error}")
        };
        let expected_node = if input {
            document.primary_source().filename
        } else {
            document.output_filename().unwrap()
        };
        match (missing, error) {
            (
                Some(expected),
                engine::PrimaryFilenameEvaluationError::Parameter(
                    engine::EngineError::MissingRuntimeParameter { node, name },
                ),
            ) => {
                assert_eq!(node, expected_node);
                assert_eq!(name, expected);
            }
            (
                None,
                engine::PrimaryFilenameEvaluationError::Plan(
                    mapping::PrimaryFilenameError::InvalidEndpointText { node },
                ),
            ) => assert_eq!(node, expected_node),
            other => panic!("wrong typed filename error: {other:?}"),
        }
        assert!(host.calls.borrow().is_empty());
    }
    for count in [0, 2] {
        let host = Host {
            count: Some(count),
            ..Default::default()
        };
        let parameters = parameters(Some("source.hl7"), Some("report.json"))?;
        let error = cli::execute_primary_document_with_host(
            &document,
            Path::new("mapping.json"),
            &host,
            3,
            Some(&parameters),
        )
        .unwrap_err();
        assert!(
            matches!(error, cli::PrimaryDocumentError::Run(engine::PrimaryDocumentRunError::Acquisition(document_source::PrimaryAcquisitionError::DirectSelection { found })) if found == count)
        );
        assert_eq!(*host.calls.borrow(), ["select:source.hl7"]);
    }
    Ok(())
}

#[test]
fn unknown_controls_and_ambiguous_pins_never_become_metadata_noops() -> Result {
    let fixture = Fixture::new()?;
    let original = metadata(31);
    for value in ["0", "true", "01", " 1"] {
        for endpoint in [1, 2] {
            let text = metadata(endpoint).replacen(
                "DynamicFilenames=\"1\"",
                &format!("DynamicFilenames=\"{value}\""),
                1,
            );
            fixture.refuse(&text, Some("unsupported endpoint component controls"))?;
        }
    }
    for value in ["UTF-16", "windows-1252", "utf-8", "UTF-8 "] {
        fixture.refuse(
            &original.replace(
                "XSLTTargetEncoding=\"UTF-8\"",
                &format!("XSLTTargetEncoding=\"{value}\""),
            ),
            Some("unsupported endpoint component controls"),
        )?;
    }
    for text in [
        original.replace(
            "<properties XSLTDefaultOutput=",
            "<properties UnknownSetting=\"0\" XSLTDefaultOutput=",
        ),
        original.replace(
            "<properties XSLTDefaultOutput=",
            "<properties/><properties XSLTDefaultOutput=",
        ),
        original.replace(
            "<properties DynamicFilenames=\"1\"/>",
            "<properties DynamicFilenames=\"1\" XSLTTargetEncoding=\"UTF-8\"/>",
        ),
        original.replace(
            "<properties DynamicFilenames=\"1\"/>",
            "<properties DynamicFilenames=\"1\">not metadata</properties>",
        ),
        original.replace(
            "DynamicFilenames=\"1\"",
            "xmlns:q=\"urn:metadata-control\" q:DynamicFilenames=\"1\"",
        ),
    ] {
        fixture.refuse(&text, Some("unsupported endpoint component controls"))?;
    }
    // Change each filename independently: one invalid source pin must not hide
    // an admitted invalid target pin (or vice versa).
    for mask in [8, 16] {
        let text = metadata(mask);
        for placeholder in [
            "<datapoint key=\"300\"/>",
            "<datapoint pos=\"1\"/>",
            "<datapoint unknown=\"0\"/>",
            "<datapoint/><datapoint/>",
            "<datapoint><condition/></datapoint>",
            "<datapoint>not metadata</datapoint>",
            "<datapoint xmlns:q=\"urn:metadata-control\" q:pos=\"0\"/>",
        ] {
            fixture.refuse(
                &text.replace("<datapoint/>", placeholder),
                Some("unsupported filename declaration controls or pins"),
            )?;
        }
        for sources in [
            "<sources unknown=\"0\">",
            "<sources/><sources>",
            "<sources>not metadata",
            "<sources xmlns:q=\"urn:metadata-control\" q:unknown=\"0\">",
        ] {
            fixture.refuse(
                &text.replace("<sources>", sources),
                Some("unsupported filename declaration controls or pins"),
            )?;
        }
    }
    let mut refused = vec![
        original.replace("inpkey=\"121\"", "inpkey=\"110\""),
        original.replace("key=\"102\"", "key=\"101\""),
        original.replace(
            "<edge vertexkey=\"110\"/>",
            "<edge vertexkey=\"110\"/><edge vertexkey=\"101\"/>",
        ),
        original.replace("required=\"1\"", "required=\"0\""),
        original.replace(
            "usageKind=\"input\" name=\"SourcePath\"",
            "usageKind=\"input\" name=\"SourcePath\" optional=\"1\"",
        ),
        original.replace("<json schema=", "<json wildcard=\"1\" schema="),
        original.replace(
            "<entry name=\"FileInstance\" inpkey=\"120\">",
            "<entry name=\"FileInstance\" inpkey=\"120\" minOccurs=\"0\">",
        ),
        original.replace("<json schema=", "<json jsonlines=\"1\" schema="),
        original.replace("<edge vertexkey=\"120\"/>", ""),
        original.replace("<edge vertexkey=\"110\"/>", ""),
    ];
    let duplicate = original
        .split("  <component name=\"report\"")
        .nth(1)
        .unwrap()
        .split("</data></component>")
        .next()
        .unwrap();
    refused.push(original.replace(
        "</children>",
        &format!("<component name=\"report-copy\"{duplicate}</data></component></children>"),
    ));
    for text in refused {
        fixture.refuse(&text, None)?;
    }
    Ok(())
}

#[test]
fn format_declarations_cannot_hide_a_reader_or_writer_policy_in_text() -> Result {
    let fixture = Fixture::new()?;
    let original = metadata(31);
    let expected = mapping::document_project_file::encode_pretty(&fixture.import(&original)?)?;
    for (tag, last_attribute) in [
        ("text", "inputinstance=\"unused-source.hl7\""),
        ("json", "outputinstance=\"unused-target.json\""),
    ] {
        let end = format!("{last_attribute}/>");
        assert_eq!(original.matches(&end).count(), 1);
        let design =
            |body: &str| original.replace(&end, &format!("{last_attribute}>{body}</{tag}>"));
        let start = format!("<{tag} ");
        let (before, after) = original.split_once(&start).unwrap();
        let (prefix, contents) = before.rsplit_once("<data>").unwrap();
        for supported in [
            design("\r\n<!--layout-->\t "),
            original.replace(&start, &format!("<{tag} xmlns=\"\" ")),
            format!("{prefix}<data xmlns=\"\">{contents}{start}{after}"),
        ] {
            assert_ne!(supported, original);
            assert_eq!(
                mapping::document_project_file::encode_pretty(&fixture.import(&supported)?)?,
                expected,
            );
        }
        for rejected in [
            "encoding=1000",
            "<![CDATA[\u{a0}]]>",
            "<?setting encoding='1'?>",
        ] {
            fixture.refuse(
                &design(rejected),
                Some("unsupported endpoint transport settings"),
            )?;
        }
        for uri in ["urn:foreign", ""] {
            fixture.refuse(
                &original.replace(&start, &format!("<w:{tag} xmlns:w=\"{uri}\" ")),
                Some("unsupported endpoint transport settings"),
            )?;
        }
        for rejected in ["encoding=1", "<?setting encoding='1'?>"] {
            fixture.refuse(
                &original.replace(&start, &format!("{rejected}{start}")),
                Some("unsupported endpoint data controls"),
            )?;
        }
    }
    Ok(())
}

fn with_text_attributes(original: &str, attributes: &str) -> String {
    original.replace(
        "<text type=\"edi\"",
        &format!("<text{attributes} type=\"edi\""),
    )
}

fn with_text_children(original: &str, children: &str) -> String {
    original.replace(
        "inputinstance=\"unused-source.hl7\"/>",
        &format!("inputinstance=\"unused-source.hl7\">{children}</text>"),
    )
}

fn run_interpreter(fixture: &Fixture, document: &mapping::DocumentProject) -> Result<Vec<u8>> {
    let parameters = parameters(Some("source.hl7"), Some("report.json"))?;
    let (bytes, records) = cli::execute_primary_document_with_host(
        document,
        &fixture.0.join("design.mfd"),
        &Host::default(),
        1,
        Some(&parameters),
    )?;
    assert_eq!(records, 1);
    Ok(bytes)
}

fn emitted(document: &mapping::DocumentProject) -> Result<Vec<(String, Vec<u8>)>> {
    let program = codegen::lower_document(document)?;
    let rust = codegen_rust::emit_with_primary_edi_documents(
        &program,
        &codegen_rust::Options {
            package_name: "ferrule-generated-mapping".into(),
            runtime_dependency: codegen_rust::RuntimeDependency::Path("runtime".into()),
        },
    )?;
    let csharp = codegen_csharp::emit_with_primary_edi_documents(&program)?;
    let mut files = Vec::new();
    for (language, artifacts) in [("rust", rust), ("csharp", csharp)] {
        for file in artifacts.files() {
            files.push((
                format!("{language}/{}", file.path.as_str()),
                file.contents.clone(),
            ));
        }
    }
    Ok(files)
}

#[test]
fn utf8_text_transport_and_consumed_message_selection_are_admitted() -> Result {
    let fixture = Fixture::new()?;
    let original = metadata(31);
    let baseline = fixture.import(&original)?;
    let encoded = mapping::document_project_file::encode_pretty(&baseline)?;
    let artifacts = emitted(&baseline)?;
    assert_eq!(run_interpreter(&fixture, &baseline)?, JSON.as_bytes());
    let mut designs = [
        " encoding=\"1000\" byteorder=\"1\" byteordermark=\"0\"",
        " encoding=\"1000\"",
        " byteorder=\"1\"",
        " byteordermark=\"0\"",
    ]
    .map(|attributes| with_text_attributes(&original, attributes))
    .to_vec();
    designs.extend(
        [
            "<settings autocompletedata=\"false\"/>",
            "<settings autocompletedata=\"0\"/>",
            "<settings/>",
            "<messages><message type=\"OBSERVATION\"/></messages>",
            "\n<messages>\n <message type=\"OBSERVATION\"/>\n</messages>\n<settings autocompletedata=\"false\"/>",
        ]
        .map(|children| with_text_children(&original, children)),
    );
    designs.push(with_text_children(
        &with_text_attributes(
            &original,
            " encoding=\"1000\" byteorder=\"1\" byteordermark=\"0\"",
        ),
        "<settings autocompletedata=\"false\"/><messages><message type=\"OBSERVATION\"/></messages>",
    ));
    for design in designs {
        let document = fixture.import(&design)?;
        // These declarations name the route's existing UTF-8 reader and the
        // configuration's own message, so the plan is unchanged.
        assert_eq!(
            mapping::document_project_file::encode_pretty(&document)?,
            encoded,
            "{design}"
        );
        assert_eq!(emitted(&document)?, artifacts);
        assert_eq!(run_interpreter(&fixture, &document)?, JSON.as_bytes());
    }
    // Autocompletion is retained as the ordinary EDI boundary option.
    for value in ["true", "1"] {
        let document = fixture.import(&with_text_children(
            &original,
            &format!("<settings autocompletedata=\"{value}\"/>"),
        ))?;
        assert_eq!(
            document.project().source_options.edi_autocomplete,
            Some(mapping::EdiAutocomplete::Hl7)
        );
        emitted(&document)?;
        assert_eq!(run_interpreter(&fixture, &document)?, JSON.as_bytes());
    }
    Ok(())
}

#[test]
fn reader_and_cast_metadata_without_a_preserved_policy_still_refuse() -> Result {
    let fixture = Fixture::new()?;
    let original = metadata(31);
    for (attributes, reason) in [
        (
            " encoding=\"1\" byteorder=\"1\" byteordermark=\"0\"",
            "EDI text encoding code `1` is not supported; filename EDI documents are read as UTF-8 (code 1000)",
        ),
        (
            " encoding=\"52\"",
            "EDI text encoding code `52` is not supported; filename EDI documents are read as UTF-8 (code 1000)",
        ),
        (
            " encoding=\"\"",
            "EDI text encoding code `` is not supported; filename EDI documents are read as UTF-8 (code 1000)",
        ),
        (
            " byteordermark=\"1\"",
            "EDI text byteordermark code `1` is not supported; filename EDI documents are read without a byte order mark (code 0)",
        ),
        (
            " byteorder=\"2\"",
            "EDI text byteorder code `2` is not supported; filename EDI documents use the UTF-8 byte order (code 1)",
        ),
        (
            " xmlns:q=\"urn:transport\" q:encoding=\"1000\"",
            "unsupported endpoint transport settings",
        ),
    ] {
        fixture.refuse(&with_text_attributes(&original, attributes), Some(reason))?;
    }
    for (children, reason) in [
        (
            "<settings unknown=\"0\"/>",
            Some("unsupported EDI setting `unknown`"),
        ),
        (
            "<settings autocompletedata=\"maybe\"/>",
            Some("unsupported EDI setting `autocompletedata`"),
        ),
        (
            "<settings requestacknowledgement=\"true\"/>",
            Some("unsupported EDI setting `requestacknowledgement`"),
        ),
        (
            "<settings/><settings/>",
            Some("unsupported EDI settings content"),
        ),
        (
            "<settings><separators segment=\"~\"/></settings>",
            Some("unsupported EDI settings content"),
        ),
        (
            "<settings>text</settings>",
            Some("unsupported EDI settings content"),
        ),
        (
            "<messages/>",
            Some("EDI message selection must name exactly one message"),
        ),
        (
            "<messages><message type=\"OBSERVATION\"/><message type=\"OTHER\"/></messages>",
            Some("EDI message selection must name exactly one message"),
        ),
        (
            "<messages><message type=\"\"/></messages>",
            Some("unsupported EDI message selection content"),
        ),
        (
            "<messages><message type=\"OBSERVATION\" unknown=\"0\"/></messages>",
            Some("unsupported EDI message selection content"),
        ),
        (
            "<messages><message type=\"OBSERVATION\"><x/></message></messages>",
            Some("unsupported EDI message selection content"),
        ),
        (
            "<messages version=\"1\"><message type=\"OBSERVATION\"/></messages>",
            Some("unsupported EDI message selection content"),
        ),
        (
            "<messages><message type=\"OBSERVATION\"/></messages><messages><message type=\"OBSERVATION\"/></messages>",
            Some("unsupported EDI message selection content"),
        ),
        (
            "<validation/>",
            Some("unsupported endpoint transport settings"),
        ),
        (
            "<q:settings xmlns:q=\"urn:transport\"/>",
            Some("unsupported endpoint transport settings"),
        ),
        // A message configuration names its own message and ignores a
        // contradicting selection; this route refuses it instead.
        (
            "<messages><message type=\"OTHER\"/></messages>",
            Some(
                "EDI message selection `OTHER` is not the message type declared by the EDI configuration",
            ),
        ),
    ] {
        fixture.refuse(&with_text_children(&original, children), reason)?;
    }
    // Ordinary import keeps compiling the configuration's own message, while
    // refusing connected FileInstance endpoints with unconsumed message selections.
    let ordinary = |text: &str| -> Result<mfd::Imported> {
        std::fs::write(fixture.0.join("design.mfd"), text)?;
        Ok(mfd::import(&fixture.0.join("design.mfd"))?)
    };
    let ordinary_other = ordinary(&with_text_children(
        &original,
        "<messages><message type=\"OTHER\"/></messages>",
    ))?;
    let ordinary_matching = ordinary(&with_text_children(
        &original,
        "<messages><message type=\"OBSERVATION\"/></messages>",
    ))?;
    assert_eq!(
        ordinary_other.project.source,
        ordinary_matching.project.source
    );
    assert_eq!(
        ordinary_other.project.target,
        ordinary_matching.project.target
    );
    assert!(
        ordinary_other
            .project
            .source_options
            .endpoint_filename
            .is_none()
    );
    assert!(
        ordinary_other
            .warnings
            .iter()
            .any(|w| { w.contains("has connected FileInstance input port `110`") }),
        "{:?}",
        ordinary_other.warnings
    );
    assert!(
        ordinary_matching.warnings.is_empty(),
        "{:?}",
        ordinary_matching.warnings
    );
    assert!(
        ordinary_matching
            .project
            .source_options
            .endpoint_filename
            .is_some()
    );
    fixture.refuse(
        &with_text_children(
            &original.replace(" config=\"readings.Config\"", ""),
            "<messages><message type=\"OBSERVATION\"/></messages>",
        ),
        Some("EDI message selection requires an EDI configuration"),
    )?;
    // JSON document wrapper `cast-in-subtree` matches Ferrule's existing JSON
    // target scalar coercion; non-default modes, EDI wrappers, and descendant
    // cast attributes continue to refuse.
    let cast_in_subtree_doc = fixture.import(&original.replace(
        "inpkey=\"120\"><entry name=\"document\">",
        "inpkey=\"120\"><entry name=\"document\" casttotargettypemode=\"cast-in-subtree\">",
    ))?;
    assert_eq!(
        run_interpreter(&fixture, &cast_in_subtree_doc)?,
        JSON.as_bytes()
    );
    fixture.refuse(
        &original.replace(
            "inpkey=\"110\"><entry name=\"document\">",
            "inpkey=\"110\"><entry name=\"document\" casttotargettypemode=\"cast-in-subtree\">",
        ),
        Some("unsupported document wrapper metadata"),
    )?;
    for mode in ["suppress-cast-in-subtree", "cast-node", "unknown"] {
        fixture.refuse(
            &original.replace(
                "inpkey=\"120\"><entry name=\"document\">",
                &format!(
                    "inpkey=\"120\"><entry name=\"document\" casttotargettypemode=\"{mode}\">"
                ),
            ),
            Some("unsupported document wrapper metadata"),
        )?;
    }
    for mode in [
        "cast-in-subtree",
        "suppress-cast-in-subtree",
        "cast-node",
        "unknown",
    ] {
        for entry in ["root", "reading", "count"] {
            fixture.refuse(
                &original.replace(
                    &format!("<entry name=\"{entry}\""),
                    &format!("<entry name=\"{entry}\" casttotargettypemode=\"{mode}\""),
                ),
                Some("target casts are not admitted"),
            )?;
        }
    }
    Ok(())
}

#[test]
fn cli_identifies_the_endpoint_refused_by_the_raw_transport_gate() -> Result {
    use serde_json::json;

    let fixture = Fixture::new()?;
    let design = fixture.0.join("design.mfd");
    let plan = fixture.0.join("plan.json");
    let command = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_ferrule"));
        cmd.current_dir(&fixture.0).args([
            "import-mfd",
            "--filename-document",
            "--mfd",
            "design.mfd",
            "--out",
            "plan.json",
        ]);
        cmd
    };
    let baseline = metadata(31);
    std::fs::write(&design, &baseline)?;
    let admitted = command().args(["--diagnostics", "json"]).output()?;
    assert!(admitted.status.success(), "{admitted:?}");
    assert!(admitted.stderr.is_empty(), "{admitted:?}");
    let document = cli::load_document_project(&plan)?;
    assert_eq!(
        mapping::document_project_file::encode_pretty(&document)?,
        std::fs::read_to_string(&plan)?
    );
    std::fs::remove_file(&plan)?;

    let reader = baseline.replace("<text type=\"edi\"", "<text encoding=\"1\" type=\"edi\"");
    // The only body edge goes to an ordinary JSON property named FileInstance.
    // Keep its schema valid and prove this exact design imports without the
    // transport declaration, so the edge cannot be mistaken for a filename.
    std::fs::write(
        fixture.0.join("file-property.schema.json"),
        r#"{"type":"object","properties":{"FileInstance":{"type":"string"}},"required":["FileInstance"],"additionalProperties":false}"#,
    )?;
    let file_property = baseline
        .replace(
            "name=\"reading\" type=\"json-property\"",
            "name=\"FileInstance\" type=\"json-property\"",
        )
        .replace(
            "<entry name=\"count\" type=\"json-property\" inpkey=\"122\"/>",
            "",
        )
        .replace(
            "<vertex vertexkey=\"112\"><edges><edge vertexkey=\"122\"/></edges></vertex>",
            "",
        )
        .replace("report.schema.json", "file-property.schema.json");
    std::fs::write(&design, &file_property)?;
    let admitted = command().args(["--diagnostics", "json"]).output()?;
    assert!(admitted.status.success(), "{admitted:?}");
    assert!(admitted.stderr.is_empty(), "{admitted:?}");
    std::fs::remove_file(&plan)?;
    let file_property =
        file_property.replace("<text type=\"edi\"", "<text encoding=\"1\" type=\"edi\"");

    // With no namespace table, the first document's ns slot cannot resolve.
    // The transport check still comes first when both faults are present.
    let unresolved_namespace = baseline.replacen(
        "<entry name=\"document\">",
        "<entry name=\"document\" ns=\"0\">",
        1,
    );
    std::fs::write(&design, &unresolved_namespace)?;
    let refused = command().args(["--diagnostics", "json"]).output()?;
    assert_eq!(refused.status.code(), Some(1), "{refused:?}");
    assert!(!plan.exists());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&refused.stderr)?,
        json!({
            "schema_version": 1,
            "command": "import-mfd",
            "severity": "error",
            "message": "cannot import: filename endpoints: FileInstance namespace is not a protocol namespace",
        })
    );
    let resolved_namespace = unresolved_namespace
        .replacen(
            "<root>",
            r#"<root><header><namespaces><namespace/><namespace uid="http://www.altova.com/mapforce"/></namespaces></header>"#,
            1,
        )
        .replace("<text type=\"edi\"", "<text encoding=\"1\" type=\"edi\"");
    let unresolved_namespace =
        unresolved_namespace.replace("<text type=\"edi\"", "<text encoding=\"1\" type=\"edi\"");

    let unknown = reader
        .replace("inpkey=\"110\"", "inpkey=\"110\" outkey=\"113\"")
        .replace("vertexkey=\"111\"><edges>", "vertexkey=\"113\"><edges>")
        .replace("<edge vertexkey=\"122\"/>", "<edge vertexkey=\"999\"/>");
    let writer_start = "<component name=\"copy\" library=\"text\" kind=\"16\" uid=\"30\">";
    let writer_transport = r#" encoding="1" byteorder="2" byteordermark="1"><settings terminatewithlinefeed="true"/><messages><message type="OBSERVATION"/><message type="OTHER"/></messages></text>"#;
    let writer = baseline
        .replace(
            "</children><graph>",
            &format!(
                r#"  {writer_start}<data>
    <root><entry name="FileInstance" inpkey="220"><entry name="document"><entry name="OBSERVATION"><entry name="ZRD"><entry name="Reading" inpkey="210"/></entry></entry></entry></entry></root>
    <text type="edi" kind="EDIHL7" config="readings.Config" outputinstance="decoy.edi"{writer_transport}
  </data></component>
</children><graph>"#
            ),
        )
        .replace(
            "<edge vertexkey=\"120\"/>",
            "<edge vertexkey=\"120\"/><edge vertexkey=\"220\"/>",
        )
        .replace(
            "<edge vertexkey=\"121\"/>",
            "<edge vertexkey=\"121\"/><edge vertexkey=\"210\"/>",
        );
    std::fs::write(&design, writer.replace(writer_transport, "/>"))?;
    let topology = command().args(["--diagnostics", "json"]).output()?;
    assert_eq!(topology.status.code(), Some(1), "{topology:?}");
    assert!(!plan.exists());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&topology.stderr)?,
        json!({
            "schema_version": 1,
            "command": "import-mfd",
            "severity": "error",
            "message": "cannot import: filename endpoints: requires one EDI source and one JSON target",
        })
    );
    let mixed = writer
        .replace("inpkey=\"210\"", "inpkey=\"210\" outkey=\"211\"")
        .replace(
            "<edge vertexkey=\"121\"/><edge vertexkey=\"210\"/>",
            "<edge vertexkey=\"210\"/>",
        )
        .replace(
            "</vertices>",
            "<vertex vertexkey=\"211\"><edges><edge vertexkey=\"121\"/></edges></vertex></vertices>",
        );
    // Admitted EDI declarations alongside one refused encoding report only the
    // refused category in the diagnostic.
    let reader_mixed_admitted = with_text_children(
        &with_text_attributes(
            &baseline,
            " encoding=\"1\" byteorder=\"1\" byteordermark=\"0\"",
        ),
        "<settings autocompletedata=\"false\"/><messages><message type=\"OBSERVATION\"/></messages>",
    );
    let json_writer = baseline.replace(
        "<json schema=",
        "<json extra=\"decoy-value-never-reported\" schema=",
    );
    let reader_start = "<component name=\"readings\"";
    let encoding_message = "cannot import: filename endpoints: EDI text encoding code `1` is not supported; filename EDI documents are read as UTF-8 (code 1000)";
    let raw_message = "cannot import: filename endpoints: unsupported endpoint transport settings";
    let writer_declarations = [
        "encoding",
        "byte_order",
        "byte_order_mark",
        "settings",
        "messages",
    ];
    for (text, start, uid, format, direction, declarations, message) in [
        (
            &reader,
            reader_start,
            None,
            "hl7",
            "reader",
            &["encoding"][..],
            encoding_message,
        ),
        (
            &reader_mixed_admitted,
            reader_start,
            None,
            "hl7",
            "reader",
            &["encoding"][..],
            encoding_message,
        ),
        (
            &file_property,
            reader_start,
            None,
            "hl7",
            "reader",
            &["encoding"][..],
            encoding_message,
        ),
        (
            &unresolved_namespace,
            reader_start,
            None,
            "hl7",
            "unknown",
            &["encoding"][..],
            encoding_message,
        ),
        (
            &resolved_namespace,
            reader_start,
            None,
            "hl7",
            "reader",
            &["encoding"][..],
            encoding_message,
        ),
        (
            &writer,
            writer_start,
            Some(30),
            "hl7",
            "writer",
            &writer_declarations[..],
            encoding_message,
        ),
        (
            &mixed,
            writer_start,
            Some(30),
            "hl7",
            "mixed",
            &writer_declarations[..],
            encoding_message,
        ),
        (
            &unknown,
            reader_start,
            None,
            "hl7",
            "unknown",
            &["encoding"][..],
            encoding_message,
        ),
        (
            &json_writer,
            "<component name=\"report\"",
            None,
            "json",
            "writer",
            &["other_attribute"][..],
            raw_message,
        ),
    ] {
        let at = text.find(start).expect("endpoint component");
        let prefix = &text[..at];
        let line = prefix.lines().count();
        let column = prefix.lines().last().unwrap().len() + 1;
        let mut expected = json!({
            "schema_version": 1,
            "command": "import-mfd",
            "severity": "error",
            "message": message,
            "feature": "unsupported_filename_endpoint_transport",
            "endpoint": {
                "line": line,
                "column": column,
                "format": format,
                "direction": direction,
                "unsupported_declarations": declarations,
            },
        });
        if let Some(uid) = uid {
            expected["endpoint"]["component_uid"] = json!(uid);
        }
        std::fs::write(&design, text)?;
        for existing in [false, true] {
            if existing {
                std::fs::write(&plan, b"existing destination")?;
            }
            let before = files(&fixture.0)?;
            let refused = command().args(["--diagnostics", "json"]).output()?;
            assert_eq!(refused.status.code(), Some(1), "{refused:?}");
            assert!(refused.stdout.is_empty(), "{refused:?}");
            assert_eq!(files(&fixture.0)?, before);
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&refused.stderr)?,
                expected
            );
        }
        let refused = command().output()?;
        assert_eq!(refused.status.code(), Some(1), "{refused:?}");
        assert_eq!(
            std::str::from_utf8(&refused.stderr)?.trim_end(),
            format!("Error: {message}")
        );
        assert_eq!(std::fs::read(&plan)?, b"existing destination");
        std::fs::remove_file(&plan)?;
    }
    Ok(())
}

#[test]
fn cli_uses_runtime_paths_and_publishes_only_after_complete_success() -> Result {
    let fixture = Fixture::new()?;
    let text = metadata(31);
    std::fs::write(fixture.0.join("design.mfd"), &text)?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferrule"));
    command
        .args(["import-mfd", "--filename-document", "--mfd"])
        .arg(fixture.0.join("design.mfd"))
        .arg("--out")
        .arg(fixture.0.join("mapping.json"));
    checked(
        &fixture.0,
        "cli-import",
        &mut command,
        available_space(&fixture.0)?,
    )?;
    let document = cli::load_document_project(&fixture.0.join("mapping.json"))?;
    assert_eq!(
        mapping::document_project_file::encode_pretty(&document)?,
        mapping::document_project_file::encode_pretty(&fixture.import(&text)?)?
    );
    std::fs::write(
        fixture.0.join("unused-source.hl7"),
        b"preview must not be read",
    )?;
    std::fs::write(
        fixture.0.join("unused-target.json"),
        b"preview must not be written",
    )?;
    std::fs::write(fixture.0.join("source.hl7"), WIRE)?;
    for (source, target) in [
        (None, Some("report.json")),
        (Some("source.hl7"), None),
        (Some("source.hl7"), Some("*.json")),
        (Some("../source.hl7"), Some("report.json")),
    ] {
        std::fs::write(fixture.0.join("report.json"), b"keep destination")?;
        let parameters = parameters(source, target)?;
        let before = files(&fixture.0)?;
        let outcome = cli::run_primary_document_file(
            &fixture.0.join("mapping.json"),
            None,
            &cli::PrimaryDocumentPolicy::new(&fixture.0),
            Some(&parameters),
        );
        assert_eq!(files(&fixture.0)?, before);
        assert_eq!(
            std::fs::read(fixture.0.join("report.json"))?,
            b"keep destination"
        );
        assert_eq!(
            std::fs::read(fixture.0.join("unused-target.json"))?,
            b"preview must not be written"
        );
        assert!(outcome.is_err());
    }
    let parameters = parameters(Some("source.hl7"), Some("report.json"))?;
    // Input failures cannot replace an existing destination or publish a new one.
    std::fs::write(fixture.0.join("source.hl7"), b"not an HL7 message")?;
    let before = files(&fixture.0)?;
    let outcome = cli::run_primary_document_file(
        &fixture.0.join("mapping.json"),
        None,
        &cli::PrimaryDocumentPolicy::new(&fixture.0),
        Some(&parameters),
    );
    assert_eq!(files(&fixture.0)?, before);
    assert_eq!(
        std::fs::read(fixture.0.join("report.json"))?,
        b"keep destination"
    );
    let error = outcome.unwrap_err();
    assert!(matches!(
        error.downcast_ref::<cli::PrimaryDocumentError>(),
        Some(cli::PrimaryDocumentError::Run(
            engine::PrimaryDocumentRunError::Acquisition(
                document_source::PrimaryAcquisitionError::Input {
                    path,
                    source: cli::PrimaryInputError::Edi(format_edi::EdiFormatError::NotHl7(
                        "stream must start with FHS, BHS, or MSH"
                    )),
                }
            )
        )) if path == "source.hl7"
    ));
    std::fs::remove_file(fixture.0.join("report.json"))?;
    assert!(
        cli::run_primary_document_file(
            &fixture.0.join("mapping.json"),
            None,
            &cli::PrimaryDocumentPolicy::new(&fixture.0),
            Some(&parameters)
        )
        .is_err()
    );
    assert!(!fixture.0.join("report.json").exists());
    std::fs::write(fixture.0.join("source.hl7"), WIRE)?;
    cli::run_primary_document_file(
        &fixture.0.join("mapping.json"),
        None,
        &cli::PrimaryDocumentPolicy::new(&fixture.0),
        Some(&parameters),
    )?;
    assert_eq!(
        std::fs::read(fixture.0.join("report.json"))?,
        JSON.as_bytes()
    );
    assert_eq!(
        std::fs::read(fixture.0.join("unused-source.hl7"))?,
        b"preview must not be read"
    );
    assert_eq!(
        std::fs::read(fixture.0.join("unused-target.json"))?,
        b"preview must not be written"
    );
    assert_eq!(std::fs::read_to_string(fixture.0.join("design.mfd"))?, text);
    Ok(())
}

const GENERATED_BUILD_RESERVE_BYTES: u64 = 45 * 1024 * 1024 * 1024;

fn generated_build_space_admission(free_bytes: Option<u64>) -> std::result::Result<(), u64> {
    match free_bytes {
        Some(free) if free < GENERATED_BUILD_RESERVE_BYTES => Err(free),
        _ => Ok(()),
    }
}

fn available_space(root: &Path) -> Result<Option<u64>> {
    #[cfg(unix)]
    {
        let space = rustix::fs::statvfs(root)?;
        Ok(Some(space.f_bavail.saturating_mul(space.f_frsize)))
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        Ok(None)
    }
}

fn checked_generated_build(
    root: &Path,
    label: &str,
    command: &mut Command,
) -> Result<std::process::Output> {
    let free_bytes = available_space(root)?;
    if let Err(free) = generated_build_space_admission(free_bytes) {
        return Err(format!("generated host requires 45 GiB free; available: {free}").into());
    }
    checked(root, label, command, free_bytes)
}

fn checked(
    root: &Path,
    label: &str,
    command: &mut Command,
    free_bytes: Option<u64>,
) -> Result<std::process::Output> {
    std::fs::write(
        root.join(format!("{label}-command.json")),
        serde_json::to_vec_pretty(&serde_json::json!({
            "command": command.get_program().to_string_lossy(),
            "arguments": command.get_args().map(|arg| arg.to_string_lossy().into_owned()).collect::<Vec<_>>(),
            "cwd": command.get_current_dir(),
            "environment": command.get_envs().filter(|(name, _)| matches!(name.to_str(), Some(
                "TMPDIR" | "TMP" | "TEMP" | "DOTNET_CLI_HOME" | "DOTNET_ADD_GLOBAL_TOOLS_TO_PATH"
                | "DOTNET_NOLOGO" | "DOTNET_SKIP_FIRST_TIME_EXPERIENCE" | "DOTNET_CLI_USE_MSBUILD_SERVER"
                | "MSBUILDDISABLENODEREUSE" | "UseSharedCompilation"
            ))).map(|(name, value)| (name.to_string_lossy(), value.map(|value| value.to_string_lossy()))).collect::<BTreeMap<_, _>>(),
            "free_bytes_before": free_bytes,
        }))?,
    )?;
    let output = command.output()?;
    std::fs::write(root.join(format!("{label}.stdout")), &output.stdout)?;
    std::fs::write(root.join(format!("{label}.stderr")), &output.stderr)?;
    std::fs::write(
        root.join(format!("{label}-status.json")),
        serde_json::to_vec(
            &serde_json::json!({"success": output.status.success(), "exit_code": output.status.code()}),
        )?,
    )?;
    assert!(
        output.status.success(),
        "{command:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}

#[test]
fn generated_build_space_admission_keeps_the_exact_reserve_boundary() {
    for free in [0, 1, GENERATED_BUILD_RESERVE_BYTES - 1] {
        assert_eq!(generated_build_space_admission(Some(free)), Err(free));
    }
    for free in [
        GENERATED_BUILD_RESERVE_BYTES,
        GENERATED_BUILD_RESERVE_BYTES + 1,
    ] {
        assert_eq!(generated_build_space_admission(Some(free)), Ok(()));
    }
    assert_eq!(generated_build_space_admission(None), Ok(()));
}

#[test]
fn ordinary_cli_receipts_execute_with_less_than_the_generated_build_reserve() -> Result {
    let fixture = Fixture::new()?;
    let output_path = fixture.0.join("low-space-project.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ferrule"));
    command
        .args(["import-mfd", "--filename-document", "--mfd"])
        .arg(fixture.0.join("design.mfd"))
        .arg("--out")
        .arg(&output_path);
    let output = checked(&fixture.0, "low-space-cli", &mut command, Some(1))?;
    assert!(output.status.success());
    assert!(output_path.is_file());
    let recorded: serde_json::Value = serde_json::from_slice(&std::fs::read(
        fixture.0.join("low-space-cli-command.json"),
    )?)?;
    assert_eq!(recorded["free_bytes_before"], 1);
    assert_eq!(
        std::fs::read(fixture.0.join("low-space-cli.stdout"))?,
        output.stdout
    );
    assert_eq!(
        std::fs::read(fixture.0.join("low-space-cli.stderr"))?,
        output.stderr
    );
    let status: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.0.join("low-space-cli-status.json"))?)?;
    assert_eq!(status, serde_json::json!({"success": true, "exit_code": 0}));
    Ok(())
}

const CSHARP_HOST_PROJECT: &str = r#"<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework>
    <ImplicitUsings>enable</ImplicitUsings><Nullable>enable</Nullable>
    <TreatWarningsAsErrors>true</TreatWarningsAsErrors><NuGetAudit>false</NuGetAudit>
    <DisableTransitiveFrameworkReferenceDownloads>true</DisableTransitiveFrameworkReferenceDownloads>
    <AutomaticallyUseReferenceAssemblyPackages>false</AutomaticallyUseReferenceAssemblyPackages>
  </PropertyGroup>
  <ItemGroup><ProjectReference Include="../Ferrule.Generated.csproj"/></ItemGroup>
</Project>
"#;

fn prepare_csharp_host(root: &Path) -> Result {
    let host = root.join("csharp/Harness");
    std::fs::create_dir_all(&host)?;
    // SDK resolution starts at the command's working directory, not --project.
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../global.json"),
        root.join("global.json"),
    )?;
    std::fs::write(
        root.join("NuGet.Config"),
        "<configuration><packageSources><clear/></packageSources></configuration>",
    )?;
    std::fs::write(
        host.join("Program.cs"),
        include_str!("fixtures/filename-metadata/Host.cs.txt"),
    )?;
    std::fs::write(host.join("Harness.csproj"), CSHARP_HOST_PROJECT)?;
    Ok(())
}

fn csharp_commands(
    root: &Path,
    executable: &OsStr,
    input_node: mapping::NodeId,
    output_node: mapping::NodeId,
) -> (Command, Command) {
    let command = || {
        let mut command = Command::new(executable);
        command
            .dotnet_temp(root)
            .env("DOTNET_CLI_HOME", root.join("dotnet-home"))
            .env("DOTNET_ADD_GLOBAL_TOOLS_TO_PATH", "false")
            .env("DOTNET_NOLOGO", "1")
            .env("DOTNET_SKIP_FIRST_TIME_EXPERIENCE", "1")
            .env("DOTNET_CLI_USE_MSBUILD_SERVER", "0")
            .env("MSBUILDDISABLENODEREUSE", "1")
            .current_dir(root);
        command
    };
    let mut sdk = command();
    sdk.arg("--version");
    let mut host = command();
    host.args([
        "run",
        "--configuration",
        "Release",
        "--disable-build-servers",
        "-p:UseSharedCompilation=false",
        "-p:BuildInParallel=false",
        "-p:NuGetAudit=false",
        "-p:DisableTransitiveFrameworkReferenceDownloads=true",
        "-p:AutomaticallyUseReferenceAssemblyPackages=false",
        "--project",
    ])
    .arg(root.join("csharp/Harness/Harness.csproj"))
    .arg("--")
    .arg(input_node.to_string())
    .arg(output_node.to_string());
    (sdk, host)
}

#[test]
fn csharp_host_copies_exact_sdk_policy_and_constructs_matching_offline_commands() -> Result {
    let fixture = Fixture::new()?;
    let policy = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../global.json"))?;
    let policy_path = fixture.0.join("global.json");
    assert!(!policy_path.exists());
    // A stale or unpinned sandbox policy must be replaced, not preserved.
    std::fs::write(&policy_path, b"{}\n")?;
    assert_ne!(std::fs::read(&policy_path)?, policy);
    prepare_csharp_host(&fixture.0)?;
    assert_eq!(std::fs::read(&policy_path)?, policy);
    let feeds = std::fs::read_to_string(fixture.0.join("NuGet.Config"))?;
    let feeds = roxmltree::Document::parse(&feeds)?;
    let sources = feeds
        .descendants()
        .find(|node| node.has_tag_name("packageSources"))
        .unwrap();
    let children: Vec<_> = sources
        .children()
        .filter(roxmltree::Node::is_element)
        .collect();
    assert_eq!(children.len(), 1);
    assert!(children[0].has_tag_name("clear"));
    let project = std::fs::read_to_string(fixture.0.join("csharp/Harness/Harness.csproj"))?;
    for property in [
        "<DisableTransitiveFrameworkReferenceDownloads>true</DisableTransitiveFrameworkReferenceDownloads>",
        "<AutomaticallyUseReferenceAssemblyPackages>false</AutomaticallyUseReferenceAssemblyPackages>",
    ] {
        assert!(project.contains(property));
    }
    // Construction only: this path is deliberately never executed as an SDK.
    let executable = fixture.0.join("construction-only-dotnet");
    let (sdk, host) = csharp_commands(&fixture.0, executable.as_os_str(), 101, 102);
    assert_eq!(sdk.get_program(), executable.as_os_str());
    assert_eq!(host.get_program(), sdk.get_program());
    assert_eq!(sdk.get_current_dir(), Some(fixture.0.as_path()));
    assert_eq!(host.get_current_dir(), sdk.get_current_dir());
    assert_eq!(
        sdk.get_envs().collect::<Vec<_>>(),
        host.get_envs().collect::<Vec<_>>()
    );
    let env = host.get_envs().collect::<BTreeMap<_, _>>();
    for (key, value) in [
        ("DOTNET_ADD_GLOBAL_TOOLS_TO_PATH", "false"),
        ("DOTNET_CLI_USE_MSBUILD_SERVER", "0"),
        ("MSBUILDDISABLENODEREUSE", "1"),
        ("UseSharedCompilation", "false"),
    ] {
        assert_eq!(env[OsStr::new(key)], Some(OsStr::new(value)));
    }
    for key in ["TMPDIR", "TMP", "TEMP"] {
        assert_eq!(
            env[OsStr::new(key)],
            Some(fixture.0.join(".tmp").as_os_str())
        );
    }
    assert_eq!(
        env[OsStr::new("DOTNET_CLI_HOME")],
        Some(fixture.0.join("dotnet-home").as_os_str())
    );
    assert_eq!(
        sdk.get_args().collect::<Vec<_>>(),
        [OsStr::new("--version")]
    );
    let args = host.get_args().collect::<Vec<_>>();
    for required in [
        "--disable-build-servers",
        "-p:UseSharedCompilation=false",
        "-p:BuildInParallel=false",
        "-p:DisableTransitiveFrameworkReferenceDownloads=true",
        "-p:AutomaticallyUseReferenceAssemblyPackages=false",
    ] {
        assert!(args.contains(&OsStr::new(required)));
    }
    assert!(fixture.0.join(".tmp").is_dir());
    Ok(())
}

#[test]
#[ignore = "compiles generated Rust and C# Release consumers"]
fn composed_metadata_generated_release_hosts_preserve_values_errors_and_filenames() -> Result {
    let fixture = Fixture::new()?;
    let document = fixture.import(&metadata(31))?;
    let program = codegen::lower_document(&document)?;
    let runtime = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../codegen-runtime")
        .canonicalize()?;
    let rust = codegen_rust::emit_with_primary_edi_documents(
        &program,
        &codegen_rust::Options {
            package_name: "ferrule-generated-mapping".into(),
            runtime_dependency: codegen_rust::RuntimeDependency::Path(
                runtime.display().to_string(),
            ),
        },
    )?;
    let csharp = codegen_csharp::emit_with_primary_edi_documents(&program)?;
    for (language, artifacts) in [("rust", rust), ("csharp", csharp)] {
        for file in artifacts.files() {
            let path = fixture.0.join(language).join(file.path.as_str());
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(path, &file.contents)?;
        }
    }
    std::fs::write(
        fixture.0.join("rust/src/main.rs"),
        include_str!("fixtures/filename-metadata/Host.rs.txt")
            .replace(
                "__INPUT_NODE__",
                &document.primary_source().filename.to_string(),
            )
            .replace(
                "__OUTPUT_NODE__",
                &document.output_filename().unwrap().to_string(),
            ),
    )?;
    let mut rust = Command::new("cargo");
    rust.args([
        "run",
        "--release",
        "--offline",
        "-j",
        "1",
        "--config",
        "profile.release.incremental=false",
        "--config",
        "profile.release.debug=0",
        "--config",
        "profile.release.strip=\"symbols\"",
        "--manifest-path",
    ])
    .arg(fixture.0.join("rust/Cargo.toml"))
    .arg("--target-dir")
    .arg(fixture.0.join("rust-target"))
    .env_remove("RUSTFLAGS")
    .env_remove("CARGO_ENCODED_RUSTFLAGS");
    checked_generated_build(&fixture.0, "rust-release", &mut rust)?;
    prepare_csharp_host(&fixture.0)?;
    let executable = std::env::var_os("FERRULE_DOTNET_EXE").unwrap_or_else(|| "dotnet".into());
    let (mut sdk, mut dotnet) = csharp_commands(
        &fixture.0,
        &executable,
        document.primary_source().filename,
        document.output_filename().unwrap(),
    );
    let output = checked(
        &fixture.0,
        "csharp-sdk",
        &mut sdk,
        available_space(&fixture.0)?,
    )?;
    let policy: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.0.join("global.json"))?)?;
    assert_eq!(
        std::str::from_utf8(&output.stdout)?.trim(),
        policy["sdk"]["version"]
            .as_str()
            .ok_or("SDK global.json must declare sdk.version")?,
        "dotnet --version must select the exact global.json sdk.version"
    );
    checked_generated_build(&fixture.0, "csharp-release", &mut dotnet)?;
    Ok(())
}
