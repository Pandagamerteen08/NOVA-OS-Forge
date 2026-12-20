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

use nova_filesystem::fat::directory::DirectorySlot;
use nova_filesystem::fat::{
    DirectorySummary, FileHandle, MountError, PathError, ReadOnlyFatMount, ResolvedPath,
};
use nova_filesystem::fat_write::{FatWriteError, WritableFat32};
use nova_filesystem::novafs::{
    Credentials, DirEntryInfo, EntryKind, FsError, MAX_DEVICE_BLOCKS, MAX_DIR_ENTRIES,
    MAX_FILE_BYTES, MountState, NovaFs,
};
use nova_storage::fat::FatVariant;
use nova_storage::gpt::{self, PartitionEntry, PartitionList};
use nova_storage::partition::PartitionView;
use nova_storage::{BlockDevice, BlockReader, Geometry, WritableBlockDevice};
use nova_syscall::storage::{
    CloseDirReply, CloseDirRequest, CloseFileReply, CloseFileRequest, CreateRequest, DirEntry,
    FileOpReply, FlushRequest, ListDirReply, ListDirRequest, MAX_DIR_ENTRIES_PER_REPLY,
    MAX_STORAGE_DATA_CHUNK_BYTES, MAX_STORAGE_NAME_BYTES, MAX_STORAGE_PATH_BYTES,
    MAX_STORAGE_READ_CHUNK_BYTES, MountInfoReply, MountInfoRequest, OpenDirReply, OpenDirRequest,
    OpenFileReply, OpenFileRequest, OpenWriteReply, OpenWriteRequest, ReadBigReply, ReadBigRequest,
    ReadFileReply, ReadFileRequest, RemoveRequest, RenameRequest, STORAGE_FS_NOVAFS,
    STORAGE_OP_CLOSE, STORAGE_OP_CLOSE_DIR, STORAGE_OP_CREATE, STORAGE_OP_FLUSH,
    STORAGE_OP_LIST_DIR, STORAGE_OP_MKDIR, STORAGE_OP_MOUNT_INFO, STORAGE_OP_OPEN,
    STORAGE_OP_OPEN_DIR, STORAGE_OP_OPEN_WRITE, STORAGE_OP_READ, STORAGE_OP_READ_BIG,
    STORAGE_OP_REMOVE, STORAGE_OP_RENAME, STORAGE_OP_STAT, STORAGE_OP_TRUNCATE, STORAGE_OP_VOLUMES,
    STORAGE_OP_WRITE, StatReply, StatRequest, StorageReplyHeader, StorageRequestHeader,
    TruncateFileReply, TruncateFileRequest, VolumeInfo, VolumesReply, VolumesRequest,
    WriteFileReply, WriteFileRequest,
};
use nova_syscall::{
    ABI_RECORD_VERSION, BlockFlushRequest, BlockFlushResponse, BlockInfoRequest, BlockInfoResponse,
    BlockReadRequest, BlockReadResponse, BlockWriteRequest, BlockWriteResponse, HandleInfoRequest,
    HandleInfoResponse, IpcCancelRequest, IpcCancelResponse, IpcReceiveRequest, IpcReceiveResponse,
    IpcReplyRequest, IpcReplyResponse, MAX_IPC_PAYLOAD_BYTES, MAX_STORAGE_VOLUMES,
    OBJECT_TYPE_BLOCK_DEVICE, OBJECT_TYPE_ENDPOINT, RIGHT_BLOCK_INFO, RIGHT_BLOCK_READ,
    RIGHT_BLOCK_WRITE, RIGHT_RECEIVE, RecordHeader, STATUS_INVALID_ARGUMENT, STATUS_INVALID_HANDLE,
    STATUS_IO, STATUS_IS_DIRECTORY, STATUS_NAME_TOO_LONG, STATUS_NO_DEVICE, STATUS_NOT_DIRECTORY,
    STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED, STATUS_OK, STATUS_PATH_INVALID, STATUS_PERMISSION,
    STATUS_STALE_HANDLE, STATUS_STATE, STATUS_TABLE_FULL, STORAGE_FS_FAT12, STORAGE_FS_FAT16,
    STORAGE_FS_FAT32, STORAGE_FS_UNKNOWN, SYS_BLOCK_FLUSH, SYS_BLOCK_INFO, SYS_BLOCK_READ,
    SYS_BLOCK_WRITE, SYS_EXIT, SYS_HANDLE_INFO, SYS_IPC_CANCEL, SYS_IPC_RECEIVE, SYS_IPC_REPLY,
    SYS_WRITE, is_error,
};

const BLOCK_HANDLE: u64 = 0x0001_0001;
const ENDPOINT_HANDLE: u64 = 0x0001_0002;

const MAX_OPEN_FILES: usize = 12;
const MAX_OPEN_DIRS: usize = 8;
const MAX_DIRECTORY_CACHE: usize = 64;
const MAX_RECURSIVE_ENTRIES: usize = 16;
const MAX_RECURSIVE_DEPTH: usize = 8;
const MAX_BLOCK_SYSCALL_BYTES: usize = 4096;

const SERVICE_CREDS: Credentials = Credentials::new(0, 0);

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
    block_size: u32,
    cluster_size_bytes: u32,
    writable: bool,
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
    };
}

#[derive(Clone, Copy)]
struct OpenDirSlot {
    live: bool,
    generation: u64,
    volume: u32,
    path: [u8; MAX_STORAGE_PATH_BYTES],
    path_len: u32,
}

impl OpenDirSlot {
    const EMPTY: Self = Self {
        live: false,
        generation: 0,
        volume: 0,
        path: [0; MAX_STORAGE_PATH_BYTES],
        path_len: 0,
    };
}

#[derive(Clone, Copy)]
struct DirectoryCacheEntry {
    name: [u8; MAX_STORAGE_NAME_BYTES],
    name_len: u32,
    is_dir: bool,
    size: u64,
}

impl DirectoryCacheEntry {
    const EMPTY: Self = Self {
        name: [0; MAX_STORAGE_NAME_BYTES],
        name_len: 0,
        is_dir: false,
        size: 0,
    };
}

#[repr(align(8))]
struct AlignedBuffer([u8; MAX_IPC_PAYLOAD_BYTES]);

static mut REQUEST_BUFFER: AlignedBuffer = AlignedBuffer([0; MAX_IPC_PAYLOAD_BYTES]);
static mut MOUNTS: MaybeUninit<[Option<VolumeState>; MAX_STORAGE_VOLUMES]> = MaybeUninit::uninit();
static mut PARTITIONS: PartitionList = PartitionList::new();
static mut DISCOVERY_STATUS: i32 = STATUS_NO_DEVICE;
static mut VOLUME_COUNT: usize = 0;
static mut SERVICE_CAN_WRITE: bool = false;
static mut OPEN_FILES: [OpenFileSlot; MAX_OPEN_FILES] = [OpenFileSlot::EMPTY; MAX_OPEN_FILES];
static mut OPEN_DIRS: [OpenDirSlot; MAX_OPEN_DIRS] = [OpenDirSlot::EMPTY; MAX_OPEN_DIRS];
static mut DIRECTORY_CACHE: [DirectoryCacheEntry; MAX_DIRECTORY_CACHE] =
    [DirectoryCacheEntry::EMPTY; MAX_DIRECTORY_CACHE];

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
    match variant {
        FatVariant::Fat12 => STORAGE_FS_FAT12,
        FatVariant::Fat16 => STORAGE_FS_FAT16,
        FatVariant::Fat32 => STORAGE_FS_FAT32,
    }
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

fn mount_volume(
    block: KernelBlockDevice,
    entry: &PartitionEntry,
    index: usize,
) -> Option<VolumeState> {
    if index >= MAX_STORAGE_VOLUMES {
        return None;
    }
    let mut name = [0u8; 36];
    let _ = entry.name().to_utf8(&mut name[..35]);

    // Try the existing read-only FAT parser first. It validates FAT12/16/32
    // and gives the exact BPB metadata used for the volume record.
    let view = PartitionView::new(block, entry).ok()?;
    if let Ok(read_mount) = ReadOnlyFatMount::new(view) {
        let variant = read_mount.volume().variant();
        let mut volume = VolumeInfo {
            partition_index: entry.index(),
            fs_type: fs_type(variant),
            first_lba: entry.first_lba(),
            block_count: entry.block_count(),
            writable: 0,
            name,
        };
        let block_size = u32::from(read_mount.volume().bytes_per_sector());
        let cluster_size_bytes = u32::try_from(read_mount.volume().cluster_size_bytes()).ok()?;
        if variant == FatVariant::Fat32 && block.writable {
            if let Some(partition) = PartitionDevice::from_entry(block, entry) {
                if let Ok(writable_mount) = WritableFat32::mount(partition) {
                    volume.writable = 1;
                    return Some(VolumeState {
                        fs: VolumeFs::FatWrite(writable_mount),
                        volume,
                        block_size,
                        cluster_size_bytes,
                        writable: true,
                    });
                }
            }
        }
        let writable = false;
        return Some(VolumeState {
            fs: VolumeFs::FatRead(read_mount),
            volume,
            block_size,
            cluster_size_bytes,
            writable,
        });
    }

    // Not FAT: attempt a bounded NovaFS mount on the first 16 MiB of the
    // partition. Unformatted partitions are skipped.
    let nova_device = NovaPartitionDevice::from_entry(block, entry)?;
    match NovaFs::mount(nova_device) {
        Ok(nova) => {
            let writable = matches!(nova.state(), MountState::ReadWrite);
            Some(VolumeState {
                fs: VolumeFs::Nova(nova),
                volume: VolumeInfo {
                    partition_index: entry.index(),
                    fs_type: STORAGE_FS_NOVAFS,
                    first_lba: entry.first_lba(),
                    block_count: entry.block_count(),
                    writable: u32::from(writable),
                    name,
                },
                block_size: 4096,
                cluster_size_bytes: 4096,
                writable,
            })
        }
        Err(_) => None,
    }
}

#[inline(never)]
fn try_mount_volume(block: KernelBlockDevice, entry: &PartitionEntry, index: usize) -> bool {
    let Some(state) = mount_volume(block, entry, index) else {
        return false;
    };
    // Safety: index is below the fixed mount capacity and the single service
    // task owns the static mount array.
    unsafe {
        (&mut *mounts_ptr())[index] = Some(state);
    }
    true
}

fn discover_volumes() {
    unsafe {
        DISCOVERY_STATUS = STATUS_NO_DEVICE;
        VOLUME_COUNT = 0;
    }

    let _ = mounts_init();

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

    let mut count = 0usize;

    for index in 0..partitions.len() {
        if count >= MAX_STORAGE_VOLUMES {
            break;
        }

        let Some(entry) = partitions.get(index) else {
            continue;
        };

        if try_mount_volume(device, entry, count) {
            count += 1;
        }
    }

    unsafe {
        VOLUME_COUNT = count;
        DISCOVERY_STATUS = STATUS_OK;
    }
}

// ============================================================
// PATH AND ERROR HELPERS
// ============================================================

fn validate_path(raw: &[u8], length: u32) -> Result<([u8; MAX_STORAGE_PATH_BYTES], usize), i32> {
    let length = usize::try_from(length).map_err(|_| STATUS_INVALID_ARGUMENT)?;

    if length == 0 || length > raw.len() || length > MAX_STORAGE_PATH_BYTES {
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
        if component.len() > 255 {
            return Err(STATUS_NAME_TOO_LONG);
        }

        let required = component
            .len()
            .checked_add(1)
            .and_then(|value| out.checked_add(value))
            .ok_or(STATUS_PATH_INVALID)?;
        if required > MAX_STORAGE_PATH_BYTES {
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
fn handle_volumes(sequence: u32) -> Result<VolumesReply, i32> {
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
        if let Some(state) = unsafe { (&*mounts_ptr())[index].as_ref() } {
            reply.volumes[index] = state.volume;
            reply.count += 1;
        }
    }

    Ok(reply)
}

#[inline(never)]
fn handle_mount_info(sequence: u32, request: &MountInfoRequest) -> Result<MountInfoReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    if request.reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }

    let index = parse_volume_index(request.volume_index)?;
    // Safety: the mount array is initialized once on the single service task.
    let state = unsafe { (&*mounts_ptr())[index].as_ref() }.ok_or(STATUS_INVALID_ARGUMENT)?;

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
fn handle_stat(sequence: u32, request: &StatRequest) -> Result<StatReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    let index = parse_volume_index(request.volume_index)?;
    let (path, length) = copy_path_request(&request.path, request.path_len)?;
    let path = path_str(&path, length).ok_or(STATUS_PATH_INVALID)?;

    let (is_dir, size) = with_mount(index, |state| -> Result<(bool, u64), i32> {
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
                let stat = mount.stat(path, SERVICE_CREDS).map_err(map_novafs_error)?;
                let is_dir = stat.kind == EntryKind::Directory;
                Ok((is_dir, if is_dir { 0 } else { stat.size }))
            }
        }
    })
    .ok_or(STATUS_INVALID_ARGUMENT)??;

    Ok(StatReply {
        header: StorageReplyHeader::ok(sequence, size_of::<StatReply>() as u32),
        is_dir: u32::from(is_dir),
        reserved: 0,
        size,
        reserved2: 0,
    })
}

fn open_read_file(state: &mut VolumeState, path: &str) -> Result<(FileBackend, u64), i32> {
    match &mut state.fs {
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
            let stat = mount.stat(path, SERVICE_CREDS).map_err(map_novafs_error)?;
            if stat.kind != EntryKind::File {
                return Err(STATUS_IS_DIRECTORY);
            }
            Ok((FileBackend::NovaPath, stat.size))
        }
    }
}

#[inline(never)]
fn handle_open(sequence: u32, request: &OpenFileRequest) -> Result<OpenFileReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    let index = parse_volume_index(request.volume_index)?;
    let (path_bytes, length) = copy_path_request(&request.path, request.path_len)?;
    let path = path_str(&path_bytes, length).ok_or(STATUS_PATH_INVALID)?;

    let opened =
        with_mount(index, |state| open_read_file(state, path)).ok_or(STATUS_INVALID_ARGUMENT)??;
    let (backend, size) = opened;
    let Some((slot_index, service_handle)) = alloc_file_handle() else {
        if let FileBackend::FatRead(handle) = backend {
            let _ = with_mount(index, |state| {
                if let VolumeFs::FatRead(mount) = &mut state.fs {
                    let _ = mount.close(handle);
                }
            });
        }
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
    }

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
) -> Result<usize, i32> {
    let limit = max_len.min(data.len());
    if limit == 0 {
        return Ok(0);
    }
    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    let (path_bytes, path_len) = copy_slot_path(slot)?;
    let path = path_str(&path_bytes, path_len).ok_or(STATUS_PATH_INVALID)?;

    let result = with_mount(volume_index, |state| match (&mut state.fs, slot.backend) {
        (VolumeFs::FatRead(mount), FileBackend::FatRead(handle)) => mount
            .read_at(handle, offset, &mut data[..limit])
            .map_err(map_mount_error),
        (VolumeFs::FatWrite(mount), FileBackend::FatPath) => mount
            .read_file_range(path, offset, &mut data[..limit])
            .map_err(map_fat_write),
        (VolumeFs::Nova(mount), FileBackend::NovaPath) => mount
            .read_file_range(path, offset, SERVICE_CREDS, &mut data[..limit])
            .map_err(map_novafs_error),
        _ => Err(STATUS_STALE_HANDLE),
    })
    .ok_or(STATUS_INVALID_ARGUMENT)??;
    Ok(result)
}

#[inline(never)]
fn handle_read(sequence: u32, request: &ReadFileRequest) -> Result<ReadFileReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let (_slot_index, slot) = live_file_slot(request.file_handle)?;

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
    let count = read_from_slot(&slot, request.offset, max_len, &mut reply.data)?;
    reply.data_len = count as u32;
    Ok(reply)
}

#[inline(never)]
fn handle_read_big(sequence: u32, request: &ReadBigRequest) -> Result<ReadBigReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    if request.reserved != 0 {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let (_slot_index, slot) = live_file_slot(request.file_handle)?;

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
    let count = read_from_slot(&slot, request.offset, max_len, &mut reply.data)?;
    reply.data_len = count as u32;
    Ok(reply)
}

#[inline(never)]
fn handle_close(sequence: u32, request: &CloseFileRequest) -> Result<CloseFileReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    let (slot_index, slot) = live_file_slot(request.file_handle)?;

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
    Ok(CloseFileReply {
        header: StorageReplyHeader::ok(sequence, size_of::<CloseFileReply>() as u32),
        reserved: 0,
    })
}

// ============================================================
// WRITABLE OPERATIONS
// ============================================================

fn slot_is_writable(state: &VolumeState, slot: &OpenFileSlot) -> bool {
    slot.writable && state.writable
}

#[inline(never)]
fn handle_open_write(sequence: u32, request: &OpenWriteRequest) -> Result<OpenWriteReply, i32> {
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

    let size = with_mount(index, |state| -> Result<u64, i32> {
        if !state.writable {
            return Err(STATUS_NOT_SUPPORTED);
        }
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
                        mount.truncate(path, 0).map_err(map_fat_write)?;
                        Ok(0)
                    } else {
                        Ok(u64::from(meta.size))
                    }
                } else {
                    if request.create == 0 {
                        return Err(STATUS_NOT_FOUND);
                    }
                    mount.create_file(path).map_err(map_fat_write)?;
                    Ok(0)
                }
            }
            VolumeFs::Nova(mount) => {
                let existing = match mount.stat(path, SERVICE_CREDS) {
                    Ok(stat) => Some(stat),
                    Err(FsError::NotFound) => None,
                    Err(error) => return Err(map_novafs_error(error)),
                };
                if let Some(stat) = existing {
                    if stat.kind != EntryKind::File {
                        return Err(STATUS_IS_DIRECTORY);
                    }
                    if request.truncate == 1 {
                        mount
                            .truncate_file(path, 0, SERVICE_CREDS, 0)
                            .map_err(map_novafs_error)?;
                        Ok(0)
                    } else {
                        Ok(stat.size)
                    }
                } else {
                    if request.create == 0 {
                        return Err(STATUS_NOT_FOUND);
                    }
                    mount
                        .create_file(path, SERVICE_CREDS, 0)
                        .map_err(map_novafs_error)?;
                    Ok(0)
                }
            }
            VolumeFs::FatRead(_) => Err(STATUS_NOT_SUPPORTED),
        }
    })
    .ok_or(STATUS_INVALID_ARGUMENT)??;

    let backend = with_mount(index, |state| match state.fs {
        VolumeFs::FatWrite(_) => FileBackend::FatPath,
        VolumeFs::Nova(_) => FileBackend::NovaPath,
        VolumeFs::FatRead(_) => FileBackend::None,
    })
    .ok_or(STATUS_INVALID_ARGUMENT)?;
    let Some((slot_index, service_handle)) = alloc_file_handle() else {
        return Err(STATUS_TABLE_FULL);
    };
    unsafe {
        let slot = &mut OPEN_FILES[slot_index];
        slot.live = true;
        slot.volume = request.volume_index;
        slot.backend = backend;
        slot.writable = true;
        slot.size = size;
        slot.path = path_bytes;
        slot.path_len = length as u32;
    }
    Ok(OpenWriteReply {
        header: StorageReplyHeader::ok(sequence, size_of::<OpenWriteReply>() as u32),
        file_handle: service_handle,
        size,
    })
}

#[inline(never)]
fn handle_write(sequence: u32, request: &WriteFileRequest) -> Result<WriteFileReply, i32> {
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
    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    let (path_bytes, path_len) = copy_slot_path(&slot)?;
    let path = path_str(&path_bytes, path_len).ok_or(STATUS_PATH_INVALID)?;
    let end = request
        .offset
        .checked_add(data_len as u64)
        .ok_or(STATUS_INVALID_ARGUMENT)?;

    let written = with_mount(volume_index, |state| -> Result<u32, i32> {
        if !slot_is_writable(state, &slot) {
            return Err(if state.writable {
                STATUS_PERMISSION
            } else {
                STATUS_NOT_SUPPORTED
            });
        }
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
                    .write_file(
                        path,
                        request.offset,
                        &request.data[..data_len],
                        SERVICE_CREDS,
                        0,
                    )
                    .map_err(map_novafs_error)?;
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
    .ok_or(STATUS_INVALID_ARGUMENT)??;

    Ok(WriteFileReply {
        header: StorageReplyHeader::ok(sequence, size_of::<WriteFileReply>() as u32),
        written,
        reserved: 0,
    })
}

#[inline(never)]
fn handle_truncate(sequence: u32, request: &TruncateFileRequest) -> Result<TruncateFileReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    let (slot_index, slot) = live_file_slot(request.file_handle)?;
    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    let (path_bytes, path_len) = copy_slot_path(&slot)?;
    let path = path_str(&path_bytes, path_len).ok_or(STATUS_PATH_INVALID)?;

    let size = with_mount(volume_index, |state| -> Result<u64, i32> {
        if !slot_is_writable(state, &slot) {
            return Err(if state.writable {
                STATUS_PERMISSION
            } else {
                STATUS_NOT_SUPPORTED
            });
        }
        match (&mut state.fs, slot.backend) {
            (VolumeFs::FatWrite(mount), FileBackend::FatPath) => {
                let size = u32::try_from(request.size).map_err(|_| STATUS_IO)?;
                mount.truncate(path, size).map_err(map_fat_write)?;
                Ok(u64::from(size))
            }
            (VolumeFs::Nova(mount), FileBackend::NovaPath) => {
                mount
                    .truncate_file(path, request.size, SERVICE_CREDS, 0)
                    .map_err(map_novafs_error)?;
                Ok(request.size)
            }
            _ => Err(STATUS_STALE_HANDLE),
        }
    })
    .ok_or(STATUS_INVALID_ARGUMENT)??;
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
    with_mount(index, |state| -> Result<(), i32> {
        if !state.writable {
            return Err(STATUS_NOT_SUPPORTED);
        }
        match &mut state.fs {
            VolumeFs::FatWrite(mount) => {
                if mkdir {
                    mount.mkdir(path).map_err(map_fat_write)
                } else {
                    mount.create_file(path).map_err(map_fat_write)
                }
            }
            VolumeFs::Nova(mount) => {
                if mkdir {
                    mount
                        .mkdir(path, SERVICE_CREDS, 0)
                        .map_err(map_novafs_error)
                } else {
                    mount
                        .create_file(path, SERVICE_CREDS, 0)
                        .map_err(map_novafs_error)
                }
            }
            VolumeFs::FatRead(_) => Err(STATUS_NOT_SUPPORTED),
        }
    })
    .ok_or(STATUS_INVALID_ARGUMENT)??;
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
    let needed = parent.len() + 1 + name.len();
    if name.is_empty() || name.contains('/') || needed > out.len() {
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

fn remove_nova_tree(state: &mut VolumeState, path: &str, depth: usize) -> Result<(), i32> {
    if depth > MAX_RECURSIVE_DEPTH {
        return Err(STATUS_IO);
    }
    let stat = match &mut state.fs {
        VolumeFs::Nova(mount) => mount.stat(path, SERVICE_CREDS).map_err(map_novafs_error)?,
        _ => return Err(STATUS_STATE),
    };
    if stat.kind != EntryKind::Directory {
        return match &mut state.fs {
            VolumeFs::Nova(mount) => mount
                .remove(path, SERVICE_CREDS, 0)
                .map_err(map_novafs_error),
            _ => Err(STATUS_STATE),
        };
    }
    let mut entries = [DirEntryInfo::EMPTY; MAX_DIR_ENTRIES];
    let count = match &mut state.fs {
        VolumeFs::Nova(mount) => mount
            .list_dir(path, SERVICE_CREDS, &mut entries)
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
        remove_nova_tree(state, child_str, depth + 1)?;
    }
    match &mut state.fs {
        VolumeFs::Nova(mount) => mount
            .remove(path, SERVICE_CREDS, 0)
            .map_err(map_novafs_error),
        _ => Err(STATUS_STATE),
    }
}

#[inline(never)]
fn handle_remove(sequence: u32, request: &RemoveRequest) -> Result<FileOpReply, i32> {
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
    with_mount(index, |state| -> Result<(), i32> {
        if !state.writable {
            return Err(STATUS_NOT_SUPPORTED);
        }
        match &mut state.fs {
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
                let stat = match mount.stat(path, SERVICE_CREDS) {
                    Ok(stat) => stat,
                    Err(error) => return Err(map_novafs_error(error)),
                };
                if stat.kind == EntryKind::Directory && request.recurse == 1 {
                    remove_nova_tree(state, path, 0)
                } else {
                    mount
                        .remove(path, SERVICE_CREDS, 0)
                        .map_err(map_novafs_error)
                }
            }
            VolumeFs::FatRead(_) => Err(STATUS_NOT_SUPPORTED),
        }
    })
    .ok_or(STATUS_INVALID_ARGUMENT)??;
    Ok(FileOpReply {
        header: StorageReplyHeader::ok(sequence, size_of::<FileOpReply>() as u32),
        reserved: 0,
    })
}

#[inline(never)]
fn handle_rename(sequence: u32, request: &RenameRequest) -> Result<FileOpReply, i32> {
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
    with_mount(index, |state| -> Result<(), i32> {
        if !state.writable {
            return Err(STATUS_NOT_SUPPORTED);
        }
        match &mut state.fs {
            VolumeFs::FatWrite(mount) => mount.rename(old_path, new_path).map_err(map_fat_write),
            VolumeFs::Nova(mount) => mount
                .rename(old_path, new_path, SERVICE_CREDS, 0)
                .map_err(map_novafs_error),
            VolumeFs::FatRead(_) => Err(STATUS_NOT_SUPPORTED),
        }
    })
    .ok_or(STATUS_INVALID_ARGUMENT)??;
    Ok(FileOpReply {
        header: StorageReplyHeader::ok(sequence, size_of::<FileOpReply>() as u32),
        reserved: 0,
    })
}

#[inline(never)]
fn handle_flush(sequence: u32) -> Result<FileOpReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }
    let count = unsafe { VOLUME_COUNT.min(MAX_STORAGE_VOLUMES) };
    for index in 0..count {
        let result = with_mount(index, |state| -> Result<(), i32> {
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
        if let Some(Err(error)) = result {
            return Err(error);
        }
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
fn handle_open_dir(sequence: u32, request: &OpenDirRequest) -> Result<OpenDirReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    let index = parse_volume_index(request.volume_index)?;
    let (path_bytes, length) = copy_path_request(&request.path, request.path_len)?;
    let path = path_str(&path_bytes, length).ok_or(STATUS_PATH_INVALID)?;

    let is_dir = with_mount(index, |state| -> Result<bool, i32> {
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
                let stat = mount.stat(path, SERVICE_CREDS).map_err(map_novafs_error)?;
                Ok(stat.kind == EntryKind::Directory)
            }
        }
    })
    .ok_or(STATUS_INVALID_ARGUMENT)??;

    if !is_dir {
        return Err(STATUS_NOT_DIRECTORY);
    }

    let Some((slot_index, service_handle)) = alloc_dir_handle() else {
        return Err(STATUS_TABLE_FULL);
    };

    unsafe {
        OPEN_DIRS[slot_index] = OpenDirSlot {
            live: true,
            generation: OPEN_DIRS[slot_index].generation,
            volume: request.volume_index,
            path: path_bytes,
            path_len: length as u32,
        };
    }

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

fn capture_directory_slot(slot: DirectorySlot<'_>, cache_count: &mut usize) {
    let entry = slot.entry();
    let short = entry.name();

    // Skip dot directory entries; they are not part of the namespace listing.
    let short_is_dot = (short.base() == b"." && short.extension().is_empty())
        || (short.base() == b".." && short.extension().is_empty());

    if short_is_dot {
        return;
    }

    if *cache_count >= MAX_DIRECTORY_CACHE {
        return;
    }

    // Safety: the cache is static and only the single service task writes it.
    let cache = unsafe { &mut *core::ptr::addr_of_mut!(DIRECTORY_CACHE) };
    let mut item = DirectoryCacheEntry::EMPTY;

    let name_length = if let Some(long_name) = slot.long_name() {
        let units = long_name.units();
        if units.is_empty() {
            encode_short_name(&slot, &mut item.name)
        } else {
            encode_utf16(units, &mut item.name)
        }
    } else {
        encode_short_name(&slot, &mut item.name)
    };

    item.name_len = name_length;
    item.is_dir = entry.is_directory();
    item.size = if entry.is_directory() {
        0
    } else {
        u64::from(entry.file_size())
    };
    cache[*cache_count] = item;
    *cache_count += 1;
}

fn insertion_sort_entries(entries: &mut [DirectoryCacheEntry]) {
    let mut index = 1usize;

    while index < entries.len() {
        let key = entries[index];
        let key_len = key.name_len as usize;
        let mut position = index;

        while position > 0 {
            let previous = entries[position - 1];
            let previous_len = previous.name_len as usize;
            let ordering = previous.name[..previous_len].cmp(&key.name[..key_len]);

            if ordering != core::cmp::Ordering::Greater {
                break;
            }

            entries[position] = previous;
            position -= 1;
        }

        entries[position] = key;
        index += 1;
    }
}

fn add_cache_name(
    cache: &mut [DirectoryCacheEntry; MAX_DIRECTORY_CACHE],
    count: &mut usize,
    name: &str,
    is_dir: bool,
    size: u64,
) {
    if *count >= MAX_DIRECTORY_CACHE {
        return;
    }
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() >= MAX_STORAGE_NAME_BYTES {
        return;
    }
    let mut item = DirectoryCacheEntry::EMPTY;
    item.name[..bytes.len()].copy_from_slice(bytes);
    item.name_len = bytes.len() as u32;
    item.is_dir = is_dir;
    item.size = size;
    cache[*count] = item;
    *count += 1;
}

#[inline(never)]
fn handle_list_dir(sequence: u32, request: &ListDirRequest) -> Result<ListDirReply, i32> {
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

    let path_length = slot.path_len as usize;
    if path_length == 0 || path_length > MAX_STORAGE_PATH_BYTES {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let path = path_str(&slot.path, path_length).ok_or(STATUS_PATH_INVALID)?;
    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;

    let cache = unsafe { &mut *core::ptr::addr_of_mut!(DIRECTORY_CACHE) };
    let mut cache_count = 0usize;
    with_mount(volume_index, |state| -> Result<(), i32> {
        match &mut state.fs {
            VolumeFs::FatRead(mount) => {
                let summary: DirectorySummary = mount
                    .enumerate_directory_path(path, |directory_slot| {
                        capture_directory_slot(directory_slot, &mut cache_count);
                    })
                    .map_err(map_mount_error)?;
                let _ = summary;
                Ok(())
            }
            VolumeFs::FatWrite(mount) => mount
                .list_directory(path, |name, is_dir, size| {
                    add_cache_name(cache, &mut cache_count, name, is_dir, size);
                })
                .map_err(map_fat_write),
            VolumeFs::Nova(mount) => {
                let mut entries = [DirEntryInfo::EMPTY; MAX_DIR_ENTRIES];
                let total = mount
                    .list_dir(path, SERVICE_CREDS, &mut entries)
                    .map_err(map_novafs_error)?;
                let bounded = total.min(MAX_DIR_ENTRIES);
                for entry in &entries[..bounded] {
                    add_cache_name(
                        cache,
                        &mut cache_count,
                        entry.name_str(),
                        entry.kind == EntryKind::Directory,
                        entry.size,
                    );
                }
                Ok(())
            }
        }
    })
    .ok_or(STATUS_INVALID_ARGUMENT)??;

    insertion_sort_entries(&mut cache[..cache_count]);

    let skip = usize::try_from(request.cookie).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    let limit = usize::try_from(request.max_entries)
        .map_err(|_| STATUS_INVALID_ARGUMENT)?
        .min(MAX_DIR_ENTRIES_PER_REPLY);

    let mut reply = ListDirReply {
        header: StorageReplyHeader::ok(sequence, size_of::<ListDirReply>() as u32),
        count: 0,
        reserved: 0,
        entries: [DirEntry {
            name_len: 0,
            is_dir: 0,
            size: 0,
            cookie: 0,
            reserved: 0,
            name: [0; MAX_STORAGE_NAME_BYTES],
        }; MAX_DIR_ENTRIES_PER_REPLY],
    };

    if skip >= cache_count || limit == 0 {
        return Ok(reply);
    }

    let mut output = 0usize;
    let mut position = skip;

    while position < cache_count && output < limit {
        let item = cache[position];
        reply.entries[output] = DirEntry {
            name_len: item.name_len,
            is_dir: u32::from(item.is_dir),
            size: item.size,
            cookie: (position + 1) as u32,
            reserved: 0,
            name: item.name,
        };
        output += 1;
        position += 1;
    }

    reply.count = output as u32;
    Ok(reply)
}

#[inline(never)]
fn handle_close_dir(sequence: u32, request: &CloseDirRequest) -> Result<CloseDirReply, i32> {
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

    unsafe {
        OPEN_DIRS[slot_index].live = false;
    }

    Ok(CloseDirReply {
        header: StorageReplyHeader::ok(sequence, size_of::<CloseDirReply>() as u32),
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
fn dispatch_request(reply_handle: u64, request: &[u8]) {
    let Some(header) = read_storage_header(request) else {
        cancel_reply(reply_handle);
        return;
    };

    if header.version != ABI_RECORD_VERSION || header.reserved != 0 {
        reply_error(reply_handle, header.sequence, STATUS_INVALID_ARGUMENT);
        return;
    }

    let result = match header.opcode {
        STORAGE_OP_VOLUMES => {
            if request.len() != size_of::<VolumesRequest>() {
                Err(STATUS_INVALID_ARGUMENT)
            } else {
                handle_volumes(header.sequence).and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
            }
        }
        STORAGE_OP_MOUNT_INFO => exact_request!(request, MountInfoRequest, header.opcode, header)
            .and_then(|req| handle_mount_info(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_STAT => exact_request!(request, StatRequest, header.opcode, header)
            .and_then(|req| handle_stat(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_OPEN => exact_request!(request, OpenFileRequest, header.opcode, header)
            .and_then(|req| handle_open(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_READ => exact_request!(request, ReadFileRequest, header.opcode, header)
            .and_then(|req| handle_read(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_CLOSE => exact_request!(request, CloseFileRequest, header.opcode, header)
            .and_then(|req| handle_close(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_OPEN_DIR => exact_request!(request, OpenDirRequest, header.opcode, header)
            .and_then(|req| handle_open_dir(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_LIST_DIR => exact_request!(request, ListDirRequest, header.opcode, header)
            .and_then(|req| handle_list_dir(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_CLOSE_DIR => exact_request!(request, CloseDirRequest, header.opcode, header)
            .and_then(|req| handle_close_dir(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_OPEN_WRITE => exact_request!(request, OpenWriteRequest, header.opcode, header)
            .and_then(|req| handle_open_write(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_WRITE => exact_request!(request, WriteFileRequest, header.opcode, header)
            .and_then(|req| handle_write(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_READ_BIG => exact_request!(request, ReadBigRequest, header.opcode, header)
            .and_then(|req| handle_read_big(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_TRUNCATE => exact_request!(request, TruncateFileRequest, header.opcode, header)
            .and_then(|req| handle_truncate(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_CREATE => exact_request!(request, CreateRequest, header.opcode, header)
            .and_then(|req| handle_create_or_mkdir(header.sequence, &req, false))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_MKDIR => exact_request!(request, CreateRequest, header.opcode, header)
            .and_then(|req| handle_create_or_mkdir(header.sequence, &req, true))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_REMOVE => exact_request!(request, RemoveRequest, header.opcode, header)
            .and_then(|req| handle_remove(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_RENAME => exact_request!(request, RenameRequest, header.opcode, header)
            .and_then(|req| handle_rename(header.sequence, &req))
            .and_then(|reply| {
                let _ = reply_struct(reply_handle, &reply);
                Ok(())
            }),
        STORAGE_OP_FLUSH => exact_request!(request, FlushRequest, header.opcode, header)
            .and_then(|_req| handle_flush(header.sequence))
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
        let mut response: IpcReceiveResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_IPC_RECEIVE,
                (&request as *const IpcReceiveRequest) as u64,
                size_of::<IpcReceiveRequest>() as u64,
                (&mut response as *mut IpcReceiveResponse) as u64,
                size_of::<IpcReceiveResponse>() as u64,
            )
        };

        if is_error(result) {
            log_text("[SVC] Storage service receive syscall failed.\n");
            exit_process(72);
        }

        if response.header.status != STATUS_OK {
            // Timeout or peer loss has no reply handle; keep serving.
            continue;
        }

        if response.reply_handle == 0 {
            // One-way sends are not part of the storage protocol; drop safely.
            continue;
        }

        let payload_len = usize::try_from(response.payload_len)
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
        dispatch_request(response.reply_handle, request_bytes);
    }
}

#[unsafe(no_mangle)]
#[allow(unreachable_code)]
pub extern "C" fn _start() -> ! {
    if !validate_handle_grants() {
        log_text("[SVC] Storage service handle grant invalid.\n");
        exit_process(1);
    }

    log_text("[SVC] Storage service starting.\n");
    discover_volumes();

    let count = unsafe { VOLUME_COUNT };
    log_line_number("[SVC] Storage service volumes: ", count as u64, "\n");
    log_text("[SVC] Storage service ready.\n");

    service_loop()
}
