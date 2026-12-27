# Kernel virtual layout, protection and heap (K3.4)

**Status:** Complete and QEMU-verified on 2026-12-12; heap locking and
process-space sharing updated 2026-12-15. Corrected memory budget and
service-specific stack accounting added 2026-12-17.

NOVA now gives each part of its kernel image its own page permissions, maps a
fixed heap window with guard pages, and runs a bootstrap heap on those pages.
This work builds on the NOVA-owned page tables from K3.3.

## Layout

The linker script exports these boundaries:

| Symbol | Meaning |
| --- | --- |
| `__kernel_start` | First byte of the kernel image |
| `__text_start` | Start of `.text` |
| `__rodata_start` | Start of `.rodata` |
| `__data_start` | Start of `.data` |
| `__bss_start` | Start of `.bss` |
| `__kernel_end` | End of the page-aligned `.bss` |

The sections start in that order. A region ends where the next section starts,
so alignment padding between sections belongs to the earlier region. The kernel
rejects a layout with an unaligned boundary, an empty region, a boundary out of
order, a non-canonical address, or a heap that overlaps the image.

### Address map

| Range | Contents | Policy |
| --- | --- | --- |
| `0xffffffff80000000` and up | Kernel image: boot requests, text, rodata, data, bss | Per section |
| `0xffff900000000000` to `+1 MiB` | Kernel heap | Read/write, no execute |
| `0xffff8ffffffff000` | Low heap guard page | Unmapped |
| `0xffff900000100000` | High heap guard page | Unmapped |
| `0xffffa00000000000` to `+33 pages` | APIC MMIO window | Read/write, no execute, PAT entry 4 uncacheable |
| `0xffff9ffffffff000` | Low APIC guard page | Unmapped |
| `0xffffa00000021000` | High APIC guard page | Unmapped |
| Limine HHDM (`0xffff800000000000` in QEMU) | Direct map of physical memory | Limine policy, unchanged |
| `0x0000_0060_0000_0000` to `+64 MiB` | User process window (not kernel) | Process-private leaves; kernel entries shared |

The heap base is fixed, canonical and far above the kernel image and the HHDM.
The heap window is one 1 MiB region: 256 4 KiB pages.

### User process window

K4.12 to K4.15 add a 64 MiB user window at `0x0000_0060_0000_0000`. Each
process has a private low-half chain below it. By default the last four pages
hold a 16 KiB non-executable stack; the rest is mapped only for loaded ELF
segments. The kernel-only spawn path may request a larger stack for a trusted
service; the storage service uses 8 pages (32 KiB) because its nested GPT/FAT
parsers keep up to two 4 KiB sector buffers live. The stack top stays fixed at
`0x0000_0060_0400_0000`, the extra pages are ordinary tracked user frames, and
they are released by the normal process teardown path.
The root copies the kernel, HHDM and APIC MMIO root entries, so the kernel image
stays supervisor-only and reachable after a CR3 switch and a timer interrupt can
send an APIC EOI while ring 3 is active. `AddressSpace::verify` checks all three
shared entries. Process teardown releases the private data and table frames and
never the shared kernel frames. See [PROCESS-MODEL](../processes/PROCESS-MODEL.md)
and [CONCURRENT-USER-PREEMPTION](../scheduling/CONCURRENT-USER-PREEMPTION.md).

K4.3 adds the APIC window above the heap. Its first page is the local APIC.
The next pages hold up to 32 I/O APICs in MADT order. All pages use PAT entry
4 after early boot programs it as uncacheable. See
[PAT-APIC-MMIO](../interrupts/PAT-APIC-MMIO.md).

## Protection boundaries

| Region | Permissions | x86-64 effect |
| --- | --- | --- |
| Boot requests | Read/write, no execute | Writable, NX |
| Text | Read/execute | Not writable, executable |
| Read-only data | Read-only | Not writable, NX |
| Data and bss | Read/write, no execute | Writable, NX |
| Heap | Read/write, no execute | Writable, NX |
| Guard pages | Not present | Any access faults |

K3.3 cloned the kernel image with 4 KiB leaves, so each page can change without
changing its neighbours. The installer refuses to continue if a page is not
mapped with a 4 KiB leaf.

The order is:

1. Build the owned tree and clone the kernel and HHDM root entries.
2. Validate the linker layout.
3. Set every kernel image page to its region policy.
4. Translate each region start in the new tree and compare permissions.
5. Allocate and zero 256 frames, then map the heap window.
6. Confirm both heap guard pages do not translate.
7. Map and verify the APIC windows and their guard pages (K4.3).
8. Load CR3.

The tree is not active during these changes, so no TLB invalidation is needed.
Protection is enforced by page-table permissions, not by convention. The checks
use the K3.2 walker; the kernel does not write to a read-only page to provoke a
fault.

## Heap

The heap is a small bootstrap allocator, not a general-purpose kernel
allocator:

- 1 MiB window, 64-byte blocks, 16,384 blocks.
- A 2,048-byte bitmap holds the block state; first-fit allocation.
- Requested alignment must be a power of two and at most 64 bytes.
- Allocation stores no header. The caller passes the original size when it
  releases a block, and a release fails if any block in the run is not
  allocated.
- It does not use the Rust `alloc` crate. Every kernel access now goes through
  an interrupt-safe `HeapGuard`: save flags, clear `IF`, take an atomic spin
  lock, use the heap only inside a closure, release the lock, restore flags. No
  `&'static mut` reference can escape the guard.
- Initialization is one-shot; a second call fails. The allocator markers now
  use bitmaps with explicit `SizeMismatch` and `RangeOverflow` errors; see
  [KERNEL-HEAP.md](KERNEL-HEAP.md).
- The guard protects one processor only. There is no SMP lock protocol or test.

The frame allocator supplies 256 frames. The kernel zeroes each frame through
the HHDM, maps it into the heap window, and then initializes the heap. The boot
self-test allocates three blocks with different sizes, writes and reads back a
pattern in each, releases them, checks that the free count is restored, and
checks that the next allocation reuses the first free run.

## Corrected memory budget (IPC and file-access milestone, 2026-12-17)

This section records the reconciled budget from the current source, the normal
candidate kernel ELF and the recorded normal-boot QEMU statistics. It replaces
any earlier estimate that added the embedded ELF images or the 1 MiB heap on
top of the kernel image a second time.

### Measurement sources and definitions

- **Managed physical frames:** `115,058` 4 KiB frames = `471,277,568` bytes
  (449 MiB), 11 usable regions. Frame 0 is permanently reserved, so the boot
  message reports `115,057` available frames after initialization.
- **Kernel image (historical measurement):** the page-rounded static ELF image
  measured from the earlier four-kernel staging path
  `build/testing/iso-root/boot/limine/nova-kernel-normal` and confirmed by
  the boot layout output. It occupied `1,060` pages = `4,341,760` bytes
  (4.14 MiB). The current production image is
  `/boot/limine/nova-kernel`; the stabilization adds the startup app and
  removes the probe from production `.rodata`, so these page counts are
  historical and are not re-derived here. Limine places the kernel image
  outside the allocator's usable pool, so it is not part of the 280-frame
  allocator baseline.
- **Reserved virtual address space is not physical usage.** The 64 MiB user
  window, 1 MiB heap window and APIC windows are reserved virtual ranges. Only
  the mapped leaf frames and their page tables are committed physical frames.
- **Measured vs estimated:** section sizes, symbol sizes, process page counts,
  the 280-frame baseline and the 398-frame steady total are measured (ELF
  tooling and QEMU serial output). The worst-case configured total is an
  arithmetic upper bound from configured limits; future service allocations
  are unmeasured.

### Kernel image pages (measured once)

| Region | ELF section bytes | Rounded pages | Rounded bytes | Notes |
| --- | ---: | ---: | ---: | --- |
| Text | 784,230 | 192 | 786,432 | Kernel code |
| Rodata | 448,779 | 110 | 450,560 | Contains the embedded ELF file bytes below |
| Boot data | 312 | 1 | 4,096 | Limine request records |
| Data + BSS | 3,097,080 | 757 | 3,100,672 | `.data` 4,600 + `.bss` 3,092,480 bytes |
| **Total** | **4,330,401** | **1,060** | **4,341,760** | Page rounding adds 11,359 bytes |

Large items inside the measured 757 data/BSS pages include the 2 MiB frame
bitmap (`FRAME_BITMAP` = 2,097,152 bytes), static kernel and exception stacks
(4 x 32 KiB + 3 x 16 KiB scheduler stacks + 2 x 16 KiB user-scheduler
idle/launch stacks = 208 KiB), embedded kernel test image arrays
(`26 x 16,392` bytes plus the 16 KiB spawn buffer), the 64 KiB present-pixel
buffer and copied ACPI static buffers (3 x 64 KiB + 4 KiB). These are inside
the 757 pages and must not be counted as additional frames.

### Embedded ELF bytes and the 56-frame question

The normal kernel embeds eight user-space ELF files with `include_bytes!`
inside `.rodata`:

| Embedded file | File bytes | Loaded image pages | Stack pages | Total user frames + table frames |
| --- | ---: | ---: | ---: | ---: |
| `supervisor.elf` | 8,984 | 2 | 4 | 6 + 5 = 11 |
| `storage_service.elf` | 91,192 | 29 | 8 | 37 + 5 = 42 |
| `storage_probe.elf` | 23,440 | 5 | 4 | 9 + 5 = 14 |
| `terminal.elf` | 138,328 | 56 | 4 | 60 + 5 = 65 |
| `terminal_exit_test.elf` | 24,928 | Test-only | 4 | Measured transient at test time |
| `terminal_fault_test.elf` | 12,640 | Test-only | 4 | Measured transient at test time |
| `security_probe.elf` | 12,728 | Test-only | 4 | Measured transient at test time |
| `survivor_probe.elf` | 8,592 | Test-only | 4 | Measured transient at test time |
| **Total embedded file bytes** | **320,832** | | | |

The 320,832 embedded file bytes are **inside** the measured 110 rodata pages
(71.5% of the 448,779-byte rodata payload). A separate 56-frame (229,376-byte)
allowance for the embedded image bytes is therefore a double count and is
removed from the budget. The 56 number is still meaningful for exactly one
other thing: the loaded Terminal process maps 56 image pages (plus 4 stack
pages) from its embedded bytes. Those loaded pages are separate user data
frames allocated at process creation, not a second kernel copy, and are counted
once under the Terminal's 60 user frames. The storage service, startup
overlay, supervisor (and probe in its isolated diagnostic) image pages are
counted the same way in the process table below; the table records the earlier
ordinary-probe milestone before the 2026-12-17 stabilization.

### Kernel dynamic baseline (measured 280 frames)

The serial baseline `Frames before processes: 280` decomposes exactly as:

| Item | Frames | Bytes | Accounting |
| --- | ---: | ---: | --- |
| Reserved physical page zero | 1 | 4,096 | Always allocated; `available = total - 1` at init |
| Kernel heap data | 256 | 1,048,576 | 1 MiB heap mapped at boot; separate from `.bss` |
| Active kernel page tables | 21 | 86,016 | Active switch-owned root/subtrees/tables |
| Bootstrap user-window test pages | 2 | 8,192 | `USER_PAGES` test mapping retained during boot |
| **Baseline total** | **280** | **1,146,880** | Matches boot baseline |

The 1 MiB heap is **not** included in the measured kernel image data/BSS:
`.bss` contains only the small `HEAP` allocator object (`0x1818` = 6,168
bytes) and the frame bitmap; the 256 heap data frames are allocated separately
in the page-table switch. The active kernel page-table count includes the
root, cloned kernel and HHDM subtrees, heap mapping tables, bootstrap user
window tables and APIC MMIO tables.

New kernel static metadata is included once in the image pages above and adds
no heap or frame allocation:

| Symbol | Bytes | Location |
| --- | ---: | --- |
| `capability::HANDLES` (4 processes x 32 slots) | 3,104 | `.bss` |
| `ipc::ENDPOINTS` (8 endpoints) | 1,280 | `.data` |
| `ipc::REPLIES` (8 one-shot replies) | 320 | `.bss` |
| `service::BLOCK_READ_SCRATCH` | 4,096 | `.bss` |
| `drivers::ata::CACHED_DISK` | 64 | `.data` |
| Embedded ELF bytes (8 files) | 320,832 | `.rodata` (part of 110 pages) |

The trusted storage service allocates no heap. Its state includes `MOUNTS`
for up to 5 volumes, 12 open-file slots, 8 open-directory slots, 128 partition
outcomes, 5 tombstones, an 8,192-byte request buffer and the partition list;
its old 64-entry directory cache is removed because directory pages stream
through stack reply records. Current measured `storage_service.elf` sections
and the sampled stack high-water are recorded in
[STORAGE-ARCHITECTURE](../storage/STORAGE-ARCHITECTURE.md#88-verification-and-memory-budget);
the current explicit stack is 20 pages (80 KiB). The earlier 29-page/8-stack
figures in the measurement table above are historical. Process page-table
frames are separate: 5 frames per measured process (root plus subtrees for the
loaded segments and stack).

### Process and steady-service accounting (measured)

> **Historical measurement note (2026-12-17 stabilization):** this table
> records the earlier milestone in which ordinary boot ran the storage probe.
> Production boot now never launches the probe; the ring-3 startup overlay runs
> during service bring-up and exits cleanly before Terminal, and the probe runs
> only in the isolated `storage_probe` diagnostic test with its disposable
> disk. Current steady-state frame counts differ from this historical table and
> are not re-derived here.

| Live process | User frames (image + stack) | User frames | Table frames | Total frames |
| --- | --- | ---: | ---: | ---: |
| Supervisor (PID 59) | 2 + 4 | 6 | 5 | 11 |
| Trusted storage service (PID 60) | 29 + 8 | 37 | 5 | 42 |
| Ordinary storage probe (PID 61) | 5 + 4 | 9 | 5 | 14 |
| Native Terminal (PID 62) | 56 + 4 | 60 | 5 | 65 |

In this historical table the probe ran and was reaped before the Terminal
started; production boot now never launches it. The service-startup peak was
`280 + 11 + 42 + 14 = 347` frames; the recorded normal steady state was
`280 + 11 + 42 + 65 = 398` frames. The Terminal `memory` command reports
`398 allocated, 114660 available` and `1,630,208` allocated bytes, matching
the calculation exactly. The largest observed transient during the normal boot
self-tests is 412 frames (baseline 280 plus the 132 frames of the rejected
oversized-image process). Total steady physical footprint, including the
image outside the managed pool, is `1,060 + 398 = 1,458` frames = `5,971,968`
bytes (5.70 MiB).

### Configurations and headroom

| Configuration | Allocator frames | With kernel image | Managed-pool headroom |
| --- | ---: | ---: | ---: |
| Minimum viable for this milestone | 280 baseline + 67 (supervisor+storage+probe) = 347 | 1,407 frames / 5,763,072 B (5.50 MiB) | 114,711 frames / 469,856,256 B |
| Current expected normal steady state | 398 | 1,458 frames / 5,971,968 B (5.70 MiB) | 114,660 frames / 469,647,360 B |
| Worst-case configured (4 processes x 128 user + 40 table frames) | 280 + 672 = 952 | 2,012 frames / 8,241,152 B (7.86 MiB) | 114,106 frames / 467,378,176 B |

- **Current configuration:** existing limits are unchanged: 4 process slots,
  8 tasks, 128 user frames and 40 table frames per space, 4-page (16 KiB)
  default stack, 1 MiB heap, 512 KiB kernel-service image cap and 16 KiB
  `SYS_SPAWN` cap. New bounded limits are 32 handles per process, 8 endpoints,
  8 replies, 8,192-byte IPC payloads, 4 transfer handles, 4 KiB block scratch,
  5 storage volumes, 128 partition outcomes, 12 open files, 8 open
  directories, no static directory cache, 128-byte paths, 256-byte legacy read
  chunks and 4 KiB protocol-v2 read/write chunks.
- **Minimum viable configuration:** the existing process/task/frame/table/
  heap/loader limits already cover the milestone. The only numerical stack
  change is the trusted storage service's 8-page stack: the default 16 KiB
  stack faulted at `0x6003ffbfe0` during nested GPT/FAT parsing with live
  4 KiB sector buffers, and 32 KiB leaves measured headroom while using 42 of
  the 128 allowed frames. Ordinary processes keep 4 pages. Three live
  processes fit in four process slots; three tasks fit in eight. No process,
  task, frame, table, heap or loader limit was increased.
- **Recommended configuration:** keep the current measured limits and the
  service-specific stack exception. Worst-case configured usage leaves
  `114,106` managed frames (445.7 MiB) free, so larger limits are not
  justified by this milestone.

### Assumptions and unmeasured values

- QEMU supplies 512 MiB of guest RAM, of which Limine exposes 449 MiB
  (`471,277,568` bytes) as managed usable frames. The remaining ~62.6 MiB
  contains firmware, bootloader structures and page tables, the 4.14 MiB kernel
  image, framebuffer and MMIO holes; only the kernel image is measured here and
  the rest is not itemized by the kernel.
- Heap block metadata (`2,048`-byte bitmap inside the `HEAP` object) is inside
  `.bss`; the heap's 256 data frames are counted once in the baseline. The
  kernel heap used `0` bytes at the normal steady-state memory query.
- Allocator failure reserve is implicit in the frame count: allocation returns
  `OutOfMemory` when the managed pool is exhausted. Process caps fail closed
  at 128 user frames and 40 table frames; there is no swap or overcommit.
- Measured per-process table frames are 5 for the current service images;
  the worst-case configuration uses the configured 40-frame cap, not the
  measured 5, so it is an upper bound.
- Test-only embedded images and kernel test fixture buffers are part of the
  static image and BSS measurement. They are released as process frames when
  their tests finish, returning to the 280-frame baseline.

## Evidence

K3.4 close-out QEMU boot on 2026-12-12:

```text
[MEMORY] Kernel layout validated: 6 regions.
[MEMORY] Kernel text protected: 53 pages.
[MEMORY] Kernel rodata protected: 10 pages.
[MEMORY] Kernel boot data protected: 1 pages.
[MEMORY] Kernel data protected: 553 pages.
[MEMORY] Heap mapped: 256 pages at 0xffff900000000000.
[MEMORY] Heap guard pages are unmapped.
[MEMORY] Heap initialized: 1048576 bytes.
[MEMORY] Heap self-test passed: 1048576 bytes free.
```

- The K3.4 image had 617 pages, all protected individually.
- The K3.4 CR3 switch owned 14 page-table frames: 11 for the clone and 3 for
  the heap mapping.
- CR3 became `0x162000`; the kernel stayed alive, PCI found 5 devices, and the
  framebuffer rendered.
- The K4.4 normal boot has 667 image leaves: 68 text, 13 rodata, 1 boot data
  and 585 data. It owns 17 switch frames after the APIC window is added. These
  are current values, not a replacement for the K3.4 record.
- Workspace tests at K3.4: 367 passed, 0 failed. At the K3.4 pass,
  `nova-memory` had 251 passing host tests, including the original heap tests
  and the new marker-bitmap, size-mismatch and range-overflow tests (the crate
  has grown since; run `cargo test -p nova-memory` for the current count).

## Limits

- Kernel permissions are verified by translation; a deliberate write to
  read-only kernel text would halt and was not attempted. K4.15 does provoke
  real ring-3 protection faults on user code, data and stacks.
- The heap is fixed at 1 MiB. Growing it needs new mapping work.
- The heap needs the original size on free and has no `alloc` integration. The
  kernel wrapper exposes `initialize`, `self_test` and `stats()`; `stats()` feeds
  aggregate heap totals to `SYS_MEMORY_INFO`, and no general kernel allocation
  consumer exists yet.
- Guard pages exist around the heap only. Kernel stacks are not guarded.
- The heap guard is single-core only; there is no SMP policy or inter-processor
  test.
- User address spaces exist. Demand paging, copy-on-write, stack growth and
  kernel page-fault recovery remain later work.
- Physical hardware was not tested.

## Code

- `crates/memory/src/paging/layout.rs`: layout model, permissions and 11 host
  tests.
- `crates/memory/src/heap.rs`: block heap and 9 host tests.
- `kernel/src/arch/x86_64/paging/layout.rs`: linker symbols, page protection,
  heap mapping and checks.
- `kernel/src/heap.rs`: interrupt-safe `HeapGuard`, closure access, heap
  initialization and boot self-test. See [KERNEL-HEAP.md](KERNEL-HEAP.md).
- `kernel/linker.ld`: section boundary symbols and page-aligned bss end. See
  [LINKER-SCRIPT](../development/LINKER-SCRIPT.md) for its Git visibility and
  build wiring.

[Back to top](#kernel-virtual-layout-protection-and-heap-k34)
