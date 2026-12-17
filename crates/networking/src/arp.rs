//! Address Resolution Protocol packet handling and bounded cache.

use crate::NetError;
use crate::addr::{Ipv4Addr, MacAddr};

/// Fixed ARP packet length for Ethernet/IPv4.
pub const ARP_PACKET_LEN: usize = 28;
/// Hardware type Ethernet.
pub const HARDWARE_ETHERNET: u16 = 1;
/// Protocol type IPv4.
pub const PROTOCOL_IPV4: u16 = 0x0800;
/// ARP opcode request.
pub const OPCODE_REQUEST: u16 = 1;
/// ARP opcode reply.
pub const OPCODE_REPLY: u16 = 2;
/// Maximum entries in one [`ArpCache`].
pub const ARP_CACHE_CAPACITY: usize = 16;
/// Default cache lifetime in caller-supplied ticks.
pub const ARP_DEFAULT_LIFETIME: u64 = 60_000;

/// A parsed ARP packet for Ethernet and IPv4.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArpPacket {
    /// Operation (`OPCODE_REQUEST` or `OPCODE_REPLY`).
    pub opcode: u16,
    /// Sender hardware address.
    pub sender_mac: MacAddr,
    /// Sender protocol address.
    pub sender_ip: Ipv4Addr,
    /// Target hardware address (zero for a request).
    pub target_mac: MacAddr,
    /// Target protocol address.
    pub target_ip: Ipv4Addr,
}

impl ArpPacket {
    /// Parses an ARP packet. Only Ethernet/IPv4 (6/4 byte addresses) is
    /// accepted; other hardware or protocol types return `Unsupported`.
    pub fn parse(bytes: &[u8]) -> Result<Self, NetError> {
        if bytes.len() < ARP_PACKET_LEN {
            return Err(NetError::Truncated);
        }
        let hardware_type = u16::from_be_bytes([bytes[0], bytes[1]]);
        let protocol_type = u16::from_be_bytes([bytes[2], bytes[3]]);
        if hardware_type != HARDWARE_ETHERNET
            || protocol_type != PROTOCOL_IPV4
            || bytes[4] != 6
            || bytes[5] != 4
        {
            return Err(NetError::Unsupported);
        }
        let opcode = u16::from_be_bytes([bytes[6], bytes[7]]);
        if opcode != OPCODE_REQUEST && opcode != OPCODE_REPLY {
            return Err(NetError::Unsupported);
        }
        let mut sender_mac = [0u8; 6];
        let mut target_mac = [0u8; 6];
        sender_mac.copy_from_slice(&bytes[8..14]);
        target_mac.copy_from_slice(&bytes[18..24]);
        Ok(Self {
            opcode,
            sender_mac: MacAddr::new(sender_mac),
            sender_ip: Ipv4Addr::new([bytes[14], bytes[15], bytes[16], bytes[17]]),
            target_mac: MacAddr::new(target_mac),
            target_ip: Ipv4Addr::new([bytes[24], bytes[25], bytes[26], bytes[27]]),
        })
    }

    /// Builds an ARP packet into `out`, returning 28 bytes written.
    pub fn build(&self, out: &mut [u8]) -> Result<usize, NetError> {
        if out.len() < ARP_PACKET_LEN {
            return Err(NetError::BufferTooSmall);
        }
        out[..2].copy_from_slice(&HARDWARE_ETHERNET.to_be_bytes());
        out[2..4].copy_from_slice(&PROTOCOL_IPV4.to_be_bytes());
        out[4] = 6;
        out[5] = 4;
        out[6..8].copy_from_slice(&self.opcode.to_be_bytes());
        out[8..14].copy_from_slice(&self.sender_mac.octets());
        out[14..18].copy_from_slice(&self.sender_ip.octets());
        out[18..24].copy_from_slice(&self.target_mac.octets());
        out[24..28].copy_from_slice(&self.target_ip.octets());
        Ok(ARP_PACKET_LEN)
    }

    /// Builds an ARP request with a zero target MAC.
    pub const fn request(sender_mac: MacAddr, sender_ip: Ipv4Addr, target_ip: Ipv4Addr) -> Self {
        Self {
            opcode: OPCODE_REQUEST,
            sender_mac,
            sender_ip,
            target_mac: MacAddr::UNSPECIFIED,
            target_ip,
        }
    }

    /// Builds an ARP reply.
    pub const fn reply(
        sender_mac: MacAddr,
        sender_ip: Ipv4Addr,
        target_mac: MacAddr,
        target_ip: Ipv4Addr,
    ) -> Self {
        Self {
            opcode: OPCODE_REPLY,
            sender_mac,
            sender_ip,
            target_mac,
            target_ip,
        }
    }

    /// Returns true for a request packet.
    pub const fn is_request(&self) -> bool {
        self.opcode == OPCODE_REQUEST
    }

    /// Returns true for a reply packet.
    pub const fn is_reply(&self) -> bool {
        self.opcode == OPCODE_REPLY
    }
}

/// One resolved neighbor entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArpEntry {
    /// Resolved IPv4 address.
    pub ip: Ipv4Addr,
    /// Resolved MAC address.
    pub mac: MacAddr,
    /// Expiry tick.
    pub expires_at: u64,
}

/// A fixed-capacity ARP cache with explicit expiry ticks.
#[derive(Clone, Copy, Debug)]
pub struct ArpCache {
    entries: [Option<ArpEntry>; ARP_CACHE_CAPACITY],
    lifetime: u64,
    next_victim: usize,
}

impl ArpCache {
    /// Creates an empty cache with the default lifetime.
    pub const fn new() -> Self {
        Self {
            entries: [None; ARP_CACHE_CAPACITY],
            lifetime: ARP_DEFAULT_LIFETIME,
            next_victim: 0,
        }
    }

    /// Creates an empty cache with a custom lifetime in ticks.
    pub const fn with_lifetime(lifetime: u64) -> Self {
        Self {
            entries: [None; ARP_CACHE_CAPACITY],
            lifetime,
            next_victim: 0,
        }
    }

    /// Inserts or refreshes an entry.
    pub fn insert(&mut self, ip: Ipv4Addr, mac: MacAddr, now: u64) {
        let expires_at = now.saturating_add(self.lifetime);
        if let Some(entry) = self.entries.iter_mut().flatten().find(|e| e.ip == ip) {
            entry.mac = mac;
            entry.expires_at = expires_at;
            return;
        }
        let slot = self
            .entries
            .iter()
            .position(|entry| entry.is_none())
            .unwrap_or_else(|| {
                let victim = self.next_victim % ARP_CACHE_CAPACITY;
                self.next_victim = (victim + 1) % ARP_CACHE_CAPACITY;
                victim
            });
        self.entries[slot] = Some(ArpEntry {
            ip,
            mac,
            expires_at,
        });
    }

    /// Looks up an unexpired entry.
    pub fn lookup(&self, ip: Ipv4Addr, now: u64) -> Option<MacAddr> {
        self.entries.iter().flatten().find_map(|entry| {
            if entry.ip == ip && now < entry.expires_at {
                Some(entry.mac)
            } else {
                None
            }
        })
    }

    /// Removes one entry.
    pub fn remove(&mut self, ip: Ipv4Addr) -> bool {
        let mut removed = false;
        for slot in &mut self.entries {
            if let Some(entry) = slot
                && entry.ip == ip
            {
                *slot = None;
                removed = true;
            }
        }
        removed
    }

    /// Removes all expired entries.
    pub fn purge_expired(&mut self, now: u64) -> usize {
        let mut removed = 0usize;
        for slot in &mut self.entries {
            if let Some(entry) = slot
                && now >= entry.expires_at
            {
                *slot = None;
                removed += 1;
            }
        }
        removed
    }

    /// Returns the number of occupied slots, including expired entries.
    pub fn len(&self) -> usize {
        self.entries.iter().flatten().count()
    }

    /// Returns true when no slot is occupied.
    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(Option::is_none)
    }

    /// Learns the sender mapping from a request or reply.
    pub fn learn(&mut self, packet: &ArpPacket, now: u64) {
        if !packet.sender_mac.is_unspecified() && !packet.sender_mac.is_broadcast() {
            self.insert(packet.sender_ip, packet.sender_mac, now);
        }
    }
}

impl Default for ArpCache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_round_trip() {
        let packet = ArpPacket::reply(
            MacAddr::new([2, 0, 0, 0, 0, 1]),
            Ipv4Addr::new([192, 168, 1, 1]),
            MacAddr::new([2, 0, 0, 0, 0, 2]),
            Ipv4Addr::new([192, 168, 1, 2]),
        );
        let mut bytes = [0u8; ARP_PACKET_LEN];
        assert_eq!(packet.build(&mut bytes).unwrap(), ARP_PACKET_LEN);
        assert_eq!(ArpPacket::parse(&bytes).unwrap(), packet);
        assert!(packet.is_reply());
        assert!(!packet.is_request());
    }

    #[test]
    fn request_has_zero_target_mac() {
        let packet = ArpPacket::request(
            MacAddr::new([2, 0, 0, 0, 0, 1]),
            Ipv4Addr::new([10, 0, 0, 1]),
            Ipv4Addr::new([10, 0, 0, 2]),
        );
        let mut bytes = [0u8; ARP_PACKET_LEN];
        packet.build(&mut bytes).unwrap();
        assert_eq!(&bytes[18..24], &[0u8; 6]);
        let parsed = ArpPacket::parse(&bytes).unwrap();
        assert_eq!(parsed.target_mac, MacAddr::UNSPECIFIED);
        assert!(parsed.is_request());
    }

    #[test]
    fn parse_rejects_truncated_and_unsupported() {
        assert_eq!(ArpPacket::parse(&[0u8; 27]), Err(NetError::Truncated));
        let mut bytes = [0u8; ARP_PACKET_LEN];
        bytes[1] = 6;
        assert_eq!(ArpPacket::parse(&bytes), Err(NetError::Unsupported));
        let mut bytes = [0u8; ARP_PACKET_LEN];
        bytes[0..2].copy_from_slice(&1u16.to_be_bytes());
        bytes[2..4].copy_from_slice(&0x0800u16.to_be_bytes());
        bytes[4] = 6;
        bytes[5] = 4;
        bytes[6..8].copy_from_slice(&7u16.to_be_bytes());
        assert_eq!(ArpPacket::parse(&bytes), Err(NetError::Unsupported));
    }

    #[test]
    fn cache_lookup_expiry_and_learning() {
        let mut cache = ArpCache::with_lifetime(100);
        assert!(cache.is_empty());
        let ip = Ipv4Addr::new([192, 168, 1, 5]);
        let mac = MacAddr::new([2, 0, 0, 0, 0, 5]);
        let request = ArpPacket::request(mac, ip, Ipv4Addr::new([192, 168, 1, 1]));
        cache.learn(&request, 10);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.lookup(ip, 50), Some(mac));
        assert_eq!(cache.lookup(ip, 110), None);
        assert_eq!(cache.purge_expired(110), 1);
        assert!(cache.is_empty());
    }

    #[test]
    fn cache_ignores_invalid_sender_and_is_bounded() {
        let mut cache = ArpCache::with_lifetime(1000);
        let bogus = ArpPacket::request(
            MacAddr::BROADCAST,
            Ipv4Addr::new([10, 0, 0, 9]),
            Ipv4Addr::new([10, 0, 0, 1]),
        );
        cache.learn(&bogus, 0);
        assert_eq!(cache.len(), 0);
        for index in 0..(ARP_CACHE_CAPACITY + 5) {
            let ip = Ipv4Addr::new([10, 0, 1, index as u8]);
            cache.insert(ip, MacAddr::new([2, 0, 0, 0, 0, index as u8]), 0);
        }
        assert_eq!(cache.len(), ARP_CACHE_CAPACITY);
        let newest = Ipv4Addr::new([10, 0, 1, (ARP_CACHE_CAPACITY + 4) as u8]);
        assert!(cache.lookup(newest, 1).is_some());
        assert!(cache.remove(newest));
        assert!(!cache.remove(newest));
    }
}
