# NOVA OS

<p align="center">
  <img src="assets/branding/nova-mark.svg" width="96" height="96" alt="NOVA OS mark">
</p>

NOVA OS is an experimental x86-64 operating system written in Rust. It boots
through UEFI and Limine, runs preemptive concurrent ring-3 processes, has
per-process capability handles and synchronous copy-through IPC, exposes a
writable FAT32 stack through a trusted ring-3 storage service, starts a native
ring-3 startup overlay and neutral session, and includes a native full-screen
ring-3 Terminal with its own NOVA command language, ten native commands, a
PS/2 mouse cursor and a Ctrl+Alt+T launch shortcut. Terminal is never launched
automatically. QEMU/OVMF runtime checks also cover first-run setup persistence,
Files, Settings, System Monitor, Package Manager, Help, writable Settings and
Accounts persistence, DHCP/ARP/ICMP networking and xHCI USB keyboard and mouse
enumeration. HDA audio initialization still fails, so audio stays unavailable
and the startup chime stays off. The installer runtime is not yet verified.
It is not yet a general-purpose OS.

UEFI + Limine · capability handles and IPC · writable FAT32 storage service · PS/2 input and USB HID enumeration · pre-1.0

The current mark is temporary; a logo designer will create the final mark.

![Neutral NOVA pre-desktop session with pointer cursor under QEMU/OVMF](media/screenshots/session/neutral-session.png)

*Genuine QEMU/OVMF framebuffer capture of the neutral pre-desktop session (ABI `0x0410`, 1024x768). It shows the NOVA mark, real uptime, keyboard and pointer status, shortcut help and the software cursor; Terminal is not running. There is no desktop shell. It is QEMU evidence, not physical-hardware validation.*

## Badge collection

Every badge is a custom NOVA SVG design. Repository and validation badges are
refreshed automatically from the GitHub API by the
[badge workflow](.github/workflows/badges.yml). See the
[badge system guide](assets/badges/README.md) for the complete inventory, data
sources, state meanings, SVG rules and maintenance.

### Project and repository

[![NOVA OS project status: pre-1.0 experimental](assets/badges/static/status-experimental.svg)](PROJECT-STATUS.md)
[![NOVA OS repository stars](assets/badges/generated/repo-stars.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge)
[![NOVA OS repository forks](assets/badges/generated/repo-forks.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/forks)
[![NOVA OS open issues](assets/badges/generated/repo-open-issues.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/issues)
[![NOVA OS repository licence](assets/badges/generated/repo-license.svg)](LICENSE)
[![NOVA OS last commit](assets/badges/generated/repo-last-commit.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/commits/main)
[![NOVA OS release status](assets/badges/generated/repo-release.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/releases)

### Validation

[![NOVA OS complete validation status](assets/badges/generated/validation-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)
[![NOVA OS GitHub workflow result](assets/badges/generated/validation-workflow.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)
[![NOVA OS host validation status](assets/badges/generated/validation-host-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)
[![NOVA OS Windows host validation](assets/badges/generated/validation-host-windows.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)
[![NOVA OS Linux host validation](assets/badges/generated/validation-host-linux.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)
[![NOVA OS macOS host validation](assets/badges/generated/validation-host-macos.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)
[![NOVA OS QEMU/OVMF validation](assets/badges/generated/validation-qemu-overall.svg)](documentation/testing/TESTING-STRATEGY.md)
[![NOVA OS Windows QEMU/OVMF validation](assets/badges/generated/validation-qemu-windows.svg)](documentation/testing/TESTING-STRATEGY.md)
[![NOVA OS Linux QEMU/OVMF validation](assets/badges/generated/validation-qemu-linux.svg)](documentation/testing/TESTING-STRATEGY.md)
[![NOVA OS FreeBSD VM tooling check](assets/badges/generated/validation-freebsd-advisory.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)

The complete validation badge aggregates all six tracked validation jobs and
requires a completed workflow. A failing tracked job makes it red even when the
GitHub workflow conclusion is green; the separate workflow result badge shows
GitHub's own workflow conclusion. Host, QEMU/OVMF and FreeBSD VM results remain
separately visible.

### Platform and capabilities

[![NOVA OS architecture: x86-64](assets/badges/static/platform-architecture.svg)](#current-target)
[![NOVA OS boot: UEFI and Limine](assets/badges/static/boot-uefi-limine.svg)](#current-boot-method)
[![NOVA OS kernel: Rust no_std](assets/badges/static/kernel-rust.svg)](documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
[![NOVA OS storage: read-only ATA and FAT](assets/badges/static/storage-read-only.svg)](documentation/storage/STORAGE-ARCHITECTURE.md)
[![NOVA OS filesystem: FAT12, FAT16 and FAT32](assets/badges/static/filesystem-fat.svg)](documentation/filesystems/FAT-DIRECTORIES.md)
[![NOVA Terminal: 10 native commands](assets/badges/static/terminal-native.svg)](documentation/terminal/TERMINAL-IMPLEMENTATION.md)
[![NOVA OS security: validated syscall boundary](assets/badges/static/security-boundary.svg)](documentation/syscalls/SYSCALL-ENTRY.md)

### Milestones

[![NOVA OS milestone: kernel foundation](assets/badges/static/milestone-kernel.svg)](documentation/reports/KERNEL-COMPLETION-REPORT.md)
[![NOVA OS milestone: Terminal hardening](assets/badges/static/milestone-terminal.svg)](documentation/terminal/TERMINAL-IMPLEMENTATION.md)

### Documentation and community

[![NOVA OS documentation index](assets/badges/static/docs-index.svg)](documentation/README.md)
[![NOVA OS documentation licence: CC BY 4.0](assets/badges/static/docs-license.svg)](LICENSES.md)
[![NOVA OS roadmap](assets/badges/static/roadmap.svg)](ROADMAP.md)
[![NOVA OS contributing guide](assets/badges/static/contributing.svg)](CONTRIBUTING.md)
[![NOVA OS security policy](assets/badges/static/security-policy.svg)](SECURITY.md)

[Back to top](#nova-os)

## Table of contents

### Overview

- [Badge collection](#badge-collection)
- [Project overview](#project-overview)
- [Current capabilities](#current-capabilities)
- [Visual tour](#visual-tour)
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

NOVA uses Rust as its primary kernel and systems language, with x86-64 assembly
inline and in global assembly blocks inside Rust. Python, PowerShell and shell
are host-side tooling languages only; they are not kernel dependencies. C and
C++ remain under evaluation for narrow interoperability, and other application
or shader languages are not adopted. A `.gitattributes` classification records
how GitHub Linguist counts a file type; it does not mean NOVA supports or uses
that language. GitHub Linguist reports repository-wide language statistics.

[![NOVA OS complete language inventory](assets/badges/generated/languages.svg)](documentation/languages/README.md)

The language panel lists every language detected by GitHub Linguist, including
PowerShell, Shell and Linker Script below GitHub's 1% native display threshold.
Percentages use one decimal place with round-half-up formatting that matches
GitHub's display precision; positive values that round to 0.0% show `<0.1%`,
zero bytes show `0%` and unavailable data shows `unavailable`. Exact byte
counts remain in `assets/badges/data.json`. It is refreshed automatically from
the GitHub Languages API by the existing badge workflow.

The canonical language index, status definitions and one dedicated page per
language are in [documentation/languages/README.md](documentation/languages/README.md).
The adoption policy and gates are in the
[language and toolchain plan](documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md).

[Back to top](#nova-os)

## Future Languages

Future languages are options under consideration. None is part of the current
build, and no compiler, runtime or integration exists for them.

- **C and C++** — under evaluation for conditional interoperability only, if a
  real component or library needs it.
- **WebAssembly** — not adopted; a research candidate for a bounded foreign
  runtime after the native platform is stable.
- Other application and shader languages in the
  [language index](documentation/languages/README.md) are not adopted.

The status, limitations and upgrade criteria of every language are in the
[language index](documentation/languages/README.md) and the
[language and toolchain plan](documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md).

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
2. Limine auto-boots the single production entry `NOVA OS` (`timeout: 0`,
   `default_entry: 1`) without a menu wait and loads `/boot/limine/nova-kernel`.
3. The kernel initializes the platform, starts the ring-3 supervisor, startup
   overlay and storage service, then shows the neutral pre-desktop session.
   Terminal is not launched automatically; Ctrl+Alt+T requests explicit
   launch, and Ctrl+Alt+Q closes Terminal and returns to the neutral session.

Limine is a separate bootloader. It is not part of the NOVA kernel. The
production ISO contains only that normal entry and kernel. The storage-probe,
exception, page-fault and block tests build isolated temporary single-entry
diagnostic images outside the repository; the normal, driver and DMA tests
use the production ISO. See the [boot plan](documentation/boot/BOOT-PLAN.md).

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
validated mount boundary with bounded file handles. On ordinary boot the kernel
grants a read-only block capability only to a trusted ring-3 storage service.
A minimal ring-3 supervisor starts the startup overlay, the storage service,
the neutral session and, only on request, the Terminal; it queries the storage
service over IPC and reports the real state (including no device) without
blocking startup. The storage probe runs only in an isolated diagnostic test
with a disposable disk. Ordinary applications reach files only through bounded
IPC requests. NOVA OS also has PS/2 keyboard and PS/2 mouse drivers, a software
pointer cursor in the neutral session, a host-tested audio/network policy core,
and a bounded kernel logging sink. It is not usable yet: there is no kernel
VFS, kernel file syscall interface, disk-backed ELF loader, writable storage,
network service, audio playback path, GPU acceleration, compositor, window
manager, installer, recovery environment, application suite or desktop shell.
USB HID, wired networking and HDA audio remain unimplemented at runtime.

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
  isolation and frame reclamation. The scheduler also supports explicit
  Blocked and Sleeping task waits: an empty keyboard queue blocks the Terminal
  task while other tasks and a dedicated idle loop run, and the keyboard IRQ
  wakes only the exact blocked owner.
- Enumerates PCI and PCI Express ECAM devices; has one QEMU `edu` driver with MSI
  and constrained DMA, a read-only ATA PIO path used by the block-test entry and
  by the trusted storage service on ordinary boot, a PS/2 keyboard driver over
  i8042 IRQ1 with a bounded key queue, and a kernel logging sink at boot.
- Validates GPT, exposes one bounded partition view, and validates
  FAT12/FAT16/FAT32 metadata, allocation-table entries, bounded cluster chains,
  directory entries with short 8.3 names and validated long filenames, file
  contents and absolute paths. A   read-only mount with a fixed table of eight
  generation-checked file handles is exercised by the block-test entry. On
  ordinary boot the trusted ring-3 storage service owns GPT/FAT mounts, path
  normalization and file/directory handles and serves versioned read-only IPC
  requests; ordinary applications never receive block handles. The production
  supervisor queries the service's real volume state (including no device,
  volumes or unavailable) and never launches the test probe. All storage paths
  are read-only.
- ABI `0x0410` adds calls 17-27 for per-process generation-tagged handles,
  explicit object types and rights, bounded synchronous copy-through IPC
  (Option A), one-shot reply handles, timeout/cancellation/peer-death handling,
  read-only block access and trusted-service start. Calls 0-16 and the
  four-entry process snapshot are unchanged. A minimal ring-3 supervisor starts
  the   native startup overlay, the trusted storage service and the neutral
  session with explicit kernel-granted capabilities. The production supervisor
  never launches the storage probe; that probe is an isolated diagnostic test.
- The supervisor never launches Terminal automatically. Ctrl+Alt+T makes the
  neutral session exit with status `42`; the supervisor then launches the
  single Terminal. Ctrl+Alt+Q closes Terminal cleanly and the supervisor starts
  a fresh neutral session. Terminal failure also returns to the session and
  does not stop the supervisor or kernel.
- PS/2 input: the i8042 keyboard service keeps IRQ1 active for ordered events,
  and the PS/2 mouse service uses IRQ12 plus IntelliMouse wheel reporting.
  `SYS_INPUT_POLL` (28) and `SYS_INPUT_STATUS` (29) extend ABI `0x0410` with
  versioned pointer/keyboard records and real input readiness. The neutral
  session draws a software cursor from real pointer events; QEMU injection
  verifies movement, left/right buttons and wheel. There is no USB HID, device
  manager, hotplug, multi-client input routing or compositor yet. See
  [documentation/input/PS2-MOUSE.md](documentation/input/PS2-MOUSE.md).
- The QEMU suite defines seven sequential tests: `normal`, `storage_probe`,
  `exception`, `page_fault`, `block`, `driver` and `dma`. The production ISO
  has one auto-booting `NOVA OS` entry and the normal kernel only; diagnostic
  images are built temporarily outside the repository and removed. The
  six-job GitHub Actions workflow defines the required validation. The clean
  candidate built from commit `606de54701898a11af4f5f0883afc753a04b5429`
  (`source_dirty: false`, 10,110,976 bytes, SHA-256
  `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`) passed all
  seven QEMU tests; local checks and candidate details are recorded in
  [PROJECT-STATUS.md](PROJECT-STATUS.md) and
  [EVIDENCE-INDEX](documentation/reports/EVIDENCE-INDEX.md). CI results for the
  pushed commit are checked in GitHub Actions. The current testing ISO,
  checksum, manifest and validation record are the files under
  `build/testing/`; read those files for the latest clean rebuild's source
  commit, SHA-256 and seven-test result. Earlier candidate passes (including
  the historical clean candidate from `2080ca0`) remain historical records. Implementation commit `1e72a6b` passed GitHub Actions
  run `49893573628`; later commits have their own tracked runs. Physical
  hardware has not been tested.

[Back to top](#nova-os)

## Visual tour

These canonical images show the implemented boot and Terminal paths. The
screenshots are genuine QEMU/OVMF framebuffer captures, not physical-hardware
validation. The diagrams are conceptual models, not screenshots or runtime
captures. Provenance and validation records are in
[EVIDENCE-INDEX](documentation/reports/EVIDENCE-INDEX.md).

### Boot screen

![Genuine QEMU/OVMF capture of the completed NOVA OS startup overlay showing NOVA OS, Startup complete, Mode: Normal, Storage Ready with no storage device detected, Display and Input Ready, Network and Audio Pending, and All required services ready](media/screenshots/boot/boot-normal.png)

*Genuine QEMU/OVMF framebuffer capture of the completed NOVA startup overlay
from a provisional stabilization candidate, before the final clean candidate
built from commit `606de54` passed the seven-test validation. It shows the real
no-device storage state and the completed startup screen; it is QEMU evidence,
not physical-hardware validation.*

### Terminal commands

![Genuine QEMU/OVMF capture of the NOVA Terminal help command listing the ten native NOVA commands and their usage](media/screenshots/terminal/terminal-help-qemu-ovmf.png)

*Genuine QEMU/OVMF capture of `help`, listing the ten native commands available
through ABI `0x0410`.*

![Genuine QEMU/OVMF capture of the NOVA Terminal system, memory, processes and uptime command output](media/screenshots/terminal/terminal-commands-qemu-ovmf.png)

*Genuine QEMU/OVMF capture of the read-only `system`, `memory`, `processes` and
`uptime` commands. Their records come from the kernel's ABI `0x0410`
information snapshots.*

### Conceptual diagrams

![Conceptual diagram of the NOVA Terminal architecture showing the ring-3 Terminal process, syscall boundary, kernel display service and Limine framebuffer](media/diagrams/architecture/terminal-architecture.svg)

*Conceptual diagram of the implemented Terminal architecture and display
boundary. It is not a screenshot; ring 3 has no direct framebuffer access.*

![Conceptual diagram of memory information flow from the frame allocator and kernel heap to the 104-byte MemoryInfo record, SYS_MEMORY_INFO and the Terminal memory command](media/diagrams/memory/memory-info-flow.svg)

*Conceptual diagram of aggregate frame and kernel-heap memory information flow
and availability flags. It is not a runtime capture.*

[Back to top](#nova-os)

## Known limitations

- The read-only FAT stack is exercised by the block-test entry and exposed on
  ordinary boot through the trusted ring-3 storage service's bounded IPC
  protocol (volumes, mounts, directories, stat, open, read, close). A normal
  boot with no disk reports the real no-device state and continues; the
  storage probe runs only in its isolated diagnostic test. There is no kernel
  VFS, kernel file syscall interface, writable filesystem, general permission
  model or disk-backed ELF loading. The service has a bounded directory cache;
  mount reads still skip from offset zero on each call, so I/O grows with the
  offset.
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
- Input is limited to PS/2 devices over i8042: a keyboard using scan-code set 1
  with no layout translation and a mouse using IRQ12 with three buttons and
  IntelliMouse wheel decoding when reported. Both run as persistent kernel
  services with bounded queues and single-owner checks. An empty keyboard queue
  blocks the Terminal task with a fixed wait descriptor; the keyboard IRQ
  queues the event and wakes only the exact owner, and resume context
  revalidates ownership, address space and the user range before copying and
  popping the event. Other ready tasks and the dedicated idle loop run while
  the Terminal waits. The neutral session polls keyboard and pointer input,
  draws a software cursor and requests Terminal explicitly; it is not a desktop
  shell. There is no USB/HID or xHCI, general device manager, pointer routing to
  applications, compositor, window manager, network driver/service, audio HDA
  driver/service or GPU driver. The networking and audio crates are host-tested
  policy/protocol cores only; the startup overlay and packaged startup WAV
  exist, but network connectivity and audible playback are not implemented or
  validated.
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
| [ISO-CONTENTS](documentation/development/ISO-CONTENTS.md) | Every file in the current production ISO, its purpose and provenance |
| [ISO-KERNEL-IMAGE-ANALYSIS](documentation/development/ISO-KERNEL-IMAGE-ANALYSIS.md) | Historical analysis of kernel-image separation; current production ISO packages one normal kernel and builds diagnostics temporarily |
| [ISO-REPRODUCIBILITY](documentation/development/ISO-REPRODUCIBILITY.md) | Observed ISO build variance and the fixed-date experiment |
| [EVIDENCE-LABELS](documentation/development/EVIDENCE-LABELS.md) | Implemented, host-tested, QEMU-tested, CI-verified, hardware-tested and release-ready |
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
| [languages/README.md](documentation/languages/README.md) | Language index, status definitions and dedicated pages for every current or planned language |
| [assets/badges/README.md](assets/badges/README.md) | Custom NOVA badge inventory, design system, data sources, refresh workflow and maintenance |
| [EVIDENCE-INDEX](documentation/reports/EVIDENCE-INDEX.md) | Genuine QEMU/OVMF framebuffer captures, conceptual diagrams, validation provenance and historical notes |
| [TERMINAL-DESIGN](documentation/terminal/TERMINAL-DESIGN.md) | Native Terminal design, owner-approved decisions, prerequisites, architecture and staged plan |
| [TERMINAL-IMPLEMENTATION](documentation/terminal/TERMINAL-IMPLEMENTATION.md) | Implemented Terminal architecture, ABI `0x0410`, ten commands, registry, font, build, QEMU tests and limits |
| [media/README](media/README.md) | Visual media layout, provenance and licence |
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
| FreeBSD | Shared tooling; FreeBSD VM tooling check in CI (not a native FreeBSD Rust build or QEMU boot) |

| Task | Linux, Unix and macOS | Windows |
| --- | --- | --- |
| Check the workspace | `sh scripts/unix/nova.sh check` | `.\scripts\windows\nova.ps1 check` |
| Run workspace tests | `sh scripts/unix/nova.sh test` | `.\scripts\windows\nova.ps1 test` |
| Build the ISO | `sh scripts/unix/nova.sh build` | `.\scripts\windows\nova.ps1 build` |
| Run the QEMU suite | `sh scripts/unix/nova.sh boot-test --all` | `.\scripts\windows\nova.ps1 boot-test --all` |

The build writes one production-format ISO with a single Limine entry named
`NOVA OS`, the normal kernel and the allowlisted runtime assets (startup WAV
and Spleen font files) to `build/testing/`. Limine `timeout: 0` boots it
without a menu wait. The testing collection keeps current and previous ISO,
manifest, checksum and validation records; `build/production/` is reserved for
an owner-approved public production release and currently has no ISO; the
known-good ISOs are preserved under `build/known good ISO/`. The QEMU suite
runs seven sequential tests: normal, storage_probe, exception, page_fault,
block, driver and DMA. Normal, driver and DMA use the production ISO; the
other tests build isolated temporary diagnostic images outside the repository
and clean them up. Detailed host, build, test and promotion rules are in
[CONTRIBUTING.md](CONTRIBUTING.md), [ISO-CONTENTS](documentation/development/ISO-CONTENTS.md)
and the [testing strategy](documentation/testing/TESTING-STRATEGY.md).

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
services/         Trusted ring-3 services (supervisor, storage)
applications/     Native end-user applications (Terminal)
tests/            Cross-component probes and integration test sources
assets/branding/  NOVA mark and brand notes; excluded from the ISO
assets/badges/    Custom NOVA badge SVGs (static and generated); excluded from the ISO
assets/fonts/     Spleen bitmap font assets; BDF and licence notice are allowlisted into the ISO, README is not
assets/audio/     Original NOVA startup WAV; allowlisted into the ISO
media/            Screenshots and diagrams (visual media only; see media/README.md)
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
artwork, including the temporary mark and the custom badge SVGs, are licensed under
CC BY 4.0. See [LICENSES.md](LICENSES.md),
[licenses/README.md](licenses/README.md), [LICENSE](LICENSE) and the
[brand asset notice](assets/branding/README.md).

[Back to top](#nova-os)
