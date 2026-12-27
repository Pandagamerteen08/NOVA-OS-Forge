//! Versioned client protocol for the trusted storage service (read-only FAT12/16; bounded read/write FAT32 and NovaFS).
//!
//! These records travel as bounded IPC payloads between ordinary clients and
//! the ring-3 storage/filesystem service. The kernel does not parse them: it
//! only enforces endpoint capabilities, bounded payload sizes and the memory
//! boundaries of both processes. Path validation, namespace ownership and file
//! handles belong to the service.
//!
//! Every request starts with [`StorageRequestHeader`] and every reply starts
//! with [`StorageReplyHeader`]. `sequence` is chosen by the client and copied
//! into the reply so a client can reject an unexpected or stale reply. All
//! records are fixed-size, `repr(C)` and must fit inside one IPC payload
//! (`MAX_IPC_PAYLOAD_BYTES`).

use crate::{
    ABI_RECORD_VERSION, MAX_IPC_PAYLOAD_BYTES, MAX_SERVICE_PATH_BYTES, MAX_STORAGE_VOLUMES,
    STATUS_OK,
};

/// Request opcode: enumerate GPT partitions that host a valid FAT volume.
pub const STORAGE_OP_VOLUMES: u32 = 1;
/// Request opcode: report mount details for one discovered volume.
pub const STORAGE_OP_MOUNT_INFO: u32 = 2;
/// Request opcode: open a directory path and return a service-owned handle.
pub const STORAGE_OP_OPEN_DIR: u32 = 3;
/// Request opcode: enumerate entries from an open directory handle.
pub const STORAGE_OP_LIST_DIR: u32 = 4;
/// Request opcode: return metadata for one path.
pub const STORAGE_OP_STAT: u32 = 5;
/// Request opcode: open a regular file path and return a file handle.
pub const STORAGE_OP_OPEN: u32 = 6;
/// Request opcode: read bytes from an open file handle.
pub const STORAGE_OP_READ: u32 = 7;
/// Request opcode: close an open file handle.
pub const STORAGE_OP_CLOSE: u32 = 8;
/// Request opcode: close an open directory handle.
pub const STORAGE_OP_CLOSE_DIR: u32 = 9;
/// Request opcode: open an existing or created file for read/write access.
pub const STORAGE_OP_OPEN_WRITE: u32 = 10;
/// Request opcode: write one bounded 4 KiB data chunk.
pub const STORAGE_OP_WRITE: u32 = 11;
/// Request opcode: read one bounded 4 KiB data chunk.
pub const STORAGE_OP_READ_BIG: u32 = 12;
/// Request opcode: resize an open writable file.
pub const STORAGE_OP_TRUNCATE: u32 = 13;
/// Request opcode: create one empty regular file.
pub const STORAGE_OP_CREATE: u32 = 14;
/// Request opcode: create one directory.
pub const STORAGE_OP_MKDIR: u32 = 15;
/// Request opcode: remove one file or directory.
pub const STORAGE_OP_REMOVE: u32 = 16;
/// Request opcode: rename or move one entry.
pub const STORAGE_OP_RENAME: u32 = 17;
/// Request opcode: flush writable mounts.
pub const STORAGE_OP_FLUSH: u32 = 18;
/// Request opcode: report the full mount record for one mounted volume.
pub const STORAGE_OP_VOLUME_RECORD: u32 = 19;
/// Request opcode: flush one mounted volume.
pub const STORAGE_OP_FLUSH_VOLUME: u32 = 20;
/// Request opcode: safely unmount one volume.
pub const STORAGE_OP_UNMOUNT: u32 = 21;
/// Request opcode: enumerate every discovered volume slot, including
/// unmounted tombstones with their preserved identity and metadata.
pub const STORAGE_OP_VOLUME_ENUMERATE: u32 = 22;
/// Request opcode: paginated enumeration of every validated GPT partition
/// with its discovery, format, validation, mount and refusal state.
pub const STORAGE_OP_PARTITION_ENUMERATE: u32 = 23;
/// Request opcode: paged directory enumeration with an opaque single-use
/// continuation token.
pub const STORAGE_OP_LIST_DIR_V2: u32 = 24;
/// Request opcode: bounded storage-service memory and table measurements.
pub const STORAGE_OP_STORAGE_STATS: u32 = 25;
/// Request opcode: set or revoke one per-volume per-user mount grant.
///
/// Only the trusted `System` principal or an authenticated `Administrator`
/// may change grants. An administrator still needs an explicit data grant to
/// read or write user data.
pub const STORAGE_OP_MOUNT_GRANT: u32 = 26;

/// Mount-grant action: add or replace the grant for `uid`.
pub const STORAGE_GRANT_ACTION_SET: u32 = 0;
/// Mount-grant action: remove the grant for `uid`.
pub const STORAGE_GRANT_ACTION_REVOKE: u32 = 1;

/// Filesystem code for a bounded native NovaFS volume.
pub const STORAGE_FS_NOVAFS: u32 = 4;

/// Mount-mode code: no active mount (used only by volume enumeration for an
/// unmounted tombstone).
pub const STORAGE_MOUNT_NONE: u32 = 0;
/// Mount-mode code: read-only (matches `nova_filesystem::volume::MountMode`).
pub const STORAGE_MOUNT_READ_ONLY: u32 = 1;
/// Mount-mode code: read/write (matches `nova_filesystem::volume::MountMode`).
pub const STORAGE_MOUNT_READ_WRITE: u32 = 2;

/// Encryption-state code: no encryption header or key slot.
pub const STORAGE_ENCRYPTION_NONE: u32 = 0;
/// Encryption-state code: encrypted and locked.
pub const STORAGE_ENCRYPTION_LOCKED: u32 = 1;
/// Encryption-state code: encrypted and unlocked.
pub const STORAGE_ENCRYPTION_UNLOCKED: u32 = 2;

/// Refusal code: no write refusal.
pub const STORAGE_REFUSAL_NONE: u32 = 0;
/// Refusal code: format has no runtime writer yet.
pub const STORAGE_REFUSAL_WRITE_UNSUPPORTED: u32 = 1;
/// Refusal code: volume is dirty.
pub const STORAGE_REFUSAL_DIRTY: u32 = 2;
/// Refusal code: volume is hibernated.
pub const STORAGE_REFUSAL_HIBERNATED: u32 = 3;
/// Refusal code: volume was left by Fast Startup.
pub const STORAGE_REFUSAL_FAST_STARTUP: u32 = 4;
/// Refusal code: pending log replay.
pub const STORAGE_REFUSAL_PENDING_LOG_REPLAY: u32 = 5;
/// Refusal code: unsupported feature.
pub const STORAGE_REFUSAL_UNSUPPORTED_FEATURE: u32 = 6;
/// Refusal code: read-only media or device.
pub const STORAGE_REFUSAL_READ_ONLY_MEDIA: u32 = 7;
/// Refusal code: damaged metadata.
pub const STORAGE_REFUSAL_DAMAGED: u32 = 8;
/// Refusal code: known but disabled format.
pub const STORAGE_REFUSAL_UNSUPPORTED_FORMAT: u32 = 9;
/// Refusal code: unrecognized format.
pub const STORAGE_REFUSAL_UNRECOGNIZED: u32 = 10;
/// Refusal code: mount grant required.
pub const STORAGE_REFUSAL_NOT_GRANTED: u32 = 11;
/// Refusal code: volume busy.
pub const STORAGE_REFUSAL_BUSY: u32 = 12;
/// Refusal code: volume unmounted.
pub const STORAGE_REFUSAL_UNMOUNTED: u32 = 13;
/// Refusal code: recognized filesystem metadata failed validation or mount.
pub const STORAGE_REFUSAL_MOUNT_FAILED: u32 = 14;
/// Refusal code: another partition already uses the same volume identity.
pub const STORAGE_REFUSAL_DUPLICATE_ID: u32 = 15;
/// Refusal code: no free volume slot remains in the service mount table.
pub const STORAGE_REFUSAL_SLOT_LIMIT: u32 = 16;

/// Partition state bit: the GPT entry was discovered and validated by the
/// partition-table parser. Every returned partition has this bit.
pub const STORAGE_PARTITION_DISCOVERED: u32 = 1 << 0;
/// Partition state bit: the GPT partition table entry passed validation.
pub const STORAGE_PARTITION_TABLE_VALIDATED: u32 = 1 << 1;
/// Partition state bit: a known filesystem signature was detected. The
/// signature is an untrusted hint and is reported in `detected_fs_type`.
pub const STORAGE_PARTITION_SIGNATURE_DETECTED: u32 = 1 << 2;
/// Partition state bit: the detected signature maps to a known format entry
/// in the format registry.
pub const STORAGE_PARTITION_FORMAT_RECOGNIZED: u32 = 1 << 3;
/// Partition state bit: the recognized format is enabled for runtime use.
pub const STORAGE_PARTITION_FORMAT_SUPPORTED: u32 = 1 << 4;
/// Partition state bit: primary filesystem metadata parsed and validated.
pub const STORAGE_PARTITION_METADATA_VALIDATED: u32 = 1 << 5;
/// Partition state bit: the service has a volume mount grant for this volume.
pub const STORAGE_PARTITION_MOUNT_PERMITTED: u32 = 1 << 6;
/// Partition state bit: the volume is currently mounted read-only.
pub const STORAGE_PARTITION_MOUNTED_RO: u32 = 1 << 7;
/// Partition state bit: the volume is currently mounted read/write.
pub const STORAGE_PARTITION_MOUNTED_RW: u32 = 1 << 8;
/// Partition state bit: mount or metadata validation failed.
pub const STORAGE_PARTITION_MOUNT_FAILED: u32 = 1 << 9;
/// Partition state bit: mount was refused by service policy or a table limit.
pub const STORAGE_PARTITION_MOUNT_REFUSED: u32 = 1 << 10;
/// Partition state bit: another partition already uses the derived identity.
pub const STORAGE_PARTITION_DUPLICATE_ID: u32 = 1 << 11;
/// Partition state bit: the recognized format exists but is disabled.
pub const STORAGE_PARTITION_FORMAT_DISABLED: u32 = 1 << 12;
/// Value of `PartitionEnumEntry::volume_index` when no mount slot exists.
pub const STORAGE_VOLUME_INDEX_NONE: u32 = 0xffff_ffff;
/// Largest number of partition records in one page reply.
pub const MAX_PARTITION_ENUM_ENTRIES: usize = 64;

/// Capability bit: read access.
pub const STORAGE_CAP_READ: u32 = 1 << 0;
/// Capability bit: write access is mounted and granted.
pub const STORAGE_CAP_WRITE: u32 = 1 << 1;
/// Capability bit: flush is available.
pub const STORAGE_CAP_FLUSH: u32 = 1 << 2;
/// Capability bit: safe unmount is available.
pub const STORAGE_CAP_UNMOUNT: u32 = 1 << 3;
/// Capability bit: a formatting path exists for this role.
pub const STORAGE_CAP_FORMAT: u32 = 1 << 4;
/// Capability bit: label editing is granted.
pub const STORAGE_CAP_LABEL_EDIT: u32 = 1 << 5;
/// Capability bit: volume details are readable.
pub const STORAGE_CAP_DETAILS: u32 = 1 << 6;

/// Unmount flag: flush first, then invalidate open handles on that volume.
pub const STORAGE_UNMOUNT_FLAG_FORCE: u32 = 1;

/// Largest data chunk carried by one protocol-v2 read or write record.
pub const MAX_STORAGE_DATA_CHUNK_BYTES: usize = 4096;

/// Largest UTF-8 path accepted by a storage service request.
pub const MAX_STORAGE_PATH_BYTES: usize = MAX_SERVICE_PATH_BYTES;

/// Largest directory-entry name copied in one [`DirEntry`].
pub const MAX_STORAGE_NAME_BYTES: usize = 64;

/// Largest number of directory entries returned by one listing reply.
pub const MAX_DIR_ENTRIES_PER_REPLY: usize = 4;

/// Largest file-data chunk returned by one read reply.
pub const MAX_STORAGE_READ_CHUNK_BYTES: usize = 256;

/// Fixed header shared by every storage-service request payload.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageRequestHeader {
    /// Record format version, [`ABI_RECORD_VERSION`].
    pub version: u32,
    /// One of `STORAGE_OP_*`.
    pub opcode: u32,
    /// Client-chosen sequence copied into the reply.
    pub sequence: u32,
    /// Reserved, must be zero.
    pub reserved: u32,
}

impl StorageRequestHeader {
    /// Builds a header for one opcode and sequence.
    pub const fn new(opcode: u32, sequence: u32) -> Self {
        Self {
            version: ABI_RECORD_VERSION,
            opcode,
            sequence,
            reserved: 0,
        }
    }
}

/// Fixed header shared by every storage-service reply payload.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageReplyHeader {
    /// Record format version, [`ABI_RECORD_VERSION`].
    pub version: u32,
    /// Service status, one of `STATUS_*`.
    pub status: i32,
    /// Sequence copied from the request.
    pub sequence: u32,
    /// Number of valid payload bytes after this header, or zero for a
    /// fixed-size failure reply.
    pub payload_len: u32,
}

impl StorageReplyHeader {
    /// Builds a reply header for one request sequence.
    pub const fn new(sequence: u32, status: i32, payload_len: u32) -> Self {
        Self {
            version: ABI_RECORD_VERSION,
            status,
            sequence,
            payload_len,
        }
    }

    /// Returns a successful reply header with an exact record size.
    pub const fn ok(sequence: u32, record_bytes: u32) -> Self {
        Self::new(
            sequence,
            STATUS_OK,
            record_bytes.saturating_sub(core::mem::size_of::<Self>() as u32),
        )
    }
}

/// One discovered read-only FAT partition.
///
/// The field order keeps the record 64 bytes with no padding: the 32-bit
/// identifiers come first, then the 64-bit block geometry, then the fixed
/// UTF-8/ASCII partition-name buffer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumeInfo {
    /// Zero-based GPT partition index.
    pub partition_index: u32,
    /// Filesystem code (`STORAGE_FS_*`).
    pub fs_type: u32,
    /// First absolute device LBA of the partition.
    pub first_lba: u64,
    /// Partition length in logical blocks.
    pub block_count: u64,
    /// Non-zero when the storage service mounted this volume writable.
    ///
    /// Callers that need persistence use this flag instead of probing the
    /// volume with extra writes at boot. A real write can still fail later
    /// (for example when a volume is full), and every writer must handle that
    /// failure without crashing.
    pub writable: u32,
    /// NUL-padded partition name.
    pub name: [u8; 36],
}

/// Empty volume-discovery request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumesRequest {
    /// Common request header with [`STORAGE_OP_VOLUMES`].
    pub header: StorageRequestHeader,
}

/// Volume-discovery reply.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumesReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Number of valid entries in [`Self::volumes`].
    pub count: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// Discovered volumes; entries after `count` are zero.
    pub volumes: [VolumeInfo; MAX_STORAGE_VOLUMES],
}

/// Mount-information request for one volume.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MountInfoRequest {
    /// Common request header with [`STORAGE_OP_MOUNT_INFO`].
    pub header: StorageRequestHeader,
    /// Zero-based volume index from [`VolumesReply`].
    pub volume_index: u32,
    /// Reserved, zero.
    pub reserved: u32,
}

/// Mount-information reply for one volume.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MountInfoReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Zero-based volume index.
    pub volume_index: u32,
    /// Filesystem code (`STORAGE_FS_*`).
    pub fs_type: u32,
    /// Logical block size in bytes.
    pub block_size: u32,
    /// FAT cluster size in bytes.
    pub cluster_size_bytes: u32,
    /// First absolute device LBA.
    pub first_lba: u64,
    /// Volume length in logical blocks.
    pub block_count: u64,
    /// Current open file handles in the service.
    pub open_files: u32,
    /// Reserved, zero.
    pub reserved: u32,
}

/// Open-directory request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpenDirRequest {
    /// Common request header with [`STORAGE_OP_OPEN_DIR`].
    pub header: StorageRequestHeader,
    /// Zero-based volume index.
    pub volume_index: u32,
    /// Number of valid bytes in [`Self::path`].
    pub path_len: u32,
    /// Absolute normalized UTF-8 path, NUL-padded after `path_len`.
    pub path: [u8; MAX_STORAGE_PATH_BYTES],
}

/// Open-directory reply.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpenDirReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Service-owned directory handle.
    pub dir_handle: u64,
    /// Reserved, zero.
    pub reserved: u64,
}

/// List-directory request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListDirRequest {
    /// Common request header with [`STORAGE_OP_LIST_DIR`].
    pub header: StorageRequestHeader,
    /// Directory handle from [`OpenDirReply`].
    pub dir_handle: u64,
    /// Zero-based entry offset to resume from.
    pub cookie: u32,
    /// Maximum entries requested; values above
    /// [`MAX_DIR_ENTRIES_PER_REPLY`] are clamped by the service; zero is
    /// rejected with `STATUS_INVALID_ARGUMENT`.
    pub max_entries: u32,
}

/// One directory entry with a bounded UTF-8 name.
///
/// The field order is 4 + 4 + 8 + 4 + 4 + 64 = 88 bytes with no padding.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirEntry {
    /// Number of valid bytes in [`Self::name`].
    pub name_len: u32,
    /// One for a directory, zero for a regular file.
    pub is_dir: u32,
    /// File size in bytes, or zero for a directory.
    pub size: u64,
    /// Cookie to pass back to resume after this entry.
    pub cookie: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// UTF-8 name, NUL-padded after `name_len`.
    pub name: [u8; MAX_STORAGE_NAME_BYTES],
}

/// List-directory reply.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListDirReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Number of valid entries in [`Self::entries`].
    pub count: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// Returned entries; entries after `count` are zero.
    pub entries: [DirEntry; MAX_DIR_ENTRIES_PER_REPLY],
}

/// Stat request for one path.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StatRequest {
    /// Common request header with [`STORAGE_OP_STAT`].
    pub header: StorageRequestHeader,
    /// Zero-based volume index.
    pub volume_index: u32,
    /// Number of valid bytes in [`Self::path`].
    pub path_len: u32,
    /// Absolute normalized UTF-8 path, NUL-padded after `path_len`.
    pub path: [u8; MAX_STORAGE_PATH_BYTES],
}

/// Stat reply.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StatReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// One for a directory, zero for a regular file.
    pub is_dir: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// File size in bytes, or zero for a directory.
    pub size: u64,
    /// Reserved, zero.
    pub reserved2: u64,
}

/// Open-file request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpenFileRequest {
    /// Common request header with [`STORAGE_OP_OPEN`].
    pub header: StorageRequestHeader,
    /// Zero-based volume index.
    pub volume_index: u32,
    /// Number of valid bytes in [`Self::path`].
    pub path_len: u32,
    /// Absolute normalized UTF-8 path, NUL-padded after `path_len`.
    pub path: [u8; MAX_STORAGE_PATH_BYTES],
}

/// Open-file reply.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpenFileReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Service-owned file handle.
    pub file_handle: u64,
    /// File size in bytes.
    pub size: u64,
}

/// Read-file request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadFileRequest {
    /// Common request header with [`STORAGE_OP_READ`].
    pub header: StorageRequestHeader,
    /// File handle from [`OpenFileReply`].
    pub file_handle: u64,
    /// Byte offset inside the file.
    pub offset: u64,
    /// Maximum bytes requested; values above
    /// [`MAX_STORAGE_READ_CHUNK_BYTES`] are clamped by the service.
    pub max_len: u32,
    /// Reserved, zero.
    pub reserved: u32,
}

/// Read-file reply with bounded data.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadFileReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Number of valid bytes in [`Self::data`].
    pub data_len: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// Returned file bytes; bytes after `data_len` are zero.
    pub data: [u8; MAX_STORAGE_READ_CHUNK_BYTES],
}

/// Close-file request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CloseFileRequest {
    /// Common request header with [`STORAGE_OP_CLOSE`].
    pub header: StorageRequestHeader,
    /// File handle to close.
    pub file_handle: u64,
}

/// Close-file reply.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CloseFileReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Reserved, zero.
    pub reserved: u64,
}

/// Close-directory request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CloseDirRequest {
    /// Common request header with [`STORAGE_OP_CLOSE_DIR`].
    pub header: StorageRequestHeader,
    /// Directory handle to close.
    pub dir_handle: u64,
}

/// Close-directory reply.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CloseDirReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Reserved, zero.
    pub reserved: u64,
}

/// Open-write request for protocol v2.
///
/// The fixed record is 164 bytes with no padding. `create` and `truncate`
/// must each be zero or one. Paths use the same normalized absolute syntax as
/// legacy requests.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpenWriteRequest {
    /// Common request header with [`STORAGE_OP_OPEN_WRITE`].
    pub header: StorageRequestHeader,
    /// Zero-based volume index.
    pub volume_index: u32,
    /// Number of valid bytes in [`Self::path`].
    pub path_len: u32,
    /// One to create the file when missing.
    pub create: u32,
    /// One to truncate an existing file to zero bytes.
    pub truncate: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// Absolute normalized UTF-8 path, NUL-padded after `path_len`.
    pub path: [u8; MAX_STORAGE_PATH_BYTES],
}

/// Open-write reply.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OpenWriteReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Service-owned file handle.
    pub file_handle: u64,
    /// Current file size in bytes.
    pub size: u64,
}

/// 4 KiB file-write request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WriteFileRequest {
    /// Common request header with [`STORAGE_OP_WRITE`].
    pub header: StorageRequestHeader,
    /// Handle from [`OpenWriteReply`].
    pub file_handle: u64,
    /// Byte offset inside the file.
    pub offset: u64,
    /// Number of valid bytes in [`Self::data`].
    pub data_len: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// Bounded write payload; bytes after `data_len` are ignored.
    pub data: [u8; MAX_STORAGE_DATA_CHUNK_BYTES],
}

/// 4 KiB file-write reply.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WriteFileReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Bytes written.
    pub written: u32,
    /// Reserved, zero.
    pub reserved: u32,
}

/// 4 KiB file-read request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadBigRequest {
    /// Common request header with [`STORAGE_OP_READ_BIG`].
    pub header: StorageRequestHeader,
    /// File handle from legacy or write open.
    pub file_handle: u64,
    /// Byte offset inside the file.
    pub offset: u64,
    /// Maximum bytes requested; values above 4096 are clamped.
    pub max_len: u32,
    /// Reserved, zero.
    pub reserved: u32,
}

/// 4 KiB file-read reply.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReadBigReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Number of valid bytes in [`Self::data`].
    pub data_len: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// Returned file bytes; bytes after `data_len` are zero.
    pub data: [u8; MAX_STORAGE_DATA_CHUNK_BYTES],
}

/// Truncate request for a writable file handle.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TruncateFileRequest {
    /// Common request header with [`STORAGE_OP_TRUNCATE`].
    pub header: StorageRequestHeader,
    /// Handle from [`OpenWriteReply`].
    pub file_handle: u64,
    /// New file size in bytes.
    pub size: u64,
}

/// Truncate reply carrying the resulting size.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TruncateFileReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// New file size in bytes.
    pub size: u64,
}

/// Generic reply for path mutations and flush.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileOpReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Reserved, zero.
    pub reserved: u64,
}

/// Create/mkdir request, identical in layout to legacy open request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CreateRequest {
    /// Common request header with [`STORAGE_OP_CREATE`] or
    /// [`STORAGE_OP_MKDIR`].
    pub header: StorageRequestHeader,
    /// Zero-based volume index.
    pub volume_index: u32,
    /// Number of valid bytes in [`Self::path`].
    pub path_len: u32,
    /// Absolute normalized UTF-8 path, NUL-padded after `path_len`.
    pub path: [u8; MAX_STORAGE_PATH_BYTES],
}

/// Remove request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RemoveRequest {
    /// Common request header with [`STORAGE_OP_REMOVE`].
    pub header: StorageRequestHeader,
    /// Zero-based volume index.
    pub volume_index: u32,
    /// Number of valid bytes in [`Self::path`].
    pub path_len: u32,
    /// One to remove a non-empty directory tree.
    pub recurse: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// Absolute normalized UTF-8 path, NUL-padded after `path_len`.
    pub path: [u8; MAX_STORAGE_PATH_BYTES],
}

/// Rename/move request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenameRequest {
    /// Common request header with [`STORAGE_OP_RENAME`].
    pub header: StorageRequestHeader,
    /// Zero-based volume index.
    pub volume_index: u32,
    /// Number of valid bytes in [`Self::old_path`].
    pub old_len: u32,
    /// Number of valid bytes in [`Self::new_path`].
    pub new_len: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// Existing absolute normalized path.
    pub old_path: [u8; MAX_STORAGE_PATH_BYTES],
    /// Destination absolute normalized path.
    pub new_path: [u8; MAX_STORAGE_PATH_BYTES],
}

/// Flush request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlushRequest {
    /// Common request header with [`STORAGE_OP_FLUSH`].
    pub header: StorageRequestHeader,
}

/// Mount-record request for one volume.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumeRecordRequest {
    /// Common request header with [`STORAGE_OP_VOLUME_RECORD`].
    pub header: StorageRequestHeader,
    /// Zero-based volume index from [`VolumesReply`].
    pub volume_index: u32,
    /// Reserved, zero.
    pub reserved: u32,
}

/// Full mount record for one mounted volume.
///
/// The fixed layout is 128 bytes with no implicit padding: header (16),
/// volume ID (16), first LBA (8), block count (8), nine 32-bit fields (36),
/// label bytes (36) and a trailing reserved 64-bit field (8).
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumeRecordReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Stable 16-byte volume identifier, independent of label and order.
    pub volume_id: [u8; 16],
    /// First absolute device LBA of the partition.
    pub first_lba: u64,
    /// Partition length in logical blocks.
    pub block_count: u64,
    /// Zero-based GPT partition index.
    pub partition_index: u32,
    /// Filesystem code (`STORAGE_FS_*`).
    pub fs_type: u32,
    /// Filesystem format version reported by the enabled format handler.
    pub fs_version: u32,
    /// Mount mode (`STORAGE_MOUNT_*`).
    pub mode: u32,
    /// Highest mode granted in the volume mount grant table
    /// (`STORAGE_MOUNT_*`, or zero when no grant exists).
    pub grant_mode: u32,
    /// Encryption state (`STORAGE_ENCRYPTION_*`).
    pub encryption_state: u32,
    /// Write refusal reason (`STORAGE_REFUSAL_*`).
    pub refusal_reason: u32,
    /// Capability bits (`STORAGE_CAP_*`).
    pub capabilities: u32,
    /// Number of valid bytes in [`Self::label`].
    pub label_len: u32,
    /// Volume label or partition name bytes, zero-padded after `label_len`.
    pub label: [u8; 36],
    /// Reserved, zero.
    pub reserved: u64,
}

/// Per-volume flush request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FlushVolumeRequest {
    /// Common request header with [`STORAGE_OP_FLUSH_VOLUME`].
    pub header: StorageRequestHeader,
    /// Zero-based volume index.
    pub volume_index: u32,
    /// Reserved, zero.
    pub reserved: u32,
}

/// Safe unmount request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnmountRequest {
    /// Common request header with [`STORAGE_OP_UNMOUNT`].
    pub header: StorageRequestHeader,
    /// Zero-based volume index.
    pub volume_index: u32,
    /// Zero, or [`STORAGE_UNMOUNT_FLAG_FORCE`] to flush and then invalidate
    /// open handles on this volume. Any other bit is rejected.
    pub flags: u32,
}

/// Enumeration request for every discovered volume slot.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumeEnumerateRequest {
    /// Common request header with [`STORAGE_OP_VOLUME_ENUMERATE`].
    pub header: StorageRequestHeader,
}

/// One enumerated volume slot, mounted or unmounted.
///
/// The field layout is 96 bytes with no padding: 16-byte volume ID, two
/// 64-bit geometry fields, six 32-bit fields, a 36-byte label and a 32-bit
/// trailing reserved field. An unmounted tombstone keeps its volume ID,
/// geometry, filesystem type and label, reports `mode = STORAGE_MOUNT_NONE`,
/// `mounted = 0`, `refusal_reason = STORAGE_REFUSAL_UNMOUNTED` and zero
/// capabilities.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumeEnumEntry {
    /// Stable 16-byte volume identifier.
    pub volume_id: [u8; 16],
    /// First absolute device LBA of the partition.
    pub first_lba: u64,
    /// Partition length in logical blocks.
    pub block_count: u64,
    /// Zero-based GPT partition index.
    pub partition_index: u32,
    /// Filesystem code (`STORAGE_FS_*`).
    pub fs_type: u32,
    /// Mount mode (`STORAGE_MOUNT_*`, or `STORAGE_MOUNT_NONE` if unmounted).
    pub mode: u32,
    /// Refusal reason (`STORAGE_REFUSAL_*`).
    pub refusal_reason: u32,
    /// One when the volume is currently mounted, zero for a tombstone.
    pub mounted: u32,
    /// Number of valid bytes in [`Self::label`].
    pub label_len: u32,
    /// Volume label or partition name bytes, zero-padded after `label_len`.
    pub label: [u8; 36],
    /// Reserved, zero.
    pub reserved: u32,
}

/// Enumeration reply for all volume slots.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VolumeEnumerateReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Number of valid entries in [`Self::entries`].
    pub count: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// Volume slots; entries after `count` are zero.
    pub entries: [VolumeEnumEntry; MAX_STORAGE_VOLUMES],
}

/// Partition-state enumeration request.
///
/// `start_index` is the zero-based ordinal in the validated partition list.
/// `max_entries` is clamped to [`MAX_PARTITION_ENUM_ENTRIES`]; zero returns no
/// entries, reports the total count, and leaves `next_index` at `start_index`
/// when `start_index < total` (or `total` when past the end).
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PartitionEnumerateRequest {
    /// Common request header with [`STORAGE_OP_PARTITION_ENUMERATE`].
    pub header: StorageRequestHeader,
    /// First partition ordinal to return.
    pub start_index: u32,
    /// Maximum entries requested.
    pub max_entries: u32,
}

/// One discovered partition with distinct discovery, validation and mount
/// state.
///
/// The field layout is 112 bytes with no padding: 16-byte derived volume ID,
/// two 64-bit geometry fields, eight 32-bit fields, a 36-byte partition name,
/// 4 bytes of alignment padding and a trailing 64-bit reserved field.
/// `detected_fs_type` is an untrusted signature hint; `fs_type` is non-zero
/// only after metadata validation. `volume_index` is the mount-slot index or
/// [`STORAGE_VOLUME_INDEX_NONE`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PartitionEnumEntry {
    /// Discovery-derived stable 16-byte volume identifier.
    pub volume_id: [u8; 16],
    /// First absolute device LBA.
    pub first_lba: u64,
    /// Partition length in logical blocks.
    pub block_count: u64,
    /// Original zero-based GPT partition index.
    pub partition_index: u32,
    /// Mount-slot index, or [`STORAGE_VOLUME_INDEX_NONE`].
    pub volume_index: u32,
    /// `STORAGE_PARTITION_*` state bits.
    pub state_bits: u32,
    /// Validated filesystem code, or zero before metadata validation.
    pub fs_type: u32,
    /// Untrusted signature-detection hint, or zero when no signature matched.
    pub detected_fs_type: u32,
    /// Current mount mode (`STORAGE_MOUNT_*`), or zero when not mounted.
    pub mount_mode: u32,
    /// Refusal or failure code (`STORAGE_REFUSAL_*`).
    pub refusal_reason: u32,
    /// Number of valid bytes in [`Self::label`].
    pub label_len: u32,
    /// Partition name bytes, zero-padded after `label_len`.
    pub label: [u8; 36],
    /// Reserved, zero.
    pub reserved: u64,
}

/// Per-volume mount-grant mutation request.
///
/// The record is 40 bytes with no implicit padding: the 16-byte header and
/// six 32-bit fields. `volume_index` names the live mount slot. `action` is
/// [`STORAGE_GRANT_ACTION_SET`] or [`STORAGE_GRANT_ACTION_REVOKE`]. `uid` must
/// be non-zero. For `SET`, `mode` is [`STORAGE_MOUNT_READ_ONLY`] or
/// [`STORAGE_MOUNT_READ_WRITE`] and `can_edit_label` must be zero or one. For
/// `REVOKE`, both must be zero. `reserved` must be zero.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MountGrantRequest {
    /// Common request header with [`STORAGE_OP_MOUNT_GRANT`].
    pub header: StorageRequestHeader,
    /// Zero-based live volume index.
    pub volume_index: u32,
    /// Mutation action (`STORAGE_GRANT_ACTION_*`).
    pub action: u32,
    /// Local user identifier, non-zero.
    pub uid: u32,
    /// Requested mode for `SET` (`STORAGE_MOUNT_*`), zero for `REVOKE`.
    pub mode: u32,
    /// One to allow label editing, zero otherwise; zero for `REVOKE`.
    pub can_edit_label: u32,
    /// Reserved, must be zero.
    pub reserved: u32,
}

impl PartitionEnumEntry {
    /// Zero placeholder used for unused entries after `count`.
    pub const EMPTY: Self = Self {
        volume_id: [0; 16],
        first_lba: 0,
        block_count: 0,
        partition_index: 0,
        volume_index: 0,
        state_bits: 0,
        fs_type: 0,
        detected_fs_type: 0,
        mount_mode: 0,
        refusal_reason: 0,
        label_len: 0,
        label: [0; 36],
        reserved: 0,
    };
}

/// Partition-state enumeration reply page.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PartitionEnumerateReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Total validated partition count.
    pub total: u32,
    /// Number of valid entries in [`Self::entries`].
    pub count: u32,
    /// Ordinal to pass as `start_index` for the next page.
    pub next_index: u32,
    /// Reserved, zero.
    pub reserved: u32,
    /// Returned partition records; entries after `count` are zero.
    pub entries: [PartitionEnumEntry; MAX_PARTITION_ENUM_ENTRIES],
}

/// Paged directory-listing request with an opaque continuation token.
///
/// A zero `token` starts at the first entry. A non-zero token must match the
/// single-use token issued by the previous reply for this same directory
/// handle; an old, forged or foreign token returns `STATUS_STALE_CONTINUATION`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListDirV2Request {
    /// Common request header with [`STORAGE_OP_LIST_DIR_V2`].
    pub header: StorageRequestHeader,
    /// Directory handle from [`OpenDirReply`].
    pub dir_handle: u64,
    /// Zero to start, or the previous reply's `next_token`.
    pub token: u64,
    /// Maximum entries requested; values above 4 are clamped; zero is
    /// rejected with `STATUS_INVALID_ARGUMENT`.
    pub max_entries: u32,
    /// Reserved, must be zero.
    pub reserved: u32,
}

/// Paged directory-listing reply.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListDirV2Reply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Number of valid entries in [`Self::entries`].
    pub count: u32,
    /// One when more entries may follow, zero at the end of the directory.
    pub has_more: u32,
    /// Non-zero single-use token for the next page.
    pub next_token: u64,
    /// Returned entries; entries after `count` are zero. The `cookie` field
    /// carries the low 32 bits of `next_token` for legacy clients.
    pub entries: [DirEntry; MAX_DIR_ENTRIES_PER_REPLY],
}

/// Storage-service measurement request.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageStatsRequest {
    /// Common request header with [`STORAGE_OP_STORAGE_STATS`].
    pub header: StorageRequestHeader,
}

/// Bounded storage-service resource measurements.
///
/// The field layout is 96 bytes with no padding: the 16-byte header and twenty
/// 32-bit fields. Counters are updated on the single service task. The stack
/// value is a sampled low-water measurement (lower bound), not a painted-stack
/// exact maximum.
#[repr(C)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StorageStatsReply {
    /// Common reply header.
    pub header: StorageReplyHeader,
    /// Configured service stack size in bytes.
    pub stack_limit_bytes: u32,
    /// Largest sampled stack use since service start in bytes.
    pub stack_high_water_bytes: u32,
    /// Accounted static table bytes.
    pub static_table_budget_bytes: u32,
    /// Static table budget limit in bytes.
    pub static_table_limit_bytes: u32,
    /// Directory cache bytes currently reserved (zero after streaming).
    pub directory_cache_bytes: u32,
    /// Directory cache byte limit.
    pub directory_cache_limit_bytes: u32,
    /// Peak directory cache entries used.
    pub directory_cache_peak_entries: u32,
    /// Peak directory cache bytes used.
    pub directory_cache_peak_bytes: u32,
    /// Request buffer bytes.
    pub request_buffer_bytes: u32,
    /// Largest fixed reply record size in bytes.
    pub largest_reply_record_bytes: u32,
    /// Open-file table limit.
    pub open_file_limit: u32,
    /// Peak live open-file slots.
    pub open_file_peak: u32,
    /// Open-directory table limit.
    pub open_dir_limit: u32,
    /// Peak live open-directory slots.
    pub open_dir_peak: u32,
    /// Volume slot limit.
    pub volume_limit: u32,
    /// Current volume slot count, including tombstones.
    pub volume_count: u32,
    /// Partition table capacity.
    pub partition_limit: u32,
    /// Validated partition count.
    pub partition_count: u32,
    /// Number of stack samples taken.
    pub stack_samples: u32,
    /// Reserved, zero.
    pub reserved: u32,
}

/// Returns true when `opcode` is one of the defined storage operations.
pub const fn is_known_opcode(opcode: u32) -> bool {
    matches!(
        opcode,
        STORAGE_OP_VOLUMES
            | STORAGE_OP_MOUNT_INFO
            | STORAGE_OP_OPEN_DIR
            | STORAGE_OP_LIST_DIR
            | STORAGE_OP_STAT
            | STORAGE_OP_OPEN
            | STORAGE_OP_READ
            | STORAGE_OP_CLOSE
            | STORAGE_OP_CLOSE_DIR
            | STORAGE_OP_OPEN_WRITE
            | STORAGE_OP_WRITE
            | STORAGE_OP_READ_BIG
            | STORAGE_OP_TRUNCATE
            | STORAGE_OP_CREATE
            | STORAGE_OP_MKDIR
            | STORAGE_OP_REMOVE
            | STORAGE_OP_RENAME
            | STORAGE_OP_FLUSH
            | STORAGE_OP_VOLUME_RECORD
            | STORAGE_OP_FLUSH_VOLUME
            | STORAGE_OP_UNMOUNT
            | STORAGE_OP_VOLUME_ENUMERATE
            | STORAGE_OP_PARTITION_ENUMERATE
            | STORAGE_OP_LIST_DIR_V2
            | STORAGE_OP_STORAGE_STATS
            | STORAGE_OP_MOUNT_GRANT
    )
}

/// Returns true when the fixed payload record fits one bounded IPC message.
pub const fn fits_ipc_payload(record_bytes: usize) -> bool {
    record_bytes <= MAX_IPC_PAYLOAD_BYTES
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::size_of;

    #[test]
    fn fixed_headers_have_the_documented_sizes() {
        assert_eq!(size_of::<StorageRequestHeader>(), 16);
        assert_eq!(size_of::<StorageReplyHeader>(), 16);
        assert_eq!(size_of::<crate::ResponseHeader>(), 8);
        assert_eq!(ABI_RECORD_VERSION, 1);
    }

    #[test]
    fn volume_info_is_64_bytes_without_padding() {
        assert_eq!(size_of::<VolumeInfo>(), 64);
        assert_eq!(size_of::<VolumesRequest>(), 16);
        assert_eq!(size_of::<VolumesReply>(), 16 + 8 + 5 * 64);
    }

    #[test]
    fn directory_entry_is_88_bytes_and_replies_are_bounded() {
        assert_eq!(size_of::<DirEntry>(), 88);
        assert_eq!(size_of::<ListDirRequest>(), 32);
        assert_eq!(size_of::<ListDirReply>(), 16 + 8 + 4 * 88);
        assert_eq!(
            size_of::<ListDirReply>(),
            16 + 8 + MAX_DIR_ENTRIES_PER_REPLY * 88
        );
    }

    #[test]
    fn every_storage_record_fits_one_bounded_ipc_payload() {
        let records = [
            size_of::<VolumesRequest>(),
            size_of::<VolumesReply>(),
            size_of::<MountInfoRequest>(),
            size_of::<MountInfoReply>(),
            size_of::<OpenDirRequest>(),
            size_of::<OpenDirReply>(),
            size_of::<ListDirRequest>(),
            size_of::<ListDirReply>(),
            size_of::<StatRequest>(),
            size_of::<StatReply>(),
            size_of::<OpenFileRequest>(),
            size_of::<OpenFileReply>(),
            size_of::<ReadFileRequest>(),
            size_of::<ReadFileReply>(),
            size_of::<CloseFileRequest>(),
            size_of::<CloseFileReply>(),
            size_of::<CloseDirRequest>(),
            size_of::<CloseDirReply>(),
            size_of::<OpenWriteRequest>(),
            size_of::<OpenWriteReply>(),
            size_of::<WriteFileRequest>(),
            size_of::<WriteFileReply>(),
            size_of::<ReadBigRequest>(),
            size_of::<ReadBigReply>(),
            size_of::<TruncateFileRequest>(),
            size_of::<TruncateFileReply>(),
            size_of::<FileOpReply>(),
            size_of::<CreateRequest>(),
            size_of::<RemoveRequest>(),
            size_of::<RenameRequest>(),
            size_of::<FlushRequest>(),
            size_of::<VolumeRecordRequest>(),
            size_of::<VolumeRecordReply>(),
            size_of::<FlushVolumeRequest>(),
            size_of::<UnmountRequest>(),
            size_of::<VolumeEnumerateRequest>(),
            size_of::<VolumeEnumerateReply>(),
            size_of::<PartitionEnumerateRequest>(),
            size_of::<PartitionEnumerateReply>(),
            size_of::<ListDirV2Request>(),
            size_of::<ListDirV2Reply>(),
            size_of::<StorageStatsRequest>(),
            size_of::<StorageStatsReply>(),
        ];

        for bytes in records {
            assert!(
                bytes <= MAX_IPC_PAYLOAD_BYTES,
                "record size {bytes} exceeds IPC limit"
            );
            assert!(fits_ipc_payload(bytes));
        }
    }

    #[test]
    fn documented_record_sizes_match_the_abi() {
        assert_eq!(size_of::<MountInfoRequest>(), 24);
        assert_eq!(size_of::<MountInfoReply>(), 56);
        assert_eq!(size_of::<OpenDirRequest>(), 152);
        assert_eq!(size_of::<OpenDirReply>(), 32);
        assert_eq!(size_of::<StatRequest>(), 152);
        assert_eq!(size_of::<StatReply>(), 40);
        assert_eq!(size_of::<OpenFileRequest>(), 152);
        assert_eq!(size_of::<OpenFileReply>(), 32);
        assert_eq!(size_of::<ReadFileRequest>(), 40);
        assert_eq!(size_of::<ReadFileReply>(), 280);
        assert_eq!(size_of::<CloseFileRequest>(), 24);
        assert_eq!(size_of::<CloseFileReply>(), 24);
        assert_eq!(size_of::<CloseDirRequest>(), 24);
        assert_eq!(size_of::<CloseDirReply>(), 24);
        assert_eq!(MAX_STORAGE_PATH_BYTES, 128);
        assert_eq!(MAX_STORAGE_NAME_BYTES, 64);
        assert_eq!(MAX_STORAGE_READ_CHUNK_BYTES, 256);
        assert_eq!(MAX_DIR_ENTRIES_PER_REPLY, 4);
        assert_eq!(MAX_STORAGE_DATA_CHUNK_BYTES, 4096);
        assert_eq!(size_of::<OpenWriteRequest>(), 164);
        assert_eq!(size_of::<OpenWriteReply>(), 32);
        assert_eq!(size_of::<WriteFileRequest>(), 4136);
        assert_eq!(size_of::<WriteFileReply>(), 24);
        assert_eq!(size_of::<ReadBigRequest>(), 40);
        assert_eq!(size_of::<ReadBigReply>(), 4120);
        assert_eq!(size_of::<TruncateFileRequest>(), 32);
        assert_eq!(size_of::<TruncateFileReply>(), 24);
        assert_eq!(size_of::<FileOpReply>(), 24);
        assert_eq!(size_of::<CreateRequest>(), 152);
        assert_eq!(size_of::<RemoveRequest>(), 160);
        assert_eq!(size_of::<RenameRequest>(), 288);
        assert_eq!(size_of::<FlushRequest>(), 16);
        assert_eq!(size_of::<VolumeRecordRequest>(), 24);
        assert_eq!(size_of::<VolumeRecordReply>(), 128);
        assert_eq!(size_of::<VolumeEnumerateRequest>(), 16);
        assert_eq!(size_of::<VolumeEnumEntry>(), 96);
        assert_eq!(size_of::<VolumeEnumerateReply>(), 16 + 8 + 5 * 96);
        assert!(is_known_opcode(STORAGE_OP_VOLUME_RECORD));
        assert!(is_known_opcode(STORAGE_OP_FLUSH_VOLUME));
        assert!(is_known_opcode(STORAGE_OP_UNMOUNT));
        assert!(is_known_opcode(STORAGE_OP_VOLUME_ENUMERATE));
        assert!(is_known_opcode(STORAGE_OP_PARTITION_ENUMERATE));
        assert!(is_known_opcode(STORAGE_OP_LIST_DIR_V2));
        assert!(is_known_opcode(STORAGE_OP_STORAGE_STATS));
        assert!(is_known_opcode(STORAGE_OP_MOUNT_GRANT));
        assert_eq!(size_of::<MountGrantRequest>(), 40);
        assert_eq!(STORAGE_GRANT_ACTION_SET, 0);
        assert_eq!(STORAGE_GRANT_ACTION_REVOKE, 1);
        assert!(!is_known_opcode(27));
        assert_eq!(size_of::<PartitionEnumerateRequest>(), 24);
        assert_eq!(size_of::<PartitionEnumEntry>(), 112);
        assert_eq!(
            size_of::<PartitionEnumerateReply>(),
            16 + 16 + MAX_PARTITION_ENUM_ENTRIES * 112
        );
        assert_eq!(size_of::<ListDirV2Request>(), 40);
        assert_eq!(
            size_of::<ListDirV2Reply>(),
            32 + MAX_DIR_ENTRIES_PER_REPLY * 88
        );
        assert_eq!(size_of::<StorageStatsRequest>(), 16);
        assert_eq!(size_of::<StorageStatsReply>(), 96);
        assert_eq!(STORAGE_REFUSAL_MOUNT_FAILED, 14);
        assert_eq!(STORAGE_REFUSAL_DUPLICATE_ID, 15);
        assert_eq!(STORAGE_REFUSAL_SLOT_LIMIT, 16);
        assert_eq!(STORAGE_PARTITION_DISCOVERED, 1);
        assert_eq!(STORAGE_PARTITION_FORMAT_DISABLED, 1 << 12);
        assert_eq!(STORAGE_VOLUME_INDEX_NONE, 0xffff_ffff);
        assert_eq!(MAX_PARTITION_ENUM_ENTRIES, 64);
        assert_eq!(size_of::<FlushVolumeRequest>(), 24);
        assert_eq!(size_of::<UnmountRequest>(), 24);
        assert_eq!(STORAGE_MOUNT_READ_ONLY, 1);
        assert_eq!(STORAGE_MOUNT_READ_WRITE, 2);
        assert_eq!(STORAGE_REFUSAL_NONE, 0);
        assert_eq!(STORAGE_REFUSAL_UNMOUNTED, 13);
        assert_eq!(STORAGE_CAP_READ, 1);
        assert_eq!(STORAGE_CAP_DETAILS, 1 << 6);
        assert_eq!(STORAGE_UNMOUNT_FLAG_FORCE, 1);
    }

    #[test]
    fn volume_record_offsets_match_the_fixed_layout() {
        let reply = VolumeRecordReply {
            header: StorageReplyHeader::new(1, STATUS_OK, 0),
            volume_id: [0; 16],
            first_lba: 0,
            block_count: 0,
            partition_index: 0,
            fs_type: 0,
            fs_version: 0,
            mode: 0,
            grant_mode: 0,
            encryption_state: 0,
            refusal_reason: 0,
            capabilities: 0,
            label_len: 0,
            label: [0; 36],
            reserved: 0,
        };
        let base = core::ptr::addr_of!(reply) as usize;
        assert_eq!(core::ptr::addr_of!(reply.volume_id) as usize - base, 16);
        assert_eq!(core::ptr::addr_of!(reply.first_lba) as usize - base, 32);
        assert_eq!(core::ptr::addr_of!(reply.block_count) as usize - base, 40);
        assert_eq!(
            core::ptr::addr_of!(reply.partition_index) as usize - base,
            48
        );
        assert_eq!(core::ptr::addr_of!(reply.fs_type) as usize - base, 52);
        assert_eq!(core::ptr::addr_of!(reply.fs_version) as usize - base, 56);
        assert_eq!(core::ptr::addr_of!(reply.mode) as usize - base, 60);
        assert_eq!(core::ptr::addr_of!(reply.grant_mode) as usize - base, 64);
        assert_eq!(
            core::ptr::addr_of!(reply.encryption_state) as usize - base,
            68
        );
        assert_eq!(
            core::ptr::addr_of!(reply.refusal_reason) as usize - base,
            72
        );
        assert_eq!(core::ptr::addr_of!(reply.capabilities) as usize - base, 76);
        assert_eq!(core::ptr::addr_of!(reply.label_len) as usize - base, 80);
        assert_eq!(core::ptr::addr_of!(reply.label) as usize - base, 84);
        assert_eq!(core::ptr::addr_of!(reply.reserved) as usize - base, 120);
    }

    #[test]
    fn header_constructors_set_version_and_status() {
        let request = StorageRequestHeader::new(STORAGE_OP_STAT, 7);
        assert_eq!(request.version, ABI_RECORD_VERSION);
        assert_eq!(request.opcode, STORAGE_OP_STAT);
        assert_eq!(request.sequence, 7);
        assert_eq!(request.reserved, 0);

        let reply = StorageReplyHeader::new(7, crate::STATUS_NOT_FOUND, 0);
        assert_eq!(reply.version, ABI_RECORD_VERSION);
        assert_eq!(reply.status, crate::STATUS_NOT_FOUND);
        assert_eq!(reply.sequence, 7);

        let ok = StorageReplyHeader::ok(9, size_of::<StatReply>() as u32);
        assert_eq!(ok.status, STATUS_OK);
        assert_eq!(ok.sequence, 9);
        assert_eq!(ok.payload_len, (size_of::<StatReply>() - 16) as u32);
    }

    #[test]
    fn opcodes_are_distinct_and_recognized() {
        let opcodes = [
            STORAGE_OP_VOLUMES,
            STORAGE_OP_MOUNT_INFO,
            STORAGE_OP_OPEN_DIR,
            STORAGE_OP_LIST_DIR,
            STORAGE_OP_STAT,
            STORAGE_OP_OPEN,
            STORAGE_OP_READ,
            STORAGE_OP_CLOSE,
            STORAGE_OP_CLOSE_DIR,
            STORAGE_OP_OPEN_WRITE,
            STORAGE_OP_WRITE,
            STORAGE_OP_READ_BIG,
            STORAGE_OP_TRUNCATE,
            STORAGE_OP_CREATE,
            STORAGE_OP_MKDIR,
            STORAGE_OP_REMOVE,
            STORAGE_OP_RENAME,
            STORAGE_OP_FLUSH,
            STORAGE_OP_VOLUME_RECORD,
            STORAGE_OP_FLUSH_VOLUME,
            STORAGE_OP_UNMOUNT,
            STORAGE_OP_VOLUME_ENUMERATE,
            STORAGE_OP_PARTITION_ENUMERATE,
            STORAGE_OP_LIST_DIR_V2,
            STORAGE_OP_STORAGE_STATS,
            STORAGE_OP_MOUNT_GRANT,
        ];

        for (index, first) in opcodes.iter().enumerate() {
            assert!(is_known_opcode(*first));
            for second in &opcodes[index + 1..] {
                assert_ne!(first, second);
            }
        }

        assert!(!is_known_opcode(0));
        assert!(!is_known_opcode(99));
    }

    #[test]
    fn volume_offsets_match_the_fixed_layout() {
        let volume = VolumeInfo {
            partition_index: 1,
            fs_type: crate::STORAGE_FS_FAT16,
            first_lba: 2,
            block_count: 3,
            writable: 0,
            name: [0; 36],
        };
        let base = core::ptr::addr_of!(volume) as usize;

        assert_eq!(
            core::ptr::addr_of!(volume.partition_index) as usize - base,
            0
        );
        assert_eq!(core::ptr::addr_of!(volume.fs_type) as usize - base, 4);
        assert_eq!(core::ptr::addr_of!(volume.first_lba) as usize - base, 8);
        assert_eq!(core::ptr::addr_of!(volume.block_count) as usize - base, 16);
        assert_eq!(core::ptr::addr_of!(volume.writable) as usize - base, 24);
        assert_eq!(core::ptr::addr_of!(volume.name) as usize - base, 28);
    }

    #[test]
    fn dir_entry_offsets_match_the_fixed_layout() {
        let entry = DirEntry {
            name_len: 1,
            is_dir: 0,
            size: 2,
            cookie: 3,
            reserved: 0,
            name: [0; MAX_STORAGE_NAME_BYTES],
        };
        let base = core::ptr::addr_of!(entry) as usize;

        assert_eq!(core::ptr::addr_of!(entry.name_len) as usize - base, 0);
        assert_eq!(core::ptr::addr_of!(entry.is_dir) as usize - base, 4);
        assert_eq!(core::ptr::addr_of!(entry.size) as usize - base, 8);
        assert_eq!(core::ptr::addr_of!(entry.cookie) as usize - base, 16);
        assert_eq!(core::ptr::addr_of!(entry.reserved) as usize - base, 20);
        assert_eq!(core::ptr::addr_of!(entry.name) as usize - base, 24);
    }
}
