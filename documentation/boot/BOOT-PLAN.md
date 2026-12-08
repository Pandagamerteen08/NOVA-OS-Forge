# NOVA OS Boot Plan

## Initial boot path

- CPU target: x86-64.
- Firmware: UEFI.
- Bootloader: Limine.
- Virtual machine: QEMU.
- Virtual firmware: OVMF.
- Kernel language: Rust, `no_std` where appropriate.

The bootloader is used initially to avoid making custom bootloader development
a prerequisite for kernel experimentation.

## Milestones

1. Build a minimal kernel artifact.
2. Create a bootable image using documented tooling.
3. Boot the image in QEMU with UEFI firmware.
4. Confirm kernel entry and serial/debug output.
5. Read and validate the bootloader memory map.
6. Initialize early memory management.
7. Add exception and interrupt handling.
8. Add timer support.
9. Add a minimal scheduler foundation.

## Safety

Do not use the host's primary Windows disk as a kernel test target. Use QEMU
first. Later physical tests must use a dedicated test drive and a verified
recovery method.

## Future ports

Other CPU architectures will need their own boot configuration and firmware
requirements. The x86-64 Limine workflow must not be assumed to work unchanged
on every architecture.