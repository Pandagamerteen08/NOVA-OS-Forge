# Local Development Tools

This directory holds tools that belong to the NOVA development workflow. It
does not contain NOVA's kernel or make the project bootable by itself.

## x86-64 UEFI boot dependencies

| Tool        | Purpose                                                        | Expected location                                                   |
| ----------- | -------------------------------------------------------------- | ------------------------------------------------------------------- |
| QEMU        | Virtual computer                                               | Installed for Windows; `qemu-system-x86_64` must start successfully |
| OVMF        | UEFI firmware for the virtual computer                         | `tools/ovmf/x64/code.fd` and `vars.fd`                              |
| Limine      | Loads the NOVA kernel                                          | `tools/limine/`, including `BOOTX64.EFI` and the host utility       |
| xorriso     | Builds bootable ISO images when image packaging is implemented | MSYS2 `usr/bin/xorriso.exe` or another verified installation        |
| Rust stable | Builds the freestanding x86-64 kernel                          | `x86_64-unknown-none` target, with `rustfmt` and `clippy`           |

The required OVMF files are `code.fd`, `vars.fd`, and `shell.efi`. Use the
x64 files from the prebuilt EDK II release
[`edk2-stable202605-r1`](https://github.com/rust-osdev/ovmf-prebuilt/releases/tag/edk2-stable202605-r1)
and place them in `tools/ovmf/x64/`. The archive is a developer download and
is not automatically vendored into this repository.

The Limine host utility and accompanying source/notices in `tools/limine/`
are from the Limine 12.11.3 binary package. Keep the full extracted package
together. Obtain it from the
[Limine 12.11.3 release](https://github.com/limine-bootloader/limine/releases/tag/v12.11.3).

On Windows, xorriso can be installed through MSYS2 with `pacman -S xorriso`.
The expected MSYS2 executable is `C:\msys64\usr\bin\xorriso.exe`.

## Local-only firmware and binaries

The root `.gitignore` excludes `*.efi`, `*.fd`, and `*.bin`. This keeps
downloaded firmware and generated boot images out of source control. A fresh
clone therefore needs its local OVMF and Limine payloads provisioned before a
boot image can be assembled. The paths and release sources above are the
expected layout. Check the tool versions and firmware files with
`scripts/Check-Environment.ps1`.

These files are currently inputs for planned boot integration. No script in
this repository uses them to build a boot image yet.

## Safe use

Use QEMU with disposable virtual disks for early development. Do not point
Limine's disk installation command or a kernel image at the Windows system
disk. OVMF's `vars.fd` is writable virtual-machine state; keep a working copy
for each VM rather than editing the firmware code image.
