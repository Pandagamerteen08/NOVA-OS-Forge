//! NOVA OS physical memory discovery.
//!
//! K1 scope: validate the Limine memory map and HHDM (higher-half direct map)
//! responses and report what the bootloader discovered.
//!
//! This crate does not allocate frames, build page tables, map MMIO or switch
//! CR3 yet. Those belong to K3, after the CPU state (K2) is owned by the
//! kernel. The validation here is pure logic over the boot report, so it can
//! be tested on the host without a bootloader.
//!
//! # Safety model
//!
//! The `inspect_*` functions read bootloader memory through raw pointers. The
//! caller must guarantee that the response and the arrays it points to are
//! readable and initialized. Limine satisfies that guarantee for a response it
//! filled in. Validation rejects null pointers, absurd entry counts, unknown
//! entry types, zero-length regions and arithmetic overflow; it cannot prove
//! that a non-null pointer is mapped.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod address;
pub mod frame;
pub mod heap;
pub mod page;
pub mod paging;
pub mod range;

use nova_boot_protocol::{
    HhdmResponse, MEMMAP_ACPI_NVS, MEMMAP_ACPI_RECLAIMABLE, MEMMAP_BAD_MEMORY,
    MEMMAP_BOOTLOADER_RECLAIMABLE, MEMMAP_EXECUTABLE_AND_MODULES, MEMMAP_FRAMEBUFFER,
    MEMMAP_RESERVED, MEMMAP_RESERVED_MAPPED, MEMMAP_USABLE, MemoryMapEntry, MemoryMapResponse,
};

/// Size of one x86-64 page in bytes.
pub const PAGE_SIZE: u64 = 4096;

/// Largest memory map entry count the validator accepts.
///
/// A real machine reports far fewer entries. The limit stops a corrupt or
/// hostile response from making the kernel walk an unreasonable array.
pub const MAX_MEMORY_MAP_ENTRIES: usize = 4096;

/// Kind of a memory map region.
///
/// A region of a known kind is still not necessarily safe to use. Only
/// [`MemoryType::Usable`] can become allocatable RAM, and only after K3
/// installs its own page tables.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryType {
    /// Free RAM that the kernel may allocate.
    Usable,
    /// Reserved by the firmware or the platform.
    Reserved,
    /// ACPI tables that the kernel may reclaim after parsing them.
    AcpiReclaimable,
    /// ACPI non-volatile storage.
    AcpiNvs,
    /// Memory that reported errors and must not be used.
    BadMemory,
    /// Bootloader memory that the kernel may reclaim.
    BootloaderReclaimable,
    /// The kernel image and loaded modules.
    ExecutableAndModules,
    /// The framebuffer.
    Framebuffer,
    /// Reserved physical memory that the HHDM maps, base revision 4 or later.
    ReservedMapped,
}

impl MemoryType {
    /// Maps a raw Limine entry type to a known kind.
    ///
    /// Unknown values are rejected instead of guessed. A newer bootloader may
    /// define a type that this kernel does not know, and silently treating it
    /// as usable memory would be unsafe.
    pub const fn from_raw(raw: u64) -> Option<Self> {
        match raw {
            MEMMAP_USABLE => Some(Self::Usable),
            MEMMAP_RESERVED => Some(Self::Reserved),
            MEMMAP_ACPI_RECLAIMABLE => Some(Self::AcpiReclaimable),
            MEMMAP_ACPI_NVS => Some(Self::AcpiNvs),
            MEMMAP_BAD_MEMORY => Some(Self::BadMemory),
            MEMMAP_BOOTLOADER_RECLAIMABLE => Some(Self::BootloaderReclaimable),
            MEMMAP_EXECUTABLE_AND_MODULES => Some(Self::ExecutableAndModules),
            MEMMAP_FRAMEBUFFER => Some(Self::Framebuffer),
            MEMMAP_RESERVED_MAPPED => Some(Self::ReservedMapped),
            _ => None,
        }
    }
}

/// A rejected boot report.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemoryError {
    /// The bootloader returned no response pointer.
    NullResponse,
    /// The response reports entries but the entry array is null.
    NullEntryArray,
    /// The memory map contains no entries.
    EmptyMemoryMap,
    /// The entry count exceeds [`MAX_MEMORY_MAP_ENTRIES`].
    TooManyEntries {
        /// The reported entry count.
        count: u64,
    },
    /// One entry pointer is null.
    NullEntry {
        /// Position of the entry in the response array.
        index: usize,
    },
    /// One entry has a type this kernel does not know.
    UnknownEntryType {
        /// Position of the entry in the response array.
        index: usize,
        /// The raw type value.
        entry_type: u64,
    },
    /// One entry describes an empty region.
    ZeroLengthEntry {
        /// Position of the entry in the response array.
        index: usize,
    },
    /// One region ends before it starts because the address wraps.
    AddressOverflow {
        /// Position of the entry in the response array.
        index: usize,
    },
    /// The sum of all usable regions does not fit in 64 bits.
    UsableSizeOverflow,
    /// A usable or bootloader-reclaimable entry overlaps another entry.
    OverlappingEntries {
        /// Index of the earlier entry.
        first: usize,
        /// Index of the later entry.
        second: usize,
    },
    /// The HHDM offset is zero or not page aligned.
    InvalidHhdmOffset,
    /// The HHDM offset plus the highest physical address wraps.
    HhdmCoverageOverflow,
}

impl MemoryError {
    /// Returns a short reason suitable for serial output.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::NullResponse => "bootloader returned no response",
            Self::NullEntryArray => "memory map entry array is null",
            Self::EmptyMemoryMap => "memory map contains no entries",
            Self::TooManyEntries { .. } => "memory map entry count exceeds the limit",
            Self::NullEntry { .. } => "memory map contains a null entry",
            Self::UnknownEntryType { .. } => "memory map contains an unknown entry type",
            Self::ZeroLengthEntry { .. } => "memory map contains a zero-length region",
            Self::AddressOverflow { .. } => "memory map region wraps the address space",
            Self::UsableSizeOverflow => "usable memory size overflows 64 bits",
            Self::OverlappingEntries { .. } => {
                "usable or bootloader-reclaimable memory overlaps another entry"
            }
            Self::InvalidHhdmOffset => "HHDM offset is zero or not page aligned",
            Self::HhdmCoverageOverflow => "HHDM offset plus the highest address overflows",
        }
    }
}

/// Summary of a validated memory map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MemoryMapSummary {
    /// Number of entries in the response.
    pub entry_count: usize,
    /// Total size of all usable regions in bytes.
    pub usable_bytes: u64,
    /// Number of usable regions.
    pub usable_regions: usize,
    /// Highest physical address covered by any region (exclusive).
    pub highest_address: u64,
}

/// Summary of a validated higher-half direct map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HhdmSummary {
    /// Virtual base address of the direct map.
    pub offset: u64,
}

/// Accumulates a summary one entry at a time.
#[derive(Default)]
struct SummaryBuilder {
    entry_count: usize,
    usable_bytes: u64,
    usable_regions: usize,
    highest_address: u64,
}

impl SummaryBuilder {
    /// Validates one entry and adds it to the summary.
    fn push(&mut self, entry: &MemoryMapEntry, index: usize) -> Result<(), MemoryError> {
        let kind = MemoryType::from_raw(entry.entry_type).ok_or(MemoryError::UnknownEntryType {
            index,
            entry_type: entry.entry_type,
        })?;

        if entry.length == 0 {
            return Err(MemoryError::ZeroLengthEntry { index });
        }

        let end = entry
            .base
            .checked_add(entry.length)
            .ok_or(MemoryError::AddressOverflow { index })?;

        self.entry_count += 1;

        if end > self.highest_address {
            self.highest_address = end;
        }

        if kind == MemoryType::Usable {
            self.usable_bytes = self
                .usable_bytes
                .checked_add(entry.length)
                .ok_or(MemoryError::UsableSizeOverflow)?;

            self.usable_regions += 1;
        }

        Ok(())
    }

    /// Returns the summary, rejecting an empty map.
    fn finish(self) -> Result<MemoryMapSummary, MemoryError> {
        if self.entry_count == 0 {
            return Err(MemoryError::EmptyMemoryMap);
        }

        Ok(MemoryMapSummary {
            entry_count: self.entry_count,
            usable_bytes: self.usable_bytes,
            usable_regions: self.usable_regions,
            highest_address: self.highest_address,
        })
    }
}

/// Validates a memory map that is already readable as a slice.
///
/// This is the testable core: it never dereferences a pointer. Unknown entry
/// types, zero-length regions, wrapping regions and an overflowing usable
/// total are rejected.
pub fn validate_entries(entries: &[MemoryMapEntry]) -> Result<MemoryMapSummary, MemoryError> {
    if entries.is_empty() {
        return Err(MemoryError::EmptyMemoryMap);
    }

    if entries.len() > MAX_MEMORY_MAP_ENTRIES {
        return Err(MemoryError::TooManyEntries {
            count: entries.len() as u64,
        });
    }

    let mut builder = SummaryBuilder::default();

    for (index, entry) in entries.iter().enumerate() {
        builder.push(entry, index)?;
    }

    let summary = builder.finish()?;

    validate_no_overlaps(entries)?;

    Ok(summary)
}

/// Returns true when the Limine protocol guarantees the entry type cannot
/// overlap with any other memory-map entry.
///
/// The protocol guarantees this only for usable and bootloader-reclaimable
/// entries. All other entries (including executable/modules, ACPI,
/// framebuffer and reserved ranges) may be unaligned and may overlap each
/// other, so rejecting those overlaps would reject valid firmware maps.
fn entry_requires_exclusive_mapping(entry: &MemoryMapEntry) -> bool {
    matches!(
        MemoryType::from_raw(entry.entry_type),
        Some(MemoryType::Usable | MemoryType::BootloaderReclaimable)
    )
}

/// Rejects overlaps that violate the Limine memory-map guarantee.
///
/// The entries must already have passed [`SummaryBuilder::push`], so every
/// `base + length` is known to be in range and nonzero and every type is
/// known. Overlaps between two non-usable, non-bootloader-reclaimable entries
/// are accepted.
fn validate_no_overlaps(entries: &[MemoryMapEntry]) -> Result<(), MemoryError> {
    for (second, entry) in entries.iter().enumerate() {
        let end = entry.base + entry.length;
        let second_exclusive = entry_requires_exclusive_mapping(entry);

        for (first, previous) in entries[..second].iter().enumerate() {
            let previous_end = previous.base + previous.length;

            if entry.base < previous_end
                && previous.base < end
                && (second_exclusive || entry_requires_exclusive_mapping(previous))
            {
                return Err(MemoryError::OverlappingEntries { first, second });
            }
        }
    }

    Ok(())
}

/// Returns whether a page lies completely inside one memory-map region.
///
/// The region must be non-empty, the page address must be 4 KiB aligned, and
/// the checked region end must reach at least the page end. A wrapping region
/// or page range is rejected. This check does not inspect the region type; the
/// caller must check `entry_type` separately.
pub const fn region_contains_page(region_base: u64, region_length: u64, page_address: u64) -> bool {
    if region_length == 0 || !page_address.is_multiple_of(PAGE_SIZE) {
        return false;
    }

    let region_end = match region_base.checked_add(region_length) {
        Some(end) => end,
        None => return false,
    };

    let page_end = match page_address.checked_add(PAGE_SIZE) {
        Some(end) => end,
        None => return false,
    };

    region_base <= page_address && page_end <= region_end
}

/// Validates the Limine memory map response.
///
/// # Safety
///
/// `response` must be null or point to a readable and initialized
/// [`MemoryMapResponse`]. When it is non-null, the entry pointer array it
/// describes must hold `entry_count` readable pointers to initialized
/// [`MemoryMapEntry`] values that stay valid for the duration of the call.
pub unsafe fn inspect_limine_memory_map(
    response: *mut MemoryMapResponse,
) -> Result<MemoryMapSummary, MemoryError> {
    let Some(response) = (unsafe { response.as_ref() }) else {
        return Err(MemoryError::NullResponse);
    };

    if response.entry_count == 0 {
        return Err(MemoryError::EmptyMemoryMap);
    }

    if response.entry_count > MAX_MEMORY_MAP_ENTRIES as u64 {
        return Err(MemoryError::TooManyEntries {
            count: response.entry_count,
        });
    }

    if response.entries.is_null() {
        return Err(MemoryError::NullEntryArray);
    }

    let mut builder = SummaryBuilder::default();
    let entry_count = response.entry_count as usize;

    for index in 0..entry_count {
        // Safety: the caller guarantees that the array holds `entry_count`
        // readable pointers and that each pointer is initialized.
        let entry_pointer = unsafe { core::ptr::read_volatile(response.entries.add(index)) };

        let Some(entry) = (unsafe { entry_pointer.as_ref() }) else {
            return Err(MemoryError::NullEntry { index });
        };

        builder.push(entry, index)?;
    }

    let summary = builder.finish()?;

    // The raw response has no contiguous slice. Re-read its already validated
    // pointers in a second bounded pass. Only overlaps involving a usable or
    // bootloader-reclaimable entry violate the Limine protocol guarantee;
    // overlapping non-usable entries are legal and accepted.
    for second in 0..entry_count {
        let second_pointer = unsafe { core::ptr::read_volatile(response.entries.add(second)) };
        let second_entry = unsafe { core::ptr::read_volatile(second_pointer) };
        let second_end = second_entry.base + second_entry.length;
        let second_exclusive = entry_requires_exclusive_mapping(&second_entry);

        for first in 0..second {
            let first_pointer = unsafe { core::ptr::read_volatile(response.entries.add(first)) };
            let first_entry = unsafe { core::ptr::read_volatile(first_pointer) };
            let first_end = first_entry.base + first_entry.length;

            if second_entry.base < first_end
                && first_entry.base < second_end
                && (second_exclusive || entry_requires_exclusive_mapping(&first_entry))
            {
                return Err(MemoryError::OverlappingEntries { first, second });
            }
        }
    }

    Ok(summary)
}

/// Validates an HHDM offset against a validated memory map.
///
/// The offset must be non-zero and page aligned. It must also be able to map
/// the highest physical address of the memory map without wrapping.
pub fn validate_hhdm_offset(offset: u64, highest_address: u64) -> Result<HhdmSummary, MemoryError> {
    if offset == 0 || !offset.is_multiple_of(PAGE_SIZE) {
        return Err(MemoryError::InvalidHhdmOffset);
    }

    if offset.checked_add(highest_address).is_none() {
        return Err(MemoryError::HhdmCoverageOverflow);
    }

    Ok(HhdmSummary { offset })
}

/// Validates the Limine HHDM response against a validated memory map.
///
/// # Safety
///
/// `response` must be null or point to a readable and initialized
/// [`HhdmResponse`] that Limine filled for the HHDM request.
pub unsafe fn inspect_limine_hhdm(
    response: *mut HhdmResponse,
    highest_address: u64,
) -> Result<HhdmSummary, MemoryError> {
    let Some(response) = (unsafe { response.as_ref() }) else {
        return Err(MemoryError::NullResponse);
    };

    validate_hhdm_offset(response.offset, highest_address)
}

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
#[path = "tests.rs"]
mod tests;

#[cfg(test)]
#[path = "failure_tests.rs"]
mod failure_tests;
