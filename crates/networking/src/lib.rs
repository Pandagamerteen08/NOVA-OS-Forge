//! NOVA OS network stack core.
//!
//! This crate is `no_std`, allocation-free and contains no hardware access,
//! system calls or NIC driver code. It provides bounded, host-tested protocol
//! and policy building blocks used by the trusted ring-3 network service:
//!
//! - MAC, IPv4 and IPv6 address, prefix and checksum helpers
//! - Ethernet II, ARP cache, IPv4/ICMPv4/UDP, IPv6/ICMPv6/NDP/SLAAC
//! - A bounded TCP connection state machine with retransmission bookkeeping
//! - DHCPv4 client state machine with lease timers
//! - DNS parsing/construction with compression safety, cache and mDNS helpers
//! - Interface profiles, hostname policy, loopback and explicit offline state
//! - Per-application firewall permissions and diagnostic counters
//!
//! A NIC driver, kernel packet transport, service IPC layer, real DHCP/DNS
//! server testing and QEMU connectivity still need to be integrated around
//! this core before the operating system has working networking.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod addr;
pub mod arp;
pub mod checksum;
pub mod config;
pub mod dhcp;
pub mod dns;
pub mod ethernet;
pub mod ipv4;
pub mod ipv6;
pub mod policy;
pub mod tcp;

/// Module name retained for compatibility with earlier scaffold references.
pub const MODULE_NAME: &str = "networking";

/// Shared error type for parsing, validation and bounded state machines.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetError {
    /// Input ended before a required field or payload.
    Truncated,
    /// A field or sequence value was malformed.
    Invalid,
    /// A protocol, option or extension is not supported by this core.
    Unsupported,
    /// A value exceeded a bounded capacity or protocol limit.
    TooLarge,
    /// The caller's output buffer is too small.
    BufferTooSmall,
    /// A checksum did not match.
    Checksum,
    /// A TCP segment arrived out of order.
    OutOfOrder,
    /// A TCP acknowledgment was outside the valid range.
    InvalidAck,
    /// The TCP send buffer has no free space.
    SendBufferFull,
    /// The TCP receive buffer has no free space.
    ReceiveBufferFull,
    /// The operation is not valid in the current state.
    State,
    /// A hostname or label is prohibited by policy.
    NameNotAllowed,
}

pub use addr::{AddrError, Ipv4Addr, Ipv4Prefix, Ipv6Addr, Ipv6Prefix, MacAddr};
pub use arp::{ARP_CACHE_CAPACITY, ARP_DEFAULT_LIFETIME, ArpCache, ArpEntry, ArpPacket};
pub use checksum::{
    ChecksumAccumulator, internet_checksum, ipv4_transport_checksum, ipv6_transport_checksum,
    tcp_checksum_ipv4, tcp_checksum_ipv6, udp_checksum_ipv4, udp_checksum_ipv6,
    verify_internet_checksum,
};
pub use config::{
    ConnectivitySnapshot, Hostname, InterfaceConfig, InterfaceName, InterfaceProfile,
    InterfaceState, Ipv4Configuration, Loopback, ProfileTable, StaticIpv4Config,
};
pub use dhcp::{
    DHCP_ACK, DHCP_DISCOVER, DHCP_NAK, DHCP_OFFER, DHCP_REQUEST, DhcpClient, DhcpEvent, DhcpLease,
    DhcpMessage, DhcpState,
};
pub use dns::{
    DNS_CLASS_IN, DNS_TYPE_A, DNS_TYPE_AAAA, DnsCache, DnsHeader, DnsMessage, DnsName, DnsQuestion,
    DnsRecord, DnsRecordData, build_mdns_query, build_query, build_response, ingest_mdns_response,
};
pub use ethernet::{ETHERNET_HEADER_LEN, ETHERNET_MAX_PAYLOAD, EtherType, EthernetFrame};
pub use ipv4::{
    IPV4_PROTOCOL_ICMP, IPV4_PROTOCOL_TCP, IPV4_PROTOCOL_UDP, Icmpv4Echo, Icmpv4EchoKind,
    Ipv4Packet, UdpDatagram,
};
pub use ipv6::{
    Icmpv6Echo, Ipv6Packet, NeighborAdvertisement, NeighborSolicitation, RaPrefixInfo,
    RouterAdvertisement, RouterSolicitation, SlaacAddress, derive_slaac_address,
};
pub use policy::{MAX_APP_RULES, NetworkPolicy, NetworkScope, PolicyDiagnostics, TrafficClass};
pub use tcp::{
    DEFAULT_MAX_RETRIES, DEFAULT_RTO_TICKS, DEFAULT_TIME_WAIT_TICKS, MAX_TCP_BUFFER, TcpAction,
    TcpConnection, TcpFlags, TcpHeader, TcpSegment, TcpState, TcpTransmission, seq_le, seq_lt,
};
