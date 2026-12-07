use codegen::{ArtifactSet, DocumentProgram, EndpointFilenamesProgram, PrimaryFilenamePlan};
use mapping::{EmptyFileSelection, PrimaryFileSelection};

use crate::{EmitError, Options, rust_string};

/// Add multi-endpoint filename evaluation to the ordinary instance library.
/// Source endpoint filenames evaluate without source instances; target endpoint
/// filenames evaluate against the loaded source(s) and shared execution context.
pub fn emit_with_endpoint_filenames(
    endpoints: &EndpointFilenamesProgram,
    options: &Options,
) -> Result<ArtifactSet, EmitError> {
    let extra_roots = endpoints
        .primary_source()
        .into_iter()
        .chain(endpoints.extra_sources().iter().map(|(_, node)| *node))
        .chain(endpoints.primary_target())
        .chain(endpoints.extra_targets().iter().map(|(_, node)| *node))
        .collect::<Vec<_>>();
    let mut files =
        crate::emit_with_extra_roots(endpoints.program(), options, &extra_roots)?.into_files();
    files
        .iter_mut()
        .find(|f| f.path.as_str() == "src/lib.rs")
        .expect("ordinary Rust mapping artifact")
        .contents
        .extend_from_slice(endpoint_filenames_code(endpoints).as_bytes());
    ArtifactSet::new(files).map_err(EmitError::from)
}

fn endpoint_filenames_code(endpoints: &EndpointFilenamesProgram) -> String {
    let has_sources = endpoints.primary_source().is_some() || !endpoints.extra_sources().is_empty();
    let has_targets = endpoints.primary_target().is_some() || !endpoints.extra_targets().is_empty();
    let mut code = String::from(
        "\n#[derive(Clone, Debug, PartialEq, Eq)]\npub struct EndpointFilenames {\n    pub primary: Option<String>,\n    pub extras: Vec<(String, String)>,\n}\n",
    );
    if has_sources || has_targets {
        code.push_str(
            "\nfn validate_endpoint_filename_value(node: u32, value: Value) -> Result<String, RuntimeError> {\n    match value {\n        Value::String(text) => {\n            codegen_runtime::validate_filename_endpoint(node, &text)?;\n            Ok(text)\n        }\n        other => Err(RuntimeError::PrimaryFilenameType {\n            node,\n            found: other.type_name(),\n        }),\n    }\n}\n",
        );
    }
    let src_param = if has_sources {
        "execution"
    } else {
        "_execution"
    };
    code.push_str(&format!(
        "\npub fn evaluate_source_endpoint_filenames({src_param}: &ExecutionContext<'_>) -> Result<EndpointFilenames, RuntimeError> {{\n"
    ));
    if has_sources {
        code.push_str(
            "    let empty = Instance::Group(Default::default());\n    let context = ScopeContext::with_execution_context(&empty, execution);\n",
        );
    }
    match endpoints.primary_source() {
        Some(node) => code.push_str(&format!(
            "    let primary = Some(validate_endpoint_filename_value({node}, expression_{node}(&context)?)?);\n"
        )),
        None => code.push_str("    let primary = None;\n"),
    }
    if endpoints.extra_sources().is_empty() {
        code.push_str("    let extras = Vec::new();\n");
    } else {
        code.push_str("    let extras = vec![\n");
        for (name, node) in endpoints.extra_sources() {
            code.push_str(&format!(
                "        ({}.to_string(), validate_endpoint_filename_value({node}, expression_{node}(&context)?)?),\n",
                rust_string(name)
            ));
        }
        code.push_str("    ];\n");
    }
    code.push_str("    Ok(EndpointFilenames { primary, extras })\n}\n");

    let (tgt_src, tgt_inputs, tgt_exec) = if has_targets {
        ("source", "inputs", "execution")
    } else {
        ("_source", "_inputs", "_execution")
    };
    code.push_str(&format!(
        "\npub fn evaluate_target_endpoint_filenames<'a>(\n    {tgt_src}: &'a Instance,\n    {tgt_inputs}: &[NamedInput<'a>],\n    {tgt_exec}: &ExecutionContext<'a>,\n) -> Result<EndpointFilenames, RuntimeError> {{\n"
    ));
    if has_targets {
        code.push_str(
            "    let inputs = validate_named_inputs(inputs)?;\n    let context = ScopeContext::with_named_inputs_and_execution_context(source, &inputs, execution);\n",
        );
    }
    match endpoints.primary_target() {
        Some(node) => code.push_str(&format!(
            "    let primary = Some(validate_endpoint_filename_value({node}, expression_{node}(&context)?)?);\n"
        )),
        None => code.push_str("    let primary = None;\n"),
    }
    if endpoints.extra_targets().is_empty() {
        code.push_str("    let extras = Vec::new();\n");
    } else {
        code.push_str("    let extras = vec![\n");
        for (name, node) in endpoints.extra_targets() {
            code.push_str(&format!(
                "        ({}.to_string(), validate_endpoint_filename_value({node}, expression_{node}(&context)?)?),\n",
                rust_string(name)
            ));
        }
        code.push_str("    ];\n");
    }
    code.push_str("    Ok(EndpointFilenames { primary, extras })\n}\n");
    code
}

/// Add source-free filename evaluation to the ordinary instance library.
/// This does not load files or expose a document-execution entry point.
pub fn emit_with_primary_filename(
    document: &DocumentProgram,
    options: &Options,
) -> Result<ArtifactSet, EmitError> {
    let mut files = crate::emit(document.program(), options)?.into_files();
    files
        .iter_mut()
        .find(|f| f.path.as_str() == "src/lib.rs")
        .expect("ordinary Rust mapping artifact")
        .contents
        .extend_from_slice(evaluator(document).as_bytes());
    ArtifactSet::new(files).map_err(EmitError::from)
}

/// The `evaluate_primary_filename` item appended to a generated library.
pub(crate) fn evaluator(document: &DocumentProgram) -> String {
    let guarded = document.program().execution_contract.is_some();
    let mut code = filename_evaluator(
        document.primary_filename(),
        "evaluate_primary_filename",
        guarded,
    );
    if let Some(filename) = document.output_filename() {
        code.push_str(&filename_evaluator(
            filename,
            "evaluate_output_filename",
            guarded,
        ));
    }
    code
}

fn filename_evaluator(filename: &PrimaryFilenamePlan, name: &str, guarded: bool) -> String {
    let expression = match filename {
        PrimaryFilenamePlan::Literal { text, .. } => {
            format!("Ok({}.to_string())", rust_string(text))
        }
        PrimaryFilenamePlan::Parameter { node, name } => format!(
            "execution.resolve_primary_filename({node}, {})",
            rust_string(name)
        ),
    };
    let parameter = if !guarded && matches!(filename, PrimaryFilenamePlan::Literal { .. }) {
        "_execution"
    } else {
        "execution"
    };
    let guard = if guarded {
        "    codegen_runtime::validate_source_contract_bindings(0, execution.runtime_parameter_count())?;\n"
    } else {
        ""
    };
    format!(
        "\n/// Resolve filename text only. No path interpretation, source loading or mapping execution.\npub fn {name}({parameter}: &ExecutionContext<'_>) -> Result<String, codegen_runtime::RuntimeError> {{\n{guard}    {expression}\n}}\n"
    )
}

/// The `PRIMARY_FILE_SELECTION` item: hosts receive the plan's selection mode
/// rather than choosing one.
pub(crate) fn selection_constant(document: &DocumentProgram) -> String {
    let selection = match document.primary_selection() {
        PrimaryFileSelection::Direct => "Direct".to_string(),
        PrimaryFileSelection::FileNameWildcard { empty } => format!(
            "FileNameWildcard {{ empty: codegen_runtime::EmptyFileSelection::{} }}",
            match empty {
                EmptyFileSelection::Refuse => "Refuse",
                EmptyFileSelection::MapNoDocuments => "MapNoDocuments",
            }
        ),
    };
    format!(
        "\n/// The plan's selection mode; hosts receive it rather than choosing one.\npub const PRIMARY_FILE_SELECTION: codegen_runtime::PrimaryFileSelection = codegen_runtime::PrimaryFileSelection::{selection};\n"
    )
}
