#![no_std]

//! Host-testable ACPI table parsing.
//!
//! Validates the RSDP, walks the RSDT or XSDT, and parses the MADT, FADT, MCFG
//! and DSDT. The crate touches no memory and reads no control register. The
//! kernel supplies copied table bytes.
//!
//! The parser rejects bad signatures, bad checksums, truncated tables and
//! malformed entries. It never trusts a length from the table without checking
//! it against the supplied buffer.

#[cfg(test)]
extern crate std;

pub mod dsdt;
pub mod fadt;
pub mod madt;
pub mod mcfg;
pub mod rsdp;
pub mod sdt;
pub mod table;
#[cfg(test)]
mod tests;

/// A rejected ACPI table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcpiError {
    /// The buffer is shorter than the required header.
    TooShort,
    /// A signature does not match the expected table.
    BadSignature,
    /// The table checksum does not sum to zero.
    BadChecksum,
    /// A table length is too small, too large or not aligned.
    BadLength,
    /// The RSDP has no RSDT or XSDT address.
    NoRootTable,
    /// The MADT has more local APIC entries than the fixed storage.
    TooManyLocalApics,
    /// The MADT has more I/O APIC entries than the fixed storage.
    TooManyIoApics,
    /// The MADT has more interrupt overrides than the fixed storage.
    TooManyOverrides,
    /// A MADT entry has a zero or invalid length.
    BadEntry,
    /// The MADT has no usable local APIC address.
    MissingLocalApicAddress,
    /// A required field lies beyond the validated table.
    MissingField,
    /// An offset or range calculation overflows.
    RangeOverflow,
    /// An address that firmware supplied is zero or invalid.
    BadAddress,
    /// An address is not aligned to the size that the table requires.
    BadAlignment,
    /// The FADT has no DSDT address.
    NoDsdt,
    /// The MCFG describes no ECAM region.
    NoEcamRegion,
    /// The MCFG has more regions than the fixed storage holds.
    TooManyEcamRegions,
    /// Two described ranges overlap.
    OverlappingRanges,
    /// A reserved field is not zero.
    BadReservedBits,
}

impl AcpiError {
    /// Returns a short reason suitable for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::TooShort => "the ACPI table is too short",
            Self::BadSignature => "the ACPI signature is wrong",
            Self::BadChecksum => "the ACPI checksum is wrong",
            Self::BadLength => "the ACPI table length is invalid",
            Self::NoRootTable => "the RSDP has no root table address",
            Self::TooManyLocalApics => "the MADT has too many local APIC entries",
            Self::TooManyIoApics => "the MADT has too many I/O APIC entries",
            Self::TooManyOverrides => "the MADT has too many interrupt overrides",
            Self::BadEntry => "a MADT entry is invalid",
            Self::MissingLocalApicAddress => "the MADT has no local APIC address",
            Self::MissingField => "a required ACPI field is outside the table",
            Self::RangeOverflow => "an ACPI offset calculation overflows",
            Self::BadAddress => "an ACPI address is zero or invalid",
            Self::BadAlignment => "an ACPI address is not aligned",
            Self::NoDsdt => "the FADT has no DSDT address",
            Self::NoEcamRegion => "the MCFG has no ECAM region",
            Self::TooManyEcamRegions => "the MCFG has more ECAM regions than the fixed storage",
            Self::OverlappingRanges => "two ACPI ranges overlap",
            Self::BadReservedBits => "an ACPI reserved field is not zero",
        }
    }
}
