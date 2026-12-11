//! CPU paging capabilities and active paging-state validation.
//!
//! The decoding here is pure: the kernel collects the CPUID leaves and the
//! control-register values, then calls these functions. This keeps every rule
//! testable without executing privileged instructions.

use crate::address::PhysicalAddress;

use super::levels::PagingLevels;

/// Smallest physical address width that NOVA accepts.
pub const MIN_PHYSICAL_ADDRESS_BITS: u8 = 32;

/// Largest physical address width that x86-64 defines.
pub const MAX_PHYSICAL_ADDRESS_BITS: u8 = 52;

/// CPUID values that describe paging capabilities.
///
/// The kernel fills a value only when the corresponding leaf exists. A missing
/// leaf must be reported as zero.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CpuidPagingLeaves {
    /// Highest basic CPUID leaf.
    pub maximum_basic_leaf: u32,
    /// Highest extended CPUID leaf.
    pub maximum_extended_leaf: u32,
    /// CPUID leaf 1, ECX.
    pub leaf1_ecx: u32,
    /// CPUID leaf 7, subleaf 0, ECX.
    pub leaf7_ecx: u32,
    /// CPUID leaf 0x8000_0001, EDX.
    pub extended1_edx: u32,
    /// CPUID leaf 0x8000_0008, EAX.
    pub extended8_eax: u32,
}

/// CPU-supported paging features.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PagingCapabilities {
    /// Physical address width from CPUID leaf 0x8000_0008.
    pub physical_address_bits: u8,
    /// NX is supported (extended leaf 0x8000_0001, EDX bit 20).
    pub nx_supported: bool,
    /// 2 MiB pages are supported. This is part of the x86-64 baseline.
    pub page_2m_supported: bool,
    /// 1 GiB pages are supported (extended leaf 0x8000_0001, EDX bit 26).
    pub page_1g_supported: bool,
    /// Five-level paging is supported (leaf 7, subleaf 0, ECX bit 16).
    pub five_level_supported: bool,
    /// PCID is supported (leaf 1, ECX bit 17).
    pub pcid_supported: bool,
}

impl PagingCapabilities {
    /// Decodes paging capabilities from collected CPUID values.
    ///
    /// A capability is reported only when its leaf exists. The 2 MiB page
    /// size is part of the x86-64 paging baseline, so it does not depend on
    /// the legacy PSE bit in CPUID leaf 1.
    pub const fn decode(leaves: CpuidPagingLeaves) -> Self {
        let has_leaf1 = leaves.maximum_basic_leaf >= 1;
        let has_leaf7 = leaves.maximum_basic_leaf >= 7;
        let has_extended1 = leaves.maximum_extended_leaf >= 0x8000_0001;
        let has_extended8 = leaves.maximum_extended_leaf >= 0x8000_0008;

        let physical_address_bits = if has_extended8 {
            (leaves.extended8_eax & 0xff) as u8
        } else {
            0
        };

        let extended1_edx = if has_extended1 {
            leaves.extended1_edx
        } else {
            0
        };

        let leaf1_ecx = if has_leaf1 { leaves.leaf1_ecx } else { 0 };
        let leaf7_ecx = if has_leaf7 { leaves.leaf7_ecx } else { 0 };

        Self {
            physical_address_bits,
            nx_supported: (extended1_edx & (1 << 20)) != 0,
            page_2m_supported: true,
            page_1g_supported: (extended1_edx & (1 << 26)) != 0,
            five_level_supported: (leaf7_ecx & (1 << 16)) != 0,
            pcid_supported: (leaf1_ecx & (1 << 17)) != 0,
        }
    }

    /// Checks whether the processor reports a usable physical address width.
    pub const fn has_valid_physical_address_width(self) -> bool {
        self.physical_address_bits >= MIN_PHYSICAL_ADDRESS_BITS
            && self.physical_address_bits <= MAX_PHYSICAL_ADDRESS_BITS
    }
}

/// Live paging-related control-register state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActivePagingState {
    /// CR0.
    pub cr0: u64,
    /// CR3, including the PCID field when PCIDE is active.
    pub cr3: u64,
    /// CR4.
    pub cr4: u64,
    /// IA32_EFER.
    pub efer: u64,
    /// CR0.PG.
    pub paging_enabled: bool,
    /// CR4.PAE.
    pub physical_address_extension: bool,
    /// CR4.LA57.
    pub five_level_active: bool,
    /// EFER.NXE.
    pub no_execute_enabled: bool,
    /// EFER.LMA.
    pub long_mode_active: bool,
    /// CR4.PCIDE.
    pub pcid_enabled: bool,
}

/// A live paging state that does not match the processor or x86-64 rules.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PagingStateError {
    /// The CPU does not report a usable physical address width.
    InvalidPhysicalAddressWidth,
    /// Paging is not enabled.
    PagingDisabled,
    /// PAE is not enabled, which x86-64 paging requires.
    PaeDisabled,
    /// The processor is not in long mode.
    LongModeInactive,
    /// Five-level paging is active but the CPU does not support it.
    FiveLevelUnsupported,
    /// NXE is enabled but the CPU does not support NX.
    NoExecuteUnsupported,
    /// PCIDE is enabled but the CPU does not support PCID.
    PcidUnsupported,
}

impl PagingStateError {
    /// Returns a short diagnostic suitable for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidPhysicalAddressWidth => {
                "the CPU reports an unusable physical address width"
            }
            Self::PagingDisabled => "paging is not enabled",
            Self::PaeDisabled => "PAE is not enabled",
            Self::LongModeInactive => "the processor is not in long mode",
            Self::FiveLevelUnsupported => "five-level paging is active but unsupported",
            Self::NoExecuteUnsupported => "NXE is enabled but NX is unsupported",
            Self::PcidUnsupported => "PCIDE is enabled but PCID is unsupported",
        }
    }
}

/// Mask for the page-table address in CR3.
///
/// Bits 0-11 hold the PCID when PCIDE is enabled. When PCIDE is disabled,
/// bits 3 and 4 are the PWT and PCD control bits. Both cases are handled by
/// removing the low 12 bits instead of interpreting them as an address.
pub const CR3_ADDRESS_MASK: u64 = !0x0fff;

/// A CR3 value that does not describe a usable root page table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RootTableAddressError {
    /// The CPU does not report a usable physical address width.
    InvalidPhysicalAddressWidth,
    /// The page-table address is zero.
    NullRootAddress,
    /// The page-table address does not fit the reported physical width.
    RootOutsidePhysicalWidth {
        /// The rejected page-table address.
        address: u64,
    },
    /// The page-table address is not 4 KiB aligned.
    UnalignedRootAddress {
        /// The rejected page-table address.
        address: u64,
    },
}

impl RootTableAddressError {
    /// Returns a short diagnostic suitable for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidPhysicalAddressWidth => {
                "the CPU reports an unusable physical address width"
            }
            Self::NullRootAddress => "the CR3 page-table address is zero",
            Self::RootOutsidePhysicalWidth { .. } => {
                "the CR3 page-table address exceeds the supported physical width"
            }
            Self::UnalignedRootAddress { .. } => "the CR3 page-table address is not 4 KiB aligned",
        }
    }
}

impl ActivePagingState {
    /// Decodes the active state from control-register values.
    pub const fn from_registers(cr0: u64, cr3: u64, cr4: u64, efer: u64) -> Self {
        Self {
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

    /// Returns the active paging hierarchy.
    pub const fn levels(self) -> PagingLevels {
        if self.five_level_active {
            PagingLevels::Five
        } else {
            PagingLevels::Four
        }
    }

    /// Derives the physical root table address from CR3.
    ///
    /// CR3 is not a physical address. The low 12 bits are the PCID or the
    /// PWT/PCD control bits, so they are removed. The remaining value must fit
    /// the CPU-reported physical width, must not be zero and must be 4 KiB
    /// aligned. No control register is read or written here.
    pub const fn root_table_address(
        self,
        capabilities: PagingCapabilities,
    ) -> Result<PhysicalAddress, RootTableAddressError> {
        if !capabilities.has_valid_physical_address_width() {
            return Err(RootTableAddressError::InvalidPhysicalAddressWidth);
        }

        let address = self.cr3 & CR3_ADDRESS_MASK;

        if address == 0 {
            return Err(RootTableAddressError::NullRootAddress);
        }

        let physical = match PhysicalAddress::new(address, capabilities.physical_address_bits) {
            Ok(physical) => physical,
            Err(_) => {
                return Err(RootTableAddressError::RootOutsidePhysicalWidth { address });
            }
        };

        if !physical.is_aligned(4096) {
            return Err(RootTableAddressError::UnalignedRootAddress { address });
        }

        Ok(physical)
    }

    /// Validates the active state against the processor capabilities.
    ///
    /// NOVA runs in long mode, so paging, PAE and LMA must all be active.
    /// Optional facilities may be active only when CPUID reports them.
    pub const fn validate(self, capabilities: PagingCapabilities) -> Result<(), PagingStateError> {
        if !capabilities.has_valid_physical_address_width() {
            return Err(PagingStateError::InvalidPhysicalAddressWidth);
        }

        if !self.paging_enabled {
            return Err(PagingStateError::PagingDisabled);
        }

        if !self.physical_address_extension {
            return Err(PagingStateError::PaeDisabled);
        }

        if !self.long_mode_active {
            return Err(PagingStateError::LongModeInactive);
        }

        if self.five_level_active && !capabilities.five_level_supported {
            return Err(PagingStateError::FiveLevelUnsupported);
        }

        if self.no_execute_enabled && !capabilities.nx_supported {
            return Err(PagingStateError::NoExecuteUnsupported);
        }

        if self.pcid_enabled && !capabilities.pcid_supported {
            return Err(PagingStateError::PcidUnsupported);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves() -> CpuidPagingLeaves {
        CpuidPagingLeaves {
            maximum_basic_leaf: 7,
            maximum_extended_leaf: 0x8000_0008,
            leaf1_ecx: 1 << 17,
            leaf7_ecx: 1 << 16,
            extended1_edx: (1 << 20) | (1 << 26),
            extended8_eax: 40,
        }
    }

    fn capabilities() -> PagingCapabilities {
        PagingCapabilities::decode(leaves())
    }

    fn valid_state() -> ActivePagingState {
        // CR0.PG, CR4.PAE, EFER.LME and EFER.LMA.
        ActivePagingState::from_registers(
            1 << 31,
            0x10_2000,
            1 << 5,
            (1 << 8) | (1 << 10) | (1 << 11),
        )
    }

    #[test]
    fn decodes_every_reported_capability() {
        let capabilities = capabilities();

        assert_eq!(capabilities.physical_address_bits, 40);
        assert!(capabilities.nx_supported);
        assert!(capabilities.page_2m_supported);
        assert!(capabilities.page_1g_supported);
        assert!(capabilities.five_level_supported);
        assert!(capabilities.pcid_supported);
    }

    #[test]
    fn decodes_absent_optional_capabilities() {
        let capabilities = PagingCapabilities::decode(CpuidPagingLeaves {
            maximum_basic_leaf: 7,
            maximum_extended_leaf: 0x8000_0008,
            ..CpuidPagingLeaves::default()
        });

        assert_eq!(capabilities.physical_address_bits, 0);
        assert!(!capabilities.nx_supported);
        assert!(!capabilities.page_1g_supported);
        assert!(!capabilities.five_level_supported);
        assert!(!capabilities.pcid_supported);

        // 2 MiB support is baseline for x86-64. It does not require a CPUID
        // bit and stays available even when the decoder sees no features.
        assert!(capabilities.page_2m_supported);
    }

    #[test]
    fn missing_extended_leaves_report_no_features() {
        let capabilities = PagingCapabilities::decode(CpuidPagingLeaves {
            maximum_basic_leaf: 1,
            maximum_extended_leaf: 0x8000_0000,
            leaf1_ecx: u32::MAX,
            leaf7_ecx: u32::MAX,
            extended1_edx: u32::MAX,
            extended8_eax: u32::MAX,
        });

        assert_eq!(capabilities.physical_address_bits, 0);
        assert!(!capabilities.nx_supported);
        assert!(!capabilities.page_1g_supported);
        assert!(!capabilities.five_level_supported);

        // Leaf 1 exists here, so PCID is still decoded.
        assert!(capabilities.pcid_supported);
    }

    #[test]
    fn missing_leaf_seven_reports_no_la57() {
        let capabilities = PagingCapabilities::decode(CpuidPagingLeaves {
            maximum_basic_leaf: 6,
            maximum_extended_leaf: 0x8000_0001,
            leaf7_ecx: u32::MAX,
            ..CpuidPagingLeaves::default()
        });

        assert!(!capabilities.five_level_supported);
    }

    #[test]
    fn physical_width_validation_accepts_architectural_range() {
        assert!(
            !PagingCapabilities {
                physical_address_bits: 31,
                ..capabilities()
            }
            .has_valid_physical_address_width()
        );

        for bits in [32, 36, 40, 52] {
            assert!(
                PagingCapabilities {
                    physical_address_bits: bits,
                    ..capabilities()
                }
                .has_valid_physical_address_width()
            );
        }

        assert!(
            !PagingCapabilities {
                physical_address_bits: 53,
                ..capabilities()
            }
            .has_valid_physical_address_width()
        );
    }

    #[test]
    fn decodes_control_register_state() {
        let state = valid_state();

        assert!(state.paging_enabled);
        assert!(state.physical_address_extension);
        assert!(state.long_mode_active);
        assert!(state.no_execute_enabled);
        assert!(!state.five_level_active);
        assert!(!state.pcid_enabled);
        assert_eq!(state.levels(), PagingLevels::Four);
    }

    #[test]
    fn accepts_a_consistent_four_level_state() {
        assert_eq!(valid_state().validate(capabilities()), Ok(()));
    }

    #[test]
    fn accepts_five_level_paging_when_supported() {
        let state = ActivePagingState {
            five_level_active: true,
            ..valid_state()
        };

        assert_eq!(state.levels(), PagingLevels::Five);
        assert_eq!(state.validate(capabilities()), Ok(()));
    }

    #[test]
    fn rejects_five_level_paging_when_unsupported() {
        let state = ActivePagingState {
            five_level_active: true,
            ..valid_state()
        };
        let capabilities = PagingCapabilities {
            five_level_supported: false,
            ..capabilities()
        };

        assert_eq!(
            state.validate(capabilities),
            Err(PagingStateError::FiveLevelUnsupported)
        );
    }

    #[test]
    fn rejects_paging_that_is_not_active() {
        assert_eq!(
            valid_state().validate(PagingCapabilities { ..capabilities() }),
            Ok(())
        );

        let state = ActivePagingState {
            paging_enabled: false,
            ..valid_state()
        };

        assert_eq!(
            state.validate(capabilities()),
            Err(PagingStateError::PagingDisabled)
        );
    }

    #[test]
    fn rejects_missing_pae() {
        let state = ActivePagingState {
            physical_address_extension: false,
            ..valid_state()
        };

        assert_eq!(
            state.validate(capabilities()),
            Err(PagingStateError::PaeDisabled)
        );
    }

    #[test]
    fn rejects_a_processor_that_is_not_in_long_mode() {
        let state = ActivePagingState {
            long_mode_active: false,
            ..valid_state()
        };

        assert_eq!(
            state.validate(capabilities()),
            Err(PagingStateError::LongModeInactive)
        );
    }

    #[test]
    fn rejects_nxe_without_nx_support() {
        let capabilities = PagingCapabilities {
            nx_supported: false,
            ..capabilities()
        };

        assert_eq!(
            valid_state().validate(capabilities),
            Err(PagingStateError::NoExecuteUnsupported)
        );
    }

    #[test]
    fn accepts_nxe_disabled_without_nx_support() {
        let mut state = valid_state();
        state.no_execute_enabled = false;

        let capabilities = PagingCapabilities {
            nx_supported: false,
            ..capabilities()
        };

        assert_eq!(state.validate(capabilities), Ok(()));
    }

    #[test]
    fn rejects_pcide_without_pcid_support() {
        let state = ActivePagingState {
            pcid_enabled: true,
            ..valid_state()
        };
        let capabilities = PagingCapabilities {
            pcid_supported: false,
            ..capabilities()
        };

        assert_eq!(
            state.validate(capabilities),
            Err(PagingStateError::PcidUnsupported)
        );
    }

    #[test]
    fn accepts_pcide_when_supported() {
        let state = ActivePagingState {
            pcid_enabled: true,
            ..valid_state()
        };

        assert_eq!(state.validate(capabilities()), Ok(()));
    }

    #[test]
    fn rejects_an_unusable_physical_address_width() {
        let capabilities = PagingCapabilities {
            physical_address_bits: 0,
            ..capabilities()
        };

        assert_eq!(
            valid_state().validate(capabilities),
            Err(PagingStateError::InvalidPhysicalAddressWidth)
        );
    }

    #[test]
    fn every_state_error_has_a_description() {
        let errors = [
            PagingStateError::InvalidPhysicalAddressWidth,
            PagingStateError::PagingDisabled,
            PagingStateError::PaeDisabled,
            PagingStateError::LongModeInactive,
            PagingStateError::FiveLevelUnsupported,
            PagingStateError::NoExecuteUnsupported,
            PagingStateError::PcidUnsupported,
        ];

        for error in errors {
            assert!(!error.description().is_empty());
        }
    }

    #[test]
    fn cr3_root_drops_control_bits_when_pcide_is_disabled() {
        // CR3 bits 3 and 4 are PWT and PCD when PCIDE is disabled.
        let state =
            ActivePagingState::from_registers(1 << 31, 0x10_2018, 1 << 5, (1 << 10) | (1 << 11));

        let root = state
            .root_table_address(capabilities())
            .expect("the root address is valid");

        assert_eq!(root.get(), 0x10_2000);
        assert_eq!(root.address_bits(), 40);
    }

    #[test]
    fn cr3_root_drops_the_pcid() {
        let state = ActivePagingState::from_registers(
            1 << 31,
            0x20_0000 | 0x0abc,
            (1 << 5) | (1 << 17),
            (1 << 10) | (1 << 11),
        );

        let root = state
            .root_table_address(capabilities())
            .expect("the root address is valid");

        assert_eq!(root.get(), 0x20_0000);
    }

    #[test]
    fn cr3_root_rejects_a_null_address() {
        let state = ActivePagingState::from_registers(1 << 31, 0x7, 1 << 5, 1 << 10);

        assert_eq!(
            state.root_table_address(capabilities()),
            Err(RootTableAddressError::NullRootAddress)
        );
    }

    #[test]
    fn cr3_root_rejects_an_address_above_the_physical_width() {
        let state = ActivePagingState::from_registers(1 << 31, 1 << 40, 1 << 5, 1 << 10);

        assert_eq!(
            state.root_table_address(capabilities()),
            Err(RootTableAddressError::RootOutsidePhysicalWidth { address: 1 << 40 })
        );
    }

    #[test]
    fn cr3_root_requires_a_valid_physical_width() {
        let capabilities = PagingCapabilities {
            physical_address_bits: 0,
            ..capabilities()
        };

        assert_eq!(
            valid_state().root_table_address(capabilities),
            Err(RootTableAddressError::InvalidPhysicalAddressWidth)
        );
    }

    #[test]
    fn every_root_table_error_has_a_description() {
        let errors = [
            RootTableAddressError::InvalidPhysicalAddressWidth,
            RootTableAddressError::NullRootAddress,
            RootTableAddressError::RootOutsidePhysicalWidth { address: 0 },
            RootTableAddressError::UnalignedRootAddress { address: 1 },
        ];

        for error in errors {
            assert!(!error.description().is_empty());
        }
    }
}
