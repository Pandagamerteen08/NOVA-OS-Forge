#![no_std]

//! Filesystem-specific policy above the validated storage layer.
//!
//! [`fat`] reads FAT12, FAT16 and FAT32 allocation tables and validates
//! cluster chains through the bounded partition view from `nova-storage`.
//! It does not parse directories, read file data, mount a volume or write.
//! The volume boot-sector and layout rules stay in `nova_storage::fat`.
//! There is no filesystem cache and no raw-device path in this crate.

pub mod fat;
