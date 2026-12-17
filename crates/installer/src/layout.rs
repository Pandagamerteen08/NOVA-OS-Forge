//! Guided and manual installation layout planning.

use crate::InstallError;

/// Bytes per logical sector used in layout math.
pub const SECTOR_BYTES: u64 = 512;
/// Partition start alignment: 1 MiB.
pub const ALIGNMENT_SECTORS: u64 = 2048;
const SECTORS_PER_MIB: u64 = 2048;
const SECTORS_PER_GIB: u64 = SECTORS_PER_MIB * 1024;
const MAX_MANUAL_PARTITIONS: usize = 16;

/// Minimum sizes in MiB for each partition role.
pub const MIN_ESP_MIB: u64 = 64;
pub const MIN_SYSTEM_MIB: u64 = 512;
pub const MIN_RECOVERY_MIB: u64 = 64;
pub const MIN_DATA_MIB: u64 = 64;

/// Filesystem on a partition.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FsKind {
    /// FAT32, used for the UEFI ESP.
    Fat32,
    /// Native NOVA filesystem.
    NovaFs,
}

/// Fixed installed-system partition roles.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PartitionRole {
    Esp,
    SystemA,
    SystemB,
    Recovery,
    Data,
}

impl PartitionRole {
    /// All five required roles in guided order.
    pub const ALL: [PartitionRole; 5] = [
        Self::Esp,
        Self::SystemA,
        Self::SystemB,
        Self::Recovery,
        Self::Data,
    ];

    /// Index in `ALL`.
    pub const fn index(self) -> usize {
        match self {
            Self::Esp => 0,
            Self::SystemA => 1,
            Self::SystemB => 2,
            Self::Recovery => 3,
            Self::Data => 4,
        }
    }

    /// Required filesystem kind.
    pub const fn required_filesystem(self) -> FsKind {
        match self {
            Self::Esp => FsKind::Fat32,
            _ => FsKind::NovaFs,
        }
    }

    /// Minimum size in MiB.
    pub const fn minimum_mib(self) -> u64 {
        match self {
            Self::Esp => MIN_ESP_MIB,
            Self::SystemA | Self::SystemB => MIN_SYSTEM_MIB,
            Self::Recovery => MIN_RECOVERY_MIB,
            Self::Data => MIN_DATA_MIB,
        }
    }

    /// Role name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Esp => "ESP",
            Self::SystemA => "System A",
            Self::SystemB => "System B",
            Self::Recovery => "Recovery",
            Self::Data => "User data",
        }
    }
}

/// One partition range. `end_lba` is exclusive.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PartitionSpec {
    pub role: PartitionRole,
    pub filesystem: FsKind,
    pub start_lba: u64,
    pub end_lba: u64,
}

impl PartitionSpec {
    /// Number of sectors covered.
    pub fn sectors(&self) -> Result<u64, InstallError> {
        self.end_lba
            .checked_sub(self.start_lba)
            .ok_or(InstallError::Misaligned)
    }

    /// Size in bytes.
    pub fn bytes(&self) -> Result<u64, InstallError> {
        self.sectors()?
            .checked_mul(SECTOR_BYTES)
            .ok_or(InstallError::InvalidArgument)
    }

    /// Size in MiB rounded down.
    pub fn mib(&self) -> Result<u64, InstallError> {
        Ok(self.sectors()? / SECTORS_PER_MIB)
    }
}

/// Sizes requested for a guided installation layout, in MiB.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LayoutRequest {
    pub disk_sectors: u64,
    pub esp_mib: u64,
    pub system_mib: u64,
    pub recovery_mib: u64,
    pub data_mib: u64,
}

/// Validated five-partition installation layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LayoutPlan {
    partitions: [PartitionSpec; 5],
    disk_sectors: u64,
}

impl LayoutPlan {
    /// Partitions in guided order.
    pub fn partitions(&self) -> &[PartitionSpec; 5] {
        &self.partitions
    }

    /// Disk capacity this layout was planned for.
    pub const fn disk_sectors(&self) -> u64 {
        self.disk_sectors
    }

    /// Returns the partition for one role.
    pub fn partition(&self, role: PartitionRole) -> Option<&PartitionSpec> {
        self.partitions.iter().find(|p| p.role == role)
    }

    /// Sum of all partition bytes.
    pub fn total_bytes(&self) -> Result<u64, InstallError> {
        let mut total = 0u64;
        for partition in &self.partitions {
            total = total
                .checked_add(partition.bytes()?)
                .ok_or(InstallError::InvalidArgument)?;
        }
        Ok(total)
    }
}

fn mib_to_sectors(mib: u64) -> Result<u64, InstallError> {
    if mib == 0 {
        return Err(InstallError::InvalidArgument);
    }
    mib.checked_mul(SECTORS_PER_MIB)
        .ok_or(InstallError::InvalidArgument)
}

/// Default guided layout sizes for a disk: 256 MiB ESP, 4 GiB per system
/// slot, 1 GiB recovery, and the rest for user data.
pub fn default_layout_request(disk_sectors: u64) -> Result<LayoutRequest, InstallError> {
    if disk_sectors == 0 {
        return Err(InstallError::InvalidArgument);
    }
    let esp = mib_to_sectors(256)?;
    let system = mib_to_sectors(4096)?;
    let recovery = mib_to_sectors(1024)?;
    let min_data = mib_to_sectors(MIN_DATA_MIB)?;
    let fixed = ALIGNMENT_SECTORS
        .checked_add(esp)
        .and_then(|v| v.checked_add(system))
        .and_then(|v| v.checked_add(system))
        .and_then(|v| v.checked_add(recovery))
        .and_then(|v| v.checked_add(min_data))
        .ok_or(InstallError::TooSmall)?;
    if disk_sectors < fixed {
        return Err(InstallError::TooSmall);
    }
    let remaining_sectors = disk_sectors - fixed;
    let data_mib = MIN_DATA_MIB + remaining_sectors / SECTORS_PER_MIB;
    Ok(LayoutRequest {
        disk_sectors,
        esp_mib: 256,
        system_mib: 4096,
        recovery_mib: 1024,
        data_mib,
    })
}

fn validate_request(request: &LayoutRequest) -> Result<(), InstallError> {
    if request.disk_sectors == 0 {
        return Err(InstallError::InvalidArgument);
    }
    if request.esp_mib < MIN_ESP_MIB {
        return Err(InstallError::InvalidEsp);
    }
    if request.system_mib < MIN_SYSTEM_MIB
        || request.recovery_mib < MIN_RECOVERY_MIB
        || request.data_mib < MIN_DATA_MIB
    {
        return Err(InstallError::TooSmall);
    }
    // Keep each size representable when converted to sectors.
    for value in [
        request.esp_mib,
        request.system_mib,
        request.recovery_mib,
        request.data_mib,
    ] {
        mib_to_sectors(value)?;
    }
    Ok(())
}

/// Plans the guided five-partition layout starting at the 1 MiB alignment
/// boundary. System A and B always receive the same size.
pub fn guided_layout(request: &LayoutRequest) -> Result<LayoutPlan, InstallError> {
    validate_request(request)?;
    let mut cursor = ALIGNMENT_SECTORS;
    let mut partitions = [PartitionSpec {
        role: PartitionRole::Esp,
        filesystem: FsKind::Fat32,
        start_lba: 0,
        end_lba: 0,
    }; 5];

    for (index, role) in PartitionRole::ALL.into_iter().enumerate() {
        let size_mib = match role {
            PartitionRole::Esp => request.esp_mib,
            PartitionRole::SystemA | PartitionRole::SystemB => request.system_mib,
            PartitionRole::Recovery => request.recovery_mib,
            PartitionRole::Data => request.data_mib,
        };
        let size = mib_to_sectors(size_mib)?;
        let end = cursor.checked_add(size).ok_or(InstallError::TooSmall)?;
        if end > request.disk_sectors {
            return Err(InstallError::TooSmall);
        }
        partitions[index] = PartitionSpec {
            role,
            filesystem: role.required_filesystem(),
            start_lba: cursor,
            end_lba: end,
        };
        cursor = end;
    }

    let plan = LayoutPlan {
        partitions,
        disk_sectors: request.disk_sectors,
    };
    validate_manual_layout(request.disk_sectors, &plan.partitions)?;
    Ok(plan)
}

/// Validates an advanced/manual layout. All five required roles must appear
/// once, with valid filesystems, alignment, bounds, minimum sizes, equal system
/// slots and no overlaps.
pub fn validate_manual_layout(
    disk_sectors: u64,
    partitions: &[PartitionSpec],
) -> Result<(), InstallError> {
    if disk_sectors == 0 || partitions.is_empty() || partitions.len() > MAX_MANUAL_PARTITIONS {
        return Err(InstallError::InvalidArgument);
    }
    let mut seen = [false; 5];
    for partition in partitions {
        let role_index = partition.role.index();
        if seen[role_index] {
            return Err(InstallError::Overlap);
        }
        seen[role_index] = true;
        if partition.filesystem != partition.role.required_filesystem() {
            return Err(match partition.role {
                PartitionRole::Esp => InstallError::InvalidEsp,
                _ => InstallError::InvalidArgument,
            });
        }
        if partition.start_lba % ALIGNMENT_SECTORS != 0 {
            return Err(InstallError::Misaligned);
        }
        if partition.end_lba <= partition.start_lba || partition.end_lba > disk_sectors {
            return Err(InstallError::Misaligned);
        }
        if partition.role == PartitionRole::Esp && partition.start_lba == 0 {
            return Err(InstallError::InvalidEsp);
        }
        let minimum_bytes = partition
            .role
            .minimum_mib()
            .checked_mul(SECTORS_PER_MIB)
            .and_then(|sectors| sectors.checked_mul(SECTOR_BYTES))
            .ok_or(InstallError::InvalidArgument)?;
        if partition.bytes()? < minimum_bytes {
            return Err(InstallError::TooSmall);
        }
    }
    if seen.iter().any(|present| !present) {
        return Err(InstallError::InvalidArgument);
    }

    // Overlap is checked before equal-slot sizing so overlapping edits report
    // the more specific geometry error.
    let mut ranges = [(0u64, 0u64); MAX_MANUAL_PARTITIONS];
    for (index, partition) in partitions.iter().enumerate() {
        ranges[index] = (partition.start_lba, partition.end_lba);
    }
    for i in 0..partitions.len() {
        for j in (i + 1)..partitions.len() {
            let (a_start, a_end) = ranges[i];
            let (b_start, b_end) = ranges[j];
            if a_start < b_end && b_start < a_end {
                return Err(InstallError::Overlap);
            }
        }
    }

    let mut system_a = 0u64;
    let mut system_b = 0u64;
    for partition in partitions {
        if partition.role == PartitionRole::SystemA {
            system_a = partition.sectors()?;
        }
        if partition.role == PartitionRole::SystemB {
            system_b = partition.sectors()?;
        }
    }
    if system_a == 0 || system_a != system_b {
        return Err(InstallError::InvalidArgument);
    }
    Ok(())
}

/// Converts MiB to sectors for layout callers.
pub fn mib_sectors(mib: u64) -> Result<u64, InstallError> {
    mib.checked_mul(SECTORS_PER_MIB)
        .ok_or(InstallError::InvalidArgument)
}

/// Converts GiB to sectors for layout callers.
pub fn gib_sectors(gib: u64) -> Result<u64, InstallError> {
    gib.checked_mul(SECTORS_PER_GIB)
        .ok_or(InstallError::InvalidArgument)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_manual() -> [PartitionSpec; 5] {
        let mut p = [PartitionSpec {
            role: PartitionRole::Esp,
            filesystem: FsKind::Fat32,
            start_lba: 0,
            end_lba: 0,
        }; 5];
        let request = LayoutRequest {
            disk_sectors: gib_sectors(20).unwrap(),
            esp_mib: 128,
            system_mib: 2048,
            recovery_mib: 128,
            data_mib: 1024,
        };
        let plan = guided_layout(&request).unwrap();
        p[..].copy_from_slice(&plan.partitions);
        p
    }

    #[test]
    fn guided_layout_orders_aligned_partitions() {
        let request = LayoutRequest {
            disk_sectors: gib_sectors(16).unwrap(),
            esp_mib: 256,
            system_mib: 2048,
            recovery_mib: 256,
            data_mib: 2048,
        };
        let plan = guided_layout(&request).unwrap();
        let parts = plan.partitions();
        assert_eq!(parts[0].role, PartitionRole::Esp);
        assert_eq!(parts[0].filesystem, FsKind::Fat32);
        assert_eq!(parts[0].start_lba, ALIGNMENT_SECTORS);
        assert_eq!(parts[1].role, PartitionRole::SystemA);
        assert_eq!(parts[2].role, PartitionRole::SystemB);
        assert_eq!(parts[1].sectors().unwrap(), parts[2].sectors().unwrap());
        assert_eq!(parts[3].role, PartitionRole::Recovery);
        assert_eq!(parts[4].role, PartitionRole::Data);
        assert_eq!(
            parts[4].sectors().unwrap(),
            mib_sectors(request.data_mib).unwrap()
        );
        assert!(parts[4].end_lba <= request.disk_sectors);
        for p in parts {
            assert_eq!(p.start_lba % ALIGNMENT_SECTORS, 0);
        }
    }

    #[test]
    fn guided_layout_rejects_small_disk_and_invalid_esp() {
        assert_eq!(
            default_layout_request(gib_sectors(2).unwrap()),
            Err(InstallError::TooSmall)
        );
        let request = LayoutRequest {
            disk_sectors: gib_sectors(10).unwrap(),
            esp_mib: 32,
            system_mib: 1024,
            recovery_mib: 128,
            data_mib: 1024,
        };
        assert_eq!(guided_layout(&request), Err(InstallError::InvalidEsp));
        let request = LayoutRequest {
            disk_sectors: gib_sectors(10).unwrap(),
            esp_mib: 256,
            system_mib: 1024,
            recovery_mib: 128,
            data_mib: 1024,
        };
        let plan = guided_layout(&request).unwrap();
        assert!(plan.total_bytes().unwrap() > 0);
        assert_eq!(
            plan.partition(PartitionRole::Recovery).unwrap().role,
            PartitionRole::Recovery
        );
    }

    #[test]
    fn default_layout_uses_remaining_space_for_data() {
        let request = default_layout_request(gib_sectors(32).unwrap()).unwrap();
        assert_eq!(request.esp_mib, 256);
        assert_eq!(request.system_mib, 4096);
        assert_eq!(request.recovery_mib, 1024);
        assert!(request.data_mib >= 8192);
        assert!(guided_layout(&request).is_ok());
    }

    #[test]
    fn manual_layout_validation_detects_overlap_and_duplicate_roles() {
        let mut parts = valid_manual();
        assert!(validate_manual_layout(gib_sectors(20).unwrap(), &parts).is_ok());
        parts[2].start_lba = parts[1].start_lba;
        assert_eq!(
            validate_manual_layout(gib_sectors(20).unwrap(), &parts),
            Err(InstallError::Overlap)
        );
        let mut parts = valid_manual();
        parts[4].role = PartitionRole::Esp;
        parts[4].filesystem = FsKind::Fat32;
        assert_eq!(
            validate_manual_layout(gib_sectors(20).unwrap(), &parts),
            Err(InstallError::Overlap)
        );
    }

    #[test]
    fn manual_layout_rejects_bad_filesystem_alignment_and_unequal_slots() {
        let disk = gib_sectors(20).unwrap();
        let mut parts = valid_manual();
        parts[0].filesystem = FsKind::NovaFs;
        assert_eq!(
            validate_manual_layout(disk, &parts),
            Err(InstallError::InvalidEsp)
        );
        let mut parts = valid_manual();
        parts[2].filesystem = FsKind::Fat32;
        assert_eq!(
            validate_manual_layout(disk, &parts),
            Err(InstallError::InvalidArgument)
        );
        let mut parts = valid_manual();
        parts[2].start_lba += 1;
        assert_eq!(
            validate_manual_layout(disk, &parts),
            Err(InstallError::Misaligned)
        );
        let mut parts = valid_manual();
        parts[2].end_lba = parts[2].end_lba.saturating_sub(ALIGNMENT_SECTORS);
        assert_eq!(
            validate_manual_layout(disk, &parts),
            Err(InstallError::InvalidArgument)
        );
        let mut parts = valid_manual();
        parts[0].start_lba = 0;
        assert_eq!(
            validate_manual_layout(disk, &parts),
            Err(InstallError::InvalidEsp)
        );
    }

    #[test]
    fn manual_layout_rejects_missing_role_and_small_partition() {
        let disk = gib_sectors(20).unwrap();
        let parts = valid_manual();
        assert_eq!(
            validate_manual_layout(disk, &parts[..4]),
            Err(InstallError::InvalidArgument)
        );
        let mut parts = valid_manual();
        parts[3].end_lba = parts[3].start_lba + SECTORS_PER_MIB;
        assert_eq!(
            validate_manual_layout(disk, &parts),
            Err(InstallError::TooSmall)
        );
    }
}
