# Kernel Heap and Allocator Safety

**Status:** The fixed 1 MiB bootstrap heap is implemented, host-tested and
QEMU-verified. The 1 MiB heap is 256 separately allocated and mapped data
frames; the kernel image `.bss` holds only the allocator object and its
2,048-byte bitmap. The corrected accounting is in
[KERNEL-VIRTUAL-LAYOUT.md](KERNEL-VIRTUAL-LAYOUT.md). The kernel access path now uses an interrupt-safe atomic lock
guard and closure-scoped access. Aggregate heap totals are exposed through the
read-only `SYS_MEMORY_INFO` call (ABI `0x0410`), with an availability flag that
distinguishes unavailable statistics from a real zero. This is still a
bootstrap allocator, not a general-purpose kernel allocator.

[![NOVA OS kernel: Rust no_std](../../assets/badges/static/kernel-rust.svg)](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
[![NOVA OS validation status](../../assets/badges/generated/validation-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)

![Conceptual memory information flow from the frame allocator and kernel heap to the MemoryInfo record and Terminal memory command](../../media/diagrams/memory/memory-info-flow.svg)

*Conceptual diagram of the read-only memory information path added in ABI `0x0410`. It shows aggregate `FrameAllocator` counts and locked kernel heap totals copied through `SYS_MEMORY_INFO` (14); availability flags distinguish unavailable heap statistics from a real zero. It is conceptual, not a runtime capture.*

## 1. Allocator (`nova-memory`)

`nova_memory::heap::BlockHeap` is a bitmap allocator over a fixed
`HEAP_BASE`/`HEAP_BYTES` window mapped by the kernel layout code:

- 1 MiB window, 64-byte blocks, 16,384 blocks.
- 2,048-byte bitmap, first-fit allocation, power-of-two alignment up to 64
  bytes.
- No header per allocation; the caller supplies the original size when it
  releases a block.
- No `alloc` crate integration and no growth.
- `HeapError` distinguishes invalid geometry, size/alignment errors, out of
  memory and invalid frees.

The allocation markers now include bitmaps with explicit `SizeMismatch` and
`RangeOverflow` checks so a wrong free size or an overflowing range is rejected
rather than corrupting neighbor state. `crates/memory/src/tests.rs` covers the
normal allocator behavior plus marker-bitmap mismatch and overflow cases,
repeated allocation/free cycles and reuse.

## 2. Kernel wrapper (`kernel/src/heap.rs`)

The kernel owns one `HeapCell` and guards every access with:

1. Save `RFLAGS` and clear `IF` (`cli`).
2. Take an `AtomicBool` spin lock with acquire/release ordering.
3. Check `HEAP_READY` while holding the lock.
4. Expose the mutable `BlockHeap` only to a closure whose reference cannot
   escape the guard.
5. Release the lock before restoring the original interrupt flag.

Consequences:

- An interrupt handler that uses the heap cannot re-enter the allocator on the
  same processor or observe a partially updated bitmap.
- No `&'static mut` reference to the heap is handed out; aliasing is prevented
  by the guard lifetime.
- A second `initialize()` after a successful initialization returns an error
  instead of replacing the live allocator.
- A failed initialization leaves the heap uninitialized; `with_heap` returns
  `None` and no reference is exposed.

The wrapper's public surface is `initialize()`, `self_test()` and `stats()`.
`stats()` takes the same interrupt-safe guard and returns aggregate
`total_bytes`, `used_bytes` and `free_bytes` values, or `None` before
initialization. The kernel still has no general `alloc` integration or public
allocation consumer; the block-test and boot self-test use the closure
internally to allocate, write, read back, free and verify reuse.

### 2.1 Read-only memory information

`SYS_MEMORY_INFO` (14) copies one fixed 104-byte `MemoryInfo` record to any
active ring-3 caller after exact-length, running-process and writable user-range
validation. It combines aggregate `FrameAllocator` totals (total, allocated and
available frames, region count and 4096-byte page size, with checked byte
multiplication) and `heap::stats()` totals (`total_bytes`, `used_bytes`,
`free_bytes`). The record has separate `FRAMES` and `HEAP` availability flags.
When the heap is not initialized, the heap fields are zero and the `HEAP` flag
is clear, so the Terminal prints `Kernel heap: unavailable` instead of `0`.
Physical addresses, frame bitmap contents, region metadata, heap contents and
kernel pointers are never exposed. An unavailable frame allocator returns
`ERROR_STATE` rather than fabricated counts.

## 3. Evidence

Normal QEMU boot prints:

```text
[MEMORY] Heap initialized: 1048576 bytes.
[MEMORY] Heap self-test passed: 1048576 bytes free.
```

The pre-final 2026-12-15/16 Windows host `cargo test -p nova-memory` excerpt
was removed from the working tree under the visual-only media policy; its
history remains in Git. It is historical host evidence, not QEMU,
physical-hardware or current-candidate evidence. It showed selected passing
failure-injection tests (allocator failure injection and page-table cleanup
retries) and ended with `311 passed; 0 failed`; current test counts are
validated by the repository test suite.

- Host memory tests cover heap marker validation, failure paths, allocator
  capacity, tracked-frame release retry and page-table cleanup retry.
- Host, freestanding and kernel Clippy with `-D warnings` pass with the
  interrupt-safe guard.
- QEMU normal boot passes with the locked wrapper in place and exercises the
  `memory` Terminal command through `SYS_MEMORY_INFO`.

## 4. Limits

- Fixed 1 MiB window; growing it needs new mapping work.
- Caller must pass the original size on free.
- Single bootstrap processor only. The lock and interrupt guard protect the
  local processor; there is no SMP policy or inter-processor synchronization
  test.
- No `alloc` crate integration, no allocation failure recovery beyond
  returning explicit errors, and no general heap caller outside the wrapper's
  internal self-test.
- Guard pages surround the heap window, but kernel stacks are not guarded.
- The read-only memory information interface exposes only aggregate frame and
  heap counts. There is no per-process memory accounting, no physical-address
  exposure and no heap internals in the record.
- Physical hardware was not tested.

## 5. Code

- `crates/memory/src/heap.rs`: `BlockHeap`, marker bitmaps and error types.
- `crates/memory/src/tests.rs`: allocator and marker failure tests.
- `kernel/src/heap.rs`: interrupt-safe `HeapGuard`, closure access,
  initialization, self-test and aggregate `stats()`.
- `kernel/src/process.rs`: aggregate `frame_stats()` for the read-only memory
  record.
- `kernel/src/arch/x86_64/syscall.rs`: `SYS_MEMORY_INFO` (14) validation and
  copy path.
- `crates/syscall/src/lib.rs`: `MemoryInfo` layout and availability flags.
- `kernel/src/arch/x86_64/paging/layout.rs`: heap mapping and guard pages.

[Back to top](#kernel-heap-and-allocator-safety)
