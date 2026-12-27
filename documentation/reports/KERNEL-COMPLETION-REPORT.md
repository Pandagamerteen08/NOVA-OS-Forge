# NOVA OS Kernel Foundation Completion Report

> **Historical snapshot note:** Candidate ISO and CI values in this report
> describe the kernel-foundation completion pass at `6bc1900`. They are not the
> current `build/testing/` artifact. Sections 2-3 describe the 2026-12-16
> `6bc1900` pass and their "no writable filesystem / no network, audio, mouse"
> statements are historical. Later work adds the capability/IPC ABI `0x0410`,
> native Terminal, trusted storage service, startup overlay, PS/2 mouse, xHCI
> USB HID, HDA audio, VirtIO-net, single production `NOVA OS` boot entry,
> isolated eight-test QEMU suite, signed disk-backed `.nexe` loading and FS-1
> writable FAT32/NovaFS with process principals; the classification is
> unchanged. See [PROJECT-STATUS.md](../../PROJECT-STATUS.md),
> [FS-1-ACCEPTANCE-REPORT.md](FS-1-ACCEPTANCE-REPORT.md) and
> [EVIDENCE-INDEX.md](EVIDENCE-INDEX.md) for current candidate and validation
> evidence.

**Status:** Kernel-foundation completion record for the approved uniprocessor
reference scope. The classification is unchanged by later Terminal, badge and
language-documentation work at `1af5432`, the build/linker/tooling fix at
`1e72a6b`, the media/logging/placeholder cleanup and the scheduler
blocking/sleeping commits (`348c374`, `2080ca0`); current candidate and
validation evidence are in [PROJECT-STATUS.md](../../PROJECT-STATUS.md) and
[EVIDENCE-INDEX.md](EVIDENCE-INDEX.md).
**Baseline assessed:** `55b5b81b534d506b7238d4c0c26b27cc16f8b142` (`main`).
**Kernel-foundation code commit recorded:** `6bc19008116324b8854e82af48b2cd521c7b78e5` (`main`).
**Report date:** 2026-12-16.
**Classification:** **Kernel foundation complete for the approved uniprocessor
reference scope, physical hardware validation outstanding.**

This report supersedes the earlier `c569565` assessment. The prior blocking
memory and lifecycle findings now have fixes and tests, and local host and QEMU
checks pass. At that historical pass, the clean candidate ISO was built from
`6bc1900` (22,550,528 bytes, SHA-256
`b8a3b5f6818850c8d709e9e7d1343cc15680b51e31a09ca5e16c8a8e34578dff`), all six QEMU
entries passed against it on 2026-12-16, and all six GitHub Actions jobs passed
for `6bc1900` in run `49692611748`. Physical hardware validation is **NOT RUN**.
Do not claim hardware support or release readiness from this record.

The evidence rules are in [EVIDENCE-LABELS.md](../development/EVIDENCE-LABELS.md);
the boundary and criteria are in
[KERNEL-COMPLETION-CRITERIA.md](KERNEL-COMPLETION-CRITERIA.md); the recommended
uniprocessor scope and open owner decisions are in
[KERNEL-ARCHITECTURE-SCOPE.md](KERNEL-ARCHITECTURE-SCOPE.md).

## 1. Completed in this pass

- **Owned page-table traversal:** `AddressSpace` walks only owned table frames
  and leaf user frames in `map_new_page` and `walk_leaf`, and rejects corrupted
  leaf entries. `SharedTableReader` validates reads through
  `switch::owns_active_table`, alignment, HHDM and canonical checks. `create`
  and `verify` require an owned root. This stops untracked intermediate table
  traversal and raw reads of shared tables.
- **Retryable cleanup and adopted tables:** `AddressSpace::unmap` always
  returns the unmapped page and records `cleanup_pending` when a leaf release
  fails. `retry_pending_cleanup` and `release_empty_descendants` let adopted
  tables retry cleanup; `destroy_retryable` reports remaining work. The active
  tree shares one static deferred-release list across short-lived handles, and
  `retry_adopted_cleanup` sweeps leftover cleanup when `open_active` returns a
  new handle, so a release failure is not lost when ECAM/EDU drop their handle.
  Capacity errors fail closed without debug-assert-only checks. Table cloning
  rejects zero or misaligned source tables and strips `USER` from copied leaves.
  The shared-table limit is explicit and intermediate-bit validation is aligned.
- **Page-table store consistency:** the pending-release slot is reserved before
  ownership is removed, reinsertion failure fails closed, pending entries are
  deduplicated, and capacity failure is reported.
- **Process cleanup and task-slot release:** failed descendant cleanup is queued
  and retried. Cleanup releases the scheduler task slot before destroying the
  process, and missing PIDs are not queued. Task-slot discard failures are
  checked, and shutdown releases all task slots.
- **Lifecycle and abort containment:** a parent exit or fault reaps its
  descendant subtree; `ProcessTable::destroy` rejects a process with live
  children. `finish_to_boot` terminates and detaches a still-running active
  task. Yield and wait paths with no runnable task contain the fault instead of
  leaving a task in `Running`.
- **Saved-slot frame test:** user image Z at index 18 and a test-only
  `CORRUPT_SAVED_FRAME` hook in `yield_current` prove that a corrupted saved
  resume frame is rejected before resume. The QEMU harness counts every
  `[SCHED] Concurrent user fault:` line and requires exactly two (the
  timer-frame test and the saved-slot test), in addition to the distinct
  `[SCHED] Saved slot frame rejected before resume.` marker and offending RIP.
- **APIC and BAR MMIO validation:** window checks inspect every memory-map entry
  that overlaps the page, including partial or non-page-aligned entries. An
  uncovered page is accepted as an MMIO hole (QEMU APIC windows are not map
  entries), while any overlap with RAM or firmware-owned memory is rejected;
  malformed maps and overflowing entries fail closed.
- **Documentation and media hygiene:** the obsolete architecture visual document
  is removed with no replacement. Redundant `.gitkeep` placeholders are
  removed only under the tracked-subtree rule; `.gitignore` files stay. A
  relative-link and anchor checker and a QEMU framebuffer capture helper are
  added.

## 2. Evidence status

| Evidence class | Status |
| --- | --- |
| Host workspace tests | **PASS** — 1,087 tests passed, 0 failed (`cargo test --workspace --exclude nova-kernel`); `nova-memory` 311 and `nova-process` 29 |
| Python tooling tests | **PASS** — 50 tests passed (`python -m unittest discover -s core -p 'test_*.py'`) |
| Python syntax | **PASS** — `python -m compileall -q core` |
| Formatting | **PASS** — `cargo fmt --all -- --check` |
| Host Clippy | **PASS** — `cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings` |
| Freestanding Clippy | **PASS** — workspace `-D warnings`, plus `block-test`, `exception-test` and `page-fault-test` kernel features |
| Freestanding check | **PASS** — `cargo check --workspace --target x86_64-unknown-none` |
| Repository verification | **PASS** — `python core/cli.py verify` |
| Relative links and anchors | **PASS** — `python core/cli.py links` |
| `git diff --check` | **PASS** |
| QEMU six-entry suite (historical completion pass) | **PASS** — normal, exception, page_fault, block, driver and DMA passed on 2026-12-16 against the historical clean candidate ISO from `6bc1900`; current logs and evidence are in [EVIDENCE-INDEX.md](EVIDENCE-INDEX.md) |
| Normal-entry new checks | **PASS** — FPU/SSE isolation, spawn/wait/yield, orphan subtree reaping, timer-frame containment and saved-slot containment with two faults |
| Clean candidate ISO (historical completion pass) | Built from clean commit `6bc1900` (`source_dirty: false`), 22,550,528 bytes, SHA-256 `b8a3b5f6818850c8d709e9e7d1343cc15680b51e31a09ca5e16c8a8e34578dff`; the current manifest and candidate are recorded in [EVIDENCE-INDEX.md](EVIDENCE-INDEX.md); no candidate is promoted |
| Known-good ISO | Unchanged: 18,962,432 bytes, SHA-256 `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad` |
| Final CI (historical completion pass) | **PASS** — run `49692611748` at `6bc1900`: all six jobs completed with `success` (Host checks Windows/Linux/macOS, Consolidated QEMU boot validation Windows/Linux, advisory FreeBSD tooling); this record covers `6bc1900`, not later commits |
| Markdown lint | **PASS** — linted after staging; the later pass removed the generated language summary and added per-language documentation and the media-integrity check |
| Evidence images | **PASS** — genuine QEMU framebuffer captures and conceptual diagrams under `media/` (visual-only); historical log excerpts are retired to Git history; provenance is indexed in [EVIDENCE-INDEX.md](EVIDENCE-INDEX.md) |
| Physical hardware | **NOT RUN** — no checklist item has physical evidence |

## 3. Capability disposition

| Capability | Status | Evidence and remaining boundary |
| --- | --- | --- |
| Single-processor boot, descriptors, IDT and exceptions | Implemented | Host and QEMU tests; controlled `#UD`/`#PF` and IST probes. NMI, double-fault and machine-check delivery remains untested. |
| Physical frames, page tables, W^X, address spaces | Implemented with failure-path tests | Host allocator/page-table tests and QEMU process tests; owned traversal, shared-table gating, retryable unmap/destroy and adopted-table cleanup retry are covered. Sustained corrupted-table stress and OOM soak are not present. |
| Scheduler, preemption, blocked/wait/yield | Implemented for a fixed bounded task table | QEMU concurrent preemption, spawn/wait, keyboard blocking, internal timed sleep, dedicated idle scheduling, cleanup-while-sleeping, cleanup-while-blocked and fault-containment tests; no priorities, user sleep/timeout API, signals or general thread API. |
| FPU/x87/SSE isolation | Implemented | Host layout tests and QEMU per-task XMM0/FCW/MXCSR isolation across preemption. A dedicated user `#XM`/`#MF` QEMU test is not present. |
| Process creation, wait and cleanup | Implemented bounded | `SYS_SPAWN`, `SYS_WAIT`, `SYS_YIELD` and `SYS_GETPPID`. A parent exit or fault reaps its descendant subtree; failed cleanup is retried and task slots are released. QEMU verifies 7 sequential spawn children, orphan/cleanup parent exits reaping 6 descendants, and 9 scheduled children with exact parent PIDs. No disk-backed loader, signals or process-tree service beyond bounded cleanup. |
| Syscall validation | Implemented | User pointer, canonical address, selector, frame and RFLAGS validation; QEMU malformed pointer, DF=1 and NT tests. This snapshot predates the ABI `0x0410` checked copy-out interface added for surface, keyboard and information calls. |
| Storage/filesystem boundary | Read-only block-test path only | FAT/GPT/partition/mount boundary in the block-test build; no general VFS, file-descriptor inheritance, file syscalls or writable filesystem. |
| Drivers and MMIO | QEMU profile only | PS/2 keyboard self-test, ATA PIO read-only, PCI/ACPI/ECAM, APIC MMIO window memory-map validation and QEMU `edu` MSI/DMA. No production driver model, IOMMU, networking, audio, GPU stack, mouse, AHCI or physical-hardware validation. |
| Failure injection and stress | Partial | Host tests cover allocator exhaustion/capacity, unmap and destroy cleanup failure, adopted-table cleanup retry and store pending-slot failure. QEMU covers corrupted timer and saved-slot frames. OOM soak, keyboard-controller fault injection, sustained page-table corruption stress and NMI/DF/MCE delivery tests are not present. |
| SMP, KPTI, demand paging, CoW, IOMMU, signals, threads, VFS | Deferred | Approved as deferred for this reference scope in [KERNEL-ARCHITECTURE-SCOPE.md](KERNEL-ARCHITECTURE-SCOPE.md); none is implemented. |

## 4. Closeout record and residual limits

The software work for the approved uniprocessor reference profile is in place,
locally verified, and independently reviewed with no open critical or high
finding. The closeout record has these parts (code commit `6bc1900`; later
documentation and media changes do not alter the kernel code):

1. At that closeout, the final code changes were committed and pushed to
   `main` at `6bc1900`; all six GitHub Actions jobs passed for that exact commit
   in run `49692611748`.
2. At that closeout, the clean candidate ISO was built from `6bc1900`, its
   clean source metadata, size, SHA-256 and manifest were recorded, and the
   six-entry QEMU suite passed against it on 2026-12-16. The known-good ISO
   remains unchanged and no candidate is promoted; current candidate evidence
   is in [EVIDENCE-INDEX.md](EVIDENCE-INDEX.md).
3. Markdown lint passes after staging, and the repository, link, Python, Rust
   and Clippy checks pass.
4. The owner scope direction records the uniprocessor reference scope and the
   deferred advanced features in
   [KERNEL-ARCHITECTURE-SCOPE.md](KERNEL-ARCHITECTURE-SCOPE.md). The earlier
   owner-decision table in
   [KERNEL-COMPLETION-CRITERIA.md](KERNEL-COMPLETION-CRITERIA.md) remains open
   only for changes beyond this approved scope.
5. Physical-hardware validation has not run. The hardware checklist remains
   **NOT RUN**, and QEMU evidence does not prove physical hardware behavior.

Documented residual limits outside the blocking findings are long OOM and
page-table corruption soak tests, keyboard-controller fault injection,
dedicated user `#XM`/`#MF` and NMI/double-fault/machine-check delivery tests,
and all physical-hardware validation. They do not change the classification for
the approved uniprocessor reference scope.

## 5. Physical hardware

No physical-hardware validation has run. The checklist in
[HARDWARE-VALIDATION-CHECKLIST.md](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
remains **NOT RUN**. The known-good ISO is unchanged, and no candidate has been
promoted.

[Back to top](#nova-os-kernel-foundation-completion-report)
