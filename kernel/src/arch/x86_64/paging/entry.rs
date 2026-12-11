
#![no_std]

//! x86-64 page-table entry representation and validation.

use nova_memory::{
    address::PhysicalAddress,
    page::PageSize,
};

use super::{
    capabilities::PagingCapabilities,
    flags::PageFlags,
    levels::PageTableLevel,
};

const ADDRESS_FIELD_MASK: u64 = 0x000f_ffff_ffff_f000;
const NX_BIT: u64 = 1 << 63;
const HUGE_PAGE_BIT: u64 = 1 << 7;
const LOW_ENTRY_BITS: u64 = 0x0fff;

/// Errors encountered while constructing or validating an entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageTableEntryError {
    InvalidPhysicalAddressWidth,
    PhysicalAddressOutOfRange,
    PhysicalAddressUnaligned,
    UnsupportedPageSize,
    InvalidPageTableLevel,
    MissingPresentFlag,
    UnsupportedNoExecute,
    ReservedBitsSet,
    InvalidHugePageEncoding,
}

/// A raw 64-bit x86-64 page-table entry.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(transparent)]
pub struct PageTableEntry(u64);

impl PageTableEntry {
    /// Creates an empty entry.
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Creates a leaf mapping.
    ///
    /// The physical address must be aligned to the requested page size.
    /// Large-page encoding is applied automatically.
    pub fn new_leaf(
        physical_address: u64,
        flags: PageFlags,
        page_size: PageSize,
        level: PageTableLevel,
        capabilities: PagingCapabilities,
    ) -> Result<Self, PageTableEntryError> {
        if !capabilities.has_valid_physical_address_width() {
            return Err(PageTableEntryError::InvalidPhysicalAddressWidth);
        }

        if !level.supports_page_size(page_size) {
            return Err(PageTableEntryError::InvalidPageTableLevel);
        }

        match page_size {
            PageSize::Size2MiB if !capabilities.page_2m_supported => {
                return Err(PageTableEntryError::UnsupportedPageSize);
            }
            PageSize::Size1GiB if !capabilities.page_1g_supported => {
                return Err(PageTableEntryError::UnsupportedPageSize);
            }
            _ => {}
        }

        if !page_size.is_aligned(physical_address) {
            return Err(PageTableEntryError::PhysicalAddressUnaligned);
        }

        PhysicalAddress::new(physical_address, capabilities.physical_address_bits)
            .map_err(|_| PageTableEntryError::PhysicalAddressOutOfRange)?;

        if !flags.is_present() {
            return Err(PageTableEntryError::MissingPresentFlag);
        }

        if flags.is_no_execute() && !capabilities.nx_supported {
            return Err(PageTableEntryError::UnsupportedNoExecute);
        }

        if page_size == PageSize::Size4KiB && flags.intersects(PageFlags::HUGE_PAGE) {
            return Err(PageTableEntryError::InvalidHugePageEncoding);
        }

        let address = physical_address & ADDRESS_FIELD_MASK;
        let mut raw = address | flags.bits();

        if page_size != PageSize::Size4KiB {
            raw |= HUGE_PAGE_BIT;
        }

        Ok(Self(raw))
    }

    /// Constructs an entry from its raw hardware representation.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the raw 64-bit representation.
    pub const fn raw(self) -> u64 {
        self.0
    }

    /// Returns whether the entry is present.
    pub const fn is_present(self) -> bool {
        (self.0 & 1) != 0
    }

    /// Returns the physical address field.
    pub const fn physical_address(self) -> u64 {
        self.0 & ADDRESS_FIELD_MASK
    }

    /// Returns the low hardware flag bits.
    ///
    /// Bit 7 is the page-size bit in large-page entries and the PAT bit
    /// in a 4 KiB leaf entry. Interpret it according to the entry level.
    pub const fn low_flags(self) -> u16 {
        (self.0 & LOW_ENTRY_BITS) as u16
    }

    /// Returns whether the NX bit is set.
    pub const fn no_execute(self) -> bool {
        (self.0 & NX_BIT) != 0
    }

    /// Validates a leaf entry against CPU capabilities and its location.
    pub fn validate_leaf(
        self,
        page_size: PageSize,
        level: PageTableLevel,
        capabilities: PagingCapabilities,
    ) -> Result<(), PageTableEntryError> {
        if !capabilities.has_valid_physical_address_width() {
            return Err(PageTableEntryError::InvalidPhysicalAddressWidth);
        }

        if !level.supports_page_size(page_size) {
            return Err(PageTableEntryError::InvalidPageTableLevel);
        }

        match page_size {
            PageSize::Size2MiB if !capabilities.page_2m_supported => {
                return Err(PageTableEntryError::UnsupportedPageSize);
            }
            PageSize::Size1GiB if !capabilities.page_1g_supported => {
                return Err(PageTableEntryError::UnsupportedPageSize);
            }
            _ => {}
        }

        if !self.is_present() {
            return Err(PageTableEntryError::MissingPresentFlag);
        }

        if self.no_execute() && !capabilities.nx_supported {
            return Err(PageTableEntryError::UnsupportedNoExecute);
        }

        let physical_bits = capabilities.physical_address_bits;
        let valid_address_mask = ((1u64 << physical_bits) - 1) & ADDRESS_FIELD_MASK;

        let allowed_bits = valid_address_mask | LOW_ENTRY_BITS | NX_BIT;

        if (self.0 & !allowed_bits) != 0 {
            return Err(PageTableEntryError::ReservedBitsSet);
        }

        let is_large_page = page_size != PageSize::Size4KiB;
        let large_bit_set = (self.0 & HUGE_PAGE_BIT) != 0;

        if is_large_page && !large_bit_set {
            return Err(PageTableEntryError::InvalidHugePageEncoding);
        }

        if self.physical_address() & page_size.alignment_mask() != 0 {
            return Err(PageTableEntryError::PhysicalAddressUnaligned);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_capabilities() -> PagingCapabilities {
        PagingCapabilities {
            physical_address_bits: 36,
            nx_supported: true,
            page_2m_supported: true,
            page_1g_supported: true,
            five_level_supported: false,
            maximum_basic_leaf: 7,
            maximum_extended_leaf: 0x8000_0008,
        }
    }

    #[test]
    fn creates_and_validates_4k_entry() {
        let entry = PageTableEntry::new_leaf(
            0x4000,
            PageFlags::PRESENT | PageFlags::WRITABLE,
            PageSize::Size4KiB,
            PageTableLevel::Pt,
            test_capabilities(),
        )
        .unwrap();

        assert!(entry.is_present());
        assert_eq!(entry.physical_address(), 0x4000);

        assert!(entry
            .validate_leaf(PageSize::Size4KiB, PageTableLevel::Pt, test_capabilities())
            .is_ok());
    }

    #[test]
    fn creates_large_page_entry() {
        let entry = PageTableEntry::new_leaf(
            0x20_0000,
            PageFlags::PRESENT | PageFlags::WRITABLE,
            PageSize::Size2MiB,
            PageTableLevel::Pd,
            test_capabilities(),
        )
        .unwrap();

        assert_ne!(entry.raw() & HUGE_PAGE_BIT, 0);

        assert!(entry
            .validate_leaf(PageSize::Size2MiB, PageTableLevel::Pd, test_capabilities())
            .is_ok());
    }

    #[test]
    fn rejects_unaligned_large_page() {
        let result = PageTableEntry::new_leaf(
            0x20_1000,
            PageFlags::PRESENT,
            PageSize::Size2MiB,
            PageTableLevel::Pd,
            test_capabilities(),
        );

        assert_eq!(
            result,
            Err(PageTableEntryError::PhysicalAddressUnaligned)
        );
    }

    #[test]
    fn rejects_unsupported_nx() {
        let capabilities = PagingCapabilities {
            nx_supported: false,
            ..test_capabilities()
        };

        let result = PageTableEntry::new_leaf(
            0x4000,
            PageFlags::PRESENT | PageFlags::NO_EXECUTE,
            PageSize::Size4KiB,
            PageTableLevel::Pt,
            capabilities,
        );

        assert_eq!(
            result,
            Err(PageTableEntryError::UnsupportedNoExecute)
        );
    }

    #[test]
    fn rejects_wrong_page_table_level() {
        let result = PageTableEntry::new_leaf(
            0x4000,
            PageFlags::PRESENT,
            PageSize::Size4KiB,
            PageTableLevel::Pd,
            test_capabilities(),
        );

        assert_eq!(
            result,
            Err(PageTableEntryError::InvalidPageTableLevel)
        );
    }
}
