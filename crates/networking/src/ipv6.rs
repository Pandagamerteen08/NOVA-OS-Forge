//! IPv6, ICMPv6, Neighbor Discovery and SLAAC helpers.

use crate::NetError;
use crate::addr::{Ipv6Addr, Ipv6Prefix, MacAddr};
use crate::checksum::ipv6_transport_checksum;
use crate::ipv4::accumulated_transport_checksum_v6;

/// Fixed IPv6 header length.
pub const IPV6_HEADER_LEN: usize = 40;
/// Hop-by-hop options extension header.
pub const IPV6_NEXT_HOP_BY_HOP: u8 = 0;
/// TCP next header.
pub const IPV6_NEXT_TCP: u8 = 6;
/// UDP next header.
pub const IPV6_NEXT_UDP: u8 = 17;
/// Fragment extension header (rejected by this parser).
pub const IPV6_NEXT_FRAGMENT: u8 = 44;
/// ICMPv6 next header.
pub const IPV6_NEXT_ICMPV6: u8 = 58;
/// ICMPv6 echo request type.
pub const ICMPV6_ECHO_REQUEST: u8 = 128;
/// ICMPv6 echo reply type.
pub const ICMPV6_ECHO_REPLY: u8 = 129;
/// ICMPv6 router solicitation type.
pub const ICMPV6_ROUTER_SOLICITATION: u8 = 133;
/// ICMPv6 router advertisement type.
pub const ICMPV6_ROUTER_ADVERTISEMENT: u8 = 134;
/// ICMPv6 neighbor solicitation type.
pub const ICMPV6_NEIGHBOR_SOLICITATION: u8 = 135;
/// ICMPv6 neighbor advertisement type.
pub const ICMPV6_NEIGHBOR_ADVERTISEMENT: u8 = 136;

/// A parsed IPv6 packet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ipv6Packet<'a> {
    /// Traffic class byte.
    pub traffic_class: u8,
    /// Flow label (20 bits).
    pub flow_label: u32,
    /// Next header value.
    pub next_header: u8,
    /// Hop limit.
    pub hop_limit: u8,
    /// Source address.
    pub source: Ipv6Addr,
    /// Destination address.
    pub destination: Ipv6Addr,
    /// Payload after the fixed 40-byte header.
    pub payload: &'a [u8],
}

impl<'a> Ipv6Packet<'a> {
    /// Parses one unfragmented IPv6 packet with no extension headers.
    ///
    /// Fragment headers and extension headers are rejected with
    /// [`NetError::Unsupported`] so upper layers never misread extension data
    /// as a transport header.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, NetError> {
        if bytes.len() < IPV6_HEADER_LEN {
            return Err(NetError::Truncated);
        }
        if bytes[0] >> 4 != 6 {
            return Err(NetError::Invalid);
        }
        let traffic_class = ((bytes[0] & 0x0f) << 4) | (bytes[1] >> 4);
        let flow_label =
            (u32::from(bytes[1] & 0x0f) << 16) | (u32::from(bytes[2]) << 8) | u32::from(bytes[3]);
        let payload_len = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
        let total = IPV6_HEADER_LEN
            .checked_add(payload_len)
            .ok_or(NetError::TooLarge)?;
        if bytes.len() < total {
            return Err(NetError::Truncated);
        }
        let next_header = bytes[6];
        if next_header == IPV6_NEXT_HOP_BY_HOP || next_header == IPV6_NEXT_FRAGMENT {
            return Err(NetError::Unsupported);
        }
        let mut source = [0u8; 16];
        let mut destination = [0u8; 16];
        source.copy_from_slice(&bytes[8..24]);
        destination.copy_from_slice(&bytes[24..40]);
        Ok(Self {
            traffic_class,
            flow_label,
            next_header,
            hop_limit: bytes[7],
            source: Ipv6Addr::from_octets(source),
            destination: Ipv6Addr::from_octets(destination),
            payload: &bytes[IPV6_HEADER_LEN..total],
        })
    }

    /// Builds an IPv6 packet with no extension headers into `out`.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        traffic_class: u8,
        flow_label: u32,
        next_header: u8,
        hop_limit: u8,
        source: Ipv6Addr,
        destination: Ipv6Addr,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        if payload.len() > u16::MAX as usize {
            return Err(NetError::TooLarge);
        }
        let total = IPV6_HEADER_LEN
            .checked_add(payload.len())
            .ok_or(NetError::TooLarge)?;
        if out.len() < total {
            return Err(NetError::BufferTooSmall);
        }
        let flow = flow_label & 0x000f_ffff;
        out[0] = 0x60 | (traffic_class >> 4);
        out[1] = ((traffic_class & 0x0f) << 4) | ((flow >> 16) as u8 & 0x0f);
        out[2] = (flow >> 8) as u8;
        out[3] = flow as u8;
        out[4..6].copy_from_slice(&(payload.len() as u16).to_be_bytes());
        out[6] = next_header;
        out[7] = hop_limit;
        out[8..24].copy_from_slice(&source.octets());
        out[24..40].copy_from_slice(&destination.octets());
        out[IPV6_HEADER_LEN..total].copy_from_slice(payload);
        Ok(total)
    }
}

/// An ICMPv6 echo request or reply.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Icmpv6Echo<'a> {
    /// True for a reply, false for a request.
    pub is_reply: bool,
    /// Identifier.
    pub identifier: u16,
    /// Sequence number.
    pub sequence: u16,
    /// Echo payload.
    pub payload: &'a [u8],
}

impl<'a> Icmpv6Echo<'a> {
    /// Parses and verifies an ICMPv6 echo message.
    pub fn parse(
        bytes: &'a [u8],
        source: Ipv6Addr,
        destination: Ipv6Addr,
    ) -> Result<Self, NetError> {
        if bytes.len() < 8 {
            return Err(NetError::Truncated);
        }
        if bytes[1] != 0 {
            return Err(NetError::Invalid);
        }
        let is_reply = match bytes[0] {
            ICMPV6_ECHO_REQUEST => false,
            ICMPV6_ECHO_REPLY => true,
            _ => return Err(NetError::Unsupported),
        };
        if !verify_icmpv6_checksum(source, destination, bytes) {
            return Err(NetError::Checksum);
        }
        Ok(Self {
            is_reply,
            identifier: u16::from_be_bytes([bytes[4], bytes[5]]),
            sequence: u16::from_be_bytes([bytes[6], bytes[7]]),
            payload: &bytes[8..],
        })
    }

    /// Builds and checksums an ICMPv6 echo message.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        is_reply: bool,
        identifier: u16,
        sequence: u16,
        payload: &[u8],
        source: Ipv6Addr,
        destination: Ipv6Addr,
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        let total = 8usize
            .checked_add(payload.len())
            .ok_or(NetError::TooLarge)?;
        if out.len() < total {
            return Err(NetError::BufferTooSmall);
        }
        out[0] = if is_reply {
            ICMPV6_ECHO_REPLY
        } else {
            ICMPV6_ECHO_REQUEST
        };
        out[1] = 0;
        out[2] = 0;
        out[3] = 0;
        out[4..6].copy_from_slice(&identifier.to_be_bytes());
        out[6..8].copy_from_slice(&sequence.to_be_bytes());
        out[8..total].copy_from_slice(payload);
        let checksum =
            ipv6_transport_checksum(source, destination, IPV6_NEXT_ICMPV6, &out[..total]);
        out[2..4].copy_from_slice(&checksum.to_be_bytes());
        Ok(total)
    }
}

fn verify_icmpv6_checksum(source: Ipv6Addr, destination: Ipv6Addr, bytes: &[u8]) -> bool {
    if bytes.len() < 2 {
        return false;
    }
    let computed = accumulated_transport_checksum_v6(
        source,
        destination,
        IPV6_NEXT_ICMPV6,
        &bytes[..2],
        &bytes[4..],
        &[],
    );
    let carried = u16::from_be_bytes([bytes[2], bytes[3]]);
    computed == carried
}

/// Parses TLV options from a Neighbor Discovery or Router Advertisement body.
struct OptionIter<'a> {
    remaining: &'a [u8],
}

impl<'a> OptionIter<'a> {
    const fn new(remaining: &'a [u8]) -> Self {
        Self { remaining }
    }

    fn next(&mut self) -> Result<Option<(u8, &'a [u8])>, NetError> {
        if self.remaining.is_empty() {
            return Ok(None);
        }
        if self.remaining.len() < 2 {
            return Err(NetError::Truncated);
        }
        let option_type = self.remaining[0];
        let length_units = usize::from(self.remaining[1]);
        if length_units == 0 {
            return Err(NetError::Invalid);
        }
        let length = length_units.checked_mul(8).ok_or(NetError::Invalid)?;
        if length > self.remaining.len() {
            return Err(NetError::Truncated);
        }
        let body = &self.remaining[2..length];
        self.remaining = &self.remaining[length..];
        Ok(Some((option_type, body)))
    }
}

fn write_option_link_layer(out: &mut [u8], option_type: u8, mac: MacAddr) {
    out[0] = option_type;
    out[1] = 1;
    out[2..8].copy_from_slice(&mac.octets());
}

/// A parsed ICMPv6 Neighbor Solicitation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeighborSolicitation {
    /// Target address.
    pub target: Ipv6Addr,
    /// Optional source link-layer address.
    pub source_link_layer: Option<MacAddr>,
}

impl NeighborSolicitation {
    /// Parses a Neighbor Solicitation message.
    pub fn parse(bytes: &[u8], source: Ipv6Addr, destination: Ipv6Addr) -> Result<Self, NetError> {
        if bytes.len() < 24 {
            return Err(NetError::Truncated);
        }
        if bytes[0] != ICMPV6_NEIGHBOR_SOLICITATION || bytes[1] != 0 {
            return Err(NetError::Invalid);
        }
        if !verify_icmpv6_checksum(source, destination, bytes) {
            return Err(NetError::Checksum);
        }
        let mut target_octets = [0u8; 16];
        target_octets.copy_from_slice(&bytes[8..24]);
        let target = Ipv6Addr::from_octets(target_octets);
        if target.is_multicast() || target.is_unspecified() {
            return Err(NetError::Invalid);
        }
        let mut source_link_layer = None;
        let mut options = OptionIter::new(&bytes[24..]);
        while let Some((option_type, body)) = options.next()? {
            if option_type == 1 {
                if body.len() != 6 {
                    return Err(NetError::Invalid);
                }
                let mut mac = [0u8; 6];
                mac.copy_from_slice(body);
                source_link_layer = Some(MacAddr::new(mac));
            }
        }
        Ok(Self {
            target,
            source_link_layer,
        })
    }

    /// Builds a Neighbor Solicitation message.
    pub fn build(
        &self,
        source: Ipv6Addr,
        destination: Ipv6Addr,
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        if self.target.is_multicast() || self.target.is_unspecified() {
            return Err(NetError::Invalid);
        }
        let total = if self.source_link_layer.is_some() {
            32
        } else {
            24
        };
        if out.len() < total {
            return Err(NetError::BufferTooSmall);
        }
        out[..total].fill(0);
        out[0] = ICMPV6_NEIGHBOR_SOLICITATION;
        out[1] = 0;
        out[8..24].copy_from_slice(&self.target.octets());
        if let Some(mac) = self.source_link_layer {
            write_option_link_layer(&mut out[24..32], 1, mac);
        }
        write_icmpv6_checksum(source, destination, out, total);
        Ok(total)
    }
}

/// A parsed ICMPv6 Neighbor Advertisement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NeighborAdvertisement {
    /// Router flag.
    pub router: bool,
    /// Solicited flag.
    pub solicited: bool,
    /// Override flag.
    pub override_flag: bool,
    /// Target address.
    pub target: Ipv6Addr,
    /// Optional target link-layer address.
    pub target_link_layer: Option<MacAddr>,
}

impl NeighborAdvertisement {
    /// Parses a Neighbor Advertisement message.
    pub fn parse(bytes: &[u8], source: Ipv6Addr, destination: Ipv6Addr) -> Result<Self, NetError> {
        if bytes.len() < 24 {
            return Err(NetError::Truncated);
        }
        if bytes[0] != ICMPV6_NEIGHBOR_ADVERTISEMENT || bytes[1] != 0 {
            return Err(NetError::Invalid);
        }
        if !verify_icmpv6_checksum(source, destination, bytes) {
            return Err(NetError::Checksum);
        }
        let flags = bytes[4];
        if flags & 0x1f != 0 {
            return Err(NetError::Invalid);
        }
        let mut target_octets = [0u8; 16];
        target_octets.copy_from_slice(&bytes[8..24]);
        let target = Ipv6Addr::from_octets(target_octets);
        if target.is_multicast() {
            return Err(NetError::Invalid);
        }
        let mut target_link_layer = None;
        let mut options = OptionIter::new(&bytes[24..]);
        while let Some((option_type, body)) = options.next()? {
            if option_type == 2 {
                if body.len() != 6 {
                    return Err(NetError::Invalid);
                }
                let mut mac = [0u8; 6];
                mac.copy_from_slice(body);
                target_link_layer = Some(MacAddr::new(mac));
            }
        }
        Ok(Self {
            router: flags & 0x80 != 0,
            solicited: flags & 0x40 != 0,
            override_flag: flags & 0x20 != 0,
            target,
            target_link_layer,
        })
    }

    /// Builds a Neighbor Advertisement message.
    pub fn build(
        &self,
        source: Ipv6Addr,
        destination: Ipv6Addr,
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        if self.target.is_multicast() {
            return Err(NetError::Invalid);
        }
        let total = if self.target_link_layer.is_some() {
            32
        } else {
            24
        };
        if out.len() < total {
            return Err(NetError::BufferTooSmall);
        }
        out[..total].fill(0);
        out[0] = ICMPV6_NEIGHBOR_ADVERTISEMENT;
        out[1] = 0;
        let mut flags = 0u8;
        if self.router {
            flags |= 0x80;
        }
        if self.solicited {
            flags |= 0x40;
        }
        if self.override_flag {
            flags |= 0x20;
        }
        out[4] = flags;
        out[8..24].copy_from_slice(&self.target.octets());
        if let Some(mac) = self.target_link_layer {
            write_option_link_layer(&mut out[24..32], 2, mac);
        }
        write_icmpv6_checksum(source, destination, out, total);
        Ok(total)
    }
}

/// A parsed ICMPv6 Router Solicitation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RouterSolicitation {
    /// Optional source link-layer address.
    pub source_link_layer: Option<MacAddr>,
}

impl RouterSolicitation {
    /// Parses a Router Solicitation message.
    pub fn parse(bytes: &[u8], source: Ipv6Addr, destination: Ipv6Addr) -> Result<Self, NetError> {
        if bytes.len() < 8 {
            return Err(NetError::Truncated);
        }
        if bytes[0] != ICMPV6_ROUTER_SOLICITATION || bytes[1] != 0 {
            return Err(NetError::Invalid);
        }
        if !verify_icmpv6_checksum(source, destination, bytes) {
            return Err(NetError::Checksum);
        }
        let mut source_link_layer = None;
        let mut options = OptionIter::new(&bytes[8..]);
        while let Some((option_type, body)) = options.next()? {
            if option_type == 1 {
                if body.len() != 6 {
                    return Err(NetError::Invalid);
                }
                let mut mac = [0u8; 6];
                mac.copy_from_slice(body);
                source_link_layer = Some(MacAddr::new(mac));
            }
        }
        Ok(Self { source_link_layer })
    }

    /// Builds a Router Solicitation message.
    pub fn build(
        &self,
        source: Ipv6Addr,
        destination: Ipv6Addr,
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        let total = if self.source_link_layer.is_some() {
            16
        } else {
            8
        };
        if out.len() < total {
            return Err(NetError::BufferTooSmall);
        }
        out[..total].fill(0);
        out[0] = ICMPV6_ROUTER_SOLICITATION;
        if let Some(mac) = self.source_link_layer {
            write_option_link_layer(&mut out[8..16], 1, mac);
        }
        write_icmpv6_checksum(source, destination, out, total);
        Ok(total)
    }
}

/// One prefix information option from a Router Advertisement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RaPrefixInfo {
    /// Prefix address and length.
    pub prefix: Ipv6Prefix,
    /// On-link flag.
    pub on_link: bool,
    /// Autonomous address configuration flag.
    pub autonomous: bool,
    /// Valid lifetime in seconds.
    pub valid_lifetime: u32,
    /// Preferred lifetime in seconds.
    pub preferred_lifetime: u32,
}

/// Maximum prefix information options retained from one advertisement.
pub const MAX_RA_PREFIXES: usize = 4;

/// A parsed ICMPv6 Router Advertisement.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RouterAdvertisement {
    /// Current hop limit advertised for the link (zero means unspecified).
    pub current_hop_limit: u8,
    /// Managed address configuration flag.
    pub managed: bool,
    /// Other configuration flag.
    pub other: bool,
    /// Router lifetime in seconds.
    pub router_lifetime: u16,
    /// Reachable time in milliseconds.
    pub reachable_time: u32,
    /// Retransmission timer in milliseconds.
    pub retrans_timer: u32,
    /// Optional source link-layer address.
    pub source_link_layer: Option<MacAddr>,
    /// Optional MTU option value.
    pub mtu: Option<u32>,
    /// Prefix information options.
    pub prefixes: [Option<RaPrefixInfo>; MAX_RA_PREFIXES],
    /// Number of valid prefix entries in `prefixes`.
    pub prefix_count: u8,
}

impl RouterAdvertisement {
    /// Parses a Router Advertisement and its bounded options.
    pub fn parse(bytes: &[u8], source: Ipv6Addr, destination: Ipv6Addr) -> Result<Self, NetError> {
        if bytes.len() < 16 {
            return Err(NetError::Truncated);
        }
        if bytes[0] != ICMPV6_ROUTER_ADVERTISEMENT || bytes[1] != 0 {
            return Err(NetError::Invalid);
        }
        if !verify_icmpv6_checksum(source, destination, bytes) {
            return Err(NetError::Checksum);
        }
        let mut advertisement = Self {
            current_hop_limit: bytes[4],
            managed: bytes[5] & 0x80 != 0,
            other: bytes[5] & 0x40 != 0,
            router_lifetime: u16::from_be_bytes([bytes[6], bytes[7]]),
            reachable_time: u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
            retrans_timer: u32::from_be_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            source_link_layer: None,
            mtu: None,
            prefixes: [None; MAX_RA_PREFIXES],
            prefix_count: 0,
        };
        let mut options = OptionIter::new(&bytes[16..]);
        while let Some((option_type, body)) = options.next()? {
            match option_type {
                1 => {
                    if body.len() != 6 {
                        return Err(NetError::Invalid);
                    }
                    let mut mac = [0u8; 6];
                    mac.copy_from_slice(body);
                    advertisement.source_link_layer = Some(MacAddr::new(mac));
                }
                3 => {
                    if body.len() != 30 {
                        return Err(NetError::Invalid);
                    }
                    let prefix_len = body[0];
                    let prefixes = advertisement
                        .prefixes
                        .iter()
                        .filter(|entry| entry.is_some())
                        .count();
                    if prefixes >= MAX_RA_PREFIXES {
                        continue;
                    }
                    let mut octets = [0u8; 16];
                    octets.copy_from_slice(&body[14..30]);
                    let prefix = Ipv6Prefix::new(Ipv6Addr::from_octets(octets), prefix_len)
                        .map_err(|_| NetError::Invalid)?;
                    let valid_lifetime = u32::from_be_bytes([body[2], body[3], body[4], body[5]]);
                    let preferred_lifetime =
                        u32::from_be_bytes([body[6], body[7], body[8], body[9]]);
                    if preferred_lifetime > valid_lifetime && valid_lifetime != u32::MAX {
                        return Err(NetError::Invalid);
                    }
                    if prefix.address().is_multicast() {
                        return Err(NetError::Invalid);
                    }
                    let entry = RaPrefixInfo {
                        prefix,
                        on_link: body[1] & 0x80 != 0,
                        autonomous: body[1] & 0x40 != 0,
                        valid_lifetime,
                        preferred_lifetime,
                    };
                    let slot = advertisement
                        .prefixes
                        .iter()
                        .position(Option::is_none)
                        .ok_or(NetError::TooLarge)?;
                    advertisement.prefixes[slot] = Some(entry);
                    advertisement.prefix_count += 1;
                }
                5 => {
                    if body.len() != 6 {
                        return Err(NetError::Invalid);
                    }
                    let mtu = u32::from_be_bytes([body[2], body[3], body[4], body[5]]);
                    if mtu >= 1280 {
                        advertisement.mtu = Some(mtu);
                    }
                }
                _ => {}
            }
        }
        Ok(advertisement)
    }

    /// Builds a Router Advertisement message with optional source link-layer,
    /// MTU and prefix options.
    pub fn build(
        &self,
        source: Ipv6Addr,
        destination: Ipv6Addr,
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        let prefix_count = usize::from(self.prefix_count);
        if prefix_count > MAX_RA_PREFIXES {
            return Err(NetError::Invalid);
        }
        let mut total = 16usize;
        if self.source_link_layer.is_some() {
            total += 8;
        }
        if self.mtu.is_some() {
            total += 8;
        }
        total = total
            .checked_add(prefix_count.checked_mul(32).ok_or(NetError::TooLarge)?)
            .ok_or(NetError::TooLarge)?;
        if out.len() < total {
            return Err(NetError::BufferTooSmall);
        }
        out[..total].fill(0);
        out[0] = ICMPV6_ROUTER_ADVERTISEMENT;
        out[4] = self.current_hop_limit;
        out[5] = (if self.managed { 0x80 } else { 0 }) | (if self.other { 0x40 } else { 0 });
        out[6..8].copy_from_slice(&self.router_lifetime.to_be_bytes());
        out[8..12].copy_from_slice(&self.reachable_time.to_be_bytes());
        out[12..16].copy_from_slice(&self.retrans_timer.to_be_bytes());
        let mut offset = 16usize;
        if let Some(mac) = self.source_link_layer {
            write_option_link_layer(&mut out[offset..offset + 8], 1, mac);
            offset += 8;
        }
        if let Some(mtu) = self.mtu {
            out[offset] = 5;
            out[offset + 1] = 1;
            out[offset + 4..offset + 8].copy_from_slice(&mtu.to_be_bytes());
            offset += 8;
        }
        for entry in self.prefixes.iter().take(prefix_count) {
            let Some(prefix) = *entry else {
                return Err(NetError::Invalid);
            };
            if prefix.preferred_lifetime > prefix.valid_lifetime
                && prefix.valid_lifetime != u32::MAX
            {
                return Err(NetError::Invalid);
            }
            out[offset] = 3;
            out[offset + 1] = 4;
            out[offset + 2] = prefix.prefix.prefix_len();
            out[offset + 3] = (if prefix.on_link { 0x80 } else { 0 })
                | (if prefix.autonomous { 0x40 } else { 0 });
            out[offset + 4..offset + 8].copy_from_slice(&prefix.valid_lifetime.to_be_bytes());
            out[offset + 8..offset + 12].copy_from_slice(&prefix.preferred_lifetime.to_be_bytes());
            out[offset + 16..offset + 32].copy_from_slice(&prefix.prefix.address().octets());
            offset += 32;
        }
        write_icmpv6_checksum(source, destination, out, total);
        Ok(total)
    }
}

/// An address formed by stateless address autoconfiguration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlaacAddress {
    /// Configured address.
    pub address: Ipv6Addr,
    /// Absolute tick (seconds) when the address becomes invalid.
    pub valid_until: u64,
    /// Absolute tick (seconds) when the address becomes deprecated.
    pub preferred_until: u64,
    /// The source prefix length.
    pub prefix_len: u8,
}

impl SlaacAddress {
    /// Returns true when the valid lifetime has elapsed.
    pub const fn is_expired(&self, now_seconds: u64) -> bool {
        now_seconds >= self.valid_until
    }

    /// Returns true when the preferred lifetime has elapsed but valid remains.
    pub const fn is_deprecated(&self, now_seconds: u64) -> bool {
        now_seconds >= self.preferred_until && now_seconds < self.valid_until
    }
}

/// Derives a SLAAC address from a /64 autonomous prefix and interface ID.
///
/// Prefixes with a length other than 64 and prefixes without the autonomous
/// flag are rejected. A zero valid lifetime means no address is configured.
pub fn derive_slaac_address(
    prefix: RaPrefixInfo,
    interface_id: [u8; 8],
    now_seconds: u64,
) -> Result<SlaacAddress, NetError> {
    if !prefix.autonomous || prefix.prefix.prefix_len() != 64 {
        return Err(NetError::Unsupported);
    }
    if prefix.valid_lifetime == 0 {
        return Err(NetError::Invalid);
    }
    if prefix.preferred_lifetime > prefix.valid_lifetime && prefix.valid_lifetime != u32::MAX {
        return Err(NetError::Invalid);
    }
    let mut octets = prefix.prefix.network().octets();
    octets[8..16].copy_from_slice(&interface_id);
    let address = Ipv6Addr::from_octets(octets);
    if address.is_unspecified() || address.is_loopback() || address.is_multicast() {
        return Err(NetError::Invalid);
    }
    let valid_until = if prefix.valid_lifetime == u32::MAX {
        u64::MAX
    } else {
        now_seconds.saturating_add(u64::from(prefix.valid_lifetime))
    };
    let preferred_until = if prefix.preferred_lifetime == u32::MAX {
        u64::MAX
    } else {
        now_seconds.saturating_add(u64::from(prefix.preferred_lifetime))
    };
    Ok(SlaacAddress {
        address,
        valid_until,
        preferred_until,
        prefix_len: prefix.prefix.prefix_len(),
    })
}

fn write_icmpv6_checksum(
    source: Ipv6Addr,
    destination: Ipv6Addr,
    message: &mut [u8],
    total: usize,
) {
    message[2] = 0;
    message[3] = 0;
    let checksum =
        ipv6_transport_checksum(source, destination, IPV6_NEXT_ICMPV6, &message[..total]);
    message[2..4].copy_from_slice(&checksum.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addr::Ipv6Addr;

    fn ipv6(source: &str, destination: &str) -> (Ipv6Addr, Ipv6Addr) {
        (
            Ipv6Addr::parse(source).unwrap(),
            Ipv6Addr::parse(destination).unwrap(),
        )
    }

    #[test]
    fn ipv6_round_trip() {
        let (source, destination) = ipv6("fe80::1", "fe80::2");
        let mut bytes = [0u8; 64];
        let len = Ipv6Packet::build(
            0xab,
            0x12345,
            17,
            64,
            source,
            destination,
            b"payload",
            &mut bytes,
        )
        .unwrap();
        let packet = Ipv6Packet::parse(&bytes[..len]).unwrap();
        assert_eq!(packet.traffic_class, 0xab);
        assert_eq!(packet.flow_label, 0x12345);
        assert_eq!(packet.next_header, 17);
        assert_eq!(packet.hop_limit, 64);
        assert_eq!(packet.source, source);
        assert_eq!(packet.destination, destination);
        assert_eq!(packet.payload, b"payload");
    }

    #[test]
    fn ipv6_rejects_bad_packets_and_extensions() {
        assert_eq!(Ipv6Packet::parse(&[0u8; 39]), Err(NetError::Truncated));
        let (source, destination) = ipv6("::1", "::1");
        let mut bytes = [0u8; 48];
        ipv6_helpers_build(source, destination, &mut bytes);
        assert_eq!(Ipv6Packet::parse(&bytes[..39]), Err(NetError::Truncated));
        let mut bad_version = bytes;
        bad_version[0] = 0x40;
        assert_eq!(Ipv6Packet::parse(&bad_version), Err(NetError::Invalid));
        let mut fragment = bytes;
        fragment[6] = IPV6_NEXT_FRAGMENT;
        assert_eq!(Ipv6Packet::parse(&fragment), Err(NetError::Unsupported));
        let mut hop_by_hop = bytes;
        hop_by_hop[6] = IPV6_NEXT_HOP_BY_HOP;
        assert_eq!(Ipv6Packet::parse(&hop_by_hop), Err(NetError::Unsupported));
        let mut short_buffer = [0u8; 40];
        assert_eq!(
            Ipv6Packet::build(
                0,
                0,
                17,
                64,
                source,
                destination,
                &[0; 4],
                &mut short_buffer
            ),
            Err(NetError::BufferTooSmall)
        );
    }

    fn ipv6_helpers_build(source: Ipv6Addr, destination: Ipv6Addr, out: &mut [u8]) -> usize {
        Ipv6Packet::build(0, 0, 17, 64, source, destination, &[0; 4], out).unwrap()
    }

    #[test]
    fn icmpv6_echo_round_trip_and_checksum() {
        let (source, destination) = ipv6("fe80::1", "fe80::2");
        let mut request = [0u8; 32];
        let len = Icmpv6Echo::build(false, 0x2222, 3, b"ping", source, destination, &mut request)
            .unwrap();
        let parsed = Icmpv6Echo::parse(&request[..len], source, destination).unwrap();
        assert!(!parsed.is_reply);
        assert_eq!(parsed.identifier, 0x2222);
        assert_eq!(parsed.sequence, 3);
        assert_eq!(parsed.payload, b"ping");
        let mut corrupted = request;
        corrupted[7] ^= 1;
        assert_eq!(
            Icmpv6Echo::parse(&corrupted[..len], source, destination),
            Err(NetError::Checksum)
        );
        let mut reply = [0u8; 32];
        let len = Icmpv6Echo::build(
            true,
            parsed.identifier,
            parsed.sequence,
            parsed.payload,
            destination,
            source,
            &mut reply,
        )
        .unwrap();
        let parsed = Icmpv6Echo::parse(&reply[..len], destination, source).unwrap();
        assert!(parsed.is_reply);
    }

    #[test]
    fn neighbor_solicitation_round_trip_and_validation() {
        let (source, destination) = ipv6("fe80::1", "ff02::1:ff00:2");
        let mac = MacAddr::new([2, 0, 0, 0, 0, 1]);
        let message = NeighborSolicitation {
            target: Ipv6Addr::parse("fe80::2").unwrap(),
            source_link_layer: Some(mac),
        };
        let mut bytes = [0u8; 40];
        let len = message.build(source, destination, &mut bytes).unwrap();
        assert_eq!(len, 32);
        let parsed = NeighborSolicitation::parse(&bytes[..len], source, destination).unwrap();
        assert_eq!(parsed, message);
        let mut bad_target = message;
        bad_target.target = Ipv6Addr::parse("ff02::1").unwrap();
        assert_eq!(
            bad_target.build(source, destination, &mut bytes),
            Err(NetError::Invalid)
        );
        let mut corrupt = bytes;
        corrupt[10] ^= 1;
        assert_eq!(
            NeighborSolicitation::parse(&corrupt[..len], source, destination),
            Err(NetError::Checksum)
        );
    }

    #[test]
    fn neighbor_advertisement_round_trip_and_flags() {
        let (source, destination) = ipv6("fe80::2", "fe80::1");
        let message = NeighborAdvertisement {
            router: true,
            solicited: true,
            override_flag: true,
            target: Ipv6Addr::parse("fe80::2").unwrap(),
            target_link_layer: Some(MacAddr::new([2, 0, 0, 0, 0, 2])),
        };
        let mut bytes = [0u8; 40];
        let len = message.build(source, destination, &mut bytes).unwrap();
        let parsed = NeighborAdvertisement::parse(&bytes[..len], source, destination).unwrap();
        assert_eq!(parsed, message);
        assert_eq!(bytes[4] & 0xe0, 0xe0);
    }

    #[test]
    fn router_solicitation_round_trip() {
        let (source, destination) = ipv6("fe80::1", "ff02::2");
        let message = RouterSolicitation {
            source_link_layer: Some(MacAddr::new([2, 0, 0, 0, 0, 1])),
        };
        let mut bytes = [0u8; 32];
        let len = message.build(source, destination, &mut bytes).unwrap();
        assert_eq!(len, 16);
        assert_eq!(
            RouterSolicitation::parse(&bytes[..len], source, destination).unwrap(),
            message
        );
    }

    #[test]
    fn router_advertisement_round_trip_with_prefixes_and_options() {
        let (source, destination) = ipv6("fe80::1", "ff02::1");
        let prefix = Ipv6Prefix::parse("2001:db8:1:2::/64").unwrap();
        let mut advertisement = RouterAdvertisement {
            current_hop_limit: 64,
            managed: false,
            other: true,
            router_lifetime: 1800,
            reachable_time: 30_000,
            retrans_timer: 1_000,
            source_link_layer: Some(MacAddr::new([2, 0, 0, 0, 0, 1])),
            mtu: Some(1500),
            prefixes: [None; MAX_RA_PREFIXES],
            prefix_count: 1,
        };
        advertisement.prefixes[0] = Some(RaPrefixInfo {
            prefix,
            on_link: true,
            autonomous: true,
            valid_lifetime: 3600,
            preferred_lifetime: 1800,
        });
        let mut bytes = [0u8; 128];
        let len = advertisement
            .build(source, destination, &mut bytes)
            .unwrap();
        let parsed = RouterAdvertisement::parse(&bytes[..len], source, destination).unwrap();
        assert_eq!(parsed, advertisement);
        assert_eq!(parsed.prefixes[0].unwrap().prefix, prefix);
    }

    #[test]
    fn router_advertisement_rejects_bad_prefix_lifetimes_and_checksum() {
        let (source, destination) = ipv6("fe80::1", "ff02::1");
        let mut advertisement = RouterAdvertisement {
            current_hop_limit: 64,
            managed: false,
            other: false,
            router_lifetime: 0,
            reachable_time: 0,
            retrans_timer: 0,
            source_link_layer: None,
            mtu: None,
            prefixes: [None; MAX_RA_PREFIXES],
            prefix_count: 1,
        };
        advertisement.prefixes[0] = Some(RaPrefixInfo {
            prefix: Ipv6Prefix::parse("2001:db8::/64").unwrap(),
            on_link: true,
            autonomous: true,
            valid_lifetime: 100,
            preferred_lifetime: 200,
        });
        let mut bytes = [0u8; 64];
        assert_eq!(
            advertisement.build(source, destination, &mut bytes),
            Err(NetError::Invalid)
        );
        advertisement.prefixes[0]
            .as_mut()
            .unwrap()
            .preferred_lifetime = 50;
        let len = advertisement
            .build(source, destination, &mut bytes)
            .unwrap();
        let mut corrupt = bytes;
        corrupt[20] ^= 0x80;
        assert_eq!(
            RouterAdvertisement::parse(&corrupt[..len], source, destination),
            Err(NetError::Checksum)
        );
    }

    #[test]
    fn slaac_derivation_and_lifetimes() {
        let prefix = RaPrefixInfo {
            prefix: Ipv6Prefix::parse("2001:db8:abcd:1::/64").unwrap(),
            on_link: true,
            autonomous: true,
            valid_lifetime: 3600,
            preferred_lifetime: 1800,
        };
        let iid = MacAddr::new([2, 0, 0, 0, 0, 1]).eui64_iid();
        let address = derive_slaac_address(prefix, iid, 100).unwrap();
        assert!(
            address
                .address
                .in_prefix(Ipv6Prefix::parse("2001:db8:abcd:1::/64").unwrap())
        );
        assert_eq!(address.valid_until, 3700);
        assert_eq!(address.preferred_until, 1900);
        assert!(!address.is_deprecated(1899));
        assert!(address.is_deprecated(1900));
        assert!(!address.is_expired(3699));
        assert!(address.is_expired(3700));

        let infinite = RaPrefixInfo {
            valid_lifetime: u32::MAX,
            preferred_lifetime: u32::MAX,
            ..prefix
        };
        let infinite_address = derive_slaac_address(infinite, iid, 100).unwrap();
        assert_eq!(infinite_address.valid_until, u64::MAX);
        assert_eq!(infinite_address.preferred_until, u64::MAX);

        let no_auto = RaPrefixInfo {
            autonomous: false,
            ..prefix
        };
        assert_eq!(
            derive_slaac_address(no_auto, iid, 0),
            Err(NetError::Unsupported)
        );
        let wrong_length = RaPrefixInfo {
            prefix: Ipv6Prefix::parse("2001:db8::/48").unwrap(),
            ..prefix
        };
        assert_eq!(
            derive_slaac_address(wrong_length, iid, 0),
            Err(NetError::Unsupported)
        );
        let zero_valid = RaPrefixInfo {
            valid_lifetime: 0,
            preferred_lifetime: 0,
            ..prefix
        };
        assert_eq!(
            derive_slaac_address(zero_valid, iid, 0),
            Err(NetError::Invalid)
        );
    }
}
