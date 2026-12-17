//! Bounded `.npkg` archive view and path validation.
//!
//! The archive is a simple deterministic sequence after the signed container
//! header. It never writes files to disk: callers receive validated borrowed
//! views and must stage/commit files through the trusted storage service.

use crate::FormatError;
use crate::crypto::Digest32;

/// Archive section magic.
pub const ARCHIVE_MAGIC: &[u8; 8] = b"NOVAPKG1";
/// Fixed archive header length.
pub const ARCHIVE_HEADER_LEN: usize = 16;
/// Fixed per-file entry header length.
pub const ARCHIVE_ENTRY_HEADER_LEN: usize = 48;
/// Maximum archived files in one package.
pub const MAX_ARCHIVE_ENTRIES: usize = 64;
/// Maximum byte length of one archive path.
pub const MAX_ARCHIVE_PATH_LEN: usize = 255;
/// Maximum byte length of one archived file.
pub const MAX_ARCHIVE_FILE_BYTES: usize = 8 * 1024 * 1024;
/// Allowed mode bits for archived files (no setuid, setgid or sticky bits).
pub const ALLOWED_FILE_MODE: u16 = 0o777;

/// One validated file view into a package archive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArchiveEntry<'a> {
    /// Sanitised relative path.
    pub path: &'a str,
    /// Permission bits, restricted to `ALLOWED_FILE_MODE`.
    pub mode: u16,
    /// File bytes borrowed from the signed payload.
    pub data: &'a [u8],
    /// SHA-256 digest recorded in the archive header.
    pub sha256: Digest32,
}

/// Parsed and hash-verified package archive.
#[derive(Clone, Copy, Debug)]
pub struct ArchiveView<'a> {
    entries: [Option<ArchiveEntry<'a>>; MAX_ARCHIVE_ENTRIES],
    len: usize,
}

impl<'a> ArchiveView<'a> {
    /// Returns the number of archived files.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns true when the archive has no files.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns one entry by index.
    pub fn entry(&self, index: usize) -> Option<ArchiveEntry<'a>> {
        self.entries.get(index).and_then(|slot| *slot)
    }

    /// Finds an entry by sanitised path.
    pub fn find(&self, path: &str) -> Option<ArchiveEntry<'a>> {
        self.entries
            .iter()
            .flatten()
            .find(|entry| entry.path == path)
            .copied()
    }

    /// Iterates over all entries in archive order.
    pub fn iter(&self) -> impl Iterator<Item = &ArchiveEntry<'a>> {
        self.entries.iter().flatten()
    }
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16, FormatError> {
    let end = offset.checked_add(2).ok_or(FormatError::Bounds)?;
    let bytes = data.get(offset..end).ok_or(FormatError::Bounds)?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32, FormatError> {
    let end = offset.checked_add(4).ok_or(FormatError::Bounds)?;
    let bytes = data.get(offset..end).ok_or(FormatError::Bounds)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(data: &[u8], offset: usize) -> Result<u64, FormatError> {
    let end = offset.checked_add(8).ok_or(FormatError::Bounds)?;
    let bytes = data.get(offset..end).ok_or(FormatError::Bounds)?;
    Ok(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

/// Checks a package-relative path. Absolute paths, drive letters, backslashes,
/// empty components, `.`/`..`, NUL/control characters, trailing slashes and
/// script/hook extensions are rejected.
pub fn validate_archive_path(path: &str) -> Result<(), FormatError> {
    if path.is_empty() || path.len() > MAX_ARCHIVE_PATH_LEN {
        return Err(if path.is_empty() {
            FormatError::InvalidPath
        } else {
            FormatError::NameTooLong
        });
    }
    if path.starts_with('/') || path.ends_with('/') || path.contains('\\') || path.contains(':') {
        return Err(FormatError::InvalidPath);
    }
    for byte in path.bytes() {
        if byte == 0 || byte < 0x20 || byte == 0x7f {
            return Err(FormatError::InvalidPath);
        }
    }
    for component in path.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return Err(FormatError::InvalidPath);
        }
        if component.len() > 128 {
            return Err(FormatError::NameTooLong);
        }
    }
    if let Some((_, extension)) = path.rsplit_once('.') {
        let forbidden = ["sh", "bash", "bat", "cmd", "ps1", "psm1"]
            .iter()
            .any(|candidate| extension.eq_ignore_ascii_case(candidate));
        if forbidden {
            return Err(FormatError::ScriptForbidden);
        }
    }
    Ok(())
}

/// Parses an archive payload, validates every path and verifies every file
/// SHA-256 digest. No filesystem writes occur.
pub fn parse_package_archive(payload: &[u8]) -> Result<ArchiveView<'_>, FormatError> {
    if payload.len() < ARCHIVE_HEADER_LEN {
        return Err(FormatError::TooSmall);
    }
    if &payload[0..8] != ARCHIVE_MAGIC {
        return Err(FormatError::BadMagic);
    }
    let file_count = read_u32(payload, 8)? as usize;
    let reserved = read_u32(payload, 12)?;
    if reserved != 0 {
        return Err(FormatError::MalformedHeader);
    }
    if file_count > MAX_ARCHIVE_ENTRIES {
        return Err(FormatError::TooLarge);
    }
    let mut view = ArchiveView {
        entries: [None; MAX_ARCHIVE_ENTRIES],
        len: 0,
    };
    let mut offset = ARCHIVE_HEADER_LEN;
    for index in 0..file_count {
        let header_end = offset
            .checked_add(ARCHIVE_ENTRY_HEADER_LEN + 2)
            .ok_or(FormatError::Bounds)?;
        if header_end > payload.len() {
            return Err(FormatError::Bounds);
        }
        let path_len = usize::from(read_u16(payload, offset)?);
        let mode = read_u16(payload, offset + 2)?;
        let flags = read_u32(payload, offset + 4)?;
        let data_len = read_u64(payload, offset + 8)?;
        if flags != 0 {
            return Err(FormatError::MalformedHeader);
        }
        if mode & !ALLOWED_FILE_MODE != 0 {
            return Err(FormatError::InvalidField);
        }
        if path_len == 0 || path_len > MAX_ARCHIVE_PATH_LEN {
            return Err(FormatError::InvalidPath);
        }
        if data_len > MAX_ARCHIVE_FILE_BYTES as u64 {
            return Err(FormatError::TooLarge);
        }
        let data_len = usize::try_from(data_len).map_err(|_| FormatError::TooLarge)?;
        let hash_offset = offset + 16;
        let mut hash = [0u8; 32];
        hash.copy_from_slice(
            payload
                .get(hash_offset..hash_offset + 32)
                .ok_or(FormatError::Bounds)?,
        );
        let stored_hash = Digest32(hash);
        let path_start = offset + ARCHIVE_ENTRY_HEADER_LEN;
        let path_end = path_start
            .checked_add(path_len)
            .ok_or(FormatError::Bounds)?;
        let path_bytes = payload
            .get(path_start..path_end)
            .ok_or(FormatError::Bounds)?;
        let path = core::str::from_utf8(path_bytes).map_err(|_| FormatError::InvalidPath)?;
        validate_archive_path(path)?;
        let data_start = path_end;
        let data_end = data_start
            .checked_add(data_len)
            .ok_or(FormatError::Bounds)?;
        let data = payload
            .get(data_start..data_end)
            .ok_or(FormatError::Bounds)?;
        let computed = Digest32::compute(data);
        if !computed.equals_constant_time(&stored_hash) {
            return Err(FormatError::HashMismatch);
        }
        for existing in view.entries.iter().flatten() {
            if existing.path == path {
                return Err(FormatError::Duplicate);
            }
        }
        view.entries[index] = Some(ArchiveEntry {
            path,
            mode,
            data,
            sha256: stored_hash,
        });
        view.len += 1;
        offset = data_end;
    }
    if offset != payload.len() {
        return Err(FormatError::Bounds);
    }
    Ok(view)
}

/// Parses and validates a package archive. Alias kept for callers that want an
/// explicit validation name.
pub fn validate_package_archive(payload: &[u8]) -> Result<ArchiveView<'_>, FormatError> {
    parse_package_archive(payload)
}
