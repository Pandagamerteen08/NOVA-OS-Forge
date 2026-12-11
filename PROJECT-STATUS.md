# NOVA OS Project Status

**Status date:** 2026-12-11
**Repository baseline:** `main` at `5a33def`, updated by the physical-memory milestone review.
**Important:** The claims below are based on the source, unit tests, ISO build and QEMU run recorded for this review.

## Current project state

NOVA OS is an independent operating-system research and development project. It is not yet a usable general-purpose operating system.

| Area | Status | Evidence / qualification |
| --- | --- | --- |
| x86-64 UEFI boot | Verified baseline | Limine boot path and QEMU/OVMF workflow are present in the repository. |
| Serial diagnostics | Verified baseline | Kernel initializes COM1 and emits boot diagnostics. |
| Framebuffer boot display | Verified baseline | Kernel renders through the Limine-provided framebuffer and `nova-graphics`. |
| Memory discovery (K1) | Verified baseline | Limine memory-map and HHDM responses are validated and reported. This is discovery, not memory management. |
| CPUID, GDT/TSS/IDT and exception foundation (K2) | Implemented, unit-tested (decoding), QEMU-verified | CPUID reports the vendor, family, model, stepping and 18 feature bits. The kernel loads its own GDT, TSS and IDT and reads the live GDTR, IDTR, CS, DS, ES, SS, TR and TSS descriptor back before boot continues. A controlled test build executes `UD2` and reports a real invalid-opcode exception (vector 6, error code 0, CS 0x8, RIP and RFLAGS). IST selection is proven with three test gates that report a stack pointer inside the correct stack. Real NMI, double-fault and machine-check delivery is not verified. |
| Physical memory allocator | Implemented, unit-tested, QEMU-verified | 4 KiB frames from usable regions only; alignment, overlap and double-free checks; 64 GiB bitmap capacity with explicit failure; 53 memory tests; QEMU allocation and release markers pass. |
| Virtual memory and page-table manager | Not implemented | Limine-provided mappings are still relied upon. |
| Kernel heap | Not implemented | No general kernel allocator. |
| IRQ controllers and timer | Not implemented | No operational interrupt-controller or timer subsystem. |
| PCI/ACPI discovery | Partial: PCI implemented and QEMU-verified; ACPI not implemented | Legacy PCI Configuration Mechanism #1 enumeration reports 5 devices in QEMU. No ECAM, BAR management or ACPI table discovery. |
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

The physical-memory milestone review recorded:

- Rust formatting and the freestanding kernel check passed.
- 159 unit tests passed: 106 graphics and 53 memory.
- The UEFI ISO build passed.
- The QEMU/OVMF boot test passed, including memory-map validation, frame allocator initialization, allocation, release, verification and PCI discovery.
- The controlled exception test ran in QEMU: `UD2` produced vector 6 with
error code 0 and the kernel code segment, and the handler halted safely.
- IST stack probes reported stack pointers inside the NMI, double-fault and
machine-check stacks.
- A real NMI, double fault and machine check were not generated; only the
stack-selection mechanism was tested.
- Physical hardware was not tested by NOVA.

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

1. Prepare x86-64 virtual memory and page-table management (K3).
2. Add ACPI discovery and extend PCI discovery with ECAM and BAR validation.
3. Establish a native driver/resource framework before attempting GPU initialization.
5. Add a kernel heap only after paging is stable.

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
