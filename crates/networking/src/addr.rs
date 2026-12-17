//! Bounded MAC, IPv4 and IPv6 address types and prefix helpers.
//!
//! All parsing is allocation-free and rejects malformed input without
//! panicking. No address type is derived from a host identity.

use core::fmt;

/// Address parsing or formatting error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AddrError {
    /// The input was empty or had an invalid shape.
    Invalid,
    /// A decimal or hexadecimal field overflowed.
    Overflow,
    /// A prefix length was outside the address family range.
    InvalidPrefix,
}

/// A 48-bit Ethernet MAC address.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct MacAddr([u8; 6]);

impl MacAddr {
    /// Broadcast MAC address.
    pub const BROADCAST: Self = Self([0xff; 6]);
    /// All-zero MAC address.
    pub const UNSPECIFIED: Self = Self([0; 6]);

    /// Builds a MAC address from its six octets.
    pub const fn new(octets: [u8; 6]) -> Self {
        Self(octets)
    }

    /// Returns the six octets.
    pub const fn octets(self) -> [u8; 6] {
        self.0
    }

    /// Returns true for the all-zero address.
    pub const fn is_unspecified(self) -> bool {
        self.0[0] == 0
            && self.0[1] == 0
            && self.0[2] == 0
            && self.0[3] == 0
            && self.0[4] == 0
            && self.0[5] == 0
    }

    /// Returns true for the broadcast address.
    pub const fn is_broadcast(self) -> bool {
        self.0[0] == 0xff
            && self.0[1] == 0xff
            && self.0[2] == 0xff
            && self.0[3] == 0xff
            && self.0[4] == 0xff
            && self.0[5] == 0xff
    }

    /// Returns true for a group (multicast) address.
    pub const fn is_multicast(self) -> bool {
        self.0[0] & 1 == 1
    }

    /// Returns true for a locally administered address.
    pub const fn is_local(self) -> bool {
        self.0[0] & 2 == 2
    }

    /// Derives a modified EUI-64 interface identifier (`IID`) from this MAC.
    ///
    /// This is only for link-local interface construction. Hostname policy
    /// rejects hardware-derived identifiers.
    pub const fn eui64_iid(self) -> [u8; 8] {
        [
            self.0[0] ^ 0x02,
            self.0[1],
            self.0[2],
            0xff,
            0xfe,
            self.0[3],
            self.0[4],
            self.0[5],
        ]
    }

    /// Parses a colon- or hyphen-separated six-octet MAC address.
    pub fn parse(text: &str) -> Result<Self, AddrError> {
        let bytes = text.as_bytes();
        if bytes.len() != 17 {
            return Err(AddrError::Invalid);
        }
        let mut octets = [0u8; 6];
        let mut index = 0usize;
        let mut offset = 0usize;
        while index < 6 {
            if offset + 1 >= bytes.len() {
                return Err(AddrError::Invalid);
            }
            let high = hex_nibble(bytes[offset]).ok_or(AddrError::Invalid)?;
            let low = hex_nibble(bytes[offset + 1]).ok_or(AddrError::Invalid)?;
            octets[index] = (high << 4) | low;
            index += 1;
            offset += 2;
            if index < 6 {
                let separator = bytes[offset];
                if separator != b':' && separator != b'-' {
                    return Err(AddrError::Invalid);
                }
                offset += 1;
            }
        }
        Ok(Self(octets))
    }
}

impl fmt::Display for MacAddr {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
            self.0[0], self.0[1], self.0[2], self.0[3], self.0[4], self.0[5]
        )
    }
}

/// A 32-bit IPv4 address in network byte order.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Default)]
pub struct Ipv4Addr([u8; 4]);

impl Ipv4Addr {
    /// Unspecified address `0.0.0.0`.
    pub const UNSPECIFIED: Self = Self([0; 4]);
    /// Limited broadcast address `255.255.255.255`.
    pub const BROADCAST: Self = Self([255; 4]);
    /// Loopback address `127.0.0.1`.
    pub const LOOPBACK: Self = Self([127, 0, 0, 1]);

    /// Builds an IPv4 address from four octets.
    pub const fn new(octets: [u8; 4]) -> Self {
        Self(octets)
    }

    /// Builds an IPv4 address from a host-order integer.
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits.to_be_bytes())
    }

    /// Returns the address as a host-order integer.
    pub const fn to_bits(self) -> u32 {
        u32::from_be_bytes(self.0)
    }

    /// Returns the four octets.
    pub const fn octets(self) -> [u8; 4] {
        self.0
    }

    /// Returns true for `0.0.0.0`.
    pub const fn is_unspecified(self) -> bool {
        self.0[0] == 0 && self.0[1] == 0 && self.0[2] == 0 && self.0[3] == 0
    }

    /// Returns true for the whole `127.0.0.0/8` block.
    pub const fn is_loopback(self) -> bool {
        self.0[0] == 127
    }

    /// Returns true for `224.0.0.0/4`.
    pub const fn is_multicast(self) -> bool {
        self.0[0] & 0xf0 == 0xe0
    }

    /// Returns true for the limited broadcast address.
    pub const fn is_broadcast(self) -> bool {
        self.0[0] == 255 && self.0[1] == 255 && self.0[2] == 255 && self.0[3] == 255
    }

    /// Returns true for `169.254.0.0/16`.
    pub const fn is_link_local(self) -> bool {
        self.0[0] == 169 && self.0[1] == 254
    }

    /// Returns true for private RFC 1918 ranges.
    pub const fn is_private(self) -> bool {
        self.0[0] == 10
            || (self.0[0] == 172 && self.0[1] >= 16 && self.0[1] <= 31)
            || (self.0[0] == 192 && self.0[1] == 168)
    }

    /// Returns true when this address lies inside `prefix`.
    pub const fn in_prefix(self, prefix: Ipv4Prefix) -> bool {
        let mask = prefix.mask_bits();
        (self.to_bits() & mask) == (prefix.address().to_bits() & mask)
    }

    /// Parses dotted-decimal IPv4 text.
    pub fn parse(text: &str) -> Result<Self, AddrError> {
        let bytes = text.as_bytes();
        if bytes.is_empty() {
            return Err(AddrError::Invalid);
        }
        let mut octets = [0u8; 4];
        let mut index = 0usize;
        let mut position = 0usize;
        while position < bytes.len() {
            if index >= 4 {
                return Err(AddrError::Invalid);
            }
            let start = position;
            let mut value: u16 = 0;
            while position < bytes.len() && bytes[position] != b'.' {
                let digit = bytes[position].wrapping_sub(b'0');
                if digit > 9 {
                    return Err(AddrError::Invalid);
                }
                value = value
                    .checked_mul(10)
                    .and_then(|v| v.checked_add(u16::from(digit)))
                    .ok_or(AddrError::Overflow)?;
                if value > 255 {
                    return Err(AddrError::Overflow);
                }
                position += 1;
            }
            if position == start || (position - start > 1 && bytes[start] == b'0') {
                return Err(AddrError::Invalid);
            }
            octets[index] = value as u8;
            index += 1;
            if position < bytes.len() {
                if bytes[position] != b'.' {
                    return Err(AddrError::Invalid);
                }
                position += 1;
                if position == bytes.len() {
                    return Err(AddrError::Invalid);
                }
            }
        }
        if index != 4 {
            return Err(AddrError::Invalid);
        }
        Ok(Self(octets))
    }
}

impl fmt::Display for Ipv4Addr {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}.{}.{}.{}",
            self.0[0], self.0[1], self.0[2], self.0[3]
        )
    }
}

/// An IPv4 CIDR prefix.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ipv4Prefix {
    address: Ipv4Addr,
    prefix_len: u8,
}

impl Ipv4Prefix {
    /// Creates a prefix, rejecting lengths above 32.
    pub const fn new(address: Ipv4Addr, prefix_len: u8) -> Result<Self, AddrError> {
        if prefix_len > 32 {
            return Err(AddrError::InvalidPrefix);
        }
        Ok(Self {
            address,
            prefix_len,
        })
    }

    /// Parses `a.b.c.d/n` text.
    pub fn parse(text: &str) -> Result<Self, AddrError> {
        let Some((addr_text, len_text)) = split_once(text, '/') else {
            return Err(AddrError::Invalid);
        };
        let address = Ipv4Addr::parse(addr_text)?;
        let prefix_len = parse_decimal_u8(len_text)?;
        Self::new(address, prefix_len)
    }

    /// Returns the configured address.
    pub const fn address(self) -> Ipv4Addr {
        self.address
    }

    /// Returns the prefix length.
    pub const fn prefix_len(self) -> u8 {
        self.prefix_len
    }

    /// Returns the host-order netmask.
    pub const fn mask_bits(self) -> u32 {
        if self.prefix_len == 0 {
            0
        } else {
            u32::MAX << (32 - self.prefix_len)
        }
    }

    /// Returns the network address with host bits cleared.
    pub const fn network(self) -> Ipv4Addr {
        Ipv4Addr::from_bits(self.address.to_bits() & self.mask_bits())
    }

    /// Returns the directed broadcast address.
    pub const fn broadcast(self) -> Ipv4Addr {
        Ipv4Addr::from_bits(self.network().to_bits() | !self.mask_bits())
    }

    /// Returns true when `address` is inside this prefix.
    pub const fn contains(self, address: Ipv4Addr) -> bool {
        address.in_prefix(self)
    }
}

impl fmt::Display for Ipv4Prefix {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.address, self.prefix_len)
    }
}

/// A 128-bit IPv6 address.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Default)]
pub struct Ipv6Addr([u8; 16]);

impl Ipv6Addr {
    /// Unspecified address `::`.
    pub const UNSPECIFIED: Self = Self([0; 16]);
    /// Loopback address `::1`.
    pub const LOOPBACK: Self = Self([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    /// All-nodes link-local multicast `ff02::1`.
    pub const ALL_NODES_LINK_LOCAL: Self =
        Self([0xff, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    /// All-routers link-local multicast `ff02::2`.
    pub const ALL_ROUTERS_LINK_LOCAL: Self =
        Self([0xff, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2]);

    /// Builds an IPv6 address from sixteen octets.
    pub const fn from_octets(octets: [u8; 16]) -> Self {
        Self(octets)
    }

    /// Returns the sixteen octets.
    pub const fn octets(self) -> [u8; 16] {
        self.0
    }

    /// Returns the eight 16-bit segments.
    pub const fn segments(self) -> [u16; 8] {
        [
            u16::from_be_bytes([self.0[0], self.0[1]]),
            u16::from_be_bytes([self.0[2], self.0[3]]),
            u16::from_be_bytes([self.0[4], self.0[5]]),
            u16::from_be_bytes([self.0[6], self.0[7]]),
            u16::from_be_bytes([self.0[8], self.0[9]]),
            u16::from_be_bytes([self.0[10], self.0[11]]),
            u16::from_be_bytes([self.0[12], self.0[13]]),
            u16::from_be_bytes([self.0[14], self.0[15]]),
        ]
    }

    /// Returns true for `::`.
    pub const fn is_unspecified(self) -> bool {
        let mut index = 0usize;
        while index < 16 {
            if self.0[index] != 0 {
                return false;
            }
            index += 1;
        }
        true
    }

    /// Returns true for `::1`.
    pub const fn is_loopback(self) -> bool {
        let mut index = 0usize;
        while index < 15 {
            if self.0[index] != 0 {
                return false;
            }
            index += 1;
        }
        self.0[15] == 1
    }

    /// Returns true for `ff00::/8`.
    pub const fn is_multicast(self) -> bool {
        self.0[0] == 0xff
    }

    /// Returns true for `fe80::/10`.
    pub const fn is_link_local(self) -> bool {
        self.0[0] == 0xfe && self.0[1] & 0xc0 == 0x80
    }

    /// Returns true for `ff02::/16`.
    pub const fn is_link_local_multicast(self) -> bool {
        self.0[0] == 0xff && self.0[1] == 0x02
    }

    /// Builds the solicited-node multicast address `ff02::1:ffXX:XXXX`.
    pub const fn solicited_node_multicast(self) -> Self {
        Self([
            0xff, 0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x01, 0xff, self.0[13], self.0[14], self.0[15],
        ])
    }

    /// Builds an IPv6 link-local address from a MAC using modified EUI-64.
    pub const fn link_local_from_mac(mac: MacAddr) -> Self {
        let iid = mac.eui64_iid();
        Self([
            0xfe, 0x80, 0, 0, 0, 0, 0, 0, iid[0], iid[1], iid[2], iid[3], iid[4], iid[5], iid[6],
            iid[7],
        ])
    }

    /// Returns true when this address lies inside `prefix`.
    pub const fn in_prefix(self, prefix: Ipv6Prefix) -> bool {
        let full_bytes = (prefix.prefix_len / 8) as usize;
        let remaining_bits = prefix.prefix_len % 8;
        let mut index = 0usize;
        while index < full_bytes {
            if self.0[index] != prefix.address.0[index] {
                return false;
            }
            index += 1;
        }
        if remaining_bits == 0 {
            return true;
        }
        let mask = 0xffu8 << (8 - remaining_bits);
        (self.0[full_bytes] & mask) == (prefix.address.0[full_bytes] & mask)
    }

    /// Parses an IPv6 address with optional `::` compression.
    ///
    /// The accepted grammar is hexadecimal groups separated by colons. An
    /// embedded dotted-quad suffix is not accepted.
    pub fn parse(text: &str) -> Result<Self, AddrError> {
        let bytes = text.as_bytes();
        if bytes.len() < 2 {
            return Err(AddrError::Invalid);
        }
        let mut segments = [0u16; 8];
        let mut count = 0usize;
        let mut compressed_at: Option<usize> = None;
        let mut position = 0usize;

        if bytes.starts_with(b"::") {
            compressed_at = Some(0);
            position = 2;
            if position == bytes.len() {
                return Ok(Self::UNSPECIFIED);
            }
        } else if bytes[0] == b':' {
            return Err(AddrError::Invalid);
        }

        while position < bytes.len() {
            if count >= 8 {
                return Err(AddrError::Invalid);
            }
            let start = position;
            let mut value: u16 = 0;
            let mut digits = 0usize;
            while position < bytes.len() && bytes[position] != b':' {
                let digit = hex_nibble(bytes[position]).ok_or(AddrError::Invalid)?;
                value = value
                    .checked_mul(16)
                    .and_then(|v| v.checked_add(u16::from(digit)))
                    .ok_or(AddrError::Overflow)?;
                digits += 1;
                if digits > 4 {
                    return Err(AddrError::Overflow);
                }
                position += 1;
            }
            if position == start {
                return Err(AddrError::Invalid);
            }
            segments[count] = value;
            count += 1;

            if position == bytes.len() {
                break;
            }
            if bytes[position] != b':' {
                return Err(AddrError::Invalid);
            }
            position += 1;
            if position == bytes.len() {
                return Err(AddrError::Invalid);
            }
            if bytes[position] == b':' {
                if compressed_at.is_some() {
                    return Err(AddrError::Invalid);
                }
                compressed_at = Some(count);
                position += 1;
                if position == bytes.len() {
                    break;
                }
            }
        }

        if let Some(index) = compressed_at {
            if count >= 8 {
                return Err(AddrError::Invalid);
            }
            let tail = count - index;
            let mut output = [0u16; 8];
            let mut cursor = 0usize;
            while cursor < index {
                output[cursor] = segments[cursor];
                cursor += 1;
            }
            let mut tail_index = 0usize;
            while tail_index < tail {
                output[8 - tail + tail_index] = segments[index + tail_index];
                tail_index += 1;
            }
            return Ok(Self::from_segments(output));
        }

        if count != 8 {
            return Err(AddrError::Invalid);
        }
        Ok(Self::from_segments(segments))
    }

    /// Builds an address from eight 16-bit segments.
    pub const fn from_segments(segments: [u16; 8]) -> Self {
        let mut octets = [0u8; 16];
        let mut index = 0usize;
        while index < 8 {
            let bytes = segments[index].to_be_bytes();
            octets[index * 2] = bytes[0];
            octets[index * 2 + 1] = bytes[1];
            index += 1;
        }
        Self(octets)
    }
}

impl fmt::Display for Ipv6Addr {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let segments = self.segments();
        let mut best_start = 0usize;
        let mut best_len = 0usize;
        let mut current_start = 0usize;
        let mut current_len = 0usize;
        let mut index = 0usize;
        while index < 8 {
            if segments[index] == 0 {
                if current_len == 0 {
                    current_start = index;
                }
                current_len += 1;
                if current_len > best_len {
                    best_start = current_start;
                    best_len = current_len;
                }
            } else {
                current_len = 0;
            }
            index += 1;
        }
        if best_len < 2 {
            best_len = 0;
        }
        let mut first = true;
        let mut need_colon = false;
        let mut i = 0usize;
        while i < 8 {
            if best_len > 0 && i == best_start {
                formatter.write_str("::")?;
                first = false;
                need_colon = false;
                i += best_len;
                continue;
            }
            if !first && need_colon {
                formatter.write_str(":")?;
            }
            write!(formatter, "{:x}", segments[i])?;
            first = false;
            need_colon = true;
            i += 1;
        }
        Ok(())
    }
}

/// An IPv6 CIDR prefix.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ipv6Prefix {
    address: Ipv6Addr,
    prefix_len: u8,
}

impl Ipv6Prefix {
    /// Creates a prefix, rejecting lengths above 128.
    pub const fn new(address: Ipv6Addr, prefix_len: u8) -> Result<Self, AddrError> {
        if prefix_len > 128 {
            return Err(AddrError::InvalidPrefix);
        }
        Ok(Self {
            address,
            prefix_len,
        })
    }

    /// Parses `address/length` text.
    pub fn parse(text: &str) -> Result<Self, AddrError> {
        let Some((addr_text, len_text)) = split_once(text, '/') else {
            return Err(AddrError::Invalid);
        };
        let address = Ipv6Addr::parse(addr_text)?;
        let prefix_len = parse_decimal_u8(len_text)?;
        Self::new(address, prefix_len)
    }

    /// Returns the configured address.
    pub const fn address(self) -> Ipv6Addr {
        self.address
    }

    /// Returns the prefix length.
    pub const fn prefix_len(self) -> u8 {
        self.prefix_len
    }

    /// Returns true when `address` lies inside this prefix.
    pub const fn contains(self, address: Ipv6Addr) -> bool {
        address.in_prefix(self)
    }

    /// Returns the prefix with host bits cleared.
    pub const fn network(self) -> Ipv6Addr {
        let mut octets = self.address.octets();
        let full_bytes = (self.prefix_len / 8) as usize;
        let remaining_bits = self.prefix_len % 8;
        let mut index = full_bytes;
        if remaining_bits > 0 && index < 16 {
            octets[index] &= 0xffu8 << (8 - remaining_bits);
            index += 1;
        }
        while index < 16 {
            octets[index] = 0;
            index += 1;
        }
        Ipv6Addr::from_octets(octets)
    }
}

impl fmt::Display for Ipv6Prefix {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}/{}", self.address, self.prefix_len)
    }
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn split_once(text: &str, delimiter: char) -> Option<(&str, &str)> {
    let bytes = text.as_bytes();
    let delim = delimiter as u8;
    let index = bytes.iter().position(|byte| *byte == delim)?;
    Some((&text[..index], &text[index + 1..]))
}

fn parse_decimal_u8(text: &str) -> Result<u8, AddrError> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > 3 {
        return Err(AddrError::Invalid);
    }
    let mut value: u16 = 0;
    for byte in bytes {
        if !byte.is_ascii_digit() {
            return Err(AddrError::Invalid);
        }
        value = value * 10 + u16::from(*byte - b'0');
        if value > 255 {
            return Err(AddrError::InvalidPrefix);
        }
    }
    if bytes.len() > 1 && bytes[0] == b'0' {
        return Err(AddrError::Invalid);
    }
    Ok(value as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::format;
    use std::string::ToString;

    #[test]
    fn mac_parse_and_display() {
        let mac = MacAddr::parse("02:11:22:33:44:55").unwrap();
        assert_eq!(mac.octets(), [0x02, 0x11, 0x22, 0x33, 0x44, 0x55]);
        assert!(mac.is_local());
        assert!(!mac.is_multicast());
        assert_eq!(format!("{mac}"), "02:11:22:33:44:55");
        assert_eq!(
            MacAddr::parse("AA-BB-CC-DD-EE-FF").unwrap().octets(),
            [0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]
        );
        assert!(MacAddr::parse("02:11:22:33:44").is_err());
        assert!(MacAddr::parse("02:11:22:33:44:5g").is_err());
    }

    #[test]
    fn mac_flags_and_eui64() {
        assert!(MacAddr::BROADCAST.is_broadcast());
        assert!(MacAddr::BROADCAST.is_multicast());
        assert!(MacAddr::UNSPECIFIED.is_unspecified());
        let iid = MacAddr::new([0x00, 0x11, 0x22, 0x33, 0x44, 0x55]).eui64_iid();
        assert_eq!(iid, [0x02, 0x11, 0x22, 0xff, 0xfe, 0x33, 0x44, 0x55]);
    }

    #[test]
    fn ipv4_parse_and_classification() {
        let addr = Ipv4Addr::parse("192.168.1.10").unwrap();
        assert_eq!(addr.octets(), [192, 168, 1, 10]);
        assert_eq!(format!("{addr}"), "192.168.1.10");
        assert!(addr.is_private());
        assert!(Ipv4Addr::LOOPBACK.is_loopback());
        assert!(Ipv4Addr::parse("127.1.2.3").unwrap().is_loopback());
        assert!(Ipv4Addr::BROADCAST.is_broadcast());
        assert!(Ipv4Addr::parse("169.254.1.1").unwrap().is_link_local());
        assert!(Ipv4Addr::parse("224.0.0.1").unwrap().is_multicast());
        assert_eq!(Ipv4Addr::new([192, 168, 1, 0]).octets(), [192, 168, 1, 0]);
        assert!(!Ipv4Addr::parse("223.255.255.255").unwrap().is_multicast());
    }

    #[test]
    fn ipv4_rejects_bad_text() {
        for text in [
            "",
            "1.2.3",
            "1.2.3.4.5",
            "256.1.1.1",
            "01.2.3.4",
            "1..2.3",
            "1.2.3.",
            "-1.2.3.4",
            "a.b.c.d",
        ] {
            assert!(Ipv4Addr::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn ipv4_prefix_masks_and_containment() {
        let prefix = Ipv4Prefix::parse("192.168.1.77/24").unwrap();
        assert_eq!(prefix.prefix_len(), 24);
        assert_eq!(prefix.network().to_string(), "192.168.1.0");
        assert_eq!(prefix.broadcast().to_string(), "192.168.1.255");
        assert!(prefix.contains(Ipv4Addr::new([192, 168, 1, 200])));
        assert!(!prefix.contains(Ipv4Addr::new([192, 168, 2, 1])));
        let all = Ipv4Prefix::new(Ipv4Addr::UNSPECIFIED, 0).unwrap();
        assert_eq!(all.mask_bits(), 0);
        assert_eq!(all.broadcast().to_string(), "255.255.255.255");
        let host = Ipv4Prefix::new(Ipv4Addr::new([10, 0, 0, 1]), 32).unwrap();
        assert_eq!(host.network().to_string(), "10.0.0.1");
        assert_eq!(host.broadcast().to_string(), "10.0.0.1");
        assert!(Ipv4Prefix::new(Ipv4Addr::UNSPECIFIED, 33).is_err());
        assert!(Ipv4Prefix::parse("10.0.0.1").is_err());
        assert!(Ipv4Prefix::parse("10.0.0.1/024").is_err());
    }

    #[test]
    fn ipv6_parse_and_display_round_trip() {
        let cases = [
            ("::", "::"),
            ("::1", "::1"),
            ("fe80::1", "fe80::1"),
            ("2001:db8::1", "2001:db8::1"),
            ("2001:0db8:0000:0000:0000:0000:0000:0001", "2001:db8::1"),
            ("ff02::1:ff00:1", "ff02::1:ff00:1"),
            ("2001:db8:0:1:1:1:1:1", "2001:db8:0:1:1:1:1:1"),
            ("1:0:0:2:0:0:0:3", "1:0:0:2::3"),
        ];
        for (input, expected) in cases {
            let addr = Ipv6Addr::parse(input).unwrap();
            assert_eq!(format!("{addr}"), expected, "{input}");
            let parsed = Ipv6Addr::parse(expected).unwrap();
            assert_eq!(addr, parsed);
        }
    }

    #[test]
    fn ipv6_rejects_bad_text() {
        for text in [
            "",
            ":",
            ":::",
            "1::2::3",
            "1:2:3:4:5:6:7",
            "1:2:3:4:5:6:7:8:9",
            "1:2:3:4:5:6:7:8::",
            "::1:2:3:4:5:6:7:8",
            "12345::1",
            "gggg::1",
            "1:2:3:4:5:6:7:",
            ":1:2:3:4:5:6:7",
        ] {
            assert!(Ipv6Addr::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn ipv6_classification_and_prefixes() {
        assert!(Ipv6Addr::UNSPECIFIED.is_unspecified());
        assert!(Ipv6Addr::LOOPBACK.is_loopback());
        let link = Ipv6Addr::link_local_from_mac(MacAddr::new([0, 0x11, 0x22, 0x33, 0x44, 0x55]));
        assert!(link.is_link_local());
        assert_eq!(format!("{link}"), "fe80::211:22ff:fe33:4455");
        let solicited = link.solicited_node_multicast();
        assert!(solicited.is_multicast());
        assert!(solicited.is_link_local_multicast());
        assert_eq!(format!("{solicited}"), "ff02::1:ff33:4455");
        let prefix = Ipv6Prefix::parse("2001:db8:abcd::/48").unwrap();
        assert_eq!(prefix.network().to_string(), "2001:db8:abcd::");
        assert!(prefix.contains(Ipv6Addr::parse("2001:db8:abcd:1::5").unwrap()));
        assert!(!prefix.contains(Ipv6Addr::parse("2001:db8:abce::1").unwrap()));
        let odd = Ipv6Prefix::parse("2001:db8::/37").unwrap();
        assert!(odd.contains(Ipv6Addr::parse("2001:db8:7::1").unwrap()));
        assert!(!odd.contains(Ipv6Addr::parse("2001:db8:800::1").unwrap()));
        assert!(Ipv6Prefix::new(Ipv6Addr::UNSPECIFIED, 129).is_err());
    }
}
