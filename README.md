# NOVA OS

An experimental, independent x86-64 operating system written in Rust, booting
through UEFI and Limine. Not usable yet.

NOVA OS is an operating-system research and development project. It is not
based on Linux, Unix or Windows.

## Table of contents

- [NOVA OS](#nova-os)
  - [Table of contents](#table-of-contents)
  - [Project status](#project-status)
  - [What works today](#what-works-today)
  - [What does not exist](#what-does-not-exist)
  - [Documentation](#documentation)
  - [Languages](#languages)
  - [Build and test](#build-and-test)
  - [Repository layout](#repository-layout)
  - [Verification and limits](#verification-and-limits)
  - [Target platform](#target-platform)
  - [Contributing](#contributing)
  - [Security](#security)
  - [Licence](#licence)

## Project status

The repository contains a bootable x86-64 kernel. It boots through Limine using
UEFI, initializes COM1 serial output, validates the memory map and Higher Half
Direct Map (HHDM), initializes a 4 KiB physical frame allocator, enumerates PCI
devices, loads and runs deterministic ELF64 test processes in ring 3, checks
their isolation and resource reclamation, renders a boot screen through the
firmware-provided framebuffer and halts. NOVA is not yet a general-purpose
operating system.

The memory-discovery milestone (K1) and the physical frame allocator are
implemented, unit-tested and QEMU-verified. The allocator manages complete
4 KiB frames from usable memory regions. It supports up to 64 GiB with a 2 MiB
static bitmap. If a machine reports more usable memory than the bitmap can
track, initialization fails with an explicit error and the kernel halts; the
allocator does not silently ignore memory.

K2 CPU descriptor work is implemented and QEMU-verified. NOVA identifies the
processor through CPUID, loads its own GDT, TSS and IDT, reads back the live
GDTR, IDTR, segment and task registers, validates them, and proves IST stack
selection with three controlled test gates. A dedicated exception-test build
executes `UD2` and reports the real invalid-opcode exception: vector 6, error
code zero, kernel code segment, instruction pointer and processor flags. Real
NMI, double-fault and machine-check delivery is not verified.

K3.1 paging foundations and K3.2 read-only page-table walking are implemented,
unit-tested and QEMU-verified. NOVA decodes x86-64 paging capabilities,
validates page-table entries, flags and permissions, and reports the active
paging state at boot. The live diagnostic reads Limine's page tables through
the HHDM, derives the root from CR3, translates the kernel entry point, the
CR3 root address and the framebuffer, and reports the results. Every
page-table page is checked against the memory map first. That walk is read-only
and changes no Limine entry.

K3.3 paging ownership is complete and QEMU-verified. NOVA clones the kernel
image and HHDM root entries into tables that it owns, proves 11 live addresses
in both trees, loads its own root into CR3 and invalidates cached translations.
The page-fault handler reports CR2 and every decoded error-code bit. A separate
test build proves that path with one controlled fault; a normal boot never
faults. The handler reports a fault and halts; recovery is not implemented.

K3.4 is complete and QEMU-verified. The kernel image now has separate
read-execute, read-only and read-write regions enforced by page permissions.
A fixed 1 MiB heap with unmapped guard pages is mapped on NOVA-owned tables,
and a 64-byte block allocator passes a boot self-test. The heap is a bootstrap
allocator: it does not replace the Rust `alloc` crate, requires the original
size on release and has no lock.

K4.1 ACPI discovery is complete and QEMU-verified. NOVA validates the RSDP,
walks the XSDT, finds the MADT and reports the local APIC base, processor
entries, I/O APIC and interrupt source overrides. K4.1 itself programs no
controller. The DSDT and ACPI namespace remain later work.

K4.3 PAT/UC mapping and APIC register access is complete and QEMU-verified.
NOVA programs PAT entry 4 as uncacheable, maps the local APIC and I/O APIC
windows as uncacheable pages with guard pages, and reads controller ID,
version and local APIC priority state.

K4.4 local APIC timer and controlled I/O APIC routing is complete and
QEMU-verified. The local timer delivered three ticks, and one PIT route through
the I/O APIC delivered ten interrupts. Both paths used real interrupt gates and
local APIC end-of-interrupt. The test masks its sources and disables interrupts
before boot continues.

K4.5 general IRQ registration and dispatch is complete and QEMU-verified.
`nova-irq` holds one handler per device vector and rejects exception, spurious
and duplicate registrations. The kernel dispatches the timer and PIT routes
through the registry and sends the local APIC end-of-interrupt after a handled
or unhandled vector. The boot test matched registry counters to handler counts
with no unhandled interrupt. Device drivers do not register handlers yet, and
interrupts are disabled after the test.

K4.6 calibrated timer and single-core scheduling is complete and QEMU-verified.
The local APIC timer is measured against the PIT and TSC, so one 100 Hz tick
needs 628,418 counts in QEMU. A round-robin scheduler with three kernel task
records passed its policy test, and a timed window delivered five ticks at
97 Hz.

K4.7 kernel context switching is complete and QEMU-verified. A cooperative
switch saves the callee-saved registers and changes the stack. Two tasks
entered in the order `A B A B` with four switches and returned to the boot
context.

K4.8 interrupt-driven preemption is complete and QEMU-verified. The timer
handler switches between two running tasks. Eight switches in the order
`B A B A B A B A` passed, both task loops advanced, and the boot code turned
preemption off after the test.

K4.9 syscall entry is complete and QEMU-verified. Kernel code enters a small
call table through `int 0x80`. Ping, add and version returned the expected
values, an unknown number was rejected, and calls ran while timer preemption
was active.

K4.10 user mode is complete and QEMU-verified. A ring-3 program runs on two
user pages, checks two syscall results and exits with code 7.

K4.12 to K4.15 are complete and QEMU-verified. NOVA now validates static
ELF64 images, maps each segment with page permissions, creates a non-executable
stack and checks the entry point. `SYS_GETPID` and a bounded `SYS_WRITE` join
the earlier calls, and every user pointer is range- and page-checked before a
copy. A reusable process table and address space provide create, load, run,
exit, fault and destroy with frame reclamation. Isolation tests show that one
process cannot read or write another, cannot read kernel memory, cannot write
its read-only code, and is terminated safely on an invalid instruction or on
execution from its NX stack. K4 is complete.

Phase 3 is complete through D3.6. Validated ACPI tables, PCI Express ECAM
reads, BAR sizing and resource claims, one matched `edu` driver with MSI,
constrained DMA and a read-only ATA PIO demonstration are implemented and
QEMU-verified. The Windows CI harness drives QEMU through a stdio monitor, so
menu selection does not depend on a preallocated TCP port. GitHub Actions run
`49174625686` at `5de02ce` passed all six jobs, including both QEMU jobs. The
previous run `49169834381` at `99a0456` also passed all six.

Phase 4 items 1 to 4 are complete. `nova-storage` provides a `no_std`,
allocation-free read-only block-device interface with checked geometry, bounds,
alignment and buffer validation. `nova_storage::gpt` validates a protective
MBR, both GPT headers and entry arrays, CRC32 values, partition ranges,
overlaps, duplicate GUIDs and UTF-16LE names, and publishes entries only into a
caller-owned bounded list that stays empty on every error. A partition entry has
private fields, so only the parser can create one, and
`nova_storage::partition` turns such an entry into a bounded read-only device
whose logical block zero is the partition start. `nova_storage::range` is a
separate generic bounded range that makes no GPT claim.

Phase 5 adds `nova_storage::fat`, which validates FAT12, FAT16 and FAT32 volume
metadata through a parser-validated partition view. It calculates the variant
from the data-cluster count, checks the BPB and checked geometry, verifies FAT
entry capacity, and validates FAT32 extended fields, FSInfo and a declared
backup boot sector. It returns a private-field `FatVolume` only after every
check passes. It reads no FAT table, directory entry or file data. GitHub
Actions run `49385055055` at `b4c73bc` passed all six jobs, including both QEMU
jobs.

The next storage submilestone adds read-only FAT table access in
`nova_filesystem`. It decodes packed FAT12 entries across sector boundaries,
FAT16 little-endian entries and FAT32 low-28-bit values; uses the first FAT
copy for FAT12/FAT16 and mirrored FAT32 and the validated active copy when
mirroring is disabled; and validates chains with a strict bound equal to the
validated data-cluster count. A cycle returns a traversal-limit error. It does
not mount, enumerate a directory, read a file or write storage.

The block-test entry reads a disposable 40 MiB GPT image through the real ATA
transport, confirms that five partitions are valid, reads `NOVA-DATA` through
its partition view, validates the three FAT volumes, reads and validates their
FAT entries and chains and confirms that the image is unchanged. GitHub Actions
run `49395599140` at `8a33bae` passed all six jobs, including both QEMU jobs. Partition
mounting, directory and file access, and writes are not implemented. The design
and limits are in [GPT.md](documentation/storage/GPT.md),
[PARTITION-VIEW.md](documentation/storage/PARTITION-VIEW.md),
[FAT-VALIDATION.md](documentation/storage/FAT-VALIDATION.md) and
[FAT-TABLE-AND-CHAINS.md](documentation/filesystems/FAT-TABLE-AND-CHAINS.md).

User processes currently run one at a time on one processor. There is no
filesystem, dynamic linking, process-creation syscall, signal, demand paging or
concurrent multitasking, and the kernel is mapped into every user space.

Legacy PCI Configuration Mechanism #1 enumeration is implemented and
QEMU-verified. PCI Express ECAM configuration reads are implemented and
QEMU-verified: one validated MCFG bus window at a time is mapped read-only and
uncacheable, and its inventory matches legacy enumeration. PCI BAR decoding,
controlled size probing and resource claims are implemented and QEMU-verified.
One QEMU `edu` device is matched through a small driver registry, mapped, given
an MSI and used for a constrained 4 KiB DMA round trip. The consolidated test
ISO includes a dedicated block-test entry that reads sectors through the
generic `nova-storage` reader from a disposable i440fx disk. Ordinary boot
contains no ATA module and never probes ATA. These are bounded demonstrations:
there is no general driver model, no IOMMU isolation, no partition-mount layer
and no writable storage. The GPT parser validates table metadata, the partition
view exposes one partition as a block device, the FAT validator checks volume
metadata, and the filesystem layer reads FAT entries and validates bounded
chains. None of these mounts a volume or reads a directory or file.

## What works today

| Area                                   | Status                                  | Evidence                                                                                                                                                                                |
| -------------------------------------- | --------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| UEFI boot through Limine               | Verified baseline                       | QEMU and OVMF boot on Windows and Linux CI                                                                                                                                              |
| Serial diagnostics                     | Verified baseline                       | COM1 output checked by the boot harness                                                                                                                                                 |
| Framebuffer display                    | Verified baseline                       | The kernel renders through the Limine framebuffer                                                                                                                                       |
| Memory discovery and HHDM              | Verified baseline                       | Validated memory map and HHDM markers                                                                                                                                                   |
| Physical frame allocator               | Implemented, unit-tested, QEMU-verified | Allocation, release and page-zero reservation tests                                                                                                                                     |
| CPUID, GDT, TSS and IDT                | Implemented, unit-tested, QEMU-verified | Live descriptor read-back and three IST gates                                                                                                                                           |
| Controlled invalid-opcode exception    | Implemented, QEMU-verified              | `UD2` reports vector 6 and halts safely                                                                                                                                                 |
| Page-table walking and translation     | Implemented, QEMU-verified              | Kernel entry, HHDM root and framebuffer translated                                                                                                                                      |
| NOVA-owned page tables and CR3 switch  | Implemented, QEMU-verified              | 11 addresses checked in both trees before and after                                                                                                                                     |
| TLB invalidation                       | Implemented, host-tested, QEMU-verified | `invlpg`, CR3 reload; PCID paths host-tested only                                                                                                                                       |
| Page-fault reporting                   | Implemented, host-tested, QEMU-verified | Controlled #PF reports CR2 and decoded bits                                                                                                                                             |
| Kernel layout and protection           | Implemented, host-tested, QEMU-verified | 667 image pages set to text, rodata, data and bss policies (K4.4 boot)                                                                                                                  |
| Bootstrap kernel heap                  | Implemented, host-tested, QEMU-verified | 1 MiB window, guard pages, boot allocation self-test                                                                                                                                    |
| ACPI RSDP and MADT discovery           | Implemented, host-tested, QEMU-verified | XSDT walk finds 1 local APIC and 1 I/O APIC in QEMU                                                                                                                                     |
| PAT/UC mapping and APIC register reads | Implemented, host-tested, QEMU-verified | PAT entry 4 is UC; local and I/O APIC IDs, versions and local APIC state are read                                                                                                       |
| Local APIC timer and I/O APIC route    | Implemented, host-tested, QEMU-verified | 3 timer ticks and 10 PIT interrupts delivered; sources masked after the test                                                                                                            |
| General IRQ registration               | Implemented, host-tested, QEMU-verified | 13 registry tests; 3 timer and 10 PIT dispatches matched handler counts; 0 unhandled                                                                                                    |
| Calibrated timer and scheduler         | Implemented, host-tested, QEMU-verified | 628,418 counts per 100 Hz tick; 5 ticks at 97 Hz; round-robin order B C A B C with 3 tasks                                                                                              |
| Kernel context switching               | Implemented, QEMU-verified              | 2 tasks; entry order A B A B; 4 switches; return to boot; 19 scheduler tests                                                                                                            |
| Interrupt-driven preemption            | Implemented, QEMU-verified              | 2 tasks; 8 timer switches; order B A B A B A B A; both loops advanced                                                                                                                   |
| Syscall entry                          | Implemented, host-tested, QEMU-verified | 3 calls through `int 0x80`; unknown number rejected; 1952 calls under preemption; 9 dispatch tests                                                                                      |
| User mode                              | Implemented, QEMU-verified              | 1 ring-3 program on 2 user pages; 2 syscalls; exit code 7; kernel returns safely                                                                                                        |
| User process model                     | Implemented, host-tested, QEMU-verified | Private root; shared kernel mappings; scheduler user task D; exit code 7; kernel root restored; 22 scheduler tests                                                                      |
| ELF64 program loader                   | Implemented, host-tested, QEMU-verified | 32 validator tests; four images loaded at distinct bases; 16 KiB NX stack; malformed image rejected with no leaked frames                                                               |
| Syscall ABI and pointer checks         | Implemented, host-tested, QEMU-verified | 6 calls; 5 error classes; ring-3 rejects kernel, noncanonical, unmapped and overlong buffers; ABI `0x040d`; 9 crate tests                                                               |
| Process lifecycle and reclamation      | Implemented, host-tested, QEMU-verified | 20 lifecycle tests; map/protect/unmap/destroy; 4 processes and 3 repeated cycles return 279 to 279 frames                                                                               |
| Isolation, W^X and user faults         | Implemented, QEMU-verified              | Cross-process reads and writes, kernel reads, code writes, `UD2` and NX-stack execution contained; code read-only/executable; ring-0 faults fatal                                       |
| PCI enumeration                        | Implemented, QEMU-verified              | Five devices found and stored in QEMU                                                                                                                                                   |
| PCI Express ECAM access                | Implemented, QEMU-verified              | 256 buses scanned, 8209 reads, 5 devices; 5 matched legacy enumeration                                                                                                                  |
| PCI BAR and resource validation        | Implemented, host-tested, QEMU-verified | I/O and 32/64-bit BAR decode; saved, controlled and verified size probe; unknown and invalid sizes rejected; 3 QEMU resources claimed, 0 conflicts; 60 `nova-drivers` tests             |
| Driver matching and MSI                | Implemented, host-tested, QEMU-verified | QEMU `edu` matched; BAR mapped with checked guards; MSI vector `0x60`; one interrupt acknowledged; cleanup complete                                                                     |
| Constrained DMA                        | Implemented, host-tested, QEMU-verified | 4 KiB round trip through `edu`; bus-master enable and restore; no IOMMU isolation                                                                                                       |
| Read-only ATA PIO                      | Implemented, host-tested, QEMU-verified | Block-test menu entry only; ordinary boot has no ATA access; disposable 40 MiB i440fx disk; IDENTIFY; first/middle/last sector checks; bounds and length rejection; image hash unchanged |
| Read-only block abstraction            | Implemented, host-tested, QEMU-verified | `nova-storage` 13 block tests; checked geometry, capacity, bounds, alignment and buffer rules; ATA reads go through `BlockReader`; no writes or filesystem                                 |
| Read-only GPT validation               | Implemented, host-tested, QEMU-verified | Protective MBR, primary and backup headers, header and entry-array CRC32, usable ranges, overlaps, duplicate GUIDs and UTF-16LE names; entries have private fields and only the parser builds them; 43 GPT tests; both copy read failures preserved; no partial table published |
| Bounded read-only partition view       | Implemented, host-tested, QEMU-verified | One constructor takes a parser-produced entry; relative-to-absolute LBA translation with checked arithmetic; request bounds, alignment and transfer limit inherited; recorded-LBA proof that no read leaves the partition; 21 partition tests; QEMU reads `NOVA-DATA` and matches the image payload |
| Generic bounded read-only range        | Implemented, host-tested, QEMU-verified | `nova_storage::range::BlockRange` accepts any bounded device range, including LBA 0 and LBA 2; it makes no GPT claim and cannot become a partition view; 12 range tests; QEMU reads LBA 2 through it and prints a marker that names the metadata |
| Read-only FAT volume validation        | Implemented, host-tested, QEMU-verified | `nova_storage::fat` validates FAT12, FAT16 and FAT32 metadata through a partition view: variant thresholds, BPB, checked geometry, FAT capacity, FAT32 extended fields, FSInfo and backup boot sector; 67 FAT tests; QEMU validates all three variants with expected geometry; no mount, directory, file or write |
| Read-only FAT table and chains         | Implemented, host-tested, QEMU-verified, CI-verified | `nova_filesystem::fat` decodes packed FAT12 entries, FAT16 and low-28-bit FAT32 entries, selects copy 0 or the validated active FAT32 copy deterministically, and bounds every chain by the data-cluster count; 23 host tests; QEMU checks table/entry/chain output for all three variants; no mount, directory, file or write |

## What does not exist

NOVA OS is not yet a usable general-purpose operating system. It has no
general-purpose kernel allocator, general driver model, IOMMU, writable storage
stack, partition-mount layer, directory reader, file access, network stack or
desktop environment. The GPT parser validates a table, the partition view reads
its blocks, the FAT validator checks volume metadata and the filesystem layer
reads FAT entries and chains; none mounts a partition or reads a directory or
file. There is no ACPI
namespace and no GPU driver. The read-only block reader, ATA path, GPT parser,
partition view and FAT validator are bounded QEMU demonstrations, not general
device support. The framebuffer is firmware-provided.

User-process support is a tested foundation, not a POSIX environment. There is
no dynamic linker, libc, shell, process-creation syscall, signal, thread,
demand paging, copy-on-write or concurrent multitasking. User processes run
sequentially. A fault from ring 3 is contained only when a loaded process is
active; a kernel fault remains fatal. KPTI is not implemented, so the kernel is
mapped in every user address space.

A directory, a crate or a design document is not evidence that a subsystem
works. Capability labels used by this project are **implemented**,
**unit-tested**, **build-verified**, **QEMU-verified**, **tested on physical
hardware** and **planned**.

## Documentation

Start at the [documentation index](documentation/README.md). These are the
documents to use now:

| Document                                                                            | Read it for                                                                 |
| ----------------------------------------------------------------------------------- | --------------------------------------------------------------------------- |
| [PROJECT-STATUS.md](PROJECT-STATUS.md)                                              | Current evidence, limits and recent milestones                              |
| [ROADMAP.md](ROADMAP.md)                                                            | Detailed milestones, dependencies and exit criteria                         |
| [CHANGELOG.md](CHANGELOG.md)                                                        | The latest rolling update                                                   |
| [MASTER-ARCHITECTURE-AND-ROADMAP](documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md) | Operating model, phases, HAL and driver boundaries                          |
| [KERNEL-VIRTUAL-LAYOUT](documentation/memory/KERNEL-VIRTUAL-LAYOUT.md)              | Kernel address layout, protection boundaries and heap                       |
| [ACPI-MADT](documentation/interrupts/ACPI-MADT.md)                                  | ACPI table discovery and interrupt-controller topology                      |
| [PCI-ECAM](documentation/hardware/PCI-ECAM.md)                                      | PCI Express ECAM address math, mapping, reads and limits                    |
| [PCI-RESOURCES](documentation/hardware/PCI-RESOURCES.md)                            | BAR decoding, controlled sizing, resource claims and limits                 |
| [DEVICE-DRIVERS](documentation/hardware/DEVICE-DRIVERS.md)                          | Driver matching, MSI, constrained DMA and read-only ATA evidence            |
| [APIC-TIMER-IRQ](documentation/interrupts/APIC-TIMER-IRQ.md)                        | Local APIC timer and controlled I/O APIC routing                            |
| [IRQ-FRAMEWORK](documentation/interrupts/IRQ-FRAMEWORK.md)                          | General IRQ registration, dispatch rules and acknowledgement                |
| [SCHEDULER](documentation/scheduling/SCHEDULER.md)                                  | Timer calibration, scheduler policy and boot evidence                       |
| [CONTEXT-SWITCH](documentation/scheduling/CONTEXT-SWITCH.md)                        | Kernel context switch, first frame and two-task test                        |
| [PREEMPTION](documentation/scheduling/PREEMPTION.md)                                | Timer-driven task switches and the two-task preemption test                 |
| [SYSCALL-ENTRY](documentation/syscalls/SYSCALL-ENTRY.md)                            | `int 0x80` gate, ABI, call table, pointer rules and boot checks             |
| [USER-MODE](documentation/usermode/USER-MODE.md)                                    | Ring-3 segments, user pages, entry and exit                                 |
| [PROCESS-MODEL](documentation/processes/PROCESS-MODEL.md)                           | ELF64 loading, process lifecycle, address spaces, isolation and reclamation |
| [K4-COMPLETION-REPORT](documentation/reports/K4-COMPLETION-REPORT.md)               | K4.12 to K4.15 evidence, limits and formal close-out                        |
| [CI-REPAIR-REPORT](documentation/reports/CI-REPAIR-REPORT.md)                       | The six failing CI checks, their causes, the fixes and the marker manifest  |
| [PAT-APIC-MMIO](documentation/interrupts/PAT-APIC-MMIO.md)                          | PAT/UC mapping and APIC register reads                                      |
| [APIC-GROUNDWORK](documentation/interrupts/APIC-GROUNDWORK.md)                      | K4.2 APIC base validation record                                            |
| [BOOT-PLAN](documentation/boot/BOOT-PLAN.md)                                        | The Limine boot path and boot tests                                         |
| [TESTING-STRATEGY](documentation/testing/TESTING-STRATEGY.md)                       | Test levels, evidence and QEMU policy                                       |
| [DEVELOPMENT-WORKFLOW](documentation/development/DEVELOPMENT-WORKFLOW.md)           | Commands, review flow and host support                                      |
| [LINKER-SCRIPT](documentation/development/LINKER-SCRIPT.md)                         | Linker script location, build wiring and layout contract                    |
| [PROJECT-DECISIONS](documentation/development/NOVA-OS-PROJECT-DECISIONS.md)         | Settled decisions and open questions                                        |
| [FUTURE-DIRECTIONS](documentation/FUTURE-DIRECTIONS.md)                             | Format levels, compatibility and ports                                      |
| [HARDWARE](documentation/hardware/HARDWARE.md)                                      | Hardware matrix, laptop record and driver order                             |
| [STORAGE-ARCHITECTURE](documentation/storage/STORAGE-ARCHITECTURE.md)               | Storage layers and capacity reporting                                       |
| [BLOCK-DEVICE](documentation/storage/BLOCK-DEVICE.md)                               | Read-only block API, errors, ATA integration and tests                      |
| [GPT](documentation/storage/GPT.md)                                                 | Read-only GPT validation, recovery policy, CRC, tests, limits and QEMU evidence |
| [PARTITION-VIEW](documentation/storage/PARTITION-VIEW.md)                          | Bounded read-only partition device, geometry, bounds, errors and QEMU evidence |
| [FAT-VALIDATION](documentation/storage/FAT-VALIDATION.md)                           | Read-only FAT12/FAT16/FAT32 metadata, FSInfo, backup boot sector and limits |
| [PHASE-3-CLOSEOUT](documentation/reports/PHASE-3-CLOSEOUT.md)                       | Phase 3 review findings, evidence and limits                                |
| [DESKTOP](documentation/desktop/DESKTOP.md)                                         | Desktop and application plans                                               |
| [SECURITY-BASELINE](documentation/security/SECURITY-BASELINE.md)                    | The security model                                                          |

The repository keeps one documentation index. Component guides are
[scripts/README.md](scripts/README.md),
[scripts/unix/README.md](scripts/unix/README.md),
[scripts/windows/README.md](scripts/windows/README.md) and
[core/README.md](core/README.md). [tools/README.md](tools/README.md) records
boot payload provenance.

## Languages

Only a language with tracked source files is listed. Markdown, README and
plain-text files are not counted, and `.gitattributes` exclusions keep
vendored files out. The block is generated by `sh scripts/unix/nova.sh languages`
(or `scripts\windows\nova.ps1 languages` on Windows) and checked by
`nova languages --check`.

<!-- languages:start -->

| Language                 | Files |     Bytes | Share of source bytes |
| ------------------------ | ----: | --------: | --------------------: |
| Rust                     |   102 | 1,454,462 |                 88.6% |
| PowerShell               |    11 |    39,577 |                  2.4% |
| Python                   |    13 |   140,671 |                  8.6% |
| Shell                    |    15 |     4,395 |                  0.3% |
| Linker Script            |     1 |     2,735 |                  0.2% |
| **All source languages** |   142 | 1,641,840 |                100.0% |

Only languages with tracked source files are listed. Markdown, README
and plain-text files are not counted, and neither are vendored files
marked `linguist-detectable=false` in `.gitattributes`.

Full page: [documentation/LANGUAGES.md](documentation/LANGUAGES.md).

<!-- languages:end -->

## Build and test

The development host is not the target. Every host builds the kernel for
`x86_64-unknown-none`.

| Host                             | Status                            |
| -------------------------------- | --------------------------------- |
| Windows 10 and 11                | Primary host                      |
| macOS on Apple silicon and Intel | Supported; host checks run in CI |
| Linux                            | Supported; host checks run in CI |
| FreeBSD                          | Shared tooling; advisory CI only  |

Required tools: Python 3.8 or newer (standard library only), Rust with `rustup`,
`xorriso` and QEMU with OVMF. The OVMF and Limine payloads are tracked in
`tools/`. Do not download replacements.

One implementation runs on every host:

| Task                    | Linux, Unix, and macOS             | Windows                                |
| ----------------------- | --------------------------------- | -------------------------------------- |
| Check the environment   | `sh scripts/unix/nova.sh env`             | `.\scripts\windows\nova.ps1 env`             |
| Check the workspace     | `sh scripts/unix/nova.sh check`           | `.\scripts\windows\nova.ps1 check`           |
| Run workspace tests     | `sh scripts/unix/nova.sh test`            | `.\scripts\windows\nova.ps1 test`            |
| Build the ISO           | `sh scripts/unix/nova.sh build`           | `.\scripts\windows\nova.ps1 build`           |
| Run the QEMU boot suite | `sh scripts/unix/nova.sh boot-test --all` | `.\scripts\windows\nova.ps1 boot-test --all` |
| Verify the repository   | `sh scripts/unix/nova.sh verify`          | `.\scripts\windows\nova.ps1 verify`          |
| Open the graphical VM   | `sh scripts/unix/nova.sh vm`              | `.\scripts\windows\nova.ps1 vm`              |

The build writes one consolidated ISO to
`build/candidate/nova-os-uefi-candidate.iso`, with a SHA-256 file and a JSON
manifest. It contains four independently compiled kernels and four Limine
menu entries:

| Menu entry                     | Kernel configuration | Purpose                                                                  |
| ------------------------------ | -------------------- | ------------------------------------------------------------------------ |
| `NOVA OS - Normal Candidate`   | No test feature      | Normal boot and the driver/DMA checks                                    |
| `NOVA OS - CPU Exception Test` | `exception-test`     | Runs `UD2` and the three IST stack gates                                 |
| `NOVA OS - Page-Fault Test`    | `page-fault-test`    | Reads one unmapped address and checks CR2 and the error code             |
| `NOVA OS - Block Device Test`  | `block-test`         | Reads and validates one disposable 40 MiB GPT disk and its FAT12/FAT16/FAT32 volumes through `nova-storage`; no writes |

The normal kernel contains no controlled-test, ATA, generic-storage, GPT,
partition or FAT code.
The build rejects a kernel with a test or storage marker in the wrong image. A default boot selects the
normal entry after the Limine timeout.

Use these commands:

```sh
sh scripts/unix/nova.sh build
sh scripts/unix/nova.sh boot-test --all
```

The suite boots all four required entries plus the existing driver and DMA
checks from the same ISO. Individual checks remain available for debugging:
`nova boot-test --exception-test`, `--page-fault-test`, `--driver-test`,
`--dma-test` and `--block-test`.

A failed build never replaces the previous candidate. The known-good ISO is
separate and is never written by a build or a boot test. Promotion requires a
matching candidate hash and passing evidence from `boot-test --all`:

```sh
sh scripts/unix/nova.sh promote-known-good
```

The promotion command first preserves the current known-good as
`build/known-good/nova-os-uefi-previous.iso`, verifies that copy, stages the
validated candidate, and verifies the promoted file. A failed promotion leaves
the previous known-good in place or restores it.

The local `build/` folder has two release folders and one test folder:

- `build/candidate/` holds the latest candidate ISO.
- `build/known-good/` holds the current known-good ISO and its previous copy.
- `build/tests/` holds older single-test images. The consolidated build does
  not write them.

## Repository layout

```text
.github/          Workflows and issue templates
crates/           Host-testable libraries (memory, cpu, graphics, ...)
kernel/           The freestanding x86-64 kernel
boot/             Limine configuration
tools/            Limine, OVMF and tool provenance
core/             Shared Python host tooling
scripts/          Platform launchers in unix/ and windows/
documentation/    Current technical documents
assets/           Distributable fonts, icons, sounds, themes, wallpapers,
                  branding and cursors (category scaffold)
media/            Screenshots, videos, diagrams and project media
                  (category scaffold)
third-party/      Third-party inventory and notices
```

## Verification and limits

The local gate is `nova check`, `nova test`, `nova verify`,
`nova languages --check`, the ISO build and the QEMU boot test. CI also runs
the host checks on Windows, Ubuntu and macOS, the normal and controlled boots
on Windows and Linux, and an advisory FreeBSD tooling check. The current local
suite has 795 tests, including 159 in `nova-storage` and 23 in
`nova-filesystem`. The FAT table/chain layer is CI-verified at `8a33bae`,
where GitHub Actions run `49395599140` passed all six jobs. The FAT metadata
baseline is `b4c73bc` with run `49385055055`, and the previous complete storage
baseline is `5de02ce` with run `49174625686`.

Current verified limits:

- QEMU only. Physical hardware was not validated.
- PCID is not reported in QEMU, so the `INVLPCID` path and the PCID refusal
  path are host-tested only.
- Real NMI, double-fault and machine-check delivery is not verified.
- The heap is a fixed 1 MiB bootstrap allocator with no lock and no `alloc`
  integration.
- User processes run sequentially on one processor. The scheduler and
  preemption tests use kernel tasks; no two user processes run at once.
- No KPTI, demand paging, copy-on-write, signals or filesystem loader.
- No physical-hardware validation. No SMP.

Do not report an unrun check as a pass.

## Target platform

- CPU architecture: x86-64. This is the only current target.
- Firmware: UEFI.
- Bootloader: Limine.
- Virtual test platform: QEMU with OVMF.
- Kernel direction: modular monolithic.
- Kernel implementation: Rust `no_std` where appropriate.
- Initial display: Limine-provided framebuffer through `nova-graphics`.
- Validation order: virtual machines first, physical hardware later.

Other CPU architectures are future ports, not compatibility claims. See
[FUTURE-DIRECTIONS](documentation/FUTURE-DIRECTIONS.md).

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) and the
[repository standards](documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md).
Run the smallest check that covers your change, and state what you could not
test.

## Security

Report a problem through GitHub private vulnerability reporting as described
in [SECURITY.md](SECURITY.md). Do not open a public issue.

## Licence

Software is licensed under GPL-3.0-or-later. Documentation is licensed under
CC BY 4.0. See [LICENSES.md](LICENSES.md) and [LICENSE](LICENSE).
