//! Bounded exFAT reader and writer (FS-2 first stage).
//!
//! The implementation is `no_std`, allocation-free and operates over one
//! [`WritableBlockDevice`] whose logical block size equals the exFAT sector
//! size (512 through 4096 bytes). It validates both boot regions and their
//! checksums, the FAT, the allocation bitmap entry, the up-case table entry
//! and the root directory entry sets before any access.
//!
//! Bounded scope of this stage:
//!
//! - one FAT, revision 1.00, clean volume (dirty or media-failure flags are
//!   refused), cluster size at most 4 KiB and at most 65,536 clusters;
//! - root directory only, at most 128 directory slots;
//! - ASCII file names of 1 through 64 bytes stored as UTF-16; non-ASCII names
//!   are structurally validated but not addressable by name;
//! - reading files with a FAT chain or contiguous (`NoFatChain`) clusters;
//! - creating a new file whose data is at most 64 KiB and fits one contiguous
//!   free cluster run, without an overwrite, append, truncate, delete, rename,
//!   subdirectory or format operation.
//!
//! Creation writes and flushes the file data first, then the allocation bitmap,
//! then the directory entry set (secondary entries before the primary file
//! entry), then flushes again. A failure before the directory flush never
//! publishes a directory entry; leaked allocated clusters are left for a
//! checker to reclaim. This stage is not a journaled or crash-consistent
//! filesystem and makes no fsck or power-loss claim.
//!
//! Name hashes use the standard upper-case mapping for ASCII code units. The
//! up-case table entry is validated for presence and chain length, but the
//! table contents are not compared with the verified table checksum here.

use nova_storage::exfat::{
    ExfatBootError, ExfatGeometry, boot_checksum_update, checksum_sector_matches, parse_boot_sector,
};
use nova_storage::{MAX_BLOCK_SIZE, WritableBlockDevice};

/// Largest sector size supported by the bounded reader/writer.
const MAX_SECTOR_BYTES: usize = MAX_BLOCK_SIZE;
/// Largest cluster size supported by the bounded reader/writer.
pub const MAX_CLUSTER_BYTES: u64 = 4096;
/// Largest cluster count supported by the bounded reader/writer.
pub const MAX_CLUSTER_COUNT: u32 = 65_536;
/// Largest root-directory entry capacity accepted.
pub const MAX_ROOT_ENTRIES: usize = 128;
/// Largest root-directory chain length accepted.
const MAX_ROOT_CLUSTERS: usize = 16;
/// Largest ASCII file name in bytes.
pub const MAX_NAME_BYTES: usize = 64;
/// Largest file size created by this bounded writer.
pub const MAX_FILE_BYTES: usize = 65_536;
/// Largest directory entry set: 1 primary + 18 secondaries.
const MAX_SET_SLOTS: usize = 19;
/// exFAT in-use end-of-chain FAT marker.
const FAT_EOC: u32 = 0xffff_ffff;
/// exFAT bad-cluster FAT marker.
const FAT_BAD: u32 = 0xffff_fff7;
const ENTRY_END: u8 = 0x00;
const ENTRY_BITMAP: u8 = 0x81;
const ENTRY_UPCASE: u8 = 0x82;
const ENTRY_LABEL: u8 = 0x83;
const ENTRY_FILE: u8 = 0x85;
const ENTRY_STREAM: u8 = 0xc0;
const ENTRY_NAME: u8 = 0xc1;
const ENTRY_DELETED_FILE: u8 = 0x05;
const ENTRY_DELETED_STREAM: u8 = 0x40;
const ENTRY_DELETED_NAME: u8 = 0x41;
const STREAM_ALLOCATION_POSSIBLE: u8 = 0x01;
const STREAM_NO_FAT_CHAIN: u8 = 0x02;
const ATTRIBUTE_DIRECTORY: u16 = 0x10;
const ATTRIBUTE_ARCHIVE: u16 = 0x20;
/// Fixed 2026-01-01 00:00:00 timestamp; this bounded stage has no clock input.
const DEFAULT_TIMESTAMP: u32 = ((2026 - 1980) << 25) | (1 << 21) | (1 << 16);

/// Error returned by bounded exFAT operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExfatFsError<E> {
    /// Transport failure at one logical block.
    Device {
        /// Partition-relative logical block.
        lba: u64,
        /// Transport error.
        error: E,
    },
    /// Device flush failed.
    Flush {
        /// Transport error.
        error: E,
    },
    /// Boot-sector fields are invalid.
    Boot {
        /// Specific boot failure.
        error: ExfatBootError,
    },
    /// The main boot-region checksum sector does not match.
    MainBootChecksum,
    /// The backup boot-sector fields are invalid.
    BackupBoot {
        /// Specific boot failure.
        error: ExfatBootError,
    },
    /// The backup boot-region checksum sector does not match.
    BackupBootChecksum,
    /// The backup boot region describes a different volume.
    BackupMismatch,
    /// The volume uses a feature outside this bounded stage.
    UnsupportedFeature,
    /// The volume is marked dirty.
    VolumeDirty,
    /// The volume is marked with a media failure.
    MediaFailure,
    /// The cluster size is above [`MAX_CLUSTER_BYTES`].
    UnsupportedClusterSize {
        /// Cluster size in bytes.
        bytes: u64,
    },
    /// The cluster count is above [`MAX_CLUSTER_COUNT`].
    VolumeTooLarge {
        /// Cluster count from the boot sector.
        clusters: u32,
    },
    /// The root directory exceeds the bounded slot or chain limit.
    UnsupportedRootDirectory,
    /// On-disk metadata is malformed or inconsistent.
    Corrupt,
    /// A FAT chain is invalid, cyclic or too short.
    CorruptChain,
    /// The root directory has no allocation bitmap entry.
    MissingAllocationBitmap,
    /// The root directory has no up-case table entry.
    MissingUpcaseTable,
    /// The name is not a valid bounded ASCII name.
    InvalidName,
    /// The name is longer than [`MAX_NAME_BYTES`].
    NameTooLong,
    /// The data is larger than [`MAX_FILE_BYTES`].
    FileTooLarge,
    /// The path was not found.
    NotFound,
    /// The target already exists.
    AlreadyExists,
    /// The target is a directory.
    IsDirectory,
    /// No root-directory slot run is free.
    DirectoryFull,
    /// The volume has no free cluster.
    NoSpace,
    /// No contiguous free cluster run is large enough.
    NoContiguousSpace,
    /// The output buffer is too small.
    BufferTooSmall,
    /// A file uses a feature outside this bounded stage (for example sparse
    /// data or a file smaller than its allocation).
    Unsupported {
        /// Short reason.
        reason: &'static str,
    },
}

#[repr(align(8))]
struct AlignedBlock([u8; MAX_BLOCK_SIZE]);

/// Bounded root-directory entry returned by [`ExfatVolume::list_root`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExfatRootEntry {
    /// ASCII name bytes when `ascii_name` is true.
    pub name: [u8; MAX_NAME_BYTES],
    /// Number of ASCII name bytes.
    pub name_len: u8,
    /// File size in bytes.
    pub size: u64,
    /// True when the entry has the directory attribute.
    pub is_directory: bool,
    /// True when the whole name is ASCII and fits the bounded name field.
    pub ascii_name: bool,
}

/// Bounded file metadata returned by [`ExfatVolume::lookup_root`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExfatFileInfo {
    /// ASCII name bytes when `ascii_name` is true.
    pub name: [u8; MAX_NAME_BYTES],
    /// Number of ASCII name bytes.
    pub name_len: u8,
    /// True when the name is ASCII and fits the bounded name field.
    pub ascii_name: bool,
    /// File or directory attributes.
    pub attributes: u16,
    /// True when the directory attribute is set.
    pub is_directory: bool,
    /// Data length in bytes.
    pub size: u64,
    /// Valid data length in bytes.
    pub valid_data_length: u64,
    /// First cluster, or zero for an empty file.
    pub first_cluster: u32,
    /// True when the stream uses contiguous (`NoFatChain`) clusters.
    pub no_fat_chain: bool,
    /// Root-directory slot index of the primary entry.
    pub entry_slot: usize,
    /// Entry-set size in directory slots.
    pub entry_count: u8,
}

impl ExfatFileInfo {
    const EMPTY: Self = Self {
        name: [0u8; MAX_NAME_BYTES],
        name_len: 0,
        ascii_name: false,
        attributes: 0,
        is_directory: false,
        size: 0,
        valid_data_length: 0,
        first_cluster: 0,
        no_fat_chain: false,
        entry_slot: 0,
        entry_count: 0,
    };
}

/// Mounted bounded exFAT volume.
pub struct ExfatVolume<D: WritableBlockDevice> {
    device: D,
    geometry: ExfatGeometry,
    block_size: usize,
    cluster_bytes: u64,
    sectors_per_cluster: u64,
    slots_per_cluster: usize,
    root_chain: [u32; MAX_ROOT_CLUSTERS],
    root_chain_len: usize,
    root_capacity: usize,
    bitmap_first_cluster: u32,
    bitmap_length: u64,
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

fn ascii_fold(byte: u8) -> u8 {
    if byte.is_ascii_lowercase() {
        byte - 32
    } else {
        byte
    }
}

fn exfat_hash_unit(mut hash: u16, unit: u16) -> u16 {
    for byte in [unit as u8, (unit >> 8) as u8] {
        let carry = if hash & 1 != 0 { 0x8000 } else { 0 };
        hash = (hash >> 1)
            .wrapping_add(carry)
            .wrapping_add(u16::from(byte));
    }
    hash
}

fn ascii_name_hash(name: &[u8]) -> u16 {
    let mut hash = 0u16;
    for &byte in name {
        hash = exfat_hash_unit(hash, u16::from(ascii_fold(byte)));
    }
    hash
}

fn entry_set_checksum(bytes: &[u8]) -> u16 {
    let mut checksum = 0u16;
    for (index, &byte) in bytes.iter().enumerate() {
        if index == 2 || index == 3 {
            continue;
        }
        let carry = if checksum & 1 != 0 { 0x8000 } else { 0 };
        checksum = (checksum >> 1)
            .wrapping_add(carry)
            .wrapping_add(u16::from(byte));
    }
    checksum
}

fn geometry_identity_matches(main: &ExfatGeometry, backup: &ExfatGeometry) -> bool {
    main.bytes_per_sector() == backup.bytes_per_sector()
        && main.sectors_per_cluster() == backup.sectors_per_cluster()
        && main.cluster_size_bytes() == backup.cluster_size_bytes()
        && main.volume_length() == backup.volume_length()
        && main.fat_offset() == backup.fat_offset()
        && main.fat_length() == backup.fat_length()
        && main.fat_count() == backup.fat_count()
        && main.cluster_heap_offset() == backup.cluster_heap_offset()
        && main.cluster_count() == backup.cluster_count()
        && main.root_cluster() == backup.root_cluster()
        && main.volume_serial() == backup.volume_serial()
}

fn validate_name<E>(name: &str) -> Result<(), ExfatFsError<E>> {
    let bytes = name.as_bytes();
    if bytes.is_empty() {
        return Err(ExfatFsError::InvalidName);
    }
    if bytes.len() > MAX_NAME_BYTES {
        return Err(ExfatFsError::NameTooLong);
    }
    if bytes.iter().any(|&byte| {
        !(0x20..0x7f).contains(&byte)
            || matches!(
                byte,
                b'/' | b'\\' | b':' | b'*' | b'?' | b'"' | b'<' | b'>' | b'|'
            )
    }) {
        return Err(ExfatFsError::InvalidName);
    }
    if matches!(bytes.last(), Some(b'.') | Some(b' ')) {
        return Err(ExfatFsError::InvalidName);
    }
    Ok(())
}

impl<D: WritableBlockDevice> ExfatVolume<D> {
    fn device_error(lba: u64, error: D::Error) -> ExfatFsError<D::Error> {
        ExfatFsError::Device { lba, error }
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), ExfatFsError<D::Error>> {
        self.device
            .read_block(lba, buffer)
            .map_err(|error| Self::device_error(lba, error))
    }

    fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), ExfatFsError<D::Error>> {
        self.device
            .write_block(lba, buffer)
            .map_err(|error| Self::device_error(lba, error))
    }

    fn flush_device(&mut self) -> Result<(), ExfatFsError<D::Error>> {
        self.device
            .flush()
            .map_err(|error| ExfatFsError::Flush { error })
    }

    /// Mounts one bounded exFAT volume after validating both boot regions,
    /// checksums, root directory chain and root metadata entries.
    pub fn mount(mut device: D) -> Result<Self, ExfatFsError<D::Error>> {
        let device_geometry = device.geometry();
        let block_size = device_geometry.block_size();
        let block_count = device_geometry.block_count();
        if !(512..=MAX_SECTOR_BYTES).contains(&block_size) || !block_size.is_power_of_two() {
            return Err(ExfatFsError::UnsupportedFeature);
        }
        let mut block = AlignedBlock([0u8; MAX_BLOCK_SIZE]);

        // Main boot region: sectors 0..=11.
        let mut checksum = 0u32;
        let mut main_geometry = None;
        for sector in 0..11u64 {
            device
                .read_block(sector, &mut block.0[..block_size])
                .map_err(|error| Self::device_error(sector, error))?;
            if sector == 0 {
                main_geometry = Some(
                    parse_boot_sector(&block.0[..block_size], block_size, block_count)
                        .map_err(|error| ExfatFsError::Boot { error })?,
                );
            }
            checksum = boot_checksum_update(checksum, sector, &block.0[..block_size]);
        }
        device
            .read_block(11, &mut block.0[..block_size])
            .map_err(|error| Self::device_error(11, error))?;
        if !checksum_sector_matches(&block.0[..block_size], checksum) {
            return Err(ExfatFsError::MainBootChecksum);
        }
        let geometry = main_geometry.ok_or(ExfatFsError::Corrupt)?;

        // Backup boot region: sectors 12..=23.
        let mut backup_checksum = 0u32;
        let mut backup_geometry = None;
        for sector in 0..11u64 {
            let lba = 12 + sector;
            device
                .read_block(lba, &mut block.0[..block_size])
                .map_err(|error| Self::device_error(lba, error))?;
            if sector == 0 {
                backup_geometry = Some(
                    parse_boot_sector(&block.0[..block_size], block_size, block_count)
                        .map_err(|error| ExfatFsError::BackupBoot { error })?,
                );
            }
            backup_checksum = boot_checksum_update(backup_checksum, sector, &block.0[..block_size]);
        }
        device
            .read_block(23, &mut block.0[..block_size])
            .map_err(|error| Self::device_error(23, error))?;
        if !checksum_sector_matches(&block.0[..block_size], backup_checksum) {
            return Err(ExfatFsError::BackupBootChecksum);
        }
        let backup_geometry = backup_geometry.ok_or(ExfatFsError::Corrupt)?;
        if !geometry_identity_matches(&geometry, &backup_geometry) {
            return Err(ExfatFsError::BackupMismatch);
        }

        if geometry.fat_count() != 1 {
            return Err(ExfatFsError::UnsupportedFeature);
        }
        if geometry.is_dirty() {
            return Err(ExfatFsError::VolumeDirty);
        }
        if geometry.has_media_failure() {
            return Err(ExfatFsError::MediaFailure);
        }
        if geometry.cluster_size_bytes() > MAX_CLUSTER_BYTES {
            return Err(ExfatFsError::UnsupportedClusterSize {
                bytes: geometry.cluster_size_bytes(),
            });
        }
        if geometry.cluster_count() > MAX_CLUSTER_COUNT {
            return Err(ExfatFsError::VolumeTooLarge {
                clusters: geometry.cluster_count(),
            });
        }

        let cluster_bytes = geometry.cluster_size_bytes();
        let sectors_per_cluster = cluster_bytes / u64::from(geometry.bytes_per_sector());
        let slots_per_cluster = (cluster_bytes / 32) as usize;
        let mut volume = Self {
            device,
            geometry,
            block_size,
            cluster_bytes,
            sectors_per_cluster,
            slots_per_cluster,
            root_chain: [0u32; MAX_ROOT_CLUSTERS],
            root_chain_len: 0,
            root_capacity: 0,
            bitmap_first_cluster: 0,
            bitmap_length: 0,
        };
        volume.resolve_root_chain()?;
        volume.resolve_root_metadata()?;
        Ok(volume)
    }

    /// Returns the validated boot geometry.
    pub const fn geometry(&self) -> &ExfatGeometry {
        &self.geometry
    }

    /// Returns the cluster size in bytes.
    pub const fn cluster_size_bytes(&self) -> u64 {
        self.cluster_bytes
    }

    /// Returns the number of root-directory slots accepted by this volume.
    pub const fn root_capacity(&self) -> usize {
        self.root_capacity
    }

    /// Consumes the mounted volume and returns the underlying device.
    pub fn into_device(self) -> D {
        self.device
    }

    fn cluster_lba(&self, cluster: u32) -> Result<u64, ExfatFsError<D::Error>> {
        if cluster < 2 || cluster > self.geometry.max_cluster() {
            return Err(ExfatFsError::Corrupt);
        }
        let offset = u64::from(cluster - 2)
            .checked_mul(self.sectors_per_cluster)
            .ok_or(ExfatFsError::Corrupt)?;
        let lba = u64::from(self.geometry.cluster_heap_offset())
            .checked_add(offset)
            .ok_or(ExfatFsError::Corrupt)?;
        let end = lba
            .checked_add(self.sectors_per_cluster)
            .ok_or(ExfatFsError::Corrupt)?;
        if end > self.geometry.volume_length() {
            return Err(ExfatFsError::Corrupt);
        }
        Ok(lba)
    }

    fn read_fat_entry(&mut self, cluster: u32) -> Result<u32, ExfatFsError<D::Error>> {
        if cluster > self.geometry.max_cluster() {
            return Err(ExfatFsError::CorruptChain);
        }
        let byte_offset = u64::from(cluster) * 4;
        let lba = u64::from(self.geometry.fat_offset())
            .checked_add(byte_offset / self.block_size as u64)
            .ok_or(ExfatFsError::CorruptChain)?;
        let within = (byte_offset % self.block_size as u64) as usize;
        let mut block = AlignedBlock([0u8; MAX_BLOCK_SIZE]);
        self.read_block(lba, &mut block.0[..self.block_size])?;
        Ok(read_u32(&block.0[..self.block_size], within))
    }

    fn chain_cluster_at(
        &mut self,
        first: u32,
        no_fat_chain: bool,
        index: usize,
    ) -> Result<u32, ExfatFsError<D::Error>> {
        if index > self.geometry.cluster_count() as usize {
            return Err(ExfatFsError::CorruptChain);
        }
        if no_fat_chain {
            let cluster = u64::from(first)
                .checked_add(index as u64)
                .ok_or(ExfatFsError::CorruptChain)?;
            if cluster < 2 || cluster > u64::from(self.geometry.max_cluster()) {
                return Err(ExfatFsError::CorruptChain);
            }
            return Ok(cluster as u32);
        }
        let mut current = first;
        if current < 2 || current > self.geometry.max_cluster() {
            return Err(ExfatFsError::CorruptChain);
        }
        for _ in 0..index {
            let next = self.read_fat_entry(current)?;
            if next < 2 || next > self.geometry.max_cluster() {
                return Err(ExfatFsError::CorruptChain);
            }
            current = next;
        }
        Ok(current)
    }

    fn validate_chain(
        &mut self,
        first: u32,
        no_fat_chain: bool,
        data_length: u64,
    ) -> Result<(), ExfatFsError<D::Error>> {
        if first == 0 {
            if data_length == 0 {
                return Ok(());
            }
            return Err(ExfatFsError::CorruptChain);
        }
        if first < 2 || first > self.geometry.max_cluster() {
            return Err(ExfatFsError::CorruptChain);
        }
        if data_length == 0 {
            return Ok(());
        }
        let clusters = data_length.div_ceil(self.cluster_bytes);
        if clusters == 0 || clusters > u64::from(self.geometry.cluster_count()) {
            return Err(ExfatFsError::CorruptChain);
        }
        if no_fat_chain {
            let last = u64::from(first)
                .checked_add(clusters - 1)
                .ok_or(ExfatFsError::CorruptChain)?;
            if last > u64::from(self.geometry.max_cluster()) {
                return Err(ExfatFsError::CorruptChain);
            }
            return Ok(());
        }
        let mut current = first;
        for step in 0..clusters {
            let next = self.read_fat_entry(current)?;
            if step + 1 == clusters {
                if next != FAT_EOC {
                    return Err(ExfatFsError::CorruptChain);
                }
            } else if next < 2 || next > self.geometry.max_cluster() || next == FAT_BAD {
                return Err(ExfatFsError::CorruptChain);
            } else {
                current = next;
            }
        }
        Ok(())
    }

    fn resolve_root_chain(&mut self) -> Result<(), ExfatFsError<D::Error>> {
        let mut current = self.geometry.root_cluster();
        let mut length = 0usize;
        loop {
            if current < 2 || current > self.geometry.max_cluster() {
                return Err(ExfatFsError::CorruptChain);
            }
            if self.root_chain[..length].contains(&current) {
                return Err(ExfatFsError::CorruptChain);
            }
            if length >= MAX_ROOT_CLUSTERS {
                return Err(ExfatFsError::UnsupportedRootDirectory);
            }
            self.root_chain[length] = current;
            length += 1;
            let next = self.read_fat_entry(current)?;
            if next == FAT_EOC {
                break;
            }
            if next < 2 || next > self.geometry.max_cluster() || next == FAT_BAD {
                return Err(ExfatFsError::CorruptChain);
            }
            current = next;
        }
        let capacity = length
            .checked_mul(self.slots_per_cluster)
            .ok_or(ExfatFsError::UnsupportedRootDirectory)?;
        if capacity == 0 || capacity > MAX_ROOT_ENTRIES {
            return Err(ExfatFsError::UnsupportedRootDirectory);
        }
        self.root_chain_len = length;
        self.root_capacity = capacity;
        Ok(())
    }

    fn root_slot_location(&self, slot: usize) -> Result<(u32, usize), ExfatFsError<D::Error>> {
        if slot >= self.root_capacity || self.slots_per_cluster == 0 {
            return Err(ExfatFsError::Corrupt);
        }
        let chain_index = slot / self.slots_per_cluster;
        let slot_in_cluster = slot % self.slots_per_cluster;
        let cluster = *self
            .root_chain
            .get(chain_index)
            .ok_or(ExfatFsError::Corrupt)?;
        Ok((cluster, slot_in_cluster * 32))
    }

    fn read_root_slot(
        &mut self,
        slot: usize,
        out: &mut [u8; 32],
    ) -> Result<(), ExfatFsError<D::Error>> {
        let (cluster, offset_in_cluster) = self.root_slot_location(slot)?;
        let lba = self
            .cluster_lba(cluster)?
            .checked_add((offset_in_cluster / self.block_size) as u64)
            .ok_or(ExfatFsError::Corrupt)?;
        let within = offset_in_cluster % self.block_size;
        let mut block = AlignedBlock([0u8; MAX_BLOCK_SIZE]);
        self.read_block(lba, &mut block.0[..self.block_size])?;
        out.copy_from_slice(&block.0[within..within + 32]);
        Ok(())
    }

    fn write_root_slot(
        &mut self,
        slot: usize,
        entry: &[u8; 32],
    ) -> Result<(), ExfatFsError<D::Error>> {
        let (cluster, offset_in_cluster) = self.root_slot_location(slot)?;
        let lba = self
            .cluster_lba(cluster)?
            .checked_add((offset_in_cluster / self.block_size) as u64)
            .ok_or(ExfatFsError::Corrupt)?;
        let within = offset_in_cluster % self.block_size;
        let mut block = AlignedBlock([0u8; MAX_BLOCK_SIZE]);
        self.read_block(lba, &mut block.0[..self.block_size])?;
        block.0[within..within + 32].copy_from_slice(entry);
        self.write_block(lba, &block.0[..self.block_size])
    }

    fn resolve_root_metadata(&mut self) -> Result<(), ExfatFsError<D::Error>> {
        let mut bitmap: Option<(u32, u64)> = None;
        let mut upcase_seen = false;
        let mut slot = 0usize;
        while slot < self.root_capacity {
            let mut entry = [0u8; 32];
            self.read_root_slot(slot, &mut entry)?;
            match entry[0] {
                ENTRY_END => break,
                ENTRY_BITMAP => {
                    if bitmap.is_some() || entry[1] & 0x01 != 0 {
                        return Err(ExfatFsError::Corrupt);
                    }
                    let first = read_u32(&entry, 20);
                    let length = read_u64(&entry, 24);
                    let required = u64::from(self.geometry.cluster_count()).div_ceil(8);
                    if length < required || first < 2 {
                        return Err(ExfatFsError::Corrupt);
                    }
                    self.validate_chain(first, false, length)?;
                    bitmap = Some((first, length));
                    slot += 1;
                }
                ENTRY_UPCASE => {
                    if upcase_seen {
                        return Err(ExfatFsError::Corrupt);
                    }
                    let first = read_u32(&entry, 20);
                    let length = read_u64(&entry, 24);
                    if length == 0 || first < 2 {
                        return Err(ExfatFsError::Corrupt);
                    }
                    self.validate_chain(first, false, length)?;
                    upcase_seen = true;
                    slot += 1;
                }
                ENTRY_LABEL => slot += 1,
                ENTRY_FILE => {
                    let info = self.parse_file_set(slot, &entry)?;
                    slot += usize::from(info.entry_count);
                }
                ENTRY_DELETED_FILE | ENTRY_DELETED_STREAM | ENTRY_DELETED_NAME => slot += 1,
                _ => return Err(ExfatFsError::Corrupt),
            }
        }
        let (first, length) = bitmap.ok_or(ExfatFsError::MissingAllocationBitmap)?;
        if !upcase_seen {
            return Err(ExfatFsError::MissingUpcaseTable);
        }
        self.bitmap_first_cluster = first;
        self.bitmap_length = length;
        Ok(())
    }

    fn parse_file_set(
        &mut self,
        start: usize,
        primary: &[u8; 32],
    ) -> Result<ExfatFileInfo, ExfatFsError<D::Error>> {
        let secondary_count = usize::from(primary[1]);
        if !(2..=18).contains(&secondary_count) {
            return Err(ExfatFsError::Corrupt);
        }
        let total = secondary_count + 1;
        if start + total > self.root_capacity {
            return Err(ExfatFsError::Corrupt);
        }
        let mut set = [0u8; MAX_SET_SLOTS * 32];
        set[..32].copy_from_slice(primary);
        for index in 1..total {
            let mut slot = [0u8; 32];
            self.read_root_slot(start + index, &mut slot)?;
            set[index * 32..(index + 1) * 32].copy_from_slice(&slot);
        }
        let bytes = &set[..total * 32];
        if read_u16(bytes, 2) != entry_set_checksum(bytes) {
            return Err(ExfatFsError::Corrupt);
        }
        if bytes[32] != ENTRY_STREAM {
            return Err(ExfatFsError::Corrupt);
        }
        let flags = bytes[33];
        if flags & STREAM_ALLOCATION_POSSIBLE == 0 {
            return Err(ExfatFsError::Corrupt);
        }
        let no_fat_chain = flags & STREAM_NO_FAT_CHAIN != 0;
        let name_len = usize::from(bytes[35]);
        if name_len == 0 || name_len > 255 {
            return Err(ExfatFsError::Corrupt);
        }
        if 1 + name_len.div_ceil(15) != secondary_count {
            return Err(ExfatFsError::Corrupt);
        }
        for index in 2..total {
            if bytes[index * 32] != ENTRY_NAME {
                return Err(ExfatFsError::Corrupt);
            }
        }
        let name_hash = read_u16(bytes, 36);
        let valid_data_length = read_u64(bytes, 40);
        let first_cluster = read_u32(bytes, 52);
        let data_length = read_u64(bytes, 56);
        if valid_data_length > data_length {
            return Err(ExfatFsError::Corrupt);
        }
        let attributes = read_u16(primary, 4);
        let is_directory = attributes & ATTRIBUTE_DIRECTORY != 0;

        let mut info = ExfatFileInfo {
            attributes,
            is_directory,
            size: data_length,
            valid_data_length,
            first_cluster,
            no_fat_chain,
            entry_slot: start,
            entry_count: total as u8,
            ..ExfatFileInfo::EMPTY
        };
        let mut ascii = name_len <= MAX_NAME_BYTES;
        let mut units_index = 0usize;
        for slot_index in 2..total {
            let base = slot_index * 32 + 2;
            for unit_index in 0..15 {
                if units_index >= name_len {
                    break;
                }
                let unit = read_u16(bytes, base + unit_index * 2);
                if unit == 0 || unit == 0x2f || unit == 0x5c {
                    return Err(ExfatFsError::Corrupt);
                }
                if unit > 0x7f {
                    ascii = false;
                } else if ascii {
                    info.name[units_index] = unit as u8;
                }
                units_index += 1;
            }
        }
        if units_index != name_len {
            return Err(ExfatFsError::Corrupt);
        }
        info.ascii_name = ascii;
        info.name_len = if ascii { name_len as u8 } else { 0 };
        if ascii && ascii_name_hash(&info.name[..name_len]) != name_hash {
            return Err(ExfatFsError::Corrupt);
        }
        Ok(info)
    }

    fn scan_root<F>(&mut self, mut visit: F) -> Result<bool, ExfatFsError<D::Error>>
    where
        F: FnMut(&ExfatFileInfo) -> bool,
    {
        let mut slot = 0usize;
        while slot < self.root_capacity {
            let mut entry = [0u8; 32];
            self.read_root_slot(slot, &mut entry)?;
            match entry[0] {
                ENTRY_END => return Ok(false),
                ENTRY_BITMAP | ENTRY_UPCASE | ENTRY_LABEL => slot += 1,
                ENTRY_FILE => {
                    let info = self.parse_file_set(slot, &entry)?;
                    let stop = visit(&info);
                    slot += usize::from(info.entry_count);
                    if stop {
                        return Ok(true);
                    }
                }
                ENTRY_DELETED_FILE | ENTRY_DELETED_STREAM | ENTRY_DELETED_NAME => slot += 1,
                _ => return Err(ExfatFsError::Corrupt),
            }
        }
        Ok(false)
    }

    fn find_root_file(
        &mut self,
        name: &str,
    ) -> Result<Option<ExfatFileInfo>, ExfatFsError<D::Error>> {
        validate_name::<D::Error>(name)?;
        let bytes = name.as_bytes();
        let mut found = None;
        self.scan_root(|info| {
            if info.ascii_name
                && usize::from(info.name_len) == bytes.len()
                && info.name[..bytes.len()]
                    .iter()
                    .zip(bytes.iter())
                    .all(|(left, right)| ascii_fold(*left) == ascii_fold(*right))
            {
                found = Some(*info);
                return true;
            }
            false
        })?;
        Ok(found)
    }

    /// Looks up one root-directory entry by ASCII name.
    pub fn lookup_root(
        &mut self,
        name: &str,
    ) -> Result<Option<ExfatFileInfo>, ExfatFsError<D::Error>> {
        self.find_root_file(name)
    }

    /// Copies root-directory file entries into `out` and returns the number of
    /// entries found. Returns `BufferTooSmall` when `out` cannot hold them all.
    pub fn list_root(
        &mut self,
        out: &mut [ExfatRootEntry],
    ) -> Result<usize, ExfatFsError<D::Error>> {
        let mut count = 0usize;
        let mut too_small = false;
        self.scan_root(|info| {
            if !info.is_directory && !info.ascii_name {
                return false;
            }
            if count >= out.len() {
                too_small = true;
                return true;
            }
            out[count] = ExfatRootEntry {
                name: info.name,
                name_len: info.name_len,
                size: info.size,
                is_directory: info.is_directory,
                ascii_name: info.ascii_name,
            };
            count += 1;
            false
        })?;
        if too_small {
            return Err(ExfatFsError::BufferTooSmall);
        }
        Ok(count)
    }

    fn read_file_block(
        &mut self,
        cluster: u32,
        offset_in_cluster: usize,
        block: &mut AlignedBlock,
    ) -> Result<usize, ExfatFsError<D::Error>> {
        let lba = self
            .cluster_lba(cluster)?
            .checked_add((offset_in_cluster / self.block_size) as u64)
            .ok_or(ExfatFsError::Corrupt)?;
        self.read_block(lba, &mut block.0[..self.block_size])?;
        Ok(offset_in_cluster % self.block_size)
    }

    /// Reads one root-directory file into `out` and returns its size.
    pub fn read_file(
        &mut self,
        name: &str,
        out: &mut [u8],
    ) -> Result<usize, ExfatFsError<D::Error>> {
        let info = self.find_root_file(name)?.ok_or(ExfatFsError::NotFound)?;
        if info.is_directory {
            return Err(ExfatFsError::IsDirectory);
        }
        if info.valid_data_length != info.size {
            return Err(ExfatFsError::Unsupported {
                reason: "sparse valid-data length",
            });
        }
        let size = usize::try_from(info.size).map_err(|_| ExfatFsError::BufferTooSmall)?;
        if size > out.len() {
            return Err(ExfatFsError::BufferTooSmall);
        }
        if size == 0 {
            return Ok(0);
        }
        self.validate_chain(info.first_cluster, info.no_fat_chain, info.size)?;
        let mut position = 0usize;
        let mut block = AlignedBlock([0u8; MAX_BLOCK_SIZE]);
        while position < size {
            let cluster_index = position / self.cluster_bytes as usize;
            let offset_in_cluster = position % self.cluster_bytes as usize;
            let cluster =
                self.chain_cluster_at(info.first_cluster, info.no_fat_chain, cluster_index)?;
            let within = self.read_file_block(cluster, offset_in_cluster, &mut block)?;
            let available = self.block_size - within;
            let copy = available.min(size - position);
            out[position..position + copy].copy_from_slice(&block.0[within..within + copy]);
            position += copy;
        }
        Ok(size)
    }

    fn bitmap_byte(&mut self, byte_index: u64) -> Result<u8, ExfatFsError<D::Error>> {
        if byte_index >= self.bitmap_length {
            return Err(ExfatFsError::Corrupt);
        }
        let cluster_index = (byte_index / self.cluster_bytes) as usize;
        let offset_in_cluster = (byte_index % self.cluster_bytes) as usize;
        let cluster = self.chain_cluster_at(self.bitmap_first_cluster, false, cluster_index)?;
        let lba = self
            .cluster_lba(cluster)?
            .checked_add((offset_in_cluster / self.block_size) as u64)
            .ok_or(ExfatFsError::Corrupt)?;
        let within = offset_in_cluster % self.block_size;
        let mut block = AlignedBlock([0u8; MAX_BLOCK_SIZE]);
        self.read_block(lba, &mut block.0[..self.block_size])?;
        Ok(block.0[within])
    }

    fn set_bitmap_byte(
        &mut self,
        byte_index: u64,
        value: u8,
    ) -> Result<(), ExfatFsError<D::Error>> {
        if byte_index >= self.bitmap_length {
            return Err(ExfatFsError::Corrupt);
        }
        let cluster_index = (byte_index / self.cluster_bytes) as usize;
        let offset_in_cluster = (byte_index % self.cluster_bytes) as usize;
        let cluster = self.chain_cluster_at(self.bitmap_first_cluster, false, cluster_index)?;
        let lba = self
            .cluster_lba(cluster)?
            .checked_add((offset_in_cluster / self.block_size) as u64)
            .ok_or(ExfatFsError::Corrupt)?;
        let within = offset_in_cluster % self.block_size;
        let mut block = AlignedBlock([0u8; MAX_BLOCK_SIZE]);
        self.read_block(lba, &mut block.0[..self.block_size])?;
        block.0[within] = value;
        self.write_block(lba, &block.0[..self.block_size])
    }

    fn bitmap_bit(&mut self, cluster: u32) -> Result<bool, ExfatFsError<D::Error>> {
        if cluster < 2 || cluster > self.geometry.max_cluster() {
            return Err(ExfatFsError::Corrupt);
        }
        let index = u64::from(cluster - 2);
        let byte = self.bitmap_byte(index / 8)?;
        Ok(byte & (1 << (index % 8)) != 0)
    }

    fn mark_cluster_used(&mut self, cluster: u32) -> Result<(), ExfatFsError<D::Error>> {
        if cluster < 2 || cluster > self.geometry.max_cluster() {
            return Err(ExfatFsError::Corrupt);
        }
        let index = u64::from(cluster - 2);
        let byte_index = index / 8;
        let current = self.bitmap_byte(byte_index)?;
        let updated = current | (1 << (index % 8));
        if updated != current {
            self.set_bitmap_byte(byte_index, updated)?;
        }
        Ok(())
    }

    fn find_free_run(&mut self, count: usize) -> Result<Option<u32>, ExfatFsError<D::Error>> {
        if count == 0 {
            return Ok(None);
        }
        let mut run_start = 0u32;
        let mut run_length = 0usize;
        for cluster in 2..=self.geometry.max_cluster() {
            if self.bitmap_bit(cluster)? {
                run_length = 0;
                continue;
            }
            if run_length == 0 {
                run_start = cluster;
            }
            run_length += 1;
            if run_length == count {
                return Ok(Some(run_start));
            }
        }
        Ok(None)
    }

    fn write_file_blocks(
        &mut self,
        first_cluster: u32,
        data: &[u8],
    ) -> Result<(), ExfatFsError<D::Error>> {
        let mut position = 0usize;
        let mut block = AlignedBlock([0u8; MAX_BLOCK_SIZE]);
        while position < data.len() {
            let cluster_index = position / self.cluster_bytes as usize;
            let offset_in_cluster = position % self.cluster_bytes as usize;
            let cluster = self.chain_cluster_at(first_cluster, true, cluster_index)?;
            let lba = self
                .cluster_lba(cluster)?
                .checked_add((offset_in_cluster / self.block_size) as u64)
                .ok_or(ExfatFsError::Corrupt)?;
            let within = offset_in_cluster % self.block_size;
            block.0[..self.block_size].fill(0);
            let copy = (self.block_size - within).min(data.len() - position);
            block.0[within..within + copy].copy_from_slice(&data[position..position + copy]);
            self.write_block(lba, &block.0[..self.block_size])?;
            position += copy;
        }
        Ok(())
    }

    fn find_free_slots(&mut self, needed: usize) -> Result<usize, ExfatFsError<D::Error>> {
        let mut slot = 0usize;
        while slot < self.root_capacity {
            let mut entry = [0u8; 32];
            self.read_root_slot(slot, &mut entry)?;
            match entry[0] {
                ENTRY_END => {
                    if slot + needed >= self.root_capacity {
                        return Err(ExfatFsError::DirectoryFull);
                    }
                    return Ok(slot);
                }
                ENTRY_BITMAP | ENTRY_UPCASE | ENTRY_LABEL | ENTRY_DELETED_FILE
                | ENTRY_DELETED_STREAM | ENTRY_DELETED_NAME => slot += 1,
                ENTRY_FILE => {
                    let info = self.parse_file_set(slot, &entry)?;
                    slot += usize::from(info.entry_count);
                }
                _ => return Err(ExfatFsError::Corrupt),
            }
        }
        Err(ExfatFsError::DirectoryFull)
    }

    fn build_file_set(
        &self,
        name: &[u8],
        data_length: usize,
        first_cluster: u32,
    ) -> Result<([u8; MAX_SET_SLOTS * 32], usize), ExfatFsError<D::Error>> {
        let name_slots = name.len().div_ceil(15);
        let total = 2 + name_slots;
        if total > MAX_SET_SLOTS {
            return Err(ExfatFsError::NameTooLong);
        }
        let mut set = [0u8; MAX_SET_SLOTS * 32];
        let primary = &mut set[..32];
        primary[0] = ENTRY_FILE;
        primary[1] = (total - 1) as u8;
        write_u16(primary, 4, ATTRIBUTE_ARCHIVE);
        write_u32(primary, 8, DEFAULT_TIMESTAMP);
        write_u32(primary, 12, DEFAULT_TIMESTAMP);
        write_u32(primary, 16, DEFAULT_TIMESTAMP);
        let stream = &mut set[32..64];
        stream[0] = ENTRY_STREAM;
        stream[1] = if data_length > 0 {
            STREAM_ALLOCATION_POSSIBLE | STREAM_NO_FAT_CHAIN
        } else {
            STREAM_ALLOCATION_POSSIBLE
        };
        stream[3] = name.len() as u8;
        write_u16(stream, 4, ascii_name_hash(name));
        write_u64(stream, 8, data_length as u64);
        write_u32(stream, 20, first_cluster);
        write_u64(stream, 24, data_length as u64);
        for (slot_index, chunk) in name.chunks(15).enumerate() {
            let base = (2 + slot_index) * 32;
            set[base] = ENTRY_NAME;
            for (unit_index, &byte) in chunk.iter().enumerate() {
                write_u16(&mut set, base + 2 + unit_index * 2, u16::from(byte));
            }
        }
        let checksum = entry_set_checksum(&set[..total * 32]);
        write_u16(&mut set, 2, checksum);
        Ok((set, total))
    }

    /// Creates one root-directory file with `data` and returns its metadata.
    ///
    /// The name must be a new ASCII name of 1 through 64 bytes. Data larger
    /// than [`MAX_FILE_BYTES`] or data that needs a non-contiguous cluster run
    /// is refused without changing the volume. Data is written and flushed
    /// before the allocation bitmap, which is flushed before the directory
    /// entry set is written and flushed.
    pub fn create_file(
        &mut self,
        name: &str,
        data: &[u8],
    ) -> Result<ExfatFileInfo, ExfatFsError<D::Error>> {
        validate_name::<D::Error>(name)?;
        if data.len() > MAX_FILE_BYTES {
            return Err(ExfatFsError::FileTooLarge);
        }
        if self.find_root_file(name)?.is_some() {
            return Err(ExfatFsError::AlreadyExists);
        }
        let clusters_needed = if data.is_empty() {
            0
        } else {
            data.len().div_ceil(self.cluster_bytes as usize)
        };
        if clusters_needed > self.geometry.cluster_count() as usize {
            return Err(ExfatFsError::NoSpace);
        }
        let first_cluster = if clusters_needed == 0 {
            0
        } else {
            self.find_free_run(clusters_needed)?
                .ok_or(ExfatFsError::NoContiguousSpace)?
        };
        let (set, total) = self.build_file_set(name.as_bytes(), data.len(), first_cluster)?;
        let slot = self.find_free_slots(total)?;

        if !data.is_empty() {
            self.write_file_blocks(first_cluster, data)?;
            self.flush_device()?;
            for offset in 0..clusters_needed {
                self.mark_cluster_used(first_cluster + offset as u32)?;
            }
            self.flush_device()?;
        }

        let end = [0u8; 32];
        self.write_root_slot(slot + total, &end)?;
        for index in 1..total {
            let mut entry = [0u8; 32];
            entry.copy_from_slice(&set[index * 32..(index + 1) * 32]);
            self.write_root_slot(slot + index, &entry)?;
        }
        let mut primary = [0u8; 32];
        primary.copy_from_slice(&set[..32]);
        self.write_root_slot(slot, &primary)?;
        self.flush_device()?;

        Ok(ExfatFileInfo {
            name: {
                let mut bytes = [0u8; MAX_NAME_BYTES];
                bytes[..name.len()].copy_from_slice(name.as_bytes());
                bytes
            },
            name_len: name.len() as u8,
            ascii_name: true,
            attributes: ATTRIBUTE_ARCHIVE,
            is_directory: false,
            size: data.len() as u64,
            valid_data_length: data.len() as u64,
            first_cluster,
            no_fat_chain: true,
            entry_slot: slot,
            entry_count: total as u8,
        })
    }
}

#[cfg(test)]
mod tests;
