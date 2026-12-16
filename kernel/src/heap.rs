//! Kernel bootstrap heap.
//!
//! The heap uses the fixed 1 MiB virtual window that the layout module maps.
//! It is a bitmap allocator with 64-byte blocks and no `alloc` crate
//! integration and no growth. Every access goes through one private guard.
//!
//! The guard disables maskable interrupts on the local processor before it
//! takes an atomic spin lock. An interrupt handler that uses the heap cannot
//! re-enter the allocator on the same processor and cannot observe a partially
//! updated bitmap. The lock never hands out an `&'static mut` reference to the
//! heap; the mutable reference is tied to the guard lifetime and cannot escape
//! the closure.
//!
//! This design is validated on one processor only. The interrupt save and
//! restore affects the local processor and there is no inter-processor
//! synchronization policy or SMP test. The first-generation kernel must not use
//! this heap from another processor without a documented SMP review.

use core::arch::asm;
use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};

use nova_memory::heap::BlockHeap;
use nova_memory::paging::layout::{HEAP_BASE, HEAP_BYTES};

/// The single kernel heap. Access is serialized by `HEAP_LOCK`.
struct HeapCell(UnsafeCell<MaybeUninit<BlockHeap>>);

// Safety: every access to the cell happens while `HEAP_LOCK` is held, and the
// lock is always taken after maskable interrupts are disabled on the current
// processor. No reference to the heap can outlive its guard.
unsafe impl Sync for HeapCell {}

/// Static storage for the kernel heap.
static HEAP: HeapCell = HeapCell(UnsafeCell::new(MaybeUninit::uninit()));

/// Serializes access to `HEAP`.
static HEAP_LOCK: AtomicBool = AtomicBool::new(false);

/// True after `initialize` succeeded and released the lock.
static HEAP_READY: AtomicBool = AtomicBool::new(false);

/// Saves the local interrupt flag and disables maskable interrupts.
struct InterruptGuard {
    flags: u64,
}

impl InterruptGuard {
    /// Disables maskable interrupts and records their previous state.
    fn disable() -> Self {
        let flags: u64;

        // Safety: `pushfq`/`pop` preserve the stack depth and `cli` only
        // clears IF in the saved flags. The default asm options allow the
        // processor flags and stack memory to be used.
        unsafe {
            asm!(
                "pushfq",
                "pop {flags}",
                "cli",
                flags = out(reg) flags,
            );
        }

        Self { flags }
    }
}

impl Drop for InterruptGuard {
    fn drop(&mut self) {
        // Restore IF only when it was set before the guard was created, so a
        // nested guard never enables interrupts early.
        if self.flags & (1 << 9) != 0 {
            // Safety: restoring the saved IF state is the inverse of `cli`.
            unsafe {
                asm!("sti", options(nostack));
            }
        }
    }
}

/// Holds the heap lock with interrupts disabled.
struct HeapGuard {
    _interrupts: InterruptGuard,
}

impl HeapGuard {
    /// Takes the heap lock. Maskable interrupts are disabled first so an
    /// interrupt handler on this processor cannot deadlock on the spin lock.
    fn acquire() -> Self {
        let interrupts = InterruptGuard::disable();

        while HEAP_LOCK
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }

        Self {
            _interrupts: interrupts,
        }
    }

    /// Returns the heap when initialization has completed.
    ///
    /// The mutable reference is tied to the guard and cannot escape the
    /// caller's closure. `HEAP_READY` is checked while the lock is held, so a
    /// failed or repeated initialization cannot expose uninitialized storage.
    fn heap(&mut self) -> Option<&mut BlockHeap> {
        if !HEAP_READY.load(Ordering::Acquire) {
            return None;
        }

        // Safety: the heap is initialized, the lock is held, and interrupts
        // were disabled before the lock was taken. The returned reference
        // borrows `self`, so it cannot outlive the guard.
        Some(unsafe { (&mut *HEAP.0.get()).assume_init_mut() })
    }
}

impl Drop for HeapGuard {
    fn drop(&mut self) {
        // Release the lock before `_interrupts` restores IF. The fields drop
        // after this method returns, so no interrupt can arrive while the
        // lock is still held.
        HEAP_LOCK.store(false, Ordering::Release);
    }
}

/// Runs `operation` with exclusive access to the initialized heap.
///
/// Returns `None` when the heap has not been initialized. The closure gets a
/// mutable reference whose lifetime cannot escape the call.
fn with_heap<R>(operation: impl FnOnce(&mut BlockHeap) -> R) -> Option<R> {
    let mut guard = HeapGuard::acquire();
    let heap = guard.heap()?;
    Some(operation(heap))
}

/// Snapshot of kernel heap usage.
///
/// All values are byte counts reported by the locked `BlockHeap`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HeapStats {
    /// Total heap window size in bytes.
    pub total_bytes: u64,
    /// Allocated bytes, rounded to heap blocks.
    pub used_bytes: u64,
    /// Free bytes currently available.
    pub free_bytes: u64,
}

/// Returns heap statistics, or `None` before the heap is initialized.
///
/// The read takes the same interrupt-safe heap lock as allocation, so it never
/// observes a partially updated allocator state.
pub fn stats() -> Option<HeapStats> {
    with_heap(|heap| HeapStats {
        total_bytes: heap.bytes(),
        used_bytes: heap.used_bytes(),
        free_bytes: heap.free_bytes(),
    })
}

/// Initializes the heap over the mapped window.
///
/// A second call after successful initialization fails rather than replacing
/// the live allocator.
pub fn initialize() -> Result<(), &'static str> {
    let heap = BlockHeap::new(HEAP_BASE, HEAP_BYTES).map_err(|error| error.description())?;
    let guard = HeapGuard::acquire();

    if HEAP_READY.load(Ordering::Acquire) {
        return Err("the kernel heap is already initialized");
    }

    // Safety: the heap is not initialized yet, the lock is held with
    // interrupts disabled, and no reference to the storage exists.
    unsafe {
        (*HEAP.0.get()).write(heap);
    }

    HEAP_READY.store(true, Ordering::Release);
    drop(guard);

    unsafe {
        crate::serial::write_string("[MEMORY] Heap initialized: ");
        crate::write_number(HEAP_BYTES);
        crate::serial::write_line(" bytes.");
    }

    Ok(())
}

/// Writes one 64-bit value and reads it back.
///
/// # Safety
///
/// The address must be inside the mapped heap window and 8-byte aligned.
unsafe fn write_and_read(address: u64, value: u64) -> bool {
    // Safety: the caller guarantees a mapped, aligned address.
    unsafe {
        ptr::write_volatile(address as *mut u64, value);
        ptr::read_volatile(address as *const u64) == value
    }
}

/// Runs the allocation, write, free and reuse self-test.
fn run_self_test(heap: &mut BlockHeap) -> Result<u64, &'static str> {
    let free_before = heap.free_bytes();

    let first = heap.allocate(64, 8).map_err(|error| error.description())?;
    let second = heap
        .allocate(4096, 8)
        .map_err(|error| error.description())?;
    let third = heap.allocate(100, 8).map_err(|error| error.description())?;

    // Safety: the allocator returned addresses inside the mapped heap.
    if !unsafe {
        write_and_read(first, 0x1122_3344_5566_7788)
            && write_and_read(second, 0x8877_6655_4433_2211)
            && write_and_read(third, 0x0123_4567_89ab_cdef)
    } {
        return Err("a heap write did not read back");
    }

    for (address, size) in [(first, 64), (second, 4096), (third, 128)] {
        heap.deallocate(address, size)
            .map_err(|error| error.description())?;
    }

    if heap.free_bytes() != free_before {
        return Err("free space was not restored");
    }

    let reused = heap.allocate(64, 8).map_err(|error| error.description())?;

    if reused != first {
        return Err("the first free run was not reused");
    }

    heap.deallocate(reused, 64)
        .map_err(|error| error.description())?;

    if heap.free_bytes() != free_before {
        return Err("the heap did not return to its initial state");
    }

    Ok(heap.free_bytes())
}

/// Runs a small allocation, write, free and reuse sequence.
pub fn self_test() -> bool {
    let result = with_heap(run_self_test);

    match result {
        None => unsafe {
            crate::serial::write_line("[MEMORY] Heap self-test failed: no heap.");
            false
        },
        Some(Err(reason)) => fail(reason),
        Some(Ok(free_bytes)) => {
            unsafe {
                crate::serial::write_string("[MEMORY] Heap self-test passed: ");
                crate::write_number(free_bytes);
                crate::serial::write_line(" bytes free.");
            }

            true
        }
    }
}

/// Reports a heap self-test failure.
fn fail(reason: &str) -> bool {
    unsafe {
        crate::serial::write_string("[MEMORY] Heap self-test failed: ");
        crate::serial::write_line(reason);
    }

    false
}
