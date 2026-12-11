# NOVA OS

An experimental, independent x86-64 operating system written in Rust, booting
through UEFI and Limine. Not usable yet.

NOVA OS is an operating-system research and development project. It is not based
on Linux, Unix or Windows.

## Project status

The repository contains a bootable x86-64 kernel baseline. It boots through
Limine using UEFI, initializes COM1 serial output, requests and validates the
Limine memory map and Higher Half Direct Map (HHDM), initializes a 4 KiB
physical frame allocator, enumerates PCI devices, renders a boot screen through
the firmware-provided framebuffer and halts.

The memory-discovery milestone (K1) and the physical frame allocator are
implemented, unit-tested and QEMU-verified. The allocator manages complete
4 KiB frames from usable memory regions. It supports up to 64 GiB with a 2 MiB
static bitmap. If a machine reports more usable memory than the bitmap can
track, initialization fails with an explicit error and the kernel halts; the
allocator does not silently ignore memory. This is not a page-table manager,
virtual memory system or kernel heap.

K2 CPU descriptor work is implemented and QEMU-verified. NOVA identifies the
processor through CPUID, loads its own GDT, TSS and IDT, reads back the live
GDTR, IDTR, segment and task registers, validates them, and proves IST stack
selection with three controlled test gates. A dedicated exception-test build
executes `UD2` and reports the real invalid-opcode exception: vector 6, error
code zero, kernel code segment, instruction pointer and processor flags.

Real NMI, double-fault and machine-check delivery is not verified. Interrupt
controllers, external IRQ routing, timers and scheduling are still missing.

K3.1 paging foundations and K3.2 read-only page-table walking are implemented,
unit-tested and QEMU-verified. NOVA decodes x86-64 paging capabilities,
validates page-table entries, flags and permissions, and reports the active
paging state at boot. The live diagnostic reads Limine's page tables through
the HHDM, derives the root from CR3, translates the kernel entry point, the
CR3 root address and the framebuffer, and reports the results. Every
page-table page is checked against the memory map first. The walk is read-only: the kernel writes no
control register, changes no page-table entry, flushes no TLB entry and does
not change Limine's page tables. NOVA does not yet own a page-table manager,
map pages or provide a kernel heap.

Legacy PCI Configuration Mechanism #1 enumeration is implemented and
QEMU-verified. ACPI discovery, PCI ECAM, BAR resource management and driver
binding are not implemented.

NOVA OS is not yet a usable general-purpose operating system. It has no
NOVA-owned page table, mapping API, kernel heap, DMA support, operational
interrupt/timer subsystem, native device-driver framework, storage stack,
scheduler, user space or desktop environment.

Capability labels used by this project: **implemented**, **unit-tested**,
**build-verified**, **QEMU-verified**, **tested on physical hardware**, and
**planned**. A planned feature is not a working feature.

## Documentation

The [`documentation/README.md`](documentation/README.md) index lists every
document in the repository. Start there.

- To build NOVA or send a change: [`CONTRIBUTING.md`](CONTRIBUTING.md).
- To report a security problem: [`SECURITY.md`](SECURITY.md). Use the private
  channel. Do not open a public issue.
- Media of NOVA itself, such as screenshots, diagrams and video, belongs in
  [`media/`](media/).

## Target platform

- CPU architecture: x86-64. This is the only current target.
- Firmware: UEFI.
- Bootloader: Limine.
- Virtual test platform: QEMU with OVMF.
- Kernel direction: modular monolithic.
- Kernel implementation: Rust `no_std` where appropriate.
- Architecture-specific operations: x86-64 assembly, including assembly
  embedded through Rust where suitable.
- Initial display: Limine-provided framebuffer through `nova-graphics`.
- Validation order: virtual machines first, physical hardware later.

Other CPU architectures, including ARM64, are future ports and not current
compatibility claims. See
[`documentation/development/ARM64-PORTABILITY-NOTES.md`](documentation/development/ARM64-PORTABILITY-NOTES.md).

The development host is not the target. Building on Windows, macOS, Linux or
FreeBSD always compiles the kernel for `x86_64-unknown-none`. NOVA OS is not a
Windows, macOS, Linux or FreeBSD application, and it is not a Linux
distribution.

## Development hosts

| Host | Entry point | Status |
| --- | --- | --- |
| Windows 10 and 11 | `scripts/nova.ps1` and the original `.ps1` scripts | Primary host. |
| macOS (Apple silicon and Intel) | `scripts/nova` | Shared tooling and CI host checks. |
| Linux (Ubuntu, Debian, Fedora, Arch and others) | `scripts/nova` | Shared tooling and CI host checks. |
| FreeBSD | `scripts/nova` | Tooling provided. Not yet confirmed on a native FreeBSD host. |

FreeBSD is a separate operating system, not a Linux distribution. CI provides
only an advisory FreeBSD check because GitHub has no native FreeBSD runner. Do
not read that job as proof of a FreeBSD Rust build or QEMU boot.

The shared tooling is Python 3 with the standard library only. No Python
package is required. The implementation is in `scripts/core/`.

## Build and verification

Every host runs the same commands. On Windows, use `scripts/nova.ps1` instead
of `sh scripts/nova`.

| Task | Command |
| --- | --- |
| Check the environment | `sh scripts/nova env` |
| Check the workspace | `sh scripts/nova check` |
| Check formatting | `sh scripts/nova format` |
| Build the ISO | `sh scripts/nova build` |
| Run the QEMU boot test | `sh scripts/nova boot-test` |
| Run workspace tests | `sh scripts/nova test` |
| Verify the repository | `sh scripts/nova verify` |
| Open the graphical VM | `sh scripts/nova vm` |
| Report installed tools | `sh scripts/nova report` |
| Clean staging safely | `sh scripts/nova clean` |

A build writes `build/candidate/nova-os-uefi-candidate.iso` and a SHA-256 file.
A failed build keeps the previous candidate, and the known-good ISO in
`build/known-good/` is never written by a build. The QEMU test uses a temporary
OVMF variable store and leaves the tracked firmware files unchanged.

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for host prerequisites and the review
workflow, and
[`documentation/development/CROSS-PLATFORM-TOOLING.md`](documentation/development/CROSS-PLATFORM-TOOLING.md)
for the tooling design.

## Repository documents

- [`PROJECT-STATUS.md`](PROJECT-STATUS.md): current implementation snapshot.
- [`ROADMAP.md`](ROADMAP.md): subsystem milestones, dependencies and tests.
- [`documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md`](documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md):
  canonical architecture and long-term direction.
- [`documentation/boot/BOOT-PLAN.md`](documentation/boot/BOOT-PLAN.md): boot
  workflow and boot milestones.
- [`documentation/development/DEVELOPMENT-WORKFLOW.md`](documentation/development/DEVELOPMENT-WORKFLOW.md):
  day-to-day commands.
- [`documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md`](documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md):
  enforced repository rules.
- [`documentation/development/NOVA-OS-PROJECT-DECISIONS.md`](documentation/development/NOVA-OS-PROJECT-DECISIONS.md):
  settled decisions and open questions.
- [`USER-GUIDE.md`](USER-GUIDE.md): current user-facing scope and limitations.
- [`DEPLOYMENT.md`](DEPLOYMENT.md): current build and QEMU deployment workflow.
- [`API-REFERENCE.md`](API-REFERENCE.md): public and documented interfaces.

## Graphics direction

The only implemented display path is the firmware-provided framebuffer. There
is no native GPU driver or hardware acceleration. The long-term GPU
architecture is vendor-neutral, with NVIDIA as the first research target and
AMD and Intel considered through the same abstractions. The framebuffer remains
the fallback display path.

## Hardware compatibility

No universal hardware compatibility claim is made. QEMU success does not
establish physical-device support. Each device and configuration must be
identified and tested independently. Use QEMU before physical hardware. Do not
write experimental boot images, partition tables or filesystems to the disk
that hosts your development environment.

## Project governance

- [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md): expected behaviour and reporting.
- [`TERMS_OF_SERVICE.md`](TERMS_OF_SERVICE.md): draft terms, not in force.
- [`PRIVACY_POLICY.md`](PRIVACY_POLICY.md): draft policy, not in force.
- [`MAINTAINERS.md`](MAINTAINERS.md): project maintenance roles.
- [`COPYRIGHT.md`](COPYRIGHT.md): copyright ownership and attribution practice.
- [`TRADEMARKS.md`](TRADEMARKS.md): NOVA name and branding policy.
- [`ACKNOWLEDGMENTS.md`](ACKNOWLEDGMENTS.md): contributors and third-party
  projects.
- [`NOTICE`](NOTICE): third-party notices and provenance summary.
- [`CITATION.cff`](CITATION.cff): citation metadata for the project.
- [`HARDWARE-SECURITY.md`](HARDWARE-SECURITY.md): hardware and firmware
  security scope.
- [`REPRODUCIBILITY.md`](REPRODUCIBILITY.md): reproducible-build commitments.
- [`SUPPORT.md`](SUPPORT.md): where to ask, and what is not supported.

## Licensing

NOVA-authored software is licensed under GPL-3.0-or-later, and NOVA-authored
documentation under CC BY 4.0, subject to the notices in the repository.
Third-party code, firmware, assets and other materials retain their own terms.
See [`LICENSES.md`](LICENSES.md) for the component map and
[`third-party/INVENTORY.md`](third-party/INVENTORY.md) for third-party
components. Do not change licence files or legal notices without explicit
approval.
