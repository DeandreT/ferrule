# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.2] - 2026-12-10

Patch release introducing cryptographically signed and provenance-attested release artifacts, durable verification and release documentation, and workspace/site workflow polish.

### Added

- **Signed and verified release pipeline (`#1553`)**: pin all release workflow actions to 40-character Node 24 or composite commit SHAs, generate GitHub Artifact Attestations (SLSA build provenance) and keyless Cosign `.sigstore.json` bundles for all three OS archives and `SHA256SUMS.txt` (8 total assets), gate automatic atomic publication behind in-workflow Cosign and `gh attestation verify` checks, extend `toolchain_pins` coverage to `.github/workflows/release.yml`, and publish `SECURITY.md`, `docs/releasing.md`, and verification commands in `README.md`, `docs/README.md`, `site/index.html`, and `site/docs/getting-started.html`.

### Changed

- **Workspace versioning and Pages workflow (`#1551`)**: inherit the workspace package version in `crates/editor-ui/Cargo.toml` and upgrade `.github/workflows/site.yml` off Node 20 actions (`taiki-e/install-action@v2` with pinned `trunk@0.21.14` and SHA-pinned `actions/upload-pages-artifact` v5.0.0).

## [0.1.1] - 2026-12-08

Patch release adding visual editor inspection and check workflows, restoring host format validation in primary-document code generation, and updating CI and documentation.

### Added

- **Visual editor workflows (`#1490`)**: open the bundled orders example from the start view, locate and connect source and target fields by name on the canvas, inspect captured preview rows with provenance and input/output row counts, compare two previews by key or row position, review output destinations before running, repair broken connections in one edit, and save mapping checks alongside a project.

### Fixed

- **Primary-document code generation validation (`#1549`)**: add `codegen::lower_document_with` and pass `cli::format_validators()` during `ferrule generate --primary-documents` preparation so primary-document code generation runs host format boundary validation; restore XML serializer binding in legacy codegen tests and update the locked `pin-project-lite` dependency to `0.2.19`.

### Changed

- **CI and Pages workflows (`#1548`, `#1549`)**: upgrade GitHub Actions artifact and Pages deployment actions (`actions/upload-artifact` v7.0.2, `actions/download-artifact` v8.0.2, and `actions/deploy-pages` v5.0.1) to Node 24 pinned releases, and retain all cached crates in Codegen CI.
- **Documentation**: sync `docs/formats.md` browser execution limits with the browser runtime's refusals for non-LF `x12_segment_line_ending` settings and connected `endpoint_filename` declarations.

## [0.1.0] - 2026-12-08

Initial public release of Ferrule, an open-source graphical data mapper written in Rust.

### Added

- **Data formats**:
  - **XML and WSDL**: namespace-aware hierarchical I/O, XSD-lite local import graphs, `complexContent` and `simpleContent` derivations, named model and attribute groups, `xs:any` and `xs:anyAttribute` wildcards with XSD 1.1 exclusions, bounded DTD import, WSDL message schemas, `xsi:nil`, generic elements, and ordered mixed content.
  - **JSON, JSON Lines, and JSON5**: hierarchical I/O, JSON Lines (`.jsonl`/`.ndjson`), JSON5 source and target documents, and JSON Schema import with local references, `allOf`, `anyOf`, `oneOf`, `const`/`enum`, numeric/length/count constraints, `patternProperties`, tuple arrays, and dynamic properties.
  - **CSV and Fixed-Width**: delimited flat rows with configurable delimiter, quoting, headers, and UTF-8 BOM output; validated Unicode-scalar fixed-width column layouts.
  - **Excel (XLSX)**: typed worksheets supporting flat, transposed, composite, worksheet-set, and grid source shapes, flat/transposed/hierarchical targets, and update-existing writes.
  - **EDI and messaging**: schema-guided X12 and EDIFACT interchange I/O, HL7 v2 and TRADACOMS message I/O, SAP IDoc embedded fixed-record layouts, and SWIFT MT message/header grammars.
  - **FlexText**: embedded recursive split, store, and switch text layouts imported from `.mft` templates.
  - **Protocol Buffers**: bounded proto2/proto3 binary I/O with local import graphs, nested messages, enums, repeated fields, and packed scalars.
  - **XBRL**: typed instance facts, contexts, dimensions, units, and namespace-qualified concepts.
  - **SQLite**: read-only table introspection, typed reads, declared single-table queries, validated relations, XML text columns, and full-replace writes.
  - **PDF extraction**: layout-driven visual extraction from positioned text, anchors, painted edges, and table regions, with isolated worker execution (`ferrule-pdf-worker`).
- **Native desktop editor and browser demo**:
  - Visual mapping editor (`ferrule-gui`) with schema tree panes, node-graph canvas, built-in functions, filters, aggregates, value maps, lookups, joins, live preview, execution trace inspection, keyboard navigation, and Linux desktop/AppStream metadata.
  - Browser WebAssembly demo (`web-demo`) compiled for `wasm32-unknown-unknown`.
- **CLI runner and tooling (`ferrule`)**:
  - Headless execution, project validation, structured execution tracing, multi-stage mapping pipelines, filename-driven document runs, offline project bundling, opt-in REST JSON host mode, and shell completions.
- **MFD interoperability**:
  - Import and export of `.mfd` mapping designs from disk or isolated in-memory byte packages, including connected pipelines, filename-driven document plans, compatibility warnings, and strict native export validation.
- **Compiled Rust and C# code generation**:
  - Standalone Rust crate (`codegen-runtime`) and package-free .NET 10 C# (`Ferrule.Runtime`) library generation for the supported portable mapping subset, including JSON, JSON5, XML, CSV, XLSX, X12, EDIFACT, and filename-driven document adapters.

[0.1.2]: https://github.com/DeandreT/ferrule/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/DeandreT/ferrule/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/DeandreT/ferrule/releases/tag/v0.1.0
