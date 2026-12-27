//! Read-only FAT table access, bounded cluster-chain validation, directory
//! enumeration, bounded path resolution, streaming file-content access and a
//! bounded read-only mount boundary with fixed-capacity file handles.
//!
//! This layer consumes a [`FatVolume`] that was already validated by
//! `nova_storage::fat::validate` and a bounded `PartitionView` for the same
//! partition. It reads only the selected FAT copy. Every entry read uses the
//! partition-relative block address and the storage reader's normal bounds
//! checks.
//!
//! FAT12 entries are packed, so an entry can span two logical sectors. FAT16
//! and FAT32 entries are explicitly decoded little-endian. A FAT32 entry uses
//! only its low 28 bits; the upper four reserved bits are retained for
//! diagnostics but do not become part of the cluster number.
//!
//! The mirroring policy is deliberately conservative. FAT12 and FAT16 use
//! copy zero. FAT32 with mirroring enabled uses copy zero. FAT32 with
//! mirroring disabled uses the active FAT recorded by the validated volume.
//! Copies are not compared, synchronized or repaired in this milestone.
//!
//! Chain traversal is bounded by the validated data-cluster count. A chain
//! that reaches the bound returns [`ChainError::TraversalLimit`] rather than
//! continuing. Exact cycle detection would require a visited set; this
//! alloc-free layer reports the bounded failure instead. End-of-chain is a
//! normal [`ChainSummary`] result.
//!
//! The module is `no_std`, allocates nothing, uses no `unsafe` and has no write
//! path.

use core::convert::TryFrom;

pub mod directory;
pub mod file;
pub mod mount;
pub mod path;

pub use directory::{
    DirectoryEntry, DirectoryEntryError, DirectoryError, DirectoryPage, DirectorySlot,
    DirectorySummary, LongName, LongNameError, MAX_LONG_NAME_UNITS, ShortName, long_name_checksum,
};
pub use file::{FileError, FileReader};
pub use mount::{FileHandle, MAX_OPEN_FILES, MountError, ReadOnlyFatMount};
pub use path::{
    MAX_COMPONENT_UNITS, MAX_COMPONENTS, MAX_PATH_LENGTH, PathError, PathSyntaxError, ResolvedPath,
};

use nova_storage::fat::{FatVariant, FatVolume};
use nova_storage::partition::{PartitionReadError, PartitionView};
use nova_storage::{BlockDevice, BlockReader, MAX_BLOCK_SIZE, ReadError};

/// A cluster number proven to be inside one validated volume.
///
/// The fields are private. [`FatTable::cluster`] and [`FatEntry::next_cluster`]
/// are the only ways to obtain a value. A cluster also remembers the last
/// valid cluster number of its volume, so it cannot be reused with a different
/// table by accident.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Cluster {
    number: u32,
    last: u32,
}

impl Cluster {
    /// Returns the cluster number.
    pub const fn number(self) -> u32 {
        self.number
    }

    /// Returns true when this is the highest valid data cluster.
    pub const fn is_last(self) -> bool {
        self.number == self.last
    }
}

/// The decoded state of one FAT entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FatEntryKind {
    /// The entry is free.
    Free,
    /// The entry is in a reserved marker range.
    Reserved,
    /// The entry is a bad-cluster marker.
    Bad,
    /// The entry terminates a chain.
    EndOfChain,
    /// The entry names another data cluster in this volume.
    NextCluster,
    /// The entry is not a marker but names a cluster outside this volume.
    InvalidNextCluster,
}

/// One decoded FAT entry.
///
/// The fields are private and [`FatTable::read_entry`] is the only constructor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FatEntry {
    index: u32,
    raw_value: u32,
    value: u32,
    kind: FatEntryKind,
    next: Option<Cluster>,
}

impl FatEntry {
    /// Returns the FAT entry index that was read.
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// Returns the complete value read from the table.
    ///
    /// For FAT32 this keeps the upper four reserved bits. Use [`Self::value`]
    /// for the decoded 28-bit cluster value.
    pub const fn raw_value(&self) -> u32 {
        self.raw_value
    }

    /// Returns the decoded entry value.
    ///
    /// For FAT12 this is the low 12 bits, for FAT16 the 16-bit value, and for
    /// FAT32 the low 28 bits.
    pub const fn value(&self) -> u32 {
        self.value
    }

    /// Returns the decoded entry class.
    pub const fn kind(&self) -> FatEntryKind {
        self.kind
    }

    /// Returns the next validated cluster, or `None` for every other class.
    pub const fn next_cluster(&self) -> Option<Cluster> {
        self.next
    }

    /// Returns true when this entry terminates a chain.
    pub const fn is_end_of_chain(&self) -> bool {
        matches!(self.kind, FatEntryKind::EndOfChain)
    }

    /// Returns true when this entry is free.
    pub const fn is_free(&self) -> bool {
        matches!(self.kind, FatEntryKind::Free)
    }

    /// Returns true when this entry is reserved.
    pub const fn is_reserved(&self) -> bool {
        matches!(self.kind, FatEntryKind::Reserved)
    }

    /// Returns true when this entry is a bad-cluster marker.
    pub const fn is_bad(&self) -> bool {
        matches!(self.kind, FatEntryKind::Bad)
    }

    /// Returns true when this entry names a valid next cluster.
    pub const fn is_next_cluster(&self) -> bool {
        matches!(self.kind, FatEntryKind::NextCluster)
    }

    /// Returns true when this entry names a cluster outside the volume.
    pub const fn is_invalid_next_cluster(&self) -> bool {
        matches!(self.kind, FatEntryKind::InvalidNextCluster)
    }
}

/// A successfully traversed chain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChainSummary {
    start: Cluster,
    last: Cluster,
    length: u64,
}

impl ChainSummary {
    /// Returns the first cluster.
    pub const fn start(&self) -> Cluster {
        self.start
    }

    /// Returns the cluster whose entry ended the chain.
    pub const fn last(&self) -> Cluster {
        self.last
    }

    /// Returns the number of clusters in the chain.
    pub const fn length(&self) -> u64 {
        self.length
    }
}

/// A block read through the partition view.
///
/// The outer error is the reader result. The inner error keeps the
/// partition-relative and absolute LBA and the original transport error.
pub type FatTableReadError<E> = ReadError<PartitionReadError<E>>;

/// Reasons a FAT table cannot be opened.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FatTableError {
    /// The view block size differs from the validated sector size.
    SectorSizeMismatch {
        /// Sector size in the validated volume.
        volume: u16,
        /// Block size of the partition view.
        view: u32,
    },
    /// The declared volume is larger than the partition view.
    VolumeExceedsPartition {
        /// Declared volume size in sectors.
        volume_sectors: u64,
        /// Partition block count.
        partition_sectors: u64,
    },
    /// The FAT copy count is outside the supported range.
    InvalidFatCount {
        /// Count from the validated volume.
        count: u8,
    },
    /// The active FAT index does not name a present copy.
    InvalidActiveFat {
        /// Active FAT index.
        active_fat: u8,
        /// Present FAT count.
        fat_count: u8,
    },
    /// A FAT table location or size calculation overflowed.
    ArithmeticOverflow,
    /// A FAT copy does not fit in the declared volume.
    FatRegionExceedsVolume {
        /// First sector of the selected copy.
        first_sector: u64,
        /// Size of one copy in sectors.
        sectors: u32,
        /// Declared volume size in sectors.
        total_sectors: u64,
    },
    /// The selected FAT copy has fewer entries than the data range needs.
    InsufficientFatCapacity {
        /// Required entries, including the two reserved entries.
        required_entries: u64,
        /// Entries that fit in one FAT copy.
        capacity_entries: u64,
    },
}

impl FatTableError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::SectorSizeMismatch { .. } => "the volume sector size differs from the view",
            Self::VolumeExceedsPartition { .. } => "the FAT volume is larger than its partition",
            Self::InvalidFatCount { .. } => "the FAT copy count is invalid",
            Self::InvalidActiveFat { .. } => "the active FAT does not name a present copy",
            Self::ArithmeticOverflow => "a FAT table location calculation overflowed",
            Self::FatRegionExceedsVolume { .. } => "a FAT copy extends beyond the declared volume",
            Self::InsufficientFatCapacity { .. } => "a FAT copy cannot address every data cluster",
        }
    }
}

/// Reasons a cluster cannot be represented by this table.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClusterError {
    /// Cluster numbers below two are reserved and are not data clusters.
    BelowDataRegion {
        /// The rejected cluster number.
        number: u32,
    },
    /// The cluster is above the validated data-cluster range.
    AboveDataRegion {
        /// The rejected cluster number.
        number: u32,
        /// The last valid data cluster.
        last: u32,
    },
}

impl ClusterError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::BelowDataRegion { .. } => "the cluster is below the data region",
            Self::AboveDataRegion { .. } => "the cluster is above the data region",
        }
    }
}

/// Reasons one FAT entry cannot be read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FatEntryError<E> {
    /// The entry index is outside the selected FAT copy.
    EntryOutsideFat {
        /// Entry index.
        index: u32,
        /// Byte offset in the FAT copy.
        offset: u64,
        /// Number of bytes required for the entry.
        size: u64,
        /// Size of one FAT copy in bytes.
        fat_bytes: u64,
    },
    /// The cluster belongs to a different validated volume.
    WrongVolume {
        /// Last valid cluster of this table.
        expected_last: u32,
        /// Last valid cluster recorded in the cluster value.
        cluster_last: u32,
    },
    /// A checked offset or sector calculation overflowed.
    ArithmeticOverflow,
    /// The selected FAT sector could not be read.
    Read {
        /// Entry index being decoded.
        index: u32,
        /// Selected FAT copy.
        fat_index: u8,
        /// Partition-relative sector requested.
        sector: u64,
        /// Reader and partition error with both LBAs.
        error: FatTableReadError<E>,
    },
}

impl<E> FatEntryError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::EntryOutsideFat { .. } => "the FAT entry is outside the selected FAT copy",
            Self::WrongVolume { .. } => "the cluster belongs to a different FAT volume",
            Self::ArithmeticOverflow => "a FAT entry offset calculation overflowed",
            Self::Read { .. } => "the FAT entry sector could not be read",
        }
    }
}

/// Reasons chain validation fails.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChainError<E> {
    /// The entry read failed.
    Entry(FatEntryError<E>),
    /// A continuation pointed at a free cluster.
    FreeCluster {
        /// Cluster whose entry was free.
        cluster: u32,
    },
    /// A continuation pointed at a reserved marker.
    ReservedCluster {
        /// Cluster whose entry was reserved.
        cluster: u32,
        /// Raw marker value.
        value: u32,
    },
    /// A continuation pointed at a bad-cluster marker.
    BadCluster {
        /// Cluster whose entry was bad.
        cluster: u32,
        /// Raw marker value.
        value: u32,
    },
    /// A continuation named an out-of-range cluster.
    InvalidNextCluster {
        /// Cluster whose entry was invalid.
        cluster: u32,
        /// Decoded value that was rejected.
        value: u32,
    },
    /// The chain reached the maximum possible number of data clusters.
    TraversalLimit {
        /// Maximum number of permitted steps.
        max_clusters: u64,
    },
}

impl<E> ChainError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::Entry(_) => "the FAT entry could not be read",
            Self::FreeCluster { .. } => "a free cluster was found in a chain",
            Self::ReservedCluster { .. } => "a reserved cluster was found in a chain",
            Self::BadCluster { .. } => "a bad cluster was found in a chain",
            Self::InvalidNextCluster { .. } => "an invalid next cluster was found in a chain",
            Self::TraversalLimit { .. } => "the cluster-chain traversal limit was reached",
        }
    }
}

/// Bounded read-only access to one validated FAT volume.
///
/// The table borrows the same [`PartitionView`] that validated the volume.
/// The view is consumed for the table's lifetime, so no second raw-device path
/// is created. The table keeps only one selected FAT copy and never reads data
/// clusters.
pub struct FatTable<'a, D: BlockDevice> {
    view: &'a mut PartitionView<D>,
    volume: FatVolume,
    selected_fat: u8,
    fat_start_sector: u64,
    fat_size_bytes: u64,
    last_cluster: u32,
}

impl<'a, D: BlockDevice> FatTable<'a, D> {
    /// Opens the selected FAT copy for a validated volume.
    ///
    /// FAT12 and FAT16 select copy zero. A FAT32 volume with mirroring
    /// enabled selects copy zero. A FAT32 volume with mirroring disabled
    /// selects its validated active FAT. Copies are not compared.
    pub fn new(view: &'a mut PartitionView<D>, volume: FatVolume) -> Result<Self, FatTableError> {
        let view_block_size = view.geometry().block_size();

        if u32::from(volume.bytes_per_sector()) != view_block_size as u32 {
            return Err(FatTableError::SectorSizeMismatch {
                volume: volume.bytes_per_sector(),
                view: view_block_size as u32,
            });
        }

        if volume.total_sectors() > view.geometry().block_count() {
            return Err(FatTableError::VolumeExceedsPartition {
                volume_sectors: volume.total_sectors(),
                partition_sectors: view.geometry().block_count(),
            });
        }

        let fat_count = volume.fat_count();

        if fat_count == 0 || fat_count > 2 {
            return Err(FatTableError::InvalidFatCount { count: fat_count });
        }

        let selected_fat = match volume.variant() {
            FatVariant::Fat32 => match volume.active_fat() {
                Some(active) if active < fat_count => active,
                Some(active) => {
                    return Err(FatTableError::InvalidActiveFat {
                        active_fat: active,
                        fat_count,
                    });
                }
                None => 0,
            },
            FatVariant::Fat12 | FatVariant::Fat16 => {
                if volume.active_fat().is_some() {
                    return Err(FatTableError::InvalidActiveFat {
                        active_fat: volume.active_fat().unwrap_or(0),
                        fat_count,
                    });
                }

                0
            }
        };

        let fat_sectors = u64::from(volume.fat_size_sectors());
        let copy_offset = u64::from(selected_fat)
            .checked_mul(fat_sectors)
            .ok_or(FatTableError::ArithmeticOverflow)?;
        let fat_start_sector = volume
            .first_fat_sector()
            .checked_add(copy_offset)
            .ok_or(FatTableError::ArithmeticOverflow)?;
        let fat_end_sector = fat_start_sector
            .checked_add(fat_sectors)
            .ok_or(FatTableError::ArithmeticOverflow)?;

        if fat_end_sector > volume.total_sectors() {
            return Err(FatTableError::FatRegionExceedsVolume {
                first_sector: fat_start_sector,
                sectors: volume.fat_size_sectors(),
                total_sectors: volume.total_sectors(),
            });
        }

        let fat_size_bytes = fat_sectors
            .checked_mul(u64::from(volume.bytes_per_sector()))
            .ok_or(FatTableError::ArithmeticOverflow)?;
        let last_cluster_u64 = volume
            .cluster_count()
            .checked_add(1)
            .ok_or(FatTableError::ArithmeticOverflow)?;
        let last_cluster =
            u32::try_from(last_cluster_u64).map_err(|_| FatTableError::ArithmeticOverflow)?;

        if u64::from(last_cluster) >= volume.fat_entry_capacity() {
            return Err(FatTableError::InsufficientFatCapacity {
                required_entries: last_cluster_u64
                    .checked_add(1)
                    .ok_or(FatTableError::ArithmeticOverflow)?,
                capacity_entries: volume.fat_entry_capacity(),
            });
        }

        Ok(Self {
            view,
            volume,
            selected_fat,
            fat_start_sector,
            fat_size_bytes,
            last_cluster,
        })
    }

    /// Returns the validated volume metadata used by this table.
    pub const fn volume(&self) -> FatVolume {
        self.volume
    }

    /// Returns the selected FAT copy index.
    pub const fn selected_fat(&self) -> u8 {
        self.selected_fat
    }

    /// Returns the first partition-relative sector of the selected copy.
    pub const fn fat_start_sector(&self) -> u64 {
        self.fat_start_sector
    }

    /// Returns a validated data cluster.
    pub fn cluster(&self, number: u32) -> Result<Cluster, ClusterError> {
        if number < 2 {
            return Err(ClusterError::BelowDataRegion { number });
        }

        if number > self.last_cluster {
            return Err(ClusterError::AboveDataRegion {
                number,
                last: self.last_cluster,
            });
        }

        Ok(Cluster {
            number,
            last: self.last_cluster,
        })
    }

    /// Returns the FAT32 root-directory cluster when it is a valid data
    /// cluster. FAT12 and FAT16 have no root cluster.
    pub fn root_cluster(&self) -> Option<Cluster> {
        self.volume
            .root_cluster()
            .and_then(|number| self.cluster(number).ok())
    }

    /// Reads and decodes one data-cluster entry.
    ///
    /// The table checks that the cluster belongs to this volume, that the
    /// entry lies inside the selected FAT copy, and that every sector read
    /// stays in the partition. A FAT12 entry that crosses a sector boundary
    /// causes exactly two sector reads.
    pub fn read_entry(&mut self, cluster: Cluster) -> Result<FatEntry, FatEntryError<D::Error>> {
        if cluster.last != self.last_cluster {
            return Err(FatEntryError::WrongVolume {
                expected_last: self.last_cluster,
                cluster_last: cluster.last,
            });
        }

        self.read_entry_index(cluster.number)
    }

    /// Validates a cluster chain from `start` to its end-of-chain marker.
    ///
    /// The traversal may visit no more than the volume's data-cluster count.
    /// A self-reference, a multi-cluster cycle or a chain longer than that
    /// bound returns [`ChainError::TraversalLimit`]. A free, reserved, bad or
    /// out-of-range next entry returns its specific error. These errors do not
    /// return a [`ChainSummary`].
    pub fn validate_chain(&mut self, start: Cluster) -> Result<ChainSummary, ChainError<D::Error>> {
        if start.last != self.last_cluster {
            return Err(ChainError::Entry(FatEntryError::WrongVolume {
                expected_last: self.last_cluster,
                cluster_last: start.last,
            }));
        }

        let max_clusters = self.volume.cluster_count();
        let mut current = start;
        let mut length = 0u64;

        loop {
            if length >= max_clusters {
                return Err(ChainError::TraversalLimit { max_clusters });
            }

            let entry = self.read_entry(current).map_err(ChainError::Entry)?;
            length += 1;

            match entry.kind() {
                FatEntryKind::NextCluster => {
                    current = match entry.next_cluster() {
                        Some(next) => next,
                        None => {
                            return Err(ChainError::InvalidNextCluster {
                                cluster: current.number,
                                value: entry.value(),
                            });
                        }
                    };
                }
                FatEntryKind::EndOfChain => {
                    return Ok(ChainSummary {
                        start,
                        last: current,
                        length,
                    });
                }
                FatEntryKind::Free => {
                    return Err(ChainError::FreeCluster {
                        cluster: current.number,
                    });
                }
                FatEntryKind::Reserved => {
                    return Err(ChainError::ReservedCluster {
                        cluster: current.number,
                        value: entry.value(),
                    });
                }
                FatEntryKind::Bad => {
                    return Err(ChainError::BadCluster {
                        cluster: current.number,
                        value: entry.value(),
                    });
                }
                FatEntryKind::InvalidNextCluster => {
                    return Err(ChainError::InvalidNextCluster {
                        cluster: current.number,
                        value: entry.value(),
                    });
                }
            }
        }
    }

    pub(crate) fn read_cluster_sector(
        &mut self,
        cluster: Cluster,
        sector_index: u32,
        buffer: &mut [u8],
    ) -> Result<(), FileError<D::Error>> {
        let block_size = usize::from(self.volume.bytes_per_sector());
        if buffer.len() < block_size {
            return Err(FileError::ArithmeticOverflow);
        }
        let sectors_per_cluster = u64::from(self.volume.sectors_per_cluster());
        if u64::from(sector_index) >= sectors_per_cluster {
            return Err(FileError::ArithmeticOverflow);
        }
        let cluster_offset = u64::from(cluster.number() - 2)
            .checked_mul(sectors_per_cluster)
            .ok_or(FileError::ArithmeticOverflow)?;
        let first_sector = self
            .volume
            .first_data_sector()
            .checked_add(cluster_offset)
            .ok_or(FileError::ArithmeticOverflow)?;
        let end_sector = first_sector
            .checked_add(sectors_per_cluster)
            .ok_or(FileError::ArithmeticOverflow)?;
        let view_blocks = self.view.geometry().block_count();
        if end_sector > self.volume.total_sectors() || end_sector > view_blocks {
            return Err(FileError::RegionOutsideVolume {
                first_sector,
                sectors: sectors_per_cluster,
                total_sectors: self.volume.total_sectors(),
            });
        }
        let sector = first_sector
            .checked_add(u64::from(sector_index))
            .ok_or(FileError::ArithmeticOverflow)?;
        let mut reader = BlockReader::new(ViewDevice {
            view: &mut *self.view,
        });
        reader
            .read_blocks(sector, &mut buffer[..block_size])
            .map_err(|error| FileError::Read { sector, error })?;
        Ok(())
    }

    fn read_entry_index(&mut self, index: u32) -> Result<FatEntry, FatEntryError<D::Error>> {
        let (offset, size) = self.entry_location(index)?;
        let bytes = self.read_entry_bytes(index, offset, size)?;
        let (raw_value, value) = self.decode(index, &bytes);

        let (kind, next) = classify(self.volume.variant(), value, self.last_cluster);

        Ok(FatEntry {
            index,
            raw_value,
            value,
            kind,
            next,
        })
    }

    fn entry_location(&self, index: u32) -> Result<(u64, usize), FatEntryError<D::Error>> {
        let index_u64 = u64::from(index);
        let (offset, size) = match self.volume.variant() {
            FatVariant::Fat12 => (
                index_u64
                    .checked_add(index_u64 / 2)
                    .ok_or(FatEntryError::ArithmeticOverflow)?,
                2usize,
            ),
            FatVariant::Fat16 => (
                index_u64
                    .checked_mul(2)
                    .ok_or(FatEntryError::ArithmeticOverflow)?,
                2usize,
            ),
            FatVariant::Fat32 => (
                index_u64
                    .checked_mul(4)
                    .ok_or(FatEntryError::ArithmeticOverflow)?,
                4usize,
            ),
        };

        let end = offset
            .checked_add(size as u64)
            .ok_or(FatEntryError::ArithmeticOverflow)?;

        if index_u64 >= self.volume.fat_entry_capacity() || end > self.fat_size_bytes {
            return Err(FatEntryError::EntryOutsideFat {
                index,
                offset,
                size: size as u64,
                fat_bytes: self.fat_size_bytes,
            });
        }

        Ok((offset, size))
    }

    fn read_entry_bytes(
        &mut self,
        index: u32,
        offset: u64,
        size: usize,
    ) -> Result<[u8; 4], FatEntryError<D::Error>> {
        let block_size = u64::from(self.volume.bytes_per_sector());
        let block_size_usize = block_size as usize;
        let mut buffer = BlockBuffer([0u8; MAX_BLOCK_SIZE]);
        let mut bytes = [0u8; 4];
        let mut copied = 0usize;
        let mut sector = self
            .fat_start_sector
            .checked_add(offset / block_size)
            .ok_or(FatEntryError::ArithmeticOverflow)?;
        let fat_end_sector = self
            .fat_start_sector
            .checked_add(u64::from(self.volume.fat_size_sectors()))
            .ok_or(FatEntryError::ArithmeticOverflow)?;
        let fat_index = self.selected_fat;
        let mut reader = BlockReader::new(ViewDevice {
            view: &mut *self.view,
        });

        while copied < size {
            if sector >= fat_end_sector {
                return Err(FatEntryError::EntryOutsideFat {
                    index,
                    offset,
                    size: size as u64,
                    fat_bytes: self.fat_size_bytes,
                });
            }

            reader
                .read_blocks(sector, &mut buffer.0[..block_size_usize])
                .map_err(|error| FatEntryError::Read {
                    index,
                    fat_index,
                    sector,
                    error,
                })?;

            let start = if copied == 0 {
                (offset % block_size) as usize
            } else {
                0
            };
            let available = block_size_usize - start;
            let remaining = size - copied;
            let take = if available < remaining {
                available
            } else {
                remaining
            };

            bytes[copied..copied + take].copy_from_slice(&buffer.0[start..start + take]);
            copied += take;

            if copied < size {
                sector = sector
                    .checked_add(1)
                    .ok_or(FatEntryError::ArithmeticOverflow)?;
            }
        }

        Ok(bytes)
    }

    fn decode(&self, index: u32, bytes: &[u8; 4]) -> (u32, u32) {
        match self.volume.variant() {
            FatVariant::Fat12 => {
                let pair = u16::from_le_bytes([bytes[0], bytes[1]]);
                let value = if index & 1 == 0 {
                    u32::from(pair & 0x0fff)
                } else {
                    u32::from(pair >> 4)
                };

                (value, value)
            }
            FatVariant::Fat16 => {
                let value = u32::from(u16::from_le_bytes([bytes[0], bytes[1]]));
                (value, value)
            }
            FatVariant::Fat32 => {
                let raw = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                (raw, raw & 0x0fff_ffff)
            }
        }
    }
}

struct ViewDevice<'a, D: BlockDevice> {
    view: &'a mut PartitionView<D>,
}

impl<D: BlockDevice> BlockDevice for ViewDevice<'_, D> {
    type Error = PartitionReadError<D::Error>;

    fn geometry(&self) -> nova_storage::Geometry {
        self.view.geometry()
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        self.view.read_block(lba, buffer)
    }
}

#[repr(align(8))]
struct BlockBuffer([u8; MAX_BLOCK_SIZE]);

fn classify(variant: FatVariant, value: u32, last_cluster: u32) -> (FatEntryKind, Option<Cluster>) {
    match variant {
        FatVariant::Fat12 => {
            if value == 0 {
                (FatEntryKind::Free, None)
            } else if value == 1 || (0x0ff0..=0x0ff6).contains(&value) {
                (FatEntryKind::Reserved, None)
            } else if value == 0x0ff7 {
                (FatEntryKind::Bad, None)
            } else if (0x0ff8..=0x0fff).contains(&value) {
                (FatEntryKind::EndOfChain, None)
            } else if value <= last_cluster {
                (
                    FatEntryKind::NextCluster,
                    Some(Cluster {
                        number: value,
                        last: last_cluster,
                    }),
                )
            } else {
                (FatEntryKind::InvalidNextCluster, None)
            }
        }
        FatVariant::Fat16 => {
            if value == 0 {
                (FatEntryKind::Free, None)
            } else if value == 1 || (0xfff0..=0xfff6).contains(&value) {
                (FatEntryKind::Reserved, None)
            } else if value == 0xfff7 {
                (FatEntryKind::Bad, None)
            } else if (0xfff8..=0xffff).contains(&value) {
                (FatEntryKind::EndOfChain, None)
            } else if value <= last_cluster {
                (
                    FatEntryKind::NextCluster,
                    Some(Cluster {
                        number: value,
                        last: last_cluster,
                    }),
                )
            } else {
                (FatEntryKind::InvalidNextCluster, None)
            }
        }
        FatVariant::Fat32 => {
            if value == 0 {
                (FatEntryKind::Free, None)
            } else if value == 1 || (0x0fff_fff0..=0x0fff_fff6).contains(&value) {
                (FatEntryKind::Reserved, None)
            } else if value == 0x0fff_fff7 {
                (FatEntryKind::Bad, None)
            } else if (0x0fff_fff8..=0x0fff_ffff).contains(&value) {
                (FatEntryKind::EndOfChain, None)
            } else if value <= last_cluster {
                (
                    FatEntryKind::NextCluster,
                    Some(Cluster {
                        number: value,
                        last: last_cluster,
                    }),
                )
            } else {
                (FatEntryKind::InvalidNextCluster, None)
            }
        }
    }
}

#[cfg(test)]
mod tests;
