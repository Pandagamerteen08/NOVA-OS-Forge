//! NOVA two-window graphical test application (freestanding entry point).
//!
//! The application is launched by the normal supervisor/service flow with the
//! service-manager registry endpoint installed at handle slot 1
//! (`0x0001_0001`). It asks the registry for the display service endpoint
//! (`SERVICE_ID_DISPLAY`) using one temporary local endpoint, then performs
//! bounded display IPC calls using the versioned `nova_compositor::wire`
//! protocol.
//!
//! Window pixels live in kernel graphics shared surfaces created by this app.
//! Each window has two double-buffered surfaces created with
//! `SYS_SHARED_SURFACE_CREATE` (mapped writable into this process); the two
//! handles are transferred read-only to the display service with
//! `CREATE_WINDOW`, `CONFIGURE_ACK` (resize), and `RESIZE_WINDOW` is handled by
//! the compositor configure handshake. No pixels travel through IPC.
//!
//! This is a diagnostic test utility, not a desktop shell. It has no taskbar,
//! dock, panel, launcher or workspace controls.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::size_of;
use core::panic::PanicInfo;

#[allow(dead_code)]
#[path = "app.rs"]
mod app;

extern crate nova_compositor;
extern crate nova_syscall;
extern crate nova_userland_ui;

use app::{WINDOW_COUNT, WindowTestApp};
use nova_compositor::wire::{
    WIRE_MAGIC, WIRE_TITLE_BYTES, WIRE_VERSION, WireEvent, WireReply, WireRequest, decode_reply,
    encode_request,
};
use nova_syscall::{
    EndpointCreateRequest, EndpointCreateResponse, HandleCloseRequest, HandleCloseResponse,
    HandleTransfer, INPUT_STATUS_REQUEST_BYTES, INPUT_STATUS_RESPONSE_BYTES, IpcCallRequest,
    IpcCallResponse, IpcReceiveRequest, IpcReceiveResponse, RIGHT_SEND, RIGHT_SURFACE_MAP,
    RIGHT_SURFACE_READ, RIGHT_TRANSFER, RecordHeader, ResponseHeader, SERVICE_ID_DISPLAY,
    STATUS_OK, STATUS_TIMEOUT, SURFACE_FORMAT_XRGB8888, SYS_ENDPOINT_CREATE, SYS_EXIT,
    SYS_HANDLE_CLOSE, SYS_IPC_CALL, SYS_IPC_RECEIVE, SYS_SHARED_SURFACE_CREATE,
    SYS_SHARED_SURFACE_UNMAP, SYS_UPTIME_INFO, SYS_WRITE, SYS_YIELD, SharedSurfaceCreateRequest,
    SharedSurfaceCreateResponse, SharedSurfaceUnmapRequest, SharedSurfaceUnmapResponse, is_error,
};

/// Handle slot installed by the launcher for the service registry endpoint.
const REGISTRY_HANDLE: u64 = 0x0001_0001;
/// Wire client identifier used by this single-client diagnostic app.
const CLIENT_ID: u32 = 1;
/// Wire protocol record budget.
const IPC_BYTES: usize = 512;
/// Fixed number of windows this diagnostic creates.
const CLIENT_WINDOWS: usize = WINDOW_COUNT;
/// Maximum receive buffer for the registry handle delivery message.
const REGISTRY_MAX_MESSAGE_BYTES: usize = 64;
/// Maximum registry reply bytes.
const REGISTRY_REPLY_BYTES: usize = 32;

#[inline]
unsafe fn syscall4(number: u64, a: u64, b: u64, c: u64, d: u64) -> u64 {
    let result: u64;
    // Safety: the kernel preserves callee-saved registers and every
    // caller-saved register is declared as clobbered.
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

fn log_line(text: &str) {
    write_bytes(text.as_bytes());
}

fn log_number(prefix: &str, value: u64) {
    let prefix = prefix.as_bytes();
    let mut line = [0u8; 160];
    if prefix.len() + 24 > line.len() {
        return;
    }
    line[..prefix.len()].copy_from_slice(prefix);
    let mut length = prefix.len();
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
    line[length..length + number.len()].copy_from_slice(number);
    length += number.len();
    if length < line.len() {
        line[length] = b'\n';
        length += 1;
    }
    write_bytes(&line[..length]);
}

fn append_u64(buffer: &mut [u8; 160], length: &mut usize, mut value: u64) {
    let mut digits = [0u8; 24];
    let mut start = digits.len();
    if value == 0 {
        start -= 1;
        digits[start] = b'0';
    } else {
        while value > 0 && start > 0 {
            start -= 1;
            digits[start] = b'0' + (value % 10) as u8;
            value /= 10;
        }
    }
    let bytes = &digits[start..];
    let take = bytes.len().min(buffer.len().saturating_sub(*length));
    buffer[*length..*length + take].copy_from_slice(&bytes[..take]);
    *length += take;
}

fn append_signed(buffer: &mut [u8; 160], length: &mut usize, value: i32) {
    if value < 0 && *length < buffer.len() {
        buffer[*length] = b'-';
        *length += 1;
    }
    append_u64(buffer, length, value.unsigned_abs() as u64);
}

fn append_text(buffer: &mut [u8; 160], length: &mut usize, text: &[u8]) {
    let take = text.len().min(buffer.len().saturating_sub(*length));
    buffer[*length..*length + take].copy_from_slice(&text[..take]);
    *length += take;
}

fn log_window_geometry(window_index: u32, content_x: i32, content_y: i32, width: u32, height: u32) {
    let mut line = [0u8; 160];
    let mut length = 0usize;
    append_text(&mut line, &mut length, b"[WINDOW-TEST] Geometry window=");
    append_u64(&mut line, &mut length, u64::from(window_index));
    append_text(&mut line, &mut length, b" x=");
    append_signed(&mut line, &mut length, content_x);
    append_text(&mut line, &mut length, b" y=");
    append_signed(&mut line, &mut length, content_y);
    append_text(&mut line, &mut length, b" w=");
    append_u64(&mut line, &mut length, u64::from(width));
    append_text(&mut line, &mut length, b" h=");
    append_u64(&mut line, &mut length, u64::from(height));
    append_text(&mut line, &mut length, b"\n");
    write_bytes(&line[..length]);
}

fn log_pointer_routed(window_index: u32, kind: u16, button: u32, x: i32, y: i32, scroll: i32) {
    let mut line = [0u8; 160];
    let mut length = 0usize;
    append_text(
        &mut line,
        &mut length,
        b"[WINDOW-TEST] Pointer routed window=",
    );
    append_u64(&mut line, &mut length, u64::from(window_index));
    append_text(&mut line, &mut length, b" kind=");
    append_u64(&mut line, &mut length, u64::from(kind));
    append_text(&mut line, &mut length, b" button=");
    append_u64(&mut line, &mut length, u64::from(button));
    append_text(&mut line, &mut length, b" x=");
    append_signed(&mut line, &mut length, x);
    append_text(&mut line, &mut length, b" y=");
    append_signed(&mut line, &mut length, y);
    append_text(&mut line, &mut length, b" scroll=");
    append_signed(&mut line, &mut length, scroll);
    append_text(&mut line, &mut length, b"\n");
    write_bytes(&line[..length]);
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
    log_line("[WINDOW-TEST] FAILED: panic\n");
    exit_process(1)
}

fn record_call<Req, Resp>(number: u64, request: &Req, response: &mut Resp) -> Result<(), u64> {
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

// ============================================================
// CLIENT SHARED SURFACES
// ============================================================

#[derive(Clone, Copy)]
struct ClientSurface {
    live: bool,
    handle: u64,
    base: u64,
    byte_len: u32,
    width: u32,
    height: u32,
}

impl ClientSurface {
    const EMPTY: Self = Self {
        live: false,
        handle: 0,
        base: 0,
        byte_len: 0,
        width: 0,
        height: 0,
    };
}

#[derive(Clone, Copy)]
struct ClientWindowSurfaces {
    buffers: [ClientSurface; 2],
}

impl ClientWindowSurfaces {
    const EMPTY: Self = Self {
        buffers: [ClientSurface::EMPTY; 2],
    };
}

static mut CLIENT_SURFACES: [ClientWindowSurfaces; CLIENT_WINDOWS] =
    [ClientWindowSurfaces::EMPTY; CLIENT_WINDOWS];

fn create_surface(width: u32, height: u32) -> Option<ClientSurface> {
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
    let mut response = SharedSurfaceCreateResponse {
        header: ResponseHeader::new(STATUS_OK),
        handle: 0,
        base_address: 0,
        byte_len: 0,
        stride: 0,
        surface_id: 0,
        reserved: 0,
    };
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

fn destroy_surface(surface: &mut ClientSurface) {
    if !surface.live {
        return;
    }
    let request = SharedSurfaceUnmapRequest {
        header: RecordHeader::new(size_of::<SharedSurfaceUnmapRequest>() as u32),
        base_address: surface.base,
        byte_len: surface.byte_len,
        reserved: 0,
    };
    let mut response = SharedSurfaceUnmapResponse {
        header: ResponseHeader::new(STATUS_OK),
    };
    let _ = record_call(SYS_SHARED_SURFACE_UNMAP, &request, &mut response);
    let close = HandleCloseRequest {
        header: RecordHeader::new(size_of::<HandleCloseRequest>() as u32),
        handle: surface.handle,
        reserved: 0,
    };
    let mut close_response = HandleCloseResponse {
        header: ResponseHeader::new(STATUS_OK),
    };
    let _ = record_call(SYS_HANDLE_CLOSE, &close, &mut close_response);
    *surface = ClientSurface::EMPTY;
}

fn create_window_surfaces(window_index: usize, width: u32, height: u32) -> bool {
    if window_index >= CLIENT_WINDOWS {
        return false;
    }
    let Some(first) = create_surface(width, height) else {
        log_line("[WINDOW-TEST] FAILED: shared surface allocation failed\n");
        return false;
    };
    let Some(second) = create_surface(width, height) else {
        let mut first = first;
        destroy_surface(&mut first);
        log_line("[WINDOW-TEST] FAILED: second shared surface allocation failed\n");
        return false;
    };
    // Safety: single-task user application.
    unsafe {
        let slot = &mut (*core::ptr::addr_of_mut!(CLIENT_SURFACES))[window_index];
        destroy_surface(&mut slot.buffers[0]);
        destroy_surface(&mut slot.buffers[1]);
        slot.buffers[0] = first;
        slot.buffers[1] = second;
    }
    true
}

fn release_window_surfaces(window_index: usize) {
    if window_index >= CLIENT_WINDOWS {
        return;
    }
    // Safety: single-task user application.
    unsafe {
        let slot = &mut (*core::ptr::addr_of_mut!(CLIENT_SURFACES))[window_index];
        destroy_surface(&mut slot.buffers[0]);
        destroy_surface(&mut slot.buffers[1]);
    }
}

fn window_pixels(window_index: usize, buffer_index: u8) -> Option<&'static mut [u32]> {
    if window_index >= CLIENT_WINDOWS || buffer_index > 1 {
        return None;
    }
    // Safety: the shared-surface mapping is owned by this app for the window
    // lifetime; only the current write buffer is handed to the renderer and
    // the display service only reads the committed buffer in the other slot.
    unsafe {
        let surface =
            (*core::ptr::addr_of!(CLIENT_SURFACES))[window_index].buffers[buffer_index as usize];
        if !surface.live || surface.base == 0 {
            return None;
        }
        let pixels = (surface.width as usize).checked_mul(surface.height as usize)?;
        Some(core::slice::from_raw_parts_mut(
            surface.base as *mut u32,
            pixels,
        ))
    }
}

fn surface_copy(window_index: usize, buffer_index: u8) -> ClientSurface {
    if window_index >= CLIENT_WINDOWS || buffer_index > 1 {
        return ClientSurface::EMPTY;
    }
    // Safety: single-task user application.
    unsafe { (*core::ptr::addr_of!(CLIENT_SURFACES))[window_index].buffers[buffer_index as usize] }
}

// ============================================================
// IPC CLIENT
// ============================================================

struct Client {
    sequence: u32,
    display_handle: u64,
}

impl Client {
    const fn new() -> Self {
        Self {
            sequence: 1,
            display_handle: 0,
        }
    }

    fn next_sequence(&mut self) -> u32 {
        let value = self.sequence;
        self.sequence = self.sequence.wrapping_add(1).max(1);
        value
    }

    fn call_raw(
        &mut self,
        endpoint: u64,
        payload: &[u8],
        transfers: &[(u64, u32)],
        reply_buffer: &mut [u8],
    ) -> Option<usize> {
        if endpoint == 0
            || payload.len() > IPC_BYTES
            || transfers.len() > 4
            || reply_buffer.is_empty()
        {
            return None;
        }
        let mut transfer_array = [HandleTransfer {
            handle: 0,
            rights: 0,
            reserved: 0,
        }; 4];
        for (index, (handle, rights)) in transfers.iter().enumerate() {
            transfer_array[index] = HandleTransfer {
                handle: *handle,
                rights: *rights,
                reserved: 0,
            };
        }
        let ipc = IpcCallRequest {
            header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
            flags: 0,
            handle_count: transfers.len() as u32,
            endpoint_handle: endpoint,
            payload_ptr: payload.as_ptr() as u64,
            payload_len: payload.len() as u32,
            reserved: 0,
            timeout_ticks: 0,
            transfers: transfer_array,
            reply_ptr: reply_buffer.as_mut_ptr() as u64,
            reply_capacity: reply_buffer.len() as u32,
            reserved2: 0,
        };
        let mut response = IpcCallResponse {
            header: ResponseHeader::new(STATUS_OK),
            reply_len: 0,
            reserved: 0,
        };
        let result = unsafe {
            syscall4(
                SYS_IPC_CALL,
                &ipc as *const IpcCallRequest as u64,
                size_of::<IpcCallRequest>() as u64,
                &mut response as *mut IpcCallResponse as u64,
                size_of::<IpcCallResponse>() as u64,
            )
        };
        if is_error(result)
            || response.header.status != STATUS_OK
            || response.reply_len as usize > reply_buffer.len()
        {
            return None;
        }
        Some(response.reply_len as usize)
    }

    fn call(
        &mut self,
        request: &WireRequest,
        transfers: &[(u64, u32)],
        reply_buffer: &mut [u8; IPC_BYTES],
    ) -> Option<WireReply> {
        if self.display_handle == 0 {
            return None;
        }
        let sequence = self.next_sequence();
        let mut payload = [0u8; IPC_BYTES];
        let payload_len = match encode_request(sequence, CLIENT_ID, request, &mut payload) {
            Ok(len) => len,
            Err(_) => {
                log_line("[WINDOW-TEST] FAILED: request encoding error\n");
                return None;
            }
        };
        let reply_len = self.call_raw(
            self.display_handle,
            &payload[..payload_len],
            transfers,
            reply_buffer,
        )?;
        match decode_reply(&reply_buffer[..reply_len]) {
            Ok((_, reply)) => Some(reply),
            Err(_) => {
                log_line("[WINDOW-TEST] FAILED: malformed display reply\n");
                None
            }
        }
    }
}

fn write_u32_le(target: &mut [u8], offset: usize, value: u32) {
    target[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn read_u32_le(source: &[u8], offset: usize) -> Option<u32> {
    let bytes = source.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

/// Acquires the display-service endpoint from the service-manager registry.
///
/// Protocol (coordinator-owned spec): the client creates a temporary endpoint,
/// calls the registry endpoint at handle 0x10001 with a 24-byte
/// `RegistryRequest { magic, version, opcode=1, sequence, arg=DISPLAY, flags }`,
/// transfers the temporary endpoint, then receives the display endpoint handle
/// over that temporary endpoint.
fn acquire_display_endpoint() -> Option<u64> {
    let endpoint_request = EndpointCreateRequest {
        header: RecordHeader::new(size_of::<EndpointCreateRequest>() as u32),
        flags: 0,
        reserved: 0,
    };
    let mut endpoint_response = EndpointCreateResponse {
        header: ResponseHeader::new(STATUS_OK),
        endpoint_handle: 0,
    };
    if record_call(
        SYS_ENDPOINT_CREATE,
        &endpoint_request,
        &mut endpoint_response,
    )
    .is_err()
        || endpoint_response.header.status != STATUS_OK
        || endpoint_response.endpoint_handle == 0
    {
        log_line("[WINDOW-TEST] FAILED: temporary endpoint creation failed\n");
        return None;
    }
    let temp_handle = endpoint_response.endpoint_handle;

    let mut request_payload = [0u8; 24];
    write_u32_le(&mut request_payload, 0, WIRE_MAGIC);
    write_u32_le(&mut request_payload, 4, 1);
    write_u32_le(&mut request_payload, 8, 1); // GET_SERVICE
    write_u32_le(&mut request_payload, 12, 1); // sequence
    write_u32_le(&mut request_payload, 16, SERVICE_ID_DISPLAY as u32);
    write_u32_le(&mut request_payload, 20, 0);
    let mut reply_payload = [0u8; REGISTRY_REPLY_BYTES];
    let mut client = Client::new();
    let Some(reply_len) = client.call_raw(
        REGISTRY_HANDLE,
        &request_payload,
        &[(temp_handle, RIGHT_SEND | RIGHT_TRANSFER)],
        &mut reply_payload,
    ) else {
        close_temp_handle(temp_handle);
        log_line("[WINDOW-TEST] FAILED: registry call failed\n");
        return None;
    };
    let reply_ok = read_u32_le(&reply_payload[..reply_len], 0) == Some(WIRE_MAGIC)
        && read_u32_le(&reply_payload[..reply_len], 4) == Some(1)
        && read_u32_le(&reply_payload[..reply_len], 8) == Some(1)
        && i32::from_le_bytes([
            reply_payload.get(16).copied().unwrap_or(1),
            reply_payload.get(17).copied().unwrap_or(0),
            reply_payload.get(18).copied().unwrap_or(0),
            reply_payload.get(19).copied().unwrap_or(0),
        ]) == STATUS_OK;
    if !reply_ok {
        close_temp_handle(temp_handle);
        log_line("[WINDOW-TEST] FAILED: registry rejected display service request\n");
        return None;
    }

    let receive_request = IpcReceiveRequest {
        header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
        flags: 0,
        reserved: 0,
        endpoint_handle: temp_handle,
        payload_ptr: reply_payload.as_mut_ptr() as u64,
        // The registry sends a small fixed payload with the transferred
        // display endpoint handle, so the receive buffer must have room.
        payload_len: reply_payload.len() as u32,
        reserved2: 0,
        timeout_ticks: 2_000, // bounded 20-second wait at 100 Hz scheduler ticks
    };
    let mut receive = IpcReceiveResponse {
        header: ResponseHeader::new(STATUS_OK),
        reply_handle: 0,
        sender_pid: 0,
        payload_len: 0,
        handle_count: 0,
        installed_handles: [0; 4],
    };
    let result = unsafe {
        syscall4(
            SYS_IPC_RECEIVE,
            &receive_request as *const IpcReceiveRequest as u64,
            size_of::<IpcReceiveRequest>() as u64,
            &mut receive as *mut IpcReceiveResponse as u64,
            size_of::<IpcReceiveResponse>() as u64,
        )
    };
    close_temp_handle(temp_handle);
    if is_error(result)
        || receive.header.status != STATUS_OK
        || receive.handle_count == 0
        || receive.installed_handles[0] == 0
    {
        log_line("[WINDOW-TEST] FAILED: display endpoint delivery failed\n");
        return None;
    }
    Some(receive.installed_handles[0])
}

fn close_temp_handle(handle: u64) {
    if handle == 0 {
        return;
    }
    let request = HandleCloseRequest {
        header: RecordHeader::new(size_of::<HandleCloseRequest>() as u32),
        handle,
        reserved: 0,
    };
    let mut response = HandleCloseResponse {
        header: ResponseHeader::new(STATUS_OK),
    };
    let _ = record_call(SYS_HANDLE_CLOSE, &request, &mut response);
}

fn surface_transfers(window_index: usize) -> Option<[(u64, u32); 2]> {
    let first = surface_copy(window_index, 0);
    let second = surface_copy(window_index, 1);
    if !first.live || !second.live {
        return None;
    }
    let rights = RIGHT_SURFACE_MAP | RIGHT_SURFACE_READ;
    Some([(first.handle, rights), (second.handle, rights)])
}

fn create_window(client: &mut Client, app: &mut WindowTestApp, index: usize, title: &str) -> bool {
    let mut title_bytes = [0u8; WIRE_TITLE_BYTES];
    let bytes = title.as_bytes();
    if bytes.len() > WIRE_TITLE_BYTES {
        return false;
    }
    title_bytes[..bytes.len()].copy_from_slice(bytes);
    let width = 320u32;
    let height = 220u32;
    if !create_window_surfaces(index, width, height) {
        return false;
    }
    let Some(transfers) = surface_transfers(index) else {
        return false;
    };
    let request = WireRequest::CreateWindow {
        role: nova_compositor::wire::WIRE_ROLE_APPLICATION,
        title_len: bytes.len() as u16,
        flags: 0,
        content_width: width,
        content_height: height,
        initial_x: 40 + index as i32 * 360,
        initial_y: 80 + index as i32 * 40,
        title: title_bytes,
    };
    let mut reply_buffer = [0u8; IPC_BYTES];
    let Some(WireReply::Window(geometry)) = client.call(&request, &transfers, &mut reply_buffer)
    else {
        log_line("[WINDOW-TEST] FAILED: window creation rejected\n");
        return false;
    };
    app.apply_geometry(&geometry);
    let map_request = WireRequest::MapWindow {
        window_index: geometry.window_index,
        window_generation: geometry.window_generation,
    };
    let Some(WireReply::Window(mapped)) = client.call(&map_request, &[], &mut reply_buffer) else {
        log_line("[WINDOW-TEST] FAILED: window mapping rejected\n");
        return false;
    };
    app.apply_geometry(&mapped);
    true
}

fn commit_window(
    client: &mut Client,
    app: &mut WindowTestApp,
    index: usize,
    first_key: &mut bool,
) -> bool {
    let window = app.windows[index];
    let width = window.content_width;
    let height = window.content_height;
    if width == 0 || height == 0 {
        return true;
    }
    let buffer_index = window.write_buffer;
    let Some(pixels) = window_pixels(index, buffer_index) else {
        log_line("[WINDOW-TEST] FAILED: shared surface mapping missing\n");
        return false;
    };
    let expected = (width as usize).saturating_mul(height as usize);
    if pixels.len() != expected {
        log_line("[WINDOW-TEST] FAILED: shared surface length mismatch\n");
        return false;
    }
    let surface = surface_copy(index, buffer_index);
    if surface.width != width || surface.height != height {
        log_line("[WINDOW-TEST] FAILED: shared surface dimensions mismatch\n");
        return false;
    }
    if !window.render(pixels, app.scaling) {
        return false;
    }
    let mut damage = [nova_compositor::wire::WireDamageRect::default(); 8];
    damage[0] = nova_compositor::wire::WireDamageRect {
        x: 0,
        y: 0,
        width,
        height,
    };
    let request = WireRequest::CommitFrame {
        window_index: window.index,
        window_generation: window.generation,
        surface_token: window.surface_token,
        sequence: window.sequence + 1,
        damage_count: 1,
        damage,
    };
    let mut reply_buffer = [0u8; IPC_BYTES];
    match client.call(&request, &[], &mut reply_buffer) {
        Some(WireReply::Ack { .. }) => {}
        _ => {
            log_line("[WINDOW-TEST] FAILED: frame commit rejected\n");
            return false;
        }
    }
    app.windows[index].sequence += 1;
    app.windows[index].write_buffer ^= 1;
    app.windows[index].dirty = false;
    if !*first_key {
        *first_key = true;
        log_line("[WINDOW-TEST] Initial frames committed.\n");
    }
    true
}

fn handle_configure_ack(
    client: &mut Client,
    app: &mut WindowTestApp,
    index: usize,
    serial: u32,
    width: u32,
    height: u32,
) -> bool {
    let window = app.windows[index];
    if !create_window_surfaces(index, width, height) {
        return false;
    }
    let Some(transfers) = surface_transfers(index) else {
        return false;
    };
    let request = WireRequest::ConfigureAck {
        window_index: window.index,
        window_generation: window.generation,
        serial,
        content_width: width,
        content_height: height,
    };
    let mut reply_buffer = [0u8; IPC_BYTES];
    let accepted = matches!(
        client.call(&request, &transfers, &mut reply_buffer),
        Some(WireReply::Ack { .. })
    );
    if !accepted {
        log_line("[WINDOW-TEST] FAILED: configure acknowledgement rejected\n");
        return false;
    }
    // The new surfaces may be mapped at another address; refresh the app's
    // cached content dimensions and geometry. The write buffer index and
    // sequence stay aligned with the display server.
    app.windows[index].content_width = width;
    app.windows[index].content_height = height;
    app.windows[index].pending_ack = None;
    app.windows[index].dirty = true;
    log_number("[WINDOW-TEST] Window resized to width ", u64::from(width));
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_line("[WINDOW-TEST] Starting native two-window test application.\n");
    let mut client = Client::new();
    let Some(display_handle) = acquire_display_endpoint() else {
        exit_process(2);
    };
    client.display_handle = display_handle;
    log_line("[WINDOW-TEST] Display service endpoint acquired.\n");

    let mut app = WindowTestApp::new();
    let mut reply_buffer = [0u8; IPC_BYTES];

    let hello = WireRequest::Hello {
        protocol_version: WIRE_VERSION,
        client_kind: 1,
        flags: 0,
    };
    if !matches!(
        client.call(&hello, &[], &mut reply_buffer),
        Some(WireReply::Hello { .. })
    ) {
        log_line("[WINDOW-TEST] FAILED: display service handshake failed\n");
        exit_process(2);
    }
    if !create_window(&mut client, &mut app, 0, "NOVA Test Window One")
        || !create_window(&mut client, &mut app, 1, "NOVA Test Window Two")
    {
        exit_process(3);
    }
    log_line("[WINDOW-TEST] Two windows created and mapped.\n");
    for window in &app.windows {
        log_window_geometry(
            window.index,
            window.content_x,
            window.content_y,
            window.content_width,
            window.content_height,
        );
    }

    let mut first_frame_logged = false;
    for index in 0..CLIENT_WINDOWS {
        if !commit_window(&mut client, &mut app, index, &mut first_frame_logged) {
            exit_process(4);
        }
    }
    if first_frame_logged {
        log_line("[WINDOW-TEST] First frames committed.\n");
    }

    let mut poll_rounds = 0u32;
    let mut exited = false;
    let mut key_logged = false;
    let mut pointer_logged = false;
    let mut timer_logged = false;
    while !exited {
        let poll_request = WireRequest::PollEvents { max_events: 4 };
        let (count, events) = match client.call(&poll_request, &[], &mut reply_buffer) {
            Some(WireReply::PollEvents { count, events }) => (count, events),
            Some(_) => exit_process(5),
            None => exit_process(5),
        };
        let mut handled_any = false;
        for event in events.into_iter().take(count as usize).flatten() {
            handled_any = true;
            match event {
                WireEvent::Focused {
                    window_index,
                    focused,
                    ..
                } => {
                    if focused {
                        log_number(
                            "[WINDOW-TEST] Focus gained window=",
                            u64::from(window_index),
                        );
                    } else {
                        log_number("[WINDOW-TEST] Focus lost window=", u64::from(window_index));
                    }
                }
                WireEvent::Key {
                    window_index,
                    key,
                    modifiers,
                    ..
                } => {
                    if !key_logged {
                        key_logged = true;
                        log_line("[WINDOW-TEST] Key event received.\n");
                    }
                    log_number("[WINDOW-TEST] Key routed window=", u64::from(window_index));
                    log_number("[WINDOW-TEST] Key code=", u64::from(key));
                    log_number("[WINDOW-TEST] Key modifiers=", u64::from(modifiers));
                }
                WireEvent::Pointer {
                    window_index,
                    kind,
                    button,
                    x,
                    y,
                    scroll,
                    ..
                } => {
                    if !pointer_logged {
                        pointer_logged = true;
                        log_line("[WINDOW-TEST] Pointer event received.\n");
                    }
                    log_pointer_routed(window_index, kind, button, x, y, scroll);
                }
                WireEvent::CloseRequested {
                    window_index,
                    window_generation,
                } => {
                    let destroy = WireRequest::DestroyWindow {
                        window_index,
                        window_generation,
                    };
                    let _ = client.call(&destroy, &[], &mut reply_buffer);
                    if let Some(window) = app.windows.get(window_index as usize) {
                        if window.index == window_index {
                            release_window_surfaces(window_index as usize);
                            log_number(
                                "[WINDOW-TEST] Window closed index ",
                                u64::from(window_index),
                            );
                        }
                    }
                }
                _ => {}
            }
            let action = app.handle_event(event);
            if action.exit_requested || app.both_closed() {
                exited = true;
                break;
            }
            for index in 0..CLIENT_WINDOWS {
                if action.dirty_windows & (1 << index) != 0 && !app.windows[index].closed {
                    if let Some((serial, width, height)) = app.windows[index].pending_ack {
                        if !handle_configure_ack(
                            &mut client,
                            &mut app,
                            index,
                            serial,
                            width,
                            height,
                        ) {
                            exit_process(6);
                        }
                    }
                    if !app.windows[index].mapped {
                        continue;
                    }
                    if !commit_window(&mut client, &mut app, index, &mut first_frame_logged) {
                        exit_process(6);
                    }
                }
            }
            if let Some(target) = action.focus_switch_requested {
                if let Some(window) = app.windows.get(target) {
                    if window.mapped {
                        log_number(
                            "[WINDOW-TEST] Focus switch requested window=",
                            u64::from(window.index),
                        );
                        let focus = WireRequest::FocusWindow {
                            window_index: window.index,
                            window_generation: window.generation,
                        };
                        let _ = client.call(&focus, &[], &mut reply_buffer);
                    }
                }
            }
        }
        poll_rounds = poll_rounds.wrapping_add(1);
        if !handled_any && poll_rounds % 32 == 0 && !app.both_closed() {
            let dirty = app.advance_timer();
            let mut drew = false;
            for index in 0..CLIENT_WINDOWS {
                if dirty & (1 << index) != 0
                    && app.windows[index].dirty
                    && app.windows[index].mapped
                    && !app.windows[index].closed
                {
                    if !commit_window(&mut client, &mut app, index, &mut first_frame_logged) {
                        exit_process(7);
                    }
                    drew = true;
                }
            }
            if drew && !timer_logged {
                timer_logged = true;
                log_line("[WINDOW-TEST] Timer update committed.\n");
            }
        }
        let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
    }
    for index in 0..CLIENT_WINDOWS {
        release_window_surfaces(index);
    }
    log_line("[WINDOW-TEST] Both windows closed cleanly.\n");
    exit_process(0)
}

#[allow(dead_code)]
fn _documented_constants() {
    let _: u64 = INPUT_STATUS_REQUEST_BYTES;
    let _: u64 = INPUT_STATUS_RESPONSE_BYTES;
    let _: u64 = SURFACE_FORMAT_XRGB8888 as u64;
    let _: u64 = SYS_UPTIME_INFO;
    let _: u64 = STATUS_TIMEOUT as u64;
    let _: u64 = REGISTRY_MAX_MESSAGE_BYTES as u64;
    let _: u32 = SYS_IPC_RECEIVE as u32;
}
