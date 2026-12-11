# Reproducibility

## Current commitments

The repository tracks build tools and third-party payloads. Builds report source
and tool information where the shared tooling supports it. The QEMU test uses
the tracked OVMF payload and copies the tracked variables file to a temporary
location.

## Preserve evidence

Keep the following when reproducing or reporting a build:

- Commit or exact Git revision.
- `rustc`, `cargo`, `xorriso` and QEMU versions.
- Host operating system and architecture.
- ISO SHA-256 output.
- QEMU serial log.
- Relevant build report files.

## Do not recreate these inputs

- `tools/limine/`
- `tools/ovmf/`
- `licenses/`
- `LICENSE`
- `Cargo.lock` unless an intended dependency update is approved

## Future reproducible releases

Before a signed or verified release, the project should document:

- Exact toolchain and container or package versions.
- Deterministic build inputs and environment variables.
- Checksums and signature format.
- The independent verification command.
- A stop condition for unavailable or mismatched build inputs.
