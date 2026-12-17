//! Ethernet II frame parsing and construction.

use crate::NetError;
use crate::addr::MacAddr;

/// Fixed Ethernet II header length.
pub const ETHERNET_HEADER_LEN: usize = 14;
/// Maximum Ethernet frame payload without an 802.1Q tag (1500 bytes).
pub const ETHERNET_MAX_PAYLOAD: usize = 1500;

/// Common EtherType values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u16)]
pub enum EtherType {
    /// IPv4 (`0x0800`).
    Ipv4 = 0x0800,
    /// ARP (`0x0806`).
    Arp = 0x0806,
    /// IPv6 (`0x86dd`).
    Ipv6 = 0x86dd,
}

impl EtherType {
    /// Parses a raw EtherType value.
    pub const fn from_u16(value: u16) -> Result<Self, NetError> {
        match value {
            0x0800 => Ok(Self::Ipv4),
            0x0806 => Ok(Self::Arp),
            0x86dd => Ok(Self::Ipv6),
            _ => Err(NetError::Unsupported),
        }
    }

    /// Returns the wire value.
    pub const fn as_u16(self) -> u16 {
        self as u16
    }
}

/// A borrowed Ethernet II frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EthernetFrame<'a> {
    /// Destination MAC.
    pub destination: MacAddr,
    /// Source MAC.
    pub source: MacAddr,
    /// Payload EtherType.
    pub ether_type: EtherType,
    /// Payload bytes after the 14-byte header.
    pub payload: &'a [u8],
}

impl<'a> EthernetFrame<'a> {
    /// Parses one Ethernet II frame.
    ///
    /// Frames shorter than the header are rejected. VLAN tags and unknown
    /// EtherTypes are rejected with [`NetError::Unsupported`] or
    /// [`NetError::Truncated`]; callers can inspect payloads after a successful
    /// parse. Extra trailing padding bytes are retained in `payload`.
    pub fn parse(frame: &'a [u8]) -> Result<Self, NetError> {
        if frame.len() < ETHERNET_HEADER_LEN {
            return Err(NetError::Truncated);
        }
        let mut destination = [0u8; 6];
        let mut source = [0u8; 6];
        destination.copy_from_slice(&frame[..6]);
        source.copy_from_slice(&frame[6..12]);
        let raw_type = u16::from_be_bytes([frame[12], frame[13]]);
        let ether_type = EtherType::from_u16(raw_type)?;
        Ok(Self {
            destination: MacAddr::new(destination),
            source: MacAddr::new(source),
            ether_type,
            payload: &frame[ETHERNET_HEADER_LEN..],
        })
    }

    /// Builds an Ethernet II frame into `out`, returning bytes written.
    pub fn build(
        destination: MacAddr,
        source: MacAddr,
        ether_type: EtherType,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        if payload.len() > ETHERNET_MAX_PAYLOAD {
            return Err(NetError::TooLarge);
        }
        let total = ETHERNET_HEADER_LEN
            .checked_add(payload.len())
            .ok_or(NetError::TooLarge)?;
        if out.len() < total {
            return Err(NetError::BufferTooSmall);
        }
        out[..6].copy_from_slice(&destination.octets());
        out[6..12].copy_from_slice(&source.octets());
        out[12..14].copy_from_slice(&ether_type.as_u16().to_be_bytes());
        out[ETHERNET_HEADER_LEN..total].copy_from_slice(payload);
        Ok(total)
    }

    /// Returns the payload length.
    pub const fn payload_len(&self) -> usize {
        self.payload.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_build_round_trip() {
        let dst = MacAddr::new([0xff; 6]);
        let src = MacAddr::new([0x02, 0, 0, 0, 0, 1]);
        let payload = [0x45u8, 0, 0, 20];
        let mut frame = [0u8; 64];
        let len = EthernetFrame::build(dst, src, EtherType::Ipv4, &payload, &mut frame).unwrap();
        assert_eq!(len, ETHERNET_HEADER_LEN + payload.len());
        let parsed = EthernetFrame::parse(&frame[..len]).unwrap();
        assert_eq!(parsed.destination, dst);
        assert_eq!(parsed.source, src);
        assert_eq!(parsed.ether_type, EtherType::Ipv4);
        assert_eq!(parsed.payload, payload);
    }

    #[test]
    fn build_rejects_overflow_and_small_buffers() {
        let mut frame = [0u8; 8];
        assert_eq!(
            EthernetFrame::build(
                MacAddr::UNSPECIFIED,
                MacAddr::UNSPECIFIED,
                EtherType::Arp,
                &[0; 4],
                &mut frame
            ),
            Err(NetError::BufferTooSmall)
        );
        let mut large = [0u8; 2048];
        assert_eq!(
            EthernetFrame::build(
                MacAddr::UNSPECIFIED,
                MacAddr::UNSPECIFIED,
                EtherType::Arp,
                &[0; ETHERNET_MAX_PAYLOAD + 1],
                &mut large
            ),
            Err(NetError::TooLarge)
        );
    }

    #[test]
    fn parse_rejects_bad_frames() {
        assert_eq!(EthernetFrame::parse(&[0u8; 13]), Err(NetError::Truncated));
        let mut frame = [0u8; 14];
        frame[12] = 0x99;
        frame[13] = 0x99;
        assert_eq!(EthernetFrame::parse(&frame), Err(NetError::Unsupported));
        let mut vlan = [0u8; 18];
        vlan[12] = 0x81;
        vlan[13] = 0x00;
        assert_eq!(EthernetFrame::parse(&vlan), Err(NetError::Unsupported));
    }
}
