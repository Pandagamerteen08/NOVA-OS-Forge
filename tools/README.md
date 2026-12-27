# Tracked Boot Payloads and Host Tool Notes

This directory holds protected third-party boot payloads (Limine and OVMF)
and a NOVA-written note about host tool requirements. It does not contain
NOVA's kernel or NOVA-owned development tools; future NOVA-owned tools belong
in `devtools/`. Host tools such as Rust, QEMU and xorriso are installed on the
development host, not stored here. The previously empty category folders under
this directory were removed with owner approval.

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
and are stored in `tools/ovmf/x64/`. Rust, QEMU and xorriso are host-installed
tools; only the OVMF/Limine payloads are tracked here.

The Limine payloads and the host utility in `tools/limine/` are from the
Limine 12.11.3 binary package. Keep the extracted package together. Obtain it
from the [Limine 12.11.3 release](https://github.com/limine-bootloader/limine/releases/tag/v12.11.3).

On Windows, xorriso can be installed through MSYS2 with `pacman -S xorriso`.
The expected MSYS2 executable is `C:\msys64\usr\bin\xorriso.exe`.

## Tracked boot payloads

The Limine binaries and the OVMF firmware files are tracked project inputs
required by the shared build and boot-test tooling (`core/cli.py` through
either platform entry point). The root `.gitignore` does not exclude `*.efi`,
`*.fd`, or `*.bin`, and it must not start to: a fresh clone must be able to
build and boot-test the ISO without extra downloads. Do not commit a modified
OVMF `vars.fd`; the boot test copies the template to a temporary file for
every run.

## Entry points that use these tools

- `scripts/windows/nova.ps1` and `scripts/unix/nova.sh` forward to the shared
  `core/cli.py`. The Windows task scripts (`Check-Environment.ps1`,
  `Build-NOVA.ps1`, `Test-NOVA.ps1` and the other thin wrappers) forward to
  `nova.ps1` and the shared CLI.
- `python core/cli.py env` checks the host tools, firmware payloads and
  required source files; `build` builds and writes
  `build/testing/nova-os-uefi-candidate.iso` with a SHA-256 checksum and
  manifest; `boot-test --all` runs the eight sequential QEMU/OVMF tests
  (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`,
  `block`, `driver`, `dma`) and checks the kernel markers. The
  production-format ISO has one auto-booting `NOVA OS` entry; diagnostic
  kernels exist only in temporary single-entry images outside the repository.
  Known-good ISOs are preserved under `build/known good ISO/`.

## Safe use

Use QEMU with disposable virtual disks for early development. Do not point
Limine's disk installation command or a kernel image at the Windows system
disk. OVMF's `vars.fd` is writable virtual-machine state; keep a working copy
for each VM rather than editing the firmware code image.

[Back to top](#tracked-boot-payloads-and-host-tool-notes)
