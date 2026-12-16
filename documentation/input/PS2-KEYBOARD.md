# PS/2 Keyboard Input and Kernel Driver

**Status:** The hardware-independent input core, the kernel PS/2 keyboard driver
and the persistent keyboard service are implemented, host-tested and locally
QEMU-verified on 2026-12-16. The driver runs a bounded boot self-test with real
IRQ delivery and QEMU monitor key injection, then keeps i8042/IRQ1 active for
ordered event delivery to the native ring-3 Terminal through `SYS_KEY_READ`.
Ctrl+Alt+T focuses the single Terminal instance. No desktop input router or
pointer/mouse support exists. See
[TERMINAL-IMPLEMENTATION](../terminal/TERMINAL-IMPLEMENTATION.md).

[![NOVA OS validation status](../../assets/badges/generated/validation-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)

![Conceptual keyboard ownership and event flow diagram](../../media/diagrams/kernel/keyboard-ownership.svg)

*Conceptual diagram of the implemented i8042 IRQ1 to `SYS_KEY_READ` path and its single-owner check. It is a conceptual illustration, not a runtime screenshot; the limitation note in the diagram reflects the current single-task wait behavior described below.*

## 1. Layers

| Layer | Owner | Responsibility |
| --- | --- | --- |
| Input core | `crates/input` | Scan-code set 1 decoder, modifier tracking, fixed-capacity event queue |
| Kernel driver | `kernel/src/drivers/keyboard.rs` | i8042 initialization, IRQ route and handler, queue access, boot self-test |
| Interrupts | `kernel/src/arch/x86_64/{idt.rs,interrupts.rs}` | Vector `0x61` stub/gate and I/O APIC route for ISA IRQ1 |
| Harness | `core/test_boot.py` | Sends monitor keys after the ready marker and validates the decoded sequence and counters |

## 2. Input core (`nova-input`)

- `ScancodeDecoder` decodes PS/2 scan-code set 1 make/break bytes, extended
  `0xE0` keys, the fixed Pause sequence after `0xE1`, unknown scan codes and
  left/right modifier keys.
- `KeyCode` identifies physical keys; `KeyEvent` is `{ code, pressed }`.
- `Modifiers` tracks shift, control, alt and caps lock.
- `KeyQueue<N>` is a bounded fixed-capacity queue with overflow counting;
  pushing into a full queue rejects the newest event and increments the
  overflow counter.
- The crate is `no_std`, allocation-free and contains no `unsafe`.

## 3. Kernel driver and interrupt route

1. With interrupts disabled, the driver initializes the i8042 controller:
   disables both ports, flushes pending output, enables IRQ1 in the controller
   configuration byte while keeping the keyboard clock enabled, enables the
   keyboard port, enables scanning (`0xF4`) and consumes the `0xFA` ACK.
2. `interrupts::claim_keyboard_vector` installs the vector `0x61` gate
   (`nova_irq_keyboard`), registers the handler in `nova-irq`, then programs
   the I/O APIC entry for ISA IRQ1 (GSI from the MADT override, otherwise 1)
   masked first and unmasked only after the gate and handler are live.
3. The handler runs with `IF` clear. It drains at most 16 output bytes per
   interrupt, discards auxiliary-port bytes, counts scancode bytes, decodes each
   byte and pushes complete events into a `KeyQueue<64>`. It does not write the
   local APIC; the shared dispatch path sends EOI after the handler returns.
4. Main-loop access to the shared state happens only inside a
   `without_interrupts` critical section; the handler can therefore never race
   with the consumer on a single processor.
5. `release_keyboard_vector` masks the I/O APIC entry, unregisters the handler
   and clears the gate. Teardown then disables the i8042 keyboard port and
   restores the saved controller configuration with IRQ1 cleared.

## 4. Boot self-test and QEMU evidence

The self-test runs near the end of boot, after graphics and before
`[BOOT] NOVA kernel is alive.` It enables interrupts and prints
`[INPUT] PS/2 keyboard ready.`. It waits up to 2 seconds of calibrated TSC time
for the first injected byte; if no input arrives it restores the controller,
releases the route, prints `[INPUT] PS/2 keyboard self-test skipped: no injected
input.` and returns cleanly. After the first event arrives, the same 5-second
deadline measured from self-test start applies to the eight decoded events. The
host harness
sees the ready marker in the serial log and sends three QEMU monitor commands:

```text
sendkey a 50
sendkey b 50
sendkey shift-x 50
```

Expected sequence: A press/release, B press/release, ShiftLeft press, X
press/release while Shift is held, ShiftLeft release. Observed local QEMU
normal boot on 2026-12-15:

```text
[INPUT] PS/2 keyboard ready.
[INPUT] Key event: A pressed=yes shift=no.
[INPUT] Key event: A pressed=no shift=no.
[INPUT] Key event: B pressed=yes shift=no.
[INPUT] Key event: B pressed=no shift=no.
[INPUT] Key event: ShiftLeft pressed=yes shift=yes.
[INPUT] Key event: X pressed=yes shift=yes.
[INPUT] Key event: X pressed=no shift=yes.
[INPUT] Key event: ShiftLeft pressed=no shift=no.
[INPUT] Keyboard IRQ count: 8
[INPUT] Scancode bytes: 8
[INPUT] Key events: 8
[INPUT] Unsupported bytes: 0
[INPUT] Queue overflows: 0
[INPUT] Modifier state: shift=no ctrl=no alt=no.
[INPUT] PS/2 keyboard test passed.
```

The harness compares the full event sequence, requires a positive IRQ count,
8 scancode bytes, 8 events, zero unsupported bytes, zero queue overflows and
released modifiers. All six local QEMU entries passed this check on 2026-12-15.
On the normal entry (and the driver/dma tests that keep the normal kernel path),
the self-test route is retained and becomes the persistent keyboard service
instead of being torn down after the check. The service keeps a bounded
single-queue of ABI `KeyEventRecord` values with modifier snapshots, handles
queue overflow by dropping the newest event, and detects Ctrl+Alt+T in the IRQ
handler. A latch emits one kernel-generated
`SHORTCUT_FOCUS_TERMINAL` (`0x0100`) event per chord press. Ring-3 Terminal
reads events with `SYS_KEY_READ`, which blocks with interrupts enabled and HLT
until an event arrives. The persistent service records an explicit input owner
PID (`set_input_owner`/`release_input_owner`), granted only by the controlled
kernel Terminal launch path; `SYS_KEY_READ`, the blocking wait and event
delivery require that owner, so another process receives `ERROR_PERMISSION`
and cannot dequeue or impersonate Terminal input. The queue is cleared on
grant and release so stale events cannot cross a focus or session boundary.
The blocked wait suppresses scheduler ticks while the task remains `Running`
in the kernel halt loop; other ready tasks cannot run during that wait in the
current single-Terminal MVP. The QEMU harness types
commands, edits them and injects `ctrl-alt-t` after the Terminal prompt marker,
and a ring-3 probe verifies unauthorized keyboard reads are denied. The
exception-test, page-fault-test and block-test kernels keep the original bounded
self-test only.

![Historical QEMU serial excerpt showing interrupt-controller initialization and eight decoded PS/2 keyboard events](../../media/evidence/logs/interrupt-keyboard-log.png)

*Historical QEMU/OVMF serial-log excerpt from the pre-final 2026-12-15/16 worktree, not the current candidate and not physical-hardware evidence. It shows the IRQ self-test and eight injected keyboard events (A, B, Shift+X), IRQ/scancode/event counts, zero unsupported bytes and zero queue overflows; the persistent ownership and blocking `SYS_KEY_READ` service was added after this excerpt.*

### 4.1 Input-wait architecture and limitation

The current single-task wait in `kernel/src/user_sched.rs` keeps the Terminal
task `Running` and suppresses scheduler mutation through `KEY_WAIT_ACTIVE` and
tick suppression while the kernel loops in `sti; hlt`. Keyboard and timer
interrupts wake the loop and the event queue is rechecked, but other ready user
tasks cannot run during the keyboard wait. This limitation is intentionally
retained for the single-Terminal MVP; the synchronous read-only information
commands (`system`, `memory`, `processes`, `uptime`) do not require or introduce
a scheduler change.

**Future design proposal (not implemented):** to let other ready tasks run
during a Terminal keyboard wait, add a true `Blocked` task state. The syscall
would save the task frame and FPU/SSE state, mark the task blocked on input, and
schedule another ready task or idle. The keyboard IRQ would mark the owner task
ready and request rescheduling without copying user memory in interrupt
context; after resumption, the syscall would validate and copy the queued event
to the user buffer and return. Required tests include: the blocked task does
not consume CPU, another ready task runs, wake ordering and single delivery,
owner denial, cleanup on exit/fault while blocked, no lost event, and no
IRQ-context user-memory access. This proposal is not part of the current
implementation.

## 5. Tests

- `cargo test -p nova-input`: 30 passed (decoder sequences, modifiers, extended
  and Pause handling, unknown codes, queue order/capacity/overflow/clear).
- QEMU normal boot verifies controller initialization, I/O APIC IRQ1 delivery,
  the IDT handler path, queue handoff, cleanup and serial markers.
- The normal boot marker manifest requires the keyboard ready and passed
  markers when the harness runs; a manual boot without injected keys skips the
  self-test after 2 seconds without reporting failure.

## 6. Limits

- Emulated PS/2 keyboard through the i8042 controller only; no USB HID,
  serial console input, virtual keyboard or physical hardware validation.
- Scan-code set 1 only. There is no keyboard-layout translation, character
  encoding, typematic repeat generation, LED control or key remapping.
- No pointer/mouse driver, no desktop input router and no per-process focused
  input queues: the MVP has one global service queue with a single kernel-granted
owner PID for the Terminal. A spawned child cannot read the queue because
  `SYS_KEY_READ` and `input_wait` check the owner PID and return
  `ERROR_PERMISSION`. Multiple simultaneous input clients and focus switching
  belong to the compositor/input-router milestone.
- One handler and one fixed-capacity queue; the queue drops the newest event on
  overflow and counts it. Character translation uses a fixed US layout for
  printable punctuation; Ctrl/Alt normal-key shortcuts other than Ctrl+Alt+T
  are ignored.
- The test assumes the QEMU monitor injects keys after the ready marker. On a
  manual or physical boot without injection the first-byte wait skips after
  2 seconds and boot continues cleanly; the harness still requires the passed
  marker on the next QEMU validation run.
- Input ownership is a single-owner capability for the Terminal lifecycle and
  is released on exit, fault and cleanup. There is no per-process queue or
  capability transfer API yet; a future compositor can extend the owner field
  to a table of focused input clients.
- Single processor only; no interrupt affinity or shared IRQ lines.

## 7. Code

- `crates/input/src/lib.rs`: decoder, modifiers, `KeyEvent`, `KeyQueue`.
- `kernel/src/drivers/keyboard.rs`: driver, handler, bounded self-test and
  persistent keyboard service with Ctrl+Alt+T latch.
- `kernel/src/arch/x86_64/syscall.rs`: `SYS_KEY_READ` (12) pointer, length and
  blocking-copy path in ABI `0x0410`; syscalls 13-16 are read-only
  system-information calls with no keyboard access.
- `kernel/src/arch/x86_64/idt.rs`: `nova_irq_keyboard` stub (vector `0x61`).
- `kernel/src/arch/x86_64/interrupts.rs`: `claim_keyboard_vector`,
  `release_keyboard_vector`, saved I/O APIC state.
- `kernel/src/main.rs`: keyboard self-test call near the end of boot, before
  the liveness marker.
- `core/test_boot.py`, `core/boot_markers.json`: monitor injection and checks.

[Back to top](#ps2-keyboard-input-and-kernel-driver)
