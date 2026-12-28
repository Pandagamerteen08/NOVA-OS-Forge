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
//! [`volume`] defines volume identity derivation, mount records/modes, mount
//! grants, refusal/error classes and safe unmount/flush lifecycle policy.
//! [`exfat`] adds a bounded host-tested exFAT reader/writer for the FS-2
//! first stage: validated boot regions, root-directory files, ASCII names and
//! contiguous small-file writes. It is not wired to the storage service yet;
//! the registry keeps exFAT disabled. [`format_registry`] is the
//! format-registry seam; only FAT12/16/32 and NovaFS are enabled. FAT remains
//! read-only for FAT12/16 in this crate.

pub mod authorization;
pub mod backup;
pub mod discovery;
pub mod exfat;
pub mod fat;
pub mod fat_write;
pub mod format_registry;
pub mod namespace;
pub mod novafs;
pub mod volume;

#[cfg(test)]
extern crate std;
