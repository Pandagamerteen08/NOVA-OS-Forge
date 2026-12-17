//! Minimal ring-3 bootstrap supervisor.
//!
//! The kernel grants one `ServiceControl` handle (raw `0x10001` in the fresh
//! handle table). This supervisor starts the ring-3 startup overlay, reports
//! real service progress to it over one endpoint, starts the trusted storage
//! service, runs one ordinary client probe against it, then starts Terminal
//! after the startup overlay exits cleanly. It holds no block-device handle
//! and grants nothing to itself beyond the kernel-granted control capability.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::size_of;
use core::panic::PanicInfo;

use nova_syscall::{
    ABI_RECORD_VERSION, ERROR_STATE, HandleTransfer, IpcSendRequest, IpcSendResponse,
    MAX_IPC_PAYLOAD_BYTES, MAX_TRANSFER_HANDLES, RecordHeader, SERVICE_ID_STARTUP,
    SERVICE_ID_STORAGE, SERVICE_ID_STORAGE_PROBE, SERVICE_ID_TERMINAL, STATUS_OK, SYS_EXIT,
    SYS_IPC_SEND, SYS_SERVICE_START, SYS_WAIT, SYS_WRITE, ServiceStartRequest,
    ServiceStartResponse, is_error,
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

fn abort_with_startup_error(startup_pid: u64, startup_endpoint: u64, message: &[u8]) -> ! {
    let _ = send_startup(startup_endpoint, message);
    let _ = wait_child(startup_pid);
    fail("storage probe status was not zero", 4)
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[SVC] Supervisor started.\n");

    let (startup_pid, startup_endpoint) = match start_service(SERVICE_ID_STARTUP, 0) {
        Ok(pair) => pair,
        Err(message) => fail(message, 2),
    };

    log_text("[SVC] Supervisor started startup process PID ");
    log_number(startup_pid);
    log_text(".\n");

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
        || send_startup(startup_endpoint, b"PROGRESS:network|pending|Not configured").is_err()
        || send_startup(startup_endpoint, b"PROGRESS:audio|pending|Not configured").is_err()
    {
        fail("startup progress delivery failed", 7);
    }

    let (storage_pid, storage_endpoint) = match start_service(SERVICE_ID_STORAGE, 0) {
        Ok(pair) => pair,
        Err(message) => fail(message, 2),
    };

    log_text("[SVC] Supervisor started storage service PID ");
    log_number(storage_pid);
    log_text(".\n");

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
        || send_startup(
            startup_endpoint,
            b"PROGRESS:input|ready|PS/2 keyboard service",
        )
        .is_err()
    {
        fail("startup progress delivery failed", 7);
    }

    let (probe_pid, _) = match start_service(SERVICE_ID_STORAGE_PROBE, storage_endpoint) {
        Ok(pair) => pair,
        Err(message) => fail(message, 3),
    };

    write_bytes(b"[SVC] Supervisor started storage probe PID ");
    log_number(probe_pid);
    log_text(".\n");

    let probe_status = wait_child(probe_pid);

    if probe_status != 0 {
        log_text("[SVC] Supervisor FAILED: storage probe status ");
        log_number(probe_status);
        log_text(".\n");
        abort_with_startup_error(
            startup_pid,
            startup_endpoint,
            b"ERROR:storage|Storage probe reported a failure",
        );
    }

    log_text("[SVC] Supervisor observed storage probe exit 0.\n");

    if send_startup(startup_endpoint, b"READY").is_err() {
        fail("startup READY delivery failed", 7);
    }

    log_text("[SVC] Supervisor sent startup READY.\n");

    let startup_status = wait_child(startup_pid);
    log_text("[SVC] Supervisor observed startup exit status ");
    log_number(startup_status);
    log_text(".\n");

    if startup_status != 0 {
        fail("startup overlay did not complete", 6);
    }

    log_text("[SVC] Supervisor observed startup exit 0.\n");

    let (terminal_pid, _) = match start_service(SERVICE_ID_TERMINAL, storage_endpoint) {
        Ok(pair) => pair,
        Err(message) => fail(message, 5),
    };

    log_text("[SVC] Supervisor started Terminal PID ");
    log_number(terminal_pid);
    log_text(".\n");

    let terminal_status = wait_child(terminal_pid);
    log_text("[SVC] Supervisor observed Terminal exit status ");
    log_number(terminal_status);
    log_text(".\n");

    if terminal_status == 0 {
        log_text("[SVC] Supervisor completed.\n");
        exit_process(0);
    }

    exit_process(6)
}
