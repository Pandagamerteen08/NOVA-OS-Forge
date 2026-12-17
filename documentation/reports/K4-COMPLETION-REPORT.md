# K4 completion report (K4.12 to K4.15)

**Date:** 2026-12-12
**Scope:** user-program loading, syscall boundary, process lifecycle,
reclamation, isolation and K4 close-out.
**Status:** K4.12, K4.13, K4.14 and K4.15 are complete. K4 is formally
complete.
**Repository state:** `main` at `3237c00` plus uncommitted K4.12 to K4.15 work.
The work was not committed or pushed.

> **Current-state note (2026-12-15):** This is the historical K4 close-out
> record. Its sequential-execution and no-filesystem limits describe K4.15.
> Later Kernel v1 work (committed in `3e29367`, CI-verified at `2d5f922`) adds
> concurrent ring-3 preemption, a read-only FAT mount boundary with bounded
> file handles, PS/2 keyboard input and a boot logging sink. See
> [KERNEL-V1-READINESS](KERNEL-V1-READINESS.md),
> [PROJECT-STATUS](../../PROJECT-STATUS.md) and
> [CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md).

## A. Result

| Milestone | Status | Basis |
| --- | --- | --- |
| K4.12 validated ELF64 loader | Complete | 32 validator tests; four ELF images loaded and executed in QEMU; malformed image rejected |
| K4.13 syscall interface | Complete | Documented ABI; 6 calls; page-checked user copies; ring-3 success and rejection tests |
| K4.14 lifecycle and reclamation | Complete | 20 process tests; reusable address-space operations; 279 to 279 frames across four processes and three repeated cycles |
| K4.15 isolation and protection | Complete | Cross-process read/write, kernel, code-write, invalid-opcode and NX-stack faults contained; W^X checked; three QEMU boot modes pass |
| K4 close-out | Complete | Full validation, documentation reconciliation, sizes and this record |

K4 moved the kernel from one hand-built ring-3 program to a reusable, tested
user-process foundation. It did not add general-purpose application support,
POSIX, a filesystem, SMP or a desktop environment.

## B. Implementation

### K4.12 - validated ELF64 loader

`crates/elf` (`nova-elf`) is a host-testable, allocation-free parser. It
validates:

- ELF magic, 64-bit class, little-endian encoding, identification version and
  header version.
- `ET_EXEC`, x86-64, the 64-byte header size and the 56-byte program-header
  size.
- The program-header count and table bounds, with checked arithmetic.
- Each `PT_LOAD` file range and memory range with checked arithmetic.
- `p_memsz >= p_filesz`, non-empty segments and power-of-two alignment.
- Canonical addresses inside the 64 MiB user window at
  `0x0000_0060_0000_0000`.
- No page shared by two segments, which would give the page conflicting
  permissions.
- No page writable and executable.
- An entry point inside an executable segment.
- Rejection of `PT_INTERP` and `PT_DYNAMIC`.

`kernel/src/arch/x86_64/loader.rs` maps each page with explicit user
permissions, copies the file-backed bytes and leaves the zeroed frame for the
`p_memsz` remainder. It creates a four-page non-executable stack at the top of
the window and sets an aligned initial stack pointer. The entry page must be
non-writable and executable.

The executable source is an explicit in-memory byte slice. The boot test builds
valid ELF images from embedded machine code. This is test support, not
filesystem support.

### K4.13 - syscall interface

`crates/syscall` defines the call numbers, results, errors and a pure dispatch
table. `kernel/src/arch/x86_64/syscall.rs` provides the `int 0x80` gate, the
assembly stub, the Rust handler and the copy-in call. The ABI is documented in
[SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md).

The calls are ping, add, version, exit, get-PID and serial write. The ABI
version is `0x040d`. Unknown numbers return a defined error. The error classes
cover an invalid number, invalid pointer, invalid argument, invalid process
state and permission.

`AddressSpace::validate_user_range` checks a whole buffer, not its first byte.
It rejects noncanonical addresses, addresses outside the user window, unmapped
pages and pages without user or write permission. `copy_from_user` copies
through the HHDM only after that walk. `SYS_WRITE` has a 256-byte cap and
rejects a zero length. There is no copy-out call yet at this K4.13 milestone; later ABI `0x0410` adds checked copy-out for surface, keyboard and information calls.

### K4.14 - lifecycle and reclamation

`crates/process` holds a fixed table with monotonic PIDs and six states:
`Created`, `Ready`, `Running`, `Exited`, `Faulted` and `Empty`. It enforces
legal transitions, rejects a second destroy and refuses to destroy a running
process. It has 20 tests.

`kernel/src/arch/x86_64/process.rs` owns the address space. It tracks process
table frames and user data frames separately. It can map, query, protect,
unmap, validate ranges, copy from user and destroy. Shared kernel and HHDM
table frames are not in the owned lists. `destroy` refuses an active root,
releases each owned frame once and reports the count.

`kernel/src/process.rs` joins the process record, the loaded image and the
address space. Create, load, ready, start, exit, fault and destroy are separate
steps. A failure during creation or loading releases the record and frames.
The kernel root is active before teardown.

The test runs four independent images at four bases with separate roots,
stacks and PIDs. It also runs three repeated lifecycle cycles. Each process
with one code page and four stack pages releases five data frames and five
table frames.

### K4.15 - isolation and failure handling

The boot test proves with real hardware faults that:

- A process cannot read another process's virtual base. The page is absent in
  its own tree; error code `0x4`.
- A process cannot write another live process's virtual base, tested in both
  directions; error code `0x6`.
- A process cannot read the kernel image; error code `0x5`.
- A process cannot write its read-only code page; error code `0x7`.
- `UD2` produces vector 6 and ends only that process.
- Execution from the non-executable stack produces error code `0x15` and ends
  only that process.

The exception entry distinguishes ring 3 with a live loaded process from ring
0. A contained user fault records vector, error code, CR2, RIP and a status,
marks the process `Faulted`, restores the kernel root and resumes the saved
boot context. A ring-0 fault keeps the fatal path and halts.

W^X is applied per page: ELF W+X is rejected, code is read-only and executable,
data and stacks are writable and NX, and the K4.10 fixed code page is made
read-only before ring 3. TLB entries are flushed after each root change.

The boot test checks that the scheduler does not reschedule a finished task and
that a destroyed space is not active.

## C. Verification

### Host checks

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo check --workspace --target x86_64-unknown-none` | Pass |
| `cargo test --workspace` | 522 passed, 0 failed |
| `cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings` | Pass |
| `cargo clippy --workspace --target x86_64-unknown-none -- -D warnings` | Pass |
| `nova check` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass, with 4 new source files untracked and excluded until staged |

Test counts relevant to this work:

| Crate | Tests |
| --- | ---: |
| `nova-elf` | 32 |
| `nova-process` | 20 |
| `nova-syscall` | 9 |
| `nova-sched` | 22 |

### QEMU

All three supported boots pass:

| Boot | Result |
| --- | --- |
| Normal | Pass |
| Exception test (`UD2`, IST gates) | Pass |
| Page-fault test | Pass |

Normal-boot user-process evidence:

```text
[LOADER] Frames before processes: 279
[PROCESS] Created PID 1: entry 0x6000000000, stack 0x6004000000, segments 1, pages 5
[PROCESS] Created PID 2: entry 0x6001000000, stack 0x6004000000, segments 1, pages 5
[PROCESS] Created PID 3: entry 0x6002000000, stack 0x6004000000, segments 1, pages 5
[PROCESS] Created PID 4: entry 0x6003000000, stack 0x6004000000, segments 1, pages 5
[LOADER] ELF64 images validated and mapped: 4.
[PROCESS] Address-space map, protect and unmap passed.
[ISOLATION] Private code frames differ and cross-process bases are unmapped.
[ISOLATION] Code pages are read-only and executable; stacks are non-executable.
[PROCESS] PID 1 status 7, state Exited
[ISOLATION] Vector: 0xe, error: 0x4, address: 0x6000000000, RIP: 0x600100002e
[PROCESS] PID 2 status 9223372036854775822, state Faulted
[ISOLATION] PID 2 could not read PID 1's memory.
[ISOLATION] Vector: 0xe, error: 0x5, address: 0xffffffff80000000, RIP: 0x6002000007
[ISOLATION] User code cannot read the supervisor-only kernel image.
[ISOLATION] Vector: 0xe, error: 0x7, address: 0x6003000000, RIP: 0x600300000a
[ISOLATION] A write to the read-only code page was rejected.
[ISOLATION] Vector: 0xe, error: 0x6, address: 0x6000000000, RIP: 0x600390300a
[ISOLATION] Vector: 0xe, error: 0x6, address: 0x6001000000, RIP: 0x600390400a
[PROCESS] Destroyed PID 1, released 10 frames.
[PROCESS] Destroyed PID 2, released 10 frames.
[ISOLATION] Cross-process writes were rejected.
[ISOLATION] Invalid user instruction terminated the process.
[ISOLATION] Execution from the non-executable stack was rejected.
[LOADER] Malformed ELF64 image rejected; no frames remain.
[PROCESS] Frames after processes: 279
[PROCESS] All process frames were reclaimed.
[PROCESS] Repeated lifecycle cycle 1 reclaimed all frames.
[PROCESS] Repeated lifecycle cycle 2 reclaimed all frames.
[PROCESS] Repeated lifecycle cycle 3 reclaimed all frames.
[PROCESS] Repeated lifecycle cycles passed.
[LOADER] Loader, syscall, lifecycle and isolation tests passed.
NOVA-ELF-A
```

Syscall tests also reject a kernel pointer, a noncanonical pointer, a zero
length, an unmapped cross-page buffer and an unknown number from ring 3. The
switch, preemption and tick tests pass after the process tests. The normal boot
reports 5 ticks at 99 Hz.

### Not run or not applicable

- Physical-hardware boot: not available and not claimed.
- SMP or concurrent user-process isolation: not supported; the test is
  sequential.
- Filesystem, dynamic-linker and POSIX tests: those subsystems do not exist.
- Out-of-memory injection: the allocator has no injection hook. Capacity limits
  and partial-load cleanup are exercised instead.
- macOS QEMU boot: not run in this environment. Host checks and the repository
  tooling are cross-platform, but this close-out did not execute them on macOS.

## D. Security and memory review

**ELF input.** Every field is read with checked offsets and sizes. All offset,
size and address arithmetic is checked. File bounds are enforced before a read.
Unsupported type, machine, encoding, version and segment flags are rejected.
Addresses must be canonical and inside the user window. A page cannot be
mapped twice with conflicting permissions. The entry must be executable and
non-writable. A malformed image leaves no mapped frame.

**User pointers.** No syscall dereferences a user pointer. A canonical and
window check runs first, then a page walk requires `PRESENT` and `USER` on
every page. A write requires `WRITABLE`. Lengths are bounded and checked for
overflow. A copy uses the checked physical translation through the HHDM.
Validation and copy run with interrupts off on a single processor, so the
mapping cannot change under the copy.

**Address-space isolation.** Each process has its own root. It copies the
kernel and HHDM root entries, so those mappings are shared and supervisor-only.
User pages live in a private low-half chain. Process tests show that another
process's base is absent in the current tree, for both read and write. They
show that destroying one space does not touch the shared kernel frames or
another process's frame list.

**W^X.** A segment cannot be writable and executable. Loader pages get only
the requested permissions. Code is read-only and executable; data and stacks
are NX. Page permission changes use the page tables and a TLB flush. The
K4.10 fixed code page is protected before ring 3.

**Faults.** A ring-3 fault with a live loaded process is contained and
recorded. The process is not rescheduled. A ring-0 fault is fatal. The kernel
never treats its own fault as a user-process error.

**Reclamation.** Each space tracks the table frames and data frames it owns.
Destroy requires the root to be inactive, releases each tracked frame once,
and the allocator checks for double frees. Shared kernel table frames are
excluded by construction. Four images, a temporary operations space, two
fault-only images, a malformed image and an oversized image, plus three
repeated cycles, all return the allocator to 279 frames.

**Storage capacity policy.** The decimal SI and binary IEC policy, and the
separation of physical, partition, filesystem, reserved, used and available
capacity, remains recorded in
[STORAGE-ARCHITECTURE](../storage/STORAGE-ARCHITECTURE.md). No storage
subsystem was added in K4.

## E. Limits and technical debt

- One processor. User processes run sequentially; the boot test does not prove
  concurrent multitasking or process-to-process isolation under preemption.
- Kernel mapped in every user space. KPTI is not implemented.
- Four process slots, 40 table frames and 128 data frames per space.
- No filesystem source, dynamic linker, shared libraries, ASLR, demand paging
  or copy-on-write.
- No process-creation syscall, wait, signals, threads or floating-point state.
- User pages are never shared, so frame ownership is a list rather than a
  reference count. Shared user mappings will need reference counting.
- No out-of-memory injection and no heap allocation for process records.
- TLB invalidation flushes all contexts instead of one address space.
- Kernel stack is a single TSS ring-0 stack; nested user faults are not
  supported.
- No sanitizers or fuzzing for the ELF parser; its malformed-input tests are
  hand-built.
- The candidate ISO is built, not installed. Physical hardware and the
  installer path were not tested.
- K4.12 to K4.15 work is uncommitted, as required for this assignment. Four new
  source files are untracked, so the language summary excludes them until they
  are staged.

## F. Build and ISO

| Artifact | K4.15 | K4.11 baseline | Change |
| --- | ---: | ---: | ---: |
| `nova-kernel` | 3,165,200 bytes | 2,863,632 bytes | +301,568 bytes (+10.5%) |
| ISO staging root | 6,716,846 bytes | not recorded | - |
| Candidate ISO | 7,102,464 bytes | 6,801,408 bytes | +301,056 bytes (+4.4%) |

The kernel accounts for nearly all of the growth: the ELF validator, loader,
process table, address-space operations, isolation images and their diag-
nostics. The ISO contains the kernel, the Limine UEFI CD payload (3,145,728
bytes), `BOOTX64.EFI` (405,504 bytes) and `limine.conf` (414 bytes). No debug
information was stripped and no build artifact was deleted.

The ISO size is not the installed-system size and is not a storage-capacity
claim.

## G. Documentation changes

- `README.md`: K4.12 to K4.15 summary, feature table, corrected "what does not
  exist", corrected verification limits, document links.
- `PROJECT-STATUS.md`: K4 baseline, new rows for loader, syscalls, lifecycle and
  isolation, corrected scheduler/user-mode row, K4 close-out evidence and sizes.
- `ROADMAP.md`: K4.15 baseline, Phase 2 status, detailed K4.12 to K4.15 records,
  K4 completion and the next milestone.
- `CHANGELOG.md`: K4.12 to K4.15 entry.
- `documentation/processes/PROCESS-MODEL.md`: rewritten for the loader,
  lifecycle, address-space operations, isolation, fault policy, evidence and
  limits.
- `documentation/syscalls/SYSCALL-ENTRY.md`: rewritten for the ABI, six calls,
  errors, pointer rules, entry path, tests and limits.
- `documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md`: current implementation
  boundary and Phase 3 direction.
- `documentation/memory/KERNEL-VIRTUAL-LAYOUT.md`: user window, process roots
  and teardown boundary.
- `documentation/testing/TESTING-STRATEGY.md`: current test counts, isolation
  evidence and limits.
- `documentation/README.md`: updated descriptions and this report.
- `documentation/reports/K4-COMPLETION-REPORT.md`: this record.

## H. Next milestone

The next architectural milestone is the **Phase 3 device-resource and driver
foundation**: ACPI FADT/DSDT/MCFG parsing, PCI ECAM, validated BAR ownership, an
interrupt-resource handoff to a minimal driver framework, and one read-only
block-device path on a disposable QEMU disk.

Purpose: give devices owned MMIO, I/O and interrupt resources before a storage
stack or a real driver is attempted. This is the prerequisite for the Phase 4
storage and filesystem sequence.

Prerequisites that now exist: physical frame allocation, NOVA-owned page
tables, kernel protection and heap, APIC/IOAPIC routing, the IRQ registry,
timer and preemption, and a tested user-process boundary.

Dependencies still missing: ACPI namespace evaluation (AML), PCI ECAM, BAR
validation, DMA constraints, device ownership in the kernel object model, and
storage/firmware interfaces.

This milestone was not started under the K4 assignment. K4 is complete; this is
the next planned phase, not an implemented capability.

[Back to top](#k4-completion-report-k412-to-k415)
