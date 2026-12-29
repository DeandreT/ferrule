# Contributing to ferrule

Work happens in scoped GitHub issues called lanes. GitHub issues are the only
live source for claims and status; this repository keeps no separate status list.

## 1. Choose and claim an issue

- **Bug fix:** open or find an existing issue describing the crash, wrong
  output, or behavior that contradicts a documented contract.
- **New feature or behavior change:** open an issue first and align on scope
  before writing code. Keep one bounded user-visible outcome per pull request.
- **Existing lanes:** search open unassigned issues (`help wanted` marks issues
  suited to outside contributors; `deferred` issues are not open for
  implementation):

```sh
gh issue list --state open --label "help wanted" --search "no:assignee"
```

Open the issue itself before starting. Its state, assignee, and comments show
whether it is available, and its description lists the outcome, reserved paths,
exclusions, and acceptance criteria. Comment with the files you plan to change
and any shared resource you need, then get assigned before editing. File newly
discovered gaps as separate issues instead of widening your lane.

## 2. Work in an isolated branch and worktree

```sh
git fetch origin
git worktree add ../ferrule-<topic> -b <type>/<topic> origin/main
```

Use descriptive Conventional Commit branch names such as `fix/<topic>`,
`feat/<topic>`, or `docs/<topic>`. Never edit in another contributor's checkout
or branch. Stay inside the issue's reserved paths. Shared entry points—such as
workspace manifests, module registrations, generated references, and CI
workflows—require an agreed handoff in the issue first; see
[Shared files and handoffs](docs/parallel-work.md#shared-files-and-handoffs).

## 3. Use clean-room, self-authored fixtures

Write every fixture yourself from format knowledge and the behavior under test.
Do not commit proprietary or licensed samples, vendor installation files,
credentials, private evidence, or output copied from another product. Another
application may serve only as a black-box behavioral reference, and none of its
files enter the repository. Prefer test-built fixtures over checked-in binaries.

## 4. Toolchains, platforms, and local setup

Respect the repository's pinned toolchains ([Toolchain baselines](docs/toolchains.md)):

- **Rust:** `nightly-2026-12-01` in [`rust-toolchain.toml`](rust-toolchain.toml)
  (with `rustfmt`, `clippy`, and `wasm32-unknown-unknown`). `rustup` installs it
  automatically on the first `cargo` command in the checkout; do not pass a
  `+toolchain` override.
- **Compiler frontend and linkers:** [`.cargo/config.toml`](.cargo/config.toml)
  enables `-Zthreads=0`, `cc` with `mold` on `x86_64-unknown-linux-gnu` (install
  `mold` locally on Linux), and Rust's bundled `rust-lld.exe`
  (`linker-flavor=lld-link`) on `x86_64-pc-windows-msvc`. WebAssembly keeps its
  default linker. Keep bounded build jobs and the serial generated-consumer lane.
- **Test and web tools:** `cargo-nextest` `0.9.150` or newer
  ([`.config/nextest.toml`](.config/nextest.toml)), the `.NET 10` SDK band in
  [`global.json`](global.json) for C# runtime and codegen suites, and the pinned
  `trunk` version in [`.github/workflows/site.yml`](.github/workflows/site.yml)
  for packaging the browser demo.
- **Platform boundaries:** CI qualifies `x86_64` Linux and builds the
  `wasm32-unknown-unknown` browser demo. Native Windows development uses the
  same toolchain pins, though Windows is not a CI-qualified platform. Keep
  Windows and Linux/WSL build outputs separate (use distinct `CARGO_TARGET_DIR`
  and `.NET` output/intermediate paths; never share Linux `target/`, `bin/`, or
  `obj/` with Windows). When running `.NET` commands with an isolated
  `DOTNET_CLI_HOME`, set `DOTNET_ADD_GLOBAL_TOOLS_TO_PATH=false`.

Run common targets directly from the repository root:

```sh
# CLI mapping run
cargo run -p cli -- run \
  --project crates/cli/tests/fixtures/orders/project.json \
  --input crates/cli/tests/fixtures/orders/Orders.xml \
  --output order-lines.csv

# Native desktop editor
cargo run -p gui

# Staged PDF worker package (required when exercising --pdf-worker)
scripts/dev/stage-pdf-worker-package.sh

# Browser demo (wasm32)
cargo build -p web-demo --target wasm32-unknown-unknown --release --locked
```

## 5. Verify locally before review

Run the checks matching your change on the exact HEAD you push. The
[review checklist](docs/development.md#before-requesting-review) maps each area
to [`.github/workflows/ci.yml`](.github/workflows/ci.yml) and
[`.github/workflows/codegen.yml`](.github/workflows/codegen.yml).

For every Rust change, run formatting, Clippy, and the workspace `nextest` and
doctest subsets:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
```

On Linux, isolate headless GUI tests from ambient Wayland sessions with
`xvfb-run` and a software Vulkan adapter (`libvulkan1`, `mesa-vulkan-drivers`,
`vulkan-tools`):

```sh
xvfb-run -a env -u WAYLAND_DISPLAY -u WAYLAND_SOCKET LIBGL_ALWAYS_SOFTWARE=1 \
  cargo nextest run --workspace --locked \
  --exclude codegen --exclude codegen-runtime \
  --exclude codegen-rust --exclude codegen-csharp

cargo test --workspace --doc --locked \
  --exclude codegen --exclude codegen-runtime \
  --exclude codegen-rust --exclude codegen-csharp
```

On native Windows, run the matching `cargo nextest run` and `cargo test --doc`
commands with a Windows-only `CARGO_TARGET_DIR`.

Add scoped checks when your change reaches these areas:

- **`crates/web-demo` or its dependencies:**
  `cargo build -p web-demo --target wasm32-unknown-unknown --release --locked`
  (and `trunk build --release --public-url ./` in `crates/web-demo` when testing
  the assembled web shell).
- **Codegen crates, `runtime/`, or generated-host dependencies:** run
  `cargo clippy -p cli --test code_generation --features codegen-tests --locked -- -D warnings`,
  `cargo nextest run --locked -p codegen -p codegen-runtime -p codegen-rust -p codegen-csharp`,
  matching `cargo test --doc --locked`, the C# runtime smoke suite under
  `runtime/csharp/Ferrule.Runtime.SmokeTests`, and
  `cargo nextest run -p cli --test code_generation --features codegen-tests --locked`
  (plus any affected `--run-ignored only` suites listed in
  [Before requesting review](docs/development.md#before-requesting-review) and
  [`.github/workflows/codegen.yml`](.github/workflows/codegen.yml)).
- **CI scripts (`scripts/ci/`):** syntax-check each shell script individually
  (`(set -e; for f in scripts/ci/*.sh; do bash -n "$f"; done)`) and run
  `python3 -B` on each affected test script separately (for example,
  `python3 -B scripts/ci/test-runner-routing.py`, matching the per-script steps
  in [`.github/workflows/ci.yml`](.github/workflows/ci.yml) and
  [`.github/workflows/codegen.yml`](.github/workflows/codegen.yml)).
- **Shared reference tables (`docs/reference/*.toml`):**
  `cargo run -p reference-docs` and `cargo test -p reference-docs`.
- **Docs-only changes:** verify links, referenced commands, and Markdown
  formatting directly without unrelated rebuilds.

Keep source review, local verification, and external qualification distinct
([Record the kind of evidence](docs/development.md#record-the-kind-of-evidence),
[conformance inventory](conformance/README.md)).

## 6. Open a review-ready pull request

Use a Conventional Commit title (for example, `fix(format-csv): ...`) and keep
one bounded result per pull request. Complete
[`.github/PULL_REQUEST_TEMPLATE.md`](.github/PULL_REQUEST_TEMPLATE.md) concisely
for the current HEAD:

- **Issue link:** use `Fixes #N` to close a resolved issue on merge, or
  `Part of #N` for one bounded slice of a larger lane.
- **What, why, and out of scope:** explain in plain words what was wrong or
  missing, what changes now, why you chose this approach, and any nearby
  behavior deliberately left untouched. Skip commit-by-commit recaps and file
  lists.
- **Affected runtimes and contracts:** identify touched crates, formats,
  schemas, saved-project or generated-host contracts, and user-visible states.
  Report per affected runtime (CLI/payload host, native GUI, web demo,
  generated Rust, generated C#, PDF worker) what you ran and observed, or note
  why it is unaffected.
- **Verification results and limits:** summarize the checks run on the current
  HEAD, their outcomes, and any platform or qualification limits. Omit raw logs,
  commit hashes, and CI pipeline chatter from the PR description; record
  extended qualification runs and remaining lane checklist items on the issue.
- **Live observation on changed user paths:** whenever user-reachable behavior
  changes, run the built binary, desktop editor, browser demo, or compiled
  generated host on the changed path and state the target, OS/environment, and
  observed outcome. Compilation, lint, and mocks do not establish runtime
  behavior. For editor changes, exercise affected controls in a realistic
  viewport (including disabled states, undo/redo, save/reopen, or dirty prompts
  as applicable) on an isolated display when headless. Skip only when no
  user-reachable behavior changes.
- **Visual evidence and interaction recordings:** for user-visible GUI or
  web-demo changes, attach real running-app screenshots (before/after where
  meaningful, plus affected layout, theme, dialog, disabled, or error states)
  and short recordings (GIF or video) for motion, canvas interactions,
  drag-and-drop, focus, or multi-step flows directly in the PR description using
  native GitHub attachments. Never use mockups, never commit screenshots,
  recordings, logs, or traces to the Git branch, and check captures for
  sensitive data before uploading. Refresh captures when later edits affect the
  shown behavior; if a UI code change has no visible effect, explain why.
- **Measured performance claims:** any performance, memory, CPU, startup, or
  streaming claim requires reproducible before-and-after measurements (finite
  input, profile, environment, and full output verification), not estimates or
  universal bounds.
- **Known problems:** write `None` explicitly only when no unresolved problem
  remains. Fix regressions you find before marking the PR ready, or leave it as
  a draft and file separate issues for out-of-scope gaps.

If you pause or stop work on an assigned lane, comment in the issue so another
contributor can pick it up. Maintainers review pull requests directly;
contributions are licensed under GPL-3.0-only ([`LICENSE`](LICENSE)). See
[Architecture](docs/architecture.md) to locate the responsible crate and
[SECURITY.md](SECURITY.md) to report vulnerabilities.
