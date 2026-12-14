# User process model (K4.11 to K4.15)

**Status:** K4.11 through K4.15 complete and QEMU-verified on 2026-12-12.

NOVA moved from one hand-built ring-3 program to a tested user-process
foundation:

- K4.11 gave one process its own page-table root.
- K4.12 added a validated ELF64 loader.
- K4.13 added a documented syscall boundary and user-pointer checks.
- K4.14 added reusable lifecycle, address-space and frame-reclamation code.
- K4.15 added isolation, write-xor-execute and controlled user faults.

The boot tests still execute processes sequentially on one processor. NOVA
does not claim concurrent multitasking.

## Ownership boundary

| Layer | Owner | Responsibility |
| --- | --- | --- |
| `nova-process` | Host-testable records | PIDs, states, exit status and legal transitions |
| `nova-elf` | Host-testable parser | ELF64 header, segment, permission and address validation |
| `kernel::arch::x86_64::process` | Kernel | Address-space roots, user mappings, pointer checks and frame release |
| `kernel::arch::x86_64::loader` | Kernel | Maps a validated plan, copies bytes and creates the stack |
| `kernel::process` | Kernel | Joins a process record, an ELF image and one address space |
| `nova-sched` | Host-tested policy | Task kind, state and round-robin selection |
| `kernel::sched` | Kernel | User task entry, context switch, exit and fault return path |

A scheduler task is not a process. The task record controls selection. The
process record controls lifecycle, PID and memory ownership. One user task is
active for one process run.

## User address space

The approved user window is 64 MiB:

| Range | Contents | Permissions |
| --- | --- | --- |
| `0x0000_0060_0000_0000` to `+64 MiB` | ELF load segments | Per segment, user accessible |
| Last 4 pages of the window | User stack | Read/write, no execute |
| Everything else in the window | Unmapped unless loaded | Not present |

The stack top is `0x0000_0060_0400_0000`. The stack is 16 KiB, and the initial
`rsp` is 16-byte aligned. The stack is not growable. An access beyond it faults.

Each process root copies the kernel and HHDM root entries from the active
kernel tree. The process cannot change those entries because they need ring 0.
Kernel code, kernel data, kernel stacks and the HHDM stay reachable after the
CR3 switch. The kernel image remains supervisor-only in every user space.

The root also owns every page-table frame below the user window. A destroyed
space releases those tables and its data frames. Shared kernel table frames are
never in the owned list and are never released.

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

The executable source is an explicit in-memory `&[u8]`. The boot test builds
small valid ELF images from machine-code blocks. NOVA has no filesystem. This
is test support, not filesystem support.

## Lifecycle

| State | Meaning | Allowed next state |
| --- | --- | --- |
| `Created` | Record exists, image not ready | `Ready`, `Empty` |
| `Ready` | Image loaded, task assigned | `Running`, `Empty` |
| `Running` | CPU is in ring 3 | `Exited`, `Faulted` |
| `Exited` | Normal exit recorded | `Empty` |
| `Faulted` | Controlled user fault recorded | `Empty` |
| `Empty` | Slot is free | `Created` |

`nova-process` implements and host-tests these rules. It rejects a duplicate
destroy, a second start and destruction of a running process. PIDs increase
monotonically and are not reused; a destroyed slot can hold a new PID.

The kernel returns to the kernel root before it calls `destroy`. A tree that is
still active is rejected. Every user frame and table frame is released, then
the record is cleared. The allocator's `allocated_frames` count is checked
before and after the tests.

## Syscall boundary

The ABI and call table are in
[SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md). The process-relevant calls are
`SYS_EXIT`, `SYS_GETPID` and `SYS_WRITE`.

A user pointer is never used directly. `AddressSpace::validate_user_range`
walks every page in the range and requires the user bit and, for a write, the
writable bit. `copy_from_user` then copies through the HHDM. It rejects
noncanonical addresses, addresses outside the window, unmapped pages and
read-only pages. A buffer that crosses a page boundary is checked page by page.

The current writer only reads user memory. No syscall writes to a user buffer
yet. A pointer is checked immediately before the copy and the process cannot run
concurrently on another processor, so no separate lock is used.

## Fault policy

A fault from ring 3 with a live loaded process is contained:

1. The exception entry records the vector, error code, CR2 and RIP.
2. The process becomes `Faulted` with status `0x8000_0000_0000_0000 | vector`.
3. The kernel root returns and the saved boot context resumes.
4. The boot test checks the fault and destroys the process.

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

## Tests

| Check | Result |
| --- | --- |
| `cargo test --workspace` | 522 passed, 0 failed |
| `nova-elf` | 32 tests |
| `nova-process` | 20 tests |
| `nova-sched` | 22 tests |
| `nova-syscall` | 9 tests |
| Host Clippy, all targets except the kernel, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| Normal QEMU boot | Pass |
| Exception QEMU boot | Pass |
| Page-fault QEMU boot | Pass |

## Limits

- Four process slots, 40 table frames and 128 user data frames per space.
  Limits fail with an explicit error.
- One process runs at a time. The scheduler record and round-robin policy exist,
  but the boot test does not run two user processes concurrently.
- No loader from a filesystem; images are in-memory test data.
- No dynamic linking, shared libraries, ASLR, demand paging or copy-on-write.
- No process creation syscall, wait, signals, threads or floating-point state.
- The kernel is mapped in every user space. KPTI is not implemented.
- The heap is not used for process records.
- Frame ownership is an owned list, not a reference count. User pages are not
  shared between processes.
- No out-of-memory injection. Capacity exhaustion during a partial load is
  tested and cleaned up.
- TLB invalidation flushes all contexts after every user/kernel root change.
  This is safe but slower than a per-space flush.
- One processor. Physical hardware was not tested.

K4.10 record: [USER-MODE](../usermode/USER-MODE.md).
K4.13 record: [SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md).
K4 close-out: [K4-COMPLETION-REPORT](../reports/K4-COMPLETION-REPORT.md).

[Back to top](#user-process-model-k411-to-k415)
