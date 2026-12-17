# Kernel context switching (K4.7)

**Status:** K4.7 milestone complete and QEMU-verified on 2026-12-12.
**Current state (2026-12-15):** The switch remains the return-to-boot mechanism
for the sequential tests and the concurrent user scheduler; ring-3 timer
preemption uses a saved 22-word user interrupt frame instead (see
[CONCURRENT-USER-PREEMPTION](CONCURRENT-USER-PREEMPTION.md)). `finish_to_boot`
terminates and detaches a still-`Running` active user task before the switch
returns to boot, and invalid saved user frames are contained faults.

K4.7 adds a cooperative kernel context switch and a two-task switch test on top
of the K4.6 scheduler. Two tasks run on their reserved stacks, alternate through
the round-robin policy and return to the boot context.

## Scope

- Save and restore the callee-saved registers and the stack pointer.
- Build the first frame for a new kernel task on a reserved stack.
- Switch from boot to task A, between A and B, and back to boot.
- Require the entry order `A B A B` and four switches.
- Keep the tick, preemption and user mode out of this milestone.

## Switch mechanism

One context holds a saved stack pointer:

```rust
#[repr(C)]
pub struct Context {
    pub rsp: u64,
}
```

`nova_context_switch` saves `rbp`, `rbx` and `r12` to `r15`. It stores the
current stack pointer in the first argument, loads the next pointer from the
second argument, restores the registers and returns.

The first frame on a new stack has this layout:

| Offset | Slot |
| --- | --- |
| 0 | `r15` |
| 8 | `r14` |
| 16 | `r13` |
| 24 | `r12` |
| 32 | `rbx` |
| 40 | `rbp` |
| 48 | Entry address |
| 56 | Padding |

The frame is 64 bytes, so the saved pointer is 16-byte aligned. After six pops
and the return, the entry stack is `8 mod 16`, as the System V ABI expects.
`nova_sched::initial_stack_pointer` computes the pointer and has three host
tests for the alignment and the size limit.

## Switch test

1. Create tasks A, B and C and start A. Finish C so exactly two tasks are ready.
2. Prepare the A and B contexts on their 16 KiB stacks.
3. Switch from the boot context to A.
4. A selects B through the scheduler and switches to B.
5. B selects A and switches to A.
6. A selects B again and switches to B.
7. B records its second entry, finishes itself and switches to boot.
8. Boot checks the entry order and the switch count.

A wrong selection aborts the task, logs the reason and returns to boot. The
boot code then fails the test.

## Evidence

```text
[SCHED] Round-robin policy passed.
[SCHED] Context switch test started.
[SCHED] Switch order: A B A B
[SCHED] Context switches: 4
[SCHED] Context switch test passed.
[SCHED] Scheduler tick observed: 5
[SCHED] Observed scheduler rate: 97 Hz
[SCHED] Scheduler self-test passed.
[SCHED] Tick stopped; interrupts disabled.
```

The boot harness requires the switch-order and pass markers.

## Tests

- The K4.7 snapshot had 19 `nova-sched` host tests: initial stack pointer,
  alignment and rejection of a frame stack that is too small or misaligned.
  Later milestones extend `crates/sched`; use `cargo test -p nova-sched` for
  the current count.
- The switch itself is architecture code. The boot test proves the register
  save, the stack change, the resume path and the return to boot.
- K4.7 snapshot workspace tests: 456 passed, 0 failed.
- Normal, exception and page-fault ISO builds and boots pass.
- QEMU: entry order `A B A B`, four switches, then five timer ticks at 97 Hz.

## Limits

- The switch is cooperative. A task switches only when it calls the switch.
  K4.8 adds timer-driven preemption on this switch: [PREEMPTION](PREEMPTION.md).
- Interrupts are disabled for the test. There is no interrupt-driven
  preemption and no idle loop.
- Only the SysV callee-saved registers `rbp`, `rbx` and `r12` to `r15` are
  saved. The switch is a normal function call, so caller-saved registers and
  `xmm` registers follow the call convention and are not kept.
- No floating-point state, no guard pages and no per-task privilege change.
- One bootstrap processor. Physical hardware was not tested.

## Code

- `kernel/src/arch/x86_64/context.rs`: context type, assembly switch and first
  frame builder.
- `crates/sched/src/lib.rs`: initial stack pointer and its tests.
- `kernel/src/sched.rs`: task entries, switch test and boot verification.
- `core/test_boot.py` (and the PowerShell wrapper that calls it): required markers.

K4.6 record: [SCHEDULER](SCHEDULER.md).
K4.8 record: [PREEMPTION](PREEMPTION.md).

[Back to top](#kernel-context-switching-k47)
