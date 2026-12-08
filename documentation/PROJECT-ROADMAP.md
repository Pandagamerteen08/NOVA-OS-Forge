# NOVA OS Development Roadmap

The roadmap is a sequence of engineering milestones, not a promise of dates.

## Phase 0: Development foundation

- Project structure.
- Rust workspace.
- Toolchain verification.
- Documentation baseline.
- Git repository setup.
- Reproducible host build checks.
- Reproducible freestanding `x86_64-unknown-none` workspace check.
- Documented local provisioning of ignored OVMF and Limine firmware files.

## Phase 1: First boot

- Limine integration.
- x86-64 kernel entry.
- QEMU and OVMF workflow.
- Serial or debug output.
- CPU initialization and platform-information validation.
- Boot information validation.
- Panic and failure reporting.

## Phase 2: Kernel foundations

- Physical memory manager.
- Virtual memory manager.
- CPU and feature discovery.
- Exception and interrupt handling.
- Timer support.
- Basic keyboard and pointer input.
- Scheduler foundations.
- System call design.

## Phase 3: Device and storage foundations

- PCI/PCIe enumeration.
- Device manager.
- USB controller research and implementation.
- SATA/AHCI.
- NVMe.
- USB mass storage.
- GPT parsing and partition management.
- Initial filesystem support.
- Capacity reporting and tests.

## Phase 4: Core system services

- Process model.
- Security and permissions.
- Logging.
- Networking.
- Input.
- Audio.
- Power management.

## Phase 5: Display and graphics

- UEFI framebuffer.
- Display abstraction.
- Software rendering.
- Compositor.
- Window manager.
- GPU driver architecture.
- Accelerated backend research and implementation.

## Phase 6: Desktop

- Desktop shell.
- NOVA Explorer.
- NOVA Task Monitor.
- NOVA Taskbar.
- Settings and notifications.
- Accessibility.

## Phase 7: Applications and SDK

- Native application format.
- SDK and documentation.
- Developer tools.
- Application permissions.
- Package management.

## Phase 8: Installer and recovery

- Hardware detection.
- Disk selection and confirmation.
- Partitioning.
- Filesystem creation.
- Installation and boot configuration.
- Recovery and repair environment.

## Phase 9: Additional architecture ports

Evaluate AArch64, ARMv7, RISC-V, and other targets individually after the
initial x86-64 kernel foundations are stable.

The first physical validation target is the Lenovo LOQ 15ARP9. A passing
QEMU boot is required before testing on dedicated physical media; no laptop
hardware is considered supported until the relevant devices are validated.

## Phase 10: Compatibility research

Investigate selected foreign application formats and runtimes after the native
application platform is established.
