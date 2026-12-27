//! Volume identity, mount records, mount grants and safe unmount/flush policy.
//!
//! This module is the host-testable foundation for the storage service. It is
//! independent of the block transport and the IPC records:
//!
//! - [`VolumeIdentity`] derives a stable 16-byte volume identifier from the
//!   GPT partition identity and filesystem identity. Labels and boot-order
//!   indices are never inputs.
//! - [`MountRecord`] joins identity, geometry, filesystem type/version, label,
//!   mount mode, mount grant, encryption state, refusal reason and capability
//!   flags.
//! - [`MountGrant`] is an explicit per-volume grant table. The system
//!   principal keeps the current trusted-service behavior; ordinary users
//!   need a grant, and only the system principal or an elevated administrator
//!   may change grants. UID 0 receives no implicit bypass.
//! - [`MountLifecycle`] defines safe unmount and flush rules: busy detection,
//!   flush-before-unmount, handle invalidation and rejection of new opens
//!   after unmount.

use crate::namespace::VolumeId;

/// Fixed width of a stable volume identifier in bytes.
pub const VOLUME_ID_BYTES: usize = 16;
/// Maximum stored volume label bytes in a mount record.
pub const MAX_VOLUME_LABEL_BYTES: usize = 36;
/// Maximum per-user entries in one mount grant table.
pub const MAX_GRANT_USERS: usize = 8;

/// Volume capability bit: read access.
pub const CAP_READ: u32 = 1 << 0;
/// Volume capability bit: write access is mounted and granted.
pub const CAP_WRITE: u32 = 1 << 1;
/// Volume capability bit: flush is available.
pub const CAP_FLUSH: u32 = 1 << 2;
/// Volume capability bit: safe unmount is available.
pub const CAP_UNMOUNT: u32 = 1 << 3;
/// Volume capability bit: a formatting path exists for this role.
pub const CAP_FORMAT: u32 = 1 << 4;
/// Volume capability bit: label editing is granted.
pub const CAP_LABEL_EDIT: u32 = 1 << 5;
/// Volume capability bit: volume details are readable.
pub const CAP_DETAILS: u32 = 1 << 6;

/// Stable 128-bit volume identity inputs.
///
/// The label and mount point are deliberately absent: changing a display name
/// must not change access grants or recovery references.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumeIdentityInput {
    /// GPT partition unique GUID bytes, or `[0; 16]` when unavailable.
    pub partition_unique_guid: [u8; 16],
    /// Zero-based partition-table entry index.
    pub partition_index: u32,
    /// First inclusive partition LBA.
    pub first_lba: u64,
    /// Partition length in logical blocks.
    pub block_count: u64,
    /// Protocol filesystem code.
    pub fs_type: u32,
    /// Filesystem serial/UUID value when the format provides one, else zero.
    pub filesystem_serial: u32,
}

/// Where a volume identity mainly came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VolumeIdSource {
    /// The GPT partition unique GUID was non-zero.
    GptUniqueGuid,
    /// The GPT unique GUID was empty, so partition geometry was used.
    GeometryDerived,
}

/// Stable volume identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumeIdentity {
    id: VolumeId,
    source: VolumeIdSource,
}

const FNV_OFFSET_A: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_OFFSET_B: u64 = 0x8422_2325_cbf2_9ce4;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn mix_bytes(a: &mut u64, b: &mut u64, bytes: &[u8]) {
    for &byte in bytes {
        *a ^= u64::from(byte);
        *a = a.wrapping_mul(FNV_PRIME);
        *b ^= u64::from(byte) ^ 0x5a;
        *b = b.wrapping_mul(FNV_PRIME);
    }
}

fn finalize_hash(mut value: u64) -> u64 {
    value ^= value >> 30;
    value = value.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

impl VolumeIdentity {
    /// Derives a deterministic, non-zero volume identity.
    ///
    /// The identity mixes the GPT unique GUID, partition geometry, filesystem
    /// type and filesystem serial. A reformat with a new serial therefore
    /// produces a new identity, while a label edit does not.
    pub fn derive(input: VolumeIdentityInput) -> Self {
        let guid_is_nonzero = input.partition_unique_guid.iter().any(|byte| *byte != 0);
        let mut a = FNV_OFFSET_A;
        let mut b = FNV_OFFSET_B;
        mix_bytes(&mut a, &mut b, b"NOVA-VOLUME-ID-1");
        mix_bytes(&mut a, &mut b, &input.partition_unique_guid);
        mix_bytes(&mut a, &mut b, &input.partition_index.to_le_bytes());
        mix_bytes(&mut a, &mut b, &input.first_lba.to_le_bytes());
        mix_bytes(&mut a, &mut b, &input.block_count.to_le_bytes());
        mix_bytes(&mut a, &mut b, &input.fs_type.to_le_bytes());
        mix_bytes(&mut a, &mut b, &input.filesystem_serial.to_le_bytes());
        let lower = finalize_hash(a);
        let upper = finalize_hash(b);
        let mut bytes = [0u8; VOLUME_ID_BYTES];
        bytes[..8].copy_from_slice(&lower.to_le_bytes());
        bytes[8..].copy_from_slice(&upper.to_le_bytes());
        if bytes.iter().all(|byte| *byte == 0) {
            bytes[VOLUME_ID_BYTES - 1] = 1;
        }
        Self {
            id: VolumeId::new(bytes),
            source: if guid_is_nonzero {
                VolumeIdSource::GptUniqueGuid
            } else {
                VolumeIdSource::GeometryDerived
            },
        }
    }

    /// Returns the stable identifier.
    pub const fn id(&self) -> VolumeId {
        self.id
    }

    /// Returns the identity source.
    pub const fn source(&self) -> VolumeIdSource {
        self.source
    }
}

/// Error returned when a volume ID is already present in one device registry.
pub const DUPLICATE_VOLUME_ID: &str = "duplicate volume id";

/// Fixed-capacity registry of mounted volume IDs for one device.
///
/// A volume ID is intentionally stable across reboot and across a cloned disk
/// image: it identifies the volume lineage, not a physical drive. Two clones
/// attached at the same time on different devices therefore need a
/// device-qualified key at a higher layer. Within one device, a duplicate ID
/// means two GPT entries produced the same 128-bit identity (for example a
/// hash collision or malformed table). The safe policy is fail closed: the
/// later volume is not mounted and no existing mount record is overwritten.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumeIdRegistry<const CAPACITY: usize> {
    entries: [Option<VolumeId>; CAPACITY],
}

impl<const CAPACITY: usize> VolumeIdRegistry<CAPACITY> {
    /// Creates an empty registry.
    pub const fn new() -> Self {
        Self {
            entries: [None; CAPACITY],
        }
    }

    /// Clears every entry.
    pub fn clear(&mut self) {
        self.entries = [None; CAPACITY];
    }

    /// Inserts one ID, or returns [`DUPLICATE_VOLUME_ID`] without changing
    /// the registry when the same ID is already present or the table is full.
    pub fn insert(&mut self, id: VolumeId) -> Result<(), &'static str> {
        for entry in self.entries.iter() {
            if *entry == Some(id) {
                return Err(DUPLICATE_VOLUME_ID);
            }
        }
        for entry in self.entries.iter_mut() {
            if entry.is_none() {
                *entry = Some(id);
                return Ok(());
            }
        }
        Err("volume id registry full")
    }

    /// Returns the number of registered IDs.
    pub fn len(&self) -> usize {
        self.entries.iter().filter(|entry| entry.is_some()).count()
    }

    /// Returns true when no ID is registered.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<const CAPACITY: usize> Default for VolumeIdRegistry<CAPACITY> {
    fn default() -> Self {
        Self::new()
    }
}

/// Opaque device identity stored in a mount record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeviceIdentity([u8; 16]);

impl DeviceIdentity {
    /// Empty identity for a device without a reported identifier.
    pub const UNKNOWN: Self = Self([0; 16]);

    /// Builds an identity from 16 opaque bytes.
    pub const fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Returns the raw identity bytes.
    pub const fn bytes(&self) -> [u8; 16] {
        self.0
    }

    /// Returns true when the device reported or was assigned an identity.
    pub fn is_known(&self) -> bool {
        self.0 != [0; 16]
    }
}

/// Mount mode for one volume.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MountMode {
    /// Reads only; mutations are rejected.
    ReadOnly,
    /// Reads and writes are allowed when refused features are absent.
    ReadWrite,
}

impl MountMode {
    /// Returns true when writes are allowed by the mode.
    pub const fn allows_write(self) -> bool {
        matches!(self, Self::ReadWrite)
    }

    /// Returns a short description.
    pub const fn description(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::ReadWrite => "read/write",
        }
    }

    /// Protocol mount-mode code mirrored in `nova_syscall::storage`.
    pub const fn protocol_code(self) -> u32 {
        match self {
            Self::ReadOnly => 1,
            Self::ReadWrite => 2,
        }
    }
}

/// Visible reason a volume is read-only or refuses writes.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VolumeRefusal {
    /// No write refusal.
    None = 0,
    /// The format has no runtime writer yet (FAT12/FAT16 today).
    WriteUnsupported = 1,
    /// The volume is dirty and needs an explicit check/repair.
    Dirty = 2,
    /// The volume is hibernated or fast-started by another OS.
    Hibernated = 3,
    /// Windows Fast Startup left the volume in a hybrid state.
    FastStartup = 4,
    /// A journal or transaction log needs explicit replay.
    PendingLogReplay = 5,
    /// A feature is not supported for writes.
    UnsupportedFeature = 6,
    /// The device or medium is read-only.
    ReadOnlyMedia = 7,
    /// Metadata corruption was detected; no automatic repair is attempted.
    Damaged = 8,
    /// The format is known but not enabled.
    UnsupportedFormat = 9,
    /// No validated filesystem signature was found.
    Unrecognized = 10,
    /// The caller lacks a mount grant.
    NotGranted = 11,
    /// Open handles or another client block the operation.
    Busy = 12,
    /// The volume is not mounted.
    Unmounted = 13,
    /// Recognized filesystem metadata failed validation or mount.
    MountFailed = 14,
    /// Another partition already uses the same derived volume identity.
    DuplicateId = 15,
    /// No free volume slot remains in the service mount table.
    SlotLimit = 16,
}

impl VolumeRefusal {
    /// Returns the protocol refusal code.
    pub const fn code(self) -> u32 {
        self as u32
    }

    /// Returns a user-safe explanation.
    pub const fn description(self) -> &'static str {
        match self {
            Self::None => "no refusal",
            Self::WriteUnsupported => "this filesystem is mounted read-only",
            Self::Dirty => "the volume is dirty and needs a check",
            Self::Hibernated => "the volume is hibernated",
            Self::FastStartup => "the volume was left by Fast Startup",
            Self::PendingLogReplay => "the volume has a pending log replay",
            Self::UnsupportedFeature => "the volume uses an unsupported feature",
            Self::ReadOnlyMedia => "the device or medium is read-only",
            Self::Damaged => "the volume is damaged and mounted read-only",
            Self::UnsupportedFormat => "the filesystem is not enabled",
            Self::Unrecognized => "the partition has no recognized filesystem",
            Self::NotGranted => "a mount grant is required",
            Self::Busy => "the volume is busy",
            Self::Unmounted => "the volume is not mounted",
            Self::MountFailed => "the filesystem metadata could not be mounted",
            Self::DuplicateId => "another partition has the same volume identifier",
            Self::SlotLimit => "no free volume mount slot is available",
        }
    }

    /// Returns true when this refusal blocks writes.
    pub const fn blocks_write(self) -> bool {
        !matches!(self, Self::None)
    }

    /// Maps the refusal to a stable error class.
    pub const fn error_class(self) -> Option<StorageErrorClass> {
        match self {
            Self::None => None,
            Self::WriteUnsupported
            | Self::UnsupportedFeature
            | Self::UnsupportedFormat
            | Self::Unrecognized => Some(StorageErrorClass::NotSupported),
            Self::Dirty | Self::PendingLogReplay => Some(StorageErrorClass::Dirty),
            Self::Hibernated | Self::FastStartup => Some(StorageErrorClass::Hibernated),
            Self::ReadOnlyMedia => Some(StorageErrorClass::ReadOnly),
            Self::Damaged => Some(StorageErrorClass::Corrupt),
            Self::NotGranted => Some(StorageErrorClass::Permission),
            Self::Busy | Self::SlotLimit => Some(StorageErrorClass::Busy),
            Self::Unmounted => Some(StorageErrorClass::Unmounted),
            Self::MountFailed => Some(StorageErrorClass::Corrupt),
            Self::DuplicateId => Some(StorageErrorClass::Busy),
        }
    }
}

/// Stable storage error classes independent of transport status codes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StorageErrorClass {
    /// Operation or format is not supported.
    NotSupported,
    /// Volume or medium is read-only.
    ReadOnly,
    /// Volume is dirty.
    Dirty,
    /// Volume is hibernated or fast-started.
    Hibernated,
    /// Caller lacks permission or a mount grant.
    Permission,
    /// Volume has no free space.
    Full,
    /// Filesystem metadata is corrupt.
    Corrupt,
    /// Block transport or device failure.
    Io,
    /// Volume or handle table is busy.
    Busy,
    /// Operation timed out.
    Timeout,
    /// Operation was cancelled.
    Cancelled,
    /// Path or volume was not found.
    NotFound,
    /// Request arguments are invalid.
    Invalid,
    /// Volume is not mounted.
    Unmounted,
}

impl StorageErrorClass {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::NotSupported => "operation or format not supported",
            Self::ReadOnly => "volume is read-only",
            Self::Dirty => "volume is dirty",
            Self::Hibernated => "volume is hibernated",
            Self::Permission => "permission denied",
            Self::Full => "volume is full",
            Self::Corrupt => "filesystem metadata is corrupt",
            Self::Io => "device input/output error",
            Self::Busy => "volume is busy",
            Self::Timeout => "operation timed out",
            Self::Cancelled => "operation was cancelled",
            Self::NotFound => "not found",
            Self::Invalid => "invalid request",
            Self::Unmounted => "volume is not mounted",
        }
    }
}

/// Subject that requests volume access or grant management.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GrantSubject {
    /// Trusted storage service/system principal.
    System,
    /// Elevated administrator principal identified by UID.
    Administrator(u32),
    /// Standard local user identified by UID. UID 0 has no bypass.
    User(u32),
}

/// One per-user grant entry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserGrant {
    /// Local user identifier.
    pub uid: u32,
    /// Highest mode granted to this user.
    pub mode: MountMode,
    /// True when this user may edit the volume label.
    pub can_edit_label: bool,
}

/// Error from a mount-grant table operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GrantError {
    /// The fixed per-volume user grant table is full.
    TableFull,
    /// The subject lacks permission to change grants.
    NotAuthorized,
}

/// Explicit per-volume mount grant table.
///
/// The system principal holds the legacy trusted-service grant. Ordinary
/// users need an entry. Only [`GrantSubject::System`] and
/// [`GrantSubject::Administrator`] may change grants; an administrator still
/// needs an explicit entry to read or write user data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MountGrant {
    system_mode: Option<MountMode>,
    users: [Option<UserGrant>; MAX_GRANT_USERS],
}

impl MountGrant {
    /// Creates a grant table with no access.
    pub const fn none() -> Self {
        Self {
            system_mode: None,
            users: [None; MAX_GRANT_USERS],
        }
    }

    /// Creates a grant table for the trusted system principal only.
    pub const fn system(mode: MountMode) -> Self {
        Self {
            system_mode: Some(mode),
            users: [None; MAX_GRANT_USERS],
        }
    }

    /// Returns the system-principal grant, when present.
    pub const fn system_mode(&self) -> Option<MountMode> {
        self.system_mode
    }

    /// Returns the highest mode granted to any subject.
    pub fn maximum_mode(&self) -> Option<MountMode> {
        let mut result = self.system_mode;
        for entry in self.users.iter().flatten() {
            if entry.mode.allows_write() {
                return Some(MountMode::ReadWrite);
            }
            if result.is_none() {
                result = Some(MountMode::ReadOnly);
            }
        }
        result
    }

    /// Returns the grant entry for one user.
    pub fn user_grant(&self, uid: u32) -> Option<UserGrant> {
        self.users
            .iter()
            .flatten()
            .find(|entry| entry.uid == uid)
            .copied()
    }

    /// Returns the number of stored per-user grants.
    pub fn user_count(&self) -> usize {
        self.users.iter().filter(|slot| slot.is_some()).count()
    }

    fn matching_mode(&self, subject: GrantSubject) -> Option<MountMode> {
        match subject {
            GrantSubject::System => self.system_mode,
            GrantSubject::Administrator(uid) | GrantSubject::User(uid) => {
                self.user_grant(uid).map(|entry| entry.mode)
            }
        }
    }

    /// Checks one subject for read or write access.
    ///
    /// Returns [`StorageErrorClass::Permission`] when no grant exists and
    /// [`StorageErrorClass::ReadOnly`] when only reads are granted.
    pub fn allows(
        &self,
        subject: GrantSubject,
        requested: MountMode,
    ) -> Result<(), StorageErrorClass> {
        let Some(granted) = self.matching_mode(subject) else {
            return Err(StorageErrorClass::Permission);
        };
        if requested.allows_write() && !granted.allows_write() {
            return Err(StorageErrorClass::ReadOnly);
        }
        Ok(())
    }

    /// Returns true when the trusted system principal may write.
    pub fn allows_system_write(&self) -> bool {
        self.allows(GrantSubject::System, MountMode::ReadWrite)
            .is_ok()
    }

    /// Returns true when one subject may change mount grants.
    pub const fn can_manage_grants(subject: GrantSubject) -> bool {
        matches!(
            subject,
            GrantSubject::System | GrantSubject::Administrator(_)
        )
    }

    /// Returns true when one subject may edit the volume label.
    pub fn can_edit_label(&self, subject: GrantSubject) -> bool {
        match subject {
            GrantSubject::System => self.system_mode.is_some(),
            GrantSubject::Administrator(uid) | GrantSubject::User(uid) => self
                .user_grant(uid)
                .map(|entry| entry.can_edit_label)
                .unwrap_or(false),
        }
    }

    /// Adds or updates one per-user grant.
    pub fn grant_user(
        &mut self,
        actor: GrantSubject,
        uid: u32,
        mode: MountMode,
        can_edit_label: bool,
    ) -> Result<(), GrantError> {
        if !Self::can_manage_grants(actor) {
            return Err(GrantError::NotAuthorized);
        }
        let entry = UserGrant {
            uid,
            mode,
            can_edit_label,
        };
        for slot in &mut self.users {
            if let Some(existing) = slot
                && existing.uid == uid
            {
                *existing = entry;
                return Ok(());
            }
        }
        for slot in &mut self.users {
            if slot.is_none() {
                *slot = Some(entry);
                return Ok(());
            }
        }
        Err(GrantError::TableFull)
    }

    /// Removes one per-user grant; returns true when an entry existed.
    pub fn revoke_user(&mut self, actor: GrantSubject, uid: u32) -> Result<bool, GrantError> {
        if !Self::can_manage_grants(actor) {
            return Err(GrantError::NotAuthorized);
        }
        for slot in &mut self.users {
            let matches = slot.map(|entry| entry.uid == uid).unwrap_or(false);
            if matches {
                *slot = None;
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// Encryption state reported for a volume. Encryption is not implemented yet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EncryptionState {
    /// No encryption header or key slot.
    None,
    /// Encrypted and locked.
    Locked,
    /// Encrypted and unlocked.
    Unlocked,
}

impl EncryptionState {
    /// Protocol encryption-state code mirrored in `nova_syscall::storage`.
    pub const fn protocol_code(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Locked => 1,
            Self::Unlocked => 2,
        }
    }
}

/// Computes volume capabilities from mode and refusal state.
pub fn mount_capabilities(mode: MountMode, refusal: VolumeRefusal) -> u32 {
    let mut capabilities = CAP_READ | CAP_DETAILS | CAP_UNMOUNT;
    if mode.allows_write() && !refusal.blocks_write() {
        capabilities |= CAP_WRITE | CAP_FLUSH;
    }
    capabilities
}

/// Complete mount record for one mounted volume.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MountRecord {
    volume_identity: VolumeIdentity,
    device_id: DeviceIdentity,
    partition_index: u32,
    first_lba: u64,
    block_count: u64,
    fs_type: u32,
    fs_version: u32,
    label: [u8; MAX_VOLUME_LABEL_BYTES],
    label_len: u8,
    mode: MountMode,
    grant: MountGrant,
    encryption: EncryptionState,
    refusal: VolumeRefusal,
    capabilities: u32,
}

impl MountRecord {
    /// Builds a mount record. Long labels are bounded to the fixed buffer.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        volume_identity: VolumeIdentity,
        device_id: DeviceIdentity,
        partition_index: u32,
        first_lba: u64,
        block_count: u64,
        fs_type: u32,
        fs_version: u32,
        label: &[u8],
        mode: MountMode,
        grant: MountGrant,
        encryption: EncryptionState,
        refusal: VolumeRefusal,
    ) -> Self {
        let mut label_bytes = [0u8; MAX_VOLUME_LABEL_BYTES];
        let label_len = label.len().min(MAX_VOLUME_LABEL_BYTES);
        label_bytes[..label_len].copy_from_slice(&label[..label_len]);
        let capabilities = mount_capabilities(mode, refusal);
        Self {
            volume_identity,
            device_id,
            partition_index,
            first_lba,
            block_count,
            fs_type,
            fs_version,
            label: label_bytes,
            label_len: label_len as u8,
            mode,
            grant,
            encryption,
            refusal,
            capabilities,
        }
    }

    /// Returns the stable volume identity.
    pub const fn volume_identity(&self) -> VolumeIdentity {
        self.volume_identity
    }

    /// Returns the stable volume ID.
    pub const fn volume_id(&self) -> VolumeId {
        self.volume_identity.id()
    }

    /// Returns the device identity.
    pub const fn device_id(&self) -> DeviceIdentity {
        self.device_id
    }

    /// Returns the GPT partition index.
    pub const fn partition_index(&self) -> u32 {
        self.partition_index
    }

    /// Returns the first partition LBA.
    pub const fn first_lba(&self) -> u64 {
        self.first_lba
    }

    /// Returns the partition block count.
    pub const fn block_count(&self) -> u64 {
        self.block_count
    }

    /// Returns the protocol filesystem code.
    pub const fn fs_type(&self) -> u32 {
        self.fs_type
    }

    /// Returns the filesystem format version.
    pub const fn fs_version(&self) -> u32 {
        self.fs_version
    }

    /// Returns the stored label bytes.
    pub fn label_bytes(&self) -> &[u8] {
        &self.label[..usize::from(self.label_len)]
    }

    /// Returns the mount mode.
    pub const fn mode(&self) -> MountMode {
        self.mode
    }

    /// Returns the mount grant table.
    pub const fn grant(&self) -> &MountGrant {
        &self.grant
    }

    /// Returns the encryption state.
    pub const fn encryption(&self) -> EncryptionState {
        self.encryption
    }

    /// Returns the write refusal reason.
    pub const fn refusal(&self) -> VolumeRefusal {
        self.refusal
    }

    /// Returns capability bits.
    pub const fn capabilities(&self) -> u32 {
        self.capabilities
    }

    /// Returns true when the volume can be written under its grant.
    pub fn allows_system_write(&self) -> bool {
        self.mode.allows_write() && !self.refusal.blocks_write() && self.grant.allows_system_write()
    }

    /// Adds or replaces one per-user mount grant after role authorization.
    pub fn grant_user(
        &mut self,
        actor: GrantSubject,
        uid: u32,
        mode: MountMode,
        can_edit_label: bool,
    ) -> Result<(), GrantError> {
        self.grant.grant_user(actor, uid, mode, can_edit_label)
    }

    /// Removes one per-user mount grant after role authorization.
    pub fn revoke_user(&mut self, actor: GrantSubject, uid: u32) -> Result<bool, GrantError> {
        self.grant.revoke_user(actor, uid)
    }
}

/// Planned unmount actions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnmountPlan {
    /// Flush the filesystem before dropping the mount.
    pub flush: bool,
    /// Invalidate open handles after a successful flush.
    pub invalidate_handles: bool,
}

/// Host-tested mount lifecycle for safe flush/unmount behavior.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MountLifecycle {
    mode: MountMode,
    mounted: bool,
    open_files: u32,
    open_dirs: u32,
    dirty: bool,
}

impl MountLifecycle {
    /// Creates a mounted lifecycle in the given mode.
    pub const fn mounted(mode: MountMode) -> Self {
        Self {
            mode,
            mounted: true,
            open_files: 0,
            open_dirs: 0,
            dirty: false,
        }
    }

    /// Creates an unmounted lifecycle.
    pub const fn unmounted() -> Self {
        Self {
            mode: MountMode::ReadOnly,
            mounted: false,
            open_files: 0,
            open_dirs: 0,
            dirty: false,
        }
    }

    /// Returns true when a mutation or failed mutation may have left
    /// unflushed changes on this volume.
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Marks the volume dirty before a mutation or after a failed flush.
    pub fn mark_dirty(&mut self) {
        if self.mounted && self.mode.allows_write() {
            self.dirty = true;
        }
    }

    /// Clears the dirty state only after a verified successful flush.
    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    /// Returns true while mounted.
    pub const fn is_mounted(&self) -> bool {
        self.mounted
    }

    /// Returns the current mount mode.
    pub const fn mode(&self) -> MountMode {
        self.mode
    }

    /// Returns open regular-file handles on this volume.
    pub const fn open_files(&self) -> u32 {
        self.open_files
    }

    /// Returns open directory handles on this volume.
    pub const fn open_dirs(&self) -> u32 {
        self.open_dirs
    }

    /// Returns all open handles on this volume.
    pub const fn open_handles(&self) -> u32 {
        self.open_files.saturating_add(self.open_dirs)
    }

    /// Checks whether a new open is allowed.
    pub const fn can_open(&self, requested: MountMode) -> Result<(), StorageErrorClass> {
        if !self.mounted {
            return Err(StorageErrorClass::Unmounted);
        }
        if requested.allows_write() && !self.mode.allows_write() {
            return Err(StorageErrorClass::ReadOnly);
        }
        Ok(())
    }

    /// Records one successful file open.
    pub fn on_open_file(&mut self, writable: bool) -> Result<(), StorageErrorClass> {
        let requested = if writable {
            MountMode::ReadWrite
        } else {
            MountMode::ReadOnly
        };
        self.can_open(requested)?;
        self.open_files = self
            .open_files
            .checked_add(1)
            .ok_or(StorageErrorClass::Busy)?;
        Ok(())
    }

    /// Records one file close. Returns false when no file handle was open.
    pub fn on_close_file(&mut self) -> bool {
        if self.open_files == 0 {
            return false;
        }
        self.open_files -= 1;
        true
    }

    /// Records one successful directory open.
    pub fn on_open_dir(&mut self) -> Result<(), StorageErrorClass> {
        self.can_open(MountMode::ReadOnly)?;
        self.open_dirs = self
            .open_dirs
            .checked_add(1)
            .ok_or(StorageErrorClass::Busy)?;
        Ok(())
    }

    /// Records one directory close. Returns false when none was open.
    pub fn on_close_dir(&mut self) -> bool {
        if self.open_dirs == 0 {
            return false;
        }
        self.open_dirs -= 1;
        true
    }

    /// Plans an unmount. Busy if handles exist and `force` is false.
    ///
    /// `force` only bypasses the open-handle busy check; it is not a dirty-data
    /// discard flag. The caller must flush when [`UnmountPlan::flush`] is true.
    /// If the flush fails, the caller must not call [`Self::complete_unmount`]:
    /// the volume stays mounted with its handles and dirty state intact. A
    /// writable volume is always flushed even when no handle is open.
    pub fn unmount_plan(&self, force: bool) -> Result<UnmountPlan, StorageErrorClass> {
        if !self.mounted {
            return Err(StorageErrorClass::Unmounted);
        }
        if self.open_handles() > 0 && !force {
            return Err(StorageErrorClass::Busy);
        }
        Ok(UnmountPlan {
            flush: self.mode.allows_write(),
            invalidate_handles: self.open_handles() > 0,
        })
    }

    /// Completes a successful unmount and clears handle counts.
    pub fn complete_unmount(&mut self) {
        self.mounted = false;
        self.open_files = 0;
        self.open_dirs = 0;
        self.dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity_input() -> VolumeIdentityInput {
        VolumeIdentityInput {
            partition_unique_guid: [0x11; 16],
            partition_index: 2,
            first_lba: 2048,
            block_count: 65_536,
            fs_type: 3,
            filesystem_serial: 0x1234_5678,
        }
    }

    fn record() -> MountRecord {
        let input = identity_input();
        MountRecord::new(
            VolumeIdentity::derive(input),
            DeviceIdentity::new(*b"nova-ata-primary"),
            input.partition_index,
            input.first_lba,
            input.block_count,
            input.fs_type,
            0,
            b"DATA",
            MountMode::ReadWrite,
            MountGrant::system(MountMode::ReadWrite),
            EncryptionState::None,
            VolumeRefusal::None,
        )
    }

    #[test]
    fn volume_ids_are_stable_and_independent_of_labels() {
        let input = identity_input();
        let first = VolumeIdentity::derive(input);
        let second = VolumeIdentity::derive(input);
        assert_eq!(first.id(), second.id());
        assert_eq!(first.source(), VolumeIdSource::GptUniqueGuid);
        assert_ne!(first.id().bytes(), [0u8; VOLUME_ID_BYTES]);

        // The record label never changes the identity.
        let other_label = MountRecord::new(
            first,
            DeviceIdentity::UNKNOWN,
            input.partition_index,
            input.first_lba,
            input.block_count,
            input.fs_type,
            0,
            b"RENAMED",
            MountMode::ReadOnly,
            MountGrant::none(),
            EncryptionState::None,
            VolumeRefusal::NotGranted,
        );
        assert_eq!(other_label.volume_id(), first.id());

        let mut changed = input;
        changed.partition_index = 3;
        assert_ne!(VolumeIdentity::derive(changed).id(), first.id());
        let mut changed = input;
        changed.first_lba += 1;
        assert_ne!(VolumeIdentity::derive(changed).id(), first.id());
        let mut changed = input;
        changed.block_count += 1;
        assert_ne!(VolumeIdentity::derive(changed).id(), first.id());
        let mut changed = input;
        changed.fs_type = 4;
        assert_ne!(VolumeIdentity::derive(changed).id(), first.id());
        let mut changed = input;
        changed.filesystem_serial ^= 1;
        assert_ne!(VolumeIdentity::derive(changed).id(), first.id());
        let mut changed = input;
        changed.partition_unique_guid = [0x22; 16];
        assert_ne!(VolumeIdentity::derive(changed).id(), first.id());

        let mut fallback = input;
        fallback.partition_unique_guid = [0; 16];
        let derived = VolumeIdentity::derive(fallback);
        assert_eq!(derived.source(), VolumeIdSource::GeometryDerived);
        assert_eq!(derived.id(), VolumeIdentity::derive(fallback).id());
        assert_ne!(derived.id().bytes(), [0u8; VOLUME_ID_BYTES]);
        fallback.first_lba += 1;
        assert_ne!(VolumeIdentity::derive(fallback).id(), derived.id());
    }

    #[test]
    fn identity_audit_covers_reboot_duplicates_clones_malformed_and_collisions() {
        let base = identity_input();
        let steady = VolumeIdentity::derive(base);
        // Reboot stability: deterministic inputs give the same ID every time.
        for _ in 0..8 {
            assert_eq!(VolumeIdentity::derive(base).id(), steady.id());
        }

        // Duplicate partition identifiers: identical GPT unique GUIDs on two
        // entries stay distinct because entry index and geometry are mixed in.
        let mut duplicate = base;
        duplicate.partition_index = base.partition_index + 1;
        assert_ne!(VolumeIdentity::derive(duplicate).id(), steady.id());
        let mut duplicate_lba = base;
        duplicate_lba.first_lba += 8192;
        duplicate_lba.partition_index = base.partition_index + 1;
        assert_ne!(VolumeIdentity::derive(duplicate_lba).id(), steady.id());
        assert_ne!(
            VolumeIdentity::derive(duplicate).id(),
            VolumeIdentity::derive(duplicate_lba).id()
        );

        // Cloned disk images derive the same ID on purpose: the ID identifies
        // a volume lineage, independent of the physical device it is attached
        // to. Labels are not inputs either.
        assert_eq!(
            VolumeIdentity::derive(base).id().bytes(),
            steady.id().bytes()
        );

        // Malformed/absent identifiers: an all-zero GPT GUID uses the
        // geometry-derived path and stays non-zero and deterministic. An
        // all-0xFF GUID is opaque nonzero data, not a synonym for absent.
        let mut zero = base;
        zero.partition_unique_guid = [0; 16];
        let zero_id = VolumeIdentity::derive(zero);
        assert_eq!(zero_id.source(), VolumeIdSource::GeometryDerived);
        assert_ne!(zero_id.id().bytes(), [0; 16]);
        assert_eq!(zero_id.id(), VolumeIdentity::derive(zero).id());
        let mut filler = base;
        filler.partition_unique_guid = [0xff; 16];
        let filler_id = VolumeIdentity::derive(filler);
        assert_eq!(filler_id.source(), VolumeIdSource::GptUniqueGuid);
        assert_ne!(filler_id.id(), zero_id.id());
        assert_ne!(filler_id.id(), steady.id());
        let mut partial = base;
        partial.partition_unique_guid = [0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(
            VolumeIdentity::derive(partial).source(),
            VolumeIdSource::GptUniqueGuid
        );
        assert_ne!(VolumeIdentity::derive(partial).id(), zero_id.id());

        // Collision handling within one device: the first mount keeps its ID;
        // a duplicate is rejected and the registry is unchanged.
        let mut registry: VolumeIdRegistry<4> = VolumeIdRegistry::new();
        assert!(registry.is_empty());
        registry.insert(steady.id()).unwrap();
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.insert(steady.id()), Err(DUPLICATE_VOLUME_ID));
        assert_eq!(registry.len(), 1);
        registry
            .insert(VolumeIdentity::derive(duplicate).id())
            .unwrap();
        assert_eq!(registry.len(), 2);
        registry.clear();
        assert!(registry.is_empty());
        let small: VolumeIdRegistry<1> = VolumeIdRegistry::new();
        let mut small = small;
        small.insert(steady.id()).unwrap();
        assert_eq!(
            small.insert(VolumeIdentity::derive(duplicate).id()),
            Err("volume id registry full")
        );
        assert_eq!(small.len(), 1);
    }

    #[test]
    fn mount_modes_and_capabilities_reflect_read_only_denials() {
        assert!(!MountMode::ReadOnly.allows_write());
        assert!(MountMode::ReadWrite.allows_write());
        assert_eq!(MountMode::ReadOnly.protocol_code(), 1);
        assert_eq!(MountMode::ReadWrite.protocol_code(), 2);

        let readonly_caps =
            mount_capabilities(MountMode::ReadOnly, VolumeRefusal::WriteUnsupported);
        assert_ne!(readonly_caps & CAP_READ, 0);
        assert_eq!(readonly_caps & CAP_WRITE, 0);
        assert_eq!(readonly_caps & CAP_FLUSH, 0);
        assert_ne!(readonly_caps & CAP_UNMOUNT, 0);

        let rw_caps = mount_capabilities(MountMode::ReadWrite, VolumeRefusal::None);
        assert_ne!(rw_caps & CAP_READ, 0);
        assert_ne!(rw_caps & CAP_WRITE, 0);
        assert_ne!(rw_caps & CAP_FLUSH, 0);

        let refused_caps = mount_capabilities(MountMode::ReadWrite, VolumeRefusal::Dirty);
        assert_eq!(refused_caps & CAP_WRITE, 0);
        assert_eq!(refused_caps & CAP_FLUSH, 0);
    }

    #[test]
    fn refusals_block_writes_and_map_to_stable_classes() {
        assert!(!VolumeRefusal::None.blocks_write());
        assert_eq!(VolumeRefusal::None.error_class(), None);
        for refusal in [
            VolumeRefusal::WriteUnsupported,
            VolumeRefusal::Dirty,
            VolumeRefusal::Hibernated,
            VolumeRefusal::FastStartup,
            VolumeRefusal::PendingLogReplay,
            VolumeRefusal::UnsupportedFeature,
            VolumeRefusal::ReadOnlyMedia,
            VolumeRefusal::Damaged,
            VolumeRefusal::UnsupportedFormat,
            VolumeRefusal::Unrecognized,
            VolumeRefusal::NotGranted,
            VolumeRefusal::Busy,
            VolumeRefusal::Unmounted,
            VolumeRefusal::MountFailed,
            VolumeRefusal::DuplicateId,
            VolumeRefusal::SlotLimit,
        ] {
            assert!(refusal.blocks_write());
            assert!(refusal.error_class().is_some());
            assert!(!refusal.description().is_empty());
        }
        assert_eq!(
            VolumeRefusal::Dirty.error_class(),
            Some(StorageErrorClass::Dirty)
        );
        assert_eq!(
            VolumeRefusal::Hibernated.error_class(),
            Some(StorageErrorClass::Hibernated)
        );
        assert_eq!(
            VolumeRefusal::FastStartup.error_class(),
            Some(StorageErrorClass::Hibernated)
        );
        assert_eq!(
            VolumeRefusal::PendingLogReplay.error_class(),
            Some(StorageErrorClass::Dirty)
        );
        assert_eq!(
            VolumeRefusal::Damaged.error_class(),
            Some(StorageErrorClass::Corrupt)
        );
        assert_eq!(
            VolumeRefusal::NotGranted.error_class(),
            Some(StorageErrorClass::Permission)
        );
        assert_eq!(VolumeRefusal::Dirty.code(), 2);
        assert_eq!(VolumeRefusal::Unmounted.code(), 13);
        assert_eq!(VolumeRefusal::MountFailed.code(), 14);
        assert_eq!(VolumeRefusal::DuplicateId.code(), 15);
        assert_eq!(VolumeRefusal::SlotLimit.code(), 16);
        assert_eq!(
            VolumeRefusal::MountFailed.error_class(),
            Some(StorageErrorClass::Corrupt)
        );
        for class in [
            StorageErrorClass::NotSupported,
            StorageErrorClass::ReadOnly,
            StorageErrorClass::Dirty,
            StorageErrorClass::Hibernated,
            StorageErrorClass::Permission,
            StorageErrorClass::Full,
            StorageErrorClass::Corrupt,
            StorageErrorClass::Io,
            StorageErrorClass::Busy,
            StorageErrorClass::Timeout,
            StorageErrorClass::Cancelled,
            StorageErrorClass::NotFound,
            StorageErrorClass::Invalid,
            StorageErrorClass::Unmounted,
        ] {
            assert!(!class.description().is_empty());
        }
    }

    #[test]
    fn mount_grants_enforce_per_user_access_and_admin_management() {
        let system_only = MountGrant::system(MountMode::ReadWrite);
        assert!(system_only.allows_system_write());
        assert_eq!(
            system_only.allows(GrantSubject::User(1000), MountMode::ReadOnly),
            Err(StorageErrorClass::Permission)
        );
        assert_eq!(
            system_only.allows(GrantSubject::User(0), MountMode::ReadOnly),
            Err(StorageErrorClass::Permission)
        );
        assert_eq!(
            system_only.allows(GrantSubject::Administrator(1000), MountMode::ReadOnly),
            Err(StorageErrorClass::Permission)
        );
        assert!(!system_only.can_edit_label(GrantSubject::User(1000)));
        assert!(system_only.can_edit_label(GrantSubject::System));

        let none = MountGrant::none();
        assert!(!none.allows_system_write());
        assert_eq!(none.maximum_mode(), None);
        assert_eq!(
            none.allows(GrantSubject::System, MountMode::ReadOnly),
            Err(StorageErrorClass::Permission)
        );

        let mut grants = MountGrant::system(MountMode::ReadOnly);
        assert_eq!(
            grants.grant_user(GrantSubject::User(1000), 2000, MountMode::ReadWrite, true),
            Err(GrantError::NotAuthorized)
        );
        assert_eq!(
            grants.revoke_user(GrantSubject::User(1000), 2000),
            Err(GrantError::NotAuthorized)
        );

        grants
            .grant_user(
                GrantSubject::Administrator(900),
                1000,
                MountMode::ReadOnly,
                false,
            )
            .unwrap();
        grants
            .grant_user(GrantSubject::System, 2000, MountMode::ReadWrite, true)
            .unwrap();
        assert_eq!(grants.user_count(), 2);
        assert_eq!(
            grants.allows(GrantSubject::User(1000), MountMode::ReadOnly),
            Ok(())
        );
        assert_eq!(
            grants.allows(GrantSubject::User(1000), MountMode::ReadWrite),
            Err(StorageErrorClass::ReadOnly)
        );
        assert_eq!(
            grants.allows(GrantSubject::User(2000), MountMode::ReadWrite),
            Ok(())
        );
        assert!(grants.can_edit_label(GrantSubject::User(2000)));
        assert!(!grants.can_edit_label(GrantSubject::User(1000)));
        assert_eq!(
            grants.allows(GrantSubject::System, MountMode::ReadOnly),
            Ok(())
        );
        assert_eq!(
            grants.allows(GrantSubject::System, MountMode::ReadWrite),
            Err(StorageErrorClass::ReadOnly)
        );
        assert_eq!(grants.maximum_mode(), Some(MountMode::ReadWrite));
        assert_eq!(grants.system_mode(), Some(MountMode::ReadOnly));

        // Updating an existing entry does not consume another slot.
        grants
            .grant_user(GrantSubject::System, 1000, MountMode::ReadWrite, false)
            .unwrap();
        assert_eq!(grants.user_count(), 2);
        assert_eq!(
            grants.allows(GrantSubject::User(1000), MountMode::ReadWrite),
            Ok(())
        );

        // Free the original user slot before filling the table; updating the
        // existing 2000 entry stays in place.
        assert_eq!(
            grants.revoke_user(GrantSubject::Administrator(900), 9999),
            Ok(false)
        );
        assert_eq!(
            grants.revoke_user(GrantSubject::Administrator(900), 1000),
            Ok(true)
        );
        assert_eq!(grants.user_count(), 1);
        assert!(!grants.revoke_user(GrantSubject::System, 1000).unwrap());

        for uid in 1..=(MAX_GRANT_USERS as u32 - 1) {
            grants
                .grant_user(GrantSubject::System, uid, MountMode::ReadOnly, false)
                .unwrap();
        }
        assert_eq!(grants.user_count(), MAX_GRANT_USERS);
        assert_eq!(
            grants.grant_user(GrantSubject::System, 999, MountMode::ReadOnly, false),
            Err(GrantError::TableFull)
        );
        // Updating an existing entry still succeeds when the table is full.
        grants
            .grant_user(GrantSubject::System, 5, MountMode::ReadWrite, true)
            .unwrap();
        assert_eq!(
            grants.allows(GrantSubject::User(5), MountMode::ReadWrite),
            Ok(())
        );
    }

    #[test]
    fn mount_record_exposes_identity_mode_grant_and_refusal() {
        let value = record();
        assert_eq!(value.volume_id(), value.volume_identity().id());
        assert_eq!(
            value.volume_identity().source(),
            VolumeIdSource::GptUniqueGuid
        );
        assert!(value.device_id().is_known());
        assert_eq!(value.device_id().bytes(), *b"nova-ata-primary");
        assert_eq!(value.partition_index(), 2);
        assert_eq!(value.first_lba(), 2048);
        assert_eq!(value.block_count(), 65_536);
        assert_eq!(value.fs_type(), 3);
        assert_eq!(value.fs_version(), 0);
        assert_eq!(value.label_bytes(), b"DATA");
        assert_eq!(value.mode(), MountMode::ReadWrite);
        assert_eq!(value.encryption(), EncryptionState::None);
        assert_eq!(value.refusal(), VolumeRefusal::None);
        assert_eq!(value.grant().maximum_mode(), Some(MountMode::ReadWrite));
        assert!(value.allows_system_write());
        assert_ne!(value.capabilities() & CAP_READ, 0);
        assert_ne!(value.capabilities() & CAP_WRITE, 0);
        assert_ne!(value.capabilities() & CAP_FLUSH, 0);
        assert_ne!(value.capabilities() & CAP_UNMOUNT, 0);
        assert_eq!(value.capabilities() & CAP_FORMAT, 0);

        let readonly = MountRecord::new(
            value.volume_identity(),
            DeviceIdentity::UNKNOWN,
            2,
            2048,
            65_536,
            1,
            0,
            b"data-volume-with-a-label-longer-than-36-bytes",
            MountMode::ReadOnly,
            MountGrant::system(MountMode::ReadOnly),
            EncryptionState::None,
            VolumeRefusal::WriteUnsupported,
        );
        assert_eq!(readonly.mode(), MountMode::ReadOnly);
        assert_eq!(readonly.refusal(), VolumeRefusal::WriteUnsupported);
        assert!(!readonly.allows_system_write());
        assert_eq!(readonly.capabilities() & CAP_WRITE, 0);
        assert_eq!(readonly.label_bytes().len(), MAX_VOLUME_LABEL_BYTES);
        assert!(!DeviceIdentity::UNKNOWN.is_known());
        assert_eq!(EncryptionState::None.protocol_code(), 0);
        assert_eq!(EncryptionState::Locked.protocol_code(), 1);
        assert_eq!(EncryptionState::Unlocked.protocol_code(), 2);
    }

    #[test]
    fn unmount_and_flush_lifecycle_is_safe() {
        let mut lifecycle = MountLifecycle::mounted(MountMode::ReadWrite);
        assert!(lifecycle.is_mounted());
        assert_eq!(lifecycle.mode(), MountMode::ReadWrite);
        assert_eq!(lifecycle.open_handles(), 0);
        assert_eq!(
            lifecycle.unmount_plan(false),
            Ok(UnmountPlan {
                flush: true,
                invalidate_handles: false
            })
        );

        lifecycle.on_open_file(false).unwrap();
        lifecycle.on_open_dir().unwrap();
        assert_eq!(lifecycle.open_files(), 1);
        assert_eq!(lifecycle.open_dirs(), 1);
        assert_eq!(lifecycle.open_handles(), 2);
        assert_eq!(lifecycle.unmount_plan(false), Err(StorageErrorClass::Busy));
        let force_plan = lifecycle.unmount_plan(true).unwrap();
        assert!(force_plan.flush);
        assert!(force_plan.invalidate_handles);

        // A failed flush leaves the volume mounted with its handles intact.
        assert!(lifecycle.is_mounted());
        assert_eq!(lifecycle.open_handles(), 2);

        // A successful unmount invalidates handles and rejects new opens.
        lifecycle.complete_unmount();
        assert!(!lifecycle.is_mounted());
        assert_eq!(lifecycle.open_handles(), 0);
        assert_eq!(
            lifecycle.can_open(MountMode::ReadOnly),
            Err(StorageErrorClass::Unmounted)
        );
        assert_eq!(
            lifecycle.on_open_file(false),
            Err(StorageErrorClass::Unmounted)
        );
        assert_eq!(lifecycle.on_open_dir(), Err(StorageErrorClass::Unmounted));
        assert_eq!(
            lifecycle.unmount_plan(false),
            Err(StorageErrorClass::Unmounted)
        );
        assert_eq!(
            lifecycle.unmount_plan(true),
            Err(StorageErrorClass::Unmounted)
        );
        assert!(!lifecycle.is_dirty());
        assert!(!lifecycle.on_close_file());
        assert!(!lifecycle.on_close_dir());

        let mut readonly = MountLifecycle::mounted(MountMode::ReadOnly);
        assert_eq!(
            readonly.on_open_file(true),
            Err(StorageErrorClass::ReadOnly)
        );
        assert!(readonly.on_open_dir().is_ok());
        assert!(matches!(
            readonly.unmount_plan(false),
            Err(StorageErrorClass::Busy)
        ));
        let forced_plan = readonly.unmount_plan(true).unwrap();
        assert!(!forced_plan.flush);
        assert!(forced_plan.invalidate_handles);
        assert!(readonly.on_close_dir());
        let idle_plan = readonly.unmount_plan(false).unwrap();
        assert!(!idle_plan.flush);
        assert!(!idle_plan.invalidate_handles);

        let unmounted = MountLifecycle::unmounted();
        assert!(!unmounted.is_mounted());
        assert_eq!(
            unmounted.can_open(MountMode::ReadOnly),
            Err(StorageErrorClass::Unmounted)
        );

        // Dirty tracking: mark_dirty is preserved across failed unmount
        // planning checks and is cleared only by flush success or unmount.
        let mut dirty = MountLifecycle::mounted(MountMode::ReadWrite);
        assert!(!dirty.is_dirty());
        dirty.mark_dirty();
        assert!(dirty.is_dirty());
        assert!(dirty.unmount_plan(true).unwrap().flush);
        assert!(dirty.is_dirty());
        dirty.on_open_file(true).unwrap();
        assert_eq!(dirty.unmount_plan(false), Err(StorageErrorClass::Busy));
        assert!(dirty.is_dirty());
        dirty.mark_clean();
        assert!(!dirty.is_dirty());
        dirty.mark_dirty();
        dirty.complete_unmount();
        assert!(!dirty.is_dirty());
        let mut readonly_dirty = MountLifecycle::mounted(MountMode::ReadOnly);
        readonly_dirty.mark_dirty();
        assert!(!readonly_dirty.is_dirty());
    }
}
