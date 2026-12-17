//! DHCPv4 client state machine with bounded option parsing.

use crate::NetError;
use crate::addr::{Ipv4Addr, MacAddr};

/// DHCP client port.
pub const DHCP_CLIENT_PORT: u16 = 68;
/// DHCP server port.
pub const DHCP_SERVER_PORT: u16 = 67;
/// Fixed BOOTP message length before options.
pub const DHCP_FIXED_LEN: usize = 236;
/// Minimum transmitted DHCP message length (240 header + options, padded).
pub const DHCP_MIN_MESSAGE_LEN: usize = 300;
/// DHCP magic cookie.
pub const DHCP_MAGIC_COOKIE: [u8; 4] = [99, 130, 83, 99];
/// BOOTREQUEST opcode.
pub const DHCP_OP_REQUEST: u8 = 1;
/// BOOTREPLY opcode.
pub const DHCP_OP_REPLY: u8 = 2;
/// DHCPDISCOVER message type.
pub const DHCP_DISCOVER: u8 = 1;
/// DHCPOFFER message type.
pub const DHCP_OFFER: u8 = 2;
/// DHCPREQUEST message type.
pub const DHCP_REQUEST: u8 = 3;
/// DHCPACK message type.
pub const DHCP_ACK: u8 = 5;
/// DHCPNAK message type.
pub const DHCP_NAK: u8 = 6;

const OPTION_PAD: u8 = 0;
const OPTION_END: u8 = 255;
const OPTION_SUBNET_MASK: u8 = 1;
const OPTION_ROUTER: u8 = 3;
const OPTION_DNS: u8 = 6;
const OPTION_REQUESTED_IP: u8 = 50;
const OPTION_LEASE_TIME: u8 = 51;
const OPTION_MESSAGE_TYPE: u8 = 53;
const OPTION_SERVER_ID: u8 = 54;
const OPTION_PARAMETER_LIST: u8 = 55;
const OPTION_RENEWAL_TIME: u8 = 58;
const OPTION_REBINDING_TIME: u8 = 59;
const OPTION_CLIENT_ID: u8 = 61;

/// Parsed DHCPv4 message fields needed by the client.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DhcpMessage {
    /// BOOTP opcode.
    pub op: u8,
    /// Hardware type (Ethernet is 1).
    pub htype: u8,
    /// Hardware address length (six for Ethernet).
    pub hlen: u8,
    /// Client transaction identifier.
    pub xid: u32,
    /// Seconds since acquisition.
    pub secs: u16,
    /// Flags field.
    pub flags: u16,
    /// Client address if bound.
    pub ciaddr: Ipv4Addr,
    /// Offered or assigned address.
    pub yiaddr: Ipv4Addr,
    /// Next server address.
    pub siaddr: Ipv4Addr,
    /// Relay agent address.
    pub giaddr: Ipv4Addr,
    /// Client hardware address.
    pub chaddr: MacAddr,
    /// DHCP message type option.
    pub message_type: Option<u8>,
    /// Server identifier option.
    pub server_id: Option<Ipv4Addr>,
    /// Subnet mask option.
    pub subnet_mask: Option<Ipv4Addr>,
    /// Router options (at most two retained).
    pub routers: [Ipv4Addr; 2],
    /// Number of valid router entries.
    pub router_count: u8,
    /// DNS server options (at most two retained).
    pub dns_servers: [Ipv4Addr; 2],
    /// Number of valid DNS entries.
    pub dns_count: u8,
    /// Lease time in seconds.
    pub lease_time: Option<u32>,
    /// Renewal time (T1) in seconds.
    pub renewal_time: Option<u32>,
    /// Rebinding time (T2) in seconds.
    pub rebinding_time: Option<u32>,
}

impl DhcpMessage {
    /// Parses and validates a DHCPv4 message.
    pub fn parse(bytes: &[u8]) -> Result<Self, NetError> {
        if bytes.len() < DHCP_FIXED_LEN + 4 {
            return Err(NetError::Truncated);
        }
        if bytes[0] != DHCP_OP_REQUEST && bytes[0] != DHCP_OP_REPLY {
            return Err(NetError::Unsupported);
        }
        if bytes[1] != 1 || bytes[2] != 6 {
            return Err(NetError::Unsupported);
        }
        if bytes[236..240] != DHCP_MAGIC_COOKIE {
            return Err(NetError::Invalid);
        }
        let mut chaddr = [0u8; 6];
        chaddr.copy_from_slice(&bytes[28..34]);
        let mut message = Self {
            op: bytes[0],
            htype: bytes[1],
            hlen: bytes[2],
            xid: u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
            secs: u16::from_be_bytes([bytes[8], bytes[9]]),
            flags: u16::from_be_bytes([bytes[10], bytes[11]]),
            ciaddr: Ipv4Addr::new([bytes[12], bytes[13], bytes[14], bytes[15]]),
            yiaddr: Ipv4Addr::new([bytes[16], bytes[17], bytes[18], bytes[19]]),
            siaddr: Ipv4Addr::new([bytes[20], bytes[21], bytes[22], bytes[23]]),
            giaddr: Ipv4Addr::new([bytes[24], bytes[25], bytes[26], bytes[27]]),
            chaddr: MacAddr::new(chaddr),
            message_type: None,
            server_id: None,
            subnet_mask: None,
            routers: [Ipv4Addr::UNSPECIFIED; 2],
            router_count: 0,
            dns_servers: [Ipv4Addr::UNSPECIFIED; 2],
            dns_count: 0,
            lease_time: None,
            renewal_time: None,
            rebinding_time: None,
        };
        let mut offset = 240usize;
        let mut ended = false;
        while offset < bytes.len() {
            let code = bytes[offset];
            offset += 1;
            match code {
                OPTION_PAD => {}
                OPTION_END => {
                    ended = true;
                    break;
                }
                _ => {
                    if offset >= bytes.len() {
                        return Err(NetError::Truncated);
                    }
                    let length = usize::from(bytes[offset]);
                    offset += 1;
                    let end = offset.checked_add(length).ok_or(NetError::Invalid)?;
                    if end > bytes.len() {
                        return Err(NetError::Truncated);
                    }
                    let value = &bytes[offset..end];
                    parse_option(&mut message, code, value)?;
                    offset = end;
                }
            }
        }
        if !ended {
            return Err(NetError::Invalid);
        }
        Ok(message)
    }

    /// Returns true when this is a server-to-client reply.
    pub const fn is_reply(&self) -> bool {
        self.op == DHCP_OP_REPLY
    }
}

fn parse_option(message: &mut DhcpMessage, code: u8, value: &[u8]) -> Result<(), NetError> {
    match code {
        OPTION_MESSAGE_TYPE => {
            if value.len() != 1 {
                return Err(NetError::Invalid);
            }
            if message.message_type.is_some() {
                return Err(NetError::Invalid);
            }
            message.message_type = Some(value[0]);
        }
        OPTION_SERVER_ID => {
            if value.len() != 4 {
                return Err(NetError::Invalid);
            }
            message.server_id = Some(Ipv4Addr::new([value[0], value[1], value[2], value[3]]));
        }
        OPTION_SUBNET_MASK => {
            if value.len() != 4 {
                return Err(NetError::Invalid);
            }
            message.subnet_mask = Some(Ipv4Addr::new([value[0], value[1], value[2], value[3]]));
        }
        OPTION_LEASE_TIME => {
            if value.len() != 4 {
                return Err(NetError::Invalid);
            }
            message.lease_time = Some(u32::from_be_bytes([value[0], value[1], value[2], value[3]]));
        }
        OPTION_RENEWAL_TIME => {
            if value.len() != 4 {
                return Err(NetError::Invalid);
            }
            message.renewal_time =
                Some(u32::from_be_bytes([value[0], value[1], value[2], value[3]]));
        }
        OPTION_REBINDING_TIME => {
            if value.len() != 4 {
                return Err(NetError::Invalid);
            }
            message.rebinding_time =
                Some(u32::from_be_bytes([value[0], value[1], value[2], value[3]]));
        }
        OPTION_ROUTER | OPTION_DNS => {
            if !value.len().is_multiple_of(4) || value.is_empty() {
                return Err(NetError::Invalid);
            }
            let count = value.len() / 4;
            let mut index = 0usize;
            while index < count {
                let address = Ipv4Addr::new([
                    value[index * 4],
                    value[index * 4 + 1],
                    value[index * 4 + 2],
                    value[index * 4 + 3],
                ]);
                if code == OPTION_ROUTER {
                    if usize::from(message.router_count) < 2 {
                        message.routers[usize::from(message.router_count)] = address;
                        message.router_count += 1;
                    }
                } else if usize::from(message.dns_count) < 2 {
                    message.dns_servers[usize::from(message.dns_count)] = address;
                    message.dns_count += 1;
                }
                index += 1;
            }
        }
        OPTION_REQUESTED_IP | OPTION_PARAMETER_LIST | OPTION_CLIENT_ID => {
            // Parsed only by servers/senders in this milestone; skip safely
            // after bounds validation above.
        }
        _ => {}
    }
    Ok(())
}

/// Active DHCPv4 client state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DhcpState {
    /// Not configured and not trying.
    Init,
    /// Waiting for an offer after DISCOVER.
    Selecting,
    /// Waiting for an ACK after REQUEST.
    Requesting,
    /// Lease is valid.
    Bound,
    /// Renewing toward the original server.
    Renewing,
    /// Rebinding to any server.
    Rebinding,
    /// Retry limit or server rejection reached.
    Failed,
}

/// Active lease details.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DhcpLease {
    /// Assigned IPv4 address.
    pub address: Ipv4Addr,
    /// Subnet mask.
    pub subnet_mask: Ipv4Addr,
    /// Default gateway, when supplied.
    pub gateway: Option<Ipv4Addr>,
    /// DNS servers, when supplied.
    pub dns: [Ipv4Addr; 2],
    /// Number of DNS entries valid in `dns`.
    pub dns_count: u8,
    /// Server identifier that granted the lease.
    pub server_id: Ipv4Addr,
    /// Lease duration in seconds.
    pub lease_seconds: u32,
    /// Renewal time in seconds.
    pub t1_seconds: u32,
    /// Rebinding time in seconds.
    pub t2_seconds: u32,
    /// Time the lease was granted in caller seconds.
    pub obtained_at: u64,
    /// Time the lease expires.
    pub expires_at: u64,
    /// Time renewal should start.
    pub renew_at: u64,
    /// Time rebinding should start.
    pub rebind_at: u64,
}

/// Outcome of a client event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DhcpEvent {
    /// Nothing to do.
    Idle,
    /// A Discover packet should be sent now.
    SendDiscover,
    /// An Offer was accepted and a Request should be sent.
    SendRequest,
    /// A lease is valid.
    Bound,
    /// Renewal should start.
    RenewDue,
    /// Rebinding should start.
    RebindDue,
    /// The lease expired.
    LeaseExpired,
    /// The server rejected or retries were exhausted.
    Failed,
}

/// Bounded DHCPv4 client.
#[derive(Clone, Copy, Debug)]
pub struct DhcpClient {
    state: DhcpState,
    mac: MacAddr,
    xid: u32,
    lease: Option<DhcpLease>,
    offer: Option<DhcpLease>,
    retries: u8,
    max_retries: u8,
    retry_interval: u64,
    next_retry_at: u64,
}

impl DhcpClient {
    /// Creates a client in [`DhcpState::Init`].
    pub const fn new(mac: MacAddr, xid: u32) -> Self {
        Self {
            state: DhcpState::Init,
            mac,
            xid,
            lease: None,
            offer: None,
            retries: 0,
            max_retries: 4,
            retry_interval: 4,
            next_retry_at: 0,
        }
    }

    /// Sets retry count and retry interval in caller seconds.
    pub fn configure_retries(
        &mut self,
        max_retries: u8,
        interval_seconds: u64,
    ) -> Result<(), NetError> {
        if max_retries == 0 {
            return Err(NetError::Invalid);
        }
        self.max_retries = max_retries;
        self.retry_interval = interval_seconds.max(1);
        Ok(())
    }

    /// Returns the current state.
    pub const fn state(&self) -> DhcpState {
        self.state
    }

    /// Returns the active lease, if bound.
    pub const fn lease(&self) -> Option<DhcpLease> {
        self.lease
    }

    /// Returns the client transaction identifier.
    pub const fn xid(&self) -> u32 {
        self.xid
    }

    /// Starts discovery and writes a DHCPDISCOVER packet into `out`.
    pub fn begin(&mut self, now_seconds: u64, out: &mut [u8]) -> Result<usize, NetError> {
        if self.state != DhcpState::Init && self.state != DhcpState::Failed {
            return Err(NetError::State);
        }
        self.state = DhcpState::Selecting;
        self.lease = None;
        self.offer = None;
        self.retries = 0;
        self.next_retry_at = now_seconds.saturating_add(self.retry_interval);
        self.build_discover(out)
    }

    /// Builds a DHCPDISCOVER message into `out`.
    pub fn build_discover(&self, out: &mut [u8]) -> Result<usize, NetError> {
        let mut builder = PacketWriter::new(out)?;
        builder.write_header(DHCP_OP_REQUEST, self.xid, self.mac, 0);
        builder.write_option_u8(OPTION_MESSAGE_TYPE, DHCP_DISCOVER)?;
        builder.write_client_id(self.mac)?;
        builder.write_parameter_request()?;
        builder.finish()
    }

    /// Builds a DHCPREQUEST message for the current offer into `out`.
    pub fn build_request(&self, out: &mut [u8]) -> Result<usize, NetError> {
        let Some(offer) = self.offer else {
            return Err(NetError::State);
        };
        let mut builder = PacketWriter::new(out)?;
        builder.write_header(DHCP_OP_REQUEST, self.xid, self.mac, 0);
        builder.write_option_u8(OPTION_MESSAGE_TYPE, DHCP_REQUEST)?;
        builder.write_option(OPTION_REQUESTED_IP, &offer.address.to_bits().to_be_bytes())?;
        builder.write_option(OPTION_SERVER_ID, &offer.server_id.to_bits().to_be_bytes())?;
        builder.write_client_id(self.mac)?;
        builder.write_parameter_request()?;
        builder.finish()
    }

    /// Builds a renewal/rebinding DHCPREQUEST using `ciaddr`.
    pub fn build_renew(&self, out: &mut [u8]) -> Result<usize, NetError> {
        let Some(lease) = self.lease else {
            return Err(NetError::State);
        };
        let mut builder = PacketWriter::new(out)?;
        builder.write_header(DHCP_OP_REQUEST, self.xid, self.mac, 0);
        builder.write_ciaddr(lease.address);
        builder.write_option_u8(OPTION_MESSAGE_TYPE, DHCP_REQUEST)?;
        builder.write_client_id(self.mac)?;
        builder.write_parameter_request()?;
        builder.finish()
    }

    fn accept_reply(&self, message: &DhcpMessage, now_seconds: u64) -> Result<DhcpLease, NetError> {
        if !message.is_reply() || message.xid != self.xid || message.chaddr != self.mac {
            return Err(NetError::Invalid);
        }
        if message.yiaddr.is_unspecified()
            || message.yiaddr.is_broadcast()
            || message.yiaddr.is_multicast()
            || message.yiaddr.is_loopback()
        {
            return Err(NetError::Invalid);
        }
        let Some(server_id) = message.server_id else {
            return Err(NetError::Invalid);
        };
        let lease_seconds = message.lease_time.ok_or(NetError::Invalid)?;
        if lease_seconds == 0 {
            return Err(NetError::Invalid);
        }
        let t1 = message.renewal_time.unwrap_or(lease_seconds / 2);
        let t2 = message
            .rebinding_time
            .unwrap_or_else(|| lease_seconds.saturating_mul(7) / 8);
        if t1 == 0 || t1 >= t2 || t2 > lease_seconds {
            return Err(NetError::Invalid);
        }
        let gateway = if message.router_count > 0 {
            Some(message.routers[0])
        } else {
            None
        };
        let subnet_mask = message
            .subnet_mask
            .unwrap_or(Ipv4Addr::new([255, 255, 255, 0]));
        let expires_at = now_seconds.saturating_add(u64::from(lease_seconds));
        Ok(DhcpLease {
            address: message.yiaddr,
            subnet_mask,
            gateway,
            dns: message.dns_servers,
            dns_count: message.dns_count,
            server_id,
            lease_seconds,
            t1_seconds: t1,
            t2_seconds: t2,
            obtained_at: now_seconds,
            expires_at,
            renew_at: now_seconds.saturating_add(u64::from(t1)),
            rebind_at: now_seconds.saturating_add(u64::from(t2)),
        })
    }

    /// Processes one server message and updates the state machine.
    pub fn on_message(&mut self, bytes: &[u8], now_seconds: u64) -> Result<DhcpEvent, NetError> {
        let message = DhcpMessage::parse(bytes)?;
        if !message.is_reply() || message.xid != self.xid || message.chaddr != self.mac {
            return Err(NetError::Invalid);
        }
        let message_type = message.message_type.ok_or(NetError::Invalid)?;
        match self.state {
            DhcpState::Selecting => match message_type {
                DHCP_OFFER => {
                    let offer = self.accept_reply(&message, now_seconds)?;
                    self.offer = Some(offer);
                    self.state = DhcpState::Requesting;
                    self.retries = 0;
                    self.next_retry_at = now_seconds.saturating_add(self.retry_interval);
                    Ok(DhcpEvent::SendRequest)
                }
                DHCP_NAK => {
                    self.state = DhcpState::Failed;
                    Ok(DhcpEvent::Failed)
                }
                _ => Err(NetError::Invalid),
            },
            DhcpState::Requesting => match message_type {
                DHCP_ACK => {
                    let lease = self.accept_reply(&message, now_seconds)?;
                    let expected_server = self.offer.map(|offer| offer.server_id);
                    if let Some(server) = expected_server
                        && (lease.server_id != server
                            || lease.address
                                != self.offer.map_or(lease.address, |offer| offer.address))
                    {
                        return Err(NetError::Invalid);
                    }
                    self.lease = Some(lease);
                    self.offer = None;
                    self.state = DhcpState::Bound;
                    self.retries = 0;
                    self.next_retry_at = 0;
                    Ok(DhcpEvent::Bound)
                }
                DHCP_NAK => {
                    self.state = DhcpState::Failed;
                    self.offer = None;
                    Ok(DhcpEvent::Failed)
                }
                _ => Err(NetError::Invalid),
            },
            DhcpState::Renewing | DhcpState::Rebinding => match message_type {
                DHCP_ACK => {
                    let lease = self.accept_reply(&message, now_seconds)?;
                    self.lease = Some(lease);
                    self.state = DhcpState::Bound;
                    Ok(DhcpEvent::Bound)
                }
                DHCP_NAK => {
                    self.state = DhcpState::Failed;
                    self.lease = None;
                    Ok(DhcpEvent::Failed)
                }
                _ => Err(NetError::Invalid),
            },
            DhcpState::Init | DhcpState::Bound | DhcpState::Failed => Err(NetError::State),
        }
    }

    /// Advances retry and lease timers using caller seconds.
    pub fn poll(&mut self, now_seconds: u64) -> DhcpEvent {
        match self.state {
            DhcpState::Selecting => {
                if now_seconds >= self.next_retry_at {
                    if self.retries >= self.max_retries {
                        self.state = DhcpState::Failed;
                        return DhcpEvent::Failed;
                    }
                    self.retries += 1;
                    self.next_retry_at = now_seconds.saturating_add(self.retry_interval);
                    return DhcpEvent::SendDiscover;
                }
                DhcpEvent::Idle
            }
            DhcpState::Requesting => {
                if now_seconds >= self.next_retry_at {
                    if self.retries >= self.max_retries {
                        self.state = DhcpState::Failed;
                        return DhcpEvent::Failed;
                    }
                    self.retries += 1;
                    self.next_retry_at = now_seconds.saturating_add(self.retry_interval);
                    return DhcpEvent::SendRequest;
                }
                DhcpEvent::Idle
            }
            DhcpState::Bound => {
                let Some(lease) = self.lease else {
                    self.state = DhcpState::Init;
                    return DhcpEvent::LeaseExpired;
                };
                if now_seconds >= lease.expires_at {
                    self.lease = None;
                    self.state = DhcpState::Init;
                    DhcpEvent::LeaseExpired
                } else if now_seconds >= lease.rebind_at {
                    self.state = DhcpState::Rebinding;
                    DhcpEvent::RebindDue
                } else if now_seconds >= lease.renew_at {
                    self.state = DhcpState::Renewing;
                    DhcpEvent::RenewDue
                } else {
                    DhcpEvent::Idle
                }
            }
            DhcpState::Renewing | DhcpState::Rebinding => {
                let Some(lease) = self.lease else {
                    self.state = DhcpState::Init;
                    return DhcpEvent::LeaseExpired;
                };
                if now_seconds >= lease.expires_at {
                    self.lease = None;
                    self.state = DhcpState::Init;
                    return DhcpEvent::LeaseExpired;
                }
                if self.state == DhcpState::Renewing && now_seconds >= lease.rebind_at {
                    self.state = DhcpState::Rebinding;
                    return DhcpEvent::RebindDue;
                }
                DhcpEvent::Idle
            }
            DhcpState::Init | DhcpState::Failed => DhcpEvent::Idle,
        }
    }
}

struct PacketWriter<'a> {
    out: &'a mut [u8],
    offset: usize,
}

impl<'a> PacketWriter<'a> {
    fn new(out: &'a mut [u8]) -> Result<Self, NetError> {
        if out.len() < DHCP_MIN_MESSAGE_LEN {
            return Err(NetError::BufferTooSmall);
        }
        out[..DHCP_MIN_MESSAGE_LEN].fill(0);
        Ok(Self { out, offset: 240 })
    }

    fn write_header(&mut self, op: u8, xid: u32, mac: MacAddr, flags: u16) {
        self.out[0] = op;
        self.out[1] = 1;
        self.out[2] = 6;
        self.out[4..8].copy_from_slice(&xid.to_be_bytes());
        self.out[10..12].copy_from_slice(&flags.to_be_bytes());
        self.out[28..34].copy_from_slice(&mac.octets());
        self.out[236..240].copy_from_slice(&DHCP_MAGIC_COOKIE);
    }

    fn write_ciaddr(&mut self, address: Ipv4Addr) {
        self.out[12..16].copy_from_slice(&address.octets());
    }

    fn write_option_u8(&mut self, code: u8, value: u8) -> Result<(), NetError> {
        self.write_option(code, &[value])
    }

    fn write_option(&mut self, code: u8, value: &[u8]) -> Result<(), NetError> {
        if value.len() > 255 {
            return Err(NetError::TooLarge);
        }
        let needed = 2usize.checked_add(value.len()).ok_or(NetError::TooLarge)?;
        if self.offset + needed > DHCP_MIN_MESSAGE_LEN - 1 {
            return Err(NetError::TooLarge);
        }
        self.out[self.offset] = code;
        self.out[self.offset + 1] = value.len() as u8;
        self.out[self.offset + 2..self.offset + 2 + value.len()].copy_from_slice(value);
        self.offset += needed;
        Ok(())
    }

    fn write_client_id(&mut self, mac: MacAddr) -> Result<(), NetError> {
        let mut value = [0u8; 7];
        value[0] = 1;
        value[1..].copy_from_slice(&mac.octets());
        self.write_option(OPTION_CLIENT_ID, &value)
    }

    fn write_parameter_request(&mut self) -> Result<(), NetError> {
        self.write_option(
            OPTION_PARAMETER_LIST,
            &[
                OPTION_SUBNET_MASK,
                OPTION_ROUTER,
                OPTION_DNS,
                OPTION_LEASE_TIME,
                OPTION_RENEWAL_TIME,
                OPTION_REBINDING_TIME,
            ],
        )
    }

    fn finish(mut self) -> Result<usize, NetError> {
        if self.offset >= DHCP_MIN_MESSAGE_LEN {
            return Err(NetError::TooLarge);
        }
        self.out[self.offset] = OPTION_END;
        self.offset += 1;
        Ok(DHCP_MIN_MESSAGE_LEN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server_reply(
        xid: u32,
        mac: MacAddr,
        message_type: u8,
        address: Ipv4Addr,
        include_lease: bool,
    ) -> [u8; DHCP_MIN_MESSAGE_LEN] {
        let mut bytes = [0u8; DHCP_MIN_MESSAGE_LEN];
        bytes[0] = DHCP_OP_REPLY;
        bytes[1] = 1;
        bytes[2] = 6;
        bytes[4..8].copy_from_slice(&xid.to_be_bytes());
        bytes[16..20].copy_from_slice(&address.octets());
        bytes[28..34].copy_from_slice(&mac.octets());
        bytes[236..240].copy_from_slice(&DHCP_MAGIC_COOKIE);
        let mut offset = 240usize;
        bytes[offset] = OPTION_MESSAGE_TYPE;
        bytes[offset + 1] = 1;
        bytes[offset + 2] = message_type;
        offset += 3;
        bytes[offset] = OPTION_SERVER_ID;
        bytes[offset + 1] = 4;
        bytes[offset + 2..offset + 6].copy_from_slice(&[10, 0, 0, 1]);
        offset += 6;
        bytes[offset] = OPTION_SUBNET_MASK;
        bytes[offset + 1] = 4;
        bytes[offset + 2..offset + 6].copy_from_slice(&[255, 255, 255, 0]);
        offset += 6;
        bytes[offset] = OPTION_ROUTER;
        bytes[offset + 1] = 4;
        bytes[offset + 2..offset + 6].copy_from_slice(&[10, 0, 0, 1]);
        offset += 6;
        bytes[offset] = OPTION_DNS;
        bytes[offset + 1] = 8;
        bytes[offset + 2..offset + 6].copy_from_slice(&[1, 1, 1, 1]);
        bytes[offset + 6..offset + 10].copy_from_slice(&[8, 8, 8, 8]);
        offset += 10;
        if include_lease {
            bytes[offset] = OPTION_LEASE_TIME;
            bytes[offset + 1] = 4;
            bytes[offset + 2..offset + 6].copy_from_slice(&3600u32.to_be_bytes());
            offset += 6;
        }
        bytes[offset] = OPTION_END;
        bytes
    }

    #[test]
    fn discover_round_trip() {
        let mac = MacAddr::new([2, 0, 0, 0, 0, 1]);
        let client = DhcpClient::new(mac, 0x1234_5678);
        let mut out = [0u8; DHCP_MIN_MESSAGE_LEN];
        let len = client.build_discover(&mut out).unwrap();
        assert_eq!(len, DHCP_MIN_MESSAGE_LEN);
        let parsed = DhcpMessage::parse(&out[..len]).unwrap();
        assert_eq!(parsed.op, DHCP_OP_REQUEST);
        assert_eq!(parsed.xid, 0x1234_5678);
        assert_eq!(parsed.chaddr, mac);
        assert_eq!(parsed.message_type, Some(DHCP_DISCOVER));
    }

    #[test]
    fn parse_rejects_bad_magic_options_and_truncation() {
        let mac = MacAddr::new([2, 0, 0, 0, 0, 1]);
        let client = DhcpClient::new(mac, 42);
        let mut out = [0u8; DHCP_MIN_MESSAGE_LEN];
        client.build_discover(&mut out).unwrap();
        let mut bad_magic = out;
        bad_magic[236] = 0;
        assert_eq!(DhcpMessage::parse(&bad_magic), Err(NetError::Invalid));
        let mut no_options = [0u8; DHCP_FIXED_LEN + 5];
        no_options[0] = DHCP_OP_REPLY;
        no_options[1] = 1;
        no_options[2] = 6;
        no_options[236..240].copy_from_slice(&DHCP_MAGIC_COOKIE);
        no_options[240] = OPTION_END;
        let parsed = DhcpMessage::parse(&no_options).unwrap();
        assert_eq!(parsed.message_type, None);
        let mut no_end = out;
        // Replace the first option (message type) with a PAD and make the rest
        // unreachable without an END option.
        no_end[240] = OPTION_PAD;
        for byte in &mut no_end[241..] {
            *byte = OPTION_PAD;
        }
        assert_eq!(DhcpMessage::parse(&no_end), Err(NetError::Invalid));
        let mut length_overflow = out;
        length_overflow[240] = OPTION_MESSAGE_TYPE;
        length_overflow[241] = 255;
        assert_eq!(
            DhcpMessage::parse(&length_overflow),
            Err(NetError::Truncated)
        );
        let mut duplicate_type = out;
        duplicate_type[243] = OPTION_MESSAGE_TYPE;
        duplicate_type[244] = 1;
        duplicate_type[245] = DHCP_DISCOVER;
        duplicate_type[246] = OPTION_END;
        assert_eq!(DhcpMessage::parse(&duplicate_type), Err(NetError::Invalid));
    }

    #[test]
    fn full_discover_offer_request_ack_lease_flow() {
        let mac = MacAddr::new([2, 0, 0, 0, 0, 7]);
        let mut client = DhcpClient::new(mac, 0xdead_beef);
        client.configure_retries(2, 4).unwrap();
        let mut out = [0u8; DHCP_MIN_MESSAGE_LEN];
        let len = client.begin(10, &mut out).unwrap();
        assert_eq!(client.state(), DhcpState::Selecting);
        assert_eq!(len, DHCP_MIN_MESSAGE_LEN);

        let offer = server_reply(
            0xdead_beef,
            mac,
            DHCP_OFFER,
            Ipv4Addr::new([10, 0, 0, 50]),
            true,
        );
        assert_eq!(
            client.on_message(&offer, 11).unwrap(),
            DhcpEvent::SendRequest
        );
        assert_eq!(client.state(), DhcpState::Requesting);
        let len = client.build_request(&mut out).unwrap();
        let request = DhcpMessage::parse(&out[..len]).unwrap();
        assert_eq!(request.message_type, Some(DHCP_REQUEST));

        let ack = server_reply(
            0xdead_beef,
            mac,
            DHCP_ACK,
            Ipv4Addr::new([10, 0, 0, 50]),
            true,
        );
        assert_eq!(client.on_message(&ack, 12).unwrap(), DhcpEvent::Bound);
        assert_eq!(client.state(), DhcpState::Bound);
        let lease = client.lease().unwrap();
        assert_eq!(lease.address, Ipv4Addr::new([10, 0, 0, 50]));
        assert_eq!(lease.subnet_mask, Ipv4Addr::new([255, 255, 255, 0]));
        assert_eq!(lease.gateway, Some(Ipv4Addr::new([10, 0, 0, 1])));
        assert_eq!(lease.dns_count, 2);
        assert_eq!(lease.server_id, Ipv4Addr::new([10, 0, 0, 1]));
        assert_eq!(lease.t1_seconds, 1800);
        assert_eq!(lease.t2_seconds, 3150);
        assert_eq!(lease.expires_at, 12 + 3600);
    }

    #[test]
    fn nak_and_missing_lease_fail_closed() {
        let mac = MacAddr::new([2, 0, 0, 0, 0, 8]);
        let mut client = DhcpClient::new(mac, 99);
        let mut out = [0u8; DHCP_MIN_MESSAGE_LEN];
        client.begin(0, &mut out).unwrap();
        let offer_without_lease =
            server_reply(99, mac, DHCP_OFFER, Ipv4Addr::new([10, 0, 0, 60]), false);
        assert_eq!(
            client.on_message(&offer_without_lease, 1),
            Err(NetError::Invalid)
        );
        let offer = server_reply(99, mac, DHCP_OFFER, Ipv4Addr::new([10, 0, 0, 61]), true);
        client.on_message(&offer, 1).unwrap();
        let nak = server_reply(99, mac, DHCP_NAK, Ipv4Addr::UNSPECIFIED, false);
        assert_eq!(client.on_message(&nak, 2).unwrap(), DhcpEvent::Failed);
        assert_eq!(client.state(), DhcpState::Failed);
    }

    #[test]
    fn retries_are_bounded_and_fail() {
        let mac = MacAddr::new([2, 0, 0, 0, 0, 9]);
        let mut client = DhcpClient::new(mac, 7);
        client.configure_retries(2, 5).unwrap();
        let mut out = [0u8; DHCP_MIN_MESSAGE_LEN];
        client.begin(100, &mut out).unwrap();
        assert_eq!(client.poll(104), DhcpEvent::Idle);
        assert_eq!(client.poll(105), DhcpEvent::SendDiscover);
        assert_eq!(client.poll(109), DhcpEvent::Idle);
        assert_eq!(client.poll(110), DhcpEvent::SendDiscover);
        assert_eq!(client.poll(115), DhcpEvent::Failed);
        assert_eq!(client.state(), DhcpState::Failed);
    }

    #[test]
    fn lease_timers_renew_rebind_and_expire() {
        let mac = MacAddr::new([2, 0, 0, 0, 0, 10]);
        let mut client = DhcpClient::new(mac, 123);
        let mut out = [0u8; DHCP_MIN_MESSAGE_LEN];
        client.begin(0, &mut out).unwrap();
        let offer = server_reply(123, mac, DHCP_OFFER, Ipv4Addr::new([10, 0, 0, 70]), true);
        client.on_message(&offer, 1).unwrap();
        let ack = server_reply(123, mac, DHCP_ACK, Ipv4Addr::new([10, 0, 0, 70]), true);
        client.on_message(&ack, 100).unwrap();
        let lease = client.lease().unwrap();
        assert_eq!(client.poll(lease.renew_at - 1), DhcpEvent::Idle);
        assert_eq!(client.poll(lease.renew_at), DhcpEvent::RenewDue);
        assert_eq!(client.state(), DhcpState::Renewing);
        assert_eq!(client.poll(lease.rebind_at - 1), DhcpEvent::Idle);
        assert_eq!(client.poll(lease.rebind_at), DhcpEvent::RebindDue);
        assert_eq!(client.state(), DhcpState::Rebinding);
        let renew_len = client.build_renew(&mut out).unwrap();
        let renew = DhcpMessage::parse(&out[..renew_len]).unwrap();
        assert_eq!(renew.ciaddr, Ipv4Addr::new([10, 0, 0, 70]));
        let renewed = server_reply(123, mac, DHCP_ACK, Ipv4Addr::new([10, 0, 0, 70]), true);
        assert_eq!(client.on_message(&renewed, 200).unwrap(), DhcpEvent::Bound);
        assert_eq!(client.state(), DhcpState::Bound);
        let lease2 = client.lease().unwrap();
        assert_eq!(client.poll(lease2.expires_at), DhcpEvent::LeaseExpired);
        assert_eq!(client.state(), DhcpState::Init);
        assert!(client.lease().is_none());
    }

    #[test]
    fn wrong_xid_or_address_is_rejected() {
        let mac = MacAddr::new([2, 0, 0, 0, 0, 11]);
        let mut client = DhcpClient::new(mac, 5);
        let mut out = [0u8; DHCP_MIN_MESSAGE_LEN];
        client.begin(0, &mut out).unwrap();
        let wrong_xid = server_reply(6, mac, DHCP_OFFER, Ipv4Addr::new([10, 0, 0, 5]), true);
        assert_eq!(client.on_message(&wrong_xid, 1), Err(NetError::Invalid));
        let bad_address = server_reply(5, mac, DHCP_OFFER, Ipv4Addr::BROADCAST, true);
        assert_eq!(client.on_message(&bad_address, 1), Err(NetError::Invalid));
        assert_eq!(client.state(), DhcpState::Selecting);
    }
}
