//! Runtime NOVA recovery service (ring-3, freestanding).
//!
//! Handles granted by the kernel / service manager:
//! - `0x0001_0001` storage send/call endpoint
//! - `0x0001_0002` receive endpoint
//!
//! The service performs bounded, explicit recovery actions on the first
//! writable NOVA volume through the trusted storage IPC service. It never
//! formats media, never deletes user files, and never uses the network.
//!
//! One-shot recovery request at `/system/recovery/request`:
//!       op=recover              (default; roll back incomplete update or repair corrupt metadata)
//!       op=restore-previous     (restore the previous healthy slot; requires confirm)
//!       op=repair-boot          (restore trusted boot files; requires confirm and file= entries)
//!       op=status
//!       confirm=<confirmation phrase>
//!       file=<slot-path>|<trusted-source-path under /system/recovery/boot/>
//!
//! Results are written to `/system/recovery/result` (key=value lines) and
//! stable serial markers begin with `[RECOVERY]`. Approved slot and boot
//! metadata formats from `nova-updates` are reused. Recovery also keeps the
//! installed Limine A/B default entry aligned with the selected slot; it never
//! writes `/users/**` or `/system/settings.bin`.

#![no_std]
#![no_main]

#[path = "../../service-manager/src/common.rs"]
mod common;
#[path = "../../update/src/runtime_storage.rs"]
mod runtime_storage;

use core::mem::size_of;
use core::panic::PanicInfo;
use core::ptr::addr_of_mut;

use common::{
    Aligned, MAX_IPC, close_handle, exit_process, find_writable_volume,
    ipc_receive_identity_poll, ipc_reply_bytes, log_number, log_text, read_struct, storage_flush,
    storage_mkdir,
    storage_remove,
};
use nova_recovery::disk::{
    repair_boot_files, restore_previous_slot,
};
use nova_recovery::REPAIR_CONFIRMATION_PHRASE;
use nova_syscall::{
    CallerIdentity, MAX_TRANSFER_HANDLES, STATUS_CANCELED, STATUS_FAULT, STATUS_INVALID_ARGUMENT,
    STATUS_NO_DEVICE, STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED, STATUS_OK, STATUS_PERMISSION,
    STATUS_STATE, STATUS_TIMEOUT,
};
use nova_updates::storage::{
    BOOT_METADATA_BYTES, BootMetadata, BundleFile, SlotStorage, decode_boot_metadata,
    store_boot_metadata,
};
use nova_updates::{Slot, SlotStorageError};

use runtime_storage::{
    BootEntrySyncError, VolumeSlots, ensure_boot_entry, slot_path_is_valid,
    storage_path_is_valid, write_file_bounded,
};

const STORAGE_HANDLE: u64 = 0x0001_0001;
const ENDPOINT_HANDLE: u64 = 0x0001_0002;

const MAGIC: u32 = 0x5243_5631; // "RCV1"
const VERSION: u32 = 1;
const OP_STATUS: u32 = 1;
const OP_PROCESS: u32 = 2;
const OP_STOP: u32 = 3;

const RECOVERY_DIR: &str = "/system/recovery";
const BOOT_BACKUP_DIR: &str = "/system/recovery/boot";
const REQUEST_PATH: &str = "/system/recovery/request";
const RESULT_PATH: &str = "/system/recovery/result";
const KNOWN_GOOD_PATH: &str = "/system/update/known-good";
const BOOT_SLOT_PATH: &str = "/system/update/boot-slot";
const BOOT_BACKUP_PREFIX: &str = "/system/recovery/boot/";

const REQUEST_BUFFER_BYTES: usize = 4096;
const RESULT_BUFFER_BYTES: usize = 1024;
const RESULT_TEXT_BYTES: usize = 96;
const BUNDLE_POOL_BYTES: usize = 16 * 1024;
const MAX_RUNTIME_FILES: usize = 8;
const MAX_PATH_FIELD: usize = 128;
const MAX_DEST_FIELD: usize = 64;
const MAX_CONFIRM_FIELD: usize = 32;

#[repr(C)]
#[derive(Clone, Copy)]
struct RecoveryRequestRecord {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RecoveryReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    value: u32,
    text: [u8; RESULT_TEXT_BYTES],
    text_len: u32,
    reserved: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RecoveryOp {
    Recover,
    RestorePrevious,
    RepairBoot,
    Status,
}

#[derive(Clone, Copy)]
struct BootFileEntry {
    dest: [u8; MAX_DEST_FIELD + 1],
    dest_len: usize,
    source: [u8; MAX_PATH_FIELD + 1],
    source_len: usize,
}

impl BootFileEntry {
    const fn empty() -> Self {
        Self {
            dest: [0; MAX_DEST_FIELD + 1],
            dest_len: 0,
            source: [0; MAX_PATH_FIELD + 1],
            source_len: 0,
        }
    }
}

#[derive(Clone, Copy)]
struct ParsedRequest {
    op: RecoveryOp,
    confirm: [u8; MAX_CONFIRM_FIELD + 1],
    confirm_len: usize,
    entries: [BootFileEntry; MAX_RUNTIME_FILES],
    entry_count: usize,
}

impl ParsedRequest {
    const fn empty() -> Self {
        Self {
            op: RecoveryOp::Recover,
            confirm: [0; MAX_CONFIRM_FIELD + 1],
            confirm_len: 0,
            entries: [BootFileEntry::empty(); MAX_RUNTIME_FILES],
            entry_count: 0,
        }
    }

    fn confirm_text(&self) -> Option<&str> {
        if self.confirm_len == 0 {
            return None;
        }
        core::str::from_utf8(&self.confirm[..self.confirm_len]).ok()
    }
}

static mut REQUEST_BUFFER: Aligned<REQUEST_BUFFER_BYTES> =
    Aligned([0; REQUEST_BUFFER_BYTES]);
static mut FILE_POOL: [u8; BUNDLE_POOL_BYTES] = [0; BUNDLE_POOL_BYTES];
static mut RECEIVE_BUFFER: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);
static mut LAST_STATUS: i32 = STATUS_OK;
static mut LAST_VALUE: u32 = 0;
static mut LAST_TEXT: [u8; RESULT_TEXT_BYTES] = [0; RESULT_TEXT_BYTES];
static mut LAST_TEXT_LEN: usize = 0;

fn set_last_status(status: i32, value: u32, text: &str) {
    // Safety: single-threaded service; serialized in the event loop/startup.
    unsafe {
        LAST_STATUS = status;
        LAST_VALUE = value;
        LAST_TEXT = [0; RESULT_TEXT_BYTES];
        let bytes = text.as_bytes();
        let take = bytes.len().min(RESULT_TEXT_BYTES);
        LAST_TEXT[..take].copy_from_slice(&bytes[..take]);
        LAST_TEXT_LEN = take;
    }
}

fn last_text() -> &'static [u8] {
    // Safety: single-threaded service.
    unsafe {
        core::slice::from_raw_parts(core::ptr::addr_of!(LAST_TEXT).cast::<u8>(), LAST_TEXT_LEN)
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

fn append_u64(out: &mut [u8], length: &mut usize, mut value: u64) {
    let mut digits = [0u8; 24];
    let mut start = digits.len();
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
    append_text(out, length, &digits[start..]);
}

fn slot_name(slot: Slot) -> &'static str {
    match slot {
        Slot::A => "A",
        Slot::B => "B",
    }
}

fn system_slot_name(slot: nova_recovery::SystemSlot) -> &'static str {
    slot.as_str()
}

fn parse_request(bytes: &[u8]) -> Result<ParsedRequest, &'static str> {
    let mut request = ParsedRequest::empty();
    let text = core::str::from_utf8(bytes).map_err(|_| "request not UTF-8")?;
    let raw = text.as_bytes();
    let mut line_start = 0usize;
    while line_start <= raw.len() {
        let mut line_end = line_start;
        while line_end < raw.len() && raw[line_end] != b'\n' {
            line_end += 1;
        }
        let mut line = &raw[line_start..line_end];
        if line.ends_with(b"\r") {
            line = &line[..line.len() - 1];
        }
        let line = core::str::from_utf8(line).map_err(|_| "request line not UTF-8")?;
        if !line.is_empty() && !line.starts_with('#') {
            let (key, value) = line.split_once('=').ok_or("request line missing '='")?;
            match key {
                "op" => {
                    request.op = match value {
                        "recover" => RecoveryOp::Recover,
                        "restore-previous" => RecoveryOp::RestorePrevious,
                        "repair-boot" => RecoveryOp::RepairBoot,
                        "status" => RecoveryOp::Status,
                        _ => return Err("unsupported recovery op"),
                    };
                }
                "confirm" => {
                    let bytes = value.as_bytes();
                    if bytes.is_empty() || bytes.len() > MAX_CONFIRM_FIELD {
                        return Err("invalid confirmation phrase");
                    }
                    request.confirm = [0; MAX_CONFIRM_FIELD + 1];
                    request.confirm[..bytes.len()].copy_from_slice(bytes);
                    request.confirm_len = bytes.len();
                }
                "file" => {
                    if request.entry_count >= MAX_RUNTIME_FILES {
                        return Err("too many boot files");
                    }
                    let (dest, source) = value.split_once('|').ok_or("malformed file entry")?;
                    if !slot_path_is_valid(dest) {
                        return Err("invalid slot destination path");
                    }
                    if !storage_path_is_valid(source, MAX_PATH_FIELD - 1)
                        || !source.starts_with(BOOT_BACKUP_PREFIX)
                    {
                        return Err("invalid trusted boot source path");
                    }
                    for existing in request.entries[..request.entry_count].iter() {
                        if existing.dest_len == 0 {
                            continue;
                        }
                        if let Ok(existing_dest) =
                            core::str::from_utf8(&existing.dest[..existing.dest_len])
                            && existing_dest == dest
                        {
                            return Err("duplicate boot destination path");
                        }
                    }
                    let entry = &mut request.entries[request.entry_count];
                    let dest_bytes = dest.as_bytes();
                    entry.dest[..dest_bytes.len()].copy_from_slice(dest_bytes);
                    entry.dest_len = dest_bytes.len();
                    let source_bytes = source.as_bytes();
                    entry.source[..source_bytes.len()].copy_from_slice(source_bytes);
                    entry.source_len = source_bytes.len();
                    request.entry_count += 1;
                }
                _ => return Err("unknown recovery request field"),
            }
        }
        if line_end == raw.len() {
            break;
        }
        line_start = line_end + 1;
    }
    Ok(request)
}

fn result_begin(
    out: &mut [u8; RESULT_BUFFER_BYTES],
    length: &mut usize,
    status: &str,
    op: &str,
) {
    *out = [0; RESULT_BUFFER_BYTES];
    *length = 0;
    append_text(out, length, b"status=");
    append_text(out, length, status.as_bytes());
    append_text(out, length, b"\nop=");
    append_text(out, length, op.as_bytes());
    append_text(out, length, b"\n");
}

fn result_field(out: &mut [u8; RESULT_BUFFER_BYTES], length: &mut usize, key: &str, value: &str) {
    append_text(out, length, key.as_bytes());
    append_text(out, length, b"=");
    append_text(out, length, value.as_bytes());
    append_text(out, length, b"\n");
}

fn result_field_num(
    out: &mut [u8; RESULT_BUFFER_BYTES],
    length: &mut usize,
    key: &str,
    value: u64,
) {
    append_text(out, length, key.as_bytes());
    append_text(out, length, b"=");
    append_u64(out, length, value);
    append_text(out, length, b"\n");
}

fn result_field_slot(
    out: &mut [u8; RESULT_BUFFER_BYTES],
    length: &mut usize,
    key: &str,
    slot: Slot,
) {
    result_field(out, length, key, slot_name(slot));
}

fn write_result(endpoint: u64, volume: u32, bytes: &[u8]) {
    match write_file_bounded(endpoint, volume, RESULT_PATH, bytes) {
        Ok(()) => {
            let _ = storage_flush(endpoint);
            log_text("[RECOVERY] result-written\n");
        }
        Err(status) => {
            log_number("[RECOVERY] result-write-failed status ", status as u64, "\n");
        }
    }
}

fn write_error_result(endpoint: u64, volume: u32, op: &str, detail: &str) {
    let mut buffer = [0u8; RESULT_BUFFER_BYTES];
    let mut length = 0usize;
    result_begin(&mut buffer, &mut length, "error", op);
    result_field(&mut buffer, &mut length, "detail", detail);
    result_field(&mut buffer, &mut length, "user_data", "preserved");
    write_result(endpoint, volume, &buffer[..length]);
    set_last_status(STATUS_STATE, 1, detail);
}

fn write_marker(endpoint: u64, volume: u32, path: &str, slot: Slot) {
    let data: &[u8] = if slot == Slot::A { b"A\n" } else { b"B\n" };
    if write_file_bounded(endpoint, volume, path, data).is_err() {
        log_text("[RECOVERY] marker-write-failed\n");
    } else {
        let _ = storage_flush(endpoint);
    }
}

/// Keeps the Limine default entry aligned with the selected system slot.
///
/// An absent configuration is ignored so data-only recovery volumes keep
/// working. A present but invalid or unwritable configuration fails closed.
fn sync_boot_entry(endpoint: u64, volume: u32, slot: Slot) -> Result<(), &'static str> {
    match ensure_boot_entry(endpoint, volume, slot) {
        Ok(changed) => {
            if changed {
                log_text("[RECOVERY] boot-entry default=");
                log_text(slot_name(slot));
                log_text("\n");
            }
            Ok(())
        }
        Err(BootEntrySyncError::Missing) => Ok(()),
        Err(error) => Err(error.description()),
    }
}

fn read_known_good_slot(endpoint: u64, volume: u32) -> Slot {
    let mut buffer = [0u8; 16];
    match runtime_storage::read_file_exact(endpoint, volume, KNOWN_GOOD_PATH, &mut buffer) {
        Ok(length) => {
            for &byte in &buffer[..length] {
                match byte {
                    b'A' | b'a' => return Slot::A,
                    b'B' | b'b' => return Slot::B,
                    b' ' | b'\n' | b'\r' | b'\t' => {}
                    _ => break,
                }
            }
            Slot::A
        }
        Err(_) => Slot::A,
    }
}

fn ensure_directories(endpoint: u64, volume: u32) {
    for path in [RECOVERY_DIR, BOOT_BACKUP_DIR, "/system/update", "/slots", "/slots/a", "/slots/b"] {
        let _ = storage_mkdir(endpoint, volume, path);
    }
}

fn remove_request(endpoint: u64, volume: u32) {
    match storage_remove(endpoint, volume, REQUEST_PATH, false) {
        Ok(()) | Err(STATUS_NOT_FOUND) => {}
        Err(status) => log_number("[RECOVERY] request-remove-failed status ", status as u64, "\n"),
    }
}

fn load_boot_files<'a>(
    endpoint: u64,
    volume: u32,
    request: &'a ParsedRequest,
) -> Result<([BundleFile<'a>; MAX_RUNTIME_FILES], usize), &'static str> {
    let mut files: [BundleFile<'_>; MAX_RUNTIME_FILES] = [BundleFile {
        path: "",
        data: &[],
    }; MAX_RUNTIME_FILES];
    let pool_base = core::ptr::addr_of_mut!(FILE_POOL).cast::<u8>();
    let mut used = 0usize;
    let mut index = 0usize;
    while index < request.entry_count {
        let entry = &request.entries[index];
        let dest = core::str::from_utf8(&entry.dest[..entry.dest_len])
            .map_err(|_| "malformed boot destination")?;
        let source = core::str::from_utf8(&entry.source[..entry.source_len])
            .map_err(|_| "malformed boot source")?;
        if used >= BUNDLE_POOL_BYTES {
            return Err("boot file payload too large");
        }
        let capacity = BUNDLE_POOL_BYTES - used;
        let region = unsafe { core::slice::from_raw_parts_mut(pool_base.add(used), capacity) };
        let file_len = match runtime_storage::read_file_exact(endpoint, volume, source, region) {
            Ok(length) if length > 0 => length,
            Ok(_) => return Err("empty trusted boot file"),
            Err(_) => return Err("trusted boot file unreadable"),
        };
        let data = unsafe { core::slice::from_raw_parts(pool_base.add(used), file_len) };
        files[index] = BundleFile { path: dest, data };
        used += file_len;
        index += 1;
    }
    let _ = &mut files;
    Ok((files, request.entry_count))
}

fn run_boot_file_repair(
    slots: &mut VolumeSlots,
    endpoint: u64,
    volume: u32,
    files: &[BundleFile<'_>],
    count: usize,
    op_name: &str,
) -> bool {
    match repair_boot_files(slots, &files[..count], true) {
        Ok(report) => {
            log_number("[RECOVERY] boot-files-checked ", u64::from(report.checked), "");
            log_number(" repaired=", u64::from(report.repaired), "");
            log_text(if report.all_valid { " valid=yes\n" } else { " valid=no\n" });
            let mut buffer = [0u8; RESULT_BUFFER_BYTES];
            let mut length = 0usize;
            result_begin(&mut buffer, &mut length, "ok", op_name);
            result_field_num(&mut buffer, &mut length, "checked", u64::from(report.checked));
            result_field_num(&mut buffer, &mut length, "repaired", u64::from(report.repaired));
            result_field(
                &mut buffer,
                &mut length,
                "all_valid",
                if report.all_valid { "yes" } else { "no" },
            );
            result_field(
                &mut buffer,
                &mut length,
                "data_preserved",
                if report.data_preserved { "yes" } else { "no" },
            );
            result_field(&mut buffer, &mut length, "user_data", "preserved");
            write_result(endpoint, volume, &buffer[..length]);
            set_last_status(STATUS_OK, 2, "boot-files-repaired");
            true
        }
        Err(error) => {
            log_text("[RECOVERY] error: boot-file-repair ");
            log_text(error.description());
            log_text("\n");
            write_error_result(endpoint, volume, op_name, error.description());
            false
        }
    }
}

fn recover_operation(
    slots: &mut VolumeSlots,
    endpoint: u64,
    volume: u32,
    request: &ParsedRequest,
) -> Result<&'static str, &'static str> {
    let mut raw = [0u8; BOOT_METADATA_BYTES];
    let read_result = slots.read_boot_metadata(&mut raw);
    let all_zero = raw.iter().all(|byte| *byte == 0);
    let decoded = match read_result {
        Ok(()) => {
            if all_zero {
                Err(SlotStorageError::Corrupt)
            } else {
                decode_boot_metadata(&raw).map_err(|_| SlotStorageError::Corrupt)
            }
        }
        Err(error) => Err(error),
    };

    let (mut metadata, mut metadata_changed) = match decoded {
        Ok(metadata) => (metadata, false),
        Err(SlotStorageError::Io) => {
            return Err("boot metadata storage I/O failed");
        }
        Err(_) => {
            let active = read_known_good_slot(endpoint, volume);
            let repaired = BootMetadata {
                active_slot: active,
                previous_slot: None,
                pending: None,
            };
            store_boot_metadata(slots, &repaired).map_err(|_| "metadata repair write failed")?;
            (repaired, true)
        }
    };

    let mut outcome = "healthy";
    let mut failed_slot: Option<Slot> = None;
    if let Some(pending) = metadata.pending {
        let failed = pending.candidate_slot;
        let active = pending.rollback_slot;
        let repaired = BootMetadata {
            active_slot: active,
            previous_slot: Some(failed),
            pending: None,
        };
        store_boot_metadata(slots, &repaired).map_err(|_| "rollback metadata write failed")?;
        metadata = repaired;
        metadata_changed = true;
        failed_slot = Some(failed);
        outcome = "rolled-back";
        log_text("[RECOVERY] rolled-back active=");
        log_text(slot_name(active));
        log_text(" failed=");
        log_text(slot_name(failed));
        log_text("\n");
    } else if metadata_changed {
        outcome = "metadata-repaired";
        log_text("[RECOVERY] metadata-repaired active=");
        log_text(slot_name(metadata.active_slot));
        log_text("\n");
    }

    if metadata_changed {
        write_marker(endpoint, volume, KNOWN_GOOD_PATH, metadata.active_slot);
        write_marker(endpoint, volume, BOOT_SLOT_PATH, metadata.active_slot);
    }

    if request.entry_count > 0 {
        let confirm_ok = request.confirm_text() == Some(REPAIR_CONFIRMATION_PHRASE);
        if !confirm_ok {
            log_text("[RECOVERY] error: boot repair confirmation missing\n");
            return Err("boot repair confirmation required");
        }
        let (files, count) = load_boot_files(endpoint, volume, request)?;
        if !run_boot_file_repair(slots, endpoint, volume, &files, count, "recover") {
            return Ok("boot-file-error");
        }
        if outcome == "healthy" {
            outcome = "boot-files-repaired";
        }
    }

    sync_boot_entry(endpoint, volume, metadata.active_slot)?;

    log_text("[RECOVERY] user-data-preserved\n");
    let mut buffer = [0u8; RESULT_BUFFER_BYTES];
    let mut length = 0usize;
    result_begin(&mut buffer, &mut length, "ok", "recover");
    result_field(&mut buffer, &mut length, "result", outcome);
    result_field_slot(&mut buffer, &mut length, "active", metadata.active_slot);
    if let Some(previous) = metadata.previous_slot {
        result_field_slot(&mut buffer, &mut length, "previous", previous);
    }
    if let Some(failed) = failed_slot {
        result_field_slot(&mut buffer, &mut length, "failed", failed);
    }
    result_field(&mut buffer, &mut length, "user_data", "preserved");
    write_result(endpoint, volume, &buffer[..length]);
    set_last_status(STATUS_OK, 1, outcome);
    Ok(outcome)
}

fn restore_previous_operation(
    slots: &mut VolumeSlots,
    endpoint: u64,
    volume: u32,
    request: &ParsedRequest,
) -> Result<(), &'static str> {
    let mut raw = [0u8; BOOT_METADATA_BYTES];
    slots
        .read_boot_metadata(&mut raw)
        .map_err(|_| "boot metadata unavailable")?;
    let metadata = match decode_boot_metadata(&raw) {
        Ok(metadata) => metadata,
        Err(_) => return Err("boot metadata corrupt; run recover first"),
    };
    if metadata.pending.is_some() {
        return Err("pending update exists; run recover first");
    }
    let previous_healthy = metadata.previous_slot.is_some();
    let phrase = request.confirm_text().unwrap_or("");
    let outcome = restore_previous_slot(slots, previous_healthy, true, phrase)
        .map_err(|error| error.description())?;
    let active = match outcome.active_slot {
        nova_recovery::SystemSlot::A => Slot::A,
        nova_recovery::SystemSlot::B => Slot::B,
    };
    let failed = match outcome.failed_slot {
        nova_recovery::SystemSlot::A => Slot::A,
        nova_recovery::SystemSlot::B => Slot::B,
    };
    write_marker(endpoint, volume, KNOWN_GOOD_PATH, active);
    write_marker(endpoint, volume, BOOT_SLOT_PATH, active);
    sync_boot_entry(endpoint, volume, active)?;
    log_text("[RECOVERY] restored active=");
    log_text(system_slot_name(outcome.active_slot));
    log_text(" failed=");
    log_text(system_slot_name(outcome.failed_slot));
    log_text("\n");
    log_text("[RECOVERY] user-data-preserved\n");
    let mut buffer = [0u8; RESULT_BUFFER_BYTES];
    let mut length = 0usize;
    result_begin(&mut buffer, &mut length, "ok", "restore-previous");
    result_field_slot(&mut buffer, &mut length, "active", active);
    result_field_slot(&mut buffer, &mut length, "failed", failed);
    result_field(
        &mut buffer,
        &mut length,
        "user_data",
        if outcome.user_data_preserved { "preserved" } else { "unknown" },
    );
    write_result(endpoint, volume, &buffer[..length]);
    set_last_status(STATUS_OK, 1, "restored");
    Ok(())
}

fn repair_boot_operation(
    slots: &mut VolumeSlots,
    endpoint: u64,
    volume: u32,
    request: &ParsedRequest,
) -> Result<(), &'static str> {
    if request.entry_count == 0 {
        return Err("missing boot file entries");
    }
    if request.confirm_text() != Some(REPAIR_CONFIRMATION_PHRASE) {
        return Err("boot repair confirmation required");
    }
    let mut raw = [0u8; BOOT_METADATA_BYTES];
    slots
        .read_boot_metadata(&mut raw)
        .map_err(|_| "boot metadata unavailable")?;
    let metadata = decode_boot_metadata(&raw).map_err(|_| "boot metadata corrupt; run recover first")?;
    let (files, count) = load_boot_files(endpoint, volume, request)?;
    if !run_boot_file_repair(slots, endpoint, volume, &files, count, "repair-boot") {
        return Ok(());
    }
    sync_boot_entry(endpoint, volume, metadata.active_slot)?;
    Ok(())
}

fn status_operation(
    slots: &mut VolumeSlots,
    endpoint: u64,
    volume: u32,
) -> Result<(), &'static str> {
    let mut raw = [0u8; BOOT_METADATA_BYTES];
    slots
        .read_boot_metadata(&mut raw)
        .map_err(|_| "boot metadata unavailable")?;
    let metadata = decode_boot_metadata(&raw).map_err(|_| "boot metadata corrupt")?;
    let mut buffer = [0u8; RESULT_BUFFER_BYTES];
    let mut length = 0usize;
    result_begin(&mut buffer, &mut length, "ok", "status");
    result_field_slot(&mut buffer, &mut length, "active", metadata.active_slot);
    if let Some(previous) = metadata.previous_slot {
        result_field_slot(&mut buffer, &mut length, "previous", previous);
    }
    if let Some(pending) = metadata.pending {
        result_field_slot(&mut buffer, &mut length, "pending", pending.candidate_slot);
    }
    result_field(&mut buffer, &mut length, "user_data", "preserved");
    write_result(endpoint, volume, &buffer[..length]);
    set_last_status(STATUS_OK, 0, "status");
    Ok(())
}

fn execute_request(
    slots: &mut VolumeSlots,
    endpoint: u64,
    volume: u32,
    request: &ParsedRequest,
) {
    let op_name = match request.op {
        RecoveryOp::Recover => "recover",
        RecoveryOp::RestorePrevious => "restore-previous",
        RecoveryOp::RepairBoot => "repair-boot",
        RecoveryOp::Status => "status",
    };
    let result = match request.op {
        RecoveryOp::Recover => recover_operation(slots, endpoint, volume, request).map(|_| ()),
        RecoveryOp::RestorePrevious => restore_previous_operation(slots, endpoint, volume, request),
        RecoveryOp::RepairBoot => repair_boot_operation(slots, endpoint, volume, request),
        RecoveryOp::Status => status_operation(slots, endpoint, volume),
    };
    if let Err(detail) = result {
        log_text("[RECOVERY] error: ");
        log_text(detail);
        log_text("\n");
        // Boot-file repair failure already wrote its detailed error result;
        // avoid overwriting a more specific record.
        if detail != "boot-file-error" {
            write_error_result(endpoint, volume, op_name, detail);
        }
    }
}

fn run_cycle(endpoint: u64, volume: u32) {
    ensure_directories(endpoint, volume);
    let mut slots = VolumeSlots::new(endpoint, volume);
    let request_buffer = unsafe { &mut *addr_of_mut!(REQUEST_BUFFER.0) };
    let request_len = match runtime_storage::read_file_exact(
        endpoint,
        volume,
        REQUEST_PATH,
        request_buffer,
    ) {
        Ok(length) => Some(length),
        Err(STATUS_NOT_FOUND) => None,
        Err(status) => {
            log_number("[RECOVERY] request-read-failed status ", status as u64, "\n");
            write_error_result(endpoint, volume, "recover", "request read failed");
            return;
        }
    };
    let Some(length) = request_len else {
        log_text("[RECOVERY] idle\n");
        set_last_status(STATUS_OK, 0, "idle");
        return;
    };
    log_text("[RECOVERY] request-detected\n");
    if length == 0 {
        write_error_result(endpoint, volume, "recover", "empty request");
        remove_request(endpoint, volume);
        return;
    }
    let request = {
        // Safety: request buffer is populated by the bounded read above and
        // parsed synchronously before any storage call.
        let bytes = unsafe {
            core::slice::from_raw_parts(
                core::ptr::addr_of!(REQUEST_BUFFER.0).cast::<u8>(),
                length,
            )
        };
        match parse_request(bytes) {
            Ok(request) => request,
            Err(detail) => {
                log_text("[RECOVERY] error: invalid request\n");
                write_error_result(endpoint, volume, "recover", detail);
                remove_request(endpoint, volume);
                return;
            }
        }
    };
    execute_request(&mut slots, endpoint, volume, &request);
    remove_request(endpoint, volume);
}

fn send_reply(
    reply_handle: u64,
    request: &RecoveryRequestRecord,
    status: i32,
    value: u32,
    text: &[u8],
) -> bool {
    let mut reply = RecoveryReply {
        magic: MAGIC,
        version: VERSION,
        opcode: request.opcode,
        sequence: request.sequence,
        status,
        value,
        text: [0; RESULT_TEXT_BYTES],
        text_len: 0,
        reserved: 0,
    };
    let take = text.len().min(RESULT_TEXT_BYTES);
    reply.text[..take].copy_from_slice(&text[..take]);
    reply.text_len = take as u32;
    ipc_reply_bytes(
        reply_handle,
        &reply as *const RecoveryReply as *const u8,
        size_of::<RecoveryReply>() as u32,
    )
}

fn handle_request(
    reply_handle: u64,
    payload_len: usize,
    handle_count: u32,
    installed_handles: [u64; MAX_TRANSFER_HANDLES],
    caller: &CallerIdentity,
    endpoint: u64,
    volume: Option<u32>,
) -> bool {
    for handle in installed_handles.iter().take(handle_count as usize) {
        close_handle(*handle);
    }
    let buffer = unsafe { &*core::ptr::addr_of!(RECEIVE_BUFFER.0) };
    if payload_len != size_of::<RecoveryRequestRecord>() {
        let bad = RecoveryRequestRecord {
            magic: 0,
            version: 0,
            opcode: 0,
            sequence: 0,
        };
        let _ = send_reply(reply_handle, &bad, STATUS_INVALID_ARGUMENT, 0, b"malformed request");
        return false;
    }
    let Some(request) = read_struct::<RecoveryRequestRecord>(&buffer[..payload_len]) else {
        return false;
    };
    if request.magic != MAGIC || request.version != VERSION {
        let _ = send_reply(reply_handle, &request, STATUS_INVALID_ARGUMENT, 0, b"malformed request");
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
    if !caller.is_system_service() && matches!(request.opcode, OP_PROCESS | OP_STOP) {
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
            let status = unsafe { LAST_STATUS };
            let value = unsafe { LAST_VALUE };
            let _ = send_reply(reply_handle, &request, status, value, last_text());
        }
        OP_PROCESS => match volume {
            Some(volume) => {
                run_cycle(endpoint, volume);
                let status = unsafe { LAST_STATUS };
                let value = unsafe { LAST_VALUE };
                let _ = send_reply(reply_handle, &request, status, value, last_text());
            }
            None => {
                let _ = send_reply(reply_handle, &request, STATUS_NO_DEVICE, 0, b"storage unavailable");
            }
        },
        OP_STOP => {
            let _ = send_reply(reply_handle, &request, STATUS_OK, 0, b"stopping");
            log_text("[RECOVERY] stop requested\n");
            return true;
        }
        _ => {
            let _ = send_reply(reply_handle, &request, STATUS_NOT_SUPPORTED, 0, b"unsupported operation");
        }
    }
    false
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[RECOVERY] FAILED: panic\n");
    exit_process(1)
}

fn event_loop(endpoint: u64, volume: Option<u32>) -> ! {
    loop {
        let buffer_ptr = unsafe { core::ptr::addr_of_mut!(RECEIVE_BUFFER.0).cast::<u8>() };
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
                    endpoint,
                    volume,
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
    log_text("[RECOVERY] starting\n");
    let endpoint = STORAGE_HANDLE;
    let volume = find_writable_volume(endpoint);
    match volume {
        Some(volume) => {
            log_number("[RECOVERY] volume ", u64::from(volume), "\n");
            run_cycle(endpoint, volume);
            log_text("[RECOVERY] ready\n");
        }
        None => {
            log_text("[RECOVERY] unavailable: no writable volume\n");
            set_last_status(STATUS_NO_DEVICE, 0, "storage unavailable");
        }
    }
    event_loop(endpoint, volume)
}
