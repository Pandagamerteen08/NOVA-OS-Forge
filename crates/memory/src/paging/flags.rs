//! x86-64 page-table flags and access permissions.
//!
//! [`PageFlags`] holds raw hardware bits. [`PagePermissions`] is the logical
//! request that a caller makes. The conversion between them is fallible,
//! because the no-execute permission cannot be represented on a processor
//! without NX support.

/// x86-64 page-table entry flags.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(transparent)]
pub struct PageFlags(u64);

impl PageFlags {
    /// Present bit.
    pub const PRESENT: Self = Self(1 << 0);
    /// Writable bit.
    pub const WRITABLE: Self = Self(1 << 1);
    /// User-accessible bit.
    pub const USER: Self = Self(1 << 2);
    /// Write-through caching bit.
    pub const WRITE_THROUGH: Self = Self(1 << 3);
    /// Cache-disable bit.
    pub const CACHE_DISABLE: Self = Self(1 << 4);
    /// Accessed bit.
    pub const ACCESSED: Self = Self(1 << 5);
    /// Dirty bit.
    pub const DIRTY: Self = Self(1 << 6);
    /// Page-size bit in a 2 MiB or 1 GiB leaf entry.
    ///
    /// The same bit is the PAT bit in a 4 KiB leaf entry. It is not a generic
    /// "huge page" flag and must be interpreted together with the page size.
    pub const PAGE_SIZE: Self = Self(1 << 7);
    /// Global translation bit.
    pub const GLOBAL: Self = Self(1 << 8);
    /// Page-attribute table request.
    ///
    /// On a 2 MiB or 1 GiB leaf the hardware PAT bit is bit 12. On a 4 KiB
    /// leaf the hardware PAT bit is bit 7, which is why this constant is a
    /// request that [`crate::paging::entry::PageTableEntry::new_leaf`]
    /// encodes at the correct position.
    pub const PAT: Self = Self(1 << 12);
    /// No-execute bit.
    pub const NO_EXECUTE: Self = Self(1 << 63);

    /// Returns an empty flag set.
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Constructs flags from raw bits.
    ///
    /// This does not validate whether the current CPU supports every bit.
    pub const fn from_bits_retain(bits: u64) -> Self {
        Self(bits)
    }

    /// Returns the raw flag bits.
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Returns true if all bits in `other` are set.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns true if any bit in `other` is set.
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    /// Adds flags.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Removes flags.
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// Returns whether the mapping is present.
    pub const fn is_present(self) -> bool {
        self.contains(Self::PRESENT)
    }

    /// Returns whether the mapping is writable.
    pub const fn is_writable(self) -> bool {
        self.contains(Self::WRITABLE)
    }

    /// Returns whether the mapping is user accessible.
    pub const fn is_user_accessible(self) -> bool {
        self.contains(Self::USER)
    }

    /// Returns whether execution is disabled.
    pub const fn is_no_execute(self) -> bool {
        self.contains(Self::NO_EXECUTE)
    }
}

impl core::ops::BitOr for PageFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl core::ops::BitOrAssign for PageFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl core::ops::BitAnd for PageFlags {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

/// A permission request that cannot be represented by the hardware.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageFlagError {
    /// Non-executable memory was requested, but the CPU has no NX support.
    NoExecuteUnsupported,
}

impl PageFlagError {
    /// Returns a short diagnostic suitable for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::NoExecuteUnsupported => {
                "no-execute permission requires NX support, which the CPU does not report"
            }
        }
    }
}

/// Cache behaviour selected for one leaf mapping.
///
/// The PAT bit in a page-table leaf selects a PAT entry together with PWT and
/// PCD. NOVA keeps PWT and PCD clear, so [`Self::Uncacheable`] selects PAT
/// entry 4. Early boot programs that entry to uncacheable before any device
/// window is mapped.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageCacheMode {
    /// Normal write-back memory. This is PAT entry 0 with PWT and PCD clear.
    WriteBack,
    /// Device memory with caching disabled. This is PAT entry 4.
    Uncacheable,
}

impl PageCacheMode {
    /// Returns the extra page-table flags for this mode.
    pub const fn to_flags(self) -> PageFlags {
        match self {
            Self::WriteBack => PageFlags::empty(),
            Self::Uncacheable => PageFlags::PAT,
        }
    }
}

/// Logical access permissions for a page mapping.
///
/// Read access is implicit for present mappings on x86-64. Execute permission
/// is represented by the inverse of the NX bit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PagePermissions {
    /// The mapping is writable.
    pub writable: bool,
    /// The mapping is accessible from user mode.
    pub user_accessible: bool,
    /// The mapping is executable.
    pub executable: bool,
}

impl PagePermissions {
    /// Kernel read-only, non-executable permissions.
    pub const KERNEL_READ_ONLY: Self = Self {
        writable: false,
        user_accessible: false,
        executable: false,
    };

    /// Kernel read/write, non-executable permissions.
    pub const KERNEL_READ_WRITE: Self = Self {
        writable: true,
        user_accessible: false,
        executable: false,
    };

    /// Kernel read/execute permissions.
    pub const KERNEL_READ_EXECUTE: Self = Self {
        writable: false,
        user_accessible: false,
        executable: true,
    };

    /// Converts logical permissions into hardware flags.
    ///
    /// Returns [`PageFlagError::NoExecuteUnsupported`] when a non-executable
    /// mapping is requested on a processor without NX support. The NX bit is
    /// never set silently in that case.
    pub const fn to_flags(self, nx_supported: bool) -> Result<PageFlags, PageFlagError> {
        if !self.executable && !nx_supported {
            return Err(PageFlagError::NoExecuteUnsupported);
        }

        let mut flags = PageFlags::PRESENT;

        if self.writable {
            flags = flags.union(PageFlags::WRITABLE);
        }

        if self.user_accessible {
            flags = flags.union(PageFlags::USER);
        }

        if !self.executable {
            flags = flags.union(PageFlags::NO_EXECUTE);
        }

        Ok(flags)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_can_be_combined() {
        let flags = PageFlags::PRESENT | PageFlags::WRITABLE | PageFlags::USER;

        assert!(flags.is_present());
        assert!(flags.is_writable());
        assert!(flags.is_user_accessible());
        assert!(!flags.is_no_execute());
    }

    #[test]
    fn flags_can_be_removed() {
        let flags = (PageFlags::PRESENT | PageFlags::WRITABLE).without(PageFlags::WRITABLE);

        assert!(flags.is_present());
        assert!(!flags.is_writable());
    }

    #[test]
    fn raw_bits_are_preserved() {
        let raw = PageFlags::from_bits_retain(0x8000_0000_0000_0023);

        assert_eq!(raw.bits(), 0x8000_0000_0000_0023);
        assert!(raw.is_no_execute());
    }

    #[test]
    fn cache_modes_select_the_expected_extra_flags() {
        assert_eq!(PageCacheMode::WriteBack.to_flags(), PageFlags::empty());
        assert_eq!(PageCacheMode::Uncacheable.to_flags(), PageFlags::PAT);
    }

    #[test]
    fn permissions_translate_to_hardware_flags() {
        let flags = PagePermissions::KERNEL_READ_ONLY
            .to_flags(true)
            .expect("NX is supported");

        assert!(flags.is_present());
        assert!(!flags.is_writable());
        assert!(flags.is_no_execute());
    }

    #[test]
    fn executable_permissions_do_not_set_nx() {
        let flags = PagePermissions::KERNEL_READ_EXECUTE
            .to_flags(true)
            .expect("NX is supported");

        assert!(!flags.is_no_execute());
    }

    #[test]
    fn executable_permissions_work_without_nx() {
        let flags = PagePermissions::KERNEL_READ_EXECUTE
            .to_flags(false)
            .expect("an executable mapping does not need NX");

        assert!(!flags.is_no_execute());
    }

    #[test]
    fn non_executable_permissions_fail_without_nx() {
        assert_eq!(
            PagePermissions::KERNEL_READ_ONLY.to_flags(false),
            Err(PageFlagError::NoExecuteUnsupported)
        );
        assert_eq!(
            PagePermissions::KERNEL_READ_WRITE.to_flags(false),
            Err(PageFlagError::NoExecuteUnsupported)
        );
    }

    #[test]
    fn flag_error_has_a_description() {
        assert!(!PageFlagError::NoExecuteUnsupported.description().is_empty());
    }
}
