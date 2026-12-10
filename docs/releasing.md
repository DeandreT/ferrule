# Releasing Ferrule

Ferrule builds, signs, verifies, and publishes release archives from
[`.github/workflows/release.yml`](../.github/workflows/release.yml) when a
`v*` tag is pushed to `DeandreT/ferrule`.

## Version files to update together

Every release starts with a release-preparation pull request on `main` that
updates all five version-bearing files together:

1. `Cargo.toml` — `[workspace.package]` `version = "X.Y.Z"` (all workspace
   crates inherit `version.workspace = true`).
2. `Cargo.lock` — regenerate so every workspace crate entry records `X.Y.Z`.
3. `runtime/csharp/Ferrule.Runtime/Ferrule.Runtime.csproj` —
   `<Version>X.Y.Z</Version>`.
4. `packaging/linux/io.github.DeandreT.Ferrule.metainfo.xml` — prepend a
   `<release version="X.Y.Z" date="YYYY-MM-DD">` entry under `<releases>`.
5. `CHANGELOG.md` — add the `## [X.Y.Z] - YYYY-MM-DD` section and update the
   bottom comparison links.

Verify `cargo fmt --all --check`, `cargo clippy`, and tests locally, then merge
the release-preparation pull request into `main`.

## Optional dry-run before tagging

You can run the `build` and `checksums` jobs on `main` without signing or
creating a GitHub Release:

```sh
gh workflow run release.yml --ref main -f tag=vX.Y.Z -f dry_run=true
```

`workflow_dispatch` always runs in dry-run mode: it compiles all three target
archives, runs the packaged CLI smoke checks, and generates `SHA256SUMS.txt`,
while skipping `sign`, `verify`, and `publish`.

## Tag and publish

From a clean checkout of the merged `main` commit:

```sh
git tag -a vX.Y.Z -m "Ferrule vX.Y.Z"
git push origin vX.Y.Z
```

Pushing `vX.Y.Z` runs five jobs in order:

1. **`build` (`contents: read`)** — verifies that `vX.Y.Z` matches
   `[workspace.package]` in `Cargo.toml`, builds `ferrule`, `ferrule-gui`, and
   `ferrule-pdf-worker` for `x86_64-unknown-linux-gnu`,
   `x86_64-pc-windows-msvc`, and `aarch64-apple-darwin`, packages each archive,
   and runs packaged CLI smoke tests.
2. **`checksums` (`contents: read`)** — generates and checks `SHA256SUMS.txt`
   across all three archives.
3. **`sign` (`contents: read`, `id-token: write`, `attestations: write`)** —
   aborts if a published release already exists for the tag, generates SLSA
   build provenance via `actions/attest` for all three archives and
   `SHA256SUMS.txt`, and signs all four files with keyless Cosign into
   `.sigstore.json` bundles.
4. **`verify` (`contents: read`)** — checks all eight files (three archives,
   `SHA256SUMS.txt`, and four `.sigstore.json` bundles), verifies
   `SHA256SUMS.txt`, verifies every Cosign bundle against the exact OIDC issuer
   and tag workflow identity, and verifies every GitHub Artifact Attestation
   with `--deny-self-hosted-runners`. Any failure blocks publication.
5. **`publish` (`contents: write`)** — refuses to mutate an existing draft or
   published release, extracts the `CHANGELOG.md` entry for `X.Y.Z`, appends
   tag-specific verification commands, creates a draft GitHub Release with all
   eight assets, verifies all eight assets are attached, and atomically
   publishes the release via `gh release edit --draft=false`.

## Immutable tags and releases

`DeandreT/ferrule` enforces GitHub Immutable Releases and a repository ruleset
protecting `refs/tags/v*` against deletion, force-pushes, and updates. Once a
`v*` tag is pushed or a release is published, it cannot be moved, deleted, or
mutated.

If a release requires a fix after tagging or publishing, land the fix on `main`
and cut the next patch version (`vX.Y.(Z+1)`). Never attempt to reuse or rewrite
an existing `v*` tag.

## Post-release check

After the workflow completes, confirm the published release lists all eight
assets and spot-check verification from a local machine using the commands in
[SECURITY.md](../SECURITY.md).
