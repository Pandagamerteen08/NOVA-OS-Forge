
#![no_std]

//! x86-64 page-table hierarchy definitions.

use nova_memory::page::PageSize;

/// Page-table level, from the root toward the mapped page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageTableLevel {
    /// Page Map Level 5, used only with five-level paging.
    Pml5,
    /// Page Map Level 4.
    Pml4,
    /// Page Directory Pointer Table.
    Pdpt,
    /// Page Directory.
    Pd,
    /// Page Table.
    Pt,
}

impl PageTableLevel {
    /// Returns the number of entries indexed at this level.
    pub const fn entry_count(self) -> usize {
        512
    }

    /// Returns whether this level can contain a leaf mapping of this size.
    pub const fn supports_page_size(self, size: PageSize) -> bool {
        match (self, size) {
            (Self::Pdpt, PageSize::Size1GiB) => true,
            (Self::Pd, PageSize::Size2MiB) => true,
            (Self::Pt, PageSize::Size4KiB) => true,
            _ => false,
        }
    }

    /// Returns the virtual-address index shift for this level.
    pub const fn index_shift(self) -> u8 {
        match self {
            Self::Pml5 => 48,
            Self::Pml4 => 39,
            Self::Pdpt => 30,
            Self::Pd => 21,
            Self::Pt => 12,
        }
    }
}

/// Active x86-64 paging hierarchy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PagingLevels {
    Four,
    Five,
}

impl PagingLevels {
    /// Returns the active number of paging levels.
    pub const fn count(self) -> u8 {
        match self {
            Self::Four => 4,
            Self::Five => 5,
        }
    }

    /// Returns the root table level.
    pub const fn root(self) -> PageTableLevel {
        match self {
            Self::Four => PageTableLevel::Pml4,
            Self::Five => PageTableLevel::Pml5,
        }
    }

    /// Returns the canonical virtual-address width.
    pub const fn virtual_address_bits(self) -> u8 {
        match self {
            Self::Four => 48,
            Self::Five => 57,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_sizes_are_assigned_to_correct_levels() {
        assert!(PageTableLevel::Pt.supports_page_size(PageSize::Size4KiB));
        assert!(PageTableLevel::Pd.supports_page_size(PageSize::Size2MiB));
        assert!(PageTableLevel::Pdpt.supports_page_size(PageSize::Size1GiB));

        assert!(!PageTableLevel::Pml4.supports_page_size(PageSize::Size4KiB));
        assert!(!PageTableLevel::Pd.supports_page_size(PageSize::Size1GiB));
    }

    #[test]
    fn paging_modes_have_correct_widths() {
        assert_eq!(PagingLevels::Four.virtual_address_bits(), 48);
        assert_eq!(PagingLevels::Five.virtual_address_bits(), 57);
    }
}
