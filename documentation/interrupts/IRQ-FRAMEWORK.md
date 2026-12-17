# General IRQ registration and dispatch (K4.5)

**Status:** K4.5 milestone complete and QEMU-verified on 2026-12-12.
**Current state (2026-12-15):** The same registry now also carries temporary
`edu`-driver vector `0x60` and PS/2 keyboard vector `0x61` claims. Vector
`0x60` is released after the bounded `edu` test. The keyboard route is
programmed through I/O APIC GSI1 (or the MADT override), unmasked only after
its gate and handler are registered, and retained on the normal entry as the
persistent single-owner keyboard service; the exception, page-fault and block
entries use the bounded keyboard self-test route and release it. See
[PS2-KEYBOARD.md](../input/PS2-KEYBOARD.md). The timer handler acknowledges
before a preemption switch so the timer cannot stay in service on another task.
Invalid live timer frames and corrupt saved-slot user frames are contained as
user faults instead of returning through `iretq`; see
[CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md).

K4.5 turns the hard-coded K4.4 interrupt handlers into a general device-vector
registry. The kernel registers a handler for a vector, the shared entry frame
delivers the vector to the registry, and the kernel acknowledges the local APIC
after the handler returns.

## Scope

- Add `nova-irq`, a host-tested registry with one handler slot per IDT vector.
- Reserve exception vectors `0x00` to `0x1f` and the spurious vector `0xff`.
- Reject a duplicate registration without changing the existing handler.
- Reject removal of a vector that has no handler.
- Count every dispatch that runs a handler.
- Dispatch the K4.4 timer and PIT routes through the registry instead of a
  hard-coded match.
- Count and report an unhandled device vector, then acknowledge it.
- Keep the local APIC end-of-interrupt in the kernel, not in the handlers.

## Registry rules

| Vector range | Rule |
| --- | --- |
| `0x00` to `0x1f` | Rejected: CPU exceptions have their own gates |
| `0x20` to `0xfe` | One handler may be registered |
| `0xff` | Rejected: spurious vector, no handler and no EOI |

`register` fails with `AlreadyRegistered` when the slot is occupied. The first
handler keeps the vector. `unregister` fails with `NotRegistered` when the slot
is empty. A slot can be reused after removal.

The registry uses one `AtomicU64` slot per vector. Registration and lookup are
atomic. The kernel is single-core at this milestone, so dispatch takes no lock.

## Dispatch and acknowledgement

The interrupt gate clears `IF`, saves all general-purpose registers and calls
the Rust bridge. The bridge passes the vector to the registry:

| Registry result | Kernel action |
| --- | --- |
| `Handled` | Run the handler, then send a local APIC EOI |
| `Unregistered` | Count it, report the first vector once, then send EOI |
| `Spurious` | Count it; no EOI |

Handlers only do their own work. They do not write the local APIC. This keeps
the EOI policy in one place and makes a handler easy to host-test.

## Registered routes

| Vector | Handler | Source |
| --- | --- | --- |
| `0x50` | Timer counter and scheduler preemption | Local APIC timer |
| `0x51` | I/O APIC counter | 8254 PIT through I/O APIC |
| `0x60` | QEMU `edu` driver test | MSI; claimed and released by the driver test |
| `0x61` | PS/2 keyboard | I/O APIC GSI1; retained on the normal entry as the persistent keyboard service, bounded self-test route only on exception, page-fault and block entries |

The spurious vector `0xff` has a gate but no registry entry. It is counted
separately. `0x60` and `0x61` have dedicated assembly stubs and IDT gates;
`0x60` and its MSI resource are owned only for the bounded `edu` test, while
`0x61` is retained on the normal entry as the persistent keyboard service. A
handler is never installed before its gate, and an I/O APIC route is masked
until both are live.

## Boot checks

Initialization proves the registry rules before interrupts are enabled:

- Both device vectors register.
- A second registration of `0x50` returns `AlreadyRegistered`.
- Vector `0x00` returns `ExceptionVector`.
- Vector `0xff` returns `SpuriousVector`.
- The registry holds exactly two handlers.

The bounded K4.4 test then proves delivery. After the wait, the test compares
the registry dispatch counters with the handler counters. The test fails when
they differ.

## Evidence

```text
[IRQ] Registered interrupt vectors: 2
[IRQ] Registration checks passed.
[IRQ] Controller initialization complete.
[IRQ] Interrupts remain disabled until the controlled test.
[IRQ] Controlled interrupt test started.
[IRQ] Local APIC timer ticks: 3
[IRQ] I/O APIC interrupts: 10
[IRQ] Spurious interrupts: 0
[IRQ] Unhandled interrupts: 0
[IRQ] Registry dispatch counts: timer 3, I/O APIC 10
[IRQ] Dispatch checks passed.
[IRQ] Controlled interrupt test passed.
[IRQ] Test sources masked; interrupts disabled.
```

The normal QEMU boot harness requires the registration, registration-check,
unhandled-count and dispatch-check markers.

## Tests

- The K4.5 snapshot recorded 13 `nova-irq` host tests: vector policy, duplicate
  and missing-handler errors, removal and reuse, dispatch, counters and error
  text.
- K4.5 snapshot workspace tests: 430 passed, 0 failed.
- The QEMU boot test passed with 3 timer ticks, 10 PIT interrupts, 0 spurious
  and 0 unhandled interrupts.

## Limits

- One handler per vector. There are no shared interrupt lines.
- No IRQ affinity, priority, masking or level/edge metadata in the registry;
  route masking is handled directly by the I/O APIC programming code.
- The `0x60` edu MSI route exists only for its bounded test and is released
  afterwards. The `0x61` PS/2 keyboard IRQ1 route is retained on the normal
  entry as the persistent keyboard service, while exception, page-fault and
  block entries release the bounded test route. There is no general driver
  interrupt framework, hotplug/unload path or other persistent device service.
- The timer route drives scheduler calibration and preemption tests; there is
  no idle task loop yet.
- Only the bootstrap processor is tested. No SMP startup exists.
- Physical hardware was not tested.

## Code

- `crates/irq/src/lib.rs`: registry, vector policy, dispatch and host tests.
- `kernel/src/arch/x86_64/interrupts.rs`: registration, dispatch and the
  registration and dispatch checks.
- `kernel/src/arch/x86_64/idt.rs`: interrupt entry frame, driver/keyboard
  stubs and gate installation.
- `core/test_boot.py` (and the PowerShell wrapper that calls it): required markers.

K4.4 record: [APIC-TIMER-IRQ](APIC-TIMER-IRQ.md).

[Back to top](#general-irq-registration-and-dispatch-k45)
