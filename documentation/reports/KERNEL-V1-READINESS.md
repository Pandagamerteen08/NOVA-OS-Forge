# NOVA OS Kernel v1 Readiness Report

**Report date:** 2026-12-15
**Repository baseline:** `main` at `4823a5d` (last CI-verified commit; all six jobs
passed in run `49451615983`)
**Evidence state:** local, uncommitted working-tree changes on top of `4823a5d`.
The final local six-entry QEMU suite (`boot-test --all`) passed on 2026-12-15
for the final candidate ISO (SHA-256 `5a7e7c95...`), along with the full host
workspace tests (957 passed), formatting, host/freestanding Clippy, block-test
feature Clippy and `nova verify`. The final independent audit found no
critical/high findings. Commit and CI verification are required on push;
physical hardware has not been tested.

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
- QEMU integration evidence across six entries (normal, exception, page-fault,
  block, driver and DMA) and Windows/Linux CI.

Deliberately deferred beyond Kernel v1: networking, audio, pointer input, USB/HID,
GPU acceleration, compositor and desktop, SMP, IOMMU, KPTI, demand paging,
copy-on-write, writable filesystems, general VFS/file syscalls, disk-backed ELF
loading, a process-creation syscall, signals, threads, and physical-hardware
support claims.

## Implementation inventory

Status terms: **QEMU-local** means verified by a local QEMU run on 2026-12-15
but not yet committed or CI-verified for the new changes; **host-tested** means
the named crate tests passed; **scaffold** means only the module marker exists.
The full local six-entry suite, all host/freestanding checks and the final
independent audit are complete for this working tree; CI runs on push.

| Subsystem | Status in local tree | Implementation | Evidence and limits |
| --- | --- | --- | --- |
| Boot, serial and framebuffer | Verified baseline, QEMU-local with new markers | `kernel/src/main.rs`, `kernel/src/serial.rs`, `nova-graphics` | UEFI/Limine boot, COM1 diagnostics and framebuffer rendering pass in QEMU normal and block entries. Physical firmware variation is untested. |
| CPU, descriptors, exceptions and IDT gates | Implemented; QEMU-local hardening | `crates/cpu`, `kernel/src/arch/x86_64/{cpuid,gdt,tss,idt,validation}.rs` | CPUID vendor/features, live GDTR/IDTR/TSS validation, controlled `#UD` and `#PF` builds, IST stack probes. IDT gate install/clear is bounds-checked. NMI, double-fault and machine-check delivery are unverified. |
| Physical frame allocator | Host-tested and QEMU-verified | `crates/memory/src/frame.rs`, allocator initialization in `main.rs` | Alignment, overlap and double-free rejection; allocation/release and process frame-reclamation markers pass. |
| Page tables and address spaces | Host-tested and QEMU-local hardened | `crates/memory/src/paging`, `kernel/src/arch/x86_64/process.rs` | NOVA-owned roots, W^X, TLB invalidation, verified CR3 switching. Rejects empty roots, intermediate USER/WRITABLE entries and LA57; requires shared kernel/HHDM/APIC mappings; clones the supervisor-only APIC MMIO entry for EOI; teardown attempts every frame release. No page-table manager for arbitrary mappings, demand paging or KPTI. |
| Kernel heap | Host-tested and QEMU-verified; locked locally | `kernel/src/heap.rs`, `crates/memory/src/heap.rs`, `crates/memory/src/tests.rs` | Fixed 1 MiB window with guard pages and marker-bitmap validation; interrupt-safe atomic lock guard and closure access; duplicate init and size/range errors rejected. `nova-memory` has 251 tests. No `alloc` integration, growth or compaction. |
| Interrupt controllers, timer and IRQ registry | QEMU-verified; keyboard route added locally | `crates/apic`, `crates/irq`, `kernel/src/arch/x86_64/interrupts.rs` | Local APIC timer calibrated against PIT/TSC, I/O APIC PIT route, EOI, IRQ registry and spurious/unhandled accounting. ISA IRQ1 is routed through I/O APIC GSI1 to keyboard vector `0x61`. No general IRQ allocation, MSI-X or INTx fallback. |
| Scheduling and context switching | QEMU-verified; concurrent ring-3 preemption QEMU-local | `crates/sched`, `kernel/src/sched.rs`, `kernel/src/arch/x86_64/context.rs`, `kernel/src/user_sched.rs` | Round-robin policy, cooperative switch, kernel timer preemption and tick tests remain. Two independent ring-3 processes run under timer preemption with separate CR3 roots and saved 22-word frames. Final local six-entry QEMU: 74 to 90 timer preemptions per entry (normal 74), exit codes 24 and 25, DF=1 `SYS_WRITE` regression in both processes, kernel root restored, frames reclaimed; `preempt` checks saved CS RPL 3 before reading SS and requires both CS and SS RPL 3. General-purpose registers and flags only; no FPU/SIMD state. |
| Processes, ELF loading and isolation | Host-tested and QEMU-verified; hardened locally | `crates/process`, `crates/elf`, `kernel/src/arch/x86_64/{loader,process,user}.rs`, `kernel/src/process.rs` | Static `ET_EXEC` ELF64 validation/loading, per-process roots, W^X, ring-3 entry, exit/fault containment and reclamation. User entry uses a `global_asm!` trampoline; user-fault filtering keeps NMI/#DF/#MC fatal. PIDs stay below the syscall error range. Fixed process slots; no process-creation syscall, wait or signals. |
| Syscall ABI | Host-tested and QEMU-verified; hardened locally | `crates/syscall`, `kernel/src/arch/x86_64/syscall.rs` | Six calls (`ping`, `add`, `version`, `exit`, `get_pid`, `write`), ABI `0x040d`, five error classes; user-pointer validation; caller/callee register preservation; `cld` clears DF before Rust and both concurrent processes exercise DF=1 `SYS_WRITE`. `SYS_ADD` is checked and returns `ERROR_ARGUMENT` on overflow/error-range results; 12 `nova-syscall` tests. |
| PCI, ACPI and device drivers | QEMU-verified | `crates/acpi`, `crates/drivers`, `kernel/src/drivers/{pci,edu}.rs` | ACPI FADT/MCFG/DSDT validation, legacy and ECAM PCI enumeration matching 5 devices, BAR probing/claims, QEMU `edu` MSI and 4 KiB DMA round trip. No ACPI namespace/AML, general resource manager, unload, IOMMU or physical-device validation. |
| Storage transport and partitions | Host-tested and QEMU-verified in block entry | `crates/storage`, `crates/drivers/src/ata.rs`, `kernel/src/drivers/ata.rs` | Read-only ATA PIO primary master, IDENTIFY and LBA28 reads, generic block reader, GPT primary/backup CRC validation, bounded `PartitionView`. One sector per polled command; no writes, repair or AHCI. |
| FAT validation through path resolution | Host-tested and QEMU-verified in block entry | `crates/storage/src/fat.rs`, `crates/filesystem/src/fat/{fat,directory,file,path}.rs` | FAT12/FAT16/FAT32 boot-sector validation, packed table/chain validation, short and long directory entries, streaming file reads with pre-read chain validation, absolute UTF-8/UTF-16 paths with bounded components. |
| Read-only FAT mount boundary | Host-tested and QEMU-local in block entry | `crates/filesystem/src/fat/mount.rs`, `crates/filesystem/src/fat/tests.rs`, `kernel/src/drivers/ata.rs` | `ReadOnlyFatMount` validates its own view, owns `FatVolume`, provides eight generation-checked handles, rejects root/directories/bad chains, preserves offsets on failed reads and returns at most one logical sector remainder per read. `nova-filesystem` has 121 tests. Block QEMU passed FAT12/FAT16/FAT32 checks on 2026-12-15. O(offset) I/O amplification, no cache, VFS, permissions or file syscalls. |
| PS/2 keyboard input | Host-tested and QEMU-local | `crates/input`, `kernel/src/drivers/keyboard.rs` | Scan-code set 1 decoder (E0/E1/Pause, modifiers, make/break, unsupported bytes) and bounded queue; 30 `nova-input` tests. Kernel initializes i8042, routes IRQ1 via I/O APIC GSI1 to vector `0x61`, drains bounded bytes and queues events. The self-test runs at the end of boot and skips cleanly without injected input (2 s first-byte window, 5 s total after the first event); teardown disables the keyboard port and restores the saved configuration with IRQ1 cleared. QEMU monitor injection of `a`, `b`, `shift-x` produced eight ordered IRQ-driven events with zero overflows/unsupported bytes and released modifiers in all six entries. PS/2 only; no layout translation, typematic repeat, pointer input or USB; the route is released after the self-test. |
| Kernel logging | Host-tested; boot sink QEMU-local | `crates/logging`, `kernel/src/logging.rs` | `nova-logging` levels, filter, inline bound buffer, truncation and sink contract; 23 tests. Kernel COM1 sink emits one INFO boot record and filters DEBUG, verified by normal QEMU markers. Existing diagnostics remain direct serial writes. |
| Kernel hardening | Implemented; host Clippy and focused QEMU evidence | `kernel/src/arch/x86_64/{syscall,user,process,idt,interrupts}.rs`, `kernel/src/heap.rs`, `kernel/src/sched.rs`, `crates/syscall`, `crates/process`, `crates/memory` | Checked syscall arithmetic, register-preservation fix, user entry trampoline, contained user-fault filtering, address-space validation in lookup and mapping, `cld`/DF=1 regression, saved-frame RPL validation, address-space slot clearing and dual cleanup, IDT/scheduler/keyboard-release bounds checks, PID cap. Independent-review and final-audit findings addressed (CS-first frame validation, keyboard self-test relocation/skip/teardown, asm memory constraints, docs/classifications); no critical/high audit findings remain; physical validation remains. |
| Build, harness and CI | Implemented; baseline CI-verified; new work uncommitted | `core/boot_markers.json`, `core/test_boot.py`, `.github/workflows/rust-check.yml` | Six-entry QEMU harness with marker checks, independent FAT checksums, monitor-injected keyboard events, concurrent PID/exit/preemption and DF-output checks, and unchanged-image hashes. CI also lints the freestanding block-test kernel. Baseline `4823a5d` passed all six CI jobs; the local Kernel v1 six-entry suite passed on the final ISO and all six CI jobs must pass for the pushed commit. |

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

Local evidence collected on 2026-12-15:

- **Normal QEMU entry:** final local pass on 2026-12-15. Concurrent user test
  reported 74 timer preemptions in the final local normal entry (74 to 90 across
  the six entries), `[SCHED] User process exit codes:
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
  freestanding block-test Clippy, formatting check and `nova verify`.
- **Six-entry QEMU suite:** `python core/cli.py boot-test --all --timeout 150`
  passed on 2026-12-15 with all six entries (`normal`, `exception`,
  `page_fault`, `block`, `driver`, `dma`) and `CONSOLIDATED BOOT SUITE PASSED`.
- **Build artifacts:** final local candidate ISO is 21,104,640 bytes with
  SHA-256 `5a7e7c95ed6970ec4360ed6bfc91162c9c449685c3c8e619003029dfe2b64539`.
  It was not promoted. The known-good ISO remains 18,962,432 bytes with SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- **Final independent audit:** completed with no critical or high findings; the
  medium and low findings (CS-before-SS frame validation, keyboard self-test
  behavior and cleanup, asm memory constraints, stale docs/classification,
  harness wording) were fixed before the final build and suite pass.
- **Outstanding before software sign-off:** commit/push and confirmation that all
  six GitHub Actions jobs pass on the pushed commit; the language summary is
  regenerated before upload. Physical hardware validation remains outstanding.

## Explicit gaps and limitations

1. **Physical hardware is unverified.** All runtime evidence comes from QEMU
   with OVMF. The
   [hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
   lists the required physical tests; no item may be marked physical from QEMU.
2. **FPU/SIMD state is not saved or switched.** `CR4.OSFXSR` is not enabled,
   user-mode SSE instructions fault, and the concurrent user programs use
   integer registers only. FPU/SIMD support is a prerequisite for general user
   applications.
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

## Remaining work outside Kernel v1

- Complete CI verification for the pushed commit (commit/push and all six jobs).
- Run the physical-hardware checklist on representative UEFI x86-64 machines and
  record results per machine/firmware.
- Add FPU/SIMD context management and a user-visible floating-point policy.
- Design per-CPU state, locking and interrupt routing before SMP; add IOMMU or
  equivalent DMA confinement before untrusted device assignment.
- Build a real VFS and file syscall/descriptor layer over the mount boundary,
  add caching, then disk-backed ELF execution and a writable filesystem after
  corruption and power-loss behavior are defined.
- Add pointer/USB input, keyboard layout handling, audio, networking and GPU
  acceleration only after a general resource/driver model exists.
- Add fuzzing, out-of-memory/fault injection, stress testing and continuous
  physical-hardware regression testing.

## Conclusion

**Classification: Kernel implementation complete, hardware verification outstanding.**

The declared Kernel v1 software criteria are met and independently audited
with no critical or high findings: the final local six-entry QEMU suite passed
for ISO `5a7e7c95...` with real concurrent ring-3 preemption, DF=1 `SYS_WRITE`
regression evidence, keyboard IRQ decoding, logging records and FAT mount
checks; the 957-test host workspace, freestanding checks, Clippy (including the
block-test feature) and `nova verify` pass. CI must still pass all six jobs for
the pushed commit, and physical-hardware validation remains outstanding. The
first classification ("Kernel v1 completion achieved") is not supported.
