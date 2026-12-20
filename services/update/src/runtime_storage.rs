//! Concrete slot-storage adapter over the trusted NOVA storage service.
//!
//! This module is compiled into both the runtime update and recovery
//! services. It maps the approved A/B slot namespace (`/slots/a` and
//! `/slots/b`) and the persistent boot metadata file
//! (`/system/update/boot-metadata.bin`) onto the first writable NOVA volume
//! through the storage v2 IPC client. No raw block device access is used.
//!
//! Slot paths are bounded, absolute and traversal-free. Every operation maps
//! transport and storage status codes truthfully so existing `nova-updates`
//! and `nova-recovery` logic can fail closed on I/O errors.

use core::ptr::addr_of_mut;

use crate::common::{
    storage_close, storage_flush, storage_mkdir, storage_open_read, storage_read_file,
    storage_remove, storage_write_file,
};
use nova_updates::Slot;
use nova_updates::bootentry::{
    BOOT_CONFIG_PATH, BootEntryError, MAX_BOOT_CONFIG_BYTES, default_entry_slot,
    set_default_entry,
};
use nova_updates::storage::{BOOT_METADATA_BYTES, SlotStorage, SlotStorageError};

/// Persistent boot metadata path on the writable NOVA volume.
pub const BOOT_METADATA_PATH: &str = "/system/update/boot-metadata.bin";
/// Slot root for system slot A.
pub const SLOT_A_ROOT: &str = "/slots/a";
/// Slot root for system slot B.
pub const SLOT_B_ROOT: &str = "/slots/b";
/// Maximum path bytes accepted inside one slot.
pub const MAX_SLOT_PATH_BYTES: usize = 64;
/// Maximum file bytes read or written through this bounded adapter.
pub const MAX_ADAPTER_FILE_BYTES: usize = 16 * 1024;
/// Storage path field limit (must match the syscall ABI).
const STORAGE_PATH_BYTES: usize = 128;

static mut ADAPTER_READ_BUFFER: [u8; MAX_ADAPTER_FILE_BYTES] = [0; MAX_ADAPTER_FILE_BYTES];

fn map_status(status: i32) -> SlotStorageError {
    match status {
        nova_syscall::STATUS_NOT_FOUND => SlotStorageError::NotFound,
        nova_syscall::STATUS_INVALID_ARGUMENT => SlotStorageError::InvalidArgument,
        _ => SlotStorageError::Io,
    }
}

/// Returns true when a slot-relative path is safe and bounded.
pub fn slot_path_is_valid(path: &str) -> bool {
    path.starts_with('/')
        && path.len() > 1
        && path.len() <= MAX_SLOT_PATH_BYTES
        && !path.ends_with('/')
        && !path.contains("//")
        && !path.split('/').any(|part| part == "." || part == "..")
        && path
            .bytes()
            .all(|byte| (0x20..0x7f).contains(&byte) && byte != b'\\')
}

/// Returns true when a path is a safe absolute storage path within a limit.
pub fn storage_path_is_valid(path: &str, max_len: usize) -> bool {
    path.starts_with('/')
        && path.len() > 1
        && path.len() <= max_len
        && !path.ends_with('/')
        && !path.contains("//")
        && !path.split('/').any(|part| part == "." || part == "..")
        && path
            .bytes()
            .all(|byte| (0x20..0x7f).contains(&byte) && byte != b'\\')
}

fn slot_root(slot: Slot) -> &'static str {
    match slot {
        Slot::A => SLOT_A_ROOT,
        Slot::B => SLOT_B_ROOT,
    }
}

fn build_slot_path(
    slot: Slot,
    path: &str,
    out: &mut [u8; STORAGE_PATH_BYTES],
) -> Result<usize, SlotStorageError> {
    if !slot_path_is_valid(path) {
        return Err(SlotStorageError::InvalidArgument);
    }
    let root = slot_root(slot);
    let length = root.len() + path.len();
    if length > STORAGE_PATH_BYTES {
        return Err(SlotStorageError::InvalidArgument);
    }
    out[..root.len()].copy_from_slice(root.as_bytes());
    out[root.len()..length].copy_from_slice(path.as_bytes());
    Ok(length)
}

fn ensure_parent_dirs(endpoint: u64, volume: u32, path: &str) {
    let bytes = path.as_bytes();
    let mut index = 1usize;
    while index < bytes.len() {
        if bytes[index] == b'/' {
            if let Ok(prefix) = core::str::from_utf8(&bytes[..index]) {
                let _ = storage_mkdir(endpoint, volume, prefix);
            }
        }
        index += 1;
    }
}

/// Reads a bounded file on the writable volume after checking its real size.
///
/// Unlike `storage_read_file`, this rejects a file larger than the supplied
/// buffer instead of silently truncating it.
pub fn read_file_exact(
    endpoint: u64,
    volume: u32,
    path: &str,
    out: &mut [u8],
) -> Result<usize, i32> {
    let (handle, size) = storage_open_read(endpoint, volume, path)?;
    let close_result = storage_close(endpoint, handle);
    if close_result.is_err() {
        return Err(nova_syscall::STATUS_IO);
    }
    if size > out.len() as u64 {
        return Err(nova_syscall::STATUS_BUSY);
    }
    let length = storage_read_file(endpoint, volume, path, out)?;
    if length as u64 != size {
        return Err(nova_syscall::STATUS_IO);
    }
    Ok(length)
}

/// Writes one bounded file on the writable volume, creating parent dirs.
pub fn write_file_bounded(endpoint: u64, volume: u32, path: &str, data: &[u8]) -> Result<(), i32> {
    if path.len() > STORAGE_PATH_BYTES || data.len() > MAX_ADAPTER_FILE_BYTES {
        return Err(nova_syscall::STATUS_INVALID_ARGUMENT);
    }
    ensure_parent_dirs(endpoint, volume, path);
    storage_write_file(endpoint, volume, path, data)
}

/// Failure syncing the installed Limine A/B boot entry through storage.
///
/// The shared update and recovery services use this result so the boot entry
/// policy stays identical in both paths.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootEntrySyncError {
    /// No Limine configuration exists on the writable volume.
    Missing,
    /// The configuration is not a valid two-entry A/B layout.
    Config(BootEntryError),
    /// Storage transport or read-back verification failed.
    Storage,
}

impl BootEntrySyncError {
    /// Short diagnostic text.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Missing => "boot configuration is missing",
            Self::Config(error) => error.description(),
            Self::Storage => "boot configuration storage failed",
        }
    }
}

/// Ensures the writable volume's Limine configuration selects `slot`.
///
/// Reads the complete two-entry configuration, validates it, rewrites only
/// the `default_entry` digit when needed, flushes and verifies the written
/// bytes. Returns `Ok(true)` when the file changed and `Ok(false)` when it
/// already selected `slot`. A present but invalid configuration fails closed.
pub fn ensure_boot_entry(
    endpoint: u64,
    volume: u32,
    slot: Slot,
) -> Result<bool, BootEntrySyncError> {
    let mut current = [0u8; MAX_BOOT_CONFIG_BYTES];
    let length = match read_file_exact(endpoint, volume, BOOT_CONFIG_PATH, &mut current) {
        Ok(length) => length,
        Err(nova_syscall::STATUS_NOT_FOUND) => return Err(BootEntrySyncError::Missing),
        Err(_) => return Err(BootEntrySyncError::Storage),
    };
    let selected =
        default_entry_slot(&current[..length]).map_err(BootEntrySyncError::Config)?;
    if selected == slot {
        return Ok(false);
    }
    let mut next = [0u8; MAX_BOOT_CONFIG_BYTES];
    let next_length = set_default_entry(&current[..length], slot, &mut next)
        .map_err(BootEntrySyncError::Config)?;
    if write_file_bounded(endpoint, volume, BOOT_CONFIG_PATH, &next[..next_length]).is_err() {
        return Err(BootEntrySyncError::Storage);
    }
    if storage_flush(endpoint).is_err() {
        return Err(BootEntrySyncError::Storage);
    }
    let mut verify = [0u8; MAX_BOOT_CONFIG_BYTES];
    let verify_length = match read_file_exact(endpoint, volume, BOOT_CONFIG_PATH, &mut verify) {
        Ok(length) => length,
        Err(_) => return Err(BootEntrySyncError::Storage),
    };
    if verify_length != next_length || verify[..verify_length] != next[..next_length] {
        return Err(BootEntrySyncError::Storage);
    }
    if default_entry_slot(&verify[..verify_length]).map_err(BootEntrySyncError::Config)? != slot {
        return Err(BootEntrySyncError::Storage);
    }
    Ok(true)
}

/// Adapter implementing the approved A/B slot storage contract over IPC.
pub struct VolumeSlots {
    endpoint: u64,
    volume: u32,
    writes: u32,
    fail_after_writes: Option<u32>,
}

impl VolumeSlots {
    /// Creates an adapter bound to one writable volume.
    pub const fn new(endpoint: u64, volume: u32) -> Self {
        Self {
            endpoint,
            volume,
            writes: 0,
            fail_after_writes: None,
        }
    }

    /// Injects one deterministic staging-write failure for interrupted-update
    /// testing. Cleanup removals and flushes are never faulted.
    #[allow(dead_code)]
    pub fn set_write_fault(&mut self, fail_after_writes: Option<u32>) {
        self.fail_after_writes = fail_after_writes;
        self.writes = 0;
    }
}

impl SlotStorage for VolumeSlots {
    fn write_file(&mut self, slot: Slot, path: &str, data: &[u8]) -> Result<(), SlotStorageError> {
        if data.len() > MAX_ADAPTER_FILE_BYTES {
            return Err(SlotStorageError::BufferTooSmall);
        }
        let mut mapped = [0u8; STORAGE_PATH_BYTES];
        let length = build_slot_path(slot, path, &mut mapped)?;
        let mapped_str = core::str::from_utf8(&mapped[..length])
            .map_err(|_| SlotStorageError::InvalidArgument)?;
        self.writes = self.writes.saturating_add(1);
        if let Some(limit) = self.fail_after_writes
            && self.writes > limit
        {
            return Err(SlotStorageError::Io);
        }
        ensure_parent_dirs(self.endpoint, self.volume, mapped_str);
        storage_write_file(self.endpoint, self.volume, mapped_str, data).map_err(map_status)
    }

    fn read_file_chunk(
        &mut self,
        slot: Slot,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, SlotStorageError> {
        if out.is_empty() {
            return Ok(0);
        }
        let mut mapped = [0u8; STORAGE_PATH_BYTES];
        let length = build_slot_path(slot, path, &mut mapped)?;
        let mapped_str = core::str::from_utf8(&mapped[..length])
            .map_err(|_| SlotStorageError::InvalidArgument)?;
        let file_size = self.file_len(slot, path)?;
        if file_size > MAX_ADAPTER_FILE_BYTES as u64 {
            return Err(SlotStorageError::BufferTooSmall);
        }
        if offset >= file_size {
            return Ok(0);
        }
        // Safety: this service is single-threaded and the static buffer is
        // used only for the duration of this call, after which bytes are
        // copied into the caller's output slice.
        let buffer = unsafe { &mut *addr_of_mut!(ADAPTER_READ_BUFFER) };
        let read = storage_read_file(self.endpoint, self.volume, mapped_str, buffer)
            .map_err(map_status)?;
        if read as u64 != file_size {
            return Err(SlotStorageError::Corrupt);
        }
        let available = (file_size - offset) as usize;
        let take = available.min(out.len());
        let start = offset as usize;
        out[..take].copy_from_slice(&buffer[start..start + take]);
        Ok(take)
    }

    fn file_len(&mut self, slot: Slot, path: &str) -> Result<u64, SlotStorageError> {
        let mut mapped = [0u8; STORAGE_PATH_BYTES];
        let length = build_slot_path(slot, path, &mut mapped)?;
        let mapped_str = core::str::from_utf8(&mapped[..length])
            .map_err(|_| SlotStorageError::InvalidArgument)?;
        let (handle, size) =
            storage_open_read(self.endpoint, self.volume, mapped_str).map_err(map_status)?;
        let _ = storage_close(self.endpoint, handle);
        Ok(size)
    }

    fn remove_file(&mut self, slot: Slot, path: &str) -> Result<(), SlotStorageError> {
        let mut mapped = [0u8; STORAGE_PATH_BYTES];
        let length = build_slot_path(slot, path, &mut mapped)?;
        let mapped_str = core::str::from_utf8(&mapped[..length])
            .map_err(|_| SlotStorageError::InvalidArgument)?;
        storage_remove(self.endpoint, self.volume, mapped_str, false).map_err(map_status)
    }

    fn read_boot_metadata(
        &mut self,
        out: &mut [u8; BOOT_METADATA_BYTES],
    ) -> Result<(), SlotStorageError> {
        let (handle, size) = match storage_open_read(self.endpoint, self.volume, BOOT_METADATA_PATH)
        {
            Ok(pair) => pair,
            Err(nova_syscall::STATUS_NOT_FOUND) => {
                *out = [0u8; BOOT_METADATA_BYTES];
                return Ok(());
            }
            Err(status) => return Err(map_status(status)),
        };
        let _ = storage_close(self.endpoint, handle);
        if size != BOOT_METADATA_BYTES as u64 {
            return Err(SlotStorageError::Corrupt);
        }
        let mut record = [0u8; BOOT_METADATA_BYTES];
        let length = storage_read_file(self.endpoint, self.volume, BOOT_METADATA_PATH, &mut record)
            .map_err(map_status)?;
        if length != BOOT_METADATA_BYTES {
            return Err(SlotStorageError::Corrupt);
        }
        *out = record;
        Ok(())
    }

    fn write_boot_metadata(
        &mut self,
        data: &[u8; BOOT_METADATA_BYTES],
    ) -> Result<(), SlotStorageError> {
        ensure_parent_dirs(self.endpoint, self.volume, BOOT_METADATA_PATH);
        storage_write_file(self.endpoint, self.volume, BOOT_METADATA_PATH, data).map_err(map_status)
    }

    fn flush(&mut self) -> Result<(), SlotStorageError> {
        storage_flush(self.endpoint).map_err(map_status)
    }
}
