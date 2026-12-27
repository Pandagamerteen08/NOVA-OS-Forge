# NOVA OS Kernel v1 Readiness Report

> **Current status note (2026-12-16):** This document is the historical Kernel
> v1 closeout record at `fa12b84` (CI run `49605510010`). It is a historical
> record; current status is in [PROJECT-STATUS.md](../../PROJECT-STATUS.md) and
> [FS-1-ACCEPTANCE-REPORT.md](FS-1-ACCEPTANCE-REPORT.md), with the kernel
> decision and criteria in [KERNEL-COMPLETION-REPORT.md](KERNEL-COMPLETION-REPORT.md)
> and [KERNEL-COMPLETION-CRITERIA.md](KERNEL-COMPLETION-CRITERIA.md). At the historical completion pass at
> `6bc1900` on top of `55b5b81`, local host checks passed (1,087 workspace
> tests), the six-entry QEMU suite passed against the clean candidate ISO from
> `6bc1900`, and all six CI jobs passed in run `49692611748`. Those candidate
> and CI values are historical; current candidate and validation evidence are
> in [PROJECT-STATUS.md](../../PROJECT-STATUS.md) and
> [EVIDENCE-INDEX.md](EVIDENCE-INDEX.md). Later work through 2026-12-17 adds the
> capability/IPC ABI `0x0410`, Terminal, trusted storage service, native startup
> overlay, single production `NOVA OS` boot entry and isolated eight-test QEMU
> suite; the readiness classification is unchanged. Physical hardware
> validation is **NOT RUN**.
> Classification for the approved uniprocessor reference scope: **Kernel
> foundation complete for the approved uniprocessor reference scope, physical
> hardware validation outstanding.**

**Report date:** 2026-12-15 (historical Kernel v1 closeout)
**Historical closeout baseline:** `main` at the Kernel v1 closeout record
(Kernel v1 baseline `2d5f922`, source `3e29367`).
The closeout code commit is `93488a5`; `74d425a` adds the agent workflow,
documentation reconciliation and Markdown lint check; `c123799` and `fa12b84`
record the closeout evidence; `a834c4e` adds the ISO
inventory, reproducibility analysis and evidence labels. All six jobs passed
for `fa12b84` in CI run `49605510010` (run 182). The prior Kernel v1 baseline
`2d5f922` passed run `49580153245` (run 177), and `4823a5d` passed run
`49451615983`. These are historical runs, not evidence for the current
worktree.
**Historical evidence state (2026-12-15):** committed and CI-verified at the
Kernel v1 closeout commit. A clean candidate ISO built from that commit was
21,137,408 bytes with SHA-256 recorded in the candidate manifest; its manifest
and boot evidence recorded `source_commit` and `source_dirty: false`. The local
six-entry QEMU suite passed, along with 957 host tests, formatting,
host/freestanding Clippy, block-test feature Clippy, `nova verify`, Markdown
lint and a relative-link check. The closeout audit found no critical/high
findings. Physical hardware was not tested, and the candidate ISO was not
promoted.

This report is the engineering readiness record for the declared first-generation
x86-64 kernel target. It states what exists, what was exercised, what is still
missing, and which conclusions the current evidence supports.

## Declared NOVA Kernel v1 target

Kernel v1 is a coherent, single-processor, QEMU-verified x86-64 kernel with a
bounded, explicitly limited feature set:

- reliable UEFI/Limine boot path with early COM1 diagnostics and framebuffer
  initialization;
- CPUID capability reporting, owned GDT/TSS/IDT, exception entry and controlled
  exception tests;
- validated Limine memory map, physical 4 KiB frame allocator, NOVA-owned page
  tables, isolated user address spaces and a bounded, locked kernel heap;
- local APIC timer, I/O APIC routing, IRQ registry and timer-driven scheduling;
- real kernel context switching, timer preemption, ring-3 entry and validated
  syscalls;
- static ELF64 loading, process lifecycle, isolation, fault containment and
  resource reclamation;
- preemptive concurrent execution of two independent ring-3 processes;
- read-only ATA PIO storage, GPT validation, a bounded partition view, read-only
  FAT12/FAT16/FAT32 validation, tables, directories, files, absolute paths and a
  validated mount boundary with bounded file handles;
- PS/2 keyboard input over i8042 with scan-code set 1 decoding and a bounded
  event queue;
- a bounded logging core, with a COM1 sink wired at boot;
- PCI/ACPI discovery, one QEMU `edu` driver with MSI and constrained DMA, and
  framebuffer boot output;
- Historical QEMU integration evidence across the then-defined six entries
  (normal, exception, page-fault, block, driver and DMA) and Windows/Linux CI;
  the current suite defines eight sequential tests (normal, storage_probe,
  storage_write, exception, page_fault, block, driver, dma), with storage_probe
  and storage_write isolated to temporary diagnostic images and disposable
  disks.

Deliberately deferred beyond Kernel v1: networking, audio, pointer input, USB/HID,
GPU acceleration, compositor and desktop, SMP, IOMMU, KPTI, demand paging,
copy-on-write, writable filesystems, general VFS/file syscalls, disk-backed ELF
loading, a process-creation syscall, signals, threads, and physical-hardware
support claims.

## Closeout verification (2026-12-15)

- **Code and tooling:** `93488a5` rejects duplicate IRQ vector claims before
  touching the IDT, adds a QEMU duplicate-claim regression marker, restores
  keyboard controller state after post-config initialization failures, and
  records `source_commit`/`source_dirty` in the candidate manifest and boot
  evidence. `promote-known-good` now requires a clean current `HEAD` matching
  both records.
- **CI:** GitHub Actions run `49605510010` (run 182) at `fa12b84` completed
  successfully. Host checks passed on Windows, Linux and macOS; consolidated
  QEMU validation passed on Windows and Linux; the advisory FreeBSD tooling
  check passed. The Ubuntu host job also ran the new Markdown lint check.
- **Clean candidate (historical closeout):** built from the clean 2026-12-15
  closeout commit. The six-entry suite passed with at least six timer preemptions in every entry
  (exact counts vary per run), PIDs 14/15, exit codes 24/25, two DF=1
  `SYS_WRITE` outputs, keyboard and logging markers, FAT mount checks and the
  `[IRQ] Duplicate vector claim regression passed.` marker in every entry.
- **Audit:** the independent closeout audit found no critical or high findings.
  It confirmed the prior `cld`/DF, CS-before-SS, keyboard skip/teardown and
  asm-memory fixes. The two low failure-path findings were fixed as above; the
  remaining low-risk residuals are listed under explicit gaps.
- **Artifact state:** candidate not promoted; known-good ISO remains
  18,962,432 bytes with SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.

## Evidence categories

| Category | Meaning for this report | Historical Kernel v1 evidence |
| --- | --- | --- |
| Implemented and host-tested | Source exists and named host-crate tests or host checks pass. | 957 workspace tests, formatting, host/freestanding checks, Clippy (including the block-test feature), `nova verify`, Markdown lint and relative-link checks passed locally for the closeout; CI repeated the host checks on Windows, Linux and macOS. |
| Implemented and QEMU-tested | Code runs in the QEMU/OVMF profile and emits the required marker evidence. | Six-entry suite passed locally on the closeout candidate ISO (size, SHA-256 and source commit in its manifest); the Windows and Linux QEMU jobs repeated the six-entry suite for the recorded `fa12b84` run `49605510010`. |
| CI-verified | The pushed commit passed all required GitHub Actions jobs. | Historical run `49605510010` at `fa12b84` completed successfully: Host checks (Windows, Linux, macOS), Consolidated QEMU boot validation (Windows, Linux) and advisory FreeBSD tooling. |
| Physically hardware-tested | Exercised on physical x86-64 hardware with recorded machine and firmware evidence. | None. Every item in the [hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md) remains not tested. |
| Deliberately deferred | Outside the declared Kernel v1 scope. | Networking, audio, pointer/USB input, GPU acceleration/desktop, SMP, IOMMU, KPTI, demand paging/CoW, writable filesystems, general VFS/file syscalls, disk-backed ELF loading, process-creation syscall, signals and threads. |

## Implementation inventory

Status terms: **host-tested** means the named crate tests passed; **QEMU-tested**
means the six-entry QEMU suite passed; **CI-verified** means all six GitHub
Actions jobs passed for the historical closeout commit `fa12b84` (run
`49605510010`) and does not describe the current tree; **scaffold** means
only the module marker exists. No subsystem in this table has been tested on
physical hardware.

| Subsystem | Evidence status | Implementation | Evidence and limits |
| --- | --- | --- | --- |
| Boot, serial and framebuffer | Implemented; QEMU-tested; CI-verified | `kernel/src/main.rs`, `kernel/src/serial.rs`, `nova-graphics` | UEFI/Limine boot, COM1 diagnostics and framebuffer rendering pass in QEMU normal and block entries. Physical firmware variation is untested. |
| CPU, descriptors, exceptions and IDT gates | Implemented; host-tested; QEMU-tested; CI-verified | `crates/cpu`, `kernel/src/arch/x86_64/{cpuid,gdt,tss,idt,validation}.rs` | CPUID vendor/features, live GDTR/IDTR/TSS validation, controlled `#UD` and `#PF` builds, IST stack probes. IDT gate install/clear is bounds-checked. NMI, double-fault and machine-check delivery are unverified. |
| Physical frame allocator | Implemented; host-tested; QEMU-tested; CI-verified | `crates/memory/src/frame.rs`, allocator initialization in `main.rs` | Alignment, overlap and double-free rejection; allocation/release and process frame-reclamation markers pass. |
| Page tables and address spaces | Implemented; host-tested; QEMU-tested; CI-verified | `crates/memory/src/paging`, `kernel/src/arch/x86_64/process.rs` | NOVA-owned roots, W^X, TLB invalidation, verified CR3 switching. Rejects empty roots, intermediate USER/WRITABLE entries and LA57; requires shared kernel/HHDM/APIC mappings; clones the supervisor-only APIC MMIO entry for EOI; teardown attempts every frame release. No page-table manager for arbitrary mappings, demand paging or KPTI. |
| Kernel heap | Implemented; host-tested; QEMU-tested; CI-verified | `kernel/src/heap.rs`, `crates/memory/src/heap.rs`, `crates/memory/src/tests.rs` | Fixed 1 MiB window with guard pages and marker-bitmap validation; interrupt-safe atomic lock guard and closure access; duplicate init and size/range errors rejected. `nova-memory` has 251 tests. No `alloc` integration, growth or compaction. |
| Interrupt controllers, timer and IRQ registry | Implemented; host-tested; QEMU-tested; CI-verified | `crates/apic`, `crates/irq`, `kernel/src/arch/x86_64/interrupts.rs` | Local APIC timer calibrated against PIT/TSC, I/O APIC PIT route, EOI, IRQ registry and spurious/unhandled accounting. ISA IRQ1 is routed through I/O APIC GSI1 to keyboard vector `0x61`. No general IRQ allocation, MSI-X or INTx fallback. |
| Scheduling, context switching and FPU state | Implemented; host-tested; QEMU-tested | `crates/sched`, `crates/cpu/src/fpu.rs`, `kernel/src/user_sched.rs`, `kernel/src/arch/x86_64/fpu.rs` | Round-robin policy, cooperative switch, timer preemption, tick tests and bounded yield/blocked/wake states. Two ring-3 processes run under timer preemption with separate CR3 roots, saved frames, validated selectors/RIP/RSP, sanitized RFLAGS and eager per-task `FXSAVE`/`FXRSTOR`. QEMU verifies PID-derived XMM0, x87 control word and MXCSR isolation across preemption, exit codes 24 and 25, DF=1 outputs, spawn/wait/yield and frame reclamation. The 2026-12-16 blocking pass adds validated `Blocked`/`Sleeping` waits with fixed descriptors, a dedicated idle stack, keyboard IRQ wake-only wakeup, resume-context keyboard copy, cleanup of waiting descendants with stale-wake rejection and saved-MXCSR fault containment, covered by host wait-policy tests and QEMU blocking, sleep, idle and cleanup tests. No SMP, priorities or user sleep/timeout API. |
| Processes, ELF loading and isolation | Implemented bounded; host-tested; QEMU-tested | `crates/process`, `crates/elf`, `kernel/src/arch/x86_64/{loader,process,user}.rs`, `kernel/src/process.rs` | Static `ET_EXEC` ELF64 validation/loading, per-process roots, W^X, ring-3 entry, exit/fault containment and retryable reclamation. Parent/child records, bounded `SYS_SPAWN`/`SYS_WAIT`/`SYS_YIELD`/`SYS_GETPPID`, child reaping and running-process teardown rejection. User-fault filtering keeps NMI/#DF/#MC fatal. PIDs stay below the syscall error range. No signals, thread API or disk-backed loader. |
| Syscall ABI | Implemented; host-tested; QEMU-tested | `crates/syscall`, `kernel/src/arch/x86_64/syscall.rs` | Ten calls (`ping`, `add`, `version`, `exit`, `get_pid`, `write`, `yield`, `spawn`, `wait`, `getppid`), ABI `0x040e`, five error classes; user-pointer and frame validation; RFLAGS sanitization; caller/callee register preservation; `cld` clears DF before Rust and concurrent processes exercise DF=1 `SYS_WRITE` and `RFLAGS.NT`. `SYS_ADD` is checked; host tests cover the syscall crate. |
| PCI, ACPI and device drivers | Implemented; host-tested; QEMU-tested; CI-verified | `crates/acpi`, `crates/drivers`, `kernel/src/drivers/{pci,edu}.rs` | ACPI FADT/MCFG/DSDT validation, legacy and ECAM PCI enumeration matching 5 devices, BAR probing/claims, QEMU `edu` MSI and 4 KiB DMA round trip. No ACPI namespace/AML, general resource manager, unload, IOMMU or physical-device validation. |
| Storage transport and partitions | Implemented; host-tested; QEMU-tested in block entry; CI-verified | `crates/storage`, `crates/drivers/src/ata.rs`, `kernel/src/drivers/ata.rs` | Read-only ATA PIO primary master, IDENTIFY and LBA28 reads, generic block reader, GPT primary/backup CRC validation, bounded `PartitionView`. One sector per polled command; no writes, repair or AHCI. |
| FAT validation through path resolution | Implemented; host-tested; QEMU-tested in block entry; CI-verified | `crates/storage/src/fat.rs`, `crates/filesystem/src/fat/{fat,directory,file,path}.rs` | FAT12/FAT16/FAT32 boot-sector validation, packed table/chain validation, short and long directory entries, streaming file reads with pre-read chain validation, absolute UTF-8/UTF-16 paths with bounded components. |
| Read-only FAT mount boundary | Implemented; host-tested; QEMU-tested in block entry; CI-verified | `crates/filesystem/src/fat/mount.rs`, `crates/filesystem/src/fat/tests.rs`, `kernel/src/drivers/ata.rs` | `ReadOnlyFatMount` validates its own view, owns `FatVolume`, provides eight generation-checked handles, rejects root/directories/bad chains, preserves offsets on failed reads and returns at most one logical sector remainder per read. `nova-filesystem` has 121 tests. Block QEMU passed FAT12/FAT16/FAT32 checks on 2026-12-15. O(offset) I/O amplification, no cache, VFS, permissions or file syscalls. |
| PS/2 keyboard input | Implemented; host-tested; QEMU-tested; CI-verified | `crates/input`, `kernel/src/drivers/keyboard.rs` | Scan-code set 1 decoder (E0/E1/Pause, modifiers, make/break, unsupported bytes) and bounded queue; 30 `nova-input` tests. Kernel initializes i8042, routes IRQ1 via I/O APIC GSI1 to vector `0x61`, drains bounded bytes and queues events. The self-test runs at the end of boot and skips cleanly without injected input (2 s first-byte window; once input arrives, a 5 s total deadline from self-test start applies); teardown disables the keyboard port and restores the saved configuration with IRQ1 cleared; once the configuration byte is read, failed initialization restores it before returning an error. QEMU monitor injection of `a`, `b`, `shift-x` produced eight ordered IRQ-driven events with zero overflows/unsupported bytes and released modifiers in all six entries. PS/2 only; no layout translation, typematic repeat, pointer input or USB. The normal entry keeps the IRQ1 route active for the persistent keyboard service; exception, page-fault and block entries release it after the self-test. |
| Kernel logging | Implemented; host-tested; QEMU-tested; CI-verified | `crates/logging`, `kernel/src/logging.rs` | `nova-logging` levels, filter, inline bound buffer, truncation and sink contract; 23 tests. Kernel COM1 sink emits one INFO boot record and filters DEBUG, verified by normal QEMU markers. Existing diagnostics remain direct serial writes. |
| Kernel hardening | Implemented; host-tested; QEMU-tested; CI-verified | `kernel/src/arch/x86_64/{syscall,user,process,idt,interrupts}.rs`, `kernel/src/heap.rs`, `kernel/src/sched.rs`, `crates/syscall`, `crates/process`, `crates/memory` | Checked syscall arithmetic, register-preservation fix, user entry trampoline, contained user-fault filtering, address-space validation in lookup and mapping, `cld`/DF=1 regression, saved-frame RPL validation, address-space slot clearing and dual cleanup, IDT/scheduler/keyboard-release bounds checks, PID cap. Independent-review and final-audit findings addressed (CS-first frame validation, keyboard self-test relocation/skip/teardown, asm memory constraints, docs/classifications); no critical/high audit findings remain; physical validation remains. |
| Build, harness and CI | Implemented; QEMU-tested; CI-verified | `core/boot_markers.json`, `core/test_boot.py`, `.github/workflows/rust-check.yml` | Six-entry QEMU harness with marker checks, independent FAT checksums, monitor-injected keyboard events, concurrent PID/exit/preemption and DF-output checks, and unchanged-image hashes. CI also lints the freestanding block-test kernel. Earlier baseline `4823a5d` passed all six CI jobs in run `49451615983`; `2d5f922` passed run `49580153245`; `74d425a` passed run `49596611210`; `fa12b84` passed run `49605510010`. The clean final candidate ISO (exact SHA-256 in the manifest) passed the local six-entry suite. |

Scaffold crates with no implemented behavior are `hal`, `device-manager`,
`security`, `networking` and `audio`; each currently exports only `MODULE_NAME`.
Kernel hardening lives in the kernel and the tested memory/process/syscall
crates, not in `nova-security`.

## Initialization and ownership summary

The kernel starts at Limine's UEFI handoff. Early boot initializes COM1, emits
the logging boot record, validates CPUID and paging, installs its own GDT, TSS
and IDT, validates the memory map and initializes the frame allocator, page
tables and locked heap. After PAT/APIC mapping and ACPI discovery, it initializes
PCI interrupt access, local and I/O APIC routing, the timer/IRQ registry and the
syscall gate. Scheduler, process, isolation and concurrent ring-3 tests run
first, followed by PCI resource probing and the optional `edu` driver test; the
block-test build alone runs read-only ATA/GPT/FAT/mount checks. After
framebuffer rendering, the PS/2 keyboard self-test runs near the end of boot
(skipping cleanly if no test input is injected) and the build prints the
liveness marker before halting or running its dedicated exception/page-fault
test.

Ownership is split so the kernel owns page tables, frame and heap metadata,
interrupt gates, scheduler state and process roots; `nova-storage` owns
read-only block/GPT/partition/FAT validation; `nova-filesystem` owns directory,
file, path and mount parsing with bounded views; `nova-input` owns scan-code
decoding and the key queue; `nova-logging` owns record formatting and filtering
while the kernel owns the COM1 sink.

## Verification evidence

Evidence collected on 2026-12-15 (local QEMU, host checks and CI):

- **Normal QEMU entry:** final clean pass on 2026-12-15. Concurrent user test
  reported at least six timer preemptions in every entry; exact counts vary
  per run, `[SCHED] User process exit codes:
  24, 25`, `[SCHED] Kernel root active: yes`,
  `[SCHED] Concurrent process frames reclaimed: yes` and
  `[SCHED] Concurrent user process test passed.` The two processes produced
  two `[USER] DF=1 test` outputs after setting DF for `SYS_WRITE`; the harness
  independently parses both process creation PIDs, requires at least six
  preemptions and checks exit codes equal PID+10. Keyboard test reported
  `[INPUT] PS/2 keyboard ready.`, eight ordered `[INPUT] Key event:` lines,
  `[INPUT] Keyboard IRQ count: 8`, `[INPUT] Scancode bytes: 8`,
  `[INPUT] Key events: 8`, `[INPUT] Unsupported bytes: 0`,
  `[INPUT] Queue overflows: 0`, `[INPUT] Modifier state: shift=no ctrl=no alt=no.`
  and `[INPUT] PS/2 keyboard test passed.` Logging reported
  `[INFO] [BOOT] Kernel diagnostics channel active.` and
  `[LOG] Kernel logging core active: emitted=1 filtered=1.`
- **Block QEMU entry:** passed the FAT12/FAT16/FAT32 mount checks on
  2026-12-15. The harness independently verified `SMALL.BIN` (13 bytes, 2
  reads), the empty long-name file, interleaved `DEEP.BIN` (600 bytes, 4 reads)
  and `INNER.TXT` (300 bytes, 2 reads), six expected mount failure reasons,
  table-full and stale-handle rejection, zero live handles at end, and an
  unchanged disposable image hash. `[FAT] Read-only FAT mount boundary
  complete.` was present. The final six-entry suite runs this entry with the
  keyboard and logging markers on the final ISO.
- **Crate tests reported:** `nova-filesystem` 121, `nova-input` 30,
  `nova-logging` 23, `nova-memory` 251, `nova-syscall` 12, `nova-process` 20;
  full host workspace run 957 tests passed, plus host/freestanding Clippy,
  freestanding block-test Clippy, formatting check, `nova verify`, Markdown
  lint and a relative-link check. The same host checks are part of the
  recorded CI run for `fa12b84`.
- **Six-entry QEMU suite:** `python core/cli.py boot-test --all --timeout 150`
  passed on 2026-12-15 with all six entries (`normal`, `exception`,
  `page_fault`, `block`, `driver`, `dma`) and `CONSOLIDATED BOOT SUITE PASSED`.
- **Build artifacts:** the final clean candidate ISO is recorded with its
  exact size, SHA-256, `source_commit` and `source_dirty: false` in
  `build/testing/nova-os-uefi-candidate.json` and the matching `.sha256`
  file; its boot evidence matches. It was not promoted. The known-good ISO
  remains 18,962,432 bytes with SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
  CI builds its own ISO from the checked-out commit in each QEMU job.
- **Final independent audit:** the closeout audit found no critical or high
  findings. It confirmed the prior `cld`/DF, CS-before-SS, keyboard
  skip/teardown and asm-memory fixes. The duplicate-vector-claim and keyboard
  post-config cleanup findings were fixed; the remaining low-risk residuals are
  listed under explicit gaps. The earlier audit's medium/low findings
  (CS-before-SS frame validation, keyboard self-test behavior and cleanup, asm
  memory constraints, stale docs/classification, harness wording) remain fixed.
- **CI verification:** GitHub Actions workflow `NOVA OS Validation` run
  `49605510010` (run 182) at `fa12b844bcdda553900285c9b61815af9165beda`
  completed with conclusion `success`. All six jobs passed: Host checks
  (`windows-latest`), Host checks (`ubuntu-latest`), Host checks
  (`macos-latest`), Consolidated QEMU boot validation (Windows), Consolidated
  QEMU boot validation (Linux), and the advisory FreeBSD tooling check. The
  Ubuntu host job also ran the Markdown lint check. That historical run does not
  cover the completion pass; the completion-pass run for `6bc1900` is
  `49692611748`, with all six jobs successful.
- **Physical-hardware validation:** not tested. All P1 to P12 checklist items
  remain open; no physical-hardware claim is made.

## Explicit gaps and limitations

1. **Physical hardware is unverified.** All runtime evidence comes from QEMU
   with OVMF. The
   [hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
   lists the required physical tests; no item may be marked physical from QEMU.
2. **Per-task FPU/SSE state is now saved and switched.** `CR4.OSFXSR` and
   `OSXMMEXCPT` are enabled after CPUID checks, user slots own an `FxSaveArea`,
   and QEMU checks XMM0/x87/MXCSR isolation across preemption. Dedicated
   `#XM`/`#MF` tests remain missing.
3. **Single processor only.** There is no SMP, per-CPU state, TSC-deadline
   calibration on other CPUs, cross-CPU IPIs or SMP-safe allocator/scheduler
   design. There is no IOMMU; DMA addresses are physical and not device-isolated.
4. **Kernel mappings are present in every user address space.** There is no KPTI,
   demand paging, copy-on-write, guard-page growth or out-of-memory injection.
5. **Filesystem scope is read-only and bounded.** `ReadOnlyFatMount` is not a
   VFS: there is no path namespace across mounts, file syscall/descriptor table,
   permissions, locking, cache, FAT copy repair, formatting or write support.
   Each read reopens and skips from offset zero, so I/O cost grows with offset.
   There is no disk-backed ELF loading and no application file access.
6. **Input is PS/2 scan-code set 1 only.** There is no layout translation,
   typematic repeat policy, LED control, USB/HID, mouse/pointer input or input
   subsystem consumer beyond the self-test.
7. **Logging is a boot diagnostic channel.** `nova-logging` is wired through a
   COM1 sink and filters records, but existing diagnostics still call serial
   helpers directly; there is no buffered runtime log ring, timestamps or sink
   multiplexing.
8. **Exceptions and failures have bounded coverage.** Controlled `#UD` and `#PF`
   paths and IST selection are tested; real NMI, double-fault and machine-check
   delivery are not. There is no ELF fuzzing, sanitizer run or general fault
   injection.
9. **Devices and platform are minimal.** One ATA primary master in the block-test
   build, one QEMU `edu` device, Polled ATA and no AHCI, no MSI-X/INTx fallback,
   no general driver/resource manager, no ACPI AML, no GPU acceleration, audio,
   network or desktop.
10. **CPU and interrupt-controller restrictions are fail-closed or QEMU-profile
    only.** I/O APIC redirection entries are fixed-delivery, physical-destination,
    edge-triggered and active-high, and use the low 8 bits of the local APIC ID;
    MADT polarity/trigger override flags are not programmed. Full address-space
    TLB invalidation requires INVPCID when `CR4.PCIDE` is set and otherwise
    refuses the switch. These restrictions are listed in the
    [hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
    and must be resolved before general physical-hardware support is claimed.
11. **Closeout audit residuals are low-risk and not fault-injected.** The heap
    self-test does not free earlier blocks when a later step fails, but boot
    halts immediately on that path. `unmap`/`destroy` can lose ownership of a
    frame only if the frame allocator reports a release failure (allocator
    corruption or fault injection). The keyboard initialization cleanup is
    verified by code review and the normal QEMU path, not by i8042 fault
    injection. The keyboard duplicate-claim guard has the same shape as the
    tested driver-vector guard but no direct keyboard-vector regression test.

## Remaining work outside Kernel v1

- Promote the candidate ISO only after a separate documented promotion
  decision; the candidate remains unpromoted and the known-good ISO unchanged.
- Run the physical-hardware checklist on representative UEFI x86-64 machines and
  record results per machine/firmware.
- Add dedicated `#XM`/`#MF` containment tests and finish the remaining
  kernel-foundation failure-injection and review criteria listed in
  [KERNEL-COMPLETION-REPORT.md](KERNEL-COMPLETION-REPORT.md).
- Design per-CPU state, locking and interrupt routing before SMP; add IOMMU or
  equivalent DMA confinement before untrusted device assignment.
- Build a real VFS and file syscall/descriptor layer over the mount boundary,
  add caching, then disk-backed ELF execution and a writable filesystem after
  corruption and power-loss behavior are defined.
- Add pointer/USB input, keyboard layout handling, audio, networking and GPU
  acceleration only after a general resource/driver model exists.
- Add fuzzing, out-of-memory/fault injection, stress testing and continuous
  physical-hardware regression testing.

## Historical closeout conclusion (2026-12-15)

**Historical classification: Kernel implementation complete, hardware verification outstanding**
for the Kernel v1 closeout scope at `fa12b84`.

The declared Kernel v1 software criteria were met and independently audited
with no critical or high findings. The clean six-entry QEMU suite passed for
the closeout candidate ISO with real concurrent ring-3 preemption, DF=1
`SYS_WRITE` regression evidence, the duplicate-vector-claim regression,
keyboard IRQ decoding, logging records and FAT mount checks. The 957-test host
workspace, freestanding checks, Clippy (including the block-test feature),
`nova verify`, Markdown lint and relative-link checks passed. The workflow
verified all six jobs at `fa12b84` in run `49605510010`. Physical-hardware
validation has not started and remains outstanding. This historical conclusion
does not describe the current uncommitted worktree; see
[KERNEL-COMPLETION-REPORT.md](KERNEL-COMPLETION-REPORT.md).
