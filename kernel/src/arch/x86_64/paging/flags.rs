
#![no_std]

//! x86-64 page-table flags and access permissions.

/// x86-64 page-table entry flags.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(transparent)]
pub struct PageFlags(u64);

impl PageFlags {
    pub const PRESENT: Self = Self(1 << 0);
    pub const WRITABLE: Self = Self(1 << 1);
    pub const USER: Self = Self(1 << 2);
    pub const WRITE_THROUGH: Self = Self(1 << 3);
    pub const CACHE_DISABLE: Self = Self(1 << 4);
    pub const ACCESSED: Self = Self(1 << 5);
    pub const DIRTY: Self = Self(1 << 6);
    pub const HUGE_PAGE: Self = Self(1 << 7);
    pub const GLOBAL: Self = Self(1 << 8);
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

/// Logical access permissions for a page mapping.
///
/// Read access is implicit for present mappings on x86-64.
/// Execute permission is represented by the inverse of the NX bit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PagePermissions {
    pub writable: bool,
    pub user_accessible: bool,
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
    /// The caller must separately verify NX support before using a
    /// non-executable mapping on a CPU without NX support.
    pub const fn to_flags(self) -> PageFlags {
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

        flags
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
    }

    #[test]
    fn flags_can_be_removed() {
        let flags = (PageFlags::PRESENT | PageFlags::WRITABLE)
            .without(PageFlags::WRITABLE);

        assert!(flags.is_present());
        assert!(!flags.is_writable());
    }

    #[test]
    fn permissions_translate_to_hardware_flags() {
        let flags = PagePermissions::KERNEL_READ_ONLY.to_flags();

        assert!(flags.is_present());
        assert!(!flags.is_writable());
        assert!(flags.is_no_execute());
    }

    #[test]
    fn executable_permissions_do_not_set_nx() {
        let flags = PagePermissions::KERNEL_READ_EXECUTE.to_flags();

        assert!(!flags.is_no_execute());
    }
}
