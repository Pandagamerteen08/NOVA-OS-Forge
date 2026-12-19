//! Trusted ring-3 NOVA display, compositor and window-manager service.
//!
//! The service owns the kernel framebuffer surface and input queues, accepts
//! bounded versioned compositor requests over one receive endpoint, maps
//! client graphics shared surfaces read-only, composites windows into a
//! kernel shared surface used as the full-screen software output buffer, and
//! presents bounded rectangles through `SYS_SURFACE_PRESENT`.
//!
//! No pixels are copied through IPC. The service never implements a desktop
//! shell: there is no taskbar, dock, launcher, panel or workspace UI.

#![no_std]
#![no_main]

use core::arch::asm;
use core::cell::UnsafeCell;
use core::mem::size_of;
use core::panic::PanicInfo;

use nova_compositor::input::{KeyRoute, PointerReport};
use nova_compositor::protocol::WindowId;
use nova_compositor::server::{DisplayServer, SurfaceBackend};
use nova_compositor::wire::{
    WIRE_MAGIC, WIRE_MAX_RECORD_BYTES, WIRE_STATUS_BUFFER, WIRE_STATUS_INVALID_ARGUMENT,
    WIRE_STATUS_INVALID_STATE, WIRE_STATUS_LIMIT, WIRE_STATUS_PERMISSION, WIRE_VERSION, WireReply,
    WireRequest, decode_reply, decode_request, encode_reply,
};
use nova_syscall::key as abi_key;
use nova_syscall::{
    ABI_RECORD_VERSION, ERROR_STATE, HandleCloseRequest, HandleCloseResponse, INPUT_POLL_KEYBOARD,
    INPUT_POLL_POINTER, InputPollRequest, InputPollResponse, IpcReceiveRequest, IpcReceiveResponse,
    IpcReplyRequest, IpcReplyResponse, KeyEventRecord, MAX_IPC_PAYLOAD_BYTES, MODIFIER_ALT,
    MODIFIER_CAPS_LOCK, MODIFIER_CTRL, MODIFIER_SHIFT, POINTER_BUTTON_LEFT, POINTER_BUTTON_MIDDLE,
    POINTER_BUTTON_RIGHT, PointerEventRecord, RecordHeader, ResponseHeader, STATUS_OK,
    STATUS_TIMEOUT, SURFACE_FORMAT_XRGB8888, SURFACE_INFO_BYTES, SURFACE_PRESENT_BYTES, SYS_EXIT,
    SYS_GETPPID, SYS_HANDLE_CLOSE, SYS_INPUT_POLL, SYS_IPC_RECEIVE, SYS_IPC_REPLY,
    SYS_SHARED_SURFACE_CREATE, SYS_SHARED_SURFACE_INFO, SYS_SHARED_SURFACE_MAP,
    SYS_SHARED_SURFACE_UNMAP, SYS_SURFACE_INFO, SYS_SURFACE_PRESENT, SYS_UPTIME_INFO, SYS_WRITE,
    SYS_YIELD, SharedSurfaceCreateRequest, SharedSurfaceCreateResponse, SharedSurfaceInfoRequest,
    SharedSurfaceInfoResponse, SharedSurfaceMapRequest, SharedSurfaceMapResponse,
    SharedSurfaceUnmapRequest, SharedSurfaceUnmapResponse, SurfaceInfo, SurfacePresent, UptimeInfo,
    is_error,
};
use nova_ui::event::PunctuationKey;
use nova_ui::{Key, Modifiers, Point, PointerButton};

/// Kernel receive endpoint handle granted to the display service.
const DISPLAY_ENDPOINT_HANDLE: u64 = 0x0001_0001;
/// Maximum IPC request/reply record bytes used by the display wire protocol.
const IPC_RECORD_BYTES: usize = WIRE_MAX_RECORD_BYTES;
/// Largest rectangle accepted by one kernel surface-present call.
const MAX_PRESENT_PIXELS: usize = 16_384;
/// Kernel limit for shared mappings per address space (output surface uses 1).
const KERNEL_SHARED_MAPPINGS: usize = 12;
/// One mapping is reserved for the service's full-screen output surface.
const CLIENT_MAPPING_BUDGET: usize = KERNEL_SHARED_MAPPINGS - 1;
/// Maximum live window tracking entries (matches compositor policy).
const MAX_WINDOWS: usize = 4;
/// Maximum clients tracked for PID-to-client-ID binding.
const MAX_CLIENTS: usize = 8;
/// Bounded close timeout for unresponsive client windows.
const CLOSE_TIMEOUT_MS: u64 = 5_000;

// ============================================================
// SYSCALL WRAPPERS
// ============================================================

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

fn log_text(text: &str) {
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

fn log_hex(prefix: &str, value: u64) {
    let prefix = prefix.as_bytes();
    let mut line = [0u8; 160];
    if prefix.len() + 18 > line.len() {
        return;
    }
    line[..prefix.len()].copy_from_slice(prefix);
    let mut length = prefix.len();
    line[length..length + 2].copy_from_slice(b"0x");
    length += 2;
    let mut digits = [0u8; 16];
    for index in 0..16 {
        let shift = (15 - index) * 4;
        let nibble = ((value >> shift) & 0xf) as u8;
        digits[index] = if nibble < 10 {
            b'0' + nibble
        } else {
            b'a' + (nibble - 10)
        };
    }
    line[length..length + 16].copy_from_slice(&digits);
    length += 16;
    if length < line.len() {
        line[length] = b'\n';
        length += 1;
    }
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
    log_text("[DISPLAY] FAILED: panic\n");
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
// SHARED-SURFACE HELPERS
// ============================================================

#[derive(Clone, Copy)]
struct MappedBuffer {
    live: bool,
    handle: u64,
    base: u64,
    byte_len: u32,
    width: u32,
    height: u32,
}

impl MappedBuffer {
    const EMPTY: Self = Self {
        live: false,
        handle: 0,
        base: 0,
        byte_len: 0,
        width: 0,
        height: 0,
    };
}

fn close_handle(handle: u64) {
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

fn unmap_buffer(buffer: &MappedBuffer) {
    if !buffer.live {
        return;
    }
    if buffer.base != 0 {
        let request = SharedSurfaceUnmapRequest {
            header: RecordHeader::new(size_of::<SharedSurfaceUnmapRequest>() as u32),
            base_address: buffer.base,
            byte_len: buffer.byte_len,
            reserved: 0,
        };
        let mut response = SharedSurfaceUnmapResponse {
            header: ResponseHeader::new(STATUS_OK),
        };
        let _ = record_call(SYS_SHARED_SURFACE_UNMAP, &request, &mut response);
    }
    close_handle(buffer.handle);
}

fn create_shared_surface(width: u32, height: u32) -> Option<(u64, u64, u32)> {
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
    if record_call(SYS_SHARED_SURFACE_CREATE, &request, &mut response).is_err()
        || response.header.status != STATUS_OK
        || response.handle == 0
        || response.base_address == 0
    {
        return None;
    }
    Some((response.handle, response.base_address, response.byte_len))
}

fn map_read_only_surface(handle: u64, width: u32, height: u32) -> Option<MappedBuffer> {
    if handle == 0 {
        return None;
    }
    let info_request = SharedSurfaceInfoRequest {
        header: RecordHeader::new(size_of::<SharedSurfaceInfoRequest>() as u32),
        handle,
    };
    let mut info = SharedSurfaceInfoResponse {
        header: ResponseHeader::new(STATUS_OK),
        width: 0,
        height: 0,
        format: 0,
        stride: 0,
        byte_len: 0,
        surface_id: 0,
    };
    if record_call(SYS_SHARED_SURFACE_INFO, &info_request, &mut info).is_err()
        || info.header.status != STATUS_OK
        || info.format != SURFACE_FORMAT_XRGB8888
        || info.width != width
        || info.height != height
        || info.stride != width.saturating_mul(4)
    {
        close_handle(handle);
        return None;
    }
    let expected = (width as usize).checked_mul(height as usize)?;
    if expected == 0
        || (info.byte_len as usize) < expected.checked_mul(4)?
        || info.byte_len > (1280u32 * 768u32 * 4)
    {
        close_handle(handle);
        return None;
    }
    let map_request = SharedSurfaceMapRequest {
        header: RecordHeader::new(size_of::<SharedSurfaceMapRequest>() as u32),
        handle,
        flags: 0,
        reserved: 0,
    };
    let mut mapped = SharedSurfaceMapResponse {
        header: ResponseHeader::new(STATUS_OK),
        base_address: 0,
        byte_len: 0,
        reserved: 0,
    };
    if record_call(SYS_SHARED_SURFACE_MAP, &map_request, &mut mapped).is_err()
        || mapped.header.status != STATUS_OK
        || mapped.base_address == 0
        || mapped.byte_len < info.byte_len
    {
        close_handle(handle);
        return None;
    }
    Some(MappedBuffer {
        live: true,
        handle,
        base: mapped.base_address,
        byte_len: mapped.byte_len,
        width,
        height,
    })
}

fn cleanup_buffers(buffers: &[MappedBuffer; 2]) {
    for buffer in buffers {
        unmap_buffer(buffer);
    }
}

// ============================================================
// SHARED-SURFACE BACKEND
// ============================================================

const MAX_SURFACE_RECORDS: usize = 8;
const MAX_RETIRED_PER_SURFACE: usize = 6;

#[derive(Clone, Copy)]
struct SurfaceRecord {
    live: bool,
    token: u32,
    active: [MappedBuffer; 2],
    retired: [MappedBuffer; MAX_RETIRED_PER_SURFACE],
    retired_len: usize,
}

impl SurfaceRecord {
    const EMPTY: Self = Self {
        live: false,
        token: 0,
        active: [MappedBuffer::EMPTY; 2],
        retired: [MappedBuffer::EMPTY; MAX_RETIRED_PER_SURFACE],
        retired_len: 0,
    };
}

/// Bounded graphics shared-surface backend.
struct Backend {
    records: UnsafeCell<[SurfaceRecord; MAX_SURFACE_RECORDS]>,
}

// Safety: the display service is a single-core, single-task ring-3 process.
// All mutation of `records` happens from that one task, never concurrently.
unsafe impl Sync for Backend {}

impl Backend {
    const fn new() -> Self {
        Self {
            records: UnsafeCell::new([SurfaceRecord::EMPTY; MAX_SURFACE_RECORDS]),
        }
    }

    fn records_ptr(&self) -> *mut [SurfaceRecord; MAX_SURFACE_RECORDS] {
        self.records.get()
    }

    fn live_mapping_count(&self) -> usize {
        let mut count = 0usize;
        // Safety: single-task service; no concurrent access to the registry.
        unsafe {
            for record in (*self.records_ptr()).iter().filter(|record| record.live) {
                count += record.active.iter().filter(|buffer| buffer.live).count();
                count += record.retired[..record.retired_len]
                    .iter()
                    .filter(|buffer| buffer.live)
                    .count();
            }
        }
        count
    }

    fn register(&self, token: u32, buffers: [MappedBuffer; 2]) -> bool {
        if token == 0 {
            cleanup_buffers(&buffers);
            return false;
        }
        // Safety: single-task service; no concurrent access to the registry.
        unsafe {
            let records = &mut *self.records_ptr();
            if let Some(existing) = records
                .iter_mut()
                .find(|record| record.live && record.token == token)
            {
                // Duplicate token: reject rather than leaking old mappings.
                let _ = existing;
                cleanup_buffers(&buffers);
                return false;
            }
            let Some(slot) = records.iter_mut().find(|record| !record.live) else {
                cleanup_buffers(&buffers);
                return false;
            };
            *slot = SurfaceRecord {
                live: true,
                token,
                active: buffers,
                retired: [MappedBuffer::EMPTY; MAX_RETIRED_PER_SURFACE],
                retired_len: 0,
            };
            true
        }
    }

    fn rename_token(&self, old_token: u32, new_token: u32) -> bool {
        if old_token == new_token {
            return true;
        }
        if new_token == 0 {
            return false;
        }
        // Safety: single-task service; no concurrent access to the registry.
        unsafe {
            let records = &mut *self.records_ptr();
            let Some(old_index) = records
                .iter()
                .position(|record| record.live && record.token == old_token)
            else {
                return false;
            };
            if records
                .iter()
                .any(|record| record.live && record.token == new_token)
            {
                return false;
            }
            let Some(new_index) = records.iter().position(|record| !record.live) else {
                return false;
            };
            let mut moved = records[old_index];
            moved.token = new_token;
            records[new_index] = moved;
            records[old_index] = SurfaceRecord::EMPTY;
            true
        }
    }

    fn replace_active(&self, token: u32, buffers: [MappedBuffer; 2]) -> bool {
        // Safety: single-task service; no concurrent access to the registry.
        unsafe {
            let records = &mut *self.records_ptr();
            let Some(record) = records
                .iter_mut()
                .find(|record| record.live && record.token == token)
            else {
                cleanup_buffers(&buffers);
                return false;
            };
            if record.retired_len + 2 > MAX_RETIRED_PER_SURFACE {
                cleanup_buffers(&buffers);
                return false;
            }
            for old in record.active {
                if old.live {
                    record.retired[record.retired_len] = old;
                    record.retired_len += 1;
                }
            }
            record.active = buffers;
            true
        }
    }

    fn release_retired(&self, token: u32) {
        // Safety: single-task service; no concurrent access to the registry.
        unsafe {
            let records = &mut *self.records_ptr();
            let Some(record) = records
                .iter_mut()
                .find(|record| record.live && record.token == token)
            else {
                return;
            };
            for index in 0..record.retired_len {
                let buffer = record.retired[index];
                if buffer.live {
                    unmap_buffer(&buffer);
                    record.retired[index] = MappedBuffer::EMPTY;
                }
            }
            record.retired_len = 0;
        }
    }

    fn remove_token(&self, token: u32) {
        // Safety: single-task service; no concurrent access to the registry.
        unsafe {
            let records = &mut *self.records_ptr();
            let Some(record) = records
                .iter_mut()
                .find(|record| record.live && record.token == token)
            else {
                return;
            };
            for buffer in record.active {
                unmap_buffer(&buffer);
            }
            for index in 0..record.retired_len {
                let buffer = record.retired[index];
                if buffer.live {
                    unmap_buffer(&buffer);
                }
            }
            *record = SurfaceRecord::EMPTY;
        }
    }

    fn remove_all(&self) {
        // Safety: single-task service; no concurrent access to the registry.
        unsafe {
            let records = &mut *self.records_ptr();
            for record in records.iter_mut() {
                if !record.live {
                    continue;
                }
                for buffer in record.active {
                    unmap_buffer(&buffer);
                }
                for index in 0..record.retired_len {
                    let buffer = record.retired[index];
                    if buffer.live {
                        unmap_buffer(&buffer);
                    }
                }
                *record = SurfaceRecord::EMPTY;
            }
        }
    }
}

impl SurfaceBackend for Backend {
    fn pixels(
        &self,
        surface_token: u32,
        buffer_index: u8,
        expected_pixels: usize,
    ) -> Option<&[u32]> {
        if surface_token == 0 || buffer_index > 1 || expected_pixels == 0 {
            return None;
        }
        // Safety: single-task service; registry metadata is only mutated
        // between compositor operations, and mapped pixel pages stay valid
        // until the buffer is retired after the compositor drops its frame.
        unsafe {
            let records = &*self.records_ptr();
            let record = records
                .iter()
                .find(|record| record.live && record.token == surface_token)?;
            let buffer = record.active[buffer_index as usize];
            if !buffer.live || buffer.base == 0 {
                return None;
            }
            let expected = (buffer.width as usize).checked_mul(buffer.height as usize)?;
            if expected != expected_pixels
                || (buffer.byte_len as usize) < expected.checked_mul(4)?
            {
                return None;
            }
            Some(core::slice::from_raw_parts(
                buffer.base as *const u32,
                expected,
            ))
        }
    }
}

static BACKEND: Backend = Backend::new();
static mut SERVER: Option<DisplayServer<'static, Backend>> = None;

fn server_mut() -> &'static mut DisplayServer<'static, Backend> {
    // Safety: single-task display service initializes SERVER once before the
    // loop and never calls this recursively while holding a server borrow.
    unsafe {
        match (*core::ptr::addr_of_mut!(SERVER)).as_mut() {
            Some(server) => server,
            None => {
                log_text("[DISPLAY] FAILED: server not initialized\n");
                exit_process(2);
            }
        }
    }
}

// ============================================================
// SERVICE STATE
// ============================================================

#[derive(Clone, Copy)]
struct ServiceWindow {
    live: bool,
    window_index: u32,
    window_generation: u32,
    client_id: u32,
    surface_token: u32,
    width: u32,
    height: u32,
}

impl ServiceWindow {
    const EMPTY: Self = Self {
        live: false,
        window_index: 0,
        window_generation: 0,
        client_id: 0,
        surface_token: 0,
        width: 0,
        height: 0,
    };
}

#[derive(Clone, Copy)]
struct ClientBinding {
    pid: u64,
    client_id: u32,
}

impl ClientBinding {
    const EMPTY: Self = Self {
        pid: 0,
        client_id: 0,
    };
}

static mut SERVICE_WINDOWS: [ServiceWindow; MAX_WINDOWS] = [ServiceWindow::EMPTY; MAX_WINDOWS];
static mut CLIENT_BINDINGS: [ClientBinding; MAX_CLIENTS] = [ClientBinding::EMPTY; MAX_CLIENTS];
static mut OUTPUT_HANDLE: u64 = 0;
static mut OUTPUT_BASE: u64 = 0;
static mut OUTPUT_BYTE_LEN: u32 = 0;
static mut OUTPUT_WIDTH: u32 = 0;
static mut OUTPUT_HEIGHT: u32 = 0;
static mut PARENT_PID: u64 = 0;
static mut CURSOR_X: i32 = 0;
static mut CURSOR_Y: i32 = 0;
static mut PREVIOUS_BUTTONS: u8 = 0;
static mut FRAME_COUNTER: u32 = 0;
static mut KEY_EVENT_COUNT: u32 = 0;
static mut POINTER_EVENT_COUNT: u32 = 0;
static mut CLOCK_FALLBACK_MS: u64 = 0;

#[repr(align(16))]
struct AlignedRequest([u8; IPC_RECORD_BYTES]);

static mut REQUEST_BUFFER: AlignedRequest = AlignedRequest([0; IPC_RECORD_BYTES]);

fn windows() -> *mut [ServiceWindow; MAX_WINDOWS] {
    core::ptr::addr_of_mut!(SERVICE_WINDOWS)
}

fn clients() -> *mut [ClientBinding; MAX_CLIENTS] {
    core::ptr::addr_of_mut!(CLIENT_BINDINGS)
}

fn find_window_mut(index: u32, generation: u32) -> Option<&'static mut ServiceWindow> {
    // Safety: single-task display service.
    unsafe {
        let table = &mut *windows();
        table.iter_mut().find(|entry| {
            entry.live
                && entry.window_index == index
                && (generation == 0 || entry.window_generation == generation)
        })
    }
}

fn window_slot_mut(entry: &mut ServiceWindow) -> bool {
    if let Some(slot) = unsafe {
        (&mut *windows()).iter_mut().find(|candidate| {
            !candidate.live
                || (candidate.window_index == entry.window_index
                    && candidate.window_generation == entry.window_generation)
        })
    } {
        *slot = *entry;
        true
    } else {
        false
    }
}

fn remove_window_entry(index: u32, generation: u32) {
    // Safety: single-task display service.
    unsafe {
        let table = &mut *windows();
        if let Some(slot) = table.iter_mut().find(|entry| {
            entry.live && entry.window_index == index && entry.window_generation == generation
        }) {
            if slot.surface_token != 0 {
                BACKEND.remove_token(slot.surface_token);
            }
            *slot = ServiceWindow::EMPTY;
        }
    }
}

fn cleanup_client(client_id: u32, disconnect: bool) {
    if disconnect {
        let _ = server_mut().client_disconnected(client_id);
    }
    // Clean every window and surface belonging to this client after the
    // compositor has dropped its frames.
    // Safety: single-task display service.
    unsafe {
        let table = &mut *windows();
        for slot in table.iter_mut() {
            if slot.live && slot.client_id == client_id {
                if slot.surface_token != 0 {
                    BACKEND.remove_token(slot.surface_token);
                }
                *slot = ServiceWindow::EMPTY;
            }
        }
        let bindings = &mut *clients();
        for binding in bindings.iter_mut() {
            if binding.client_id == client_id {
                *binding = ClientBinding::EMPTY;
            }
        }
    }
}

fn bind_client(pid: u64, requested_client_id: u32, header_client_id: u32) -> Option<u32> {
    if pid == 0 {
        return None;
    }
    // Safety: single-task display service.
    unsafe {
        let bindings = &mut *clients();
        if let Some(existing) = bindings
            .iter()
            .find(|entry| entry.pid == pid && entry.pid != 0)
        {
            if header_client_id != 0 && header_client_id != existing.client_id {
                return None;
            }
            return Some(existing.client_id);
        }
        let client_id = if header_client_id != 0 {
            if header_client_id > MAX_CLIENTS as u32 {
                return None;
            }
            // Another live process already owns this ID.
            if bindings
                .iter()
                .any(|entry| entry.pid != 0 && entry.client_id == header_client_id)
            {
                return None;
            }
            header_client_id
        } else {
            requested_client_id
        };
        if client_id == 0 || client_id > MAX_CLIENTS as u32 {
            return None;
        }
        let Some(slot) = bindings.iter_mut().find(|entry| entry.pid == 0) else {
            return None;
        };
        *slot = ClientBinding { pid, client_id };
        Some(client_id)
    }
}

// ============================================================
// CLOCK AND OUTPUT
// ============================================================

fn current_ms() -> u64 {
    let mut uptime = UptimeInfo {
        available: 0,
        reserved0: 0,
        seconds: 0,
        subsecond_millis: 0,
        reserved1: 0,
        tsc_hz: 0,
        reserved2: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_UPTIME_INFO,
            &raw mut uptime as u64,
            UPTIME_INFO_BYTES_CONST,
            0,
            0,
        )
    };
    if result == 0 && uptime.available != 0 {
        uptime
            .seconds
            .saturating_mul(1000)
            .saturating_add(u64::from(uptime.subsecond_millis))
    } else {
        // Safety: single-task display service.
        unsafe {
            CLOCK_FALLBACK_MS = CLOCK_FALLBACK_MS.saturating_add(10);
            CLOCK_FALLBACK_MS
        }
    }
}

const UPTIME_INFO_BYTES_CONST: u64 = 40;

fn output_slice() -> Option<&'static mut [u32]> {
    // Safety: single-task display service owns the output shared surface
    // mapping for its whole lifetime.
    unsafe {
        if OUTPUT_BASE == 0 || OUTPUT_WIDTH == 0 || OUTPUT_HEIGHT == 0 {
            return None;
        }
        let pixels = (OUTPUT_WIDTH as usize).checked_mul(OUTPUT_HEIGHT as usize)?;
        Some(core::slice::from_raw_parts_mut(
            OUTPUT_BASE as *mut u32,
            pixels,
        ))
    }
}

const CURSOR_HEIGHT: i32 = 18;
const CURSOR_WIDTH: i32 = 12;
const CURSOR_SHAPE: [u16; CURSOR_HEIGHT as usize] = [
    0b1000_0000_0000,
    0b1100_0000_0000,
    0b1110_0000_0000,
    0b1111_0000_0000,
    0b1111_1000_0000,
    0b1111_1100_0000,
    0b1111_1110_0000,
    0b1111_1111_0000,
    0b1111_1111_1000,
    0b1111_1111_1100,
    0b1111_1111_1110,
    0b1111_1110_0000,
    0b1111_0110_0000,
    0b1110_0011_0000,
    0b1100_0011_0000,
    0b1000_0001_1000,
    0b0000_0001_1000,
    0b0000_0001_1000,
];

fn draw_cursor(output: &mut [u32], width: u32, height: u32) {
    let cursor_x = unsafe { CURSOR_X };
    let cursor_y = unsafe { CURSOR_Y };
    for (row, shape) in CURSOR_SHAPE.iter().enumerate() {
        for column in 0..CURSOR_WIDTH {
            if shape & (1u16 << (CURSOR_WIDTH as u16 - 1 - column as u16)) == 0 {
                continue;
            }
            let x = cursor_x + column;
            let y = cursor_y + row as i32;
            if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
                continue;
            }
            let index = (y as u32 * width + x as u32) as usize;
            if let Some(pixel) = output.get_mut(index) {
                *pixel = 0x00ff_ffff;
            }
        }
    }
}

fn present_output(output: &[u32], width: u32, height: u32) -> bool {
    let max_rows = (MAX_PRESENT_PIXELS / width.max(1) as usize).max(1) as u32;
    let mut y = 0u32;
    while y < height {
        let rows = (height - y).min(max_rows);
        let offset = (y as usize).saturating_mul(width as usize);
        let count = (rows as usize).saturating_mul(width as usize);
        if offset.saturating_add(count) > output.len() {
            return false;
        }
        let descriptor = SurfacePresent {
            x: 0,
            y,
            width,
            height: rows,
            pixels: output[offset..].as_ptr() as u64,
            flags: 0,
            reserved: 0,
        };
        let result = unsafe {
            syscall4(
                SYS_SURFACE_PRESENT,
                &raw const descriptor as u64,
                SURFACE_PRESENT_BYTES,
                0,
                0,
            )
        };
        if is_error(result) || result != 0 {
            log_hex("[DISPLAY] FAILED: surface present error ", result);
            return false;
        }
        y += rows;
    }
    true
}

fn render_and_present() -> bool {
    let Some(output) = output_slice() else {
        log_text("[DISPLAY] FAILED: output buffer unavailable\n");
        return false;
    };
    let width = unsafe { OUTPUT_WIDTH };
    let height = unsafe { OUTPUT_HEIGHT };
    if server_mut().render(output).is_err() {
        log_text("[DISPLAY] FAILED: compositor render error\n");
        return false;
    }
    draw_cursor(output, width, height);
    if !present_output(output, width, height) {
        return false;
    }
    // Safety: single-task display service.
    unsafe {
        FRAME_COUNTER = FRAME_COUNTER.wrapping_add(1);
    }
    true
}

// ============================================================
// INPUT ROUTING
// ============================================================

fn modifiers_from_byte(bits: u8) -> Modifiers {
    Modifiers {
        shift: bits & MODIFIER_SHIFT != 0,
        ctrl: bits & MODIFIER_CTRL != 0,
        alt: bits & MODIFIER_ALT != 0,
        meta: false,
        caps_lock: bits & MODIFIER_CAPS_LOCK != 0,
    }
}

fn map_key(code: u16) -> Option<Key> {
    match code {
        abi_key::A..=abi_key::Z => Some(Key::Letter((code - abi_key::A) as u8)),
        abi_key::DIGIT0..=abi_key::DIGIT9 => Some(Key::Digit((code - abi_key::DIGIT0) as u8)),
        abi_key::ENTER => Some(Key::Enter),
        abi_key::ESCAPE => Some(Key::Escape),
        abi_key::BACKSPACE => Some(Key::Backspace),
        abi_key::TAB => Some(Key::Tab),
        abi_key::SPACE => Some(Key::Space),
        abi_key::ARROW_UP => Some(Key::ArrowUp),
        abi_key::ARROW_DOWN => Some(Key::ArrowDown),
        abi_key::ARROW_LEFT => Some(Key::ArrowLeft),
        abi_key::ARROW_RIGHT => Some(Key::ArrowRight),
        abi_key::HOME => Some(Key::Home),
        abi_key::END => Some(Key::End),
        abi_key::DELETE => Some(Key::Delete),
        abi_key::F1..=abi_key::F12 => Some(Key::Function((code - abi_key::F1 + 1) as u8)),
        abi_key::MINUS => Some(Key::Punctuation(PunctuationKey::Minus)),
        abi_key::EQUAL => Some(Key::Punctuation(PunctuationKey::Equal)),
        abi_key::LEFT_BRACKET => Some(Key::Punctuation(PunctuationKey::LeftBracket)),
        abi_key::RIGHT_BRACKET => Some(Key::Punctuation(PunctuationKey::RightBracket)),
        abi_key::BACKSLASH => Some(Key::Punctuation(PunctuationKey::Backslash)),
        abi_key::SEMICOLON => Some(Key::Punctuation(PunctuationKey::Semicolon)),
        abi_key::APOSTROPHE => Some(Key::Punctuation(PunctuationKey::Apostrophe)),
        abi_key::GRAVE => Some(Key::Punctuation(PunctuationKey::Grave)),
        abi_key::COMMA => Some(Key::Punctuation(PunctuationKey::Comma)),
        abi_key::PERIOD => Some(Key::Punctuation(PunctuationKey::Period)),
        abi_key::SLASH => Some(Key::Punctuation(PunctuationKey::Slash)),
        _ => None,
    }
}

fn focused_index() -> Option<u16> {
    server_mut().focused_window_id().map(|id| id.index)
}

fn append_bounded(line: &mut [u8; 96], len: &mut usize, bytes: &[u8]) {
    let take = bytes.len().min(line.len().saturating_sub(*len));
    line[*len..*len + take].copy_from_slice(&bytes[..take]);
    *len += take;
}

fn log_focus(source: &str) {
    let mut line = [0u8; 96];
    let mut len = 0usize;
    append_bounded(&mut line, &mut len, b"[DISPLAY] focus ");
    match focused_index() {
        Some(index) => {
            append_bounded(&mut line, &mut len, b"window=");
            let mut digits = [0u8; 12];
            let mut start = digits.len();
            let mut value = u64::from(index);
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
            append_bounded(&mut line, &mut len, &digits[start..]);
        }
        None => append_bounded(&mut line, &mut len, b"none"),
    }
    append_bounded(&mut line, &mut len, b" source=");
    append_bounded(&mut line, &mut len, source.as_bytes());
    append_bounded(&mut line, &mut len, b"\n");
    if let Ok(text) = core::str::from_utf8(&line[..len]) {
        log_text(text);
    }
}

fn log_pointer_report(report: PointerReport) {
    if report.focus_changed {
        log_focus("pointer");
    }
    if let Some(event) = report.app_event {
        log_number(
            "[DISPLAY] pointer routed window=",
            u64::from(event.window.index),
        );
        log_text(match event.kind {
            nova_compositor::input::PointerEventKind::Down => "[DISPLAY] pointer kind=down\n",
            nova_compositor::input::PointerEventKind::Move => "[DISPLAY] pointer kind=move\n",
            nova_compositor::input::PointerEventKind::Up => "[DISPLAY] pointer kind=up\n",
            nova_compositor::input::PointerEventKind::Scroll => "[DISPLAY] pointer kind=scroll\n",
        });
    }
    if report.close_requested {
        log_text("[DISPLAY] pointer close requested\n");
    }
}

fn inject_key_event(event: KeyEventRecord, now_ms: u64) -> bool {
    if event.pressed == 0 {
        return false;
    }
    if event.code == abi_key::SHORTCUT_CLOSE_TERMINAL {
        let closed = server_mut().request_close_focused(now_ms);
        if closed {
            log_text("[DISPLAY] input key Ctrl+Alt+Q close requested\n");
        }
        return closed;
    }
    if event.code == abi_key::SHORTCUT_FOCUS_TERMINAL {
        // Terminal is a separate full-screen application outside window mode;
        // this shortcut is intentionally not routed to client windows.
        log_text("[DISPLAY] input key Ctrl+Alt+T ignored in window mode\n");
        return false;
    }
    let Some(key) = map_key(event.code) else {
        return false;
    };
    let modifiers = modifiers_from_byte(event.modifiers);
    let before = focused_index();
    let route = server_mut().inject_key(key, modifiers);
    if focused_index() != before {
        log_focus("key");
    }
    match route {
        KeyRoute::Application { window, .. } => {
            log_number("[DISPLAY] key routed window=", u64::from(window.index));
        }
        KeyRoute::Unrouted => log_text("[DISPLAY] key unrouted\n"),
        KeyRoute::SystemShortcut(_) | KeyRoute::TrustedCredential => {}
    }
    // Drain system events so applications can never observe them.
    while server_mut().poll_system_event().is_some() {}
    // Safety: single-task display service.
    unsafe {
        KEY_EVENT_COUNT = KEY_EVENT_COUNT.wrapping_add(1);
    }
    !matches!(route, KeyRoute::Unrouted)
}

fn pointer_button(bit: u8) -> Option<PointerButton> {
    match bit {
        POINTER_BUTTON_LEFT => Some(PointerButton::Primary),
        POINTER_BUTTON_RIGHT => Some(PointerButton::Secondary),
        POINTER_BUTTON_MIDDLE => Some(PointerButton::Middle),
        _ => None,
    }
}

fn inject_pointer_event(event: PointerEventRecord, now_ms: u64) -> bool {
    let width = unsafe { OUTPUT_WIDTH as i32 };
    let height = unsafe { OUTPUT_HEIGHT as i32 };
    if width <= 0 || height <= 0 {
        return false;
    }
    // Safety: single-task display service.
    let (mut x, mut y, previous) = unsafe { (CURSOR_X, CURSOR_Y, PREVIOUS_BUTTONS) };
    if event.dx != 0 || event.dy != 0 {
        x = x.saturating_add(i32::from(event.dx)).clamp(0, width - 1);
        y = y.saturating_add(i32::from(event.dy)).clamp(0, height - 1);
        unsafe {
            CURSOR_X = x;
            CURSOR_Y = y;
        }
        log_number("[DISPLAY] pointer moved x=", x as u64);
        log_number("[DISPLAY] pointer moved y=", y as u64);
        let report = server_mut().inject_pointer_move(Point::new(x, y));
        if report.app_event.is_some() || report.focus_changed || report.captured_released {
            log_pointer_report(report);
        }
    }
    let buttons = event.buttons;
    for bit in [
        POINTER_BUTTON_LEFT,
        POINTER_BUTTON_RIGHT,
        POINTER_BUTTON_MIDDLE,
    ] {
        let Some(button) = pointer_button(bit) else {
            continue;
        };
        let was_down = previous & bit != 0;
        let is_down = buttons & bit != 0;
        if !was_down && is_down {
            let report = server_mut().inject_pointer_down(Point::new(x, y), button);
            log_pointer_report(report);
        } else if was_down && !is_down {
            let report = server_mut().inject_pointer_up(Point::new(x, y), button, now_ms);
            log_pointer_report(report);
        }
    }
    if event.wheel != 0 {
        let report = server_mut().inject_pointer_scroll(Point::new(x, y), i32::from(event.wheel));
        log_pointer_report(report);
    }
    unsafe {
        PREVIOUS_BUTTONS = buttons;
        POINTER_EVENT_COUNT = POINTER_EVENT_COUNT.wrapping_add(1);
    }
    true
}

fn poll_input(now_ms: u64) -> bool {
    let mut changed = false;
    let request = InputPollRequest {
        header: RecordHeader::new(size_of::<InputPollRequest>() as u32),
        flags: 0,
        reserved: 0,
    };
    // The hardware queue can hold many events; drain a bounded batch each loop.
    for _ in 0..16 {
        let mut response = InputPollResponse {
            header: ResponseHeader::new(STATUS_OK),
            flags: 0,
            keyboard_ready: 0,
            mouse_ready: 0,
            reserved0: 0,
            reserved1: 0,
            keyboard: KeyEventRecord {
                code: 0,
                pressed: 0,
                modifiers: 0,
                reserved: 0,
            },
            pointer: PointerEventRecord {
                dx: 0,
                dy: 0,
                buttons: 0,
                wheel: 0,
                reserved: 0,
            },
        };
        if record_call(SYS_INPUT_POLL, &request, &mut response).is_err()
            || response.header.status != STATUS_OK
        {
            break;
        }
        if response.flags == 0 {
            break;
        }
        if response.flags & INPUT_POLL_KEYBOARD != 0 && inject_key_event(response.keyboard, now_ms)
        {
            changed = true;
        }
        if response.flags & INPUT_POLL_POINTER != 0
            && inject_pointer_event(response.pointer, now_ms)
        {
            changed = true;
        }
    }
    changed
}

// ============================================================
// IPC REQUEST HANDLING
// ============================================================

fn send_reply(receive: &IpcReceiveResponse, payload: &[u8]) -> bool {
    if receive.reply_handle == 0 {
        return true;
    }
    let request = IpcReplyRequest {
        header: RecordHeader::new(size_of::<IpcReplyRequest>() as u32),
        flags: 0,
        reserved: 0,
        reply_handle: receive.reply_handle,
        payload_ptr: payload.as_ptr() as u64,
        payload_len: payload.len() as u32,
        reserved2: 0,
    };
    let mut response = IpcReplyResponse {
        header: ResponseHeader::new(STATUS_OK),
        delivered: 0,
        reserved: 0,
    };
    if record_call(SYS_IPC_REPLY, &request, &mut response).is_err() {
        log_text("[DISPLAY] FAILED: reply syscall error\n");
        return false;
    }
    response.header.status == STATUS_OK
}

fn wire_error_reply(
    sequence: u32,
    client_id: u32,
    opcode: u16,
    status: i32,
    out: &mut [u8],
) -> Option<usize> {
    encode_reply(
        sequence,
        client_id,
        opcode,
        &WireReply::Error { status },
        out,
    )
    .ok()
}

fn reject_transferred_handles(receive: &IpcReceiveResponse) {
    for index in 0..(receive.handle_count as usize).min(MAX_TRANSFER_HANDLES_CONST) {
        close_handle(receive.installed_handles[index]);
    }
}

const MAX_TRANSFER_HANDLES_CONST: usize = 4;

fn map_transferred_pair(
    receive: &IpcReceiveResponse,
    width: u32,
    height: u32,
) -> Result<[MappedBuffer; 2], i32> {
    if receive.handle_count != 2 {
        reject_transferred_handles(receive);
        return Err(WIRE_STATUS_INVALID_ARGUMENT);
    }
    if width < 64 || height < 48 || width > 1280 || height > 768 {
        reject_transferred_handles(receive);
        return Err(WIRE_STATUS_INVALID_ARGUMENT);
    }
    if BACKEND.live_mapping_count() + 2 > CLIENT_MAPPING_BUDGET {
        reject_transferred_handles(receive);
        return Err(WIRE_STATUS_LIMIT);
    }
    let first = match map_read_only_surface(receive.installed_handles[0], width, height) {
        Some(buffer) => buffer,
        None => {
            close_handle(receive.installed_handles[1]);
            return Err(WIRE_STATUS_BUFFER);
        }
    };
    match map_read_only_surface(receive.installed_handles[1], width, height) {
        Some(second) => Ok([first, second]),
        None => {
            unmap_buffer(&first);
            return Err(WIRE_STATUS_BUFFER);
        }
    }
}

fn handle_shutdown(receive: &IpcReceiveResponse) -> ! {
    let mut out = [0u8; 24];
    out[0..4].copy_from_slice(&WIRE_MAGIC.to_le_bytes());
    out[4..6].copy_from_slice(&WIRE_VERSION.to_le_bytes());
    out[6..8].copy_from_slice(&0x7fffu16.to_le_bytes());
    out[8..12].copy_from_slice(&0i32.to_le_bytes());
    out[12..16].copy_from_slice(&0u32.to_le_bytes());
    out[16..20].copy_from_slice(&0u32.to_le_bytes());
    out[20..24].copy_from_slice(&0u32.to_le_bytes());
    let _ = send_reply(receive, &out);
    log_text("[DISPLAY] shutdown clean\n");
    if let Some(output) = output_slice() {
        let _ = output;
    }
    BACKEND.remove_all();
    cleanup_client_bindings();
    let output_handle = unsafe { OUTPUT_HANDLE };
    let output_base = unsafe { OUTPUT_BASE };
    let output_len = unsafe { OUTPUT_BYTE_LEN };
    if output_base != 0 {
        let buffer = MappedBuffer {
            live: true,
            handle: output_handle,
            base: output_base,
            byte_len: output_len,
            width: 0,
            height: 0,
        };
        unmap_buffer(&buffer);
    }
    exit_process(0)
}

fn cleanup_client_bindings() {
    // Safety: single-task display service.
    unsafe {
        let bindings = &mut *clients();
        for binding in bindings.iter_mut() {
            *binding = ClientBinding::EMPTY;
        }
    }
}

fn process_message(receive: &IpcReceiveResponse, payload: &[u8], now_ms: u64) -> bool {
    let mut out = [0u8; IPC_RECORD_BYTES];
    let (header, request) = match decode_request(payload) {
        Ok(parsed) => parsed,
        Err(_) => {
            log_text("[DISPLAY] malformed wire request rejected\n");
            reject_transferred_handles(receive);
            if let Some(length) = wire_error_reply(0, 0, 0, WIRE_STATUS_INVALID_ARGUMENT, &mut out)
            {
                let _ = send_reply(receive, &out[..length]);
            }
            return false;
        }
    };

    let Some(client_id) = bind_client(receive.sender_pid, 1, header.client_id) else {
        log_text("[DISPLAY] client binding rejected\n");
        reject_transferred_handles(receive);
        if let Some(length) = wire_error_reply(
            header.sequence,
            header.client_id,
            header.opcode,
            WIRE_STATUS_PERMISSION,
            &mut out,
        ) {
            let _ = send_reply(receive, &out[..length]);
        }
        return false;
    };

    let focus_before = focused_index();
    let mut dirty = false;
    match request {
        WireRequest::Hello { .. } => {
            if header.client_id != 0 && header.client_id != client_id {
                log_text("[DISPLAY] client ID mismatch rejected\n");
                return false;
            }
            // Check whether this is the first binding for logging.
            let first_for_pid = unsafe {
                (*clients())
                    .iter()
                    .filter(|entry| entry.pid == receive.sender_pid)
                    .count()
                    == 1
            };
            if first_for_pid {
                log_number("[DISPLAY] client connected PID ", receive.sender_pid);
            }
            reject_transferred_handles(receive);
            let length = match server_mut().handle_wire(client_id, payload, now_ms, &mut out) {
                Ok(length) => length,
                Err(_) => {
                    let Some(length) = wire_error_reply(
                        header.sequence,
                        client_id,
                        header.opcode,
                        WIRE_STATUS_INVALID_ARGUMENT,
                        &mut out,
                    ) else {
                        return false;
                    };
                    length
                }
            };
            return send_reply(receive, &out[..length]);
        }
        WireRequest::CreateWindow {
            content_width,
            content_height,
            ..
        } => {
            let buffers = match map_transferred_pair(receive, content_width, content_height) {
                Ok(buffers) => buffers,
                Err(status) => {
                    if let Some(length) = wire_error_reply(
                        header.sequence,
                        client_id,
                        header.opcode,
                        status,
                        &mut out,
                    ) {
                        let _ = send_reply(receive, &out[..length]);
                    }
                    return false;
                }
            };
            let length = match server_mut().handle_wire(client_id, payload, now_ms, &mut out) {
                Ok(length) => length,
                Err(_) => {
                    cleanup_buffers(&buffers);
                    if let Some(length) = wire_error_reply(
                        header.sequence,
                        client_id,
                        header.opcode,
                        WIRE_STATUS_INVALID_ARGUMENT,
                        &mut out,
                    ) {
                        let _ = send_reply(receive, &out[..length]);
                    }
                    return false;
                }
            };
            let geometry = match decode_reply(&out[..length]) {
                Ok((_, WireReply::Window(geometry))) => geometry,
                _ => {
                    cleanup_buffers(&buffers);
                    return send_reply(receive, &out[..length]);
                }
            };
            if !BACKEND.register(geometry.surface_token, buffers) {
                log_text("[DISPLAY] FAILED: surface registry full\n");
                let destroy = WireRequest::DestroyWindow {
                    window_index: geometry.window_index,
                    window_generation: geometry.window_generation,
                };
                let mut destroy_payload = [0u8; IPC_RECORD_BYTES];
                if let Ok(destroy_len) = nova_compositor::wire::encode_request(
                    0,
                    client_id,
                    &destroy,
                    &mut destroy_payload,
                ) {
                    let _ = server_mut().handle_wire(
                        client_id,
                        &destroy_payload[..destroy_len],
                        now_ms,
                        &mut out,
                    );
                }
                if let Some(length) = wire_error_reply(
                    header.sequence,
                    client_id,
                    header.opcode,
                    WIRE_STATUS_LIMIT,
                    &mut out,
                ) {
                    let _ = send_reply(receive, &out[..length]);
                }
                return false;
            }
            let entry = ServiceWindow {
                live: true,
                window_index: geometry.window_index,
                window_generation: geometry.window_generation,
                client_id,
                surface_token: geometry.surface_token,
                width: content_width,
                height: content_height,
            };
            let mut entry = entry;
            let _ = window_slot_mut(&mut entry);
            log_number(
                "[DISPLAY] window created index ",
                u64::from(geometry.window_index),
            );
            dirty = true;
            let delivered = send_reply(receive, &out[..length]);
            if !delivered {
                cleanup_client(client_id, true);
            }
            delivered
        }
        WireRequest::MapWindow {
            window_index,
            window_generation,
        } => {
            reject_transferred_handles(receive);
            let length = match server_mut().handle_wire(client_id, payload, now_ms, &mut out) {
                Ok(length) => length,
                Err(_) => {
                    if let Some(length) = wire_error_reply(
                        header.sequence,
                        client_id,
                        header.opcode,
                        WIRE_STATUS_INVALID_ARGUMENT,
                        &mut out,
                    ) {
                        let _ = send_reply(receive, &out[..length]);
                    }
                    return false;
                }
            };
            if let Ok((_, WireReply::Window(geometry))) = decode_reply(&out[..length]) {
                if let Some(entry) = find_window_mut(window_index, window_generation) {
                    if entry.surface_token != geometry.surface_token {
                        if BACKEND.rename_token(entry.surface_token, geometry.surface_token) {
                            entry.surface_token = geometry.surface_token;
                        } else {
                            log_text("[DISPLAY] FAILED: token rename error\n");
                        }
                    }
                    log_number("[DISPLAY] window mapped index ", u64::from(window_index));
                    dirty = true;
                }
            }
            send_reply(receive, &out[..length])
        }
        WireRequest::UnmapWindow {
            window_index,
            window_generation,
        } => {
            reject_transferred_handles(receive);
            let length = match server_mut().handle_wire(client_id, payload, now_ms, &mut out) {
                Ok(length) => length,
                Err(_) => {
                    if let Some(length) = wire_error_reply(
                        header.sequence,
                        client_id,
                        header.opcode,
                        WIRE_STATUS_INVALID_ARGUMENT,
                        &mut out,
                    ) {
                        let _ = send_reply(receive, &out[..length]);
                    }
                    return false;
                }
            };
            if let Ok((_, WireReply::Window(geometry))) = decode_reply(&out[..length]) {
                if let Some(entry) = find_window_mut(window_index, window_generation) {
                    if entry.surface_token != geometry.surface_token
                        && BACKEND.rename_token(entry.surface_token, geometry.surface_token)
                    {
                        entry.surface_token = geometry.surface_token;
                    }
                }
                dirty = true;
            }
            send_reply(receive, &out[..length])
        }
        WireRequest::DestroyWindow {
            window_index,
            window_generation,
        } => {
            reject_transferred_handles(receive);
            let length = match server_mut().handle_wire(client_id, payload, now_ms, &mut out) {
                Ok(length) => length,
                Err(_) => {
                    if let Some(length) = wire_error_reply(
                        header.sequence,
                        client_id,
                        header.opcode,
                        WIRE_STATUS_INVALID_ARGUMENT,
                        &mut out,
                    ) {
                        let _ = send_reply(receive, &out[..length]);
                    }
                    return false;
                }
            };
            let success = matches!(decode_reply(&out[..length]), Ok((_, WireReply::Ack { .. })));
            if success {
                remove_window_entry(window_index, window_generation);
                log_number("[DISPLAY] window destroyed index ", u64::from(window_index));
                dirty = true;
            }
            send_reply(receive, &out[..length])
        }
        WireRequest::ConfigureAck {
            window_index,
            window_generation,
            content_width,
            content_height,
            ..
        } => {
            let needs_surfaces = find_window_mut(window_index, window_generation)
                .map(|entry| entry.width != content_width || entry.height != content_height)
                .unwrap_or(false);
            let new_buffers = if needs_surfaces || receive.handle_count == 2 {
                if receive.handle_count != 2 {
                    reject_transferred_handles(receive);
                    if let Some(length) = wire_error_reply(
                        header.sequence,
                        client_id,
                        header.opcode,
                        WIRE_STATUS_INVALID_ARGUMENT,
                        &mut out,
                    ) {
                        let _ = send_reply(receive, &out[..length]);
                    }
                    return false;
                }
                match map_transferred_pair(receive, content_width, content_height) {
                    Ok(buffers) => Some(buffers),
                    Err(status) => {
                        if let Some(length) = wire_error_reply(
                            header.sequence,
                            client_id,
                            header.opcode,
                            status,
                            &mut out,
                        ) {
                            let _ = send_reply(receive, &out[..length]);
                        }
                        return false;
                    }
                }
            } else {
                reject_transferred_handles(receive);
                None
            };
            let length = match server_mut().handle_wire(client_id, payload, now_ms, &mut out) {
                Ok(length) => length,
                Err(_) => {
                    if let Some(buffers) = &new_buffers {
                        cleanup_buffers(buffers);
                    }
                    if let Some(length) = wire_error_reply(
                        header.sequence,
                        client_id,
                        header.opcode,
                        WIRE_STATUS_INVALID_ARGUMENT,
                        &mut out,
                    ) {
                        let _ = send_reply(receive, &out[..length]);
                    }
                    return false;
                }
            };
            let success = matches!(decode_reply(&out[..length]), Ok((_, WireReply::Ack { .. })));
            if success {
                if let Some(buffers) = new_buffers {
                    if let Some(entry) = find_window_mut(window_index, window_generation) {
                        if BACKEND.replace_active(entry.surface_token, buffers) {
                            entry.width = content_width;
                            entry.height = content_height;
                            log_number("[DISPLAY] window resized index ", u64::from(window_index));
                            dirty = true;
                        } else {
                            log_text("[DISPLAY] FAILED: resize mapping limit\n");
                        }
                    } else {
                        cleanup_buffers(&buffers);
                    }
                } else if let Some(entry) = find_window_mut(window_index, window_generation) {
                    if entry.width == content_width && entry.height == content_height {
                        dirty = true;
                    }
                }
            } else if let Some(buffers) = &new_buffers {
                cleanup_buffers(buffers);
            }
            send_reply(receive, &out[..length])
        }
        WireRequest::CommitFrame {
            window_index,
            surface_token,
            ..
        } => {
            reject_transferred_handles(receive);
            let length = match server_mut().handle_wire(client_id, payload, now_ms, &mut out) {
                Ok(length) => length,
                Err(_) => {
                    if let Some(length) = wire_error_reply(
                        header.sequence,
                        client_id,
                        header.opcode,
                        WIRE_STATUS_INVALID_ARGUMENT,
                        &mut out,
                    ) {
                        let _ = send_reply(receive, &out[..length]);
                    }
                    return false;
                }
            };
            let success = matches!(decode_reply(&out[..length]), Ok((_, WireReply::Ack { .. })));
            if success {
                BACKEND.release_retired(surface_token);
                log_number("[DISPLAY] frame committed window ", u64::from(window_index));
                dirty = true;
            }
            send_reply(receive, &out[..length])
        }
        _ => {
            reject_transferred_handles(receive);
            let length = match server_mut().handle_wire(client_id, payload, now_ms, &mut out) {
                Ok(length) => length,
                Err(_) => {
                    if let Some(length) = wire_error_reply(
                        header.sequence,
                        client_id,
                        header.opcode,
                        WIRE_STATUS_INVALID_ARGUMENT,
                        &mut out,
                    ) {
                        let _ = send_reply(receive, &out[..length]);
                    }
                    return false;
                }
            };
            match decode_reply(&out[..length]) {
                Ok((_, WireReply::Error { .. })) => {}
                Ok(_) => dirty = true,
                Err(_) => {}
            }
            send_reply(receive, &out[..length])
        }
    };

    if focused_index() != focus_before {
        log_focus("request");
    }
    if dirty {
        let _ = render_and_present();
    }
    true
}

fn receive_one(timeout_ticks: u64, now_ms: u64) -> Option<bool> {
    let request_payload_ptr = unsafe {
        let buffer = &mut *core::ptr::addr_of_mut!(REQUEST_BUFFER);
        buffer.0.as_mut_ptr()
    };
    let receive_request = IpcReceiveRequest {
        header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
        flags: 0,
        reserved: 0,
        endpoint_handle: DISPLAY_ENDPOINT_HANDLE,
        payload_ptr: request_payload_ptr as u64,
        payload_len: IPC_RECORD_BYTES as u32,
        reserved2: 0,
        timeout_ticks,
    };
    let mut receive = IpcReceiveResponse {
        header: ResponseHeader::new(STATUS_OK),
        reply_handle: 0,
        sender_pid: 0,
        payload_len: 0,
        handle_count: 0,
        installed_handles: [0; MAX_TRANSFER_HANDLES_CONST],
    };
    if record_call(SYS_IPC_RECEIVE, &receive_request, &mut receive).is_err() {
        return None;
    }
    if receive.header.status == STATUS_TIMEOUT {
        return Some(false);
    }
    if receive.header.status != STATUS_OK {
        log_text("[DISPLAY] FAILED: IPC receive error\n");
        return None;
    }
    if receive.payload_len as usize > IPC_RECORD_BYTES
        || receive.handle_count as usize > MAX_TRANSFER_HANDLES_CONST
    {
        reject_transferred_handles(&receive);
        log_text("[DISPLAY] FAILED: oversized IPC message\n");
        return Some(false);
    }
    let mut incoming = [0u8; IPC_RECORD_BYTES];
    let length = receive.payload_len as usize;
    // Safety: the kernel copied exactly `payload_len` bytes into the static
    // request buffer after validating the destination range.
    unsafe {
        let source = &*core::ptr::addr_of!(REQUEST_BUFFER);
        incoming[..length].copy_from_slice(&source.0[..length]);
    }
    // Shutdown control from the parent supervisor/service manager.
    if length >= 24
        && u32::from_le_bytes([incoming[0], incoming[1], incoming[2], incoming[3]]) == WIRE_MAGIC
        && u16::from_le_bytes([incoming[4], incoming[5]]) == WIRE_VERSION
        && u16::from_le_bytes([incoming[6], incoming[7]]) == 0x7fff
    {
        if receive.sender_pid == unsafe { PARENT_PID } {
            handle_shutdown(&receive);
        }
        log_text("[DISPLAY] shutdown control rejected from non-parent process\n");
        reject_transferred_handles(&receive);
        let mut out = [0u8; 24];
        if let Some(length) = wire_error_reply(0, 0, 0x7fff, WIRE_STATUS_PERMISSION, &mut out) {
            let _ = send_reply(&receive, &out[..length]);
        }
        return Some(false);
    }
    let delivered = process_message(&receive, &incoming[..length], now_ms);
    if !delivered {
        // The reply path failed (typically a dead caller). Remove that
        // client's windows so stale surfaces can never be rendered.
        let client_id = unsafe {
            (*clients())
                .iter()
                .find(|entry| entry.pid == receive.sender_pid && entry.pid != 0)
                .map(|entry| entry.client_id)
                .unwrap_or(0)
        };
        if client_id != 0 {
            log_number("[DISPLAY] client disconnected PID ", receive.sender_pid);
            cleanup_client(client_id, true);
        }
    }
    Some(delivered)
}

fn cleanup_expired_windows(expired: usize) {
    if expired == 0 {
        return;
    }
    // Safety: single-task display service.
    unsafe {
        let table = &mut *windows();
        for slot in table.iter_mut() {
            if !slot.live {
                continue;
            }
            let id = WindowId {
                index: slot.window_index as u16,
                generation: slot.window_generation,
            };
            if server_mut().compositor().outer_rect(id).is_none() {
                if slot.surface_token != 0 {
                    BACKEND.remove_token(slot.surface_token);
                }
                *slot = ServiceWindow::EMPTY;
            }
        }
    }
}

// ============================================================
// ENTRY POINT
// ============================================================

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[DISPLAY] Service starting.\n");
    unsafe {
        PARENT_PID = syscall4(SYS_GETPPID, 0, 0, 0, 0);
    }

    let mut info = SurfaceInfo {
        width: 0,
        height: 0,
        format: 0,
        bytes_per_pixel: 0,
        max_present_pixels: 0,
        reserved: [0; 3],
    };
    let result = unsafe {
        syscall4(
            SYS_SURFACE_INFO,
            &raw mut info as u64,
            SURFACE_INFO_BYTES,
            0,
            0,
        )
    };
    if is_error(result) || result != 0 {
        log_hex("[DISPLAY] FAILED: surface ownership unavailable ", result);
        exit_process(3);
    }
    if info.format != SURFACE_FORMAT_XRGB8888
        || info.bytes_per_pixel != 4
        || info.width < 320
        || info.height < 240
        || info.width > 1280
        || info.height > 768
    {
        log_text("[DISPLAY] FAILED: unsupported framebuffer geometry\n");
        exit_process(4);
    }

    let Some((output_handle, output_base, output_byte_len)) =
        create_shared_surface(info.width, info.height)
    else {
        log_text("[DISPLAY] FAILED: cannot allocate output shared surface\n");
        exit_process(5);
    };
    unsafe {
        OUTPUT_HANDLE = output_handle;
        OUTPUT_BASE = output_base;
        OUTPUT_BYTE_LEN = output_byte_len;
        OUTPUT_WIDTH = info.width;
        OUTPUT_HEIGHT = info.height;
        CURSOR_X = (info.width / 2) as i32;
        CURSOR_Y = (info.height / 2) as i32;
    }
    log_number("[DISPLAY] surface width ", u64::from(info.width));

    match DisplayServer::new(info.width, info.height, &BACKEND) {
        Ok(server) => unsafe {
            *core::ptr::addr_of_mut!(SERVER) = Some(server);
        },
        Err(_) => {
            log_text("[DISPLAY] FAILED: compositor initialization error\n");
            exit_process(6);
        }
    }

    // Present the neutral background and cursor immediately so the screen is
    // valid before any client connects.
    if !render_and_present() {
        exit_process(7);
    }
    log_text("[DISPLAY] started\n");

    loop {
        let now_ms = current_ms();
        let mut dirty = poll_input(now_ms);

        // Bounded non-blocking receive: at most one tick (~10 ms) wait.
        if receive_one(1, now_ms).is_none() {
            // A syscall-level receive error leaves the loop alive unless the
            // endpoint itself is gone; the next iteration retries safely.
            let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
            continue;
        }

        let expired = server_mut().tick(now_ms, CLOSE_TIMEOUT_MS).unwrap_or(0);
        if expired > 0 {
            log_number("[DISPLAY] close timeout expired windows ", expired as u64);
            cleanup_expired_windows(expired);
            dirty = true;
        }

        if dirty && !render_and_present() {
            log_text("[DISPLAY] WARNING: frame present failed\n");
        }
    }
}

// Keep unused imports referenced so protocol constants stay documented in
// this service and Clippy does not flag them.
#[allow(dead_code)]
fn _documented_constants() {
    let _: u64 = MAX_IPC_PAYLOAD_BYTES as u64;
    let _: u64 = WIRE_STATUS_INVALID_STATE as u64;
    let _: u64 = ABI_RECORD_VERSION as u64;
    let _: u64 = ERROR_STATE;
    let _: u64 = CLIENT_MAPPING_BUDGET as u64;
}
