//! Trusted ring-3 runtime logging service.
//!
//! Handles granted by the kernel:
//! - `0x0001_0001` storage endpoint (send/call)
//! - `0x0001_0002` receive endpoint
//!
//! The service accepts bounded structured log records from ring-3
//! applications and services and persists them to the writable NOVA system
//! volume under `/system/runtime-logs/<component>/runtime.log`. The approved
//! component allowlist matches `runtime-logs/` in the repository. Shared
//! system records (including this service's own status records) use
//! `system/runtime.log`.
//!
//! Policy:
//! - Levels `Error`, `Warning`, `Info`, `Debug`; default `Info`.
//! - The configured level is read from `/system/runtime-log-level`, written
//!   by the trusted settings service, and refreshed for every request so a
//!   Settings change takes effect on the next record.
//! - Active log files are capped at 128 KiB. Each component rotates its
//!   existing log on first use in a logging-service run and again before an
//!   append would exceed the cap. `runtime.log.1` .. `runtime.log.3` are the
//!   three retained previous files.
//! - Malformed records are rejected without panicking. Storage absence or
//!   write failure keeps the service alive and is reported in replies and on
//!   the serial diagnostic stream.

#![no_std]
#![no_main]

#[path = "../../service-manager/src/common.rs"]
mod common;

use core::mem::size_of;
use core::panic::PanicInfo;

use common::{
    Aligned, MAX_IPC, RUNTIME_LOG_COMPONENT_MAX, RUNTIME_LOG_LEVEL_DEBUG, RUNTIME_LOG_LEVEL_ERROR,
    RUNTIME_LOG_LEVEL_INFO, RUNTIME_LOG_LEVEL_WARNING, RUNTIME_LOG_MAGIC, RUNTIME_LOG_MESSAGE_MAX,
    RUNTIME_LOG_OP_LOG, RUNTIME_LOG_OP_STATUS, RUNTIME_LOG_VERSION, RuntimeLogReply,
    RuntimeLogRequest, close_handle, exit_process, find_writable_volume, ipc_receive_poll,
    ipc_reply_bytes, log_number, log_text, parse_text, read_struct, storage_close, storage_flush,
    storage_mkdir, storage_open_write, storage_read_file, storage_remove, storage_rename,
    storage_write_handle, yield_now,
};
use nova_syscall::{
    MAX_TRANSFER_HANDLES, STATUS_BUSY, STATUS_CANCELED, STATUS_FAULT, STATUS_INVALID_ARGUMENT,
    STATUS_IO, STATUS_NO_DEVICE, STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED, STATUS_OK,
    STATUS_PEER_DEAD, STATUS_STATE, STATUS_TIMEOUT,
};

const STORAGE_HANDLE: u64 = 0x0001_0001;
const ENDPOINT_HANDLE: u64 = 0x0001_0002;

const ROOT_DIR: &str = "/system/runtime-logs";
const LEVEL_PATH: &str = "/system/runtime-log-level";
const ACTIVE_LOG: &str = "/runtime.log";
const ACTIVE_LOG_LIMIT: usize = 128 * 1024;

const COMPONENTS: [&str; 21] = [
    "startup",
    "system",
    "session",
    "terminal",
    "files",
    "settings-app",
    "system-monitor",
    "package-manager",
    "help",
    "setup",
    "installer",
    "supervisor",
    "service-manager",
    "storage",
    "device-manager",
    "settings",
    "accounts",
    "package",
    "audio",
    "network",
    "display",
];
const COMPONENT_COUNT: usize = COMPONENTS.len();

static mut STORAGE_ENDPOINT: u64 = STORAGE_HANDLE;
static mut STORE_VOLUME: u32 = 0;
static mut STORAGE_READY: bool = false;
static mut CURRENT_LEVEL: u8 = RUNTIME_LOG_LEVEL_INFO;
static mut NEXT_SEQUENCE: u32 = 1;
static mut RECORDS_WRITTEN: u32 = 0;
static mut FILTERED_RECORDS: u32 = 0;
static mut WRITE_FAILURES: u32 = 0;
static mut DROPPED_RECORDS: u32 = 0;
static mut COMPONENT_STARTED: [bool; COMPONENT_COUNT] = [false; COMPONENT_COUNT];
static mut REQUEST_BUFFER: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);
static mut LINE_BUFFER: Aligned<3072> = Aligned([0; 3072]);

fn level_name(level: u8) -> &'static str {
    match level {
        RUNTIME_LOG_LEVEL_ERROR => "error",
        RUNTIME_LOG_LEVEL_WARNING => "warning",
        RUNTIME_LOG_LEVEL_INFO => "info",
        _ => "debug",
    }
}

fn parse_level(text: &str) -> Option<u8> {
    let trimmed = text.trim();
    if trimmed.eq_ignore_ascii_case("error") {
        Some(RUNTIME_LOG_LEVEL_ERROR)
    } else if trimmed.eq_ignore_ascii_case("warning") || trimmed.eq_ignore_ascii_case("warn") {
        Some(RUNTIME_LOG_LEVEL_WARNING)
    } else if trimmed.eq_ignore_ascii_case("info") {
        Some(RUNTIME_LOG_LEVEL_INFO)
    } else if trimmed.eq_ignore_ascii_case("debug") {
        Some(RUNTIME_LOG_LEVEL_DEBUG)
    } else {
        None
    }
}

fn component_index(name: &str) -> Option<usize> {
    let mut index = 0usize;
    while index < COMPONENT_COUNT {
        if COMPONENTS[index] == name {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn next_sequence() -> u32 {
    // Safety: single-threaded service with one static sequence counter.
    unsafe {
        let sequence = NEXT_SEQUENCE;
        NEXT_SEQUENCE = NEXT_SEQUENCE.wrapping_add(1);
        if NEXT_SEQUENCE == 0 {
            NEXT_SEQUENCE = 1;
        }
        sequence
    }
}

/// Builds one bounded absolute storage path in `buffer`.
fn path_for(component: Option<&str>, suffix: &str, buffer: &mut [u8; 96]) -> Option<usize> {
    let prefix = ROOT_DIR.as_bytes();
    let mut length = 0usize;
    buffer[..prefix.len()].copy_from_slice(prefix);
    length += prefix.len();
    if let Some(name) = component {
        if name.is_empty() || name.len() > 24 || length + name.len() + suffix.len() > buffer.len() {
            return None;
        }
        buffer[length] = b'/';
        length += 1;
        buffer[length..length + name.len()].copy_from_slice(name.as_bytes());
        length += name.len();
    }
    if length + suffix.len() > buffer.len() {
        return None;
    }
    buffer[length..length + suffix.len()].copy_from_slice(suffix.as_bytes());
    length += suffix.len();
    Some(length)
}

fn path_str(buffer: &[u8; 96], length: usize) -> Option<&str> {
    core::str::from_utf8(&buffer[..length]).ok()
}

fn refresh_level() {
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let volume = unsafe { STORE_VOLUME };
    if !unsafe { STORAGE_READY } {
        return;
    }
    let mut data = [0u8; 32];
    match storage_read_file(endpoint, volume, LEVEL_PATH, &mut data) {
        Ok(length) if length > 0 => {
            if let Ok(text) = core::str::from_utf8(&data[..length])
                && let Some(level) = parse_level(text)
            {
                unsafe {
                    CURRENT_LEVEL = level;
                }
            }
        }
        Ok(_) | Err(STATUS_NOT_FOUND) => {}
        Err(_) => {
            // Keep the last valid level and never fail logging because the
            // level file could not be read.
        }
    }
}

fn init_storage() {
    let endpoint = unsafe { STORAGE_ENDPOINT };
    match find_writable_volume(endpoint) {
        Some(volume) => {
            unsafe {
                STORE_VOLUME = volume;
                STORAGE_READY = true;
                CURRENT_LEVEL = RUNTIME_LOG_LEVEL_INFO;
            }
            let _ = storage_mkdir(endpoint, volume, ROOT_DIR);
            refresh_level();
            log_text("[RUNTIME-LOG] storage ready; live logs at /system/runtime-logs\n");
        }
        None => {
            unsafe {
                STORAGE_READY = false;
                CURRENT_LEVEL = RUNTIME_LOG_LEVEL_INFO;
            }
            log_text("[RUNTIME-LOG] storage unavailable; memory-only mode\n");
        }
    }
}

fn rename_ignore_missing(endpoint: u64, volume: u32, old: &str, new: &str) {
    let _ = storage_rename(endpoint, volume, old, new);
}

/// Rotates `runtime.log` -> `.1` -> `.2` -> `.3`, dropping the oldest file.
fn rotate_component(component: &str) {
    if !unsafe { STORAGE_READY } {
        return;
    }
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let volume = unsafe { STORE_VOLUME };
    let mut old_path = [0u8; 96];
    let mut new_path = [0u8; 96];

    if let Some(remove_len) = path_for(Some(component), "/runtime.log.3", &mut old_path)
        && let Some(remove_path) = path_str(&old_path, remove_len)
    {
        let _ = storage_remove(endpoint, volume, remove_path, false);
    }
    if let (Some(old_len), Some(new_len)) = (
        path_for(Some(component), "/runtime.log.2", &mut old_path),
        path_for(Some(component), "/runtime.log.3", &mut new_path),
    ) && let (Some(old), Some(new)) =
        (path_str(&old_path, old_len), path_str(&new_path, new_len))
    {
        rename_ignore_missing(endpoint, volume, old, new);
    }
    if let (Some(old_len), Some(new_len)) = (
        path_for(Some(component), "/runtime.log.1", &mut old_path),
        path_for(Some(component), "/runtime.log.2", &mut new_path),
    ) && let (Some(old), Some(new)) =
        (path_str(&old_path, old_len), path_str(&new_path, new_len))
    {
        rename_ignore_missing(endpoint, volume, old, new);
    }
    if let (Some(old_len), Some(new_len)) = (
        path_for(Some(component), ACTIVE_LOG, &mut old_path),
        path_for(Some(component), "/runtime.log.1", &mut new_path),
    ) && let (Some(old), Some(new)) =
        (path_str(&old_path, old_len), path_str(&new_path, new_len))
    {
        rename_ignore_missing(endpoint, volume, old, new);
    }
}

fn begin_component(index: usize, component: &str) {
    if unsafe { COMPONENT_STARTED[index] } {
        return;
    }
    unsafe {
        COMPONENT_STARTED[index] = true;
    }
    if !unsafe { STORAGE_READY } {
        return;
    }
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let volume = unsafe { STORE_VOLUME };
    let _ = storage_mkdir(endpoint, volume, ROOT_DIR);
    let mut dir_path = [0u8; 96];
    if let Some(length) = path_for(Some(component), "", &mut dir_path)
        && let Some(dir) = path_str(&dir_path, length)
    {
        let _ = storage_mkdir(endpoint, volume, dir);
    }
    // Each component rotates its active file once at the start of a service
    // run (which corresponds to one NOVA boot/session).
    rotate_component(component);
}

fn push_bytes(buffer: &mut [u8], length: &mut usize, bytes: &[u8]) -> bool {
    if *length + bytes.len() > buffer.len() {
        return false;
    }
    buffer[*length..*length + bytes.len()].copy_from_slice(bytes);
    *length += bytes.len();
    true
}

fn push_u32(buffer: &mut [u8], length: &mut usize, mut value: u32) -> bool {
    let mut digits = [0u8; 10];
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
    push_bytes(buffer, length, &digits[start..])
}

fn hex_digit(value: u8) -> u8 {
    if value < 10 {
        b'0' + value
    } else {
        b'a' + (value - 10)
    }
}

fn push_json_escaped(buffer: &mut [u8], length: &mut usize, text: &str) -> bool {
    for &byte in text.as_bytes() {
        match byte {
            b'"' => {
                if !push_bytes(buffer, length, b"\\\"") {
                    return false;
                }
            }
            b'\\' => {
                if !push_bytes(buffer, length, b"\\\\") {
                    return false;
                }
            }
            b'\n' => {
                if !push_bytes(buffer, length, b"\\n") {
                    return false;
                }
            }
            b'\r' => {
                if !push_bytes(buffer, length, b"\\r") {
                    return false;
                }
            }
            b'\t' => {
                if !push_bytes(buffer, length, b"\\t") {
                    return false;
                }
            }
            0..=0x1f => {
                let escape = [
                    b'\\',
                    b'u',
                    b'0',
                    b'0',
                    hex_digit(byte >> 4),
                    hex_digit(byte & 0x0f),
                ];
                if !push_bytes(buffer, length, &escape) {
                    return false;
                }
            }
            _ => {
                if !push_bytes(buffer, length, &[byte]) {
                    return false;
                }
            }
        }
    }
    true
}

/// Formats a JSON-lines record into the static line buffer. Returns length.
fn format_record(sequence: u32, level: u8, component: &str, message: &str) -> Option<usize> {
    let buffer_ptr = unsafe { core::ptr::addr_of_mut!(LINE_BUFFER.0).cast::<u8>() };
    // Safety: single-threaded service; the kernel copies the record before
    // the next logging request can run.
    let buffer = unsafe { core::slice::from_raw_parts_mut(buffer_ptr, 3072) };
    let mut length = 0usize;
    let prefix = b"{\"seq\":";
    if !push_bytes(buffer, &mut length, prefix)
        || !push_u32(buffer, &mut length, sequence)
        || !push_bytes(buffer, &mut length, b",\"level\":\"")
        || !push_bytes(buffer, &mut length, level_name(level).as_bytes())
        || !push_bytes(buffer, &mut length, b"\",\"component\":\"")
        || !push_bytes(buffer, &mut length, component.as_bytes())
        || !push_bytes(buffer, &mut length, b"\",\"message\":\"")
    {
        return None;
    }
    // The 3072-byte line buffer holds every valid 400-byte message even when
    // each byte needs a six-byte JSON unicode escape.
    if !push_json_escaped(buffer, &mut length, message) {
        return None;
    }
    if !push_bytes(buffer, &mut length, b"\"}\n") {
        return None;
    }
    Some(length)
}

/// Reports which append step failed, with the bounded component name.
fn report_stage_failure(stage: &str, component: &str, status: i32) {
    log_text("[RUNTIME-LOG] " );
    log_text(stage);
    log_text(" failed component=");
    log_text(component);
    log_number(" status ", status as u64, "\n");
}

/// Appends one formatted record. Rotates the active file live when needed.
fn append_line(index: usize, component: &str, line_len: usize) -> Result<(), i32> {
    if !unsafe { STORAGE_READY } {
        return Err(STATUS_NO_DEVICE);
    }
    if line_len == 0 || line_len > ACTIVE_LOG_LIMIT {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    begin_component(index, component);
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let volume = unsafe { STORE_VOLUME };
    let mut path_buffer = [0u8; 96];
    let path_len =
        path_for(Some(component), ACTIVE_LOG, &mut path_buffer).ok_or(STATUS_INVALID_ARGUMENT)?;
    let path = path_str(&path_buffer, path_len).ok_or(STATUS_INVALID_ARGUMENT)?;

    let mut handle;
    let mut size;
    let mut rotated = false;
    loop {
        let open = storage_open_write(endpoint, volume, path, true, false);
        match open {
            Ok((value_handle, value_size)) => {
                handle = value_handle;
                size = value_size;
            }
            Err(status) => {
                report_stage_failure("open", component, status);
                return Err(status);
            }
        }
        if size + line_len as u64 <= ACTIVE_LOG_LIMIT as u64 {
            break;
        }
        let _ = storage_close(endpoint, handle);
        if rotated {
            report_stage_failure("rotate", component, STATUS_IO);
            return Err(STATUS_IO);
        }
        rotate_component(component);
        rotated = true;
    }

    let line = unsafe {
        // Safety: LINE_BUFFER holds the line just formatted by format_record.
        core::slice::from_raw_parts(core::ptr::addr_of!(LINE_BUFFER.0).cast::<u8>(), line_len)
    };
    let write_result = storage_write_handle(endpoint, handle, size, line);
    let flush_result = storage_flush(endpoint);
    let close_result = storage_close(endpoint, handle);
    match write_result {
        Ok(written) if written as usize == line_len => {}
        Ok(written) => {
            report_stage_failure("short-write", component, STATUS_IO);
            log_number("[RUNTIME-LOG] wrote bytes ", written as u64, "\n");
            return Err(STATUS_IO);
        }
        Err(status) => {
            report_stage_failure("write", component, status);
            return Err(status);
        }
    }
    if let Err(status) = flush_result {
        report_stage_failure("flush", component, status);
        return Err(status);
    }
    if let Err(status) = close_result {
        report_stage_failure("close", component, status);
        return Err(status);
    }
    unsafe {
        RECORDS_WRITTEN = RECORDS_WRITTEN.wrapping_add(1);
    }
    Ok(())
}

/// Records trusted-service status into the shared `system` component.
fn self_log(level: u8, message: &str) {
    let sequence = next_sequence();
    let Some(line_len) = format_record(sequence, level, "system", message) else {
        return;
    };
    let Some(index) = component_index("system") else {
        return;
    };
    if let Err(status) = append_line(index, "system", line_len) {
        unsafe {
            WRITE_FAILURES = WRITE_FAILURES.wrapping_add(1);
        }
        log_number(
            "[RUNTIME-LOG] self-log persistence failed status ",
            status as u64,
            "\n",
        );
    }
}

fn reply_record(
    request: &RuntimeLogRequest,
    status: i32,
    persisted: u32,
    filtered: u32,
    sequence_no: u32,
) -> RuntimeLogReply {
    RuntimeLogReply {
        magic: RUNTIME_LOG_MAGIC,
        version: RUNTIME_LOG_VERSION,
        opcode: request.opcode,
        sequence: request.sequence,
        status,
        level: u32::from(unsafe { CURRENT_LEVEL }),
        storage_ready: u32::from(unsafe { STORAGE_READY }),
        persisted,
        filtered,
        sequence_no,
        write_failures: unsafe { WRITE_FAILURES },
        dropped: unsafe { DROPPED_RECORDS },
        reserved: 0,
    }
}

fn send_reply(reply_handle: u64, reply: &RuntimeLogReply) {
    let _ = ipc_reply_bytes(
        reply_handle,
        reply as *const RuntimeLogReply as *const u8,
        size_of::<RuntimeLogReply>() as u32,
    );
}

fn handle_log(reply_handle: u64, request: &RuntimeLogRequest) {
    if request.level > u32::from(RUNTIME_LOG_LEVEL_DEBUG) || request.reserved != 0 {
        let reply = reply_record(request, STATUS_INVALID_ARGUMENT, 0, 0, 0);
        send_reply(reply_handle, &reply);
        return;
    }
    let Some(component) = parse_text(&request.component, request.component_len) else {
        let reply = reply_record(request, STATUS_INVALID_ARGUMENT, 0, 0, 0);
        send_reply(reply_handle, &reply);
        return;
    };
    let Some(message) = parse_text(&request.message, request.message_len) else {
        let reply = reply_record(request, STATUS_INVALID_ARGUMENT, 0, 0, 0);
        send_reply(reply_handle, &reply);
        return;
    };
    if component.len() > RUNTIME_LOG_COMPONENT_MAX || message.len() > RUNTIME_LOG_MESSAGE_MAX {
        let reply = reply_record(request, STATUS_INVALID_ARGUMENT, 0, 0, 0);
        send_reply(reply_handle, &reply);
        return;
    }
    let Some(index) = component_index(component) else {
        let reply = reply_record(request, STATUS_INVALID_ARGUMENT, 0, 0, 0);
        send_reply(reply_handle, &reply);
        return;
    };

    refresh_level();
    let level = request.level as u8;
    let sequence = next_sequence();
    let configured = unsafe { CURRENT_LEVEL };
    if level > configured {
        unsafe {
            FILTERED_RECORDS = FILTERED_RECORDS.wrapping_add(1);
        }
        let reply = reply_record(request, STATUS_OK, 0, 1, sequence);
        send_reply(reply_handle, &reply);
        return;
    }

    let Some(line_len) = format_record(sequence, level, component, message) else {
        let reply = reply_record(request, STATUS_INVALID_ARGUMENT, 0, 0, sequence);
        send_reply(reply_handle, &reply);
        return;
    };
    let result = append_line(index, component, line_len);
    match result {
        Ok(()) => {
            let reply = reply_record(request, STATUS_OK, 1, 0, sequence);
            send_reply(reply_handle, &reply);
        }
        Err(status) => {
            unsafe {
                WRITE_FAILURES = WRITE_FAILURES.wrapping_add(1);
                DROPPED_RECORDS = DROPPED_RECORDS.wrapping_add(1);
            }
            log_number(
                "[RUNTIME-LOG] persistence failed status ",
                status as u64,
                " (record dropped; service continues)\n",
            );
            let reply = reply_record(request, status, 0, 0, sequence);
            send_reply(reply_handle, &reply);
        }
    }
}

fn handle_status(reply_handle: u64, request: &RuntimeLogRequest) {
    refresh_level();
    let reply = reply_record(request, STATUS_OK, 0, 0, unsafe { NEXT_SEQUENCE });
    send_reply(reply_handle, &reply);
}

fn handle_request(
    reply_handle: u64,
    payload_len: usize,
    handle_count: u32,
    installed_handles: [u64; MAX_TRANSFER_HANDLES],
) {
    for handle in installed_handles.iter().take(handle_count as usize) {
        close_handle(*handle);
    }
    if payload_len != size_of::<RuntimeLogRequest>() {
        let bad = RuntimeLogRequest {
            magic: 0,
            version: 0,
            opcode: 0,
            sequence: 0,
            level: 0,
            component_len: 0,
            message_len: 0,
            reserved: 0,
            component: [0; RUNTIME_LOG_COMPONENT_MAX],
            message: [0; RUNTIME_LOG_MESSAGE_MAX],
        };
        let reply = reply_record(&bad, STATUS_INVALID_ARGUMENT, 0, 0, 0);
        send_reply(reply_handle, &reply);
        return;
    }
    let buffer = unsafe { &*core::ptr::addr_of!(REQUEST_BUFFER.0) };
    let Some(request) = read_struct::<RuntimeLogRequest>(&buffer[..payload_len]) else {
        return;
    };
    if request.magic != RUNTIME_LOG_MAGIC || request.version != RUNTIME_LOG_VERSION {
        let reply = reply_record(&request, STATUS_INVALID_ARGUMENT, 0, 0, 0);
        send_reply(reply_handle, &reply);
        return;
    }
    match request.opcode {
        RUNTIME_LOG_OP_LOG => handle_log(reply_handle, &request),
        RUNTIME_LOG_OP_STATUS => handle_status(reply_handle, &request),
        _ => {
            let reply = reply_record(&request, STATUS_NOT_SUPPORTED, 0, 0, 0);
            send_reply(reply_handle, &reply);
        }
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[RUNTIME-LOG] FAILED: panic\n");
    exit_process(1)
}

fn event_loop() -> ! {
    loop {
        let buffer_ptr = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() };
        match ipc_receive_poll(ENDPOINT_HANDLE, buffer_ptr, MAX_IPC as u32, 1) {
            Ok(response) => {
                if response.reply_handle == 0 {
                    continue;
                }
                let payload_len = response.payload_len as usize;
                if payload_len > MAX_IPC {
                    continue;
                }
                handle_request(
                    response.reply_handle,
                    payload_len,
                    response.handle_count,
                    response.installed_handles,
                );
            }
            Err(STATUS_TIMEOUT) | Err(STATUS_CANCELED) | Err(STATUS_BUSY) => continue,
            Err(STATUS_PEER_DEAD) | Err(STATUS_STATE) | Err(STATUS_FAULT) => continue,
            Err(_) => yield_now(),
        }
    }
}

#[unsafe(no_mangle)]
#[allow(unreachable_code)]
pub extern "C" fn _start() -> ! {
    log_text("[RUNTIME-LOG] starting\n");
    init_storage();
    self_log(
        RUNTIME_LOG_LEVEL_INFO,
        "logging service ready; component=system",
    );
    log_text("[RUNTIME-LOG] ready\n");
    event_loop()
}
