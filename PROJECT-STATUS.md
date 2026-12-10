# NOVA OS Project Status

## Current repository state

- Project scaffolding: generated.
- Rust workspace: builds and is checked for the Windows host and the
  freestanding `x86_64-unknown-none` target.
- Initial CPU target: x86-64.
- Bootloader integration: Limine 12 UEFI payload staged from `tools/limine/`.
- Bootable kernel: minimal baseline. The kernel sets up COM1 serial output,
  validates the Limine memory map and the Higher Half Direct Map (HHDM)
  offset, renders the NOVA boot screen
  through the graphics crate, and halts. It boots from a validated UEFI ISO
  candidate in QEMU with OVMF firmware.
- Graphics: `crates/graphics` draws into the Limine framebuffer with validated
  initialization, pixel, rectangle, line, circle, character and 5x7 text
  primitives, checked offset arithmetic, and centred text support. The kernel
  consumes the crate for the boot screen and reports the framebuffer geometry
  on COM1. Software rendering only; no GPU backend or display driver.
- Memory discovery (K1): the Limine memory map and HHDM are requested,
  validated and reported on COM1. QEMU reported 36 entries, 463 MiB usable
  and HHDM offset `0xffff800000000000`. The HHDM is a virtual mapping that
  Limine sets up; its response gives an offset, so `virtual = physical +
  offset`. Only the regions Limine maps are covered, and K1 does not assume
  that all physical memory is accessible. No allocator, paging, MMIO mapping
  or kernel heap exists yet.
- Interrupts and CPU state: not implemented.
- Physical hardware support: not implemented.
- Desktop environment: planned.
- Installer: planned.
- Recovery environment: planned.
- Additional CPU architecture ports: planned.

## Workspace maturity

The workspace has 16 members. Only four contain working code:

| Crate                                                                                                                                                                                             | State                                                                                         |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| `nova-kernel`                                                                                                                                                                                     | Real. Boots, reports the memory map and HHDM, draws the boot screen, reports geometry, halts. |
| `nova-boot-protocol`                                                                                                                                                                              | Real. Limine base, framebuffer, memory map and HHDM request types.                            |
| `nova-graphics`                                                                                                                                                                                   | Real. Framebuffer validation, primitives, 5x7 text, 106 tests.                                |
| `nova-memory`                                                                                                                                                                                     | Real. Memory map and HHDM validation and reporting data, 31 tests.                            |
| `nova-audio`, `nova-device-manager`, `nova-drivers`, `nova-filesystem`, `nova-hal`, `nova-input`, `nova-logging`, `nova-networking`, `nova-process`, `nova-security`, `nova-storage`, `nova-time` | Compile-only scaffolds. Each exports one `MODULE_NAME` constant.                              |

A crate being a workspace member does not mean the subsystem exists.

## Build pipeline

| Script                          | Purpose                                               |
| ------------------------------- | ----------------------------------------------------- |
| `scripts/Check-Environment.ps1` | Check host tools, firmware payloads and source files  |
| `scripts/Check-Workspace.ps1`   | Host and freestanding `cargo check`                   |
| `scripts/Build-NOVA.ps1`        | Build the kernel and the validated UEFI ISO candidate |
| `scripts/Test-NOVA.ps1`         | QEMU boot test with OVMF                              |
| `scripts/Test.ps1`              | Host-side Rust workspace tests                        |
| `scripts/Format.ps1`            | Rust formatting check (`-Fix` applies changes)        |
| `scripts/Verify-Project.ps1`    | Repository structure and reference validation         |
| `scripts/Report-Toolchains.ps1` | Read-only inventory of installed compilers and tools  |
| `scripts/Clean.ps1`             | Remove disposable build staging only                  |

Build output goes to `build/`:

- `build/candidate/nova-os-uefi-candidate.iso` and its `.sha256` file.
- `build/candidate/nova-os-uefi-previous.iso`, the previous candidate.
- `build/known-good/nova-os-uefi-working.iso`, the known-working baseline.
- `build/reports/`, build transcripts and QEMU serial logs.

`build/` is not tracked by Git. It is local output and must be preserved
between builds.

## Continuous integration

`.github/workflows/rust-check.yml` has two jobs on `windows-latest`:

- `check`: two `cargo check` runs, a formatting check, two Clippy runs with
  `-D warnings`, the workspace tests, and `scripts/Verify-Project.ps1`.
- `boot`: installs xorriso and QEMU, runs `scripts/Build-NOVA.ps1`, then runs
  `scripts/Test-NOVA.ps1` with OVMF.

The last run on `main` at commit `3eeb6a7` passed the previous, smaller
workflow. The Clippy and boot-job changes have not yet run on GitHub; confirm
them on the next push.

Known gaps, recorded and not hidden:

- The boot job has not been exercised on GitHub yet.
- Only one host operating system is tested.
- No dependency or license audit runs.
- No screenshot comparison in CI.

## Current verification

Results on 2026-12-10, after V0 and K1:

- Formatting, host and freestanding checks, host and freestanding Clippy with
  `-D warnings`: pass.
- Unit tests: 137 pass (106 graphics, 31 memory).
- Graphics stress: 400 consecutive runs, zero failures, after fixing a
  use-after-free in the test harness (the framebuffer vector was dropped while
  the display still wrote through its raw pointer).
- ISO build: pass. Candidate SHA-256
  `1ab1684335203d3dc5c716000622448e232e19941c8957a5078b25a2a8f17436`.
- QEMU boot: pass. Memory map and validation markers present; 1024x768,
  pitch 4096, 32 bpp; the NOVA boot screen rendered.
- Physical hardware: not tested by NOVA.

## Documentation

The canonical documents are:

- [`documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md`](documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md):
  architecture, operating model, roadmap, phase status.
- [`documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md`](documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md):
  repository rules, protected paths, required checks.
- [`documentation/development/NOVA-OS-PROJECT-DECISIONS.md`](documentation/development/NOVA-OS-PROJECT-DECISIONS.md):
  decision record and open questions.
- [`documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`](documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md):
  language inventory, toolchain state and staged language plan.
- [`documentation/applications/FILE-FORMAT-COMPATIBILITY-PLAN.md`](documentation/applications/FILE-FORMAT-COMPATIBILITY-PLAN.md):
  file-format capability levels, format families and the modular format
  service proposal.
- [`documentation/formats/NOVA-OS-FILE-FORMAT-CATALOG.md`](documentation/formats/NOVA-OS-FILE-FORMAT-CATALOG.md):
  native and established file-format inventory, handling classes and
  verification gaps.
- [`documentation/hardware/NOVA-OS-Hardware-and-Driver-Research.md`](documentation/hardware/NOVA-OS-Hardware-and-Driver-Research.md):
  driver feasibility research with primary sources.
- [`ROADMAP.md`](ROADMAP.md): per-subsystem status, dependencies, risks,
  required tests and the next milestone.
- [`documentation/audit/REPOSITORY-AUDIT-2026-12-10.md`](documentation/audit/REPOSITORY-AUDIT-2026-12-10.md):
  repository audit and documentation reconciliation record.
- [`documentation/audit/SUBSYSTEM-AUDIT-2026-12-10.md`](documentation/audit/SUBSYSTEM-AUDIT-2026-12-10.md):
  verified subsystem state, graphics detail and verification results.
- [`documentation/audit/LANGUAGE-AND-LICENSING-REPORT-2026-12-10.md`](documentation/audit/LANGUAGE-AND-LICENSING-REPORT-2026-12-10.md):
  language strategy, GitHub statistics and licence audit.
- [`third-party/INVENTORY.md`](third-party/INVENTORY.md): third-party
  components, versions, and licenses.

## Important

Generated folders and documentation are organizational scaffolding. They do
not represent completed implementations or compatibility guarantees.

Update this document as real milestones are completed and tested.
