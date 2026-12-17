//! IPv4, ICMPv4 and UDP packet parsing and construction.

use crate::NetError;
use crate::addr::{Ipv4Addr, Ipv6Addr};
use crate::checksum::{
    ChecksumAccumulator, internet_checksum, ipv4_transport_checksum, ipv6_transport_checksum,
    verify_internet_checksum,
};

/// Minimum IPv4 header length.
pub const IPV4_MIN_HEADER_LEN: usize = 20;
/// Largest IPv4 header length with options.
pub const IPV4_MAX_HEADER_LEN: usize = 60;
/// Protocol number for ICMP.
pub const IPV4_PROTOCOL_ICMP: u8 = 1;
/// Protocol number for TCP.
pub const IPV4_PROTOCOL_TCP: u8 = 6;
/// Protocol number for UDP.
pub const IPV4_PROTOCOL_UDP: u8 = 17;
/// IPv4 flag: more fragments.
pub const IPV4_FLAG_MORE_FRAGMENTS: u16 = 0x2000;
/// IPv4 flag: don't fragment.
pub const IPV4_FLAG_DONT_FRAGMENT: u16 = 0x4000;

/// A parsed IPv4 packet with borrowed header and payload slices.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ipv4Packet<'a> {
    /// Header length in 32-bit words (IHL).
    pub ihl: u8,
    /// Differentiated services / ECN byte.
    pub dscp_ecn: u8,
    /// Total packet length including header.
    pub total_len: u16,
    /// Identification field.
    pub identification: u16,
    /// Flags and fragment offset field.
    pub flags_fragment: u16,
    /// Time to live.
    pub ttl: u8,
    /// Upper-layer protocol number.
    pub protocol: u8,
    /// Source address.
    pub source: Ipv4Addr,
    /// Destination address.
    pub destination: Ipv4Addr,
    /// Packet payload after the IPv4 header.
    pub payload: &'a [u8],
}

impl<'a> Ipv4Packet<'a> {
    /// Parses and validates one IPv4 packet.
    ///
    /// Rejects wrong versions, short headers, lengths that exceed the supplied
    /// slice or IHL, and bad header checksums. Fragmented packets are parsed so
    /// callers can inspect the fields, but [`Self::parse_unfragmented`] rejects
    /// them explicitly.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, NetError> {
        if bytes.len() < IPV4_MIN_HEADER_LEN {
            return Err(NetError::Truncated);
        }
        let version = bytes[0] >> 4;
        if version != 4 {
            return Err(NetError::Invalid);
        }
        let ihl = bytes[0] & 0x0f;
        let header_len = usize::from(ihl).checked_mul(4).ok_or(NetError::Invalid)?;
        if !(IPV4_MIN_HEADER_LEN..=IPV4_MAX_HEADER_LEN).contains(&header_len) {
            return Err(NetError::Invalid);
        }
        if bytes.len() < header_len {
            return Err(NetError::Truncated);
        }
        let total_len = u16::from_be_bytes([bytes[2], bytes[3]]);
        let total_len_usize = usize::from(total_len);
        if total_len_usize < header_len || total_len_usize > bytes.len() {
            return Err(NetError::Invalid);
        }
        if !verify_internet_checksum(&bytes[..header_len]) {
            return Err(NetError::Checksum);
        }
        let flags_fragment = u16::from_be_bytes([bytes[6], bytes[7]]);
        Ok(Self {
            ihl,
            dscp_ecn: bytes[1],
            total_len,
            identification: u16::from_be_bytes([bytes[4], bytes[5]]),
            flags_fragment,
            ttl: bytes[8],
            protocol: bytes[9],
            source: Ipv4Addr::new([bytes[12], bytes[13], bytes[14], bytes[15]]),
            destination: Ipv4Addr::new([bytes[16], bytes[17], bytes[18], bytes[19]]),
            payload: &bytes[header_len..total_len_usize],
        })
    }

    /// Parses a packet and rejects fragmented packets.
    pub fn parse_unfragmented(bytes: &'a [u8]) -> Result<Self, NetError> {
        let packet = Self::parse(bytes)?;
        if packet.is_fragmented() {
            return Err(NetError::Unsupported);
        }
        Ok(packet)
    }

    /// Returns the header length in bytes.
    pub const fn header_len(&self) -> usize {
        (self.ihl as usize) * 4
    }

    /// Returns true when the more-fragments flag or a non-zero offset is set.
    pub const fn is_fragmented(&self) -> bool {
        (self.flags_fragment & IPV4_FLAG_MORE_FRAGMENTS) != 0 || (self.flags_fragment & 0x1fff) != 0
    }

    /// Returns true when the don't-fragment flag is set.
    pub const fn dont_fragment(&self) -> bool {
        (self.flags_fragment & IPV4_FLAG_DONT_FRAGMENT) != 0
    }

    /// Returns the fragment offset in 8-byte units.
    pub const fn fragment_offset(&self) -> u16 {
        self.flags_fragment & 0x1fff
    }

    /// Builds an IPv4 packet with no options into `out`.
    ///
    /// The header checksum is calculated and written. Returns total bytes
    /// written. `payload` must fit in one IPv4 packet.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        dscp_ecn: u8,
        identification: u16,
        flags_fragment: u16,
        ttl: u8,
        protocol: u8,
        source: Ipv4Addr,
        destination: Ipv4Addr,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        let total = IPV4_MIN_HEADER_LEN
            .checked_add(payload.len())
            .ok_or(NetError::TooLarge)?;
        if total > u16::MAX as usize {
            return Err(NetError::TooLarge);
        }
        if out.len() < total {
            return Err(NetError::BufferTooSmall);
        }
        out[0] = 0x45;
        out[1] = dscp_ecn;
        out[2..4].copy_from_slice(&(total as u16).to_be_bytes());
        out[4..6].copy_from_slice(&identification.to_be_bytes());
        out[6..8].copy_from_slice(&flags_fragment.to_be_bytes());
        out[8] = ttl;
        out[9] = protocol;
        out[10] = 0;
        out[11] = 0;
        out[12..16].copy_from_slice(&source.octets());
        out[16..20].copy_from_slice(&destination.octets());
        let header_checksum = internet_checksum(&out[..IPV4_MIN_HEADER_LEN]);
        out[10..12].copy_from_slice(&header_checksum.to_be_bytes());
        out[IPV4_MIN_HEADER_LEN..total].copy_from_slice(payload);
        Ok(total)
    }
}

/// ICMPv4 echo kind.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Icmpv4EchoKind {
    /// Echo reply (type 0).
    Reply,
    /// Echo request (type 8).
    Request,
}

impl Icmpv4EchoKind {
    /// Returns the ICMP type value.
    pub const fn as_u8(self) -> u8 {
        match self {
            Self::Reply => 0,
            Self::Request => 8,
        }
    }
}

/// A parsed ICMPv4 echo message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Icmpv4Echo<'a> {
    /// Echo kind.
    pub kind: Icmpv4EchoKind,
    /// Identifier chosen by the sender.
    pub identifier: u16,
    /// Sequence number.
    pub sequence: u16,
    /// Echo payload.
    pub payload: &'a [u8],
}

impl<'a> Icmpv4Echo<'a> {
    /// Parses and verifies an ICMPv4 echo request or reply.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, NetError> {
        if bytes.len() < 8 {
            return Err(NetError::Truncated);
        }
        if !verify_internet_checksum(bytes) {
            return Err(NetError::Checksum);
        }
        let kind = match (bytes[0], bytes[1]) {
            (0, 0) => Icmpv4EchoKind::Reply,
            (8, 0) => Icmpv4EchoKind::Request,
            _ => return Err(NetError::Unsupported),
        };
        Ok(Self {
            kind,
            identifier: u16::from_be_bytes([bytes[4], bytes[5]]),
            sequence: u16::from_be_bytes([bytes[6], bytes[7]]),
            payload: &bytes[8..],
        })
    }

    /// Builds an ICMPv4 echo message with checksum.
    pub fn build(
        kind: Icmpv4EchoKind,
        identifier: u16,
        sequence: u16,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        let total = 8usize
            .checked_add(payload.len())
            .ok_or(NetError::TooLarge)?;
        if out.len() < total {
            return Err(NetError::BufferTooSmall);
        }
        out[0] = kind.as_u8();
        out[1] = 0;
        out[2] = 0;
        out[3] = 0;
        out[4..6].copy_from_slice(&identifier.to_be_bytes());
        out[6..8].copy_from_slice(&sequence.to_be_bytes());
        out[8..total].copy_from_slice(payload);
        let checksum = internet_checksum(&out[..total]);
        out[2..4].copy_from_slice(&checksum.to_be_bytes());
        Ok(total)
    }
}

/// A parsed UDP datagram.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UdpDatagram<'a> {
    /// Source port.
    pub source_port: u16,
    /// Destination port.
    pub destination_port: u16,
    /// UDP length including the 8-byte header.
    pub length: u16,
    /// Checksum field as carried on the wire.
    pub checksum: u16,
    /// UDP payload.
    pub payload: &'a [u8],
    raw: &'a [u8],
}

impl<'a> UdpDatagram<'a> {
    /// Parses a UDP datagram without a pseudo-header checksum check.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, NetError> {
        if bytes.len() < 8 {
            return Err(NetError::Truncated);
        }
        let length = u16::from_be_bytes([bytes[4], bytes[5]]);
        let length_usize = usize::from(length);
        if length_usize < 8 || length_usize > bytes.len() {
            return Err(NetError::Invalid);
        }
        Ok(Self {
            source_port: u16::from_be_bytes([bytes[0], bytes[1]]),
            destination_port: u16::from_be_bytes([bytes[2], bytes[3]]),
            length,
            checksum: u16::from_be_bytes([bytes[6], bytes[7]]),
            payload: &bytes[8..length_usize],
            raw: &bytes[..length_usize],
        })
    }

    /// Verifies the IPv4 UDP checksum. A zero checksum means "no checksum" in
    /// IPv4 and is accepted by this helper.
    pub fn verify_ipv4_checksum(&self, source: Ipv4Addr, destination: Ipv4Addr) -> bool {
        if self.checksum == 0 {
            return true;
        }
        let mut header_without_checksum = [0u8; 8];
        header_without_checksum[..6].copy_from_slice(&self.raw[..6]);
        let computed = accumulated_transport_checksum_v4(
            source,
            destination,
            IPV4_PROTOCOL_UDP,
            &header_without_checksum,
            self.payload,
        );
        computed == self.checksum
    }

    /// Verifies the IPv6 UDP checksum. A zero checksum is rejected for IPv6.
    pub fn verify_ipv6_checksum(&self, source: Ipv6Addr, destination: Ipv6Addr) -> bool {
        if self.checksum == 0 {
            return false;
        }
        let computed = accumulated_transport_checksum_v6(
            source,
            destination,
            IPV4_PROTOCOL_UDP,
            &self.raw[..6],
            &[],
            self.payload,
        );
        computed == self.checksum
    }

    /// Builds a UDP datagram for IPv4 and writes the computed checksum.
    pub fn build_ipv4(
        source: Ipv4Addr,
        destination: Ipv4Addr,
        source_port: u16,
        destination_port: u16,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        let result = Self::build_unchecked(source_port, destination_port, payload, out)?;
        let mut checksum =
            ipv4_transport_checksum(source, destination, IPV4_PROTOCOL_UDP, &out[..result]);
        if checksum == 0 {
            checksum = 0xffff;
        }
        out[6..8].copy_from_slice(&checksum.to_be_bytes());
        Ok(result)
    }

    /// Builds a UDP datagram for IPv6 and writes the computed checksum.
    pub fn build_ipv6(
        source: Ipv6Addr,
        destination: Ipv6Addr,
        source_port: u16,
        destination_port: u16,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        let result = Self::build_unchecked(source_port, destination_port, payload, out)?;
        let checksum =
            ipv6_transport_checksum(source, destination, IPV4_PROTOCOL_UDP, &out[..result]);
        out[6..8].copy_from_slice(&checksum.to_be_bytes());
        Ok(result)
    }

    fn build_unchecked(
        source_port: u16,
        destination_port: u16,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        let total = 8usize
            .checked_add(payload.len())
            .ok_or(NetError::TooLarge)?;
        if total > u16::MAX as usize {
            return Err(NetError::TooLarge);
        }
        if out.len() < total {
            return Err(NetError::BufferTooSmall);
        }
        out[0..2].copy_from_slice(&source_port.to_be_bytes());
        out[2..4].copy_from_slice(&destination_port.to_be_bytes());
        out[4..6].copy_from_slice(&(total as u16).to_be_bytes());
        out[6] = 0;
        out[7] = 0;
        out[8..total].copy_from_slice(payload);
        Ok(total)
    }
}

pub(crate) fn accumulated_transport_checksum_v4(
    source: Ipv4Addr,
    destination: Ipv4Addr,
    protocol: u8,
    header_without_checksum: &[u8],
    payload: &[u8],
) -> u16 {
    let mut accumulator = ChecksumAccumulator::new();
    accumulator.add_bytes(&source.octets());
    accumulator.add_bytes(&destination.octets());
    accumulator.add_u16(0);
    accumulator.add_u16(protocol as u16);
    accumulator
        .add_u16((header_without_checksum.len() + payload.len()).min(u16::MAX as usize) as u16);
    accumulator.add_bytes(header_without_checksum);
    accumulator.add_bytes(payload);
    accumulator.finish()
}

pub(crate) fn accumulated_transport_checksum_v6(
    source: Ipv6Addr,
    destination: Ipv6Addr,
    next_header: u8,
    header_prefix_without_checksum: &[u8],
    header_suffix_after_checksum: &[u8],
    payload: &[u8],
) -> u16 {
    let mut accumulator = ChecksumAccumulator::new();
    accumulator.add_bytes(&source.octets());
    accumulator.add_bytes(&destination.octets());
    let length = header_prefix_without_checksum.len()
        + 2
        + header_suffix_after_checksum.len()
        + payload.len();
    accumulator.add_u32(length.min(u32::MAX as usize) as u32);
    accumulator.add_u32(0);
    accumulator.add_u16(next_header as u16);
    accumulator.add_bytes(header_prefix_without_checksum);
    accumulator.add_bytes(&[0, 0]);
    accumulator.add_bytes(header_suffix_after_checksum);
    accumulator.add_bytes(payload);
    accumulator.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_ipv4_bytes() -> [u8; 28] {
        let payload = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let mut bytes = [0u8; 28];
        Ipv4Packet::build(
            0,
            0x1234,
            IPV4_FLAG_DONT_FRAGMENT,
            64,
            IPV4_PROTOCOL_UDP,
            Ipv4Addr::new([192, 0, 2, 1]),
            Ipv4Addr::new([198, 51, 100, 2]),
            &payload,
            &mut bytes,
        )
        .unwrap();
        bytes
    }

    #[test]
    fn ipv4_round_trip_and_validation() {
        let bytes = sample_ipv4_bytes();
        let packet = Ipv4Packet::parse(&bytes).unwrap();
        assert_eq!(packet.ihl, 5);
        assert_eq!(packet.total_len, 28);
        assert_eq!(packet.identification, 0x1234);
        assert_eq!(packet.ttl, 64);
        assert_eq!(packet.protocol, IPV4_PROTOCOL_UDP);
        assert_eq!(packet.source, Ipv4Addr::new([192, 0, 2, 1]));
        assert_eq!(packet.destination, Ipv4Addr::new([198, 51, 100, 2]));
        assert_eq!(packet.payload, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(!packet.is_fragmented());
        assert!(packet.dont_fragment());
        assert!(Ipv4Packet::parse_unfragmented(&bytes).is_ok());
    }

    #[test]
    fn ipv4_rejects_bad_headers_and_checksum() {
        assert_eq!(Ipv4Packet::parse(&[0u8; 19]), Err(NetError::Truncated));
        let mut bytes = sample_ipv4_bytes();
        bytes[0] = 0x65;
        assert_eq!(Ipv4Packet::parse(&bytes), Err(NetError::Invalid));
        let mut bytes = sample_ipv4_bytes();
        bytes[0] = 0x44;
        assert_eq!(Ipv4Packet::parse(&bytes), Err(NetError::Invalid));
        let mut bytes = sample_ipv4_bytes();
        bytes[3] = 100;
        assert_eq!(Ipv4Packet::parse(&bytes), Err(NetError::Invalid));
        let mut bytes = sample_ipv4_bytes();
        bytes[10] ^= 0xff;
        assert_eq!(Ipv4Packet::parse(&bytes), Err(NetError::Checksum));
    }

    #[test]
    fn ipv4_fragment_policy_is_explicit() {
        let mut bytes = [0u8; 28];
        Ipv4Packet::build(
            0,
            1,
            IPV4_FLAG_MORE_FRAGMENTS,
            32,
            IPV4_PROTOCOL_ICMP,
            Ipv4Addr::new([10, 0, 0, 1]),
            Ipv4Addr::new([10, 0, 0, 2]),
            &[0; 6],
            &mut bytes,
        )
        .unwrap();
        let packet = Ipv4Packet::parse(&bytes).unwrap();
        assert!(packet.is_fragmented());
        assert_eq!(packet.fragment_offset(), 0);
        assert_eq!(
            Ipv4Packet::parse_unfragmented(&bytes),
            Err(NetError::Unsupported)
        );
        let mut offset_packet = [0u8; 28];
        Ipv4Packet::build(
            0,
            2,
            8,
            32,
            IPV4_PROTOCOL_ICMP,
            Ipv4Addr::new([10, 0, 0, 1]),
            Ipv4Addr::new([10, 0, 0, 2]),
            &[0; 8],
            &mut offset_packet,
        )
        .unwrap();
        let packet = Ipv4Packet::parse(&offset_packet).unwrap();
        assert_eq!(packet.fragment_offset(), 8);
        assert!(packet.is_fragmented());
    }

    #[test]
    fn ipv4_build_rejects_oversized_payload_and_small_buffer() {
        let mut out = [0u8; 20];
        assert_eq!(
            Ipv4Packet::build(
                0,
                0,
                0,
                64,
                17,
                Ipv4Addr::UNSPECIFIED,
                Ipv4Addr::UNSPECIFIED,
                &[0; 4],
                &mut out
            ),
            Err(NetError::BufferTooSmall)
        );
        let mut huge = [0u8; 20];
        assert_eq!(
            Ipv4Packet::build(
                0,
                0,
                0,
                64,
                17,
                Ipv4Addr::UNSPECIFIED,
                Ipv4Addr::UNSPECIFIED,
                &[0; 65516],
                &mut huge
            ),
            Err(NetError::TooLarge)
        );
    }

    #[test]
    fn icmpv4_echo_request_reply_round_trip() {
        let payload = [0xde, 0xad, 0xbe, 0xef];
        let mut request = [0u8; 32];
        let len =
            Icmpv4Echo::build(Icmpv4EchoKind::Request, 0x1234, 7, &payload, &mut request).unwrap();
        assert_eq!(len, 12);
        let parsed = Icmpv4Echo::parse(&request[..len]).unwrap();
        assert_eq!(parsed.kind, Icmpv4EchoKind::Request);
        assert_eq!(parsed.identifier, 0x1234);
        assert_eq!(parsed.sequence, 7);
        assert_eq!(parsed.payload, payload);

        let mut reply = [0u8; 32];
        let len = Icmpv4Echo::build(
            Icmpv4EchoKind::Reply,
            parsed.identifier,
            parsed.sequence,
            parsed.payload,
            &mut reply,
        )
        .unwrap();
        let parsed_reply = Icmpv4Echo::parse(&reply[..len]).unwrap();
        assert_eq!(parsed_reply.kind, Icmpv4EchoKind::Reply);
        assert_eq!(parsed_reply.payload, payload);
    }

    #[test]
    fn icmpv4_rejects_bad_checksum_and_type() {
        let mut bytes = [0u8; 8];
        Icmpv4Echo::build(Icmpv4EchoKind::Request, 1, 1, &[], &mut bytes).unwrap();
        let mut corrupted = bytes;
        corrupted[7] ^= 1;
        assert_eq!(Icmpv4Echo::parse(&corrupted), Err(NetError::Checksum));
        let mut unsupported = bytes;
        unsupported[0] = 3;
        unsupported[2] = 0;
        unsupported[3] = 0;
        let checksum = internet_checksum(&unsupported);
        unsupported[2..4].copy_from_slice(&checksum.to_be_bytes());
        assert_eq!(Icmpv4Echo::parse(&unsupported), Err(NetError::Unsupported));
    }

    #[test]
    fn udp_ipv4_round_trip_and_checksum_validation() {
        let source = Ipv4Addr::new([10, 0, 0, 1]);
        let destination = Ipv4Addr::new([10, 0, 0, 2]);
        let payload = b"hello nova";
        let mut datagram = [0u8; 64];
        let len =
            UdpDatagram::build_ipv4(source, destination, 5353, 53, payload, &mut datagram).unwrap();
        assert_eq!(len, 8 + payload.len());
        let parsed = UdpDatagram::parse(&datagram[..len]).unwrap();
        assert_eq!(parsed.source_port, 5353);
        assert_eq!(parsed.destination_port, 53);
        assert_eq!(parsed.payload, payload);
        assert!(parsed.verify_ipv4_checksum(source, destination));
        assert!(!parsed.verify_ipv4_checksum(Ipv4Addr::new([10, 0, 0, 9]), destination));
        assert_eq!(UdpDatagram::parse(&datagram[..7]), Err(NetError::Truncated));
        let mut bad_length = datagram;
        bad_length[5] = 100;
        assert_eq!(
            UdpDatagram::parse(&bad_length[..len]),
            Err(NetError::Invalid)
        );
    }

    #[test]
    fn udp_zero_ipv4_checksum_is_accepted_but_ipv6_rejects_it() {
        let mut bytes = [0u8; 8];
        bytes[4..6].copy_from_slice(&8u16.to_be_bytes());
        let parsed = UdpDatagram::parse(&bytes).unwrap();
        assert!(parsed.verify_ipv4_checksum(Ipv4Addr::LOOPBACK, Ipv4Addr::LOOPBACK));
        let v6a = Ipv6Addr::parse("::1").unwrap();
        assert!(!parsed.verify_ipv6_checksum(v6a, v6a));
    }

    #[test]
    fn udp_ipv6_round_trip() {
        let source = Ipv6Addr::parse("fe80::1").unwrap();
        let destination = Ipv6Addr::parse("fe80::2").unwrap();
        let mut out = [0u8; 32];
        let len =
            UdpDatagram::build_ipv6(source, destination, 1234, 5353, b"mdns", &mut out).unwrap();
        let parsed = UdpDatagram::parse(&out[..len]).unwrap();
        assert!(parsed.verify_ipv6_checksum(source, destination));
        assert!(!parsed.verify_ipv6_checksum(Ipv6Addr::parse("fe80::3").unwrap(), destination));
    }

    #[test]
    fn checksum_helpers_match_transport_module() {
        let source = Ipv4Addr::new([1, 2, 3, 4]);
        let destination = Ipv4Addr::new([5, 6, 7, 8]);
        let payload = [0u8; 10];
        let mut datagram = [0u8; 18];
        let len =
            UdpDatagram::build_ipv4(source, destination, 1, 2, &payload, &mut datagram).unwrap();
        let checksum = u16::from_be_bytes([datagram[6], datagram[7]]);
        // The generic helper computes over a zeroed checksum field.
        let mut zeroed = datagram;
        zeroed[6] = 0;
        zeroed[7] = 0;
        assert_eq!(
            checksum,
            ipv4_transport_checksum(source, destination, 17, &zeroed[..len])
        );
    }
}
