//! Host-testable `IA32_PAT` decoding and updates.
//!
//! The page-attribute table (PAT) has eight entries of eight bits. Bits 2:0 of
//! each entry hold the memory type and bits 7:3 are reserved. A page-table leaf
//! selects one entry with its PAT, PWT and PCD bits. NOVA keeps PWT and PCD
//! clear and uses PAT entry 4 for uncacheable device mappings.
//!
//! This module only changes a 64-bit value. The kernel performs the privileged
//! `rdmsr` and `wrmsr` instructions.

#[cfg(test)]
extern crate std;

/// Model-specific register that holds the page-attribute table.
pub const IA32_PAT_MSR: u32 = 0x277;

/// PAT entry used for NOVA's uncacheable device mappings.
pub const MMIO_PAT_INDEX: u8 = 4;

/// Number of entries in `IA32_PAT`.
pub const PAT_ENTRIES: usize = 8;

/// x86-64 memory types that a PAT entry can hold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum MemoryType {
    /// Uncacheable.
    Uncacheable = 0,
    /// Write-combining.
    WriteCombining = 1,
    /// Write-through.
    WriteThrough = 4,
    /// Write-protected.
    WriteProtected = 5,
    /// Write-back.
    WriteBack = 6,
    /// Uncacheable, but weak ordering is not guaranteed.
    UncacheableMinus = 7,
}

/// A rejected PAT value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PatError {
    /// The entry index is not below eight.
    InvalidIndex,
    /// The encoded memory type is reserved.
    ReservedMemoryType(u8),
    /// An entry has one of its reserved high bits set.
    ReservedEntryBits(u8),
}

impl PatError {
    /// Returns a short diagnostic for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidIndex => "the PAT entry index is out of range",
            Self::ReservedMemoryType(_) => "the PAT entry has a reserved memory type",
            Self::ReservedEntryBits(_) => "a PAT entry has reserved bits set",
        }
    }
}

/// Decodes one three-bit memory type.
pub const fn decode_memory_type(bits: u8) -> Result<MemoryType, PatError> {
    match bits & 0x7 {
        0 => Ok(MemoryType::Uncacheable),
        1 => Ok(MemoryType::WriteCombining),
        4 => Ok(MemoryType::WriteThrough),
        5 => Ok(MemoryType::WriteProtected),
        6 => Ok(MemoryType::WriteBack),
        7 => Ok(MemoryType::UncacheableMinus),
        reserved => Err(PatError::ReservedMemoryType(reserved)),
    }
}

/// Returns the encoded bits for one memory type.
pub const fn encode_memory_type(memory_type: MemoryType) -> u8 {
    memory_type as u8
}

/// Returns one PAT entry.
pub fn get_entry(value: u64, index: u8) -> Result<MemoryType, PatError> {
    if index as usize >= PAT_ENTRIES {
        return Err(PatError::InvalidIndex);
    }

    let entry = ((value >> (index as u32 * 8)) & 0xff) as u8;

    if entry & 0xf8 != 0 {
        return Err(PatError::ReservedEntryBits(entry));
    }

    decode_memory_type(entry)
}

/// Replaces one PAT entry and preserves the other seven entries.
pub fn set_entry(value: u64, index: u8, memory_type: MemoryType) -> Result<u64, PatError> {
    if index as usize >= PAT_ENTRIES {
        return Err(PatError::InvalidIndex);
    }

    let shift = index as u32 * 8;
    let mask = 0xffu64 << shift;
    let entry = u64::from(encode_memory_type(memory_type)) << shift;

    Ok((value & !mask) | entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Default entries: WB, WT, UC-, UC, WB, WT, UC-, UC.
    const DEFAULT_PAT: u64 = 0x0007_0406_0007_0406;

    #[test]
    fn decodes_the_default_pat_entries() {
        assert_eq!(get_entry(DEFAULT_PAT, 0), Ok(MemoryType::WriteBack));
        assert_eq!(get_entry(DEFAULT_PAT, 1), Ok(MemoryType::WriteThrough));
        assert_eq!(get_entry(DEFAULT_PAT, 2), Ok(MemoryType::UncacheableMinus));
        assert_eq!(get_entry(DEFAULT_PAT, 3), Ok(MemoryType::Uncacheable));
        assert_eq!(get_entry(DEFAULT_PAT, 4), Ok(MemoryType::WriteBack));
        assert_eq!(get_entry(DEFAULT_PAT, 7), Ok(MemoryType::Uncacheable));
    }

    #[test]
    fn replaces_only_the_selected_entry() {
        let updated = set_entry(DEFAULT_PAT, MMIO_PAT_INDEX, MemoryType::Uncacheable)
            .expect("the index is valid");

        assert_eq!(get_entry(updated, 4), Ok(MemoryType::Uncacheable));
        assert_eq!(get_entry(updated, 0), Ok(MemoryType::WriteBack));
        assert_eq!(get_entry(updated, 1), Ok(MemoryType::WriteThrough));
        assert_eq!(get_entry(updated, 3), Ok(MemoryType::Uncacheable));
        assert_eq!(get_entry(updated, 7), Ok(MemoryType::Uncacheable));
    }

    #[test]
    fn replaces_the_highest_entry() {
        let updated =
            set_entry(DEFAULT_PAT, 7, MemoryType::WriteThrough).expect("the index is valid");

        assert_eq!(get_entry(updated, 7), Ok(MemoryType::WriteThrough));
        assert_eq!(get_entry(updated, 0), Ok(MemoryType::WriteBack));
        assert_eq!(get_entry(updated, 6), Ok(MemoryType::UncacheableMinus));
    }

    #[test]
    fn rejects_an_entry_index_above_seven() {
        assert_eq!(get_entry(DEFAULT_PAT, 8), Err(PatError::InvalidIndex));
        assert_eq!(
            set_entry(DEFAULT_PAT, 8, MemoryType::WriteBack),
            Err(PatError::InvalidIndex)
        );
    }

    #[test]
    fn rejects_reserved_memory_types() {
        assert_eq!(decode_memory_type(2), Err(PatError::ReservedMemoryType(2)));
        assert_eq!(decode_memory_type(3), Err(PatError::ReservedMemoryType(3)));
    }

    #[test]
    fn rejects_reserved_entry_bits() {
        assert_eq!(
            get_entry(0x0000_0000_0000_00f6, 0),
            Err(PatError::ReservedEntryBits(0xf6))
        );
    }

    #[test]
    fn round_trips_every_supported_memory_type() {
        for memory_type in [
            MemoryType::Uncacheable,
            MemoryType::WriteCombining,
            MemoryType::WriteThrough,
            MemoryType::WriteProtected,
            MemoryType::WriteBack,
            MemoryType::UncacheableMinus,
        ] {
            assert_eq!(
                decode_memory_type(encode_memory_type(memory_type)),
                Ok(memory_type)
            );
        }
    }
}
