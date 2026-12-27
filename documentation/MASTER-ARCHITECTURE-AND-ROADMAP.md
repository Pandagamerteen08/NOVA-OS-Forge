# NOVA OS Master Architecture and Roadmap

**Status:** Canonical architecture direction
**Last updated:** 2026-12-19

This document defines NOVA OS architecture and long-term direction. `ROADMAP.md` owns detailed subsystem status, dependencies, risks, tests and exit criteria. `PROJECT-STATUS.md` is the concise implementation snapshot.

Implementation claims must distinguish:

- **Verified:** implemented and confirmed by a recorded test.
- **Implemented, unverified:** code exists but the required validation is not confirmed.
- **Planned:** approved direction without implementation.
- **Deferred:** deliberately postponed.

## 1. Product and kernel architecture

NOVA OS is an independent operating system. x86-64 is the first and only current CPU target. The current boot path is UEFI firmware with Limine. The kernel direction is modular monolithic, subject to review as real subsystems are implemented.

NOVA does not claim universal hardware compatibility. Support is reported per device and validated configuration. The current foundation scope is the uniprocessor x86-64 profile in [KERNEL-ARCHITECTURE-SCOPE.md](reports/KERNEL-ARCHITECTURE-SCOPE.md). SMP, per-CPU state, kernel threads, signals, demand paging, copy-on-write, KPTI, IOMMU confinement and a general VFS are deferred and are not claimed.

## 2. Current implementation boundary

The repository baseline contains a Rust `no_std` kernel that boots through Limine, emits serial diagnostics, validates memory discovery responses, initializes the framebuffer and runs the supported self-tests. The normal entry verifies embedded signed `.nexe` containers and starts a ring-3 supervisor, startup overlay, storage service, service manager and neutral session; the supervisor runs first-run setup when the setup marker is absent and launches the installer when the target disk has no mounted volumes. Terminal is not launched automatically; Ctrl+Alt+T requests explicit Terminal launch and Ctrl+Alt+Q closes it and returns to the neutral session. A ring-3 display service provides window surfaces, software composition, focus and input routing for a two-window test and the Files, Settings, System Monitor, Package Manager and Help applications. Runtime services cover logging, accounts, settings, device management, IPv4 networking, HDA audio, package inventory, update staging and recovery requests. Controlled test entries finish and halt. Some workspace crates are real implementations and some remain scaffolds; assess each individually.

K1 memory discovery is not memory management. NOVA now owns a 4 KiB physical frame allocator, which is implemented, unit-tested and QEMU-verified.

K3.1 adds the paging foundations: architecture-independent address and page-size
types, x86-64 paging capability detection, page-table levels, flags and entry
representation, entry validation, and read-only inspection and reporting of the
active paging state. NOVA now walks the tables, owns its page tables, applies a
documented kernel layout and runs a bootstrap heap. Limine's tables stay
allocated and unchanged.

NOVA has a minimal driver registry, one QEMU device demonstration, a
block-device foundation, a GPT parser, a bounded partition view and a
FAT12/FAT16/FAT32 stack with a validated mount boundary and bounded file
handles exercised by the block test on all three variants. The kernel owns the
ATA PIO transport (primary master and slave, reads, writes and cache flush)
behind kernel-granted block capabilities held only by a trusted ring-3 storage
service; ordinary applications use a versioned storage-service IPC protocol and
never receive block handles. The runtime system volume is writable FAT32, used
for runtime logs, settings, accounts, the package database and the setup
marker. A ring-3 supervisor starts the startup overlay and storage service,
queries the real storage state, runs the service manager and first-run setup
when needed and never launches the storage probe, which is an isolated
diagnostic test with a disposable disk. The kernel also has PS/2 keyboard and
mouse drivers, an xHCI USB HID driver, a bounded logging core wired to a COM1
boot diagnostic channel and an interrupt-safe locked bootstrap heap. QEMU-verified
runtime drivers cover ATA PIO, PS/2 input, xHCI USB HID, Intel HDA audio,
VirtIO-net and the framebuffer. It has no general driver model, IOMMU, kernel
VFS, AHCI/NVMe driver, VirtIO block or USB mass-storage driver, SMP or desktop
shell. Signed disk-backed `.nexe` loading is implemented through the kernel's
bounded read-only GPT/FAT reader.

GDT, TSS and IDT are implemented, activated, and validated by reading the live
processor state back. A controlled `UD2` test produces a real invalid-opcode
exception, and three test gates prove IST stack selection. Real NMI,
double-fault and machine-check delivery is not verified. K4.1 discovers the
ACPI MADT topology. K4.2 validates the APIC base and MMIO windows. K4.3 maps
those windows as uncacheable pages and reads controller identification
registers. K4.4 proves one local APIC timer path and one PIT route through the
I/O APIC, with real interrupt gates and end-of-interrupt. K4.5 adds a general
device-vector registry, dispatch rules and kernel-owned acknowledgement. K4.6
calibrates the local APIC timer to a 100 Hz tick and adds a round-robin
scheduler policy with kernel task records. K4.7 adds a cooperative kernel
context switch: two tasks alternate on reserved stacks and return to boot. K4.8
adds timer-driven preemption, so the timer interrupt switches between the two
running tasks. K4.9 adds an `int 0x80` syscall gate and a small kernel call
table. K4.10 adds ring-3 execution on user-mapped pages. K4.11 adds a process
root and a user task in the scheduler. K4.12 adds a validated static ELF64
loader and per-segment permissions. K4.13 defines the syscall ABI, adds
get-PID and bounded serial write, and checks every user buffer page. K4.14
adds a reusable process table, address-space map/protect/unmap/destroy and
frame reclamation. K4.15 proves cross-process and kernel isolation, W^X and
controlled user faults. K4 is complete.

User processes have per-process address spaces, validated ELF loading,
syscalls and isolation. A bounded concurrent preemption test runs two ring-3
processes on one processor under the local APIC timer, switching saved user
frames and CR3; the sequential tests remain intact. Each user task saves and
restores per-task x87/SSE state with `FXSAVE`/`FXRSTOR`; `CR4.OSXSAVE` stays
clear, so AVX and wider state are not enabled. One TSS RSP0 stack is reused
because gates clear IF (see `scheduling/CONCURRENT-USER-PREEMPTION.md`). Invalid
live timer/syscall frames, corrupt saved-slot resume frames and no-runnable
yield/wait paths are contained as user faults. Bounded `SYS_SPAWN`, `SYS_WAIT`,
`SYS_YIELD` and `SYS_GETPPID` calls exist for the fixed task/process table;
parent exit or fault reaps descendants and failed cleanup is queued and retried.
There is no SMP, KPTI, demand paging, copy-on-write, signal, thread API, general
process service, general filesystem-backed ELF loader, kernel file syscall or POSIX
environment. ABI `0x0410` defines additive calls 17-51 (calls 48-51 add kernel
process identity, liveness verification, custody binding and call-48 sender
identity): per-process
generation-tagged handles, explicit object types/rights, bounded synchronous
copy-through IPC (Option A), block read/write/flush, trusted-service start,
input polling, graphics shared surfaces, power actions, in-memory verified
`.nexe` spawn, kernel audio and network device access, device inventory,
nonblocking child reaping, embedded asset reads and hardware random bytes;
legacy calls 0-16, fixed layouts and the four-entry process snapshot are
unchanged. The kernel stays mapped, supervisor-only, in every user address
space. See [syscalls/SYSCALL-ENTRY.md](syscalls/SYSCALL-ENTRY.md).

PCI discovery through the legacy configuration mechanism, PCI Express ECAM configuration reads, and BAR decoding/sizing/resource claims are implemented and QEMU-verified. ACPI RSDP, XSDT, MADT and the FADT/MCFG/DSDT foundation are implemented and QEMU-verified. A minimal driver registry, one mapped `edu` BAR, one MSI route, a constrained 4 KiB DMA transfer, an ATA PIO path with read/write/flush, PS/2 keyboard and mouse, xHCI USB HID, Intel HDA audio, VirtIO-net and the device-manager inventory are QEMU-verified. A general driver model, IOMMU isolation and the ACPI namespace are not implemented.

## 3. Language and toolchain policy

The current kernel implementation uses Rust and x86-64 assembly. Rust is used for kernel logic, data structures, memory management, hardware abstractions and drivers where suitable. Assembly is limited to operations requiring direct control of processor state, architecture-specific entry, exception stubs, context switching or instructions that cannot be expressed appropriately through Rust.

PowerShell and POSIX shell are the host-native launcher languages. All Windows task scripts are thin wrappers over `nova.ps1` and the shared Python CLI; Unix scripts delegate to `nova.sh` and shared Python, except `run-host-checks.sh`, which invokes Cargo, Python and Git directly for the host gate.

C and C++ are under evaluation as optional interoperability and component languages. They are not adopted, are not mandatory kernel foundations and are not prerequisites for current milestones. C may be useful when a mature low-level interface or library already exists. C++ may be useful for a component or vendor integration with a clear technical case. Any such integration must be reviewed for ABI, runtime, allocation, exception, licensing and maintenance implications and requires owner approval. Vendored Limine C and its Makefile are third-party inputs, not NOVA-owned implementations.

C# may be considered for SDK or desktop tooling after a compatible runtime and application architecture exist. Go, Kotlin and Java are possible future application or tooling languages under the same condition. Lua, JavaScript, TypeScript and WebAssembly may be considered for sandboxed scripting or applications later. Python may be used for optional host-side automation, but it is not required by the kernel.

Graphics shader languages are separate from kernel languages. GLSL and HLSL may be used only when a shader-capable graphics backend exists. WGSL is a possible portable alternative. SPIR-V is an intermediate representation, not a source language. DirectX is an API family, not a programming language; Direct3D is its graphics API and HLSL is commonly used with it. NOVA's graphics direction stays vendor-neutral, and the firmware framebuffer remains the fallback.

ACPI Source Language (ASL) describes platform firmware tables. NOVA will initially consume the compiled ACPI Machine Language (AML) tables that firmware supplies. ASL is not CPU assembly.

No language quota exists. No language or compiler should be added merely for breadth. The kernel must not depend on a managed runtime. A file extension in `.gitattributes` records a classification; it does not promise support. Cargo remains the primary Rust build system; no project-owned Makefile is planned without a concrete workflow need and owner approval.

TOML, JSON, YAML, linker scripts, Limine configuration and other configuration or build formats are not programming languages.

## 4. Architecture boundaries

Portable kernel code must not assume x86 registers, x86 page tables or x86 interrupt semantics. Architecture-specific code belongs behind explicit interfaces in architecture-specific modules.

The initial implementation is x86-64. Future ports may include AArch64, ARMv7 and RISC-V. They are not supported until each has a documented toolchain, boot path, memory management, exception and timer handling, scheduler foundation, device discovery and architecture-specific tests.

## 5. Boot and CPU initialization

The current boot path is:

1. UEFI firmware starts Limine.
2. Limine loads the NOVA kernel and supplies boot protocol responses.
3. Kernel entry initializes serial diagnostics and validates required responses.
4. The kernel builds its own GDT, TSS and IDT and activates them.
5. The kernel initializes the physical frame allocator from the memory map.
6. The kernel enumerates PCI devices.
7. The kernel renders through the firmware framebuffer.
8. The kernel runs the enabled boot self-tests and verifies the embedded signed `.nexe` containers; the normal entry starts the supervisor, startup overlay, storage service, service manager, first-run setup when needed and the neutral session (with explicit Ctrl+Alt+T Terminal launch and Ctrl+Alt+Q close), while controlled test entries complete and halt.

The CPU ownership sequence is being developed:

1. Establish safe early kernel execution and explicitly control maskable interrupts.
2. Prepare NOVA's GDT and TSS.
3. Prepare NOVA's IDT and exception stubs.
4. Activate the GDT and TSS using a reviewed transition sequence.
5. Load the IDT only when its selectors and handlers are valid.
6. Validate controlled exceptions.
7. Add CPU feature detection and report capabilities.
8. Add interrupt controllers and timers only after their handlers and routing are ready.

Do not enable maskable interrupts before valid gates, controller setup and acknowledgement paths exist. `CLI` does not block NMI, so NMI handling and the transition window require explicit consideration.

## 6. Memory architecture

K1 validates the Limine memory map and HHDM information. K3.1 defines the paging model and reports the active state. K3.2 adds a read-only walker and a live translation diagnostic that checks every page-table page against the memory map before it reads it. K3.4 applies the kernel virtual layout, protects each image section and maps a fixed bootstrap heap.

The memory sequence is:

1. K3.2: read the active page tables without changes and translate virtual to physical addresses.
2. K3.3: own page tables, then add mapping and unmapping with explicit permissions.
3. K3.4: define the kernel virtual address space, protection boundaries and a kernel heap. Complete.

Future memory work must establish:

- MMIO mapping and device memory attributes.
- A general kernel allocator with growth and locking.
- Guarded kernel stacks.
- User address spaces exist (K4.11 to K4.15). Future work: per-space TLB
  invalidation, copy-on-write, demand paging, guarded user stacks and KPTI.

Address-space traversal touches only owned page-table frames and owned user leaf
frames, and rejects a non-present leaf with nonzero address bits. Reads of
shared kernel tables require active owned-tree membership, alignment and
canonical HHDM coverage; shared mappings are bounded. Failed unmap cleanup is
recorded and retried through adopted-table cleanup, and ECAM and EDU report any
remaining pending cleanup; the active tree shares its deferred-release list
across short-lived handles and sweeps leftover cleanup before reuse. APIC and
BAR mapping validates every overlapping memory-map entry: uncovered MMIO holes
are allowed, while RAM/firmware overlap (including partial entries) and
malformed maps are rejected.

The corrected memory budget is recorded in
[memory/KERNEL-VIRTUAL-LAYOUT.md](memory/KERNEL-VIRTUAL-LAYOUT.md). The measured
normal kernel image is 1,060 pages (4.14 MiB), including the embedded ELF file
bytes in `.rodata`; the 1 MiB heap is 256 separately allocated frames, not part
of `.bss`. The measured allocator baseline is 280 frames and the normal steady
state with supervisor, storage service and Terminal is 398 frames. The default
user stack stays 4 pages (16 KiB). The 2026-12-17 measurement gave only the
trusted storage service an explicit 8-page (32 KiB) stack; FS-1 raised the
storage-service stack to 20 pages (80 KiB) with about 30 KiB margin, and other
trusted services also have explicit stacks. No process, task, frame, table,
heap or loader limit was increased.

Do not assume the HHDM maps every physical address. Every physical-memory access must be checked against the memory map and actual mapping coverage. NOVA translates an address only through the K3.2 walker and its checked HHDM reader. That walk is read-only and is not page-table ownership, mapping or unmapping.

## 7. Device and driver architecture

ACPI and PCI discovery precede most native device drivers. Device resources must be validated and owned through explicit interfaces. The driver model should support device matching, probe/bind, MMIO and I/O resources, DMA, interrupts, reset, power and error recovery.

New NOVA drivers should normally use Rust. Existing C or C++ components may be reused behind narrow interfaces when technically and legally appropriate. Reuse must not bypass the driver model or create an undocumented runtime dependency.

## 8. Graphics and GPU direction

The firmware framebuffer remains the initial display path and fallback. The GPU architecture is vendor-neutral. NVIDIA is the first research target because it is the initial development-machine GPU; AMD and Intel are future targets through the same abstraction.

GPU implementation depends on memory management, PCI discovery, resource ownership, DMA/IOMMU policy, interrupt handling, firmware analysis and a stable driver model. Do not treat PCI identification as GPU initialization. Do not assume a Linux driver can be compiled directly into NOVA.

## 9. Storage, services and user space

Storage work begins with safe block-device abstractions and disposable disk images. GPT validation, a bounded partition view, FAT12/FAT16/FAT32 metadata/table/directory/file/path layers and a validated FAT mount boundary with bounded file handles are implemented in `nova-storage` and `nova-filesystem` and exercised through emulated ATA. The approved hybrid architecture is implemented: the kernel owns the ATA PIO transport (primary master and slave, reads, writes and cache flush), geometry/bounds checks and block capability enforcement; a trusted ring-3 storage service owns GPT/FAT parsing, mounts, path normalization and file/directory handles; ordinary applications use the versioned storage-service IPC protocol and never receive raw block handles. The runtime system volume is writable FAT32 and holds runtime logs, settings, accounts, the package database and the setup marker. FS-1 adds bounded NovaFS runtime read/write behind the authenticated storage service and signed disk-backed `.nexe` loading through the kernel's own read-only GPT/FAT reader. There is no kernel VFS, general kernel file syscall or general filesystem-backed ELF loader. Physical-disk power-loss and corruption behaviour is not validated.

Processes, user mode, syscalls, scheduling, enforcement, ELF loading and a
bounded two-process preemptive user scheduler now exist as a tested foundation.
Per-process generation-tagged handles, explicit object types and rights,
bounded synchronous copy-through IPC (Option A), one-shot reply handles,
timeout/cancellation/peer-death handling and deterministic teardown cleanup are
implemented and QEMU-tested. A ring-3 supervisor starts the startup overlay
and trusted storage service, queries real storage state (including no device),
waits for the overlay to exit cleanly, starts the service manager and
first-run setup when needed and then starts the neutral session with explicit
kernel-granted capabilities. Terminal is started only when the session
requests it with Ctrl+Alt+T and exits status `42`; Ctrl+Alt+Q returns to the
neutral session. PS/2 and xHCI USB HID input, a bounded pointer queue, input
polling syscalls and a software cursor are implemented and QEMU-tested. A
ring-3 display service provides window surfaces, software composition, focus
and input routing for a two-window test and six pre-desktop applications.
Runtime services cover logging, accounts, settings, device management,
VirtIO-net IPv4 networking, Intel HDA audio, package inventory, A/B update
staging with Limine boot-entry switching and recovery requests. Installed
systems get a generated two-entry Limine A/B configuration on the ESP with
separate slot A and slot B kernel files; the update service switches the
default entry and restores it on rollback, while Limine itself has no
boot-attempt counter or fallback entry. The storage probe is an isolated
diagnostic test, not a production-boot process. Application runtimes, libraries
and a broad application-language ecosystem remain product-layer work.
Pre-desktop gaps include a general driver model, kernel VFS/application file
syscalls, AHCI/NVMe drivers, package transactions, a separately bootable
recovery environment, login session gating, an accessibility service, a
desktop shell and SMP. The bounded
Phase 3 device-resource work is complete.

Storage capacity must use decimal SI labels for decimal quantities and IEC
labels for binary quantities, and must distinguish physical, partition,
filesystem, reserved, used and available space. The policy is recorded in
`storage/STORAGE-ARCHITECTURE.md`. The read-only block-device API, GPT
validator and partition view in `nova-storage` are complete and QEMU-verified
through the ATA PIO backend. GPT enumeration is transactional into
caller-owned bounded storage, and a transport error is never reported as a
malformed table. A validated FAT mount boundary and file-handle layer exist in `nova-filesystem`; the storage service exposes volume, mount, directory, stat, open, read, write, flush and close operations over bounded IPC records, with the writable FAT32 runtime volume on the ATA system disk. A general kernel VFS and kernel file syscalls do not exist yet.

The first user-facing application is the NOVA-native Terminal: a full-screen
ring-3 process with its own command language, registry, ten built-in commands
(including read-only `system`, `memory`, `processes` and `uptime` through ABI
`0x0410`), kernel-owned surface/present display boundary, persistent keyboard
service and Ctrl+Alt+T focus shortcut. It is implemented, host-tested and
QEMU/OVMF-verified; `date`, `reboot` and `shutdown` remain future work. On the
normal entry the ring-3 supervisor starts the startup overlay, storage service
and service manager, reports real storage state (including no device), runs
first-run setup when the setup marker is absent and then starts the neutral
session. Terminal is never automatic: Ctrl+Alt+T requests it, Ctrl+Alt+Q closes
it and returns to the session. The same session can request the two-window
test, Files, Settings, System Monitor, Package Manager or Help through the
display service. The storage probe runs only in an isolated diagnostic test.
See [terminal/TERMINAL-IMPLEMENTATION.md](terminal/TERMINAL-IMPLEMENTATION.md)
and [terminal/TERMINAL-DESIGN.md](terminal/TERMINAL-DESIGN.md). Kernel code
provides mechanisms only, never ordinary terminal command logic.

### Installer direction (approved, partially implemented)

The approved installer architecture is Option 2: develop the installer
environment inside a native NOVA environment using an existing supported
loading mechanism, implement installer logic as a shared Rust component, and
package the eventual installer as a native `.nexe` executable. A bootable ISO
is not a `.nexe` executable and does not satisfy this direction by itself. A
ring-3 installer service (`services/installer`, with `crates/installer`) and
an embedded signed `installer.nexe` container exist; the supervisor launches
the installer when the target disk has no mounted volumes. QEMU runs verify the full keyboard-driven write (40 payload
files including the generated A/B Limine configuration and slot B kernel),
read-back verification, installed-disk boot through the slot A kernel, and
first-run setup persistence. There is no AHCI or NVMe driver; installation
targets ATA PIO disks only.

## 10. System phases

| Phase | Scope                                                     | Direction                                                                            |
| ----- | --------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| 0     | Workspace and development foundation                      | Baseline complete                                                                    |
| 1     | First boot and framebuffer                                | Baseline complete                                                                    |
| 2     | CPU foundations, memory management, exceptions/interrupts | Complete through K4; maintenance continues                                           |
| 3     | ACPI, PCI, device resources and drivers                   | Complete in QEMU through D3.6; general driver model and ACPI namespace remain        |
| 4     | Storage and core services                                 | Writable FAT32/NovaFS; disk-backed `.nexe` loader; VFS, FS-2, D-144 pending          |
| 5     | Display abstraction, compositor and GPU                   | Software compositor/window manager and two-window test; no shell, no GPU             |
| 6     | Desktop environment                                       | Planned; desktop shell locked until pre-desktop review                               |
| 7     | Applications and SDK                                      | Partial: Terminal, Files, Settings, System Monitor, Package Manager, Help, setup     |
| 8     | Installer, updates and recovery                           | Partial: installer, setup, A/B entry switch and service-level rollback, recovery     |
| 9     | Additional architectures                                  | Deferred                                                                             |
| 10    | Foreign application compatibility                         | Deferred                                                                             |

## 11. Engineering and verification rules

- Keep architecture-specific code isolated.
- Minimize unsafe Rust and document privileged operations.
- Validate all firmware, device and file-system input.
- Preserve the working boot path and firmware framebuffer fallback.
- Test early implementations in QEMU.
- Record exact commands and results.
- Do not equate scaffolding with implementation.
- Do not claim local uncommitted changes are part of `main`.
- Do not commit major kernel changes until formatting, compile checks, tests, ISO build and QEMU boot validation pass and the project owner approves.
- Do not modify protected third-party tools or legal files without separate approval.

## 12. Canonical supporting documents

- `../ROADMAP.md`: detailed milestone and subsystem plan.
- `../PROJECT-STATUS.md`: implementation snapshot.
- `storage/GPT.md`: read-only GPT parser, recovery policy, tests and limits.
- `storage/PARTITION-VIEW.md`: bounded read-only partition device, geometry and bounds.
- `filesystems/FAT-MOUNT.md`: read-only FAT mount boundary and file handles.
- `terminal/TERMINAL-DESIGN.md`: native Terminal design, owner decisions, prerequisites and staged plan.
- `terminal/TERMINAL-IMPLEMENTATION.md`: implemented Terminal architecture, ABI, commands, font, build, tests and limits.
- `input/PS2-KEYBOARD.md`: PS/2 keyboard decoder and kernel IRQ1 driver.
- `logging/KERNEL-LOGGING.md`: bounded logging core and COM1 diagnostic channel.
- `memory/KERNEL-HEAP.md`: bootstrap heap and interrupt-safe access guard.
- `memory/KERNEL-VIRTUAL-LAYOUT.md`: virtual layout, protection, heap and corrected memory budget.
- `syscalls/SYSCALL-ENTRY.md`: ABI `0x0410` calls, records, pointer rules and error policy.
- `security/SECURITY-BASELINE.md`: implemented security controls and limits.
- `storage/STORAGE-ARCHITECTURE.md`: storage stack and ring-3 storage service boundary.
- `scheduling/CONCURRENT-USER-PREEMPTION.md`: timer-preempted ring-3 test path.
- `boot/BOOT-PLAN.md`: boot workflow.
- `development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`: language policy and toolchain stages.
- `development/NOVA-OS-PROJECT-DECISIONS.md`: decision record.
- `hardware/HARDWARE.md`: hardware matrix, development machine and driver order.
- `FUTURE-DIRECTIONS.md`: compatibility, format levels and architecture ports.

[Back to top](#nova-os-master-architecture-and-roadmap)
