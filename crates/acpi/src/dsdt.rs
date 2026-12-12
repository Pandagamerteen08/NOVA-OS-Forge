//! Differentiated System Description Table (DSDT) validation.
//!
//! The DSDT holds AML bytecode that describes the platform namespace. This
//! module validates the table header, the declared length and the checksum. It
//! does not interpret AML.
//!
//! # AML boundary
//!
//! NOVA has no AML interpreter and evaluates no namespace object. A DSDT that
//! validates here is only proven to be a well-formed, complete table. The AML
//! bytes are never executed and no firmware value is trusted. Device discovery
//! therefore continues to use PCI enumeration and the validated MADT, FADT and
//! MCFG data, not the namespace.
//!
//! A later milestone must add, in order: an AML byte-stream reader with bounded
//! integer and package parsing, a namespace builder for the predefined scopes,
//! control-method execution with an explicit opcode allow-list, and only then
//! `_STA`/`_CRS` evaluation. Until that work is verified, unsupported AML is
//! rejected rather than guessed.
//!
//! A large DSDT is not copied. The kernel validates the header, then checks
//! every page and sums the table bytes through the validated HHDM alias.

use crate::AcpiError;
use crate::sdt::SdtHeader;
use crate::table::Table;

/// DSDT signature.
pub const SIGNATURE: [u8; 4] = *b"DSDT";

/// A DSDT whose header is valid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dsdt {
    revision: u8,
    length: u32,
}

impl Dsdt {
    /// Parses and validates a complete DSDT that is already in memory.
    ///
    /// The header, the declared length against the buffer and the checksum are
    /// all checked.
    pub fn parse(bytes: &[u8]) -> Result<Self, AcpiError> {
        let table = Table::parse(bytes, &SIGNATURE)?;

        Ok(Self {
            revision: table.revision(),
            length: table.length() as u32,
        })
    }

    /// Validates a DSDT header from a copied header block.
    ///
    /// The caller must validate every page of the declared length and confirm
    /// that the bytes sum to zero. [`Dsdt::length`] gives the range to sum.
    pub fn parse_header(bytes: &[u8]) -> Result<Self, AcpiError> {
        let header = SdtHeader::parse(bytes)?;

        if !header.has_signature(&SIGNATURE) {
            return Err(AcpiError::BadSignature);
        }

        Ok(Self {
            revision: header.revision,
            length: header.length,
        })
    }

    /// Returns the table revision.
    pub const fn revision(&self) -> u8 {
        self.revision
    }

    /// Returns the declared table length in bytes, including the header.
    pub const fn length(&self) -> u32 {
        self.length
    }

    /// Returns the AML bytecode length in bytes.
    pub const fn aml_len(&self) -> u32 {
        self.length - crate::sdt::HEADER_BYTES as u32
    }
}
