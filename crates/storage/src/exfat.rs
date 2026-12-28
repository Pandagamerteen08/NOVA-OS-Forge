//! Read-only exFAT boot-region parsing and validation.
//!
//! This module validates the primary and backup boot regions of one exFAT
//! volume inside a parser-validated GPT partition. It reads through a
//! [`PartitionView`] only, uses partition-relative logical block addresses and
//! never writes. It validates the boot sector fields, the boot-region
//! checksum and the identical backup boot region; it does not read directory
//! entries or file data.
//!
//! The input is a [`PartitionView`] value, not a general block device, so a
//! caller cannot point this parser at raw disk blocks or outside a validated
//! partition. The filesystem-level bounded reader/writer lives in
//! `nova_filesystem::exfat`; both use the pure parsing and checksum helpers
//! from this module.
//!
//! Specification basis: *Microsoft exFAT File System Specification*
//! (revision 1.00). This layer is `no_std`, allocates nothing, uses no `unsafe`
//! and has no write path.

use crate::partition::{PartitionReadError, PartitionView};
use crate::{BlockDevice, Geometry, MAX_BLOCK_SIZE};

/// Eight-byte exFAT filesystem name at boot-sector offset 3.
pub const EXFAT_SIGNATURE: [u8; 8] = *b"EXFAT   ";

/// Smallest valid exFAT volume in bytes (1 MiB).
pub const EXFAT_MIN_VOLUME_BYTES: u64 = 1 << 20;

/// First sector of the backup boot region.
pub const EXFAT_BACKUP_BOOT_SECTOR: u64 = 12;

/// Number of sectors in one boot region, including the checksum sector.
pub const EXFAT_BOOT_REGION_SECTORS: u64 = 12;

/// Largest valid cluster number count from the specification.
pub const EXFAT_MAX_CLUSTER_COUNT: u64 = 0xffff_fff5;

/// Largest cluster size allowed by the specification (32 MiB).
pub const EXFAT_MAX_CLUSTER_BYTES: u64 = 32 * 1024 * 1024;

/// Which boot region a read or validation belongs to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExfatBootRegion {
    /// Main boot region at sectors 0 through 11.
    Main,
    /// Backup boot region at sectors 12 through 23.
    Backup,
}

impl ExfatBootRegion {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Main => "the exFAT main boot region",
            Self::Backup => "the exFAT backup boot region",
        }
    }
}

/// Why an exFAT boot sector is rejected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExfatBootError {
    /// The block size is below 512 or above 4096 bytes, or not a power of two.
    UnsupportedBlockSize {
        /// Device logical-block size.
        block_size: usize,
    },
    /// `JumpBoot` at offsets 0..3 is not `EB 76 90`.
    JumpBoot,
    /// `FileSystemName` at offsets 3..11 is not `EXFAT   `.
    Signature,
    /// The 53 `MustBeZero` bytes at offsets 11..64 are not all zero.
    MustBeZero,
    /// The boot signature at offsets 510..512 is not `0x55AA`.
    BootSignature,
    /// `FileSystemRevision` is not 1.00 (`0x0100`).
    Revision {
        /// Value found at offset 104.
        revision: u16,
    },
    /// `BytesPerSectorShift` is outside 9..=12 or disagrees with the device.
    InvalidSectorSize {
        /// Shift value found at offset 108.
        shift: u8,
    },
    /// `SectorsPerClusterShift` makes a cluster smaller than a sector or
    /// larger than 32 MiB.
    InvalidClusterSize {
        /// Shift value found at offset 109.
        shift: u8,
    },
    /// `NumberOfFats` is not 1 or 2.
    InvalidFatCount {
        /// Count found at offset 110.
        count: u8,
    },
    /// The volume is smaller than 1 MiB.
    VolumeTooSmall {
        /// `VolumeLength` in sectors.
        sectors: u64,
    },
    /// `VolumeLength` extends beyond the partition view.
    VolumeExceedsPartition {
        /// `VolumeLength` in sectors.
        sectors: u64,
    },
    /// The FAT begins inside the 24-sector boot area or does not fit.
    InvalidFatLayout {
        /// `FatOffset` in sectors.
        offset: u32,
        /// `FatLength` in sectors.
        length: u32,
    },
    /// The cluster heap does not start after the FAT or does not fit.
    InvalidClusterHeap {
        /// `ClusterHeapOffset` in sectors.
        offset: u32,
        /// `ClusterCount` clusters.
        clusters: u32,
    },
    /// `ClusterCount` is zero or above the specification limit.
    InvalidClusterCount {
        /// `ClusterCount` found at offset 92.
        clusters: u32,
    },
    /// The FAT is too small to hold an entry for every cluster plus the two
    /// reserved entries.
    FatTooSmall {
        /// Entries that fit in the declared FAT.
        entries: u64,
        /// Required entries.
        required: u64,
    },
    /// `FirstClusterOfRootDirectory` is outside the cluster heap.
    InvalidRootCluster {
        /// Root cluster found at offset 96.
        cluster: u32,
    },
}

impl ExfatBootError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::UnsupportedBlockSize { .. } => {
                "the logical block size is not 512 through 4096 bytes"
            }
            Self::JumpBoot => "the exFAT jump boot field is invalid",
            Self::Signature => "the exFAT filesystem name is missing",
            Self::MustBeZero => "the exFAT MustBeZero bytes are not zero",
            Self::BootSignature => "the exFAT boot signature is missing",
            Self::Revision { .. } => "the exFAT revision is not 1.00",
            Self::InvalidSectorSize { .. } => {
                "the exFAT sector size is invalid or disagrees with the device"
            }
            Self::InvalidClusterSize { .. } => "the exFAT cluster size is invalid",
            Self::InvalidFatCount { .. } => "the exFAT FAT count is not 1 or 2",
            Self::VolumeTooSmall { .. } => "the exFAT volume is smaller than 1 MiB",
            Self::VolumeExceedsPartition { .. } => "the exFAT volume extends beyond the partition",
            Self::InvalidFatLayout { .. } => "the exFAT FAT layout is invalid",
            Self::InvalidClusterHeap { .. } => "the exFAT cluster heap layout is invalid",
            Self::InvalidClusterCount { .. } => "the exFAT cluster count is invalid",
            Self::FatTooSmall { .. } => "the exFAT FAT is too small for the cluster heap",
            Self::InvalidRootCluster { .. } => {
                "the exFAT root directory cluster is outside the heap"
            }
        }
    }
}

/// Validated exFAT boot geometry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExfatGeometry {
    bytes_per_sector: u16,
    sectors_per_cluster: u8,
    cluster_size_bytes: u64,
    volume_length: u64,
    fat_offset: u32,
    fat_length: u32,
    fat_count: u8,
    cluster_heap_offset: u32,
    cluster_count: u32,
    root_cluster: u32,
    volume_serial: u32,
    volume_flags: u16,
    percent_in_use: u8,
}

impl ExfatGeometry {
    /// Logical sector size in bytes.
    pub const fn bytes_per_sector(&self) -> u16 {
        self.bytes_per_sector
    }

    /// Sectors per cluster.
    pub const fn sectors_per_cluster(&self) -> u8 {
        self.sectors_per_cluster
    }

    /// Cluster size in bytes.
    pub const fn cluster_size_bytes(&self) -> u64 {
        self.cluster_size_bytes
    }

    /// Volume length in sectors.
    pub const fn volume_length(&self) -> u64 {
        self.volume_length
    }

    /// FAT start sector.
    pub const fn fat_offset(&self) -> u32 {
        self.fat_offset
    }

    /// FAT length in sectors.
    pub const fn fat_length(&self) -> u32 {
        self.fat_length
    }

    /// Number of FATs (1 or 2).
    pub const fn fat_count(&self) -> u8 {
        self.fat_count
    }

    /// Cluster heap start sector.
    pub const fn cluster_heap_offset(&self) -> u32 {
        self.cluster_heap_offset
    }

    /// Number of data clusters.
    pub const fn cluster_count(&self) -> u32 {
        self.cluster_count
    }

    /// First cluster of the root directory.
    pub const fn root_cluster(&self) -> u32 {
        self.root_cluster
    }

    /// Volume serial number.
    pub const fn volume_serial(&self) -> u32 {
        self.volume_serial
    }

    /// Volume flags at boot-sector offset 106.
    pub const fn volume_flags(&self) -> u16 {
        self.volume_flags
    }

    /// Percent-in-use field at boot-sector offset 112 (`0xFF` means unknown).
    pub const fn percent_in_use(&self) -> u8 {
        self.percent_in_use
    }

    /// Highest valid cluster number.
    pub const fn max_cluster(&self) -> u32 {
        self.cluster_count.saturating_add(1)
    }

    /// Returns true when the volume flags mark a dirty volume.
    pub const fn is_dirty(&self) -> bool {
        self.volume_flags & 0x0002 != 0
    }

    /// Returns true when the volume flags mark a media failure.
    pub const fn has_media_failure(&self) -> bool {
        self.volume_flags & 0x0004 != 0
    }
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

/// Parses and validates one exFAT boot sector.
///
/// `boot` is the first 512 bytes (or the complete logical block) of sector 0.
/// `block_size` is the device logical-block size and must equal the sector
/// size declared by the boot sector. `available_blocks` is the partition
/// view's block count; `VolumeLength` cannot exceed it. Every arithmetic step
/// is checked and no input can panic.
pub fn parse_boot_sector(
    boot: &[u8],
    block_size: usize,
    available_blocks: u64,
) -> Result<ExfatGeometry, ExfatBootError> {
    if !(512..=MAX_BLOCK_SIZE).contains(&block_size) || !block_size.is_power_of_two() {
        return Err(ExfatBootError::UnsupportedBlockSize { block_size });
    }
    if boot.len() < block_size || boot.len() < 512 {
        return Err(ExfatBootError::UnsupportedBlockSize { block_size });
    }
    if boot[0..3] != [0xeb, 0x76, 0x90] {
        return Err(ExfatBootError::JumpBoot);
    }
    if boot[3..11] != EXFAT_SIGNATURE {
        return Err(ExfatBootError::Signature);
    }
    if boot[11..64].iter().any(|&byte| byte != 0) {
        return Err(ExfatBootError::MustBeZero);
    }
    if boot[510] != 0x55 || boot[511] != 0xaa {
        return Err(ExfatBootError::BootSignature);
    }

    let revision = read_u16(boot, 104);
    if revision != 0x0100 {
        return Err(ExfatBootError::Revision { revision });
    }

    let sector_shift = boot[108];
    if !(9..=12).contains(&sector_shift) || (1usize << sector_shift) != block_size {
        return Err(ExfatBootError::InvalidSectorSize {
            shift: sector_shift,
        });
    }
    let bytes_per_sector = block_size as u16;

    let cluster_shift = boot[109];
    if cluster_shift > 25 - sector_shift {
        return Err(ExfatBootError::InvalidClusterSize {
            shift: cluster_shift,
        });
    }
    let cluster_size_bytes = 1u64
        .checked_shl(u32::from(sector_shift) + u32::from(cluster_shift))
        .ok_or(ExfatBootError::InvalidClusterSize {
            shift: cluster_shift,
        })?;
    if cluster_size_bytes > EXFAT_MAX_CLUSTER_BYTES {
        return Err(ExfatBootError::InvalidClusterSize {
            shift: cluster_shift,
        });
    }
    let sectors_per_cluster_shift = cluster_shift;

    let fat_count = boot[110];
    if !(1..=2).contains(&fat_count) {
        return Err(ExfatBootError::InvalidFatCount { count: fat_count });
    }

    let volume_length = read_u64(boot, 72);
    let minimum_sectors = EXFAT_MIN_VOLUME_BYTES / block_size as u64;
    if volume_length < minimum_sectors {
        return Err(ExfatBootError::VolumeTooSmall {
            sectors: volume_length,
        });
    }
    if volume_length > available_blocks {
        return Err(ExfatBootError::VolumeExceedsPartition {
            sectors: volume_length,
        });
    }

    let fat_offset = read_u32(boot, 80);
    let fat_length = read_u32(boot, 84);
    let cluster_heap_offset = read_u32(boot, 88);
    let cluster_count = read_u32(boot, 92);
    let root_cluster = read_u32(boot, 96);
    let volume_serial = read_u32(boot, 100);
    let volume_flags = read_u16(boot, 106);
    let percent_in_use = boot[112];

    let fat_end = u64::from(fat_offset)
        .checked_add(u64::from(fat_length))
        .ok_or(ExfatBootError::InvalidFatLayout {
            offset: fat_offset,
            length: fat_length,
        })?;
    if u64::from(fat_offset) < 24 || fat_length == 0 || fat_end > u64::from(cluster_heap_offset) {
        return Err(ExfatBootError::InvalidFatLayout {
            offset: fat_offset,
            length: fat_length,
        });
    }

    if cluster_count == 0 || u64::from(cluster_count) > EXFAT_MAX_CLUSTER_COUNT {
        return Err(ExfatBootError::InvalidClusterCount {
            clusters: cluster_count,
        });
    }

    let sectors_per_cluster = 1u64 << sectors_per_cluster_shift;
    let heap_sectors = sectors_per_cluster
        .checked_mul(u64::from(cluster_count))
        .ok_or(ExfatBootError::InvalidClusterHeap {
            offset: cluster_heap_offset,
            clusters: cluster_count,
        })?;
    let heap_end = u64::from(cluster_heap_offset)
        .checked_add(heap_sectors)
        .ok_or(ExfatBootError::InvalidClusterHeap {
            offset: cluster_heap_offset,
            clusters: cluster_count,
        })?;
    if u64::from(cluster_heap_offset) < fat_end || heap_end > volume_length {
        return Err(ExfatBootError::InvalidClusterHeap {
            offset: cluster_heap_offset,
            clusters: cluster_count,
        });
    }

    let fat_entries = u64::from(fat_length)
        .checked_mul(block_size as u64)
        .map(|bytes| bytes / 4)
        .unwrap_or(0);
    let required_entries = u64::from(cluster_count) + 2;
    if fat_entries < required_entries {
        return Err(ExfatBootError::FatTooSmall {
            entries: fat_entries,
            required: required_entries,
        });
    }

    if root_cluster < 2 || root_cluster > cluster_count.saturating_add(1) {
        return Err(ExfatBootError::InvalidRootCluster {
            cluster: root_cluster,
        });
    }

    Ok(ExfatGeometry {
        bytes_per_sector,
        sectors_per_cluster: sectors_per_cluster as u8,
        cluster_size_bytes,
        volume_length,
        fat_offset,
        fat_length,
        fat_count,
        cluster_heap_offset,
        cluster_count,
        root_cluster,
        volume_serial,
        volume_flags,
        percent_in_use,
    })
}

/// Continues the exFAT boot-region checksum over one sector.
///
/// The formula rotates the 32-bit checksum right by one bit, then adds the
/// byte. In boot sector zero, byte offsets 106, 107 (`VolumeFlags`) and 112
/// (`PercentInUse`) are skipped.
pub fn boot_checksum_update(mut checksum: u32, sector_index: u64, bytes: &[u8]) -> u32 {
    for (index, &byte) in bytes.iter().enumerate() {
        if sector_index == 0 && (index == 106 || index == 107 || index == 112) {
            continue;
        }
        let carry = if checksum & 1 != 0 { 0x8000_0000 } else { 0 };
        checksum = (checksum >> 1)
            .wrapping_add(carry)
            .wrapping_add(u32::from(byte));
    }
    checksum
}

/// Checks whether every little-endian 32-bit word of `checksum_sector` equals
/// `checksum`.
pub fn checksum_sector_matches(checksum_sector: &[u8], checksum: u32) -> bool {
    if checksum_sector.len() < 4 || !checksum_sector.len().is_multiple_of(4) {
        return false;
    }
    checksum_sector
        .as_chunks::<4>()
        .0
        .iter()
        .all(|word| read_u32(word, 0) == checksum)
}

/// Read failure while validating an exFAT boot region.
pub type ExfatReadError<E> = crate::ReadError<PartitionReadError<E>>;

/// Reasons exFAT boot-region validation fails.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExfatError<E> {
    /// A boot-region sector could not be read.
    Read {
        /// Region that was being read.
        region: ExfatBootRegion,
        /// Partition-relative logical block that failed.
        lba: u64,
        /// Original read error.
        error: PartitionReadError<E>,
    },
    /// The boot sector fields are invalid.
    Boot {
        /// Region that failed.
        region: ExfatBootRegion,
        /// Specific boot-sector failure.
        error: ExfatBootError,
    },
    /// The boot-region checksum sector does not repeat the computed checksum.
    Checksum {
        /// Region that failed.
        region: ExfatBootRegion,
    },
    /// The backup boot region does not describe the same volume as the main
    /// boot region.
    BackupMismatch,
}

/// Validated exFAT volume identity and geometry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExfatVolume {
    geometry: ExfatGeometry,
    main_checksum: u32,
    backup_checksum: u32,
}

impl ExfatVolume {
    /// Returns the validated boot geometry.
    pub const fn geometry(&self) -> &ExfatGeometry {
        &self.geometry
    }

    /// Returns the computed main boot-region checksum.
    pub const fn main_checksum(&self) -> u32 {
        self.main_checksum
    }

    /// Returns the computed backup boot-region checksum.
    pub const fn backup_checksum(&self) -> u32 {
        self.backup_checksum
    }
}

#[repr(align(8))]
struct BlockBuffer([u8; MAX_BLOCK_SIZE]);

fn read_sector<D: BlockDevice>(
    view: &mut PartitionView<D>,
    lba: u64,
    region: ExfatBootRegion,
    buffer: &mut [u8],
) -> Result<(), ExfatError<D::Error>> {
    view.read_block(lba, buffer)
        .map_err(|error| ExfatError::Read { region, lba, error })
}

fn geometry_matches(main: &ExfatGeometry, backup: &ExfatGeometry) -> bool {
    main.bytes_per_sector == backup.bytes_per_sector
        && main.sectors_per_cluster == backup.sectors_per_cluster
        && main.cluster_size_bytes == backup.cluster_size_bytes
        && main.volume_length == backup.volume_length
        && main.fat_offset == backup.fat_offset
        && main.fat_length == backup.fat_length
        && main.fat_count == backup.fat_count
        && main.cluster_heap_offset == backup.cluster_heap_offset
        && main.cluster_count == backup.cluster_count
        && main.root_cluster == backup.root_cluster
        && main.volume_serial == backup.volume_serial
}

fn validate_region<D: BlockDevice>(
    view: &mut PartitionView<D>,
    geometry_hint: Option<&ExfatGeometry>,
    first_sector: u64,
    region: ExfatBootRegion,
    block_size: usize,
    block_count: u64,
    buffer: &mut BlockBuffer,
) -> Result<(ExfatGeometry, u32), ExfatError<D::Error>> {
    let mut checksum = 0u32;
    let mut geometry = None;

    for sector in 0..11u64 {
        let lba = first_sector + sector;
        read_sector(view, lba, region, &mut buffer.0[..block_size])?;
        if sector == 0 {
            let parsed = parse_boot_sector(&buffer.0[..block_size], block_size, block_count)
                .map_err(|error| ExfatError::Boot { region, error })?;
            if let Some(expected) = geometry_hint
                && !geometry_matches(expected, &parsed)
            {
                return Err(ExfatError::BackupMismatch);
            }
            geometry = Some(parsed);
        }
        checksum = boot_checksum_update(checksum, sector, &buffer.0[..block_size]);
    }

    let checksum_lba = first_sector + 11;
    read_sector(view, checksum_lba, region, &mut buffer.0[..block_size])?;
    if !checksum_sector_matches(&buffer.0[..block_size], checksum) {
        return Err(ExfatError::Checksum { region });
    }

    let geometry = geometry.ok_or(ExfatError::Boot {
        region,
        error: ExfatBootError::Signature,
    })?;
    Ok((geometry, checksum))
}

/// Validates the exFAT boot regions exposed by one validated partition view.
///
/// The parser reads the 24 boot-region sectors (main and backup) through the
/// view. It checks every boot-sector field, the checksum sector of both
/// regions, and that the backup region describes the same volume as the main
/// region. The transport error is preserved unchanged.
#[inline(never)]
pub fn validate<D: BlockDevice>(
    view: &mut PartitionView<D>,
) -> Result<ExfatVolume, ExfatError<D::Error>> {
    let geometry: Geometry = view.geometry();
    let block_size = geometry.block_size();
    let block_count = geometry.block_count();
    let mut buffer = BlockBuffer([0u8; MAX_BLOCK_SIZE]);

    let (main_geometry, main_checksum) = validate_region(
        view,
        None,
        0,
        ExfatBootRegion::Main,
        block_size,
        block_count,
        &mut buffer,
    )?;
    let (_backup_geometry, backup_checksum) = validate_region(
        view,
        Some(&main_geometry),
        EXFAT_BACKUP_BOOT_SECTOR,
        ExfatBootRegion::Backup,
        block_size,
        block_count,
        &mut buffer,
    )?;

    Ok(ExfatVolume {
        geometry: main_geometry,
        main_checksum,
        backup_checksum,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_boot() -> [u8; 512] {
        let mut boot = [0u8; 512];
        boot[0..3].copy_from_slice(&[0xeb, 0x76, 0x90]);
        boot[3..11].copy_from_slice(&EXFAT_SIGNATURE);
        boot[72..80].copy_from_slice(&4096u64.to_le_bytes());
        boot[80..84].copy_from_slice(&24u32.to_le_bytes());
        boot[84..88].copy_from_slice(&32u32.to_le_bytes());
        boot[88..92].copy_from_slice(&56u32.to_le_bytes());
        boot[92..96].copy_from_slice(&4040u32.to_le_bytes());
        boot[96..100].copy_from_slice(&2u32.to_le_bytes());
        boot[100..104].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        boot[104..106].copy_from_slice(&0x0100u16.to_le_bytes());
        boot[108] = 9;
        boot[109] = 0;
        boot[110] = 1;
        boot[111] = 0x80;
        boot[112] = 0xff;
        boot[510] = 0x55;
        boot[511] = 0xaa;
        boot
    }

    #[test]
    fn parses_a_valid_boot_sector() {
        let boot = base_boot();
        let geometry = parse_boot_sector(&boot, 512, 4096).expect("valid geometry");
        assert_eq!(geometry.bytes_per_sector(), 512);
        assert_eq!(geometry.sectors_per_cluster(), 1);
        assert_eq!(geometry.cluster_size_bytes(), 512);
        assert_eq!(geometry.volume_length(), 4096);
        assert_eq!(geometry.fat_offset(), 24);
        assert_eq!(geometry.fat_length(), 32);
        assert_eq!(geometry.fat_count(), 1);
        assert_eq!(geometry.cluster_heap_offset(), 56);
        assert_eq!(geometry.cluster_count(), 4040);
        assert_eq!(geometry.root_cluster(), 2);
        assert_eq!(geometry.volume_serial(), 0x1234_5678);
        assert_eq!(geometry.max_cluster(), 4041);
        assert!(!geometry.is_dirty());
        assert!(!geometry.has_media_failure());
        assert_eq!(geometry.percent_in_use(), 0xff);
    }

    #[test]
    fn rejects_wrong_signature_jump_must_be_zero_and_boot_signature() {
        let mut boot = base_boot();
        boot[0] = 0;
        assert_eq!(
            parse_boot_sector(&boot, 512, 4096),
            Err(ExfatBootError::JumpBoot)
        );
        let mut boot = base_boot();
        boot[3..11].copy_from_slice(b"NTFS    ");
        assert_eq!(
            parse_boot_sector(&boot, 512, 4096),
            Err(ExfatBootError::Signature)
        );
        let mut boot = base_boot();
        boot[20] = 1;
        assert_eq!(
            parse_boot_sector(&boot, 512, 4096),
            Err(ExfatBootError::MustBeZero)
        );
        let mut boot = base_boot();
        boot[510] = 0;
        assert_eq!(
            parse_boot_sector(&boot, 512, 4096),
            Err(ExfatBootError::BootSignature)
        );
        let mut boot = base_boot();
        boot[104..106].copy_from_slice(&0x0200u16.to_le_bytes());
        assert_eq!(
            parse_boot_sector(&boot, 512, 4096),
            Err(ExfatBootError::Revision { revision: 0x0200 })
        );
    }

    #[test]
    fn rejects_truncated_sector_and_out_of_range_geometry() {
        let boot = base_boot();
        assert_eq!(
            parse_boot_sector(&boot[..511], 512, 4096),
            Err(ExfatBootError::UnsupportedBlockSize { block_size: 512 })
        );
        let mut short = base_boot();
        short[72..80].copy_from_slice(&1024u64.to_le_bytes());
        assert_eq!(
            parse_boot_sector(&short, 512, 4096),
            Err(ExfatBootError::VolumeTooSmall { sectors: 1024 })
        );
        let mut beyond = base_boot();
        beyond[72..80].copy_from_slice(&4097u64.to_le_bytes());
        assert_eq!(
            parse_boot_sector(&beyond, 512, 4096),
            Err(ExfatBootError::VolumeExceedsPartition { sectors: 4097 })
        );
        let mut sector_shift = base_boot();
        sector_shift[108] = 10;
        assert_eq!(
            parse_boot_sector(&sector_shift, 512, 4096),
            Err(ExfatBootError::InvalidSectorSize { shift: 10 })
        );
        let mut cluster_shift = base_boot();
        cluster_shift[109] = 17;
        assert_eq!(
            parse_boot_sector(&cluster_shift, 512, 4096),
            Err(ExfatBootError::InvalidClusterSize { shift: 17 })
        );
        let mut fat_count = base_boot();
        fat_count[110] = 3;
        assert_eq!(
            parse_boot_sector(&fat_count, 512, 4096),
            Err(ExfatBootError::InvalidFatCount { count: 3 })
        );
        let mut fat_offset = base_boot();
        fat_offset[80..84].copy_from_slice(&16u32.to_le_bytes());
        assert_eq!(
            parse_boot_sector(&fat_offset, 512, 4096),
            Err(ExfatBootError::InvalidFatLayout {
                offset: 16,
                length: 32
            })
        );
        let mut heap = base_boot();
        heap[88..92].copy_from_slice(&80u32.to_le_bytes());
        assert_eq!(
            parse_boot_sector(&heap, 512, 4096),
            Err(ExfatBootError::InvalidClusterHeap {
                offset: 80,
                clusters: 4040
            })
        );
        let mut clusters = base_boot();
        clusters[92..96].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(
            parse_boot_sector(&clusters, 512, 4096),
            Err(ExfatBootError::InvalidClusterCount { clusters: 0 })
        );
        let mut root = base_boot();
        root[96..100].copy_from_slice(&4042u32.to_le_bytes());
        assert_eq!(
            parse_boot_sector(&root, 512, 4096),
            Err(ExfatBootError::InvalidRootCluster { cluster: 4042 })
        );
        let mut fat_small = base_boot();
        fat_small[84..88].copy_from_slice(&8u32.to_le_bytes());
        assert_eq!(
            parse_boot_sector(&fat_small, 512, 4096),
            Err(ExfatBootError::FatTooSmall {
                entries: 1024,
                required: 4042
            })
        );
    }

    #[test]
    fn checksum_skips_only_volume_flags_and_percent_in_use() {
        let mut sector = [0u8; 512];
        sector[10] = 1;
        let base = boot_checksum_update(0, 0, &sector);
        sector[106] = 0x02;
        sector[107] = 0x01;
        sector[112] = 0x55;
        assert_eq!(boot_checksum_update(0, 0, &sector), base);
        sector[113] = 1;
        assert_ne!(boot_checksum_update(0, 0, &sector), base);
        let mut checksum_sector = [0u8; 512];
        for word in checksum_sector.as_chunks_mut::<4>().0 {
            word.copy_from_slice(&base.to_le_bytes());
        }
        assert!(checksum_sector_matches(&checksum_sector, base));
        checksum_sector[508] ^= 1;
        assert!(!checksum_sector_matches(&checksum_sector, base));
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TestError {
        Transport,
    }

    struct TestDevice {
        data: std::vec::Vec<u8>,
        blocks: u64,
        fail_at: Option<u64>,
    }

    impl BlockDevice for TestDevice {
        type Error = TestError;

        fn geometry(&self) -> Geometry {
            Geometry::new(512, self.blocks, 1, 8).expect("geometry")
        }

        fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
            assert_eq!(buffer.len(), 512);
            if self.fail_at == Some(lba) || lba >= self.blocks {
                return Err(TestError::Transport);
            }
            let start = lba as usize * 512;
            buffer.copy_from_slice(&self.data[start..start + 512]);
            Ok(())
        }
    }

    const PARTITION_START: u64 = 2;
    const PARTITION_BLOCKS: u64 = 4096;

    fn valid_disk() -> (TestDevice, [u8; 512]) {
        let mut boot = base_boot();
        let mut region = std::vec![0u8; 512 * 12];
        region[..512].copy_from_slice(&boot);
        let mut checksum = 0u32;
        for sector in 0..11u64 {
            checksum = boot_checksum_update(
                checksum,
                sector,
                &region[sector as usize * 512..(sector as usize + 1) * 512],
            );
        }
        for word in region[512 * 11..512 * 12].as_chunks_mut::<4>().0 {
            word.copy_from_slice(&checksum.to_le_bytes());
        }
        let mut data = std::vec![0u8; ((PARTITION_START + PARTITION_BLOCKS) * 512) as usize];
        let offset = PARTITION_START as usize * 512;
        data[offset..offset + region.len()].copy_from_slice(&region);
        data[offset + region.len()..offset + 2 * region.len()].copy_from_slice(&region);
        // Return the filled boot sector for callers that corrupt it.
        let mut boot_bytes = [0u8; 512];
        boot_bytes.copy_from_slice(&boot);
        boot = boot_bytes;
        (
            TestDevice {
                data,
                blocks: PARTITION_START + PARTITION_BLOCKS,
                fail_at: None,
            },
            boot,
        )
    }

    fn validate_disk(device: &mut TestDevice) -> Result<ExfatVolume, ExfatError<TestError>> {
        let entry =
            crate::gpt::test_entry(0, PARTITION_START, PARTITION_START + PARTITION_BLOCKS - 1);
        let mut view = PartitionView::new(device, &entry).expect("partition view");
        validate(&mut view)
    }

    #[test]
    fn validate_reads_both_boot_regions_through_a_partition_view() {
        let (mut device, _boot) = valid_disk();
        let volume = validate_disk(&mut device).expect("valid exFAT boot regions");
        assert_eq!(volume.geometry().root_cluster(), 2);
        assert_eq!(volume.geometry().cluster_count(), 4040);
        assert_eq!(volume.main_checksum(), volume.backup_checksum());
        assert_ne!(volume.main_checksum(), 0);

        let (mut device, _boot) = valid_disk();
        let offset = (PARTITION_START as usize + 5) * 512;
        device.data[offset] = 1;
        assert_eq!(
            validate_disk(&mut device),
            Err(ExfatError::Checksum {
                region: ExfatBootRegion::Main
            })
        );

        let (mut device, _boot) = valid_disk();
        let offset = (PARTITION_START as usize + 17) * 512;
        device.data[offset] = 1;
        assert_eq!(
            validate_disk(&mut device),
            Err(ExfatError::Checksum {
                region: ExfatBootRegion::Backup
            })
        );

        let (mut device, _boot) = valid_disk();
        let start = (PARTITION_START as usize + 12) * 512;
        device.data[start + 100..start + 104].copy_from_slice(&0x9999_9999u32.to_le_bytes());
        let mut checksum = 0u32;
        for sector in 0..11u64 {
            checksum = boot_checksum_update(
                checksum,
                sector,
                &device.data[start + sector as usize * 512..start + (sector as usize + 1) * 512],
            );
        }
        for word in device.data[start + 11 * 512..start + 12 * 512]
            .as_chunks_mut::<4>()
            .0
        {
            word.copy_from_slice(&checksum.to_le_bytes());
        }
        assert_eq!(validate_disk(&mut device), Err(ExfatError::BackupMismatch));

        let (mut device, _boot) = valid_disk();
        device.fail_at = Some(PARTITION_START + 11);
        assert!(matches!(
            validate_disk(&mut device),
            Err(ExfatError::Read {
                region: ExfatBootRegion::Main,
                lba: 11,
                error: crate::partition::PartitionReadError::Device { .. }
            })
        ));
    }
}
