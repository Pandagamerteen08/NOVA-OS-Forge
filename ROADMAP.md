# NOVA OS Roadmap

**Status:** Active development roadmap
**Last reviewed:** 2026-12-11
**Repository baseline:** `main` at `5a33def`, updated by the physical-memory milestone review.

This document owns detailed subsystem status, dependencies, risks, tests and exit criteria. The architecture and long-term operating model are in `documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md`.

## Status vocabulary

| Status                  | Meaning                                                         |
| ----------------------- | --------------------------------------------------------------- |
| Verified                | Implemented and confirmed by a recorded test or run             |
| Implemented, unverified | Code exists, but the required validation has not been confirmed |
| In progress             | Work is actively being developed                                |
| Partial                 | Some of the subsystem works                                     |
| Scaffold                | Structure exists, but functional implementation does not        |
| Planned                 | Approved direction, no implementation                           |
| Deferred                | Deliberately postponed                                          |

## Phase overview

| Phase | Scope                                                         | Status                    |
| ----- | ------------------------------------------------------------- | ------------------------- |
| 0     | Workspace, scripts, tracked boot inputs                       | Verified baseline         |
| 1     | Limine, UEFI, QEMU, serial, framebuffer                       | Verified baseline         |
| 2     | CPU foundations, memory management, exceptions and interrupts | In progress               |
| 3     | ACPI, PCI, device resources and drivers                      | Partial: PCI enumeration  |
| 4     | Storage, filesystems and core services                        | Planned                   |
| 5     | Display abstraction, compositor and GPU architecture          | Partial: framebuffer only |
| 6     | Desktop environment                                           | Planned                   |
| 7     | Applications, SDK and user-space runtimes                     | Planned                   |
| 8     | Installer, updates and recovery                               | Planned                   |
| 9     | Additional CPU architectures                                  | Deferred                  |
| 10    | Foreign application compatibility                             | Deferred                  |

## 1. Boot and kernel entry

**Status:** Verified baseline.

Implemented in the baseline:

- Limine UEFI boot path.
- Kernel entry and COM1 serial initialization.
- Limine framebuffer request and boot-screen rendering.
- Limine memory-map and HHDM requests, validation and reporting.
- Panic handler that reports and halts.
- QEMU/OVMF ISO build and boot-test scripts.

Not yet established:

- Complete ownership of descriptor tables and interrupt state.
- Complete ownership of page tables and memory mappings.
- A stable interrupt and timer subsystem.

## 2. CPU foundations and exceptions (K2)

**Status:** Complete; CPU identification, descriptor validation and controlled exception testing are QEMU-verified.

NOVA identifies the CPU with CPUID and reports the vendor, family, model,
stepping and 18 feature bits without enabling anything it detects. It builds its
own GDT, TSS and IDT, loads them, and reads the live GDTR, IDTR, segment
selectors, task register, TSS descriptor, gates and stack pointers back from the
processor before boot continues. A dedicated `exception-test` build executes
`UD2` and reports a real invalid-opcode exception (vector 6, error code 0,
kernel code segment, instruction pointer and RFLAGS). Three controlled test
gates prove that IST 1, IST 2 and IST 3 select the NMI, double-fault and
machine-check stacks.

Real NMI, double-fault and machine-check delivery is not verified. The QEMU
monitor accepted an NMI injection but the guest did not receive it, so NMI
delivery must not be claimed. Interrupt controllers, external IRQ routing,
timers and scheduling remain separate work.

Required sequence:

1. Validate TSS layout and dedicated exception stacks.
2. Validate GDT descriptors and TSS descriptor construction.
3. Validate IDT gates and exception stubs, including CPU-pushed error-code handling.
4. Design and review the GDT activation sequence, including code/data segment reload and `LTR`.
5. Load the IDT only after the GDT/TSS transition is safe.
6. Keep maskable interrupts disabled until interrupt controllers and handlers are ready.
7. Test selected exceptions deliberately in QEMU and confirm serial diagnostics.
8. Add CPU feature detection with CPUID and report supported features without enabling unsupported facilities.

Exit criteria:

- GDT, TSS and IDT are activated by NOVA.
- Exception handlers report the expected vector and machine state.
- Dedicated stacks are used for the designated critical exceptions.
- Controlled exception tests pass in QEMU. (Satisfied: `UD2` reaches vector 6.)
- No unhandled interrupt path is enabled. (Satisfied: only vector 0-31 and three
test gates are present, all other entries absent.)
- Formatting, freestanding checks, ISO build and QEMU boot test pass.

Do not claim that exceptions or interrupts are fully operational merely because descriptor structures compile.

## 3. Memory management (K1 and frame allocator complete; paging planned)

**Status:** Partial. Physical frame allocation is implemented, unit-tested and QEMU-verified. Virtual memory is not implemented.

Verified baseline:

- Limine memory map and HHDM responses are requested and validated.
- Memory regions and usable capacity are reported.
- The HHDM is treated as a mapping supplied by Limine, not as proof that every physical address is mapped.
- The physical frame allocator manages complete 4 KiB frames from usable regions only.
- Allocation and release reject unaligned, unmanaged and double-freed addresses.
- Overlapping usable regions and arithmetic overflow are rejected.
- The kernel bitmap covers up to 64 GiB. A larger usable-memory map fails explicitly with `BitmapCapacityExceeded`; usable memory is never silently omitted.
- Memory-crate tests cover the allocator, Limine response handling and capacity behavior. QEMU verifies allocation and release.

Next work:

1. Define page-table abstractions behind the x86-64 architecture boundary.
2. Add explicit mapping and unmapping APIs.
3. Establish safe MMIO mapping rules.
4. Reserve kernel, bootloader and firmware-owned frames explicitly before general allocation.
5. Add a kernel heap only after physical and virtual memory foundations are stable.
6. Add guard pages and mapping validation when the required page-table controls exist.

Exit criteria:

- Allocator tests cover exhaustion, invalid frees, overlap, alignment and capacity limits.
- Page-table tests cover mapping, unmapping, permissions and conflicts.
- QEMU tests demonstrate expected page-fault handling.
- Existing framebuffer mapping remains valid across any mapping changes.

## 4. Interrupts, timers and scheduling

**Status:** Planned; exception foundation is part of K2.

Dependencies:

- Stable IDT and exception entry.
- Interrupt-controller discovery and initialization.
- Memory management for stacks and per-CPU structures.

Sequence:

1. ACPI MADT discovery and controller topology.
2. Local APIC and I/O APIC support where required.
3. Timer source selection and interrupt delivery.
4. IRQ registration and acknowledgement.
5. Single-core scheduler and kernel threads.
6. Context switching and syscall entry.
7. SMP only after per-CPU state and synchronization are designed.

Keep IF disabled until all required interrupt gates and controller paths are installed and tested.

## 5. ACPI and PCI device discovery

**Status:** Partial. Legacy PCI enumeration is implemented and QEMU-verified; ACPI and PCI ECAM are planned.

Verified:

- PCI Configuration Mechanism #1 reads configuration space through ports 0xCF8 and 0xCFC.
- Buses 0 through 255, devices 0 through 31 and multifunction functions 0 through 7 are enumerated.
- Vendor, device, revision, class, subclass and programming interface are reported.
- QEMU reports 5 PCI devices in the boot test.

Not implemented:

- ACPI RSDP and table discovery.
- PCI ECAM access.
- BAR validation and resource assignment.
- Driver binding and device initialization.

Next work:

1. Locate and validate ACPI RSDP and root tables.
2. Parse the tables needed for platform and PCI discovery.
3. Add PCI ECAM where available.
4. Validate BAR ranges and expose device resources.
5. Bind devices through the driver framework.

Exit criteria:

- QEMU inventory matches configured virtual devices.
- Unknown devices are reported safely.
- BAR information is validated and not blindly reallocated.

## 6. Driver framework

**Status:** Scaffold.

The driver framework follows discovery and resource management. It should provide:

- Device identity and matching.
- Probe, bind and failure handling.
- Owned MMIO and I/O resources.
- DMA abstractions and constraints.
- Interrupt registration.
- Reset, power and recovery hooks.
- Capability reporting.

New drivers should normally be written in Rust. Existing C or C++ code may be integrated only when there is a clear technical, licensing and maintenance case.

## 7. Graphics and GPU

**Status:** Partial. Firmware framebuffer rendering is implemented; native GPU support is not.

Sequence:

1. Preserve the Limine framebuffer as a fallback.
2. Establish stable memory mapping and PCI discovery.
3. Build vendor-neutral device and display abstractions.
4. Research NVIDIA first, without assuming Linux driver code is directly reusable.
5. Evaluate AMD and Intel through the same architecture.
6. Prototype GPU initialization only after resource, DMA, interrupt and firmware foundations exist.
7. Add memory management, command submission, synchronization and a graphics API backend.

No GPU reset, firmware loading or register programming should be attempted during basic PCI identification.

## 8. Storage and filesystems

**Status:** Scaffold.

Sequence:

1. PCI and device resource framework.
2. Read-only block device interface.
3. GPT parsing and validation.
4. Read-only FAT support on disposable disk images.
5. Write support only after power-loss and corruption behaviour are tested.
6. NOVA-native filesystem only after requirements are established.

Never use the host's primary Windows disk for early storage experiments.

## 9. Input, audio and networking

**Status:** Planned / scaffold.

These subsystems depend on device discovery, resource ownership, interrupts and memory management. Implement them incrementally against QEMU devices before physical hardware.

## 10. Desktop, applications and SDK

**Status:** Planned.

Prerequisites:

- Stable memory management.
- Scheduler, user/kernel boundary and syscalls.
- Storage and filesystem interfaces.
- Input and display abstractions.
- Native executable format and ABI decisions.

A multi-language application ecosystem is a long-term product goal, not a kernel prerequisite.

## 11. Architecture portability

**Status:** x86-64 only. Other architectures deferred.

Potential future ports include AArch64, ARMv7 and RISC-V. A port requires its own boot path, CPU setup, memory management, exception and timer handling, scheduler support, device discovery and tests. Directory names or documentation do not constitute support.

## Language and toolchain work

No standalone language-integration milestone is required before K2, memory management or PCI discovery. Keep Rust and architecture-specific assembly for kernel work. Keep PowerShell for the current Windows host workflow. Add C, C++, C#, GLSL, Lua, WebAssembly or other tooling only when a specific subsystem justifies the maintenance cost.

## Verification policy

A milestone is not complete until its exit criteria are met and the relevant checks have been run. Record the exact command, target, test result and commit. Local uncommitted code must be labelled separately from the GitHub baseline.

Do not commit K2 or later changes until they have been reviewed, formatted, compiled, boot-tested in QEMU and explicitly approved by the project owner.
