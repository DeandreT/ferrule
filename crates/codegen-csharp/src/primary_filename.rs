use codegen::{ArtifactSet, DocumentProgram, EndpointFilenamesProgram, PrimaryFilenamePlan};

use crate::composition::{ClassPart, Library};
use crate::{EmitError, literal};

/// Add multi-endpoint filename evaluation to the ordinary instance library.
/// Source endpoint filenames evaluate without source instances; target endpoint
/// filenames evaluate against the loaded source(s) and shared execution context.
pub fn emit_with_endpoint_filenames(
    endpoints: &EndpointFilenamesProgram,
) -> Result<ArtifactSet, EmitError> {
    let mut library = crate::library(endpoints.program())?;
    let has_sources = endpoints.primary_source().is_some() || !endpoints.extra_sources().is_empty();
    let has_targets = endpoints.primary_target().is_some() || !endpoints.extra_targets().is_empty();
    let mut code = String::from(
        "\n    public sealed record EndpointFilenameEntry(string Name, string Path);\n\
         \n    public sealed record EndpointFilenames(\n        string? Primary,\n        global::System.Collections.Generic.IReadOnlyList<EndpointFilenameEntry> Extras);\n",
    );
    if has_sources || has_targets {
        code.push_str(
            "\n    private static string ValidateEndpointFilenameValue(uint node, global::Ferrule.Runtime.FerruleValue value)\n    {\n        if (value.Kind != global::Ferrule.Runtime.FerruleValueKind.String)\n        {\n            throw new global::Ferrule.Runtime.FerruleRuntimeException(\n                global::Ferrule.Runtime.FerruleRuntimeError.PrimaryFilenameType,\n                $\"primary filename node {node} must produce a string, got {value.Kind}\",\n                node: node,\n                foundKind: value.Kind);\n        }\n        var text = value.StringValue;\n        if (text.Length == 0 || text.IndexOfAny(['*', '?']) >= 0 || global::System.Linq.Enumerable.Any(text, char.IsControl))\n        {\n            throw new global::System.InvalidOperationException(\n                $\"filename endpoint node {node} requires nonempty text without wildcards or control characters\");\n        }\n        return text;\n    }\n",
        );
    }
    code.push_str(
        "\n    public static EndpointFilenames EvaluateSourceEndpointFilenames(\n        global::Ferrule.Runtime.FerruleExecutionContext execution)\n    {\n        global::System.ArgumentNullException.ThrowIfNull(execution);\n",
    );
    if has_sources {
        code.push_str(
            "        var empty = new global::Ferrule.Runtime.FerruleGroup(global::System.Array.Empty<global::Ferrule.Runtime.FerruleField>());\n        var context = global::Ferrule.Runtime.ScopeContext.FromSource(empty, execution);\n",
        );
    }
    match endpoints.primary_source() {
        Some(node) => code.push_str(&format!(
            "        string? primary = ValidateEndpointFilenameValue({node}u, Node_{node}(context));\n"
        )),
        None => code.push_str("        string? primary = null;\n"),
    }
    if endpoints.extra_sources().is_empty() {
        code.push_str(
            "        var extras = global::System.Array.Empty<EndpointFilenameEntry>();\n",
        );
    } else {
        code.push_str("        var extras = new EndpointFilenameEntry[]\n        {\n");
        for (name, node) in endpoints.extra_sources() {
            code.push_str(&format!(
                "            new({}, ValidateEndpointFilenameValue({node}u, Node_{node}(context))),\n",
                literal::string(name)
            ));
        }
        code.push_str("        };\n");
    }
    code.push_str("        return new EndpointFilenames(primary, extras);\n    }\n");

    code.push_str(
        "\n    public static EndpointFilenames EvaluateTargetEndpointFilenames(\n        global::Ferrule.Runtime.FerruleInstance source,\n        global::System.Collections.Generic.IReadOnlyList<NamedInput> extraSources,\n        global::Ferrule.Runtime.FerruleExecutionContext execution)\n    {\n        global::System.ArgumentNullException.ThrowIfNull(source);\n        global::System.ArgumentNullException.ThrowIfNull(extraSources);\n        global::System.ArgumentNullException.ThrowIfNull(execution);\n",
    );
    if has_targets {
        code.push_str("        var context = CreateContext(source, extraSources, execution);\n");
    }
    match endpoints.primary_target() {
        Some(node) => code.push_str(&format!(
            "        string? primary = ValidateEndpointFilenameValue({node}u, Node_{node}(context));\n"
        )),
        None => code.push_str("        string? primary = null;\n"),
    }
    if endpoints.extra_targets().is_empty() {
        code.push_str(
            "        var extras = global::System.Array.Empty<EndpointFilenameEntry>();\n",
        );
    } else {
        code.push_str("        var extras = new EndpointFilenameEntry[]\n        {\n");
        for (name, node) in endpoints.extra_targets() {
            code.push_str(&format!(
                "            new({}, ValidateEndpointFilenameValue({node}u, Node_{node}(context))),\n",
                literal::string(name)
            ));
        }
        code.push_str("        };\n");
    }
    code.push_str("        return new EndpointFilenames(primary, extras);\n    }\n");

    library.add_companion(
        "GeneratedMapping.EndpointFilenames.cs",
        ClassPart::members(code),
    );
    library.into_artifacts()
}

/// Add source-free filename evaluation to the ordinary instance library.
/// This does not load files or expose a document-execution entry point.
pub fn emit_with_primary_filename(document: &DocumentProgram) -> Result<ArtifactSet, EmitError> {
    library(document)?.into_artifacts()
}

/// The ordinary library with the filename evaluator declared in a further
/// partial declaration of the mapping source.
pub(crate) fn library(document: &DocumentProgram) -> Result<Library, EmitError> {
    let mut library = crate::library(document.program())?;
    add_evaluator(&mut library, document);
    Ok(library)
}

/// Declare `EvaluatePrimaryFilename` in a further partial mapping declaration.
pub(crate) fn add_evaluator(library: &mut Library, document: &DocumentProgram) {
    add_filename_evaluator(
        library,
        document.primary_filename(),
        "EvaluatePrimaryFilename",
        document.program().execution_contract.is_some(),
    );
    if let Some(filename) = document.output_filename() {
        add_filename_evaluator(
            library,
            filename,
            "EvaluateOutputFilename",
            document.program().execution_contract.is_some(),
        );
    }
}

fn add_filename_evaluator(
    library: &mut Library,
    filename: &PrimaryFilenamePlan,
    name: &str,
    guarded: bool,
) {
    let expression = match filename {
        PrimaryFilenamePlan::Literal { text, .. } => literal::string(text),
        PrimaryFilenamePlan::Parameter { node, name } => format!(
            "execution.ResolvePrimaryFilename({node}u, {})",
            literal::string(name)
        ),
    };
    let guard = if guarded {
        "        global::Ferrule.Runtime.FerrulePrimarySourceContract.ValidateBindings(0, execution.RuntimeParameters.Count);\n"
    } else {
        ""
    };
    library.extend_mapping(format!(
        "    /// <summary>Resolve filename text only; performs no path interpretation, loading or mapping execution.</summary>\n    public static string {name}(global::Ferrule.Runtime.FerruleExecutionContext execution)\n    {{\n        global::System.ArgumentNullException.ThrowIfNull(execution);\n{guard}        return {expression};\n    }}\n"
    ));
}
