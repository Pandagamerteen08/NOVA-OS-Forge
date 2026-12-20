//! Trusted ring-3 wired network service.
//!
//! This freestanding program owns the kernel-granted `NetworkDevice` handle
//! (slot 1, raw handle `0x0001_0001`) and serves control requests on its
//! receive endpoint (slot 2, `0x0001_0002`). It uses the bounded ABI calls
//! 40-42 (net info, transmit, receive) and the existing host-tested
//! `nova-networking` protocol crate to demonstrate real Ethernet frames:
//! DHCPv4, ARP, ICMPv4 echo, UDP echo and a TCP echo exchange against the
//! QEMU user-network gateway. Absence or failure of a NIC is reported and is
//! never fatal. All parsing is bounded; malformed frames are dropped.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::size_of;
use core::panic::PanicInfo;
use core::slice;

use nova_networking::{
    DNS_TYPE_A, DnsMessage, DnsName, DnsRecordData, Ipv4Addr, MacAddr,
    arp::{ARP_PACKET_LEN, ArpCache, ArpPacket},
    dhcp::{DHCP_MIN_MESSAGE_LEN, DhcpClient, DhcpEvent, DhcpLease},
    dns::build_query,
    ethernet::{ETHERNET_HEADER_LEN, EtherType, EthernetFrame},
    ipv4::{
        IPV4_FLAG_DONT_FRAGMENT, IPV4_PROTOCOL_ICMP, IPV4_PROTOCOL_TCP, IPV4_PROTOCOL_UDP,
        Icmpv4Echo, Icmpv4EchoKind, Ipv4Packet, UdpDatagram,
    },
    tcp::{TcpConnection, TcpHeader, TcpSegment, TcpState, TcpTransmission},
};
use nova_syscall::{
    ABI_RECORD_VERSION, IpcReceiveRequest, IpcReceiveResponse, IpcReplyRequest, IpcReplyResponse,
    MAX_IPC_PAYLOAD_BYTES, RecordHeader, ResponseHeader, STATUS_END_OF_FILE,
    STATUS_INVALID_ARGUMENT, STATUS_OK, STATUS_TIMEOUT, SYS_EXIT, SYS_IPC_RECEIVE, SYS_IPC_REPLY,
    SYS_UPTIME_INFO, SYS_WRITE, SYS_YIELD, UPTIME_INFO_BYTES, UptimeInfo, is_error,
};

const NET_DEVICE_HANDLE: u64 = 0x0001_0001;
const ENDPOINT_HANDLE: u64 = 0x0001_0002;

// Additive ABI calls 40-42 (documented in the Wave 2 integration spec).
const SYS_NET_INFO: u64 = 40;
const SYS_NET_TX: u64 = 41;
const SYS_NET_RX: u64 = 42;

const MAX_FRAME_BYTES: usize = 2048;
const CTRL_MAGIC: u32 = 0x4156_4F4E; // "NOVA" in little-endian memory order.
const CTRL_VERSION: u32 = 1;
const CTRL_OP_STATUS: u32 = 1;
const CTRL_OP_STOP: u32 = 2;

const DHCP_CLIENT_PORT: u16 = 68;
const DHCP_SERVER_PORT: u16 = 67;
const UDP_TEST_PORT: u16 = 4445;
const UDP_LOCAL_PORT: u16 = 49152;
const TCP_TEST_PORT: u16 = 4444;
const TCP_LOCAL_PORT: u16 = 49153;
const DNS_TEST_PORT: u16 = 53;
const DNS_LOCAL_PORT: u16 = 49154;
const DNS_TEST_NAME: &str = "example.com";

#[repr(C)]
#[derive(Clone, Copy)]
struct NetInfoRequest {
    header: RecordHeader,
    device_handle: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NetInfoResponse {
    header: ResponseHeader,
    ready: u32,
    link_up: u32,
    driver: u32,
    mtu: u32,
    mac: [u8; 6],
    reserved: u16,
    rx_frames: u64,
    tx_frames: u64,
    dropped_rx: u64,
    dropped_tx: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NetTxRequest {
    header: RecordHeader,
    device_handle: u64,
    frame_ptr: u64,
    frame_len: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NetTxResponse {
    header: ResponseHeader,
    queued: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NetRxRequest {
    header: RecordHeader,
    device_handle: u64,
    buffer_ptr: u64,
    capacity: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NetRxResponse {
    header: ResponseHeader,
    frame_len: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ControlRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    arg: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ControlReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    value: u32,
    extra: [u32; 4],
}

static mut RX_BUFFER: [u8; MAX_FRAME_BYTES] = [0; MAX_FRAME_BYTES];
static mut CTRL_BUFFER: [u8; 512] = [0; 512];

#[inline]
unsafe fn syscall4(number: u64, a: u64, b: u64, c: u64, d: u64) -> u64 {
    let result: u64;
    // Safety: the kernel syscall gate preserves callee-saved registers and
    // every caller-saved register is declared as an output.
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            inlateout("rdi") a => _,
            inlateout("rsi") b => _,
            inlateout("rdx") c => _,
            inlateout("r10") d => _,
            lateout("rcx") _,
            lateout("r8") _,
            lateout("r9") _,
            lateout("r11") _,
            options(nostack),
        );
    }
    result
}

/// Safety: only used for `repr(C)` plain-data ABI records.
fn zeroed<T>() -> T {
    unsafe { core::mem::zeroed() }
}

fn read_unaligned<T: Copy>(bytes: &[u8]) -> Option<T> {
    if bytes.len() != size_of::<T>() {
        return None;
    }
    // Safety: the exact length was checked and every caller passes plain data.
    Some(unsafe { core::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

fn write_bytes(bytes: &[u8]) {
    let mut offset = 0usize;
    while offset < bytes.len() {
        let length = (bytes.len() - offset).min(256);
        let pointer = unsafe { bytes.as_ptr().add(offset) } as u64;
        let result = unsafe { syscall4(SYS_WRITE, pointer, length as u64, 0, 0) };
        if is_error(result) {
            return;
        }
        offset += length;
    }
}

fn log_text(text: &str) {
    write_bytes(text.as_bytes());
}

fn exit_process(code: u64) -> ! {
    let _ = unsafe { syscall4(SYS_EXIT, code, 0, 0, 0) };
    loop {
        unsafe {
            asm!("pause", options(nomem, nostack));
        }
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[NET] PANIC: network service aborted\n");
    exit_process(71)
}

fn yield_now() {
    let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
}

/// Small bounded line builder so status markers are emitted atomically.
struct Line {
    buf: [u8; 192],
    len: usize,
}

impl Line {
    fn new() -> Self {
        Self {
            buf: [0; 192],
            len: 0,
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        let room = self.buf.len().saturating_sub(self.len);
        let count = bytes.len().min(room);
        self.buf[self.len..self.len + count].copy_from_slice(&bytes[..count]);
        self.len += count;
    }

    fn num(&mut self, mut value: u64) {
        let mut digits = [0u8; 20];
        let mut start = digits.len();
        if value == 0 {
            start -= 1;
            digits[start] = b'0';
        } else {
            while value > 0 {
                start -= 1;
                digits[start] = b'0' + (value % 10) as u8;
                value /= 10;
            }
        }
        self.push(&digits[start..]);
    }

    fn ip(&mut self, address: Ipv4Addr) {
        let octets = address.octets();
        for (index, octet) in octets.iter().enumerate() {
            if index > 0 {
                self.push(b".");
            }
            self.num(u64::from(*octet));
        }
    }

    fn mac(&mut self, address: MacAddr) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let octets = address.octets();
        for (index, octet) in octets.iter().enumerate() {
            if index > 0 {
                self.push(b":");
            }
            self.push(&[HEX[(octet >> 4) as usize]]);
            self.push(&[HEX[(octet & 0x0f) as usize]]);
        }
    }

    fn finish(&self) {
        write_bytes(&self.buf[..self.len]);
    }
}

fn log_unavailable() {
    log_text("[NET] Unavailable (no supported NIC)\n");
}

fn now_ms() -> Option<u64> {
    let mut uptime: UptimeInfo = zeroed();
    let result = unsafe {
        syscall4(
            SYS_UPTIME_INFO,
            (&mut uptime as *mut UptimeInfo) as u64,
            UPTIME_INFO_BYTES,
            0,
            0,
        )
    };
    if is_error(result) || result != 0 || uptime.available == 0 {
        return None;
    }
    Some(
        uptime
            .seconds
            .saturating_mul(1000)
            .saturating_add(u64::from(uptime.subsecond_millis)),
    )
}

struct Deadline {
    start: Option<u64>,
    limit_ms: u64,
    spins: u32,
}

impl Deadline {
    fn new(limit_ms: u64) -> Self {
        Self {
            start: now_ms(),
            limit_ms,
            spins: 0,
        }
    }

    fn expired(&mut self) -> bool {
        if let Some(start) = self.start {
            if let Some(now) = now_ms() {
                return now.saturating_sub(start) >= self.limit_ms;
            }
        }
        self.spins = self.spins.saturating_add(1);
        self.spins > 500_000
    }
}

fn net_info() -> Option<NetInfoResponse> {
    let request = NetInfoRequest {
        header: RecordHeader::new(size_of::<NetInfoRequest>() as u32),
        device_handle: NET_DEVICE_HANDLE,
    };
    let mut response: NetInfoResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_NET_INFO,
            (&request as *const NetInfoRequest) as u64,
            size_of::<NetInfoRequest>() as u64,
            (&mut response as *mut NetInfoResponse) as u64,
            size_of::<NetInfoResponse>() as u64,
        )
    };
    if is_error(result)
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
    {
        return None;
    }
    Some(response)
}

fn tx_frame(frame: &[u8]) -> bool {
    if frame.is_empty() || frame.len() > MAX_FRAME_BYTES {
        return false;
    }
    let mut attempt = 0usize;
    while attempt < 16 {
        let request = NetTxRequest {
            header: RecordHeader::new(size_of::<NetTxRequest>() as u32),
            device_handle: NET_DEVICE_HANDLE,
            frame_ptr: frame.as_ptr() as u64,
            frame_len: frame.len() as u32,
            reserved: 0,
        };
        let mut response: NetTxResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_NET_TX,
                (&request as *const NetTxRequest) as u64,
                size_of::<NetTxRequest>() as u64,
                (&mut response as *mut NetTxResponse) as u64,
                size_of::<NetTxResponse>() as u64,
            )
        };
        if !is_error(result)
            && response.header.version == ABI_RECORD_VERSION
            && response.header.status == STATUS_OK
            && response.queued == 1
        {
            return true;
        }
        if !is_error(result)
            && response.header.status != STATUS_OK
            && response.header.status != STATUS_END_OF_FILE
            && !matches!(
                response.header.status,
                STATUS_TIMEOUT | STATUS_INVALID_ARGUMENT
            )
        {
            // A hard device error: no useful retry can succeed here.
            return false;
        }
        yield_now();
        attempt += 1;
    }
    false
}

fn poll_rx() -> Option<&'static [u8]> {
    let request = NetRxRequest {
        header: RecordHeader::new(size_of::<NetRxRequest>() as u32),
        device_handle: NET_DEVICE_HANDLE,
        buffer_ptr: core::ptr::addr_of_mut!(RX_BUFFER).cast::<u8>() as u64,
        capacity: MAX_FRAME_BYTES as u32,
        reserved: 0,
    };
    let mut response: NetRxResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_NET_RX,
            (&request as *const NetRxRequest) as u64,
            size_of::<NetRxRequest>() as u64,
            (&mut response as *mut NetRxResponse) as u64,
            size_of::<NetRxResponse>() as u64,
        )
    };
    if is_error(result) || response.header.version != ABI_RECORD_VERSION {
        return None;
    }
    if response.header.status == STATUS_END_OF_FILE {
        return None;
    }
    if response.header.status != STATUS_OK {
        return None;
    }
    let length = response.frame_len as usize;
    if length == 0 || length > MAX_FRAME_BYTES {
        return None;
    }
    // Safety: the kernel copied `length` bytes into the static RX buffer and
    // the single service task uses the slice only before the next RX call.
    Some(unsafe { slice::from_raw_parts(core::ptr::addr_of!(RX_BUFFER).cast::<u8>(), length) })
}

struct NetState {
    mac: MacAddr,
    ip: Ipv4Addr,
    gateway: Ipv4Addr,
    gateway_mac: MacAddr,
    arp: ArpCache,
    tx_id: u16,
    ready: bool,
    link_up: bool,
    driver: u32,
    mtu: u32,
    rx_frames: u64,
    tx_frames: u64,
}

impl NetState {
    fn new() -> Self {
        Self {
            mac: MacAddr::UNSPECIFIED,
            ip: Ipv4Addr::UNSPECIFIED,
            gateway: Ipv4Addr::new([10, 0, 2, 2]),
            gateway_mac: MacAddr::UNSPECIFIED,
            arp: ArpCache::new(),
            tx_id: 1,
            ready: false,
            link_up: false,
            driver: 0,
            mtu: 1500,
            rx_frames: 0,
            tx_frames: 0,
        }
    }

    fn next_id(&mut self) -> u16 {
        let value = self.tx_id;
        self.tx_id = self.tx_id.wrapping_add(1).max(1);
        value
    }
}

fn send_eth(
    state: &mut NetState,
    destination: MacAddr,
    ether_type: EtherType,
    payload: &[u8],
) -> bool {
    let mut frame = [0u8; MAX_FRAME_BYTES];
    let Ok(length) = EthernetFrame::build(destination, state.mac, ether_type, payload, &mut frame)
    else {
        return false;
    };
    // Pad small Ethernet frames to the minimum 60-byte payload without FCS.
    let send_length = length.max(60).min(frame.len());
    let queued = tx_frame(&frame[..send_length]);
    if queued {
        state.tx_frames = state.tx_frames.saturating_add(1);
    }
    queued
}

fn send_ipv4(
    state: &mut NetState,
    destination_mac: MacAddr,
    source: Ipv4Addr,
    destination: Ipv4Addr,
    protocol: u8,
    payload: &[u8],
) -> bool {
    let mut packet = [0u8; 1500];
    let identification = state.next_id();
    let Ok(length) = Ipv4Packet::build(
        0,
        identification,
        IPV4_FLAG_DONT_FRAGMENT,
        64,
        protocol,
        source,
        destination,
        payload,
        &mut packet,
    ) else {
        return false;
    };
    send_eth(state, destination_mac, EtherType::Ipv4, &packet[..length])
}

fn send_udp_frame(
    state: &mut NetState,
    destination_mac: MacAddr,
    source_ip: Ipv4Addr,
    destination_ip: Ipv4Addr,
    source_port: u16,
    destination_port: u16,
    payload: &[u8],
) -> bool {
    let mut udp = [0u8; 1500];
    let Ok(length) = UdpDatagram::build_ipv4(
        source_ip,
        destination_ip,
        source_port,
        destination_port,
        payload,
        &mut udp,
    ) else {
        return false;
    };
    send_ipv4(
        state,
        destination_mac,
        source_ip,
        destination_ip,
        IPV4_PROTOCOL_UDP,
        &udp[..length],
    )
}

fn valid_ethernet_for_us<'a>(state: &NetState, frame: &'a [u8]) -> Option<EthernetFrame<'a>> {
    if frame.len() < ETHERNET_HEADER_LEN {
        return None;
    }
    let parsed = EthernetFrame::parse(frame).ok()?;
    if parsed.destination != state.mac && !parsed.destination.is_broadcast() {
        return None;
    }
    Some(parsed)
}

fn send_arp_reply(state: &mut NetState, packet: &ArpPacket) {
    if !packet.is_request() || packet.target_ip != state.ip {
        return;
    }
    let reply = ArpPacket::reply(state.mac, state.ip, packet.sender_mac, packet.sender_ip);
    send_arp_packet(state, MacAddr::BROADCAST, &reply);
}

fn send_arp_packet(state: &mut NetState, destination: MacAddr, packet: &ArpPacket) {
    let mut bytes = [0u8; ARP_PACKET_LEN];
    if let Ok(length) = packet.build(&mut bytes) {
        let _ = send_eth(state, destination, EtherType::Arp, &bytes[..length]);
    }
}

fn handle_arp_frame(state: &mut NetState, parsed: &EthernetFrame<'_>) -> Option<ArpPacket> {
    let packet = ArpPacket::parse(parsed.payload).ok()?;
    let now = now_ms().unwrap_or(0);
    state.arp.learn(&packet, now);
    if packet.is_request() {
        send_arp_reply(state, &packet);
    }
    Some(packet)
}

fn dhcp_acquire(state: &mut NetState) -> Option<DhcpLease> {
    let xid = 0x4E4F_0001u32
        ^ u32::from_le_bytes([
            state.mac.octets()[2],
            state.mac.octets()[3],
            state.mac.octets()[4],
            state.mac.octets()[5],
        ]);
    let mut client = DhcpClient::new(state.mac, xid);
    if client.configure_retries(4, 2).is_err() {
        return None;
    }
    let mut message = [0u8; DHCP_MIN_MESSAGE_LEN];
    let now_seconds = now_ms().unwrap_or(0) / 1000;
    let Ok(length) = client.begin(now_seconds, &mut message) else {
        return None;
    };
    if !send_udp_frame(
        state,
        MacAddr::BROADCAST,
        Ipv4Addr::UNSPECIFIED,
        Ipv4Addr::BROADCAST,
        DHCP_CLIENT_PORT,
        DHCP_SERVER_PORT,
        &message[..length],
    ) {
        log_text("[NET] DHCP warning: initial discover transmit failed\n");
    }
    let mut deadline = Deadline::new(8000);
    loop {
        let now_seconds = now_ms().unwrap_or(0) / 1000;
        if let Some(frame) = poll_rx() {
            state.rx_frames = state.rx_frames.saturating_add(1);
            let event = (|| -> Option<DhcpEvent> {
                let eth = valid_ethernet_for_us(state, frame)?;
                if eth.ether_type != EtherType::Ipv4 {
                    return None;
                }
                let ip = Ipv4Packet::parse_unfragmented(eth.payload).ok()?;
                if ip.protocol != IPV4_PROTOCOL_UDP {
                    return None;
                }
                let udp = UdpDatagram::parse(ip.payload).ok()?;
                if udp.source_port != DHCP_SERVER_PORT || udp.destination_port != DHCP_CLIENT_PORT {
                    return None;
                }
                if !udp.verify_ipv4_checksum(ip.source, ip.destination) {
                    return None;
                }
                client.on_message(udp.payload, now_seconds).ok()
            })();
            match event {
                Some(DhcpEvent::SendRequest) => {
                    if let Ok(length) = client.build_request(&mut message) {
                        let _ = send_udp_frame(
                            state,
                            MacAddr::BROADCAST,
                            Ipv4Addr::UNSPECIFIED,
                            Ipv4Addr::BROADCAST,
                            DHCP_CLIENT_PORT,
                            DHCP_SERVER_PORT,
                            &message[..length],
                        );
                    }
                }
                Some(DhcpEvent::Bound) => {
                    if let Some(lease) = client.lease() {
                        return Some(lease);
                    }
                }
                Some(DhcpEvent::Failed) => return None,
                _ => {}
            }
        }
        match client.poll(now_seconds) {
            DhcpEvent::SendDiscover => {
                if let Ok(length) = client.build_discover(&mut message) {
                    let _ = send_udp_frame(
                        state,
                        MacAddr::BROADCAST,
                        Ipv4Addr::UNSPECIFIED,
                        Ipv4Addr::BROADCAST,
                        DHCP_CLIENT_PORT,
                        DHCP_SERVER_PORT,
                        &message[..length],
                    );
                }
            }
            DhcpEvent::SendRequest => {
                if let Ok(length) = client.build_request(&mut message) {
                    let _ = send_udp_frame(
                        state,
                        MacAddr::BROADCAST,
                        Ipv4Addr::UNSPECIFIED,
                        Ipv4Addr::BROADCAST,
                        DHCP_CLIENT_PORT,
                        DHCP_SERVER_PORT,
                        &message[..length],
                    );
                }
            }
            DhcpEvent::Failed => return None,
            _ => {}
        }
        if deadline.expired() {
            return None;
        }
        yield_now();
    }
}

fn arp_resolve(state: &mut NetState, target: Ipv4Addr) -> Option<MacAddr> {
    let now = now_ms().unwrap_or(0);
    if let Some(mac) = state.arp.lookup(target, now) {
        return Some(mac);
    }
    let request = ArpPacket::request(state.mac, state.ip, target);
    send_arp_packet(state, MacAddr::BROADCAST, &request);
    let mut deadline = Deadline::new(3000);
    loop {
        if let Some(frame) = poll_rx() {
            state.rx_frames = state.rx_frames.saturating_add(1);
            let packet = (|| -> Option<ArpPacket> {
                let eth = valid_ethernet_for_us(state, frame)?;
                if eth.ether_type != EtherType::Arp {
                    return None;
                }
                handle_arp_frame(state, &eth)
            })();
            if let Some(packet) = packet {
                if packet.is_reply() && packet.sender_ip == target {
                    state
                        .arp
                        .insert(packet.sender_ip, packet.sender_mac, now_ms().unwrap_or(0));
                    return Some(packet.sender_mac);
                }
            }
        }
        if let Some(mac) = state.arp.lookup(target, now_ms().unwrap_or(0)) {
            return Some(mac);
        }
        if deadline.expired() {
            return None;
        }
        yield_now();
    }
}

fn icmp_ping(state: &mut NetState, destination: Ipv4Addr, destination_mac: MacAddr) -> bool {
    let mut echo = [0u8; 64];
    let Ok(length) = Icmpv4Echo::build(Icmpv4EchoKind::Request, 0x4E4F, 1, b"NOVA", &mut echo)
    else {
        return false;
    };
    if !send_ipv4(
        state,
        destination_mac,
        state.ip,
        destination,
        IPV4_PROTOCOL_ICMP,
        &echo[..length],
    ) {
        return false;
    }
    let mut deadline = Deadline::new(2500);
    loop {
        if let Some(frame) = poll_rx() {
            state.rx_frames = state.rx_frames.saturating_add(1);
            let replied = (|| -> Option<bool> {
                let eth = valid_ethernet_for_us(state, frame)?;
                if eth.ether_type != EtherType::Ipv4 {
                    return None;
                }
                let ip = Ipv4Packet::parse_unfragmented(eth.payload).ok()?;
                if ip.protocol != IPV4_PROTOCOL_ICMP || ip.source != destination {
                    return None;
                }
                let message = Icmpv4Echo::parse(ip.payload).ok()?;
                Some(
                    message.kind == Icmpv4EchoKind::Reply
                        && message.identifier == 0x4E4F
                        && message.sequence == 1
                        && message.payload == b"NOVA",
                )
            })()
            .unwrap_or(false);
            if replied {
                let mut line = Line::new();
                line.push(b"[NET] ICMP reply from ");
                line.ip(destination);
                line.push(b"\n");
                line.finish();
                return true;
            }
        }
        if deadline.expired() {
            log_text("[NET] ICMP warning: no echo reply\n");
            return false;
        }
        yield_now();
    }
}

fn udp_echo_test(state: &mut NetState, destination: Ipv4Addr, destination_mac: MacAddr) -> bool {
    let payload = b"NOVA-UDP-TEST";
    if !send_udp_frame(
        state,
        destination_mac,
        state.ip,
        destination,
        UDP_LOCAL_PORT,
        UDP_TEST_PORT,
        payload,
    ) {
        log_text("[NET] UDP warning: transmit failed\n");
        return false;
    }
    let mut deadline = Deadline::new(2500);
    loop {
        if let Some(frame) = poll_rx() {
            state.rx_frames = state.rx_frames.saturating_add(1);
            let matched = (|| -> Option<bool> {
                let eth = valid_ethernet_for_us(state, frame)?;
                if eth.ether_type != EtherType::Ipv4 {
                    return None;
                }
                let ip = Ipv4Packet::parse_unfragmented(eth.payload).ok()?;
                if ip.protocol != IPV4_PROTOCOL_UDP {
                    return None;
                }
                let udp = UdpDatagram::parse(ip.payload).ok()?;
                if udp.source_port != UDP_TEST_PORT || udp.destination_port != UDP_LOCAL_PORT {
                    return None;
                }
                if !udp.verify_ipv4_checksum(ip.source, ip.destination) {
                    return None;
                }
                Some(udp.payload == payload)
            })()
            .unwrap_or(false);
            if matched {
                log_text("[NET] UDP echo received\n");
                return true;
            }
        }
        if deadline.expired() {
            log_text("[NET] UDP warning: no echo received\n");
            return false;
        }
        yield_now();
    }
}

fn dns_lookup_test(state: &mut NetState, server: Ipv4Addr, server_mac: MacAddr) -> bool {
    let Ok(name) = DnsName::parse(DNS_TEST_NAME) else {
        return false;
    };
    let query_id = 0x4E56u16 ^ state.tx_id;
    let mut query = [0u8; 512];
    let Ok(query_len) = build_query(query_id, name, DNS_TYPE_A, &mut query) else {
        log_text("[NET] DNS warning: query build failed\n");
        return false;
    };
    if !send_udp_frame(
        state,
        server_mac,
        state.ip,
        server,
        DNS_LOCAL_PORT,
        DNS_TEST_PORT,
        &query[..query_len],
    ) {
        log_text("[NET] DNS warning: query transmit failed\n");
        return false;
    }
    let mut deadline = Deadline::new(3000);
    loop {
        if let Some(frame) = poll_rx() {
            state.rx_frames = state.rx_frames.saturating_add(1);
            let outcome = (|| -> Option<Option<Ipv4Addr>> {
                let eth = valid_ethernet_for_us(state, frame)?;
                if eth.ether_type != EtherType::Ipv4 {
                    return None;
                }
                let ip = Ipv4Packet::parse_unfragmented(eth.payload).ok()?;
                if ip.protocol != IPV4_PROTOCOL_UDP || ip.source != server {
                    return None;
                }
                let udp = UdpDatagram::parse(ip.payload).ok()?;
                if udp.source_port != DNS_TEST_PORT || udp.destination_port != DNS_LOCAL_PORT {
                    return None;
                }
                if !udp.verify_ipv4_checksum(ip.source, ip.destination) {
                    return None;
                }
                let message = DnsMessage::parse(udp.payload).ok()?;
                if message.header.id != query_id || !message.header.is_response() {
                    return None;
                }
                let mut address = None;
                for record in &message.answers[..usize::from(message.answer_count)] {
                    if let DnsRecordData::A(value) = record.data {
                        address = Some(value);
                        break;
                    }
                }
                Some(address)
            })();
            if let Some(address) = outcome {
                if let Some(address) = address {
                    let mut line = Line::new();
                    line.push(b"[NET] DNS resolved ");
                    line.push(DNS_TEST_NAME.as_bytes());
                    line.push(b"=");
                    line.ip(address);
                    line.push(b"\n");
                    line.finish();
                    return true;
                }
                log_text("[NET] DNS warning: response had no address\n");
                return false;
            }
        }
        if deadline.expired() {
            log_text("[NET] DNS warning: no response\n");
            return false;
        }
        yield_now();
    }
}

fn send_tcp_transmission(
    state: &mut NetState,
    destination: Ipv4Addr,
    destination_mac: MacAddr,
    connection: &TcpConnection,
    transmission: &TcpTransmission,
) -> bool {
    let payload = connection.payload(transmission).unwrap_or(&[]);
    let header = TcpHeader {
        source_port: connection.local_port(),
        destination_port: connection.remote_port(),
        sequence: transmission.seq,
        acknowledgment: transmission.ack,
        data_offset: 5,
        flags: transmission.flags,
        window: transmission.window,
        checksum: 0,
        urgent_pointer: 0,
    };
    let mut segment = [0u8; 1500];
    let Ok(segment_len) =
        TcpSegment::build_ipv4(state.ip, destination, &header, payload, &mut segment)
    else {
        return false;
    };
    let mut packet = [0u8; 1500];
    let identification = state.next_id();
    let Ok(packet_len) = Ipv4Packet::build(
        0,
        identification,
        IPV4_FLAG_DONT_FRAGMENT,
        64,
        IPV4_PROTOCOL_TCP,
        state.ip,
        destination,
        &segment[..segment_len],
        &mut packet,
    ) else {
        return false;
    };
    send_eth(
        state,
        destination_mac,
        EtherType::Ipv4,
        &packet[..packet_len],
    )
}

fn tcp_echo_test(state: &mut NetState, destination: Ipv4Addr, destination_mac: MacAddr) -> bool {
    let now = now_ms().unwrap_or(0);
    let initial_sequence = 0x1234_5000u32 ^ (now as u32 & 0xffff);
    let mut connection = TcpConnection::new(TCP_LOCAL_PORT, TCP_TEST_PORT, initial_sequence);
    if connection.configure_timers(500, 4, 1000).is_err() {
        return false;
    }
    let tick = || now_ms().unwrap_or(0);
    let Ok(syn) = connection.connect(tick()) else {
        return false;
    };
    if !send_tcp_transmission(state, destination, destination_mac, &connection, &syn) {
        log_text("[NET] TCP warning: SYN transmit failed\n");
        return false;
    }

    let mut deadline = Deadline::new(5000);
    let mut data_sent = false;
    loop {
        if let Some(frame) = poll_rx() {
            state.rx_frames = state.rx_frames.saturating_add(1);
            let segment_copy = (|| -> Option<([u8; 1500], usize)> {
                let eth = valid_ethernet_for_us(state, frame)?;
                if eth.ether_type != EtherType::Ipv4 {
                    return None;
                }
                let ip = Ipv4Packet::parse_unfragmented(eth.payload).ok()?;
                if ip.protocol != IPV4_PROTOCOL_TCP || ip.source != destination {
                    return None;
                }
                let segment = TcpSegment::parse(ip.payload).ok()?;
                if segment.header.source_port != TCP_TEST_PORT
                    || segment.header.destination_port != TCP_LOCAL_PORT
                {
                    return None;
                }
                if !segment.verify_ipv4_checksum(ip.source, ip.destination) {
                    return None;
                }
                let len = ip.payload.len().min(1500);
                let mut raw = [0u8; 1500];
                raw[..len].copy_from_slice(&ip.payload[..len]);
                Some((raw, len))
            })();
            if let Some((raw, len)) = segment_copy {
                let result =
                    (|| -> Result<(TcpState, Option<TcpTransmission>, bool, bool, bool), ()> {
                        let segment = TcpSegment::parse(&raw[..len]).map_err(|_| ())?;
                        let action = connection.on_segment(&segment, tick()).map_err(|_| ())?;
                        let matched = connection.received() == b"NOVA\n";
                        Ok((
                            action.state,
                            action.reply,
                            matched,
                            action.reset,
                            action.fin_received,
                        ))
                    })();
                if let Ok((_, reply, matched, reset, _)) = result {
                    if let Some(reply_tx) = reply {
                        let _ = send_tcp_transmission(
                            state,
                            destination,
                            destination_mac,
                            &connection,
                            &reply_tx,
                        );
                    }
                    if reset {
                        log_text("[NET] TCP warning: connection reset\n");
                        return false;
                    }
                    if connection.state() == TcpState::Established && !data_sent {
                        if connection.queue_send(b"NOVA\n").is_ok() {
                            if let Ok(Some(data_tx)) = connection.flush(1200, tick()) {
                                let _ = send_tcp_transmission(
                                    state,
                                    destination,
                                    destination_mac,
                                    &connection,
                                    &data_tx,
                                );
                            }
                            data_sent = true;
                        }
                    }
                    if matched {
                        log_text("[NET] TCP echo matched\n");
                        if let Ok(fin) = connection.close(tick()) {
                            let _ = send_tcp_transmission(
                                state,
                                destination,
                                destination_mac,
                                &connection,
                                &fin,
                            );
                        }
                        return true;
                    }
                }
            }
        }
        if let Some(retransmit) = connection.poll(tick()) {
            let _ = send_tcp_transmission(
                state,
                destination,
                destination_mac,
                &connection,
                &retransmit,
            );
        }
        if matches!(connection.state(), TcpState::Closed | TcpState::Reset) {
            log_text("[NET] TCP warning: connection refused or closed\n");
            return false;
        }
        if deadline.expired() {
            log_text("[NET] TCP warning: connection timed out\n");
            return false;
        }
        yield_now();
    }
}

fn reply_bytes(reply_handle: u64, bytes: &[u8]) -> bool {
    if reply_handle == 0 || bytes.len() > MAX_IPC_PAYLOAD_BYTES {
        return false;
    }
    let request = IpcReplyRequest {
        header: RecordHeader::new(size_of::<IpcReplyRequest>() as u32),
        flags: 0,
        reserved: 0,
        reply_handle,
        payload_ptr: bytes.as_ptr() as u64,
        payload_len: bytes.len() as u32,
        reserved2: 0,
    };
    let mut response: IpcReplyResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_IPC_REPLY,
            (&request as *const IpcReplyRequest) as u64,
            size_of::<IpcReplyRequest>() as u64,
            (&mut response as *mut IpcReplyResponse) as u64,
            size_of::<IpcReplyResponse>() as u64,
        )
    };
    !is_error(result) && response.header.status == STATUS_OK && response.delivered == 1
}

fn reply_control(reply_handle: u64, reply: &ControlReply) {
    // Safety: ControlReply is a repr(C) plain-data record.
    let bytes = unsafe {
        slice::from_raw_parts(
            (reply as *const ControlReply).cast::<u8>(),
            size_of::<ControlReply>(),
        )
    };
    let _ = reply_bytes(reply_handle, bytes);
}

fn control_loop(state: &mut NetState) -> ! {
    loop {
        let request = IpcReceiveRequest {
            header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
            flags: 0,
            reserved: 0,
            endpoint_handle: ENDPOINT_HANDLE,
            payload_ptr: core::ptr::addr_of_mut!(CTRL_BUFFER).cast::<u8>() as u64,
            payload_len: 512,
            reserved2: 0,
            timeout_ticks: 0,
        };
        let mut response: IpcReceiveResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_IPC_RECEIVE,
                (&request as *const IpcReceiveRequest) as u64,
                size_of::<IpcReceiveRequest>() as u64,
                (&mut response as *mut IpcReceiveResponse) as u64,
                size_of::<IpcReceiveResponse>() as u64,
            )
        };
        if is_error(result) {
            log_text("[NET] Control receive failed; exiting.\n");
            exit_process(72);
        }
        if response.header.version != ABI_RECORD_VERSION
            || response.header.status != STATUS_OK
            || response.reply_handle == 0
        {
            continue;
        }
        let payload_len = (response.payload_len as usize).min(512);
        let request_bytes = unsafe {
            slice::from_raw_parts(core::ptr::addr_of!(CTRL_BUFFER).cast::<u8>(), payload_len)
        };
        let control = read_unaligned::<ControlRequest>(request_bytes);
        let mut reply = ControlReply {
            magic: CTRL_MAGIC,
            version: CTRL_VERSION,
            opcode: control.map(|value| value.opcode).unwrap_or(0),
            sequence: control.map(|value| value.sequence).unwrap_or(0),
            status: STATUS_INVALID_ARGUMENT,
            value: 0,
            extra: [0; 4],
        };
        if let Some(control) = control {
            if control.magic == CTRL_MAGIC && control.version == CTRL_VERSION && control.flags == 0
            {
                match control.opcode {
                    CTRL_OP_STATUS => {
                        reply.status = STATUS_OK;
                        reply.value = u32::from(state.ready) | (u32::from(state.link_up) << 1);
                        reply.extra = [
                            u32::from(state.ready),
                            u32::from(state.link_up),
                            state.rx_frames as u32,
                            state.tx_frames as u32,
                        ];
                    }
                    CTRL_OP_STOP => {
                        reply.status = STATUS_OK;
                        reply_control(response.reply_handle, &reply);
                        log_text("[NET] Stopped cleanly.\n");
                        exit_process(0);
                    }
                    _ => {}
                }
            }
        }
        reply_control(response.reply_handle, &reply);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[NET] Service starting.\n");
    let mut state = NetState::new();
    let Some(info) = net_info() else {
        log_unavailable();
        control_loop(&mut state);
    };
    if info.ready == 0 || info.mtu == 0 || info.mtu > 1500 {
        if info.ready == 0 {
            log_unavailable();
            control_loop(&mut state);
        }
    }
    state.mac = MacAddr::new(info.mac);
    state.driver = info.driver;
    state.mtu = info.mtu;
    state.link_up = info.link_up != 0;

    if !state.link_up {
        let mut link_deadline = Deadline::new(3000);
        while !state.link_up && !link_deadline.expired() {
            yield_now();
            if let Some(current) = net_info() {
                state.link_up = current.link_up != 0;
                state.mac = MacAddr::new(current.mac);
            }
        }
    }
    if state.mac.is_unspecified() || state.mac.is_multicast() {
        log_unavailable();
        control_loop(&mut state);
    }

    let mut ready_line = Line::new();
    ready_line.push(b"[NET] Ready mac=");
    ready_line.mac(state.mac);
    ready_line.push(b" driver=");
    ready_line.num(u64::from(state.driver));
    ready_line.push(b" mtu=");
    ready_line.num(u64::from(state.mtu));
    ready_line.push(b"\n");
    ready_line.finish();

    if !state.link_up {
        log_text("[NET] Unavailable (link down)\n");
        control_loop(&mut state);
    }
    state.ready = true;

    if let Some(lease) = dhcp_acquire(&mut state) {
        state.ip = lease.address;
        let gateway = lease
            .gateway
            .unwrap_or_else(|| Ipv4Addr::new([10, 0, 2, 2]));
        state.gateway = gateway;
        let mut line = Line::new();
        line.push(b"[NET] DHCP lease=");
        line.ip(lease.address);
        line.push(b"/");
        line.ip(lease.subnet_mask);
        line.push(b" gateway=");
        line.ip(gateway);
        line.push(b"\n");
        line.finish();

        if let Some(gateway_mac) = arp_resolve(&mut state, gateway) {
            state.gateway_mac = gateway_mac;
            let mut line = Line::new();
            line.push(b"[NET] ARP gateway=");
            line.ip(gateway);
            line.push(b" mac=");
            line.mac(gateway_mac);
            line.push(b"\n");
            line.finish();
            let _ = icmp_ping(&mut state, gateway, gateway_mac);
            let dns_server = if lease.dns_count > 0 && !lease.dns[0].is_unspecified() {
                lease.dns[0]
            } else {
                gateway
            };
            if let Some(dns_mac) = arp_resolve(&mut state, dns_server) {
                let _ = dns_lookup_test(&mut state, dns_server, dns_mac);
            } else {
                log_text("[NET] DNS warning: DNS host did not answer ARP\n");
            }
            let _ = udp_echo_test(&mut state, gateway, gateway_mac);
            let _ = tcp_echo_test(&mut state, gateway, gateway_mac);
        } else {
            log_text("[NET] ARP warning: gateway did not answer\n");
        }
    } else {
        log_text("[NET] DHCP failed\n");
    }

    if let Some(current) = net_info() {
        state.rx_frames = current.rx_frames;
        state.tx_frames = current.tx_frames;
        state.link_up = current.link_up != 0;
    }
    log_text("[NET] Self-test loop complete; serving status.\n");
    control_loop(&mut state);
}
