//! Ring-3 storage protocol v2 write probe.
//!
//! Launched with one storage-service endpoint handle at slot 1
//! (`0x0001_0001`, installed by the coordinator's probe launch arm), this
//! probe discovers the first writable volume and exercises the bounded
//! protocol-v2 operations: MKDIR, OPEN_WRITE, 4 KiB WRITE, READ_BIG, FLUSH,
//! reopen/read-back, RENAME, STAT, TRUNCATE and REMOVE. It holds no block
//! device capability and never bypasses the storage service.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::size_of;
use core::panic::PanicInfo;

use nova_syscall::storage::{
    CloseFileReply, CloseFileRequest, CreateRequest, FileOpReply, FlushRequest, OpenWriteReply,
    OpenWriteRequest, ReadBigReply, ReadBigRequest, RemoveRequest, RenameRequest, STORAGE_OP_CLOSE,
    STORAGE_OP_FLUSH, STORAGE_OP_MKDIR, STORAGE_OP_OPEN, STORAGE_OP_OPEN_WRITE,
    STORAGE_OP_READ_BIG, STORAGE_OP_REMOVE, STORAGE_OP_RENAME, STORAGE_OP_STAT,
    STORAGE_OP_TRUNCATE, STORAGE_OP_VOLUMES, STORAGE_OP_WRITE, StatReply, StatRequest,
    StorageReplyHeader, StorageRequestHeader, TruncateFileReply, TruncateFileRequest, VolumesReply,
    VolumesRequest, WriteFileReply, WriteFileRequest,
};
use nova_syscall::{
    ABI_RECORD_VERSION, HandleTransfer, IpcCallRequest, IpcCallResponse, MAX_IPC_PAYLOAD_BYTES,
    MAX_TRANSFER_HANDLES, RecordHeader, STATUS_INVALID_ARGUMENT, STATUS_NOT_FOUND,
    STATUS_NOT_SUPPORTED, STATUS_OK, STATUS_STATE, SYS_EXIT, SYS_IPC_CALL, SYS_WRITE, is_error,
};

const ENDPOINT_HANDLE: u64 = 0x0001_0001;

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
    write_bytes(&digits[start..]);
}

fn exit_process(code: u64) -> ! {
    let _ = unsafe { syscall4(SYS_EXIT, code, 0, 0, 0) };
    loop {
        unsafe {
            asm!("pause", options(nomem, nostack));
        }
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[STORAGE-WRITE] FAILED: panic\n");
    exit_process(1)
}

fn fail(message: &'static str) -> ! {
    log_text("[STORAGE-WRITE] FAILED: ");
    log_text(message);
    log_text("\n");
    exit_process(1)
}

fn zeroed<T>() -> T {
    unsafe { core::mem::zeroed() }
}

fn read_unaligned<T: Copy>(bytes: &[u8]) -> Option<T> {
    if bytes.len() != size_of::<T>() {
        return None;
    }
    Some(unsafe { core::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

#[repr(align(8))]
struct AlignedRequest([u8; MAX_IPC_PAYLOAD_BYTES]);
#[repr(align(8))]
struct AlignedReply([u8; MAX_IPC_PAYLOAD_BYTES]);

static mut REQUEST_BUFFER: AlignedRequest = AlignedRequest([0; MAX_IPC_PAYLOAD_BYTES]);
static mut REPLY_BUFFER: AlignedReply = AlignedReply([0; MAX_IPC_PAYLOAD_BYTES]);

struct Probe {
    sequence: u32,
    volume: usize,
}

impl Probe {
    const fn new() -> Self {
        Self {
            sequence: 1,
            volume: 0,
        }
    }

    fn next_sequence(&mut self) -> u32 {
        let value = self.sequence;
        self.sequence = self.sequence.wrapping_add(1);
        if self.sequence == 0 {
            self.sequence = 1;
        }
        value
    }

    fn call(&mut self, request_ptr: u64, request_len: u32) -> (StorageReplyHeader, u32) {
        let reply_ptr = unsafe { core::ptr::addr_of_mut!(REPLY_BUFFER.0).cast::<u8>() as u64 };
        let request = IpcCallRequest {
            header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
            flags: 0,
            handle_count: 0,
            endpoint_handle: ENDPOINT_HANDLE,
            payload_ptr: request_ptr,
            payload_len: request_len,
            reserved: 0,
            timeout_ticks: 5000,
            transfers: [HandleTransfer {
                handle: 0,
                rights: 0,
                reserved: 0,
            }; MAX_TRANSFER_HANDLES],
            reply_ptr,
            reply_capacity: MAX_IPC_PAYLOAD_BYTES as u32,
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
        if response.header.status != STATUS_OK {
            fail("storage IPC call transport status was not OK");
        }
        let reply_len = response.reply_len;
        if reply_len < size_of::<StorageReplyHeader>() as u32
            || reply_len as usize > MAX_IPC_PAYLOAD_BYTES
        {
            fail("storage reply length is out of bounds");
        }
        let header = unsafe {
            read_unaligned::<StorageReplyHeader>(core::slice::from_raw_parts(
                reply_ptr as *const u8,
                size_of::<StorageReplyHeader>(),
            ))
        }
        .unwrap_or_else(|| fail("storage reply header parse failed"));
        if header.version != ABI_RECORD_VERSION {
            fail("storage reply ABI version mismatch");
        }
        (header, reply_len)
    }

    fn request_ptr<T: Copy>(&mut self, value: &T) -> (u64, u32) {
        let pointer = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() as u64 };
        if size_of::<T>() > MAX_IPC_PAYLOAD_BYTES {
            fail("request record exceeds the IPC payload");
        }
        unsafe {
            core::ptr::write_unaligned(pointer as *mut T, *value);
        }
        (pointer, size_of::<T>() as u32)
    }

    fn reply_bytes(&self, len: u32) -> &'static [u8] {
        let pointer = unsafe { core::ptr::addr_of!(REPLY_BUFFER.0).cast::<u8>() };
        unsafe { core::slice::from_raw_parts(pointer, len as usize) }
    }

    fn path_request(&mut self, opcode: u32, volume: u32, path: &str) -> CreateRequest {
        let sequence = self.next_sequence();
        let mut request: CreateRequest = zeroed();
        request.header = StorageRequestHeader::new(opcode, sequence);
        request.volume_index = volume;
        let bytes = path.as_bytes();
        if bytes.is_empty() || bytes.len() > request.path.len() {
            fail("probe path is invalid");
        }
        request.path_len = bytes.len() as u32;
        request.path[..bytes.len()].copy_from_slice(bytes);
        request
    }

    fn volumes(&mut self) -> VolumesReply {
        let sequence = self.next_sequence();
        let request = VolumesRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUMES, sequence),
        };
        let (pointer, len) = self.request_ptr(&request);
        let (header, reply_len) = self.call(pointer, len);
        if header.status != STATUS_OK || header.sequence != sequence {
            fail("volume discovery failed");
        }
        if reply_len < size_of::<VolumesReply>() as u32 {
            fail("volume reply is short");
        }
        read_unaligned::<VolumesReply>(&self.reply_bytes(reply_len)[..size_of::<VolumesReply>()])
            .unwrap_or_else(|| fail("volume reply parse failed"))
    }

    fn fill_pattern(offset: usize, out: &mut [u8]) {
        for (index, byte) in out.iter_mut().enumerate() {
            *byte = ((offset + index) * 37 + 11) as u8;
        }
    }

    fn verify_pattern(offset: usize, data: &[u8], message: &'static str) {
        for (index, byte) in data.iter().enumerate() {
            let expected = ((offset + index) * 37 + 11) as u8;
            if *byte != expected {
                fail(message);
            }
        }
    }

    fn write_chunk(&mut self, handle: u64, offset: u64, data_len: usize) -> bool {
        let sequence = self.next_sequence();
        let pointer = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() as u64 };
        let request = unsafe { &mut *(pointer as *mut WriteFileRequest) };
        request.header = StorageRequestHeader::new(STORAGE_OP_WRITE, sequence);
        request.file_handle = handle;
        request.offset = offset;
        request.data_len = data_len as u32;
        request.reserved = 0;
        Self::fill_pattern(offset as usize, &mut request.data[..data_len]);
        let (header, reply_len) = self.call(pointer, size_of::<WriteFileRequest>() as u32);
        if header.status != STATUS_OK || header.sequence != sequence {
            return false;
        }
        if reply_len < size_of::<WriteFileReply>() as u32 {
            return false;
        }
        let reply = read_unaligned::<WriteFileReply>(
            &self.reply_bytes(reply_len)[..size_of::<WriteFileReply>()],
        )
        .unwrap_or_else(|| fail("write reply parse failed"));
        reply.written as usize == data_len
    }

    fn read_chunk(&mut self, handle: u64, offset: u64, max_len: u32) -> (i32, u32, [u8; 4096]) {
        let sequence = self.next_sequence();
        let request = ReadBigRequest {
            header: StorageRequestHeader::new(STORAGE_OP_READ_BIG, sequence),
            file_handle: handle,
            offset,
            max_len,
            reserved: 0,
        };
        let (pointer, len) = self.request_ptr(&request);
        let (header, reply_len) = self.call(pointer, len);
        if header.status != STATUS_OK {
            return (header.status, 0, [0; 4096]);
        }
        if header.sequence != sequence || reply_len < size_of::<ReadBigReply>() as u32 {
            fail("read reply is short or has wrong sequence");
        }
        let reply = read_unaligned::<ReadBigReply>(
            &self.reply_bytes(reply_len)[..size_of::<ReadBigReply>()],
        )
        .unwrap_or_else(|| fail("read reply parse failed"));
        (STATUS_OK, reply.data_len, reply.data)
    }

    fn open_write(
        &mut self,
        volume: u32,
        path: &str,
        create: u32,
        truncate: u32,
    ) -> (i32, u64, u64) {
        let sequence = self.next_sequence();
        let mut request: OpenWriteRequest = zeroed();
        request.header = StorageRequestHeader::new(STORAGE_OP_OPEN_WRITE, sequence);
        request.volume_index = volume;
        request.create = create;
        request.truncate = truncate;
        let bytes = path.as_bytes();
        request.path_len = bytes.len() as u32;
        request.path[..bytes.len()].copy_from_slice(bytes);
        let (pointer, len) = self.request_ptr(&request);
        let (header, reply_len) = self.call(pointer, len);
        if header.status != STATUS_OK {
            return (header.status, 0, 0);
        }
        if header.sequence != sequence || reply_len < size_of::<OpenWriteReply>() as u32 {
            fail("open-write reply is short");
        }
        let reply = read_unaligned::<OpenWriteReply>(
            &self.reply_bytes(reply_len)[..size_of::<OpenWriteReply>()],
        )
        .unwrap_or_else(|| fail("open-write reply parse failed"));
        (STATUS_OK, reply.file_handle, reply.size)
    }

    fn close(&mut self, handle: u64) -> i32 {
        let sequence = self.next_sequence();
        let request = CloseFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_CLOSE, sequence),
            file_handle: handle,
        };
        let (pointer, len) = self.request_ptr(&request);
        let (header, reply_len) = self.call(pointer, len);
        if header.status != STATUS_OK {
            return header.status;
        }
        if header.sequence != sequence || reply_len < size_of::<CloseFileReply>() as u32 {
            fail("close reply is short");
        }
        STATUS_OK
    }

    fn run(&mut self) {
        let volumes = self.volumes();
        log_text("[STORAGE-WRITE] volumes=");
        log_number(u64::from(volumes.count));
        log_text("\n");
        if volumes.count == 0 {
            fail("no volumes discovered");
        }

        let mut selected = None;
        for index in 0..volumes.count {
            let request = self.path_request(STORAGE_OP_MKDIR, index, "/system");
            let (pointer, len) = self.request_ptr(&request);
            let (header, reply_len) = self.call(pointer, len);
            if reply_len < size_of::<FileOpReply>() as u32 {
                fail("mkdir reply is short");
            }
            if header.status == STATUS_OK || header.status == STATUS_STATE {
                selected = Some(index);
                break;
            }
            if header.status == STATUS_NOT_SUPPORTED
                || header.status == STATUS_NOT_FOUND
                || header.status == STATUS_INVALID_ARGUMENT
            {
                continue;
            }
            log_text("[STORAGE-WRITE] skipping volume status=");
            log_number(header.status as u32 as u64);
            log_text("\n");
        }
        let volume = selected.unwrap_or_else(|| fail("no writable volume found"));
        self.volume = volume as usize;
        log_text("[STORAGE-WRITE] selected volume=");
        log_number(u64::from(volume));
        log_text("\n");

        let test_path = "/system/storage-write-test.bin";
        let renamed_path = "/system/storage-write-renamed.bin";
        let (status, handle, size) = self.open_write(volume, test_path, 1, 1);
        if status != STATUS_OK {
            fail("open-write create failed");
        }
        if size != 0 {
            fail("new file size is not zero");
        }
        let first_len = 4096usize;
        let second_len = 1904usize;
        if !self.write_chunk(handle, 0, first_len) {
            fail("first 4 KiB write failed");
        }
        if !self.write_chunk(handle, first_len as u64, second_len) {
            fail("second bounded write failed");
        }
        if self.close(handle) != STATUS_OK {
            fail("close after write failed");
        }

        // Reopen through the legacy read-only open path and verify persistence
        // and both 4 KiB read records.
        let sequence = self.next_sequence();
        let open_req = CreateRequest {
            header: StorageRequestHeader::new(STORAGE_OP_OPEN, sequence),
            volume_index: volume,
            path_len: test_path.len() as u32,
            path: {
                let mut path = [0u8; 128];
                path[..test_path.len()].copy_from_slice(test_path.as_bytes());
                path
            },
        };
        let (pointer, len) = self.request_ptr(&open_req);
        let (header, reply_len) = self.call(pointer, len);
        if header.status != STATUS_OK || header.sequence != sequence {
            fail("legacy reopen failed");
        }
        let open_reply = read_unaligned::<nova_syscall::storage::OpenFileReply>(
            &self.reply_bytes(reply_len)[..size_of::<nova_syscall::storage::OpenFileReply>()],
        )
        .unwrap_or_else(|| fail("open reply parse failed"));
        if open_reply.size != 6000 {
            fail("reopened file size is not 6000");
        }
        let read_handle = open_reply.file_handle;
        let (status, first_count, first_data) = self.read_chunk(read_handle, 0, 4096);
        if status != STATUS_OK || first_count as usize != first_len {
            fail("first 4 KiB read failed");
        }
        Self::verify_pattern(0, &first_data[..first_len], "first chunk content mismatch");
        let (status, second_count, second_data) =
            self.read_chunk(read_handle, first_len as u64, 4096);
        if status != STATUS_OK || second_count as usize != second_len {
            fail("second read failed");
        }
        Self::verify_pattern(
            first_len,
            &second_data[..second_len],
            "second chunk content mismatch",
        );
        if self.close(read_handle) != STATUS_OK {
            fail("close after readback failed");
        }

        // RENAME, STAT, TRUNCATE and REMOVE.
        let sequence = self.next_sequence();
        let mut rename: RenameRequest = zeroed();
        rename.header = StorageRequestHeader::new(STORAGE_OP_RENAME, sequence);
        rename.volume_index = volume;
        rename.old_len = test_path.len() as u32;
        rename.new_len = renamed_path.len() as u32;
        rename.old_path[..test_path.len()].copy_from_slice(test_path.as_bytes());
        rename.new_path[..renamed_path.len()].copy_from_slice(renamed_path.as_bytes());
        let (pointer, len) = self.request_ptr(&rename);
        let (header, _) = self.call(pointer, len);
        if header.status != STATUS_OK {
            fail("rename failed");
        }

        let sequence = self.next_sequence();
        let mut stat: StatRequest = zeroed();
        stat.header = StorageRequestHeader::new(STORAGE_OP_STAT, sequence);
        stat.volume_index = volume;
        stat.path_len = renamed_path.len() as u32;
        stat.path[..renamed_path.len()].copy_from_slice(renamed_path.as_bytes());
        let (pointer, len) = self.request_ptr(&stat);
        let (header, reply_len) = self.call(pointer, len);
        if header.status != STATUS_OK || reply_len < size_of::<StatReply>() as u32 {
            fail("stat renamed file failed");
        }
        let stat_reply =
            read_unaligned::<StatReply>(&self.reply_bytes(reply_len)[..size_of::<StatReply>()])
                .unwrap_or_else(|| fail("stat reply parse failed"));
        if stat_reply.is_dir != 0 || stat_reply.size != 6000 {
            fail("renamed file stat mismatch");
        }

        let (status, handle, _) = self.open_write(volume, renamed_path, 0, 0);
        if status != STATUS_OK || handle == 0 {
            fail("reopen renamed file for truncate failed");
        }
        let sequence = self.next_sequence();
        let truncate = TruncateFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_TRUNCATE, sequence),
            file_handle: handle,
            size: 1024,
        };
        let (pointer, len) = self.request_ptr(&truncate);
        let (header, reply_len) = self.call(pointer, len);
        if header.status != STATUS_OK || reply_len < size_of::<TruncateFileReply>() as u32 {
            fail("truncate failed");
        }
        let trunc = read_unaligned::<TruncateFileReply>(
            &self.reply_bytes(reply_len)[..size_of::<TruncateFileReply>()],
        )
        .unwrap_or_else(|| fail("truncate reply parse failed"));
        if trunc.size != 1024 {
            fail("truncate size mismatch");
        }
        let (status, count, data) = self.read_chunk(handle, 0, 4096);
        if status != STATUS_OK || count != 1024 {
            fail("read after truncate failed");
        }
        Self::verify_pattern(0, &data[..1024], "truncated prefix content mismatch");
        if self.close(handle) != STATUS_OK {
            fail("close after truncate failed");
        }

        let sequence = self.next_sequence();
        let mut remove: RemoveRequest = zeroed();
        remove.header = StorageRequestHeader::new(STORAGE_OP_REMOVE, sequence);
        remove.volume_index = volume;
        remove.path_len = renamed_path.len() as u32;
        remove.recurse = 0;
        remove.path[..renamed_path.len()].copy_from_slice(renamed_path.as_bytes());
        let (pointer, len) = self.request_ptr(&remove);
        let (header, _) = self.call(pointer, len);
        if header.status != STATUS_OK {
            fail("remove failed");
        }

        let sequence = self.next_sequence();
        let mut stat_missing = stat;
        stat_missing.header = StorageRequestHeader::new(STORAGE_OP_STAT, sequence);
        stat_missing.path_len = renamed_path.len() as u32;
        stat_missing.path = [0; 128];
        stat_missing.path[..renamed_path.len()].copy_from_slice(renamed_path.as_bytes());
        let (pointer, len) = self.request_ptr(&stat_missing);
        let (header, _) = self.call(pointer, len);
        if header.status != STATUS_NOT_FOUND {
            fail("removed file still resolves");
        }

        let sequence = self.next_sequence();
        let flush = FlushRequest {
            header: StorageRequestHeader::new(STORAGE_OP_FLUSH, sequence),
        };
        let (pointer, len) = self.request_ptr(&flush);
        let (header, reply_len) = self.call(pointer, len);
        if header.status != STATUS_OK || reply_len < size_of::<FileOpReply>() as u32 {
            fail("flush failed");
        }

        // Best-effort cleanup of the empty directory; failure here does not
        // invalidate the successful file operations already verified.
        let sequence = self.next_sequence();
        let mut remove_dir: RemoveRequest = zeroed();
        remove_dir.header = StorageRequestHeader::new(STORAGE_OP_REMOVE, sequence);
        remove_dir.volume_index = volume;
        remove_dir.path_len = 7;
        remove_dir.recurse = 0;
        remove_dir.path[..7].copy_from_slice(b"/system");
        let (pointer, len) = self.request_ptr(&remove_dir);
        let (header, reply_len) = self.call(pointer, len);
        let _ = (header, reply_len);

        log_text("[STORAGE-WRITE] PASS volume=");
        log_number(u64::from(volume));
        log_text(" bytes=6000 chunks=2 operations=11\n");
        log_text("[STORAGE-WRITE] storage write probe passed.\n");
    }
}

#[unsafe(no_mangle)]
#[allow(unreachable_code)]
pub extern "C" fn _start() -> ! {
    log_text("[STORAGE-WRITE] start\n");
    let mut probe = Probe::new();
    probe.run();
    exit_process(0)
}
