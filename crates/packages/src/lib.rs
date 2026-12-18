//! Bounded NOVA package manager core.
//!
//! The crate is `no_std`, allocation-free and contains no filesystem, network
//! or cryptographic implementation. It works on package metadata verified by
//! `nova-formats` and stages files through an abstract filesystem trait; the
//! trusted storage service owns real file writes.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod db;
pub mod error;
pub mod persistence;
pub mod repo;
pub mod resolve;
pub mod transaction;
pub mod types;

#[cfg(test)]
mod tests;

pub use db::{
    HistoryAction, HistoryEntry, InstalledPackage, PackageDatabase, PackageKey, PreviousVersion,
};
pub use error::PackageError;
pub use persistence::{
    MAX_PACKAGE_DATABASE_BYTES, MAX_REPOSITORY_STATE_BYTES, MemoryPackageFileSystem,
    PackagePersistenceError, PackageStorage, PackageStorageError, decode_package_database,
    decode_repository_state, encode_package_database, encode_repository_state,
    load_package_database, load_repository_state, save_package_database, save_repository_state,
    validate_install_path,
};
pub use repo::{
    AcceptedMetadata, PackageOrigin, RepositoryState, accept_signed_metadata, check_package_origin,
    metadata_is_fresh,
};
pub use resolve::{Catalog, ResolutionPlan, ResolvedAction, ResolvedStep, resolve};
pub use transaction::{
    MAX_STORE_BYTES, PackageFileData, PackageFileSystem, PackagePayload, install_package,
    package_is_system, remove_package, rollback_package, update_package,
};
pub use types::{
    Dependency, FileSet, InstalledFile, MAX_CATALOG, MAX_HISTORY, MAX_INSTALL_PATH_BYTES,
    MAX_PACKAGE_FILES, MAX_PACKAGES, MAX_PLAN, PackageId, PackageManifest, PackagePath,
    PackageScope, Permission, Permissions, UserLabel, Version, VersionConstraint, format_file_path,
    format_version_prefix,
};
