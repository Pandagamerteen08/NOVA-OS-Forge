# NOVA OS Kernel Foundation Completion Report

**Status:** Current canonical kernel completion assessment.
**Baseline:** `c56956579279a4dbabba5ca743ee58a8b08516c4` (`main`).
**Report date:** 2026-12-15.
**Decision:** **C. Kernel foundation incomplete.** Software work improved the
kernel substantially, but required failure-injection, fatal-exception evidence,
and owner decisions still block a complete-foundation claim. Physical hardware
validation is also outstanding. The evidence rules are in
[EVIDENCE-LABELS.md](../development/EVIDENCE-LABELS.md); the boundary and
criteria are in
[KERNEL-COMPLETION-CRITERIA.md](KERNEL-COMPLETION-CRITERIA.md).

This report replaces the earlier "Kernel v1 closeout" conclusion for the
remaining-kernel-work decision. Kernel v1 remains an implemented, tested
baseline, not an approved complete kernel foundation.

## 1. Implemented in this pass

- **x87/SSE ownership:** `crates/cpu/src/fpu.rs` defines the 512-byte,
  16-byte-aligned `FXSAVE` layout and host-tested default state. Boot calls
  `arch::x86_64::fpu::initialize()` after CPUID checks to clear `CR0.EM`/`TS`
  and `CR4.OSXSAVE`, set `CR0.MP`, enable `CR4.OSFXSR`/`OSXMMEXCPT` and load a
  full default `FxSaveArea`. Clearing `CR4.OSXSAVE` prevents AVX/AVX-512 upper
  state from being active while the kernel switches only legacy `FXSAVE`
  state. Each user slot owns an `FxSaveArea`; every timer switch and blocking
  syscall uses `FXSAVE`, every resume uses `FXRSTOR`, sequential ring-3 entry
  loads a fresh default state, and user exit or return to boot clears XMM/x87
  state. The QEMU concurrent test runs PID-derived XMM0, x87 control-word and
  MXCSR values in both tasks and checks them across repeated timer preemptions
  (the exact count for each run is in the boot evidence).
- **User frame validation:** saved ring-3 selectors must be the exact user
  code/data selectors, RIP/RSP must be canonical lower-half addresses, and
  RFLAGS is reduced to arithmetic flags plus DF and IF. This runs on scheduler
  resume, on every syscall frame, and on the live interrupt frame in the timer
  preempt path before saving or returning through `iretq`. Invalid ring-3
  syscall or timer frames terminate only the offending task as a contained
  fault instead of aborting the scheduler. A ring-3 `RFLAGS.NT` attempt is
  included in the QEMU user test.
- **Process lifecycle:** `nova-process` and the kernel add parent/child records,
  `SYS_SPAWN` (embedded ELF copy, 16 KiB bound), `SYS_WAIT`, `SYS_YIELD`,
  `SYS_GETPPID`, a scheduler `Blocked` state, wake-on-child-exit/fault, child
  reaping and task-slot release. ABI version is `0x040e`. QEMU verifies one
  spawn, one wait, one yield, child execution, PID relationship, exit status 42
  and frame reclamation.
- **Memory and ownership hardening:** cross-type overlapping Limine entries are
  rejected in both slice and raw-response validation. Page zero is reserved
  even when usable entries are unsorted. Cloned page-table leaves are validated
  against CPU capabilities. Kernel page-table store error paths release frames
  and keep ownership consistent. `AddressSpace::unmap` restores the PTE on a
  release failure, `AddressSpace::destroy` is retryable and releases child
  tables before the root, and process teardown rejects a running process,
  keeps its address-space slot on failure and removes the lifecycle record
  last. Shared-mapping validation now happens before root allocation.
- **Memory-map robustness:** the ELF parser rejects overflow, zero-length and
  overlap edge cases with 21 added tests. The frame allocator initialization
  failure path clears partial metadata. Memory failure tests now total 27 new
  cases including unsorted page-zero reservation and cross-type overlap.
- **Test evidence:** the QEMU harness now checks FPU initialization, FPU/SSE
  isolation, and spawn/wait/yield markers, counters, parent/child PID linkage
  and frame reclamation. Promotion evidence now requires all six boot entries
  instead of only four. The line-count report no longer embeds a source commit
  or dirty flag; `--check` compares measured content only.

## 2. Evidence status

| Evidence class | Status |
| --- | --- |
| Host workspace tests | **PASS** — 1,018 tests passed, 0 failed (`cargo test --workspace --exclude nova-kernel`) |
| Formatting | **PASS** — `cargo fmt --all -- --check` |
| Host Clippy | **PASS** — `cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings` |
| Freestanding Clippy | **PASS** — default, `block-test`, `exception-test`, `page-fault-test` features |
| Freestanding check | **PASS** — `cargo check --workspace --target x86_64-unknown-none` |
| QEMU six-entry suite | **PASS** — normal, exception, page_fault, block, driver, DMA |
| Normal-entry new checks | **PASS** — user preemptions at or above the threshold, FPU/SSE isolation passed, spawn/wait/yield passed, frames reclaimed, DF=1 and NT tests survived |
| Repository verification | **PASS** — `python core/cli.py verify` |
| Physical hardware | **NOT RUN** — no checklist item has physical evidence |
| CI for the final implementation commit | Recorded in the closeout handoff and GitHub Actions; not inferred from earlier runs |

The final clean candidate ISO is built only after the implementation commit is
clean. Its SHA-256, size and source commit are in
`build/candidate/nova-os-uefi-candidate.json` and the matching `.sha256` file;
the known-good ISO remains unchanged at SHA-256
`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.

## 3. Capability disposition

| Capability | Status | Evidence and remaining boundary |
| --- | --- | --- |
| Single-processor boot, descriptors, IDT and exceptions | Implemented | Host and QEMU tests; controlled `#UD`/`#PF` and IST probes. NMI/double-fault/machine-check delivery remains untested. |
| Physical frames, page tables, W^X, address spaces | Implemented with failure-path tests | Host allocator/page-table tests and QEMU process tests; retryable teardown and overlap rejection added. Corrupted page-table stress and allocator fault injection are still missing. |
| Scheduler, preemption, blocked/wait/yield | Implemented for fixed bounded task table | QEMU concurrent preemption and spawn/wait tests; no general thread API, signals, priorities or idle service. |
| FPU/x87/SSE isolation | Implemented | Host layout tests and QEMU per-task XMM0/FCW/MXCSR isolation across preemption. `#XM`/`#MF` user-fault containment exists through the generic user-fault policy but has no dedicated QEMU test. |
| Process creation and wait | Implemented bounded | `SYS_SPAWN`/`SYS_WAIT` with parent/child status and reclamation. Known limit: a child whose parent exits without `SYS_WAIT` is not automatically reaped and holds its bounded slot until teardown. No disk-backed ELF, signals, process tree services or general loader. |
| Syscall validation | Implemented | User pointer, canonical address, selector and RFLAGS validation; QEMU malformed pointer and NT tests. |
| Storage/filesystem boundary | Read-only block-test path only | FAT/GPT/partition/mount boundary in block-test build; no general VFS, file descriptors, file syscalls or kernel writable filesystem. This is a later subsystem decision. |
| Drivers/hardware | QEMU profile only | PS/2 keyboard self-test, ATA PIO read-only, PCI/ACPI/ECAM, QEMU edu MSI/DMA. No production driver model, IOMMU, networking, audio, GPU stack, mouse, AHCI or physical hardware validation. |
| Failure injection and stress | Partial | Allocator exhaustion/capacity tests and destructor retry paths exist; no OOM stress campaign, scheduler abort injection, keyboard-controller fault injection, corrupted-page-table stress, or NMI/DF/MCE delivery tests. |
| SMP, KPTI, demand paging, CoW, IOMMU | Deferred | Owner-scope decisions; not implemented. |

## 4. Why the decision is C

The criteria in
[KERNEL-COMPLETION-CRITERIA.md](KERNEL-COMPLETION-CRITERIA.md) require more
than a passing six-entry QEMU suite: failure-injection evidence for the
remaining required kernel paths, a controlled policy for fatal exception
vectors, a defined foundation scope for signals/threads and I/O APIC/hardware
assumptions, and owner decisions on architectural boundaries. Those are not
complete. Claiming **A** or **B** would overstate the evidence. The required
next steps are:

1. Add and run failure-injection tests for allocator release failures,
   destructive teardown retry, keyboard initialization rollback, scheduler
   abort paths and corrupted page tables.
2. Define and test the fatal exception policy for NMI, double fault and machine
   check, including owner approval for any destructive trigger.
3. Resolve the owner decisions on SMP scope, thread/signal scope, KPTI/IOMMU,
   demand paging/CoW, and the storage/VFS boundary before promoting a broader
   kernel foundation claim.
4. Run the physical hardware validation plan and record evidence per machine.

## 5. Owner decisions still required

- **SMP:** keep the reference kernel uniprocessor or fund per-CPU state,
  locking, IPIs and interrupt routing for SMP.
- **Signals and threads:** define whether these belong in the kernel foundation
  or the first userland service milestone.
- **KPTI, IOMMU, demand paging and copy-on-write:** select the security and
  memory-model scope for the first platform release.
- **Storage/VFS and disk-backed ELF:** confirm the kernel boundary; the current
  kernel exposes only read-only block-test validation and in-memory ELF loading.
- **Physical validation and ISO promotion:** approve a machine/firmware target,
  test media, serial capture and candidate promotion. No candidate has been
  promoted and the known-good ISO is unchanged.

[Back to top](#nova-os-kernel-foundation-completion-report)
