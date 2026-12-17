# PCI Express ECAM configuration access

This document records D3.2: read-only PCI Express configuration-space access
through the Enhanced Configuration Access Mechanism (ECAM), using the MCFG
regions validated by D3.1.

## Scope

D3.2 covers four separate steps:

| Step | State |
| --- | --- |
| MCFG discovery and validation | D3.1, complete |
| ECAM bus-window mapping | D3.2, complete and QEMU-verified |
| ECAM configuration-space reads | D3.2, complete and QEMU-verified |
| PCI enumeration through ECAM | D3.2, complete and QEMU-verified |

The legacy PCI Configuration Mechanism #1 path remains available and remains
the fallback when no validated MCFG region exists.

D3.2 does not probe or resize BARs, write configuration space, enable bus
mastering, allocate resources, initialize devices, perform DMA or bind a
driver. The window is read-only.

## Address calculation

An MCFG allocation entry describes one segment and a bus range:

```text
bus_base(segment, bus) = entry.base + (bus - entry.first_bus) * 1 MiB
```

`entry.base` already identifies the segment, so two segments may use different
bases. A bus outside the entry range is rejected, never clamped or redirected.

One function's 4 KiB configuration space starts at:

```text
function_base = bus_base + (device << 15) + (function << 12)
register_address = function_base + (register & 0xFFC)
```

The layout uses 32 devices per bus and 8 functions per device, so one bus window
is 32 *8* 4 KiB = 1 MiB. Every index is checked:

- Device must be below 32.
- Function must be below 8.
- The register offset must be 4-byte aligned and below 4096.
- All additions use checked arithmetic.

Example addresses in QEMU, where segment 0 starts at `0xe0000000`:

| Device | Address |
| --- | --- |
| Bus 0, device 0, function 0, register 0 | `0xe0000000` |
| Bus 1, device 0, function 0, register 0 | `0xe0100000` |
| Bus 0, device 31, function 0, register 0 | `0xe00f8000` |
| Bus 0, device 0, function 1, register 8 | `0xe0001008` |

## Mapping strategy

One 1 MiB bus window is mapped at a fixed virtual address:

| Property | Value |
| --- | --- |
| Virtual base | `0xffffb00000000000` |
| Windows | 1 MiB, 256 4 KiB pages |
| Guard below | `0xffff_afff_ffff_f000` |
| Guard above | `0xffff_b000_0010_0000` |
| Permissions | Kernel read-only, no execute |
| Cache mode | Uncacheable through PAT |
| Page size | 4 KiB |

The complete ECAM aperture is never mapped. The 1 MiB window is the smallest
unit that covers one bus, and only one bus is visible at a time.

Before the first bus is mapped, every one of its 256 pages is checked:

1. The physical address is inside the processor-supported physical width.
2. The page is described as reserved memory by the validated boot memory map.
3. The page range does not overflow.

The window is then mapped once in the active NOVA-owned page tree. Its first
page is translated back to confirm the physical address, 4 KiB size,
uncacheable attribute, read-only permission and no-execute permission.

For each later bus, the existing leaves are remapped in place to the next bus
base and each page is invalidated with `invlpg`. The page-table structure is
reused; the window is not unmapped and rebuilt per bus. After the last bus the
whole window is unmapped, each translation is invalidated, and the window and
both guard pages are checked to be absent.

`PageTableFrameStore` caches validated table virtual bases for the lifetime of
a table and invalidates a cache entry when the table is released; this removes
repeated linear ownership/reservation checks from page-table reads and writes
without weakening them. The ACPI memory-map check for each 1 MiB window is
performed in one bounded pass with the same per-page containment and type
rules.

On the 2026-12-17 Windows/QEMU TCG development host, the full 256-bus probe
was measured at about 19.5 s before these changes and about 4.85-5.27 s after
them. Configuration reads themselves took only about 0.02 s; page-table
validation, remap and verification dominated. The probe still scans 256 buses,
issues 8209 configuration reads, discovers 5 devices and passes the legacy
comparison. Timing method and environment are in
[boot/BOOT-PLAN.md](../boot/BOOT-PLAN.md).

## Read path

A read is one aligned 32-bit volatile load from the mapped window. Volatile
access prevents the compiler from folding or reordering MMIO reads. The
inventory path calls `scan_bus`, the same function used by legacy PCI, so both
paths apply identical identity rules.

The probe reads:

- Vendor and device ID.
- Revision, programming interface, subclass and class code.
- Header type, to detect multifunction devices.
- Functions 1 through 7 only for a multifunction device.

It does not read BARs, ROM BARs, capabilities or MSI structures.

## QEMU q35 evidence

The normal boot reports:

```text
[ECAM] ECAM regions: 1.
[ECAM] Region 0: segment 0 buses 0..255 base 0xe0000000.
[ECAM] Bus window mapped at 0xffffb00000000000, 1 MiB, uncacheable.
[ECAM] Window unmapped.
[ECAM] Buses scanned: 256.
[ECAM] Configuration reads: 8209.
[ECAM] Devices discovered: 5.
```

The five devices match the legacy inventory:

```text
0:0:0.0  8086:29c0  class 0x06/0x00
0:0:1.0  1234:1111  class 0x03/0x00
0:0:31.0 8086:2918  class 0x06/0x01
0:0:31.2 8086:2922  class 0x01/0x06
0:0:31.3 8086:2930  class 0x0c/0x05
```

The comparison result is:

```text
[ECAM] Legacy comparison: 5 matched, 0 mismatched, 0 only in legacy, 0 only in ECAM.
[ECAM] Devices found by both paths: 5 of 5 legacy devices.
[ECAM] Legacy comparison passed.
```

The 8209 reads comprise 32 vendor reads per bus for 256 buses, 7 extra
multifunction probes and 10 class/header reads for the 5 present devices:
`256 * 32 + 7 + 10 = 8209`.

## Tests

Host tests in `nova-acpi` cover ECAM offset calculation, starting-bus offsets,
multiple segments and regions, device and function boundaries, register bounds
and alignment, overflow, and invalid region selection. `nova-memory` tests cover
the in-place 4 KiB remap, including rejection of an unmapped page.

The QEMU boot check proves real configuration reads: the device identities and
class codes cannot come from the MCFG alone. The production normal entry and
the isolated exception and page-fault diagnostic test images must pass.

## Limits

- QEMU only; no physical hardware was tested.
- Read-only; no configuration write, BAR probe, BAR resize or bus-master enable.
- No resource allocation, device initialization, DMA or driver binding.
- One 1 MiB window is mapped at a time; the full aperture is never mapped.
- The MCFG parser keeps at most 16 regions.
- Each mapped page must be fully covered by one reserved memory-map region; a
  partial page is rejected.
- A failed unmap is reported, but the read-only window can remain mapped. This
  needs an active page-table store failure and was not observed in QEMU.
- Only 32-bit aligned configuration reads are used.
- The probe runs on the single boot processor with interrupts disabled.
- ACPI MCFG overrides and expanded (non-standard) ECAM layouts are not handled.
- Legacy PCI access is retained and is the fallback when ECAM is unavailable.

[Back to top](#pci-express-ecam-configuration-access)
