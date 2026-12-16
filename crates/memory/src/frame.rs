use crate::{MemoryError, PAGE_SIZE, inspect_limine_memory_map, validate_entries};
use nova_boot_protocol::{MEMMAP_USABLE, MemoryMapEntry, MemoryMapResponse};

/// Number of bits represented by one bitmap word.
const BITS_PER_WORD: usize = u64::BITS as usize;

/// One contiguous allocatable physical memory region.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FrameRegion {
    physical_start: u64,
    frame_count: usize,
    first_frame_index: usize,
}

impl FrameRegion {
    /// Empty region for initializing fixed-capacity storage.
    pub const EMPTY: Self = Self {
        physical_start: 0,
        frame_count: 0,
        first_frame_index: 0,
    };

    /// First physical address managed by this region.
    pub const fn physical_start(&self) -> u64 {
        self.physical_start
    }

    /// Number of allocatable frames in this region.
    pub const fn frame_count(&self) -> usize {
        self.frame_count
    }

    fn physical_end(&self) -> u64 {
        self.physical_start + self.frame_count as u64 * PAGE_SIZE
    }
}

/// Physical frame allocator initialization and operation errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameAllocatorError {
    MemoryMap(MemoryError),
    RegionCapacityExceeded,
    BitmapCapacityExceeded,
    ArithmeticOverflow,
    OverlappingUsableRegions,
    NoUsableFrames,
    OutOfMemory,
    UnalignedFrameAddress,
    UnmanagedFrameAddress,
    DoubleFree,
    ReservedFrame,
}

impl FrameAllocatorError {
    /// Returns a diagnostic suitable for kernel serial output.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::MemoryMap(_) => "memory map validation failed",
            Self::RegionCapacityExceeded => "physical region metadata capacity exceeded",
            Self::BitmapCapacityExceeded => "physical frame bitmap capacity exceeded",
            Self::ArithmeticOverflow => "physical frame arithmetic overflow",
            Self::OverlappingUsableRegions => "physical memory-map regions overlap",
            Self::NoUsableFrames => "no complete usable physical frames found",
            Self::OutOfMemory => "no free physical frames available",
            Self::UnalignedFrameAddress => "physical frame address is not page aligned",
            Self::UnmanagedFrameAddress => "physical frame address is not managed",
            Self::DoubleFree => "physical frame has already been released",
            Self::ReservedFrame => "physical page zero is reserved",
        }
    }
}

/// Releases tracked frames while preserving retryable failure state.
///
/// The range `frames[first..*count]` is released in swap-remove order. A frame
/// leaves the tracked range only after `release` succeeds. If a release fails,
/// the frame stays recorded and the remaining frames are still attempted; the
/// first error is returned after the pass. Calling this function again with
/// the updated `count` retries only the frames that remain tracked, so a failed
/// pass never leaks an untracked frame and never releases a frame twice.
///
/// `first` lets a caller keep a distinguished frame (such as a page-table
/// root at index 0) out of the sweep. Values above `count` are treated as an
/// empty range.
pub fn release_tracked_frames<E>(
    frames: &mut [u64],
    count: &mut usize,
    first: usize,
    mut release: impl FnMut(u64) -> Result<(), E>,
) -> Result<(), E> {
    let mut first_error = None;
    let mut index = first.min(*count);

    while index < *count {
        let frame = frames[index];

        match release(frame) {
            Ok(()) => {
                *count -= 1;
                frames[index] = frames[*count];
                frames[*count] = 0;
            }
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }

                index += 1;
            }
        }
    }

    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Manages 4 KiB physical frames across discontiguous usable memory regions.
///
/// The caller supplies all metadata storage. The allocator never allocates
/// memory dynamically and therefore does not depend on a kernel heap.
///
/// Bitmap capacity is an explicit limit. If the supplied bitmap cannot track
/// every usable frame, initialization fails with
/// [`FrameAllocatorError::BitmapCapacityExceeded`]. The allocator never
/// silently omits usable memory.
pub struct FrameAllocator<'a> {
    regions: &'a [FrameRegion],
    bitmap: &'a mut [u64],
    total_frames: usize,
    allocated_frames: usize,
    next_hint: usize,
}

impl<'a> FrameAllocator<'a> {
    /// Initializes the allocator from a validated Limine memory map.
    ///
    /// Only complete, page-aligned frames inside usable regions are included.
    /// All other memory types remain outside the allocator.
    ///
    /// `regions` and `bitmap` are caller-owned metadata buffers. The bitmap
    /// must be large enough for every usable frame. If it is too small, this
    /// function returns [`FrameAllocatorError::BitmapCapacityExceeded`] and
    /// does not create a partial allocator.
    pub fn initialize(
        entries: &[MemoryMapEntry],
        regions: &'a mut [FrameRegion],
        bitmap: &'a mut [u64],
    ) -> Result<Self, FrameAllocatorError> {
        if let Err(error) = validate_entries(entries) {
            regions.fill(FrameRegion::EMPTY);
            bitmap.fill(0);

            return Err(match error {
                MemoryError::OverlappingEntries { .. } => {
                    FrameAllocatorError::OverlappingUsableRegions
                }
                other => FrameAllocatorError::MemoryMap(other),
            });
        }

        Self::initialize_entries(entries.iter().copied(), regions, bitmap)
    }

    /// Initializes the allocator directly from Limine's memory map response.
    ///
    /// The response is validated before its pointer array is traversed.
    ///
    /// # Safety
    ///
    /// The response, its pointer array, and all referenced entries must remain
    /// readable and unchanged throughout this call. They must be valid
    /// bootloader-provided memory structures.
    pub unsafe fn initialize_limine(
        response: *mut MemoryMapResponse,
        regions: &'a mut [FrameRegion],
        bitmap: &'a mut [u64],
    ) -> Result<Self, FrameAllocatorError> {
        if let Err(error) = unsafe { inspect_limine_memory_map(response) } {
            regions.fill(FrameRegion::EMPTY);
            bitmap.fill(0);

            return Err(match error {
                MemoryError::OverlappingEntries { .. } => {
                    FrameAllocatorError::OverlappingUsableRegions
                }
                other => FrameAllocatorError::MemoryMap(other),
            });
        }

        let response_ref = unsafe { response.as_ref() }
            .ok_or(FrameAllocatorError::MemoryMap(MemoryError::NullResponse))?;

        let entry_count = response_ref.entry_count as usize;
        let entry_array = response_ref.entries;

        let entries = (0..entry_count).map(|index| {
            let entry_pointer = unsafe { core::ptr::read_volatile(entry_array.add(index)) };

            unsafe { core::ptr::read_volatile(entry_pointer) }
        });

        Self::initialize_entries(entries, regions, bitmap)
    }

    fn initialize_entries<I>(
        entries: I,
        regions: &'a mut [FrameRegion],
        bitmap: &'a mut [u64],
    ) -> Result<Self, FrameAllocatorError>
    where
        I: IntoIterator<Item = MemoryMapEntry>,
    {
        regions.fill(FrameRegion::EMPTY);
        bitmap.fill(0);

        let prepared = (|| -> Result<(usize, usize), FrameAllocatorError> {
            let mut region_count = 0usize;
            let mut total_frames = 0usize;

            for entry in entries {
                if entry.entry_type != MEMMAP_USABLE {
                    continue;
                }

                let end = entry
                    .base
                    .checked_add(entry.length)
                    .ok_or(FrameAllocatorError::ArithmeticOverflow)?;

                let aligned_start = entry
                    .base
                    .checked_add(PAGE_SIZE - 1)
                    .ok_or(FrameAllocatorError::ArithmeticOverflow)?
                    & !(PAGE_SIZE - 1);

                let aligned_end = end & !(PAGE_SIZE - 1);

                if aligned_start >= aligned_end {
                    continue;
                }

                let frame_count_u64 = (aligned_end - aligned_start) / PAGE_SIZE;

                let frame_count = usize::try_from(frame_count_u64)
                    .map_err(|_| FrameAllocatorError::ArithmeticOverflow)?;

                let region_end = aligned_end;

                // Reject overlapping regions to prevent duplicate physical frames.
                for previous in &regions[..region_count] {
                    if aligned_start < previous.physical_end()
                        && previous.physical_start < region_end
                    {
                        return Err(FrameAllocatorError::OverlappingUsableRegions);
                    }
                }

                if region_count >= regions.len() {
                    return Err(FrameAllocatorError::RegionCapacityExceeded);
                }

                let next_total = total_frames
                    .checked_add(frame_count)
                    .ok_or(FrameAllocatorError::ArithmeticOverflow)?;

                regions[region_count] = FrameRegion {
                    physical_start: aligned_start,
                    frame_count,
                    first_frame_index: total_frames,
                };

                region_count += 1;
                total_frames = next_total;
            }

            if total_frames == 0 {
                return Err(FrameAllocatorError::NoUsableFrames);
            }

            let bitmap_words = total_frames
                .checked_add(BITS_PER_WORD - 1)
                .ok_or(FrameAllocatorError::ArithmeticOverflow)?
                / BITS_PER_WORD;

            if bitmap_words > bitmap.len() {
                return Err(FrameAllocatorError::BitmapCapacityExceeded);
            }

            Ok((region_count, total_frames))
        })();

        let (region_count, total_frames) = match prepared {
            Ok(values) => values,
            Err(error) => {
                // A failed initialization must not leave half-written region or
                // bitmap metadata behind for a later caller to mistake for a
                // live allocator.
                regions.fill(FrameRegion::EMPTY);
                bitmap.fill(0);
                return Err(error);
            }
        };

        // Physical page zero holds real-mode and firmware data. A page table
        // there also makes CR3 read as zero, which is indistinguishable from a
        // missing root. Mark the frame allocated so it is never handed out,
        // even when the bootloader memory map calls it usable.
        let mut reserved_frames = 0usize;

        for region in &regions[..region_count] {
            if region.physical_start == 0 && region.frame_count > 0 {
                let index = region.first_frame_index;
                bitmap[index / BITS_PER_WORD] |= 1 << (index % BITS_PER_WORD);
                reserved_frames += 1;
            }
        }

        Ok(Self {
            regions: &regions[..region_count],
            bitmap,
            total_frames,
            allocated_frames: reserved_frames,
            next_hint: 0,
        })
    }

    /// Allocates one physical 4 KiB frame.
    ///
    /// Returns the physical address of the allocated frame.
    pub fn allocate_frame(&mut self) -> Result<u64, FrameAllocatorError> {
        if let Some(address) = self.allocate_in_range(self.next_hint, self.total_frames) {
            return Ok(address);
        }

        if let Some(address) = self.allocate_in_range(0, self.next_hint) {
            return Ok(address);
        }

        Err(FrameAllocatorError::OutOfMemory)
    }

    fn allocate_in_range(&mut self, start: usize, end: usize) -> Option<u64> {
        for index in start..end {
            let word = &mut self.bitmap[index / BITS_PER_WORD];
            let mask = 1u64 << (index % BITS_PER_WORD);

            if *word & mask == 0 {
                *word |= mask;
                self.allocated_frames += 1;

                self.next_hint = if index + 1 == self.total_frames {
                    0
                } else {
                    index + 1
                };

                return self.physical_address(index);
            }
        }

        None
    }

    /// Releases a previously allocated physical frame.
    pub fn free_frame(&mut self, address: u64) -> Result<(), FrameAllocatorError> {
        if address == 0 {
            return Err(FrameAllocatorError::ReservedFrame);
        }

        if !address.is_multiple_of(PAGE_SIZE) {
            return Err(FrameAllocatorError::UnalignedFrameAddress);
        }

        for region in self.regions {
            let region_end = region.physical_end();

            if address < region.physical_start || address >= region_end {
                continue;
            }

            let frame_offset = usize::try_from((address - region.physical_start) / PAGE_SIZE)
                .map_err(|_| FrameAllocatorError::ArithmeticOverflow)?;

            let index = region.first_frame_index + frame_offset;
            let word = &mut self.bitmap[index / BITS_PER_WORD];
            let mask = 1u64 << (index % BITS_PER_WORD);

            if *word & mask == 0 {
                return Err(FrameAllocatorError::DoubleFree);
            }

            *word &= !mask;
            self.allocated_frames -= 1;

            if index < self.next_hint {
                self.next_hint = index;
            }

            return Ok(());
        }

        Err(FrameAllocatorError::UnmanagedFrameAddress)
    }

    fn physical_address(&self, index: usize) -> Option<u64> {
        for region in self.regions {
            let region_end = region.first_frame_index + region.frame_count;

            if index >= region.first_frame_index && index < region_end {
                let offset = index - region.first_frame_index;

                return Some(region.physical_start + offset as u64 * PAGE_SIZE);
            }
        }

        None
    }

    /// Total number of managed physical frames.
    pub const fn total_frames(&self) -> usize {
        self.total_frames
    }

    /// Number of currently allocated frames.
    pub const fn allocated_frames(&self) -> usize {
        self.allocated_frames
    }

    /// Number of currently available frames.
    pub const fn available_frames(&self) -> usize {
        self.total_frames - self.allocated_frames
    }

    /// Number of usable physical memory regions.
    pub const fn region_count(&self) -> usize {
        self.regions.len()
    }
}

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
mod tests {
    use super::*;
    use nova_boot_protocol::{MEMMAP_BAD_MEMORY, MEMMAP_RESERVED};

    fn entry(base: u64, length: u64, entry_type: u64) -> MemoryMapEntry {
        MemoryMapEntry {
            base,
            length,
            entry_type,
        }
    }

    fn create_allocator<'a>(
        entries: &[MemoryMapEntry],
        regions: &'a mut [FrameRegion],
        bitmap: &'a mut [u64],
    ) -> FrameAllocator<'a> {
        FrameAllocator::initialize(entries, regions, bitmap)
            .expect("allocator initialization should succeed")
    }

    #[test]
    fn initializes_from_usable_regions_only() {
        let entries = [
            entry(0x1000, 0x4000, MEMMAP_USABLE),
            entry(0x5000, 0x2000, MEMMAP_RESERVED),
            entry(0x8000, 0x3000, MEMMAP_USABLE),
        ];

        let mut regions = [FrameRegion::EMPTY; 4];
        let mut bitmap = [0u64; 4];

        let allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        assert_eq!(allocator.region_count(), 2);
        assert_eq!(allocator.total_frames(), 7);
        assert_eq!(allocator.allocated_frames(), 0);
        assert_eq!(allocator.available_frames(), 7);
    }

    #[test]
    fn allocates_sequential_frames() {
        let entries = [entry(0x1000, 0x4000, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 2];
        let mut bitmap = [0u64; 2];

        let mut allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        assert_eq!(allocator.allocate_frame(), Ok(0x1000));
        assert_eq!(allocator.allocate_frame(), Ok(0x2000));
        assert_eq!(allocator.allocate_frame(), Ok(0x3000));
        assert_eq!(allocator.allocated_frames(), 3);
    }

    #[test]
    fn allocates_across_discontiguous_regions() {
        let entries = [
            entry(0x1000, 0x2000, MEMMAP_USABLE),
            entry(0x8000, 0x2000, MEMMAP_USABLE),
        ];

        let mut regions = [FrameRegion::EMPTY; 4];
        let mut bitmap = [0u64; 2];

        let mut allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        assert_eq!(allocator.allocate_frame(), Ok(0x1000));
        assert_eq!(allocator.allocate_frame(), Ok(0x2000));
        assert_eq!(allocator.allocate_frame(), Ok(0x8000));
        assert_eq!(allocator.allocate_frame(), Ok(0x9000));
    }

    #[test]
    fn ignores_partial_unaligned_pages() {
        let entries = [entry(0x1001, 0x3fff, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 2];
        let mut bitmap = [0u64; 2];

        let mut allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        assert_eq!(allocator.total_frames(), 3);
        assert_eq!(allocator.allocate_frame(), Ok(0x2000));
    }

    #[test]
    fn releases_and_reuses_a_frame() {
        let entries = [entry(0x1000, 0x3000, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 2];
        let mut bitmap = [0u64; 2];

        let mut allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        let first = allocator.allocate_frame().unwrap();

        assert_eq!(allocator.free_frame(first), Ok(()));
        assert_eq!(allocator.allocated_frames(), 0);

        assert_eq!(allocator.allocate_frame(), Ok(first));
    }

    #[test]
    fn rejects_double_free() {
        let entries = [entry(0x1000, 0x2000, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 2];
        let mut bitmap = [0u64; 2];

        let mut allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        let frame = allocator.allocate_frame().unwrap();

        assert_eq!(allocator.free_frame(frame), Ok(()));
        assert_eq!(
            allocator.free_frame(frame),
            Err(FrameAllocatorError::DoubleFree)
        );
    }

    #[test]
    fn rejects_unaligned_addresses() {
        let entries = [entry(0x1000, 0x2000, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 2];
        let mut bitmap = [0u64; 2];

        let mut allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        assert_eq!(
            allocator.free_frame(0x1001),
            Err(FrameAllocatorError::UnalignedFrameAddress)
        );
    }

    #[test]
    fn rejects_unmanaged_addresses() {
        let entries = [entry(0x1000, 0x2000, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 2];
        let mut bitmap = [0u64; 2];

        let mut allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        assert_eq!(
            allocator.free_frame(0x9000),
            Err(FrameAllocatorError::UnmanagedFrameAddress)
        );
    }

    #[test]
    fn reports_out_of_memory() {
        let entries = [entry(0x1000, 0x1000, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 2];
        let mut bitmap = [0u64; 1];

        let mut allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        assert_eq!(allocator.allocate_frame(), Ok(0x1000));
        assert_eq!(
            allocator.allocate_frame(),
            Err(FrameAllocatorError::OutOfMemory)
        );
    }

    #[test]
    fn rejects_insufficient_region_metadata() {
        let entries = [
            entry(0x1000, 0x1000, MEMMAP_USABLE),
            entry(0x8000, 0x1000, MEMMAP_USABLE),
        ];

        let mut regions = [FrameRegion::EMPTY; 1];
        let mut bitmap = [0u64; 2];

        assert_eq!(
            FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).err(),
            Some(FrameAllocatorError::RegionCapacityExceeded)
        );
    }

    #[test]
    fn rejects_insufficient_bitmap_capacity() {
        let entries = [entry(0x1000, 0x100000, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 2];
        let mut bitmap = [0u64; 1];

        assert_eq!(
            FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).err(),
            Some(FrameAllocatorError::BitmapCapacityExceeded)
        );
    }

    #[test]
    fn rejects_overlapping_usable_regions() {
        let entries = [
            entry(0x1000, 0x3000, MEMMAP_USABLE),
            entry(0x2000, 0x3000, MEMMAP_USABLE),
        ];

        let mut regions = [FrameRegion::EMPTY; 4];
        let mut bitmap = [0u64; 2];

        assert_eq!(
            FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).err(),
            Some(FrameAllocatorError::OverlappingUsableRegions)
        );
    }

    #[test]
    fn never_allocates_reserved_or_bad_memory() {
        let entries = [
            entry(0x1000, 0x2000, MEMMAP_RESERVED),
            entry(0x8000, 0x2000, MEMMAP_BAD_MEMORY),
        ];

        let mut regions = [FrameRegion::EMPTY; 2];
        let mut bitmap = [0u64; 2];

        assert_eq!(
            FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).err(),
            Some(FrameAllocatorError::NoUsableFrames)
        );
    }

    #[test]
    fn accepts_a_map_that_exactly_fills_the_bitmap() {
        // One 64-bit word covers exactly 64 frames.
        let entries = [entry(0, 64 * PAGE_SIZE, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 1];
        let mut bitmap = [0u64; 1];

        let mut allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        assert_eq!(allocator.total_frames(), 64);
        assert_eq!(allocator.allocate_frame(), Ok(PAGE_SIZE));
        assert_eq!(allocator.available_frames(), 62);
    }

    #[test]
    fn reserves_physical_page_zero() {
        let entries = [entry(0, 4 * PAGE_SIZE, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 1];
        let mut bitmap = [0u64; 1];

        let mut allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        assert_eq!(allocator.total_frames(), 4);
        assert_eq!(allocator.available_frames(), 3);
        assert_eq!(allocator.allocate_frame(), Ok(PAGE_SIZE));

        // Page zero is never handed out and cannot be released.
        assert_eq!(
            allocator.free_frame(0),
            Err(FrameAllocatorError::ReservedFrame)
        );
    }

    #[test]
    fn rejects_a_map_one_frame_over_bitmap_capacity() {
        let entries = [entry(0, 65 * PAGE_SIZE, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 1];
        let mut bitmap = [0u64; 1];

        assert_eq!(
            FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).err(),
            Some(FrameAllocatorError::BitmapCapacityExceeded)
        );
    }

    #[test]
    fn supports_more_than_four_gibibytes_of_usable_memory() {
        const FIVE_GIBIBYTES: u64 = 5 * 1024 * 1024 * 1024;
        const FRAMES: usize = (FIVE_GIBIBYTES / PAGE_SIZE) as usize;
        const WORDS: usize = FRAMES.div_ceil(BITS_PER_WORD);

        let entries = [entry(0, FIVE_GIBIBYTES, MEMMAP_USABLE)];

        let mut regions = [FrameRegion::EMPTY; 1];
        let mut bitmap = [0u64; WORDS];

        let mut allocator = create_allocator(&entries, &mut regions, &mut bitmap);

        assert_eq!(allocator.total_frames(), FRAMES);
        assert_eq!(allocator.allocate_frame(), Ok(PAGE_SIZE));
        assert_eq!(allocator.allocate_frame(), Ok(2 * PAGE_SIZE));
        assert_eq!(
            allocator.free_frame(0),
            Err(FrameAllocatorError::ReservedFrame)
        );
        assert_eq!(allocator.free_frame(PAGE_SIZE), Ok(()));
        assert_eq!(allocator.available_frames(), FRAMES - 2);
    }

    #[test]
    fn initializes_from_a_valid_limine_response() {
        let mut entries = [
            entry(0x1000, 0x4000, MEMMAP_USABLE),
            entry(0x5000, 0x1000, MEMMAP_RESERVED),
        ];

        let mut pointers = [entries.as_mut_ptr(), unsafe { entries.as_mut_ptr().add(1) }];

        let mut response = MemoryMapResponse {
            revision: 0,
            entry_count: 2,
            entries: pointers.as_mut_ptr(),
        };

        let mut regions = [FrameRegion::EMPTY; 2];
        let mut bitmap = [0u64; 1];

        let mut allocator =
            unsafe { FrameAllocator::initialize_limine(&mut response, &mut regions, &mut bitmap) }
                .expect("a valid Limine response");

        assert_eq!(allocator.region_count(), 1);
        assert_eq!(allocator.total_frames(), 4);

        let frame = allocator.allocate_frame().expect("a frame is available");

        assert_eq!(frame, 0x1000);
        assert_eq!(allocator.allocated_frames(), 1);
        assert_eq!(allocator.free_frame(frame), Ok(()));
        assert_eq!(allocator.available_frames(), 4);
    }

    #[test]
    fn rejects_a_null_limine_response() {
        let mut regions = [FrameRegion::EMPTY; 1];
        let mut bitmap = [0u64; 1];

        let result = unsafe {
            FrameAllocator::initialize_limine(core::ptr::null_mut(), &mut regions, &mut bitmap)
        };

        assert_eq!(
            result.err(),
            Some(FrameAllocatorError::MemoryMap(MemoryError::NullResponse))
        );
    }

    #[test]
    fn rejects_a_null_entry_array_in_a_limine_response() {
        let mut response = MemoryMapResponse {
            revision: 0,
            entry_count: 1,
            entries: core::ptr::null_mut(),
        };

        let mut regions = [FrameRegion::EMPTY; 1];
        let mut bitmap = [0u64; 1];

        let result =
            unsafe { FrameAllocator::initialize_limine(&mut response, &mut regions, &mut bitmap) };

        assert_eq!(
            result.err(),
            Some(FrameAllocatorError::MemoryMap(MemoryError::NullEntryArray))
        );
    }

    #[test]
    fn rejects_a_null_entry_pointer_in_a_limine_response() {
        let mut pointers = [core::ptr::null_mut::<MemoryMapEntry>()];

        let mut response = MemoryMapResponse {
            revision: 0,
            entry_count: 1,
            entries: pointers.as_mut_ptr(),
        };

        let mut regions = [FrameRegion::EMPTY; 1];
        let mut bitmap = [0u64; 1];

        let result =
            unsafe { FrameAllocator::initialize_limine(&mut response, &mut regions, &mut bitmap) };

        assert_eq!(
            result.err(),
            Some(FrameAllocatorError::MemoryMap(MemoryError::NullEntry {
                index: 0,
            }))
        );
    }

    #[test]
    fn rejects_an_invalid_entry_in_a_limine_response() {
        let mut entries = [entry(0x1000, 0x1000, 99)];
        let mut pointers = [entries.as_mut_ptr()];

        let mut response = MemoryMapResponse {
            revision: 0,
            entry_count: 1,
            entries: pointers.as_mut_ptr(),
        };

        let mut regions = [FrameRegion::EMPTY; 1];
        let mut bitmap = [0u64; 1];

        let result =
            unsafe { FrameAllocator::initialize_limine(&mut response, &mut regions, &mut bitmap) };

        assert_eq!(
            result.err(),
            Some(FrameAllocatorError::MemoryMap(
                MemoryError::UnknownEntryType {
                    index: 0,
                    entry_type: 99,
                }
            ))
        );
    }

    #[test]
    fn rejects_a_zero_length_entry_in_a_limine_response() {
        let mut entries = [entry(0x1000, 0, MEMMAP_USABLE)];
        let mut pointers = [entries.as_mut_ptr()];

        let mut response = MemoryMapResponse {
            revision: 0,
            entry_count: 1,
            entries: pointers.as_mut_ptr(),
        };

        let mut regions = [FrameRegion::EMPTY; 1];
        let mut bitmap = [0u64; 1];

        let result =
            unsafe { FrameAllocator::initialize_limine(&mut response, &mut regions, &mut bitmap) };

        assert_eq!(
            result.err(),
            Some(FrameAllocatorError::MemoryMap(
                MemoryError::ZeroLengthEntry { index: 0 }
            ))
        );
    }
}
