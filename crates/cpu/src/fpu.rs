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
//! | 4..6 | x87 tag word |
//! | 6..8 | x87 opcode |
//! | 8..16 | x87 instruction pointer |
//! | 16..24 | x87 data pointer |
//! | 24..28 | MXCSR |
//! | 28..32 | MXCSR mask |
//! | 32..160 | x87/MM0..7 registers |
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_area_has_the_architectural_size_and_alignment() {
        assert_eq!(core::mem::size_of::<FxSaveArea>(), FXSAVE_AREA_SIZE);
        assert_eq!(core::mem::align_of::<FxSaveArea>(), FXSAVE_ALIGNMENT);
        assert_eq!(FXSAVE_SIZE_CHECK, 512);
    }

    const FXSAVE_SIZE_CHECK: usize = FXSAVE_AREA_SIZE;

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
    fn the_default_state_has_zero_registers_and_reserved_bytes() {
        let area = FxSaveArea::default_state();

        assert!(area.as_bytes()[4..24].iter().all(|byte| *byte == 0));
        assert!(area.as_bytes()[32..].iter().all(|byte| *byte == 0));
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
    }

    #[test]
    fn default_implementation_uses_the_default_state() {
        let area = FxSaveArea::default();
        assert_eq!(area.fcw(), DEFAULT_FCW);
        assert_eq!(area.mxcsr(), DEFAULT_MXCSR);
    }
}
