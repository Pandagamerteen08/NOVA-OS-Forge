# CPU Architecture Port Plan

## Initial target: x86-64

The first working kernel target is x86-64. It is selected to establish a
manageable initial boot and testing environment on common desktop and laptop
hardware.

The initial port must define:
- UEFI and bootloader handoff.
- CPU feature detection.
- GDT and IDT setup where required by the selected boot environment.
- Exception and interrupt entry.
- Timer source and interrupt handling.
- Physical memory map interpretation.
- Page-table setup and virtual memory.
- Atomic operations and synchronization.
- Context-switching primitives.
- Device discovery.

## x86 32-bit

A possible future port for older systems. It may require separate boot,
paging, and memory-model decisions. It is not included in the initial release
commitment.

## AArch64

A possible future 64-bit Arm port for desktops, laptops, development boards,
and servers. Platform firmware, device trees or ACPI, interrupt controllers,
timers, and platform-specific boot requirements must be addressed.

## ARMv7

A possible future 32-bit Arm port. This family spans varied profiles and
platforms. Support would need a clearly limited hardware target list.

## RISC-V 32-bit and 64-bit

Potential future ports. The implementation must define supported ISA extensions,
privilege mode, timer, interrupt controller, page-table mode, and platform
firmware or boot protocol.

## Port acceptance criteria

A port is not considered supported until it:
1. Builds with a documented toolchain.
2. Boots on a named emulator or physical reference platform.
3. Initializes memory management.
4. Handles exceptions and timer interrupts.
5. Provides a working scheduler foundation.
6. Discovers and initializes required platform devices.
7. Passes architecture-specific tests.
8. Has a documented recovery and debugging workflow.