# NOVA OS Hardware and Driver Research

**Status:** Research and feasibility plan only. No driver code, no vendor
contact, no firmware download, no license reuse.
**Date checked:** 2026-12-10
**Owner's research target:** NVIDIA first, because the development machine
has an RTX 4060 Laptop GPU with 8 GB VRAM.

Every claim below is labelled:

- **Verified** - stated by a primary source, with the URL given.
- **Assumption** - reasonable inference, not stated by a source.
- **Open question** - not answered by public documentation.

Nothing in this document is a compatibility claim. No GPU works on NOVA OS
today.

---

## 1. Why PCI enumeration comes before GPU-specific code

**Verified.** PCI devices below the host bridge are not described by ACPI.
"PCI devices, which are below the host bridge, generally do not need to be
described via ACPI. The OS can discover them via the standard PCI enumeration
mechanism, using config accesses to discover and identify devices and read and
size their BARs."
Source: <https://docs.kernel.org/PCI/acpi-info.html>

**Verified.** Host bridges are the exception and must come from ACPI. "There
is no standard hardware mechanism for enumerating PCI host bridges, so the
ACPI namespace must describe each host bridge, the method for accessing PCI
config space below it, the address space windows the host bridge forwards to
PCI (using `_CRS`), and the routing of legacy INTx interrupts (using `_PRT`)."
Host bridges are `PNP0A03` (PCI) and `PNP0A08` (PCIe).
Source: <https://docs.kernel.org/PCI/acpi-info.html>

**Verified.** Linux drivers never scan the bus themselves. The generic PCI
layer discovers a device and then notifies the driver whose id table matches:
"When the PCI generic code discovers a new device, the driver with a matching
'description' will be notified."
Source: <https://docs.kernel.org/PCI/pci.html>

**Verified.** PCIe configuration space access normally uses ECAM, whose base
address comes from the ACPI `MCFG` table, or `_CBA` for hot-pluggable
bridges.
Source: <https://docs.kernel.org/PCI/acpi-info.html>

**Why this ordering matters for NOVA.** A GPU driver cannot begin until the
kernel can:

1. Find the host bridge from ACPI and read its configuration-space method.
2. Walk bus 0 and each subordinate bus.
3. Read a vendor ID, device ID, class code and subsystem ID for each function.
4. Size and allocate the BARs.
5. Route an interrupt.

Every one of those steps is platform work, not GPU work. Writing GPU register
code first would hard-code addresses that firmware chose and that a
different machine will not reproduce.

**Assumption.** NOVA will start with a single-segment PCI bus and no hotplug.
That is enough for QEMU and for the development laptop, and it keeps the
first implementation small.

---

## 2. What PCI vendor, device and subsystem IDs identify

**Verified.** Linux matches devices with a `pci_device_id` structure:
`{ vendor, device, subvendor, subdevice, class, class_mask, driver_data }`.
Matching can use vendor plus device, or a class plus class mask, or vendor
plus device plus subsystem (`pci_get_subsys(VENDOR_ID, DEVICE_ID,
SUBSYS_VENDOR_ID, SUBSYS_DEVICE_ID, dev)`). `PCI_ANY_ID` is the wildcard.
Source: <https://docs.kernel.org/PCI/pci.html>

**Verified.** "The device IDs are arbitrary hex numbers (vendor controlled)."
Config-space offsets: subsystem vendor ID at `0x2c`, subsystem ID at `0x2e`.
Source: <https://github.com/torvalds/linux/blob/master/include/uapi/linux/pci_regs.h>

**Verified.** PCI-SIG assigns vendor IDs, not the operating system, and
licenses them to members. The public "PCI Code and ID Assignment"
specification lists class codes and capability IDs, not a vendor database.
Sources:
<https://pcisig.com/how-do-i-get-vendor-id-number>,
<https://pcisig.com/where-list-all-pci-vendor-ids>

**Meaning of each field:**

| Field | Meaning | Example use |
| --- | --- | --- |
| Vendor ID | Who made the silicon | `0x10DE` = NVIDIA |
| Device ID | Which chip, vendor-assigned | Distinguishes GPU generations |
| Subsystem vendor ID | Who built the board | Laptop OEM |
| Subsystem device ID | Which board variant | OEM-specific wiring |
| Class code | Device category | `0x030000` = display/VGA controller |
| Revision ID | Silicon stepping | Quirk handling |
| Programming interface | Subclass detail | `0x00` VGA, `0x02` 3D controller |

**Verified example of class-based matching.** Linux's in-tree Rust `nova-core`
driver matches on display class plus NVIDIA vendor, not on a fixed model list.
Source: <https://github.com/torvalds/linux/blob/master/drivers/gpu/nova-core/driver.rs>

**Assumption.** NOVA should match class plus vendor first, then use the device
ID table only to decide which generation-specific path to try. Subsystem IDs
are board-specific and should not gate the first match.

---

## 3. How BARs and device resources are discovered and mapped safely

**Verified.** Three address spaces must be kept separate: CPU virtual (C),
CPU physical (`phys_addr_t` / `resource_size_t`, visible in `/proc/iomem`),
and bus address (A). "During the enumeration process, the kernel learns about
I/O devices and their MMIO space and the host bridges ... if a PCI device has
a BAR, the kernel reads the bus address (A) from the BAR and converts it to a
CPU physical address (B). A driver typically uses `ioremap()` to map physical
address B at a virtual address (C)."
Source: <https://docs.kernel.org/core-api/dma-api-howto.html>

**Verified.** A driver must not read the address straight out of config space.
"Memory (MMIO), and I/O port addresses should NOT be read directly from the
PCI device config space. Use the values in the `pci_dev` structure as the PCI
'bus address' might have been remapped to a 'host physical' address by the
arch/chip-set specific kernel support."
Source: <https://docs.kernel.org/PCI/pci.html>

**Verified.** A region must be claimed before use (`pci_request_region`,
`request_mem_region`), and whether MMIO or port I/O is available is only
known after `pci_enable_device()`.
Source: <https://docs.kernel.org/PCI/pci.html>

**Verified.** 64-bit BARs. The BAR type field carries
`PCI_BASE_ADDRESS_MEM_TYPE_64` (`0x04`). The kernel then reads and writes the
next dword as the high 32 bits, and marks the resource `IORESOURCE_MEM_64`.
Consequence: a 64-bit BAR consumes two resource slots, so BAR1 moves to index
2. Linux's `nova-core` states this for Blackwell and some GA100/Hopper SKUs.
Sources: <https://github.com/torvalds/linux/blob/master/drivers/pci/probe.c>,
<https://github.com/torvalds/linux/blob/master/drivers/pci/setup-res.c>,
<https://github.com/torvalds/linux/blob/master/drivers/gpu/nova-core/driver.rs>

**Verified.** Resizable BAR (ReBAR) is an optional PCIe extended capability.
Sizes are powers of two from 1 MB, encoded 0 = 1 MB up to 127 = 128 TB
(PCIe r6.2 section 7.8.6.3, as cited by the Linux kernel). Linux implements it
in `drivers/pci/rebar.c` with `pci_rebar_*` helpers.
Sources: <https://github.com/torvalds/linux/blob/master/drivers/pci/rebar.c>,
<https://docs.kernel.org/driver-api/pci/pci.html>,
<https://pcisig.com/PCIExpress/ECN/Base/ResizableBARCapability>

**Verified.** MMIO means part of the CPU address space is interpreted as
device registers, not memory. Accessors are `readb/readw/readl/readq` and
`write*`. Writes are posted: "Writes to MMIO space allow the CPU to continue
before the transaction reaches the PCI device", so a read-back is needed as a
flush barrier.
Source: <https://docs.kernel.org/driver-api/device-io.html>

**Safe mapping rules NOVA should adopt:**

1. Size the BAR by writing all ones and reading back, then restore the
   original value. Never assume a size.
2. Check that the bridge window can hold the BAR before assigning it.
3. Reject any BAR whose address or size is not aligned to its size.
4. Map with the correct cache attribute (uncached for registers; write
   combining only for the framebuffer when the architecture allows it).
5. Keep a registry of claimed regions and refuse overlapping claims.
6. Never trust a BAR that sits outside a host bridge window.

**Open question.** The PCIe Base Specification is paywalled. Exact ReBAR
register layout and the rule that a BAR must not exceed its aperture can
only be cited through secondary descriptions such as the Linux source above.

**Open question / design decision.** UEFI firmware has usually already
assigned BARs. Whether NOVA should inherit those assignments or re-program
them is not prescribed by any source found. Inheriting is safer for the first
step, because re-programming the GPU's BARs can move the framebuffer that the
bootloader handed over.

---

## 4. Why memory management and MMIO abstractions matter

**Verified.** Without a virtual memory manager there is no way to map a BAR at
a controlled virtual address, no way to protect kernel and user mappings from
each other, and no way to give a device a buffer that the CPU and the device
can both address.
Source: <https://docs.kernel.org/core-api/dma-api-howto.html>

**Verified.** The DMA API exists precisely to hide the difference between CPU
virtual, CPU physical and bus addresses. "The driver can use virtual address X
... but the device itself cannot because DMA doesn't go through the CPU
virtual memory system."
Source: <https://docs.kernel.org/core-api/dma-api-howto.html>

**What NOVA needs before any GPU work:**

| Requirement | Why |
| --- | --- |
| Physical frame allocator | GPU command buffers, page tables, ring buffers |
| Virtual address space per process | Device mappings must not collide with user memory |
| MMIO mapping API | Register access with correct cache attributes |
| Region registry | Prevent two drivers claiming the same BAR |
| Checked arithmetic everywhere | BAR sizes and offsets are attacker-influenced input |
| Memory map validation | The Limine memory map is the only source of usable RAM |

The graphics crate already applies the checked-arithmetic rule to pixel
offsets. The same discipline applies to device resources, at a larger scale.

---

## 5. Why interrupts and DMA/IOMMU are prerequisites for advanced drivers

**Verified.** A device cannot use CPU virtual addresses. "In many others,
there is IOMMU hardware that translates DMA addresses to physical addresses,
e.g., it translates Z to Y. This is part of the reason for the DMA API: the
driver can give a virtual address X to an interface like `dma_map_single()`,
which sets up any required IOMMU mapping and returns the DMA address Z."
Even on a 64-bit system, "it may use an IOMMU so devices only need to use
32-bit DMA addresses."
Source: <https://docs.kernel.org/core-api/dma-api-howto.html>

**Verified.** PCIe devices must declare a DMA mask. "Drivers for all PCI-X and
PCIe compliant devices must call `dma_set_mask()` as they are 64-bit DMA
devices." Mapping can fail and must be checked with `dma_mapping_error()`.
Source: <https://docs.kernel.org/core-api/dma-api.html>

**Verified.** `pci_set_master()` sets the bus-master bit in the PCI command
register. Without it the device is not allowed to perform DMA.
Source: <https://docs.kernel.org/PCI/pci.html>

**Verified.** MSI and MSI-X are PCI capabilities. "Both are 'Message Signaled
Interrupts' which deliver interrupts to the CPU via a DMA write to a Local
APIC." MSI gives a contiguous vector block; MSI-X allows individual vectors.
MSI also "avoids DMA/IRQ race conditions. DMA to host memory is guaranteed to
be visible to the host CPU(s) when the MSI is delivered."
Source: <https://docs.kernel.org/PCI/msi-howto.html>

**Verified.** Traditional INTx arrives at the root complex as Assert and
Deassert messages and must be demultiplexed by an interrupt controller
driver. MSI/MSI-X is a memory write to a root-complex-specific address, so the
OS must own that address window and an interrupt-controller model.
Source: <https://docs.kernel.org/PCI/controller/pci-controller-drivers.html>

**Verified.** IOMMU discovery is ACPI-driven. "ACPI enumerates and lists the
different IOMMUs on the platform, and device scope relationships between
devices and which IOMMU controls them." Intel uses DMAR/DRHD/RMRR, AMD uses
IVRS/IVHD. RMRR regions need identity mappings or DMA to them fails.
Source: <https://docs.kernel.org/arch/x86/iommu.html>

**Verified.** Device isolation framing: "Devices typically create a
programming interface made up of I/O access, interrupts, and DMA. ... DMA is
by far the most critical aspect for maintaining a secure environment as
allowing a device read-write access to system memory imposes the greatest risk
to the overall system integrity."
Source: <https://docs.kernel.org/driver-api/vfio.html>

**Recommended driver bring-up order**, from the PCI driver guide: enable the
device, request MMIO or I/O regions, set the DMA mask, allocate coherent
control data, read config space, register the interrupt, initialise non-PCI
parts, then enable DMA engines.
Source: <https://docs.kernel.org/PCI/pci.html>

**Open question.** No source states "a GPU cannot be initialised without an
IOMMU unit". The verified requirement is narrower: correct DMA needs a
bus-address discipline (mask plus map/unmap, IOMMU-aware or bounce-buffered),
and asynchronous GPU events need a working MSI/MSI-X path.

**Open question.** NVIDIA does not publish the minimum MSI-X vector count or
the GSP handshake sequence, so this cannot be planned from documentation.

---

## 6. What a driver model and device manager should own

**Verified basis.** The Linux PCI layer owns discovery, id matching, resource
claiming and driver notification. The HAL document in this repository already
defines the intended NOVA boundary: device discovery, resource ownership,
lifecycle, error handling and permission boundaries.
Sources: <https://docs.kernel.org/PCI/pci.html>,
[`../architecture/HARDWARE-ABSTRACTION.md`](../architecture/HARDWARE-ABSTRACTION.md)

Proposed ownership split for NOVA:

| Component | Owns | Must not own |
| --- | --- | --- |
| Bus enumerator (PCI) | Config space walk, BAR sizing, id tables | Device-specific register writes |
| Resource registry | BAR and MMIO claims, conflicts, release | Driver policy |
| Device manager | Device tree, identity, driver binding, capability state | Drawing, filesystem policy |
| Driver model | Probe, start, stop, reset, error recovery, power state | Global policy decisions |
| HAL | Arch-specific mapping, cache control, interrupt delivery | Device quirk tables |
| GPU interface | Vendor-neutral device object and command submission | Vendor register layouts |

**Capability states must stay separate**: detected, recognized, initialized,
functional, validated. A detected NVIDIA GPU with no driver is "detected",
not "supported".

**Verified example of a vendor-neutral boundary.** Linux's DRM layer provides
"vblank event handling, memory management, output management, framebuffer
management, command submission & fencing, suspend/resume support, and DMA
services" to many different GPU drivers. That is the shape a NOVA GPU
interface should copy, without copying the code.
Source: <https://docs.kernel.org/gpu/drm-internals.html>

---

## 7. Why the bootloader framebuffer stays useful as a fallback

**Verified.** UEFI's Graphics Output Protocol exists to give an OS loader
direct framebuffer access before a real driver loads: "There are potentially
times in modern operating systems prior to the loading of a high performance
OS graphics driver where access to graphics output device is required. The
Graphics Output Protocol supports this capability by providing the EFI OS
loader access to a hardware frame buffer and enough information to allow the OS
to draw directly to the graphics output device."
Source: <https://uefi.org/specs/UEFI/2.11/12_Protocols_Console_Support.html>

**Verified.** Limine's framebuffer feature is a request/response pair.
"If no framebuffer is available, no response will be provided." The response
carries `address`, `width`, `height`, `pitch`, `bpp`, `memory_model`, the RGB
mask sizes and shifts, `edid`, `mode_count`, `modes` and `upright_rotation`.
All non-null pointers already point into the Higher Half Direct Map (HHDM);
Limine has applied the HHDM offset to them. A framebuffer response's `address`
is therefore already a virtual address. Do not add the HHDM offset to it a
second time. Subtracting the offset recovers the physical address only when the
framebuffer's physical range is covered by the direct map; the framebuffer is
mapped write-combining and is not ordinary usable RAM. The HHDM is a virtual
mapping that the bootloader sets up. Its coverage depends on the reported
response, and it is not a guarantee that every physical page is mapped or safe
to access.
Source: <https://github.com/Limine-Bootloader/limine-protocol/blob/trunk/PROTOCOL.md>

**Verified.** The older path
`github.com/limine-bootloader/limine/blob/trunk/PROTOCOL.md` returns 404. The
protocol moved to the separate `limine-protocol` repository. Use the URL
above.

**Verified.** Limine's memory map entry `LIMINE_MEMMAP_FRAMEBUFFER` exists
"for illustrative purposes only, and are not to be used to acquire the address
of any framebuffer". The Framebuffer feature is the only valid source.
Source: <https://github.com/Limine-Bootloader/limine-protocol/blob/trunk/PROTOCOL.md>

**Why the fallback is not optional in practice.** A GPU init failure that
blinds the screen is unrecoverable without a pre-existing framebuffer. NVIDIA
itself splits display takeover into separate modules (`nvidia-modeset`,
`nvidia-drm`) and documents GSP-related caveats, which shows that display
handover is a distinct, failure-prone stage even for the vendor.
Source: <https://download.nvidia.com/XFree86/Linux-x86_64/620.85.02/README/kernel_open.html>

**Hazard to test.** Limine does not promise that the framebuffer survives the
OS re-programming PCI BARs or taking over the GPU. If NOVA ever changes the
GPU's BARs, the GOP-assumed address can move. Test this before enabling any
BAR re-assignment.

**Open question.** Whether Limine's x86-64 framebuffer mapping has a
documented cache attribute is not stated in the protocol text; only the
AArch64 and RISC-V rules are explicit. Confirm on x86-64 before relying on
write-combining.

---

## 8. How to define a vendor-neutral GPU interface

**Verified.** Vulkan requires both a loader and a driver: "Vulkan requires
both a Vulkan Loader and a Vulkan Driver (also referred to as a Vulkan
Implementation). The driver is in charge of translating Vulkan API calls into
a valid implementation of Vulkan."
Source: <https://docs.vulkan.org/guide/latest/loader.html>

**Verified.** "The loader is responsible for mapping an application to Vulkan
layers and Vulkan installable client drivers (ICD)."
Source: <https://docs.vulkan.org/guide/latest/loader.html>

**Verified.** "ICD means Installable Client Driver. An ICD is represented as a
`VkPhysicalDevice`."
Source: <https://docs.vulkan.org/spec/latest/appendices/glossary.html>

**Verified.** Current documented spec build is Vulkan 1.4.370, generated
2026-12-04. Minor versions 1.0 to 1.4 are backward compatible.
Source: <https://docs.vulkan.org/spec/latest/index.html>

**Verified.** Platform support determines how the loader itself exists, so a
new operating system must provide its own loader.
Source: <https://docs.vulkan.org/guide/latest/platforms.html>

**Proposed NOVA interface layers**, in dependency order:

```text
application
    |
graphics API (Vulkan later; none today)
    |
compositor / window system      (not implemented)
    |
vendor-neutral GPU device interface
    |-- device object: identity, memory heaps, engines, features
    |-- memory: allocate, map, free; handles not raw pointers
    |-- submission: queues, fences, timelines
    |-- display: outputs, modes, page flip
    |-- power: states, reset, recovery
    |
vendor driver (NVIDIA first, then AMD and Intel)
    |
PCI + MMIO + interrupt + DMA services from HAL
```

Rules for the interface:

1. No vendor register offsets above this line.
2. No Vulkan types at this line; Vulkan sits above it.
3. Every operation returns an error; no silent failure.
4. Handles are opaque and validated, never raw pointers.
5. Asynchronous completion uses fences, not polling loops.
6. A device that fails probe is reported, not hidden.

**Open question.** No public "Vulkan for a non-Linux, non-Windows OS" port
guide exists. Whether NOVA implements the surface extensions (`VK_KHR_surface`
family) at all, or starts with headless compute, is an owner decision.

---

## 9. NVIDIA GSP firmware, and why `N/A` is not proof of absent GSP hardware

**Verified.** "Some GPUs include a GPU System Processor (GSP) which can be
used to offload GPU initialization and management tasks. This processor is
driven by firmware files distributed with the driver. The GSP firmware is used
by default on GPUs which support it."
Source: <https://download.nvidia.com/XFree86/Linux-x86_64/620.85.02/README/gsp.html>

**Verified.** Purpose: "Offloading tasks which were traditionally performed by
the driver on the CPU can improve performance due to lower latency access to
GPU hardware internals."
Source: same page.

**Verified.** Firmware files are named per architecture, for example
`gsp_tu10x.bin` for Turing, and are installed under
`/lib/firmware/nvidia/<driver-version>/`.
Source: same page.

**Verified.** The exact meaning of `N/A`: "The `nvidia-smi` utility can be used
to query the current use of GSP firmware. It will display a valid version if
GSP firmware is enabled, or 'N/A' if disabled."
Source: same page.

**Verified.** GSP can be turned off with `NVreg_EnableGpuFirmware=0`, and "The
GSP firmware will be used by default for all Turing and later GPUs."
Source: same page.

**Verified.** NVML separates the two concepts. `nvmlDeviceGetGspFirmwareMode`
returns the enabled/default-mode flags, and
`nvmlDeviceGetGspFirmwareVersion` returns the version. The mode call returns
`NVML_ERROR_NOT_SUPPORTED` "if GSP firmware is not enabled for GPU". NVAPI's
`NvAPI_GPU_GetGspFeatures` returns `NVAPI_NOT_SUPPORTED` "if GSP is not
running/supported". Both are running-state queries, not hardware-presence
queries.
Sources: <https://docs.nvidia.com/deploy/nvml-api/pdf/NVML_API_Reference_Guide.pdf>,
<https://docs.nvidia.com/nvapi/group__gpu.html>

**Verified.** NVIDIA documents GSP being disabled on Windows in vGPU
deployments while the same hardware supports GSP: "For NVIDIA vGPU deployments
on Linux and all NVIDIA vGPU software deployments on Windows, omit this task
... GSP is also not supported but GSP firmware is already disabled."
Source:
<https://docs.nvidia.com/vgpu/latest/grid-vgpu-user-guide/installing-grid-gpu-display-drivers.html>

**Conclusion for the owner's machine.** The Windows `nvidia-smi` result
"GSP Firmware Version: N/A" means the GSP firmware is not running or not
reported in that driver session. It says nothing about whether the RTX 4060
Laptop GPU contains a GSP. Turing and later parts do. Do not use this field as
evidence either way.

**Assumption (flagged).** NVIDIA publishes no Windows README equivalent to the
Linux `gsp.html`. The conclusion above is composed from: the field is
documented as a GSP-usage query, NVML and NVAPI return NOT_SUPPORTED when GSP
is not running, and NVIDIA documents GSP as disabled on Windows in one
deployment mode. No single NVIDIA sentence says "N/A on Windows does not mean
the hardware lacks GSP". Treat it as inference, not quotation.

**Open question.** Whether the laptop GPU's GSP is usable from a non-Linux OS
cannot be answered without a driver, and no source claims it is.

### 9.1 Package verification, 2026-12-10

- The current stable open-module release is **620.85.02** (2026-12-02).
  621.73.03 is a pre-release Vulkan developer beta, not a foundation target.
- The Ada firmware file in that package is **`gsp_ga10x.bin`**, installed as
  `/lib/firmware/nvidia/620.85.02/gsp_ga10x.bin`. linux-firmware's
  `gsp-<version>.bin` naming is a different packaging scheme.
- NVIDIA publishes the `.run` SHA-256 but no per-firmware checksum. A
  third-party driver analysis lists the file as 18,290,840 bytes.
- The firmware is proprietary, signed and version-locked. The EULA allows
  copying and redistribution only for operating systems under an OSI-approved
  open-source licence, with the binary unmodified and the licence included.
  It forbids reverse engineering and is not GPL-compatible. Do not commit it.
- There is **no public GSP-RM porting interface** for a non-Linux kernel, and
  **no documented GSP-free Ada display-initialization path**. Both stay open.

---

## 10. NVIDIA Linux open module boundaries

**Verified.** Repo: <https://github.com/NVIDIA/open-gpu-kernel-modules>. The
current README covers driver version 620.85.02.

**Verified.** Generation support: "The NVIDIA open kernel modules can be used
on any Turing or later GPU", with a per-product PCI device ID table. The
driver README adds the reason: open modules cannot support pre-Turing because
they "depend on the GPU System Processor (GSP) first introduced in Turing".
The same page states that Blackwell and later are supported only by the open
modules.
Sources: <https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/README.md>,
<https://download.nvidia.com/XFree86/Linux-x86_64/620.85.02/README/kernel_open.html>

**Verified.** License structure, from `COPYING`: "Except where noted
otherwise, the individual files within this package are licensed as MIT."
"However, when linked together to form a Linux kernel module, the resulting
Linux kernel module is dual licensed as MIT/GPLv2."
Source: <https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/COPYING>

So: per-file MIT, with the linked Linux module dual MIT/GPLv2. Not "all
GPLv2", and not a blanket dual license at file level.

**Verified.** Module split. "Most of NVIDIA's kernel modules are split into
two components: an 'OS-agnostic' component ... independent of operating
system; a 'kernel interface layer' ... specific to the Linux kernel version and
configuration." `src/` holds the OS-agnostic code; `kernel-open/` holds the
Linux interface layer, with `nvidia`, `nvidia-drm`, `nvidia-modeset` and
`nvidia-uvm` subdirectories.
Source: <https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/README.md>

**Verified.** `kernel-open/Kbuild` and `kernel-open/Makefile` are Kbuild based,
so the build system and module ABI are Linux-specific.
Sources: <https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/kernel-open/Kbuild>,
<https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/kernel-open/Makefile>

**Verified.** `nvidia-drm` is Linux-only. Its Kbuild lists Linux-specific
sources and DRM/KMS object files.
Source: <https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/kernel-open/nvidia-drm/nvidia-drm.Kbuild>

**Verified.** The shipped kernel modules are `nvidia.ko`, `nvidia-modeset.ko`,
`nvidia-uvm.ko`, `nvidia-drm.ko` and `nvidia-peermem.ko`. The `.run` package
ships prebuilt OS-agnostic objects, for example `nv-kernel.o_binary`, and
neither `nvidia-drm.ko` nor `nvidia-uvm.ko` has an OS-agnostic component.
Source: <https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/README.md>

**Verified.** The kernel side requires matching user space and firmware:
"GSP firmware and user-space NVIDIA GPU driver components from a corresponding
620.85.02 driver release." The user-space components are "identical and
behave in the same way, regardless of which flavor of kernel module is used".
Sources: <https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/README.md>,
<https://download.nvidia.com/XFree86/Linux-x86_64/620.85.02/README/kernel_open.html>

**Boundary summary:**

| Area | Portable to NOVA? | Why |
| --- | --- | --- |
| `src/` OS-agnostic RM core | Not as-is | Published as a binary object with no porting contract |
| `kernel-open/` interface layer | No | Linux kernel APIs, Kbuild, DRM |
| `nvidia-drm`, `nvidia-uvm` | No | Linux DRM and UVM specific |
| GSP firmware blobs | License-dependent | Governed by the driver EULA, not MIT |
| User-space GL/Vulkan/CUDA driver | No | Closed, Linux ABI |

**Implication.** There is no NVIDIA-published OS-agnostic driver kit. What is
called "OS-agnostic" is an interface between a binary object and a kernel
interface layer that assumes Linux. A non-Linux OS would have to supply its
own shim, the closed user-space stack and the GSP blobs. That is a large and
legally uncertain project.

**Open question.** NVIDIA does not publish the ABI contract of
`nv-kernel.o_binary` as a porting specification, so how complete a shim would
have to be cannot be verified from public sources.

**Open question.** Whether the RM core can be initialised for mode setting
alone, without the closed GL/CUDA user space, is not answered publicly.

---

## 11. Licensing and redistribution review, before any reuse

**Verified.** Open module source: per-file MIT, dual MIT/GPLv2 for the linked
Linux module.
Source: <https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/COPYING>

**Verified.** GSP firmware is redistributed under the driver EULA. An NVIDIA
collaborator states that the 535.43.02 EULA was rewritten so "There is no
longer any language to prohibit separation of components, so gsp.bin (well,
now `gsp_tu10x.bin` and `gsp_ga10x.bin`) can be distributed separately from the
rest of the driver".
Source: <https://github.com/NVIDIA/open-gpu-kernel-modules/issues/62>

**Verified.** The proprietary flavor's user-space components are closed. The
license of those components is the driver EULA, not an open license.
Source: <https://download.nvidia.com/XFree86/Linux-x86_64/620.85.02/README/kernel_open.html>

**Duties that follow:**

1. MIT portions require the copyright and permission notice in any
   redistribution, including binary.
2. GPLv2 portions, if any are combined into a GPL work, bring the normal GPL
   obligations. The dual-license wording is tied to a Linux kernel module, so
   combining with NOVA's GPL-3.0-or-later code raises a compatibility question
   that only a lawyer can settle.
3. GSP firmware redistribution needs the EULA text and any required notices.
4. No NVIDIA trademark may be used to imply endorsement.
5. None of this is legal advice. Obtain legal review before public
   distribution of any image that contains vendor code or firmware.

**Assumption.** NOVA will not copy NVIDIA source or firmware into the
repository during research. Research stays at the level of reading public
documentation.

---

## 12. AMD and Intel, evaluated later through the same interface

**Verified.** `amdgpu` "supports all AMD Radeon GPUs based on the Graphics
Core Next (GCN), Radeon DNA (RDNA), and Compute DNA (CDNA) architectures". It
is structured as IP blocks, uses DRM/GEM buffer objects through TTM, and uses
`amdgpu_dm` between DRM and the display core.
Sources: <https://docs.kernel.org/gpu/amdgpu>,
<https://docs.kernel.org/gpu/amdgpu/driver-core.html>,
<https://docs.kernel.org/gpu/amdgpu/display/display-manager.html>

**Verified.** `i915` "supports all (with the exception of some very early
models) integrated GFX chipsets with both Intel display and rendering blocks".
`xe` "supports some future GFX cards with rendering, display, compute and
media". The Intel display driver source is shared between both modules.
Sources: <https://docs.kernel.org/gpu/i915.html>,
<https://docs.kernel.org/gpu/xe/index.html>,
<https://docs.kernel.org/gpu/intel-display/index.html>

**Verified.** Both depend on DRM core services: "vblank event handling, memory
management, output management, framebuffer management, command submission &
fencing, suspend/resume support, and DMA services". Their user-space APIs are
Linux ioctls.
Sources: <https://docs.kernel.org/gpu/drm-internals.html>,
<https://docs.kernel.org/gpu/driver-uapi.html>

**Conclusion.** AMD and Intel publish Linux drivers, not portable driver
cores. Porting either to NOVA means re-implementing the DRM-shaped contracts
they assume. They should be evaluated through the same vendor-neutral GPU
interface, after that interface exists, and only when the owner chooses.

**Open question.** Per-file license verification for `amdgpu`, `i915` and `xe`
was not done. "Linux-bound" above is derived from documented dependence on
DRM/KMS/GEM and kernel uAPIs, not from a license assertion.

---

## 13. Recommended driver progression

This restates the owner-approved ordering and adds exit criteria. No step is
authorised by this document.

| Step | Work | Exit criterion |
| --- | --- | --- |
| 1 | PCI enumeration and device identity | All PCI functions on bus 0 listed with vendor, device, class, revision |
| 2 | Resource mapping | BARs sized, claimed and mapped read-only; no overlaps; MMIO read of a known register returns a sane value |
| 3 | Interrupts | One interrupt delivered and acknowledged, INTx first, then MSI |
| 4 | DMA and IOMMU | A device reads a known buffer and writes a known pattern back |
| 5 | Driver model and device manager | A stub driver binds, probes, unloads and reports capability state |
| 6 | Vendor-neutral GPU interface | Interface defined and tested with the stub driver only |
| 7 | Vendor-specific feasibility | NVIDIA first: read-only identification, GSP documentation study, no firmware loading yet |
| 8 | GPU memory and command submission | Only after steps 1-7 pass on QEMU and then on the laptop |
| 9 | Acceleration and APIs | Vulkan/OpenGL research only after a working backend exists |

Step 7 is where the owner's RTX 4060 becomes relevant. Steps 1-6 are
vendor-neutral and are the real prerequisite.

---

## 14. Summary of what could not be verified

| Item | Status |
| --- | --- |
| PCIe Base Specification ReBAR text | Paywalled; cited through Linux source |
| NVIDIA statement that Windows `N/A` does not mean absent GSP hardware | No single sentence; inference from three documented facts |
| NVIDIA OS-agnostic porting contract for `nv-kernel.o_binary` | Not published |
| Minimum MSI-X vector count for GSP/RM init | Not published |
| BAR re-assignment vs inherit firmware assignment | Not prescribed; design decision |
| x86-64 cache attributes of Limine's framebuffer | Not stated in protocol |
| Vulkan ICD discovery paths on a new OS | No official guidance |
| AMD and Intel per-file license audit | Not done |
| Any GPU actually working on NOVA OS | Not attempted, not claimed |

---

## References

Primary sources, all checked 2026-12-10:

- <https://github.com/NVIDIA/open-gpu-kernel-modules>
- <https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/README.md>
- <https://github.com/NVIDIA/open-gpu-kernel-modules/blob/main/COPYING>
- <https://github.com/NVIDIA/open-gpu-kernel-modules/issues/62>
- <https://download.nvidia.com/XFree86/Linux-x86_64/620.85.02/README/gsp.html>
- <https://download.nvidia.com/XFree86/Linux-x86_64/620.85.02/README/kernel_open.html>
- <https://docs.nvidia.com/deploy/nvml-api/pdf/NVML_API_Reference_Guide.pdf>
- <https://docs.nvidia.com/nvapi/group__gpu.html>
- <https://docs.nvidia.com/vgpu/latest/grid-vgpu-user-guide/installing-grid-gpu-display-drivers.html>
- <https://docs.kernel.org/PCI/pci.html>
- <https://docs.kernel.org/PCI/acpi-info.html>
- <https://docs.kernel.org/PCI/msi-howto.html>
- <https://docs.kernel.org/PCI/controller/pci-controller-drivers.html>
- <https://docs.kernel.org/core-api/dma-api-howto.html>
- <https://docs.kernel.org/core-api/dma-api.html>
- <https://docs.kernel.org/driver-api/device-io.html>
- <https://docs.kernel.org/driver-api/pci/pci.html>
- <https://docs.kernel.org/driver-api/vfio.html>
- <https://docs.kernel.org/arch/x86/iommu.html>
- <https://docs.kernel.org/gpu/amdgpu>
- <https://docs.kernel.org/gpu/i915.html>
- <https://docs.kernel.org/gpu/xe/index.html>
- <https://docs.kernel.org/gpu/drm-internals.html>
- <https://docs.kernel.org/gpu/driver-uapi.html>
- <https://uefi.org/specs/UEFI/2.11/12_Protocols_Console_Support.html>
- <https://github.com/Limine-Bootloader/limine-protocol/blob/trunk/PROTOCOL.md>
- <https://docs.vulkan.org/guide/latest/loader.html>
- <https://docs.vulkan.org/spec/latest/index.html>
- <https://docs.vulkan.org/spec/latest/appendices/glossary.html>
- <https://docs.vulkan.org/guide/latest/platforms.html>
- <https://pcisig.com/how-do-i-get-vendor-id-number>
- <https://pcisig.com/PCIExpress/ECN/Base/ResizableBARCapability>
- <https://github.com/torvalds/linux/blob/master/drivers/pci/rebar.c>
- <https://github.com/torvalds/linux/blob/master/drivers/pci/probe.c>
- <https://github.com/torvalds/linux/blob/master/include/uapi/linux/pci_regs.h>
- <https://github.com/torvalds/linux/blob/master/drivers/gpu/nova-core/driver.rs>
