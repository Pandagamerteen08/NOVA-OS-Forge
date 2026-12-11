//! x86-64 page-table entry representation and validation.
//!
//! The module models leaf entries and the non-leaf entries that point to the
//! next table. It never mutates page tables and never installs a mapping. It
//! encodes and decodes one entry so the rules can be proved before any
//! page-table code is allowed to write memory.
//!
//! The address field depends on the entry type and page size:
//!
//! - A non-leaf entry points to the next 4 KiB table. Bits 12 and above are
//!   the table address. Bit 7 is the page-size bit and must be zero.
//! - A 4 KiB PTE uses bits 12 and above. Bit 7 is PAT.
//! - A 2 MiB PDE uses bits 21 and above. Bit 7 is the page-size bit and
//!   bit 12 is PAT.
//! - A 1 GiB PDPTE uses bits 30 and above. Bit 7 is the page-size bit and
//!   bit 12 is PAT.

use crate::address::PhysicalAddress;
use crate::page::PageSize;

use super::capabilities::{MAX_PHYSICAL_ADDRESS_BITS, PagingCapabilities};
use super::flags::PageFlags;
use super::levels::PageTableLevel;

/// Bits 0-11: the low flag field. Bit 7 is PAT in a 4 KiB leaf and the
/// page-size bit in a large leaf.
const LOW_ENTRY_BITS: u64 = 0x0fff;

/// The page-size bit in a 2 MiB or 1 GiB leaf.
const PAGE_SIZE_BIT: u64 = 1 << 7;

/// The PAT bit in a 2 MiB or 1 GiB leaf.
const PAT_LARGE_BIT: u64 = 1 << 12;

/// The no-execute bit.
const NX_BIT: u64 = 1 << 63;

/// Errors encountered while constructing or validating an entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageTableEntryError {
    /// The CPU does not report a usable physical address width.
    InvalidPhysicalAddressWidth,
    /// The physical address exceeds the processor-supported width.
    PhysicalAddressOutOfRange,
    /// The physical address is not aligned to the page size.
    PhysicalAddressUnaligned,
    /// The page size is not supported by this processor.
    UnsupportedPageSize,
    /// The page size cannot be a leaf at this table level.
    InvalidPageTableLevel,
    /// The present bit is not set.
    MissingPresentFlag,
    /// NX was requested but the processor does not support it.
    UnsupportedNoExecute,
    /// A bit that must be zero for this page size is set.
    ReservedBitsSet,
    /// The page-size bit is missing from a large-page leaf.
    InvalidHugePageEncoding,
    /// The page-size bit is set while constructing a table entry.
    PageSizeBitOnIntermediate,
    /// The page-size bit is reserved at PML5 or PML4; no huge page exists there.
    ReservedPageSizeBit,
    /// The entry is a huge-page leaf, not a table pointer.
    HugePageLeafWhereIntermediateExpected,
    /// A page table cannot be referenced from this level.
    IntermediateEntryAtLeafLevel,
    /// The table address is not aligned to a 4 KiB page.
    PageTableAddressUnaligned,
    /// The PAT request does not apply to a table entry; bit 12 is address.
    PatNotApplicableToIntermediate,
    /// Five-level paging is unsupported, so a PML5E is not valid.
    UnsupportedPageTableLevel,
}

impl PageTableEntryError {
    /// Returns a short diagnostic suitable for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidPhysicalAddressWidth => {
                "the CPU reports an unusable physical address width"
            }
            Self::PhysicalAddressOutOfRange => {
                "the physical address exceeds the CPU-supported width"
            }
            Self::PhysicalAddressUnaligned => {
                "the physical address is not aligned to the page size"
            }
            Self::UnsupportedPageSize => "the CPU does not support this page size",
            Self::InvalidPageTableLevel => "the page size cannot be a leaf at this level",
            Self::MissingPresentFlag => "the present bit is not set",
            Self::UnsupportedNoExecute => "NX is set but the CPU does not support it",
            Self::ReservedBitsSet => "reserved bits are set",
            Self::InvalidHugePageEncoding => "the page-size bit is missing from a large-page leaf",
            Self::PageSizeBitOnIntermediate => "the page-size bit is set on a table entry",
            Self::ReservedPageSizeBit => "the page-size bit is reserved at this level",
            Self::HugePageLeafWhereIntermediateExpected => {
                "a huge-page leaf is where a table pointer is required"
            }
            Self::IntermediateEntryAtLeafLevel => "a table pointer is where a leaf is required",
            Self::PageTableAddressUnaligned => "the table address is not 4 KiB aligned",
            Self::PatNotApplicableToIntermediate => "PAT does not apply to a table entry",
            Self::UnsupportedPageTableLevel => "five-level paging is unsupported",
        }
    }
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
    /// The physical address must be aligned to the requested page size and
    /// must fit the processor-supported physical address width. The page-size
    /// bit is derived from `page_size`; the caller must not set
    /// [`PageFlags::PAGE_SIZE`] itself. [`PageFlags::PAT`] is placed at the
    /// hardware position for the selected page size.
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

        if page_size == PageSize::Size2MiB && !capabilities.page_2m_supported {
            return Err(PageTableEntryError::UnsupportedPageSize);
        }

        if page_size == PageSize::Size1GiB && !capabilities.page_1g_supported {
            return Err(PageTableEntryError::UnsupportedPageSize);
        }

        if !page_size.is_aligned(physical_address) {
            return Err(PageTableEntryError::PhysicalAddressUnaligned);
        }

        if PhysicalAddress::new(physical_address, capabilities.physical_address_bits).is_err() {
            return Err(PageTableEntryError::PhysicalAddressOutOfRange);
        }

        if !flags.is_present() {
            return Err(PageTableEntryError::MissingPresentFlag);
        }

        if flags.is_no_execute() && !capabilities.nx_supported {
            return Err(PageTableEntryError::UnsupportedNoExecute);
        }

        // The page-size bit is derived from the page size. A caller that sets
        // it would make the page size ambiguous.
        if flags.intersects(PageFlags::PAGE_SIZE) {
            return Err(PageTableEntryError::InvalidHugePageEncoding);
        }

        let request_mask = LOW_ENTRY_BITS | PageFlags::PAT.bits() | NX_BIT;

        if flags.bits() & !request_mask != 0 {
            return Err(PageTableEntryError::ReservedBitsSet);
        }

        let pat_requested = flags.intersects(PageFlags::PAT);
        let flag_bits = flags.bits() & !PageFlags::PAT.bits() & !PageFlags::PAGE_SIZE.bits();

        // The address is aligned, so its low bits are zero and the flags can
        // be combined with a bitwise OR.
        let mut raw = physical_address | (flag_bits & LOW_ENTRY_BITS);

        if page_size == PageSize::Size4KiB {
            if pat_requested {
                raw |= 1 << 7;
            }
        } else {
            raw |= PAGE_SIZE_BIT;

            if pat_requested {
                raw |= PAT_LARGE_BIT;
            }
        }

        if flags.is_no_execute() {
            raw |= NX_BIT;
        }

        Ok(Self(raw))
    }

    /// Creates an intermediate entry that points to the next page table.
    ///
    /// The address must be 4 KiB aligned and within the CPU physical width.
    /// The page-size bit and the PAT request are rejected. Bit 12 is a normal
    /// address bit in a table entry, not PAT.
    pub fn new_intermediate(
        physical_address: u64,
        flags: PageFlags,
        level: PageTableLevel,
        capabilities: PagingCapabilities,
    ) -> Result<Self, PageTableEntryError> {
        if !capabilities.has_valid_physical_address_width() {
            return Err(PageTableEntryError::InvalidPhysicalAddressWidth);
        }

        if !level.is_intermediate() {
            return Err(PageTableEntryError::IntermediateEntryAtLeafLevel);
        }

        if level == PageTableLevel::Pml5 && !capabilities.five_level_supported {
            return Err(PageTableEntryError::UnsupportedPageTableLevel);
        }

        if !physical_address.is_multiple_of(4096) {
            return Err(PageTableEntryError::PageTableAddressUnaligned);
        }

        if PhysicalAddress::new(physical_address, capabilities.physical_address_bits).is_err() {
            return Err(PageTableEntryError::PhysicalAddressOutOfRange);
        }

        if !flags.is_present() {
            return Err(PageTableEntryError::MissingPresentFlag);
        }

        if flags.is_no_execute() && !capabilities.nx_supported {
            return Err(PageTableEntryError::UnsupportedNoExecute);
        }

        if flags.intersects(PageFlags::PAGE_SIZE) {
            return Err(PageTableEntryError::PageSizeBitOnIntermediate);
        }

        if flags.intersects(PageFlags::PAT) {
            return Err(PageTableEntryError::PatNotApplicableToIntermediate);
        }

        if flags.bits() & !(LOW_ENTRY_BITS | NX_BIT) != 0 {
            return Err(PageTableEntryError::ReservedBitsSet);
        }

        let mut raw = physical_address | (flags.bits() & LOW_ENTRY_BITS);

        if flags.is_no_execute() {
            raw |= NX_BIT;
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

    /// Returns the physical address field for this page size.
    ///
    /// The reserved alignment bits and the large-page PAT bit are excluded.
    pub const fn physical_address(self, page_size: PageSize) -> u64 {
        self.0 & Self::address_mask(page_size, MAX_PHYSICAL_ADDRESS_BITS)
    }

    /// Returns the physical address of the next table.
    ///
    /// This is only meaningful for an intermediate entry. Flags and the NX bit
    /// are excluded, and the result is 4 KiB aligned.
    pub const fn table_address(self) -> u64 {
        self.0 & Self::intermediate_address_mask(MAX_PHYSICAL_ADDRESS_BITS)
    }

    /// Returns the low hardware flag bits.
    ///
    /// Bit 7 is the page-size bit in a large-page entry and the PAT bit in a
    /// 4 KiB leaf entry. Use [`Self::pat`] when the meaning matters.
    pub const fn low_flags(self) -> u16 {
        (self.0 & LOW_ENTRY_BITS) as u16
    }

    /// Returns whether the NX bit is set.
    pub const fn no_execute(self) -> bool {
        (self.0 & NX_BIT) != 0
    }

    /// Returns whether the page-size bit is set.
    ///
    /// This bit is only a page-size indicator in a 2 MiB or 1 GiB leaf. In a
    /// 4 KiB PTE the same bit is PAT.
    pub const fn page_size_bit(self) -> bool {
        (self.0 & PAGE_SIZE_BIT) != 0
    }

    /// Returns whether the PAT attribute is set for this page size.
    pub const fn pat(self, page_size: PageSize) -> bool {
        if matches!(page_size, PageSize::Size4KiB) {
            (self.0 & PAGE_SIZE_BIT) != 0
        } else {
            (self.0 & PAT_LARGE_BIT) != 0
        }
    }

    /// Validates a leaf entry against CPU capabilities and its table level.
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

        if page_size == PageSize::Size2MiB && !capabilities.page_2m_supported {
            return Err(PageTableEntryError::UnsupportedPageSize);
        }

        if page_size == PageSize::Size1GiB && !capabilities.page_1g_supported {
            return Err(PageTableEntryError::UnsupportedPageSize);
        }

        if !self.is_present() {
            return Err(PageTableEntryError::MissingPresentFlag);
        }

        if self.no_execute() && !capabilities.nx_supported {
            return Err(PageTableEntryError::UnsupportedNoExecute);
        }

        let is_large_page = page_size != PageSize::Size4KiB;

        if is_large_page && !self.page_size_bit() {
            return Err(PageTableEntryError::InvalidHugePageEncoding);
        }

        let address_mask = Self::address_mask(page_size, capabilities.physical_address_bits);

        let mut allowed_bits = address_mask | LOW_ENTRY_BITS | NX_BIT;

        if is_large_page {
            // Bit 12 is PAT, not part of the physical address.
            allowed_bits |= PAT_LARGE_BIT;
        }

        if self.0 & !allowed_bits != 0 {
            return Err(PageTableEntryError::ReservedBitsSet);
        }

        let physical_address = self.physical_address(page_size);

        if !page_size.is_aligned(physical_address) {
            return Err(PageTableEntryError::PhysicalAddressUnaligned);
        }

        if PhysicalAddress::new(physical_address, capabilities.physical_address_bits).is_err() {
            return Err(PageTableEntryError::PhysicalAddressOutOfRange);
        }

        Ok(())
    }

    /// Validates a non-leaf entry that points to the next page table.
    ///
    /// The page-size bit means a huge-page leaf at PDPT and PD, so that case
    /// is reported separately. At PML5 and PML4 the bit is reserved. At PT the
    /// bit is PAT, so the level is rejected before the bit is interpreted.
    /// NX is accepted when the CPU reports support. A walker must also check
    /// that EFER.NXE is enabled before it treats the bit as effective.
    pub fn validate_intermediate(
        self,
        level: PageTableLevel,
        capabilities: PagingCapabilities,
    ) -> Result<(), PageTableEntryError> {
        if !capabilities.has_valid_physical_address_width() {
            return Err(PageTableEntryError::InvalidPhysicalAddressWidth);
        }

        if !level.is_intermediate() {
            return Err(PageTableEntryError::IntermediateEntryAtLeafLevel);
        }

        if level == PageTableLevel::Pml5 && !capabilities.five_level_supported {
            return Err(PageTableEntryError::UnsupportedPageTableLevel);
        }

        if !self.is_present() {
            return Err(PageTableEntryError::MissingPresentFlag);
        }

        if self.no_execute() && !capabilities.nx_supported {
            return Err(PageTableEntryError::UnsupportedNoExecute);
        }

        if self.page_size_bit() {
            return match level {
                PageTableLevel::Pml5 | PageTableLevel::Pml4 => {
                    Err(PageTableEntryError::ReservedPageSizeBit)
                }
                PageTableLevel::Pdpt | PageTableLevel::Pd => {
                    Err(PageTableEntryError::HugePageLeafWhereIntermediateExpected)
                }
                PageTableLevel::Pt => Err(PageTableEntryError::IntermediateEntryAtLeafLevel),
            };
        }

        // Bits 62:52 are ignored by hardware in non-leaf entries.
        // Bits 51:MAXPHYADDR are reserved and must remain zero.
        let address_mask = Self::intermediate_address_mask(MAX_PHYSICAL_ADDRESS_BITS);
        let ignored_high_bits = 0x7ff0_0000_0000_0000;
        let allowed_bits = address_mask | LOW_ENTRY_BITS | ignored_high_bits | NX_BIT;

        if self.0 & !allowed_bits != 0 {
            return Err(PageTableEntryError::ReservedBitsSet);
        }

        let table_address = self.table_address();

        if PhysicalAddress::new(table_address, capabilities.physical_address_bits).is_err() {
            return Err(PageTableEntryError::PhysicalAddressOutOfRange);
        }

        Ok(())
    }

    /// Returns the physical address mask for a page size and address width.
    const fn address_mask(page_size: PageSize, physical_address_bits: u8) -> u64 {
        let bits = if physical_address_bits > MAX_PHYSICAL_ADDRESS_BITS {
            MAX_PHYSICAL_ADDRESS_BITS
        } else {
            physical_address_bits
        };

        let upper_bits = if bits >= 64 {
            u64::MAX
        } else {
            (1u64 << bits) - 1
        };

        upper_bits & !page_size.alignment_mask()
    }

    /// Returns the address mask for a non-leaf table pointer.
    const fn intermediate_address_mask(physical_address_bits: u8) -> u64 {
        let bits = if physical_address_bits > MAX_PHYSICAL_ADDRESS_BITS {
            MAX_PHYSICAL_ADDRESS_BITS
        } else {
            physical_address_bits
        };

        let upper_bits = if bits >= 64 {
            u64::MAX
        } else {
            (1u64 << bits) - 1
        };

        upper_bits & !LOW_ENTRY_BITS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capabilities(bits: u8, nx: bool, one_gib: bool) -> PagingCapabilities {
        PagingCapabilities {
            physical_address_bits: bits,
            nx_supported: nx,
            page_2m_supported: true,
            page_1g_supported: one_gib,
            five_level_supported: false,
            pcid_supported: false,
        }
    }

    fn test_capabilities() -> PagingCapabilities {
        capabilities(36, true, true)
    }

    fn create(
        address: u64,
        flags: PageFlags,
        size: PageSize,
        level: PageTableLevel,
    ) -> Result<PageTableEntry, PageTableEntryError> {
        PageTableEntry::new_leaf(address, flags, size, level, test_capabilities())
    }

    // ------------------------------------------------------------
    // 4 KiB entries
    // ------------------------------------------------------------

    #[test]
    fn creates_and_decodes_a_4k_entry() {
        let entry = create(
            0x4000,
            PageFlags::PRESENT | PageFlags::WRITABLE | PageFlags::USER,
            PageSize::Size4KiB,
            PageTableLevel::Pt,
        )
        .expect("the 4 KiB entry is valid");

        assert!(entry.is_present());
        assert_eq!(entry.physical_address(PageSize::Size4KiB), 0x4000);
        assert!(!entry.page_size_bit());
        assert!(!entry.pat(PageSize::Size4KiB));
        assert!(!entry.no_execute());

        assert_eq!(
            entry.validate_leaf(PageSize::Size4KiB, PageTableLevel::Pt, test_capabilities()),
            Ok(())
        );
    }

    #[test]
    fn rejects_an_unaligned_4k_address() {
        assert_eq!(
            create(
                0x1001,
                PageFlags::PRESENT,
                PageSize::Size4KiB,
                PageTableLevel::Pt
            ),
            Err(PageTableEntryError::PhysicalAddressUnaligned)
        );
    }

    #[test]
    fn rejects_a_4k_page_size_request_bit() {
        assert_eq!(
            create(
                0x1000,
                PageFlags::PRESENT | PageFlags::PAGE_SIZE,
                PageSize::Size4KiB,
                PageTableLevel::Pt
            ),
            Err(PageTableEntryError::InvalidHugePageEncoding)
        );
    }

    #[test]
    fn encodes_4k_pat_at_bit_7() {
        let entry = create(
            0x1000,
            PageFlags::PRESENT | PageFlags::PAT,
            PageSize::Size4KiB,
            PageTableLevel::Pt,
        )
        .expect("the 4 KiB entry is valid");

        assert_eq!(entry.raw() & (1 << 7), 1 << 7);
        assert_eq!(entry.physical_address(PageSize::Size4KiB), 0x1000);
        assert!(entry.pat(PageSize::Size4KiB));
        assert_eq!(
            entry.validate_leaf(PageSize::Size4KiB, PageTableLevel::Pt, test_capabilities()),
            Ok(())
        );
    }

    #[test]
    fn a_4k_pat_bit_is_not_a_page_size_indicator() {
        // The raw entry has bit 7 set, but at the page-table level that bit
        // is PAT and must validate as a 4 KiB leaf.
        let entry = PageTableEntry::from_raw(0x1000 | 1 | (1 << 7));

        assert!(entry.page_size_bit());
        assert!(entry.pat(PageSize::Size4KiB));

        assert_eq!(
            entry.validate_leaf(PageSize::Size4KiB, PageTableLevel::Pt, test_capabilities()),
            Ok(())
        );
    }

    // ------------------------------------------------------------
    // 2 MiB entries
    // ------------------------------------------------------------

    #[test]
    fn creates_and_decodes_a_2m_entry() {
        let entry = create(
            0x20_0000,
            PageFlags::PRESENT | PageFlags::WRITABLE,
            PageSize::Size2MiB,
            PageTableLevel::Pd,
        )
        .expect("the 2 MiB entry is valid");

        assert!(entry.page_size_bit());
        assert_eq!(entry.physical_address(PageSize::Size2MiB), 0x20_0000);
        assert!(!entry.pat(PageSize::Size2MiB));

        assert_eq!(
            entry.validate_leaf(PageSize::Size2MiB, PageTableLevel::Pd, test_capabilities()),
            Ok(())
        );
    }

    #[test]
    fn rejects_an_unaligned_2m_address() {
        assert_eq!(
            create(
                0x20_1000,
                PageFlags::PRESENT,
                PageSize::Size2MiB,
                PageTableLevel::Pd
            ),
            Err(PageTableEntryError::PhysicalAddressUnaligned)
        );
    }

    #[test]
    fn encodes_2m_pat_at_bit_12_and_excludes_it_from_the_address() {
        let entry = create(
            0x20_0000,
            PageFlags::PRESENT | PageFlags::PAT,
            PageSize::Size2MiB,
            PageTableLevel::Pd,
        )
        .expect("the 2 MiB entry is valid");

        assert_ne!(entry.raw() & (1 << 12), 0);
        assert_eq!(entry.physical_address(PageSize::Size2MiB), 0x20_0000);
        assert!(entry.pat(PageSize::Size2MiB));
        assert_eq!(
            entry.validate_leaf(PageSize::Size2MiB, PageTableLevel::Pd, test_capabilities()),
            Ok(())
        );
    }

    #[test]
    fn rejects_reserved_lower_bits_in_a_2m_entry() {
        let entry = PageTableEntry::from_raw(0x20_0000 | 1 | (1 << 7) | (1 << 13));

        assert_eq!(
            entry.validate_leaf(PageSize::Size2MiB, PageTableLevel::Pd, test_capabilities()),
            Err(PageTableEntryError::ReservedBitsSet)
        );
    }

    #[test]
    fn rejects_a_2m_entry_without_the_page_size_bit() {
        let entry = PageTableEntry::from_raw(0x20_0000 | 1);

        assert_eq!(
            entry.validate_leaf(PageSize::Size2MiB, PageTableLevel::Pd, test_capabilities()),
            Err(PageTableEntryError::InvalidHugePageEncoding)
        );
    }

    // ------------------------------------------------------------
    // 1 GiB entries
    // ------------------------------------------------------------

    #[test]
    fn creates_and_decodes_a_1g_entry() {
        let entry = create(
            0x4000_0000,
            PageFlags::PRESENT | PageFlags::WRITABLE,
            PageSize::Size1GiB,
            PageTableLevel::Pdpt,
        )
        .expect("the 1 GiB entry is valid");

        assert!(entry.page_size_bit());
        assert_eq!(entry.physical_address(PageSize::Size1GiB), 0x4000_0000);
        assert_eq!(
            entry.validate_leaf(
                PageSize::Size1GiB,
                PageTableLevel::Pdpt,
                test_capabilities()
            ),
            Ok(())
        );
    }

    #[test]
    fn rejects_an_unaligned_1g_address() {
        assert_eq!(
            create(
                0x4000_1000,
                PageFlags::PRESENT,
                PageSize::Size1GiB,
                PageTableLevel::Pdpt
            ),
            Err(PageTableEntryError::PhysicalAddressUnaligned)
        );
    }

    #[test]
    fn encodes_1g_pat_at_bit_12_and_excludes_it_from_the_address() {
        let entry = create(
            0x4000_0000,
            PageFlags::PRESENT | PageFlags::PAT,
            PageSize::Size1GiB,
            PageTableLevel::Pdpt,
        )
        .expect("the 1 GiB entry is valid");

        assert_ne!(entry.raw() & (1 << 12), 0);
        assert_eq!(entry.physical_address(PageSize::Size1GiB), 0x4000_0000);
        assert!(entry.pat(PageSize::Size1GiB));
        assert_eq!(
            entry.validate_leaf(
                PageSize::Size1GiB,
                PageTableLevel::Pdpt,
                test_capabilities()
            ),
            Ok(())
        );
    }

    #[test]
    fn rejects_reserved_bits_in_a_1g_entry() {
        let entry = PageTableEntry::from_raw(0x4000_0000 | 1 | (1 << 7) | (1 << 20));

        assert_eq!(
            entry.validate_leaf(
                PageSize::Size1GiB,
                PageTableLevel::Pdpt,
                test_capabilities()
            ),
            Err(PageTableEntryError::ReservedBitsSet)
        );
    }

    #[test]
    fn rejects_1g_when_the_cpu_does_not_support_it() {
        let capabilities = capabilities(36, true, false);

        assert_eq!(
            PageTableEntry::new_leaf(
                0x4000_0000,
                PageFlags::PRESENT,
                PageSize::Size1GiB,
                PageTableLevel::Pdpt,
                capabilities,
            ),
            Err(PageTableEntryError::UnsupportedPageSize)
        );
    }

    // ------------------------------------------------------------
    // Page-size and level combinations
    // ------------------------------------------------------------

    #[test]
    fn rejects_invalid_page_size_and_level_combinations() {
        assert_eq!(
            create(
                0x1000,
                PageFlags::PRESENT,
                PageSize::Size4KiB,
                PageTableLevel::Pd
            ),
            Err(PageTableEntryError::InvalidPageTableLevel)
        );

        assert_eq!(
            create(
                0x20_0000,
                PageFlags::PRESENT,
                PageSize::Size2MiB,
                PageTableLevel::Pt
            ),
            Err(PageTableEntryError::InvalidPageTableLevel)
        );

        assert_eq!(
            create(
                0x4000_0000,
                PageFlags::PRESENT,
                PageSize::Size1GiB,
                PageTableLevel::Pd
            ),
            Err(PageTableEntryError::InvalidPageTableLevel)
        );
    }

    // ------------------------------------------------------------
    // Physical address width
    // ------------------------------------------------------------

    #[test]
    fn rejects_an_invalid_physical_address_width() {
        let capabilities = capabilities(0, true, true);

        assert_eq!(
            PageTableEntry::new_leaf(
                0x1000,
                PageFlags::PRESENT,
                PageSize::Size4KiB,
                PageTableLevel::Pt,
                capabilities,
            ),
            Err(PageTableEntryError::InvalidPhysicalAddressWidth)
        );

        assert_eq!(
            PageTableEntry::from_raw(0x1001).validate_leaf(
                PageSize::Size4KiB,
                PageTableLevel::Pt,
                capabilities,
            ),
            Err(PageTableEntryError::InvalidPhysicalAddressWidth)
        );
    }

    #[test]
    fn rejects_an_address_above_the_physical_width_on_creation() {
        let capabilities = capabilities(36, true, true);

        assert_eq!(
            PageTableEntry::new_leaf(
                1 << 36,
                PageFlags::PRESENT,
                PageSize::Size4KiB,
                PageTableLevel::Pt,
                capabilities,
            ),
            Err(PageTableEntryError::PhysicalAddressOutOfRange)
        );
    }

    #[test]
    fn rejects_address_bits_above_the_physical_width_on_validation() {
        let entry = PageTableEntry::from_raw(0x1000 | 1 | (1 << 40));

        assert_eq!(
            entry.validate_leaf(PageSize::Size4KiB, PageTableLevel::Pt, test_capabilities()),
            Err(PageTableEntryError::ReservedBitsSet)
        );
    }

    #[test]
    fn accepts_the_highest_address_below_the_width_limit() {
        let capabilities = capabilities(52, true, true);
        let address = (1u64 << 52) - 4096;

        let entry = PageTableEntry::new_leaf(
            address,
            PageFlags::PRESENT,
            PageSize::Size4KiB,
            PageTableLevel::Pt,
            capabilities,
        )
        .expect("the address is inside the supported width");

        assert_eq!(entry.physical_address(PageSize::Size4KiB), address);
    }

    // ------------------------------------------------------------
    // Present and NX handling
    // ------------------------------------------------------------

    #[test]
    fn rejects_an_entry_without_the_present_bit() {
        assert_eq!(
            create(
                0x1000,
                PageFlags::WRITABLE,
                PageSize::Size4KiB,
                PageTableLevel::Pt
            ),
            Err(PageTableEntryError::MissingPresentFlag)
        );

        assert_eq!(
            PageTableEntry::from_raw(0x1000 | (1 << 1)).validate_leaf(
                PageSize::Size4KiB,
                PageTableLevel::Pt,
                test_capabilities(),
            ),
            Err(PageTableEntryError::MissingPresentFlag)
        );
    }

    #[test]
    fn accepts_nx_when_the_cpu_supports_it() {
        let entry = create(
            0x1000,
            PageFlags::PRESENT | PageFlags::NO_EXECUTE,
            PageSize::Size4KiB,
            PageTableLevel::Pt,
        )
        .expect("NX is supported");

        assert!(entry.no_execute());
        assert_eq!(entry.physical_address(PageSize::Size4KiB), 0x1000);
        assert_eq!(
            entry.validate_leaf(PageSize::Size4KiB, PageTableLevel::Pt, test_capabilities()),
            Ok(())
        );
    }

    #[test]
    fn rejects_nx_when_the_cpu_does_not_support_it() {
        let capabilities = capabilities(36, false, true);

        assert_eq!(
            PageTableEntry::new_leaf(
                0x1000,
                PageFlags::PRESENT | PageFlags::NO_EXECUTE,
                PageSize::Size4KiB,
                PageTableLevel::Pt,
                capabilities,
            ),
            Err(PageTableEntryError::UnsupportedNoExecute)
        );

        assert_eq!(
            PageTableEntry::from_raw(0x1000 | 1 | (1 << 63)).validate_leaf(
                PageSize::Size4KiB,
                PageTableLevel::Pt,
                capabilities,
            ),
            Err(PageTableEntryError::UnsupportedNoExecute)
        );
    }

    #[test]
    fn rejects_reserved_address_holes_and_high_bits() {
        // Bits 52-62 are reserved on every x86-64 processor.
        let entry = PageTableEntry::from_raw(0x1000 | 1 | (1 << 55));

        assert_eq!(
            entry.validate_leaf(PageSize::Size4KiB, PageTableLevel::Pt, test_capabilities()),
            Err(PageTableEntryError::ReservedBitsSet)
        );
    }

    #[test]
    fn rejects_unknown_flag_bits_on_creation() {
        assert_eq!(
            create(
                0x1000,
                PageFlags::PRESENT | PageFlags::from_bits_retain(1 << 20),
                PageSize::Size4KiB,
                PageTableLevel::Pt
            ),
            Err(PageTableEntryError::ReservedBitsSet)
        );
    }
}

#[cfg(test)]
mod intermediate_tests {
    use super::*;

    const TABLE: u64 = 0x20_0000;

    fn capabilities(bits: u8, nx: bool, five_level: bool) -> PagingCapabilities {
        PagingCapabilities {
            physical_address_bits: bits,
            nx_supported: nx,
            page_2m_supported: true,
            page_1g_supported: true,
            five_level_supported: five_level,
            pcid_supported: false,
        }
    }

    fn supported() -> PagingCapabilities {
        capabilities(52, true, true)
    }

    fn create(level: PageTableLevel) -> Result<PageTableEntry, PageTableEntryError> {
        PageTableEntry::new_intermediate(TABLE, PageFlags::PRESENT, level, supported())
    }

    #[test]
    fn accepts_valid_intermediate_encodings_at_every_table_level() {
        for level in [
            PageTableLevel::Pml5,
            PageTableLevel::Pml4,
            PageTableLevel::Pdpt,
            PageTableLevel::Pd,
        ] {
            let entry = create(level).expect("the intermediate entry is valid");

            assert!(entry.is_present());
            assert_eq!(entry.table_address(), TABLE);
            assert_eq!(entry.validate_intermediate(level, supported()), Ok(()));
        }
    }

    #[test]
    fn table_address_excludes_flags_and_nx() {
        let entry = PageTableEntry::new_intermediate(
            TABLE,
            PageFlags::PRESENT
                | PageFlags::WRITABLE
                | PageFlags::USER
                | PageFlags::ACCESSED
                | PageFlags::DIRTY
                | PageFlags::GLOBAL
                | PageFlags::NO_EXECUTE,
            PageTableLevel::Pml4,
            supported(),
        )
        .expect("the intermediate entry is valid");

        assert_eq!(entry.table_address(), TABLE);
    }

    #[test]
    fn rejects_a_missing_present_bit() {
        assert_eq!(
            PageTableEntry::new_intermediate(
                TABLE,
                PageFlags::WRITABLE,
                PageTableLevel::Pml4,
                supported(),
            ),
            Err(PageTableEntryError::MissingPresentFlag)
        );

        assert_eq!(
            PageTableEntry::from_raw(TABLE)
                .validate_intermediate(PageTableLevel::Pml4, supported(),),
            Err(PageTableEntryError::MissingPresentFlag)
        );
    }

    #[test]
    fn rejects_an_address_above_the_physical_width() {
        let capabilities = capabilities(36, true, true);

        assert_eq!(
            PageTableEntry::new_intermediate(
                1 << 36,
                PageFlags::PRESENT,
                PageTableLevel::Pml4,
                capabilities,
            ),
            Err(PageTableEntryError::PhysicalAddressOutOfRange)
        );

        assert_eq!(
            PageTableEntry::from_raw((1 << 40) | 1)
                .validate_intermediate(PageTableLevel::Pml4, capabilities,),
            Err(PageTableEntryError::PhysicalAddressOutOfRange)
        );
    }

    #[test]
    fn rejects_an_invalid_physical_address_width() {
        let capabilities = capabilities(0, true, true);

        assert_eq!(
            PageTableEntry::new_intermediate(
                TABLE,
                PageFlags::PRESENT,
                PageTableLevel::Pml4,
                capabilities,
            ),
            Err(PageTableEntryError::InvalidPhysicalAddressWidth)
        );

        assert_eq!(
            PageTableEntry::from_raw(TABLE | 1)
                .validate_intermediate(PageTableLevel::Pml4, capabilities,),
            Err(PageTableEntryError::InvalidPhysicalAddressWidth)
        );
    }

    #[test]
    fn rejects_a_misaligned_table_address() {
        assert_eq!(
            PageTableEntry::new_intermediate(
                TABLE | 1,
                PageFlags::PRESENT,
                PageTableLevel::Pml4,
                supported(),
            ),
            Err(PageTableEntryError::PageTableAddressUnaligned)
        );
    }

    #[test]
    fn allows_ignored_high_bits_in_intermediate_entries() {
        let entry =
            PageTableEntry::from_raw(TABLE | 1 | (1 << 52) | (1 << 58) | (1 << 59) | (1 << 62));

        assert_eq!(entry.table_address(), TABLE);
        assert_eq!(
            entry.validate_intermediate(PageTableLevel::Pml4, supported()),
            Ok(())
        );
    }

    #[test]
    fn rejects_nx_without_support() {
        let capabilities = capabilities(52, false, true);

        assert_eq!(
            PageTableEntry::new_intermediate(
                TABLE,
                PageFlags::PRESENT | PageFlags::NO_EXECUTE,
                PageTableLevel::Pml4,
                capabilities,
            ),
            Err(PageTableEntryError::UnsupportedNoExecute)
        );

        assert_eq!(
            PageTableEntry::from_raw(TABLE | 1 | (1 << 63))
                .validate_intermediate(PageTableLevel::Pml4, capabilities,),
            Err(PageTableEntryError::UnsupportedNoExecute)
        );
    }

    #[test]
    fn accepts_nx_when_supported() {
        let entry = PageTableEntry::new_intermediate(
            TABLE,
            PageFlags::PRESENT | PageFlags::NO_EXECUTE,
            PageTableLevel::Pml4,
            supported(),
        )
        .expect("NX is supported");

        assert!(entry.no_execute());
        assert_eq!(entry.table_address(), TABLE);
        assert_eq!(
            entry.validate_intermediate(PageTableLevel::Pml4, supported()),
            Ok(())
        );
    }

    #[test]
    fn rejects_the_page_size_bit_at_pml5_and_pml4() {
        for level in [PageTableLevel::Pml5, PageTableLevel::Pml4] {
            assert_eq!(
                PageTableEntry::from_raw(TABLE | 1 | (1 << 7))
                    .validate_intermediate(level, supported(),),
                Err(PageTableEntryError::ReservedPageSizeBit)
            );
        }
    }

    #[test]
    fn reports_huge_page_leaves_at_pdpt_and_pd() {
        for level in [PageTableLevel::Pdpt, PageTableLevel::Pd] {
            assert_eq!(
                PageTableEntry::from_raw(TABLE | 1 | (1 << 7))
                    .validate_intermediate(level, supported(),),
                Err(PageTableEntryError::HugePageLeafWhereIntermediateExpected)
            );
        }
    }

    #[test]
    fn rejects_the_page_size_flag_when_constructing_an_intermediate_entry() {
        assert_eq!(
            PageTableEntry::new_intermediate(
                TABLE,
                PageFlags::PRESENT | PageFlags::PAGE_SIZE,
                PageTableLevel::Pml4,
                supported(),
            ),
            Err(PageTableEntryError::PageSizeBitOnIntermediate)
        );
    }

    #[test]
    fn rejects_an_intermediate_entry_at_the_page_table_level() {
        assert_eq!(
            PageTableEntry::from_raw(TABLE | 1)
                .validate_intermediate(PageTableLevel::Pt, supported(),),
            Err(PageTableEntryError::IntermediateEntryAtLeafLevel)
        );

        // Bit 7 is PAT in a 4 KiB PTE. It must not be read as a page-size bit.
        assert_eq!(
            PageTableEntry::from_raw(TABLE | 1 | (1 << 7))
                .validate_intermediate(PageTableLevel::Pt, supported(),),
            Err(PageTableEntryError::IntermediateEntryAtLeafLevel)
        );
    }

    #[test]
    fn rejects_pml5_without_five_level_support() {
        let capabilities = capabilities(52, true, false);

        assert_eq!(
            PageTableEntry::new_intermediate(
                TABLE,
                PageFlags::PRESENT,
                PageTableLevel::Pml5,
                capabilities,
            ),
            Err(PageTableEntryError::UnsupportedPageTableLevel)
        );

        assert_eq!(
            PageTableEntry::from_raw(TABLE | 1)
                .validate_intermediate(PageTableLevel::Pml5, capabilities,),
            Err(PageTableEntryError::UnsupportedPageTableLevel)
        );
    }

    #[test]
    fn rejects_a_pat_request_on_an_intermediate_entry() {
        assert_eq!(
            PageTableEntry::new_intermediate(
                TABLE,
                PageFlags::PRESENT | PageFlags::PAT,
                PageTableLevel::Pml4,
                supported(),
            ),
            Err(PageTableEntryError::PatNotApplicableToIntermediate)
        );
    }

    #[test]
    fn bit_12_is_an_address_bit_in_an_intermediate_entry() {
        let entry = PageTableEntry::from_raw(TABLE | 1 | (1 << 12));

        assert_eq!(entry.table_address(), TABLE | (1 << 12));
        assert_eq!(
            entry.validate_intermediate(PageTableLevel::Pdpt, supported()),
            Ok(())
        );
    }

    #[test]
    fn allows_ignored_and_available_low_bits() {
        let entry = PageTableEntry::from_raw(
            TABLE | 1 | (1 << 6) | (1 << 8) | (1 << 9) | (1 << 10) | (1 << 11),
        );

        assert_eq!(
            entry.validate_intermediate(PageTableLevel::Pml4, supported()),
            Ok(())
        );
    }

    #[test]
    fn accepts_the_highest_address_below_the_width_limit() {
        let capabilities = capabilities(52, true, true);
        let address = (1u64 << 52) - 4096;

        let entry = PageTableEntry::new_intermediate(
            address,
            PageFlags::PRESENT,
            PageTableLevel::Pml4,
            capabilities,
        )
        .expect("the address is inside the supported width");

        assert_eq!(entry.table_address(), address);
    }

    #[test]
    fn huge_page_leaves_remain_valid_as_leaves() {
        let one_gib = PageTableEntry::new_leaf(
            0x4000_0000,
            PageFlags::PRESENT,
            PageSize::Size1GiB,
            PageTableLevel::Pdpt,
            supported(),
        )
        .expect("the 1 GiB leaf is valid");

        assert_eq!(
            one_gib.validate_intermediate(PageTableLevel::Pdpt, supported()),
            Err(PageTableEntryError::HugePageLeafWhereIntermediateExpected)
        );
        assert_eq!(
            one_gib.validate_leaf(PageSize::Size1GiB, PageTableLevel::Pdpt, supported()),
            Ok(())
        );

        let two_mib = PageTableEntry::new_leaf(
            0x20_0000,
            PageFlags::PRESENT,
            PageSize::Size2MiB,
            PageTableLevel::Pd,
            supported(),
        )
        .expect("the 2 MiB leaf is valid");

        assert_eq!(
            two_mib.validate_intermediate(PageTableLevel::Pd, supported()),
            Err(PageTableEntryError::HugePageLeafWhereIntermediateExpected)
        );
        assert_eq!(
            two_mib.validate_leaf(PageSize::Size2MiB, PageTableLevel::Pd, supported()),
            Ok(())
        );
    }

    #[test]
    fn every_entry_error_has_a_description() {
        let errors = [
            PageTableEntryError::InvalidPhysicalAddressWidth,
            PageTableEntryError::PhysicalAddressOutOfRange,
            PageTableEntryError::PhysicalAddressUnaligned,
            PageTableEntryError::UnsupportedPageSize,
            PageTableEntryError::InvalidPageTableLevel,
            PageTableEntryError::MissingPresentFlag,
            PageTableEntryError::UnsupportedNoExecute,
            PageTableEntryError::ReservedBitsSet,
            PageTableEntryError::InvalidHugePageEncoding,
            PageTableEntryError::PageSizeBitOnIntermediate,
            PageTableEntryError::ReservedPageSizeBit,
            PageTableEntryError::HugePageLeafWhereIntermediateExpected,
            PageTableEntryError::IntermediateEntryAtLeafLevel,
            PageTableEntryError::PageTableAddressUnaligned,
            PageTableEntryError::PatNotApplicableToIntermediate,
            PageTableEntryError::UnsupportedPageTableLevel,
        ];

        for error in errors {
            assert!(!error.description().is_empty());
        }
    }
}
