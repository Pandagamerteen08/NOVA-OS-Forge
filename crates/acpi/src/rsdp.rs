//! Root System Description Pointer (RSDP) validation.

use crate::AcpiError;

/// RSDP signature, including the trailing space.
pub const SIGNATURE: [u8; 8] = *b"RSD PTR ";

/// Size of an ACPI 1.0 RSDP.
pub const V1_BYTES: usize = 20;

/// Size of an ACPI 2.0 or later RSDP.
pub const V2_BYTES: usize = 36;

/// A validated RSDP.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rsdp {
    /// ACPI revision. Revision 0 is ACPI 1.0; revision 2 or later adds XSDT.
    pub revision: u8,
    /// 32-bit physical address of the RSDT.
    pub rsdt_address: u32,
    /// 64-bit physical address of the XSDT, or zero when absent.
    pub xsdt_address: u64,
    /// Total RSDP bytes: 20 for revision 0, else the reported length.
    pub length: u32,
}

impl Rsdp {
    /// Validates and reads an RSDP from copied bytes.
    ///
    /// The first 20 bytes always need the ACPI 1.0 checksum. A revision of 2
    /// or later also needs the extended checksum and the XSDT field.
    pub fn parse(bytes: &[u8]) -> Result<Self, AcpiError> {
        if bytes.len() < V1_BYTES {
            return Err(AcpiError::TooShort);
        }

        if bytes[..8] != SIGNATURE {
            return Err(AcpiError::BadSignature);
        }

        verify_checksum(&bytes[..V1_BYTES])?;

        let revision = bytes[15];
        let rsdt_address = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);

        if revision < 2 {
            if rsdt_address == 0 {
                return Err(AcpiError::NoRootTable);
            }

            return Ok(Self {
                revision,
                rsdt_address,
                xsdt_address: 0,
                length: V1_BYTES as u32,
            });
        }

        if bytes.len() < V2_BYTES {
            return Err(AcpiError::TooShort);
        }

        let length = u32::from_le_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);

        if length < V2_BYTES as u32 || length as usize > bytes.len() {
            return Err(AcpiError::BadLength);
        }

        verify_checksum(&bytes[..length as usize])?;

        let xsdt_address = u64::from_le_bytes([
            bytes[24], bytes[25], bytes[26], bytes[27], bytes[28], bytes[29], bytes[30], bytes[31],
        ]);

        if rsdt_address == 0 && xsdt_address == 0 {
            return Err(AcpiError::NoRootTable);
        }

        Ok(Self {
            revision,
            rsdt_address,
            xsdt_address,
            length,
        })
    }

    /// Returns true when an XSDT address is present.
    pub const fn has_xsdt(&self) -> bool {
        self.xsdt_address != 0
    }
}

/// Verifies that every byte in the slice sums to zero.
fn verify_checksum(bytes: &[u8]) -> Result<(), AcpiError> {
    let sum = bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte));

    if sum == 0 {
        Ok(())
    } else {
        Err(AcpiError::BadChecksum)
    }
}
