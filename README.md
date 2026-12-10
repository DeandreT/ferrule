# ferrule

ferrule is an open-source graphical data mapper written in Rust. Connect source
fields to target fields in the editor, then run the saved mapping from the CLI.
For example, turn nested XML orders into one CSV row per item.

## Download

Prebuilt archives (`ferrule`, `ferrule-gui`, and `ferrule-pdf-worker`) for
Linux, Windows, and macOS are available on
[GitHub Releases](https://github.com/DeandreT/ferrule/releases).

Signed releases ship `SHA256SUMS.txt`, keyless Cosign `.sigstore.json` bundles,
and GitHub Artifact Attestations. Verify a downloaded archive `<FILE>` for tag
`<TAG>` with the GitHub CLI or Cosign (plus `sha256sum -c SHA256SUMS.txt --ignore-missing`):

```sh
gh attestation verify <FILE> \
  --repo DeandreT/ferrule \
  --signer-workflow "DeandreT/ferrule/.github/workflows/release.yml" \
  --source-ref "refs/tags/<TAG>" \
  --deny-self-hosted-runners
```

See [SECURITY.md](SECURITY.md) for Cosign verification commands, OIDC signing
identity details, and vulnerability reporting.

## Quick start

From the repository root, with [rustup](https://rustup.rs/) installed:

```sh
cargo run -p cli -- run \
  --project crates/cli/tests/fixtures/orders/project.json \
  --input crates/cli/tests/fixtures/orders/Orders.xml \
  --output order-lines.csv
```

`order-lines.csv` should contain [six item rows](crates/cli/tests/fixtures/orders/expected_order_lines.csv).
To build a mapping visually, run `cargo run -p gui` and follow
[Your first mapping](docs/getting-started.md).

## Learn more

- [Run and validate mappings](docs/running-mappings.md)
- [Supported formats](docs/formats.md), including XML, JSON, spreadsheets and EDI
- [Generate Rust or C# mapping libraries](docs/code-generation.md) for the supported subset
- [All guides](docs/README.md) and [contributing](CONTRIBUTING.md)

Licensed under the [GNU General Public License v3.0](LICENSE).
