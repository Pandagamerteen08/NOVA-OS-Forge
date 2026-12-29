//! Shared bounded ring-3 helpers for the Wave 2 system services.
//!
//! This file is included by the service-manager, settings, accounts and
//! package services. It contains only `no_std` syscall wrappers, bounded IPC
//! helpers, the storage protocol v2 client, and small formatting helpers. It
//! owns no global state beyond static IPC/storage buffers private to each
//! compiled service binary.

#![allow(dead_code)]

use core::mem::size_of;

use nova_syscall::storage::{
    CloseFileRequest, OpenFileRequest, StorageReplyHeader, StorageRequestHeader, VolumesReply,
    VolumesRequest,
};
use nova_syscall::{
    ABI_RECORD_VERSION, CallerIdentity, ERROR_ARGUMENT, ERROR_FAULT, ERROR_INVALID,
    ERROR_PERMISSION, ERROR_STATE, HandleCloseRequest, HandleCloseResponse, HandleTransfer,
    IdentityBindRequest, IdentityBindResponse, IdentityVerifyRequest, IdentityVerifyResponse,
    IpcCallRequest, IpcCallResponse, IpcReceiveIdentityResponse, IpcReceiveRequest,
    IpcReceiveResponse, IpcReplyRequest, IpcReplyResponse, IpcSendRequest, IpcSendResponse,
    MAX_IPC_PAYLOAD_BYTES, MAX_STORAGE_VOLUMES, MAX_TRANSFER_HANDLES, PRINCIPAL_ROLE_NONE,
    RandomRequest, RandomResponse, RecordHeader, ResponseHeader, SYS_EXIT, SYS_HANDLE_CLOSE,
    SYS_IDENTITY_BIND, SYS_IDENTITY_VERIFY, SYS_IPC_CALL, SYS_IPC_RECEIVE,
    SYS_IPC_RECEIVE_IDENTITY, SYS_IPC_REPLY, SYS_IPC_SEND, SYS_SERVICE_START, SYS_UPTIME_INFO,
    SYS_WAIT_TRY, SYS_WRITE, SYS_YIELD, ServiceStartRequest, ServiceStartResponse,
    UPTIME_INFO_BYTES, UptimeInfo, WaitTryRequest, WaitTryResponse, is_error,
};

/// IPC payload upper bound re-exported for service-local receive buffers.
pub const MAX_IPC: usize = MAX_IPC_PAYLOAD_BYTES;

/// Timeout in scheduler ticks (100 Hz) for ordinary storage requests.
pub const STORAGE_TIMEOUT_TICKS: u64 = 2000;

/// Timeout for control/reply operations that involve another service.
pub const CONTROL_TIMEOUT_TICKS: u64 = 1000;

/// A 16-byte aligned static buffer used by IPC records.
#[repr(align(16))]
pub struct Aligned<const N: usize>(pub [u8; N]);

/// Inline syscall wrapper matching the service ABI.
///
/// # Safety
/// The kernel validates all user pointers and arguments. Callers must pass
/// pointers to live buffers for the duration of the call.
#[inline]
pub unsafe fn syscall4(number: u64, a: u64, b: u64, c: u64, d: u64) -> u64 {
    let result: u64;
    // Safety: the kernel preserves callee-saved registers and declares every
    // caller-saved register clobbered here.
    unsafe {
        core::arch::asm!(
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

/// Maps a legacy top-five syscall error to an ABI status code.
pub const fn syscall_error_status(result: u64) -> i32 {
    if result == ERROR_INVALID {
        1
    } else if result == ERROR_FAULT {
        2
    } else if result == ERROR_ARGUMENT {
        1
    } else if result == ERROR_STATE {
        4
    } else if result == ERROR_PERMISSION {
        3
    } else {
        18
    }
}

/// Writes bytes to the serial console through bounded syscalls.
pub fn write_bytes(bytes: &[u8]) {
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

/// Logs one text line (callers include the newline when desired).
pub fn log_text(text: &str) {
    write_bytes(text.as_bytes());
}

/// Logs decimal number with prefix/suffix in one syscall-sized write.
pub fn log_number(prefix: &str, value: u64, suffix: &str) {
    let prefix = prefix.as_bytes();
    let suffix = suffix.as_bytes();
    let mut line = [0u8; 192];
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

/// Ends the service process.
pub fn exit_process(code: u64) -> ! {
    let _ = unsafe { syscall4(SYS_EXIT, code, 0, 0, 0) };
    loop {
        unsafe {
            core::arch::asm!("pause", options(nomem, nostack));
        }
    }
}

/// Yields the service task once.
pub fn yield_now() {
    let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
}

/// Reads a little-endian `Copy` plain record from bytes.
pub fn read_struct<T: Copy>(bytes: &[u8]) -> Option<T> {
    if bytes.len() != size_of::<T>() {
        return None;
    }
    // Safety: length matches and all callers pass plain data records.
    Some(unsafe { core::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

/// Performs one bounded synchronous IPC call. Returns reply byte length only
/// when the transport and the peer response header both report success.
pub fn ipc_call_raw(
    endpoint_handle: u64,
    payload_ptr: *const u8,
    payload_len: u32,
    reply_ptr: *mut u8,
    reply_capacity: u32,
    timeout_ticks: u64,
) -> Result<u32, i32> {
    if endpoint_handle == 0 || payload_len as usize > MAX_IPC || reply_capacity as usize > MAX_IPC {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let request = IpcCallRequest {
        header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
        flags: 0,
        handle_count: 0,
        endpoint_handle,
        payload_ptr: payload_ptr as u64,
        payload_len,
        reserved: 0,
        timeout_ticks,
        transfers: [HandleTransfer {
            handle: 0,
            rights: 0,
            reserved: 0,
        }; MAX_TRANSFER_HANDLES],
        reply_ptr: reply_ptr as u64,
        reply_capacity,
        reserved2: 0,
    };
    let mut response = IpcCallResponse {
        header: ResponseHeader::new(0),
        reply_len: 0,
        reserved: 0,
    };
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
        return Err(syscall_error_status(result));
    }
    if response.header.version != ABI_RECORD_VERSION {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    if response.header.status != nova_syscall::STATUS_OK {
        return Err(response.header.status);
    }
    if response.reply_len as usize > reply_capacity as usize {
        return Err(nova_syscall::STATUS_FAULT);
    }
    Ok(response.reply_len)
}

/// Polls one endpoint with a bounded timeout. Returns `Err(STATUS_TIMEOUT)`
/// when no message arrived; callers treat that as an idle tick.
pub fn ipc_receive_poll(
    endpoint_handle: u64,
    payload_ptr: *mut u8,
    payload_capacity: u32,
    timeout_ticks: u64,
) -> Result<IpcReceiveResponse, i32> {
    if endpoint_handle == 0 || payload_capacity as usize > MAX_IPC {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let request = IpcReceiveRequest {
        header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
        flags: 0,
        reserved: 0,
        endpoint_handle,
        payload_ptr: payload_ptr as u64,
        payload_len: payload_capacity,
        reserved2: 0,
        timeout_ticks,
    };
    let mut response = IpcReceiveResponse {
        header: ResponseHeader::new(0),
        reply_handle: 0,
        sender_pid: 0,
        payload_len: 0,
        handle_count: 0,
        installed_handles: [0; MAX_TRANSFER_HANDLES],
    };
    let result = unsafe {
        syscall4(
            SYS_IPC_RECEIVE,
            &request as *const IpcReceiveRequest as u64,
            size_of::<IpcReceiveRequest>() as u64,
            &mut response as *mut IpcReceiveResponse as u64,
            size_of::<IpcReceiveResponse>() as u64,
        )
    };
    if is_error(result) {
        return Err(syscall_error_status(result));
    }
    if response.header.version != ABI_RECORD_VERSION {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    if response.header.status != nova_syscall::STATUS_OK {
        return Err(response.header.status);
    }
    Ok(response)
}

/// Polls one endpoint and returns the kernel-captured sender identity.
///
/// This is the additive syscall-48 path used by services that must authorize
/// requests from the kernel-provided principal rather than message fields.
/// Error and timeout behavior mirrors [`ipc_receive_poll`].
pub fn ipc_receive_identity_poll(
    endpoint_handle: u64,
    payload_ptr: *mut u8,
    payload_capacity: u32,
    timeout_ticks: u64,
) -> Result<IpcReceiveIdentityResponse, i32> {
    if endpoint_handle == 0 || payload_capacity as usize > MAX_IPC {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let request = IpcReceiveRequest {
        header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
        flags: 0,
        reserved: 0,
        endpoint_handle,
        payload_ptr: payload_ptr as u64,
        payload_len: payload_capacity,
        reserved2: 0,
        timeout_ticks,
    };
    let mut response = IpcReceiveIdentityResponse {
        response: IpcReceiveResponse {
            header: ResponseHeader::new(0),
            reply_handle: 0,
            sender_pid: 0,
            payload_len: 0,
            handle_count: 0,
            installed_handles: [0; MAX_TRANSFER_HANDLES],
        },
        identity: CallerIdentity::EMPTY,
    };
    let result = unsafe {
        syscall4(
            SYS_IPC_RECEIVE_IDENTITY,
            &request as *const IpcReceiveRequest as u64,
            size_of::<IpcReceiveRequest>() as u64,
            &mut response as *mut IpcReceiveIdentityResponse as u64,
            size_of::<IpcReceiveIdentityResponse>() as u64,
        )
    };
    if is_error(result) {
        return Err(syscall_error_status(result));
    }
    if response.response.header.version != ABI_RECORD_VERSION {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    if response.response.header.status != nova_syscall::STATUS_OK {
        return Err(response.response.header.status);
    }
    Ok(response)
}

/// Binds or revokes an account principal for one live target process instance.
///
/// The kernel validates the authority capability, the target instance token
/// and System-principal protection, and allocates the session generation.
/// Revocation uses `target_role = PRINCIPAL_ROLE_NONE` with zero account
/// fields and returns the target process to `Unauthenticated`.
pub fn identity_bind(
    authority_handle: u64,
    target_pid: u64,
    target_instance: u64,
    role: u32,
    account_id: u32,
    uid: u32,
    gid: u32,
    session_id: u32,
) -> Result<u64, i32> {
    if authority_handle == 0 {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let request = IdentityBindRequest {
        header: RecordHeader::new(size_of::<IdentityBindRequest>() as u32),
        authority_handle,
        target_pid,
        target_instance,
        target_role: role,
        reserved0: 0,
        account_id,
        uid,
        gid,
        session_id,
        reserved1: 0,
        reserved2: 0,
    };
    let mut response = IdentityBindResponse {
        header: ResponseHeader::new(0),
        session_generation: 0,
        reserved: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_IDENTITY_BIND,
            &request as *const IdentityBindRequest as u64,
            size_of::<IdentityBindRequest>() as u64,
            &mut response as *mut IdentityBindResponse as u64,
            size_of::<IdentityBindResponse>() as u64,
        )
    };
    if is_error(result) {
        return Err(syscall_error_status(result));
    }
    if response.header.version != ABI_RECORD_VERSION {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    if response.header.status != nova_syscall::STATUS_OK {
        return Err(response.header.status);
    }
    Ok(response.session_generation)
}

/// Revokes one bound user principal back to `Unauthenticated`.
pub fn identity_revoke(
    authority_handle: u64,
    target_pid: u64,
    target_instance: u64,
) -> Result<(), i32> {
    identity_bind(
        authority_handle,
        target_pid,
        target_instance,
        PRINCIPAL_ROLE_NONE,
        0,
        0,
        0,
        0,
    )
    .map(|_| ())
}

/// Checks whether a known process instance is still the live principal owner.
///
/// Only trusted System services may call this check. `Ok(true)` means the
/// same live process instance still holds a principal; `Ok(false)` means the
/// process exited, was reaped or its PID now belongs to another instance.
pub fn identity_verify(target_pid: u64, target_instance: u64) -> Result<bool, i32> {
    if target_pid == 0 || target_instance == 0 {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let request = IdentityVerifyRequest {
        header: RecordHeader::new(size_of::<IdentityVerifyRequest>() as u32),
        target_pid,
        target_instance,
    };
    let mut response = IdentityVerifyResponse {
        header: ResponseHeader::new(0),
        live: 0,
        reserved: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_IDENTITY_VERIFY,
            &request as *const IdentityVerifyRequest as u64,
            size_of::<IdentityVerifyRequest>() as u64,
            &mut response as *mut IdentityVerifyResponse as u64,
            size_of::<IdentityVerifyResponse>() as u64,
        )
    };
    if is_error(result) {
        return Err(syscall_error_status(result));
    }
    if response.header.version != ABI_RECORD_VERSION || response.reserved != 0 {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    if response.header.status == nova_syscall::STATUS_OK {
        Ok(response.live == 1)
    } else if response.header.status == nova_syscall::STATUS_STALE_IDENTITY {
        Ok(false)
    } else {
        Err(response.header.status)
    }
}

/// Replies once to a pending synchronous call.
pub fn ipc_reply_bytes(reply_handle: u64, payload: *const u8, payload_len: u32) -> bool {
    if reply_handle == 0 || payload_len as usize > MAX_IPC {
        return false;
    }
    let request = IpcReplyRequest {
        header: RecordHeader::new(size_of::<IpcReplyRequest>() as u32),
        flags: 0,
        reserved: 0,
        reply_handle,
        payload_ptr: payload as u64,
        payload_len,
        reserved2: 0,
    };
    let mut response = IpcReplyResponse {
        header: ResponseHeader::new(0),
        delivered: 0,
        reserved: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_IPC_REPLY,
            &request as *const IpcReplyRequest as u64,
            size_of::<IpcReplyRequest>() as u64,
            &mut response as *mut IpcReplyResponse as u64,
            size_of::<IpcReplyResponse>() as u64,
        )
    };
    !is_error(result)
        && response.header.version == ABI_RECORD_VERSION
        && response.header.status == nova_syscall::STATUS_OK
}

/// Sends one bounded message, optionally transferring one endpoint handle.
pub fn ipc_send_oneway(
    endpoint_handle: u64,
    payload: *const u8,
    payload_len: u32,
    transfer_handle: u64,
    transfer_rights: u32,
    timeout_ticks: u64,
) -> Result<(), i32> {
    if endpoint_handle == 0 || payload_len as usize > MAX_IPC {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let mut transfers = [HandleTransfer {
        handle: 0,
        rights: 0,
        reserved: 0,
    }; MAX_TRANSFER_HANDLES];
    let handle_count = if transfer_handle != 0 {
        transfers[0] = HandleTransfer {
            handle: transfer_handle,
            rights: transfer_rights,
            reserved: 0,
        };
        1
    } else {
        0
    };
    let request = IpcSendRequest {
        header: RecordHeader::new(size_of::<IpcSendRequest>() as u32),
        flags: 0,
        handle_count,
        endpoint_handle,
        payload_ptr: payload as u64,
        payload_len,
        reserved: 0,
        timeout_ticks,
        transfers,
    };
    let mut response = IpcSendResponse {
        header: ResponseHeader::new(0),
        bytes_transferred: 0,
        reserved: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_IPC_SEND,
            &request as *const IpcSendRequest as u64,
            size_of::<IpcSendRequest>() as u64,
            &mut response as *mut IpcSendResponse as u64,
            size_of::<IpcSendResponse>() as u64,
        )
    };
    if is_error(result) {
        return Err(syscall_error_status(result));
    }
    if response.header.version != ABI_RECORD_VERSION
        || response.header.status != nova_syscall::STATUS_OK
    {
        return Err(nova_syscall::STATUS_STATE);
    }
    Ok(())
}

/// Closes one handle in the calling service table.
pub fn close_handle(handle: u64) {
    if handle == 0 {
        return;
    }
    let request = HandleCloseRequest {
        header: RecordHeader::new(size_of::<HandleCloseRequest>() as u32),
        handle,
        reserved: 0,
    };
    let mut response = HandleCloseResponse {
        header: ResponseHeader::new(0),
    };
    let _ = unsafe {
        syscall4(
            SYS_HANDLE_CLOSE,
            &request as *const HandleCloseRequest as u64,
            size_of::<HandleCloseRequest>() as u64,
            &mut response as *mut HandleCloseResponse as u64,
            size_of::<HandleCloseResponse>() as u64,
        )
    };
}

/// Starts one kernel-registered service through a `ServiceControl` handle.
pub fn service_start(
    control_handle: u64,
    service_id: u32,
    arg_handle: u64,
) -> Result<(u64, u64), i32> {
    let request = ServiceStartRequest {
        header: RecordHeader::new(size_of::<ServiceStartRequest>() as u32),
        service_id,
        flags: 0,
        control_handle,
        arg_handle,
        reserved: 0,
    };
    let mut response = ServiceStartResponse {
        header: ResponseHeader::new(0),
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
    if is_error(result) {
        return Err(syscall_error_status(result));
    }
    if response.header.version != ABI_RECORD_VERSION {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    if response.header.status != nova_syscall::STATUS_OK {
        return Err(response.header.status);
    }
    Ok((response.pid, response.endpoint_handle))
}

/// Non-blocking child wait. Returns `(state, exit_code)` where state 0 is
/// running, 1 is exited/reaped and 2 is not a live child.
pub fn wait_try(pid: u64) -> Result<(u32, u64), i32> {
    let request = WaitTryRequest {
        header: RecordHeader::new(size_of::<WaitTryRequest>() as u32),
        pid,
    };
    let mut response = WaitTryResponse {
        header: ResponseHeader::new(0),
        state: 2,
        reserved: 0,
        exit_code: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_WAIT_TRY,
            &request as *const WaitTryRequest as u64,
            size_of::<WaitTryRequest>() as u64,
            &mut response as *mut WaitTryResponse as u64,
            size_of::<WaitTryResponse>() as u64,
        )
    };
    if is_error(result) {
        return Err(syscall_error_status(result));
    }
    if response.header.version != ABI_RECORD_VERSION
        || response.header.status != nova_syscall::STATUS_OK
    {
        return Err(response.header.status);
    }
    Ok((response.state, response.exit_code))
}

/// Reads monotonic whole seconds when the kernel time source is available.
pub fn uptime_seconds() -> Option<u64> {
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
            &mut uptime as *mut UptimeInfo as u64,
            UPTIME_INFO_BYTES,
            0,
            0,
        )
    };
    if result == 0 && uptime.available != 0 {
        Some(uptime.seconds)
    } else {
        None
    }
}

/// Reads monotonic milliseconds (whole seconds plus subsecond millis) when the
/// kernel time source is available. Used for bounded lifecycle timers.
pub fn uptime_millis() -> Option<u64> {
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
            &mut uptime as *mut UptimeInfo as u64,
            UPTIME_INFO_BYTES,
            0,
            0,
        )
    };
    if result == 0 && uptime.available != 0 {
        Some(
            uptime
                .seconds
                .saturating_mul(1000)
                .saturating_add(u64::from(uptime.subsecond_millis)),
        )
    } else {
        None
    }
}

/// Fills `out` (at most 256 bytes) from real kernel-provided randomness.
pub fn random_bytes(out: &mut [u8]) -> Result<(), i32> {
    if out.is_empty() || out.len() > 256 {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let request = RandomRequest {
        header: RecordHeader::new(size_of::<RandomRequest>() as u32),
        length: out.len() as u32,
        reserved: 0,
        buffer_ptr: out.as_mut_ptr() as u64,
    };
    let mut response = RandomResponse {
        header: ResponseHeader::new(0),
        bytes_written: 0,
        reserved: 0,
        source: 0,
        reserved2: 0,
    };
    let result = unsafe {
        syscall4(
            nova_syscall::SYS_RANDOM,
            &request as *const RandomRequest as u64,
            size_of::<RandomRequest>() as u64,
            &mut response as *mut RandomResponse as u64,
            size_of::<RandomResponse>() as u64,
        )
    };
    if is_error(result) {
        return Err(syscall_error_status(result));
    }
    if response.header.version != ABI_RECORD_VERSION
        || response.header.status != nova_syscall::STATUS_OK
        || response.bytes_written as usize != out.len()
    {
        return Err(nova_syscall::STATUS_NOT_SUPPORTED);
    }
    Ok(())
}

// ============================================================
// Storage protocol v2 client
// ============================================================

/// New storage FS code for bounded NovaFS volumes.
pub const STORAGE_FS_NOVAFS: u32 = 4;
const STORAGE_FS_FAT32: u32 = 3;

const STORAGE_OP_VOLUMES: u32 = 1;
const STORAGE_OP_OPEN: u32 = 6;
const STORAGE_OP_CLOSE: u32 = 8;
const STORAGE_OP_OPEN_WRITE: u32 = 10;
const STORAGE_OP_WRITE: u32 = 11;
const STORAGE_OP_READ_BIG: u32 = 12;
const STORAGE_OP_TRUNCATE: u32 = 13;
const STORAGE_OP_CREATE: u32 = 14;
const STORAGE_OP_MKDIR: u32 = 15;
const STORAGE_OP_REMOVE: u32 = 16;
const STORAGE_OP_RENAME: u32 = 17;
const STORAGE_OP_FLUSH: u32 = 18;

const MAX_STORAGE_PATH: usize = 128;
const MAX_BIG_CHUNK: usize = 4096;

/// Open-for-write request.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OpenWriteRequest {
    pub header: StorageRequestHeader,
    pub volume_index: u32,
    pub path_len: u32,
    pub create: u32,
    pub truncate: u32,
    pub reserved: u32,
    pub path: [u8; MAX_STORAGE_PATH],
}

/// Open-for-write reply.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct OpenWriteReply {
    pub header: StorageReplyHeader,
    pub file_handle: u64,
    pub size: u64,
}

/// Chunked write request (4136 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WriteFileRequest {
    pub header: StorageRequestHeader,
    pub file_handle: u64,
    pub offset: u64,
    pub data_len: u32,
    pub reserved: u32,
    pub data: [u8; MAX_BIG_CHUNK],
}

/// Chunked write reply.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct WriteFileReply {
    pub header: StorageReplyHeader,
    pub written: u32,
    pub reserved: u32,
}

/// Chunked read request.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ReadBigRequest {
    pub header: StorageRequestHeader,
    pub file_handle: u64,
    pub offset: u64,
    pub max_len: u32,
    pub reserved: u32,
}

/// Chunked read reply (4120 bytes). Read through the aligned static reply
/// buffer; never copy this whole value onto the stack.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ReadBigReply {
    pub header: StorageReplyHeader,
    pub data_len: u32,
    pub reserved: u32,
    pub data: [u8; MAX_BIG_CHUNK],
}

/// Truncate request.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TruncateFileRequest {
    pub header: StorageRequestHeader,
    pub file_handle: u64,
    pub size: u64,
}

/// Truncate reply.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TruncateFileReply {
    pub header: StorageReplyHeader,
    pub size: u64,
}

/// Path operation request (CREATE/MKDIR).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PathOpRequest {
    pub header: StorageRequestHeader,
    pub volume_index: u32,
    pub path_len: u32,
    pub path: [u8; MAX_STORAGE_PATH],
}

/// Remove request.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RemoveRequest {
    pub header: StorageRequestHeader,
    pub volume_index: u32,
    pub path_len: u32,
    pub recurse: u32,
    pub reserved: u32,
    pub path: [u8; MAX_STORAGE_PATH],
}

/// Rename request.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RenameRequest {
    pub header: StorageRequestHeader,
    pub volume_index: u32,
    pub old_len: u32,
    pub new_len: u32,
    pub reserved: u32,
    pub old_path: [u8; MAX_STORAGE_PATH],
    pub new_path: [u8; MAX_STORAGE_PATH],
}

/// Flush request.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FlushRequest {
    pub header: StorageRequestHeader,
}

/// Header-only file-operation reply.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct FileOpReply {
    pub header: StorageReplyHeader,
    pub reserved: u64,
}

static mut STORAGE_REQUEST: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);
static mut WRITE_REQUEST: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);
static mut STORAGE_REPLY: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);
static mut STORAGE_SEQ: u32 = 1;

fn next_storage_seq() -> u32 {
    // Safety: every service is single-threaded.
    unsafe {
        let seq = STORAGE_SEQ;
        STORAGE_SEQ = STORAGE_SEQ.wrapping_add(1);
        if STORAGE_SEQ == 0 {
            STORAGE_SEQ = 1;
        }
        seq
    }
}

fn storage_call(
    endpoint: u64,
    request_ptr: *const u8,
    request_len: u32,
) -> Result<&'static [u8], i32> {
    let reply_ptr = unsafe { core::ptr::addr_of_mut!(STORAGE_REPLY.0).cast::<u8>() };
    // The storage service is single-threaded and its endpoint has one pending
    // sender slot. Services start concurrently and probe storage at the same
    // time, so retry a temporarily busy endpoint instead of treating it as
    // unavailable storage.
    let mut attempts = 0u32;
    let reply_len = loop {
        match ipc_call_raw(
            endpoint,
            request_ptr,
            request_len,
            reply_ptr,
            MAX_IPC as u32,
            STORAGE_TIMEOUT_TICKS,
        ) {
            Ok(length) => break length as usize,
            Err(status)
                if (status == nova_syscall::STATUS_BUSY
                    || status == nova_syscall::STATUS_STATE)
                    && attempts < 400 =>
            {
                attempts += 1;
                yield_now();
            }
            Err(status) => return Err(status),
        }
    };
    // Safety: the static reply buffer is written by the kernel for reply_len
    // bytes and this service is single-threaded.
    let bytes = unsafe { core::slice::from_raw_parts(reply_ptr, reply_len) };
    if bytes.len() < size_of::<StorageReplyHeader>() {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let Some(header) = read_struct::<StorageReplyHeader>(&bytes[..size_of::<StorageReplyHeader>()])
    else {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    };
    if header.version != ABI_RECORD_VERSION {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    if header.status != nova_syscall::STATUS_OK {
        return Err(header.status);
    }
    Ok(bytes)
}

fn copy_path(path: &str, out: &mut [u8; MAX_STORAGE_PATH]) -> Result<u32, i32> {
    let bytes = path.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_STORAGE_PATH || !bytes.starts_with(b"/") {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    out.fill(0);
    out[..bytes.len()].copy_from_slice(bytes);
    Ok(bytes.len() as u32)
}

/// Reads the volume list from the storage service.
pub fn storage_volumes(endpoint: u64) -> Result<VolumesReply, i32> {
    let seq = next_storage_seq();
    let request = VolumesRequest {
        header: StorageRequestHeader::new(STORAGE_OP_VOLUMES, seq),
    };
    let reply = storage_call(
        endpoint,
        &request as *const VolumesRequest as *const u8,
        size_of::<VolumesRequest>() as u32,
    )?;
    let Some(parsed) = read_struct::<VolumesReply>(reply) else {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    };
    if parsed.header.sequence != seq {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    Ok(parsed)
}

/// Opens an existing file for reading through the legacy OPEN opcode.
pub fn storage_open_read(endpoint: u64, volume: u32, path: &str) -> Result<(u64, u64), i32> {
    let seq = next_storage_seq();
    let mut request = OpenFileRequest {
        header: StorageRequestHeader::new(STORAGE_OP_OPEN, seq),
        volume_index: volume,
        path_len: 0,
        path: [0; MAX_STORAGE_PATH],
    };
    request.path_len = copy_path(path, &mut request.path)?;
    let reply = storage_call(
        endpoint,
        &request as *const OpenFileRequest as *const u8,
        size_of::<OpenFileRequest>() as u32,
    )?;
    if reply.len() < size_of::<nova_syscall::storage::OpenFileReply>() {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let Some(parsed) = read_struct::<nova_syscall::storage::OpenFileReply>(reply) else {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    };
    if parsed.header.sequence != seq {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    Ok((parsed.file_handle, parsed.size))
}

/// Opens or creates a file for writing.
pub fn storage_open_write(
    endpoint: u64,
    volume: u32,
    path: &str,
    create: bool,
    truncate: bool,
) -> Result<(u64, u64), i32> {
    let seq = next_storage_seq();
    let mut request = OpenWriteRequest {
        header: StorageRequestHeader::new(STORAGE_OP_OPEN_WRITE, seq),
        volume_index: volume,
        path_len: 0,
        create: u32::from(create),
        truncate: u32::from(truncate),
        reserved: 0,
        path: [0; MAX_STORAGE_PATH],
    };
    request.path_len = copy_path(path, &mut request.path)?;
    let reply = storage_call(
        endpoint,
        &request as *const OpenWriteRequest as *const u8,
        size_of::<OpenWriteRequest>() as u32,
    )?;
    if reply.len() < size_of::<OpenWriteReply>() {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let Some(parsed) = read_struct::<OpenWriteReply>(reply) else {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    };
    if parsed.header.sequence != seq {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    Ok((parsed.file_handle, parsed.size))
}

/// Writes one bounded chunk at an offset.
pub fn storage_write_handle(
    endpoint: u64,
    file_handle: u64,
    offset: u64,
    data: &[u8],
) -> Result<u32, i32> {
    if data.is_empty() || data.len() > MAX_BIG_CHUNK {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let seq = next_storage_seq();
    let request_ptr = unsafe { core::ptr::addr_of_mut!(WRITE_REQUEST.0).cast::<u8>() };
    // Safety: the aligned static write buffer is owned by this single-threaded
    // service. It is zeroed before the plain record fields are written.
    unsafe {
        core::ptr::write_bytes(request_ptr, 0, size_of::<WriteFileRequest>());
        let request = &mut *request_ptr.cast::<WriteFileRequest>();
        request.header = StorageRequestHeader::new(STORAGE_OP_WRITE, seq);
        request.file_handle = file_handle;
        request.offset = offset;
        request.data_len = data.len() as u32;
        request.data[..data.len()].copy_from_slice(data);
    }
    let reply = storage_call(endpoint, request_ptr, size_of::<WriteFileRequest>() as u32)?;
    if reply.len() < size_of::<WriteFileReply>() {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let Some(parsed) = read_struct::<WriteFileReply>(reply) else {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    };
    if parsed.header.sequence != seq {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    Ok(parsed.written)
}

/// Closes one service file handle.
pub fn storage_close(endpoint: u64, file_handle: u64) -> Result<(), i32> {
    let seq = next_storage_seq();
    let request = CloseFileRequest {
        header: StorageRequestHeader::new(STORAGE_OP_CLOSE, seq),
        file_handle,
    };
    let _ = storage_call(
        endpoint,
        &request as *const CloseFileRequest as *const u8,
        size_of::<CloseFileRequest>() as u32,
    )?;
    Ok(())
}

/// Flushes pending storage writes.
pub fn storage_flush(endpoint: u64) -> Result<(), i32> {
    let seq = next_storage_seq();
    let request = FlushRequest {
        header: StorageRequestHeader::new(STORAGE_OP_FLUSH, seq),
    };
    let _ = storage_call(
        endpoint,
        &request as *const FlushRequest as *const u8,
        size_of::<FlushRequest>() as u32,
    )?;
    Ok(())
}

/// Reads an existing file through legacy OPEN and 4 KiB READ_BIG records.
pub fn storage_read_file(
    endpoint: u64,
    volume: u32,
    path: &str,
    out: &mut [u8],
) -> Result<usize, i32> {
    let (handle, size) = storage_open_read(endpoint, volume, path)?;
    let result = (|| -> Result<usize, i32> {
        let mut offset = 0u64;
        let mut out_len = 0usize;
        let limit = size.min(out.len() as u64);
        while (offset < limit) && out_len < out.len() {
            let seq = next_storage_seq();
            let request = ReadBigRequest {
                header: StorageRequestHeader::new(STORAGE_OP_READ_BIG, seq),
                file_handle: handle,
                offset,
                max_len: MAX_BIG_CHUNK as u32,
                reserved: 0,
            };
            let reply = match storage_call(
                endpoint,
                &request as *const ReadBigRequest as *const u8,
                size_of::<ReadBigRequest>() as u32,
            ) {
                Ok(reply) => reply,
                Err(status) => {
                    if status == nova_syscall::STATUS_END_OF_FILE {
                        break;
                    }
                    return Err(status);
                }
            };
            if reply.len() < 24 || reply.len() > size_of::<ReadBigReply>() {
                return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
            }
            let Some(header) = read_struct::<StorageReplyHeader>(&reply[..16]) else {
                return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
            };
            if header.sequence != seq {
                return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
            }
            let data_len =
                u32::from_le_bytes([reply[16], reply[17], reply[18], reply[19]]) as usize;
            if data_len > MAX_BIG_CHUNK || reply.len() < 24 + data_len {
                return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
            }
            if data_len == 0 {
                break;
            }
            let take = data_len.min(out.len() - out_len);
            out[out_len..out_len + take].copy_from_slice(&reply[24..24 + take]);
            out_len += take;
            offset += data_len as u64;
        }
        Ok(out_len)
    })();
    let _ = storage_close(endpoint, handle);
    result
}

/// Writes a complete file using bounded 4 KiB records and flush/close.
pub fn storage_write_file(endpoint: u64, volume: u32, path: &str, data: &[u8]) -> Result<(), i32> {
    let (handle, _) = storage_open_write(endpoint, volume, path, true, true)?;
    let mut result = Ok(());
    let mut offset = 0u64;
    while offset < data.len() as u64 {
        let start = offset as usize;
        let end = (start + MAX_BIG_CHUNK).min(data.len());
        match storage_write_handle(endpoint, handle, offset, &data[start..end]) {
            Ok(written) if written as usize == end - start => {
                offset += written as u64;
            }
            Ok(_) => {
                result = Err(nova_syscall::STATUS_IO);
                break;
            }
            Err(status) => {
                result = Err(status);
                break;
            }
        }
    }
    if result.is_ok() {
        result = storage_flush(endpoint);
    }
    let close_result = storage_close(endpoint, handle);
    if result.is_ok() {
        result = close_result;
    }
    result
}

/// Removes a path.
pub fn storage_remove(endpoint: u64, volume: u32, path: &str, recurse: bool) -> Result<(), i32> {
    let seq = next_storage_seq();
    let mut request = RemoveRequest {
        header: StorageRequestHeader::new(STORAGE_OP_REMOVE, seq),
        volume_index: volume,
        path_len: 0,
        recurse: u32::from(recurse),
        reserved: 0,
        path: [0; MAX_STORAGE_PATH],
    };
    request.path_len = copy_path(path, &mut request.path)?;
    let reply = storage_call(
        endpoint,
        &request as *const RemoveRequest as *const u8,
        size_of::<RemoveRequest>() as u32,
    )?;
    if reply.len() < size_of::<FileOpReply>() {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    Ok(())
}

/// Renames/moves one path.
pub fn storage_rename(
    endpoint: u64,
    volume: u32,
    old_path: &str,
    new_path: &str,
) -> Result<(), i32> {
    let seq = next_storage_seq();
    let mut request = RenameRequest {
        header: StorageRequestHeader::new(STORAGE_OP_RENAME, seq),
        volume_index: volume,
        old_len: 0,
        new_len: 0,
        reserved: 0,
        old_path: [0; MAX_STORAGE_PATH],
        new_path: [0; MAX_STORAGE_PATH],
    };
    request.old_len = copy_path(old_path, &mut request.old_path)?;
    request.new_len = copy_path(new_path, &mut request.new_path)?;
    let reply = storage_call(
        endpoint,
        &request as *const RenameRequest as *const u8,
        size_of::<RenameRequest>() as u32,
    )?;
    if reply.len() < size_of::<FileOpReply>() {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    Ok(())
}

/// Creates a directory when it does not already exist. Callers ignore the
/// result and probe write access directly so an already-existing directory is
/// not treated as a failure.
pub fn storage_mkdir(endpoint: u64, volume: u32, path: &str) -> Result<(), i32> {
    let seq = next_storage_seq();
    let mut request = PathOpRequest {
        header: StorageRequestHeader::new(STORAGE_OP_MKDIR, seq),
        volume_index: volume,
        path_len: 0,
        path: [0; MAX_STORAGE_PATH],
    };
    request.path_len = copy_path(path, &mut request.path)?;
    let reply = storage_call(
        endpoint,
        &request as *const PathOpRequest as *const u8,
        size_of::<PathOpRequest>() as u32,
    )?;
    if reply.len() < size_of::<FileOpReply>() {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    Ok(())
}

/// Creates an empty file.
pub fn storage_create(endpoint: u64, volume: u32, path: &str) -> Result<(), i32> {
    let seq = next_storage_seq();
    let mut request = PathOpRequest {
        header: StorageRequestHeader::new(STORAGE_OP_CREATE, seq),
        volume_index: volume,
        path_len: 0,
        path: [0; MAX_STORAGE_PATH],
    };
    request.path_len = copy_path(path, &mut request.path)?;
    let reply = storage_call(
        endpoint,
        &request as *const PathOpRequest as *const u8,
        size_of::<PathOpRequest>() as u32,
    )?;
    if reply.len() < size_of::<FileOpReply>() {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    Ok(())
}

/// Finds the first volume that the storage service mounted writable
/// (FAT32 or NovaFS) and ensures `/system` exists. The storage service owns
/// the authority on mount writability, so services do not race with extra
/// write/remove probes at boot; every real write still reports its failure.
///
/// Services start concurrently and can hit a busy, slow or briefly timed-out
/// storage endpoint while it is still serving another startup request. Retry
/// transient statuses within a bounded 15-second window instead of treating
/// the service as having no writable storage for the rest of the boot.
pub fn find_writable_volume(endpoint: u64) -> Option<u32> {
    let mut retry = nova_service_manager::discovery::DiscoveryRetry::new(uptime_millis());
    let volumes = loop {
        match storage_volumes(endpoint) {
            Ok(volumes) => break volumes,
            Err(status) => {
                let transient = status == nova_syscall::STATUS_BUSY
                    || status == nova_syscall::STATUS_STATE
                    || status == nova_syscall::STATUS_TIMEOUT;
                match retry.on_failure(transient, uptime_millis()) {
                    nova_service_manager::discovery::DiscoveryDecision::Retry => {
                        for _ in 0..nova_service_manager::discovery::DISCOVERY_YIELD_STRIDES {
                            yield_now();
                        }
                    }
                    nova_service_manager::discovery::DiscoveryDecision::GiveUp
                    | nova_service_manager::discovery::DiscoveryDecision::Stop => return None,
                }
            }
        }
    };
    let count = volumes.count.min(MAX_STORAGE_VOLUMES as u32);
    let mut index = 0u32;
    while index < count {
        let entry = volumes.volumes[index as usize];
        let fs_ok = entry.fs_type == STORAGE_FS_FAT32 || entry.fs_type == STORAGE_FS_NOVAFS;
        if fs_ok && entry.writable != 0 {
            let _ = storage_mkdir(endpoint, index, "/system");
            return Some(index);
        }
        index += 1;
    }
    None
}

/// Atomically replaces a file through a temporary path where the storage
/// service supports rename. Falls back cleanly with an error if any stage
/// fails; it never claims a failed write succeeded.
pub fn storage_write_file_atomic(
    endpoint: u64,
    volume: u32,
    path: &str,
    data: &[u8],
) -> Result<(), i32> {
    let path_bytes = path.as_bytes();
    if path_bytes.len() + 4 > MAX_STORAGE_PATH {
        return storage_write_file(endpoint, volume, path, data);
    }
    let mut temp = [0u8; MAX_STORAGE_PATH];
    temp[..path_bytes.len()].copy_from_slice(path_bytes);
    temp[path_bytes.len()..path_bytes.len() + 4].copy_from_slice(b".tmp");
    let temp_len = path_bytes.len() + 4;
    let temp_str = core::str::from_utf8(&temp[..temp_len])
        .map_err(|_| nova_syscall::STATUS_INVALID_ARGUMENT)?;
    storage_write_file(endpoint, volume, temp_str, data)?;
    match storage_remove(endpoint, volume, path, false) {
        Ok(()) | Err(nova_syscall::STATUS_NOT_FOUND) => {}
        Err(status) => return Err(status),
    }
    storage_rename(endpoint, volume, temp_str, path)
}

/// Opens a legacy file handle and returns its size; used by callers that want
/// to truncate or replace a file directly.
pub fn storage_truncate(endpoint: u64, file_handle: u64, size: u64) -> Result<u64, i32> {
    let seq = next_storage_seq();
    let request = TruncateFileRequest {
        header: StorageRequestHeader::new(STORAGE_OP_TRUNCATE, seq),
        file_handle,
        size,
    };
    let reply = storage_call(
        endpoint,
        &request as *const TruncateFileRequest as *const u8,
        size_of::<TruncateFileRequest>() as u32,
    )?;
    if reply.len() < size_of::<TruncateFileReply>() {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let Some(parsed) = read_struct::<TruncateFileReply>(reply) else {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    };
    Ok(parsed.size)
}

/// Minimal text copy helper for bounded reply records.
pub fn copy_text(source: &str, destination: &mut [u8]) -> u32 {
    let bytes = source.as_bytes();
    let length = bytes.len().min(destination.len());
    destination[..length].copy_from_slice(&bytes[..length]);
    length as u32
}

/// Copies a validated UTF-8 field out of a request record into a stack string
/// buffer. Returns `None` for empty, overlong, non-UTF-8 or NUL-containing
/// input.
pub fn parse_text<'a>(field: &'a [u8], declared_len: u32) -> Option<&'a str> {
    let length = declared_len as usize;
    if length == 0 || length > field.len() {
        return None;
    }
    let bytes = &field[..length];
    if bytes.contains(&0) {
        return None;
    }
    core::str::from_utf8(bytes).ok()
}

/// Exposes an aligned static buffer type for service receive loops.
pub type IpcBuffer = Aligned<MAX_IPC>;

// ============================================================
// RUNTIME LOGGING CLIENT
// ============================================================

/// Magic for bounded runtime logging IPC records (`"NVRL"` little-endian).
pub const RUNTIME_LOG_MAGIC: u32 = 0x4C52_564E;
/// Runtime logging protocol version.
pub const RUNTIME_LOG_VERSION: u32 = 1;
/// Append one structured record.
pub const RUNTIME_LOG_OP_LOG: u32 = 1;
/// Query logging service state.
pub const RUNTIME_LOG_OP_STATUS: u32 = 2;
/// Maximum component identifier bytes (approved names fit).
pub const RUNTIME_LOG_COMPONENT_MAX: usize = 24;
/// Maximum message bytes in one record.
pub const RUNTIME_LOG_MESSAGE_MAX: usize = 400;
/// Error level numeric threshold.
pub const RUNTIME_LOG_LEVEL_ERROR: u8 = 0;
/// Warning level numeric threshold.
pub const RUNTIME_LOG_LEVEL_WARNING: u8 = 1;
/// Info level numeric threshold (default).
pub const RUNTIME_LOG_LEVEL_INFO: u8 = 2;
/// Debug level numeric threshold.
pub const RUNTIME_LOG_LEVEL_DEBUG: u8 = 3;

/// Fixed runtime logging request record (456 bytes, within one IPC payload).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RuntimeLogRequest {
    pub magic: u32,
    pub version: u32,
    pub opcode: u32,
    pub sequence: u32,
    pub level: u32,
    pub component_len: u32,
    pub message_len: u32,
    pub reserved: u32,
    pub component: [u8; RUNTIME_LOG_COMPONENT_MAX],
    pub message: [u8; RUNTIME_LOG_MESSAGE_MAX],
}

/// Fixed runtime logging reply record (52 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RuntimeLogReply {
    pub magic: u32,
    pub version: u32,
    pub opcode: u32,
    pub sequence: u32,
    pub status: i32,
    pub level: u32,
    pub storage_ready: u32,
    pub persisted: u32,
    pub filtered: u32,
    pub sequence_no: u32,
    pub write_failures: u32,
    pub dropped: u32,
    pub reserved: u32,
}

const _: () = assert!(size_of::<RuntimeLogRequest>() == 456);
const _: () = assert!(size_of::<RuntimeLogRequest>() <= MAX_IPC);
const _: () = assert!(size_of::<RuntimeLogReply>() == 52);

static mut RUNTIME_LOG_SEQUENCE: u32 = 1;

fn next_runtime_log_sequence() -> u32 {
    // Safety: every service is single-threaded.
    unsafe {
        let value = RUNTIME_LOG_SEQUENCE;
        RUNTIME_LOG_SEQUENCE = RUNTIME_LOG_SEQUENCE.wrapping_add(1);
        if RUNTIME_LOG_SEQUENCE == 0 {
            RUNTIME_LOG_SEQUENCE = 1;
        }
        value
    }
}

/// Sends one structured runtime log record to the trusted logging service.
///
/// `level` is one of `RUNTIME_LOG_LEVEL_*`. Component and message are bounded
/// and validated; callers treat any error as non-fatal because logging must
/// never crash an application or service.
pub fn send_runtime_log(
    endpoint: u64,
    component: &str,
    level: u8,
    message: &str,
) -> Result<RuntimeLogReply, i32> {
    if endpoint == 0
        || component.is_empty()
        || component.len() > RUNTIME_LOG_COMPONENT_MAX
        || message.len() > RUNTIME_LOG_MESSAGE_MAX
        || level > RUNTIME_LOG_LEVEL_DEBUG
    {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    let sequence = next_runtime_log_sequence();
    let mut request = RuntimeLogRequest {
        magic: RUNTIME_LOG_MAGIC,
        version: RUNTIME_LOG_VERSION,
        opcode: RUNTIME_LOG_OP_LOG,
        sequence,
        level: u32::from(level),
        component_len: component.len() as u32,
        message_len: message.len() as u32,
        reserved: 0,
        component: [0; RUNTIME_LOG_COMPONENT_MAX],
        message: [0; RUNTIME_LOG_MESSAGE_MAX],
    };
    request.component[..component.len()].copy_from_slice(component.as_bytes());
    request.message[..message.len()].copy_from_slice(message.as_bytes());
    let mut reply = RuntimeLogReply {
        magic: 0,
        version: 0,
        opcode: 0,
        sequence: 0,
        status: nova_syscall::STATUS_IO,
        level: 0,
        storage_ready: 0,
        persisted: 0,
        filtered: 0,
        sequence_no: 0,
        write_failures: 0,
        dropped: 0,
        reserved: 0,
    };
    // The logging endpoint has one pending-sender slot. A concurrent caller
    // gets STATUS_BUSY without delivery, so yield and retry in that case.
    let mut busy_attempts = 0u32;
    let reply_len = loop {
        match ipc_call_raw(
            endpoint,
            &request as *const RuntimeLogRequest as *const u8,
            size_of::<RuntimeLogRequest>() as u32,
            &mut reply as *mut RuntimeLogReply as *mut u8,
            size_of::<RuntimeLogReply>() as u32,
            500,
        ) {
            Err(status)
                if nova_syscall::should_retry_ipc_busy(status, busy_attempts) =>
            {
                busy_attempts += 1;
                yield_now();
            }
            other => break other?,
        }
    };
    if reply_len as usize != size_of::<RuntimeLogReply>() {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    if reply.magic != RUNTIME_LOG_MAGIC
        || reply.version != RUNTIME_LOG_VERSION
        || reply.opcode != RUNTIME_LOG_OP_LOG
        || reply.sequence != sequence
    {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    if reply.status != nova_syscall::STATUS_OK {
        return Err(reply.status);
    }
    Ok(reply)
}
