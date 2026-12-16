# Syscall entry and ABI (K4.9 to K4.13)

**Status:** K4.9 entry, K4.10 ring-3 caller and K4.13 ABI and pointer checks are
complete and QEMU-verified on 2026-12-12.
**Updated 2026-12-16:** ABI `0x040f` adds `SYS_SURFACE_INFO` (10),
`SYS_SURFACE_PRESENT` (11) and `SYS_KEY_READ` (12) for the native Terminal,
together with checked `copy_to_user` and kernel-granted per-process surface and
keyboard ownership (`ERROR_PERMISSION` for valid unauthorized requests); see
[TERMINAL-IMPLEMENTATION](../terminal/TERMINAL-IMPLEMENTATION.md).
`SYS_ADD` is checked, PID values are capped below
the syscall error range, and a bounded two-process preemptive test calls
`SYS_GETPID`/`SYS_ADD` across timer preemption (see
[CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md)).
Bounded `SYS_SPAWN`/`SYS_WAIT`/`SYS_YIELD`/`SYS_GETPPID` calls use exact parent
records; parent exit or fault reaps descendants, failed cleanup is queued and
retried, and invalid live or saved resume frames are contained user faults.

## ABI

| Item | Definition |
| --- | --- |
| Instruction | `int 0x80` through a DPL 3 interrupt gate |
| Number | `rax` |
| Arguments | `rdi`, `rsi`, `rdx`, in that order |
| Result | `rax` |
| Error values | `0xffff_ffff_ffff_ffff` and the next four values |
| ABI version | `0x040f`, returned by `SYS_VERSION` |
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

## Call table

| Number | Name | Arguments | Success result |
| --- | --- | --- | --- |
| 0 | `SYS_PING` | None | `0x41564f4e` (`NOVA`) |
| 1 | `SYS_ADD` | `a`, `b` | `a + b`, checked; overflow returns `ERROR_ARGUMENT` |
| 2 | `SYS_VERSION` | None | `0x040f` |
| 3 | `SYS_EXIT` | Status | Does not return |
| 4 | `SYS_GETPID` | None | Calling PID |
| 5 | `SYS_WRITE` | User pointer, length | Number of bytes written |
| 6 | `SYS_YIELD` | None | `0`; advances to the next ready task |
| 7 | `SYS_SPAWN` | User ELF pointer, length | Child PID; bounded to 16 KiB |
| 8 | `SYS_WAIT` | Child PID | Child exit status; blocks until exit |
| 9 | `SYS_GETPPID` | None | Parent PID, or `0` for a root process |
| 10 | `SYS_SURFACE_INFO` | User pointer, byte count (32) | `0`; writes one `SurfaceInfo` record |
| 11 | `SYS_SURFACE_PRESENT` | User pointer to `SurfacePresent`, byte count (32) | `0`; validates and presents one bounded XRGB8888 rectangle |
| 12 | `SYS_KEY_READ` | User pointer, byte count (8) | `8` (`KEY_EVENT_BYTES`); writes one ordered `KeyEventRecord`, blocking until an event is queued |
| other | None | None | `ERROR_INVALID` |

`SYS_WRITE` writes raw bytes to COM1, not to a terminal device. Length must
be 1 to 256 bytes. The user range must be readable in the calling process.
The Terminal draws through `SYS_SURFACE_INFO`/`SYS_SURFACE_PRESENT` and reads
keyboard events through `SYS_KEY_READ`; there is still no general terminal
device or file syscall.

The surface and keyboard syscalls enforce capability ownership after argument
and user-range validation. The kernel grants single-owner surface and input
capability to the terminal process record only in the controlled launch path;
no syscall can claim, transfer or impersonate it. Valid calls from a different
process return `ERROR_PERMISSION`; malformed arguments return
`ERROR_ARGUMENT` and invalid/unmapped/kernel/noncanonical pointers return
`ERROR_FAULT` before any ownership check. Capabilities are released on every
exit, fault and cleanup path.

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
the buffer from another processor because SMP is not supported. A future
blocking syscall must revalidate after it resumes.

`SYS_SURFACE_INFO`, `SYS_SURFACE_PRESENT` and `SYS_KEY_READ` use checked
copy-out through `AddressSpace::copy_to_user`: the destination range must be
canonical, inside the 64 MiB user window, fully mapped `PRESENT | USER` on
every page, and writable for output records. `SYS_SURFACE_PRESENT` validates
the rectangle against live display geometry and the canonical XRGB8888 format,
rejects zero or oversized rectangles (maximum 16,384 pixels), checks descriptor
flags/reserved fields and the source buffer, and refuses to modify pixels on
any validation failure. `SYS_KEY_READ` blocks with interrupts enabled and HLT
until the persistent keyboard service queues an event; the queued event is
revalidated against the caller's address space before copy-out. A blocked
caller cannot busy-wait.

## Boot checks

Direct kernel-mode calls:

```text
[SYSCALL] Unknown syscall number: 99
[SYSCALL] Syscall entry test started.
[SYSCALL] Ping: 0x41564f4e
[SYSCALL] Add: 42
[SYSCALL] Version: 0x40e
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
  version, error values, unknown numbers, distinct call numbers, exact parent
  records and the PID cap.
- The kernel checks direct calls and calls during timer preemption.
- Ring-3 programs cover valid and rejected pointers, `DF=1`, `NT` clearing and
  invalid saved resume frames.
- The boot harness requires the syscall marker, loader/isolation marker,
  spawn/wait/orphan markers and saved-slot rejection markers.
- Current local host workspace run (2026-12-16): 1,087 tests passed, 0 failed.

## Limits

- Thirteen calls. Bounded process creation, wait, yield and parent-PID calls
  exist for the fixed task/process table, plus one full-screen surface and one
  shared keyboard event queue. No system-info, memory, process-list, uptime,
  file, power, priority, signal or thread service exists.
- `SYS_WRITE` has no terminal object, escapes, formatting or buffering.
- Copy-out exists for the three Terminal calls; negative ring-3 tests for those
  new calls are still a follow-up. The surface and keyboard are single-client
  kernel services, not a per-process surface/focus model.
- No signal, restart, errno table or asynchronous cancellation.
- No capability or user-identity model; every process has the same syscall
  rights.
- Error values are not POSIX `errno` values.
- One processor. Physical hardware was not tested.

## Code

- `crates/syscall/src/lib.rs`: numbers, results, errors and the pure table.
- `kernel/src/arch/x86_64/syscall.rs`: gate, stub, dispatch, PID and copy-in.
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
