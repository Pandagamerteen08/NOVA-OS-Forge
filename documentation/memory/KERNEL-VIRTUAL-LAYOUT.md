# Kernel virtual layout, protection and heap (K3.4)

**Status:** Complete and QEMU-verified on 2026-12-12; heap locking and
process-space sharing updated 2026-12-15.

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
process has a private low-half chain below it. The last four pages hold a
16 KiB non-executable stack; the rest is mapped only for loaded ELF segments.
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
- Workspace tests at K3.4: 367 passed, 0 failed. The current `nova-memory`
  crate has 251 passing host tests, including the original heap tests and the
  new marker-bitmap, size-mismatch and range-overflow tests.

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
