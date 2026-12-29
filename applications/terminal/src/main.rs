//! Native NOVA Terminal user-space application.
//!
//! This ring-3 binary links the host-tested `nova_terminal` core and talks to
//! the kernel only through the bounded NOVA syscall ABI. It renders a 128x48
//! text grid with Spleen 8x16 glyphs into XRGB8888 bands and presents each
//! dirty band through `SYS_SURFACE_PRESENT`. It never accesses framebuffer
//! memory or device registers directly.

#![no_std]
#![no_main]
#![allow(unexpected_cfgs)]

use core::arch::asm;
use core::mem::{MaybeUninit, size_of};
use core::panic::PanicInfo;
use core::ptr::addr_of_mut;

use nova_syscall::key as key_code;
use nova_syscall::{
    ABI_RECORD_VERSION, EndpointCreateRequest, EndpointCreateResponse, HandleCloseRequest,
    HandleCloseResponse, HandleTransfer, IpcCallRequest, IpcCallResponse, IpcReceiveRequest,
    IpcReceiveResponse, KEY_EVENT_BYTES, KeyEventRecord, MAX_PROCESS_SNAPSHOT, MAX_TRANSFER_HANDLES,
    MEMORY_FLAG_FRAMES, MEMORY_FLAG_HEAP, MEMORY_INFO_BYTES, MODIFIER_ALT, MODIFIER_CAPS_LOCK,
    MODIFIER_CTRL, MODIFIER_SHIFT, MemoryInfo, PROCESS_SNAPSHOT_BYTES, ProcessInfo, ProcessSnapshot,
    RIGHT_SEND, RIGHT_TRANSFER, RecordHeader, SERVICE_ID_LOGGING, STATUS_INVALID_ARGUMENT,
    STATUS_OK, SYS_ENDPOINT_CREATE, SYS_EXIT, SYS_GETPID, SYS_HANDLE_CLOSE, SYS_IPC_CALL,
    SYS_IPC_RECEIVE, SYS_KEY_READ, SYS_MEMORY_INFO, SYS_PROCESS_INFO, SYS_SURFACE_INFO,
    SYS_SURFACE_PRESENT, SYS_SYSTEM_INFO, SYS_UPTIME_INFO, SYS_VERSION, SYS_WRITE, SYS_YIELD,
    SURFACE_FORMAT_XRGB8888, SURFACE_INFO_BYTES, SURFACE_PRESENT_BYTES, SYSTEM_INFO_BYTES,
    SurfaceInfo, SurfacePresent, SystemInfo, UPTIME_INFO_BYTES, UptimeInfo, VERSION_VALUE,
    ipc_call_retry_busy, is_error,
};
use nova_terminal::font::{FONT_HEIGHT, FONT_WIDTH, glyph};
use nova_terminal::screen::{ATTR_ACCENT, ATTR_DEFAULT, ATTR_DIM, ATTR_ERROR};
use nova_terminal::{
    EditKey, KeyOutcome, MAX_PROCESS_ENTRIES, MemoryData, ProcessData, ProcessListData,
    SCREEN_COLS, SCREEN_ROWS, Session, SystemData, TerminalInfo, UptimeData, commands, find,
    parse,
};

const SCREEN_WIDTH: usize = SCREEN_COLS * FONT_WIDTH;
const SCREEN_HEIGHT: usize = SCREEN_ROWS * FONT_HEIGHT;
const BAND_PIXEL_HEIGHT: usize = FONT_HEIGHT;
const BAND_COUNT: usize = SCREEN_ROWS;
const BAND_PIXEL_COUNT: usize = SCREEN_WIDTH * BAND_PIXEL_HEIGHT;
const CELL_COUNT: usize = SCREEN_COLS * SCREEN_ROWS;

const COLOR_BACKGROUND: u32 = 0x0009_0e1c;
const COLOR_TEXT: u32 = 0x00f0_f5ff;
const COLOR_ACCENT: u32 = 0x0037_a0ff;
const COLOR_DIM: u32 = 0x0091_a5c3;
const COLOR_ERROR: u32 = 0x00ff_6e6e;

static mut SESSION: Session = Session::new();
static mut PREVIOUS_CELLS: [u16; CELL_COUNT] = [0; CELL_COUNT];
static mut BEFORE_CELLS: [u16; CELL_COUNT] = [0; CELL_COUNT];
static mut BAND_PIXELS: [u32; BAND_PIXEL_COUNT] = [0; BAND_PIXEL_COUNT];
static mut SCREEN_VALID: bool = false;
static mut PREVIOUS_CURSOR: (usize, usize) = (usize::MAX, usize::MAX);

#[inline]
unsafe fn syscall(number: u64, a: u64, b: u64, c: u64) -> u64 {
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
            lateout("rcx") _,
            lateout("r8") _,
            lateout("r9") _,
            lateout("r10") _,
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
        let result = unsafe { syscall(SYS_WRITE, pointer, length as u64, 0) };

        if is_error(result) {
            return;
        }

        offset += length;
    }
}

fn log_text(text: &str) {
    write_bytes(text.as_bytes());
}

fn log_newline() {
    write_bytes(b"\n");
}

fn log_number(value: u64) {
    let mut buffer = [0u8; 24];
    let mut index = buffer.len();
    let mut current = value;

    if current == 0 {
        index -= 1;
        buffer[index] = b'0';
    } else {
        while current > 0 && index > 0 {
            index -= 1;
            buffer[index] = b'0' + (current % 10) as u8;
            current /= 10;
        }
    }

    write_bytes(&buffer[index..]);
}

fn log_hex(value: u64) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut buffer = [b'0'; 16];
    let mut current = value;

    for index in (0..16).rev() {
        buffer[index] = DIGITS[(current & 0xf) as usize];
        current >>= 4;
    }

    write_bytes(b"0x");
    write_bytes(&buffer);
}

fn exit_process(code: u64) -> ! {
    let _ = unsafe { syscall(SYS_EXIT, code, 0, 0) };

    loop {
        // Safety: halting in ring 3 would fault; spin only if SYS_EXIT ever
        // returned, which the kernel never does.
        unsafe { asm!("pause", options(nomem, nostack)) };
    }
}

// ============================================================
// RUNTIME LOGGING CLIENT
// ============================================================

const REGISTRY_HANDLE: u64 = 0x0001_0001;
const RUNTIME_LOG_MAGIC: u32 = 0x4C52_564E;
const RUNTIME_LOG_VERSION: u32 = 1;
const RUNTIME_LOG_OP_LOG: u32 = 1;
const RUNTIME_LOG_COMPONENT_MAX: usize = 24;
const RUNTIME_LOG_MESSAGE_MAX: usize = 400;
const REGISTRY_MAGIC: u32 = 0x4156_4F4E;
const REGISTRY_VERSION: u32 = 1;
const REGISTRY_GET_SERVICE: u32 = 1;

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

static mut TERMINAL_LOG_ENDPOINT: u64 = 0;
static mut TERMINAL_LOG_SEQUENCE: u32 = 1;

#[inline]
unsafe fn syscall4(number: u64, a: u64, b: u64, c: u64, d: u64) -> u64 {
    let result: u64;
    // Safety: same register contract as syscall with the fourth argument in
    // r10; all caller-saved registers are declared clobbered.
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

fn log_zeroed<T: Copy>() -> T {
    // Safety: every caller uses plain-data syscall records.
    unsafe { MaybeUninit::<T>::zeroed().assume_init() }
}

fn terminal_ipc_call_status(
    endpoint: u64,
    payload: &[u8],
    transfer: (u64, u32),
    reply: &mut [u8],
) -> Result<usize, i32> {
    let mut transfers = [HandleTransfer {
        handle: 0,
        rights: 0,
        reserved: 0,
    }; MAX_TRANSFER_HANDLES];
    let mut handle_count = 0u32;
    if transfer.0 != 0 {
        transfers[0] = HandleTransfer {
            handle: transfer.0,
            rights: transfer.1,
            reserved: 0,
        };
        handle_count = 1;
    }
    let request = IpcCallRequest {
        header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
        flags: 0,
        handle_count,
        endpoint_handle: endpoint,
        payload_ptr: payload.as_ptr() as u64,
        payload_len: payload.len() as u32,
        reserved: 0,
        timeout_ticks: 500,
        transfers,
        reply_ptr: reply.as_mut_ptr() as u64,
        reply_capacity: reply.len() as u32,
        reserved2: 0,
    };
    let mut response = log_zeroed::<IpcCallResponse>();
    let result = unsafe {
        syscall4(
            SYS_IPC_CALL,
            (&raw const request) as u64,
            size_of::<IpcCallRequest>() as u64,
            (&raw mut response) as u64,
            size_of::<IpcCallResponse>() as u64,
        )
    };
    if is_error(result) {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    if response.header.version != ABI_RECORD_VERSION {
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

fn terminal_ipc_call(
    endpoint: u64,
    payload: &[u8],
    transfer: (u64, u32),
    reply: &mut [u8],
) -> Option<usize> {
    terminal_ipc_call_status(endpoint, payload, transfer, reply).ok()
}

fn terminal_ipc_call_retry_busy(
    endpoint: u64,
    payload: &[u8],
    transfer: (u64, u32),
    reply: &mut [u8],
) -> Result<usize, i32> {
    ipc_call_retry_busy(
        || terminal_ipc_call_status(endpoint, payload, transfer, reply),
        || {
            let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
        },
    )
}

fn close_log_handle(handle: u64) {
    let request = HandleCloseRequest {
        header: RecordHeader::new(size_of::<HandleCloseRequest>() as u32),
        handle,
        reserved: 0,
    };
    let mut response = log_zeroed::<HandleCloseResponse>();
    let _ = unsafe {
        syscall4(
            SYS_HANDLE_CLOSE,
            (&raw const request) as u64,
            size_of::<HandleCloseRequest>() as u64,
            (&raw mut response) as u64,
            size_of::<HandleCloseResponse>() as u64,
        )
    };
}

fn registry_logging_endpoint() -> Option<u64> {
    let endpoint_request = EndpointCreateRequest {
        header: RecordHeader::new(size_of::<EndpointCreateRequest>() as u32),
        flags: 0,
        reserved: 0,
    };
    let mut endpoint_response = log_zeroed::<EndpointCreateResponse>();
    let result = unsafe {
        syscall4(
            SYS_ENDPOINT_CREATE,
            (&raw const endpoint_request) as u64,
            size_of::<EndpointCreateRequest>() as u64,
            (&raw mut endpoint_response) as u64,
            size_of::<EndpointCreateResponse>() as u64,
        )
    };
    if is_error(result)
        || endpoint_response.header.version != ABI_RECORD_VERSION
        || endpoint_response.header.status != STATUS_OK
        || endpoint_response.endpoint_handle == 0
    {
        return None;
    }
    let temp = endpoint_response.endpoint_handle;
    let mut request = [0u8; 24];
    request[0..4].copy_from_slice(&REGISTRY_MAGIC.to_le_bytes());
    request[4..8].copy_from_slice(&REGISTRY_VERSION.to_le_bytes());
    request[8..12].copy_from_slice(&REGISTRY_GET_SERVICE.to_le_bytes());
    request[12..16].copy_from_slice(&1u32.to_le_bytes());
    request[16..20].copy_from_slice(&SERVICE_ID_LOGGING.to_le_bytes());
    let mut reply = [0u8; 32];
    let Ok(reply_len) = terminal_ipc_call_retry_busy(
        REGISTRY_HANDLE,
        &request,
        (temp, RIGHT_SEND | RIGHT_TRANSFER),
        &mut reply,
    ) else {
        close_log_handle(temp);
        return None;
    };
    if reply_len < 24
        || u32::from_le_bytes([reply[0], reply[1], reply[2], reply[3]]) != REGISTRY_MAGIC
        || u32::from_le_bytes([reply[4], reply[5], reply[6], reply[7]]) != REGISTRY_VERSION
        || i32::from_le_bytes([reply[16], reply[17], reply[18], reply[19]]) != STATUS_OK
    {
        close_log_handle(temp);
        return None;
    }
    let mut delivery = [0u8; 8];
    let receive_request = IpcReceiveRequest {
        header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
        flags: 0,
        reserved: 0,
        endpoint_handle: temp,
        payload_ptr: delivery.as_mut_ptr() as u64,
        payload_len: delivery.len() as u32,
        reserved2: 0,
        timeout_ticks: 500,
    };
    let mut received = log_zeroed::<IpcReceiveResponse>();
    let receive_result = unsafe {
        syscall4(
            SYS_IPC_RECEIVE,
            (&raw const receive_request) as u64,
            size_of::<IpcReceiveRequest>() as u64,
            (&raw mut received) as u64,
            size_of::<IpcReceiveResponse>() as u64,
        )
    };
    close_log_handle(temp);
    if is_error(receive_result)
        || received.header.version != ABI_RECORD_VERSION
        || received.header.status != STATUS_OK
        || received.handle_count == 0
        || received.installed_handles[0] == 0
    {
        return None;
    }
    Some(received.installed_handles[0])
}

fn runtime_log_terminal(level: u8, message: &str) {
    let endpoint = unsafe {
        let cached = *(&raw const TERMINAL_LOG_ENDPOINT);
        if cached != 0 {
            cached
        } else {
            // The logging service may still be registering during early
            // boot. Retry resolution with a bounded yield loop before
            // dropping this record.
            let mut attempts = 0u8;
            let mut resolved = 0u64;
            while attempts < 64 {
                if let Some(handle) = registry_logging_endpoint() {
                    resolved = handle;
                    break;
                }
                let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
                attempts += 1;
            }
            if resolved == 0 {
                return;
            }
            *(&raw mut TERMINAL_LOG_ENDPOINT) = resolved;
            resolved
        }
    };
    let mut message_len = message.len().min(RUNTIME_LOG_MESSAGE_MAX);
    while message_len > 0 && !message.is_char_boundary(message_len) {
        message_len -= 1;
    }
    if message_len == 0 {
        return;
    }
    let sequence = unsafe {
        let value = *(&raw const TERMINAL_LOG_SEQUENCE);
        let next = value.wrapping_add(1).max(1);
        *(&raw mut TERMINAL_LOG_SEQUENCE) = next;
        value
    };
    let mut request = log_zeroed::<RuntimeLogRequest>();
    request.magic = RUNTIME_LOG_MAGIC;
    request.version = RUNTIME_LOG_VERSION;
    request.opcode = RUNTIME_LOG_OP_LOG;
    request.sequence = sequence;
    request.level = u32::from(level);
    request.component_len = 8;
    request.message_len = message_len as u32;
    request.component[..8].copy_from_slice(b"terminal");
    request.message[..message_len].copy_from_slice(&message.as_bytes()[..message_len]);
    let request_bytes = unsafe {
        core::slice::from_raw_parts(
            (&raw const request) as *const u8,
            size_of::<RuntimeLogRequest>(),
        )
    };
    let mut reply = [0u8; 64];
    // The logging endpoint accepts one pending sender. A concurrent log call
    // returns STATUS_BUSY without delivering this record, so yield and retry.
    if terminal_ipc_call_retry_busy(endpoint, request_bytes, (0, 0), &mut reply).is_err() {
        unsafe {
            *(&raw mut TERMINAL_LOG_ENDPOINT) = 0;
        }
    }
}

#[panic_handler]
fn panic_handler(info: &PanicInfo) -> ! {
    runtime_log_terminal(0, "Terminal panic");
    write_bytes(b"[TERMINAL] PANIC: user-space terminal aborted");

    if let Some(location) = info.location() {
        write_bytes(b" at ");
        write_bytes(location.file().as_bytes());
        write_bytes(b":");
        log_number(u64::from(location.line()));
        write_bytes(b":");
        log_number(u64::from(location.column()));
    }

    write_bytes(b"\n");
    exit_process(70)
}

const EMPTY_SYSTEM_INFO: SystemInfo = SystemInfo {
    abi_version: 0,
    reserved0: 0,
    kernel_name: [0; 32],
    os_release: [0; 16],
    kernel_version: [0; 16],
    architecture: [0; 16],
    stage: [0; 32],
    bootloader: [0; 16],
    firmware: [0; 16],
    reserved1: [0; 2],
};

const EMPTY_MEMORY_INFO: MemoryInfo = MemoryInfo {
    flags: 0,
    reserved0: 0,
    total_frames: 0,
    allocated_frames: 0,
    available_frames: 0,
    region_count: 0,
    page_size_bytes: 0,
    total_bytes: 0,
    allocated_bytes: 0,
    available_bytes: 0,
    heap_total_bytes: 0,
    heap_used_bytes: 0,
    heap_free_bytes: 0,
    reserved1: 0,
};

const EMPTY_PROCESS_INFO: ProcessInfo = ProcessInfo {
    pid: 0,
    parent_pid: 0,
    exit_code: 0,
    fault_vector: 0,
    state: 0,
    task_id: 0,
};

const EMPTY_PROCESS_SNAPSHOT: ProcessSnapshot = ProcessSnapshot {
    count: 0,
    capacity: 0,
    reserved: 0,
    processes: [EMPTY_PROCESS_INFO; MAX_PROCESS_SNAPSHOT],
};

const EMPTY_UPTIME_INFO: UptimeInfo = UptimeInfo {
    available: 0,
    reserved0: 0,
    seconds: 0,
    subsecond_millis: 0,
    reserved1: 0,
    tsc_hz: 0,
    reserved2: 0,
};

/// Collects the four bounded read-only kernel snapshots before a command runs.
///
/// A failed syscall leaves its section unavailable; it never substitutes zero
/// for missing data.
fn query_terminal_info() -> TerminalInfo {
    let mut info = TerminalInfo::UNAVAILABLE;

    let mut system = EMPTY_SYSTEM_INFO;
    let system_result = unsafe {
        syscall(
            SYS_SYSTEM_INFO,
            ptr_mut(&raw mut system),
            SYSTEM_INFO_BYTES,
            0,
        )
    };

    if system_result == 0 {
        info.system = SystemData {
            available: true,
            abi_version: system.abi_version,
            kernel_name: system.kernel_name,
            os_release: system.os_release,
            kernel_version: system.kernel_version,
            architecture: system.architecture,
            stage: system.stage,
            bootloader: system.bootloader,
            firmware: system.firmware,
        };
    }

    let mut memory = EMPTY_MEMORY_INFO;
    let memory_result = unsafe {
        syscall(
            SYS_MEMORY_INFO,
            ptr_mut(&raw mut memory),
            MEMORY_INFO_BYTES,
            0,
        )
    };

    if memory_result == 0 {
        info.memory = MemoryData {
            available: true,
            frames_available: memory.flags & MEMORY_FLAG_FRAMES != 0,
            heap_available: memory.flags & MEMORY_FLAG_HEAP != 0,
            total_frames: memory.total_frames,
            allocated_frames: memory.allocated_frames,
            available_frames: memory.available_frames,
            region_count: memory.region_count,
            page_size_bytes: memory.page_size_bytes,
            total_bytes: memory.total_bytes,
            allocated_bytes: memory.allocated_bytes,
            available_bytes: memory.available_bytes,
            heap_total_bytes: memory.heap_total_bytes,
            heap_used_bytes: memory.heap_used_bytes,
            heap_free_bytes: memory.heap_free_bytes,
        };
    }

    let mut snapshot = EMPTY_PROCESS_SNAPSHOT;
    let process_result = unsafe {
        syscall(
            SYS_PROCESS_INFO,
            ptr_mut(&raw mut snapshot),
            PROCESS_SNAPSHOT_BYTES,
            0,
        )
    };

    if process_result == 0 {
        let mut processes = ProcessListData::UNAVAILABLE;
        processes.available = true;
        processes.count = (snapshot.count as usize).min(MAX_PROCESS_ENTRIES);

        for index in 0..MAX_PROCESS_ENTRIES {
            let source = snapshot.processes[index];
            processes.entries[index] = ProcessData {
                state: source.state,
                task_id: source.task_id,
                pid: source.pid,
                parent_pid: source.parent_pid,
                exit_code: source.exit_code,
                fault_vector: source.fault_vector,
            };
        }

        info.processes = processes;
    }

    let mut uptime = EMPTY_UPTIME_INFO;
    let uptime_result = unsafe {
        syscall(
            SYS_UPTIME_INFO,
            ptr_mut(&raw mut uptime),
            UPTIME_INFO_BYTES,
            0,
        )
    };

    if uptime_result == 0 && uptime.available != 0 {
        info.uptime = UptimeData {
            available: true,
            seconds: uptime.seconds,
            subsecond_millis: uptime.subsecond_millis,
            tsc_hz: uptime.tsc_hz,
        };
    }

    info
}

fn attribute_color(attribute: u8) -> u32 {
    match attribute {
        ATTR_ACCENT => COLOR_ACCENT,
        ATTR_DIM => COLOR_DIM,
        ATTR_ERROR => COLOR_ERROR,
        ATTR_DEFAULT => COLOR_TEXT,
        _ => COLOR_TEXT,
    }
}

fn encode_cell(row: usize, col: usize, session: &Session) -> u16 {
    let cell = session.screen.cell(row, col);
    u16::from(cell.ch) | (u16::from(cell.attr) << 8)
}

fn render_band(
    session: &Session,
    row: usize,
    band: &mut [u32; BAND_PIXEL_COUNT],
) -> bool {
    let cursor = session.screen.cursor();
    let previous_cursor = unsafe { *(&raw const PREVIOUS_CURSOR) };
    let first_render = !unsafe { *(&raw const SCREEN_VALID) };
    let previous_cells = unsafe { &*(&raw const PREVIOUS_CELLS) };
    let mut dirty = first_render || cursor.0 == row || previous_cursor.0 == row;

    if !dirty {
        for col in 0..SCREEN_COLS {
            if encode_cell(row, col, session) != previous_cells[row * SCREEN_COLS + col] {
                dirty = true;
                break;
            }
        }
    }

    if !dirty {
        return false;
    }

    let caret_col = cursor.1.min(SCREEN_COLS - 1);
    let caret_pixel = if cursor.1 >= SCREEN_COLS { 6 } else { 1 };

    for col in 0..SCREEN_COLS {
        let cell = session.screen.cell(row, col);
        let foreground = attribute_color(cell.attr);
        let bits = glyph(cell.ch);
        let x_base = col * FONT_WIDTH;
        let caret_here = row == cursor.0 && col == caret_col;

        for pixel_row in 0..FONT_HEIGHT {
            let row_bits = bits[pixel_row];

            for pixel_col in 0..FONT_WIDTH {
                let lit = (row_bits >> (7 - pixel_col)) & 1 != 0;
                let mut color = if lit { foreground } else { COLOR_BACKGROUND };

                if caret_here
                    && pixel_col >= caret_pixel
                    && pixel_col < caret_pixel + 2
                    && pixel_row >= 2
                    && pixel_row < 15
                {
                    color = COLOR_ACCENT;
                }

                band[pixel_row * SCREEN_WIDTH + x_base + pixel_col] = color;
            }
        }
    }

    unsafe {
        let previous = &mut *addr_of_mut!(PREVIOUS_CELLS);

        for col in 0..SCREEN_COLS {
            previous[row * SCREEN_COLS + col] = encode_cell(row, col, session);
        }
    }

    true
}

fn present_screen(session: &Session) -> bool {
    let mut ok = true;

    for band_index in 0..BAND_COUNT {
        let changed = unsafe {
            let band = &mut *addr_of_mut!(BAND_PIXELS);
            render_band(session, band_index, band)
        };

        if !changed {
            continue;
        }

        let descriptor = SurfacePresent {
            x: 0,
            y: (band_index * BAND_PIXEL_HEIGHT) as u32,
            width: SCREEN_WIDTH as u32,
            height: BAND_PIXEL_HEIGHT as u32,
            pixels: addr_of_mut!(BAND_PIXELS) as u64,
            flags: 0,
            reserved: 0,
        };
        let result = unsafe {
            syscall(
                SYS_SURFACE_PRESENT,
                (&raw const descriptor) as u64,
                SURFACE_PRESENT_BYTES,
                0,
            )
        };

        if is_error(result) {
            runtime_log_terminal(0, "Surface present failed");
            log_text("[TERMINAL] Surface present failed: ");
            log_hex(result);
            log_newline();
            ok = false;
            break;
        }
    }

    unsafe {
        *addr_of_mut!(SCREEN_VALID) = true;
        *addr_of_mut!(PREVIOUS_CURSOR) = session.screen.cursor();
    }

    ok
}

fn snapshot_screen(session: &Session, target: &mut [u16; CELL_COUNT]) {
    for row in 0..SCREEN_ROWS {
        for col in 0..SCREEN_COLS {
            target[row * SCREEN_COLS + col] = encode_cell(row, col, session);
        }
    }
}

fn log_changed_rows(session: &Session) {
    let before = unsafe { &*(&raw const BEFORE_CELLS) };
    let mut row_bytes = [0u8; SCREEN_COLS];

    for row in 0..SCREEN_ROWS {
        let mut changed = false;
        let mut line_len = 0usize;

        for col in 0..SCREEN_COLS {
            let encoded = encode_cell(row, col, session);

            if encoded != before[row * SCREEN_COLS + col] {
                changed = true;
            }

            let cell = session.screen.cell(row, col);
            let byte = if cell.ch >= 0x20 && cell.ch <= 0x7e {
                cell.ch
            } else {
                b' '
            };
            row_bytes[col] = byte;

            if byte != b' ' {
                line_len = col + 1;
            }
        }

        if changed && line_len > 0 {
            log_text("[TERMINAL] Screen: ");
            write_bytes(&row_bytes[..line_len]);
            log_newline();
        }
    }
}

fn log_registry() {
    log_text("[TERMINAL] Help registry:");

    for spec in commands() {
        log_text(" ");
        log_text(spec.name);
    }

    log_newline();
}

fn log_submission(session: &Session, outcome: KeyOutcome) {
    let line = session.last_submitted();

    if !line.is_empty() {
        log_text("[TERMINAL] Command: ");
        log_text(line);
        log_newline();
    }

    log_changed_rows(session);

    let command = line.split_whitespace().next().unwrap_or("");
    if matches!(outcome, KeyOutcome::Submitted) {
        runtime_log_terminal(2, "Command submitted");
        runtime_log_terminal(3, "Submitted command parsed");
    }

    match outcome {
        KeyOutcome::ParseError => {
            runtime_log_terminal(1, "Invalid input rejected safely");
            log_text("[TERMINAL] Invalid input rejected safely.\n");
        }
        KeyOutcome::Clear => {
            log_text("[TERMINAL] Screen cleared.\n");
        }
        KeyOutcome::Submitted | KeyOutcome::Edited | KeyOutcome::Ignored => {}
    }

    if command == "help" && matches!(outcome, KeyOutcome::Submitted) {
        log_registry();
    }

    if matches!(outcome, KeyOutcome::Submitted) {
        match command {
            "about" => log_text("[TERMINAL] About displayed.\n"),
            "echo" => log_text("[TERMINAL] Echo displayed.\n"),
            "history" => log_text("[TERMINAL] History displayed.\n"),
            "memory" => log_text("[TERMINAL] Memory displayed.\n"),
            "processes" => log_text("[TERMINAL] Processes displayed.\n"),
            "system" => log_text("[TERMINAL] System displayed.\n"),
            "uptime" => log_text("[TERMINAL] Uptime displayed.\n"),
            "version" => log_text("[TERMINAL] Version displayed.\n"),
            _ => {}
        }
    }

    if let Ok(parsed) = parse(line)
        && !parsed.is_empty()
    {
        let first = parsed.token(0).map(|token| token.as_str()).unwrap_or("");

        if find(first).is_none() {
            runtime_log_terminal(1, "Unknown command handled safely");
            log_text("[TERMINAL] Unknown command handled safely.\n");
        }
    }
}

fn event_to_edit_key(event: KeyEventRecord) -> Option<EditKey> {
    if event.pressed == 0 {
        return None;
    }

    let shift = event.modifiers & MODIFIER_SHIFT != 0;
    let ctrl = event.modifiers & MODIFIER_CTRL != 0;
    let alt = event.modifiers & MODIFIER_ALT != 0;
    let caps = event.modifiers & MODIFIER_CAPS_LOCK != 0;

    if ctrl || alt {
        return None;
    }

    let code = event.code;

    if (key_code::A..=key_code::Z).contains(&code) {
        let offset = (code - key_code::A) as u8;
        let letter = if shift ^ caps {
            b'A' + offset
        } else {
            b'a' + offset
        };
        return Some(EditKey::Char(letter as char));
    }

    if (key_code::DIGIT0..=key_code::DIGIT9).contains(&code) {
        let digit = (code - key_code::DIGIT0) as u8;
        let character = if shift {
            b")!@#$%^&*("[digit as usize]
        } else {
            b'0' + digit
        };
        return Some(EditKey::Char(character as char));
    }

    let character = match code {
        key_code::ENTER => return Some(EditKey::Enter),
        key_code::BACKSPACE => return Some(EditKey::Backspace),
        key_code::DELETE => return Some(EditKey::Delete),
        key_code::TAB => return Some(EditKey::Tab),
        key_code::ARROW_LEFT => return Some(EditKey::Left),
        key_code::ARROW_RIGHT => return Some(EditKey::Right),
        key_code::ARROW_UP => return Some(EditKey::Up),
        key_code::ARROW_DOWN => return Some(EditKey::Down),
        key_code::HOME => return Some(EditKey::Home),
        key_code::END => return Some(EditKey::End),
        key_code::SPACE => b' ',
        key_code::MINUS => {
            if shift {
                b'_'
            } else {
                b'-'
            }
        }
        key_code::EQUAL => {
            if shift {
                b'+'
            } else {
                b'='
            }
        }
        key_code::LEFT_BRACKET => {
            if shift {
                b'{'
            } else {
                b'['
            }
        }
        key_code::RIGHT_BRACKET => {
            if shift {
                b'}'
            } else {
                b']'
            }
        }
        key_code::BACKSLASH => {
            if shift {
                b'|'
            } else {
                b'\\'
            }
        }
        key_code::SEMICOLON => {
            if shift {
                b':'
            } else {
                b';'
            }
        }
        key_code::APOSTROPHE => {
            if shift {
                b'"'
            } else {
                b'\''
            }
        }
        key_code::GRAVE => {
            if shift {
                b'~'
            } else {
                b'`'
            }
        }
        key_code::COMMA => {
            if shift {
                b'<'
            } else {
                b','
            }
        }
        key_code::PERIOD => {
            if shift {
                b'>'
            } else {
                b'.'
            }
        }
        key_code::SLASH => {
            if shift {
                b'?'
            } else {
                b'/'
            }
        }
        _ => return None,
    };

    Some(EditKey::Char(character as char))
}

/// Compile-time Terminal lifecycle test hook.
///
/// The normal product ELF never compiles this path. The exit and fault test
/// variants check that kernel-granted surface ownership is live, then end
/// deliberately so the kernel can verify cleanup, resource reclamation and
/// ownership release before another process runs.
#[cfg(any(terminal_test_exit, terminal_test_fault))]
fn lifecycle_test_entry() -> ! {
    let info_pointer = ptr_mut(&raw mut SURFACE_INFO);
    let info_result = unsafe { syscall(SYS_SURFACE_INFO, info_pointer, SURFACE_INFO_BYTES, 0) };

    if is_error(info_result) {
        log_text("[TERMINAL-TEST] Surface ownership was not granted: ");
        log_hex(info_result);
        log_newline();
        exit_process(31);
    }

    log_text("[TERMINAL-TEST] Owned surface info accessible.\n");

    #[cfg(terminal_test_exit)]
    {
        use nova_syscall::{SYS_SPAWN, SYS_WAIT};

        static CHILD_PROBE: &[u8] =
            include_bytes!(concat!(env!("OUT_DIR"), "/security_probe.elf"));

        // Spawn the unauthorized probe as a child while this process still
        // owns the surface and keyboard queue. The child must receive
        // ERROR_PERMISSION for valid surface and keyboard requests.
        let child = unsafe {
            syscall(
                SYS_SPAWN,
                CHILD_PROBE.as_ptr() as u64,
                CHILD_PROBE.len() as u64,
                0,
            )
        };

        if is_error(child) {
            log_text("[TERMINAL-TEST] Live-owner child probe spawn failed: ");
            log_hex(child);
            log_newline();
            exit_process(24);
        }

        let status = unsafe { syscall(SYS_WAIT, child, 0, 0) };

        if status != 0 {
            log_text("[TERMINAL-TEST] Live-owner child probe failed: ");
            log_hex(status);
            log_newline();
            exit_process(25);
        }

        log_text(
            "[TERMINAL-TEST] Live-owner child probe passed: different PID denied surface and keyboard.\n",
        );
        log_text("[TERMINAL-TEST] Intentional exit requested.\n");
        exit_process(23);
    }

    #[cfg(terminal_test_fault)]
    {
        log_text("[TERMINAL-TEST] Triggering contained user fault.\n");

        // Safety: the address is inside the user window but not mapped by the
        // loader, so this write raises a contained ring-3 page fault.
        unsafe {
            core::ptr::write_volatile(0x60_0200_0000 as *mut u64, 1);
        }

        log_text("[TERMINAL-TEST] Fault did not terminate the process.\n");
        exit_process(32);
    }

    #[allow(unreachable_code)]
    exit_process(33)
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    #[cfg(any(terminal_test_exit, terminal_test_fault))]
    {
        return lifecycle_test_entry();
    }

    log_text("[TERMINAL] User-space Terminal entry.\n");
    runtime_log_terminal(2, "Starting NOVA Terminal");

    let pid = unsafe { syscall(SYS_GETPID, 0, 0, 0) };

    if is_error(pid) {
        runtime_log_terminal(0, "SYS_GETPID failed");
        log_text("[TERMINAL] SYS_GETPID failed.\n");
        exit_process(2);
    }

    let version = unsafe { syscall(SYS_VERSION, 0, 0, 0) };

    if version != VERSION_VALUE {
        runtime_log_terminal(0, "Syscall ABI mismatch");
        log_text("[TERMINAL] Syscall ABI mismatch.\n");
        exit_process(3);
    }

    let info_pointer = ptr_mut(&raw mut SURFACE_INFO);
    let info_result = unsafe { syscall(SYS_SURFACE_INFO, info_pointer, SURFACE_INFO_BYTES, 0) };

    if is_error(info_result) {
        runtime_log_terminal(0, "SYS_SURFACE_INFO failed");
        log_text("[TERMINAL] SYS_SURFACE_INFO failed: ");
        log_hex(info_result);
        log_newline();
        exit_process(4);
    }

    let info = unsafe { *(&raw const SURFACE_INFO) };

    if info.format != SURFACE_FORMAT_XRGB8888
        || (info.width as usize) < SCREEN_WIDTH
        || (info.height as usize) < SCREEN_HEIGHT
        || (info.max_present_pixels as usize) < BAND_PIXEL_COUNT
    {
        runtime_log_terminal(0, "Display surface is not supported");
        log_text("[TERMINAL] Display surface is not supported.\n");
        exit_process(5);
    }

    let session = unsafe { &mut *addr_of_mut!(SESSION) };
    session.start();
    let session_ptr: *const Session = session;
    let session = unsafe { &*session_ptr };

    if !present_screen(session) {
        exit_process(6);
    }

    log_text("[TERMINAL] User-space Terminal ready, PID ");
    log_number(pid);
    log_text(", ABI ");
    log_hex(version);
    log_newline();
    log_text("[TERMINAL] Prompt ready.\n");
    runtime_log_terminal(2, "Terminal ready; prompt displayed");

    loop {
        let event_pointer = ptr_mut(&raw mut KEY_EVENT);
        let read = unsafe { syscall(SYS_KEY_READ, event_pointer, KEY_EVENT_BYTES, 0) };

        if read != KEY_EVENT_BYTES {
            runtime_log_terminal(0, "Keyboard read failed");
            log_text("[TERMINAL] Keyboard read failed: ");
            log_hex(read);
            log_newline();
            exit_process(7);
        }

        let event = unsafe { *(&raw const KEY_EVENT) };

        if event.code == key_code::SHORTCUT_FOCUS_TERMINAL {
            runtime_log_terminal(2, "Terminal focus shortcut received");
            log_text("[TERMINAL] Ctrl+Alt+T received; Terminal already focused, single instance retained.\n");
            let session = unsafe { &mut *addr_of_mut!(SESSION) };
            session.show_notice("[NOVA] Terminal focused (Ctrl+Alt+T).");
            let session_ptr: *const Session = session;
            let session = unsafe { &*session_ptr };

            if !present_screen(session) {
                exit_process(8);
            }
            continue;
        }

        if event.code == key_code::SHORTCUT_CLOSE_TERMINAL {
            runtime_log_terminal(2, "Close shortcut received; exiting cleanly");
            log_text("[TERMINAL] Close shortcut received; exiting cleanly.\n");
            exit_process(0);
        }

        let Some(edit_key) = event_to_edit_key(event) else {
            continue;
        };

        let is_enter = edit_key == EditKey::Enter;

        if is_enter {
            let info = query_terminal_info();
            let session = unsafe { &mut *addr_of_mut!(SESSION) };
            session.set_info(info);
            let session = unsafe { &*addr_of_mut!(SESSION) };
            let before = unsafe { &mut *addr_of_mut!(BEFORE_CELLS) };
            snapshot_screen(session, before);

            let session = unsafe { &mut *addr_of_mut!(SESSION) };
            let outcome = session.handle_key(edit_key);
            let session_ptr: *const Session = session;
            let session = unsafe { &*session_ptr };

            log_submission(session, outcome);
            let session = unsafe { &*session_ptr };

            if !present_screen(session) {
                exit_process(9);
            }
        } else {
            let session = unsafe { &mut *addr_of_mut!(SESSION) };
            let _ = session.handle_key(edit_key);
            let session_ptr: *const Session = session;
            let session = unsafe { &*session_ptr };

            if !present_screen(session) {
                exit_process(9);
            }
        }
    }
}

static mut KEY_EVENT: KeyEventRecord = KeyEventRecord {
    code: 0,
    pressed: 0,
    modifiers: 0,
    reserved: 0,
};

static mut SURFACE_INFO: SurfaceInfo = SurfaceInfo {
    width: 0,
    height: 0,
    format: 0,
    bytes_per_pixel: 0,
    max_present_pixels: 0,
    reserved: [0; 3],
};

fn ptr_mut<T>(pointer: *mut T) -> u64 {
    pointer as u64
}
