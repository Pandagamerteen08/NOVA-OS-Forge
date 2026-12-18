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

#[cfg(storage_probe_test)]
use nova_syscall::SERVICE_ID_STORAGE_PROBE;
#[cfg(not(storage_probe_test))]
use nova_syscall::storage::{
    STORAGE_OP_VOLUMES, StorageReplyHeader, StorageRequestHeader, VolumesReply, VolumesRequest,
};
use nova_syscall::{
    ABI_RECORD_VERSION, ERROR_STATE, HandleTransfer, INPUT_STATUS_REQUEST_BYTES,
    INPUT_STATUS_RESPONSE_BYTES, InputStatusRequest, InputStatusResponse, IpcSendRequest,
    IpcSendResponse, MAX_IPC_PAYLOAD_BYTES, MAX_TRANSFER_HANDLES, RecordHeader,
    SERVICE_ID_SESSION, SERVICE_ID_STARTUP, SERVICE_ID_STORAGE, SERVICE_ID_TERMINAL, STATUS_OK,
    SYS_EXIT, SYS_INPUT_STATUS, SYS_IPC_SEND, SYS_SERVICE_START, SYS_WAIT, SYS_WRITE,
    ServiceStartRequest, ServiceStartResponse, is_error,
};
#[cfg(not(storage_probe_test))]
use nova_syscall::{
    IpcCallRequest, IpcCallResponse, MAX_STORAGE_VOLUMES, STATUS_INVALID_ARGUMENT,
    STATUS_NO_DEVICE, SYS_IPC_CALL,
};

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

#[cfg(storage_probe_test)]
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
fn send_input_state(endpoint: u64, keyboard_ready: bool, mouse_ready: bool) -> Result<(), &'static str> {
    match (keyboard_ready, mouse_ready) {
        (true, true) => send_startup(endpoint, b"PROGRESS:input|ready|PS/2 keyboard and pointer ready"),
        (true, false) => send_startup(endpoint, b"PROGRESS:input|ready|PS/2 keyboard ready; pointer absent"),
        (false, true) => send_startup(endpoint, b"PROGRESS:input|failed|Pointer ready; keyboard unavailable"),
        (false, false) => send_startup(endpoint, b"PROGRESS:input|failed|Input devices unavailable"),
    }
}

fn log_input_state(keyboard_ready: bool, mouse_ready: bool) {
    log_text("[SVC] Input state: keyboard=");
    log_text(if keyboard_ready { "ready" } else { "unavailable" });
    log_text(", pointer=");
    log_text(if mouse_ready { "ready" } else { "absent" });
    log_text(".\n");
}

/// Actual storage-service state reported over the existing volume IPC.
#[cfg(not(storage_probe_test))]
#[derive(Clone, Copy)]
enum StorageState {
    Volumes(u32),
    NoDevice,
    Unavailable(i32),
}

#[cfg(not(storage_probe_test))]
fn read_unaligned<T: Copy>(bytes: &[u8]) -> Option<T> {
    if bytes.len() != size_of::<T>() {
        return None;
    }
    // Safety: the length was checked and every caller passes plain data.
    Some(unsafe { core::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

/// Queries `STORAGE_OP_VOLUMES` once and maps every result to a safe state.
///
/// The supervisor never treats absent storage, a timeout or a malformed reply
/// as a fatal startup error. The bounded reply buffer lives on the default
/// supervisor stack; no allocation is performed.
#[cfg(not(storage_probe_test))]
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

#[cfg(not(storage_probe_test))]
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
#[cfg(not(storage_probe_test))]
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
    #[cfg(not(storage_probe_test))]
    {
        let storage_state = query_storage(storage_endpoint);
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
    #[cfg(storage_probe_test)]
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

        let probe_status = wait_child(probe_pid);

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

    // Neutral session is the normal landing experience. Terminal is only
    // launched after the session explicitly requests it and exits.
    loop {
        let (session_pid, _) = match start_service(SERVICE_ID_SESSION, 0) {
            Ok(pair) => pair,
            Err(message) => fail(message, 5),
        };

        log_line_number("[SVC] Supervisor started neutral session PID ", session_pid, ".\n");

        let session_status = wait_child(session_pid);
        log_line_number(
            "[SVC] Supervisor observed neutral session exit status ",
            session_status,
            ".\n",
        );

        if session_status != 42 {
            if session_status == 0 {
                log_text("[SVC] Neutral session completed.\n");
                exit_process(0);
            }
            log_text("[SVC] Neutral session failed; no automatic Terminal launch.\n");
            exit_process(6);
        }

        log_text("[SVC] Neutral session requested explicit Terminal launch.\n");

        let (terminal_pid, _) = match start_service(SERVICE_ID_TERMINAL, storage_endpoint) {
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
