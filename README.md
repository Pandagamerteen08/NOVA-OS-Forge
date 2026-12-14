<a name="nova-os"></a>

<p align="center">
  <img src="assets/branding/nova-mark.svg" width="96" height="96" alt="NOVA OS mark">
</p>

<h1 align="center">NOVA OS</h1>

<p align="center">
  <strong>An experimental x86-64 operating system written in Rust.</strong><br>
  UEFI + Limine · read-only storage foundation · not usable yet
</p>

<p align="center">
  <sub>The current mark is temporary; a logo designer will create the final mark.</sub>
</p>

<p align="center">
  <a href="https://gitdiagram.com/pandagamerteen08/nova-os-forge?utm_source=readme&amp;utm_medium=badge"><img src="https://gitdiagram.com/diagram-badge.svg" alt="Architecture diagram"></a>
  <a href="https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml"><img src="https://img.shields.io/github/actions/workflow/status/Pandagamerteen08/NOVA-OS-Forge/rust-check.yml?branch=main&amp;style=flat-square&amp;label=validation" alt="NOVA OS Validation"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-GPL--3.0--or--later-4B7BEC?style=flat-square" alt="Licence: GPL-3.0-or-later"></a>
  <a href="https://github.com/Pandagamerteen08/NOVA-OS-Forge/releases"><img src="https://img.shields.io/badge/release-unreleased-E3B341?style=flat-square" alt="Release: unreleased"></a>
  <a href="https://github.com/Pandagamerteen08/NOVA-OS-Forge"><img src="https://img.shields.io/github/stars/Pandagamerteen08/NOVA-OS-Forge?style=flat-square" alt="GitHub stars"></a>
  <a href="https://github.com/Pandagamerteen08/NOVA-OS-Forge/forks"><img src="https://img.shields.io/github/forks/Pandagamerteen08/NOVA-OS-Forge?style=flat-square" alt="GitHub forks"></a>
</p>

<p align="center">
  <a href="#languages"><img src="https://img.shields.io/badge/language-Rust-000000?style=flat-square&amp;logo=rust&amp;logoColor=white" alt="Rust"></a>
  <a href="#languages"><img src="https://img.shields.io/badge/language-Python-3776AB?style=flat-square&amp;logo=python&amp;logoColor=white" alt="Python"></a>
  <a href="#languages"><img src="https://img.shields.io/badge/language-PowerShell-5391FE?style=flat-square&amp;logo=powershell&amp;logoColor=white" alt="PowerShell"></a>
  <a href="#languages"><img src="https://img.shields.io/badge/language-Shell-4EAA25?style=flat-square&amp;logo=gnubash&amp;logoColor=white" alt="Shell"></a>
  <a href="documentation/development/LINKER-SCRIPT.md"><img src="https://img.shields.io/badge/language-Linker_Script-6E4C13?style=flat-square" alt="Linker Script"></a>
  <a href="#target-platform"><img src="https://img.shields.io/badge/target-x86--64-2F5BFF?style=flat-square" alt="Target: x86-64"></a>
  <a href="documentation/boot/BOOT-PLAN.md"><img src="https://img.shields.io/badge/boot-UEFI_%2B_Limine-6E4CFF?style=flat-square" alt="Boot: UEFI + Limine"></a>
  <a href="documentation/testing/TESTING-STRATEGY.md"><img src="https://img.shields.io/badge/tested-QEMU-2EA043?style=flat-square" alt="Tested in QEMU"></a>
  <a href="documentation/storage/STORAGE-ARCHITECTURE.md"><img src="https://img.shields.io/badge/storage-read--only-0F766E?style=flat-square" alt="Read-only storage"></a>
  <a href="PROJECT-STATUS.md"><img src="https://img.shields.io/badge/status-pre--1.0_%2F_experimental-E3B341?style=flat-square" alt="Status: pre-1.0 / experimental"></a>
</p>

## Project status

NOVA OS is an early-stage, independent operating-system project written in Rust for x86-64. It boots on UEFI through Limine and is not based on Linux, Unix or Windows.

The kernel owns its page tables, runs isolated ELF64 test processes in ring 3, and has a read-only storage path from ATA through GPT, a bounded partition view and FAT12/FAT16/FAT32 metadata, allocation-table entries and cluster chains. The local six-entry QEMU suite and all six CI jobs pass.

NOVA OS is **not usable yet**. There is no mounted filesystem, directory or file access, no writable storage, no network stack and no desktop. It has not run on physical hardware.

**At a glance**

- Boots on QEMU/OVMF through UEFI and Limine, owns its page tables, and runs isolated ring-3 processes.
- Reaches FAT12/FAT16/FAT32 table entries and bounded chains through a read-only storage path.
- Passes 795 host tests, the six-entry QEMU suite and all six CI jobs; no physical-hardware result exists.

The detailed capability table, evidence and milestone history are in [PROJECT-STATUS.md](PROJECT-STATUS.md).

[Back to top](#nova-os)

## Table of contents

**Overview**

- [Project status](#project-status)
- [What works today](#what-works-today)
- [Major limitations](#major-limitations)

**Project details**

- [Documentation](#documentation)
- [Architecture diagram](documentation/ARCHITECTURE-DIAGRAM.md)
- [Languages](#languages)
- [Build and test](#build-and-test)
- [Repository layout](#repository-layout)
- [Target platform](#target-platform)

**Community and terms**

- [Contributing](#contributing)
- [Security](#security)
- [Licence](#licence)

## What works today

- **Boot and platform:** UEFI boot through Limine, COM1 serial diagnostics, Limine framebuffer output, memory-map and HHDM validation, and ACPI MADT discovery.
- **CPU and memory:** CPUID, NOVA-owned GDT/TSS/IDT, 4 KiB physical-frame allocator, NOVA-owned page tables and CR3 switch, W^X kernel layout, and a bounded bootstrap heap.
- **Interrupts and time:** PAT/uncacheable APIC mappings, local APIC timer, one PIT route through the I/O APIC, IRQ registration and dispatch, and a preemptive single-core scheduler.
- **User mode:** `int 0x80` syscall entry, ring-3 execution, static ELF64 loading, a process table, per-process address spaces, frame reclamation, and isolation and W^X fault tests.
- **Devices:** legacy PCI and PCI Express ECAM enumeration, BAR decoding and resource claims, one QEMU `edu` driver with MSI and constrained DMA, and a read-only ATA PIO path used only by the block-test entry.
- **Storage:** read-only block abstraction, GPT validation, a bounded partition view, FAT volume validation, and FAT table and cluster-chain validation. All paths are bounded and read-only.
- **Validation:** 795 workspace host tests, 23 of them in `nova-filesystem`; the full six-entry QEMU suite; and the six-job `NOVA OS Validation` workflow.

The capability table with evidence, qualifications and QEMU details is in [PROJECT-STATUS.md](PROJECT-STATUS.md). A directory or a design document is not evidence that a subsystem works.

[Back to top](#nova-os)

## Major limitations

- No mounted filesystem, directory enumeration, file opening or file-content access.
- No writable storage, formatting, repair or FAT copy comparison. The ATA path is read-only.
- QEMU and OVMF only; physical hardware has not been validated.
- One processor, one ATA primary master and no SMP, IOMMU or general driver model.
- No KPTI, demand paging, copy-on-write, signals, threads, process-creation syscall or POSIX environment.
- No network stack, audio, input stack, GPU driver, compositor or desktop.
- No installer, release or stable ABI. The project is pre-1.0 and experimental.

See [PROJECT-STATUS.md](PROJECT-STATUS.md) and the [roadmap](ROADMAP.md) for the full limits and planned work.

[Back to top](#nova-os)

## Documentation

Start at the [documentation index](documentation/README.md). The main entry points are:

| Document | Read it for |
| --- | --- |
| [PROJECT-STATUS.md](PROJECT-STATUS.md) | Capability table, evidence, limits and milestone close-outs |
| [ROADMAP.md](ROADMAP.md) | Detailed milestones, dependencies and exit criteria |
| [CHANGELOG.md](CHANGELOG.md) | The latest meaningful change and its validation |
| [documentation/README.md](documentation/README.md) | The complete technical documentation index |
| [ARCHITECTURE-DIAGRAM](documentation/ARCHITECTURE-DIAGRAM.md) | Theme-neutral Mermaid overview of the boot, runtime and storage path |
| [STORAGE-ARCHITECTURE](documentation/storage/STORAGE-ARCHITECTURE.md) | The read-only storage layers and trust boundaries |
| [FAT-TABLE-AND-CHAINS](documentation/filesystems/FAT-TABLE-AND-CHAINS.md) | The latest storage milestone, tests and limits |
| [TESTING-STRATEGY](documentation/testing/TESTING-STRATEGY.md) | Test levels, evidence rules and QEMU policy |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Development setup, commands and review flow |
| [SECURITY.md](SECURITY.md) | Private vulnerability reporting |
| [LICENSES.md](LICENSES.md) | Software, documentation and artwork licences |

[Back to top](#nova-os)

## Languages

Only a language with tracked source files is listed. Markdown, README and plain-text files are not counted, and `.gitattributes` exclusions keep vendored files out. The block is generated by `sh scripts/unix/nova.sh languages` (or `scripts\windows\nova.ps1 languages` on Windows) and checked by `nova languages --check`.

<!-- languages:start -->

| Language                 | Files |     Bytes | Share of source bytes |
| ------------------------ | ----: | --------: | --------------------: |
| Rust                     |   102 | 1,454,462 |                 88.6% |
| PowerShell               |    11 |    39,577 |                  2.4% |
| Python                   |    13 |   141,098 |                  8.6% |
| Shell                    |    15 |     4,395 |                  0.3% |
| Linker Script            |     1 |     2,735 |                  0.2% |
| **All source languages** |   142 | 1,642,267 |                100.0% |

Only languages with tracked source files are listed. Markdown, README
and plain-text files are not counted, and neither are vendored files
marked `linguist-detectable=false` in `.gitattributes`.

Full page: [documentation/LANGUAGES.md](documentation/LANGUAGES.md).

<!-- languages:end -->

[Back to top](#nova-os)

## Build and test

The development host is not the target. Every host builds the kernel for `x86_64-unknown-none`.

| Host | Status |
| --- | --- |
| Windows 10 and 11 | Primary host |
| macOS on Apple silicon and Intel | Supported; host checks run in CI |
| Linux | Supported; host checks run in CI |
| FreeBSD | Shared tooling; advisory CI only |

Required tools: Python 3.8 or newer (standard library only), Rust with `rustup`, `xorriso` and QEMU with OVMF. The OVMF and Limine payloads are tracked in `tools/`. Do not download replacements.

One implementation runs on every host:

| Task | Linux, Unix, and macOS | Windows |
| --- | --- | --- |
| Check the environment | `sh scripts/unix/nova.sh env` | `.\scripts\windows\nova.ps1 env` |
| Check the workspace | `sh scripts/unix/nova.sh check` | `.\scripts\windows\nova.ps1 check` |
| Run workspace tests | `sh scripts/unix/nova.sh test` | `.\scripts\windows\nova.ps1 test` |
| Build the ISO | `sh scripts/unix/nova.sh build` | `.\scripts\windows\nova.ps1 build` |
| Run the QEMU boot suite | `sh scripts/unix/nova.sh boot-test --all` | `.\scripts\windows\nova.ps1 boot-test --all` |
| Verify the repository | `sh scripts/unix/nova.sh verify` | `.\scripts\windows\nova.ps1 verify` |
| Open the graphical VM | `sh scripts/unix/nova.sh vm` | `.\scripts\windows\nova.ps1 vm` |

The build writes one consolidated ISO to `build/candidate/nova-os-uefi-candidate.iso`, with a SHA-256 file and a JSON manifest. It contains four independently compiled kernels and four Limine menu entries:

| Menu entry | Kernel configuration | Purpose |
| --- | --- | --- |
| `NOVA OS - Normal Candidate` | No test feature | Normal boot and the driver/DMA checks |
| `NOVA OS - CPU Exception Test` | `exception-test` | Runs `UD2` and the three IST stack gates |
| `NOVA OS - Page-Fault Test` | `page-fault-test` | Reads one unmapped address and checks CR2 and the error code |
| `NOVA OS - Block Device Test` | `block-test` | Reads and validates one disposable 40 MiB GPT disk and its FAT12/FAT16/FAT32 volumes, table entries and bounded chains through `nova-storage`; no writes |

The normal kernel contains no controlled-test, ATA, generic-storage, GPT, partition or FAT code. The build rejects a kernel with a test or storage marker in the wrong image. A default boot selects the normal entry after the Limine timeout.

Use these commands:

```sh
sh scripts/unix/nova.sh build
sh scripts/unix/nova.sh boot-test --all
```

The suite boots all four required entries plus the existing driver and DMA checks from the same ISO. Individual checks remain available for debugging: `nova boot-test --exception-test`, `--page-fault-test`, `--driver-test`, `--dma-test` and `--block-test`.

A failed build never replaces the previous candidate. The known-good ISO is separate and is never written by a build or a boot test. Promotion requires a matching candidate hash and passing evidence from `boot-test --all`:

```sh
sh scripts/unix/nova.sh promote-known-good
```

The promotion command first preserves the current known-good as `build/known-good/nova-os-uefi-previous.iso`, verifies that copy, stages the validated candidate, and verifies the promoted file. A failed promotion leaves the previous known-good in place or restores it.

The local gate is `nova check`, `nova test`, `nova verify`, `nova languages --check`, the ISO build and the QEMU boot test. CI runs host checks on Windows, Ubuntu and macOS, normal and controlled QEMU boots on Windows and Linux, and an advisory FreeBSD tooling check. The current local suite has 795 tests. Detail and run history are in [PROJECT-STATUS.md](PROJECT-STATUS.md); do not report an unrun check as a pass.

The local `build/` folder has two release folders and one test folder:

- `build/candidate/` holds the latest candidate ISO.
- `build/known-good/` holds the current known-good ISO and its previous copy.
- `build/tests/` holds older single-test images. The consolidated build does not write them.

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
assets/           Original branding and category scaffolds; not copied into the ISO
media/            Screenshots, videos, diagrams and project media
licenses/         Canonical licence texts
third-party/      Third-party inventory and notices
```

[Back to top](#nova-os)

## Target platform

- CPU architecture: x86-64. This is the only current target.
- Firmware: UEFI.
- Bootloader: Limine.
- Virtual test platform: QEMU with OVMF.
- Kernel direction: modular monolithic.
- Kernel implementation: Rust `no_std` where appropriate.
- Initial display: Limine-provided framebuffer through `nova-graphics`.
- Validation order: virtual machines first, physical hardware later.

Other CPU architectures are future ports, not compatibility claims. See [FUTURE-DIRECTIONS](documentation/FUTURE-DIRECTIONS.md).

[Back to top](#nova-os)

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and the [repository standards](documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md). Run the smallest check that covers your change, and state what you could not test.

[Back to top](#nova-os)

## Security

Report a problem through GitHub private vulnerability reporting as described in [SECURITY.md](SECURITY.md). Do not open a public issue.

[Back to top](#nova-os)

## Licence

Software is licensed under GPL-3.0-or-later. Documentation and original NOVA artwork are licensed under CC BY 4.0. See [LICENSES.md](LICENSES.md), [licenses/README.md](licenses/README.md), [LICENSE](LICENSE) and the [brand asset notice](assets/branding/README.md).

[Back to top](#nova-os)
