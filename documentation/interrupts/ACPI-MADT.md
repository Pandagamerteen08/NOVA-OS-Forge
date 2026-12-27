# ACPI MADT discovery and interrupt groundwork (K4.1)

**Status:** Complete and QEMU-verified on 2026-12-12.

K4.1 validates the ACPI Root System Description Pointer (RSDP), walks the
RSDT or XSDT, finds the Multiple APIC Description Table (MADT), and reports
the interrupt-controller topology. It does not program a controller and does
not enable interrupts.

## Boot path

1. Limine returns the RSDP address.
2. The kernel checks that the address is in the HHDM and derives the physical
   address.
3. Every ACPI page is checked against the memory map. It must be ACPI
   reclaimable, ACPI NVS or reserved-mapped memory.
4. The live page tables must map the page directly in the HHDM.
5. The kernel copies the table bytes into static storage and parses the copy.

NOVA requests Limine base revision 6. At that revision the RSDP address is an
HHDM virtual address. XSDT and RSDT entries are physical addresses, so the
kernel adds the HHDM offset after the memory-map check.

The discovery runs before the frame allocator and before the CR3 switch.
Limine's page tables and the HHDM are still active. A failure is reported and
boot continues with interrupts disabled.

## Validation rules

- RSDP signature is `RSD PTR` followed by one trailing space byte.
- The ACPI 1.0 checksum covers the first 20 bytes.
- Revision 2 or later also requires the extended checksum and the XSDT field.
- The root table must be `RSDT` or `XSDT`, with a matching entry width.
- Every table header length is at least 36 bytes and fits its buffer.
- The MADT signature is `APIC` and its checksum covers the complete table.
- Each MADT entry has a length of at least 2 bytes and stays inside the table.
- Known entries must be long enough for their fields.
- Unknown entry types are skipped.

Fixed capacities:

| Item | Limit |
| --- | ---: |
| Root table copy | 64 KiB |
| MADT copy | 64 KiB |
| Local APIC entries | 64 |
| I/O APIC entries | 32 |
| Interrupt source overrides | 32 |

## Parsed topology

| Field | Meaning |
| --- | --- |
| Local APIC base | Physical address of the local APIC registers |
| Local APIC entries | Processor ID, APIC ID, enabled and online-capable flags |
| I/O APIC entries | Controller ID, register address and GSI base |
| Interrupt source overrides | ISA bus source, GSI and flags |
| Legacy 8259 flag | Reports whether a dual 8259 setup is present |

x2APIC entries are read as 32-bit APIC IDs. A local APIC address override
entry replaces the base address in the header.

## QEMU evidence

```text
[ACPI] Discovery started.
[ACPI] RSDP validated: revision 2.
[ACPI] Root table: XSDT.
[ACPI] Tables listed: 6.
[ACPI] MADT found: 120 bytes.
[ACPI] Local APIC base: 0xfee00000.
[ACPI] Local APIC entries: 1.
[ACPI] Enabled local APICs: 1.
[ACPI] I/O APIC entries: 1.
[ACPI] Interrupt source overrides: 5.
[ACPI] Legacy 8259 pair: yes.
[ACPI] I/O APIC 0: id=0 address=0xfec00000 gsi_base=0.
[ACPI] Tables parsed: 6.
[ACPI] Interrupt topology validated.
[ACPI] Interrupt controllers are not initialized.
```

The boot harness requires the RSDP, root table, MADT, local APIC base and
topology markers.

## Limits

- K4.1 read or wrote no local APIC or I/O APIC register. K4.3 reads the
  identification registers; see [PAT-APIC-MMIO](PAT-APIC-MMIO.md).
- No interrupt is routed or enabled. `IF` remains clear.
- Only the RSDP, root table and MADT are parsed. The DSDT, FADT, MCFG and the
  ACPI namespace are later work.
- NMI, SAPIC and ARM GICC entries are skipped.
- More than one MADT is rejected.
- Physical hardware was not tested.

## Code

- `crates/acpi/src/rsdp.rs`: RSDP validation.
- `crates/acpi/src/sdt.rs`: table header and RSDT/XSDT parsing.
- `crates/acpi/src/madt.rs`: MADT parsing and topology.
- `crates/acpi/src/tests.rs`: host tests for the ACPI tables, including MADT
  valid, truncated and corrupt cases (the crate now has 47 host tests).
- `kernel/src/arch/x86_64/acpi.rs`: HHDM reads, memory-map checks, page-table
  checks and boot report.
- `crates/boot-protocol/src/lib.rs`: Limine RSDP request.

[Back to top](#acpi-madt-discovery-and-interrupt-groundwork-k41)
