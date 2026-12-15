# Syscall entry and ABI (K4.9 to K4.13)

**Status:** K4.9 entry, K4.10 ring-3 caller and K4.13 ABI and pointer checks are
complete and QEMU-verified on 2026-12-12.
**Updated 2026-12-15:** `SYS_ADD` is now checked, PID values are capped below
the syscall error range, and a bounded two-process preemptive test calls
`SYS_GETPID`/`SYS_ADD` across timer preemption (see
[CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md)).

## ABI

| Item | Definition |
| --- | --- |
| Instruction | `int 0x80` through a DPL 3 interrupt gate |
| Number | `rax` |
| Arguments | `rdi`, `rsi`, `rdx`, in that order |
| Result | `rax` |
| Error values | `0xffff_ffff_ffff_ffff` and the next four values |
| ABI version | `0x040d`, returned by `SYS_VERSION` |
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
| `u64::MAX - 4` | `ERROR_PERMISSION` | Reserved for an access failure |

`nova-syscall` provides `is_error`. Normal results are small values, so the
current error set cannot collide with them. A future ABI change must bump
`SYS_VERSION`; callers must not infer capabilities from the version alone.

## Call table

| Number | Name | Arguments | Success result |
| --- | --- | --- | --- |
| 0 | `SYS_PING` | None | `0x41564f4e` (`NOVA`) |
| 1 | `SYS_ADD` | `a`, `b` | `a + b`, checked; overflow returns `ERROR_ARGUMENT` |
| 2 | `SYS_VERSION` | None | `0x040d` |
| 3 | `SYS_EXIT` | Status | Does not return |
| 4 | `SYS_GETPID` | None | Calling PID |
| 5 | `SYS_WRITE` | User pointer, length | Number of bytes written |
| other | None | None | `ERROR_INVALID` |

`SYS_WRITE` writes raw bytes to COM1, not to a terminal device. No terminal
subsystem exists. Length must be 1 to 256 bytes. The user range must be
readable in the calling process.

`SYS_ADD` uses checked addition. An overflow, or a sum equal to one of the
top-five reserved error values, returns `ERROR_ARGUMENT`, so no successful
result can be confused with an error.

There is no yield call. The scheduler handoff runs from the timer interrupt,
not from a user request.

## Entry path

1. Ring-3 code loads the number and arguments, then executes `int 0x80`.
2. The CPU reads the gate from the IDT, switches to the ring-0 stack and clears
   `IF`.
3. `nova_syscall_stub` saves `rbp`, `rbx` and `r12` to `r15`.
4. The stub moves `(rax, rdi, rsi, rdx)` to the SysV arguments
   `(rdi, rsi, rdx, rcx)`.
5. The stub aligns the stack, calls `nova_syscall_handler` and restores the
   saved registers.
6. The handler returns a value in `rax`; `iretq` restores `RIP`, `CS` and
   `RFLAGS`.

`SYS_EXIT` and a contained user fault do not use step 6. In the concurrent
scheduler path they finish the current task and either switch CR3 to the next
ready user task and resume its saved 22-word frame with `iretq`, or restore the
kernel CR3 and return to the boot context when no task remains. The sequential
path restores the kernel CR3 and returns to the saved boot context. CR3 switches
flush cached translations.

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

No syscall writes to user memory yet. `validate_user_range` has a write mode
for a future copy-out call, but it is not exposed through the ABI.

## Boot checks

Direct kernel-mode calls:

```text
[SYSCALL] Unknown syscall number: 99
[SYSCALL] Syscall entry test started.
[SYSCALL] Ping: 0x41564f4e
[SYSCALL] Add: 42
[SYSCALL] Version: 0x40d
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
  on `[USER] DF=1 test\n` before clearing `DF`, then call `SYS_GETPID` and
  checked `SYS_ADD` 500,000 times each across timer preemption and exit with
  `PID + 10`; observed exit codes are 24 and 25 (at least six timer
  preemptions per entry in the final clean boot; exact counts vary per run).
- Syscall entry executes `cld` before saving registers or calling Rust, so the
  DF=1 user call cannot reverse kernel string copies; the user's saved RFLAGS
  restore DF on `iretq`. The host harness requires exactly two
  `[USER] DF=1 test` outputs, one from each concurrent process.

QEMU output includes:

```text
NOVA-ELF-A
[SYSCALL] Syscalls under preemption: 2173
```

## Tests

- `nova-syscall` now has 12 host tests for results, checked addition and
error-range rejection, the ABI version, error values, unknown numbers and
distinct call numbers; `nova-process` has 20 tests including the PID cap.
- The kernel checks direct calls and calls during timer preemption.
- Ring-3 programs cover valid and rejected pointers.
- The boot harness requires the syscall marker and the loader/isolation marker.
- Full workspace: 522 tests passed.

## Limits

- Six calls. No memory, file, device, time, yield or process-creation service.
- `SYS_WRITE` has no terminal object, escapes, formatting or buffering.
- No copy-out syscall, so the write-permission path is tested only by address
  space unit checks, not from ring 3.
- No signal, restart, errno table or asynchronous cancellation.
- No capability or user-identity model; every process has the same syscall
  rights.
- Error values are not POSIX `errno` values.
- One processor. Physical hardware was not tested.

## Code

- `crates/syscall/src/lib.rs`: numbers, results, errors and the pure table.
- `kernel/src/arch/x86_64/syscall.rs`: gate, stub, dispatch, PID and copy-in.
- `kernel/src/arch/x86_64/process.rs`: range walk and `copy_from_user`.
- `kernel/src/arch/x86_64/idt.rs`: controlled user-fault path.
- `kernel/src/sched.rs`: exit path, loaded-process tests and checks; delegates
to `kernel/src/user_sched.rs` while the concurrent user scheduler is active.
- `core/test_boot.py` (and the PowerShell wrapper that calls it): required markers.

K4.8 record: [PREEMPTION](../scheduling/PREEMPTION.md).
K4.10 record: [USER-MODE](../usermode/USER-MODE.md).
K4.12 record: [PROCESS-MODEL](../processes/PROCESS-MODEL.md).

[Back to top](#syscall-entry-and-abi-k49-to-k413)
