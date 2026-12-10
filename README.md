# NOVA OS

NOVA OS is an independent operating-system research and development project.
It is not based on Linux, Unix, or Windows.

Rust is the primary implementation language by current practice. Every
component's language is justified on its own merits. No language is mandated
by quota, and configuration formats are not programming languages. Assembly,
C, C++, C#, Python, Lua, and GLSL may be used where a component needs them.
TOML, JSON, and CFG are configuration and data formats.

## Project status

This repository contains project scaffolding, architectural planning, and a
first bootable kernel baseline. `scripts/Build-NOVA.ps1` produces a validated
UEFI ISO candidate. `scripts/Test-NOVA.ps1` boots that image in QEMU with OVMF
firmware. The kernel initializes COM1 serial output, prints a banner, requests
and validates the Limine memory map and HHDM, reports their values, renders
the boot screen, and halts.

Memory discovery is implemented. A frame allocator, paging, MMIO mapping,
interrupts, drivers, storage, and physical hardware support are not. This is
not a usable operating system.

Twelve of the sixteen workspace crates are compile-only scaffolds. The kernel,
the boot-protocol crate, the graphics crate, and the memory crate contain
working code.

The first engineering milestone, a minimal x86-64 kernel booted through UEFI
using Limine and tested in QEMU, is complete. The current milestone, K1
(Limine memory map and HHDM discovery), is also complete and verified in QEMU.
The next milestone is K2 (owned CPU state and exception handling).

## Project documents

- [`documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md`](documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md):
  architecture, operating model, and roadmap.
- [`documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md`](documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md):
  repository rules and required checks.
- [`documentation/development/NOVA-OS-PROJECT-DECISIONS.md`](documentation/development/NOVA-OS-PROJECT-DECISIONS.md):
  record of settled direction.
- [`documentation/hardware/NOVA-OS-Hardware-and-Driver-Research.md`](documentation/hardware/NOVA-OS-Hardware-and-Driver-Research.md):
  GPU and driver feasibility research.
- [`ROADMAP.md`](ROADMAP.md): per-subsystem status, dependencies, risks and
  the next milestone.
- [`documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`](documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md):
  language and toolchain inventory, support levels and staged plan.
- [`documentation/applications/FILE-FORMAT-COMPATIBILITY-PLAN.md`](documentation/applications/FILE-FORMAT-COMPATIBILITY-PLAN.md):
  file-format capability levels and modular compatibility architecture.
- [`PROJECT-STATUS.md`](PROJECT-STATUS.md): current implemented state.
- [`third-party/INVENTORY.md`](third-party/INVENTORY.md): third-party
  components and their licenses.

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

Language is chosen per component by technical suitability. There are no
language quotas.

Programming languages:

- Rust: current kernel and crate language, and systems code where `no_std`
  suits it.
- Assembly: boot, CPU startup, interrupt entry, context switching, and other
  architecture-specific operations.
- C: selected low-level interfaces or interoperability where justified.
- C++: selected components only where there is a clear technical reason.
- C#: development utilities, SDK tools, and selected user applications after a
  suitable runtime exists.
- Python: optional development automation.
- Lua: planned scripting surface, if a sandbox and runtime are approved.
- GLSL: shader source, if and when a graphics backend exists.

Configuration and data formats, which are not programming languages:

- TOML: project and build configuration.
- JSON: machine-readable data and interchange.
- CFG: simple key-value system configuration, if adopted.

The kernel must not depend on a managed runtime.

## Operating model

NOVA OS has one everyday operating mode: the desktop experience a normal user
gets after sign-in. A headless or server role is a configuration of the same
system, not a second mode. The earlier "Core Mode" and "Desktop Mode" split is
retired; see the project decisions document.

First-run setup offers profiles: Everyday, Gaming, School, Work, Creative,
Development, Privacy, and Accessibility. A profile is a configuration bundle
that can be combined and changed later. Each profile screen explains what it
installs, which services start, the storage and RAM estimate, power and
performance effects, permissions, and how to reverse it. Nothing is installed
without explicit consent.

Recovery, the installer, diagnostics, and development tools are specialized
environments and utilities, not everyday modes.

## Desktop components (working names)

Official applications use independent names. A mandatory "NOVA" prefix is not
used, and final names are not settled. The names below are working examples
only.

### File manager (working name: NOVA Explorer)

A native file manager planned to include tabs, panes, navigation, bookmarks,
search, metadata, previews, file operations, sorting, filtering, keyboard
shortcuts, accessibility, and transparent storage reporting.

### System monitor (working name: NOVA Task Monitor)

A native system monitor planned to include process lists and hierarchies,
per-core CPU use, memory, disk and network activity, GPU information where
drivers expose it, services, startup applications, process details, and
performance history.

### Taskbar (working name: NOVA Taskbar)

A configurable taskbar planned to support position, size, alignment, icon
spacing, themes, transparency, auto-hide, multiple displays, clock, system
tray, application grouping, notifications, and accessibility options.

These are goals, not existing features. No desktop shell, window manager, or
compositor exists.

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

There is no GPU driver, no acceleration, and no Vulkan, OpenGL, or OpenCL
backend. Display output is the firmware framebuffer drawn by the
`nova-graphics` crate, and that is the only working path.

Long-term research targets include Vulkan, OpenGL, OpenGL ES, OpenCL, GLSL,
SPIR-V, and software rendering where practical. The GPU architecture is
vendor-neutral; NVIDIA is the first research target. The bootloader framebuffer
stays as the fallback display path.

A graphics API is not operational merely because its headers or loader exist.
Native device drivers, memory management, command submission, synchronization,
and backend validation are required. See
[`documentation/hardware/NOVA-OS-Hardware-and-Driver-Research.md`](documentation/hardware/NOVA-OS-Hardware-and-Driver-Research.md).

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

Tracked directories:

- `boot/`: bootloader configuration.
- `kernel/`: kernel core.
- `architecture/`: CPU-specific boundaries and port notes.
- `crates/`: reusable Rust subsystems.
- `documentation/`: architecture, standards, research, and plans.
- `licenses/`: license texts referenced by `LICENSES.md`.
- `scripts/`: host-side build, check and boot-test scripts.
- `tools/`: tracked Limine and OVMF build inputs; see
  [`tools/README.md`](tools/README.md).
- `third-party/`: third-party component inventory.

Reserved directories. These are planned and contain no tracked files, so a
fresh clone does not contain them. Git does not store empty directories.

- `applications/`: native applications.
- `assets/`: shared visual assets.
- `benchmarks/`: performance benchmarks.
- `compatibility/`: foreign application formats and runtimes.
- `configuration/`: system configuration and profiles.
- `desktop/`: graphical desktop components.
- `drivers/`: device and bus drivers.
- `engines/`: runtime and rendering engines.
- `examples/`: example applications and drivers.
- `formats/`: native file format definitions.
- `graphics/`: rendering and display stack beyond the graphics crate.
- `input/`: input subsystem.
- `installer/`: installation workflow.
- `networking/`: network stack.
- `recovery/`: diagnostics and repair.
- `runtime/`: language and application runtimes.
- `sdk/`: software development kit.
- `storage/`: storage stack and filesystems.
- `system/`: system services.
- `tests/`: integration and hardware tests.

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
In particular, see [tools/limine/3RDPARTY.md](tools/limine/3RDPARTY.md) and
[third-party/INVENTORY.md](third-party/INVENTORY.md).
Application and file-format compatibility goals do not grant rights to
redistribute proprietary applications, codecs, firmware, or other materials.
