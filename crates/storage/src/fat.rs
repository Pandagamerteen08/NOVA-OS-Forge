//! Read-only FAT12, FAT16 and FAT32 volume validation.
//!
//! This module validates the metadata of one FAT volume that lives inside a
//! parser-validated GPT partition. It reads through a [`PartitionView`] only,
//! uses partition-relative logical block addresses and never writes.
//!
//! The input is a [`PartitionView`] value, not a general block device, so a
//! caller cannot point this parser at raw disk blocks or outside a validated
//! partition. Inside, [`validate`] wraps the view in a [`BlockReader`] and
//! reads each needed sector exactly once: the boot sector, and for FAT32 the
//! declared FSInfo sector and the declared backup boot sector.
//!
//! The FAT variant is determined only from the calculated data-cluster count,
//! using the standard thresholds:
//!
//! - fewer than 4,085 clusters: FAT12;
//! - 4,085 through 65,524 clusters: FAT16;
//! - 65,525 or more clusters: FAT32.
//!
//! The BPB layout fields (`BPB_FATSz16`, `BPB_FATSz32` and `BPB_RootEntCnt`)
//! must then agree with that calculated variant. A volume whose BPB uses the
//! FAT32 layout but whose cluster count says FAT12 or FAT16 is rejected, and so
//! is a volume whose 16-bit layout produces a FAT32 cluster count. A non-zero
//! `BPB_FATSz16` selects the FAT12/FAT16 layout; in that layout bytes 36..51
//! are the extended boot parameters (drive number, boot signature, serial,
//! label and filesystem type) and are not read as FAT32 geometry fields.
//!
//! All geometry arithmetic is checked in `u64`. The parser allocates nothing,
//! uses no `unsafe`, and has no write path. It does not read FAT table
//! contents, directory entries or file data.
//!
//! Specification basis: *Microsoft Extensible Firmware Initiative FAT32 File
//! System Specification* (fatgen103, revision 1.03, 2000-12-11) and the
//! *Microsoft FAT Specification* (2005-08-31). The deliberate policy choices
//! and limits are recorded in `documentation/storage/FAT-VALIDATION.md`.

use crate::partition::{PartitionReadError, PartitionView};
use crate::{BlockDevice, BlockReader, Geometry, MAX_BLOCK_SIZE, ReadError};

/// Largest data-cluster count of a FAT12 volume.
const FAT12_MAX_CLUSTERS: u64 = 4_084;

/// Smallest data-cluster count of a FAT16 volume and largest of a FAT16 volume.
const FAT16_MIN_CLUSTERS: u64 = 4_085;
const FAT16_MAX_CLUSTERS: u64 = 65_524;

/// Smallest data-cluster count of a FAT32 volume.
const FAT32_MIN_CLUSTERS: u64 = 65_525;

/// Largest data-cluster count whose highest cluster number (count + 1) stays
/// below the reserved FAT32 cluster numbers 0x0fff_fff7 and above.
const FAT32_MAX_CLUSTERS: u64 = 0x0fff_fff5;

/// Largest cluster size accepted, in bytes.
///
/// The FAT specification lists sector-per-cluster values of 1 through 128, but
/// also states that a value that makes a cluster larger than 32 KiB should
/// never be used.
const MAX_CLUSTER_BYTES: u64 = 32 * 1024;

/// Sector number that marks an absent FSInfo sector in the FAT32 BPB.
const FSINFO_ABSENT_SECTOR: u16 = 0xffff;

/// FSInfo signature at offset 0.
const FSINFO_LEAD_SIGNATURE: u32 = 0x4161_5252;

/// FSInfo signature at offset 484.
const FSINFO_STRUCTURE_SIGNATURE: u32 = 0x6141_7272;

/// FSInfo signature at offset 508.
const FSINFO_TRAIL_SIGNATURE: u32 = 0xaa55_0000;

/// Value that marks an unknown FSInfo free count or next-free hint.
const FSINFO_UNKNOWN: u32 = 0xffff_ffff;

/// Supported FAT variants.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FatVariant {
    /// Fewer than 4,085 data clusters.
    Fat12,
    /// 4,085 through 65,524 data clusters.
    Fat16,
    /// 65,525 or more data clusters.
    Fat32,
}

impl FatVariant {
    /// Returns the specification name of the variant.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Fat12 => "FAT12",
            Self::Fat16 => "FAT16",
            Self::Fat32 => "FAT32",
        }
    }
}

/// Which metadata sector a read failure belongs to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FatReadRegion {
    /// The volume boot sector at partition-relative sector zero.
    BootSector,
    /// The declared FAT32 FSInfo sector.
    FsInfo,
    /// The declared FAT32 backup boot sector.
    BackupBootSector,
}

impl FatReadRegion {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::BootSector => "the volume boot sector",
            Self::FsInfo => "the FSInfo sector",
            Self::BackupBootSector => "the backup boot sector",
        }
    }
}

/// Which FSInfo signature did not match.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FsInfoSignatureField {
    /// The lead signature at offset 0.
    Lead,
    /// The structure signature at offset 484.
    Structure,
    /// The trail signature at offset 508.
    Trail,
}

/// Validation status of the FAT32 FSInfo sector.
///
/// `Valid` means the declared sector was read and its signatures and values
/// passed validation. The stored values are cached hints only; they are not
/// authority for the real free space.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FsInfoStatus {
    /// No FSInfo sector is declared, or the volume is not FAT32.
    Absent,
    /// The declared FSInfo sector was read and validated.
    Valid {
        /// Last known free cluster count, or `None` for the unknown sentinel.
        free_count: Option<u32>,
        /// Next-free cluster hint, or `None` for the unknown sentinel.
        next_free_cluster: Option<u32>,
    },
}

/// Validation status of the FAT32 backup boot sector.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupBootSectorStatus {
    /// No backup boot sector is declared, or the volume is not FAT32.
    Absent,
    /// The declared backup boot sector was read and matched the primary BPB.
    Valid {
        /// Partition-relative sector number of the validated backup.
        sector: u16,
    },
}

/// Read failure through the partition view.
///
/// The outer value is the block-reader result: either a request-policy error
/// or the transport error. The inner value is the partition-view error with
/// both the partition-relative and the absolute LBA. The original transport
/// error is kept unchanged in the innermost position.
pub type FatReadError<E> = ReadError<PartitionReadError<E>>;

/// Reasons FAT volume validation fails.
///
/// A read failure keeps the region, the partition-relative LBA, the absolute
/// LBA and the original transport error. Malformed disk data produces a
/// specific validation error and never a panic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FatError<E> {
    /// A metadata sector could not be read.
    Read {
        /// The metadata sector the read belongs to.
        region: FatReadRegion,
        /// The read failure with its LBAs and transport error.
        error: FatReadError<E>,
    },
    /// The boot-sector signature at offsets 510 and 511 is not 0x55AA.
    BootSectorSignature,
    /// `BPB_BytsPerSec` is not 512, 1024, 2048 or 4096.
    InvalidBytesPerSector {
        /// The value found in the BPB.
        bytes_per_sector: u16,
    },
    /// `BPB_BytsPerSec` differs from the partition device block size.
    SectorSizeMismatch {
        /// The value found in the BPB.
        boot_sector: u16,
        /// The logical block size of the partition view.
        device: u32,
    },
    /// `BPB_SecPerClus` is zero, not a power of two or above 128.
    InvalidSectorsPerCluster {
        /// The value found in the BPB.
        value: u8,
    },
    /// The product of bytes per sector and sectors per cluster is above
    /// 32 KiB.
    InvalidClusterSize {
        /// The bytes per sector used in the product.
        bytes_per_sector: u16,
        /// The sectors per cluster used in the product.
        sectors_per_cluster: u8,
    },
    /// `BPB_RsvdSecCnt` is zero.
    ReservedSectorsZero,
    /// `BPB_NumFATs` is zero or above the supported maximum of two.
    InvalidFatCount {
        /// The count found in the BPB.
        count: u8,
    },
    /// `BPB_RootEntCnt` is invalid for the selected layout.
    InvalidRootEntryCount {
        /// The count found in the BPB.
        count: u16,
    },
    /// `BPB_Media` is not 0xF0 and not in the range 0xF8 through 0xFF.
    InvalidMediaDescriptor {
        /// The value found in the BPB.
        value: u8,
    },
    /// Both total-sector fields are zero.
    ZeroTotalSectors,
    /// Both the 16-bit and 32-bit total-sector fields are non-zero.
    ContradictoryTotalSectors {
        /// The 16-bit field.
        total16: u16,
        /// The 32-bit field.
        total32: u32,
    },
    /// The FAT32 layout has a non-zero 16-bit total-sector field.
    Fat32TotalSectors16NonZero {
        /// The 16-bit field.
        total16: u16,
    },
    /// No FAT size is present (`BPB_FATSz16` and `BPB_FATSz32` are zero).
    ZeroFatSize,
    /// The BPB layout fields disagree with the calculated FAT variant.
    VariantLayoutMismatch {
        /// The variant calculated from the data-cluster count.
        calculated: FatVariant,
    },
    /// The declared volume is larger than the partition view.
    VolumeExceedsPartition {
        /// The declared total sectors.
        total_sectors: u64,
        /// The partition block count.
        partition_sectors: u64,
    },
    /// The reserved, FAT and root-directory regions do not fit in the volume.
    MetadataExceedsVolume {
        /// The sectors required before the data region.
        metadata_sectors: u64,
        /// The declared total sectors.
        total_sectors: u64,
    },
    /// The metadata regions consume the whole volume.
    DataRegionEmpty,
    /// The data region is smaller than one cluster.
    ZeroDataClusters {
        /// The number of data-region sectors.
        data_sectors: u64,
    },
    /// A checked geometry operation overflowed.
    ArithmeticOverflow,
    /// One FAT copy has fewer entries than the cluster range needs.
    InsufficientFatCapacity {
        /// Entries needed for clusters 0 through `cluster_count + 1`.
        required_entries: u64,
        /// Entries that fit in one FAT copy.
        capacity_entries: u64,
    },
    /// The FAT32 cluster count exceeds the 28-bit cluster-number limit.
    ClusterCountTooLarge {
        /// The calculated data-cluster count.
        cluster_count: u64,
    },
    /// FAT32 extended flags have reserved bits set.
    InvalidExtendedFlags {
        /// The value found in the BPB.
        value: u16,
    },
    /// FAT32 mirroring is disabled and the active FAT does not exist.
    InvalidActiveFat {
        /// The active FAT index from the extended flags.
        active_fat: u8,
        /// The declared FAT count.
        fat_count: u8,
    },
    /// The FAT32 filesystem version is not 0.0.
    UnsupportedFsVersion {
        /// The version found in the BPB.
        version: u16,
    },
    /// The FAT32 root cluster is outside the valid data-cluster range.
    InvalidRootCluster {
        /// The root cluster found in the BPB.
        root_cluster: u32,
        /// The calculated data-cluster count.
        cluster_count: u64,
    },
    /// The twelve FAT32 reserved BPB bytes are not all zero.
    Fat32ReservedNotZero,
    /// The declared FSInfo sector is outside the reserved region.
    InvalidFsInfoLocation {
        /// The declared sector number.
        sector: u16,
        /// The reserved-sector count.
        reserved_sectors: u16,
    },
    /// An FSInfo signature does not match.
    InvalidFsInfoSignature {
        /// The signature that failed.
        field: FsInfoSignatureField,
    },
    /// The FSInfo free-cluster count is above the volume cluster count.
    InvalidFsInfoFreeCount {
        /// The stored free-cluster count.
        free_count: u32,
        /// The calculated data-cluster count.
        cluster_count: u64,
    },
    /// The FSInfo next-free cluster is not a valid data-cluster number.
    InvalidFsInfoNextFree {
        /// The stored next-free cluster.
        next_free: u32,
        /// The calculated data-cluster count.
        cluster_count: u64,
    },
    /// The declared backup boot sector is outside the reserved region.
    InvalidBackupBootSectorLocation {
        /// The declared sector number.
        sector: u16,
        /// The reserved-sector count.
        reserved_sectors: u16,
    },
    /// The backup boot sector and FSInfo sector are the same sector.
    BackupBootSectorOverlapsFsInfo {
        /// The shared sector number.
        sector: u16,
    },
    /// The backup boot-sector signature at offsets 510 and 511 is not 0x55AA.
    BackupBootSectorSignature,
    /// A structural BPB field differs between the primary and backup sectors.
    BackupBpbMismatch,
}

impl<E> FatError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::Read { .. } => "a FAT metadata sector could not be read",
            Self::BootSectorSignature => "the FAT boot-sector signature is invalid",
            Self::InvalidBytesPerSector { .. } => "the FAT bytes-per-sector value is invalid",
            Self::SectorSizeMismatch { .. } => {
                "the FAT bytes-per-sector value differs from the device block size"
            }
            Self::InvalidSectorsPerCluster { .. } => "the FAT sectors-per-cluster value is invalid",
            Self::InvalidClusterSize { .. } => "the FAT cluster size is above 32 KiB",
            Self::ReservedSectorsZero => "the FAT reserved-sector count is zero",
            Self::InvalidFatCount { .. } => "the FAT copy count is invalid",
            Self::InvalidRootEntryCount { .. } => "the FAT root entry count is invalid",
            Self::InvalidMediaDescriptor { .. } => "the FAT media descriptor is invalid",
            Self::ZeroTotalSectors => "the FAT total-sector count is zero",
            Self::ContradictoryTotalSectors { .. } => "both FAT total-sector fields are non-zero",
            Self::Fat32TotalSectors16NonZero { .. } => {
                "the FAT32 16-bit total-sector field is not zero"
            }
            Self::ZeroFatSize => "the FAT size is zero",
            Self::VariantLayoutMismatch { .. } => {
                "the FAT layout fields do not match the calculated FAT variant"
            }
            Self::VolumeExceedsPartition { .. } => "the FAT volume is larger than its partition",
            Self::MetadataExceedsVolume { .. } => "the FAT metadata does not fit in the volume",
            Self::DataRegionEmpty => "the FAT volume has no data region",
            Self::ZeroDataClusters { .. } => "the FAT volume has no data clusters",
            Self::ArithmeticOverflow => "a FAT geometry calculation overflowed",
            Self::InsufficientFatCapacity { .. } => "a FAT copy cannot address every data cluster",
            Self::ClusterCountTooLarge { .. } => "the FAT32 cluster count is too large",
            Self::InvalidExtendedFlags { .. } => "the FAT32 extended flags are invalid",
            Self::InvalidActiveFat { .. } => "the FAT32 active FAT does not exist",
            Self::UnsupportedFsVersion { .. } => "the FAT32 filesystem version is not supported",
            Self::InvalidRootCluster { .. } => "the FAT32 root cluster is invalid",
            Self::Fat32ReservedNotZero => "the FAT32 reserved BPB bytes are not zero",
            Self::InvalidFsInfoLocation { .. } => "the FAT32 FSInfo sector location is invalid",
            Self::InvalidFsInfoSignature { .. } => "the FAT32 FSInfo signature is invalid",
            Self::InvalidFsInfoFreeCount { .. } => "the FAT32 FSInfo free count is invalid",
            Self::InvalidFsInfoNextFree { .. } => "the FAT32 FSInfo next-free cluster is invalid",
            Self::InvalidBackupBootSectorLocation { .. } => {
                "the FAT32 backup boot-sector location is invalid"
            }
            Self::BackupBootSectorOverlapsFsInfo { .. } => {
                "the FAT32 backup boot sector is the FSInfo sector"
            }
            Self::BackupBootSectorSignature => "the FAT32 backup boot-sector signature is invalid",
            Self::BackupBpbMismatch => "the FAT32 backup boot sector BPB differs from the primary",
        }
    }
}

/// A validated FAT volume.
///
/// The fields are private and only [`validate`] constructs this type, so a
/// value of this type is proof that the volume metadata passed validation. All
/// values are read-only through getters.
///
/// ```compile_fail
/// use nova_storage::fat::{BackupBootSectorStatus, FatVariant, FatVolume, FsInfoStatus};
///
/// // A struct literal must not compile: the fields are private.
/// let volume = FatVolume {
///     variant: FatVariant::Fat32,
///     bytes_per_sector: 512,
///     sectors_per_cluster: 1,
///     cluster_size_bytes: 512,
///     reserved_sector_count: 32,
///     fat_count: 2,
///     fat_size_sectors: 512,
///     total_sectors: 66_581,
///     root_entry_count: 0,
///     root_dir_sectors: 0,
///     first_fat_sector: 32,
///     first_root_dir_sector: None,
///     first_data_sector: 1_056,
///     data_sector_count: 65_525,
///     cluster_count: 65_525,
///     fat_entry_capacity: 65_536,
///     root_cluster: Some(2),
///     fsinfo: FsInfoStatus::Absent,
///     backup_boot_sector: BackupBootSectorStatus::Absent,
///     active_fat: None,
///     volume_serial: 0,
/// };
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FatVolume {
    variant: FatVariant,
    bytes_per_sector: u16,
    sectors_per_cluster: u8,
    cluster_size_bytes: u64,
    reserved_sector_count: u16,
    fat_count: u8,
    fat_size_sectors: u32,
    total_sectors: u64,
    root_entry_count: u16,
    root_dir_sectors: u64,
    first_fat_sector: u64,
    first_root_dir_sector: Option<u64>,
    first_data_sector: u64,
    data_sector_count: u64,
    cluster_count: u64,
    fat_entry_capacity: u64,
    root_cluster: Option<u32>,
    fsinfo: FsInfoStatus,
    backup_boot_sector: BackupBootSectorStatus,
    active_fat: Option<u8>,
    volume_serial: u32,
}

impl FatVolume {
    /// Returns the calculated FAT variant.
    pub const fn variant(&self) -> FatVariant {
        self.variant
    }

    /// Returns the logical sector size in bytes.
    pub const fn bytes_per_sector(&self) -> u16 {
        self.bytes_per_sector
    }

    /// Returns the number of sectors per cluster.
    pub const fn sectors_per_cluster(&self) -> u8 {
        self.sectors_per_cluster
    }

    /// Returns the cluster size in bytes.
    pub const fn cluster_size_bytes(&self) -> u64 {
        self.cluster_size_bytes
    }

    /// Returns the reserved-sector count.
    pub const fn reserved_sector_count(&self) -> u16 {
        self.reserved_sector_count
    }

    /// Returns the number of FAT copies.
    pub const fn fat_count(&self) -> u8 {
        self.fat_count
    }

    /// Returns the size of one FAT copy in sectors.
    pub const fn fat_size_sectors(&self) -> u32 {
        self.fat_size_sectors
    }

    /// Returns the declared total volume size in sectors.
    pub const fn total_sectors(&self) -> u64 {
        self.total_sectors
    }

    /// Returns the fixed root-directory entry count. Zero on FAT32.
    pub const fn root_entry_count(&self) -> u16 {
        self.root_entry_count
    }

    /// Returns the root-directory size in sectors. Zero on FAT32.
    pub const fn root_dir_sectors(&self) -> u64 {
        self.root_dir_sectors
    }

    /// Returns the first sector of the first FAT copy.
    pub const fn first_fat_sector(&self) -> u64 {
        self.first_fat_sector
    }

    /// Returns the first sector of the fixed root directory on FAT12 and
    /// FAT16, or `None` on FAT32 where the root directory is a cluster chain.
    pub const fn first_root_dir_sector(&self) -> Option<u64> {
        self.first_root_dir_sector
    }

    /// Returns the first sector of the data region.
    pub const fn first_data_sector(&self) -> u64 {
        self.first_data_sector
    }

    /// Returns the number of sectors in the data region.
    pub const fn data_sector_count(&self) -> u64 {
        self.data_sector_count
    }

    /// Returns the calculated number of data clusters.
    pub const fn cluster_count(&self) -> u64 {
        self.cluster_count
    }

    /// Returns how many entries fit in one FAT copy.
    ///
    /// FAT12 uses packed 12-bit entries, FAT16 uses 16-bit entries and FAT32
    /// uses 32-bit entries. The reserved upper four bits of a FAT32 entry are
    /// not interpreted in this milestone.
    pub const fn fat_entry_capacity(&self) -> u64 {
        self.fat_entry_capacity
    }

    /// Returns the FAT32 root-directory starting cluster, or `None` on FAT12
    /// and FAT16.
    pub const fn root_cluster(&self) -> Option<u32> {
        self.root_cluster
    }

    /// Returns the FSInfo validation status.
    pub const fn fsinfo_status(&self) -> FsInfoStatus {
        self.fsinfo
    }

    /// Returns the backup boot-sector validation status.
    pub const fn backup_boot_sector_status(&self) -> BackupBootSectorStatus {
        self.backup_boot_sector
    }

    /// Returns the active FAT when FAT32 mirroring is disabled and the index
    /// is valid. Returns `None` when mirroring is enabled, when the volume is
    /// not FAT32, or when the active-FAT bits are present but ignored because
    /// mirroring is enabled.
    pub const fn active_fat(&self) -> Option<u8> {
        self.active_fat
    }

    /// Returns the BPB volume serial, or zero when the extended boot
    /// signature (`0x29`) is absent. Used as part of the stable volume ID,
    /// never as the only identity.
    pub const fn volume_serial(&self) -> u32 {
        self.volume_serial
    }
}

/// A reader adapter that lets [`BlockReader`] borrow a [`PartitionView`].
struct ViewDevice<'a, D: BlockDevice> {
    view: &'a mut PartitionView<D>,
}

impl<D: BlockDevice> BlockDevice for ViewDevice<'_, D> {
    type Error = PartitionReadError<D::Error>;

    fn geometry(&self) -> Geometry {
        self.view.geometry()
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        self.view.read_block(lba, buffer)
    }
}

// BlockDevice tests request up to 8-byte alignment. A power-of-two
// request above 8 is allowed by the trait, so keep this internal buffer at
// the conventional 8-byte alignment instead of a page alignment that would
// realign the whole user stack frame.
#[repr(align(8))]
struct BlockBuffer([u8; MAX_BLOCK_SIZE]);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Layout {
    variant: FatVariant,
    root_dir_sectors: u64,
    first_fat_sector: u64,
    first_root_dir_sector: Option<u64>,
    first_data_sector: u64,
    data_sector_count: u64,
    cluster_count: u64,
    cluster_size_bytes: u64,
    fat_entry_capacity: u64,
}

/// Validates the FAT volume exposed by one parser-validated partition view.
///
/// The parser reads partition-relative sectors through a [`BlockReader`] over
/// the view. It reads the boot sector once, and on FAT32 it reads the declared
/// FSInfo sector and backup boot sector once when they are present. Each
/// sector is read at most once.
///
/// A valid volume returns a [`FatVolume`]. Any structural error returns a
/// [`FatError`] and no volume value. An unreadable sector returns the original
/// transport error with the region, the partition-relative LBA and the
/// absolute LBA.
#[inline(never)]
pub fn validate<D: BlockDevice>(
    view: &mut PartitionView<D>,
) -> Result<FatVolume, FatError<D::Error>> {
    let geometry = view.geometry();
    let block_size = geometry.block_size();
    let partition_blocks = geometry.block_count();

    let mut reader = BlockReader::new(ViewDevice { view });
    let mut block_buffer = BlockBuffer([0u8; MAX_BLOCK_SIZE]);

    read_sector(
        &mut reader,
        0,
        FatReadRegion::BootSector,
        &mut block_buffer.0[..block_size],
    )?;

    let mut boot = [0u8; 512];
    boot.copy_from_slice(&block_buffer.0[..512]);

    if boot[510] != 0x55 || boot[511] != 0xaa {
        return Err(FatError::BootSectorSignature);
    }

    let bytes_per_sector = read_u16(&boot, 11);

    if !matches!(bytes_per_sector, 512 | 1024 | 2048 | 4096) {
        return Err(FatError::InvalidBytesPerSector { bytes_per_sector });
    }

    if u32::from(bytes_per_sector) != block_size as u32 {
        return Err(FatError::SectorSizeMismatch {
            boot_sector: bytes_per_sector,
            device: block_size as u32,
        });
    }

    let sectors_per_cluster = boot[13];

    if sectors_per_cluster == 0
        || !sectors_per_cluster.is_power_of_two()
        || sectors_per_cluster > 128
    {
        return Err(FatError::InvalidSectorsPerCluster {
            value: sectors_per_cluster,
        });
    }

    let cluster_size_bytes = u64::from(bytes_per_sector)
        .checked_mul(u64::from(sectors_per_cluster))
        .ok_or(FatError::ArithmeticOverflow)?;

    if cluster_size_bytes > MAX_CLUSTER_BYTES {
        return Err(FatError::InvalidClusterSize {
            bytes_per_sector,
            sectors_per_cluster,
        });
    }

    let reserved_sector_count = read_u16(&boot, 14);

    if reserved_sector_count == 0 {
        return Err(FatError::ReservedSectorsZero);
    }

    let fat_count = boot[16];

    if fat_count == 0 || fat_count > 2 {
        return Err(FatError::InvalidFatCount { count: fat_count });
    }

    let root_entry_count = read_u16(&boot, 17);
    let total16 = read_u16(&boot, 19);
    let media = boot[21];

    if media != 0xf0 && media < 0xf8 {
        return Err(FatError::InvalidMediaDescriptor { value: media });
    }

    let fat16 = read_u16(&boot, 22);
    let total32 = read_u32(&boot, 32);
    let layout_fat32 = fat16 == 0;
    // In the FAT12/FAT16 layout, bytes 36..51 hold the extended boot
    // parameters, not FAT32 fields. Reading BPB_FATSz32 there would treat the
    // boot signature and volume serial as a FAT size.
    let fat32 = if layout_fat32 { read_u32(&boot, 36) } else { 0 };
    let ext_flags = if layout_fat32 { read_u16(&boot, 40) } else { 0 };
    let fs_version = if layout_fat32 { read_u16(&boot, 42) } else { 0 };
    let root_cluster = if layout_fat32 { read_u32(&boot, 44) } else { 0 };
    let fsinfo_sector = if layout_fat32 { read_u16(&boot, 48) } else { 0 };
    let backup_sector = if layout_fat32 { read_u16(&boot, 50) } else { 0 };

    if layout_fat32 && fat32 == 0 {
        return Err(FatError::ZeroFatSize);
    }

    let fat_size_sectors = if layout_fat32 {
        fat32
    } else {
        u32::from(fat16)
    };

    if total16 == 0 && total32 == 0 {
        return Err(FatError::ZeroTotalSectors);
    }

    if total16 != 0 && total32 != 0 {
        return Err(FatError::ContradictoryTotalSectors { total16, total32 });
    }

    if layout_fat32 && total16 != 0 {
        return Err(FatError::Fat32TotalSectors16NonZero { total16 });
    }

    let total_sectors = if total16 != 0 {
        u64::from(total16)
    } else {
        u64::from(total32)
    };

    if layout_fat32 {
        if root_entry_count != 0 {
            return Err(FatError::InvalidRootEntryCount {
                count: root_entry_count,
            });
        }
    } else {
        if root_entry_count == 0 {
            return Err(FatError::InvalidRootEntryCount {
                count: root_entry_count,
            });
        }

        let root_bytes = u32::from(root_entry_count)
            .checked_mul(32)
            .ok_or(FatError::ArithmeticOverflow)?;

        if !root_bytes.is_multiple_of(u32::from(bytes_per_sector)) {
            return Err(FatError::InvalidRootEntryCount {
                count: root_entry_count,
            });
        }
    }

    let layout = compute_layout::<D::Error>(&LayoutInputs {
        bytes_per_sector: u64::from(bytes_per_sector),
        sectors_per_cluster: u64::from(sectors_per_cluster),
        reserved_sectors: u64::from(reserved_sector_count),
        fat_count: u64::from(fat_count),
        root_entries: u64::from(root_entry_count),
        fat_size_sectors: u64::from(fat_size_sectors),
        total_sectors,
        partition_blocks,
        layout_fat32,
    })?;

    let mut active_fat = None;
    let mut root_cluster_result = None;
    let mut fsinfo_status = FsInfoStatus::Absent;
    let mut backup_status = BackupBootSectorStatus::Absent;

    if layout.variant == FatVariant::Fat32 {
        if ext_flags & 0xff70 != 0 {
            return Err(FatError::InvalidExtendedFlags { value: ext_flags });
        }

        if ext_flags & 0x0080 != 0 {
            let active = (ext_flags & 0x000f) as u8;

            if u16::from(active) >= u16::from(fat_count) {
                return Err(FatError::InvalidActiveFat {
                    active_fat: active,
                    fat_count,
                });
            }

            active_fat = Some(active);
        }

        if fs_version != 0 {
            return Err(FatError::UnsupportedFsVersion {
                version: fs_version,
            });
        }

        let max_cluster = layout
            .cluster_count
            .checked_add(1)
            .ok_or(FatError::ArithmeticOverflow)?;

        if root_cluster < 2 || u64::from(root_cluster) > max_cluster {
            return Err(FatError::InvalidRootCluster {
                root_cluster,
                cluster_count: layout.cluster_count,
            });
        }

        root_cluster_result = Some(root_cluster);

        if boot[52..64].iter().any(|byte| *byte != 0) {
            return Err(FatError::Fat32ReservedNotZero);
        }

        let mut fsinfo_present_sector = None;

        if fsinfo_sector != FSINFO_ABSENT_SECTOR {
            if fsinfo_sector == 0 || fsinfo_sector >= reserved_sector_count {
                return Err(FatError::InvalidFsInfoLocation {
                    sector: fsinfo_sector,
                    reserved_sectors: reserved_sector_count,
                });
            }

            fsinfo_present_sector = Some(fsinfo_sector);

            read_sector(
                &mut reader,
                u64::from(fsinfo_sector),
                FatReadRegion::FsInfo,
                &mut block_buffer.0[..block_size],
            )?;

            let fsinfo = &block_buffer.0[..512];

            if read_u32(fsinfo, 0) != FSINFO_LEAD_SIGNATURE {
                return Err(FatError::InvalidFsInfoSignature {
                    field: FsInfoSignatureField::Lead,
                });
            }

            if read_u32(fsinfo, 484) != FSINFO_STRUCTURE_SIGNATURE {
                return Err(FatError::InvalidFsInfoSignature {
                    field: FsInfoSignatureField::Structure,
                });
            }

            if read_u32(fsinfo, 508) != FSINFO_TRAIL_SIGNATURE {
                return Err(FatError::InvalidFsInfoSignature {
                    field: FsInfoSignatureField::Trail,
                });
            }

            let raw_free = read_u32(fsinfo, 488);
            let free_count = if raw_free == FSINFO_UNKNOWN {
                None
            } else {
                if u64::from(raw_free) > layout.cluster_count {
                    return Err(FatError::InvalidFsInfoFreeCount {
                        free_count: raw_free,
                        cluster_count: layout.cluster_count,
                    });
                }

                Some(raw_free)
            };

            let raw_next = read_u32(fsinfo, 492);
            let next_free_cluster = if raw_next == FSINFO_UNKNOWN {
                None
            } else {
                if raw_next < 2 || u64::from(raw_next) > max_cluster {
                    return Err(FatError::InvalidFsInfoNextFree {
                        next_free: raw_next,
                        cluster_count: layout.cluster_count,
                    });
                }

                Some(raw_next)
            };

            fsinfo_status = FsInfoStatus::Valid {
                free_count,
                next_free_cluster,
            };
        }

        if backup_sector != 0 && backup_sector != FSINFO_ABSENT_SECTOR {
            if backup_sector >= reserved_sector_count {
                return Err(FatError::InvalidBackupBootSectorLocation {
                    sector: backup_sector,
                    reserved_sectors: reserved_sector_count,
                });
            }

            if fsinfo_present_sector == Some(backup_sector) {
                return Err(FatError::BackupBootSectorOverlapsFsInfo {
                    sector: backup_sector,
                });
            }

            read_sector(
                &mut reader,
                u64::from(backup_sector),
                FatReadRegion::BackupBootSector,
                &mut block_buffer.0[..block_size],
            )?;

            let backup = &block_buffer.0[..512];

            if backup[510] != 0x55 || backup[511] != 0xaa {
                return Err(FatError::BackupBootSectorSignature);
            }

            if boot[11..64] != backup[11..64] {
                return Err(FatError::BackupBpbMismatch);
            }

            backup_status = BackupBootSectorStatus::Valid {
                sector: backup_sector,
            };
        }
    }

    let volume_serial = if layout.variant == FatVariant::Fat32 {
        if boot[66] == 0x29 {
            read_u32(&boot, 67)
        } else {
            0
        }
    } else if boot[38] == 0x29 {
        read_u32(&boot, 39)
    } else {
        0
    };

    Ok(FatVolume {
        variant: layout.variant,
        bytes_per_sector,
        sectors_per_cluster,
        cluster_size_bytes: layout.cluster_size_bytes,
        reserved_sector_count,
        fat_count,
        fat_size_sectors,
        total_sectors,
        root_entry_count,
        root_dir_sectors: layout.root_dir_sectors,
        first_fat_sector: layout.first_fat_sector,
        first_root_dir_sector: layout.first_root_dir_sector,
        first_data_sector: layout.first_data_sector,
        data_sector_count: layout.data_sector_count,
        cluster_count: layout.cluster_count,
        fat_entry_capacity: layout.fat_entry_capacity,
        root_cluster: root_cluster_result,
        fsinfo: fsinfo_status,
        backup_boot_sector: backup_status,
        active_fat,
        volume_serial,
    })
}

/// Widened BPB values used by the checked geometry calculation.
struct LayoutInputs {
    bytes_per_sector: u64,
    sectors_per_cluster: u64,
    reserved_sectors: u64,
    fat_count: u64,
    root_entries: u64,
    fat_size_sectors: u64,
    total_sectors: u64,
    partition_blocks: u64,
    layout_fat32: bool,
}

/// Calculates and validates the FAT geometry with checked `u64` arithmetic.
///
/// The caller has already checked the fixed BPB field ranges. This function
/// keeps every disk-derived multiplication and addition checked so an extreme
/// value can never wrap into an apparently valid geometry.
fn compute_layout<E>(inputs: &LayoutInputs) -> Result<Layout, FatError<E>> {
    let bytes_per_sector = inputs.bytes_per_sector;
    let sectors_per_cluster = inputs.sectors_per_cluster;
    let reserved_sectors = inputs.reserved_sectors;
    let fat_count = inputs.fat_count;
    let root_entries = inputs.root_entries;
    let fat_size_sectors = inputs.fat_size_sectors;
    let total_sectors = inputs.total_sectors;
    let partition_blocks = inputs.partition_blocks;
    let layout_fat32 = inputs.layout_fat32;
    let root_bytes = root_entries
        .checked_mul(32)
        .ok_or(FatError::ArithmeticOverflow)?;
    let sector_rounding = bytes_per_sector
        .checked_sub(1)
        .ok_or(FatError::ArithmeticOverflow)?;
    let root_dir_sectors = root_bytes
        .checked_add(sector_rounding)
        .ok_or(FatError::ArithmeticOverflow)?
        .checked_div(bytes_per_sector)
        .ok_or(FatError::ArithmeticOverflow)?;
    let fat_region_sectors = fat_count
        .checked_mul(fat_size_sectors)
        .ok_or(FatError::ArithmeticOverflow)?;
    let fat_region_end = reserved_sectors
        .checked_add(fat_region_sectors)
        .ok_or(FatError::ArithmeticOverflow)?;
    let metadata_sectors = fat_region_end
        .checked_add(root_dir_sectors)
        .ok_or(FatError::ArithmeticOverflow)?;

    if total_sectors > partition_blocks {
        return Err(FatError::VolumeExceedsPartition {
            total_sectors,
            partition_sectors: partition_blocks,
        });
    }

    if metadata_sectors > total_sectors {
        return Err(FatError::MetadataExceedsVolume {
            metadata_sectors,
            total_sectors,
        });
    }

    if metadata_sectors == total_sectors {
        return Err(FatError::DataRegionEmpty);
    }

    let data_sector_count = total_sectors
        .checked_sub(metadata_sectors)
        .ok_or(FatError::ArithmeticOverflow)?;
    let cluster_count = data_sector_count
        .checked_div(sectors_per_cluster)
        .ok_or(FatError::ArithmeticOverflow)?;

    if cluster_count == 0 {
        return Err(FatError::ZeroDataClusters {
            data_sectors: data_sector_count,
        });
    }

    let variant = if cluster_count <= FAT12_MAX_CLUSTERS {
        FatVariant::Fat12
    } else if cluster_count <= FAT16_MAX_CLUSTERS {
        FatVariant::Fat16
    } else {
        FatVariant::Fat32
    };

    if layout_fat32 {
        if variant != FatVariant::Fat32 {
            return Err(FatError::VariantLayoutMismatch {
                calculated: variant,
            });
        }
    } else if variant == FatVariant::Fat32 {
        return Err(FatError::VariantLayoutMismatch {
            calculated: variant,
        });
    }

    if variant == FatVariant::Fat32 && cluster_count > FAT32_MAX_CLUSTERS {
        return Err(FatError::ClusterCountTooLarge { cluster_count });
    }

    let cluster_size_bytes = bytes_per_sector
        .checked_mul(sectors_per_cluster)
        .ok_or(FatError::ArithmeticOverflow)?;
    let fat_bytes = fat_size_sectors
        .checked_mul(bytes_per_sector)
        .ok_or(FatError::ArithmeticOverflow)?;
    let required_entries = cluster_count
        .checked_add(2)
        .ok_or(FatError::ArithmeticOverflow)?;
    let capacity_entries = match variant {
        FatVariant::Fat12 => {
            fat_bytes
                .checked_mul(2)
                .ok_or(FatError::ArithmeticOverflow)?
                / 3
        }
        FatVariant::Fat16 => fat_bytes / 2,
        FatVariant::Fat32 => fat_bytes / 4,
    };

    if capacity_entries < required_entries {
        return Err(FatError::InsufficientFatCapacity {
            required_entries,
            capacity_entries,
        });
    }

    let first_root_dir_sector = if variant == FatVariant::Fat32 {
        None
    } else {
        Some(fat_region_end)
    };

    Ok(Layout {
        variant,
        root_dir_sectors,
        first_fat_sector: reserved_sectors,
        first_root_dir_sector,
        first_data_sector: metadata_sectors,
        data_sector_count,
        cluster_count,
        cluster_size_bytes,
        fat_entry_capacity: capacity_entries,
    })
}

fn read_sector<D: BlockDevice>(
    reader: &mut BlockReader<ViewDevice<'_, D>>,
    lba: u64,
    region: FatReadRegion,
    buffer: &mut [u8],
) -> Result<(), FatError<D::Error>> {
    reader
        .read_blocks(lba, buffer)
        .map_err(|error| FatError::Read { region, error })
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

// Keep the threshold constants linked to one another: the first FAT16 cluster
// count is exactly one above the last FAT12 count, and the first FAT32 count
// is exactly one above the last FAT16 count.
const _: () = {
    assert!(FAT16_MIN_CLUSTERS == FAT12_MAX_CLUSTERS + 1);
    assert!(FAT32_MIN_CLUSTERS == FAT16_MAX_CLUSTERS + 1);
};

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpt::test_entry;
    use crate::partition::PartitionView;
    use crate::{BlockDevice, BlockReader};
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;
    use std::vec;
    use std::vec::Vec;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TestError {
        Transport,
    }

    struct TestDevice {
        geometry: Geometry,
        blocks: BTreeMap<u64, Vec<u8>>,
        reads: Rc<RefCell<Vec<u64>>>,
        fail_at: Option<u64>,
    }

    impl TestDevice {
        fn new(block_size: usize, block_count: u64) -> Self {
            Self {
                geometry: Geometry::new(block_size, block_count, 128, 1).expect("valid geometry"),
                blocks: BTreeMap::new(),
                reads: Rc::new(RefCell::new(Vec::new())),
                fail_at: None,
            }
        }

        fn put(&mut self, lba: u64, data: &[u8]) {
            let size = self.geometry.block_size();
            let mut block = vec![0; size];
            let length = data.len().min(size);
            block[..length].copy_from_slice(&data[..length]);
            self.blocks.insert(lba, block);
        }
    }

    impl BlockDevice for TestDevice {
        type Error = TestError;

        fn geometry(&self) -> Geometry {
            self.geometry
        }

        fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
            self.reads.borrow_mut().push(lba);

            if self.fail_at == Some(lba) {
                return Err(TestError::Transport);
            }

            if buffer.len() != self.geometry.block_size() {
                return Err(TestError::Transport);
            }

            match self.blocks.get(&lba) {
                Some(block) => buffer.copy_from_slice(block),
                None => buffer.fill(0),
            }

            Ok(())
        }
    }

    #[derive(Clone, Copy)]
    struct Bpb {
        bytes_per_sector: u16,
        sectors_per_cluster: u8,
        reserved_sectors: u16,
        fat_count: u8,
        root_entries: u16,
        total16: u16,
        media: u8,
        fat16: u16,
        total32: u32,
        fat32: u32,
        ext_flags: u16,
        fs_version: u16,
        root_cluster: u32,
        fsinfo_sector: u16,
        backup_sector: u16,
    }

    const FAT12_BPB: Bpb = Bpb {
        bytes_per_sector: 512,
        sectors_per_cluster: 1,
        reserved_sectors: 1,
        fat_count: 2,
        root_entries: 224,
        total16: 64,
        media: 0xf8,
        fat16: 1,
        total32: 0,
        fat32: 0,
        ext_flags: 0,
        fs_version: 0,
        root_cluster: 0,
        fsinfo_sector: 0,
        backup_sector: 0,
    };

    const FAT16_BPB: Bpb = Bpb {
        bytes_per_sector: 512,
        sectors_per_cluster: 1,
        reserved_sectors: 1,
        fat_count: 2,
        root_entries: 512,
        total16: 4163,
        media: 0xf8,
        fat16: 17,
        total32: 0,
        fat32: 0,
        ext_flags: 0,
        fs_version: 0,
        root_cluster: 0,
        fsinfo_sector: 0,
        backup_sector: 0,
    };

    const FAT32_BPB: Bpb = Bpb {
        bytes_per_sector: 512,
        sectors_per_cluster: 1,
        reserved_sectors: 32,
        fat_count: 2,
        root_entries: 0,
        total16: 0,
        media: 0xf8,
        fat16: 0,
        total32: 66581,
        fat32: 512,
        ext_flags: 0,
        fs_version: 0,
        root_cluster: 2,
        fsinfo_sector: 1,
        backup_sector: 6,
    };

    const SECTOR_BYTES: usize = 512;
    const PARTITION_START: u64 = 34;

    fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn boot_sector(bpb: &Bpb) -> Vec<u8> {
        let mut bytes = vec![0; usize::from(bpb.bytes_per_sector)];
        bytes[0] = 0xeb;
        bytes[1] = 0x3c;
        bytes[2] = 0x90;
        bytes[3..11].copy_from_slice(b"MSWIN4.1");
        write_u16(&mut bytes, 11, bpb.bytes_per_sector);
        bytes[13] = bpb.sectors_per_cluster;
        write_u16(&mut bytes, 14, bpb.reserved_sectors);
        bytes[16] = bpb.fat_count;
        write_u16(&mut bytes, 17, bpb.root_entries);
        write_u16(&mut bytes, 19, bpb.total16);
        bytes[21] = bpb.media;
        write_u16(&mut bytes, 22, bpb.fat16);
        write_u16(&mut bytes, 24, 63);
        write_u16(&mut bytes, 26, 255);
        write_u32(&mut bytes, 28, 0);
        write_u32(&mut bytes, 32, bpb.total32);
        write_u32(&mut bytes, 36, bpb.fat32);
        write_u16(&mut bytes, 40, bpb.ext_flags);
        write_u16(&mut bytes, 42, bpb.fs_version);
        write_u32(&mut bytes, 44, bpb.root_cluster);
        write_u16(&mut bytes, 48, bpb.fsinfo_sector);
        write_u16(&mut bytes, 50, bpb.backup_sector);
        bytes[510] = 0x55;
        bytes[511] = 0xaa;
        bytes
    }

    fn fsinfo_sector(block_size: usize, free_count: u32, next_free: u32) -> Vec<u8> {
        let mut bytes = vec![0; block_size];
        write_u32(&mut bytes, 0, FSINFO_LEAD_SIGNATURE);
        write_u32(&mut bytes, 484, FSINFO_STRUCTURE_SIGNATURE);
        write_u32(&mut bytes, 488, free_count);
        write_u32(&mut bytes, 492, next_free);
        write_u32(&mut bytes, 508, FSINFO_TRAIL_SIGNATURE);
        bytes
    }

    fn total_of(bpb: &Bpb) -> u64 {
        if bpb.total16 != 0 {
            u64::from(bpb.total16)
        } else {
            u64::from(bpb.total32)
        }
    }

    struct Scenario {
        bpb: Bpb,
        block_size: usize,
        partition_start: u64,
        partition_blocks: u64,
        boot: Vec<u8>,
        fsinfo: Option<Vec<u8>>,
        backup: Option<Vec<u8>>,
        fail_at: Option<u64>,
    }

    impl Scenario {
        fn new(bpb: Bpb) -> Self {
            let block_size = usize::from(bpb.bytes_per_sector);
            let total = total_of(&bpb);
            let partition_blocks = if total == 0 { 64 } else { total };
            let boot = boot_sector(&bpb);
            let fat32_layout = bpb.fat16 == 0 && bpb.fat32 != 0;
            let fsinfo = if fat32_layout
                && bpb.fsinfo_sector != 0
                && bpb.fsinfo_sector != FSINFO_ABSENT_SECTOR
            {
                Some(fsinfo_sector(block_size, 100, 2))
            } else {
                None
            };
            let backup = if fat32_layout
                && bpb.backup_sector != 0
                && bpb.backup_sector != FSINFO_ABSENT_SECTOR
            {
                Some(boot.clone())
            } else {
                None
            };

            Self {
                bpb,
                block_size,
                partition_start: PARTITION_START,
                partition_blocks,
                boot,
                fsinfo,
                backup,
                fail_at: None,
            }
        }

        fn run(&self) -> (Result<FatVolume, FatError<TestError>>, Vec<u64>) {
            let device_blocks = self.partition_start + self.partition_blocks;
            let mut device = TestDevice::new(self.block_size, device_blocks);
            device.put(self.partition_start, &self.boot);

            if let Some(fsinfo) = &self.fsinfo {
                device.put(
                    self.partition_start + u64::from(self.bpb.fsinfo_sector),
                    fsinfo,
                );
            }

            if let Some(backup) = &self.backup {
                let lba = self.partition_start + u64::from(self.bpb.backup_sector);

                // When the FSInfo and backup sectors collide, keep the FSInfo
                // bytes: the parser validates FSInfo before the overlap check.
                if !device.blocks.contains_key(&lba) {
                    device.put(lba, backup);
                }
            }

            device.fail_at = self.fail_at;
            let reads = Rc::clone(&device.reads);
            let entry = test_entry(
                0,
                self.partition_start,
                self.partition_start + self.partition_blocks - 1,
            );
            let mut view = PartitionView::new(device, &entry).expect("valid partition view");
            let result = validate(&mut view);
            let seen = reads.borrow().clone();

            (result, seen)
        }
    }

    fn error_of(scenario: &Scenario) -> FatError<TestError> {
        let (result, _reads) = scenario.run();

        match result {
            Err(error) => error,
            Ok(_) => panic!("the volume was accepted"),
        }
    }

    fn volume_of(scenario: &Scenario) -> (FatVolume, Vec<u64>) {
        let (result, reads) = scenario.run();

        match result {
            Ok(volume) => (volume, reads),
            Err(error) => panic!("the volume was rejected: {error:?}"),
        }
    }

    fn reads_with_rejected(scenario: &Scenario) -> (FatError<TestError>, Vec<u64>) {
        let (result, reads) = scenario.run();

        match result {
            Err(error) => (error, reads),
            Ok(_) => panic!("the volume was accepted"),
        }
    }

    fn changed_bpb(base: Bpb, change: impl FnOnce(&mut Bpb)) -> Bpb {
        let mut bpb = base;
        change(&mut bpb);
        bpb
    }

    #[test]
    fn accepts_fat12_and_reports_geometry() {
        let (volume, reads) = volume_of(&Scenario::new(FAT12_BPB));

        assert_eq!(volume.variant(), FatVariant::Fat12);
        assert_eq!(volume.variant().name(), "FAT12");
        assert_eq!(volume.bytes_per_sector(), 512);
        assert_eq!(volume.sectors_per_cluster(), 1);
        assert_eq!(volume.cluster_size_bytes(), 512);
        assert_eq!(volume.reserved_sector_count(), 1);
        assert_eq!(volume.fat_count(), 2);
        assert_eq!(volume.fat_size_sectors(), 1);
        assert_eq!(volume.total_sectors(), 64);
        assert_eq!(volume.root_entry_count(), 224);
        assert_eq!(volume.root_dir_sectors(), 14);
        assert_eq!(volume.first_fat_sector(), 1);
        assert_eq!(volume.first_root_dir_sector(), Some(3));
        assert_eq!(volume.first_data_sector(), 17);
        assert_eq!(volume.data_sector_count(), 47);
        assert_eq!(volume.cluster_count(), 47);
        assert_eq!(volume.fat_entry_capacity(), 341);
        assert_eq!(volume.root_cluster(), None);
        assert_eq!(volume.fsinfo_status(), FsInfoStatus::Absent);
        assert_eq!(
            volume.backup_boot_sector_status(),
            BackupBootSectorStatus::Absent
        );
        assert_eq!(volume.active_fat(), None);
        assert_eq!(reads, std::vec![PARTITION_START]);
    }

    #[test]
    fn accepts_fat12_with_one_fat_copy() {
        let bpb = changed_bpb(FAT12_BPB, |value| value.fat_count = 1);
        let (volume, _reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(volume.variant(), FatVariant::Fat12);
        assert_eq!(volume.fat_count(), 1);
        assert_eq!(volume.first_root_dir_sector(), Some(2));
        assert_eq!(volume.first_data_sector(), 16);
        assert_eq!(volume.data_sector_count(), 48);
        assert_eq!(volume.cluster_count(), 48);
        assert_eq!(volume.fat_entry_capacity(), 341);
    }

    #[test]
    fn accepts_fat16_and_reports_geometry() {
        let (volume, reads) = volume_of(&Scenario::new(FAT16_BPB));

        assert_eq!(volume.variant(), FatVariant::Fat16);
        assert_eq!(volume.variant().name(), "FAT16");
        assert_eq!(volume.bytes_per_sector(), 512);
        assert_eq!(volume.sectors_per_cluster(), 1);
        assert_eq!(volume.cluster_size_bytes(), 512);
        assert_eq!(volume.reserved_sector_count(), 1);
        assert_eq!(volume.fat_count(), 2);
        assert_eq!(volume.fat_size_sectors(), 17);
        assert_eq!(volume.total_sectors(), 4163);
        assert_eq!(volume.root_entry_count(), 512);
        assert_eq!(volume.root_dir_sectors(), 32);
        assert_eq!(volume.first_fat_sector(), 1);
        assert_eq!(volume.first_root_dir_sector(), Some(35));
        assert_eq!(volume.first_data_sector(), 67);
        assert_eq!(volume.data_sector_count(), 4096);
        assert_eq!(volume.cluster_count(), 4096);
        assert_eq!(volume.fat_entry_capacity(), 4352);
        assert_eq!(volume.root_cluster(), None);
        assert_eq!(volume.fsinfo_status(), FsInfoStatus::Absent);
        assert_eq!(
            volume.backup_boot_sector_status(),
            BackupBootSectorStatus::Absent
        );
        assert_eq!(volume.active_fat(), None);
        assert_eq!(reads, std::vec![PARTITION_START]);
    }

    #[test]
    fn accepts_fat16_with_total_sectors_in_the_32_bit_field() {
        let bpb = changed_bpb(FAT16_BPB, |value| {
            value.total16 = 0;
            value.total32 = 4163;
        });
        let (volume, _reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(volume.variant(), FatVariant::Fat16);
        assert_eq!(volume.total_sectors(), 4163);
        assert_eq!(volume.data_sector_count(), 4096);
        assert_eq!(volume.cluster_count(), 4096);
    }

    #[test]
    fn accepts_fat16_with_one_fat_copy() {
        let bpb = changed_bpb(FAT16_BPB, |value| value.fat_count = 1);
        let (volume, _reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(volume.variant(), FatVariant::Fat16);
        assert_eq!(volume.fat_count(), 1);
        assert_eq!(volume.first_root_dir_sector(), Some(18));
        assert_eq!(volume.first_data_sector(), 50);
        assert_eq!(volume.data_sector_count(), 4113);
        assert_eq!(volume.cluster_count(), 4113);
        assert_eq!(volume.fat_entry_capacity(), 4352);
    }

    #[test]
    fn volume_serial_requires_extended_boot_signature() {
        let mut fat12 = Scenario::new(FAT12_BPB);
        write_u32(&mut fat12.boot, 39, 0x0102_0304);
        let (volume, _reads) = volume_of(&fat12);
        assert_eq!(volume.volume_serial(), 0);
        fat12.boot[38] = 0x29;
        write_u32(&mut fat12.boot, 39, 0x0102_0304);
        let (volume, _reads) = volume_of(&fat12);
        assert_eq!(volume.volume_serial(), 0x0102_0304);

        let mut fat16 = Scenario::new(FAT16_BPB);
        write_u32(&mut fat16.boot, 39, 0x1234_5678);
        let (volume, _reads) = volume_of(&fat16);
        assert_eq!(volume.volume_serial(), 0);
        fat16.boot[38] = 0x29;
        write_u32(&mut fat16.boot, 39, 0x1234_5678);
        let (volume, _reads) = volume_of(&fat16);
        assert_eq!(volume.volume_serial(), 0x1234_5678);

        let mut fat32 = Scenario::new(FAT32_BPB);
        write_u32(&mut fat32.boot, 67, 0xdead_beef);
        let (volume, _reads) = volume_of(&fat32);
        assert_eq!(volume.volume_serial(), 0);
        fat32.boot[66] = 0x29;
        write_u32(&mut fat32.boot, 67, 0xdead_beef);
        let (volume, _reads) = volume_of(&fat32);
        assert_eq!(volume.volume_serial(), 0xdead_beef);
    }

    #[test]
    fn accepts_fat32_with_fsinfo_and_backup_boot_sector() {
        let (volume, reads) = volume_of(&Scenario::new(FAT32_BPB));

        assert_eq!(volume.variant(), FatVariant::Fat32);
        assert_eq!(volume.variant().name(), "FAT32");
        assert_eq!(volume.bytes_per_sector(), 512);
        assert_eq!(volume.sectors_per_cluster(), 1);
        assert_eq!(volume.cluster_size_bytes(), 512);
        assert_eq!(volume.reserved_sector_count(), 32);
        assert_eq!(volume.fat_count(), 2);
        assert_eq!(volume.fat_size_sectors(), 512);
        assert_eq!(volume.total_sectors(), 66_581);
        assert_eq!(volume.root_entry_count(), 0);
        assert_eq!(volume.root_dir_sectors(), 0);
        assert_eq!(volume.first_fat_sector(), 32);
        assert_eq!(volume.first_root_dir_sector(), None);
        assert_eq!(volume.first_data_sector(), 1_056);
        assert_eq!(volume.data_sector_count(), 65_525);
        assert_eq!(volume.cluster_count(), 65_525);
        assert_eq!(volume.fat_entry_capacity(), 65_536);
        assert_eq!(volume.root_cluster(), Some(2));
        assert_eq!(
            volume.fsinfo_status(),
            FsInfoStatus::Valid {
                free_count: Some(100),
                next_free_cluster: Some(2),
            }
        );
        assert_eq!(
            volume.backup_boot_sector_status(),
            BackupBootSectorStatus::Valid { sector: 6 }
        );
        assert_eq!(volume.active_fat(), None);
        assert_eq!(
            reads,
            std::vec![PARTITION_START, PARTITION_START + 1, PARTITION_START + 6]
        );
    }

    #[test]
    fn accepts_fat32_without_fsinfo() {
        let bpb = changed_bpb(FAT32_BPB, |value| {
            value.fsinfo_sector = FSINFO_ABSENT_SECTOR;
        });
        let (volume, reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(volume.fsinfo_status(), FsInfoStatus::Absent);
        assert_eq!(
            volume.backup_boot_sector_status(),
            BackupBootSectorStatus::Valid { sector: 6 }
        );
        assert_eq!(reads, std::vec![PARTITION_START, PARTITION_START + 6]);
    }

    #[test]
    fn accepts_fat32_without_backup_boot_sector() {
        let bpb = changed_bpb(FAT32_BPB, |value| value.backup_sector = 0);
        let (volume, reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(
            volume.fsinfo_status(),
            FsInfoStatus::Valid {
                free_count: Some(100),
                next_free_cluster: Some(2),
            }
        );
        assert_eq!(
            volume.backup_boot_sector_status(),
            BackupBootSectorStatus::Absent
        );
        assert_eq!(reads, std::vec![PARTITION_START, PARTITION_START + 1]);
    }

    #[test]
    fn accepts_fat32_with_absent_backup_sentinel() {
        let bpb = changed_bpb(FAT32_BPB, |value| {
            value.backup_sector = FSINFO_ABSENT_SECTOR;
        });
        let (volume, reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(
            volume.backup_boot_sector_status(),
            BackupBootSectorStatus::Absent
        );
        assert_eq!(reads, std::vec![PARTITION_START, PARTITION_START + 1]);
    }

    #[test]
    fn accepts_fat32_with_mirroring_disabled_and_valid_active_fat() {
        let bpb = changed_bpb(FAT32_BPB, |value| value.ext_flags = 0x0081);
        let (volume, _reads) = volume_of(&Scenario::new(bpb));
        assert_eq!(volume.active_fat(), Some(1));

        let bpb = changed_bpb(FAT32_BPB, |value| value.ext_flags = 0x0080);
        let (volume, _reads) = volume_of(&Scenario::new(bpb));
        assert_eq!(volume.active_fat(), Some(0));

        let bpb = changed_bpb(FAT32_BPB, |value| {
            value.fat_count = 1;
            value.total32 = 66_069;
            value.ext_flags = 0x0080;
        });
        let (volume, _reads) = volume_of(&Scenario::new(bpb));
        assert_eq!(volume.active_fat(), Some(0));
    }

    #[test]
    fn accepts_fat32_with_mirroring_enabled_and_ignores_active_fat_bits() {
        let bpb = changed_bpb(FAT32_BPB, |value| value.ext_flags = 0x0001);
        let (volume, _reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(volume.active_fat(), None);
    }

    #[test]
    fn accepts_larger_logical_sectors() {
        let bpb = Bpb {
            bytes_per_sector: 4096,
            sectors_per_cluster: 1,
            reserved_sectors: 1,
            fat_count: 1,
            root_entries: 256,
            total16: 64,
            media: 0xf8,
            fat16: 1,
            total32: 0,
            fat32: 0,
            ext_flags: 0,
            fs_version: 0,
            root_cluster: 0,
            fsinfo_sector: 0,
            backup_sector: 0,
        };
        let mut scenario = Scenario::new(bpb);
        // The signature stays at offsets 510 and 511 for every sector size.
        // Bytes after 512 are not interpreted.
        for byte in &mut scenario.boot[512..] {
            *byte = 0xaa;
        }
        let (volume, reads) = volume_of(&scenario);

        assert_eq!(volume.variant(), FatVariant::Fat12);
        assert_eq!(volume.bytes_per_sector(), 4096);
        assert_eq!(volume.cluster_size_bytes(), 4096);
        assert_eq!(volume.root_dir_sectors(), 2);
        assert_eq!(volume.first_root_dir_sector(), Some(2));
        assert_eq!(volume.first_data_sector(), 4);
        assert_eq!(volume.data_sector_count(), 60);
        assert_eq!(volume.cluster_count(), 60);
        assert_eq!(volume.fat_entry_capacity(), 2_730);
        assert_eq!(reads, std::vec![PARTITION_START]);
    }

    #[test]
    fn accepts_fat12_at_exact_upper_threshold() {
        let bpb = Bpb {
            bytes_per_sector: 512,
            sectors_per_cluster: 1,
            reserved_sectors: 1,
            fat_count: 1,
            root_entries: 512,
            total16: 4129,
            media: 0xf8,
            fat16: 12,
            total32: 0,
            fat32: 0,
            ext_flags: 0,
            fs_version: 0,
            root_cluster: 0,
            fsinfo_sector: 0,
            backup_sector: 0,
        };
        let (volume, _reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(volume.variant(), FatVariant::Fat12);
        assert_eq!(volume.cluster_count(), 4_084);
        assert_eq!(volume.first_data_sector(), 45);
        assert_eq!(volume.fat_entry_capacity(), 4_096);
    }

    #[test]
    fn accepts_fat16_at_lower_threshold() {
        let bpb = Bpb {
            bytes_per_sector: 512,
            sectors_per_cluster: 1,
            reserved_sectors: 1,
            fat_count: 1,
            root_entries: 512,
            total16: 4134,
            media: 0xf8,
            fat16: 16,
            total32: 0,
            fat32: 0,
            ext_flags: 0,
            fs_version: 0,
            root_cluster: 0,
            fsinfo_sector: 0,
            backup_sector: 0,
        };
        let (volume, _reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(volume.variant(), FatVariant::Fat16);
        assert_eq!(volume.cluster_count(), 4_085);
        assert_eq!(volume.first_data_sector(), 49);
        assert_eq!(volume.fat_entry_capacity(), 4_096);
    }

    #[test]
    fn accepts_fat16_at_exact_upper_threshold() {
        let bpb = Bpb {
            bytes_per_sector: 512,
            sectors_per_cluster: 1,
            reserved_sectors: 1,
            fat_count: 1,
            root_entries: 512,
            total16: 0,
            media: 0xf8,
            fat16: 256,
            total32: 65_813,
            fat32: 0,
            ext_flags: 0,
            fs_version: 0,
            root_cluster: 0,
            fsinfo_sector: 0,
            backup_sector: 0,
        };
        let (volume, _reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(volume.variant(), FatVariant::Fat16);
        assert_eq!(volume.cluster_count(), 65_524);
        assert_eq!(volume.first_data_sector(), 289);
        assert_eq!(volume.fat_entry_capacity(), 65_536);
    }

    #[test]
    fn accepts_fat32_at_exact_lower_threshold() {
        let (volume, _reads) = volume_of(&Scenario::new(FAT32_BPB));

        assert_eq!(volume.variant(), FatVariant::Fat32);
        assert_eq!(volume.cluster_count(), 65_525);
    }

    #[test]
    fn accepts_fat32_fsinfo_sentinels_and_boundaries() {
        for (free_count, next_free, expected_free, expected_next) in [
            (0xffff_ffff, 0xffff_ffff, None, None),
            (65_525, 65_526, Some(65_525), Some(65_526)),
            (0, 2, Some(0), Some(2)),
        ] {
            let mut scenario = Scenario::new(FAT32_BPB);
            scenario.fsinfo = Some(fsinfo_sector(SECTOR_BYTES, free_count, next_free));
            let (volume, _reads) = volume_of(&scenario);

            assert_eq!(
                volume.fsinfo_status(),
                FsInfoStatus::Valid {
                    free_count: expected_free,
                    next_free_cluster: expected_next,
                }
            );
        }
    }

    #[test]
    fn accepts_fat32_fsinfo_and_backup_inside_high_reserved_sector() {
        let bpb = changed_bpb(FAT32_BPB, |value| {
            value.fsinfo_sector = 31;
            value.backup_sector = 30;
        });
        let (volume, reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(
            volume.fsinfo_status(),
            FsInfoStatus::Valid {
                free_count: Some(100),
                next_free_cluster: Some(2),
            }
        );
        assert_eq!(
            volume.backup_boot_sector_status(),
            BackupBootSectorStatus::Valid { sector: 30 }
        );
        assert_eq!(
            reads,
            std::vec![PARTITION_START, PARTITION_START + 31, PARTITION_START + 30]
        );
    }

    #[test]
    fn accepts_fat32_root_cluster_at_upper_boundary() {
        let bpb = changed_bpb(FAT32_BPB, |value| value.root_cluster = 65_526);
        let (volume, _reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(volume.root_cluster(), Some(65_526));
    }

    #[test]
    fn accepts_fat12_with_one_data_cluster() {
        let bpb = changed_bpb(FAT12_BPB, |value| {
            value.fat_count = 1;
            value.fat16 = 1;
            value.total16 = 17;
        });
        let (volume, _reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(volume.first_data_sector(), 16);
        assert_eq!(volume.data_sector_count(), 1);
        assert_eq!(volume.cluster_count(), 1);
        assert_eq!(volume.variant(), FatVariant::Fat12);
    }

    #[test]
    fn accepts_volume_smaller_than_its_partition() {
        let mut scenario = Scenario::new(FAT12_BPB);
        scenario.partition_blocks = 100;
        let (volume, reads) = volume_of(&scenario);

        assert_eq!(volume.total_sectors(), 64);
        assert_eq!(reads, std::vec![PARTITION_START]);
    }

    #[test]
    fn accepts_every_legal_media_descriptor() {
        for media in [0xf0, 0xf8, 0xf9, 0xfa, 0xfb, 0xfc, 0xfd, 0xfe, 0xff] {
            let bpb = changed_bpb(FAT12_BPB, |value| value.media = media);
            let (volume, _reads) = volume_of(&Scenario::new(bpb));
            assert_eq!(volume.variant(), FatVariant::Fat12);
        }
    }

    #[test]
    fn rejects_missing_boot_sector_signature() {
        let mut scenario = Scenario::new(FAT12_BPB);
        scenario.boot[510] = 0;
        assert_eq!(error_of(&scenario), FatError::BootSectorSignature);

        let mut scenario = Scenario::new(FAT12_BPB);
        scenario.boot[511] = 0x55;
        assert_eq!(error_of(&scenario), FatError::BootSectorSignature);
    }

    #[test]
    fn rejects_incorrect_bytes_per_sector() {
        for value in [0u16, 256, 513, 8192] {
            let mut scenario = Scenario::new(FAT12_BPB);
            write_u16(&mut scenario.boot, 11, value);
            assert_eq!(
                error_of(&scenario),
                FatError::InvalidBytesPerSector {
                    bytes_per_sector: value
                }
            );
        }
    }

    #[test]
    fn rejects_bytes_per_sector_that_differs_from_the_device() {
        let mut scenario = Scenario::new(FAT12_BPB);
        scenario.block_size = 1024;
        let (error, reads) = reads_with_rejected(&scenario);
        assert_eq!(
            error,
            FatError::SectorSizeMismatch {
                boot_sector: 512,
                device: 1024
            }
        );
        assert_eq!(reads, std::vec![PARTITION_START]);

        let bpb = changed_bpb(FAT12_BPB, |value| value.bytes_per_sector = 4096);
        let mut scenario = Scenario::new(bpb);
        scenario.block_size = 512;
        assert_eq!(
            error_of(&scenario),
            FatError::SectorSizeMismatch {
                boot_sector: 4096,
                device: 512
            }
        );
    }

    #[test]
    fn rejects_zero_sectors_per_cluster() {
        let bpb = changed_bpb(FAT12_BPB, |value| value.sectors_per_cluster = 0);
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::InvalidSectorsPerCluster { value: 0 }
        );
    }

    #[test]
    fn rejects_non_power_of_two_sectors_per_cluster() {
        for value in [3u8, 5, 6, 127, 129, 255] {
            let bpb = changed_bpb(FAT12_BPB, |value_bpb| {
                value_bpb.sectors_per_cluster = value;
            });
            assert_eq!(
                error_of(&Scenario::new(bpb)),
                FatError::InvalidSectorsPerCluster { value }
            );
        }
    }

    #[test]
    fn rejects_cluster_size_above_32_kib() {
        let bpb = changed_bpb(FAT12_BPB, |value| value.sectors_per_cluster = 128);
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::InvalidClusterSize {
                bytes_per_sector: 512,
                sectors_per_cluster: 128
            }
        );

        let bpb = Bpb {
            bytes_per_sector: 4096,
            sectors_per_cluster: 16,
            reserved_sectors: 1,
            fat_count: 1,
            root_entries: 256,
            total16: 64,
            media: 0xf8,
            fat16: 1,
            total32: 0,
            fat32: 0,
            ext_flags: 0,
            fs_version: 0,
            root_cluster: 0,
            fsinfo_sector: 0,
            backup_sector: 0,
        };
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::InvalidClusterSize {
                bytes_per_sector: 4096,
                sectors_per_cluster: 16
            }
        );
    }

    #[test]
    fn accepts_maximum_cluster_size_of_32_kib() {
        let bpb = changed_bpb(FAT12_BPB, |value| {
            value.sectors_per_cluster = 64;
            value.fat_count = 1;
            value.fat16 = 1;
            // Data region must hold at least one 64-sector cluster.
            value.total16 = 1 + 1 + 14 + 64;
        });
        let (volume, _reads) = volume_of(&Scenario::new(bpb));

        assert_eq!(volume.cluster_size_bytes(), 32_768);
        assert_eq!(volume.cluster_count(), 1);
    }

    #[test]
    fn rejects_zero_reserved_sector_count() {
        let bpb = changed_bpb(FAT12_BPB, |value| value.reserved_sectors = 0);
        assert_eq!(error_of(&Scenario::new(bpb)), FatError::ReservedSectorsZero);
    }

    #[test]
    fn rejects_zero_fat_count() {
        let bpb = changed_bpb(FAT12_BPB, |value| value.fat_count = 0);
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::InvalidFatCount { count: 0 }
        );
    }

    #[test]
    fn rejects_unsupported_fat_count() {
        for count in [3u8, 16, 255] {
            let bpb = changed_bpb(FAT12_BPB, |value| value.fat_count = count);
            assert_eq!(
                error_of(&Scenario::new(bpb)),
                FatError::InvalidFatCount { count }
            );
        }
    }

    #[test]
    fn rejects_invalid_media_descriptor() {
        for value in [0u8, 1, 0x55, 0xef, 0xf1, 0xf7] {
            let bpb = changed_bpb(FAT12_BPB, |value_bpb| value_bpb.media = value);
            assert_eq!(
                error_of(&Scenario::new(bpb)),
                FatError::InvalidMediaDescriptor { value }
            );
        }
    }

    #[test]
    fn rejects_zero_total_sectors() {
        let bpb = changed_bpb(FAT12_BPB, |value| {
            value.total16 = 0;
            value.total32 = 0;
        });
        assert_eq!(error_of(&Scenario::new(bpb)), FatError::ZeroTotalSectors);
    }

    #[test]
    fn rejects_contradictory_total_sector_fields() {
        let bpb = changed_bpb(FAT12_BPB, |value| value.total32 = 64);
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::ContradictoryTotalSectors {
                total16: 64,
                total32: 64
            }
        );
    }

    #[test]
    fn rejects_fat32_layout_with_nonzero_total16() {
        let bpb = changed_bpb(FAT32_BPB, |value| {
            value.total16 = 100;
            value.total32 = 0;
        });
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::Fat32TotalSectors16NonZero { total16: 100 }
        );
    }

    #[test]
    fn rejects_zero_fat_size() {
        let bpb = changed_bpb(FAT12_BPB, |value| value.fat16 = 0);
        assert_eq!(error_of(&Scenario::new(bpb)), FatError::ZeroFatSize);
    }

    #[test]
    fn fat12_and_fat16_layouts_ignore_fat32_size_bytes() {
        let mut fat12 = Scenario::new(FAT12_BPB);
        write_u32(&mut fat12.boot, 36, 0x0029_1234);
        let (volume, _reads) = volume_of(&fat12);
        assert_eq!(volume.variant(), FatVariant::Fat12);

        let mut fat16 = Scenario::new(FAT16_BPB);
        write_u32(&mut fat16.boot, 36, 0x0029_abcd);
        let (volume, _reads) = volume_of(&fat16);
        assert_eq!(volume.variant(), FatVariant::Fat16);
    }

    #[test]
    fn rejects_fat32_layout_with_fat12_cluster_count() {
        let bpb = changed_bpb(FAT32_BPB, |value| {
            value.fat32 = 1;
            value.total32 = 81;
        });
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::VariantLayoutMismatch {
                calculated: FatVariant::Fat12
            }
        );
    }

    #[test]
    fn rejects_fat32_layout_with_fat16_cluster_count() {
        let bpb = changed_bpb(FAT32_BPB, |value| {
            value.fat32 = 1;
            value.total32 = 4130;
        });
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::VariantLayoutMismatch {
                calculated: FatVariant::Fat16
            }
        );
    }

    #[test]
    fn rejects_16_bit_layout_with_fat32_cluster_count() {
        let bpb = Bpb {
            bytes_per_sector: 512,
            sectors_per_cluster: 1,
            reserved_sectors: 1,
            fat_count: 2,
            root_entries: 512,
            total16: 0,
            media: 0xf8,
            fat16: 512,
            total32: 66_582,
            fat32: 0,
            ext_flags: 0,
            fs_version: 0,
            root_cluster: 0,
            fsinfo_sector: 0,
            backup_sector: 0,
        };
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::VariantLayoutMismatch {
                calculated: FatVariant::Fat32
            }
        );
    }

    #[test]
    fn rejects_insufficient_fat_capacity_for_each_variant() {
        let bpb = changed_bpb(FAT12_BPB, |value| value.total16 = 417);
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::InsufficientFatCapacity {
                required_entries: 402,
                capacity_entries: 341
            }
        );

        let bpb = changed_bpb(FAT16_BPB, |value| value.fat16 = 16);
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::InsufficientFatCapacity {
                required_entries: 4_100,
                capacity_entries: 4_096
            }
        );

        let bpb = changed_bpb(FAT32_BPB, |value| {
            value.fat32 = 511;
            value.total32 = 66_579;
        });
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::InsufficientFatCapacity {
                required_entries: 65_527,
                capacity_entries: 65_408
            }
        );
    }

    #[test]
    fn rejects_invalid_root_entry_count() {
        let bpb = changed_bpb(FAT12_BPB, |value| value.root_entries = 0);
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::InvalidRootEntryCount { count: 0 }
        );

        let bpb = changed_bpb(FAT12_BPB, |value| value.root_entries = 100);
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::InvalidRootEntryCount { count: 100 }
        );

        let bpb = changed_bpb(FAT32_BPB, |value| value.root_entries = 512);
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::InvalidRootEntryCount { count: 512 }
        );
    }

    #[test]
    fn rejects_metadata_that_exceeds_the_volume() {
        let bpb = changed_bpb(FAT12_BPB, |value| value.total16 = 15);
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::MetadataExceedsVolume {
                metadata_sectors: 17,
                total_sectors: 15
            }
        );
    }

    #[test]
    fn rejects_metadata_that_consumes_the_whole_volume() {
        let bpb = changed_bpb(FAT12_BPB, |value| {
            value.fat_count = 1;
            value.root_entries = 224;
            value.fat16 = 1;
            value.total16 = 16;
        });
        assert_eq!(error_of(&Scenario::new(bpb)), FatError::DataRegionEmpty);
    }

    #[test]
    fn rejects_data_region_smaller_than_one_cluster() {
        let bpb = changed_bpb(FAT12_BPB, |value| {
            value.fat_count = 1;
            value.fat16 = 1;
            value.sectors_per_cluster = 2;
            value.total16 = 17;
        });
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::ZeroDataClusters { data_sectors: 1 }
        );
    }

    #[test]
    fn rejects_volume_one_sector_larger_than_its_partition() {
        let mut scenario = Scenario::new(FAT12_BPB);
        scenario.partition_blocks = 63;
        let (error, reads) = reads_with_rejected(&scenario);

        assert_eq!(
            error,
            FatError::VolumeExceedsPartition {
                total_sectors: 64,
                partition_sectors: 63
            }
        );
        assert_eq!(reads, std::vec![PARTITION_START]);
    }

    #[test]
    fn rejects_fat32_volume_larger_than_partition_before_optional_reads() {
        let mut scenario = Scenario::new(FAT32_BPB);
        scenario.partition_blocks = 66_580;
        let (error, reads) = reads_with_rejected(&scenario);

        assert_eq!(
            error,
            FatError::VolumeExceedsPartition {
                total_sectors: 66_581,
                partition_sectors: 66_580
            }
        );
        assert_eq!(reads, std::vec![PARTITION_START]);
    }

    #[test]
    fn rejects_invalid_fat32_root_cluster() {
        for root_cluster in [0u32, 1, 65_527, 0xffff_ffff] {
            let bpb = changed_bpb(FAT32_BPB, |value| value.root_cluster = root_cluster);
            assert_eq!(
                error_of(&Scenario::new(bpb)),
                FatError::InvalidRootCluster {
                    root_cluster,
                    cluster_count: 65_525
                }
            );
        }
    }

    #[test]
    fn rejects_unsupported_fat32_version_and_extended_flags() {
        for version in [1u16, 0x0100, 0xffff] {
            let bpb = changed_bpb(FAT32_BPB, |value| value.fs_version = version);
            assert_eq!(
                error_of(&Scenario::new(bpb)),
                FatError::UnsupportedFsVersion { version }
            );
        }

        for value in [0x0010u16, 0x0040, 0x0100, 0x8000] {
            let bpb = changed_bpb(FAT32_BPB, |value_bpb| value_bpb.ext_flags = value);
            assert_eq!(
                error_of(&Scenario::new(bpb)),
                FatError::InvalidExtendedFlags { value }
            );
        }
    }

    #[test]
    fn rejects_invalid_active_fat_selection() {
        let bpb = changed_bpb(FAT32_BPB, |value| {
            value.fat_count = 1;
            value.total32 = 66_069;
            value.ext_flags = 0x0081;
        });
        assert_eq!(
            error_of(&Scenario::new(bpb)),
            FatError::InvalidActiveFat {
                active_fat: 1,
                fat_count: 1
            }
        );

        for (ext_flags, active_fat) in [(0x0082u16, 2u8), (0x008f, 15)] {
            let bpb = changed_bpb(FAT32_BPB, |value| value.ext_flags = ext_flags);
            assert_eq!(
                error_of(&Scenario::new(bpb)),
                FatError::InvalidActiveFat {
                    active_fat,
                    fat_count: 2
                }
            );
        }
    }

    #[test]
    fn rejects_nonzero_fat32_reserved_bytes() {
        for offset in [52usize, 57, 63] {
            let mut scenario = Scenario::new(FAT32_BPB);
            scenario.boot[offset] = 0x01;
            assert_eq!(error_of(&scenario), FatError::Fat32ReservedNotZero);
        }
    }

    #[test]
    fn rejects_invalid_fsinfo_location() {
        for sector in [0u16, 32, 100] {
            let bpb = changed_bpb(FAT32_BPB, |value| value.fsinfo_sector = sector);
            let (error, reads) = reads_with_rejected(&Scenario::new(bpb));

            assert_eq!(
                error,
                FatError::InvalidFsInfoLocation {
                    sector,
                    reserved_sectors: 32
                }
            );
            assert_eq!(reads, std::vec![PARTITION_START]);
        }
    }

    #[test]
    fn rejects_invalid_fsinfo_signatures() {
        for (offset, expected) in [
            (0usize, FsInfoSignatureField::Lead),
            (484, FsInfoSignatureField::Structure),
            (508, FsInfoSignatureField::Trail),
        ] {
            let mut scenario = Scenario::new(FAT32_BPB);
            let mut block = scenario.fsinfo.take().expect("FSInfo block");
            block[offset] ^= 0xff;
            scenario.fsinfo = Some(block);
            assert_eq!(
                error_of(&scenario),
                FatError::InvalidFsInfoSignature { field: expected }
            );
        }
    }

    #[test]
    fn rejects_invalid_fsinfo_cluster_values() {
        let mut scenario = Scenario::new(FAT32_BPB);
        scenario.fsinfo = Some(fsinfo_sector(SECTOR_BYTES, 65_526, 2));
        assert_eq!(
            error_of(&scenario),
            FatError::InvalidFsInfoFreeCount {
                free_count: 65_526,
                cluster_count: 65_525
            }
        );

        for next_free in [0u32, 1, 65_527, 0xffff_fffe] {
            let mut scenario = Scenario::new(FAT32_BPB);
            scenario.fsinfo = Some(fsinfo_sector(SECTOR_BYTES, 100, next_free));
            assert_eq!(
                error_of(&scenario),
                FatError::InvalidFsInfoNextFree {
                    next_free,
                    cluster_count: 65_525
                }
            );
        }
    }

    #[test]
    fn rejects_invalid_backup_boot_sector_location() {
        for sector in [32u16, 100] {
            let bpb = changed_bpb(FAT32_BPB, |value| value.backup_sector = sector);
            let (error, reads) = reads_with_rejected(&Scenario::new(bpb));

            assert_eq!(
                error,
                FatError::InvalidBackupBootSectorLocation {
                    sector,
                    reserved_sectors: 32
                }
            );
            assert_eq!(reads, std::vec![PARTITION_START, PARTITION_START + 1]);
        }
    }

    #[test]
    fn rejects_backup_boot_sector_that_overlaps_fsinfo() {
        let bpb = changed_bpb(FAT32_BPB, |value| {
            value.fsinfo_sector = 6;
            value.backup_sector = 6;
        });
        let (error, reads) = reads_with_rejected(&Scenario::new(bpb));

        assert_eq!(
            error,
            FatError::BackupBootSectorOverlapsFsInfo { sector: 6 }
        );
        assert_eq!(reads, std::vec![PARTITION_START, PARTITION_START + 6]);
    }

    #[test]
    fn rejects_invalid_backup_boot_sector_signature_and_bpb() {
        let mut scenario = Scenario::new(FAT32_BPB);
        let mut backup = scenario.backup.take().expect("backup block");
        backup[511] = 0;
        scenario.backup = Some(backup);
        assert_eq!(error_of(&scenario), FatError::BackupBootSectorSignature);

        let mut scenario = Scenario::new(FAT32_BPB);
        let mut backup = scenario.backup.take().expect("backup block");
        backup[21] = 0xf0;
        scenario.backup = Some(backup);
        assert_eq!(error_of(&scenario), FatError::BackupBpbMismatch);

        let mut scenario = Scenario::new(FAT32_BPB);
        let mut backup = scenario.backup.take().expect("backup block");
        backup[44] = 3;
        scenario.backup = Some(backup);
        assert_eq!(error_of(&scenario), FatError::BackupBpbMismatch);
    }

    #[test]
    fn accepts_non_structural_differences_in_backup_boot_sector() {
        let mut scenario = Scenario::new(FAT32_BPB);
        let mut backup = scenario.backup.take().expect("backup block");

        for offset in [0usize, 1, 2, 3, 10, 64, 71, 82, 90, 300, 509] {
            backup[offset] ^= 0x5a;
        }

        scenario.backup = Some(backup);
        let (volume, _reads) = volume_of(&scenario);
        assert_eq!(
            volume.backup_boot_sector_status(),
            BackupBootSectorStatus::Valid { sector: 6 }
        );
    }

    #[test]
    fn reports_transport_error_reading_boot_sector() {
        let mut scenario = Scenario::new(FAT32_BPB);
        scenario.fail_at = Some(PARTITION_START);
        let (error, reads) = reads_with_rejected(&scenario);

        assert_eq!(
            error,
            FatError::Read {
                region: FatReadRegion::BootSector,
                error: ReadError::Device {
                    lba: 0,
                    error: PartitionReadError::Device {
                        lba: 0,
                        absolute_lba: PARTITION_START,
                        error: TestError::Transport
                    }
                }
            }
        );
        assert_eq!(reads, std::vec![PARTITION_START]);
    }

    #[test]
    fn reports_transport_error_reading_fsinfo() {
        let mut scenario = Scenario::new(FAT32_BPB);
        scenario.fail_at = Some(PARTITION_START + 1);
        let (error, reads) = reads_with_rejected(&scenario);

        assert_eq!(
            error,
            FatError::Read {
                region: FatReadRegion::FsInfo,
                error: ReadError::Device {
                    lba: 1,
                    error: PartitionReadError::Device {
                        lba: 1,
                        absolute_lba: PARTITION_START + 1,
                        error: TestError::Transport
                    }
                }
            }
        );
        assert_eq!(reads, std::vec![PARTITION_START, PARTITION_START + 1]);
    }

    #[test]
    fn reports_transport_error_reading_backup_boot_sector() {
        let mut scenario = Scenario::new(FAT32_BPB);
        scenario.fail_at = Some(PARTITION_START + 6);
        let (error, reads) = reads_with_rejected(&scenario);

        assert_eq!(
            error,
            FatError::Read {
                region: FatReadRegion::BackupBootSector,
                error: ReadError::Device {
                    lba: 6,
                    error: PartitionReadError::Device {
                        lba: 6,
                        absolute_lba: PARTITION_START + 6,
                        error: TestError::Transport
                    }
                }
            }
        );
        assert_eq!(
            reads,
            std::vec![PARTITION_START, PARTITION_START + 1, PARTITION_START + 6]
        );
    }

    #[test]
    fn reads_each_metadata_sector_once_and_stays_inside_the_partition() {
        let (volume, reads) = volume_of(&Scenario::new(FAT32_BPB));
        let mut unique = reads.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), reads.len());
        assert_eq!(
            reads,
            std::vec![PARTITION_START, PARTITION_START + 1, PARTITION_START + 6]
        );

        let first = PARTITION_START;
        let last = PARTITION_START + volume.total_sectors() - 1;
        assert!(reads.iter().all(|lba| (first..=last).contains(lba)));
    }

    #[test]
    fn rejects_fat32_cluster_count_above_the_28_bit_limit() {
        let bpb = changed_bpb(FAT32_BPB, |value| value.total32 = u32::MAX);
        let (error, reads) = reads_with_rejected(&Scenario::new(bpb));

        assert_eq!(
            error,
            FatError::ClusterCountTooLarge {
                cluster_count: 4_294_966_239
            }
        );
        assert_eq!(reads, std::vec![PARTITION_START]);
    }

    #[test]
    fn geometry_calculation_reports_arithmetic_overflow() {
        let inputs = LayoutInputs {
            bytes_per_sector: 512,
            sectors_per_cluster: 1,
            reserved_sectors: 1,
            fat_count: 2,
            root_entries: 0,
            fat_size_sectors: u64::MAX,
            total_sectors: u64::MAX,
            partition_blocks: u64::MAX,
            layout_fat32: true,
        };
        assert_eq!(
            compute_layout::<TestError>(&inputs),
            Err(FatError::ArithmeticOverflow)
        );

        let inputs = LayoutInputs {
            bytes_per_sector: 0,
            sectors_per_cluster: 1,
            reserved_sectors: 1,
            fat_count: 1,
            root_entries: 0,
            fat_size_sectors: 1,
            total_sectors: 4,
            partition_blocks: 4,
            layout_fat32: false,
        };
        assert_eq!(
            compute_layout::<TestError>(&inputs),
            Err(FatError::ArithmeticOverflow)
        );

        let inputs = LayoutInputs {
            bytes_per_sector: 512,
            sectors_per_cluster: 0,
            reserved_sectors: 1,
            fat_count: 1,
            root_entries: 0,
            fat_size_sectors: 1,
            total_sectors: 4,
            partition_blocks: 4,
            layout_fat32: false,
        };
        assert_eq!(
            compute_layout::<TestError>(&inputs),
            Err(FatError::ArithmeticOverflow)
        );
    }

    #[test]
    fn partition_view_rejects_requests_at_and_past_the_partition_end() {
        let bpb = FAT12_BPB;
        let scenario = Scenario::new(bpb);
        let device_blocks = scenario.partition_start + scenario.partition_blocks;
        let mut device = TestDevice::new(SECTOR_BYTES, device_blocks);
        device.put(scenario.partition_start, &scenario.boot);
        let reads = Rc::clone(&device.reads);
        let entry = test_entry(
            0,
            scenario.partition_start,
            scenario.partition_start + scenario.partition_blocks - 1,
        );
        let view = PartitionView::new(device, &entry).expect("valid view");
        let mut reader = BlockReader::new(view);
        let mut buffer = [0u8; SECTOR_BYTES];

        assert!(reader.read_blocks(64, &mut buffer).is_err());
        assert!(reads.borrow().is_empty());

        let mut pair = [0u8; SECTOR_BYTES * 2];
        assert!(reader.read_blocks(63, &mut pair).is_err());
        assert!(reads.borrow().is_empty());

        reader.read_blocks(63, &mut buffer).expect("last block");
        reader.read_blocks(63, &mut buffer).expect("second copy");
        assert_eq!(*reads.borrow(), std::vec![PARTITION_START + 63; 2]);
    }

    #[test]
    fn describes_every_error_and_region() {
        let cases: [(FatError<TestError>, &str); 35] = [
            (
                FatError::Read {
                    region: FatReadRegion::BootSector,
                    error: ReadError::OutOfRange {
                        lba: 0,
                        block_count: 1,
                    },
                },
                "a FAT metadata sector could not be read",
            ),
            (
                FatError::BootSectorSignature,
                "the FAT boot-sector signature is invalid",
            ),
            (
                FatError::InvalidBytesPerSector {
                    bytes_per_sector: 0,
                },
                "the FAT bytes-per-sector value is invalid",
            ),
            (
                FatError::SectorSizeMismatch {
                    boot_sector: 512,
                    device: 1024,
                },
                "the FAT bytes-per-sector value differs from the device block size",
            ),
            (
                FatError::InvalidSectorsPerCluster { value: 0 },
                "the FAT sectors-per-cluster value is invalid",
            ),
            (
                FatError::InvalidClusterSize {
                    bytes_per_sector: 512,
                    sectors_per_cluster: 128,
                },
                "the FAT cluster size is above 32 KiB",
            ),
            (
                FatError::ReservedSectorsZero,
                "the FAT reserved-sector count is zero",
            ),
            (
                FatError::InvalidFatCount { count: 0 },
                "the FAT copy count is invalid",
            ),
            (
                FatError::InvalidRootEntryCount { count: 0 },
                "the FAT root entry count is invalid",
            ),
            (
                FatError::InvalidMediaDescriptor { value: 0 },
                "the FAT media descriptor is invalid",
            ),
            (
                FatError::ZeroTotalSectors,
                "the FAT total-sector count is zero",
            ),
            (
                FatError::ContradictoryTotalSectors {
                    total16: 1,
                    total32: 2,
                },
                "both FAT total-sector fields are non-zero",
            ),
            (
                FatError::Fat32TotalSectors16NonZero { total16: 1 },
                "the FAT32 16-bit total-sector field is not zero",
            ),
            (FatError::ZeroFatSize, "the FAT size is zero"),
            (
                FatError::VariantLayoutMismatch {
                    calculated: FatVariant::Fat32,
                },
                "the FAT layout fields do not match the calculated FAT variant",
            ),
            (
                FatError::VolumeExceedsPartition {
                    total_sectors: 2,
                    partition_sectors: 1,
                },
                "the FAT volume is larger than its partition",
            ),
            (
                FatError::MetadataExceedsVolume {
                    metadata_sectors: 2,
                    total_sectors: 1,
                },
                "the FAT metadata does not fit in the volume",
            ),
            (
                FatError::DataRegionEmpty,
                "the FAT volume has no data region",
            ),
            (
                FatError::ZeroDataClusters { data_sectors: 0 },
                "the FAT volume has no data clusters",
            ),
            (
                FatError::ArithmeticOverflow,
                "a FAT geometry calculation overflowed",
            ),
            (
                FatError::InsufficientFatCapacity {
                    required_entries: 2,
                    capacity_entries: 1,
                },
                "a FAT copy cannot address every data cluster",
            ),
            (
                FatError::ClusterCountTooLarge { cluster_count: 0 },
                "the FAT32 cluster count is too large",
            ),
            (
                FatError::InvalidExtendedFlags { value: 0 },
                "the FAT32 extended flags are invalid",
            ),
            (
                FatError::InvalidActiveFat {
                    active_fat: 1,
                    fat_count: 1,
                },
                "the FAT32 active FAT does not exist",
            ),
            (
                FatError::UnsupportedFsVersion { version: 1 },
                "the FAT32 filesystem version is not supported",
            ),
            (
                FatError::InvalidRootCluster {
                    root_cluster: 0,
                    cluster_count: 0,
                },
                "the FAT32 root cluster is invalid",
            ),
            (
                FatError::Fat32ReservedNotZero,
                "the FAT32 reserved BPB bytes are not zero",
            ),
            (
                FatError::InvalidFsInfoLocation {
                    sector: 0,
                    reserved_sectors: 0,
                },
                "the FAT32 FSInfo sector location is invalid",
            ),
            (
                FatError::InvalidFsInfoSignature {
                    field: FsInfoSignatureField::Lead,
                },
                "the FAT32 FSInfo signature is invalid",
            ),
            (
                FatError::InvalidFsInfoFreeCount {
                    free_count: 0,
                    cluster_count: 0,
                },
                "the FAT32 FSInfo free count is invalid",
            ),
            (
                FatError::InvalidFsInfoNextFree {
                    next_free: 0,
                    cluster_count: 0,
                },
                "the FAT32 FSInfo next-free cluster is invalid",
            ),
            (
                FatError::InvalidBackupBootSectorLocation {
                    sector: 0,
                    reserved_sectors: 0,
                },
                "the FAT32 backup boot-sector location is invalid",
            ),
            (
                FatError::BackupBootSectorOverlapsFsInfo { sector: 0 },
                "the FAT32 backup boot sector is the FSInfo sector",
            ),
            (
                FatError::BackupBootSectorSignature,
                "the FAT32 backup boot-sector signature is invalid",
            ),
            (
                FatError::BackupBpbMismatch,
                "the FAT32 backup boot sector BPB differs from the primary",
            ),
        ];

        for (error, description) in cases {
            assert_eq!(error.description(), description);
        }

        assert_eq!(
            FatReadRegion::BootSector.description(),
            "the volume boot sector"
        );
        assert_eq!(FatReadRegion::FsInfo.description(), "the FSInfo sector");
        assert_eq!(
            FatReadRegion::BackupBootSector.description(),
            "the backup boot sector"
        );
    }
}
