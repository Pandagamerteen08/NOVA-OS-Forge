//! Read-only FAT12, FAT16 and FAT32 file-content access.
//!
//! A [`FileReader`] is opened from a validated [`DirectoryEntry`] through
//! [`FatTable::open_file`]. Opening validates the complete cluster chain
//! before any data sector is read. The reader then streams the declared file
//! size through caller-owned buffers using one bounded sector buffer.
//!
//! The reader never loads a whole file into memory, allocates, writes or uses
//! `unsafe`. Every sector read uses the partition-relative block address and
//! the bounded partition view. No absolute device LBA is visible here.
//!
//! Policy for extra clusters: a chain that continues after the cluster that
//! holds the last declared byte is accepted. The whole chain is still
//! validated at open time, so a malformed tail is rejected before any data is
//! read. The stream stops after the declared size and never reads or returns
//! data from the extra clusters.
//!
//! Policy for empty files: a zero-byte entry with cluster zero is a valid
//! empty file with no chain. A zero-byte entry with a non-zero first cluster
//! is accepted only when that cluster starts a valid chain; the chain is
//! validated, but no data sector is read.

use nova_storage::{BlockDevice, BlockReader};

use super::{
    BlockBuffer, ChainError, ChainSummary, Cluster, DirectoryEntry, FatEntryError, FatEntryKind,
    FatTable, FatTableReadError, ViewDevice,
};

/// Reasons a file cannot be opened or read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FileError<E> {
    /// A regular file was required, but the entry has the directory attribute.
    IsDirectory,
    /// A non-empty file entry stores cluster zero.
    MissingCluster {
        /// The declared file size.
        size: u32,
    },
    /// The first cluster belongs to a different validated volume.
    WrongVolume {
        /// Last valid cluster of this table.
        expected_last: u32,
        /// Last valid cluster recorded in the cluster value.
        cluster_last: u32,
    },
    /// The complete cluster-chain validation failed before any data read.
    Chain(ChainError<E>),
    /// The validated chain has fewer clusters than the declared size needs.
    ChainTooShort {
        /// Clusters required to hold the declared size.
        required_clusters: u64,
        /// Clusters present in the validated chain.
        available_clusters: u64,
    },
    /// A FAT entry could not be read while advancing the stream.
    Entry(FatEntryError<E>),
    /// A file data sector could not be read.
    Read {
        /// Partition-relative sector requested.
        sector: u64,
        /// Reader and partition error with both LBAs.
        error: FatTableReadError<E>,
    },
    /// A data region ends outside the declared volume or partition view.
    RegionOutsideVolume {
        /// First partition-relative sector of the cluster.
        first_sector: u64,
        /// Cluster size in sectors.
        sectors: u64,
        /// Declared volume size in sectors.
        total_sectors: u64,
    },
    /// A FAT entry changed after validation and no longer continues the chain.
    ChainChanged {
        /// Cluster whose entry no longer names the next cluster.
        cluster: u32,
    },
    /// A checked length, offset or sector calculation overflowed.
    ArithmeticOverflow,
}

impl<E> FileError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::IsDirectory => "a regular file entry was required",
            Self::MissingCluster { .. } => "a non-empty file has no first cluster",
            Self::WrongVolume { .. } => "the file first cluster belongs to a different FAT volume",
            Self::Chain(_) => "the file cluster chain is invalid",
            Self::ChainTooShort { .. } => {
                "the file cluster chain is shorter than the declared size needs"
            }
            Self::Entry(_) => "a FAT entry could not be read while advancing the file",
            Self::Read { .. } => "a file data sector could not be read",
            Self::RegionOutsideVolume { .. } => "a file data region extends beyond the volume",
            Self::ChainChanged { .. } => "the file cluster chain changed after validation",
            Self::ArithmeticOverflow => "a file offset or sector calculation overflowed",
        }
    }
}

/// Counts the clusters needed for a declared size.
///
/// Returns `None` when the cluster size is zero or the rounded-up addition
/// overflows. The public entry point passes a validated sector size and
/// cluster size, so this helper mainly keeps the checked arithmetic explicit.
pub(super) fn required_cluster_count(file_size: u64, cluster_bytes: u64) -> Option<u64> {
    if cluster_bytes == 0 {
        return None;
    }

    if file_size == 0 {
        return Some(0);
    }

    let rounded = file_size.checked_add(cluster_bytes.checked_sub(1)?)?;

    Some(rounded / cluster_bytes)
}

/// A bounded streaming reader for one regular file.
///
/// The reader borrows the [`FatTable`] that validated the file chain. With
/// [`Self::read`], the caller supplies the output buffer. The reader keeps one
/// sector buffer of at most `MAX_BLOCK_SIZE` bytes internally, so memory use
/// is independent of the file size. A cyclic chain, an invalid marker, an
/// out-of-range cluster or a chain too short for the declared size fails at
/// [`FatTable::open_file`] before any data sector is read.
pub struct FileReader<'t, 'v, D: BlockDevice> {
    table: &'t mut FatTable<'v, D>,
    size: u64,
    position: u64,
    remaining: u64,
    chain: Option<ChainSummary>,
    current: Option<Cluster>,
    sectors_read: u32,
    buffer: BlockBuffer,
    buffer_position: usize,
    buffer_length: usize,
}

impl<'t, 'v, D: BlockDevice> FileReader<'t, 'v, D> {
    /// Returns the declared file size in bytes.
    pub const fn file_size(&self) -> u64 {
        self.size
    }

    /// Returns the number of bytes delivered so far.
    pub const fn position(&self) -> u64 {
        self.position
    }

    /// Returns the number of declared bytes not yet delivered.
    pub const fn remaining(&self) -> u64 {
        self.remaining
    }

    /// Returns the validated chain summary, or `None` for an empty file with
    /// cluster zero.
    pub const fn chain(&self) -> Option<ChainSummary> {
        self.chain
    }

    /// Returns the number of clusters in the validated chain, or zero for an
    /// empty file with cluster zero.
    pub const fn chain_length(&self) -> u64 {
        match self.chain {
            Some(chain) => chain.length(),
            None => 0,
        }
    }

    /// Reads up to `out.len()` bytes of file content.
    ///
    /// Returns `Ok(0)` at end of file or when `out` is empty. The return value
    /// is never more than the remaining declared size, so bytes beyond the
    /// declared size are never exposed even when the final cluster holds
    /// additional data. A short read only occurs at end of file.
    pub fn read(&mut self, out: &mut [u8]) -> Result<usize, FileError<D::Error>> {
        if out.is_empty() || self.remaining == 0 {
            return Ok(0);
        }

        let block_size = self.table.volume.bytes_per_sector() as usize;
        let mut copied = 0usize;

        while copied < out.len() && self.remaining > 0 {
            if self.buffer_position == self.buffer_length {
                self.load_sector(block_size)?;
            }

            let available = self.buffer_length - self.buffer_position;
            let wanted = out.len() - copied;
            let limit = if self.remaining < wanted as u64 {
                self.remaining as usize
            } else {
                wanted
            };
            let take = if available < limit { available } else { limit };

            out[copied..copied + take]
                .copy_from_slice(&self.buffer.0[self.buffer_position..self.buffer_position + take]);
            self.buffer_position += take;
            copied += take;
            self.position += take as u64;
            self.remaining -= take as u64;
        }

        Ok(copied)
    }

    /// Skips up to `count` bytes of file content.
    ///
    /// Returns the number of bytes skipped. The return value is smaller than
    /// `count` only at end of file. The skip consumes declared file bytes
    /// through the same validated chain traversal and bounded sector buffer as
    /// [`Self::read`], and it never skips past the declared size. A chain or
    /// read error is returned unchanged; on error, [`Self::position`] and
    /// [`Self::remaining`] reflect the bytes consumed before the failure.
    pub fn skip(&mut self, count: u64) -> Result<u64, FileError<D::Error>> {
        let mut skipped = 0u64;
        let mut scratch = [0u8; 512];

        while skipped < count && self.remaining > 0 {
            let wanted = count - skipped;
            let limit = if self.remaining < wanted {
                self.remaining
            } else {
                wanted
            };
            let limit = if limit > scratch.len() as u64 {
                scratch.len()
            } else {
                limit as usize
            };
            let taken = self.read(&mut scratch[..limit])?;

            if taken == 0 {
                break;
            }

            skipped += taken as u64;
        }

        Ok(skipped)
    }

    fn load_sector(&mut self, block_size: usize) -> Result<(), FileError<D::Error>> {
        let sectors_per_cluster = u64::from(self.table.volume.sectors_per_cluster());

        loop {
            let cluster = match self.current {
                Some(cluster) => cluster,
                None => return Err(FileError::ArithmeticOverflow),
            };

            if u64::from(self.sectors_read) < sectors_per_cluster {
                let cluster_offset = u64::from(cluster.number() - 2)
                    .checked_mul(sectors_per_cluster)
                    .ok_or(FileError::ArithmeticOverflow)?;
                let first_sector = self
                    .table
                    .volume
                    .first_data_sector()
                    .checked_add(cluster_offset)
                    .ok_or(FileError::ArithmeticOverflow)?;
                let end_sector = first_sector
                    .checked_add(sectors_per_cluster)
                    .ok_or(FileError::ArithmeticOverflow)?;
                let view_blocks = self.table.view.geometry().block_count();

                if end_sector > self.table.volume.total_sectors() || end_sector > view_blocks {
                    return Err(FileError::RegionOutsideVolume {
                        first_sector,
                        sectors: sectors_per_cluster,
                        total_sectors: self.table.volume.total_sectors(),
                    });
                }

                let sector = first_sector
                    .checked_add(u64::from(self.sectors_read))
                    .ok_or(FileError::ArithmeticOverflow)?;
                let mut reader = BlockReader::new(ViewDevice {
                    view: &mut *self.table.view,
                });

                reader
                    .read_blocks(sector, &mut self.buffer.0[..block_size])
                    .map_err(|error| FileError::Read { sector, error })?;

                self.sectors_read += 1;
                self.buffer_position = 0;
                self.buffer_length = block_size;

                return Ok(());
            }

            let entry = self.table.read_entry(cluster).map_err(FileError::Entry)?;
            let next = match entry.kind() {
                FatEntryKind::NextCluster => entry.next_cluster(),
                _ => None,
            };

            match next {
                Some(next) if next.last == self.table.last_cluster => {
                    self.current = Some(next);
                    self.sectors_read = 0;
                }
                _ => {
                    return Err(FileError::ChainChanged {
                        cluster: cluster.number(),
                    });
                }
            }
        }
    }
}

impl<'a, D: BlockDevice> FatTable<'a, D> {
    /// Opens one regular file for read-only streaming.
    ///
    /// A directory entry is rejected with [`FileError::IsDirectory`]. A
    /// non-empty file needs a first cluster. The complete cluster chain is
    /// validated through [`FatTable::validate_chain`] before any data sector
    /// is read. A free, reserved, bad, out-of-range or cyclic chain fails with
    /// [`FileError::Chain`]; a chain with fewer clusters than the declared
    /// size needs fails with [`FileError::ChainTooShort`]. Extra clusters are
    /// allowed and are never read; see the module documentation.
    ///
    /// A zero-byte file with cluster zero opens with an empty stream and no
    /// chain. A zero-byte file with a non-zero first cluster opens only when
    /// its chain is valid; it also returns no bytes.
    pub fn open_file<'t>(
        &'t mut self,
        entry: &DirectoryEntry,
    ) -> Result<FileReader<'t, 'a, D>, FileError<D::Error>> {
        if entry.is_directory() {
            return Err(FileError::IsDirectory);
        }

        let size = u64::from(entry.file_size());
        let cluster_bytes = u64::from(self.volume.bytes_per_sector())
            .checked_mul(u64::from(self.volume.sectors_per_cluster()))
            .ok_or(FileError::ArithmeticOverflow)?;
        let required_clusters =
            required_cluster_count(size, cluster_bytes).ok_or(FileError::ArithmeticOverflow)?;

        let first = match entry.first_cluster() {
            Some(cluster) => cluster,
            None => {
                if size != 0 {
                    return Err(FileError::MissingCluster {
                        size: entry.file_size(),
                    });
                }

                return Ok(FileReader {
                    table: self,
                    size: 0,
                    position: 0,
                    remaining: 0,
                    chain: None,
                    current: None,
                    sectors_read: 0,
                    buffer: BlockBuffer([0u8; nova_storage::MAX_BLOCK_SIZE]),
                    buffer_position: 0,
                    buffer_length: 0,
                });
            }
        };

        if first.last != self.last_cluster {
            return Err(FileError::WrongVolume {
                expected_last: self.last_cluster,
                cluster_last: first.last,
            });
        }

        let chain = self.validate_chain(first).map_err(FileError::Chain)?;

        if chain.length() < required_clusters {
            return Err(FileError::ChainTooShort {
                required_clusters,
                available_clusters: chain.length(),
            });
        }

        Ok(FileReader {
            table: self,
            size,
            position: 0,
            remaining: size,
            chain: Some(chain),
            current: Some(first),
            sectors_read: 0,
            buffer: BlockBuffer([0u8; nova_storage::MAX_BLOCK_SIZE]),
            buffer_position: 0,
            buffer_length: 0,
        })
    }
}
