//! Concrete A/B update slot operations over a bounded storage trait.
//!
//! This module performs real slot file writes, streaming read-back
//! verification, SHA-256 digest comparison, boot-metadata persistence and
//! bounded boot-attempt rollback over any [`SlotStorage`] implementation. It
//! does not perform signature cryptography itself: a caller-supplied verifier
//! callback receives the verified bundle digest and returns an error when the
//! signature or signer is untrusted. Tests use a disposable in-memory storage
//! implementation; the integration layer supplies the real slot/filesystem
//! backend.
//!
//! All operations are `no_std`, allocation-free and bounded. A staged write
//! failure removes files written during the failed attempt; an interrupted
//! stage never changes the active slot or boot metadata. Metadata is written
//! only after staged files are flushed and read-back verified.

use nova_formats::Digest32;

use crate::engine::MAX_BOOT_ATTEMPTS;
use crate::version::{Slot, VerifiedUpdate, Version};

/// Bytes in one persistent boot metadata record.
pub const BOOT_METADATA_BYTES: usize = 128;
/// Maximum files in one staged bundle.
pub const MAX_BUNDLE_FILES: usize = 16;
/// Maximum bundle path length in bytes.
pub const MAX_BUNDLE_PATH_BYTES: usize = 64;
/// Bounded read-back chunk size.
pub const VERIFY_CHUNK_BYTES: usize = 512;

const BOOT_MAGIC: &[u8; 8] = b"NOVABOT1";
const BOOT_VERSION: u32 = 1;
const BOOT_CRC_OFFSET: usize = BOOT_METADATA_BYTES - 4;

/// Storage transport errors for update/recovery file and boot-metadata access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotStorageError {
    /// Transport I/O failure.
    Io,
    /// The requested file does not exist.
    NotFound,
    /// The output buffer is too small for the file.
    BufferTooSmall,
    /// Persisted boot metadata or file data is corrupt.
    Corrupt,
    /// Path or slot argument is invalid.
    InvalidArgument,
}

impl SlotStorageError {
    /// Short diagnostic text.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Io => "slot storage I/O failed",
            Self::NotFound => "slot file was not found",
            Self::BufferTooSmall => "output buffer is too small",
            Self::Corrupt => "slot storage metadata is corrupt",
            Self::InvalidArgument => "slot storage argument is invalid",
        }
    }
}

/// Bounded storage contract for A/B system slots.
///
/// Files are addressed by absolute `/`-separated path inside one slot. Every
/// implementation must enforce slot and path bounds and make writes durable on
/// `flush`. Chunk reads return `0` only at end of file.
pub trait SlotStorage {
    /// Writes or replaces one regular file in `slot`.
    fn write_file(&mut self, slot: Slot, path: &str, data: &[u8]) -> Result<(), SlotStorageError>;
    /// Reads up to `out.len()` bytes at `offset`; returns 0 at EOF.
    fn read_file_chunk(
        &mut self,
        slot: Slot,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, SlotStorageError>;
    /// Returns a file's byte length.
    fn file_len(&mut self, slot: Slot, path: &str) -> Result<u64, SlotStorageError>;
    /// Removes one regular file. Removing a missing file is an error.
    fn remove_file(&mut self, slot: Slot, path: &str) -> Result<(), SlotStorageError>;
    /// Reads the persistent boot metadata raw record. Empty storage is zeros.
    fn read_boot_metadata(
        &mut self,
        out: &mut [u8; BOOT_METADATA_BYTES],
    ) -> Result<(), SlotStorageError>;
    /// Writes the persistent boot metadata raw record.
    fn write_boot_metadata(
        &mut self,
        data: &[u8; BOOT_METADATA_BYTES],
    ) -> Result<(), SlotStorageError>;
    /// Flushes all earlier writes durably.
    fn flush(&mut self) -> Result<(), SlotStorageError>;
}

/// One file in a signed update bundle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BundleFile<'a> {
    /// Absolute destination path inside the target slot.
    pub path: &'a str,
    /// File contents.
    pub data: &'a [u8],
}

/// Pending candidate activation stored in boot metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PendingUpdate {
    /// Candidate slot to boot.
    pub candidate_slot: Slot,
    /// Known-good slot to roll back to.
    pub rollback_slot: Slot,
    /// Version of the candidate slot.
    pub candidate_version: Version,
    /// Boot attempts already started.
    pub attempts: u8,
}

/// Persistent boot metadata for A/B slots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootMetadata {
    /// Active healthy slot.
    pub active_slot: Slot,
    /// Previous healthy slot, if any.
    pub previous_slot: Option<Slot>,
    /// Candidate activation awaiting health confirmation.
    pub pending: Option<PendingUpdate>,
}

impl BootMetadata {
    /// Initial metadata with slot A active and no previous/pending slot.
    pub const fn initial() -> Self {
        Self {
            active_slot: Slot::A,
            previous_slot: None,
            pending: None,
        }
    }
}

/// Result of staging an update into the inactive slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StagedUpdate {
    /// Slot that received the files.
    pub slot: Slot,
    /// Number of files staged and verified.
    pub files: u32,
    /// Total staged bytes.
    pub bytes: u64,
    /// Verified bundle SHA-256 digest.
    pub digest: [u8; 32],
}

/// Boot decision returned by [`next_boot`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiskBootDecision {
    /// Attempt the staged candidate slot.
    AttemptSlot {
        /// Candidate slot.
        slot: Slot,
        /// Rollback slot.
        rollback_slot: Slot,
        /// Attempt number starting at 1.
        attempt: u8,
    },
    /// Candidate failed and the boot path must use the known-good slot.
    RollbackToSlot {
        /// Known-good slot to boot.
        slot: Slot,
        /// Failed candidate slot.
        failed_slot: Slot,
    },
}

/// Outcome of an explicit previous-slot rollback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RollbackResult {
    /// Newly active slot.
    pub active_slot: Slot,
    /// Failed or replaced slot retained as previous.
    pub failed_slot: Slot,
}

/// Update disk operation errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateDiskError {
    /// Storage operation failed.
    Storage(SlotStorageError),
    /// Bundle has no files or too many files.
    InvalidBundle,
    /// A bundle path is invalid or duplicated.
    InvalidPath,
    /// Bundle digest does not match the verified metadata hash.
    HashMismatch,
    /// Supplied signature verifier rejected the bundle.
    SignatureRejected,
    /// Target/rollback slot does not match the active slot policy.
    InvalidSlot,
    /// Read-back verification of staged files failed.
    VerificationFailed,
    /// Boot metadata is corrupt or inconsistent.
    MetadataCorrupt,
    /// No pending update exists to boot.
    NoPendingUpdate,
    /// No previous healthy slot is available for rollback.
    NoPreviousSlot,
    /// Explicit confirmation was not supplied for rollback.
    ConfirmationRequired,
    /// Candidate version does not match the pending activation.
    VersionMismatch,
}

impl UpdateDiskError {
    /// Short diagnostic text.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::Storage(error) => error.description(),
            Self::InvalidBundle => "the update bundle is empty or too large",
            Self::InvalidPath => "an update path is invalid or duplicated",
            Self::HashMismatch => "the update payload hash does not match",
            Self::SignatureRejected => "the update signature was rejected",
            Self::InvalidSlot => "the update slot layout does not match the active slot",
            Self::VerificationFailed => "staged update read-back verification failed",
            Self::MetadataCorrupt => "boot metadata is corrupt or inconsistent",
            Self::NoPendingUpdate => "no pending update exists",
            Self::NoPreviousSlot => "no previous healthy slot is available",
            Self::ConfirmationRequired => "explicit rollback confirmation is required",
            Self::VersionMismatch => "pending update version does not match",
        }
    }
}

impl From<SlotStorageError> for UpdateDiskError {
    fn from(error: SlotStorageError) -> Self {
        Self::Storage(error)
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn path_is_valid(path: &str) -> bool {
    path.starts_with('/')
        && path.len() > 1
        && path.len() <= MAX_BUNDLE_PATH_BYTES
        && !path.ends_with('/')
        && !path.contains("//")
        && !path.split('/').any(|part| part == "." || part == "..")
        && path
            .bytes()
            .all(|b| (0x20..0x7f).contains(&b) && b != b'\\')
}

fn slot_code(slot: Slot) -> u8 {
    match slot {
        Slot::A => 0,
        Slot::B => 1,
    }
}

fn slot_from_code(code: u8) -> Option<Slot> {
    match code {
        0 => Some(Slot::A),
        1 => Some(Slot::B),
        _ => None,
    }
}

/// Serializes boot metadata into the fixed 128-byte record.
pub fn encode_boot_metadata(metadata: &BootMetadata) -> [u8; BOOT_METADATA_BYTES] {
    let mut record = [0u8; BOOT_METADATA_BYTES];
    record[..8].copy_from_slice(BOOT_MAGIC);
    record[8..12].copy_from_slice(&BOOT_VERSION.to_le_bytes());
    record[12] = slot_code(metadata.active_slot);
    record[13] = match metadata.previous_slot {
        None => 0,
        Some(Slot::A) => 1,
        Some(Slot::B) => 2,
    };
    match metadata.pending {
        Some(pending) => {
            record[14] = 1;
            record[15] = pending.attempts;
            record[16] = slot_code(pending.candidate_slot);
            record[17] = slot_code(pending.rollback_slot);
            record[18..20].copy_from_slice(&pending.candidate_version.major.to_le_bytes());
            record[20..22].copy_from_slice(&pending.candidate_version.minor.to_le_bytes());
            record[22..24].copy_from_slice(&pending.candidate_version.patch.to_le_bytes());
        }
        None => {
            record[14] = 0;
        }
    }
    let checksum = crc32(&record[..BOOT_CRC_OFFSET]);
    record[BOOT_CRC_OFFSET..].copy_from_slice(&checksum.to_le_bytes());
    record
}

/// Decodes and validates a boot metadata record. All-zero means initial state.
pub fn decode_boot_metadata(
    record: &[u8; BOOT_METADATA_BYTES],
) -> Result<BootMetadata, UpdateDiskError> {
    if record.iter().all(|byte| *byte == 0) {
        return Ok(BootMetadata::initial());
    }
    if &record[..8] != BOOT_MAGIC {
        return Err(UpdateDiskError::MetadataCorrupt);
    }
    let version = u32::from_le_bytes([record[8], record[9], record[10], record[11]]);
    if version != BOOT_VERSION {
        return Err(UpdateDiskError::MetadataCorrupt);
    }
    let checksum = u32::from_le_bytes([
        record[BOOT_CRC_OFFSET],
        record[BOOT_CRC_OFFSET + 1],
        record[BOOT_CRC_OFFSET + 2],
        record[BOOT_CRC_OFFSET + 3],
    ]);
    if crc32(&record[..BOOT_CRC_OFFSET]) != checksum {
        return Err(UpdateDiskError::MetadataCorrupt);
    }
    let active_slot = slot_from_code(record[12]).ok_or(UpdateDiskError::MetadataCorrupt)?;
    let previous_slot = match record[13] {
        0 => None,
        1 => Some(Slot::A),
        2 => Some(Slot::B),
        _ => return Err(UpdateDiskError::MetadataCorrupt),
    };
    if previous_slot == Some(active_slot) {
        return Err(UpdateDiskError::MetadataCorrupt);
    }
    let pending = match record[14] {
        0 => None,
        1 => {
            let attempts = record[15];
            let candidate_slot =
                slot_from_code(record[16]).ok_or(UpdateDiskError::MetadataCorrupt)?;
            let rollback_slot =
                slot_from_code(record[17]).ok_or(UpdateDiskError::MetadataCorrupt)?;
            if candidate_slot == active_slot
                || rollback_slot != active_slot
                || attempts > MAX_BOOT_ATTEMPTS + 1
            {
                return Err(UpdateDiskError::MetadataCorrupt);
            }
            let major = u16::from_le_bytes([record[18], record[19]]);
            let minor = u16::from_le_bytes([record[20], record[21]]);
            let patch = u16::from_le_bytes([record[22], record[23]]);
            Some(PendingUpdate {
                candidate_slot,
                rollback_slot,
                candidate_version: Version::new(major, minor, patch),
                attempts,
            })
        }
        _ => return Err(UpdateDiskError::MetadataCorrupt),
    };
    Ok(BootMetadata {
        active_slot,
        previous_slot,
        pending,
    })
}

/// Loads boot metadata, validating its CRC and slot consistency.
pub fn load_boot_metadata<S: SlotStorage>(
    storage: &mut S,
) -> Result<BootMetadata, UpdateDiskError> {
    let mut record = [0u8; BOOT_METADATA_BYTES];
    storage.read_boot_metadata(&mut record)?;
    decode_boot_metadata(&record)
}

/// Writes and flushes one validated boot metadata record.
pub fn store_boot_metadata<S: SlotStorage>(
    storage: &mut S,
    metadata: &BootMetadata,
) -> Result<(), UpdateDiskError> {
    if metadata.previous_slot == Some(metadata.active_slot) {
        return Err(UpdateDiskError::MetadataCorrupt);
    }
    if let Some(pending) = metadata.pending
        && (pending.candidate_slot == metadata.active_slot
            || pending.rollback_slot != metadata.active_slot
            || pending.attempts > MAX_BOOT_ATTEMPTS)
    {
        return Err(UpdateDiskError::MetadataCorrupt);
    }
    let record = encode_boot_metadata(metadata);
    let decoded = decode_boot_metadata(&record)?;
    if decoded != *metadata {
        return Err(UpdateDiskError::MetadataCorrupt);
    }
    storage.write_boot_metadata(&record)?;
    storage.flush()?;
    Ok(())
}

/// Initializes boot metadata with one active healthy slot and no pending slot.
pub fn init_boot_metadata<S: SlotStorage>(
    storage: &mut S,
    active_slot: Slot,
) -> Result<BootMetadata, UpdateDiskError> {
    let metadata = BootMetadata {
        active_slot,
        previous_slot: None,
        pending: None,
    };
    store_boot_metadata(storage, &metadata)?;
    Ok(metadata)
}

/// Computes the canonical SHA-256 digest over an ordered bundle file list.
///
/// Each entry contributes its path bytes, data length (u32 LE) and the SHA-256
/// digest of its contents. Files are ordered as supplied; callers must pass
/// the same order when verifying the signed metadata digest.
pub fn compute_bundle_digest(files: &[BundleFile<'_>]) -> Result<[u8; 32], UpdateDiskError> {
    if files.is_empty() || files.len() > MAX_BUNDLE_FILES {
        return Err(UpdateDiskError::InvalidBundle);
    }
    // 8 domain bytes + 16 * (2 + 64 + 4 + 32) = 1640 bytes max.
    let mut summary = [0u8; 8 + MAX_BUNDLE_FILES * (2 + MAX_BUNDLE_PATH_BYTES + 4 + 32)];
    summary[..8].copy_from_slice(b"NOVIDUP1");
    let mut length = 8usize;
    for (index, file) in files.iter().enumerate() {
        if !path_is_valid(file.path) {
            return Err(UpdateDiskError::InvalidPath);
        }
        for prior in &files[..index] {
            if prior.path == file.path {
                return Err(UpdateDiskError::InvalidPath);
            }
        }
        let path_bytes = file.path.as_bytes();
        summary[length..length + 2].copy_from_slice(&(path_bytes.len() as u16).to_le_bytes());
        length += 2;
        summary[length..length + path_bytes.len()].copy_from_slice(path_bytes);
        length += path_bytes.len();
        let data_len =
            u32::try_from(file.data.len()).map_err(|_| UpdateDiskError::InvalidBundle)?;
        summary[length..length + 4].copy_from_slice(&data_len.to_le_bytes());
        length += 4;
        let digest = Digest32::compute(file.data);
        summary[length..length + 32].copy_from_slice(digest.as_bytes());
        length += 32;
    }
    let total = Digest32::compute(&summary[..length]);
    Ok(*total.as_bytes())
}

fn verify_staged_file<S: SlotStorage>(
    storage: &mut S,
    slot: Slot,
    file: &BundleFile<'_>,
) -> Result<(), UpdateDiskError> {
    let expected_len = file.data.len() as u64;
    if storage.file_len(slot, file.path)? != expected_len {
        return Err(UpdateDiskError::VerificationFailed);
    }
    let mut offset = 0u64;
    let mut chunk = [0u8; VERIFY_CHUNK_BYTES];
    while offset < expected_len {
        let read = storage.read_file_chunk(slot, file.path, offset, &mut chunk)?;
        if read == 0 {
            return Err(UpdateDiskError::VerificationFailed);
        }
        let start = usize::try_from(offset).map_err(|_| UpdateDiskError::VerificationFailed)?;
        let end = start
            .checked_add(read)
            .ok_or(UpdateDiskError::VerificationFailed)?;
        if end > file.data.len() || chunk[..read] != file.data[start..end] {
            return Err(UpdateDiskError::VerificationFailed);
        }
        offset = offset
            .checked_add(read as u64)
            .ok_or(UpdateDiskError::VerificationFailed)?;
    }
    let mut probe = [0u8; 1];
    if storage.read_file_chunk(slot, file.path, expected_len, &mut probe)? != 0 {
        return Err(UpdateDiskError::VerificationFailed);
    }
    Ok(())
}

/// Stages and verifies a verified update into the inactive slot.
///
/// Signature verification is delegated to `verify_signature`, which receives
/// the computed bundle digest. A rejection or hash mismatch writes no file.
/// On a write or verification failure, every file written by this call is
/// removed and the boot metadata/active slot are untouched.
pub fn stage_update<S, F>(
    storage: &mut S,
    active_slot: Slot,
    update: &VerifiedUpdate<'_>,
    files: &[BundleFile<'_>],
    verify_signature: F,
) -> Result<StagedUpdate, UpdateDiskError>
where
    S: SlotStorage,
    F: FnOnce(&[u8; 32]) -> Result<(), ()>,
{
    if update.target_slot == active_slot || update.rollback_slot != active_slot {
        return Err(UpdateDiskError::InvalidSlot);
    }
    let metadata = load_boot_metadata(storage)?;
    if metadata.active_slot != active_slot {
        return Err(UpdateDiskError::InvalidSlot);
    }
    let digest = compute_bundle_digest(files)?;
    let expected = Digest32(update.sha256);
    if !Digest32(digest).equals_constant_time(&expected) {
        return Err(UpdateDiskError::HashMismatch);
    }
    verify_signature(&digest).map_err(|_| UpdateDiskError::SignatureRejected)?;

    let target = update.target_slot;
    let mut bytes = 0u64;
    let mut written: [Option<&str>; MAX_BUNDLE_FILES] = [None; MAX_BUNDLE_FILES];
    let mut written_count = 0usize;
    let stage_result = (|| -> Result<(), UpdateDiskError> {
        for file in files {
            storage.write_file(target, file.path, file.data)?;
            if written_count < written.len() {
                written[written_count] = Some(file.path);
                written_count += 1;
            }
            bytes = bytes
                .checked_add(file.data.len() as u64)
                .ok_or(UpdateDiskError::InvalidBundle)?;
        }
        storage.flush()?;
        for file in files {
            verify_staged_file(storage, target, file)?;
        }
        Ok(())
    })();
    if let Err(error) = stage_result {
        for path in written.iter().take(written_count).flatten() {
            let _ = storage.remove_file(target, path);
        }
        let _ = storage.flush();
        return Err(error);
    }
    Ok(StagedUpdate {
        slot: target,
        files: files.len() as u32,
        bytes,
        digest,
    })
}

/// Records a pending candidate activation without marking the slot healthy.
pub fn activate_update<S: SlotStorage>(
    storage: &mut S,
    active_slot: Slot,
    candidate: &VerifiedUpdate<'_>,
) -> Result<BootMetadata, UpdateDiskError> {
    if candidate.target_slot == active_slot || candidate.rollback_slot != active_slot {
        return Err(UpdateDiskError::InvalidSlot);
    }
    let mut metadata = load_boot_metadata(storage)?;
    if metadata.active_slot != active_slot {
        return Err(UpdateDiskError::InvalidSlot);
    }
    metadata.pending = Some(PendingUpdate {
        candidate_slot: candidate.target_slot,
        rollback_slot: active_slot,
        candidate_version: candidate.version,
        attempts: 0,
    });
    store_boot_metadata(storage, &metadata)?;
    Ok(metadata)
}

/// Decides what the next boot should do, updating attempt/rollback metadata.
///
/// A pending candidate gets one attempt. A second boot without health marking
/// rolls back automatically to the previous healthy slot with no loop.
pub fn next_boot<S: SlotStorage>(storage: &mut S) -> Result<DiskBootDecision, UpdateDiskError> {
    let mut metadata = load_boot_metadata(storage)?;
    let Some(pending) = metadata.pending else {
        return Err(UpdateDiskError::NoPendingUpdate);
    };
    if pending.attempts >= MAX_BOOT_ATTEMPTS {
        metadata.active_slot = pending.rollback_slot;
        metadata.previous_slot = Some(pending.candidate_slot);
        metadata.pending = None;
        store_boot_metadata(storage, &metadata)?;
        return Ok(DiskBootDecision::RollbackToSlot {
            slot: pending.rollback_slot,
            failed_slot: pending.candidate_slot,
        });
    }
    let attempt = pending.attempts.saturating_add(1);
    metadata.pending = Some(PendingUpdate {
        attempts: attempt,
        ..pending
    });
    store_boot_metadata(storage, &metadata)?;
    Ok(DiskBootDecision::AttemptSlot {
        slot: pending.candidate_slot,
        rollback_slot: pending.rollback_slot,
        attempt,
    })
}

/// Marks the attempted candidate healthy and makes it the active slot.
pub fn mark_boot_healthy<S: SlotStorage>(
    storage: &mut S,
    version: Version,
) -> Result<BootMetadata, UpdateDiskError> {
    let mut metadata = load_boot_metadata(storage)?;
    let Some(pending) = metadata.pending else {
        return Err(UpdateDiskError::NoPendingUpdate);
    };
    if pending.attempts == 0 {
        return Err(UpdateDiskError::NoPendingUpdate);
    }
    if pending.candidate_version != version {
        return Err(UpdateDiskError::VersionMismatch);
    }
    metadata.active_slot = pending.candidate_slot;
    metadata.previous_slot = Some(pending.rollback_slot);
    metadata.pending = None;
    store_boot_metadata(storage, &metadata)?;
    Ok(metadata)
}

/// Explicitly rolls back from the active slot to the previous healthy slot.
pub fn rollback_previous<S: SlotStorage>(
    storage: &mut S,
    confirmed: bool,
) -> Result<RollbackResult, UpdateDiskError> {
    if !confirmed {
        return Err(UpdateDiskError::ConfirmationRequired);
    }
    let mut metadata = load_boot_metadata(storage)?;
    if metadata.pending.is_some() {
        return Err(UpdateDiskError::MetadataCorrupt);
    }
    let Some(previous) = metadata.previous_slot else {
        return Err(UpdateDiskError::NoPreviousSlot);
    };
    if previous == metadata.active_slot {
        return Err(UpdateDiskError::MetadataCorrupt);
    }
    let failed = metadata.active_slot;
    metadata.active_slot = previous;
    metadata.previous_slot = Some(failed);
    store_boot_metadata(storage, &metadata)?;
    Ok(RollbackResult {
        active_slot: previous,
        failed_slot: failed,
    })
}

/// Reads a whole file through the chunk API into `out`.
pub fn read_file_all<S: SlotStorage>(
    storage: &mut S,
    slot: Slot,
    path: &str,
    out: &mut [u8],
) -> Result<usize, SlotStorageError> {
    let length = storage.file_len(slot, path)?;
    if length > out.len() as u64 {
        return Err(SlotStorageError::BufferTooSmall);
    }
    let mut offset = 0u64;
    while offset < length {
        let read = storage.read_file_chunk(slot, path, offset, &mut out[offset as usize..])?;
        if read == 0 {
            return Err(SlotStorageError::Corrupt);
        }
        offset += read as u64;
    }
    Ok(length as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::version::{Channel, Version};
    use std::collections::BTreeMap;
    use std::string::{String, ToString};
    use std::vec::Vec;

    struct MemorySlots {
        files: [BTreeMap<String, Vec<u8>>; 2],
        metadata: [u8; BOOT_METADATA_BYTES],
        fail_after_writes: Option<usize>,
        writes: usize,
        flushes: usize,
    }

    impl MemorySlots {
        fn new() -> Self {
            Self {
                files: [BTreeMap::new(), BTreeMap::new()],
                metadata: [0u8; BOOT_METADATA_BYTES],
                fail_after_writes: None,
                writes: 0,
                flushes: 0,
            }
        }

        fn slot_index(slot: Slot) -> usize {
            slot_code(slot) as usize
        }
    }

    impl SlotStorage for MemorySlots {
        fn write_file(
            &mut self,
            slot: Slot,
            path: &str,
            data: &[u8],
        ) -> Result<(), SlotStorageError> {
            if !path_is_valid(path) {
                return Err(SlotStorageError::InvalidArgument);
            }
            self.writes += 1;
            if let Some(limit) = self.fail_after_writes
                && self.writes > limit
            {
                return Err(SlotStorageError::Io);
            }
            self.files[Self::slot_index(slot)].insert(path.to_string(), data.to_vec());
            Ok(())
        }

        fn read_file_chunk(
            &mut self,
            slot: Slot,
            path: &str,
            offset: u64,
            out: &mut [u8],
        ) -> Result<usize, SlotStorageError> {
            let file = self.files[Self::slot_index(slot)]
                .get(path)
                .ok_or(SlotStorageError::NotFound)?;
            let start = usize::try_from(offset).map_err(|_| SlotStorageError::InvalidArgument)?;
            if start >= file.len() {
                return Ok(0);
            }
            let take = (file.len() - start).min(out.len());
            out[..take].copy_from_slice(&file[start..start + take]);
            Ok(take)
        }

        fn file_len(&mut self, slot: Slot, path: &str) -> Result<u64, SlotStorageError> {
            self.files[Self::slot_index(slot)]
                .get(path)
                .map(|data| data.len() as u64)
                .ok_or(SlotStorageError::NotFound)
        }

        fn remove_file(&mut self, slot: Slot, path: &str) -> Result<(), SlotStorageError> {
            self.files[Self::slot_index(slot)]
                .remove(path)
                .map(|_| ())
                .ok_or(SlotStorageError::NotFound)
        }

        fn read_boot_metadata(
            &mut self,
            out: &mut [u8; BOOT_METADATA_BYTES],
        ) -> Result<(), SlotStorageError> {
            *out = self.metadata;
            Ok(())
        }

        fn write_boot_metadata(
            &mut self,
            data: &[u8; BOOT_METADATA_BYTES],
        ) -> Result<(), SlotStorageError> {
            self.metadata = *data;
            Ok(())
        }

        fn flush(&mut self) -> Result<(), SlotStorageError> {
            self.flushes += 1;
            Ok(())
        }
    }

    const HASH: [u8; 32] = [0x5a; 32];

    fn verified(files: &[BundleFile<'_>]) -> VerifiedUpdate<'static> {
        let digest = compute_bundle_digest(files).unwrap();
        // The static lifetime is only for the test identifier; the digest is
        // copied into the struct at the call site below when needed.
        let _ = digest;
        VerifiedUpdate {
            id: "org.nova.os",
            version: Version::new(2, 0, 0),
            channel: Channel::Stable,
            target_slot: Slot::B,
            rollback_slot: Slot::A,
            required_space: 4096,
            migrations: 1,
            sequence: 7,
            expires_at: 2000,
            sha256: HASH,
        }
    }

    fn sample_files() -> [BundleFile<'static>; 2] {
        [
            BundleFile {
                path: "/system/supervisor.nexe",
                data: b"supervisor-payload",
            },
            BundleFile {
                path: "/system/settings.default",
                data: b"locale=en-US\n",
            },
        ]
    }

    fn verified_for(files: &[BundleFile<'_>]) -> VerifiedUpdate<'static> {
        let digest = compute_bundle_digest(files).unwrap();
        VerifiedUpdate {
            sha256: digest,
            ..verified(files)
        }
    }

    #[test]
    fn metadata_roundtrip_and_tamper_rejection() {
        let mut metadata = BootMetadata::initial();
        metadata.previous_slot = Some(Slot::A);
        // previous == active is invalid.
        assert_eq!(
            store_boot_metadata(&mut MemorySlots::new(), &metadata),
            Err(UpdateDiskError::MetadataCorrupt)
        );
        metadata.active_slot = Slot::A;
        metadata.previous_slot = None;
        metadata.pending = Some(PendingUpdate {
            candidate_slot: Slot::B,
            rollback_slot: Slot::A,
            candidate_version: Version::new(2, 1, 3),
            attempts: 1,
        });
        let mut storage = MemorySlots::new();
        store_boot_metadata(&mut storage, &metadata).unwrap();
        assert_eq!(load_boot_metadata(&mut storage).unwrap(), metadata);
        storage.metadata[40] ^= 0x55;
        assert_eq!(
            load_boot_metadata(&mut storage),
            Err(UpdateDiskError::MetadataCorrupt)
        );
    }

    #[test]
    fn full_stage_activate_boot_and_mark_healthy_flow() {
        let mut storage = MemorySlots::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        let files = sample_files();
        let update = verified_for(&files);
        let mut signature_seen = false;
        let staged = stage_update(&mut storage, Slot::A, &update, &files, |digest| {
            signature_seen = *digest == update.sha256;
            if signature_seen { Ok(()) } else { Err(()) }
        })
        .unwrap();
        assert!(signature_seen);
        assert_eq!(staged.slot, Slot::B);
        assert_eq!(staged.files, 2);
        assert_eq!(staged.bytes, 18 + 13);
        assert_eq!(staged.digest, update.sha256);
        // Active slot A untouched; staged files in B.
        assert_eq!(
            storage.file_len(Slot::A, "/system/supervisor.nexe"),
            Err(SlotStorageError::NotFound)
        );
        assert_eq!(
            storage
                .file_len(Slot::B, "/system/supervisor.nexe")
                .unwrap(),
            18
        );
        let activated = activate_update(&mut storage, Slot::A, &update).unwrap();
        assert_eq!(activated.pending.unwrap().candidate_slot, Slot::B);
        assert_eq!(activated.active_slot, Slot::A);
        assert_eq!(
            next_boot(&mut storage).unwrap(),
            DiskBootDecision::AttemptSlot {
                slot: Slot::B,
                rollback_slot: Slot::A,
                attempt: 1
            }
        );
        let healthy = mark_boot_healthy(&mut storage, update.version).unwrap();
        assert_eq!(healthy.active_slot, Slot::B);
        assert_eq!(healthy.previous_slot, Some(Slot::A));
        assert!(healthy.pending.is_none());
        // Remount metadata is durable.
        assert_eq!(load_boot_metadata(&mut storage).unwrap(), healthy);
        // Explicit rollback returns to A.
        assert_eq!(
            rollback_previous(&mut storage, false),
            Err(UpdateDiskError::ConfirmationRequired)
        );
        let rolled = rollback_previous(&mut storage, true).unwrap();
        assert_eq!(rolled.active_slot, Slot::A);
        assert_eq!(rolled.failed_slot, Slot::B);
    }

    #[test]
    fn bad_hash_and_rejected_signature_write_nothing() {
        let mut storage = MemorySlots::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        let files = sample_files();
        let mut update = verified_for(&files);
        update.sha256[0] ^= 0xff;
        assert_eq!(
            stage_update(&mut storage, Slot::A, &update, &files, |_| Ok(())),
            Err(UpdateDiskError::HashMismatch)
        );
        assert!(storage.files[1].is_empty());
        assert!(storage.files[0].is_empty());
        let update = verified_for(&files);
        assert_eq!(
            stage_update(&mut storage, Slot::A, &update, &files, |_| Err(())),
            Err(UpdateDiskError::SignatureRejected)
        );
        assert!(storage.files[1].is_empty());
        // Wrong slot layout.
        let mut wrong = update;
        wrong.target_slot = Slot::A;
        assert_eq!(
            stage_update(&mut storage, Slot::A, &wrong, &files, |_| Ok(())),
            Err(UpdateDiskError::InvalidSlot)
        );
    }

    #[test]
    fn interrupted_staging_is_cleaned_up_and_active_slot_unchanged() {
        let mut storage = MemorySlots::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        let files = sample_files();
        let update = verified_for(&files);
        // Allow the metadata write? Staging writes two files; fail on second.
        storage.fail_after_writes = Some(1);
        let error = stage_update(&mut storage, Slot::A, &update, &files, |_| Ok(())).unwrap_err();
        assert_eq!(error, UpdateDiskError::Storage(SlotStorageError::Io));
        assert!(
            storage.files[1].is_empty(),
            "partial stage files must be removed"
        );
        let metadata = load_boot_metadata(&mut storage).unwrap();
        assert_eq!(metadata.active_slot, Slot::A);
        assert!(metadata.pending.is_none());
        // Retry succeeds.
        storage.fail_after_writes = None;
        assert!(stage_update(&mut storage, Slot::A, &update, &files, |_| Ok(())).is_ok());
    }

    #[test]
    fn failed_candidate_boot_rolls_back_without_looping() {
        let mut storage = MemorySlots::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        let files = sample_files();
        let update = verified_for(&files);
        stage_update(&mut storage, Slot::A, &update, &files, |_| Ok(())).unwrap();
        activate_update(&mut storage, Slot::A, &update).unwrap();
        assert!(matches!(
            next_boot(&mut storage).unwrap(),
            DiskBootDecision::AttemptSlot {
                slot: Slot::B,
                attempt: 1,
                ..
            }
        ));
        // System never reports healthy; next boot rolls back and clears pending.
        assert_eq!(
            next_boot(&mut storage).unwrap(),
            DiskBootDecision::RollbackToSlot {
                slot: Slot::A,
                failed_slot: Slot::B
            }
        );
        let metadata = load_boot_metadata(&mut storage).unwrap();
        assert_eq!(metadata.active_slot, Slot::A);
        assert_eq!(metadata.previous_slot, Some(Slot::B));
        assert!(metadata.pending.is_none());
        assert_eq!(
            next_boot(&mut storage),
            Err(UpdateDiskError::NoPendingUpdate)
        );
    }

    #[test]
    fn readback_corruption_is_detected_and_stage_cleaned() {
        struct Corrupting(MemorySlots);
        impl SlotStorage for Corrupting {
            fn write_file(
                &mut self,
                slot: Slot,
                path: &str,
                data: &[u8],
            ) -> Result<(), SlotStorageError> {
                let mut altered = data.to_vec();
                if path.ends_with("settings.default") {
                    altered[0] ^= 0xff;
                }
                self.0.write_file(slot, path, &altered)
            }
            fn read_file_chunk(
                &mut self,
                slot: Slot,
                path: &str,
                offset: u64,
                out: &mut [u8],
            ) -> Result<usize, SlotStorageError> {
                self.0.read_file_chunk(slot, path, offset, out)
            }
            fn file_len(&mut self, slot: Slot, path: &str) -> Result<u64, SlotStorageError> {
                self.0.file_len(slot, path)
            }
            fn remove_file(&mut self, slot: Slot, path: &str) -> Result<(), SlotStorageError> {
                self.0.remove_file(slot, path)
            }
            fn read_boot_metadata(
                &mut self,
                out: &mut [u8; BOOT_METADATA_BYTES],
            ) -> Result<(), SlotStorageError> {
                self.0.read_boot_metadata(out)
            }
            fn write_boot_metadata(
                &mut self,
                data: &[u8; BOOT_METADATA_BYTES],
            ) -> Result<(), SlotStorageError> {
                self.0.write_boot_metadata(data)
            }
            fn flush(&mut self) -> Result<(), SlotStorageError> {
                self.0.flush()
            }
        }
        let mut storage = Corrupting(MemorySlots::new());
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        let files = sample_files();
        let update = verified_for(&files);
        assert_eq!(
            stage_update(&mut storage, Slot::A, &update, &files, |_| Ok(())),
            Err(UpdateDiskError::VerificationFailed)
        );
        assert!(storage.0.files[1].is_empty());
    }

    #[test]
    fn version_mismatch_and_missing_previous_rollback_fail_closed() {
        let mut storage = MemorySlots::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        assert_eq!(
            rollback_previous(&mut storage, true),
            Err(UpdateDiskError::NoPreviousSlot)
        );
        assert_eq!(
            mark_boot_healthy(&mut storage, Version::new(1, 0, 0)),
            Err(UpdateDiskError::NoPendingUpdate)
        );
        let files = sample_files();
        let update = verified_for(&files);
        stage_update(&mut storage, Slot::A, &update, &files, |_| Ok(())).unwrap();
        activate_update(&mut storage, Slot::A, &update).unwrap();
        next_boot(&mut storage).unwrap();
        assert_eq!(
            mark_boot_healthy(&mut storage, Version::new(9, 9, 9)),
            Err(UpdateDiskError::VersionMismatch)
        );
        assert_eq!(
            read_file_all(
                &mut storage,
                Slot::B,
                "/system/settings.default",
                &mut [0u8; 64]
            )
            .unwrap(),
            13
        );
    }

    #[test]
    fn bundle_digest_is_order_and_path_sensitive() {
        let a = BundleFile {
            path: "/a",
            data: b"one",
        };
        let b = BundleFile {
            path: "/b",
            data: b"two",
        };
        let d1 = compute_bundle_digest(&[a, b]).unwrap();
        let d2 = compute_bundle_digest(&[b, a]).unwrap();
        assert_ne!(d1, d2);
        assert_eq!(
            compute_bundle_digest(&[]),
            Err(UpdateDiskError::InvalidBundle)
        );
        assert_eq!(
            compute_bundle_digest(&[a, a]),
            Err(UpdateDiskError::InvalidPath)
        );
        assert_eq!(
            UpdateDiskError::HashMismatch.description(),
            "the update payload hash does not match"
        );
    }

    #[test]
    fn successful_update_persists_across_remount_and_preserves_user_data() {
        let mut storage = MemorySlots::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        storage
            .write_file(Slot::A, "/users/alice/notes.txt", b"keep this user data")
            .unwrap();
        storage
            .write_file(Slot::A, "/system/settings.snapshot", b"theme=dark\n")
            .unwrap();
        let files = sample_files();
        let update = verified_for(&files);
        let staged = stage_update(&mut storage, Slot::A, &update, &files, |_| Ok(())).unwrap();
        assert_eq!(staged.slot, Slot::B);
        assert_eq!(staged.files, 2);
        assert!(storage.flushes > 0);

        activate_update(&mut storage, Slot::A, &update).unwrap();
        assert_eq!(
            next_boot(&mut storage).unwrap(),
            DiskBootDecision::AttemptSlot {
                slot: Slot::B,
                rollback_slot: Slot::A,
                attempt: 1
            }
        );
        let healthy = mark_boot_healthy(&mut storage, update.version).unwrap();
        assert_eq!(healthy.active_slot, Slot::B);
        assert_eq!(healthy.previous_slot, Some(Slot::A));
        assert!(healthy.pending.is_none());

        // A fresh metadata load models a reboot with no in-memory state.
        assert_eq!(load_boot_metadata(&mut storage).unwrap(), healthy);
        let mut output = [0u8; 64];
        let length =
            read_file_all(&mut storage, Slot::A, "/users/alice/notes.txt", &mut output).unwrap();
        assert_eq!(&output[..length], b"keep this user data");
        let length = read_file_all(
            &mut storage,
            Slot::A,
            "/system/settings.snapshot",
            &mut output,
        )
        .unwrap();
        assert_eq!(&output[..length], b"theme=dark\n");
        let length = read_file_all(
            &mut storage,
            Slot::B,
            "/system/supervisor.nexe",
            &mut output,
        )
        .unwrap();
        assert_eq!(&output[..length], b"supervisor-payload");
        assert_eq!(
            storage.file_len(Slot::A, "/system/supervisor.nexe"),
            Err(SlotStorageError::NotFound),
            "staging must not overwrite the active slot"
        );

        let rolled = rollback_previous(&mut storage, true).unwrap();
        assert_eq!(rolled.active_slot, Slot::A);
        assert_eq!(rolled.failed_slot, Slot::B);
        let length =
            read_file_all(&mut storage, Slot::A, "/users/alice/notes.txt", &mut output).unwrap();
        assert_eq!(&output[..length], b"keep this user data");
    }

    #[test]
    fn interrupted_stage_and_failed_candidate_roll_back_without_losing_active_data() {
        let mut storage = MemorySlots::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        storage
            .write_file(Slot::A, "/users/alice/notes.txt", b"persistent notes")
            .unwrap();
        storage
            .write_file(Slot::A, "/system/settings.snapshot", b"scale=100\n")
            .unwrap();
        let files = sample_files();
        let update = verified_for(&files);

        // Power loss during the second staged file: rollback removes the
        // first partial file and leaves active slot A and metadata untouched.
        let baseline_writes = storage.writes;
        storage.fail_after_writes = Some(baseline_writes + 1);
        assert_eq!(
            stage_update(&mut storage, Slot::A, &update, &files, |_| Ok(())),
            Err(UpdateDiskError::Storage(SlotStorageError::Io))
        );
        assert!(storage.files[1].is_empty());
        let after_interrupt = load_boot_metadata(&mut storage).unwrap();
        assert_eq!(after_interrupt.active_slot, Slot::A);
        assert!(after_interrupt.pending.is_none());
        let mut output = [0u8; 64];
        let length =
            read_file_all(&mut storage, Slot::A, "/users/alice/notes.txt", &mut output).unwrap();
        assert_eq!(&output[..length], b"persistent notes");

        // Retry succeeds, the candidate gets one boot attempt, then the next
        // boot rolls back automatically when the candidate never turns healthy.
        storage.fail_after_writes = None;
        stage_update(&mut storage, Slot::A, &update, &files, |_| Ok(())).unwrap();
        activate_update(&mut storage, Slot::A, &update).unwrap();
        assert_eq!(
            next_boot(&mut storage).unwrap(),
            DiskBootDecision::AttemptSlot {
                slot: Slot::B,
                rollback_slot: Slot::A,
                attempt: 1
            }
        );
        assert_eq!(
            next_boot(&mut storage).unwrap(),
            DiskBootDecision::RollbackToSlot {
                slot: Slot::A,
                failed_slot: Slot::B
            }
        );
        let recovered = load_boot_metadata(&mut storage).unwrap();
        assert_eq!(recovered.active_slot, Slot::A);
        assert_eq!(recovered.previous_slot, Some(Slot::B));
        assert!(recovered.pending.is_none());
        let length =
            read_file_all(&mut storage, Slot::A, "/users/alice/notes.txt", &mut output).unwrap();
        assert_eq!(&output[..length], b"persistent notes");
        let length = read_file_all(
            &mut storage,
            Slot::A,
            "/system/settings.snapshot",
            &mut output,
        )
        .unwrap();
        assert_eq!(&output[..length], b"scale=100\n");
        // No rollback loop: with no pending update the next boot fails closed.
        assert_eq!(
            next_boot(&mut storage),
            Err(UpdateDiskError::NoPendingUpdate)
        );
    }
}
