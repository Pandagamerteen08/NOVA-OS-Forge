# OVMF Firmware Files

Place the x64 OVMF firmware files in this directory:

- `x64/code.fd`: read-only UEFI firmware code image.
- `x64/vars.fd`: writable UEFI variable store used as per-VM state.
- `x64/shell.efi`: optional UEFI shell utility.

The expected source is the x64 payload from the prebuilt
[`edk2-stable202605-r1` release](https://github.com/rust-osdev/ovmf-prebuilt/releases/tag/edk2-stable202605-r1).

The firmware binaries are tracked in Git, so a clone boots without extra
downloads. Their SHA-256 hashes are in `third-party/INVENTORY.md`.

The firmware ships under the BSD-2-Clause-Patent licence. The text is in
[`../../licenses/EDK-II-BSD-2-Clause-Patent.txt`](../../licenses/EDK-II-BSD-2-Clause-Patent.txt).
Keep that notice with any image that contains these files.

See [`../README.md`](../README.md) for the provisioning notes.
