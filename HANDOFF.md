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
