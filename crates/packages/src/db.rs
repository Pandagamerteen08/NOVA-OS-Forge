//! Bounded installed-package database and history.
//!
//! The database stores verified metadata only. It does not write package files
//! or verify signatures; the transaction layer stages files and commits the
//! database last.

use crate::error::PackageError;
use crate::types::{
    MAX_HISTORY, MAX_PACKAGES, PackageId, PackageManifest, PackageScope, Permissions, UserLabel,
    Version,
};

/// Identity of one installed package version slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageKey {
    /// Package identifier.
    pub id: PackageId,
    /// Installation scope.
    pub scope: PackageScope,
    /// Owning user for user-scope packages, empty for system packages.
    pub owner: UserLabel,
}

impl PackageKey {
    /// Key for a system package.
    pub const fn system(id: PackageId) -> Self {
        Self {
            id,
            scope: PackageScope::System,
            owner: UserLabel::EMPTY,
        }
    }

    /// Key for a per-user package.
    pub const fn user(id: PackageId, owner: UserLabel) -> Self {
        Self {
            id,
            scope: PackageScope::User,
            owner,
        }
    }

    /// Key describing the manifest's own scope and owner.
    pub const fn from_manifest(manifest: &PackageManifest) -> Self {
        Self {
            id: manifest.id,
            scope: manifest.scope,
            owner: manifest.owner,
        }
    }

    /// Returns true for a system-scope key.
    pub const fn is_system(&self) -> bool {
        matches!(self.scope, PackageScope::System)
    }
}

/// A retained previous version for rollback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PreviousVersion {
    /// Manifest of the previous active version.
    pub manifest: PackageManifest,
    /// Permissions granted for that version.
    pub granted: Permissions,
    /// Whether automatic startup was explicitly consented to.
    pub autostart_consent: bool,
    /// Installation timestamp supplied by the caller.
    pub installed_at: u64,
}

/// One active installed package and its optional previous version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstalledPackage {
    /// Active package manifest.
    pub manifest: PackageManifest,
    /// Permissions explicitly granted by the user or administrator.
    pub granted: Permissions,
    /// Explicit consent for the declared autostart permission.
    pub autostart_consent: bool,
    /// Installation timestamp supplied by the caller.
    pub installed_at: u64,
    /// Previous working version retained for rollback.
    pub previous: Option<PreviousVersion>,
}

/// Kind of package database history event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HistoryAction {
    /// A fresh package was installed.
    Installed,
    /// An installed package was updated.
    Updated,
    /// A package was removed.
    Removed,
    /// A package was rolled back to its previous version.
    RolledBack,
    /// A state change was rejected before writing.
    Rejected,
}

/// One bounded package history record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HistoryEntry {
    /// Event kind.
    pub action: HistoryAction,
    /// Package identifier.
    pub id: PackageId,
    /// Version involved, when known.
    pub version: Option<Version>,
    /// Installation scope.
    pub scope: PackageScope,
    /// Owning user for user-scope packages.
    pub owner: UserLabel,
    /// Timestamp supplied by the caller.
    pub at: u64,
}

/// Bounded package database.
#[derive(Clone, Debug)]
pub struct PackageDatabase {
    pub(crate) packages: [Option<InstalledPackage>; MAX_PACKAGES],
    pub(crate) history: [Option<HistoryEntry>; MAX_HISTORY],
    pub(crate) history_len: usize,
}

impl Default for PackageDatabase {
    fn default() -> Self {
        Self::new()
    }
}

impl PackageDatabase {
    /// Creates an empty database.
    pub const fn new() -> Self {
        Self {
            packages: [None; MAX_PACKAGES],
            history: [None; MAX_HISTORY],
            history_len: 0,
        }
    }

    /// Number of active installed package slots.
    pub fn len(&self) -> usize {
        self.packages.iter().flatten().count()
    }

    /// True when no package is installed.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Iterates over active installed packages in slot order.
    pub fn iter(&self) -> impl Iterator<Item = &InstalledPackage> {
        self.packages.iter().flatten()
    }

    /// Finds one active package by exact key.
    pub fn find(&self, key: PackageKey) -> Option<&InstalledPackage> {
        self.packages
            .iter()
            .flatten()
            .find(|package| PackageKey::from_manifest(&package.manifest) == key)
    }

    fn find_index(&self, key: PackageKey) -> Option<usize> {
        self.packages.iter().position(|slot| {
            slot.as_ref()
                .is_some_and(|package| PackageKey::from_manifest(&package.manifest) == key)
        })
    }

    /// Finds an installed package by identifier, optionally filtering scope.
    pub fn find_by_id(&self, id: PackageId) -> impl Iterator<Item = &InstalledPackage> {
        self.packages
            .iter()
            .flatten()
            .filter(move |package| package.manifest.id == id)
    }

    /// Returns all active package files across installed packages.
    pub fn total_bytes(&self) -> u64 {
        let mut total = 0u64;
        for package in self.packages.iter().flatten() {
            for file in package.manifest.files.iter() {
                total = total.saturating_add(file.size);
            }
            if let Some(previous) = package.previous {
                for file in previous.manifest.files.iter() {
                    total = total.saturating_add(file.size);
                }
            }
        }
        total
    }

    /// Number of retained history entries, newest last.
    pub fn history_len(&self) -> usize {
        self.history_len
    }

    /// Returns one retained history entry in chronological order.
    pub fn history_entry(&self, index: usize) -> Option<&HistoryEntry> {
        if index >= self.history_len {
            return None;
        }
        self.history[index].as_ref()
    }

    /// Iterates over retained history entries in chronological order.
    pub fn history(&self) -> impl Iterator<Item = &HistoryEntry> {
        self.history[..self.history_len].iter().flatten()
    }

    fn record_history(&mut self, entry: HistoryEntry) {
        if self.history_len == MAX_HISTORY {
            let mut index = 1usize;
            while index < MAX_HISTORY {
                self.history[index - 1] = self.history[index];
                index += 1;
            }
            self.history_len -= 1;
        }
        self.history[self.history_len] = Some(entry);
        self.history_len += 1;
    }

    /// Records a rejected audit event.
    pub fn record_rejected(&mut self, key: PackageKey, version: Option<Version>, at: u64) {
        self.record_history(HistoryEntry {
            action: HistoryAction::Rejected,
            id: key.id,
            version,
            scope: key.scope,
            owner: key.owner,
            at,
        });
    }

    fn grants_valid(manifest: &PackageManifest, granted: Permissions) -> Result<(), PackageError> {
        if !granted.is_subset_of(Permissions::ALL) || !granted.is_subset_of(manifest.permissions) {
            return Err(PackageError::InvalidGrant);
        }
        if !granted.contains(manifest.permissions) {
            return Err(PackageError::ConsentRequired);
        }
        Ok(())
    }

    fn scope_approved(key: PackageKey, admin_approved: bool) -> Result<(), PackageError> {
        if key.is_system() && !admin_approved {
            return Err(PackageError::AdminApprovalRequired);
        }
        if !key.is_system() && key.owner.is_empty() {
            return Err(PackageError::InvalidUser);
        }
        Ok(())
    }

    /// Validates that a fresh install can commit without changing state.
    ///
    /// `granted` must contain every declared permission and no undeclared bit.
    /// System packages require explicit administrator approval. A package that
    /// requests autostart requires explicit `autostart_consent`.
    pub fn precheck_install(
        &self,
        manifest: &PackageManifest,
        granted: Permissions,
        autostart_consent: bool,
        admin_approved: bool,
    ) -> Result<(), PackageError> {
        manifest.validate()?;
        let key = PackageKey::from_manifest(manifest);
        Self::scope_approved(key, admin_approved)?;
        Self::grants_valid(manifest, granted)?;
        if manifest.requests_autostart() && !autostart_consent {
            return Err(PackageError::ConsentRequired);
        }
        if self.find(key).is_some() {
            return Err(PackageError::AlreadyInstalled);
        }
        if self.find_index(key).is_none() && self.packages.iter().all(Option::is_some) {
            return Err(PackageError::Capacity);
        }
        Ok(())
    }

    pub(crate) fn commit_install(
        &mut self,
        manifest: PackageManifest,
        granted: Permissions,
        autostart_consent: bool,
        now: u64,
    ) -> Result<(), PackageError> {
        let index = self
            .packages
            .iter()
            .position(Option::is_none)
            .ok_or(PackageError::Capacity)?;
        self.packages[index] = Some(InstalledPackage {
            manifest,
            granted,
            autostart_consent: autostart_consent && manifest.requests_autostart(),
            installed_at: now,
            previous: None,
        });
        self.record_history(HistoryEntry {
            action: HistoryAction::Installed,
            id: manifest.id,
            version: Some(manifest.version),
            scope: manifest.scope,
            owner: manifest.owner,
            at: now,
        });
        Ok(())
    }

    /// Installs one package into the database without touching files.
    ///
    /// Callers that manage files must use the transaction API instead.
    pub fn install(
        &mut self,
        manifest: PackageManifest,
        granted: Permissions,
        autostart_consent: bool,
        admin_approved: bool,
        now: u64,
    ) -> Result<(), PackageError> {
        self.precheck_install(&manifest, granted, autostart_consent, admin_approved)?;
        self.commit_install(manifest, granted, autostart_consent, now)
    }

    /// Validates an update and returns whether permissions or autostart grew.
    ///
    /// The returned flags are `(permission_increase, requires_autostart_consent)`.
    pub fn update_consent_requirements(
        &self,
        key: PackageKey,
        manifest: &PackageManifest,
        allow_downgrade: bool,
    ) -> Result<(bool, bool), PackageError> {
        manifest.validate()?;
        if PackageKey::from_manifest(manifest) != key {
            return Err(PackageError::ScopeConflict);
        }
        let old = self.find(key).ok_or(PackageError::NotInstalled)?;
        if manifest.version < old.manifest.version && !allow_downgrade {
            return Err(PackageError::DowngradeNotAllowed);
        }
        if manifest.version == old.manifest.version {
            return Err(PackageError::AlreadyInstalled);
        }
        let permission_increase = !manifest
            .permissions
            .difference(old.manifest.permissions)
            .is_empty();
        let requires_autostart = manifest.requests_autostart()
            && !(old.manifest.requests_autostart() && old.autostart_consent);
        Ok((permission_increase, requires_autostart))
    }

    /// Validates a full update before any file is written.
    #[allow(clippy::too_many_arguments)]
    pub fn precheck_update(
        &self,
        manifest: &PackageManifest,
        granted: Permissions,
        autostart_consent: bool,
        admin_approved: bool,
        allow_downgrade: bool,
        permission_increase_approved: bool,
    ) -> Result<(), PackageError> {
        let key = PackageKey::from_manifest(manifest);
        Self::scope_approved(key, admin_approved)?;
        Self::grants_valid(manifest, granted)?;
        let (permission_increase, requires_autostart) =
            self.update_consent_requirements(key, manifest, allow_downgrade)?;
        if permission_increase && !permission_increase_approved {
            return Err(PackageError::ConsentRequired);
        }
        if requires_autostart && !autostart_consent {
            return Err(PackageError::ConsentRequired);
        }
        Ok(())
    }

    pub(crate) fn commit_update(
        &mut self,
        manifest: PackageManifest,
        granted: Permissions,
        autostart_consent: bool,
        now: u64,
    ) -> Result<(), PackageError> {
        let key = PackageKey::from_manifest(&manifest);
        let index = self.find_index(key).ok_or(PackageError::NotInstalled)?;
        let old = self.packages[index]
            .as_mut()
            .ok_or(PackageError::NotInstalled)?;
        let previous = PreviousVersion {
            manifest: old.manifest,
            granted: old.granted,
            autostart_consent: old.autostart_consent,
            installed_at: old.installed_at,
        };
        let old_autostart = old.manifest.requests_autostart() && old.autostart_consent;
        *old = InstalledPackage {
            manifest,
            granted,
            autostart_consent: manifest.requests_autostart()
                && (autostart_consent || old_autostart),
            installed_at: now,
            previous: Some(previous),
        };
        self.record_history(HistoryEntry {
            action: HistoryAction::Updated,
            id: manifest.id,
            version: Some(manifest.version),
            scope: manifest.scope,
            owner: manifest.owner,
            at: now,
        });
        Ok(())
    }

    /// Replaces an installed package with a validated update in the database.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        manifest: PackageManifest,
        granted: Permissions,
        autostart_consent: bool,
        admin_approved: bool,
        allow_downgrade: bool,
        permission_increase_approved: bool,
        now: u64,
    ) -> Result<(), PackageError> {
        self.precheck_update(
            &manifest,
            granted,
            autostart_consent,
            admin_approved,
            allow_downgrade,
            permission_increase_approved,
        )?;
        self.commit_update(manifest, granted, autostart_consent, now)
    }

    /// Returns true when another installed package declares a dependency on
    /// `id` and would be broken by removing it.
    pub fn has_dependents(&self, key: PackageKey) -> bool {
        let Some(target) = self.find(key) else {
            return false;
        };
        self.packages.iter().flatten().any(|package| {
            PackageKey::from_manifest(&package.manifest) != key
                && package
                    .manifest
                    .dependencies()
                    .any(|dependency| dependency.id == target.manifest.id)
        })
    }

    /// Validates removal without changing state.
    pub fn precheck_remove(&self, key: PackageKey) -> Result<(), PackageError> {
        if self.find(key).is_none() {
            return Err(PackageError::NotInstalled);
        }
        if self.has_dependents(key) {
            return Err(PackageError::DependencyInUse);
        }
        Ok(())
    }

    pub(crate) fn commit_remove(
        &mut self,
        key: PackageKey,
        now: u64,
    ) -> Result<InstalledPackage, PackageError> {
        let index = self.find_index(key).ok_or(PackageError::NotInstalled)?;
        let removed = self.packages[index]
            .take()
            .ok_or(PackageError::NotInstalled)?;
        self.record_history(HistoryEntry {
            action: HistoryAction::Removed,
            id: removed.manifest.id,
            version: Some(removed.manifest.version),
            scope: removed.manifest.scope,
            owner: removed.manifest.owner,
            at: now,
        });
        Ok(removed)
    }

    /// Removes a package from the database without touching files.
    pub fn remove(&mut self, key: PackageKey, now: u64) -> Result<InstalledPackage, PackageError> {
        self.precheck_remove(key)?;
        self.commit_remove(key, now)
    }

    /// Returns true when a rollback can be attempted.
    pub fn has_previous(&self, key: PackageKey) -> bool {
        self.find(key)
            .is_some_and(|package| package.previous.is_some())
    }

    /// Validates rollback prerequisites without changing state.
    pub fn precheck_rollback(&self, key: PackageKey) -> Result<PreviousVersion, PackageError> {
        self.find(key)
            .ok_or(PackageError::NotInstalled)?
            .previous
            .ok_or(PackageError::NoPreviousVersion)
    }

    pub(crate) fn commit_rollback(
        &mut self,
        key: PackageKey,
        now: u64,
    ) -> Result<Version, PackageError> {
        let index = self.find_index(key).ok_or(PackageError::NotInstalled)?;
        let package = self.packages[index]
            .as_mut()
            .ok_or(PackageError::NotInstalled)?;
        let previous = package
            .previous
            .take()
            .ok_or(PackageError::NoPreviousVersion)?;
        let current = PreviousVersion {
            manifest: package.manifest,
            granted: package.granted,
            autostart_consent: package.autostart_consent,
            installed_at: package.installed_at,
        };
        package.manifest = previous.manifest;
        package.granted = previous.granted;
        package.autostart_consent = previous.autostart_consent;
        package.installed_at = now;
        package.previous = Some(current);
        let version = package.manifest.version;
        let id = package.manifest.id;
        let scope = package.manifest.scope;
        let owner = package.manifest.owner;
        self.record_history(HistoryEntry {
            action: HistoryAction::RolledBack,
            id,
            version: Some(version),
            scope,
            owner,
            at: now,
        });
        Ok(version)
    }

    /// Swaps active and previous versions without touching files.
    pub fn rollback(&mut self, key: PackageKey, now: u64) -> Result<Version, PackageError> {
        self.precheck_rollback(key)?;
        self.commit_rollback(key, now)
    }
}
