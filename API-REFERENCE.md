# API Reference

## Status

NOVA OS has no stable public application or system API. Rust workspace
interfaces and crate names may change without compatibility guarantees.

## Internal interfaces

The workspace is divided into boot protocol, memory, graphics, HAL, device,
filesystem, networking, security and process crates. Most crates are scaffolds.
A crate directory or manifest is not evidence that a service or API is
implemented.

Use [`PROJECT-STATUS.md`](PROJECT-STATUS.md), `cargo test` and source tests
for the current evidence level. Architecture documents describe intended
interfaces only when they do not claim implementation.

## Stability rules

- Rust APIs are unstable until explicitly documented as stable.
- Kernel ABI and user-space ABI are not supported yet.
- Boot protocol behavior follows the vendored Limine protocol and its
  documented repository files.
- Command-line tooling is documented by `scripts/nova --help` and
  `scripts/nova.ps1 -Help` where implemented.

## Adding an API

An API change should include:

1. Documentation and a clear stability label.
2. Unit tests or integration evidence.
3. An owner-approved compatibility decision.
4. Status or roadmap updates.
