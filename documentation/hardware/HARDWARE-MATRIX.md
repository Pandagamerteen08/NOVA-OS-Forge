# Hardware Compatibility Matrix

This file is a tracking template, not a claim that listed hardware works.

## Status vocabulary

- Planned: design or research only.
- In development: implementation is underway.
- Detected: hardware enumeration succeeds.
- Initialized: driver initialization succeeds.
- Functional: basic operations pass.
- Validated: required test suite passes.
- Unsupported: known not to work or no implementation exists.

## CPU architecture targets

| Architecture | Initial status | Notes |
| --- | --- | --- |
| x86-64 | Initial target | First development and QEMU target |
| x86 32-bit | Planned | Separate port and memory model |
| AArch64 | Planned | Requires platform-specific boot and drivers |
| ARMv7 | Planned | Hardware scope must be narrowed |
| RISC-V 32-bit | Planned | ISA and platform profile must be specified |
| RISC-V 64-bit | Planned | ISA and platform profile must be specified |

## Initial physical development target

| System or component | Status | Notes |
| --- | --- | --- |
| Lenovo LOQ 15ARP9 | Planned | Intended first physical target; not yet tested by NOVA |
| AMD Ryzen 7 7435HS | Planned | CPU and platform support must be implemented and validated |
| NVIDIA RTX 4060 Laptop GPU | Planned | Requires a native driver; Windows drivers are not reusable |
| 16 GB DDR5 memory | Planned | Memory discovery and stability must be validated |

## Device categories

Track individual controller models and revisions where possible.

| Category | Examples of interfaces | Validation required |
| --- | --- | --- |
| Firmware | UEFI, ACPI | Tables parsed safely |
| Storage | SATA/AHCI, NVMe, USB mass storage | Read/write and error tests |
| Bus | PCI/PCIe, USB | Enumeration and resource handling |
| Graphics | Firmware framebuffer, vendor GPU | Display and rendering tests |
| Network | Ethernet, Wi-Fi | Link, transmit, receive, security tests |
| Audio | HDA, USB audio | Playback and capture tests |
| Input | USB HID, PS/2 where applicable | Keyboard and pointer tests |

## Rule

A device category being listed here does not mean all devices using that
standard are supported. Record exact tested hardware and software revisions.
