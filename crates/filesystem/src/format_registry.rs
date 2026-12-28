//! Format registry seam for the storage service.
//!
//! The registry records the approved official formats, their current
//! capability level and the partition roles they may serve. Only formats with
//! an existing validated runtime path are enabled. Future formats are listed
//! with [`CapabilityLevel::NotImplemented`] and `enabled = false` so the
//! service cannot mistake a policy entry for an implemented driver.
//!
//! The numeric [`FormatId`] values match the `STORAGE_FS_*` protocol codes.
//! Keep them stable: clients and on-disk tooling compare these codes.

/// Numeric filesystem code matching `STORAGE_FS_*` protocol values.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormatId {
    /// No validated filesystem.
    Unknown = 0,
    /// FAT12.
    Fat12 = 1,
    /// FAT16.
    Fat16 = 2,
    /// FAT32.
    Fat32 = 3,
    /// Native NOVA filesystem.
    NovaFs = 4,
    /// exFAT (official target, not implemented).
    ExFat = 5,
    /// NTFS (official target, not implemented).
    Ntfs = 6,
    /// ext2 (official target, not implemented).
    Ext2 = 7,
    /// ext3 (official target, not implemented).
    Ext3 = 8,
    /// ext4 (official target, not implemented).
    Ext4 = 9,
    /// UDF (official for optical/removable media, not implemented).
    Udf = 10,
    /// Btrfs (conditional candidate, not enabled).
    Btrfs = 11,
    /// XFS (conditional candidate, not enabled).
    Xfs = 12,
}

impl FormatId {
    /// Returns the protocol filesystem code.
    pub const fn code(self) -> u32 {
        self as u32
    }

    /// Resolves a protocol filesystem code.
    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Unknown),
            1 => Some(Self::Fat12),
            2 => Some(Self::Fat16),
            3 => Some(Self::Fat32),
            4 => Some(Self::NovaFs),
            5 => Some(Self::ExFat),
            6 => Some(Self::Ntfs),
            7 => Some(Self::Ext2),
            8 => Some(Self::Ext3),
            9 => Some(Self::Ext4),
            10 => Some(Self::Udf),
            11 => Some(Self::Btrfs),
            12 => Some(Self::Xfs),
            _ => None,
        }
    }

    /// Returns a short format name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Fat12 => "FAT12",
            Self::Fat16 => "FAT16",
            Self::Fat32 => "FAT32",
            Self::NovaFs => "NovaFS",
            Self::ExFat => "exFAT",
            Self::Ntfs => "NTFS",
            Self::Ext2 => "ext2",
            Self::Ext3 => "ext3",
            Self::Ext4 => "ext4",
            Self::Udf => "UDF",
            Self::Btrfs => "Btrfs",
            Self::Xfs => "XFS",
        }
    }
}

/// Capability level from the approved filesystem plan.
///
/// The numeric order follows the capability table. A higher level implies
/// that the lower evidence gates passed for the format's bounded scope.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CapabilityLevel {
    /// No runtime parser or writer exists.
    NotImplemented = 0,
    /// Signature or boot-sector marker recognized; no structural trust.
    Detected = 1,
    /// Identity and geometry validated enough to classify the volume.
    Recognized = 2,
    /// Primary metadata parsed and structurally checked.
    Validated = 3,
    /// Read-only mount path works.
    MountedReadOnly = 4,
    /// Read/write mount path works for the documented bounded feature set.
    MountedReadWrite = 5,
    /// Explicit formatting path works for the documented roles.
    Formattable = 6,
    /// Crash/interruption recovery evidence exists.
    InterruptionRecoverable = 7,
    /// Complete acceptance suite, review and no open release blocker.
    ProductionReady = 8,
}

impl CapabilityLevel {
    /// Returns the ordered rank.
    pub const fn rank(self) -> u8 {
        self as u8
    }

    /// Returns a short description.
    pub const fn description(self) -> &'static str {
        match self {
            Self::NotImplemented => "no runtime support",
            Self::Detected => "detected signature only",
            Self::Recognized => "recognized metadata",
            Self::Validated => "validated metadata",
            Self::MountedReadOnly => "mounted read-only",
            Self::MountedReadWrite => "mounted read/write",
            Self::Formattable => "formattable",
            Self::InterruptionRecoverable => "recoverable after interruption",
            Self::ProductionReady => "production-ready",
        }
    }

    /// Returns true when read access is part of the demonstrated level.
    pub const fn allows_read(self) -> bool {
        self.rank() >= Self::MountedReadOnly.rank()
    }

    /// Returns true when write access is part of the demonstrated level.
    pub const fn allows_write(self) -> bool {
        self.rank() >= Self::MountedReadWrite.rank()
    }
}

/// Partition role bit for an EFI System Partition / boot partition.
pub const ROLE_ESP: u32 = 1 << 0;
/// Partition role bit for a system slot.
pub const ROLE_SYSTEM: u32 = 1 << 1;
/// Partition role bit for a recovery partition.
pub const ROLE_RECOVERY: u32 = 1 << 2;
/// Partition role bit for general user data.
pub const ROLE_DATA: u32 = 1 << 3;
/// Partition role bit for application storage.
pub const ROLE_APPS: u32 = 1 << 4;
/// Partition role bit for shared data.
pub const ROLE_SHARED: u32 = 1 << 5;
/// Partition role bit for temporary data.
pub const ROLE_TEMP: u32 = 1 << 6;
/// Partition role bit for removable media.
pub const ROLE_REMOVABLE: u32 = 1 << 7;

/// One registered format entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FormatDescriptor {
    /// Stable format identifier.
    pub id: FormatId,
    /// Display name.
    pub name: &'static str,
    /// True when the format is on the approved official list.
    pub official: bool,
    /// True only when the runtime parser/mount path is implemented and tested.
    pub enabled: bool,
    /// Highest capability level demonstrated for the bounded runtime scope.
    pub level: CapabilityLevel,
    /// Approved partition roles for this format.
    pub roles: u32,
    /// Roles where a formatting implementation currently exists.
    pub format_roles: u32,
}

impl FormatDescriptor {
    /// Returns true when this enabled format supports one partition role.
    pub const fn supports_role(&self, role: u32) -> bool {
        self.enabled && (self.roles & role) != 0
    }

    /// Returns true when an enabled formatting path exists for one role.
    pub const fn can_format_role(&self, role: u32) -> bool {
        self.enabled && (self.format_roles & role) != 0
    }

    /// Returns true when an enabled read-only mount path exists.
    pub const fn mounted_read_only(&self) -> bool {
        self.enabled && self.level.allows_read()
    }

    /// Returns true when an enabled read/write mount path exists.
    pub const fn mounted_read_write(&self) -> bool {
        self.enabled && self.level.allows_write()
    }
}

const fn descriptor(
    id: FormatId,
    name: &'static str,
    official: bool,
    enabled: bool,
    level: CapabilityLevel,
    roles: u32,
    format_roles: u32,
) -> FormatDescriptor {
    FormatDescriptor {
        id,
        name,
        official,
        enabled,
        level,
        roles,
        format_roles,
    }
}

/// Registered formats in stable [`FormatId`] order.
///
/// Only FAT12/16/32 and NovaFS are enabled. exFAT records level `Validated`
/// for the host-tested bounded boot-region parser and library reader/writer in
/// `nova_filesystem::exfat`, but stays disabled: it has no storage-service
/// mount, grant, authorization or QEMU path yet, so it is not advertised as
/// mountable. All other official targets stay disabled until their phases pass
/// their audit and acceptance gates.
pub const FORMATS: [FormatDescriptor; 12] = [
    descriptor(
        FormatId::Unknown,
        "unknown",
        false,
        false,
        CapabilityLevel::NotImplemented,
        0,
        0,
    ),
    descriptor(
        FormatId::Fat12,
        "FAT12",
        true,
        true,
        CapabilityLevel::MountedReadOnly,
        ROLE_DATA | ROLE_REMOVABLE,
        0,
    ),
    descriptor(
        FormatId::Fat16,
        "FAT16",
        true,
        true,
        CapabilityLevel::MountedReadOnly,
        ROLE_DATA | ROLE_REMOVABLE,
        0,
    ),
    descriptor(
        FormatId::Fat32,
        "FAT32",
        true,
        true,
        CapabilityLevel::MountedReadWrite,
        ROLE_ESP | ROLE_SYSTEM | ROLE_RECOVERY | ROLE_DATA | ROLE_REMOVABLE,
        ROLE_ESP,
    ),
    descriptor(
        FormatId::NovaFs,
        "NovaFS",
        true,
        true,
        CapabilityLevel::MountedReadWrite,
        ROLE_SYSTEM
            | ROLE_RECOVERY
            | ROLE_DATA
            | ROLE_APPS
            | ROLE_SHARED
            | ROLE_TEMP
            | ROLE_REMOVABLE,
        ROLE_SYSTEM | ROLE_RECOVERY | ROLE_DATA,
    ),
    descriptor(
        // Host-tested: boot-region validation plus bounded root-directory
        // reader/writer in nova_filesystem::exfat. Disabled: not wired to the
        // storage service and no QEMU evidence yet.
        FormatId::ExFat,
        "exFAT",
        true,
        false,
        CapabilityLevel::Validated,
        0,
        0,
    ),
    descriptor(
        FormatId::Ntfs,
        "NTFS",
        true,
        false,
        CapabilityLevel::NotImplemented,
        0,
        0,
    ),
    descriptor(
        FormatId::Ext2,
        "ext2",
        true,
        false,
        CapabilityLevel::NotImplemented,
        0,
        0,
    ),
    descriptor(
        FormatId::Ext3,
        "ext3",
        true,
        false,
        CapabilityLevel::NotImplemented,
        0,
        0,
    ),
    descriptor(
        FormatId::Ext4,
        "ext4",
        true,
        false,
        CapabilityLevel::NotImplemented,
        0,
        0,
    ),
    descriptor(
        FormatId::Udf,
        "UDF",
        true,
        false,
        CapabilityLevel::NotImplemented,
        0,
        0,
    ),
    descriptor(
        FormatId::Btrfs,
        "Btrfs",
        false,
        false,
        CapabilityLevel::NotImplemented,
        0,
        0,
    ),
];

/// XFS descriptor entry is the last format identifier, outside the fixed
/// 12-entry array above; the registry lookup below returns it directly.
pub const XFS_DESCRIPTOR: FormatDescriptor = descriptor(
    FormatId::Xfs,
    "XFS",
    false,
    false,
    CapabilityLevel::NotImplemented,
    0,
    0,
);

/// Format identifiers with an enabled runtime handler, in detection order.
pub const ENABLED_FORMATS: [FormatId; 4] = [
    FormatId::Fat12,
    FormatId::Fat16,
    FormatId::Fat32,
    FormatId::NovaFs,
];

/// Returns the descriptor for one known format identifier.
pub const fn descriptor_for(id: FormatId) -> &'static FormatDescriptor {
    match id {
        FormatId::Unknown => &FORMATS[0],
        FormatId::Fat12 => &FORMATS[1],
        FormatId::Fat16 => &FORMATS[2],
        FormatId::Fat32 => &FORMATS[3],
        FormatId::NovaFs => &FORMATS[4],
        FormatId::ExFat => &FORMATS[5],
        FormatId::Ntfs => &FORMATS[6],
        FormatId::Ext2 => &FORMATS[7],
        FormatId::Ext3 => &FORMATS[8],
        FormatId::Ext4 => &FORMATS[9],
        FormatId::Udf => &FORMATS[10],
        FormatId::Btrfs => &FORMATS[11],
        FormatId::Xfs => &XFS_DESCRIPTOR,
    }
}

/// Resolves a protocol filesystem code to a descriptor.
pub const fn descriptor_for_code(code: u32) -> Option<&'static FormatDescriptor> {
    match FormatId::from_code(code) {
        Some(id) => Some(descriptor_for(id)),
        None => None,
    }
}

/// Returns true when the format code has an enabled runtime handler.
pub const fn is_enabled_code(code: u32) -> bool {
    match descriptor_for_code(code) {
        Some(descriptor) => descriptor.enabled,
        None => false,
    }
}

/// Returns true when the format descriptor is enabled.
pub const fn is_enabled(id: FormatId) -> bool {
    descriptor_for(id).enabled
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_existing_formats_are_enabled() {
        assert!(is_enabled(FormatId::Fat12));
        assert!(is_enabled(FormatId::Fat16));
        assert!(is_enabled(FormatId::Fat32));
        assert!(is_enabled(FormatId::NovaFs));

        let exfat = descriptor_for(FormatId::ExFat);
        assert!(!exfat.enabled, "exFAT must stay disabled at runtime");
        assert_eq!(exfat.level, CapabilityLevel::Validated);
        assert!(!exfat.mounted_read_only());
        assert!(!exfat.mounted_read_write());
        assert_eq!(exfat.format_roles, 0);
        assert!(!exfat.supports_role(ROLE_DATA));
        assert!(!is_enabled_code(FormatId::ExFat.code()));

        for id in [
            FormatId::Unknown,
            FormatId::Ntfs,
            FormatId::Ext2,
            FormatId::Ext3,
            FormatId::Ext4,
            FormatId::Udf,
            FormatId::Btrfs,
            FormatId::Xfs,
        ] {
            let entry = descriptor_for(id);
            assert!(!entry.enabled, "{} must stay disabled", entry.name);
            assert_eq!(entry.level, CapabilityLevel::NotImplemented);
            assert!(!entry.mounted_read_only());
            assert!(!entry.mounted_read_write());
            assert_eq!(entry.format_roles, 0);
            assert!(!entry.supports_role(ROLE_DATA));
            assert!(!is_enabled_code(id.code()));
        }

        assert_eq!(ENABLED_FORMATS.len(), 4);
        for id in ENABLED_FORMATS {
            assert!(descriptor_for(id).enabled);
        }
        assert!(descriptor_for_code(99).is_none());
        assert!(!is_enabled_code(99));
    }

    #[test]
    fn capability_levels_are_ordered_and_described() {
        let ordered = [
            CapabilityLevel::NotImplemented,
            CapabilityLevel::Detected,
            CapabilityLevel::Recognized,
            CapabilityLevel::Validated,
            CapabilityLevel::MountedReadOnly,
            CapabilityLevel::MountedReadWrite,
            CapabilityLevel::Formattable,
            CapabilityLevel::InterruptionRecoverable,
            CapabilityLevel::ProductionReady,
        ];
        for pair in ordered.windows(2) {
            assert!(pair[0] < pair[1]);
            assert!(pair[0].rank() < pair[1].rank());
            assert!(!pair[0].description().is_empty());
        }
        assert!(!CapabilityLevel::NotImplemented.allows_read());
        assert!(!CapabilityLevel::Validated.allows_write());
        assert!(CapabilityLevel::MountedReadOnly.allows_read());
        assert!(!CapabilityLevel::MountedReadOnly.allows_write());
        assert!(CapabilityLevel::MountedReadWrite.allows_write());

        assert_eq!(
            descriptor_for(FormatId::Fat12).level,
            CapabilityLevel::MountedReadOnly
        );
        assert_eq!(
            descriptor_for(FormatId::Fat16).level,
            CapabilityLevel::MountedReadOnly
        );
        assert_eq!(
            descriptor_for(FormatId::Fat32).level,
            CapabilityLevel::MountedReadWrite
        );
        assert_eq!(
            descriptor_for(FormatId::NovaFs).level,
            CapabilityLevel::MountedReadWrite
        );
    }

    #[test]
    fn role_and_format_coverage_match_approved_limits() {
        let fat12 = descriptor_for(FormatId::Fat12);
        let fat16 = descriptor_for(FormatId::Fat16);
        let fat32 = descriptor_for(FormatId::Fat32);
        let novafs = descriptor_for(FormatId::NovaFs);

        assert!(fat32.supports_role(ROLE_ESP));
        assert!(fat32.can_format_role(ROLE_ESP));
        assert!(!fat32.can_format_role(ROLE_DATA));
        assert!(fat32.supports_role(ROLE_SYSTEM));
        assert!(!fat12.supports_role(ROLE_ESP));
        assert!(!fat16.supports_role(ROLE_ESP));
        assert!(!fat12.can_format_role(ROLE_DATA));
        assert!(!fat16.can_format_role(ROLE_DATA));

        assert!(novafs.supports_role(ROLE_SYSTEM));
        assert!(novafs.supports_role(ROLE_RECOVERY));
        assert!(novafs.supports_role(ROLE_DATA));
        assert!(novafs.can_format_role(ROLE_SYSTEM));
        assert!(novafs.can_format_role(ROLE_RECOVERY));
        assert!(novafs.can_format_role(ROLE_DATA));
        assert!(!novafs.can_format_role(ROLE_ESP));

        assert!(fat32.official);
        assert!(fat12.official);
        assert!(fat16.official);
        assert!(novafs.official);
        assert!(descriptor_for(FormatId::ExFat).official);
        assert!(descriptor_for(FormatId::Udf).official);
        assert!(!descriptor_for(FormatId::Btrfs).official);
        assert!(!descriptor_for(FormatId::Xfs).official);

        assert_eq!(FormatId::Fat32.code(), 3);
        assert_eq!(FormatId::NovaFs.code(), 4);
        assert_eq!(FormatId::from_code(4), Some(FormatId::NovaFs));
        assert_eq!(FormatId::from_code(42), None);
    }
}
