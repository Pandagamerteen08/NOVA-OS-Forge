# NOVA OS Project Status

## Current repository state

- Project scaffolding: generated.
- Rust workspace: builds and is checked for the Windows host and the
  freestanding `x86_64-unknown-none` target.
- Initial CPU target: x86-64.
- Bootloader integration: Limine 12 UEFI payload staged from `tools/limine/`.
- Bootable kernel: minimal baseline. The kernel sets up COM1 serial output,
  renders the NOVA boot screen through the graphics crate, and halts. It boots
  from a validated UEFI ISO candidate in QEMU with OVMF firmware.
- Graphics: `crates/graphics` draws into the Limine framebuffer with validated
  initialization, pixel, rectangle, line, circle, character and 5x7 text
  primitives, checked offset arithmetic, and centred text support. The kernel
  consumes the crate for the boot screen and reports the framebuffer geometry
  on COM1. Software rendering only; no GPU backend or display driver.
- Memory management, interrupts, paging: not implemented.
- Physical hardware support: not implemented.
- Desktop environment: planned.
- Installer: planned.
- Recovery environment: planned.
- Additional CPU architecture ports: planned.

## Build pipeline

| Script                        | Purpose                                                |
| ----------------------------- | ------------------------------------------------------ |
| `scripts/Check-Environment.ps1` | Check host tools, firmware payloads and source files |
| `scripts/Check-Workspace.ps1`   | Host and freestanding `cargo check`                  |
| `scripts/Build-NOVA.ps1`        | Build the kernel and the validated UEFI ISO candidate |
| `scripts/Test-NOVA.ps1`         | QEMU boot test with OVMF                              |
| `scripts/Test.ps1`              | Host-side Rust workspace tests                        |
| `scripts/Format.ps1`            | Rust formatting check (`-Fix` applies changes)         |
| `scripts/Verify-Project.ps1`    | Repository structure and reference validation          |
| `scripts/Clean.ps1`             | Remove disposable build staging only                   |

Build output goes to `build/`:

- `build/candidate/nova-os-uefi-candidate.iso` and its `.sha256` file.
- `build/candidate/nova-os-uefi-previous.iso`, the previous candidate.
- `build/known-good/nova-os-uefi-working.iso`, the known-working baseline.
- `build/reports/`, build transcripts and QEMU serial logs.

`build/` is not tracked by Git. It is local output and must be preserved
between builds.

## Important

Generated folders and documentation are organizational scaffolding. They do
not represent completed implementations or compatibility guarantees.

Update this document as real milestones are completed and tested.
