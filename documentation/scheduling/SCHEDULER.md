# Calibrated timer and single-core scheduler (K4.6)

**Status:** K4.6 milestone complete and QEMU-verified on 2026-12-12.
**Current state (2026-12-15):** The scheduler policy is unchanged. Later
milestones add cooperative kernel switching ([CONTEXT-SWITCH](CONTEXT-SWITCH.md)),
timer-driven kernel preemption ([PREEMPTION](PREEMPTION.md)) and bounded
two-process ring-3 preemption ([CONCURRENT-USER-PREEMPTION](CONCURRENT-USER-PREEMPTION.md)).
Fixed user task slots also support bounded process cleanup:
`user_sched::release_task_for_cleanup` releases a finished task slot before
process destroy, and failed process cleanup is queued and retried. The K4.6
limits below describe that milestone, not the current kernel.

**Input-wait note (2026-12-16):** The current single-Task Terminal keyboard
wait in `kernel/src/user_sched.rs` keeps the task `Running` and suppresses
scheduler mutation through `KEY_WAIT_ACTIVE` and tick suppression while the
kernel waits in `sti; hlt`. Keyboard and timer interrupts wake the loop, but
other ready user tasks cannot run during that wait. This limitation is
intentionally retained for the single-Terminal MVP; the read-only
system-information syscalls (13-16 in ABI `0x0410`) are synchronous and do not
require a scheduler change. A future multi-task design proposal (not
implemented) adds a true `Blocked` task state, saves the frame and FPU/SSE
state, schedules another ready task or idle, lets the keyboard IRQ wake the
owner without copying user memory in interrupt context, and resumes the syscall
to copy the event. Tests for that proposal are listed in
[PS2-KEYBOARD](../input/PS2-KEYBOARD.md#41-input-wait-architecture-and-limitation).

![Conceptual process lifecycle and cleanup diagram](../../media/diagrams/processes/process-lifecycle.svg)

*Conceptual diagram of the implemented process lifecycle, parent/child rules and cleanup path. It is a conceptual illustration of the current bounded process table and scheduler integration, not a screenshot or runtime capture.*

K4.6 turns the K4.4 test timer into a calibrated 100 Hz tick. It adds a
round-robin scheduler with kernel task records, reserved stacks, policy checks
and a timed tick window.

## Scope

- Measure the timestamp-counter rate with a PIT channel 2 one-shot.
- Measure the local APIC timer rate with a masked one-shot count.
- Compute the timer count for one 100 Hz tick.
- Keep a fallback count when calibration fails, and report the failure.
- Add `nova-sched`, a host-tested round-robin scheduler policy.
- Create three kernel task records with 16 KiB reserved stacks.
- Run a deterministic policy test and a timed tick test at boot.
- Stop the tick and disable interrupts after the test.

Context switching, preemption and user tasks are not part of this milestone.

## Timer calibration

| Step | Method |
| --- | --- |
| TSC rate | PIT channel 2, mode 0, 50 ms window; count TSC cycles until OUT goes high |
| APIC rate | Masked one-shot count from `0xffffffff`; measure 10 ms with the TSC |
| Tick count | `counts_per_tick(apic_hz, 100)` |

QEMU result:

```text
[TIME] TSC frequency: 3096634620 Hz
[TIME] Local APIC timer frequency: 62841800 Hz
[TIME] Local APIC timer calibrated: 628418 counts per tick at 100 Hz.
```

The count fits the 32-bit local APIC initial-count register. The measurement
rejects a TSC rate outside 100 MHz to 20 GHz and an APIC rate outside 100 kHz
to 1 GHz. A rejected measurement uses 625 counts per tick and reports the
fallback. The fallback matches a 100 MHz APIC clock with divide-by-16.

## Scheduler policy

`nova-sched` has a fixed table of eight identifiers. Identifier 0 is reserved
for idle. Every other identifier holds one task.

| Rule | Behaviour |
| --- | --- |
| Add | Identifier `1..7`, non-zero 16-byte-aligned stack top, no duplicates |
| Start | One running task; a second start is rejected |
| Tick | Round-robin from the next identifier; skip empty, finished and non-ready slots |
| Finish | Marks the task finished; a finished task is skipped |
| Counters | Total ticks and per-task selection slices |

The scheduler holds policy only. It does not save registers or change `rsp`.
Each task reserves a real 16 KiB stack for the next milestone.

## Boot test

1. Create tasks A, B and C. Start A.
2. Run five ticks with interrupts disabled. The order must be `B C A B C`.
3. Finish A. Two ticks must select `B C` and skip A.
4. Start the calibrated timer and enable interrupts.
5. Wait for five real timer ticks or a 500 ms timeout.
6. Stop the timer and disable interrupts.

The timed window requires five ticks, the `B C A B C` order and an observed
rate between 50 Hz and 200 Hz. The observed rate in QEMU was 98 Hz.

## Evidence

```text
[SCHED] Scheduler initialization started.
[SCHED] Tasks created: 3
[SCHED] Current task: A
[SCHED] Round-robin selections: B C A B C
[SCHED] Policy slices: A 1, B 2, C 2
[SCHED] Finished-task selections: B C
[SCHED] Round-robin policy passed.
[SCHED] Scheduler tick observed: 5
[SCHED] Observed scheduler rate: 98 Hz
[SCHED] Scheduler self-test passed.
[SCHED] Tick stopped; interrupts disabled.
```

The boot harness requires the calibration, task-creation, policy, tick and
cleanup markers.

## Tests

- `nova-sched` has 16 host tests for task rules, round-robin order, finished
  tasks, counters and error text.
- `nova-time` now has 12 host tests, including the calibration divisor,
  frequency arithmetic and tick-count math.
- Workspace tests: 453 passed, 0 failed.
- Normal, exception and page-fault ISO builds and boots pass.
- QEMU delivered 5 scheduler ticks at 98 Hz with the expected task order.

## Limits

- K4.6 itself had no context switch. K4.7 adds one; see
  [CONTEXT-SWITCH](CONTEXT-SWITCH.md).
- No preemption and no idle task loop.
- The tick stops after the test, so nothing runs between timer interrupts.
- The K4.6 timer test did not expose an uptime service. Current ABI `0x0410`
  adds read-only `SYS_UPTIME_INFO` (16), which derives elapsed seconds and
  milliseconds from an early boot TSC snapshot and calibrated `TSC_HZ`. It does
  not use `TIMER_TICKS` or scheduler `TICK_COUNT` (tests reset those counters)
  and reports `available = 0` instead of zero uptime when calibration failed.
  No wall-clock date service exists.
- Only the bootstrap processor is tested. No SMP startup exists.
- Keyboard input wait currently suppresses scheduler mutation while the task
  stays `Running` (see the input-wait note above); other ready tasks cannot run
  during a Terminal keyboard wait. The true `Blocked` task design is a future
  proposal, not implemented behavior.
- Physical hardware was not tested. The PIT and TSC calibration paths use
  standard PC hardware but are only proven in QEMU.

## Code

- `crates/time/src/lib.rs`: PIT calibration divisor, frequency and tick-count
  arithmetic.
- `crates/sched/src/lib.rs`: round-robin policy and task states.
- `kernel/src/arch/x86_64/interrupts.rs`: TSC and APIC calibration, tick
  start and stop.
- `kernel/src/sched.rs`: task records, reserved stacks, policy test and timed
  tick window.
- `kernel/src/main.rs`: scheduler test call after the interrupt test.
- `core/test_boot.py` (and the PowerShell wrapper that calls it): required markers.

K4.5 record: [IRQ-FRAMEWORK](../interrupts/IRQ-FRAMEWORK.md).
K4.7 adds a cooperative context switch on these task records:
[CONTEXT-SWITCH](CONTEXT-SWITCH.md).

[Back to top](#calibrated-timer-and-single-core-scheduler-k46)
