# Local APIC and I/O APIC groundwork (K4.2)

**Status:** Complete and QEMU-verified on 2026-12-12. This is the K4.2 milestone
record. [PAT-APIC-MMIO](PAT-APIC-MMIO.md) adds register access in K4.3, and
[APIC-TIMER-IRQ](APIC-TIMER-IRQ.md) adds the timer and one route in K4.4.
**Current state (2026-12-16):** Later milestones map these windows as
uncacheable pages, read APIC registers, route timer and device interrupts, and
validate APIC MMIO windows against the memory map. The limits below describe the
K4.2 milestone only.

K4.2 adds the host-tested APIC model and checks the controller windows that the
MADT reports. It reads no controller register and changes no interrupt state.

## Scope

- Decode `IA32_APIC_BASE`.
- Decode local APIC and I/O APIC version-register formats.
- Define the local APIC and I/O APIC register offsets.
- Validate the local APIC and I/O APIC one-page MMIO windows.
- Compare the MADT local APIC address with the base MSR.
- Report APIC support from CPUID.
- Keep interrupts disabled.

## Why register access is deferred

The local APIC and I/O APIC are memory-mapped devices. Their pages need the
uncacheable (UC) memory type. NOVA does not yet program PAT or map device
pages with a UC attribute. A normal write-back mapping would be wrong.

K4.2 therefore validates the topology and the base addresses. A later
milestone must add PAT/UC mapping before it reads or writes an APIC register.

## APIC base MSR

`IA32_APIC_BASE` is MSR `0x1b`.

| Bits | Meaning |
| --- | --- |
| 12 to 35 | Physical base address |
| 8 | Bootstrap processor |
| 10 | x2APIC mode enabled |
| 11 | Local APIC enabled |

The decoder rejects a zero base and reserved bits above 35.

## MMIO windows

One local APIC window and one window per I/O APIC are required.

- The base must be page aligned and nonzero.
- The full 4 KiB window must fit the CPU physical address width.
- The local APIC base must equal the MADT address.
- Every I/O APIC address must pass the same check.

The kernel compares the MSR base with the MADT base. A mismatch stops the APIC
validation, but boot continues with interrupts disabled.

## QEMU evidence

```text
[APIC] Groundwork started.
[APIC] CPUID APIC support: yes.
[APIC] CPUID x2APIC support: no.
[APIC] IA32_APIC_BASE: 0xfee00900, BSP=yes, enabled=yes, x2APIC=no.
[APIC] Local APIC window validated: 0xfee00000, 4096 bytes.
[APIC] Local APIC entries: 1.
[APIC] I/O APIC window: 0xfec00000, GSI base 0.
[APIC] I/O APIC windows validated: 1.
[APIC] APIC groundwork validated.
[APIC] Register access deferred: PAT/UC mapping is not implemented.
[APIC] Interrupts remain disabled.
```

The boot harness requires the CPUID, window and groundwork markers.

## Limits

- No APIC MMIO page is mapped.
- No APIC register is read or written.
- No interrupt is routed or enabled. `IF` remains clear.
- x2APIC MSR access is not implemented.
- The I/O APIC redirection table is not read.
- The local APIC timer is not started.
- Physical hardware was not tested.

## Code

- `crates/apic/src/lib.rs`: base and version decoders, register offsets,
  window checks and 12 host tests.
- `kernel/src/arch/x86_64/apic.rs`: CPUID and base-MSR validation, MADT
  comparison and boot report.
- `crates/acpi/src/madt.rs`: topology source.

[Back to top](#local-apic-and-io-apic-groundwork-k42)
