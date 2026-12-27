# PS/2 Keyboard Input and Kernel Driver

**Status:** The hardware-independent input core, the kernel PS/2 keyboard driver
and the persistent keyboard service are implemented, host-tested and locally
QEMU-verified (2026-12-16, extended 2026-12-18). The driver runs a bounded boot
self-test with real IRQ delivery and QEMU monitor key injection, then keeps
i8042/IRQ1 active for ordered event delivery to the neutral session (through
`SYS_INPUT_POLL`) and to the native ring-3 Terminal (through `SYS_KEY_READ`).
Normal boot uses a neutral session, not automatic Terminal; Ctrl+Alt+T requests
explicit Terminal launch, and Ctrl+Alt+Q closes Terminal and returns to the
session. PS/2 mouse support is documented in [PS2-MOUSE](PS2-MOUSE.md). There
is no USB HID or desktop input router. See
[TERMINAL-IMPLEMENTATION](../terminal/TERMINAL-IMPLEMENTATION.md).

[![NOVA OS validation status](../../assets/badges/generated/validation-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)

![Conceptual keyboard ownership and event flow diagram](../../media/diagrams/kernel/keyboard-ownership.svg)

*Conceptual diagram of the implemented i8042 IRQ1 to `SYS_KEY_READ` path, its single-owner check and the blocking wait/resume model (task `Blocked` in a `KeyboardInput` wait, other tasks or idle running, wake by the exact owner and resume-time validation). It is a conceptual illustration, not a runtime screenshot.*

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
   interrupt, forwards auxiliary-port bytes to the PS/2 mouse handler, counts
   keyboard scancode bytes, decodes each byte and pushes complete events into a
   `KeyQueue<64>`. It does not write the local APIC; the shared dispatch path
   sends EOI after the handler returns.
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
`SHORTCUT_FOCUS_TERMINAL` (`0x0100`) event per chord press. The neutral session polls keyboard events with `SYS_INPUT_POLL` (28), so a
Ctrl+Alt+T event exits the session with status `42` to request Terminal. The
Terminal reads events with `SYS_KEY_READ` and handles `SHORTCUT_CLOSE_TERMINAL`
(`0x0101`, Ctrl+Alt+Q) by exiting cleanly. If the queue is empty, the caller saves its
22-word frame and FPU state, records a fixed `KeyboardInput` wait descriptor,
becomes scheduler-`Blocked` and gives up the processor; the scheduler runs
another ready task or the dedicated idle stack. The persistent service records
an explicit input owner PID (`set_input_owner`/`release_input_owner`), granted
only by the controlled kernel Terminal launch path; `SYS_KEY_READ`, the
blocking wait and resume-context delivery require that owner, so another
process receives `ERROR_PERMISSION` and cannot dequeue or impersonate Terminal
input. The queue is cleared on grant and release so stale events cannot cross
a focus or session boundary. The QEMU harness types
commands, edits them and injects `ctrl-alt-t` after the Terminal prompt marker,
and a ring-3 probe verifies unauthorized keyboard reads are denied. The
exception-test, page-fault-test and block-test kernels keep the original bounded
self-test only.

The pre-final 2026-12-15/16 QEMU/OVMF serial excerpt was removed from the
working tree under the visual-only media policy; its history remains in Git.
It is historical evidence, not current-candidate or physical-hardware evidence.
It showed the IRQ self-test and eight injected keyboard events (A, B, Shift+X),
IRQ/scancode/event counts, zero unsupported bytes and zero queue overflows; the
persistent ownership and blocking `SYS_KEY_READ` service was added after that
run. Current visual evidence is indexed in
[EVIDENCE-INDEX](../reports/EVIDENCE-INDEX.md).

### 4.1 Input-wait architecture (implemented 2026-12-16)

When the owner calls `SYS_KEY_READ` and the queue is empty,
`user_sched::input_wait` saves the task's 22-word frame and `FxSaveArea`,
stores a `WaitDescriptor::KeyboardInput { address }`, marks the task `Blocked`
and abandons the shared TSS ring-0 stack. The scheduler runs another ready user
task or enters the dedicated 16 KiB idle stack (`sti; hlt; cli` loop) while
waiting tasks remain. Other ready tasks therefore run during a Terminal
keyboard wait.

The keyboard IRQ is wake-only: it decodes and queues the event, then
`notify_keyboard_event(owner)` changes only the exact live `Blocked` slot whose
PID equals the owner and whose wait is `KeyboardInput` to `Ready`. It does not
read or write user memory, switch CR3, touch FPU state or resume the task. On
the next schedule, `resume_slot` runs `complete_wait_on_resume` in scheduler
context before returning to ring 3. It revalidates call ownership, process
state, address-space root and writable destination range, peeks the queued
event, copies it to the saved user address and pops it only after a successful
copy. A copy fault clears the wait, returns `ERROR_FAULT` and keeps the event
queued; revoked ownership returns `ERROR_PERMISSION`; an empty queue re-blocks
a still-valid owner; invalid process or space state quarantines the slot and
cleans its process owners. Cleanup of an exiting parent cancels descendant
waits and clears slots before destroying process records, and a stale wake
cannot target a cleaned slot.

The normal boot runs bounded self-tests for this path: immediate key read,
blocked reader woken by injected keyboard input while a survivor runs, copy
fault preserving the event, ownership revocation, saved-frame corruption of a
blocked task, timed sleep expiry, parent wait entering idle, cleanup while
sleeping with a simulated stale wake, and saved MXCSR rejection. A test-only
250-tick fallback keeps manual boots without injected input from hanging and
emits `[SCHED] Blocking input timeout fallback.`; the QEMU harness rejects that
marker. The exception-test, page-fault-test and block-test kernels keep the
original bounded self-test only.

## 5. Tests

- `cargo test -p nova-input`: 47 passed at the 2026-12-18 local run (keyboard
  decoder/queue tests plus mouse decoder/queue tests covering movement,
  buttons, wheel and invalid packets). Run the current command for exact counts.
- QEMU normal boot verifies controller initialization, I/O APIC IRQ1 delivery,
  the IDT handler path, queue handoff, cleanup and serial markers.
- The normal boot marker manifest requires the keyboard ready and passed
  markers when the harness runs; a manual boot without injected keys skips the
  self-test after 2 seconds without reporting failure.

## 6. Limits

- Emulated PS/2 keyboard through the i8042 controller only; this document's
  path has no serial console input or virtual keyboard and no physical hardware
  validation. USB HID keyboard input exists separately through xHCI and is
  QEMU-verified by the `usb` scenario.
- Scan-code set 1 only. There is no keyboard-layout translation, character
  encoding, typematic repeat generation, LED control or key remapping.
- A PS/2 mouse driver exists (see [PS2-MOUSE](PS2-MOUSE.md)); xHCI USB HID
  input, the device-manager catalog/service and focused window input through
  the ring-3 display service also exist. The legacy single-owner path has one
  global keyboard queue and one global pointer queue with a single
  kernel-granted owner PID for the neutral session or Terminal. A spawned
  child cannot read that queue because `SYS_KEY_READ`, `SYS_INPUT_POLL` and
  `input_wait` check ownership and return permission errors. No per-process
  legacy PS/2 queues, keyboard layout translation or hotplug exist.
- One handler, one fixed-capacity keyboard queue and one fixed-capacity
  pointer queue; each queue drops the newest event on overflow and counts it.
  Character translation uses a fixed US layout for printable punctuation;
  Ctrl/Alt normal-key shortcuts other than Ctrl+Alt+T and Ctrl+Alt+Q are
  ignored.
- The test assumes the QEMU monitor injects keys after the ready marker. On a
  manual or physical boot without injection the first-byte wait skips after
  2 seconds and boot continues cleanly; the harness still requires the passed
  marker on the next QEMU validation run.
- Legacy input ownership is a single-owner capability for the neutral-session
  and Terminal lifecycle and is released on exit, fault and cleanup. Window
  focus routing uses the separate display-service input path; there is no
  per-process legacy PS/2 queue or input capability transfer API.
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
- `crates/sched/src/wait.rs`: fixed wait descriptors, keyboard wake matching
  and completion decisions with host tests for stale wakes, copy failure,
  revocation and re-blocking.
- `core/test_boot.py`, `core/boot_markers.json`: monitor injection, blocking
  and wake markers and checks, including rejection of the timeout fallback
  marker in QEMU runs.

[Back to top](#ps2-keyboard-input-and-kernel-driver)
