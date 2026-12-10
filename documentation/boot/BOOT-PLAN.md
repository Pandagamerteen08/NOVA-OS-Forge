# NOVA OS Boot Plan

## Initial boot path

- CPU target: x86-64.
- Firmware: UEFI.
- Bootloader: Limine.
- Virtual machine: QEMU.
- Virtual firmware: OVMF.
- Kernel language: Rust, `no_std` where appropriate.

The required OVMF and Limine payloads are tracked project inputs, not
ignored files. `.gitignore` deliberately does not exclude `*.efi`, `*.fd` or
`*.bin`, and `scripts/Verify-Project.ps1` fails if those rules appear. A fresh
clone can build and boot-test the ISO without extra downloads.

See [`../../tools/README.md`](../../tools/README.md) for the payload inventory,
versions and upstream sources.

The bootloader is used initially to avoid making custom bootloader development
a prerequisite for kernel experimentation.

## Milestones

1. Build a minimal kernel artifact.
2. Create a bootable image using documented tooling.
3. Boot the image in QEMU with UEFI firmware.
4. Confirm kernel entry and serial/debug output.
5. Initialize and report the CPU and firmware-provided platform state.
6. Read and validate the bootloader memory map.
7. Initialize early physical and virtual memory management.
8. Add exception and interrupt handling.
9. Add timer support and basic input devices.
10. Enumerate virtual PCI devices and establish driver interfaces.
11. Add a minimal process, thread, and scheduler foundation after address-space
    and interrupt foundations are stable.

Milestones 1 to 6 are complete. The remaining milestones are planned; see
[`../MASTER-ARCHITECTURE-AND-ROADMAP.md`](../MASTER-ARCHITECTURE-AND-ROADMAP.md).

## Display handoff

The kernel requests the Limine framebuffer and draws through the
`nova-graphics` crate. The firmware framebuffer stays the display path until a
native GPU driver exists, and it stays as the fallback afterwards. A failed GPU
driver must never be the reason a machine has no display output.

The first boot target is QEMU. Physical validation on the Lenovo LOQ is a
separate future milestone and must not replace the existing Windows boot path.

## Safety

Do not use the host's primary Windows disk as a kernel test target. Use QEMU
first. Later physical tests must use a dedicated test drive and a verified
recovery method.

## Future ports

Other CPU architectures will need their own boot configuration and firmware
requirements. The x86-64 Limine workflow must not be assumed to work unchanged
on every architecture.
