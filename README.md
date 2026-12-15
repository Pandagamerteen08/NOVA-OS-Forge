# NOVA OS

![NOVA OS mark](assets/branding/nova-mark.svg)

NOVA OS is an experimental x86-64 operating system written in Rust. It boots
through UEFI and Limine and has a read-only FAT storage foundation. It is not
usable yet.

UEFI + Limine · read-only storage foundation · pre-1.0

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
- [Architecture diagram](#architecture-diagram)

### Project details

- [Documentation](#documentation)
- [Build and test](#build-and-test)
- [Repository layout](#repository-layout)
- [Contributing and security](#contributing-and-security)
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
| Rust                     |   105 | 1,672,584 |                 88.5% |
| PowerShell               |    11 |    39,577 |                  2.1% |
| Python                   |    13 |   170,510 |                  9.0% |
| Shell                    |    15 |     4,395 |                  0.2% |
| Linker Script            |     1 |     2,735 |                  0.1% |
| **All source languages** |   145 | 1,889,801 |                100.0% |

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

## Architecture diagram

[![Architecture diagram](https://gitdiagram.com/diagram-badge.svg)](https://gitdiagram.com/pandagamerteen08/nova-os-forge?utm_source=readme&utm_medium=badge)

The editable, theme-neutral Mermaid version is in
[documentation/ARCHITECTURE-DIAGRAM.md](documentation/ARCHITECTURE-DIAGRAM.md).
It follows the reader's GitHub theme and shows the boot, runtime, device and
read-only storage paths.

GitDiagram caches its diagram. It has no supported automatic refresh after
commits. Regenerate it from the page menu after engineering commits and verify
the repository, date and components. Do not regenerate a diagram that is already
current. The [diagram freshness notes](documentation/ARCHITECTURE-DIAGRAM.md#gitdiagram-freshness)
record the checks.

[Back to top](#nova-os)

## Project overview

NOVA OS is an independent operating-system research and development project. It
may incorporate useful design ideas, concepts and features found in Windows,
Linux and Unix systems. It is not based on Windows, Linux or Unix, and it does
not claim compatibility with them.

The kernel owns its page tables, runs isolated ELF64 test processes in ring 3,
and has a read-only storage path from ATA through GPT, a bounded partition view
and FAT12/FAT16/FAT32 metadata, allocation-table entries, bounded cluster
chains and short directory enumeration. NOVA OS is not usable yet: there is no
mounted filesystem, file-content access, writable storage, network stack or
desktop.

The detailed capability table, evidence and limits are in
[PROJECT-STATUS.md](PROJECT-STATUS.md).

[Back to top](#nova-os)

## Current capabilities

- Boots on QEMU/OVMF through UEFI and Limine, with COM1 serial diagnostics and
  Limine framebuffer output.
- Owns its GDT/TSS/IDT and page tables; has a 4 KiB frame allocator, a preemptive
  single-core scheduler, ring-3 ELF64 processes, validated syscalls, and process
  isolation and reclamation.
- Enumerates PCI and PCI Express ECAM devices; has one QEMU `edu` driver with MSI
  and constrained DMA, and a read-only ATA PIO path used only by the block-test
  entry.
- Validates GPT, exposes one bounded partition view, and validates
  FAT12/FAT16/FAT32 metadata, allocation-table entries and bounded cluster
  chains. It enumerates root and subdirectory entries with short 8.3 names and
  validated long filenames, with checked bounds. All storage paths are
  read-only.
- Host tests, the six-entry QEMU suite and the six-job GitHub Actions workflow
  pass. Physical hardware has not been tested.

[Back to top](#nova-os)

## Known limitations

- No mounted filesystem, file opening or file-content access. Directory
  enumeration returns short names and validated UTF-16 long names; it does not
  decode them to display text.
- No writable storage, formatting, repair or FAT copy comparison. The ATA path is
  read-only.
- QEMU and OVMF only; physical hardware has not been validated.
- One processor, one ATA primary master and no SMP, IOMMU or general driver
  model.
- No KPTI, demand paging, copy-on-write, signals, threads, process-creation
  syscall or POSIX environment.
- No network stack, audio, input stack, GPU driver, compositor or desktop.
- No installer, release or stable ABI. The project is pre-1.0 and experimental.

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
| [ARCHITECTURE-DIAGRAM](documentation/ARCHITECTURE-DIAGRAM.md) | Theme-neutral Mermaid overview of the boot, runtime and storage path |
| [STORAGE-ARCHITECTURE](documentation/storage/STORAGE-ARCHITECTURE.md) | The read-only storage layers and trust boundaries |
| [FAT-TABLE-AND-CHAINS](documentation/filesystems/FAT-TABLE-AND-CHAINS.md) | The read-only FAT table and cluster-chain milestone |
| [FAT-DIRECTORIES](documentation/filesystems/FAT-DIRECTORIES.md) | The read-only short-entry root and subdirectory milestone |
| [FAT-FILE-READING](documentation/filesystems/FAT-FILE-READING.md) | The read-only FAT12/FAT16/FAT32 file-content streaming milestone |
| [FAT-PATH-RESOLUTION](documentation/filesystems/FAT-PATH-RESOLUTION.md) | The read-only absolute FAT path resolution and file-opening milestone |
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
Detailed host, build, test and promotion rules are in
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
media/            Screenshots, videos, diagrams and project media
licenses/         Canonical licence texts
third-party/      Third-party inventory and notices
```

[Back to top](#nova-os)

## Contributing and security

Read [CONTRIBUTING.md](CONTRIBUTING.md) and the
[repository standards](documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md).
Run the smallest check that covers your change, and state what you could not
test.

Report a security problem through GitHub private vulnerability reporting as
described in [SECURITY.md](SECURITY.md). Do not open a public issue.

[Back to top](#nova-os)

## Licence

Software is licensed under GPL-3.0-or-later. Documentation and original NOVA
artwork, including the temporary mark and the badge SVGs, are licensed under
CC BY 4.0. See [LICENSES.md](LICENSES.md),
[licenses/README.md](licenses/README.md), [LICENSE](LICENSE) and the
[brand asset notice](assets/branding/README.md).

[Back to top](#nova-os)
