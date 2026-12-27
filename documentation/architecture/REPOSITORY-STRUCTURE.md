# NOVA OS Repository Structure

**Status:** Active owner-approved layout for the pre-desktop milestone.
**Last updated:** 2026-12-19
**Owner decisions applied:** R-01/D-109 move map; the trusted services,
Terminal and test probes moved in one dedicated tested commit. New source trees
are created only with their first real implementation; no empty placeholder
directories or `.gitkeep` files are added.

## 1. Current tracked structure

| Path | Tracked content | State |
| --- | --- | --- |
| `kernel/` | Freestanding `no_std` x86-64 kernel, architecture code, drivers, scheduler, syscall and IPC mechanisms, embedded image references, linker script and test kernel features. | Implemented, host-tested and QEMU-tested |
| `crates/` | 35 host-testable shared libraries: implemented protocol and policy cores (filesystem, storage, networking, audio, formats, packages, updates, recovery, installer, setup, accounts, settings, service-manager, compositor, terminal, UI, startup) and some remaining scaffolds. | Mixed: real libraries and scaffolds |
| `services/` | Trusted ring-3 service sources: `supervisor`, `storage`, `service-manager`, `runtime-log`, `settings`, `accounts`, `device-manager`, `network`, `audio`, `display`, `package`, `update`, `recovery`, `installer`, `setup`, `session` (built into the kernel image by `kernel/build.rs`). | Implemented; QEMU/OVMF runtime scenarios cover the main services |
| `applications/` | Native application sources: `terminal`, `files`, `settings`, `system-monitor`, `package-manager`, `help` and the shared `pre-desktop-common.rs`. | Implemented; QEMU/OVMF runtime scenarios cover the pre-desktop apps |
| `tests/` | Cross-component probes and integration fixtures: `probes/storage-probe`, `probes/storage-write-probe`, `probes/nexe-probe`, `probes/terminal-security` and `apps/window-test`. | Implemented probes and test app |
| `startup/` | Dedicated native startup application source (`main.rs`, bounded protocol and linker script) plus the `crates/startup` policy core. | Implemented, QEMU-tested in normal boot |
| `userland/` | Shared ring-3 client libraries: `userland/libs/ui/`. | Implemented client library |
| `devtools/` | Rust host tools (format/signing/packaging and asset helpers). | Implemented |
| `core/` | Shared Python 3 standard-library host tooling: build, boot tests, verification, links, media, badges, capture, CI helpers and tests. | Implemented |
| `scripts/` | Thin platform launchers in `unix/` and `windows/` delegating to `core/cli.py`. | Implemented |
| `boot/limine/` | Limine configuration. | Implemented |
| `tools/` | Protected Limine/OVMF payloads and README only. | Protected third-party inputs |
| `documentation/` | Canonical architecture, subsystem, development, testing, report and language documents. | Implemented |
| `assets/` | Branding mark, custom badges, fonts, and the original startup audio asset. The production ISO allowlist packages only `/assets/audio/startup/startup-chime.wav` and `/assets/fonts/spleen/{spleen-8x16.bdf,LICENSE,AUTHORS}`; branding, badges and README files are excluded. | Real assets only |
| `media/` | Visual-only screenshots, diagrams and videos; no logs, scripts or text evidence. | Visual media only |
| `licenses/`, `third-party/` | Canonical licence texts and third-party inventory. | Protected/real |

`build/` and `target/` are ignored local outputs. Local ISO artifacts use
three sibling directories directly under `build/`: `build/production/` (reserved
for an owner-approved public production release; currently no ISO),
`build/testing/` (current and previous testing ISO, manifests, checksums and
validation records) and `build/known good ISO/` (current and previous known-good
ISOs, manifests and checksums). Known-good ISOs are never changed by an ordinary
build.

## 2. Approved move map and dependency rules

| Approved move | Destination |
| --- | --- |
| `userland/supervisor/` | `services/supervisor/` |
| `userland/storage-service/` | `services/storage/` |
| `userland/terminal/` | `applications/terminal/` |
| `userland/storage-probe/` | `tests/probes/storage-probe/` |
| `userland/terminal-security/` | `tests/probes/terminal-security/` |

New trusted services use `services/<name>/`; end-user applications use
`applications/<app>/`; the native startup application uses root `startup/`;
portable host-testable logic stays in `crates/`; ring-3 client helpers live in
`userland/libs/`; cross-component probes/fixtures live under `tests/`.

```text
applications  ->  userland/libs, crates/*  ->  syscall/service ABI
services      ->  userland/libs, crates/*  (never kernel internals)
kernel        ->  crates/* (no_std), kernel/src/arch
drivers       ->  hal, bus/protocol crates (never services, UI or apps)
devtools/core ->  artifact formats and host tooling only
```

- A directory exists only because a real component needs a home. Do not create
  empty category trees, placeholder crates or `.gitkeep` files.
- The kernel never depends on services, applications, developer tools or host
  tooling.
- Portable policy belongs in `crates/` where host tests and the freestanding
  kernel can use it; architecture and firmware mechanisms stay behind HAL or
  architecture modules.
- Services own long-running policy and state and use documented ABI/service
  interfaces, never kernel internals. Privilege is explicit and capability
  based.
- `tools/` stays limited to protected third-party boot payloads. NOVA-owned host
  tools belong in `devtools/`; shared project tooling stays in `core/`.
- `media/` is visual-only. Runtime assets belong in `assets/`, never in
  `media/`.
- `kernel/build.rs` compiles and embeds the service, application and probe
  ELFs through the validated loader path. The production ISO also embeds signed
  `.nexe` and `.npkg` containers that the kernel verifies at boot against the
  embedded development trust root. The kernel also loads signed disk-backed
  `.nexe` files for setup, the installer and the six applications from the
  installed FAT32 volume (preferring `/slots/<slot>` when present) and keeps
  embedded copies as fallback; replacing the remaining embedded services is
  future work and must preserve the existing ABI and tests.

## 3. Documentation and verification rules

- Keep one canonical document per topic under `documentation/`; do not create
  `documentation/engineering/`.
- Update `documentation/README.md` and the README document map when adding,
  moving or removing a document.
- Use status labels `implemented`, `host-tested`, `QEMU-tested`,
  `CI-verified`, `physically tested`, `planned`, `deferred` and `unsupported`
  accurately.
- After moving source, run `cargo fmt --all -- --check`, workspace tests and
  Clippy, the freestanding checks, Python tooling tests, repository/link
  verification, Markdown lint, ISO build and QEMU boot suite as applicable.

[Back to top](#nova-os-repository-structure)
