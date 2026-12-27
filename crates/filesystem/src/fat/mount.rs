//! Read-only FAT mount boundary and bounded in-crate file handles.
//!
//! [`ReadOnlyFatMount`] owns one parser-validated [`PartitionView`] and the
//! [`FatVolume`] that `nova_storage::fat::validate` produced through that
//! view. A caller cannot supply a fabricated volume or a generic block range:
//! the constructor validates the view itself. The mount exposes no raw
//! device, absolute LBA, write method or mutable entry constructor.
//!
//! The handle table has a fixed capacity of [`MAX_OPEN_FILES`]. A handle is
//! created only by a successful [`ReadOnlyFatMount::open_path`] or
//! [`ReadOnlyFatMount::open_path_utf16`]. Opening resolves the path through
//! the existing validated path resolver, rejects the root and directories
//! with the existing [`PathError::IsDirectory`], then validates the complete
//! file cluster chain and declared size through
//! [`FatTable::open_file`] before it changes any slot. A failed open leaves
//! the table unchanged. Handles carry a per-slot generation, so closing a
//! handle or reusing its slot makes the old value stale.
//!
//! Each [`ReadOnlyFatMount::read`] revalidates the stored entry's chain through
//! [`FatTable::open_file`], skips the stored offset through
//! [`FileReader::skip`] and reads at most the bytes that remain in the current
//! logical sector. A call therefore either succeeds and advances the stored
//! offset by the bytes copied into the caller buffer, or fails and leaves the
//! stored offset unchanged. Output is never filled past the declared file
//! size and a call at end of file returns zero without reading data sectors.
//! Callers that need more bytes than one sector can deliver must call
//! [`ReadOnlyFatMount::read`] again with the remaining buffer.
//!
//! The module is `no_std`, allocates nothing, uses no `unsafe` and is
//! read-only. It is a mount boundary, not a VFS: there is no directory
//! enumeration, permissions model, descriptor inheritance or caching layer.

use core::convert::TryFrom;

use nova_storage::BlockDevice;
use nova_storage::fat::{FatError, FatVolume, validate};
use nova_storage::partition::PartitionView;

use super::{
    BlockBuffer, Cluster, DirectoryEntry, FatEntryKind, FatTable, FatTableError, FileError,
    PathError, ResolvedPath,
};

/// Maximum number of simultaneously open handles on one mount.
pub const MAX_OPEN_FILES: usize = 8;

/// A validated open-file handle for one [`ReadOnlyFatMount`].
///
/// The fields are private. Only a successful open produces a live handle.
/// Copying a handle does not open a second file; both values name the same
/// slot until one of them closes it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileHandle {
    index: u8,
    generation: u64,
}

impl FileHandle {
    /// Builds a handle for tests inside this crate.
    #[cfg(test)]
    pub(super) const fn from_parts(index: u8, generation: u64) -> Self {
        Self { index, generation }
    }
}

/// One open file entry stored in the handle table.
#[derive(Clone, Copy)]
struct OpenFile {
    entry: DirectoryEntry,
    offset: u64,
    cursor_cluster: Option<Cluster>,
    cursor_index: u64,
}

/// One handle table slot. The generation makes closed handles stale even
/// after the slot is reused for a new file.
#[derive(Clone, Copy)]
struct HandleSlot {
    generation: u64,
    file: Option<OpenFile>,
}

const EMPTY_SLOT: HandleSlot = HandleSlot {
    generation: 0,
    file: None,
};

/// Reasons a mount operation fails.
///
/// Path failures and file failures keep the exact underlying
/// [`PathError`]/[`FileError`]. A table-open failure keeps the existing
/// [`FatTableError`]. Handle failures are separate from file errors.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MountError<E> {
    /// The validated volume could not be opened as a FAT table.
    Table(FatTableError),
    /// Path resolution or the regular-file check failed.
    Path(PathError<E>),
    /// The file chain validation, skip or read failed.
    File(FileError<E>),
    /// Every handle slot is in use.
    HandleTableFull,
    /// The handle index is outside the fixed handle table.
    InvalidHandle,
    /// The handle is closed, was replaced, or never named a live file.
    StaleHandle,
    /// A file offset or length calculation overflowed.
    ArithmeticOverflow,
}

impl<E> MountError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::Table(_) => "the validated volume could not be opened as a FAT table",
            Self::Path(_) => "the path could not be resolved or opened",
            Self::File(_) => "the file operation failed",
            Self::HandleTableFull => "the mount handle table is full",
            Self::InvalidHandle => "the file handle is not valid",
            Self::StaleHandle => "the file handle is closed or was replaced",
            Self::ArithmeticOverflow => "a file offset or length calculation overflowed",
        }
    }
}

/// A read-only FAT mount boundary with a fixed-capacity handle table.
///
/// The mount owns the same validated partition view that validated the
/// volume. Every operation builds a short-lived [`FatTable`] over that view,
/// so the mount can serve several interleaved handles without exposing a
/// long-lived mutable table or a second raw-device path.
pub struct ReadOnlyFatMount<D: BlockDevice> {
    view: PartitionView<D>,
    volume: FatVolume,
    slots: [HandleSlot; MAX_OPEN_FILES],
}

impl<D: BlockDevice> ReadOnlyFatMount<D> {
    /// Validates one parser-generated partition view and creates a mount.
    ///
    /// The volume is validated again through `nova_storage::fat::validate`;
    /// the caller does not pass a separate volume value. The mount is ready
    /// with no open handles. A validation failure returns the unchanged
    /// [`FatError`] and creates no mount.
    #[inline(never)]
    pub fn new(mut view: PartitionView<D>) -> Result<Self, FatError<D::Error>> {
        let volume = validate(&mut view)?;

        Ok(Self {
            view,
            volume,
            slots: [EMPTY_SLOT; MAX_OPEN_FILES],
        })
    }

    /// Returns the validated volume metadata.
    pub const fn volume(&self) -> FatVolume {
        self.volume
    }

    /// Returns the number of live handles.
    pub fn open_file_count(&self) -> usize {
        self.slots.iter().filter(|slot| slot.file.is_some()).count()
    }

    /// Opens one regular file by a UTF-8 absolute path.
    ///
    /// The path uses the documented `/`-only syntax of the path resolver. The
    /// root, directories, missing entries and invalid paths fail with the
    /// existing [`PathError`] wrapped in [`MountError::Path`]. Before a slot
    /// changes, the complete file chain and declared size are validated
    /// through [`FatTable::open_file`]; a chain failure returns
    /// [`MountError::File`] and no handle. A full table returns
    /// [`MountError::HandleTableFull`]. Opening a path that already has a
    /// live handle creates a separate handle with its own offset.
    pub fn open_path(&mut self, path: &str) -> Result<FileHandle, MountError<D::Error>> {
        let slot = self.free_slot().ok_or(MountError::HandleTableFull)?;
        let entry =
            self.resolve_regular_file(|table| table.resolve_path(path).map_err(MountError::Path))?;
        Ok(self.install(slot, entry))
    }

    /// Opens one regular file by explicit UTF-16 code-unit path.
    ///
    /// Input units, syntax, surrogate rejection, name comparison and limits
    /// are the same as [`FatTable::resolve_path_utf16`]. All slot and
    /// validation rules match [`Self::open_path`].
    pub fn open_path_utf16(&mut self, path: &[u16]) -> Result<FileHandle, MountError<D::Error>> {
        let slot = self.free_slot().ok_or(MountError::HandleTableFull)?;
        let entry = self.resolve_regular_file(|table| {
            table.resolve_path_utf16(path).map_err(MountError::Path)
        })?;
        Ok(self.install(slot, entry))
    }

    /// Closes one live handle.
    ///
    /// Returns [`MountError::InvalidHandle`] for an index outside the table
    /// and [`MountError::StaleHandle`] for an already closed or replaced
    /// handle. Closing does not touch the volume.
    pub fn close(&mut self, handle: FileHandle) -> Result<(), MountError<D::Error>> {
        let index = self.lookup(handle)?;
        self.slots[index].file = None;
        Ok(())
    }

    /// Reads bytes from one handle at its stored offset.
    ///
    /// Returns zero at end of file or when `out` is empty. Otherwise the call
    /// reads from the stored offset through a freshly validated
    /// [`FileReader`](super::FileReader) and delivers at most the bytes that
    /// remain in the current logical sector, so `out` can receive fewer bytes
    /// than its length even before end of file. The stored offset advances by
    /// the exact number of bytes returned and never exceeds the declared file
    /// size. On any chain, skip or read error the returned error is
    /// [`MountError::File`] with the original [`FileError`], `out` is not
    /// written for the failing sector, and the stored offset is unchanged.
    ///
    /// Every call reopens the file and skips to the stored offset, which
    /// revalidates the chain but reads previously consumed sectors again.
    /// The cost of one call grows with the offset; callers that read a whole
    /// file should use large output buffers and short reads only at sector
    /// boundaries. A cached cluster cursor is deliberately out of scope.
    pub fn read(
        &mut self,
        handle: FileHandle,
        out: &mut [u8],
    ) -> Result<usize, MountError<D::Error>> {
        let index = self.lookup(handle)?;

        let (entry, offset) = {
            let Some(file) = self.slots[index].file else {
                return Err(MountError::StaleHandle);
            };

            (file.entry, file.offset)
        };

        if out.is_empty() {
            return Ok(0);
        }

        let size = u64::from(entry.file_size());

        if offset >= size {
            return Ok(0);
        }

        let block_size = u64::from(self.volume.bytes_per_sector());

        if block_size == 0 {
            return Err(MountError::ArithmeticOverflow);
        }

        let remaining = size - offset;
        let sector_offset = offset % block_size;
        let sector_room = block_size - sector_offset;
        let out_len = u64::try_from(out.len()).map_err(|_| MountError::ArithmeticOverflow)?;
        let wanted = out_len.min(remaining).min(sector_room);
        let wanted = usize::try_from(wanted).map_err(|_| MountError::ArithmeticOverflow)?;

        let count = {
            let mut table = self.table()?;
            let mut reader = table.open_file(&entry).map_err(MountError::File)?;
            let skipped = reader.skip(offset).map_err(MountError::File)?;

            if skipped != offset {
                return Err(MountError::File(FileError::ChainChanged {
                    cluster: entry.first_cluster_number(),
                }));
            }

            reader.read(&mut out[..wanted]).map_err(MountError::File)?
        };

        let Some(file) = self.slots[index].file.as_mut() else {
            return Err(MountError::StaleHandle);
        };

        file.offset = file
            .offset
            .checked_add(count as u64)
            .ok_or(MountError::ArithmeticOverflow)?;

        Ok(count)
    }

    /// Reads bytes from one handle at an explicit byte offset.
    ///
    /// This is the random-access counterpart of [`Self::read`]. It validates
    /// the handle, the chain and the requested offset on every call and does
    /// not change the stored sequential offset. An offset at or past the
    /// declared size returns zero without reading a data sector.
    pub fn read_at(
        &mut self,
        handle: FileHandle,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, MountError<D::Error>> {
        let index = self.lookup(handle)?;

        let entry = {
            let Some(file) = self.slots[index].file else {
                return Err(MountError::StaleHandle);
            };
            file.entry
        };

        if out.is_empty() {
            return Ok(0);
        }

        let size = u64::from(entry.file_size());

        if offset >= size {
            return Ok(0);
        }

        let block_size = u64::from(self.volume.bytes_per_sector());

        if block_size == 0 {
            return Err(MountError::ArithmeticOverflow);
        }

        let remaining = size - offset;
        let sector_offset = offset % block_size;
        let sector_room = block_size - sector_offset;
        let out_len = u64::try_from(out.len()).map_err(|_| MountError::ArithmeticOverflow)?;
        let wanted = out_len.min(remaining).min(sector_room);
        let wanted = usize::try_from(wanted).map_err(|_| MountError::ArithmeticOverflow)?;

        let mut table = self.table()?;
        let mut reader = table.open_file(&entry).map_err(MountError::File)?;
        let skipped = reader.skip(offset).map_err(MountError::File)?;

        if skipped != offset {
            return Err(MountError::File(FileError::ChainChanged {
                cluster: entry.first_cluster_number(),
            }));
        }

        reader.read(&mut out[..wanted]).map_err(MountError::File)
    }

    /// Reads bytes from one handle with a cached sequential cluster cursor.
    ///
    /// Unlike [`Self::read_at`], this method can fill the whole output buffer
    /// across sector and cluster boundaries and only advances the cached chain
    /// position forward. The handle was fully chain-validated at open time;
    /// every FAT entry traversed here is still validated. This is the bounded
    /// streaming path used by the installer and verification code.
    pub fn read_stream_at(
        &mut self,
        handle: FileHandle,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, MountError<D::Error>> {
        let index = self.lookup(handle)?;
        let (entry, cached_cluster, cached_index) = {
            let Some(file) = self.slots[index].file else {
                return Err(MountError::StaleHandle);
            };
            (file.entry, file.cursor_cluster, file.cursor_index)
        };
        if out.is_empty() {
            return Ok(0);
        }
        let size = u64::from(entry.file_size());
        if offset >= size {
            return Ok(0);
        }
        let Some(first) = entry.first_cluster() else {
            return Ok(0);
        };
        let block_size = u64::from(self.volume.bytes_per_sector());
        let sectors_per_cluster = u64::from(self.volume.sectors_per_cluster());
        let cluster_bytes = block_size
            .checked_mul(sectors_per_cluster)
            .ok_or(MountError::ArithmeticOverflow)?;
        if cluster_bytes == 0 {
            return Err(MountError::ArithmeticOverflow);
        }
        let target_index = offset / cluster_bytes;
        let in_cluster = offset % cluster_bytes;
        let mut current = first;
        let mut current_index = 0u64;
        if let Some(cluster) = cached_cluster
            && cached_index <= target_index
        {
            current = cluster;
            current_index = cached_index;
        }
        let wanted = usize::try_from((size - offset).min(out.len() as u64))
            .map_err(|_| MountError::ArithmeticOverflow)?;
        let result = (|| -> Result<usize, MountError<D::Error>> {
            let mut table = self.table()?;
            while current_index < target_index {
                let fat_entry = table
                    .read_entry(current)
                    .map_err(|error| MountError::File(FileError::Entry(error)))?;
                let next = match fat_entry.kind() {
                    FatEntryKind::NextCluster => fat_entry.next_cluster(),
                    _ => None,
                };
                match next {
                    Some(next) if next.last == table.last_cluster => {
                        current = next;
                        current_index += 1;
                    }
                    _ => {
                        return Err(MountError::File(FileError::ChainChanged {
                            cluster: current.number(),
                        }));
                    }
                }
            }
            let mut copied = 0usize;
            let mut position_in_cluster = in_cluster;
            let mut sector_buffer = BlockBuffer([0u8; nova_storage::MAX_BLOCK_SIZE]);
            while copied < wanted {
                let sector_index = u32::try_from(position_in_cluster / block_size)
                    .map_err(|_| MountError::ArithmeticOverflow)?;
                let in_sector = (position_in_cluster % block_size) as usize;
                table
                    .read_cluster_sector(
                        current,
                        sector_index,
                        &mut sector_buffer.0[..block_size as usize],
                    )
                    .map_err(MountError::File)?;
                let take = (wanted - copied)
                    .min(block_size as usize - in_sector)
                    .min((cluster_bytes - position_in_cluster) as usize);
                out[copied..copied + take]
                    .copy_from_slice(&sector_buffer.0[in_sector..in_sector + take]);
                copied += take;
                position_in_cluster += take as u64;
                if position_in_cluster == cluster_bytes && copied < wanted {
                    let fat_entry = table
                        .read_entry(current)
                        .map_err(|error| MountError::File(FileError::Entry(error)))?;
                    let next = match fat_entry.kind() {
                        FatEntryKind::NextCluster => fat_entry.next_cluster(),
                        _ => None,
                    };
                    match next {
                        Some(next) if next.last == table.last_cluster => {
                            current = next;
                            current_index += 1;
                            position_in_cluster = 0;
                        }
                        _ => {
                            return Err(MountError::File(FileError::ChainChanged {
                                cluster: current.number(),
                            }));
                        }
                    }
                }
            }
            Ok(copied)
        })();
        match result {
            Ok(count) => {
                if let Some(file) = self.slots[index].file.as_mut() {
                    file.cursor_cluster = Some(current);
                    file.cursor_index = current_index;
                    file.offset = offset
                        .checked_add(count as u64)
                        .ok_or(MountError::ArithmeticOverflow)?;
                }
                Ok(count)
            }
            Err(error) => Err(error),
        }
    }

    /// Resolves one absolute UTF-8 path through the mount's validated view.
    ///
    /// The result is the same parser-validated
    /// [`ResolvedPath`](super::ResolvedPath) used by the path resolver. It is
    /// the read-only namespace lookup behind the storage service's stat and
    /// open-directory requests.
    pub fn resolve_path(&mut self, path: &str) -> Result<ResolvedPath, MountError<D::Error>> {
        let mut table = self.table()?;
        table.resolve_path(path).map_err(MountError::Path)
    }

    /// Enumerates one directory path and passes each validated entry slot to
    /// the visitor.
    ///
    /// The root directory and cluster-chain directories are both supported.
    /// The visitor receives the short entry and optional validated long name,
    /// exactly as the directory parser produced them; the borrowed long name
    /// is valid only during the callback. A path naming a regular file returns
    /// the existing path error through [`MountError::Path`].
    pub fn enumerate_directory_path<F>(
        &mut self,
        path: &str,
        visitor: F,
    ) -> Result<super::DirectorySummary, MountError<D::Error>>
    where
        F: for<'slot> FnMut(super::directory::DirectorySlot<'slot>),
    {
        let mut table = self.table()?;
        let resolved = table.resolve_path(path).map_err(MountError::Path)?;

        match resolved {
            ResolvedPath::Root => table
                .enumerate_root_directory_with_long_names(visitor)
                .map_err(|error| {
                    MountError::Path(PathError::Directory {
                        component: 0,
                        error,
                    })
                }),
            ResolvedPath::Entry(entry) if entry.is_directory() => {
                let cluster = entry.first_cluster().ok_or(MountError::Path(
                    PathError::DirectoryWithoutCluster { component: 0 },
                ))?;
                table
                    .enumerate_cluster_directory_with_long_names(cluster, visitor)
                    .map_err(|error| {
                        MountError::Path(PathError::Directory {
                            component: 0,
                            error,
                        })
                    })
            }
            ResolvedPath::Entry(_) => {
                Err(MountError::Path(PathError::NotDirectory { component: 0 }))
            }
        }
    }

    /// Enumerates one directory path with a resumable ordinal cursor.
    ///
    /// The visitor returns true to continue or false to stop before consuming
    /// the current entry. The returned page records the next ordinal and
    /// whether the walk stopped early. Directory order is the on-disk order;
    /// dot entries are reported to the visitor and must be filtered by the
    /// caller if desired.
    pub fn enumerate_directory_path_from<F>(
        &mut self,
        path: &str,
        start_entry: u64,
        visitor: F,
    ) -> Result<super::DirectoryPage, MountError<D::Error>>
    where
        F: for<'slot> FnMut(super::directory::DirectorySlot<'slot>) -> bool,
    {
        let mut table = self.table()?;
        let resolved = table.resolve_path(path).map_err(MountError::Path)?;
        match resolved {
            ResolvedPath::Root => table
                .enumerate_root_directory_from_with_long_names(start_entry, visitor)
                .map_err(|error| {
                    MountError::Path(PathError::Directory {
                        component: 0,
                        error,
                    })
                }),
            ResolvedPath::Entry(entry) if entry.is_directory() => {
                let cluster = entry.first_cluster().ok_or(MountError::Path(
                    PathError::DirectoryWithoutCluster { component: 0 },
                ))?;
                table
                    .enumerate_cluster_directory_from_with_long_names(cluster, start_entry, visitor)
                    .map_err(|error| {
                        MountError::Path(PathError::Directory {
                            component: 0,
                            error,
                        })
                    })
            }
            ResolvedPath::Entry(_) => {
                Err(MountError::Path(PathError::NotDirectory { component: 0 }))
            }
        }
    }

    /// Returns the stored byte offset of one live handle.
    ///
    /// The offset starts at zero and advances only for bytes returned by
    /// [`Self::read`].
    pub fn file_offset(&self, handle: FileHandle) -> Result<u64, MountError<D::Error>> {
        let index = self.lookup(handle)?;
        let Some(file) = self.slots[index].file else {
            return Err(MountError::StaleHandle);
        };

        Ok(file.offset)
    }

    /// Returns the declared byte size of one live handle.
    pub fn file_size(&self, handle: FileHandle) -> Result<u64, MountError<D::Error>> {
        let index = self.lookup(handle)?;
        let Some(file) = self.slots[index].file else {
            return Err(MountError::StaleHandle);
        };

        Ok(u64::from(file.entry.file_size()))
    }

    /// Builds a temporary FAT table over the mount's validated view.
    fn table(&mut self) -> Result<FatTable<'_, D>, MountError<D::Error>> {
        FatTable::new(&mut self.view, self.volume).map_err(MountError::Table)
    }

    /// Returns the first free slot index without changing the table.
    fn free_slot(&self) -> Option<usize> {
        self.slots.iter().position(|slot| slot.file.is_none())
    }

    /// Resolves a path and validates that it names a regular file.
    ///
    /// The temporary table borrow ends before the caller installs a handle.
    /// Nothing in the handle table changes on any error path.
    fn resolve_regular_file<F>(
        &mut self,
        resolve: F,
    ) -> Result<DirectoryEntry, MountError<D::Error>>
    where
        F: FnOnce(&mut FatTable<'_, D>) -> Result<ResolvedPath, MountError<D::Error>>,
    {
        let mut table = self.table()?;
        let resolved = resolve(&mut table)?;

        let entry = match resolved {
            ResolvedPath::Entry(entry) if !entry.is_directory() => entry,
            _ => return Err(MountError::Path(PathError::IsDirectory)),
        };

        // Validate the complete chain and declared size before a handle exists.
        // A valid open reads no file data sector; the reader is dropped here.
        let _validated = table.open_file(&entry).map_err(MountError::File)?;

        Ok(entry)
    }

    /// Installs a validated entry in a free slot and returns its new handle.
    fn install(&mut self, index: usize, entry: DirectoryEntry) -> FileHandle {
        let slot = &mut self.slots[index];
        let next = slot.generation.wrapping_add(1);

        slot.generation = if next == 0 { 1 } else { next };
        slot.file = Some(OpenFile {
            entry,
            offset: 0,
            cursor_cluster: entry.first_cluster(),
            cursor_index: 0,
        });

        FileHandle {
            index: index as u8,
            generation: slot.generation,
        }
    }

    /// Validates one handle and returns its table index.
    fn lookup(&self, handle: FileHandle) -> Result<usize, MountError<D::Error>> {
        let index = usize::from(handle.index);

        if index >= MAX_OPEN_FILES {
            return Err(MountError::InvalidHandle);
        }

        let slot = &self.slots[index];

        if slot.file.is_none() || slot.generation != handle.generation {
            return Err(MountError::StaleHandle);
        }

        Ok(index)
    }
}
