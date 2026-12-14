//! Read-only FAT12, FAT16 and FAT32 directory enumeration.
//!
//! This module builds on [`FatTable`]. The root directory is the fixed region
//! for FAT12 and FAT16, and the validated root cluster chain for FAT32. A
//! subdirectory is a cluster chain reached through a caller-provided
//! [`Cluster`].
//!
//! Enumeration reads only directory data and the selected FAT copy. It stops
//! at the first end-of-directory marker (`0x00`) and skips deleted entries,
//! long-filename slots and volume-label entries. Short 8.3 directory entries
//! are returned through a callback; long filenames are not reconstructed.
//! Every fixed-root slot and cluster-chain directory is bounded by its
//! validated metadata and the partition view. No entry data, file content,
//! write path, allocation or `unsafe` code is present.

use nova_storage::fat::FatVariant;
use nova_storage::{BlockDevice, BlockReader, MAX_BLOCK_SIZE};

use super::{
    BlockBuffer, ChainError, Cluster, FatEntryKind, FatTable, FatTableReadError, ViewDevice,
};

/// Attribute bit: read-only.
pub const ATTR_READ_ONLY: u8 = 0x01;

/// Attribute bit: hidden.
pub const ATTR_HIDDEN: u8 = 0x02;

/// Attribute bit: system.
pub const ATTR_SYSTEM: u8 = 0x04;

/// Attribute bit: volume label.
pub const ATTR_VOLUME_ID: u8 = 0x08;

/// Attribute bit: directory.
pub const ATTR_DIRECTORY: u8 = 0x10;

/// Attribute bit: archive.
pub const ATTR_ARCHIVE: u8 = 0x20;

/// Attribute mask for a long-filename slot.
const ATTR_LONG_NAME: u8 = 0x0f;

/// Attribute mask that identifies long-filename slots.
const ATTR_LONG_NAME_MASK: u8 = 0x3f;

/// Reserved attribute bits that must be zero.
const ATTR_RESERVED: u8 = 0xc0;

/// Size of one directory slot in bytes.
const DIRECTORY_ENTRY_BYTES: usize = 32;

/// A short 8.3 FAT directory name.
///
/// The eleven bytes are kept in on-disk order: eight base bytes followed by
/// three extension bytes, padded with spaces. The first byte escape `0x05` is
/// resolved to `0xE5` when the name is parsed, so [`Self::raw`] always returns
/// the effective name bytes. Names are OEM bytes and are not decoded here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShortName {
    bytes: [u8; 11],
}

impl ShortName {
    /// Returns all eleven stored name bytes.
    pub const fn raw(&self) -> &[u8; 11] {
        &self.bytes
    }

    /// Returns the base name without trailing padding spaces.
    pub fn base(&self) -> &[u8] {
        trim_trailing_spaces(&self.bytes[..8])
    }

    /// Returns the extension without trailing padding spaces.
    pub fn extension(&self) -> &[u8] {
        trim_trailing_spaces(&self.bytes[8..11])
    }
}

/// One short directory entry.
///
/// Deleted, long-filename and volume-label slots are not reported, so every
/// value has a short 8.3 name and a validated first cluster or no cluster.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectoryEntry {
    name: ShortName,
    attributes: u8,
    first_cluster: Option<Cluster>,
    file_size: u32,
}

impl DirectoryEntry {
    /// Returns the short 8.3 name.
    pub const fn name(&self) -> &ShortName {
        &self.name
    }

    /// Returns the complete attribute byte.
    pub const fn attributes(&self) -> u8 {
        self.attributes
    }

    /// Returns true when the read-only attribute is set.
    pub const fn is_read_only(&self) -> bool {
        self.attributes & ATTR_READ_ONLY != 0
    }

    /// Returns true when the hidden attribute is set.
    pub const fn is_hidden(&self) -> bool {
        self.attributes & ATTR_HIDDEN != 0
    }

    /// Returns true when the system attribute is set.
    pub const fn is_system(&self) -> bool {
        self.attributes & ATTR_SYSTEM != 0
    }

    /// Returns true when the directory attribute is set.
    pub const fn is_directory(&self) -> bool {
        self.attributes & ATTR_DIRECTORY != 0
    }

    /// Returns true when the archive attribute is set.
    pub const fn is_archive(&self) -> bool {
        self.attributes & ATTR_ARCHIVE != 0
    }

    /// Returns the validated first data cluster, or `None` when the entry
    /// stores cluster zero.
    ///
    /// Cluster zero is used by empty files and by parent-directory entries
    /// that refer to a root directory. Entry dot names are reported unchanged.
    pub const fn first_cluster(&self) -> Option<Cluster> {
        self.first_cluster
    }

    /// Returns the stored first-cluster number, or zero when there is none.
    pub const fn first_cluster_number(&self) -> u32 {
        match self.first_cluster {
            Some(cluster) => cluster.number(),
            None => 0,
        }
    }

    /// Returns the stored file size in bytes. It is zero for directories.
    pub const fn file_size(&self) -> u32 {
        self.file_size
    }
}

/// Summary of one complete directory enumeration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectorySummary {
    entries: u64,
    skipped: u64,
    clusters: u64,
    terminator_found: bool,
}

impl DirectorySummary {
    const fn new() -> Self {
        Self {
            entries: 0,
            skipped: 0,
            clusters: 0,
            terminator_found: false,
        }
    }

    /// Returns the number of reported short entries.
    pub const fn entries(&self) -> u64 {
        self.entries
    }

    /// Returns the number of skipped deleted, long-filename or volume-label
    /// slots.
    pub const fn skipped(&self) -> u64 {
        self.skipped
    }

    /// Returns the number of directory clusters whose data was read.
    ///
    /// A fixed FAT12 or FAT16 root reports zero. A cluster-chain directory
    /// stops counting when the end-of-directory marker is found, even if its
    /// chain has more clusters.
    pub const fn clusters(&self) -> u64 {
        self.clusters
    }

    /// Returns true when a `0x00` end-of-directory marker was found.
    pub const fn terminator_found(&self) -> bool {
        self.terminator_found
    }
}

/// Reason one short directory entry is malformed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DirectoryEntryError {
    /// Reserved attribute bits 6 or 7 are set.
    InvalidAttributes {
        /// The attribute byte found in the slot.
        attributes: u8,
    },
    /// A non-zero first cluster is outside the validated data-cluster range.
    InvalidFirstCluster {
        /// The decoded 32-bit cluster field.
        value: u32,
        /// The last valid cluster of the volume.
        last: u32,
    },
    /// A directory entry has a non-zero file size.
    NonZeroDirectorySize {
        /// The file size found in the slot.
        size: u32,
    },
    /// A file entry has a non-zero size but stores cluster zero.
    FileSizeWithoutCluster {
        /// The file size found in the slot.
        size: u32,
    },
}

impl DirectoryEntryError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidAttributes { .. } => "the directory entry has reserved attribute bits set",
            Self::InvalidFirstCluster { .. } => {
                "the directory entry first cluster is outside the data region"
            }
            Self::NonZeroDirectorySize { .. } => "a directory entry has a non-zero file size",
            Self::FileSizeWithoutCluster { .. } => {
                "a file entry has a non-zero size but no first cluster"
            }
        }
    }
}

/// Reasons directory enumeration fails.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DirectoryError<E> {
    /// The directory start cluster belongs to a different validated volume.
    WrongVolume {
        /// Last valid cluster of this table.
        expected_last: u32,
        /// Last valid cluster recorded in the cluster value.
        cluster_last: u32,
    },
    /// The validated volume has no root directory for its variant.
    RootUnavailable {
        /// The volume variant.
        variant: FatVariant,
    },
    /// A fixed-root or cluster-data region extends beyond the volume or view.
    RegionOutsideVolume {
        /// First partition-relative sector of the region.
        first_sector: u64,
        /// Region size in sectors.
        sectors: u64,
        /// Declared volume size in sectors.
        total_sectors: u64,
    },
    /// The directory cluster chain is invalid.
    Chain(ChainError<E>),
    /// The chain ended before the validated length during the data pass.
    ChainLengthMismatch {
        /// Chain length validated before reading data.
        expected: u64,
        /// Clusters visited before the chain ended.
        visited: u64,
    },
    /// A directory data sector could not be read.
    Read {
        /// Partition-relative sector requested.
        sector: u64,
        /// Reader and partition error with both LBAs.
        error: FatTableReadError<E>,
    },
    /// One directory slot is malformed.
    Entry {
        /// Zero-based slot index across the directory.
        entry: u64,
        /// The entry error.
        error: DirectoryEntryError,
    },
    /// A checked directory offset or sector calculation overflowed.
    ArithmeticOverflow,
}

impl<E> DirectoryError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::WrongVolume { .. } => "the directory cluster belongs to a different FAT volume",
            Self::RootUnavailable { .. } => "the validated volume has no root directory",
            Self::RegionOutsideVolume { .. } => "a directory region extends beyond the volume",
            Self::Chain(_) => "the directory cluster chain is invalid",
            Self::ChainLengthMismatch { .. } => {
                "the directory chain ended before its validated length"
            }
            Self::Read { .. } => "a directory sector could not be read",
            Self::Entry { .. } => "a directory entry is malformed",
            Self::ArithmeticOverflow => "a directory offset calculation overflowed",
        }
    }
}

enum SlotOutcome {
    Continue,
    Stop,
}

impl<'a, D: BlockDevice> FatTable<'a, D> {
    /// Enumerates the root directory of the validated volume.
    ///
    /// FAT12 and FAT16 use the fixed root region from the validated boot
    /// sector. FAT32 uses the validated root cluster chain. The visitor sees
    /// each valid short entry in directory order; deleted, long-filename and
    /// volume-label slots are skipped. Enumeration stops at the first `0x00`
    /// slot.
    ///
    /// The selected FAT copy is the same copy used by this table. No other
    /// FAT copy is read, and no write path exists.
    pub fn enumerate_root_directory<F>(
        &mut self,
        visitor: F,
    ) -> Result<DirectorySummary, DirectoryError<D::Error>>
    where
        F: FnMut(&DirectoryEntry),
    {
        let mut visitor = visitor;

        match self.volume.variant() {
            FatVariant::Fat32 => {
                let root = self.root_cluster().ok_or(DirectoryError::RootUnavailable {
                    variant: FatVariant::Fat32,
                })?;
                self.enumerate_chain(root, &mut visitor)
            }
            variant => {
                let first_sector = self
                    .volume
                    .first_root_dir_sector()
                    .ok_or(DirectoryError::RootUnavailable { variant })?;
                let sectors = self.volume.root_dir_sectors();
                let entries = u64::from(self.volume.root_entry_count());

                if sectors == 0 || entries == 0 {
                    return Err(DirectoryError::RootUnavailable { variant });
                }

                self.enumerate_fixed(first_sector, sectors, entries, &mut visitor)
            }
        }
    }

    /// Enumerates a directory stored in the cluster chain that starts at
    /// `start`.
    ///
    /// The cluster must belong to this table's validated volume. The complete
    /// chain is validated before any directory data is read, so a free,
    /// reserved, bad, out-of-range or cyclic chain fails with a
    /// [`ChainError`] wrapped in [`DirectoryError::Chain`]. Entries are read
    /// from the selected FAT copy and the bounded partition view only.
    pub fn enumerate_cluster_directory<F>(
        &mut self,
        start: Cluster,
        visitor: F,
    ) -> Result<DirectorySummary, DirectoryError<D::Error>>
    where
        F: FnMut(&DirectoryEntry),
    {
        let mut visitor = visitor;

        if start.last != self.last_cluster {
            return Err(DirectoryError::WrongVolume {
                expected_last: self.last_cluster,
                cluster_last: start.last,
            });
        }

        self.enumerate_chain(start, &mut visitor)
    }

    fn enumerate_fixed<F>(
        &mut self,
        first_sector: u64,
        sectors: u64,
        entries: u64,
        visitor: &mut F,
    ) -> Result<DirectorySummary, DirectoryError<D::Error>>
    where
        F: FnMut(&DirectoryEntry),
    {
        let block_size = self.volume.bytes_per_sector() as usize;
        let end_sector = first_sector
            .checked_add(sectors)
            .ok_or(DirectoryError::ArithmeticOverflow)?;
        let view_blocks = self.view.geometry().block_count();

        if end_sector > self.volume.total_sectors() || end_sector > view_blocks {
            return Err(DirectoryError::RegionOutsideVolume {
                first_sector,
                sectors,
                total_sectors: self.volume.total_sectors(),
            });
        }

        let slots_per_sector = block_size / DIRECTORY_ENTRY_BYTES;
        let mut summary = DirectorySummary::new();
        let mut entry_index = 0u64;
        let mut buffer = BlockBuffer([0u8; MAX_BLOCK_SIZE]);

        for sector_offset in 0..sectors {
            let sector = first_sector
                .checked_add(sector_offset)
                .ok_or(DirectoryError::ArithmeticOverflow)?;
            self.read_directory_sector(sector, &mut buffer.0[..block_size])?;

            for slot in 0..slots_per_sector {
                if entry_index >= entries {
                    return Ok(summary);
                }

                let start = slot * DIRECTORY_ENTRY_BYTES;
                let bytes = &buffer.0[start..start + DIRECTORY_ENTRY_BYTES];

                match process_slot::<D::Error>(
                    bytes,
                    self.last_cluster,
                    entry_index,
                    &mut summary,
                    visitor,
                )? {
                    SlotOutcome::Continue => entry_index += 1,
                    SlotOutcome::Stop => {
                        summary.terminator_found = true;
                        return Ok(summary);
                    }
                }
            }
        }

        Ok(summary)
    }

    fn enumerate_chain<F>(
        &mut self,
        start: Cluster,
        visitor: &mut F,
    ) -> Result<DirectorySummary, DirectoryError<D::Error>>
    where
        F: FnMut(&DirectoryEntry),
    {
        let chain = self.validate_chain(start).map_err(DirectoryError::Chain)?;
        let expected_clusters = chain.length();
        let block_size = self.volume.bytes_per_sector() as usize;
        let sectors_per_cluster = u64::from(self.volume.sectors_per_cluster());
        let slots_per_sector = block_size / DIRECTORY_ENTRY_BYTES;
        let view_blocks = self.view.geometry().block_count();
        let mut summary = DirectorySummary::new();
        let mut entry_index = 0u64;
        let mut clusters_visited = 0u64;
        let mut current = start;
        let mut buffer = BlockBuffer([0u8; MAX_BLOCK_SIZE]);

        loop {
            if clusters_visited >= expected_clusters {
                return Err(DirectoryError::ChainLengthMismatch {
                    expected: expected_clusters,
                    visited: clusters_visited,
                });
            }

            let cluster_offset = u64::from(current.number() - 2)
                .checked_mul(sectors_per_cluster)
                .ok_or(DirectoryError::ArithmeticOverflow)?;
            let first_sector = self
                .volume
                .first_data_sector()
                .checked_add(cluster_offset)
                .ok_or(DirectoryError::ArithmeticOverflow)?;
            let end_sector = first_sector
                .checked_add(sectors_per_cluster)
                .ok_or(DirectoryError::ArithmeticOverflow)?;

            if end_sector > self.volume.total_sectors() || end_sector > view_blocks {
                return Err(DirectoryError::RegionOutsideVolume {
                    first_sector,
                    sectors: sectors_per_cluster,
                    total_sectors: self.volume.total_sectors(),
                });
            }

            summary.clusters += 1;
            clusters_visited += 1;

            for sector_offset in 0..sectors_per_cluster {
                let sector = first_sector
                    .checked_add(sector_offset)
                    .ok_or(DirectoryError::ArithmeticOverflow)?;
                self.read_directory_sector(sector, &mut buffer.0[..block_size])?;

                for slot in 0..slots_per_sector {
                    let start = slot * DIRECTORY_ENTRY_BYTES;
                    let bytes = &buffer.0[start..start + DIRECTORY_ENTRY_BYTES];

                    match process_slot::<D::Error>(
                        bytes,
                        self.last_cluster,
                        entry_index,
                        &mut summary,
                        visitor,
                    )? {
                        SlotOutcome::Continue => entry_index += 1,
                        SlotOutcome::Stop => {
                            summary.terminator_found = true;
                            return Ok(summary);
                        }
                    }
                }
            }

            if clusters_visited == expected_clusters {
                return Ok(summary);
            }

            let entry = self
                .read_entry(current)
                .map_err(|error| DirectoryError::Chain(ChainError::Entry(error)))?;
            let next = match entry.kind() {
                FatEntryKind::NextCluster => entry.next_cluster(),
                _ => None,
            };

            current = match next {
                Some(cluster) if cluster.last == self.last_cluster => cluster,
                _ => {
                    return Err(DirectoryError::ChainLengthMismatch {
                        expected: expected_clusters,
                        visited: clusters_visited,
                    });
                }
            };
        }
    }

    fn read_directory_sector(
        &mut self,
        sector: u64,
        buffer: &mut [u8],
    ) -> Result<(), DirectoryError<D::Error>> {
        let mut reader = BlockReader::new(ViewDevice {
            view: &mut *self.view,
        });

        reader
            .read_blocks(sector, buffer)
            .map_err(|error| DirectoryError::Read { sector, error })
    }
}

fn process_slot<E>(
    bytes: &[u8],
    last_cluster: u32,
    entry_index: u64,
    summary: &mut DirectorySummary,
    visitor: &mut impl FnMut(&DirectoryEntry),
) -> Result<SlotOutcome, DirectoryError<E>> {
    let first_byte = bytes[0];

    if first_byte == 0x00 {
        return Ok(SlotOutcome::Stop);
    }

    if first_byte == 0xe5 {
        summary.skipped += 1;
        return Ok(SlotOutcome::Continue);
    }

    let attributes = bytes[11];

    if attributes & ATTR_LONG_NAME_MASK == ATTR_LONG_NAME || attributes & ATTR_VOLUME_ID != 0 {
        summary.skipped += 1;
        return Ok(SlotOutcome::Continue);
    }

    if attributes & ATTR_RESERVED != 0 {
        return Err(DirectoryError::Entry {
            entry: entry_index,
            error: DirectoryEntryError::InvalidAttributes { attributes },
        });
    }

    let mut name_bytes = [0u8; 11];
    name_bytes.copy_from_slice(&bytes[..11]);

    if name_bytes[0] == 0x05 {
        name_bytes[0] = 0xe5;
    }

    let high = u32::from(u16::from_le_bytes([bytes[20], bytes[21]]));
    let low = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]));
    let cluster_number = (high << 16) | low;
    let first_cluster = if cluster_number == 0 {
        None
    } else if cluster_number < 2 || cluster_number > last_cluster {
        return Err(DirectoryError::Entry {
            entry: entry_index,
            error: DirectoryEntryError::InvalidFirstCluster {
                value: cluster_number,
                last: last_cluster,
            },
        });
    } else {
        Some(Cluster {
            number: cluster_number,
            last: last_cluster,
        })
    };

    let file_size = u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);

    if attributes & ATTR_DIRECTORY != 0 && file_size != 0 {
        return Err(DirectoryError::Entry {
            entry: entry_index,
            error: DirectoryEntryError::NonZeroDirectorySize { size: file_size },
        });
    }

    if file_size != 0 && first_cluster.is_none() {
        return Err(DirectoryError::Entry {
            entry: entry_index,
            error: DirectoryEntryError::FileSizeWithoutCluster { size: file_size },
        });
    }

    let entry = DirectoryEntry {
        name: ShortName { bytes: name_bytes },
        attributes,
        first_cluster,
        file_size,
    };

    summary.entries += 1;
    visitor(&entry);

    Ok(SlotOutcome::Continue)
}

fn trim_trailing_spaces(bytes: &[u8]) -> &[u8] {
    let mut end = bytes.len();

    while end > 0 && bytes[end - 1] == b' ' {
        end -= 1;
    }

    &bytes[..end]
}
