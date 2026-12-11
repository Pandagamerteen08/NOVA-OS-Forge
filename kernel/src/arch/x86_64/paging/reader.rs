//! Read-only page-table access through the Limine higher-half direct map.
//!
//! Limine keeps its page tables in bootloader-reclaimable memory and maps
//! physical memory through the HHDM. This module turns a physical table
//! address into one volatile 64-bit read.
//!
//! Every access is checked before it happens:
//!
//! - the table address must be 4 KiB aligned and inside the CPU physical
//!   width;
//! - the complete 4 KiB page must lie inside one memory-map entry of type
//!   `MEMMAP_BOOTLOADER_RECLAIMABLE`;
//! - the HHDM addition must not overflow;
//! - the resulting virtual address must be canonical for the active mode;
//! - the final entry pointer must be 8-byte aligned.
//!
//! The module creates no normal Rust reference to page-table memory and never
//! writes to physical memory.

use nova_boot_protocol::{MEMMAP_BOOTLOADER_RECLAIMABLE, MemoryMapEntry, MemoryMapResponse};
use nova_memory::address::{PhysicalAddress, VirtualAddress, VirtualAddressWidth};
use nova_memory::paging::capabilities::PagingCapabilities;
use nova_memory::paging::reader::{PageTableIndex, PageTableReader};
use nova_memory::{MAX_MEMORY_MAP_ENTRIES, PAGE_SIZE, region_contains_page};

/// Bytes per page-table entry.
const ENTRY_BYTES: u64 = 8;

/// A rejected read through the HHDM.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HhdmReaderError {
    /// The memory-map response pointer is null, empty or too large.
    InvalidMemoryMapResponse,
    /// The memory-map entry array pointer is null.
    NullMemoryMapEntries,
    /// A memory-map entry pointer is null or its range wraps.
    InvalidMemoryMapEntry {
        /// Index of the rejected entry.
        index: u64,
    },
    /// The HHDM offset is zero or not page aligned.
    InvalidHhdmOffset,
    /// The CPU does not report a usable physical address width.
    InvalidPhysicalAddressWidth,
    /// The table address is not 4 KiB aligned.
    InvalidTableAddress {
        /// The rejected physical address.
        address: u64,
    },
    /// The table address was validated with a different physical width.
    PhysicalAddressWidthMismatch {
        /// Width attached to the supplied address.
        address_bits: u8,
        /// Width reported by the CPU.
        expected_bits: u8,
    },
    /// The table address does not fit the reported physical width.
    PhysicalAddressOutOfRange {
        /// The rejected physical address.
        address: u64,
    },
    /// No memory-map entry contains the complete page.
    PageNotInMemoryMap {
        /// The rejected physical address.
        address: u64,
    },
    /// The containing entry is not bootloader-reclaimable memory.
    PageNotBootloaderReclaimable {
        /// The rejected physical address.
        address: u64,
    },
    /// The HHDM offset plus the physical address overflows.
    HhdmAddressOverflow {
        /// The physical address that could not be converted.
        address: u64,
    },
    /// The HHDM virtual address is not canonical for the active mode.
    NonCanonicalVirtualAddress {
        /// The rejected virtual address.
        address: u64,
    },
    /// The final entry pointer is not aligned to 8 bytes.
    InvalidEntryPointer {
        /// The rejected virtual address.
        address: u64,
    },
}

impl HhdmReaderError {
    /// Returns a short diagnostic suitable for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidMemoryMapResponse => "the Limine memory-map response is invalid",
            Self::NullMemoryMapEntries => "the Limine memory-map entry array is null",
            Self::InvalidMemoryMapEntry { .. } => "a Limine memory-map entry is invalid",
            Self::InvalidHhdmOffset => "the HHDM offset is zero or not page aligned",
            Self::InvalidPhysicalAddressWidth => {
                "the CPU reports an unusable physical address width"
            }
            Self::InvalidTableAddress { .. } => "the page-table address is not 4 KiB aligned",
            Self::PhysicalAddressWidthMismatch { .. } => {
                "the page-table address width does not match the CPU"
            }
            Self::PhysicalAddressOutOfRange { .. } => {
                "the page-table address exceeds the supported physical width"
            }
            Self::PageNotInMemoryMap { .. } => {
                "the page-table page is not in the Limine memory map"
            }
            Self::PageNotBootloaderReclaimable { .. } => {
                "the page-table page is not bootloader-reclaimable memory"
            }
            Self::HhdmAddressOverflow { .. } => {
                "the HHDM offset plus the physical address overflows"
            }
            Self::NonCanonicalVirtualAddress { .. } => "the HHDM virtual address is not canonical",
            Self::InvalidEntryPointer { .. } => {
                "the page-table entry pointer is not 8-byte aligned"
            }
        }
    }
}

/// Reads page-table entries through the Limine HHDM.
pub struct HhdmPageTableReader {
    entries: *mut *mut MemoryMapEntry,
    entry_count: usize,
    hhdm_offset: u64,
    physical_address_bits: u8,
    virtual_address_width: VirtualAddressWidth,
}

impl HhdmPageTableReader {
    /// Creates a reader for the page tables that Limine installed.
    ///
    /// The constructor checks the response shape, the HHDM offset and the
    /// reported physical width. It does not read page-table memory.
    ///
    /// # Safety
    ///
    /// `response` must be null, or it must point to a readable and initialized
    /// memory-map response. A non-null entry array must hold `entry_count`
    /// readable pointers to initialized entries, and every entry must stay
    /// valid and unchanged while the reader exists. The kernel guarantees this
    /// before the frame allocator can reclaim bootloader memory.
    pub unsafe fn new(
        response: *mut MemoryMapResponse,
        hhdm_offset: u64,
        capabilities: PagingCapabilities,
        virtual_address_width: VirtualAddressWidth,
    ) -> Result<Self, HhdmReaderError> {
        if response.is_null() {
            return Err(HhdmReaderError::InvalidMemoryMapResponse);
        }

        // Safety: the caller guarantees that a non-null response is readable.
        // The fields are read with `read_volatile`, so no reference to
        // bootloader memory is created.
        let entry_count =
            unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*response).entry_count)) };

        if entry_count == 0 || entry_count > MAX_MEMORY_MAP_ENTRIES as u64 {
            return Err(HhdmReaderError::InvalidMemoryMapResponse);
        }

        // Safety: same guarantee as above.
        let entries = unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*response).entries)) };

        if entries.is_null() {
            return Err(HhdmReaderError::NullMemoryMapEntries);
        }

        if hhdm_offset == 0 || !hhdm_offset.is_multiple_of(PAGE_SIZE) {
            return Err(HhdmReaderError::InvalidHhdmOffset);
        }

        if !capabilities.has_valid_physical_address_width() {
            return Err(HhdmReaderError::InvalidPhysicalAddressWidth);
        }

        Ok(Self {
            entries,
            entry_count: entry_count as usize,
            hhdm_offset,
            physical_address_bits: capabilities.physical_address_bits,
            virtual_address_width,
        })
    }

    /// Converts a physical address to its HHDM virtual address.
    ///
    /// The addition is checked for overflow and the result for canonical
    /// form in the active paging mode.
    pub fn hhdm_virtual_address(&self, physical: u64) -> Result<VirtualAddress, HhdmReaderError> {
        let address = self
            .hhdm_offset
            .checked_add(physical)
            .ok_or(HhdmReaderError::HhdmAddressOverflow { address: physical })?;

        VirtualAddress::new(address, self.virtual_address_width)
            .map_err(|_| HhdmReaderError::NonCanonicalVirtualAddress { address })
    }

    /// Verifies that the complete page starting at `table` is one
    /// bootloader-reclaimable memory region.
    fn check_page_region(&self, table: u64) -> Result<(), HhdmReaderError> {
        for index in 0..self.entry_count {
            // Safety: the constructor verified the array pointer and count,
            // and the caller guarantees that every entry pointer is readable.
            let entry_pointer = unsafe { core::ptr::read_volatile(self.entries.add(index)) };

            if entry_pointer.is_null() {
                return Err(HhdmReaderError::InvalidMemoryMapEntry {
                    index: index as u64,
                });
            }

            // Safety: the pointer is non-null and readable, and
            // `MemoryMapEntry` is `Copy`, so it is read by value. No reference
            // to bootloader memory is created.
            let entry = unsafe { core::ptr::read_volatile(entry_pointer) };

            let entry_end = match entry.base.checked_add(entry.length) {
                Some(end) => end,
                None => {
                    return Err(HhdmReaderError::InvalidMemoryMapEntry {
                        index: index as u64,
                    });
                }
            };

            if entry.base <= table && table < entry_end {
                // The page starts in this entry. It must also end inside it.
                if !region_contains_page(entry.base, entry.length, table) {
                    return Err(HhdmReaderError::PageNotInMemoryMap { address: table });
                }

                if entry.entry_type != MEMMAP_BOOTLOADER_RECLAIMABLE {
                    return Err(HhdmReaderError::PageNotBootloaderReclaimable { address: table });
                }

                return Ok(());
            }
        }

        Err(HhdmReaderError::PageNotInMemoryMap { address: table })
    }
}

impl PageTableReader for HhdmPageTableReader {
    type Error = HhdmReaderError;

    fn read_entry(
        &mut self,
        table: PhysicalAddress,
        index: PageTableIndex,
    ) -> Result<u64, Self::Error> {
        if table.address_bits() != self.physical_address_bits {
            return Err(HhdmReaderError::PhysicalAddressWidthMismatch {
                address_bits: table.address_bits(),
                expected_bits: self.physical_address_bits,
            });
        }

        if !table.is_aligned(PAGE_SIZE) {
            return Err(HhdmReaderError::InvalidTableAddress {
                address: table.get(),
            });
        }

        if PhysicalAddress::new(table.get(), self.physical_address_bits).is_err() {
            return Err(HhdmReaderError::PhysicalAddressOutOfRange {
                address: table.get(),
            });
        }

        self.check_page_region(table.get())?;

        let offset = index.get() as u64 * ENTRY_BYTES;

        let page_virtual = self.hhdm_virtual_address(table.get())?;

        let entry_address =
            page_virtual
                .get()
                .checked_add(offset)
                .ok_or(HhdmReaderError::HhdmAddressOverflow {
                    address: table.get(),
                })?;

        // The page base is page aligned and the offset is below one page, so
        // the entry stays in the same page. Re-check the result anyway.
        if !VirtualAddress::is_canonical_value(entry_address, self.virtual_address_width.bits()) {
            return Err(HhdmReaderError::NonCanonicalVirtualAddress {
                address: entry_address,
            });
        }

        if !entry_address.is_multiple_of(ENTRY_BYTES) {
            return Err(HhdmReaderError::InvalidEntryPointer {
                address: entry_address,
            });
        }

        let pointer = entry_address as *const u64;

        // Safety: the address lies inside a checked bootloader-reclaimable
        // page that the HHDM maps, the offset keeps the read inside that same
        // page, the pointer is 8-byte aligned, and the read is volatile so no
        // reference to the memory is created.
        let value = unsafe { core::ptr::read_volatile(pointer) };

        Ok(value)
    }
}
