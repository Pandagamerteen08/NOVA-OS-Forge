extern crate std;

use super::*;
use core::mem::{offset_of, size_of};
use core::ptr;
use nova_boot_protocol::{HhdmRequest, MemoryMapRequest};

fn entry(base: u64, length: u64, entry_type: u64) -> MemoryMapEntry {
    MemoryMapEntry {
        base,
        length,
        entry_type,
    }
}

// ============================================================
// PROTOCOL LAYOUT
// ============================================================

#[test]
fn entry_layout_matches_the_limine_protocol() {
    assert_eq!(size_of::<MemoryMapEntry>(), 24);
    assert_eq!(offset_of!(MemoryMapEntry, base), 0);
    assert_eq!(offset_of!(MemoryMapEntry, length), 8);
    assert_eq!(offset_of!(MemoryMapEntry, entry_type), 16);
}

#[test]
fn response_layouts_match_the_limine_protocol() {
    assert_eq!(size_of::<MemoryMapResponse>(), 24);
    assert_eq!(size_of::<HhdmResponse>(), 16);
    assert_eq!(size_of::<MemoryMapRequest>(), 48);
    assert_eq!(size_of::<HhdmRequest>(), 48);
}

#[test]
fn request_identifiers_match_the_limine_protocol() {
    assert_eq!(MemoryMapRequest::new().id[2], 0x67cf_3d9d_378a_806f);
    assert_eq!(MemoryMapRequest::new().id[3], 0xe304_acdf_c50c_3c62);
    assert_eq!(HhdmRequest::new().id[2], 0x48dc_f1cb_8ad2_b852);
    assert_eq!(HhdmRequest::new().id[3], 0x6398_4e95_9a98_244b);
    assert_eq!(MemoryMapRequest::new().revision, 0);
    assert_eq!(
        HhdmRequest::new().id[0],
        nova_boot_protocol::COMMON_MAGIC[0]
    );
    assert_eq!(
        HhdmRequest::new().id[1],
        nova_boot_protocol::COMMON_MAGIC[1]
    );
}

#[test]
fn every_known_entry_type_is_classified() {
    assert_eq!(MemoryType::from_raw(0), Some(MemoryType::Usable));
    assert_eq!(MemoryType::from_raw(1), Some(MemoryType::Reserved));
    assert_eq!(MemoryType::from_raw(2), Some(MemoryType::AcpiReclaimable));
    assert_eq!(MemoryType::from_raw(3), Some(MemoryType::AcpiNvs));
    assert_eq!(MemoryType::from_raw(4), Some(MemoryType::BadMemory));
    assert_eq!(
        MemoryType::from_raw(5),
        Some(MemoryType::BootloaderReclaimable)
    );
    assert_eq!(
        MemoryType::from_raw(6),
        Some(MemoryType::ExecutableAndModules)
    );
    assert_eq!(MemoryType::from_raw(7), Some(MemoryType::Framebuffer));
    assert_eq!(MemoryType::from_raw(8), Some(MemoryType::ReservedMapped));
    assert_eq!(MemoryType::from_raw(9), None);
    assert_eq!(MemoryType::from_raw(u64::MAX), None);
}

// ============================================================
// MEMORY MAP VALIDATION
// ============================================================

#[test]
fn accepts_a_valid_memory_map() {
    let entries = [
        entry(0, 0x10_0000, MEMMAP_USABLE),
        entry(0x10_0000, 0x20_0000, MEMMAP_RESERVED),
        entry(0x30_0000, 0x10_0000, MEMMAP_BOOTLOADER_RECLAIMABLE),
    ];

    let summary = validate_entries(&entries).expect("the map is valid");

    assert_eq!(summary.entry_count, 3);
    assert_eq!(summary.usable_bytes, 0x10_0000);
    assert_eq!(summary.usable_regions, 1);
    assert_eq!(summary.highest_address, 0x40_0000);
}

#[test]
fn sums_every_usable_region() {
    let entries = [
        entry(0, 0x1000, MEMMAP_USABLE),
        entry(0x2000, 0x3000, MEMMAP_USABLE),
        entry(0x8000, 0x1000, MEMMAP_RESERVED),
    ];

    let summary = validate_entries(&entries).expect("the map is valid");

    assert_eq!(summary.entry_count, 3);
    assert_eq!(summary.usable_bytes, 0x4000);
    assert_eq!(summary.usable_regions, 2);
}

#[test]
fn accepts_a_map_without_usable_regions() {
    let entries = [
        entry(0, 0x1000, MEMMAP_RESERVED),
        entry(0x1000, 0x1000, MEMMAP_FRAMEBUFFER),
    ];

    let summary = validate_entries(&entries).expect("the map is valid");

    assert_eq!(summary.entry_count, 2);
    assert_eq!(summary.usable_bytes, 0);
    assert_eq!(summary.usable_regions, 0);
    assert_eq!(summary.highest_address, 0x2000);
}

#[test]
fn rejects_an_empty_memory_map() {
    assert_eq!(validate_entries(&[]), Err(MemoryError::EmptyMemoryMap));
}

#[test]
fn rejects_an_unknown_entry_type() {
    let entries = [entry(0, 0x1000, 9)];

    assert_eq!(
        validate_entries(&entries),
        Err(MemoryError::UnknownEntryType {
            index: 0,
            entry_type: 9,
        })
    );
}

#[test]
fn reports_the_index_of_an_invalid_entry() {
    let entries = [
        entry(0, 0x1000, MEMMAP_USABLE),
        entry(0x1000, 0x1000, MEMMAP_RESERVED),
        entry(0x2000, 0x1000, 42),
    ];

    assert_eq!(
        validate_entries(&entries),
        Err(MemoryError::UnknownEntryType {
            index: 2,
            entry_type: 42,
        })
    );
}

#[test]
fn rejects_a_zero_length_region() {
    let entries = [entry(0x1000, 0, MEMMAP_USABLE)];

    assert_eq!(
        validate_entries(&entries),
        Err(MemoryError::ZeroLengthEntry { index: 0 })
    );
}

#[test]
fn rejects_a_region_that_wraps_the_address_space() {
    let entries = [entry(u64::MAX - 10, 20, MEMMAP_RESERVED)];

    assert_eq!(
        validate_entries(&entries),
        Err(MemoryError::AddressOverflow { index: 0 })
    );
}

#[test]
fn accepts_a_region_that_reaches_the_top_of_the_address_space() {
    let entries = [entry(u64::MAX - 0xfff, 0xfff, MEMMAP_RESERVED)];

    let summary = validate_entries(&entries).expect("the region ends at the last byte");

    assert_eq!(summary.highest_address, u64::MAX);
    assert_eq!(summary.entry_count, 1);
}

#[test]
fn rejects_overlapping_cross_type_entries_in_a_raw_response() {
    let entries = [
        entry(0x1000, 0x2000, MEMMAP_USABLE),
        entry(0x2000, 0x1000, MEMMAP_RESERVED),
    ];
    let mut pointers = [
        core::ptr::from_ref(&entries[0]).cast_mut(),
        core::ptr::from_ref(&entries[1]).cast_mut(),
    ];
    let mut response = MemoryMapResponse {
        revision: 0,
        entry_count: 2,
        entries: pointers.as_mut_ptr(),
    };

    assert_eq!(
        unsafe { inspect_limine_memory_map(&mut response) },
        Err(MemoryError::OverlappingEntries {
            first: 0,
            second: 1,
        })
    );
}

#[test]
fn accepts_overlapping_non_usable_entries() {
    let entries = [
        entry(0x1000, 0x1000, MEMMAP_FRAMEBUFFER),
        entry(0x1800, 0x1000, MEMMAP_RESERVED),
        entry(0x2000, 0x1000, MEMMAP_ACPI_RECLAIMABLE),
    ];

    let summary = validate_entries(&entries).expect("non-usable entries may overlap");

    assert_eq!(summary.entry_count, 3);
    assert_eq!(summary.usable_regions, 0);
    assert_eq!(summary.highest_address, 0x3000);
}

#[test]
fn accepts_overlapping_non_usable_entries_in_a_raw_response() {
    let entries = [
        entry(0x2000, 0x2000, MEMMAP_RESERVED),
        entry(0x3000, 0x1000, MEMMAP_ACPI_NVS),
    ];
    let mut pointers = [
        core::ptr::from_ref(&entries[0]).cast_mut(),
        core::ptr::from_ref(&entries[1]).cast_mut(),
    ];
    let mut response = MemoryMapResponse {
        revision: 0,
        entry_count: 2,
        entries: pointers.as_mut_ptr(),
    };

    let summary =
        unsafe { inspect_limine_memory_map(&mut response) }.expect("the response is valid");

    assert_eq!(summary.entry_count, 2);
}

#[test]
fn rejects_a_usable_total_that_overflows() {
    let half = 1u64 << 63;
    let entries = [entry(0, half, MEMMAP_USABLE), entry(0, half, MEMMAP_USABLE)];

    assert_eq!(
        validate_entries(&entries),
        Err(MemoryError::UsableSizeOverflow)
    );
}

#[test]
fn allows_a_map_that_uses_the_top_of_memory() {
    let entries = [entry(0, u64::MAX - 0xfff, MEMMAP_USABLE)];

    let summary = validate_entries(&entries).expect("the total fits");

    assert_eq!(summary.usable_bytes, u64::MAX - 0xfff);
}

// ============================================================
// RAW RESPONSE INSPECTION
// ============================================================

#[test]
fn rejects_a_null_memory_map_response() {
    let result = unsafe { inspect_limine_memory_map(ptr::null_mut()) };

    assert_eq!(result, Err(MemoryError::NullResponse));
}

#[test]
fn rejects_a_response_with_no_entries() {
    let mut response = MemoryMapResponse {
        revision: 0,
        entry_count: 0,
        entries: ptr::null_mut(),
    };

    let result = unsafe { inspect_limine_memory_map(&mut response) };

    assert_eq!(result, Err(MemoryError::EmptyMemoryMap));
}

#[test]
fn rejects_a_null_entry_array() {
    let mut response = MemoryMapResponse {
        revision: 0,
        entry_count: 1,
        entries: ptr::null_mut(),
    };

    let result = unsafe { inspect_limine_memory_map(&mut response) };

    assert_eq!(result, Err(MemoryError::NullEntryArray));
}

#[test]
fn rejects_an_excessive_entry_count_without_reading_the_array() {
    let mut response = MemoryMapResponse {
        revision: 0,
        entry_count: MAX_MEMORY_MAP_ENTRIES as u64 + 1,
        entries: ptr::null_mut(),
    };

    let result = unsafe { inspect_limine_memory_map(&mut response) };

    assert_eq!(
        result,
        Err(MemoryError::TooManyEntries {
            count: MAX_MEMORY_MAP_ENTRIES as u64 + 1,
        })
    );
}

#[test]
fn rejects_a_null_entry_pointer() {
    let mut pointers = [ptr::null_mut::<MemoryMapEntry>()];

    let mut response = MemoryMapResponse {
        revision: 0,
        entry_count: 1,
        entries: pointers.as_mut_ptr(),
    };

    let result = unsafe { inspect_limine_memory_map(&mut response) };

    assert_eq!(result, Err(MemoryError::NullEntry { index: 0 }));
}

#[test]
fn walks_a_valid_response_array() {
    let mut entries = [
        entry(0, 0x10_0000, MEMMAP_USABLE),
        entry(0x10_0000, 0x10_0000, MEMMAP_RESERVED),
    ];

    let first = entries.as_mut_ptr();
    let mut pointers = [first, unsafe { first.add(1) }];

    let mut response = MemoryMapResponse {
        revision: 0,
        entry_count: 2,
        entries: pointers.as_mut_ptr(),
    };

    let summary =
        unsafe { inspect_limine_memory_map(&mut response) }.expect("the response is valid");

    assert_eq!(summary.entry_count, 2);
    assert_eq!(summary.usable_bytes, 0x10_0000);
    assert_eq!(summary.usable_regions, 1);
    assert_eq!(summary.highest_address, 0x20_0000);
}

#[test]
fn reports_the_index_of_a_null_entry_after_valid_entries() {
    let mut entries = [entry(0, 0x1000, MEMMAP_USABLE)];

    let first = entries.as_mut_ptr();
    let mut pointers = [first, ptr::null_mut()];

    let mut response = MemoryMapResponse {
        revision: 0,
        entry_count: 2,
        entries: pointers.as_mut_ptr(),
    };

    let result = unsafe { inspect_limine_memory_map(&mut response) };

    assert_eq!(result, Err(MemoryError::NullEntry { index: 1 }));
}

// ============================================================
// HHDM VALIDATION
// ============================================================

#[test]
fn page_size_is_the_x86_64_base_page() {
    assert_eq!(PAGE_SIZE, 4096);
}

#[test]
fn accepts_an_aligned_hhdm_offset() {
    let highest = 0x1_0000_0000;

    let summary = validate_hhdm_offset(0xffff_8000_0000_0000, highest)
        .expect("a page-aligned offset covers the map");

    assert_eq!(summary.offset, 0xffff_8000_0000_0000);
}

#[test]
fn rejects_a_zero_hhdm_offset() {
    assert_eq!(
        validate_hhdm_offset(0, 0x1000),
        Err(MemoryError::InvalidHhdmOffset)
    );
}

#[test]
fn rejects_a_misaligned_hhdm_offset() {
    assert_eq!(
        validate_hhdm_offset(0xffff_8000_0000_1000 + 1, 0x1000),
        Err(MemoryError::InvalidHhdmOffset)
    );
}

#[test]
fn rejects_an_hhdm_offset_that_cannot_cover_the_map() {
    assert_eq!(
        validate_hhdm_offset(0xffff_ffff_ffff_f000, 0x2000),
        Err(MemoryError::HhdmCoverageOverflow)
    );
}

#[test]
fn rejects_a_null_hhdm_response() {
    let result = unsafe { inspect_limine_hhdm(ptr::null_mut(), 0x1000) };

    assert_eq!(result, Err(MemoryError::NullResponse));
}

#[test]
fn inspects_a_valid_hhdm_response() {
    let mut response = HhdmResponse {
        revision: 0,
        offset: 0xffff_8000_0000_0000,
    };

    let summary = unsafe { inspect_limine_hhdm(&mut response, 0x1_0000_0000) }
        .expect("the HHDM response is valid");

    assert_eq!(summary.offset, 0xffff_8000_0000_0000);
}

#[test]
fn inspects_an_hhdm_response_with_an_invalid_offset() {
    let mut response = HhdmResponse {
        revision: 0,
        offset: 0,
    };

    let result = unsafe { inspect_limine_hhdm(&mut response, 0x1000) };

    assert_eq!(result, Err(MemoryError::InvalidHhdmOffset));
}

#[test]
fn every_error_has_a_description() {
    let errors = [
        MemoryError::NullResponse,
        MemoryError::NullEntryArray,
        MemoryError::EmptyMemoryMap,
        MemoryError::TooManyEntries { count: 1 },
        MemoryError::NullEntry { index: 0 },
        MemoryError::UnknownEntryType {
            index: 0,
            entry_type: 9,
        },
        MemoryError::ZeroLengthEntry { index: 0 },
        MemoryError::AddressOverflow { index: 0 },
        MemoryError::UsableSizeOverflow,
        MemoryError::InvalidHhdmOffset,
        MemoryError::HhdmCoverageOverflow,
    ];

    for error in errors {
        assert!(!error.description().is_empty());
    }
}

#[test]
fn region_contains_a_complete_page() {
    assert!(region_contains_page(0x1000, 0x2000, 0x1000));
    assert!(region_contains_page(0x1000, 0x2000, 0x2000));
    assert!(region_contains_page(0x0, 0x4000, 0x1000));
}

#[test]
fn region_rejects_a_partial_or_outside_page() {
    // A region smaller than one page cannot hold a page.
    assert!(!region_contains_page(0x1000, 0x800, 0x1000));

    // The page starts outside the region.
    assert!(!region_contains_page(0x1000, 0x2000, 0x0));
    assert!(!region_contains_page(0x1000, 0x2000, 0x3000));

    // The page ends exactly at the region end, which is inside.
    assert!(region_contains_page(0x1000, 0x2000, 0x2000));

    // A page that starts inside a short region ends past the region.
    assert!(!region_contains_page(0x0, 0x1800, 0x1000));
}

#[test]
fn region_rejects_invalid_pages_and_wrapping_ranges() {
    assert!(!region_contains_page(0x1000, 0x1000, 0x1001));
    assert!(!region_contains_page(0x1000, 0, 0x1000));

    assert!(!region_contains_page(
        0xffff_ffff_ffff_f000,
        0x2000,
        0xffff_ffff_ffff_f000
    ));
    assert!(!region_contains_page(0, 0x2000, 0xffff_ffff_ffff_f000));
}

// ============================================================
// HEAP SAFETY AND BOUNDARY TESTS
// ============================================================

mod heap_safety {
    use crate::heap::{BLOCK_BYTES, BlockHeap, HeapError, MAX_HEAP_BYTES};

    const START: u64 = 0xffff_9020_0000_0000;

    #[test]
    fn rejects_a_window_that_overflows_the_address_space() {
        let high = u64::MAX - (BLOCK_BYTES - 1);

        assert_eq!(
            BlockHeap::new(high, 2 * BLOCK_BYTES),
            Err(HeapError::RangeOverflow)
        );
        assert_eq!(
            BlockHeap::new(high, BLOCK_BYTES),
            Err(HeapError::RangeOverflow)
        );
    }

    #[test]
    fn returns_block_aligned_addresses_for_every_supported_alignment() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");

        for align in [1, 2, 4, 8, 16, 32, 64] {
            let address = heap.allocate(65, align).expect("aligned allocation");
            assert!(address.is_multiple_of(BLOCK_BYTES));
            assert_eq!(address % align, 0);
            heap.deallocate(address, 128).expect("release");
        }

        for align in [0, 3, 5, 128] {
            assert_eq!(heap.allocate(64, align), Err(HeapError::InvalidAlignment));
        }
    }

    #[test]
    fn handles_exhaustion_and_full_recovery() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");
        let whole = heap.allocate(4096, 8).expect("whole heap");

        assert_eq!(heap.allocate(64, 8), Err(HeapError::OutOfMemory));
        assert_eq!(heap.used_bytes(), 4096);
        assert_eq!(heap.free_bytes(), 0);

        heap.deallocate(whole, 4096).expect("release");

        assert_eq!(heap.used_bytes(), 0);
        assert_eq!(heap.free_bytes(), 4096);
    }

    #[test]
    fn rejects_zero_foreign_and_boundary_deallocations() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");
        let address = heap.allocate(128, 8).expect("allocation");

        assert_eq!(heap.deallocate(address, 0), Err(HeapError::InvalidSize));
        assert_eq!(heap.deallocate(0x1000, 64), Err(HeapError::OutOfRange));
        assert_eq!(
            heap.deallocate(START - BLOCK_BYTES, 64),
            Err(HeapError::OutOfRange)
        );
        assert_eq!(
            heap.deallocate(START + 4096, 64),
            Err(HeapError::OutOfRange)
        );
        assert_eq!(
            heap.deallocate(u64::MAX - (BLOCK_BYTES - 1), 64),
            Err(HeapError::OutOfRange)
        );
        assert_eq!(
            heap.deallocate(address + 1, 64),
            Err(HeapError::UnalignedAddress)
        );

        heap.deallocate(address, 128).expect("release");
    }

    #[test]
    fn rejects_a_rounded_size_that_does_not_match_one_allocation() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");
        let first = heap.allocate(128, 8).expect("first");
        let second = heap.allocate(128, 8).expect("second");
        let third = heap.allocate(128, 8).expect("third");

        assert_eq!(first + 128, second);
        assert_eq!(second + 128, third);
        assert_eq!(heap.deallocate(first, 64), Err(HeapError::SizeMismatch));
        assert_eq!(heap.deallocate(first, 256), Err(HeapError::SizeMismatch));
        assert_eq!(heap.deallocate(second, 256), Err(HeapError::SizeMismatch));
        assert_eq!(heap.used_bytes(), 384);

        heap.deallocate(first, 128).expect("release first");
        heap.deallocate(second, 128).expect("release second");
        heap.deallocate(third, 128).expect("release third");
        assert_eq!(heap.free_bytes(), 4096);
    }

    #[test]
    fn rejects_double_free_and_interior_pointer() {
        let mut heap = BlockHeap::new(START, 4096).expect("valid heap");
        let address = heap.allocate(128, 8).expect("allocation");

        assert_eq!(
            heap.deallocate(address + 64, 64),
            Err(HeapError::SizeMismatch)
        );
        heap.deallocate(address, 128).expect("release");
        assert_eq!(heap.deallocate(address, 128), Err(HeapError::NotAllocated));
    }

    #[test]
    fn handles_near_maximum_and_rejects_huge_sizes() {
        let mut heap = BlockHeap::new(START, MAX_HEAP_BYTES).expect("valid heap");

        assert_eq!(heap.allocate(u64::MAX, 8), Err(HeapError::OutOfMemory));
        assert_eq!(heap.deallocate(START, u64::MAX), Err(HeapError::OutOfRange));

        let whole = heap.allocate(MAX_HEAP_BYTES, 64).expect("whole heap");

        assert_eq!(whole, START);
        assert_eq!(heap.free_bytes(), 0);
        heap.deallocate(whole, MAX_HEAP_BYTES).expect("release");
        assert_eq!(heap.free_bytes(), MAX_HEAP_BYTES);
    }

    #[test]
    fn handles_repeated_allocate_and_release_cycles() {
        let mut heap = BlockHeap::new(START, 8192).expect("valid heap");
        let sizes = [64u64, 1, 100, 255, 512, 64];
        let mut addresses = [0u64; 6];

        for _ in 0..200 {
            let mut used = 0u64;

            for (slot, size) in sizes.iter().enumerate() {
                let address = heap.allocate(*size, 8).expect("allocation in cycle");
                assert!(address.is_multiple_of(BLOCK_BYTES));
                assert!((START..START + 8192).contains(&address));
                addresses[slot] = address;
                let rounded = size.div_ceil(BLOCK_BYTES) * BLOCK_BYTES;
                used += rounded;

                if slot > 0 {
                    assert!(address >= addresses[slot - 1] + BLOCK_BYTES);
                }
            }

            assert_eq!(heap.used_bytes(), used);

            for (slot, size) in sizes.iter().enumerate().rev() {
                let rounded = size.div_ceil(BLOCK_BYTES) * BLOCK_BYTES;
                heap.deallocate(addresses[slot], rounded)
                    .expect("release in cycle");
            }

            assert_eq!(heap.used_bytes(), 0);
            assert_eq!(heap.free_bytes(), 8192);
        }
    }

    #[test]
    fn handles_last_block_and_window_boundaries() {
        let mut heap = BlockHeap::new(START, 4 * BLOCK_BYTES).expect("valid heap");
        let whole = heap.allocate(4 * BLOCK_BYTES, 8).expect("whole window");

        assert_eq!(
            heap.deallocate(START, 2 * BLOCK_BYTES),
            Err(HeapError::SizeMismatch)
        );
        assert_eq!(
            heap.deallocate(whole, 5 * BLOCK_BYTES),
            Err(HeapError::OutOfRange)
        );

        heap.deallocate(whole, 4 * BLOCK_BYTES).expect("release");

        let last = heap
            .allocate(4 * BLOCK_BYTES, 8)
            .expect("whole window again");
        assert_eq!(last, START);
        heap.deallocate(START, 4 * BLOCK_BYTES)
            .expect("release last");
        assert_eq!(heap.free_bytes(), 4 * BLOCK_BYTES);
    }
}
