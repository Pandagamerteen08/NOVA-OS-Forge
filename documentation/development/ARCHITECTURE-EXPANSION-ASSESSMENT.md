# NOVA OS Architecture Expansion Assessment

**Status:** Read-only assessment, expanded storage-freedom review and owner
interview. This document adds no runtime capability. Applied changes are
documentation only: the expanded filesystem/storage plan, the README
table-of-contents move and map update, index updates, decision-record additions
D-123 to D-146, the desktop background policy and corrections to existing
planning documents. Owner answers Q-014 to Q-036 are recorded; filesystem,
boot, driver, encryption and desktop implementation wait for phased design,
owner-approved scope and tests.
**Last updated:** 2026-12-28 (historical-status note added; assessment text is the 2026-12-21 record).

**Post-assessment status (2026-12-28):** FS-1 was committed on `main` as
`f1471a05896a6a9769a3613645355e78ae8d01c6` (2026-12-26) and its validation run
`52036619416` passed all six jobs. FS-1 adds bounded runtime FAT32 and NovaFS
read/write behind the authenticated storage service, kernel process
principals and additive calls 48-51. FS-2 (exFAT) has a bounded host-tested
library stage (boot validation and bounded root-directory reader/writer;
registry disabled, no runtime mount; [EXFAT-DESIGN.md](../filesystems/EXFAT-DESIGN.md));
the storage hardware order in D-144 (VirtIO block, AHCI, NVMe, USB mass
storage) is not implemented. This document remains the historical assessment and rationale
for Q-014 to Q-036; current capability evidence is in
[FILESYSTEM-EXPANSION-PLAN.md](../filesystems/FILESYSTEM-EXPANSION-PLAN.md),
[STORAGE-ARCHITECTURE.md](../storage/STORAGE-ARCHITECTURE.md) and
[PROJECT-STATUS.md](../../PROJECT-STATUS.md).

**Baseline:** remote `main` at
`d51b31d9048b677953151c7c81380d4352c66884`, inspected 2026-12-21. The
working-tree changes from this assessment were later committed as FS-1
(`f1471a0`); the runtime capability statements below describe the 2026-12-21
snapshot unless marked otherwise.

This document answers the architecture expansion request: verified repository
state, owner-approved storage-freedom principles, current filesystem and
storage limits, kernel versus user-space boundaries, installer and boot
architecture, storage hardware and encryption requirements, Files/Settings
requirements, language and Python policy, README organization, desktop
background policy, owner questions, implementation order and safe work that
can continue without answers. Full format, library, boot, installer, hardware,
encryption and validation detail is in
[FILESYSTEM-EXPANSION-PLAN.md](../filesystems/FILESYSTEM-EXPANSION-PLAN.md);
desktop detail is in
[DESKTOP-BACKGROUND-POLICY.md](../desktop/DESKTOP-BACKGROUND-POLICY.md).

## 1. Existing approved baseline

The review uses the existing approved decisions as the baseline and does not
restart the 128-question pre-desktop interview:

- D-094 to D-111 (2026-12-17) approved the pre-desktop architecture, native
  formats, storage/security policy, hardware scope and repository layout.
- D-112 to D-120 record ISO layout, badge behavior, FreeBSD tooling, artifact
  protection, runtime logs, ISO layout paths, report cleanup, language-page
  handling and the installed A/B Limine boot-entry design.
- F-01 in [PRE-DESKTOP-MILESTONE-PLAN.md](PRE-DESKTOP-MILESTONE-PLAN.md) was
  amended on 2026-12-21 by D-124 after the owner chose Q-014 option A. The
  official long-term list is FAT12/16/32, exFAT, NTFS, ext2/3/4 and NovaFS,
  with UDF for optical/large writable removable media after driver support;
  Btrfs/XFS are conditional; HFS+/APFS/ZFS/ReFS/F2FS/ISO 9660 are not official.
  Runtime support is unchanged.
- D-123 (2026-12-21) records owner-approved storage-freedom principles: users
  choose a filesystem independently per partition; every officially supported
  format must ultimately provide genuine read/write and formatting; user
  choice applies to system partitions where technically possible while the
  firmware-readable FAT ESP stays separate; NOVA never silently reformats;
  and data integrity outranks compatibility claims.
- P-04 already says applications exit when the last window closes unless a
  background role is declared, and background roles need explicit permission
  and autostart. The new desktop policy refines P-04 and Q-01.
- D-073 keeps C and C++ under evaluation with owner approval required. D-090
  keeps the existing custom NOVA language badge and GitHub Linguist
  integration as the only language-reporting system.

Existing gaps not covered by the new assessment remain as recorded in
`PROJECT-STATUS.md`: no kernel VFS or kernel file syscalls, no AHCI/NVMe, no
general driver model, no package transactions, no separate recovery
environment, no login/session gating, no accessibility service, no desktop
shell and no physical-hardware validation.

## 2. Filesystem and storage summary

Full detail, capability levels, candidate matrix, library research, boot and
installer architecture, write safety, hardware, encryption, UX, validation and
phases are in
[FILESYSTEM-EXPANSION-PLAN.md](../filesystems/FILESYSTEM-EXPANSION-PLAN.md).
The short current capability position is:

| Format | Today | Notes |
| --- | --- | --- |
| FAT12, FAT16 | Validated; mounted read-only | Host, QEMU block-test and storage-probe evidence. No write or format path. |
| FAT32 | Validated; mounted read-only and read/write; formattable by the installer for the ESP only | Bounded writer: ASCII names up to 64 bytes, depth 16, generated 8.3 aliases, no real-clock timestamps, permissions, fsck or power-loss suite. Runtime FAT32 system volume is writable. |
| NovaFS | Validated; mounted read/write; formattable by the installer on system, recovery and data partitions | Bounded model: first 16 MiB, 128 KiB files, 16 entries per directory, 8 path components. Bounded runtime namespace operations behind the storage service (FS-1, 2026-12-26); no general VFS, quotas, encryption or QEMU crash-consistency suite. |
| exFAT, NTFS, ext2/3/4, Btrfs, XFS, UDF, HFS+, APFS, ZFS, ReFS, F2FS, ISO 9660 | Signature detection hints only (exFAT, NTFS, ext2/3/4, XFS); never mounted, parsed or modified | exFAT uses the 8-byte OEM identifier `EXFAT` padded with spaces; FAT variants and NovaFS are enabled validated formats, not hints. Non-matching partitions are tried as NovaFS only when a valid NovaFS superblock is present and are otherwise skipped. |

Storage-service limits as verified on 2026-12-21 (historical snapshot; FS-1
changed the stack, grants, limits and handler behavior; current values are in
[STORAGE-ARCHITECTURE.md](../storage/STORAGE-ARCHITECTURE.md)): 5 volumes,
128-byte paths, 64-byte directory names, 4 entries per listing reply, 12 open
files, 8 open directories, 64 cached directory entries, 4 KiB protocol-v2
read/write chunks and an 8,192-byte IPC payload ceiling
(`MAX_IPC_PAYLOAD_BYTES`). The service is `no_std`, allocation-free and
statically sized. On 2026-12-21 it had an 8-page (32 KiB) stack; FS-1 uses a
20-page (80 KiB) stack, enforces per-user storage authorization and mount
grants, and exposes additive `MOUNT_GRANT` (opcode 26). There is still no
general VFS or encryption.

Approved official list (D-124, Q-014 option A): FAT12, FAT16, FAT32, exFAT,
NTFS, ext2, ext3, ext4 and NovaFS as long-term official targets with genuine
read/write and formatting; UDF as the official optical/large writable
removable target once a driver exists; Btrfs and XFS only as conditional
candidates after a validated full read/write and format implementation; HFS+,
APFS, ZFS, ReFS, F2FS and ISO 9660 not official formats. Read-only
compatibility may exist for some formats but never counts as final support for
an official format. No foreign writable format is implemented yet.

Storage object model: physical device, partition table, partition, filesystem,
volume, mount and namespace are separate. Users must be able to select a
filesystem independently for each partition; labels are mutable names and
stable volume IDs carry identity and grants. Every destructive operation needs
device, partition, current and target filesystem, capacity and data-loss
warning, explicit confirmation and a final cancel.

## 3. Language and toolchain review

### 3.1 Current GitHub language statistics

The GitHub Languages API was queried on 2026-12-21 for
`Pandagamerteen08/NOVA-OS-Forge`. It matches the repository badge snapshot
(`assets/badges/data.json`, refreshed by the existing badge workflow):

| Language | Bytes | GitHub API share | Role |
| --- | ---: | ---: | --- |
| Rust | 7,165,975 | 89.87% | Kernel, crates, services, applications, devtools, tests |
| Python | 762,690 | 9.57% | Host tooling in `core/` (build, boot tests, verification, badges, acceptance harness, tests) |
| Linker Script | 30,628 | 0.38% | Build descriptor (kernel, services, applications) |
| PowerShell | 9,518 | 0.12% | Windows host entry points and thin wrappers |
| Shell | 4,693 | 0.06% | POSIX host entry points and thin wrappers |
| **Total** | **7,973,504** | **100.00%** | |

GitHub's native display rounds to one decimal: Rust 89.9%, Python 9.6%,
Linker Script 0.4%, PowerShell 0.1% and Shell 0.1% (positive values below 0.1%
show `<0.1%`). The generated NOVA language panel shows the same one-decimal
values. Exact bytes stay in `assets/badges/data.json`. No percentage is
hardcoded into the badge system. The earlier 89.9% / 9.6% / 0.4% / 0.1% /
0.1% figures are confirmed current.

### 3.2 Inventory and classification verification

`.gitattributes` maps the five detected languages: `*.rs` to Rust, `*.py` to
Python, `*.ps1` and `*.psm1` to PowerShell, `*.sh` to Shell, and `*.ld` and
`*.lds` to Linker Script. Tracked files on 2026-12-21: 304 `.rs`, 24 `.py`,
10 `.ps1`, 13 `.sh` and 24 `.ld`; there are no `.psm1` or `.lds` files. Rust
inline and global assembly is inside Rust source. Vendored `tools/limine/limine.c`
is excluded and is not a NOVA language integration. No `.gitattributes` rule,
file name or classification was changed for this review.

The custom NOVA language panel and GitHub Linguist integration stay as the only
language-reporting system (D-090). Linker Script is counted by Linguist for
the build descriptor and is documented as a build descriptor, not an
application programming language. PowerShell and Shell remain host entry
points, not OS runtime components. Python remains host-only.

### 3.3 Language strategy restatement

The owner's preferred direction matches the existing plan and is recorded as
D-122:

1. Rust is the primary implementation language.
2. C only when a real interoperability or library requirement justifies it.
3. C++ only when a real interoperability, graphics, library or component
   requirement justifies it.
4. PowerShell and Shell for their host-side automation roles.
5. Linker Script as a necessary build descriptor.
6. Do not add other languages without a concrete requirement.

### 3.4 Python growth control and reduction opportunities

Current Python is 9.57% of counted bytes and lives mostly in the existing
build, test and badge tooling (`core/`). The owner wants as little additional
Python as reasonably possible without unnecessary rewrites. Policy:

- New functionality prefers Rust, existing Rust tooling and existing crates.
- PowerShell stays the Windows entry point and Shell the POSIX entry point;
  neither duplicates implementation logic.
- Retain existing Python where replacing it gives no meaningful benefit. Do not
  rewrite the working build, boot-test, badge or acceptance harness for a
  percentage change.
- Do not turn Python into an OS runtime dependency or add a Python runtime to
  the image, Terminal or user space.
- Do not change `.gitattributes`, rename files or alter classifications to
  improve percentages.

Practical reduction opportunities, in order:

| Opportunity | Action | Why it is worthwhile |
| --- | --- | --- |
| New filesystem tools | Write new image builders, malformed-image generators, format checkers and repair helpers as Rust `devtools/` tools or crates, not Python. Reuse them from `core/cli.py` subprocesses and the QEMU harness. | Avoids adding the largest foreseeable host-tool area to Python; Rust already owns `devtools/`. |
| New host-side features | Default new host functionality to Rust crates or `devtools/`; use Python only to orchestrate existing commands. | Stops Python growth before it starts. |
| Duplicated small utilities | Keep one implementation; PowerShell and Shell remain thin wrappers over `core/cli.py`; do not add a third implementation. | Avoids duplicate maintenance without rewriting proven tooling. |
| Existing Python-heavy areas (build, boot tests, runtime acceptance, badges) | Keep for now. Revisit only with a measured reason and owner approval; a Rust rewrite would be large and risky for no current functional gain. | Avoids churn and regression risk. |
| Python test suites | Keep as Python `unittest` tests for the Python tooling; add Rust tests for Rust code. | Tests follow the language of what they test. |

No Python code was moved or rewritten for this assessment; the language mix
changes only if approved implementation later adds Rust code.

### 3.5 C and C++ position

No new C or C++ component is proposed. Every filesystem candidate has a Rust
option for evaluation, and the project rules require a concrete justification,
ABI/runtime/allocation/licence/security/maintenance analysis and owner approval
before adoption (D-073, R-03). The filesystem plan documents the C reference
tools and the required justification for each if one is ever proposed. C and
C++ are not justified merely to obtain filesystem support: no C/C++ component
is proposed for FAT, exFAT, NTFS, ext, NovaFS, UDF, Btrfs or XFS. Reference C
tools (`fsck.fat`, exfatprogs, NTFS-3G, e2fsprogs, xfsprogs, btrfs-progs,
udftools) remain host-only verification oracles. C++ is not required for the
desktop background policy or filesystem work.

## 4. Kernel versus user-space responsibility map

The kernel should stay small because it holds the highest privilege. It keeps
hardware-facing mechanisms, memory protection, isolation, capability
enforcement, essential scheduling and IPC, and the minimum mechanisms needed to
expose safe storage and device access. Policy, filesystems, namespaces,
metadata, caches, recovery, device matching and user-visible behavior belong in
trusted ring-3 services. No security check or reliability mechanism is removed
to make the kernel smaller.

| Area | Current location | Recommended owner | Assessment |
| --- | --- | --- | --- |
| CPU entry, GDT/TSS/IDT, exceptions, interrupts, page tables, frame allocator, heap, scheduler, context switch, syscalls, capability handles, IPC, shared surfaces, process isolation, `.nexe` verification | Kernel (`kernel/src/`) | Kernel | Core privilege and isolation mechanisms. Keep. Do not move out to chase a smaller image. |
| HAL contracts (`crates/hal`: block, display, input, interrupt, audio, net and power traits) | Shared `no_std`, allocation-free crate implementing portable contracts used by kernel drivers and tests | Same | Keep hardware contracts and bounded value types out of kernel-only code. Filesystem work needs no new HAL trait; block access stays behind `BlockDevice`. |
| ACPI/PCI discovery, interrupt controller and timer mechanisms, power actions | Kernel mechanisms | Kernel mechanism plus ring-3 policy where useful | Keep the hardware primitives. ACPI namespace and policy belong to the device manager later. |
| ATA PIO transport and block read/write/flush | Kernel, exposed only through a block capability (writable only to trusted storage and installer) | Kernel for now | Boot-critical. Moving driver logic to a ring-3 storage driver needs I/O-port/IRQ/DMA capability grants, IOMMU rules and restart handling. Evaluate after AHCI/NVMe and the driver model; no benefit for filesystem support now. |
| Boot-time read-only GPT/FAT `.nexe` reader (`kernel/src/nexe.rs`, primary ATA master, read-only) | Kernel using `crates/storage` and `crates/filesystem` | Narrow trusted early ring-3 loader, then removal from kernel | Existing exception: the kernel loads signed disk-backed setup, installer and six apps before ring-3 services exist. Do not add new formats or write support to it. Keeping FAT32-only read-only is acceptable short term; moving it out is the clean architectural fix once embedded images and a recovery fallback are ready. The `block-test` FAT validation is diagnostic only. |
| Runtime GPT, partitions, FAT, NovaFS and all future filesystem parsing, mounts, namespaces, directories, file handles, caches, free-space maps, journal replay and recovery | Trusted ring-3 storage service with `crates/storage` and `crates/filesystem` | Same | Keep all runtime filesystem-specific code here. Never extend the kernel reader or add a kernel VFS. New formats add ring-3 code only. Add mount grants, per-volume modes, stable volume IDs and bounded format engines. |
| Block-device clients, files and storage APIs | Ring-3 clients over storage IPC | Same | Ordinary applications never get block handles. Add mount grants and permissions in the trusted services. |
| Shared user-space UI and client libraries (`crates/ui`, `userland/libs/ui/`) | Ring-3 libraries linked into apps and services | Same | No filesystem parsing, mount or format policy. Apps use storage IPC only. |
| Native applications (`applications/`: Terminal, Files, Settings, System Monitor, Package Manager, Help; plus `startup/` overlay and `services/setup`) | Signed ring-3 `.nexe` apps, least privilege | Same | No block handles or filesystem parsers. Volume info, mount, format, eject, check and encryption requests go through Files/Settings and trusted storage IPC with explicit confirmation and role checks (Q-015 to Q-017, Q-026 to Q-032). |
| PS/2 keyboard and mouse, xHCI USB HID drivers | Kernel input drivers plus ring-3 input services | Kernel for now | Boot-critical input and recovery paths. Later driver services need device-manager lifecycle, DMA/IRQ grants and restart tests. |
| Firmware framebuffer plumbing, display surfaces and shared surfaces | Kernel mechanism plus ring-3 display service | Kernel mechanism, ring-3 compositor/window manager | Keep the narrow kernel display mechanism; no desktop policy or UI toolkit in the kernel. |
| Intel HDA audio and VirtIO-net data paths | Kernel hardware access (`hardware.rs` and driver crates) through narrow syscalls, with ring-3 audio and network services | Ring-3 services; device logic can move into driver services after the driver model and IOMMU | Keep now for working audio/network evidence. Moving them early would add DMA capability and interrupt-delivery complexity and per-packet/per-buffer IPC cost. |
| Embedded `.nexe` service and application images | Kernel `.rodata` (normal kernel image 1,060 pages, 4.14 MiB including embedded ELF bytes) | Signed ring-3 files loaded from storage | Best future kernel-size reduction. Disk-backed signing/loading exists for setup, installer and six applications; remaining embedded services need an early trusted loader and recovery fallback. Separate design; not part of filesystem expansion. |
| Runtime logging core | Kernel bounded log buffer and COM1 sink; `runtime-log` ring-3 service writes files | Kernel minimal sink; ring-3 service for policy, rotation and files | Keep. Do not grow kernel logging into a file system. |
| Device inventory, package, update, recovery, installer, setup, accounts, settings, session, service manager, startup | Ring-3 trusted services | Ring-3 trusted services | Keep out of the kernel. Add idle/trigger policy and permissions as approved; never move policy into ring 0. |

Detailed movement analysis for the storage driver, audio/network/input drivers,
the early `.nexe` reader and embedded images is in
[FILESYSTEM-EXPANSION-PLAN.md](../filesystems/FILESYSTEM-EXPANSION-PLAN.md)
section 6. Summary: keep all runtime filesystem logic in ring 3; the existing
read-only GPT/FAT reader in `kernel/src/nexe.rs` is the one current exception,
limited to loading signed `.nexe` files before services start. Do not extend it
to exFAT, NTFS, ext4, NovaFS or writes; move it into a trusted early ring-3
loader later, together with extracting embedded images from `.rodata`, which is
the strongest measured kernel-size opportunity. Moving device drivers out of
the kernel is a later, separate driver-model project with real security,
memory and performance costs.

### 4.1 Storage service changes

The service must add versioned/generation-tagged handles, stable volume IDs,
per-volume mount records (filesystem type/version, mode, refusal reason,
encryption state, mount grant), per-user enforcement, bounded path/name growth,
paged directory replies, streaming large-file I/O, explicit rename/atomic
replacement, locking, safe unmount, hot-plug/removal errors, bounded caches and
measured memory budgets. Keep bounded IPC records; do not grow messages
arbitrarily. The recommended first step is one trusted service with reviewed
format crates and a measured static/arena budget; split format engines into
separate trusted services only if isolation, memory or recovery tests require
it. No kernel VFS, kernel file syscall or kernel FS parser is added.

### 4.2 Installer and boot-time dependencies

Current installer limits: fixed five mandatory partitions (FAT32 ESP and
NovaFS System A, System B, Recovery, Data), no per-partition filesystem
selector, no create/delete/resize beyond that layout, no optional app/shared/
temp partitions, no MBR/hybrid write path, no general format tool for existing
volumes, no encryption setup. The installer has a typed `ERASE DISK`
confirmation and gets a writable block capability for the selected target disk
(and read access to the secondary ATA disk); the capability is disk-wide, not
partition-scoped.

Required installer workflow: select device; inspect table and partitions;
identify existing OS/data; create partition; resize only where a validated
offline implementation exists; delete only with explicit confirmation; choose
filesystem independently per new/eligible partition; assign purpose; review the
whole layout; confirm exact destructive actions; execute; verify table,
filesystems, boot files and hashes. Never auto-delete, auto-shrink, auto-format
or format because a volume is unrecognized. See section 7 of the filesystem
plan for format options, guided/advanced layouts and partition purposes.

Boot-time dependency today: UEFI/Limine reads FAT32 ESP; the kernel loads
embedded signed `.nexe` files and reads signed disk-backed `.nexe` files from
the first FAT32 GPT partition through the ring-0 read-only
`kernel/src/nexe.rs` path (shared crates, primary ATA master only). For a
selectable main system filesystem, the recommended architecture is a small
FAT32 ESP/boot partition holding Limine, A/B kernels and a signed early ring-3
loader; the loader has read-only block access to the selected system partition
and the kernel still verifies each `.nexe` before execution. The loader must
refuse dirty/unsupported/malformed volumes and fall back to ESP recovery/menu,
never repair or replay a journal at boot. F-02 and D-096 are amended by D-136
(Q-026 option A) to adopt this architecture; runtime boot is unchanged until
implementation gates pass. All runtime FS parsing stays in ring 3.

### 4.3 Storage hardware requirements

Only legacy-IDE ATA PIO is validated today. Recommended order: H-0 ATA error/
flush tests; H-1 VirtIO block for fast QEMU test loops and AHCI SATA for real
internal drives; H-2 NVMe with namespace discovery, queues, reset and flush;
H-3 USB mass storage through the xHCI USB stack (BOT, optionally UAS) for real
removable-media validation; H-4 optical read path and media-change handling,
with optical packet writing only after a separate design. D-144 (Q-034) amends
D-103: USB mass storage moves ahead of desktop work after AHCI/NVMe (and after
VirtIO block for test loops); it is not implemented yet. The kernel keeps
hardware mechanisms (MMIO mapping, DMA ownership, IRQ
routing, reset, bounded block views); device policy belongs to the ring-3
device manager and filesystem/volume policy to the storage service. DMA drivers
need explicit ownership and IOMMU review before untrusted or third-party use.

### 4.4 Encryption and storage security

No disk encryption exists today; account Argon2id hashes/recovery keys are not
disk keys. F-04 already approves optional system/user-data encryption with a
recovery key shown once, local confirmation, no cloud escrow, recovery
environment unlock, explicit unencrypted warning and key-loss warning. The
approved extension (D-140/D-141, Q-030/Q-031) is optional per-partition
encryption chosen at install or format for system, user data, removable media,
backups and recovery data, using versioned NOVA headers, per-volume random data
keys, Argon2id-wrapped passphrase and recovery-key slots, AEAD sector/chunk
encryption, reviewed Rust crypto crates, CSPRNG nonces, zeroization, offline
unlock, recovery-environment unlock and verified key rotation. TPM is optional, never required; no online account or
authentication is required. A NOVA-specific header hides a foreign filesystem
from Windows/Linux; dual-boot volumes need a compatible standard scheme or an
explicit warning. Key changes are destructive operations with backup, crash
and wrong-key tests; never promise secure erase on flash/SSD.

### 4.5 Files and Settings requirements

Files shows mounted volumes with label, stable ID, filesystem type, mount mode,
capacity/available space (decimal SI/binary IEC), read-only/dirty/unsupported
reasons, health, encryption status, permissions and safe eject. Partitioning,
formatting, check/repair, mount-grant administration and encryption key changes
belong in a dedicated storage-management area of Settings or the installer,
not casual file-browser actions. D-142 (Q-032) defines standard-user and
administrator permissions. D-143 (Q-033) sets removable-media mount and removal
behavior. D-145 (Q-035) requires unsupported or unrecognized partitions to be
shown with a clear refusal reason and never auto-mounted or auto-formatted, and
D-146 (Q-036) limits Files to basic metadata plus read-only advanced details,
with edits only through trusted managed flows. Unexpected removal must fail
affected I/O, invalidate handles, preserve other volumes and never trigger
automatic writes on reinsertion.

## 5. README table-of-contents correction

The owner asked for this top order in `README.md`: the NOVA OS heading and
first branding image, introductory text, the first project screenshot, its
caption and explanatory text, the Table of contents, the Badge collection, then
the remaining sections.

**Applied in this change:** the complete `## Table of contents` block was moved
from below `## Badge collection` to directly after the neutral-session
screenshot caption and directly before `## Badge collection`. All existing TOC
entries and anchor links were preserved, including `Badge collection`, both
`Back to top` links and the heading order of the remaining sections. No README
section was redesigned. The documentation map gained the three new documents
listed in this assessment. Internal link and anchor validation is run with
`python core/cli.py links`; Markdown lint and repository verification run
separately.

## 6. Desktop background-process architecture

The full architecture is in
[DESKTOP-BACKGROUND-POLICY.md](../desktop/DESKTOP-BACKGROUND-POLICY.md).
Summary:

- One persistent desktop-facing UI component: the top bar or dock, a ring-3
  client of the compositor. Launcher, menus, popovers, notification list,
  quick settings and any workspace overview are transient on-demand views that
  exit when dismissed.
- Essential OS services continue: supervisor, service manager, storage,
  security/accounts, settings, device manager, input, display/compositor/window
  manager and session manager. They are not desktop UI applications and never
  idle-stop.
- Applications launch on request and exit when their last window closes unless
  the user granted a declared background role. The trusted update/package
  service owns system downloads; closing a window does not cancel an approved
  system download.
- No automatic user startup apps, no resident utilities, no indexing,
  telemetry, advertising, tracking or profiling services. Per D-132, optional
  services use declared triggers and demand-start or idle-stop after a
  configured idle period where safe.
- The top bar never owns application logic or hidden privileges. Per D-134, a
  top bar crash is contained by the session manager and restarted with bounded
  backoff while windows survive.
- Per D-135, background activity is visible in the top bar and System Monitor,
  with permissions, resource use, start reason and a Stop control.
- Current pre-desktop audit: no desktop-facing background app exists. The
  service manager currently starts nine boot services: logging, device-manager,
  settings, accounts, package, audio, network, update and recovery; display is
  on demand. Audio, network, package, update, recovery and runtime logging are
  candidates for demand-start or idle policy under D-132; that change requires
  measured boot and service tests and is not made here.

The desktop shell, top bar and dock are still not implemented and stay out of
the pre-desktop milestone. This section is design policy only.

## 7. Owner decision questions

These are new questions that existing accepted decisions do not settle. They
do not reopen answered interview topics. Ask and record answers one at a time;
All new questions Q-014 to Q-036 are resolved by D-124 to D-146. The desktop
detail set Q-018 to Q-025 is complete. The owner asked that remaining questions
be presented in batches; Q-033 to Q-036 were asked together and all answers
are recorded. No framework question from this assessment remains open; runtime
work still depends on phase design, owner-approved scope and tests.

### 7.1 Filesystem, installer, hardware and security questions

#### Q-014 (resolved 2026-12-21): Which official filesystem list should amend F-01?

**Resolution:** Owner chose option A. Recorded as D-124; F-01 is amended and the
runtime remains unchanged.

**Decision:** D-123 already requires per-partition user choice, genuine
read/write and formatting for every officially supported format, and no forced
reformatting. This question chooses the official list that F-01 should commit
to, staged behind capability gates.

**Options:**

- A. Official long-term targets: FAT12, FAT16, FAT32, exFAT, NTFS, ext2, ext3,
  ext4 and NovaFS; UDF official for optical/large rewritable removable media
  once the relevant driver exists. Btrfs and XFS are conditional candidates
  that may become official only after a validated full read/write and format
  implementation; HFS+, APFS, ZFS, ReFS, F2FS and ISO 9660 are not official
  (optional read compatibility only, never called full support).
- B. Smaller core list only: FAT32, exFAT, NTFS, ext4 and NovaFS official;
  FAT12/16, ext2/3 and UDF remain read-only compatibility or unimplemented.
- C. Adopt list A and also commit now to Btrfs and XFS as official targets
  requiring full read/write and formatting.
- D. Keep the current F-01 detect-only wording.

**Recommendation:** A. It covers the formats users actually meet on Windows,
Linux, removable media and firmware, keeps NovaFS as a choice rather than a
requirement, and does not promise read/write for Btrfs/XFS before a safe
implementation exists. B leaves common FAT12/16 and ext2/3 volumes without a
supported path. C commits to immature read/write stacks and risks data. D
contradicts D-123.

**Consequences:** F-01 is amended only after this answer, then the official
list and full-acceptance rule become binding. Every official format must reach
validated, mounted read/write, formattable, interruption-recovery and
production-ready levels; read-only stages are intermediate or fallback only.
The work starts with FS-1 readiness and exFAT. No format is advertised early.

**Question:** Do you approve option A as the amended F-01 direction?

#### Q-015 (resolved 2026-12-21): What is the writable-mount safety policy for foreign volumes?

**Resolution:** Owner chose option A. Recorded as D-125; detection/validation
is read-only, clean removable media may show a read-only offer, writable mounts
require explicit user action, unsafe volumes refuse writes, and no automatic
replay/repair occurs.

**Decision:** When a detected foreign volume may be mounted read/write and how
unsafe volumes are handled.

**Options:**

- A. Strict default (recommended): detection and validation are read-only;
  foreign volumes auto-mount read-only or appear as a read-only offer; writing
  needs an explicit user mount action; dirty, hibernated, Fast Startup,
  pending-log and unsupported-feature volumes refuse writes; no automatic
  journal replay, dirty-flag clearing or repair.
- B. Auto-mount clean removable volumes read/write; refuse only dirty ones.
- C. Always require an explicit read/write mount choice on every removable
  volume, even clean ones, and never auto-mount foreign volumes.

**Recommendation:** A. It matches F-07 (removable media mount on user action
or read-only auto-mount offer; never auto-execute) and protects internal
Windows and Linux installations. B is convenient but too risky. C is safest
but adds friction.

**Consequences:** The service needs an explicit mount-mode request, grant and
visible state; existing automatic FAT32 writable mounting on the system disk
stays for NOVA's own ESP/system volume, but foreign formats follow this policy.
Tests must prove no bytes change on refusal.

**Question:** Which mount and refusal policy should apply to foreign volumes?

#### Q-016 (resolved 2026-12-21): Where and under which confirmation rules may NOVA format a partition?

**Resolution:** Owner chose option A. Recorded as D-126: every official format
once gated; installer and elevated Settings storage management; never a
running system partition; required warning, confirmation and final cancel.

**Decision:** Which partitions may be formatted and from which environment,
once each format's writable and formattable gates pass. D-123 already requires
no silent formatting, a warning about data loss, explicit confirmation and a
final cancel.

**Options:**

- A. Every official format becomes formattable after its gates pass. The
  installer may create/format its selected partitions; Settings storage
  management may format an existing eligible data or removable partition with
  administrator elevation; the running OS never formats a system partition.
  Every format shows device, partition, current/target filesystem, capacity and
  data-loss warning, requires explicit confirmation and a final cancel.
- B. Formatting is allowed only on removable or external media; internal data
  partitions can only be formatted from the installer.
- C. Formatting is available only from the installer; the running OS has no
  format action.

**Recommendation:** A. It gives users control of their partitions without
hiding the risk, while protecting running system partitions. B is safer but
limits internal drive re-use; C forces reinstall media for simple data-partition
changes.

**Consequences:** A general format engine and confirmed UI flow are required
for every official format; independent check tools validate every formatted
image; refusal and failure tests prove no unrelated partition changes.

**Question:** Do you approve option A for formatting eligibility, role checks
and confirmation?

#### Q-017 (resolved 2026-12-21): How does NOVA map ownership and permissions on foreign volumes?

**Resolution:** Owner chose option A. Recorded as D-127: explicit volume-level
mount grant, foreign identities/ACLs not treated as NOVA identities, supported
metadata preserved where practical, unsupported features reported.

**Decision:** How per-user access works when FAT/exFAT have no ownership,
NTFS uses Windows ACLs and ext4 uses POSIX uid/gid, and how foreign ACLs are
preserved without pretending NOVA identities are the same.

**Options:**

- A. Volume-level mount grant (recommended): the user who mounts or is granted
a volume gets access according to the mount mode; other users get no access
unless granted. Foreign uid/gid, SIDs and ACLs are not treated as NOVA
identities; supported metadata is preserved where practical, and unsupported
security features are reported. Administrator grants and removable handoff are
explicit.
- B. Map foreign uid/gid and Windows ACLs into NOVA identities and enforce them
through a full identity/ACL engine.
- C. Treat every foreign volume as single-user scratch with no grants or ACL
preservation.

**Recommendation:** A. It is honest and enforceable with NOVA's capability
model; B needs a full identity and ACL engine and is too large for the early
phases; C loses multi-user safety and metadata fidelity.

**Consequences:** Storage protocol and security service need mount grants and
identity checks before foreign writable support. Detailed metadata preservation
and unsupported-feature behavior is D-139 (Q-029).

**Question:** Which ownership and permission model should apply to foreign
volumes?

### 7.2 Desktop background-policy questions

Q-018 to Q-025 are resolved by D-128 to D-135. All desktop detail questions
are now resolved.

#### Q-018 (resolved 2026-12-21): Does the top bar own the system tray and notification presentation?

**Resolution:** Owner chose option A. Recorded as D-128: the top bar presents
tray indicators and notification banners for the trusted notification service;
no separate persistent overlay exists; menus and the notification list are
transient.

**Decision:** Which component presents tray indicators and notification
banners.

**Options:** A. Top bar presents banners and tray/status indicators on behalf
of the notification service, which owns policy, permissions, Do Not Disturb,
history and delivery (recommended). B. A separate notification overlay
process draws banners and tray indicators. C. Applications draw their own
persistent tray icons.

**Recommendation:** A. It keeps exactly one persistent desktop-facing UI
component, while the trusted notification service keeps policy and permission
logic out of UI code. B adds a second resident UI process. C lets untrusted
apps draw persistent chrome and track clicks.

**Consequences:** Notification banners and the list/popover are transient views
hosted by the bar; the service owns DND and history (including whether any
history exists). The top bar needs notification-service IPC.

**Question:** Should the top bar present tray indicators and notification
banners on behalf of the notification service?

#### Q-019 (resolved 2026-12-21): Do background downloads continue after an application closes?

**Resolution:** Owner chose option A. Recorded as D-129: approved trusted
services may continue; ordinary apps stop at close unless granted a declared
background-download role; progress and Cancel stay visible.

**Decision:** Which downloads keep running when the window that started them
closes.

**Options:** A. Trusted update and package services own system downloads and
continue approved downloads independent of any window; ordinary apps stop on
close unless the user gave them a declared background-download role
(recommended). B. Every download stops when its app window closes. C. Any app
may keep downloading after close without a separate role.

**Recommendation:** A. It matches Q-01's visible approved update download and
the desktop policy's no-hidden-background rule. B is safe but cancels updates
when Settings closes. C creates invisible background activity.

**Consequences:** Progress and Cancel appear in the bar and notifications;
network, power and privacy settings apply to service downloads; ordinary apps
need a declared, revocable role for background downloads.

**Question:** Should trusted system downloads continue after their window
closes, while ordinary apps stop unless authorized?

#### Q-020 (resolved 2026-12-21): How should declared background roles be granted and limited?

**Resolution:** Owner chose option A. Recorded as D-130: one declared role per
permission, denied by default, explicit per-app grant, visible Stop control,
auto-stop when the declared work ends, and revocation if an update adds a role.

**Settled baseline:** P-04 already allows an application to have a declared
background role only with explicit permission and autostart, and the desktop
policy (D-121) denies hidden background work. This question asks only for the
unsettled grant and limit details.

**Decision:** The scope of a background-role grant, when it is requested, and
what limits and re-consent apply.

**Options:** A. One role is declared in the signed package manifest and denied
by default; the user grants it explicitly per application in Settings or on
first use; the grant covers only the declared tasks, shows a visible indicator
with Stop, auto-stops when the declared work ends and is revoked if an update
adds a new role (recommended). B. The user grants all declared roles for an
application at install with one consent. C. The grant lasts only for the
current session and expires at logout.

**Recommendation:** A. It keeps consent specific and prevents a package update
from silently widening background behavior. B is less precise. C is safe but
re-prompts on every login for long-running legitimate work.

**Consequences:** `.npkg` manifests declare each role and its triggers; the
package service must reject role changes without re-consent; session/service
manager enforce limits, visible state and Stop; Settings needs a per-role
permission page; tests cover denial, grant, revoke, role-change and stop.

**Question:** Should each declared background role be granted explicitly per
application, limited to the declared tasks with a visible Stop control, and
require fresh consent when an update adds a role?

#### Q-021 (resolved 2026-12-21): What are the startup-list defaults, request flow and Safe-mode rules?

**Resolution:** Owner chose option A. Recorded as D-131: empty by default; apps
may only open a Settings request; user sees permissions, resource impact and
start reason; Safe mode ignores the list.

**Settled baseline:** H-04 and P-04 already require a user-managed autostart
list in Settings, with no silent autostart. This question asks only for the
unsettled default and request details.

**Decision:** Whether the startup list starts empty, how an application may
request an entry, and what Safe mode does.

**Options:** A. The list is empty by default; an application can only open a
Settings prompt to request an entry, never add itself; the user enables or
disables each entry after seeing its permissions, resource impact and start
reason; Safe mode ignores the list (recommended). B. Fresh installs include a
small set of first-party apps enabled in the list. C. Package installation may
pre-select startup entries in the install confirmation.

**Recommendation:** A. It preserves user control and keeps fresh sessions
lean. B contradicts the no-unnecessary-startup rule. C is still user-visible
but encourages opt-in creep in installers.

**Consequences:** Session manager and Settings need per-user entries,
enable/disable controls and explanatory metadata; fresh installs have no user
startup entries; Safe mode skips all of them; tests cover request, denial,
Safe mode and disabled entries.

**Question:** Should the user startup list be empty by default,
Settings-controlled only, and ignored in Safe mode?

#### Q-022 (resolved 2026-12-21): How should optional idle services shut down?

**Resolution:** Owner chose option A. Recorded as D-132: classify services by
trigger and idle condition; essential services never stop; optional services
demand-start and stop after a configurable idle period when unneeded, with
tested restart.

**Decision:** Which optional services demand-start or stop after idle, and
what the idle rule is.

**Options:** A. Classify services by trigger and idle condition: essential
services never stop; optional services start on demand and stop after a
configurable idle period (for example 5-10 minutes) when no clients, handles,
jobs or device state need them, with tested re-start (recommended). B. Keep
the current boot list and add no idle shutdown. C. Stop every nonessential
service immediately when its last client closes.

**Recommendation:** A. It directly applies the owner policy, but only after
per-service tests. B does not advance the policy. C risks churn and slow
responses. Candidate services today: audio, network, package, update, recovery
and runtime logging; recovery is a clear demand-only candidate (marker or
request).

**Consequences:** Boot order and QEMU boot markers may change; each service
needs trigger, idle, stop and restart tests; Settings may expose the delay or
show current state. Essential services never stop.

**Question:** Should optional services be demand-started and stopped after a
configurable idle period, starting with the candidates in the audit?

#### Q-023 (resolved 2026-12-21): What are the close, logout and shutdown mechanics for unsaved work?

**Resolution:** Owner chose option A. Recorded as D-133: apps report dirty
state and respond to close; OS fallback Save / Discard / Cancel prompt; bounded
wait (for example 5 seconds) then confirmed force-close with warning; Cancel
aborts; auto-save close needs confirmed save completion.

**Settled baseline:** P-04 already accepts that close requests allow an
unsaved-work prompt. This question asks for the unsettled timeout, ownership
and force-close details.

**Decision:** How close, logout and shutdown handle modified documents when an
application does not finish saving promptly.

**Options:** A. Applications report dirty state and respond to close requests;
the OS shows Save / Discard / Cancel when the application does not draw the
prompt or when logout/shutdown needs one; after a fixed bounded wait (for
example 5 seconds) the OS marks the application unresponsive and offers
confirmed force close with a warning about lost work; Cancel aborts the close
or logout (recommended). B. The application always owns the prompt and the OS
waits indefinitely. C. The OS always draws a common prompt, including for
single-window close.

**Recommendation:** A. It protects work without letting one hung application
block logout or shutdown forever; it also works for apps without a custom
prompt. B can hang shutdown. C is consistent but takes prompt control away
from apps that may offer richer save options.

**Consequences:** The window protocol needs a dirty-state flag and close-request
handshake; the session manager needs bounded wait, logout/shutdown sequencing
and force-close warning; tests cover Save, Discard, Cancel, timeout, hung app,
crash and logout cancellation.

**Question:** Should logout and shutdown use bounded Save / Discard / Cancel
handling with a fixed wait and confirmed force close for unresponsive apps?

#### Q-024 (resolved 2026-12-21): Can the dock or top bar restart independently if it crashes?

**Resolution:** Owner chose option A. Recorded as D-134: session manager
restarts the bar with bounded backoff (about three attempts); windows, apps and
compositor survive; repeated failure shows a visible recovery state and never
loops.

**Decision:** Restart policy for the single persistent desktop UI process.

**Options:** A. Yes: the session manager restarts the bar with bounded backoff
(for example up to three attempts within a short window); windows, apps and
the compositor survive; repeated failure shows a visible recovery state and
never loops (recommended). B. No automatic restart; the user restarts it or
logs out. C. Restart the whole compositor or session when the bar crashes.

**Recommendation:** A. It isolates the failure and keeps the desktop usable. B
leaves the user without chrome after a transient crash. C loses application
windows and state unnecessarily.

**Consequences:** Session manager needs bar process supervision, restart
counters, visible failure reporting and tests for crash, hang and repeated
failure. The compositor keeps windows per D-106.

**Question:** Should the top bar or dock auto-restart with bounded backoff
while windows survive?

#### Q-025 (resolved 2026-12-21): How are resource use and background processes shown?

**Resolution:** Owner chose option A. Recorded as D-135: a small bar indicator
while a declared background task or user-approved long job runs; clicking opens
System Monitor with full details and Stop; shared metric services feed both.

**Decision:** The user-visible indicator and detail view for background
activity and resource use.

**Options:** A. The top bar shows a small activity indicator when a declared
background task or user-approved long job runs; clicking opens System Monitor,
which lists processes and services with CPU, memory, I/O, permissions, start
reason, idle state and Stop (recommended). B. No bar indicator; System Monitor
only. C. Always-visible detailed meters in the bar.

**Recommendation:** A. It makes background work visible without turning the
bar into a permanent monitoring dashboard. B is easy to miss. C wastes space
and encourages polling.

**Consequences:** Shared metric services feed the bar and System Monitor (no
duplicate hardware polling); per-service quotas and accounting from H-03 must
be real; tests cover visible indicators for each background role and Stop.

**Question:** Should the bar show an activity indicator that opens System
Monitor for full background and resource details?

### 7.3 Additional storage questions

#### Q-026 (resolved 2026-12-21): Should the main system filesystem be user-selectable, with a separate boot chain?

**Resolution:** Owner chose option A. Recorded as D-136; F-02 and D-096 are
amended. The separate FAT32 ESP/boot chain keeps Limine, A/B kernels, boot
configuration, the signed read-only early ring-3 loader and recovery fallback.
System slots use a validated official filesystem (initially NovaFS and FAT32),
and the kernel still verifies every `.nexe`.

**Decision:** Whether main NOVA system slots may use a user-selected official
filesystem, and which boot architecture provides that choice.

**Options:**

- A. Yes. Keep a small FAT32 ESP/boot partition with Limine, A/B kernels, boot
  configuration, a signed early ring-3 loader and recovery fallback. The system
  slots use a user-selected official filesystem that passes early read-only
  boot, dirty-refusal and recovery tests. Initially NovaFS and FAT32; add other
  formats only after their gates pass. The early loader holds only read-only
  block access and the kernel still verifies every `.nexe`.
- B. Keep system slots NovaFS or FAT32 only; user-selected foreign formats
  apply to data, application and removable partitions only.
- C. Keep the current fixed FAT32 ESP plus NovaFS system layout and do not
  make system filesystem selectable.

**Recommendation:** A. It meets D-123's system-partition choice where
technically possible, keeps filesystem parsers in ring 3 and preserves a
recoverable FAT boot path. B is simpler but leaves system choice incomplete.
C does not meet the owner requirement. Allowing arbitrary formats at boot
without tests would be unsafe, so A remains staged.

**Consequences:** F-02 and D-096 need amendment after approval; the installer,
update/recovery and early boot need a new trusted loader; read-only parsers for
allowed system formats need fuzzing and recovery tests. F-01 is already amended
by D-124; this question is about the system partition and boot chain.

**Question:** Do you approve option A for a selectable system filesystem with
a separate FAT32 ESP/boot chain and signed read-only early loader?

#### Q-027 (resolved 2026-12-21): What should the default and advanced partition layouts be?

**Resolution:** Owner chose option A. Recorded as D-137: guided default keeps
ESP, System A, System B, Recovery and user Data; advanced layout allows those
required roles plus optional application, shared-data, temporary and extra
data partitions with independent filesystem choice; recovery and A/B slots stay
required; optional roles are never forced.

**Decision:** Which partitions the guided default requires and which optional
roles the advanced layout offers.

**Options:**

- A. Guided default keeps ESP, System A, System B, Recovery and user Data (the
  current five-role layout). Advanced custom layout allows those mandatory roles
  plus optional application, shared-data, temporary and extra data partitions,
  with independent filesystem choice for each new partition. Recovery and A/B
  slots stay required for rollback; users are not forced to add optional roles.
- B. Keep the five fixed mandatory roles and allow no additional partition
  roles.
- C. Require only an ESP and one system partition; make recovery, A/B slots and
  data partitions optional.

**Recommendation:** A. It preserves update rollback and recovery while giving
advanced users real layout control. B is simpler but limits choice. C weakens
rollback/recovery guarantees and needs a different update design.

**Consequences:** The installer layout planner and validation need per-role
optionality and filesystem compatibility; guided presets must still produce a
safe default. Layout changes apply only through the installer.

**Question:** Do you approve option A for the guided default and advanced
partition roles?

#### Q-028 (resolved 2026-12-21): Which partition tables and resize operations should NOVA support?

**Resolution:** Owner chose option A. Recorded as D-138: GPT for NOVA-managed
installs; read-only inspection of existing GPT/MBR; MBR creation only after
separate approval; no resizing until per-format offline safety tests pass;
never auto-shrink Windows or Linux partitions.

**Decision:** Partition-table creation support and whether resizing is offered.

**Options:**

- A. GPT for NOVA-managed installs; read-only inspection of existing MBR/GPT
  layouts where validated; MBR creation only after separate validation and
  approval. No partition resize until an offline, filesystem-specific
  implementation passes backup, preflight, power-loss and independent-check
  tests. Never automatically shrink Windows or Linux partitions.
- B. Add MBR creation in the first installer phase for legacy compatibility.
- C. Support shrink/grow early for FAT/exFAT/NTFS/ext4.

**Recommendation:** A. GPT is implemented and safest; early resizing risks
data without proven per-filesystem logic. B adds legacy complexity before a
concrete need. C cannot be made safe across filesystems without substantial
new work.

**Consequences:** The installer shows existing layouts safely and rejects
unsupported table changes; resize remains an explicit later feature with
backup and per-format tests if ever approved.

**Question:** Do you approve option A for GPT-first support, read-only MBR
inspection and deferred resizing?

#### Q-029 (resolved 2026-12-21): How should metadata be preserved across formats and unsupported features handled?

**Resolution:** Owner chose option A. Recorded as D-139: preserve supported
metadata in-volume and same-format copy; warn before cross-format loss; never
silently drop metadata; refuse unsafe or unsupported writes; preserve foreign
ACL/SID/uid metadata where allowed without treating it as NOVA identity policy.

**Decision:** Metadata fidelity for timestamps, ownership, permissions, ACLs,
xattrs, alternate data streams, links, sparse files, compression/encryption
metadata, case and Unicode, plus behavior when a feature is unsupported.

**Options:**

- A. Preserve supported metadata within a volume and during same-format copy.
  For cross-format copy, show which metadata cannot be preserved or will be
  converted before proceeding; never silently drop it. Unsupported features
  block write and mount read-only or refuse with a clear explanation where
  safe. Preserve foreign ACL/SID/uid metadata where the format allows without
  treating it as NOVA identity policy.
- B. Flatten everything to lowest-common-denominator names, timestamps and
  permissions so copies always succeed.
- C. Build full automatic cross-format ACL, stream, link and xattr translation.

**Recommendation:** A. It is honest and protects user data; B loses metadata
silently, and C is a large identity/ACL project that is unsafe to promise
early.

**Consequences:** The storage API exposes metadata and unsupported-feature
flags; Files shows conversion/loss warnings before cross-format copy; tests
cover round-trip metadata and refusal without writes.

**Question:** Do you approve option A for metadata preservation, explicit
cross-format warnings and unsupported-feature refusal?

#### Q-030 (resolved 2026-12-21): Which volumes should support optional encryption?

**Resolution:** Owner chose option A. Recorded as D-140: optional per-partition
encryption at install or format for system, user-data, removable, backup and
recovery volumes; local recovery keys and offline use only; shared volumes use
a reviewed compatible standard or NOVA-layer encryption with an explicit
warning that the other OS cannot read the volume.

**Decision:** Encryption scope and compatibility for foreign filesystems.

**Options:**

- A. Optional per-partition encryption chosen at install or format for system,
  user-data, removable media, backups and recovery data. Local recovery keys
  and offline use only. For volumes shared with Windows/Linux, use a compatible
  standard encryption only where a reviewed implementation exists; otherwise
  offer NOVA-layer encryption only with an explicit warning that the other OS
  cannot read it.
- B. Encrypt all partitions by default; allow explicit unencrypted install.
- C. No optional volume encryption beyond the existing F-04 system/user-data
  direction.
- D. Use a NOVA-only encryption layer for every supported format with no
  cross-OS compatibility option.

**Recommendation:** A. It extends F-04 to removable/backup/recovery data and
keeps user choice and interoperability honest. B can lock users out and break
shared volumes; C misses removable and backup protection; D breaks dual-boot
filesystems.

**Consequences:** Encryption metadata, key slots, boot unlock, recovery
environment and Files/Settings status are needed; tests use disposable disks
only. No key or format implementation starts before approval.

**Question:** Do you approve option A for optional per-partition encryption
scope and foreign-filesystem compatibility?

#### Q-031 (resolved 2026-12-21): How should encryption keys be created, unlocked and rotated?

**Resolution:** Owner chose option A. Recorded as D-141: one random data key per
volume; wrapped key slots for passphrases and recovery keys; boot unlock for
system volumes and mount unlock for data/removable volumes; passphrase rewrap;
verified data-key rotation; offline user-saved recovery keys; no TPM required;
confirmation, backup and crash tests for rotation.

**Decision:** Key hierarchy, recovery-key workflow and rotation rules.
(F-04 already settles the recovery key shown once, local confirmation, no cloud
escrow and recovery-environment unlock.)

**Options:**

- A. One random data key per encrypted volume; wrapped key slots for user
  passphrases and recovery keys; system volumes unlock during boot with
  passphrase or recovery key, data/removable volumes unlock at mount. Changing
  a passphrase rewraps the data key; changing the data key requires verified
  re-encryption. Recovery keys can be saved by the user to a chosen offline
  location; no TPM is required, and rotation has confirmation and backup.
- B. One global key for all volumes, unlocked once per boot.
- C. No data-key rotation; only passphrase changes.

**Recommendation:** A. Per-volume keys limit damage, recovery slots protect
against loss, and offline backup preserves user control. B loses isolation;
C leaves no way to replace a suspected key.

**Consequences:** Key-slot format, Argon2id parameters, AEAD implementation,
wrong-key/corruption/power-loss tests, boot and recovery unlock UI, and key
rotation tests are required before any encrypted volume is supported.

**Question:** Do you approve option A for per-volume keys, recovery slots and
verified rotation?

#### Q-032 (resolved 2026-12-21): Which storage-management actions require administrator authorization?

**Resolution:** Owner chose option A. Recorded as D-142: standard users may
view volume details, mount granted volumes, safely eject their own removable
media and edit labels where granted; administrator elevation is required for
partitioning, formatting, check/repair, other-user grants and encryption/key
changes; the installer controls its selected layout.

**Decision:** Standard-user versus administrator permissions for storage
actions.

**Options:**

- A. Standard users can view volumes, capacity, filesystem type, health, mount
  mode and refusal reasons; mount volumes explicitly granted to them; safely
  eject their own removable media; and change labels only where granted.
  Administrator elevation is required for partitioning, formatting,
  check/repair, granting access to other users, and encryption/key changes.
  The installer environment controls its selected layout during installation.
- B. All storage-management actions require administrator authorization.
- C. Standard users may also partition and format any non-system volume
  without elevation.

**Recommendation:** A. It keeps everyday volume use understandable and safe
while reserving destructive or cross-user actions for elevation. B adds
friction for routine eject/mount; C exposes destructive actions without
accountability.

**Consequences:** Accounts/security service and storage IPC need explicit
admin checks, elevation prompts and audit records; tests cover denial, grant,
revocation and UI state.

**Question:** Do you approve option A for standard-user and administrator
storage permissions?

#### Q-033 (resolved 2026-12-21): How should removable media mount and handle unexpected removal?

**Resolution:** Owner chose option A. Recorded as D-143: no automatic writable
mount; clean media may show a read-only offer; optional explicit per-user
auto-mount-as-read-write preference in Settings with a visible grant; removal
fails pending I/O, invalidates handles and never auto-repairs; reinsertion
offers a mount.

**Decision:** Automatic mount behavior and failure handling for removable
media. F-07 already keeps automatic execution off and safe unmount before
removal.

**Options:**

- A. Never mount writable automatically on insertion. A clean removable
  volume may show a read-only mount offer; the user may enable an explicit
  per-user auto-mount-as-read-write preference in Settings with a visible
  mount grant. Unexpected removal immediately fails pending I/O, invalidates
  handles, keeps apps and other volumes running with a clear error, and never
  repairs automatically. Reinsertion does not auto-write; it offers a mount.
- B. Auto-mount every clean removable volume read/write on insertion.
- C. Never show any mount offer; the user must always choose the device and
  mount mode manually.

**Recommendation:** A. It balances convenience and safety, respects F-07 and
makes removal behavior predictable. B risks writes before consent; C adds
unnecessary friction for a read-only look.

**Consequences:** Device manager, storage service and Files need insertion
notifications, safe-eject handshake, per-user preference, removal error
classes and reinsertion tests on disposable media.

**Question:** Do you approve option A for removable mount offers, optional
user-enabled auto-mount and unexpected-removal behavior?

#### Q-034 (resolved 2026-12-21): What is the storage-hardware priority, including USB mass storage?

**Resolution:** Owner chose option A. Recorded as D-144: harden ATA PIO, add
VirtIO block for QEMU tests, then AHCI SATA and NVMe, then USB mass storage
through xHCI before desktop work; optical read later. D-103 is amended so USB
mass storage is not deferred ahead of desktop work; USB audio/network remain
deferred.

**Decision:** Driver order and whether USB mass storage comes before the
desktop milestone. D-103 currently defers USB mass storage.

**Options:**

- A. Harden ATA PIO, add VirtIO block for fast QEMU tests, then AHCI SATA and
  NVMe for internal drives, then USB mass storage through the xHCI stack
  before claiming real removable-media support or starting desktop work;
  optical read support later. Amend D-103's USB mass storage deferral.
- B. Keep D-103 as written: AHCI/NVMe only now, USB mass storage deferred with
  no removable-hardware commitment before desktop.
- C. Implement USB mass storage before AHCI/NVMe.

**Recommendation:** A. Most modern internal drives need AHCI/NVMe, while the
owner's removable-media filesystem choices cannot be validated on real
hardware without USB mass storage. VirtIO block accelerates disposable test
loops. B leaves a core storage promise unvalidated; C delays internal drives
that most systems need first.

**Consequences:** Requires xHCI hub/port/transfer hardening, USB mass-storage
class driver, hot-plug/removal error tests, QEMU and physical disposable-media
tests, and a D-103 amendment. No driver code starts before approval.

**Question:** Do you approve option A for storage-hardware priority and moving
USB mass storage before desktop work?

#### Q-035 (resolved 2026-12-21): How should unsupported or unrecognized filesystems be displayed?

**Resolution:** Owner chose option A. Recorded as D-145: always show the
partition or volume with stable ID, capacity, filesystem type only when
validated or labelled "unrecognized", and a clear refusal reason; never
auto-mount or auto-format; explicit confirmed format only from an authorized
flow; no raw block access in Files.

**Decision:** What Files and Settings show for a partition whose filesystem
NOVA detects but does not support, or cannot identify.

**Options:**

- A. Always show the partition/volume with stable ID, capacity, filesystem
  type only when validated or labelled "unrecognized", and a clear reason it
  cannot be mounted/or written. Never mount or format it automatically. Format
  remains an explicit confirmed action from an authorized storage flow, never
  an automatic consequence of being unrecognized. No raw block access in
  Files.
- B. Hide unsupported or unrecognized partitions entirely.
- C. Show them with a generic read/write or raw-device option.

**Recommendation:** A. It prevents silent data loss and confusing missing
space, while giving the user an honest explanation and safe next steps. B
hides existing data and makes the partition appear missing; C bypasses
filesystem safety and risks corruption.

**Consequences:** Storage volume records need a detected/unsupported state and
reason text; Files/Settings need explanatory UI and no automatic destructive
action; tests cover unknown signatures and unreadable metadata.

**Question:** Do you approve option A for displaying unsupported and
unrecognized filesystems with an explanation and no automatic mount or format?

#### Q-036 (resolved 2026-12-21): Should filesystem-specific features be exposed in Files?

**Resolution:** Owner chose option A. Recorded as D-146: basic metadata
everywhere; on-demand read-only advanced details for supported features; edits
only through trusted dialogs or administrator storage management; unsupported
or read-only features labelled and never silently converted.

**Decision:** How much filesystem-specific metadata and functionality the Files
application shows or edits for NTFS, ext, exFAT, NovaFS and other formats.

**Options:**

- A. Show basic metadata everywhere and an on-demand read-only advanced
  details view for supported format features (for example alternate data
  streams, xattrs, ACLs, compression, sparse files, links, snapshots, quotas
  or encryption state). Editing happens only through trusted dialogs or
  administrator storage management where the format supports it; unsupported
  or read-only features are labelled and never silently converted.
- B. Keep Files limited to name, size and timestamps; expose no
  filesystem-specific features anywhere in the normal UI.
- C. Allow full editing of all format-specific features directly in Files
  for every user.

**Recommendation:** A. It makes storage understandable without overloading
the file browser or pretending unsupported features work. B hides useful
information; C mixes dangerous metadata edits into everyday browsing.

**Consequences:** The storage protocol needs typed metadata/feature flags and
permission checks; Files needs a details view and links to Settings/admin
flows; tests cover unsupported-feature display and denial without writes.

**Question:** Do you approve option A for read-only advanced details in Files
and editing only through trusted/managed flows where supported?

## 8. Proposed implementation order

1. **Owner answers and records decisions.** Q-014 to Q-036 are recorded as
   D-124 to D-146, including the complete desktop detail set Q-018 to Q-025.
   Q-033 to Q-036 were asked together in one batch, per owner request. No
   framework question from this assessment remains open; the desktop shell
   stays out of scope.
2. **FS-0 amendment.** Q-014 is recorded as D-124 for F-01, the official list,
   full read/write requirement and staged gates. Q-026 is recorded as D-136,
   amending F-02 and D-096 for the selectable system filesystem and boot chain.
   Q-027 is recorded as D-137 for the guided and advanced layout policy, and
   Q-028 as D-138 for GPT-first tables and deferred resizing, Q-029 as D-139
   for metadata fidelity, Q-030 as D-140 for encryption scope, Q-031 as D-141
   for the key workflow, Q-032 as D-142 for storage permissions, Q-033 as
   D-143 for removable media, and Q-034 to Q-036 as D-144 to D-146 for hardware
   order, unknown-format display and Files details. F-04 is extended by
   D-140/D-141 and D-103 is amended by D-144; all new policy questions are
   answered. Implementation still waits for phase design and tests.
3. **FS-1 storage foundation.** Volume IDs, mount records/modes, mount grants,
   per-user enforcement, bounded path/name/listing growth, streaming, cache
   and memory budget, safe unmount, error classes and format-registry seam.
   Re-run existing Rust/Python/QEMU checks; no new format enabled yet.
4. **FS-2 exFAT full track.** Recognize, validate, read-only, full read/write,
   Unicode, large files, format, recovery, malformed corpus, QEMU disposable
   disk and `fsck.exfat` agreement.
5. **FS-3 NTFS full track.** Read-only, then guarded external clean-volume
   writes and format; dirty/hibernated/Fast Startup refusal; feature matrix;
   Windows `chkdsk` disposable VM and Linux comparison.
6. **FS-4 ext2/3/4 shared track.** Read-only, feature allowlist, JBD/JBD2,
   full write/format, POSIX metadata, `e2fsck -fn` and disposable Linux
   round-trip tests.
7. **FS-5 NovaFS maturity.** Large-volume layout, directory scale, full names,
   permissions, quotas, crash/power-loss tests, check tool, encryption hooks
   and namespace integration. Keep it optional.
8. **FS-6 additional formats.** Complete FAT12/16/32 writer/format gaps; UDF
   after optical hardware; Btrfs/XFS only if owner approves after a validated
   full-RW implementation; ISO 9660 read compatibility only if approved.
9. **FS-7 installer integration.** Per-partition filesystem choice, partition
   planning, guided/advanced layouts, format options, confirmed destructive
   actions, selectable system partition/early loader, verification.
10. **FS-8 Files/Settings integration.** Volume type/mode/capacity/health/
    encryption display, refusal reasons, safe eject, admin format/partition/
    check controls, mount grants and labels.
11. **FS-9 broad storage validation.** Every official format's full acceptance
    suite, fuzzing, power loss, cross-volume isolation, independent checks and
    reboot persistence on disposable disks.
12. **Hardware and encryption tracks.** H-0..H-4 (ATA hardening, VirtIO block/
    AHCI, NVMe, USB mass storage, optical) and E-0..E-3 (approved encryption
    scope, key slots, unlock/recovery, rotation) run with their own gates;
    USB mass storage and optical are prerequisites for corresponding hardware
    claims. Kernel early-loader extraction remains a separate approved project.

Full phase gates are in section 13 of
[FILESYSTEM-EXPANSION-PLAN.md](../filesystems/FILESYSTEM-EXPANSION-PLAN.md).
The owner's real Windows installation is never a writable test target; tests
use disposable disk images and QEMU.

### 8.1 Work that can proceed without further owner input

- Source/licence/unsafe/dependency audit of candidate Rust crates and storage
  protocol design notes, without adding dependencies.
- Host-only malformed-image and checked-arithmetic test vectors in Rust
  `devtools/` when assigned; no writes to real disks.
- Inspection of the installer's disk-wide block capability and draft
  partition-planning/mount-record data models.
- Current kernel/service memory and boot-time measurements; before/after
  targets for kernel-size work.
- Boot-chain and early-loader test plans on disposable images; encryption
  key-slot design review and test vectors without key management code.
- Documentation, link, index and decision-register maintenance.

All new policy answers are recorded, but no runtime filesystem, formatting,
encryption, driver or desktop-shell code is implemented by this assessment.
Each runtime phase still needs its own design review, owner-approved scope and
validation gates.

## 9. Current limits of this assessment

- No runtime code, boot path, installer, A/B update, recovery flow, language
  classification, badge definition or `.gitattributes` rule was changed.
- Applied edits are documentation only: expanded filesystem/storage plan and
  assessment, README table-of-contents move and map update, documentation
  index, decision register (D-121 to D-146, Q-014 to Q-036), language plan
  Python-growth section, desktop background policy, and corrections to the
  desktop, storage, process-model, repository-structure and agent documents.
- The assessment changes were documentation only and were not committed on
  2026-12-21; the later FS-1 commit `f1471a0` (2026-12-26) committed the
  runtime work described in the post-assessment note. Local and remote `main`
  were both `d51b31d9048b677953151c7c81380d4352c66884` when verified on
  2026-12-21.
- At assessment time no new filesystem capability was implemented or claimed.
  FS-2 and every format beyond FAT12/16/32 and NovaFS remain unimplemented. No
  desktop shell exists. No physical-hardware, external Windows/Linux mount or
  real removable media validation was performed.
- Library maturity claims are dated 2026-12-21; check crates.io, GitHub and
  licences again and inspect source before adoption. Downloads and stars are
  not security evidence.
- The 128-question pre-desktop register remains valid. The new gaps Q-014 to
  Q-036 are answered and recorded as D-124 to D-146; Q-033 to Q-036 were asked
  in one batch at owner request. No runtime capability is claimed from these
  decisions.

[Back to top](#nova-os-architecture-expansion-assessment)
