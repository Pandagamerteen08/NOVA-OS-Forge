//! x86-64 page-table hierarchy definitions.

use crate::page::PageSize;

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
    ///
    /// x86-64 permits a leaf only in the last level of the walk or as a
    /// large-page leaf in the two levels above it. A 4 KiB page therefore
    /// belongs to the page table, a 2 MiB page to the page directory and a
    /// 1 GiB page to the page-directory pointer table.
    pub const fn supports_page_size(self, size: PageSize) -> bool {
        matches!(
            (self, size),
            (Self::Pdpt, PageSize::Size1GiB)
                | (Self::Pd, PageSize::Size2MiB)
                | (Self::Pt, PageSize::Size4KiB)
        )
    }

    /// Returns whether this level can hold a table pointer to the next level.
    ///
    /// The page table is the last level. A PML5E can point to a table only
    /// when five-level paging is supported; that capability is checked by the
    /// entry validator.
    pub const fn is_intermediate(self) -> bool {
        !matches!(self, Self::Pt)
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
    /// Four-level paging.
    Four,
    /// Five-level paging.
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

        assert!(!PageTableLevel::Pml5.supports_page_size(PageSize::Size4KiB));
        assert!(!PageTableLevel::Pml4.supports_page_size(PageSize::Size4KiB));
        assert!(!PageTableLevel::Pd.supports_page_size(PageSize::Size1GiB));
        assert!(!PageTableLevel::Pt.supports_page_size(PageSize::Size2MiB));
        assert!(!PageTableLevel::Pdpt.supports_page_size(PageSize::Size4KiB));
    }

    #[test]
    fn index_shifts_follow_the_architectural_layout() {
        assert_eq!(PageTableLevel::Pml5.index_shift(), 48);
        assert_eq!(PageTableLevel::Pml4.index_shift(), 39);
        assert_eq!(PageTableLevel::Pdpt.index_shift(), 30);
        assert_eq!(PageTableLevel::Pd.index_shift(), 21);
        assert_eq!(PageTableLevel::Pt.index_shift(), 12);
    }

    #[test]
    fn only_levels_above_the_page_table_are_intermediate() {
        assert!(PageTableLevel::Pml5.is_intermediate());
        assert!(PageTableLevel::Pml4.is_intermediate());
        assert!(PageTableLevel::Pdpt.is_intermediate());
        assert!(PageTableLevel::Pd.is_intermediate());
        assert!(!PageTableLevel::Pt.is_intermediate());
    }

    #[test]
    fn every_level_indexes_512_entries() {
        for level in [
            PageTableLevel::Pml5,
            PageTableLevel::Pml4,
            PageTableLevel::Pdpt,
            PageTableLevel::Pd,
            PageTableLevel::Pt,
        ] {
            assert_eq!(level.entry_count(), 512);
        }
    }

    #[test]
    fn paging_modes_have_correct_roots_and_widths() {
        assert_eq!(PagingLevels::Four.count(), 4);
        assert_eq!(PagingLevels::Four.root(), PageTableLevel::Pml4);
        assert_eq!(PagingLevels::Four.virtual_address_bits(), 48);

        assert_eq!(PagingLevels::Five.count(), 5);
        assert_eq!(PagingLevels::Five.root(), PageTableLevel::Pml5);
        assert_eq!(PagingLevels::Five.virtual_address_bits(), 57);
    }
}
