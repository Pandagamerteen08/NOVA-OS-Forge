# NOVA OS

NOVA OS is an independent operating-system research and development project. It is not based on Linux, Unix or Windows.

## Project status

The repository contains a first bootable x86-64 kernel baseline. It boots through Limine using UEFI, initializes COM1 serial output, requests and validates the Limine memory map and Higher Half Direct Map (HHDM), renders a boot screen through the firmware-provided framebuffer and halts.

The memory-discovery milestone (K1) is implemented in the recorded baseline. Memory discovery is not a physical allocator, page-table manager or kernel heap.

The next kernel milestone is K2: NOVA-owned CPU descriptor and exception infrastructure. GDT, TSS, IDT and exception-entry work has been developed locally, but activation and QEMU exception validation must be confirmed before it is described as complete. Local uncommitted work is not part of the GitHub baseline.

NOVA OS is not yet a usable general-purpose operating system. It has no complete memory manager, operational interrupt/timer subsystem, native device-driver framework, storage stack, scheduler, user space or desktop environment.

## Initial platform

- CPU architecture: x86-64.
- Firmware: UEFI.
- Bootloader: Limine.
- Virtual test platform: QEMU with OVMF.
- Kernel direction: modular monolithic.
- Kernel implementation: Rust `no_std` where appropriate.
- Architecture-specific low-level operations: x86-64 assembly, including assembly embedded through Rust where suitable.
- Initial display: Limine-provided framebuffer through `nova-graphics`.
- Validation order: virtual machines first, physical hardware later.

x86-64 is the only current target. Other CPU architectures are future ports, not current compatibility claims.

## Language policy

Language is selected by the needs of each component. The current kernel language set is Rust plus x86-64 assembly. PowerShell is used for the Windows development and verification workflow.

| Language | Intended role | Status |
| --- | --- | --- |
| Rust | Kernel, memory, hardware abstractions, drivers and system services | Current |
| x86-64 assembly | CPU entry, exception entry, context switching and architecture-specific operations | Current, as needed |
| PowerShell | Host build, test and repository scripts | Existing host tooling |
| C | Optional interoperability or reuse of suitable existing low-level code | Conditional future use |
| C++ | Optional components or vendor integrations with a demonstrated need | Conditional future use |
| C# | Possible SDK and desktop development tools after the relevant runtime exists | Future |
| GLSL | Shader source if a GPU graphics backend is implemented | Future |
| Lua / WebAssembly | Possible sandboxed scripting or application runtime | Long-term |
| Python | Optional host-side automation and research | Not a kernel dependency |

C and C++ are not required to build the current kernel. No additional compiler or runtime should be introduced merely to increase the language count. The kernel must not depend on a managed runtime.

Configuration and data formats such as TOML, JSON and YAML are not programming languages.

See `documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md` for the detailed policy.

## Project documents

- `PROJECT-STATUS.md`: current implementation snapshot.
- `ROADMAP.md`: detailed subsystem milestones, dependencies and tests.
- `documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md`: canonical architecture and long-term direction.
- `documentation/boot/BOOT-PLAN.md`: boot workflow and boot milestones.
- `documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`: language roles and toolchain policy.
- `documentation/development/NOVA-OS-PROJECT-DECISIONS.md`: settled decisions and open questions.
- `documentation/hardware/NOVA-OS-Hardware-and-Driver-Research.md`: hardware and driver feasibility research.
- `third-party/INVENTORY.md`: third-party components and licensing notices.

## Graphics direction

The only implemented display path is the firmware-provided framebuffer. There is no native GPU driver or hardware acceleration. The long-term GPU architecture is vendor-neutral, with NVIDIA as the first research target and AMD and Intel considered through the same abstractions. The framebuffer remains the fallback display path.

## Hardware compatibility

No universal hardware compatibility claim is made. QEMU success does not establish physical-device support. Each device and configuration must be identified and tested independently.

## Build and verification

The development scripts run on Windows PowerShell:

```powershell
.\scripts\Check-Environment.ps1
.\scripts\Check-Workspace.ps1
.\scripts\Build-NOVA.ps1
.\scripts\Test-NOVA.ps1
```

Other useful scripts include `Test.ps1`, `Format.ps1`, `Verify-Project.ps1` and `Report-Toolchains.ps1`. Consult each script's help or contents before changing its behaviour.

Use QEMU before physical hardware. Do not write experimental boot images, partition tables or filesystems to the host's primary Windows disk.

## Licensing

NOVA-authored software is licensed under GPL-3.0-or-later, and NOVA-authored documentation under CC BY 4.0, subject to the notices in the repository. Third-party code, firmware, assets and other materials retain their own terms. Do not change licence files or legal notices without explicit approval.
