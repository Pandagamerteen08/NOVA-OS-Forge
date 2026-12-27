# NOVA OS Roadmap

**Status:** Active development roadmap
**Last reviewed:** 2026-12-27
**Historical implementation baseline:** `2080ca0e45302996b35405928d58b90e018296da` (scheduler blocking/sleeping milestone and MSI destination APIC fix; earlier implementation commit `1e72a6b3ad258b57d6fd98bedd7813b558563260` passed all six GitHub Actions jobs in run `49893573628`). Earlier baselines `226c515` (run `49840335323`) and `7be787a` (run `49870248564`) remain historical records. The historical clean candidate ISO built from `2080ca0` (23,678,976 bytes, SHA-256 `f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`) passed the then-defined six-entry QEMU suite on 2026-12-16 and remains unpromoted; the known-good ISOs are unchanged. The stabilization change is committed at `606de54701898a11af4f5f0883afc753a04b5429`; its clean candidate ISO (10,110,976 bytes, SHA-256 `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`, `source_dirty: false`) uses a single production `NOVA OS` entry and passed the seven-test sequential suite; see the stabilization section below and [PROJECT-STATUS.md](PROJECT-STATUS.md). Earlier closeout and milestone CI runs below are historical records for their own commits. The native Terminal is implemented as a full-screen ring-3 process with ten built-in commands, ABI `0x0410`, a kernel-owned bounded surface/present boundary and persistent keyboard service; since 2026-12-18 it is **not** automatic: normal boot shows the neutral session, Ctrl+Alt+T requests Terminal, Ctrl+Alt+Q closes it and returns to the session, and PS/2 mouse input plus a software cursor are QEMU/OVMF-verified (see [PS2-MOUSE](documentation/input/PS2-MOUSE.md) and [TERMINAL-IMPLEMENTATION](documentation/terminal/TERMINAL-IMPLEMENTATION.md)). Scrollback paging, tabs, desktop integration, `date`, `reboot`, `shutdown` and external command loading are not implemented. See [KERNEL-V1-READINESS](documentation/reports/KERNEL-V1-READINESS.md), [KERNEL-ARCHITECTURE-SCOPE](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md) and [EVIDENCE-INDEX](documentation/reports/EVIDENCE-INDEX.md). K4 and Phase 3 are complete and QEMU-verified. Phase 4 items 1 to 4 (read-only block devices, read-only GPT validation, the bounded partition view and the storage trust-boundary hardening) are complete, host-tested, QEMU-verified and CI-verified at `5de02ce` / run `49174625686`. FAT12, FAT16 and FAT32 metadata validation is CI-verified at `b4c73bc` / run `49385055055`. Read-only FAT table and cluster-chain validation is CI-verified at `8a33bae` / run `49395599140`. Short-name directory enumeration is CI-verified at `880e0f8` / run `49422208704`; its evidence commit `7c5ad51` passed run `49423303395`. Long-filename reconstruction is CI-verified at `c0f2969` / run `49432990430`. Directory name metadata validation is CI-verified at `442c70b` / run `49443455012`. Read-only FAT table and chain, directory, long-name, file-reading and path-resolution layers are all hosted at the milestones below; path resolution passed CI at `c7b9e1d` / run `49450221718`.

This document owns detailed subsystem status, dependencies, risks, tests and exit criteria. The architecture and long-term operating model are in `documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md`.

## Pre-desktop runtime integration status (updated 2026-12-27)

FS-1 is committed and pushed on `main` at `f1471a05896a6a9769a3613645355e78ae8d01c6`;
GitHub Actions run `52036619416` passed all six jobs. Later commits
`5b00cc0`, `b630667` and `d3ff785` are `[skip ci]` badge-refresh commits that
touch only `assets/badges/`. On 2026-12-27 the FS-1 follow-up L-9 (explicit
close of the last `IdentityAuthority` handle now revokes live `User`
principals) and I-2 (service-manager closes transferred handles on every
registry exit path) were fixed with regression tests, a bounded storage-
discovery retry fixed the `boot-switch` startup race (`a4e6d0e`), and
documentation was consolidated. The final clean candidate `76b390a2...` built from `0cd8bad`
(`source_dirty: false`) passed the eight boot tests and all eleven runtime
acceptance scenarios; GitHub Actions run `52147126646` for `0cd8bad` passed all
six jobs, and the later badge-only `[skip ci]` commits touch only
`assets/badges/`.
The 2026-12-27 I-1 closure follow-up (`07e4c1b`) makes queued IPC messages
carry the sender's current authority: the kernel resolves the sender principal
and revalidates queued handle transfers at delivery, with delivery-identity
host tests and the QEMU `storage_write` queued-IPC fixture. The same commit
adds deterministic host tests for the `find_writable_volume` retry bounds
(`DiscoveryRetry`). Its clean candidate `bebbec0c...` replaces `76b390a2...`,
which is preserved as `nova-os-uefi-previous.iso`.
**The pre-desktop gate is not met:** FS-2 (exFAT and further languages) is not
started, the D-144 storage drivers (VirtIO block, AHCI SATA, NVMe, USB mass
storage) are not implemented, and accessibility/localization runtime, package
transactions, a separately bootable recovery environment and production
signing-key separation remain open. Physical hardware remains **NOT RUN**.

The approved pre-desktop stack is now implemented to varying degrees and
tracked by runtime acceptance (`core/runtime_acceptance.py`: `logging`, `ui`,
`update`, `recovery`, `boot-switch`, `usb`, `window`, `audio`, `network`,
`install`, `disk-nexe`), which runs scenarios against one candidate ISO.

- Implemented and QEMU/OVMF-verified: writable FAT32 runtime storage and
  runtime logging; native installer target selection, typed confirmation,
  40-file write and read-back verification (including the generated two-entry
  Limine A/B configuration and slot B kernel copy), and installed-disk boot
  under OVMF through the slot A kernel; real A/B boot-entry and kernel-path
  switching with service-level rollback (staging switches `default_entry` to
  slot B, Limine loads `/boot/limine/nova-kernel-b`, the kernel reports
  `[BOOT] Boot slot: B`, healthy boots keep slot B, candidate failure rolls
  back to slot A and restores the slot A entry, and recovery syncs the entry;
  both ESP kernel files are copies of the current kernel and update bundles
  cannot replace a kernel image yet);
  keyboard-driven first-run setup with account creation, persisted settings
  and second-boot setup skip; signed embedded and disk-backed `.nexe`
  verification and launch (disk-backed `setup.nexe` and Help, tampered disk
  file rejected without fallback); PS/2 input and xHCI USB HID input with
  disconnect/re-attach; ring-3 display service with software compositor,
  window manager, focus and input routing (two-window test); pre-desktop
  applications (Terminal, Files, Settings, System Monitor, Package Manager,
  Help); Intel HDA PCM16 playback (startup chime off by default); VirtIO-net
  IPv4 self-test covering DHCPv4, ARP, ICMPv4, DNS lookup and UDP/TCP echo
  against independent host loopback peers.
- Implemented, partially verified or library-only: service manager (validated
  dependency graph, nine boot services, bounded restart/backoff, child
  tracking and display release); package service (inventory and history only;
  install/remove/update/rollback return `STATUS_NOT_SUPPORTED`); update
  service (file staging with SHA-256, boot-attempt metadata, real Limine
  default-entry switching and service-level rollback; update bundle signature
  and ABI/downgrade enforcement are not implemented, and Limine has no
  boot-attempt counter for a kernel that fails before the service runs);
  recovery service (normal-boot `/system/recovery/request` handling and boot
  entry sync; no separate recovery environment); accounts (Argon2id verifiers,
  account creation during setup; no login/session gating); IPv6, NDP, SLAAC, mDNS, interface profiles and static configuration
  are library-only; audio capture, persistent volume and per-app mixing are not
  wired; the semantic accessibility tree is window-level only with no
  screen-reader service or TTS; NovaFS formatting, writing and read-back run
  on a bounded NovaFS volume with directory/file operations, open
  concurrency, crash sweeps and boot-time recovery/verification.
- Not implemented: VirtIO block, AHCI SATA, NVMe and USB mass-storage drivers
  (D-144 pre-desktop order), FS-2 (exFAT and further filesystem languages),
  selectable installation profiles,
  production/development key separation and revocation enforcement, Secure
  Boot/TPM/IOMMU reporting and enforcement, keyboard layouts and IME, broader
  localization, GPU acceleration, the desktop shell (taskbar, launcher, panels,
  workspaces), and physical-hardware validation.

## Pre-desktop input and neutral session baseline (2026-12-18)

PS/2 mouse support, the neutral pre-desktop session and the explicit Terminal
lifecycle are now integrated on the normal boot path. Normal boot is:
UEFI → Limine → kernel self-tests → ring-3 supervisor → startup overlay →
storage service → neutral session. **Terminal does not launch automatically.**
Ctrl+Alt+T exits the neutral session with status `42` to request Terminal;
Ctrl+Alt+Q closes Terminal cleanly; the supervisor restarts the neutral session.
The session renders a software cursor from real PS/2 pointer events, real uptime
and real keyboard/pointer readiness, and contains no desktop shell controls.
The PS/2 mouse decoder/queue (`crates/input`), i8042 auxiliary driver
(`kernel/src/drivers/mouse.rs`), IRQ12 vector `0x62`, pointer ownership,
`SYS_INPUT_POLL` (28) and `SYS_INPUT_STATUS` (29) are implemented and locally
QEMU/OVMF-tested. The normal QEMU test verifies ordered movement, left/right
buttons, reverse movement, wheel, the cursor, no automatic Terminal, explicit
Terminal launch, Terminal close and a returned neutral session. Genuine
capture: `media/screenshots/session/neutral-session.png`.

**This is not the complete pre-desktop milestone.** Since this baseline the
runtime stack listed under
[Pre-desktop runtime integration status (updated 2026-12-27)](#pre-desktop-runtime-integration-status-updated-2026-12-27)
has been added; its open gaps are listed there. The desktop shell has not been
started and the desktop architecture interview has not begun.

## Stabilization: single production boot entry, isolated diagnostics and startup optimization (2026-12-17)

The owner-approved stabilization change is committed at
`606de54701898a11af4f5f0883afc753a04b5429` and validated on the clean candidate
ISO (migration baseline 2026-12-17: 10,110,976 bytes, SHA-256
`c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`,
`source_dirty: false`). The
production ISO contains one Limine 12.11.3 entry named `NOVA OS`
(`default_entry: 1`, `timeout: 0`), one normal kernel `/boot/limine/nova-kernel`
and only the explicit runtime-asset allowlist
(`/assets/audio/startup/startup-chime.wav` and
`/assets/fonts/spleen/{spleen-8x16.bdf,LICENSE,AUTHORS}`); the previous 15 s
development menu wait is removed. Diagnostic kernels and the storage probe are
not in the production ISO: the suite defines eight sequential tests (`normal`,
`storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`,
`dma`), with normal/driver/DMA booting the production ISO and the other five
building isolated temporary single-entry images outside the repository. The production
supervisor starts the startup overlay and trusted storage service, queries
real volume state over IPC (including no device) and never launches the probe;
the probe runs only in the isolated `storage_probe` diagnostic with a
disposable three-volume disk.

The native startup overlay uses dirty-band updates for progress changes, keeps
full frames for initial/error/completed states and holds the completed frame
for about 1.0 s (`READY_HOLD_STEPS` reduced from 3 to 2). The original NOVA
startup WAV replaces the old chime; it remains disabled by default and no audio
playback service exists yet (host-tested `nova-audio` core only). Measured on
the 2026-12-17 Windows/QEMU TCG host, the five boot stages improved from
1.952 / 0.782 / 30.277 / 7.440 / 2.420 s (total 42.871 s) to 2.631 / 0.744 /
12.797 / 1.662 / 1.884 s (total 19.718 s) on the final clean candidate build
(an intermediate optimized provisional run measured 20.616 s); single runs vary
by about one second. ECAM validation fell from about 19.5 s to about 4.85-5.27 s.
All seven sequential QEMU tests passed against the clean candidate, and local
host checks passed (1,757 workspace tests, 138 Python tests, formatting, Clippy
configurations, `nova verify`, links, badge check and Markdown lint). CI results
for the stabilization commit are checked after push and recorded in
[PROJECT-STATUS.md](PROJECT-STATUS.md) and [EVIDENCE-INDEX](documentation/reports/EVIDENCE-INDEX.md).

## Scheduler blocking and sleeping milestone (2026-12-16)

The kernel scheduler now has explicit task states with a shared `nova-sched`
policy crate: a fixed `KeyboardInput` wait descriptor, timed sleeps, a dedicated
idle loop and timer preemption with EOI before any switch. An empty Terminal
keyboard queue blocks only the Terminal task; the keyboard IRQ queues the event
and wakes the exact owner, and resume context revalidates ownership, address
space and user range before peeking, copying and popping. Parent exit/fault
cleanup cancels blocked and sleeping descendant waits, clears the slot and
rejects stale wakes. The normal QEMU entry passed the new blocking, wake,
cleanup and MXCSR tests, and the six-entry suite passed against clean candidate
ISO built from `2080ca0`; the candidate remains unpromoted and physical hardware
is untested. See [SCHEDULER](documentation/scheduling/SCHEDULER.md) and
[CONCURRENT-USER-PREEMPTION](documentation/scheduling/CONCURRENT-USER-PREEMPTION.md).

## Native Terminal milestone (2026-12-16)

The Terminal is implemented for ten native commands (`about`, `clear`, `echo`,
`help`, `history`, `memory`, `processes`, `system`, `uptime`, `version`), with
full-screen dark NOVA rendering using the Spleen 8x16 bitmap font, keyboard
editing/history/completion and Ctrl+Alt+T focus without duplicates. ABI `0x0410`
retains the surface/keyboard calls and adds four bounded read-only information
calls (`SYS_SYSTEM_INFO`, `SYS_MEMORY_INFO`, `SYS_PROCESS_INFO`, `SYS_UPTIME_INFO`)
for real kernel data with unavailable-vs-zero handling. Security hardening with
single-owner surface/keyboard capabilities, 43 malformed/unauthorized syscall
checks and exit/fault containment remains. QEMU/OVMF normal boot exercises all
ten commands; genuine captures live under `media/screenshots/terminal/`
(`terminal-qemu-ovmf.png`, `terminal-help-qemu-ovmf.png`,
`terminal-commands-qemu-ovmf.png`). Screenshot captures are from the clean
`1af5432` candidate ISO; the clean candidate for that historical six-entry QEMU
pass was built from `2080ca0`. The candidate is unpromoted and the known-good
ISO is unchanged. Next: scrollback paging/UI and caret blink; multi-client
compositor-era input focus and per-surface capability tables belong with the
desktop milestone, and only after ACPI plus a permission boundary `date`,
`reboot` and `shutdown`. See
[TERMINAL-IMPLEMENTATION](documentation/terminal/TERMINAL-IMPLEMENTATION.md).

## Status vocabulary

| Status                  | Meaning                                                         |
| ----------------------- | --------------------------------------------------------------- |
| Verified                | Implemented and confirmed by a recorded test or run             |
| Implemented, unverified | Code exists, but the required validation has not been confirmed |
| In progress             | Work is actively being developed                                |
| Partial                 | Some of the subsystem works                                     |
| Scaffold                | Structure exists, but functional implementation does not        |
| Planned                 | Approved direction, no implementation                           |
| Deferred                | Deliberately postponed                                          |

## Phase overview

| Phase | Scope                                                         | Status                                                                               |
| ----- | ------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| 0     | Workspace, scripts, tracked boot inputs                       | Verified baseline                                                                    |
| 1     | Limine, UEFI, QEMU, serial, framebuffer                       | Verified baseline                                                                    |
| 2     | CPU foundations, memory management, exceptions and interrupts | Complete through K4; maintenance continues                                           |
| 3     | ACPI, PCI, device resources and drivers                       | Complete through D3.6; QEMU-verified; no physical hardware                           |
| 4     | Storage, filesystems and core services                        | FAT32 runtime volume and signed disk-backed `.nexe` verified; no general VFS         |
| 5     | Display abstraction, compositor and GPU architecture          | Software compositor/window manager and two-window test; no shell, no GPU             |
| 6     | Desktop environment                                           | Planned; desktop shell locked until pre-desktop review                               |
| 7     | Applications, SDK and user-space runtimes                     | Partial: apps and setup exist; SDK not started                                       |
| 8     | Installer, updates and recovery                               | Installer and installed-disk setup verified; update staging and recovery only        |
| 9     | Additional CPU architectures                                  | Deferred                                                                             |
| 10    | Foreign application compatibility                             | Deferred                                                                             |

## Kernel v1 integration and current foundation work

Kernel v1 is committed on `main` at `2d5f922` (source `3e29367`) on top of
`4823a5d` and completes the declared first-generation kernel scope in software.
Closeout commits `93488a5`, `74d425a`, `c123799` and `fa12b84` harden duplicate
IRQ vector claims and keyboard initialization, add ISO source provenance, the
agent workflow and evidence reconciliation, and passed CI run `49605510010` for
those commits. The kernel-foundation completion pass is committed on `main`
through `6bc1900` on top of baseline `55b5b81`; it adds page-table ownership and
shared-table checks, adopted-table cleanup retry, lifecycle retry with task-slot
release, abort containment, the corrupted saved-slot frame test, APIC MMIO
validation, internal link checks and a QEMU capture helper. Scope:
execution and syscall hardening; bounded locked kernel heap; isolated user
address spaces; real timer-preempted concurrent ring-3 processes; checked ELF64
loading and syscall ABI; read-only ATA/GPT/partition/FAT stack with a mount and
bounded file handles; PS/2 keyboard driver with a bounded queue; bounded
logging core wired at boot; QEMU harness checks and CI. Deliberately outside
the initial foundation: networking, audio, pointer input, GPU acceleration,
desktop, SMP, IOMMU, writable filesystems, general VFS and disk-backed ELF
loading. At the historical `6bc1900` completion pass, the clean candidate ISO
built from that commit passed the local six-test QEMU suite (normal, exception,
page_fault, block, driver and dma) on 2026-12-16, including timer preemption,
DF=1 output, FPU/SSE isolation, spawn/wait/yield, orphan cleanup, invalid live
and saved-slot frame containment, keyboard decoding, logging records,
duplicate-vector-claim regression and FAT mount checks; all six GitHub Actions
jobs passed for `6bc1900` in run `49692611748`. Those candidate and CI values
are historical; current candidate and CI evidence are tracked in
[EVIDENCE-INDEX](documentation/reports/EVIDENCE-INDEX.md) and the validation
badges. No candidate is promoted and physical hardware validation remains
outstanding. The architecture diagram document has been removed with no
replacement. See
[KERNEL-ARCHITECTURE-SCOPE](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md)
for the recommended uniprocessor profile and deferred features, and
[KERNEL-V1-READINESS](documentation/reports/KERNEL-V1-READINESS.md) for
evidence categories and limits.

## 1. Boot and kernel entry

**Status:** Verified baseline.

Implemented in the baseline:

- Limine UEFI boot path.
- Kernel entry and COM1 serial initialization.
- Limine framebuffer request and boot-screen rendering.
- Limine memory-map and HHDM requests, validation and reporting.
- Panic handler that reports and halts.
- QEMU/OVMF ISO build and boot-test scripts.

Established after the initial baseline (see sections 2 to 4): ownership of the
GDT, TSS, IDT and page tables; an APIC/IOAPIC timer and IRQ route; the scheduler,
context switching and preemption; ring-3 execution and process isolation;
locking of the bootstrap heap; and the PS/2 keyboard and boot logging routes.

## 2. CPU foundations and exceptions (K2)

**Status:** Complete; CPU identification, descriptor validation and controlled exception testing are QEMU-verified.

NOVA identifies the CPU with CPUID and reports the vendor, family, model,
stepping and 18 feature bits without enabling anything it detects. It builds its
own GDT, TSS and IDT, loads them, and reads the live GDTR, IDTR, segment
selectors, task register, TSS descriptor, gates and stack pointers back from the
processor before boot continues. A dedicated `exception-test` build executes
`UD2` and reports a real invalid-opcode exception (vector 6, error code 0,
kernel code segment, instruction pointer and RFLAGS). Three controlled test
gates prove that IST 1, IST 2 and IST 3 select the NMI, double-fault and
machine-check stacks.

Real NMI, double-fault and machine-check delivery is not verified. The QEMU
monitor accepted an NMI injection but the guest did not receive it, so NMI
delivery must not be claimed. Interrupt controllers, external IRQ routing,
timers and scheduling remain separate work.

Required sequence:

1. Validate TSS layout and dedicated exception stacks.
2. Validate GDT descriptors and TSS descriptor construction.
3. Validate IDT gates and exception stubs, including CPU-pushed error-code handling.
4. Design and review the GDT activation sequence, including code/data segment reload and `LTR`.
5. Load the IDT only after the GDT/TSS transition is safe.
6. Keep maskable interrupts disabled until interrupt controllers and handlers are ready.
7. Test selected exceptions deliberately in QEMU and confirm serial diagnostics.
8. Add CPU feature detection with CPUID and report supported features without enabling unsupported facilities.

Exit criteria:

- GDT, TSS and IDT are activated by NOVA.
- Exception handlers report the expected vector and machine state.
- Dedicated stacks are used for the designated critical exceptions.
- Controlled exception tests pass in QEMU. (Satisfied: `UD2` reaches vector 6.)
- No unhandled interrupt path is enabled. (Satisfied: only vector 0-31 and three
  test gates are present, all other entries absent.)
- Formatting, freestanding checks, ISO build and QEMU boot test pass.

Do not claim that exceptions or interrupts are fully operational merely because descriptor structures compile.

## 3. Memory management (K1, K3.1, K3.2, K3.3 and K3.4 complete)

**Status:** K3.4 is complete. Physical frame allocation, K3.1, K3.2 and K3.3 are complete. NOVA builds its own page tables, runs on them, invalidates cached translations, reports page faults, and applies a documented kernel layout with per-section permissions and a bootstrap heap.

Verified baseline:

- Limine memory map and HHDM responses are requested and validated.
- Memory regions and usable capacity are reported.
- The HHDM is treated as a mapping supplied by Limine, not as proof that every physical address is mapped.
- The physical frame allocator manages complete 4 KiB frames from usable regions only.
- Allocation and release reject unaligned, unmanaged and double-freed addresses.
- Overlapping usable regions and arithmetic overflow are rejected.
- The kernel bitmap covers up to 64 GiB. A larger usable-memory map fails explicitly with `BitmapCapacityExceeded`; usable memory is never silently omitted.
- Memory-crate tests cover the allocator, Limine response handling and capacity behavior. QEMU verifies allocation and release.

### K3.1 virtual memory foundations (implemented and validated)

K3.1 is implemented on commit `f8a8c07` and validated by GitHub Actions run 48843107728. It adds a paging model that the host can test. The model never
reads or writes a control register and never touches a page table.

Architecture-independent foundations in `nova-memory`:

- `PhysicalAddress` validates a physical address against a reported width and
  rejects overflow.
- `VirtualAddress` validates canonical form for four-level and five-level
  paging and checks alignment.
- `PageSize` defines 4 KiB, 2 MiB and 1 GiB, with the byte size, the alignment
  mask and the alignment check.

x86-64 paging capabilities in `crates/memory/src/paging/capabilities.rs`:

- Physical address width comes from CPUID leaf `0x80000008`, EAX bits 7:0.
- NX support comes from extended leaf `0x80000001`, EDX bit 20.
- 1 GiB page support comes from extended leaf `0x80000001`, EDX bit 26.
- Five-level paging support comes from leaf 7, subleaf 0, ECX bit 16.
- PCID support comes from leaf 1, ECX bit 17.
- 2 MiB pages are part of the x86-64 baseline. The model does not use the
  legacy PSE bit in leaf 1.
- Decoding reports a feature only when its CPUID leaf exists. A physical width
  outside 32 to 52 bits is rejected.

Page-table entry rules in `paging/entry.rs`:

- 4 KiB, 2 MiB and 1 GiB leaves each use their own address mask and alignment
  rule. There is no generic address mask.
- In a 4 KiB entry, bit 7 is PAT. In a 2 MiB or 1 GiB entry, bit 7 is the page
  size and bit 12 is PAT. The model encodes PAT at the correct position for
  each size.
- Validation rejects reserved bits, a misaligned address, an address wider than
  the CPU supports, NX on a CPU without NX, a leaf without Present, a large
  leaf without the page-size bit, and a page size that does not belong to the
  level.
- Entries are immutable values. Creating or validating an entry does not
  change memory.

Permissions in `paging/flags.rs`:

- `PageFlags` holds raw hardware bits.
- `PagePermissions` holds logical write, user and execute requests.
- Conversion to flags is NX-aware. It returns an explicit
  `NoExecuteUnsupported` error when a non-executable mapping is requested on a
  CPU without NX. The NX bit is never set silently.

Read-only active-state inspection in the kernel:

- The kernel collects the CPUID values and reads CR0, CR3, CR4 and IA32_EFER.
- It reports physical width, 2 MiB, 1 GiB, NX, PCID, five-level support,
  active paging, active levels, CR3, PAE, long mode, NXE, PCIDE and LA57.
- It validates the active state against the reported capabilities. An
  inconsistent state halts boot with a diagnostic.
- The kernel writes no control register and creates or changes no page table.
  Limine's page tables remain untouched, and all Limine mappings stay valid.

At the K3.1 review, 242 workspace tests passed, including 55 paging tests (18
capabilities, 25 entry, 8 flags and 4 levels). QEMU showed the paging report
and the validation message. GitHub Actions run 48843107728 passed.

### K3.2 read-only page-table walking and translation (complete and QEMU-verified)

K3.2-A is committed at `07af373`. It validates non-leaf PML5E, PML4E, PDPTE
and PDE entries and provides a host-testable reader for one entry in a
512-entry page-table page.

K3.2-B is committed at `d920f0a`. It adds the read-only walker in
`crates/memory/src/paging/walker.rs`. The walker follows four-level and
five-level paging from a validated root address, decodes 4 KiB, 2 MiB and
1 GiB leaves, combines effective permissions, rejects NX when EFER.NXE is
disabled and validates every entry with the K3.1 and K3.2-A rules. It reads
only through `PageTableReader` and changes no table.

K3.2-C is implemented on top of `2babb50`:

- `kernel/src/arch/x86_64/paging/reader.rs` implements `PageTableReader` over
  the Limine HHDM. Before each read it checks 4 KiB table alignment, the CPU
  physical width, full-page containment in one `MEMMAP_BOOTLOADER_RECLAIMABLE`
  region, HHDM addition overflow, canonical form and 8-byte entry alignment.
  It reads one `u64` with `core::ptr::read_volatile` and creates no reference
  to page-table memory.
- `ActivePagingState::root_table_address` derives the physical root table from
  CR3. It removes the low 12 PCID or PWT/PCD bits and validates the result
  against the CPU-reported physical width. A null or out-of-range root is
  rejected.
- `kernel/src/arch/x86_64/paging/translate.rs` reuses the existing walker. It
  reports the CR3 root physical address, the HHDM offset, the kernel entry
  virtual and physical address, the HHDM CR3 root virtual and physical
  address, the leaf level, the page size, effective permissions and the number
  of levels walked over COM1.
- The diagnostic runs after memory-map and HHDM validation and before frame
  allocator initialization, while Limine still owns its bootloader-reclaimable
  memory. A translation failure is reported and boot continues.
- No page table, control register or TLB entry is changed.

K3.2-D adds live verification:

- The diagnostic translates the virtual address of the Limine framebuffer and
  reports its physical address, page size, leaf level and permissions.
- `core/test_boot.py` now requires the live walk markers, so CI fails
  if live translation regresses.
- QEMU confirms the kernel entry translation, the HHDM root translation and
  the framebuffer translation in the same boot. The framebuffer still renders
  after the walk.

K3.2 checks (met):

- Host tests cover every level, every supported page size and every rejection
  path of the walker, plus CR3 decoding, the memory-map page rule and error
  descriptions.
- QEMU reports a consistent translation for the kernel entry point, the HHDM
  root and the framebuffer. The HHDM self-translation result equals the CR3
  root physical address.
- The walk performs no write to CR0, CR3, CR4, EFER or any page-table memory.
- The framebuffer keeps rendering after the walk.

K3.2 is complete and read-only. Page-table ownership, mapping, unmapping and
page-fault handling are K3.3.

### K3.3 page-table ownership, allocation, mapping and unmapping (complete)

K3.3-A to K3.3-F are complete and QEMU-verified:

- K3.3-A and K3.3-B add the frame ownership registry, the reservation set, the
  kernel `PageTableStore` over the HHDM and its boot self-test.
- K3.3-C clones the kernel image and HHDM root entries into NOVA-owned tables
  and verifies the cloned translations.
- K3.3-D loads the cloned tree into CR3. Before the switch it translates 11
  live addresses in Limine's tree and in the clone, and it refuses to switch
  when one is missing or different. The list includes the live stack pointer,
  the stack page and the page below it, the switch routine, the serial routine,
  the HHDM base, the HHDM kernel alias and the framebuffer. Physical page zero
  is reserved, so a page table can never make CR3 read as zero. On failure the
  saved Limine CR3 is loaded again.
- K3.3-E adds TLB invalidation. `crates/memory/src/paging/tlb.rs` decides what
  a change requires; the kernel executes `invlpg`, a CR3 reload without PCID,
  or `INVLPCID` type 2 with PCID. A new mapping needs no flush, an unmap or
  protect needs a page flush before the call, and an inactive tree needs none.
- K3.3-F adds the page-fault handler. It reports CR2, the raw error code and
  one named line per bit, then halts. `crates/cpu/src/page_fault.rs` decodes
  the code and has 5 host tests. A separate `page-fault-test` ISO reads an
  unmapped canonical address and proves that CR2 and the error code match;
  the normal ISO contains no deliberate fault.
- K3.3-G closes the milestone. Full local validation passed on 2026-12-12:
  347 workspace tests, both Clippy passes, formatting, `verify`, the language
  check, and three ISO builds and boots. `PROJECT-STATUS.md` has the evidence.

Milestone complete. Next: K3.4.

Exit criteria (all met at close-out):

- Page-table tests cover mapping, unmapping, permissions and conflicts: 145
  paging tests pass.
- QEMU tests demonstrate expected page-fault handling: the controlled #PF
  build reports CR2 and every decoded error-code field.
- The kernel owns its page tables clearly, and no Limine table is changed: the
  clone copies entries; Limine's tables stay allocated and unchanged.
- Existing framebuffer mapping remains valid: the framebuffer is one of the 11
  addresses verified before and after the switch.

### K3.4 kernel virtual address-space policy, protection boundaries and heap (complete)

K3.4 is complete and QEMU-verified on 2026-12-12. It defines the kernel virtual
layout, the protection boundaries and a bootstrap heap on NOVA-owned mappings.
User address spaces remain later work.

Implemented:

- The linker script exports the image, text, rodata, data and bss boundaries
  and aligns the end of bss to a page.
- `crates/memory/src/paging/layout.rs` validates the ordered, aligned regions
  and assigns read-execute, read-only or read-write permissions. It has 11
  host tests.
- The kernel installer protects all 617 image pages with 4 KiB leaves, checks
  each region start through the walker, then maps the heap.
- The heap is a fixed 1 MiB window at `0xffff900000000000` with an unmapped
  guard page on each side. `crates/memory/src/heap.rs` is a 64-byte block
  bitmap allocator with 9 host tests for allocation, alignment, exhaustion,
  reuse and invalid release.
- The kernel allocates and zeroes 256 frames, maps them, initializes the heap
  after the CR3 switch and runs an allocation, write, release and reuse
  self-test.

Validation:

- `cargo test --workspace`: 367 passed, 0 failed. The memory crate has 236
  tests, including 156 paging tests.
- QEMU: 6 regions, 53 text pages, 10 rodata pages, 1 boot-request page, 553
  data and bss pages, 256 heap pages, both guards unmapped, heap self-test
  passed, CR3 `0x162000`, 14 owned table frames, 5 PCI devices and a rendered
  framebuffer.
- The normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- The kernel uses a documented virtual layout.
- Heap allocation and release pass host tests and a QEMU boot test.
- Protection boundaries are enforced by page permissions, not only by
  convention.
- The framebuffer fallback path still works.

Limits: permissions are verified by translation, not by a deliberate fault;
`protect` faults are not produced. The heap has an interrupt-safe lock and
closure access, but no `alloc` integration, growth or headers, so release needs
the original size. Only the heap has guard pages. Physical hardware was not
tested.

Milestone complete. Next: K4 interrupts, timers and scheduling.

## 4. Interrupts, timers and scheduling

**Status:** K4.1 ACPI MADT discovery, K4.2 APIC base groundwork, K4.3 PAT/UC mapping and register access, K4.4 local APIC timer and controlled I/O APIC routing, K4.5 general IRQ registration and dispatch, K4.6 calibrated scheduler tick and single-core scheduling, K4.7 kernel context switching, K4.8 interrupt-driven preemption, K4.9 syscall entry, K4.10 user mode, K4.11 user process model, K4.12 ELF64 loader, K4.13 syscall ABI and pointer checks, K4.14 process lifecycle and reclamation, and K4.15 isolation are complete and QEMU-verified. K4 is complete. The Phase 3 device-resource foundation is complete; Phase 4 items 1 to 4 (read-only block devices, read-only GPT validation, the bounded partition view and the storage trust-boundary hardening) are complete.
Read-only FAT12, FAT16 and FAT32 metadata validation, table entries, bounded
cluster chains, short and long directory enumeration with name-metadata
validation, read-only file-content streaming, absolute path resolution and a
read-only mount boundary with bounded file handles are implemented,
host-tested and QEMU-tested. Kernel v1 adds concurrent ring-3 timer preemption,
a PS/2 keyboard driver and a boot logging sink. At the historical `6bc1900`
completion pass, the clean candidate built from that commit passed the six-test
QEMU suite: timer preemptions, DF=1 `SYS_WRITE` outputs, FPU/SSE isolation,
process lifecycle and orphan cleanup, contained invalid live and saved-slot
frames, keyboard IRQ decoding, logging records, duplicate-vector claims and FAT
mount checks; all six GitHub Actions jobs passed in run `49692611748`. Current
candidate and CI evidence are tracked in
[EVIDENCE-INDEX](documentation/reports/EVIDENCE-INDEX.md). Earlier baseline
`2d5f922` passed run `49580153245`, and historical closeout commits passed run
`49605510010`; those runs do not cover later changes. There is no general VFS,
file syscall or write path.

Dependencies:

- Stable IDT and exception entry.
- Interrupt-controller discovery and initialization.
- Memory management for stacks and per-CPU structures.

Sequence:

1. ACPI MADT discovery and controller topology. Complete in K4.1.
2. Local APIC and I/O APIC support where required. Base and window validation is complete in K4.2; uncacheable mapping and register reads are complete in K4.3.
3. Timer source selection and interrupt delivery. Complete in K4.4.
4. IRQ registration and acknowledgement. Complete in K4.5.
5. Single-core scheduler and kernel threads. Complete in K4.6.
6. Context switching, preemption, syscall entry, user mode, ELF64 loading, a
   syscall ABI, process lifecycle, reclamation and isolation. Complete in K4.7
   through K4.15. Concurrent two-process ring-3 timer preemption is implemented
   locally on top of K4. K4 is complete. Phase 3 is closed. Phase 4 items 1 to 4
   are complete, Phase 5 read-only FAT layers are complete through path
   resolution, and a read-only mount boundary is implemented locally.
7. SMP only after per-CPU state and synchronization are designed.

Keep IF disabled until all required interrupt gates and controller paths are installed and tested.

### K4.1 ACPI MADT discovery and controller topology (complete)

K4.1 is complete and QEMU-verified on 2026-12-12.

Implemented:

- The Limine RSDP request returns the RSDP as an HHDM virtual address at base
  revision 6. The kernel derives the physical address and checks it.
- `nova-acpi` validates the RSDP checksum, walks the RSDT or XSDT, and parses
  the MADT. It has 20 host tests.
- Every ACPI page must be in ACPI reclaimable, ACPI NVS or reserved-mapped
  memory, and must be mapped directly in the HHDM through the live page tables.
- The MADT parser reads the local APIC base, processor entries, I/O APIC
  entries, interrupt source overrides and x2APIC entries. NMI and ARM entries
  are skipped.
- The kernel reports the topology and keeps interrupts disabled. It writes no
  controller register.

Validation:

- QEMU: RSDP revision 2, XSDT with 6 tables, 120-byte MADT, local APIC base
  `0xfee00000`, 1 local APIC, 1 I/O APIC at `0xfec00000`, 5 interrupt source
  overrides and the legacy 8259 flag.
- `cargo test --workspace`: 387 passed, 0 failed. The new ACPI crate has 20
  tests.
- The normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- The RSDP and root table are validated, not trusted.
- The MADT describes the controller topology.
- No controller register is read or written and no interrupt is enabled.
- The boot harness requires the ACPI topology markers.

Limits: no APIC programming, no IRQ routing, no timer, no DSDT/FADT/MCFG or
ACPI namespace parsing, 64 KiB table copies and fixed entry capacities.
Physical hardware was not tested.

Milestone complete. K4.2 APIC groundwork and K4.3 register access followed.

### K4.2 local APIC and I/O APIC groundwork (complete)

K4.2 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `nova-apic` defines the APIC base MSR, x2APIC MSR numbers, local and I/O
  APIC register offsets, version decoders and one-page MMIO window validation.
  It has 12 host tests.
- The kernel reads CPUID, reads `IA32_APIC_BASE`, compares it with the MADT
  local APIC address and validates every I/O APIC window.
- No APIC MMIO page is mapped and no controller register is touched.

Validation:

- QEMU: CPUID APIC support is present, x2APIC is not reported, and
  `IA32_APIC_BASE` is `0xfee00900` with the bootstrap and enabled bits set.
- Local APIC window `0xfee00000`; I/O APIC window `0xfec00000` with GSI base 0.
- `cargo test --workspace`: 399 passed, 0 failed. The APIC crate has 12 tests.
- Normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- APIC base and register formats are host-tested.
- The MADT and base MSR agree.
- Every APIC window validates.
- Interrupts remain disabled.

Limits: register access waits for PAT/UC mapping. No IRQ routing, timer or
x2APIC MSR path exists. Physical hardware was not tested.

Milestone complete.

### K4.3 PAT/UC mapping and APIC register access (complete)

K4.3 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `nova-cpu` decodes the eight 8-bit `IA32_PAT` entries, replaces one entry and
  rejects reserved values. It has 7 host tests.
- `nova-memory` adds `PageCacheMode::Uncacheable` and
  `map_with_cache_mode`. A UC 4 KiB leaf sets the PAT bit and clears PWT and
  PCD, so it selects PAT entry 4.
- Early boot sets PAT entry 4 to UC, keeps every other entry and runs
  `wbinvd`. It reads the entry back before any device page is mapped.
- The kernel maps the local APIC at `0xffffa00000000000` and up to 32 I/O
  APICs after it. All pages are 4 KiB, writable, non-executable and UC. Guard
  pages below and above the 33-page window must stay unmapped.
- The mapping is added to the NOVA-owned tree before the CR3 switch. Every
  window checks its physical address, PAT bit, cache bits and permissions.
- After the switch, the kernel reads local APIC ID, version, spurious vector
  and task priority. It reads I/O APIC ID and version through `IOREGSEL` and
  `IOWIN`. IDs must match the MADT.

Validation:

- QEMU PAT changed from `0x10500070406` to `0x10000070406`; entry 4 changed
  from WP to UC.
- Local APIC ID 0, version `0x14`, 5 LVT entries, spurious vector `0xff` and
  task priority class 0.
- One I/O APIC at `0xfec00000`: ID 0, version `0x20`, 24 redirection entries.
- `cargo test --workspace`: 410 passed, 0 failed. The APIC crate has 14 tests.
- Normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- Entry 4 is UC and read back successfully.
- Every APIC page is UC with its expected physical address and permissions.
- Guard pages are unmapped.
- Controller registers are read and checked against the MADT.
- Interrupts remain disabled.

Limits: no interrupt or timer register is written, no IRQ is routed and no
x2APIC path exists. Physical hardware was not tested.

Milestone complete.

### K4.4 local APIC timer and controlled I/O APIC routing (complete)

K4.4 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `nova-time` holds the PIT divisor model and 5 host tests. `nova-apic` adds
  I/O APIC redirection and local timer LVT encoders and now has 16 tests.
- The IDT gains timer `0x50`, I/O APIC `0x51` and spurious `0xff` interrupt
  gates. A shared entry frame saves every general-purpose register, calls a
  Rust dispatcher and returns with `iretq`.
- The kernel masks both 8259 PICs, every local APIC LVT source and every I/O
  APIC redirection entry before it enables any route.
- The local APIC timer runs periodically at vector `0x50`, divide by 16 and an
  initial count of 1,000,000.
- ISA IRQ0 from the 100 Hz PIT is routed through GSI 2, redirection index 2, to
  vector `0x51` and local APIC ID 0.
- Both handlers send a local APIC EOI. A bounded TSC wait requires three timer
  ticks and two PIT interrupts.
- The test then masks both sources, stops the PIT and disables interrupts.

Validation:

- QEMU: local APIC timer 3 ticks, I/O APIC 10 interrupts, spurious 0, test
  passed.
- `cargo test --workspace`: 417 passed, 0 failed.
- Normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- Real interrupt gates deliver both vectors to Rust handlers.
- Both handlers reach local APIC EOI.
- All other sources are masked before interrupts are enabled.
- The test fails on a missing interrupt after a bounded timeout.
- Interrupts are disabled after the test.

Limits: no general IRQ registration, no calibrated timer, no scheduler tick,
no SMP and no physical-hardware test.

Milestone complete. K4.5 general IRQ registration followed.

### K4.5 general IRQ registration and dispatch (complete)

K4.5 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `nova-irq` is a `no_std` registry with one atomic handler slot per IDT
  vector and 13 host tests. It rejects exception vectors `0x00` to `0x1f`, the
  spurious vector `0xff` and duplicate registrations.
- The kernel registers the local APIC timer handler at `0x50` and the PIT
  handler at `0x51`. Dispatch goes through the registry instead of a hard-coded
  match.
- The kernel owns local APIC EOI. It acknowledges a handled or unhandled device
  vector after dispatch. A spurious vector gets no EOI.
- Boot checks prove the registry rules before interrupts are enabled. After the
  bounded delivery test, the registry dispatch counters must equal the handler
  counters.
- The boot harness requires the registration and dispatch markers.

Validation:

- QEMU: 2 registered vectors, registration checks passed, timer 3 dispatches,
  I/O APIC 10 dispatches, spurious 0, unhandled 0, dispatch checks passed.
- `cargo test --workspace`: 430 passed, 0 failed. The IRQ crate has 13 tests.
- Normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- A device vector can be registered, removed and reused.
- Reserved and duplicate registrations are rejected without changing an
  existing route.
- Registered handlers run through the shared interrupt frame.
- The kernel acknowledges the controller in one place.
- Registry dispatch counters match the handlers in the boot test.

Limits: one handler per vector, no shared lines, no driver users, no calibrated
scheduler tick, no SMP and no physical-hardware test.

Milestone complete. K4.6 calibrated timer and scheduling followed.

### K4.6 calibrated timer and single-core scheduling (complete)

K4.6 is complete and QEMU-verified on 2026-12-12.

Implemented:

- The local APIC timer is calibrated at boot against the PIT and the timestamp
  counter. QEMU measured a 3.0966 GHz TSC and a 62.84 MHz APIC timer, so one
  100 Hz tick needs 628,418 counts.
- A failed calibration is reported and uses a 625-count fallback. The tick
  still needs a working timer gate.
- `nova-sched` is a host-tested round-robin policy with identifier 0 reserved
  for idle, per-task stack tops, states, selection slices and tick counters.
  It has 16 tests.
- `kernel/src/sched.rs` creates three kernel task records with 16 KiB reserved
  stacks, runs a deterministic round-robin test and a timed tick window.
- The timed window requires five real ticks, the expected task order and an
  observed rate between 50 Hz and 200 Hz. QEMU reported 98 Hz.
- The tick is stopped and interrupts are disabled after the test.

Validation:

- QEMU: calibration 628,418 counts per tick, policy order `B C A B C`, five
  ticks at 98 Hz, scheduler self-test passed.
- `cargo test --workspace`: 453 passed, 0 failed. `nova-sched` has 16 tests and
  `nova-time` has 12.
- Normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- The tick interval comes from a measured clock, not a fixed guess.
- The measured rate is within the accepted boot-test range.
- The scheduler selects ready tasks in round-robin order.
- A finished task is skipped.
- The boot test fails on a missing tick, a wrong order or a wrong rate.

Limits: no context switch or preemption, no idle loop, the tick stops after the
test, no SMP and no physical-hardware test.

Milestone complete. Next: context switching and syscall entry.

### K4.7 kernel context switching (complete)

K4.7 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `kernel/src/arch/x86_64/context.rs` holds a saved stack pointer, saves
  `rbp`, `rbx` and `r12` to `r15`, loads the next stack and returns into the
  saved stream.
- A new task starts from a 64-byte initial frame on its reserved stack. The
  entry stack is `8 mod 16`, as the System V ABI expects.
- `nova_sched::initial_stack_pointer` computes the frame pointer and has three
  new host tests for alignment and size. The crate now has 19 tests.
- Two tasks alternate through the round-robin policy and return to the boot
  context. The boot code requires entry order `A B A B` and four switches.
- A wrong selection logs the reason and fails the test.

Validation:

- QEMU: `[SCHED] Switch order: A B A B`, four switches, switch test passed,
  then five timer ticks at 97 Hz.
- `cargo test --workspace`: 456 passed, 0 failed.
- Normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- The two tasks enter in the expected order.
- Registers and stack pointers survive each switch.
- The boot context resumes and checks the result.
- A wrong selection fails the boot test.

Limits: cooperative switch only, no preemption or idle loop, no user mode, one
processor, no physical-hardware test.

Milestone complete. Next: syscall entry.

### K4.8 interrupt-driven preemption (complete)

K4.8 is complete and QEMU-verified on 2026-12-12.

Implemented:

- The timer handler now acknowledges the local APIC, then calls
  `sched::preempt(selected)`. The switch runs inside the interrupt handler on
  the interrupted task's stack.
- A resumed task returns through its saved handler frame and `iretq`, so it
  continues at the interrupted instruction.
- Dispatch skips its own end-of-interrupt for the timer vector, because the
  timer handler owns it.
- The resume path updates the current context pointer so the next tick switches
  from the right task.
- Two tasks run counter loops with interrupts enabled. After eight switches the
  next tick returns to the boot context.
- A one-second guard stops a task that makes no progress.

Validation:

- QEMU: `[SCHED] Preemption order: B A B A B A B A`, eight preemptions, both
  loop counters advanced, preemption test passed, then five timer ticks at
  99 Hz.
- `cargo test --workspace`: 456 passed, 0 failed.
- Normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- Timer interrupts switch tasks without a task call.
- Both tasks make progress between switches.
- The task resumes at the interrupted instruction after `iretq`.
- Preemption turns off after the test and the tick window still passes.

Limits: two tasks only, one processor, no syscall entry or user mode, no
floating-point state, no physical-hardware test.

Milestone complete. Next: syscall entry.

### K4.9 syscall entry (complete)

K4.9 is complete and QEMU-verified on 2026-12-12.

Implemented:

- An `int 0x80` interrupt gate, a dedicated assembly stub and a Rust handler.
  The number is in `rax`, arguments in `rdi`, `rsi` and `rdx`, result in
  `rax`.
- `crates/syscall` holds the call numbers and a host-tested dispatch table:
  ping, add and version. An unknown number returns `u64::MAX`.
- The kernel counts calls, errors and the last result.
- Direct calls run from boot code. The preemption task loops also call `SYS_ADD`
  every 256 iterations, so the path is tested under timer preemption.

Validation:

- QEMU: ping `0x41564f4e`, add 42, version `0x409`, one rejected number, 4
  direct calls and 1952 calls under preemption.
- `cargo test --workspace`: 464 passed, 0 failed. `nova-syscall` has 8 tests.
- Normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- A gate call reaches the Rust handler with the correct arguments.
- Valid calls return the expected results.
- An unknown number returns the error value and increments the error count.
- Calls work while timer preemption is active.

Limits: ring 0 only, no user mode, no pointer validation, three calls, one
processor, no physical-hardware test.

Milestone complete. Next: user mode.

### K4.10 user mode (complete)

K4.10 is complete and QEMU-verified on 2026-12-12.

Implemented:

- Ring-3 code and data segments in the GDT. The syscall gate now has DPL 3, so
  ring-3 code can execute `int 0x80`.
- Two allocated frames are mapped before the CR3 switch. The code page at
  `0x6000000000` is user writable and executable; the stack page follows it and
  is user writable with no execute.
- The layout check verifies both user mappings and their permissions.
- A small user program is copied into the code page and entered with `iretq`.
  It checks `SYS_PING` and `SYS_ADD`, then calls `SYS_EXIT` with code 7.
- The kernel intercepts `SYS_EXIT`, stores the exit code and switches to the
  saved boot context.

Validation:

- QEMU: user window mapped, `[USER] Exit code: 7`, ring-3 test passed, then the
  switch, preemption and tick tests pass.
- `cargo test --workspace`: 466 passed, 0 failed. `nova-cpu` has 33 tests and
  `nova-syscall` has 9.
- Normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- User code runs with CPL 3.
- Two syscalls return the expected results to user mode.
- A syscall returns from ring 0 to ring 3 with `iretq`.
- `SYS_EXIT` returns control to the kernel and the exit code is correct.

Limits: one fixed program, no loader, no per-process page table, code page is
writable, no pointer validation, one processor, no physical-hardware test.

Milestone complete. Next: a user process model.

### K4.11 user process model (complete)

K4.11 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `kernel/src/arch/x86_64/process.rs` builds a private page-table root. It
  copies the kernel and HHDM root entries from the active tree and builds one
  low-half chain for the user code and stack pages.
- The user pages use the same virtual addresses as K4.10 but their own frames:
  code at `0x6000000000`, stack at `0x6000001000`.
- `process::enter` saves the kernel CR3, keeps the PCID bits and loads the
  process root. The syscall exit path restores the kernel root.
- `nova-sched` records a task kind. The process test adds task D with
  `add_user`, starts it, runs ring-3 code and marks it finished on exit.
- The process checks the shared root entries, both user leaves and the stack
  NX bit before it runs.

Validation:

- QEMU: address space root `0x178000`, private code frame `0x17c000` and stack
  frame `0x17d000`; CR3 `0x164000` to `0x178000`; exit code 7; task D finished;
  kernel root active again; process test passed.
- `cargo test --workspace`: 469 passed, 0 failed. `nova-sched` has 22 tests.
- Normal, exception and page-fault builds and boots pass.

Exit criteria (all met):

- The process has its own page-table root.
- Kernel and HHDM mappings stay reachable after the switch.
- The user task is a scheduler record with kind `User`.
- The exit path returns to the kernel root and the boot context.
- The mapping, exit code and task state all pass their checks.

Limits: one hand-built process, no loader, no teardown or frame release, code
page writable, kernel shared with the process, one processor, no
physical-hardware test.

Milestone complete. K4.12 followed.

### K4.12 validated ELF64 loader (complete)

K4.12 is complete and QEMU-verified on 2026-12-12.

Implemented:

- New host-testable `nova-elf` crate. It validates ELF magic, class, encoding,
  identification and header version, `ET_EXEC`, x86-64, header and
  program-header sizes, the table bounds and every `PT_LOAD` segment with
  checked arithmetic.
- It rejects a bad file range, `p_memsz < p_filesz`, a non-power-of-two or
  misaligned segment, a noncanonical or out-of-window address, a kernel-range
  address, write-plus-execute flags, overlapping pages, a missing executable
  segment, a bad entry point, `PT_INTERP` and `PT_DYNAMIC`.
- `kernel/src/arch/x86_64/loader.rs` maps each page into a process space,
  copies the file bytes, relies on the zeroed frame for the remainder, creates
  a 16 KiB non-executable stack and checks the entry page.
- The user window is 64 MiB at `0x6000000000`; the stack occupies its last four
  pages and starts 16-byte aligned.
- The images come from an explicit in-memory `&[u8]`. They are test data, not
  filesystem support.

Validation:

- `nova-elf`: 32 tests for valid and malformed images, including truncation,
  overflow, alignment, kernel ranges, permissions, entry point and overlap.
- QEMU: four ELF images loaded at four virtual bases, one segment and five
  pages each, then executed. The boot harness requires the loader marker.
- Malformed and oversized images are rejected with no remaining frames.

Limits: static `ET_EXEC` only, one load view, no dynamic linker, no
interpreter, no filesystem source, one processor.

Milestone complete. K4.13 followed.

### K4.13 secure syscall interface (complete)

K4.13 is complete and QEMU-verified on 2026-12-12.

Implemented:

- Documented ABI: number in `rax`, arguments in `rdi`, `rsi` and `rdx`, result
  in `rax`, `int 0x80`, callee-saved registers preserved, ABI version `0x040d`.
- Six calls: ping, add, version, exit, get-PID and serial write.
- Five distinct high-value errors: invalid number, invalid pointer, invalid
  argument, invalid process state and permission. `is_error` classifies them.
- `AddressSpace::validate_user_range` walks every page and requires user access
  and, for writes, the writable bit. `copy_from_user` copies through the HHDM.
- `SYS_WRITE` rejects kernel pointers, noncanonical pointers, zero length and a
  buffer that crosses into an unmapped page. It writes at most 256 bytes.
- Unknown numbers return `ERROR_INVALID` without a kernel panic.

Validation:

- Ring-3 program A calls get-PID, four rejected write requests, an unknown
  number and one valid write of a read-only code-page buffer.
- QEMU prints `NOVA-ELF-A` from ring 3 and the ABI version `0x40d`.
- `nova-syscall`: 9 host tests. Full workspace: 522 tests pass.

Limits at this K4.13 milestone (later ABI `0x0410` added checked copy-out for
surface, keyboard and information calls): no copy-out syscall, no terminal
object, no signals, no errno table, no per-process privileges, one processor.

Milestone complete. K4.14 followed.

### K4.14 process lifecycle and resource reclamation (complete)

K4.14 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `nova-process` owns a fixed process table, monotonic PIDs and the states
  `Created`, `Ready`, `Running`, `Exited`, `Faulted` and `Empty`. It rejects
  invalid transitions, a second destroy and destruction of a running process.
  It has 20 host tests.
- The kernel joins one process record, one ELF image and one address space.
  Partial create, load and mapping failures release the record and every frame.
- `AddressSpace` now maps, queries, protects, unmaps and destroys user pages.
  It owns root and intermediate table frames separately from data frames.
  Shared kernel and HHDM frames are never in the owned lists.
- `destroy` refuses an active root, releases owned frames, clears the record and
  reports the released count. The kernel root is restored before teardown.
- Four processes are created and run with separate roots, stacks and PIDs. A
  malformed image and an oversized partial load are rejected.
- A temporary space exercises map, protect, unmap and destroy.

Validation:

- QEMU: four processes at `0x6000000000`, `0x6001000000`, `0x6002000000` and
  `0x6003000000`; each released 10 frames (5 data and 5 table).
- Allocator count stayed at 279 before and after the process tests.
- Three further create, run and destroy cycles each returned to 279 frames.
- QEMU: process A exited with 7; process B faulted; the kernel continued.

Limits at K4: four slots, 128 data frames per space, one process at a time, no
signals, no frame sharing or reference counts. Later kernel work adds bounded
`SYS_SPAWN`/`SYS_WAIT`/`SYS_YIELD`, per-task x87/SSE context and allocator
failure tests; see
[kernel completion report](documentation/reports/KERNEL-COMPLETION-REPORT.md).

Milestone complete. K4.15 followed.

### K4.15 isolation, protection and failure handling (complete)

K4.15 is complete and QEMU-verified on 2026-12-12.

Implemented and verified:

- Private code frames differ between processes; a process base is unmapped in
  another process. A ring-3 read of that base faults with error `0x4`.
- Two ring-3 processes attempt to write another live process's base. Both
  writes fault with error `0x6`; neither target frame changes.
- A ring-3 read of the kernel image faults with error `0x5`; the kernel mapping
  is supervisor-only in every process.
- ELF write-plus-execute segments are rejected. Code pages are read-only and
  executable; stack and data pages are non-executable.
- A ring-3 write to a code page faults with error `0x7`.
- A ring-3 `UD2` raises vector 6 and terminates only that process.
- A ring-3 call to a byte on the non-executable stack faults with error `0x15`.
- A fault from ring 3 with a live process records the vector, error, CR2 and
  RIP, marks the process `Faulted` and returns to the kernel context. A fault
  from ring 0 keeps the fatal path.
- The exit/fault path restores the kernel root and flushes all TLB contexts.
- Scheduler state is checked after every run; finished tasks are not selected
  and destroyed spaces are not active.
- Three repeated lifecycles do not change the allocator count.

Validation:

- QEMU: read, write, kernel, code-write, invalid-opcode and NX-stack checks
  passed, then the normal process, switch, preemption and tick tests
  continued.
- Normal, exception and page-fault QEMU boots pass.
- Workspace: 522 tests, 0 failed. Host and freestanding Clippy pass with
  `-D warnings`.

Limits at K4.15 close-out: one processor, sequential user execution, no KPTI, no
concurrent process isolation test, no SMP, no physical-hardware test. Local
Kernel v1 work adds concurrent ring-3 preemption as described above.

K4 is complete. The historical close-out record was removed from the current
documentation by owner decision on 2026-12-20 and remains in Git history;
current kernel status is in
[documentation/reports/KERNEL-COMPLETION-REPORT.md](documentation/reports/KERNEL-COMPLETION-REPORT.md).

## 5. ACPI and PCI device discovery

**Status:** D3.1 through D3.6 are implemented and QEMU-verified. Phase 3 closed on 2026-12-13 after local revalidation. This covers validated ACPI tables, ECAM reads, BAR resources, one matched driver, one MSI, constrained DMA and read-only ATA PIO. It does not cover the ACPI namespace, a general driver model, IOMMU isolation, writable storage or a filesystem.

Verified:

- ACPI RSDP revision 2 is validated, the XSDT is walked, and the MADT reports 1 local APIC, 1 I/O APIC and 5 interrupt source overrides in QEMU.
- D3.1 validates the FADT, the MCFG and the DSDT. QEMU reports a 244-byte FADT at revision 3, a 8428-byte DSDT, and one ECAM region for segment 0, buses 0 through 255 at `0xe0000000`.
- D3.2 maps one 1 MiB ECAM bus window at a time as read-only uncacheable memory, remaps it in place for each bus, and reads configuration space through it. QEMU: 256 buses, 8209 reads and 5 devices found; all 5 match legacy enumeration.
- D3.3 decodes I/O, 32-bit and 64-bit BARs, probes sizes with a saved and verified restore, and claims non-overlapping resources. Unknown and invalid sizes are rejected and never enter the table. QEMU: SATA and SMBus BARs validated, 3 resources claimed, display BAR skipped, no BAR mapped.
- D3.4 matches QEMU `edu` through a fixed driver registry, maps its BAR, verifies ID and liveness, enables MSI vector `0x60`, acknowledges one interrupt and cleans up. D3.5 adds a validated 4 KiB DMA round trip. D3.6 is built only in the dedicated block-test feature: ordinary boot has no ATA module or call, while the test reads three sectors from a disposable i440fx disk.
- PCI Configuration Mechanism #1 reads configuration space through ports 0xCF8 and 0xCFC.
- Buses 0 through 255, devices 0 through 31 and multifunction functions 0 through 7 are enumerated.
- Vendor, device, revision, class, subclass and programming interface are reported.
- QEMU reports 5 PCI devices in the boot test.
- The `nova-acpi` crate has 47 host tests; `nova-drivers` has 60 host tests across BAR, framework, DMA and ATA; `nova-storage` has 91: 13 block, 43 GPT, 21 partition and 12 generic-range tests, plus two compile-fail doctests.
- Workspace tests: 704 passed (the kernel is excluded from the host run).

Not implemented:

- The ACPI namespace (AML). The DSDT is validated and not interpreted.
- General resource assignment and a general driver model. One QEMU device is matched and initialized.
- IOMMU isolation. DMA addresses are physical and the device is not confined.
- At Phase 3 close-out: writable storage, partition mounting or a filesystem. ATA is read-only and exists only in the block-test menu entry. The partition view itself reads blocks and mounts nothing; later Phase 4 and Kernel v1 added read-only FAT layers and a bounded read-only mount boundary above it, but still no writable filesystem or general VFS.

Next work:

1. Read-only FAT validation on disposable images through the bounded partition view.
2. A general platform and driver model before any physical-device enablement.

Exit criteria:

- QEMU inventory matches configured virtual devices.
- Unknown devices are reported safely.
- BAR information is validated and not blindly reallocated.

### D3.1 ACPI table foundation (complete)

D3.1 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `nova-acpi::table::Table` is one validated table view with checked
  little-endian field reads.
- The FADT parser decodes the DSDT address, the SCI interrupt and the general
  flags. It reads the 64-bit `X_DSDT` field only when the revision and the
  length define it, and it rejects a truncated extended table.
- The MCFG parser validates every ECAM allocation entry: zero, unaligned and
  wrapping bases, bus order, non-zero reserved fields, partial entries,
  overlapping regions and the 16-region capacity. It computes checked
  configuration offsets for a segment, bus, device, function and register.
- The DSDT parser validates the header, the length and the checksum. The kernel
  streams the checksum through the HHDM after checking every page, so a large
  table is not copied.
- ECAM bases are checked against the physical address width and must lie in
  reserved memory.
- The kernel reports every result and continues boot; only the MADT is required
  for the APIC path.

Evidence:

- 45 ACPI crate tests pass, 25 of them new.
- QEMU q35: FADT 244 bytes at revision 3, DSDT at `0x1f77a000` with 8428 bytes,
  MCFG with one region for segment 0, buses 0 through 255 at `0xe0000000`.
- Normal, exception and page-fault builds and boots pass. The boot harness
  requires the FADT, MCFG, DSDT and AML-boundary markers.

Limits: D3.1 itself adds no ECAM access (D3.2 does), no AML interpreter, no
SSDT, no power-management registers, and no physical-hardware test. The MCFG
keeps at most 16 regions and the DSDT path accepts at most 1 MiB. The record is
[documentation/acpi/ACPI-TABLES.md](documentation/acpi/ACPI-TABLES.md).

Milestone complete.

### D3.2 PCI Express ECAM (complete)

D3.2 is complete and QEMU-verified on 2026-12-12.

Implemented:

- The validated MCFG supplies the segment, starting bus, ending bus and base.
- One 1 MiB bus window is mapped at `0xffffb00000000000` between unmapped guard
  pages, read-only and uncacheable through PAT. The complete aperture is never
  mapped.
- Every one of the 256 pages is checked against the physical address width and
  the reserved-memory map before the first mapping.
- Later buses remap the existing 4 KiB leaves in place and invalidate each page;
  the page-table structure is reused instead of rebuilt per bus.
- Reads use aligned 32-bit volatile loads. Device, function and register bounds
  and the full configuration offset are checked.
- ECAM and legacy PCI share `scan_bus`, so both paths apply identical identity
  and multifunction rules.
- The window is unmapped after the probe and both guard pages are checked to be
  absent. Legacy access remains the fallback.
- No configuration write, BAR access, bus-master enable, resource allocation,
  device initialization or DMA is performed.

Evidence:

- `nova-acpi` has 47 host tests, including ECAM address calculation,
  starting-bus offsets, multiple segments and regions, boundaries, overflow and
  invalid region selection. `nova-memory` covers the in-place 4 KiB remap.
- QEMU q35: 1 region, segment 0, buses 0 through 255 at `0xe0000000`; 256 buses
  scanned, 8209 configuration reads, 5 devices found.
- ECAM and legacy enumeration both report the same 5 devices: 5 matched, 0
  mismatched, 0 only in legacy, 0 only in ECAM.
- Normal, exception and page-fault builds and boots pass. The boot harness
  requires the ECAM probe, mapping, read, discovery, cleanup and comparison
  markers.

Limits: read-only configuration access only; no BAR probe or resize, no
configuration writes, no resource allocation, no bus mastering, no DMA and no
driver claim. One window is mapped at a time, the MCFG keeps at most 16 regions,
and QEMU only; no physical hardware was tested. The record is
[documentation/hardware/PCI-ECAM.md](documentation/hardware/PCI-ECAM.md).

Milestone complete.

### D3.3 BAR validation and resource ownership (complete)

D3.3 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `nova-drivers` owns the vendor-neutral PCI core, so BAR logic has host tests.
- I/O, 32-bit memory and 64-bit memory BARs are decoded. Reserved encodings,
  missing 64-bit upper halves and BAR pairs are handled explicitly.
- BAR sizes are probed only after saving the command register and all six BARs,
  clearing decode and bus-master bits, and verifying the safe state. Every BAR
  and the command register are restored and read back. A failed restore halts
  boot rather than leaving a device modified.
- The active display device is skipped because the firmware framebuffer is in
  use. The complete device is left untouched.
- A fixed resource table checks size alignment, overflow, I/O-space bounds and
  overlaps. I/O and memory are separate address spaces.
- Memory BAR pages may not overlap usable RAM, ACPI memory, bootloader memory,
  the kernel image or the framebuffer. An unlisted page is accepted as a PCI
  MMIO hole. Ranges over 64 MiB are not validated.
- No BAR is mapped, reassigned, initialized or attached to a driver.

Evidence:

- QEMU q35: 2 devices probed; SATA BAR4 I/O `0x6040` size 32, SATA BAR5 memory
  `0x81010000` size 4096, SMBus BAR4 I/O `0x6000` size 64. 3 resources claimed,
  0 rejected. The display BAR was skipped.
- D3.3 added 22 `nova-drivers` host tests; the crate now has 59. 47 `nova-acpi` tests pass.
- Normal, exception and page-fault builds and boots pass. The boot harness
  requires the BAR probe, claim, and unmapped-resource markers.

Limits: type-0 headers only; legacy configuration writes only; no BAR mapping,
resource assignment, device initialization, driver, interrupt or DMA. BAR
sizes are unknown when a mask is invalid. QEMU only; no physical hardware was
tested. The record is
[documentation/hardware/PCI-RESOURCES.md](documentation/hardware/PCI-RESOURCES.md).

Milestone complete. D3.4 followed.

### D3.4 driver matching, MSI and resource handoff (complete)

D3.4 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `nova-drivers::framework` is a fixed-capacity descriptor registry. It rejects
  empty names, empty matches and duplicate names. Matching uses vendor, device
  and class fields.
- The kernel matches the QEMU `edu` device and hands it the claimed BAR0
  resource. The BAR is mapped read/write uncacheable only for the bounded test,
  with unmapped guard pages and checked PAT, permission, NX and page-size bits.
- The MSI capability parser bounds the list walk, checks the status capability
  bit, rejects loops and out-of-range fields, and saves address, data and
  control fields. Vector `0x60` uses a dedicated IDT stub and the existing
  `nova-irq` registry. The handler reads the device interrupt status and
  acknowledges it at `0x64`.
- Cleanup masks MSI, restores the capability, clears the gate and unmaps the
  BAR. A restore failure forces the enable bit clear; if that also fails, the
  mapping and handler are retained rather than unmapped under an active device.
- Failure leaves the device detected but not functional; the kernel continues
  boot and the test markers fail.

Evidence:

- QEMU: `edu` ID `0x10000ed`, liveness `0x5a5aa5a5`, MSI vector `0x60`, one
  interrupt with status `0x1`, probe passed and cleanup complete.
- `nova-drivers` framework and MSI tests pass. QEMU driver boot passes.

Limits: one device, one descriptor, MSI only, no MSI-X, INTx fallback, unload,
reset or power management, and no general driver claim. QEMU only. The record is
[documentation/hardware/DEVICE-DRIVERS.md](documentation/hardware/DEVICE-DRIVERS.md).

Milestone complete. D3.5 followed.

### D3.5 constrained DMA policy (complete)

D3.5 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `nova-drivers::dma` validates a physical range against an inclusive address
  limit, a maximum transfer, start and length alignment, a null address, zero
  length, capacity and overflow. Host tests cover each rejection.
- The kernel allocates one page, validates it below 4 GiB, writes a known
  pattern through the HHDM and performs 4096-byte RAM-to-device and
  device-to-RAM transfers. The CPU buffer is cleared between transfers.
- Bus mastering is first placed in a verified masked state, enabled only for
  the transfers and restored to the saved command value. A failed restore
  halts.
- Completion is polled with a bounded TSC timeout. A timeout halts without
  freeing the buffer. The frame is released only after completion and bus-master
  cleanup.

Evidence:

- QEMU: buffer at `0x178000`, both transfers passed, 4096-byte round trip
  verified, bus-master state restored and frame released.
- DMA validation tests pass. QEMU DMA boot passes.

Limits: one 4 KiB buffer, one device, polling completion, no IOMMU and no
isolation claim. QEMU only. The record is
[documentation/hardware/DEVICE-DRIVERS.md](documentation/hardware/DEVICE-DRIVERS.md).

Milestone complete. D3.6 followed.

### D3.6 read-only block device (complete)

D3.6 is complete and QEMU-verified on 2026-12-12.

Implemented:

- `nova-drivers::ata` parses ATA IDENTIFY, validates the ATA signature, reports
  capacity and model, and validates every read against capacity, a 128-sector
  limit, zero length and overflow.
- The transport now implements the generic `nova-storage::BlockDevice` contract.
  Bounds, buffer size and alignment are checked by `BlockReader` before the ATA
  read is issued; the ATA layer repeats its own LBA and count checks.
- The kernel uses the legacy primary channel on i440fx with IDENTIFY (0xEC) and
  READ SECTOR (0x20), LBA28, one 512-byte sector per request and polling. There
  is no write command in the module.
- The boot harness creates a disposable 1 MiB raw image with known first,
  middle and last sectors, checks the serial FNV-1a checksums, checks capacity,
  and requires the image SHA-256 to be unchanged. The image is deleted after
  the test.

Evidence:

- QEMU: `QEMU HARDDISK`, 2048 sectors, generic reader active, first/middle/last
  checksums matched, out-of-range and empty requests rejected, read-only test
  complete, image hash unchanged.
- `nova-storage` has 159 host tests: 13 block, 43 GPT, 21 partition, 12
  generic-range and 67 FAT, plus three compile-fail doctests. `nova-filesystem`
  adds 23 FAT table and chain tests. ATA parser and request tests pass. QEMU
  block boot passes, validates the disposable 40 MiB GPT, reads `NOVA-DATA`
  through its bounded partition view, validates the FAT12, FAT16 and FAT32
  volumes, and reads their FAT entries and bounded chains.

Limits: one primary master, LBA28, one sector per command, polling, no device
error injection, no partition mount, no directory or file access and no
writes. QEMU only. The record is
[documentation/hardware/DEVICE-DRIVERS.md](documentation/hardware/DEVICE-DRIVERS.md)
and
[documentation/filesystems/FAT-TABLE-AND-CHAINS.md](documentation/filesystems/FAT-TABLE-AND-CHAINS.md).

Milestone complete and QEMU-verified. Phase 3 closed on 2026-12-13. Physical
hardware is not verified.

## 6. Driver framework

**Status:** Minimal framework, one QEMU device; PS/2 keyboard driver uses its own route.

Implemented for one QEMU device:

- Fixed descriptor registration and vendor/device/class matching.
- One claimed BAR mapped with checked attributes and guard pages.
- One MSI route through the existing IRQ registry.
- A constrained DMA range validator and one real 4 KiB transfer.
- Controlled failure and cleanup paths.

Kernel v1 adds a separate PS/2 keyboard driver over the i8042
controller. It initializes the controller, claims dedicated vector `0x61` with a
concrete IDT stub and IRQ registry entry, routes ISA IRQ1 through I/O APIC GSI1,
and decodes scan-code set 1 through `nova-input` into a bounded key queue. It
does not use the descriptor framework or a general device-resource allocation
model.

Still missing:

- A general resource manager and ownership transfer between drivers.
- Probe, bind, unload and recovery hooks.
- MSI-X, INTx fallback and shared interrupts.
- IOMMU or equivalent DMA isolation.
- Reset, power management and capability reporting.

New drivers should normally be written in Rust. Existing C or C++ code may be integrated only when there is a clear technical, licensing and maintenance case.

## 7. Graphics and GPU

**Status:** Partial. Firmware framebuffer rendering is implemented; native GPU support is not.

Sequence:

1. Preserve the Limine framebuffer as a fallback.
2. Establish stable memory mapping and PCI discovery.
3. Build vendor-neutral device and display abstractions.
4. Research NVIDIA first, without assuming Linux driver code is directly reusable.
5. Evaluate AMD and Intel through the same architecture.
6. Prototype GPU initialization only after resource, DMA, interrupt and firmware foundations exist.
7. Add memory management, command submission, synchronization and a graphics API backend.

No GPU reset, firmware loading or register programming should be attempted during basic PCI identification.

## 8. Storage and filesystems

**Status:** Read-only block-device foundation, read-only GPT validation, a
bounded read-only partition view, the storage trust-boundary hardening,
read-only FAT12/FAT16/FAT32 volume metadata validation, read-only FAT table
entry and bounded cluster-chain validation, short and long directory
enumeration with name validation, read-only file-content streaming and
read-only path resolution are complete and hosted at their milestones. A
read-only mount boundary with a fixed table of eight bounded file handles is
implemented and QEMU-tested in the block entry. Ordinary boot now includes the
read-only ATA transport behind a kernel-granted block capability held only by
the trusted ring-3 storage service, a minimal ring-3 supervisor, and a versioned
read-only storage IPC protocol; ordinary clients never receive block handles.
At the historical `6bc1900` completion pass, all six GitHub Actions jobs passed
in run `49692611748`; current CI evidence is tracked in
[EVIDENCE-INDEX](documentation/reports/EVIDENCE-INDEX.md). No general kernel
VFS, kernel file syscall interface, writable path or disk-backed ELF loader
exists. Phase 4 items 1 to 4 and these FAT submilestones are complete.

Sequence:

1. PCI and device resource framework. Complete in D3.1 through D3.3.
2. Read-only block device interface. Complete: `nova-storage` and the ATA
   backend. See [documentation/storage/BLOCK-DEVICE.md](documentation/storage/BLOCK-DEVICE.md).
3. GPT parsing and validation. Complete: `nova-storage::gpt` validates both
   copies, CRCs, ranges, overlaps, GUIDs and names, and publishes entries only
   through a caller-owned bounded list; see
   [documentation/storage/GPT.md](documentation/storage/GPT.md).
4. Bounded read-only partition view. Complete: `nova_storage::partition`
   exposes one parser-validated entry as its own block device, and
   `nova_storage::range` offers a separate generic range that makes no GPT
   claim; see
   [documentation/storage/PARTITION-VIEW.md](documentation/storage/PARTITION-VIEW.md).
5. Read-only FAT12, FAT16 and FAT32 volume metadata validation through the
   partition view. Complete: `nova_storage::fat` checks the BPB, variant,
   geometry, FAT capacity, FAT32 extended fields, FSInfo and backup boot sector
   and returns a private-field `FatVolume`. It reads no FAT table, directory or
   file and has no write path; see
   [documentation/storage/FAT-VALIDATION.md](documentation/storage/FAT-VALIDATION.md).
6. Read-only FAT table entries and bounded cluster chains. Complete:
   `nova_filesystem::fat` decodes FAT12 packed, FAT16 little-endian and FAT32
   low-28-bit entries, selects the deterministic FAT copy, and bounds every
   chain by the validated data-cluster count. It does not compare or repair
   copies and has no write path; see
   [documentation/filesystems/FAT-TABLE-AND-CHAINS.md](documentation/filesystems/FAT-TABLE-AND-CHAINS.md).
7. Read-only directory enumeration with long filenames on a validated FAT
   volume. Complete and locally verified: `nova_filesystem::fat` enumerates
   fixed FAT12/FAT16 roots, FAT32 root chains and subdirectory chains, parses
   short 8.3 entries, reconstructs validated UTF-16 long filenames and rejects
   malformed slots with typed errors, including reserved long-name ordinal
   bits and malformed short 8.3 names; see
   [documentation/filesystems/FAT-DIRECTORIES.md](documentation/filesystems/FAT-DIRECTORIES.md).
   Read-only file-content access is implemented in
   `nova_filesystem::fat::file`; see
   [documentation/filesystems/FAT-FILE-READING.md](documentation/filesystems/FAT-FILE-READING.md).
   Read-only absolute paths are implemented in `nova_filesystem::fat::path`; see
   [documentation/filesystems/FAT-PATH-RESOLUTION.md](documentation/filesystems/FAT-PATH-RESOLUTION.md).
   `nova_filesystem::fat::mount` adds the read-only mount boundary
   (`ReadOnlyFatMount`) with eight generation-checked file handles, validated
   opens, bounded reads and stale-handle rejection. The block QEMU entry mounts
   FAT12, FAT16 and FAT32 and verifies two-call, empty long-name, interleaved,
   failure, table-full and stale-handle behavior. The trusted ring-3 storage
   service exposes read-only volume, mount, directory, stat, open, read and
   close operations over bounded IPC; a general kernel VFS, kernel file
   syscalls, writable storage and disk-backed executable loading remain next.
8. Write support only after power-loss and corruption behaviour are tested.
   Not started.
9. NOVA-native filesystem only after requirements are established. Not
   started.

Item 4 hardened steps 2 to 4: a `PartitionEntry` has private fields, the
partition view has no range constructor, the parser has no callback and leaves
the caller's list empty on every error, both copy read failures are kept, and
entry extension bytes have an explicit policy. GitHub Actions run
`49174625686` at `5de02ce` passed all six jobs.

The FAT metadata layer on top of the same view is host-tested, passed the local
six-entry QEMU suite on a 40 MiB disposable GPT image with FAT12, FAT16 and
FAT32 partitions, and is CI-verified. GitHub Actions run `49385055055` at
`b4c73bc` passed all six jobs.

The read-only table and chain submilestone adds 23 `nova-filesystem` tests and
populates the disposable FAT tables with valid and malformed chains. The block
entry compares each table, entry and chain result with independent expected
values. Copy selection is deterministic and every chain is bounded. It is a
filesystem-layer milestone below the roadmap's Phase 5 graphics work, not a
mount or file-content implementation. GitHub Actions run `49395599140` at
`8a33bae` passed all six jobs.

The read-only directory submilestone adds fixed FAT12/FAT16 root enumeration,
FAT32 root-chain enumeration and subdirectory-chain enumeration. It reports
short 8.3 entries and rejects malformed entries with typed errors. The earlier
short-name layer is CI-verified at `880e0f8` / run `49422208704`, and its
evidence commit `7c5ad51` passed run `49423303395`.

The long-filename step adds bounded reconstruction from FAT LFN slots. It
validates ordinals, the last-entry flag, descending order, completeness, the
checksum of the associated short entry, the attribute, type and cluster fields,
UTF-16 surrogate structure, termination and padding. Names are returned as
borrowed UTF-16 code units of at most 255 units. The QEMU fixture now contains
one-entry, two-entry, three-entry, cross-sector and surrogate-pair names in the
three FAT variants, plus one expected malformed sequence per variant. The full
local six-entry suite passed; 65 `nova-filesystem` tests and 837 workspace
tests pass. GitHub Actions run `49432990430` at `c0f2969` passed all six jobs.
The directory metadata validation step rejects reserved LFN ordinal bits and
malformed short 8.3 names with typed errors while preserving OEM bytes; 77
`nova-filesystem` tests and 849 workspace tests pass. Directory name metadata
validation passed run `49443455012` at `442c70b`. See
[documentation/filesystems/FAT-DIRECTORIES.md](documentation/filesystems/FAT-DIRECTORIES.md).

The read-only file-content step adds `FileReader`, `FileError` and
`FatTable::open_file`. Opening a file validates the whole chain before any
data sector is read; the reader streams the declared size through one bounded
sector buffer, never reads extra clusters and accepts empty files. The QEMU
fixture adds a small, multi-cluster, fragmented, partial-final-sector, empty
and malformed-chain file in each FAT variant; the harness compares sizes,
chain lengths, read counts, checksums and head bytes with independent expected
content. Local six-entry suite passed; 93 `nova-filesystem` tests and 865
workspace tests pass. GitHub Actions run `49444770796` at `442c70b`→`c1528f6`
passed all six jobs. See
[documentation/filesystems/FAT-FILE-READING.md](documentation/filesystems/FAT-FILE-READING.md).

The read-only path-resolution step adds `resolve_path`, `resolve_path_utf16`,
`open_file_path`, `open_file_path_utf16`, `ResolvedPath`, `PathError` and
`PathSyntaxError` in `fat/path.rs` with bounded iterative lookup and early-stop
directory reading. It resolves absolute `/` paths across FAT12, FAT16 and
FAT32, matches short names and validated UTF-16 long names with documented
ASCII-only folding, rejects `.`/`..`, traversal through files and opening
directories, and opens regular files only through `FatTable::open_file`. The
QEMU fixture adds nested directories and files, a missing path, traversal
through a file, a bad directory chain, opening root and a directory, a bad
file chain and dot-dot in each FAT variant. Local six-entry suite passed; 107
`nova-filesystem` tests and 879 workspace tests pass. GitHub Actions run
`49450221718` at `c7b9e1d` passed all six jobs; QEMU fixture commit `3291643`
passed run `49450948389` (all six jobs).
See
[documentation/filesystems/FAT-PATH-RESOLUTION.md](documentation/filesystems/FAT-PATH-RESOLUTION.md).

The read-only mount boundary in `crates/filesystem/src/fat/mount.rs` owns a
validated `PartitionView` and `FatVolume`, rejects root and directory targets,
validates the complete chain before changing a handle slot, and returns at most
the remainder of the current logical sector from each `read`. Failed reads leave
the stored offset unchanged and EOF returns zero. Each read reopens and skips
from offset zero, which costs O(offset) I/O until a cache exists. Local block
QEMU evidence on 2026-12-15 covers all three FAT variants, with independent
harness checksums/counters/failure checks and an unchanged disposable image.
Disk-backed ELF loading, a VFS namespace, file syscalls, permissions, repair,
FAT copy comparison and writes remain unimplemented.

Never use the host's primary Windows disk for early storage experiments.

## 9. Input, audio and networking

**Status:** Input partial (PS/2 keyboard and PS/2 mouse; no USB HID); audio and networking scaffolds only.

`nova-input` implements a host-tested PS/2 scan-code set 1 decoder with
modifier tracking and fixed-capacity event queue. Kernel v1 adds
`kernel/src/drivers/keyboard.rs`, which initializes the i8042 controller, routes
ISA IRQ1 through I/O APIC GSI1 to vector `0x61`, decodes bytes in the interrupt
handler and queues bounded events. QEMU monitor injection of `a`, `b` and
`shift-x` produced eight decoded events in order with no unsupported bytes,
overflows or stuck modifiers (QEMU-tested and CI-verified at `2d5f922`).
PS/2 mouse support (`crates/input/src/mouse.rs`, `kernel/src/drivers/mouse.rs`,
i8042 IRQ12 vector `0x62`, IntelliMouse wheel, `SYS_INPUT_POLL`/
`SYS_INPUT_STATUS`, single-owner pointer queue and neutral-session software
cursor) is implemented and local QEMU/OVMF-tested; see
[PS2-MOUSE](documentation/input/PS2-MOUSE.md). Keyboard layout translation,
typematic repeat and USB HID/xHCI do not exist. Audio and networking have
host-tested policy/protocol cores (`crates/audio`, `crates/networking`), but no
kernel driver, ring-3 service, hardware path or end-to-end runtime test. There
is no general device manager, compositor, window manager or multi-client input
routing. Normal boot runs the startup overlay, storage service and neutral
session; Terminal is not automatic and launches only on Ctrl+Alt+T, closes on
Ctrl+Alt+Q and returns to the neutral session. The wider pre-desktop plan is
incomplete, so the desktop architecture interview has not begun.

## 10. Desktop, applications and SDK

**Status:** Planned.

Prerequisites:

- Stable memory management. Exists through K4.
- Scheduler, user/kernel boundary and syscalls. Exists through K4.
- Storage and filesystem interfaces. The read-only block interface, GPT
  validator, bounded partition view, FAT metadata, FAT table/chain, directory
  enumeration, file-content streaming, path resolution, read-only mount
  boundary and trusted ring-3 storage-service IPC protocol exist; a general
  kernel VFS, kernel file syscalls, disk-backed ELF loading and a writable
  interface are missing.
- Input and display abstractions. PS/2 keyboard and PS/2 mouse drivers plus
  a single-owner full-screen surface and software cursor exist; USB HID, a
  general device manager, multi-client input routing, a compositor, display
  abstraction beyond the framebuffer and GPU acceleration are missing.
- Native executable format and ABI decisions. The static ELF64 loader and
  syscall ABI exist; a stable application ABI and dynamic linking do not.

The next user-facing development priority is the NOVA-native terminal as a
user-space application with its own command language and registry. It is
implemented as a full-screen ring-3 process with ten built-in commands and is
QEMU/OVMF-tested; scrollback paging/UI, tabs, desktop integration, `date`,
`reboot`, `shutdown` and external command loading remain future work.
Prerequisites, architecture, shortcut decisions and the staged plan are in
[documentation/terminal/TERMINAL-DESIGN.md](documentation/terminal/TERMINAL-DESIGN.md),
and the implemented details are in
[documentation/terminal/TERMINAL-IMPLEMENTATION.md](documentation/terminal/TERMINAL-IMPLEMENTATION.md).
Do not start the compositor or unrelated applications before the remaining
prerequisites and owner decisions are complete.

A multi-language application ecosystem is a long-term product goal, not a kernel prerequisite.

## 11. Phase 3 device-resource foundation

**Status:** Complete in QEMU through D3.6; committed at `413e4a3` and present
on `main` at `46a9b17`. No physical-hardware verification. Phase 4 items 1 to
4 and the read-only FAT metadata, table/chain, directory, file-content and
path-resolution milestones are complete, and a read-only FAT mount boundary is
implemented, QEMU-tested in the block entry and CI-verified at `2d5f922`.

The phase covers D3.1 validated ACPI tables, D3.2 ECAM reads, D3.3 BAR
validation and resource claims, D3.4 one matched driver with MSI, D3.5
constrained DMA and D3.6 read-only ATA PIO. It does not cover the ACPI
namespace, a general driver model, IOMMU isolation, writable storage or a
filesystem.

It depends on the completed K4 foundations: frame allocation, NOVA-owned page
tables, kernel protection and heap, APIC/IOAPIC routing, the IRQ registry,
timer and preemption, and the user-process boundary. It is the prerequisite for
the Phase 4 storage and filesystem sequence.

## 12. Architecture portability

**Status:** x86-64 only. Other architectures deferred.

Potential future ports include AArch64, ARMv7 and RISC-V. A port requires its own boot path, CPU setup, memory management, exception and timer handling, scheduler support, device discovery and tests. Directory names or documentation do not constitute support.

## 13. Language and toolchain work

No standalone language-integration milestone is required before K2, memory management or PCI discovery. Keep Rust and architecture-specific assembly for kernel work. Keep PowerShell for the current Windows host workflow. Add C, C++, C#, GLSL, Lua, WebAssembly or other tooling only when a specific subsystem justifies the maintenance cost.

## Verification policy

A milestone is not complete until its exit criteria are met and the relevant checks have been run. Record the exact command, target, test result and commit. Uncommitted or unpushed work must be labelled separately from the CI-verified GitHub baseline.

Do not commit K2 or later changes until they have been reviewed, formatted, compiled, boot-tested in QEMU and explicitly approved by the project owner.

[Back to top](#nova-os-roadmap)
