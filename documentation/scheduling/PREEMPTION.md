# Interrupt-driven preemption (K4.8)

**Status:** K4.8 milestone complete and QEMU-verified on 2026-12-12.
**Current state (2026-12-15):** This kernel-task preemption path still runs at
boot. A separate bounded test now preempts two ring-3 user processes with the
timer interrupt, switching saved user frames and CR3; see
[CONCURRENT-USER-PREEMPTION](CONCURRENT-USER-PREEMPTION.md).

K4.8 makes the timer interrupt switch tasks. Two kernel tasks run their own
loops with interrupts enabled. Each 100 Hz tick selects the next task and moves
the processor to it. The test ends after eight switches and returns to boot.

## Scope

- Switch tasks from inside the timer interrupt, not from a task call.
- Keep the interrupted task resumable at the exact instruction after `iretq`.
- Use the K4.6 round-robin policy and the K4.7 switch.
- Require eight switches and the order `B A B A B A B A`.
- Keep syscall entry, user mode and priorities out of this milestone.

## Mechanism

The timer handler runs on the interrupted task's stack. The assembly entry has
already saved the full register frame there. The Rust handler:

1. Counts the tick and lets the scheduler select the next task.
2. Sends end-of-interrupt to the local APIC.
3. Calls `sched::preempt(selected)`.
4. That call saves the current stack pointer and loads the other task's saved
   stack pointer with `nova_context_switch`.

The saved pointer refers to a frame inside the handler. When the task is
selected again, it resumes in the same handler. The handler returns through
dispatch, the assembly epilogue restores the register frame and `iretq` returns
to the interrupted instruction. The interrupted task does not know it was
preempted.

End-of-interrupt moves before the switch. If the handler switched first, the
timer would stay in service on the other task and block later ticks. The
dispatch path skips its own end-of-interrupt for the timer vector, so each tick
sends exactly one.

The resume path writes the current context pointer again. Without that update,
the next tick would switch from the task that just gave control away.

## Test flow

1. Create tasks A and B. Finish C.
2. Start A on its stack. A yields to B once and B yields to A once, so both
   cooperative contexts point into live task code.
3. A enables interrupts and runs its counter loop.
4. Each timer tick selects B, then A, then B, and so on. The handler switches
   tasks.
5. After eight switches, the next tick finishes both tasks and switches to the
   boot context.
6. Boot stops the timer, clears the preemption pointer and checks the result.

A task also leaves its loop after one second without progress. In that case it
returns to boot and the test fails.

## Evidence

```text
[SCHED] Interrupt-driven preemption test started.
[SCHED] Preemption limit reached; returning to boot.
[SCHED] Preemption order: B A B A B A B A
[SCHED] Preemptions: 8
[SCHED] Task loops: A 292125, B 235961
[SCHED] Interrupt-driven preemption test passed.
[SCHED] Scheduler tick observed: 5
[SCHED] Observed scheduler rate: 99 Hz
[SCHED] Scheduler self-test passed.
[SCHED] Tick stopped; interrupts disabled.
```

Both tasks made progress between switches. The 99 Hz tick window follows the
preemption test and confirms that the timer still works with preemption off.

## Tests

- The boot test requires the preemption-order and pass markers.
- It checks eight switches, the alternating order and a non-zero loop count for
  both tasks.
- K4.8 snapshot workspace tests: 456 passed, 0 failed.
- Normal, exception and page-fault ISO builds and boots pass.
- QEMU: eight timer-driven switches at about 100 Hz, then five more ticks in
  the rate window.

## Limits

- Preemption is enabled only for this boot test. The boot code disables it
  after the test.
- Only two tasks and one processor. There is no priority, load balancing or
  idle task.
- At K4.8: no user mode, floating-point state or guard pages. K4.9 later adds
  syscall entry ([SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md)) and the bounded
  concurrent user test adds ring-3 timer preemption with per-task `FXSAVE`/
  `FXRSTOR` x87/SSE state
  ([CONCURRENT-USER-PREEMPTION](CONCURRENT-USER-PREEMPTION.md)).
  `CR4.OSXSAVE` stays clear, so AVX and wider state are not switched or enabled.
  This kernel-task switch itself still follows the normal function-call
  convention and does not save FPU/SIMD state.
- The final switch leaves the last interrupt frame on the task stack. The test
  then stops using those stacks.
- Physical hardware was not tested.

## Code

- `kernel/src/arch/x86_64/interrupts.rs`: timer handler order and the dispatch
  end-of-interrupt exception for the timer vector.
- `kernel/src/sched.rs`: `on_tick` result, `preempt`, task loops and the boot
  test.
- `kernel/src/arch/x86_64/context.rs`: the K4.7 switch used by preemption.
- `core/test_boot.py` (and the PowerShell wrapper that calls it): required markers.

K4.7 record: [CONTEXT-SWITCH](CONTEXT-SWITCH.md).
K4.9 record: [SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md).

[Back to top](#interrupt-driven-preemption-k48)
