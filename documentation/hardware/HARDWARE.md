# NOVA OS Hardware and Drivers

**Status:** Tracking template and research record. QEMU validation exists for
PCI resources, one `edu` driver, constrained DMA, ATA PIO read/write/flush
behind the storage service, PS/2 keyboard and mouse, xHCI USB HID keyboard and
mouse, Intel HDA playback, VirtIO-net and the firmware framebuffer with the
ring-3 software compositor. No physical-hardware driver is validated and no
GPU acceleration exists. VirtIO block, AHCI SATA, NVMe and USB mass storage
are not implemented (D-144 pre-desktop order).
**Last reviewed:** 2026-12-27

This page merges the former hardware matrix, development laptop record and
hardware and driver research. It is not a compatibility claim.

## 1. Status vocabulary

- **Planned:** design or research only.
- **Detected:** enumeration succeeds.
- **Recognized:** the device identity matches a known driver.
- **Initialized:** driver initialization succeeds.
- **Functional:** basic operations pass.
- **Validated:** the required test suite passes.
- **Unsupported:** known not to work, or no implementation exists.

A directory, a header or a placeholder driver never upgrades a device's state.

## 2. CPU architecture targets

| Architecture | Status | Notes |
| --- | --- | --- |
| x86-64 | Current target | Only development and QEMU target |
| x86 32-bit | Planned | Separate port and memory model |
| AArch64 | Planned | Platform boot and drivers required |
| ARMv7 | Planned | Hardware scope must be narrowed |
| RISC-V 32-bit | Planned | ISA and platform profile required |
| RISC-V 64-bit | Planned | ISA and platform profile required |

## 3. Development machine

**Observed:** 2026-12-10 from Windows 11 with read-only queries. NOVA OS has
not run on this machine.

| Item | Value |
| --- | --- |
| Machine | Lenovo LOQ 15ARP9, model `83JC` |
| CPU | AMD Ryzen 7 7435HS, 8 cores / 16 threads, no integrated GPU |
| Firmware | UEFI, BIOS `PQCN32WW` (2026-09-16) |
| Memory | 16 GB DDR5-4800 |
| GPU | NVIDIA GeForce RTX 4060 Laptop GPU, `10DE:28E0`, subsystem `3E3C:17AA`, revision `A1` |
| GPU location | PCI `0000:01:00.0`, ACPI `\_SB.PCI0.GPP0.PEGP` |
| GPU memory | 8188 MiB GDDR6, PCIe 4.0 x8 |
| HDMI audio | `10DE:22BE` at `01:00.1` |

The device ID is `28E0`, not `28A0`. `28A0` is a different AD107 part.

Displays:

| Path | Mode | Evidence |
| --- | --- | --- |
| Internal eDP panel | 1920x1080 at 144.003 Hz | EDID and DisplayID |
| KTC H27S17 over HDMI | 2560x1440 at 144.002 Hz | EDID CTA extension |

Both monitors are children of the NVIDIA GPU. Only one Display-class adapter
exists, so the RTX 4060 is almost certainly the UEFI GOP framebuffer provider.
That is an inference, not a read of the VBIOS GOP module.

Not available from Windows read-only: exact BAR addresses and sizes, ACPI
method internals, display-mux state, USB-C DisplayPort routing, VBIOS contents
and reset behaviour. Read these from PCI configuration space and ACPI under
NOVA.

Safety rules until NOVA has its own display path and a tested recovery path:

- Do not reset or reflash the GPU.
- Do not disable the NVIDIA device or reassign its BARs.
- Do not take over the display controller or load GPU firmware.
- Do not attempt acceleration on the physical RTX 4060.

## 4. Device categories

| Category | Interfaces | Validation required |
| --- | --- | --- |
| Firmware | UEFI, ACPI | Tables parsed safely |
| Storage | SATA/AHCI, NVMe, USB mass storage | Read, write and error tests |
| Bus | PCI/PCIe, USB | Enumeration and resource handling |
| Graphics | Firmware framebuffer, vendor GPU | Display and rendering tests |
| Network | Ethernet, Wi-Fi | Link, transmit, receive and security tests |
| Audio | HDA, USB audio | Playback and capture tests |
| Input | USB HID, PS/2 where applicable | Keyboard and pointer tests |

Listing a category does not mean every device that uses the standard works.
Record the exact model, revision and firmware. Current state: legacy ATA PIO
(read/write, QEMU), PS/2 and xHCI USB HID input (QEMU), Intel HDA playback
(QEMU), VirtIO-net IPv4 (QEMU), firmware framebuffer plus software compositor
(QEMU). Not implemented: SATA/AHCI, NVMe, USB mass storage, VirtIO block, USB
audio/network, Wi-Fi, Bluetooth, vendor GPU and any physical-hardware driver.

## 5. Driver prerequisites and order

PCI devices below the host bridge are found by PCI enumeration, not by ACPI.
Host bridges are the exception and come from ACPI. PCIe configuration space
usually uses ECAM, whose base comes from the ACPI `MCFG` table.

D3.1 validates the FADT, the MCFG and the DSDT. D3.2 maps one validated ECAM
bus window at a time as read-only uncacheable memory, reads real configuration
space and compares the result with legacy PCI enumeration. D3.3 decodes,
sizes and claims BAR resources without mapping or initializing them. D3.4
matches one QEMU `edu` device, maps its BAR for the bounded test and delivers
one acknowledged MSI. D3.5 performs a constrained 4 KiB DMA round trip without
an IOMMU. D3.6 reads sectors from a disposable ATA disk on i440fx. Steps 1 to 5
below are demonstrated in QEMU for one device each; they are not a general
driver model. See [acpi/ACPI-TABLES](../acpi/ACPI-TABLES.md), [PCI-ECAM](PCI-ECAM.md),
[PCI-RESOURCES](PCI-RESOURCES.md) and [DEVICE-DRIVERS](DEVICE-DRIVERS.md).

A GPU driver cannot start until the kernel can:

1. Find the host bridge and its configuration-space method.
2. Walk bus 0 and each subordinate bus.
3. Read vendor, device, class, revision and subsystem identity.
4. Size, claim and map the BARs safely.
5. Route and acknowledge an interrupt.
6. Set up DMA with an IOMMU or an equivalent isolation policy.
7. Bind a driver through a device manager.

Recommended progression:

| Step | Work | Exit criterion |
| --- | --- | --- |
| 1 | PCI enumeration and identity | All bus 0 functions listed with identity |
| 2 | Resource mapping | BARs sized and mapped with the correct attributes; no overlap; a known register reads sanely. Demonstrated for QEMU `edu` in D3.4. |
| 3 | Interrupts | One interrupt delivered and acknowledged, INTx then MSI. MSI demonstrated for `edu` in D3.4. |
| 4 | DMA and IOMMU | A device reads a known buffer and writes a known pattern. D3.5 demonstrates the transfers, but no IOMMU isolation exists. |
| 5 | Driver model | A stub driver binds, probes, unloads and reports its state. D3.4 has fixed registration and matching; there is no unload path. |
| 6 | Vendor-neutral GPU interface | Defined and tested with the stub driver only |
| 7 | Vendor feasibility | NVIDIA first: read-only identification and GSP study, no firmware load |
| 8 | GPU memory and command submission | Only after steps 1 to 7 pass in QEMU, then on the laptop |
| 9 | Acceleration and APIs | Vulkan or OpenGL research only after a working backend |

Steps 1 to 6 are vendor-neutral and are the real prerequisite.

## 6. GPU research notes

- The firmware framebuffer stays the display path until a native driver works.
  It is also the fallback if a driver fails.
- NVIDIA open kernel modules exist, but the userspace and firmware contract,
  the GSP firmware, and the licence terms need review before any reuse.
- Windows `N/A` in a feature report is not proof that GSP hardware is absent.
- Windows drivers cannot be reused on NOVA.
- AMD and Intel are evaluated later through the same interface.
- No vendor contact, firmware download or licence reuse has happened.

Primary sources for the PCI order: the Linux kernel PCI and ACPI documentation,
the PCI-SIG vendor ID process, the Limine protocol, and the NVIDIA open GPU
kernel module repository. The full source list is in Git history.

## 7. Rule

Record the exact tested hardware, firmware and software revision. A QEMU result
is not physical-hardware validation.

[Back to top](#nova-os-hardware-and-drivers)
