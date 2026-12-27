# Syscall entry and ABI (K4.9 to K4.13)

**Status:** K4.9 entry, K4.10 ring-3 caller and K4.13 ABI and pointer checks are
complete and QEMU-verified. ABI `0x0410` defines 52 calls, numbered 0-51.
Calls 0-29 are implemented and QEMU-tested through 2026-12-18; calls 30-47 are
implemented in the kernel dispatch and used by the ring-3 services (display,
storage, audio, network, service manager and applications). Calls 0-47 and
their record layouts are unchanged; calls 48-51 are additive additions.
**Updated 2026-12-22:** Additive calls 48 `SYS_IPC_RECEIVE_IDENTITY`, 49
`SYS_IDENTITY_BIND`, 50 `SYS_IDENTITY_INFO` and 51 `SYS_IDENTITY_VERIFY` add a
kernel-managed process principal, atomic identity-bearing IPC receive delivery,
a capability-gated account bind/revoke operation and a System-only process
instance liveness check. They keep `VERSION_VALUE = 0x0410`,
`ABI_RECORD_VERSION = 1` and every existing call and record layout. The
`CallerIdentity` record has its own independent `abi_version = 1` and fixed
72-byte layout. The storage service uses call 48 for runtime per-user
authorization and call 51 to reap dead-owner handles. See
[Authenticated identity and principal calls 48-51](#authenticated-identity-and-principal-calls-48-51).
**Updated 2026-12-19:** Additive calls 30-47 extend ABI `0x0410` with bounded
graphics shared surfaces, writable block I/O, ACPI power actions, signed
`.nexe` container spawn, audio and network device access, PCI/device
inventory, non-blocking child reaping, embedded asset access and hardware
randomness. They keep ABI `0x0410`, the four-argument versioned-record
convention and calls 0-29 unchanged. See
[Calls 30-47: shared surfaces, block write, power, signed spawn, audio, network, assets and randomness](#calls-30-47-shared-surfaces-block-write-power-signed-spawn-audio-network-assets-and-randomness).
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
| Arguments | `rdi`, `rsi`, `rdx`, in that order; calls 17-51 use a fourth argument in `r10` |
| Result | `rax` |
| Error values | `0xffff_ffff_ffff_ffff` and the next four values |
| ABI version | `0x0410`, returned by `SYS_VERSION` |
| Preserved registers | Callee-saved `rbp`, `rbx`, `r12` to `r15` are saved and restored by the stub; the kernel test helper `syscall::invoke` declares every caller-saved clobber explicitly |
| Clobbered registers | Caller-saved registers may change; `rax` holds the result, and `rdi`, `rsi`, `rdx`, `r10` carry arguments on entry |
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
| `u64::MAX - 3` | `ERROR_STATE` | No active process, or kernel-mode call to a user call |
| `u64::MAX - 4` | `ERROR_PERMISSION` | Valid request lacks surface, input or other ownership |

`nova-syscall` provides `is_error`. Normal results are small values, so the
current error set cannot collide with them. A future ABI change must bump
`SYS_VERSION`; callers must not infer capabilities from the version alone.

Versioned response records use a separate signed 32-bit status set. `rax` is
zero whenever a response record was written, even when its status is an error:

| Value | Name | Value | Name |
| --- | --- | --- | --- |
| 0 | `STATUS_OK` | 13 | `STATUS_CANCELED` |
| 1 | `STATUS_INVALID_ARGUMENT` | 14 | `STATUS_PEER_DEAD` |
| 2 | `STATUS_FAULT` | 15 | `STATUS_BUSY` |
| 3 | `STATUS_PERMISSION` | 16 | `STATUS_NOT_FOUND` |
| 4 | `STATUS_STATE` | 17 | `STATUS_NOT_SUPPORTED` |
| 5 | `STATUS_INVALID_HANDLE` | 18 | `STATUS_IO` |
| 6 | `STATUS_STALE_HANDLE` | 19 | `STATUS_END_OF_FILE` |
| 7 | `STATUS_WRONG_TYPE` | 20 | `STATUS_NOT_DIRECTORY` |
| 8 | `STATUS_INSUFFICIENT_RIGHTS` | 21 | `STATUS_IS_DIRECTORY` |
| 9 | `STATUS_TABLE_FULL` | 22 | `STATUS_NAME_TOO_LONG` |
| 10 | `STATUS_NOT_TRANSFERABLE` | 23 | `STATUS_NO_DEVICE` |
| 11 | `STATUS_INVALID_RIGHTS` | 24 | `STATUS_PATH_INVALID` |
| 12 | `STATUS_TIMEOUT` | 25 | `STATUS_STALE_CONTINUATION` |
| | | 26 | `STATUS_STALE_IDENTITY` |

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
- New calls 17-51 keep the legacy return convention only for syscall-level
  failures (invalid record length, invalid user pointer, wrong caller state or
  unknown number). When a versioned response record is written, `rax` is zero
  and the detailed result is in the signed 32-bit `ResponseHeader::status`
  (`STATUS_*`). Those statuses never enter the legacy error range and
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
| 20 | `SYS_IPC_SEND` | Record pointers/lengths (4 args) | `0`; one-way bounded message delivered |
| 21 | `SYS_IPC_RECEIVE` | Record pointers/lengths (4 args) | `0`; bounded message copied to caller, reply handle returned |
| 22 | `SYS_IPC_REPLY` | Record pointers/lengths (4 args) | `0`; one-shot reply sent to waiting caller |
| 23 | `SYS_IPC_CANCEL` | Record pointers/lengths (4 args) | `0`; pending call canceled through reply handle |
| 24 | `SYS_BLOCK_INFO` | Record pointers/lengths (4 args) | `0`; block geometry returned |
| 25 | `SYS_BLOCK_READ` | Record pointers/lengths (4 args) | `0`; bounded blocks copied into caller buffer |
| 26 | `SYS_SERVICE_START` | Record pointers/lengths (4 args) | `0`; trusted service PID and endpoint handle returned |
| 27 | `SYS_IPC_CALL` | Record pointers/lengths (4 args) | `0`; call sent and caller blocks until reply/timeout/cancel/peer death |
| 28 | `SYS_INPUT_POLL` | Record pointers/lengths (4 args) | `0`; response carries bounded keyboard or pointer events for the live input owner |
| 29 | `SYS_INPUT_STATUS` | Record pointers/lengths (4 args) | `0`; response carries real keyboard/pointer readiness flags |
| 30 | `SYS_SHARED_SURFACE_CREATE` | Record pointers/lengths (4 args) | `0`; response carries a mapped shared-surface handle and address |
| 31 | `SYS_SHARED_SURFACE_INFO` | Record pointers/lengths (4 args) | `0`; response describes one shared surface |
| 32 | `SYS_SHARED_SURFACE_MAP` | Record pointers/lengths (4 args) | `0`; maps the surface into the caller address space |
| 33 | `SYS_SHARED_SURFACE_UNMAP` | Record pointers/lengths (4 args) | `0`; unmaps one caller shared-surface range |
| 34 | `SYS_BLOCK_WRITE` | Record pointers/lengths (4 args) | `0`; bounded blocks written through a writable block capability |
| 35 | `SYS_BLOCK_FLUSH` | Record pointers/lengths (4 args) | `0`; block-device write cache flushed |
| 36 | `SYS_POWER` | Record pointers/lengths (4 args) | `0`; power capability flags returned, or shutdown/restart requested |
| 37 | `SYS_NEXE_SPAWN` | Record pointers/lengths (4 args) | `0`; verified signed `.nexe` loaded as a child process |
| 38 | `SYS_AUDIO_INFO` | Record pointers/lengths (4 args) | `0`; audio device status returned |
| 39 | `SYS_AUDIO_WRITE` | Record pointers/lengths (4 args) | `0`; bounded PCM16 bytes accepted into the playback ring |
| 40 | `SYS_NET_INFO` | Record pointers/lengths (4 args) | `0`; network device status and counters returned |
| 41 | `SYS_NET_TX` | Record pointers/lengths (4 args) | `0`; one bounded Ethernet frame queued |
| 42 | `SYS_NET_RX` | Record pointers/lengths (4 args) | `0`; one queued Ethernet frame copied, or `STATUS_END_OF_FILE` |
| 43 | `SYS_DEVICE_LIST` | Record pointers/lengths (4 args) | `0`; bounded PCI device inventory returned |
| 44 | `SYS_WAIT_TRY` | Record pointers/lengths (4 args) | `0`; non-blocking direct-child state returned |
| 45 | `SYS_ASSET_INFO` | Record pointers/lengths (4 args) | `0`; embedded asset size returned |
| 46 | `SYS_ASSET_READ` | Record pointers/lengths (4 args) | `0`; bounded asset bytes copied to user memory |
| 47 | `SYS_RANDOM` | Record pointers/lengths (4 args) | `0`; hardware random bytes copied, or fail-closed status |
| 48 | `SYS_IPC_RECEIVE_IDENTITY` | Record pointers/lengths (4 args) | `0`; bounded message plus kernel-captured sender `CallerIdentity` copied |
| 49 | `SYS_IDENTITY_BIND` | Record pointers/lengths (4 args) | `0`; authority holder binds Standard/Administrator or revokes to Unauthenticated |
| 50 | `SYS_IDENTITY_INFO` | Record pointers/lengths (4 args) | `0`; response carries the caller's own `CallerIdentity` |
| 51 | `SYS_IDENTITY_VERIFY` | Record pointers/lengths (4 args) | `0`; System service checks one known process instance liveness |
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

Calls 17-51 use four arguments: `rdi = req_ptr`, `rsi = req_len`,
`rdx = resp_ptr`, `r10 = resp_len`. The request and response are fixed-size
`#[repr(C)]` records with a versioned header: requests start with an 8-byte
`RecordHeader` (`version = ABI_RECORD_VERSION = 1`, `length`), responses start
with an 8-byte `ResponseHeader` (`version = 1`, signed `status`). `with_record`
in `kernel/src/arch/x86_64/syscall.rs` validates one call in this order before
any handler runs:

1. Exact lengths: `req_len` and `resp_len` must equal the selected call's
   record sizes, otherwise the legacy `ERROR_ARGUMENT` is returned and nothing
   is written or changed.
2. Complete request copy: the request user range must be readable and mapped;
   otherwise `ERROR_FAULT` and nothing changes.
3. Complete response range: the response user range must be mapped writable;
   otherwise `ERROR_FAULT`.
4. Record version and declared request length: a wrong `RecordHeader::version`
   or `length` writes a zeroed response record whose header carries
   `STATUS_INVALID_ARGUMENT` and returns `0` from `rax`.
5. Handler dispatch. Handlers set the detailed `STATUS_*` value in
   `ResponseHeader::status`, copy the response with checked `copy_to_user`, and
   return `0`; a failed final copy-out returns `ERROR_FAULT`.

These calls are available only to an active running ring-3 process; a ring-0,
inactive or non-running caller receives `ERROR_STATE`. `rax` is zero
whenever a response record was written, even when `status` is an error.

### Handles, object types and rights

Each process owns a fixed 64-slot (`HANDLE_CAPACITY = 64`) generation-tagged
handle table in `kernel/src/capability.rs`; the portable table and policy live
in `nova-security`. A raw handle is `(generation << 16) | (slot + 1)`, so zero
is never valid and the first two handles are `0x10001` and `0x10002`.
`SYS_HANDLE_INFO` reports the ABI object type code and the raw rights mask:

| Code | Object type | Typical holder | Typical rights |
| --- | --- | --- | --- |
| 1 | Endpoint | any process that creates or receives one | `SEND`, `RECEIVE`, `CALL`, `TRANSFER` |
| 2 | One-shot reply | receiver of a `SYS_IPC_CALL` | `REPLY` |
| 3 | Block device | trusted storage, installer | `BLOCK_READ`, `BLOCK_INFO`, `BLOCK_WRITE` (installer and storage); secondary source disk is read-only |
| 4 | Service control | supervisor and service manager | `SERVICE_START` |
| 5 | Shared surface | process that created or received one | `SURFACE_MAP`, `SURFACE_READ`, `SURFACE_WRITE`, `TRANSFER` |
| 6 | Audio device | trusted audio service only | `AUDIO_CONTROL` |
| 7 | Network device | trusted network service only | `NETWORK_CONTROL` |
| 8 | Identity authority | accounts service and the `storage-write-test` diagnostic probe only | `IDENTITY_BIND` |

The `IdentityAuthority` object is non-transferable and is installed only by the
kernel service-start path. The eight object types and fifteen rights bits are
identical in `nova-security` and `nova-syscall`.

Rights bits (identical in `nova-security` and `nova-syscall`):

| Bit | Right | Bit | Right |
| --- | --- | --- | --- |
| 0 | `SEND` | 7 | `BLOCK_INFO` |
| 1 | `RECEIVE` | 8 | `SURFACE_MAP` |
| 2 | `CALL` | 9 | `SURFACE_READ` |
| 3 | `REPLY` | 10 | `SURFACE_WRITE` |
| 4 | `TRANSFER` | 11 | `BLOCK_WRITE` |
| 5 | `BLOCK_READ` | 12 | `AUDIO_CONTROL` |
| 6 | `SERVICE_START` | 13 | `NETWORK_CONTROL` |
| 14 | `IDENTITY_BIND` | | |

Every operation validates handle liveness, generation, object type and required
rights. Closing a handle clears the slot and advances its generation on reuse,
so a stale handle is rejected with `STATUS_STALE_HANDLE`. Only endpoints and
shared surfaces are transferable; a transferred capability is a rights subset
and can never gain privileges. Closing, revocation, IPC cleanup and process
teardown are bounded and idempotent. Invalid handle values fail with
`STATUS_INVALID_HANDLE`; wrong types, insufficient rights, non-transferable
objects, invalid rights and full tables map to `STATUS_WRONG_TYPE`,
`STATUS_INSUFFICIENT_RIGHTS`, `STATUS_NOT_TRANSFERABLE`,
`STATUS_INVALID_RIGHTS` and `STATUS_TABLE_FULL`.

`SYS_HANDLE_CLOSE` (17) takes `{ header, handle, reserved }` (24 bytes) and
returns only a header (8 bytes). It removes any live handle owned by the
caller. Closing a reply handle cancels the pending call: the caller wakes with
`IpcCallResponse::status = STATUS_CANCELED`, or the reply object is dropped
without a wakeup when the caller is already dead. Closing the last handle of an
endpoint or shared surface frees the object when no mappings or waiters
remain; endpoint waiters wake with `STATUS_PEER_DEAD`. Closing the last
`IdentityAuthority` handle lowers every live `User` principal to
`Unauthenticated` fail-closed (the same result as last-holder process teardown)
and logs `[IDENTITY] revoked live user principals after authority handle
close: N`. The authority is non-transferable. Closing an
already-closed raw handle returns `STATUS_INVALID_HANDLE` or
`STATUS_STALE_HANDLE` per the generation table.

`SYS_HANDLE_INFO` (18) takes `{ header, handle }` (16 bytes) and returns
`{ header, object_type, rights, object_id, reserved }` (24 bytes). It requires
no right beyond ownership and never exposes another process's handles.

`SYS_ENDPOINT_CREATE` (19) takes `{ header, flags, reserved }` (16 bytes;
`flags` and `reserved` must be zero) and returns `{ header, endpoint_handle }`
(16 bytes). The new endpoint handle carries `SEND | RECEIVE | CALL | TRANSFER`.
The endpoint table has `MAX_ENDPOINTS = 32` objects; an exhausted endpoint or
handle table returns `STATUS_BUSY` or `STATUS_TABLE_FULL`.

### Synchronous copy-through IPC (Option A)

There is no persistent kernel payload staging buffer and no general shared
memory. Each live endpoint supports one pending sender and one pending
receiver (rendezvous). Payloads are bounded to `MAX_IPC_PAYLOAD_BYTES = 8192`
bytes and transfer lists to `MAX_TRANSFER_HANDLES = 4` descriptors. Both
complete user ranges are validated before any byte moves; the kernel copies
directly across address spaces through the HHDM with
`AddressSpace::copy_from_space`, so a failed copy exposes no partial payload or
partial handle transfer. Timeouts are scheduler sleep deadlines
(`timeout_ticks` in 100 Hz ticks; zero means wait without timeout); they wake
the task with `STATUS_TIMEOUT`, and cancellation returns `STATUS_CANCELED`.
Closing an endpoint or terminating either peer wakes or completes waiters with
`STATUS_PEER_DEAD` and releases pending state exactly once. The kernel tables
are bounded to `MAX_ENDPOINTS = 32` and `MAX_REPLIES = 32`; full tables return
`STATUS_BUSY` or `STATUS_TABLE_FULL` as defined by the call.

- `SYS_IPC_SEND` (20) takes `IpcSendRequest` (112 bytes): `header`, `flags`,
  `handle_count`, `endpoint_handle`, `payload_ptr`, `payload_len`, `reserved`,
  `timeout_ticks`, `transfers[4]`. `flags` and `reserved` must be zero;
  `handle_count` must be at most four; the endpoint handle needs `SEND`;
  `payload_len` must be at most 8192 bytes and the payload readable. If a
  receiver is already waiting, delivery completes immediately; otherwise the
  sender blocks until a receiver arrives or the timeout expires. Response
  `IpcSendResponse` (16 bytes) carries `bytes_transferred`. A pending sender
  already registered on the endpoint returns `STATUS_BUSY`.
- `SYS_IPC_CALL` (27) takes `IpcCallRequest` (128 bytes): the send fields plus
  `reply_ptr`, `reply_capacity`, `reserved2`. It requires `CALL` on the
  endpoint; `reply_capacity` must be at most 8192 bytes and the reply buffer
  writable. The   caller blocks until the receiver replies, cancels, times out
  (`STATUS_TIMEOUT`), or dies (`STATUS_PEER_DEAD`). The reply bytes are copied
  into `reply_ptr`; `IpcCallResponse` (16 bytes) carries the final `status`
  (`STATUS_OK`, `STATUS_TIMEOUT`, `STATUS_CANCELED` or `STATUS_PEER_DEAD`) and
  `reply_len`.
- `SYS_IPC_RECEIVE` (21) takes `IpcReceiveRequest` (48 bytes): `header`,
  `flags`, `reserved`, `endpoint_handle`, `payload_ptr`, `payload_len`,
  `reserved2`, `timeout_ticks`. It requires `RECEIVE` on the endpoint; the
  receive buffer may be zero-length or up to 8192 bytes and must be writable.
  If no sender is pending, the receiver blocks until one arrives or the timeout
  expires. `IpcReceiveResponse` (64 bytes) carries `reply_handle` (zero for a
  one-way send; a `REPLY`-righted one-shot handle for a call), `sender_pid`,
  `payload_len`, `handle_count` and `installed_handles[4]`. Transferred handles
  are installed in the receiver only after payload copy succeeds; on any
  failure the installed handles and reply object are rolled back.
- `SYS_IPC_REPLY` (22) takes `IpcReplyRequest` (40 bytes): `header`, `flags`,
  `reserved`, `reply_handle`, `payload_ptr`, `payload_len`, `reserved2`. It
  requires a live reply handle carrying `REPLY`; `payload_len` must not exceed
  the caller's `reply_capacity` or 8192 bytes, the reply data must be readable
  and the caller's reply buffer writable. On success the data is copied into
  the caller's `reply_ptr`, `IpcCallResponse` is written with
  `status = STATUS_OK` and `reply_len`, the reply handle is consumed and the
  caller wakes. `IpcReplyResponse` (16 bytes) reports `delivered = 1`. Errors:
  `STATUS_INVALID_ARGUMENT` (payload larger than capacity),
  `STATUS_INVALID_HANDLE` / `STATUS_STALE_HANDLE`, `STATUS_PEER_DEAD` (caller
  gone), `STATUS_FAULT` (copy failed) or `STATUS_STATE` (wake failed).
- `SYS_IPC_CANCEL` (23) takes `IpcCancelRequest` (24 bytes): `header`,
  `reserved`, `flags`, `reply_handle`; the reply handle needs `REPLY` and is
  consumed. When the caller is live it receives `IpcCallResponse` with
  `status = STATUS_CANCELED` and is woken; the response header (8 bytes)
  reports `STATUS_OK`. A caller already dead yields `STATUS_PEER_DEAD`; a
  stale reply handle yields `STATUS_STALE_HANDLE`.
- Transfers: `HandleTransfer` (16 bytes) is `{ handle, rights, reserved }`;
  `reserved` must be zero, `rights` must be a non-empty valid subset of the
  source handle's rights, and the object must be transferable (endpoint or
  shared surface). Sending a non-transferable handle returns
  `STATUS_NOT_TRANSFERABLE`; invalid masks return `STATUS_INVALID_RIGHTS`.
  `SYS_HANDLE_CLOSE` and `SYS_HANDLE_INFO` operate on any handle owned by the
  caller.

### Authenticated identity and principal calls 48-51

Calls 48-51 use the same four-argument versioned-record convention as calls
17-47 and keep `ABI_RECORD_VERSION = 1`. `with_record` validates exact record
lengths, complete user ranges and the request `version`/`length` header before
any handler runs. Existing call 21 (`SYS_IPC_RECEIVE`) keeps its 64-byte
`IpcReceiveResponse` unchanged.

**`CallerIdentity` (72 bytes, `#[repr(C)]`, no implicit padding).** The record
has its own `CALLER_IDENTITY_ABI_VERSION = 1` and fixed size 72; this version is
independent of the global syscall/record version so a future identity layout
change can be versioned without renumbering or changing calls 0-47.

| Offset | Size | Field | Definition |
| --- | --- | --- | --- |
| 0 | 4 | `abi_version` | `CALLER_IDENTITY_ABI_VERSION = 1` |
| 4 | 4 | `size` | `CALLER_IDENTITY_BYTES = 72` |
| 8 | 4 | `principal_kind` | `0` Unauthenticated, `1` System, `2` User |
| 12 | 4 | `role` | `0` None, `1` Standard, `2` Administrator, `3` Service |
| 16 | 8 | `sender_pid` | Kernel-assigned process identifier |
| 24 | 8 | `sender_instance` | Kernel monotonic process-instance token |
| 32 | 4 | `account_id` | Local account identifier (User only) |
| 36 | 4 | `uid` | Local user identifier (User only) |
| 40 | 4 | `gid` | Primary group identifier (User only) |
| 44 | 4 | `session_id` | Login-session identifier (User only) |
| 48 | 8 | `session_generation` | Kernel monotonic bind generation (User only) |
| 56 | 8 | `reserved0` | Must be zero |
| 64 | 8 | `reserved1` | Must be zero |

`CallerIdentity::validate()` rejects any nonzero reserved field, an unsupported
version or size, zero `sender_pid`/`sender_instance`, an unknown kind or role,
and fields that do not match the kind. `Unauthenticated` requires role None and
zero account/UID/GID/session fields. `System` requires role Service and zero
account/UID/GID/session fields. `User` requires role Standard or Administrator,
nonzero account/UID/GID/session fields and nonzero session generation; a User
identity can never carry UID 0. The kernel validates every identity when it
creates or reads a principal and again when it copies a message, and fails
closed on a mismatch between the identity PID and the sender PID.

**Kernel-managed process principals.** Each process slot has one principal
record allocated with the process and removed on successful teardown. Root
images and kernel-started trusted services receive `System`; raw `SYS_SPAWN`
children of `System` or `Unauthenticated` parents receive `Unauthenticated`;
children of a bound `User` parent inherit its user fields with a fresh
`sender_instance`; signed-container applications launched through
`SYS_NEXE_SPAWN` use a parent-derived principal and never gain `System` from
verification. User-facing applications (Terminal, Window Test, Files,
System Monitor, Package Manager, Help and Settings) also launch through the
parent-derived application path (`spawn_app`/`spawn_app_with_stack`), not the
trusted-service path; they are Unauthenticated or user-inherited and cannot
use System storage authority. The accounts service holds a non-transferable
`IdentityAuthority` handle (`0x0001_0003`, slot 2), binds the caller on a
successful `OP_SIGN_IN` and revokes it on lock/sign-out; the writable storage
probe receives the same authority only in the `storage-write-test` diagnostic
build. Transferring endpoints or reply handles never changes the recorded
sender identity.

- **`SYS_IPC_RECEIVE_IDENTITY` (48)** takes the same 48-byte
  `IpcReceiveRequest` as call 21 and returns a 136-byte
  `IpcReceiveIdentityResponse`: the unchanged 64-byte `IpcReceiveResponse`
  followed by the 72-byte `CallerIdentity`. The kernel validates the sender
  identity in `prepare_sender` at send/call time and binds the pending message
  to that process instance; at delivery it re-reads the sender's current
  principal from the live principal table and returns that identity, so a
  principal revoked, rebound or lowered while the message was queued is
  reported with its current fields. A missing principal or a different process
  instance (PID reuse) fails closed with `STATUS_PEER_DEAD`, and every queued
  handle transfer is revalidated against the sender's live handle table before
  any handle is installed (a closed, revoked or replaced source handle fails
  closed with `STATUS_STALE_HANDLE`). Identity is never read from message
  bytes. The payload, transferred handles, one-shot reply handle and identity
  are delivered atomically; if the response copy fails, installed handles and
  the reply object are rolled back. Timeout, cancellation, fault, peer death and
  pre-delivery error responses return the structurally empty
  `CallerIdentity::EMPTY` (version 1, size 72 and zero identifiers,
  fail-closed) with the status in the response prefix. A
  receiver cannot supply or alter the identity fields. Call 21 continues to
  return only the 64-byte response and leaves recipients unauthenticated for
  identity-based policy.
- **`SYS_IDENTITY_BIND` (49)** takes a 72-byte `IdentityBindRequest`:
  `header` (8), `authority_handle` (u64), `target_pid` (u64),
  `target_instance` (u64), `target_role` (u32), `reserved0` (u32),
  `account_id`, `uid`, `gid`, `session_id` (four u32), `reserved1` (u64) and
  `reserved2` (u64). It returns a 24-byte `IdentityBindResponse`: `header` (8),
  `session_generation` (u64) and `reserved` (u64). The caller must hold an
  `IdentityAuthority` handle with `IDENTITY_BIND`; all reserved fields and the
  target PID/instance must be nonzero; the target process must be live
  (`Created`, `Ready` or `Running`, not exited/faulted) with the exact
  `sender_instance`. With `target_role` Standard or Administrator, all
  account/UID/GID/session values must be nonzero and the response returns the
  fresh nonzero monotonic `session_generation`; the process keeps its
  `sender_instance`. Rebinding a target that is already a `User` also lowers
  every other live `User` principal that shares the target's previous session
  generation (inherited children of the earlier session) to
  `Unauthenticated` with its own PID/instance. With `target_role =
  PRINCIPAL_ROLE_NONE` (revoke), all
  four account/UID/GID/session fields must be zero, and a bound `User`
  principal is lowered to `Unauthenticated` with the same PID/instance and
  `session_generation = 0`, and every other live `User` principal that shares
  the revoked `session_generation` (a raw child spawned while that session was
  active) is also lowered to `Unauthenticated` with its own PID/instance;
  independently bound sessions and `System` stay valid. Revoking an
  unauthenticated target returns `STATUS_STALE_IDENTITY`. A stale
  PID/instance, zombie target or untracked
  target returns `STATUS_STALE_IDENTITY` (26). A bind can never create
  `System`, and a `System` target can only be lowered by that same process
  holding the authority; other targets return `STATUS_PERMISSION`. Invalid
  roles, fields, reserved values or record headers return
  `STATUS_INVALID_ARGUMENT`; a missing/wrong/stale authority handle returns
  the capability status.
- **`SYS_IDENTITY_INFO` (50)** takes an 8-byte header-only
  `IdentityInfoRequest` and returns an 80-byte `IdentityInfoResponse`
  (`ResponseHeader` plus `CallerIdentity`) for the calling process only. It
  cannot query another PID. An active ring-3 process with no valid principal
  record receives `STATUS_STATE` with the structurally empty
  `CallerIdentity::EMPTY` (fail-closed); malformed headers are rejected by the
  common record check.
- **`SYS_IDENTITY_VERIFY` (51)** takes a 24-byte `IdentityVerifyRequest`:
  `header` (8), `target_pid` (u64) and `target_instance` (u64). It returns a
  16-byte `IdentityVerifyResponse`: `header` (8), `live` (u32: one for a live
  match, zero otherwise) and `reserved` (u32: zero). Only a valid `System`
  service principal may call it; other callers receive `STATUS_PERMISSION`.
  `STATUS_OK` with `live = 1` means the same live process instance still holds
  a principal; an exited, faulted, reaped or reused instance (different
  `sender_instance`) returns `STATUS_STALE_IDENTITY` with `live = 0`. Zero PID
  or instance returns `STATUS_INVALID_ARGUMENT`. The reply exposes only the
  liveness bit and never copies another process's identity fields.

**ABI compatibility and versioning.** Calls 48-51 are appended after 0-47;
numbers 0-47, their fixed layouts and their behavior are unchanged, so callers
and services that never use the new calls keep working. The global ABI
`VERSION_VALUE = 0x0410` is not bumped for this additive extension and
`ABI_RECORD_VERSION` stays 1. The identity record carries its own
`abi_version` and exact `size` so future identity changes are checked
independently; a caller must validate both fields. A service that requires
authenticated identity (such as storage) must use call 48 and fail closed on a
missing, malformed, version-mismatched or PID-mismatched identity rather than
falling back to request bytes or a fixed credential.

**Storage and accounts integration.** The storage service receives every
request through call 48, validates the identity against the receive
`sender_pid` and maps it to `System` or `User`/`Administrator` grant subjects.
Every data and administrative operation checks the service-side mount grant;
unauthorized, stale, missing or malformed identities fail with
`STATUS_PERMISSION` without changing state. Before serving a request the
storage service calls `SYS_IDENTITY_VERIFY` for each live handle owner and
reclaims handles of dead process instances, releasing their mount lifecycle
counts so normal unmount can proceed. The accounts service additionally
authorizes every sensitive operation from the caller's captured identity:
`OP_CREATE_OWNER` requires a System service caller; sign-in cannot bind a
System caller or preempt another process's active session; list is System or
the exact bound signed-in user; password change, lock and sign-out require
the exact bound user identity (or the same revoked process instance when
locked); unlock requires that same revoked instance and rebinds with a fresh
session generation; failed binds roll the session controller back. See
[Storage service protocol](#storage-service-protocol) and
[STORAGE-ARCHITECTURE](../storage/STORAGE-ARCHITECTURE.md#86-authenticated-caller-identity-implemented).

### Read-only and writable block and trusted service calls

`SYS_BLOCK_INFO` (24) takes only `{ header }` (8 bytes). It has no handle
field: the handler checks whether the caller's handle table contains a
`BlockDevice` handle with `BLOCK_INFO` for object 1 (primary ATA master) or
object 2 (primary ATA slave) and reports the geometry of the first one found.
`BlockInfoResponse` (32 bytes) carries `block_size` (512), `read_only` (0 for
the primary disk, 1 for the secondary installer source disk), `block_count`,
`max_transfer_blocks` (128) and `reserved`. No handle returns
`STATUS_PERMISSION`; a missing disk returns `STATUS_NO_DEVICE`. The kernel owns
the ATA PIO transport and enforces geometry, LBA range, request size and buffer
range; one read or write is bounded to `MAX_BLOCK_READ_BYTES = 4096` or
`MAX_BLOCK_WRITE_BYTES = 4096` bytes and copies through a bounded 4 KiB kernel
scratch buffer.

`SYS_BLOCK_READ` (25) and `SYS_BLOCK_WRITE` (34) take the same 40-byte record
layout: `header`, `block_device_handle`, `lba`, `count`, `buffer_len`,
`buffer_ptr`. The handle must be `BlockDevice` with `BLOCK_READ` (read) or
`BLOCK_WRITE` (write). `count` must be 1 to `max_transfer_blocks`,
`count * block_size` must not exceed 4096 and must equal `buffer_len`, and
`lba + count` must not exceed `block_count`; each violation returns
`STATUS_INVALID_ARGUMENT`. The read buffer must be writable, the write buffer
readable (`STATUS_FAULT`). `syscall_block_read` / `syscall_block_write` perform
one bounded ATA PIO transfer and report `STATUS_IO` on a transport failure,
`STATUS_NO_DEVICE` when geometry is unavailable and `STATUS_STATE` for a
non-block object. Responses are 12 bytes (`header`, `reserved`).

`SYS_BLOCK_FLUSH` (35) takes `BlockFlushRequest` (16 bytes): `header`,
`block_device_handle`; the handle needs `BLOCK_WRITE`. It issues the ATA
device CACHE FLUSH command and returns `BlockFlushResponse` (12 bytes) with
`STATUS_IO` on failure. The ATA driver uses calibrated TSC time bounds
(IDENTIFY 5 s, data I/O 10 s, CACHE FLUSH 15 s; 2,000,000,000 cycles fallback).

Only the trusted storage service receives a writable primary block handle
(`OBJECT_TYPE_BLOCK_DEVICE`, object ID 1, rights `BLOCK_READ | BLOCK_INFO |
BLOCK_WRITE`); the trusted installer receives object 1 writable and object 2
read-only as its first two handles. Ordinary applications receive only
endpoint or shared-surface handles and never a block handle.

`SYS_SERVICE_START` (26) takes `ServiceStartRequest` (40 bytes): `header`,
`service_id`, `flags`, `control_handle`, `arg_handle`, `reserved`; `flags` and
`reserved` must be zero. The caller must present a `ServiceControl` handle
with `SERVICE_START`. `ServiceStartResponse` (24 bytes) carries `pid` and
`endpoint_handle`. The kernel-registered service identifiers are:

| ID | Service | ID | Service |
| --- | --- | --- | --- |
| 1 | `SERVICE_ID_STORAGE` | 14 | `SERVICE_ID_UPDATE` |
| 2 | `SERVICE_ID_TERMINAL` | 15 | `SERVICE_ID_RECOVERY` |
| 3 | `SERVICE_ID_STORAGE_PROBE` | 16 | `SERVICE_ID_ACCESSIBILITY` |
| 4 | `SERVICE_ID_STARTUP` | 17 | `SERVICE_ID_INSTALLER` |
| 5 | `SERVICE_ID_SESSION` | 18 | `SERVICE_ID_SETUP` |
| 6 | `SERVICE_ID_DISPLAY` | 19 | `SERVICE_ID_SERVICE_MANAGER` |
| 7 | `SERVICE_ID_DEVICE_MANAGER` | 20 | `SERVICE_ID_FILES` |
| 8 | `SERVICE_ID_NETWORK` | 21 | `SERVICE_ID_SYSTEM_MONITOR` |
| 9 | `SERVICE_ID_AUDIO` | 22 | `SERVICE_ID_PACKAGE_MANAGER` |
| 10 | `SERVICE_ID_SETTINGS` | 23 | `SERVICE_ID_HELP` |
| 11 | `SERVICE_ID_ACCOUNTS` | 24 | `SERVICE_ID_WINDOW_TEST` |
| 12 | `SERVICE_ID_SECURITY` | 25 | `SERVICE_ID_SETTINGS_APP` |
| 13 | `SERVICE_ID_PACKAGE` | 26 | `SERVICE_ID_LOGGING` |

The current kernel dispatch implements IDs 1-2, 4-11, 13-15 and 17-26. IDs 3
(diagnostic feature builds only), 12 (`SERVICE_ID_SECURITY`) and 16
(`SERVICE_ID_ACCESSIBILITY`) return `STATUS_NOT_SUPPORTED`. Argument rules
vary by service: `STORAGE`, `STARTUP` and `INSTALLER` require
`arg_handle == 0` (installer also requires both ATA disks present, else
`STATUS_NO_DEVICE`); `TERMINAL`, `SETUP`, `SERVICE_MANAGER` and the client
utilities require an endpoint `arg_handle` (duplicated as a rights subset and
installed as the child's first handle); `SESSION` accepts an optional endpoint
`arg_handle`; `SETTINGS`, `ACCOUNTS`, `PACKAGE`, `AUDIO`, `LOGGING`, `UPDATE`
and `RECOVERY` also require an endpoint argument; `DEVICE_MANAGER`, `NETWORK`
and `DISPLAY` ignore `arg_handle`.
A non-endpoint or invalid argument returns `STATUS_WRONG_TYPE`,
`STATUS_INVALID_HANDLE`, `STATUS_STALE_HANDLE` or `STATUS_INSUFFICIENT_RIGHTS`.
The kernel loader starts the embedded ELF or verified signed `.nexe` image
with the normal validated loader; initial handles are installed
deterministically by the kernel. Storage receives slot 0 block handle and slot
1 endpoint handle; the service manager receives slot 0 `ServiceControl`, slot 1
storage endpoint and slot 2 its own receive endpoint; accounts receives slot 0
storage endpoint, slot 1 receive endpoint and slot 2 `IdentityAuthority`;
audio and network services receive their kernel device handle; display, session, terminal,
setup and installer receive the single-owner display/input ownership; the
client applications receive a registry endpoint. Service starts do not
increment the user spawn test counter. Failures roll back the created process,
endpoint and ownership grants; a full task table returns `STATUS_BUSY`.

### Storage service protocol

The kernel does not parse paths or filesystems. The trusted ring-3 storage
service owns GPT discovery, FAT volumes, mounts, path normalization, directory
and file handles and file data. Clients send versioned
`StorageRequestHeader`/`StorageReplyHeader` records in bounded IPC payloads
(see `crates/syscall/src/storage.rs`). The request header is 16 bytes
(`version`, `opcode`, `sequence`, `reserved`); the reply header is 16 bytes
(`version`, `status`, `sequence`, `payload_len`). The protocol opcodes are
`STORAGE_OP_VOLUMES` (1), `MOUNT_INFO` (2), `OPEN_DIR` (3), `LIST_DIR` (4),
`STAT` (5), `OPEN` (6), `READ` (7), `CLOSE` (8), `CLOSE_DIR` (9),
`OPEN_WRITE` (10), `WRITE` (11), `READ_BIG` (12), `TRUNCATE` (13), `CREATE`
(14), `MKDIR` (15), `REMOVE` (16), `RENAME` (17), `FLUSH` (18),
`VOLUME_RECORD` (19), `FLUSH_VOLUME` (20), `UNMOUNT` (21),
`VOLUME_ENUMERATE` (22), `PARTITION_ENUMERATE` (23), `LIST_DIR_V2` (24),
`STORAGE_STATS` (25) and `MOUNT_GRANT` (26). Filesystem codes are
`STORAGE_FS_UNKNOWN` (0), `FAT12` (1), `FAT16` (2), `FAT32` (3) and `NOVAFS`
(4). Paths are limited to 128 bytes, names to 64 bytes, directory replies to
four entries, small reads to 256 bytes per reply, protocol-v2 data chunks to
4096 bytes and discovered volumes to five. Service handles are
generation-tagged and tied to the full opening principal; stale or foreign
handles are rejected. The service owns its open-file, open-directory and
directory-cache tables in bounded memory. The isolated `storage_probe`
diagnostic verifies volume discovery, directory enumeration, reads and
negative checks over IPC and confirms that the probe holds no block capability.

Opcode 26 (`MOUNT_GRANT`) is additive at `ABI_RECORD_VERSION = 1`. Its 40-byte
`MountGrantRequest` is the 16-byte storage request header followed by
`volume_index` (u32), `action` (u32: `SET = 0`, `REVOKE = 1`), `uid` (u32,
nonzero), `mode` (u32: `READ_ONLY = 1` or `READ_WRITE = 2` for `SET`, zero for
`REVOKE`), `can_edit_label` (u32, zero or one for `SET`, zero for `REVOKE`) and
`reserved` (u32, must be zero). The reply is the 16-byte `FileOpReply`. Only
`System` or an authenticated `Administrator` holding the appropriate identity
may change grants; an administrator still needs an explicit data grant for
reads and writes. Standard users cannot unmount, force-unmount, change grants,
enumerate partitions, read storage statistics or issue a global flush, even
with a data grant. Per-volume flush requires a write grant on a writable mount
(or a read grant on a read-only mount). All existing opcodes 1-25 keep their
layouts; opcode 26 is the only new storage opcode and opcodes 27 and above
remain unknown (`STATUS_NOT_SUPPORTED`).

## Input calls 28-29

`SYS_INPUT_POLL` (28) and `SYS_INPUT_STATUS` (29) use the four-argument
versioned-record convention (`rdi = req_ptr`, `rsi = req_len`, `rdx = resp_ptr`,
`r10 = resp_len`). Requests contain only the versioned record header (and a
zeroed flags/reserved word for poll); the exact record sizes are checked
(16-byte poll request, 36-byte poll response, 8-byte status request, 16-byte
status response).

- `SYS_INPUT_POLL` pops at most one queued keyboard event and one queued pointer
  event per call and reports `INPUT_POLL_KEYBOARD` / `INPUT_POLL_POINTER` flags,
  readiness flags and the optional `KeyEventRecord` and `PointerEventRecord`
  (`dx`, `dy`, buttons, wheel). It is non-blocking and requires the live keyboard
  input owner PID; a valid unauthorized caller gets `STATUS_PERMISSION`, and a
  pointer event is popped only when the caller also owns the pointer queue.
  A nonzero `flags` or `reserved` value yields `STATUS_INVALID_ARGUMENT`.
- `SYS_INPUT_STATUS` is a read-only readiness query for any active ring-3
  caller. It returns `keyboard_ready` and `mouse_ready` flags for the real
  devices; it returns no queue or overflow counters.

Exit/fault cleanup releases ownership deterministically. The neutral session
uses non-blocking polling and status queries; Terminal continues to receive
keyboard events through blocking `SYS_KEY_READ` and also receives pointer
ownership. No shared memory, kernel-side cursor or multi-client routing is
implemented.

## Calls 30-47: shared surfaces, block write, power, signed spawn, audio, network, assets and randomness

All calls 30-47 use the common four-argument versioned-record convention of
calls 17-27: exact request/response lengths, complete range validation, a
`RecordHeader::version`/`length` check that writes a `STATUS_INVALID_ARGUMENT`
response on mismatch, and a handler-written `ResponseHeader::status`. Record
sizes below are enforced by `with_record`; each call returns
`ERROR_ARGUMENT` (wrong record length), `ERROR_FAULT` (bad pointer),
`ERROR_INVALID` (unknown number handled by the table) or `ERROR_STATE`
(ring-0/non-running caller) before its handler runs.

### Graphics shared surfaces 30-33

Bounded shared-memory surfaces are a graphics-only capability object; file
transfers stay on the IPC payload path. Surfaces are created with dimensions
64-1280 by 48-768 pixels (`SHARED_SURFACE_MIN_WIDTH`, `SHARED_SURFACE_MAX_WIDTH`,
`SHARED_SURFACE_MIN_HEIGHT`, `SHARED_SURFACE_MAX_HEIGHT`), XRGB8888 pixels
(`SURFACE_FORMAT_XRGB8888 = 1`) and at most `MAX_SURFACE_BYTES`; the kernel
holds at most `MAX_SHARED_SURFACES = 16` live surfaces and each surface at most
`MAX_SURFACE_FRAMES = 960` frames.

- `SYS_SHARED_SURFACE_CREATE` (30): request `SharedSurfaceCreateRequest`
  (24 bytes) `{ header, width, height, flags, reserved }`; `flags` and
  `reserved` must be zero. `SharedSurfaceCreateResponse` (40 bytes)
  `{ header, handle, base_address, byte_len, stride, surface_id, reserved }`.
  The surface is allocated, mapped writable into the caller's address space and
  returned with a handle carrying `SURFACE_MAP | SURFACE_READ | SURFACE_WRITE |
  TRANSFER`; `stride = width * 4`. No existing handle is required: any active
  ring-3 process may create a surface. Errors: `STATUS_INVALID_ARGUMENT`
  (flags/reserved/dimensions), `STATUS_BUSY` (surface table or address-space
  limit), `STATUS_STATE` (allocation/mapping failure).
- `SYS_SHARED_SURFACE_INFO` (31): request (16 bytes) `{ header, handle }`;
  response `SharedSurfaceInfoResponse` (32 bytes) `{ header, width, height,
  format, stride, byte_len, surface_id }`. Requires a `SharedSurface` handle
  with `SURFACE_MAP`; returns `format = 1`, `stride = width * 4`. A missing
  object returns `STATUS_NOT_FOUND`.
- `SYS_SHARED_SURFACE_MAP` (32): request (24 bytes) `{ header, handle, flags,
  reserved }`; `reserved` must be zero and `flags` may contain only bit 0
  (`SHARED_SURFACE_MAP_WRITABLE`). Requires `SURFACE_MAP | SURFACE_READ`, plus
  `SURFACE_WRITE` when the writable flag is set. Maps the surface into the
  caller's address space (writable only with the flag) and returns
  `SharedSurfaceMapResponse` (24 bytes) `{ header, base_address, byte_len,
  reserved }`. Errors: `STATUS_BUSY` (address-space limits), `STATUS_STATE`
  (already mapped), `STATUS_PERMISSION` (mapping permission failure),
  `STATUS_INVALID_ARGUMENT` (invalid range/arguments) or capability statuses.
- `SYS_SHARED_SURFACE_UNMAP` (33): request (24 bytes) `{ header,
  base_address, byte_len, reserved }`; `reserved` must be zero. Unmaps the
  range previously mapped by the caller (`base_address`, `byte_len`); no
  handle is required. Response (8 bytes) is a header only. A range that is not
  mapped returns `STATUS_STATE`; other mapping errors use the statuses above.
  Unmapping decrements the surface mapping count; the object is freed when the
  last handle and mapping are gone.

### Writable block I/O 34-35

`SYS_BLOCK_WRITE` (34) and `SYS_BLOCK_FLUSH` (35) are described in
[Read-only and writable block and trusted service calls](#read-only-and-writable-block-and-trusted-service-calls).
Both require a `BlockDevice` handle carrying `BLOCK_WRITE`; only the trusted
storage and installer paths receive that right.

### Power 36

`SYS_POWER` (36) takes `PowerRequest` (24 bytes) `{ header, action, flags,
control_handle }` with `flags` must be zero, and returns `PowerResponse`
(16 bytes) `{ header, supported_flags, action }`.

- `POWER_ACTION_QUERY` (0) succeeds for any active ring-3 caller without a
  handle and reports `supported_flags` (`POWER_FLAG_SHUTDOWN_SUPPORTED = 1`,
  `POWER_FLAG_RESTART_SUPPORTED = 2`; both are reported on the supported QEMU
  profile) and the echoed `action`.
- `POWER_ACTION_SHUTDOWN` (1) and `POWER_ACTION_RESTART` (2) require a
  `ServiceControl` handle with `SERVICE_START` in `control_handle`. They request
  ACPI S5 shutdown through the PM1a control port (PIIX4 fallback `0x604`) or a
  restart through port `0xCF9` with an 8042 pulse-reset fallback. If the action
  cannot be initiated the response reports `STATUS_NOT_SUPPORTED`; otherwise
  the machine leaves the kernel, so a response is normally not observed.
- Any other action returns `STATUS_INVALID_ARGUMENT`.

### Signed `.nexe` spawn 37

`SYS_NEXE_SPAWN` (37) takes `NexeSpawnRequest` (32 bytes) `{ header,
container_ptr, container_len, purpose, flags, reserved }`; `flags` and
`reserved` must be zero, `purpose` is `NEXE_PURPOSE_SYSTEM = 1` or
`NEXE_PURPOSE_APP = 2`, and `container_len` is 1 to
`MAX_NEXE_CONTAINER_BYTES = 524288` bytes. It returns `NexeSpawnResponse`
(16 bytes) `{ header, pid }`. The complete container is copied from the
caller's readable memory (`STATUS_FAULT` on a failed copy), verified in ring 0
against the embedded development trust store (signature, trusted key, key
state, purpose, manifest, entry hashes and strict ELF validation), and loaded
as a child only after verification succeeds. The child starts with a fresh,
empty handle table and inherits no capabilities from the caller. Any active
ring-3 caller may invoke the call, but no caller can bypass verification.

Error mapping: invalid signature, untrusted key, unusable or missing key, wrong
purpose, unsigned container where not allowed, or an invalid unsigned
container return `STATUS_PERMISSION`; malformed containers, bad hashes,
manifest errors, unsupported versions and metadata expiry/rollback return
`STATUS_INVALID_ARGUMENT`; task/process table limits return `STATUS_BUSY` and
other spawn/load failures return `STATUS_STATE`. Verification is fail-closed:
no error path returns executable bytes or creates a process. Embedded
production services are verified through the same trust store during
`SYS_SERVICE_START`.

### Audio 38-39

Both calls require an `AudioDevice` handle (object ID 1) carrying
`AUDIO_CONTROL`; the kernel grants it only to the trusted audio service.

- `SYS_AUDIO_INFO` (38): request (16 bytes) `{ header, device_handle }`;
  response `AudioInfoResponse` (40 bytes) `{ header, ready, status_code,
  sample_rate, channels, max_chunk_bytes, queued_bytes, reserved }`. It reports
  the actual HDA state: `ready` (0/1), driver status code, fixed 48000 Hz,
  2 channels, `MAX_AUDIO_CHUNK_BYTES = 4096`, and queued ring bytes computed
  from written minus hardware-consumed totals. A missing or wrong handle
  returns the capability status (`STATUS_INVALID_HANDLE`,
  `STATUS_STALE_HANDLE`, `STATUS_WRONG_TYPE`, `STATUS_INSUFFICIENT_RIGHTS` or
  `STATUS_STATE` for a mismatched device object).
- `SYS_AUDIO_WRITE` (39): request `AudioWriteRequest` (32 bytes) `{ header,
  device_handle, data_ptr, data_len, reserved }`; `data_len` is 1 to
  `MAX_AUDIO_CHUNK_BYTES = 4096` and the buffer must be readable
  (`STATUS_FAULT`). Response `AudioWriteResponse` (16 bytes) `{ header,
  bytes_accepted, reserved }`. PCM16 bytes are appended into the bounded DMA
  ring; `bytes_accepted` may be less than `data_len` when the ring has limited
  free space (including zero with `STATUS_OK` when the ring is full).
  An unavailable device returns `STATUS_NO_DEVICE`; a position-register read
  failure returns `STATUS_IO`.

### Networking 40-42

All three calls require a `NetworkDevice` handle (object ID 1) carrying
`NETWORK_CONTROL`; the kernel grants it only to the trusted network service.
Frames are raw Ethernet frames bounded to `MAX_NET_FRAME_BYTES = 2048`.

- `SYS_NET_INFO` (40): request (16 bytes) `{ header, device_handle }`; response
  `NetInfoResponse` (64 bytes) `{ header, ready, link_up, driver, mtu, mac[6],
  reserved, rx_frames, tx_frames, dropped_rx, dropped_tx }`. Link state is
  refreshed from the bound NIC before reporting. Kernel NIC driver codes are
  5 for virtio-net and 6 for e1000e; `mtu` defaults to 1500.
- `SYS_NET_TX` (41): request `NetTxRequest` (32 bytes) `{ header,
  device_handle, frame_ptr, frame_len, reserved }`; `reserved` must be zero,
  `frame_len` is 14 to 2048 bytes and the frame must be readable
  (`STATUS_FAULT`). Frames longer than 1518 bytes (1514 for virtio-net) return
  `STATUS_INVALID_ARGUMENT`. `NetTxResponse` (16 bytes) `{ header, queued,
  reserved }` reports `queued = 1` when the frame was submitted. A not-ready
  device returns `STATUS_NO_DEVICE`; a full transmit ring returns
  `STATUS_BUSY`; other submit failures return `STATUS_STATE`.
- `SYS_NET_RX` (42): request `NetRxRequest` (32 bytes) `{ header,
  device_handle, buffer_ptr, capacity, reserved }`; `capacity` is 14 to 2048
  bytes. The kernel polls a fixed receive queue; when it is empty the response
  status is `STATUS_END_OF_FILE`. A queued frame larger than `capacity` returns
  `STATUS_INVALID_ARGUMENT`; the destination range must be writable and the
  frame is popped only after a successful copy (`STATUS_FAULT` otherwise).
  `NetRxResponse` (16 bytes) `{ header, frame_len, reserved }` reports the
  copied length. A not-ready device returns `STATUS_NO_DEVICE`.

The network service builds IPv4/ARP/DHCP/ICMP/UDP/TCP/DNS protocol frames in
ring 3 with the host-tested `nova-networking` crate; the kernel transports
frames only and validates every buffer and length.

### Device inventory 43

`SYS_DEVICE_LIST` (43) takes `DeviceListRequest` (8 bytes) `{ header }` from any
active ring-3 caller and returns `DeviceListResponse` (784 bytes) `{ header,
count, reserved, devices[24] }` (`MAX_DEVICE_RECORDS = 24`). Each
`DeviceRecord` is 32 bytes: `kind`, `bus`, `vendor`, `device`, `class_code`,
`state`, `driver_id`, `reserved`. `class_code` packs `(class << 16) |
(subclass << 8) | programming_interface`; `vendor` and `device` are the raw
16-bit PCI identifiers. `state` is a kernel-defined code: 0 present with no
active driver, 1 driver bound and ready, 2 driver bound but not ready, 3
unsupported by the kernel driver set. `driver_id` is 0 when no driver is bound
and otherwise a kernel driver code (for example 1 ATA PIO, 3 xHCI, 4 HDA, 5
virtio-net, 6 e1000e, 7 `edu`). The device-manager service combines this list
with its catalog to expose user-facing state; unbound devices are never
reported as working drivers.

### Non-blocking child wait 44

`SYS_WAIT_TRY` (44) takes `WaitTryRequest` (16 bytes) `{ header, pid }` and
returns `WaitTryResponse` (24 bytes) `{ header, state, reserved, exit_code }`
for any active ring-3 caller. It never blocks:

- `state = 0`: the named direct child is still live and has not exited.
- `state = 1`: the child exited or faulted; its status is in `exit_code` and
  the child record was reaped. The exit status follows the same
  error-range rule as `SYS_WAIT`.
- `state = 2`: no such direct child (unknown PID, another process's child, or
  `pid == 0` or the caller's own PID). The response status is `STATUS_OK`.

A requested reap that cannot complete returns `STATUS_IO`; a wait-table error
or invalid target PID yields `state = 2`. A live child remains waitable later
through `SYS_WAIT_TRY` or `SYS_WAIT`.

### Embedded assets 45-46

Both calls are available to any active ring-3 caller and expose only the
kernel-embedded read-only asset table. `ASSET_ID_STARTUP_CHIME = 1` is the
canonical startup chime WAV.

- `SYS_ASSET_INFO` (45): request (16 bytes) `{ header, asset_id, reserved }`
  (`reserved` must be zero); response (16 bytes) `{ header, size, reserved }`.
  An unknown asset ID returns `STATUS_NOT_FOUND`.
- `SYS_ASSET_READ` (46): request `AssetReadRequest` (32 bytes) `{ header,
  asset_id, reserved, offset, length, buffer_ptr }`; `reserved` must be zero,
  `length` is 1 to `MAX_ASSET_READ_BYTES = 4096`, and `offset + length` must
  not exceed the asset size (`STATUS_INVALID_ARGUMENT` otherwise). The bytes
  are copied to the writable user buffer (`STATUS_FAULT` on failure);
  response `AssetReadResponse` (16 bytes) `{ header, bytes_read, reserved }`.
  Unknown asset IDs return `STATUS_NOT_FOUND`.

### Hardware randomness 47

`SYS_RANDOM` (47) takes `RandomRequest` (24 bytes) `{ header, length, reserved,
buffer_ptr }`; `reserved` must be zero and `length` is 1 to
`MAX_RANDOM_BYTES = 256`. It returns `RandomResponse` (24 bytes) `{ header,
bytes_written, reserved, source, reserved2 }`. The kernel reads CPUID leaf 1
ECX bit 30 (`RDRAND`) and leaf 7 EBX bit 18 (`RDSEED`); when `RDSEED` is
available it is preferred, otherwise `RDRAND` is used, retrying up to 32 times
per 8-byte chunk. If neither instruction exists or the source fails to
produce bytes, the call fails closed with `STATUS_NOT_SUPPORTED` and writes no
bytes. On success the writable user buffer is validated and filled
(`STATUS_FAULT` on failure), `bytes_written = length` and `source = 1`. There
is no software PRNG fallback in the kernel.

## Record sizes

| Call | Request bytes | Response bytes | Request / response types |
| --- | --- | --- | --- |
| 17 | 24 | 8 | `HandleCloseRequest` / `HandleCloseResponse` |
| 18 | 16 | 24 | `HandleInfoRequest` / `HandleInfoResponse` |
| 19 | 16 | 16 | `EndpointCreateRequest` / `EndpointCreateResponse` |
| 20 | 112 | 16 | `IpcSendRequest` / `IpcSendResponse` |
| 21 | 48 | 64 | `IpcReceiveRequest` / `IpcReceiveResponse` |
| 22 | 40 | 16 | `IpcReplyRequest` / `IpcReplyResponse` |
| 23 | 24 | 8 | `IpcCancelRequest` / `IpcCancelResponse` |
| 24 | 8 | 32 | `BlockInfoRequest` / `BlockInfoResponse` |
| 25 | 40 | 12 | `BlockReadRequest` / `BlockReadResponse` |
| 26 | 40 | 24 | `ServiceStartRequest` / `ServiceStartResponse` |
| 27 | 128 | 16 | `IpcCallRequest` / `IpcCallResponse` |
| 28 | 16 | 36 | `InputPollRequest` / `InputPollResponse` |
| 29 | 8 | 16 | `InputStatusRequest` / `InputStatusResponse` |
| 30 | 24 | 40 | `SharedSurfaceCreateRequest` / `SharedSurfaceCreateResponse` |
| 31 | 16 | 32 | `SharedSurfaceInfoRequest` / `SharedSurfaceInfoResponse` |
| 32 | 24 | 24 | `SharedSurfaceMapRequest` / `SharedSurfaceMapResponse` |
| 33 | 24 | 8 | `SharedSurfaceUnmapRequest` / `SharedSurfaceUnmapResponse` |
| 34 | 40 | 12 | `BlockWriteRequest` / `BlockWriteResponse` |
| 35 | 16 | 12 | `BlockFlushRequest` / `BlockFlushResponse` |
| 36 | 24 | 16 | `PowerRequest` / `PowerResponse` |
| 37 | 32 | 16 | `NexeSpawnRequest` / `NexeSpawnResponse` |
| 38 | 16 | 40 | `AudioInfoRequest` / `AudioInfoResponse` |
| 39 | 32 | 16 | `AudioWriteRequest` / `AudioWriteResponse` |
| 40 | 16 | 64 | `NetInfoRequest` / `NetInfoResponse` |
| 41 | 32 | 16 | `NetTxRequest` / `NetTxResponse` |
| 42 | 32 | 16 | `NetRxRequest` / `NetRxResponse` |
| 43 | 8 | 784 | `DeviceListRequest` / `DeviceListResponse` |
| 44 | 16 | 24 | `WaitTryRequest` / `WaitTryResponse` |
| 45 | 16 | 16 | `AssetInfoRequest` / `AssetInfoResponse` |
| 46 | 32 | 16 | `AssetReadRequest` / `AssetReadResponse` |
| 47 | 24 | 24 | `RandomRequest` / `RandomResponse` |
| 48 | 48 | 136 | `IpcReceiveRequest` / `IpcReceiveIdentityResponse` |
| 49 | 72 | 24 | `IdentityBindRequest` / `IdentityBindResponse` |
| 50 | 8 | 80 | `IdentityInfoRequest` / `IdentityInfoResponse` |
| 51 | 24 | 16 | `IdentityVerifyRequest` / `IdentityVerifyResponse` |

Record headers are 8 bytes: `RecordHeader { version: u32, length: u32 }` and
`ResponseHeader { version: u32, status: i32 }`. Multi-byte fields are native
little-endian in the defined `#[repr(C)]` layouts; struct sizes are asserted by
host tests in `crates/syscall/src/lib.rs`.

## Entry path

1. Ring-3 code loads the number, arguments (`rdi`, `rsi`, `rdx`, and `r10` for
   calls 17-51), then executes `int 0x80`.
2. The CPU reads the gate from the IDT, switches to the ring-0 stack and clears
   `IF`.
3. `nova_syscall_stub` saves `rbp`, `rbx` and `r12` to `r15`.
4. The stub moves `(rax, rdi, rsi, rdx)` to the SysV arguments
   `(rdi, rsi, rdx, rcx)`. The handler reads the fourth user argument from the
   saved frame slot for `r10`.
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

For calls 17-51, `extended_user_call` first checks that the calling PID is the
running process and has a live address space (`ERROR_STATE` otherwise), then
selects the fixed request/response pair and runs `with_record` as described in
[Common convention](#common-convention). Blocking IPC calls save the user frame
and resume through the scheduler on reply, cancellation, timeout or peer
death; ownership, process state, address space and buffers are revalidated in
resume context before the final copy.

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

Calls 17-51 copy requests with `copy_from_user` into a local record and
validate the response range writable before the handler runs or any state
changes. Data-buffer pointers inside request records (IPC payloads, block
buffers, audio data, network frames, asset buffers, random buffers, `.nexe`
containers and shared-surface pixels) are validated and copied through the same
per-page address-space walk; size fields are checked against the ABI limits
and integer overflow is rejected before any page is touched.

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
  version `0x0410`, call numbers 0-51 (distinct and matching the approved ABI),
  record sizes and field offsets for all surface, input, information, handle,
  IPC, block, service, shared-surface, power, `.nexe`, audio, network,
  device-list, wait-try, asset, random, identity-receive, identity-bind,
  identity-info and identity-verify records, status values, error values,
  unknown numbers, the `CallerIdentity` layout/validation rules and the PID
  cap. Host tests in `nova-security` cover principal creation, inheritance,
  binding, user revocation, System protection, stale instance rejection,
  session-generation monotonicity, termination cleanup and PID reuse without
  inherited authority. Host tests in `nova-accounts` cover the accounts caller
  policy for owner creation, sign-in preemption refusal, list/password/lock
  exact binding, locked-session unlock and sign-out, and session rollback.
- Host Terminal tests cover the four Terminal information commands,
  unavailable-vs-zero output, no-argument validation, help and completion.
- The kernel checks direct calls and calls during timer preemption.
- Ring-3 programs cover valid and rejected pointers, `DF=1`, `NT` clearing and
  invalid saved resume frames.
- The ring-3 security probe includes malformed length and null/kernel-pointer
  checks for syscalls 13-16 in addition to the display and keyboard checks, and
  the boot harness requires its exact check count with zero failures.
- The boot harness requires the syscall marker, loader/isolation marker,
  spawn/wait/orphan markers, saved-slot rejection markers and the Terminal
  information command outputs.
- Runtime acceptance scenarios exercise the extension calls through the
  ring-3 services: shared surfaces and window presentation, storage
  read/write/flush and runtime logging, audio info/write, network info/tx/rx,
  device inventory, service start, non-blocking child reaping, embedded asset
  reads and hardware randomness. The `storage_write` diagnostic identity
  suite exercises calls 48-51 and the real storage authorization path: System
  and lowered user principals, unauthorized read/write/flush/unmount/force
  denials, administrator grant management, read-only denial of writes,
  authorized FAT32 and NovaFS user reads, authorized user writes and flush,
  grant revocation, cross-user handle isolation, stale session handles, stale
  target instance, nonzero reserved fields, invalid role, unsupported
  identity-record version, role-none principal revocation and same-instance
  rebound with a fresh generation, System-only and stale-instance
  `SYS_IDENTITY_VERIFY` checks, and a dead first-probe owner whose leaked
  directory handle is reaped before the verifier probe runs and whose volume
  then cleanly unmounts (38 identity negatives). Its separate markers are
  checked on boot 1; current QEMU status and hashes are recorded in the
  testing and status docs.

## Limits

- Fifty-two calls (0-51). Calls 0-16 are the original ABI `0x0410`
  interface with fixed layouts and the four-entry process snapshot. Calls
  17-27 add handles, Option A synchronous copy-through IPC, block read,
  trusted-service start and input polling; calls 28-29 add single-owner input
  polling and status; calls 30-47 add graphics shared surfaces, writable block
  I/O, power actions, signed `.nexe` spawn, audio and network device access,
  device inventory, non-blocking child wait, embedded assets and hardware
  randomness; calls 48-51 add identity-bearing receive, identity bind/revoke,
  self-identity query and System-only instance liveness verification with
  additive ABI `0x0410` and per-record `CallerIdentity` version 1. Closing the
  last `IdentityAuthority` handle explicitly through `SYS_HANDLE_CLOSE` (17)
  or exiting its last holder revokes every live `User` principal fail-closed.
  There is no general shared memory outside the bounded graphics
  surface object, no asynchronous message queue, no kernel file syscall and no
  general VFS; file access is the storage-service protocol carried over IPC.
- Kernel tables are bounded static memory: 64 handle slots per process, 32
  endpoints, 32 one-shot replies, 16 shared surfaces (up to 960 frames each),
  24 device records, 8192-byte IPC payloads, 4 transfer descriptors, 4096-byte
  block and audio chunks, 2048-byte network frames, 256 random bytes and
  512 KiB `.nexe` containers. Each address space has fixed user-frame and
  table-frame caps; service stacks are fixed per launch (for example storage
  8 pages, service manager 24, display and setup 32, installer 48, package 96,
  settings 256; ordinary spawned processes keep the 4-page user stack).
- `SYS_WRITE` has no terminal object, escapes, formatting or buffering.
- The information calls are read-only aggregates: memory is not per-process,
  process enumeration is bounded to four records, and system bootloader/firmware
  are compiled identity strings. Uptime is unavailable when TSC calibration
  fails.
- Copy-out exists for the Terminal display/input calls, the four read-only
  information calls and the extension handlers. The kernel surface and
  keyboard are single-client services; shared surfaces are bounded graphics
  objects mapped per process. Ring-3 negative tests cover the new call classes.
- No signal, restart, errno table or asynchronous cancellation.
- Per-process capability handles, object types and rights exist for endpoints,
  one-shot replies, block devices, service control, shared surfaces, audio
  devices, network devices and the non-transferable identity-authority object.
  The kernel maintains a process principal and exposes it atomically to
  services through call 48; the accounts   service binds the caller's principal
  on sign-in, revokes it and inherited-session children on lock/sign-out,
  authorizes every sensitive account operation from the captured caller
  identity, and storage enforces per-user grants at runtime and reaps handles
  whose owner process instance is dead. The `storage_write` diagnostic boot
  also drives the real accounts service through System-only owner creation,
  sign-in, lock, unlock, sign-out and caller denials.
  User-facing apps are launched through the parent-derived application path
  and cannot use System storage authority. There is still no general
  mandatory-access-control or OS-wide application login gate: legacy
  information calls remain open to any active ring-3 process, while block,
  audio, network, identity-bind and service-start access require
  kernel-granted handles. Surface and keyboard ownership remain single-owner
  kernel services. Physical hardware was not tested.
- Hardware randomness requires RDRAND or RDSEED and fails closed without one.
  Device-inventory `state`/`driver_id` values describe kernel PCI binding only.
- Error values are not POSIX `errno` values.
- One processor. Physical hardware was not tested.

## Code

- `crates/syscall/src/lib.rs`: numbers, results, errors, record layouts,
  limits, status codes and the pure dispatch table.
- `crates/syscall/src/storage.rs`: storage-service request/reply headers,
  opcodes, limits and record layouts.
- `kernel/src/arch/x86_64/syscall.rs`: gate, stub, dispatch, `with_record`
  validation, PID/PID-related calls, copy-in and read-only information
  handlers.
- `kernel/src/ipc.rs`, `kernel/src/capability.rs`,
  `kernel/src/arch/x86_64/process.rs`: handles, endpoints, one-shot replies,
  synchronous IPC, identity-bearing receive delivery, copy validation and
  address-space range checks.
- `kernel/src/principal.rs`, `crates/security/src/principal.rs`,
  `crates/security/src/lib.rs`: kernel principal table, identity bind/revoke/
  query/verify, `IdentityAuthority` object type, `IDENTITY_BIND` right and
  portable principal policy.
- `services/storage/src/main.rs`, `crates/filesystem/src/authorization.rs`,
  `services/accounts/src/main.rs`, `crates/accounts/src/authority.rs`:
  authenticated caller mapping, per-user mount-grant authorization, dead-owner
  handle reaping and accounts caller/session binding policy.
- `kernel/src/service.rs`: block info/read/write/flush, input poll/status and
  trusted service start.
- `kernel/src/shared_surface.rs`: graphics shared-surface create/info/map/unmap.
- `kernel/src/power.rs`: power query and ACPI shutdown/restart.
- `kernel/src/nexe.rs`: signed container verification and `SYS_NEXE_SPAWN`.
- `kernel/src/hardware.rs`: audio, network, device inventory, `SYS_WAIT_TRY`,
  embedded assets and hardware randomness.
- `kernel/src/process.rs`, `kernel/src/heap.rs` and
  `kernel/src/arch/x86_64/interrupts.rs`: frame/heap statistics, bounded
  process snapshots and TSC-based uptime helpers.
- `kernel/src/display_service.rs`, `kernel/src/drivers/keyboard.rs`,
  `kernel/src/drivers/mouse.rs` and `kernel/src/user_sched.rs`:
  surface/present service, persistent input queues, blocking input wait and
  child reaping.
- `kernel/src/arch/x86_64/idt.rs`: controlled user-fault path.
- `kernel/src/sched.rs`: exit path, loaded-process tests and checks; delegates
  to `kernel/src/user_sched.rs` while the concurrent user scheduler is active.
- `core/test_boot.py` (and the PowerShell wrapper that calls it): required markers.

K4.8 record: [PREEMPTION](../scheduling/PREEMPTION.md).
K4.10 record: [USER-MODE](../usermode/USER-MODE.md).
K4.12 record: [PROCESS-MODEL](../processes/PROCESS-MODEL.md).

[Back to top](#syscall-entry-and-abi-k49-to-k413)
