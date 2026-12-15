# Changelog

<!-- markdownlint-disable MD024 -->

This is a rolling changelog. It describes the latest meaningful project state.
When a new meaningful update replaces this one, the older entry can be
overwritten. Git commits, pull requests and tags keep the historical record; a
date is not used as a cumulative release history.

## Current state (2026-12-15)

NOVA OS is an experimental, pre-1.0 x86-64 operating system. It is **not** a
usable general-purpose OS and is **not** complete. Kernel v1 is implemented for
its declared single-processor, QEMU-supported profile. Physical-hardware
verification is outstanding.

### Kernel foundation work (2026-12-15)

- Per-task x87/SSE context switching with eager `FXSAVE`/`FXRSTOR`, `CR4.OSFXSR`/
  `OSXMMEXCPT` setup after CPUID checks, and QEMU isolation checks for XMM0,
  MXCSR and x87 control word across preemption.
- Bounded `SYS_SPAWN`, `SYS_WAIT`, `SYS_YIELD` and `SYS_GETPPID` process
  lifecycle with parent/child tracking, `Blocked` scheduler state, child
  reaping and ABI version `0x040e`.
- Syscall and scheduler return-frame validation: exact user selectors,
  canonical RIP/RSP, RFLAGS sanitization (NT/TF cleared) on syscall, resume and
  live timer returns. The QEMU user test attempts `RFLAGS.NT` and verifies the
  kernel survives.
- Memory hardening: cross-type memory-map overlap rejection, order-independent
  physical page-zero reservation, cloned page-table leaf validation, page-table
  store error cleanup, retryable address-space teardown and running-process
  destroy rejection.
- Test harness checks spawn/wait/yield markers and counters, FPU/SSE isolation,
  and requires all six QEMU entries for promotion evidence. Line-count reports
  no longer embed commit/dirty metadata.
- Current classification remains **C. Kernel foundation incomplete**; see the
  [kernel completion report](documentation/reports/KERNEL-COMPLETION-REPORT.md).

### Kernel v1 closeout

- Concurrent ring-3 timer preemption with separate address spaces, saved
  interrupt frames, CR3 switching, exit-code collection and frame reclamation.
- Checked syscall entry and user-pointer validation. The syscall stub clears
  `DF` before Rust; saved user frames are validated before restore.
- Locked kernel heap with duplicate-initialization rejection and marker-bitmap
  validation.
- Read-only ATA/GPT/partition/FAT stack with a mount boundary and eight
  generation-checked file handles.
- PS/2 keyboard driver with bounded IRQ handling, a key queue and clean
  teardown; bounded boot logging over a COM1 sink.
- Duplicate IRQ vector claims are rejected before the IDT or I/O APIC route is
  changed. The QEMU suite checks the regression marker in every entry.
- Keyboard initialization restores the saved controller state after
  post-configuration failures.
- Candidate manifests and boot evidence record `source_commit` and
  `source_dirty`; promotion requires a clean matching `HEAD`.
- The language-summary generator now normalizes line endings, so a Windows
  CRLF checkout produces the same page as a Linux checkout.
- A permanent line-count tool generates
  [`documentation/reports/PROJECT-LINE-COUNTS.md`](documentation/reports/PROJECT-LINE-COUNTS.md)
  from Git-tracked files and verifies it in CI.
- Concise ISO inventory, kernel-image analysis and reproducibility notes cover
  the actual development ISO tree.

### Development foundation

- Root [`AGENTS.md`](AGENTS.md) and the
  [AI-assisted engineering policy](documentation/development/AI-ASSISTED-ENGINEERING.md).
- Repository-structure, Dev Container and ISO artifact-management evaluations.
- Markdown lint configuration and a CI Markdown lint step.
- README icon alignment and documentation links reconciled with the closeout
  evidence.

## Validation

| Check | Result |
| --- | --- |
| Host workspace | **PASS** — 1,018 tests, 0 failed (`--exclude nova-kernel`). |
| Formatting | **PASS** — `cargo fmt --all -- --check`. |
| Host, freestanding and block-test Clippy | **PASS** — `-D warnings`. |
| Repository verification | **PASS** — `python core/cli.py verify`. |
| Language summary | **PASS** — `python core/cli.py languages --check`. |
| Markdown lint | **PASS** — all Markdown files, 0 issues. |
| Relative links | **NOT RUN** — no repository link/anchor checker exists. |
| Line-count report | **PASS** — `python core/cli.py line-counts --check`. |
| Shared tooling tests | **PASS** — `python -m unittest discover -s core`. |
| QEMU six-entry suite | **PASS** — normal, exception, page-fault, block, driver and DMA entries. |
| CI | Earlier closeout run `49605510010` at `fa12b84` passed all six jobs. The current kernel-foundation commit is checked by the same workflow; its run ID is recorded in the completion handoff. |
| Physical hardware | **NOT RUN** — no physical-hardware validation. |

The QEMU suite reports FPU/SSE isolation across preemption, bounded
spawn/wait/yield with frame reclamation, at least six timer preemptions per
entry, exit codes 24/25, two `DF=1` `SYS_WRITE` outputs, keyboard and logging
evidence, the duplicate-vector-claim regression and FAT12/FAT16/FAT32 mount
checks. Exact preemption counts vary per run; the boot evidence records them.

## Artifacts

- Candidate ISO: `build/candidate/nova-os-uefi-candidate.iso`
  - Current size, SHA-256, `source_commit` and `source_dirty` are recorded
    in `build/candidate/nova-os-uefi-candidate.json` and the matching
    `.sha256` file.
  - State: built from the clean final closeout commit, six-entry QEMU-tested,
    **not promoted**.
- Known-good ISO: `build/known-good/nova-os-uefi-working.iso`
  - Size: 18,962,432 bytes.
  - SHA-256: `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
  - State: unchanged.

ISO builds are not byte-for-byte reproducible. The candidate manifest is the
authoritative source association. Promotion needs explicit owner approval.

## Limits and next steps

- No physical-hardware validation.
- No SMP, IOMMU, KPTI, demand paging, copy-on-write, writable filesystem,
  general VFS, file syscalls, disk-backed ELF loading, signals or threads.
- FPU/SIMD state is not context-switched; ring-3 SSE is not supported.
- Keyboard support is PS/2 scan-code set 1 only.
- The candidate remains unpromoted.

The next milestone is physical-hardware validation with the existing checklist,
followed by the general VFS and read-only file syscalls. See
[KERNEL-V1-READINESS.md](documentation/reports/KERNEL-V1-READINESS.md),
[TESTING-STRATEGY.md](documentation/testing/TESTING-STRATEGY.md) and
[HARDWARE-VALIDATION-CHECKLIST.md](documentation/hardware/HARDWARE-VALIDATION-CHECKLIST.md).
