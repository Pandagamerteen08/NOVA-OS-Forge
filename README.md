# NOVA OS

NOVA OS is an independent operating-system research and development project.
It is not based on Linux, Unix, or Windows.

The project is Rust-first. Rust is the preferred implementation language where
it is technically appropriate. Small amounts of assembly and other languages
may be used when hardware interfaces, boot requirements, tooling, or ecosystem
compatibility justify them.

## Project status

This repository contains project scaffolding, architectural planning, and a
first bootable kernel baseline. `scripts/Build-NOVA.ps1` produces a validated
UEFI ISO candidate. `scripts/Test-NOVA.ps1` boots that image in QEMU with OVMF
firmware. The kernel initializes COM1 serial output, prints a banner, and
halts.

Memory management, interrupts, paging, drivers, storage, and physical hardware
support are not implemented. This is not a usable operating system.

The first engineering milestone is a minimal x86-64 kernel booted through UEFI
using Limine and tested in QEMU.

## Initial platform

- CPU architecture: x86-64.
- Firmware interface: UEFI.
- Bootloader: Limine.
- Virtual test platform: QEMU with OVMF firmware.
- Kernel direction: modular monolithic.
- Kernel implementation: Rust `no_std` where appropriate.
- Initial graphics: firmware-provided linear framebuffer, drawn through the
  `nova-graphics` crate. No GPU driver, acceleration or window system yet.
- Initial validation: virtual machines before physical hardware.

The first release is intended to target the user's Lenovo LOQ 15ARP9
(Ryzen 7 7435HS, NVIDIA RTX 4060 Laptop GPU, and 16 GB DDR5). This is a
development target, not a compatibility claim. Validate each device and
configuration individually. Other computers remain future compatibility
goals.

## Long-term architecture portability

The source tree separates architecture-specific code from portable kernel code.
Future architecture research may include:

- 32-bit x86.
- AArch64.
- ARMv7.
- RISC-V 32-bit.
- RISC-V 64-bit.
- Additional architectures if their engineering cost and hardware availability
  justify them.

These are planned ports, not current compatibility claims. Each requires a
working boot path, CPU initialization, memory management, exception handling,
timers, device support, and testing on representative hardware.

## Languages

- Rust: kernel, services, drivers, and native applications where practical.
- Assembly: boot, CPU startup, interrupt entry, context switching, and other
  architecture-specific operations.
- C: selected low-level interfaces or interoperability where justified.
- C++: selected components only where there is a clear technical reason.
- C#: development utilities, SDK tools, and selected user applications after a
  suitable runtime exists.
- GLSL: shader source.
- TOML and JSON: project and system configuration.
- Python: optional development automation.

The kernel must not depend on a managed runtime.

## Operating modes

- Core Mode: headless, server, maintenance, and recovery-oriented operation.
- Desktop Mode: graphical shell, applications, window management, and desktop
  services.

## Planned desktop components

### NOVA Explorer

A native file manager planned to include tabs, panes, navigation, bookmarks,
search, metadata, previews, file operations, sorting, filtering, keyboard
shortcuts, accessibility, and transparent storage reporting.

### NOVA Task Monitor

A native system monitor planned to include process lists and hierarchies,
per-core CPU use, memory, disk and network activity, GPU information where
drivers expose it, services, startup applications, process details, and
performance history.

### NOVA Taskbar

A configurable taskbar planned to support position, size, alignment, icon
spacing, themes, transparency, auto-hide, multiple displays, clock, system
tray, application grouping, notifications, and accessibility options.

These are goals, not existing features.

## Hardware strategy

NOVA OS should be designed to support a broad range of computer hardware
without assuming that every device is identical.

The design uses a hardware abstraction layer, modular drivers, capability
discovery, explicit architecture boundaries, and fallback paths where
technically possible.

Initial implementation is x86-64. Support for other CPU architectures and
specific devices must be added and validated individually.

No claim of universal hardware compatibility should be made.

## Storage principles

- Report decimal and binary capacity units accurately.
- Distinguish physical capacity from formatted usable capacity.
- Do not silently reserve arbitrary amounts of user storage.
- Make system, application, recovery, cache, and user-data consumption visible.
- Support large storage devices without 2 TB-era assumptions.
- Prefer configurable, documented storage policies.
- Avoid unnecessary duplicate update data and uncontrolled caches.

A marketed 4 TB device contains 4,000,000,000,000 bytes. That equals 4.00 TB
or approximately 3.64 TiB. Formatting and filesystem metadata reduce the
space available for files. NOVA must display the units clearly and must never
claim that formatting creates additional physical capacity.

## Graphics direction

Planned technologies include Vulkan, OpenGL, OpenGL ES, OpenCL, GLSL, SPIR-V,
and software rendering where practical.

A graphics API is not operational merely because its headers or loader exist.
Native device drivers, memory management, command submission, synchronization,
and backend validation are required.

## Compatibility direction

Future research may include PE applications, ELF applications, WebAssembly,
Java, and Python runtimes. File-format recognition alone does not make an
application compatible. Loaders, APIs, runtimes, libraries, and security
boundaries are required.

Windows kernel drivers are not assumed to work on NOVA OS.

## Development safety

Develop and test early kernels in QEMU. Do not write experimental boot sectors,
partition tables, or disk images to the primary Windows disk.

Physical-device testing should use a dedicated test device after the virtual
boot process and recovery procedure are understood.

## Repository structure

- `boot/`: bootloader and firmware integration.
- `kernel/`: kernel core.
- `architecture/`: CPU-specific implementations.
- `crates/`: reusable Rust subsystems.
- `drivers/`: device and bus driver work.
- `storage/`: storage stack and filesystem work.
- `graphics/`: rendering and display stack.
- `system/`: system services.
- `desktop/`: graphical desktop components.
- `applications/`: native applications.
- `compatibility/`: foreign application formats and runtimes.
- `installer/`: installation workflow.
- `recovery/`: diagnostics and repair.
- `tests/`: automated tests.
- `documentation/`: design and engineering documents.
- `scripts/`: host-side build, check and boot-test scripts.
- `tools/`: locally provisioned boot and development tools; see
  [`tools/README.md`](tools/README.md).

## Build and verification

The scripts in `scripts/` run on Windows PowerShell 5.1 or later.

| Script                          | Purpose                                                |
| ------------------------------- | ------------------------------------------------------ |
| `scripts/Check-Environment.ps1` | Check host tools, firmware payloads and source files   |
| `scripts/Check-Workspace.ps1`   | Check Windows-compatible crates and the full freestanding workspace |
| `scripts/Build-NOVA.ps1`        | Build the kernel and the validated UEFI ISO candidate  |
| `scripts/Test-NOVA.ps1`         | Boot the candidate ISO in QEMU and check serial output |
| `scripts/Test.ps1`              | Run the host-side Rust workspace tests                 |
| `scripts/Format.ps1`            | Check formatting; `-Fix` applies formatting            |
| `scripts/Verify-Project.ps1`    | Validate repository structure and references          |
| `scripts/Clean.ps1`             | Remove disposable build staging only                  |

Typical sequence:

```powershell
.\scripts\Check-Environment.ps1
.\scripts\Check-Workspace.ps1
.\scripts\Build-NOVA.ps1
.\scripts\Test-NOVA.ps1
```

The build writes `build/candidate/nova-os-uefi-candidate.iso` and a SHA-256
checksum next to it. A failed build never replaces the previous candidate.
`build/known-good/` holds the retained working ISO. `build/` is local output
and is not tracked by Git.

## Licensing

NOVA-authored software, including the kernel, crates, and development scripts,
is licensed under GNU GPL version 3 or (at your option) any later version.
See [LICENSE](LICENSE). Modified versions distributed to others must meet
the applicable source and other terms of that license.

NOVA-authored documentation is licensed under Creative Commons Attribution
4.0 International (CC BY 4.0). See
[licenses/CC-BY-4.0.txt](licenses/CC-BY-4.0.txt).

These licenses apply only to material NOVA contributors have the right to
license. Third-party code, binaries, firmware, assets, trademarks, and other
materials retain their own terms; review the notices alongside each component.
In particular, see [tools/limine/3RDPARTY.md](tools/limine/3RDPARTY.md).
Application and file-format compatibility goals do not grant rights to
redistribute proprietary applications, codecs, firmware, or other materials.
