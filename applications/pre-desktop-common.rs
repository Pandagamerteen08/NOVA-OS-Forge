//! Shared freestanding client helpers for the NOVA pre-desktop applications.
//!
//! This module is included by each application with `#[path = ...]`. It is
//! not a workspace crate. It provides the small bounded pieces every app
//! needs: syscall wrappers, service-manager registry lookup, display wire
//! calls, kernel graphics shared surfaces, one window lifecycle, and a tiny
//! Spleen bitmap text renderer. It never owns pixels in the display service
//! and never allocates.

#![allow(dead_code)]

use core::arch::asm;
use core::mem::size_of;

use nova_compositor::wire::{
    WIRE_MAGIC, WIRE_TITLE_BYTES, WIRE_VERSION, WireDamageRect, WireEvent, WireReply, WireRequest,
    WireWindowGeometry, decode_reply, encode_request,
};
use nova_syscall::{
    EndpointCreateRequest, EndpointCreateResponse, HandleCloseRequest, HandleCloseResponse,
    HandleTransfer, IpcCallRequest, IpcCallResponse, IpcReceiveRequest, IpcReceiveResponse,
    MAX_TRANSFER_HANDLES, RIGHT_SEND, RIGHT_SURFACE_MAP, RIGHT_SURFACE_READ, RIGHT_TRANSFER,
    RecordHeader, STATUS_INVALID_ARGUMENT, STATUS_OK, SYS_ENDPOINT_CREATE, SYS_EXIT,
    SYS_HANDLE_CLOSE, SYS_IPC_CALL, SYS_IPC_RECEIVE, SYS_SHARED_SURFACE_CREATE,
    SYS_SHARED_SURFACE_UNMAP, SYS_WRITE, SharedSurfaceCreateRequest, SharedSurfaceCreateResponse,
    SharedSurfaceUnmapRequest, SharedSurfaceUnmapResponse, ipc_call_retry_busy, is_error,
};
use nova_terminal::font::{FONT_WIDTH, glyph};

/// Handle slot that the kernel or service manager installs for the registry.
pub const REGISTRY_HANDLE: u64 = 0x0001_0001;
/// Fixed display wire client identifier used by these single-window apps.
pub const CLIENT_ID: u32 = 1;
/// Display wire record size.
pub const IPC_BYTES: usize = 512;

pub const COLOR_BACKGROUND: u32 = 0x0010_1828;
pub const COLOR_WINDOW: u32 = 0x0016_2032;
pub const COLOR_PANEL: u32 = 0x001C_2535;
pub const COLOR_BORDER: u32 = 0x003A_465A;
pub const COLOR_SELECTED: u32 = 0x0024_3A58;
pub const COLOR_ACCENT: u32 = 0x004C_9AFF;
pub const COLOR_TEXT: u32 = 0x00E8_EFFF;
pub const COLOR_MUTED: u32 = 0x009A_A8C0;
pub const COLOR_OK: u32 = 0x0045_D483;
pub const COLOR_ERROR: u32 = 0x00D9_4A4A;

#[inline]
pub unsafe fn syscall4(number: u64, a: u64, b: u64, c: u64, d: u64) -> u64 {
    let result: u64;
    // Safety: the kernel preserves callee-saved registers and declares all
    // caller-saved registers as clobbered.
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

pub fn write_bytes(bytes: &[u8]) {
    let mut offset = 0usize;
    while offset < bytes.len() {
        let remaining = bytes.len() - offset;
        let length = remaining.min(256);
        let pointer = unsafe { bytes.as_ptr().add(offset) } as u64;
        let result = unsafe { syscall4(SYS_WRITE, pointer, length as u64, 0, 0) };
        if is_error(result) {
            return;
        }
        offset += length;
    }
}

pub fn log_text(text: &str) {
    write_bytes(text.as_bytes());
}

pub fn log_u64(prefix: &str, value: u64, suffix: &str) {
    let prefix = prefix.as_bytes();
    let suffix = suffix.as_bytes();
    let mut line = [0u8; 160];
    if prefix.len() + 24 + suffix.len() > line.len() {
        return;
    }
    let mut digits = [0u8; 24];
    let mut start = digits.len();
    let mut current = value;
    if current == 0 {
        start -= 1;
        digits[start] = b'0';
    } else {
        while current > 0 {
            start -= 1;
            digits[start] = b'0' + (current % 10) as u8;
            current /= 10;
        }
    }
    let number = &digits[start..];
    let mut length = 0usize;
    line[..prefix.len()].copy_from_slice(prefix);
    length += prefix.len();
    line[length..length + number.len()].copy_from_slice(number);
    length += number.len();
    line[length..length + suffix.len()].copy_from_slice(suffix);
    length += suffix.len();
    write_bytes(&line[..length]);
}

pub fn exit_process(code: u64) -> ! {
    let _ = unsafe { syscall4(SYS_EXIT, code, 0, 0, 0) };
    loop {
        // Safety: pause is available on every supported x86-64 CPU.
        unsafe {
            asm!("pause", options(nomem, nostack));
        }
    }
}

pub fn yield_now() {
    let _ = unsafe { syscall4(nova_syscall::SYS_YIELD, 0, 0, 0, 0) };
}

pub fn record_call<Req, Resp>(number: u64, request: &Req, response: &mut Resp) -> Result<(), u64> {
    let result = unsafe {
        syscall4(
            number,
            request as *const Req as u64,
            size_of::<Req>() as u64,
            response as *mut Resp as u64,
            size_of::<Resp>() as u64,
        )
    };
    if is_error(result) {
        return Err(result);
    }
    Ok(())
}

pub fn zeroed<T: Copy>() -> T {
    // Safety: every type passed here is a `repr(C)` plain-data ABI record or
    // a byte buffer where all-zero is a valid state.
    unsafe { core::mem::zeroed() }
}

pub fn close_handle(handle: u64) {
    if handle == 0 {
        return;
    }
    let request = HandleCloseRequest {
        header: RecordHeader::new(size_of::<HandleCloseRequest>() as u32),
        handle,
        reserved: 0,
    };
    let mut response = zeroed::<HandleCloseResponse>();
    let _ = record_call(SYS_HANDLE_CLOSE, &request, &mut response);
}

/// One synchronous bounded IPC call on an endpoint handle, returning the
/// kernel or peer status.
///
/// A `STATUS_BUSY` result means the endpoint already has a pending sender and
/// this message was not delivered; callers that must not lose a message use
/// [`call_endpoint_retry_busy`].
fn call_endpoint_status(
    endpoint: u64,
    payload: &[u8],
    transfers: &[(u64, u32)],
    reply: &mut [u8],
) -> Result<usize, i32> {
    if endpoint == 0 || reply.is_empty() || transfers.len() > MAX_TRANSFER_HANDLES {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let mut transfer_array = zeroed::<[HandleTransfer; MAX_TRANSFER_HANDLES]>();
    for (index, (handle, rights)) in transfers.iter().enumerate() {
        transfer_array[index] = HandleTransfer {
            handle: *handle,
            rights: *rights,
            reserved: 0,
        };
    }
    let request = IpcCallRequest {
        header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
        flags: 0,
        handle_count: transfers.len() as u32,
        endpoint_handle: endpoint,
        payload_ptr: payload.as_ptr() as u64,
        payload_len: payload.len() as u32,
        reserved: 0,
        timeout_ticks: 500,
        transfers: transfer_array,
        reply_ptr: reply.as_mut_ptr() as u64,
        reply_capacity: reply.len() as u32,
        reserved2: 0,
    };
    let mut response = zeroed::<IpcCallResponse>();
    let result = unsafe {
        syscall4(
            SYS_IPC_CALL,
            &request as *const IpcCallRequest as u64,
            size_of::<IpcCallRequest>() as u64,
            &mut response as *mut IpcCallResponse as u64,
            size_of::<IpcCallResponse>() as u64,
        )
    };
    if is_error(result) {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    if response.header.version != nova_syscall::ABI_RECORD_VERSION {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    if response.header.status != STATUS_OK {
        return Err(response.header.status);
    }
    if response.reply_len as usize > reply.len() {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    Ok(response.reply_len as usize)
}

/// One synchronous bounded IPC call on an endpoint handle.
pub fn call_endpoint(
    endpoint: u64,
    payload: &[u8],
    transfers: &[(u64, u32)],
    reply: &mut [u8],
) -> Option<usize> {
    call_endpoint_status(endpoint, payload, transfers, reply).ok()
}

/// One synchronous bounded IPC call that yields and retries while the
/// endpoint reports `STATUS_BUSY` (another sender is pending).
pub fn call_endpoint_retry_busy(
    endpoint: u64,
    payload: &[u8],
    transfers: &[(u64, u32)],
    reply: &mut [u8],
) -> Result<usize, i32> {
    ipc_call_retry_busy(
        || call_endpoint_status(endpoint, payload, transfers, reply),
        yield_now,
    )
}

/// Resolves one service endpoint through the service-manager registry.
///
/// The caller owns the returned endpoint handle and closes it when done.
pub fn registry_get_service(service_id: u32) -> Option<u64> {
    let endpoint_request = EndpointCreateRequest {
        header: RecordHeader::new(size_of::<EndpointCreateRequest>() as u32),
        flags: 0,
        reserved: 0,
    };
    let mut endpoint_response = zeroed::<EndpointCreateResponse>();
    if record_call(
        SYS_ENDPOINT_CREATE,
        &endpoint_request,
        &mut endpoint_response,
    )
    .is_err()
        || endpoint_response.header.status != STATUS_OK
        || endpoint_response.endpoint_handle == 0
    {
        return None;
    }
    let temp_handle = endpoint_response.endpoint_handle;

    let mut request = [0u8; 24];
    request[0..4].copy_from_slice(&WIRE_MAGIC.to_le_bytes());
    request[4..8].copy_from_slice(&1u32.to_le_bytes());
    request[8..12].copy_from_slice(&1u32.to_le_bytes()); // GET_SERVICE
    request[12..16].copy_from_slice(&1u32.to_le_bytes());
    request[16..20].copy_from_slice(&service_id.to_le_bytes());
    request[20..24].copy_from_slice(&0u32.to_le_bytes());

    let mut reply = [0u8; 32];
    let Ok(reply_len) = call_endpoint_retry_busy(
        REGISTRY_HANDLE,
        &request,
        &[(temp_handle, RIGHT_SEND | RIGHT_TRANSFER)],
        &mut reply,
    ) else {
        close_handle(temp_handle);
        return None;
    };
    if reply_len < 24 {
        close_handle(temp_handle);
        return None;
    }
    let magic = u32::from_le_bytes([reply[0], reply[1], reply[2], reply[3]]);
    let version = u32::from_le_bytes([reply[4], reply[5], reply[6], reply[7]]);
    let status = i32::from_le_bytes([reply[16], reply[17], reply[18], reply[19]]);
    if magic != WIRE_MAGIC || version != 1 || status != STATUS_OK {
        close_handle(temp_handle);
        return None;
    }

    let mut delivery = [0u8; 8];
    let receive_request = IpcReceiveRequest {
        header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
        flags: 0,
        reserved: 0,
        endpoint_handle: temp_handle,
        payload_ptr: delivery.as_mut_ptr() as u64,
        payload_len: delivery.len() as u32,
        reserved2: 0,
        timeout_ticks: 1_000,
    };
    let mut received = zeroed::<IpcReceiveResponse>();
    let result = unsafe {
        syscall4(
            SYS_IPC_RECEIVE,
            &receive_request as *const IpcReceiveRequest as u64,
            size_of::<IpcReceiveRequest>() as u64,
            &mut received as *mut IpcReceiveResponse as u64,
            size_of::<IpcReceiveResponse>() as u64,
        )
    };
    close_handle(temp_handle);
    if is_error(result)
        || received.header.status != STATUS_OK
        || received.handle_count == 0
        || received.installed_handles[0] == 0
    {
        return None;
    }
    Some(received.installed_handles[0])
}

// ============================================================
// RUNTIME LOGGING CLIENT
// ============================================================

/// Error runtime log level.
pub const LOG_LEVEL_ERROR: u8 = 0;
/// Warning runtime log level.
pub const LOG_LEVEL_WARNING: u8 = 1;
/// Info runtime log level (default).
pub const LOG_LEVEL_INFO: u8 = 2;
/// Debug runtime log level.
pub const LOG_LEVEL_DEBUG: u8 = 3;

const RUNTIME_LOG_MAGIC: u32 = 0x4C52_564E;
const RUNTIME_LOG_VERSION: u32 = 1;
const RUNTIME_LOG_OP_LOG: u32 = 1;
const RUNTIME_LOG_COMPONENT_MAX: usize = 24;
const RUNTIME_LOG_MESSAGE_MAX: usize = 400;

#[repr(C)]
#[derive(Clone, Copy)]
struct RuntimeLogRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    level: u32,
    component_len: u32,
    message_len: u32,
    reserved: u32,
    component: [u8; RUNTIME_LOG_COMPONENT_MAX],
    message: [u8; RUNTIME_LOG_MESSAGE_MAX],
}

static mut RUNTIME_LOG_ENDPOINT: u64 = 0;
static mut RUNTIME_LOG_SEQUENCE: u32 = 1;

fn runtime_logging_endpoint() -> u64 {
    let cached = unsafe { *core::ptr::addr_of!(RUNTIME_LOG_ENDPOINT) };
    if cached != 0 {
        return cached;
    }
    let mut attempts = 0u32;
    loop {
        if let Some(handle) = registry_get_service(nova_syscall::SERVICE_ID_LOGGING) {
            unsafe {
                *core::ptr::addr_of_mut!(RUNTIME_LOG_ENDPOINT) = handle;
            }
            return handle;
        }
        attempts += 1;
        if attempts >= 64 {
            return 0;
        }
        yield_now();
    }
}

/// Sends one structured record to the trusted runtime logging service.
///
/// Errors are ignored on purpose: logging must never crash or block an
/// application. The component identifier must be one of the approved names
/// (`terminal`, `files`, `settings-app`, etc.).
pub fn runtime_log(component: &str, level: u8, message: &str) {
    if level > LOG_LEVEL_DEBUG {
        return;
    }
    let endpoint = runtime_logging_endpoint();
    if endpoint == 0 {
        return;
    }
    let mut component_len = component.len().min(RUNTIME_LOG_COMPONENT_MAX);
    while component_len > 0 && !component.is_char_boundary(component_len) {
        component_len -= 1;
    }
    let mut message_len = message.len().min(RUNTIME_LOG_MESSAGE_MAX);
    while message_len > 0 && !message.is_char_boundary(message_len) {
        message_len -= 1;
    }
    if component_len == 0 || message_len == 0 {
        return;
    }
    let sequence = unsafe {
        let value = *core::ptr::addr_of!(RUNTIME_LOG_SEQUENCE);
        let next = value.wrapping_add(1).max(1);
        *core::ptr::addr_of_mut!(RUNTIME_LOG_SEQUENCE) = next;
        value
    };
    let mut request = zeroed::<RuntimeLogRequest>();
    request.magic = RUNTIME_LOG_MAGIC;
    request.version = RUNTIME_LOG_VERSION;
    request.opcode = RUNTIME_LOG_OP_LOG;
    request.sequence = sequence;
    request.level = u32::from(level);
    request.component_len = component_len as u32;
    request.message_len = message_len as u32;
    request.component[..component_len].copy_from_slice(&component.as_bytes()[..component_len]);
    request.message[..message_len].copy_from_slice(&message.as_bytes()[..message_len]);
    let request_bytes = unsafe {
        core::slice::from_raw_parts(
            &request as *const RuntimeLogRequest as *const u8,
            size_of::<RuntimeLogRequest>(),
        )
    };
    let mut reply = [0u8; 64];
    // The endpoint has one pending-sender slot. Another process calling the
    // logging service at the same time makes this call return STATUS_BUSY
    // without delivering the record, so yield and retry before giving up.
    if call_endpoint_retry_busy(endpoint, request_bytes, &[], &mut reply).is_err() {
        // The logging service may have stopped; resolve it again next time.
        unsafe {
            *core::ptr::addr_of_mut!(RUNTIME_LOG_ENDPOINT) = 0;
        }
    }
}

// ============================================================
// DISPLAY CLIENT AND WINDOW
// ============================================================

pub struct DisplayClient {
    pub handle: u64,
    sequence: u32,
}

impl DisplayClient {
    pub const fn new(handle: u64) -> Self {
        Self {
            handle,
            sequence: 1,
        }
    }

    fn next_sequence(&mut self) -> u32 {
        let value = self.sequence;
        self.sequence = self.sequence.wrapping_add(1).max(1);
        value
    }

    pub fn call(&mut self, request: &WireRequest, transfers: &[(u64, u32)]) -> Option<WireReply> {
        if self.handle == 0 {
            return None;
        }
        let sequence = self.next_sequence();
        let mut payload = [0u8; IPC_BYTES];
        let len = encode_request(sequence, CLIENT_ID, request, &mut payload).ok()?;
        let mut reply = [0u8; IPC_BYTES];
        let reply_len = call_endpoint(self.handle, &payload[..len], transfers, &mut reply)?;
        decode_reply(&reply[..reply_len])
            .ok()
            .map(|(_, reply)| reply)
    }

    pub fn hello(&mut self) -> bool {
        let request = WireRequest::Hello {
            protocol_version: WIRE_VERSION,
            client_kind: 1,
            flags: 0,
        };
        matches!(self.call(&request, &[]), Some(WireReply::Hello { .. }))
    }
}

#[derive(Clone, Copy)]
pub struct ClientSurface {
    pub live: bool,
    pub handle: u64,
    pub base: u64,
    pub byte_len: u32,
    pub width: u32,
    pub height: u32,
}

impl ClientSurface {
    pub const EMPTY: Self = Self {
        live: false,
        handle: 0,
        base: 0,
        byte_len: 0,
        width: 0,
        height: 0,
    };
}

pub fn create_surface(width: u32, height: u32) -> Option<ClientSurface> {
    if width < 64 || height < 48 || width > 1280 || height > 768 {
        return None;
    }
    let request = SharedSurfaceCreateRequest {
        header: RecordHeader::new(size_of::<SharedSurfaceCreateRequest>() as u32),
        width,
        height,
        flags: 0,
        reserved: 0,
    };
    let mut response = zeroed::<SharedSurfaceCreateResponse>();
    record_call(SYS_SHARED_SURFACE_CREATE, &request, &mut response).ok()?;
    let expected = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if response.header.status != STATUS_OK
        || response.handle == 0
        || response.base_address == 0
        || response.stride != width * 4
        || (response.byte_len as usize) < expected
    {
        return None;
    }
    Some(ClientSurface {
        live: true,
        handle: response.handle,
        base: response.base_address,
        byte_len: response.byte_len,
        width,
        height,
    })
}

pub fn destroy_surface(surface: &mut ClientSurface) {
    if !surface.live {
        return;
    }
    let request = SharedSurfaceUnmapRequest {
        header: RecordHeader::new(size_of::<SharedSurfaceUnmapRequest>() as u32),
        base_address: surface.base,
        byte_len: surface.byte_len,
        reserved: 0,
    };
    let mut response = zeroed::<SharedSurfaceUnmapResponse>();
    let _ = record_call(SYS_SHARED_SURFACE_UNMAP, &request, &mut response);
    close_handle(surface.handle);
    *surface = ClientSurface::EMPTY;
}

#[derive(Clone, Copy)]
pub struct AppWindow {
    pub index: u32,
    pub generation: u32,
    pub surface_token: u32,
    pub write_buffer: u8,
    pub mapped: bool,
    pub width: u32,
    pub height: u32,
    pub sequence: u32,
    pub surfaces: [ClientSurface; 2],
    pub closed: bool,
}

impl AppWindow {
    pub const fn new() -> Self {
        Self {
            index: 0,
            generation: 0,
            surface_token: 0,
            write_buffer: 0,
            mapped: false,
            width: 0,
            height: 0,
            sequence: 0,
            surfaces: [ClientSurface::EMPTY; 2],
            closed: false,
        }
    }

    fn apply_geometry(&mut self, geometry: &WireWindowGeometry) {
        self.index = geometry.window_index;
        self.generation = geometry.window_generation;
        self.surface_token = geometry.surface_token;
        self.write_buffer = geometry.write_buffer;
        self.mapped = geometry.mapped;
        self.width = geometry.content_width;
        self.height = geometry.content_height;
    }

    fn allocate_surfaces(&mut self, width: u32, height: u32) -> bool {
        let Some(first) = create_surface(width, height) else {
            return false;
        };
        let Some(second) = create_surface(width, height) else {
            let mut first = first;
            destroy_surface(&mut first);
            return false;
        };
        self.release_surfaces();
        self.surfaces[0] = first;
        self.surfaces[1] = second;
        true
    }

    pub fn release_surfaces(&mut self) {
        destroy_surface(&mut self.surfaces[0]);
        destroy_surface(&mut self.surfaces[1]);
    }

    fn transfers(&self) -> Option<[(u64, u32); 2]> {
        if !self.surfaces[0].live || !self.surfaces[1].live {
            return None;
        }
        let rights = RIGHT_SURFACE_MAP | RIGHT_SURFACE_READ;
        Some([
            (self.surfaces[0].handle, rights),
            (self.surfaces[1].handle, rights),
        ])
    }

    /// Creates and maps the app window with two client-owned shared surfaces.
    pub fn open(
        &mut self,
        client: &mut DisplayClient,
        title: &str,
        width: u32,
        height: u32,
        x: i32,
        y: i32,
    ) -> bool {
        let bytes = title.as_bytes();
        if bytes.is_empty() || bytes.len() > WIRE_TITLE_BYTES {
            return false;
        }
        let mut title_bytes = [0u8; WIRE_TITLE_BYTES];
        title_bytes[..bytes.len()].copy_from_slice(bytes);
        if !self.allocate_surfaces(width, height) {
            return false;
        }
        let Some(transfers) = self.transfers() else {
            return false;
        };
        let request = WireRequest::CreateWindow {
            role: nova_compositor::wire::WIRE_ROLE_APPLICATION,
            title_len: bytes.len() as u16,
            flags: 0,
            content_width: width,
            content_height: height,
            initial_x: x,
            initial_y: y,
            title: title_bytes,
        };
        let Some(WireReply::Window(geometry)) = client.call(&request, &transfers[..]) else {
            return false;
        };
        self.apply_geometry(&geometry);
        let map_request = WireRequest::MapWindow {
            window_index: geometry.window_index,
            window_generation: geometry.window_generation,
        };
        let Some(WireReply::Window(mapped)) = client.call(&map_request, &[]) else {
            return false;
        };
        self.apply_geometry(&mapped);
        self.mapped
    }

    /// Returns the writable pixel slice for the current double-buffer slot.
    pub fn pixels(&mut self) -> Option<&'static mut [u32]> {
        if self.width == 0 || self.height == 0 || self.write_buffer > 1 {
            return None;
        }
        let surface = self.surfaces[self.write_buffer as usize];
        if !surface.live || surface.base == 0 {
            return None;
        }
        let count = (self.width as usize).checked_mul(self.height as usize)?;
        if count * 4 > surface.byte_len as usize {
            return None;
        }
        // Safety: the shared mapping belongs to this single-task process and
        // the display service only reads the committed buffer in the other
        // half of the double buffer.
        Some(unsafe { core::slice::from_raw_parts_mut(surface.base as *mut u32, count) })
    }

    /// Submits the current buffer as a complete-frame damage rectangle.
    pub fn commit(&mut self, client: &mut DisplayClient) -> bool {
        if !self.mapped || self.width == 0 || self.height == 0 {
            return true;
        }
        let mut damage = [WireDamageRect::default(); 8];
        damage[0] = WireDamageRect {
            x: 0,
            y: 0,
            width: self.width,
            height: self.height,
        };
        let request = WireRequest::CommitFrame {
            window_index: self.index,
            window_generation: self.generation,
            surface_token: self.surface_token,
            sequence: self.sequence + 1,
            damage_count: 1,
            damage,
        };
        if !matches!(client.call(&request, &[]), Some(WireReply::Ack { .. })) {
            return false;
        }
        self.sequence += 1;
        self.write_buffer ^= 1;
        true
    }

    pub fn configure_ack(
        &mut self,
        client: &mut DisplayClient,
        serial: u32,
        width: u32,
        height: u32,
    ) -> bool {
        let old = self.surfaces;
        if !self.allocate_surfaces(width, height) {
            self.surfaces = old;
            return false;
        }
        let Some(transfers) = self.transfers() else {
            self.surfaces = old;
            return false;
        };
        let request = WireRequest::ConfigureAck {
            window_index: self.index,
            window_generation: self.generation,
            serial,
            content_width: width,
            content_height: height,
        };
        let accepted = matches!(
            client.call(&request, &transfers[..]),
            Some(WireReply::Ack { .. })
        );
        if accepted {
            let mut old0 = old[0];
            let mut old1 = old[1];
            destroy_surface(&mut old0);
            destroy_surface(&mut old1);
            self.width = width;
            self.height = height;
        } else {
            self.release_surfaces();
            self.surfaces = old;
        }
        accepted
    }

    pub fn destroy(&mut self, client: &mut DisplayClient) {
        if self.index != 0 && !self.closed {
            let request = WireRequest::DestroyWindow {
                window_index: self.index,
                window_generation: self.generation,
            };
            let _ = client.call(&request, &[]);
        }
        self.closed = true;
        self.mapped = false;
        self.release_surfaces();
    }
}

/// Polls up to four display events.
pub fn poll_display(client: &mut DisplayClient) -> Option<([Option<WireEvent>; 4], u16)> {
    let request = WireRequest::PollEvents { max_events: 4 };
    match client.call(&request, &[])? {
        WireReply::PollEvents { count, events } => Some((events, count)),
        _ => None,
    }
}

// ============================================================
// SIMPLE SOFTWARE DRAWING
// ============================================================

pub fn fill_rect(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    rect_width: u32,
    rect_height: u32,
    color: u32,
) {
    if width == 0 || height == 0 || rect_width == 0 || rect_height == 0 {
        return;
    }
    let x0 = x.max(0) as u32;
    let y0 = y.max(0) as u32;
    let x1 = x.saturating_add(rect_width as i32).min(width as i32).max(0) as u32;
    let y1 = y
        .saturating_add(rect_height as i32)
        .min(height as i32)
        .max(0) as u32;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    for row in y0..y1 {
        let start = (row as usize) * (width as usize) + x0 as usize;
        let end = (row as usize) * (width as usize) + x1 as usize;
        if let Some(span) = pixels.get_mut(start..end) {
            span.fill(color);
        }
    }
}

pub fn draw_rect_outline(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    rect_width: u32,
    rect_height: u32,
    color: u32,
) {
    fill_rect(pixels, width, height, x, y, rect_width, 1, color);
    fill_rect(
        pixels,
        width,
        height,
        x,
        y.saturating_add(rect_height as i32).saturating_sub(1),
        rect_width,
        1,
        color,
    );
    fill_rect(pixels, width, height, x, y, 1, rect_height, color);
    fill_rect(
        pixels,
        width,
        height,
        x.saturating_add(rect_width as i32).saturating_sub(1),
        y,
        1,
        rect_height,
        color,
    );
}

pub fn draw_text(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    text: &str,
    color: u32,
    scale: u32,
) {
    if scale == 0 || width == 0 || height == 0 {
        return;
    }
    let mut cursor_x = x;
    for &byte in text.as_bytes() {
        if byte >= 0x20 && byte <= 0x7e {
            let rows = glyph(byte);
            for (row, bits) in rows.iter().enumerate() {
                for column in 0..FONT_WIDTH {
                    if bits & (0x80 >> column) == 0 {
                        continue;
                    }
                    let px = cursor_x + (column as i32) * scale as i32;
                    let py = y + (row as i32) * scale as i32;
                    fill_rect(pixels, width, height, px, py, scale, scale, color);
                }
            }
        }
        cursor_x += (FONT_WIDTH as i32) * scale as i32;
    }
}

pub fn draw_u64(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    prefix: &str,
    value: u64,
    suffix: &str,
    color: u32,
) {
    let mut buffer = [0u8; 128];
    let mut length = 0usize;
    let prefix = prefix.as_bytes();
    if prefix.len() + 24 + suffix.len() > buffer.len() {
        return;
    }
    buffer[..prefix.len()].copy_from_slice(prefix);
    length += prefix.len();
    let mut digits = [0u8; 24];
    let mut start = digits.len();
    let mut current = value;
    if current == 0 {
        start -= 1;
        digits[start] = b'0';
    } else {
        while current > 0 {
            start -= 1;
            digits[start] = b'0' + (current % 10) as u8;
            current /= 10;
        }
    }
    let number = &digits[start..];
    buffer[length..length + number.len()].copy_from_slice(number);
    length += number.len();
    let suffix = suffix.as_bytes();
    buffer[length..length + suffix.len()].copy_from_slice(suffix);
    length += suffix.len();
    if let Ok(text) = core::str::from_utf8(&buffer[..length]) {
        draw_text(pixels, width, height, x, y, text, color, 1);
    }
}

/// Draws a standard application frame with title and footer hint.
pub fn draw_chrome(
    pixels: &mut [u32],
    width: u32,
    height: u32,
    title: &str,
    hint: &str,
    status_color: u32,
) {
    fill_rect(pixels, width, height, 0, 0, width, height, COLOR_WINDOW);
    fill_rect(pixels, width, height, 0, 0, width, 32, COLOR_PANEL);
    fill_rect(pixels, width, height, 0, 0, width, 2, status_color);
    draw_text(pixels, width, height, 12, 8, title, COLOR_TEXT, 1);
    fill_rect(
        pixels,
        width,
        height,
        0,
        height as i32 - 26,
        width,
        26,
        COLOR_PANEL,
    );
    draw_text(
        pixels,
        width,
        height,
        10,
        height as i32 - 19,
        hint,
        COLOR_MUTED,
        1,
    );
}

/// Returns a printable lowercase letter for a wire key code, if any.
pub fn key_letter(code: u32) -> Option<u8> {
    if (0x200..0x21A).contains(&code) {
        Some(b'a' + (code - 0x200) as u8)
    } else {
        None
    }
}

pub const KEY_ENTER: u32 = 0x0D;
pub const KEY_ESCAPE: u32 = 0x1B;
pub const KEY_SPACE: u32 = 0x20;
pub const KEY_UP: u32 = 0x100;
pub const KEY_DOWN: u32 = 0x101;
pub const KEY_HOME: u32 = 0x104;
pub const KEY_END: u32 = 0x105;
