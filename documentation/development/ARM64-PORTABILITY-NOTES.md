# ARM64 Portability Notes

**Status:** Notes only. No ARM64 code exists, and no ARM64 support is claimed.
**Last updated:** 2026-12-11

## 1. Current position

- **Target hardware today:** x86-64 UEFI desktops and laptops.
- **Next major architecture:** ARM64. It is a future port, not a current
  target.
- **Development hosts:** Windows, macOS, Linux and FreeBSD. A host is not a
  target.

Nothing in the cross-platform tooling change alters the x86-64 boot path. The
kernel, the linker script, the Limine configuration and the firmware payloads
stay x86-64 only.

## 2. Tooling assumptions to revisit

These are recorded so a future port does not have to rediscover them.

| Area | Current assumption | Future need |
| --- | --- | --- |
| Rust target | `x86_64-unknown-none` in `project.py`, `rust-toolchain.toml` and CI | Add the ARM64 bare-metal target. The likely name is `aarch64-unknown-none`; confirm with `rustup target list`. |
| Rust flags | `.cargo/config.toml` sets `relocation-model=static`, `code-model=kernel` and `-Tkernel/linker.ld` for the x86-64 target only | Add a separate target section with an ARM64 linker script. Do not reuse the x86-64 script. |
| Kernel binary | `target/<target>/debug/nova-kernel` | The path follows the target string, so the constant must become a parameter. |
| Boot payload | `tools/limine/BOOTX64.EFI` and `limine-uefi-cd.bin` | The tracked Limine package already contains `BOOTAA64.EFI`. Confirm which CD boot image is correct for ARM64 before staging it. |
| Stage name | The staged kernel is named `nova-kernel` | Keep the name architecture-neutral; do not encode the architecture in it. |
| QEMU binary | `qemu-system-x86_64` | Add `qemu-system-aarch64` and the `virt` machine type. |
| Firmware | OVMF `code.fd` and `vars.fd` | ARM64 needs AAVMF or an equivalent EDK II build. Do not reuse OVMF. |
| Serial port | COM1 (0x3F8) | ARM64 virtual machines usually expose a PL011 UART. The boot markers are text, so the test logic can stay, but the kernel init differs. |
| CI | x86-64 runners | Cross-compilation is enough to check the build. A boot test needs `qemu-system-aarch64` and ARM64 firmware in the same job. |

## 3. Suggested order for the future port

1. Add the target and linker script without changing the x86-64 path.
2. Make the tooling take a target name instead of a constant.
3. Build only, and add the ARM64 build to CI.
4. Add a boot test on QEMU `virt` with AAVMF.
5. Only then work on hardware.

Each step needs its own review. A port is not a tooling change.

## 4. Hardware and legal questions

- **ARM laptops and desktops:** each machine needs its own device and firmware
  research. Do not claim support from a QEMU result.
- **ARM-based Macs:** booting NOVA OS on Apple hardware needs firmware and
  platform work that has not been researched. Apple's terms and the hardware
  design may restrict this. Treat it as legally and technically unverified.
- **Mobile hardware:** a long-term research item. Do not plan kernel work
  around it yet.

## 5. What must not be done for portability

- Do not change the x86-64 boot architecture to make the scripts look generic.
- Do not remove the x86-64 payloads from `tools/`.
- Do not add C or C++ build steps for a port that does not exist.
- Do not describe a cross-compiled build as ARM64 support.
