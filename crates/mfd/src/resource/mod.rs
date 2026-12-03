//! Canonical, package-confined resource resolution for `.mfd` imports.

mod bindings;
mod manifest;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use crate::MfdError;
use sha2::{Digest, Sha256};

pub(crate) use bindings::validate as validate_bindings;
pub(crate) use bindings::{BindingSession, BoundResource};
pub use bindings::{
    MAX_RESOURCE_BINDINGS_V1, MappingLibraryDefinitionRecordV1, MappingLibraryFunctionIdentityV1,
    ResourceBindingKindV1, ResourceBindingV1, ResourceReadRecordV1, ResourceReadSetV1,
};
pub use manifest::PackageManifest;

/// Filesystem boundary shared by every resource referenced from one mapping.
#[derive(Debug)]
pub(crate) struct ResourceResolver {
    mapping_path: PathBuf,
    mapping_directory: PathBuf,
    package_root: PathBuf,
    explicit_package_root: bool,
    edi_catalog_roots: Vec<PathBuf>,
    json_schema_catalog_roots: Vec<PathBuf>,
    resource_refusals: RefCell<BTreeSet<String>>,
    strict_edi_message_selection: bool,
    unconsumed_edi_selection: RefCell<Option<String>>,
    bindings: Option<BindingSession>,
    design_snapshot: Option<String>,
    readset: Option<ResourceReadSetV1>,
    package: Option<std::rc::Rc<crate::package::PackageReader>>,
}

impl ResourceResolver {
    pub(crate) fn new(mapping_path: &Path, package_root: Option<&Path>) -> Result<Self, MfdError> {
        let explicit_package_root = package_root.is_some();
        let mapping_path = std::fs::canonicalize(mapping_path).map_err(|error| {
            MfdError::Resource(format!(
                "could not canonicalize mapping `{}` ({error})",
                mapping_path.display()
            ))
        })?;
        let mapping_directory = mapping_path
            .parent()
            .ok_or_else(|| MfdError::Resource("mapping has no parent directory".to_string()))?
            .to_path_buf();
        let package_root = std::fs::canonicalize(package_root.unwrap_or(&mapping_directory))
            .map_err(|error| {
                MfdError::Resource(format!(
                    "could not canonicalize package root `{}` ({error})",
                    package_root.unwrap_or(&mapping_directory).display()
                ))
            })?;
        if !package_root.is_dir() {
            return Err(MfdError::Resource(format!(
                "package root `{}` is not a directory",
                package_root.display()
            )));
        }
        if !mapping_path.starts_with(&package_root) {
            return Err(MfdError::Resource(format!(
                "mapping `{}` is outside package root `{}`",
                mapping_path.display(),
                package_root.display()
            )));
        }
        Ok(Self {
            mapping_path,
            mapping_directory,
            package_root,
            explicit_package_root,
            edi_catalog_roots: Vec::new(),
            json_schema_catalog_roots: Vec::new(),
            resource_refusals: RefCell::default(),
            strict_edi_message_selection: false,
            unconsumed_edi_selection: RefCell::default(),
            bindings: None,
            design_snapshot: None,
            readset: None,
            package: None,
        })
    }

    /// Requires every EDI message selection to be consumed by its compiled
    /// configuration. Only the explicit filename-document route opts in.
    pub(crate) fn with_strict_edi_message_selection(mut self) -> Self {
        self.strict_edi_message_selection = true;
        self
    }

    /// Records a selected message type that the compiled EDI configuration did
    /// not consume. Only a strict resolver keeps it; the first one is reported.
    pub(crate) fn record_unconsumed_edi_selection(&self, selected: &str) {
        if self.strict_edi_message_selection {
            self.unconsumed_edi_selection
                .borrow_mut()
                .get_or_insert_with(|| selected.to_string());
        }
    }

    pub(crate) fn unconsumed_edi_selection(&self) -> Option<String> {
        self.unconsumed_edi_selection.borrow().clone()
    }

    pub(crate) fn from_package(package: &crate::MfdPackage) -> Result<Self, MfdError> {
        let root = crate::package::virtual_root().to_path_buf();
        let mapping_path = root.join(package.design_path());
        let mapping_directory = mapping_path
            .parent()
            .ok_or(crate::PackageError::InvalidPath)?
            .to_path_buf();
        Ok(Self {
            design_snapshot: Some(package.text(Path::new(package.design_path()))?),
            package: Some(std::rc::Rc::new(crate::package::PackageReader::new(
                package,
            ))),
            mapping_path,
            mapping_directory,
            package_root: root,
            explicit_package_root: true,
            edi_catalog_roots: Vec::new(),
            json_schema_catalog_roots: Vec::new(),
            resource_refusals: RefCell::default(),
            strict_edi_message_selection: false,
            unconsumed_edi_selection: RefCell::default(),
            bindings: None,
            readset: None,
        })
    }

    pub(crate) fn package(&self) -> Option<&std::rc::Rc<crate::package::PackageReader>> {
        self.package.as_ref()
    }

    pub(crate) fn static_input(&self, stored: &str) -> String {
        if self.package.is_some() {
            stored.to_owned()
        } else {
            crate::import::instance_path::resolve_static_input(&self.mapping_path, stored)
        }
    }

    pub(crate) fn read_text(&self, path: &Path, max_bytes: u64) -> Result<String, String> {
        if let Some(package) = &self.package {
            let bytes = package.bytes(path).map_err(|error| error.to_string())?;
            if bytes.len() as u64 > max_bytes {
                return Err(package
                    .refuse(crate::PackageError::LimitExceeded)
                    .to_string());
            }
            return String::from_utf8(bytes.to_vec())
                .map_err(|_| package.refuse(crate::PackageError::InvalidText).to_string());
        }
        use std::io::Read;
        let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > max_bytes {
            return Err("resource byte limit exceeded".into());
        }
        String::from_utf8(bytes).map_err(|error| error.to_string())
    }

    pub(crate) fn with_bindings(
        mut self,
        bindings: &[ResourceBindingV1],
        readset: Option<ResourceReadSetV1>,
    ) -> Result<Self, MfdError> {
        self.readset = readset.clone();
        if !bindings.is_empty() {
            let snapshot = crate::design::read(&self.mapping_path)?;
            self.bindings = Some(BindingSession::new(
                &self.mapping_path,
                bindings,
                readset,
                Sha256::digest(snapshot.as_bytes()).into(),
            )?);
            self.design_snapshot = Some(snapshot);
        }
        Ok(self)
    }

    pub(crate) fn read_design(&self) -> Result<String, MfdError> {
        match &self.design_snapshot {
            Some(text) => Ok(text.clone()),
            None => crate::design::read(&self.mapping_path),
        }
    }

    pub(crate) fn bound_resource(
        &self,
        kind: ResourceBindingKindV1,
        reference: &str,
    ) -> Result<Option<std::rc::Rc<BoundResource>>, String> {
        match &self.bindings {
            Some(session) => session.lookup(kind, reference),
            None => Ok(None),
        }
    }

    pub(crate) fn finish_bindings(&self) -> Result<(), MfdError> {
        if let Some(package) = &self.package {
            package.finish()?;
        }
        match &self.bindings {
            Some(session) => session.finish(),
            None => Ok(()),
        }
    }

    pub(crate) fn mapping_library(
        &self,
        reference: &str,
        origin_sha256: [u8; 32],
    ) -> Result<std::rc::Rc<BoundResource>, String> {
        // Package import refuses this profile before registration. Keep a
        // second boundary here so future callers cannot acquire filesystem
        // authority from a virtual package path.
        if self.package.is_some() {
            return Err("declared mapping libraries are unsupported in immutable byte packages; no filesystem fallback".into());
        }
        if let Some(bound) =
            self.bound_resource(ResourceBindingKindV1::MappingLibrary, reference)?
        {
            return Ok(bound);
        }
        let target = self.package_relative_path(reference, "declared mapping library")?;
        BoundResource::mapping_library(
            &self.package_root,
            &self.mapping_path,
            origin_sha256,
            reference,
            &target,
            self.readset.clone(),
        )
    }

    pub(crate) fn record_mapping_library_definition(
        &self,
        record: MappingLibraryDefinitionRecordV1,
    ) -> Result<(), String> {
        self.readset.as_ref().map_or(Ok(()), |readset| {
            readset.record_mapping_library_definition(record)
        })
    }

    pub(crate) fn with_edi_catalog_roots(mut self, roots: &[PathBuf]) -> Result<Self, MfdError> {
        for root in roots {
            let canonical = std::fs::canonicalize(root).map_err(|error| {
                MfdError::Resource(format!(
                    "could not canonicalize trusted EDI catalog root `{}` ({error})",
                    root.display()
                ))
            })?;
            if !canonical.is_dir() {
                return Err(MfdError::Resource(format!(
                    "trusted EDI catalog root `{}` is not a directory",
                    canonical.display()
                )));
            }
            if !self.edi_catalog_roots.contains(&canonical) {
                self.edi_catalog_roots.push(canonical);
            }
        }
        Ok(self)
    }

    pub(crate) fn with_package_edi_catalog_roots(
        mut self,
        roots: &[PathBuf],
    ) -> Result<Self, MfdError> {
        for root in roots {
            let root = self.canonical_package_catalog_root(root, "EDI")?;
            if !self.edi_catalog_roots.contains(&root) {
                self.edi_catalog_roots.push(root);
            }
        }
        Ok(self)
    }

    pub(crate) fn mapping_path(&self) -> &Path {
        &self.mapping_path
    }

    pub(crate) fn package_root(&self) -> &Path {
        &self.package_root
    }

    /// Keeps authoritative resource failures visible across recognizers that
    /// discard their local warnings when a specialized recipe does not match.
    pub(crate) fn record_refusal(&self, message: impl Into<String>) {
        self.resource_refusals.borrow_mut().insert(message.into());
    }

    pub(crate) fn append_refusals(&self, warnings: &mut Vec<String>) {
        for message in self.resource_refusals.borrow().iter() {
            if !warnings.iter().any(|warning| warning.contains(message)) {
                warnings.push(format!("mapping resource refused: {message}"));
            }
        }
    }

    /// Resolves an adjacent extension module before its contents are opened.
    /// Missing candidates permit ordinary module discovery to continue; an
    /// existing symlink that escapes or cannot resolve is an explicit refusal.
    pub(crate) fn resolve_discovered_file(
        &self,
        candidate: &Path,
    ) -> Result<Option<PathBuf>, String> {
        if let Some(package) = &self.package {
            let relative = candidate
                .strip_prefix(crate::package::virtual_root())
                .map_err(|_| crate::PackageError::InvalidPath)
                .and_then(crate::package::portable_path)
                .map_err(|error| package.refuse(error).to_string())?;
            return Ok(package
                .package
                .get(&relative)
                .ok()
                .map(|_| candidate.to_path_buf()));
        }
        match std::fs::symlink_metadata(candidate) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(format!("could not inspect module resource ({error})")),
        }
        let canonical = std::fs::canonicalize(candidate)
            .map_err(|error| format!("could not resolve module resource ({error})"))?;
        if !canonical.starts_with(&self.package_root) {
            return Err(
                "module resource resolves outside the authorizing package root".to_string(),
            );
        }
        Ok(canonical.is_file().then_some(canonical))
    }

    pub(crate) fn edi_catalog_roots(&self) -> &[PathBuf] {
        &self.edi_catalog_roots
    }

    pub(crate) fn with_json_schema_catalog_roots(
        mut self,
        roots: &[PathBuf],
    ) -> Result<Self, MfdError> {
        for root in roots {
            let canonical = std::fs::canonicalize(root).map_err(|error| {
                MfdError::Resource(format!(
                    "could not canonicalize trusted JSON Schema catalog root `{}` ({error})",
                    root.display()
                ))
            })?;
            if !canonical.is_dir() {
                return Err(MfdError::Resource(format!(
                    "trusted JSON Schema catalog root `{}` is not a directory",
                    canonical.display()
                )));
            }
            if !self.json_schema_catalog_roots.contains(&canonical) {
                self.json_schema_catalog_roots.push(canonical);
            }
        }
        Ok(self)
    }

    pub(crate) fn with_package_json_schema_catalog_roots(
        mut self,
        roots: &[PathBuf],
    ) -> Result<Self, MfdError> {
        for root in roots {
            let root = self.canonical_package_catalog_root(root, "JSON Schema")?;
            if !self.json_schema_catalog_roots.contains(&root) {
                self.json_schema_catalog_roots.push(root);
            }
        }
        Ok(self)
    }

    fn canonical_package_catalog_root(&self, root: &Path, kind: &str) -> Result<PathBuf, MfdError> {
        let canonical = std::fs::canonicalize(root).map_err(|error| {
            MfdError::Resource(format!(
                "could not canonicalize package manifest {kind} catalog root `{}` ({error})",
                root.display()
            ))
        })?;
        if !canonical.starts_with(&self.package_root) {
            return Err(MfdError::Resource(format!(
                "package manifest {kind} catalog root `{}` resolves outside package root `{}`",
                root.display(),
                self.package_root.display()
            )));
        }
        if !canonical.is_dir() {
            return Err(MfdError::Resource(format!(
                "package manifest {kind} catalog root `{}` is not a directory",
                canonical.display()
            )));
        }
        Ok(canonical)
    }

    pub(crate) fn import_json_schema(&self, declared: &str) -> Result<ir::SchemaNode, String> {
        if let Some(package) = &self.package {
            let path = self.resolve_package_file(declared)?;
            return format_json::json_schema::import_with_byte_reader(
                &path,
                &self.package_root,
                package.clone(),
            )
            .map_err(|error| error.to_string());
        }
        if let Some(bound) = self.bound_resource(ResourceBindingKindV1::JsonSchema, declared)? {
            return bound
                .finish(format_json::json_schema::import_with_byte_reader(
                    bound.path(),
                    bound.root(),
                    bound.clone(),
                ))
                .map_err(|error| error.to_string());
        }
        let (path, root) = self.resolve_json_schema(declared)?;
        format_json::json_schema::import_with_root(&path, &root).map_err(|error| error.to_string())
    }

    /// Resolves a JSON Schema from the package first, then from explicitly
    /// trusted catalogs. The returned root is the boundary that authorized
    /// the path and must also confine the schema's local-file references.
    fn resolve_json_schema(&self, declared: &str) -> Result<(PathBuf, PathBuf), String> {
        if let Some(session) = &self.bindings {
            session.guard_untyped(declared)?;
        }
        let package_error = match self.resolve_file(declared, "JSON Schema") {
            Ok(path) => return Ok((path, self.package_root.clone())),
            Err(error) => error,
        };
        if self.json_schema_catalog_roots.is_empty() {
            return Err(package_error);
        }

        let relative = trusted_catalog_relative_path(declared).map_err(|error| {
            format!("JSON Schema path `{declared}` is not a bounded catalog path ({error})")
        })?;
        for root in &self.json_schema_catalog_roots {
            let candidate = root.join(&relative);
            let resolved = match std::fs::canonicalize(&candidate)
                .or_else(|_| resolve_case_insensitive(&candidate))
            {
                Ok(path) => path,
                Err(_) => continue,
            };
            if !resolved.starts_with(root) {
                return Err(format!(
                    "{package_error}; JSON Schema `{declared}` resolves outside trusted catalog \
                     root `{}`",
                    root.display()
                ));
            }
            if !resolved.is_file() {
                return Err(format!(
                    "{package_error}; JSON Schema `{declared}` does not resolve to a file in \
                     trusted catalog `{}`",
                    root.display()
                ));
            }
            return Ok((resolved, root.clone()));
        }

        Err(format!(
            "{package_error}; JSON Schema `{declared}` was not found in trusted JSON Schema \
             catalog roots: {}",
            self.json_schema_catalog_roots
                .iter()
                .map(|root| format!("`{}`", root.display()))
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }

    pub(crate) fn package_relative_path(
        &self,
        declared: &str,
        description: &str,
    ) -> Result<PathBuf, String> {
        self.package_relative_path_with_retention(declared, description, false)
    }

    fn file_boundary_refusal(&self, message: String, retain: bool) -> String {
        if retain {
            self.record_refusal(message.clone());
        }
        message
    }

    fn package_relative_path_with_retention(
        &self,
        declared: &str,
        description: &str,
        retain: bool,
    ) -> Result<PathBuf, String> {
        if declared.is_empty() || declared.contains('\0') {
            return Err(format!("{description} path is empty or contains NUL"));
        }
        let portable = declared.replace('\\', "/");
        if looks_like_windows_absolute(&portable) || Path::new(&portable).is_absolute() {
            return Err(self.file_boundary_refusal(
                format!("{description} `{declared}` uses an absolute path"),
                retain,
            ));
        }
        let mut normalized = self
            .mapping_directory
            .strip_prefix(&self.package_root)
            .map_err(|_| "mapping directory is outside the package root".to_string())?
            .to_path_buf();
        for component in Path::new(&portable).components() {
            match component {
                Component::CurDir => {}
                Component::Normal(value) => normalized.push(value),
                Component::ParentDir if normalized.pop() => {}
                Component::ParentDir => {
                    let guidance = if self.explicit_package_root {
                        String::new()
                    } else {
                        "; retry with a trusted package root that contains both the mapping and \
                         this resource (`import-mfd --package-root ...` or \
                         `ImportOptions::with_package_root(...)`)"
                            .to_string()
                    };
                    return Err(self.file_boundary_refusal(
                        format!(
                            "{description} `{declared}` traverses above package root `{}`{guidance}",
                            self.package_root.display(),
                        ),
                        retain,
                    ));
                }
                Component::Prefix(_) | Component::RootDir => {
                    return Err(self.file_boundary_refusal(
                        format!("{description} `{declared}` uses an absolute path"),
                        retain,
                    ));
                }
            }
        }
        if normalized.as_os_str().is_empty() {
            return Err(format!("{description} `{declared}` does not name a file"));
        }
        Ok(normalized)
    }

    /// Resolves one declared file using portable separators and canonical
    /// containment. Parent components are allowed only when their final target
    /// remains inside the trusted package root.
    pub(crate) fn resolve_file(
        &self,
        declared: &str,
        description: &str,
    ) -> Result<PathBuf, String> {
        self.resolve_file_with_retention(declared, description, false)
    }

    /// Retains containment denials while preserving unavailable-resource
    /// fallback. Optional metadata lookup failures do not grant a new warning.
    pub(crate) fn resolve_file_retaining_boundary_refusals(
        &self,
        declared: &str,
        description: &str,
    ) -> Result<PathBuf, String> {
        self.resolve_file_with_retention(declared, description, true)
    }

    fn resolve_file_with_retention(
        &self,
        declared: &str,
        description: &str,
        retain: bool,
    ) -> Result<PathBuf, String> {
        if let Some(package) = &self.package {
            // Path-returning callers use filesystem parsers. They must migrate to
            // supplied bytes before being admitted for memory packages.
            return Err(package
                .refuse(crate::PackageError::FilesystemResource)
                .to_string());
        }
        if let Some(session) = &self.bindings {
            session.guard_untyped(declared)?;
        }
        if declared.is_empty() || declared.contains('\0') {
            return Err(format!("{description} path is empty or contains NUL"));
        }
        let portable = declared.replace('\\', "/");
        if looks_like_windows_absolute(&portable) {
            return Err(self.file_boundary_refusal(
                format!("{description} `{declared}` uses a Windows drive or UNC path"),
                retain,
            ));
        }
        let declared_path = Path::new(&portable);
        let candidate = if declared_path.is_absolute() {
            declared_path.to_path_buf()
        } else {
            self.package_root
                .join(self.package_relative_path_with_retention(declared, description, retain)?)
        };
        let resolved = std::fs::canonicalize(&candidate)
            .or_else(|_| resolve_case_insensitive(&candidate))
            .map_err(|error| {
                format!(
                    "could not resolve {description} `{declared}` from package `{}` ({error})",
                    self.package_root.display()
                )
            })?;
        if !resolved.starts_with(&self.package_root) {
            return Err(self.file_boundary_refusal(
                format!(
                    "{description} `{declared}` resolves outside package root `{}`",
                    self.package_root.display()
                ),
                retain,
            ));
        }
        if !resolved.is_file() {
            return Err(format!(
                "{description} `{declared}` does not resolve to a file"
            ));
        }
        Ok(resolved)
    }

    pub(crate) fn resolve_package_file(&self, declared: &str) -> Result<PathBuf, String> {
        let package = self.package.as_ref().ok_or("not a memory package")?;
        package
            .package
            .resolve(declared)
            .map(|path| self.package_root.join(path))
            .map_err(|error| package.refuse(error).to_string())
    }

    pub(crate) fn resolve_byte_file(
        &self,
        declared: &str,
        description: &str,
    ) -> Result<PathBuf, String> {
        if self.package.is_some() {
            self.resolve_package_file(declared)
        } else {
            self.resolve_file(declared, description)
        }
    }
}

fn looks_like_windows_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || path.starts_with("//")
}

pub(crate) fn trusted_catalog_relative_path(text: &str) -> Result<PathBuf, &'static str> {
    if text.is_empty() || text.contains('\0') {
        return Err("path is empty or contains NUL");
    }
    let portable = text.replace('\\', "/");
    let path = Path::new(&portable);
    let bytes = portable.as_bytes();
    let windows_drive = bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    if path.is_absolute() || windows_drive || portable.starts_with("//") {
        return Err("absolute paths are not allowed");
    }

    let mut normalized = PathBuf::new();
    let mut saw_normal = false;
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(value) => {
                saw_normal = true;
                normalized.push(value);
            }
            Component::ParentDir if !saw_normal => {}
            Component::ParentDir if normalized.pop() => {}
            Component::ParentDir => {
                return Err("parent traversal escapes the virtual catalog root");
            }
            Component::Prefix(_) | Component::RootDir => {
                return Err("absolute paths are not allowed");
            }
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err("path does not name a file");
    }
    Ok(normalized)
}

fn resolve_case_insensitive(candidate: &Path) -> std::io::Result<PathBuf> {
    let mut current = PathBuf::new();
    for component in candidate.components() {
        match component {
            Component::Prefix(prefix) => current.push(prefix.as_os_str()),
            Component::RootDir => current.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                current.pop();
            }
            Component::Normal(expected) => {
                let direct = current.join(expected);
                if direct.exists() {
                    current = direct;
                    continue;
                }
                let expected = expected.to_str().ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "resource path is not valid Unicode",
                    )
                })?;
                let mut matches = std::fs::read_dir(&current)?
                    .filter_map(Result::ok)
                    .filter(|entry| {
                        entry
                            .file_name()
                            .to_str()
                            .is_some_and(|name| name.eq_ignore_ascii_case(expected))
                    })
                    .map(|entry| entry.path());
                current = matches.next().ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "case-insensitive resource path was not found",
                    )
                })?;
                if matches.next().is_some() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "resource path has multiple case-insensitive sibling matches",
                    ));
                }
            }
        }
    }
    std::fs::canonicalize(current)
}

#[cfg(test)]
mod tests {

    use super::*;

    use test_support::TempDir;

    #[test]
    fn resolves_windows_separators_and_safe_parent_paths_inside_package() {
        let package = TempDir::new("mfd-resource").unwrap();
        let design = package.path().join("Maps");
        let schemas = package.path().join("Resources").join("Schemas");
        std::fs::create_dir_all(&design).unwrap();
        std::fs::create_dir_all(&schemas).unwrap();
        let mapping = design.join("mapping.mfd");
        std::fs::write(&mapping, "<mapping/>").unwrap();
        let schema = schemas.join("Order.JSON");
        std::fs::write(&schema, "{}").unwrap();

        let resolver = ResourceResolver::new(&mapping, Some(package.path())).unwrap();
        assert_eq!(
            resolver
                .resolve_file(r"..\Resources\Schemas\order.json", "JSON Schema")
                .unwrap(),
            std::fs::canonicalize(schema).unwrap()
        );
    }

    #[test]
    fn rejects_package_escape_absolute_windows_paths_and_outside_mappings() {
        let package = TempDir::new("mfd-resource").unwrap();
        let outside = TempDir::new("mfd-resource").unwrap();
        let mapping = package.path().join("mapping.mfd");
        std::fs::write(&mapping, "<mapping/>").unwrap();
        let escaped = outside.path().join("schema.json");
        std::fs::write(&escaped, "{}").unwrap();
        let resolver = ResourceResolver::new(&mapping, Some(package.path())).unwrap();

        assert!(
            resolver
                .resolve_file(
                    &format!(
                        "../{}/schema.json",
                        outside.path().file_name().unwrap().to_string_lossy()
                    ),
                    "JSON Schema",
                )
                .is_err()
        );
        assert!(
            resolver
                .resolve_file(r"C:\Resources\schema.json", "JSON Schema")
                .is_err()
        );
        assert!(
            resolver
                .resolve_file("C:schema.json", "JSON Schema")
                .is_err()
        );
        assert!(ResourceResolver::new(&escaped, Some(package.path())).is_err());
    }

    #[test]
    fn default_root_escape_explains_how_to_declare_a_mapping_package() {
        let package = TempDir::new("mfd-resource").unwrap();
        let design = package.path().join("maps");
        std::fs::create_dir_all(&design).unwrap();
        let mapping = design.join("mapping.mfd");
        std::fs::write(&mapping, "<mapping/>").unwrap();
        let resolver = ResourceResolver::new(&mapping, None).unwrap();

        let error = resolver
            .package_relative_path("../edi/997.config", "EDI configuration")
            .unwrap_err();
        assert!(error.contains("import-mfd --package-root"));
        assert!(error.contains("ImportOptions::with_package_root"));
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_after_canonicalization() {
        use std::os::unix::fs::symlink;

        let package = TempDir::new("mfd-resource").unwrap();
        let outside = TempDir::new("mfd-resource").unwrap();
        let mapping = package.path().join("mapping.mfd");
        std::fs::write(&mapping, "<mapping/>").unwrap();
        let escaped = outside.path().join("schema.json");
        std::fs::write(&escaped, "{}").unwrap();
        symlink(&escaped, package.path().join("schema.json")).unwrap();

        let resolver = ResourceResolver::new(&mapping, Some(package.path())).unwrap();
        assert!(resolver.resolve_file("schema.json", "JSON Schema").is_err());
    }
}
