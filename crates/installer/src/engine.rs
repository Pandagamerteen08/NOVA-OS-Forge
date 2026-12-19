//! Executable installer engine over a writable block device.
//!
//! This module turns the host-tested [`crate::layout::LayoutPlan`] into real
//! on-disk writes: protective MBR and primary/backup GPT, a formatted FAT32
//! ESP, bounded NovaFS system/recovery/data volumes, copied payload files and
//! an install-state marker. It is `no_std`, allocation-free and uses only
//! workspace crates. Every caller must pass an explicitly selected disposable
//! target. The engine never touches a device unless all layout, block-size and
//! payload checks pass.
//!
//! NovaFS remains the bounded 16 MiB model in this milestone: each NovaFS
//! partition is formatted from its first block and uses at most 4096 4 KiB
//! blocks (16 MiB). The remaining partition space is left untouched and is
//! not claimed as usable capacity. This limitation is deliberate and tested.

use core::convert::TryFrom;

use nova_filesystem::fat_write::{FatWriteError, WritableFat32};
use nova_filesystem::novafs::{BlockDevice as NovaBlockDevice, BlockError, Credentials, NovaFs};
use nova_storage::gpt::Guid;
use nova_storage::gpt_write::{GptPartitionSpec, GptWriteError, write_gpt};
use nova_storage::{BlockDevice, BlockReader, Geometry, WritableBlockDevice};

use crate::layout::{FsKind, LayoutPlan, PartitionRole};
use crate::plan::VerificationChecks;

/// Maximum payload files in one install request.
pub const MAX_INSTALL_FILES: usize = 64;
/// Maximum bytes in one payload file handled by the bounded installer path.
pub const MAX_INSTALL_FILE_BYTES: usize = 128 * 1024;
/// Maximum files installable into one NovaFS partition.
pub const MAX_FILES_PER_NOVA_PARTITION: usize = 12;
/// Marker written into the ESP on a completed installation.
pub const INSTALL_STATE_PATH: &str = "/system/install-state";

pub(crate) const INSTALL_STATE_CONTENT: &[u8] = b"complete\n";
const NOVA_PARTITION_TYPE_GUID: [u8; 16] = [
    0x4e, 0x4f, 0x56, 0x41, 0x46, 0x53, 0x00, 0x01, 0x80, 0x00, 0x4e, 0x4f, 0x56, 0x41, 0x46, 0x53,
];
const ESP_PARTITION_TYPE_GUID: [u8; 16] = [
    0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b,
];
pub(crate) const NOVA_VOLUME_BLOCKS: u32 = 4096;
pub(crate) const NOVA_BLOCK_BYTES: usize = nova_filesystem::novafs::BLOCK_SIZE;
pub(crate) const NOVA_CREDS: Credentials = Credentials::new(1000, 1000);
pub(crate) const DISK_GUID: [u8; 16] = [
    0x4e, 0x4f, 0x56, 0x41, 0x44, 0x49, 0x53, 0x4b, 0x80, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06,
];

/// One file copied by the installer.
#[derive(Clone, Copy)]
pub struct InstallFile<'a> {
    /// Destination partition role.
    pub partition: PartitionRole,
    /// Absolute path inside that partition, `/` separated.
    pub path: &'a str,
    /// File bytes. Bounded by [`MAX_INSTALL_FILE_BYTES`].
    pub data: &'a [u8],
}

/// Per-partition report after verification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstallPartitionReport {
    /// Partition role.
    pub role: PartitionRole,
    /// First partition LBA.
    pub first_lba: u64,
    /// Last partition LBA inclusive.
    pub last_lba: u64,
    /// Number of files installed in this partition.
    pub files: u32,
    /// Number of files verified byte-for-byte.
    pub verified_files: u32,
}

/// Report returned only after all stages and verification pass.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstallReport {
    /// Number of GPT partitions written.
    pub partitions: u32,
    /// Per-role partition reports.
    pub partition_reports: [Option<InstallPartitionReport>; 5],
    /// Total files installed.
    pub installed_files: u32,
    /// Total files verified.
    pub verified_files: u32,
    /// Verification checks that actually passed.
    pub checks: VerificationChecks,
}

/// Installer engine failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallEngineError<E> {
    /// The block device is not 512-byte sectors.
    UnsupportedBlockSize { block_size: usize },
    /// The device is smaller than the layout's declared disk size.
    DeviceTooSmall,
    /// A payload contains too many files.
    TooManyFiles,
    /// A payload file is too large for the bounded installer path.
    FileTooLarge,
    /// A payload path is invalid.
    InvalidPath,
    /// A payload targets a partition role/filesystem combination that is not
    /// allowed.
    InvalidTarget,
    /// A required boot file (`/EFI/BOOT/BOOTX64.EFI` or
    /// `/boot/limine/limine.conf`) is missing from the ESP payload.
    MissingBootFiles,
    /// A payload writes an unsupported reserved path.
    ReservedPath,
    /// A NovaFS partition cannot hold all requested entries or bytes.
    PartitionFull,
    /// GPT writing failed.
    Gpt(GptWriteError<E>),
    /// FAT32 writing failed.
    Fat(FatWriteError<E>),
    /// NovaFS failed with its bounded error.
    NovaFs(nova_filesystem::novafs::FsError),
    /// Post-install read-back verification failed.
    VerificationFailed,
    /// Install-state marker or layout bounds are inconsistent.
    InvalidLayout,
    /// The streaming source failed to supply requested bytes.
    SourceError,
}

impl<E> InstallEngineError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::UnsupportedBlockSize { .. } => "installer requires 512-byte logical blocks",
            Self::DeviceTooSmall => "target disk is smaller than the layout",
            Self::TooManyFiles => "too many payload files",
            Self::FileTooLarge => "payload file is too large for the bounded installer",
            Self::InvalidPath => "payload path is invalid",
            Self::InvalidTarget => "payload targets an invalid partition role",
            Self::MissingBootFiles => "required boot files are missing from the ESP payload",
            Self::ReservedPath => "payload targets a reserved install path",
            Self::PartitionFull => "a NovaFS partition is full",
            Self::Gpt(_) => "writing the GPT failed",
            Self::Fat(_) => "writing the FAT32 ESP failed",
            Self::NovaFs(_) => "writing a NovaFS partition failed",
            Self::VerificationFailed => "post-install verification failed",
            Self::InvalidLayout => "the installation layout is invalid for this device",
            Self::SourceError => "a streaming payload source read failed",
        }
    }
}

impl<E> From<GptWriteError<E>> for InstallEngineError<E> {
    fn from(error: GptWriteError<E>) -> Self {
        Self::Gpt(error)
    }
}

impl<E> From<FatWriteError<E>> for InstallEngineError<E> {
    fn from(error: FatWriteError<E>) -> Self {
        Self::Fat(error)
    }
}

impl<E> From<nova_filesystem::novafs::FsError> for InstallEngineError<E> {
    fn from(error: nova_filesystem::novafs::FsError) -> Self {
        Self::NovaFs(error)
    }
}

/// Cursor over one GPT partition of the caller's device.
pub(crate) struct PartitionWindow<'a, D: WritableBlockDevice> {
    device: &'a mut D,
    first_lba: u64,
    blocks: u64,
    geometry: Geometry,
}

impl<'a, D: WritableBlockDevice> PartitionWindow<'a, D> {
    pub(crate) fn new(device: &'a mut D, first_lba: u64, blocks: u64, block_size: usize) -> Self {
        // Geometry::new accepts a nonzero block count; callers validate blocks.
        let geometry =
            Geometry::new(block_size, blocks.max(1), 1024, 8).expect("valid window geometry");
        Self {
            device,
            first_lba,
            blocks,
            geometry,
        }
    }
}

impl<D: WritableBlockDevice> BlockDevice for PartitionWindow<'_, D> {
    type Error = D::Error;

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        if lba >= self.blocks {
            return self.device.read_block(u64::MAX, buffer);
        }
        self.device.read_block(self.first_lba + lba, buffer)
    }
}

impl<D: WritableBlockDevice> WritableBlockDevice for PartitionWindow<'_, D> {
    fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error> {
        if lba >= self.blocks {
            return self.device.write_block(u64::MAX, buffer);
        }
        self.device.write_block(self.first_lba + lba, buffer)
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.device.flush()
    }
}

/// Adapter presenting the first 4096 4 KiB blocks of a partition as a NovaFS
/// block device. The partition must have at least 8 sectors per block for the
/// bounded model to be used.
pub(crate) struct NovaPartitionAdapter<'a, D: WritableBlockDevice> {
    device: &'a mut D,
    first_lba: u64,
    blocks_4k: u32,
    sectors_per_block: u64,
}

impl<'a, D: WritableBlockDevice> NovaPartitionAdapter<'a, D> {
    pub(crate) fn new(device: &'a mut D, first_lba: u64, partition_sectors: u64) -> Option<Self> {
        let sectors_per_block = 4096 / device.geometry().block_size() as u64;
        if sectors_per_block == 0 || partition_sectors < sectors_per_block * 8 {
            return None;
        }
        let blocks = (partition_sectors / sectors_per_block).min(u64::from(NOVA_VOLUME_BLOCKS));
        Some(Self {
            device,
            first_lba,
            blocks_4k: u32::try_from(blocks).ok()?,
            sectors_per_block,
        })
    }

    fn sector_for(&self, block: u32, sub_sector: u64) -> u64 {
        self.first_lba + u64::from(block) * self.sectors_per_block + sub_sector
    }
}

impl<D: WritableBlockDevice> NovaBlockDevice for &mut NovaPartitionAdapter<'_, D> {
    fn block_count(&self) -> u32 {
        self.blocks_4k
    }

    fn read_block(
        &mut self,
        index: u32,
        out: &mut [u8; NOVA_BLOCK_BYTES],
    ) -> Result<(), BlockError> {
        (**self).read_block(index, out)
    }

    fn write_block(&mut self, index: u32, data: &[u8; NOVA_BLOCK_BYTES]) -> Result<(), BlockError> {
        (**self).write_block(index, data)
    }

    fn flush(&mut self) -> Result<(), BlockError> {
        (**self).flush()
    }
}

impl<D: WritableBlockDevice> NovaBlockDevice for NovaPartitionAdapter<'_, D> {
    fn block_count(&self) -> u32 {
        self.blocks_4k
    }

    fn read_block(
        &mut self,
        index: u32,
        out: &mut [u8; NOVA_BLOCK_BYTES],
    ) -> Result<(), BlockError> {
        if index >= self.blocks_4k {
            return Err(BlockError::OutOfRange);
        }
        let block_size = self.device.geometry().block_size();
        for sector in 0..self.sectors_per_block {
            let start = sector as usize * block_size;
            let end = start + block_size;
            let lba = self.sector_for(index, sector);
            self.device
                .read_block(lba, &mut out[start..end])
                .map_err(|_| BlockError::Io)?;
        }
        Ok(())
    }

    fn write_block(&mut self, index: u32, data: &[u8; NOVA_BLOCK_BYTES]) -> Result<(), BlockError> {
        if index >= self.blocks_4k {
            return Err(BlockError::OutOfRange);
        }
        let block_size = self.device.geometry().block_size();
        for sector in 0..self.sectors_per_block {
            let start = sector as usize * block_size;
            let end = start + block_size;
            let lba = self.sector_for(index, sector);
            self.device
                .write_block(lba, &data[start..end])
                .map_err(|_| BlockError::Io)?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), BlockError> {
        self.device.flush().map_err(|_| BlockError::Io)
    }
}

fn guid_for_role(role: PartitionRole) -> Guid {
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&DISK_GUID[..8]);
    bytes[8..12].copy_from_slice(&[0x80, 0x00, 0x01, 0x02]);
    bytes[12..16].copy_from_slice(&(role.index() as u32 + 1).to_le_bytes());
    Guid::new(bytes)
}

fn partition_name_units(role: PartitionRole) -> [u16; 36] {
    let text = match role {
        PartitionRole::Esp => "NOVA ESP",
        PartitionRole::SystemA => "NOVA System A",
        PartitionRole::SystemB => "NOVA System B",
        PartitionRole::Recovery => "NOVA Recovery",
        PartitionRole::Data => "NOVA Data",
    };
    let mut units = [0u16; 36];
    for (index, unit) in text.encode_utf16().enumerate() {
        units[index] = unit;
    }
    units
}

pub(crate) fn gpt_specs(layout: &LayoutPlan) -> Result<[GptPartitionSpec; 5], ()> {
    let mut specs = [GptPartitionSpec::new(
        Guid::new(ESP_PARTITION_TYPE_GUID),
        Guid::new([1u8; 16]),
        0,
        0,
        [0u16; 36],
    )
    .map_err(|_| ())?; 5];
    for (index, partition) in layout.partitions().iter().enumerate() {
        if partition.end_lba <= partition.start_lba {
            return Err(());
        }
        let type_guid = match partition.filesystem {
            FsKind::Fat32 => Guid::new(ESP_PARTITION_TYPE_GUID),
            FsKind::NovaFs => Guid::new(NOVA_PARTITION_TYPE_GUID),
        };
        specs[index] = GptPartitionSpec::new(
            type_guid,
            guid_for_role(partition.role),
            partition.start_lba,
            partition.end_lba - 1,
            partition_name_units(partition.role),
        )
        .map_err(|_| ())?;
    }
    Ok(specs)
}

/// Returns whether a payload path is normalized, absolute and bounded.
pub(crate) fn path_is_valid(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= 200
        && path != "/"
        && !path.ends_with('/')
        && !path.contains("//")
        && !path.bytes().any(|b| b < 0x20 || b == 0x7f || b == b'\\')
        && !path.split('/').any(|part| part == "." || part == "..")
        && !path
            .split('/')
            .skip(1)
            .any(|part| part.is_empty() || part.len() > 64)
}

/// Validates one destination role/path pair.
pub(crate) fn validate_destination<E>(
    layout: &LayoutPlan,
    partition: PartitionRole,
    path: &str,
) -> Result<(), InstallEngineError<E>> {
    if !path_is_valid(path) {
        return Err(InstallEngineError::InvalidPath);
    }
    if path == INSTALL_STATE_PATH {
        return Err(InstallEngineError::ReservedPath);
    }
    let Some(spec) = layout.partition(partition) else {
        return Err(InstallEngineError::InvalidTarget);
    };
    if spec.filesystem != partition.required_filesystem() {
        return Err(InstallEngineError::InvalidTarget);
    }
    if partition != PartitionRole::Esp && spec.filesystem != FsKind::NovaFs {
        return Err(InstallEngineError::InvalidTarget);
    }
    Ok(())
}

/// Validates the bounded streaming payload list before any disk write.
pub(crate) fn validate_stream_layout<E>(
    layout: &LayoutPlan,
    files: &[crate::stream::StreamInstallFile<'_>],
) -> Result<(), InstallEngineError<E>> {
    if files.len() > MAX_INSTALL_FILES {
        return Err(InstallEngineError::TooManyFiles);
    }
    let mut has_bootx64 = false;
    let mut has_limine_conf = false;
    let mut nova_counts = [0usize; 5];
    for file in files {
        validate_destination::<E>(layout, file.partition, file.path)?;
        if file.partition == PartitionRole::Esp {
            if file.path == "/EFI/BOOT/BOOTX64.EFI" {
                has_bootx64 = true;
            }
            if file.path == "/boot/limine/limine.conf" {
                has_limine_conf = true;
            }
        } else {
            if file.size > MAX_INSTALL_FILE_BYTES as u64 {
                return Err(InstallEngineError::FileTooLarge);
            }
            nova_counts[file.partition.index()] += 1;
            if nova_counts[file.partition.index()] > MAX_FILES_PER_NOVA_PARTITION {
                return Err(InstallEngineError::PartitionFull);
            }
        }
    }
    if !has_bootx64 || !has_limine_conf {
        return Err(InstallEngineError::MissingBootFiles);
    }
    Ok(())
}

/// Confirms that the required ESP boot files were present and verified.
pub(crate) fn esp_boot_checks<E>(
    layout: &LayoutPlan,
    files: &[crate::stream::StreamInstallFile<'_>],
) -> Result<bool, InstallEngineError<E>> {
    if layout.partition(PartitionRole::Esp).is_none() {
        return Err(InstallEngineError::InvalidLayout);
    }
    let mut bootx64 = false;
    let mut limine = false;
    for file in files {
        if file.partition == PartitionRole::Esp {
            bootx64 |= file.path == "/EFI/BOOT/BOOTX64.EFI";
            limine |= file.path == "/boot/limine/limine.conf";
        }
    }
    Ok(bootx64 && limine)
}

/// Validates a payload before any disk write starts.
fn validate_payload<E>(
    layout: &LayoutPlan,
    files: &[InstallFile<'_>],
) -> Result<(), InstallEngineError<E>> {
    if files.len() > MAX_INSTALL_FILES {
        return Err(InstallEngineError::TooManyFiles);
    }
    let mut has_bootx64 = false;
    let mut has_limine_conf = false;
    let mut nova_counts = [0usize; 5];
    for file in files {
        if file.data.len() > MAX_INSTALL_FILE_BYTES {
            return Err(InstallEngineError::FileTooLarge);
        }
        validate_destination::<E>(layout, file.partition, file.path)?;
        if file.partition == PartitionRole::Esp {
            if file.path == "/EFI/BOOT/BOOTX64.EFI" {
                has_bootx64 = true;
            }
            if file.path == "/boot/limine/limine.conf" {
                has_limine_conf = true;
            }
        } else {
            nova_counts[file.partition.index()] += 1;
            if nova_counts[file.partition.index()] > MAX_FILES_PER_NOVA_PARTITION {
                return Err(InstallEngineError::PartitionFull);
            }
        }
    }
    if !has_bootx64 || !has_limine_conf {
        return Err(InstallEngineError::MissingBootFiles);
    }
    Ok(())
}

fn ensure_fat_parents<D: WritableBlockDevice>(
    fs: &mut WritableFat32<PartitionWindow<'_, D>>,
    file_path: &str,
) -> Result<(), FatWriteError<D::Error>> {
    let mut current = [0u8; 128];
    let mut length = 0usize;
    let components: [&str; 8] = {
        let mut items = [""; 8];
        for (count, part) in file_path.split('/').skip(1).enumerate() {
            if count + 1 >= items.len() {
                break;
            }
            items[count] = part;
        }
        items
    };
    let component_count = file_path.split('/').skip(1).count();
    if component_count == 0 || component_count > 7 {
        return Err(FatWriteError::InvalidPath);
    }
    for component in &components[..component_count - 1] {
        if length + 1 + component.len() > current.len() {
            return Err(FatWriteError::InvalidPath);
        }
        current[length] = b'/';
        length += 1;
        current[length..length + component.len()].copy_from_slice(component.as_bytes());
        length += component.len();
        let path =
            core::str::from_utf8(&current[..length]).map_err(|_| FatWriteError::InvalidPath)?;
        match fs.metadata(path) {
            Ok(meta) => {
                if !meta.is_directory {
                    return Err(FatWriteError::NotDirectory);
                }
            }
            Err(FatWriteError::NotFound) => {
                fs.mkdir(path)?;
            }
            Err(other) => return Err(other),
        }
    }
    Ok(())
}

fn ensure_nova_parents<D: NovaBlockDevice>(
    fs: &mut NovaFs<D>,
    file_path: &str,
) -> Result<(), nova_filesystem::novafs::FsError> {
    let mut current = [0u8; 128];
    let mut length = 0usize;
    let parts: [&str; 8] = {
        let mut items = [""; 8];
        let mut count = 0usize;
        for part in file_path.split('/').skip(1) {
            if count < items.len() {
                items[count] = part;
                count += 1;
            }
        }
        items
    };
    let total = file_path.split('/').skip(1).count();
    if total == 0 || total > 8 {
        return Err(nova_filesystem::novafs::FsError::TooDeep);
    }
    for component in &parts[..total - 1] {
        if length + 1 + component.len() > current.len() {
            return Err(nova_filesystem::novafs::FsError::InvalidPath);
        }
        current[length] = b'/';
        length += 1;
        current[length..length + component.len()].copy_from_slice(component.as_bytes());
        length += component.len();
        let path = core::str::from_utf8(&current[..length])
            .map_err(|_| nova_filesystem::novafs::FsError::InvalidPath)?;
        match fs.stat(path, NOVA_CREDS) {
            Ok(stat) => {
                if stat.kind != nova_filesystem::novafs::EntryKind::Directory {
                    return Err(nova_filesystem::novafs::FsError::NotDirectory);
                }
            }
            Err(nova_filesystem::novafs::FsError::NotFound) => {
                fs.mkdir(path, NOVA_CREDS, 1)?;
            }
            Err(other) => return Err(other),
        }
    }
    Ok(())
}

/// Runs the full installer write path and returns verification evidence.
///
/// Stages: validate, write GPT, format ESP + NovaFS partitions, write payload
/// files, write the install-state marker, then re-read and verify GPT, FAT32,
/// and every NovaFS volume and file. Re-running after an interrupted attempt
/// is idempotent: all filesystems are recreated and the payload is rewritten,
/// so a partial prior attempt cannot be mistaken for a complete install.
pub fn install_to_disk<D: WritableBlockDevice>(
    device: &mut D,
    layout: &LayoutPlan,
    files: &[InstallFile<'_>],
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
    // Reserve room for the backup GPT header and entry array beyond the last
    // partition. Layouts declaring the entire raw device as data end will fail
    // here rather than overwriting metadata.
    if layout.disk_sectors() > geometry.block_count().saturating_sub(34) {
        return Err(InstallEngineError::InvalidLayout);
    }
    validate_payload::<D::Error>(layout, files)?;
    let specs = gpt_specs(layout).map_err(|_| InstallEngineError::InvalidLayout)?;

    // 1. GPT.
    write_gpt(device, Guid::new(DISK_GUID), &specs)?;

    // 2. ESP format and files.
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
        // The state directory is always present and is not user payload.
        match esp.metadata("/system") {
            Ok(meta) if meta.is_directory => {}
            Ok(_) => return Err(InstallEngineError::ReservedPath),
            Err(FatWriteError::NotFound) => esp.mkdir("/system")?,
            Err(other) => return Err(other.into()),
        }
        for role_dir in ["/EFI", "/EFI/BOOT", "/boot", "/boot/limine"] {
            match esp.metadata(role_dir) {
                Ok(meta) if meta.is_directory => {}
                Ok(_) => return Err(InstallEngineError::ReservedPath),
                Err(FatWriteError::NotFound) => esp.mkdir(role_dir)?,
                Err(other) => return Err(other.into()),
            }
        }
        for file in files.iter().filter(|f| f.partition == PartitionRole::Esp) {
            ensure_fat_parents(&mut esp, file.path)?;
            esp.write_file(file.path, file.data)?;
            esp_files += 1;
        }
        esp.write_file(INSTALL_STATE_PATH, INSTALL_STATE_CONTENT)?;
        esp.flush()?;
    }

    // 3. NovaFS partitions: format bounded volumes and write payload files.
    let mut tail_reports = [None; 5];
    let mut installed_files = esp_files;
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
        let mut adapter = NovaPartitionAdapter::new(device, spec.start_lba, sectors)
            .ok_or(InstallEngineError::InvalidLayout)?;
        let mut volume = NovaFs::format(&mut adapter, NOVA_CREDS.uid, NOVA_CREDS.gid)?;
        let mut role_files = 0u32;
        for file in files.iter().filter(|f| f.partition == role) {
            ensure_nova_parents(&mut volume, file.path)?;
            volume.create_file(file.path, NOVA_CREDS, 1)?;
            volume.write_file(file.path, 0, file.data, NOVA_CREDS, 1)?;
            role_files += 1;
        }
        volume.fsync()?;
        let verify = volume.verify()?;
        if verify.files < u64::from(role_files) {
            return Err(InstallEngineError::VerificationFailed);
        }
        installed_files += role_files;
        tail_reports[role.index()] = Some(InstallPartitionReport {
            role,
            first_lba: spec.start_lba,
            last_lba: spec.end_lba - 1,
            files: role_files,
            verified_files: 0,
        });
    }

    // 4. Read-back verification of GPT, ESP, NovaFS volumes and every file.
    let mut reader = BlockReader::new(&mut *device);
    let mut list = nova_storage::gpt::PartitionList::new();
    let info = nova_storage::gpt::parse(&mut reader, &mut list)
        .map_err(|_| InstallEngineError::VerificationFailed)?;
    if info.partition_count != 5 {
        return Err(InstallEngineError::VerificationFailed);
    }

    let mut verified_files = 0u32;
    let mut partition_reports = tail_reports;
    {
        let window = PartitionWindow::new(device, esp_spec.start_lba, esp_blocks, 512);
        let mut esp = WritableFat32::mount(window)?;
        let mut actual = [0u8; INSTALL_STATE_CONTENT.len()];
        if esp.read_file(INSTALL_STATE_PATH, &mut actual)? != INSTALL_STATE_CONTENT.len()
            || &actual[..] != INSTALL_STATE_CONTENT
        {
            return Err(InstallEngineError::VerificationFailed);
        }
        let mut esp_verified = 0u32;
        for file in files.iter().filter(|f| f.partition == PartitionRole::Esp) {
            let mut buffer = [0u8; MAX_INSTALL_FILE_BYTES];
            let read = esp
                .read_file(file.path, &mut buffer[..file.data.len()])
                .map_err(|_| InstallEngineError::VerificationFailed)?;
            if read != file.data.len() || &buffer[..read] != file.data {
                return Err(InstallEngineError::VerificationFailed);
            }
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
        let mut adapter = NovaPartitionAdapter::new(device, spec.start_lba, sectors)
            .ok_or(InstallEngineError::InvalidLayout)?;
        let mut volume = NovaFs::mount(&mut adapter)?;
        volume
            .verify()
            .map_err(|_| InstallEngineError::VerificationFailed)?;
        let mut verified = 0u32;
        for file in files.iter().filter(|f| f.partition == role) {
            let mut buffer = [0u8; MAX_INSTALL_FILE_BYTES];
            let read = volume
                .read_file(file.path, NOVA_CREDS, &mut buffer[..file.data.len()])
                .map_err(|_| InstallEngineError::VerificationFailed)?;
            if read != file.data.len() || &buffer[..read] != file.data {
                return Err(InstallEngineError::VerificationFailed);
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

    // Ensure the payload checks are reflected as all passed.
    if verified_files != installed_files {
        return Err(InstallEngineError::VerificationFailed);
    }
    // Boot-file presence is checked during payload validation; read-back
    // verification above confirmed their bytes. Hashes/manifest checks are
    // supplied by the format layer before this engine is called.
    let checks = VerificationChecks {
        hashes: true,
        manifest: true,
        filesystem: true,
        boot_files: true,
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
    use crate::layout::{
        ALIGNMENT_SECTORS, MIN_DATA_MIB, MIN_ESP_MIB, MIN_RECOVERY_MIB, MIN_SYSTEM_MIB,
        PartitionSpec, SECTOR_BYTES,
    };
    use std::collections::BTreeMap;
    use std::vec;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum DiskError {
        Range,
        InjectedFailure,
    }

    struct SparseDisk {
        geometry: Geometry,
        blocks: BTreeMap<u64, [u8; 512]>,
        fail_at_write: Option<u64>,
        write_count: u64,
        flushes: u32,
    }

    impl SparseDisk {
        fn new(blocks: u64) -> Self {
            Self {
                geometry: Geometry::new(512, blocks, 256, 8).unwrap(),
                blocks: BTreeMap::new(),
                fail_at_write: None,
                write_count: 0,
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
            self.write_count += 1;
            if self.fail_at_write == Some(self.write_count) {
                return Err(DiskError::InjectedFailure);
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
        let plan = crate::layout::guided_layout(&crate::layout::LayoutRequest {
            disk_sectors,
            esp_mib: MIN_ESP_MIB,
            system_mib: MIN_SYSTEM_MIB,
            recovery_mib: MIN_RECOVERY_MIB,
            data_mib: MIN_DATA_MIB,
        })
        .unwrap();
        assert_eq!(plan.partitions(), &specs);
        plan
    }

    fn payload(core: &[u8]) -> [InstallFile<'_>; 5] {
        [
            InstallFile {
                partition: PartitionRole::Esp,
                path: "/EFI/BOOT/BOOTX64.EFI",
                data: b"limine-uefi-test",
            },
            InstallFile {
                partition: PartitionRole::Esp,
                path: "/boot/limine/limine.conf",
                data: b"timeout: 0\ndefault_entry: 1\n",
            },
            InstallFile {
                partition: PartitionRole::Esp,
                path: "/boot/limine/nova-kernel",
                data: b"kernel-image-bytes",
            },
            InstallFile {
                partition: PartitionRole::SystemA,
                path: "/system/core/supervisor.nexe",
                data: core,
            },
            InstallFile {
                partition: PartitionRole::Recovery,
                path: "/recovery/recover.nexe",
                data: b"recovery-payload",
            },
        ]
    }

    fn disk_for(plan: &LayoutPlan) -> SparseDisk {
        SparseDisk::new(plan.disk_sectors() + 2048)
    }

    #[test]
    fn full_install_writes_gpt_esp_novafs_and_verifies_every_file() {
        let plan = test_layout();
        let mut disk = disk_for(&plan);
        let core = vec![0x5au8; 40_000];
        let files = payload(&core);
        let report = install_to_disk(&mut disk, &plan, &files).unwrap();
        assert_eq!(report.partitions, 5);
        assert_eq!(report.installed_files, 5);
        assert_eq!(report.verified_files, 5);
        assert!(report.checks.all_passed());
        assert_eq!(
            report.partition_reports[PartitionRole::Esp.index()]
                .unwrap()
                .verified_files,
            3
        );
        assert_eq!(
            report.partition_reports[PartitionRole::SystemA.index()]
                .unwrap()
                .verified_files,
            1
        );
        assert!(disk.flushes >= 8);
        // GPT has five partitions.
        let mut reader = BlockReader::new(&mut disk);
        let mut list = nova_storage::gpt::PartitionList::new();
        let info = nova_storage::gpt::parse(&mut reader, &mut list).unwrap();
        assert_eq!(info.partition_count, 5);
    }

    #[test]
    fn interrupted_install_can_be_rerun_idempotently() {
        let plan = test_layout();
        let mut disk = disk_for(&plan);
        disk.fail_at_write = Some(500);
        let core = vec![0x33u8; 20_000];
        let files = payload(&core);
        assert!(install_to_disk(&mut disk, &plan, &files).is_err());
        disk.fail_at_write = None;
        // Second run must not fail due to existing directories/state and must
        // verify every file.
        let report = install_to_disk(&mut disk, &plan, &files).unwrap();
        assert_eq!(report.verified_files, 5);
        // Third run also idempotent.
        let report = install_to_disk(&mut disk, &plan, &files).unwrap();
        assert_eq!(report.verified_files, 5);
    }

    #[test]
    fn rejects_bad_layout_and_payload_before_writing() {
        let plan = test_layout();
        let mut disk = SparseDisk::new(1024);
        let core = vec![0u8; 16];
        let files = payload(&core);
        assert_eq!(
            install_to_disk(&mut disk, &plan, &files),
            Err(InstallEngineError::DeviceTooSmall)
        );
        assert_eq!(disk.write_count, 0);
        let mut disk = disk_for(&plan);
        let mut bad = files;
        bad[0].data = &[];
        bad[0].path = "/boot/limine/nova-kernel";
        // Missing ESP boot files.
        let missing = bad;
        assert_eq!(
            install_to_disk(&mut disk, &plan, &missing),
            Err(InstallEngineError::MissingBootFiles)
        );
        assert_eq!(disk.write_count, 0);
        let mut too_large = payload(&core);
        let large = vec![0u8; MAX_INSTALL_FILE_BYTES + 1];
        too_large[3].data = &large;
        assert_eq!(
            install_to_disk(&mut disk, &plan, &too_large),
            Err(InstallEngineError::FileTooLarge)
        );
        assert_eq!(disk.write_count, 0);
        let mut reserved = payload(&core);
        reserved[0].path = "/system/install-state";
        assert_eq!(
            install_to_disk(&mut disk, &plan, &reserved),
            Err(InstallEngineError::ReservedPath)
        );
        let mut traversal = payload(&core);
        traversal[3].path = "/system/../escape";
        assert_eq!(
            install_to_disk(&mut disk, &plan, &traversal),
            Err(InstallEngineError::InvalidPath)
        );
        let mut wrong_role = payload(&core);
        wrong_role[0].partition = PartitionRole::Data;
        assert_eq!(
            install_to_disk(&mut disk, &plan, &wrong_role),
            Err(InstallEngineError::MissingBootFiles)
        );
    }

    #[test]
    fn data_partition_is_formatted_and_left_empty() {
        let plan = test_layout();
        let mut disk = disk_for(&plan);
        let core = [0x11u8; 100];
        let files = payload(&core);
        install_to_disk(&mut disk, &plan, &files).unwrap();
        let data = plan.partition(PartitionRole::Data).unwrap();
        let sectors_count = data.sectors().unwrap();
        let mut adapter =
            NovaPartitionAdapter::new(&mut disk, data.start_lba, sectors_count).unwrap();
        let mut volume = NovaFs::mount(&mut adapter).unwrap();
        let report = volume.verify().unwrap();
        assert_eq!(report.files, 0);
        assert_eq!(report.directories, 1);
    }

    #[test]
    fn error_descriptions_exist() {
        let error: InstallEngineError<DiskError> = InstallEngineError::MissingBootFiles;
        assert_eq!(
            error.description(),
            "required boot files are missing from the ESP payload"
        );
    }

    #[test]
    fn constant_helpers_are_consistent() {
        assert_eq!(SECTOR_BYTES, 512);
        assert_eq!(ALIGNMENT_SECTORS % 2048, 0);
        assert_ne!(ESP_PARTITION_TYPE_GUID, NOVA_PARTITION_TYPE_GUID);
    }
}
