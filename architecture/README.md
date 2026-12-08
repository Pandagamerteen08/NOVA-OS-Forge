# CPU Architecture Ports

NOVA OS is initially developed for x86-64. The other directories reserve clear
boundaries for future architecture ports; they do not imply that those ports
already boot or work.

## Planned architecture families

- `x86`: 32-bit Intel/AMD compatible processors, if supported as a future target.
- `x86_64`: initial development and first boot target.
- `aarch64`: 64-bit Arm systems.
- `armv7`: selected 32-bit Arm systems, subject to memory and platform constraints.
- `riscv32`: 32-bit RISC-V systems.
- `riscv64`: 64-bit RISC-V systems.

Keep CPU-specific startup, registers, exception handling, page tables, context
switching, and low-level assembly inside the relevant architecture directory.

Shared kernel policy and portable algorithms belong in architecture-neutral
kernel or crate code.

A new architecture requires a boot path, platform support, memory-management
implementation, interrupt/exception handling, timer support, drivers, and
hardware testing. A folder or compiler target alone is not support.