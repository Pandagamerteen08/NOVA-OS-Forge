// NOVA OS architecture-independent page-size definitions.

/// Standard page sizes supported by x86-64 paging.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub enum PageSize {
    /// 4 KiB page.
    Size4KiB,
    /// 2 MiB page.
    Size2MiB,
    /// 1 GiB page.
    Size1GiB,
}

impl PageSize {
    /// Returns the size in bytes.
    pub const fn bytes(self) -> u64 {
        match self {
            Self::Size4KiB => 4 * 1024,
            Self::Size2MiB => 2 * 1024 * 1024,
            Self::Size1GiB => 1024 * 1024 * 1024,
        }
    }

    /// Returns whether an address is aligned for this page size.
    pub const fn is_aligned(self, address: u64) -> bool {
        address.is_multiple_of(self.bytes())
    }

    /// Returns the page-size alignment mask.
    pub const fn alignment_mask(self) -> u64 {
        self.bytes() - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_sizes_have_expected_values() {
        assert_eq!(PageSize::Size4KiB.bytes(), 4096);
        assert_eq!(PageSize::Size2MiB.bytes(), 2 * 1024 * 1024);
        assert_eq!(PageSize::Size1GiB.bytes(), 1024 * 1024 * 1024);
    }

    #[test]
    fn page_alignment_is_checked() {
        assert!(PageSize::Size4KiB.is_aligned(0x4000));
        assert!(!PageSize::Size4KiB.is_aligned(0x4001));

        assert!(PageSize::Size2MiB.is_aligned(0x20_0000));
        assert!(!PageSize::Size2MiB.is_aligned(0x21_0000));
    }
}
