# Local Development Tools

This directory holds the boot and development tools that the NOVA build
pipeline uses. It does not contain NOVA's kernel.

## x86-64 UEFI boot dependencies

| Tool        | Purpose                                          | Expected location                                          |
| ----------- | ------------------------------------------------ | ---------------------------------------------------------- |
| QEMU        | Virtual computer for boot tests                  | Installed for Windows; `qemu-system-x86_64` must start     |
| OVMF        | UEFI firmware for the virtual computer           | `tools/ovmf/x64/code.fd` and `vars.fd`                     |
| Limine      | Loads the NOVA kernel                            | `tools/limine/`, including `BOOTX64.EFI` and the utility   |
| xorriso     | Builds the bootable UEFI ISO                     | MSYS2 `usr/bin/xorriso.exe` or another verified install    |
| Rust stable | Builds the freestanding x86-64 kernel            | `x86_64-unknown-none` target, with `rustfmt` and `clippy`  |

The required OVMF files are `code.fd`, `vars.fd`, and `shell.efi`. The x64
files come from the prebuilt EDK II release
[`edk2-stable202605-r1`](https://github.com/rust-osdev/ovmf-prebuilt/releases/tag/edk2-stable202605-r1)
and are stored in `tools/ovmf/x64/`.

The Limine payloads and the host utility in `tools/limine/` are from the
Limine 12.11.3 binary package. Keep the extracted package together. Obtain it
from the [Limine 12.11.3 release](https://github.com/limine-bootloader/limine/releases/tag/v12.11.3).

On Windows, xorriso can be installed through MSYS2 with `pacman -S xorriso`.
The expected MSYS2 executable is `C:\msys64\usr\bin\xorriso.exe`.

## Tracked boot payloads

The Limine binaries and the OVMF firmware files are tracked project inputs,
because `scripts/windows/Build-NOVA.ps1` and `scripts/windows/Test-NOVA.ps1` need them. The
root `.gitignore` does not exclude `*.efi`, `*.fd`, or `*.bin`, and it must not
start to: a fresh clone must be able to build and boot-test the ISO without
extra downloads. Do not commit a modified OVMF `vars.fd`; the boot test copies
the template to a temporary file for every run.

## Scripts that use these tools

- `scripts/windows/Check-Environment.ps1` checks the tools, the firmware payloads and
  the required source files.
- `scripts/windows/Build-NOVA.ps1` builds the kernel and writes
  `build/candidate/nova-os-uefi-candidate.iso` with a SHA-256 checksum.
- `scripts/windows/Test-NOVA.ps1` boots the candidate ISO in QEMU with OVMF and checks
  the kernel's serial output.

## Safe use

Use QEMU with disposable virtual disks for early development. Do not point
Limine's disk installation command or a kernel image at the Windows system
disk. OVMF's `vars.fd` is writable virtual-machine state; keep a working copy
for each VM rather than editing the firmware code image.

[Back to top](#local-development-tools)
