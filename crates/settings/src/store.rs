//! Layered settings store, locks, transactions, reset scopes and snapshots.

use crate::SettingsError;
use crate::model::{KeyName, Layer, Section, Text, Value};
use crate::schema::{
    SCHEMA, SCHEMA_VERSION, default_value, is_secret_key, parse_app_key, requires_restart,
    section_for_key, validate_key_registered, validate_value,
};

/// Maximum effective override entries stored at once.
pub const MAX_ENTRIES: usize = 80;
/// Maximum admin policy locks.
pub const MAX_LOCKS: usize = 16;
/// Maximum preserved unknown keys kept across migrations.
pub const MAX_UNKNOWN: usize = 8;
/// Maximum changed keys recorded in one preview.
pub const MAX_CHANGED_KEYS: usize = 16;
/// Maximum restart-required keys recorded in one preview.
pub const MAX_RESTART_KEYS: usize = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Entry {
    pub(crate) key: KeyName,
    pub(crate) layer: Layer,
    pub(crate) value: Value,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LockEntry {
    pub(crate) key: KeyName,
    pub(crate) reason: Text,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct UnknownEntry {
    pub(crate) key: KeyName,
    pub(crate) value: Value,
}

/// A complete settings snapshot used for reset backups and migrations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub(crate) entries: [Option<Entry>; MAX_ENTRIES],
    pub(crate) locks: [Option<LockEntry>; MAX_LOCKS],
    pub(crate) unknown: [Option<UnknownEntry>; MAX_UNKNOWN],
    pub(crate) schema_version: u32,
}

impl Snapshot {
    /// Returns the schema version stored in the snapshot.
    pub const fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// Returns the number of override entries in the snapshot.
    pub fn entry_count(&self) -> usize {
        self.entries.iter().filter(|entry| entry.is_some()).count()
    }

    /// Returns the number of preserved unknown keys in the snapshot.
    pub fn unknown_count(&self) -> usize {
        self.unknown.iter().filter(|entry| entry.is_some()).count()
    }
}

/// Result of a previewed transaction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Preview {
    /// Token tied to the base revision.
    pub token: u64,
    /// Store revision the draft was based on.
    pub base_revision: u64,
    /// Number of effective settings that would change.
    pub changed_count: u32,
    /// First changed keys, bounded.
    pub changed_keys: [KeyName; MAX_CHANGED_KEYS],
    /// Number of valid entries in `changed_keys`.
    pub changed_keys_len: u8,
    /// True when any changed key requires restart or preview/apply handling.
    pub restart_required: bool,
    /// Restart-required keys, bounded.
    pub restart_keys: [KeyName; MAX_RESTART_KEYS],
    /// Number of valid entries in `restart_keys`.
    pub restart_keys_len: u8,
}

/// Result of a committed transaction.
#[derive(Clone, Debug)]
pub struct ApplyReport {
    /// Revision after commit.
    pub revision: u64,
    /// Number of effective settings changed.
    pub changed_count: u32,
    /// True when a restart is required for any changed setting.
    pub restart_required: bool,
    /// Snapshot from before the commit, for rollback or audit.
    pub previous: Snapshot,
}

/// Result of a reset operation, carrying the pre-reset backup snapshot.
#[derive(Clone, Debug)]
pub struct ResetReport {
    /// Number of stored entries removed.
    pub removed: u32,
    /// Snapshot from immediately before the reset.
    pub backup: Snapshot,
}

/// A draft settings store that has not been committed.
#[derive(Clone)]
pub struct Draft {
    store: SettingsStore,
    base_revision: u64,
}

impl Draft {
    /// Reads the effective value from the draft.
    pub fn get(&self, key: &str) -> Result<Value, SettingsError> {
        self.store.get(key)
    }

    /// Stages a value in the draft layer, applying the same validation and
    /// lock rules as the committed store.
    pub fn set(
        &mut self,
        layer: Layer,
        key: &str,
        value: Value,
        admin: bool,
    ) -> Result<(), SettingsError> {
        self.store.set(layer, key, value, admin)
    }

    /// Locks a key in the draft.
    pub fn lock(&mut self, admin: bool, key: &str, reason: &str) -> Result<(), SettingsError> {
        self.store.lock(admin, key, reason)
    }

    /// Unlocks a key in the draft.
    pub fn unlock(&mut self, admin: bool, key: &str) -> Result<(), SettingsError> {
        self.store.unlock(admin, key)
    }

    /// Preserves an unknown key in the draft for a migration.
    pub fn preserve_unknown_key(&mut self, key: &str, value: Value) -> Result<(), SettingsError> {
        self.store.preserve_unknown_key(key, value)
    }

    /// Returns the base revision this draft was created from.
    pub const fn base_revision(&self) -> u64 {
        self.base_revision
    }
}

/// Layered settings store with defaults, admin policy, user and app layers.
#[derive(Clone)]
pub struct SettingsStore {
    pub(crate) entries: [Option<Entry>; MAX_ENTRIES],
    pub(crate) locks: [Option<LockEntry>; MAX_LOCKS],
    pub(crate) unknown: [Option<UnknownEntry>; MAX_UNKNOWN],
    pub(crate) schema_version: u32,
    pub(crate) revision: u64,
    pub(crate) read_only: bool,
}

impl Default for SettingsStore {
    fn default() -> Self {
        Self::new()
    }
}

impl SettingsStore {
    /// Creates a store at the current schema version with no overrides.
    pub fn new() -> Self {
        Self {
            entries: [None; MAX_ENTRIES],
            locks: [None; MAX_LOCKS],
            unknown: [None; MAX_UNKNOWN],
            schema_version: SCHEMA_VERSION,
            revision: 0,
            read_only: false,
        }
    }

    /// Returns the current schema version.
    pub const fn schema_version(&self) -> u32 {
        self.schema_version
    }

    /// Returns the monotonic store revision.
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns true after a failed migration until recovery clears the state.
    pub const fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Returns the number of stored override entries.
    pub fn len(&self) -> usize {
        self.entries.iter().filter(|entry| entry.is_some()).count()
    }

    /// Returns true when no override entries are stored.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn find_entry(&self, layer: Layer, key: &KeyName) -> Option<usize> {
        self.entries.iter().position(
            |slot| matches!(slot, Some(entry) if entry.layer == layer && &entry.key == key),
        )
    }

    fn find_lock(&self, key: &KeyName) -> Option<usize> {
        self.locks
            .iter()
            .position(|slot| matches!(slot, Some(lock) if &lock.key == key))
    }

    fn find_unknown(&self, key: &KeyName) -> Option<usize> {
        self.unknown
            .iter()
            .position(|slot| matches!(slot, Some(entry) if &entry.key == key))
    }

    fn effective_value(&self, key: &KeyName) -> Option<(Value, Layer)> {
        // A lock pins the system policy value above every lower layer.
        if let Some(entry) = self
            .find_lock(key)
            .and_then(|_| self.find_entry(Layer::SystemPolicy, key))
            .and_then(|index| self.entries[index])
        {
            return Some((entry.value, Layer::SystemPolicy));
        }
        for layer in [Layer::AppOverride, Layer::User, Layer::SystemPolicy] {
            if let Some(entry) = self
                .find_entry(layer, key)
                .and_then(|index| self.entries[index])
            {
                return Some((entry.value, layer));
            }
        }
        default_value(key.as_str()).map(|value| (value, Layer::Default))
    }

    /// Reads the effective value of a registered key.
    pub fn get(&self, key: &str) -> Result<Value, SettingsError> {
        let key = validate_key_registered(key)?;
        self.effective_value(&key)
            .map(|(value, _)| value)
            .ok_or(SettingsError::UnknownKey)
    }

    /// Reads the effective value and the layer that supplied it.
    pub fn get_with_source(&self, key: &str) -> Result<(Value, Layer), SettingsError> {
        let key = validate_key_registered(key)?;
        self.effective_value(&key).ok_or(SettingsError::UnknownKey)
    }

    /// Returns the admin lock reason for a key, if locked.
    pub fn lock_reason(&self, key: &str) -> Result<Option<Text>, SettingsError> {
        let key = validate_key_registered(key)?;
        Ok(self
            .find_lock(&key)
            .and_then(|index| self.locks[index])
            .map(|lock| lock.reason))
    }

    /// Returns true when the key is locked by admin policy.
    pub fn is_locked(&self, key: &str) -> Result<bool, SettingsError> {
        Ok(self.lock_reason(key)?.is_some())
    }

    fn upsert_entry(&mut self, entry: Entry) -> Result<(), SettingsError> {
        let key = entry.key;
        let layer = entry.layer;
        if let Some(index) = self.find_entry(layer, &key) {
            self.entries[index] = Some(entry);
            return Ok(());
        }
        let slot = self
            .entries
            .iter()
            .position(Option::is_none)
            .ok_or(SettingsError::Capacity)?;
        self.entries[slot] = Some(entry);
        Ok(())
    }

    /// Sets a value in one layer with validation, lock enforcement and atomic
    /// cross-setting validation.
    pub fn set(
        &mut self,
        layer: Layer,
        key: &str,
        value: Value,
        admin: bool,
    ) -> Result<(), SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        if layer == Layer::Default {
            return Err(SettingsError::InvalidLayer);
        }
        let key_name = validate_key_registered(key)?;
        validate_value(key, &value)?;
        if crate::schema::key_spec(key)
            .is_some_and(|spec| layer == Layer::SystemPolicy && !spec.admin_lockable)
        {
            return Err(SettingsError::InvalidLayer);
        }
        if layer == Layer::SystemPolicy && !admin {
            return Err(SettingsError::Permission);
        }
        let locked = self.find_lock(&key_name).is_some();
        if locked && layer != Layer::SystemPolicy {
            return Err(SettingsError::Locked);
        }
        let mut candidate = self.clone();
        candidate.upsert_entry(Entry {
            key: key_name,
            layer,
            value,
        })?;
        validate_cross(&candidate)?;
        self.entries = candidate.entries;
        self.revision = self.revision.saturating_add(1);
        Ok(())
    }

    /// Removes an override from one layer. Removing a missing entry returns
    /// `Ok(false)` and does not change the revision.
    pub fn remove(&mut self, layer: Layer, key: &str, admin: bool) -> Result<bool, SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        if layer == Layer::Default {
            return Err(SettingsError::InvalidLayer);
        }
        let key_name = validate_key_registered(key)?;
        if layer == Layer::SystemPolicy && !admin {
            return Err(SettingsError::Permission);
        }
        if layer == Layer::SystemPolicy && self.find_lock(&key_name).is_some() {
            return Err(SettingsError::Locked);
        }
        let Some(index) = self.find_entry(layer, &key_name) else {
            return Ok(false);
        };
        let mut candidate = self.clone();
        candidate.entries[index] = None;
        validate_cross(&candidate)?;
        self.entries[index] = None;
        self.revision = self.revision.saturating_add(1);
        Ok(true)
    }

    /// Applies an admin policy lock and pins the current effective value in
    /// the system policy layer so lower layers can no longer change it.
    pub fn lock(&mut self, admin: bool, key: &str, reason: &str) -> Result<(), SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        if !admin {
            return Err(SettingsError::Permission);
        }
        let key_name = validate_key_registered(key)?;
        let spec = crate::schema::key_spec(key);
        if spec.is_some_and(|spec| !spec.admin_lockable)
            || parse_app_key(key).is_none() && spec.is_none()
        {
            return Err(SettingsError::InvalidValue);
        }
        let reason = Text::new(reason)?;
        if reason.is_empty() {
            return Err(SettingsError::InvalidValue);
        }
        let (current, _) = self
            .effective_value(&key_name)
            .ok_or(SettingsError::UnknownKey)?;
        let mut candidate = self.clone();
        // Pin the effective value as system policy before installing the lock.
        candidate.upsert_entry(Entry {
            key: key_name,
            layer: Layer::SystemPolicy,
            value: current,
        })?;
        if let Some(index) = candidate.find_lock(&key_name) {
            candidate.locks[index] = Some(LockEntry {
                key: key_name,
                reason,
            });
        } else {
            let slot = candidate
                .locks
                .iter()
                .position(Option::is_none)
                .ok_or(SettingsError::Capacity)?;
            candidate.locks[slot] = Some(LockEntry {
                key: key_name,
                reason,
            });
        }
        validate_cross(&candidate)?;
        self.entries = candidate.entries;
        self.locks = candidate.locks;
        self.revision = self.revision.saturating_add(1);
        Ok(())
    }

    /// Removes an admin policy lock. The pinned system policy value remains.
    pub fn unlock(&mut self, admin: bool, key: &str) -> Result<(), SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        if !admin {
            return Err(SettingsError::Permission);
        }
        let key_name = validate_key_registered(key)?;
        let Some(index) = self.find_lock(&key_name) else {
            return Ok(());
        };
        self.locks[index] = None;
        self.revision = self.revision.saturating_add(1);
        Ok(())
    }

    /// Preserves an unknown key from a newer version across migrations.
    ///
    /// Unknown keys do not affect effective lookups or TOML export. They are
    /// carried in snapshots and never deleted by migrations unless a migration
    /// explicitly takes them.
    pub fn preserve_unknown_key(&mut self, key: &str, value: Value) -> Result<(), SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        if is_secret_key(key) {
            return Err(SettingsError::SecretRejected);
        }
        let key_name = KeyName::new(key)?;
        if validate_key_registered(key).is_ok() {
            return Err(SettingsError::DuplicateKey);
        }
        if let Some(index) = self.find_unknown(&key_name) {
            self.unknown[index] = Some(UnknownEntry {
                key: key_name,
                value,
            });
            return Ok(());
        }
        let slot = self
            .unknown
            .iter()
            .position(Option::is_none)
            .ok_or(SettingsError::Capacity)?;
        self.unknown[slot] = Some(UnknownEntry {
            key: key_name,
            value,
        });
        Ok(())
    }

    /// Returns one preserved unknown value.
    pub fn preserved_unknown(&self, key: &str) -> Result<Option<Value>, SettingsError> {
        let key_name = KeyName::new(key)?;
        Ok(self
            .find_unknown(&key_name)
            .and_then(|index| self.unknown[index])
            .map(|entry| entry.value))
    }

    /// Removes and returns one preserved unknown key for a migration.
    pub fn take_preserved_unknown(&mut self, key: &str) -> Result<Option<Value>, SettingsError> {
        let key_name = KeyName::new(key)?;
        if let Some(index) = self.find_unknown(&key_name) {
            let value = self.unknown[index].map(|entry| entry.value);
            self.unknown[index] = None;
            return Ok(value);
        }
        Ok(None)
    }

    /// Returns the number of preserved unknown keys.
    pub fn preserved_unknown_len(&self) -> usize {
        self.unknown.iter().filter(|entry| entry.is_some()).count()
    }

    fn take_snapshot(&self) -> Snapshot {
        Snapshot {
            entries: self.entries,
            locks: self.locks,
            unknown: self.unknown,
            schema_version: self.schema_version,
        }
    }

    /// Captures a complete snapshot for backup, reset, migration or rollback.
    pub fn snapshot(&self) -> Snapshot {
        self.take_snapshot()
    }

    /// Restores a snapshot. Requires an administrator and is blocked while
    /// the store is read-only.
    pub fn restore_snapshot(
        &mut self,
        admin: bool,
        snapshot: &Snapshot,
    ) -> Result<(), SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        if !admin {
            return Err(SettingsError::Permission);
        }
        let mut candidate = self.clone();
        candidate.entries = snapshot.entries;
        candidate.locks = snapshot.locks;
        candidate.unknown = snapshot.unknown;
        candidate.schema_version = snapshot.schema_version;
        validate_cross(&candidate)?;
        self.entries = candidate.entries;
        self.locks = candidate.locks;
        self.unknown = candidate.unknown;
        self.schema_version = candidate.schema_version;
        self.revision = self.revision.saturating_add(1);
        Ok(())
    }

    /// Starts a transaction draft based on the current revision.
    pub fn begin_draft(&self) -> Result<Draft, SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        Ok(Draft {
            store: self.clone(),
            base_revision: self.revision,
        })
    }

    /// Previews the effective changes and restart requirements of a draft.
    pub fn preview(&self, draft: &Draft) -> Result<Preview, SettingsError> {
        if draft.base_revision != self.revision {
            return Err(SettingsError::Stale);
        }
        if draft.store.read_only {
            return Err(SettingsError::ReadOnly);
        }
        validate_cross(&draft.store)?;

        let mut keys: [KeyName; MAX_CHANGED_KEYS] = [KeyName::new("placeholder.key")
            .map_err(|_| SettingsError::InvalidKey)?;
            MAX_CHANGED_KEYS];
        let mut changed_keys_len = 0usize;
        let mut changed_count = 0u32;
        let mut restart_keys = [KeyName::new("placeholder.key")
            .map_err(|_| SettingsError::InvalidKey)?;
            MAX_RESTART_KEYS];
        let mut restart_keys_len = 0usize;
        let mut restart_required = false;

        let mut record = |key: KeyName| -> Result<(), SettingsError> {
            let base_value = self.effective_value(&key);
            let draft_value = draft.store.effective_value(&key);
            if base_value == draft_value {
                return Ok(());
            }
            changed_count = changed_count.saturating_add(1);
            if changed_keys_len < MAX_CHANGED_KEYS {
                keys[changed_keys_len] = key;
                changed_keys_len += 1;
            }
            if requires_restart(key.as_str()) {
                restart_required = true;
                if restart_keys_len < MAX_RESTART_KEYS {
                    restart_keys[restart_keys_len] = key;
                    restart_keys_len += 1;
                }
            }
            Ok(())
        };

        for spec in SCHEMA {
            record(KeyName::new(spec.key)?)?;
        }
        // Dynamic app keys and any other stored keys that are not static.
        // Each distinct key is recorded once even when it appears in several
        // layers or both the draft and committed stores.
        for (index, slot) in draft.store.entries.iter().enumerate() {
            let Some(entry) = slot else { continue };
            if crate::schema::key_spec(entry.key.as_str()).is_some() {
                continue;
            }
            let repeated = draft.store.entries[..index]
                .iter()
                .flatten()
                .any(|earlier| earlier.key == entry.key);
            if !repeated {
                record(entry.key)?;
            }
        }
        for (index, slot) in self.entries.iter().enumerate() {
            let Some(entry) = slot else { continue };
            if crate::schema::key_spec(entry.key.as_str()).is_some() {
                continue;
            }
            let repeated = self.entries[..index]
                .iter()
                .flatten()
                .any(|earlier| earlier.key == entry.key)
                || draft
                    .store
                    .entries
                    .iter()
                    .flatten()
                    .any(|draft_entry| draft_entry.key == entry.key);
            if !repeated {
                record(entry.key)?;
            }
        }

        Ok(Preview {
            token: self.revision.saturating_add(1),
            base_revision: self.revision,
            changed_count,
            changed_keys: keys,
            changed_keys_len: changed_keys_len as u8,
            restart_required,
            restart_keys,
            restart_keys_len: restart_keys_len as u8,
        })
    }

    /// Commits a previously previewed draft atomically.
    pub fn apply_draft(
        &mut self,
        draft: Draft,
        preview: Preview,
    ) -> Result<ApplyReport, SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        if draft.base_revision != self.revision
            || preview.base_revision != self.revision
            || preview.token != self.revision.saturating_add(1)
        {
            return Err(SettingsError::Stale);
        }
        validate_cross(&draft.store)?;
        let previous = self.snapshot();
        self.entries = draft.store.entries;
        self.locks = draft.store.locks;
        self.unknown = draft.store.unknown;
        self.schema_version = draft.store.schema_version;
        self.revision = self.revision.saturating_add(1);
        self.read_only = false;
        Ok(ApplyReport {
            revision: self.revision,
            changed_count: preview.changed_count,
            restart_required: preview.restart_required,
            previous,
        })
    }

    /// Resets a single key in one layer and returns a backup snapshot.
    pub fn reset_entry(
        &mut self,
        layer: Layer,
        key: &str,
        admin: bool,
    ) -> Result<ResetReport, SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        if layer == Layer::Default {
            return Err(SettingsError::InvalidLayer);
        }
        if layer == Layer::SystemPolicy && !admin {
            return Err(SettingsError::Permission);
        }
        let key_name = validate_key_registered(key)?;
        if layer == Layer::SystemPolicy && self.find_lock(&key_name).is_some() {
            return Err(SettingsError::Locked);
        }
        let backup = self.snapshot();
        let mut candidate = self.clone();
        let mut removed = 0;
        if let Some(index) = candidate.find_entry(layer, &key_name) {
            candidate.entries[index] = None;
            removed = 1;
        }
        if removed > 0 {
            validate_cross(&candidate)?;
        }
        self.entries = candidate.entries;
        if removed > 0 {
            self.revision = self.revision.saturating_add(1);
        }
        Ok(ResetReport { removed, backup })
    }

    /// Resets all entries in one layer belonging to one settings page.
    pub fn reset_section(
        &mut self,
        layer: Layer,
        section: Section,
        admin: bool,
    ) -> Result<ResetReport, SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        if layer == Layer::Default {
            return Err(SettingsError::InvalidLayer);
        }
        if layer == Layer::SystemPolicy && !admin {
            return Err(SettingsError::Permission);
        }
        if layer == Layer::SystemPolicy
            && self.entries.iter().flatten().any(|entry| {
                entry.layer == Layer::SystemPolicy
                    && section_for_key(&entry.key) == Some(section)
                    && self.find_lock(&entry.key).is_some()
            })
        {
            return Err(SettingsError::Locked);
        }
        let backup = self.snapshot();
        let mut candidate = self.clone();
        let mut removed = 0u32;
        for slot in &mut candidate.entries {
            let matches = matches!(
                slot,
                Some(entry)
                    if entry.layer == layer
                        && section_for_key(&entry.key) == Some(section)
            );
            if matches {
                *slot = None;
                removed += 1;
            }
        }
        if removed > 0 {
            validate_cross(&candidate)?;
        }
        self.entries = candidate.entries;
        if removed > 0 {
            self.revision = self.revision.saturating_add(1);
        }
        Ok(ResetReport { removed, backup })
    }

    /// Resets all application/session overrides.
    pub fn reset_app_overrides(&mut self) -> Result<ResetReport, SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        let backup = self.snapshot();
        let mut candidate = self.clone();
        let mut removed = 0u32;
        for slot in &mut candidate.entries {
            if matches!(slot, Some(entry) if entry.layer == Layer::AppOverride) {
                *slot = None;
                removed += 1;
            }
        }
        if removed > 0 {
            validate_cross(&candidate)?;
        }
        self.entries = candidate.entries;
        if removed > 0 {
            self.revision = self.revision.saturating_add(1);
        }
        Ok(ResetReport { removed, backup })
    }

    /// Resets user preferences and application/session overrides.
    pub fn reset_user_profile(&mut self) -> Result<ResetReport, SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        let backup = self.snapshot();
        let mut candidate = self.clone();
        let mut removed = 0u32;
        for slot in &mut candidate.entries {
            if matches!(
                slot,
                Some(entry) if entry.layer == Layer::User || entry.layer == Layer::AppOverride
            ) {
                *slot = None;
                removed += 1;
            }
        }
        if removed > 0 {
            validate_cross(&candidate)?;
        }
        self.entries = candidate.entries;
        if removed > 0 {
            self.revision = self.revision.saturating_add(1);
        }
        Ok(ResetReport { removed, backup })
    }

    /// Resets all settings, locks and preserved unknown keys to defaults.
    pub fn reset_all(&mut self, admin: bool) -> Result<ResetReport, SettingsError> {
        if self.read_only {
            return Err(SettingsError::ReadOnly);
        }
        if !admin {
            return Err(SettingsError::Permission);
        }
        let backup = self.snapshot();
        let mut removed = 0u32;
        for slot in &mut self.entries {
            if slot.is_some() {
                *slot = None;
                removed += 1;
            }
        }
        self.locks.fill(None);
        self.unknown.fill(None);
        self.revision = self.revision.saturating_add(1);
        Ok(ResetReport { removed, backup })
    }

    /// Clears the read-only state after a failed migration, optionally
    /// restoring a reviewed snapshot first.
    pub fn clear_read_only(
        &mut self,
        admin: bool,
        restore: Option<&Snapshot>,
    ) -> Result<(), SettingsError> {
        if !admin {
            return Err(SettingsError::Permission);
        }
        if let Some(snapshot) = restore {
            let mut candidate = self.clone();
            candidate.entries = snapshot.entries;
            candidate.locks = snapshot.locks;
            candidate.unknown = snapshot.unknown;
            candidate.schema_version = snapshot.schema_version;
            validate_cross(&candidate)?;
            self.entries = candidate.entries;
            self.locks = candidate.locks;
            self.unknown = candidate.unknown;
            self.schema_version = candidate.schema_version;
        } else {
            validate_cross(self)?;
        }
        self.read_only = false;
        self.revision = self.revision.saturating_add(1);
        Ok(())
    }

    pub(crate) fn replace_from_migration(&mut self, source: &SettingsStore) {
        self.entries = source.entries;
        self.locks = source.locks;
        self.unknown = source.unknown;
        self.schema_version = source.schema_version;
        self.read_only = false;
        self.revision = self.revision.saturating_add(1);
    }

    pub(crate) fn set_schema_version(&mut self, version: u32) {
        self.schema_version = version;
    }

    pub(crate) fn enter_read_only(&mut self) {
        self.read_only = true;
    }

    pub(crate) fn iter_entries(&self) -> impl Iterator<Item = (KeyName, Layer, Value)> + '_ {
        self.entries
            .iter()
            .flatten()
            .map(|entry| (entry.key, entry.layer, entry.value))
    }

    pub(crate) fn iter_locks(&self) -> impl Iterator<Item = (KeyName, Text)> + '_ {
        self.locks
            .iter()
            .flatten()
            .map(|lock| (lock.key, lock.reason))
    }

    pub(crate) fn iter_unknown(&self) -> impl Iterator<Item = (KeyName, Value)> + '_ {
        self.unknown
            .iter()
            .flatten()
            .map(|entry| (entry.key, entry.value))
    }
}

/// Validates cross-setting rules on the effective values.
pub(crate) fn validate_cross(store: &SettingsStore) -> Result<(), SettingsError> {
    let static_mode =
        matches!(store.get("network.mode"), Ok(Value::Text(text)) if text.as_str() == "static");
    if static_mode {
        let ip = store.get("network.static_ip")?;
        if matches!(ip, Value::Text(text) if text.is_empty()) {
            return Err(SettingsError::InvalidValue);
        }
    }
    let passwordless = store.get("accounts.passwordless_single")?;
    let sign_in_required = store.get("accounts.sign_in_required")?;
    if passwordless == Value::Bool(true) && sign_in_required == Value::Bool(true) {
        return Err(SettingsError::InvalidValue);
    }
    if store.get("privacy.update_check_metadata_only")? == Value::Bool(false) {
        return Err(SettingsError::InvalidValue);
    }
    let _ = store.get("privacy.diagnostics_enabled")?;
    Ok(())
}
