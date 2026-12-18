//! Versioned, checksummed package database and repository-state persistence.
//!
//! Both snapshots are bounded, strict binary formats with CRC-32 integrity.
//! Decoding validates magic, version, exact length, counts, duplicate keys,
//! path/identifier syntax, permissions, hashes and manifest invariants before
//! returning state. Secrets do not exist in package metadata; no executable
//! payload bytes are stored in the database snapshot.

use nova_formats::{Channel, Digest32};

use crate::db::{
    HistoryAction, HistoryEntry, InstalledPackage, PackageDatabase, PackageKey, PreviousVersion,
};
use crate::error::PackageError;
use crate::repo::{AcceptedMetadata, RepositoryState};
use crate::types::{
    Dependency, FileSet, InstalledFile, MAX_HISTORY, MAX_INSTALL_PATH_BYTES, MAX_PACKAGE_FILES,
    MAX_PACKAGES, MAX_PATH_BYTES, MAX_VERSION_TEXT_BYTES, PackageId, PackageManifest, PackagePath,
    PackageScope, Permissions, UserLabel, Version, VersionConstraint,
};

const DATABASE_MAGIC: &[u8; 8] = b"NPKGDB01";
const REPOSITORY_MAGIC: &[u8; 8] = b"NPKGRS01";
const SNAPSHOT_VERSION: u16 = 1;
const HEADER_BYTES: usize = 16;

/// Maximum encoded package database snapshot size in bytes.
pub const MAX_PACKAGE_DATABASE_BYTES: usize = 96 * 1024;
/// Maximum encoded repository-state snapshot size in bytes.
pub const MAX_REPOSITORY_STATE_BYTES: usize = 1024;

/// Persistence errors. No variant carries payload data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackagePersistenceError {
    /// Caller output buffer is too small.
    BufferTooSmall,
    /// Snapshot exceeds the supported maximum.
    TooLarge,
    /// Magic, checksum, structure or semantic validation failed.
    Corrupt,
    /// Format version is not supported.
    UnsupportedVersion,
    /// Backing storage failed or was unavailable.
    StorageUnavailable,
    /// A stored manifest/package failed package-core validation.
    InvalidState,
}

impl From<PackageError> for PackagePersistenceError {
    fn from(_value: PackageError) -> Self {
        Self::InvalidState
    }
}

/// Errors reported by a package snapshot backing store.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageStorageError {
    /// No store is bound or reachable.
    Unavailable,
    /// I/O or integrity failure.
    Io,
    /// Snapshot exceeds storage capacity.
    TooLarge,
}

/// Minimal atomic snapshot storage interface for package services.
pub trait PackageStorage {
    /// Reads the stored snapshot into `out`, returning its byte length.
    fn load(&self, out: &mut [u8]) -> Result<usize, PackageStorageError>;
    /// Atomically replaces the stored snapshot.
    fn store_atomic(&mut self, bytes: &[u8]) -> Result<(), PackageStorageError>;
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

struct Writer<'a> {
    out: &'a mut [u8],
    len: usize,
}

impl<'a> Writer<'a> {
    fn new(out: &'a mut [u8]) -> Self {
        Self { out, len: 0 }
    }

    fn bytes(&mut self, bytes: &[u8]) -> Result<(), PackagePersistenceError> {
        let end = self
            .len
            .checked_add(bytes.len())
            .ok_or(PackagePersistenceError::BufferTooSmall)?;
        if end > self.out.len() {
            return Err(PackagePersistenceError::BufferTooSmall);
        }
        self.out[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }

    fn u8(&mut self, value: u8) -> Result<(), PackagePersistenceError> {
        self.bytes(&[value])
    }

    fn u16(&mut self, value: u16) -> Result<(), PackagePersistenceError> {
        self.bytes(&value.to_le_bytes())
    }

    fn u32(&mut self, value: u32) -> Result<(), PackagePersistenceError> {
        self.bytes(&value.to_le_bytes())
    }

    fn u64(&mut self, value: u64) -> Result<(), PackagePersistenceError> {
        self.bytes(&value.to_le_bytes())
    }

    fn text(&mut self, text: &str, max: usize) -> Result<(), PackagePersistenceError> {
        if text.len() > max || text.len() > 255 {
            return Err(PackagePersistenceError::TooLarge);
        }
        self.u8(text.len() as u8)?;
        self.bytes(text.as_bytes())
    }

    fn version(&mut self, version: Version) -> Result<(), PackagePersistenceError> {
        let mut buffer = [0u8; MAX_VERSION_TEXT_BYTES];
        let len = version
            .write_into(&mut buffer)
            .map_err(|_| PackagePersistenceError::Corrupt)?;
        let text =
            core::str::from_utf8(&buffer[..len]).map_err(|_| PackagePersistenceError::Corrupt)?;
        self.text(text, MAX_VERSION_TEXT_BYTES)
    }

    fn scope(
        &mut self,
        scope: PackageScope,
        owner: UserLabel,
    ) -> Result<(), PackagePersistenceError> {
        match scope {
            PackageScope::System => {
                self.u8(0)?;
                self.text("", 0)
            }
            PackageScope::User => {
                self.u8(1)?;
                self.text(owner.as_str(), 32)
            }
        }
    }

    fn manifest(&mut self, manifest: &PackageManifest) -> Result<(), PackagePersistenceError> {
        manifest.validate()?;
        self.text(manifest.id.as_str(), 64)?;
        self.version(manifest.version)?;
        self.scope(manifest.scope, manifest.owner)?;
        self.u32(manifest.permissions.0)?;
        let dependency_count = manifest.dependencies().count();
        if dependency_count > 8 {
            return Err(PackagePersistenceError::TooLarge);
        }
        self.u8(dependency_count as u8)?;
        for dependency in manifest.dependencies() {
            self.text(dependency.id.as_str(), 64)?;
            match dependency.constraint {
                VersionConstraint::Any => self.u8(0)?,
                VersionConstraint::Exact(version) => {
                    self.u8(1)?;
                    self.version(version)?;
                }
                VersionConstraint::Caret(version) => {
                    self.u8(2)?;
                    self.version(version)?;
                }
                VersionConstraint::Tilde(version) => {
                    self.u8(3)?;
                    self.version(version)?;
                }
                VersionConstraint::Min(version) => {
                    self.u8(4)?;
                    self.version(version)?;
                }
            }
        }
        let conflict_count = manifest.conflicts().count();
        if conflict_count > 4 {
            return Err(PackagePersistenceError::TooLarge);
        }
        self.u8(conflict_count as u8)?;
        for conflict in manifest.conflicts() {
            self.text(conflict.as_str(), 64)?;
        }
        let file_count = manifest.files.len();
        if file_count > MAX_PACKAGE_FILES {
            return Err(PackagePersistenceError::TooLarge);
        }
        self.u8(file_count as u8)?;
        for file in manifest.files.iter() {
            self.text(file.path.as_str(), MAX_PATH_BYTES)?;
            self.bytes(file.sha256.as_bytes())?;
            self.u64(file.size)?;
            self.u16(file.mode)?;
        }
        Ok(())
    }

    fn installed(&mut self, package: &InstalledPackage) -> Result<(), PackagePersistenceError> {
        self.manifest(&package.manifest)?;
        self.u32(package.granted.0)?;
        self.u8(package.autostart_consent as u8)?;
        self.u64(package.installed_at)?;
        match package.previous {
            None => self.u8(0),
            Some(previous) => {
                self.u8(1)?;
                self.manifest(&previous.manifest)?;
                self.u32(previous.granted.0)?;
                self.u8(previous.autostart_consent as u8)?;
                self.u64(previous.installed_at)
            }
        }
    }
}

struct Reader<'a> {
    input: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(input: &'a [u8]) -> Self {
        Self { input, pos: 0 }
    }

    fn remaining(&self) -> usize {
        self.input.len().saturating_sub(self.pos)
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], PackagePersistenceError> {
        let end = self
            .pos
            .checked_add(count)
            .ok_or(PackagePersistenceError::Corrupt)?;
        if end > self.input.len() {
            return Err(PackagePersistenceError::Corrupt);
        }
        let slice = &self.input[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, PackagePersistenceError> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, PackagePersistenceError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(PackagePersistenceError::Corrupt),
        }
    }

    fn u16(&mut self) -> Result<u16, PackagePersistenceError> {
        let bytes = self.take(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn u32(&mut self) -> Result<u32, PackagePersistenceError> {
        let bytes = self.take(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn u64(&mut self) -> Result<u64, PackagePersistenceError> {
        let bytes = self.take(8)?;
        let mut raw = [0u8; 8];
        raw.copy_from_slice(bytes);
        Ok(u64::from_le_bytes(raw))
    }

    fn text(&mut self, max: usize) -> Result<&'a str, PackagePersistenceError> {
        let len = usize::from(self.u8()?);
        if len > max {
            return Err(PackagePersistenceError::Corrupt);
        }
        let bytes = self.take(len)?;
        core::str::from_utf8(bytes).map_err(|_| PackagePersistenceError::Corrupt)
    }

    fn version(&mut self) -> Result<Version, PackagePersistenceError> {
        let text = self.text(MAX_VERSION_TEXT_BYTES)?;
        Version::parse(text).map_err(|_| PackagePersistenceError::Corrupt)
    }

    fn manifest(
        &mut self,
        database_index: usize,
    ) -> Result<PackageManifest, PackagePersistenceError> {
        if database_index > MAX_PACKAGES * 2 + 1 {
            return Err(PackagePersistenceError::TooLarge);
        }
        let id_text = self.text(64)?;
        let id = PackageId::parse(id_text).map_err(|_| PackagePersistenceError::Corrupt)?;
        let version = self.version()?;
        let scope = match self.u8()? {
            0 => PackageScope::System,
            1 => PackageScope::User,
            _ => return Err(PackagePersistenceError::Corrupt),
        };
        let owner_text = self.text(32)?;
        let owner = match scope {
            PackageScope::System => {
                if !owner_text.is_empty() {
                    return Err(PackagePersistenceError::Corrupt);
                }
                UserLabel::EMPTY
            }
            PackageScope::User => {
                let label =
                    UserLabel::parse(owner_text).map_err(|_| PackagePersistenceError::Corrupt)?;
                if label.as_str() != owner_text {
                    return Err(PackagePersistenceError::Corrupt);
                }
                label
            }
        };
        let permissions = Permissions(self.u32()?);
        if !permissions.is_subset_of(Permissions::ALL) {
            return Err(PackagePersistenceError::Corrupt);
        }
        let mut manifest = PackageManifest::new(id, version, scope, owner);
        manifest
            .set_permissions(permissions)
            .map_err(|_| PackagePersistenceError::Corrupt)?;
        let dependency_count = usize::from(self.u8()?);
        if dependency_count > 8 {
            return Err(PackagePersistenceError::Corrupt);
        }
        for _ in 0..dependency_count {
            let dep_id =
                PackageId::parse(self.text(64)?).map_err(|_| PackagePersistenceError::Corrupt)?;
            let constraint = match self.u8()? {
                0 => VersionConstraint::Any,
                1 => VersionConstraint::Exact(self.version()?),
                2 => VersionConstraint::Caret(self.version()?),
                3 => VersionConstraint::Tilde(self.version()?),
                4 => VersionConstraint::Min(self.version()?),
                _ => return Err(PackagePersistenceError::Corrupt),
            };
            manifest
                .push_dependency(Dependency::new(dep_id, constraint))
                .map_err(|_| PackagePersistenceError::Corrupt)?;
        }
        let conflict_count = usize::from(self.u8()?);
        if conflict_count > 4 {
            return Err(PackagePersistenceError::Corrupt);
        }
        for _ in 0..conflict_count {
            let conflict =
                PackageId::parse(self.text(64)?).map_err(|_| PackagePersistenceError::Corrupt)?;
            manifest
                .push_conflict(conflict)
                .map_err(|_| PackagePersistenceError::Corrupt)?;
        }
        let file_count = usize::from(self.u8()?);
        if file_count > MAX_PACKAGE_FILES {
            return Err(PackagePersistenceError::Corrupt);
        }
        let mut files = FileSet::new();
        for _ in 0..file_count {
            let path = PackagePath::parse(self.text(MAX_PATH_BYTES)?)
                .map_err(|_| PackagePersistenceError::Corrupt)?;
            let hash_bytes = self.take(32)?;
            let mut digest = [0u8; 32];
            digest.copy_from_slice(hash_bytes);
            let size = self.u64()?;
            let mode = self.u16()?;
            if mode & !0o777 != 0 {
                return Err(PackagePersistenceError::Corrupt);
            }
            files
                .push(InstalledFile {
                    path,
                    sha256: Digest32(digest),
                    size,
                    mode,
                })
                .map_err(|_| PackagePersistenceError::Corrupt)?;
        }
        manifest.files = files;
        manifest.validate()?;
        Ok(manifest)
    }
}

fn write_header(
    magic: &[u8; 8],
    payload_len: usize,
    crc: u32,
    out: &mut [u8],
) -> Result<usize, PackagePersistenceError> {
    if out.len() < HEADER_BYTES {
        return Err(PackagePersistenceError::BufferTooSmall);
    }
    out[0..8].copy_from_slice(magic);
    out[8..10].copy_from_slice(&SNAPSHOT_VERSION.to_le_bytes());
    out[10..12].copy_from_slice(&0u16.to_le_bytes());
    out[12..16].copy_from_slice(&crc.to_le_bytes());
    Ok(HEADER_BYTES + payload_len)
}

fn validate_header<'a>(
    magic: &[u8; 8],
    data: &'a [u8],
    max: usize,
) -> Result<Reader<'a>, PackagePersistenceError> {
    if data.len() < HEADER_BYTES {
        return Err(PackagePersistenceError::Corrupt);
    }
    if data.len() > max {
        return Err(PackagePersistenceError::TooLarge);
    }
    if &data[0..8] != magic {
        return Err(PackagePersistenceError::Corrupt);
    }
    if u16::from_le_bytes([data[8], data[9]]) != SNAPSHOT_VERSION {
        return Err(PackagePersistenceError::UnsupportedVersion);
    }
    if data[10] != 0 || data[11] != 0 {
        return Err(PackagePersistenceError::Corrupt);
    }
    let stored_crc = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);
    if crc32(&data[HEADER_BYTES..]) != stored_crc {
        return Err(PackagePersistenceError::Corrupt);
    }
    Ok(Reader::new(&data[HEADER_BYTES..]))
}

fn check_installed(
    manifest: &PackageManifest,
    granted: Permissions,
    autostart_consent: bool,
) -> Result<(), PackagePersistenceError> {
    if granted != manifest.permissions || !granted.is_subset_of(Permissions::ALL) {
        return Err(PackagePersistenceError::Corrupt);
    }
    if autostart_consent && !manifest.requests_autostart() {
        return Err(PackagePersistenceError::Corrupt);
    }
    Ok(())
}

/// Encodes a package database into `out` and returns the byte length.
pub fn encode_package_database(
    database: &PackageDatabase,
    out: &mut [u8],
) -> Result<usize, PackagePersistenceError> {
    if out.len() < HEADER_BYTES {
        return Err(PackagePersistenceError::BufferTooSmall);
    }
    let capacity = out.len().min(MAX_PACKAGE_DATABASE_BYTES) - HEADER_BYTES;
    let mut writer = Writer::new(&mut out[HEADER_BYTES..HEADER_BYTES + capacity]);
    let package_count = database.packages.iter().flatten().count();
    if package_count > MAX_PACKAGES {
        return Err(PackagePersistenceError::TooLarge);
    }
    writer.u8(package_count as u8)?;
    for package in database.packages.iter().flatten() {
        writer.installed(package)?;
    }
    if database.history_len > MAX_HISTORY {
        return Err(PackagePersistenceError::TooLarge);
    }
    writer.u8(database.history_len as u8)?;
    for entry in database.history[..database.history_len].iter().flatten() {
        let action = match entry.action {
            HistoryAction::Installed => 1,
            HistoryAction::Updated => 2,
            HistoryAction::Removed => 3,
            HistoryAction::RolledBack => 4,
            HistoryAction::Rejected => 5,
        };
        writer.u8(action)?;
        writer.text(entry.id.as_str(), 64)?;
        match entry.version {
            None => writer.u8(0)?,
            Some(version) => {
                writer.u8(1)?;
                writer.version(version)?;
            }
        }
        writer.scope(entry.scope, entry.owner)?;
        writer.u64(entry.at)?;
    }
    let payload_len = writer.len;
    let crc = crc32(&out[HEADER_BYTES..HEADER_BYTES + payload_len]);
    write_header(DATABASE_MAGIC, payload_len, crc, out)
}

/// Decodes a complete package database snapshot.
pub fn decode_package_database(data: &[u8]) -> Result<PackageDatabase, PackagePersistenceError> {
    let mut reader = validate_header(DATABASE_MAGIC, data, MAX_PACKAGE_DATABASE_BYTES)?;
    let package_count = usize::from(reader.u8()?);
    if package_count > MAX_PACKAGES {
        return Err(PackagePersistenceError::Corrupt);
    }
    let mut packages = [None; MAX_PACKAGES];
    for index in 0..package_count {
        let manifest = reader.manifest(index)?;
        let granted = Permissions(reader.u32()?);
        let autostart_consent = reader.bool()?;
        check_installed(&manifest, granted, autostart_consent)?;
        let installed_at = reader.u64()?;
        let key = PackageKey::from_manifest(&manifest);
        if packages[..index]
            .iter()
            .flatten()
            .any(|existing: &InstalledPackage| PackageKey::from_manifest(&existing.manifest) == key)
        {
            return Err(PackagePersistenceError::Corrupt);
        }
        let previous = match reader.u8()? {
            0 => None,
            1 => {
                let previous_manifest = reader.manifest(MAX_PACKAGES * 2)?;
                if PackageKey::from_manifest(&previous_manifest) != key {
                    return Err(PackagePersistenceError::Corrupt);
                }
                let previous_granted = Permissions(reader.u32()?);
                let previous_autostart = reader.bool()?;
                check_installed(&previous_manifest, previous_granted, previous_autostart)?;
                let previous_installed_at = reader.u64()?;
                Some(PreviousVersion {
                    manifest: previous_manifest,
                    granted: previous_granted,
                    autostart_consent: previous_autostart,
                    installed_at: previous_installed_at,
                })
            }
            _ => return Err(PackagePersistenceError::Corrupt),
        };
        packages[index] = Some(InstalledPackage {
            manifest,
            granted,
            autostart_consent,
            installed_at,
            previous,
        });
    }
    let history_len = usize::from(reader.u8()?);
    if history_len > MAX_HISTORY {
        return Err(PackagePersistenceError::Corrupt);
    }
    let mut history = [None; MAX_HISTORY];
    for slot in history.iter_mut().take(history_len) {
        let action = match reader.u8()? {
            1 => HistoryAction::Installed,
            2 => HistoryAction::Updated,
            3 => HistoryAction::Removed,
            4 => HistoryAction::RolledBack,
            5 => HistoryAction::Rejected,
            _ => return Err(PackagePersistenceError::Corrupt),
        };
        let id =
            PackageId::parse(reader.text(64)?).map_err(|_| PackagePersistenceError::Corrupt)?;
        let version = match reader.u8()? {
            0 => None,
            1 => Some(reader.version()?),
            _ => return Err(PackagePersistenceError::Corrupt),
        };
        let scope = match reader.u8()? {
            0 => PackageScope::System,
            1 => PackageScope::User,
            _ => return Err(PackagePersistenceError::Corrupt),
        };
        let owner_text = reader.text(32)?;
        let owner = match scope {
            PackageScope::System => {
                if !owner_text.is_empty() {
                    return Err(PackagePersistenceError::Corrupt);
                }
                UserLabel::EMPTY
            }
            PackageScope::User => {
                UserLabel::parse(owner_text).map_err(|_| PackagePersistenceError::Corrupt)?
            }
        };
        let at = reader.u64()?;
        *slot = Some(HistoryEntry {
            action,
            id,
            version,
            scope,
            owner,
            at,
        });
    }
    if reader.remaining() != 0 {
        return Err(PackagePersistenceError::Corrupt);
    }
    Ok(PackageDatabase {
        packages,
        history,
        history_len,
    })
}

/// Encodes repository freshness state into `out`.
pub fn encode_repository_state(
    state: &RepositoryState,
    out: &mut [u8],
) -> Result<usize, PackagePersistenceError> {
    if out.len() < HEADER_BYTES {
        return Err(PackagePersistenceError::BufferTooSmall);
    }
    let capacity = out.len().min(MAX_REPOSITORY_STATE_BYTES) - HEADER_BYTES;
    let mut writer = Writer::new(&mut out[HEADER_BYTES..HEADER_BYTES + capacity]);
    writer.u32(state.expected_channel.code())?;
    match state.accepted {
        None => writer.u8(0)?,
        Some(accepted) => {
            writer.u8(1)?;
            writer.u32(accepted.channel.code())?;
            writer.u32(accepted.key_id)?;
            writer.u64(accepted.sequence)?;
            writer.bytes(accepted.payload_hash.as_bytes())?;
            writer.u64(accepted.expires_at)?;
        }
    }
    let payload_len = writer.len;
    let crc = crc32(&out[HEADER_BYTES..HEADER_BYTES + payload_len]);
    write_header(REPOSITORY_MAGIC, payload_len, crc, out)
}

/// Decodes repository freshness state, rejecting inconsistent channels.
pub fn decode_repository_state(data: &[u8]) -> Result<RepositoryState, PackagePersistenceError> {
    let mut reader = validate_header(REPOSITORY_MAGIC, data, MAX_REPOSITORY_STATE_BYTES)?;
    let expected_channel =
        Channel::from_code(reader.u32()?).ok_or(PackagePersistenceError::Corrupt)?;
    let accepted = match reader.u8()? {
        0 => None,
        1 => {
            let channel =
                Channel::from_code(reader.u32()?).ok_or(PackagePersistenceError::Corrupt)?;
            if channel != expected_channel {
                return Err(PackagePersistenceError::Corrupt);
            }
            let key_id = reader.u32()?;
            if key_id == 0 {
                return Err(PackagePersistenceError::Corrupt);
            }
            let sequence = reader.u64()?;
            let hash_bytes = reader.take(32)?;
            let mut payload_hash = [0u8; 32];
            payload_hash.copy_from_slice(hash_bytes);
            let expires_at = reader.u64()?;
            Some(AcceptedMetadata {
                channel,
                key_id,
                sequence,
                payload_hash: Digest32(payload_hash),
                expires_at,
            })
        }
        _ => return Err(PackagePersistenceError::Corrupt),
    };
    if reader.remaining() != 0 {
        return Err(PackagePersistenceError::Corrupt);
    }
    Ok(RepositoryState {
        expected_channel,
        accepted,
    })
}

fn map_storage(error: PackageStorageError) -> PackagePersistenceError {
    match error {
        PackageStorageError::TooLarge => PackagePersistenceError::TooLarge,
        PackageStorageError::Unavailable | PackageStorageError::Io => {
            PackagePersistenceError::StorageUnavailable
        }
    }
}

/// Saves a package database through an atomic storage callback.
pub fn save_package_database<S: PackageStorage>(
    database: &PackageDatabase,
    storage: &mut S,
) -> Result<usize, PackagePersistenceError> {
    let mut buffer = [0u8; MAX_PACKAGE_DATABASE_BYTES];
    let len = encode_package_database(database, &mut buffer)?;
    storage.store_atomic(&buffer[..len]).map_err(map_storage)?;
    Ok(len)
}

/// Loads and validates a package database snapshot.
pub fn load_package_database<S: PackageStorage>(
    storage: &S,
) -> Result<PackageDatabase, PackagePersistenceError> {
    let mut buffer = [0u8; MAX_PACKAGE_DATABASE_BYTES];
    let len = storage.load(&mut buffer).map_err(map_storage)?;
    if len > MAX_PACKAGE_DATABASE_BYTES {
        return Err(PackagePersistenceError::TooLarge);
    }
    decode_package_database(&buffer[..len])
}

/// Saves repository state through an atomic storage callback.
pub fn save_repository_state<S: PackageStorage>(
    state: &RepositoryState,
    storage: &mut S,
) -> Result<usize, PackagePersistenceError> {
    let mut buffer = [0u8; MAX_REPOSITORY_STATE_BYTES];
    let len = encode_repository_state(state, &mut buffer)?;
    storage.store_atomic(&buffer[..len]).map_err(map_storage)?;
    Ok(len)
}

/// Loads repository state from storage.
pub fn load_repository_state<S: PackageStorage>(
    storage: &S,
) -> Result<RepositoryState, PackagePersistenceError> {
    let mut buffer = [0u8; MAX_REPOSITORY_STATE_BYTES];
    let len = storage.load(&mut buffer).map_err(map_storage)?;
    if len > MAX_REPOSITORY_STATE_BYTES {
        return Err(PackagePersistenceError::TooLarge);
    }
    decode_repository_state(&buffer[..len])
}

/// Returns true when a bundle filesystem path is a canonical package install
/// path safe for the bounded adapter.
pub fn validate_install_path(path: &str) -> bool {
    if path.is_empty()
        || path.len() > MAX_INSTALL_PATH_BYTES
        || !path.starts_with('/')
        || path.ends_with('/')
        || path
            .as_bytes()
            .iter()
            .any(|b| *b == 0 || *b < 0x20 || *b == 0x7f)
    {
        return false;
    }
    let mut component_seen = false;
    for component in path.split('/').skip(1) {
        if component.is_empty() || component == "." || component == ".." || component.contains('\\')
        {
            return false;
        }
        component_seen = true;
    }
    if !component_seen {
        return false;
    }
    let first = path.split('/').nth(1).unwrap_or("");
    let second = path.split('/').nth(2).unwrap_or("");
    match first {
        "system" => second == "apps",
        "users" => {
            let owner = second;
            !owner.is_empty() && path.split('/').nth(3) == Some("apps")
        }
        _ => false,
    }
}

/// Bounded in-memory `PackageFileSystem` adapter for host/service integration.
///
/// Paths are validated against the canonical install namespace; data is copied
/// into fixed capacity (`FILE_CAP` per file, `MAX_FILES` entries). A real
/// storage service can implement the same trait over 4 KiB streaming writes.
pub struct MemoryPackageFileSystem<const FILE_CAP: usize = 256, const MAX_FILES: usize = 32> {
    entries: [Option<MemoryFile<FILE_CAP>>; MAX_FILES],
}

struct MemoryFile<const FILE_CAP: usize> {
    path: [u8; MAX_INSTALL_PATH_BYTES],
    path_len: u16,
    mode: u16,
    data: [u8; FILE_CAP],
    data_len: usize,
}

impl<const FILE_CAP: usize, const MAX_FILES: usize> Default
    for MemoryPackageFileSystem<FILE_CAP, MAX_FILES>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<const FILE_CAP: usize, const MAX_FILES: usize> MemoryPackageFileSystem<FILE_CAP, MAX_FILES> {
    /// Creates an empty bounded filesystem adapter.
    pub fn new() -> Self {
        Self {
            entries: [const { None }; MAX_FILES],
        }
    }

    /// Number of stored files.
    pub fn file_count(&self) -> usize {
        self.entries.iter().flatten().count()
    }

    /// Reads one stored file and its permission mode.
    pub fn read_file(&self, path: &str) -> Option<(&[u8], u16)> {
        let entry = self.find(path)?;
        let len = entry.data_len.min(FILE_CAP);
        Some((&entry.data[..len], entry.mode))
    }

    /// Removes every file (used by tests/reformat flows).
    pub fn clear(&mut self) {
        for slot in &mut self.entries {
            *slot = None;
        }
    }

    fn find(&self, path: &str) -> Option<&MemoryFile<FILE_CAP>> {
        if !validate_install_path(path) {
            return None;
        }
        self.entries.iter().flatten().find(|entry| {
            core::str::from_utf8(&entry.path[..usize::from(entry.path_len)])
                .is_ok_and(|stored| stored == path)
        })
    }

    fn find_index(&self, path: &str) -> Option<usize> {
        self.entries.iter().position(|slot| {
            slot.as_ref().is_some_and(|entry| {
                core::str::from_utf8(&entry.path[..usize::from(entry.path_len)])
                    .is_ok_and(|stored| stored == path)
            })
        })
    }
}

impl<const FILE_CAP: usize, const MAX_FILES: usize> crate::transaction::PackageFileSystem
    for MemoryPackageFileSystem<FILE_CAP, MAX_FILES>
{
    fn write_file(&mut self, path: &str, data: &[u8], mode: u16) -> Result<(), PackageError> {
        if !validate_install_path(path) || mode & !0o777 != 0 {
            return Err(PackageError::InvalidPath);
        }
        if data.len() > FILE_CAP {
            return Err(PackageError::Capacity);
        }
        let existing = self.find_index(path);
        let slot = match existing {
            Some(index) => index,
            None => self
                .entries
                .iter()
                .position(|slot| slot.is_none())
                .ok_or(PackageError::Capacity)?,
        };
        let mut entry = MemoryFile {
            path: [0u8; MAX_INSTALL_PATH_BYTES],
            path_len: path.len() as u16,
            mode,
            data: [0u8; FILE_CAP],
            data_len: data.len(),
        };
        entry.path[..path.len()].copy_from_slice(path.as_bytes());
        entry.data[..data.len()].copy_from_slice(data);
        self.entries[slot] = Some(entry);
        Ok(())
    }

    fn remove_file(&mut self, path: &str) -> Result<(), PackageError> {
        if !validate_install_path(path) {
            return Err(PackageError::InvalidPath);
        }
        let index = self.find_index(path).ok_or(PackageError::FileSystem)?;
        self.entries[index] = None;
        Ok(())
    }

    fn file_exists(&self, path: &str) -> bool {
        self.find(path).is_some()
    }

    fn file_len(&self, path: &str) -> Option<u64> {
        self.find(path).map(|entry| entry.data_len as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{HistoryAction, PackageDatabase, PackageKey};
    use crate::transaction::{
        PackageFileSystem, PackagePayload, install_package, rollback_package, update_package,
    };
    use crate::types::{PackageId, PackagePath, Permission};
    use nova_formats::{ARCHIVE_MAGIC, parse_package_archive};
    use std::vec::Vec;

    fn id(text: &str) -> PackageId {
        PackageId::parse(text).unwrap()
    }

    fn manifest(version: &str, file_bytes: &[u8]) -> PackageManifest {
        let mut manifest = PackageManifest::new(
            id("org.nova.demo"),
            Version::parse(version).unwrap(),
            PackageScope::System,
            UserLabel::EMPTY,
        );
        manifest
            .set_permissions(Permission::NetworkInternet.bit())
            .unwrap();
        manifest
            .push_dependency(Dependency::parse("org.nova.lib^1.0.0").unwrap())
            .unwrap();
        manifest.push_conflict(id("org.nova.old")).unwrap();
        manifest
            .files
            .push(InstalledFile {
                path: PackagePath::parse("bin/demo").unwrap(),
                sha256: Digest32::compute(file_bytes),
                size: file_bytes.len() as u64,
                mode: 0o755,
            })
            .unwrap();
        manifest
    }

    fn archive(files: &[(&str, u16, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(ARCHIVE_MAGIC);
        out.extend_from_slice(&(files.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for (path, mode, data) in files {
            let path_bytes = path.as_bytes();
            out.extend_from_slice(&(path_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(&mode.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(data.len() as u64).to_le_bytes());
            out.extend_from_slice(Digest32::compute(data).as_bytes());
            out.extend_from_slice(path_bytes);
            out.extend_from_slice(data);
        }
        out
    }

    struct MemoryStorage {
        bytes: [u8; MAX_PACKAGE_DATABASE_BYTES],
        len: usize,
    }

    impl MemoryStorage {
        fn new() -> Self {
            Self {
                bytes: [0u8; MAX_PACKAGE_DATABASE_BYTES],
                len: 0,
            }
        }
    }

    impl PackageStorage for MemoryStorage {
        fn load(&self, out: &mut [u8]) -> Result<usize, PackageStorageError> {
            if out.len() < self.len {
                return Err(PackageStorageError::TooLarge);
            }
            out[..self.len].copy_from_slice(&self.bytes[..self.len]);
            Ok(self.len)
        }

        fn store_atomic(&mut self, bytes: &[u8]) -> Result<(), PackageStorageError> {
            if bytes.len() > self.bytes.len() {
                return Err(PackageStorageError::TooLarge);
            }
            self.bytes[..bytes.len()].copy_from_slice(bytes);
            self.len = bytes.len();
            Ok(())
        }
    }

    #[test]
    fn archive_install_persist_reload_and_rollback_history_survives() {
        let v1_bytes = b"demo-v1-binary";
        let archive1 = archive(&[("bin/demo", 0o755, v1_bytes)]);
        let view1 = parse_package_archive(&archive1).unwrap();
        let manifest1 = manifest("1.0.0", v1_bytes);
        assert_eq!(view1.entry(0).unwrap().path, "bin/demo");
        let mut payload1 = PackagePayload::new();
        for entry in view1.iter() {
            payload1
                .push(PackagePath::parse(entry.path).unwrap(), entry.data)
                .unwrap();
        }
        payload1.verify(&manifest1).unwrap();
        let mut files = MemoryPackageFileSystem::<256, 32>::new();
        let mut db = PackageDatabase::new();
        install_package(
            &mut db,
            &mut files,
            manifest1,
            &payload1,
            Permission::NetworkInternet.bit(),
            false,
            true,
            10,
        )
        .unwrap();
        let key = PackageKey::system(id("org.nova.demo"));
        assert!(files.file_exists("/system/apps/org.nova.demo/1.0.0/bin/demo"));
        assert_eq!(
            files.read_file("/system/apps/org.nova.demo/1.0.0/bin/demo"),
            Some((v1_bytes.as_slice(), 0o755))
        );

        let v2_bytes = b"demo-v2-binary-longer";
        let archive2 = archive(&[("bin/demo", 0o755, v2_bytes)]);
        let view2 = parse_package_archive(&archive2).unwrap();
        let manifest2 = manifest("2.0.0", v2_bytes);
        let mut payload2 = PackagePayload::new();
        for entry in view2.iter() {
            payload2
                .push(PackagePath::parse(entry.path).unwrap(), entry.data)
                .unwrap();
        }
        update_package(
            &mut db,
            &mut files,
            manifest2,
            &payload2,
            Permission::NetworkInternet.bit(),
            false,
            true,
            false,
            false,
            20,
        )
        .unwrap();
        assert!(files.file_exists("/system/apps/org.nova.demo/2.0.0/bin/demo"));
        assert!(files.file_exists("/system/apps/org.nova.demo/1.0.0/bin/demo"));
        rollback_package(&mut db, &files, key, 30).unwrap();
        assert_eq!(
            db.find(key).unwrap().manifest.version,
            Version::new(1, 0, 0)
        );
        assert_eq!(db.history_len(), 3);
        assert!(
            db.history()
                .any(|entry| entry.action == HistoryAction::RolledBack)
        );

        let mut buffer = [0u8; MAX_PACKAGE_DATABASE_BYTES];
        let len = encode_package_database(&db, &mut buffer).unwrap();
        let mut restored = decode_package_database(&buffer[..len]).unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored.history_len(), 3);
        let restored_pkg = restored.find(key).unwrap();
        assert_eq!(restored_pkg.manifest.version, Version::new(1, 0, 0));
        assert_eq!(restored_pkg.granted, Permission::NetworkInternet.bit());
        assert!(restored_pkg.previous.is_some());
        let dep = restored_pkg.manifest.dependencies().next().unwrap();
        assert_eq!(dep.id, id("org.nova.lib"));
        assert_eq!(
            dep.constraint,
            VersionConstraint::Caret(Version::new(1, 0, 0))
        );
        assert_eq!(restored_pkg.manifest.conflicts().count(), 1);
        let file = restored_pkg.manifest.files.get(0).unwrap();
        assert_eq!(file.sha256, Digest32::compute(v1_bytes));
        assert_eq!(file.mode, 0o755);
        assert_eq!(file.size, v1_bytes.len() as u64);
        // DB remains usable for another update after reload.
        restored.record_rejected(key, Some(Version::new(1, 0, 0)), 40);
        assert_eq!(restored.history_len(), 4);
    }

    #[test]
    fn atomic_storage_helpers_roundtrip_and_tamper_fail_closed() {
        let mut db = PackageDatabase::new();
        let mut fs = MemoryPackageFileSystem::<256, 32>::new();
        let data = b"small";
        let manifest = manifest("1.0.0", data);
        let mut payload = PackagePayload::new();
        payload
            .push(PackagePath::parse("bin/demo").unwrap(), data)
            .unwrap();
        install_package(
            &mut db,
            &mut fs,
            manifest,
            &payload,
            Permission::NetworkInternet.bit(),
            false,
            true,
            1,
        )
        .unwrap();
        let mut storage = MemoryStorage::new();
        let len = save_package_database(&db, &mut storage).unwrap();
        assert_eq!(storage.len, len);
        let loaded = load_package_database(&storage).unwrap();
        assert_eq!(loaded.len(), 1);
        // Corruption at header/payload/truncation/trailing bytes fails.
        for index in [0usize, 8, 12, HEADER_BYTES, len - 1] {
            let mut bad = storage.bytes[..len].to_vec();
            bad[index] ^= 0x40;
            assert!(decode_package_database(&bad).is_err(), "byte {index}");
        }
        assert_eq!(
            decode_package_database(&storage.bytes[..len - 1]).map(|_| ()),
            Err(PackagePersistenceError::Corrupt)
        );
        let mut trailing = storage.bytes[..len].to_vec();
        trailing.push(0);
        assert!(decode_package_database(&trailing).is_err());
        let mut version = storage.bytes[..len].to_vec();
        version[8] = 2;
        assert!(matches!(
            decode_package_database(&version),
            Err(PackagePersistenceError::UnsupportedVersion)
        ));
        let mut small = [0u8; 10];
        assert_eq!(
            encode_package_database(&db, &mut small),
            Err(PackagePersistenceError::BufferTooSmall)
        );
    }

    #[test]
    fn repository_state_roundtrip_and_validation() {
        let mut state = RepositoryState::new(Channel::Stable);
        assert_eq!(state.accepted_sequence(), None);
        let mut buffer = [0u8; MAX_REPOSITORY_STATE_BYTES];
        let len = encode_repository_state(&state, &mut buffer).unwrap();
        let decoded = decode_repository_state(&buffer[..len]).unwrap();
        assert_eq!(decoded.expected_channel(), Channel::Stable);
        assert_eq!(decoded.accepted(), None);
        let info = nova_formats::RepoMetadataInfo {
            channel: Channel::Stable,
            key_id: 7,
            sequence: 5,
            issued_at: 10,
            expires_at: 100,
            payload_hash: Digest32::compute(b"repo-payload"),
        };
        state.accept_verified(info, 20).unwrap();
        let len = encode_repository_state(&state, &mut buffer).unwrap();
        let decoded = decode_repository_state(&buffer[..len]).unwrap();
        let accepted = decoded.accepted().unwrap();
        assert_eq!(accepted.channel, Channel::Stable);
        assert_eq!(accepted.key_id, 7);
        assert_eq!(accepted.sequence, 5);
        assert_eq!(accepted.payload_hash, Digest32::compute(b"repo-payload"));
        assert_eq!(accepted.expires_at, 100);
        assert_eq!(decoded.ensure_usable(50).unwrap().sequence, 5);
        let mut tampered = buffer[..len].to_vec();
        tampered[13] ^= 1;
        assert!(decode_repository_state(&tampered).is_err());
        let mut version = buffer[..len].to_vec();
        version[8] = 2;
        assert!(matches!(
            decode_repository_state(&version),
            Err(PackagePersistenceError::UnsupportedVersion)
        ));
        // Wrong-channel payload rejected through CRC-valid manual encode.
        let mut wrong = RepositoryState::new(Channel::Development);
        wrong.accepted = Some(accepted);
        let len = encode_repository_state(&wrong, &mut buffer).unwrap();
        assert_eq!(
            decode_repository_state(&buffer[..len]).map(|_| ()),
            Err(PackagePersistenceError::Corrupt)
        );
    }

    #[test]
    fn memory_filesystem_adapter_validates_paths_bounds_and_replacement() {
        let mut fs = MemoryPackageFileSystem::<16, 2>::new();
        let path = "/system/apps/org.nova.demo/1.0.0/bin/demo";
        fs.write_file(path, b"one", 0o755).unwrap();
        assert_eq!(fs.read_file(path), Some((b"one".as_slice(), 0o755)));
        fs.write_file(path, b"two", 0o644).unwrap();
        assert_eq!(fs.file_count(), 1);
        assert_eq!(fs.file_len(path), Some(3));
        let other = "/users/alice/apps/org.nova.demo/1.0.0/bin/demo";
        fs.write_file(other, b"user", 0o700).unwrap();
        assert_eq!(fs.file_count(), 2);
        assert_eq!(
            fs.write_file("/system/apps/org.nova.demo/1.0.0/third", b"x", 0o644),
            Err(PackageError::Capacity)
        );
        for bad in [
            "",
            "relative/path",
            "/system/apps/../etc/passwd",
            "/system/apps/org.nova.demo/1.0.0/",
            "/system/apps//double",
            "/etc/passwd",
            "/users/alice/not-apps/file",
            "/system/apps/org.nova.demo/1.0.0/a\u{0}b",
            "/system/apps/org.nova.demo/1.0.0/a\\b",
        ] {
            assert!(!validate_install_path(bad), "accepted {bad:?}");
            assert_eq!(
                fs.write_file(bad, b"x", 0o644),
                Err(PackageError::InvalidPath),
                "wrote {bad:?}"
            );
        }
        assert_eq!(
            fs.write_file("/system/apps/org.nova.demo/1.0.0/big", &[0u8; 17], 0o644),
            Err(PackageError::Capacity)
        );
        assert_eq!(fs.remove_file(other), Ok(()));
        assert_eq!(fs.remove_file(other), Err(PackageError::FileSystem));
        assert!(!fs.file_exists(other));
    }

    #[test]
    fn malformed_database_fields_fail_closed() {
        // Build a valid snapshot then flip a structural count/byte with a
        // recomputed CRC to prove field-level validation, not just CRC.
        let mut manifest = manifest("1.0.0", b"x");
        let mut db = PackageDatabase::new();
        let mut fs = MemoryPackageFileSystem::<256, 32>::new();
        let mut payload = PackagePayload::new();
        payload
            .push(PackagePath::parse("bin/demo").unwrap(), b"x")
            .unwrap();
        // Intentionally supply a manifest whose declared permission exceeds
        // granted; install rejects it before encoding.
        let _ = manifest.set_permissions(
            Permission::NetworkInternet
                .bit()
                .union(Permission::AudioPlayback.bit()),
        );
        assert_eq!(
            install_package(
                &mut db,
                &mut fs,
                manifest,
                &payload,
                Permission::NetworkInternet.bit(),
                false,
                true,
                1
            ),
            Err(PackageError::ConsentRequired)
        );
        let mut buffer = [0u8; MAX_PACKAGE_DATABASE_BYTES];
        let len = encode_package_database(&db, &mut buffer).unwrap();
        let decoded = decode_package_database(&buffer[..len]).unwrap();
        assert!(decoded.is_empty());
        assert_eq!(decoded.history_len(), 1);
        assert_eq!(
            decoded.history().next().unwrap().action,
            HistoryAction::Rejected
        );
        // CRC-valid garbage counts reject.
        let mut forged = buffer[..len].to_vec();
        forged[HEADER_BYTES] = MAX_PACKAGES as u8 + 1;
        let payload_bytes = &forged[HEADER_BYTES..];
        let crc = crc32(payload_bytes);
        forged[12..16].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(
            decode_package_database(&forged).map(|_| ()),
            Err(PackagePersistenceError::Corrupt)
        );
    }
}
