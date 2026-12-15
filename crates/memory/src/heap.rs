//! Fixed-block kernel heap.
//!
//! The heap divides one virtual window into 64-byte blocks and tracks them in
//! a bitmap. It is deliberately small and simple: no paging, no allocation
//! metadata inside the blocks, and no dependence on the Rust `alloc` crate.
//!
//! The caller passes the size to [`BlockHeap::deallocate`], because the
//! allocator stores no header. Start and end marker bits verify that the
//! rounded size matches one complete allocation, so a wrong size cannot free
//! a neighboring allocation. A bootstrap heap can accept that contract; a
//! future general allocator will hide it behind a safe interface.

/// Allocation granularity in bytes.
pub const BLOCK_BYTES: u64 = 64;

/// Largest heap that the fixed bitmap can track.
pub const MAX_HEAP_BYTES: u64 = 1024 * 1024;

/// Number of blocks in the largest heap.
pub const MAX_BLOCKS: usize = (MAX_HEAP_BYTES / BLOCK_BYTES) as usize;

/// Number of 64-bit words in the block bitmap.
const BITMAP_WORDS: usize = MAX_BLOCKS / 64;

/// A rejected heap operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeapError {
    /// The start address is not 64-byte aligned.
    UnalignedStart,
    /// The size is zero, unaligned, or larger than the bitmap.
    InvalidSize,
    /// The requested alignment is zero, not a power of two, or above 64.
    InvalidAlignment,
    /// The address is outside the heap.
    OutOfRange,
    /// The address is not 64-byte aligned.
    UnalignedAddress,
    /// The blocks are not all allocated.
    NotAllocated,
    /// The rounded size does not match one complete allocation.
    SizeMismatch,
    /// The heap window exceeds the address space.
    RangeOverflow,
    /// No free run of blocks is large enough.
    OutOfMemory,
}

impl HeapError {
    /// Returns a diagnostic for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::UnalignedStart => "the heap start is not 64-byte aligned",
            Self::InvalidSize => "the heap size is invalid",
            Self::InvalidAlignment => "the heap alignment is invalid",
            Self::OutOfRange => "the heap address is out of range",
            Self::UnalignedAddress => "the heap address is not 64-byte aligned",
            Self::NotAllocated => "the heap blocks are not allocated",
            Self::SizeMismatch => "the heap size does not match the allocation",
            Self::RangeOverflow => "the heap window exceeds the address space",
            Self::OutOfMemory => "the kernel heap is out of memory",
        }
    }
}

/// A bitmap allocator over one fixed virtual window.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockHeap {
    start: u64,
    blocks: usize,
    used_blocks: usize,
    bitmap: [u64; BITMAP_WORDS],
    starts: [u64; BITMAP_WORDS],
    ends: [u64; BITMAP_WORDS],
}

impl BlockHeap {
    /// Creates an empty heap over the window.
    pub fn new(start: u64, size: u64) -> Result<Self, HeapError> {
        if !start.is_multiple_of(BLOCK_BYTES) {
            return Err(HeapError::UnalignedStart);
        }

        if size == 0 || !size.is_multiple_of(BLOCK_BYTES) || size > MAX_HEAP_BYTES {
            return Err(HeapError::InvalidSize);
        }

        if start.checked_add(size).is_none() {
            return Err(HeapError::RangeOverflow);
        }

        Ok(Self {
            start,
            blocks: (size / BLOCK_BYTES) as usize,
            used_blocks: 0,
            bitmap: [0; BITMAP_WORDS],
            starts: [0; BITMAP_WORDS],
            ends: [0; BITMAP_WORDS],
        })
    }

    /// Returns the first address in the heap.
    pub const fn start(&self) -> u64 {
        self.start
    }

    /// Returns the total window size in bytes.
    pub const fn bytes(&self) -> u64 {
        self.blocks as u64 * BLOCK_BYTES
    }

    /// Returns the number of allocated bytes, rounded to blocks.
    pub const fn used_bytes(&self) -> u64 {
        self.used_blocks as u64 * BLOCK_BYTES
    }

    /// Returns the number of free bytes.
    pub const fn free_bytes(&self) -> u64 {
        (self.blocks - self.used_blocks) as u64 * BLOCK_BYTES
    }

    /// Allocates a block run and returns its address.
    pub fn allocate(&mut self, size: u64, align: u64) -> Result<u64, HeapError> {
        if size == 0 {
            return Err(HeapError::InvalidSize);
        }

        if !align.is_power_of_two() || align > BLOCK_BYTES {
            return Err(HeapError::InvalidAlignment);
        }

        let Ok(needed) = usize::try_from(size.div_ceil(BLOCK_BYTES)) else {
            return Err(HeapError::OutOfMemory);
        };

        if needed > self.blocks - self.used_blocks {
            return Err(HeapError::OutOfMemory);
        }

        let Some(first) = self.find_run(needed) else {
            return Err(HeapError::OutOfMemory);
        };

        let last = first + needed - 1;

        for index in first..first + needed {
            self.set(index);
        }

        Self::set_word_bit(&mut self.starts, first);
        Self::set_word_bit(&mut self.ends, last);
        self.used_blocks += needed;

        Ok(self.start + first as u64 * BLOCK_BYTES)
    }

    /// Releases a block run. The caller must pass the original size.
    pub fn deallocate(&mut self, address: u64, size: u64) -> Result<(), HeapError> {
        if size == 0 {
            return Err(HeapError::InvalidSize);
        }

        if !address.is_multiple_of(BLOCK_BYTES) {
            return Err(HeapError::UnalignedAddress);
        }

        if address < self.start {
            return Err(HeapError::OutOfRange);
        }

        let offset = address - self.start;

        if !offset.is_multiple_of(BLOCK_BYTES) {
            return Err(HeapError::UnalignedAddress);
        }

        let Ok(first) = usize::try_from(offset / BLOCK_BYTES) else {
            return Err(HeapError::OutOfRange);
        };
        let Ok(needed) = usize::try_from(size.div_ceil(BLOCK_BYTES)) else {
            return Err(HeapError::OutOfRange);
        };

        if first >= self.blocks || needed > self.blocks - first {
            return Err(HeapError::OutOfRange);
        }

        for index in first..first + needed {
            if !self.get(index) {
                return Err(HeapError::NotAllocated);
            }
        }

        let last = first + needed - 1;

        // A complete allocation starts at `first`, ends at `last`, and has no
        // other allocation boundary inside the range. This rejects a rounded
        // size that is too small or that spans more than one allocation.
        if !Self::word_bit(&self.starts, first)
            || !Self::word_bit(&self.ends, last)
            || (needed > 1
                && (Self::word_bit(&self.starts, last) || Self::word_bit(&self.ends, first)))
        {
            return Err(HeapError::SizeMismatch);
        }

        for index in (first + 1)..last {
            if Self::word_bit(&self.starts, index) || Self::word_bit(&self.ends, index) {
                return Err(HeapError::SizeMismatch);
            }
        }

        for index in first..first + needed {
            self.clear(index);
        }

        Self::clear_word_bit(&mut self.starts, first);
        Self::clear_word_bit(&mut self.ends, last);
        self.used_blocks -= needed;

        Ok(())
    }

    /// Finds a free run of at least `needed` blocks.
    fn find_run(&self, needed: usize) -> Option<usize> {
        let mut run = 0usize;

        for index in 0..self.blocks {
            if self.get(index) {
                run = 0;
            } else {
                run += 1;

                if run == needed {
                    return Some(index + 1 - needed);
                }
            }
        }

        None
    }

    /// Returns true when the block is allocated.
    fn get(&self, index: usize) -> bool {
        Self::word_bit(&self.bitmap, index)
    }

    /// Marks one block allocated.
    fn set(&mut self, index: usize) {
        Self::set_word_bit(&mut self.bitmap, index);
    }

    /// Marks one block free.
    fn clear(&mut self, index: usize) {
        Self::clear_word_bit(&mut self.bitmap, index);
    }

    /// Tests one bit in a fixed-size bitmap word array.
    fn word_bit(words: &[u64; BITMAP_WORDS], index: usize) -> bool {
        (words[index / 64] & (1 << (index % 64))) != 0
    }

    /// Sets one bit in a fixed-size bitmap word array.
    fn set_word_bit(words: &mut [u64; BITMAP_WORDS], index: usize) {
        words[index / 64] |= 1 << (index % 64);
    }

    /// Clears one bit in a fixed-size bitmap word array.
    fn clear_word_bit(words: &mut [u64; BITMAP_WORDS], index: usize) {
        words[index / 64] &= !(1 << (index % 64));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 0xffff_9000_0000_0000;

    #[test]
    fn rejects_bad_geometry() {
        assert_eq!(
            BlockHeap::new(START + 1, 4096),
            Err(HeapError::UnalignedStart)
        );
        assert_eq!(BlockHeap::new(START, 0), Err(HeapError::InvalidSize));
        assert_eq!(
            BlockHeap::new(START, MAX_HEAP_BYTES + BLOCK_BYTES),
            Err(HeapError::InvalidSize)
        );
        assert_eq!(
            BlockHeap::new(START, BLOCK_BYTES + 1),
            Err(HeapError::InvalidSize)
        );
    }

    #[test]
    fn allocates_and_frees_blocks() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");

        assert_eq!(heap.free_bytes(), 4096);
        assert_eq!(heap.used_bytes(), 0);

        let address = heap.allocate(64, 8).expect("one block");

        assert_eq!(address, START);
        assert_eq!(heap.used_bytes(), 64);
        assert_eq!(heap.free_bytes(), 4096 - 64);

        heap.deallocate(address, 64).expect("free the block");

        assert_eq!(heap.used_bytes(), 0);
        assert_eq!(heap.free_bytes(), 4096);
    }

    #[test]
    fn rounds_allocations_up_to_whole_blocks() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");
        let address = heap.allocate(65, 8).expect("two blocks");

        assert_eq!(heap.used_bytes(), 128);
        heap.deallocate(address, 128).expect("two blocks freed");
    }

    #[test]
    fn reuses_the_first_free_run() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");
        let first = heap.allocate(64, 8).expect("first");
        let second = heap.allocate(64, 8).expect("second");

        heap.deallocate(first, 64).expect("free first");

        let reused = heap.allocate(64, 8).expect("reuse");

        assert_eq!(reused, first);
        assert_ne!(reused, second);
    }

    #[test]
    fn rejects_double_free() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");
        let address = heap.allocate(128, 8).expect("two blocks");

        heap.deallocate(address, 128).expect("free once");

        assert_eq!(heap.deallocate(address, 128), Err(HeapError::NotAllocated));
    }

    #[test]
    fn rejects_invalid_free_arguments() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");

        assert_eq!(
            heap.deallocate(START - BLOCK_BYTES, 64),
            Err(HeapError::OutOfRange)
        );
        assert_eq!(
            heap.deallocate(START + 1, 64),
            Err(HeapError::UnalignedAddress)
        );
        assert_eq!(heap.deallocate(START, 0), Err(HeapError::InvalidSize));
        assert_eq!(
            heap.deallocate(START, 4096 + 64),
            Err(HeapError::OutOfRange)
        );
    }

    #[test]
    fn rejects_bad_allocations() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");

        assert_eq!(heap.allocate(0, 8), Err(HeapError::InvalidSize));
        assert_eq!(heap.allocate(64, 0), Err(HeapError::InvalidAlignment));
        assert_eq!(heap.allocate(64, 3), Err(HeapError::InvalidAlignment));
        assert_eq!(heap.allocate(64, 128), Err(HeapError::InvalidAlignment));
    }

    #[test]
    fn reports_out_of_memory_without_corrupting_the_heap() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");
        let address = heap.allocate(4096, 8).expect("the whole heap");

        assert_eq!(heap.allocate(64, 8), Err(HeapError::OutOfMemory));
        assert_eq!(heap.used_bytes(), 4096);

        heap.deallocate(address, 4096).expect("free the heap");

        assert_eq!(heap.free_bytes(), 4096);
    }

    #[test]
    fn tracks_the_largest_window() {
        let mut heap = BlockHeap::new(START, MAX_HEAP_BYTES).expect("valid heap");
        let address = heap.allocate(MAX_HEAP_BYTES, 64).expect("the whole window");

        assert_eq!(address, START);
        assert_eq!(heap.used_bytes(), MAX_HEAP_BYTES);
        assert_eq!(heap.free_bytes(), 0);

        heap.deallocate(address, MAX_HEAP_BYTES).expect("free");
        assert_eq!(heap.free_bytes(), MAX_HEAP_BYTES);
    }
}
