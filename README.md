# NOVA OS

<p align="center">
  <img src="assets/branding/nova-mark.svg" width="96" height="96" alt="NOVA OS mark">
</p>

NOVA OS is an experimental x86-64 operating system written in Rust. It boots
through UEFI and Limine, runs preemptive concurrent ring-3 processes, has a
read-only FAT mount boundary with bounded file handles, and launches a native
full-screen ring-3 Terminal with its own NOVA command language, six MVP
commands and a Ctrl+Alt+T focus shortcut. It is not yet a general-purpose OS.

UEFI + Limine · read-only FAT mount boundary · pre-1.0

The current mark is temporary; a logo designer will create the final mark.

## Badge collection

### Project and repository

[![Status: pre-1.0 / experimental](https://img.shields.io/badge/status-pre--1.0_%2F_experimental-E3B341?style=flat-square)](PROJECT-STATUS.md)
[![Release: unreleased](https://img.shields.io/badge/release-unreleased-E3B341?style=flat-square)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/releases)
[![Licence: GPL-3.0-or-later](https://img.shields.io/badge/licence-GPL--3.0--or--later-4B7BEC?style=flat-square)](LICENSE)
[![Docs: CC BY 4.0](https://img.shields.io/badge/docs-CC%20BY%204.0-F05A47?style=flat-square)](LICENSES.md)
[![GitHub stars](https://img.shields.io/github/stars/Pandagamerteen08/NOVA-OS-Forge?style=flat-square)](https://github.com/Pandagamerteen08/NOVA-OS-Forge)
[![GitHub forks](https://img.shields.io/github/forks/Pandagamerteen08/NOVA-OS-Forge?style=flat-square)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/forks)
[![GitHub issues](https://img.shields.io/github/issues/Pandagamerteen08/NOVA-OS-Forge?style=flat-square)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/issues)
[![GitHub last commit](https://img.shields.io/github/last-commit/Pandagamerteen08/NOVA-OS-Forge?style=flat-square)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/commits/main)

### Build and CI

[![NOVA OS Validation](https://img.shields.io/github/actions/workflow/status/Pandagamerteen08/NOVA-OS-Forge/rust-check.yml?branch=main&style=flat-square&label=validation)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)
[![Host checks: Windows, Linux and macOS](https://img.shields.io/badge/host%20checks-Windows%20%7C%20Linux%20%7C%20macOS-2EA043?style=flat-square)](CONTRIBUTING.md)
[![Tested in QEMU](assets/badges/nova-qemu-tested.svg)](documentation/testing/TESTING-STRATEGY.md)

### Platform and storage

[![NOVA OS x86-64](assets/badges/nova-x86-64.svg)](#current-target)
[![UEFI + Limine](assets/badges/nova-uefi-limine.svg)](#current-boot-method)
[![Rust no_std](assets/badges/nova-rust-no-std.svg)](documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
[![Read-only storage](assets/badges/nova-read-only-storage.svg)](documentation/storage/STORAGE-ARCHITECTURE.md)
[![FAT12, FAT16 and FAT32](assets/badges/nova-fat-directories.svg)](documentation/filesystems/FAT-DIRECTORIES.md)

### Documentation and community

[![NOVA OS documentation](assets/badges/nova-documentation.svg)](documentation/README.md)
[![Project status](https://img.shields.io/badge/status-evidence%20and%20limits-6E4CFF?style=flat-square)](PROJECT-STATUS.md)
[![Roadmap](https://img.shields.io/badge/plan-roadmap-0F766E?style=flat-square)](ROADMAP.md)
[![Contributing](https://img.shields.io/badge/contribute-guide-2EA043?style=flat-square)](CONTRIBUTING.md)
[![Security policy](https://img.shields.io/badge/security-private%20report-E05D44?style=flat-square)](SECURITY.md)

[Back to top](#nova-os)

## Table of contents

### Overview

- [Badge collection](#badge-collection)
- [Project overview](#project-overview)
- [Current capabilities](#current-capabilities)
- [Known limitations](#known-limitations)

### Languages and platform

- [Current Languages & Tooling](#current-languages--tooling)
- [Future Languages](#future-languages)
- [Current Target](#current-target)
- [Future Targets](#future-targets)
- [Current Boot Method](#current-boot-method)

### Project details

- [Documentation](#documentation)
- [Build and test](#build-and-test)
- [Repository layout](#repository-layout)
- [Contributing and security](#contributing-and-security)
- [AI-assisted engineering](#ai-assisted-engineering)
- [Licence](#licence)

[Back to top](#nova-os)

## Current Languages & Tooling

<!-- languages:start -->

[![Rust](https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![PowerShell](https://img.shields.io/badge/PowerShell-5391FE?style=for-the-badge&logo=powershell&logoColor=white)](https://learn.microsoft.com/powershell/)
[![Python](https://img.shields.io/badge/Python-3776AB?style=for-the-badge&logo=python&logoColor=white)](https://www.python.org/)
[![Shell](https://img.shields.io/badge/Shell-4EAA25?style=for-the-badge&logo=gnubash&logoColor=white)](https://www.gnu.org/software/bash/)
[![Linker Script](https://img.shields.io/badge/Linker%20Script-6E4C13?style=for-the-badge)](documentation/development/LINKER-SCRIPT.md)

| Language                 | Files |     Bytes | Share of source bytes |
| ------------------------ | ----: | --------: | --------------------: |
| Rust                     |   126 | 2,385,505 |                 87.3% |
| PowerShell               |    11 |    39,577 |                  1.4% |
| Python                   |    19 |   298,483 |                 10.9% |
| Shell                    |    15 |     4,648 |                  0.2% |
| Linker Script            |     2 |     3,970 |                  0.1% |
| **All source languages** |   173 | 2,732,183 |                100.0% |

Only languages with tracked source files are listed. Markdown, README
and plain-text files are not counted, and neither are vendored files
marked `linguist-detectable=false` in `.gitattributes`.

Full page: [documentation/LANGUAGES.md](documentation/LANGUAGES.md).

<!-- languages:end -->

[Back to top](#nova-os)

## Future Languages

Future languages are options under consideration. None is part of the current
build.

- **C and C++** — conditional interoperability only, if a real component or
  library needs it.
- **WebAssembly** — a research candidate for a bounded foreign runtime after the
  native platform is stable.

Other application runtimes are not adopted. The roles, gates and status of every
language are in the [language and toolchain plan](documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md).

[Back to top](#nova-os)

## Current Target

- CPU architecture: x86-64.
- Rust target: `x86_64-unknown-none` (freestanding).
- Firmware: UEFI.
- Bootloader: Limine.
- Virtual test platform: QEMU with OVMF.
- Kernel implementation: Rust `no_std` where required, with x86-64 assembly for
  low-level entry and architecture operations.

This is the only supported target. See the [boot plan](documentation/boot/BOOT-PLAN.md).

[Back to top](#nova-os)

## Future Targets

- **Physical x86-64 hardware** — future validation target. QEMU and OVMF are the
  only tested platforms today.
- **ARM64 (AArch64)** — documented future port. It is not implemented or tested.
  It needs a separate linker script, boot path, AAVMF firmware, PL011 UART and
  QEMU `virt` work.

No other architecture is supported. RISC-V is not a current project plan. See
[FUTURE-DIRECTIONS](documentation/FUTURE-DIRECTIONS.md).

[Back to top](#nova-os)

## Current Boot Method

1. UEFI firmware starts the Limine bootloader.
2. Limine loads the NOVA OS kernel and supplies boot information and a
   framebuffer.
3. The NOVA OS kernel initializes the platform.

Limine is a separate bootloader. It is not part of the NOVA kernel. The normal,
exception, page-fault and block-test kernels all use this path. See the
[boot plan](documentation/boot/BOOT-PLAN.md).

[Back to top](#nova-os)

## Project overview

NOVA OS is an independent operating-system research and development project. It
may incorporate useful design ideas, concepts and features found in Windows,
Linux and Unix systems. It is not based on Windows, Linux or Unix, and it does
not claim compatibility with them.

The kernel owns its page tables, runs isolated ELF64 test processes in ring 3,
and preempts two independent user processes from the local APIC timer. Its
read-only storage path runs from ATA through GPT, a bounded partition view,
FAT12/FAT16/FAT32 validation, tables, directories, files, absolute paths and a
validated mount boundary with bounded file handles. It also has a PS/2 keyboard
driver and a bounded kernel logging sink. NOVA OS is not usable yet: there is no
general VFS, file syscall interface, disk-backed ELF loader, writable storage,
network stack, audio, GPU acceleration, pointer input or desktop.

The detailed capability table, evidence and limits are in
[PROJECT-STATUS.md](PROJECT-STATUS.md).

[Back to top](#nova-os)

## Current capabilities

- Boots on QEMU/OVMF through UEFI and Limine, with COM1 serial diagnostics and
  Limine framebuffer output.
- Owns its GDT/TSS/IDT and page tables; has a 4 KiB frame allocator, a locked
  bootstrap heap, a preemptive single-core scheduler, ring-3 ELF64 processes,
  validated syscalls with bounded spawn/wait/yield, process isolation,
  retryable teardown, descendant reaping after parent exit or fault, and a
  concurrent two-process timer-preemption test with CR3 switching, FPU/SSE
  isolation and frame reclamation.
- Enumerates PCI and PCI Express ECAM devices; has one QEMU `edu` driver with MSI
  and constrained DMA, a read-only ATA PIO path used only by the block-test
  entry, a PS/2 keyboard driver over i8042 IRQ1 with a bounded key queue, and a
  kernel logging sink at boot.
- Validates GPT, exposes one bounded partition view, and validates
  FAT12/FAT16/FAT32 metadata, allocation-table entries, bounded cluster chains,
  directory entries with short 8.3 names and validated long filenames, file
  contents and absolute paths. A read-only mount with a fixed table of eight
  generation-checked file handles is exercised by the block-test entry. All
  storage paths are read-only.
- The six-entry QEMU suite (normal, exception, page-fault, block, driver and
  DMA) and the six-job GitHub Actions workflow define the required validation.
  The six-entry suite passed on 2026-12-16 against the clean candidate ISO
  built from `6bc1900` (22,550,528 bytes, SHA-256
  `b8a3b5f6818850c8d709e9e7d1343cc15680b51e31a09ca5e16c8a8e34578dff`). It
  covered timer preemption, FPU/SSE isolation, spawn/wait/yield, subtree
  cleanup of exited or faulted parents, containment of corrupted timer and
  saved-slot user frames, keyboard IRQ decoding, logging records, the
  duplicate-vector-claim regression and FAT12/FAT16/FAT32 mount checks. All
  six GitHub Actions jobs passed for `6bc1900` in run `49692611748`. The
  candidate was not promoted, and the known-good ISO is unchanged. Physical
  hardware has not been tested.

[Back to top](#nova-os)

## Known limitations

- The read-only FAT mount boundary and its file handles exist in the kernel
  block-test path; there is no general VFS, file syscall interface, path
  namespace, permission model or disk-backed ELF loading. Mount reads reopen and
  skip from offset zero on each call, so I/O grows with the offset and nothing
  is cached.
- No writable storage, formatting, repair or FAT copy comparison. The ATA path is
  read-only.
- QEMU and OVMF only; physical hardware has not been validated.
- One processor, one ATA primary master and no SMP, IOMMU or general driver
  model. Kernel mappings are present in every user address space (no KPTI).
- Per-task x87/SSE state is saved and restored with eager `FXSAVE`/
  `FXRSTOR`, and the QEMU concurrent test checks XMM0, x87 control word and
  MXCSR isolation. Bounded `SYS_SPAWN`, `SYS_WAIT`, `SYS_YIELD` and
  `SYS_GETPPID` process lifecycle calls exist. There is no demand paging,
  copy-on-write, signals, threads, general file syscall interface or POSIX
  environment. The approved uniprocessor reference scope and deferred advanced
  features are in the [architecture scope report](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md).
  The classification for that scope is **Kernel foundation complete for the
  approved uniprocessor reference scope, physical hardware validation
  outstanding** (see [the completion report](documentation/reports/KERNEL-COMPLETION-REPORT.md)).
- Input is limited to a PS/2 keyboard over i8042 scan-code set 1 with no layout
  translation. The keyboard driver runs as a boot self-test and releases its
  IRQ route afterward. There is no pointer input, USB/HID, network stack,
  audio, GPU driver, compositor or desktop.
- The kernel logging core is wired to a COM1 sink at boot; existing boot
  diagnostics still call the serial helpers directly. No installer, release or
  stable ABI exists. The project is pre-1.0 and experimental.

See [PROJECT-STATUS.md](PROJECT-STATUS.md) and the [roadmap](ROADMAP.md) for the
full limits and planned work.

[Back to top](#nova-os)

## Documentation

Start at the [documentation index](documentation/README.md). The main entry points
are:

| Document | Read it for |
| --- | --- |
| [PROJECT-STATUS.md](PROJECT-STATUS.md) | Capability table, evidence, limits and milestone history |
| [ROADMAP.md](ROADMAP.md) | Detailed milestones, dependencies and exit criteria |
| [CHANGELOG.md](CHANGELOG.md) | The latest meaningful change and its validation |
| [documentation/README.md](documentation/README.md) | The complete technical documentation index |
| [AGENTS.md](AGENTS.md) | Durable instructions for AI coding agents and contributors |
| [AI-ASSISTED-ENGINEERING](documentation/development/AI-ASSISTED-ENGINEERING.md) | Roles, parallel work, review, approval and evidence policy for AI-assisted work |
| [REPOSITORY-STRUCTURE](documentation/architecture/REPOSITORY-STRUCTURE.md) | Current tree assessment and proposed future subsystem layout |
| [ISO-ARTIFACT-MANAGEMENT](documentation/development/ISO-ARTIFACT-MANAGEMENT.md) | Candidate and known-good ISO paths, hashes, promotion and rollback policy |
| [ISO-CONTENTS](documentation/development/ISO-CONTENTS.md) | Every file in the current development ISO, its purpose and provenance |
| [ISO-KERNEL-IMAGE-ANALYSIS](documentation/development/ISO-KERNEL-IMAGE-ANALYSIS.md) | The four kernel images and the recommendation to keep them separate |
| [ISO-REPRODUCIBILITY](documentation/development/ISO-REPRODUCIBILITY.md) | Observed ISO build variance and the fixed-date experiment |
| [EVIDENCE-LABELS](documentation/development/EVIDENCE-LABELS.md) | Implemented, host-tested, QEMU-tested, CI-verified, hardware-tested and release-ready |
| [PROJECT-LINE-COUNTS](documentation/reports/PROJECT-LINE-COUNTS.md) | Generated physical line counts for every tracked text file |
| [DEV-CONTAINER-EVALUATION](documentation/development/DEV-CONTAINER-EVALUATION.md) | Proposal and open questions for an optional Linux development container |
| [STORAGE-ARCHITECTURE](documentation/storage/STORAGE-ARCHITECTURE.md) | The read-only storage layers and trust boundaries |
| [FAT-TABLE-AND-CHAINS](documentation/filesystems/FAT-TABLE-AND-CHAINS.md) | The read-only FAT table and cluster-chain milestone |
| [FAT-DIRECTORIES](documentation/filesystems/FAT-DIRECTORIES.md) | The read-only short-entry root and subdirectory milestone |
| [FAT-FILE-READING](documentation/filesystems/FAT-FILE-READING.md) | The read-only FAT12/FAT16/FAT32 file-content streaming milestone |
| [FAT-PATH-RESOLUTION](documentation/filesystems/FAT-PATH-RESOLUTION.md) | The read-only absolute FAT path resolution and file-opening milestone |
| [FAT-MOUNT](documentation/filesystems/FAT-MOUNT.md) | The read-only FAT mount boundary and bounded file handles |
| [KERNEL-HEAP](documentation/memory/KERNEL-HEAP.md) | Locked bootstrap heap, marker validation and limits |
| [PS2-KEYBOARD](documentation/input/PS2-KEYBOARD.md) | i8042 initialization, IRQ1 routing and scan-code decoding |
| [KERNEL-LOGGING](documentation/logging/KERNEL-LOGGING.md) | Logging core, COM1 sink and boot diagnostic record |
| [CONCURRENT-USER-PREEMPTION](documentation/scheduling/CONCURRENT-USER-PREEMPTION.md) | Concurrent ring-3 preemption, frame switching and limits |
| [KERNEL-V1-READINESS](documentation/reports/KERNEL-V1-READINESS.md) | Kernel v1 scope, subsystem evidence, gaps and conclusion |
| [KERNEL-COMPLETION-REPORT](documentation/reports/KERNEL-COMPLETION-REPORT.md) | Current kernel foundation assessment, evidence and decisions |
| [KERNEL-COMPLETION-CRITERIA](documentation/reports/KERNEL-COMPLETION-CRITERIA.md) | Kernel foundation boundary, capability inventory and criteria |
| [KERNEL-ARCHITECTURE-SCOPE](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md) | Approved uniprocessor foundation scope, deferred features and scope direction |
| [EVIDENCE-INDEX](documentation/reports/EVIDENCE-INDEX.md) | Genuine QEMU/OVMF framebuffer captures, including the native Terminal prompt, and labeled verbatim host/QEMU log-excerpt images |
| [TERMINAL-DESIGN](documentation/terminal/TERMINAL-DESIGN.md) | Native Terminal design, owner-approved decisions, prerequisites, architecture and staged plan |
| [TERMINAL-IMPLEMENTATION](documentation/terminal/TERMINAL-IMPLEMENTATION.md) | Implemented Terminal architecture, ABI `0x040f`, command syntax, registry, font, build, QEMU tests and limits |
| [media/README](media/README.md) | Media layout, evidence rules, provenance and licence |
| [HARDWARE-VALIDATION-CHECKLIST](documentation/hardware/HARDWARE-VALIDATION-CHECKLIST.md) | Physical-hardware tests still required beyond QEMU |
| [TESTING-STRATEGY](documentation/testing/TESTING-STRATEGY.md) | Test levels, evidence rules and QEMU policy |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Development setup, commands and review flow |
| [SECURITY.md](SECURITY.md) | Private vulnerability reporting |
| [LICENSES.md](LICENSES.md) | Software, documentation and artwork licences |

[Back to top](#nova-os)

## Build and test

The development host is not the target. Every host builds the kernel for
`x86_64-unknown-none`. Required tools are Python 3.8 or newer (standard library
only), Rust with `rustup`, `xorriso` and QEMU with OVMF. The OVMF and Limine
payloads are tracked in `tools/`; do not download replacements.

| Host | Use |
| --- | --- |
| Windows 10 and 11 | Primary host |
| Linux and macOS | Supported host checks in CI |
| FreeBSD | Shared tooling; advisory CI only |

| Task | Linux, Unix and macOS | Windows |
| --- | --- | --- |
| Check the workspace | `sh scripts/unix/nova.sh check` | `.\scripts\windows\nova.ps1 check` |
| Run workspace tests | `sh scripts/unix/nova.sh test` | `.\scripts\windows\nova.ps1 test` |
| Build the ISO | `sh scripts/unix/nova.sh build` | `.\scripts\windows\nova.ps1 build` |
| Run the QEMU suite | `sh scripts/unix/nova.sh boot-test --all` | `.\scripts\windows\nova.ps1 boot-test --all` |

The build writes one consolidated ISO with four kernels and four Limine menu
entries. The normal, exception, page-fault and block-test kernels stay isolated.
The QEMU suite runs all six entries: normal, exception, page-fault, block,
driver and DMA. Detailed host, build, test and promotion rules are in
[CONTRIBUTING.md](CONTRIBUTING.md) and the
[testing strategy](documentation/testing/TESTING-STRATEGY.md).

[Back to top](#nova-os)

## Repository layout

```text
.github/          Workflows and issue templates
crates/           Host-testable libraries (memory, cpu, graphics, ...)
kernel/           The freestanding x86-64 kernel
boot/             Limine configuration
tools/            Limine, OVMF and tool provenance
core/             Shared Python host tooling
scripts/          Platform launchers in unix/ and windows/
documentation/    Current technical documents
assets/branding/  NOVA mark and brand notes; excluded from the ISO
assets/badges/    Temporary documentation badge SVGs; excluded from the ISO
assets/           Other asset category scaffolds
media/            Screenshots, videos, diagrams and evidence (see media/README.md)
licenses/         Canonical licence texts
third-party/      Third-party inventory and notices
```

[Back to top](#nova-os)

## Contributing and security

Read [CONTRIBUTING.md](CONTRIBUTING.md), [AGENTS.md](AGENTS.md) and the
[repository standards](documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md).
AI coding agents and their coordinators must also follow the
[AI-assisted engineering policy](documentation/development/AI-ASSISTED-ENGINEERING.md).
Run the smallest check that covers your change, and state what you could not
test.

Report a security problem through GitHub private vulnerability reporting as
described in [SECURITY.md](SECURITY.md). Do not open a public issue.

[Back to top](#nova-os)

## AI-assisted engineering

NOVA OS uses AI agents for implementation, testing, research, documentation and
review. Independent work runs concurrently when it is safe. Each agent has
explicit file ownership and coordinated dependencies. Independent review and
real test evidence are required. Human owner approval remains necessary for
architecture and other designated decisions. AI-generated work meets the same
engineering standards as other contributions.

Read the [AI-assisted engineering policy](documentation/development/AI-ASSISTED-ENGINEERING.md)
and [AGENTS.md](AGENTS.md) for the full rules.

[Back to top](#nova-os)

## Licence

Software is licensed under GPL-3.0-or-later. Documentation and original NOVA
artwork, including the temporary mark and the badge SVGs, are licensed under
CC BY 4.0. See [LICENSES.md](LICENSES.md),
[licenses/README.md](licenses/README.md), [LICENSE](LICENSE) and the
[brand asset notice](assets/branding/README.md).

[Back to top](#nova-os)
