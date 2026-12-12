//! Common ACPI table validation and bounds-checked field reads.
//!
//! A [`Table`] checks the header, the declared length against the supplied
//! buffer and the table checksum before a caller may read a field. Every field
//! read uses checked arithmetic, so a short or malformed table produces an
//! error instead of a panic or an out-of-bounds access.
//!
//! The crate never maps memory and never dereferences a firmware address. The
//! kernel copies table bytes through its validated HHDM path and parses the
//! copy.

use crate::AcpiError;
use crate::sdt::{HEADER_BYTES, SdtHeader, verify_checksum};

/// Reads one 8-bit field at a byte offset.
pub fn read_u8(bytes: &[u8], offset: usize) -> Result<u8, AcpiError> {
    bytes.get(offset).copied().ok_or(AcpiError::MissingField)
}

/// Reads one little-endian 16-bit field.
pub fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, AcpiError> {
    let end = offset.checked_add(2).ok_or(AcpiError::RangeOverflow)?;
    let field = bytes.get(offset..end).ok_or(AcpiError::MissingField)?;

    Ok(u16::from_le_bytes([field[0], field[1]]))
}

/// Reads one little-endian 32-bit field.
pub fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, AcpiError> {
    let end = offset.checked_add(4).ok_or(AcpiError::RangeOverflow)?;
    let field = bytes.get(offset..end).ok_or(AcpiError::MissingField)?;

    Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
}

/// Reads one little-endian 64-bit field.
pub fn read_u64(bytes: &[u8], offset: usize) -> Result<u64, AcpiError> {
    let end = offset.checked_add(8).ok_or(AcpiError::RangeOverflow)?;
    let field = bytes.get(offset..end).ok_or(AcpiError::MissingField)?;

    Ok(u64::from_le_bytes([
        field[0], field[1], field[2], field[3], field[4], field[5], field[6], field[7],
    ]))
}

/// A validated ACPI system description table.
///
/// `parse` rejects a wrong signature, a missing or short header, a length that
/// exceeds the supplied buffer and a bad checksum. The view is limited to the
/// declared length, so a field beyond it fails with [`AcpiError::MissingField`].
#[derive(Clone, Copy, Debug)]
pub struct Table<'a> {
    bytes: &'a [u8],
    signature: [u8; 4],
    revision: u8,
}

impl<'a> Table<'a> {
    /// Validates one table against an expected four-byte signature.
    pub fn parse(bytes: &'a [u8], expected: &[u8; 4]) -> Result<Self, AcpiError> {
        let header = SdtHeader::parse(bytes)?;

        if !header.has_signature(expected) {
            return Err(AcpiError::BadSignature);
        }

        let length = header.length as usize;

        if length > bytes.len() {
            return Err(AcpiError::BadLength);
        }

        verify_checksum(bytes, length)?;

        Ok(Self {
            bytes: &bytes[..length],
            signature: header.signature,
            revision: header.revision,
        })
    }

    /// Returns the four-byte table signature.
    pub const fn signature(&self) -> [u8; 4] {
        self.signature
    }

    /// Returns the table revision.
    pub const fn revision(&self) -> u8 {
        self.revision
    }

    /// Returns the validated table length in bytes, including the header.
    pub const fn length(&self) -> usize {
        self.bytes.len()
    }

    /// Returns the table bytes after the common header.
    pub fn body(&self) -> &'a [u8] {
        &self.bytes[HEADER_BYTES..]
    }

    /// Reads one 8-bit field.
    pub fn u8_at(&self, offset: usize) -> Result<u8, AcpiError> {
        read_u8(self.bytes, offset)
    }

    /// Reads one little-endian 16-bit field.
    pub fn u16_at(&self, offset: usize) -> Result<u16, AcpiError> {
        read_u16(self.bytes, offset)
    }

    /// Reads one little-endian 32-bit field.
    pub fn u32_at(&self, offset: usize) -> Result<u32, AcpiError> {
        read_u32(self.bytes, offset)
    }

    /// Reads one little-endian 64-bit field.
    pub fn u64_at(&self, offset: usize) -> Result<u64, AcpiError> {
        read_u64(self.bytes, offset)
    }
}
