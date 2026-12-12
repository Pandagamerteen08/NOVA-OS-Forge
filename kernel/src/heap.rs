//! Kernel bootstrap heap.
//!
//! The heap uses the fixed virtual window that the layout module maps. It is a
//! bitmap allocator with 64-byte blocks and no `alloc` crate integration. Early
//! boot is single-core with interrupts disabled, so one mutable static is
//! enough; a future general allocator will need locking.

use core::mem::MaybeUninit;
use core::ptr;

use nova_memory::heap::BlockHeap;
use nova_memory::paging::layout::{HEAP_BASE, HEAP_BYTES};

/// The single kernel heap.
static mut HEAP: MaybeUninit<BlockHeap> = MaybeUninit::uninit();

/// True after `initialize` succeeded.
static mut HEAP_READY: bool = false;

/// Initializes the heap over the mapped window.
pub fn initialize() -> Result<(), &'static str> {
    let heap = BlockHeap::new(HEAP_BASE, HEAP_BYTES).map_err(|error| error.description())?;

    // Safety: early boot is single-core with interrupts disabled. No other
    // code can read the heap before this write completes.
    unsafe {
        *ptr::addr_of_mut!(HEAP) = MaybeUninit::new(heap);
        HEAP_READY = true;
    }

    unsafe {
        crate::serial::write_string("[MEMORY] Heap initialized: ");
        crate::write_number(HEAP_BYTES);
        crate::serial::write_line(" bytes.");
    }

    Ok(())
}

/// Returns the heap when it is ready.
fn heap() -> Option<&'static mut BlockHeap> {
    // Safety: the heap is initialized once, and early boot is single-core with
    // interrupts disabled. The returned reference lives for the boot.
    unsafe {
        if !HEAP_READY {
            return None;
        }

        Some((*ptr::addr_of_mut!(HEAP)).assume_init_mut())
    }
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

/// Runs a small allocation, write, free and reuse sequence.
pub fn self_test() -> bool {
    let Some(heap) = heap() else {
        unsafe {
            crate::serial::write_line("[MEMORY] Heap self-test failed: no heap.");
        }

        return false;
    };

    let free_before = heap.free_bytes();

    let first = match heap.allocate(64, 8) {
        Ok(address) => address,
        Err(error) => return fail(error.description()),
    };
    let second = match heap.allocate(4096, 8) {
        Ok(address) => address,
        Err(error) => return fail(error.description()),
    };
    let third = match heap.allocate(100, 8) {
        Ok(address) => address,
        Err(error) => return fail(error.description()),
    };

    // Safety: the allocator returned addresses inside the mapped heap.
    if !unsafe {
        write_and_read(first, 0x1122_3344_5566_7788)
            && write_and_read(second, 0x8877_6655_4433_2211)
            && write_and_read(third, 0x0123_4567_89ab_cdef)
    } {
        return fail("a heap write did not read back");
    }

    for (address, size) in [(first, 64), (second, 4096), (third, 128)] {
        if let Err(error) = heap.deallocate(address, size) {
            return fail(error.description());
        }
    }

    if heap.free_bytes() != free_before {
        return fail("free space was not restored");
    }

    let reused = match heap.allocate(64, 8) {
        Ok(address) => address,
        Err(error) => return fail(error.description()),
    };

    if reused != first {
        return fail("the first free run was not reused");
    }

    if let Err(error) = heap.deallocate(reused, 64) {
        return fail(error.description());
    }

    if heap.free_bytes() != free_before {
        return fail("the heap did not return to its initial state");
    }

    unsafe {
        crate::serial::write_string("[MEMORY] Heap self-test passed: ");
        crate::write_number(heap.free_bytes());
        crate::serial::write_line(" bytes free.");
    }

    true
}

/// Reports a heap self-test failure.
fn fail(reason: &str) -> bool {
    unsafe {
        crate::serial::write_string("[MEMORY] Heap self-test failed: ");
        crate::serial::write_line(reason);
    }

    false
}
