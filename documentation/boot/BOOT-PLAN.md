# NOVA OS Boot Plan

## Initial boot path

- CPU target: x86-64.
- Firmware: UEFI.
- Bootloader: Limine.
- Virtual machine: QEMU.
- Virtual firmware: OVMF.
- Kernel language: Rust, `no_std` where appropriate.

Provision the local firmware and bootloader payloads using
[`../../tools/README.md`](../../tools/README.md). The required OVMF and Limine
firmware binaries are intentionally ignored by Git, so a fresh clone must
obtain them before image assembly can work.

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
