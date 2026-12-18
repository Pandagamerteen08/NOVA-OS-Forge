//! Concrete offline recovery operations over a bounded slot storage trait.
//!
//! This module executes the approved recovery actions that the policy core can
//! only describe: repairing boot files from trusted copies, running filesystem
//! verification/repair through a backend callback, switching back to the
//! previous healthy system slot, preserving/restoring a settings snapshot and
//! exporting/importing user files through a checksummed offline archive.
//!
//! Operations use [`nova_updates::storage::SlotStorage`] as the storage
//! boundary, so the same code works against disposable in-memory disks in
//! tests and the trusted recovery environment backend in the OS. The recovery
//! environment never uses the network. Every destructive operation requires
//! explicit confirmation; archives are validated before any file is written.

use nova_updates::Slot;
use nova_updates::storage::{
    BootMetadata, BundleFile, SlotStorage, SlotStorageError, load_boot_metadata, read_file_all,
    store_boot_metadata,
};

use crate::{
    RecoveryError, SLOT_RESTORE_CONFIRMATION_PHRASE, SlotRestoreOutcome, SystemSlot,
    plan_previous_slot_restore,
};

/// Maximum files in one offline recovery archive.
pub const MAX_ARCHIVE_FILES: usize = 16;
/// Maximum path length in one archive.
pub const MAX_ARCHIVE_PATH_BYTES: usize = 64;
/// Archive magic prefix.
pub const ARCHIVE_MAGIC: &[u8; 8] = b"NOVARCV1";
/// Archive format version.
pub const ARCHIVE_VERSION: u32 = 1;
/// Canonical path for the preserved settings snapshot.
pub const SETTINGS_SNAPSHOT_PATH: &str = "/system/settings.snapshot";

/// Filesystem verification and optional repair summary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FsRepairReport {
    /// A real check ran.
    pub checked: bool,
    /// Filesystem was consistent before repair.
    pub consistent_before: bool,
    /// A repair was attempted.
    pub repaired: bool,
    /// Filesystem is consistent after the operation.
    pub consistent_after: bool,
}

/// Backend-provided filesystem verify/repair operation.
pub trait RecoveryFileSystem {
    /// Checks `slot`; when `allow_repair` is true, performs a bounded repair.
    fn verify_and_repair(
        &mut self,
        slot: Slot,
        allow_repair: bool,
    ) -> Result<FsRepairReport, SlotStorageError>;
}

/// Recovery disk operation errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryDiskError {
    /// Slot storage failure.
    Storage(SlotStorageError),
    /// Update metadata failure while switching slots.
    Metadata(nova_updates::UpdateDiskError),
    /// Recovery policy rejection.
    Policy(RecoveryError),
    /// Explicit confirmation was not supplied.
    ConfirmationRequired,
    /// The repaired boot files did not verify.
    BootFilesRemainInvalid,
    /// Filesystem check or repair did not reach a consistent state.
    FilesystemNotConsistent,
    /// The previous slot was not marked healthy.
    PreviousSlotUnhealthy,
    /// Archive output buffer is too small.
    ArchiveTooSmall,
    /// Archive is malformed or truncated.
    ArchiveCorrupt,
    /// Archive checksum did not match.
    ArchiveChecksumMismatch,
    /// Restore would overwrite an existing file without confirmation.
    OverwriteConfirmationRequired,
    /// Settings snapshot read buffer is too small.
    BufferTooSmall,
    /// Output path argument is invalid.
    InvalidPath,
}

impl RecoveryDiskError {
    /// Short diagnostic text.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::Storage(error) => error.description(),
            Self::Metadata(error) => error.description(),
            Self::Policy(error) => match error {
                RecoveryError::SlotAlreadyActive => "the previous slot is already active",
                RecoveryError::SlotNotHealthy => "the previous slot is not healthy",
                RecoveryError::ConfirmationRequired => "explicit confirmation is required",
                RecoveryError::TypedPhraseMismatch => {
                    "the typed confirmation phrase does not match"
                }
                _ => "recovery policy rejected the action",
            },
            Self::ConfirmationRequired => "explicit confirmation is required",
            Self::BootFilesRemainInvalid => "boot files remain invalid after repair",
            Self::FilesystemNotConsistent => "the filesystem is not consistent after repair",
            Self::PreviousSlotUnhealthy => "the previous slot is not healthy",
            Self::ArchiveTooSmall => "the recovery archive output buffer is too small",
            Self::ArchiveCorrupt => "the recovery archive is malformed or truncated",
            Self::ArchiveChecksumMismatch => "the recovery archive checksum does not match",
            Self::OverwriteConfirmationRequired => "restore overwrite confirmation is required",
            Self::BufferTooSmall => "the output buffer is too small",
            Self::InvalidPath => "the recovery path is invalid",
        }
    }
}

impl From<SlotStorageError> for RecoveryDiskError {
    fn from(error: SlotStorageError) -> Self {
        Self::Storage(error)
    }
}

impl From<nova_updates::UpdateDiskError> for RecoveryDiskError {
    fn from(error: nova_updates::UpdateDiskError) -> Self {
        Self::Metadata(error)
    }
}

impl From<RecoveryError> for RecoveryDiskError {
    fn from(error: RecoveryError) -> Self {
        Self::Policy(error)
    }
}

fn path_is_valid(path: &str) -> bool {
    path.starts_with('/')
        && path.len() > 1
        && path.len() <= MAX_ARCHIVE_PATH_BYTES
        && !path.ends_with('/')
        && !path.contains("//")
        && !path.split('/').any(|part| part == "." || part == "..")
        && path
            .bytes()
            .all(|b| (0x20..0x7f).contains(&b) && b != b'\\')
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

fn same_slot_file<S: SlotStorage>(
    storage: &mut S,
    slot: Slot,
    path: &str,
    expected: &[u8],
) -> Result<bool, RecoveryDiskError> {
    match storage.file_len(slot, path) {
        Ok(length) => {
            if length != expected.len() as u64 {
                return Ok(false);
            }
        }
        Err(SlotStorageError::NotFound) => return Ok(false),
        Err(error) => return Err(RecoveryDiskError::Storage(error)),
    }
    let mut offset = 0usize;
    let mut chunk = [0u8; 512];
    while offset < expected.len() {
        let want = (expected.len() - offset).min(chunk.len());
        let read = storage.read_file_chunk(slot, path, offset as u64, &mut chunk[..want])?;
        if read != want || chunk[..read] != expected[offset..offset + read] {
            return Ok(false);
        }
        offset += read;
    }
    Ok(true)
}

/// Summary of boot-file repair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootFileRepairReport {
    /// Files checked.
    pub checked: u32,
    /// Files rewritten because they were missing or mismatched.
    pub repaired: u32,
    /// True when every file verified after repair.
    pub all_valid: bool,
    /// User data was not touched.
    pub data_preserved: bool,
}

/// Repairs boot files in the active slot from trusted copies.
///
/// Every expected file is compared byte-for-byte. Missing or mismatched files
/// are rewritten and then all files are read back to verify. Requires explicit
/// confirmation. Boot metadata must indicate a healthy active slot with no
/// pending boot attempt (offline recovery must not race a candidate boot).
pub fn repair_boot_files<S: SlotStorage>(
    storage: &mut S,
    expected_files: &[BundleFile<'_>],
    confirmed: bool,
) -> Result<BootFileRepairReport, RecoveryDiskError> {
    if !confirmed {
        return Err(RecoveryDiskError::ConfirmationRequired);
    }
    if expected_files.is_empty() || expected_files.len() > MAX_ARCHIVE_FILES {
        return Err(RecoveryDiskError::ArchiveCorrupt);
    }
    let metadata: BootMetadata = load_boot_metadata(storage)?;
    if metadata.pending.is_some() {
        return Err(RecoveryDiskError::Metadata(
            nova_updates::UpdateDiskError::MetadataCorrupt,
        ));
    }
    let slot = metadata.active_slot;
    let mut repaired = 0u32;
    for file in expected_files {
        if !path_is_valid(file.path) {
            return Err(RecoveryDiskError::InvalidPath);
        }
        if !same_slot_file(storage, slot, file.path, file.data)? {
            storage.write_file(slot, file.path, file.data)?;
            repaired += 1;
        }
    }
    storage.flush()?;
    for file in expected_files {
        if !same_slot_file(storage, slot, file.path, file.data)? {
            return Err(RecoveryDiskError::BootFilesRemainInvalid);
        }
    }
    Ok(BootFileRepairReport {
        checked: expected_files.len() as u32,
        repaired,
        all_valid: true,
        data_preserved: true,
    })
}

/// Summary of filesystem verification/repair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryFsReport {
    /// Slot checked.
    pub slot: Slot,
    /// Backend-provided evidence.
    pub evidence: FsRepairReport,
    /// User data was never reformatted or deleted.
    pub data_preserved: bool,
}

/// Runs filesystem verification and, when confirmed and requested, repair.
///
/// The backend must report a real check (`checked == true`). If repair was
/// requested, the final state must be consistent. No formatting or user-data
/// deletion is performed by this function.
pub fn verify_or_repair_filesystem<S: SlotStorage + RecoveryFileSystem>(
    storage: &mut S,
    confirmed: bool,
    allow_repair: bool,
) -> Result<RecoveryFsReport, RecoveryDiskError> {
    if allow_repair && !confirmed {
        return Err(RecoveryDiskError::ConfirmationRequired);
    }
    let metadata = load_boot_metadata(storage)?;
    if metadata.pending.is_some() {
        return Err(RecoveryDiskError::ConfirmationRequired);
    }
    let slot = metadata.active_slot;
    let evidence = storage.verify_and_repair(slot, allow_repair)?;
    if !evidence.checked || !evidence.consistent_after {
        return Err(RecoveryDiskError::FilesystemNotConsistent);
    }
    if allow_repair && !evidence.repaired && !evidence.consistent_before {
        return Err(RecoveryDiskError::FilesystemNotConsistent);
    }
    Ok(RecoveryFsReport {
        slot,
        evidence,
        data_preserved: true,
    })
}

fn slot_to_system(slot: Slot) -> SystemSlot {
    match slot {
        Slot::A => SystemSlot::A,
        Slot::B => SystemSlot::B,
    }
}

/// Restores the previous healthy system slot after explicit confirmation.
///
/// The previous slot must be reported healthy by the caller, the typed phrase
/// must match [`SLOT_RESTORE_CONFIRMATION_PHRASE`], and no candidate update may
/// be pending. Only boot metadata changes; user data and files are untouched.
pub fn restore_previous_slot<S: SlotStorage>(
    storage: &mut S,
    previous_slot_healthy: bool,
    explicit_confirmation: bool,
    typed_phrase: &str,
) -> Result<SlotRestoreOutcome, RecoveryDiskError> {
    let mut metadata = load_boot_metadata(storage)?;
    if metadata.pending.is_some() {
        return Err(RecoveryDiskError::Metadata(
            nova_updates::UpdateDiskError::MetadataCorrupt,
        ));
    }
    let Some(previous) = metadata.previous_slot else {
        return Err(RecoveryDiskError::PreviousSlotUnhealthy);
    };
    if !previous_slot_healthy {
        return Err(RecoveryDiskError::PreviousSlotUnhealthy);
    }
    let plan = plan_previous_slot_restore(
        slot_to_system(metadata.active_slot),
        slot_to_system(previous),
        previous_slot_healthy,
    )?;
    let outcome = plan.apply(crate::RepairConfirmation {
        explicit_confirmation,
        typed_phrase,
    })?;
    if typed_phrase != SLOT_RESTORE_CONFIRMATION_PHRASE {
        return Err(RecoveryDiskError::Policy(
            RecoveryError::TypedPhraseMismatch,
        ));
    }
    let failed = metadata.active_slot;
    metadata.active_slot = previous;
    metadata.previous_slot = Some(failed);
    store_boot_metadata(storage, &metadata)?;
    Ok(outcome)
}

/// Saves a settings snapshot to stable storage.
///
/// The caller supplies the serialized settings bytes; this function does not
/// interpret them and records no secrets beyond what the settings backend
/// already protects.
pub fn save_settings_snapshot<S: SlotStorage>(
    storage: &mut S,
    slot: Slot,
    settings_bytes: &[u8],
) -> Result<(), RecoveryDiskError> {
    if settings_bytes.is_empty() {
        return Err(RecoveryDiskError::ArchiveCorrupt);
    }
    storage.write_file(slot, SETTINGS_SNAPSHOT_PATH, settings_bytes)?;
    storage.flush()?;
    Ok(())
}

/// Reads a saved settings snapshot into `out`, returning its byte length.
pub fn load_settings_snapshot<S: SlotStorage>(
    storage: &mut S,
    slot: Slot,
    out: &mut [u8],
) -> Result<usize, RecoveryDiskError> {
    read_file_all(storage, slot, SETTINGS_SNAPSHOT_PATH, out).map_err(|error| match error {
        SlotStorageError::BufferTooSmall => RecoveryDiskError::BufferTooSmall,
        other => RecoveryDiskError::Storage(other),
    })
}

/// Report from exporting files to an offline archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExportReport {
    /// Files exported.
    pub files: u32,
    /// Total bytes written including archive headers and checksum.
    pub archive_bytes: u32,
    /// Total file payload bytes.
    pub payload_bytes: u32,
}

fn append_bytes(out: &mut [u8], length: &mut usize, bytes: &[u8]) -> Result<(), RecoveryDiskError> {
    let end = length
        .checked_add(bytes.len())
        .ok_or(RecoveryDiskError::ArchiveTooSmall)?;
    if end > out.len() {
        return Err(RecoveryDiskError::ArchiveTooSmall);
    }
    out[*length..end].copy_from_slice(bytes);
    *length = end;
    Ok(())
}

/// Exports slot files into a checksummed offline archive.
///
/// Archive layout (little-endian):
/// magic[8], version u32, count u32, then per file: path_len u16, path bytes,
/// data_len u32, data bytes; final u32 CRC32 over every preceding byte.
pub fn export_files<S: SlotStorage>(
    storage: &mut S,
    slot: Slot,
    paths: &[&str],
    out: &mut [u8],
) -> Result<ExportReport, RecoveryDiskError> {
    if paths.is_empty() || paths.len() > MAX_ARCHIVE_FILES {
        return Err(RecoveryDiskError::ArchiveCorrupt);
    }
    let mut length = 0usize;
    append_bytes(out, &mut length, ARCHIVE_MAGIC)?;
    append_bytes(out, &mut length, &ARCHIVE_VERSION.to_le_bytes())?;
    append_bytes(out, &mut length, &(paths.len() as u32).to_le_bytes())?;
    let mut payload_bytes = 0u32;
    for (index, path) in paths.iter().enumerate() {
        if !path_is_valid(path) {
            return Err(RecoveryDiskError::InvalidPath);
        }
        for prior in &paths[..index] {
            if prior == path {
                return Err(RecoveryDiskError::InvalidPath);
            }
        }
        let file_len = storage.file_len(slot, path)?;
        let file_len_u32 =
            u32::try_from(file_len).map_err(|_| RecoveryDiskError::ArchiveTooSmall)?;
        let path_bytes = path.as_bytes();
        append_bytes(out, &mut length, &(path_bytes.len() as u16).to_le_bytes())?;
        append_bytes(out, &mut length, path_bytes)?;
        append_bytes(out, &mut length, &file_len_u32.to_le_bytes())?;
        let mut offset = 0u64;
        let mut chunk = [0u8; 512];
        while offset < file_len {
            let want = ((file_len - offset) as usize).min(chunk.len());
            let read = storage.read_file_chunk(slot, path, offset, &mut chunk[..want])?;
            if read == 0 {
                return Err(RecoveryDiskError::ArchiveCorrupt);
            }
            append_bytes(out, &mut length, &chunk[..read])?;
            offset += read as u64;
        }
        payload_bytes = payload_bytes
            .checked_add(file_len_u32)
            .ok_or(RecoveryDiskError::ArchiveTooSmall)?;
    }
    let checksum = crc32(&out[..length]);
    append_bytes(out, &mut length, &checksum.to_le_bytes())?;
    let archive_bytes = length as u32;
    Ok(ExportReport {
        files: paths.len() as u32,
        archive_bytes,
        payload_bytes,
    })
}

/// Report from importing an offline archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ImportReport {
    /// Files restored.
    pub files: u32,
    /// File payload bytes restored.
    pub payload_bytes: u32,
    /// Existing files replaced.
    pub overwritten: u32,
}

/// Imports a checksummed archive into one slot after validation.
///
/// The complete archive (header, bounds, exact CRC32) is validated before the
/// first write. Existing target files are only overwritten when
/// `overwrite_confirmed` is true; otherwise the operation fails closed before
/// any write.
pub fn import_files<S: SlotStorage>(
    storage: &mut S,
    slot: Slot,
    archive: &[u8],
    overwrite_confirmed: bool,
) -> Result<ImportReport, RecoveryDiskError> {
    if archive.len() < 8 + 4 + 4 + 4 {
        return Err(RecoveryDiskError::ArchiveCorrupt);
    }
    if &archive[..8] != ARCHIVE_MAGIC {
        return Err(RecoveryDiskError::ArchiveCorrupt);
    }
    let stored_crc = u32::from_le_bytes([
        archive[archive.len() - 4],
        archive[archive.len() - 3],
        archive[archive.len() - 2],
        archive[archive.len() - 1],
    ]);
    if crc32(&archive[..archive.len() - 4]) != stored_crc {
        return Err(RecoveryDiskError::ArchiveChecksumMismatch);
    }
    let version = u32::from_le_bytes([archive[8], archive[9], archive[10], archive[11]]);
    if version != ARCHIVE_VERSION {
        return Err(RecoveryDiskError::ArchiveCorrupt);
    }
    let count = u32::from_le_bytes([archive[12], archive[13], archive[14], archive[15]]) as usize;
    if count == 0 || count > MAX_ARCHIVE_FILES {
        return Err(RecoveryDiskError::ArchiveCorrupt);
    }
    let body = &archive[..archive.len() - 4];
    let mut offset = 16usize;
    let mut entries: [Option<(&str, u64, usize, usize)>; MAX_ARCHIVE_FILES] =
        [None; MAX_ARCHIVE_FILES];
    let mut payload_bytes = 0u32;
    for index in 0..count {
        let path_len = usize::from(u16::from_le_bytes([body[offset], body[offset + 1]]));
        offset += 2;
        if path_len == 0 || path_len > MAX_ARCHIVE_PATH_BYTES || offset + path_len + 4 > body.len()
        {
            return Err(RecoveryDiskError::ArchiveCorrupt);
        }
        let path = core::str::from_utf8(&body[offset..offset + path_len])
            .map_err(|_| RecoveryDiskError::ArchiveCorrupt)?;
        if !path_is_valid(path) {
            return Err(RecoveryDiskError::InvalidPath);
        }
        for prior in entries[..index].iter().flatten() {
            if prior.0 == path {
                return Err(RecoveryDiskError::InvalidPath);
            }
        }
        offset += path_len;
        let data_len = u32::from_le_bytes([
            body[offset],
            body[offset + 1],
            body[offset + 2],
            body[offset + 3],
        ]) as usize;
        offset += 4;
        let end = offset
            .checked_add(data_len)
            .ok_or(RecoveryDiskError::ArchiveCorrupt)?;
        if end > body.len() {
            return Err(RecoveryDiskError::ArchiveCorrupt);
        }
        entries[index] = Some((path, 0, offset, data_len));
        offset = end;
        payload_bytes = payload_bytes
            .checked_add(data_len as u32)
            .ok_or(RecoveryDiskError::ArchiveCorrupt)?;
    }
    if offset != body.len() {
        return Err(RecoveryDiskError::ArchiveCorrupt);
    }
    // Preflight overwrite policy before writing anything.
    let mut overwritten = 0u32;
    for entry in entries.iter().take(count).flatten() {
        let (path, _, _, _) = *entry;
        match storage.file_len(slot, path) {
            Ok(_) => {
                if !overwrite_confirmed {
                    return Err(RecoveryDiskError::OverwriteConfirmationRequired);
                }
                overwritten += 1;
            }
            Err(SlotStorageError::NotFound) => {}
            Err(error) => return Err(RecoveryDiskError::Storage(error)),
        }
    }
    for entry in entries.iter().take(count).flatten() {
        let (path, _, start, len) = *entry;
        storage.write_file(slot, path, &body[start..start + len])?;
    }
    storage.flush()?;
    Ok(ImportReport {
        files: count as u32,
        payload_bytes,
        overwritten,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_updates::Version;
    use nova_updates::storage::{
        BOOT_METADATA_BYTES, BootMetadata, PendingUpdate, init_boot_metadata, load_boot_metadata,
        store_boot_metadata,
    };
    use std::collections::BTreeMap;
    use std::string::{String, ToString};
    use std::vec::Vec;

    struct RecoveryMemory {
        files: [BTreeMap<String, Vec<u8>>; 2],
        metadata: [u8; BOOT_METADATA_BYTES],
        fs_consistent: [bool; 2],
        fs_repair_succeeds: bool,
        check_ran: bool,
        flushes: u32,
    }

    impl RecoveryMemory {
        fn new() -> Self {
            Self {
                files: [BTreeMap::new(), BTreeMap::new()],
                metadata: [0u8; BOOT_METADATA_BYTES],
                fs_consistent: [true, true],
                fs_repair_succeeds: true,
                check_ran: false,
                flushes: 0,
            }
        }

        fn index(slot: Slot) -> usize {
            match slot {
                Slot::A => 0,
                Slot::B => 1,
            }
        }
    }

    impl SlotStorage for RecoveryMemory {
        fn write_file(
            &mut self,
            slot: Slot,
            path: &str,
            data: &[u8],
        ) -> Result<(), SlotStorageError> {
            if !path_is_valid(path) {
                return Err(SlotStorageError::InvalidArgument);
            }
            self.files[Self::index(slot)].insert(path.to_string(), data.to_vec());
            Ok(())
        }

        fn read_file_chunk(
            &mut self,
            slot: Slot,
            path: &str,
            offset: u64,
            out: &mut [u8],
        ) -> Result<usize, SlotStorageError> {
            let file = self.files[Self::index(slot)]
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
            self.files[Self::index(slot)]
                .get(path)
                .map(|data| data.len() as u64)
                .ok_or(SlotStorageError::NotFound)
        }

        fn remove_file(&mut self, slot: Slot, path: &str) -> Result<(), SlotStorageError> {
            self.files[Self::index(slot)]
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

    impl RecoveryFileSystem for RecoveryMemory {
        fn verify_and_repair(
            &mut self,
            slot: Slot,
            allow_repair: bool,
        ) -> Result<FsRepairReport, SlotStorageError> {
            self.check_ran = true;
            let index = Self::index(slot);
            let before = self.fs_consistent[index];
            let mut repaired = false;
            if !before && allow_repair && self.fs_repair_succeeds {
                repaired = true;
                self.fs_consistent[index] = true;
            }
            Ok(FsRepairReport {
                checked: true,
                consistent_before: before,
                repaired,
                consistent_after: self.fs_consistent[index],
            })
        }
    }

    fn metadata_with_previous() -> BootMetadata {
        let mut meta = BootMetadata::initial();
        meta.active_slot = Slot::A;
        meta.previous_slot = Some(Slot::B);
        meta
    }

    #[test]
    fn boot_file_repair_rewrites_missing_and_corrupt_files() {
        let mut storage = RecoveryMemory::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        let expected = [
            BundleFile {
                path: "/boot/limine/limine.conf",
                data: b"timeout: 0\n",
            },
            BundleFile {
                path: "/EFI/BOOT/BOOTX64.EFI",
                data: b"loader-bytes",
            },
        ];
        storage
            .write_file(Slot::A, "/boot/limine/limine.conf", b"corrupt")
            .unwrap();
        assert_eq!(
            repair_boot_files(&mut storage, &expected, false),
            Err(RecoveryDiskError::ConfirmationRequired)
        );
        let report = repair_boot_files(&mut storage, &expected, true).unwrap();
        assert_eq!(report.checked, 2);
        assert_eq!(report.repaired, 2);
        assert!(report.all_valid && report.data_preserved);
        assert_eq!(
            storage.files[0].get("/EFI/BOOT/BOOTX64.EFI").unwrap(),
            b"loader-bytes"
        );
        // Re-running repairs nothing.
        let report = repair_boot_files(&mut storage, &expected, true).unwrap();
        assert_eq!(report.repaired, 0);
        assert!(report.all_valid);
    }

    #[test]
    fn filesystem_verify_and_repair_requires_confirmation_and_reports_evidence() {
        let mut storage = RecoveryMemory::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        storage.fs_consistent[0] = false;
        assert_eq!(
            verify_or_repair_filesystem(&mut storage, false, true),
            Err(RecoveryDiskError::ConfirmationRequired)
        );
        // Verification-only reports inconsistency without modifying it.
        assert_eq!(
            verify_or_repair_filesystem(&mut storage, false, false),
            Err(RecoveryDiskError::FilesystemNotConsistent)
        );
        assert!(!storage.fs_consistent[0]);
        // Confirmed repair fixes the flag and reports repaired.
        let report = verify_or_repair_filesystem(&mut storage, true, true).unwrap();
        assert_eq!(report.slot, Slot::A);
        assert!(!report.evidence.consistent_before);
        assert!(report.evidence.repaired);
        assert!(report.evidence.consistent_after);
        assert!(report.data_preserved);
        // A repair that does not fix consistency fails closed.
        let mut failing = RecoveryMemory::new();
        init_boot_metadata(&mut failing, Slot::A).unwrap();
        failing.fs_consistent[0] = false;
        failing.fs_repair_succeeds = false;
        assert_eq!(
            verify_or_repair_filesystem(&mut failing, true, true),
            Err(RecoveryDiskError::FilesystemNotConsistent)
        );
    }

    #[test]
    fn restore_previous_slot_switches_metadata_and_preserves_files() {
        let mut storage = RecoveryMemory::new();
        store_boot_metadata(&mut storage, &metadata_with_previous()).unwrap();
        storage
            .write_file(Slot::A, "/users/alice/notes.txt", b"keep me")
            .unwrap();
        assert_eq!(
            restore_previous_slot(&mut storage, false, true, SLOT_RESTORE_CONFIRMATION_PHRASE),
            Err(RecoveryDiskError::PreviousSlotUnhealthy)
        );
        assert_eq!(
            restore_previous_slot(&mut storage, true, false, SLOT_RESTORE_CONFIRMATION_PHRASE),
            Err(RecoveryDiskError::Policy(
                RecoveryError::ConfirmationRequired
            ))
        );
        assert_eq!(
            restore_previous_slot(&mut storage, true, true, "wrong"),
            Err(RecoveryDiskError::Policy(
                RecoveryError::TypedPhraseMismatch
            ))
        );
        let outcome =
            restore_previous_slot(&mut storage, true, true, SLOT_RESTORE_CONFIRMATION_PHRASE)
                .unwrap();
        assert_eq!(outcome.active_slot, SystemSlot::B);
        assert_eq!(outcome.failed_slot, SystemSlot::A);
        assert!(outcome.user_data_preserved && outcome.system_rollback_only);
        let meta = load_boot_metadata(&mut storage).unwrap();
        assert_eq!(meta.active_slot, Slot::B);
        assert_eq!(meta.previous_slot, Some(Slot::A));
        assert_eq!(
            storage.files[0].get("/users/alice/notes.txt").unwrap(),
            b"keep me"
        );
        // No previous slot now? previous is A; restoring again works only with
        // confirmation and returns to A.
        assert!(
            restore_previous_slot(&mut storage, true, true, SLOT_RESTORE_CONFIRMATION_PHRASE)
                .is_ok()
        );
        assert_eq!(
            load_boot_metadata(&mut storage).unwrap().active_slot,
            Slot::A
        );
    }

    #[test]
    fn restore_rejects_pending_update_and_missing_previous_slot() {
        let mut storage = RecoveryMemory::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        assert_eq!(
            restore_previous_slot(&mut storage, true, true, SLOT_RESTORE_CONFIRMATION_PHRASE),
            Err(RecoveryDiskError::PreviousSlotUnhealthy)
        );
        let mut meta = BootMetadata::initial();
        meta.pending = Some(PendingUpdate {
            candidate_slot: Slot::B,
            rollback_slot: Slot::A,
            candidate_version: Version::new(2, 0, 0),
            attempts: 0,
        });
        store_boot_metadata(&mut storage, &meta).unwrap();
        assert_eq!(
            restore_previous_slot(&mut storage, true, true, SLOT_RESTORE_CONFIRMATION_PHRASE),
            Err(RecoveryDiskError::Metadata(
                nova_updates::UpdateDiskError::MetadataCorrupt
            ))
        );
    }

    #[test]
    fn settings_snapshot_saves_loads_and_survives_rollback() {
        let mut storage = RecoveryMemory::new();
        store_boot_metadata(&mut storage, &metadata_with_previous()).unwrap();
        let settings = b"audio.startup_sound=false\nlocale=en-US\n";
        save_settings_snapshot(&mut storage, Slot::A, settings).unwrap();
        restore_previous_slot(&mut storage, true, true, SLOT_RESTORE_CONFIRMATION_PHRASE).unwrap();
        let mut out = [0u8; 64];
        let read = load_settings_snapshot(&mut storage, Slot::A, &mut out).unwrap();
        assert_eq!(&out[..read], settings);
        assert_eq!(
            load_settings_snapshot(&mut storage, Slot::A, &mut [0u8; 4]),
            Err(RecoveryDiskError::BufferTooSmall)
        );
    }

    #[test]
    fn archive_export_import_roundtrip_validates_checksum_and_overwrite() {
        let mut storage = RecoveryMemory::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        storage
            .write_file(Slot::A, "/users/notes.txt", b"hello recovery")
            .unwrap();
        storage
            .write_file(Slot::A, "/users/list.bin", &[0xabu8; 900])
            .unwrap();
        let paths = ["/users/notes.txt", "/users/list.bin"];
        let mut archive = [0u8; 2048];
        let report = export_files(&mut storage, Slot::A, &paths, &mut archive).unwrap();
        assert_eq!(report.files, 2);
        assert_eq!(report.payload_bytes, 14 + 900);
        let archive = &archive[..report.archive_bytes as usize];
        // Corrupt a payload byte -> checksum mismatch before any write.
        let mut corrupted = archive.to_vec();
        corrupted[20] ^= 0xff;
        assert_eq!(
            import_files(&mut storage, Slot::B, &corrupted, true),
            Err(RecoveryDiskError::ArchiveChecksumMismatch)
        );
        assert!(storage.files[1].is_empty());
        // Restore to clean slot B.
        let imported = import_files(&mut storage, Slot::B, archive, false).unwrap();
        assert_eq!(imported.files, 2);
        assert_eq!(imported.overwritten, 0);
        assert_eq!(
            storage.files[1].get("/users/notes.txt").unwrap(),
            b"hello recovery"
        );
        assert_eq!(storage.files[1].get("/users/list.bin").unwrap().len(), 900);
        // Without overwrite confirmation an existing file blocks all writes.
        storage
            .write_file(Slot::B, "/users/notes.txt", b"changed")
            .unwrap();
        assert_eq!(
            import_files(&mut storage, Slot::B, archive, false),
            Err(RecoveryDiskError::OverwriteConfirmationRequired)
        );
        assert_eq!(
            storage.files[1].get("/users/notes.txt").unwrap(),
            b"changed"
        );
        let imported = import_files(&mut storage, Slot::B, archive, true).unwrap();
        assert_eq!(imported.overwritten, 2);
        assert_eq!(
            storage.files[1].get("/users/notes.txt").unwrap(),
            b"hello recovery"
        );
    }

    #[test]
    fn archive_rejects_traversal_truncation_duplicate_and_tiny_buffer() {
        let mut storage = RecoveryMemory::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        storage.write_file(Slot::A, "/users/a", b"abc").unwrap();
        assert_eq!(
            export_files(&mut storage, Slot::A, &["/users/a"], &mut [0u8; 8]),
            Err(RecoveryDiskError::ArchiveTooSmall)
        );
        let mut archive = [0u8; 256];
        let report = export_files(&mut storage, Slot::A, &["/users/a"], &mut archive).unwrap();
        let valid = &archive[..report.archive_bytes as usize];
        assert!(import_files(&mut storage, Slot::B, &valid[..valid.len() - 1], false).is_err());
        // Hand-build an archive with a traversal path and valid CRC.
        let mut bad = [0u8; 128];
        bad[..8].copy_from_slice(ARCHIVE_MAGIC);
        bad[8..12].copy_from_slice(&ARCHIVE_VERSION.to_le_bytes());
        bad[12..16].copy_from_slice(&1u32.to_le_bytes());
        let mut offset = 16usize;
        let path = b"/../etc/passwd";
        bad[offset..offset + 2].copy_from_slice(&(path.len() as u16).to_le_bytes());
        offset += 2;
        bad[offset..offset + path.len()].copy_from_slice(path);
        offset += path.len();
        bad[offset..offset + 4].copy_from_slice(&0u32.to_le_bytes());
        offset += 4;
        let checksum = crc32(&bad[..offset]);
        bad[offset..offset + 4].copy_from_slice(&checksum.to_le_bytes());
        offset += 4;
        assert_eq!(
            import_files(&mut storage, Slot::B, &bad[..offset], false),
            Err(RecoveryDiskError::InvalidPath)
        );
        assert_eq!(
            RecoveryDiskError::FilesystemNotConsistent.description(),
            "the filesystem is not consistent after repair"
        );
    }

    #[test]
    fn boot_repair_rejects_pending_boot_and_invalid_paths() {
        let mut storage = RecoveryMemory::new();
        let mut meta = BootMetadata::initial();
        meta.pending = Some(PendingUpdate {
            candidate_slot: Slot::B,
            rollback_slot: Slot::A,
            candidate_version: Version::new(2, 0, 0),
            attempts: 1,
        });
        store_boot_metadata(&mut storage, &meta).unwrap();
        let files = [BundleFile {
            path: "/boot/x",
            data: b"x",
        }];
        assert!(repair_boot_files(&mut storage, &files, true).is_err());
        let mut storage = RecoveryMemory::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        let bad = [BundleFile {
            path: "/boot/../x",
            data: b"x",
        }];
        assert_eq!(
            repair_boot_files(&mut storage, &bad, true),
            Err(RecoveryDiskError::InvalidPath)
        );
    }

    #[test]
    fn end_to_end_failed_update_recovery_restore_preserves_user_data_and_settings() {
        use nova_updates::{
            Channel, DiskBootDecision, VerifiedUpdate, activate_update, compute_bundle_digest,
            mark_boot_healthy, next_boot, stage_update,
        };

        let mut storage = RecoveryMemory::new();
        init_boot_metadata(&mut storage, Slot::A).unwrap();
        storage
            .write_file(
                Slot::A,
                "/users/alice/notes.txt",
                b"keep me across update, rollback and recovery",
            )
            .unwrap();
        let settings = b"audio.startup_sound=false\nlocale=en-US\n";
        save_settings_snapshot(&mut storage, Slot::A, settings).unwrap();

        // Successful update A -> B.
        let v2_files = [BundleFile {
            path: "/system/supervisor.nexe",
            data: b"supervisor-v2",
        }];
        let v2_digest = compute_bundle_digest(&v2_files).unwrap();
        let v2 = VerifiedUpdate {
            id: "org.nova.os",
            version: Version::new(2, 0, 0),
            channel: Channel::Stable,
            target_slot: Slot::B,
            rollback_slot: Slot::A,
            required_space: 4096,
            migrations: 0,
            sequence: 2,
            expires_at: 2000,
            sha256: v2_digest,
        };
        stage_update(&mut storage, Slot::A, &v2, &v2_files, |_| Ok(())).unwrap();
        activate_update(&mut storage, Slot::A, &v2).unwrap();
        assert_eq!(
            next_boot(&mut storage).unwrap(),
            DiskBootDecision::AttemptSlot {
                slot: Slot::B,
                rollback_slot: Slot::A,
                attempt: 1
            }
        );
        let healthy = mark_boot_healthy(&mut storage, v2.version).unwrap();
        assert_eq!(healthy.active_slot, Slot::B);
        assert_eq!(healthy.previous_slot, Some(Slot::A));

        // Failed update B -> A: staged candidate A gets one attempt and then
        // the boot path rolls back to the previous healthy slot B.
        let v3_files = [BundleFile {
            path: "/system/supervisor.nexe",
            data: b"supervisor-v3-broken",
        }];
        let v3_digest = compute_bundle_digest(&v3_files).unwrap();
        let v3 = VerifiedUpdate {
            id: "org.nova.os",
            version: Version::new(3, 0, 0),
            channel: Channel::Stable,
            target_slot: Slot::A,
            rollback_slot: Slot::B,
            required_space: 4096,
            migrations: 0,
            sequence: 3,
            expires_at: 2000,
            sha256: v3_digest,
        };
        stage_update(&mut storage, Slot::B, &v3, &v3_files, |_| Ok(())).unwrap();
        activate_update(&mut storage, Slot::B, &v3).unwrap();
        assert_eq!(
            next_boot(&mut storage).unwrap(),
            DiskBootDecision::AttemptSlot {
                slot: Slot::A,
                rollback_slot: Slot::B,
                attempt: 1
            }
        );
        assert_eq!(
            next_boot(&mut storage).unwrap(),
            DiskBootDecision::RollbackToSlot {
                slot: Slot::B,
                failed_slot: Slot::A
            }
        );
        let after_rollback = load_boot_metadata(&mut storage).unwrap();
        assert_eq!(after_rollback.active_slot, Slot::B);
        assert_eq!(after_rollback.previous_slot, Some(Slot::A));
        assert!(after_rollback.pending.is_none());

        // Explicit recovery restores the previous slot A (the known-good
        // original system) after typed confirmation; user data and the
        // settings snapshot in A stay byte-for-byte intact.
        assert_eq!(
            restore_previous_slot(&mut storage, true, true, "wrong phrase"),
            Err(RecoveryDiskError::Policy(
                RecoveryError::TypedPhraseMismatch
            ))
        );
        let restored =
            restore_previous_slot(&mut storage, true, true, SLOT_RESTORE_CONFIRMATION_PHRASE)
                .unwrap();
        assert_eq!(restored.active_slot, SystemSlot::A);
        assert_eq!(restored.failed_slot, SystemSlot::B);
        assert!(restored.user_data_preserved);
        assert!(restored.system_rollback_only);
        let after_restore = load_boot_metadata(&mut storage).unwrap();
        assert_eq!(after_restore.active_slot, Slot::A);
        assert_eq!(after_restore.previous_slot, Some(Slot::B));
        assert!(after_restore.pending.is_none());
        assert_eq!(
            storage.files[0].get("/users/alice/notes.txt").unwrap(),
            b"keep me across update, rollback and recovery"
        );
        let mut settings_out = [0u8; 64];
        let read = load_settings_snapshot(&mut storage, Slot::A, &mut settings_out).unwrap();
        assert_eq!(&settings_out[..read], settings);

        // User data can be exported offline and restored into the other slot.
        let paths = ["/users/alice/notes.txt"];
        let mut archive = [0u8; 256];
        let report = export_files(&mut storage, Slot::A, &paths, &mut archive).unwrap();
        let imported = import_files(
            &mut storage,
            Slot::B,
            &archive[..report.archive_bytes as usize],
            false,
        )
        .unwrap();
        assert_eq!(imported.files, 1);
        assert_eq!(
            storage.files[1].get("/users/alice/notes.txt").unwrap(),
            b"keep me across update, rollback and recovery"
        );

        // Recovery can switch back to the other slot without touching data.
        let back =
            restore_previous_slot(&mut storage, true, true, SLOT_RESTORE_CONFIRMATION_PHRASE)
                .unwrap();
        assert_eq!(back.active_slot, SystemSlot::B);
        assert_eq!(
            load_boot_metadata(&mut storage).unwrap().active_slot,
            Slot::B
        );
    }
}
