//! Local recovery-key encoding and checksum validation.
//!
//! A recovery key is derived from exactly 256 bits supplied by the caller's
//! entropy source. It is encoded once as a grouped, checksummed text key. The
//! account store retains only an Argon2id hash of the key, never the key text.
//! There is no cloud escrow or network recovery path.

/// Canonical encoded recovery-key length: 9-byte prefix, sixteen 4-hex groups
/// with separators, and one 4-hex checksum group.
pub const MAX_RECOVERY_KEY_LEN: usize = 93;

const PREFIX: &[u8; 9] = b"NOVA-RK1-";
const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Errors from recovery-key parsing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryKeyError {
    /// The text does not have the exact grouped hexadecimal layout.
    InvalidFormat,
    /// The checksum does not match the 256-bit content.
    InvalidChecksum,
}

impl RecoveryKeyError {
    /// Stable short description. It never includes any key material.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidFormat => "recovery key format is invalid",
            Self::InvalidChecksum => "recovery key checksum is invalid",
        }
    }
}

/// A canonical local recovery key. The bytes are zeroized on drop as a
/// best-effort hygiene measure.
#[derive(Clone)]
pub struct RecoveryKey {
    bytes: [u8; MAX_RECOVERY_KEY_LEN],
}

impl core::fmt::Debug for RecoveryKey {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter.write_str("RecoveryKey(<redacted>)")
    }
}

impl PartialEq for RecoveryKey {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes
    }
}

impl Eq for RecoveryKey {}

impl Drop for RecoveryKey {
    fn drop(&mut self) {
        self.bytes.fill(0);
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn write_hex_group(destination: &mut [u8], value: u16) {
    destination[0] = HEX[((value >> 12) & 0xF) as usize];
    destination[1] = HEX[((value >> 8) & 0xF) as usize];
    destination[2] = HEX[((value >> 4) & 0xF) as usize];
    destination[3] = HEX[(value & 0xF) as usize];
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

fn parse_hex_group(group: &[u8]) -> Option<u16> {
    if group.len() != 4 {
        return None;
    }
    let mut value = 0u16;
    for byte in group {
        value = (value << 4) | u16::from(hex_nibble(*byte)?);
    }
    Some(value)
}

impl RecoveryKey {
    /// Encodes 256 bits of caller-supplied entropy into the canonical grouped
    /// recovery-key format.
    pub fn from_entropy(entropy: [u8; 32]) -> Self {
        let mut bytes = [0u8; MAX_RECOVERY_KEY_LEN];
        bytes[..PREFIX.len()].copy_from_slice(PREFIX);
        for (index, chunk) in entropy.chunks_exact(2).enumerate() {
            let value = u16::from_be_bytes([chunk[0], chunk[1]]);
            let start = PREFIX.len() + index * 5;
            write_hex_group(&mut bytes[start..start + 4], value);
            bytes[start + 4] = b'-';
        }
        let checksum = (crc32(&entropy) >> 16) as u16;
        let checksum_start = PREFIX.len() + 16 * 5;
        write_hex_group(&mut bytes[checksum_start..checksum_start + 4], checksum);
        Self { bytes }
    }

    /// Parses and validates the grouped recovery-key text. Lowercase hex is
    /// accepted and normalized; any wrong character, length or checksum fails.
    pub fn parse(input: &str) -> Result<Self, RecoveryKeyError> {
        let raw = input.as_bytes();
        if raw.len() != MAX_RECOVERY_KEY_LEN || !raw.is_ascii() {
            return Err(RecoveryKeyError::InvalidFormat);
        }
        let mut normalized = [0u8; MAX_RECOVERY_KEY_LEN];
        for (index, byte) in raw.iter().copied().enumerate() {
            normalized[index] = byte.to_ascii_uppercase();
        }
        if &normalized[..PREFIX.len()] != PREFIX {
            return Err(RecoveryKeyError::InvalidFormat);
        }
        let mut entropy = [0u8; 32];
        for excluded in 0..16 {
            let start = PREFIX.len() + excluded * 5;
            if normalized[start + 4] != b'-' {
                return Err(RecoveryKeyError::InvalidFormat);
            }
            let value = parse_hex_group(&normalized[start..start + 4])
                .ok_or(RecoveryKeyError::InvalidFormat)?;
            entropy[excluded * 2] = (value >> 8) as u8;
            entropy[excluded * 2 + 1] = (value & 0xFF) as u8;
        }
        let checksum_start = PREFIX.len() + 16 * 5;
        let supplied = parse_hex_group(&normalized[checksum_start..checksum_start + 4])
            .ok_or(RecoveryKeyError::InvalidFormat)?;
        let expected = (crc32(&entropy) >> 16) as u16;
        if supplied != expected {
            return Err(RecoveryKeyError::InvalidChecksum);
        }
        Ok(Self { bytes: normalized })
    }

    /// Returns the canonical grouped recovery-key text.
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes).unwrap_or("")
    }
}
