# NOVA OS

<p align="center">
  <img src="assets/branding/nova-mark.svg" width="96" height="96" alt="NOVA OS mark">
</p>

NOVA OS is an experimental x86-64 operating system written in Rust. It boots
through UEFI and Limine, runs preemptive concurrent ring-3 processes, has
per-process capability handles and synchronous copy-through IPC, and reaches
storage, input, networking, audio and graphics through trusted ring-3 services.
On a normal boot the kernel verifies signed `.nexe` containers (embedded, or
disk-backed from the installed FAT32 volume when present), starts a
supervisor, startup overlay, writable FAT32 storage service, service manager
and neutral session, and runs first-run setup when the setup marker is absent.
Terminal is never launched automatically: Ctrl+Alt+T requests it, and the
neutral session can open the native Files, Settings, System Monitor, Package
Manager, Help and two-window test applications through the display service's
software compositor and window manager. QEMU/OVMF runtime checks cover
native installer write and verification followed by installed-disk boot,
keyboard-driven first-run setup and account/settings persistence, signed
embedded and disk-backed `.nexe` verification, writable runtime logging,
Settings and Accounts persistence, HDA audio initialization (startup chime off
by default), xHCI USB keyboard and mouse input with re-attach, the two-window
graphics test, and a VirtIO-net self-test covering DHCP, ARP, ICMP, DNS, UDP
and TCP. It is not yet a general-purpose OS.

UEFI + Limine · capability handles and IPC · writable FAT32 storage service · PS/2 input and USB HID enumeration · pre-1.0

The current mark is temporary; a logo designer will create the final mark.

![Neutral NOVA pre-desktop session with pointer cursor under QEMU/OVMF](media/screenshots/session/neutral-session.png)

*Genuine QEMU/OVMF framebuffer capture of the neutral pre-desktop session (ABI `0x0410`, 1024x768). It shows the NOVA mark, real uptime, keyboard and pointer status, shortcut help and the software cursor; Terminal is not running. There is no desktop shell. It is QEMU evidence, not physical-hardware validation.*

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
[![NOVA OS storage: writable ATA and FAT](assets/badges/static/storage-read-only.svg)](documentation/storage/STORAGE-ARCHITECTURE.md)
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
3. The kernel runs its self-tests, verifies embedded and disk-backed signed
   `.nexe` containers and starts the ring-3 supervisor. The supervisor starts the
   startup overlay and storage service; the service manager then starts the
   optional services (logging, device manager, settings, accounts, package,
   audio, network, update and recovery). The supervisor launches the installer
   when the target disk has no mounted volumes, runs first-run setup when the
   setup marker is absent, and otherwise shows the neutral pre-desktop
   session. Terminal is not launched automatically; Ctrl+Alt+T requests
   explicit launch, and Ctrl+Alt+Q closes Terminal and returns to the neutral
   session.

Limine is a separate bootloader. It is not part of the NOVA kernel. The
production ISO contains only that normal entry and kernel. The storage-probe,
storage-write, exception, page-fault and block tests build isolated temporary
single-entry diagnostic images outside the repository; the normal, driver and
DMA tests use the production ISO. See the [boot plan](documentation/boot/BOOT-PLAN.md).

[Back to top](#nova-os)

## Project overview

NOVA OS is an independent operating-system research and development project. It
may incorporate useful design ideas, concepts and features found in Windows,
Linux and Unix systems. It is not based on Windows, Linux or Unix, and it does
not claim compatibility with them.

The kernel owns its page tables, runs isolated ELF64 test processes in ring 3,
and preempts independent user processes from the local APIC timer. Storage is
reached through a trusted ring-3 storage service over bounded IPC: the runtime
stack is ATA PIO with a writable FAT32 system volume for runtime logs,
settings, accounts and the package database, while GPT, FAT12/FAT16/FAT32
validation and read-only mounts remain available for read-only media and
diagnostics. The ring-3 supervisor starts the startup overlay, storage service,
service manager, first-run setup when needed, the neutral session and, on
request, the installer, Terminal, the two-window test or the pre-desktop
applications; ordinary applications reach files and services only through
bounded IPC requests. System services cover runtime logging, accounts,
settings, device management, networking, HDA audio, display composition and
window management, package inventory, A/B update staging and boot-entry
switching, and recovery requests; native applications are Terminal, Files,
Settings, System Monitor, Package Manager and Help. PS/2 keyboard/mouse and
xHCI USB HID input are supported. Installed systems use two Limine entries and
two separate kernel files on the ESP (installed as copies of the current
kernel; updates cannot replace a kernel image yet), and the kernel reports
the booted slot from the Limine executable-file request. It is not usable yet
as a general-purpose OS: there is no kernel VFS or kernel file syscall
interface, no package install/remove/rollback transactions, no separate
recovery environment, no account login or session gating, no accessibility
service or TTS, no GPU acceleration and no desktop shell. Limine has no
boot-attempt counter, so a candidate kernel that fails before the update
service runs needs the boot menu or recovery to select the previous slot. The installer
supports only legacy-IDE ATA disks. Physical hardware is untested.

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
  and constrained DMA, an ATA PIO path with primary master and slave support, a
  PS/2 keyboard driver over i8042 IRQ1 with a bounded key queue, a PS/2 mouse
  driver on IRQ12, an xHCI USB HID driver for boot keyboards and mice, and a
  kernel logging sink at boot.
- Validates GPT, exposes one bounded partition view, and validates
  FAT12/FAT16/FAT32 metadata, allocation-table entries, bounded cluster chains,
  directory entries with short 8.3 names and validated long filenames, file
  contents and absolute paths. The trusted ring-3 storage service owns GPT/FAT
  parsing, mounts, path normalization and file/directory handles and serves
  versioned bounded IPC requests; ordinary applications never receive block
  handles. It provides stable 16-byte volume IDs with fail-closed duplicate-ID
  rejection, mount records and modes, bounded paths (128 bytes, 64-byte
  components, 16 components), 4 KiB streaming read/write chunks, compile-time
  table/cache budgets, opcode 22 enumeration of mounted volumes and unmounted
  tombstones, and flush/safe-unmount rules that refuse dirty forced unmounts
  instead of discarding data. Runtime per-user authorization uses the
  kernel-managed process principal delivered with each request: explicit
  system and per-user mount grants, role checks, handle ownership, revocation
  and administrator-only unmount/force-unmount/grant/partition/statistics
  operations are enforced, the fixed-credential shortcut is removed, and
  handles whose owner process instance is dead are reaped at request dispatch.
  On ordinary boot it mounts the writable FAT32 system volume and persists
  runtime logs, settings, accounts, the package database and the
  setup-complete marker there. The production supervisor queries the service's
  real volume state (including no device, volumes or unavailable) and never
  launches a test probe; the storage probe and writable storage tests are
  isolated diagnostic tests.
- ABI `0x0410` defines calls 0-51: the original process, console, surface,
  keyboard and information calls; per-process generation-tagged handles with
  explicit object types and rights; bounded synchronous copy-through IPC
  (Option A); additive identity calls 48 `SYS_IPC_RECEIVE_IDENTITY`, 49
  `SYS_IDENTITY_BIND` (bind or revoke), 50 `SYS_IDENTITY_INFO` and 51
  `SYS_IDENTITY_VERIFY` (System-only liveness check); read-only and writable
  block access; trusted-service start; PS/2
  and USB input polling records; graphics shared surfaces; power actions;
  in-memory verified `.nexe` spawn; kernel audio and network device access;
  device inventory; nonblocking child reaping; embedded asset reads; and
  hardware random bytes. Calls 0-16 and their fixed layouts remain unchanged.
  See [SYSCALL-ENTRY](documentation/syscalls/SYSCALL-ENTRY.md).
- The supervisor never launches Terminal automatically. Ctrl+Alt+T makes the
  neutral session exit with status `42`; the supervisor then launches the
  single Terminal. Ctrl+Alt+Q closes Terminal cleanly and the supervisor starts
  a fresh neutral session. Terminal failure also returns to the session and
  does not stop the supervisor or kernel. The ring-3 service manager starts
  the optional services in a fixed order, tracks their processes, reports
  failures and can stop the display service; the supervisor launches the
  installer when the target disk has no volumes, runs first-run setup when the
  setup marker is absent, restarts the neutral session after an application
  exits, and launches the two-window test or the Files, Settings, System
  Monitor, Package Manager and Help applications on request.
- PS/2 input: the i8042 keyboard service keeps IRQ1 active for ordered events,
  and the PS/2 mouse service uses IRQ12 plus IntelliMouse wheel reporting.
  `SYS_INPUT_POLL` (28) and `SYS_INPUT_STATUS` (29) extend ABI `0x0410` with
  versioned pointer/keyboard records and real input readiness. The neutral
  session draws a software cursor from real pointer events; QEMU injection
  verifies movement, left/right buttons and wheel. See
  [documentation/input/PS2-MOUSE.md](documentation/input/PS2-MOUSE.md). The
  display service is the ring-3 software compositor and window manager: it
  owns the framebuffer surface, composites isolated client window surfaces,
  tracks focus and routes keyboard and pointer input to the focused window. The
  `window` acceptance scenario exercises the two-window test, and the `usb`
  scenario exercises xHCI keyboard/mouse input, disconnect and re-attach. There
  is no desktop shell, taskbar, launcher, panel or workspace UI, and no
  screen-reader or accessibility service; repeated multi-display and hotplug
  stress is not verified.
- Runtime services: `runtime-log` writes JSON-line records to
  `/system/runtime-logs/<component>/runtime.log` with rotation and level
  control; `network` runs a VirtIO-net self-test covering DHCPv4, ARP, ICMPv4,
  a DNS lookup against the DHCP-provided server and UDP/TCP echo exchanges
  (IPv4 only at runtime; IPv6/NDP/SLAAC, mDNS and interface profiles are
  library-only); `audio` drives Intel HDA PCM16 48 kHz stereo output in QEMU
  with the startup chime off by default and opt-in; `update` stages bundle
  files with SHA-256 checks and boot-attempt metadata, switches the installed
  two-entry Limine default entry to the candidate slot before activation and
  restores the previous entry on rollback (kernel-image delivery is not
  implemented yet); `recovery` consumes a `/system/recovery/request` marker on
  a normal boot rather than a separate recovery environment; `package` serves
  package inventory and history and rejects install, remove, update and
  rollback with `STATUS_NOT_SUPPORTED`.
- The kernel verifies signed `.nexe` containers against the embedded
  development trust root (Ed25519 key, purpose, metadata and payload hash) and
  spawns startup, the six applications and the window test from verified
  payloads. The boot self-test reports accepted and rejected (tampered,
  missing, truncated, invalid-purpose) cases. For setup, installer and the six
  applications, the kernel first tries the signed file on the installed FAT32
  volume; an absent file uses the embedded signed copy, while a present but
  tampered or malformed file is rejected without fallback. Production/development
  key separation, revocation enforcement and `.ndrv`/`.nlib`/`.npkg` loaders
  are not implemented yet.
- The QEMU boot suite defines eight sequential tests: `normal`, `storage_probe`,
  `storage_write`, `exception`, `page_fault`, `block`, `driver` and `dma`. The production ISO
  has one auto-booting `NOVA OS` entry and the normal kernel only; diagnostic
  images are built temporarily outside the repository and removed. Runtime
  acceptance (`core/runtime_acceptance.py`) runs the `logging`, `ui`, `update`,
  `recovery`, `usb`, `window`, `audio`, `network`, `install`, `disk-nexe` and
  `boot-switch` scenarios against one candidate ISO. The six-job GitHub Actions workflow defines the required
  validation. The current testing ISO, checksum, manifest, validation record
  and acceptance evidence are the files under `build/testing/`; read those
  files for the latest source commit, SHA-256 and results. Earlier candidate
  passes remain historical records. Physical hardware has not been tested.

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

- The runtime writable filesystem is FAT32 on the ATA PIO system disk, reached
  only through the trusted ring-3 storage service's bounded IPC protocol
  (volumes, mounts, directories, stat, open, read, write, create, remove,
  flush, close). A normal boot with no disk reports the real no-device state
  and continues; the storage probe runs only in its isolated diagnostic test.
  There is no kernel VFS, kernel file syscall interface, general per-file
  permission model, filesystem repair or FAT copy comparison. NovaFS is a bounded format
  with a 128 KiB per-file slot limit; formatting, streaming writes and
  read-back verification run on the installed SystemA, SystemB, Recovery and
  Data partitions in the `install` scenario, and the isolated `storage_write`
  QEMU test covers writable FAT32/NovaFS streaming, flush failure,
  forced-unmount dirty refusal and reboot persistence, but there is no runtime
  NovaFS namespace service and no power-loss/crash-consistency suite.
  Runtime per-user authorization is enforced from the kernel-delivered
  principal; dead-owner handle reaping is request-driven, not an asynchronous
  exit callback, accounts has one active session controller, and user-facing
  apps run unauthenticated until a session binds them (no OS-wide application
  login gate). AHCI and NVMe drivers are not implemented; storage is ATA PIO
  only, and physical-disk power-loss behaviour is not validated.
- QEMU and OVMF only; physical hardware has not been validated. One processor,
  no SMP, no IOMMU confinement, no KPTI, no demand paging, no copy-on-write,
  no signals and no threads. Kernel mappings are present in every user address
  space. Per-task x87/SSE state is saved and restored with eager `FXSAVE`/
  `FXRSTOR`, and the QEMU concurrent test checks XMM0, x87 control word and
  MXCSR isolation. The approved uniprocessor reference scope and deferred
  advanced features are in the [architecture scope report](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md).
  The classification for that scope is **Kernel foundation complete for the
  approved uniprocessor reference scope, physical hardware validation
  outstanding** (see [the completion report](documentation/reports/KERNEL-COMPLETION-REPORT.md)).
- Input is limited to PS/2 keyboard/mouse over i8042 and USB HID boot keyboard/
  mouse over xHCI; there is no general input-device class driver, keyboard
  layout translation or input-method engine. The display foundation has one
  primary firmware framebuffer mode, no GPU acceleration, no runtime mode
  setting and no screen-reader service; the semantic accessibility tree is
  window-level only. There is no desktop shell, taskbar, launcher, panel or
  workspace UI.
- Networking at runtime is IPv4 only: VirtIO-net with DHCPv4, ARP, ICMPv4, DNS
  lookup and UDP/TCP echo self-tests against QEMU user-mode networking. IPv6,
  NDP, router advertisements/SLAAC, mDNS, static profiles and a general
  application socket API are not wired to the runtime service. Audio is Intel
  HDA PCM16 48 kHz stereo playback verified in QEMU; audible output, capture,
  persistent volume settings and per-application mixing are not validated.
- Signed `.nexe` containers use one embedded development trust root;
  production/development key separation, revocation enforcement, Secure
  Boot/TPM/IOMMU reporting and enforcement are not implemented. The installer
  writes and verifies the five partitions and the installed disk boots under
  OVMF, but it supports only legacy-IDE ATA (target primary master, source
  primary slave), has no AHCI/NVMe support and has no selectable installation
  profile. Package install, remove, update and rollback return
  `STATUS_NOT_SUPPORTED`; updates stage files and switch the boot entry but
  cannot deliver a new kernel image yet; recovery runs as a normal-boot
  service; there is no account login or session gating.
- The kernel logging core is wired to a COM1 sink at boot; existing boot
  diagnostics still call the serial helpers directly. No stable ABI or
  production release exists. The project is pre-1.0 and experimental.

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
| [STORAGE-ARCHITECTURE](documentation/storage/STORAGE-ARCHITECTURE.md) | Storage layers, trust boundaries and runtime volumes |
| [FAT-TABLE-AND-CHAINS](documentation/filesystems/FAT-TABLE-AND-CHAINS.md) | The read-only FAT table and cluster-chain milestone |
| [FAT-DIRECTORIES](documentation/filesystems/FAT-DIRECTORIES.md) | The read-only short-entry root and subdirectory milestone |
| [FAT-FILE-READING](documentation/filesystems/FAT-FILE-READING.md) | The read-only FAT12/FAT16/FAT32 file-content streaming milestone |
| [FAT-PATH-RESOLUTION](documentation/filesystems/FAT-PATH-RESOLUTION.md) | The read-only absolute FAT path resolution and file-opening milestone |
| [FAT-MOUNT](documentation/filesystems/FAT-MOUNT.md) | The read-only FAT mount boundary and bounded file handles |
| [FILESYSTEM-EXPANSION-PLAN](documentation/filesystems/FILESYSTEM-EXPANSION-PLAN.md) | Storage freedom, capability levels, candidate formats, Rust libraries, boot/installer architecture, write safety, hardware, encryption and phased plan |
| [ARCHITECTURE-EXPANSION-ASSESSMENT](documentation/development/ARCHITECTURE-EXPANSION-ASSESSMENT.md) | Verified repository state, architecture expansion summary, language/Python policy, kernel boundary, installer/boot/hardware/encryption requirements and owner questions |
| [DESKTOP-BACKGROUND-POLICY](documentation/desktop/DESKTOP-BACKGROUND-POLICY.md) | Top-bar-only persistent desktop policy, background tasks, idle services, restart and owner questions |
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
| [FS-1-ACCEPTANCE-REPORT](documentation/reports/FS-1-ACCEPTANCE-REPORT.md) | FS-1 identity, runtime authorization, validation, audit findings and acceptance verdict |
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
runs eight sequential tests: normal, storage_probe, storage_write, exception,
page_fault, block, driver and DMA. Normal, driver and DMA use the production ISO; the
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
services/         Trusted ring-3 services (supervisor, storage, service-manager, network, audio, display, ...)
applications/     Native applications (terminal, files, settings, system-monitor, package-manager, help)
startup/          Native startup overlay application
userland/         Shared ring-3 client libraries (UI helpers)
devtools/         Host-side format, signing and packaging tools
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
