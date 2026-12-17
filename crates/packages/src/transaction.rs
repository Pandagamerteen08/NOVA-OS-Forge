//! Staged package filesystem transactions.
//!
//! Package archives are verified before any file is written. Files are written
//! into version-specific paths first and the database commits last. A failed
//! fresh install or update removes the files written by that transaction. The
//! trait is deliberately small so the trusted storage service can implement it
//! with 4 KiB streaming writes.

use nova_formats::Digest32;

use crate::db::{InstalledPackage, PackageDatabase, PackageKey};
use crate::error::PackageError;
use crate::types::{
    MAX_INSTALL_PATH_BYTES, MAX_PACKAGE_FILES, PackageManifest, PackagePath, PackageScope,
    Permissions, format_file_path,
};

/// Maximum total bytes accounted across active and previous package files.
pub const MAX_STORE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_REMOVE_FILES: usize = MAX_PACKAGE_FILES * 2;

/// Abstract filesystem operations used by package transactions.
pub trait PackageFileSystem {
    /// Creates or replaces one file through the trusted storage layer.
    fn write_file(&mut self, path: &str, data: &[u8], mode: u16) -> Result<(), PackageError>;
    /// Removes one file. Returns an error when the file does not exist.
    fn remove_file(&mut self, path: &str) -> Result<(), PackageError>;
    /// Returns true when a regular file exists at `path`.
    fn file_exists(&self, path: &str) -> bool;
    /// Returns the byte length of a regular file, or `None` when absent.
    fn file_len(&self, path: &str) -> Option<u64>;
}

/// One file payload borrowed from a verified package archive.
#[derive(Clone, Copy)]
pub struct PackageFileData<'a> {
    /// Relative package path.
    pub path: PackagePath,
    /// File content bytes.
    pub data: &'a [u8],
}

/// Bounded payload collection matching a package manifest's file set.
pub struct PackagePayload<'a> {
    files: [Option<PackageFileData<'a>>; MAX_PACKAGE_FILES],
    len: usize,
}

impl<'a> PackagePayload<'a> {
    /// Creates an empty payload.
    pub const fn new() -> Self {
        Self {
            files: [None; MAX_PACKAGE_FILES],
            len: 0,
        }
    }

    /// Adds one file payload, rejecting duplicates and overflow.
    pub fn push(&mut self, path: PackagePath, data: &'a [u8]) -> Result<(), PackageError> {
        if self.len >= MAX_PACKAGE_FILES {
            return Err(PackageError::Capacity);
        }
        if self.files[..self.len]
            .iter()
            .flatten()
            .any(|existing| existing.path == path)
        {
            return Err(PackageError::FileMismatch);
        }
        self.files[self.len] = Some(PackageFileData { path, data });
        self.len += 1;
        Ok(())
    }

    /// Number of payload files.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// True when no payload files were supplied.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn get(&self, index: usize) -> Option<PackageFileData<'a>> {
        if index >= self.len {
            return None;
        }
        self.files[index]
    }

    /// Validates that the payload matches the manifest's paths, digests, sizes
    /// and modes exactly.
    pub fn verify(&self, manifest: &PackageManifest) -> Result<(), PackageError> {
        manifest.validate()?;
        if self.len() != manifest.files.len() {
            return Err(PackageError::FileMismatch);
        }
        for expected in manifest.files.iter() {
            let mut found = None;
            for index in 0..self.len() {
                if let Some(file) = self.get(index)
                    && file.path == expected.path
                {
                    found = Some(file);
                    break;
                }
            }
            let Some(file) = found else {
                return Err(PackageError::FileMismatch);
            };
            if expected.mode & !0o777 != 0 {
                return Err(PackageError::InvalidMode);
            }
            if file.data.len() as u64 != expected.size {
                return Err(PackageError::SizeMismatch);
            }
            if !Digest32::compute(file.data).equals_constant_time(&expected.sha256) {
                return Err(PackageError::HashMismatch);
            }
        }
        Ok(())
    }

    fn file_for(&self, path: PackagePath) -> Option<&'a [u8]> {
        self.files[..self.len]
            .iter()
            .flatten()
            .find(|file| file.path == path)
            .map(|file| file.data)
    }
}

impl Default for PackagePayload<'_> {
    fn default() -> Self {
        Self::new()
    }
}

fn full_path<'a>(
    manifest: &PackageManifest,
    path: PackagePath,
    buffer: &'a mut [u8; MAX_INSTALL_PATH_BYTES],
) -> Result<(usize, &'a str), PackageError> {
    let len = format_file_path(manifest, path, buffer)?;
    let text = core::str::from_utf8(&buffer[..len]).map_err(|_| PackageError::InvalidPath)?;
    Ok((len, text))
}

fn manifest_bytes(manifest: &PackageManifest) -> Result<u64, PackageError> {
    let mut total = 0u64;
    for file in manifest.files.iter() {
        total = total
            .checked_add(file.size)
            .ok_or(PackageError::SizeMismatch)?;
    }
    Ok(total)
}

fn verify_targets_absent<FS: PackageFileSystem>(
    fs: &FS,
    manifest: &PackageManifest,
) -> Result<(), PackageError> {
    for file in manifest.files.iter() {
        let mut buffer = [0u8; MAX_INSTALL_PATH_BYTES];
        let (_, path) = full_path(manifest, file.path, &mut buffer)?;
        if fs.file_exists(path) {
            return Err(PackageError::State);
        }
    }
    Ok(())
}

fn remove_written<FS: PackageFileSystem>(fs: &mut FS, manifest: &PackageManifest, written: usize) {
    let mut index = written;
    while index > 0 {
        index -= 1;
        if let Some(file) = manifest.files.get(index) {
            let mut buffer = [0u8; MAX_INSTALL_PATH_BYTES];
            if let Ok((_, path)) = full_path(manifest, file.path, &mut buffer) {
                let _ = fs.remove_file(path);
            }
        }
    }
}

fn write_files<FS: PackageFileSystem>(
    fs: &mut FS,
    manifest: &PackageManifest,
    payload: &PackagePayload<'_>,
) -> Result<(), PackageError> {
    for (written, file) in manifest.files.iter().enumerate() {
        let Some(data) = payload.file_for(file.path) else {
            remove_written(fs, manifest, written);
            return Err(PackageError::FileMismatch);
        };
        let mut buffer = [0u8; MAX_INSTALL_PATH_BYTES];
        let (_, path) = full_path(manifest, file.path, &mut buffer)?;
        if let Err(error) = fs.write_file(path, data, file.mode) {
            remove_written(fs, manifest, written);
            return Err(error);
        }
    }
    Ok(())
}

fn verify_files_present<FS: PackageFileSystem>(
    fs: &FS,
    manifest: &PackageManifest,
) -> Result<(), PackageError> {
    for file in manifest.files.iter() {
        let mut buffer = [0u8; MAX_INSTALL_PATH_BYTES];
        let (_, path) = full_path(manifest, file.path, &mut buffer)?;
        if fs.file_len(path) != Some(file.size) {
            return Err(PackageError::MissingPreviousFiles);
        }
    }
    Ok(())
}

fn remove_manifest_files<FS: PackageFileSystem>(
    fs: &mut FS,
    manifest: &PackageManifest,
) -> Result<(), PackageError> {
    for file in manifest.files.iter() {
        let mut buffer = [0u8; MAX_INSTALL_PATH_BYTES];
        let (_, path) = full_path(manifest, file.path, &mut buffer)?;
        fs.remove_file(path)?;
    }
    Ok(())
}

/// Installs a verified package through the staged transaction boundary.
///
/// All validation and digest/size checks happen before the first write. On a
/// write failure, files written by this call are removed and the database is
/// unchanged. The database commits only after every file is staged.
#[allow(clippy::too_many_arguments)]
pub fn install_package<FS: PackageFileSystem>(
    db: &mut PackageDatabase,
    fs: &mut FS,
    manifest: PackageManifest,
    payload: &PackagePayload<'_>,
    granted: Permissions,
    autostart_consent: bool,
    admin_approved: bool,
    now: u64,
) -> Result<(), PackageError> {
    let key = PackageKey::from_manifest(&manifest);
    let result = (|| -> Result<(), PackageError> {
        db.precheck_install(&manifest, granted, autostart_consent, admin_approved)?;
        payload.verify(&manifest)?;
        let new_bytes = manifest_bytes(&manifest)?;
        let total = db
            .total_bytes()
            .checked_add(new_bytes)
            .ok_or(PackageError::Capacity)?;
        if total > MAX_STORE_BYTES {
            return Err(PackageError::Capacity);
        }
        verify_targets_absent(fs, &manifest)?;
        write_files(fs, &manifest, payload)?;
        if let Err(error) = db.commit_install(manifest, granted, autostart_consent, now) {
            remove_written(fs, &manifest, manifest.files.len());
            return Err(error);
        }
        Ok(())
    })();
    if result.is_err() {
        db.record_rejected(key, Some(manifest.version), now);
    }
    result
}

/// Updates an installed package using version-specific staged files.
#[allow(clippy::too_many_arguments)]
pub fn update_package<FS: PackageFileSystem>(
    db: &mut PackageDatabase,
    fs: &mut FS,
    manifest: PackageManifest,
    payload: &PackagePayload<'_>,
    granted: Permissions,
    autostart_consent: bool,
    admin_approved: bool,
    allow_downgrade: bool,
    permission_increase_approved: bool,
    now: u64,
) -> Result<(), PackageError> {
    let key = PackageKey::from_manifest(&manifest);
    let result = (|| -> Result<(), PackageError> {
        db.precheck_update(
            &manifest,
            granted,
            autostart_consent,
            admin_approved,
            allow_downgrade,
            permission_increase_approved,
        )?;
        payload.verify(&manifest)?;
        let old = *db.find(key).ok_or(PackageError::NotInstalled)?;
        let old_bytes = manifest_bytes(&old.manifest)?;
        let new_bytes = manifest_bytes(&manifest)?;
        let total = db
            .total_bytes()
            .checked_sub(old_bytes)
            .and_then(|value| value.checked_add(new_bytes))
            .ok_or(PackageError::Capacity)?;
        if total > MAX_STORE_BYTES {
            return Err(PackageError::Capacity);
        }
        verify_targets_absent(fs, &manifest)?;
        write_files(fs, &manifest, payload)?;
        if let Err(error) = db.commit_update(manifest, granted, autostart_consent, now) {
            remove_written(fs, &manifest, manifest.files.len());
            return Err(error);
        }
        Ok(())
    })();
    if result.is_err() {
        db.record_rejected(key, Some(manifest.version), now);
    }
    result
}

/// Removes all active and retained previous files, then commits the database
/// change. Every path is checked before the first removal.
pub fn remove_package<FS: PackageFileSystem>(
    db: &mut PackageDatabase,
    fs: &mut FS,
    key: PackageKey,
    now: u64,
) -> Result<InstalledPackage, PackageError> {
    let result = (|| -> Result<InstalledPackage, PackageError> {
        db.precheck_remove(key)?;
        let package = *db.find(key).ok_or(PackageError::NotInstalled)?;
        verify_files_present(fs, &package.manifest)?;
        if let Some(previous) = package.previous {
            verify_files_present(fs, &previous.manifest)?;
        }
        // Count the deletion set explicitly; both manifests are bounded.
        let mut expected = 0usize;
        expected += package.manifest.files.len();
        if let Some(previous) = package.previous {
            expected += previous.manifest.files.len();
        }
        if expected > MAX_REMOVE_FILES {
            return Err(PackageError::Capacity);
        }
        remove_manifest_files(fs, &package.manifest)?;
        if let Some(previous) = package.previous {
            remove_manifest_files(fs, &previous.manifest)?;
        }
        db.commit_remove(key, now)
    })();
    if result.is_err() {
        db.record_rejected(key, Some(package_version(db, key)), now);
    }
    result
}

fn package_version(db: &PackageDatabase, key: PackageKey) -> crate::types::Version {
    db.find(key)
        .map_or(crate::types::Version::new(0, 0, 0), |package| {
            package.manifest.version
        })
}

/// Rolls back to the retained previous version after verifying its files are
/// still present with the recorded sizes. No file is written or removed.
pub fn rollback_package<FS: PackageFileSystem>(
    db: &mut PackageDatabase,
    fs: &FS,
    key: PackageKey,
    now: u64,
) -> Result<(), PackageError> {
    let result = (|| -> Result<(), PackageError> {
        let previous = db.precheck_rollback(key)?;
        verify_files_present(fs, &previous.manifest)?;
        if let Some(current) = db.find(key) {
            verify_files_present(fs, &current.manifest)?;
        }
        db.commit_rollback(key, now)?;
        Ok(())
    })();
    if result.is_err() {
        db.record_rejected(key, None, now);
    }
    result
}

/// Convenience check for whether a file system belongs to a user or system
/// package; exposed for callers that need to choose their grant path.
pub const fn package_is_system(manifest: &PackageManifest) -> bool {
    matches!(manifest.scope, PackageScope::System)
}
