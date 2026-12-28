//! Ring-3 helper for the queued-IPC revocation regression.
//!
//! Test-only: the kernel starts this image only through the
//! `storage-write-test` diagnostic service identifier. It receives the
//! caller's send/call endpoint in slot 0 (`0x0001_0001`) and a non-transferable
//! `IdentityAuthority` handle in slot 1 (`0x0001_0002`).
//!
//! The helper lowers its own trusted principal to a standard user, sends one
//! bootstrap one-way message carrying its process instance, then blocks in a
//! call that transfers a fresh endpoint. The probe receives the bootstrap
//! message, revokes this principal while the call is queued, and verifies that
//! delivery reports the current `Unauthenticated` identity.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::size_of;
use core::panic::PanicInfo;

use nova_syscall::{
    ABI_RECORD_VERSION, EndpointCreateRequest, EndpointCreateResponse, HandleTransfer,
    IdentityBindRequest, IdentityBindResponse, IdentityInfoRequest, IdentityInfoResponse,
    IpcCallRequest, IpcCallResponse, IpcSendRequest, IpcSendResponse, MAX_TRANSFER_HANDLES,
    PRINCIPAL_ROLE_STANDARD, RIGHT_CALL, RIGHT_RECEIVE, RIGHT_SEND,
    RecordHeader, STATUS_BUSY, STATUS_OK, SYS_ENDPOINT_CREATE, SYS_EXIT, SYS_GETPID,
    SYS_IDENTITY_BIND, SYS_IDENTITY_INFO, SYS_IPC_CALL, SYS_IPC_SEND, SYS_WRITE, SYS_YIELD,
    is_error,
};

const ARG_ENDPOINT_HANDLE: u64 = 0x0001_0001;
const AUTHORITY_HANDLE: u64 = 0x0001_0002;
const PAYLOAD_MAGIC: u32 = 0x5149_5043;
const REPORT_BYTES: usize = 64;

#[repr(C)]
#[derive(Clone, Copy)]
struct QueuePayload {
    magic: u32,
    kind: u32,
    sender_instance: u64,
    sender_generation: u64,
}

#[repr(C, align(8))]
struct AlignedReply([u8; REPORT_BYTES]);

static mut REPLY_BUFFER: AlignedReply = AlignedReply([0; REPORT_BYTES]);
static mut PAYLOAD: QueuePayload = QueuePayload {
    magic: 0,
    kind: 0,
    sender_instance: 0,
    sender_generation: 0,
};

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
    write_bytes(&digits[start..]);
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
    log_text("[IPC-QUEUE] FAILED: panic\n");
    exit_process(1)
}

fn fail(message: &'static str) -> ! {
    log_text("[IPC-QUEUE] FAILED: ");
    log_text(message);
    log_text("\n");
    exit_process(1)
}

fn zeroed<T>() -> T {
    unsafe { core::mem::zeroed() }
}

fn main() -> ! {
    let pid_result = unsafe { syscall4(SYS_GETPID, 0, 0, 0, 0) };
    if is_error(pid_result) || pid_result == 0 {
        fail("pid");
    }
    let pid = pid_result;

    // Lower this trusted helper to a standard user principal, exactly as a
    // bound user session would be.
    let info_request = IdentityInfoRequest {
        header: RecordHeader::new(size_of::<IdentityInfoRequest>() as u32),
    };
    let mut info: IdentityInfoResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_IDENTITY_INFO,
            (&info_request as *const IdentityInfoRequest) as u64,
            size_of::<IdentityInfoRequest>() as u64,
            (&mut info as *mut IdentityInfoResponse) as u64,
            size_of::<IdentityInfoResponse>() as u64,
        )
    };
    if is_error(result)
        || info.header.version != ABI_RECORD_VERSION
        || info.header.status != STATUS_OK
        || info.identity.validate().is_err()
    {
        fail("identity info");
    }
    let send_time = info.identity;

    let bind_request = IdentityBindRequest {
        header: RecordHeader::new(size_of::<IdentityBindRequest>() as u32),
        authority_handle: AUTHORITY_HANDLE,
        target_pid: pid,
        target_instance: send_time.sender_instance,
        target_role: PRINCIPAL_ROLE_STANDARD,
        reserved0: 0,
        account_id: 1,
        uid: 1000,
        gid: 1000,
        session_id: 1,
        reserved1: 0,
        reserved2: 0,
    };
    let mut bind_response: IdentityBindResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_IDENTITY_BIND,
            (&bind_request as *const IdentityBindRequest) as u64,
            size_of::<IdentityBindRequest>() as u64,
            (&mut bind_response as *mut IdentityBindResponse) as u64,
            size_of::<IdentityBindResponse>() as u64,
        )
    };
    if is_error(result)
        || bind_response.header.version != ABI_RECORD_VERSION
        || bind_response.header.status != STATUS_OK
        || bind_response.session_generation == 0
    {
        fail("self bind");
    }

    // Fresh endpoint to transfer with the queued call.
    let endpoint_request = EndpointCreateRequest {
        header: RecordHeader::new(size_of::<EndpointCreateRequest>() as u32),
        flags: 0,
        reserved: 0,
    };
    let mut endpoint_response: EndpointCreateResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_ENDPOINT_CREATE,
            (&endpoint_request as *const EndpointCreateRequest) as u64,
            size_of::<EndpointCreateRequest>() as u64,
            (&mut endpoint_response as *mut EndpointCreateResponse) as u64,
            size_of::<EndpointCreateResponse>() as u64,
        )
    };
    if is_error(result)
        || endpoint_response.header.version != ABI_RECORD_VERSION
        || endpoint_response.header.status != STATUS_OK
        || endpoint_response.endpoint_handle == 0
    {
        fail("endpoint create");
    }

    // Bootstrap message: report this process instance and session generation
    // so the probe can revoke the principal after the next call is queued.
    // Safety: single-threaded process; the static payload is written before
    // the syscall copies it and is not read concurrently.
    unsafe {
        PAYLOAD = QueuePayload {
            magic: PAYLOAD_MAGIC,
            kind: 1,
            sender_instance: send_time.sender_instance,
            sender_generation: bind_response.session_generation,
        };
    }
    let bootstrap = IpcSendRequest {
        header: RecordHeader::new(size_of::<IpcSendRequest>() as u32),
        flags: 0,
        handle_count: 0,
        endpoint_handle: ARG_ENDPOINT_HANDLE,
        payload_ptr: core::ptr::addr_of!(PAYLOAD) as u64,
        payload_len: size_of::<QueuePayload>() as u32,
        reserved: 0,
        timeout_ticks: 3000,
        transfers: [HandleTransfer {
            handle: 0,
            rights: 0,
            reserved: 0,
        }; MAX_TRANSFER_HANDLES],
    };
    let mut send_response: IpcSendResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_IPC_SEND,
            (&bootstrap as *const IpcSendRequest) as u64,
            size_of::<IpcSendRequest>() as u64,
            (&mut send_response as *mut IpcSendResponse) as u64,
            size_of::<IpcSendResponse>() as u64,
        )
    };
    if is_error(result)
        || send_response.header.version != ABI_RECORD_VERSION
        || send_response.header.status != STATUS_OK
    {
        fail("bootstrap send");
    }

    // Second message: a call with one transferred endpoint. This blocks until
    // the probe receives it and replies.
    // Safety: single-threaded process; the static payload is written before
    // the syscall copies it and is not read concurrently.
    unsafe {
        PAYLOAD = QueuePayload {
            magic: PAYLOAD_MAGIC,
            kind: 2,
            sender_instance: send_time.sender_instance,
            sender_generation: bind_response.session_generation,
        };
    }
    let mut transfers = [HandleTransfer {
        handle: 0,
        rights: 0,
        reserved: 0,
    }; MAX_TRANSFER_HANDLES];
    transfers[0] = HandleTransfer {
        handle: endpoint_response.endpoint_handle,
        rights: RIGHT_SEND | RIGHT_RECEIVE | RIGHT_CALL,
        reserved: 0,
    };
    let reply_ptr = unsafe { core::ptr::addr_of_mut!(REPLY_BUFFER.0).cast::<u8>() as u64 };
    let queued_call = IpcCallRequest {
        header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
        flags: 0,
        handle_count: 1,
        endpoint_handle: ARG_ENDPOINT_HANDLE,
        payload_ptr: core::ptr::addr_of!(PAYLOAD) as u64,
        payload_len: size_of::<QueuePayload>() as u32,
        reserved: 0,
        timeout_ticks: 5000,
        transfers,
        reply_ptr,
        reply_capacity: REPORT_BYTES as u32,
        reserved2: 0,
    };
    // The probe polls the endpoint with a short send to observe when this call
    // is queued. If its probe send wins the pending-sender slot first, this
    // call returns STATUS_BUSY synchronously; yield and retry until it wins the
    // slot. The probe then sees STATUS_BUSY, which proves this call is queued.
    let mut attempts = 0u32;
    let mut call_response: IpcCallResponse = zeroed();
    loop {
        let result = unsafe {
            syscall4(
                SYS_IPC_CALL,
                (&queued_call as *const IpcCallRequest) as u64,
                size_of::<IpcCallRequest>() as u64,
                (&mut call_response as *mut IpcCallResponse) as u64,
                size_of::<IpcCallResponse>() as u64,
            )
        };
        if is_error(result) || call_response.header.version != ABI_RECORD_VERSION {
            fail("queued call");
        }
        if call_response.header.status == STATUS_BUSY && attempts < 1000 {
            attempts += 1;
            let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
            continue;
        }
        if call_response.header.status != STATUS_OK
            || call_response.reply_len as usize > REPORT_BYTES
        {
            fail("queued call");
        }
        break;
    }
    log_text("[IPC-QUEUE] helper completed\n");
    exit_process(0)
}

#[unsafe(no_mangle)]
#[allow(unreachable_code)]
pub extern "C" fn _start() -> ! {
    main()
}
