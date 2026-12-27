//! Trusted ring-3 settings service with persistent versioned snapshots.
//!
//! Handles granted by the kernel:
//! - `0x0001_0001` storage send/call endpoint
//! - `0x0001_0002` receive endpoint
//!
//! The service loads `/system/settings.bin` from the first writable volume,
//! validates it with the `nova-settings` codec, serves bounded GET/SET/RESET/
//! STATUS requests and persists every accepted change atomically. If storage
//! is unavailable or the snapshot is corrupt/future-versioned, reads still
//! return schema defaults and writes are rejected truthfully.
//!
//! When the `startup.sound` (alias of `audio.startup_sound`) setting changes,
//! the service also writes `/system/startup-sound` with `enabled=1` or
//! `enabled=0` so the audio service can read the opt-in flag without a
//! settings IPC client. Startup sound remains off by default.

#![no_std]
#![no_main]

#[path = "../../service-manager/src/common.rs"]
mod common;

use core::mem::size_of;
use core::panic::PanicInfo;

use common::{
    Aligned, MAX_IPC, close_handle, copy_text, exit_process, find_writable_volume,
    ipc_receive_identity_poll, ipc_reply_bytes, log_number, log_text, parse_text, read_struct,
    storage_read_file, storage_write_file_atomic,
};
use nova_settings::{
    Layer, List, MAX_SETTINGS_SNAPSHOT_BYTES, SCHEMA_VERSION, Scalar, SettingsStore, Text, Value,
    ValueKind, decode_settings_store, encode_settings_store, key_spec, validate_key_registered,
};
use nova_syscall::{
    CallerIdentity, MAX_TRANSFER_HANDLES, STATUS_CANCELED, STATUS_FAULT, STATUS_INVALID_ARGUMENT,
    STATUS_IO,
    STATUS_NO_DEVICE, STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED, STATUS_OK, STATUS_PEER_DEAD,
    STATUS_PERMISSION, STATUS_STATE, STATUS_TIMEOUT,
};

const STORAGE_HANDLE: u64 = 0x0001_0001;
const ENDPOINT_HANDLE: u64 = 0x0001_0002;

const MAGIC: u32 = 0x5345_5431;
const VERSION: u32 = 1;
const OP_GET: u32 = 1;
const OP_SET: u32 = 2;
const OP_RESET: u32 = 3;
const OP_STATUS: u32 = 4;

const SETTINGS_PATH: &str = "/system/settings.bin";
const STARTUP_SOUND_PATH: &str = "/system/startup-sound";
const RUNTIME_LOG_LEVEL_PATH: &str = "/system/runtime-log-level";

const KEY_STARTUP_SOUND: u8 = 1;
const KEY_HIGH_CONTRAST: u8 = 2;
const KEY_RUNTIME_LOG_LEVEL: u8 = 3;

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

static mut STORE: Option<SettingsStore> = None;
static mut STORAGE_ENDPOINT: u64 = STORAGE_HANDLE;
static mut STORE_VOLUME: u32 = 0;
static mut STORAGE_AVAILABLE: bool = false;
static mut READ_ONLY_FALLBACK: bool = false;
static mut READ_ONLY_REASON: u8 = 0;
static mut LOAD_BUFFER: Aligned<MAX_SETTINGS_SNAPSHOT_BYTES> =
    Aligned([0; MAX_SETTINGS_SNAPSHOT_BYTES]);
static mut PERSIST_BUFFER: Aligned<MAX_SETTINGS_SNAPSHOT_BYTES> =
    Aligned([0; MAX_SETTINGS_SNAPSHOT_BYTES]);
static mut REQUEST_BUFFER: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);

fn store_ref() -> &'static mut SettingsStore {
    // Safety: initialized before the service loop and only used by this
    // single-threaded service.
    unsafe {
        let slot = &mut *core::ptr::addr_of_mut!(STORE);
        match slot {
            Some(store) => store,
            None => exit_process(90),
        }
    }
}

fn init_store(store: SettingsStore) {
    // Safety: single-threaded startup; the static slot is not aliased.
    unsafe {
        core::ptr::write(core::ptr::addr_of_mut!(STORE), Some(store));
    }
}

fn load_settings() {
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let Some(volume) = find_writable_volume(endpoint) else {
        log_text("[SETTINGS] storage unavailable; serving schema defaults read-only\n");
        unsafe {
            STORAGE_AVAILABLE = false;
            READ_ONLY_FALLBACK = true;
            READ_ONLY_REASON = 1;
        }
        init_store(SettingsStore::new());
        return;
    };
    // Safety: single-threaded startup.
    unsafe {
        STORE_VOLUME = volume;
        STORAGE_AVAILABLE = true;
        READ_ONLY_FALLBACK = false;
        READ_ONLY_REASON = 0;
    }
    let buffer_ptr = unsafe { core::ptr::addr_of_mut!(LOAD_BUFFER.0).cast::<u8>() };
    let load_result = {
        // Safety: the static buffer is exclusively owned here.
        let slice = unsafe {
            core::slice::from_raw_parts_mut(
                core::ptr::addr_of_mut!(LOAD_BUFFER.0).cast::<u8>(),
                MAX_SETTINGS_SNAPSHOT_BYTES,
            )
        };
        storage_read_file(endpoint, volume, SETTINGS_PATH, slice)
    };
    match load_result {
        Ok(0) => {
            init_store(SettingsStore::new());
            log_text("[SETTINGS] no snapshot; using defaults\n");
        }
        Ok(length) if length <= MAX_SETTINGS_SNAPSHOT_BYTES => {
            // Safety: LOAD_BUFFER is static and the read bounded its length.
            let bytes = unsafe {
                core::slice::from_raw_parts(core::ptr::addr_of!(LOAD_BUFFER.0).cast::<u8>(), length)
            };
            match decode_settings_store(bytes) {
                Ok(store) => {
                    if store.schema_version() == SCHEMA_VERSION {
                        log_number(
                            "[SETTINGS] loaded snapshot revision ",
                            store.revision(),
                            "\n",
                        );
                        init_store(store);
                    } else {
                        log_number(
                            "[SETTINGS] unsupported schema version ",
                            u64::from(store.schema_version()),
                            "; read-only fallback\n",
                        );
                        unsafe {
                            READ_ONLY_FALLBACK = true;
                            READ_ONLY_REASON = 3;
                        }
                        init_store(SettingsStore::new());
                    }
                }
                Err(_) => {
                    log_text("[SETTINGS] corrupt snapshot; fail-closed read-only fallback\n");
                    unsafe {
                        READ_ONLY_FALLBACK = true;
                        READ_ONLY_REASON = 2;
                    }
                    init_store(SettingsStore::new());
                }
            }
        }
        Ok(_) => {
            log_text("[SETTINGS] snapshot too large; read-only fallback\n");
            unsafe {
                READ_ONLY_FALLBACK = true;
                READ_ONLY_REASON = 2;
            }
            init_store(SettingsStore::new());
        }
        Err(status) if status == STATUS_NOT_FOUND => {
            init_store(SettingsStore::new());
            log_text("[SETTINGS] no snapshot file; using defaults\n");
        }
        Err(status) => {
            log_number(
                "[SETTINGS] snapshot read failed status ",
                status as u64,
                "; read-only fallback\n",
            );
            unsafe {
                READ_ONLY_FALLBACK = true;
                READ_ONLY_REASON = 1;
            }
            init_store(SettingsStore::new());
        }
    }
    let _ = buffer_ptr;
    // Keep the logging service's level file synchronized with the persisted
    // schema value, even when the snapshot predates the level file.
    if unsafe { STORAGE_AVAILABLE } && !unsafe { READ_ONLY_FALLBACK } {
        let level = match store_ref().get("diagnostics.runtime_log_level") {
            Ok(Value::Text(text)) => canonical_runtime_log_level(text.as_str()).unwrap_or("Info"),
            _ => "Info",
        };
        let _ = write_runtime_log_level(level);
    }
}

fn map_settings_error(error: nova_settings::SettingsError) -> i32 {
    use nova_settings::SettingsError;
    match error {
        SettingsError::InvalidKey
        | SettingsError::UnknownKey
        | SettingsError::InvalidValue
        | SettingsError::Capacity
        | SettingsError::DuplicateKey
        | SettingsError::ParseError
        | SettingsError::BufferTooSmall => STATUS_INVALID_ARGUMENT,
        SettingsError::Permission | SettingsError::Locked | SettingsError::SecretRejected => {
            STATUS_PERMISSION
        }
        SettingsError::ReadOnly => STATUS_STATE,
        SettingsError::InvalidSnapshot | SettingsError::MigrationPath | SettingsError::Stale => {
            STATUS_STATE
        }
        SettingsError::NotFound => STATUS_NOT_FOUND,
        SettingsError::InvalidLayer | SettingsError::MigrationFailed => STATUS_INVALID_ARGUMENT,
    }
}

fn persist_store() -> Result<(), i32> {
    if !unsafe { STORAGE_AVAILABLE } || unsafe { READ_ONLY_FALLBACK } {
        return Err(STATUS_NO_DEVICE);
    }
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let volume = unsafe { STORE_VOLUME };
    let store = store_ref();
    let buffer = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(PERSIST_BUFFER.0).cast::<u8>(),
            MAX_SETTINGS_SNAPSHOT_BYTES,
        )
    };
    match encode_settings_store(store, buffer) {
        Ok(length) => {
            let result =
                storage_write_file_atomic(endpoint, volume, SETTINGS_PATH, &buffer[..length]);
            match result {
                Ok(()) => {
                    log_number("[SETTINGS] persisted bytes ", length as u64, "\n");
                    Ok(())
                }
                Err(status) => {
                    log_number("[SETTINGS] persist failed status ", status as u64, "\n");
                    Err(status)
                }
            }
        }
        Err(_) => Err(STATUS_IO),
    }
}

fn canonical_runtime_log_level(input: &str) -> Option<&'static str> {
    let value = input.trim();
    if value.eq_ignore_ascii_case("error") {
        Some("Error")
    } else if value.eq_ignore_ascii_case("warning") || value.eq_ignore_ascii_case("warn") {
        Some("Warning")
    } else if value.eq_ignore_ascii_case("info") {
        Some("Info")
    } else if value.eq_ignore_ascii_case("debug") {
        Some("Debug")
    } else {
        None
    }
}

fn write_runtime_log_level(level: &str) -> Result<(), i32> {
    if !unsafe { STORAGE_AVAILABLE } || unsafe { READ_ONLY_FALLBACK } {
        return Err(STATUS_NO_DEVICE);
    }
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let volume = unsafe { STORE_VOLUME };
    let data: &[u8] = match level {
        "Error" => b"Error\n",
        "Warning" => b"Warning\n",
        "Debug" => b"Debug\n",
        _ => b"Info\n",
    };
    match storage_write_file_atomic(endpoint, volume, RUNTIME_LOG_LEVEL_PATH, data) {
        Ok(()) => {
            log_text("[SETTINGS] runtime log level file updated: ");
            log_text(level);
            log_text("\n");
            Ok(())
        }
        Err(status) => {
            log_number(
                "[SETTINGS] runtime log level file failed status ",
                status as u64,
                "\n",
            );
            Err(status)
        }
    }
}

fn write_startup_sound_flag(enabled: bool) -> Result<(), i32> {
    if !unsafe { STORAGE_AVAILABLE } || unsafe { READ_ONLY_FALLBACK } {
        return Err(STATUS_NO_DEVICE);
    }
    let endpoint = unsafe { STORAGE_ENDPOINT };
    let volume = unsafe { STORE_VOLUME };
    let data: &[u8] = if enabled {
        b"enabled=1\n"
    } else {
        b"enabled=0\n"
    };
    let result = storage_write_file_atomic(endpoint, volume, STARTUP_SOUND_PATH, data);
    match result {
        Ok(()) => {
            log_text(if enabled {
                "[SETTINGS] startup-sound enabled\n"
            } else {
                "[SETTINGS] startup-sound disabled\n"
            });
            Ok(())
        }
        Err(status) => {
            log_number(
                "[SETTINGS] startup-sound file failed status ",
                status as u64,
                "\n",
            );
            Err(status)
        }
    }
}

/// Resolves user-facing key aliases to canonical schema keys.
fn resolve_key(input: &str) -> Option<(&str, u8)> {
    let alias = match input {
        "startup.sound" | "startup_sound" | "audio.startup_sound" => {
            Some(("audio.startup_sound", KEY_STARTUP_SOUND))
        }
        "high_contrast" | "high-contrast" => Some(("display.theme", KEY_HIGH_CONTRAST)),
        "theme" => Some(("display.theme", 0)),
        "text_scale" => Some(("display.text_scale", 0)),
        "interface_scale" => Some(("display.scale", 0)),
        "reduced_motion" => Some(("accessibility.reduced_motion", 0)),
        "locale" => Some(("locale.language", 0)),
        "runtime_log_level" | "runtime_log_verbosity" | "logging.level"
        | "runtime_logging.level" | "diagnostics.runtime_log_level" => {
            Some(("diagnostics.runtime_log_level", KEY_RUNTIME_LOG_LEVEL))
        }
        _ => None,
    };
    if let Some(pair) = alias {
        return Some(pair);
    }
    if validate_key_registered(input).is_ok() {
        Some((input, 0))
    } else {
        None
    }
}

fn format_i64(value: i64, out: &mut [u8; 128]) -> usize {
    let negative = value < 0;
    let mut magnitude = value.unsigned_abs();
    let mut digits = [0u8; 20];
    let mut start = digits.len();
    if magnitude == 0 {
        start -= 1;
        digits[start] = b'0';
    }
    while magnitude > 0 {
        start -= 1;
        digits[start] = b'0' + (magnitude % 10) as u8;
        magnitude /= 10;
    }
    let mut length = 0usize;
    if negative {
        out[0] = b'-';
        length = 1;
    }
    let bytes = &digits[start..];
    out[length..length + bytes.len()].copy_from_slice(bytes);
    length + bytes.len()
}

fn format_list(list: List, out: &mut [u8; 128]) -> usize {
    let mut length = 0usize;
    for item in list.as_slice() {
        let Scalar::Text(text) = item else {
            continue;
        };
        if length > 0 && length < out.len() {
            out[length] = b',';
            length += 1;
        }
        let bytes = text.as_str().as_bytes();
        let take = bytes.len().min(out.len() - length);
        out[length..length + take].copy_from_slice(&bytes[..take]);
        length += take;
    }
    length
}

fn parse_bool(text: &str) -> Option<bool> {
    match text {
        "true" | "TRUE" | "1" | "on" | "ON" | "yes" | "YES" => Some(true),
        "false" | "FALSE" | "0" | "off" | "OFF" | "no" | "NO" => Some(false),
        _ => None,
    }
}

fn parse_value_for(key: &str, value_text: &str) -> Result<Value, i32> {
    let Some(spec) = key_spec(key) else {
        return Err(STATUS_INVALID_ARGUMENT);
    };
    match spec.kind {
        ValueKind::Bool => parse_bool(value_text)
            .map(Value::Bool)
            .ok_or(STATUS_INVALID_ARGUMENT),
        ValueKind::Integer => {
            let parsed = parse_i64_local(value_text).ok_or(STATUS_INVALID_ARGUMENT)?;
            Ok(Value::Integer(parsed))
        }
        ValueKind::Text => Text::new(value_text)
            .map(Value::Text)
            .map_err(|error| map_settings_error(error)),
        ValueKind::TextList => {
            let mut list = List::empty();
            for part in value_text.split(',') {
                let item = Text::new(part).map_err(|error| map_settings_error(error))?;
                list.push(Scalar::Text(item))
                    .map_err(|error| map_settings_error(error))?;
            }
            Ok(Value::List(list))
        }
    }
}

fn parse_i64_local(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > 20 {
        return None;
    }
    let (negative, digits) = if bytes[0] == b'-' {
        (true, &bytes[1..])
    } else {
        (false, bytes)
    };
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let mut value: u64 = 0;
    for &byte in digits {
        value = value.checked_mul(10)?.checked_add(u64::from(byte - b'0'))?;
    }
    if negative {
        if value > (i64::MAX as u64) + 1 {
            None
        } else if value == (i64::MAX as u64) + 1 {
            Some(i64::MIN)
        } else {
            Some(-(value as i64))
        }
    } else if value > i64::MAX as u64 {
        None
    } else {
        Some(value as i64)
    }
}

fn send_reply(
    reply_handle: u64,
    request: &SettingsRequest,
    status: i32,
    kind: u32,
    value_text: &str,
) -> bool {
    let mut reply = SettingsReply {
        magic: MAGIC,
        version: VERSION,
        opcode: request.opcode,
        sequence: request.sequence,
        status,
        kind,
        value: [0; 128],
        value_len: 0,
        reserved: 0,
    };
    reply.value_len = copy_text(value_text, &mut reply.value);
    ipc_reply_bytes(
        reply_handle,
        &reply as *const SettingsReply as *const u8,
        size_of::<SettingsReply>() as u32,
    )
}

fn handle_get(reply_handle: u64, request: &SettingsRequest) -> bool {
    let Some(key_text) = parse_text(&request.key, request.key_len) else {
        return send_reply(reply_handle, request, STATUS_INVALID_ARGUMENT, 0, "");
    };
    let Some((canonical, special)) = resolve_key(key_text) else {
        return send_reply(reply_handle, request, STATUS_INVALID_ARGUMENT, 0, "");
    };
    let store = store_ref();
    if special == KEY_HIGH_CONTRAST {
        match store.get("display.theme") {
            Ok(Value::Text(text)) => {
                let enabled = text.as_str() == "high-contrast";
                return send_reply(
                    reply_handle,
                    request,
                    STATUS_OK,
                    1,
                    if enabled { "true" } else { "false" },
                );
            }
            Ok(_) => return send_reply(reply_handle, request, STATUS_IO, 0, ""),
            Err(error) => {
                return send_reply(reply_handle, request, map_settings_error(error), 0, "");
            }
        }
    }
    match store.get(canonical) {
        Ok(Value::Bool(flag)) => send_reply(
            reply_handle,
            request,
            STATUS_OK,
            1,
            if flag { "true" } else { "false" },
        ),
        Ok(Value::Integer(integer)) => {
            let mut buffer = [0u8; 128];
            let len = format_i64(integer, &mut buffer);
            let text = core::str::from_utf8(&buffer[..len]).unwrap_or("0");
            send_reply(reply_handle, request, STATUS_OK, 2, text)
        }
        Ok(Value::Text(text)) => send_reply(reply_handle, request, STATUS_OK, 3, text.as_str()),
        Ok(Value::List(list)) => {
            let mut buffer = [0u8; 128];
            let len = format_list(list, &mut buffer);
            let text = core::str::from_utf8(&buffer[..len]).unwrap_or("");
            send_reply(reply_handle, request, STATUS_OK, 4, text)
        }
        Err(error) => send_reply(reply_handle, request, map_settings_error(error), 0, ""),
    }
}

fn handle_set(reply_handle: u64, request: &SettingsRequest) -> bool {
    let Some(key_text) = parse_text(&request.key, request.key_len) else {
        return send_reply(reply_handle, request, STATUS_INVALID_ARGUMENT, 0, "");
    };
    let value_text = match parse_text(&request.value, request.value_len) {
        Some(text) => text,
        None => return send_reply(reply_handle, request, STATUS_INVALID_ARGUMENT, 0, ""),
    };
    let Some((canonical, special)) = resolve_key(key_text) else {
        return send_reply(reply_handle, request, STATUS_INVALID_ARGUMENT, 0, "");
    };
    if unsafe { READ_ONLY_FALLBACK } || !unsafe { STORAGE_AVAILABLE } {
        return send_reply(reply_handle, request, STATUS_NO_DEVICE, 0, "");
    }
    let store = store_ref();
    if special == KEY_HIGH_CONTRAST {
        let Some(enabled) = parse_bool(value_text) else {
            return send_reply(reply_handle, request, STATUS_INVALID_ARGUMENT, 0, "");
        };
        let target = if enabled { "high-contrast" } else { "dark" };
        let Ok(text) = Text::new(target) else {
            return send_reply(reply_handle, request, STATUS_INVALID_ARGUMENT, 0, "");
        };
        if let Err(error) = store.set(Layer::User, "display.theme", Value::Text(text), false) {
            return send_reply(reply_handle, request, map_settings_error(error), 0, "");
        }
        return match persist_store() {
            Ok(()) => send_reply(reply_handle, request, STATUS_OK, 0, "ok"),
            Err(status) => send_reply(reply_handle, request, status, 0, ""),
        };
    }
    let level_text = if special == KEY_RUNTIME_LOG_LEVEL {
        match canonical_runtime_log_level(value_text) {
            Some(level) => Some(level),
            None => return send_reply(reply_handle, request, STATUS_INVALID_ARGUMENT, 0, ""),
        }
    } else {
        None
    };
    let value = if let Some(level) = level_text {
        match Text::new(level) {
            Ok(text) => Value::Text(text),
            Err(error) => return send_reply(reply_handle, request, map_settings_error(error), 0, ""),
        }
    } else {
        match parse_value_for(canonical, value_text) {
            Ok(value) => value,
            Err(status) => return send_reply(reply_handle, request, status, 0, ""),
        }
    };
    if let Err(error) = store.set(Layer::User, canonical, value, false) {
        return send_reply(reply_handle, request, map_settings_error(error), 0, "");
    }
    if special == KEY_STARTUP_SOUND {
        let enabled = matches!(value, Value::Bool(true));
        if let Err(status) = write_startup_sound_flag(enabled) {
            return send_reply(reply_handle, request, status, 0, "");
        }
    }
    if let Some(level) = level_text
        && let Err(status) = write_runtime_log_level(level)
    {
        return send_reply(reply_handle, request, status, 0, "");
    }
    match persist_store() {
        Ok(()) => {
            log_text("[SETTINGS] applied ");
            log_text(canonical);
            log_text("\n");
            send_reply(reply_handle, request, STATUS_OK, 0, "ok")
        }
        Err(status) => send_reply(reply_handle, request, status, 0, ""),
    }
}

fn handle_reset(reply_handle: u64, request: &SettingsRequest) -> bool {
    if unsafe { READ_ONLY_FALLBACK } || !unsafe { STORAGE_AVAILABLE } {
        return send_reply(reply_handle, request, STATUS_NO_DEVICE, 0, "");
    }
    let key_text = if request.key_len == 0 {
        None
    } else {
        parse_text(&request.key, request.key_len)
    };
    if request.key_len != 0 && key_text.is_none() {
        return send_reply(reply_handle, request, STATUS_INVALID_ARGUMENT, 0, "");
    }
    let store = store_ref();
    let mut reset_runtime_log_level = false;
    let reset_result = match key_text {
        None => store.reset_user_profile().map(|_| {
            reset_runtime_log_level = true;
        }),
        Some("*") => store.reset_user_profile().map(|_| {
            reset_runtime_log_level = true;
        }),
        Some(input) => {
            let Some((canonical, special)) = resolve_key(input) else {
                return send_reply(reply_handle, request, STATUS_INVALID_ARGUMENT, 0, "");
            };
            let result = store.reset_entry(Layer::User, canonical, false).map(|_| ());
            if result.is_ok() && special == KEY_STARTUP_SOUND {
                let _ = write_startup_sound_flag(false);
            }
            if result.is_ok() && special == KEY_RUNTIME_LOG_LEVEL {
                reset_runtime_log_level = true;
            }
            result
        }
    };
    if let Err(error) = reset_result {
        return send_reply(reply_handle, request, map_settings_error(error), 0, "");
    }
    if reset_runtime_log_level
        && let Err(status) = write_runtime_log_level("Info")
    {
        return send_reply(reply_handle, request, status, 0, "");
    }
    match persist_store() {
        Ok(()) => {
            log_text("[SETTINGS] reset applied\n");
            send_reply(reply_handle, request, STATUS_OK, 0, "ok")
        }
        Err(status) => send_reply(reply_handle, request, status, 0, ""),
    }
}

fn handle_status(reply_handle: u64, request: &SettingsRequest) -> bool {
    let storage = unsafe { STORAGE_AVAILABLE };
    let read_only = unsafe { READ_ONLY_FALLBACK };
    let reason = unsafe { READ_ONLY_REASON };
    let status_text = if storage && !read_only {
        "storage=ready;writable=true"
    } else if read_only && reason == 2 {
        "storage=ready;writable=false;read-only=corrupt"
    } else if read_only && reason == 3 {
        "storage=ready;writable=false;read-only=schema"
    } else {
        "storage=unavailable;writable=false"
    };
    send_reply(reply_handle, request, STATUS_OK, 0, status_text)
}

fn handle_request(
    reply_handle: u64,
    payload_len: usize,
    handle_count: u32,
    installed_handles: [u64; MAX_TRANSFER_HANDLES],
    caller: &CallerIdentity,
) {
    for handle in installed_handles.iter().take(handle_count as usize) {
        close_handle(*handle);
    }
    if payload_len != size_of::<SettingsRequest>() {
        let bad = SettingsRequest {
            magic: 0,
            version: 0,
            opcode: 0,
            sequence: 0,
            key: [0; 64],
            key_len: 0,
            value: [0; 128],
            value_len: 0,
        };
        let _ = send_reply(reply_handle, &bad, STATUS_INVALID_ARGUMENT, 0, "");
        return;
    }
    let buffer = unsafe { &*core::ptr::addr_of!(REQUEST_BUFFER.0) };
    let Some(request) = read_struct::<SettingsRequest>(&buffer[..payload_len]) else {
        return;
    };
    if request.magic != MAGIC || request.version != VERSION {
        let _ = send_reply(reply_handle, &request, STATUS_INVALID_ARGUMENT, 0, "");
        return;
    }
    if caller.validate().is_err() {
        let _ = send_reply(reply_handle, &request, STATUS_PERMISSION, 0, "");
        return;
    }
    match request.opcode {
        OP_GET => {
            let _ = handle_get(reply_handle, &request);
        }
        OP_SET => {
            let _ = handle_set(reply_handle, &request);
        }
        OP_RESET => {
            if caller.is_system_service() {
                let _ = handle_reset(reply_handle, &request);
            } else {
                let _ = send_reply(reply_handle, &request, STATUS_PERMISSION, 0, "");
            }
        }
        OP_STATUS => {
            let _ = handle_status(reply_handle, &request);
        }
        _ => {
            let _ = send_reply(reply_handle, &request, STATUS_NOT_SUPPORTED, 0, "");
        }
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[SETTINGS] FAILED: panic\n");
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
                handle_request(
                    response.response.reply_handle,
                    payload_len,
                    response.response.handle_count,
                    response.response.installed_handles,
                    &response.identity,
                );
            }
            Err(STATUS_TIMEOUT) | Err(STATUS_CANCELED) => continue,
            Err(STATUS_PEER_DEAD) | Err(STATUS_STATE) | Err(STATUS_FAULT) => continue,
            Err(_) => {
                common::yield_now();
            }
        }
    }
}

#[unsafe(no_mangle)]
#[allow(unreachable_code)]
pub extern "C" fn _start() -> ! {
    log_text("[SETTINGS] starting\n");
    load_settings();
    log_text("[SETTINGS] ready\n");
    event_loop()
}
