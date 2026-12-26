# Resuming Ferrule work

Start from a fresh copy of `main`. Check the live issues for assignments and path reservations before editing. Follow [CONTRIBUTING.md](CONTRIBUTING.md) and [the shared file guidance](docs/parallel-work.md). Use a separate branch and worktree for each change. The branches below are starting points, not a merge queue.

## Open work

- [EDI variable diagnostics](https://github.com/DeandreT/ferrule/issues/1561): compare `fix/edi-variable-config-diagnostics` with current `main`. Limit the change to `crates/mfd/src/import/schema/edi.rs` and `crates/mfd/tests/edi_structure_variable.rs`. Check missing configuration, unsupported dialect, unresolved reference and compile failure separately. Verify valid imports and selector behavior stay unchanged. Current-main validation is still open.
- [Primary mapped CSV output](https://github.com/DeandreT/ferrule/issues/1562): start with `feat/primary-mapped-raw-crlf`. The change applied cleanly to the reviewed `main` snapshot. The synthetic byte expectations were checked independently. Compilation, runtime behavior and generated host parity are unverified. Use a matching Rust runtime and regenerate the C# library. Downstream exhaustive matches need to handle the new profile variant.

For the CSV change, run the CLI flag and refusal cases, primary and standalone boundary checks, and mapped serializer tests. Run `cargo nextest run -p cli --features codegen-tests --test code_generation --locked primary_mapped_csv_documents` with both toolchains available. Confirm the compiled release hosts actually ran. Compare text and bytes for embedded delimiters, quotes and line breaks, row-ending CRLF, empty members and empty sets. Repeat without raw mode and verify strict refusal. Reject headers, BOMs and enabled quoting in raw mode. Direct serializer calls and standalone generator admission are different checks.

## Independent work

Compare `feat/json-pattern-ascii-digit` and `test/json-pattern-boundaries` separately against current `main`. Check overlap before combining any tests with the implementation. Neither branch was revalidated for this handoff.

Keep inline XML import, filename endpoint layout and XML signing refusal out of the CSV change. Each needs a separate scope and fresh verification. For signing refusal, check that an unsupported request is rejected before existing outputs change. Don’t merge grouped execution as a shortcut.

Run the applicable [development checks](docs/development.md) on each final head. Record results and remaining gaps on the corresponding issue before requesting review.

## Additional changes to verify independently

These branches preserve separate changes. They haven’t been built or run for this handoff. Compare each one with current `main` before using it.

- `test/projected-join-order`: Run the engine trace tests for missing item fields, empty collections and failure order. A failed item projection should stop evaluation before the separator. Keep the shared aggregate implementation on `main`.
- `test/literal-workbook-headers`: Compare the native workbook with the generated C# workbook. Check the literal header `field_x0041_`, formula-like cell text and the original ampersand case. Inspect the cell XML as well as the decoded row.
- `test/preserve-only-retries`: Use the offline tests under [evidence retention](https://github.com/DeandreT/ferrule/issues/360). Check that retries require a fresh lease and verify retention for both object versions. These tests don’t qualify live retention or deletion.
- `fix/refuse-xml-output-signing`: Check both import profiles with plain XML and enabled or disabled signing. Confirm rejection leaves the design and existing destinations unchanged. Verify connected pipelines separately.

## Where to pick up the remaining questions

Use the existing issues to coordinate these checks. They’re not claims or completed features.

- [Runtime parity](https://github.com/DeandreT/ferrule/issues/1386): Compare one shared set of scalar sort and item-selection cases in Rust and C#. Include decimal boundaries, stable ties, nulls and invalid indices. Check builtin dispatch by identity rather than display name.
- [Source ownership](https://github.com/DeandreT/ferrule/issues/1385): Use nested collections with the same label. Check that a missing scalar or scope driver never resolves against an unrelated outer item.
- [Importer phases](https://github.com/DeandreT/ferrule/issues/1387): Preserve the first diagnostic when separating saved connections, registration, route selection and scope construction. Keep the warning text change independent.
- [Schema roles](https://github.com/DeandreT/ferrule/issues/1389): Check workbook layout conflicts and XML wildcard exclusions. Round-trip existing projects before separating import provenance from runtime options.
- [Filename metadata](https://github.com/DeandreT/ferrule/issues/1182): Check unqualified preview records and wrapper text separately. A preview path must not become an input fallback.
- [Composition coverage](https://github.com/DeandreT/ferrule/issues/1306): Test anchored ASCII ranges separately from guarded last-token selection. Verify that a volatile operand isn’t evaluated twice. For counts, distinguish an empty group from a missing value and check which scope owns each materialized result.

Two output questions need independent examples before extending any profile. For repeating X12 interchanges, compare absent, null and empty string elements without widening unrelated target types. For JSON-to-X12 filenames, distinguish a single source-independent path from one path per source occurrence. Compare Rust and C# diagnostics before allowing either generator to emit files.

## Cases to check before changing behavior

These are unverified design questions, not new support. Start with small synthetic examples and compare complete results or exact refusals.

- **Dates and clocks:** For adjacent numeric fields, should the parser consume the longest allowed prefix without retrying? Check leap days and two-digit years at 50 and 51. Keep fixed and delimited inputs as controls. Compare default minute and second padding with explicit widths.
- **Caller culture:** Compare direct C# calls with the existing generated casing tests under Turkish, Azerbaijani and English cultures. Check scalar length after expansion and restore the original culture even on failure.
- **Document routes:** After saving and reopening, distinguish a direct EDI input and JSON output from a wildcard input set and one output. Check that unsupported pairs still fail. Test static JSON-to-X12 descriptors separately for error order, segment endings and explicit grouping.
- **Conditional segments:** A repeating group of scalar fields doesn’t prove it represents a compiled X12 segment. Require evidence of segment identity and reject incomplete metadata or ambiguous ownership before widening admission. Keep XML behavior unchanged.
- **Counts and encoding:** Distinguish counting an array property from counting its members, including nulls. Compare Rust and C# X12 bytes for Latin-1 output with CRLF, including characters outside the selected encoding.
