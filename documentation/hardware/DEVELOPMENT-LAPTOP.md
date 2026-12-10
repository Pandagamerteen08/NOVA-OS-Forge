# NOVA OS Development Laptop

**Observed:** 2026-12-10, from Windows 11 with read-only queries.
**Machine:** Lenovo LOQ 15ARP9, model `83JC`.
**Status:** Observation record, not a NOVA OS compatibility claim. NOVA OS has
not run on this hardware.

## Verified hardware

| Item | Value | Source |
| --- | --- | --- |
| CPU | AMD Ryzen 7 7435HS, 8 cores / 16 threads | `Win32_Processor` |
| Firmware | UEFI, BIOS `PQCN32WW` (2026-09-16) | `Win32_BIOS` |
| RAM | 16 GB DDR5-4800 | owner specification |
| GPU | NVIDIA GeForce RTX 4060 Laptop GPU | PnP |
| GPU PCI ID | `10DE:28E0` | PnP hardware ID |
| GPU subsystem | `3E3C:17AA` (Lenovo) | PnP hardware ID |
| GPU revision | `A1` | PnP hardware ID |
| PCI location | `0000:01:00.0` | PnP |
| ACPI path | `\_SB.PCI0.GPP0.PEGP` | PnP BIOS device name |
| HDMI audio | `10DE:22BE` at `01:00.1` | PnP |
| VBIOS | `95.07.42.00.9e` | `nvidia-smi` |
| VRAM | 8188 MiB GDDR6 | `nvidia-smi` |
| PCIe link | Generation 4, 8 lanes negotiated | `nvidia-smi` |

The Ryzen 7 7435HS has no integrated GPU. The RTX 4060 is the only
Display-class adapter in the system.

> Correction to an earlier working assumption: the device ID is **`28E0`**,
> not `28A0`. `28A0` is a different AD107 part. Use `10DE:28E0` in the driver
> identity table.

## Displays

| Path | Active mode | Evidence |
| --- | --- | --- |
| Internal eDP panel | 1920x1080 at 144.003 Hz | EDID + QueryDisplayConfig |
| KTC H27S17 over HDMI | 2560x1440 at 144.002 Hz | EDID CTA extension + QueryDisplayConfig |

- Internal panel EDID: manufacturer `CSW`, product `0x150F`, 34x19 cm,
  interface 5 (eDP), name `MNF601BA1-4`, plus a DisplayID extension. The
  144 Hz mode comes from the DisplayID block, not the base EDID.
- External monitor EDID: manufacturer `SKG`, product `0x2748`, name `H27S17`,
  60x33 cm, HDMI VSDB. The CTA extension advertises 2560x1440 at 144.00 Hz.
  The Windows WMI mode list omits that mode; the EDID does not.
- Lenovo documents USB-C DisplayPort 1.4 and HDMI. USB-C DP routing could not
  be tested read-only (no cable and no DP-alt-mode device). No USB4 or
  Thunderbolt controller was found.

## Display routing and mux

- Both monitor PnP devices are children of the NVIDIA GPU.
- Only one Display-class adapter exists, as expected without an iGPU.
- No ACPI display-mux or switch device is visible from Windows.
- The ACPI device `ACPI\NVDA0820\NPCF` (`\_SB.NPCF`) is NVIDIA Platform
  Controllers and Framework (Dynamic Boost), not a display switch.
- A firmware mux cannot be enumerated from Windows. Treat mux presence as
  unknown until the VBT and ACPI namespace are read from NOVA.

## Firmware framebuffer origin

The RTX 4060 is almost certainly the provider of the UEFI GOP framebuffer:

1. It is the only Display-class device.
2. Its bus description is "Video Controller (VGA Compatible)", class
   `0x030000`.
3. Firmware enumerated it at `\_SB.PCI0.GPP0.PEGP`.
4. The CPU has no integrated GPU, so no other GOP provider exists.

This is an inference, not a read of the VBIOS GOP module.

## Not obtainable on Windows, read-only

- Exact BAR0/BAR1/BAR3 base addresses and sizes. The Windows resource data
  could not be decoded reliably (`pnputil` has no `/resources` on this build,
  and the device `LogConf` values are empty). Read them from PCI config space
  under NOVA.
- ACPI method internals, mux state and USB-C DP routing.
- VBIOS ROM and GOP module contents.
- Behavior of the panel or an external monitor during a GPU reset.

## Safety rules until a recovery path exists

The current NOVA framebuffer is firmware-owned. A GPU reset can stop scanout
and blank the display even if the framebuffer mapping stays valid. Until NOVA
has its own display initialization and a tested recovery path:

- Do not reset or reflash the GPU.
- Do not disable the NVIDIA device or reassign its BARs.
- Do not take over the display controller or load GPU firmware.
- Do not attempt acceleration on the physical RTX 4060.
