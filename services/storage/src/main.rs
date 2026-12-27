//! Trusted ring-3 storage and filesystem service.
//!
//! The service owns GPT discovery, FAT12/16/32 and bounded NovaFS mounts,
//! path validation and the file and directory handle namespace. It reaches
//! the disk only through the kernel-granted block-device capability and
//! serves clients over one synchronous IPC endpoint. Protocol v1 read-only
//! requests remain compatible; protocol v2 adds bounded 4 KiB reads/writes
//! and path mutations on writable mounts. Read-only FAT12/16 mounts and a
//! read-only kernel capability reject mutations with `STATUS_NOT_SUPPORTED`.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::{MaybeUninit, size_of};
use core::panic::PanicInfo;

use nova_filesystem::authorization::{self, AuthorizationError, HandleAccessError};
use nova_filesystem::discovery::{self, PartitionOutcome};
use nova_filesystem::fat::directory::DirectorySlot;
use nova_filesystem::fat::{
    DirectoryPage, FileHandle, MountError, PathError, ReadOnlyFatMount, ResolvedPath,
};
use nova_filesystem::fat_write::{DirectoryListPage, FatWriteError, WritableFat32};
use nova_filesystem::format_registry::{self, FormatId};
use nova_filesystem::novafs::{
    Credentials, DirEntryInfo, EntryKind, FsError, MAX_DEVICE_BLOCKS, MAX_DIR_ENTRIES,
    MAX_FILE_BYTES, MountState, NovaFs,
};
use nova_filesystem::volume::{
    DeviceIdentity, EncryptionState, GrantError, MountGrant, MountLifecycle, MountMode,
    MountRecord, StorageErrorClass, VolumeIdRegistry, VolumeIdentity, VolumeIdentityInput,
    VolumeRefusal,
};
use nova_storage::fat::FatVariant;
use nova_storage::gpt::{self, MAX_PARTITIONS, PartitionEntry, PartitionList};
use nova_storage::partition::PartitionView;
use nova_storage::{BlockDevice, BlockReader, Geometry, WritableBlockDevice};
use nova_syscall::storage::{
    CloseDirReply, CloseDirRequest, CloseFileReply, CloseFileRequest, CreateRequest, DirEntry,
    FileOpReply, FlushRequest, FlushVolumeRequest, ListDirReply, ListDirRequest, ListDirV2Reply,
    ListDirV2Request, MAX_DIR_ENTRIES_PER_REPLY, MAX_PARTITION_ENUM_ENTRIES,
    MAX_STORAGE_DATA_CHUNK_BYTES, MAX_STORAGE_NAME_BYTES, MAX_STORAGE_PATH_BYTES,
    MAX_STORAGE_READ_CHUNK_BYTES, MountGrantRequest, MountInfoReply, MountInfoRequest,
    OpenDirReply, OpenDirRequest, OpenFileReply, OpenFileRequest, OpenWriteReply, OpenWriteRequest,
    PartitionEnumEntry, PartitionEnumerateReply, PartitionEnumerateRequest, ReadBigReply,
    ReadBigRequest, ReadFileReply, ReadFileRequest, RemoveRequest, RenameRequest,
    STORAGE_GRANT_ACTION_REVOKE, STORAGE_GRANT_ACTION_SET, STORAGE_MOUNT_READ_ONLY,
    STORAGE_MOUNT_READ_WRITE, STORAGE_OP_CLOSE, STORAGE_OP_CLOSE_DIR, STORAGE_OP_CREATE,
    STORAGE_OP_FLUSH, STORAGE_OP_FLUSH_VOLUME, STORAGE_OP_LIST_DIR, STORAGE_OP_LIST_DIR_V2,
    STORAGE_OP_MKDIR, STORAGE_OP_MOUNT_GRANT, STORAGE_OP_MOUNT_INFO, STORAGE_OP_OPEN,
    STORAGE_OP_OPEN_DIR, STORAGE_OP_OPEN_WRITE, STORAGE_OP_PARTITION_ENUMERATE, STORAGE_OP_READ,
    STORAGE_OP_READ_BIG, STORAGE_OP_REMOVE, STORAGE_OP_RENAME, STORAGE_OP_STAT,
    STORAGE_OP_STORAGE_STATS, STORAGE_OP_TRUNCATE, STORAGE_OP_UNMOUNT, STORAGE_OP_VOLUME_ENUMERATE,
    STORAGE_OP_VOLUME_RECORD, STORAGE_OP_VOLUMES, STORAGE_OP_WRITE, STORAGE_PARTITION_DISCOVERED,
    STORAGE_PARTITION_DUPLICATE_ID, STORAGE_PARTITION_FORMAT_DISABLED,
    STORAGE_PARTITION_FORMAT_RECOGNIZED, STORAGE_PARTITION_FORMAT_SUPPORTED,
    STORAGE_PARTITION_METADATA_VALIDATED, STORAGE_PARTITION_MOUNT_FAILED,
    STORAGE_PARTITION_MOUNT_PERMITTED, STORAGE_PARTITION_MOUNT_REFUSED,
    STORAGE_PARTITION_MOUNTED_RO, STORAGE_PARTITION_MOUNTED_RW,
    STORAGE_PARTITION_SIGNATURE_DETECTED, STORAGE_PARTITION_TABLE_VALIDATED,
    STORAGE_REFUSAL_DAMAGED, STORAGE_REFUSAL_DUPLICATE_ID, STORAGE_REFUSAL_MOUNT_FAILED,
    STORAGE_REFUSAL_NONE, STORAGE_REFUSAL_SLOT_LIMIT, STORAGE_REFUSAL_UNMOUNTED,
    STORAGE_REFUSAL_UNRECOGNIZED, STORAGE_REFUSAL_UNSUPPORTED_FORMAT,
    STORAGE_UNMOUNT_FLAG_FORCE, STORAGE_VOLUME_INDEX_NONE, StatReply, StatRequest,
    StorageReplyHeader, StorageRequestHeader, StorageStatsReply, StorageStatsRequest,
    TruncateFileReply, TruncateFileRequest, UnmountRequest, VolumeEnumEntry, VolumeEnumerateReply,
    VolumeEnumerateRequest, VolumeInfo, VolumeRecordReply, VolumeRecordRequest, VolumesReply,
    VolumesRequest, WriteFileReply, WriteFileRequest,
};
use nova_syscall::{
    ABI_RECORD_VERSION, BlockFlushRequest, BlockFlushResponse, BlockInfoRequest, BlockInfoResponse,
    BlockReadRequest, BlockReadResponse, BlockWriteRequest, BlockWriteResponse, CallerIdentity,
    HandleInfoRequest, HandleInfoResponse, IdentityVerifyRequest, IdentityVerifyResponse,
    IpcCancelRequest, IpcCancelResponse, IpcReceiveIdentityResponse, IpcReceiveRequest,
    IpcReplyRequest, IpcReplyResponse, MAX_IPC_PAYLOAD_BYTES, MAX_STORAGE_VOLUMES,
    OBJECT_TYPE_BLOCK_DEVICE, OBJECT_TYPE_ENDPOINT, RIGHT_BLOCK_INFO, RIGHT_BLOCK_READ,
    RIGHT_BLOCK_WRITE, RIGHT_RECEIVE, RecordHeader, ResponseHeader, STATUS_BUSY, STATUS_CANCELED,
    STATUS_INVALID_ARGUMENT, STATUS_INVALID_HANDLE, STATUS_IO, STATUS_IS_DIRECTORY,
    STATUS_NAME_TOO_LONG, STATUS_NO_DEVICE, STATUS_NOT_DIRECTORY, STATUS_NOT_FOUND,
    STATUS_NOT_SUPPORTED, STATUS_OK, STATUS_PATH_INVALID, STATUS_PERMISSION,
    STATUS_STALE_CONTINUATION, STATUS_STALE_HANDLE, STATUS_STALE_IDENTITY, STATUS_STATE,
    STATUS_TABLE_FULL, STATUS_TIMEOUT, STORAGE_FS_UNKNOWN, SYS_BLOCK_FLUSH, SYS_BLOCK_INFO,
    SYS_BLOCK_READ, SYS_BLOCK_WRITE, SYS_EXIT, SYS_HANDLE_INFO, SYS_IDENTITY_VERIFY,
    SYS_IPC_CANCEL, SYS_IPC_RECEIVE_IDENTITY, SYS_IPC_REPLY, SYS_WRITE, is_error,
};

const BLOCK_HANDLE: u64 = 0x0001_0001;
const ENDPOINT_HANDLE: u64 = 0x0001_0002;

const MAX_OPEN_FILES: usize = 12;
const MAX_OPEN_DIRS: usize = 8;
const MAX_RECURSIVE_ENTRIES: usize = 16;
const MAX_RECURSIVE_DEPTH: usize = 8;
const MAX_BLOCK_SYSCALL_BYTES: usize = 4096;
const MAX_PATH_COMPONENT_BYTES: usize = 64;
const MAX_PATH_COMPONENTS: usize = 16;
const MAX_PATH_BYTES_TOTAL: usize = 128;
const STATIC_TABLE_BUDGET_LIMIT: usize = 64 * 1024;
// Directory enumeration now streams directly into the bounded reply record.
// There is no service-side directory cache; the page staging lives on the
// stack inside one request handler.
const DIRECTORY_CACHE_BYTES: usize = 0;
const DIRECTORY_CACHE_BUDGET_LIMIT: usize = 0;
// Raised from 16 to 20 pages after the 2026-12-22 storage_write measurement
// sampled 51,600 B of stack use; 20 pages leave about 30 KiB of margin.
const STORAGE_STACK_LIMIT_BYTES: usize = 20 * 4096;
const LOOKUP_MAX_BYTES: usize = 4096;

/// Maps a validated caller identity to NovaFS credentials. UID 0 receives no
/// NovaFS bypass; the System principal uses the trusted service identity.
fn nova_credentials(identity: &CallerIdentity) -> Credentials {
    if identity.principal_kind == nova_syscall::PRINCIPAL_KIND_SYSTEM {
        Credentials::new(0, 0)
    } else {
        Credentials::new(identity.uid, identity.gid)
    }
}

fn authorization_status(error: AuthorizationError) -> i32 {
    let _ = error;
    STATUS_PERMISSION
}

fn handle_access_status(error: HandleAccessError) -> i32 {
    match error {
        HandleAccessError::Foreign => STATUS_PERMISSION,
        HandleAccessError::Stale => STATUS_STALE_HANDLE,
    }
}

fn mount_mode_from_protocol(code: u32) -> Option<MountMode> {
    match code {
        STORAGE_MOUNT_READ_ONLY => Some(MountMode::ReadOnly),
        STORAGE_MOUNT_READ_WRITE => Some(MountMode::ReadWrite),
        _ => None,
    }
}

const ATA_PRIMARY_DEVICE_ID: DeviceIdentity = DeviceIdentity::new(*b"nova-ata-primary");
const NOVAFS_FORMAT_VERSION: u32 = 1;

#[inline]
unsafe fn syscall4(number: u64, a: u64, b: u64, c: u64, d: u64) -> u64 {
    let result: u64;

    // Safety: the kernel syscall gate preserves callee-saved registers and
    // every caller-saved register is declared as an output.
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            inlateout("rdi") a => _,
            inlateout("rsi") b => _,
            inlateout("rdx") c => _,
            inlateout("r10") d => _,
            lateout("rcx") _,
            lateout("r8") _,
            lateout("r9") _,
            lateout("r11") _,
            options(nostack),
        );
    }

    result
}

fn write_bytes(bytes: &[u8]) {
    let mut offset = 0usize;

    while offset < bytes.len() {
        let remaining = bytes.len() - offset;
        let length = remaining.min(256);
        let pointer = unsafe { bytes.as_ptr().add(offset) } as u64;
        let result = unsafe { syscall4(SYS_WRITE, pointer, length as u64, 0, 0) };

        if is_error(result) {
            return;
        }

        offset += length;
    }
}

fn log_text(text: &str) {
    write_bytes(text.as_bytes());
}

/// Writes one complete state line in a single bounded syscall so another
/// service cannot interleave output inside a marker the harness checks.
fn append_decimal(line: &mut [u8], length: &mut usize, value: u64) -> bool {
    let mut digits = [0u8; 24];
    let mut start = digits.len();
    let mut current = value;

    if current == 0 {
        start -= 1;
        digits[start] = b'0';
    } else {
        while current > 0 {
            if start == 0 {
                return false;
            }
            start -= 1;
            digits[start] = b'0' + (current % 10) as u8;
            current /= 10;
        }
    }

    let number = &digits[start..];
    if *length + number.len() > line.len() {
        return false;
    }
    line[*length..*length + number.len()].copy_from_slice(number);
    *length += number.len();
    true
}

fn log_three_fields(prefix: &str, first: u64, middle: &str, second: i64) {
    let mut line = [0u8; 128];
    let prefix = prefix.as_bytes();
    let middle = middle.as_bytes();
    if prefix.len() > line.len() {
        return;
    }
    line[..prefix.len()].copy_from_slice(prefix);
    let mut length = prefix.len();
    if !append_decimal(&mut line, &mut length, first) {
        return;
    }
    if length + middle.len() > line.len() {
        return;
    }
    line[length..length + middle.len()].copy_from_slice(middle);
    length += middle.len();
    let negative = second < 0;
    if negative {
        if length >= line.len() {
            return;
        }
        line[length] = b'-';
        length += 1;
    }
    if !append_decimal(&mut line, &mut length, second.unsigned_abs()) {
        return;
    }
    write_bytes(&line[..length]);
}

fn log_line_number(prefix: &str, value: u64, suffix: &str) {
    let prefix = prefix.as_bytes();
    let suffix = suffix.as_bytes();
    let mut line = [0u8; 128];

    if prefix.len() + 24 + suffix.len() > line.len() {
        return;
    }

    let mut digits = [0u8; 24];
    let mut start = digits.len();
    let mut current = value;

    if current == 0 {
        start -= 1;
        digits[start] = b'0';
    } else {
        while current > 0 {
            start -= 1;
            digits[start] = b'0' + (current % 10) as u8;
            current /= 10;
        }
    }

    let number = &digits[start..];
    let mut length = 0usize;
    line[..prefix.len()].copy_from_slice(prefix);
    length += prefix.len();
    line[length..length + number.len()].copy_from_slice(number);
    length += number.len();
    line[length..length + suffix.len()].copy_from_slice(suffix);
    length += suffix.len();
    write_bytes(&line[..length]);
}

fn exit_process(code: u64) -> ! {
    let _ = unsafe { syscall4(SYS_EXIT, code, 0, 0, 0) };

    loop {
        unsafe { asm!("pause", options(nomem, nostack)) };
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[SVC] PANIC: storage service aborted\n");
    exit_process(71)
}

/// Plain-data zero value helper for fixed ABI records.
///
/// Safety: every caller uses this only for `repr(C)` records composed of
/// integers, byte arrays and other plain-data ABI records.
fn zeroed<T>() -> T {
    unsafe { core::mem::zeroed() }
}

fn read_unaligned<T: Copy>(bytes: &[u8]) -> Option<T> {
    if bytes.len() != size_of::<T>() {
        return None;
    }

    // Safety: the length was checked above and every request record is a
    // plain-data `repr(C)` value copied by the kernel.
    Some(unsafe { core::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

fn read_storage_header(bytes: &[u8]) -> Option<StorageRequestHeader> {
    if bytes.len() < size_of::<StorageRequestHeader>() {
        return None;
    }

    // Safety: at least the header size is present and the header is plain data.
    Some(unsafe { core::ptr::read_unaligned(bytes.as_ptr().cast::<StorageRequestHeader>()) })
}

fn reply_bytes(reply_handle: u64, bytes: &[u8]) -> bool {
    if reply_handle == 0 || bytes.len() > MAX_IPC_PAYLOAD_BYTES {
        return false;
    }

    let request = IpcReplyRequest {
        header: RecordHeader::new(size_of::<IpcReplyRequest>() as u32),
        flags: 0,
        reserved: 0,
        reply_handle,
        payload_ptr: bytes.as_ptr() as u64,
        payload_len: bytes.len() as u32,
        reserved2: 0,
    };
    let mut response: IpcReplyResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_IPC_REPLY,
            (&request as *const IpcReplyRequest) as u64,
            size_of::<IpcReplyRequest>() as u64,
            (&mut response as *mut IpcReplyResponse) as u64,
            size_of::<IpcReplyResponse>() as u64,
        )
    };

    !is_error(result) && response.header.status == STATUS_OK && response.delivered == 1
}

fn reply_error(reply_handle: u64, sequence: u32, status: i32) {
    let header = StorageReplyHeader::new(sequence, status, 0);

    // Safety: the header is a plain-data `repr(C)` record of 16 bytes.
    let bytes = unsafe {
        core::slice::from_raw_parts(
            (&header as *const StorageReplyHeader).cast::<u8>(),
            size_of::<StorageReplyHeader>(),
        )
    };
    let _ = reply_bytes(reply_handle, bytes);
}

fn cancel_reply(reply_handle: u64) {
    if reply_handle == 0 {
        return;
    }

    let request = IpcCancelRequest {
        header: RecordHeader::new(size_of::<IpcCancelRequest>() as u32),
        reserved: 0,
        flags: 0,
        reply_handle,
    };
    let mut response: IpcCancelResponse = zeroed();
    let _ = unsafe {
        syscall4(
            SYS_IPC_CANCEL,
            (&request as *const IpcCancelRequest) as u64,
            size_of::<IpcCancelRequest>() as u64,
            (&mut response as *mut IpcCancelResponse) as u64,
            size_of::<IpcCancelResponse>() as u64,
        )
    };
}

// ============================================================
// KERNEL BLOCK DEVICE ADAPTERS
// ============================================================

#[derive(Clone, Copy)]
struct KernelBlockDevice {
    geometry: Geometry,
    block_handle: u64,
    writable: bool,
}

impl KernelBlockDevice {
    fn read_range(&self, lba: u64, buffer: &mut [u8]) -> Result<(), i32> {
        stack_sample();
        let block_size = self.geometry.block_size();
        if buffer.len() > MAX_BLOCK_SYSCALL_BYTES
            || block_size == 0
            || buffer.len() % block_size != 0
        {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let count = buffer.len() / block_size;
        if count == 0 || count > self.geometry.max_transfer_blocks() {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let end = lba
            .checked_add(count as u64)
            .ok_or(STATUS_INVALID_ARGUMENT)?;
        if end > self.geometry.block_count() {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let request = BlockReadRequest {
            header: RecordHeader::new(size_of::<BlockReadRequest>() as u32),
            block_device_handle: self.block_handle,
            lba,
            count: count as u32,
            buffer_len: buffer.len() as u32,
            buffer_ptr: buffer.as_mut_ptr() as u64,
        };
        let mut response: BlockReadResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_BLOCK_READ,
                (&request as *const BlockReadRequest) as u64,
                size_of::<BlockReadRequest>() as u64,
                (&mut response as *mut BlockReadResponse) as u64,
                size_of::<BlockReadResponse>() as u64,
            )
        };
        if is_error(result) {
            log_text("[STORAGE] block read syscall error\n");
            return Err(STATUS_IO);
        }
        if response.header.status != STATUS_OK {
            log_line_number(
                "[STORAGE] block read status ",
                response.header.status as u64,
                "\n",
            );
            return Err(response.header.status);
        }
        Ok(())
    }

    fn write_range(&self, lba: u64, buffer: &[u8]) -> Result<(), i32> {
        stack_sample();
        if !self.writable {
            return Err(STATUS_NOT_SUPPORTED);
        }
        let block_size = self.geometry.block_size();
        if buffer.len() > MAX_BLOCK_SYSCALL_BYTES
            || block_size == 0
            || buffer.len() % block_size != 0
        {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let count = buffer.len() / block_size;
        if count == 0 || count > self.geometry.max_transfer_blocks() {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let end = lba
            .checked_add(count as u64)
            .ok_or(STATUS_INVALID_ARGUMENT)?;
        if end > self.geometry.block_count() {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let request = BlockWriteRequest {
            header: RecordHeader::new(size_of::<BlockWriteRequest>() as u32),
            block_device_handle: self.block_handle,
            lba,
            count: count as u32,
            buffer_len: buffer.len() as u32,
            buffer_ptr: buffer.as_ptr() as u64,
        };
        let mut response: BlockWriteResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_BLOCK_WRITE,
                (&request as *const BlockWriteRequest) as u64,
                size_of::<BlockWriteRequest>() as u64,
                (&mut response as *mut BlockWriteResponse) as u64,
                size_of::<BlockWriteResponse>() as u64,
            )
        };
        if is_error(result) {
            log_text("[STORAGE] block write syscall error\n");
            return Err(STATUS_IO);
        }
        if response.header.status != STATUS_OK {
            log_line_number(
                "[STORAGE] block write status ",
                response.header.status as u64,
                "\n",
            );
            return Err(response.header.status);
        }
        Ok(())
    }

    fn flush(&self) -> Result<(), i32> {
        stack_sample();
        if !self.writable {
            return Ok(());
        }
        let request = BlockFlushRequest {
            header: RecordHeader::new(size_of::<BlockFlushRequest>() as u32),
            block_device_handle: self.block_handle,
        };
        let mut response: BlockFlushResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_BLOCK_FLUSH,
                (&request as *const BlockFlushRequest) as u64,
                size_of::<BlockFlushRequest>() as u64,
                (&mut response as *mut BlockFlushResponse) as u64,
                size_of::<BlockFlushResponse>() as u64,
            )
        };
        if is_error(result) {
            log_text("[STORAGE] block flush syscall error\n");
            return Err(STATUS_IO);
        }
        if response.header.status != STATUS_OK {
            log_line_number(
                "[STORAGE] block flush status ",
                response.header.status as u64,
                "\n",
            );
            return Err(response.header.status);
        }
        Ok(())
    }
}

impl BlockDevice for KernelBlockDevice {
    type Error = i32;

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        if buffer.len() != self.geometry.block_size() {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        self.read_range(lba, buffer)
    }
}

impl WritableBlockDevice for KernelBlockDevice {
    fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error> {
        if buffer.len() != self.geometry.block_size() {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        self.write_range(lba, buffer)
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        KernelBlockDevice::flush(self)
    }
}

/// Bounded writable view over one validated GPT partition.
#[derive(Clone, Copy)]
struct PartitionDevice {
    block: KernelBlockDevice,
    first_lba: u64,
    geometry: Geometry,
}

impl PartitionDevice {
    fn from_entry(block: KernelBlockDevice, entry: &PartitionEntry) -> Option<Self> {
        let bounds = block.geometry.block_count();
        if entry.first_lba() < 2 || entry.block_count() == 0 || entry.last_lba() >= bounds {
            return None;
        }
        let geometry = Geometry::new(
            block.geometry.block_size(),
            entry.block_count(),
            block.geometry.max_transfer_blocks(),
            1,
        )
        .ok()?;
        Some(Self {
            block,
            first_lba: entry.first_lba(),
            geometry,
        })
    }

    fn absolute(&self, lba: u64) -> Option<u64> {
        if lba >= self.geometry.block_count() {
            return None;
        }
        self.first_lba.checked_add(lba)
    }
}

impl BlockDevice for PartitionDevice {
    type Error = i32;

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        if buffer.len() != self.geometry.block_size() {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let absolute = self.absolute(lba).ok_or(STATUS_INVALID_ARGUMENT)?;
        self.block.read_range(absolute, buffer)
    }
}

impl WritableBlockDevice for PartitionDevice {
    fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error> {
        if buffer.len() != self.geometry.block_size() {
            return Err(STATUS_INVALID_ARGUMENT);
        }
        let absolute = self.absolute(lba).ok_or(STATUS_INVALID_ARGUMENT)?;
        self.block.write_range(absolute, buffer)
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.block.flush()
    }
}

/// 4 KiB block view over a bounded prefix of one GPT partition for NovaFS.
#[derive(Clone, Copy)]
struct NovaPartitionDevice {
    block: KernelBlockDevice,
    first_lba: u64,
    block_count: u32,
    sectors_per_block: usize,
    writable: bool,
}

impl NovaPartitionDevice {
    fn from_entry(block: KernelBlockDevice, entry: &PartitionEntry) -> Option<Self> {
        let block_size = block.geometry.block_size();
        if block_size == 0 || block_size > 4096 || 4096 % block_size != 0 {
            return None;
        }
        let sectors_per_block = 4096 / block_size;
        let partition_blocks = entry.block_count();
        if entry.first_lba() < 2
            || partition_blocks < 8 * sectors_per_block as u64
            || entry.last_lba() >= block.geometry.block_count()
        {
            return None;
        }
        let total_4k = partition_blocks / sectors_per_block as u64;
        let bounded = total_4k.min(u64::from(MAX_DEVICE_BLOCKS)) as u32;
        if bounded < 8 {
            return None;
        }
        Some(Self {
            block,
            first_lba: entry.first_lba(),
            block_count: bounded,
            sectors_per_block,
            writable: block.writable,
        })
    }

    fn locate(&self, index: u32) -> Option<u64> {
        if index >= self.block_count {
            return None;
        }
        self.first_lba
            .checked_add(u64::from(index).checked_mul(self.sectors_per_block as u64)?)
    }
}

impl nova_filesystem::novafs::BlockDevice for NovaPartitionDevice {
    fn block_count(&self) -> u32 {
        self.block_count
    }

    fn read_block(
        &mut self,
        index: u32,
        out: &mut [u8; 4096],
    ) -> Result<(), nova_filesystem::novafs::BlockError> {
        use nova_filesystem::novafs::BlockError;
        let lba = self.locate(index).ok_or(BlockError::OutOfRange)?;
        self.block.read_range(lba, out).map_err(|_| BlockError::Io)
    }

    fn write_block(
        &mut self,
        index: u32,
        data: &[u8; 4096],
    ) -> Result<(), nova_filesystem::novafs::BlockError> {
        use nova_filesystem::novafs::BlockError;
        if !self.writable {
            return Err(BlockError::ReadOnly);
        }
        let lba = self.locate(index).ok_or(BlockError::OutOfRange)?;
        self.block
            .write_range(lba, data)
            .map_err(|_| BlockError::Io)
    }

    fn flush(&mut self) -> Result<(), nova_filesystem::novafs::BlockError> {
        self.block
            .flush()
            .map_err(|_| nova_filesystem::novafs::BlockError::Io)
    }

    fn is_writable(&self) -> bool {
        self.writable
    }
}

// ============================================================
// MOUNTS AND HANDLES
// ============================================================

enum VolumeFs {
    FatRead(ReadOnlyFatMount<KernelBlockDevice>),
    FatWrite(WritableFat32<PartitionDevice>),
    Nova(NovaFs<NovaPartitionDevice>),
}

struct VolumeState {
    fs: VolumeFs,
    volume: VolumeInfo,
    record: MountRecord,
    lifecycle: MountLifecycle,
    block_size: u32,
    cluster_size_bytes: u32,
}

#[derive(Clone, Copy)]
enum FileBackend {
    None,
    FatRead(FileHandle),
    FatPath,
    NovaPath,
}

#[derive(Clone, Copy)]
struct OpenFileSlot {
    live: bool,
    generation: u64,
    volume: u32,
    backend: FileBackend,
    writable: bool,
    size: u64,
    path: [u8; MAX_STORAGE_PATH_BYTES],
    path_len: u32,
    /// Full caller identity that opened this handle.
    owner: CallerIdentity,
}

impl OpenFileSlot {
    const EMPTY: Self = Self {
        live: false,
        generation: 0,
        volume: 0,
        backend: FileBackend::None,
        writable: false,
        size: 0,
        path: [0; MAX_STORAGE_PATH_BYTES],
        path_len: 0,
        owner: CallerIdentity::EMPTY,
    };
}

#[derive(Clone, Copy)]
struct OpenDirSlot {
    live: bool,
    generation: u64,
    volume: u32,
    path: [u8; MAX_STORAGE_PATH_BYTES],
    path_len: u32,
    /// Backend cursor for the next page.
    cursor: u64,
    /// Single-use token expected from the next continuation request.
    expected_token: u64,
    /// Full caller identity that opened this directory handle.
    owner: CallerIdentity,
}

impl OpenDirSlot {
    const EMPTY: Self = Self {
        live: false,
        generation: 0,
        volume: 0,
        path: [0; MAX_STORAGE_PATH_BYTES],
        path_len: 0,
        cursor: 0,
        expected_token: 0,
        owner: CallerIdentity::EMPTY,
    };
}

#[repr(align(8))]
struct AlignedBuffer([u8; MAX_IPC_PAYLOAD_BYTES]);

static mut REQUEST_BUFFER: AlignedBuffer = AlignedBuffer([0; MAX_IPC_PAYLOAD_BYTES]);
static mut MOUNTS: MaybeUninit<[Option<VolumeState>; MAX_STORAGE_VOLUMES]> = MaybeUninit::uninit();
static mut PARTITIONS: PartitionList = PartitionList::new();
static mut PARTITION_OUTCOMES: [PartitionOutcome; MAX_PARTITIONS] =
    [PartitionOutcome::EMPTY; MAX_PARTITIONS];
static mut DISCOVERY_STATUS: i32 = STATUS_NO_DEVICE;
static mut PARTITION_COUNT: usize = 0;
static mut VOLUME_COUNT: usize = 0;
static mut SERVICE_CAN_WRITE: bool = false;
static mut OPEN_FILES: [OpenFileSlot; MAX_OPEN_FILES] = [OpenFileSlot::EMPTY; MAX_OPEN_FILES];
static mut OPEN_DIRS: [OpenDirSlot; MAX_OPEN_DIRS] = [OpenDirSlot::EMPTY; MAX_OPEN_DIRS];
static mut TOMBSTONES: [Option<MountRecord>; MAX_STORAGE_VOLUMES] = [None; MAX_STORAGE_VOLUMES];
static mut CONTINUATION_COUNTER: u64 = 0;
static mut OPEN_FILE_PEAK: u32 = 0;
static mut OPEN_DIR_PEAK: u32 = 0;
static mut STACK_TOP_RSP: u64 = 0;
static mut STACK_LOW_RSP: u64 = u64::MAX;
static mut STACK_SAMPLES: u32 = 0;

// Explicit static table budget. Directory listing streams through one bounded
// reply record on the stack; there is no service-side directory cache.
// Recursive remove uses bounded stack arrays (depth 8, 16 entries of at most
// 64 bytes each).
const OPEN_FILE_TABLE_BYTES: usize = size_of::<OpenFileSlot>() * MAX_OPEN_FILES;
const OPEN_DIR_TABLE_BYTES: usize = size_of::<OpenDirSlot>() * MAX_OPEN_DIRS;
const REQUEST_BUFFER_BYTES: usize = size_of::<AlignedBuffer>();
const PARTITION_TABLE_BYTES: usize = size_of::<PartitionList>();
const PARTITION_OUTCOME_BYTES: usize = size_of::<PartitionOutcome>() * MAX_PARTITIONS;
const MOUNT_TABLE_BYTES: usize = size_of::<Option<VolumeState>>() * MAX_STORAGE_VOLUMES;
const TOMBSTONE_TABLE_BYTES: usize = size_of::<Option<MountRecord>>() * MAX_STORAGE_VOLUMES;
const STATIC_TABLE_BUDGET_BYTES: usize = DIRECTORY_CACHE_BYTES
    + OPEN_FILE_TABLE_BYTES
    + OPEN_DIR_TABLE_BYTES
    + REQUEST_BUFFER_BYTES
    + PARTITION_TABLE_BYTES
    + PARTITION_OUTCOME_BYTES
    + MOUNT_TABLE_BYTES
    + TOMBSTONE_TABLE_BYTES;
const LARGEST_REPLY_RECORD_BYTES: usize = size_of::<PartitionEnumerateReply>();

const _: () = assert!(DIRECTORY_CACHE_BYTES <= DIRECTORY_CACHE_BUDGET_LIMIT);
const _: () = assert!(STATIC_TABLE_BUDGET_BYTES <= STATIC_TABLE_BUDGET_LIMIT);
const _: () = assert!(LARGEST_REPLY_RECORD_BYTES <= MAX_IPC_PAYLOAD_BYTES);
const _: () = assert!(size_of::<ListDirV2Reply>() <= MAX_IPC_PAYLOAD_BYTES);
// The host-testable discovery constants must match the protocol values.
const _: () = assert!(discovery::PARTITION_DISCOVERED == STORAGE_PARTITION_DISCOVERED);
const _: () = assert!(discovery::PARTITION_TABLE_VALIDATED == STORAGE_PARTITION_TABLE_VALIDATED);
const _: () =
    assert!(discovery::PARTITION_SIGNATURE_DETECTED == STORAGE_PARTITION_SIGNATURE_DETECTED);
const _: () =
    assert!(discovery::PARTITION_FORMAT_RECOGNIZED == STORAGE_PARTITION_FORMAT_RECOGNIZED);
const _: () = assert!(discovery::PARTITION_FORMAT_SUPPORTED == STORAGE_PARTITION_FORMAT_SUPPORTED);
const _: () =
    assert!(discovery::PARTITION_METADATA_VALIDATED == STORAGE_PARTITION_METADATA_VALIDATED);
const _: () = assert!(discovery::PARTITION_MOUNT_PERMITTED == STORAGE_PARTITION_MOUNT_PERMITTED);
const _: () = assert!(discovery::PARTITION_MOUNTED_RO == STORAGE_PARTITION_MOUNTED_RO);
const _: () = assert!(discovery::PARTITION_MOUNTED_RW == STORAGE_PARTITION_MOUNTED_RW);
const _: () = assert!(discovery::PARTITION_MOUNT_FAILED == STORAGE_PARTITION_MOUNT_FAILED);
const _: () = assert!(discovery::PARTITION_MOUNT_REFUSED == STORAGE_PARTITION_MOUNT_REFUSED);
const _: () = assert!(discovery::PARTITION_DUPLICATE_ID == STORAGE_PARTITION_DUPLICATE_ID);
const _: () = assert!(discovery::PARTITION_FORMAT_DISABLED == STORAGE_PARTITION_FORMAT_DISABLED);
const _: () = assert!(discovery::REFUSAL_NONE == STORAGE_REFUSAL_NONE);
const _: () = assert!(discovery::REFUSAL_DAMAGED == STORAGE_REFUSAL_DAMAGED);
const _: () = assert!(discovery::REFUSAL_UNSUPPORTED_FORMAT == STORAGE_REFUSAL_UNSUPPORTED_FORMAT);
const _: () = assert!(discovery::REFUSAL_UNRECOGNIZED == STORAGE_REFUSAL_UNRECOGNIZED);
const _: () = assert!(discovery::REFUSAL_MOUNT_FAILED == STORAGE_REFUSAL_MOUNT_FAILED);
const _: () = assert!(discovery::REFUSAL_DUPLICATE_ID == STORAGE_REFUSAL_DUPLICATE_ID);
const _: () = assert!(discovery::REFUSAL_SLOT_LIMIT == STORAGE_REFUSAL_SLOT_LIMIT);
const _: () = assert!(discovery::REFUSAL_UNMOUNTED == STORAGE_REFUSAL_UNMOUNTED);
const _: () = assert!(discovery::VOLUME_INDEX_NONE == STORAGE_VOLUME_INDEX_NONE);
const _: () = assert!(discovery::MAX_APPENDED_PARTITIONS == MAX_STORAGE_VOLUMES);

fn mounts_ptr() -> *mut [Option<VolumeState>; MAX_STORAGE_VOLUMES] {
    core::ptr::addr_of_mut!(MOUNTS).cast::<[Option<VolumeState>; MAX_STORAGE_VOLUMES]>()
}

#[inline(never)]
fn mounts_init() -> &'static mut [Option<VolumeState>; MAX_STORAGE_VOLUMES] {
    // Safety: called once during service start before any mount access. Each
    // slot is initialized in place so the fixed array is never a huge stack
    // temporary.
    unsafe {
        let pointer = mounts_ptr();

        for index in 0..MAX_STORAGE_VOLUMES {
            core::ptr::write(&mut (*pointer)[index], None);
        }

        &mut *pointer
    }
}

/// Records the initial stack pointer as the high-water baseline.
///
/// Safety: called once at service entry before any request handler runs.
#[inline(never)]
fn stack_init() {
    let rsp: u64;
    // Safety: reading RSP has no side effects and does not access memory.
    unsafe {
        core::arch::asm!("mov {}, rsp", out(reg) rsp, options(nomem, nostack, preserves_flags));
        STACK_TOP_RSP = rsp;
        STACK_LOW_RSP = rsp;
    }
}

/// Samples the current stack pointer and keeps the lowest observed value.
///
/// This is a sampled lower bound on stack use, not an exact painted-stack
/// maximum. Call sites cover request dispatch, directory walks and every
/// block transfer.
#[inline(never)]
fn stack_sample() {
    let rsp: u64;
    // Safety: reading RSP has no side effects and does not access memory.
    unsafe {
        core::arch::asm!("mov {}, rsp", out(reg) rsp, options(nomem, nostack, preserves_flags));
        if rsp != 0 && rsp < STACK_LOW_RSP {
            STACK_LOW_RSP = rsp;
        }
        STACK_SAMPLES = STACK_SAMPLES.saturating_add(1);
    }
}

fn stack_high_water_bytes() -> u32 {
    // Safety: stack samples are written only by the single service task.
    unsafe {
        let top = STACK_TOP_RSP;
        let low = STACK_LOW_RSP;
        if top > low {
            (top - low).min(STORAGE_STACK_LIMIT_BYTES as u64) as u32
        } else {
            0
        }
    }
}

fn note_open_file_peak() {
    // Safety: the handle table is static and single-task owned.
    unsafe {
        let live = (*core::ptr::addr_of!(OPEN_FILES))
            .iter()
            .filter(|slot| slot.live)
            .count() as u32;
        if live > OPEN_FILE_PEAK {
            OPEN_FILE_PEAK = live;
        }
    }
}

fn note_open_dir_peak() {
    // Safety: the directory table is static and single-task owned.
    unsafe {
        let live = (*core::ptr::addr_of!(OPEN_DIRS))
            .iter()
            .filter(|slot| slot.live)
            .count() as u32;
        if live > OPEN_DIR_PEAK {
            OPEN_DIR_PEAK = live;
        }
    }
}

fn with_mount<R>(index: usize, operation: impl FnOnce(&mut VolumeState) -> R) -> Option<R> {
    if index >= unsafe { VOLUME_COUNT } || index >= MAX_STORAGE_VOLUMES {
        return None;
    }

    // Safety: the mount array is initialized once on the single service task.
    unsafe {
        let slot = (&mut *mounts_ptr())[index].as_mut()?;
        Some(operation(slot))
    }
}

fn empty_volume() -> VolumeInfo {
    VolumeInfo {
        partition_index: 0,
        fs_type: STORAGE_FS_UNKNOWN,
        first_lba: 0,
        block_count: 0,
        writable: 0,
        name: [0; 36],
    }
}

fn fs_type(variant: FatVariant) -> u32 {
    let id = match variant {
        FatVariant::Fat12 => FormatId::Fat12,
        FatVariant::Fat16 => FormatId::Fat16,
        FatVariant::Fat32 => FormatId::Fat32,
    };
    id.code()
}

fn map_error_class(class: StorageErrorClass) -> i32 {
    match class {
        StorageErrorClass::NotSupported | StorageErrorClass::ReadOnly => STATUS_NOT_SUPPORTED,
        StorageErrorClass::Dirty
        | StorageErrorClass::Hibernated
        | StorageErrorClass::Corrupt
        | StorageErrorClass::Full
        | StorageErrorClass::Io => STATUS_IO,
        StorageErrorClass::Permission => STATUS_PERMISSION,
        StorageErrorClass::Busy => STATUS_BUSY,
        StorageErrorClass::Timeout => STATUS_TIMEOUT,
        StorageErrorClass::Cancelled => STATUS_CANCELED,
        StorageErrorClass::NotFound => STATUS_NOT_FOUND,
        StorageErrorClass::Invalid => STATUS_INVALID_ARGUMENT,
        StorageErrorClass::Unmounted => STATUS_NO_DEVICE,
    }
}

fn write_denial_status(state: &VolumeState, caller: &CallerIdentity) -> i32 {
    // Authenticate first so an ungranted caller cannot distinguish a refused
    // or read-only volume from a writable one through the denial status.
    let grant = state.record.grant();
    let subject = match authorization::resolve_subject(caller, caller.sender_pid) {
        Ok(subject) => subject,
        Err(_) => return STATUS_PERMISSION,
    };
    let writable_volume =
        state.record.mode().allows_write() && !state.record.refusal().blocks_write();
    match grant.allows(subject, MountMode::ReadWrite) {
        Ok(()) => {}
        // A subject that holds only a read grant on a volume that cannot
        // accept writes gets the precise refusal or mode status below.
        Err(StorageErrorClass::ReadOnly) if !writable_volume => {}
        Err(_) => return STATUS_PERMISSION,
    }
    if let Some(class) = state.record.refusal().error_class() {
        return map_error_class(class);
    }
    if !state.record.mode().allows_write() {
        return STATUS_NOT_SUPPORTED;
    }
    match state.lifecycle.can_open(MountMode::ReadWrite) {
        Ok(()) => STATUS_OK,
        Err(class) => map_error_class(class),
    }
}

fn ensure_volume_writable(state: &VolumeState, caller: &CallerIdentity) -> Result<(), i32> {
    let status = write_denial_status(state, caller);
    if status == STATUS_OK {
        Ok(())
    } else {
        Err(status)
    }
}

fn check_open_write_slot(
    state: &VolumeState,
    slot: &OpenFileSlot,
    caller: &CallerIdentity,
) -> Result<(), i32> {
    ensure_volume_writable(state, caller)?;
    if !slot.writable {
        return Err(STATUS_PERMISSION);
    }
    Ok(())
}

fn validate_handle_grants() -> bool {
    let block_request = HandleInfoRequest {
        header: RecordHeader::new(size_of::<HandleInfoRequest>() as u32),
        handle: BLOCK_HANDLE,
    };
    let mut block_info: HandleInfoResponse = zeroed();
    let block_result = unsafe {
        syscall4(
            SYS_HANDLE_INFO,
            (&block_request as *const HandleInfoRequest) as u64,
            size_of::<HandleInfoRequest>() as u64,
            (&mut block_info as *mut HandleInfoResponse) as u64,
            size_of::<HandleInfoResponse>() as u64,
        )
    };

    if is_error(block_result)
        || block_info.header.status != STATUS_OK
        || block_info.object_type != OBJECT_TYPE_BLOCK_DEVICE
        || block_info.rights & (RIGHT_BLOCK_READ | RIGHT_BLOCK_INFO)
            != (RIGHT_BLOCK_READ | RIGHT_BLOCK_INFO)
    {
        return false;
    }
    // Safety: single service task sets this before discovery.
    unsafe {
        SERVICE_CAN_WRITE = block_info.rights & RIGHT_BLOCK_WRITE != 0;
    }

    let endpoint_request = HandleInfoRequest {
        header: RecordHeader::new(size_of::<HandleInfoRequest>() as u32),
        handle: ENDPOINT_HANDLE,
    };
    let mut endpoint_info: HandleInfoResponse = zeroed();
    let endpoint_result = unsafe {
        syscall4(
            SYS_HANDLE_INFO,
            (&endpoint_request as *const HandleInfoRequest) as u64,
            size_of::<HandleInfoRequest>() as u64,
            (&mut endpoint_info as *mut HandleInfoResponse) as u64,
            size_of::<HandleInfoResponse>() as u64,
        )
    };

    !is_error(endpoint_result)
        && endpoint_info.header.status == STATUS_OK
        && endpoint_info.object_type == OBJECT_TYPE_ENDPOINT
        && endpoint_info.rights & RIGHT_RECEIVE != 0
}

#[inline(never)]
fn block_device() -> Option<KernelBlockDevice> {
    let request = BlockInfoRequest {
        header: RecordHeader::new(size_of::<BlockInfoRequest>() as u32),
    };
    let mut response: BlockInfoResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_BLOCK_INFO,
            (&request as *const BlockInfoRequest) as u64,
            size_of::<BlockInfoRequest>() as u64,
            (&mut response as *mut BlockInfoResponse) as u64,
            size_of::<BlockInfoResponse>() as u64,
        )
    };

    if is_error(result) || response.header.status != STATUS_OK {
        return None;
    }

    let block_size = usize::try_from(response.block_size).ok()?;
    let max_transfer = usize::try_from(response.max_transfer_blocks).ok()?;
    let max_by_bytes = (MAX_BLOCK_SYSCALL_BYTES / block_size.max(1)).max(1);
    let geometry = Geometry::new(
        block_size,
        response.block_count,
        max_transfer.min(max_by_bytes).max(1),
        1,
    )
    .ok()?;

    let writable = unsafe { SERVICE_CAN_WRITE } && response.read_only == 0;

    Some(KernelBlockDevice {
        geometry,
        block_handle: BLOCK_HANDLE,
        writable,
    })
}

fn derive_volume_identity(
    entry: &PartitionEntry,
    fs_type: u32,
    filesystem_serial: u32,
) -> VolumeIdentity {
    let mut guid = [0u8; 16];
    guid.copy_from_slice(entry.unique_guid().as_bytes());
    VolumeIdentity::derive(VolumeIdentityInput {
        partition_unique_guid: guid,
        partition_index: entry.index(),
        first_lba: entry.first_lba(),
        block_count: entry.block_count(),
        fs_type,
        filesystem_serial,
    })
}

fn build_mount_record(
    entry: &PartitionEntry,
    name: &[u8; 36],
    name_len: usize,
    fs_type: u32,
    fs_version: u32,
    filesystem_serial: u32,
    mode: MountMode,
    refusal: VolumeRefusal,
) -> MountRecord {
    let identity = derive_volume_identity(entry, fs_type, filesystem_serial);
    let grant_mode = match mode {
        MountMode::ReadWrite => MountMode::ReadWrite,
        MountMode::ReadOnly => MountMode::ReadOnly,
    };
    let label_len = name_len.min(nova_filesystem::volume::MAX_VOLUME_LABEL_BYTES);
    MountRecord::new(
        identity,
        ATA_PRIMARY_DEVICE_ID,
        entry.index(),
        entry.first_lba(),
        entry.block_count(),
        fs_type,
        fs_version,
        &name[..label_len],
        mode,
        MountGrant::system(grant_mode),
        EncryptionState::None,
        refusal,
    )
}

fn partition_label(entry: &PartitionEntry) -> ([u8; 36], usize) {
    let mut name = [0u8; 36];
    let name_len = entry.name().to_utf8(&mut name[..35]).unwrap_or(0);
    (name, name_len)
}

fn read_partition_prefix(
    block: KernelBlockDevice,
    entry: &PartitionEntry,
    buffer: &mut [u8; LOOKUP_MAX_BYTES],
) -> Result<usize, i32> {
    let block_size = block.geometry.block_size();
    if block_size == 0 || block_size > LOOKUP_MAX_BYTES || LOOKUP_MAX_BYTES % block_size != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let wanted = LOOKUP_MAX_BYTES / block_size;
    let total = (wanted as u64).min(entry.block_count());
    if total == 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let transfer = block.geometry.max_transfer_blocks().max(1) as u64;
    let mut done = 0u64;
    while done < total {
        let step = (total - done).min(transfer);
        let offset = (done as usize) * block_size;
        let bytes = (step as usize) * block_size;
        let lba = entry
            .first_lba()
            .checked_add(done)
            .ok_or(STATUS_INVALID_ARGUMENT)?;
        block.read_range(lba, &mut buffer[offset..offset + bytes])?;
        done += step;
    }
    Ok((done as usize) * block_size)
}

fn detect_filesystem_signature(block: KernelBlockDevice, entry: &PartitionEntry) -> (u32, bool) {
    let mut prefix = [0u8; LOOKUP_MAX_BYTES];
    match read_partition_prefix(block, entry, &mut prefix) {
        Ok(length) => (discovery::detect_signature(&prefix[..length]), true),
        Err(_) => (0, false),
    }
}

fn build_fat_state(
    block: KernelBlockDevice,
    entry: &PartitionEntry,
    read_mount: ReadOnlyFatMount<KernelBlockDevice>,
    name: [u8; 36],
    name_len: usize,
    variant: FatVariant,
    fs_code: u32,
    serial: u32,
) -> Option<VolumeState> {
    let block_size = u32::from(read_mount.volume().bytes_per_sector());
    let cluster_size_bytes = u32::try_from(read_mount.volume().cluster_size_bytes()).ok()?;
    let mut fat32_refusal = VolumeRefusal::UnsupportedFeature;
    if variant == FatVariant::Fat32
        && block.writable
        && format_registry::descriptor_for(FormatId::Fat32).mounted_read_write()
        && let Some(partition) = PartitionDevice::from_entry(block, entry)
    {
        match WritableFat32::mount(partition) {
            Ok(writable_mount) => {
                let record = build_mount_record(
                    entry,
                    &name,
                    name_len,
                    fs_code,
                    0,
                    serial,
                    MountMode::ReadWrite,
                    VolumeRefusal::None,
                );
                let volume = VolumeInfo {
                    partition_index: entry.index(),
                    fs_type: fs_code,
                    first_lba: entry.first_lba(),
                    block_count: entry.block_count(),
                    writable: u32::from(record.allows_system_write()),
                    name,
                };
                return Some(VolumeState {
                    fs: VolumeFs::FatWrite(writable_mount),
                    volume,
                    record,
                    lifecycle: MountLifecycle::mounted(MountMode::ReadWrite),
                    block_size,
                    cluster_size_bytes,
                });
            }
            // A FAT32 volume that mounts read-only but fails the writer's
            // mount checks stays read-only with an unsupported-feature
            // refusal; the storage-probe FAT32 fixture exercises this path.
            Err(_) => fat32_refusal = VolumeRefusal::UnsupportedFeature,
        }
    }
    let refusal = if variant != FatVariant::Fat32 {
        VolumeRefusal::WriteUnsupported
    } else if !block.writable {
        VolumeRefusal::ReadOnlyMedia
    } else if !format_registry::descriptor_for(FormatId::Fat32).mounted_read_write() {
        VolumeRefusal::UnsupportedFeature
    } else {
        fat32_refusal
    };
    let record = build_mount_record(
        entry,
        &name,
        name_len,
        fs_code,
        0,
        serial,
        MountMode::ReadOnly,
        refusal,
    );
    let volume = VolumeInfo {
        partition_index: entry.index(),
        fs_type: fs_code,
        first_lba: entry.first_lba(),
        block_count: entry.block_count(),
        writable: u32::from(record.allows_system_write()),
        name,
    };
    Some(VolumeState {
        fs: VolumeFs::FatRead(read_mount),
        volume,
        record,
        lifecycle: MountLifecycle::mounted(MountMode::ReadOnly),
        block_size,
        cluster_size_bytes,
    })
}

fn build_nova_state(
    entry: &PartitionEntry,
    nova: NovaFs<NovaPartitionDevice>,
    name: [u8; 36],
    name_len: usize,
) -> Option<VolumeState> {
    let nova_descriptor = format_registry::descriptor_for(FormatId::NovaFs);
    if !nova_descriptor.enabled || nova.state() == MountState::ReadOnlyCorrupt {
        return None;
    }
    let fs_code = FormatId::NovaFs.code();
    let (mut mode, mut refusal) = match nova.state() {
        MountState::ReadWrite => (MountMode::ReadWrite, VolumeRefusal::None),
        MountState::ReadOnly => (MountMode::ReadOnly, VolumeRefusal::ReadOnlyMedia),
        MountState::ReadOnlyCorrupt => return None,
    };
    if mode.allows_write() && !nova_descriptor.mounted_read_write() {
        mode = MountMode::ReadOnly;
        refusal = VolumeRefusal::UnsupportedFeature;
    }
    let record = build_mount_record(
        entry,
        &name,
        name_len,
        fs_code,
        NOVAFS_FORMAT_VERSION,
        0,
        mode,
        refusal,
    );
    let volume = VolumeInfo {
        partition_index: entry.index(),
        fs_type: fs_code,
        first_lba: entry.first_lba(),
        block_count: entry.block_count(),
        writable: u32::from(record.allows_system_write()),
        name,
    };
    Some(VolumeState {
        fs: VolumeFs::Nova(nova),
        volume,
        record,
        lifecycle: MountLifecycle::mounted(mode),
        block_size: 4096,
        cluster_size_bytes: 4096,
    })
}

fn store_partition_outcome(index: usize, outcome: PartitionOutcome) {
    if index >= MAX_PARTITIONS {
        return;
    }
    // Safety: outcomes are static and written only by the single service task
    // during discovery.
    unsafe {
        (*core::ptr::addr_of_mut!(PARTITION_OUTCOMES))[index] = outcome;
    }
}

fn discover_volumes() {
    unsafe {
        DISCOVERY_STATUS = STATUS_NO_DEVICE;
        VOLUME_COUNT = 0;
        PARTITION_COUNT = 0;
    }

    let _ = mounts_init();
    // Safety: tombstones and outcomes are static and single-task owned.
    unsafe {
        TOMBSTONES = [None; MAX_STORAGE_VOLUMES];
        for slot in 0..MAX_PARTITIONS {
            (*core::ptr::addr_of_mut!(PARTITION_OUTCOMES))[slot] = PartitionOutcome::EMPTY;
        }
    }

    let Some(device) = block_device() else {
        log_text("[SVC] Storage service: no device.\n");
        return;
    };

    // Safety: the partition list is static and used by the single service
    // task during discovery only. Clearing resets the validated length
    // without building a 17 KiB temporary on the user stack.
    let partitions = unsafe {
        let pointer = core::ptr::addr_of_mut!(PARTITIONS);
        (*pointer).clear();
        &mut *pointer
    };

    let mut reader = BlockReader::new(device);
    if gpt::parse(&mut reader, partitions).is_err() {
        // Safety: discovery runs once on the single service task.
        unsafe {
            DISCOVERY_STATUS = STATUS_IO;
        }
        return;
    }

    let partition_total = partitions.len().min(MAX_PARTITIONS);
    let mut count = 0usize;
    let mut registry = VolumeIdRegistry::<MAX_PARTITIONS>::new();

    for index in 0..partition_total {
        let Some(entry_ref) = partitions.get(index) else {
            continue;
        };
        let entry = *entry_ref;
        let (name, name_len) = partition_label(&entry);
        let mut outcome = PartitionOutcome::discovered();

        let (detected, read_ok) = detect_filesystem_signature(device, &entry);
        outcome.apply_signature(detected);

        if outcome.is_disabled() {
            // Known but disabled format: report it honestly and never mount,
            // format or modify it.
            outcome.mark_disabled_format();
            let identity = derive_volume_identity(&entry, detected, 0);
            outcome.volume_id = identity.id().bytes();
            if registry.insert(identity.id()).is_err() {
                // Duplicate identity takes refusal precedence over disabled
                // format for this defensive branch; no mount is created.
                outcome.mark_duplicate();
            }
            store_partition_outcome(index, outcome);
            continue;
        }

        let mut mounted: Option<VolumeState> = None;
        let mut metadata_validated = false;

        if let Some(view) = PartitionView::new(device, &entry).ok()
            && let Ok(read_mount) = ReadOnlyFatMount::new(view)
        {
            let variant = read_mount.volume().variant();
            let code = fs_type(variant);
            let serial = read_mount.volume().volume_serial();
            if format_registry::is_enabled_code(code) {
                metadata_validated = true;
                outcome.mark_metadata_validated(code);
                let identity = derive_volume_identity(&entry, code, serial);
                outcome.volume_id = identity.id().bytes();
                if registry.insert(identity.id()).is_err() {
                    outcome.mark_duplicate();
                    log_line_number(
                        "[STORAGE] duplicate volume id rejected slot ",
                        index as u64,
                        "\n",
                    );
                } else if count >= MAX_STORAGE_VOLUMES {
                    outcome.mark_slot_limit();
                } else {
                    mounted = build_fat_state(
                        device, &entry, read_mount, name, name_len, variant, code, serial,
                    );
                    if mounted.is_none() {
                        outcome.mark_mount_failed();
                    }
                }
            }
        }

        if !metadata_validated
            && format_registry::is_enabled(FormatId::NovaFs)
            && let Some(nova_device) = NovaPartitionDevice::from_entry(device, &entry)
            && let Ok(nova) = NovaFs::mount(nova_device)
        {
            let code = FormatId::NovaFs.code();
            if nova.state() == MountState::ReadOnlyCorrupt {
                // A read-only corrupt mount is unusable for reads and is not
                // validated metadata or a permitted mount. Keep the partition
                // visible as damaged and never repair it during discovery.
                outcome.apply_signature(code);
                let identity = derive_volume_identity(&entry, code, 0);
                outcome.volume_id = identity.id().bytes();
                if registry.insert(identity.id()).is_err() {
                    // Duplicate identity takes refusal precedence; damaged
                    // metadata remains unvalidated and never mount-permitted.
                    outcome.mark_duplicate();
                } else {
                    outcome.mark_damaged();
                }
            } else {
                metadata_validated = true;
                outcome.mark_metadata_validated(code);
                let identity = derive_volume_identity(&entry, code, 0);
                outcome.volume_id = identity.id().bytes();
                if registry.insert(identity.id()).is_err() {
                    outcome.mark_duplicate();
                    log_line_number(
                        "[STORAGE] duplicate volume id rejected slot ",
                        index as u64,
                        "\n",
                    );
                } else if count >= MAX_STORAGE_VOLUMES {
                    outcome.mark_slot_limit();
                } else {
                    mounted = build_nova_state(&entry, nova, name, name_len);
                    if mounted.is_none() {
                        outcome.mark_mount_failed();
                    }
                }
            }
        }

        if let Some(state) = mounted {
            outcome.attach_mount(
                count as u32,
                state.record.fs_type(),
                state.record.refusal().code(),
            );
            // Safety: count is below the fixed mount capacity and the single
            // service task owns the static mount array.
            unsafe {
                (&mut *mounts_ptr())[count] = Some(state);
            }
            count += 1;
        } else {
            outcome.finalize_unmounted(read_ok);
            if outcome.volume_id == [0; 16] {
                let hint = outcome.identity_hint(detected);
                let identity = derive_volume_identity(&entry, hint, 0);
                outcome.volume_id = identity.id().bytes();
                if registry.insert(identity.id()).is_err() {
                    outcome.state_bits |= STORAGE_PARTITION_DUPLICATE_ID;
                }
            }
        }

        store_partition_outcome(index, outcome);
    }

    unsafe {
        PARTITION_COUNT = partition_total;
        VOLUME_COUNT = count;
        DISCOVERY_STATUS = STATUS_OK;
    }
}

// ============================================================
// PATH AND ERROR HELPERS
// ============================================================

fn validate_path(raw: &[u8], length: u32) -> Result<([u8; MAX_STORAGE_PATH_BYTES], usize), i32> {
    let length = usize::try_from(length).map_err(|_| STATUS_INVALID_ARGUMENT)?;

    if length == 0 || length > raw.len() || length > MAX_PATH_BYTES_TOTAL {
        return Err(STATUS_PATH_INVALID);
    }

    let input = &raw[..length];
    let text = core::str::from_utf8(input).map_err(|_| STATUS_PATH_INVALID)?;

    if !text.starts_with('/') {
        return Err(STATUS_PATH_INVALID);
    }

    lash_backslash_and_controls(text)?;

    let mut normalized = [0u8; MAX_STORAGE_PATH_BYTES];
    let mut out = 0usize;
    let mut components = 0usize;

    for component in text.split('/') {
        if component.is_empty() {
            continue;
        }
        if component == "." || component == ".." {
            return Err(STATUS_PATH_INVALID);
        }
        if component.len() > MAX_PATH_COMPONENT_BYTES || components >= MAX_PATH_COMPONENTS {
            return Err(STATUS_NAME_TOO_LONG);
        }

        let required = component
            .len()
            .checked_add(1)
            .and_then(|value| out.checked_add(value))
            .ok_or(STATUS_PATH_INVALID)?;
        if required > MAX_PATH_BYTES_TOTAL {
            return Err(STATUS_NAME_TOO_LONG);
        }

        normalized[out] = b'/';
        out += 1;
        normalized[out..out + component.len()].copy_from_slice(component.as_bytes());
        out += component.len();
        components += 1;
    }

    if components == 0 {
        // Root path.
        normalized[0] = b'/';
        return Ok((normalized, 1));
    }

    Ok((normalized, out))
}

fn lash_backslash_and_controls(text: &str) -> Result<(), i32> {
    for byte in text.bytes() {
        if byte == b'\\' || byte == 0 || byte < 0x20 || byte == 0x7f {
            return Err(STATUS_PATH_INVALID);
        }
    }
    Ok(())
}

fn path_str(buffer: &[u8; MAX_STORAGE_PATH_BYTES], length: usize) -> Option<&str> {
    core::str::from_utf8(&buffer[..length]).ok()
}

fn copy_path_request(
    raw_path: &[u8; MAX_STORAGE_PATH_BYTES],
    path_len: u32,
) -> Result<([u8; MAX_STORAGE_PATH_BYTES], usize), i32> {
    validate_path(raw_path, path_len)
}

fn map_path_error(error: PathError<i32>) -> i32 {
    match error {
        PathError::NotFound { .. } => STATUS_NOT_FOUND,
        PathError::IsDirectory => STATUS_IS_DIRECTORY,
        PathError::NotDirectory { .. } => STATUS_NOT_DIRECTORY,
        PathError::PathTooLong { .. }
        | PathError::ComponentTooLong { .. }
        | PathError::TooManyComponents { .. } => STATUS_NAME_TOO_LONG,
        PathError::InvalidPath { .. } | PathError::DirectoryWithoutCluster { .. } => {
            STATUS_PATH_INVALID
        }
        PathError::Directory { .. } | PathError::File(_) => STATUS_IO,
    }
}

fn map_mount_error(error: MountError<i32>) -> i32 {
    match error {
        MountError::Path(path) => map_path_error(path),
        MountError::File(_) | MountError::Table(_) => STATUS_IO,
        MountError::HandleTableFull => STATUS_TABLE_FULL,
        MountError::InvalidHandle => STATUS_INVALID_HANDLE,
        MountError::StaleHandle => STATUS_STALE_HANDLE,
        MountError::ArithmeticOverflow => STATUS_INVALID_ARGUMENT,
    }
}

fn map_fat_write<E>(error: FatWriteError<E>) -> i32 {
    match error {
        FatWriteError::Device { .. } => {
            log_text("[STORAGE] FAT device error\n");
            STATUS_IO
        }
        FatWriteError::InvalidBpb => {
            log_text("[STORAGE] FAT invalid BPB\n");
            STATUS_IO
        }
        FatWriteError::Corrupt => {
            log_text("[STORAGE] FAT corrupt metadata\n");
            STATUS_IO
        }
        FatWriteError::CorruptChain => {
            log_text("[STORAGE] FAT corrupt cluster chain\n");
            STATUS_IO
        }
        FatWriteError::NoSpace => {
            log_text("[STORAGE] FAT volume full\n");
            STATUS_IO
        }
        FatWriteError::TooManyEntries => {
            log_text("[STORAGE] FAT too many entries\n");
            STATUS_IO
        }
        FatWriteError::AliasExhausted => {
            log_text("[STORAGE] FAT alias exhausted\n");
            STATUS_IO
        }
        FatWriteError::UnsupportedBlockSize { .. }
        | FatWriteError::DeviceTooSmall
        | FatWriteError::NotFat32
        | FatWriteError::Unsupported => STATUS_NOT_SUPPORTED,
        FatWriteError::InvalidPath => STATUS_PATH_INVALID,
        FatWriteError::InvalidName => STATUS_NAME_TOO_LONG,
        FatWriteError::NameTooLong => STATUS_NAME_TOO_LONG,
        FatWriteError::NotFound => STATUS_NOT_FOUND,
        FatWriteError::AlreadyExists => STATUS_STATE,
        FatWriteError::NotDirectory => STATUS_NOT_DIRECTORY,
        FatWriteError::IsDirectory => STATUS_IS_DIRECTORY,
        FatWriteError::DirectoryNotEmpty => STATUS_STATE,
        FatWriteError::BufferTooSmall => STATUS_INVALID_ARGUMENT,
    }
}

fn map_novafs_error(error: FsError) -> i32 {
    match error {
        FsError::Io | FsError::Corrupt | FsError::CorruptTree | FsError::CounterOverflow => {
            STATUS_IO
        }
        FsError::ReadOnly => STATUS_NOT_SUPPORTED,
        FsError::Unformatted | FsError::UnsupportedGeometry => STATUS_NO_DEVICE,
        FsError::InvalidPath => STATUS_PATH_INVALID,
        FsError::InvalidName | FsError::NameTooLong => STATUS_NAME_TOO_LONG,
        FsError::TooDeep => STATUS_NAME_TOO_LONG,
        FsError::NotFound => STATUS_NOT_FOUND,
        FsError::AlreadyExists | FsError::DirectoryNotEmpty => STATUS_STATE,
        FsError::NotDirectory => STATUS_NOT_DIRECTORY,
        FsError::IsDirectory => STATUS_IS_DIRECTORY,
        FsError::NoSpace | FsError::FileTooLarge | FsError::TooManyEntries => STATUS_IO,
        FsError::PermissionDenied => STATUS_PERMISSION,
        FsError::InvalidMode => STATUS_INVALID_ARGUMENT,
    }
}

// ============================================================
// HANDLE TABLE HELPERS
// ============================================================

fn count_open_files() -> u32 {
    // Safety: the handle table is static and only the service task reads or
    // mutates it.
    unsafe {
        let files = &*core::ptr::addr_of!(OPEN_FILES);
        files.iter().filter(|slot| slot.live).count() as u32
    }
}

fn parse_volume_index(value: u32) -> Result<usize, i32> {
    let index = usize::try_from(value).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    if index >= unsafe { VOLUME_COUNT } || index >= MAX_STORAGE_VOLUMES {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    Ok(index)
}

fn decode_service_handle(handle: u64) -> Result<(usize, u64), i32> {
    let raw_index = (handle & 0xffff) as usize;
    let generation = handle >> 16;

    if raw_index == 0 || generation == 0 {
        return Err(STATUS_INVALID_HANDLE);
    }

    Ok((raw_index - 1, generation))
}

fn alloc_file_handle() -> Option<(usize, u64)> {
    // Safety: the handle table is static and single-task owned.
    unsafe {
        for index in 0..MAX_OPEN_FILES {
            if !OPEN_FILES[index].live {
                let next = OPEN_FILES[index].generation.wrapping_add(1);
                let generation = if next == 0 { 1 } else { next };
                OPEN_FILES[index].generation = generation;
                return Some((index, (generation << 16) | (index as u64 + 1)));
            }
        }
    }
    None
}

fn alloc_dir_handle() -> Option<(usize, u64)> {
    // Safety: the directory table is static and single-task owned.
    unsafe {
        for index in 0..MAX_OPEN_DIRS {
            if !OPEN_DIRS[index].live {
                let next = OPEN_DIRS[index].generation.wrapping_add(1);
                let generation = if next == 0 { 1 } else { next };
                OPEN_DIRS[index].generation = generation;
                return Some((index, (generation << 16) | (index as u64 + 1)));
            }
        }
    }
    None
}

/// Returns true when the owner process instance still holds a live principal.
/// A syscall or response failure fails safe by keeping the handle open.
fn identity_owner_live(owner: &CallerIdentity) -> bool {
    if owner.sender_pid == 0 || owner.sender_instance == 0 {
        return false;
    }
    let request = IdentityVerifyRequest {
        header: RecordHeader::new(size_of::<IdentityVerifyRequest>() as u32),
        target_pid: owner.sender_pid,
        target_instance: owner.sender_instance,
    };
    let mut response = IdentityVerifyResponse {
        header: ResponseHeader::new(0),
        live: 0,
        reserved: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_IDENTITY_VERIFY,
            (&request as *const IdentityVerifyRequest) as u64,
            size_of::<IdentityVerifyRequest>() as u64,
            (&mut response as *mut IdentityVerifyResponse) as u64,
            size_of::<IdentityVerifyResponse>() as u64,
        )
    };
    if is_error(result) || response.header.version != ABI_RECORD_VERSION || response.reserved != 0 {
        return true;
    }
    if response.header.status == STATUS_OK {
        response.live == 1
    } else if response.header.status == STATUS_STALE_IDENTITY {
        false
    } else {
        true
    }
}

/// Reclaims file and directory handles whose owner process has exited.
/// Releasing the mount lifecycle count unblocks normal unmount after an owner
/// dies without closing its handles, and the next request sees a stale handle.
fn reap_dead_handles() {
    let mut reaped = 0u64;
    for index in 0..MAX_OPEN_FILES {
        // Safety: the table is static and single-task owned; copy one slot.
        let slot = unsafe { OPEN_FILES[index] };
        if !slot.live || identity_owner_live(&slot.owner) {
            continue;
        }
        if let FileBackend::FatRead(handle) = slot.backend
            && let Ok(volume_index) = usize::try_from(slot.volume)
        {
            let _ = with_mount(volume_index, |state| {
                if let VolumeFs::FatRead(mount) = &mut state.fs {
                    let _ = mount.close(handle);
                }
            });
        }
        // Safety: validated live slot on the single service task.
        unsafe {
            OPEN_FILES[index].live = false;
            OPEN_FILES[index].backend = FileBackend::None;
            OPEN_FILES[index].path = [0; MAX_STORAGE_PATH_BYTES];
            OPEN_FILES[index].path_len = 0;
            OPEN_FILES[index].owner = CallerIdentity::EMPTY;
        }
        if let Ok(volume_index) = usize::try_from(slot.volume) {
            let _ = with_mount(volume_index, |state| {
                state.lifecycle.on_close_file();
            });
        }
        reaped += 1;
    }
    for index in 0..MAX_OPEN_DIRS {
        // Safety: the directory table is static and single-task owned.
        let slot = unsafe { OPEN_DIRS[index] };
        if !slot.live || identity_owner_live(&slot.owner) {
            continue;
        }
        // Safety: validated live slot on the single service task.
        unsafe {
            OPEN_DIRS[index].live = false;
            OPEN_DIRS[index].path = [0; MAX_STORAGE_PATH_BYTES];
            OPEN_DIRS[index].path_len = 0;
            OPEN_DIRS[index].cursor = 0;
            OPEN_DIRS[index].expected_token = 0;
            OPEN_DIRS[index].owner = CallerIdentity::EMPTY;
        }
        if let Ok(volume_index) = usize::try_from(slot.volume) {
            let _ = with_mount(volume_index, |state| {
                state.lifecycle.on_close_dir();
            });
        }
        reaped += 1;
    }
    if reaped != 0 {
        log_line_number("[STORAGE] reaped dead owner handles: ", reaped, "\n");
    }
}

fn missing_volume_status(caller: &CallerIdentity, index: usize) -> i32 {
    if authorization::authorize_unmount(caller, caller.sender_pid).is_ok() {
        return STATUS_NO_DEVICE;
    }
    // Safety: tombstone records are Copy values written only on unmount.
    if let Some(record) = unsafe { TOMBSTONES[index] }
        && authorization::volume_visible(caller, caller.sender_pid, record.grant())
    {
        return STATUS_NO_DEVICE;
    }
    STATUS_PERMISSION
}

fn copy_slot_path(slot: &OpenFileSlot) -> Result<([u8; MAX_STORAGE_PATH_BYTES], usize), i32> {
    let len = usize::try_from(slot.path_len).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    if len == 0 || len > MAX_STORAGE_PATH_BYTES {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let mut path = [0u8; MAX_STORAGE_PATH_BYTES];
    path[..len].copy_from_slice(&slot.path[..len]);
    Ok((path, len))
}

// ============================================================
// LEGACY / UNIFIED READ OPERATIONS
// ============================================================

#[inline(never)]
fn handle_volumes(sequence: u32, caller: &CallerIdentity) -> Result<VolumesReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    let mut reply = VolumesReply {
        header: StorageReplyHeader::ok(sequence, size_of::<VolumesReply>() as u32),
        count: 0,
        reserved: 0,
        volumes: [empty_volume(); MAX_STORAGE_VOLUMES],
    };
    let count = unsafe { VOLUME_COUNT.min(MAX_STORAGE_VOLUMES) };

    for index in 0..count {
        // Safety: initialized mount slots are valid for the service lifetime.
        // An unmounted or ungranted slot keeps its index as a zeroed UNKNOWN
        // tombstone so existing volume indices never shift under a client.
        if let Some(state) = unsafe { (&*mounts_ptr())[index].as_ref() }
            && authorization::volume_visible(caller, caller.sender_pid, state.record.grant())
        {
            reply.volumes[index] = state.volume;
        }
    }
    reply.count = count as u32;

    Ok(reply)
}

#[inline(never)]
fn handle_mount_info(
    sequence: u32,
    request: &MountInfoRequest,
    caller: &CallerIdentity,
) -> Result<MountInfoReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    if request.reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }

    let index = parse_volume_index(request.volume_index)?;
    // Safety: the mount array is initialized once on the single service task.
    let Some(state) = (unsafe { (&*mounts_ptr())[index].as_ref() }) else {
        return Err(missing_volume_status(caller, index));
    };
    authorization::authorize_read(caller, caller.sender_pid, state.record.grant())
        .map_err(authorization_status)?;

    Ok(MountInfoReply {
        header: StorageReplyHeader::ok(sequence, size_of::<MountInfoReply>() as u32),
        volume_index: request.volume_index,
        fs_type: state.volume.fs_type,
        block_size: state.block_size,
        cluster_size_bytes: state.cluster_size_bytes,
        first_lba: state.volume.first_lba,
        block_count: state.volume.block_count,
        open_files: count_open_files(),
        reserved: 0,
    })
}

#[inline(never)]
fn handle_volume_record(
    sequence: u32,
    request: &VolumeRecordRequest,
    caller: &CallerIdentity,
) -> Result<VolumeRecordReply, i32> {
    // Safety: discovery status is written once by the single service task.
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let index = parse_volume_index(request.volume_index)?;
    // Safety: the mount array is initialized once on the single service task.
    let Some(state) = (unsafe { (&*mounts_ptr())[index].as_ref() }) else {
        return Err(missing_volume_status(caller, index));
    };
    authorization::authorize_read(caller, caller.sender_pid, state.record.grant())
        .map_err(authorization_status)?;
    let record = state.record;
    let mut label = [0u8; 36];
    let label_bytes = record.label_bytes();
    label[..label_bytes.len()].copy_from_slice(label_bytes);
    let grant_mode = record
        .grant()
        .maximum_mode()
        .map(|mode| mode.protocol_code())
        .unwrap_or(0);
    Ok(VolumeRecordReply {
        header: StorageReplyHeader::ok(sequence, size_of::<VolumeRecordReply>() as u32),
        volume_id: record.volume_id().bytes(),
        first_lba: record.first_lba(),
        block_count: record.block_count(),
        partition_index: record.partition_index(),
        fs_type: record.fs_type(),
        fs_version: record.fs_version(),
        mode: record.mode().protocol_code(),
        grant_mode,
        encryption_state: record.encryption().protocol_code(),
        refusal_reason: record.refusal().code(),
        capabilities: record.capabilities(),
        label_len: label_bytes.len() as u32,
        label,
        reserved: 0,
    })
}

#[inline(never)]
fn handle_volume_enumerate(
    sequence: u32,
    caller: &CallerIdentity,
) -> Result<VolumeEnumerateReply, i32> {
    // Safety: discovery status is written once by the single service task.
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    let mut reply = VolumeEnumerateReply {
        header: StorageReplyHeader::ok(sequence, size_of::<VolumeEnumerateReply>() as u32),
        count: 0,
        reserved: 0,
        entries: [VolumeEnumEntry {
            volume_id: [0; 16],
            first_lba: 0,
            block_count: 0,
            partition_index: 0,
            fs_type: STORAGE_FS_UNKNOWN,
            mode: 0,
            refusal_reason: 0,
            mounted: 0,
            label_len: 0,
            label: [0; 36],
            reserved: 0,
        }; MAX_STORAGE_VOLUMES],
    };
    // Safety: VOLUME_COUNT is written once by the single service task before
    // the request loop starts.
    let count = unsafe { VOLUME_COUNT.min(MAX_STORAGE_VOLUMES) };
    for index in 0..count {
        // Safety: the mount array and tombstones are static and single-task owned.
        let (record, mode, refusal, mounted) = unsafe {
            if let Some(state) = (&*mounts_ptr())[index].as_ref() {
                (
                    Some(state.record),
                    state.record.mode().protocol_code(),
                    state.record.refusal().code(),
                    1u32,
                )
            } else {
                (
                    TOMBSTONES[index],
                    0u32,
                    nova_filesystem::volume::VolumeRefusal::Unmounted.code(),
                    0u32,
                )
            }
        };
        let Some(record) = record else {
            continue;
        };
        if !authorization::volume_visible(caller, caller.sender_pid, record.grant()) {
            continue;
        }
        let mut label = [0u8; 36];
        let label_bytes = record.label_bytes();
        let label_len = label_bytes.len().min(label.len());
        label[..label_len].copy_from_slice(&label_bytes[..label_len]);
        reply.entries[index] = VolumeEnumEntry {
            volume_id: record.volume_id().bytes(),
            first_lba: record.first_lba(),
            block_count: record.block_count(),
            partition_index: record.partition_index(),
            fs_type: record.fs_type(),
            mode,
            refusal_reason: refusal,
            mounted,
            label_len: label_len as u32,
            label,
            reserved: 0,
        };
    }
    // Append partitions that were discovered but did not receive a volume
    // slot, in partition order, so unsupported and failed partitions remain
    // visible without changing the meaning of the first VOLUME_COUNT slots.
    // Safety: outcomes, partitions and tombstones are static and single-task
    // owned; discovery finished before the request loop started.
    let admin_visible = authorization::authorize_admin(caller, caller.sender_pid).is_ok();
    let appended = unsafe {
        let outcomes = &*core::ptr::addr_of!(PARTITION_OUTCOMES);
        let partitions = &*core::ptr::addr_of!(PARTITIONS);
        let total = PARTITION_COUNT.min(MAX_PARTITIONS);
        let (indices, appended_count) = if admin_visible {
            discovery::appended_non_slot_indices(&outcomes[..total], count, MAX_STORAGE_VOLUMES)
        } else {
            ([0usize; MAX_STORAGE_VOLUMES], 0usize)
        };
        for (offset, &position) in indices[..appended_count].iter().enumerate() {
            let outcome = outcomes[position];
            let Some(entry) = partitions.get(position) else {
                continue;
            };
            let (label, label_len) = partition_label(entry);
            reply.entries[count + offset] = VolumeEnumEntry {
                volume_id: outcome.volume_id,
                first_lba: entry.first_lba(),
                block_count: entry.block_count(),
                partition_index: entry.index(),
                fs_type: outcome.fs_type,
                mode: 0,
                refusal_reason: outcome.refusal,
                mounted: 0,
                label_len: label_len as u32,
                label,
                reserved: 0,
            };
        }
        count + appended_count
    };
    reply.count = appended as u32;
    Ok(reply)
}

#[inline(never)]
fn handle_partition_enumerate(
    sequence: u32,
    request: &PartitionEnumerateRequest,
    caller: &CallerIdentity,
) -> Result<PartitionEnumerateReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    authorization::authorize_admin(caller, caller.sender_pid).map_err(authorization_status)?;
    let mut reply = PartitionEnumerateReply {
        header: StorageReplyHeader::ok(sequence, size_of::<PartitionEnumerateReply>() as u32),
        total: 0,
        count: 0,
        next_index: 0,
        reserved: 0,
        entries: [PartitionEnumEntry::EMPTY; MAX_PARTITION_ENUM_ENTRIES],
    };
    let total = unsafe { PARTITION_COUNT.min(MAX_PARTITIONS) };
    reply.total = total as u32;
    let start = request.start_index as usize;
    if start >= total {
        reply.next_index = total as u32;
        return Ok(reply);
    }
    if request.max_entries == 0 {
        // No entries were consumed; resume at the same ordinal.
        reply.next_index = start as u32;
        return Ok(reply);
    }
    let limit = (request.max_entries as usize).min(MAX_PARTITION_ENUM_ENTRIES);
    let count = limit.min(total - start);
    // Safety: outcomes, partitions, mounts and tombstones are static and owned
    // by the single service task. Discovery is complete.
    unsafe {
        let outcomes = &*core::ptr::addr_of!(PARTITION_OUTCOMES);
        let partitions = &*core::ptr::addr_of!(PARTITIONS);
        let mounts =
            &*core::ptr::addr_of!(MOUNTS).cast::<[Option<VolumeState>; MAX_STORAGE_VOLUMES]>();
        let tombstones = &*core::ptr::addr_of!(TOMBSTONES);
        for offset in 0..count {
            let position = start + offset;
            let outcome = outcomes[position];
            let Some(entry) = partitions.get(position) else {
                reply.count = offset as u32;
                reply.next_index = (start + offset) as u32;
                return Ok(reply);
            };
            let (label, label_len) = partition_label(entry);
            let mut entry_outcome = outcome;
            let mut mount_mode = 0u32;
            if outcome.volume_index != STORAGE_VOLUME_INDEX_NONE {
                let volume = outcome.volume_index as usize;
                if let Some(state) = mounts.get(volume).and_then(|slot| slot.as_ref()) {
                    mount_mode = state.record.mode().protocol_code();
                    entry_outcome.overlay_live_mount(
                        state.record.mode() == MountMode::ReadWrite,
                        state.record.refusal().code(),
                    );
                } else if tombstones.get(volume).is_some_and(|slot| slot.is_some()) {
                    // The slot is retained as a tombstone after unmount; the
                    // partition remains visible but is not mounted.
                    entry_outcome.overlay_tombstone();
                }
            }
            reply.entries[offset] = PartitionEnumEntry {
                volume_id: outcome.volume_id,
                first_lba: entry.first_lba(),
                block_count: entry.block_count(),
                partition_index: entry.index(),
                volume_index: outcome.volume_index,
                state_bits: entry_outcome.state_bits,
                fs_type: outcome.fs_type,
                detected_fs_type: outcome.detected_fs,
                mount_mode,
                refusal_reason: entry_outcome.refusal,
                label_len: label_len as u32,
                label,
                reserved: 0,
            };
        }
    }
    reply.count = count as u32;
    reply.next_index = (start + count) as u32;
    Ok(reply)
}

#[inline(never)]
fn handle_storage_stats(sequence: u32, caller: &CallerIdentity) -> Result<StorageStatsReply, i32> {
    stack_sample();
    authorization::authorize_admin(caller, caller.sender_pid).map_err(authorization_status)?;
    // Safety: counters are updated only by the single service task.
    let (volume_count, partition_count, open_file_peak, open_dir_peak, stack_samples) = unsafe {
        (
            VOLUME_COUNT,
            PARTITION_COUNT,
            OPEN_FILE_PEAK,
            OPEN_DIR_PEAK,
            STACK_SAMPLES,
        )
    };
    Ok(StorageStatsReply {
        header: StorageReplyHeader::ok(sequence, size_of::<StorageStatsReply>() as u32),
        stack_limit_bytes: STORAGE_STACK_LIMIT_BYTES as u32,
        stack_high_water_bytes: stack_high_water_bytes(),
        static_table_budget_bytes: STATIC_TABLE_BUDGET_BYTES as u32,
        static_table_limit_bytes: STATIC_TABLE_BUDGET_LIMIT as u32,
        directory_cache_bytes: DIRECTORY_CACHE_BYTES as u32,
        directory_cache_limit_bytes: DIRECTORY_CACHE_BUDGET_LIMIT as u32,
        directory_cache_peak_entries: 0,
        directory_cache_peak_bytes: 0,
        request_buffer_bytes: REQUEST_BUFFER_BYTES as u32,
        largest_reply_record_bytes: LARGEST_REPLY_RECORD_BYTES as u32,
        open_file_limit: MAX_OPEN_FILES as u32,
        open_file_peak,
        open_dir_limit: MAX_OPEN_DIRS as u32,
        open_dir_peak,
        volume_limit: MAX_STORAGE_VOLUMES as u32,
        volume_count: volume_count as u32,
        partition_limit: MAX_PARTITIONS as u32,
        partition_count: partition_count as u32,
        stack_samples,
        reserved: 0,
    })
}

#[inline(never)]
fn handle_stat(
    sequence: u32,
    request: &StatRequest,
    caller: &CallerIdentity,
) -> Result<StatReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    let index = parse_volume_index(request.volume_index)?;
    let (path, length) = copy_path_request(&request.path, request.path_len)?;
    let path = path_str(&path, length).ok_or(STATUS_PATH_INVALID)?;
    let creds = nova_credentials(caller);

    let (is_dir, size) = with_mount(index, |state| -> Result<(bool, u64), i32> {
        authorization::authorize_read(caller, caller.sender_pid, state.record.grant())
            .map_err(authorization_status)?;
        match &mut state.fs {
            VolumeFs::FatRead(mount) => match mount.resolve_path(path).map_err(map_mount_error)? {
                ResolvedPath::Root => Ok((true, 0u64)),
                ResolvedPath::Entry(entry) => Ok((
                    entry.is_directory(),
                    if entry.is_directory() {
                        0
                    } else {
                        u64::from(entry.file_size())
                    },
                )),
            },
            VolumeFs::FatWrite(mount) => {
                let meta = mount.metadata(path).map_err(map_fat_write)?;
                Ok((
                    meta.is_directory,
                    if meta.is_directory {
                        0
                    } else {
                        u64::from(meta.size)
                    },
                ))
            }
            VolumeFs::Nova(mount) => {
                let stat = mount.stat(path, creds).map_err(map_novafs_error)?;
                let is_dir = stat.kind == EntryKind::Directory;
                Ok((is_dir, if is_dir { 0 } else { stat.size }))
            }
        }
    })
    .ok_or_else(|| missing_volume_status(caller, index))??;

    Ok(StatReply {
        header: StorageReplyHeader::ok(sequence, size_of::<StatReply>() as u32),
        is_dir: u32::from(is_dir),
        reserved: 0,
        size,
        reserved2: 0,
    })
}

fn open_read_file(
    state: &mut VolumeState,
    path: &str,
    caller: &CallerIdentity,
) -> Result<(FileBackend, u64), i32> {
    authorization::authorize_read(caller, caller.sender_pid, state.record.grant())
        .map_err(authorization_status)?;
    state
        .lifecycle
        .can_open(MountMode::ReadOnly)
        .map_err(map_error_class)?;
    let creds = nova_credentials(caller);
    let opened: Result<(FileBackend, u64), i32> = match &mut state.fs {
        VolumeFs::FatRead(mount) => {
            let handle = mount.open_path(path).map_err(map_mount_error)?;
            let size = mount.file_size(handle).map_err(map_mount_error)?;
            Ok((FileBackend::FatRead(handle), size))
        }
        VolumeFs::FatWrite(mount) => {
            let meta = mount.metadata(path).map_err(map_fat_write)?;
            if meta.is_directory {
                return Err(STATUS_IS_DIRECTORY);
            }
            Ok((FileBackend::FatPath, u64::from(meta.size)))
        }
        VolumeFs::Nova(mount) => {
            let stat = mount.stat(path, creds).map_err(map_novafs_error)?;
            if stat.kind != EntryKind::File {
                return Err(STATUS_IS_DIRECTORY);
            }
            Ok((FileBackend::NovaPath, stat.size))
        }
    };
    let (backend, size) = opened?;
    state
        .lifecycle
        .on_open_file(false)
        .map_err(map_error_class)?;
    Ok((backend, size))
}

#[inline(never)]
fn handle_open(
    sequence: u32,
    request: &OpenFileRequest,
    caller: &CallerIdentity,
) -> Result<OpenFileReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    let index = parse_volume_index(request.volume_index)?;
    let (path_bytes, length) = copy_path_request(&request.path, request.path_len)?;
    let path = path_str(&path_bytes, length).ok_or(STATUS_PATH_INVALID)?;

    let opened = with_mount(index, |state| open_read_file(state, path, caller))
        .ok_or_else(|| missing_volume_status(caller, index))??;
    let (backend, size) = opened;
    let Some((slot_index, service_handle)) = alloc_file_handle() else {
        let _ = with_mount(index, |state| {
            state.lifecycle.on_close_file();
            if let FileBackend::FatRead(handle) = backend {
                if let VolumeFs::FatRead(mount) = &mut state.fs {
                    let _ = mount.close(handle);
                }
            }
        });
        return Err(STATUS_TABLE_FULL);
    };

    unsafe {
        let slot = &mut OPEN_FILES[slot_index];
        slot.live = true;
        slot.volume = request.volume_index;
        slot.backend = backend;
        slot.writable = false;
        slot.size = size;
        slot.path = path_bytes;
        slot.path_len = length as u32;
        slot.owner = *caller;
    }
    note_open_file_peak();

    Ok(OpenFileReply {
        header: StorageReplyHeader::ok(sequence, size_of::<OpenFileReply>() as u32),
        file_handle: service_handle,
        size,
    })
}

fn live_file_slot(handle: u64) -> Result<(usize, OpenFileSlot), i32> {
    let (slot_index, generation) = decode_service_handle(handle)?;
    if slot_index >= MAX_OPEN_FILES {
        return Err(STATUS_INVALID_HANDLE);
    }
    // Safety: the handle table is static and single-task owned.
    let slot = unsafe { OPEN_FILES[slot_index] };
    if !slot.live || slot.generation != generation {
        return Err(STATUS_STALE_HANDLE);
    }
    Ok((slot_index, slot))
}

fn read_from_slot(
    slot: &OpenFileSlot,
    offset: u64,
    max_len: usize,
    data: &mut [u8],
    caller: &CallerIdentity,
) -> Result<usize, i32> {
    let limit = max_len.min(data.len());
    if limit == 0 {
        return Ok(0);
    }
    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    let (path_bytes, path_len) = copy_slot_path(slot)?;
    let path = path_str(&path_bytes, path_len).ok_or(STATUS_PATH_INVALID)?;

    let creds = nova_credentials(caller);
    let result = with_mount(volume_index, |state| -> Result<usize, i32> {
        authorization::authorize_read(caller, caller.sender_pid, state.record.grant())
            .map_err(authorization_status)?;
        match (&mut state.fs, slot.backend) {
            (VolumeFs::FatRead(mount), FileBackend::FatRead(handle)) => mount
                .read_at(handle, offset, &mut data[..limit])
                .map_err(map_mount_error),
            (VolumeFs::FatWrite(mount), FileBackend::FatPath) => mount
                .read_file_range(path, offset, &mut data[..limit])
                .map_err(map_fat_write),
            (VolumeFs::Nova(mount), FileBackend::NovaPath) => mount
                .read_file_range(path, offset, creds, &mut data[..limit])
                .map_err(map_novafs_error),
            _ => Err(STATUS_STALE_HANDLE),
        }
    })
    .ok_or(STATUS_NO_DEVICE)??;
    Ok(result)
}

#[inline(never)]
fn handle_read(
    sequence: u32,
    request: &ReadFileRequest,
    caller: &CallerIdentity,
) -> Result<ReadFileReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let (_slot_index, slot) = live_file_slot(request.file_handle)?;
    authorization::authorize_handle(&slot.owner, caller, caller.sender_pid)
        .map_err(handle_access_status)?;

    let max_len = (request.max_len as usize).min(MAX_STORAGE_READ_CHUNK_BYTES);
    let mut reply = ReadFileReply {
        header: StorageReplyHeader::ok(sequence, size_of::<ReadFileReply>() as u32),
        data_len: 0,
        reserved: 0,
        data: [0; MAX_STORAGE_READ_CHUNK_BYTES],
    };
    if max_len == 0 {
        return Ok(reply);
    }
    let count = read_from_slot(&slot, request.offset, max_len, &mut reply.data, caller)?;
    reply.data_len = count as u32;
    Ok(reply)
}

#[inline(never)]
fn handle_read_big(
    sequence: u32,
    request: &ReadBigRequest,
    caller: &CallerIdentity,
) -> Result<ReadBigReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let (_slot_index, slot) = live_file_slot(request.file_handle)?;
    authorization::authorize_handle(&slot.owner, caller, caller.sender_pid)
        .map_err(handle_access_status)?;

    let max_len = (request.max_len as usize).min(MAX_STORAGE_DATA_CHUNK_BYTES);
    let mut reply = ReadBigReply {
        header: StorageReplyHeader::ok(sequence, size_of::<ReadBigReply>() as u32),
        data_len: 0,
        reserved: 0,
        data: [0; MAX_STORAGE_DATA_CHUNK_BYTES],
    };
    if max_len == 0 {
        return Ok(reply);
    }
    let count = read_from_slot(&slot, request.offset, max_len, &mut reply.data, caller)?;
    reply.data_len = count as u32;
    Ok(reply)
}

#[inline(never)]
fn handle_close(
    sequence: u32,
    request: &CloseFileRequest,
    caller: &CallerIdentity,
) -> Result<CloseFileReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    let (slot_index, slot) = live_file_slot(request.file_handle)?;
    authorization::authorize_handle(&slot.owner, caller, caller.sender_pid)
        .map_err(handle_access_status)?;

    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    if let FileBackend::FatRead(handle) = slot.backend {
        let _ = with_mount(volume_index, |state| {
            if let VolumeFs::FatRead(mount) = &mut state.fs {
                let _ = mount.close(handle);
            }
        });
    }
    // Safety: validated live slot on the single service task.
    unsafe {
        OPEN_FILES[slot_index].live = false;
    }
    let _ = with_mount(volume_index, |state| {
        state.lifecycle.on_close_file();
    });
    Ok(CloseFileReply {
        header: StorageReplyHeader::ok(sequence, size_of::<CloseFileReply>() as u32),
        reserved: 0,
    })
}

// ============================================================
// WRITABLE OPERATIONS
// ============================================================

#[inline(never)]
fn handle_open_write(
    sequence: u32,
    request: &OpenWriteRequest,
    caller: &CallerIdentity,
) -> Result<OpenWriteReply, i32> {
    // Safety: discovery status is written once by the single service task.
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.reserved != 0 || request.create > 1 || request.truncate > 1 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let index = parse_volume_index(request.volume_index)?;
    let (path_bytes, length) = copy_path_request(&request.path, request.path_len)?;
    let path = path_str(&path_bytes, length).ok_or(STATUS_PATH_INVALID)?;
    if path == "/" {
        return Err(STATUS_IS_DIRECTORY);
    }

    // Reserve the handle slot before any create/truncate mutation so a full
    // file table cannot leave a changed file behind on error.
    let Some((slot_index, service_handle)) = alloc_file_handle() else {
        return Err(STATUS_TABLE_FULL);
    };
    let backend = with_mount(index, |state| match state.fs {
        VolumeFs::FatWrite(_) => FileBackend::FatPath,
        VolumeFs::Nova(_) => FileBackend::NovaPath,
        VolumeFs::FatRead(_) => FileBackend::None,
    })
    .ok_or_else(|| missing_volume_status(caller, index))?;

    let creds = nova_credentials(caller);
    let size = with_mount(index, |state| -> Result<u64, i32> {
        ensure_volume_writable(state, caller)?;
        match &mut state.fs {
            VolumeFs::FatWrite(mount) => {
                let existing = match mount.metadata(path) {
                    Ok(meta) => Some(meta),
                    Err(FatWriteError::NotFound) => None,
                    Err(error) => return Err(map_fat_write(error)),
                };
                if let Some(meta) = existing {
                    if meta.is_directory {
                        return Err(STATUS_IS_DIRECTORY);
                    }
                    if request.truncate == 1 {
                        state.lifecycle.mark_dirty();
                        let result = mount.truncate(path, 0);
                        if result.is_ok() {
                            state.lifecycle.mark_clean();
                        }
                        result.map_err(map_fat_write)?;
                        Ok(0)
                    } else {
                        Ok(u64::from(meta.size))
                    }
                } else {
                    if request.create == 0 {
                        return Err(STATUS_NOT_FOUND);
                    }
                    state.lifecycle.mark_dirty();
                    let result = mount.create_file(path);
                    if result.is_ok() {
                        state.lifecycle.mark_clean();
                    }
                    result.map_err(map_fat_write)?;
                    Ok(0)
                }
            }
            VolumeFs::Nova(mount) => {
                let existing = match mount.stat(path, creds) {
                    Ok(stat) => Some(stat),
                    Err(FsError::NotFound) => None,
                    Err(error) => return Err(map_novafs_error(error)),
                };
                if let Some(stat) = existing {
                    if stat.kind != EntryKind::File {
                        return Err(STATUS_IS_DIRECTORY);
                    }
                    if request.truncate == 1 {
                        state.lifecycle.mark_dirty();
                        let result = mount.truncate_file(path, 0, creds, 0);
                        if result.is_ok() {
                            state.lifecycle.mark_clean();
                        }
                        result.map_err(map_novafs_error)?;
                        Ok(0)
                    } else {
                        Ok(stat.size)
                    }
                } else {
                    if request.create == 0 {
                        return Err(STATUS_NOT_FOUND);
                    }
                    state.lifecycle.mark_dirty();
                    let result = mount.create_file(path, creds, 0);
                    if result.is_ok() {
                        state.lifecycle.mark_clean();
                    }
                    result.map_err(map_novafs_error)?;
                    Ok(0)
                }
            }
            VolumeFs::FatRead(_) => Err(STATUS_NOT_SUPPORTED),
        }
    })
    .ok_or_else(|| missing_volume_status(caller, index))??;

    match with_mount(index, |state| state.lifecycle.on_open_file(true)) {
        Some(Ok(())) => {}
        Some(Err(class)) => return Err(map_error_class(class)),
        None => return Err(STATUS_NO_DEVICE),
    }
    // Safety: slot_index came from alloc_file_handle on the single service
    // task and the slot is not live until this write.
    unsafe {
        let slot = &mut OPEN_FILES[slot_index];
        slot.live = true;
        slot.volume = request.volume_index;
        slot.backend = backend;
        slot.writable = true;
        slot.size = size;
        slot.path = path_bytes;
        slot.path_len = length as u32;
        slot.owner = *caller;
    }
    note_open_file_peak();
    Ok(OpenWriteReply {
        header: StorageReplyHeader::ok(sequence, size_of::<OpenWriteReply>() as u32),
        file_handle: service_handle,
        size,
    })
}

#[inline(never)]
fn handle_write(
    sequence: u32,
    request: &WriteFileRequest,
    caller: &CallerIdentity,
) -> Result<WriteFileReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let data_len = usize::try_from(request.data_len).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    if data_len > MAX_STORAGE_DATA_CHUNK_BYTES {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let (slot_index, slot) = live_file_slot(request.file_handle)?;
    authorization::authorize_handle(&slot.owner, caller, caller.sender_pid)
        .map_err(handle_access_status)?;
    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    let (path_bytes, path_len) = copy_slot_path(&slot)?;
    let path = path_str(&path_bytes, path_len).ok_or(STATUS_PATH_INVALID)?;
    let creds = nova_credentials(caller);
    let end = request
        .offset
        .checked_add(data_len as u64)
        .ok_or(STATUS_INVALID_ARGUMENT)?;

    let written = with_mount(volume_index, |state| -> Result<u32, i32> {
        check_open_write_slot(state, &slot, caller)?;
        state.lifecycle.mark_dirty();
        match (&mut state.fs, slot.backend) {
            (VolumeFs::FatWrite(mount), FileBackend::FatPath) => {
                if end > u64::from(u32::MAX) {
                    return Err(STATUS_IO);
                }
                let count = mount
                    .write_file_range(path, request.offset, &request.data[..data_len])
                    .map_err(map_fat_write)?;
                if count != data_len {
                    return Err(STATUS_IO);
                }
                state.lifecycle.mark_clean();
                if end > slot.size {
                    unsafe {
                        OPEN_FILES[slot_index].size = end;
                    }
                }
                Ok(count as u32)
            }
            (VolumeFs::Nova(mount), FileBackend::NovaPath) => {
                if end > MAX_FILE_BYTES {
                    return Err(STATUS_IO);
                }
                mount
                    .write_file(path, request.offset, &request.data[..data_len], creds, 0)
                    .map_err(map_novafs_error)?;
                state.lifecycle.mark_clean();
                if end > slot.size {
                    unsafe {
                        OPEN_FILES[slot_index].size = end;
                    }
                }
                Ok(data_len as u32)
            }
            _ => Err(STATUS_STALE_HANDLE),
        }
    })
    .ok_or_else(|| missing_volume_status(caller, volume_index))??;

    Ok(WriteFileReply {
        header: StorageReplyHeader::ok(sequence, size_of::<WriteFileReply>() as u32),
        written,
        reserved: 0,
    })
}

#[inline(never)]
fn handle_truncate(
    sequence: u32,
    request: &TruncateFileRequest,
    caller: &CallerIdentity,
) -> Result<TruncateFileReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    let (slot_index, slot) = live_file_slot(request.file_handle)?;
    authorization::authorize_handle(&slot.owner, caller, caller.sender_pid)
        .map_err(handle_access_status)?;
    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    let (path_bytes, path_len) = copy_slot_path(&slot)?;
    let path = path_str(&path_bytes, path_len).ok_or(STATUS_PATH_INVALID)?;
    let creds = nova_credentials(caller);

    let size = with_mount(volume_index, |state| -> Result<u64, i32> {
        check_open_write_slot(state, &slot, caller)?;
        state.lifecycle.mark_dirty();
        match (&mut state.fs, slot.backend) {
            (VolumeFs::FatWrite(mount), FileBackend::FatPath) => {
                let size = u32::try_from(request.size).map_err(|_| STATUS_IO)?;
                mount.truncate(path, size).map_err(map_fat_write)?;
                state.lifecycle.mark_clean();
                Ok(u64::from(size))
            }
            (VolumeFs::Nova(mount), FileBackend::NovaPath) => {
                mount
                    .truncate_file(path, request.size, creds, 0)
                    .map_err(map_novafs_error)?;
                state.lifecycle.mark_clean();
                Ok(request.size)
            }
            _ => Err(STATUS_STALE_HANDLE),
        }
    })
    .ok_or(STATUS_NO_DEVICE)??;
    unsafe {
        OPEN_FILES[slot_index].size = size;
    }
    Ok(TruncateFileReply {
        header: StorageReplyHeader::ok(sequence, size_of::<TruncateFileReply>() as u32),
        size,
    })
}

#[inline(never)]
fn handle_create_or_mkdir(
    sequence: u32,
    request: &CreateRequest,
    mkdir: bool,
    caller: &CallerIdentity,
) -> Result<FileOpReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    let index = parse_volume_index(request.volume_index)?;
    let (path_bytes, length) = copy_path_request(&request.path, request.path_len)?;
    let path = path_str(&path_bytes, length).ok_or(STATUS_PATH_INVALID)?;
    if path == "/" {
        return Err(if mkdir {
            STATUS_STATE
        } else {
            STATUS_IS_DIRECTORY
        });
    }
    let creds = nova_credentials(caller);
    with_mount(index, |state| -> Result<(), i32> {
        ensure_volume_writable(state, caller)?;
        state.lifecycle.mark_dirty();
        let result = match &mut state.fs {
            VolumeFs::FatWrite(mount) => {
                if mkdir {
                    mount.mkdir(path).map_err(map_fat_write)
                } else {
                    mount.create_file(path).map_err(map_fat_write)
                }
            }
            VolumeFs::Nova(mount) => {
                if mkdir {
                    mount.mkdir(path, creds, 0).map_err(map_novafs_error)
                } else {
                    mount.create_file(path, creds, 0).map_err(map_novafs_error)
                }
            }
            VolumeFs::FatRead(_) => Err(STATUS_NOT_SUPPORTED),
        };
        if result.is_ok() {
            state.lifecycle.mark_clean();
        }
        result
    })
    .ok_or_else(|| missing_volume_status(caller, index))??;
    Ok(FileOpReply {
        header: StorageReplyHeader::ok(sequence, size_of::<FileOpReply>() as u32),
        reserved: 0,
    })
}

fn join_child_path(
    parent: &str,
    name: &str,
    out: &mut [u8; MAX_STORAGE_PATH_BYTES],
) -> Result<usize, i32> {
    let parent = parent.trim_end_matches('/');
    let name = name.trim_start_matches('/');
    if name.is_empty()
        || name.len() > MAX_PATH_COMPONENT_BYTES
        || name
            .bytes()
            .any(|byte| byte == b'/' || byte == b'\\' || byte == 0 || byte < 0x20 || byte == 0x7f)
        || parent.len() > out.len()
        || parent
            .bytes()
            .any(|byte| byte == b'\\' || byte == 0 || byte < 0x20 || byte == 0x7f)
    {
        return Err(STATUS_NAME_TOO_LONG);
    }
    let needed = parent
        .len()
        .checked_add(1)
        .and_then(|value| value.checked_add(name.len()))
        .ok_or(STATUS_NAME_TOO_LONG)?;
    if needed > out.len() {
        return Err(STATUS_NAME_TOO_LONG);
    }
    out[..parent.len()].copy_from_slice(parent.as_bytes());
    out[parent.len()] = b'/';
    out[parent.len() + 1..needed].copy_from_slice(name.as_bytes());
    Ok(needed)
}

fn remove_fat_tree(state: &mut VolumeState, path: &str, depth: usize) -> Result<(), i32> {
    if depth > MAX_RECURSIVE_DEPTH {
        return Err(STATUS_IO);
    }
    let meta = match &mut state.fs {
        VolumeFs::FatWrite(mount) => match mount.metadata(path) {
            Ok(meta) => meta,
            Err(error) => return Err(map_fat_write(error)),
        },
        _ => return Err(STATUS_STATE),
    };
    if !meta.is_directory {
        return match &mut state.fs {
            VolumeFs::FatWrite(mount) => mount.delete_file(path).map_err(map_fat_write),
            _ => Err(STATUS_STATE),
        };
    }
    let mut names = [([0u8; MAX_STORAGE_NAME_BYTES], 0usize); MAX_RECURSIVE_ENTRIES];
    let mut count = 0usize;
    let mut too_many = false;
    if let VolumeFs::FatWrite(mount) = &mut state.fs {
        mount
            .list_directory(path, |name, _is_dir, _size| {
                if count >= MAX_RECURSIVE_ENTRIES {
                    too_many = true;
                    return;
                }
                let bytes = name.as_bytes();
                if bytes.len() > MAX_STORAGE_NAME_BYTES {
                    too_many = true;
                    return;
                }
                names[count].0[..bytes.len()].copy_from_slice(bytes);
                names[count].1 = bytes.len();
                count += 1;
            })
            .map_err(map_fat_write)?;
    }
    if too_many {
        return Err(STATUS_IO);
    }
    for index in 0..count {
        let name = core::str::from_utf8(&names[index].0[..names[index].1])
            .map_err(|_| STATUS_PATH_INVALID)?;
        let mut child = [0u8; MAX_STORAGE_PATH_BYTES];
        let child_len = join_child_path(path, name, &mut child)?;
        let child_str =
            core::str::from_utf8(&child[..child_len]).map_err(|_| STATUS_PATH_INVALID)?;
        remove_fat_tree(state, child_str, depth + 1)?;
    }
    match &mut state.fs {
        VolumeFs::FatWrite(mount) => mount.remove_dir(path).map_err(map_fat_write),
        _ => Err(STATUS_STATE),
    }
}

fn remove_nova_tree(
    state: &mut VolumeState,
    path: &str,
    depth: usize,
    creds: Credentials,
) -> Result<(), i32> {
    if depth > MAX_RECURSIVE_DEPTH {
        return Err(STATUS_IO);
    }
    let stat = match &mut state.fs {
        VolumeFs::Nova(mount) => mount.stat(path, creds).map_err(map_novafs_error)?,
        _ => return Err(STATUS_STATE),
    };
    if stat.kind != EntryKind::Directory {
        return match &mut state.fs {
            VolumeFs::Nova(mount) => mount.remove(path, creds, 0).map_err(map_novafs_error),
            _ => Err(STATUS_STATE),
        };
    }
    let mut entries = [DirEntryInfo::EMPTY; MAX_DIR_ENTRIES];
    let count = match &mut state.fs {
        VolumeFs::Nova(mount) => mount
            .list_dir(path, creds, &mut entries)
            .map_err(map_novafs_error)?,
        _ => return Err(STATUS_STATE),
    };
    let bounded = count.min(MAX_DIR_ENTRIES);
    for entry in &entries[..bounded] {
        let name = entry.name_str();
        let mut child = [0u8; MAX_STORAGE_PATH_BYTES];
        let child_len = join_child_path(path, name, &mut child)?;
        let child_str =
            core::str::from_utf8(&child[..child_len]).map_err(|_| STATUS_PATH_INVALID)?;
        remove_nova_tree(state, child_str, depth + 1, creds)?;
    }
    match &mut state.fs {
        VolumeFs::Nova(mount) => mount.remove(path, creds, 0).map_err(map_novafs_error),
        _ => Err(STATUS_STATE),
    }
}

#[inline(never)]
fn handle_remove(
    sequence: u32,
    request: &RemoveRequest,
    caller: &CallerIdentity,
) -> Result<FileOpReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.reserved != 0 || request.recurse > 1 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let index = parse_volume_index(request.volume_index)?;
    let (path_bytes, length) = copy_path_request(&request.path, request.path_len)?;
    let path = path_str(&path_bytes, length).ok_or(STATUS_PATH_INVALID)?;
    if path == "/" {
        return Err(STATUS_IS_DIRECTORY);
    }
    let creds = nova_credentials(caller);
    with_mount(index, |state| -> Result<(), i32> {
        ensure_volume_writable(state, caller)?;
        state.lifecycle.mark_dirty();
        let result = match &mut state.fs {
            VolumeFs::FatWrite(mount) => {
                let meta = match mount.metadata(path) {
                    Ok(meta) => meta,
                    Err(error) => return Err(map_fat_write(error)),
                };
                if meta.is_directory {
                    if request.recurse == 1 {
                        remove_fat_tree(state, path, 0)
                    } else {
                        mount.remove_dir(path).map_err(map_fat_write)
                    }
                } else {
                    mount.delete_file(path).map_err(map_fat_write)
                }
            }
            VolumeFs::Nova(mount) => {
                let stat = match mount.stat(path, creds) {
                    Ok(stat) => stat,
                    Err(error) => return Err(map_novafs_error(error)),
                };
                if stat.kind == EntryKind::Directory && request.recurse == 1 {
                    remove_nova_tree(state, path, 0, creds)
                } else {
                    mount.remove(path, creds, 0).map_err(map_novafs_error)
                }
            }
            VolumeFs::FatRead(_) => Err(STATUS_NOT_SUPPORTED),
        };
        if result.is_ok() {
            state.lifecycle.mark_clean();
        }
        result
    })
    .ok_or_else(|| missing_volume_status(caller, index))??;
    Ok(FileOpReply {
        header: StorageReplyHeader::ok(sequence, size_of::<FileOpReply>() as u32),
        reserved: 0,
    })
}

#[inline(never)]
fn handle_rename(
    sequence: u32,
    request: &RenameRequest,
    caller: &CallerIdentity,
) -> Result<FileOpReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let index = parse_volume_index(request.volume_index)?;
    let (old_bytes, old_len) = validate_path(&request.old_path, request.old_len)?;
    let (new_bytes, new_len) = validate_path(&request.new_path, request.new_len)?;
    let old_path = path_str(&old_bytes, old_len).ok_or(STATUS_PATH_INVALID)?;
    let new_path = path_str(&new_bytes, new_len).ok_or(STATUS_PATH_INVALID)?;
    if old_path == "/" || new_path == "/" {
        return Err(STATUS_IS_DIRECTORY);
    }
    let creds = nova_credentials(caller);
    with_mount(index, |state| -> Result<(), i32> {
        ensure_volume_writable(state, caller)?;
        state.lifecycle.mark_dirty();
        let result = match &mut state.fs {
            VolumeFs::FatWrite(mount) => mount.rename(old_path, new_path).map_err(map_fat_write),
            VolumeFs::Nova(mount) => mount
                .rename(old_path, new_path, creds, 0)
                .map_err(map_novafs_error),
            VolumeFs::FatRead(_) => Err(STATUS_NOT_SUPPORTED),
        };
        if result.is_ok() {
            state.lifecycle.mark_clean();
        }
        result
    })
    .ok_or_else(|| missing_volume_status(caller, index))??;
    Ok(FileOpReply {
        header: StorageReplyHeader::ok(sequence, size_of::<FileOpReply>() as u32),
        reserved: 0,
    })
}

fn flush_volume_inner(index: usize) -> Result<(), i32> {
    let result = with_mount(index, |state| -> Result<(), i32> {
        if !state.lifecycle.is_mounted() {
            return Err(STATUS_NO_DEVICE);
        }
        if !state.record.mode().allows_write() || state.record.refusal().blocks_write() {
            return Ok(());
        }
        match &mut state.fs {
            VolumeFs::FatRead(_) => Ok(()),
            VolumeFs::FatWrite(mount) => mount.flush().map_err(map_fat_write),
            VolumeFs::Nova(mount) => {
                if matches!(mount.state(), MountState::ReadWrite) {
                    mount.fsync().map_err(map_novafs_error)
                } else {
                    Ok(())
                }
            }
        }
    });
    let result = match result {
        Some(inner) => inner,
        None => Err(STATUS_NO_DEVICE),
    };
    match result {
        Ok(()) => {
            let _ = with_mount(index, |state| {
                state.lifecycle.mark_clean();
            });
            Ok(())
        }
        Err(error) => {
            if error != STATUS_NO_DEVICE {
                let _ = with_mount(index, |state| {
                    state.lifecycle.mark_dirty();
                });
            }
            Err(error)
        }
    }
}

#[inline(never)]
fn handle_flush(sequence: u32, caller: &CallerIdentity) -> Result<FileOpReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    authorization::authorize_admin(caller, caller.sender_pid).map_err(authorization_status)?;
    // Safety: VOLUME_COUNT is written once by the single service task before
    // the request loop starts.
    let count = unsafe { VOLUME_COUNT.min(MAX_STORAGE_VOLUMES) };
    let mut first_error = None;
    for index in 0..count {
        let status = match flush_volume_inner(index) {
            Ok(()) => STATUS_OK,
            Err(STATUS_NO_DEVICE) => STATUS_NO_DEVICE,
            Err(error) => {
                if first_error.is_none() {
                    first_error = Some(error);
                }
                error
            }
        };
        // One complete line per volume proves that a failure on one volume
        // does not stop later volumes from being attempted.
        log_three_fields(
            "[STORAGE] global flush volume ",
            index as u64,
            " status ",
            i64::from(status),
        );
        write_bytes(
            b"
",
        );
    }
    if let Some(error) = first_error {
        return Err(error);
    }
    Ok(FileOpReply {
        header: StorageReplyHeader::ok(sequence, size_of::<FileOpReply>() as u32),
        reserved: 0,
    })
}

#[inline(never)]
fn handle_flush_volume(
    sequence: u32,
    request: &FlushVolumeRequest,
    caller: &CallerIdentity,
) -> Result<FileOpReply, i32> {
    // Safety: discovery status is written once by the single service task.
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let index = parse_volume_index(request.volume_index)?;
    let Some((writable_mount, grant)) = with_mount(index, |state| {
        (state.record.mode().allows_write(), *state.record.grant())
    }) else {
        let authorized = if let Some(record) = unsafe { TOMBSTONES[index] } {
            authorization::authorize_flush_volume(
                caller,
                caller.sender_pid,
                record.grant(),
                record.mode().allows_write(),
            )
            .is_ok()
                || authorization::authorize_unmount(caller, caller.sender_pid).is_ok()
        } else {
            authorization::authorize_unmount(caller, caller.sender_pid).is_ok()
        };
        return Err(if authorized {
            STATUS_NO_DEVICE
        } else {
            STATUS_PERMISSION
        });
    };
    authorization::authorize_flush_volume(caller, caller.sender_pid, &grant, writable_mount)
        .map_err(authorization_status)?;
    flush_volume_inner(index)?;
    Ok(FileOpReply {
        header: StorageReplyHeader::ok(sequence, size_of::<FileOpReply>() as u32),
        reserved: 0,
    })
}

#[inline(never)]
fn handle_unmount(
    sequence: u32,
    request: &UnmountRequest,
    caller: &CallerIdentity,
) -> Result<FileOpReply, i32> {
    // Safety: discovery status is written once by the single service task.
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.flags & !STORAGE_UNMOUNT_FLAG_FORCE != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let index = parse_volume_index(request.volume_index)?;
    authorization::authorize_unmount(caller, caller.sender_pid).map_err(authorization_status)?;
    let volume_index = request.volume_index;
    let force = request.flags == STORAGE_UNMOUNT_FLAG_FORCE;
    let plan = with_mount(index, |state| state.lifecycle.unmount_plan(force))
        .ok_or(STATUS_NO_DEVICE)?
        .map_err(map_error_class)?;
    if plan.flush {
        if let Err(error) = flush_volume_inner(index) {
            let dirty = with_mount(index, |state| state.lifecycle.is_dirty()).unwrap_or(false);
            if dirty {
                log_three_fields(
                    "[STORAGE] unmount refused dirty volume ",
                    u64::from(volume_index),
                    " status ",
                    i64::from(error),
                );
            } else {
                log_three_fields(
                    "[STORAGE] unmount refused volume ",
                    u64::from(volume_index),
                    " status ",
                    i64::from(error),
                );
            }
            write_bytes(
                b"
",
            );
            return Err(error);
        }
    }
    // The flush succeeded (or was not needed). Close read-only backend
    // handles, then invalidate every file and directory handle on this
    // volume. A failed flush returned above, so the mount stays intact.
    // Safety: tables and the mount array are static and single-task owned.
    unsafe {
        let files = &mut *core::ptr::addr_of_mut!(OPEN_FILES);
        for slot in files.iter_mut() {
            if !slot.live || slot.volume != volume_index {
                continue;
            }
            if let FileBackend::FatRead(handle) = slot.backend {
                let _ = with_mount(index, |state| {
                    if let VolumeFs::FatRead(mount) = &mut state.fs {
                        let _ = mount.close(handle);
                    }
                });
            }
            slot.live = false;
        }
        let dirs = &mut *core::ptr::addr_of_mut!(OPEN_DIRS);
        for slot in dirs.iter_mut() {
            if slot.live && slot.volume == volume_index {
                slot.live = false;
            }
        }
        if let Some(state) = (&mut *mounts_ptr())[index].as_mut() {
            TOMBSTONES[index] = Some(state.record);
            state.lifecycle.complete_unmount();
        }
        (&mut *mounts_ptr())[index] = None;
    }
    Ok(FileOpReply {
        header: StorageReplyHeader::ok(sequence, size_of::<FileOpReply>() as u32),
        reserved: 0,
    })
}

// ============================================================
// DIRECTORY OPERATIONS
// ============================================================

#[inline(never)]
fn handle_open_dir(
    sequence: u32,
    request: &OpenDirRequest,
    caller: &CallerIdentity,
) -> Result<OpenDirReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    let index = parse_volume_index(request.volume_index)?;
    let (path_bytes, length) = copy_path_request(&request.path, request.path_len)?;
    let path = path_str(&path_bytes, length).ok_or(STATUS_PATH_INVALID)?;

    let creds = nova_credentials(caller);
    let is_dir = with_mount(index, |state| -> Result<bool, i32> {
        authorization::authorize_read(caller, caller.sender_pid, state.record.grant())
            .map_err(authorization_status)?;
        state
            .lifecycle
            .can_open(MountMode::ReadOnly)
            .map_err(map_error_class)?;
        match &mut state.fs {
            VolumeFs::FatRead(mount) => {
                let resolved = mount.resolve_path(path).map_err(map_mount_error)?;
                Ok(resolved.is_directory())
            }
            VolumeFs::FatWrite(mount) => {
                let meta = mount.metadata(path).map_err(map_fat_write)?;
                Ok(meta.is_directory)
            }
            VolumeFs::Nova(mount) => {
                let stat = mount.stat(path, creds).map_err(map_novafs_error)?;
                Ok(stat.kind == EntryKind::Directory)
            }
        }
    })
    .ok_or_else(|| missing_volume_status(caller, index))??;

    if !is_dir {
        return Err(STATUS_NOT_DIRECTORY);
    }

    let Some((slot_index, service_handle)) = alloc_dir_handle() else {
        return Err(STATUS_TABLE_FULL);
    };
    match with_mount(index, |state| state.lifecycle.on_open_dir()) {
        Some(Ok(())) => {}
        Some(Err(class)) => return Err(map_error_class(class)),
        None => return Err(STATUS_NO_DEVICE),
    }

    unsafe {
        OPEN_DIRS[slot_index] = OpenDirSlot {
            live: true,
            generation: OPEN_DIRS[slot_index].generation,
            volume: request.volume_index,
            path: path_bytes,
            path_len: length as u32,
            cursor: 0,
            expected_token: 0,
            owner: *caller,
        };
    }
    note_open_dir_peak();

    Ok(OpenDirReply {
        header: StorageReplyHeader::ok(sequence, size_of::<OpenDirReply>() as u32),
        dir_handle: service_handle,
        reserved: 0,
    })
}

fn encode_utf16(units: &[u16], output: &mut [u8; MAX_STORAGE_NAME_BYTES]) -> u32 {
    let mut length = 0usize;
    let mut index = 0usize;

    while index < units.len() {
        let unit = units[index];
        let scalar = if (0xd800..=0xdbff).contains(&unit) {
            if index + 1 < units.len() && (0xdc00..=0xdfff).contains(&units[index + 1]) {
                let value = 0x1_0000
                    + ((u32::from(unit) - 0xd800) << 10)
                    + (u32::from(units[index + 1]) - 0xdc00);
                index += 1;
                value
            } else {
                0xfffd
            }
        } else if (0xdc00..=0xdfff).contains(&unit) {
            0xfffd
        } else {
            u32::from(unit)
        };
        index += 1;

        let character = core::char::from_u32(scalar).unwrap_or('\u{fffd}');
        let mut buffer = [0u8; 4];
        let encoded = character.encode_utf8(&mut buffer).as_bytes();
        if length + encoded.len() > MAX_STORAGE_NAME_BYTES - 1 {
            break;
        }
        output[length..length + encoded.len()].copy_from_slice(encoded);
        length += encoded.len();
    }

    length as u32
}

fn append_short_component(
    part: &[u8],
    output: &mut [u8; MAX_STORAGE_NAME_BYTES],
    length: &mut usize,
) -> bool {
    for byte in part {
        if *length >= MAX_STORAGE_NAME_BYTES - 1 {
            return false;
        }
        output[*length] = if byte.is_ascii() && *byte >= 0x20 && *byte != 0x7f {
            *byte
        } else {
            b'?'
        };
        *length += 1;
    }
    true
}

fn encode_short_name(slot: &DirectorySlot<'_>, output: &mut [u8; MAX_STORAGE_NAME_BYTES]) -> u32 {
    let entry = slot.entry();
    let name = entry.name();
    let mut length = 0usize;
    let _ = append_short_component(name.base(), output, &mut length);
    let extension = name.extension();
    if !extension.is_empty() {
        if length < MAX_STORAGE_NAME_BYTES - 1 {
            output[length] = b'.';
            length += 1;
        }

        let _ = append_short_component(extension, output, &mut length);
    }
    length as u32
}

const fn empty_dir_entry() -> DirEntry {
    DirEntry {
        name_len: 0,
        is_dir: 0,
        size: 0,
        cookie: 0,
        reserved: 0,
        name: [0; MAX_STORAGE_NAME_BYTES],
    }
}

fn fill_entry_from_slot(slot: DirectorySlot<'_>, output: &mut DirEntry) -> bool {
    let entry = slot.entry();
    let short = entry.name();

    // Skip dot directory entries; they are not part of the namespace listing.
    let short_is_dot = (short.base() == b"." && short.extension().is_empty())
        || (short.base() == b".." && short.extension().is_empty());
    if short_is_dot {
        return false;
    }

    let mut name = [0u8; MAX_STORAGE_NAME_BYTES];
    let name_length = if let Some(long_name) = slot.long_name() {
        let units = long_name.units();
        if units.is_empty() {
            encode_short_name(&slot, &mut name)
        } else {
            encode_utf16(units, &mut name)
        }
    } else {
        encode_short_name(&slot, &mut name)
    };

    output.name = name;
    output.name_len = name_length.min((MAX_STORAGE_NAME_BYTES - 1) as u32);
    output.is_dir = u32::from(entry.is_directory());
    output.size = if entry.is_directory() {
        0
    } else {
        u64::from(entry.file_size())
    };
    true
}

fn next_continuation_token(slot_index: usize, generation: u64) -> u64 {
    // Safety: the counter is updated only by the single service task.
    let counter = unsafe {
        CONTINUATION_COUNTER = CONTINUATION_COUNTER.wrapping_add(1);
        CONTINUATION_COUNTER
    };
    let mut mixed = counter.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ generation.wrapping_mul(0xBF58_476D_1CE4_E5B9)
        ^ ((slot_index as u64 + 1) << 32)
        ^ 0xD1B5_4A32_D192_ED03;
    mixed ^= mixed >> 30;
    mixed = mixed.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed ^= mixed >> 27;
    mixed = mixed.wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^= mixed >> 31;
    if (mixed as u32) == 0 {
        mixed = (mixed & 0xFFFF_FFFF_0000_0000) | 1;
    }
    if mixed == 0 { 1 } else { mixed }
}

enum DirToken {
    Modern(u64),
    Legacy(u32),
}

struct DirectoryPageResult {
    entries: [DirEntry; MAX_DIR_ENTRIES_PER_REPLY],
    count: usize,
    has_more: bool,
    next_token: u64,
}

fn live_dir_slot(dir_handle: u64) -> Result<(usize, u64, OpenDirSlot), i32> {
    let (slot_index, generation) = decode_service_handle(dir_handle)?;
    if slot_index >= MAX_OPEN_DIRS {
        return Err(STATUS_INVALID_HANDLE);
    }
    // Safety: the directory table is static and single-task owned.
    let slot = unsafe { OPEN_DIRS[slot_index] };
    if !slot.live || slot.generation != generation {
        return Err(STATUS_STALE_HANDLE);
    }
    Ok((slot_index, generation, slot))
}

fn collect_directory_page(
    slot_index: usize,
    generation: u64,
    slot: &OpenDirSlot,
    token: DirToken,
    max_entries: u32,
    caller: &CallerIdentity,
) -> Result<DirectoryPageResult, i32> {
    let start_cursor = match token {
        DirToken::Modern(value) => {
            if value == 0 {
                0
            } else if slot.expected_token == 0 || slot.expected_token != value {
                return Err(STATUS_STALE_CONTINUATION);
            } else {
                slot.cursor
            }
        }
        DirToken::Legacy(value) => {
            if value == 0 {
                0
            } else if slot.expected_token == 0 || (slot.expected_token as u32) != value {
                return Err(STATUS_STALE_CONTINUATION);
            } else {
                slot.cursor
            }
        }
    };

    let path_length = slot.path_len as usize;
    if path_length == 0 || path_length > MAX_STORAGE_PATH_BYTES {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let path = path_str(&slot.path, path_length).ok_or(STATUS_PATH_INVALID)?;
    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    let limit = usize::try_from(max_entries)
        .map_err(|_| STATUS_INVALID_ARGUMENT)?
        .min(MAX_DIR_ENTRIES_PER_REPLY);
    if limit == 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }

    let mut entries = [empty_dir_entry(); MAX_DIR_ENTRIES_PER_REPLY];
    let mut count = 0usize;
    let mut next_cursor = start_cursor;
    let mut has_more = false;

    let creds = nova_credentials(caller);
    with_mount(volume_index, |state| -> Result<(), i32> {
        authorization::authorize_read(caller, caller.sender_pid, state.record.grant())
            .map_err(authorization_status)?;
        state
            .lifecycle
            .can_open(MountMode::ReadOnly)
            .map_err(map_error_class)?;
        match &mut state.fs {
            VolumeFs::FatRead(mount) => {
                let start = u32::try_from(start_cursor).map_err(|_| STATUS_STALE_CONTINUATION)?;
                let page: DirectoryPage = mount
                    .enumerate_directory_path_from(path, u64::from(start), |directory_slot| {
                        let mut item = empty_dir_entry();
                        if !fill_entry_from_slot(directory_slot, &mut item) {
                            return true;
                        }
                        if count >= limit {
                            return false;
                        }
                        entries[count] = item;
                        count += 1;
                        true
                    })
                    .map_err(map_mount_error)?;
                next_cursor = u64::from(page.next_entry);
                has_more = page.more;
                Ok(())
            }
            VolumeFs::FatWrite(mount) => {
                let start = u32::try_from(start_cursor).map_err(|_| STATUS_STALE_CONTINUATION)?;
                let page: DirectoryListPage = mount
                    .list_directory_page_from(path, start, |name, is_dir, size| {
                        if count >= limit {
                            return false;
                        }
                        let bytes = name.as_bytes();
                        let length = bytes.len().min(MAX_STORAGE_NAME_BYTES - 1);
                        let mut item = empty_dir_entry();
                        item.name[..length].copy_from_slice(&bytes[..length]);
                        item.name_len = length as u32;
                        item.is_dir = u32::from(is_dir);
                        item.size = size;
                        entries[count] = item;
                        count += 1;
                        true
                    })
                    .map_err(map_fat_write)?;
                next_cursor = u64::from(page.next_slot);
                has_more = page.more;
                Ok(())
            }
            VolumeFs::Nova(mount) => {
                let mut infos = [DirEntryInfo::EMPTY; MAX_DIR_ENTRIES];
                let total = mount
                    .list_dir(path, creds, &mut infos)
                    .map_err(map_novafs_error)?;
                let total = total.min(MAX_DIR_ENTRIES);
                let start = usize::try_from(start_cursor).map_err(|_| STATUS_STALE_CONTINUATION)?;
                if start < total {
                    let take = limit.min(total - start);
                    for info in &infos[start..start + take] {
                        let bytes = info.name_str().as_bytes();
                        let length = bytes.len().min(MAX_STORAGE_NAME_BYTES - 1);
                        let mut item = empty_dir_entry();
                        item.name[..length].copy_from_slice(&bytes[..length]);
                        item.name_len = length as u32;
                        item.is_dir = u32::from(info.kind == EntryKind::Directory);
                        item.size = info.size;
                        entries[count] = item;
                        count += 1;
                    }
                    next_cursor = (start + take) as u64;
                    has_more = start + take < total;
                } else {
                    next_cursor = start_cursor;
                    has_more = false;
                }
                Ok(())
            }
        }
    })
    .ok_or_else(|| missing_volume_status(caller, volume_index))??;

    let next_token = next_continuation_token(slot_index, generation);
    // Safety: the slot was validated live above and is owned by the single
    // service task.
    unsafe {
        OPEN_DIRS[slot_index].cursor = next_cursor;
        OPEN_DIRS[slot_index].expected_token = next_token;
    }
    for entry in entries.iter_mut().take(count) {
        entry.cookie = next_token as u32;
    }
    Ok(DirectoryPageResult {
        entries,
        count,
        has_more,
        next_token,
    })
}

#[inline(never)]
fn handle_list_dir(
    sequence: u32,
    request: &ListDirRequest,
    caller: &CallerIdentity,
) -> Result<ListDirReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    let (slot_index, generation, slot) = live_dir_slot(request.dir_handle)?;
    authorization::authorize_handle(&slot.owner, caller, caller.sender_pid)
        .map_err(handle_access_status)?;
    let page = collect_directory_page(
        slot_index,
        generation,
        &slot,
        DirToken::Legacy(request.cookie),
        request.max_entries,
        caller,
    )?;
    let mut reply = ListDirReply {
        header: StorageReplyHeader::ok(sequence, size_of::<ListDirReply>() as u32),
        count: page.count as u32,
        reserved: 0,
        entries: [empty_dir_entry(); MAX_DIR_ENTRIES_PER_REPLY],
    };
    reply.entries.copy_from_slice(&page.entries);
    Ok(reply)
}

#[inline(never)]
fn handle_list_dir_v2(
    sequence: u32,
    request: &ListDirV2Request,
    caller: &CallerIdentity,
) -> Result<ListDirV2Reply, i32> {
    if request.reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    let (slot_index, generation, slot) = live_dir_slot(request.dir_handle)?;
    authorization::authorize_handle(&slot.owner, caller, caller.sender_pid)
        .map_err(handle_access_status)?;
    let page = collect_directory_page(
        slot_index,
        generation,
        &slot,
        DirToken::Modern(request.token),
        request.max_entries,
        caller,
    )?;
    let mut reply = ListDirV2Reply {
        header: StorageReplyHeader::ok(sequence, size_of::<ListDirV2Reply>() as u32),
        count: page.count as u32,
        has_more: u32::from(page.has_more),
        next_token: page.next_token,
        entries: [empty_dir_entry(); MAX_DIR_ENTRIES_PER_REPLY],
    };
    reply.entries.copy_from_slice(&page.entries);
    Ok(reply)
}

#[inline(never)]
fn handle_close_dir(
    sequence: u32,
    request: &CloseDirRequest,
    caller: &CallerIdentity,
) -> Result<CloseDirReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    let (slot_index, generation) = decode_service_handle(request.dir_handle)?;
    if slot_index >= MAX_OPEN_DIRS {
        return Err(STATUS_INVALID_HANDLE);
    }

    // Safety: the directory table is static and single-task owned.
    let slot = unsafe { OPEN_DIRS[slot_index] };
    if !slot.live || slot.generation != generation {
        return Err(STATUS_STALE_HANDLE);
    }
    authorization::authorize_handle(&slot.owner, caller, caller.sender_pid)
        .map_err(handle_access_status)?;

    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    unsafe {
        OPEN_DIRS[slot_index].live = false;
    }
    let _ = with_mount(volume_index, |state| {
        state.lifecycle.on_close_dir();
    });

    Ok(CloseDirReply {
        header: StorageReplyHeader::ok(sequence, size_of::<CloseDirReply>() as u32),
        reserved: 0,
    })
}

fn handle_mount_grant(
    sequence: u32,
    request: &MountGrantRequest,
    caller: &CallerIdentity,
) -> Result<FileOpReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.reserved != 0
        || request.uid == 0
        || (request.action != STORAGE_GRANT_ACTION_SET
            && request.action != STORAGE_GRANT_ACTION_REVOKE)
    {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let mode = match request.action {
        STORAGE_GRANT_ACTION_SET => {
            if request.can_edit_label > 1 {
                return Err(STATUS_INVALID_ARGUMENT);
            }
            Some(mount_mode_from_protocol(request.mode).ok_or(STATUS_INVALID_ARGUMENT)?)
        }
        _ => {
            if request.mode != 0 || request.can_edit_label != 0 {
                return Err(STATUS_INVALID_ARGUMENT);
            }
            None
        }
    };
    let actor = authorization::authorize_manage_grants(caller, caller.sender_pid)
        .map_err(authorization_status)?;
    let index = parse_volume_index(request.volume_index)?;
    let _ = with_mount(index, |state| {
        let result = if let Some(mode) = mode {
            state
                .record
                .grant_user(actor, request.uid, mode, request.can_edit_label != 0)
        } else {
            state.record.revoke_user(actor, request.uid).map(|_| ())
        };
        result.map_err(|error| match error {
            GrantError::TableFull => STATUS_TABLE_FULL,
            GrantError::NotAuthorized => STATUS_PERMISSION,
        })
    })
    .ok_or_else(|| missing_volume_status(caller, index))??;
    Ok(FileOpReply {
        header: StorageReplyHeader::ok(sequence, size_of::<FileOpReply>() as u32),
        reserved: 0,
    })
}

// ============================================================
// DISPATCH AND SERVICE LOOP
// ============================================================

#[inline(never)]
fn reply_struct<T>(reply_handle: u64, value: &T) -> bool {
    // Safety: every reply record is `repr(C)` plain data with fixed length.
    let bytes =
        unsafe { core::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) };
    reply_bytes(reply_handle, bytes)
}

macro_rules! exact_request {
    ($request:expr, $ty:ty, $opcode:expr, $header:expr) => {
        match read_unaligned::<$ty>($request) {
            Some(req)
                if req.header.opcode == $opcode && req.header.sequence == $header.sequence =>
            {
                Ok(req)
            }
            _ => Err(STATUS_INVALID_ARGUMENT),
        }
    };
}

#[inline(never)]
fn dispatch_request(reply_handle: u64, request: &[u8], caller: &CallerIdentity) {
    stack_sample();
    let Some(header) = read_storage_header(request) else {
        cancel_reply(reply_handle);
        return;
    };

    if header.version != ABI_RECORD_VERSION || header.reserved != 0 {
        reply_error(reply_handle, header.sequence, STATUS_INVALID_ARGUMENT);
        return;
    }

    reap_dead_handles();

    let result = match header.opcode {
        STORAGE_OP_VOLUMES => {
            if request.len() != size_of::<VolumesRequest>() {
                Err(STATUS_INVALID_ARGUMENT)
            } else {
                handle_volumes(header.sequence, caller).and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
            }
        }
        STORAGE_OP_MOUNT_INFO => exact_request!(request, MountInfoRequest, header.opcode, header)
            .and_then(|req| handle_mount_info(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_STAT => exact_request!(request, StatRequest, header.opcode, header)
            .and_then(|req| handle_stat(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_OPEN => exact_request!(request, OpenFileRequest, header.opcode, header)
            .and_then(|req| handle_open(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_READ => exact_request!(request, ReadFileRequest, header.opcode, header)
            .and_then(|req| handle_read(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_CLOSE => exact_request!(request, CloseFileRequest, header.opcode, header)
            .and_then(|req| handle_close(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_OPEN_DIR => exact_request!(request, OpenDirRequest, header.opcode, header)
            .and_then(|req| handle_open_dir(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_LIST_DIR => exact_request!(request, ListDirRequest, header.opcode, header)
            .and_then(|req| handle_list_dir(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_CLOSE_DIR => exact_request!(request, CloseDirRequest, header.opcode, header)
            .and_then(|req| handle_close_dir(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_OPEN_WRITE => exact_request!(request, OpenWriteRequest, header.opcode, header)
            .and_then(|req| handle_open_write(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_WRITE => exact_request!(request, WriteFileRequest, header.opcode, header)
            .and_then(|req| handle_write(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_READ_BIG => exact_request!(request, ReadBigRequest, header.opcode, header)
            .and_then(|req| handle_read_big(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_TRUNCATE => exact_request!(request, TruncateFileRequest, header.opcode, header)
            .and_then(|req| handle_truncate(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_CREATE => exact_request!(request, CreateRequest, header.opcode, header)
            .and_then(|req| handle_create_or_mkdir(header.sequence, &req, false, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_MKDIR => exact_request!(request, CreateRequest, header.opcode, header)
            .and_then(|req| handle_create_or_mkdir(header.sequence, &req, true, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_REMOVE => exact_request!(request, RemoveRequest, header.opcode, header)
            .and_then(|req| handle_remove(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_RENAME => exact_request!(request, RenameRequest, header.opcode, header)
            .and_then(|req| handle_rename(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_FLUSH => exact_request!(request, FlushRequest, header.opcode, header)
            .and_then(|_req| handle_flush(header.sequence, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_VOLUME_RECORD => {
            exact_request!(request, VolumeRecordRequest, header.opcode, header)
                .and_then(|req| handle_volume_record(header.sequence, &req, caller))
                .and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
        }
        STORAGE_OP_FLUSH_VOLUME => {
            exact_request!(request, FlushVolumeRequest, header.opcode, header)
                .and_then(|req| handle_flush_volume(header.sequence, &req, caller))
                .and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
        }
        STORAGE_OP_UNMOUNT => exact_request!(request, UnmountRequest, header.opcode, header)
            .and_then(|req| handle_unmount(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_VOLUME_ENUMERATE => {
            exact_request!(request, VolumeEnumerateRequest, header.opcode, header)
                .and_then(|_req| handle_volume_enumerate(header.sequence, caller))
                .and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
        }
        STORAGE_OP_PARTITION_ENUMERATE => {
            exact_request!(request, PartitionEnumerateRequest, header.opcode, header)
                .and_then(|req| handle_partition_enumerate(header.sequence, &req, caller))
                .and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
        }
        STORAGE_OP_LIST_DIR_V2 => exact_request!(request, ListDirV2Request, header.opcode, header)
            .and_then(|req| handle_list_dir_v2(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_STORAGE_STATS => {
            exact_request!(request, StorageStatsRequest, header.opcode, header)
                .and_then(|_req| handle_storage_stats(header.sequence, caller))
                .and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
        }
        STORAGE_OP_MOUNT_GRANT => exact_request!(request, MountGrantRequest, header.opcode, header)
            .and_then(|req| handle_mount_grant(header.sequence, &req, caller))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        _ => Err(STATUS_NOT_SUPPORTED),
    };

    if let Err(status) = result {
        reply_error(reply_handle, header.sequence, status);
    }
}

fn service_loop() -> ! {
    loop {
        stack_sample();
        // Safety: the request buffer is static and the service task is the
        // only user of it. All record fields are plain data.
        let request = IpcReceiveRequest {
            header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
            flags: 0,
            reserved: 0,
            endpoint_handle: ENDPOINT_HANDLE,
            payload_ptr: unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() as u64 },
            payload_len: MAX_IPC_PAYLOAD_BYTES as u32,
            reserved2: 0,
            timeout_ticks: 0,
        };
        let mut response: IpcReceiveIdentityResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_IPC_RECEIVE_IDENTITY,
                (&request as *const IpcReceiveRequest) as u64,
                size_of::<IpcReceiveRequest>() as u64,
                (&mut response as *mut IpcReceiveIdentityResponse) as u64,
                size_of::<IpcReceiveIdentityResponse>() as u64,
            )
        };

        if is_error(result) {
            log_text("[SVC] Storage service receive syscall failed.\n");
            exit_process(72);
        }

        if response.response.header.status != STATUS_OK {
            // Timeout or peer loss has no reply handle; keep serving.
            continue;
        }

        if response.response.reply_handle == 0 {
            // One-way sends are not part of the storage protocol; drop safely.
            continue;
        }

        let payload_len = usize::try_from(response.response.payload_len)
            .ok()
            .filter(|value| *value <= MAX_IPC_PAYLOAD_BYTES)
            .unwrap_or(0);

        // Safety: the kernel copied payload_len bytes into REQUEST_BUFFER.
        let request_bytes = unsafe {
            core::slice::from_raw_parts(
                core::ptr::addr_of!(REQUEST_BUFFER.0).cast::<u8>(),
                payload_len,
            )
        };
        let expected_pid = response.response.sender_pid;
        if authorization::validate_caller(&response.identity, expected_pid).is_err()
            || authorization::resolve_subject(&response.identity, expected_pid).is_err()
        {
            // Missing, stale or malformed identity: fail closed without
            // changing mounts, handles or grants.
            match read_storage_header(request_bytes) {
                Some(header) => reply_error(
                    response.response.reply_handle,
                    header.sequence,
                    STATUS_PERMISSION,
                ),
                None => cancel_reply(response.response.reply_handle),
            }
            continue;
        }
        dispatch_request(
            response.response.reply_handle,
            request_bytes,
            &response.identity,
        );
    }
}

#[unsafe(no_mangle)]
#[allow(unreachable_code)]
pub extern "C" fn _start() -> ! {
    stack_init();
    if !validate_handle_grants() {
        log_text("[SVC] Storage service handle grant invalid.\n");
        exit_process(1);
    }

    log_text("[SVC] Storage service starting.\n");
    discover_volumes();

    let count = unsafe { VOLUME_COUNT };
    let partition_count = unsafe { PARTITION_COUNT };
    log_line_number("[SVC] Storage service volumes: ", count as u64, "\n");
    log_line_number(
        "[SVC] Storage service partitions: ",
        partition_count as u64,
        "\n",
    );
    log_line_number(
        "[SVC] Storage static table budget bytes: ",
        STATIC_TABLE_BUDGET_BYTES as u64,
        "\n",
    );
    log_line_number(
        "[SVC] Storage directory cache limit bytes: ",
        DIRECTORY_CACHE_BYTES as u64,
        "\n",
    );
    log_text("[SVC] Storage service ready.\n");

    service_loop()
}
