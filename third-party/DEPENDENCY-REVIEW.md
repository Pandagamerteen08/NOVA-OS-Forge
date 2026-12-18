# Dependency License and Security Review

**Date:** 2026-12-18
**Scope:** Existing locked Rust dependencies in the root workspace (`Cargo.lock`)
and the separate host-only `devtools/` workspace (`devtools/Cargo.lock`).
**Decision owner:** implementation gate under approved decisions R-03, R-07,
G-04 and E-06.

## Decision

The existing pinned crypto crates are accepted for the approved pre-desktop
work:

- `argon2 0.5.3` for Argon2id password/recovery-secret hashing in
  `crates/accounts`.
- `sha2 0.10.9` for SHA-256 in `crates/formats` and `devtools`.
- `ed25519-dalek 2.2.0` for Ed25519 verification in `crates/formats` and
  development signing/verification in `devtools`.

No new external dependency was added for this work and `Cargo.lock` package
versions are unchanged by this review. No custom cryptography is introduced.
The crate source is not vendored; the build resolves the locked versions from
crates.io. `devtools/` is a host-only tool workspace and is not compiled into
the kernel, ISO runtime, or freestanding service images.

## Evidence inspected

- `cargo metadata --locked` for the root workspace: 29 external packages.
- `cargo metadata --manifest-path devtools/Cargo.toml --locked`: 36 external
  packages (the root set without the Argon2/BLAKE2/password-hash group, plus
  ten host-only packages listed in `third-party/INVENTORY.md`).
- License expressions reported by Cargo metadata for every locked package.
- Existing format/account tests and code review recorded in audit reports 02
  and 04 generic to this run.

## License review

All observed license expressions are permissive and compatible with
GPL-3.0-or-later redistribution:

| License family | Examples | Notes |
| --- | --- | --- |
| MIT OR Apache-2.0 (or dual forms) | `argon2`, `sha2`, `password-hash`, `digest`, `zeroize`, `serde`, `syn`, `getrandom` | Include the applicable copyright and license notice when redistributing binaries; no copyleft obligation beyond the project license. |
| BSD-3-Clause | `ed25519-dalek`, `curve25519-dalek`, `subtle` | Keep copyright, conditions and disclaimer; do not endorse. |
| BSD-1-Clause option | `fiat-crypto` | Dual/triple option; select a compatible option. |
| Unicode-3.0 option | `unicode-ident` | Used through `(MIT OR Apache-2.0) AND Unicode-3.0`; Unicode notice applies to the crate. |
| Apache-2.0 WITH LLVM-exception option | `wasi` (devtools lock only) | Host/target abstraction only; not shipped in system images. |

No crate in the locked set is GPL-incompatible. This is a compatibility record,
not legal advice. No crate license text is tracked in this repository; a binary
redistribution should gather notices for the exact selected crate versions.

## Security review notes and limitations

- **Algorithm choice:** Argon2id, SHA-256 and Ed25519 are implemented by the
  established RustCrypto/dalek crates, not locally reimplemented. Signature
  verification uses `verify_strict` via `crates/formats`; secret material is
  handled through `zeroize` in the applicable crates and account paths.
- **Known compiler diagnostics:** prior build logs in this environment recorded
  future-incompatibility warnings for `argon2 0.5.3`, `curve25519-dalek 4.1.3`
  and `sha2 0.10.9`. These are warnings at the locked versions and were not
  suppressed. Re-evaluate these pins when upgrading the toolchain or planning
  a production release.
- **No network vulnerability database lookup:** a RustSec advisory-database scan
  (`cargo audit` or equivalent) was not run in this offline review. The review
  verifies pinned versions, licenses and usage boundaries only. A release
  review should run an advisory scan with a current database and record the
  result.
- **No production key use:** the `ed25519-dalek` signing path in `devtools` is
  restricted by the `NOVA-DEV-KEY-V1` marker and refuses keys inside the
  repository. The matching private development key for
  `assets/trust/nova-dev-root.pub` is kept outside Git and is development-only.
- **Entropy boundary:** `getrandom` is a host-only devtools dependency. The OS
  account service must obtain salts from an approved OS entropy source; host
  crate use does not supply runtime entropy.
- **TTS and shaping:** no TTS engine, shaping/BiDi library, font engine or
  locale-data dependency was added. The approved fallback applies: ship the
  semantic accessibility tree, keyboard navigation and visual captions; mark
  spoken output and complex-script shaping as unsupported/limitations until a
  dependency passes technical and legal review.

## Verification commands

```text
cargo test --manifest-path devtools/Cargo.toml
cargo test -p nova-audio -p nova-startup
cargo clippy --manifest-path devtools/Cargo.toml --all-targets -- -D warnings
```

These are host tests. They do not prove audible playback on physical hardware
or in QEMU.
