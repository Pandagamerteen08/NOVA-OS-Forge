# Local APIC timer and controlled I/O APIC routing (K4.4)

**Status:** K4.4 milestone complete and QEMU-verified on 2026-12-12.
**Current state (2026-12-16):** The calibrated 100 Hz timer now drives
scheduler preemption and a bounded two-process ring-3 preemption test. Every
process address space copies the APIC MMIO root entry (PML4 index 320 for
`nova_apic::MMIO_VIRTUAL_BASE = 0xffff_a000_0000_0000`) so timer EOI works
while ring 3 is active. APIC MMIO windows are validated against the Limine
memory map with optional coverage: an uncovered MMIO hole is allowed, while
explicit RAM or firmware-owned overlap and malformed maps are rejected. Invalid
live timer frames and corrupt saved-slot user frames are contained as user
faults. A second I/O APIC route for ISA IRQ1 delivers the PS/2 keyboard vector
`0x61` during its boot test; see
[PS2-KEYBOARD.md](../input/PS2-KEYBOARD.md) and
[CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md).

K4.4 adds two interrupt sources, one delivery path for each, and a bounded test
that proves real interrupt delivery through the IDT.

## Scope

- Install three device interrupt gates: timer, I/O APIC PIT and spurious.
- Add a normal interrupt entry frame that saves every general-purpose register
  and returns with `iretq`.
- Mask the legacy 8259 PIC pair.
- Mask every local APIC LVT source before enabling the APIC.
- Mask every I/O APIC redirection entry before enabling a route.
- Start the local APIC timer in periodic mode.
- Route ISA IRQ0 from the 8254 PIT through one I/O APIC entry.
- Enable interrupts only for a bounded delivery test.
- Count both sources, acknowledge them with a local APIC EOI, then mask them.

The legacy PIC, all APIC sources and all I/O APIC entries are masked again
before the kernel continues. `IF` is clear after the test.

## Vectors and gates

| Vector | Use | EOI |
| --- | --- | --- |
| `0x50` | Local APIC timer | Local APIC |
| `0x51` | I/O APIC PIT route | Local APIC |
| `0xff` | Spurious local APIC interrupt | None |

The gates use the kernel code selector and no IST stack. An interrupt gate
clears `IF` on entry, so these handlers cannot nest. The assembly stub adds a
zero error code, saves all 15 general-purpose registers, aligns the stack,
calls the Rust dispatcher, restores the registers and executes `iretq`.

The vectors avoid `0x40` to `0x42`, which the controlled exception-test build
uses for its IST probes.

## Local APIC timer

| Setting | Value |
| --- | --- |
| LVT vector | `0x50` |
| Mode | Periodic |
| Divide configuration | Divide by 16 |
| Initial count | 1,000,000 |
| Priority | Task priority 0 |
| Spurious vector | `0xff`, APIC software-enabled |

The test requires three timer ticks. The timer is masked and its count is set
to zero after the test.

## I/O APIC route

The kernel reads the I/O APIC version register to find the redirection table
size. It masks every entry, then routes the global system interrupt for ISA
IRQ0 to vector `0x51`.

The MADT interrupt-source override supplies the GSI. QEMU reports:

- I/O APIC base `0xfec00000`, one controller, GSI base 0.
- ISA IRQ0 maps to GSI 2.
- Redirection index 2.
- Destination: the bootstrap processor's local APIC ID 0.
- Fixed delivery, physical destination, edge-triggered, active-high.

The entry is written masked first. It is unmasked only after the high and low
halves are in place.

## PIT source

PIT channel 0 uses mode 2, a 100 Hz rate generator. The divisor is computed
from the 1,193,182 Hz input clock and is host-tested in `nova-time`.

The PIT starts before interrupts are enabled. Its IRQ line is masked in the
legacy PIC, so only the I/O APIC entry can deliver it.

## Safety order

1. Mask both 8259 PIC data ports.
2. Install and read back the three interrupt gates.
3. Mask every local APIC LVT entry.
4. Set task priority to zero and enable the APIC spurious vector.
5. Mask every I/O APIC redirection entry.
6. Program the PIT and the single IRQ0 route.
7. Start the timer.
8. `sti` and wait for three timer ticks and two PIT interrupts.
9. `cli`, mask both sources, stop the PIT and zero the timer count.

The timeout uses the timestamp counter. A missing interrupt returns a clear
failure instead of an unbounded wait.

## Evidence

```text
[IRQ] Legacy PIC masked. Local APIC ID: 0
[IRQ] I/O APIC entries: 24, IRQ0 GSI: 2, redirection index: 2
[IRQ] PIT frequency: 100 Hz
[IRQ] Local APIC timer vector: 0x50, initial count: 1000000
[IRQ] Controller initialization complete.
[IRQ] Interrupts remain disabled until the controlled test.
[IRQ] Controlled interrupt test started.
[IRQ] Local APIC timer ticks: 3
[IRQ] I/O APIC interrupts: 10
[IRQ] Spurious interrupts: 0
[IRQ] Controlled interrupt test passed.
[IRQ] Test sources masked; interrupts disabled.
```

The normal QEMU boot test requires the timer count, I/O APIC count, pass marker
and cleanup marker.

## Tests

- `nova-time` has 5 host tests for PIT divisors and the command byte.
- `nova-apic` has 2 new host tests for redirection and timer LVT encoding. It
  now has 16 tests.
- Workspace tests: 417 passed, 0 failed.

## Limits

- At K4.4: interrupts are disabled after the test and no running tick source
exists. Later milestones add the calibrated 100 Hz tick, scheduler preemption
and bounded concurrent ring-3 preemption; interrupts remain disabled outside
those bounded windows.
- K4.4 hard-coded one PIT route and the local timer for the controlled test.
  K4.5 adds general registration and dispatch in
  [IRQ-FRAMEWORK](IRQ-FRAMEWORK.md).
- The local APIC timer frequency is not calibrated. The count is a test value,
  not a wall-clock interval.
- Only the bootstrap processor is tested. No SMP startup exists.
- No interrupt is routed to user space.
- The I/O APIC encoder currently assumes fixed delivery, physical destination,
  edge-triggered and active-high entries, and programs the low 8 bits of the
  local APIC ID. MADT interrupt-source polarity/trigger override flags are not
  applied; physical hardware with such overrides or an APIC ID above 255 needs
  follow-up work (tracked in the
  [hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)).
- Physical hardware was not tested.

## Code

- `kernel/src/arch/x86_64/interrupts.rs`: controller setup, route, dispatch and
  bounded test.
- `kernel/src/arch/x86_64/idt.rs`: interrupt assembly stubs, gate installation
  and Rust bridge.
- `crates/time/src/lib.rs`: PIT divisor model.
- `crates/apic/src/lib.rs`: redirection and timer LVT encoders.
- `kernel/src/main.rs`: initialization and test call after APIC register reads.

K4.3 record: [PAT-APIC-MMIO](PAT-APIC-MMIO.md).

[Back to top](#local-apic-timer-and-controlled-io-apic-routing-k44)
