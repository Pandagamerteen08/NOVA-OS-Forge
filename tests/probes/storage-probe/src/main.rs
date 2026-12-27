//! Ordinary ring-3 client probe for IPC and the read-only storage service.
//!
//! The probe receives only one send/call endpoint capability. It never holds a
//! block-device handle: all file and directory access goes through the trusted
//! storage service over bounded synchronous IPC calls.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::size_of;
use core::panic::PanicInfo;

use nova_syscall::storage::{
    CloseDirReply, CloseDirRequest, CloseFileReply, CloseFileRequest, FlushVolumeRequest,
    ListDirReply, ListDirRequest, MountInfoReply, MountInfoRequest, OpenDirReply, OpenDirRequest,
    OpenFileReply, OpenFileRequest, ReadFileReply, ReadFileRequest, STORAGE_CAP_READ,
    STORAGE_CAP_UNMOUNT, STORAGE_CAP_WRITE, STORAGE_ENCRYPTION_NONE, STORAGE_MOUNT_READ_ONLY,
    STORAGE_MOUNT_READ_WRITE, STORAGE_OP_CLOSE, STORAGE_OP_CLOSE_DIR, STORAGE_OP_FLUSH_VOLUME,
    STORAGE_OP_LIST_DIR, STORAGE_OP_MOUNT_INFO, STORAGE_OP_OPEN, STORAGE_OP_OPEN_DIR,
    STORAGE_OP_READ, STORAGE_OP_STAT, STORAGE_OP_UNMOUNT, STORAGE_OP_VOLUME_RECORD,
    STORAGE_OP_VOLUMES, STORAGE_REFUSAL_NONE, STORAGE_UNMOUNT_FLAG_FORCE, StatReply, StatRequest,
    StorageReplyHeader, StorageRequestHeader, UnmountRequest, VolumeRecordReply,
    VolumeRecordRequest, VolumesReply, VolumesRequest,
};
use nova_syscall::storage::{
    PartitionEnumEntry, PartitionEnumerateReply, PartitionEnumerateRequest,
    STORAGE_OP_PARTITION_ENUMERATE, STORAGE_PARTITION_DISCOVERED,
    STORAGE_PARTITION_FORMAT_RECOGNIZED, STORAGE_PARTITION_FORMAT_SUPPORTED,
    STORAGE_PARTITION_METADATA_VALIDATED, STORAGE_PARTITION_MOUNTED_RO,
    STORAGE_PARTITION_MOUNT_FAILED, STORAGE_PARTITION_MOUNT_REFUSED,
    STORAGE_PARTITION_MOUNT_PERMITTED, STORAGE_PARTITION_SIGNATURE_DETECTED,
    STORAGE_PARTITION_TABLE_VALIDATED, STORAGE_REFUSAL_SLOT_LIMIT,
    STORAGE_REFUSAL_UNRECOGNIZED, STORAGE_REFUSAL_UNSUPPORTED_FEATURE,
    STORAGE_REFUSAL_WRITE_UNSUPPORTED, STORAGE_VOLUME_INDEX_NONE,
};
use nova_syscall::{
    ABI_RECORD_VERSION, BlockReadRequest, BlockReadResponse, ERROR_FAULT, EndpointCreateRequest,
    EndpointCreateResponse, HandleCloseRequest, HandleCloseResponse, HandleInfoRequest,
    HandleInfoResponse, HandleTransfer, IpcCallRequest, IpcCallResponse, MAX_IPC_PAYLOAD_BYTES,
    MAX_TRANSFER_HANDLES, OBJECT_TYPE_ENDPOINT, RIGHT_CALL, RIGHT_RECEIVE, RIGHT_SEND,
    RIGHT_TRANSFER, RecordHeader, STATUS_BUSY, STATUS_FAULT, STATUS_INVALID_ARGUMENT,
    STATUS_INVALID_HANDLE, STATUS_NO_DEVICE, STATUS_NOT_FOUND, STATUS_NOT_SUPPORTED, STATUS_OK,
    STATUS_PATH_INVALID, STATUS_PERMISSION, STATUS_STALE_HANDLE, STATUS_TIMEOUT,
    STATUS_WRONG_TYPE, STORAGE_FS_FAT12, STORAGE_FS_FAT16, STORAGE_FS_FAT32,
    STORAGE_FS_UNKNOWN, SYS_BLOCK_READ, SYS_ENDPOINT_CREATE, SYS_EXIT, SYS_HANDLE_CLOSE,
    SYS_HANDLE_INFO, SYS_WRITE, is_error,
};

const ENDPOINT_HANDLE: u64 = 0x0001_0001;

/// Synchronous call syscall number. The coordinator is expected to publish
/// this as `nova_syscall::SYS_IPC_CALL` in the additive ABI table.
const SYS_IPC_CALL: u64 = 27;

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

fn log_number(value: u64) {
    let mut buffer = [0u8; 24];
    let mut index = buffer.len();
    let mut current = value;

    if current == 0 {
        index -= 1;
        buffer[index] = b'0';
    } else {
        while current > 0 && index > 0 {
            index -= 1;
            buffer[index] = b'0' + (current % 10) as u8;
            current /= 10;
        }
    }

    write_bytes(&buffer[index..]);
}

fn exit_process(code: u64) -> ! {
    let _ = unsafe { syscall4(SYS_EXIT, code, 0, 0, 0) };
    loop {
        unsafe { asm!("pause", options(nomem, nostack)) };
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[IPC] Storage probe FAILED: panic\n");
    exit_process(1)
}

fn fail(message: &'static str) -> ! {
    log_text("[IPC] Storage probe FAILED: ");
    log_text(message);
    log_text("\n");
    exit_process(1)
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
    // Safety: the length was checked and the record is plain data.
    Some(unsafe { core::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

fn log_reply_header(header: &StorageReplyHeader) {
    log_text("[IPC] storage reply status=");
    log_number(u64::from(header.status as u32));
}

struct Probe {
    sequence: u32,
    volumes: u32,
    directories: u32,
    reads: u32,
    negatives: u32,
    read_only_a: u32,
    read_only_b: u32,
}

impl Probe {
    fn next_sequence(&mut self) -> u32 {
        let sequence = self.sequence;
        self.sequence = self.sequence.wrapping_add(1);
        if self.sequence == 0 {
            self.sequence = 1;
        }
        sequence
    }

    fn call_raw(
        &mut self,
        endpoint_handle: u64,
        payload_ptr: u64,
        payload_len: u32,
        reply_ptr: u64,
        reply_capacity: u32,
        timeout_ticks: u64,
    ) -> (IpcCallResponse, u64) {
        let request = IpcCallRequest {
            header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
            flags: 0,
            handle_count: 0,
            endpoint_handle,
            payload_ptr,
            payload_len,
            reserved: 0,
            timeout_ticks,
            transfers: [HandleTransfer {
                handle: 0,
                rights: 0,
                reserved: 0,
            }; MAX_TRANSFER_HANDLES],
            reply_ptr,
            reply_capacity,
            reserved2: 0,
        };
        let mut response: IpcCallResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_IPC_CALL,
                (&request as *const IpcCallRequest) as u64,
                size_of::<IpcCallRequest>() as u64,
                (&mut response as *mut IpcCallResponse) as u64,
                size_of::<IpcCallResponse>() as u64,
            )
        };

        if is_error(result) {
            fail("IPC call syscall returned a legacy error");
        }
        (response, result)
    }

    fn storage_call(
        &mut self,
        request_ptr: u64,
        request_len: u32,
        reply_buffer: &mut [u8; MAX_IPC_PAYLOAD_BYTES],
    ) -> (StorageReplyHeader, u32) {
        let (call_response, _) = self.call_raw(
            ENDPOINT_HANDLE,
            request_ptr,
            request_len,
            reply_buffer.as_mut_ptr() as u64,
            MAX_IPC_PAYLOAD_BYTES as u32,
            4000,
        );

        if call_response.header.version != ABI_RECORD_VERSION {
            fail("IPC call reply ABI version mismatch");
        }
        if call_response.header.status != STATUS_OK {
            fail("storage IPC call transport status was not OK");
        }
        if call_response.reply_len < size_of::<StorageReplyHeader>() as u32 {
            fail("storage reply is shorter than its header");
        }
        if call_response.reply_len as usize > MAX_IPC_PAYLOAD_BYTES {
            fail("storage reply exceeds the bounded payload");
        }

        let header =
            read_unaligned::<StorageReplyHeader>(&reply_buffer[..size_of::<StorageReplyHeader>()])
                .unwrap_or_else(|| fail("storage reply header parse failed"));
        (header, call_response.reply_len)
    }

    fn expect_storage_status(
        &mut self,
        request_ptr: u64,
        request_len: u32,
        expected_sequence: u32,
        expected_status: i32,
        message: &'static str,
    ) {
        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, _) = self.storage_call(request_ptr, request_len, &mut reply);

        if header.version != ABI_RECORD_VERSION
            || header.sequence != expected_sequence
            || header.status != expected_status
        {
            log_reply_header(&header);
            log_text("\n");
            fail(message);
        }
        self.negatives += 1;
    }

    fn volumes(&mut self) {
        let sequence = self.next_sequence();
        let request = VolumesRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUMES, sequence),
        };
        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, reply_len) = self.storage_call(
            (&request as *const VolumesRequest) as u64,
            size_of::<VolumesRequest>() as u32,
            &mut reply,
        );

        if header.status != STATUS_OK || header.sequence != sequence {
            fail("volume discovery failed");
        }
        if reply_len < size_of::<VolumesReply>() as u32 {
            fail("volume discovery reply is short");
        }

        let parsed = read_unaligned::<VolumesReply>(&reply[..size_of::<VolumesReply>()])
            .unwrap_or_else(|| fail("volume discovery reply parse failed"));

        if parsed.count != 5 {
            fail("expected five valid FAT volumes");
        }

        let mut fat12 = false;
        let mut fat16 = false;
        let mut fat32 = false;
        for index in 0..parsed.count as usize {
            match parsed.volumes[index].fs_type {
                STORAGE_FS_FAT12 => fat12 = true,
                STORAGE_FS_FAT16 => fat16 = true,
                STORAGE_FS_FAT32 => fat32 = true,
                _ => {}
            }
            if matches!(
                parsed.volumes[index].fs_type,
                STORAGE_FS_FAT12 | STORAGE_FS_FAT16
            ) {
                if self.read_only_a == u32::MAX {
                    self.read_only_a = index as u32;
                } else if self.read_only_b == u32::MAX {
                    self.read_only_b = index as u32;
                }
            }
        }
        if !(fat12 && fat16 && fat32) {
            fail("discovered volume set is missing a FAT variant");
        }

        self.volumes = parsed.count;
    }

    fn expect_ok(
        &mut self,
        request_ptr: u64,
        request_len: u32,
        expected_sequence: u32,
        message: &'static str,
    ) {
        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, _) = self.storage_call(request_ptr, request_len, &mut reply);
        if header.status != STATUS_OK || header.sequence != expected_sequence {
            log_reply_header(&header);
            log_text("\n");
            fail(message);
        }
    }

    fn volume_record(&mut self, volume: u32) -> VolumeRecordReply {
        let sequence = self.next_sequence();
        let request = VolumeRecordRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUME_RECORD, sequence),
            volume_index: volume,
            reserved: 0,
        };
        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, reply_len) = self.storage_call(
            (&request as *const VolumeRecordRequest) as u64,
            size_of::<VolumeRecordRequest>() as u32,
            &mut reply,
        );
        if header.status != STATUS_OK || header.sequence != sequence {
            fail("volume record failed");
        }
        if reply_len < size_of::<VolumeRecordReply>() as u32 {
            fail("volume record reply is short");
        }
        read_unaligned::<VolumeRecordReply>(&reply[..size_of::<VolumeRecordReply>()])
            .unwrap_or_else(|| fail("volume record reply parse failed"))
    }

    fn check_volume_records(&mut self) {
        let mut ids = [[0u8; 16]; 5];
        for volume in 0..5u32 {
            let record = self.volume_record(volume);
            if record.volume_id == [0u8; 16] {
                fail("volume record has a zero volume ID");
            }
            if record.mode != STORAGE_MOUNT_READ_ONLY && record.mode != STORAGE_MOUNT_READ_WRITE {
                fail("volume record has an invalid mount mode");
            }
            if record.grant_mode != record.mode {
                fail("volume record system grant does not match its mount mode");
            }
            if record.encryption_state != STORAGE_ENCRYPTION_NONE {
                fail("volume record has an unexpected encryption state");
            }
            if record.capabilities & (STORAGE_CAP_READ | STORAGE_CAP_UNMOUNT)
                != (STORAGE_CAP_READ | STORAGE_CAP_UNMOUNT)
            {
                fail("volume record is missing read or unmount capability");
            }
            if record.mode == STORAGE_MOUNT_READ_ONLY {
                if record.refusal_reason == STORAGE_REFUSAL_NONE
                    || record.capabilities & STORAGE_CAP_WRITE != 0
                {
                    fail("read-only volume record has an invalid refusal or write capability");
                }
            } else if record.refusal_reason != STORAGE_REFUSAL_NONE
                || record.capabilities & STORAGE_CAP_WRITE == 0
            {
                fail("read-write volume record has a refusal or no write capability");
            }
            if record.first_lba == 0
                || record.block_count == 0
                || record.label_len > record.label.len() as u32
            {
                fail("volume record geometry or label length is invalid");
            }
            if !matches!(
                record.fs_type,
                STORAGE_FS_FAT12 | STORAGE_FS_FAT16 | STORAGE_FS_FAT32
            ) {
                fail("volume record has an unexpected filesystem type");
            }
            for earlier in 0..volume as usize {
                if ids[earlier] == record.volume_id {
                    fail("two volumes share the same volume ID");
                }
            }
            ids[volume as usize] = record.volume_id;
        }
        let repeated = self.volume_record(0);
        if repeated.volume_id != ids[0] {
            fail("volume ID changed between record requests");
        }
    }

    fn check_volume_tombstones(&mut self, first: u32, second: u32) {
        let sequence = self.next_sequence();
        let request = VolumesRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUMES, sequence),
        };
        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, reply_len) = self.storage_call(
            (&request as *const VolumesRequest) as u64,
            size_of::<VolumesRequest>() as u32,
            &mut reply,
        );
        if header.status != STATUS_OK || header.sequence != sequence {
            fail("volume enumeration after unmount failed");
        }
        if reply_len < size_of::<VolumesReply>() as u32 {
            fail("volume enumeration reply after unmount is short");
        }
        let parsed = read_unaligned::<VolumesReply>(&reply[..size_of::<VolumesReply>()])
            .unwrap_or_else(|| fail("volume enumeration reply after unmount parse failed"));
        if parsed.count != 5 {
            fail("volume enumeration count changed after unmount");
        }
        if parsed.volumes[first as usize].fs_type != STORAGE_FS_UNKNOWN
            || parsed.volumes[second as usize].fs_type != STORAGE_FS_UNKNOWN
        {
            fail("unmounted volume slot is not a zeroed tombstone");
        }
        for index in 0..5usize {
            if index == first as usize || index == second as usize {
                continue;
            }
            let expected_fs = match index {
                2 => STORAGE_FS_FAT32,
                3 | 4 => STORAGE_FS_FAT12,
                _ => fail("unexpected mounted volume index after unmount"),
            };
            if parsed.volumes[index].fs_type != expected_fs {
                fail("mounted volume changed during unmount of another volume");
            }
        }
    }

    fn flush_volume(&mut self, volume: u32) {
        let sequence = self.next_sequence();
        let request = FlushVolumeRequest {
            header: StorageRequestHeader::new(STORAGE_OP_FLUSH_VOLUME, sequence),
            volume_index: volume,
            reserved: 0,
        };
        self.expect_ok(
            (&request as *const FlushVolumeRequest) as u64,
            size_of::<FlushVolumeRequest>() as u32,
            sequence,
            "volume flush failed",
        );
    }

    fn unmount(&mut self, volume: u32, flags: u32) {
        let sequence = self.next_sequence();
        let request = UnmountRequest {
            header: StorageRequestHeader::new(STORAGE_OP_UNMOUNT, sequence),
            volume_index: volume,
            flags,
        };
        self.expect_ok(
            (&request as *const UnmountRequest) as u64,
            size_of::<UnmountRequest>() as u32,
            sequence,
            "volume unmount failed",
        );
    }

    fn unmount_tests(&mut self) {
        if self.read_only_a == u32::MAX || self.read_only_b == u32::MAX {
            fail("probe fixture is missing two read-only FAT volumes");
        }
        let normal = self.read_only_b;
        self.flush_volume(normal);
        self.unmount(normal, 0);

        let sequence = self.next_sequence();
        let record = VolumeRecordRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUME_RECORD, sequence),
            volume_index: normal,
            reserved: 0,
        };
        self.expect_storage_status(
            (&record as *const VolumeRecordRequest) as u64,
            size_of::<VolumeRecordRequest>() as u32,
            sequence,
            STATUS_NO_DEVICE,
            "unmounted volume record was not rejected",
        );

        let forced = self.read_only_a;
        let sequence = self.next_sequence();
        let bad_flags = UnmountRequest {
            header: StorageRequestHeader::new(STORAGE_OP_UNMOUNT, sequence),
            volume_index: forced,
            flags: 2,
        };
        self.expect_storage_status(
            (&bad_flags as *const UnmountRequest) as u64,
            size_of::<UnmountRequest>() as u32,
            sequence,
            STATUS_INVALID_ARGUMENT,
            "unknown unmount flag was not rejected",
        );

        let dir_handle = self.open_dir(forced, "/");
        let sequence = self.next_sequence();
        let busy = UnmountRequest {
            header: StorageRequestHeader::new(STORAGE_OP_UNMOUNT, sequence),
            volume_index: forced,
            flags: 0,
        };
        self.expect_storage_status(
            (&busy as *const UnmountRequest) as u64,
            size_of::<UnmountRequest>() as u32,
            sequence,
            STATUS_BUSY,
            "busy volume unmount was not rejected",
        );
        let _ = self.volume_record(forced);
        self.unmount(forced, STORAGE_UNMOUNT_FLAG_FORCE);

        let sequence = self.next_sequence();
        let stale_dir = ListDirRequest {
            header: StorageRequestHeader::new(STORAGE_OP_LIST_DIR, sequence),
            dir_handle,
            cookie: 0,
            max_entries: 4,
        };
        self.expect_storage_status(
            (&stale_dir as *const ListDirRequest) as u64,
            size_of::<ListDirRequest>() as u32,
            sequence,
            STATUS_STALE_HANDLE,
            "directory handle survived forced unmount",
        );

        let sequence = self.next_sequence();
        let record = VolumeRecordRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUME_RECORD, sequence),
            volume_index: forced,
            reserved: 0,
        };
        self.expect_storage_status(
            (&record as *const VolumeRecordRequest) as u64,
            size_of::<VolumeRecordRequest>() as u32,
            sequence,
            STATUS_NO_DEVICE,
            "forced-unmounted volume record was not rejected",
        );

        let sequence = self.next_sequence();
        let mount_info = MountInfoRequest {
            header: StorageRequestHeader::new(STORAGE_OP_MOUNT_INFO, sequence),
            volume_index: forced,
            reserved: 0,
        };
        self.expect_storage_status(
            (&mount_info as *const MountInfoRequest) as u64,
            size_of::<MountInfoRequest>() as u32,
            sequence,
            STATUS_NO_DEVICE,
            "unmounted mount info was not rejected",
        );

        let sequence = self.next_sequence();
        let flush = FlushVolumeRequest {
            header: StorageRequestHeader::new(STORAGE_OP_FLUSH_VOLUME, sequence),
            volume_index: forced,
            reserved: 0,
        };
        self.expect_storage_status(
            (&flush as *const FlushVolumeRequest) as u64,
            size_of::<FlushVolumeRequest>() as u32,
            sequence,
            STATUS_NO_DEVICE,
            "unmounted volume flush was not rejected",
        );

        let sequence = self.next_sequence();
        let again = UnmountRequest {
            header: StorageRequestHeader::new(STORAGE_OP_UNMOUNT, sequence),
            volume_index: forced,
            flags: 0,
        };
        self.expect_storage_status(
            (&again as *const UnmountRequest) as u64,
            size_of::<UnmountRequest>() as u32,
            sequence,
            STATUS_NO_DEVICE,
            "second unmount was not rejected",
        );

        let sequence = self.next_sequence();
        let mut stat: StatRequest = zeroed();
        stat.header = StorageRequestHeader::new(STORAGE_OP_STAT, sequence);
        stat.volume_index = forced;
        stat.path_len = 1;
        stat.path[0] = b'/';
        self.expect_storage_status(
            (&stat as *const StatRequest) as u64,
            size_of::<StatRequest>() as u32,
            sequence,
            STATUS_NO_DEVICE,
            "stat on unmounted volume was not rejected",
        );

        self.check_volume_tombstones(forced, normal);
    }

    fn mount_info(&mut self, volume: u32) {
        let sequence = self.next_sequence();
        let request = MountInfoRequest {
            header: StorageRequestHeader::new(STORAGE_OP_MOUNT_INFO, sequence),
            volume_index: volume,
            reserved: 0,
        };
        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, reply_len) = self.storage_call(
            (&request as *const MountInfoRequest) as u64,
            size_of::<MountInfoRequest>() as u32,
            &mut reply,
        );

        if header.status != STATUS_OK || header.sequence != sequence {
            fail("mount information failed");
        }
        if reply_len < size_of::<MountInfoReply>() as u32 {
            fail("mount information reply is short");
        }
        let parsed = read_unaligned::<MountInfoReply>(&reply[..size_of::<MountInfoReply>()])
            .unwrap_or_else(|| fail("mount information reply parse failed"));
        if parsed.volume_index != volume
            || parsed.block_size != 512
            || parsed.cluster_size_bytes == 0
            || parsed.block_count == 0
        {
            fail("mount information fields are invalid");
        }
    }

    fn open_dir(&mut self, volume: u32, path: &str) -> u64 {
        let sequence = self.next_sequence();
        let mut request: OpenDirRequest = zeroed();
        request.header = StorageRequestHeader::new(STORAGE_OP_OPEN_DIR, sequence);
        request.volume_index = volume;
        let bytes = path.as_bytes();
        if bytes.is_empty() || bytes.len() > request.path.len() {
            fail("invalid path used by probe");
        }
        request.path_len = bytes.len() as u32;
        request.path[..bytes.len()].copy_from_slice(bytes);

        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, reply_len) = self.storage_call(
            (&request as *const OpenDirRequest) as u64,
            size_of::<OpenDirRequest>() as u32,
            &mut reply,
        );
        if header.status != STATUS_OK || header.sequence != sequence {
            fail("open directory failed");
        }
        if reply_len < size_of::<OpenDirReply>() as u32 {
            fail("open directory reply is short");
        }
        let parsed = read_unaligned::<OpenDirReply>(&reply[..size_of::<OpenDirReply>()])
            .unwrap_or_else(|| fail("open directory reply parse failed"));
        if parsed.dir_handle == 0 {
            fail("open directory returned a zero handle");
        }
        self.directories += 1;
        parsed.dir_handle
    }

    fn dir_contains(&mut self, dir_handle: u64, expected: &[u8]) -> bool {
        let mut cookie = 0u32;
        let mut iterations = 0u32;
        let mut found = false;

        loop {
            iterations += 1;
            if iterations > 64 {
                fail("directory listing did not terminate");
            }

            let sequence = self.next_sequence();
            let request = ListDirRequest {
                header: StorageRequestHeader::new(STORAGE_OP_LIST_DIR, sequence),
                dir_handle,
                cookie,
                max_entries: 4,
            };
            let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
            let (header, reply_len) = self.storage_call(
                (&request as *const ListDirRequest) as u64,
                size_of::<ListDirRequest>() as u32,
                &mut reply,
            );
            if header.status != STATUS_OK || header.sequence != sequence {
                fail("directory listing failed");
            }
            if reply_len < size_of::<ListDirReply>() as u32 {
                fail("directory listing reply is short");
            }
            let parsed = read_unaligned::<ListDirReply>(&reply[..size_of::<ListDirReply>()])
                .unwrap_or_else(|| fail("directory listing reply parse failed"));
            if parsed.count > 4 {
                fail("directory listing exceeded its entry bound");
            }

            for index in 0..parsed.count as usize {
                let entry = parsed.entries[index];
                let length = entry.name_len as usize;
                if length > entry.name.len() {
                    fail("directory entry name length is invalid");
                }
                if &entry.name[..length] == expected {
                    found = true;
                }
                if index + 1 == parsed.count as usize {
                    cookie = entry.cookie;
                }
            }

            if parsed.count < 4 {
                break;
            }
        }

        found
    }

    fn partition_enumerate_page(
        &mut self,
        start_index: u32,
        max_entries: u32,
        reply: &mut PartitionEnumerateReply,
    ) {
        let sequence = self.next_sequence();
        let request = PartitionEnumerateRequest {
            header: StorageRequestHeader::new(STORAGE_OP_PARTITION_ENUMERATE, sequence),
            start_index,
            max_entries,
        };
        let mut buffer = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, reply_len) = self.storage_call(
            (&request as *const PartitionEnumerateRequest) as u64,
            size_of::<PartitionEnumerateRequest>() as u32,
            &mut buffer,
        );
        if header.status != STATUS_OK || header.sequence != sequence {
            fail("partition enumeration failed");
        }
        if reply_len < size_of::<PartitionEnumerateReply>() as u32 {
            fail("partition enumeration reply is short");
        }
        *reply = read_unaligned::<PartitionEnumerateReply>(
            &buffer[..size_of::<PartitionEnumerateReply>()],
        )
        .unwrap_or_else(|| fail("partition enumeration reply parse failed"));
    }

    fn log_partition_entry(position: usize, entry: &PartitionEnumEntry) {
        log_text("[IPC] partition position=");
        log_number(position as u64);
        log_text(" state=");
        log_number(u64::from(entry.state_bits));
        log_text(" fs=");
        log_number(u64::from(entry.fs_type));
        log_text(" detected=");
        log_number(u64::from(entry.detected_fs_type));
        log_text(" volume=");
        log_number(u64::from(entry.volume_index));
        log_text(" mode=");
        log_number(u64::from(entry.mount_mode));
        log_text(" refusal=");
        log_number(u64::from(entry.refusal_reason));
        log_text("\n");
    }

    fn partitions(&mut self) {
        let mut collected = [zeroed::<PartitionEnumEntry>(); 8];
        let mut total = 0u32;
        let mut start = 0u32;
        let mut pages = 0u32;
        loop {
            pages += 1;
            if pages > 8 {
                fail("partition enumeration did not terminate");
            }
            let mut page: PartitionEnumerateReply = zeroed();
            self.partition_enumerate_page(start, 2, &mut page);
            if page.reserved != 0 || page.count > 2 {
                fail("partition enumeration page bounds are invalid");
            }
            for offset in page.count as usize..page.entries.len() {
                if page.entries[offset] != zeroed::<PartitionEnumEntry>() {
                    fail("partition enumeration tail entry is not zero padding");
                }
            }
            if pages == 1 {
                total = page.total;
                if total != 8 {
                    fail("expected eight discovered partitions");
                }
            } else if page.total != total {
                fail("partition total changed between pages");
            }
            if page.next_index != start + page.count {
                fail("partition enumeration next_index is invalid");
            }
            for offset in 0..page.count as usize {
                let position = start as usize + offset;
                if position >= collected.len() {
                    fail("partition enumeration exceeded fixture size");
                }
                collected[position] = page.entries[offset];
            }
            start = page.next_index;
            if page.count == 0 || start >= total {
                break;
            }
        }
        if start != 8 {
            fail("partition enumeration did not return all eight partitions");
        }

        // Repeated enumeration must return identical records, and a tail page
        // past the end must contain only zero padding.
        let mut repeated: PartitionEnumerateReply = zeroed();
        self.partition_enumerate_page(0, 8, &mut repeated);
        if repeated.total != 8 || repeated.count != 8 || repeated.next_index != 8 {
            fail("repeated partition enumeration count is invalid");
        }
        for position in 0..8usize {
            if repeated.entries[position] != collected[position] {
                fail("partition enumeration is not stable across requests");
            }
        }
        let mut past_end: PartitionEnumerateReply = zeroed();
        self.partition_enumerate_page(8, 4, &mut past_end);
        if past_end.total != 8 || past_end.count != 0 || past_end.next_index != 8 {
            fail("partition enumeration past-end page is invalid");
        }
        for entry in &past_end.entries {
            if *entry != zeroed::<PartitionEnumEntry>() {
                fail("partition enumeration past-end page is not zero padding");
            }
        }
        let mut zero_limit: PartitionEnumerateReply = zeroed();
        self.partition_enumerate_page(3, 0, &mut zero_limit);
        if zero_limit.total != 8
            || zero_limit.count != 0
            || zero_limit.next_index != 3
            || zero_limit.reserved != 0
        {
            fail("partition enumeration zero-limit page is invalid");
        }
        for entry in &zero_limit.entries {
            if *entry != zeroed::<PartitionEnumEntry>() {
                fail("partition enumeration zero-limit page is not zero padding");
            }
        }

        let base = STORAGE_PARTITION_DISCOVERED | STORAGE_PARTITION_TABLE_VALIDATED;
        let detected_bits = base
            | STORAGE_PARTITION_SIGNATURE_DETECTED
            | STORAGE_PARTITION_FORMAT_RECOGNIZED
            | STORAGE_PARTITION_FORMAT_SUPPORTED;
        let read_only_bits =
            detected_bits | STORAGE_PARTITION_METADATA_VALIDATED | STORAGE_PARTITION_MOUNT_PERMITTED | STORAGE_PARTITION_MOUNTED_RO;
        let slot_limit_bits =
            detected_bits | STORAGE_PARTITION_METADATA_VALIDATED | STORAGE_PARTITION_MOUNT_REFUSED;
        for position in 0..8usize {
            let entry = collected[position];
            if entry.partition_index != position as u32 {
                fail("partition index mismatch");
            }
            if position < 2 {
                if entry.state_bits != base
                    || entry.fs_type != 0
                    || entry.detected_fs_type != 0
                    || entry.volume_index != STORAGE_VOLUME_INDEX_NONE
                    || entry.mount_mode != 0
                    || entry.refusal_reason != STORAGE_REFUSAL_UNRECOGNIZED
                {
                    Self::log_partition_entry(position, &entry);
                    fail("unrecognized partition state is invalid");
                }
            } else if position < 7 {
                let expected_fs = match position {
                    2 | 5 | 6 => STORAGE_FS_FAT12,
                    3 => STORAGE_FS_FAT16,
                    _ => STORAGE_FS_FAT32,
                };
                let expected_refusal = if position == 4 {
                    STORAGE_REFUSAL_UNSUPPORTED_FEATURE
                } else {
                    STORAGE_REFUSAL_WRITE_UNSUPPORTED
                };
                let (expected_bits, expected_mode) =
                    (read_only_bits, STORAGE_MOUNT_READ_ONLY);
                if entry.state_bits != expected_bits
                    || entry.fs_type != expected_fs
                    || entry.detected_fs_type != expected_fs
                    || entry.volume_index != position as u32 - 2
                    || entry.mount_mode != expected_mode
                    || entry.refusal_reason != expected_refusal
                {
                    Self::log_partition_entry(position, &entry);
                    fail("mounted FAT partition state is invalid");
                }
            } else if entry.state_bits != slot_limit_bits
                || entry.fs_type != STORAGE_FS_FAT12
                || entry.detected_fs_type != STORAGE_FS_FAT12
                || entry.volume_index != STORAGE_VOLUME_INDEX_NONE
                || entry.mount_mode != 0
                || entry.refusal_reason != STORAGE_REFUSAL_SLOT_LIMIT
                || entry.state_bits & (STORAGE_PARTITION_MOUNT_PERMITTED | STORAGE_PARTITION_MOUNT_FAILED) != 0
            {
                Self::log_partition_entry(position, &entry);
                fail("slot-limit FAT partition state is invalid");
            }
            if entry.reserved != 0 || entry.label_len > entry.label.len() as u32 {
                fail("partition entry reserved or label length is invalid");
            }
        }
        if collected[7].state_bits & STORAGE_PARTITION_MOUNT_PERMITTED != 0 {
            fail("slot-limit partition was reported as mount-permitted");
        }
        log_text("[IPC] Storage probe partitions=8 mounted=5 unrecognized=2 slot_limit=1\n");
    }

    fn close_dir(&mut self, dir_handle: u64) {
        let sequence = self.next_sequence();
        let request = CloseDirRequest {
            header: StorageRequestHeader::new(STORAGE_OP_CLOSE_DIR, sequence),
            dir_handle,
        };
        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, reply_len) = self.storage_call(
            (&request as *const CloseDirRequest) as u64,
            size_of::<CloseDirRequest>() as u32,
            &mut reply,
        );
        if header.status != STATUS_OK || header.sequence != sequence {
            fail("close directory failed");
        }
        if reply_len < size_of::<CloseDirReply>() as u32 {
            fail("close directory reply is short");
        }
    }

    fn list_expected(&mut self, volume: u32, path: &str, expected: &[&[u8]]) {
        let dir_handle = self.open_dir(volume, path);
        for name in expected {
            if !self.dir_contains(dir_handle, name) {
                fail("expected directory entry was not found");
            }
        }
        self.close_dir(dir_handle);

        let sequence = self.next_sequence();
        let request = CloseDirRequest {
            header: StorageRequestHeader::new(STORAGE_OP_CLOSE_DIR, sequence),
            dir_handle,
        };
        self.expect_storage_status(
            (&request as *const CloseDirRequest) as u64,
            size_of::<CloseDirRequest>() as u32,
            sequence,
            STATUS_STALE_HANDLE,
            "closed directory handle was not stale",
        );
    }

    fn stat(&mut self, volume: u32, path: &str) -> StatReply {
        let sequence = self.next_sequence();
        let mut request: StatRequest = zeroed();
        request.header = StorageRequestHeader::new(STORAGE_OP_STAT, sequence);
        request.volume_index = volume;
        let bytes = path.as_bytes();
        if bytes.is_empty() || bytes.len() > request.path.len() {
            fail("invalid stat path used by probe");
        }
        request.path_len = bytes.len() as u32;
        request.path[..bytes.len()].copy_from_slice(bytes);

        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, reply_len) = self.storage_call(
            (&request as *const StatRequest) as u64,
            size_of::<StatRequest>() as u32,
            &mut reply,
        );
        if header.status != STATUS_OK || header.sequence != sequence {
            fail("stat failed");
        }
        if reply_len < size_of::<StatReply>() as u32 {
            fail("stat reply is short");
        }
        read_unaligned::<StatReply>(&reply[..size_of::<StatReply>()])
            .unwrap_or_else(|| fail("stat reply parse failed"))
    }

    fn open_file(&mut self, volume: u32, path: &str) -> (u64, u64) {
        let sequence = self.next_sequence();
        let mut request: OpenFileRequest = zeroed();
        request.header = StorageRequestHeader::new(STORAGE_OP_OPEN, sequence);
        request.volume_index = volume;
        let bytes = path.as_bytes();
        if bytes.is_empty() || bytes.len() > request.path.len() {
            fail("invalid open path used by probe");
        }
        request.path_len = bytes.len() as u32;
        request.path[..bytes.len()].copy_from_slice(bytes);

        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, reply_len) = self.storage_call(
            (&request as *const OpenFileRequest) as u64,
            size_of::<OpenFileRequest>() as u32,
            &mut reply,
        );
        if header.status != STATUS_OK || header.sequence != sequence {
            fail("open failed");
        }
        if reply_len < size_of::<OpenFileReply>() as u32 {
            fail("open reply is short");
        }
        let parsed = read_unaligned::<OpenFileReply>(&reply[..size_of::<OpenFileReply>()])
            .unwrap_or_else(|| fail("open reply parse failed"));
        if parsed.file_handle == 0 {
            fail("open returned a zero file handle");
        }
        (parsed.file_handle, parsed.size)
    }

    fn read_file(&mut self, file_handle: u64, offset: u64, max_len: u32) -> ReadFileReply {
        let sequence = self.next_sequence();
        let request = ReadFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_READ, sequence),
            file_handle,
            offset,
            max_len,
            reserved: 0,
        };
        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, reply_len) = self.storage_call(
            (&request as *const ReadFileRequest) as u64,
            size_of::<ReadFileRequest>() as u32,
            &mut reply,
        );
        if header.status != STATUS_OK || header.sequence != sequence {
            fail("file read failed");
        }
        if reply_len < size_of::<ReadFileReply>() as u32 {
            fail("file read reply is short");
        }
        self.reads += 1;
        read_unaligned::<ReadFileReply>(&reply[..size_of::<ReadFileReply>()])
            .unwrap_or_else(|| fail("file read reply parse failed"))
    }

    fn close_file(&mut self, file_handle: u64) {
        let sequence = self.next_sequence();
        let request = CloseFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_CLOSE, sequence),
            file_handle,
        };
        let mut reply = [0u8; MAX_IPC_PAYLOAD_BYTES];
        let (header, reply_len) = self.storage_call(
            (&request as *const CloseFileRequest) as u64,
            size_of::<CloseFileRequest>() as u32,
            &mut reply,
        );
        if header.status != STATUS_OK || header.sequence != sequence {
            fail("close file failed");
        }
        if reply_len < size_of::<CloseFileReply>() as u32 {
            fail("close file reply is short");
        }
    }

    fn path_and_handle_negatives(&mut self) {
        let volume = 0u32;

        // Path traversal, relative paths, backslashes and overlong paths.
        for path in ["/../SMALL.BIN", "relative", "/SUB\\DIR"] {
            let sequence = self.next_sequence();
            let mut request: StatRequest = zeroed();
            request.header = StorageRequestHeader::new(STORAGE_OP_STAT, sequence);
            request.volume_index = volume;
            request.path_len = path.len() as u32;
            request.path[..path.len()].copy_from_slice(path.as_bytes());
            self.expect_storage_status(
                (&request as *const StatRequest) as u64,
                size_of::<StatRequest>() as u32,
                sequence,
                STATUS_PATH_INVALID,
                "invalid path was not rejected",
            );
        }

        let sequence = self.next_sequence();
        let mut overlong: StatRequest = zeroed();
        overlong.header = StorageRequestHeader::new(STORAGE_OP_STAT, sequence);
        overlong.volume_index = volume;
        overlong.path_len = 129;
        self.expect_storage_status(
            (&overlong as *const StatRequest) as u64,
            size_of::<StatRequest>() as u32,
            sequence,
            STATUS_PATH_INVALID,
            "overlong path was not rejected",
        );

        let sequence = self.next_sequence();
        let mut missing: StatRequest = zeroed();
        missing.header = StorageRequestHeader::new(STORAGE_OP_STAT, sequence);
        missing.volume_index = volume;
        let path = b"/NOPE.TXT";
        missing.path_len = path.len() as u32;
        missing.path[..path.len()].copy_from_slice(path);
        self.expect_storage_status(
            (&missing as *const StatRequest) as u64,
            size_of::<StatRequest>() as u32,
            sequence,
            STATUS_NOT_FOUND,
            "missing file was not reported as not found",
        );

        let sequence = self.next_sequence();
        let bad_volume = MountInfoRequest {
            header: StorageRequestHeader::new(STORAGE_OP_MOUNT_INFO, sequence),
            volume_index: 99,
            reserved: 0,
        };
        self.expect_storage_status(
            (&bad_volume as *const MountInfoRequest) as u64,
            size_of::<MountInfoRequest>() as u32,
            sequence,
            STATUS_INVALID_ARGUMENT,
            "invalid volume index was not rejected",
        );

        let sequence = self.next_sequence();
        let stale_file = ReadFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_READ, sequence),
            file_handle: 0x0001_0001,
            offset: 0,
            max_len: 8,
            reserved: 0,
        };
        self.expect_storage_status(
            (&stale_file as *const ReadFileRequest) as u64,
            size_of::<ReadFileRequest>() as u32,
            sequence,
            STATUS_STALE_HANDLE,
            "invalid file handle was not rejected as stale or invalid",
        );

        // Service-side protocol validation: bad version and unknown opcode.
        let sequence = 777u32;
        let mut bad_version = VolumesRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUMES, sequence),
        };
        bad_version.header.version = 99;
        self.expect_storage_status(
            (&bad_version as *const VolumesRequest) as u64,
            size_of::<VolumesRequest>() as u32,
            sequence,
            STATUS_INVALID_ARGUMENT,
            "bad protocol version was not rejected",
        );

        let sequence = 778u32;
        let mut unknown = VolumesRequest {
            header: StorageRequestHeader::new(99, sequence),
        };
        unknown.header.reserved = 0;
        self.expect_storage_status(
            (&unknown as *const VolumesRequest) as u64,
            size_of::<VolumesRequest>() as u32,
            sequence,
            STATUS_NOT_SUPPORTED,
            "unknown storage opcode was not rejected",
        );
    }

    fn handle_info(&mut self, handle: u64) -> HandleInfoResponse {
        let request = HandleInfoRequest {
            header: RecordHeader::new(size_of::<HandleInfoRequest>() as u32),
            handle,
        };
        let mut response: HandleInfoResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_HANDLE_INFO,
                (&request as *const HandleInfoRequest) as u64,
                size_of::<HandleInfoRequest>() as u64,
                (&mut response as *mut HandleInfoResponse) as u64,
                size_of::<HandleInfoResponse>() as u64,
            )
        };
        if is_error(result) {
            fail("handle info syscall failed");
        }
        response
    }

    fn handle_close(&mut self, handle: u64) -> HandleCloseResponse {
        let request = HandleCloseRequest {
            header: RecordHeader::new(size_of::<HandleCloseRequest>() as u32),
            handle,
            reserved: 0,
        };
        let mut response: HandleCloseResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_HANDLE_CLOSE,
                (&request as *const HandleCloseRequest) as u64,
                size_of::<HandleCloseRequest>() as u64,
                (&mut response as *mut HandleCloseResponse) as u64,
                size_of::<HandleCloseResponse>() as u64,
            )
        };
        if is_error(result) {
            fail("handle close syscall failed");
        }
        response
    }

    fn create_endpoint(&mut self) -> u64 {
        let request = EndpointCreateRequest {
            header: RecordHeader::new(size_of::<EndpointCreateRequest>() as u32),
            flags: 0,
            reserved: 0,
        };
        let mut response: EndpointCreateResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_ENDPOINT_CREATE,
                (&request as *const EndpointCreateRequest) as u64,
                size_of::<EndpointCreateRequest>() as u64,
                (&mut response as *mut EndpointCreateResponse) as u64,
                size_of::<EndpointCreateResponse>() as u64,
            )
        };
        if is_error(result) || response.header.status != STATUS_OK || response.endpoint_handle == 0
        {
            fail("endpoint create failed");
        }
        response.endpoint_handle
    }

    fn generic_ipc_tests(&mut self) {
        let endpoint = self.create_endpoint();

        let info = self.handle_info(endpoint);
        if info.header.status != STATUS_OK
            || info.object_type != OBJECT_TYPE_ENDPOINT
            || info.rights & (RIGHT_SEND | RIGHT_RECEIVE | RIGHT_CALL | RIGHT_TRANSFER)
                != (RIGHT_SEND | RIGHT_RECEIVE | RIGHT_CALL | RIGHT_TRANSFER)
        {
            fail("endpoint handle info is invalid");
        }

        // Wrong object type: use the endpoint where a block handle is required.
        let mut buffer = [0u8; 512];
        let block_request = BlockReadRequest {
            header: RecordHeader::new(size_of::<BlockReadRequest>() as u32),
            block_device_handle: endpoint,
            lba: 0,
            count: 1,
            buffer_len: 512,
            buffer_ptr: buffer.as_mut_ptr() as u64,
        };
        let mut block_response: BlockReadResponse = zeroed();
        let block_result = unsafe {
            syscall4(
                SYS_BLOCK_READ,
                (&block_request as *const BlockReadRequest) as u64,
                size_of::<BlockReadRequest>() as u64,
                (&mut block_response as *mut BlockReadResponse) as u64,
                size_of::<BlockReadResponse>() as u64,
            )
        };
        if is_error(block_result) || block_response.header.status != STATUS_WRONG_TYPE {
            fail("wrong-type block access was not rejected");
        }
        self.negatives += 1;

        // Invalid payload pointer: the receive syscall reports FAULT in the
        // response record and never copies partial data.
        let sequence = self.next_sequence();
        let _ = sequence;
        let mut invalid_receive_request = nova_syscall::IpcReceiveRequest {
            header: RecordHeader::new(size_of::<nova_syscall::IpcReceiveRequest>() as u32),
            flags: 0,
            reserved: 0,
            endpoint_handle: endpoint,
            payload_ptr: 0xffff_8000_0000_0000,
            payload_len: 8,
            reserved2: 0,
            timeout_ticks: 10,
        };
        let mut invalid_receive_response: nova_syscall::IpcReceiveResponse = zeroed();
        let receive_result = unsafe {
            syscall4(
                nova_syscall::SYS_IPC_RECEIVE,
                (&mut invalid_receive_request as *mut nova_syscall::IpcReceiveRequest) as u64,
                size_of::<nova_syscall::IpcReceiveRequest>() as u64,
                (&mut invalid_receive_response as *mut nova_syscall::IpcReceiveResponse) as u64,
                size_of::<nova_syscall::IpcReceiveResponse>() as u64,
            )
        };
        if is_error(receive_result) || invalid_receive_response.header.status != STATUS_FAULT {
            fail("invalid IPC payload pointer was not rejected as FAULT");
        }
        self.negatives += 1;

        // Invalid syscall record pointer is a legacy ERROR_FAULT before any
        // handle or response is written.
        let close_request = HandleCloseRequest {
            header: RecordHeader::new(size_of::<HandleCloseRequest>() as u32),
            handle: endpoint,
            reserved: 0,
        };
        let mut close_response: HandleCloseResponse = zeroed();
        let bad_pointer_result = unsafe {
            syscall4(
                SYS_HANDLE_CLOSE,
                0xffff_8000_0000_0000,
                size_of::<HandleCloseRequest>() as u64,
                (&mut close_response as *mut HandleCloseResponse) as u64,
                size_of::<HandleCloseResponse>() as u64,
            )
        };
        let _ = close_request;
        if bad_pointer_result != ERROR_FAULT {
            fail("invalid request pointer did not return legacy ERROR_FAULT");
        }
        self.negatives += 1;

        // Synchronous call timeout: no receiver exists, so the timer wakes the
        // caller with STATUS_TIMEOUT in the response record.
        let call_header = RecordHeader::new(size_of::<IpcCallRequest>() as u32);
        let mut timeout_request = IpcCallRequest {
            header: call_header,
            flags: 0,
            handle_count: 0,
            endpoint_handle: endpoint,
            payload_ptr: 0,
            payload_len: 0,
            reserved: 0,
            timeout_ticks: 5,
            transfers: [HandleTransfer {
                handle: 0,
                rights: 0,
                reserved: 0,
            }; MAX_TRANSFER_HANDLES],
            reply_ptr: 0,
            reply_capacity: 0,
            reserved2: 0,
        };
        let mut timeout_response: IpcCallResponse = zeroed();
        let timeout_result = unsafe {
            syscall4(
                SYS_IPC_CALL,
                (&mut timeout_request as *mut IpcCallRequest) as u64,
                size_of::<IpcCallRequest>() as u64,
                (&mut timeout_response as *mut IpcCallResponse) as u64,
                size_of::<IpcCallResponse>() as u64,
            )
        };
        if is_error(timeout_result)
            || timeout_response.header.version != ABI_RECORD_VERSION
            || timeout_response.header.status != STATUS_TIMEOUT
        {
            fail("IPC call timeout was not reported");
        }
        self.negatives += 1;

        // Closing the endpoint and reusing the stale handle must fail.
        let close = self.handle_close(endpoint);
        if close.header.status != STATUS_OK {
            fail("endpoint close failed");
        }
        let stale = self.handle_info(endpoint);
        if stale.header.status != STATUS_STALE_HANDLE {
            fail("stale endpoint handle was not rejected");
        }
        self.negatives += 1;
        let second_close = self.handle_close(endpoint);
        if second_close.header.status != STATUS_STALE_HANDLE {
            fail("second endpoint close was not stale");
        }
        self.negatives += 1;

        let invalid = self.handle_info(0);
        if invalid.header.status != STATUS_INVALID_HANDLE {
            fail("invalid handle value was not rejected");
        }
        self.negatives += 1;

        // A second endpoint exercises unauthorized service-control use and is
        // then closed cleanly.
        let second = self.create_endpoint();
        let mut service_request = nova_syscall::ServiceStartRequest {
            header: RecordHeader::new(size_of::<nova_syscall::ServiceStartRequest>() as u32),
            service_id: nova_syscall::SERVICE_ID_STORAGE,
            flags: 0,
            control_handle: second,
            arg_handle: 0,
            reserved: 0,
        };
        let mut service_response: nova_syscall::ServiceStartResponse = zeroed();
        let service_result = unsafe {
            syscall4(
                nova_syscall::SYS_SERVICE_START,
                (&mut service_request as *mut nova_syscall::ServiceStartRequest) as u64,
                size_of::<nova_syscall::ServiceStartRequest>() as u64,
                (&mut service_response as *mut nova_syscall::ServiceStartResponse) as u64,
                size_of::<nova_syscall::ServiceStartResponse>() as u64,
            )
        };
        if is_error(service_result)
            || !(service_response.header.status == STATUS_WRONG_TYPE
                || service_response.header.status == STATUS_PERMISSION)
        {
            fail("unauthorized service start was not rejected");
        }
        self.negatives += 1;
        let _ = self.handle_close(second);
    }

    fn run(&mut self) {
        self.volumes();
        self.mount_info(0);
        self.check_volume_records();

        let root_expected: &[&[u8]] = &[b"SMALL.BIN", b"MULTI.BIN", b"EMPTY.BIN", b"SUBDIR"];
        self.list_expected(0, "/", root_expected);
        self.list_expected(0, "/SUBDIR", &[b"NESTED"]);
        self.list_expected(0, "/SUBDIR/NESTED", &[b"DEEP.BIN", b"LEVEL2"]);

        let small = self.stat(0, "/SMALL.BIN");
        if small.is_dir != 0 || small.size != 13 {
            fail("SMALL.BIN stat is invalid");
        }
        let subdir = self.stat(0, "/SUBDIR");
        if subdir.is_dir != 1 || subdir.size != 0 {
            fail("SUBDIR stat is invalid");
        }
        let deep = self.stat(0, "/SUBDIR/NESTED/DEEP.BIN");
        if deep.is_dir != 0 || deep.size != 600 {
            fail("DEEP.BIN stat is invalid");
        }

        let (small_handle, small_size) = self.open_file(0, "/SMALL.BIN");
        if small_size != 13 {
            fail("SMALL.BIN open size is invalid");
        }
        let first = self.read_file(small_handle, 0, 13);
        if first.data_len != 13 || &first.data[..13] != b"NOVA-OS-FILE!" {
            fail("SMALL.BIN content mismatch");
        }
        let partial = self.read_file(small_handle, 5, 4);
        if partial.data_len != 4 || &partial.data[..4] != b"OS-F" {
            fail("SMALL.BIN offset read mismatch");
        }
        let eof = self.read_file(small_handle, 13, 16);
        if eof.data_len != 0 {
            fail("SMALL.BIN EOF read returned data");
        }
        self.close_file(small_handle);
        let stale_close = CloseFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_CLOSE, self.next_sequence()),
            file_handle: small_handle,
        };
        let stale_sequence = stale_close.header.sequence;
        self.expect_storage_status(
            (&stale_close as *const CloseFileRequest) as u64,
            size_of::<CloseFileRequest>() as u32,
            stale_sequence,
            STATUS_STALE_HANDLE,
            "closed file handle was not stale",
        );

        let (empty_handle, empty_size) = self.open_file(0, "/EMPTY.BIN");
        if empty_size != 0 {
            fail("EMPTY.BIN size is not zero");
        }
        let empty_read = self.read_file(empty_handle, 0, 16);
        if empty_read.data_len != 0 {
            fail("EMPTY.BIN read returned data");
        }
        self.close_file(empty_handle);

        let (multi_handle, multi_size) = self.open_file(0, "/MULTI.BIN");
        if multi_size != 1024 {
            fail("MULTI.BIN size is invalid");
        }
        let mut offset = 0u64;
        while offset < 1024 {
            let chunk = self.read_file(multi_handle, offset, 256);
            if chunk.data_len != 256 {
                fail("MULTI.BIN chunk length is invalid");
            }
            for index in 0..256usize {
                let expected = (5u64.wrapping_add((offset + index as u64) * 7) & 0xff) as u8;
                if chunk.data[index] != expected {
                    fail("MULTI.BIN content mismatch");
                }
            }
            offset += 256;
        }
        let multi_eof = self.read_file(multi_handle, 1024, 16);
        if multi_eof.data_len != 0 {
            fail("MULTI.BIN EOF read returned data");
        }
        self.close_file(multi_handle);

        let (deep_handle, deep_size) = self.open_file(0, "/SUBDIR/NESTED/DEEP.BIN");
        if deep_size != 600 {
            fail("DEEP.BIN open size is invalid");
        }
        let deep_chunk = self.read_file(deep_handle, 0, 16);
        if deep_chunk.data_len != 16 {
            fail("DEEP.BIN read length is invalid");
        }
        for index in 0..16usize {
            let expected = (23u64.wrapping_add(index as u64 * 7) & 0xff) as u8;
            if deep_chunk.data[index] != expected {
                fail("DEEP.BIN content mismatch");
            }
        }
        self.close_file(deep_handle);

        self.partitions();
        self.path_and_handle_negatives();
        self.generic_ipc_tests();
        self.unmount_tests();
    }
}

#[unsafe(no_mangle)]
#[allow(unreachable_code)]
pub extern "C" fn _start() -> ! {
    log_text("[IPC] Storage probe started.\n");

    let mut probe = Probe {
        sequence: 1,
        volumes: 0,
        directories: 0,
        reads: 0,
        negatives: 0,
        read_only_a: u32::MAX,
        read_only_b: u32::MAX,
    };
    probe.run();

    log_text("[IPC] Storage probe: volumes=");
    log_number(u64::from(probe.volumes));
    log_text(" dirs=");
    log_number(u64::from(probe.directories));
    log_text(" reads=");
    log_number(u64::from(probe.reads));
    log_text(" negative=");
    log_number(u64::from(probe.negatives));
    log_text("\n");
    log_text("[IPC] Storage probe passed.\n");
    exit_process(0)
}
