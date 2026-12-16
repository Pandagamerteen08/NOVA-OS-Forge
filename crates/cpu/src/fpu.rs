//! Host-testable x87/SSE state layout for `FXSAVE`/`FXRSTOR`.
//!
//! The kernel enables the processor FPU and SSE state only after CPUID checks.
//! This module owns the 512-byte, 16-byte-aligned memory layout and the default
//! user state. It performs no privileged instruction; the kernel wrapper owns
//! `FXSAVE`/`FXRSTOR`, CR0/CR4 setup and interrupt-safety rules.
//!
//! The format is the legacy 64-bit `FXSAVE` layout:
//!
//! | Range | Contents |
//! | --- | --- |
//! | 0..2 | x87 control word |
//! | 2..4 | x87 status word |
//! | 4..5 | abridged x87 tag word (byte 5 is reserved) |
//! | 6..8 | x87 opcode |
//! | 8..16 | x87 instruction pointer |
//! | 16..24 | x87 data pointer |
//! | 24..28 | MXCSR |
//! | 28..32 | MXCSR mask |
//! | 32..160 | x87/MM0..7 register slots (80-bit values with padding) |
//! | 160..416 | XMM0..15 registers |
//! | 416..512 | reserved |

/// Size of one legacy `FXSAVE` area in bytes.
pub const FXSAVE_AREA_SIZE: usize = 512;

/// Required alignment of one `FXSAVE` area in bytes.
pub const FXSAVE_ALIGNMENT: usize = 16;

/// Default x87 control word: all exceptions masked, round to nearest.
pub const DEFAULT_FCW: u16 = 0x037f;

/// Default MXCSR: all SIMD exceptions masked, round to nearest, no flush to zero.
pub const DEFAULT_MXCSR: u32 = 0x1f80;

/// Byte offset of the x87 control word.
pub const FCW_OFFSET: usize = 0;

/// Byte offset of MXCSR.
pub const MXCSR_OFFSET: usize = 24;

/// Byte offset of the MXCSR mask field.
pub const MXCSR_MASK_OFFSET: usize = 28;

/// Highest bit that is architecturally valid in MXCSR on the baseline profile.
///
/// Bits 16 through 31 are reserved. Bits 0 through 15 hold the exception flags,
/// masks, rounding mode and flush-to-zero/denormals-are-zero controls.
pub const MXCSR_VALID_BITS: u32 = 0x0000_ffff;

/// A rejected FPU state value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FpuStateError {
    /// MXCSR has one or more reserved high bits set.
    ReservedMxcsrBits(u32),
}

impl FpuStateError {
    /// Returns a short diagnostic for serial output or a test.
    pub const fn description(self) -> &'static str {
        match self {
            Self::ReservedMxcsrBits(_) => "MXCSR has reserved bits set",
        }
    }
}

/// One 16-byte-aligned legacy `FXSAVE` area.
///
/// The wrapper guarantees the alignment required by `FXSAVE` and `FXRSTOR`.
/// Its bytes are zeroed by [`zeroed`](Self::zeroed); use
/// [`default_state`](Self::default_state) for a fresh task.
#[repr(C, align(16))]
#[derive(Clone, Copy, Debug)]
pub struct FxSaveArea {
    bytes: [u8; FXSAVE_AREA_SIZE],
}

impl FxSaveArea {
    /// Returns a zeroed area. The processor overwrites it on `FXSAVE`.
    pub const fn zeroed() -> Self {
        Self {
            bytes: [0u8; FXSAVE_AREA_SIZE],
        }
    }

    /// Returns the initial state for a new user task.
    ///
    /// The x87 control word and MXCSR use the standard masked defaults. All
    /// x87/MM and XMM registers are zero. The MXCSR mask advertises the
    /// baseline valid bits; `FXRSTOR` ignores the mask field itself.
    pub fn default_state() -> Self {
        let mut area = Self::zeroed();

        area.set_fcw(DEFAULT_FCW);
        area.set_mxcsr(DEFAULT_MXCSR);
        area.set_mxcsr_mask(MXCSR_VALID_BITS);

        area
    }

    /// Returns the underlying byte array for a processor `FXSAVE`/`FXRSTOR`.
    pub const fn as_bytes(&self) -> &[u8; FXSAVE_AREA_SIZE] {
        &self.bytes
    }

    /// Returns the mutable underlying byte array for a processor `FXSAVE`.
    ///
    /// The caller must pass this address to `FXSAVE` only through the kernel
    /// FPU wrapper, which checks the alignment and interrupt rules.
    pub fn as_mut_bytes(&mut self) -> &mut [u8; FXSAVE_AREA_SIZE] {
        &mut self.bytes
    }

    /// Returns the x87 control word.
    pub fn fcw(&self) -> u16 {
        u16::from_le_bytes([self.bytes[FCW_OFFSET], self.bytes[FCW_OFFSET + 1]])
    }

    /// Replaces the x87 control word.
    pub fn set_fcw(&mut self, value: u16) {
        self.bytes[FCW_OFFSET..FCW_OFFSET + 2].copy_from_slice(&value.to_le_bytes());
    }

    /// Returns MXCSR.
    pub fn mxcsr(&self) -> u32 {
        u32::from_le_bytes([
            self.bytes[MXCSR_OFFSET],
            self.bytes[MXCSR_OFFSET + 1],
            self.bytes[MXCSR_OFFSET + 2],
            self.bytes[MXCSR_OFFSET + 3],
        ])
    }

    /// Replaces MXCSR.
    pub fn set_mxcsr(&mut self, value: u32) {
        self.bytes[MXCSR_OFFSET..MXCSR_OFFSET + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Returns the MXCSR mask field.
    pub fn mxcsr_mask(&self) -> u32 {
        u32::from_le_bytes([
            self.bytes[MXCSR_MASK_OFFSET],
            self.bytes[MXCSR_MASK_OFFSET + 1],
            self.bytes[MXCSR_MASK_OFFSET + 2],
            self.bytes[MXCSR_MASK_OFFSET + 3],
        ])
    }

    /// Replaces the MXCSR mask field.
    pub fn set_mxcsr_mask(&mut self, value: u32) {
        self.bytes[MXCSR_MASK_OFFSET..MXCSR_MASK_OFFSET + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Checks that MXCSR has no reserved high bits set.
    pub fn validate_mxcsr(&self) -> Result<(), FpuStateError> {
        validate_mxcsr(self.mxcsr())
    }
}

impl Default for FxSaveArea {
    fn default() -> Self {
        Self::default_state()
    }
}

/// Checks that an MXCSR value has no reserved high bits set.
pub const fn validate_mxcsr(value: u32) -> Result<(), FpuStateError> {
    if value & !MXCSR_VALID_BITS != 0 {
        Err(FpuStateError::ReservedMxcsrBits(value))
    } else {
        Ok(())
    }
}

/// Byte offset of the x87 status word.
pub const FSW_OFFSET: usize = 2;

/// Byte offset of the abridged x87 tag word. Byte 5 is reserved.
pub const FTW_OFFSET: usize = 4;

/// Byte offset of the x87 opcode.
pub const FOP_OFFSET: usize = 6;

/// Byte offset of the first x87/MM register slot.
pub const ST_OFFSET: usize = 32;

/// Byte offset of XMM0.
pub const XMM_OFFSET: usize = 160;

/// Byte offset of the reserved tail of the area.
pub const RESERVED_OFFSET: usize = 416;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_area_has_the_architectural_size_and_alignment() {
        assert_eq!(core::mem::size_of::<FxSaveArea>(), FXSAVE_AREA_SIZE);
        assert_eq!(core::mem::align_of::<FxSaveArea>(), FXSAVE_ALIGNMENT);
        assert_eq!(core::mem::align_of::<[FxSaveArea; 1]>(), FXSAVE_ALIGNMENT);
        assert_eq!(FXSAVE_SIZE_CHECK, 512);
    }

    const FXSAVE_SIZE_CHECK: usize = FXSAVE_AREA_SIZE;

    #[test]
    fn the_layout_offsets_match_the_fxsave_table() {
        assert_eq!(FCW_OFFSET, 0);
        assert_eq!(FSW_OFFSET, 2);
        assert_eq!(FTW_OFFSET, 4);
        assert_eq!(FOP_OFFSET, 6);
        assert_eq!(MXCSR_OFFSET, 24);
        assert_eq!(MXCSR_MASK_OFFSET, 28);
        assert_eq!(ST_OFFSET, 32);
        assert_eq!(XMM_OFFSET, 160);
        assert_eq!(RESERVED_OFFSET, 416);
        assert_eq!(RESERVED_OFFSET, FXSAVE_AREA_SIZE - 96);
    }

    #[test]
    fn a_zeroed_area_has_zero_fields() {
        let area = FxSaveArea::zeroed();
        assert_eq!(area.fcw(), 0);
        assert_eq!(area.mxcsr(), 0);
        assert_eq!(area.mxcsr_mask(), 0);
        assert!(area.as_bytes().iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_default_state_has_masked_controls() {
        let area = FxSaveArea::default_state();

        assert_eq!(area.fcw(), DEFAULT_FCW);
        assert_eq!(area.mxcsr(), DEFAULT_MXCSR);
        assert_eq!(area.mxcsr_mask(), MXCSR_VALID_BITS);
        assert_eq!(area.validate_mxcsr(), Ok(()));
    }

    #[test]
    fn the_default_control_words_match_the_architectural_reset_values() {
        // x87 default: all six exceptions masked, extended precision (PC=11),
        // round to nearest (RC=00).
        assert_eq!(DEFAULT_FCW & 0x003f, 0x003f);
        assert_eq!(DEFAULT_FCW & 0x0300, 0x0300);
        assert_eq!(DEFAULT_FCW & 0x0c00, 0);
        assert_eq!(DEFAULT_FCW & 0xe000, 0);

        // MXCSR default: all six SIMD exceptions masked (bits 7..12),
        // round to nearest (bits 13..14 zero), no FTZ (bit 15) or DAZ (bit 6).
        assert_eq!(DEFAULT_MXCSR & 0x1f80, 0x1f80);
        assert_eq!(DEFAULT_MXCSR & 0x6040, 0);
        assert_eq!(DEFAULT_MXCSR, 0x1f80);
        assert_eq!(validate_mxcsr(DEFAULT_MXCSR), Ok(()));
    }

    #[test]
    fn the_default_state_has_zero_registers_and_reserved_bytes() {
        let area = FxSaveArea::default_state();
        let bytes = area.as_bytes();

        // Status word, abridged tag word, reserved tag byte, opcode and the
        // x87 instruction/data pointers are all cleared on reset.
        assert!(bytes[FSW_OFFSET..24].iter().all(|byte| *byte == 0));
        // Every x87/MM slot, XMM register and reserved tail byte is zero.
        assert!(bytes[ST_OFFSET..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_default_state_has_the_exact_byte_layout() {
        let area = FxSaveArea::default_state();
        let bytes = area.as_bytes();

        assert_eq!(&bytes[0..2], &[0x7f, 0x03]);
        assert_eq!(bytes[FTW_OFFSET], 0, "the abridged x87 tag word is empty");
        assert_eq!(
            bytes[FTW_OFFSET + 1],
            0,
            "the second tag-word byte is reserved"
        );
        assert_eq!(&bytes[24..28], &[0x80, 0x1f, 0x00, 0x00]);
        assert_eq!(&bytes[28..32], &[0xff, 0xff, 0x00, 0x00]);
        assert_eq!(bytes.iter().filter(|byte| **byte != 0).count(), 6);
    }

    #[test]
    fn fields_round_trip_through_the_layout() {
        let mut area = FxSaveArea::zeroed();

        area.set_fcw(0x027f);
        area.set_mxcsr(0x1f80);
        area.set_mxcsr_mask(0x0000_ffbf);

        assert_eq!(area.fcw(), 0x027f);
        assert_eq!(area.mxcsr(), 0x1f80);
        assert_eq!(area.mxcsr_mask(), 0x0000_ffbf);
        assert_eq!(&area.as_bytes()[0..2], &[0x7f, 0x02]);
        assert_eq!(&area.as_bytes()[24..28], &[0x80, 0x1f, 0x00, 0x00]);
        assert_eq!(&area.as_bytes()[28..32], &[0xbf, 0xff, 0x00, 0x00]);
        assert!(area.as_bytes()[2..24].iter().all(|byte| *byte == 0));
        assert!(area.as_bytes()[32..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn writing_one_field_does_not_disturb_neighboring_fields() {
        let mut area = FxSaveArea::default_state();

        area.set_fcw(0x027f);
        assert_eq!(area.mxcsr(), DEFAULT_MXCSR);
        assert_eq!(area.mxcsr_mask(), MXCSR_VALID_BITS);
        assert_eq!(area.as_bytes()[FSW_OFFSET], 0);

        area.set_mxcsr(0x5f80);
        assert_eq!(area.fcw(), 0x027f);
        assert_eq!(area.mxcsr(), 0x5f80);
        assert_eq!(area.mxcsr_mask(), MXCSR_VALID_BITS);

        area.set_mxcsr_mask(0x0000_ffbf);
        assert_eq!(area.fcw(), 0x027f);
        assert_eq!(area.mxcsr(), 0x5f80);
        assert_eq!(area.mxcsr_mask(), 0x0000_ffbf);
        assert!(area.as_bytes()[ST_OFFSET..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_mutated_area_can_be_replaced_by_a_fresh_default_state() {
        let mut area = FxSaveArea::default_state();
        area.as_mut_bytes().fill(0xa5);
        area.set_fcw(0x0123);
        area.set_mxcsr(0xdead_beef);
        area.set_mxcsr_mask(0x1234_5678);

        let reset = FxSaveArea::default_state();

        assert_eq!(reset.fcw(), DEFAULT_FCW);
        assert_eq!(reset.mxcsr(), DEFAULT_MXCSR);
        assert_eq!(reset.mxcsr_mask(), MXCSR_VALID_BITS);
        assert_eq!(reset.validate_mxcsr(), Ok(()));
        assert_eq!(&reset.as_bytes()[0..2], &[0x7f, 0x03]);
        assert_eq!(
            &reset.as_bytes()[24..32],
            &[0x80, 0x1f, 0x00, 0x00, 0xff, 0xff, 0x00, 0x00]
        );
        assert!(reset.as_bytes()[ST_OFFSET..].iter().all(|byte| *byte == 0));

        // Resetting one area must not affect a different area.
        assert_eq!(area.fcw(), 0x0123);
        assert_eq!(area.mxcsr(), 0xdead_beef);
        assert_eq!(area.mxcsr_mask(), 0x1234_5678);
    }

    #[test]
    fn the_raw_byte_view_covers_the_whole_area() {
        let mut area = FxSaveArea::zeroed();
        let bytes = area.as_mut_bytes();
        let length = bytes.len();

        bytes[0] = 0x7f;
        bytes[1] = 0x03;
        bytes[length - 1] = 0x5a;

        assert_eq!(area.fcw(), 0x037f);
        assert_eq!(area.as_bytes()[length - 1], 0x5a);
    }

    #[test]
    fn every_low_mxcsr_bit_is_valid_and_every_reserved_bit_is_rejected() {
        assert_eq!(validate_mxcsr(0), Ok(()));
        assert_eq!(validate_mxcsr(0x0000_ffff), Ok(()));
        assert_eq!(validate_mxcsr(0x0000_5555), Ok(()));

        for bit in 16..32 {
            let value = 1u32 << bit;
            assert_eq!(
                validate_mxcsr(value),
                Err(FpuStateError::ReservedMxcsrBits(value)),
                "reserved MXCSR bit {bit} must be rejected"
            );
            assert_eq!(
                validate_mxcsr(0x0000_1f80 | value),
                Err(FpuStateError::ReservedMxcsrBits(0x0000_1f80 | value)),
                "reserved MXCSR bit {bit} must be rejected with valid bits present"
            );
        }

        let all_reserved = 0xffff_0000;
        assert_eq!(
            validate_mxcsr(all_reserved),
            Err(FpuStateError::ReservedMxcsrBits(all_reserved))
        );
    }

    #[test]
    fn reserved_mxcsr_bits_are_rejected() {
        assert_eq!(validate_mxcsr(0x1f80), Ok(()));
        assert_eq!(
            validate_mxcsr(0x0001_1f80),
            Err(FpuStateError::ReservedMxcsrBits(0x0001_1f80))
        );

        let mut area = FxSaveArea::default_state();
        area.set_mxcsr(0x8000_0000);
        assert_eq!(
            area.validate_mxcsr(),
            Err(FpuStateError::ReservedMxcsrBits(0x8000_0000))
        );
        assert_eq!(
            area.validate_mxcsr().unwrap_err().description(),
            "MXCSR has reserved bits set"
        );
    }

    #[test]
    fn default_implementation_uses_the_default_state() {
        let area = FxSaveArea::default();
        assert_eq!(area.fcw(), DEFAULT_FCW);
        assert_eq!(area.mxcsr(), DEFAULT_MXCSR);
        assert_eq!(area.mxcsr_mask(), MXCSR_VALID_BITS);
    }

    #[cfg(target_arch = "x86_64")]
    mod hardware {
        use super::super::*;
        use core::arch::asm;

        /// Saves the host thread's live x87/SSE state and restores it on drop.
        struct HostFpuGuard(FxSaveArea);

        impl HostFpuGuard {
            fn save() -> Self {
                let mut area = FxSaveArea::zeroed();

                // Safety: FXSAVE is unprivileged and the host enables SSE for
                // x86-64 user code; `area` has the required size and alignment.
                unsafe {
                    asm!(
                        "fxsave [{}]",
                        in(reg) area.as_mut_bytes().as_mut_ptr(),
                        options(nostack, preserves_flags)
                    );
                }

                Self(area)
            }
        }

        impl Drop for HostFpuGuard {
            fn drop(&mut self) {
                // Safety: the saved area came from FXSAVE on this host thread.
                unsafe {
                    fxrstor(&self.0);
                }
            }
        }

        /// Restores `area` and declares every XMM register as clobbered.
        ///
        /// # Safety
        ///
        /// `area` must be a valid 512-byte state and the FRSTOR of it must not
        /// fault. The caller must not rely on XMM register values after this.
        unsafe fn fxrstor(area: &FxSaveArea) {
            // Safety: the caller guarantees a valid state; the pointer is
            // 16-byte aligned and points to at least 512 readable bytes.
            unsafe {
                asm!(
                    "fxrstor [{}]",
                    in(reg) area.as_bytes().as_ptr(),
                    out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _,
                    out("xmm4") _, out("xmm5") _, out("xmm6") _, out("xmm7") _,
                    out("xmm8") _, out("xmm9") _, out("xmm10") _, out("xmm11") _,
                    out("xmm12") _, out("xmm13") _, out("xmm14") _, out("xmm15") _,
                    options(nostack, preserves_flags)
                );
            }
        }

        /// Loads one state with FXRSTOR and immediately saves it with FXSAVE.
        ///
        /// # Safety
        ///
        /// `load` must be a valid 512-byte state; `out` must be 16-byte
        /// aligned and writable for 512 bytes. All XMM registers are clobbered.
        unsafe fn load_and_save(load: &FxSaveArea, out: &mut FxSaveArea) {
            // Safety: both pointers satisfy the architectural alignment and
            // size requirements; the intermediate state is valid.
            unsafe {
                asm!(
                    "fxrstor [{load}]",
                    "fxsave [{out}]",
                    load = in(reg) load.as_bytes().as_ptr(),
                    out = in(reg) out.as_mut_bytes().as_mut_ptr(),
                    out("xmm0") _, out("xmm1") _, out("xmm2") _, out("xmm3") _,
                    out("xmm4") _, out("xmm5") _, out("xmm6") _, out("xmm7") _,
                    out("xmm8") _, out("xmm9") _, out("xmm10") _, out("xmm11") _,
                    out("xmm12") _, out("xmm13") _, out("xmm14") _, out("xmm15") _,
                    options(nostack, preserves_flags)
                );
            }
        }

        fn state_with(tag: u8, fcw: u16, mxcsr: u32) -> FxSaveArea {
            let mut state = FxSaveArea::default_state();
            state.set_fcw(fcw);
            state.set_mxcsr(mxcsr);
            let bytes = state.as_mut_bytes();
            bytes[XMM_OFFSET..XMM_OFFSET + 16].fill(tag);
            let xmm15 = XMM_OFFSET + 15 * 16;
            bytes[xmm15..xmm15 + 16].fill(tag ^ 0x5a);
            state
        }

        #[test]
        fn fxsave_and_fxrstor_isolate_controls_and_xmm_state() {
            let host_state_valid;
            let (slot_a, slot_b, probe_a, probe_b, probe_a_again) = {
                let guard = HostFpuGuard::save();
                host_state_valid = guard.0.validate_mxcsr().is_ok();

                let slot_a = state_with(0xa5, 0x077f, 0x3f80);
                let slot_b = state_with(0x5a, 0x027f, 0x5f80);
                let mut probe_a = FxSaveArea::zeroed();
                let mut probe_b = FxSaveArea::zeroed();
                let mut probe_a_again = FxSaveArea::zeroed();

                // Safety: all areas are valid states produced by default_state
                // with valid MXCSR values; every area is 16-byte aligned.
                unsafe {
                    load_and_save(&slot_a, &mut probe_a);
                    load_and_save(&slot_b, &mut probe_b);
                    load_and_save(&slot_a, &mut probe_a_again);
                }

                (slot_a, slot_b, probe_a, probe_b, probe_a_again)
            };

            assert!(host_state_valid, "the host thread has a valid MXCSR");

            assert_eq!(probe_a.fcw(), slot_a.fcw());
            assert_eq!(probe_a.mxcsr(), slot_a.mxcsr());
            assert_eq!(
                &probe_a.as_bytes()[XMM_OFFSET..XMM_OFFSET + 16],
                &[0xa5; 16]
            );
            assert_eq!(
                &probe_a.as_bytes()[XMM_OFFSET + 15 * 16..XMM_OFFSET + 16 * 16],
                &[0xff; 16]
            );

            assert_eq!(probe_b.fcw(), slot_b.fcw());
            assert_eq!(probe_b.mxcsr(), slot_b.mxcsr());
            assert_eq!(
                &probe_b.as_bytes()[XMM_OFFSET..XMM_OFFSET + 16],
                &[0x5a; 16]
            );
            assert_eq!(
                &probe_b.as_bytes()[XMM_OFFSET + 15 * 16..XMM_OFFSET + 16 * 16],
                &[0x00; 16]
            );
            assert_ne!(probe_a.fcw(), probe_b.fcw());
            assert_ne!(probe_a.mxcsr(), probe_b.mxcsr());

            // Restoring slot A again must still yield A, not B or defaults.
            assert_eq!(probe_a_again.fcw(), slot_a.fcw());
            assert_eq!(probe_a_again.mxcsr(), slot_a.mxcsr());
            assert_eq!(
                &probe_a_again.as_bytes()[XMM_OFFSET..XMM_OFFSET + 16],
                &[0xa5; 16]
            );
            assert_eq!(
                &probe_a_again.as_bytes()[XMM_OFFSET + 15 * 16..XMM_OFFSET + 16 * 16],
                &[0xff; 16]
            );

            // The loaded slot memory itself must remain unchanged.
            assert_eq!(slot_a.fcw(), 0x077f);
            assert_eq!(slot_a.mxcsr(), 0x3f80);
            assert_eq!(slot_b.fcw(), 0x027f);
            assert_eq!(slot_b.mxcsr(), 0x5f80);
        }

        #[test]
        fn fxrstor_of_the_default_state_resets_live_task_state() {
            let probe = {
                let guard = HostFpuGuard::save();
                assert_eq!(guard.0.validate_mxcsr(), Ok(()));

                let live = state_with(0x3c, 0x077f, 0x3f80);
                let default_state = FxSaveArea::default_state();
                let mut probe = FxSaveArea::zeroed();

                // Safety: both states are valid and all areas satisfy the
                // architectural size and alignment requirements.
                unsafe {
                    fxrstor(&live);
                    load_and_save(&default_state, &mut probe);
                }

                probe
            };

            assert_eq!(probe.fcw(), DEFAULT_FCW);
            assert_eq!(probe.mxcsr(), DEFAULT_MXCSR);
            assert_eq!(probe.as_bytes()[FTW_OFFSET], 0);
            assert_eq!(probe.as_bytes()[FTW_OFFSET + 1], 0);
            assert!(
                probe.as_bytes()[FSW_OFFSET..24]
                    .iter()
                    .all(|byte| *byte == 0)
            );
            assert!(probe.as_bytes()[ST_OFFSET..].iter().all(|byte| *byte == 0));
        }
    }
}
