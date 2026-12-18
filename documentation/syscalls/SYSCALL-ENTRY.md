# Syscall entry and ABI (K4.9 to K4.13)

**Status:** K4.9 entry, K4.10 ring-3 caller and K4.13 ABI and pointer checks are
complete and QEMU-verified. ABI `0x0410` now also contains the additive
capability, synchronous IPC, read-only block, trusted-service and input calls
17-29 implemented and QEMU-tested through 2026-12-18; calls 0-16 and their
layouts are unchanged.
**Updated 2026-12-18:** Calls 28-29 add `SYS_INPUT_POLL` and
`SYS_INPUT_STATUS` for the single-owner keyboard/pointer input services and
the neutral session cursor. They use the same four-argument versioned-record
convention as calls 17-27 and keep ABI `0x0410`. See
[Input calls 28-29](#input-calls-28-29) and
[PS2-MOUSE](../input/PS2-MOUSE.md).
**Updated 2026-12-17:** Additive calls 17-27 use four arguments and versioned
request/response records. They preserve the legacy top-five `ERROR_*` values,
allow detailed `STATUS_*` values inside the response record, and close the
exit-status/error collision: `SYS_EXIT` rejects statuses in the top-five error
range with `ERROR_ARGUMENT`. See [Capability, IPC and storage calls](#capability-ipc-and-storage-calls-17-27).

**Updated 2026-12-16:** ABI `0x0410` retains the `0x040f` display/input calls
`SYS_SURFACE_INFO` (10), `SYS_SURFACE_PRESENT` (11) and `SYS_KEY_READ` (12),
including checked `copy_to_user` and kernel-granted per-process surface and
keyboard ownership (`ERROR_PERMISSION` for valid unauthorized requests), and
adds read-only `SYS_SYSTEM_INFO` (13), `SYS_MEMORY_INFO` (14),
`SYS_PROCESS_INFO` (15) and `SYS_UPTIME_INFO` (16). See
[TERMINAL-IMPLEMENTATION](../terminal/TERMINAL-IMPLEMENTATION.md).
`SYS_ADD` is checked, PID values are capped below
the syscall error range, and a bounded two-process preemptive test calls
`SYS_GETPID`/`SYS_ADD` across timer preemption (see
[CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md)).
Bounded `SYS_SPAWN`/`SYS_WAIT`/`SYS_YIELD`/`SYS_GETPPID` calls use exact parent
records; parent exit or fault reaps descendants, failed cleanup is queued and
retried, and invalid live or saved resume frames are contained user faults.

[![NOVA OS security: validated syscall boundary](../../assets/badges/static/security-boundary.svg)](SYSCALL-ENTRY.md)
[![NOVA OS validation status](../../assets/badges/generated/validation-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)

## ABI

| Item | Definition |
| --- | --- |
| Instruction | `int 0x80` through a DPL 3 interrupt gate |
| Number | `rax` |
| Arguments | `rdi`, `rsi`, `rdx`, in that order |
| Result | `rax` |
| Error values | `0xffff_ffff_ffff_ffff` and the next four values |
| ABI version | `0x0410`, returned by `SYS_VERSION` |
| Preserved registers | Callee-saved `rbp`, `rbx`, `r12` to `r15` are saved and restored by the stub; the kernel test helper `syscall::invoke` declares every caller-saved clobber explicitly |
| Clobbered registers | Caller-saved registers may change; `rax` holds the result, and `rdi`, `rsi`, `rdx` carry arguments on entry |
| Stack | The TSS ring-0 stack; the kernel abandons it on exit or fault |
| Interrupts | Clear during the handler; restored by `iretq` |

The gate is an interrupt gate, so a timer interrupt cannot preempt a syscall
between entry and return. A user program cannot return through the exit path:
`SYS_EXIT` and a user fault resume a saved kernel context instead.

Errors are high `u64` values, not negative `errno` integers:

| Value | Name | Meaning |
| --- | --- | --- |
| `u64::MAX` | `ERROR_INVALID` | Unknown syscall number |
| `u64::MAX - 1` | `ERROR_FAULT` | Invalid or unmapped user pointer or range |
| `u64::MAX - 2` | `ERROR_ARGUMENT` | Invalid argument value or length |
| `u64::MAX - 3` | `ERROR_STATE` | No active process for a process call |
| `u64::MAX - 4` | `ERROR_PERMISSION` | Valid request lacks surface or keyboard ownership |

`nova-syscall` provides `is_error`. Normal results are small values, so the
current error set cannot collide with them. A future ABI change must bump
`SYS_VERSION`; callers must not infer capabilities from the version alone.

### Exit-status and error collision policy (resolved 2026-12-17)

Legacy syscalls return `u64` values and signal failure with the top five
`ERROR_*` values. Process fault statuses use the high bit
(`0x8000_0000_0000_0000 | vector`), and a process can call `SYS_EXIT` with any
`u64`. Without a rule, a child exit status equal to one of the top-five error
values could be mistaken for a syscall error by `SYS_WAIT` callers.

The kernel resolves the ambiguity as follows:

- `SYS_EXIT` rejects any status in the top-five error range with
  `ERROR_ARGUMENT`. `is_valid_exit_status` in `nova-syscall` defines the rule;
  all other statuses, including the high-bit fault-status range, are valid.
- `SYS_WAIT` therefore never returns one of the five error values as a
  successful child status, and `is_error` remains unambiguous for calls 0-16.
- `SYS_ADD` similarly rejects an overflow or a sum in the top-five range with
  `ERROR_ARGUMENT`.
- New calls 17-27 keep the legacy return convention only for syscall-level
  failures (invalid record length, invalid user pointer, wrong caller state or
  unknown number). When a versioned response record is written, `rax` is zero
  and the detailed result is in the signed 32-bit `ResponseHeader::status`
  (`STATUS_*`, including `STATUS_INVALID_HANDLE`, `STATUS_TIMEOUT` and
  `STATUS_PEER_DEAD`). Those statuses never enter the legacy error range and
  cannot collide with process exit or fault statuses.

Host tests cover valid and rejected exit statuses (`ERROR_PERMISSION - 1` is
valid; each top-five error value is rejected) and every new call number.

## Call table

| Number | Name | Arguments | Success result |
| --- | --- | --- | --- |
| 0 | `SYS_PING` | None | `0x41564f4e` (`NOVA`) |
| 1 | `SYS_ADD` | `a`, `b` | `a + b`, checked; overflow returns `ERROR_ARGUMENT` |
| 2 | `SYS_VERSION` | None | `0x0410` |
| 3 | `SYS_EXIT` | Status | Does not return |
| 4 | `SYS_GETPID` | None | Calling PID |
| 5 | `SYS_WRITE` | User pointer, length | Number of bytes written |
| 6 | `SYS_YIELD` | None | `0`; advances to the next ready task |
| 7 | `SYS_SPAWN` | User ELF pointer, length | Child PID; bounded to 16 KiB |
| 8 | `SYS_WAIT` | Child PID | Child exit status; blocks until exit |
| 9 | `SYS_GETPPID` | None | Parent PID, or `0` for a root process |
| 10 | `SYS_SURFACE_INFO` | User pointer, byte count (32) | `0`; writes one `SurfaceInfo` record |
| 11 | `SYS_SURFACE_PRESENT` | User pointer to `SurfacePresent`, byte count (32) | `0`; validates and presents one bounded XRGB8888 rectangle |
| 12 | `SYS_KEY_READ` | User pointer, byte count (8) | `8` (`KEY_EVENT_BYTES`); writes one ordered `KeyEventRecord`, waiting until an event is queued |
| 13 | `SYS_SYSTEM_INFO` | User pointer, byte count (160) | `0`; writes one `SystemInfo` record |
| 14 | `SYS_MEMORY_INFO` | User pointer, byte count (104) | `0`; writes one `MemoryInfo` record |
| 15 | `SYS_PROCESS_INFO` | User pointer, byte count (176) | `0`; writes one `ProcessSnapshot` record |
| 16 | `SYS_UPTIME_INFO` | User pointer, byte count (40) | `0`; writes one `UptimeInfo` record |
| 17 | `SYS_HANDLE_CLOSE` | Record pointers/lengths (4 args) | `0`; response `status` reports close result |
| 18 | `SYS_HANDLE_INFO` | Record pointers/lengths (4 args) | `0`; response describes type, rights and object ID |
| 19 | `SYS_ENDPOINT_CREATE` | Record pointers/lengths (4 args) | `0`; response carries endpoint handle |
| 20 | `SYS_IPC_SEND` | Record pointers/lengths (4 args) | `0`; one-way bounded message delivered or queued |
| 21 | `SYS_IPC_RECEIVE` | Record pointers/lengths (4 args) | `0`; bounded message copied to caller, reply handle returned |
| 22 | `SYS_IPC_REPLY` | Record pointers/lengths (4 args) | `0`; one-shot reply sent to waiting caller |
| 23 | `SYS_IPC_CANCEL` | Record pointers/lengths (4 args) | `0`; pending call canceled through reply handle |
| 24 | `SYS_BLOCK_INFO` | Record pointers/lengths (4 args) | `0`; read-only block geometry returned |
| 25 | `SYS_BLOCK_READ` | Record pointers/lengths (4 args) | `0`; bounded blocks copied into caller buffer |
| 26 | `SYS_SERVICE_START` | Record pointers/lengths (4 args) | `0`; trusted service PID and endpoint handle returned |
| 27 | `SYS_IPC_CALL` | Record pointers/lengths (4 args) | `0`; call sent and caller blocks until reply/timeout/cancel/peer death |
| 28 | `SYS_INPUT_POLL` | Record pointers/lengths (4 args) | `0`; response carries bounded keyboard or pointer events for the live input owner |
| 29 | `SYS_INPUT_STATUS` | Record pointers/lengths (4 args) | `0`; response carries real keyboard/pointer readiness flags |
| other | None | None | `ERROR_INVALID` |

![Conceptual Terminal syscall boundary diagram](../../media/diagrams/architecture/terminal-syscall-boundary.svg)

*Conceptual diagram of the ring-3 Terminal to kernel syscall boundary and validation order. It is not a screenshot.*

`SYS_WRITE` writes raw bytes to COM1, not to a terminal device. Length must
be 1 to 256 bytes. The user range must be readable in the calling process.
The Terminal draws through `SYS_SURFACE_INFO`/`SYS_SURFACE_PRESENT` and reads
keyboard events through `SYS_KEY_READ`; there is still no general terminal
device or file syscall.

The surface and keyboard syscalls enforce capability ownership after argument
and user-range validation. Calls 28-29 add pointer polling and real input
status; the neutral session and Terminal each receive display, keyboard and
pointer ownership from the controlled launch path and release it on exit or
fault. The kernel grants single-owner surface and input
capability to the terminal process record only in the controlled launch path;
no syscall can claim, transfer or impersonate it. Valid calls from a different
process return `ERROR_PERMISSION`; malformed arguments return
`ERROR_ARGUMENT` and invalid/unmapped/kernel/noncanonical pointers return
`ERROR_FAULT` before any ownership check. Capabilities are released on every
exit, fault and cleanup path.

ABI `0x0410` adds four read-only aggregate information calls. Each takes
`rdi` = user output pointer and `rsi` = exact record byte count (`SystemInfo`
160, `MemoryInfo` 104, `ProcessSnapshot` 176, `UptimeInfo` 40), ignores `rdx`,
returns `0` and writes one record. Any active ring-3 process with a live
process record and address space may call them; no surface or keyboard
ownership is required. Kernel-mode calls return `ERROR_STATE`. Validation order
is exact length (`ERROR_ARGUMENT`), active running ring-3 process and address
space (`ERROR_STATE`), complete writable user range (`ERROR_FAULT`), then a
bounded snapshot copied with checked `copy_to_user`.

- `SYS_SYSTEM_INFO` returns fixed-size, NUL-padded ASCII copies of compiled
  identity strings: kernel name, OS release `0.1`, kernel package version
  `0.0.1`, architecture `x86-64`, stage `Early Development`, bootloader
  `Limine`, firmware `UEFI` and ABI `0x0410`. Bootloader and firmware are
  compiled identity labels, not runtime firmware queries.
- `SYS_MEMORY_INFO` returns aggregate physical frame totals, allocated and
  available frame counts/bytes, region count, page size and kernel heap
  totals/used/free bytes. `flags` bit 0 (`MEMORY_FLAG_FRAMES`) and bit 1
  (`MEMORY_FLAG_HEAP`) mark available sections; a clear flag is unavailable
  data, not a real zero.
- `SYS_PROCESS_INFO` returns a bounded snapshot of up to four live process
  records in table-slot order. Each record has PID, parent PID, exit code,
  fault vector, stable state code (`0` empty, `1` created, `2` ready,
  `3` running, `4` exited, `5` faulted) and task id. A process waiting in
  `SYS_WAIT` or `SYS_KEY_READ` keeps state code `3` (`Running`) while its
  scheduler task is `Blocked`; an internal `Sleeping` task is also reported as
  `Running`. Exited/faulted records are included until reaped. No task frames,
  address-space handles or page tables are exposed.
- `SYS_UPTIME_INFO` returns elapsed seconds and subsecond milliseconds from a
  boot TSC snapshot and calibrated `TSC_HZ`, plus `available`. If TSC
  calibration failed, the call succeeds with `available = 0` and zero time
  fields rather than fabricating zero uptime. It does not use the reset-prone
  `TIMER_TICKS` or scheduler `TICK_COUNT` counters.

Full record offsets and field tables are in
[TERMINAL-IMPLEMENTATION](../terminal/TERMINAL-IMPLEMENTATION.md#311-read-only-information-records-0x0410).

`SYS_ADD` uses checked addition. An overflow, or a sum equal to one of the
top-five reserved error values, returns `ERROR_ARGUMENT`, so no successful
result can be confused with an error.

`SYS_YIELD` requests a scheduler handoff. The timer interrupt also preempts
user tasks. `SYS_SPAWN` copies and loads one bounded in-memory ELF image as a
child; `SYS_WAIT` blocks until that child exits or faults, reaps it and returns
its status. `SYS_GETPPID` returns the exact parent PID recorded at spawn, or `0`
for a root process with the same error ABI. Parent exit or fault reaps the
descendant subtree, and `ProcessTable::destroy` rejects a process that still has
children. A no-runnable `SYS_YIELD` or `SYS_WAIT` path is contained as a user
fault instead of leaving the task `Running`. Signals and a general thread API do
not exist.

## Capability, IPC and storage calls 17-27

### Common convention

Calls 17-27 use four arguments: `rdi = req_ptr`, `rsi = req_len`,
`rdx = resp_ptr`, `r10 = resp_len`. The request and response are fixed-size
`#[repr(C)]` records with a versioned 8-byte header
(`version = ABI_RECORD_VERSION = 1`, record length or status). Both lengths
must exactly match the selected call's record sizes; the kernel checks the
complete request and response user ranges and copies the request into a local
record before dispatching. A record pointer/length failure returns the legacy
`ERROR_ARGUMENT` or `ERROR_FAULT` with no state change. A malformed record
header (`version` or length mismatch) writes a response whose `status` is
`STATUS_INVALID_ARGUMENT`. When any response record is written, `rax` is zero.
Detailed statuses are signed 32-bit values: `STATUS_OK = 0` plus the bounded
set defined in `crates/syscall/src/lib.rs` (`STATUS_INVALID_ARGUMENT` through
`STATUS_PATH_INVALID`). These calls are available only to an active running
ring-3 process; a ring-0 or inactive caller receives `ERROR_STATE`.

### Handles, object types and rights

Each process owns a fixed 32-slot generation-tagged handle table in
`kernel/src/capability.rs`; the portable table and policy live in
`nova-security`. A raw handle is `(generation << 16) | (slot + 1)`, so zero is
never valid and the first two handles are `0x10001` and `0x10002`. Object types
are endpoint, one-shot reply, read-only block device and service-control. Each
object has an explicit allowed-rights mask (`SEND`, `RECEIVE`, `CALL`, `REPLY`,
`TRANSFER`, `BLOCK_READ`, `SERVICE_START`, `BLOCK_INFO`). Every operation
validates handle liveness, generation, object type and required rights.
Closing a handle clears the slot and advances its generation on reuse, so a
stale handle is rejected with `STATUS_STALE_HANDLE`. Only endpoints are
transferable; a transferred capability is a rights subset and can never gain
privileges. Closing, revocation, IPC cleanup and process teardown are
bounded and idempotent. Invalid handle values fail with
`STATUS_INVALID_HANDLE`; wrong types, insufficient rights, non-transferable
objects, invalid rights and full tables have distinct statuses.

### Synchronous copy-through IPC (Option A)

There is no persistent kernel payload staging buffer and no general shared
memory. Each live endpoint supports one pending sender and one pending
receiver (rendezvous). `SYS_IPC_SEND` queues one-way data and
`SYS_IPC_CALL` blocks the caller; `SYS_IPC_RECEIVE` blocks or completes a
rendezvous, and a call returns a one-shot reply handle with `REPLY` right.
`SYS_IPC_REPLY` consumes that reply handle once; `SYS_IPC_CANCEL` cancels the
pending call. Payloads are bounded to `MAX_IPC_PAYLOAD_BYTES = 512` bytes and
transfer lists to `MAX_TRANSFER_HANDLES = 4` descriptors. Both complete user
ranges are validated before any byte moves; the kernel copies directly across
address spaces through the HHDM with `AddressSpace::copy_from_space`, so a
failed copy exposes no partial payload or partial handle transfer. Timeouts are
scheduler sleep deadlines (`timeout_ticks` in 100 Hz ticks; zero means wait
without timeout); they wake the task with `STATUS_TIMEOUT`, and cancellation
returns `STATUS_CANCELED`. Closing an endpoint or terminating either peer
wakes or completes waiters with `STATUS_PEER_DEAD` and releases pending state
exactly once. Kernel tables are bounded to `MAX_ENDPOINTS = 8` and
`MAX_REPLIES = 8`; full tables return `STATUS_BUSY` or `STATUS_TABLE_FULL` as
defined by the call. `SYS_HANDLE_CLOSE` and `SYS_HANDLE_INFO` operate on any
handle owned by the caller.

### Read-only block and trusted service calls

`SYS_BLOCK_INFO` and `SYS_BLOCK_READ` require a `BlockDevice` handle carrying
`BLOCK_INFO` or `BLOCK_READ`. The kernel owns the read-only ATA PIO transport
and validates geometry, LBA range, request size and buffer range; one read is
bounded to `MAX_BLOCK_READ_BYTES = 4096` bytes and copies through a bounded
4 KiB kernel scratch buffer. Only the trusted storage service receives a block
handle (`OBJECT_TYPE_BLOCK_DEVICE`, object ID 1); ordinary applications receive
only endpoint handles and never a block handle. `SYS_SERVICE_START` requires a
`ServiceControl` handle with `SERVICE_START`. The kernel-registered service
IDs are `SERVICE_ID_STORAGE = 1`, `SERVICE_ID_TERMINAL = 2` and
`SERVICE_ID_STORAGE_PROBE = 3`. The kernel loader starts the embedded ELF image
with the normal validated loader; initial handles are installed deterministically
by the kernel. Storage receives slot 0 block handle and slot 1 endpoint handle;
terminal and probe receive slot 0 endpoint handle; the supervisor process
receives slot 0 `ServiceControl` handle. Service starts do not increment the
user spawn test counter.

### Storage service protocol

The kernel does not parse paths or filesystems. The trusted ring-3 storage
service (started by the minimal ring-3 supervisor) owns GPT discovery, FAT
volumes, mounts, path normalization, directory and file handles and read-only
file data. Clients send versioned `StorageRequestHeader`/`StorageReplyHeader`
records in bounded IPC payloads (see `crates/syscall/src/storage.rs`):
`STORAGE_OP_VOLUMES` (1), `MOUNT_INFO` (2), `OPEN_DIR` (3), `LIST_DIR` (4),
`STAT` (5), `OPEN` (6), `READ` (7), `CLOSE` (8) and `CLOSE_DIR` (9). Paths are
limited to 128 bytes, names to 64 bytes, directory replies to four entries,
reads to 256 bytes per reply and discovered volumes to five. Service handles
are generation-tagged and rejected when stale or invalid; the service has
8 open-file slots, 8 open-directory slots and a 64-entry directory cache, all
in its own bounded memory. On production boot the supervisor queries
`STORAGE_OP_VOLUMES` once and reports the real state (including no device)
without launching the probe. The isolated `storage_probe` diagnostic verifies
3 volumes, 3 directory enumerations, 10 reads and 21 negative checks over IPC
and confirms that the probe holds no block capability.

## Entry path

1. Ring-3 code loads the number and arguments, then executes `int 0x80`.
2. The CPU reads the gate from the IDT, switches to the ring-0 stack and clears
   `IF`.
3. `nova_syscall_stub` saves `rbp`, `rbx` and `r12` to `r15`.
4. The stub moves `(rax, rdi, rsi, rdx)` to the SysV arguments
   `(rdi, rsi, rdx, rcx)`.
5. The stub aligns the stack, calls `nova_syscall_handler` and restores the
   saved registers.
6. The handler returns a value in `rax`. Before return, the saved ring-3 frame
   is checked for exact user selectors and canonical RIP/RSP; RFLAGS is reduced
   to arithmetic flags plus DF and IF (clearing NT/TF/IOPL) before `iretq`
   restores `RIP`, `CS`, `RFLAGS` and, for ring 3, `RSP`/`SS`. An invalid
   ring-3 syscall frame terminates the task as a contained fault.

`SYS_EXIT` and a contained user fault do not use step 6. In the concurrent
scheduler path they finish the current task and either switch CR3 to the next
ready user task and resume its validated saved 22-word frame with `iretq`, or
restore the kernel CR3 and return to the boot context when no task remains. A
corrupt saved resume frame is rejected before restore as a contained user fault;
`finish_to_boot` terminates and detaches a still-`Running` active user task. The
sequential path restores the kernel CR3 and returns to the saved boot context.
CR3 switches flush cached translations.

## User-pointer rule

A syscall never dereferences a user pointer. `SYS_WRITE`:

1. Rejects a length of zero or more than 256 bytes with `ERROR_ARGUMENT`.
2. Requires an active loaded process and its address space.
3. Checks canonicality and the 64 MiB user window.
4. Walks every page in the range.
5. Requires `PRESENT` and `USER` on every leaf.
6. Copies each page through its physical frame and the HHDM.
7. Returns `ERROR_FAULT` on any missing page or permission.

Validation is not a check of the first byte. A buffer that starts near the end
of one page and continues into an unmapped page is rejected. The kernel pointer
`0xffff_ffff_8000_0000` and the noncanonical pointer `0x0001_0000_0000_0000`
are rejected before any read.

The check and copy happen with interrupts disabled. The process cannot unmap
the buffer from another processor because SMP is not supported. A blocking
syscall revalidates ownership, process state, address space and the user range
in scheduler/resume context before it copies its result.

`SYS_SURFACE_INFO`, `SYS_SURFACE_PRESENT`, `SYS_KEY_READ` and the four read-only
information calls 13-16 use checked copy-out through
`AddressSpace::copy_to_user`: the destination range must be canonical, inside
the 64 MiB user window, fully mapped `PRESENT | USER` on every page, and
writable for output records. The information calls require the exact record
length before any copy and never expose kernel pointers, frame addresses or
arbitrary memory. `SYS_SURFACE_PRESENT` validates
the rectangle against live display geometry and the canonical XRGB8888 format,
rejects zero or oversized rectangles (maximum 16,384 pixels), checks descriptor
flags/reserved fields and the source buffer, and refuses to modify pixels on
any validation failure. `SYS_KEY_READ` copies one queued event, or blocks
the task with a fixed `KeyboardInput` wait until the persistent keyboard
service queues an event. The keyboard IRQ only queues the event and wakes the
exact blocked owner; on resume the owner, process state, address-space root and
writable range are revalidated before copy-out, and the event is popped only
after a successful copy. A copy fault returns `ERROR_FAULT` and keeps the
event queued; revoked ownership returns `ERROR_PERMISSION`; an empty queue
re-blocks a still-valid owner. ABI `0x0410` and the process snapshot rules are
unchanged.

## Boot checks

Direct kernel-mode calls:

```text
[SYSCALL] Unknown syscall number: 99
[SYSCALL] Syscall entry test started.
[SYSCALL] Ping: 0x41564f4e
[SYSCALL] Add: 42
[SYSCALL] Version: 0x410
[SYSCALL] Errors: 1
[SYSCALL] Syscall entry test passed.
```

Ring-3 checks from loaded ELF programs:

- `SYS_GETPID` returns 1 for process A and 2 for process B.
- `SYS_WRITE` rejects a kernel pointer, a noncanonical pointer, a zero length
  and a buffer that crosses into an unmapped page.
- `SYS_WRITE` writes a read-only code-page buffer (`NOVA-ELF-A`).
- An unknown number returns `ERROR_INVALID`.
- `SYS_EXIT(7)` ends process A normally.
- The concurrent P and Q processes each set `DF` in ring 3 and call `SYS_WRITE`
  on `[USER] DF=1 test\n`, attempt `RFLAGS.NT` before a syscall, load
  PID-derived x87/SSE state and verify it across preemption, then call
  `SYS_GETPID` and checked `SYS_ADD` 500,000 times each and exit with
  `PID + 10`; observed exit codes are 24 and 25, and preemption counts vary per
  run. The normal QEMU entry also runs the bounded spawn/wait/yield test,
  checks child status 42 and frame reclamation, runs the orphan cleanup test
  (four parent exits reaped four descendants), and runs the invalid saved-slot
  frame test. That test rejects the frame before resume with
  `[SCHED] Saved slot frame rejected before resume.`, terminates the offending
  task, reclaims its frames and leaves two contained concurrent-user faults in
  total with the invalid live timer-frame test.
- Syscall entry executes `cld` before saving registers or calling Rust, so the
  DF=1 user call cannot reverse kernel string copies; the user's saved RFLAGS
  restore DF on `iretq`. The host harness requires exactly two
  `[USER] DF=1 test` outputs, one from each concurrent process.

QEMU output includes:

```text
NOVA-ELF-A
[SYSCALL] Syscalls under preemption: 2243
```

## Tests

- Host tests cover results, checked addition and error-range rejection, the ABI
  version `0x0410`, record sizes/layouts for surface, input and information
  records, error values, unknown numbers, distinct call numbers, exact parent
  records and the PID cap.
- Host Terminal tests cover the four new commands, unavailable-vs-zero output,
  no-argument validation, help and completion.
- The kernel checks direct calls and calls during timer preemption.
- Ring-3 programs cover valid and rejected pointers, `DF=1`, `NT` clearing and
  invalid saved resume frames.
- The ring-3 security probe includes malformed length and null/kernel-pointer
  checks for syscalls 13-16 in addition to the display and keyboard checks, and
  the boot harness requires its exact check count with zero failures.
- The boot harness requires the syscall marker, loader/isolation marker,
  spawn/wait/orphan markers, saved-slot rejection markers and the four new
  Terminal information command outputs.

## Input calls 28-29

`SYS_INPUT_POLL` (28) and `SYS_INPUT_STATUS` (29) use the four-argument
versioned-record convention (`rdi = req_ptr`, `rsi = req_len`, `rdx = resp_ptr`,
`rcx = resp_len`). Requests contain only the versioned record header (and a
zeroed flags/reserved word for poll); the exact record sizes are checked
(16-byte poll request, 36-byte poll response, 8-byte status request, 16-byte
status response).

- `SYS_INPUT_POLL` pops at most one queued keyboard event and one queued pointer
event per call and reports `INPUT_POLL_KEYBOARD` / `INPUT_POLL_POINTER` flags,
readiness flags and the optional `KeyEventRecord` and `PointerEventRecord`
(`dx`, `dy`, buttons, wheel). It is non-blocking and requires the live keyboard
input owner PID; a valid unauthorized caller gets `STATUS_PERMISSION`, and a
pointer event is popped only when the caller also owns the pointer queue.
- `SYS_INPUT_STATUS` is a read-only readiness query for any active ring-3
caller. It returns `keyboard_ready` and `mouse_ready` flags for the real
devices; it returns no queue or overflow counters.

Exit/fault cleanup releases ownership deterministically. The neutral session
uses non-blocking polling and status queries; Terminal continues to receive
keyboard events through blocking `SYS_KEY_READ` and also receives pointer
ownership. No shared memory, kernel-side cursor or multi-client routing is
implemented.

## Limits

- Thirty calls (0-29). Calls 0-16 are the original ABI `0x0410`
  interface with fixed layouts and the four-entry process snapshot. Calls
  17-27 add handles, Option A synchronous copy-through IPC, read-only block
  access and trusted-service start; calls 28-29 add single-owner input polling
  and status. There is no general shared memory,
  asynchronous message queue, kernel file syscall or writable storage; file
  access is the read-only storage-service protocol carried over IPC.
- The handle tables (32 slots per process), endpoint table (8), reply table
  (8), IPC payload (512 bytes), transfer list (4 handles), block scratch buffer
  (4 KiB) and service record limits are bounded static kernel or service
  memory. Each service process has the fixed per-space 128 user frames and 40
  table-frame caps; the storage service alone uses an 8-page (32 KiB) stack,
  while ordinary processes keep the 4-page (16 KiB) stack.
- `SYS_WRITE` has no terminal object, escapes, formatting or buffering.
- The information calls are read-only aggregates: memory is not per-process,
  process enumeration is bounded to four records, and system bootloader/firmware
  are compiled identity strings. Uptime is unavailable when TSC calibration
  fails.
- Copy-out exists for the Terminal display/input calls and the four read-only
  information calls. The surface and keyboard are single-client kernel
  services, not a per-process surface/focus model; ring-3 negative tests cover
  all new call classes.
- No signal, restart, errno table or asynchronous cancellation.
- Per-process capability handles, object types and rights exist for endpoints,
  one-shot replies, read-only block devices and service control. There is no
  general user-identity or MAC model; legacy information calls remain open to
  any active ring-3 process, while block access and service start require
  kernel-granted handles. Surface and keyboard ownership remain single-owner
  kernel services.
- Error values are not POSIX `errno` values.
- One processor. Physical hardware was not tested.

## Code

- `crates/syscall/src/lib.rs`: numbers, results, errors, record layouts and
  the pure table.
- `kernel/src/arch/x86_64/syscall.rs`: gate, stub, dispatch, PID, copy-in and
  read-only information handlers.
- `kernel/src/process.rs`, `kernel/src/heap.rs` and
  `kernel/src/arch/x86_64/interrupts.rs`: frame/heap statistics, bounded
  process snapshots and TSC-based uptime helpers.
- `kernel/src/arch/x86_64/process.rs`: range walk, `copy_from_user` and
  checked `copy_to_user`.
- `kernel/src/display_service.rs`, `kernel/src/drivers/keyboard.rs` and
  `kernel/src/user_sched.rs`: surface/present service, persistent keyboard
  queue and blocking input wait.
- `kernel/src/arch/x86_64/idt.rs`: controlled user-fault path.
- `kernel/src/sched.rs`: exit path, loaded-process tests and checks; delegates
to `kernel/src/user_sched.rs` while the concurrent user scheduler is active.
- `core/test_boot.py` (and the PowerShell wrapper that calls it): required markers.

K4.8 record: [PREEMPTION](../scheduling/PREEMPTION.md).
K4.10 record: [USER-MODE](../usermode/USER-MODE.md).
K4.12 record: [PROCESS-MODEL](../processes/PROCESS-MODEL.md).

[Back to top](#syscall-entry-and-abi-k49-to-k413)
