//! Fixed ACPI Description Table (FADT) parsing.
//!
//! The FADT names the DSDT, the SCI interrupt and the platform power features.
//! Only the fields that this milestone uses are decoded. A field is read only
//! when the table revision defines it and the table is long enough to hold it,
//! so a revision 1 table is never interpreted with a revision 6 layout.
//!
//! The parser validates the header, the length and the checksum through
//! [`Table`]. It does not touch the FACS or any firmware address.

use crate::AcpiError;
use crate::table::Table;

/// FADT signature.
pub const SIGNATURE: [u8; 4] = *b"FACP";

/// Shortest FADT that contains every field this crate reads (ACPI 1.0).
pub const MIN_BYTES: usize = 116;

/// DSDT address field in the ACPI 1.0 layout.
const DSDT_OFFSET: usize = 40;

/// SCI interrupt field.
const SCI_INTERRUPT_OFFSET: usize = 46;

/// General flags field.
const FLAGS_OFFSET: usize = 112;

/// End of the 64-bit DSDT field, and also the end of the extended block.
const EXTENDED_END: usize = 148;

/// 64-bit DSDT address field, defined from revision 2.
const X_DSDT_OFFSET: usize = 140;

/// General flags bit 20: the platform runs in hardware-reduced mode.
const HARDWARE_REDUCED: u32 = 1 << 20;

/// A validated FADT.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Fadt {
    revision: u8,
    dsdt_address: u64,
    sci_interrupt: u16,
    flags: u32,
}

impl Fadt {
    /// Validates the table and selects the DSDT address.
    ///
    /// Revision 2 and later prefer a non-zero 64-bit `X_DSDT` address and fall
    /// back to the 32-bit `DSDT` field. Revision 1 uses only the 32-bit field.
    /// A table that reports an extended revision but is too short to hold the
    /// extended fields is rejected instead of guessed.
    pub fn parse(bytes: &[u8]) -> Result<Self, AcpiError> {
        let table = Table::parse(bytes, &SIGNATURE)?;

        if table.length() < MIN_BYTES {
            return Err(AcpiError::BadLength);
        }

        let dsdt_32 = table.u32_at(DSDT_OFFSET)? as u64;

        let x_dsdt = if table.revision() >= 2 {
            if table.length() < EXTENDED_END {
                return Err(AcpiError::BadLength);
            }

            table.u64_at(X_DSDT_OFFSET)?
        } else {
            0
        };

        let dsdt_address = if x_dsdt != 0 { x_dsdt } else { dsdt_32 };

        if dsdt_address == 0 {
            return Err(AcpiError::NoDsdt);
        }

        Ok(Self {
            revision: table.revision(),
            dsdt_address,
            sci_interrupt: table.u16_at(SCI_INTERRUPT_OFFSET)?,
            flags: table.u32_at(FLAGS_OFFSET)?,
        })
    }

    /// Returns the table revision.
    pub const fn revision(&self) -> u8 {
        self.revision
    }

    /// Returns the selected physical DSDT address.
    pub const fn dsdt_address(&self) -> u64 {
        self.dsdt_address
    }

    /// Returns the SCI interrupt vector.
    pub const fn sci_interrupt(&self) -> u16 {
        self.sci_interrupt
    }

    /// Returns the raw general flags.
    pub const fn flags(&self) -> u32 {
        self.flags
    }

    /// Returns true when the platform declares hardware-reduced ACPI.
    pub const fn hardware_reduced_acpi(&self) -> bool {
        self.flags & HARDWARE_REDUCED != 0
    }
}
