//! Minimal ring-3 bootstrap supervisor.
//!
//! The kernel grants one `ServiceControl` handle (raw `0x10001` in the fresh
//! handle table). This supervisor starts the ring-3 startup overlay, reports
//! real service progress to it over one endpoint, starts the trusted storage
//! service and queries its actual state over bounded IPC, then enters the
//! neutral session after the startup overlay exits cleanly. Terminal is never
//! started automatically: the session exits with status 42 to request it, the
//! supervisor starts Terminal for that request only, and then returns to the
//! neutral session after Terminal closes or fails. Absent storage or pointer
//! hardware is reported and never blocks ordinary startup. Only the isolated
//! `storage-probe-test` diagnostic build compiles and runs the storage test
//! probe against a disposable disk. The supervisor holds no block-device handle
//! and grants nothing to itself beyond the kernel-granted control capability.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::size_of;
use core::panic::PanicInfo;

#[cfg(any(storage_probe_test, storage_write_test))]
use nova_syscall::SERVICE_ID_STORAGE_PROBE;
#[cfg(not(any(storage_probe_test, storage_write_test)))]
use nova_syscall::storage::{
    MAX_STORAGE_PATH_BYTES, STORAGE_OP_STAT, STORAGE_OP_VOLUMES, StatReply, StatRequest,
    StorageReplyHeader, StorageRequestHeader, VolumesReply, VolumesRequest,
};
use nova_syscall::{
    ABI_RECORD_VERSION, ERROR_STATE, HandleTransfer, INPUT_STATUS_REQUEST_BYTES,
    INPUT_STATUS_RESPONSE_BYTES, InputStatusRequest, InputStatusResponse, IpcCallRequest,
    IpcCallResponse, IpcSendRequest, IpcSendResponse, MAX_IPC_PAYLOAD_BYTES, MAX_TRANSFER_HANDLES,
    RecordHeader, SERVICE_ID_DISPLAY, SERVICE_ID_FILES, SERVICE_ID_HELP, SERVICE_ID_LOGGING,
    SERVICE_ID_PACKAGE_MANAGER, SERVICE_ID_SERVICE_MANAGER, SERVICE_ID_SESSION,
    SERVICE_ID_SETTINGS_APP, SERVICE_ID_SETUP, SERVICE_ID_STARTUP, SERVICE_ID_STORAGE,
    SERVICE_ID_SYSTEM_MONITOR, SERVICE_ID_TERMINAL, SERVICE_ID_WINDOW_TEST, STATUS_NOT_FOUND,
    STATUS_INVALID_ARGUMENT, STATUS_OK, STATUS_TIMEOUT, SYS_EXIT, SYS_INPUT_STATUS, SYS_IPC_CALL,
    SYS_IPC_SEND, SYS_SERVICE_START, SYS_WAIT, SYS_WRITE, ServiceStartRequest, ServiceStartResponse,
    ipc_call_retry_busy, is_error,
};
#[cfg(not(any(storage_probe_test, storage_write_test)))]
use nova_syscall::{
    EndpointCreateRequest, EndpointCreateResponse, HandleCloseRequest, HandleCloseResponse,
    IpcReceiveRequest, IpcReceiveResponse, MAX_STORAGE_VOLUMES, RIGHT_SEND, RIGHT_TRANSFER,
    SERVICE_ID_INSTALLER, STATUS_IO, STATUS_NO_DEVICE, SYS_ENDPOINT_CREATE, SYS_HANDLE_CLOSE,
    SYS_IPC_RECEIVE,
};
use nova_syscall::SYS_YIELD;

const CONTROL_HANDLE: u64 = 0x0001_0001;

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

/// Writes one complete state line in a single bounded syscall so concurrent
/// services cannot interleave output inside a marker the harness checks.
fn log_line_number(prefix: &str, value: u64, suffix: &str) {
    let prefix = prefix.as_bytes();
    let suffix = suffix.as_bytes();
    let mut line = [0u8; 128];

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
    log_text("[SVC] Supervisor FAILED: panic\n");
    exit_process(1)
}

fn fail(message: &'static str, code: u64) -> ! {
    log_text("[SVC] Supervisor FAILED: ");
    log_text(message);
    log_text("\n");
    exit_process(code)
}

fn start_service(service_id: u32, arg_handle: u64) -> Result<(u64, u64), &'static str> {
    let request = ServiceStartRequest {
        header: RecordHeader::new(size_of::<ServiceStartRequest>() as u32),
        service_id,
        flags: 0,
        control_handle: CONTROL_HANDLE,
        arg_handle,
        reserved: 0,
    };
    let mut response = ServiceStartResponse {
        header: nova_syscall::ResponseHeader::new(0),
        pid: 0,
        endpoint_handle: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_SERVICE_START,
            &request as *const ServiceStartRequest as u64,
            size_of::<ServiceStartRequest>() as u64,
            &mut response as *mut ServiceStartResponse as u64,
            size_of::<ServiceStartResponse>() as u64,
        )
    };

    if result == ERROR_STATE {
        return Err("service start returned ERROR_STATE");
    }
    if is_error(result) {
        return Err("service start syscall failed");
    }
    if response.header.version != ABI_RECORD_VERSION || response.header.status != STATUS_OK {
        return Err("service start status rejected");
    }

    Ok((response.pid, response.endpoint_handle))
}

fn wait_child(child_pid: u64) -> u64 {
    loop {
        let result = unsafe { syscall4(SYS_WAIT, child_pid, 0, 0, 0) };

        if is_error(result) {
            return result;
        }

        return result;
    }
}

/// Sends one bounded one-way progress line to the startup overlay.
fn send_startup(endpoint_handle: u64, payload: &[u8]) -> Result<(), &'static str> {
    if endpoint_handle == 0 || payload.is_empty() || payload.len() > MAX_IPC_PAYLOAD_BYTES {
        return Err("startup IPC payload rejected");
    }

    let request = IpcSendRequest {
        header: RecordHeader::new(size_of::<IpcSendRequest>() as u32),
        flags: 0,
        handle_count: 0,
        endpoint_handle,
        payload_ptr: payload.as_ptr() as u64,
        payload_len: payload.len() as u32,
        reserved: 0,
        timeout_ticks: 100,
        transfers: [HandleTransfer {
            handle: 0,
            rights: 0,
            reserved: 0,
        }; MAX_TRANSFER_HANDLES],
    };
    let mut response = IpcSendResponse {
        header: nova_syscall::ResponseHeader::new(0),
        bytes_transferred: 0,
        reserved: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_IPC_SEND,
            (&raw const request) as u64,
            size_of::<IpcSendRequest>() as u64,
            (&raw mut response) as u64,
            size_of::<IpcSendResponse>() as u64,
        )
    };

    if is_error(result) {
        return Err("startup IPC send syscall failed");
    }
    if response.header.version != ABI_RECORD_VERSION || response.header.status != STATUS_OK {
        return Err("startup IPC send rejected");
    }

    Ok(())
}

#[cfg(any(storage_probe_test, storage_write_test))]
fn abort_with_startup_error(startup_pid: u64, startup_endpoint: u64, message: &[u8]) -> ! {
    let _ = send_startup(startup_endpoint, message);
    let _ = wait_child(startup_pid);
    fail("storage probe status was not zero", 4)
}

/// Queries read-only keyboard and pointer readiness from the kernel.
fn query_input_status() -> (bool, bool) {
    let request = InputStatusRequest {
        header: RecordHeader::new(INPUT_STATUS_REQUEST_BYTES as u32),
    };
    let mut response = InputStatusResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        keyboard_ready: 0,
        mouse_ready: 0,
        reserved0: 0,
        reserved1: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_INPUT_STATUS,
            (&raw const request) as u64,
            INPUT_STATUS_REQUEST_BYTES,
            (&raw mut response) as u64,
            INPUT_STATUS_RESPONSE_BYTES,
        )
    };

    if is_error(result)
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
    {
        return (false, false);
    }

    (response.keyboard_ready != 0, response.mouse_ready != 0)
}

/// Sends honest input hardware state to the startup overlay.
fn send_input_state(
    endpoint: u64,
    keyboard_ready: bool,
    mouse_ready: bool,
) -> Result<(), &'static str> {
    match (keyboard_ready, mouse_ready) {
        (true, true) => send_startup(
            endpoint,
            b"PROGRESS:input|ready|PS/2 keyboard and pointer ready",
        ),
        (true, false) => send_startup(
            endpoint,
            b"PROGRESS:input|ready|PS/2 keyboard ready; pointer absent",
        ),
        (false, true) => send_startup(
            endpoint,
            b"PROGRESS:input|failed|Pointer ready; keyboard unavailable",
        ),
        (false, false) => {
            send_startup(endpoint, b"PROGRESS:input|failed|Input devices unavailable")
        }
    }
}

fn log_input_state(keyboard_ready: bool, mouse_ready: bool) {
    log_text("[SVC] Input state: keyboard=");
    log_text(if keyboard_ready {
        "ready"
    } else {
        "unavailable"
    });
    log_text(", pointer=");
    log_text(if mouse_ready { "ready" } else { "absent" });
    log_text(".\n");
}

/// Actual storage-service state reported over the existing volume IPC.
#[cfg(not(any(storage_probe_test, storage_write_test)))]
#[derive(Clone, Copy)]
enum StorageState {
    Volumes(u32),
    NoDevice,
    Unavailable(i32),
}

#[cfg(not(any(storage_probe_test, storage_write_test)))]
fn read_unaligned<T: Copy>(bytes: &[u8]) -> Option<T> {
    if bytes.len() != size_of::<T>() {
        return None;
    }
    // Safety: the length was checked and every caller passes plain data.
    Some(unsafe { core::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

/// Bounded one-request/one-reply IPC helper for supervisor control traffic.
/// Diagnostic builds do not use it, but keeping it unconditional lets the
/// shared logging helper build in every configuration.
fn ipc_call_payload_status(
    endpoint_handle: u64,
    payload: &[u8],
    reply: &mut [u8],
    timeout_ticks: u64,
) -> Result<usize, i32> {
    if endpoint_handle == 0
        || payload.len() > MAX_IPC_PAYLOAD_BYTES
        || reply.len() > MAX_IPC_PAYLOAD_BYTES
    {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let call = IpcCallRequest {
        header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
        flags: 0,
        handle_count: 0,
        endpoint_handle,
        payload_ptr: payload.as_ptr() as u64,
        payload_len: payload.len() as u32,
        reserved: 0,
        timeout_ticks,
        transfers: [HandleTransfer {
            handle: 0,
            rights: 0,
            reserved: 0,
        }; MAX_TRANSFER_HANDLES],
        reply_ptr: reply.as_mut_ptr() as u64,
        reply_capacity: reply.len() as u32,
        reserved2: 0,
    };
    let mut response = IpcCallResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        reply_len: 0,
        reserved: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_IPC_CALL,
            (&raw const call) as u64,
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
    let length = response.reply_len as usize;
    if length > reply.len() {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    Ok(length)
}

/// Bounded one-request/one-reply IPC helper for supervisor control traffic.
fn ipc_call_payload(
    endpoint_handle: u64,
    payload: &[u8],
    reply: &mut [u8],
    timeout_ticks: u64,
) -> Option<usize> {
    ipc_call_payload_status(endpoint_handle, payload, reply, timeout_ticks).ok()
}

/// Creates one empty temporary endpoint handle for a registry reply transfer.
#[cfg(not(any(storage_probe_test, storage_write_test)))]
fn registry_temp_endpoint() -> Option<u64> {
    let request = EndpointCreateRequest {
        header: RecordHeader::new(size_of::<EndpointCreateRequest>() as u32),
        flags: 0,
        reserved: 0,
    };
    let mut response = EndpointCreateResponse {
        header: nova_syscall::ResponseHeader::new(0),
        endpoint_handle: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_ENDPOINT_CREATE,
            (&raw const request) as u64,
            size_of::<EndpointCreateRequest>() as u64,
            (&raw mut response) as u64,
            size_of::<EndpointCreateResponse>() as u64,
        )
    };
    if is_error(result)
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
        || response.endpoint_handle == 0
    {
        return None;
    }
    Some(response.endpoint_handle)
}

#[cfg(not(any(storage_probe_test, storage_write_test)))]
fn close_temp_endpoint(handle: u64) {
    if handle == 0 {
        return;
    }
    let request = HandleCloseRequest {
        header: RecordHeader::new(size_of::<HandleCloseRequest>() as u32),
        handle,
        reserved: 0,
    };
    let mut response = HandleCloseResponse {
        header: nova_syscall::ResponseHeader::new(0),
    };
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

/// Resolves a service endpoint through the service-manager registry. Used only
/// for the trusted logging sink so logging failures never block boot.
#[cfg(not(any(storage_probe_test, storage_write_test)))]
fn registry_get_service(registry_endpoint: u64, service_id: u32) -> Option<u64> {
    if registry_endpoint == 0 {
        return None;
    }
    let temp = registry_temp_endpoint()?;
    let mut request = [0u8; 24];
    request[0..4].copy_from_slice(&0x4156_4F4Eu32.to_le_bytes());
    request[4..8].copy_from_slice(&1u32.to_le_bytes());
    request[8..12].copy_from_slice(&1u32.to_le_bytes());
    request[12..16].copy_from_slice(&1u32.to_le_bytes());
    request[16..20].copy_from_slice(&service_id.to_le_bytes());
    request[20..24].copy_from_slice(&0u32.to_le_bytes());
    let mut transfers = [HandleTransfer {
        handle: 0,
        rights: 0,
        reserved: 0,
    }; MAX_TRANSFER_HANDLES];
    transfers[0] = HandleTransfer {
        handle: temp,
        rights: RIGHT_SEND | RIGHT_TRANSFER,
        reserved: 0,
    };
    let mut reply = [0u8; 32];
    let call = IpcCallRequest {
        header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
        flags: 0,
        handle_count: 1,
        endpoint_handle: registry_endpoint,
        payload_ptr: request.as_ptr() as u64,
        payload_len: request.len() as u32,
        reserved: 0,
        timeout_ticks: 600,
        transfers,
        reply_ptr: reply.as_mut_ptr() as u64,
        reply_capacity: reply.len() as u32,
        reserved2: 0,
    };
    let mut call_response = IpcCallResponse {
        header: nova_syscall::ResponseHeader::new(0),
        reply_len: 0,
        reserved: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_IPC_CALL,
            (&raw const call) as u64,
            size_of::<IpcCallRequest>() as u64,
            (&raw mut call_response) as u64,
            size_of::<IpcCallResponse>() as u64,
        )
    };
    if is_error(result)
        || call_response.header.version != ABI_RECORD_VERSION
        || call_response.header.status != STATUS_OK
        || call_response.reply_len < 24
    {
        close_temp_endpoint(temp);
        return None;
    }
    let magic = u32::from_le_bytes([reply[0], reply[1], reply[2], reply[3]]);
    let version = u32::from_le_bytes([reply[4], reply[5], reply[6], reply[7]]);
    let status = i32::from_le_bytes([reply[16], reply[17], reply[18], reply[19]]);
    if magic != 0x4156_4F4E || version != 1 || status != STATUS_OK {
        close_temp_endpoint(temp);
        return None;
    }
    let mut delivery = [0u8; 8];
    let receive = IpcReceiveRequest {
        header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
        flags: 0,
        reserved: 0,
        endpoint_handle: temp,
        payload_ptr: delivery.as_mut_ptr() as u64,
        payload_len: delivery.len() as u32,
        reserved2: 0,
        timeout_ticks: 1_000,
    };
    let mut received = IpcReceiveResponse {
        header: nova_syscall::ResponseHeader::new(0),
        reply_handle: 0,
        sender_pid: 0,
        payload_len: 0,
        handle_count: 0,
        installed_handles: [0; MAX_TRANSFER_HANDLES],
    };
    let receive_result = unsafe {
        syscall4(
            SYS_IPC_RECEIVE,
            (&raw const receive) as u64,
            size_of::<IpcReceiveRequest>() as u64,
            (&raw mut received) as u64,
            size_of::<IpcReceiveResponse>() as u64,
        )
    };
    close_temp_endpoint(temp);
    if is_error(receive_result)
        || received.header.status != STATUS_OK
        || received.handle_count == 0
        || received.installed_handles[0] == 0
    {
        return None;
    }
    Some(received.installed_handles[0])
}

/// Sends one runtime log record to the trusted logging service. Failure is
/// ignored: logging must never block or crash boot. Diagnostic builds pass a
/// zero endpoint, so the call returns without doing anything.
fn supervisor_log(endpoint: u64, component: &str, level: u8, message: &str) {
    if endpoint == 0 || component.is_empty() || component.len() > 24 {
        return;
    }
    const COMPONENT_MAX: usize = 24;
    const MESSAGE_MAX: usize = 400;
    #[repr(C)]
    struct LogRequest {
        magic: u32,
        version: u32,
        opcode: u32,
        sequence: u32,
        level: u32,
        component_len: u32,
        message_len: u32,
        reserved: u32,
        component: [u8; COMPONENT_MAX],
        message: [u8; MESSAGE_MAX],
    }
    let mut request = LogRequest {
        magic: 0x4C52_564E,
        version: 1,
        opcode: 1,
        sequence: 1,
        level: u32::from(level),
        component_len: component.len() as u32,
        message_len: message.len().min(MESSAGE_MAX) as u32,
        reserved: 0,
        component: [0; COMPONENT_MAX],
        message: [0; MESSAGE_MAX],
    };
    request.component[..component.len()].copy_from_slice(component.as_bytes());
    let message_bytes = message.as_bytes();
    let message_len = message_bytes.len().min(MESSAGE_MAX);
    request.message[..message_len].copy_from_slice(&message_bytes[..message_len]);
    let mut reply = [0u8; 52];
    let bytes = unsafe {
        core::slice::from_raw_parts((&raw const request) as *const u8, size_of::<LogRequest>())
    };
    // The logging endpoint has one pending-sender slot. A concurrent caller
    // gets STATUS_BUSY without delivery, so yield and retry before dropping.
    let _ = ipc_call_retry_busy(
        || ipc_call_payload_status(endpoint, bytes, &mut reply, 500),
        || {
            let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
        },
    );
}

#[cfg(not(any(storage_probe_test, storage_write_test)))]
fn acquire_logging_endpoint(registry_endpoint: u64) -> u64 {
    let mut attempts = 0usize;
    while attempts < 120 {
        if let Some(endpoint) = registry_get_service(registry_endpoint, SERVICE_ID_LOGGING) {
            return endpoint;
        }
        let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
        attempts += 1;
    }
    0
}

/// Checks the first-run marker on each mounted volume. Returns true only for a
/// valid successful non-directory stat of `/system/setup-complete` with bytes.
#[cfg(not(any(storage_probe_test, storage_write_test)))]
fn setup_marker_present(endpoint_handle: u64, volume_count: u32) -> bool {
    const MARKER: &[u8] = b"/system/setup-complete";
    const ATTEMPTS: u32 = 3;
    let volumes = volume_count.min(MAX_STORAGE_VOLUMES as u32);
    // Storage may still be draining early concurrent requests, so a single
    // timeout can otherwise misread an installed disk as first-run media.
    let mut attempt = 0u32;
    while attempt < ATTEMPTS {
        let mut volume = 0u32;
        while volume < volumes {
            let mut request = StatRequest {
                header: StorageRequestHeader::new(STORAGE_OP_STAT, 64 + volume),
                volume_index: volume,
                path_len: MARKER.len() as u32,
                path: [0u8; MAX_STORAGE_PATH_BYTES],
            };
            request.path[..MARKER.len()].copy_from_slice(MARKER);
            let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    (&raw const request) as *const u8,
                    size_of::<StatRequest>(),
                )
            };
            if let Some(length) = ipc_call_payload(endpoint_handle, bytes, &mut reply, 400)
                && length >= size_of::<StatReply>()
                && let Some(stat) = read_unaligned::<StatReply>(&reply[..size_of::<StatReply>()])
                && stat.header.version == ABI_RECORD_VERSION
                && stat.header.sequence == 64 + volume
                && stat.header.status == STATUS_OK
                && stat.is_dir == 0
                && stat.size > 0
            {
                return true;
            }
            volume += 1;
        }
        let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
        attempt += 1;
    }
    false
}

#[cfg(not(any(storage_probe_test, storage_write_test)))]
#[repr(C)]
struct RegistryRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    arg: u32,
    flags: u32,
}

#[cfg(not(any(storage_probe_test, storage_write_test)))]
#[repr(C)]
#[derive(Clone, Copy)]
struct RegistryReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    value: u32,
}

/// Asks the service manager to stop an optional managed service so its display
/// ownership is released before the neutral session is restarted.
#[cfg(not(any(storage_probe_test, storage_write_test)))]
fn registry_stop_service(registry_endpoint: u64, service_id: u32) -> i32 {
    let request = RegistryRequest {
        magic: 0x4156_4F4E,
        version: 1,
        opcode: 2,
        sequence: 7,
        arg: service_id,
        flags: 0,
    };
    let mut reply = [0u8; 64];
    let bytes = unsafe {
        core::slice::from_raw_parts(
            (&raw const request) as *const u8,
            size_of::<RegistryRequest>(),
        )
    };
    if let Some(length) = ipc_call_payload(registry_endpoint, bytes, &mut reply, 600)
        && length >= size_of::<RegistryReply>()
        && let Some(reply) = read_unaligned::<RegistryReply>(&reply[..size_of::<RegistryReply>()])
        && reply.magic == 0x4156_4F4E
        && reply.version == 1
        && reply.opcode == 2
        && (reply.status == STATUS_OK || reply.status == STATUS_NOT_FOUND)
    {
        return reply.status;
    }
    STATUS_TIMEOUT
}

/// Queries `STORAGE_OP_VOLUMES` once and maps every result to a safe state.
///
/// The supervisor never treats absent storage, a timeout or a malformed reply
/// as a fatal startup error. The bounded reply buffer lives on the default
/// supervisor stack; no allocation is performed.
#[cfg(not(any(storage_probe_test, storage_write_test)))]
fn query_storage(endpoint_handle: u64) -> StorageState {
    const SEQUENCE: u32 = 1;
    let request = VolumesRequest {
        header: StorageRequestHeader::new(STORAGE_OP_VOLUMES, SEQUENCE),
    };
    let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
    let call = IpcCallRequest {
        header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
        flags: 0,
        handle_count: 0,
        endpoint_handle,
        payload_ptr: (&request as *const VolumesRequest) as u64,
        payload_len: size_of::<VolumesRequest>() as u32,
        reserved: 0,
        timeout_ticks: 100,
        transfers: [HandleTransfer {
            handle: 0,
            rights: 0,
            reserved: 0,
        }; MAX_TRANSFER_HANDLES],
        reply_ptr: reply.as_mut_ptr() as u64,
        reply_capacity: MAX_IPC_PAYLOAD_BYTES as u32,
        reserved2: 0,
    };
    let mut response = IpcCallResponse {
        header: nova_syscall::ResponseHeader::new(STATUS_OK),
        reply_len: 0,
        reserved: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_IPC_CALL,
            (&raw const call) as u64,
            size_of::<IpcCallRequest>() as u64,
            (&raw mut response) as u64,
            size_of::<IpcCallResponse>() as u64,
        )
    };

    if is_error(result) {
        return StorageState::Unavailable(STATUS_INVALID_ARGUMENT);
    }
    if response.header.version != ABI_RECORD_VERSION {
        return StorageState::Unavailable(STATUS_INVALID_ARGUMENT);
    }
    if response.header.status != STATUS_OK {
        return StorageState::Unavailable(response.header.status);
    }

    let reply_len = response.reply_len as usize;
    if reply_len > MAX_IPC_PAYLOAD_BYTES || reply_len < size_of::<StorageReplyHeader>() {
        return StorageState::Unavailable(STATUS_INVALID_ARGUMENT);
    }
    let Some(header) =
        read_unaligned::<StorageReplyHeader>(&reply[..size_of::<StorageReplyHeader>()])
    else {
        return StorageState::Unavailable(STATUS_INVALID_ARGUMENT);
    };
    if header.version != ABI_RECORD_VERSION || header.sequence != SEQUENCE {
        return StorageState::Unavailable(STATUS_INVALID_ARGUMENT);
    }
    if header.status == STATUS_NO_DEVICE {
        return StorageState::NoDevice;
    }
    if header.status != STATUS_OK {
        return StorageState::Unavailable(header.status);
    }
    if reply_len < size_of::<VolumesReply>() {
        return StorageState::Unavailable(STATUS_INVALID_ARGUMENT);
    }
    let Some(volumes) = read_unaligned::<VolumesReply>(&reply[..size_of::<VolumesReply>()]) else {
        return StorageState::Unavailable(STATUS_INVALID_ARGUMENT);
    };
    if volumes.header.version != ABI_RECORD_VERSION
        || volumes.header.status != STATUS_OK
        || volumes.header.sequence != SEQUENCE
        || volumes.count as usize > MAX_STORAGE_VOLUMES
    {
        return StorageState::Unavailable(STATUS_INVALID_ARGUMENT);
    }
    StorageState::Volumes(volumes.count)
}

#[cfg(not(any(storage_probe_test, storage_write_test)))]
fn log_storage_state(state: StorageState) {
    match state {
        StorageState::Volumes(count) => {
            log_line_number(
                "[SVC] Supervisor storage state: ",
                u64::from(count),
                " volumes available.\n",
            );
        }
        StorageState::NoDevice => {
            log_text("[SVC] Supervisor storage state: no device.\n");
        }
        StorageState::Unavailable(status) => {
            log_line_number(
                "[SVC] Supervisor storage state: unavailable (status ",
                u64::from(status as u32),
                ").\n",
            );
        }
    }
}

/// Sends an accurate bounded storage detail to the startup overlay.
#[cfg(not(any(storage_probe_test, storage_write_test)))]
fn send_storage_state(endpoint_handle: u64, state: StorageState) -> Result<(), &'static str> {
    match state {
        StorageState::NoDevice => send_startup(
            endpoint_handle,
            b"PROGRESS:storage|ready|No storage device detected",
        ),
        StorageState::Unavailable(_) => send_startup(
            endpoint_handle,
            b"PROGRESS:storage|ready|Storage unavailable",
        ),
        StorageState::Volumes(0) => send_startup(
            endpoint_handle,
            b"PROGRESS:storage|ready|No volumes available",
        ),
        StorageState::Volumes(count) => {
            const PREFIX: &[u8] = b"PROGRESS:storage|ready|";
            let mut payload = [0u8; 80];
            payload[..PREFIX.len()].copy_from_slice(PREFIX);
            let mut length = PREFIX.len();

            let mut digits = [0u8; 24];
            let mut start = digits.len();
            let mut current = u64::from(count);
            while current > 0 {
                start -= 1;
                digits[start] = b'0' + (current % 10) as u8;
                current /= 10;
            }
            let number = &digits[start..];
            payload[length..length + number.len()].copy_from_slice(number);
            length += number.len();

            let suffix: &[u8] = if count == 1 {
                b" volume available"
            } else {
                b" volumes available"
            };
            payload[length..length + suffix.len()].copy_from_slice(suffix);
            length += suffix.len();
            send_startup(endpoint_handle, &payload[..length])
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[SVC] Supervisor started.\n");

    let (startup_pid, startup_endpoint) = match start_service(SERVICE_ID_STARTUP, 0) {
        Ok(pair) => pair,
        Err(message) => fail(message, 2),
    };

    log_line_number(
        "[SVC] Supervisor started startup process PID ",
        startup_pid,
        ".\n",
    );

    let (keyboard_ready, mouse_ready) = query_input_status();
    log_input_state(keyboard_ready, mouse_ready);

    if send_startup(startup_endpoint, b"MODE:Normal").is_err()
        || send_startup(
            startup_endpoint,
            b"PROGRESS:storage|starting|Mounting volumes",
        )
        .is_err()
        || send_startup(
            startup_endpoint,
            b"PROGRESS:display|starting|Acquiring surface",
        )
        .is_err()
        || send_startup(
            startup_endpoint,
            b"PROGRESS:input|pending|Waiting for services",
        )
        .is_err()
        || send_startup(
            startup_endpoint,
            b"PROGRESS:network|pending|No network service bound",
        )
        .is_err()
        || send_startup(
            startup_endpoint,
            b"PROGRESS:audio|pending|No audio service bound",
        )
        .is_err()
    {
        fail("startup progress delivery failed", 7);
    }

    let (storage_pid, storage_endpoint) = match start_service(SERVICE_ID_STORAGE, 0) {
        Ok(pair) => pair,
        Err(message) => fail(message, 2),
    };

    log_line_number(
        "[SVC] Supervisor started storage service PID ",
        storage_pid,
        ".\n",
    );

    // The production supervisor never launches or waits for the storage
    // probe. It queries the started storage service once and continues even
    // when no device, no volume or no usable reply is available.
    let mut storage_volume_count = 0u32;
    #[cfg(not(any(storage_probe_test, storage_write_test)))]
    let mut last_storage_state = StorageState::NoDevice;
    #[cfg(not(any(storage_probe_test, storage_write_test)))]
    let mut setup_marker = false;
    #[cfg(not(any(storage_probe_test, storage_write_test)))]
    {
        let storage_state = query_storage(storage_endpoint);
        last_storage_state = storage_state;
        if let StorageState::Volumes(count) = storage_state {
            storage_volume_count = count;
            // Check the first-run marker before the service manager starts
            // concurrent storage clients, so a busy storage endpoint cannot
            // misread an installed disk as first-run media.
            setup_marker = setup_marker_present(storage_endpoint, storage_volume_count);
        }
        log_storage_state(storage_state);
        if send_storage_state(startup_endpoint, storage_state).is_err()
            || send_startup(
                startup_endpoint,
                b"PROGRESS:display|ready|Startup surface granted",
            )
            .is_err()
            || send_input_state(startup_endpoint, keyboard_ready, mouse_ready).is_err()
        {
            fail("startup progress delivery failed", 7);
        }
    }

    // Isolated development diagnostic: only the dedicated test build embeds
    // and runs the ring-3 storage probe against its disposable disk fixture.
    #[cfg(any(storage_probe_test, storage_write_test))]
    {
        if send_startup(
            startup_endpoint,
            b"PROGRESS:storage|ready|Volumes available",
        )
        .is_err()
            || send_startup(
                startup_endpoint,
                b"PROGRESS:display|ready|Startup surface granted",
            )
            .is_err()
            || send_input_state(startup_endpoint, keyboard_ready, mouse_ready).is_err()
        {
            fail("startup progress delivery failed", 7);
        }

        let (probe_pid, _) = match start_service(SERVICE_ID_STORAGE_PROBE, storage_endpoint) {
            Ok(pair) => pair,
            Err(message) => fail(message, 3),
        };

        log_line_number(
            "[SVC] Supervisor started storage probe PID ",
            probe_pid,
            ".\n",
        );

        let mut probe_status = wait_child(probe_pid);

        #[cfg(storage_write_test)]
        if probe_status == 42 {
            log_text(
                "[SVC] Supervisor observed cleanup fixture exit 42; starting storage probe verifier.\n",
            );
            let (verifier_pid, _) = match start_service(SERVICE_ID_STORAGE_PROBE, storage_endpoint)
            {
                Ok(pair) => pair,
                Err(message) => fail(message, 3),
            };
            log_line_number(
                "[SVC] Supervisor started storage probe verifier PID ",
                verifier_pid,
                ".\n",
            );
            probe_status = wait_child(verifier_pid);
        }

        if probe_status != 0 {
            log_line_number(
                "[SVC] Supervisor FAILED: storage probe status ",
                probe_status,
                ".\n",
            );
            abort_with_startup_error(
                startup_pid,
                startup_endpoint,
                b"ERROR:storage|Storage probe reported a failure",
            );
        }

        log_text("[SVC] Supervisor observed storage probe exit 0.\n");
    }

    // Start the service registry before startup completes so managed
    // background services exist before first-run setup or the session.
    let mut registry_endpoint = 0u64;
    let mut log_endpoint = 0u64;
    #[cfg(not(any(storage_probe_test, storage_write_test)))]
    {
        let (service_manager_pid, service_manager_endpoint) =
            match start_service(SERVICE_ID_SERVICE_MANAGER, storage_endpoint) {
                Ok(pair) => pair,
                Err(message) => fail(message, 5),
            };
        registry_endpoint = service_manager_endpoint;
        log_line_number(
            "[SVC] Supervisor started service manager PID ",
            service_manager_pid,
            ".\n",
        );
    }

    if send_startup(startup_endpoint, b"READY").is_err() {
        fail("startup READY delivery failed", 7);
    }

    log_text("[SVC] Supervisor sent startup READY.\n");

    let startup_status = wait_child(startup_pid);
    log_line_number(
        "[SVC] Supervisor observed startup exit status ",
        startup_status,
        ".\n",
    );

    if startup_status != 0 {
        fail("startup overlay did not complete", 6);
    }

    log_text("[SVC] Supervisor observed startup exit 0.\n");

    #[cfg(not(any(storage_probe_test, storage_write_test)))]
    {
        log_endpoint = acquire_logging_endpoint(registry_endpoint);
        supervisor_log(
            log_endpoint,
            "supervisor",
            3,
            "Runtime logging endpoint resolved from the service registry",
        );
        supervisor_log(
            log_endpoint,
            "supervisor",
            2,
            "Supervisor started; startup overlay exited 0",
        );
        supervisor_log(log_endpoint, "startup", 2, "[BOOT] NOVA kernel is alive.");
        supervisor_log(
            log_endpoint,
            "startup",
            2,
            "[SVC] Supervisor sent startup READY.",
        );
        supervisor_log(log_endpoint, "startup", 2, "NOVA BOOT OK");
    }

    #[cfg(not(any(storage_probe_test, storage_write_test)))]
    {
        let installer_requested = match last_storage_state {
            StorageState::Volumes(0) => true,
            StorageState::Unavailable(status) if status == STATUS_IO => true,
            _ => false,
        };
        if installer_requested {
            log_text("[SVC] Installer conditions detected: target has no mounted volumes.\n");
            supervisor_log(
                log_endpoint,
                "supervisor",
                2,
                "Installer conditions detected; launching installer",
            );
            match start_service(SERVICE_ID_INSTALLER, 0) {
                Ok((installer_pid, _)) => {
                    log_line_number(
                        "[SVC] Supervisor started installer PID ",
                        installer_pid,
                        ".\n",
                    );
                    let installer_status = wait_child(installer_pid);
                    log_line_number(
                        "[SVC] Supervisor observed installer exit status ",
                        installer_status,
                        ".\n",
                    );
                    if installer_status == 0 {
                        log_text("[SVC] Installer completed successfully; reboot required.\n");
                        exit_process(0);
                    }
                    if installer_status == 2 {
                        log_text("[SVC] Installer cancelled by user.\n");
                        exit_process(0);
                    }
                    log_line_number(
                        "[SVC] Installer FAILED with status ",
                        installer_status,
                        ".\n",
                    );
                    exit_process(6);
                }
                Err(message) => {
                    log_text("[SVC] Installer not available (");
                    log_text(message);
                    log_text("); continuing normal boot.\n");
                }
            }
        }
        if !installer_requested {
            if storage_volume_count == 0 {
                log_text("[SVC] No storage volumes for first-run setup; continuing to session.\n");
            } else if setup_marker {
                log_text("[SVC] First-run setup marker present; normal boot.\n");
            } else {
                log_text("[SVC] First-run setup marker absent; starting setup.\n");
                supervisor_log(log_endpoint, "supervisor", 2, "First-run setup starting");
                let (setup_pid, _) = match start_service(SERVICE_ID_SETUP, registry_endpoint) {
                    Ok(pair) => pair,
                    Err(message) => fail(message, 5),
                };
                log_line_number(
                    "[SVC] Supervisor started first-run setup PID ",
                    setup_pid,
                    ".\n",
                );
                let setup_status = wait_child(setup_pid);
                log_line_number(
                    "[SVC] Supervisor observed first-run setup exit status ",
                    setup_status,
                    ".\n",
                );
                if setup_status != 0 {
                    fail("first-run setup did not complete", 6);
                }
                log_text("[SVC] First-run setup complete; continuing to session.\n");
                supervisor_log(
                    log_endpoint,
                    "supervisor",
                    2,
                    "First-run setup completed; starting neutral session",
                );
            }
        }
    }

    // Neutral session is the normal landing experience. Terminal is only
    // launched after the session explicitly requests it and exits.
    loop {
        let (session_pid, _) = match start_service(SERVICE_ID_SESSION, 0) {
            Ok(pair) => pair,
            Err(message) => fail(message, 5),
        };

        log_line_number(
            "[SVC] Supervisor started neutral session PID ",
            session_pid,
            ".\n",
        );
        supervisor_log(log_endpoint, "session", 2, "Neutral session started");

        let session_status = wait_child(session_pid);
        log_line_number(
            "[SVC] Supervisor observed neutral session exit status ",
            session_status,
            ".\n",
        );

        if session_status != 42 && !(43..=48).contains(&session_status) {
            if session_status == 0 {
                log_text("[SVC] Neutral session completed.\n");
                exit_process(0);
            }
            log_text("[SVC] Neutral session failed; no automatic Terminal launch.\n");
            exit_process(6);
        }

        if session_status >= 43 && session_status <= 48 {
            #[cfg(not(any(storage_probe_test, storage_write_test)))]
            {
                let (service_id, name): (u32, &'static str) = match session_status {
                    43 => (SERVICE_ID_WINDOW_TEST, "two-window test"),
                    44 => (SERVICE_ID_FILES, "Files"),
                    45 => (SERVICE_ID_SETTINGS_APP, "Settings"),
                    46 => (SERVICE_ID_SYSTEM_MONITOR, "System Monitor"),
                    47 => (SERVICE_ID_PACKAGE_MANAGER, "Package Manager"),
                    _ => (SERVICE_ID_HELP, "Help"),
                };
                log_text("[SVC] Neutral session requested application launch: ");
                log_text(name);
                log_text(".\n");
                let (app_pid, _) = match start_service(service_id, registry_endpoint) {
                    Ok(pair) => pair,
                    Err(message) => {
                        log_text("[SVC] Application launch failed: ");
                        log_text(message);
                        log_text("\n");
                        let _ = registry_stop_service(registry_endpoint, SERVICE_ID_DISPLAY);
                        log_text(
                            "[SVC] Application launch failed; returning to neutral session.\n",
                        );
                        continue;
                    }
                };
                log_line_number("[SVC] Supervisor started application PID ", app_pid, ".\n");
                supervisor_log(
                    log_endpoint,
                    "supervisor",
                    2,
                    "Application launch requested by neutral session",
                );
                let app_status = wait_child(app_pid);
                log_line_number(
                    "[SVC] Supervisor observed application exit status ",
                    app_status,
                    ".\n",
                );
                let stop_status = registry_stop_service(registry_endpoint, SERVICE_ID_DISPLAY);
                log_line_number(
                    "[SVC] Display service release status ",
                    stop_status as u64,
                    ".\n",
                );
                log_text("[SVC] Application ended; returning to neutral session.\n");
                supervisor_log(
                    log_endpoint,
                    "session",
                    2,
                    "Application ended; neutral session restored",
                );
                continue;
            }
            #[cfg(any(storage_probe_test, storage_write_test))]
            {
                log_text("[SVC] Application launch is unavailable in diagnostic build.\n");
                exit_process(6);
            }
        }

        log_text("[SVC] Neutral session requested explicit Terminal launch.\n");

        let (terminal_pid, _) = match start_service(SERVICE_ID_TERMINAL, registry_endpoint) {
            Ok(pair) => pair,
            Err(message) => fail(message, 5),
        };

        log_line_number(
            "[SVC] Supervisor started Terminal PID ",
            terminal_pid,
            ".\n",
        );

        let terminal_status = wait_child(terminal_pid);
        log_line_number(
            "[SVC] Supervisor observed Terminal exit status ",
            terminal_status,
            ".\n",
        );

        if terminal_status == 0 {
            log_text("[SVC] Terminal closed cleanly; returning to neutral session.\n");
        } else {
            log_text("[SVC] Terminal ended abnormally; returning to neutral session.\n");
        }
    }
}
