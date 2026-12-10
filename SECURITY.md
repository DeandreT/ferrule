# Security Policy

## Reporting a vulnerability

Report suspected security vulnerabilities privately through
[GitHub Security Advisories](https://github.com/DeandreT/ferrule/security/advisories/new)
on `DeandreT/ferrule`. Please do not open a public issue with exploit details
or unpatched reproductions.

Include the affected Ferrule version, the execution route (CLI, native editor,
generated Rust/C# host, or browser demo), minimal input needed to reproduce the
issue, and any observed impact.

## Verifying release artifacts

Signed Ferrule releases ship eight assets on
[GitHub Releases](https://github.com/DeandreT/ferrule/releases):

- Three platform archives (`x86_64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`,
  and `aarch64-apple-darwin`)
- `SHA256SUMS.txt` covering all three archives
- Four Sigstore bundles (`<FILE>.sigstore.json`), one for each archive and one
  for `SHA256SUMS.txt`

Every release archive and `SHA256SUMS.txt` is also attested with GitHub Artifact
Attestations (SLSA build provenance) from GitHub-hosted runners.

Releases `v0.1.0` and `v0.1.1` predated automated release signing and remain
unchanged; releases from `v0.1.2` onward are signed, attested, and published as
immutable GitHub Releases on protected `v*` tags.

### Signing identity

| Property | Expected value |
| --- | --- |
| Repository | `DeandreT/ferrule` |
| OIDC issuer | `https://token.actions.githubusercontent.com` |
| GitHub Attestations signer workflow | `DeandreT/ferrule/.github/workflows/release.yml` |
| Cosign certificate identity | `https://github.com/DeandreT/ferrule/.github/workflows/release.yml@refs/tags/<TAG>` |

Replace `<TAG>` with the release tag (for example, `v0.1.2`) and `<FILE>` with
the downloaded archive or `SHA256SUMS.txt`.

### 1. Verify GitHub Artifact Attestations

With the [GitHub CLI](https://cli.github.com/) installed:

```sh
gh attestation verify <FILE> \
  --repo DeandreT/ferrule \
  --signer-workflow "DeandreT/ferrule/.github/workflows/release.yml" \
  --source-ref "refs/tags/<TAG>" \
  --deny-self-hosted-runners
```

### 2. Verify Cosign signature bundles

Download both `<FILE>` and `<FILE>.sigstore.json` from the release, then run
with [Cosign](https://docs.sigstore.dev/cosign/system_config/installation/) v3:

```sh
cosign verify-blob \
  --bundle <FILE>.sigstore.json \
  --certificate-oidc-issuer "https://token.actions.githubusercontent.com" \
  --certificate-identity "https://github.com/DeandreT/ferrule/.github/workflows/release.yml@refs/tags/<TAG>" \
  <FILE>
```

If you are using Cosign v2, add `--new-bundle-format` to the command above.

### 3. Verify SHA-256 checksums

After verifying `SHA256SUMS.txt` with GitHub Attestations or Cosign above,
check your downloaded archive against it:

```sh
sha256sum -c SHA256SUMS.txt --ignore-missing
```

On macOS, use `shasum -a 256 -c SHA256SUMS.txt --ignore-missing`. On Windows
PowerShell, compare `(Get-FileHash <ARCHIVE> -Algorithm SHA256).Hash` against
the matching line in `SHA256SUMS.txt`.
