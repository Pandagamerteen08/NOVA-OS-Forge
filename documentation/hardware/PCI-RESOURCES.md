# PCI BARs and device resources

This document records D3.3: BAR decoding, controlled BAR sizing and explicit
resource ownership. D3.3 does not map a BAR, bind a driver or initialize a
device. Those later, bounded demonstrations are in
[DEVICE-DRIVERS](DEVICE-DRIVERS.md).

## Scope

D3.3 adds:

- Type-0 BAR decoding for I/O, 32-bit memory and 64-bit memory BAR pairs.
- A controlled all-ones size probe with save, restore and read-back checks.
- A fixed-capacity resource table with overlap rejection.
- Firmware-memory validation before a memory BAR is claimed.
- QEMU q35 discovery of real BARs.

D3.3 itself does not:

- Map a BAR.
- Reassign or relocate a BAR.
- Initialize a device.
- Enable bus mastering for a driver.
- Claim driver support.

D3.4 and D3.5 later map one `edu` BAR and exercise MSI and DMA. Those tests
do not change the D3.3 rule that resource discovery leaves every BAR unmapped.

The display device is skipped because the firmware framebuffer is active. Its
BAR is not touched.

## BAR decoding

Bits 1:0 of a BAR select the space and type:

| Value | Meaning |
| --- | --- |
| `01` | I/O BAR |
| `00` | 32-bit memory BAR |
| `10` | 64-bit memory BAR, low half |
| `11` | Reserved |

A 64-bit memory BAR uses the next BAR register as its upper 32 address bits.
The upper register is never reported as a separate BAR. A 64-bit BAR in BAR 5
has no upper half and is rejected.

A memory BAR uses bits 3:4 as prefetchable and address information; bit 3 is
reported as prefetchable. A zero BAR register is treated as unimplemented.

## Controlled sizing

The size of a BAR is read with the standard all-ones probe, but only after a
save and a safe-state check:

1. Reject headers that are not type 0.
2. Save the command register and all six BAR registers.
3. Clear I/O decode, memory decode and bus-master enable.
4. Verify that bits 2:0 of the command register are clear.
5. Write all ones to one BAR, or to both halves of a 64-bit pair.
6. Read the mask and immediately restore the original value or pair.
7. Verify each restored BAR by reading it back.
8. Restore the command register.
9. Read every BAR and the command register back again.

Any restoration mismatch is reported. A 64-bit pair is restored as a pair. The
kernel halts if a device cannot be restored, because a device with an unknown
BAR value must not remain active.

A read-back mask that is not a power-of-two size leaves the size unknown. An
established size must be at least 4 bytes, at most 1 TiB and aligned to the
BAR base. The probe never assigns a new base.

The procedure is used only through the legacy PCI Configuration Mechanism #1.
ECAM remains read-only.

## Resource ownership

One resource records:

- PCI segment, bus, device and function.
- BAR index.
- I/O or memory space.
- Base address.
- Size, when known.
- Prefetchable flag.
- Validation state.
- Mapping state.

Resources start unmapped. No D3.3 path sets the mapping state to mapped.

A fixed resource table rejects:

- Two overlapping ranges in memory space.
- Two overlapping ranges in I/O space.
- A range that is not aligned to its size.
- A range that overflows the address space.
- A range beyond the 32-bit I/O space.
- A resource when the table is full.

I/O and memory are separate address spaces, so equal numeric addresses in the
two spaces do not conflict. A BAR with an unknown or invalid size is rejected
before the table is changed. It is never claimed, allocated or mapped. The
rejection reports the device, BAR index and reason. Mapping code uses
`mappable_size`, which also rejects an unknown or invalid resource.

## Memory-map validation

Before a memory BAR is claimed, every page of the range is checked:

- Reserved and reserved-mapped firmware memory is accepted.
- A page that no memory-map entry covers is accepted as a PCI MMIO hole. It is
  not RAM.
- Usable RAM, ACPI reclaimable memory, ACPI NVS, bad memory, bootloader memory,
  the kernel image and the framebuffer are rejected.
- The base must be 4 KiB aligned.
- Ranges larger than 64 MiB are not validated in D3.3 and are rejected.

The display BAR is skipped. SATA and SMBus BARs are probed. No BAR is mapped.

## QEMU q35 evidence

```text
[RES] BAR probe started.
[RES] Skip 0:0:1.0 display; framebuffer is active.
[RES] 0:0:31.2 BAR4 io base=0x6040 size=32 prefetch=no.
[RES] 0:0:31.2 BAR5 mem32 base=0x81010000 size=4096 prefetch=no.
[RES] 0:0:31.3 BAR4 io base=0x6000 size=64 prefetch=no.
[RES] Devices probed: 2.
[RES] Resources claimed: 3, rejected: 0.
[RES] Devices remain uninitialized; no BAR is mapped.
```

The AHCI memory BAR is at `0x81010000`, inside the PCI MMIO hole and outside
every memory-map entry. It is claimed only after the RAM and firmware checks.
SATA and SMBus command registers and BARs were restored and read back.

## Tests

`nova-drivers` has host tests for:

- 32-bit, 64-bit and I/O BAR decoding.
- Prefetchable memory.
- Reserved type encodings.
- Missing 64-bit upper halves.
- BAR pair handling.
- Command and BAR restoration.
- Failed restoration.
- Invalid masks and unknown sizes.
- Size alignment.
- Zero and non-power-of-two sizes.
- Unknown-size rejection without a table change.
- Unknown-size mapping rejection.
- Conflicting, overlapping and overflowing resources.
- Full tables.
- Separate I/O and memory spaces.

## Limits

- QEMU only; no physical hardware was tested.
- Legacy configuration access only for writes; ECAM stays read-only.
- Non-type-0 headers and PCI bridges are not decoded.
- BAR sizing is skipped for the active display device.
- D3.3 maps, initializes and assigns no BAR.
- D3.3 adds no driver, interrupt or DMA ownership. The bounded later tests are
  documented in [DEVICE-DRIVERS](DEVICE-DRIVERS.md).
- Unknown and invalid sizes are rejected, not guessed. They are never claimed
  or mapped.

[Back to top](#pci-bars-and-device-resources)
