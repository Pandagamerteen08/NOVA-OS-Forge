//! Native NOVA settings core.
//!
//! This crate is `no_std`, allocation-free and contains no OS or syscall
//! access. It provides the typed layered settings store, schema and metadata,
//! admin policy locks, transactional apply/preview/revert, reset scopes with
//! snapshots, strict bounded TOML import/export, versioned migrations and
//! secret-reference separation described by decisions I-01 and I-02.
//!
//! Secrets (passwords, tokens, PINs, recovery keys) are never stored here.
//! Secret-like keys are rejected and callers hold only a [`SecretReference`]
//! label for the separate protected key store.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod migrate;
pub mod model;
pub mod persistence;
pub mod schema;
pub mod store;
pub mod toml_io;

pub use migrate::{MigrationReport, MigrationRunner, MigrationStep};
pub use model::{
    KeyName, Layer, List, ListItemKind, MAX_KEY_BYTES, MAX_LIST_ITEMS, MAX_TEXT_BYTES, Scalar,
    Section, Text, Value, ValueKind,
};
pub use persistence::{
    LoadedSettings, MAX_SETTINGS_SNAPSHOT_BYTES, MigrationOutcome, SettingsPersistenceError,
    SettingsStorage, SettingsStorageError, decode_settings_store, encode_settings_store,
    load_settings_store, load_settings_with_migrations, save_settings_store,
};
pub use schema::{
    APP_CAPABILITIES, SCHEMA, SCHEMA_VERSION, SecretReference, default_value, is_secret_key,
    key_spec, valid_app_id, validate_key_registered, validate_value,
};
pub use store::{
    ApplyReport, Draft, MAX_ENTRIES, MAX_LOCKS, MAX_UNKNOWN, Preview, ResetReport, SettingsStore,
    Snapshot,
};
pub use toml_io::{ImportReport, MAX_TOML_BYTES, export_toml, import_toml};

/// Errors returned by the settings core.
///
/// Input-driven failures return an error and never panic.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsError {
    /// The key text is malformed or empty.
    InvalidKey,
    /// The key is not in the schema and is not a valid dynamic app key.
    UnknownKey,
    /// The value is not valid for the key's type.
    InvalidValue,
    /// A bounded string or collection would exceed its capacity.
    Capacity,
    /// The output buffer is too small.
    BufferTooSmall,
    /// A secret-like key or secret value was rejected.
    SecretRejected,
    /// The requested layer cannot be written or is invalid for this action.
    InvalidLayer,
    /// The operation requires an administrator.
    Permission,
    /// The key is locked by admin policy and the lower layer cannot override it.
    Locked,
    /// A duplicate key was found in imported input.
    DuplicateKey,
    /// The TOML input is malformed.
    ParseError,
    /// A snapshot or backup is missing or invalid.
    InvalidSnapshot,
    /// The store is in read-only mode after a failed migration.
    ReadOnly,
    /// A migration path is missing or malformed.
    MigrationPath,
    /// A migration step failed and the store was rolled back to its snapshot.
    MigrationFailed,
    /// The requested item was not found.
    NotFound,
    /// A preview token or base revision is stale.
    Stale,
}

/// Maximum number of static schema keys plus override entries accepted in one
/// import document.
pub const MAX_IMPORT_ENTRIES: usize = 80;

#[cfg(test)]
mod tests;
