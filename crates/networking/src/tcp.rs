//! Bounded TCP header handling and a single-connection state machine.
//!
//! The state machine owns fixed-size send and receive buffers and does not
//! allocate. It validates sequence and acknowledgment numbers with wrapping
//! 32-bit arithmetic and supports handshake, data transfer, reset, retransmit,
//! active/passive close and TIME-WAIT expiry bookkeeping.

use crate::NetError;
use crate::addr::{Ipv4Addr, Ipv6Addr};
use crate::checksum::ChecksumAccumulator;

/// Fixed TCP header length without options.
pub const TCP_HEADER_LEN: usize = 20;
/// Capacity of one connection's send and receive buffers.
pub const MAX_TCP_BUFFER: usize = 1024;
/// Default initial retransmission timeout in ticks.
pub const DEFAULT_RTO_TICKS: u64 = 1_000;
/// Default maximum retransmission attempts before giving up.
pub const DEFAULT_MAX_RETRIES: u8 = 4;
/// Default TIME-WAIT duration in ticks.
pub const DEFAULT_TIME_WAIT_TICKS: u64 = 60_000;
/// TCP protocol number used in pseudo headers.
pub const TCP_PROTOCOL: u8 = 6;

/// TCP flag bits.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub struct TcpFlags(u8);

impl TcpFlags {
    /// No flags.
    pub const NONE: Self = Self(0);
    /// Finish flag.
    pub const FIN: Self = Self(0x01);
    /// Synchronize flag.
    pub const SYN: Self = Self(0x02);
    /// Reset flag.
    pub const RST: Self = Self(0x04);
    /// Push flag.
    pub const PSH: Self = Self(0x08);
    /// Acknowledgment flag.
    pub const ACK: Self = Self(0x10);
    /// Urgent pointer flag.
    pub const URG: Self = Self(0x20);
    /// ECN echo flag.
    pub const ECE: Self = Self(0x40);
    /// Congestion window reduced flag.
    pub const CWR: Self = Self(0x80);

    /// Wraps raw flag bits.
    pub const fn from_bits(bits: u8) -> Self {
        Self(bits)
    }

    /// Returns the raw flag bits.
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Returns true when every bit in `other` is set.
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns the union of two flag sets.
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Returns true when no flags are set.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// A parsed TCP header and payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TcpHeader {
    /// Source port.
    pub source_port: u16,
    /// Destination port.
    pub destination_port: u16,
    /// Sequence number.
    pub sequence: u32,
    /// Acknowledgment number.
    pub acknowledgment: u32,
    /// Header length in 32-bit words.
    pub data_offset: u8,
    /// Control flags.
    pub flags: TcpFlags,
    /// Advertised receive window.
    pub window: u16,
    /// Checksum field.
    pub checksum: u16,
    /// Urgent pointer.
    pub urgent_pointer: u16,
}

/// A parsed TCP segment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TcpSegment<'a> {
    /// Parsed fixed header fields.
    pub header: TcpHeader,
    /// Payload after the header (including options length removed).
    pub payload: &'a [u8],
    raw: &'a [u8],
    header_len: usize,
}

impl<'a> TcpSegment<'a> {
    /// Parses a TCP segment without verifying its pseudo-header checksum.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, NetError> {
        if bytes.len() < TCP_HEADER_LEN {
            return Err(NetError::Truncated);
        }
        let data_offset = bytes[12] >> 4;
        let header_len = usize::from(data_offset)
            .checked_mul(4)
            .ok_or(NetError::Invalid)?;
        if bytes[12] & 0x0f != 0 {
            return Err(NetError::Invalid);
        }
        if header_len < TCP_HEADER_LEN || header_len > bytes.len() {
            return Err(NetError::Truncated);
        }
        let flags_raw = bytes[13];
        Ok(Self {
            header: TcpHeader {
                source_port: u16::from_be_bytes([bytes[0], bytes[1]]),
                destination_port: u16::from_be_bytes([bytes[2], bytes[3]]),
                sequence: u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
                acknowledgment: u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]),
                data_offset,
                flags: TcpFlags::from_bits(flags_raw),
                window: u16::from_be_bytes([bytes[14], bytes[15]]),
                checksum: u16::from_be_bytes([bytes[16], bytes[17]]),
                urgent_pointer: u16::from_be_bytes([bytes[18], bytes[19]]),
            },
            payload: &bytes[header_len..],
            raw: bytes,
            header_len,
        })
    }

    /// Returns the header length in bytes.
    pub const fn header_len(&self) -> usize {
        self.header_len
    }

    /// Verifies the IPv4 TCP checksum.
    pub fn verify_ipv4_checksum(&self, source: Ipv4Addr, destination: Ipv4Addr) -> bool {
        let mut accumulator = ChecksumAccumulator::new();
        accumulator.add_bytes(&source.octets());
        accumulator.add_bytes(&destination.octets());
        accumulator.add_u16(0);
        accumulator.add_u16(TCP_PROTOCOL as u16);
        accumulator.add_u16(self.raw.len().min(u16::MAX as usize) as u16);
        accumulator.add_bytes(&self.raw[..16]);
        accumulator.add_u16(0);
        accumulator.add_bytes(&self.raw[18..]);
        accumulator.finish() == self.header.checksum
    }

    /// Verifies the IPv6 TCP checksum.
    pub fn verify_ipv6_checksum(&self, source: Ipv6Addr, destination: Ipv6Addr) -> bool {
        let mut accumulator = ChecksumAccumulator::new();
        accumulator.add_bytes(&source.octets());
        accumulator.add_bytes(&destination.octets());
        accumulator.add_u32(self.raw.len().min(u32::MAX as usize) as u32);
        accumulator.add_u32(0);
        accumulator.add_u16(TCP_PROTOCOL as u16);
        accumulator.add_bytes(&self.raw[..16]);
        accumulator.add_u16(0);
        accumulator.add_bytes(&self.raw[18..]);
        accumulator.finish() == self.header.checksum
    }

    /// Builds a TCP segment for IPv4 without options and computes its checksum.
    #[allow(clippy::too_many_arguments)]
    pub fn build_ipv4(
        source: Ipv4Addr,
        destination: Ipv4Addr,
        header: &TcpHeader,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        let total = build_tcp_bytes(header, payload, out)?;
        let mut accumulator = ChecksumAccumulator::new();
        accumulator.add_bytes(&source.octets());
        accumulator.add_bytes(&destination.octets());
        accumulator.add_u16(0);
        accumulator.add_u16(TCP_PROTOCOL as u16);
        accumulator.add_u16(total as u16);
        accumulator.add_bytes(&out[..16]);
        accumulator.add_u16(0);
        accumulator.add_bytes(&out[18..total]);
        let checksum = accumulator.finish();
        out[16..18].copy_from_slice(&checksum.to_be_bytes());
        Ok(total)
    }

    /// Builds a TCP segment for IPv6 without options and computes its checksum.
    #[allow(clippy::too_many_arguments)]
    pub fn build_ipv6(
        source: Ipv6Addr,
        destination: Ipv6Addr,
        header: &TcpHeader,
        payload: &[u8],
        out: &mut [u8],
    ) -> Result<usize, NetError> {
        let total = build_tcp_bytes(header, payload, out)?;
        let mut accumulator = ChecksumAccumulator::new();
        accumulator.add_bytes(&source.octets());
        accumulator.add_bytes(&destination.octets());
        accumulator.add_u32(total as u32);
        accumulator.add_u32(0);
        accumulator.add_u16(TCP_PROTOCOL as u16);
        accumulator.add_bytes(&out[..16]);
        accumulator.add_u16(0);
        accumulator.add_bytes(&out[18..total]);
        let checksum = accumulator.finish();
        out[16..18].copy_from_slice(&checksum.to_be_bytes());
        Ok(total)
    }
}

fn build_tcp_bytes(header: &TcpHeader, payload: &[u8], out: &mut [u8]) -> Result<usize, NetError> {
    let total = TCP_HEADER_LEN
        .checked_add(payload.len())
        .ok_or(NetError::TooLarge)?;
    if total > u16::MAX as usize {
        return Err(NetError::TooLarge);
    }
    if out.len() < total {
        return Err(NetError::BufferTooSmall);
    }
    out[0..2].copy_from_slice(&header.source_port.to_be_bytes());
    out[2..4].copy_from_slice(&header.destination_port.to_be_bytes());
    out[4..8].copy_from_slice(&header.sequence.to_be_bytes());
    out[8..12].copy_from_slice(&header.acknowledgment.to_be_bytes());
    out[12] = 5 << 4;
    out[13] = header.flags.bits();
    out[14..16].copy_from_slice(&header.window.to_be_bytes());
    out[16] = 0;
    out[17] = 0;
    out[18..20].copy_from_slice(&header.urgent_pointer.to_be_bytes());
    out[TCP_HEADER_LEN..total].copy_from_slice(payload);
    Ok(total)
}

/// Wrapping sequence comparison: true when `a` is before `b`.
pub const fn seq_lt(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) < 0
}

/// Wrapping sequence comparison: true when `a` is before or equal to `b`.
pub const fn seq_le(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) <= 0
}

/// TCP connection states.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TcpState {
    /// No connection.
    Closed,
    /// Waiting for an incoming SYN.
    Listen,
    /// Active open sent SYN.
    SynSent,
    /// Passive open received SYN and sent SYN+ACK.
    SynReceived,
    /// Data transfer state.
    Established,
    /// Active close sent FIN.
    FinWait1,
    /// FIN acknowledged, waiting for peer FIN.
    FinWait2,
    /// Peer closed and FIN acknowledged.
    CloseWait,
    /// Simultaneous close in progress.
    Closing,
    /// Peer close acknowledged and local FIN pending acknowledgment.
    LastAck,
    /// Waiting out TIME-WAIT before reuse.
    TimeWait,
    /// Reset state.
    Reset,
}

/// A bounded outgoing TCP transmission descriptor.
///
/// Call [`TcpConnection::payload`] to borrow the payload bytes for a
/// transmission produced by this connection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TcpTransmission {
    /// Control flags.
    pub flags: TcpFlags,
    /// Sequence number.
    pub seq: u32,
    /// Acknowledgment number.
    pub ack: u32,
    /// Advertised receive window.
    pub window: u16,
    /// Offset into the connection's send buffer.
    pub payload_offset: u16,
    /// Payload length in bytes.
    pub payload_len: u16,
    /// True when this retransmits previously sent bytes.
    pub retransmit: bool,
}

/// Result of processing one incoming segment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TcpAction {
    /// State after processing.
    pub state: TcpState,
    /// Optional reply to send.
    pub reply: Option<TcpTransmission>,
    /// Number of new payload bytes accepted into the receive buffer.
    pub received: usize,
    /// True when the peer sent a valid RST.
    pub reset: bool,
    /// True when a FIN was accepted in this segment.
    pub fin_received: bool,
}

/// A single bounded TCP connection.
#[derive(Clone)]
pub struct TcpConnection {
    state: TcpState,
    local_port: u16,
    remote_port: u16,
    iss: u32,
    snd_una: u32,
    snd_nxt: u32,
    snd_wnd: u16,
    rcv_nxt: u32,
    send_buf: [u8; MAX_TCP_BUFFER],
    send_len: usize,
    send_sent: usize,
    recv_buf: [u8; MAX_TCP_BUFFER],
    recv_len: usize,
    rto_ticks: u64,
    max_retries: u8,
    retries: u8,
    deadline: u64,
    time_wait_ticks: u64,
    time_wait_deadline: u64,
    fin_sequence: u32,
}

impl TcpConnection {
    /// Creates a connection in [`TcpState::Closed`].
    pub fn new(local_port: u16, remote_port: u16, initial_sequence: u32) -> Self {
        Self {
            state: TcpState::Closed,
            local_port,
            remote_port,
            iss: initial_sequence,
            snd_una: initial_sequence,
            snd_nxt: initial_sequence,
            snd_wnd: u16::MAX,
            rcv_nxt: 0,
            send_buf: [0; MAX_TCP_BUFFER],
            send_len: 0,
            send_sent: 0,
            recv_buf: [0; MAX_TCP_BUFFER],
            recv_len: 0,
            rto_ticks: DEFAULT_RTO_TICKS,
            max_retries: DEFAULT_MAX_RETRIES,
            retries: 0,
            deadline: 0,
            time_wait_ticks: DEFAULT_TIME_WAIT_TICKS,
            time_wait_deadline: 0,
            fin_sequence: 0,
        }
    }

    /// Creates a passive-open connection in [`TcpState::Listen`].
    pub fn listen(local_port: u16, remote_port: u16, initial_sequence: u32) -> Self {
        let mut connection = Self::new(local_port, remote_port, initial_sequence);
        connection.state = TcpState::Listen;
        connection
    }

    /// Sets retransmission timing. `max_retries` and `rto_ticks` must be non-zero.
    pub fn configure_timers(
        &mut self,
        rto_ticks: u64,
        max_retries: u8,
        time_wait_ticks: u64,
    ) -> Result<(), NetError> {
        if rto_ticks == 0 || max_retries == 0 || time_wait_ticks == 0 {
            return Err(NetError::Invalid);
        }
        self.rto_ticks = rto_ticks;
        self.max_retries = max_retries;
        self.time_wait_ticks = time_wait_ticks;
        Ok(())
    }

    /// Returns the current state.
    pub const fn state(&self) -> TcpState {
        self.state
    }

    /// Returns the local port.
    pub const fn local_port(&self) -> u16 {
        self.local_port
    }

    /// Returns the remote port.
    pub const fn remote_port(&self) -> u16 {
        self.remote_port
    }

    /// Returns the next expected receive sequence number.
    pub const fn receive_sequence(&self) -> u32 {
        self.rcv_nxt
    }

    /// Returns the oldest unacknowledged send sequence number.
    pub const fn send_una(&self) -> u32 {
        self.snd_una
    }

    /// Returns the next send sequence number.
    pub const fn send_next(&self) -> u32 {
        self.snd_nxt
    }

    /// Returns bytes accepted and not yet consumed from the receive buffer.
    pub fn received(&self) -> &[u8] {
        &self.recv_buf[..self.recv_len]
    }

    /// Consumes up to `count` received bytes from the front of the buffer.
    pub fn consume_received(&mut self, count: usize) -> usize {
        let consumed = count.min(self.recv_len);
        self.recv_buf.copy_within(consumed..self.recv_len, 0);
        self.recv_len -= consumed;
        consumed
    }

    /// Returns bytes currently queued for sending.
    pub fn queued_send(&self) -> &[u8] {
        &self.send_buf[..self.send_len]
    }

    /// Returns the payload slice for a transmission produced by this connection.
    pub fn payload(&self, transmission: &TcpTransmission) -> Option<&[u8]> {
        let start = usize::from(transmission.payload_offset);
        let end = start.checked_add(usize::from(transmission.payload_len))?;
        if end > self.send_len {
            return None;
        }
        Some(&self.send_buf[start..end])
    }

    /// Initiates an active open and returns the SYN transmission.
    pub fn connect(&mut self, tick: u64) -> Result<TcpTransmission, NetError> {
        if self.state != TcpState::Closed {
            return Err(NetError::State);
        }
        self.state = TcpState::SynSent;
        self.snd_una = self.iss;
        self.snd_nxt = self.iss.wrapping_add(1);
        self.retries = 0;
        self.deadline = tick.saturating_add(self.rto_ticks);
        Ok(TcpTransmission {
            flags: TcpFlags::SYN,
            seq: self.iss,
            ack: 0,
            window: self.receive_window(),
            payload_offset: 0,
            payload_len: 0,
            retransmit: false,
        })
    }

    /// Queues payload for sending. Returns the number of bytes queued.
    ///
    /// At least the first byte is accepted when there is space; partial copies
    /// are allowed. Returns `SendBufferFull` when no space remains.
    pub fn queue_send(&mut self, data: &[u8]) -> Result<usize, NetError> {
        if !matches!(self.state, TcpState::Established | TcpState::CloseWait) {
            return Err(NetError::State);
        }
        if data.is_empty() {
            return Ok(0);
        }
        let free = MAX_TCP_BUFFER - self.send_len;
        if free == 0 {
            return Err(NetError::SendBufferFull);
        }
        let count = data.len().min(free);
        self.send_buf[self.send_len..self.send_len + count].copy_from_slice(&data[..count]);
        self.send_len += count;
        Ok(count)
    }

    /// Builds the next new data segment that fits `max_payload` and the peer window.
    pub fn flush(
        &mut self,
        max_payload: usize,
        tick: u64,
    ) -> Result<Option<TcpTransmission>, NetError> {
        if !matches!(self.state, TcpState::Established | TcpState::CloseWait) {
            return Ok(None);
        }
        let unsent = self.send_len.saturating_sub(self.send_sent);
        let allowed = usize::from(self.snd_wnd).min(MAX_TCP_BUFFER);
        let count = unsent.min(max_payload).min(allowed);
        if count == 0 {
            return Ok(None);
        }
        let start = self.send_sent;
        let seq = self.snd_una.wrapping_add(start as u32);
        self.send_sent += count;
        self.snd_wnd = self.snd_wnd.saturating_sub(count as u16);
        self.snd_nxt = self.snd_una.wrapping_add(self.send_sent as u32);
        self.deadline = tick.saturating_add(self.rto_ticks);
        self.retries = 0;
        Ok(Some(TcpTransmission {
            flags: TcpFlags::ACK.union(TcpFlags::PSH),
            seq,
            ack: self.rcv_nxt,
            window: self.receive_window(),
            payload_offset: start as u16,
            payload_len: count as u16,
            retransmit: false,
        }))
    }

    /// Initiates a local close and returns the FIN transmission.
    pub fn close(&mut self, tick: u64) -> Result<TcpTransmission, NetError> {
        let next_state = match self.state {
            TcpState::Established => TcpState::FinWait1,
            TcpState::CloseWait => TcpState::LastAck,
            _ => return Err(NetError::State),
        };
        self.state = next_state;
        let fin_seq = self.snd_nxt;
        self.fin_sequence = fin_seq;
        self.snd_nxt = self.snd_nxt.wrapping_add(1);
        self.deadline = tick.saturating_add(self.rto_ticks);
        self.retries = 0;
        Ok(TcpTransmission {
            flags: TcpFlags::FIN.union(TcpFlags::ACK),
            seq: fin_seq,
            ack: self.rcv_nxt,
            window: self.receive_window(),
            payload_offset: 0,
            payload_len: 0,
            retransmit: false,
        })
    }

    /// Processes one parsed incoming segment.
    pub fn on_segment(
        &mut self,
        segment: &TcpSegment<'_>,
        tick: u64,
    ) -> Result<TcpAction, NetError> {
        let header = segment.header;
        if header.source_port != self.remote_port || header.destination_port != self.local_port {
            return Err(NetError::Invalid);
        }
        if matches!(self.state, TcpState::Closed | TcpState::Reset) {
            return Err(NetError::State);
        }
        if header.flags.contains(TcpFlags::RST) {
            if self.state == TcpState::SynSent
                && (header.flags.contains(TcpFlags::ACK) && header.acknowledgment != self.snd_nxt)
            {
                return Err(NetError::InvalidAck);
            }
            self.state = TcpState::Reset;
            self.deadline = 0;
            return Ok(TcpAction {
                state: self.state,
                reply: None,
                received: 0,
                reset: true,
                fin_received: false,
            });
        }

        match self.state {
            TcpState::Listen => self.handle_listen(segment, tick),
            TcpState::SynSent => self.handle_syn_sent(segment, tick),
            TcpState::SynReceived => self.handle_syn_received(segment, tick),
            TcpState::Established => self.handle_established(segment, tick),
            TcpState::FinWait1 | TcpState::FinWait2 | TcpState::Closing | TcpState::LastAck => {
                self.handle_closing(segment, tick)
            }
            TcpState::CloseWait => self.handle_close_wait(segment, tick),
            TcpState::TimeWait => {
                if header.flags.contains(TcpFlags::FIN) {
                    let reply = self.pure_ack();
                    return Ok(TcpAction {
                        state: self.state,
                        reply: Some(reply),
                        received: 0,
                        reset: false,
                        fin_received: false,
                    });
                }
                Ok(TcpAction {
                    state: self.state,
                    reply: None,
                    received: 0,
                    reset: false,
                    fin_received: false,
                })
            }
            TcpState::Closed | TcpState::Reset => Err(NetError::State),
        }
    }

    /// Checks retransmission and TIME-WAIT timers.
    ///
    /// Returns a retransmission when the timer expired and attempts remain.
    /// A closed or exhausted connection is moved to a terminal state.
    pub fn poll(&mut self, tick: u64) -> Option<TcpTransmission> {
        if self.state == TcpState::TimeWait {
            if tick >= self.time_wait_deadline {
                self.state = TcpState::Closed;
            }
            return None;
        }
        if self.deadline == 0 || tick < self.deadline {
            return None;
        }
        if self.retries >= self.max_retries {
            self.state = TcpState::Closed;
            self.deadline = 0;
            return None;
        }
        self.retries = self.retries.saturating_add(1);
        self.deadline = tick.saturating_add(self.rto_ticks);
        self.rto_ticks = self.rto_ticks.saturating_mul(2).min(60_000);

        let transmission = match self.state {
            TcpState::SynSent => TcpTransmission {
                flags: TcpFlags::SYN,
                seq: self.iss,
                ack: 0,
                window: self.receive_window(),
                payload_offset: 0,
                payload_len: 0,
                retransmit: true,
            },
            TcpState::SynReceived => TcpTransmission {
                flags: TcpFlags::SYN.union(TcpFlags::ACK),
                seq: self.iss,
                ack: self.rcv_nxt,
                window: self.receive_window(),
                payload_offset: 0,
                payload_len: 0,
                retransmit: true,
            },
            TcpState::Established | TcpState::CloseWait => {
                if self.send_sent > 0 {
                    TcpTransmission {
                        flags: TcpFlags::ACK.union(TcpFlags::PSH),
                        seq: self.snd_una,
                        ack: self.rcv_nxt,
                        window: self.receive_window(),
                        payload_offset: 0,
                        payload_len: self.send_sent as u16,
                        retransmit: true,
                    }
                } else {
                    self.pure_ack_retransmit()
                }
            }
            TcpState::FinWait1 | TcpState::LastAck | TcpState::Closing => TcpTransmission {
                flags: TcpFlags::FIN.union(TcpFlags::ACK),
                seq: self.fin_sequence,
                ack: self.rcv_nxt,
                window: self.receive_window(),
                payload_offset: 0,
                payload_len: 0,
                retransmit: true,
            },
            TcpState::FinWait2 => {
                if self.send_sent > 0 {
                    TcpTransmission {
                        flags: TcpFlags::ACK.union(TcpFlags::PSH),
                        seq: self.snd_una,
                        ack: self.rcv_nxt,
                        window: self.receive_window(),
                        payload_offset: 0,
                        payload_len: self.send_sent as u16,
                        retransmit: true,
                    }
                } else {
                    self.pure_ack_retransmit()
                }
            }
            TcpState::Listen | TcpState::TimeWait | TcpState::Closed | TcpState::Reset => {
                return None;
            }
        };
        Some(transmission)
    }

    fn pure_ack_retransmit(&self) -> TcpTransmission {
        TcpTransmission {
            flags: TcpFlags::ACK,
            seq: self.snd_nxt,
            ack: self.rcv_nxt,
            window: self.receive_window(),
            payload_offset: 0,
            payload_len: 0,
            retransmit: true,
        }
    }

    fn receive_window(&self) -> u16 {
        (MAX_TCP_BUFFER - self.recv_len) as u16
    }

    fn pure_ack(&self) -> TcpTransmission {
        TcpTransmission {
            flags: TcpFlags::ACK,
            seq: self.snd_nxt,
            ack: self.rcv_nxt,
            window: self.receive_window(),
            payload_offset: 0,
            payload_len: 0,
            retransmit: false,
        }
    }

    fn handle_listen(
        &mut self,
        segment: &TcpSegment<'_>,
        tick: u64,
    ) -> Result<TcpAction, NetError> {
        let header = segment.header;
        if !header.flags.contains(TcpFlags::SYN) || header.flags.contains(TcpFlags::ACK) {
            return Err(NetError::State);
        }
        if !segment.payload.is_empty() {
            return Err(NetError::Invalid);
        }
        self.rcv_nxt = header.sequence.wrapping_add(1);
        self.snd_wnd = header.window;
        self.state = TcpState::SynReceived;
        self.snd_una = self.iss;
        self.snd_nxt = self.iss.wrapping_add(1);
        self.retries = 0;
        self.deadline = tick.saturating_add(self.rto_ticks);
        Ok(TcpAction {
            state: self.state,
            reply: Some(TcpTransmission {
                flags: TcpFlags::SYN.union(TcpFlags::ACK),
                seq: self.iss,
                ack: self.rcv_nxt,
                window: self.receive_window(),
                payload_offset: 0,
                payload_len: 0,
                retransmit: false,
            }),
            received: 0,
            reset: false,
            fin_received: false,
        })
    }

    fn handle_syn_sent(
        &mut self,
        segment: &TcpSegment<'_>,
        _tick: u64,
    ) -> Result<TcpAction, NetError> {
        let header = segment.header;
        if !header.flags.contains(TcpFlags::SYN) || !header.flags.contains(TcpFlags::ACK) {
            return Err(NetError::Invalid);
        }
        if header.acknowledgment != self.snd_nxt {
            return Err(NetError::InvalidAck);
        }
        self.rcv_nxt = header.sequence.wrapping_add(1);
        self.snd_wnd = header.window;
        self.snd_una = self.snd_nxt;
        self.state = TcpState::Established;
        self.deadline = 0;
        self.retries = 0;
        let reply = self.pure_ack();
        Ok(TcpAction {
            state: self.state,
            reply: Some(reply),
            received: 0,
            reset: false,
            fin_received: false,
        })
    }

    fn handle_syn_received(
        &mut self,
        segment: &TcpSegment<'_>,
        _tick: u64,
    ) -> Result<TcpAction, NetError> {
        let header = segment.header;
        if !header.flags.contains(TcpFlags::ACK) {
            return Err(NetError::Invalid);
        }
        if header.acknowledgment != self.snd_nxt {
            return Err(NetError::InvalidAck);
        }
        if !segment.payload.is_empty() || header.flags.contains(TcpFlags::FIN) {
            return Err(NetError::Invalid);
        }
        self.snd_una = self.snd_nxt;
        self.snd_wnd = header.window;
        self.state = TcpState::Established;
        self.deadline = 0;
        self.retries = 0;
        Ok(TcpAction {
            state: self.state,
            reply: None,
            received: 0,
            reset: false,
            fin_received: false,
        })
    }

    fn acknowledge(&mut self, acknowledgment: u32) -> Result<(), NetError> {
        if seq_lt(self.snd_una, acknowledgment) {
            if seq_lt(self.snd_nxt, acknowledgment) {
                return Err(NetError::InvalidAck);
            }
            let acked = acknowledgment.wrapping_sub(self.snd_una) as usize;
            let data_acked = acked.min(self.send_sent);
            if data_acked > 0 {
                let remaining = self.send_len - data_acked;
                self.send_buf.copy_within(data_acked..self.send_len, 0);
                self.send_len = remaining;
                self.send_sent -= data_acked;
                self.snd_una = acknowledgment;
                self.retries = 0;
            }
        }
        Ok(())
    }

    fn handle_established(
        &mut self,
        segment: &TcpSegment<'_>,
        tick: u64,
    ) -> Result<TcpAction, NetError> {
        let header = segment.header;
        if !header.flags.contains(TcpFlags::ACK) {
            return Err(NetError::Invalid);
        }
        self.acknowledge(header.acknowledgment)?;
        if self.send_sent == 0 {
            self.deadline = 0;
        }
        self.snd_wnd = header.window;

        let payload_len = segment.payload.len() as u32;
        let segment_end = header
            .sequence
            .wrapping_add(payload_len)
            .wrapping_add(u32::from(header.flags.contains(TcpFlags::FIN)));
        if seq_lt(header.sequence, self.rcv_nxt) {
            if seq_le(segment_end, self.rcv_nxt) {
                return Ok(TcpAction {
                    state: self.state,
                    reply: Some(self.pure_ack()),
                    received: 0,
                    reset: false,
                    fin_received: false,
                });
            }
            return Err(NetError::OutOfOrder);
        }
        if header.sequence != self.rcv_nxt {
            return Err(NetError::OutOfOrder);
        }

        let mut received = 0usize;
        if !segment.payload.is_empty() {
            let free = MAX_TCP_BUFFER - self.recv_len;
            if segment.payload.len() > free {
                return Err(NetError::ReceiveBufferFull);
            }
            self.recv_buf[self.recv_len..self.recv_len + segment.payload.len()]
                .copy_from_slice(segment.payload);
            self.recv_len += segment.payload.len();
            received = segment.payload.len();
            self.rcv_nxt = self.rcv_nxt.wrapping_add(payload_len);
        }

        let mut fin_received = false;
        if header.flags.contains(TcpFlags::FIN) {
            self.rcv_nxt = self.rcv_nxt.wrapping_add(1);
            self.state = TcpState::CloseWait;
            fin_received = true;
        }

        let reply = if received > 0 || fin_received {
            let reply = self.pure_ack();
            if received > 0 {
                self.deadline = tick.saturating_add(self.rto_ticks);
            }
            Some(reply)
        } else {
            None
        };
        Ok(TcpAction {
            state: self.state,
            reply,
            received,
            reset: false,
            fin_received,
        })
    }

    fn handle_close_wait(
        &mut self,
        segment: &TcpSegment<'_>,
        _tick: u64,
    ) -> Result<TcpAction, NetError> {
        let header = segment.header;
        if !header.flags.contains(TcpFlags::ACK) {
            return Err(NetError::Invalid);
        }
        if header.sequence != self.rcv_nxt {
            return Err(NetError::OutOfOrder);
        }
        if !segment.payload.is_empty() {
            return Err(NetError::Invalid);
        }
        let reply = if header.flags.contains(TcpFlags::FIN) {
            self.rcv_nxt = self.rcv_nxt.wrapping_add(1);
            Some(self.pure_ack())
        } else {
            None
        };
        Ok(TcpAction {
            state: self.state,
            reply,
            received: 0,
            reset: false,
            fin_received: header.flags.contains(TcpFlags::FIN),
        })
    }

    fn handle_closing(
        &mut self,
        segment: &TcpSegment<'_>,
        tick: u64,
    ) -> Result<TcpAction, NetError> {
        let header = segment.header;
        if !header.flags.contains(TcpFlags::ACK) {
            return Err(NetError::Invalid);
        }
        if self.state == TcpState::FinWait1 && header.flags.contains(TcpFlags::FIN) {
            if header.sequence != self.rcv_nxt {
                return Err(NetError::OutOfOrder);
            }
            if !segment.payload.is_empty() {
                return Err(NetError::Invalid);
            }
            self.rcv_nxt = self.rcv_nxt.wrapping_add(1);
            if header.acknowledgment == self.snd_nxt {
                self.state = TcpState::TimeWait;
                self.time_wait_deadline = tick.saturating_add(self.time_wait_ticks);
            } else {
                self.state = TcpState::Closing;
            }
            return Ok(TcpAction {
                state: self.state,
                reply: Some(self.pure_ack()),
                received: 0,
                reset: false,
                fin_received: true,
            });
        }
        if self.state == TcpState::FinWait2 && header.flags.contains(TcpFlags::FIN) {
            if header.sequence != self.rcv_nxt {
                return Err(NetError::OutOfOrder);
            }
            if !segment.payload.is_empty() {
                return Err(NetError::Invalid);
            }
            self.rcv_nxt = self.rcv_nxt.wrapping_add(1);
            self.state = TcpState::TimeWait;
            self.time_wait_deadline = tick.saturating_add(self.time_wait_ticks);
            return Ok(TcpAction {
                state: self.state,
                reply: Some(self.pure_ack()),
                received: 0,
                reset: false,
                fin_received: true,
            });
        }
        if header.acknowledgment != self.snd_nxt {
            return Err(NetError::InvalidAck);
        }
        match self.state {
            TcpState::FinWait1 => {
                self.state = TcpState::FinWait2;
                self.deadline = 0;
            }
            TcpState::Closing => {
                self.state = TcpState::TimeWait;
                self.deadline = 0;
                self.time_wait_deadline = tick.saturating_add(self.time_wait_ticks);
            }
            TcpState::LastAck => {
                self.state = TcpState::Closed;
                self.deadline = 0;
            }
            _ => {}
        }
        Ok(TcpAction {
            state: self.state,
            reply: None,
            received: 0,
            reset: false,
            fin_received: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(flags: TcpFlags, seq: u32, ack: u32, window: u16) -> TcpHeader {
        TcpHeader {
            source_port: 40000,
            destination_port: 80,
            sequence: seq,
            acknowledgment: ack,
            data_offset: 5,
            flags,
            window,
            checksum: 0,
            urgent_pointer: 0,
        }
    }

    fn segment_bytes(header: &TcpHeader, payload: &[u8]) -> ([u8; 128], usize) {
        let mut bytes = [0u8; 128];
        let len = build_tcp_bytes(header, payload, &mut bytes).unwrap();
        (bytes, len)
    }

    #[test]
    fn segment_build_parse_and_checksum() {
        let source = Ipv4Addr::new([10, 0, 0, 1]);
        let destination = Ipv4Addr::new([10, 0, 0, 2]);
        let mut header = header(TcpFlags::ACK.union(TcpFlags::PSH), 100, 200, 512);
        header.checksum = 0;
        let mut bytes = [0u8; 128];
        let len = TcpSegment::build_ipv4(source, destination, &header, b"abc", &mut bytes).unwrap();
        assert_eq!(len, 23);
        let parsed = TcpSegment::parse(&bytes[..len]).unwrap();
        assert_eq!(parsed.header.source_port, 40000);
        assert_eq!(parsed.header.destination_port, 80);
        assert_eq!(parsed.header.sequence, 100);
        assert_eq!(parsed.header.acknowledgment, 200);
        assert_eq!(parsed.header.flags, TcpFlags::ACK.union(TcpFlags::PSH));
        assert_eq!(parsed.header.window, 512);
        assert_eq!(parsed.payload, b"abc");
        assert!(parsed.verify_ipv4_checksum(source, destination));
        assert!(!parsed.verify_ipv4_checksum(Ipv4Addr::new([10, 0, 0, 9]), destination));
        assert_eq!(TcpSegment::parse(&bytes[..19]), Err(NetError::Truncated));
    }

    #[test]
    fn segment_ipv6_checksum_round_trip() {
        let source = Ipv6Addr::parse("fe80::1").unwrap();
        let destination = Ipv6Addr::parse("fe80::2").unwrap();
        let header = header(TcpFlags::SYN, 1, 0, 1024);
        let mut bytes = [0u8; 128];
        let len = TcpSegment::build_ipv6(source, destination, &header, &[], &mut bytes).unwrap();
        let parsed = TcpSegment::parse(&bytes[..len]).unwrap();
        assert!(parsed.verify_ipv6_checksum(source, destination));
        assert!(!parsed.verify_ipv6_checksum(Ipv6Addr::parse("fe80::9").unwrap(), destination));
    }

    #[test]
    fn parse_rejects_bad_offset_and_flags() {
        let mut bytes = [0u8; 20];
        bytes[12] = 4 << 4;
        assert_eq!(TcpSegment::parse(&bytes), Err(NetError::Truncated));
        let mut bytes = [0u8; 20];
        bytes[12] = 6 << 4;
        assert_eq!(TcpSegment::parse(&bytes), Err(NetError::Truncated));
        let mut bytes = [0u8; 20];
        bytes[12] = (5 << 4) | 1;
        assert_eq!(TcpSegment::parse(&bytes), Err(NetError::Invalid));
    }

    #[test]
    fn sequence_comparison_wraps() {
        assert!(seq_lt(0, 1));
        assert!(seq_lt(0xffff_ffff, 0));
        assert!(seq_le(5, 5));
        assert!(!seq_le(6, 5));
        assert!(seq_lt(0xffff_fffe, 1));
        assert!(!seq_lt(1, 0xffff_fffe));
    }

    #[test]
    fn passive_handshake_data_and_receive_consume() {
        let mut connection = TcpConnection::listen(80, 40000, 5000);
        let syn_bytes = segment_bytes(&header(TcpFlags::SYN, 100, 0, 256), &[]);
        let syn = TcpSegment::parse(&syn_bytes.0[..syn_bytes.1]).unwrap();
        let action = connection.on_segment(&syn, 10).unwrap();
        assert_eq!(action.state, TcpState::SynReceived);
        let reply = action.reply.unwrap();
        assert_eq!(reply.flags, TcpFlags::SYN.union(TcpFlags::ACK));
        assert_eq!(reply.seq, 5000);
        assert_eq!(reply.ack, 101);

        let ack_bytes = segment_bytes(&header(TcpFlags::ACK, 101, 5001, 1024), &[]);
        let ack = TcpSegment::parse(&ack_bytes.0[..ack_bytes.1]).unwrap();
        let action = connection.on_segment(&ack, 20).unwrap();
        assert_eq!(action.state, TcpState::Established);
        assert!(action.reply.is_none());
        assert_eq!(connection.send_una(), 5001);

        let data_bytes = segment_bytes(
            &header(TcpFlags::ACK.union(TcpFlags::PSH), 101, 5001, 1024),
            b"hello",
        );
        let data = TcpSegment::parse(&data_bytes.0[..data_bytes.1]).unwrap();
        let action = connection.on_segment(&data, 30).unwrap();
        assert_eq!(action.received, 5);
        assert_eq!(connection.received(), b"hello");
        let reply = action.reply.unwrap();
        assert_eq!(reply.ack, 106);
        assert_eq!(reply.flags, TcpFlags::ACK);
        assert_eq!(connection.consume_received(2), 2);
        assert_eq!(connection.received(), b"llo");
        assert_eq!(connection.consume_received(99), 3);
        assert!(connection.received().is_empty());
    }

    #[test]
    fn active_handshake_and_send_with_acknowledgement() {
        let mut connection = TcpConnection::new(80, 40000, 1000);
        let syn = connection.connect(0).unwrap();
        assert_eq!(syn.flags, TcpFlags::SYN);
        assert_eq!(syn.seq, 1000);
        assert_eq!(connection.state(), TcpState::SynSent);

        let synack_bytes = segment_bytes(
            &header(TcpFlags::SYN.union(TcpFlags::ACK), 9000, 1001, 512),
            &[],
        );
        let synack = TcpSegment::parse(&synack_bytes.0[..synack_bytes.1]).unwrap();
        let action = connection.on_segment(&synack, 10).unwrap();
        assert_eq!(action.state, TcpState::Established);
        assert_eq!(action.reply.unwrap().flags, TcpFlags::ACK);
        assert_eq!(connection.receive_sequence(), 9001);

        assert_eq!(connection.queue_send(b"abcdef").unwrap(), 6);
        let first = connection.flush(4, 20).unwrap().unwrap();
        assert_eq!(first.seq, 1001);
        assert_eq!(first.payload_len, 4);
        assert_eq!(connection.payload(&first), Some(&b"abcd"[..]));
        assert_eq!(first.ack, 9001);
        assert_eq!(connection.send_next(), 1005);
        let second = connection.flush(4, 25).unwrap().unwrap();
        assert_eq!(second.seq, 1005);
        assert_eq!(connection.payload(&second), Some(&b"ef"[..]));

        let ack_bytes = segment_bytes(&header(TcpFlags::ACK, 9001, 1005, 512), &[]);
        let ack = TcpSegment::parse(&ack_bytes.0[..ack_bytes.1]).unwrap();
        let action = connection.on_segment(&ack, 30).unwrap();
        assert_eq!(action.state, TcpState::Established);
        assert_eq!(connection.send_una(), 1005);
        assert_eq!(connection.queued_send(), b"ef");

        let ack2_bytes = segment_bytes(&header(TcpFlags::ACK, 9001, 1007, 512), &[]);
        let ack2 = TcpSegment::parse(&ack2_bytes.0[..ack2_bytes.1]).unwrap();
        connection.on_segment(&ack2, 40).unwrap();
        assert_eq!(connection.send_una(), 1007);
        assert!(connection.queued_send().is_empty());
    }

    #[test]
    fn queue_send_is_bounded_and_window_limits_flush() {
        let mut connection = TcpConnection::new(1, 2, 100);
        connection.state = TcpState::Established;
        connection.snd_una = 101;
        connection.snd_nxt = 101;
        connection.snd_wnd = 2;
        let data = [7u8; MAX_TCP_BUFFER + 10];
        assert_eq!(connection.queue_send(&data).unwrap(), MAX_TCP_BUFFER);
        assert_eq!(connection.queue_send(&data), Err(NetError::SendBufferFull));
        let tx = connection.flush(100, 0).unwrap().unwrap();
        assert_eq!(tx.payload_len, 2);
        assert!(connection.flush(100, 1).unwrap().is_none());
    }

    #[test]
    fn retransmission_backoff_and_exhaustion() {
        let mut connection = TcpConnection::new(80, 40000, 100);
        connection.configure_timers(10, 2, 100).unwrap();
        let syn = connection.connect(0).unwrap();
        assert_eq!(syn.seq, 100);
        assert!(connection.poll(9).is_none());
        let retry = connection.poll(10).unwrap();
        assert!(retry.retransmit);
        assert_eq!(retry.flags, TcpFlags::SYN);
        assert!(connection.poll(19).is_none());
        let retry2 = connection.poll(20).unwrap();
        assert!(retry2.retransmit);
        assert!(connection.poll(60).is_none());
        assert_eq!(connection.state(), TcpState::Closed);
    }

    #[test]
    fn out_of_order_is_rejected_and_duplicate_is_acked() {
        let mut connection = TcpConnection::new(80, 40000, 500);
        connection.state = TcpState::Established;
        connection.snd_una = 501;
        connection.snd_nxt = 501;
        connection.rcv_nxt = 1000;
        let out_of_order_bytes = segment_bytes(&header(TcpFlags::ACK, 1010, 501, 512), b"gap");
        let out_of_order =
            TcpSegment::parse(&out_of_order_bytes.0[..out_of_order_bytes.1]).unwrap();
        assert_eq!(
            connection.on_segment(&out_of_order, 0),
            Err(NetError::OutOfOrder)
        );
        let first_bytes = segment_bytes(&header(TcpFlags::ACK, 1000, 501, 512), b"abc");
        let first = TcpSegment::parse(&first_bytes.0[..first_bytes.1]).unwrap();
        connection.on_segment(&first, 1).unwrap();
        let duplicate_bytes = segment_bytes(&header(TcpFlags::ACK, 1000, 501, 512), b"abc");
        let duplicate = TcpSegment::parse(&duplicate_bytes.0[..duplicate_bytes.1]).unwrap();
        let action = connection.on_segment(&duplicate, 2).unwrap();
        assert_eq!(action.received, 0);
        assert_eq!(action.reply.unwrap().ack, 1003);
    }

    #[test]
    fn invalid_ack_and_receive_overflow_fail_closed() {
        let mut connection = TcpConnection::new(80, 40000, 500);
        connection.state = TcpState::Established;
        connection.snd_una = 501;
        connection.snd_nxt = 501;
        connection.rcv_nxt = 1000;
        let bad_ack_bytes = segment_bytes(&header(TcpFlags::ACK, 1000, 999, 512), &[]);
        let bad_ack = TcpSegment::parse(&bad_ack_bytes.0[..bad_ack_bytes.1]).unwrap();
        assert_eq!(
            connection.on_segment(&bad_ack, 0),
            Err(NetError::InvalidAck)
        );
        connection.recv_len = MAX_TCP_BUFFER;
        let overflow_bytes = segment_bytes(&header(TcpFlags::ACK, 1000, 501, 512), b"x");
        let overflow = TcpSegment::parse(&overflow_bytes.0[..overflow_bytes.1]).unwrap();
        assert_eq!(
            connection.on_segment(&overflow, 1),
            Err(NetError::ReceiveBufferFull)
        );
    }

    #[test]
    fn reset_moves_to_reset_state() {
        let mut connection = TcpConnection::new(80, 40000, 500);
        connection.state = TcpState::Established;
        connection.snd_una = 501;
        connection.snd_nxt = 501;
        connection.rcv_nxt = 1000;
        let reset_bytes = segment_bytes(&header(TcpFlags::RST, 1000, 501, 0), &[]);
        let reset = TcpSegment::parse(&reset_bytes.0[..reset_bytes.1]).unwrap();
        let action = connection.on_segment(&reset, 1).unwrap();
        assert!(action.reset);
        assert_eq!(action.state, TcpState::Reset);
        assert!(connection.on_segment(&reset, 2).is_err());
    }

    #[test]
    fn passive_close_remote_then_local_last_ack() {
        let mut connection = TcpConnection::listen(80, 40000, 700);
        connection.state = TcpState::Established;
        connection.snd_una = 701;
        connection.snd_nxt = 701;
        connection.rcv_nxt = 100;
        let fin_bytes = segment_bytes(
            &header(TcpFlags::FIN.union(TcpFlags::ACK), 100, 701, 512),
            &[],
        );
        let fin = TcpSegment::parse(&fin_bytes.0[..fin_bytes.1]).unwrap();
        let action = connection.on_segment(&fin, 10).unwrap();
        assert_eq!(action.state, TcpState::CloseWait);
        assert_eq!(action.reply.unwrap().ack, 101);
        assert_eq!(connection.receive_sequence(), 101);

        let fin_tx = connection.close(20).unwrap();
        assert_eq!(fin_tx.flags, TcpFlags::FIN.union(TcpFlags::ACK));
        assert_eq!(fin_tx.seq, 701);
        assert_eq!(connection.state(), TcpState::LastAck);
        assert_eq!(connection.send_next(), 702);
        let ack_bytes = segment_bytes(&header(TcpFlags::ACK, 101, 702, 512), &[]);
        let ack = TcpSegment::parse(&ack_bytes.0[..ack_bytes.1]).unwrap();
        let action = connection.on_segment(&ack, 30).unwrap();
        assert_eq!(action.state, TcpState::Closed);
    }

    #[test]
    fn active_close_time_wait_and_expiry() {
        let mut connection = TcpConnection::new(80, 40000, 700);
        connection.configure_timers(10, 3, 100).unwrap();
        connection.state = TcpState::Established;
        connection.snd_una = 701;
        connection.snd_nxt = 701;
        connection.rcv_nxt = 100;
        let fin_tx = connection.close(0).unwrap();
        assert_eq!(fin_tx.seq, 701);
        assert_eq!(connection.state(), TcpState::FinWait1);

        let ack_bytes = segment_bytes(&header(TcpFlags::ACK, 100, 702, 512), &[]);
        let ack = TcpSegment::parse(&ack_bytes.0[..ack_bytes.1]).unwrap();
        let action = connection.on_segment(&ack, 5).unwrap();
        assert_eq!(action.state, TcpState::FinWait2);

        let fin_bytes = segment_bytes(
            &header(TcpFlags::FIN.union(TcpFlags::ACK), 100, 702, 512),
            &[],
        );
        let fin = TcpSegment::parse(&fin_bytes.0[..fin_bytes.1]).unwrap();
        let action = connection.on_segment(&fin, 6).unwrap();
        assert_eq!(action.state, TcpState::TimeWait);
        assert_eq!(action.reply.unwrap().ack, 101);
        assert!(connection.poll(106).is_none());
        assert_eq!(connection.state(), TcpState::Closed);
    }

    #[test]
    fn simultaneous_close_reaches_time_wait() {
        let mut connection = TcpConnection::new(80, 40000, 700);
        connection.state = TcpState::FinWait1;
        connection.snd_una = 701;
        connection.snd_nxt = 702;
        connection.rcv_nxt = 100;
        connection.fin_sequence = 701;
        let fin_bytes = segment_bytes(
            &header(TcpFlags::FIN.union(TcpFlags::ACK), 100, 701, 512),
            &[],
        );
        let fin = TcpSegment::parse(&fin_bytes.0[..fin_bytes.1]).unwrap();
        let action = connection.on_segment(&fin, 0).unwrap();
        assert_eq!(action.state, TcpState::Closing);
        let ack_bytes = segment_bytes(&header(TcpFlags::ACK, 101, 702, 512), &[]);
        let ack = TcpSegment::parse(&ack_bytes.0[..ack_bytes.1]).unwrap();
        let action = connection.on_segment(&ack, 10).unwrap();
        assert_eq!(action.state, TcpState::TimeWait);
    }

    #[test]
    fn retransmits_unacknowledged_data_after_timeout() {
        let mut connection = TcpConnection::new(80, 40000, 500);
        connection.configure_timers(10, 3, 100).unwrap();
        connection.state = TcpState::Established;
        connection.snd_una = 501;
        connection.snd_nxt = 501;
        connection.rcv_nxt = 100;
        connection.queue_send(b"data").unwrap();
        let tx = connection.flush(16, 0).unwrap().unwrap();
        assert_eq!(tx.payload_len, 4);
        assert!(connection.poll(9).is_none());
        let retry = connection.poll(10).unwrap();
        assert!(retry.retransmit);
        assert_eq!(retry.seq, 501);
        assert_eq!(retry.payload_len, 4);
        assert_eq!(connection.payload(&retry), Some(&b"data"[..]));
    }
}
