#![no_std]

//! Host-testable local APIC and I/O APIC support.
//!
//! This crate decodes the APIC base MSR, controller identification and version
//! registers, defines the register offsets, and validates controller MMIO
//! windows. It also defines the fixed kernel virtual windows for the local
//! APIC and up to 32 I/O APICs.
//!
//! The crate executes no instruction and touches no register. The kernel maps
//! the windows as uncacheable memory and performs every access.

#[cfg(test)]
extern crate std;

/// Model-specific register that holds the local APIC base.
pub const IA32_APIC_BASE_MSR: u32 = 0x01b;

/// x2APIC MSR for the local APIC ID.
pub const X2APIC_ID_MSR: u32 = 0x802;

/// x2APIC MSR for the local APIC version.
pub const X2APIC_VERSION_MSR: u32 = 0x803;

/// x2APIC MSR for the task priority register.
pub const X2APIC_TPR_MSR: u32 = 0x808;

/// x2APIC MSR for the end-of-interrupt register.
pub const X2APIC_EOI_MSR: u32 = 0x80b;

/// x2APIC MSR for the spurious-interrupt vector register.
pub const X2APIC_SVR_MSR: u32 = 0x80f;

/// Size of one APIC MMIO window.
pub const MMIO_WINDOW_BYTES: u64 = 4096;

/// Base of the fixed kernel virtual window for APIC registers.
///
/// The window is in an unused PML4 entry, above the heap and below the kernel
/// image. The first page maps the local APIC. The next pages map I/O APICs in
/// MADT order.
pub const MMIO_VIRTUAL_BASE: u64 = 0xffff_a000_0000_0000;

/// Maximum number of I/O APIC windows in the fixed virtual range.
///
/// This matches the MADT parser's capacity. A topology with more entries is
/// rejected instead of silently dropping one.
pub const MAX_IO_APIC_WINDOWS: usize = 32;

/// Number of mapped pages in the APIC virtual window.
pub const MMIO_VIRTUAL_PAGES: usize = 1 + MAX_IO_APIC_WINDOWS;

/// Size of the APIC virtual window in bytes.
pub const MMIO_VIRTUAL_BYTES: u64 = MMIO_VIRTUAL_PAGES as u64 * MMIO_WINDOW_BYTES;

/// Unmapped guard page directly below the APIC virtual window.
pub const MMIO_GUARD_LOW: u64 = MMIO_VIRTUAL_BASE - MMIO_WINDOW_BYTES;

/// Unmapped guard page directly above the APIC virtual window.
pub const MMIO_GUARD_HIGH: u64 = MMIO_VIRTUAL_BASE + MMIO_VIRTUAL_BYTES;

/// Local APIC register offsets in the MMIO window.
pub mod local {
    /// Local APIC ID.
    pub const ID: u32 = 0x020;
    /// Local APIC version.
    pub const VERSION: u32 = 0x030;
    /// Task priority register.
    pub const TASK_PRIORITY: u32 = 0x080;
    /// End-of-interrupt register.
    pub const END_OF_INTERRUPT: u32 = 0x0b0;
    /// Spurious-interrupt vector register.
    pub const SPURIOUS_VECTOR: u32 = 0x0f0;
    /// Error-status register.
    pub const ERROR_STATUS: u32 = 0x280;
    /// Interrupt command register, low half.
    pub const INTERRUPT_COMMAND_LOW: u32 = 0x300;
    /// Interrupt command register, high half.
    pub const INTERRUPT_COMMAND_HIGH: u32 = 0x310;
    /// LVT timer register.
    pub const LVT_TIMER: u32 = 0x320;
    /// LVT thermal-sensor register.
    pub const LVT_THERMAL: u32 = 0x330;
    /// LVT performance-counter register.
    pub const LVT_PERFORMANCE: u32 = 0x340;
    /// LVT LINT0 register.
    pub const LVT_LINT0: u32 = 0x350;
    /// LVT LINT1 register.
    pub const LVT_LINT1: u32 = 0x360;
    /// LVT error register.
    pub const LVT_ERROR: u32 = 0x370;
    /// Timer initial-count register.
    pub const TIMER_INITIAL_COUNT: u32 = 0x380;
    /// Timer current-count register.
    pub const TIMER_CURRENT_COUNT: u32 = 0x390;
    /// Timer divide-configuration register.
    pub const TIMER_DIVIDE: u32 = 0x3e0;
}

/// I/O APIC register offsets in the MMIO window.
pub mod io {
    /// Register-select register.
    pub const REGISTER_SELECT: u32 = 0x00;
    /// Data-window register.
    pub const DATA_WINDOW: u32 = 0x10;
    /// Identification register index.
    pub const ID_REGISTER: u8 = 0x00;
    /// Version register index.
    pub const VERSION_REGISTER: u8 = 0x01;
}

/// A rejected APIC value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApicError {
    /// The APIC base is zero.
    ZeroBase,
    /// The APIC base is not page aligned.
    UnalignedBase,
    /// The base or window end does not fit the physical address width.
    OutOfRange,
    /// The window length is not one page.
    InvalidWindow,
    /// The APIC base MSR has reserved bits set.
    ReservedBits,
}

impl ApicError {
    /// Returns a short reason for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::ZeroBase => "the APIC base is zero",
            Self::UnalignedBase => "the APIC base is not page aligned",
            Self::OutOfRange => "the APIC window exceeds the physical width",
            Self::InvalidWindow => "the APIC MMIO window is not one page",
            Self::ReservedBits => "the APIC base MSR has reserved bits set",
        }
    }
}

/// Decoded `IA32_APIC_BASE` value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApicBase {
    /// Physical base address, masked to bits 12 through 35.
    pub address: u64,
    /// True when this processor is the bootstrap processor.
    pub bootstrap: bool,
    /// True when x2APIC mode is enabled.
    pub x2apic: bool,
    /// True when the local APIC is enabled.
    pub enabled: bool,
}

/// Decodes the APIC base MSR.
///
/// Bits 12 through 35 hold the base. Reserved bits above 35 must be zero.
pub fn decode_apic_base(msr: u64) -> Result<ApicBase, ApicError> {
    if msr >> 36 != 0 {
        return Err(ApicError::ReservedBits);
    }

    let address = msr & 0x000f_ffff_f000;

    if address == 0 {
        return Err(ApicError::ZeroBase);
    }

    Ok(ApicBase {
        address,
        bootstrap: msr & (1 << 8) != 0,
        x2apic: msr & (1 << 10) != 0,
        enabled: msr & (1 << 11) != 0,
    })
}

/// Returns the `IA32_APIC_BASE` value that selects xAPIC MMIO mode.
///
/// Clearing bit 10 (x2APIC enable) switches a CPU that firmware left in x2APIC
/// mode back to the MMIO register interface. All other bits, including the
/// global APIC enable and base address, are preserved.
pub const fn xapic_mode_base(msr: u64) -> u64 {
    msr & !(1 << 10)
}

/// Returns the virtual window of the local APIC.
pub const fn local_window() -> u64 {
    MMIO_VIRTUAL_BASE
}

/// Returns the virtual window of one I/O APIC in MADT order.
///
/// Returns `None` when the index is at or above
/// [`MAX_IO_APIC_WINDOWS`].
pub const fn io_window(index: usize) -> Option<u64> {
    if index >= MAX_IO_APIC_WINDOWS {
        return None;
    }

    Some(MMIO_VIRTUAL_BASE + (index as u64 + 1) * MMIO_WINDOW_BYTES)
}

/// Decodes the local APIC ID register.
pub const fn decode_local_id(value: u32) -> u8 {
    (value >> 24) as u8
}

/// Decoded local APIC spurious-vector register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SpuriousVector {
    /// Vector used for spurious interrupts.
    pub vector: u8,
    /// True when the local APIC is software-enabled.
    pub enabled: bool,
}

/// Decodes the local APIC spurious-vector register.
pub const fn decode_spurious_vector(value: u32) -> SpuriousVector {
    SpuriousVector {
        vector: (value & 0xff) as u8,
        enabled: value & (1 << 8) != 0,
    }
}

/// Decoded local APIC task-priority register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskPriority {
    /// Priority class.
    pub priority_class: u8,
    /// Priority within the class.
    pub subclass: u8,
}

/// Decodes the local APIC task-priority register.
pub const fn decode_task_priority(value: u32) -> TaskPriority {
    TaskPriority {
        priority_class: ((value >> 4) & 0x0f) as u8,
        subclass: (value & 0x0f) as u8,
    }
}

/// Decodes the I/O APIC identification register.
///
/// Only bits 24 through 27 hold the ID. The other bits are reserved in the
/// register and are not included in the result.
pub const fn decode_io_id(value: u32) -> u8 {
    ((value >> 24) & 0x0f) as u8
}

/// Encodes a masked I/O APIC redirection entry for a fixed, edge-triggered,
/// active-high interrupt delivered to one physical local APIC.
///
/// Returns `None` for an invalid vector or destination APIC ID.
pub const fn encode_redirection(
    vector: u8,
    destination_apic_id: u8,
    masked: bool,
) -> Option<(u32, u32)> {
    if vector < 16 {
        return None;
    }

    let low = vector as u32 | ((masked as u32) << 16);
    let high = (destination_apic_id as u32) << 24;

    Some((low, high))
}

/// Encodes the local APIC timer LVT register.
///
/// The timer is one-shot when `periodic` is false. The mask bit stops
/// delivery without changing the mode or vector.
pub const fn encode_timer_lvt(vector: u8, periodic: bool, masked: bool) -> Option<u32> {
    if vector < 16 {
        return None;
    }

    let mut value = vector as u32;

    if periodic {
        value |= 1 << 17;
    }

    if masked {
        value |= 1 << 16;
    }

    Some(value)
}

/// Decoded local APIC version register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocalApicVersion {
    /// Version number.
    pub version: u8,
    /// Highest LVT entry number that the controller supports.
    pub max_lvt_entries: u8,
    /// True when EOI broadcast suppression is supported.
    pub eoi_suppression: bool,
}

/// Decodes the local APIC version register.
pub const fn decode_local_version(value: u32) -> LocalApicVersion {
    LocalApicVersion {
        version: (value & 0xff) as u8,
        max_lvt_entries: ((value >> 16) & 0xff) as u8,
        eoi_suppression: value & (1 << 24) != 0,
    }
}

/// Decoded I/O APIC version register.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IoApicVersion {
    /// Version number.
    pub version: u8,
    /// Number of redirection entries minus one.
    pub max_redirection_index: u8,
}

impl IoApicVersion {
    /// Returns the number of redirection entries.
    pub const fn redirection_entries(self) -> u16 {
        self.max_redirection_index as u16 + 1
    }
}

/// Decodes the I/O APIC version register.
pub const fn decode_io_version(value: u32) -> IoApicVersion {
    IoApicVersion {
        version: (value & 0xff) as u8,
        max_redirection_index: ((value >> 16) & 0xff) as u8,
    }
}

/// Validates one APIC MMIO window.
///
/// The base must be nonzero and page aligned. The full one-page window must
/// fit inside the physical address width.
pub fn validate_mmio_window(base: u64, physical_bits: u8) -> Result<(), ApicError> {
    if base == 0 {
        return Err(ApicError::ZeroBase);
    }

    if !base.is_multiple_of(MMIO_WINDOW_BYTES) {
        return Err(ApicError::UnalignedBase);
    }

    if physical_bits == 0 || physical_bits > 64 {
        return Err(ApicError::OutOfRange);
    }

    let end = base
        .checked_add(MMIO_WINDOW_BYTES)
        .ok_or(ApicError::OutOfRange)?;

    if physical_bits < 64 && end > (1u64 << physical_bits) {
        return Err(ApicError::OutOfRange);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_default_apic_base() {
        let base = decode_apic_base(0x0000_0000_fee0_0900).expect("valid base");

        assert_eq!(base.address, 0xfee0_0000);
        assert!(base.bootstrap);
        assert!(base.enabled);
        assert!(!base.x2apic);
    }

    #[test]
    fn decodes_an_x2apic_base() {
        let base = decode_apic_base(0x0000_0000_fee0_0400).expect("valid base");

        assert_eq!(base.address, 0xfee0_0000);
        assert!(base.x2apic);
        assert!(!base.enabled);
        assert!(!base.bootstrap);
    }

    #[test]
    fn rejects_a_zero_apic_base() {
        assert_eq!(decode_apic_base(0), Err(ApicError::ZeroBase));
    }

    #[test]
    fn rejects_reserved_apic_base_bits() {
        assert_eq!(decode_apic_base(1 << 36), Err(ApicError::ReservedBits));
    }

    #[test]
    fn encodes_an_io_apic_redirection_entry() {
        let (low, high) = encode_redirection(0x51, 0x0a, false).expect("valid entry");

        assert_eq!(low & 0xff, 0x51);
        assert_eq!(low & (1 << 16), 0);
        assert_eq!(high, 0x0a00_0000);

        let (masked_low, _) = encode_redirection(0x51, 0, true).expect("valid entry");
        assert_eq!(masked_low & (1 << 16), 1 << 16);

        assert_eq!(encode_redirection(0x0f, 0, false), None);
    }

    #[test]
    fn encodes_the_local_apic_timer_lvt() {
        let periodic = encode_timer_lvt(0x50, true, false).expect("valid vector");
        assert_eq!(periodic & 0xff, 0x50);
        assert_ne!(periodic & (1 << 17), 0);
        assert_eq!(periodic & (1 << 16), 0);

        let masked = encode_timer_lvt(0x50, true, true).expect("valid vector");
        assert_ne!(masked & (1 << 16), 0);

        assert_eq!(encode_timer_lvt(0x0f, false, false), None);
    }

    #[test]
    fn decodes_local_apic_identification_registers() {
        assert_eq!(decode_local_id(0x0f00_0000), 0x0f);

        let spurious = decode_spurious_vector(0x0000_01ff);
        assert_eq!(spurious.vector, 0xff);
        assert!(spurious.enabled);

        let priority = decode_task_priority(0x0000_0032);
        assert_eq!(priority.priority_class, 3);
        assert_eq!(priority.subclass, 2);

        assert_eq!(decode_io_id(0x0a00_0000), 0x0a);
    }

    #[test]
    fn virtual_windows_are_distinct_and_guarded() {
        assert_eq!(local_window(), MMIO_VIRTUAL_BASE);
        assert_eq!(io_window(0), Some(MMIO_VIRTUAL_BASE + 4096));
        assert_eq!(
            io_window(MAX_IO_APIC_WINDOWS - 1),
            Some(MMIO_VIRTUAL_BASE + MAX_IO_APIC_WINDOWS as u64 * 4096)
        );
        assert_eq!(io_window(MAX_IO_APIC_WINDOWS), None);

        assert_eq!(MMIO_GUARD_LOW + 4096, MMIO_VIRTUAL_BASE);
        assert_eq!(MMIO_GUARD_HIGH, MMIO_VIRTUAL_BASE + MMIO_VIRTUAL_BYTES);
        assert!(MMIO_VIRTUAL_BYTES.is_multiple_of(4096));
    }

    #[test]
    fn decodes_a_local_apic_version() {
        let version = decode_local_version(0x0105_0004);

        assert_eq!(version.version, 0x04);
        assert_eq!(version.max_lvt_entries, 0x05);
        assert!(version.eoi_suppression);
    }

    #[test]
    fn decodes_an_io_apic_version() {
        let version = decode_io_version(0x0017_0011);

        assert_eq!(version.version, 0x11);
        assert_eq!(version.max_redirection_index, 0x17);
        assert_eq!(version.redirection_entries(), 24);
    }

    #[test]
    fn accepts_a_page_aligned_window() {
        assert_eq!(validate_mmio_window(0xfee0_0000, 40), Ok(()));
        assert_eq!(validate_mmio_window(0xfec0_0000, 40), Ok(()));
    }

    #[test]
    fn rejects_a_zero_window() {
        assert_eq!(validate_mmio_window(0, 40), Err(ApicError::ZeroBase));
    }

    #[test]
    fn rejects_an_unaligned_window() {
        assert_eq!(
            validate_mmio_window(0xfee0_0800, 40),
            Err(ApicError::UnalignedBase)
        );
    }

    #[test]
    fn rejects_a_window_above_the_physical_width() {
        assert_eq!(
            validate_mmio_window(0x0000_00ff_ffff_f000, 32),
            Err(ApicError::OutOfRange)
        );
    }

    #[test]
    fn rejects_an_invalid_physical_width() {
        assert_eq!(
            validate_mmio_window(0xfee0_0000, 0),
            Err(ApicError::OutOfRange)
        );
    }

    #[test]
    fn register_offsets_are_inside_the_window() {
        for offset in [
            local::ID,
            local::VERSION,
            local::TASK_PRIORITY,
            local::END_OF_INTERRUPT,
            local::SPURIOUS_VECTOR,
            local::ERROR_STATUS,
            local::INTERRUPT_COMMAND_LOW,
            local::INTERRUPT_COMMAND_HIGH,
            local::LVT_TIMER,
            local::TIMER_INITIAL_COUNT,
            local::TIMER_CURRENT_COUNT,
            local::TIMER_DIVIDE,
            io::REGISTER_SELECT,
            io::DATA_WINDOW,
        ] {
            assert!(u64::from(offset) + 4 <= MMIO_WINDOW_BYTES);
        }
    }
}
