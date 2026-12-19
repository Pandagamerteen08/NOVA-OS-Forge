//! Additional failure-path and corrupted-metadata regression tests.
//!
//! These tests focus on bounds, exhaustion, rejection and rollback behaviour
//! that normal boot paths do not exercise.

use nova_boot_protocol::{
    MEMMAP_ACPI_NVS, MEMMAP_BOOTLOADER_RECLAIMABLE, MEMMAP_RESERVED, MEMMAP_USABLE, MemoryMapEntry,
};

use crate::address::{
    AddressError, PhysicalAddress, PhysicalFrame, VirtualAddress, VirtualAddressWidth,
};
use crate::frame::{FrameAllocator, FrameAllocatorError, FrameRegion, release_tracked_frames};
use crate::heap::{BLOCK_BYTES, BlockHeap, HeapError};
use crate::page::PageSize;
use crate::paging::capabilities::{ActivePagingState, PagingCapabilities};
use crate::paging::entry::{PageTableEntry, PageTableEntryError};
use crate::paging::flags::PageFlags;
use crate::paging::levels::PageTableLevel;
use crate::paging::reader::{PageTableEntryReader, PageTableIndex, PageTableReader};
use crate::paging::walker::{PageTableWalkError, translate};
use crate::range::{PhysicalRange, PhysicalRangeSet, RangeError, RangeSetError};
use crate::{MemoryError, PAGE_SIZE, region_contains_page, validate_entries, validate_hhdm_offset};

fn entry(base: u64, length: u64, entry_type: u64) -> MemoryMapEntry {
    MemoryMapEntry {
        base,
        length,
        entry_type,
    }
}

fn capabilities(bits: u8, five_level: bool) -> PagingCapabilities {
    PagingCapabilities {
        physical_address_bits: bits,
        nx_supported: true,
        page_2m_supported: true,
        page_1g_supported: true,
        five_level_supported: five_level,
        pcid_supported: false,
    }
}

fn active_state() -> ActivePagingState {
    ActivePagingState::from_registers(1 << 31, 0x1000, 1 << 5, (1 << 10) | (1 << 11))
}

struct EmptyTableReader;

impl PageTableReader for EmptyTableReader {
    type Error = ();

    fn read_entry(
        &mut self,
        _table: PhysicalAddress,
        _index: PageTableIndex,
    ) -> Result<u64, Self::Error> {
        Ok(0)
    }
}

struct ConstantTableReader(u64);

impl PageTableReader for ConstantTableReader {
    type Error = ();

    fn read_entry(
        &mut self,
        _table: PhysicalAddress,
        _index: PageTableIndex,
    ) -> Result<u64, Self::Error> {
        Ok(self.0)
    }
}

// ============================================================
// FRAME ALLOCATOR FAILURE PATHS
// ============================================================

#[test]
fn frame_exhaustion_across_regions_is_reported_and_reversible() {
    let entries = [
        entry(0x1000, 0x2000, MEMMAP_USABLE),
        entry(0x8000, 0x1000, MEMMAP_USABLE),
    ];

    let mut regions = [FrameRegion::EMPTY; 2];
    let mut bitmap = [0u64; 1];

    let mut allocator =
        FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).expect("valid map");

    assert_eq!(allocator.total_frames(), 3);
    assert_eq!(allocator.allocate_frame(), Ok(0x1000));
    assert_eq!(allocator.allocate_frame(), Ok(0x2000));
    assert_eq!(allocator.allocate_frame(), Ok(0x8000));
    assert_eq!(
        allocator.allocate_frame(),
        Err(FrameAllocatorError::OutOfMemory)
    );
    assert_eq!(allocator.allocated_frames(), 3);
    assert_eq!(allocator.available_frames(), 0);

    assert_eq!(allocator.free_frame(0x2000), Ok(()));
    assert_eq!(allocator.allocate_frame(), Ok(0x2000));
    assert_eq!(
        allocator.allocate_frame(),
        Err(FrameAllocatorError::OutOfMemory)
    );

    assert_eq!(allocator.free_frame(0x1000), Ok(()));
    assert_eq!(allocator.free_frame(0x2000), Ok(()));
    assert_eq!(allocator.free_frame(0x8000), Ok(()));
    assert_eq!(allocator.available_frames(), 3);
}

#[test]
fn failed_region_capacity_initialization_clears_metadata() {
    let entries = [
        entry(0x1000, 0x1000, MEMMAP_USABLE),
        entry(0x8000, 0x1000, MEMMAP_USABLE),
    ];

    let mut regions = [FrameRegion::EMPTY; 1];
    let mut bitmap = [u64::MAX; 2];

    assert_eq!(
        FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).err(),
        Some(FrameAllocatorError::RegionCapacityExceeded)
    );

    assert!(
        regions
            .iter()
            .all(|region| region.physical_start() == 0 && region.frame_count() == 0)
    );
    assert_eq!(bitmap, [0, 0]);
}

#[test]
fn failed_overlap_initialization_clears_metadata() {
    let entries = [
        entry(0x1000, 0x3000, MEMMAP_USABLE),
        entry(0x3000, 0x2000, MEMMAP_USABLE),
    ];

    let mut regions = [FrameRegion::EMPTY; 4];
    let mut bitmap = [u64::MAX; 2];

    assert_eq!(
        FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).err(),
        Some(FrameAllocatorError::OverlappingUsableRegions)
    );

    assert!(
        regions
            .iter()
            .all(|region| region.physical_start() == 0 && region.frame_count() == 0)
    );
    assert_eq!(bitmap, [0, 0]);
}

#[test]
fn failed_bitmap_capacity_initialization_clears_metadata() {
    let entries = [entry(0x1000, 0x10_0000, MEMMAP_USABLE)];

    let mut regions = [FrameRegion::EMPTY; 1];
    let mut bitmap = [u64::MAX; 1];

    assert_eq!(
        FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).err(),
        Some(FrameAllocatorError::BitmapCapacityExceeded)
    );

    assert!(
        regions
            .iter()
            .all(|region| region.physical_start() == 0 && region.frame_count() == 0)
    );
    assert_eq!(bitmap, [0]);
}

#[test]
fn invalid_free_after_exhaustion_keeps_accounting_intact() {
    let entries = [entry(0x1000, 0x2000, MEMMAP_USABLE)];

    let mut regions = [FrameRegion::EMPTY; 1];
    let mut bitmap = [0u64; 1];

    let mut allocator =
        FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).expect("valid map");

    assert_eq!(allocator.allocate_frame(), Ok(0x1000));
    assert_eq!(allocator.allocate_frame(), Ok(0x2000));
    assert_eq!(
        allocator.free_frame(0x1001),
        Err(FrameAllocatorError::UnalignedFrameAddress)
    );
    assert_eq!(
        allocator.free_frame(0x5000),
        Err(FrameAllocatorError::UnmanagedFrameAddress)
    );
    assert_eq!(allocator.free_frame(0x1000), Ok(()));
    assert_eq!(
        allocator.free_frame(0x1000),
        Err(FrameAllocatorError::DoubleFree)
    );
    assert_eq!(allocator.allocated_frames(), 1);
    assert_eq!(allocator.available_frames(), 1);
}

#[test]
fn reserved_page_zero_is_never_returned_under_exhaustion() {
    let entries = [entry(0, 4 * PAGE_SIZE, MEMMAP_USABLE)];

    let mut regions = [FrameRegion::EMPTY; 1];
    let mut bitmap = [0u64; 1];

    let mut allocator =
        FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).expect("valid map");

    assert_eq!(allocator.available_frames(), 3);
    assert_eq!(allocator.allocate_frame(), Ok(PAGE_SIZE));
    assert_eq!(allocator.allocate_frame(), Ok(2 * PAGE_SIZE));
    assert_eq!(allocator.allocate_frame(), Ok(3 * PAGE_SIZE));
    assert_eq!(
        allocator.allocate_frame(),
        Err(FrameAllocatorError::OutOfMemory)
    );
    assert_eq!(
        allocator.free_frame(0),
        Err(FrameAllocatorError::ReservedFrame)
    );
    assert_eq!(allocator.allocated_frames(), 4);
    assert_eq!(allocator.available_frames(), 0);
}

#[test]
fn adjacent_usable_regions_are_not_treated_as_overlapping() {
    let entries = [
        entry(0x1000, 0x2000, MEMMAP_USABLE),
        entry(0x3000, 0x2000, MEMMAP_USABLE),
    ];

    let mut regions = [FrameRegion::EMPTY; 2];
    let mut bitmap = [0u64; 1];

    let mut allocator =
        FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).expect("adjacent regions");

    assert_eq!(allocator.region_count(), 2);
    assert_eq!(allocator.total_frames(), 4);
    assert_eq!(allocator.allocate_frame(), Ok(0x1000));
    assert_eq!(allocator.allocate_frame(), Ok(0x2000));
    assert_eq!(allocator.allocate_frame(), Ok(0x3000));
}

// ============================================================
// RETRYABLE FRAME LEDGER CLEANUP
// ============================================================

#[test]
fn tracked_frame_release_failure_is_retried_without_duplicates() {
    let mut frames = [0x1000u64, 0x2000, 0x3000, 0x7000];
    let mut count = 4usize;
    let mut released = std::vec::Vec::new();
    let mut fail_once = true;

    let result = release_tracked_frames(&mut frames, &mut count, 1, |frame| {
        if fail_once && frame == 0x2000 {
            fail_once = false;
            return Err(frame);
        }

        released.push(frame);
        Ok(())
    });

    assert_eq!(result, Err(0x2000));
    assert_eq!(frames[0], 0x1000, "the root frame must stay untouched");
    assert_eq!(count, 2);
    assert_eq!(&frames[..count], &[0x1000, 0x2000]);
    assert_eq!(released, std::vec![0x3000, 0x7000]);

    let retry = release_tracked_frames(&mut frames, &mut count, 1, |frame| -> Result<(), u64> {
        released.push(frame);
        Ok(())
    });

    assert_eq!(retry, Ok(()));
    assert_eq!(count, 1);
    assert_eq!(frames[0], 0x1000);
    assert_eq!(released, std::vec![0x3000, 0x7000, 0x2000]);

    let mut unique = released.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), released.len(), "a frame was released twice");
}

#[test]
fn tracked_frame_release_keeps_every_failed_frame_for_a_second_pass() {
    let mut frames = [0xa000u64, 0xb000, 0xc000];
    let mut count = 3usize;
    let mut released = std::vec::Vec::new();

    let result = release_tracked_frames(&mut frames, &mut count, 0, |frame| {
        if frame == 0xa000 || frame == 0xc000 {
            return Err(frame);
        }

        released.push(frame);
        Ok(())
    });

    assert_eq!(result, Err(0xa000));
    assert_eq!(released, std::vec![0xb000]);
    assert_eq!(count, 2);
    let mut remaining = std::vec![frames[0], frames[1]];
    remaining.sort_unstable();
    assert_eq!(remaining, std::vec![0xa000, 0xc000]);

    let retry = release_tracked_frames(&mut frames, &mut count, 0, |frame| -> Result<(), u64> {
        released.push(frame);
        Ok(())
    });

    assert_eq!(retry, Ok(()));
    assert_eq!(count, 0);
    assert_eq!(released, std::vec![0xb000, 0xa000, 0xc000]);
}

// ============================================================
// HEAP FAILURE PATHS
// ============================================================

const HEAP_START: u64 = 0xffff_9000_0000_0000;

#[test]
fn failed_heap_allocation_does_not_change_accounting_or_markers() {
    let mut heap = BlockHeap::new(HEAP_START, 4096).expect("valid heap");

    let first = heap.allocate(128, 64).expect("first allocation");
    assert_eq!(heap.used_bytes(), 2 * BLOCK_BYTES);

    assert_eq!(heap.allocate(4096, 64), Err(HeapError::OutOfMemory));
    assert_eq!(heap.used_bytes(), 2 * BLOCK_BYTES);

    let second = heap.allocate(64, 64).expect("second allocation");
    assert_eq!(second, first + 2 * BLOCK_BYTES);
    assert_eq!(heap.used_bytes(), 3 * BLOCK_BYTES);

    heap.deallocate(first, 128).expect("free first");
    heap.deallocate(second, 64).expect("free second");
    assert_eq!(heap.used_bytes(), 0);
}

#[test]
fn wrong_size_heap_free_is_rejected_without_corrupting_neighbors() {
    let mut heap = BlockHeap::new(HEAP_START, 4096).expect("valid heap");

    let first = heap.allocate(128, 64).expect("first allocation");
    let second = heap.allocate(64, 64).expect("second allocation");

    assert_eq!(heap.deallocate(first, 64), Err(HeapError::SizeMismatch));
    assert_eq!(heap.deallocate(first, 192), Err(HeapError::SizeMismatch));
    assert_eq!(heap.used_bytes(), 3 * BLOCK_BYTES);

    // The failed frees must not clear the second allocation's markers.
    heap.deallocate(second, 64).expect("neighbor is intact");
    heap.deallocate(first, 128)
        .expect("original allocation is intact");
    assert_eq!(heap.used_bytes(), 0);
}

#[test]
fn heap_can_be_exhausted_and_reused_without_losing_blocks() {
    let mut heap = BlockHeap::new(HEAP_START, 512).expect("valid heap");

    let mut addresses = [0u64; 8];

    for slot in &mut addresses {
        *slot = heap.allocate(64, 64).expect("one block");
        assert_eq!(*slot % BLOCK_BYTES, 0);
    }

    assert_eq!(heap.free_bytes(), 0);
    assert_eq!(heap.allocate(64, 64), Err(HeapError::OutOfMemory));

    for (index, address) in addresses.iter().enumerate() {
        if index % 2 == 0 {
            heap.deallocate(*address, 64).expect("free even block");
        }
    }

    let mut reused = [0u64; 4];

    for slot in &mut reused {
        let address = heap.allocate(64, 64).expect("reuse freed block");
        assert_eq!(address % BLOCK_BYTES, 0);
        *slot = address;
    }

    for (index, address) in addresses.iter().enumerate() {
        if index % 2 == 1 {
            heap.deallocate(*address, 64).expect("free odd block");
        }
    }

    for address in reused {
        heap.deallocate(address, 64).expect("free reused block");
    }

    assert_eq!(heap.used_bytes(), 0);
    assert_eq!(heap.free_bytes(), 512);
}

#[test]
fn heap_rejects_unaligned_and_zero_size_operations_without_mutation() {
    let mut heap = BlockHeap::new(HEAP_START, 256).expect("valid heap");

    assert_eq!(
        BlockHeap::new(HEAP_START + 1, 256),
        Err(HeapError::UnalignedStart)
    );
    assert_eq!(BlockHeap::new(HEAP_START, 1), Err(HeapError::InvalidSize));
    assert_eq!(BlockHeap::new(HEAP_START, 0), Err(HeapError::InvalidSize));
    assert_eq!(heap.allocate(64, 0), Err(HeapError::InvalidAlignment));
    assert_eq!(heap.allocate(0, 64), Err(HeapError::InvalidSize));
    assert_eq!(
        heap.deallocate(HEAP_START + 1, 64),
        Err(HeapError::UnalignedAddress)
    );
    assert_eq!(heap.deallocate(HEAP_START, 0), Err(HeapError::InvalidSize));
    assert_eq!(heap.used_bytes(), 0);
}

// ============================================================
// RANGE, ADDRESS AND VALIDATION EDGE CASES
// ============================================================

#[test]
fn zero_capacity_range_set_is_safe() {
    let mut set: PhysicalRangeSet<0> = PhysicalRangeSet::empty();
    let range = PhysicalRange::new(0x1000, 0x1000).expect("valid range");

    assert!(set.is_empty());
    assert!(!set.contains(0x1000));
    assert_eq!(set.insert(range), Err(RangeSetError::Full));
    assert_eq!(set.len(), 0);
    assert!(set.iter().next().is_none());
}

#[test]
fn physical_range_rejects_top_of_address_space_overflow() {
    assert_eq!(PhysicalRange::new(u64::MAX, 1), Err(RangeError::Overflow));
    assert_eq!(
        PhysicalRange::new(u64::MAX - 7, 9),
        Err(RangeError::Overflow)
    );

    let top = PhysicalRange::new(u64::MAX - 1, 1).expect("end fits at u64::MAX");
    assert_eq!(top.end(), u64::MAX);
    assert!(top.contains(u64::MAX - 1));
    assert!(!top.contains(u64::MAX));
}

#[test]
fn physical_address_rejects_invalid_widths_and_saturation() {
    assert_eq!(
        PhysicalAddress::new(0, 0),
        Err(AddressError::ZeroAddressWidth)
    );
    assert_eq!(
        PhysicalAddress::new(0, 64),
        Err(AddressError::InvalidAddressWidth)
    );
    assert_eq!(
        PhysicalAddress::new(1u64 << 36, 36),
        Err(AddressError::AddressOutOfRange)
    );

    let largest = PhysicalAddress::new((1u64 << 36) - 1, 36).expect("fits width");
    assert_eq!(largest.checked_add(1), None);

    assert_eq!(
        PhysicalFrame::from_raw(0x1000, 36).map(PhysicalFrame::get),
        Ok(0x1000)
    );
    assert_eq!(
        PhysicalFrame::from_raw(0x1001, 36),
        Err(AddressError::UnalignedAddress)
    );
}

#[test]
fn virtual_address_checked_add_rejects_canonical_holes_and_wrap() {
    let four = VirtualAddressWidth::FourLevel;
    let user_top = VirtualAddress::new(0x0000_7fff_ffff_f000, four).expect("canonical");
    assert_eq!(user_top.checked_add(0x1000, four), None);

    let kernel_top = VirtualAddress::new(0xffff_ffff_ffff_f000, four).expect("canonical");
    assert_eq!(kernel_top.checked_add(0x1000, four), None);

    assert_eq!(
        VirtualAddress::new(0x0000_8000_0000_0000, four),
        Err(AddressError::NonCanonicalAddress)
    );
    assert_eq!(
        VirtualAddress::new(0xffff_7fff_ffff_ffff, four),
        Err(AddressError::NonCanonicalAddress)
    );
}

#[test]
fn hhdm_validation_rejects_overflow_and_misalignment() {
    assert_eq!(
        validate_hhdm_offset(0, 0),
        Err(crate::MemoryError::InvalidHhdmOffset)
    );
    assert_eq!(
        validate_hhdm_offset(PAGE_SIZE + 1, 0),
        Err(crate::MemoryError::InvalidHhdmOffset)
    );
    assert_eq!(
        validate_hhdm_offset(PAGE_SIZE, u64::MAX),
        Err(crate::MemoryError::HhdmCoverageOverflow)
    );
    assert!(
        validate_hhdm_offset(PAGE_SIZE, u64::MAX - PAGE_SIZE)
            .expect("sum reaches u64::MAX without wrapping")
            .offset
            == PAGE_SIZE
    );
}

#[test]
fn region_page_containment_rejects_partial_and_wrapping_ranges() {
    assert!(region_contains_page(0, 0x2000, 0x1000));
    assert!(!region_contains_page(0, 0x2000, 0x2000));
    assert!(!region_contains_page(0, 0x2000, 0x1001));
    assert!(!region_contains_page(0, 0, 0));
    assert!(!region_contains_page(0x1000, 0x2000, 0));

    let last_aligned = !(PAGE_SIZE - 1);
    assert!(!region_contains_page(last_aligned, PAGE_SIZE, last_aligned));
}

// ============================================================
// CORRUPTED PAGE-TABLE ENTRY REJECTION
// ============================================================

#[test]
fn raw_non_present_entries_are_rejected_at_every_level() {
    let caps = capabilities(36, false);
    let entry = PageTableEntry::from_raw(0);

    assert_eq!(
        entry.validate_intermediate(PageTableLevel::Pml4, caps),
        Err(PageTableEntryError::MissingPresentFlag)
    );
    assert_eq!(
        entry.validate_intermediate(PageTableLevel::Pdpt, caps),
        Err(PageTableEntryError::MissingPresentFlag)
    );
    assert_eq!(
        entry.validate_leaf(PageSize::Size4KiB, PageTableLevel::Pt, caps),
        Err(PageTableEntryError::MissingPresentFlag)
    );
}

#[test]
fn raw_reserved_and_malformed_page_size_bits_are_rejected() {
    let caps = capabilities(36, false);

    let ps_at_pml4 = PageTableEntry::from_raw(0x2000 | 1 | (1 << 7));
    assert_eq!(
        ps_at_pml4.validate_intermediate(PageTableLevel::Pml4, caps),
        Err(PageTableEntryError::ReservedPageSizeBit)
    );

    let ps_at_pdpt = PageTableEntry::from_raw(0x2000 | 1 | (1 << 7));
    assert_eq!(
        ps_at_pdpt.validate_intermediate(PageTableLevel::Pdpt, caps),
        Err(PageTableEntryError::HugePageLeafWhereIntermediateExpected)
    );

    let missing_huge_bit = PageTableEntry::from_raw(0x20_0000 | 1);
    assert_eq!(
        missing_huge_bit.validate_leaf(PageSize::Size2MiB, PageTableLevel::Pd, caps),
        Err(PageTableEntryError::InvalidHugePageEncoding)
    );

    let reserved_leaf_bit = PageTableEntry::from_raw(0x2000 | 1 | (1u64 << 40));
    assert_eq!(
        reserved_leaf_bit.validate_leaf(PageSize::Size4KiB, PageTableLevel::Pt, caps),
        Err(PageTableEntryError::ReservedBitsSet)
    );
}

#[test]
fn raw_intermediate_outside_reported_physical_width_is_rejected() {
    let caps = capabilities(36, false);
    let entry = PageTableEntry::from_raw((1u64 << 38) | 1);

    assert_eq!(
        entry.validate_intermediate(PageTableLevel::Pml4, caps),
        Err(PageTableEntryError::PhysicalAddressOutOfRange)
    );
}

#[test]
fn constructing_intermediate_entries_rejects_pat_and_leaf_levels() {
    let caps = capabilities(36, false);

    assert_eq!(
        PageTableEntry::new_intermediate(
            0x2000,
            PageFlags::PRESENT | PageFlags::PAT,
            PageTableLevel::Pml4,
            caps,
        ),
        Err(PageTableEntryError::PatNotApplicableToIntermediate)
    );

    assert_eq!(
        PageTableEntry::new_intermediate(0x2000, PageFlags::PRESENT, PageTableLevel::Pt, caps,),
        Err(PageTableEntryError::IntermediateEntryAtLeafLevel)
    );
}

#[test]
fn walker_reports_absent_entry_instead_of_inventing_a_mapping() {
    let caps = capabilities(40, false);
    let root = PhysicalAddress::new(0x1000, 40).expect("valid root");
    let virtual_address =
        VirtualAddress::new(0x0000_0000_1234_5000, VirtualAddressWidth::FourLevel)
            .expect("canonical user address");
    let mut reader = PageTableEntryReader::new(EmptyTableReader);

    let error = translate(root, virtual_address, caps, active_state(), &mut reader)
        .expect_err("an absent entry must fail");

    assert!(matches!(
        error,
        PageTableWalkError::PageNotPresent {
            level: PageTableLevel::Pml4,
            ..
        }
    ));
}

#[test]
fn walker_rejects_corrupted_reserved_page_size_bit_in_root() {
    let caps = capabilities(40, false);
    let root = PhysicalAddress::new(0x1000, 40).expect("valid root");
    let virtual_address =
        VirtualAddress::new(0x0000_0000_1234_5000, VirtualAddressWidth::FourLevel)
            .expect("canonical user address");
    let raw_corrupt = 0x2000 | 1 | (1 << 7);
    let mut reader = PageTableEntryReader::new(ConstantTableReader(raw_corrupt));

    let error = translate(root, virtual_address, caps, active_state(), &mut reader)
        .expect_err("a reserved page-size bit must be rejected");

    assert!(matches!(
        error,
        PageTableWalkError::InvalidEntry {
            level: PageTableLevel::Pml4,
            error: PageTableEntryError::ReservedPageSizeBit,
        }
    ));
}

#[test]
fn page_zero_stays_reserved_when_usable_entries_are_unsorted() {
    let entries = [
        entry(0x1000, 0x2000, MEMMAP_USABLE),
        entry(0, 0x1000, MEMMAP_USABLE),
    ];

    let mut regions = [FrameRegion::EMPTY; 2];
    let mut bitmap = [0u64; 1];

    let mut allocator =
        FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).expect("valid map");

    assert_eq!(allocator.total_frames(), 3);
    assert_eq!(allocator.allocated_frames(), 1);
    assert_eq!(allocator.available_frames(), 2);
    assert_eq!(allocator.allocate_frame(), Ok(0x1000));
    assert_eq!(allocator.allocate_frame(), Ok(0x2000));
    assert_eq!(
        allocator.allocate_frame(),
        Err(FrameAllocatorError::OutOfMemory)
    );
    assert_eq!(
        allocator.free_frame(0),
        Err(FrameAllocatorError::ReservedFrame)
    );
}

#[test]
fn rejects_overlapping_usable_and_reserved_entries_in_both_orders() {
    let usable_first = [
        entry(0x1000, 0x2000, MEMMAP_USABLE),
        entry(0x2000, 0x1000, MEMMAP_RESERVED),
    ];
    let reserved_first = [
        entry(0x2000, 0x1000, MEMMAP_RESERVED),
        entry(0x1000, 0x2000, MEMMAP_USABLE),
    ];

    assert_eq!(
        validate_entries(&usable_first),
        Err(MemoryError::OverlappingEntries {
            first: 0,
            second: 1,
        })
    );
    assert_eq!(
        validate_entries(&reserved_first),
        Err(MemoryError::OverlappingEntries {
            first: 0,
            second: 1,
        })
    );

    for entries in [usable_first, reserved_first] {
        let mut regions = [FrameRegion::EMPTY; 2];
        let mut bitmap = [0u64; 1];

        assert_eq!(
            FrameAllocator::initialize(&entries, &mut regions, &mut bitmap).err(),
            Some(FrameAllocatorError::OverlappingUsableRegions)
        );
    }
}

#[test]
fn accepts_adjacent_entries_of_different_types() {
    let entries = [
        entry(0x1000, 0x1000, MEMMAP_USABLE),
        entry(0x2000, 0x1000, MEMMAP_RESERVED),
        entry(0x3000, 0x1000, MEMMAP_USABLE),
    ];

    let summary = validate_entries(&entries).expect("adjacent entries do not overlap");

    assert_eq!(summary.entry_count, 3);
    assert_eq!(summary.usable_regions, 2);
    assert_eq!(summary.usable_bytes, 0x2000);
}

#[test]
fn rejects_a_sub_page_cross_type_overlap() {
    let entries = [
        entry(0x1000, 0x1000, MEMMAP_USABLE),
        entry(0x1800, 0x100, MEMMAP_RESERVED),
    ];

    assert_eq!(
        validate_entries(&entries),
        Err(MemoryError::OverlappingEntries {
            first: 0,
            second: 1,
        })
    );
}

#[test]
fn rejects_overlapping_bootloader_reclaimable_entries_in_both_orders() {
    let reclaimable_first = [
        entry(0x1000, 0x2000, MEMMAP_BOOTLOADER_RECLAIMABLE),
        entry(0x2000, 0x1000, MEMMAP_RESERVED),
    ];
    let reserved_first = [
        entry(0x2000, 0x1000, MEMMAP_RESERVED),
        entry(0x1000, 0x2000, MEMMAP_BOOTLOADER_RECLAIMABLE),
    ];

    for entries in [reclaimable_first, reserved_first] {
        assert_eq!(
            validate_entries(&entries),
            Err(MemoryError::OverlappingEntries {
                first: 0,
                second: 1,
            })
        );
    }
}

#[test]
fn frame_allocator_accepts_overlapping_non_usable_entries() {
    let entries = [
        entry(0x1000, 0x2000, MEMMAP_USABLE),
        entry(0x4000, 0x2000, MEMMAP_RESERVED),
        entry(0x5000, 0x1000, MEMMAP_ACPI_NVS),
    ];
    let mut regions = [FrameRegion::EMPTY; 2];
    let mut bitmap = [0u64; 1];

    let mut allocator = FrameAllocator::initialize(&entries, &mut regions, &mut bitmap)
        .expect("overlapping non-usable entries are valid");

    assert_eq!(allocator.region_count(), 1);
    assert_eq!(allocator.available_frames(), 2);
    assert_eq!(allocator.allocate_frame(), Ok(0x1000));
    assert_eq!(allocator.allocate_frame(), Ok(0x2000));
}
