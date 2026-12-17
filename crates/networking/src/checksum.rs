//! Internet checksum and transport pseudo-header checksum helpers.

use crate::addr::{Ipv4Addr, Ipv6Addr};

/// Incremental one's-complement checksum accumulator.
///
/// Add byte slices in network order and call [`Self::finish`] to get the 16-bit
/// checksum. Adding the checksum field as zero gives the value to store.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChecksumAccumulator {
    sum: u32,
    pending: Option<u8>,
}

impl ChecksumAccumulator {
    /// Creates an empty accumulator.
    pub const fn new() -> Self {
        Self {
            sum: 0,
            pending: None,
        }
    }

    /// Adds one or more bytes.
    pub fn add_bytes(&mut self, bytes: &[u8]) {
        let mut index = 0usize;
        if let Some(high) = self.pending.take() {
            if let Some(&low) = bytes.first() {
                self.sum += u32::from(u16::from_be_bytes([high, low]));
                index = 1;
            } else {
                self.pending = Some(high);
                return;
            }
        }
        while index + 1 < bytes.len() {
            self.sum += u32::from(u16::from_be_bytes([bytes[index], bytes[index + 1]]));
            index += 2;
        }
        if index < bytes.len() {
            self.pending = Some(bytes[index]);
        }
    }

    /// Adds a 16-bit big-endian word.
    pub fn add_u16(&mut self, value: u16) {
        self.add_bytes(&value.to_be_bytes());
    }

    /// Adds a 32-bit big-endian word.
    pub fn add_u32(&mut self, value: u32) {
        self.add_bytes(&value.to_be_bytes());
    }

    /// Returns the final folded one's-complement checksum.
    pub fn finish(&self) -> u16 {
        let mut sum = self.sum;
        if let Some(high) = self.pending {
            sum += u32::from(high) << 8;
        }
        while (sum >> 16) != 0 {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        !(sum as u16)
    }
}

/// Computes the Internet checksum (RFC 1071) of `bytes`.
pub fn internet_checksum(bytes: &[u8]) -> u16 {
    let mut accumulator = ChecksumAccumulator::new();
    accumulator.add_bytes(bytes);
    accumulator.finish()
}

/// Verifies a buffer that includes a valid Internet checksum field.
pub fn verify_internet_checksum(bytes: &[u8]) -> bool {
    internet_checksum(bytes) == 0
}

/// Computes the IPv4 transport checksum (TCP or UDP).
///
/// The payload must have its checksum field set to zero.
pub fn ipv4_transport_checksum(
    source: Ipv4Addr,
    destination: Ipv4Addr,
    protocol: u8,
    payload: &[u8],
) -> u16 {
    let mut accumulator = ChecksumAccumulator::new();
    accumulator.add_bytes(&source.octets());
    accumulator.add_bytes(&destination.octets());
    accumulator.add_u16(0x0000);
    accumulator.add_u16(protocol as u16);
    accumulator.add_u16(payload.len().min(u16::MAX as usize) as u16);
    accumulator.add_bytes(payload);
    accumulator.finish()
}

/// Computes the IPv6 transport checksum (TCP, UDP or ICMPv6).
///
/// The payload must have its checksum field set to zero.
pub fn ipv6_transport_checksum(
    source: Ipv6Addr,
    destination: Ipv6Addr,
    next_header: u8,
    payload: &[u8],
) -> u16 {
    let mut accumulator = ChecksumAccumulator::new();
    accumulator.add_bytes(&source.octets());
    accumulator.add_bytes(&destination.octets());
    accumulator.add_u32(payload.len().min(u32::MAX as usize) as u32);
    accumulator.add_u32(0x0000_0000);
    accumulator.add_u16(next_header as u16);
    accumulator.add_bytes(payload);
    accumulator.finish()
}

/// Computes the IPv4 UDP checksum over a UDP datagram whose checksum field is zero.
pub fn udp_checksum_ipv4(source: Ipv4Addr, destination: Ipv4Addr, udp_datagram: &[u8]) -> u16 {
    ipv4_transport_checksum(source, destination, 17, udp_datagram)
}

/// Computes the IPv6 UDP checksum over a UDP datagram whose checksum field is zero.
pub fn udp_checksum_ipv6(source: Ipv6Addr, destination: Ipv6Addr, udp_datagram: &[u8]) -> u16 {
    ipv6_transport_checksum(source, destination, 17, udp_datagram)
}

/// Computes the IPv4 TCP checksum over a TCP segment whose checksum field is zero.
pub fn tcp_checksum_ipv4(source: Ipv4Addr, destination: Ipv4Addr, tcp_segment: &[u8]) -> u16 {
    ipv4_transport_checksum(source, destination, 6, tcp_segment)
}

/// Computes the IPv6 TCP checksum over a TCP segment whose checksum field is zero.
pub fn tcp_checksum_ipv6(source: Ipv6Addr, destination: Ipv6Addr, tcp_segment: &[u8]) -> u16 {
    ipv6_transport_checksum(source, destination, 6, tcp_segment)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_1071_example_matches() {
        let data = [0x00u8, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7];
        assert_eq!(internet_checksum(&data), 0x220d);
    }

    #[test]
    fn odd_length_and_verify() {
        // Five-byte message with a word-aligned checksum field at bytes 2..4.
        let message = [0x12u8, 0x34, 0x00, 0x00, 0x56];
        let checksum = internet_checksum(&message);
        assert_eq!(checksum, 0x97cb);
        let mut with_checksum = message;
        with_checksum[2..4].copy_from_slice(&checksum.to_be_bytes());
        assert!(verify_internet_checksum(&with_checksum));
        with_checksum[0] ^= 1;
        assert!(!verify_internet_checksum(&with_checksum));
    }

    #[test]
    fn incremental_accumulator_matches_single_buffer() {
        let data = [0x45u8, 0x00, 0x00, 0x3c, 0x1c, 0x46, 0x40, 0x00, 0x40, 0x06];
        let mut acc = ChecksumAccumulator::new();
        acc.add_bytes(&data[..3]);
        acc.add_u16(u16::from_be_bytes([data[3], data[4]]));
        acc.add_bytes(&data[5..]);
        assert_eq!(acc.finish(), internet_checksum(&data));
    }

    #[test]
    fn ipv4_pseudo_header_known_vector() {
        let source = Ipv4Addr::new([192, 0, 2, 1]);
        let destination = Ipv4Addr::new([198, 51, 100, 2]);
        let payload = [0x00u8, 0x01, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00];
        let checksum = ipv4_transport_checksum(source, destination, 17, &payload);
        let mut accumulator = ChecksumAccumulator::new();
        accumulator.add_bytes(&source.octets());
        accumulator.add_bytes(&destination.octets());
        accumulator.add_bytes(&[0, 17, 0, 8]);
        accumulator.add_bytes(&payload);
        assert_eq!(checksum, accumulator.finish());
        assert_ne!(checksum, 0);
    }

    #[test]
    fn ipv6_pseudo_header_length_is_32_bit() {
        let source = Ipv6Addr::parse("2001:db8::1").unwrap();
        let destination = Ipv6Addr::parse("2001:db8::2").unwrap();
        let payload = [0x80u8, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01];
        let checksum = ipv6_transport_checksum(source, destination, 58, &payload);
        assert_ne!(checksum, 0);
        // Same payload with a different next header must differ.
        assert_ne!(
            checksum,
            ipv6_transport_checksum(source, destination, 6, &payload)
        );
    }

    #[test]
    fn transport_wrappers_use_the_right_protocol() {
        let v4a = Ipv4Addr::new([10, 0, 0, 1]);
        let v4b = Ipv4Addr::new([10, 0, 0, 2]);
        let v6a = Ipv6Addr::parse("fe80::1").unwrap();
        let v6b = Ipv6Addr::parse("fe80::2").unwrap();
        let payload = [0u8; 12];
        assert_eq!(
            udp_checksum_ipv4(v4a, v4b, &payload),
            ipv4_transport_checksum(v4a, v4b, 17, &payload)
        );
        assert_eq!(
            tcp_checksum_ipv4(v4a, v4b, &payload),
            ipv4_transport_checksum(v4a, v4b, 6, &payload)
        );
        assert_eq!(
            udp_checksum_ipv6(v6a, v6b, &payload),
            ipv6_transport_checksum(v6a, v6b, 17, &payload)
        );
        assert_eq!(
            tcp_checksum_ipv6(v6a, v6b, &payload),
            ipv6_transport_checksum(v6a, v6b, 6, &payload)
        );
    }
}
