# NOVA OS Testing Strategy

## General rule

Every subsystem must define what is tested, how it is tested, and what a
passing result means. A successful build is not proof of runtime correctness.
A host test is not a QEMU boot, and a QEMU boot is not physical-hardware proof.
State every check as **PASS**, **FAIL** or **NOT RUN**.

## Current evidence status (2026-12-16)

| Category | Status |
| --- | --- |
| Host-tested | **PASS (scheduler blocking pass, 2026-12-16)** — 1,214 workspace tests passed with 0 failures (`cargo test --workspace --exclude nova-kernel -j 1`), including 44 `nova-sched`, 29 `nova-process` and 64 `nova-drivers` tests. Formatting, host and freestanding checks, all Clippy variants, `nova verify` (including media integrity), `nova links`, badge check, Markdown lint and 114 Python tooling tests passed. |
| QEMU-tested | **PASS** — the six-entry suite passed on 2026-12-16 against the clean candidate ISO built from `2080ca0` (`source_dirty: false`; 23,678,976 bytes, SHA-256 `f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`), including the blocking, sleep, idle, cleanup-while-sleeping, cleanup-while-blocked and MXCSR tests. The candidate is unpromoted. |
| CI-verified | **PASS (recorded at `1e72a6b`)** — GitHub Actions run `49893573628` passed all six jobs; later commits have their own tracked runs. Earlier baseline `226c515` run `49840335323` is historical; the scheduler-blocking commits are validated locally and their pushed run is tracked by the validation workflow. |
| Physically hardware-tested | **NOT RUN** — all hardware checklist items remain open. |
| Deliberately deferred | SMP, per-CPU state, kernel threads, signals, KPTI, IOMMU confinement, demand paging, copy-on-write, writable filesystems, general VFS/file syscalls, disk-backed ELF loading, networking, audio, GPU acceleration and desktop. |

Markdown lint runs after documentation changes are staged.

## Current automated checks

The checks run locally and in the `NOVA OS Validation` workflow:

- Rust formatting: `cargo fmt --all -- --check`.
- Host check: `cargo check --workspace --exclude nova-kernel`.
- Freestanding check: `cargo check --workspace --target x86_64-unknown-none`.
- Host Clippy: `cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings`.
- Freestanding Clippy: `cargo clippy --workspace --target x86_64-unknown-none -- -D warnings`.
- Test-kernel Clippy: `block-test`, `exception-test` and `page-fault-test`
  features for `nova-kernel` on `x86_64-unknown-none`, each with
  `-D warnings`.
- Host tests: `cargo test --workspace --exclude nova-kernel`.
- Python tooling: `python -m compileall -q core` and
  `python -m unittest discover -s core -p 'test_*.py'`, including badge
  generation/state tests, language-classification tests and media checks.
- Repository verification: `python core/cli.py verify`. This includes internal
  Markdown link and heading-anchor checks from `core/links.py`, the offline
  custom badge check and the offline media-integrity check from `core/media.py`.
- Link check: `python core/cli.py links`.
- Custom badge check: `python core/cli.py badges --check` validates the badge
  snapshot, deterministic SVGs, SVG safety, inventory and badge README without
  network access.
- Markdown lint: `npx --yes markdownlint-cli2@0.24.2` with the tracked
  `.markdownlint-cli2.jsonc` configuration.
- ISO build and QEMU suite: `python core/cli.py build` and
  `python core/cli.py boot-test --all`. Routine local runs leave no persistent
  logs or build reports: temporary QEMU logs are cleaned after each run and
  failure diagnostics print to the terminal. Use explicit `--report PATH`,
  `--report-dir DIR`, `--show-serial` or `--serial-log PATH` for deliberate
  local diagnostics/evidence. The passing six-entry suite writes one
  validation record at
  `build/candidate/nova-os-uefi-candidate.validation.json`; CI uploads the
  candidate manifest, checksum and validation record, and relies on Actions
  logs for diagnostics.

## QEMU suite

One consolidated development ISO has four Limine menu entries: `normal`,
`exception`, `page_fault` and `block`. The `driver` and `dma` tests boot the
normal kernel with an emulated QEMU `edu` device. The full suite therefore has
six tests: normal, exception, page_fault, block, driver and dma. The `driver`
and `dma` checks are not separate kernel images or Limine entries.

The required serial markers live in `core/boot_markers.json`. Both the Python
harness and its platform launchers use that file, and `nova verify` checks the
manifest.

### Normal entry

The normal entry checks:

- serial liveness, boot identity, paging and kernel-root state;
- syscall ABI and user-pointer validation, including malformed pointers and a
  ring-3 `RFLAGS.NT` attempt;
- two concurrent ring-3 processes with separate address spaces under timer
  preemption, stable PIDs, PID-derived exit codes 24 and 25, `DF=1` write
  regression output, kernel-root restoration and frame reclamation;
- per-task x87/SSE state isolation (`XMM0`, `MXCSR`, x87 control word) across
  preemption;
- bounded `SYS_SPAWN`/`SYS_WAIT`/`SYS_YIELD` lifecycle, exact parent-PID checks
  and descendant reclamation on parent exit or fault;
- contained user faults: a live timer-frame test with an invalid user stack
  pointer, and a corrupted saved-slot resume frame rejected before restore;
- free-frame stability across process tests;
- duplicate IRQ vector-claim regression markers;
- PS/2 keyboard initialization, IRQ routing, QEMU-injected key sequence and
  counter checks;
- bounded boot logging records;
- framebuffer rendering markers;
- native Terminal launch, single instance, Ctrl+Alt+T and ten registered
  commands (`help`, `clear`, `version`, `about`, `echo`, `history`, `system`,
  `memory`, `processes`, `uptime`), including quoting, editing, history,
  completion, clear and unavailable-vs-zero output behavior;
- the 43-check ring-3 security probe covering malformed and unauthorized
  surface, keyboard and read-only information syscalls, including the compact
  checks for `SYS_SYSTEM_INFO`, `SYS_MEMORY_INFO`, `SYS_PROCESS_INFO` and
  `SYS_UPTIME_INFO`.

The harness requires exactly two contained concurrent-user fault records: one
for the invalid live timer frame and one for the corrupted saved-slot frame.

### Exception and page-fault entries

The `exception` entry executes a controlled invalid opcode and checks the
vector, error code, saved state and IST stack probes. The `page_fault` entry
reads an unmapped canonical address and checks vector 14, CR2, RIP and every
decoded error-code field. Ring-0 faults remain fatal.

### Block entry

The block entry boots with a disposable read-only test disk. It checks ATA PIO
identification and reads, GPT primary and backup headers, partition geometry
and payload checksums, FAT12/FAT16/FAT32 metadata and tables, directory
enumeration and long names, file-content reads, absolute path resolution and
the read-only mount boundary with bounded file handles. The harness compares
results with independent expected data and requires the disposable image
SHA-256 to be unchanged. Ordinary boot must not emit `[ATA]`, `[STORAGE]`,
`[GPT]`, `[PARTITION]` or `[FAT]` markers.

### Driver and DMA entries

The `driver` entry verifies PCI discovery, `edu` device matching, BAR mapping,
MSI delivery and interrupt acknowledgement. The `dma` entry adds a validated
4 KiB DMA round trip through the trusted test device. Neither entry uses
physical hardware.

## Continuous integration

The workflow `.github/workflows/rust-check.yml` has six jobs:

1. Host checks on Windows.
2. Host checks on Ubuntu.
3. Host checks on macOS.
4. Consolidated QEMU boot validation on Windows.
5. Consolidated QEMU boot validation on Linux.
6. FreeBSD tooling check, advisory (`continue-on-error: true`).

The host jobs run tooling syntax and help, host and freestanding checks,
formatting, workspace tests, structure verification, link checks, shared
tooling tests, Clippy variants and — on Ubuntu — the offline custom badge
check and Markdown lint. The boot jobs build the ISO and run
all six QEMU tests.

A green run is evidence only for the commit it ran on. The current tracked
evidence is in [EVIDENCE-INDEX](../reports/EVIDENCE-INDEX.md); any later commit
needs its own run.

## Test layers

- Unit tests for portable logic.
- Integration tests for subsystem boundaries.
- Emulator tests for boot, devices and kernel behavior.
- Failure-injection tests for cleanup and teardown error paths.
- Regression tests for previously fixed defects.
- Physical hardware tests for validated machine and firmware combinations.

## Process and isolation evidence

A passing process test must show behavior, not only a success return:

- A valid ELF image maps, copies its bytes, reaches ring 3 and exits with the
  expected status.
- Malformed ELF inputs are rejected before mapping and leave the allocator
  count unchanged.
- Invalid user pointers, kernel pointers, noncanonical pointers, unmapped
  cross-page buffers, invalid lengths and unknown syscall numbers return
  defined errors and the kernel continues.
- Cross-process reads and writes, kernel reads, writes to read-only code, `UD2`
  and execution from the NX stack terminate only the offending task.
- W^X is checked through the process page tables.
- Parent exit or fault reaps the descendant subtree; `SYS_GETPPID` reports the
  exact parent; failed cleanup is retried without leaking the task slot or
  address-space slot.
- The allocator frame count returns to its previous value after process tests.
- Ring-0 faults remain fatal.
- The switch, preemption and timer checks still pass after process teardown.

The concurrent test proves independent execution, preemption, per-task FPU/SSE
state and cleanup on one processor. It does not prove preemptive isolation
under SMP.

Scheduler blocking tests on the normal entry prove that a blocked keyboard
reader yields to a survivor task, injected IRQ input wakes only the exact
owner, the event is copied in resume context and popped once, a copy fault
keeps the event queued, ownership revocation returns `ERROR_PERMISSION`, a
corrupted blocked frame and corrupted saved MXCSR are contained as one vector-0xd
task fault each, a timed sleeper wakes after its deadline, a parent wait enters
the dedicated idle loop, parent-exit cleanup cancels a sleeping descendant's
wait and rejects a simulated late expiry, and every test returns the allocator
to its baseline frame count. The harness also rejects the manual-boot timeout
fallback marker so automated QEMU runs require injected keyboard input. Host
tests in `nova-sched` cover stale wakes, keyboard wake matching, copy failure,
revocation and re-blocking policy.

## Current test limits

- No fuzzing or sanitizer run for the ELF parser.
- No OOM stress campaign. Capacity limits, release-failure injection and
  retryable teardown paths have focused host tests.
- No physical-hardware run; the
  [hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
  lists the open tests.
- FPU/x87/SSE state is switched eagerly and checked in QEMU under preemption;
  `#XM` and `#MF` have no dedicated QEMU test.
- NMI, double-fault and machine-check delivery remain unverified.
- Cleanup-while-waiting QEMU coverage handles a `Sleeping` descendant; cleanup
  of a descendant blocked on `KeyboardInput`/`ChildExit` uses the same path and
  host-tested wait policy, without a separate QEMU case.
- The blocking-input test depends on monitor-injected keyboard timing; the key
  hold is short and ownership grants clear the queue, but timing remains an
  emulator assumption.
- Single processor only; no SMP, IOMMU, KPTI, demand paging or copy-on-write.

## Storage test priorities

- Capacity conversion and integer overflow.
- GPT parser rejection paths, both-copy validation and bounded partition views.
- FAT12/FAT16/FAT32 metadata, tables, chains, directories, long names, file
  reads, path resolution and the read-only mount boundary.
- Large disks above 2 TB and MBR-only layouts remain unsupported or untested.
- Interrupted writes, external-device removal, recovery and read-only media on
  physical hardware.
- Mount cache and VFS namespace tests, then disk-backed ELF loading.

## Architecture test priorities

Each CPU port must test boot, memory management, exceptions, interrupts,
timers, atomic operations and context switching on its own target.

## Compatibility test priorities

Record the exact application version, runtime dependencies, hardware,
configuration and observed result. Do not generalize one successful
application test into full format compatibility.

[Back to top](#nova-os-testing-strategy)
