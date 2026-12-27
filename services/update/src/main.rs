//! Runtime NOVA update service (ring-3, freestanding).
//!
//! Handles granted by the kernel / service manager:
//! - `0x0001_0001` storage send/call endpoint
//! - `0x0001_0002` receive endpoint
//!
//! The service performs bounded, explicit updates on a real writable NOVA
//! volume through the trusted storage IPC service. It never touches block
//! devices directly and never writes user data.
//!
//! Runtime contract (all on the writable volume):
//! - `/system/update/request` — one-shot text request:
//!       version=2.0.0
//!       slot=B                    (optional; must be the inactive slot)
//!       sha256=<64 hex>           (canonical bundle digest, see below)
//!       file=<slot-path>|<source-path>
//!       fault=stage-write         (optional; injected staging failure test)
//!       candidate_fail=1          (optional; candidate boot fails health check)
//! - `/system/update/bundle/...` — bounded update payload sources.
//! - `/slots/a`, `/slots/b` — A/B slot roots managed by `VolumeSlots`.
//! - `/boot/limine/limine.conf` — installed Limine A/B boot configuration;
//!   `default_entry` selects the kernel entry for slot A or slot B. The
//!   update service switches it only after staged files are verified and
//!   switches it back when a candidate is not marked healthy.
//! - `/system/update/boot-metadata.bin` — 128-byte CRC-protected A/B metadata.
//! - `/system/update/boot-slot` — slot selected by the latest boot decision.
//! - `/system/update/known-good` — last known-good slot for recovery.
//! - `/system/update/fail-candidate` — test/harness marker that makes the
//!   pending candidate fail its health check, forcing rollback on next boot.
//! - `/system/update/result` — latest result record (key=value lines).
//!
//! The canonical bundle digest matches `nova_updates::compute_bundle_digest`:
//! SHA-256 of `"NOVIDUP1"` followed, for every file in request order, by the
//! little-endian u16 destination path length, destination path bytes,
//! little-endian u32 payload length, and SHA-256 of the payload bytes.
//!
//! Boot cycle:
//! 1. A request stages and verifies files into the inactive slot, switches the
//!    Limine default entry to the candidate slot, then records pending
//!    activation. A missing, invalid or unwritable boot configuration fails
//!    closed before activation and removes the staged files.
//! 2. On the next boot Limine loads the candidate kernel. The pending candidate
//!    gets one boot attempt. If the failure marker is absent and the candidate
//!    version matches, the service marks it healthy and keeps the candidate
//!    boot entry. If the candidate fails, the following boot rolls back to the
//!    previous slot, switches the boot entry back, and does not loop at the
//!    service level. A candidate that never reaches this service needs the boot
//!    menu or recovery to select the previous slot.
//! 3. Interrupted staging failures remove partial files and leave metadata,
//!    the boot entry and user data untouched.

#![no_std]
#![no_main]

#[path = "../../service-manager/src/common.rs"]
mod common;
#[path = "runtime_storage.rs"]
mod runtime_storage;

use core::mem::size_of;
use core::panic::PanicInfo;
use core::ptr::addr_of_mut;

use common::{
    Aligned, MAX_IPC, close_handle, exit_process, find_writable_volume,
    ipc_receive_identity_poll, ipc_reply_bytes, log_number, log_text, read_struct, storage_close,
    storage_flush,
    storage_mkdir, storage_open_read, storage_remove,
};
use nova_syscall::{
    CallerIdentity, MAX_TRANSFER_HANDLES, STATUS_CANCELED, STATUS_FAULT, STATUS_INVALID_ARGUMENT,
    STATUS_NO_DEVICE, STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED, STATUS_OK, STATUS_PERMISSION,
    STATUS_STATE, STATUS_TIMEOUT,
};
use nova_updates::storage::{
    BOOT_METADATA_BYTES, BundleFile, DiskBootDecision, SlotStorage, activate_update,
    compute_bundle_digest, init_boot_metadata, load_boot_metadata, mark_boot_healthy, next_boot,
    stage_update,
};
use nova_updates::{Channel, Slot, VerifiedUpdate, Version};

use runtime_storage::{
    BootEntrySyncError, VolumeSlots, ensure_boot_entry, slot_path_is_valid,
    storage_path_is_valid, write_file_bounded,
};

const STORAGE_HANDLE: u64 = 0x0001_0001;
const ENDPOINT_HANDLE: u64 = 0x0001_0002;

const MAGIC: u32 = 0x5550_4431; // "UPD1"
const VERSION: u32 = 1;
const OP_STATUS: u32 = 1;
const OP_PROCESS: u32 = 2;
const OP_STOP: u32 = 3;

const UPDATE_DIR: &str = "/system/update";
const BUNDLE_DIR: &str = "/system/update/bundle";
const REQUEST_PATH: &str = "/system/update/request";
const RESULT_PATH: &str = "/system/update/result";
const KNOWN_GOOD_PATH: &str = "/system/update/known-good";
const BOOT_SLOT_PATH: &str = "/system/update/boot-slot";
const FAIL_CANDIDATE_PATH: &str = "/system/update/fail-candidate";
const BUNDLE_PREFIX: &str = "/system/update/bundle/";

const REQUEST_BUFFER_BYTES: usize = 4096;
const RESULT_TEXT_BYTES: usize = 96;
const RESULT_BUFFER_BYTES: usize = 1024;
const BUNDLE_POOL_BYTES: usize = 16 * 1024;
const MAX_RUNTIME_FILES: usize = 8;
const MAX_PATH_FIELD: usize = 128;
const MAX_DEST_FIELD: usize = 64;

#[repr(C)]
#[derive(Clone, Copy)]
struct UpdateRequestRecord {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct UpdateReply {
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

#[derive(Clone, Copy)]
struct BundleEntry {
    dest: [u8; MAX_DEST_FIELD + 1],
    dest_len: usize,
    source: [u8; MAX_PATH_FIELD + 1],
    source_len: usize,
}

impl BundleEntry {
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
    version: Option<Version>,
    target_slot: Option<Slot>,
    expected_sha256: Option<[u8; 32]>,
    entries: [BundleEntry; MAX_RUNTIME_FILES],
    entry_count: usize,
    fault_stage_write: bool,
    candidate_fail: bool,
}

impl ParsedRequest {
    const fn empty() -> Self {
        Self {
            version: None,
            target_slot: None,
            expected_sha256: None,
            entries: [BundleEntry::empty(); MAX_RUNTIME_FILES],
            entry_count: 0,
            fault_stage_write: false,
            candidate_fail: false,
        }
    }
}

static mut REQUEST_BUFFER: Aligned<REQUEST_BUFFER_BYTES> = Aligned([0; REQUEST_BUFFER_BYTES]);
static mut BUNDLE_POOL: [u8; BUNDLE_POOL_BYTES] = [0; BUNDLE_POOL_BYTES];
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

fn append_version(out: &mut [u8], length: &mut usize, version: Version) {
    append_u64(out, length, u64::from(version.major));
    append_text(out, length, b".");
    append_u64(out, length, u64::from(version.minor));
    append_text(out, length, b".");
    append_u64(out, length, u64::from(version.patch));
}

fn append_hex(out: &mut [u8], length: &mut usize, bytes: &[u8]) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for byte in bytes {
        append_text(out, length, &[HEX[usize::from(byte >> 4)]]);
        append_text(out, length, &[HEX[usize::from(byte & 0x0f)]]);
    }
}

fn slot_name(slot: Slot) -> &'static str {
    match slot {
        Slot::A => "A",
        Slot::B => "B",
    }
}

fn entry_text(entry: &BundleEntry) -> Option<&str> {
    if entry.dest_len == 0 || entry.source_len == 0 {
        return None;
    }
    core::str::from_utf8(&entry.dest[..entry.dest_len]).ok()
}

fn entry_source(entry: &BundleEntry) -> Option<&str> {
    if entry.source_len == 0 {
        return None;
    }
    core::str::from_utf8(&entry.source[..entry.source_len]).ok()
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_digest(text: &str) -> Option<[u8; 32]> {
    let bytes = text.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    let mut index = 0usize;
    while index < 32 {
        let high = hex_nibble(bytes[index * 2])?;
        let low = hex_nibble(bytes[index * 2 + 1])?;
        out[index] = (high << 4) | low;
        index += 1;
    }
    Some(out)
}

fn parse_request(bytes: &[u8]) -> Result<ParsedRequest, &'static str> {
    let mut request = ParsedRequest::empty();
    let text = core::str::from_utf8(bytes).map_err(|_| "request not UTF-8")?;
    let mut line_start = 0usize;
    let raw = text.as_bytes();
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
                    if value != "update" {
                        return Err("unsupported update op");
                    }
                }
                "version" => {
                    request.version = Some(Version::parse(value).map_err(|_| "invalid version")?);
                }
                "slot" => {
                    request.target_slot = match value {
                        "A" | "a" => Some(Slot::A),
                        "B" | "b" => Some(Slot::B),
                        _ => return Err("invalid target slot"),
                    };
                }
                "sha256" => {
                    request.expected_sha256 =
                        Some(parse_digest(value).ok_or("invalid sha256 field")?);
                }
                "fault" => match value {
                    "stage-write" => request.fault_stage_write = true,
                    _ => return Err("unsupported fault injection"),
                },
                "candidate_fail" => match value {
                    "1" | "true" => request.candidate_fail = true,
                    "0" | "false" => request.candidate_fail = false,
                    _ => return Err("invalid candidate_fail value"),
                },
                "file" => {
                    if request.entry_count >= MAX_RUNTIME_FILES {
                        return Err("too many bundle files");
                    }
                    let (dest, source) = value.split_once('|').ok_or("malformed file entry")?;
                    if !slot_path_is_valid(dest) {
                        return Err("invalid slot destination path");
                    }
                    if !storage_path_is_valid(source, MAX_PATH_FIELD - 1)
                        || !source.starts_with(BUNDLE_PREFIX)
                    {
                        return Err("invalid bundle source path");
                    }
                    for existing in request.entries[..request.entry_count].iter() {
                        if let Some(existing_dest) = entry_text(existing)
                            && existing_dest == dest
                        {
                            return Err("duplicate destination path");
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
                _ => return Err("unknown request field"),
            }
        }
        if line_end == raw.len() {
            break;
        }
        line_start = line_end + 1;
    }
    if request.version.is_none() {
        return Err("missing version field");
    }
    if request.expected_sha256.is_none() {
        return Err("missing sha256 field");
    }
    if request.entry_count == 0 {
        return Err("missing file entries");
    }
    Ok(request)
}

fn result_begin(out: &mut [u8; RESULT_BUFFER_BYTES], length: &mut usize, status: &str, op: &str) {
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

fn result_field_version(
    out: &mut [u8; RESULT_BUFFER_BYTES],
    length: &mut usize,
    key: &str,
    version: Version,
) {
    append_text(out, length, key.as_bytes());
    append_text(out, length, b"=");
    append_version(out, length, version);
    append_text(out, length, b"\n");
}

fn result_field_slot(
    out: &mut [u8; RESULT_BUFFER_BYTES],
    length: &mut usize,
    key: &str,
    slot: Slot,
) {
    append_text(out, length, key.as_bytes());
    append_text(out, length, b"=");
    append_text(out, length, slot_name(slot).as_bytes());
    append_text(out, length, b"\n");
}

fn write_result(endpoint: u64, volume: u32, bytes: &[u8]) {
    match write_file_bounded(endpoint, volume, RESULT_PATH, bytes) {
        Ok(()) => {
            let _ = storage_flush(endpoint);
            log_text("[UPDATE] result-written\n");
        }
        Err(status) => {
            log_number("[UPDATE] result-write-failed status ", status as u64, "\n");
        }
    }
}

fn write_two_line_marker(endpoint: u64, volume: u32, path: &str, slot: Slot) {
    let data: &[u8] = if slot == Slot::A { b"A\n" } else { b"B\n" };
    if write_file_bounded(endpoint, volume, path, data).is_err() {
        log_text("[UPDATE] marker-write-failed\n");
    } else {
        let _ = storage_flush(endpoint);
    }
}

fn file_exists(endpoint: u64, volume: u32, path: &str) -> bool {
    match storage_open_read(endpoint, volume, path) {
        Ok((handle, _)) => {
            let _ = storage_close(endpoint, handle);
            true
        }
        Err(_) => false,
    }
}

fn ensure_directories(endpoint: u64, volume: u32) {
    for path in [UPDATE_DIR, BUNDLE_DIR, "/slots", "/slots/a", "/slots/b"] {
        let _ = storage_mkdir(endpoint, volume, path);
    }
}

fn remove_request(endpoint: u64, volume: u32) {
    match storage_remove(endpoint, volume, REQUEST_PATH, false) {
        Ok(()) | Err(STATUS_NOT_FOUND) => {}
        Err(status) => log_number(
            "[UPDATE] request-remove-failed status ",
            status as u64,
            "\n",
        ),
    }
}

fn write_error_result(endpoint: u64, volume: u32, op: &str, phase: &str, detail: &str) {
    let mut buffer = [0u8; RESULT_BUFFER_BYTES];
    let mut length = 0usize;
    result_begin(&mut buffer, &mut length, "error", op);
    result_field(&mut buffer, &mut length, "phase", phase);
    result_field(&mut buffer, &mut length, "detail", detail);
    write_result(endpoint, volume, &buffer[..length]);
    set_last_status(STATUS_STATE, 1, detail);
}

fn stage_request(
    slots: &mut VolumeSlots,
    endpoint: u64,
    volume: u32,
    active_slot: Slot,
    request: &ParsedRequest,
) {
    let Some(version) = request.version else {
        return;
    };
    let Some(expected) = request.expected_sha256 else {
        return;
    };
    let target_slot = request.target_slot.unwrap_or_else(|| active_slot.other());
    if target_slot == active_slot || target_slot != active_slot.other() {
        log_text("[UPDATE] error: target slot is not the inactive slot\n");
        write_error_result(
            endpoint,
            volume,
            "update",
            "validation",
            "invalid target slot",
        );
        return;
    }

    let mut files: [BundleFile<'_>; MAX_RUNTIME_FILES] = [BundleFile {
        path: "",
        data: &[],
    }; MAX_RUNTIME_FILES];
    let mut total_bytes = 0u64;
    // Safety: load files into disjoint regions of the static pool using raw
    // pointer arithmetic; all slices remain valid for the synchronous staging
    // call below and this single-threaded service never mutates those regions
    // while immutable slices are live.
    let pool_base = core::ptr::addr_of_mut!(BUNDLE_POOL).cast::<u8>();
    let mut used = 0usize;
    let mut index = 0usize;
    while index < request.entry_count {
        let entry = &request.entries[index];
        let Some(dest) = entry_text(entry) else {
            log_text("[UPDATE] error: malformed bundle entry\n");
            write_error_result(
                endpoint,
                volume,
                "update",
                "validation",
                "malformed bundle entry",
            );
            return;
        };
        let Some(source) = entry_source(entry) else {
            log_text("[UPDATE] error: malformed bundle source\n");
            write_error_result(
                endpoint,
                volume,
                "update",
                "validation",
                "malformed bundle source",
            );
            return;
        };
        if used >= BUNDLE_POOL_BYTES {
            log_text("[UPDATE] error: bundle exceeds bounded size\n");
            write_error_result(endpoint, volume, "update", "validation", "bundle too large");
            return;
        }
        let capacity = BUNDLE_POOL_BYTES - used;
        let region = unsafe { core::slice::from_raw_parts_mut(pool_base.add(used), capacity) };
        let file_len = match runtime_storage::read_file_exact(endpoint, volume, source, region) {
            Ok(length) => length,
            Err(status) => {
                log_text("[UPDATE] error: bundle source unreadable\n");
                log_number("[UPDATE] source-status ", status as u64, "\n");
                write_error_result(
                    endpoint,
                    volume,
                    "update",
                    "validation",
                    "bundle source error",
                );
                return;
            }
        };
        let data = unsafe { core::slice::from_raw_parts(pool_base.add(used), file_len) };
        files[index] = BundleFile { path: dest, data };
        used += file_len;
        total_bytes = total_bytes.saturating_add(file_len as u64);
        index += 1;
    }

    let update = VerifiedUpdate {
        id: "org.nova.os",
        version,
        channel: Channel::Stable,
        target_slot,
        rollback_slot: active_slot,
        required_space: total_bytes,
        migrations: 0,
        sequence: 1,
        expires_at: u64::MAX,
        sha256: expected,
    };

    // Integrity check: the request supplies the expected canonical bundle
    // digest. `stage_update` recomputes the digest, rejects a mismatch before
    // writing any file, and invokes this verifier with the computed digest.
    let digest_matches = compute_bundle_digest(&files[..request.entry_count])
        .map(|computed| computed == expected)
        .unwrap_or(false);
    if !digest_matches {
        log_text("[UPDATE] error: bundle digest mismatch\n");
        write_error_result(endpoint, volume, "update", "validation", "digest mismatch");
        return;
    }
    slots.set_write_fault(if request.fault_stage_write {
        Some(1)
    } else {
        None
    });
    let staged = stage_update(
        slots,
        active_slot,
        &update,
        &files[..request.entry_count],
        |digest| {
            if *digest == expected { Ok(()) } else { Err(()) }
        },
    );
    slots.set_write_fault(None);
    let staged = match staged {
        Ok(staged) => staged,
        Err(error) => {
            log_text("[UPDATE] error: stage ");
            log_text(error.description());
            log_text("\n");
            let mut buffer = [0u8; RESULT_BUFFER_BYTES];
            let mut length = 0usize;
            result_begin(&mut buffer, &mut length, "error", "update");
            result_field(&mut buffer, &mut length, "phase", "staging");
            result_field(&mut buffer, &mut length, "detail", error.description());
            result_field(&mut buffer, &mut length, "user_data", "preserved");
            write_result(endpoint, volume, &buffer[..length]);
            set_last_status(STATUS_STATE, 2, error.description());
            return;
        }
    };

    log_text("[UPDATE] staged slot=");
    log_text(slot_name(staged.slot));
    log_number(" files=", u64::from(staged.files), "");
    log_number(" bytes=", staged.bytes, "\n");

    // Select the candidate Limine entry before recording the pending
    // activation. A missing, invalid or unwritable boot configuration fails
    // closed: the staged files are removed and the active slot is untouched.
    match ensure_boot_entry(endpoint, volume, target_slot) {
        Ok(changed) => {
            if changed {
                log_text("[UPDATE] boot-entry default=");
                log_text(slot_name(target_slot));
                log_text("\n");
            }
        }
        Err(error) => {
            log_text("[UPDATE] error: boot-entry activation: ");
            log_text(error.description());
            log_text("\n");
            let mut cleaned = 0usize;
            while cleaned < request.entry_count {
                if let Some(dest) = entry_text(&request.entries[cleaned]) {
                    let _ = slots.remove_file(target_slot, dest);
                }
                cleaned += 1;
            }
            let _ = slots.flush();
            write_error_result(endpoint, volume, "update", "activation", error.description());
            return;
        }
    }

    let metadata = match activate_update(slots, active_slot, &update) {
        Ok(metadata) => metadata,
        Err(error) => {
            let _ = ensure_boot_entry(endpoint, volume, active_slot);
            log_text("[UPDATE] error: activate ");
            log_text(error.description());
            log_text("\n");
            write_error_result(
                endpoint,
                volume,
                "update",
                "activation",
                error.description(),
            );
            return;
        }
    };
    let _ = metadata;
    write_two_line_marker(endpoint, volume, BOOT_SLOT_PATH, target_slot);
    if request.candidate_fail {
        let _ = write_file_bounded(endpoint, volume, FAIL_CANDIDATE_PATH, b"1\n");
        let _ = storage_flush(endpoint);
    } else {
        let _ = storage_remove(endpoint, volume, FAIL_CANDIDATE_PATH, false);
    }
    log_text("[UPDATE] activated pending=");
    log_text(slot_name(target_slot));
    log_text(" rollback=");
    log_text(slot_name(active_slot));
    log_text("\n");

    let mut buffer = [0u8; RESULT_BUFFER_BYTES];
    let mut length = 0usize;
    result_begin(&mut buffer, &mut length, "staged", "update");
    result_field(&mut buffer, &mut length, "phase", "staged");
    result_field_slot(&mut buffer, &mut length, "active", active_slot);
    result_field_slot(&mut buffer, &mut length, "pending", target_slot);
    result_field_version(&mut buffer, &mut length, "version", version);
    result_field_num(&mut buffer, &mut length, "files", u64::from(staged.files));
    result_field_num(&mut buffer, &mut length, "bytes", staged.bytes);
    append_text(&mut buffer, &mut length, b"sha256=");
    append_hex(&mut buffer, &mut length, &staged.digest);
    append_text(&mut buffer, &mut length, b"\n");
    result_field(&mut buffer, &mut length, "user_data", "preserved");
    write_result(endpoint, volume, &buffer[..length]);
    set_last_status(STATUS_OK, 1, "staged");
    remove_request(endpoint, volume);
}

fn handle_boot_cycle(slots: &mut VolumeSlots, endpoint: u64, volume: u32) {
    let metadata = match load_boot_metadata(slots) {
        Ok(metadata) => metadata,
        Err(error) => {
            log_text("[UPDATE] error: metadata ");
            log_text(error.description());
            log_text("\n");
            write_error_result(endpoint, volume, "boot", "metadata", error.description());
            return;
        }
    };
    if metadata.pending.is_none() {
        log_text("[UPDATE] idle active=");
        log_text(slot_name(metadata.active_slot));
        log_text("\n");
        match ensure_boot_entry(endpoint, volume, metadata.active_slot) {
            Ok(true) => {
                log_text("[UPDATE] boot-entry default=");
                log_text(slot_name(metadata.active_slot));
                log_text("\n");
            }
            Ok(false) | Err(BootEntrySyncError::Missing) => {}
            Err(error) => {
                log_text("[UPDATE] error: boot-entry idle: ");
                log_text(error.description());
                log_text("\n");
            }
        }
        set_last_status(STATUS_OK, 0, "idle");
        return;
    }

    let fail_marker = file_exists(endpoint, volume, FAIL_CANDIDATE_PATH);
    let decision = match next_boot(slots) {
        Ok(decision) => decision,
        Err(error) => {
            log_text("[UPDATE] error: boot decision ");
            log_text(error.description());
            log_text("\n");
            write_error_result(endpoint, volume, "boot", "decision", error.description());
            return;
        }
    };
    match decision {
        DiskBootDecision::AttemptSlot {
            slot,
            rollback_slot,
            attempt,
        } => {
            match ensure_boot_entry(endpoint, volume, slot) {
                Ok(changed) => {
                    if changed {
                        log_text("[UPDATE] boot-entry default=");
                        log_text(slot_name(slot));
                        log_text("\n");
                    }
                }
                Err(error) => {
                    log_text("[UPDATE] error: boot-entry boot-attempt: ");
                    log_text(error.description());
                    log_text("\n");
                    write_error_result(endpoint, volume, "boot", "boot-entry", error.description());
                    return;
                }
            }
            write_two_line_marker(endpoint, volume, BOOT_SLOT_PATH, slot);
            log_text("[UPDATE] boot-attempt slot=");
            log_text(slot_name(slot));
            log_number(" attempt=", u64::from(attempt), "\n");
            if fail_marker {
                log_text("[UPDATE] candidate-failed slot=");
                log_text(slot_name(slot));
                log_text("\n");
                let mut buffer = [0u8; RESULT_BUFFER_BYTES];
                let mut length = 0usize;
                result_begin(&mut buffer, &mut length, "candidate-failed", "boot");
                result_field_slot(&mut buffer, &mut length, "slot", slot);
                result_field_slot(&mut buffer, &mut length, "rollback", rollback_slot);
                result_field_num(&mut buffer, &mut length, "attempt", u64::from(attempt));
                result_field(&mut buffer, &mut length, "user_data", "preserved");
                write_result(endpoint, volume, &buffer[..length]);
                set_last_status(STATUS_STATE, 3, "candidate-failed");
                return;
            }
            let pending_version = match load_boot_metadata(slots) {
                Ok(current) => current.pending.map(|pending| pending.candidate_version),
                Err(_) => None,
            };
            let Some(version) = pending_version else {
                write_error_result(endpoint, volume, "boot", "healthy", "pending metadata lost");
                return;
            };
            match mark_boot_healthy(slots, version) {
                Ok(committed) => {
                    write_two_line_marker(endpoint, volume, KNOWN_GOOD_PATH, committed.active_slot);
                    write_two_line_marker(endpoint, volume, BOOT_SLOT_PATH, committed.active_slot);
                    log_text("[UPDATE] healthy active=");
                    log_text(slot_name(committed.active_slot));
                    log_text(" previous=");
                    log_text(committed.previous_slot.map(slot_name).unwrap_or("none"));
                    log_text("\n");
                    let mut buffer = [0u8; RESULT_BUFFER_BYTES];
                    let mut length = 0usize;
                    result_begin(&mut buffer, &mut length, "healthy", "boot");
                    result_field_slot(&mut buffer, &mut length, "active", committed.active_slot);
                    if let Some(previous) = committed.previous_slot {
                        result_field_slot(&mut buffer, &mut length, "previous", previous);
                    }
                    result_field_version(&mut buffer, &mut length, "version", version);
                    result_field(&mut buffer, &mut length, "user_data", "preserved");
                    write_result(endpoint, volume, &buffer[..length]);
                    set_last_status(STATUS_OK, 2, "healthy");
                }
                Err(error) => {
                    log_text("[UPDATE] error: health ");
                    log_text(error.description());
                    log_text("\n");
                    write_error_result(endpoint, volume, "boot", "healthy", error.description());
                }
            }
        }
        DiskBootDecision::RollbackToSlot { slot, failed_slot } => {
            match ensure_boot_entry(endpoint, volume, slot) {
                Ok(changed) => {
                    if changed {
                        log_text("[UPDATE] boot-entry default=");
                        log_text(slot_name(slot));
                        log_text("\n");
                    }
                }
                Err(error) => {
                    log_text("[UPDATE] error: boot-entry rollback: ");
                    log_text(error.description());
                    log_text("\n");
                    write_error_result(endpoint, volume, "boot", "boot-entry", error.description());
                    return;
                }
            }
            write_two_line_marker(endpoint, volume, KNOWN_GOOD_PATH, slot);
            write_two_line_marker(endpoint, volume, BOOT_SLOT_PATH, slot);
            log_text("[UPDATE] rolled-back active=");
            log_text(slot_name(slot));
            log_text(" failed=");
            log_text(slot_name(failed_slot));
            log_text("\n");
            let mut buffer = [0u8; RESULT_BUFFER_BYTES];
            let mut length = 0usize;
            result_begin(&mut buffer, &mut length, "rolled_back", "boot");
            result_field_slot(&mut buffer, &mut length, "active", slot);
            result_field_slot(&mut buffer, &mut length, "failed", failed_slot);
            result_field(&mut buffer, &mut length, "user_data", "preserved");
            write_result(endpoint, volume, &buffer[..length]);
            set_last_status(STATUS_OK, 3, "rolled_back");
        }
    }
}

fn run_cycle(endpoint: u64, volume: u32) {
    ensure_directories(endpoint, volume);
    let mut slots = VolumeSlots::new(endpoint, volume);

    let mut raw = [0u8; BOOT_METADATA_BYTES];
    if let Err(error) = slots.read_boot_metadata(&mut raw) {
        log_text("[UPDATE] error: metadata read ");
        log_text(error.description());
        log_text("\n");
        write_error_result(endpoint, volume, "update", "metadata", error.description());
        return;
    }
    if raw.iter().all(|byte| *byte == 0) {
        match init_boot_metadata(&mut slots, Slot::A) {
            Ok(metadata) => {
                write_two_line_marker(endpoint, volume, KNOWN_GOOD_PATH, metadata.active_slot);
                write_two_line_marker(endpoint, volume, BOOT_SLOT_PATH, metadata.active_slot);
                log_text("[UPDATE] initialized active=A\n");
                match ensure_boot_entry(endpoint, volume, metadata.active_slot) {
                    Ok(true) => {
                        log_text("[UPDATE] boot-entry default=");
                        log_text(slot_name(metadata.active_slot));
                        log_text("\n");
                    }
                    Ok(false) | Err(BootEntrySyncError::Missing) => {}
                    Err(error) => {
                        log_text("[UPDATE] error: boot-entry init: ");
                        log_text(error.description());
                        log_text("\n");
                    }
                }
            }
            Err(error) => {
                log_text("[UPDATE] error: metadata init ");
                log_text(error.description());
                log_text("\n");
                write_error_result(endpoint, volume, "update", "metadata", error.description());
                return;
            }
        }
    }
    let metadata = match load_boot_metadata(&mut slots) {
        Ok(metadata) => metadata,
        Err(error) => {
            log_text("[UPDATE] error: metadata ");
            log_text(error.description());
            log_text("\n");
            write_error_result(endpoint, volume, "update", "metadata", error.description());
            return;
        }
    };

    let request_buffer = unsafe { &mut *addr_of_mut!(REQUEST_BUFFER.0) };
    let request_len =
        match runtime_storage::read_file_exact(endpoint, volume, REQUEST_PATH, request_buffer) {
            Ok(length) => Some(length),
            Err(STATUS_NOT_FOUND) => None,
            Err(status) => {
                log_number("[UPDATE] request-read-failed status ", status as u64, "\n");
                write_error_result(endpoint, volume, "update", "request", "request read failed");
                return;
            }
        };

    if let Some(length) = request_len {
        log_text("[UPDATE] request-detected\n");
        if length == 0 {
            write_error_result(endpoint, volume, "update", "request", "empty request");
            remove_request(endpoint, volume);
            return;
        }
        if metadata.pending.is_some() {
            write_error_result(
                endpoint,
                volume,
                "update",
                "validation",
                "pending update already exists",
            );
            remove_request(endpoint, volume);
            return;
        }
        let request = {
            // Safety: the static request buffer is initialized by the read
            // above and parsed synchronously; no storage helper touches it.
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    core::ptr::addr_of!(REQUEST_BUFFER.0).cast::<u8>(),
                    length,
                )
            };
            match parse_request(bytes) {
                Ok(request) => request,
                Err(detail) => {
                    log_text("[UPDATE] error: invalid request\n");
                    write_error_result(endpoint, volume, "update", "validation", detail);
                    remove_request(endpoint, volume);
                    return;
                }
            }
        };
        stage_request(&mut slots, endpoint, volume, metadata.active_slot, &request);
        return;
    }

    handle_boot_cycle(&mut slots, endpoint, volume);
}

fn send_reply(
    reply_handle: u64,
    request: &UpdateRequestRecord,
    status: i32,
    value: u32,
    text: &[u8],
) -> bool {
    let mut reply = UpdateReply {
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
        &reply as *const UpdateReply as *const u8,
        size_of::<UpdateReply>() as u32,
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
    if payload_len != size_of::<UpdateRequestRecord>() {
        let bad = UpdateRequestRecord {
            magic: 0,
            version: 0,
            opcode: 0,
            sequence: 0,
        };
        let _ = send_reply(
            reply_handle,
            &bad,
            STATUS_INVALID_ARGUMENT,
            0,
            b"malformed request",
        );
        return false;
    }
    let Some(request) = read_struct::<UpdateRequestRecord>(&buffer[..payload_len]) else {
        return false;
    };
    if request.magic != MAGIC || request.version != VERSION {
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
                let _ = send_reply(
                    reply_handle,
                    &request,
                    STATUS_NO_DEVICE,
                    0,
                    b"storage unavailable",
                );
            }
        },
        OP_STOP => {
            let _ = send_reply(reply_handle, &request, STATUS_OK, 0, b"stopping");
            log_text("[UPDATE] stop requested\n");
            return true;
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
    log_text("[UPDATE] FAILED: panic\n");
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
    log_text("[UPDATE] starting\n");
    let endpoint = STORAGE_HANDLE;
    let volume = find_writable_volume(endpoint);
    match volume {
        Some(volume) => {
            log_number("[UPDATE] volume ", u64::from(volume), "\n");
            run_cycle(endpoint, volume);
            log_text("[UPDATE] ready\n");
        }
        None => {
            log_text("[UPDATE] unavailable: no writable volume\n");
            set_last_status(STATUS_NO_DEVICE, 0, "storage unavailable");
        }
    }
    event_loop(endpoint, volume)
}
