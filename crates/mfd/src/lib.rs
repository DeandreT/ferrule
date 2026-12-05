//! Best-effort interop with `.mfd` mapping designs.
//!
//! `.mfd` files are XML documents describing schema components (entry trees
//! with integer port keys), function components, and a flat port-to-port
//! connection graph. [`import`] converts the supported subset -- XML
//! components (resolvable XSDs incl. local includes/imports, bounded DTDs with
//! internal content-model parameter entities, attributes, simple-content
//! values, and element refs), requestless static
//! HTTP GET calls with typed XML responses, captured-response HTTP POST calls
//! with typed JSON request/response projections, JSON
//! components (JSON Schema incl. local `$ref`, or the entry tree as
//! fallback), CSV text components (inline delimiter/header settings), and EDI
//! text component graphs whose external configuration directories or adjacent
//! bounded ZIP packages compile into portable positional runtime schemas
//! (with a non-executable entry-tree fallback when no configuration resolves),
//! proto2 binary target components (typed from their referenced `.proto`),
//! single-table SQLite database components (schema introspected from the
//! referenced database when reachable), including structured XML documents
//! serialized compactly into text columns and validated local relation
//! declarations when physical foreign keys are absent, the common core functions,
//! structured XML string serializers with subtree, namespace, and declaration
//! semantics,
//! aggregates (count/sum/avg/min/max/string-join/item-at, converted to
//! collection-reducing graph nodes), bounded one-parameter aggregate templates
//! from adjacent XSLT extension modules, bounded invariant numeric-format
//! wrappers from adjacent C#/Java source, scalar arithmetic functions from
//! adjacent XQuery modules, constants, if-else, value-map, and
//! filter- and group-by-driven iteration, including filters applied to formed
//! groups -- into a
//! ferrule [`mapping::Project`], collecting a warning for every construct
//! it has to skip rather than failing. [`export`] writes a ferrule project
//! back out as a `.mfd` (plus generated XSD / JSON Schema files next to
//! it) for the exportable subset, picking each side's component family from the
//! project's instance-path extension. Static HTTP XML sources, complete
//! document-copy edges, and structured XML string serializers also round-trip
//! through their canonical components.
//! [`preflight_export`] reports known Ferrule extension dependencies and
//! captured-response behavior differences. [`ExportProfile::NativeMfd`]
//! rejects those designs before publication; ordinary [`export`] preserves
//! Ferrule's existing round-trip representation.
//! [`import_with_profile`] can require an executable project. It rejects any
//! import warning, unresolved runtime resource, or engine validation issue
//! while ordinary [`import`] keeps a partial design available for repair.
//! A source-less design driven by one opaque user call can retain that call's
//! JSON-shaped public result as a typed external input that requires a local
//! captured result instance at run time.
//!
//! The format knowledge comes from reading real `.mfd` files; nothing here
//! embeds or copies proprietary reference content. Ferrule is independent of
//! the application that produces those files.

mod canonical_function;
mod datatype;
mod design;
mod export;
mod float_cast_shape;
mod function_names;
mod import;
mod json_parser_recipe;
mod json_tuple_entries;
mod node_inputs;
mod package;
mod resource;
mod schema_location;

pub use package::{
    ExportedPackage, MAX_PACKAGE_BYTES, MAX_PACKAGE_ENTRIES, MAX_PACKAGE_FILE_BYTES,
    MAX_PACKAGE_PATH_BYTES, MfdPackage, PackageError, export_package, import_package,
};

pub use export::{
    ExportCompatibility, ExportCompatibilityFeature, ExportCompatibilityIssue, ExportProfile,
    ExportReport, export, export_pipeline, export_pipeline_with_profile, export_with_profile,
    preflight_export, preflight_pipeline_export,
};
pub use import::{
    FilenameTransportDiagnostic, ImportIssue, ImportIssueKind, ImportOptions, ImportOutcome,
    ImportProfile, ImportReport, Imported, ImportedDocument, ImportedPipeline,
    MAX_FLEXTEXT_CONFIGURATION_BYTES, assess_import, import, import_csv_document,
    import_csv_document_with_options, import_filename_document,
    import_filename_document_with_diagnostic, import_filename_document_with_options,
    import_flextext_configuration, import_pipeline, import_pipeline_with_options,
    import_with_options, import_with_profile,
};
pub use resource::PackageManifest;
pub use resource::{
    MAX_RESOURCE_BINDINGS_V1, MappingLibraryDefinitionRecordV1, MappingLibraryFunctionIdentityV1,
    ResourceBindingKindV1, ResourceBindingV1, ResourceReadRecordV1, ResourceReadSetV1,
};

use thiserror::Error;

/// Maximum UTF-8 byte length of one imported or exported `.mfd` design,
/// including embedded metadata and XML escaping. Schema siblings have their
/// own format-specific limits.
pub const MAX_MFD_DESIGN_BYTES: usize = 64 * 1024 * 1024;

/// Deepest `<entry>` nesting an imported `.mfd` design may contain, counting
/// every `<entry>` ancestor of an element. Import refuses a deeper design
/// before reading any component, so every entry-tree walker may recurse once
/// per level.
///
/// Real designs nest about 20 levels. In unoptimized AddressSanitizer
/// builds the deepest recursive entry walker uses about 4.4 KiB of stack per
/// level, and engine validation of the imported scopes, which executable
/// import runs, about 33 KiB, so a design at the limit stays within about
/// half of a default 8 MiB main thread.
pub const MAX_MFD_ENTRY_DEPTH: usize = 128;

#[derive(Debug, Error)]
pub enum MfdError {
    #[error("package refused: {0}")]
    Package(#[from] PackageError),
    #[error("cannot export owned source iteration at {scope:?}")]
    UnsupportedSourceIteration { scope: mapping::SourceScopeLocation },
    #[error("cannot export owned failure iteration in failure rule {rule}")]
    UnsupportedFailureSourceIteration { rule: usize },
    #[error("cannot export the owned driver of dynamic extra source `{source_name}`")]
    UnsupportedDynamicSourceDriver { source_name: String },
    #[error(
        "cannot export {kind} node {node} (function {function:?}): source ownership is unsupported"
    )]
    UnsupportedSourceOwnership {
        node: mapping::NodeId,
        function: Option<mapping::FunctionId>,
        kind: &'static str,
    },
    #[error(
        "cannot export the declared SQLite query of {input}: no qualified interchange representation exists"
    )]
    UnsupportedInputProfile {
        /// `primary source` or the named source.
        input: String,
        profile: &'static str,
    },
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("xml parse error: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("schema export error: {0}")]
    SchemaExport(#[from] format_xml::XmlFormatError),
    #[error("JSON schema export error: {0}")]
    JsonSchemaExport(#[from] format_json::JsonFormatError),
    #[error("not an .mfd design: {0}")]
    NotMfd(&'static str),
    #[error("cannot import: {0}")]
    UnsupportedImport(String),
    #[error(
        "invalid Ferrule XML optional metadata for entry `{entry}`: `{value}` (expected `0` or `1`)"
    )]
    InvalidXmlOptionalMetadata { entry: String, value: String },
    #[error(
        "invalid Ferrule XML required attribute metadata for entry `{entry}`: `{value}` ({reason})"
    )]
    InvalidXmlAttributeRequiredMetadata {
        entry: String,
        value: String,
        reason: &'static str,
    },
    #[error("resource resolution error: {0}")]
    Resource(String),
    #[error("cannot export: {0}")]
    Unsupported(String),
    #[error("cannot export filter/map sequence item {item}: capability is unsupported")]
    UnsupportedSequenceComposition { item: u32 },
    #[error("native .mfd export rejected: {0}")]
    IncompatibleExport(Box<ExportReport>),
    #[error("executable import rejected: {0}")]
    IncompatibleImport(Box<ImportReport>),
    #[error("JSON Schema fidelity failure: {0}")]
    SchemaFidelity(String),
}

struct EdiFormatValidator;

impl validate::FormatValidator for EdiFormatValidator {
    fn validate_boundary(
        &self,
        context: &validate::BoundaryValidationContext<'_>,
        issues: &mut Vec<validate::ValidationIssue>,
    ) {
        if let validate::BoundarySide::Target(root) = context.side {
            for message in
                format_edi::swift::validate_target_options(context.schema, context.options, root)
            {
                issues.push(validate::ValidationIssue::new(context.location, message));
            }
        }
    }

    fn validate_primary_document(
        &self,
        document: &mapping::DocumentProject,
        issues: &mut Vec<validate::ValidationIssue>,
    ) {
        for (location, message) in
            format_edi::document::validate_primary_document_boundaries(document)
        {
            issues.push(validate::ValidationIssue::new(location, message));
        }
    }
}

static MFD_FORMAT_VALIDATORS: &[&dyn validate::FormatValidator] = &[&EdiFormatValidator];

pub(crate) const fn format_validators() -> validate::FormatValidationRegistry<'static> {
    validate::FormatValidationRegistry::new(MFD_FORMAT_VALIDATORS)
}
