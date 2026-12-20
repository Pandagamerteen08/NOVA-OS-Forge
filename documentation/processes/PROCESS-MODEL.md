# User process model (K4.11 to K4.15)

**Status:** K4.11 through K4.15 complete and QEMU-verified on 2026-12-12.
**Updated 2026-12-17:** Per-process generation-tagged handle tables, bounded
synchronous copy-through IPC, and a minimal ring-3 supervisor/storage-service
bootstrap now run on this process foundation. Ordinary processes keep the
16 KiB stack; the trusted storage service receives an explicit 8-page (32 KiB)
stack through `loader::load_with_stack`/`process::create_child_with_stack`.
`ServiceControl` handles are kernel-granted only to the supervisor; block
handles are granted only to the trusted storage service, and IPC state is
released deterministically on exit/fault/cleanup. The kernel still loads all
images from embedded in-memory ELF bytes; there is no disk-backed executable
loader yet (Stage E boundary only).
**Current state (2026-12-16):** A bounded two-process timer-preemptive test runs
on top of this foundation (see
[CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md)).
The scheduler now also supports validated `Blocked`/`Sleeping` waits with fixed
per-slot descriptors, keyboard IRQ wake-only wakeup, resume-context keyboard
copy, a dedicated idle stack and cleanup that cancels waiting descendants and
rejects stale wakes. Parent exit or fault reaps the descendant subtree,
`ProcessTable::destroy` rejects a process that still has children, failed
cleanup is queued and retried, and the scheduler task slot is released before
process destroy. The K4 close-out evidence and limits below are preserved as the
original milestone record.

[![NOVA OS kernel: Rust no_std](../../assets/badges/static/kernel-rust.svg)](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
[![NOVA OS security: validated syscall boundary](../../assets/badges/static/security-boundary.svg)](../syscalls/SYSCALL-ENTRY.md)
[![NOVA OS validation status](../../assets/badges/generated/validation-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)

NOVA moved from one hand-built ring-3 program to a tested user-process
foundation:

- K4.11 gave one process its own page-table root.
- K4.12 added a validated ELF64 loader.
- K4.13 added a documented syscall boundary and user-pointer checks.
- K4.14 added reusable lifecycle, address-space and frame-reclamation code.
- K4.15 added isolation, write-xor-execute and controlled user faults.

The sequential process tests still execute one process at a time on one
processor. A separate bounded concurrent test runs two ring-3 processes with
timer-driven preemption, separate CR3 roots, per-task eager `FXSAVE`/`FXRSTOR`
x87/SSE state and frame reclamation. Bounded `SYS_SPAWN`, `SYS_WAIT`,
`SYS_YIELD` and `SYS_GETPPID` support child creation and reaping with exact
parent records. Parent exit or fault reaps its descendant subtree, and a failed
address-space teardown is queued for retry instead of leaving a task or slot
stuck. NOVA does not claim a general multitasking process service, signals,
threads or SMP.

## Ownership boundary

| Layer | Owner | Responsibility |
| --- | --- | --- |
| `nova-process` | Host-testable records | PIDs, states, exit status and legal transitions |
| `nova-elf` | Host-testable parser | ELF64 header, segment, permission and address validation |
| `kernel::arch::x86_64::process` | Kernel | Address-space roots, user mappings, pointer checks and frame release |
| `kernel::arch::x86_64::loader` | Kernel | Maps a validated plan, copies bytes and creates the stack |
| `kernel::process` | Kernel | Joins a process record, an ELF image and one address space; owns descendant cleanup and retry queue |
| `nova-sched` | Host-tested policy | Task kind, state and round-robin selection |
| `kernel::sched` | Kernel | User task entry, sequential path, exit/fault routing and delegation to the concurrent path |
| `kernel::user_sched` | Kernel | Bounded two-process concurrent scheduler: own task slots, saved user frames, CR3 switch, timer preemption, cleanup retry and frame validation |

A scheduler task is not a process. The task record controls selection. The
process record controls lifecycle, PID and memory ownership. One user task is
active for one process run.

## User address space

The approved user window is 64 MiB:

| Range | Contents | Permissions |
| --- | --- | --- |
| `0x0000_0060_0000_0000` to `+64 MiB` | ELF load segments | Per segment, user accessible |
| Last 4 pages of the window | Default user stack | Read/write, no execute |
| Last 8 pages of the window (storage service only) | Trusted service stack | Read/write, no execute |
| Everything else in the window | Unmapped unless loaded | Not present |

The stack top is `0x0000_0060_0400_0000`. The default stack is 4 pages (16 KiB)
and the trusted storage service uses 8 pages (32 KiB), still ending at the
fixed stack top and checked against loaded segments by the loader. The initial
`rsp` is 16-byte aligned. The stack is not growable. An access beyond its mapped
pages faults.

Each process root copies the kernel, HHDM and APIC MMIO root entries from the
active kernel tree. The APIC MMIO entry is required so a timer interrupt can
send its local APIC end-of-interrupt while ring 3 is active; it stays
supervisor-only. `AddressSpace::verify` checks all three shared entries. The
process cannot change them because they need ring 0. Kernel code, kernel data,
kernel stacks, the HHDM and the APIC registers stay reachable after the CR3
switch. The kernel image remains supervisor-only in every user space.

The root also owns every page-table frame below the user window. A destroyed
space releases those tables and its data frames. Shared kernel table frames are
never in the owned list and are never released. Address-space traversal touches
only owned table frames and owned user leaf frames, and rejects a non-present
leaf with nonzero address bits. Reads of shared tables require membership in
the active owned tree, alignment and canonical HHDM coverage.

## ELF64 loader

`nova-elf` accepts 64-bit, little-endian, `ET_EXEC`, x86-64 images with static
`PT_LOAD` segments. It rejects:

- Bad magic, class, encoding, identification version or header version.
- A non-executable type, a non-x86-64 machine or a wrong header size.
- A wrong program-header size, zero headers, too many headers or a table
  outside the file.
- File offsets or sizes outside the image, including checked-add overflow.
- `p_memsz < p_filesz`, an empty segment or an invalid alignment.
- A noncanonical address, an address outside the user window or a kernel-range
  address.
- A writable and executable segment.
- Two segments that share a page, which would give one page conflicting
  permissions.
- A missing executable segment or an entry point outside an executable
  segment.
- `PT_INTERP` or `PT_DYNAMIC`, because interpreters and dynamic linking are not
  supported.

The loader maps one page at a time, copies only the file-backed bytes and keeps
the rest of each page zero. The physical frame is zeroed when it is allocated,
so bytes beyond `p_filesz` are zero even when a segment shares a page with file
data. It creates the non-executable stack and requires the entry page to be
non-writable and executable.

The executable source is an explicit in-memory `&[u8]`. The normal production
boot embeds the supervisor, startup, storage-service and Terminal ELF files in
kernel `.rodata` and loads them through the same validated loader. The storage
probe is embedded only in the isolated `storage-probe-test` diagnostic build;
the production kernel contains no probe image or launch path. The loader
has `load_with_stack` so the kernel-only service spawn path can give the
trusted storage service its 8-page stack; ordinary `SYS_SPAWN` and all other
processes use the default 4-page stack. `MAX_IMAGE_BYTES = 512 KiB` for kernel
service loading; `SYS_SPAWN` keeps its existing 16 KiB cap.

**Stage E status (partial):** the trusted ring-3 storage service now owns the
read-only mount, namespace and bounded file-read IPC interface (open, read,
close, stat, directory listing). The isolated `storage_probe` diagnostic test
exercises that interface with a disposable disk; the production supervisor only
queries real volume state and reports no-device/unavailable gracefully. The
kernel still has no executable loader that consumes that interface. A secure
disk-backed loader still needs a kernel/trusted path that streams a bounded
ELF image from the service over IPC (or a trusted loader service), keeps the
current `nova-elf` validation, W^X, address-space isolation and 512 KiB image
cap, and grants only explicitly authorized object capabilities to the loaded
process; the open filesystem protocol alone does not grant execution
authority. No disk-backed execution is claimed.

## Lifecycle

| State | Meaning | Allowed next state |
| --- | --- | --- |
| `Created` | Record exists, image not ready | `Ready`, `Empty` |
| `Ready` | Image loaded, task assigned | `Running`, `Empty` |
| `Running` | Started process; CPU is in ring 3, or parked in `SYS_WAIT`/`SYS_KEY_READ` with scheduler task `Blocked` (or internal `Sleeping`); snapshot still reports `Running` | `Exited`, `Faulted` |
| `Exited` | Normal exit recorded | `Empty` |
| `Faulted` | Controlled user fault recorded | `Empty` |
| `Empty` | Slot is free | `Created` |

A process waiting in `SYS_WAIT` or `SYS_KEY_READ`, or in the internal test-only
sleep state, keeps `ProcessState::Running` while its scheduler task is
`Blocked` or `Sleeping`; this preserves ABI `0x0410`, so the process snapshot
still reports state code 3 for it.

`nova-process` implements and host-tests these rules. It rejects a duplicate
destroy, a second start, destruction of a running process and destruction while
children remain (`HasChildren`). Parent exit or fault reaps the descendant
subtree before destroying the parent. PIDs increase monotonically and are not
reused; a destroyed slot can hold a new PID.

The kernel returns to the kernel root before it calls `destroy`. A tree that is
still active is rejected. Every user frame and table frame must be released
before the record is cleared. When release fails, the record and address-space
slot stay intact, the PID is queued for cleanup retry, and the scheduler releases
its task slot through `release_task_for_cleanup` before `destroy` is attempted.
`try_destroy_cleanup` retries queued cleanup; a missing PID is not queued or
treated as a new error. The allocator's `allocated_frames` count is checked
before and after the tests.

## Syscall boundary

The ABI and call table are in
[SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md). The process-relevant calls are
`SYS_EXIT`, `SYS_GETPID`, `SYS_GETPPID`, `SYS_SPAWN`, `SYS_WAIT`, `SYS_YIELD`
and `SYS_WRITE`. `SYS_GETPPID` returns the exact parent PID recorded at spawn,
or `0` for a root process, with the error ABI unchanged. A no-runnable yield or
wait path is contained as a user fault instead of leaving the task `Running`.

A user pointer is never used directly. `AddressSpace::validate_user_range`
walks every page in the range and requires the user bit and, for a write, the
writable bit. `copy_from_user` then copies through the HHDM. It rejects
noncanonical addresses, addresses outside the window, unmapped pages and
read-only pages. A buffer that crosses a page boundary is checked page by page.

The current writer path reads user memory for `SYS_WRITE` and `SYS_SPAWN`; ABI
`0x0410` also has checked `copy_to_user` paths for `SYS_SURFACE_INFO`,
`SYS_SURFACE_PRESENT`, `SYS_KEY_READ` and the four read-only information calls
(13-16). A pointer is checked immediately before the copy and the process
cannot run concurrently on another processor, so no separate lock is used.

## Fault policy

A fault from ring 3 with a live loaded process is contained:

1. The exception entry records the vector, error code, CR2 and RIP.
2. The process becomes `Faulted` with status `0x8000_0000_0000_0000 | vector`.
3. In the sequential path the kernel root returns and the saved boot context
   resumes. In the concurrent path the task is finished and the next ready task
   or the boot context resumes after CR3 is restored.
4. A corrupt saved resume frame is rejected before `FXRSTOR`/`iretq` and is
   contained as a user fault. The QEMU saved-slot test logs
   `[SCHED] Saved slot frame rejected before resume.` and verifies that its
   frames are reclaimed. `finish_to_boot` terminates and detaches a still-
   `Running` active user task before returning to boot.
5. The boot test checks the fault and destroys the process.

A fault from ring 0 keeps the fatal kernel path. The handler prints the full
exception and halts. Kernel corruption is never reported as an ordinary user
error.

The isolation tests produce real faults:

- A process reads another process's virtual base, which is unmapped in its own
  tree. Error code `0x4` (user, not present).
- A process writes another live process's virtual base, in both directions.
  Error code `0x6` (user, write, not present).
- A process reads the kernel image. Error code `0x5` (present, user).
- A process writes its read-only code page. Error code `0x7` (present, write,
  user).
- A process executes `UD2`. Vector 6.
- A process executes a byte on its non-executable stack. Error code `0x15`
  (present, user, instruction fetch).

## Write-xor-execute

- ELF segments that request write and execute are rejected before mapping.
- Loader code pages are read-only and executable.
- Loader data pages are writable and non-executable.
- The user stack is writable and non-executable.
- The K4.10 fixed code page is copied while writable, then its writable bit is
  cleared before ring 3.
- The boot test checks the leaf permissions through the process tree.

x86-64 has no execute-only page. A readable code page is the strongest
available form of read/execute user memory.

## Reusable address-space operations

`AddressSpace` provides:

- Create an empty space with shared kernel mappings.
- Map a new zeroed user page with explicit permissions.
- Query one translation and its permissions.
- Change page permissions.
- Unmap one page and release its data frame.
- Validate a user range.
- Copy from user memory.
- Verify the shared root entries.
- Destroy the space and release owned frames.

The boot test maps, protects, unmaps and destroys a temporary space. It checks
the translation before and after each step and checks that the allocator count
returns to its starting value.

## Evidence

K4 close-out QEMU boot:

Selected QEMU lines. Frame and teardown lines are shown in their actual order;
unrelated lines are omitted.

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
```

Status `9223372036854775822` is `0x8000_0000_0000_000e`, the fault status for
vector 14.

Each process with one code page and four stack pages released 5 data frames
and 5 table frames. Four process images plus the temporary operations space,
four further fault-only images, the malformed image and the oversized image all
returned the allocator to 279 allocated frames. Three further create/run/destroy
cycles did the same.

Later local concurrent evidence before the final clean candidate: one normal
QEMU boot printed two processes, 107 user preemptions, exit codes 24 and 25,
kernel root active and all concurrent process frames reclaimed, followed by
`[SCHED] Concurrent user process test passed.` The same normal boot recorded
spawn counters `spawned=7, waited=7, yielded=1`, orphan counters `cycles=4,
reaped=4, failed=0`, the invalid live timer-frame test and the invalid saved-slot
test, with two contained concurrent-user faults and reclaimed frames. Exact
preemption counts vary per run.

## Tests

| Check | Result |
| --- | --- |
| Host workspace tests recorded on 2026-12-16 (scheduler blocking pass) | 1,214 passed, 0 failed |
| `nova-process` | 29 tests |
| `nova-sched` | 44 tests, including wait descriptors, keyboard wake matching, stale wakes, copy failure and revocation decisions |
| K4 close-out `cargo test --workspace` (historical) | 522 passed, 0 failed |
| Host Clippy, all targets except the kernel, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| Normal QEMU boot | Pass |
| Exception QEMU boot | Pass |
| Page-fault QEMU boot | Pass |
| Block, driver and DMA QEMU boots | Pass |

## Limits

- Four process slots, 8 task slots, 40 table frames and 128 user data frames
  per space. Limits fail with an explicit error. The normal steady service set
  is 3 processes (supervisor, storage service and neutral session, or
  supervisor, storage service and Terminal after Ctrl+Alt+T; the probe is
  reaped before the neutral session starts). Check the recorded validation
  record for measured frame use; the 280-frame kernel baseline is unchanged. See [KERNEL-VIRTUAL-LAYOUT](../memory/KERNEL-VIRTUAL-LAYOUT.md).
- Per-process handle tables have 32 generation-tagged slots; kernel tables
  have 8 endpoints and 8 one-shot replies. Only endpoints transfer, and a
  transfer can only pass a rights subset. The storage service owns 8 open-file
  slots, 8 open-directory slots and a 64-entry directory cache in its image
  pages, with no heap allocation.
- The sequential tests still run one process at a time. A separate bounded
  concurrent path runs two ring-3 processes under timer preemption with saved
  frames, separate CR3 roots, per-task `FxSaveArea` x87/SSE state and frame
  reclamation; see
  [CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md).
  It reuses one shared TSS RSP0 stack while a task is running in ring 0; gates
  clear IF, a blocked task abandons that stack, and the only interrupt-enabled
  kernel sequence is the contiguous `sti; hlt; cli` on the dedicated 16 KiB
  idle stack when no ready task exists.
- No loader from a filesystem; all spawned/service images come from
  embedded or user-supplied in-memory bytes. The read-only FAT mount and
  storage-service file-read protocol exist in ordinary boot (see
  [STORAGE-ARCHITECTURE](../storage/STORAGE-ARCHITECTURE.md)), but there is no
  kernel file syscall and no filesystem-backed ELF loader; Stage E remains
  boundary-only.
- No dynamic linking, shared libraries, ASLR, demand paging or copy-on-write.
- Bounded `SYS_SPAWN`/`SYS_WAIT`/`SYS_YIELD`/`SYS_GETPPID` exist for the current user task table; there are no signals, threads, priorities or a general application process service. Per-task x87/SSE state is saved/restored eagerly; AVX and wider state remain disabled.
- The kernel is mapped in every user space. KPTI is not implemented.
- The heap is not used for process records.
- Frame ownership is an owned list, not a reference count. User pages are not
  shared between processes. Shared mappings are bounded, and failed unmap
  cleanup is recorded and retried before success is reported.
- Allocator exhaustion, capacity and release-failure paths have failure-injection
  host tests, and failed process cleanup is queued and retried. There is no full
  out-of-memory stress campaign.
- TLB invalidation flushes all contexts after every user/kernel root change.
  This is safe but slower than a per-space flush.
- One processor. Physical hardware was not tested.

K4.10 record: [USER-MODE](../usermode/USER-MODE.md).
K4.13 record: [SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md).
K4 close-out: historical record removed from current documentation by owner
decision on 2026-12-20; it remains in Git history.

[Back to top](#user-process-model-k411-to-k415)
