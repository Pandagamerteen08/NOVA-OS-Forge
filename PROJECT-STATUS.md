# NOVA OS Project Status

**Status date:** 2026-12-10
**Repository baseline reviewed:** `main` at `2ed95d334029399a99fe3444ca0e8d7537908a3e`
**Important:** This status describes the GitHub baseline plus the separately identified local K2 work. Local, uncommitted work is not represented as merged or verified.

## Current project state

NOVA OS is an independent operating-system research and development project. It is not yet a usable general-purpose operating system.

| Area | Status | Evidence / qualification |
| --- | --- | --- |
| x86-64 UEFI boot | Verified baseline | Limine boot path and QEMU/OVMF workflow are present in the repository. |
| Serial diagnostics | Verified baseline | Kernel initializes COM1 and emits boot diagnostics. |
| Framebuffer boot display | Verified baseline | Kernel renders through the Limine-provided framebuffer and `nova-graphics`. |
| Memory discovery (K1) | Verified baseline | Limine memory-map and HHDM responses are validated and reported. This is discovery, not memory management. |
| GDT/TSS/IDT and exception foundation (K2) | In progress locally; not verified on `main` | GDT, TSS, IDT and exception-entry work has been developed in the local working tree. Activation, exception tests, full validation and merge are not confirmed here. |
| Physical memory allocator | Not implemented | No frame allocator. |
| Virtual memory and page-table manager | Not implemented | Limine-provided mappings are still relied upon. |
| Kernel heap | Not implemented | No general kernel allocator. |
| IRQ controllers and timer | Not implemented | No operational interrupt-controller or timer subsystem. |
| PCI/ACPI discovery | Not implemented | No native device inventory yet. |
| Driver framework | Scaffold | Workspace crates exist, but this is not a functioning driver model. |
| GPU driver or acceleration | Not implemented | Firmware framebuffer remains the only display path. |
| Storage/filesystems | Scaffold / planned | No working native storage stack or filesystem. |
| Scheduler, processes and user mode | Not implemented | No user-space execution model. |
| Desktop environment | Planned | No compositor, window manager or desktop shell. |
| Physical hardware compatibility | Not verified | QEMU validation does not establish laptop hardware support. |

## Workspace maturity

The repository contains a Rust workspace with 16 members. The kernel, boot-protocol, graphics and memory crates contain working code. The other subsystem crates are compile-only scaffolds unless their individual implementation and tests establish otherwise.

A workspace member or directory is not evidence that a subsystem is implemented.

## Current verified baseline

The repository's recorded baseline reports:

- Rust formatting and host/freestanding checks passed.
- Host and freestanding Clippy checks passed at the recorded baseline.
- 137 unit tests passed: 106 graphics and 31 memory.
- The UEFI ISO build passed.
- The QEMU/OVMF boot test passed.
- Physical hardware was not tested by NOVA.

These are historical results recorded in the repository. They must not be presented as fresh verification of later local K2 changes. Run the current verification scripts again after K2 is complete.

## Build and verification workflow

| Script | Purpose |
| --- | --- |
| `scripts/Check-Environment.ps1` | Check host tools, firmware payloads and source files |
| `scripts/Check-Workspace.ps1` | Host and freestanding Cargo checks |
| `scripts/Build-NOVA.ps1` | Build kernel and UEFI ISO candidate |
| `scripts/Test-NOVA.ps1` | Boot candidate in QEMU with OVMF and inspect serial output |
| `scripts/Test.ps1` | Run workspace tests |
| `scripts/Format.ps1` | Check formatting; `-Fix` applies formatting |
| `scripts/Verify-Project.ps1` | Validate repository structure and references |
| `scripts/Report-Toolchains.ps1` | Read-only toolchain inventory |

Preserve `build/` outputs between builds. Do not remove known-good images or firmware payloads as part of routine cleanup.

## Immediate engineering priorities

1. Finish K2 CPU descriptor and exception infrastructure in the local working tree.
2. Validate the GDT/TSS/IDT transition and exception handling in QEMU.
3. Update the status and roadmap only after the actual test results are known.
4. Implement physical memory management and page-table ownership.
5. Add ACPI and PCI discovery.
6. Establish a native driver/resource framework before attempting GPU initialization.

## Language policy summary

Rust is the current kernel implementation language. x86-64 assembly is used for operations that require architecture-specific entry or processor control. PowerShell remains the host-side build and verification language. C and C++ are optional interoperability choices, not prerequisites. C#, GLSL, Lua, WebAssembly and other languages are future possibilities tied to specific product needs; none is a current kernel dependency.

See `documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`.

## Documentation ownership

- `documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md`: canonical architecture and system direction.
- `ROADMAP.md`: detailed subsystem status, dependencies, tests and milestones.
- `PROJECT-STATUS.md`: concise implementation snapshot.
- `documentation/boot/BOOT-PLAN.md`: boot path and boot-related milestones.
- `documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`: language roles and toolchain policy.
- `documentation/development/NOVA-OS-PROJECT-DECISIONS.md`: settled decisions and open questions.

Update implementation claims only from code and test evidence. Do not describe local uncommitted work as merged, verified or released.
