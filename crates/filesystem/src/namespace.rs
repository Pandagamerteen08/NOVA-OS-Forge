//! Unified NOVA namespace, volume identity/alias and temporary quota policy.
//!
//! The namespace has fixed roots `/system`, `/users/<name>`, `/apps`,
//! `/settings`, `/temp` and `/volumes/<label>`. Volume aliases such as `N:` are
//! bound to a stable 16-byte volume identifier, never derived from hardware
//! probe order. Duplicate labels receive a deterministic numeric suffix based
//! on volume ID order. Removable media are mounted only on user action or
//! offered read-only; they are never executed automatically.

use core::str;

/// Fixed system root.
pub const SYSTEM_ROOT: &str = "/system";
/// User home root prefix.
pub const USERS_ROOT: &str = "/users";
/// Application root.
pub const APPS_ROOT: &str = "/apps";
/// Settings root.
pub const SETTINGS_ROOT: &str = "/settings";
/// Temporary storage root.
pub const TEMP_ROOT: &str = "/temp";
/// Volume mount root.
pub const VOLUMES_ROOT: &str = "/volumes";

/// Standard folders created in every user home.
pub const STANDARD_USER_FOLDERS: [&str; 8] = [
    "Documents",
    "Downloads",
    "Pictures",
    "Music",
    "Videos",
    "Desktop",
    "Projects",
    "Shared",
];

const MAX_NAMESPACE_BYTES: usize = 240;
const MAX_NAMESPACE_COMPONENTS: usize = 12;
const MAX_USER_NAME_BYTES: usize = 32;
const MAX_VOLUME_LABEL_BYTES: usize = 32;
const MAX_VOLUMES: usize = 16;

/// Namespace validation error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NamespaceError {
    /// Path syntax is invalid.
    InvalidPath,
    /// Top-level root is not part of the NOVA namespace.
    UnknownRoot,
    /// User name is invalid.
    InvalidUser,
    /// Volume label is invalid.
    InvalidLabel,
    /// Volume operations error.
    Volume(VolumeError),
}

/// Volume registry error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VolumeError {
    /// All fixed registry slots are used.
    RegistryFull,
    /// No volume has this identifier.
    NotFound,
    /// A volume with this identifier is already registered.
    DuplicateId,
    /// Label is invalid.
    InvalidLabel,
    /// Alias letter must be `A`..=`Z`.
    InvalidAlias,
    /// Alias is already bound to another volume.
    AliasInUse,
    /// Output buffer is too small.
    BufferTooSmall,
    /// A digit or suffix would overflow.
    CounterOverflow,
}

/// Top-level namespace area.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NamespaceArea {
    /// The namespace root `/`.
    Root,
    /// System files.
    System,
    /// Per-user home subtree.
    User,
    /// Application files.
    Apps,
    /// Settings.
    Settings,
    /// Temporary files.
    Temp,
    /// Mounted volume subtree.
    Volumes,
}

/// Stable volume identity bound to aliases and mount paths.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct VolumeId(pub [u8; 16]);

impl VolumeId {
    /// Builds a stable identifier from 16 bytes.
    pub const fn new(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Returns the raw identifier bytes.
    pub const fn bytes(&self) -> [u8; 16] {
        self.0
    }
}

/// Removable-media action. Auto-execution is never an action.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemovableAction {
    /// Wait for explicit user mount request.
    MountOnRequest,
    /// Offer a read-only mount to the user.
    OfferReadOnlyMount,
    /// Take no action.
    Ignore,
}

/// Policy for a newly attached removable device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemovablePolicy {
    /// Mount only when the user asks.
    MountOnUserAction,
    /// Offer the user a read-only mount; still never auto-execute files.
    OfferReadOnlyAutoMount,
    /// Ignore the device.
    Ignore,
}

/// Maps a removable policy to an action. There is no auto-execution action.
pub const fn removable_action(policy: RemovablePolicy) -> RemovableAction {
    match policy {
        RemovablePolicy::MountOnUserAction => RemovableAction::MountOnRequest,
        RemovablePolicy::OfferReadOnlyAutoMount => RemovableAction::OfferReadOnlyMount,
        RemovablePolicy::Ignore => RemovableAction::Ignore,
    }
}

fn validate_component(component: &str) -> Result<(), NamespaceError> {
    if component.is_empty() || component == "." || component == ".." {
        return Err(NamespaceError::InvalidPath);
    }
    let bytes = component.as_bytes();
    if bytes.len() > 63 {
        return Err(NamespaceError::InvalidPath);
    }
    for &byte in bytes {
        if byte == 0 || byte == b'/' || byte < 0x20 || byte == 0x7f {
            return Err(NamespaceError::InvalidPath);
        }
    }
    Ok(())
}

fn split_path<'a>(
    path: &'a str,
    parts: &mut [&'a str; MAX_NAMESPACE_COMPONENTS],
) -> Result<usize, NamespaceError> {
    if path.is_empty() || path.len() > MAX_NAMESPACE_BYTES || !path.starts_with('/') {
        return Err(NamespaceError::InvalidPath);
    }
    if path.contains('\0') {
        return Err(NamespaceError::InvalidPath);
    }
    if path == "/" {
        return Ok(0);
    }
    if path.ends_with('/') {
        return Err(NamespaceError::InvalidPath);
    }
    let mut count = 0usize;
    for component in path[1..].split('/') {
        validate_component(component)?;
        if count >= MAX_NAMESPACE_COMPONENTS {
            return Err(NamespaceError::InvalidPath);
        }
        parts[count] = component;
        count += 1;
    }
    Ok(count)
}

/// Validates a local user name for `/users/<name>`.
pub fn validate_user_name(name: &str) -> Result<(), NamespaceError> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_USER_NAME_BYTES {
        return Err(NamespaceError::InvalidUser);
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return Err(NamespaceError::InvalidUser);
    }
    for &byte in bytes {
        if !(byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-') {
            return Err(NamespaceError::InvalidUser);
        }
    }
    Ok(())
}

/// Validates a volume label: 1..=32 ASCII letters, digits, `_` or `-`.
pub fn validate_volume_label(label: &str) -> Result<(), VolumeError> {
    let bytes = label.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_VOLUME_LABEL_BYTES {
        return Err(VolumeError::InvalidLabel);
    }
    for &byte in bytes {
        if !(byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-') {
            return Err(VolumeError::InvalidLabel);
        }
    }
    Ok(())
}

/// Classifies a path in the unified NOVA namespace.
pub fn classify_path(path: &str) -> Result<NamespaceArea, NamespaceError> {
    let mut parts = [""; MAX_NAMESPACE_COMPONENTS];
    let count = split_path(path, &mut parts)?;
    if count == 0 {
        return Ok(NamespaceArea::Root);
    }
    let area = match parts[0] {
        "system" => NamespaceArea::System,
        "apps" => NamespaceArea::Apps,
        "settings" => NamespaceArea::Settings,
        "temp" => NamespaceArea::Temp,
        "users" => {
            if count < 2 {
                return Err(NamespaceError::InvalidUser);
            }
            validate_user_name(parts[1])?;
            NamespaceArea::User
        }
        "volumes" => {
            if count < 2 {
                return Err(NamespaceError::InvalidLabel);
            }
            validate_volume_label(parts[1]).map_err(NamespaceError::Volume)?;
            NamespaceArea::Volumes
        }
        _ => return Err(NamespaceError::UnknownRoot),
    };
    Ok(area)
}

/// Returns true when a folder name is one of the standard user folders.
pub fn is_standard_user_folder(name: &str) -> bool {
    STANDARD_USER_FOLDERS.contains(&name)
}

/// Builds `/users/<name>` into `out` and returns its length.
pub fn user_home_path(name: &str, out: &mut [u8]) -> Result<usize, NamespaceError> {
    validate_user_name(name)?;
    let required = USERS_ROOT.len() + 1 + name.len();
    if out.len() < required {
        return Err(NamespaceError::InvalidPath);
    }
    out[..USERS_ROOT.len()].copy_from_slice(USERS_ROOT.as_bytes());
    out[USERS_ROOT.len()] = b'/';
    out[USERS_ROOT.len() + 1..required].copy_from_slice(name.as_bytes());
    Ok(required)
}

#[derive(Clone, Copy)]
struct VolumeEntry {
    id: VolumeId,
    label: [u8; MAX_VOLUME_LABEL_BYTES],
    label_len: u8,
    alias: Option<u8>,
}

impl VolumeEntry {
    fn label_str(&self) -> &str {
        str::from_utf8(&self.label[..usize::from(self.label_len)]).unwrap_or("")
    }

    fn label_is(&self, label: &str) -> bool {
        self.label_str() == label
    }
}

/// Fixed-capacity volume registry with stable IDs, editable labels and aliases.
pub struct VolumeRegistry {
    entries: [Option<VolumeEntry>; MAX_VOLUMES],
}

impl VolumeRegistry {
    /// Creates an empty registry.
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_VOLUMES],
        }
    }

    fn find_index(&self, id: VolumeId) -> Option<usize> {
        self.entries
            .iter()
            .position(|slot| matches!(slot, Some(entry) if entry.id == id))
    }

    /// Registers a volume with a validated initial label. No alias is assigned
    /// automatically from probe order.
    pub fn register(&mut self, id: VolumeId, label: &str) -> Result<(), VolumeError> {
        validate_volume_label(label)?;
        if self.find_index(id).is_some() {
            return Err(VolumeError::DuplicateId);
        }
        let mut free = None;
        for (index, slot) in self.entries.iter().enumerate() {
            if slot.is_none() {
                free = Some(index);
                break;
            }
        }
        let Some(index) = free else {
            return Err(VolumeError::RegistryFull);
        };
        let mut label_bytes = [0u8; MAX_VOLUME_LABEL_BYTES];
        let bytes = label.as_bytes();
        label_bytes[..bytes.len()].copy_from_slice(bytes);
        self.entries[index] = Some(VolumeEntry {
            id,
            label: label_bytes,
            label_len: bytes.len() as u8,
            alias: None,
        });
        Ok(())
    }

    /// Changes a volume label while keeping its ID and alias binding.
    pub fn set_label(&mut self, id: VolumeId, label: &str) -> Result<(), VolumeError> {
        validate_volume_label(label)?;
        let index = self.find_index(id).ok_or(VolumeError::NotFound)?;
        let Some(entry) = self.entries[index].as_mut() else {
            return Err(VolumeError::NotFound);
        };
        let mut label_bytes = [0u8; MAX_VOLUME_LABEL_BYTES];
        let bytes = label.as_bytes();
        label_bytes[..bytes.len()].copy_from_slice(bytes);
        entry.label = label_bytes;
        entry.label_len = bytes.len() as u8;
        Ok(())
    }

    /// Binds an alias letter (`A`..=`Z`) to a volume ID.
    pub fn bind_alias(&mut self, id: VolumeId, letter: u8) -> Result<(), VolumeError> {
        let letter = letter.to_ascii_uppercase();
        if !letter.is_ascii_uppercase() {
            return Err(VolumeError::InvalidAlias);
        }
        let index = self.find_index(id).ok_or(VolumeError::NotFound)?;
        for (other_index, slot) in self.entries.iter().enumerate() {
            if other_index != index
                && let Some(entry) = slot
                && entry.alias == Some(letter)
            {
                return Err(VolumeError::AliasInUse);
            }
        }
        if let Some(entry) = self.entries[index].as_mut() {
            entry.alias = Some(letter);
        }
        Ok(())
    }

    /// Resolves an alias letter to its stable volume ID.
    pub fn resolve_alias(&self, letter: u8) -> Option<VolumeId> {
        let letter = letter.to_ascii_uppercase();
        for entry in self.entries.iter().flatten() {
            if entry.alias == Some(letter) {
                return Some(entry.id);
            }
        }
        None
    }

    /// Returns the label of one volume.
    pub fn label(&self, id: VolumeId) -> Option<&str> {
        self.find_index(id)
            .and_then(|index| self.entries[index].as_ref())
            .map(VolumeEntry::label_str)
    }

    /// Returns the alias bound to one volume.
    pub fn alias(&self, id: VolumeId) -> Option<u8> {
        self.find_index(id)
            .and_then(|index| self.entries[index].as_ref())
            .and_then(|entry| entry.alias)
    }

    /// Writes the canonical mount path `/volumes/<label>[-n]` into `out`.
    /// Duplicate labels are disambiguated by stable volume ID order, so the
    /// result does not depend on registration order.
    pub fn mount_path(&self, id: VolumeId, out: &mut [u8]) -> Result<usize, VolumeError> {
        let index = self.find_index(id).ok_or(VolumeError::NotFound)?;
        let Some(entry) = self.entries[index].as_ref() else {
            return Err(VolumeError::NotFound);
        };
        let mut suffix_rank = 0u32;
        for (other_index, slot) in self.entries.iter().enumerate() {
            if other_index == index {
                continue;
            }
            if let Some(other) = slot
                && other.label_is(entry.label_str())
                && other.id < entry.id
            {
                suffix_rank = suffix_rank
                    .checked_add(1)
                    .ok_or(VolumeError::CounterOverflow)?;
            }
        }
        let base = VOLUMES_ROOT.len() + 1 + usize::from(entry.label_len);
        let suffix = if suffix_rank == 0 {
            0
        } else {
            let mut digits = 0usize;
            let mut value = suffix_rank + 1;
            loop {
                digits += 1;
                value /= 10;
                if value == 0 {
                    break;
                }
            }
            1 + digits
        };
        let required = base + suffix;
        if out.len() < required {
            return Err(VolumeError::BufferTooSmall);
        }
        out[..VOLUMES_ROOT.len()].copy_from_slice(VOLUMES_ROOT.as_bytes());
        out[VOLUMES_ROOT.len()] = b'/';
        let start = VOLUMES_ROOT.len() + 1;
        out[start..start + usize::from(entry.label_len)]
            .copy_from_slice(&entry.label[..usize::from(entry.label_len)]);
        if suffix_rank != 0 {
            out[base] = b'-';
            let mut value = suffix_rank + 1;
            let mut cursor = required;
            while value > 0 {
                cursor -= 1;
                out[cursor] = b'0' + (value % 10) as u8;
                value /= 10;
            }
        }
        Ok(required)
    }
}

impl Default for VolumeRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// Temporary quota failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QuotaError {
    /// The charge would exceed the limit.
    Exceeded,
    /// Arithmetic overflow or unknown user.
    Overflow,
}

/// Accounting for one temporary-storage quota.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TempQuota {
    limit_bytes: u64,
    used_bytes: u64,
}

impl TempQuota {
    /// Creates a quota with a byte limit and zero usage.
    pub const fn new(limit_bytes: u64) -> Self {
        Self {
            limit_bytes,
            used_bytes: 0,
        }
    }

    /// Returns the configured limit.
    pub const fn limit(&self) -> u64 {
        self.limit_bytes
    }

    /// Returns current usage.
    pub const fn used(&self) -> u64 {
        self.used_bytes
    }

    /// Returns remaining bytes.
    pub const fn remaining(&self) -> u64 {
        self.limit_bytes.saturating_sub(self.used_bytes)
    }

    /// Changes the limit; usage is preserved.
    pub fn set_limit(&mut self, limit_bytes: u64) {
        self.limit_bytes = limit_bytes;
    }

    /// Charges bytes if they fit.
    pub fn charge(&mut self, bytes: u64) -> Result<(), QuotaError> {
        let next = self
            .used_bytes
            .checked_add(bytes)
            .ok_or(QuotaError::Overflow)?;
        if next > self.limit_bytes {
            return Err(QuotaError::Exceeded);
        }
        self.used_bytes = next;
        Ok(())
    }

    /// Releases bytes.
    pub fn release(&mut self, bytes: u64) -> Result<(), QuotaError> {
        if bytes > self.used_bytes {
            return Err(QuotaError::Overflow);
        }
        self.used_bytes -= bytes;
        Ok(())
    }

    /// Clears usage at logout or session end.
    pub fn reset(&mut self) {
        self.used_bytes = 0;
    }
}

#[derive(Clone, Copy)]
struct UserQuota {
    uid: u32,
    quota: TempQuota,
}

/// Fixed-capacity per-user temporary quota registry.
pub struct TempQuotaRegistry {
    entries: [Option<UserQuota>; 8],
}

impl TempQuotaRegistry {
    /// Creates an empty quota registry.
    pub const fn new() -> Self {
        Self { entries: [None; 8] }
    }

    fn find_index(&self, uid: u32) -> Option<usize> {
        self.entries
            .iter()
            .position(|slot| matches!(slot, Some(entry) if entry.uid == uid))
    }

    /// Sets a user's quota limit, creating the entry when missing.
    pub fn set_limit(&mut self, uid: u32, limit_bytes: u64) -> Result<(), QuotaError> {
        if let Some(index) = self.find_index(uid)
            && let Some(entry) = self.entries[index].as_mut()
        {
            entry.quota.set_limit(limit_bytes);
            return Ok(());
        }
        for slot in &mut self.entries {
            if slot.is_none() {
                *slot = Some(UserQuota {
                    uid,
                    quota: TempQuota::new(limit_bytes),
                });
                return Ok(());
            }
        }
        Err(QuotaError::Overflow)
    }

    /// Charges temporary bytes to one user.
    pub fn charge(&mut self, uid: u32, bytes: u64) -> Result<(), QuotaError> {
        let index = self.find_index(uid).ok_or(QuotaError::Overflow)?;
        match self.entries[index].as_mut() {
            Some(entry) => entry.quota.charge(bytes),
            None => Err(QuotaError::Overflow),
        }
    }

    /// Releases temporary bytes for one user.
    pub fn release(&mut self, uid: u32, bytes: u64) -> Result<(), QuotaError> {
        let index = self.find_index(uid).ok_or(QuotaError::Overflow)?;
        match self.entries[index].as_mut() {
            Some(entry) => entry.quota.release(bytes),
            None => Err(QuotaError::Overflow),
        }
    }

    /// Returns usage for one user.
    pub fn used(&self, uid: u32) -> Option<u64> {
        self.find_index(uid)
            .and_then(|index| self.entries[index])
            .map(|entry| entry.quota.used())
    }

    /// Clears usage for one user.
    pub fn reset(&mut self, uid: u32) {
        if let Some(index) = self.find_index(uid)
            && let Some(entry) = self.entries[index].as_mut()
        {
            entry.quota.reset();
        }
    }
}

impl Default for TempQuotaRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespace_paths_are_classified_and_validated() {
        assert_eq!(classify_path("/"), Ok(NamespaceArea::Root));
        assert_eq!(
            classify_path("/system/versions/a"),
            Ok(NamespaceArea::System)
        );
        assert_eq!(
            classify_path("/apps/org.nova.files"),
            Ok(NamespaceArea::Apps)
        );
        assert_eq!(
            classify_path("/settings/display"),
            Ok(NamespaceArea::Settings)
        );
        assert_eq!(classify_path("/temp/alice/file"), Ok(NamespaceArea::Temp));
        assert_eq!(
            classify_path("/users/alice/Documents/report.txt"),
            Ok(NamespaceArea::User)
        );
        assert_eq!(
            classify_path("/volumes/DATA/docs/a.txt"),
            Ok(NamespaceArea::Volumes)
        );
        assert_eq!(
            classify_path("/unknown/x"),
            Err(NamespaceError::UnknownRoot)
        );
        assert_eq!(
            classify_path("relative/path"),
            Err(NamespaceError::InvalidPath)
        );
        assert_eq!(classify_path("/a//b"), Err(NamespaceError::InvalidPath));
        assert_eq!(classify_path("/users"), Err(NamespaceError::InvalidUser));
        assert_eq!(
            classify_path("/users/Alice"),
            Err(NamespaceError::InvalidUser)
        );
        assert_eq!(classify_path("/volumes"), Err(NamespaceError::InvalidLabel));
        assert_eq!(
            classify_path("/volumes/bad label/x"),
            Err(NamespaceError::Volume(VolumeError::InvalidLabel))
        );
        assert!(validate_user_name("alice").is_ok());
        assert!(validate_user_name("user_2").is_ok());
        assert!(validate_user_name("Alice").is_err());
        assert!(validate_user_name("").is_err());
        assert!(validate_user_name("a/b").is_err());
        assert!(validate_volume_label("DATA").is_ok());
        assert!(validate_volume_label("bad label").is_err());
        assert!(validate_volume_label("").is_err());
        assert!(is_standard_user_folder("Documents"));
        assert!(is_standard_user_folder("Shared"));
        assert!(!is_standard_user_folder("Root"));
        assert_eq!(STANDARD_USER_FOLDERS.len(), 8);
        let mut home = [0u8; 32];
        let length = user_home_path("alice", &mut home).unwrap();
        assert_eq!(&home[..length], b"/users/alice");
        assert!(user_home_path("alice", &mut [0u8; 4]).is_err());
    }

    #[test]
    fn volume_ids_aliases_and_duplicate_labels_are_stable() {
        let id1 = VolumeId::new([1; 16]);
        let id2 = VolumeId::new([2; 16]);
        let id3 = VolumeId::new([3; 16]);
        let mut registry = VolumeRegistry::new();
        registry.register(id1, "DATA").unwrap();
        registry.register(id2, "DATA").unwrap();
        registry.register(id3, "OTHER").unwrap();
        assert_eq!(registry.alias(id1), None);
        registry.bind_alias(id2, b'n').unwrap();
        assert_eq!(registry.alias(id2), Some(b'N'));
        assert_eq!(registry.resolve_alias(b'N'), Some(id2));
        assert_eq!(registry.resolve_alias(b'm'), None);
        assert_eq!(registry.bind_alias(id3, b'N'), Err(VolumeError::AliasInUse));
        registry.bind_alias(id1, b'C').unwrap();
        assert_eq!(registry.resolve_alias(b'c'), Some(id1));
        let mut buffer = [0u8; 64];
        let length = registry.mount_path(id1, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"/volumes/DATA");
        let length = registry.mount_path(id2, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"/volumes/DATA-2");
        let length = registry.mount_path(id3, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"/volumes/OTHER");
        assert_eq!(
            registry.mount_path(id1, &mut [0u8; 4]),
            Err(VolumeError::BufferTooSmall)
        );

        let mut reversed = VolumeRegistry::new();
        reversed.register(id2, "DATA").unwrap();
        reversed.register(id1, "DATA").unwrap();
        let length = reversed.mount_path(id1, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"/volumes/DATA");
        let length = reversed.mount_path(id2, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"/volumes/DATA-2");

        registry.set_label(id2, "PHOTOS").unwrap();
        assert_eq!(registry.label(id2), Some("PHOTOS"));
        assert_eq!(registry.alias(id2), Some(b'N'));
        let length = registry.mount_path(id2, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"/volumes/PHOTOS");
        assert_eq!(
            registry.register(id1, "AGAIN"),
            Err(VolumeError::DuplicateId)
        );
        assert_eq!(
            registry.register(VolumeId::new([9; 16]), "bad label"),
            Err(VolumeError::InvalidLabel)
        );
        assert_eq!(
            registry.bind_alias(id1, b'1'),
            Err(VolumeError::InvalidAlias)
        );
        assert_eq!(
            registry.bind_alias(VolumeId::new([9; 16]), b'X'),
            Err(VolumeError::NotFound)
        );
    }

    #[test]
    fn removable_policies_never_auto_execute() {
        assert_eq!(
            removable_action(RemovablePolicy::MountOnUserAction),
            RemovableAction::MountOnRequest
        );
        assert_eq!(
            removable_action(RemovablePolicy::OfferReadOnlyAutoMount),
            RemovableAction::OfferReadOnlyMount
        );
        assert_eq!(
            removable_action(RemovablePolicy::Ignore),
            RemovableAction::Ignore
        );
    }

    #[test]
    fn temporary_quotas_account_per_user() {
        let mut quota = TempQuota::new(100);
        assert_eq!(quota.remaining(), 100);
        quota.charge(60).unwrap();
        quota.charge(40).unwrap();
        assert_eq!(quota.used(), 100);
        assert_eq!(quota.remaining(), 0);
        assert_eq!(quota.charge(1), Err(QuotaError::Exceeded));
        quota.release(30).unwrap();
        assert_eq!(quota.used(), 70);
        assert_eq!(quota.release(71), Err(QuotaError::Overflow));
        quota.reset();
        assert_eq!(quota.used(), 0);
        quota.set_limit(5);
        assert_eq!(quota.limit(), 5);
        assert_eq!(quota.charge(6), Err(QuotaError::Exceeded));
        quota.charge(1).unwrap();
        assert_eq!(quota.charge(u64::MAX), Err(QuotaError::Overflow));

        let mut registry = TempQuotaRegistry::new();
        registry.set_limit(1000, 500).unwrap();
        registry.set_limit(2000, 100).unwrap();
        registry.charge(1000, 300).unwrap();
        assert_eq!(registry.used(1000), Some(300));
        assert_eq!(registry.used(2000), Some(0));
        assert_eq!(registry.charge(1000, 201), Err(QuotaError::Exceeded));
        registry.release(1000, 100).unwrap();
        assert_eq!(registry.used(1000), Some(200));
        registry.reset(1000);
        assert_eq!(registry.used(1000), Some(0));
        assert_eq!(registry.charge(3000, 1), Err(QuotaError::Overflow));
        registry.set_limit(1000, 250).unwrap();
        assert_eq!(registry.charge(1000, 100).unwrap(), ());
    }
}
