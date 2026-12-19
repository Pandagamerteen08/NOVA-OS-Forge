//! Versioned client protocol for the trusted read-only storage service.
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

/// Filesystem code for a bounded native NovaFS volume.
pub const STORAGE_FS_NOVAFS: u32 = 4;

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
    /// [`MAX_DIR_ENTRIES_PER_REPLY`] are clamped by the service.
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
