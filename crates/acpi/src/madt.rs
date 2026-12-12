//! Multiple APIC Description Table (MADT) parsing.
//!
//! The MADT describes the interrupt-controller topology. This module reads the
//! controller addresses and the processor entries. It does not program a
//! controller and does not enable interrupts.

use crate::AcpiError;
use crate::sdt::{self, SdtHeader};

/// MADT signature.
pub const SIGNATURE: [u8; 4] = *b"APIC";

/// Fixed MADT bytes before the first entry.
pub const HEADER_BYTES: usize = 44;

/// Maximum local APIC entries kept from one table.
pub const MAX_LOCAL_APICS: usize = 64;

/// Maximum I/O APIC entries kept from one table.
pub const MAX_IO_APICS: usize = 32;

/// Maximum interrupt source overrides kept from one table.
pub const MAX_OVERRIDES: usize = 32;

/// One processor local APIC or x2APIC.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocalApic {
    /// ACPI processor ID or UID.
    pub processor_id: u32,
    /// Local APIC ID. It can exceed 8 bits on an x2APIC.
    pub apic_id: u32,
    /// Entry flags bit 0: the processor is enabled.
    pub enabled: bool,
    /// Entry flags bit 1: the processor can be enabled later.
    pub online_capable: bool,
    /// True for a processor local x2APIC entry.
    pub x2apic: bool,
}

impl LocalApic {
    /// Empty storage value.
    pub const EMPTY: Self = Self {
        processor_id: 0,
        apic_id: 0,
        enabled: false,
        online_capable: false,
        x2apic: false,
    };
}

/// One I/O APIC.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IoApic {
    /// I/O APIC ID.
    pub id: u8,
    /// Physical address of the I/O APIC registers.
    pub address: u32,
    /// First global system interrupt that this controller handles.
    pub gsi_base: u32,
}

impl IoApic {
    /// Empty storage value.
    pub const EMPTY: Self = Self {
        id: 0,
        address: 0,
        gsi_base: 0,
    };
}

/// One interrupt source override.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InterruptOverride {
    /// Bus that the source belongs to. Zero is the ISA bus.
    pub bus: u8,
    /// Source IRQ on that bus.
    pub source: u8,
    /// Global system interrupt that replaces the source.
    pub gsi: u32,
    /// Polarity and trigger flags.
    pub flags: u16,
}

impl InterruptOverride {
    /// Empty storage value.
    pub const EMPTY: Self = Self {
        bus: 0,
        source: 0,
        gsi: 0,
        flags: 0,
    };
}

/// A validated MADT.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Madt {
    local_apic_address: u64,
    flags: u32,
    locals: [LocalApic; MAX_LOCAL_APICS],
    local_count: usize,
    io_apics: [IoApic; MAX_IO_APICS],
    io_count: usize,
    overrides: [InterruptOverride; MAX_OVERRIDES],
    override_count: usize,
}

/// Counts from a MADT.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MadtSummary {
    /// Physical address of the local APIC registers.
    pub local_apic_address: u64,
    /// Raw MADT flags. Bit 0 means a dual 8259 setup is present.
    pub flags: u32,
    /// Number of processor local APIC and x2APIC entries.
    pub local_apic_count: usize,
    /// Number of those processors with the enabled flag.
    pub enabled_local_apics: usize,
    /// Number of I/O APIC entries.
    pub io_apic_count: usize,
    /// Number of interrupt source overrides.
    pub override_count: usize,
}

impl Madt {
    /// Validates the table header and parses every known entry.
    pub fn parse(bytes: &[u8]) -> Result<Self, AcpiError> {
        let header = SdtHeader::parse(bytes)?;

        if !header.has_signature(&SIGNATURE) {
            return Err(AcpiError::BadSignature);
        }

        let length = header.length as usize;

        if length < HEADER_BYTES || length > bytes.len() {
            return Err(AcpiError::BadLength);
        }

        sdt::verify_checksum(bytes, length)?;

        let mut local_apic_address =
            u32::from_le_bytes([bytes[36], bytes[37], bytes[38], bytes[39]]) as u64;
        let flags = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]);

        let mut locals = [LocalApic::EMPTY; MAX_LOCAL_APICS];
        let mut local_count = 0usize;
        let mut io_apics = [IoApic::EMPTY; MAX_IO_APICS];
        let mut io_count = 0usize;
        let mut overrides = [InterruptOverride::EMPTY; MAX_OVERRIDES];
        let mut override_count = 0usize;

        let mut offset = HEADER_BYTES;

        while offset < length {
            if offset + 2 > length {
                return Err(AcpiError::BadEntry);
            }

            let entry_type = bytes[offset];
            let entry_length = bytes[offset + 1] as usize;

            if entry_length < 2 || offset + entry_length > length {
                return Err(AcpiError::BadEntry);
            }

            let entry = &bytes[offset..offset + entry_length];

            match entry_type {
                0 => parse_local_apic(entry, &mut locals, &mut local_count)?,
                1 => parse_io_apic(entry, &mut io_apics, &mut io_count)?,
                2 => parse_override(entry, &mut overrides, &mut override_count)?,
                5 => {
                    if entry.len() < 12 {
                        return Err(AcpiError::BadEntry);
                    }

                    let address = u64::from_le_bytes([
                        entry[4], entry[5], entry[6], entry[7], entry[8], entry[9], entry[10],
                        entry[11],
                    ]);

                    if address != 0 {
                        local_apic_address = address;
                    }
                }
                9 => parse_x2apic(entry, &mut locals, &mut local_count)?,
                _ => {}
            }

            offset += entry_length;
        }

        if local_apic_address == 0 {
            return Err(AcpiError::MissingLocalApicAddress);
        }

        Ok(Self {
            local_apic_address,
            flags,
            locals,
            local_count,
            io_apics,
            io_count,
            overrides,
            override_count,
        })
    }

    /// Returns the local APIC register base address.
    pub const fn local_apic_address(&self) -> u64 {
        self.local_apic_address
    }

    /// Returns true when the table reports a legacy dual 8259 setup.
    pub const fn has_legacy_pic(&self) -> bool {
        self.flags & 1 != 0
    }

    /// Returns the processor entries.
    pub fn local_apics(&self) -> &[LocalApic] {
        &self.locals[..self.local_count]
    }

    /// Returns the I/O APIC entries.
    pub fn io_apics(&self) -> &[IoApic] {
        &self.io_apics[..self.io_count]
    }

    /// Returns the interrupt source overrides.
    pub fn overrides(&self) -> &[InterruptOverride] {
        &self.overrides[..self.override_count]
    }

    /// Returns the topology counts.
    pub fn summary(&self) -> MadtSummary {
        MadtSummary {
            local_apic_address: self.local_apic_address,
            flags: self.flags,
            local_apic_count: self.local_count,
            enabled_local_apics: self.locals[..self.local_count]
                .iter()
                .filter(|entry| entry.enabled)
                .count(),
            io_apic_count: self.io_count,
            override_count: self.override_count,
        }
    }
}

/// Parses one processor local APIC entry.
fn parse_local_apic(
    entry: &[u8],
    locals: &mut [LocalApic; MAX_LOCAL_APICS],
    count: &mut usize,
) -> Result<(), AcpiError> {
    if entry.len() < 8 {
        return Err(AcpiError::BadEntry);
    }

    if *count >= MAX_LOCAL_APICS {
        return Err(AcpiError::TooManyLocalApics);
    }

    let flags = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);

    locals[*count] = LocalApic {
        processor_id: entry[2] as u32,
        apic_id: entry[3] as u32,
        enabled: flags & 1 != 0,
        online_capable: flags & 2 != 0,
        x2apic: false,
    };
    *count += 1;

    Ok(())
}

/// Parses one processor local x2APIC entry.
fn parse_x2apic(
    entry: &[u8],
    locals: &mut [LocalApic; MAX_LOCAL_APICS],
    count: &mut usize,
) -> Result<(), AcpiError> {
    if entry.len() < 16 {
        return Err(AcpiError::BadEntry);
    }

    if *count >= MAX_LOCAL_APICS {
        return Err(AcpiError::TooManyLocalApics);
    }

    let apic_id = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
    let flags = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
    let processor_id = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);

    locals[*count] = LocalApic {
        processor_id,
        apic_id,
        enabled: flags & 1 != 0,
        online_capable: flags & 2 != 0,
        x2apic: true,
    };
    *count += 1;

    Ok(())
}

/// Parses one I/O APIC entry.
fn parse_io_apic(
    entry: &[u8],
    io_apics: &mut [IoApic; MAX_IO_APICS],
    count: &mut usize,
) -> Result<(), AcpiError> {
    if entry.len() < 12 {
        return Err(AcpiError::BadEntry);
    }

    if *count >= MAX_IO_APICS {
        return Err(AcpiError::TooManyIoApics);
    }

    io_apics[*count] = IoApic {
        id: entry[2],
        address: u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]),
        gsi_base: u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]),
    };
    *count += 1;

    Ok(())
}

/// Parses one interrupt source override entry.
fn parse_override(
    entry: &[u8],
    overrides: &mut [InterruptOverride; MAX_OVERRIDES],
    count: &mut usize,
) -> Result<(), AcpiError> {
    if entry.len() < 10 {
        return Err(AcpiError::BadEntry);
    }

    if *count >= MAX_OVERRIDES {
        return Err(AcpiError::TooManyOverrides);
    }

    overrides[*count] = InterruptOverride {
        bus: entry[2],
        source: entry[3],
        gsi: u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]),
        flags: u16::from_le_bytes([entry[8], entry[9]]),
    };
    *count += 1;

    Ok(())
}
