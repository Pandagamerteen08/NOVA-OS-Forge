#![no_std]

//! Filesystem-specific policy above the validated storage layer.
//!
//! [`fat`] reads FAT12, FAT16 and FAT32 allocation tables, validates cluster
//! chains and enumerates directory entries with short 8.3 names and validated
//! long filenames through the bounded partition view from `nova-storage`. It
//! does not read file data, mount a volume or write. Long names are returned
//! as borrowed UTF-16 code units, not decoded text. The volume boot-sector and
//! layout rules stay in `nova_storage::fat`. There is no filesystem cache and
//! no raw-device path in this crate.

pub mod fat;
