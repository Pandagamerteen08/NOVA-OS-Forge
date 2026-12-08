# OVMF Firmware Files

Place the x64 OVMF firmware files in this directory:

- `x64/code.fd`: read-only UEFI firmware code image.
- `x64/vars.fd`: writable UEFI variable store used as per-VM state.
- `x64/shell.efi`: optional UEFI shell utility.

The expected source is the x64 payload from the prebuilt
[`edk2-stable202605-r1` release](https://github.com/rust-osdev/ovmf-prebuilt/releases/tag/edk2-stable202605-r1).
Firmware binaries are ignored by Git. See [`../README.md`](../README.md) for
the local provisioning notes.
