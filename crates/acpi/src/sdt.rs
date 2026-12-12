//! System Description Table headers and root table arrays.

use crate::AcpiError;

/// Size of the common ACPI system description table header.
pub const HEADER_BYTES: usize = 36;

/// A validated ACPI table header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SdtHeader {
    /// Four-byte table signature.
    pub signature: [u8; 4],
    /// Total table length in bytes, including the header.
    pub length: u32,
    /// Table revision.
    pub revision: u8,
}

impl SdtHeader {
    /// Reads a header from copied bytes.
    ///
    /// The length must be at least the header size. It is not compared with
    /// the buffer length here, because a caller may copy only the header. A
    /// caller that reads the complete table must check its own buffer and call
    /// [`verify_checksum`].
    pub fn parse(bytes: &[u8]) -> Result<Self, AcpiError> {
        if bytes.len() < HEADER_BYTES {
            return Err(AcpiError::TooShort);
        }

        let length = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);

        if length < HEADER_BYTES as u32 {
            return Err(AcpiError::BadLength);
        }

        Ok(Self {
            signature: [bytes[0], bytes[1], bytes[2], bytes[3]],
            length,
            revision: bytes[8],
        })
    }

    /// Returns true when the header has the signature.
    pub const fn has_signature(&self, signature: &[u8; 4]) -> bool {
        self.signature[0] == signature[0]
            && self.signature[1] == signature[1]
            && self.signature[2] == signature[2]
            && self.signature[3] == signature[3]
    }
}

/// Verifies the checksum over the complete table.
pub fn verify_checksum(bytes: &[u8], length: usize) -> Result<(), AcpiError> {
    if length < HEADER_BYTES || length > bytes.len() {
        return Err(AcpiError::BadLength);
    }

    let sum = bytes[..length]
        .iter()
        .fold(0u8, |sum, byte| sum.wrapping_add(*byte));

    if sum == 0 {
        Ok(())
    } else {
        Err(AcpiError::BadChecksum)
    }
}

/// A validated RSDT or XSDT.
///
/// The array holds 32-bit physical addresses in an RSDT and 64-bit physical
/// addresses in an XSDT.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RootTable<'a> {
    bytes: &'a [u8],
    wide: bool,
    count: usize,
}

impl<'a> RootTable<'a> {
    /// Validates a root table and computes its entry count.
    pub fn parse(bytes: &'a [u8], wide: bool) -> Result<Self, AcpiError> {
        let header = SdtHeader::parse(bytes)?;
        let expected = if wide { b"XSDT" } else { b"RSDT" };

        if !header.has_signature(expected) {
            return Err(AcpiError::BadSignature);
        }

        let length = header.length as usize;

        if length > bytes.len() {
            return Err(AcpiError::BadLength);
        }

        let entry_bytes = length - HEADER_BYTES;
        let entry_size = if wide { 8 } else { 4 };

        if !entry_bytes.is_multiple_of(entry_size) {
            return Err(AcpiError::BadLength);
        }

        verify_checksum(bytes, length)?;

        Ok(Self {
            bytes,
            wide,
            count: entry_bytes / entry_size,
        })
    }

    /// Returns the number of table addresses.
    pub const fn count(&self) -> usize {
        self.count
    }

    /// Returns one physical table address.
    pub fn address(&self, index: usize) -> Option<u64> {
        if index >= self.count {
            return None;
        }

        let offset = HEADER_BYTES + index * if self.wide { 8 } else { 4 };

        if self.wide {
            let bytes = self.bytes.get(offset..offset + 8)?;

            Some(u64::from_le_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ]))
        } else {
            let bytes = self.bytes.get(offset..offset + 4)?;

            Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as u64)
        }
    }
}
