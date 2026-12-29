<!--
Link the issue this PR addresses in "What, why, and out of scope":
- `Fixes #N` when merging this PR completes the issue;
- `Part of #N` for one bounded slice of a larger lane.

Keep one bounded change per PR and use a Conventional Commit title. Record
extended qualification evidence and remaining acceptance checks on the issue.
Do not commit screenshots, recordings, or raw logs to the branch.
See CONTRIBUTING.md for setup, toolchain pins, verification commands, and evidence rules.
-->

## What, why, and out of scope

<!-- Explain in plain words:
     - what was wrong or missing,
     - what changes now and why this approach,
     - nearby behavior deliberately left out of scope.
     Include `Fixes #N` or `Part of #N`. Skip file lists and commit recaps. -->

## Affected runtimes and contracts

<!-- List affected crates, formats, schemas, saved-project or generated-host
     contracts, and user-visible states. Fill in each affected runtime row with
     what you ran and observed, or mark it "Not affected" / "Same code as
     <runtime>, verified there" and drop rows that do not apply. -->

| Runtime | What you ran and observed |
| --- | --- |
| CLI / payload host | |
| Native GUI (Linux / Windows) | |
| Web demo (`wasm32`) | |
| Generated Rust | |
| Generated C# (`.NET 10`) | |
| PDF worker | |

## Verification and limits

<!-- List checks run on the current PR HEAD with actual outcomes and any scope,
     platform, or qualification limits. Keep raw logs and CI pipeline chatter
     out of the PR body. Compilation and lint alone do not prove runtime
     behavior. -->

| Check | Result and limits |
| --- | --- |
| | |

**Live run:** <!-- When user-reachable behavior changed, name the built target, OS/environment, exercised path, and observed result (for GUI changes, include affected controls, disabled states, undo/redo, save/reopen, or dirty prompts on an isolated display when headless). Write `N/A — no user-reachable behavior changed` for docs-only or non-runtime changes. -->

**Performance / resource measurements:** <!-- Required only for performance, memory, CPU, startup, or streaming claims: finite before/after measurements with input, profile, environment, and full output verification. Otherwise write `N/A` or remove this line. -->

## Visual evidence

<!-- Required for user-visible GUI or web-demo changes: attach real running-app
     screenshots (before/after and relevant layout, theme, dialog, disabled, or
     error states) and short recordings (GIF/video) for motion, canvas
     interactions, drag-and-drop, focus, or multi-step flows directly in this
     description using native GitHub attachments. Never use mockups and never
     commit captures to the branch; check for sensitive data first. Refresh
     after edits that change the shown behavior. For non-visible UI diffs,
     state why concretely; otherwise write `N/A — no UI changes`. -->

## Known problems

<!-- Write `None` explicitly only when no unresolved problem remains in this PR.
     Fix discovered regressions before marking ready, or keep the PR as draft
     and open a separate scoped issue for out-of-scope gaps. -->
