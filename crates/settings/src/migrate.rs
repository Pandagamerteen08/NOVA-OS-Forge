//! Versioned, bounded, idempotent settings migrations.
//!
//! A migration path is a contiguous sequence of single-version steps from the
//! store's schema version to the requested version. The runner takes a
//! pre-migration snapshot, executes the steps on a copy, and commits only when
//! every step succeeds. A failing step restores the pre-migration snapshot and
//! puts the store into read-only mode until an administrator reviews and
//! clears it.

use crate::SettingsError;
use crate::schema::SCHEMA_VERSION;
use crate::store::{SettingsStore, Snapshot};

/// Largest number of migration steps accepted in one runner.
pub const MAX_MIGRATION_STEPS: usize = 16;

/// Function type for one migration step.
pub type MigrationFn = fn(&mut SettingsStore) -> Result<(), SettingsError>;

/// One single-version migration step.
#[derive(Clone, Copy)]
pub struct MigrationStep {
    /// Version the step starts from.
    pub from_version: u32,
    /// Version the step produces. Must equal `from_version + 1`.
    pub to_version: u32,
    /// Migration operation applied to a cloned store.
    pub migrate: MigrationFn,
}

impl MigrationStep {
    /// Creates a migration step.
    pub const fn new(from_version: u32, to_version: u32, migrate: MigrationFn) -> Self {
        Self {
            from_version,
            to_version,
            migrate,
        }
    }
}

/// Result of a completed migration run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MigrationReport {
    /// Schema version before the run.
    pub from_version: u32,
    /// Schema version after the run (or the existing version when current).
    pub to_version: u32,
    /// Number of migration steps executed.
    pub steps_applied: u32,
    /// True when the store was already at the target version.
    pub already_current: bool,
    /// Snapshot captured before the migration (or the unchanged snapshot).
    pub snapshot: Snapshot,
}

/// Ordered migration runner over a static step table.
#[derive(Clone, Copy)]
pub struct MigrationRunner<'a> {
    steps: &'a [MigrationStep],
}

impl<'a> MigrationRunner<'a> {
    /// Creates a runner from a static step table.
    pub const fn new(steps: &'a [MigrationStep]) -> Self {
        Self { steps }
    }

    /// Returns the number of steps needed to reach `target_version`.
    pub fn pending_steps(
        &self,
        store: &SettingsStore,
        target_version: u32,
    ) -> Result<u32, SettingsError> {
        self.validate_path(store.schema_version(), target_version)
    }

    fn validate_path(&self, from: u32, target: u32) -> Result<u32, SettingsError> {
        if self.steps.len() > MAX_MIGRATION_STEPS {
            return Err(SettingsError::MigrationPath);
        }
        if target < from {
            return Err(SettingsError::MigrationPath);
        }
        let mut version = from;
        let mut count = 0u32;
        while version < target {
            if count as usize >= MAX_MIGRATION_STEPS {
                return Err(SettingsError::MigrationPath);
            }
            let next = version.checked_add(1).ok_or(SettingsError::MigrationPath)?;
            let step = self
                .steps
                .iter()
                .find(|step| step.from_version == version && step.to_version == next)
                .ok_or(SettingsError::MigrationPath)?;
            if step.from_version >= step.to_version {
                return Err(SettingsError::MigrationPath);
            }
            version = step.to_version;
            count += 1;
        }
        if version != target {
            return Err(SettingsError::MigrationPath);
        }
        Ok(count)
    }

    /// Runs all steps from the store's current version to `target_version`.
    ///
    /// Running when the store is already at the target is a no-op and returns
    /// `already_current = true`. A missing or malformed path returns
    /// [`SettingsError::MigrationPath`] without changing the store. A failing
    /// step restores the pre-migration snapshot, marks the store read-only and
    /// returns [`SettingsError::MigrationFailed`].
    pub fn run(
        &self,
        store: &mut SettingsStore,
        admin: bool,
        target_version: u32,
    ) -> Result<MigrationReport, SettingsError> {
        if !admin {
            return Err(SettingsError::Permission);
        }
        if store.is_read_only() {
            return Err(SettingsError::ReadOnly);
        }
        let from_version = store.schema_version();
        if target_version < from_version {
            return Err(SettingsError::MigrationPath);
        }
        let expected_steps = self.validate_path(from_version, target_version)?;
        if expected_steps == 0 {
            return Ok(MigrationReport {
                from_version,
                to_version: from_version,
                steps_applied: 0,
                already_current: true,
                snapshot: store.snapshot(),
            });
        }

        let snapshot = store.snapshot();
        let original = store.clone();
        let mut working = store.clone();
        let mut version = from_version;
        let mut applied = 0u32;

        while version < target_version {
            let next = version.checked_add(1).ok_or(SettingsError::MigrationPath)?;
            let step = match self
                .steps
                .iter()
                .find(|step| step.from_version == version && step.to_version == next)
            {
                Some(step) => step,
                None => {
                    store.replace_from_migration(&original);
                    store.enter_read_only();
                    return Err(SettingsError::MigrationPath);
                }
            };
            if (step.migrate)(&mut working).is_err() {
                store.replace_from_migration(&original);
                store.enter_read_only();
                return Err(SettingsError::MigrationFailed);
            }
            version = step.to_version;
            applied += 1;
        }

        if version != target_version || applied != expected_steps {
            store.replace_from_migration(&original);
            store.enter_read_only();
            return Err(SettingsError::MigrationPath);
        }
        working.set_schema_version(target_version);
        store.replace_from_migration(&working);
        Ok(MigrationReport {
            from_version,
            to_version: target_version,
            steps_applied: applied,
            already_current: false,
            snapshot,
        })
    }

    /// Runs all steps to the crate's current schema version.
    pub fn run_to_current(
        &self,
        store: &mut SettingsStore,
        admin: bool,
    ) -> Result<MigrationReport, SettingsError> {
        self.run(store, admin, SCHEMA_VERSION)
    }
}
