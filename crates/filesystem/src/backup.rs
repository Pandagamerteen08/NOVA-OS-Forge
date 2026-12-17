//! Versioned backup archive with manifest, metadata and CRC32 file checks.
//!
//! The archive is a bounded binary stream: a 48-byte header, then one 48-byte
//! record header, UTF-8 path bytes and content bytes per regular file. A full
//! validation pass checks every record, path and content checksum before any
//! write happens. Restores use [`RestorePolicy`] for existing destination files
//! and report conflicts before writing.

use core::str;

use crate::novafs::{
    BlockDevice, Credentials, EntryKind, FsError, MAX_FILE_BYTES, MAX_PATH_BYTES, Mode, NovaFs,
    crc32, crc32_update, validate_path_syntax,
};

const ARCHIVE_MAGIC: [u8; 8] = *b"NVBACKUP";
const ARCHIVE_VERSION: u32 = 1;
const ARCHIVE_HEADER_LEN: usize = 48;
const RECORD_HEADER_LEN: usize = 48;
const HEADER_CHECKSUM_OFFSET: usize = 24;
const RECORD_HEADER_CHECKSUM_OFFSET: usize = 40;

/// Backup or restore error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupError {
    /// Filesystem operation failed.
    Fs(FsError),
    /// Archive is shorter than required.
    ArchiveTooShort,
    /// Archive magic is wrong.
    BadMagic,
    /// Archive version is not supported.
    UnsupportedVersion,
    /// Archive header checksum is wrong.
    HeaderChecksumMismatch,
    /// Record fields or checksum are invalid.
    InvalidRecord,
    /// File content checksum does not match the manifest.
    ContentChecksumMismatch,
    /// Output buffer for archive bytes is too small.
    BufferFull,
    /// Archive path is invalid.
    InvalidPath,
    /// Destination file conflicts with the policy.
    Conflict,
    /// Only regular files are stored in this archive version.
    UnsupportedEntry,
    /// A byte or file count would overflow.
    CounterOverflow,
}

impl From<FsError> for BackupError {
    fn from(error: FsError) -> Self {
        Self::Fs(error)
    }
}

/// Receives archive bytes in bounded chunks.
pub trait ArchiveSink {
    /// Writes all bytes or returns an error.
    fn write(&mut self, bytes: &[u8]) -> Result<(), BackupError>;
}

/// Bounded slice sink used for in-memory archive construction.
pub struct SliceSink<'a> {
    buffer: &'a mut [u8],
    position: usize,
}

impl<'a> SliceSink<'a> {
    /// Creates a sink over `buffer`.
    pub fn new(buffer: &'a mut [u8]) -> Self {
        Self {
            buffer,
            position: 0,
        }
    }

    /// Number of bytes written.
    pub fn len(&self) -> usize {
        self.position
    }

    /// Returns true when nothing was written.
    pub fn is_empty(&self) -> bool {
        self.position == 0
    }
}

impl ArchiveSink for SliceSink<'_> {
    fn write(&mut self, bytes: &[u8]) -> Result<(), BackupError> {
        let end = self
            .position
            .checked_add(bytes.len())
            .ok_or(BackupError::BufferFull)?;
        if end > self.buffer.len() {
            return Err(BackupError::BufferFull);
        }
        self.buffer[self.position..end].copy_from_slice(bytes);
        self.position = end;
        Ok(())
    }
}

/// Policy for a destination file that already exists.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RestorePolicy {
    /// Return [`BackupError::Conflict`] before writing any file.
    Fail,
    /// Leave the existing file untouched.
    Skip,
    /// Replace the existing file.
    Overwrite,
}

/// Summary returned by [`create_backup`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackupSummary {
    /// Number of files in the archive.
    pub files: u32,
    /// Total content bytes in the archive.
    pub payload_bytes: u64,
    /// Total archive bytes written.
    pub archive_bytes: u64,
}

/// Parsed archive header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArchiveHeader {
    /// Number of file records.
    pub file_count: u32,
    /// Total content bytes across all records.
    pub payload_bytes: u64,
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn parse_header(bytes: &[u8]) -> Result<ArchiveHeader, BackupError> {
    if bytes.len() < ARCHIVE_HEADER_LEN {
        return Err(BackupError::ArchiveTooShort);
    }
    if bytes[..8] != ARCHIVE_MAGIC {
        return Err(BackupError::BadMagic);
    }
    if read_u32(bytes, 8) != ARCHIVE_VERSION {
        return Err(BackupError::UnsupportedVersion);
    }
    if read_u32(bytes, 12) != 0 || read_u32(bytes, 20) != 0 || read_u32(bytes, 28) != 0 {
        return Err(BackupError::InvalidRecord);
    }
    if read_u64(bytes, 40) != 0 {
        return Err(BackupError::InvalidRecord);
    }
    let stored = read_u32(bytes, HEADER_CHECKSUM_OFFSET);
    let mut crc = crc32_update(0, &bytes[..HEADER_CHECKSUM_OFFSET]);
    crc = crc32_update(crc, &[0, 0, 0, 0]);
    crc = crc32_update(crc, &bytes[HEADER_CHECKSUM_OFFSET + 4..ARCHIVE_HEADER_LEN]);
    if crc != stored {
        return Err(BackupError::HeaderChecksumMismatch);
    }
    Ok(ArchiveHeader {
        file_count: read_u32(bytes, 16),
        payload_bytes: read_u64(bytes, 32),
    })
}

struct ArchiveRecord<'a> {
    path: &'a str,
    mode: Mode,
    uid: u32,
    gid: u32,
    created: u64,
    modified: u64,
    content: &'a [u8],
}

fn next_record<'a>(bytes: &'a [u8], offset: &mut usize) -> Result<ArchiveRecord<'a>, BackupError> {
    let header_start = *offset;
    let header_end = header_start
        .checked_add(RECORD_HEADER_LEN)
        .ok_or(BackupError::CounterOverflow)?;
    if header_end > bytes.len() {
        return Err(BackupError::ArchiveTooShort);
    }
    let header = &bytes[header_start..header_end];
    let path_len = usize::from(read_u16(header, 0));
    if path_len == 0 || header[2] != 1 || header[3] != 0 {
        return Err(BackupError::InvalidRecord);
    }
    if read_u16(header, 6) != 0 || read_u32(header, 44) != 0 {
        return Err(BackupError::InvalidRecord);
    }
    let mode = Mode::from_bits(read_u16(header, 4)).map_err(|_| BackupError::InvalidRecord)?;
    let uid = read_u32(header, 8);
    let gid = read_u32(header, 12);
    let created = read_u64(header, 16);
    let modified = read_u64(header, 24);
    let size = read_u64(header, 32);
    if size > MAX_FILE_BYTES {
        return Err(BackupError::InvalidRecord);
    }
    let stored_crc = read_u32(header, RECORD_HEADER_CHECKSUM_OFFSET);
    let path_start = header_end;
    let path_end = path_start
        .checked_add(path_len)
        .ok_or(BackupError::CounterOverflow)?;
    if path_end > bytes.len() {
        return Err(BackupError::ArchiveTooShort);
    }
    let path =
        str::from_utf8(&bytes[path_start..path_end]).map_err(|_| BackupError::InvalidPath)?;
    validate_path_syntax(path).map_err(|_| BackupError::InvalidPath)?;
    let size_usize = usize::try_from(size).map_err(|_| BackupError::InvalidRecord)?;
    let content_end = path_end
        .checked_add(size_usize)
        .ok_or(BackupError::CounterOverflow)?;
    if content_end > bytes.len() {
        return Err(BackupError::ArchiveTooShort);
    }
    let content = &bytes[path_end..content_end];
    if crc32(content) != stored_crc {
        return Err(BackupError::ContentChecksumMismatch);
    }
    *offset = content_end;
    Ok(ArchiveRecord {
        path,
        mode,
        uid,
        gid,
        created,
        modified,
        content,
    })
}

/// Validates every record, path, length and content checksum.
pub fn validate_archive(bytes: &[u8]) -> Result<ArchiveHeader, BackupError> {
    let header = parse_header(bytes)?;
    let mut offset = ARCHIVE_HEADER_LEN;
    let mut total_payload = 0u64;
    for _ in 0..header.file_count {
        let record = next_record(bytes, &mut offset)?;
        let size = u64::try_from(record.content.len()).map_err(|_| BackupError::CounterOverflow)?;
        total_payload = total_payload
            .checked_add(size)
            .ok_or(BackupError::CounterOverflow)?;
        let _ = (record.uid, record.gid, record.created, record.modified);
    }
    if offset != bytes.len() || total_payload != header.payload_bytes {
        return Err(BackupError::InvalidRecord);
    }
    Ok(header)
}

fn file_crc<D: BlockDevice>(
    fs: &mut NovaFs<D>,
    path: &str,
    creds: Credentials,
    size: u64,
) -> Result<u32, BackupError> {
    let mut crc = 0u32;
    let mut offset = 0u64;
    let mut buffer = [0u8; 256];
    while offset < size {
        let read = fs.read_file_range(path, offset, creds, &mut buffer)?;
        if read == 0 {
            return Err(BackupError::InvalidRecord);
        }
        crc = crc32_update(crc, &buffer[..read]);
        offset = offset
            .checked_add(read as u64)
            .ok_or(BackupError::CounterOverflow)?;
    }
    Ok(crc)
}

/// Writes selected regular files to an archive sink.
pub fn create_backup<D: BlockDevice, S: ArchiveSink>(
    fs: &mut NovaFs<D>,
    paths: &[&str],
    creds: Credentials,
    sink: &mut S,
) -> Result<BackupSummary, BackupError> {
    let file_count = u32::try_from(paths.len()).map_err(|_| BackupError::CounterOverflow)?;
    let mut payload_bytes = 0u64;
    for &path in paths {
        validate_path_syntax(path).map_err(BackupError::Fs)?;
        let stat = fs.stat(path, creds)?;
        if stat.kind != EntryKind::File {
            return Err(BackupError::UnsupportedEntry);
        }
        payload_bytes = payload_bytes
            .checked_add(stat.size)
            .ok_or(BackupError::CounterOverflow)?;
    }

    let mut header = [0u8; ARCHIVE_HEADER_LEN];
    header[..8].copy_from_slice(&ARCHIVE_MAGIC);
    write_u32(&mut header, 8, ARCHIVE_VERSION);
    write_u32(&mut header, 12, 0);
    write_u32(&mut header, 16, file_count);
    write_u32(&mut header, 20, 0);
    write_u32(&mut header, 24, 0);
    write_u32(&mut header, 28, 0);
    write_u64(&mut header, 32, payload_bytes);
    write_u64(&mut header, 40, 0);
    let mut crc = crc32_update(0, &header[..HEADER_CHECKSUM_OFFSET]);
    crc = crc32_update(crc, &[0, 0, 0, 0]);
    crc = crc32_update(crc, &header[HEADER_CHECKSUM_OFFSET + 4..]);
    write_u32(&mut header, HEADER_CHECKSUM_OFFSET, crc);
    sink.write(&header)?;
    let mut archive_bytes = ARCHIVE_HEADER_LEN as u64;

    for &path in paths {
        let stat = fs.stat(path, creds)?;
        let content_crc = file_crc(fs, path, creds, stat.size)?;
        let name = path.as_bytes();
        let name_len = u16::try_from(name.len()).map_err(|_| BackupError::CounterOverflow)?;
        let mut record = [0u8; RECORD_HEADER_LEN];
        write_u16(&mut record, 0, name_len);
        record[2] = 1;
        record[3] = 0;
        write_u16(&mut record, 4, stat.mode.bits());
        write_u16(&mut record, 6, 0);
        write_u32(&mut record, 8, stat.owner_uid);
        write_u32(&mut record, 12, stat.owner_gid);
        write_u64(&mut record, 16, stat.created);
        write_u64(&mut record, 24, stat.modified);
        write_u64(&mut record, 32, stat.size);
        write_u32(&mut record, 40, content_crc);
        write_u32(&mut record, 44, 0);
        sink.write(&record)?;
        sink.write(name)?;
        let mut offset = 0u64;
        let mut buffer = [0u8; 256];
        while offset < stat.size {
            let read = fs.read_file_range(path, offset, creds, &mut buffer)?;
            if read == 0 {
                return Err(BackupError::InvalidRecord);
            }
            sink.write(&buffer[..read])?;
            offset = offset
                .checked_add(read as u64)
                .ok_or(BackupError::CounterOverflow)?;
        }
        archive_bytes = archive_bytes
            .checked_add(RECORD_HEADER_LEN as u64)
            .and_then(|value| value.checked_add(name.len() as u64))
            .and_then(|value| value.checked_add(stat.size))
            .ok_or(BackupError::CounterOverflow)?;
    }
    Ok(BackupSummary {
        files: file_count,
        payload_bytes,
        archive_bytes,
    })
}

fn target_path<'a>(
    prefix: &str,
    path: &str,
    buffer: &'a mut [u8; MAX_PATH_BYTES],
) -> Result<&'a str, BackupError> {
    let prefix = prefix.trim_end_matches('/');
    let suffix = path.trim_start_matches('/');
    if suffix.is_empty() {
        return Err(BackupError::InvalidPath);
    }
    let mut length = 0usize;
    if !prefix.is_empty() {
        if !prefix.starts_with('/') {
            return Err(BackupError::InvalidPath);
        }
        let prefix_bytes = prefix.as_bytes();
        if length + prefix_bytes.len() > buffer.len() {
            return Err(BackupError::InvalidPath);
        }
        buffer[..prefix_bytes.len()].copy_from_slice(prefix_bytes);
        length += prefix_bytes.len();
    }
    let suffix_bytes = suffix.as_bytes();
    if length + 1 + suffix_bytes.len() > buffer.len() {
        return Err(BackupError::InvalidPath);
    }
    if length == 0 || buffer[length - 1] != b'/' {
        buffer[length] = b'/';
        length += 1;
    }
    buffer[length..length + suffix_bytes.len()].copy_from_slice(suffix_bytes);
    length += suffix_bytes.len();
    let text = str::from_utf8(&buffer[..length]).map_err(|_| BackupError::InvalidPath)?;
    validate_path_syntax(text).map_err(|_| BackupError::InvalidPath)?;
    Ok(text)
}

fn ensure_parent_dirs<D: BlockDevice>(
    fs: &mut NovaFs<D>,
    target: &str,
    creds: Credentials,
    time: u64,
) -> Result<(), BackupError> {
    let Some(slash) = target.rfind('/') else {
        return Err(BackupError::InvalidPath);
    };
    let parent = &target[..slash];
    if parent.is_empty() || parent == "/" {
        return Ok(());
    }
    for (index, byte) in parent.bytes().enumerate() {
        if byte == b'/' && index > 0 {
            let prefix = &parent[..index];
            match fs.mkdir(prefix, creds, time) {
                Ok(()) | Err(FsError::AlreadyExists) => {}
                Err(error) => return Err(BackupError::Fs(error)),
            }
        }
    }
    match fs.mkdir(parent, creds, time) {
        Ok(()) | Err(FsError::AlreadyExists) => Ok(()),
        Err(error) => Err(BackupError::Fs(error)),
    }
}

fn check_targets<D: BlockDevice>(
    fs: &mut NovaFs<D>,
    bytes: &[u8],
    header: ArchiveHeader,
    prefix: &str,
    creds: Credentials,
) -> Result<(), BackupError> {
    let mut offset = ARCHIVE_HEADER_LEN;
    let mut path_buffer = [0u8; MAX_PATH_BYTES];
    for _ in 0..header.file_count {
        let record = next_record(bytes, &mut offset)?;
        let target = target_path(prefix, record.path, &mut path_buffer)?;
        match fs.stat(target, creds) {
            Ok(stat) => {
                if stat.kind != EntryKind::File {
                    return Err(BackupError::Conflict);
                }
            }
            Err(FsError::NotFound) => {}
            Err(error) => return Err(BackupError::Fs(error)),
        }
    }
    Ok(())
}

fn check_conflicts<D: BlockDevice>(
    fs: &mut NovaFs<D>,
    bytes: &[u8],
    header: ArchiveHeader,
    prefix: &str,
    creds: Credentials,
    policy: RestorePolicy,
) -> Result<(), BackupError> {
    let mut offset = ARCHIVE_HEADER_LEN;
    let mut path_buffer = [0u8; MAX_PATH_BYTES];
    for _ in 0..header.file_count {
        let record = next_record(bytes, &mut offset)?;
        let target = target_path(prefix, record.path, &mut path_buffer)?;
        match fs.stat(target, creds) {
            Ok(stat) => {
                if stat.kind != EntryKind::File || policy == RestorePolicy::Fail {
                    return Err(BackupError::Conflict);
                }
            }
            Err(FsError::NotFound) => {}
            Err(error) => return Err(BackupError::Fs(error)),
        }
    }
    Ok(())
}

/// Restores a validated archive under `target_prefix` using `policy`.
pub fn restore_backup<D: BlockDevice>(
    fs: &mut NovaFs<D>,
    bytes: &[u8],
    creds: Credentials,
    target_prefix: &str,
    policy: RestorePolicy,
    time: u64,
) -> Result<crate::novafs::RestoreSummary, BackupError> {
    let header = validate_archive(bytes)?;
    check_targets(fs, bytes, header, target_prefix, creds)?;
    check_conflicts(fs, bytes, header, target_prefix, creds, policy)?;
    let mut summary = crate::novafs::RestoreSummary::default();
    let mut offset = ARCHIVE_HEADER_LEN;
    let mut path_buffer = [0u8; MAX_PATH_BYTES];
    for _ in 0..header.file_count {
        let record = next_record(bytes, &mut offset)?;
        let target = target_path(target_prefix, record.path, &mut path_buffer)?;
        ensure_parent_dirs(fs, target, creds, time)?;
        let exists = match fs.stat(target, creds) {
            Ok(stat) => {
                if stat.kind != EntryKind::File {
                    return Err(BackupError::Conflict);
                }
                true
            }
            Err(FsError::NotFound) => false,
            Err(error) => return Err(BackupError::Fs(error)),
        };
        if exists {
            if policy == RestorePolicy::Skip {
                summary.skipped = summary.skipped.saturating_add(1);
                continue;
            }
            fs.chmod(target, record.mode, creds, time)?;
            fs.truncate_file(target, 0, creds, time)?;
            summary.overwritten = summary.overwritten.saturating_add(1);
        } else {
            fs.create_file_with_mode(target, record.mode, creds, time)?;
            summary.restored = summary.restored.saturating_add(1);
        }
        fs.write_file(target, 0, record.content, creds, time)?;
        let _ = (record.uid, record.gid, record.created, record.modified);
    }
    fs.fsync()?;
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::novafs::{BLOCK_SIZE, BlockError};
    use std::vec;
    use std::vec::Vec;

    struct MemDevice {
        blocks: Vec<[u8; BLOCK_SIZE]>,
    }

    impl MemDevice {
        fn new(block_count: usize) -> Self {
            Self {
                blocks: vec![[0u8; BLOCK_SIZE]; block_count],
            }
        }
    }

    impl BlockDevice for MemDevice {
        fn block_count(&self) -> u32 {
            self.blocks.len() as u32
        }

        fn read_block(&mut self, index: u32, out: &mut [u8; BLOCK_SIZE]) -> Result<(), BlockError> {
            match self.blocks.get(index as usize) {
                Some(block) => {
                    *out = *block;
                    Ok(())
                }
                None => Err(BlockError::OutOfRange),
            }
        }

        fn write_block(&mut self, index: u32, data: &[u8; BLOCK_SIZE]) -> Result<(), BlockError> {
            match self.blocks.get_mut(index as usize) {
                Some(block) => {
                    *block = *data;
                    Ok(())
                }
                None => Err(BlockError::OutOfRange),
            }
        }

        fn flush(&mut self) -> Result<(), BlockError> {
            Ok(())
        }
    }

    struct VecSink {
        data: Vec<u8>,
    }

    impl ArchiveSink for VecSink {
        fn write(&mut self, bytes: &[u8]) -> Result<(), BackupError> {
            self.data.extend_from_slice(bytes);
            Ok(())
        }
    }

    const OWNER: Credentials = Credentials::new(1000, 1000);

    fn setup() -> NovaFs<MemDevice> {
        NovaFs::format(MemDevice::new(128), OWNER.uid, OWNER.gid).unwrap()
    }

    fn backup_of(fs: &mut NovaFs<MemDevice>, paths: &[&str]) -> Vec<u8> {
        let mut sink = VecSink { data: Vec::new() };
        create_backup(fs, paths, OWNER, &mut sink).unwrap();
        sink.data
    }

    #[test]
    fn backup_and_restore_roundtrip_with_prefix_and_modes() {
        let mut fs = setup();
        fs.mkdir("/docs", OWNER, 1).unwrap();
        fs.create_file("/docs/a.txt", OWNER, 2).unwrap();
        fs.write_file("/docs/a.txt", 0, b"alpha", OWNER, 3).unwrap();
        let owner_only = Mode::from_bits(Mode::OWNER_READ | Mode::OWNER_WRITE).unwrap();
        fs.create_file_with_mode("/docs/b.bin", owner_only, OWNER, 4)
            .unwrap();
        let pattern: Vec<u8> = (0..5000usize).map(|value| (value % 251) as u8).collect();
        fs.write_file("/docs/b.bin", 0, &pattern, OWNER, 5).unwrap();
        let archive = backup_of(&mut fs, &["/docs/a.txt", "/docs/b.bin"]);
        let header = validate_archive(&archive).unwrap();
        assert_eq!(header.file_count, 2);
        assert_eq!(header.payload_bytes, 5005);
        assert_eq!(archive.len(), 48 + (48 + 11 + 5) + (48 + 11 + 5000));

        fs.remove("/docs/a.txt", OWNER, 6).unwrap();
        fs.remove("/docs/b.bin", OWNER, 7).unwrap();
        fs.remove("/docs", OWNER, 8).unwrap();
        let summary = restore_backup(&mut fs, &archive, OWNER, "", RestorePolicy::Fail, 9).unwrap();
        assert_eq!(summary.restored, 2);
        assert_eq!(summary.skipped, 0);
        assert_eq!(summary.overwritten, 0);
        let mut text = [0u8; 8];
        assert_eq!(fs.read_file("/docs/a.txt", OWNER, &mut text).unwrap(), 5);
        assert_eq!(&text[..5], b"alpha");
        let mut output = vec![0u8; 5000];
        assert_eq!(
            fs.read_file("/docs/b.bin", OWNER, &mut output).unwrap(),
            5000
        );
        assert_eq!(output, pattern);
        assert_eq!(fs.stat("/docs/b.bin", OWNER).unwrap().mode, owner_only);

        let prefixed = restore_backup(
            &mut fs,
            &archive,
            OWNER,
            "/restore",
            RestorePolicy::Fail,
            10,
        )
        .unwrap();
        assert_eq!(prefixed.restored, 2);
        assert_eq!(
            fs.read_file("/restore/docs/a.txt", OWNER, &mut text)
                .unwrap(),
            5
        );
        assert_eq!(&text[..5], b"alpha");
        fs.verify().unwrap();
    }

    #[test]
    fn corrupt_truncated_and_bad_magic_archives_are_rejected() {
        let mut fs = setup();
        fs.create_file("/a.txt", OWNER, 1).unwrap();
        fs.write_file("/a.txt", 0, b"backup content", OWNER, 2)
            .unwrap();
        let archive = backup_of(&mut fs, &["/a.txt"]);
        assert_eq!(validate_archive(&archive).unwrap().file_count, 1);
        let mut bad_content = archive.clone();
        let last = bad_content.len() - 1;
        bad_content[last] ^= 0xff;
        assert_eq!(
            validate_archive(&bad_content),
            Err(BackupError::ContentChecksumMismatch)
        );
        let mut bad_header = archive.clone();
        bad_header[24] ^= 0xff;
        assert_eq!(
            validate_archive(&bad_header),
            Err(BackupError::HeaderChecksumMismatch)
        );
        let mut bad_magic = archive.clone();
        bad_magic[0] = b'X';
        assert_eq!(validate_archive(&bad_magic), Err(BackupError::BadMagic));
        let truncated = &archive[..archive.len() - 3];
        assert_eq!(
            validate_archive(truncated),
            Err(BackupError::ArchiveTooShort)
        );
        assert_eq!(
            validate_archive(&archive[..8]),
            Err(BackupError::ArchiveTooShort)
        );

        fs.remove("/a.txt", OWNER, 3).unwrap();
        assert!(restore_backup(&mut fs, &bad_content, OWNER, "", RestorePolicy::Fail, 4).is_err());
        assert_eq!(fs.stat("/a.txt", OWNER), Err(FsError::NotFound));
        let mut empty = setup();
        assert!(restore_backup(&mut empty, &bad_magic, OWNER, "", RestorePolicy::Fail, 4).is_err());
        assert_eq!(empty.stat("/a.txt", OWNER), Err(FsError::NotFound));
    }

    #[test]
    fn restore_conflict_policies_work() {
        let mut source = setup();
        source.create_file("/a.txt", OWNER, 1).unwrap();
        source
            .write_file("/a.txt", 0, b"from backup", OWNER, 2)
            .unwrap();
        let archive = backup_of(&mut source, &["/a.txt"]);
        let mut fs = setup();
        fs.create_file("/a.txt", OWNER, 3).unwrap();
        fs.write_file("/a.txt", 0, b"original", OWNER, 4).unwrap();
        let mut buffer = [0u8; 32];
        assert_eq!(
            restore_backup(&mut fs, &archive, OWNER, "", RestorePolicy::Fail, 5),
            Err(BackupError::Conflict)
        );
        let length = fs.read_file("/a.txt", OWNER, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"original");
        let skipped = restore_backup(&mut fs, &archive, OWNER, "", RestorePolicy::Skip, 6).unwrap();
        assert_eq!(skipped.skipped, 1);
        assert_eq!(skipped.restored, 0);
        let length = fs.read_file("/a.txt", OWNER, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"original");
        let overwritten =
            restore_backup(&mut fs, &archive, OWNER, "", RestorePolicy::Overwrite, 7).unwrap();
        assert_eq!(overwritten.overwritten, 1);
        let length = fs.read_file("/a.txt", OWNER, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"from backup");
        fs.verify().unwrap();
    }

    #[test]
    fn invalid_archive_path_and_sink_limits_are_rejected() {
        let mut fs = setup();
        fs.mkdir("/docs", OWNER, 1).unwrap();
        fs.create_file("/docs/a.txt", OWNER, 2).unwrap();
        fs.write_file("/docs/a.txt", 0, b"x", OWNER, 3).unwrap();
        let archive = backup_of(&mut fs, &["/docs/a.txt"]);
        let path_start = ARCHIVE_HEADER_LEN + RECORD_HEADER_LEN;
        assert_eq!(&archive[path_start..path_start + 11], b"/docs/a.txt");
        let mut bad_path = archive.clone();
        bad_path[path_start..path_start + 6].copy_from_slice(b"/../xx");
        assert_eq!(validate_archive(&bad_path), Err(BackupError::InvalidPath));
        assert!(matches!(
            restore_backup(&mut fs, &bad_path, OWNER, "", RestorePolicy::Fail, 4),
            Err(BackupError::InvalidPath)
        ));
        let mut small = [0u8; 16];
        let mut sink = SliceSink::new(&mut small);
        assert!(matches!(
            create_backup(&mut fs, &["/docs/a.txt"], OWNER, &mut sink),
            Err(BackupError::BufferFull)
        ));
        let mut sink = VecSink { data: Vec::new() };
        assert!(matches!(
            create_backup(&mut fs, &["/docs"], OWNER, &mut sink),
            Err(BackupError::UnsupportedEntry)
        ));
    }
}
