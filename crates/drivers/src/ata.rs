//! ATA IDENTIFY parsing and read-only request validation.
//!
//! This module has no port I/O. The kernel transport reads IDENTIFY words and
//! sector data; the rules here are host-tested.

/// ATA sector size used by the read-only path.
pub const SECTOR_BYTES: usize = 512;

/// Number of 16-bit words in one sector.
pub const SECTOR_WORDS: usize = SECTOR_BYTES / 2;

/// Largest number of sectors accepted by one request.
pub const MAX_READ_SECTORS: usize = 128;

/// Parsed ATA IDENTIFY data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Identify {
    /// Capacity in 512-byte sectors.
    pub sectors: u64,
    /// True when the device reports 48-bit LBA support.
    pub lba48: bool,
    /// Model string, padded with spaces.
    pub model: [u8; 40],
}

impl Identify {
    /// Returns the model without trailing spaces.
    pub fn model_str(&self) -> &str {
        let length = self
            .model
            .iter()
            .rposition(|byte| *byte != b' ' && *byte != 0)
            .map_or(0, |index| index + 1);

        core::str::from_utf8(&self.model[..length]).unwrap_or("")
    }

    /// Returns the capacity in bytes.
    pub fn bytes(&self) -> Option<u64> {
        self.sectors.checked_mul(SECTOR_BYTES as u64)
    }
}

/// Reasons a request or IDENTIFY block is rejected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockError {
    /// The IDENTIFY signature is not an ATA device.
    NotAta,
    /// The IDENTIFY block reports no sectors.
    NoCapacity,
    /// The device uses a logical sector size other than 512 bytes.
    UnsupportedSectorSize,
    /// The request has no sectors.
    ZeroLength,
    /// The request exceeds the transfer limit.
    TooManySectors,
    /// The request starts outside the device.
    OutOfRange,
    /// The request end address overflows.
    Overflow,
}

impl BlockError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::NotAta => "the device is not an ATA drive",
            Self::NoCapacity => "the device reports no capacity",
            Self::UnsupportedSectorSize => "the device does not use 512-byte logical sectors",
            Self::ZeroLength => "the block request is empty",
            Self::TooManySectors => "the block request exceeds the transfer limit",
            Self::OutOfRange => "the block request is outside the device",
            Self::Overflow => "the block request end address overflows",
        }
    }
}

/// Parses the 256-word ATA IDENTIFY block.
pub fn parse_identify(words: &[u16; SECTOR_WORDS]) -> Result<Identify, BlockError> {
    if words[0] != 0x0040 {
        return Err(BlockError::NotAta);
    }

    // Word 106 bits 15:14 must be 01 when the field is valid. Bit 12 marks a
    // logical sector longer than 256 words (more than 512 bytes). This bounded
    // PIO path only supports 512-byte logical sectors, including 512e drives
    // such as the QEMU test disk whose word 106 is 0x6003.
    let sector_info = words[106];
    if sector_info & 0xc000 == 0x4000 && sector_info & (1 << 12) != 0 {
        return Err(BlockError::UnsupportedSectorSize);
    }

    let lba48 = words[83] & (1 << 10) != 0;
    let capacity48 = u64::from(words[100])
        | (u64::from(words[101]) << 16)
        | (u64::from(words[102]) << 32)
        | (u64::from(words[103]) << 48);
    let capacity28 = u64::from(words[60]) | (u64::from(words[61]) << 16);
    let sectors = if lba48 && capacity48 != 0 {
        capacity48
    } else {
        capacity28
    };

    if sectors == 0 {
        return Err(BlockError::NoCapacity);
    }

    let mut model = [0u8; 40];

    for (index, word) in words[27..47].iter().enumerate() {
        // ATA strings store each 16-bit word with swapped byte order.
        model[index * 2] = (*word >> 8) as u8;
        model[index * 2 + 1] = *word as u8;
    }

    Ok(Identify {
        sectors,
        lba48,
        model,
    })
}

/// Validates one linear read against the reported capacity.
pub fn validate_read(sector: u64, count: usize, capacity: u64) -> Result<(), BlockError> {
    if count == 0 {
        return Err(BlockError::ZeroLength);
    }

    if count > MAX_READ_SECTORS {
        return Err(BlockError::TooManySectors);
    }

    if sector >= capacity {
        return Err(BlockError::OutOfRange);
    }

    let end = sector
        .checked_add(count as u64)
        .ok_or(BlockError::Overflow)?;

    if end > capacity {
        return Err(BlockError::OutOfRange);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identify(lba48: bool, sectors: u64) -> [u16; SECTOR_WORDS] {
        let mut words = [0u16; SECTOR_WORDS];
        words[0] = 0x0040;

        if lba48 {
            words[83] = 1 << 10;
            words[100] = sectors as u16;
            words[101] = (sectors >> 16) as u16;
            words[102] = (sectors >> 32) as u16;
            words[103] = (sectors >> 48) as u16;
        } else {
            words[60] = sectors as u16;
            words[61] = (sectors >> 16) as u16;
        }

        for (index, word) in b"QEMU HARDDISK".chunks(2).enumerate() {
            let mut pair = [b' '; 2];
            pair[..word.len()].copy_from_slice(word);
            words[27 + index] = (u16::from(pair[0]) << 8) | u16::from(pair[1]);
        }

        words
    }

    #[test]
    fn parses_a_28bit_drive() {
        let info = parse_identify(&identify(false, 2048)).expect("IDENTIFY parses");

        assert_eq!(info.sectors, 2048);
        assert!(!info.lba48);
        assert_eq!(info.model_str(), "QEMU HARDDISK");
        assert_eq!(info.bytes(), Some(2048 * 512));
    }

    #[test]
    fn parses_a_48bit_drive() {
        let info = parse_identify(&identify(true, 0x1_0000_0002)).expect("IDENTIFY parses");

        assert_eq!(info.sectors, 0x1_0000_0002);
        assert!(info.lba48);
    }

    #[test]
    fn rejects_a_non_ata_signature() {
        let mut words = identify(false, 2048);
        words[0] = 0x848a;

        assert_eq!(parse_identify(&words), Err(BlockError::NotAta));
    }

    #[test]
    fn rejects_zero_capacity() {
        assert_eq!(
            parse_identify(&identify(false, 0)),
            Err(BlockError::NoCapacity)
        );
    }

    #[test]
    fn accepts_a_512e_identify_block() {
        let mut words = identify(false, 2048);
        words[106] = 0x6003;

        assert!(parse_identify(&words).is_ok());
    }

    #[test]
    fn rejects_a_4kn_identify_block() {
        let mut words = identify(false, 2048);
        words[106] = 0x5000;

        assert_eq!(
            parse_identify(&words),
            Err(BlockError::UnsupportedSectorSize)
        );
    }

    #[test]
    fn accepts_the_first_middle_and_last_sector() {
        assert_eq!(validate_read(0, 1, 2048), Ok(()));
        assert_eq!(validate_read(1024, 1, 2048), Ok(()));
        assert_eq!(validate_read(2047, 1, 2048), Ok(()));
    }

    #[test]
    fn rejects_a_sector_at_the_capacity() {
        assert_eq!(validate_read(2048, 1, 2048), Err(BlockError::OutOfRange));
    }

    #[test]
    fn rejects_an_empty_request() {
        assert_eq!(validate_read(0, 0, 2048), Err(BlockError::ZeroLength));
    }

    #[test]
    fn rejects_an_oversized_request() {
        assert_eq!(
            validate_read(0, MAX_READ_SECTORS + 1, 4096),
            Err(BlockError::TooManySectors)
        );
    }

    #[test]
    fn rejects_a_request_that_crosses_the_capacity() {
        assert_eq!(validate_read(2047, 2, 2048), Err(BlockError::OutOfRange));
    }

    #[test]
    fn rejects_an_end_address_overflow() {
        assert_eq!(
            validate_read(u64::MAX - 1, 2, u64::MAX),
            Err(BlockError::Overflow)
        );
    }

    #[test]
    fn reports_clear_descriptions() {
        assert_eq!(
            BlockError::NotAta.description(),
            "the device is not an ATA drive"
        );
        assert_eq!(
            BlockError::OutOfRange.description(),
            "the block request is outside the device"
        );
    }
}
