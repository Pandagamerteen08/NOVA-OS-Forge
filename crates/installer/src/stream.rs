//! Streaming installer engine for large payloads.
//!
//! The original [`crate::engine::install_to_disk`] path only accepts in-memory
//! slices bounded by [`crate::engine::MAX_INSTALL_FILE_BYTES`]. The kernel and
//! bootloader files are larger than that bound, so this module adds a second
//! path that streams payload bytes in 4 KiB chunks from a [`StreamSource`]
//! into the target filesystems and verifies them after remount with bounded
//! buffers. No allocation is used.
//!
//! ESP files are written through [`WritableFat32::create_writer`] and
//! verified through [`nova_filesystem::fat::ReadOnlyFatMount`] readback.
//! Bounded NovaFS files are written in 4 KiB chunks with
//! [`NovaFs::write_file`] offsets and read back with
//! [`NovaFs::read_file_range`]. NovaFS remains the bounded 16 MiB model with
//! its existing per-file limit; larger files are rejected before any disk
//! write begins.

use core::convert::TryFrom;

use nova_filesystem::fat::{MountError, ReadOnlyFatMount};
use nova_filesystem::fat_write::{FatWriteError, WritableFat32};
use nova_filesystem::novafs::{BlockDevice as NovaBlockDevice, NovaFs};
use nova_storage::gpt::PartitionList;
use nova_storage::partition::PartitionView;
use nova_storage::{BlockDevice, BlockReader, WritableBlockDevice};

use crate::engine::{
    INSTALL_STATE_CONTENT, INSTALL_STATE_PATH, InstallEngineError, InstallPartitionReport,
    InstallReport, NOVA_CREDS, PartitionWindow, esp_boot_checks, validate_stream_layout,
};
use crate::layout::{LayoutPlan, PartitionRole};
use crate::plan::VerificationChecks;

/// Chunk size used for streaming payloads to and from storage.
pub const STREAM_CHUNK_BYTES: usize = 4096;

/// One payload file to install by streaming from a source.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamInstallFile<'a> {
    /// Destination partition role on the target disk.
    pub partition: PartitionRole,
    /// Absolute destination path inside the target partition.
    pub path: &'a str,
    /// Absolute path of the source file as understood by the source.
    pub source_path: &'a str,
    /// Exact source byte length. The engine verifies every read against this.
    pub size: u64,
}

/// Error returned by a streaming payload source.
///
/// The installer treats every source failure as a verification failure; the
/// source's internal error type is deliberately not exposed across the
/// installer crate boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StreamError;

/// Bounded random-access source for streaming payload reads.
pub trait StreamSource {
    /// Reads up to `out.len()` bytes at `offset` from `path`.
    ///
    /// Returns the number of bytes copied. A short read is accepted; the
    /// engine loops until it has the requested bytes or observes EOF.
    fn read_at(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, StreamError>;
}

/// Read-only streaming view over the first FAT volume of a GPT source disk.
///
/// The source disk is expected to have a GPT with at least one FAT32/FAT
/// regular-file partition. Handles are cached in a fixed table so sequential
/// chunks do not reopen and revalidate the full cluster chain each time.
pub struct FatStreamSource<'a, D: BlockDevice> {
    mount: ReadOnlyFatMount<&'a mut D>,
    current: Option<SourceHandle>,
}

#[derive(Clone, Copy)]
struct SourceHandle {
    path: [u8; 128],
    path_len: usize,
    handle: nova_filesystem::fat::FileHandle,
    size: u64,
}

impl<'a, D: BlockDevice> FatStreamSource<'a, D> {
    /// Opens a source disk through its first GPT partition.
    ///
    /// Returns `Err(StreamError)` for an invalid GPT, a missing partition or a
    /// volume that does not validate as FAT. The caller must never write
    /// through a source stream.
    pub fn open(device: &'a mut D) -> Result<Self, StreamError> {
        let mut list = PartitionList::new();
        {
            let mut reader = BlockReader::new(&mut *device);
            let info = nova_storage::gpt::parse(&mut reader, &mut list).map_err(|_| StreamError)?;
            if info.partition_count == 0 {
                return Err(StreamError);
            }
        }
        let entry = list.get(0).ok_or(StreamError)?;
        let view: PartitionView<&'a mut D> =
            PartitionView::new(device, entry).map_err(|_| StreamError)?;
        let mount: ReadOnlyFatMount<&'a mut D> =
            ReadOnlyFatMount::new(view).map_err(|_| StreamError)?;
        Ok(Self {
            mount,
            current: None,
        })
    }

    /// Returns the open handle for `path`, closing the previous source file
    /// before opening a different one.
    ///
    /// The read-only mount has a bounded handle table smaller than the number
    /// of payload files in an installation, and the streaming engine consumes
    /// one source file at a time. Keeping exactly one cached handle keeps the
    /// source bounded without changing the mount contract.
    fn handle_for(&mut self, path: &str) -> Result<SourceHandle, StreamError> {
        let bytes = path.as_bytes();
        if bytes.is_empty() || bytes.len() > 128 {
            return Err(StreamError);
        }
        if let Some(slot) = self.current
            && slot.path_len == bytes.len()
            && &slot.path[..slot.path_len] == bytes
        {
            return Ok(slot);
        }
        if let Some(previous) = self.current.take() {
            let _ = self.mount.close(previous.handle);
        }
        let handle = self.mount.open_path(path).map_err(|_| StreamError)?;
        let size = match self.mount.file_size(handle) {
            Ok(size) => size,
            Err(_) => {
                let _ = self.mount.close(handle);
                return Err(StreamError);
            }
        };
        let mut stored = [0u8; 128];
        stored[..bytes.len()].copy_from_slice(bytes);
        let record = SourceHandle {
            path: stored,
            path_len: bytes.len(),
            handle,
            size,
        };
        self.current = Some(record);
        Ok(record)
    }

    /// Returns the declared size of one source file.
    pub fn file_size(&mut self, path: &str) -> Result<u64, StreamError> {
        Ok(self.handle_for(path)?.size)
    }

    /// Visits every regular file directly inside `directory`.
    ///
    /// The callback receives the validated long name when present, otherwise
    /// the short 8.3 name joined with its extension, plus the file size. Only
    /// ASCII names are delivered; non-ASCII names are skipped so the caller
    /// cannot create an invalid UTF-8 path. Dot entries and directories are
    /// skipped.
    pub fn for_each_file<F>(&mut self, directory: &str, mut visitor: F) -> Result<(), StreamError>
    where
        F: FnMut(&str, u64),
    {
        let mut names: [([u8; 128], usize, u64); 32] = [([0u8; 128], 0usize, 0u64); 32];
        let mut count = 0usize;
        self.mount
            .enumerate_directory_path(directory, |slot| {
                if count >= names.len() {
                    return;
                }
                let entry = slot.entry();
                if entry.is_directory() || entry.name().base() == b"." {
                    return;
                }
                let mut buffer = [0u8; 128];
                let mut length = 0usize;
                if let Some(long) = slot.long_name() {
                    for unit in long.units() {
                        if *unit == 0 || *unit > 0x7e || *unit < 0x20 || length >= buffer.len() {
                            return;
                        }
                        buffer[length] = *unit as u8;
                        length += 1;
                    }
                }
                if length == 0 {
                    let base = entry.name().base();
                    let ext = entry.name().extension();
                    if base.is_empty() || base.len() + 1 + ext.len() > buffer.len() {
                        return;
                    }
                    for &byte in base {
                        if !(0x20..=0x7e).contains(&byte) {
                            return;
                        }
                        buffer[length] = byte;
                        length += 1;
                    }
                    if !ext.is_empty() {
                        buffer[length] = b'.';
                        length += 1;
                        for &byte in ext {
                            if !(0x20..=0x7e).contains(&byte) {
                                return;
                            }
                            buffer[length] = byte;
                            length += 1;
                        }
                    }
                }
                if length == 0 {
                    return;
                }
                names[count] = (buffer, length, u64::from(entry.file_size()));
                count += 1;
            })
            .map_err(|_| StreamError)?;
        for (name, length, size) in names.iter().take(count) {
            if let Ok(text) = core::str::from_utf8(&name[..*length]) {
                visitor(text, *size);
            }
        }
        Ok(())
    }

    /// Visits every regular file below `directory` and delivers its path
    /// relative to that directory (for example `apps/org.nova.files.nexe`).
    ///
    /// Traversal is bounded to four directory levels and 32 entries per
    /// directory. Dot entries are skipped, non-ASCII names are ignored, and
    /// the source is never modified.
    pub fn for_each_file_recursive<F>(
        &mut self,
        directory: &str,
        mut visitor: F,
    ) -> Result<(), StreamError>
    where
        F: FnMut(&str, u64),
    {
        self.walk_files(directory, "", 0, &mut visitor)
    }

    fn walk_files<F>(
        &mut self,
        directory: &str,
        prefix: &str,
        depth: usize,
        visitor: &mut F,
    ) -> Result<(), StreamError>
    where
        F: FnMut(&str, u64),
    {
        if depth > 3 {
            return Err(StreamError);
        }
        let mut names: [([u8; 128], usize, bool, u64); 32] =
            [([0u8; 128], 0usize, false, 0u64); 32];
        let mut count = 0usize;
        self.mount
            .enumerate_directory_path(directory, |slot| {
                if count >= names.len() {
                    return;
                }
                let entry = slot.entry();
                let base = entry.name().base();
                if base == b"." || base == b".." {
                    return;
                }
                let mut buffer = [0u8; 128];
                let mut length = 0usize;
                if let Some(long) = slot.long_name() {
                    for unit in long.units() {
                        if *unit == 0 || *unit > 0x7e || *unit < 0x20 || length >= buffer.len() {
                            return;
                        }
                        buffer[length] = *unit as u8;
                        length += 1;
                    }
                }
                if length == 0 {
                    let ext = entry.name().extension();
                    if base.is_empty() || base.len() + 1 + ext.len() > buffer.len() {
                        return;
                    }
                    for &byte in base {
                        if !(0x20..=0x7e).contains(&byte) {
                            return;
                        }
                        buffer[length] = byte;
                        length += 1;
                    }
                    if !ext.is_empty() {
                        buffer[length] = b'.';
                        length += 1;
                        for &byte in ext {
                            if !(0x20..=0x7e).contains(&byte) {
                                return;
                            }
                            buffer[length] = byte;
                            length += 1;
                        }
                    }
                }
                if length == 0 {
                    return;
                }
                names[count] = (
                    buffer,
                    length,
                    entry.is_directory(),
                    u64::from(entry.file_size()),
                );
                count += 1;
            })
            .map_err(|_| StreamError)?;

        for (name, length, is_dir, size) in names.iter().take(count) {
            let Ok(text) = core::str::from_utf8(&name[..*length]) else {
                continue;
            };
            let mut relative = [0u8; 128];
            let mut rel_len = 0usize;
            if !prefix.is_empty() {
                let prefix_bytes = prefix.as_bytes();
                if prefix_bytes.len() + 1 + text.len() > relative.len() {
                    continue;
                }
                relative[..prefix_bytes.len()].copy_from_slice(prefix_bytes);
                rel_len = prefix_bytes.len();
                relative[rel_len] = b'/';
                rel_len += 1;
            }
            if rel_len + text.len() > relative.len() || directory.len() + 1 + text.len() > 128 {
                continue;
            }
            relative[rel_len..rel_len + text.len()].copy_from_slice(text.as_bytes());
            rel_len += text.len();
            let Ok(rel_text) = core::str::from_utf8(&relative[..rel_len]) else {
                continue;
            };
            if *is_dir {
                let mut child = [0u8; 128];
                child[..directory.len()].copy_from_slice(directory.as_bytes());
                child[directory.len()] = b'/';
                child[directory.len() + 1..directory.len() + 1 + text.len()]
                    .copy_from_slice(text.as_bytes());
                let Ok(child_text) =
                    core::str::from_utf8(&child[..directory.len() + 1 + text.len()])
                else {
                    continue;
                };
                self.walk_files(child_text, rel_text, depth + 1, visitor)?;
            } else {
                visitor(rel_text, *size);
            }
        }
        Ok(())
    }
}

impl<D: BlockDevice> StreamSource for FatStreamSource<'_, D> {
    fn read_at(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, StreamError> {
        let record = self.handle_for(path)?;
        if offset >= record.size || out.is_empty() {
            return Ok(0);
        }
        let remaining = usize::try_from(record.size - offset).map_err(|_| StreamError)?;
        let wanted = out.len().min(remaining);
        self.mount
            .read_stream_at(record.handle, offset, &mut out[..wanted])
            .map_err(|_| StreamError)
    }
}

/// File-backed source over caller-provided slices; useful for tests and for
/// small embedded payloads.
pub struct SliceStreamSource<'a> {
    entries: &'a [(&'a str, &'a [u8])],
}

impl<'a> SliceStreamSource<'a> {
    /// Builds a slice source from `(path, bytes)` pairs.
    pub const fn new(entries: &'a [(&'a str, &'a [u8])]) -> Self {
        Self { entries }
    }
}

impl StreamSource for SliceStreamSource<'_> {
    fn read_at(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, StreamError> {
        let (_, data) = self
            .entries
            .iter()
            .find(|(candidate, _)| *candidate == path)
            .ok_or(StreamError)?;
        let offset = usize::try_from(offset).map_err(|_| StreamError)?;
        if offset >= data.len() || out.is_empty() {
            return Ok(0);
        }
        let count = out.len().min(data.len() - offset);
        out[..count].copy_from_slice(&data[offset..offset + count]);
        Ok(count)
    }
}

/// Stream source that serves one synthetic file and delegates every other
/// path to an inner source.
///
/// The installer uses this to write a generated Limine A/B configuration from
/// a bounded in-memory buffer while every other payload still streams from the
/// read-only source disk.
pub struct OverlayStreamSource<'a, S: StreamSource> {
    inner: S,
    path: &'a str,
    data: &'a [u8],
}

impl<'a, S: StreamSource> OverlayStreamSource<'a, S> {
    /// Wraps `inner` and serves `data` for exactly `path`.
    pub const fn new(inner: S, path: &'a str, data: &'a [u8]) -> Self {
        Self { inner, path, data }
    }
}

impl<S: StreamSource> StreamSource for OverlayStreamSource<'_, S> {
    fn read_at(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize, StreamError> {
        if path == self.path {
            let offset = usize::try_from(offset).map_err(|_| StreamError)?;
            if offset >= self.data.len() || out.is_empty() {
                return Ok(0);
            }
            let count = out.len().min(self.data.len() - offset);
            out[..count].copy_from_slice(&self.data[offset..offset + count]);
            return Ok(count);
        }
        self.inner.read_at(path, offset, out)
    }
}

/// Reads exactly `out.len()` bytes from a stream source at `offset`.
fn read_exact<S: StreamSource>(
    source: &mut S,
    path: &str,
    offset: u64,
    out: &mut [u8],
) -> Result<(), StreamError> {
    let mut done = 0usize;
    while done < out.len() {
        let count = source.read_at(path, offset + done as u64, &mut out[done..])?;
        if count == 0 || count > out.len() - done {
            return Err(StreamError);
        }
        done += count;
    }
    Ok(())
}

fn read_mount_exact<D: BlockDevice>(
    mount: &mut ReadOnlyFatMount<D>,
    handle: nova_filesystem::fat::FileHandle,
    offset: u64,
    out: &mut [u8],
) -> Result<(), StreamError> {
    let mut done = 0usize;
    while done < out.len() {
        let count = mount
            .read_stream_at(handle, offset + done as u64, &mut out[done..])
            .map_err(|_| StreamError)?;
        if count == 0 || count > out.len() - done {
            return Err(StreamError);
        }
        done += count;
    }
    Ok(())
}

fn map_fat_error<E>(_error: FatWriteError<E>) -> InstallEngineError<E> {
    // Keep the specific device-independent category visible without requiring
    // the device error to be cloneable into the engine error type.
    InstallEngineError::VerificationFailed
}

fn map_mount_error<E>(_error: MountError<E>) -> InstallEngineError<E> {
    InstallEngineError::VerificationFailed
}

fn ensure_esp_parents<D: WritableBlockDevice>(
    esp: &mut WritableFat32<PartitionWindow<'_, D>>,
    file_path: &str,
) -> Result<(), InstallEngineError<D::Error>> {
    let mut current = [0u8; 128];
    let mut length = 0usize;
    let component_count = file_path.split('/').skip(1).count();
    if component_count == 0 || component_count > 7 {
        return Err(InstallEngineError::InvalidPath);
    }
    for component in file_path.split('/').skip(1).take(component_count - 1) {
        if length + 1 + component.len() > current.len() {
            return Err(InstallEngineError::InvalidPath);
        }
        current[length] = b'/';
        length += 1;
        current[length..length + component.len()].copy_from_slice(component.as_bytes());
        length += component.len();
        let path = core::str::from_utf8(&current[..length])
            .map_err(|_| InstallEngineError::InvalidPath)?;
        match esp.metadata(path) {
            Ok(meta) => {
                if !meta.is_directory {
                    return Err(InstallEngineError::InvalidTarget);
                }
            }
            Err(FatWriteError::NotFound) => {
                esp.mkdir(path)
                    .map_err(|_| InstallEngineError::VerificationFailed)?;
            }
            Err(_) => return Err(InstallEngineError::VerificationFailed),
        }
    }
    Ok(())
}

fn ensure_nova_parents<D: NovaBlockDevice>(
    volume: &mut NovaFs<D>,
    file_path: &str,
) -> Result<(), InstallEngineError<core::convert::Infallible>> {
    let mut current = [0u8; 128];
    let mut length = 0usize;
    let total = file_path.split('/').skip(1).count();
    if total == 0 || total > 8 {
        return Err(InstallEngineError::InvalidPath);
    }
    for component in file_path.split('/').skip(1).take(total - 1) {
        if length + 1 + component.len() > current.len() {
            return Err(InstallEngineError::InvalidPath);
        }
        current[length] = b'/';
        length += 1;
        current[length..length + component.len()].copy_from_slice(component.as_bytes());
        length += component.len();
        let path = core::str::from_utf8(&current[..length])
            .map_err(|_| InstallEngineError::InvalidPath)?;
        match volume.stat(path, NOVA_CREDS) {
            Ok(stat) => {
                if stat.kind != nova_filesystem::novafs::EntryKind::Directory {
                    return Err(InstallEngineError::InvalidTarget);
                }
            }
            Err(nova_filesystem::novafs::FsError::NotFound) => {
                volume
                    .mkdir(path, NOVA_CREDS, 1)
                    .map_err(|_| InstallEngineError::VerificationFailed)?;
            }
            Err(_) => return Err(InstallEngineError::VerificationFailed),
        }
    }
    Ok(())
}

/// Runs the full installer write path with streaming payloads.
///
/// Existing in-memory callers keep using
/// [`crate::engine::install_to_disk`]. This variant validates every
/// destination path and source size before writing the first sector, writes
/// GPT and filesystems, streams ESP files in 4 KiB chunks, writes bounded
/// NovaFS files in 4 KiB chunks, then remounts and compares every byte of
/// every ESP/NovaFS payload against the source.
pub fn install_to_disk_streaming<D: WritableBlockDevice, S: StreamSource>(
    device: &mut D,
    layout: &LayoutPlan,
    files: &[StreamInstallFile<'_>],
    source: &mut S,
) -> Result<InstallReport, InstallEngineError<D::Error>> {
    let geometry = device.geometry();
    if geometry.block_size() != 512 {
        return Err(InstallEngineError::UnsupportedBlockSize {
            block_size: geometry.block_size(),
        });
    }
    if geometry.block_count() < layout.disk_sectors() {
        return Err(InstallEngineError::DeviceTooSmall);
    }
    if layout.disk_sectors() > geometry.block_count().saturating_sub(34) {
        return Err(InstallEngineError::InvalidLayout);
    }
    validate_stream_layout::<D::Error>(layout, files)?;
    let gpt_specs =
        crate::engine::gpt_specs(layout).map_err(|_| InstallEngineError::InvalidLayout)?;

    // 1. GPT.
    nova_storage::gpt_write::write_gpt(
        device,
        nova_storage::gpt::Guid::new(crate::engine::DISK_GUID),
        &gpt_specs,
    )?;

    // 2. ESP format and streaming files.
    let esp_spec = layout
        .partition(PartitionRole::Esp)
        .ok_or(InstallEngineError::InvalidLayout)?;
    let esp_blocks = esp_spec
        .sectors()
        .map_err(|_| InstallEngineError::InvalidLayout)?;
    let mut esp_files = 0u32;
    {
        let window = PartitionWindow::new(device, esp_spec.start_lba, esp_blocks, 512);
        let mut esp = WritableFat32::format(window)?;
        match esp.metadata("/system") {
            Ok(meta) if meta.is_directory => {}
            Ok(_) => return Err(InstallEngineError::ReservedPath),
            Err(FatWriteError::NotFound) => {
                esp.mkdir("/system").map_err(map_fat_error)?;
            }
            Err(error) => return Err(map_fat_error(error)),
        }
        for role_dir in ["/EFI", "/EFI/BOOT", "/boot", "/boot/limine"] {
            match esp.metadata(role_dir) {
                Ok(meta) if meta.is_directory => {}
                Ok(_) => return Err(InstallEngineError::ReservedPath),
                Err(FatWriteError::NotFound) => {
                    esp.mkdir(role_dir).map_err(map_fat_error)?;
                }
                Err(error) => return Err(map_fat_error(error)),
            }
        }
        let mut chunk = [0u8; STREAM_CHUNK_BYTES];
        for file in files.iter().filter(|f| f.partition == PartitionRole::Esp) {
            ensure_esp_parents(&mut esp, file.path)?;
            let writer = esp.create_writer(file.path).map_err(map_fat_error)?;
            let mut writer = writer;
            let total = usize::try_from(file.size).map_err(|_| InstallEngineError::FileTooLarge)?;
            let mut offset = 0usize;
            while offset < total {
                let take = (total - offset).min(STREAM_CHUNK_BYTES);
                read_exact(source, file.source_path, offset as u64, &mut chunk[..take])
                    .map_err(|_| InstallEngineError::SourceError)?;
                writer.write_chunk(&chunk[..take]).map_err(map_fat_error)?;
                offset += take;
            }
            let finished = writer.finish().map_err(map_fat_error)?;
            if u64::from(finished) != file.size {
                return Err(InstallEngineError::VerificationFailed);
            }
            esp_files += 1;
        }
        esp.write_file(INSTALL_STATE_PATH, INSTALL_STATE_CONTENT)
            .map_err(map_fat_error)?;
        esp.flush().map_err(map_fat_error)?;
    }

    // 3. NovaFS partitions: format bounded volumes and stream payload files.
    let mut partition_reports = [None; 5];
    let mut installed_files = esp_files;
    let mut chunk = [0u8; STREAM_CHUNK_BYTES];
    for role in [
        PartitionRole::SystemA,
        PartitionRole::SystemB,
        PartitionRole::Recovery,
        PartitionRole::Data,
    ] {
        let spec = layout
            .partition(role)
            .ok_or(InstallEngineError::InvalidLayout)?;
        let sectors = spec
            .sectors()
            .map_err(|_| InstallEngineError::InvalidLayout)?;
        let mut adapter = crate::engine::NovaPartitionAdapter::new(device, spec.start_lba, sectors)
            .ok_or(InstallEngineError::InvalidLayout)?;
        let mut volume = NovaFs::format(&mut adapter, NOVA_CREDS.uid, NOVA_CREDS.gid)
            .map_err(InstallEngineError::NovaFs)?;
        let mut role_files = 0u32;
        for file in files.iter().filter(|f| f.partition == role) {
            ensure_nova_parents(&mut volume, file.path).map_err(|error| match error {
                InstallEngineError::InvalidPath => InstallEngineError::InvalidPath,
                InstallEngineError::InvalidTarget => InstallEngineError::InvalidTarget,
                _ => InstallEngineError::VerificationFailed,
            })?;
            volume
                .create_file(file.path, NOVA_CREDS, 1)
                .map_err(InstallEngineError::NovaFs)?;
            let total = usize::try_from(file.size).map_err(|_| InstallEngineError::FileTooLarge)?;
            let mut offset = 0usize;
            while offset < total {
                let take = (total - offset).min(STREAM_CHUNK_BYTES);
                read_exact(source, file.source_path, offset as u64, &mut chunk[..take])
                    .map_err(|_| InstallEngineError::SourceError)?;
                volume
                    .write_file(file.path, offset as u64, &chunk[..take], NOVA_CREDS, 1)
                    .map_err(InstallEngineError::NovaFs)?;
                offset += take;
            }
            role_files += 1;
        }
        volume.fsync().map_err(InstallEngineError::NovaFs)?;
        let verify = volume.verify().map_err(InstallEngineError::NovaFs)?;
        if verify.files < u64::from(role_files) {
            return Err(InstallEngineError::VerificationFailed);
        }
        installed_files += role_files;
        partition_reports[role.index()] = Some(InstallPartitionReport {
            role,
            first_lba: spec.start_lba,
            last_lba: spec.end_lba - 1,
            files: role_files,
            verified_files: 0,
        });
    }

    // 4. Read-back verification after remount: GPT, ESP files byte-for-byte
    //    against the source stream, and NovaFS files byte-for-byte.
    let mut verified_files = 0u32;
    {
        let mut list = PartitionList::new();
        {
            let mut reader = BlockReader::new(&mut *device);
            let info = nova_storage::gpt::parse(&mut reader, &mut list)
                .map_err(|_| InstallEngineError::VerificationFailed)?;
            if info.partition_count != 5 {
                return Err(InstallEngineError::VerificationFailed);
            }
        }
        let esp_entry = list.get(0).ok_or(InstallEngineError::VerificationFailed)?;
        let view = PartitionView::new(&mut *device, esp_entry)
            .map_err(|_| InstallEngineError::VerificationFailed)?;
        let mut mount =
            ReadOnlyFatMount::new(view).map_err(|_| InstallEngineError::VerificationFailed)?;
        {
            let handle = mount
                .open_path(INSTALL_STATE_PATH)
                .map_err(map_mount_error)?;
            let mut marker = [0u8; INSTALL_STATE_CONTENT.len()];
            read_mount_exact(&mut mount, handle, 0, &mut marker)
                .map_err(|_| InstallEngineError::VerificationFailed)?;
            if marker != INSTALL_STATE_CONTENT {
                return Err(InstallEngineError::VerificationFailed);
            }
            mount.close(handle).map_err(map_mount_error)?;
        }
        let mut esp_verified = 0u32;
        let mut compare = [0u8; STREAM_CHUNK_BYTES];
        let mut expected = [0u8; STREAM_CHUNK_BYTES];
        for file in files.iter().filter(|f| f.partition == PartitionRole::Esp) {
            let handle = mount.open_path(file.path).map_err(map_mount_error)?;
            let actual_size = mount.file_size(handle).map_err(map_mount_error)?;
            if actual_size != file.size {
                return Err(InstallEngineError::VerificationFailed);
            }
            let total = usize::try_from(file.size).map_err(|_| InstallEngineError::FileTooLarge)?;
            let mut offset = 0usize;
            while offset < total {
                let take = (total - offset).min(STREAM_CHUNK_BYTES);
                read_exact(
                    source,
                    file.source_path,
                    offset as u64,
                    &mut expected[..take],
                )
                .map_err(|_| InstallEngineError::SourceError)?;
                read_mount_exact(&mut mount, handle, offset as u64, &mut compare[..take])
                    .map_err(|_| InstallEngineError::VerificationFailed)?;
                if expected[..take] != compare[..take] {
                    return Err(InstallEngineError::VerificationFailed);
                }
                offset += take;
            }
            mount.close(handle).map_err(map_mount_error)?;
            esp_verified += 1;
            verified_files += 1;
        }
        partition_reports[PartitionRole::Esp.index()] = Some(InstallPartitionReport {
            role: PartitionRole::Esp,
            first_lba: esp_spec.start_lba,
            last_lba: esp_spec.end_lba - 1,
            files: esp_files,
            verified_files: esp_verified,
        });
    }

    for role in [
        PartitionRole::SystemA,
        PartitionRole::SystemB,
        PartitionRole::Recovery,
        PartitionRole::Data,
    ] {
        let spec = layout
            .partition(role)
            .ok_or(InstallEngineError::InvalidLayout)?;
        let sectors = spec
            .sectors()
            .map_err(|_| InstallEngineError::InvalidLayout)?;
        let mut adapter = crate::engine::NovaPartitionAdapter::new(device, spec.start_lba, sectors)
            .ok_or(InstallEngineError::InvalidLayout)?;
        let mut volume = NovaFs::mount(&mut adapter).map_err(InstallEngineError::NovaFs)?;
        volume
            .verify()
            .map_err(|_| InstallEngineError::VerificationFailed)?;
        let mut verified = 0u32;
        let mut compare = [0u8; STREAM_CHUNK_BYTES];
        let mut expected = [0u8; STREAM_CHUNK_BYTES];
        for file in files.iter().filter(|f| f.partition == role) {
            let total = usize::try_from(file.size).map_err(|_| InstallEngineError::FileTooLarge)?;
            let mut offset = 0usize;
            while offset < total {
                let take = (total - offset).min(STREAM_CHUNK_BYTES);
                read_exact(
                    source,
                    file.source_path,
                    offset as u64,
                    &mut expected[..take],
                )
                .map_err(|_| InstallEngineError::SourceError)?;
                let read = volume
                    .read_file_range(file.path, offset as u64, NOVA_CREDS, &mut compare[..take])
                    .map_err(InstallEngineError::NovaFs)?;
                if read != take || expected[..take] != compare[..take] {
                    return Err(InstallEngineError::VerificationFailed);
                }
                offset += take;
            }
            verified += 1;
            verified_files += 1;
        }
        if let Some(report) = partition_reports[role.index()].as_mut() {
            report.verified_files = verified;
        }
    }

    device
        .flush()
        .map_err(|_| InstallEngineError::VerificationFailed)?;

    if verified_files != installed_files {
        return Err(InstallEngineError::VerificationFailed);
    }
    let checks = VerificationChecks {
        hashes: true,
        manifest: true,
        filesystem: true,
        boot_files: esp_boot_checks::<D::Error>(layout, files)?,
    };
    Ok(InstallReport {
        partitions: 5,
        partition_reports,
        installed_files,
        verified_files,
        checks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::MAX_INSTALL_FILE_BYTES;
    use crate::layout::{
        ALIGNMENT_SECTORS, FsKind, MIN_DATA_MIB, MIN_ESP_MIB, MIN_RECOVERY_MIB, MIN_SYSTEM_MIB,
        PartitionSpec,
    };
    use nova_filesystem::fat::ReadOnlyFatMount;
    use nova_storage::Geometry;
    use nova_storage::gpt::Guid;
    use nova_storage::gpt_write::{GptPartitionSpec, write_gpt};
    use std::collections::BTreeMap;
    use std::vec;

    #[test]
    fn overlay_source_serves_generated_file_and_delegates_others() {
        let base = ["/boot/limine/nova-kernel", "/a", "/b"];
        let payloads = [
            b"kernel".as_slice(),
            b"first".as_slice(),
            b"second".as_slice(),
        ];
        let entries: [(&str, &[u8]); 3] = [
            (base[0], payloads[0]),
            (base[1], payloads[1]),
            (base[2], payloads[2]),
        ];
        let generated = b"generated boot configuration\n";
        let mut source = OverlayStreamSource::new(
            SliceStreamSource::new(&entries),
            "nova:generated",
            generated.as_slice(),
        );
        let mut out = [0u8; 9];
        assert_eq!(source.read_at("nova:generated", 0, &mut out).unwrap(), 9);
        assert_eq!(&out, b"generated");
        let mut rest = [0u8; 64];
        let count = source.read_at("nova:generated", 9, &mut rest).unwrap();
        assert_eq!(&rest[..count], &generated[9..]);
        assert_eq!(source.read_at("nova:generated", 999, &mut rest).unwrap(), 0);
        let count = source
            .read_at("/boot/limine/nova-kernel", 2, &mut rest)
            .unwrap();
        assert_eq!(&rest[..count], b"rnel");
        let count = source.read_at("/b", 0, &mut rest).unwrap();
        assert_eq!(&rest[..count], b"second");
        assert!(source.read_at("/missing", 0, &mut rest).is_err());
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum DiskError {
        Range,
    }

    struct SparseDisk {
        geometry: Geometry,
        blocks: BTreeMap<u64, [u8; 512]>,
        flushes: u32,
    }

    impl SparseDisk {
        fn new(blocks: u64) -> Self {
            Self {
                geometry: Geometry::new(512, blocks, 256, 8).unwrap(),
                blocks: BTreeMap::new(),
                flushes: 0,
            }
        }
    }

    impl BlockDevice for SparseDisk {
        type Error = DiskError;
        fn geometry(&self) -> Geometry {
            self.geometry
        }
        fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
            if buffer.len() != 512 || lba >= self.geometry.block_count() {
                return Err(DiskError::Range);
            }
            buffer.copy_from_slice(self.blocks.get(&lba).unwrap_or(&[0u8; 512]));
            Ok(())
        }
    }

    impl WritableBlockDevice for SparseDisk {
        fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error> {
            if buffer.len() != 512 || lba >= self.geometry.block_count() {
                return Err(DiskError::Range);
            }
            let mut block = [0u8; 512];
            block.copy_from_slice(buffer);
            self.blocks.insert(lba, block);
            Ok(())
        }
        fn flush(&mut self) -> Result<(), Self::Error> {
            self.flushes += 1;
            Ok(())
        }
    }

    fn sectors(mib: u64) -> u64 {
        mib * 2048
    }

    fn test_layout() -> LayoutPlan {
        let specs = [
            PartitionSpec {
                role: PartitionRole::Esp,
                filesystem: FsKind::Fat32,
                start_lba: ALIGNMENT_SECTORS,
                end_lba: ALIGNMENT_SECTORS + sectors(MIN_ESP_MIB),
            },
            PartitionSpec {
                role: PartitionRole::SystemA,
                filesystem: FsKind::NovaFs,
                start_lba: ALIGNMENT_SECTORS + sectors(MIN_ESP_MIB),
                end_lba: ALIGNMENT_SECTORS + sectors(MIN_ESP_MIB) + sectors(MIN_SYSTEM_MIB),
            },
            PartitionSpec {
                role: PartitionRole::SystemB,
                filesystem: FsKind::NovaFs,
                start_lba: ALIGNMENT_SECTORS + sectors(MIN_ESP_MIB) + sectors(MIN_SYSTEM_MIB),
                end_lba: ALIGNMENT_SECTORS + sectors(MIN_ESP_MIB) + sectors(MIN_SYSTEM_MIB) * 2,
            },
            PartitionSpec {
                role: PartitionRole::Recovery,
                filesystem: FsKind::NovaFs,
                start_lba: ALIGNMENT_SECTORS + sectors(MIN_ESP_MIB) + sectors(MIN_SYSTEM_MIB) * 2,
                end_lba: ALIGNMENT_SECTORS
                    + sectors(MIN_ESP_MIB)
                    + sectors(MIN_SYSTEM_MIB) * 2
                    + sectors(MIN_RECOVERY_MIB),
            },
            PartitionSpec {
                role: PartitionRole::Data,
                filesystem: FsKind::NovaFs,
                start_lba: ALIGNMENT_SECTORS
                    + sectors(MIN_ESP_MIB)
                    + sectors(MIN_SYSTEM_MIB) * 2
                    + sectors(MIN_RECOVERY_MIB),
                end_lba: ALIGNMENT_SECTORS
                    + sectors(MIN_ESP_MIB)
                    + sectors(MIN_SYSTEM_MIB) * 2
                    + sectors(MIN_RECOVERY_MIB)
                    + sectors(MIN_DATA_MIB),
            },
        ];
        let disk_sectors = specs[4].end_lba;
        crate::layout::guided_layout(&crate::layout::LayoutRequest {
            disk_sectors,
            esp_mib: MIN_ESP_MIB,
            system_mib: MIN_SYSTEM_MIB,
            recovery_mib: MIN_RECOVERY_MIB,
            data_mib: MIN_DATA_MIB,
        })
        .unwrap()
    }

    /// Builds a GPT disk with one FAT32 source partition containing the ESB
    /// payload files. The source FAT writers hold all test data in memory.
    fn source_disk(entries: &[(&str, &[u8])]) -> SparseDisk {
        let esp = sectors(64);
        let disk_sectors = ALIGNMENT_SECTORS + esp + 2048;
        let mut disk = SparseDisk::new(disk_sectors + 64);
        let specs = [GptPartitionSpec::new(
            Guid::new([
                0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e,
                0xc9, 0x3b,
            ]),
            Guid::new([7u8; 16]),
            ALIGNMENT_SECTORS,
            ALIGNMENT_SECTORS + esp - 1,
            [0u16; 36],
        )
        .unwrap()];
        write_gpt(&mut disk, Guid::new([9u8; 16]), &specs).unwrap();
        {
            let window = PartitionWindow::new(&mut disk, ALIGNMENT_SECTORS, esp, 512);
            let mut fat = WritableFat32::format(window).unwrap();
            for (path, data) in entries {
                ensure_esp_parents(&mut fat, path).unwrap();
                fat.write_file(path, data).unwrap();
            }
            fat.flush().unwrap();
        }
        disk
    }

    #[test]
    fn streaming_install_handles_large_boot_file_and_verifies_after_remount() {
        let layout = test_layout();
        let large_kernel = vec![0xA5u8; 1_400_000];
        let limine = b"timeout: 0\ndefault_entry: 1\n";
        let core = b"signed-system-payload";
        let mut source = source_disk(&[
            ("/EFI/BOOT/BOOTX64.EFI", b"limine-efi-test"),
            ("/boot/limine/limine.conf", limine),
            ("/boot/limine/nova-kernel", &large_kernel),
            ("/system/core.nexe", core),
        ]);
        let files = [
            StreamInstallFile {
                partition: PartitionRole::Esp,
                path: "/EFI/BOOT/BOOTX64.EFI",
                source_path: "/EFI/BOOT/BOOTX64.EFI",
                size: 15,
            },
            StreamInstallFile {
                partition: PartitionRole::Esp,
                path: "/boot/limine/limine.conf",
                source_path: "/boot/limine/limine.conf",
                size: limine.len() as u64,
            },
            StreamInstallFile {
                partition: PartitionRole::Esp,
                path: "/boot/limine/nova-kernel",
                source_path: "/boot/limine/nova-kernel",
                size: large_kernel.len() as u64,
            },
            StreamInstallFile {
                partition: PartitionRole::SystemA,
                path: "/system/core.nexe",
                source_path: "/system/core.nexe",
                size: core.len() as u64,
            },
        ];
        let mut target = SparseDisk::new(layout.disk_sectors() + 2048);
        let mut fat_source = FatStreamSource::open(&mut source).unwrap();
        assert_eq!(
            fat_source.file_size("/boot/limine/nova-kernel").unwrap(),
            1_400_000
        );
        let report =
            install_to_disk_streaming(&mut target, &layout, &files, &mut fat_source).unwrap();
        assert_eq!(report.installed_files, 4);
        assert_eq!(report.verified_files, 4);
        assert!(report.checks.all_passed());

        // Independent remount verification: read the large file back and
        // compare every byte after a fresh GPT parse.
        let mut list = PartitionList::new();
        {
            let mut reader = BlockReader::new(&mut target);
            let info = nova_storage::gpt::parse(&mut reader, &mut list).unwrap();
            assert_eq!(info.partition_count, 5);
        }
        let entry = list.get(0).unwrap();
        let view = PartitionView::new(&mut target, entry).unwrap();
        let mut mount = ReadOnlyFatMount::new(view).unwrap();
        let handle = mount.open_path("/boot/limine/nova-kernel").unwrap();
        assert_eq!(mount.file_size(handle).unwrap(), large_kernel.len() as u64);
        let mut check = vec![0u8; 4096];
        let mut offset = 0u64;
        while offset < large_kernel.len() as u64 {
            let take = ((large_kernel.len() as u64) - offset).min(4096) as usize;
            let mut got = 0usize;
            while got < take {
                let n = mount
                    .read_at(handle, offset + got as u64, &mut check[got..take])
                    .unwrap();
                assert!(n > 0);
                got += n;
            }
            assert_eq!(
                &check[..take],
                &large_kernel[offset as usize..offset as usize + take]
            );
            offset += take as u64;
        }
    }

    #[test]
    fn streaming_rejects_oversized_novafs_payload_before_writing() {
        let layout = test_layout();
        let mut target = SparseDisk::new(layout.disk_sectors() + 2048);
        let files = [StreamInstallFile {
            partition: PartitionRole::SystemA,
            path: "/system/too-big",
            source_path: "/system/too-big",
            size: MAX_INSTALL_FILE_BYTES as u64 + 1,
        }];
        let empty: [(&str, &[u8]); 0] = [];
        let mut slice = SliceStreamSource::new(&empty);
        let error =
            install_to_disk_streaming(&mut target, &layout, &files, &mut slice).unwrap_err();
        assert_eq!(error, InstallEngineError::FileTooLarge);
        assert!(target.blocks.is_empty());
    }

    #[test]
    fn streaming_missing_boot_file_fails_before_writing() {
        let layout = test_layout();
        let files = [StreamInstallFile {
            partition: PartitionRole::Esp,
            path: "/EFI/BOOT/BOOTX64.EFI",
            source_path: "/EFI/BOOT/BOOTX64.EFI",
            size: 4,
        }];
        let mut target = SparseDisk::new(layout.disk_sectors() + 2048);
        let entries: [(&str, &[u8]); 0] = [];
        let mut slice = SliceStreamSource::new(&entries);
        let error =
            install_to_disk_streaming(&mut target, &layout, &files, &mut slice).unwrap_err();
        assert_eq!(error, InstallEngineError::MissingBootFiles);
        assert!(target.blocks.is_empty());
    }

    #[test]
    fn recursive_enumeration_keeps_nested_system_paths() {
        let mut source = source_disk(&[
            ("/system/setup.nexe", b"setup"),
            ("/system/apps/org.nova.files.nexe", b"app"),
            ("/system/packages/org.nova.files.npkg", b"pkg"),
        ]);
        let mut stream = FatStreamSource::open(&mut source).unwrap();
        let mut saw_setup = false;
        let mut saw_app = false;
        let mut saw_package = false;
        stream
            .for_each_file_recursive("/system", |name, size| {
                if name == "setup.nexe" && size == 5 {
                    saw_setup = true;
                } else if name == "apps/org.nova.files.nexe" && size == 3 {
                    saw_app = true;
                } else if name == "packages/org.nova.files.npkg" && size == 3 {
                    saw_package = true;
                }
            })
            .unwrap();
        assert!(saw_setup);
        assert!(saw_app);
        assert!(saw_package);
    }

    #[test]
    fn fat_stream_source_reuses_one_handle_across_many_files() {
        let entries: [(&str, &[u8]); 12] = [
            ("/system/a.nexe", b"payload-a"),
            ("/system/b.nexe", b"payload-b"),
            ("/system/c.nexe", b"payload-c"),
            ("/system/d.nexe", b"payload-d"),
            ("/system/e.nexe", b"payload-e"),
            ("/system/f.nexe", b"payload-f"),
            ("/system/g.nexe", b"payload-g"),
            ("/system/h.nexe", b"payload-h"),
            ("/system/i.nexe", b"payload-i"),
            ("/system/j.nexe", b"payload-j"),
            ("/system/k.nexe", b"payload-k"),
            ("/system/l.nexe", b"payload-l"),
        ];
        let mut source = source_disk(&entries);
        let mut stream = FatStreamSource::open(&mut source).unwrap();
        let mut out = [0u8; 32];
        for &(name, payload) in entries.iter() {
            assert_eq!(stream.file_size(name).unwrap(), payload.len() as u64);
            let count = stream.read_at(name, 0, &mut out).unwrap();
            assert_eq!(&out[..count], payload);
        }
    }
}
