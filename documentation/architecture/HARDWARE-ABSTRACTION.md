# Hardware Abstraction and Portability

## Purpose

NOVA OS is intended to run on a broad range of computers. The architecture
must isolate hardware-specific details so that new processor families and
devices can be added without rewriting every subsystem.

Universal compatibility is not a realistic engineering promise. Hardware
requires firmware support, documented interfaces, drivers, memory resources,
and validation. The project will report tested compatibility precisely.

## Hardware abstraction layer

The HAL is expected to define narrow interfaces for:

- CPU identification and feature discovery.
- Physical and virtual memory operations.
- Interrupt and exception control.
- Timers and monotonic clocks.
- Atomic operations and synchronization primitives.
- Device and bus discovery.
- DMA mapping and cache coherency.
- Power and reset operations where supported.
- Firmware-provided platform information.

The HAL must not become a dumping ground for unrelated policy. Shared policy
belongs in portable kernel subsystems.

## Device discovery

The device manager should enumerate supported buses and devices, record
hardware identifiers, match devices to available drivers, and expose capability
information to system services.

Planned bus and firmware areas include PCI/PCIe, USB, ACPI, UEFI tables, and
platform-specific discovery methods.

## Driver model

Drivers should have explicit lifecycle, resource ownership, error handling,
and permission boundaries. A missing specialized driver should not cause the
system to pretend that the device is fully supported.

Fallback drivers may provide limited functionality, such as a firmware
framebuffer or basic input device, when safe and practical.

## Capability reporting

The operating system should distinguish:

- Detected: hardware was enumerated.
- Recognized: a driver or device description is known.
- Initialized: a driver successfully initialized the device.
- Functional: the device passed basic operational checks.
- Validated: the device passed the project's relevant test suite.

These states must not be conflated.

## CPU architecture portability

Initial target:
- x86-64.

Potential future targets:
- x86 32-bit.
- AArch64.
- ARMv7.
- RISC-V 32-bit.
- RISC-V 64-bit.

A port requires architecture-specific boot code, exception handling, memory
management, timer and interrupt support, atomic primitives, context switching,
and a suitable toolchain and test platform.

## Peripheral support

Potential device classes include storage, graphics, networking, audio,
keyboard, pointer, touch, USB controllers, and power management.

Support depends on individual controllers and device models. A bus standard
does not guarantee that every device on that bus will work.

## Documentation rule

Never describe a device family as supported merely because its directory,
interface, or placeholder driver exists.