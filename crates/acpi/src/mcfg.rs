//! Memory Mapped Configuration Table (MCFG) parsing.
//!
//! The MCFG describes the PCI Express Enhanced Configuration Access Mechanism
//! (ECAM) windows: one base address per PCI segment group and bus range. Each
//! bus owns 1 MiB of configuration space.
//!
//! The parser validates the header, the checksum, every allocation entry, the
//! bus order, the 1 MiB alignment, checked range arithmetic and overlapping
//! regions. It does not map the ECAM window and does not read configuration
//! space. The kernel checks each base address against the physical address
//! width and the memory map before a later milestone maps it.

use crate::AcpiError;
use crate::table::{self, Table};

/// MCFG signature.
pub const SIGNATURE: [u8; 4] = *b"MCFG";

/// Fixed MCFG bytes before the first allocation entry.
pub const HEADER_BYTES: usize = 44;

/// Size of one allocation entry.
pub const ENTRY_BYTES: usize = 16;

/// Configuration-space bytes that one bus exposes through ECAM.
pub const BUS_BYTES: u64 = 1 << 20;

/// Largest configuration-space register offset in one function.
pub const MAX_REGISTER_OFFSET: u16 = 0x0fff;

/// Maximum ECAM regions kept from one table.
pub const MAX_REGIONS: usize = 16;

/// One ECAM window for a PCI segment group and bus range.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EcamRegion {
    base: u64,
    segment: u16,
    first_bus: u8,
    last_bus: u8,
}

impl EcamRegion {
    /// Returns the physical ECAM base address.
    pub const fn base(&self) -> u64 {
        self.base
    }

    /// Returns the PCI segment group number.
    pub const fn segment(&self) -> u16 {
        self.segment
    }

    /// Returns the first bus in the range.
    pub const fn first_bus(&self) -> u8 {
        self.first_bus
    }

    /// Returns the last bus in the range, inclusive.
    pub const fn last_bus(&self) -> u8 {
        self.last_bus
    }

    /// Returns the number of buses in the range.
    pub const fn bus_count(&self) -> u32 {
        self.last_bus as u32 - self.first_bus as u32 + 1
    }

    /// Returns the size of the window in bytes.
    ///
    /// The bus count is at most 256 and each bus is 1 MiB, so the product
    /// cannot overflow.
    pub const fn bytes(&self) -> u64 {
        self.bus_count() as u64 * BUS_BYTES
    }

    /// Returns the exclusive end address, or `None` when the sum wraps.
    pub fn end(&self) -> Option<u64> {
        self.base.checked_add(self.bytes())
    }

    /// Returns true when the region covers the segment and bus.
    pub const fn contains(&self, segment: u16, bus: u8) -> bool {
        self.segment == segment && bus >= self.first_bus && bus <= self.last_bus
    }

    /// Returns the physical base of one 1 MiB bus window.
    ///
    /// Returns `None` when the bus is outside this region or the address
    /// calculation overflows. The bus range is at most 256 buses, so the shift
    /// cannot lose a bit.
    pub fn bus_base(&self, bus: u8) -> Option<u64> {
        if bus < self.first_bus || bus > self.last_bus {
            return None;
        }

        self.base.checked_add(((bus - self.first_bus) as u64) << 20)
    }

    /// Returns the physical offset of one aligned configuration register.
    ///
    /// The device, function and register numbers are validated, the register
    /// offset must be 4-byte aligned and inside one function, and the result is
    /// checked for overflow. An address outside the declared bus range or a
    /// different segment returns `None`.
    pub fn config_offset(
        &self,
        segment: u16,
        bus: u8,
        device: u8,
        function: u8,
        register: u16,
    ) -> Option<u64> {
        if !self.contains(segment, bus) {
            return None;
        }

        if device >= 32 || function >= 8 {
            return None;
        }

        if register > MAX_REGISTER_OFFSET || !register.is_multiple_of(4) {
            return None;
        }

        let bus_offset = (bus - self.first_bus) as u64;
        let offset = (bus_offset << 20)
            | ((device as u64) << 15)
            | ((function as u64) << 12)
            | register as u64;

        self.base.checked_add(offset)
    }
}

/// A validated MCFG.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mcfg {
    regions: [EcamRegion; MAX_REGIONS],
    count: usize,
}

impl Mcfg {
    /// Validates the table and every allocation entry.
    ///
    /// An empty entry list, a partial entry, a zero or unaligned base, a
    /// reversed bus range, a non-zero reserved field, wrapping arithmetic and
    /// overlapping regions are all rejected.
    pub fn parse(bytes: &[u8]) -> Result<Self, AcpiError> {
        let table = Table::parse(bytes, &SIGNATURE)?;

        if table.length() < HEADER_BYTES {
            return Err(AcpiError::BadLength);
        }

        let entries = table
            .body()
            .get(HEADER_BYTES - crate::sdt::HEADER_BYTES..)
            .ok_or(AcpiError::BadLength)?;

        if !entries.len().is_multiple_of(ENTRY_BYTES) {
            return Err(AcpiError::BadLength);
        }

        let count = entries.len() / ENTRY_BYTES;

        if count == 0 {
            return Err(AcpiError::NoEcamRegion);
        }

        if count > MAX_REGIONS {
            return Err(AcpiError::TooManyEcamRegions);
        }

        let mut regions = [EcamRegion {
            base: 0,
            segment: 0,
            first_bus: 0,
            last_bus: 0,
        }; MAX_REGIONS];
        let mut stored = 0usize;

        for index in 0..count {
            let entry = &entries[index * ENTRY_BYTES..(index + 1) * ENTRY_BYTES];
            let region = Self::parse_entry(entry)?;

            for other in &regions[..stored] {
                Self::reject_overlap(other, &region)?;
            }

            regions[stored] = region;
            stored += 1;
        }

        Ok(Self {
            regions,
            count: stored,
        })
    }

    /// Parses one 16-byte allocation entry.
    fn parse_entry(entry: &[u8]) -> Result<EcamRegion, AcpiError> {
        let base = table::read_u64(entry, 0)?;
        let segment = table::read_u16(entry, 8)?;
        let first_bus = table::read_u8(entry, 10)?;
        let last_bus = table::read_u8(entry, 11)?;
        let reserved = table::read_u32(entry, 12)?;

        if reserved != 0 {
            return Err(AcpiError::BadReservedBits);
        }

        if base == 0 {
            return Err(AcpiError::BadAddress);
        }

        if !base.is_multiple_of(BUS_BYTES) {
            return Err(AcpiError::BadAlignment);
        }

        if first_bus > last_bus {
            return Err(AcpiError::BadEntry);
        }

        let region = EcamRegion {
            base,
            segment,
            first_bus,
            last_bus,
        };

        if region.end().is_none() {
            return Err(AcpiError::RangeOverflow);
        }

        Ok(region)
    }

    /// Rejects two regions that overlap in address space or in bus space.
    fn reject_overlap(first: &EcamRegion, second: &EcamRegion) -> Result<(), AcpiError> {
        if first.segment == second.segment
            && first.first_bus <= second.last_bus
            && second.first_bus <= first.last_bus
        {
            return Err(AcpiError::OverlappingRanges);
        }

        let (Some(first_end), Some(second_end)) = (first.end(), second.end()) else {
            return Err(AcpiError::RangeOverflow);
        };

        if first.base < second_end && second.base < first_end {
            return Err(AcpiError::OverlappingRanges);
        }

        Ok(())
    }

    /// Returns the validated ECAM regions.
    pub fn regions(&self) -> &[EcamRegion] {
        &self.regions[..self.count]
    }

    /// Returns the region that covers a segment and bus.
    pub fn region_for(&self, segment: u16, bus: u8) -> Option<&EcamRegion> {
        self.regions()
            .iter()
            .find(|region| region.contains(segment, bus))
    }

    /// Returns the physical offset of one configuration register.
    pub fn config_offset(
        &self,
        segment: u16,
        bus: u8,
        device: u8,
        function: u8,
        register: u16,
    ) -> Option<u64> {
        self.region_for(segment, bus)?
            .config_offset(segment, bus, device, function, register)
    }
}
