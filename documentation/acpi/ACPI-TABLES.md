# ACPI table foundation: FADT, MCFG and the DSDT boundary (D3.1)

**Status:** Complete and QEMU-verified on 2026-12-12.

D3.1 extends the K4.1 ACPI parser beyond the RSDP, root table and MADT. It adds a
common validated table interface, the Fixed ACPI Description Table (FADT), the
Memory Mapped Configuration Table (MCFG) and DSDT validation with an explicit
AML boundary.

It does not map ECAM (D3.2 does), read PCI configuration space through ECAM,
evaluate AML, or program any power-management register.

## Implemented scope

`crates/acpi` gains four modules:

- `table::Table` is the common table view. It validates the signature, the
  header length, the declared length against the supplied buffer and the
  checksum. Field reads (`u8`, `u16`, `u32`, `u64`) use checked offsets, so a
  short table returns an error instead of reading past its end.
- `fadt::Fadt` decodes the DSDT address, the SCI interrupt and the general
  flags. The 64-bit `X_DSDT` field is read only when the table revision is 2 or
  later and the table is long enough to hold it; a revision 1 table never uses
  the extended layout. A table that claims an extended revision but ends before
  the extended block is rejected. Other FADT fields, including the PM register
  blocks, are not interpreted.
- `mcfg::Mcfg` decodes every ECAM allocation entry. It rejects a zero or
  unaligned base, a reversed bus range, a non-zero reserved field, a partial
  entry, wrapping ranges, overlapping regions and an empty table. It keeps up to
  16 regions and computes the physical offset of one aligned configuration
  register with checked arithmetic.
- `dsdt::Dsdt` validates the DSDT header and length. `Dsdt::parse` also checks
  the checksum of a complete copy; `Dsdt::parse_header` exists for the kernel
  path, which streams the checksum after validating every page.

`AcpiError` gains specific variants: `MissingField`, `RangeOverflow`,
`BadAddress`, `BadAlignment`, `NoDsdt`, `NoEcamRegion`, `TooManyEcamRegions`,
`OverlappingRanges` and `BadReservedBits`.

## Kernel path

Discovery still runs before the frame allocator and before the CR3 switch, so
Limine owns the page tables and the HHDM. For the FADT and MCFG the kernel:

1. Reads the 36-byte header through the validated HHDM reader.
2. Copies the declared length into static storage after the page and HHDM
   checks. The FADT copy is limited to 4 KiB and the MCFG copy to 64 KiB.
3. Parses the copy with `nova-acpi`.

The DSDT is not copied. The kernel reads its header, requires a length of at
most 1 MiB, validates every page of that length against the memory map and the
live page tables, and sums the bytes through the HHDM alias. A non-zero sum is
rejected.

Each ECAM base and its exclusive end are checked against the physical address
width. The first and last page of each region must be described by the memory
map as reserved memory; usable RAM, bad memory or an address outside the map is
rejected.

A failure is reported on COM1 and does not stop boot. Only the MADT is required
by the APIC path. Duplicate copies of a table that NOVA looks for are rejected.

## QEMU evidence

QEMU q35, 512 MiB, OVMF, normal build. Serial log excerpt:

```text
[ACPI] RSDP validated: revision 2.
[ACPI] Root table: XSDT.
[ACPI] Tables listed: 6.
[ACPI] FADT found: 244 bytes, revision 3.
[ACPI] FADT DSDT address: 0x1f77a000.
[ACPI] FADT SCI interrupt: 9.
[ACPI] FADT hardware-reduced mode: no.
[ACPI] DSDT found: 8428 bytes, 8392 AML bytes.
[ACPI] AML evaluation is not implemented; the namespace is not parsed.
[ACPI] MCFG found: 60 bytes, 1 ECAM region.
[ACPI] ECAM 0: segment 0 buses 0..255 base 0xe0000000.
```

The production normal entry and the isolated exception and page-fault
diagnostic images pass these ACPI checks. The boot harness requires the FADT,
MCFG, DSDT and AML-boundary markers; the production ISO contains only the
normal kernel.

## Tests

`nova-acpi` has 47 host tests; 25 of them were added in D3.1:

- Table view: field reads, overflow, missing field, wrong signature, length
  beyond the buffer.
- FADT: revision 1 and extended layouts, `X_DSDT` preference and fallback, no
  DSDT, too short, truncated extended table.
- MCFG: single and multi-segment parsing, offset arithmetic, zero base,
  unaligned base, reversed bus range, empty table, partial entry, reserved
  field, overlapping windows, wrapping window, device/function/register
  validation.
- DSDT: full parse, bad checksum, truncated copy, header-only parse, wrong
  signature.
- The new error descriptions.

## AML boundary

NOVA validates the DSDT but does not interpret it. A validated DSDT only proves
that a complete, checksummed table exists. No namespace object is evaluated and
no firmware value is trusted.

The staged plan is:

1. A bounded AML byte-stream reader with integer, string, package and buffer
   parsing.
2. A namespace builder for the predefined scopes, with explicit limits.
3. Control-method execution with an opcode allow-list and a step budget.
4. `_STA`, `_CRS` and `_PRT` evaluation only after the first three stages are
   tested.

Until then, device discovery uses PCI enumeration and the validated MADT, FADT
and MCFG data, not the namespace.

## Limits

- This document stops at MCFG validation. D3.2 maps ECAM and reads
  configuration space; see [hardware/PCI-ECAM](../hardware/PCI-ECAM.md).
- Only the DSDT address, SCI interrupt and general flags are decoded from the
  FADT.
- The MCFG parser keeps at most 16 regions; the DSDT path accepts at most
  1 MiB.
- No SSDT is parsed and no AML opcode is executed.
- QEMU only; no physical hardware was tested.

## Next

D3.2 is complete: ECAM configuration access uses a remapped 1 MiB uncacheable
window, checked segment/bus/device/function/register offsets, the preserved
legacy fallback, and QEMU reads of real devices. D3.3 validated BARs and claimed
resources. D3.4 through D3.6 completed the bounded QEMU driver, DMA and
read-only ATA demonstrations; see
[hardware/DEVICE-DRIVERS](../hardware/DEVICE-DRIVERS.md). The next ACPI step is
namespace evaluation; the next PCI step is a general driver model, not another
single-device demonstration.

[Back to top](#acpi-table-foundation-fadt-mcfg-and-the-dsdt-boundary-d31)
