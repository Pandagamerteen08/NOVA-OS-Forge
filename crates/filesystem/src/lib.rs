#![no_std]

//! Filesystem-specific policy above the validated storage layer.
//!
//! [`fat`] reads FAT12, FAT16 and FAT32 allocation tables, validates cluster
//! chains, enumerates directory entries with short 8.3 names and validated
//! long filenames, resolves bounded absolute paths through validated
//! directories, streams regular file contents through the bounded partition
//! view from `nova-storage`, and provides a validated read-only mount
//! boundary with a fixed-capacity handle table. The mount constructor
//! validates the parser-generated view itself; every read revalidates the
//! file chain through the existing bounded reader. Long names are returned as
//! borrowed UTF-16 code units, not decoded text. The volume boot-sector and
//! layout rules stay in `nova_storage::fat`. There is no filesystem cache and
//! no raw-device path in this crate.
//!
//! [`novafs`] adds the native NOVA copy-on-write filesystem core over a bounded
//! block transport, including dual checksummed superblocks, atomic root
//! switching, permissions without UID-0 bypass, read-only corrupt mounts and
//! subtree usage accounting. [`backup`] defines the versioned checksummed
//! backup archive, and [`namespace`] defines the unified path roots, stable
//! volume IDs, aliases, removable-media policy and per-user temporary quotas.
//! FAT remains read-only in this crate.

pub mod backup;
pub mod fat;
pub mod fat_write;
pub mod namespace;
pub mod novafs;

#[cfg(test)]
extern crate std;
