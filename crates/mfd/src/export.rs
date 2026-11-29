//! `mapping::Project` -> `.mfd` conversion for the supported subset, with
//! generated schemas and component families selected from instance paths.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ir::{SchemaKind, SchemaNode};
use mapping::{
    FormatOptions, IterationOutput, NodeId, Project, Scope, ScopeConstruction, ScopeIteration,
};

use crate::MfdError;

mod aggregate_cardinality;
mod artifact;
mod auto_number;
mod compatibility;
mod concatenation;
mod database;
mod database_query_where;
mod database_select;
mod database_where;
mod database_xml;
mod decimal_input;
mod dynamic_json;
mod edi;
mod exception;
mod exception_ordering;
mod external_source;
mod filtered_document_filename;
mod first_presence;
mod flextext;
mod flextext_parser;
mod float_cast_order;
mod function;
mod join;
mod json_parser;
mod json_schema_fidelity;
mod json_serializer;
mod mapped_sequence;
mod native_adjacency_tree;
mod native_datetime_cast;
mod native_path_hierarchy;
mod native_recursive_collect;
mod native_recursive_filter;
mod node;
mod node_frames;
mod order_decimal_output;
mod pdf;
mod pipeline;
mod position;
mod preflight;
mod protobuf;
pub(crate) mod qualified_root_view;
mod recursive;
mod schema;
mod scope;
mod scope_variable;
mod scoped_exception;
mod sequence;
mod simple_content;
mod source;
mod temperature_native;
#[cfg(test)]
mod tests;
mod xml_scalar_output;

#[cfg(test)]
mod exception_presence_tests;
#[cfg(test)]
mod filter_map_model_tests;
mod udf;
mod wildcard_exclusions;
mod wsdl;
mod xbrl;
mod xlsx;
mod xml_root_view;

use artifact::write_artifacts;
pub use compatibility::{
    ExportCompatibility, ExportCompatibilityFeature, ExportCompatibilityIssue, ExportProfile,
    ExportReport,
};
use mapped_sequence::{ScopePlans, preflight_mapped_sequences, render_edge_metadata};
pub use pipeline::{export_pipeline, export_pipeline_with_profile, preflight_pipeline_export};
use position::connect_position_roots;
use schema::{
    KeyAlloc, PortTree, RenderedSchemaComponent, Side, SideFormat, db_datasource_name,
    render_schema_component, side_format, xml_escape,
};

struct TargetExport<'a> {
    component_name: &'a str,
    schema: &'a SchemaNode,
    path: Option<&'a str>,
    options: &'a FormatOptions,
    root: &'a Scope,
    format: SideFormat,
    root_iterable: bool,
    force_root_port: bool,
    ports: PortTree,
    branches: concatenation::TargetBranches,
    mapped_scope_plans: ScopePlans,
    dynamic_json: Option<dynamic_json::TargetPlan>,
    component_uid: u32,
    sibling_suffix: String,
    default_output: bool,
    /// Keep the native default schema-location setting for a derived hint.
    schema_hint: bool,
    document_path_port: Option<u32>,
}

struct TargetSpec<'a> {
    component_name: &'a str,
    schema: &'a SchemaNode,
    path: &'a Option<String>,
    options: &'a FormatOptions,
    root: &'a Scope,
}

impl<'a> TargetExport<'a> {
    fn build(
        project: &'a Project,
        sources: &source::SourceExports<'_>,
        spec: TargetSpec<'a>,
        index: usize,
        keys: &mut KeyAlloc,
    ) -> Result<Self, MfdError> {
        let mut format = side_format(spec.path, spec.options);
        let dynamic_json = dynamic_json::TargetPlan::build(spec.schema, spec.root, sources, keys)?;
        if dynamic_json.is_some() && format != SideFormat::Json {
            if spec.path.is_some() || !dynamic_json::target_format_is_implicit(spec.options) {
                return Err(MfdError::Unsupported(
                    "computed JSON property targets conflict with a non-JSON format".into(),
                ));
            }
            format = SideFormat::Json;
        }
        let mapped_scope_plans = match dynamic_json.as_ref() {
            Some(plan) => plan.static_root().map_or_else(
                || Ok(ScopePlans::default()),
                |root| {
                    preflight_mapped_sequences(&project.graph, sources, spec.schema, root, format)
                },
            )?,
            None => {
                preflight_mapped_sequences(&project.graph, sources, spec.schema, spec.root, format)?
            }
        };
        let component_uid = u32::try_from(sources.len() + index + 2).map_err(|_| {
            MfdError::Unsupported("too many target components for .mfd export".to_string())
        })?;
        let document_path_port = spec.root.output_path().map(|_| keys.next());
        let copy_document_root = spec.root.construction == ScopeConstruction::CopyCurrentSource;
        let force_root_port = copy_document_root
            || recursive::requires_root_port(spec.root)
            || spec.root.iteration_output == IterationOutput::First;
        let mut explicit_text_ports = explicit_scope_text_ports(spec.schema, spec.root);
        explicit_text_ports.extend(mapped_scope_plans.explicit_text_ports());
        explicit_text_ports.extend(xbrl::explicit_text_ports(spec.schema, spec.options));
        let mut ports = PortTree::build_with_explicit_text(spec.schema, keys, &explicit_text_ports);
        if transposed_target(format, spec.options) {
            require_plain_record_scope(spec.root)?;
            // Every worksheet row reads the record's column from its own `n`.
            let extra_rows = spec.options.xlsx_rows.len().saturating_sub(1);
            ports.add_fanout(&["n".to_string()], extra_rows, keys);
        }
        Ok(Self {
            component_name: spec.component_name,
            schema: spec.schema,
            path: spec.path.as_deref(),
            options: spec.options,
            root: spec.root,
            format,
            root_iterable: matches!(
                format,
                SideFormat::Csv | SideFormat::FixedWidth | SideFormat::Xlsx | SideFormat::Db
            ) || (format == SideFormat::Json && spec.schema.repeating),
            force_root_port,
            ports,
            branches: concatenation::TargetBranches::build(
                spec.schema,
                spec.root,
                &project.graph,
                keys,
                &explicit_text_ports,
            ),
            mapped_scope_plans,
            dynamic_json,
            component_uid,
            sibling_suffix: if index == 0 {
                "target".to_string()
            } else {
                format!("target-{}", index + 1)
            },
            default_output: index == 0,
            schema_hint: false,
            document_path_port,
        })
    }
}

/// The legacy source path of a scope. `preflight::validate_source_ownership`
/// refuses every owned source iteration before any export pass runs, so the
/// error is unreachable for an admitted project.
fn legacy_source(scope: &Scope) -> Result<Option<&[String]>, MfdError> {
    scope.source().map_err(|_| {
        MfdError::Unsupported(
            "owned source iteration reached .mfd export after the ownership boundary".to_string(),
        )
    })
}

fn transposed_target(format: SideFormat, options: &FormatOptions) -> bool {
    format == SideFormat::Xlsx && !options.xlsx_rows.is_empty()
}

/// The reference application iterates a transposed target's Cell feeds
/// directly, so only an uncontrolled source iteration with plain field
/// bindings has an equivalent design.
fn require_plain_record_scope(root: &Scope) -> Result<(), MfdError> {
    let plain = Scope {
        iteration: root.iteration.clone(),
        bindings: root.bindings.clone(),
        ..Scope::default()
    };
    if !matches!(root.iteration, ScopeIteration::Source(_)) || *root != plain {
        return Err(MfdError::Unsupported(
            "a transposed XLSX target exports only an uncontrolled source iteration with field bindings"
                .to_string(),
        ));
    }
    Ok(())
}

fn explicit_scope_text_ports(schema: &SchemaNode, root: &Scope) -> BTreeSet<Vec<String>> {
    fn collect(
        schema: &SchemaNode,
        scope: &Scope,
        path: &mut Vec<String>,
        ports: &mut BTreeSet<Vec<String>>,
    ) {
        let pushed = !scope.target_field.is_empty();
        if pushed {
            path.push(scope.target_field.clone());
        }
        let maps_text = scope
            .bindings
            .iter()
            .any(|binding| binding.target_field == ir::XML_TEXT_FIELD);
        let has_element_content = schema
            .descendant(path)
            .is_some_and(|node| match &node.kind {
                SchemaKind::Group { children, .. } => {
                    children.iter().any(|child| !child.text && !child.attribute)
                }
                SchemaKind::Scalar { .. } | SchemaKind::ScalarUnion { .. } => false,
            });
        if maps_text && has_element_content {
            let mut text = path.clone();
            text.push(ir::XML_TEXT_FIELD.to_string());
            ports.insert(text);
        }
        for child in &scope.children {
            collect(schema, child, path, ports);
        }
        if pushed {
            path.pop();
        }
    }

    let mut ports = BTreeSet::new();
    collect(schema, root, &mut Vec::new(), &mut ports);
    ports
}

fn render_scope_source_metadata(targets: &[TargetExport<'_>]) -> String {
    fn collect(scope: &Scope, path: &mut Vec<String>, ports: &PortTree, entries: &mut String) {
        if matches!(scope.iteration, ScopeIteration::Concatenate(_)) {
            return;
        }
        if let ScopeIteration::Source(source) = &scope.iteration
            && let Some(target_key) = ports.key_for_abs(path)
            && let Ok(source) = serde_json::to_string(source)
        {
            let _ = writeln!(
                entries,
                "\t\t\t\t<scope targetkey=\"{target_key}\" source=\"{}\"/>",
                xml_escape(&source)
            );
        }
        for child in &scope.children {
            path.push(child.target_field.clone());
            collect(child, path, ports, entries);
            path.pop();
        }
    }

    let mut entries = String::new();
    for target in targets {
        collect(target.root, &mut Vec::new(), &target.ports, &mut entries);
    }
    if entries.is_empty() {
        String::new()
    } else {
        format!(
            "\t\t\t<ferrule-scope-sources version=\"1\">\n{entries}\t\t\t</ferrule-scope-sources>\n"
        )
    }
}

/// Writes an `.mfd` design and generated schema siblings, returning warnings
/// for project features that have no export representation.
///
/// This preserves Ferrule extensions. Use [`export_with_profile`] with
/// [`ExportProfile::NativeMfd`] to reject known compatibility dependencies
/// before publishing, or [`preflight_export`] to inspect them without writing.
pub fn export(project: &Project, path: &Path) -> Result<Vec<String>, MfdError> {
    export_with_profile(project, path, ExportProfile::default()).map(|report| report.warnings)
}

/// Renders and profiles the exact export without creating any output files or
/// directories. `path` determines the names of the generated schema siblings.
///
/// A native result means no known semantic extension dependencies or export
/// warnings were found; it does not certify execution in a particular reference application
/// version, resolve external resources, or run the exported mapping.
pub fn preflight_export(project: &Project, path: &Path) -> Result<ExportReport, MfdError> {
    prepare_export(project, path).map(|prepared| prepared.report)
}

/// Writes a design and its schema siblings under the selected compatibility
/// policy. Native mode rejects known Ferrule dependencies, captured-source
/// behavior differences, and lossy export warnings before publishing anything.
pub fn export_with_profile(
    project: &Project,
    path: &Path,
    profile: ExportProfile,
) -> Result<ExportReport, MfdError> {
    let prepared = prepare_export(project, path)?;
    if profile == ExportProfile::NativeMfd && !prepared.report.is_native_compatible() {
        return Err(MfdError::IncompatibleExport(Box::new(prepared.report)));
    }
    write_artifacts(
        path.parent().unwrap_or_else(|| Path::new(".")),
        prepared.artifacts,
    )?;
    Ok(prepared.report)
}

#[cfg(test)]
mod source_ownership_tests;

struct PreparedExport {
    artifacts: Vec<(PathBuf, String)>,
    report: ExportReport,
}

pub(crate) fn prepare_package(
    project: &Project,
    design_path: &str,
    profile: ExportProfile,
) -> Result<crate::ExportedPackage, MfdError> {
    let prepared = prepare_export_mode(project, Path::new(design_path), false)?;
    if profile == ExportProfile::NativeMfd && !prepared.report.is_native_compatible() {
        return Err(MfdError::IncompatibleExport(Box::new(prepared.report)));
    }
    let entries = prepared
        .artifacts
        .iter()
        .map(|(path, contents)| {
            let path = crate::package::portable_path(path)?;
            Ok((path, contents.as_bytes()))
        })
        .collect::<Result<Vec<_>, crate::PackageError>>()?;
    let package = crate::MfdPackage::new(design_path, entries)?;
    // Admit the exact emitted references, not just normalized artifact names.
    // This also covers retained metadata families outside the renderers above.
    let imported = crate::import_package(&package)?;
    let mut report = prepared.report;
    for warning in imported.warnings {
        let warning = format!("package re-import: {warning}");
        if !report.warnings.contains(&warning) {
            report.warnings.push(warning);
        }
    }
    if !report.warnings.is_empty() {
        report.compatibility = crate::ExportCompatibility::Incomplete;
    }
    if profile == ExportProfile::NativeMfd && !report.is_native_compatible() {
        return Err(MfdError::IncompatibleExport(Box::new(report)));
    }
    Ok(crate::ExportedPackage { package, report })
}

fn prepare_export(project: &Project, path: &Path) -> Result<PreparedExport, MfdError> {
    prepare_export_mode(project, path, true)
}

fn prepare_export_mode(
    project: &Project,
    path: &Path,
    filesystem: bool,
) -> Result<PreparedExport, MfdError> {
    if let Some(schema) = crate::json_tuple_entries::tuple_boundary(project)
        && !crate::json_tuple_entries::supports_projection(project)
    {
        return Err(
            format_json::JsonFormatError::UnsupportedJsonTupleFrameExport {
                schema: schema.name.clone(),
            }
            .into(),
        );
    }
    if project.execution_contract.is_some() {
        return Err(MfdError::Unsupported(
            "closed primary-source safety guards have no fail-closed .mfd export representation"
                .into(),
        ));
    }
    wildcard_exclusions::validate(project)?;
    // Derived target schema-location hints export as the native default
    // setting. Every other proof sees the unhinted project; only the target
    // renderer receives the per-target setting.
    preflight::validate_schema_hints(project)?;
    let hinted = std::iter::once(&project.target_options)
        .chain(project.extra_targets.iter().map(|target| &target.options))
        .map(|options| options.xml_schema_hints.is_some())
        .collect::<Vec<_>>();
    let original = project;
    let unhinted;
    let project = if hinted.contains(&true) {
        let mut stripped = project.clone();
        stripped.target_options.xml_schema_hints = None;
        for target in &mut stripped.extra_targets {
            target.options.xml_schema_hints = None;
        }
        unhinted = stripped;
        &unhinted
    } else {
        project
    };
    project
        .validate_xml_scalar_output()
        .map_err(|error| MfdError::Unsupported(error.to_string()))?;
    if let Some(input) = project.sqlite_read_inputs().first() {
        return Err(MfdError::UnsupportedInputProfile {
            input: match input.owner {
                mapping::SqliteReadOwner::Primary => "primary source".to_owned(),
                mapping::SqliteReadOwner::Named(name) => format!("source `{name}`"),
            },
            profile: mapping::SQLITE_READ_V1_CAPABILITY,
        });
    }
    preflight::validate_text_selection_operations(project)?;
    preflight::validate_decimal_values(project)?;
    preflight::validate_invocation_counters(project)?;
    preflight::validate_optional_parser_input_provenance(project)?;
    preflight::validate_source_ownership(project)?;
    preflight::validate_optional_presence(project)?;
    if let Some(composition) = project.filter_map_v1_descriptors().first() {
        return Err(MfdError::UnsupportedSequenceComposition {
            item: composition.item,
        });
    }
    let mut scoped_exception_branches = scoped_exception::Branches::build(project)?;
    if let Some(prepared) = qualified_root_view::prepare_export(original, path)? {
        return Ok(prepared);
    }
    let mut warnings = Vec::new();

    preflight::validate(project)?;

    let mut keys = KeyAlloc { next: 1 };
    let sources = source::SourceExports::build(project, &mut keys)?;
    let dynamic_sources = dynamic_json::SourcePlan::build(project, &sources, &mut keys)?;
    let mut targets = Vec::with_capacity(project.extra_targets.len() + 1);
    targets.push(TargetExport::build(
        project,
        &sources,
        TargetSpec {
            component_name: &project.target.name,
            schema: &project.target,
            path: &project.target_path,
            options: &project.target_options,
            root: &project.root,
        },
        0,
        &mut keys,
    )?);
    for (index, target) in project.extra_targets.iter().enumerate() {
        targets.push(TargetExport::build(
            project,
            &sources,
            TargetSpec {
                component_name: &target.name,
                schema: &target.schema,
                path: &target.path,
                options: &target.options,
                root: &target.root,
            },
            index + 1,
            &mut keys,
        )?);
    }
    for (target, hinted) in targets.iter_mut().zip(&hinted) {
        target.schema_hint = *hinted;
    }
    let first_presence = first_presence::Plan::build(&project.graph, &sources, &targets)?;
    scoped_exception_branches.validate_ports(&sources, &targets[0].ports)?;

    let native_datetime_casts = native_datetime_cast::NativeDatetimeCasts::plan(project, &targets);
    float_cast_order::validate(project, &targets)?;
    for (name, options) in sources
        .iter()
        .map(|source| (source.name, source.options))
        .chain(
            targets
                .iter()
                .map(|target| (target.component_name, target.options)),
        )
    {
        if let Some(reference) = &options.json_schema_unresolved_reference {
            warnings.push(format!(
                "JSON component `{name}` uses a generated entry-tree schema because original schema `{reference}` was unavailable at import"
            ));
        }
    }
    let primary_target = &targets[0];
    if !filesystem
        && (sources.iter().any(|source| source.format == SideFormat::Db)
            || targets.iter().any(|target| target.format == SideFormat::Db))
    {
        return Err(crate::PackageError::FilesystemResource.into());
    }
    let mixed_database_pairs = pair_mixed_databases(&sources, &targets);
    let native_database_where = database_where::NativeWhere::plan(project, &sources, &targets);
    let native_query_where =
        database_query_where::NativeQueryWhere::plan(project, &sources, &targets);
    let native_database_select =
        database_select::NativeSelect::plan(project, &sources, &targets, path, &mut keys);
    let native_database_xml =
        database_xml::DirectColumns::plan(project, &sources, &targets, &mixed_database_pairs);
    let native_order_decimal =
        order_decimal_output::NativeOrderDecimal::plan(project, &sources, &targets);
    let native_group_fahrenheit =
        temperature_native::NativeGroupFahrenheit::plan(project, &sources, &targets);
    let native_path_hierarchy =
        native_path_hierarchy::NativePathHierarchy::plan(project, &sources, &targets, path);
    let native_adjacency_tree =
        native_adjacency_tree::NativeAdjacencyTree::plan(project, &sources, &targets, path);
    let native_recursive_filter =
        native_recursive_filter::NativeRecursiveFilter::plan(project, &sources, &targets, path);
    let native_recursive_collect =
        native_recursive_collect::NativeRecursiveCollect::plan(project, &sources, &targets, path);

    let mut node_out_key: BTreeMap<NodeId, u32> = BTreeMap::new();
    let mut components = String::new();
    let mut edges: Vec<(u32, u32)> = Vec::new();
    let mut structural_edges = BTreeSet::new();
    let mut uid = u32::try_from(sources.len() + targets.len() + 2)
        .map_err(|_| MfdError::Unsupported("too many components for .mfd export".to_string()))?
        .max(100);
    let user_functions = udf::Exports::build(project, &mut keys, &mut uid)?;
    let joins = join::render(join::RenderJoinArgs {
        project,
        sources: &sources,
        target_ports: &primary_target.ports,
        target_root_iterable: primary_target.root_iterable,
        keys: &mut keys,
        uid: &mut uid,
        node_out_key: &mut node_out_key,
        components: &mut components,
        edges: &mut edges,
        structural_edges: &mut structural_edges,
        warnings: &mut warnings,
    })?;
    let mut blocked_nodes = dynamic_sources.owned_nodes().clone();
    blocked_nodes.extend(exception::absorbed_filter_nodes(project)?);
    blocked_nodes.extend(scoped_exception_branches.owned_nodes());
    if let Some(plan) = &native_database_where {
        blocked_nodes.extend(plan.absorbed_nodes());
    }
    if let Some(plan) = &native_query_where {
        blocked_nodes.extend(plan.absorbed_nodes());
    }
    if let Some(plan) = &native_database_select {
        blocked_nodes.extend(plan.absorbed_nodes());
        plan.seed_alias(&mut node_out_key);
    }
    if let Some(plan) = &native_order_decimal {
        blocked_nodes.extend(plan.absorbed_nodes());
        plan.seed_aliases(&mut node_out_key);
    }
    if let Some(plan) = &native_group_fahrenheit {
        blocked_nodes.extend(plan.absorbed_nodes());
    }
    if let Some(plan) = &native_recursive_filter {
        blocked_nodes.insert(plan.predicate_node());
    }
    if let Some(plan) = &native_recursive_collect {
        blocked_nodes.extend(plan.absorbed_nodes());
    }
    for target in &targets {
        blocked_nodes.extend(target.mapped_scope_plans.absorbed_nodes());
    }
    recursive::seed_context_fields(project, &sources, &mut node_out_key);
    let node::RenderedNodes {
        position_inputs,
        sequence_context_pins,
        siblings: node_siblings,
        json_parser_outputs,
        whole_sequence_inputs,
    } = node::render(node::RenderArgs {
        project,
        sources: &sources,
        joins: &joins,
        keys: &mut keys,
        uid: &mut uid,
        node_out_key: &mut node_out_key,
        components: &mut components,
        edges: &mut edges,
        structural_edges: &mut structural_edges,
        warnings: &mut warnings,
        blocked_nodes: &blocked_nodes,
        native_recursive_collect_item: native_recursive_collect
            .as_ref()
            .map(|plan| plan.item_node()),
        native_database_xml: &native_database_xml,
        native_datetime_casts: native_datetime_casts.calls(),
        mfd_path: path,
        user_functions: &user_functions,
    })?;
    json_parser::ensure_provenance_emitted(&project.graph, &json_parser_outputs)?;
    joins.connect_computed_keys(&node_out_key, &mut edges, &mut structural_edges)?;
    if let Some(plan) = &native_group_fahrenheit {
        plan.seed_aliases(&mut node_out_key)?;
    }
    dynamic_sources.render_nodes(
        &mut keys,
        &mut uid,
        &mut node_out_key,
        &mut components,
        &mut edges,
    )?;
    for target in &targets {
        let (Some(node), Some(to)) = (target.root.output_path(), target.document_path_port) else {
            continue;
        };
        let from = node_out_key.get(&node).copied().ok_or_else(|| {
            MfdError::Unsupported(format!(
                "dynamic target path references unexported node {node}"
            ))
        })?;
        let from = filtered_document_filename::append(filtered_document_filename::RenderArgs {
            project,
            root: target.root,
            schema: target.schema,
            from,
            keys: &mut keys,
            uid: &mut uid,
            components: &mut components,
            edges: &mut edges,
            sources: &sources,
        })?;
        edges.push((from, to));
    }
    for source in sources.iter() {
        let Some(node) = source.dynamic_path_node else {
            continue;
        };
        let from = node_out_key.get(&node).copied().ok_or_else(|| {
            MfdError::Unsupported(format!(
                "dynamic extra source `{}` references an unexported path node {node}",
                source.name
            ))
        })?;
        let to = source
            .ports
            .required_key_for_abs(&[], "dynamic source path input")?;
        edges.push((from, to));
    }

    let mut scope_components = String::new();
    let mut position_contexts: BTreeMap<NodeId, Option<u32>> = BTreeMap::new();
    for pins in sequence_context_pins {
        if let Some((predicate, input)) = pins.predicate {
            match node_out_key.get(&predicate) {
                Some(&predicate_output) => edges.push((predicate_output, input)),
                None => warnings.push(format!(
                    "generated-sequence predicate references unexported node {predicate}; connection skipped"
                )),
            }
        }
        connect_position_roots(
            pins.predicate
                .iter()
                .map(|(predicate, _)| *predicate)
                .chain(pins.expression),
            None,
            true,
            pins.sequence_output,
            &project.graph,
            &position_inputs,
            &mut position_contexts,
            &mut edges,
            &mut warnings,
        );
    }
    let mut exception_branches = exception::Branches::new(project)?;
    let mut native_path_hierarchy_definition = None;
    let mut native_adjacency_tree_definition = None;
    let mut native_recursive_filter_definition = None;
    let mut native_recursive_collect_definition = None;
    for (target_index, target) in targets.iter().enumerate() {
        let prior_position_contexts = position_contexts.clone();
        let native_scope = if target_index == 0 {
            native_database_where
                .as_ref()
                .map(|plan| plan.scope_without_controls(target.root))
                .or_else(|| {
                    native_query_where
                        .as_ref()
                        .map(|plan| plan.scope_with_residual(target.root))
                })
                .or_else(|| {
                    native_database_select
                        .as_ref()
                        .map(|plan| plan.scope_without_filter(target.root))
                })
        } else {
            None
        };
        let static_root = target
            .dynamic_json
            .as_ref()
            .map_or(Some(target.root), dynamic_json::TargetPlan::static_root);
        let static_root = native_scope.as_ref().or(static_root);
        if let Some(static_root) = static_root {
            if target_index == 0
                && let Some(plan) = &native_path_hierarchy
            {
                native_path_hierarchy_definition = Some(plan.render(
                    &mut keys,
                    &mut uid,
                    &mut scope_components,
                    &mut edges,
                    &mut structural_edges,
                )?);
            } else if target_index == 0
                && let Some(plan) = &native_adjacency_tree
            {
                native_adjacency_tree_definition = Some(plan.render(
                    &mut keys,
                    &mut uid,
                    &mut scope_components,
                    &mut edges,
                    &mut structural_edges,
                ));
            } else if target_index == 0
                && let Some(plan) = &native_recursive_filter
            {
                native_recursive_filter_definition = Some(plan.render(
                    &mut keys,
                    &mut uid,
                    &node_out_key,
                    &mut scope_components,
                    &mut edges,
                    &mut structural_edges,
                )?);
            } else if target_index == 0
                && let Some(plan) = &native_recursive_collect
            {
                native_recursive_collect_definition = Some(plan.render(
                    &mut keys,
                    &mut uid,
                    &node_out_key,
                    &mut scope_components,
                    &mut edges,
                    &mut structural_edges,
                )?);
            } else {
                recursive::render_construction(recursive::RenderArgs {
                    scope: static_root,
                    sources: &sources,
                    target_ports: &target.ports,
                    node_out_key: &node_out_key,
                    keys: &mut keys,
                    uid: &mut uid,
                    components: &mut scope_components,
                    edges: &mut edges,
                })?;
            }
            if target_index == 0 && native_recursive_collect.is_some() {
                continue;
            }
            scope::connect(scope::ConnectArgs {
                scope: static_root,
                sources: &sources,
                target_ports: &target.ports,
                target_root_iterable: target.root_iterable,
                graph: &project.graph,
                node_out_key: &node_out_key,
                position_inputs: &position_inputs,
                position_contexts: &mut position_contexts,
                keys: &mut keys,
                uid: &mut uid,
                components: &mut scope_components,
                edges: &mut edges,
                warnings: &mut warnings,
                structural_edges: &mut structural_edges,
                mapped_scope_plans: &target.mapped_scope_plans,
                joins: &joins,
                target_branches: &target.branches,
                exception_branches: &mut exception_branches,
                scoped_exception_branches: &mut scoped_exception_branches,
            })?;
        }
        if let Some(plan) = &target.dynamic_json {
            plan.connect(dynamic_json::ConnectArgs {
                sources: &sources,
                graph: &project.graph,
                node_out_key: &node_out_key,
                position_inputs: &position_inputs,
                position_contexts: &mut position_contexts,
                keys: &mut keys,
                uid: &mut uid,
                components: &mut scope_components,
                edges: &mut edges,
                warnings: &mut warnings,
            })?;
        }
        if target_index > 0
            && position_contexts.iter().any(|(node, context)| {
                context.is_none()
                    && prior_position_contexts
                        .get(node)
                        .is_none_or(|prior| prior.is_some())
            })
        {
            return Err(MfdError::Unsupported(
                "an additional target evaluates a position node in more than one iteration context"
                    .to_string(),
            ));
        }
    }
    if let Some(plan) = &native_database_where {
        plan.connect(
            &node_out_key,
            &mut keys,
            &mut uid,
            &mut components,
            &mut edges,
        )?;
    }
    if let Some(plan) = &native_query_where {
        plan.connect(
            &node_out_key,
            &mut keys,
            &mut uid,
            &mut components,
            &mut edges,
        )?;
    }
    if let Some(plan) = &native_database_select {
        plan.render_catalog(&mut uid, &mut components, &mut edges, &node_out_key)?;
    }
    exception_branches.render(exception::RenderArgs {
        graph: &project.graph,
        node_out_key: &node_out_key,
        position_contexts: &position_contexts,
        keys: &mut keys,
        uid: &mut uid,
        components: &mut scope_components,
        edges: &mut edges,
    })?;
    scoped_exception_branches.render(exception::RenderArgs {
        graph: &project.graph,
        node_out_key: &node_out_key,
        position_contexts: &position_contexts,
        keys: &mut keys,
        uid: &mut uid,
        components: &mut scope_components,
        edges: &mut edges,
    })?;
    for (id, input) in &position_inputs {
        if !position_contexts.contains_key(id) {
            warnings.push(format!(
                "position node {id} has no matching iteration scope; its context input {input} is unconnected"
            ));
        }
    }
    components.push_str(&scope_components);
    if let Some(plan) = &native_group_fahrenheit {
        plan.connect_group_key(
            &targets[0],
            &sources,
            &node_out_key,
            &mut keys,
            &mut components,
            &mut edges,
        )?;
    }
    native_database_xml.mark_structural_edges(&edges, &mut structural_edges)?;
    for source in sources.iter() {
        if source.format == SideFormat::Xlsx && xlsx::is_transposed_source(source.options) {
            xlsx::connect_transposed_source(xlsx::TransposedSourceWiring {
                schema: source.schema,
                options: source.options,
                ports: &source.ports,
                keys: &mut keys,
                uid: &mut uid,
                components: &mut components,
                edges: &mut edges,
                structural_edges: &mut structural_edges,
                whole_sequence_inputs: &whole_sequence_inputs,
            })?;
        }
    }

    // Database components reference a mapping-level datasource.
    let mut datasources: Vec<(String, String, BTreeSet<String>)> = Vec::new();
    for (format, instance, schema) in sources
        .iter()
        .map(|source| (source.format, source.path, source.schema))
        .chain(
            targets
                .iter()
                .map(|target| (target.format, target.path, target.schema)),
        )
    {
        if format == SideFormat::Db
            && let Some(conn) = instance
        {
            let name = db_datasource_name(Some(conn));
            let relations = database::local_relation_elements(schema)?;
            if let Some((_, _, existing)) = datasources
                .iter_mut()
                .find(|(existing, _, _)| *existing == name)
            {
                existing.extend(relations);
            } else {
                datasources.push((name, conn.to_string(), relations));
            }
        }
    }
    let resources = if datasources.is_empty() {
        "\t<resources/>\n".to_string()
    } else {
        let mut resources = String::from("\t<resources>\n\t\t<datasources>\n");
        for (name, conn, relations) in &datasources {
            let local_view = native_database_select
                .as_ref()
                .filter(|plan| plan.datasource() == name)
                .map_or_else(String::new, database_select::NativeSelect::local_view);
            let connection = if relations.is_empty() && local_view.is_empty() {
                format!(
                    "\t\t\t\t<database_connection database_kind=\"SQLite\" import_kind=\"SQLite\" ConnectionString=\"{}\" name=\"{}\" path=\"{}\"/>\n",
                    xml_escape(conn),
                    xml_escape(name),
                    xml_escape(name),
                )
            } else {
                let relation_storage = if relations.is_empty() {
                    String::new()
                } else {
                    format!(
                        "\t\t\t\t\t<LocalRelationsStorage>\n{}\t\t\t\t\t</LocalRelationsStorage>\n",
                        relations.iter().cloned().collect::<String>()
                    )
                };
                format!(
                    "\t\t\t\t<database_connection database_kind=\"SQLite\" import_kind=\"SQLite\" ConnectionString=\"{}\" name=\"{}\" path=\"{}\">\n\
                     {relation_storage}{local_view}\
                     \t\t\t\t</database_connection>\n",
                    xml_escape(conn),
                    xml_escape(name),
                    xml_escape(name),
                )
            };
            let _ = write!(
                resources,
                "\t\t\t<datasource name=\"{0}\">\n\
                 \t\t\t\t<properties JDBCDriver=\"org.sqlite.JDBC\" JDBCDatabaseURL=\"jdbc:sqlite:{1}\" DBDataSource=\"{1}\" DBCatalog=\"main\"/>\n\
                 {connection}\
                 \t\t\t</datasource>\n",
                xml_escape(name),
                xml_escape(conn),
            );
        }
        resources.push_str("\t\t</datasources>\n\t</resources>\n");
        resources
    };
    let used_ports = edges
        .iter()
        .flat_map(|(from, to)| [*from, *to])
        .collect::<BTreeSet<_>>();
    let scope_source_metadata = render_scope_source_metadata(&targets);

    let mut out = String::new();
    let _ = write!(
        out,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <mapping version=\"22\" ferrule-primary-source=\"{}\">\n\
         {resources}\
         \t<component name=\"defaultmap\" uid=\"1\" editable=\"1\">\n\
         \t\t{}\n\
         \t\t<structure>\n\
         {scope_source_metadata}\
         \t\t\t<children>\n",
        sources.primary_component_uid(),
        wsdl::mapping_properties(project)
            .unwrap_or_else(|| "<properties SelectedLanguage=\"builtin\"/>".to_string())
    );
    let mut source_components = Vec::with_capacity(sources.len());
    for (source_index, source) in sources.iter().enumerate() {
        if mixed_database_pairs
            .iter()
            .any(|(paired_source, _)| *paired_source == source_index)
        {
            continue;
        }
        let mut rendered = if let Some(plan) = native_database_select
            .as_ref()
            .filter(|plan| plan.owns_source(source.component_uid))
        {
            plan.render_source()
        } else if let Some(rendered) =
            dynamic_json::render_source(dynamic_json::RenderSourceArgs {
                plan: &dynamic_sources,
                source_index,
                schema: source.schema,
                ports: &source.ports,
                instance_path: source.path,
                json_lines: source.options.json_lines,
                unresolved_schema_reference: source
                    .options
                    .json_schema_unresolved_reference
                    .as_deref(),
                mfd_path: path,
                component_name: source.name,
                component_uid: source.component_uid,
                sibling_suffix: &source.sibling_suffix,
            })?
        {
            rendered
        } else if source.options.external_source.is_some() {
            if matches!(
                source
                    .options
                    .external_source
                    .as_ref()
                    .map(mapping::ExternalSourceOptions::origin),
                Some(mapping::ExternalSourceOrigin::UserFunction { .. })
            ) {
                external_source::render_user_function(external_source::RenderUserFunctionArgs {
                    component_name: source.name,
                    schema: source.schema,
                    ports: &source.ports,
                    options: source.options,
                    instance_path: source.path,
                    mfd_path: path,
                    sibling_suffix: &source.sibling_suffix,
                    uid: source.component_uid,
                })?
            } else {
                let request_suffix = format!("{}-request", source.sibling_suffix);
                let request_schema = external_source::request_schema_artifact(
                    source.options,
                    path,
                    &request_suffix,
                )?;
                let xml = external_source::render_http_post(external_source::RenderHttpPostArgs {
                    component_name: source.name,
                    response_schema: source.schema,
                    response_ports: &source.ports,
                    request_ports: source.request_ports.as_ref(),
                    request_schema_file: request_schema
                        .as_ref()
                        .map(|artifact| artifact.file_name.as_str()),
                    options: source.options,
                    url: source.path,
                    uid: source.component_uid,
                })?;
                RenderedSchemaComponent {
                    xml,
                    siblings: request_schema
                        .into_iter()
                        .map(|artifact| schema::GeneratedSibling {
                            path: artifact.path,
                            contents: artifact.contents,
                        })
                        .collect(),
                }
            }
        } else {
            let root_key = source.ports.key_for_abs(&[]);
            render_schema_component(
                source.schema,
                source.format,
                &source.ports,
                Side::Source,
                source.path,
                source.options,
                path,
                root_key.is_some_and(|key| used_ports.contains(&key)),
                source.dynamic_path_node.is_some(),
                None,
                source.name,
                source.component_uid,
                &source.sibling_suffix,
                false,
                false,
                &used_ports,
                source.document_path_port,
                filesystem,
            )?
        };
        if source_index == 0
            && let Some(plan) = &native_order_decimal
        {
            plan.apply_to_source(&mut rendered)?;
        }
        out.push_str(&rendered.xml);
        source_components.push(rendered);
    }
    for &(source_index, target_index) in &mixed_database_pairs {
        let source = sources.iter().nth(source_index).ok_or_else(|| {
            MfdError::Unsupported("internal mixed database source is missing".into())
        })?;
        let target = targets.get(target_index).ok_or_else(|| {
            MfdError::Unsupported("internal mixed database target is missing".into())
        })?;
        let rendered = database::render_mixed(database::RenderMixedArgs {
            schema: source.schema,
            source_ports: &source.ports,
            target_ports: &target.ports,
            target_branches: &target.branches,
            instance_path: source.path,
            component_name: target.component_name,
            component_uid: source.component_uid,
            default_output: target.default_output,
            used_ports: &used_ports,
        })?;
        out.push_str(&rendered.xml);
        source_components.push(rendered);
    }
    let mut target_components = Vec::with_capacity(targets.len());
    for (target_index, target) in targets.iter().enumerate() {
        if mixed_database_pairs
            .iter()
            .any(|(_, paired_target)| *paired_target == target_index)
        {
            continue;
        }
        let mut rendered = if let Some(plan) = &target.dynamic_json {
            dynamic_json::render_target(dynamic_json::RenderTargetArgs {
                plan,
                schema: target.schema,
                ports: &target.ports,
                instance_path: target.path,
                json_lines: target.options.json_lines,
                unresolved_schema_reference: target
                    .options
                    .json_schema_unresolved_reference
                    .as_deref(),
                mfd_path: path,
                component_name: target.component_name,
                component_uid: target.component_uid,
                sibling_suffix: &target.sibling_suffix,
                default_output: target.default_output,
            })?
        } else {
            render_schema_component(
                target.schema,
                target.format,
                &target.ports,
                Side::Target,
                target.path,
                target.options,
                path,
                target.force_root_port || (target_index == 0 && native_recursive_collect.is_some()),
                false,
                Some(&target.branches),
                target.component_name,
                target.component_uid,
                &target.sibling_suffix,
                target.default_output,
                target.schema_hint,
                &used_ports,
                target.document_path_port,
                filesystem,
            )?
        };
        native_datetime_casts.apply_to_target(target_index, target.schema, &mut rendered)?;
        xml_scalar_output::apply(
            target.schema,
            target.options.xml_scalar_output.as_ref(),
            &mut rendered,
        )?;
        native_database_xml.apply_to_target(
            target_index,
            path,
            &target.sibling_suffix,
            &mut rendered,
        )?;
        if target_index == 0
            && let Some(plan) = &native_group_fahrenheit
        {
            plan.apply_to_target(&mut rendered, target)?;
        }
        out.push_str(&rendered.xml);
        target_components.push(rendered);
    }
    out.push_str(&components);
    for target in &targets {
        if transposed_target(target.format, target.options) {
            xlsx::connect_transposed_target(&target.ports, &mut edges, &mut structural_edges);
        }
    }
    let (structural_edge_keys, edge_metadata) = render_edge_metadata(&structural_edges, &mut keys);
    let _ = write!(
        out,
        "\t\t\t</children>\n\t\t\t<graph directed=\"1\">\n{edge_metadata}\t\t\t\t<vertices>\n"
    );
    let mut by_from: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (from, to) in edges {
        by_from.entry(from).or_default().push(to);
    }
    for (from, tos) in by_from {
        let _ = write!(
            out,
            "\t\t\t\t\t<vertex vertexkey=\"{from}\">\n\t\t\t\t\t\t<edges>\n"
        );
        for to in tos {
            if let Some(edge_key) = structural_edge_keys.get(&(from, to)) {
                let _ = writeln!(
                    out,
                    "\t\t\t\t\t\t\t<edge vertexkey=\"{to}\" edgekey=\"{edge_key}\"/>"
                );
            } else {
                let _ = writeln!(out, "\t\t\t\t\t\t\t<edge vertexkey=\"{to}\"/>");
            }
        }
        out.push_str("\t\t\t\t\t\t</edges>\n\t\t\t\t\t</vertex>\n");
    }
    out.push_str("\t\t\t\t</vertices>\n\t\t\t</graph>\n\t\t</structure>\n\t</component>\n");
    if let Some(plan) = &native_order_decimal {
        out.push_str(&plan.definition(&mut uid));
    }
    if let Some(plan) = &native_group_fahrenheit {
        out.push_str(&plan.definition(&user_functions, &mut uid)?);
    }
    if let Some(definition) = native_path_hierarchy_definition {
        out.push_str(&definition);
    }
    if let Some(definition) = native_adjacency_tree_definition {
        out.push_str(&definition);
    }
    if let Some(definition) = native_recursive_filter_definition {
        out.push_str(&definition);
    }
    if let Some(definition) = native_recursive_collect_definition {
        out.push_str(&definition);
    }
    out.push_str(user_functions.declarations());
    out.push_str("</mapping>\n");
    crate::design::validate_export(&out)?;
    let (rewritten, text_issues) =
        simple_content::rewrite(&out, project, &sources, &targets, &node_out_key)?;
    out = rewritten;
    let (rewritten, resolved_positions, selector_warnings) =
        scope_variable::rewrite_controlled_positions(&out, project, &sources, &mut keys, &mut uid)?;
    out = rewritten;
    warnings.extend(selector_warnings);
    for (id, input) in &position_inputs {
        if resolved_positions.contains(input) {
            let obsolete = format!(
                "position node {id} is used in multiple iteration stages or scopes; its first context connection was kept"
            );
            warnings.retain(|warning| warning != &obsolete);
        }
    }
    crate::design::validate_export(&out)?;

    let mut artifacts = Vec::new();
    artifacts.extend(
        node_siblings
            .into_iter()
            .map(|sibling| (sibling.path, sibling.contents)),
    );
    for sibling in source_components
        .into_iter()
        .chain(target_components)
        .flat_map(|component| component.siblings)
    {
        artifacts.push((sibling.path, sibling.contents));
    }
    let (rewritten, first_presence_issues) = first_presence.rewrite(&out)?;
    out = rewritten;
    crate::design::validate_export(&out)?;
    let root_view_issues = xml_root_view::issues(&out, &sources, &targets)?;
    let mut report = compatibility::profile(&out, warnings, path, &artifacts)?;
    if let Some(issue) = exception_ordering::issue(project) {
        report.issues.push(issue);
        if report.compatibility == ExportCompatibility::NativeMfd {
            report.compatibility = ExportCompatibility::FerruleExtensions;
        }
    }
    if !first_presence_issues.is_empty() || !text_issues.is_empty() || !root_view_issues.is_empty()
    {
        report.issues.extend(root_view_issues);
        report.issues.extend(text_issues);
        report.issues.extend(first_presence_issues);
        if report.compatibility == ExportCompatibility::NativeMfd {
            report.compatibility = ExportCompatibility::FerruleExtensions;
        }
    }
    // Publish the design after its schema siblings reach their final paths.
    artifacts.push((path.to_path_buf(), out));
    Ok(PreparedExport { artifacts, report })
}

fn pair_mixed_databases(
    sources: &source::SourceExports<'_>,
    targets: &[TargetExport<'_>],
) -> Vec<(usize, usize)> {
    let mut claimed_targets = BTreeSet::new();
    sources
        .iter()
        .enumerate()
        .filter_map(|(source_index, source)| {
            if source.format != SideFormat::Db || source.dynamic_path_node.is_some() {
                return None;
            }
            let target_index = targets
                .iter()
                .enumerate()
                .find_map(|(target_index, target)| {
                    (!claimed_targets.contains(&target_index)
                        && target.format == SideFormat::Db
                        && source.path == target.path
                        && database_target_view_compatible(source.schema, target.schema)
                        && source.options == target.options)
                        .then_some(target_index)
                })?;
            claimed_targets.insert(target_index);
            Some((source_index, target_index))
        })
        .collect()
}

fn database_target_view_compatible(source: &ir::SchemaNode, target: &ir::SchemaNode) -> bool {
    if source == target {
        return true;
    }
    let Some(source) = schema::db_layout(source) else {
        return false;
    };
    let Some(target) = schema::db_layout(target) else {
        return false;
    };
    let source_tables = match source {
        schema::DbLayout::Table(table) => vec![table],
        schema::DbLayout::Database(tables) => tables.iter().collect(),
    };
    let target_tables = match target {
        schema::DbLayout::Table(table) => vec![table],
        schema::DbLayout::Database(tables) => tables.iter().collect(),
    };
    target_tables.iter().all(|target| {
        source_tables
            .iter()
            .any(|source| source.name == target.name && source.kind == target.kind)
    })
}

#[cfg(test)]
mod owned_collection_tests;
