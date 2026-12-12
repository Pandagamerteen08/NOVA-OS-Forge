# Syscall entry (K4.9)

**Status:** Complete and QEMU-verified on 2026-12-12.

K4.9 adds a software syscall gate, a small call table and a boot test that runs
calls from boot code and from the preemptive task loops.

## Scope

- A ring-0 `int 0x80` gate with a dedicated assembly stub.
- Number in `rax`, arguments in `rdi`, `rsi` and `rdx`, result in `rax`.
- Three calls: ping, add and version. An unknown number returns an error value.
- A host-tested dispatch table in `nova-syscall`.
- Boot checks for direct calls and calls from preemptible tasks.
- User mode, a per-process table and pointer validation are later work.

## Entry path

1. The caller loads the number and arguments, then executes `int 0x80`.
2. The CPU loads the gate target from the IDT and clears `IF`.
3. `nova_syscall_stub` saves `rbp`, `rbx` and `r12` to `r15`.
4. The stub moves `rax` to `rdi`, `rdi` to `rsi`, `rsi` to `rdx` and `rdx` to
   `rcx`, so the Rust handler receives the SysV order.
5. The stub aligns the stack, calls `nova_syscall_handler` and restores the
   saved registers.
6. The result returns in `rax`. `iretq` restores `RIP`, `CS` and `RFLAGS`.

The gate is an interrupt gate. A timer interrupt cannot preempt a syscall
between entry and `iretq`. Interrupts run again after the return. K4.10 makes
the gate DPL 3, so ring-3 code can call it:
[USER-MODE](../usermode/USER-MODE.md).

## Call table

| Number | Name | Result |
| --- | --- | --- |
| 0 | `SYS_PING` | `0x41564f4e` (`NOVA` in little-endian bytes) |
| 1 | `SYS_ADD` | First argument plus second, wrapping |
| 2 | `SYS_VERSION` | `0x0409`, version 4.9 |
| 3 | `SYS_EXIT` | Kernel intercepts; never returns to the caller |
| other | None | `u64::MAX` and one error count |

The kernel counts every call, every unknown call and the last result.

## Boot test

Direct calls run with interrupts disabled:

```text
[SYSCALL] Unknown syscall number: 99
[SYSCALL] Syscall entry test started.
[SYSCALL] Ping: 0x41564f4e
[SYSCALL] Add: 42
[SYSCALL] Version: 0x409
[SYSCALL] Errors: 1
[SYSCALL] Syscall entry test passed.
```

The test requires the exact results, four calls, one error and the error value
as the last result.

The preemption task loops call `SYS_ADD` every 256 iterations. The kernel
checks each result against the task identifier. Timer preemption can arrive
between calls, so the test proves the syscall path under the preemptive
scheduler:

```text
[SYSCALL] Syscalls under preemption: 1952
[SCHED] Interrupt-driven preemption test passed.
```

## Tests

- `nova-syscall` has 8 host tests for the call results, the wrap rule, the
  error value, the unused argument and distinct call numbers.
- The boot test covers gate installation, argument moves, return value,
  unknown-call counting and calls under preemption.
- Workspace tests: 464 passed, 0 failed.
- Normal, exception and page-fault ISO builds and boots pass.
- QEMU: 4 direct calls, 1 rejected number and 1952 calls under preemption.

## Limits

- K4.9 ran every call at ring 0. K4.10 adds one ring-3 caller and the exit
  path; general user processes are later work.
- Arguments are plain integers. There is no pointer validation or copy-in and
  copy-out.
- Three calls only. No file, memory, process or time service.
- No syscall restart, signal or errno table.
- One processor. Physical hardware was not tested.

## Code

- `crates/syscall/src/lib.rs`: call numbers, results and the dispatch table.
- `kernel/src/arch/x86_64/syscall.rs`: gate, stub, handler and caller helper.
- `kernel/src/main.rs`: gate installation before the scheduler test.
- `kernel/src/sched.rs`: direct syscall test and calls in the preemption loops.
- `scripts/core/test_boot.py` and `scripts/Test-NOVA.ps1`: required markers.

K4.8 record: [PREEMPTION](../scheduling/PREEMPTION.md).
K4.10 record: [USER-MODE](../usermode/USER-MODE.md).
