
#![no_std]

//! x86-64 paging capabilities and active paging state.

use core::arch::asm;
use core::arch::x86_64::{__cpuid, __cpuid_count};

use super::levels::PagingLevels;

/// CPU-supported paging features.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PagingCapabilities {
    pub physical_address_bits: u8,
    pub nx_supported: bool,
    pub page_2m_supported: bool,
    pub page_1g_supported: bool,
    pub five_level_supported: bool,
    pub maximum_basic_leaf: u32,
    pub maximum_extended_leaf: u32,
}

/// Live paging-related control-register state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActivePagingState {
    pub cr0: u64,
    pub cr3: u64,
    pub cr4: u64,
    pub efer: u64,
    pub paging_enabled: bool,
    pub physical_address_extension: bool,
    pub five_level_active: bool,
    pub no_execute_enabled: bool,
    pub long_mode_active: bool,
    pub pcid_enabled: bool,
}

impl ActivePagingState {
    /// Returns the active paging hierarchy.
    pub const fn levels(self) -> PagingLevels {
        if self.five_level_active {
            PagingLevels::Five
        } else {
            PagingLevels::Four
        }
    }
}

impl PagingCapabilities {

    /// Detects paging capabilities using supported CPUID leaves.
    pub fn detect() -> Self {
        let basic = __cpuid(0);
        let extended = __cpuid(0x8000_0000);

        let maximum_basic_leaf = basic.eax;
        let maximum_extended_leaf = extended.eax;

        let leaf1_edx = if maximum_basic_leaf >= 1 {
            __cpuid(1).edx
        } else {
            0
        };

        let leaf7_ecx = if maximum_basic_leaf >= 7 {
            __cpuid_count(7, 0).ecx
        } else {
            0
        };

        let extended1_edx = if maximum_extended_leaf >= 0x8000_0001 {
            __cpuid(0x8000_0001).edx
        } else {
            0
        };

        let physical_address_bits = if maximum_extended_leaf >= 0x8000_0008 {
            (__cpuid(0x8000_0008).eax & 0xff) as u8
        } else {
            0
        };

        Self {
            physical_address_bits,
            nx_supported: (extended1_edx & (1 << 20)) != 0,
            page_2m_supported: (leaf1_edx & (1 << 3)) != 0,
            page_1g_supported: (extended1_edx & (1 << 26)) != 0,
            five_level_supported: (leaf7_ecx & (1 << 16)) != 0,
            maximum_basic_leaf,
            maximum_extended_leaf,
        }
    }

    /// Checks whether the CPU supports a usable physical address width.
    pub const fn has_valid_physical_address_width(self) -> bool {
        self.physical_address_bits >= 32 && self.physical_address_bits <= 52
    }
}

/// Reads the live paging control registers.
///
/// # Safety
///
/// This function executes privileged instructions and must only be called
/// from kernel mode on an x86-64 processor.
pub unsafe fn read_active_state() -> ActivePagingState {
    let cr0: u64;
    let cr3: u64;
    let cr4: u64;
    let efer_low: u32;
    let efer_high: u32;

    unsafe {
        asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack, preserves_flags));
        asm!("mov {}, cr3", out(reg) cr3, options(nomem, nostack, preserves_flags));
        asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags));

        // IA32_EFER is MSR 0xC0000080.
        asm!(
            "rdmsr",
            in("ecx") 0xC000_0080u32,
            out("eax") efer_low,
            out("edx") efer_high,
            options(nomem, nostack, preserves_flags)
        );
    }

    let efer = ((efer_high as u64) << 32) | efer_low as u64;

    ActivePagingState {
        cr0,
        cr3,
        cr4,
        efer,
        paging_enabled: (cr0 & (1 << 31)) != 0,
        physical_address_extension: (cr4 & (1 << 5)) != 0,
        five_level_active: (cr4 & (1 << 12)) != 0,
        no_execute_enabled: (efer & (1 << 11)) != 0,
        long_mode_active: (efer & (1 << 10)) != 0,
        pcid_enabled: (cr4 & (1 << 17)) != 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_width_validation_rejects_invalid_values() {
        let capabilities = PagingCapabilities {
            physical_address_bits: 36,
            nx_supported: true,
            page_2m_supported: true,
            page_1g_supported: false,
            five_level_supported: false,
            maximum_basic_leaf: 7,
            maximum_extended_leaf: 0x8000_0008,
        };

        assert!(capabilities.has_valid_physical_address_width());

        let invalid = PagingCapabilities {
            physical_address_bits: 0,
            ..capabilities
        };

        assert!(!invalid.has_valid_physical_address_width());
    }

    #[test]
    fn active_state_reports_paging_levels() {
        let four_level = ActivePagingState {
            cr0: 0,
            cr3: 0,
            cr4: 0,
            efer: 0,
            paging_enabled: true,
            physical_address_extension: true,
            five_level_active: false,
            no_execute_enabled: true,
            long_mode_active: true,
            pcid_enabled: false,
        };

        assert_eq!(four_level.levels(), PagingLevels::Four);

        let five_level = ActivePagingState {
            five_level_active: true,
            ..four_level
        };

        assert_eq!(five_level.levels(), PagingLevels::Five);
    }
}
