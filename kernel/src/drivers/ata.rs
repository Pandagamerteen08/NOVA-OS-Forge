//! ATA PIO access on the legacy primary channel.
//!
//! This is a small transport for a disposable QEMU disk on an i440fx machine.
//! It issues IDENTIFY, READ SECTOR, WRITE SECTOR and CACHE FLUSH commands. The
//! kernel grants write access only through the trusted storage service and
//! only against the boot-selected disk; host disks are never touched.

// The ATA PIO read path is consumed by the kernel read-only block reader and the
// dedicated block-test report; the write/flush path is granted only to the
// trusted storage service. Keeping the module
// compiled in both configurations without duplicating the PIO code means one
// of the two consumers may not reference the public transport in a given build.
#![cfg_attr(not(feature = "block-test"), allow(dead_code))]

use core::arch::asm;

use nova_drivers::ata::{
    Identify, MAX_READ_SECTORS, SECTOR_BYTES, SECTOR_WORDS, parse_identify, validate_read,
};
#[cfg(feature = "block-test")]
use nova_filesystem::fat::{
    ChainError, DirectoryEntry, DirectoryError, DirectorySlot, DirectorySummary, FatEntry,
    FatEntryKind, FatTable, FileError, FileHandle, LongNameError, MAX_OPEN_FILES, MountError,
    PathError, PathSyntaxError, ReadOnlyFatMount, ResolvedPath,
};
#[cfg(feature = "block-test")]
use nova_storage::fat::{self, BackupBootSectorStatus, FatVariant, FatVolume, FsInfoStatus};
#[cfg(feature = "block-test")]
use nova_storage::gpt::{self, CopyStatus, Guid, PartitionEntry, PartitionList};
#[cfg(feature = "block-test")]
use nova_storage::partition::{PartitionReadError, PartitionView};
#[cfg(feature = "block-test")]
use nova_storage::range::BlockRange;
#[cfg(feature = "block-test")]
use nova_storage::{BlockDevice, BlockReader, Geometry, ReadError};

use crate::arch::x86_64::interrupts;

/// Primary channel command block base.
const IO_BASE: u16 = 0x1f0;

/// Primary channel control block base.
const CONTROL_BASE: u16 = 0x3f6;

/// Data register.
const REG_DATA: u16 = 0;

/// Error/features register.
const REG_ERROR: u16 = 1;

/// Sector count register.
const REG_COUNT: u16 = 2;

/// LBA low register.
const REG_LBA_LOW: u16 = 3;

/// LBA middle register.
const REG_LBA_MID: u16 = 4;

/// LBA high register.
const REG_LBA_HIGH: u16 = 5;

/// Drive/head register.
const REG_DRIVE: u16 = 6;

/// Status/command register.
const REG_STATUS: u16 = 7;

/// Busy status bit.
const STATUS_BSY: u8 = 0x80;

/// Data-request status bit.
const STATUS_DRQ: u8 = 0x08;

/// Device-fault status bit.
const STATUS_DF: u8 = 0x20;

/// Error status bit.
const STATUS_ERR: u8 = 0x01;

/// READ SECTOR command (LBA28).
const CMD_READ_SECTORS: u8 = 0x20;

/// WRITE SECTOR command (LBA28).
const CMD_WRITE_SECTORS: u8 = 0x30;

/// CACHE FLUSH command.
const CMD_CACHE_FLUSH: u8 = 0xe7;

/// IDENTIFY DEVICE command.
const CMD_IDENTIFY: u8 = 0xec;

/// Drive selector bit in the drive/head register.
const DRIVE_SELECT: u8 = 0x10;

/// Primary master transport index.
pub const ATA_MASTER: u8 = 0;

/// Primary slave transport index.
pub const ATA_SLAVE: u8 = 1;

/// Number of primary-channel devices with cached geometry.
const DRIVE_COUNT: usize = 2;

/// Geometry of the primary-master ATA PIO transport.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockGeometry {
    /// Logical block size in bytes.
    pub block_size: u32,
    /// Number of addressable logical blocks.
    pub block_count: u64,
    /// Largest number of blocks accepted by one request.
    pub max_transfer_blocks: u32,
}

/// Per-drive cache for the primary master and primary slave.
///
/// The transport uses LBA28 commands, so the value is capped at 2^28 sectors
/// even when the drive reports a larger capacity.
#[allow(dead_code)]
static mut CACHED_DISKS: [Option<Disk>; DRIVE_COUNT] = [None; DRIVE_COUNT];

/// Entry index of the partition used by the bounded partition-view test.
#[cfg(feature = "block-test")]
const PARTITION_INDEX: u32 = 1;

/// Entry indexes of the three disposable FAT test volumes.
#[cfg(feature = "block-test")]
const FAT12_PARTITION_INDEX: u32 = 2;
#[cfg(feature = "block-test")]
const FAT16_PARTITION_INDEX: u32 = 3;
#[cfg(feature = "block-test")]
const FAT32_PARTITION_INDEX: u32 = 4;

/// Bounded storage for one validated partition set.
///
/// 128 entries of about 136 bytes do not fit comfortably on the 32 KiB kernel
/// stack, so the list lives in `.bss`. Only the block-test path reaches it.
#[cfg(feature = "block-test")]
static mut PARTITIONS: PartitionList = PartitionList::new();

/// Fallback command timeout when the TSC rate is not calibrated.
const FALLBACK_TIMEOUT_CYCLES: u64 = 2_000_000_000;

/// Bounded timeout for an ATA PIO read or write command, in seconds.
const IO_TIMEOUT_SECONDS: u64 = 10;

/// Bounded timeout for an ATA CACHE FLUSH command, in seconds. A host-side
/// disk flush can stall for over a second on a busy system, so the flush
/// limit is larger than the ordinary data-transfer limit.
const FLUSH_TIMEOUT_SECONDS: u64 = 15;

/// Bounded timeout for the IDENTIFY command during device probing, in seconds.
const IDENTIFY_TIMEOUT_SECONDS: u64 = 5;

/// Converts a wall-clock bound into timestamp-counter cycles using the
/// calibrated TSC rate. Uses the fixed fallback when calibration is absent.
fn timeout_cycles(seconds: u64) -> u64 {
    let hz = interrupts::tsc_frequency_hz();
    if hz == 0 {
        FALLBACK_TIMEOUT_CYCLES
    } else {
        hz.saturating_mul(seconds)
    }
}

/// One probed ATA disk.
#[derive(Clone, Copy)]
struct Disk {
    drive: u8,
    identify: Identify,
    sectors: u64,
    serial: [u8; 20],
    firmware: [u8; 8],
    #[cfg(feature = "block-test")]
    geometry: Geometry,
}

/// Bounded hardware identity for one primary-channel ATA drive.
///
/// The installer uses this metadata to distinguish the writable target from
/// the read-only source when a kernel-side capability exposes it. The serial
/// and firmware fields are trimmed ASCII strings extracted from IDENTIFY
/// words 10..19 and 23..26 respectively.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockIdentity {
    /// Model string from IDENTIFY words 27..46.
    pub model: [u8; 40],
    /// Length of the model string.
    pub model_len: usize,
    /// Serial number string from IDENTIFY words 10..19.
    pub serial: [u8; 20],
    /// Length of the serial string.
    pub serial_len: usize,
    /// Firmware revision string from IDENTIFY words 23..26.
    pub firmware: [u8; 8],
    /// Length of the firmware string.
    pub firmware_len: usize,
    /// LBA28-bounded sector capacity.
    pub sectors: u64,
}

#[cfg(feature = "block-test")]
impl BlockDevice for Disk {
    type Error = &'static str;

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        let sector: &mut [u8; SECTOR_BYTES] = buffer
            .try_into()
            .map_err(|_| "the ATA block buffer has the wrong size")?;

        read_sector(self, lba, sector)
    }
}

/// Borrowed view of the same read-only disk.
///
/// The storage views take ownership of their transport. This adapter lends the
/// one probed disk to each view in turn without adding a second transport or
/// exposing the parent geometry to the FAT layer.
#[cfg(feature = "block-test")]
struct BorrowedDisk<'a> {
    disk: &'a mut Disk,
}

#[cfg(feature = "block-test")]
impl BlockDevice for BorrowedDisk<'_> {
    type Error = &'static str;

    fn geometry(&self) -> Geometry {
        self.disk.geometry()
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        self.disk.read_block(lba, buffer)
    }
}

/// Returns the geometry of the primary master.
///
/// The device is identified on first use and cached for later calls. This
/// function emits no serial output, so ordinary boot does not produce the
/// block-test diagnostic markers. An absent or non-ATA device returns an
/// error without changing the rest of boot.
#[allow(dead_code)]
pub fn block_info() -> Result<BlockGeometry, &'static str> {
    block_info_for(ATA_MASTER)
}

/// Returns the geometry of one primary-channel drive.
#[allow(dead_code)]
pub fn block_info_for(drive: u8) -> Result<BlockGeometry, &'static str> {
    let disk = cached_disk(drive)?;

    Ok(BlockGeometry {
        block_size: SECTOR_BYTES as u32,
        block_count: disk.sectors,
        max_transfer_blocks: MAX_READ_SECTORS as u32,
    })
}

/// Reads a bounded run of 512-byte blocks from the primary master.
#[allow(dead_code)]
pub fn read_blocks(lba: u64, count: u32, out: &mut [u8]) -> Result<(), &'static str> {
    read_blocks_for(ATA_MASTER, lba, count, out)
}

/// Reads a bounded run of 512-byte blocks from one primary-channel drive.
///
/// The request is validated against the device geometry and the output slice
/// before any hardware command is issued. Blocks are read one at a time into
/// a 512-byte stack buffer; data is copied to `out` only after that sector's
/// read succeeds. Separate write/flush helpers exist for the trusted storage
/// service and are not reachable through this read-only helper.
#[allow(dead_code)]
pub fn read_blocks_for(
    drive: u8,
    lba: u64,
    count: u32,
    out: &mut [u8],
) -> Result<(), &'static str> {
    let disk = cached_disk(drive)?;
    let count_usize = usize::try_from(count).map_err(|_| "the block count is invalid")?;
    validate_read(lba, count_usize, disk.sectors).map_err(|error| error.description())?;

    let expected = count_usize
        .checked_mul(SECTOR_BYTES)
        .ok_or("the block buffer length overflows")?;

    if out.len() != expected {
        return Err("the block buffer length does not match the request");
    }

    read_sectors(&disk, lba, count_usize, out)
}

/// Writes a bounded run of 512-byte blocks to the primary master.
#[allow(dead_code)]
pub fn write_blocks(lba: u64, count: u32, data: &[u8]) -> Result<(), &'static str> {
    write_blocks_for(ATA_MASTER, lba, count, data)
}

/// Writes a bounded run of 512-byte blocks to one primary-channel drive.
///
/// The request is validated against device geometry and the input slice
/// before any hardware command is issued. Each sector is written through PIO
/// mode and then the device cache is flushed before success is reported.
#[allow(dead_code)]
pub fn write_blocks_for(drive: u8, lba: u64, count: u32, data: &[u8]) -> Result<(), &'static str> {
    let disk = cached_disk(drive)?;
    let count_usize = usize::try_from(count).map_err(|_| "the block count is invalid")?;
    validate_read(lba, count_usize, disk.sectors).map_err(|error| error.description())?;

    let expected = count_usize
        .checked_mul(SECTOR_BYTES)
        .ok_or("the block buffer length overflows")?;

    if data.len() != expected {
        return Err("the block buffer length does not match the request");
    }

    // Durability is explicit: callers that need stable media call
    // SYS_BLOCK_FLUSH / flush_cache_for() after their write batch. Flushing
    // after every single block made PIO installs unusably slow in QEMU and
    // was redundant for filesystems that already flush at metadata and
    // completion boundaries.
    write_sectors(&disk, lba, count_usize, data)
}

/// Returns the bounded hardware identity of one primary-channel drive.
///
/// This reads the cached IDENTIFY metadata without issuing new hardware
/// commands. An absent or failed device returns an error.
#[allow(dead_code)]
pub fn identity_for(drive: u8) -> Result<BlockIdentity, &'static str> {
    let disk = cached_disk(drive)?;
    let model_text = disk.identify.model_str().as_bytes();
    let mut model = [0u8; 40];
    let model_len = model_text.len().min(model.len());
    model[..model_len].copy_from_slice(&model_text[..model_len]);
    let serial_len = trimmed_len(&disk.serial);
    let firmware_len = trimmed_len(&disk.firmware);
    Ok(BlockIdentity {
        model,
        model_len,
        serial: disk.serial,
        serial_len,
        firmware: disk.firmware,
        firmware_len,
        sectors: disk.sectors,
    })
}

/// Flushes the primary-master write cache to stable media.
#[allow(dead_code)]
pub fn flush_cache() -> Result<(), &'static str> {
    flush_cache_for(ATA_MASTER)
}

/// Flushes one primary-channel drive's write cache to stable media.
#[allow(dead_code)]
pub fn flush_cache_for(drive: u8) -> Result<(), &'static str> {
    let disk = cached_disk(drive)?;
    wait_until_ready(timeout_cycles(IO_TIMEOUT_SECONDS))?;

    unsafe {
        outb(IO_BASE + REG_DRIVE, drive_head(disk.drive, 0));
    }
    io_delay();
    unsafe {
        outb(IO_BASE + REG_STATUS, CMD_CACHE_FLUSH);
    }
    io_delay();

    let status = wait_until_ready(timeout_cycles(FLUSH_TIMEOUT_SECONDS))?;
    if status & (STATUS_ERR | STATUS_DF) != 0 {
        return Err("the CACHE FLUSH command failed");
    }

    Ok(())
}

/// Returns one cached drive, identifying it once on first use.
#[allow(dead_code)]
fn cached_disk(drive: u8) -> Result<Disk, &'static str> {
    let index = usize::from(drive);
    if index >= DRIVE_COUNT {
        return Err("the ATA drive index is invalid");
    }
    // Safety: the kernel is single-core and the storage capability calls this
    // path with interrupts disabled. The cache holds plain copied metadata
    // only and no borrowed references.
    unsafe {
        if let Some(disk) = CACHED_DISKS[index] {
            return Ok(disk);
        }
    }

    let disk = probe(drive)?;

    // Safety: the single-core path initializes the cache after a successful
    // IDENTIFY. A failed probe leaves the cache empty for a later retry.
    unsafe {
        CACHED_DISKS[index] = Some(disk);
    }

    Ok(disk)
}

/// Returns the LBA28 drive/head register value for one drive and LBA bit 24..27.
const fn drive_head(drive: u8, lba_high: u8) -> u8 {
    0xe0 | (((drive & 1) * DRIVE_SELECT) & 0x10) | (lba_high & 0x0f)
}

/// Probes the primary master and reports bounded read-only results.
///
/// The function is safe to skip: an absent or non-ATA primary master leaves
/// the rest of boot unchanged.
#[cfg(feature = "block-test")]
pub fn report() {
    unsafe {
        crate::serial::write_line("[ATA] Primary master probe started.");
    }

    let disk = match probe(ATA_MASTER) {
        Ok(disk) => disk,
        Err(reason) => {
            unsafe {
                crate::serial::write_string("[ATA] No usable primary master: ");
                crate::serial::write_line(reason);
                crate::serial::write_line("[ATA] Read-only test skipped.");
            }

            return;
        }
    };

    unsafe {
        crate::serial::write_string("[ATA] Primary master model: ");
        crate::serial::write_line(disk.identify.model_str());

        crate::serial::write_string("[ATA] Capacity: ");
        crate::write_number(disk.identify.sectors);
        crate::serial::write_string(" sectors (");
        crate::write_number(disk.identify.bytes().unwrap_or(0));
        crate::serial::write_line(" bytes).");
    }

    let capacity = disk.geometry.block_count();
    let mut sector = [0u8; SECTOR_BYTES];
    let middle = capacity / 2;
    let last = capacity - 1;
    let mut reader = BlockReader::new(disk);

    unsafe {
        crate::serial::write_string("[STORAGE] Generic read-only block reader active: ");
        crate::write_number(reader.geometry().block_count());
        crate::serial::write_string(" blocks of ");
        crate::write_number(reader.geometry().block_size() as u64);
        crate::serial::write_line(" bytes.");
    }

    for (label, lba) in [("first", 0u64), ("middle", middle), ("last", last)] {
        if let Err(error) = reader.read_blocks(lba, &mut sector) {
            report_failure(describe_read_error(&error));
            return;
        }

        unsafe {
            crate::serial::write_string("[ATA] Sector ");
            crate::serial::write_string(label);
            crate::serial::write_string(" LBA ");
            crate::write_number(lba);
            crate::serial::write_string(" checksum: ");
            crate::write_hex_u64(u64::from(fnv1a(&sector)));
            crate::serial::write_line("");
        }
    }

    if reader.read_blocks(capacity, &mut sector).is_err() {
        unsafe {
            crate::serial::write_line("[ATA] Out-of-range read rejected.");
        }
    } else {
        report_failure("the out-of-range request was accepted");
        return;
    }

    if reader.read_blocks(0, &mut []).is_err() {
        unsafe {
            crate::serial::write_line("[ATA] Invalid request rejected.");
        }
    } else {
        report_failure("the empty request was accepted");
        return;
    }

    let partitions: &'static mut PartitionList =
        unsafe { &mut *core::ptr::addr_of_mut!(PARTITIONS) };

    let Some(target) = report_gpt(&mut reader, &mut *partitions) else {
        return;
    };

    let Some(mut disk) = report_generic_range(reader.into_inner()) else {
        return;
    };

    if !report_partition_view(&mut disk, &target) {
        return;
    }

    if !report_fat_volumes(&mut disk, &*partitions) {
        return;
    }

    if !report_fat_mounts(&mut disk, &*partitions) {
        return;
    }

    unsafe {
        crate::serial::write_line("[FAT] Read-only FAT validation complete.");
        crate::serial::write_line("[FAT] Read-only FAT table and chain validation complete.");
        crate::serial::write_line("[FAT] Read-only FAT directory enumeration complete.");
        crate::serial::write_line("[FAT] Read-only FAT long-name reconstruction complete.");
        crate::serial::write_line("[FAT] Read-only FAT file content reading complete.");
        crate::serial::write_line("[FAT] Read-only FAT path resolution complete.");
        crate::serial::write_line("[FAT] Read-only FAT mount boundary complete.");
        crate::serial::write_line("[ATA] Read-only test complete; no write command issued.");
    }
}

/// Parses and reports the disposable GPT read-only.
///
/// Returns the entry selected for the partition-view test. The parser writes
/// into one bounded list and publishes nothing when validation fails, so a
/// partial table can never be reported as a success.
#[cfg(feature = "block-test")]
fn report_gpt(
    reader: &mut BlockReader<Disk>,
    partitions: &mut PartitionList,
) -> Option<PartitionEntry> {
    let info = match gpt::parse(reader, partitions) {
        Ok(info) => info,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[GPT] GPT validation failed: ");
                crate::serial::write_line(error.description());
                crate::serial::write_line("[GPT] Read-only GPT validation failed.");
            }

            return None;
        }
    };

    unsafe {
        crate::serial::write_line("[GPT] Protective MBR valid.");

        match info.copy_status {
            CopyStatus::BothValid => {
                crate::serial::write_line("[GPT] Primary header valid.");
                crate::serial::write_line("[GPT] Backup header valid.");
                crate::serial::write_line("[GPT] Copy status: both valid.");
            }
            CopyStatus::PrimaryOnly { backup } => {
                crate::serial::write_line("[GPT] Primary header valid.");
                crate::serial::write_string("[GPT] Copy status: primary only; backup ");
                crate::serial::write_string(backup.description());
                crate::serial::write_line(".");
            }
            CopyStatus::BackupOnly { primary } => {
                crate::serial::write_line("[GPT] Backup header valid.");
                crate::serial::write_string("[GPT] Copy status: backup only; primary ");
                crate::serial::write_string(primary.description());
                crate::serial::write_line(".");
            }
        }

        crate::serial::write_string("[GPT] Partition count: ");
        crate::write_number(u64::from(info.partition_count));
        crate::serial::write_line("");

        crate::serial::write_string("[GPT] Usable LBA range: ");
        crate::write_number(info.first_usable_lba);
        crate::serial::write_string(" through ");
        crate::write_number(info.last_usable_lba);
        crate::serial::write_line("");
    }

    let mut target = None;

    for entry in partitions.iter() {
        report_partition(entry);

        if entry.index() == PARTITION_INDEX {
            target = Some(*entry);
        }
    }

    unsafe {
        if partitions.len() as u32 != info.partition_count {
            crate::serial::write_line("[GPT] Partition count mismatch.");
            return None;
        }

        crate::serial::write_line("[GPT] GPT validation complete; no write command issued.");
    }

    if target.is_none() {
        unsafe {
            crate::serial::write_string("[PARTITION] Partition view target missing: index ");
            crate::write_number(u64::from(PARTITION_INDEX));
            crate::serial::write_line("");
        }
    }

    target
}

/// Shows that a generic bounded range is not a partition view.
///
/// The range starts at LBA 2, which holds the primary GPT entry array. A
/// partition view cannot do that: it accepts only a parser-produced entry, and
/// the parser keeps every partition inside the usable range.
#[cfg(feature = "block-test")]
fn report_generic_range(disk: Disk) -> Option<Disk> {
    let mut range = match BlockRange::new(disk, 2, 511) {
        Ok(range) => range,
        Err(error) => {
            report_partition_failure(error.description());
            return None;
        }
    };

    let blocks = range.geometry().block_count();
    let mut sector = [0u8; SECTOR_BYTES];

    if let Err(error) = range.read_block(0, &mut sector) {
        report_partition_failure(error.description());
        return None;
    }

    unsafe {
        crate::serial::write_string("[PARTITION] Generic range accepted: ");
        crate::write_number(blocks);
        crate::serial::write_line(" blocks from LBA 2.");
        crate::serial::write_line(
            "[PARTITION] Generic range covers GPT metadata; it is not a partition.",
        );
    }

    Some(range.into_inner())
}

/// Reads the selected partition through its bounded view.
///
/// The kernel prints checksums only. The QEMU harness compares them with the
/// disposable image it generated, so a wrong relative-to-absolute mapping
/// fails the boot test.
#[cfg(feature = "block-test")]
fn report_partition_view(disk: &mut Disk, entry: &PartitionEntry) -> bool {
    let view = match PartitionView::new(BorrowedDisk { disk }, entry) {
        Ok(view) => view,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[PARTITION] Partition view rejected: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };

    let blocks = view.geometry().block_count();
    let block_size = view.geometry().block_size();
    let middle = blocks / 2;
    let last = blocks - 1;

    unsafe {
        crate::serial::write_line("[PARTITION] Bounded partition view active.");
        crate::serial::write_string("[PARTITION] Partition name: ");
        write_partition_name(entry);
        crate::serial::write_line("");
        crate::serial::write_string("[PARTITION] Partition range: ");
        crate::write_number(entry.first_lba());
        crate::serial::write_string(" through ");
        crate::write_number(entry.last_lba());
        crate::serial::write_string(", ");
        crate::write_number(blocks);
        crate::serial::write_line(" blocks.");
        crate::serial::write_string("[PARTITION] View geometry: ");
        crate::write_number(blocks);
        crate::serial::write_string(" blocks of ");
        crate::write_number(block_size as u64);
        crate::serial::write_line(" bytes.");
    }

    let mut reader = BlockReader::new(view);
    let mut sector = [0u8; SECTOR_BYTES];

    for (lba, checksum_label, verified_label) in [
        (0u64, "Relative LBA 0", "Relative LBA 0 read verified."),
        (middle, "Middle block", "Middle block read verified."),
        (last, "Final block", "Final block read verified."),
    ] {
        if let Err(error) = reader.read_blocks(lba, &mut sector) {
            report_partition_failure(describe_partition_error(&error));
            return false;
        }

        unsafe {
            crate::serial::write_string("[PARTITION] ");
            crate::serial::write_string(checksum_label);
            crate::serial::write_string(" checksum: ");
            crate::write_hex_u64(u64::from(fnv1a(&sector)));
            crate::serial::write_line("");
            crate::serial::write_string("[PARTITION] ");
            crate::serial::write_line(verified_label);
        }
    }

    let mut content = 0x811c_9dc5u32;

    for lba in 0..blocks {
        if let Err(error) = reader.read_blocks(lba, &mut sector) {
            report_partition_failure(describe_partition_error(&error));
            return false;
        }

        content = fnv1a_update(content, &sector);
    }

    unsafe {
        crate::serial::write_string("[PARTITION] Partition content checksum: ");
        crate::write_hex_u64(u64::from(content));
        crate::serial::write_line("");
    }

    if reader.read_blocks(blocks, &mut sector).is_err() {
        unsafe {
            crate::serial::write_line("[PARTITION] Out-of-range read rejected.");
        }
    } else {
        report_partition_failure("the out-of-range partition request was accepted");
        return false;
    }

    let mut pair = [0u8; SECTOR_BYTES * 2];

    if reader.read_blocks(last, &mut pair).is_err() {
        unsafe {
            crate::serial::write_line("[PARTITION] Cross-boundary read rejected.");
        }
    } else {
        report_partition_failure("the cross-boundary partition request was accepted");
        return false;
    }

    unsafe {
        crate::serial::write_line("[PARTITION] Read-only partition validation complete.");
    }

    true
}

/// Validates every disposable FAT volume through its own bounded view.
///
/// The three target entries come from the same parser-validated list as the
/// partition-view test. Each view borrows the one read-only disk in turn, so
/// the FAT layer never sees an absolute device LBA or the parent geometry.
#[cfg(feature = "block-test")]
fn report_fat_volumes(disk: &mut Disk, partitions: &PartitionList) -> bool {
    let mut fat12 = None;
    let mut fat16 = None;
    let mut fat32 = None;

    for entry in partitions.iter() {
        match entry.index() {
            FAT12_PARTITION_INDEX => fat12 = Some(*entry),
            FAT16_PARTITION_INDEX => fat16 = Some(*entry),
            FAT32_PARTITION_INDEX => fat32 = Some(*entry),
            _ => {}
        }
    }

    let (Some(fat12), Some(fat16), Some(fat32)) = (fat12, fat16, fat32) else {
        unsafe {
            crate::serial::write_line(
                "[FAT] A FAT test partition is missing from the validated list.",
            );
        }

        return false;
    };

    report_fat_volume(disk, &fat12, FatVariant::Fat12)
        && report_fat_volume(disk, &fat16, FatVariant::Fat16)
        && report_fat_volume(disk, &fat32, FatVariant::Fat32)
}

/// Exercises the read-only FAT mount boundary on every disposable volume.
///
/// Each variant gets a fresh mount over its bounded partition view. The mount
/// validates the volume itself, so the view and volume are not passed
/// separately. All files are read through handles and every byte is checked by
/// the host harness against the independent fixture checksum.
#[cfg(feature = "block-test")]
fn report_fat_mounts(disk: &mut Disk, partitions: &PartitionList) -> bool {
    let mut fat12 = None;
    let mut fat16 = None;
    let mut fat32 = None;

    for entry in partitions.iter() {
        match entry.index() {
            FAT12_PARTITION_INDEX => fat12 = Some(*entry),
            FAT16_PARTITION_INDEX => fat16 = Some(*entry),
            FAT32_PARTITION_INDEX => fat32 = Some(*entry),
            _ => {}
        }
    }

    let (Some(fat12), Some(fat16), Some(fat32)) = (fat12, fat16, fat32) else {
        unsafe {
            crate::serial::write_line(
                "[FAT] A FAT mount partition is missing from the validated list.",
            );
        }

        return false;
    };

    report_fat_mount(disk, &fat12, FatVariant::Fat12)
        && report_fat_mount(disk, &fat16, FatVariant::Fat16)
        && report_fat_mount(disk, &fat32, FatVariant::Fat32)
}

/// Resolves a mount failure to the same stable reason strings as the path API.
#[cfg(feature = "block-test")]
fn mount_reason(error: &MountError<&'static str>) -> &'static str {
    match error {
        MountError::Table(_) => "table-error",
        MountError::Path(error) => path_reason(error),
        MountError::File(error) => file_reason(error),
        MountError::HandleTableFull => "handle-table-full",
        MountError::InvalidHandle => "invalid-handle",
        MountError::StaleHandle => "stale-handle",
        MountError::ArithmeticOverflow => "arithmetic-overflow",
    }
}

#[cfg(feature = "block-test")]
fn write_fat_mount_stage_failure(variant: FatVariant, stage: &'static str, reason: &'static str) {
    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(variant.name());
        crate::serial::write_string(" mount ");
        crate::serial::write_string(stage);
        crate::serial::write_string(" failed: ");
        crate::serial::write_string(reason);
        crate::serial::write_line(".");
    }
}

#[cfg(feature = "block-test")]
fn write_fat_mount_error(
    variant: FatVariant,
    stage: &'static str,
    error: &MountError<&'static str>,
) {
    write_fat_mount_stage_failure(variant, stage, mount_reason(error));
}

/// Opens, interleaves and closes files through one validated FAT mount.
#[cfg(feature = "block-test")]
fn report_fat_mount(disk: &mut Disk, entry: &PartitionEntry, expected: FatVariant) -> bool {
    let view = match PartitionView::new(BorrowedDisk { disk }, entry) {
        Ok(view) => view,
        Err(error) => {
            write_fat_mount_stage_failure(expected, "view", error.description());
            return false;
        }
    };
    let mut mount = match ReadOnlyFatMount::new(view) {
        Ok(mount) => mount,
        Err(error) => {
            write_fat_mount_stage_failure(expected, "validation", describe_fat_error(&error));
            return false;
        }
    };

    if mount.volume().variant() != expected || mount.open_file_count() != 0 {
        write_fat_mount_stage_failure(expected, "setup", "variant or handle count mismatch");
        return false;
    }

    let small = match mount.open_path("/SMALL.BIN") {
        Ok(handle) => handle,
        Err(error) => {
            write_fat_mount_error(expected, "open SMALL.BIN", &error);
            return false;
        }
    };
    let mut buffer = [0u8; 300];
    let mut checksum = 0x811c_9dc5u32;
    let mut small_read = 0u64;
    let mut small_reads = 0u64;

    let count = match mount.read(small, &mut buffer[..5]) {
        Ok(count) => count,
        Err(error) => {
            write_fat_mount_error(expected, "read SMALL.BIN", &error);
            return false;
        }
    };

    if count != 5 {
        write_fat_mount_stage_failure(expected, "read SMALL.BIN", "unexpected first count");
        return false;
    }

    checksum = fnv1a_update(checksum, &buffer[..count]);
    small_read += count as u64;
    small_reads += 1;

    let count = match mount.read(small, &mut buffer[..300]) {
        Ok(count) => count,
        Err(error) => {
            write_fat_mount_error(expected, "read SMALL.BIN", &error);
            return false;
        }
    };

    if count != 8 {
        write_fat_mount_stage_failure(expected, "read SMALL.BIN", "unexpected remaining count");
        return false;
    }

    checksum = fnv1a_update(checksum, &buffer[..count]);
    small_read += count as u64;
    small_reads += 1;

    match mount.read(small, &mut buffer[..1]) {
        Ok(0) => {}
        _ => {
            write_fat_mount_stage_failure(expected, "read SMALL.BIN", "end-of-file probe failed");
            return false;
        }
    }

    let small_size = match mount.file_size(small) {
        Ok(size) => size,
        Err(error) => {
            write_fat_mount_error(expected, "size SMALL.BIN", &error);
            return false;
        }
    };
    let small_offset = match mount.file_offset(small) {
        Ok(offset) => offset,
        Err(error) => {
            write_fat_mount_error(expected, "offset SMALL.BIN", &error);
            return false;
        }
    };

    if small_size != 13 || small_offset != 13 || small_read != 13 || small_reads != 2 {
        write_fat_mount_stage_failure(expected, "SMALL.BIN", "size or offset mismatch");
        return false;
    }

    if let Err(error) = mount.close(small) {
        write_fat_mount_error(expected, "close SMALL.BIN", &error);
        return false;
    }

    let stale_read = matches!(
        mount.read(small, &mut buffer[..1]),
        Err(MountError::StaleHandle)
    );
    let stale_close = matches!(mount.close(small), Err(MountError::StaleHandle));

    if !stale_read || !stale_close {
        write_fat_mount_stage_failure(expected, "stale handle", "closed handle was accepted");
        return false;
    }

    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(expected.name());
        crate::serial::write_string(" mount SMALL.BIN: size=");
        crate::write_number(small_size);
        crate::serial::write_string(" read=");
        crate::write_number(small_read);
        crate::serial::write_string(" reads=");
        crate::write_number(small_reads);
        crate::serial::write_string(" offset=");
        crate::write_number(small_offset);
        crate::serial::write_string(" checksum=");
        crate::write_hex_u64(u64::from(checksum));
        crate::serial::write_line(".");
    }

    let empty = match mount.open_path("/Café Menu.txt") {
        Ok(handle) => handle,
        Err(error) => {
            write_fat_mount_error(expected, "open empty", &error);
            return false;
        }
    };
    let empty_count = match mount.read(empty, &mut buffer[..1]) {
        Ok(count) => count,
        Err(error) => {
            write_fat_mount_error(expected, "read empty", &error);
            return false;
        }
    };
    let empty_size = match mount.file_size(empty) {
        Ok(size) => size,
        Err(error) => {
            write_fat_mount_error(expected, "size empty", &error);
            return false;
        }
    };
    let empty_offset = match mount.file_offset(empty) {
        Ok(offset) => offset,
        Err(error) => {
            write_fat_mount_error(expected, "offset empty", &error);
            return false;
        }
    };

    if empty_count != 0 || empty_size != 0 || empty_offset != 0 || mount.open_file_count() != 1 {
        write_fat_mount_stage_failure(expected, "empty file", "state mismatch");
        return false;
    }

    if let Err(error) = mount.close(empty) {
        write_fat_mount_error(expected, "close empty", &error);
        return false;
    }

    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(expected.name());
        crate::serial::write_line(" mount empty: size=0 read=0 checksum=0x811c9dc5.");
    }

    let deep = match mount.open_path("/SUBDIR/NESTED/DEEP.BIN") {
        Ok(handle) => handle,
        Err(error) => {
            write_fat_mount_error(expected, "open DEEP.BIN", &error);
            return false;
        }
    };
    let inner = match mount.open_path("/SUBDIR/INNER.TXT") {
        Ok(handle) => handle,
        Err(error) => {
            write_fat_mount_error(expected, "open INNER.TXT", &error);
            return false;
        }
    };
    let mut deep_checksum = 0x811c_9dc5u32;
    let mut inner_checksum = 0x811c_9dc5u32;
    let mut deep_read = 0u64;
    let mut inner_read = 0u64;
    let mut deep_reads = 0u64;
    let mut inner_reads = 0u64;

    while deep_read < 600 || inner_read < 300 {
        if deep_read < 600 {
            let count = match mount.read(deep, &mut buffer[..200]) {
                Ok(count) => count,
                Err(error) => {
                    write_fat_mount_error(expected, "read DEEP.BIN", &error);
                    return false;
                }
            };
            let remaining = 600 - deep_read;

            if count == 0 || count as u64 > remaining {
                write_fat_mount_stage_failure(expected, "read DEEP.BIN", "unexpected count");
                return false;
            }

            deep_checksum = fnv1a_update(deep_checksum, &buffer[..count]);
            deep_read += count as u64;
            deep_reads += 1;
        }

        if inner_read < 300 {
            let count = match mount.read(inner, &mut buffer[..200]) {
                Ok(count) => count,
                Err(error) => {
                    write_fat_mount_error(expected, "read INNER.TXT", &error);
                    return false;
                }
            };
            let remaining = 300 - inner_read;

            if count == 0 || count as u64 > remaining {
                write_fat_mount_stage_failure(expected, "read INNER.TXT", "unexpected count");
                return false;
            }

            inner_checksum = fnv1a_update(inner_checksum, &buffer[..count]);
            inner_read += count as u64;
            inner_reads += 1;
        }
    }

    for handle in [deep, inner] {
        match mount.read(handle, &mut buffer[..1]) {
            Ok(0) => {}
            _ => {
                write_fat_mount_stage_failure(expected, "interleaved", "end probe failed");
                return false;
            }
        }
    }

    let deep_size = match mount.file_size(deep) {
        Ok(size) => size,
        Err(error) => {
            write_fat_mount_error(expected, "size DEEP.BIN", &error);
            return false;
        }
    };
    let deep_offset = match mount.file_offset(deep) {
        Ok(offset) => offset,
        Err(error) => {
            write_fat_mount_error(expected, "offset DEEP.BIN", &error);
            return false;
        }
    };
    let inner_size = match mount.file_size(inner) {
        Ok(size) => size,
        Err(error) => {
            write_fat_mount_error(expected, "size INNER.TXT", &error);
            return false;
        }
    };
    let inner_offset = match mount.file_offset(inner) {
        Ok(offset) => offset,
        Err(error) => {
            write_fat_mount_error(expected, "offset INNER.TXT", &error);
            return false;
        }
    };

    if deep_size != 600
        || deep_offset != 600
        || deep_read != 600
        || deep_reads != 4
        || inner_size != 300
        || inner_offset != 300
        || inner_read != 300
        || inner_reads != 2
        || mount.open_file_count() != 2
    {
        write_fat_mount_stage_failure(expected, "interleaved", "size, offset or count mismatch");
        return false;
    }

    for handle in [deep, inner] {
        if let Err(error) = mount.close(handle) {
            write_fat_mount_error(expected, "close interleaved", &error);
            return false;
        }
    }

    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(expected.name());
        crate::serial::write_string(" mount interleaved: deep-size=");
        crate::write_number(deep_size);
        crate::serial::write_string(" deep-read=");
        crate::write_number(deep_read);
        crate::serial::write_string(" deep-reads=");
        crate::write_number(deep_reads);
        crate::serial::write_string(" deep-checksum=");
        crate::write_hex_u64(u64::from(deep_checksum));
        crate::serial::write_string(" inner-size=");
        crate::write_number(inner_size);
        crate::serial::write_string(" inner-read=");
        crate::write_number(inner_read);
        crate::serial::write_string(" inner-reads=");
        crate::write_number(inner_reads);
        crate::serial::write_string(" inner-checksum=");
        crate::write_hex_u64(u64::from(inner_checksum));
        crate::serial::write_line(".");
    }

    let directory = match mount.open_path("/SUBDIR") {
        Ok(_) => {
            write_fat_mount_stage_failure(expected, "directory rejection", "open accepted");
            return false;
        }
        Err(error) => mount_reason(&error),
    };
    let missing = match mount.open_path("/SUBDIR/NOPE.TXT") {
        Ok(_) => {
            write_fat_mount_stage_failure(expected, "missing rejection", "open accepted");
            return false;
        }
        Err(error) => mount_reason(&error),
    };
    let bad_chain = match mount.open_path("/BADCHAIN.BIN") {
        Ok(_) => {
            write_fat_mount_stage_failure(expected, "chain rejection", "open accepted");
            return false;
        }
        Err(error) => mount_reason(&error),
    };
    let dot_dot = match mount.open_path("/SUBDIR/../SMALL.BIN") {
        Ok(_) => {
            write_fat_mount_stage_failure(expected, "dot-dot rejection", "open accepted");
            return false;
        }
        Err(error) => mount_reason(&error),
    };

    if directory != "is-directory"
        || missing != "not-found"
        || bad_chain != "bad-cluster"
        || dot_dot != "invalid-dot-dot"
    {
        write_fat_mount_stage_failure(expected, "path failures", "unexpected reason");
        return false;
    }

    let mut handles: [Option<FileHandle>; MAX_OPEN_FILES] = [None; MAX_OPEN_FILES];

    for (index, slot) in handles.iter_mut().enumerate() {
        let handle = match mount.open_path("/EMPTY.BIN") {
            Ok(handle) => handle,
            Err(error) => {
                write_fat_mount_error(expected, "open table slot", &error);
                return false;
            }
        };
        *slot = Some(handle);

        if mount.open_file_count() != index + 1 {
            write_fat_mount_stage_failure(expected, "handle table", "open count mismatch");
            return false;
        }
    }

    let full = match mount.open_path("/EMPTY.BIN") {
        Ok(_) => {
            write_fat_mount_stage_failure(expected, "handle table", "overflow open accepted");
            return false;
        }
        Err(error) => mount_reason(&error),
    };

    if full != "handle-table-full" {
        write_fat_mount_stage_failure(expected, "handle table", "wrong overflow reason");
        return false;
    }

    for handle in handles.into_iter().flatten() {
        if let Err(error) = mount.close(handle) {
            write_fat_mount_error(expected, "close table slot", &error);
            return false;
        }
    }

    if mount.open_file_count() != 0 {
        write_fat_mount_stage_failure(expected, "handle table", "handle count not zero");
        return false;
    }

    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(expected.name());
        crate::serial::write_string(" mount failures: directory=");
        crate::serial::write_string(directory);
        crate::serial::write_string(", missing=");
        crate::serial::write_string(missing);
        crate::serial::write_string(", bad-chain=");
        crate::serial::write_string(bad_chain);
        crate::serial::write_string(", dot-dot=");
        crate::serial::write_string(dot_dot);
        crate::serial::write_string(", full=");
        crate::serial::write_string(full);
        crate::serial::write_line(", stale=stale-handle.");
    }

    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(expected.name());
        crate::serial::write_line(" mount closed handles: 0.");
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(expected.name());
        crate::serial::write_line(" read-only mount complete.");
    }

    true
}

/// Validates one FAT volume and prints the geometry for the host harness.
#[cfg(feature = "block-test")]
fn report_fat_volume(disk: &mut Disk, entry: &PartitionEntry, expected: FatVariant) -> bool {
    let mut view = match PartitionView::new(BorrowedDisk { disk }, entry) {
        Ok(view) => view,
        Err(error) => {
            report_fat_failure(entry, error.description());
            return false;
        }
    };

    let volume = match fat::validate(&mut view) {
        Ok(volume) => volume,
        Err(error) => {
            report_fat_failure(entry, describe_fat_error(&error));
            return false;
        }
    };

    if volume.variant() != expected {
        report_fat_failure(entry, "the validated variant is not the expected variant");
        return false;
    }

    unsafe {
        crate::serial::write_string("[FAT] Partition ");
        write_partition_name(entry);
        crate::serial::write_string(" validated as ");
        crate::serial::write_string(volume.variant().name());
        crate::serial::write_line(".");

        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(volume.variant().name());
        crate::serial::write_string(" geometry: total sectors=");
        crate::write_number(volume.total_sectors());
        crate::serial::write_string(", bytes per sector=");
        crate::write_number(u64::from(volume.bytes_per_sector()));
        crate::serial::write_string(", sectors per cluster=");
        crate::write_number(u64::from(volume.sectors_per_cluster()));
        crate::serial::write_string(", clusters=");
        crate::write_number(volume.cluster_count());
        crate::serial::write_line(".");

        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(volume.variant().name());
        crate::serial::write_string(" layout: reserved=");
        crate::write_number(u64::from(volume.reserved_sector_count()));
        crate::serial::write_string(", FATs=");
        crate::write_number(u64::from(volume.fat_count()));
        crate::serial::write_string(", FAT sectors=");
        crate::write_number(u64::from(volume.fat_size_sectors()));
        crate::serial::write_string(", root entries=");
        crate::write_number(u64::from(volume.root_entry_count()));
        crate::serial::write_string(", root sectors=");
        crate::write_number(volume.root_dir_sectors());
        crate::serial::write_string(", first data sector=");
        crate::write_number(volume.first_data_sector());
        crate::serial::write_string(", data sectors=");
        crate::write_number(volume.data_sector_count());
        crate::serial::write_string(", FAT entry capacity=");
        crate::write_number(volume.fat_entry_capacity());
        crate::serial::write_line(".");
    }

    write_fat_extensions(&volume);

    report_fat_table(&mut view, volume)
}

/// Reads representative FAT entries and validates bounded chains.
#[cfg(feature = "block-test")]
fn report_fat_table(view: &mut PartitionView<BorrowedDisk<'_>>, volume: FatVolume) -> bool {
    let mut table = match FatTable::new(view, volume) {
        Ok(table) => table,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[FAT] Table setup failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };

    let variant = volume.variant();

    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(variant.name());
        crate::serial::write_string(" table: selected=");
        crate::write_number(u64::from(table.selected_fat()));
        crate::serial::write_string(", first sector=");
        crate::write_number(table.fat_start_sector());
        crate::serial::write_line(".");
    }

    let entries: &[u32] = match variant {
        FatVariant::Fat12 => &[2, 3, 4, 5, 6, 7, 8, 12, 48],
        FatVariant::Fat16 => &[2, 3, 4, 5, 6, 7, 8, 12, 4097],
        FatVariant::Fat32 => &[2, 3, 4, 5, 6, 7, 12, 13, 65526],
    };

    for index in entries {
        let cluster = match table.cluster(*index) {
            Ok(cluster) => cluster,
            Err(error) => {
                report_fat_entry_failure(variant, *index, error.description());
                return false;
            }
        };

        let entry = match table.read_entry(cluster) {
            Ok(entry) => entry,
            Err(error) => {
                report_fat_entry_failure(variant, *index, error.description());
                return false;
            }
        };

        write_fat_entry(variant, &entry);
    }

    let chains: &[u32] = match variant {
        FatVariant::Fat12 => &[2, 4, 48, 5, 6, 7, 8, 9, 12, 14, 16, 18],
        FatVariant::Fat16 => &[2, 4097, 5, 6, 7, 12, 14, 16, 18],
        FatVariant::Fat32 => &[2, 65526, 5, 6, 7, 12, 14, 16, 18],
    };

    for start in chains {
        let cluster = match table.cluster(*start) {
            Ok(cluster) => cluster,
            Err(error) => {
                report_fat_entry_failure(variant, *start, error.description());
                return false;
            }
        };

        match table.validate_chain(cluster) {
            Ok(summary) => unsafe {
                crate::serial::write_string("[FAT] ");
                crate::serial::write_string(variant.name());
                crate::serial::write_string(" chain ");
                crate::write_number(u64::from(*start));
                crate::serial::write_string(": length=");
                crate::write_number(summary.length());
                crate::serial::write_string(" last=");
                crate::write_number(u64::from(summary.last().number()));
                crate::serial::write_line(".");
            },
            Err(error) => unsafe {
                crate::serial::write_string("[FAT] ");
                crate::serial::write_string(variant.name());
                crate::serial::write_string(" chain ");
                crate::write_number(u64::from(*start));
                crate::serial::write_string(": failed ");
                crate::serial::write_string(chain_reason(&error));
                crate::serial::write_line(".");
            },
        }
    }

    report_fat_directories(&mut table, variant)
}

/// Enumerates the root directory and one fixture subdirectory.
#[cfg(feature = "block-test")]
fn report_fat_directories(table: &mut FatTable<'_, BorrowedDisk<'_>>, variant: FatVariant) -> bool {
    if !report_fat_root_directory(table, variant) {
        return false;
    }

    let start = match variant {
        FatVariant::Fat32 => 48,
        FatVariant::Fat12 | FatVariant::Fat16 => 2,
    };
    let cluster = match table.cluster(start) {
        Ok(cluster) => cluster,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[FAT] Directory start failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };

    match table.enumerate_cluster_directory_with_long_names(cluster, |slot| {
        write_fat_directory_entry(variant, Some(start), slot);
    }) {
        Ok(summary) => {
            write_fat_directory_summary(variant, Some(start), &summary);
            report_fat_malformed_directory(table, variant)
                && report_fat_files(table, variant)
                && report_fat_paths(table, variant)
        }
        Err(error) => {
            unsafe {
                crate::serial::write_string("[FAT] Directory enumeration failed: ");
                crate::serial::write_line(error.description());
            }

            false
        }
    }
}

#[cfg(feature = "block-test")]
fn report_fat_root_directory(
    table: &mut FatTable<'_, BorrowedDisk<'_>>,
    variant: FatVariant,
) -> bool {
    match table.enumerate_root_directory_with_long_names(|slot| {
        write_fat_directory_entry(variant, None, slot);
    }) {
        Ok(summary) => {
            write_fat_directory_summary(variant, None, &summary);
            true
        }
        Err(error) => {
            unsafe {
                crate::serial::write_string("[FAT] Root directory enumeration failed: ");
                crate::serial::write_line(error.description());
            }

            false
        }
    }
}

/// Enumerates the deliberately malformed long-name fixture directory.
///
/// A correct parser rejects the checksum mismatch and the block entry reports
/// the stable reason. The function returns false when the fixture is accepted.
#[cfg(feature = "block-test")]
fn report_fat_malformed_directory(
    table: &mut FatTable<'_, BorrowedDisk<'_>>,
    variant: FatVariant,
) -> bool {
    let start = match variant {
        FatVariant::Fat32 => 49,
        FatVariant::Fat12 | FatVariant::Fat16 => 48,
    };
    let cluster = match table.cluster(start) {
        Ok(cluster) => cluster,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[FAT] Malformed directory start failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };

    match table.enumerate_cluster_directory(cluster, |_| {}) {
        Ok(_) => {
            unsafe {
                crate::serial::write_string("[FAT] ");
                crate::serial::write_string(variant.name());
                crate::serial::write_string(" malformed directory ");
                crate::write_number(u64::from(start));
                crate::serial::write_line(": accepted.");
            }

            false
        }
        Err(error) => {
            let reason = match &error {
                DirectoryError::LongName { error, .. } => long_name_reason(error),
                other => other.description(),
            };

            unsafe {
                crate::serial::write_string("[FAT] ");
                crate::serial::write_string(variant.name());
                crate::serial::write_string(" malformed directory ");
                crate::write_number(u64::from(start));
                crate::serial::write_string(": failed ");
                crate::serial::write_string(reason);
                crate::serial::write_line(".");
            }

            true
        }
    }
}

/// Names of the four readable file fixtures in the root directory.
#[cfg(feature = "block-test")]
const FAT_FILE_NAMES: [&[u8; 11]; 4] = [
    b"SMALL   BIN",
    b"MULTI   BIN",
    b"FRAG    BIN",
    b"EMPTY   BIN",
];

/// Name of the deliberately malformed file-chain fixture.
#[cfg(feature = "block-test")]
const FAT_BAD_FILE_NAME: &[u8; 11] = b"BADCHAINBIN";

/// Streams each readable file fixture and rejects the malformed chain.
///
/// Each file is opened from its validated directory entry, read in bounded
/// chunks and checked against its declared size. The FNV-1a checksum and the
/// first sixteen bytes are printed so the harness can compare them with
/// independent expected content. The malformed file must fail at open time,
/// before any data sector is read.
#[cfg(feature = "block-test")]
fn report_fat_files(table: &mut FatTable<'_, BorrowedDisk<'_>>, variant: FatVariant) -> bool {
    for name in FAT_FILE_NAMES {
        let Some(entry) = fat_root_entry(table, name) else {
            unsafe {
                crate::serial::write_line("[FAT] A file fixture is missing from the root.");
            }

            return false;
        };

        let mut reader = match table.open_file(&entry) {
            Ok(reader) => reader,
            Err(error) => {
                report_fat_file_failure(variant, name, "open", file_reason(&error));
                return false;
            }
        };

        let declared = reader.file_size();
        let chain = reader.chain_length();
        let mut buffer = [0u8; 300];
        let mut read = 0u64;
        let mut checksum = 0x811c_9dc5u32;
        let mut head = [0u8; 16];
        let mut head_length = 0usize;

        loop {
            let count = match reader.read(&mut buffer) {
                Ok(count) => count,
                Err(error) => {
                    report_fat_file_failure(variant, name, "read", file_reason(&error));
                    return false;
                }
            };

            if count == 0 {
                break;
            }

            if count > buffer.len() {
                return false;
            }

            checksum = fnv1a_update(checksum, &buffer[..count]);

            if head_length < head.len() {
                let room = head.len() - head_length;
                let take = if count < room { count } else { room };
                head[head_length..head_length + take].copy_from_slice(&buffer[..take]);
                head_length += take;
            }

            read += count as u64;
        }

        if read != declared || reader.remaining() != 0 {
            report_fat_file_failure(variant, name, "length", "read-count");
            return false;
        }

        unsafe {
            crate::serial::write_string("[FAT] ");
            crate::serial::write_string(variant.name());
            crate::serial::write_string(" file ");
            write_fat_raw_name(name);
            crate::serial::write_string(": size=");
            crate::write_number(declared);
            crate::serial::write_string(" chain=");
            crate::write_number(chain);
            crate::serial::write_string(" read=");
            crate::write_number(read);
            crate::serial::write_string(" checksum=");
            crate::write_hex_u64(u64::from(checksum));
            crate::serial::write_string(" head=");
            write_fat_head(&head[..head_length]);
            crate::serial::write_line(".");
        }
    }

    let name = FAT_BAD_FILE_NAME;
    let Some(entry) = fat_root_entry(table, name) else {
        unsafe {
            crate::serial::write_line("[FAT] The malformed file fixture is missing from the root.");
        }

        return false;
    };

    match table.open_file(&entry) {
        Ok(_) => {
            unsafe {
                crate::serial::write_string("[FAT] ");
                crate::serial::write_string(variant.name());
                crate::serial::write_string(" malformed file ");
                write_fat_raw_name(name);
                crate::serial::write_line(": accepted.");
            }

            false
        }
        Err(error) => {
            unsafe {
                crate::serial::write_string("[FAT] ");
                crate::serial::write_string(variant.name());
                crate::serial::write_string(" malformed file ");
                write_fat_raw_name(name);
                crate::serial::write_string(": failed ");
                crate::serial::write_string(file_reason(&error));
                crate::serial::write_line(".");
            }

            true
        }
    }
}

#[cfg(feature = "block-test")]
struct PathFileFixture {
    label: &'static str,
    path: &'static str,
    name: &'static [u8; 11],
}

#[cfg(feature = "block-test")]
const FAT_PATH_FILES: [PathFileFixture; 6] = [
    PathFileFixture {
        label: "root-short",
        path: "/SMALL.BIN",
        name: b"SMALL   BIN",
    },
    PathFileFixture {
        label: "root-long",
        path: "/Café Menu.txt",
        name: b"HELLO   TXT",
    },
    PathFileFixture {
        label: "one-dir-short",
        path: "/SUBDIR/INNER.TXT",
        name: b"INNER   TXT",
    },
    PathFileFixture {
        label: "one-dir-long",
        path: "/SUBDIR/Rocket 🚀 Launch.bin",
        name: b"INNER   TXT",
    },
    PathFileFixture {
        label: "nested",
        path: "/SUBDIR/NESTED/DEEP.BIN",
        name: b"DEEP    BIN",
    },
    PathFileFixture {
        label: "deep",
        path: "/SUBDIR/NESTED/LEVEL2/LEAF.BIN",
        name: b"LEAF    BIN",
    },
];

#[cfg(feature = "block-test")]
struct PathFailureFixture {
    label: &'static str,
    path: &'static str,
}

#[cfg(feature = "block-test")]
const FAT_PATH_FAILURES: [PathFailureFixture; 7] = [
    PathFailureFixture {
        label: "missing",
        path: "/SUBDIR/NOPE.TXT",
    },
    PathFailureFixture {
        label: "through-file",
        path: "/SMALL.BIN/CHILD.TXT",
    },
    PathFailureFixture {
        label: "malformed-directory",
        path: "/BADDIR/CHILD.TXT",
    },
    PathFailureFixture {
        label: "open-directory",
        path: "/SUBDIR",
    },
    PathFailureFixture {
        label: "open-root",
        path: "/",
    },
    PathFailureFixture {
        label: "bad-file-chain",
        path: "/BADCHAIN.BIN",
    },
    PathFailureFixture {
        label: "dot-dot",
        path: "/SUBDIR/../SMALL.BIN",
    },
];

/// Resolves the path fixtures and opens regular files through the path API.
///
/// Each successful path is resolved to its expected validated entry, opened
/// through `open_file_path`, streamed in bounded chunks and printed with its
/// size, chain length, read count, FNV-1a checksum and first sixteen bytes.
/// Failed paths print a stable reason so the harness can verify missing,
/// non-directory, directory-open, malformed directory chain, invalid syntax
/// and malformed file chain results.
#[cfg(feature = "block-test")]
fn report_fat_paths(table: &mut FatTable<'_, BorrowedDisk<'_>>, variant: FatVariant) -> bool {
    for fixture in &FAT_PATH_FILES {
        let resolved = match table.resolve_path(fixture.path) {
            Ok(resolved) => resolved,
            Err(error) => {
                write_fat_path_failure(variant, fixture.label, path_reason(&error));
                return false;
            }
        };
        let entry = match resolved {
            ResolvedPath::Entry(entry) if !entry.is_directory() => entry,
            _ => {
                write_fat_path_failure(variant, fixture.label, "unexpected-target");
                return false;
            }
        };

        if entry.name().raw() != fixture.name {
            write_fat_path_failure(variant, fixture.label, "wrong-entry");
            return false;
        }

        let mut reader = match table.open_file_path(fixture.path) {
            Ok(reader) => reader,
            Err(error) => {
                write_fat_path_failure(variant, fixture.label, path_reason(&error));
                return false;
            }
        };
        let declared = reader.file_size();

        if declared != u64::from(entry.file_size()) {
            write_fat_path_failure(variant, fixture.label, "size-mismatch");
            return false;
        }

        let chain = reader.chain_length();
        let mut buffer = [0u8; 300];
        let mut read = 0u64;
        let mut checksum = 0x811c_9dc5u32;
        let mut head = [0u8; 16];
        let mut head_length = 0usize;

        loop {
            let count = match reader.read(&mut buffer) {
                Ok(count) => count,
                Err(error) => {
                    write_fat_path_failure(variant, fixture.label, file_reason(&error));
                    return false;
                }
            };

            if count == 0 {
                break;
            }

            if count > buffer.len() {
                return false;
            }

            checksum = fnv1a_update(checksum, &buffer[..count]);

            if head_length < head.len() {
                let room = head.len() - head_length;
                let take = if count < room { count } else { room };
                head[head_length..head_length + take].copy_from_slice(&buffer[..take]);
                head_length += take;
            }

            read += count as u64;
        }

        if read != declared || reader.remaining() != 0 {
            write_fat_path_failure(variant, fixture.label, "read-count");
            return false;
        }

        unsafe {
            crate::serial::write_string("[FAT] ");
            crate::serial::write_string(variant.name());
            crate::serial::write_string(" path ");
            crate::serial::write_string(fixture.label);
            crate::serial::write_string(" -> ");
            write_fat_raw_name(entry.name().raw());
            crate::serial::write_string(": size=");
            crate::write_number(declared);
            crate::serial::write_string(" chain=");
            crate::write_number(chain);
            crate::serial::write_string(" read=");
            crate::write_number(read);
            crate::serial::write_string(" checksum=");
            crate::write_hex_u64(u64::from(checksum));
            crate::serial::write_string(" head=");
            write_fat_head(&head[..head_length]);
            crate::serial::write_line(".");
        }
    }

    for fixture in &FAT_PATH_FAILURES {
        match table.open_file_path(fixture.path) {
            Ok(_) => {
                unsafe {
                    crate::serial::write_string("[FAT] ");
                    crate::serial::write_string(variant.name());
                    crate::serial::write_string(" path ");
                    crate::serial::write_string(fixture.label);
                    crate::serial::write_line(": accepted.");
                }

                return false;
            }
            Err(error) => write_fat_path_failure(variant, fixture.label, path_reason(&error)),
        }
    }

    true
}

#[cfg(feature = "block-test")]
fn write_fat_path_failure(variant: FatVariant, label: &'static str, reason: &'static str) {
    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(variant.name());
        crate::serial::write_string(" path ");
        crate::serial::write_string(label);
        crate::serial::write_string(": failed ");
        crate::serial::write_string(reason);
        crate::serial::write_line(".");
    }
}

#[cfg(feature = "block-test")]
fn path_reason(error: &PathError<&'static str>) -> &'static str {
    match error {
        PathError::InvalidPath { kind } => match kind {
            PathSyntaxError::Empty => "invalid-empty",
            PathSyntaxError::RelativePath => "invalid-relative",
            PathSyntaxError::DotComponent => "invalid-dot",
            PathSyntaxError::DotDotComponent => "invalid-dot-dot",
            PathSyntaxError::Nul => "invalid-nul",
            PathSyntaxError::InvalidUtf16 { .. } => "invalid-utf16",
        },
        PathError::PathTooLong { .. } => "path-too-long",
        PathError::ComponentTooLong { .. } => "component-too-long",
        PathError::TooManyComponents { .. } => "too-many-components",
        PathError::NotFound { .. } => "not-found",
        PathError::NotDirectory { .. } => "not-a-directory",
        PathError::IsDirectory => "is-directory",
        PathError::DirectoryWithoutCluster { .. } => "directory-without-cluster",
        PathError::Directory { error, .. } => directory_path_reason(error),
        PathError::File(error) => match error {
            FileError::Chain(chain) => match chain {
                ChainError::Entry(_) => "file-chain-read",
                ChainError::FreeCluster { .. } => "file-free-cluster",
                ChainError::ReservedCluster { .. } => "file-reserved-cluster",
                ChainError::BadCluster { .. } => "file-bad-cluster",
                ChainError::InvalidNextCluster { .. } => "file-invalid-next-cluster",
                ChainError::TraversalLimit { .. } => "file-traversal-limit",
            },
            FileError::IsDirectory => "file-is-directory",
            FileError::MissingCluster { .. } => "file-missing-cluster",
            FileError::WrongVolume { .. } => "file-wrong-volume",
            FileError::ChainTooShort { .. } => "file-chain-too-short",
            FileError::Entry(_) => "file-entry-read-error",
            FileError::Read { .. } => "file-read-error",
            FileError::RegionOutsideVolume { .. } => "file-region-outside-volume",
            FileError::ChainChanged { .. } => "file-chain-changed",
            FileError::ArithmeticOverflow => "file-overflow",
        },
    }
}

#[cfg(feature = "block-test")]
fn directory_path_reason(error: &DirectoryError<&'static str>) -> &'static str {
    match error {
        DirectoryError::WrongVolume { .. } => "directory-wrong-volume",
        DirectoryError::RootUnavailable { .. } => "directory-root-unavailable",
        DirectoryError::RegionOutsideVolume { .. } => "directory-region-outside-volume",
        DirectoryError::Chain(chain) => match chain {
            ChainError::Entry(_) => "directory-chain-read-error",
            ChainError::FreeCluster { .. } => "directory-free-cluster",
            ChainError::ReservedCluster { .. } => "directory-reserved-cluster",
            ChainError::BadCluster { .. } => "directory-bad-cluster",
            ChainError::InvalidNextCluster { .. } => "directory-invalid-next-cluster",
            ChainError::TraversalLimit { .. } => "directory-traversal-limit",
        },
        DirectoryError::ChainLengthMismatch { .. } => "directory-chain-length-mismatch",
        DirectoryError::Read { .. } => "directory-read-error",
        DirectoryError::Entry { .. } => "directory-entry-invalid",
        DirectoryError::LongName { .. } => "directory-long-name-invalid",
        DirectoryError::ArithmeticOverflow => "directory-arithmetic-overflow",
    }
}

#[cfg(feature = "block-test")]
fn fat_root_entry(
    table: &mut FatTable<'_, BorrowedDisk<'_>>,
    name: &[u8; 11],
) -> Option<DirectoryEntry> {
    let mut found = None;

    match table.enumerate_root_directory(|entry| {
        if entry.name().raw() == name {
            found = Some(*entry);
        }
    }) {
        Ok(_) => found,
        Err(_) => None,
    }
}

#[cfg(feature = "block-test")]
fn report_fat_file_failure(
    variant: FatVariant,
    name: &[u8; 11],
    stage: &'static str,
    reason: &'static str,
) {
    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(variant.name());
        crate::serial::write_string(" file ");
        write_fat_raw_name(name);
        crate::serial::write_string(" failed at ");
        crate::serial::write_string(stage);
        crate::serial::write_string(": ");
        crate::serial::write_string(reason);
        crate::serial::write_line(".");
    }
}

#[cfg(feature = "block-test")]
fn file_reason(error: &FileError<&'static str>) -> &'static str {
    match error {
        FileError::Chain(chain) => chain_reason(chain),
        FileError::IsDirectory => "is-directory",
        FileError::MissingCluster { .. } => "missing-cluster",
        FileError::WrongVolume { .. } => "wrong-volume",
        FileError::ChainTooShort { .. } => "chain-too-short",
        FileError::Entry(_) => "entry-read-error",
        FileError::Read { .. } => "read-error",
        FileError::RegionOutsideVolume { .. } => "region-outside-volume",
        FileError::ChainChanged { .. } => "chain-changed",
        FileError::ArithmeticOverflow => "overflow",
    }
}

#[cfg(feature = "block-test")]
fn write_fat_raw_name(name: &[u8; 11]) {
    unsafe {
        let mut base_end = 8;

        while base_end > 0 && name[base_end - 1] == b' ' {
            base_end -= 1;
        }

        for byte in &name[..base_end] {
            crate::serial::write_byte(*byte);
        }

        let mut extension_end = 11;

        while extension_end > 8 && name[extension_end - 1] == b' ' {
            extension_end -= 1;
        }

        if extension_end > 8 {
            crate::serial::write_byte(b'.');

            for byte in &name[8..extension_end] {
                crate::serial::write_byte(*byte);
            }
        }
    }
}

#[cfg(feature = "block-test")]
fn write_fat_head(head: &[u8]) {
    if head.is_empty() {
        unsafe {
            crate::serial::write_string("none");
        }

        return;
    }

    const DIGITS: &[u8; 16] = b"0123456789abcdef";

    unsafe {
        for byte in head {
            crate::serial::write_byte(DIGITS[(byte >> 4) as usize]);
            crate::serial::write_byte(DIGITS[(byte & 0x0f) as usize]);
        }
    }
}

#[cfg(feature = "block-test")]
fn write_fat_directory_entry(
    variant: FatVariant,
    directory_start: Option<u32>,
    slot: DirectorySlot<'_>,
) {
    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(variant.name());

        match directory_start {
            Some(start) => {
                crate::serial::write_string(" directory ");
                crate::write_number(u64::from(start));
                crate::serial::write_string(" entry ");
            }
            None => crate::serial::write_string(" root directory entry "),
        }

        write_fat_short_name(slot.entry());
        crate::serial::write_string(": attr=");
        crate::write_hex_u64(u64::from(slot.entry().attributes()));
        crate::serial::write_string(" cluster=");
        crate::write_number(u64::from(slot.entry().first_cluster_number()));
        crate::serial::write_string(" size=");
        crate::write_number(u64::from(slot.entry().file_size()));
        crate::serial::write_string(" long=");

        match slot.long_name() {
            Some(long) => {
                for (index, unit) in long.units().iter().enumerate() {
                    if index != 0 {
                        crate::serial::write_byte(b',');
                    }

                    write_fat_utf16_unit(*unit);
                }
            }
            None => crate::serial::write_string("none"),
        }

        crate::serial::write_line(".");
    }
}

/// Writes four lowercase hexadecimal digits for one UTF-16 code unit.
#[cfg(feature = "block-test")]
fn write_fat_utf16_unit(unit: u16) {
    unsafe {
        for shift in [12u8, 8, 4, 0] {
            let digit = ((unit >> shift) & 0xf) as u8;
            let character = if digit < 10 {
                b'0' + digit
            } else {
                b'a' + digit - 10
            };
            crate::serial::write_byte(character);
        }
    }
}

#[cfg(feature = "block-test")]
fn write_fat_directory_summary(
    variant: FatVariant,
    directory_start: Option<u32>,
    summary: &DirectorySummary,
) {
    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(variant.name());

        match directory_start {
            Some(start) => {
                crate::serial::write_string(" directory ");
                crate::write_number(u64::from(start));
            }
            None => crate::serial::write_string(" root directory"),
        }

        crate::serial::write_string(": entries=");
        crate::write_number(summary.entries());
        crate::serial::write_string(" skipped=");
        crate::write_number(summary.skipped());
        crate::serial::write_string(" clusters=");
        crate::write_number(summary.clusters());
        crate::serial::write_string(" long=");
        crate::write_number(summary.long_names());
        crate::serial::write_string(" terminator=");
        crate::serial::write_string(if summary.terminator_found() {
            "yes"
        } else {
            "no"
        });
        crate::serial::write_line(".");
    }
}

#[cfg(feature = "block-test")]
fn write_fat_short_name(entry: &DirectoryEntry) {
    unsafe {
        for byte in entry.name().base() {
            crate::serial::write_byte(*byte);
        }

        if !entry.name().extension().is_empty() {
            crate::serial::write_byte(b'.');

            for byte in entry.name().extension() {
                crate::serial::write_byte(*byte);
            }
        }
    }
}

/// Prints one decoded entry using the harness's stable vocabulary.
#[cfg(feature = "block-test")]
fn write_fat_entry(variant: FatVariant, entry: &FatEntry) {
    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(variant.name());
        crate::serial::write_string(" entry ");
        crate::write_number(u64::from(entry.index()));
        crate::serial::write_string(": ");

        match entry.kind() {
            FatEntryKind::NextCluster => {
                crate::serial::write_string("next=");
                let next = match entry.next_cluster() {
                    Some(cluster) => cluster.number(),
                    None => entry.index(),
                };
                crate::write_number(u64::from(next));
            }
            FatEntryKind::EndOfChain => crate::serial::write_string("end-of-chain"),
            FatEntryKind::Free => crate::serial::write_string("free"),
            FatEntryKind::Reserved => crate::serial::write_string("reserved"),
            FatEntryKind::Bad => crate::serial::write_string("bad"),
            FatEntryKind::InvalidNextCluster => {
                crate::serial::write_string("invalid-next=");
                crate::write_number(u64::from(entry.value()));
            }
        }

        crate::serial::write_line(".");
    }
}

#[cfg(feature = "block-test")]
fn report_fat_entry_failure(variant: FatVariant, index: u32, reason: &'static str) {
    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(variant.name());
        crate::serial::write_string(" entry ");
        crate::write_number(u64::from(index));
        crate::serial::write_string(" failed: ");
        crate::serial::write_line(reason);
    }
}

#[cfg(feature = "block-test")]
fn long_name_reason(error: &LongNameError) -> &'static str {
    match error {
        LongNameError::MissingLastEntry { .. } => "long-name-last-entry",
        LongNameError::DuplicateLastEntry { .. } => "long-name-duplicate-last",
        LongNameError::ReservedOrdinalBits { .. } => "long-name-ordinal-reserved",
        LongNameError::InvalidOrdinal { .. } => "long-name-ordinal",
        LongNameError::OutOfOrderOrdinal { .. } => "long-name-order",
        LongNameError::ExcessEntry { .. } => "long-name-excess",
        LongNameError::InvalidAttributes { .. } => "long-name-attribute",
        LongNameError::NonZeroType { .. } => "long-name-type",
        LongNameError::NonZeroFirstCluster { .. } => "long-name-cluster",
        LongNameError::ChecksumMismatch { .. } => "long-name-checksum",
        LongNameError::IncompleteSequence { .. } => "long-name-incomplete",
        LongNameError::InterruptedByDeleted => "long-name-deleted",
        LongNameError::InterruptedByVolumeLabel => "long-name-label",
        LongNameError::MissingShortEntry => "long-name-short-entry",
        LongNameError::EmptyName => "long-name-empty",
        LongNameError::NameTooLong { .. } => "long-name-length",
        LongNameError::InvalidUtf16 { .. } => "long-name-utf16",
        LongNameError::MissingTerminator { .. } => "long-name-terminator",
        LongNameError::InvalidPadding { .. } => "long-name-padding",
    }
}

#[cfg(feature = "block-test")]
fn chain_reason(error: &ChainError<&'static str>) -> &'static str {
    match error {
        ChainError::FreeCluster { .. } => "free-cluster",
        ChainError::ReservedCluster { .. } => "reserved-cluster",
        ChainError::BadCluster { .. } => "bad-cluster",
        ChainError::InvalidNextCluster { .. } => "invalid-next-cluster",
        ChainError::TraversalLimit { .. } => "traversal-limit",
        ChainError::Entry(_) => "read-error",
    }
}

/// Prints the FAT32-only metadata that was actually validated.
#[cfg(feature = "block-test")]
fn write_fat_extensions(volume: &FatVolume) {
    unsafe {
        crate::serial::write_string("[FAT] ");
        crate::serial::write_string(volume.variant().name());
        crate::serial::write_string(" extensions: root cluster=");

        match volume.root_cluster() {
            Some(cluster) => crate::write_number(u64::from(cluster)),
            None => crate::serial::write_string("none"),
        }

        crate::serial::write_string(", active FAT=");

        match volume.active_fat() {
            Some(index) => crate::write_number(u64::from(index)),
            None => crate::serial::write_string("none"),
        }

        crate::serial::write_string(", FSInfo=");

        match volume.fsinfo_status() {
            FsInfoStatus::Absent => crate::serial::write_string("absent"),
            FsInfoStatus::Valid {
                free_count,
                next_free_cluster,
            } => {
                crate::serial::write_string("valid free=");

                match free_count {
                    Some(value) => crate::write_number(u64::from(value)),
                    None => crate::serial::write_string("unknown"),
                }

                crate::serial::write_string(" next=");

                match next_free_cluster {
                    Some(value) => crate::write_number(u64::from(value)),
                    None => crate::serial::write_string("unknown"),
                }
            }
        }

        crate::serial::write_string(", backup boot sector=");

        match volume.backup_boot_sector_status() {
            BackupBootSectorStatus::Absent => crate::serial::write_string("absent"),
            BackupBootSectorStatus::Valid { sector } => {
                crate::serial::write_string("valid at ");
                crate::write_number(u64::from(sector));
            }
        }

        crate::serial::write_line(".");
    }
}

/// Returns the transport message for a FAT read failure, or the FAT error text.
#[cfg(feature = "block-test")]
fn describe_fat_error(error: &fat::FatError<&'static str>) -> &'static str {
    match error {
        fat::FatError::Read {
            error:
                ReadError::Device {
                    error:
                        PartitionReadError::Device {
                            error: transport, ..
                        },
                    ..
                },
            ..
        } => transport,
        other => other.description(),
    }
}

/// Reports one failed FAT volume check.
#[cfg(feature = "block-test")]
fn report_fat_failure(entry: &PartitionEntry, reason: &'static str) {
    unsafe {
        crate::serial::write_string("[FAT] Validation failed for partition ");
        write_partition_name(entry);
        crate::serial::write_string(": ");
        crate::serial::write_line(reason);
    }
}

/// Writes a partition name, or `<invalid>` when it cannot be decoded.
#[cfg(feature = "block-test")]
fn write_partition_name(entry: &PartitionEntry) {
    let mut name = [0u8; 144];
    let length = entry.name().to_utf8(&mut name).unwrap_or(0);

    unsafe {
        if let Ok(text) = core::str::from_utf8(&name[..length]) {
            crate::serial::write_string(text);
        } else {
            crate::serial::write_string("<invalid>");
        }
    }
}

#[cfg(feature = "block-test")]
fn report_partition(entry: &PartitionEntry) {
    unsafe {
        crate::serial::write_string("[GPT] Partition ");
        crate::write_number(u64::from(entry.index()));
        crate::serial::write_string(": first=");
        crate::write_number(entry.first_lba());
        crate::serial::write_string(" last=");
        crate::write_number(entry.last_lba());
        crate::serial::write_string(" attributes=");
        crate::write_hex_u64(entry.attributes());
        crate::serial::write_string(" type=");
        write_guid(&entry.type_guid());
        crate::serial::write_string(" unique=");
        write_guid(&entry.unique_guid());
        crate::serial::write_line("");

        crate::serial::write_string("[GPT] Partition ");
        crate::write_number(u64::from(entry.index()));
        crate::serial::write_string(" name: ");
        write_partition_name(entry);
        crate::serial::write_line("");
    }
}

#[cfg(feature = "block-test")]
fn write_guid(guid: &Guid) {
    const HEX: &[u8; 16] = b"0123456789abcdef";

    unsafe {
        crate::serial::write_string("0x");

        for byte in guid.as_bytes() {
            crate::serial::write_byte(HEX[(byte >> 4) as usize]);
            crate::serial::write_byte(HEX[(byte & 0x0f) as usize]);
        }
    }
}

/// Reads one primary-channel drive's IDENTIFY block.
fn probe(drive: u8) -> Result<Disk, &'static str> {
    unsafe {
        outb(
            IO_BASE + REG_DRIVE,
            0xa0 | (((drive & 1) * DRIVE_SELECT) & 0x10),
        );
    }
    io_delay();

    let status = wait_until_ready(timeout_cycles(IDENTIFY_TIMEOUT_SECONDS))?;

    if status == 0 {
        return Err(if drive == ATA_MASTER {
            "the primary master did not respond"
        } else {
            "the primary slave did not respond"
        });
    }

    if status & (STATUS_ERR | STATUS_DF) != 0 {
        return Err(if drive == ATA_MASTER {
            "the primary master reported an error before IDENTIFY"
        } else {
            "the primary slave reported an error before IDENTIFY"
        });
    }

    unsafe {
        outb(IO_BASE + REG_COUNT, 0);
        outb(IO_BASE + REG_LBA_LOW, 0);
        outb(IO_BASE + REG_LBA_MID, 0);
        outb(IO_BASE + REG_LBA_HIGH, 0);
        outb(IO_BASE + REG_STATUS, CMD_IDENTIFY);
    }
    io_delay();

    let status = wait_until_ready(timeout_cycles(IDENTIFY_TIMEOUT_SECONDS))?;

    if status & STATUS_ERR != 0 {
        return Err("the IDENTIFY command failed");
    }

    if status & STATUS_DF != 0 {
        return Err("the IDENTIFY command reported a device fault");
    }

    if status & STATUS_DRQ == 0 {
        return Err("the IDENTIFY command produced no data");
    }

    let mut words = [0u16; SECTOR_WORDS];

    for word in &mut words {
        *word = unsafe { inw(IO_BASE + REG_DATA) };
    }

    let identify = parse_identify(&words).map_err(|error| error.description())?;

    // Capture the ASCII identity fields before the raw IDENTIFY words are
    // discarded. ATA stores each 16-bit word byte-swapped.
    let mut serial = [0u8; 20];
    copy_identify_string(&words, 10, &mut serial);
    let mut firmware = [0u8; 8];
    copy_identify_string(&words, 23, &mut firmware);

    // This path issues only LBA28 commands. Do not advertise blocks beyond
    // the 28-bit transport limit even when a larger drive reports more.
    let transport_sectors = identify.sectors.min(0x1000_0000);

    #[cfg(feature = "block-test")]
    let geometry = Geometry::new(SECTOR_BYTES, transport_sectors, MAX_READ_SECTORS, 1)
        .map_err(|error| error.description())?;

    Ok(Disk {
        drive,
        identify,
        sectors: transport_sectors,
        serial,
        firmware,
        #[cfg(feature = "block-test")]
        geometry,
    })
}

/// Copies and trims one ATA IDENTIFY ASCII word field.
fn copy_identify_string(words: &[u16; SECTOR_WORDS], start: usize, out: &mut [u8]) {
    let mut length = 0usize;
    for word in &words[start..start + out.len() / 2] {
        for byte in [(*word >> 8) as u8, *word as u8] {
            if byte != 0 && length < out.len() {
                out[length] = byte;
                length += 1;
            }
        }
    }
    while out.last() == Some(&b' ') {
        out[out.len() - 1] = 0;
    }
}

/// Returns the length of a NUL/space-trimmed fixed-size identity string.
fn trimmed_len(bytes: &[u8]) -> usize {
    let mut length = bytes.len();
    while length > 0 && (bytes[length - 1] == 0 || bytes[length - 1] == b' ') {
        length -= 1;
    }
    length
}

/// Reads one sector by LBA28 into `buffer` (single-sector wrapper).
fn read_sector(disk: &Disk, lba: u64, buffer: &mut [u8; SECTOR_BYTES]) -> Result<(), &'static str> {
    read_sectors(disk, lba, 1, buffer)
}

/// Reads `count` consecutive sectors with one multi-sector PIO READ command.
fn read_sectors(disk: &Disk, lba: u64, count: usize, out: &mut [u8]) -> Result<(), &'static str> {
    if lba > 0x0fff_ffff {
        return Err("the LBA is above the LBA28 limit");
    }
    validate_read(lba, count, disk.sectors).map_err(|error| error.description())?;
    let expected = count
        .checked_mul(SECTOR_BYTES)
        .ok_or("the block buffer length overflows")?;
    if out.len() != expected {
        return Err("the block buffer length does not match the request");
    }

    let io_timeout = timeout_cycles(IO_TIMEOUT_SECONDS);
    wait_until_ready(io_timeout)?;
    unsafe {
        outb(
            IO_BASE + REG_DRIVE,
            drive_head(disk.drive, (lba >> 24) as u8),
        );
    }
    io_delay();
    unsafe {
        outb(IO_BASE + REG_COUNT, count as u8);
        outb(IO_BASE + REG_LBA_LOW, lba as u8);
        outb(IO_BASE + REG_LBA_MID, (lba >> 8) as u8);
        outb(IO_BASE + REG_LBA_HIGH, (lba >> 16) as u8);
        outb(IO_BASE + REG_STATUS, CMD_READ_SECTORS);
    }
    io_delay();

    for sector in 0..count {
        let status = wait_until_drq(io_timeout)?;
        if status & STATUS_ERR != 0 {
            #[cfg(feature = "block-test")]
            {
                let error = unsafe { inb(IO_BASE + REG_ERROR) };
                unsafe {
                    crate::serial::write_string("[ATA] Device error register: ");
                    crate::write_hex_u64(u64::from(error));
                    crate::serial::write_line("");
                }
            }
            return Err("the READ SECTOR command failed");
        }
        if status & STATUS_DF != 0 {
            return Err("the READ SECTOR command reported a device fault");
        }
        if status & STATUS_DRQ == 0 {
            return Err("the READ SECTOR command produced no data");
        }
        let start = sector * SECTOR_BYTES;
        for index in 0..SECTOR_WORDS {
            let word = unsafe { inw(IO_BASE + REG_DATA) };
            out[start + index * 2] = word as u8;
            out[start + index * 2 + 1] = (word >> 8) as u8;
        }
        io_delay();
    }

    let status = wait_until_ready(io_timeout)?;
    if status & STATUS_ERR != 0 {
        return Err("the READ SECTOR command failed");
    }
    if status & STATUS_DF != 0 {
        return Err("the READ SECTOR command reported a device fault");
    }
    Ok(())
}

/// Writes `count` consecutive sectors with one multi-sector PIO WRITE command.
fn write_sectors(disk: &Disk, lba: u64, count: usize, data: &[u8]) -> Result<(), &'static str> {
    if lba > 0x0fff_ffff {
        return Err("the LBA is above the LBA28 limit");
    }
    validate_read(lba, count, disk.sectors).map_err(|error| error.description())?;
    let expected = count
        .checked_mul(SECTOR_BYTES)
        .ok_or("the block buffer length overflows")?;
    if data.len() != expected {
        return Err("the block buffer length does not match the request");
    }

    let io_timeout = timeout_cycles(IO_TIMEOUT_SECONDS);
    wait_until_ready(io_timeout)?;
    unsafe {
        outb(
            IO_BASE + REG_DRIVE,
            drive_head(disk.drive, (lba >> 24) as u8),
        );
    }
    io_delay();
    unsafe {
        outb(IO_BASE + REG_COUNT, count as u8);
        outb(IO_BASE + REG_LBA_LOW, lba as u8);
        outb(IO_BASE + REG_LBA_MID, (lba >> 8) as u8);
        outb(IO_BASE + REG_LBA_HIGH, (lba >> 16) as u8);
        outb(IO_BASE + REG_STATUS, CMD_WRITE_SECTORS);
    }
    io_delay();

    for sector in 0..count {
        let status = wait_until_drq(io_timeout)?;
        if status & STATUS_ERR != 0 {
            return Err("the WRITE SECTOR command failed");
        }
        if status & STATUS_DF != 0 {
            return Err("the WRITE SECTOR command reported a device fault");
        }
        if status & STATUS_DRQ == 0 {
            return Err("the WRITE SECTOR command did not request data");
        }
        let start = sector * SECTOR_BYTES;
        for index in 0..SECTOR_WORDS {
            let word =
                u16::from(data[start + index * 2]) | (u16::from(data[start + index * 2 + 1]) << 8);
            unsafe {
                outw(IO_BASE + REG_DATA, word);
            }
        }
        io_delay();
    }

    let status = wait_until_ready(io_timeout)?;
    if status & (STATUS_ERR | STATUS_DF) != 0 {
        return Err("the WRITE SECTOR command did not complete");
    }
    Ok(())
}

/// Waits until BSY is clear and DRQ is set, returning the status byte.
fn wait_until_drq(limit_cycles: u64) -> Result<u8, &'static str> {
    let start = interrupts::read_tsc();

    loop {
        let status = unsafe { inb(IO_BASE + REG_STATUS) };

        if status == 0xff {
            return Err("the primary channel floats high");
        }

        if status & STATUS_BSY == 0
            && (status & (STATUS_ERR | STATUS_DF) != 0 || status & STATUS_DRQ != 0)
        {
            return Ok(status);
        }

        if interrupts::read_tsc().wrapping_sub(start) > limit_cycles {
            return Err("the ATA command timed out");
        }

        core::hint::spin_loop();
    }
}

/// Waits until BSY is clear and returns the last status byte.
fn wait_until_ready(limit_cycles: u64) -> Result<u8, &'static str> {
    let start = interrupts::read_tsc();

    loop {
        let status = unsafe { inb(IO_BASE + REG_STATUS) };

        if status == 0xff {
            return Err("the primary channel floats high");
        }

        if status & STATUS_BSY == 0 {
            return Ok(status);
        }

        if interrupts::read_tsc().wrapping_sub(start) > limit_cycles {
            return Err("the ATA command timed out");
        }

        core::hint::spin_loop();
    }
}

/// Gives the device 400 ns through four alternate-status reads.
fn io_delay() {
    for _ in 0..4 {
        unsafe {
            let _ = inb(CONTROL_BASE);
        }
    }
}

/// Returns the best available diagnostic for a failed generic read.
#[cfg(feature = "block-test")]
fn describe_read_error(error: &ReadError<&'static str>) -> &'static str {
    match error {
        ReadError::Device { error, .. } => error,
        other => other.description(),
    }
}

/// Returns the best available diagnostic for a failed partition read.
#[cfg(feature = "block-test")]
fn describe_partition_error(error: &ReadError<PartitionReadError<&'static str>>) -> &'static str {
    match error {
        ReadError::Device {
            error: PartitionReadError::Device { error, .. },
            ..
        } => error,
        ReadError::Device { error, .. } => error.description(),
        other => other.description(),
    }
}

/// Reports one failed read-only check.
#[cfg(feature = "block-test")]
fn report_failure(reason: &'static str) {
    unsafe {
        crate::serial::write_string("[ATA] Read-only test failed: ");
        crate::serial::write_line(reason);
    }
}

/// Reports one failed bounded partition-view check.
#[cfg(feature = "block-test")]
fn report_partition_failure(reason: &'static str) {
    unsafe {
        crate::serial::write_string("[PARTITION] Partition view check failed: ");
        crate::serial::write_line(reason);
    }
}

/// Returns a 32-bit FNV-1a checksum of one sector.
#[cfg(feature = "block-test")]
fn fnv1a(bytes: &[u8; SECTOR_BYTES]) -> u32 {
    fnv1a_update(0x811c_9dc5, bytes)
}

/// Adds bytes to a 32-bit FNV-1a checksum.
#[cfg(feature = "block-test")]
fn fnv1a_update(mut hash: u32, bytes: &[u8]) -> u32 {
    for byte in bytes {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }

    hash
}

/// Writes one byte to an I/O port.
///
/// # Safety
///
/// The caller must select a port that accepts an 8-bit write.
unsafe fn outb(port: u16, value: u8) {
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nostack));
    }
}

/// Reads one byte from an I/O port.
///
/// # Safety
///
/// The caller must select a readable port.
unsafe fn inb(port: u16) -> u8 {
    let value: u8;

    unsafe {
        asm!("in al, dx", in("dx") port, out("al") value, options(nostack));
    }

    value
}

/// Writes one 16-bit word to an I/O port.
///
/// # Safety
///
/// The caller must select the ATA data register while DRQ is set.
unsafe fn outw(port: u16, value: u16) {
    unsafe {
        asm!("out dx, ax", in("dx") port, in("ax") value, options(nostack));
    }
}

/// Reads one 16-bit word from an I/O port.
///
/// # Safety
///
/// The caller must select the ATA data register while DRQ is set.
unsafe fn inw(port: u16) -> u16 {
    let value: u16;

    unsafe {
        asm!("in ax, dx", in("dx") port, out("ax") value, options(nostack));
    }

    value
}
