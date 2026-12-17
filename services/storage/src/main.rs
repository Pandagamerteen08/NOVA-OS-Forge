//! Trusted ring-3 read-only storage and filesystem service.
//!
//! The service owns GPT discovery, FAT mounts, path validation and the file
//! and directory handle namespace. It reaches the disk only through the
//! kernel-granted read-only block-device capability and serves ordinary
//! clients over one synchronous IPC endpoint. No generic write path exists.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::{MaybeUninit, size_of};
use core::panic::PanicInfo;

use nova_filesystem::fat::directory::DirectorySlot;
use nova_filesystem::fat::{
    DirectorySummary, FileHandle, MountError, PathError, ReadOnlyFatMount, ResolvedPath,
};
use nova_storage::fat::FatVariant;
use nova_storage::gpt::{self, PartitionEntry, PartitionList};
use nova_storage::partition::PartitionView;
use nova_storage::{BlockDevice, BlockReader, Geometry};
use nova_syscall::storage::{
    CloseDirReply, CloseDirRequest, CloseFileReply, CloseFileRequest, DirEntry, ListDirReply,
    ListDirRequest, MAX_DIR_ENTRIES_PER_REPLY, MAX_STORAGE_NAME_BYTES, MAX_STORAGE_PATH_BYTES,
    MAX_STORAGE_READ_CHUNK_BYTES, MountInfoReply, MountInfoRequest, OpenDirReply, OpenDirRequest,
    OpenFileReply, OpenFileRequest, ReadFileReply, ReadFileRequest, STORAGE_OP_CLOSE,
    STORAGE_OP_CLOSE_DIR, STORAGE_OP_LIST_DIR, STORAGE_OP_MOUNT_INFO, STORAGE_OP_OPEN,
    STORAGE_OP_OPEN_DIR, STORAGE_OP_READ, STORAGE_OP_STAT, STORAGE_OP_VOLUMES, StatReply,
    StatRequest, StorageReplyHeader, StorageRequestHeader, VolumeInfo, VolumesReply,
    VolumesRequest,
};
use nova_syscall::{
    ABI_RECORD_VERSION, BlockInfoRequest, BlockInfoResponse, BlockReadRequest, BlockReadResponse,
    HandleInfoRequest, HandleInfoResponse, IpcCancelRequest, IpcCancelResponse, IpcReceiveRequest,
    IpcReceiveResponse, IpcReplyRequest, IpcReplyResponse, MAX_BLOCK_READ_BYTES,
    MAX_IPC_PAYLOAD_BYTES, MAX_STORAGE_VOLUMES, OBJECT_TYPE_BLOCK_DEVICE, OBJECT_TYPE_ENDPOINT,
    RIGHT_BLOCK_INFO, RIGHT_BLOCK_READ, RIGHT_RECEIVE, RecordHeader, STATUS_INVALID_ARGUMENT,
    STATUS_INVALID_HANDLE, STATUS_IO, STATUS_IS_DIRECTORY, STATUS_NAME_TOO_LONG, STATUS_NO_DEVICE,
    STATUS_NOT_DIRECTORY, STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED, STATUS_OK, STATUS_PATH_INVALID,
    STATUS_STALE_HANDLE, STATUS_TABLE_FULL, STORAGE_FS_FAT12, STORAGE_FS_FAT16, STORAGE_FS_FAT32,
    STORAGE_FS_UNKNOWN, SYS_BLOCK_INFO, SYS_BLOCK_READ, SYS_EXIT, SYS_HANDLE_INFO, SYS_IPC_CANCEL,
    SYS_IPC_RECEIVE, SYS_IPC_REPLY, SYS_WRITE, is_error,
};

const BLOCK_HANDLE: u64 = 0x0001_0001;
const ENDPOINT_HANDLE: u64 = 0x0001_0002;

const MAX_OPEN_FILES: usize = 8;
const MAX_OPEN_DIRS: usize = 8;
const MAX_DIRECTORY_CACHE: usize = 64;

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

#[derive(Clone, Copy)]
struct AtaDevice {
    geometry: Geometry,
    block_handle: u64,
}

impl BlockDevice for AtaDevice {
    type Error = i32;

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        if self.block_handle == 0
            || buffer.len() != self.geometry.block_size()
            || buffer.len() > MAX_BLOCK_READ_BYTES
        {
            return Err(STATUS_INVALID_ARGUMENT);
        }

        let request = BlockReadRequest {
            header: RecordHeader::new(size_of::<BlockReadRequest>() as u32),
            block_device_handle: self.block_handle,
            lba,
            count: 1,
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
            return Err(STATUS_IO);
        }

        if response.header.status != STATUS_OK {
            return Err(response.header.status);
        }

        Ok(())
    }
}

struct MountState {
    mount: ReadOnlyFatMount<AtaDevice>,
    volume: VolumeInfo,
    block_size: u32,
    cluster_size_bytes: u32,
}

#[derive(Clone, Copy)]
struct OpenFileSlot {
    live: bool,
    generation: u64,
    volume: u32,
    mount_handle: Option<FileHandle>,
    size: u64,
}

impl OpenFileSlot {
    const EMPTY: Self = Self {
        live: false,
        generation: 0,
        volume: 0,
        mount_handle: None,
        size: 0,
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
static mut MOUNTS: MaybeUninit<[Option<MountState>; MAX_STORAGE_VOLUMES]> = MaybeUninit::uninit();
// The 128-entry GPT list is too large for the fixed 16 KiB user stack. Keep
// its const initializer in kernel-backed static storage and never construct a
// by-value temporary in service code.
static mut PARTITIONS: PartitionList = PartitionList::new();
static mut DISCOVERY_STATUS: i32 = STATUS_NO_DEVICE;
static mut VOLUME_COUNT: usize = 0;
static mut OPEN_FILES: [OpenFileSlot; MAX_OPEN_FILES] = [OpenFileSlot::EMPTY; MAX_OPEN_FILES];
static mut OPEN_DIRS: [OpenDirSlot; MAX_OPEN_DIRS] = [OpenDirSlot::EMPTY; MAX_OPEN_DIRS];
static mut DIRECTORY_CACHE: [DirectoryCacheEntry; MAX_DIRECTORY_CACHE] =
    [DirectoryCacheEntry::EMPTY; MAX_DIRECTORY_CACHE];

fn mounts_ptr() -> *mut [Option<MountState>; MAX_STORAGE_VOLUMES] {
    core::ptr::addr_of_mut!(MOUNTS).cast::<[Option<MountState>; MAX_STORAGE_VOLUMES]>()
}

#[inline(never)]
fn mounts_init() -> &'static mut [Option<MountState>; MAX_STORAGE_VOLUMES] {
    // Safety: called once during service start before any other mount access.
    // Each slot is initialized in place so the fixed array never becomes a
    // multi-kilobyte stack temporary.
    unsafe {
        let pointer = mounts_ptr();

        for index in 0..MAX_STORAGE_VOLUMES {
            core::ptr::write(&mut (*pointer)[index], None);
        }

        &mut *pointer
    }
}

fn with_mount<R>(index: usize, operation: impl FnOnce(&mut MountState) -> R) -> Option<R> {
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
        reserved: 0,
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
fn block_device() -> Option<AtaDevice> {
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
    let geometry = Geometry::new(block_size, response.block_count, max_transfer.max(1), 1).ok()?;

    Some(AtaDevice {
        geometry,
        block_handle: BLOCK_HANDLE,
    })
}

/// Validates and mounts one GPT partition into a static volume slot.
///
/// Kept out of line so the GPT/FAT validation buffers and the mount value do
/// not merge into one oversized stack frame inside the 16 KiB user stack.
#[inline(never)]
fn try_mount_volume(device: AtaDevice, entry: &PartitionEntry, index: usize) -> bool {
    if index >= MAX_STORAGE_VOLUMES {
        return false;
    }

    let Ok(view) = PartitionView::new(device, entry) else {
        return false;
    };
    let Ok(mount) = ReadOnlyFatMount::new(view) else {
        return false;
    };

    let mut name = [0u8; 36];
    let _ = entry.name().to_utf8(&mut name[..35]);

    let volume = VolumeInfo {
        partition_index: entry.index(),
        fs_type: fs_type(mount.volume().variant()),
        first_lba: entry.first_lba(),
        block_count: entry.block_count(),
        reserved: 0,
        name,
    };

    let block_size = u32::from(mount.volume().bytes_per_sector());
    let Ok(cluster_size_bytes) = u32::try_from(mount.volume().cluster_size_bytes()) else {
        return false;
    };

    // Safety: index is below the fixed mount capacity and the single service
    // task owns the static mount array.
    unsafe {
        (&mut *mounts_ptr())[index] = Some(MountState {
            mount,
            volume,
            block_size,
            cluster_size_bytes,
        });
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
    // task during discovery only. Clearing resets the validated length without
    // building a 17 KiB temporary on the user stack.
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

fn copy_path_request(
    raw_path: &[u8; MAX_STORAGE_PATH_BYTES],
    path_len: u32,
) -> Result<([u8; MAX_STORAGE_PATH_BYTES], usize), i32> {
    validate_path(raw_path, path_len)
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

    let result = with_mount(index, |state| state.mount.resolve_path(path))
        .ok_or(STATUS_INVALID_ARGUMENT)?
        .map_err(map_mount_error)?;

    let (is_dir, size) = match result {
        ResolvedPath::Root => (true, 0u64),
        ResolvedPath::Entry(entry) => (
            entry.is_directory(),
            if entry.is_directory() {
                0
            } else {
                u64::from(entry.file_size())
            },
        ),
    };

    Ok(StatReply {
        header: StorageReplyHeader::ok(sequence, size_of::<StatReply>() as u32),
        is_dir: u32::from(is_dir),
        reserved: 0,
        size,
        reserved2: 0,
    })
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

#[inline(never)]
fn handle_open(sequence: u32, request: &OpenFileRequest) -> Result<OpenFileReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    let index = parse_volume_index(request.volume_index)?;
    let (path, length) = copy_path_request(&request.path, request.path_len)?;
    let path = path_str(&path, length).ok_or(STATUS_PATH_INVALID)?;

    let opened = with_mount(index, |state| match state.mount.open_path(path) {
        Ok(handle) => {
            let size = state.mount.file_size(handle).unwrap_or(0);
            Ok((handle, size))
        }
        Err(error) => Err(map_mount_error(error)),
    })
    .ok_or(STATUS_INVALID_ARGUMENT)??;

    let (handle, size) = opened;
    let Some((slot_index, service_handle)) = alloc_file_handle() else {
        let _ = with_mount(index, |state| state.mount.close(handle));
        return Err(STATUS_TABLE_FULL);
    };

    unsafe {
        OPEN_FILES[slot_index] = OpenFileSlot {
            live: true,
            generation: OPEN_FILES[slot_index].generation,
            volume: request.volume_index,
            mount_handle: Some(handle),
            size,
        };
    }

    Ok(OpenFileReply {
        header: StorageReplyHeader::ok(sequence, size_of::<OpenFileReply>() as u32),
        file_handle: service_handle,
        size,
    })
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

    let (slot_index, generation) = decode_service_handle(request.file_handle)?;
    if slot_index >= MAX_OPEN_FILES {
        return Err(STATUS_INVALID_HANDLE);
    }

    // Safety: the handle table is static and single-task owned.
    let slot = unsafe { OPEN_FILES[slot_index] };
    if !slot.live || slot.generation != generation {
        return Err(STATUS_STALE_HANDLE);
    }

    let max_len = (request.max_len as usize).min(MAX_STORAGE_READ_CHUNK_BYTES);
    let mut reply = ReadFileReply {
        header: StorageReplyHeader::ok(sequence, size_of::<ReadFileReply>() as u32),
        data_len: 0,
        reserved: 0,
        data: [0; MAX_STORAGE_READ_CHUNK_BYTES],
    };

    if max_len == 0 || request.offset >= slot.size {
        return Ok(reply);
    }

    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    let mount_handle = slot.mount_handle.ok_or(STATUS_STALE_HANDLE)?;
    let count = with_mount(volume_index, |state| {
        state
            .mount
            .read_at(mount_handle, request.offset, &mut reply.data[..max_len])
    })
    .ok_or(STATUS_INVALID_ARGUMENT)?
    .map_err(map_mount_error)?;

    reply.data_len = count as u32;
    Ok(reply)
}

#[inline(never)]
fn handle_close(sequence: u32, request: &CloseFileRequest) -> Result<CloseFileReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    let (slot_index, generation) = decode_service_handle(request.file_handle)?;
    if slot_index >= MAX_OPEN_FILES {
        return Err(STATUS_INVALID_HANDLE);
    }

    // Safety: the handle table is static and single-task owned.
    let slot = unsafe { OPEN_FILES[slot_index] };
    if !slot.live || slot.generation != generation {
        return Err(STATUS_STALE_HANDLE);
    }

    let volume_index = usize::try_from(slot.volume).map_err(|_| STATUS_INVALID_ARGUMENT)?;
    if let Some(mount_handle) = slot.mount_handle {
        let _ = with_mount(volume_index, |state| state.mount.close(mount_handle));
    }

    unsafe {
        OPEN_FILES[slot_index].live = false;
    }

    Ok(CloseFileReply {
        header: StorageReplyHeader::ok(sequence, size_of::<CloseFileReply>() as u32),
        reserved: 0,
    })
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

#[inline(never)]
fn handle_open_dir(sequence: u32, request: &OpenDirRequest) -> Result<OpenDirReply, i32> {
    let status = unsafe { DISCOVERY_STATUS };
    if status != STATUS_OK {
        return Err(status);
    }

    let index = parse_volume_index(request.volume_index)?;
    let (path_bytes, length) = copy_path_request(&request.path, request.path_len)?;
    let path = path_str(&path_bytes, length).ok_or(STATUS_PATH_INVALID)?;

    let resolved = with_mount(index, |state| state.mount.resolve_path(path))
        .ok_or(STATUS_INVALID_ARGUMENT)?
        .map_err(map_mount_error)?;

    if !resolved.is_directory() {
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
    let summary: DirectorySummary = with_mount(volume_index, |state| {
        state
            .mount
            .enumerate_directory_path(path, |directory_slot| {
                capture_directory_slot(directory_slot, &mut cache_count);
            })
    })
    .ok_or(STATUS_INVALID_ARGUMENT)?
    .map_err(map_mount_error)?;
    let _ = summary;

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

#[inline(never)]
fn reply_struct<T>(reply_handle: u64, value: &T) -> bool {
    // Safety: every reply record is `repr(C)` plain data with fixed length.
    let bytes =
        unsafe { core::slice::from_raw_parts((value as *const T).cast::<u8>(), size_of::<T>()) };
    reply_bytes(reply_handle, bytes)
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
        STORAGE_OP_MOUNT_INFO => match read_unaligned::<MountInfoRequest>(request) {
            Some(req)
                if req.header.opcode == STORAGE_OP_MOUNT_INFO
                    && req.header.sequence == header.sequence =>
            {
                handle_mount_info(header.sequence, &req).and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
            }
            _ => Err(STATUS_INVALID_ARGUMENT),
        },
        STORAGE_OP_STAT => match read_unaligned::<StatRequest>(request) {
            Some(req)
                if req.header.opcode == STORAGE_OP_STAT
                    && req.header.sequence == header.sequence =>
            {
                handle_stat(header.sequence, &req).and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
            }
            _ => Err(STATUS_INVALID_ARGUMENT),
        },
        STORAGE_OP_OPEN => match read_unaligned::<OpenFileRequest>(request) {
            Some(req)
                if req.header.opcode == STORAGE_OP_OPEN
                    && req.header.sequence == header.sequence =>
            {
                handle_open(header.sequence, &req).and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
            }
            _ => Err(STATUS_INVALID_ARGUMENT),
        },
        STORAGE_OP_READ => match read_unaligned::<ReadFileRequest>(request) {
            Some(req)
                if req.header.opcode == STORAGE_OP_READ
                    && req.header.sequence == header.sequence =>
            {
                handle_read(header.sequence, &req).and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
            }
            _ => Err(STATUS_INVALID_ARGUMENT),
        },
        STORAGE_OP_CLOSE => match read_unaligned::<CloseFileRequest>(request) {
            Some(req)
                if req.header.opcode == STORAGE_OP_CLOSE
                    && req.header.sequence == header.sequence =>
            {
                handle_close(header.sequence, &req).and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
            }
            _ => Err(STATUS_INVALID_ARGUMENT),
        },
        STORAGE_OP_OPEN_DIR => match read_unaligned::<OpenDirRequest>(request) {
            Some(req)
                if req.header.opcode == STORAGE_OP_OPEN_DIR
                    && req.header.sequence == header.sequence =>
            {
                handle_open_dir(header.sequence, &req).and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
            }
            _ => Err(STATUS_INVALID_ARGUMENT),
        },
        STORAGE_OP_LIST_DIR => match read_unaligned::<ListDirRequest>(request) {
            Some(req)
                if req.header.opcode == STORAGE_OP_LIST_DIR
                    && req.header.sequence == header.sequence =>
            {
                handle_list_dir(header.sequence, &req).and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
            }
            _ => Err(STATUS_INVALID_ARGUMENT),
        },
        STORAGE_OP_CLOSE_DIR => match read_unaligned::<CloseDirRequest>(request) {
            Some(req)
                if req.header.opcode == STORAGE_OP_CLOSE_DIR
                    && req.header.sequence == header.sequence =>
            {
                handle_close_dir(header.sequence, &req).and_then(|reply| {
                    let _ = reply_struct(reply_handle, &reply);
                    Ok(())
                })
            }
            _ => Err(STATUS_INVALID_ARGUMENT),
        },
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
