# Kernel Heap and Allocator Safety

**Status:** The fixed 1 MiB bootstrap heap is implemented, host-tested and
QEMU-verified. The kernel access path now uses an interrupt-safe atomic lock
guard and closure-scoped access. This is still a bootstrap allocator, not a
general-purpose kernel allocator.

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

The wrapper's public surface is `initialize()` and `self_test()`. The kernel
still has no general `alloc` integration or public allocation consumer; the
block-test and boot self-test use the closure internally to allocate, write,
read back, free and verify reuse.

## 3. Evidence

Normal QEMU boot prints:

```text
[MEMORY] Heap initialized: 1048576 bytes.
[MEMORY] Heap self-test passed: 1048576 bytes free.
```

- `cargo test -p nova-memory`: 251 passed, including the new heap marker and
  failure-path tests.
- Host, freestanding and kernel Clippy with `-D warnings` pass with the
  interrupt-safe guard.
- QEMU normal boot passes with the locked wrapper in place.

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
- Physical hardware was not tested.

## 5. Code

- `crates/memory/src/heap.rs`: `BlockHeap`, marker bitmaps and error types.
- `crates/memory/src/tests.rs`: allocator and marker failure tests.
- `kernel/src/heap.rs`: interrupt-safe `HeapGuard`, closure access,
  initialization and self-test.
- `kernel/src/arch/x86_64/paging/layout.rs`: heap mapping and guard pages.

[Back to top](#kernel-heap-and-allocator-safety)
