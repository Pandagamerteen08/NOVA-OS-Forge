//! Trusted ring-3 package metadata service.
//!
//! Handles granted by the kernel:
//! - `0x0001_0001` storage send/call endpoint
//! - `0x0001_0002` receive endpoint
//!
//! The service loads and validates `/system/packages.bin` on the first
//! writable volume through the bounded `nova-packages` snapshot codec and the
//! storage v2 protocol. It serves STATUS, LIST, HISTORY, REMOVE, ROLLBACK,
//! INSTALL, UPDATE and STOP requests over a fixed 512-byte control record.
//! Mutations that need package payload file transactions are truthfully
//! rejected with `STATUS_NOT_SUPPORTED`: this service never claims that a
//! package file was installed or removed when no transaction engine is bound.

#![no_std]
#![no_main]

#[path = "../../service-manager/src/common.rs"]
mod common;

use core::mem::size_of;
use core::panic::PanicInfo;

use common::{
    Aligned, MAX_IPC, exit_process, find_writable_volume, ipc_receive_identity_poll,
    ipc_reply_bytes, log_number, log_text, parse_text, read_struct, storage_read_file,
    storage_write_file_atomic,
};
use nova_packages::{
    HistoryAction, MAX_PACKAGE_DATABASE_BYTES, PackageDatabase, PackagePersistenceError,
    PackageScope, Version, decode_package_database, encode_package_database,
};
use nova_syscall::{
    CallerIdentity, MAX_TRANSFER_HANDLES, STATUS_BUSY, STATUS_CANCELED, STATUS_FAULT,
    STATUS_INVALID_ARGUMENT, STATUS_NO_DEVICE, STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED, STATUS_OK,
    STATUS_PERMISSION, STATUS_STATE, STATUS_TIMEOUT,
};

const STORAGE_HANDLE: u64 = 0x0001_0001;
const ENDPOINT_HANDLE: u64 = 0x0001_0002;

const MAGIC: u32 = 0x504B_4731; // "PKG1"
const VERSION: u32 = 1;

const OP_STATUS: u32 = 1;
const OP_LIST: u32 = 2;
const OP_HISTORY: u32 = 3;
const OP_REMOVE: u32 = 4;
const OP_ROLLBACK: u32 = 5;
const OP_INSTALL: u32 = 6;
const OP_UPDATE: u32 = 7;
const OP_STOP: u32 = 8;

const PACKAGES_PATH: &str = "/system/packages.bin";
const REQUEST_TEXT_BYTES: usize = 64;
const REPLY_TEXT_BYTES: usize = 384;

#[repr(C)]
#[derive(Clone, Copy)]
struct PackageRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    payload: [u8; REQUEST_TEXT_BYTES],
    payload_len: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PackageReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    value: u32,
    text: [u8; REPLY_TEXT_BYTES],
    text_len: u32,
    reserved: u32,
}

static mut DATABASE: Option<PackageDatabase> = None;
static mut STORAGE_ENDPOINT: u64 = STORAGE_HANDLE;
static mut STORE_VOLUME: u32 = 0;
static mut STORAGE_AVAILABLE: bool = false;
static mut STORE_VALID: bool = false;
static mut STORAGE_WRITABLE: bool = false;
static mut SNAPSHOT_BUFFER: Aligned<MAX_PACKAGE_DATABASE_BYTES> =
    Aligned([0; MAX_PACKAGE_DATABASE_BYTES]);
static mut REQUEST_BUFFER: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);

fn database_ref() -> &'static mut PackageDatabase {
    // Safety: initialized before the event loop and used by one task only.
    unsafe {
        let slot = &mut *core::ptr::addr_of_mut!(DATABASE);
        match slot {
            Some(database) => database,
            None => exit_process(90),
        }
    }
}

fn init_database(database: PackageDatabase, valid: bool) {
    // Safety: single-threaded startup with no existing aliases.
    unsafe {
        core::ptr::write(core::ptr::addr_of_mut!(DATABASE), Some(database));
        STORE_VALID = valid;
    }
}

fn snapshot_bytes() -> &'static mut [u8] {
    // Safety: single-threaded service; the buffer is used only inside one
    // request or startup step.
    unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(SNAPSHOT_BUFFER.0).cast::<u8>(),
            MAX_PACKAGE_DATABASE_BYTES,
        )
    }
}

fn map_persistence_error(error: PackagePersistenceError) -> i32 {
    match error {
        PackagePersistenceError::StorageUnavailable => STATUS_NO_DEVICE,
        PackagePersistenceError::BufferTooSmall | PackagePersistenceError::TooLarge => STATUS_BUSY,
        PackagePersistenceError::Corrupt
        | PackagePersistenceError::UnsupportedVersion
        | PackagePersistenceError::InvalidState => STATUS_STATE,
    }
}

fn persist_database(database: &PackageDatabase, force: bool) -> Result<usize, i32> {
    if !unsafe { STORAGE_AVAILABLE } || !unsafe { STORE_VALID } {
        return Err(STATUS_NO_DEVICE);
    }
    if !force && !unsafe { STORAGE_WRITABLE } {
        return Err(STATUS_STATE);
    }
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let volume = unsafe { STORE_VOLUME };
    let buffer = snapshot_bytes();
    let length = encode_package_database(database, buffer).map_err(map_persistence_error)?;
    storage_write_file_atomic(endpoint, volume, PACKAGES_PATH, &buffer[..length])?;
    // Safety: single-threaded service.
    unsafe {
        STORAGE_WRITABLE = true;
    }
    Ok(length)
}

fn load_packages() {
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let Some(volume) = find_writable_volume(endpoint) else {
        log_text("[PACKAGE] storage unavailable; database read-only unavailable\n");
        init_database(PackageDatabase::new(), false);
        return;
    };
    // Safety: single-threaded startup.
    unsafe {
        STORE_VOLUME = volume;
        STORAGE_AVAILABLE = true;
    }
    let buffer = snapshot_bytes();
    let load_result = storage_read_file(endpoint, volume, PACKAGES_PATH, buffer);
    match load_result {
        Ok(0) => {
            log_text("[PACKAGE] no snapshot; initializing empty database\n");
            init_database(PackageDatabase::new(), true);
            match persist_database(database_ref(), true) {
                Ok(length) => {
                    log_number(
                        "[PACKAGE] persisted empty database bytes ",
                        length as u64,
                        "\n",
                    );
                }
                Err(status) => {
                    log_number(
                        "[PACKAGE] snapshot initialization failed status ",
                        status as u64,
                        "\n",
                    );
                    // Safety: single-threaded service; reads remain truthful.
                    unsafe {
                        STORAGE_WRITABLE = false;
                    }
                }
            }
        }
        Ok(length) => {
            let bytes = snapshot_bytes();
            match decode_package_database(&bytes[..length]) {
                Ok(database) => {
                    let count = database.len();
                    init_database(database, true);
                    // Safety: single-threaded service.
                    unsafe {
                        STORAGE_WRITABLE = true;
                    }
                    log_number("[PACKAGE] loaded packages count ", count as u64, "\n");
                }
                Err(_) => {
                    log_text("[PACKAGE] corrupt snapshot; failing closed read-only\n");
                    init_database(PackageDatabase::new(), false);
                }
            }
        }
        Err(status) if status == STATUS_NOT_FOUND => {
            init_database(PackageDatabase::new(), true);
            match persist_database(database_ref(), true) {
                Ok(length) => {
                    log_number("[PACKAGE] initialized database bytes ", length as u64, "\n");
                }
                Err(error) => {
                    log_number("[PACKAGE] initial write failed status ", error as u64, "\n");
                }
            }
        }
        Err(status) => {
            log_number(
                "[PACKAGE] snapshot read failed status ",
                status as u64,
                "; unavailable\n",
            );
            init_database(PackageDatabase::new(), false);
        }
    }
}

fn append_text(out: &mut [u8], length: &mut usize, bytes: &[u8]) {
    if *length >= out.len() {
        return;
    }
    let take = bytes.len().min(out.len() - *length);
    out[*length..*length + take].copy_from_slice(&bytes[..take]);
    *length += take;
}

fn format_version(version: Version, out: &mut [u8; 64]) -> usize {
    match version.write_into(out) {
        Ok(length) => length,
        Err(_) => 0,
    }
}

fn scope_text(scope: PackageScope, owner: nova_packages::UserLabel) -> &'static str {
    match scope {
        PackageScope::System => "system",
        PackageScope::User if !owner.is_empty() => "user",
        PackageScope::User => "user",
    }
}

fn format_list(database: &PackageDatabase, out: &mut [u8; REPLY_TEXT_BYTES]) -> usize {
    let mut length = 0usize;
    for package in database.iter() {
        let manifest = &package.manifest;
        append_text(out, &mut length, manifest.id.as_str().as_bytes());
        append_text(out, &mut length, b"@");
        let mut version_buffer = [0u8; 64];
        let version_len = format_version(manifest.version, &mut version_buffer);
        append_text(out, &mut length, &version_buffer[..version_len]);
        append_text(out, &mut length, b" ");
        append_text(
            out,
            &mut length,
            scope_text(manifest.scope, manifest.owner).as_bytes(),
        );
        let files = manifest.files.iter().count();
        append_text(out, &mut length, b" files=");
        let mut number = [0u8; 8];
        let number_len = format_u32(files as u32, &mut number);
        append_text(out, &mut length, &number[..number_len]);
        append_text(out, &mut length, b"\n");
    }
    length
}

fn format_history(database: &PackageDatabase, out: &mut [u8; REPLY_TEXT_BYTES]) -> usize {
    let mut length = 0usize;
    for entry in database.history() {
        let action: &[u8] = match entry.action {
            HistoryAction::Installed => b"installed",
            HistoryAction::Updated => b"updated",
            HistoryAction::Removed => b"removed",
            HistoryAction::RolledBack => b"rolled-back",
            HistoryAction::Rejected => b"rejected",
        };
        append_text(out, &mut length, action);
        append_text(out, &mut length, b" ");
        append_text(out, &mut length, entry.id.as_str().as_bytes());
        if let Some(version) = entry.version {
            append_text(out, &mut length, b"@");
            let mut version_buffer = [0u8; 64];
            let version_len = format_version(version, &mut version_buffer);
            append_text(out, &mut length, &version_buffer[..version_len]);
        }
        append_text(out, &mut length, b"\n");
    }
    length
}

fn format_u32(mut value: u32, out: &mut [u8; 8]) -> usize {
    let mut digits = [0u8; 8];
    let mut start = digits.len();
    if value == 0 {
        out[0] = b'0';
        return 1;
    }
    while value > 0 && start > 0 {
        start -= 1;
        digits[start] = b'0' + (value % 10) as u8;
        value /= 10;
    }
    let length = digits.len() - start;
    out[..length].copy_from_slice(&digits[start..]);
    length
}

fn send_reply(
    reply_handle: u64,
    request: &PackageRequest,
    status: i32,
    value: u32,
    text: &[u8],
) -> bool {
    let mut reply = PackageReply {
        magic: MAGIC,
        version: VERSION,
        opcode: request.opcode,
        sequence: request.sequence,
        status,
        value,
        text: [0; REPLY_TEXT_BYTES],
        text_len: 0,
        reserved: 0,
    };
    let take = text.len().min(REPLY_TEXT_BYTES);
    reply.text[..take].copy_from_slice(&text[..take]);
    reply.text_len = take as u32;
    ipc_reply_bytes(
        reply_handle,
        &reply as *const PackageReply as *const u8,
        size_of::<PackageReply>() as u32,
    )
}

fn handle_status(reply_handle: u64, request: &PackageRequest) -> bool {
    let valid = unsafe { STORE_VALID };
    let storage = unsafe { STORAGE_AVAILABLE };
    let writable = unsafe { STORAGE_WRITABLE };
    let text: &[u8] = if !storage {
        b"storage unavailable"
    } else if !valid {
        b"database corrupt; fail-closed read-only"
    } else if !writable {
        b"database loaded; persistence read-only"
    } else {
        b"packages ready"
    };
    send_reply(
        reply_handle,
        request,
        STATUS_OK,
        if valid {
            database_ref().len() as u32
        } else {
            0
        },
        text,
    )
}

fn handle_list(reply_handle: u64, request: &PackageRequest) -> bool {
    if !unsafe { STORE_VALID } {
        let status = if unsafe { STORAGE_AVAILABLE } {
            STATUS_STATE
        } else {
            STATUS_NO_DEVICE
        };
        return send_reply(reply_handle, request, status, 0, b"database unavailable");
    }
    let database = database_ref();
    let mut buffer = [0u8; REPLY_TEXT_BYTES];
    let length = format_list(database, &mut buffer);
    send_reply(
        reply_handle,
        request,
        STATUS_OK,
        database.len() as u32,
        &buffer[..length],
    )
}

fn handle_history(reply_handle: u64, request: &PackageRequest) -> bool {
    if !unsafe { STORE_VALID } {
        let status = if unsafe { STORAGE_AVAILABLE } {
            STATUS_STATE
        } else {
            STATUS_NO_DEVICE
        };
        return send_reply(reply_handle, request, status, 0, b"database unavailable");
    }
    let database = database_ref();
    let mut buffer = [0u8; REPLY_TEXT_BYTES];
    let length = format_history(database, &mut buffer);
    send_reply(
        reply_handle,
        request,
        STATUS_OK,
        database.history_len() as u32,
        &buffer[..length],
    )
}

fn handle_mutation(reply_handle: u64, request: &PackageRequest) -> bool {
    if request.payload_len > REQUEST_TEXT_BYTES as u32 {
        return send_reply(
            reply_handle,
            request,
            STATUS_INVALID_ARGUMENT,
            0,
            b"malformed request",
        );
    }
    let text: &[u8] = match request.opcode {
        OP_INSTALL => b"install unsupported: no signed archive transaction source is bound",
        OP_UPDATE => b"update unsupported: no signed archive transaction source is bound",
        OP_REMOVE => b"remove unsupported: package file transactions are not wired",
        OP_ROLLBACK => b"rollback unsupported: package file transactions are not wired",
        _ => b"unsupported operation",
    };
    let _ = parse_text(&request.payload, request.payload_len);
    send_reply(reply_handle, request, STATUS_NOT_SUPPORTED, 0, text)
}

fn handle_request(
    reply_handle: u64,
    payload_len: usize,
    handle_count: u32,
    installed_handles: [u64; MAX_TRANSFER_HANDLES],
    caller: &CallerIdentity,
) -> bool {
    for handle in installed_handles.iter().take(handle_count as usize) {
        common::close_handle(*handle);
    }
    let buffer = unsafe { &*core::ptr::addr_of!(REQUEST_BUFFER.0) };
    if payload_len != size_of::<PackageRequest>() {
        let bad = PackageRequest {
            magic: 0,
            version: 0,
            opcode: 0,
            sequence: 0,
            payload: [0; REQUEST_TEXT_BYTES],
            payload_len: 0,
            flags: 0,
        };
        // Malformed payload lengths cannot be attributed to a valid request;
        // reply with the fixed record and a truthful error status.
        let _ = send_reply(
            reply_handle,
            &bad,
            STATUS_INVALID_ARGUMENT,
            0,
            b"malformed request",
        );
        return false;
    }
    let Some(request) = read_struct::<PackageRequest>(&buffer[..payload_len]) else {
        return false;
    };
    if request.magic != MAGIC || request.version != VERSION || request.flags != 0 {
        let _ = send_reply(
            reply_handle,
            &request,
            STATUS_INVALID_ARGUMENT,
            0,
            b"malformed request",
        );
        return false;
    }
    if caller.validate().is_err() {
        let _ = send_reply(
            reply_handle,
            &request,
            STATUS_PERMISSION,
            0,
            b"invalid caller identity",
        );
        return false;
    }
    if !caller.is_system_service()
        && matches!(
            request.opcode,
            OP_STOP | OP_REMOVE | OP_ROLLBACK | OP_INSTALL | OP_UPDATE
        )
    {
        let _ = send_reply(
            reply_handle,
            &request,
            STATUS_PERMISSION,
            0,
            b"permission denied",
        );
        return false;
    }
    match request.opcode {
        OP_STATUS => {
            let _ = handle_status(reply_handle, &request);
        }
        OP_LIST => {
            let _ = handle_list(reply_handle, &request);
        }
        OP_HISTORY => {
            let _ = handle_history(reply_handle, &request);
        }
        OP_STOP => {
            let _ = send_reply(reply_handle, &request, STATUS_OK, 0, b"stopping");
            log_text("[PACKAGE] stop requested\n");
            return true;
        }
        OP_REMOVE | OP_ROLLBACK | OP_INSTALL | OP_UPDATE => {
            let _ = handle_mutation(reply_handle, &request);
        }
        _ => {
            let _ = send_reply(
                reply_handle,
                &request,
                STATUS_NOT_SUPPORTED,
                0,
                b"unsupported operation",
            );
        }
    }
    false
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[PACKAGE] FAILED: panic\n");
    exit_process(1)
}

fn event_loop() -> ! {
    loop {
        let buffer_ptr = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() };
        match ipc_receive_identity_poll(ENDPOINT_HANDLE, buffer_ptr, MAX_IPC as u32, 1) {
            Ok(response) => {
                if response.response.reply_handle == 0 {
                    continue;
                }
                let payload_len = response.response.payload_len as usize;
                if payload_len > MAX_IPC {
                    continue;
                }
                if handle_request(
                    response.response.reply_handle,
                    payload_len,
                    response.response.handle_count,
                    response.response.installed_handles,
                    &response.identity,
                ) {
                    exit_process(0);
                }
            }
            Err(STATUS_TIMEOUT) | Err(STATUS_CANCELED) | Err(STATUS_FAULT) | Err(STATUS_STATE) => {
                continue;
            }
            Err(_) => common::yield_now(),
        }
    }
}

#[unsafe(no_mangle)]
#[allow(unreachable_code)]
pub extern "C" fn _start() -> ! {
    log_text("[PACKAGE] starting\n");
    load_packages();
    log_text("[PACKAGE] ready\n");
    event_loop()
}
