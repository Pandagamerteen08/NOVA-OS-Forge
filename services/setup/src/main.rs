//! Native NOVA first-run setup service (ring-3, freestanding).
//!
//! Handles supplied by the kernel setup launch:
//! - `0x0001_0001`: service-manager registry endpoint
//! - `0x0001_0002`: reserved local endpoint handle
//!
//! The service also owns the display and keyboard while active. It collects
//! the initial owner account, regional baseline, display theme, privacy and
//! audio preferences, then persists them through the trusted accounts,
//! settings and storage services obtained from the registry. It never fakes
//! persistence: a missing service or failed write shows an error screen and
//! exits nonzero unless retried successfully.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::{MaybeUninit, size_of};
use core::panic::PanicInfo;
use core::ptr::addr_of_mut;

use nova_syscall::key;
use nova_syscall::storage::{
    CloseFileRequest, STORAGE_OP_CLOSE, STORAGE_OP_VOLUMES, StorageReplyHeader,
    StorageRequestHeader, VolumesReply, VolumesRequest,
};
use nova_syscall::{
    ABI_RECORD_VERSION, EndpointCreateRequest, EndpointCreateResponse, HandleCloseRequest,
    HandleCloseResponse, HandleTransfer, INPUT_POLL_KEYBOARD, INPUT_POLL_REQUEST_BYTES,
    INPUT_POLL_RESPONSE_BYTES, InputPollRequest, InputPollResponse, IpcCallRequest,
    IpcCallResponse, IpcReceiveRequest, IpcReceiveResponse, MAX_TRANSFER_HANDLES,
    MODIFIER_CAPS_LOCK, MODIFIER_SHIFT, RIGHT_SEND, RIGHT_TRANSFER, RecordHeader,
    STATUS_IS_DIRECTORY, STATUS_OK, SURFACE_FORMAT_XRGB8888, SURFACE_INFO_BYTES,
    SURFACE_PRESENT_BYTES, SYS_ENDPOINT_CREATE, SYS_EXIT, SYS_HANDLE_CLOSE, SYS_INPUT_POLL,
    SYS_IPC_CALL, SYS_IPC_RECEIVE, SYS_SURFACE_INFO, SYS_SURFACE_PRESENT, SYS_WRITE, SYS_YIELD,
    SurfaceInfo, SurfacePresent, is_error,
};
use nova_terminal::font::{FONT_HEIGHT, FONT_WIDTH, glyph};

const REGISTRY_HANDLE: u64 = 0x0001_0001;
const SERVICE_STORAGE: u32 = 1;
const SERVICE_SETTINGS: u32 = 10;
const SERVICE_ACCOUNTS: u32 = 11;
const SERVICE_LOGGING: u32 = 26;

const RUNTIME_LOG_MAGIC: u32 = 0x4C52_564E;
const RUNTIME_LOG_VERSION: u32 = 1;
const RUNTIME_LOG_OP_LOG: u32 = 1;
const RUNTIME_LOG_LEVEL_ERROR: u8 = 0;
const RUNTIME_LOG_LEVEL_INFO: u8 = 2;
const RUNTIME_LOG_COMPONENT_MAX: usize = 24;
const RUNTIME_LOG_MESSAGE_MAX: usize = 400;

const SERVICE_MAGIC: u32 = 0x4156_4F4E;
const ACCOUNTS_MAGIC: u32 = 0x4143_4354;
const SETTINGS_MAGIC: u32 = 0x5345_5431;
const KEY_D: u16 = key::A + 3;
const KEY_T: u16 = key::A + 19;
const REGISTRY_VERSION: u32 = 1;
const REGISTRY_GET_SERVICE: u32 = 1;
const ACCOUNTS_VERSION: u32 = 1;
const SETTINGS_VERSION: u32 = 1;
const ACCOUNTS_OP_CREATE_OWNER: u32 = 2;
const SETTINGS_OP_SET: u32 = 2;

const STORAGE_OP_OPEN_WRITE: u32 = 10;
const STORAGE_OP_WRITE: u32 = 11;
const STORAGE_OP_MKDIR: u32 = 15;
const STORAGE_OP_FLUSH: u32 = 18;

const MAX_PRESENT_PIXELS: usize = 16_384;
const FINAL_PATH: &[u8] = b"/system/setup-complete";
const FINAL_CONTENT: &[u8] = b"complete\n";

const COLOR_BACKGROUND: u32 = 0x0009_0E1C;
const COLOR_PANEL: u32 = 0x0010_1828;
const COLOR_PANEL_EDGE: u32 = 0x0022_334D;
const COLOR_TEXT: u32 = 0x00F0_F5FF;
const COLOR_DIM: u32 = 0x0091_A5C3;
const COLOR_ACCENT: u32 = 0x0037_A0FF;
const COLOR_ERROR: u32 = 0x00FF_6E6E;
const COLOR_OK: u32 = 0x0045_D483;
const COLOR_FOCUS: u32 = 0x0037_A0FF;

static mut BAND_PIXELS: [u32; MAX_PRESENT_PIXELS] = [0; MAX_PRESENT_PIXELS];
static mut SURFACE: SurfaceInfo = SurfaceInfo {
    width: 0,
    height: 0,
    format: 0,
    bytes_per_pixel: 0,
    max_present_pixels: 0,
    reserved: [0; 3],
};

static mut WRITE_REQUEST: WriteFileRequest = WriteFileRequest {
    header: StorageRequestHeader {
        version: ABI_RECORD_VERSION,
        opcode: STORAGE_OP_WRITE,
        sequence: 0,
        reserved: 0,
    },
    file_handle: 0,
    offset: 0,
    data_len: 0,
    reserved: 0,
    data: [0u8; 4096],
};

#[inline]
unsafe fn syscall3(number: u64, a: u64, b: u64, c: u64) -> u64 {
    let result: u64;
    // Safety: kernel syscall gate preserves callee-saved registers and
    // declares all caller-saved registers clobbered.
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

#[inline]
unsafe fn syscall4(number: u64, a: u64, b: u64, c: u64, d: u64) -> u64 {
    let result: u64;
    // Safety: same contract as syscall3 with the fourth argument in r10.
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

fn zeroed<T>() -> T {
    // Safety: every caller uses plain-data syscall records.
    unsafe { MaybeUninit::<T>::zeroed().assume_init() }
}

fn write_bytes(bytes: &[u8]) {
    let mut offset = 0usize;
    while offset < bytes.len() {
        let length = (bytes.len() - offset).min(256);
        let pointer = unsafe { bytes.as_ptr().add(offset) } as u64;
        let result = unsafe { syscall3(SYS_WRITE, pointer, length as u64, 0) };
        if is_error(result) {
            return;
        }
        offset += length;
    }
}

fn log_text(text: &str) {
    write_bytes(text.as_bytes());
}

fn exit_process(code: u64) -> ! {
    let _ = unsafe { syscall3(SYS_EXIT, code, 0, 0) };
    loop {
        unsafe {
            asm!("pause", options(nomem, nostack));
        }
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    runtime_log_setup(RUNTIME_LOG_LEVEL_ERROR, "Setup service panic");
    log_text("[SETUP] FAILED: panic\n");
    exit_process(1)
}

fn fail(reason: &str, code: u64) -> ! {
    runtime_log_setup(RUNTIME_LOG_LEVEL_ERROR, "Setup failed; see serial output");
    log_text("[SETUP] FAILED: ");
    log_text(reason);
    log_text("\n");
    exit_process(code)
}

// ============================================================
// Service protocol helpers.
// ============================================================

#[repr(C)]
#[derive(Clone, Copy)]
struct RegistryRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    arg: u32,
    flags: u32,
}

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

// Must match `services/accounts/src/main.rs` `AccountRequest` exactly.
#[repr(C)]
#[derive(Clone, Copy)]
struct AccountCreateRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    field_a: [u8; 32],
    field_a_len: u32,
    field_b: [u8; 256],
    field_b_len: u32,
    field_c: [u8; 64],
    field_c_len: u32,
    account_id: u32,
    role: u32,
    flags: u32,
    reserved: u32,
}

// Must match `services/accounts/src/main.rs` `AccountReply` exactly.
#[repr(C)]
#[derive(Clone, Copy)]
struct AccountReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    value: u32,
    role: u32,
    account_id: u32,
    text: [u8; 448],
    text_len: u32,
    reserved: u32,
}

// Must match `services/settings/src/main.rs` `SettingsRequest` exactly.
#[repr(C)]
#[derive(Clone, Copy)]
struct SettingsRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    key: [u8; 64],
    key_len: u32,
    value: [u8; 128],
    value_len: u32,
}

// Must match `services/settings/src/main.rs` `SettingsReply` exactly.
#[repr(C)]
#[derive(Clone, Copy)]
struct SettingsReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    kind: u32,
    value: [u8; 128],
    value_len: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct StoragePathRequest {
    header: StorageRequestHeader,
    volume_index: u32,
    path_len: u32,
    path: [u8; 128],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OpenWriteRequest {
    header: StorageRequestHeader,
    volume_index: u32,
    path_len: u32,
    create: u32,
    truncate: u32,
    reserved: u32,
    path: [u8; 128],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct OpenWriteReply {
    header: StorageReplyHeader,
    file_handle: u64,
    size: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WriteFileRequest {
    header: StorageRequestHeader,
    file_handle: u64,
    offset: u64,
    data_len: u32,
    reserved: u32,
    data: [u8; 4096],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct WriteFileReply {
    header: StorageReplyHeader,
    written: u32,
    reserved: u32,
}

// Wire-size guards shared with the accounts and settings services.
const _: () = assert!(size_of::<RegistryRequest>() == 24);
const _: () = assert!(size_of::<RegistryReply>() == 24);
const _: () = assert!(size_of::<AccountCreateRequest>() == 396);
const _: () = assert!(size_of::<AccountReply>() == 488);
const _: () = assert!(size_of::<SettingsRequest>() == 216);
const _: () = assert!(size_of::<SettingsReply>() == 160);

fn ipc_call(
    endpoint: u64,
    payload: &[u8],
    reply: &mut [u8],
    transfers: [(u64, u32); 1],
) -> Result<usize, i32> {
    let mut transfer_array = [HandleTransfer {
        handle: 0,
        rights: 0,
        reserved: 0,
    }; MAX_TRANSFER_HANDLES];
    let mut handle_count = 0u32;
    if transfers[0].0 != 0 {
        transfer_array[0] = HandleTransfer {
            handle: transfers[0].0,
            rights: transfers[0].1,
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
        timeout_ticks: 0,
        transfers: transfer_array,
        reply_ptr: reply.as_mut_ptr() as u64,
        reply_capacity: reply.len() as u32,
        reserved2: 0,
    };
    let mut response = zeroed::<IpcCallResponse>();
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
        return Err(nova_syscall::STATUS_FAULT);
    }
    if response.header.version != ABI_RECORD_VERSION {
        return Err(nova_syscall::STATUS_STATE);
    }
    if response.header.status != STATUS_OK {
        return Err(response.header.status);
    }
    Ok(response.reply_len as usize)
}

fn create_endpoint() -> Result<u64, i32> {
    let request = EndpointCreateRequest {
        header: RecordHeader::new(size_of::<EndpointCreateRequest>() as u32),
        flags: 0,
        reserved: 0,
    };
    let mut response = zeroed::<EndpointCreateResponse>();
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
        return Err(nova_syscall::STATUS_BUSY);
    }
    Ok(response.endpoint_handle)
}

fn close_handle(handle: u64) {
    let request = HandleCloseRequest {
        header: RecordHeader::new(size_of::<HandleCloseRequest>() as u32),
        handle,
        reserved: 0,
    };
    let mut response = zeroed::<HandleCloseResponse>();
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

/// Requests one service endpoint from the service-manager registry.
///
/// Uses the approved temporary-endpoint flow: the client creates its own
/// endpoint, transfers it with the call, and the registry sends back the
/// service endpoint handle with `SYS_IPC_SEND`.
fn registry_get_service(service_id: u32) -> Result<u64, &'static str> {
    let temp = create_endpoint().map_err(|_| "loopback endpoint unavailable")?;
    let request = RegistryRequest {
        magic: SERVICE_MAGIC,
        version: REGISTRY_VERSION,
        opcode: REGISTRY_GET_SERVICE,
        sequence: 1,
        arg: service_id,
        flags: 0,
    };
    let mut reply = [0u8; 64];
    // The registry endpoint accepts one pending sender. A concurrent call
    // returns STATUS_BUSY without transferring the temporary endpoint, so
    // yield and retry the same call before giving up.
    let result = nova_syscall::ipc_call_retry_busy(
        || {
            ipc_call(
                REGISTRY_HANDLE,
                unsafe {
                    core::slice::from_raw_parts(
                        (&raw const request) as *const u8,
                        size_of::<RegistryRequest>(),
                    )
                },
                &mut reply,
                [(temp, RIGHT_SEND | RIGHT_TRANSFER)],
            )
        },
        || {
            let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
        },
    );
    let status = match result {
        Ok(length) if length >= size_of::<RegistryReply>() => {
            let reply =
                unsafe { core::ptr::read_unaligned(reply.as_ptr().cast::<RegistryReply>()) };
            if reply.magic == SERVICE_MAGIC
                && reply.version == REGISTRY_VERSION
                && reply.opcode == REGISTRY_GET_SERVICE
                && reply.status == STATUS_OK
            {
                Some(reply)
            } else {
                None
            }
        }
        _ => None,
    };
    if status.is_none() {
        close_handle(temp);
        return Err("service unavailable");
    }
    let mut handle_payload = [0u8; 32];
    let receive_request = IpcReceiveRequest {
        header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
        flags: 0,
        reserved: 0,
        endpoint_handle: temp,
        payload_ptr: handle_payload.as_mut_ptr() as u64,
        payload_len: handle_payload.len() as u32,
        reserved2: 0,
        timeout_ticks: 500,
    };
    let mut receive = zeroed::<IpcReceiveResponse>();
    let receive_result = unsafe {
        syscall4(
            SYS_IPC_RECEIVE,
            (&raw const receive_request) as u64,
            size_of::<IpcReceiveRequest>() as u64,
            (&raw mut receive) as u64,
            size_of::<IpcReceiveResponse>() as u64,
        )
    };
    close_handle(temp);
    if is_error(receive_result)
        || receive.header.version != ABI_RECORD_VERSION
        || receive.header.status != STATUS_OK
        || receive.handle_count == 0
        || receive.installed_handles[0] == 0
    {
        return Err("service handle transfer failed");
    }
    Ok(receive.installed_handles[0])
}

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

static mut SETUP_LOG_ENDPOINT: u64 = 0;
static mut SETUP_LOG_SEQUENCE: u32 = 1;

/// Sends one structured setup record to the trusted logging service. Failure is
/// ignored so logging never interrupts first-run setup.
fn runtime_log_setup(level: u8, message: &str) {
    let endpoint = unsafe {
        let cached = *(&raw const SETUP_LOG_ENDPOINT);
        if cached != 0 {
            cached
        } else {
            // The logging service may still be registering during early
            // boot. Retry resolution with a bounded yield loop before
            // dropping this record.
            let mut attempts = 0u8;
            let mut resolved = 0u64;
            while attempts < 64 {
                if let Ok(handle) = registry_get_service(SERVICE_LOGGING) {
                    resolved = handle;
                    break;
                }
                let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
                attempts += 1;
            }
            if resolved == 0 {
                return;
            }
            *(&raw mut SETUP_LOG_ENDPOINT) = resolved;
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
        let value = *(&raw const SETUP_LOG_SEQUENCE);
        let next = value.wrapping_add(1).max(1);
        *(&raw mut SETUP_LOG_SEQUENCE) = next;
        value
    };
    let mut request = zeroed::<RuntimeLogRequest>();
    request.magic = RUNTIME_LOG_MAGIC;
    request.version = RUNTIME_LOG_VERSION;
    request.opcode = RUNTIME_LOG_OP_LOG;
    request.sequence = sequence;
    request.level = u32::from(level);
    request.component_len = 5;
    request.message_len = message_len as u32;
    request.component[..5].copy_from_slice(b"setup");
    request.message[..message_len].copy_from_slice(&message.as_bytes()[..message_len]);
    let mut reply_storage = [0u8; 64];
    // The logging endpoint accepts one pending sender. A concurrent log call
    // returns STATUS_BUSY without delivering this record, so yield and retry.
    let result = nova_syscall::ipc_call_retry_busy(
        || {
            ipc_call(
                endpoint,
                unsafe {
                    core::slice::from_raw_parts(
                        (&raw const request) as *const u8,
                        size_of::<RuntimeLogRequest>(),
                    )
                },
                &mut reply_storage,
                [(0, 0)],
            )
        },
        || {
            let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
        },
    );
    if result.is_err() {
        unsafe {
            *(&raw mut SETUP_LOG_ENDPOINT) = 0;
        }
    }
}

fn accounts_create_owner(
    accounts_endpoint: u64,
    username: &[u8],
    display: &[u8],
    password: &[u8],
) -> Result<(), &'static str> {
    // The accounts service accepts up to 32 username bytes, a 256-byte
    // password and a 64-byte display field. Setup validates tighter limits
    // before reaching this function.
    if username.is_empty()
        || username.len() > 32
        || display.len() > 64
        || password.is_empty()
        || password.len() > 256
    {
        return Err("account fields invalid");
    }
    let request = AccountCreateRequest {
        magic: ACCOUNTS_MAGIC,
        version: ACCOUNTS_VERSION,
        opcode: ACCOUNTS_OP_CREATE_OWNER,
        sequence: 11,
        field_a: {
            let mut out = [0u8; 32];
            out[..username.len()].copy_from_slice(username);
            out
        },
        field_a_len: username.len() as u32,
        field_b: {
            let mut out = [0u8; 256];
            out[..password.len()].copy_from_slice(password);
            out
        },
        field_b_len: password.len() as u32,
        field_c: {
            let mut out = [0u8; 64];
            out[..display.len()].copy_from_slice(display);
            out
        },
        field_c_len: display.len() as u32,
        account_id: 0,
        role: 0,
        flags: 0,
        reserved: 0,
    };
    let mut reply_storage = [0u8; 512];
    let length = ipc_call(
        accounts_endpoint,
        unsafe {
            core::slice::from_raw_parts(
                (&raw const request) as *const u8,
                size_of::<AccountCreateRequest>(),
            )
        },
        &mut reply_storage,
        [(0, 0)],
    )
    .map_err(|status| match status {
        nova_syscall::STATUS_PERMISSION => "accounts service denied access",
        nova_syscall::STATUS_TIMEOUT => "accounts service timed out",
        _ => "accounts service call failed",
    })?;
    if length < size_of::<AccountReply>() {
        return Err("accounts service reply truncated");
    }
    let reply = unsafe { core::ptr::read_unaligned(reply_storage.as_ptr().cast::<AccountReply>()) };
    if reply.magic != ACCOUNTS_MAGIC
        || reply.version != ACCOUNTS_VERSION
        || reply.opcode != ACCOUNTS_OP_CREATE_OWNER
        || reply.sequence != 11
    {
        return Err("accounts service reply malformed");
    }
    if reply.status == STATUS_OK {
        return Ok(());
    }
    // An existing owner makes setup re-entry idempotent. The accounts service
    // returns STATUS_PERMISSION with the exact text "permission denied" when
    // bootstrap is attempted on a non-empty store; password-policy failures
    // also use STATUS_PERMISSION but carry a different diagnostic text.
    let text_len = (reply.text_len as usize).min(reply.text.len());
    let existing_owner_reply = reply.status == nova_syscall::STATUS_PERMISSION
        && core::str::from_utf8(&reply.text[..text_len]) == Ok("permission denied");
    if existing_owner_reply {
        log_text("[SETUP] owner account already exists; continuing idempotently\n");
        return Ok(());
    }
    let text = core::str::from_utf8(&reply.text[..text_len]).unwrap_or("rejected");
    log_text("[SETUP] accounts rejected owner creation: ");
    log_text(text);
    log_text("\n");
    Err("accounts service rejected owner creation")
}

fn settings_set(settings_endpoint: u64, key: &str, value: &str) -> Result<(), &'static str> {
    let key_bytes = key.as_bytes();
    let value_bytes = value.as_bytes();
    if key_bytes.is_empty() || key_bytes.len() > 64 || value_bytes.len() > 128 {
        return Err("settings field too long");
    }
    let request = SettingsRequest {
        magic: SETTINGS_MAGIC,
        version: SETTINGS_VERSION,
        opcode: SETTINGS_OP_SET,
        sequence: 21,
        key: {
            let mut out = [0u8; 64];
            out[..key_bytes.len()].copy_from_slice(key_bytes);
            out
        },
        key_len: key_bytes.len() as u32,
        value: {
            let mut out = [0u8; 128];
            out[..value_bytes.len()].copy_from_slice(value_bytes);
            out
        },
        value_len: value_bytes.len() as u32,
    };
    let mut reply_storage = [0u8; 192];
    let length = ipc_call(
        settings_endpoint,
        unsafe {
            core::slice::from_raw_parts(
                (&raw const request) as *const u8,
                size_of::<SettingsRequest>(),
            )
        },
        &mut reply_storage,
        [(0, 0)],
    )
    .map_err(|_| "settings service call failed")?;
    if length < size_of::<SettingsReply>() {
        return Err("settings service reply truncated");
    }
    let reply =
        unsafe { core::ptr::read_unaligned(reply_storage.as_ptr().cast::<SettingsReply>()) };
    if reply.magic != SETTINGS_MAGIC
        || reply.version != SETTINGS_VERSION
        || reply.opcode != SETTINGS_OP_SET
        || reply.sequence != 21
    {
        return Err("settings service reply malformed");
    }
    if reply.status == STATUS_OK {
        Ok(())
    } else {
        log_text("[SETUP] settings rejected value for ");
        log_text(key);
        log_text("\n");
        Err("settings service rejected value")
    }
}

fn storage_call(
    storage_endpoint: u64,
    request_ptr: *const u8,
    request_len: usize,
    reply: &mut [u8],
) -> Result<usize, &'static str> {
    // Safety: the request pointer and length describe one initialized record
    // owned by the caller for the duration of the synchronous call.
    let payload = unsafe { core::slice::from_raw_parts(request_ptr, request_len) };
    ipc_call(storage_endpoint, payload, reply, [(0, 0)]).map_err(|_| "storage service call failed")
}

fn storage_reply_status(reply: &[u8]) -> Option<i32> {
    if reply.len() < size_of::<StorageReplyHeader>() {
        return None;
    }
    let header = unsafe { core::ptr::read_unaligned(reply.as_ptr().cast::<StorageReplyHeader>()) };
    if header.version != ABI_RECORD_VERSION {
        return None;
    }
    Some(header.status)
}

/// Selects the first writable volume that accepts `/system` and writes the
/// setup-complete marker. Returns the selected volume index.
fn write_completion_marker(storage_endpoint: u64) -> Result<u32, &'static str> {
    let volumes_request = VolumesRequest {
        header: StorageRequestHeader::new(STORAGE_OP_VOLUMES, 1),
    };
    let mut volumes_reply = [0u8; size_of::<VolumesReply>()];
    let length = storage_call(
        storage_endpoint,
        (&raw const volumes_request) as *const u8,
        size_of::<VolumesRequest>(),
        &mut volumes_reply,
    )?;
    if length < size_of::<VolumesReply>() {
        return Err("storage volumes reply truncated");
    }
    let volumes =
        unsafe { core::ptr::read_unaligned(volumes_reply.as_ptr().cast::<VolumesReply>()) };
    if volumes.header.version != ABI_RECORD_VERSION || volumes.header.status != STATUS_OK {
        return Err("storage service unavailable");
    }
    let mut chosen: Option<u32> = None;
    let mut reply = [0u8; 128];
    for index in 0..volumes.count.min(volumes.volumes.len() as u32) {
        let mut request = StoragePathRequest {
            header: StorageRequestHeader::new(STORAGE_OP_MKDIR, 2 + index),
            volume_index: index,
            path_len: 7,
            path: [0u8; 128],
        };
        request.path[..7].copy_from_slice(b"/system");
        let _ = storage_call(
            storage_endpoint,
            (&raw const request) as *const u8,
            size_of::<StoragePathRequest>(),
            &mut reply,
        );
        if let Some(status) = storage_reply_status(&reply)
            && (status == STATUS_OK
                || status == STATUS_IS_DIRECTORY
                || status == nova_syscall::STATUS_STATE)
        {
            chosen = Some(index);
            break;
        }
    }
    let volume_index = chosen.ok_or("no writable storage volume")?;

    let mut open_request = OpenWriteRequest {
        header: StorageRequestHeader::new(STORAGE_OP_OPEN_WRITE, 10),
        volume_index,
        path_len: FINAL_PATH.len() as u32,
        create: 1,
        truncate: 1,
        reserved: 0,
        path: [0u8; 128],
    };
    open_request.path[..FINAL_PATH.len()].copy_from_slice(FINAL_PATH);
    let mut open_reply = [0u8; 64];
    let length = storage_call(
        storage_endpoint,
        (&raw const open_request) as *const u8,
        size_of::<OpenWriteRequest>(),
        &mut open_reply,
    )?;
    if length < size_of::<OpenWriteReply>() || storage_reply_status(&open_reply) != Some(STATUS_OK)
    {
        return Err("cannot create setup-complete marker");
    }
    let open = unsafe { core::ptr::read_unaligned(open_reply.as_ptr().cast::<OpenWriteReply>()) };
    if open.file_handle == 0 {
        return Err("storage returned invalid marker handle");
    }

    // Safety: static request buffer owned by this single task.
    let write = unsafe { &mut *core::ptr::addr_of_mut!(WRITE_REQUEST) };
    write.header = StorageRequestHeader::new(STORAGE_OP_WRITE, 11);
    write.file_handle = open.file_handle;
    write.offset = 0;
    write.data_len = FINAL_CONTENT.len() as u32;
    write.reserved = 0;
    write.data[..FINAL_CONTENT.len()].copy_from_slice(FINAL_CONTENT);
    let mut write_reply = [0u8; 64];
    let length = storage_call(
        storage_endpoint,
        (write as *const WriteFileRequest) as *const u8,
        size_of::<WriteFileRequest>(),
        &mut write_reply,
    )?;
    if length < size_of::<WriteFileReply>() || storage_reply_status(&write_reply) != Some(STATUS_OK)
    {
        return Err("marker write failed");
    }
    let write_reply =
        unsafe { core::ptr::read_unaligned(write_reply.as_ptr().cast::<WriteFileReply>()) };
    if write_reply.written != FINAL_CONTENT.len() as u32 {
        return Err("short marker write");
    }

    let close_request = CloseFileRequest {
        header: StorageRequestHeader::new(STORAGE_OP_CLOSE, 12),
        file_handle: open.file_handle,
    };
    let mut close_reply = [0u8; 64];
    let _ = storage_call(
        storage_endpoint,
        (&raw const close_request) as *const u8,
        size_of::<CloseFileRequest>(),
        &mut close_reply,
    );
    let flush_request = StorageRequestHeader::new(STORAGE_OP_FLUSH, 13);
    let mut flush_reply = [0u8; 64];
    let _ = storage_call(
        storage_endpoint,
        (&raw const flush_request) as *const u8,
        size_of::<StorageRequestHeader>(),
        &mut flush_reply,
    );
    Ok(volume_index)
}

// ============================================================
// Full-screen rendering.
// ============================================================

fn fill_rect(
    band: &mut [u32],
    width: u32,
    band_y: u32,
    band_h: u32,
    x: i32,
    y: i32,
    rect_w: i32,
    rect_h: i32,
    color: u32,
) {
    if rect_w <= 0 || rect_h <= 0 {
        return;
    }
    let band_top = band_y as i64;
    let band_bottom = (band_y + band_h) as i64;
    let top = (y as i64).max(band_top).max(0);
    let bottom = (y as i64 + rect_h as i64).min(band_bottom);
    let left = (x as i64).max(0);
    let right = (x as i64 + rect_w as i64).min(width as i64);
    if top >= bottom || left >= right {
        return;
    }
    let stride = width as usize;
    let value = color & 0x00FF_FFFF;
    for row in top..bottom {
        let start = (row - band_top) as usize * stride + left as usize;
        let end = (row - band_top) as usize * stride + right as usize;
        if let Some(slice) = band.get_mut(start..end) {
            slice.fill(value);
        }
    }
}

fn draw_text(
    band: &mut [u32],
    width: u32,
    band_y: u32,
    band_h: u32,
    x: i32,
    y: i32,
    scale: u32,
    color: u32,
    text: &[u8],
    max_chars: usize,
) {
    if scale == 0 {
        return;
    }
    let glyph_height = (FONT_HEIGHT as i32) * (scale as i32);
    let band_top = band_y as i64;
    let band_bottom = (band_y + band_h) as i64;
    if (y as i64 + glyph_height as i64) <= band_top || (y as i64) >= band_bottom {
        return;
    }
    let scale_i = scale as i32;
    let advance = (FONT_WIDTH as i32) * scale_i;
    let mut draw_x = x;
    let mut drawn = 0usize;
    for &byte in text {
        if drawn >= max_chars || draw_x >= width as i32 {
            break;
        }
        let bits = glyph(if (0x20..=0x7e).contains(&byte) {
            byte
        } else {
            b'?'
        });
        for (row, row_bits) in bits.iter().enumerate() {
            if *row_bits == 0 {
                continue;
            }
            for column in 0..FONT_WIDTH {
                if (row_bits >> (7 - column)) & 1 != 0 {
                    fill_rect(
                        band,
                        width,
                        band_y,
                        band_h,
                        draw_x + (column as i32) * scale_i,
                        y + (row as i32) * scale_i,
                        scale_i,
                        scale_i,
                        color,
                    );
                }
            }
        }
        draw_x += advance;
        drawn += 1;
    }
}

struct Screen<'a> {
    title: &'a str,
    lines: [&'a str; 10],
    line_count: usize,
    footer: &'a str,
    notice: Option<(&'a str, u32)>,
    focused_line: Option<usize>,
}

impl<'a> Screen<'a> {
    const fn new(title: &'a str, footer: &'a str) -> Self {
        Self {
            title,
            lines: [""; 10],
            line_count: 0,
            footer,
            notice: None,
            focused_line: None,
        }
    }
}

fn draw_band(screen: &Screen<'_>, band_y: u32, band_h: u32, band: &mut [u32]) {
    let width = unsafe { SURFACE.width };
    let height = unsafe { SURFACE.height };
    band.fill(COLOR_BACKGROUND);
    let panel_x = 56i32;
    let panel_y = 48i32;
    let panel_w = width as i32 - 112;
    let panel_h = height as i32 - 96;
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        panel_x,
        panel_y,
        panel_w,
        panel_h,
        COLOR_PANEL,
    );
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        panel_x,
        panel_y,
        panel_w,
        2,
        COLOR_PANEL_EDGE,
    );
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        panel_x,
        panel_y + panel_h - 2,
        panel_w,
        2,
        COLOR_PANEL_EDGE,
    );
    let text_x = panel_x + 28;
    draw_text(
        band,
        width,
        band_y,
        band_h,
        text_x,
        panel_y + 22,
        2,
        COLOR_ACCENT,
        screen.title.as_bytes(),
        52,
    );
    fill_rect(
        band,
        width,
        band_y,
        band_h,
        text_x,
        panel_y + 22 + (FONT_HEIGHT as i32) * 2 + 8,
        panel_w - 56,
        1,
        COLOR_PANEL_EDGE,
    );
    let mut y = panel_y + 22 + (FONT_HEIGHT as i32) * 2 + 24;
    for (index, line) in screen.lines.iter().take(screen.line_count).enumerate() {
        let focused = screen.focused_line == Some(index);
        if focused {
            fill_rect(
                band,
                width,
                band_y,
                band_h,
                text_x - 8,
                y - 4,
                18,
                FONT_HEIGHT as i32 + 8,
                COLOR_FOCUS,
            );
        }
        draw_text(
            band,
            width,
            band_y,
            band_h,
            text_x,
            y,
            1,
            if focused { COLOR_TEXT } else { COLOR_DIM },
            line.as_bytes(),
            96,
        );
        y += FONT_HEIGHT as i32 + 8;
    }
    if let Some((message, color)) = screen.notice {
        draw_text(
            band,
            width,
            band_y,
            band_h,
            text_x,
            panel_y + panel_h - 70,
            1,
            color,
            message.as_bytes(),
            96,
        );
    }
    draw_text(
        band,
        width,
        band_y,
        band_h,
        text_x,
        panel_y + panel_h - 34,
        1,
        COLOR_DIM,
        screen.footer.as_bytes(),
        96,
    );
}

fn present_screen(screen: &Screen<'_>) -> bool {
    let (width, height) = unsafe { (SURFACE.width, SURFACE.height) };
    if width == 0 || height == 0 {
        return false;
    }
    let band_max = (MAX_PRESENT_PIXELS / width as usize).max(1) as u32;
    let mut y = 0u32;
    while y < height {
        let band_h = band_max.min(height - y);
        let count = width as usize * band_h as usize;
        if count > MAX_PRESENT_PIXELS {
            return false;
        }
        // Safety: static buffer owned by this single task; slice bounded.
        let band =
            unsafe { core::slice::from_raw_parts_mut(addr_of_mut!(BAND_PIXELS).cast(), count) };
        draw_band(screen, y, band_h, band);
        let descriptor = SurfacePresent {
            x: 0,
            y,
            width,
            height: band_h,
            pixels: addr_of_mut!(BAND_PIXELS) as u64,
            flags: 0,
            reserved: 0,
        };
        let result = unsafe {
            syscall3(
                SYS_SURFACE_PRESENT,
                (&raw const descriptor) as u64,
                SURFACE_PRESENT_BYTES,
                0,
            )
        };
        if is_error(result) {
            return false;
        }
        y += band_h;
    }
    true
}

fn init_surface() -> Result<(), &'static str> {
    let mut info = zeroed::<SurfaceInfo>();
    let result = unsafe {
        syscall3(
            SYS_SURFACE_INFO,
            (&raw mut info) as u64,
            SURFACE_INFO_BYTES,
            0,
        )
    };
    if is_error(result)
        || info.format != SURFACE_FORMAT_XRGB8888
        || info.bytes_per_pixel != 4
        || info.width == 0
        || info.height == 0
        || info.max_present_pixels == 0
    {
        return Err("framebuffer surface unavailable");
    }
    unsafe {
        *addr_of_mut!(SURFACE) = info;
    }
    Ok(())
}

fn poll_keyboard() -> Option<nova_syscall::KeyEventRecord> {
    let request = InputPollRequest {
        header: RecordHeader::new(INPUT_POLL_REQUEST_BYTES as u32),
        flags: 0,
        reserved: 0,
    };
    let mut response = zeroed::<InputPollResponse>();
    let result = unsafe {
        syscall4(
            SYS_INPUT_POLL,
            (&raw const request) as u64,
            INPUT_POLL_REQUEST_BYTES,
            (&raw mut response) as u64,
            INPUT_POLL_RESPONSE_BYTES,
        )
    };
    if is_error(result)
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
    {
        return None;
    }
    if response.flags & INPUT_POLL_KEYBOARD != 0 {
        Some(response.keyboard)
    } else {
        None
    }
}

fn key_char(event: &nova_syscall::KeyEventRecord) -> Option<u8> {
    let shift = event.modifiers & MODIFIER_SHIFT != 0;
    let caps = event.modifiers & MODIFIER_CAPS_LOCK != 0;
    let upper = shift ^ caps;
    if (key::A..=key::Z).contains(&event.code) {
        let base = b'a' + (event.code - key::A) as u8;
        return Some(if upper {
            base.to_ascii_uppercase()
        } else {
            base
        });
    }
    if (key::DIGIT0..=key::DIGIT9).contains(&event.code) {
        return Some(b'0' + (event.code - key::DIGIT0) as u8);
    }
    match event.code {
        key::SPACE => Some(b' '),
        key::MINUS => Some(if shift { b'_' } else { b'-' }),
        key::EQUAL => Some(if shift { b'+' } else { b'=' }),
        key::PERIOD => Some(b'.'),
        key::COMMA => Some(b','),
        key::SLASH => Some(b'/'),
        key::SEMICOLON => Some(b';'),
        key::APOSTROPHE => Some(b'\''),
        _ => None,
    }
}

// ============================================================
// Setup state machine.
// ============================================================

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Welcome,
    Account,
    Locale,
    Display,
    Privacy,
    Audio,
    Summary,
    Complete,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Username,
    DisplayName,
    Password,
}

struct Setup {
    step: Step,
    field: u8,
    username: [u8; 64],
    username_len: usize,
    display_name: [u8; 64],
    display_len: usize,
    password: [u8; 128],
    password_len: usize,
    theme: u8,
    diagnostics: bool,
    telemetry: bool,
    startup_sound: bool,
    notice: [u8; 96],
    notice_len: usize,
    notice_error: bool,
    services_ready: bool,
    storage: u64,
    settings: u64,
    accounts: u64,
}

impl Setup {
    const fn new() -> Self {
        Self {
            step: Step::Welcome,
            field: 0,
            username: [0u8; 64],
            username_len: 0,
            display_name: [0u8; 64],
            display_len: 0,
            password: [0u8; 128],
            password_len: 0,
            theme: 0,
            diagnostics: false,
            telemetry: false,
            startup_sound: false,
            notice: [0u8; 96],
            notice_len: 0,
            notice_error: false,
            services_ready: false,
            storage: 0,
            settings: 0,
            accounts: 0,
        }
    }

    fn clear_notice(&mut self) {
        self.notice_len = 0;
        self.notice_error = false;
    }

    fn set_notice(&mut self, text: &[u8], error: bool) {
        let length = text.len().min(self.notice.len());
        self.notice[..length].copy_from_slice(&text[..length]);
        self.notice_len = length;
        self.notice_error = error;
    }

    fn active_field(&self) -> Field {
        match self.field {
            0 => Field::Username,
            1 => Field::DisplayName,
            _ => Field::Password,
        }
    }

    fn account_valid(&self) -> bool {
        let username = &self.username[..self.username_len];
        let display = &self.display_name[..self.display_len];
        username.len() >= 3
            && username.len() <= 32
            && username[0].is_ascii_lowercase()
            && username
                .iter()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
            && !display.is_empty()
            && display.len() <= 32
            && self.password_len >= 8
            && self.password_len <= 64
    }

    fn insert_char(&mut self, byte: u8) {
        match self.active_field() {
            Field::Username => {
                let lower = byte.to_ascii_lowercase();
                if (lower.is_ascii_lowercase()
                    || lower.is_ascii_digit()
                    || lower == b'_'
                    || lower == b'-')
                    && self.username_len < self.username.len()
                {
                    self.username[self.username_len] = lower;
                    self.username_len += 1;
                }
            }
            Field::DisplayName => {
                if (0x20..=0x7e).contains(&byte) && self.display_len < self.display_name.len() {
                    self.display_name[self.display_len] = byte;
                    self.display_len += 1;
                }
            }
            Field::Password => {
                if (0x20..=0x7e).contains(&byte) && self.password_len < self.password.len() {
                    self.password[self.password_len] = byte;
                    self.password_len += 1;
                }
            }
        }
    }

    fn backspace(&mut self) {
        match self.active_field() {
            Field::Username => self.username_len = self.username_len.saturating_sub(1),
            Field::DisplayName => self.display_len = self.display_len.saturating_sub(1),
            Field::Password => self.password_len = self.password_len.saturating_sub(1),
        }
    }

    fn text_lines(&self) -> ([u8; 320], usize) {
        let mut buffer = [0u8; 320];
        let mut length = 0usize;
        let mut append = |bytes: &[u8]| {
            if bytes.is_empty() {
                if length < buffer.len() {
                    buffer[length] = 0;
                    length += 1;
                }
                return;
            }
            for &b in bytes {
                if length < buffer.len() {
                    buffer[length] = b;
                    length += 1;
                }
            }
        };
        match self.step {
            Step::Welcome => {
                append(b"Welcome to NOVA OS");
                append(b"");
                append(b"First-run setup will create the owner account and save");
                append(b"regional, display, privacy and audio preferences.");
            }
            Step::Account => {
                append(b"Owner account");
                append(b"");
                append(b"Username: ");
                append(&self.username[..self.username_len]);
                append(b"");
                append(b"Display name: ");
                append(&self.display_name[..self.display_len]);
                append(b"");
                append(b"Password: ");
                for _ in 0..self.password_len.min(32) {
                    append(b"*");
                }
                append(b"");
                append(b"Rules: 3-32 lowercase letters/digits/_/-; password >= 8.");
            }
            Step::Locale => {
                append(b"Language and region");
                append(b"");
                append(b"Language: English (US English baseline)");
                append(b"Keyboard: US English");
                append(b"Regional formats: US English");
                append(b"");
                append(b"Additional reviewed translations/layouts are not installed.");
            }
            Step::Display => {
                append(b"Display preferences");
                append(b"");
                let theme = match self.theme {
                    0 => b"Dark".as_slice(),
                    1 => b"Light".as_slice(),
                    _ => b"High contrast".as_slice(),
                };
                append(b"Theme: ");
                append(theme);
                append(b"");
                append(b"Text and interface scale: 100% default");
                append(b"Left/Right changes theme. Enter continues.");
            }
            Step::Privacy => {
                append(b"Privacy");
                append(b"");
                append(b"Local diagnostics (off by default): ");
                append(if self.diagnostics { b"On" } else { b"Off" });
                append(b"");
                append(b"Optional telemetry (off by default): ");
                append(if self.telemetry { b"On" } else { b"Off" });
                append(b"");
                append(b"Press D to toggle diagnostics, T to toggle telemetry.");
                append(b"No automatic upload is enabled.");
            }
            Step::Audio => {
                append(b"Audio preference");
                append(b"");
                append(b"Startup sound (off by default): ");
                append(if self.startup_sound { b"On" } else { b"Off" });
                append(b"");
                append(b"Press A or Space to toggle. Sound plays only when an HDA");
                append(b"device is initialized and ready; unavailable audio never blocks boot.");
            }
            Step::Summary => {
                append(b"Review");
                append(b"");
                append(b"Owner: ");
                append(&self.username[..self.username_len]);
                append(b" (");
                append(&self.display_name[..self.display_len]);
                append(b")");
                append(b"Locale: English (US)   Theme: ");
                let theme = match self.theme {
                    0 => b"Dark".as_slice(),
                    1 => b"Light".as_slice(),
                    _ => b"High contrast".as_slice(),
                };
                append(theme);
                append(b"");
                append(b"Diagnostics: ");
                append(if self.diagnostics { b"On" } else { b"Off" });
                append(b"   Telemetry: ");
                append(if self.telemetry { b"On" } else { b"Off" });
                append(b"");
                append(b"Startup sound: ");
                append(if self.startup_sound { b"On" } else { b"Off" });
            }
            Step::Complete => {
                append(b"Setup complete");
                append(b"The owner account and preferences are saved.");
                append(b"Your neutral NOVA session will start next.");
            }
        }
        (buffer, length)
    }

    fn render(&self) {
        let (buffer, length) = self.text_lines();
        let mut lines = [""; 10];
        let mut count = 0usize;
        let mut start = 0usize;
        for index in 0..=length {
            if index == length || buffer[index] == 0 {
                if count < lines.len()
                    && let Ok(text) = core::str::from_utf8(&buffer[start..index])
                {
                    lines[count] = text;
                    count += 1;
                }
                start = index + 1;
            }
        }
        let title = match self.step {
            Step::Welcome => "NOVA OS Setup - Welcome",
            Step::Account => "NOVA OS Setup - Owner account",
            Step::Locale => "NOVA OS Setup - Region",
            Step::Display => "NOVA OS Setup - Display",
            Step::Privacy => "NOVA OS Setup - Privacy",
            Step::Audio => "NOVA OS Setup - Audio",
            Step::Summary => "NOVA OS Setup - Review",
            Step::Complete => "NOVA OS Setup - Complete",
        };
        let footer = match self.step {
            Step::Account => "Tab = next field   Backspace = delete   Enter = continue",
            Step::Display => "Left/Right = change   Esc = back   Enter = continue",
            Step::Privacy => "D/T = toggle   Esc = back   Enter = continue",
            Step::Audio => "A/Space = toggle   Esc = back   Enter = continue",
            Step::Summary => "Enter = apply and finish   Esc = back",
            Step::Complete => "Setup complete",
            _ => "Enter = continue   Esc = back",
        };
        let notice_text = if self.notice_len > 0 {
            core::str::from_utf8(&self.notice[..self.notice_len]).ok()
        } else {
            None
        };
        let mut screen = Screen::new(title, footer);
        screen.line_count = count;
        for (index, line) in lines.iter().take(count).enumerate() {
            screen.lines[index] = *line;
        }
        if self.step == Step::Account {
            let focus_index = match self.field {
                0 => 2,
                1 => 4,
                _ => 6,
            };
            if focus_index < count {
                screen.focused_line = Some(focus_index);
            }
        }
        if let Some(text) = notice_text {
            screen.notice = Some((
                text,
                if self.notice_error {
                    COLOR_ERROR
                } else {
                    COLOR_OK
                },
            ));
        }
        let _ = present_screen(&screen);
    }

    fn acquire_services(&mut self) -> Result<(), &'static str> {
        log_text("[SETUP] acquiring storage/settings/accounts services\n");
        if self.storage == 0 {
            self.storage = registry_get_service(SERVICE_STORAGE)?;
        }
        if self.settings == 0 {
            self.settings = registry_get_service(SERVICE_SETTINGS)?;
        }
        if self.accounts == 0 {
            self.accounts = registry_get_service(SERVICE_ACCOUNTS)?;
        }
        self.services_ready = true;
        Ok(())
    }

    fn apply(&mut self) -> Result<(), &'static str> {
        runtime_log_setup(RUNTIME_LOG_LEVEL_INFO, "Applying first-run setup configuration");
        log_text("[SETUP] applying configuration\n");
        self.acquire_services()?;
        log_text("[SETUP] creating owner account\n");
        accounts_create_owner(
            self.accounts,
            &self.username[..self.username_len],
            &self.display_name[..self.display_len],
            &self.password[..self.password_len],
        )?;
        // Clear plaintext credentials promptly after handing them to the
        // trusted accounts service.
        self.password.fill(0);
        self.password_len = 0;

        log_text("[SETUP] persisting settings\n");
        settings_set(
            self.settings,
            "startup.sound",
            if self.startup_sound { "on" } else { "off" },
        )?;
        // English/US is the reviewed baseline. The settings schema accepts
        // `en` for `locale.language`.
        settings_set(self.settings, "locale", "en")?;
        settings_set(self.settings, "locale.region", "US")?;
        settings_set(
            self.settings,
            "display.theme",
            match self.theme {
                0 => "dark",
                1 => "light",
                _ => "high-contrast",
            },
        )?;
        settings_set(
            self.settings,
            "privacy.diagnostics_enabled",
            if self.diagnostics { "on" } else { "off" },
        )?;
        // The single optional-telemetry toggle applies to every independent
        // telemetry category; all remain off unless the user chose On.
        for key in [
            "privacy.telemetry_crash",
            "privacy.telemetry_hardware",
            "privacy.telemetry_usage",
            "privacy.telemetry_update",
        ] {
            settings_set(
                self.settings,
                key,
                if self.telemetry { "on" } else { "off" },
            )?;
        }

        log_text("[SETUP] writing completion marker\n");
        write_completion_marker(self.storage)?;
        runtime_log_setup(RUNTIME_LOG_LEVEL_INFO, "First-run setup complete; completion marker written");
        Ok(())
    }

    fn handle_key(&mut self, event: &nova_syscall::KeyEventRecord) {
        let pressed = event.pressed != 0;
        if !pressed {
            return;
        }
        match self.step {
            Step::Welcome => {
                if event.code == key::ENTER {
                    log_text("[SETUP] step account\n");
                    self.step = Step::Account;
                    self.clear_notice();
                }
            }
            Step::Account => match event.code {
                key::TAB => {
                    self.field = (self.field + 1) % 3;
                    self.clear_notice();
                }
                key::BACKSPACE => {
                    self.backspace();
                    self.clear_notice();
                }
                key::ENTER => {
                    if self.account_valid() {
                        log_text("[SETUP] step region\n");
                        self.step = Step::Locale;
                        self.clear_notice();
                    } else {
                        self.set_notice(
                            b"Enter a valid username, display name and 8+ char password.",
                            true,
                        );
                    }
                }
                _ => {
                    if let Some(byte) = key_char(event) {
                        self.insert_char(byte);
                        self.clear_notice();
                    }
                }
            },
            Step::Locale => match event.code {
                key::ENTER => {
                    log_text("[SETUP] step display\n");
                    self.step = Step::Display;
                    self.clear_notice();
                }
                key::ESCAPE => {
                    self.step = Step::Account;
                    self.clear_notice();
                }
                _ => {}
            },
            Step::Display => match event.code {
                key::ARROW_LEFT | key::ARROW_RIGHT => {
                    self.theme = (self.theme + 2) % 3;
                }
                key::ENTER => {
                    log_text("[SETUP] step privacy\n");
                    self.step = Step::Privacy;
                    self.clear_notice();
                }
                key::ESCAPE => {
                    self.step = Step::Locale;
                    self.clear_notice();
                }
                _ => {}
            },
            Step::Privacy => match event.code {
                KEY_D => {
                    self.diagnostics = !self.diagnostics;
                }
                KEY_T => {
                    self.telemetry = !self.telemetry;
                }
                key::ENTER => {
                    log_text("[SETUP] step audio\n");
                    self.step = Step::Audio;
                    self.clear_notice();
                }
                key::ESCAPE => {
                    self.step = Step::Display;
                    self.clear_notice();
                }
                _ => {}
            },
            Step::Audio => match event.code {
                key::A | key::SPACE => {
                    self.startup_sound = !self.startup_sound;
                }
                key::ENTER => {
                    log_text("[SETUP] step review\n");
                    self.step = Step::Summary;
                    self.clear_notice();
                }
                key::ESCAPE => {
                    self.step = Step::Privacy;
                    self.clear_notice();
                }
                _ => {}
            },
            Step::Summary => match event.code {
                key::ESCAPE => {
                    if self.notice_error {
                        log_text("[SETUP] FAILED: setup cancelled after error\n");
                        exit_process(3);
                    }
                    self.step = Step::Audio;
                    self.clear_notice();
                }
                key::ENTER => {
                    log_text("[SETUP] applying\n");
                    self.set_notice(b"Applying settings...", false);
                    self.render();
                    match self.apply() {
                        Ok(()) => {
                            log_text("[SETUP] complete\n");
                            self.step = Step::Complete;
                            self.clear_notice();
                        }
                        Err(reason) => {
                            runtime_log_setup(RUNTIME_LOG_LEVEL_ERROR, "Setup apply failed; see serial output");
                            log_text("[SETUP] FAILED: ");
                            log_text(reason);
                            log_text("\n");
                            self.set_notice(reason.as_bytes(), true);
                        }
                    }
                }
                _ => {}
            },
            Step::Complete => {}
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[SETUP] started\n");
    runtime_log_setup(RUNTIME_LOG_LEVEL_INFO, "Starting NOVA first-run setup");
    if let Err(reason) = init_surface() {
        fail(reason, 2);
    }
    let mut setup = Setup::new();
    setup.render();

    loop {
        if setup.step == Step::Complete {
            setup.render();
            exit_process(0);
        }
        // Drain queued keys before one full-screen present. A present is slow
        // under software rendering, and redrawing after every queued key would
        // lag far behind keyboard input.
        let mut changed = false;
        while let Some(event) = poll_keyboard() {
            setup.handle_key(&event);
            changed = true;
            if setup.step == Step::Complete {
                break;
            }
        }
        if setup.step == Step::Complete {
            setup.render();
            exit_process(0);
        }
        if changed {
            setup.render();
        } else {
            let _ = unsafe { syscall3(SYS_YIELD, 0, 0, 0) };
        }
    }
}
