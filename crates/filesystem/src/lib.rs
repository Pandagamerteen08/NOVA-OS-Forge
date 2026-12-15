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
//! file chain through the existing bounded reader. There is no VFS, file
//! descriptor inheritance, permissions model or write path. Long names are
//! returned as borrowed UTF-16 code units, not decoded text. The volume
//! boot-sector and layout rules stay in `nova_storage::fat`. There is no
//! filesystem cache and no raw-device path in this crate.

pub mod fat;
