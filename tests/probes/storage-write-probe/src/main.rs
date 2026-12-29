//! Ring-3 writable storage diagnostic probe.
//!
//! The probe holds one storage-service endpoint handle at slot 1 and never
//! holds a block-device capability. It has two fixture modes selected by the
//! partition label:
//!
//! * `NOVA-WRITE-*`: normal mode. Streams 36,000 bytes to FAT32 and NovaFS in
//!   4 KiB chunks, verifies readback, appends while a handle is open, proves
//!   busy refusal, per-volume and global flush, forced unmount after writes,
//!   stale-handle invalidation, invalid-path/ABI negatives and tombstone
//!   enumeration. A second boot verifies persistence and prints the volume IDs
//!   for stability comparison by the harness.
//! * `NOVA-FAULT-*`: fault mode (run with blkdebug failing flushes). Proves a
//!   failed mutation leaves the mount dirty, failed per-volume flushes, global
//!   flush continuation, and refused forced unmounts keep both mounts and
//!   handles intact.
//!
//! On the normal first boot (diagnostic `storage-write-test` image only) the
//! probe also starts the real accounts service through its test-only
//! `ServiceControl` handle and exercises the actual accounts request handlers:
//! System-only owner creation, System sign-in refusal, sign-in, list, lock,
//! unlock and sign-out with caller denials and kernel-principal checks.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::size_of;
use core::panic::PanicInfo;

use nova_syscall::storage::{
    CloseDirReply, CloseDirRequest, CloseFileReply, CloseFileRequest, CreateRequest, FileOpReply,
    FlushRequest, FlushVolumeRequest, ListDirReply, ListDirRequest, ListDirV2Reply,
    ListDirV2Request, MountGrantRequest, OpenDirReply, OpenDirRequest, OpenFileReply,
    OpenFileRequest, OpenWriteReply, OpenWriteRequest, PartitionEnumEntry, PartitionEnumerateReply,
    PartitionEnumerateRequest, ReadBigReply, ReadBigRequest, RemoveRequest,
    STORAGE_GRANT_ACTION_REVOKE, STORAGE_GRANT_ACTION_SET, STORAGE_MOUNT_READ_ONLY,
    STORAGE_MOUNT_READ_WRITE, STORAGE_OP_CLOSE, STORAGE_OP_CLOSE_DIR, STORAGE_OP_CREATE,
    STORAGE_OP_FLUSH, STORAGE_OP_FLUSH_VOLUME, STORAGE_OP_LIST_DIR, STORAGE_OP_LIST_DIR_V2,
    STORAGE_OP_MKDIR, STORAGE_OP_MOUNT_GRANT, STORAGE_OP_OPEN, STORAGE_OP_OPEN_DIR,
    STORAGE_OP_OPEN_WRITE, STORAGE_OP_PARTITION_ENUMERATE, STORAGE_OP_READ_BIG, STORAGE_OP_REMOVE,
    STORAGE_OP_STAT, STORAGE_OP_STORAGE_STATS, STORAGE_OP_UNMOUNT, STORAGE_OP_VOLUME_ENUMERATE,
    STORAGE_OP_VOLUME_RECORD, STORAGE_OP_VOLUMES, STORAGE_OP_WRITE, STORAGE_PARTITION_DISCOVERED,
    STORAGE_PARTITION_FORMAT_DISABLED, STORAGE_PARTITION_FORMAT_RECOGNIZED,
    STORAGE_PARTITION_FORMAT_SUPPORTED, STORAGE_PARTITION_METADATA_VALIDATED,
    STORAGE_PARTITION_MOUNT_FAILED, STORAGE_PARTITION_MOUNT_PERMITTED,
    STORAGE_PARTITION_MOUNT_REFUSED, STORAGE_PARTITION_MOUNTED_RW,
    STORAGE_PARTITION_SIGNATURE_DETECTED, STORAGE_PARTITION_TABLE_VALIDATED,
    STORAGE_UNMOUNT_FLAG_FORCE, STORAGE_VOLUME_INDEX_NONE, StatReply, StatRequest,
    StorageReplyHeader, StorageRequestHeader, StorageStatsReply, StorageStatsRequest,
    UnmountRequest, VolumeEnumEntry, VolumeEnumerateReply, VolumeEnumerateRequest,
    VolumeRecordReply, VolumeRecordRequest, VolumesReply, VolumesRequest, WriteFileReply,
    WriteFileRequest,
};
use nova_syscall::{
    ABI_RECORD_VERSION, CallerIdentity, EndpointCreateRequest, EndpointCreateResponse,
    HandleCloseRequest, HandleCloseResponse, HandleInfoRequest, HandleInfoResponse, HandleTransfer,
    IdentityBindRequest, IdentityBindResponse, IdentityInfoRequest, IdentityInfoResponse,
    IdentityVerifyRequest, IdentityVerifyResponse, IpcCallRequest, IpcCallResponse,
    IpcReceiveIdentityResponse, IpcReceiveRequest, IpcReplyRequest, IpcReplyResponse,
    IpcSendRequest, IpcSendResponse,
    MAX_IPC_PAYLOAD_BYTES, MAX_TRANSFER_HANDLES, OBJECT_TYPE_ENDPOINT,
    PRINCIPAL_KIND_SYSTEM, PRINCIPAL_KIND_UNAUTHENTICATED, PRINCIPAL_KIND_USER,
    PRINCIPAL_ROLE_ADMINISTRATOR, PRINCIPAL_ROLE_NONE, PRINCIPAL_ROLE_SERVICE,
    PRINCIPAL_ROLE_STANDARD, RIGHT_CALL, RIGHT_RECEIVE, RIGHT_SEND, RecordHeader,
    SERVICE_ID_ACCOUNTS, STATUS_BUSY, STATUS_INVALID_ARGUMENT, STATUS_IO, STATUS_NAME_TOO_LONG,
    STATUS_NO_DEVICE, STATUS_NOT_FOUND, STATUS_OK, STATUS_PERMISSION,
    STATUS_STALE_CONTINUATION, STATUS_STALE_HANDLE, STATUS_STALE_IDENTITY, STATUS_TIMEOUT,
    SYS_ENDPOINT_CREATE, SYS_EXIT, SYS_HANDLE_CLOSE, SYS_HANDLE_INFO, SYS_IDENTITY_BIND,
    SYS_IDENTITY_INFO, SYS_IDENTITY_VERIFY, SYS_IPC_CALL, SYS_IPC_RECEIVE_IDENTITY,
    SYS_IPC_REPLY, SYS_IPC_SEND, SYS_SERVICE_START, SYS_WAIT, SYS_WRITE, SYS_YIELD,
    ServiceStartRequest, ServiceStartResponse,
    is_error,
};

const ENDPOINT_HANDLE: u64 = 0x0001_0001;
const IDENTITY_AUTHORITY_HANDLE: u64 = 0x0001_0002;
const FAT32_CODE: u32 = 3;
const NOVAFS_CODE: u32 = 4;
const MODE_READ_WRITE: u32 = 2;
const REFUSAL_UNMOUNTED: u32 = 13;
const EXFAT_CODE: u32 = 5;
const REFUSAL_DAMAGED: u32 = 8;
const REFUSAL_UNSUPPORTED_FORMAT: u32 = 9;
const REFUSAL_UNRECOGNIZED: u32 = 10;
const REFUSAL_MOUNT_FAILED: u32 = 14;
const STREAM_BYTES: usize = 36_000;
const APPEND_BYTES: usize = 512;
const PERSISTED_BYTES: usize = STREAM_BYTES + APPEND_BYTES;
const CONTROL_HANDLE: u64 = 0x0001_0003;
/// Test-only service identifier served only by the `storage-write-test` kernel.
const IPC_QUEUE_TEST_SERVICE_ID: u32 = 0xF001;
const PAYLOAD_MAGIC: u32 = 0x5149_5043;
const ACCOUNT_MAGIC: u32 = 0x4143_4354;
const ACCOUNT_VERSION: u32 = 1;
const ACCOUNT_OP_STATUS: u32 = 1;
const ACCOUNT_OP_CREATE_OWNER: u32 = 2;
const ACCOUNT_OP_SIGN_IN: u32 = 3;
const ACCOUNT_OP_LIST: u32 = 4;
const ACCOUNT_OP_LOCK: u32 = 6;
const ACCOUNT_OP_UNLOCK: u32 = 7;
const ACCOUNT_OP_SIGN_OUT: u32 = 8;
const ACCOUNT_MAX_TEXT: usize = 448;
const OWNER_USERNAME: &[u8] = b"owner";
const OWNER_PASSWORD: &[u8] = b"cobalt lantern harbor 47";

#[repr(C)]
#[derive(Clone, Copy)]
struct AccountRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    field_a: [u8; 32],
    field_a_len: u32,
    field_b: [u8; 256],
    field_b_len: u32,
    field_c: [u8; 64],
    field_c_len: u32,
    account_id: u32,
    role: u32,
    flags: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AccountReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    value: u32,
    role: u32,
    account_id: u32,
    text: [u8; ACCOUNT_MAX_TEXT],
    text_len: u32,
    reserved: u32,
}

fn account_reply_text(reply: &AccountReply) -> &str {
    let len = (reply.text_len as usize).min(ACCOUNT_MAX_TEXT);
    core::str::from_utf8(&reply.text[..len]).unwrap_or("")
}

/// Payload exchanged with the queued-IPC regression helper.
#[repr(C)]
#[derive(Clone, Copy)]
struct QueuePayload {
    magic: u32,
    kind: u32,
    sender_instance: u64,
    sender_generation: u64,
}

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

fn log_status(name: &str, value: i32) {
    log_text("[STORAGE-WRITE] ");
    log_text(name);
    log_text("=");
    log_number(value as u32 as u64);
    log_text("\n");
}

fn log_hex16(bytes: &[u8; 16]) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; 32];
    for (index, byte) in bytes.iter().enumerate() {
        out[index * 2] = DIGITS[(byte >> 4) as usize];
        out[index * 2 + 1] = DIGITS[(byte & 0x0f) as usize];
    }
    write_bytes(&out);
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
    accounts_endpoint: u64,
    owner_account: u32,
}

impl Probe {
    const fn new() -> Self {
        Self {
            sequence: 1,
            accounts_endpoint: 0,
            owner_account: 0,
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

    fn start_accounts_service(&mut self) {
        let request = ServiceStartRequest {
            header: RecordHeader::new(size_of::<ServiceStartRequest>() as u32),
            service_id: SERVICE_ID_ACCOUNTS,
            flags: 0,
            control_handle: CONTROL_HANDLE,
            arg_handle: ENDPOINT_HANDLE,
            reserved: 0,
        };
        let mut response: ServiceStartResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_SERVICE_START,
                (&request as *const ServiceStartRequest) as u64,
                size_of::<ServiceStartRequest>() as u64,
                (&mut response as *mut ServiceStartResponse) as u64,
                size_of::<ServiceStartResponse>() as u64,
            )
        };
        if is_error(result)
            || response.header.version != ABI_RECORD_VERSION
            || response.header.status != STATUS_OK
            || response.pid == 0
            || response.endpoint_handle == 0
        {
            log_status("accounts service start status", response.header.status);
            fail("accounts service start failed");
        }
        self.accounts_endpoint = response.endpoint_handle;
    }

    fn accounts_call(&mut self, opcode: u32, field_a: &[u8], field_b: &[u8]) -> AccountReply {
        if self.accounts_endpoint == 0 || field_a.len() > 32 || field_b.len() > 256 {
            fail("accounts request bounds invalid");
        }
        let mut request: AccountRequest = zeroed();
        request.magic = ACCOUNT_MAGIC;
        request.version = ACCOUNT_VERSION;
        request.opcode = opcode;
        request.sequence = self.next_sequence();
        request.field_a[..field_a.len()].copy_from_slice(field_a);
        request.field_a_len = field_a.len() as u32;
        request.field_b[..field_b.len()].copy_from_slice(field_b);
        request.field_b_len = field_b.len() as u32;
        let request_ptr = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() as u64 };
        unsafe {
            core::ptr::write_unaligned(request_ptr as *mut AccountRequest, request);
        }
        let reply_ptr = unsafe { core::ptr::addr_of_mut!(REPLY_BUFFER.0).cast::<u8>() as u64 };
        let call = IpcCallRequest {
            header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
            flags: 0,
            handle_count: 0,
            endpoint_handle: self.accounts_endpoint,
            payload_ptr: request_ptr,
            payload_len: size_of::<AccountRequest>() as u32,
            reserved: 0,
            timeout_ticks: 30_000,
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
                (&call as *const IpcCallRequest) as u64,
                size_of::<IpcCallRequest>() as u64,
                (&mut response as *mut IpcCallResponse) as u64,
                size_of::<IpcCallResponse>() as u64,
            )
        };
        if is_error(result) {
            fail("accounts IPC call syscall failed");
        }
        if response.header.version != ABI_RECORD_VERSION || response.header.status != STATUS_OK {
            log_status("accounts IPC transport status", response.header.status);
            fail("accounts IPC call transport failed");
        }
        if response.reply_len != size_of::<AccountReply>() as u32 {
            log_status("accounts reply length", response.reply_len as i32);
            fail("accounts reply length mismatch");
        }
        let reply = read_unaligned::<AccountReply>(unsafe {
            core::slice::from_raw_parts(reply_ptr as *const u8, size_of::<AccountReply>())
        })
        .unwrap_or_else(|| fail("accounts reply parse failed"));
        if reply.magic != ACCOUNT_MAGIC
            || reply.version != ACCOUNT_VERSION
            || reply.opcode != opcode
            || reply.sequence != request.sequence
            || reply.reserved != 0
            || reply.text_len as usize > ACCOUNT_MAX_TEXT
        {
            fail("accounts reply header invalid");
        }
        reply
    }

    fn accounts_expect(reply: AccountReply, expected: i32, negatives: &mut u32) {
        if reply.status != expected {
            log_status("accounts status", reply.status);
            fail("accounts authorization status mismatch");
        }
        *negatives += 1;
    }

    fn accounts_bootstrap(&mut self) {
        self.start_accounts_service();
        let mut negatives = 0u32;
        let status = self.accounts_call(ACCOUNT_OP_STATUS, b"", b"");
        if status.status != STATUS_OK {
            log_status("accounts initial status", status.status);
            fail("accounts service did not report ready");
        }
        if status.value & 0x0e != 0x0e || status.value & 1 != 0 {
            log_status("accounts ready flags", status.value as i32);
            fail("accounts service was not ready for owner creation");
        }
        // A System caller cannot sign in and bind a user session.
        let reply = self.accounts_call(ACCOUNT_OP_SIGN_IN, OWNER_USERNAME, OWNER_PASSWORD);
        Self::accounts_expect(reply, STATUS_PERMISSION, &mut negatives);
        // Password policy rejects a weak password before hashing.
        let reply = self.accounts_call(ACCOUNT_OP_CREATE_OWNER, OWNER_USERNAME, b"short");
        Self::accounts_expect(reply, STATUS_PERMISSION, &mut negatives);
        let reply = self.accounts_call(ACCOUNT_OP_CREATE_OWNER, OWNER_USERNAME, OWNER_PASSWORD);
        if reply.status != STATUS_OK || reply.role != 1 || reply.account_id == 0 {
            log_status("accounts owner create status", reply.status);
            fail("accounts owner creation failed");
        }
        self.owner_account = reply.account_id;
        let status = self.accounts_call(ACCOUNT_OP_STATUS, b"", b"");
        if status.status != STATUS_OK || status.value & 1 == 0 {
            fail("accounts owner flag missing after creation");
        }
        log_text("[STORAGE-WRITE] accounts bootstrap=pass negatives=");
        log_number(u64::from(negatives));
        log_text("\n");
    }

    fn accounts_runtime_tests(&mut self) {
        let mut negatives = 0u32;
        let owner = self.owner_account;
        if owner == 0 {
            fail("accounts owner bootstrap missing");
        }
        // The bound administrator is not System and cannot create owners.
        let reply = self.accounts_call(ACCOUNT_OP_CREATE_OWNER, b"second", OWNER_PASSWORD);
        Self::accounts_expect(reply, STATUS_PERMISSION, &mut negatives);
        let reply = self.accounts_call(ACCOUNT_OP_SIGN_IN, OWNER_USERNAME, b"wrong password value");
        Self::accounts_expect(reply, STATUS_PERMISSION, &mut negatives);
        let reply = self.accounts_call(ACCOUNT_OP_SIGN_IN, OWNER_USERNAME, OWNER_PASSWORD);
        if reply.status != STATUS_OK || reply.role != 1 || reply.account_id != owner {
            log_status("accounts sign-in status", reply.status);
            fail("accounts sign-in failed");
        }
        let first = self.identity_info();
        if first.principal_kind != PRINCIPAL_KIND_USER
            || first.role != PRINCIPAL_ROLE_ADMINISTRATOR
            || first.account_id != owner
            || first.uid != owner
            || first.gid != owner
            || first.session_generation == 0
        {
            fail("accounts sign-in did not bind the kernel user principal");
        }
        let first_generation = first.session_generation;
        let reply = self.accounts_call(ACCOUNT_OP_LIST, b"", b"");
        if reply.status != STATUS_OK
            || reply.value != 1
            || !account_reply_text(&reply).contains("owner")
        {
            log_status("accounts list status", reply.status);
            fail("accounts list for the bound user failed");
        }
        let reply = self.accounts_call(ACCOUNT_OP_LOCK, b"", b"");
        if reply.status != STATUS_OK {
            log_status("accounts lock status", reply.status);
            fail("accounts lock failed");
        }
        let locked = self.identity_info();
        if locked.principal_kind != PRINCIPAL_KIND_UNAUTHENTICATED
            || locked.sender_pid != first.sender_pid
            || locked.sender_instance != first.sender_instance
        {
            fail("accounts lock did not revoke the kernel principal");
        }
        let reply = self.accounts_call(ACCOUNT_OP_LIST, b"", b"");
        Self::accounts_expect(reply, STATUS_PERMISSION, &mut negatives);
        let reply = self.accounts_call(ACCOUNT_OP_UNLOCK, OWNER_USERNAME, b"wrong password value");
        Self::accounts_expect(reply, STATUS_PERMISSION, &mut negatives);
        let reply = self.accounts_call(ACCOUNT_OP_UNLOCK, OWNER_USERNAME, OWNER_PASSWORD);
        if reply.status != STATUS_OK || reply.account_id != owner {
            log_status("accounts unlock status", reply.status);
            fail("accounts unlock failed");
        }
        let unlocked = self.identity_info();
        if unlocked.principal_kind != PRINCIPAL_KIND_USER
            || unlocked.role != PRINCIPAL_ROLE_ADMINISTRATOR
            || unlocked.account_id != owner
            || unlocked.session_generation <= first_generation
            || unlocked.sender_instance != first.sender_instance
        {
            fail("accounts unlock did not rebind with a fresh session generation");
        }
        let reply = self.accounts_call(ACCOUNT_OP_LIST, b"", b"");
        if reply.status != STATUS_OK || reply.value != 1 {
            fail("accounts list after unlock failed");
        }
        let reply = self.accounts_call(ACCOUNT_OP_SIGN_OUT, b"", b"");
        if reply.status != STATUS_OK {
            log_status("accounts sign-out status", reply.status);
            fail("accounts sign-out failed");
        }
        let out = self.identity_info();
        if out.principal_kind != PRINCIPAL_KIND_UNAUTHENTICATED
            || out.sender_instance != first.sender_instance
        {
            fail("accounts sign-out did not revoke the kernel principal");
        }
        let reply = self.accounts_call(ACCOUNT_OP_LIST, b"", b"");
        Self::accounts_expect(reply, STATUS_PERMISSION, &mut negatives);
        let reply = self.accounts_call(ACCOUNT_OP_SIGN_OUT, b"", b"");
        Self::accounts_expect(reply, STATUS_PERMISSION, &mut negatives);
        log_text(
            "[STORAGE-WRITE] accounts runtime auth=pass owner=created lock=pass unlock=pass signout=pass negatives=",
        );
        log_number(u64::from(negatives));
        log_text("\n");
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
            log_status("transport status", response.header.status);
            log_status("transport version", response.header.version as i32);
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

    fn call_record<T: Copy>(&mut self, value: &T) -> (StorageReplyHeader, u32) {
        let pointer = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() as u64 };
        if size_of::<T>() > MAX_IPC_PAYLOAD_BYTES {
            fail("request record exceeds the IPC payload");
        }
        unsafe {
            core::ptr::write_unaligned(pointer as *mut T, *value);
        }
        self.call(pointer, size_of::<T>() as u32)
    }

    fn received_bytes(&self, len: u32) -> &'static [u8] {
        let pointer = unsafe { core::ptr::addr_of!(REQUEST_BUFFER.0).cast::<u8>() };
        unsafe { core::slice::from_raw_parts(pointer, len as usize) }
    }

    fn reply_bytes(&self, len: u32) -> &'static [u8] {
        let pointer = unsafe { core::ptr::addr_of!(REPLY_BUFFER.0).cast::<u8>() };
        unsafe { core::slice::from_raw_parts(pointer, len as usize) }
    }

    fn parse_ok<T: Copy>(
        &self,
        header: StorageReplyHeader,
        reply_len: u32,
        tag: &'static str,
    ) -> T {
        if header.status != STATUS_OK {
            log_status(tag, header.status);
            fail("storage operation failed");
        }
        if reply_len < size_of::<T>() as u32 {
            fail("storage reply record is short");
        }
        read_unaligned::<T>(&self.reply_bytes(reply_len)[..size_of::<T>()])
            .unwrap_or_else(|| fail("storage reply record parse failed"))
    }

    fn volumes(&mut self) -> VolumesReply {
        let sequence = self.next_sequence();
        let request = VolumesRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUMES, sequence),
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("volumes reply sequence mismatch");
        }
        self.parse_ok(header, reply_len, "volumes")
    }

    fn volume_record(&mut self, volume: u32) -> (i32, VolumeRecordReply) {
        let sequence = self.next_sequence();
        let request = VolumeRecordRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUME_RECORD, sequence),
            volume_index: volume,
            reserved: 0,
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("volume record reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return (header.status, zeroed());
        }
        if reply_len < size_of::<VolumeRecordReply>() as u32 {
            fail("volume record reply is short");
        }
        (
            STATUS_OK,
            read_unaligned::<VolumeRecordReply>(
                &self.reply_bytes(reply_len)[..size_of::<VolumeRecordReply>()],
            )
            .unwrap_or_else(|| fail("volume record reply parse failed")),
        )
    }

    fn volume_enumerate(&mut self) -> (i32, VolumeEnumerateReply) {
        let sequence = self.next_sequence();
        let request = VolumeEnumerateRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUME_ENUMERATE, sequence),
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("volume enumerate reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return (header.status, zeroed());
        }
        if reply_len < size_of::<VolumeEnumerateReply>() as u32 {
            fail("volume enumerate reply is short");
        }
        (
            STATUS_OK,
            read_unaligned::<VolumeEnumerateReply>(
                &self.reply_bytes(reply_len)[..size_of::<VolumeEnumerateReply>()],
            )
            .unwrap_or_else(|| fail("volume enumerate reply parse failed")),
        )
    }

    fn identity_info(&mut self) -> CallerIdentity {
        let request = IdentityInfoRequest {
            header: RecordHeader::new(size_of::<IdentityInfoRequest>() as u32),
        };
        let mut response: IdentityInfoResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_IDENTITY_INFO,
                (&request as *const IdentityInfoRequest) as u64,
                size_of::<IdentityInfoRequest>() as u64,
                (&mut response as *mut IdentityInfoResponse) as u64,
                size_of::<IdentityInfoResponse>() as u64,
            )
        };
        if is_error(result) || response.header.version != ABI_RECORD_VERSION {
            fail("identity info syscall failed");
        }
        if response.header.status != STATUS_OK || response.identity.validate().is_err() {
            log_status("identity info status", response.header.status);
            fail("identity info response invalid");
        }
        response.identity
    }

    fn close_authority_handle(&mut self) -> i32 {
        let request = HandleCloseRequest {
            header: RecordHeader::new(size_of::<HandleCloseRequest>() as u32),
            handle: IDENTITY_AUTHORITY_HANDLE,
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
        if is_error(result) || response.header.version != ABI_RECORD_VERSION {
            fail("handle close syscall failed");
        }
        response.header.status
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
        if is_error(result)
            || response.header.version != ABI_RECORD_VERSION
            || response.header.status != STATUS_OK
            || response.endpoint_handle == 0
        {
            log_status("endpoint create status", response.header.status);
            fail("endpoint create failed");
        }
        response.endpoint_handle
    }

    fn close_raw_handle(&mut self, handle: u64) -> i32 {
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
        if is_error(result) || response.header.version != ABI_RECORD_VERSION {
            fail("raw handle close syscall failed");
        }
        response.header.status
    }

    fn handle_info_raw(&mut self, handle: u64) -> (i32, HandleInfoResponse) {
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
        if is_error(result) || response.header.version != ABI_RECORD_VERSION {
            fail("handle info syscall failed");
        }
        (response.header.status, response)
    }

    /// Sends an empty one-way probe message with a short timeout. Returns the
    /// kernel status: `STATUS_BUSY` proves another sender (the helper's call)
    /// is already queued on the endpoint; `STATUS_TIMEOUT` means this probe
    /// held the pending-sender slot until the timeout removed it again.
    fn probe_send_status(&mut self, endpoint: u64, timeout_ticks: u64) -> i32 {
        let request = IpcSendRequest {
            header: RecordHeader::new(size_of::<IpcSendRequest>() as u32),
            flags: 0,
            handle_count: 0,
            endpoint_handle: endpoint,
            payload_ptr: 0,
            payload_len: 0,
            reserved: 0,
            timeout_ticks,
            transfers: [HandleTransfer {
                handle: 0,
                rights: 0,
                reserved: 0,
            }; MAX_TRANSFER_HANDLES],
        };
        let mut response: IpcSendResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_IPC_SEND,
                (&request as *const IpcSendRequest) as u64,
                size_of::<IpcSendRequest>() as u64,
                (&mut response as *mut IpcSendResponse) as u64,
                size_of::<IpcSendResponse>() as u64,
            )
        };
        if is_error(result) || response.header.version != ABI_RECORD_VERSION {
            fail("probe send syscall failed");
        }
        response.header.status
    }

    /// Issues one synchronous call with an empty payload and reply. Returns
    /// the kernel status: `STATUS_BUSY` proves another sender (the helper's
    /// call) already occupies the endpoint's single pending-sender slot;
    /// `STATUS_TIMEOUT` proves the slot was free, this call claimed it, and
    /// its one-tick deadline removed it again.
    fn probe_call_status(&mut self, endpoint: u64, timeout_ticks: u64) -> i32 {
        let request = IpcCallRequest {
            header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
            flags: 0,
            handle_count: 0,
            endpoint_handle: endpoint,
            payload_ptr: 0,
            payload_len: 0,
            reserved: 0,
            timeout_ticks,
            transfers: [HandleTransfer {
                handle: 0,
                rights: 0,
                reserved: 0,
            }; MAX_TRANSFER_HANDLES],
            reply_ptr: 0,
            reply_capacity: 0,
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
        if is_error(result) || response.header.version != ABI_RECORD_VERSION {
            fail("probe call syscall failed");
        }
        response.header.status
    }

    fn receive_identity(&mut self, endpoint: u64, timeout_ticks: u64) -> IpcReceiveIdentityResponse {
        let payload_ptr = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() as u64 };
        let request = IpcReceiveRequest {
            header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
            flags: 0,
            reserved: 0,
            endpoint_handle: endpoint,
            payload_ptr,
            payload_len: MAX_IPC_PAYLOAD_BYTES as u32,
            reserved2: 0,
            timeout_ticks,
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
            fail("receive identity syscall failed");
        }
        response
    }

    fn reply_empty(&mut self, reply_handle: u64) -> i32 {
        let request = IpcReplyRequest {
            header: RecordHeader::new(size_of::<IpcReplyRequest>() as u32),
            flags: 0,
            reserved: 0,
            reply_handle,
            payload_ptr: 0,
            payload_len: 0,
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
        if is_error(result) || response.header.version != ABI_RECORD_VERSION {
            fail("reply syscall failed");
        }
        response.header.status
    }

    /// Regression for I-1: a sender that has queued a call is revoked before
    /// the receiver takes the message. The delivered identity must be the
    /// sender's current (lowered) principal, not the send-time snapshot, and
    /// the queued handle transfer must be revalidated against the live table.
    fn queued_ipc_revocation_test(&mut self) {
        let queue_endpoint = self.create_endpoint();
        let request = ServiceStartRequest {
            header: RecordHeader::new(size_of::<ServiceStartRequest>() as u32),
            service_id: IPC_QUEUE_TEST_SERVICE_ID,
            flags: 0,
            control_handle: CONTROL_HANDLE,
            arg_handle: queue_endpoint,
            reserved: 0,
        };
        let mut start_response: ServiceStartResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_SERVICE_START,
                (&request as *const ServiceStartRequest) as u64,
                size_of::<ServiceStartRequest>() as u64,
                (&mut start_response as *mut ServiceStartResponse) as u64,
                size_of::<ServiceStartResponse>() as u64,
            )
        };
        if is_error(result)
            || start_response.header.version != ABI_RECORD_VERSION
            || start_response.header.status != STATUS_OK
            || start_response.pid == 0
            || start_response.endpoint_handle != 0
        {
            log_status("queued ipc helper start status", start_response.header.status);
            fail("queued ipc helper start failed");
        }
        let helper_pid = start_response.pid;

        // The helper binds itself as a standard user before its bootstrap
        // message, so this delivery still reports the bound user principal.
        let first = self.receive_identity(queue_endpoint, 3000);
        if first.response.header.version != ABI_RECORD_VERSION
            || first.response.header.status != STATUS_OK
            || first.response.sender_pid != helper_pid
            || first.response.reply_handle != 0
            || first.response.handle_count != 0
            || first.response.payload_len as usize != size_of::<QueuePayload>()
        {
            log_status("queued ipc bootstrap status", first.response.header.status);
            fail("queued ipc bootstrap receive invalid");
        }
        let bootstrap = read_unaligned::<QueuePayload>(
            &self.received_bytes(first.response.payload_len)[..size_of::<QueuePayload>()],
        )
        .unwrap_or_else(|| fail("queued ipc bootstrap payload parse failed"));
        if bootstrap.magic != PAYLOAD_MAGIC
            || bootstrap.kind != 1
            || bootstrap.sender_instance == 0
            || bootstrap.sender_generation == 0
        {
            fail("queued ipc bootstrap payload invalid");
        }
        if first.identity.principal_kind != PRINCIPAL_KIND_USER
            || first.identity.role != PRINCIPAL_ROLE_STANDARD
            || first.identity.sender_pid != helper_pid
            || first.identity.sender_instance != bootstrap.sender_instance
            || first.identity.account_id != 1
            || first.identity.uid != 1000
            || first.identity.gid != 1000
            || first.identity.session_id != 1
            || first.identity.session_generation != bootstrap.sender_generation
        {
            fail("queued ipc bootstrap identity was not the bound user");
        }

        // Kernel-observable gate: the endpoint accepts one pending sender.
        // Poll with short empty sends. While the helper has not yet queued its
        // call, our probe send claims the sender slot and times out
        // (`STATUS_TIMEOUT`); once the helper's call is queued, our probe send
        // returns `STATUS_BUSY`. Only this process and the helper hold handles
        // for the endpoint, and this process is executing, so `STATUS_BUSY`
        // proves the helper's call is queued in the kernel before revocation.
        // After a probe timeout, yield once so the helper can run and claim the
        // free sender slot; the yield is fairness only, not the ordering proof.
        let mut gate_attempts = 0u32;
        loop {
            let status = self.probe_send_status(queue_endpoint, 1);
            if status == STATUS_BUSY {
                break;
            }
            if status != STATUS_TIMEOUT {
                log_status("queued ipc gate status", status);
                fail("queued ipc gate returned an unexpected status");
            }
            gate_attempts += 1;
            if gate_attempts >= 500 {
                fail("queued ipc gate timed out before the call was queued");
            }
            let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
        }
        log_text("[STORAGE-WRITE] queued ipc gate=busy\n");

        // Regression for the UI runtime-logging race: the helper's queued
        // call occupies the endpoint's single pending-sender slot, so a
        // concurrent call must report STATUS_BUSY without delivery. The
        // shared client helper retries only this status after a yield.
        let call_busy = self.probe_call_status(queue_endpoint, 1);
        if call_busy != STATUS_BUSY {
            log_status("queued ipc call busy status", call_busy);
            fail("queued ipc call did not report STATUS_BUSY while a sender was pending");
        }
        log_text("[STORAGE-WRITE] queued ipc call-busy=pass\n");

        // Revoke the helper's principal while its call is queued.
        let (status, generation) = self.identity_bind_raw(
            helper_pid,
            bootstrap.sender_instance,
            PRINCIPAL_ROLE_NONE,
            0,
            0,
            0,
            0,
            0,
        );
        if status != STATUS_OK || generation != 0 {
            log_status("queued ipc revoke status", status);
            fail("queued ipc revocation while queued failed");
        }

        // Receive the queued call. Delivery must report the current revoked
        // identity, never the send-time user authority.
        let second = self.receive_identity(queue_endpoint, 3000);
        if second.response.header.version != ABI_RECORD_VERSION
            || second.response.header.status != STATUS_OK
            || second.response.sender_pid != helper_pid
            || second.response.reply_handle == 0
            || second.response.handle_count != 1
            || second.response.payload_len as usize != size_of::<QueuePayload>()
        {
            log_status("queued ipc call status", second.response.header.status);
            fail("queued ipc call receive invalid");
        }
        let queued = read_unaligned::<QueuePayload>(
            &self.received_bytes(second.response.payload_len)[..size_of::<QueuePayload>()],
        )
        .unwrap_or_else(|| fail("queued ipc call payload parse failed"));
        if queued.magic != PAYLOAD_MAGIC
            || queued.kind != 2
            || queued.sender_instance != bootstrap.sender_instance
        {
            fail("queued ipc call payload invalid");
        }
        if second.identity.principal_kind != PRINCIPAL_KIND_UNAUTHENTICATED
            || second.identity.role != PRINCIPAL_ROLE_NONE
            || second.identity.sender_pid != helper_pid
            || second.identity.sender_instance != bootstrap.sender_instance
            || second.identity.account_id != 0
            || second.identity.uid != 0
            || second.identity.gid != 0
            || second.identity.session_id != 0
            || second.identity.session_generation != 0
        {
            fail("queued ipc delivery reported stale authority");
        }

        // Receiving the helper's call drained the pending-sender slot, so the
        // retried call no longer sees STATUS_BUSY: it enters the send path and
        // completes with its own one-tick timeout status.
        let retry_status = self.probe_call_status(queue_endpoint, 1);
        if retry_status != STATUS_TIMEOUT {
            log_status("queued ipc call retry status", retry_status);
            fail("queued ipc call retry did not clear STATUS_BUSY after receive");
        }
        log_text("[STORAGE-WRITE] queued ipc call-retry=pass\n");

        // The queued transferred endpoint was revalidated against the
        // sender's live handle table and installed with the requested rights.
        let transferred = second.response.installed_handles[0];
        let (info_status, info) = self.handle_info_raw(transferred);
        if info_status != STATUS_OK
            || info.object_type != OBJECT_TYPE_ENDPOINT
            || info.rights != (RIGHT_SEND | RIGHT_RECEIVE | RIGHT_CALL)
            || info.object_id == 0
        {
            log_status("queued ipc transferred handle status", info_status);
            fail("queued ipc transferred endpoint invalid");
        }

        // Closing the transferred handle makes it stale; a new endpoint reuses
        // the slot with an advanced handle generation value.
        let close_status = self.close_raw_handle(transferred);
        if close_status != STATUS_OK {
            log_status("queued ipc transferred close status", close_status);
            fail("queued ipc transferred handle close failed");
        }
        let (stale_status, _) = self.handle_info_raw(transferred);
        if stale_status != STATUS_STALE_HANDLE {
            log_status("queued ipc stale handle status", stale_status);
            fail("queued ipc closed handle was not stale");
        }
        let replacement = self.create_endpoint();
        let (replacement_status, replacement_info) = self.handle_info_raw(replacement);
        if replacement_status != STATUS_OK
            || replacement_info.object_type != OBJECT_TYPE_ENDPOINT
            || (replacement & 0xffff) != (transferred & 0xffff)
            || (replacement >> 16) <= (transferred >> 16)
        {
            fail("queued ipc handle generation did not advance on slot reuse");
        }
        if self.close_raw_handle(replacement) != STATUS_OK {
            fail("queued ipc replacement endpoint close failed");
        }

        // Reply to the helper so its blocked call completes, then reap it.
        let reply_status = self.reply_empty(second.response.reply_handle);
        if reply_status != STATUS_OK {
            log_status("queued ipc reply status", reply_status);
            fail("queued ipc helper reply failed");
        }
        let exit_status = unsafe { syscall4(SYS_WAIT, helper_pid, 0, 0, 0) };
        if is_error(exit_status) || exit_status != 0 {
            log_status("queued ipc helper exit", exit_status as u32 as i32);
            fail("queued ipc helper exit was not zero");
        }
        if self.close_raw_handle(queue_endpoint) != STATUS_OK {
            fail("queued ipc queue endpoint close failed");
        }
        log_text(
            "[STORAGE-WRITE] queued ipc revocation=pass identity=unauthenticated transfer=pass generation=advanced\n",
        );
        log_text(
            "[STORAGE-WRITE] queued ipc delivery-rejections=defense-in-depth policy-tested peer-dead,stale-handle runtime=not-exercised\n",
        );
    }

    fn identity_bind_raw(
        &mut self,
        target_pid: u64,
        target_instance: u64,
        role: u32,
        account_id: u32,
        uid: u32,
        gid: u32,
        session_id: u32,
        reserved1: u64,
    ) -> (i32, u64) {
        let request = IdentityBindRequest {
            header: RecordHeader::new(size_of::<IdentityBindRequest>() as u32),
            authority_handle: IDENTITY_AUTHORITY_HANDLE,
            target_pid,
            target_instance,
            target_role: role,
            reserved0: 0,
            account_id,
            uid,
            gid,
            session_id,
            reserved1,
            reserved2: 0,
        };
        let mut response: IdentityBindResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_IDENTITY_BIND,
                (&request as *const IdentityBindRequest) as u64,
                size_of::<IdentityBindRequest>() as u64,
                (&mut response as *mut IdentityBindResponse) as u64,
                size_of::<IdentityBindResponse>() as u64,
            )
        };
        if is_error(result) || response.header.version != ABI_RECORD_VERSION {
            fail("identity bind syscall failed");
        }
        (response.header.status, response.session_generation)
    }

    fn bind_self(&mut self, role: u32, account: u32) -> CallerIdentity {
        let current = self.identity_info();
        let (status, generation) = self.identity_bind_raw(
            current.sender_pid,
            current.sender_instance,
            role,
            account,
            account,
            account,
            1,
            0,
        );
        if status != STATUS_OK || generation == 0 {
            log_status("identity bind status", status);
            fail("identity bind failed");
        }
        let updated = self.identity_info();
        if updated.sender_pid != current.sender_pid
            || updated.sender_instance != current.sender_instance
            || updated.session_generation != generation
            || updated.principal_kind != PRINCIPAL_KIND_USER
            || updated.role != role
            || updated.uid != account
        {
            fail("identity bind did not update the caller principal");
        }
        updated
    }

    fn identity_verify_raw(&self, target_pid: u64, target_instance: u64) -> (i32, u32) {
        let request = IdentityVerifyRequest {
            header: RecordHeader::new(size_of::<IdentityVerifyRequest>() as u32),
            target_pid,
            target_instance,
        };
        let mut response: IdentityVerifyResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_IDENTITY_VERIFY,
                (&request as *const IdentityVerifyRequest) as u64,
                size_of::<IdentityVerifyRequest>() as u64,
                (&mut response as *mut IdentityVerifyResponse) as u64,
                size_of::<IdentityVerifyResponse>() as u64,
            )
        };
        if is_error(result) || response.header.version != ABI_RECORD_VERSION {
            fail("identity verify syscall failed");
        }
        (response.header.status, response.live)
    }

    fn remove_path(&mut self, volume: u32, path: &[u8]) -> i32 {
        let sequence = self.next_sequence();
        let mut request: RemoveRequest = zeroed();
        request.header = StorageRequestHeader::new(STORAGE_OP_REMOVE, sequence);
        request.volume_index = volume;
        request.path_len = path.len() as u32;
        request.recurse = 0;
        request.path[..path.len()].copy_from_slice(path);
        let (header, _) = self.call_record(&request);
        if header.sequence != sequence {
            fail("remove reply sequence mismatch");
        }
        header.status
    }

    fn mount_grant(&mut self, volume: u32, action: u32, uid: u32, mode: u32) -> i32 {
        let sequence = self.next_sequence();
        let request = MountGrantRequest {
            header: StorageRequestHeader::new(STORAGE_OP_MOUNT_GRANT, sequence),
            volume_index: volume,
            action,
            uid,
            mode,
            can_edit_label: 0,
            reserved: 0,
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("mount grant reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return header.status;
        }
        if reply_len < size_of::<FileOpReply>() as u32 {
            fail("mount grant reply is short");
        }
        STATUS_OK
    }

    fn flush_volume(&mut self, volume: u32) -> i32 {
        let sequence = self.next_sequence();
        let request = FlushVolumeRequest {
            header: StorageRequestHeader::new(STORAGE_OP_FLUSH_VOLUME, sequence),
            volume_index: volume,
            reserved: 0,
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("flush volume reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return header.status;
        }
        if reply_len < size_of::<FileOpReply>() as u32 {
            fail("flush volume reply is short");
        }
        STATUS_OK
    }

    fn flush_global(&mut self) -> i32 {
        let sequence = self.next_sequence();
        let request = FlushRequest {
            header: StorageRequestHeader::new(STORAGE_OP_FLUSH, sequence),
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("global flush reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return header.status;
        }
        if reply_len < size_of::<FileOpReply>() as u32 {
            fail("global flush reply is short");
        }
        STATUS_OK
    }

    fn unmount(&mut self, volume: u32, flags: u32) -> i32 {
        let sequence = self.next_sequence();
        let request = UnmountRequest {
            header: StorageRequestHeader::new(STORAGE_OP_UNMOUNT, sequence),
            volume_index: volume,
            flags,
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("unmount reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return header.status;
        }
        if reply_len < size_of::<FileOpReply>() as u32 {
            fail("unmount reply is short");
        }
        STATUS_OK
    }

    fn path_request(&mut self, opcode: u32, volume: u32, path: &[u8]) -> CreateRequest {
        let sequence = self.next_sequence();
        let mut request: CreateRequest = zeroed();
        request.header = StorageRequestHeader::new(opcode, sequence);
        request.volume_index = volume;
        if path.is_empty() || path.len() > request.path.len() {
            fail("probe path is invalid");
        }
        request.path_len = path.len() as u32;
        request.path[..path.len()].copy_from_slice(path);
        request
    }

    fn stat(&mut self, volume: u32, path: &[u8]) -> (i32, StatReply) {
        let sequence = self.next_sequence();
        let mut request: StatRequest = zeroed();
        request.header = StorageRequestHeader::new(STORAGE_OP_STAT, sequence);
        request.volume_index = volume;
        request.path_len = path.len() as u32;
        request.path[..path.len()].copy_from_slice(path);
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("stat reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return (header.status, zeroed());
        }
        if reply_len < size_of::<StatReply>() as u32 {
            fail("stat reply is short");
        }
        (
            STATUS_OK,
            read_unaligned::<StatReply>(&self.reply_bytes(reply_len)[..size_of::<StatReply>()])
                .unwrap_or_else(|| fail("stat reply parse failed")),
        )
    }

    fn open_read(&mut self, volume: u32, path: &[u8]) -> (i32, u64, u64) {
        let sequence = self.next_sequence();
        let mut request: OpenFileRequest = zeroed();
        request.header = StorageRequestHeader::new(STORAGE_OP_OPEN, sequence);
        request.volume_index = volume;
        request.path_len = path.len() as u32;
        request.path[..path.len()].copy_from_slice(path);
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("open-read reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return (header.status, 0, 0);
        }
        if reply_len < size_of::<OpenFileReply>() as u32 {
            fail("open-read reply is short");
        }
        let reply = read_unaligned::<OpenFileReply>(
            &self.reply_bytes(reply_len)[..size_of::<OpenFileReply>()],
        )
        .unwrap_or_else(|| fail("open-read reply parse failed"));
        (STATUS_OK, reply.file_handle, reply.size)
    }

    fn open_write(
        &mut self,
        volume: u32,
        path: &[u8],
        create: u32,
        truncate: u32,
    ) -> (i32, u64, u64) {
        let sequence = self.next_sequence();
        let mut request: OpenWriteRequest = zeroed();
        request.header = StorageRequestHeader::new(STORAGE_OP_OPEN_WRITE, sequence);
        request.volume_index = volume;
        request.create = create;
        request.truncate = truncate;
        request.path_len = path.len() as u32;
        request.path[..path.len()].copy_from_slice(path);
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("open-write reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return (header.status, 0, 0);
        }
        if reply_len < size_of::<OpenWriteReply>() as u32 {
            fail("open-write reply is short");
        }
        let reply = read_unaligned::<OpenWriteReply>(
            &self.reply_bytes(reply_len)[..size_of::<OpenWriteReply>()],
        )
        .unwrap_or_else(|| fail("open-write reply parse failed"));
        (STATUS_OK, reply.file_handle, reply.size)
    }

    fn open_dir(&mut self, volume: u32, path: &[u8]) -> (i32, u64) {
        let sequence = self.next_sequence();
        let mut request: OpenDirRequest = zeroed();
        request.header = StorageRequestHeader::new(STORAGE_OP_OPEN_DIR, sequence);
        request.volume_index = volume;
        request.path_len = path.len() as u32;
        request.path[..path.len()].copy_from_slice(path);
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("open-dir reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return (header.status, 0);
        }
        if reply_len < size_of::<OpenDirReply>() as u32 {
            fail("open-dir reply is short");
        }
        let reply = read_unaligned::<OpenDirReply>(
            &self.reply_bytes(reply_len)[..size_of::<OpenDirReply>()],
        )
        .unwrap_or_else(|| fail("open-dir reply parse failed"));
        (STATUS_OK, reply.dir_handle)
    }

    fn close(&mut self, handle: u64) -> i32 {
        let sequence = self.next_sequence();
        let request = CloseFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_CLOSE, sequence),
            file_handle: handle,
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("close reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return header.status;
        }
        if reply_len < size_of::<CloseFileReply>() as u32 {
            fail("close reply is short");
        }
        STATUS_OK
    }

    fn close_dir(&mut self, handle: u64) -> i32 {
        let sequence = self.next_sequence();
        let request = CloseDirRequest {
            header: StorageRequestHeader::new(STORAGE_OP_CLOSE_DIR, sequence),
            dir_handle: handle,
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("close-dir reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return header.status;
        }
        if reply_len < size_of::<CloseDirReply>() as u32 {
            fail("close-dir reply is short");
        }
        STATUS_OK
    }

    fn list_dir_v2(
        &mut self,
        dir_handle: u64,
        token: u64,
        max_entries: u32,
    ) -> (i32, ListDirV2Reply) {
        let sequence = self.next_sequence();
        let request = ListDirV2Request {
            header: StorageRequestHeader::new(STORAGE_OP_LIST_DIR_V2, sequence),
            dir_handle,
            token,
            max_entries,
            reserved: 0,
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("list-dir-v2 reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return (header.status, zeroed());
        }
        if reply_len < size_of::<ListDirV2Reply>() as u32 {
            fail("list-dir-v2 reply is short");
        }
        (
            STATUS_OK,
            read_unaligned::<ListDirV2Reply>(
                &self.reply_bytes(reply_len)[..size_of::<ListDirV2Reply>()],
            )
            .unwrap_or_else(|| fail("list-dir-v2 reply parse failed")),
        )
    }

    fn legacy_list(
        &mut self,
        dir_handle: u64,
        cookie: u32,
        max_entries: u32,
    ) -> (i32, ListDirReply) {
        let sequence = self.next_sequence();
        let request = ListDirRequest {
            header: StorageRequestHeader::new(STORAGE_OP_LIST_DIR, sequence),
            dir_handle,
            cookie,
            max_entries,
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("list-dir reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return (header.status, zeroed());
        }
        if reply_len < size_of::<ListDirReply>() as u32 {
            fail("list-dir reply is short");
        }
        (
            STATUS_OK,
            read_unaligned::<ListDirReply>(
                &self.reply_bytes(reply_len)[..size_of::<ListDirReply>()],
            )
            .unwrap_or_else(|| fail("list-dir reply parse failed")),
        )
    }

    fn numbered_path(prefix: &[u8], index: u32, suffix: &[u8]) -> ([u8; 24], usize) {
        let mut path = [0u8; 24];
        let mut length = prefix.len();
        path[..length].copy_from_slice(prefix);
        path[length] = b'0' + ((index / 10) % 10) as u8;
        path[length + 1] = b'0' + (index % 10) as u8;
        length += 2;
        path[length..length + suffix.len()].copy_from_slice(suffix);
        length += suffix.len();
        (path, length)
    }

    fn numbered_entry_index(name: &[u8], prefix: &[u8], suffix: &[u8]) -> Option<u32> {
        let expected = prefix.len() + 2 + suffix.len();
        if name.len() != expected || !name.starts_with(prefix) || !name.ends_with(suffix) {
            return None;
        }
        let high = name[prefix.len()];
        let low = name[prefix.len() + 1];
        if !(b'0'..=b'9').contains(&high) || !(b'0'..=b'9').contains(&low) {
            return None;
        }
        Some(u32::from(high - b'0') * 10 + u32::from(low - b'0'))
    }

    fn directory_continuation_tests(&mut self, negatives: &mut u32) {
        // FAT32: 70 files exceed the removed 64-entry cache, plus one file
        // created between pages to prove continuation survives a directory
        // change made after enumeration started.
        for index in 0..70u32 {
            let (path, length) = Self::numbered_path(b"/BIG", index, b".TXT");
            if self.create(STORAGE_OP_CREATE, 0, &path[..length]) != STATUS_OK {
                fail("create FAT large-directory entry failed");
            }
        }
        let fat_handle = match self.open_dir(0, b"/") {
            (STATUS_OK, handle) if handle != 0 => handle,
            (status, _) => {
                log_status("fat dir open", status);
                fail("open FAT root for paged listing failed");
            }
        };
        let mut fat_mask = 0u128;
        let mut token = 0u64;
        let mut pages = 0u32;
        let mut first_token = 0u64;
        loop {
            let (status, page) = self.list_dir_v2(fat_handle, token, 4);
            if status != STATUS_OK {
                log_status("fat list v2 status", status);
                fail("FAT v2 directory listing failed");
            }
            if page.count > 4 || page.has_more > 1 || page.next_token == 0 {
                fail("FAT v2 directory page bounds are invalid");
            }
            if token != 0 && page.next_token == token {
                fail("FAT continuation token did not rotate");
            }
            for index in 0..page.count as usize {
                let entry = page.entries[index];
                if entry.cookie != page.next_token as u32 || entry.reserved != 0 {
                    fail("FAT v2 entry cookie or reserved field is invalid");
                }
                let length = entry.name_len as usize;
                if length > entry.name.len() {
                    fail("FAT v2 entry name length is invalid");
                }
                if let Some(number) =
                    Self::numbered_entry_index(&entry.name[..length], b"BIG", b".TXT")
                {
                    if number >= 71 {
                        fail("FAT enumeration returned an unexpected numbered file");
                    }
                    let bit = 1u128 << number;
                    if fat_mask & bit != 0 {
                        fail("FAT enumeration returned a duplicate entry");
                    }
                    fat_mask |= bit;
                }
            }
            if pages == 0 {
                let (path, length) = Self::numbered_path(b"/BIG", 70, b".TXT");
                if self.create(STORAGE_OP_CREATE, 0, &path[..length]) != STATUS_OK {
                    fail("create between directory pages failed");
                }
                first_token = page.next_token;
            }
            if pages == 1 {
                let (replay, _) = self.list_dir_v2(fat_handle, first_token, 4);
                Self::expect_status(replay, STATUS_STALE_CONTINUATION, negatives);
                let (forged, _) = self.list_dir_v2(fat_handle, 0xDEAD_BEEF_CAFE_0001, 4);
                Self::expect_status(forged, STATUS_STALE_CONTINUATION, negatives);
                let sequence = self.next_sequence();
                let reserved_request = ListDirV2Request {
                    header: StorageRequestHeader::new(STORAGE_OP_LIST_DIR_V2, sequence),
                    dir_handle: fat_handle,
                    token: 0,
                    max_entries: 4,
                    reserved: 1,
                };
                let (header, _) = self.call_record(&reserved_request);
                if header.sequence != sequence {
                    fail("reserved list-dir-v2 reply sequence mismatch");
                }
                Self::expect_status(header.status, STATUS_INVALID_ARGUMENT, negatives);
                let (zero_page, _) = self.list_dir_v2(fat_handle, 0, 0);
                Self::expect_status(zero_page, STATUS_INVALID_ARGUMENT, negatives);
            }
            token = page.next_token;
            pages += 1;
            if pages > 64 {
                fail("FAT v2 enumeration did not terminate");
            }
            if page.has_more == 0 {
                break;
            }
        }
        if pages < 17 || fat_mask != ((1u128 << 71) - 1) {
            log_status("fat pages", pages as i32);
            fail("FAT v2 enumeration omitted or duplicated entries");
        }
        if self.close_dir(fat_handle) != STATUS_OK {
            fail("close FAT listing handle failed");
        }

        // Legacy LIST_DIR cookies are single-use continuation tokens too.
        let legacy_handle = match self.open_dir(0, b"/") {
            (STATUS_OK, handle) if handle != 0 => handle,
            (status, _) => {
                log_status("legacy dir open", status);
                fail("open FAT root for legacy listing failed");
            }
        };
        let (legacy_bad, _) = self.legacy_list(legacy_handle, 1, 4);
        Self::expect_status(legacy_bad, STATUS_STALE_CONTINUATION, negatives);
        if self.close_dir(legacy_handle) != STATUS_OK {
            fail("close legacy listing handle failed");
        }
        // Legacy LIST_DIR paginates successfully with its rotating cookie.
        let legacy_handle = match self.open_dir(0, b"/") {
            (STATUS_OK, handle) if handle != 0 => handle,
            (status, _) => {
                log_status("legacy dir open", status);
                fail("open FAT root for legacy pagination failed");
            }
        };
        let mut legacy_cookie = 0u32;
        let mut legacy_pages = 0u32;
        let mut legacy_entries = 0u32;
        let mut legacy_big = 0u32;
        let mut legacy_mask = 0u128;
        let mut legacy_first_cookie = 0u32;
        loop {
            let (status, page) = self.legacy_list(legacy_handle, legacy_cookie, 4);
            if status != STATUS_OK {
                log_status("legacy list status", status);
                fail("legacy FAT directory pagination failed");
            }
            if page.count > 4 || page.reserved != 0 {
                fail("legacy FAT directory page bounds are invalid");
            }
            for index in page.count as usize..page.entries.len() {
                if page.entries[index] != zeroed::<nova_syscall::storage::DirEntry>() {
                    fail("legacy FAT directory tail entry is not zero padding");
                }
            }
            let mut next_cookie = legacy_cookie;
            for index in 0..page.count as usize {
                let entry = page.entries[index];
                if legacy_pages > 0 && legacy_cookie != 0 && entry.cookie == legacy_cookie {
                    fail("legacy continuation cookie did not rotate");
                }
                let length = entry.name_len as usize;
                if length > entry.name.len() {
                    fail("legacy directory entry name length is invalid");
                }
                if let Some(number) =
                    Self::numbered_entry_index(&entry.name[..length], b"BIG", b".TXT")
                {
                    if number >= 71 {
                        fail("legacy enumeration returned an unexpected numbered file");
                    }
                    let bit = 1u128 << number;
                    if legacy_mask & bit != 0 {
                        fail("legacy enumeration returned a duplicate entry");
                    }
                    legacy_mask |= bit;
                    legacy_big += 1;
                }
                next_cookie = entry.cookie;
            }
            if legacy_pages == 0 {
                legacy_first_cookie = next_cookie;
            } else if legacy_pages == 1 && legacy_first_cookie != 0 {
                let (replay, _) = self.legacy_list(legacy_handle, legacy_first_cookie, 4);
                Self::expect_status(replay, STATUS_STALE_CONTINUATION, negatives);
            }
            legacy_entries += page.count;
            legacy_pages += 1;
            if legacy_pages > 64 {
                fail("legacy FAT directory pagination did not terminate");
            }
            if page.count < 4 {
                break;
            }
            legacy_cookie = next_cookie;
        }
        if legacy_big != 71 || legacy_entries < 71 || legacy_mask != ((1u128 << 71) - 1) {
            log_status("legacy entries", legacy_entries as i32);
            log_status("legacy big entries", legacy_big as i32);
            fail("legacy FAT directory pagination omitted or duplicated entries");
        }
        let (zero_legacy, _) = self.legacy_list(legacy_handle, 0, 0);
        Self::expect_status(zero_legacy, STATUS_INVALID_ARGUMENT, negatives);
        if self.close_dir(legacy_handle) != STATUS_OK {
            fail("close legacy pagination handle failed");
        }

        // NovaFS: fill a 16-entry directory above the four-entry reply limit,
        // and create the last entry after page one.
        if self.create(STORAGE_OP_MKDIR, 1, b"/MANY") != STATUS_OK {
            fail("create NovaFS MANY directory failed");
        }
        for index in 0..15u32 {
            let (path, length) = Self::numbered_path(b"/MANY/F", index, b"");
            if self.create(STORAGE_OP_CREATE, 1, &path[..length]) != STATUS_OK {
                fail("create NovaFS large-directory entry failed");
            }
        }
        let nova_handle = match self.open_dir(1, b"/MANY") {
            (STATUS_OK, handle) if handle != 0 => handle,
            (status, _) => {
                log_status("nova dir open", status);
                fail("open NovaFS MANY directory failed");
            }
        };
        let mut nova_mask = 0u32;
        let mut token = 0u64;
        let mut pages = 0u32;
        let mut first_token = 0u64;
        let mut last_token = 0u64;
        loop {
            let (status, page) = self.list_dir_v2(nova_handle, token, 4);
            if status != STATUS_OK {
                log_status("nova list v2 status", status);
                fail("NovaFS v2 directory listing failed");
            }
            if page.count > 4 || page.has_more > 1 || page.next_token == 0 {
                fail("NovaFS v2 directory page bounds are invalid");
            }
            if token != 0 && page.next_token == token {
                fail("NovaFS continuation token did not rotate");
            }
            for index in 0..page.count as usize {
                let entry = page.entries[index];
                if entry.cookie != page.next_token as u32 || entry.reserved != 0 {
                    fail("NovaFS v2 entry cookie or reserved field is invalid");
                }
                let length = entry.name_len as usize;
                if length > entry.name.len() {
                    fail("NovaFS v2 entry name length is invalid");
                }
                let Some(number) = Self::numbered_entry_index(&entry.name[..length], b"F", b"")
                else {
                    fail("NovaFS enumeration returned an unexpected entry");
                };
                if number >= 16 {
                    fail("NovaFS enumeration returned an unexpected numbered file");
                }
                let bit = 1u32 << number;
                if nova_mask & bit != 0 {
                    fail("NovaFS enumeration returned a duplicate entry");
                }
                nova_mask |= bit;
            }
            if pages == 0 {
                let (path, length) = Self::numbered_path(b"/MANY/F", 15, b"");
                if self.create(STORAGE_OP_CREATE, 1, &path[..length]) != STATUS_OK {
                    fail("create between NovaFS directory pages failed");
                }
                first_token = page.next_token;
            }
            if pages == 1 {
                let (replay, _) = self.list_dir_v2(nova_handle, first_token, 4);
                Self::expect_status(replay, STATUS_STALE_CONTINUATION, negatives);
                let (other_status, other_handle) = self.open_dir(1, b"/");
                if other_status != STATUS_OK || other_handle == 0 {
                    fail("open second NovaFS directory handle failed");
                }
                let (foreign, _) = self.list_dir_v2(other_handle, page.next_token, 4);
                Self::expect_status(foreign, STATUS_STALE_CONTINUATION, negatives);
                if self.close_dir(other_handle) != STATUS_OK {
                    fail("close second NovaFS directory handle failed");
                }
            }
            last_token = page.next_token;
            token = last_token;
            pages += 1;
            if pages > 16 {
                fail("NovaFS v2 enumeration did not terminate");
            }
            if page.has_more == 0 {
                break;
            }
        }
        if pages != 4 || nova_mask != 0xFFFF {
            fail("NovaFS v2 enumeration omitted or duplicated entries");
        }
        if self.close_dir(nova_handle) != STATUS_OK {
            fail("close NovaFS listing handle failed");
        }
        let (closed, _) = self.list_dir_v2(nova_handle, last_token, 4);
        Self::expect_status(closed, STATUS_STALE_HANDLE, negatives);
        log_text("[STORAGE-WRITE] continuation fat_entries=71 nova_entries=16 pages>64=ok\n");
    }

    fn partition_enumerate(
        &mut self,
        start_index: u32,
        max_entries: u32,
    ) -> PartitionEnumerateReply {
        let sequence = self.next_sequence();
        let request = PartitionEnumerateRequest {
            header: StorageRequestHeader::new(STORAGE_OP_PARTITION_ENUMERATE, sequence),
            start_index,
            max_entries,
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("partition enumerate sequence mismatch");
        }
        if header.status != STATUS_OK || reply_len < size_of::<PartitionEnumerateReply>() as u32 {
            log_status("partition enumerate status", header.status);
            fail("partition enumeration failed or reply short");
        }
        read_unaligned::<PartitionEnumerateReply>(
            &self.reply_bytes(reply_len)[..size_of::<PartitionEnumerateReply>()],
        )
        .unwrap_or_else(|| fail("partition enumerate reply parse failed"))
    }

    fn verify_partition_tail_padding(reply: &PartitionEnumerateReply, used: usize) {
        for entry in &reply.entries[used..] {
            if *entry != zeroed::<PartitionEnumEntry>() {
                fail("partition enumeration tail entry is not zero padding");
            }
        }
    }

    fn partition_mounted_tests(&mut self) {
        let reply = self.partition_enumerate(0, 8);
        if reply.total != 6 || reply.count != 6 || reply.next_index != 6 || reply.reserved != 0 {
            fail("mounted partition enumeration header is invalid");
        }
        Self::verify_partition_tail_padding(&reply, 6);
        let base = STORAGE_PARTITION_DISCOVERED | STORAGE_PARTITION_TABLE_VALIDATED;
        let detected = base
            | STORAGE_PARTITION_SIGNATURE_DETECTED
            | STORAGE_PARTITION_FORMAT_RECOGNIZED
            | STORAGE_PARTITION_FORMAT_SUPPORTED;
        let mounted_state = detected
            | STORAGE_PARTITION_METADATA_VALIDATED
            | STORAGE_PARTITION_MOUNT_PERMITTED
            | STORAGE_PARTITION_MOUNTED_RW;
        for index in 0..2usize {
            let entry = reply.entries[index];
            let expected_fs = if index == 0 { FAT32_CODE } else { NOVAFS_CODE };
            if entry.partition_index != index as u32
                || entry.volume_index != index as u32
                || entry.fs_type != expected_fs
                || entry.detected_fs_type != expected_fs
                || entry.state_bits != mounted_state
                || entry.mount_mode != MODE_READ_WRITE
                || entry.refusal_reason != 0
                || entry.reserved != 0
            {
                log_status("mounted partition state", entry.state_bits as i32);
                fail("mounted read-write partition state mismatch");
            }
        }
        // Position 2: unrecognized.
        let entry = reply.entries[2];
        if entry.state_bits != base
            || entry.fs_type != 0
            || entry.detected_fs_type != 0
            || entry.volume_index != STORAGE_VOLUME_INDEX_NONE
            || entry.mount_mode != 0
            || entry.refusal_reason != REFUSAL_UNRECOGNIZED
        {
            fail("unrecognized non-slot partition state mismatch");
        }
        // Position 3: disabled exFAT hint.
        let entry = reply.entries[3];
        if entry.state_bits
            != base
                | STORAGE_PARTITION_SIGNATURE_DETECTED
                | STORAGE_PARTITION_FORMAT_RECOGNIZED
                | STORAGE_PARTITION_FORMAT_DISABLED
            || entry.fs_type != 0
            || entry.detected_fs_type != EXFAT_CODE
            || entry.volume_index != STORAGE_VOLUME_INDEX_NONE
            || entry.mount_mode != 0
            || entry.refusal_reason != REFUSAL_UNSUPPORTED_FORMAT
        {
            log_status("disabled partition state", entry.state_bits as i32);
            fail("disabled non-slot partition state mismatch");
        }
        // Position 4: corrupt FAT32 with detected signature but failed mount.
        let entry = reply.entries[4];
        if entry.state_bits != detected | STORAGE_PARTITION_MOUNT_FAILED
            || entry.fs_type != 0
            || entry.detected_fs_type != FAT32_CODE
            || entry.volume_index != STORAGE_VOLUME_INDEX_NONE
            || entry.mount_mode != 0
            || entry.refusal_reason != REFUSAL_MOUNT_FAILED
        {
            fail("corrupt FAT32 partition state mismatch");
        }
        // Position 5: corrupt NovaFS must be damaged, not validated/mounted.
        let entry = reply.entries[5];
        if entry.state_bits != detected | STORAGE_PARTITION_MOUNT_FAILED
            || entry.fs_type != 0
            || entry.detected_fs_type != NOVAFS_CODE
            || entry.volume_index != STORAGE_VOLUME_INDEX_NONE
            || entry.mount_mode != 0
            || entry.refusal_reason != REFUSAL_DAMAGED
            || entry.state_bits
                & (STORAGE_PARTITION_METADATA_VALIDATED
                    | STORAGE_PARTITION_MOUNT_PERMITTED
                    | STORAGE_PARTITION_MOUNTED_RW)
                != 0
        {
            log_status("damaged partition state", entry.state_bits as i32);
            fail("corrupt NovaFS partition state mismatch");
        }
        log_text("[STORAGE-WRITE] enumerate mounted=2 rw=2 partitions=6\n");
    }

    fn partition_tests(&mut self) {
        let reply = self.partition_enumerate(0, 4);
        if reply.total != 6 || reply.count != 4 || reply.next_index != 4 || reply.reserved != 0 {
            fail("partition enumeration first page header is invalid");
        }
        Self::verify_partition_tail_padding(&reply, 4);
        let base = STORAGE_PARTITION_DISCOVERED | STORAGE_PARTITION_TABLE_VALIDATED;
        let detected = base
            | STORAGE_PARTITION_SIGNATURE_DETECTED
            | STORAGE_PARTITION_FORMAT_RECOGNIZED
            | STORAGE_PARTITION_FORMAT_SUPPORTED;
        let unmounted_state =
            detected | STORAGE_PARTITION_METADATA_VALIDATED | STORAGE_PARTITION_MOUNT_PERMITTED;
        for index in 0..2usize {
            let entry = reply.entries[index];
            let expected_fs = if index == 0 { FAT32_CODE } else { NOVAFS_CODE };
            if entry.partition_index != index as u32
                || entry.volume_index != index as u32
                || entry.fs_type != expected_fs
                || entry.detected_fs_type != expected_fs
                || entry.state_bits != unmounted_state
                || entry.mount_mode != 0
                || entry.refusal_reason != REFUSAL_UNMOUNTED
                || entry.reserved != 0
                || entry.first_lba == 0
                || entry.block_count == 0
            {
                log_status("partition state", entry.state_bits as i32);
                fail("unmounted partition enumeration state mismatch");
            }
        }
        let entry = reply.entries[2];
        if entry.state_bits != base
            || entry.fs_type != 0
            || entry.detected_fs_type != 0
            || entry.volume_index != STORAGE_VOLUME_INDEX_NONE
            || entry.mount_mode != 0
            || entry.refusal_reason != REFUSAL_UNRECOGNIZED
        {
            fail("unrecognized partition enumeration mismatch");
        }
        let entry = reply.entries[3];
        if entry.state_bits
            != base
                | STORAGE_PARTITION_SIGNATURE_DETECTED
                | STORAGE_PARTITION_FORMAT_RECOGNIZED
                | STORAGE_PARTITION_FORMAT_DISABLED
            || entry.fs_type != 0
            || entry.detected_fs_type != EXFAT_CODE
            || entry.volume_index != STORAGE_VOLUME_INDEX_NONE
            || entry.mount_mode != 0
            || entry.refusal_reason != REFUSAL_UNSUPPORTED_FORMAT
        {
            fail("disabled partition enumeration mismatch");
        }
        let tail_reply = self.partition_enumerate(4, 4);
        if tail_reply.total != 6
            || tail_reply.count != 2
            || tail_reply.next_index != 6
            || tail_reply.reserved != 0
        {
            fail("partition enumeration tail page header is invalid");
        }
        Self::verify_partition_tail_padding(&tail_reply, 2);
        let entry = tail_reply.entries[0];
        if entry.partition_index != 4
            || entry.state_bits != detected | STORAGE_PARTITION_MOUNT_FAILED
            || entry.state_bits & STORAGE_PARTITION_MOUNT_REFUSED != 0
            || entry.fs_type != 0
            || entry.detected_fs_type != FAT32_CODE
            || entry.volume_index != STORAGE_VOLUME_INDEX_NONE
            || entry.mount_mode != 0
            || entry.refusal_reason != REFUSAL_MOUNT_FAILED
        {
            fail("corrupt FAT32 partition enumeration mismatch");
        }
        let entry = tail_reply.entries[1];
        if entry.partition_index != 5
            || entry.state_bits != detected | STORAGE_PARTITION_MOUNT_FAILED
            || entry.fs_type != 0
            || entry.detected_fs_type != NOVAFS_CODE
            || entry.volume_index != STORAGE_VOLUME_INDEX_NONE
            || entry.mount_mode != 0
            || entry.refusal_reason != REFUSAL_DAMAGED
            || entry.state_bits
                & (STORAGE_PARTITION_METADATA_VALIDATED | STORAGE_PARTITION_MOUNT_PERMITTED)
                != 0
        {
            log_status("damaged partition state", entry.state_bits as i32);
            fail("corrupt NovaFS partition enumeration mismatch");
        }
        let end_reply = self.partition_enumerate(6, 4);
        if end_reply.total != 6
            || end_reply.count != 0
            || end_reply.next_index != 6
            || end_reply.reserved != 0
        {
            fail("partition enumeration past-end page header is invalid");
        }
        Self::verify_partition_tail_padding(&end_reply, 0);
        let zero_limit = self.partition_enumerate(3, 0);
        if zero_limit.total != 6
            || zero_limit.count != 0
            || zero_limit.next_index != 3
            || zero_limit.reserved != 0
        {
            fail("partition enumeration zero-limit page header is invalid");
        }
        Self::verify_partition_tail_padding(&zero_limit, 0);
        log_text("[STORAGE-WRITE] enumerate partitions=6 total=6\n");
    }

    fn verify_appended_enumerate(enumerated: &VolumeEnumerateReply) {
        let expected: [(u32, u32, &[u8]); 3] = [
            (2, REFUSAL_UNRECOGNIZED, b"UNKNOWN"),
            (3, REFUSAL_UNSUPPORTED_FORMAT, b"DISABLED"),
            (4, REFUSAL_MOUNT_FAILED, b"BADFAT"),
        ];
        for (offset, (partition, refusal, suffix)) in expected.iter().enumerate() {
            let entry = enumerated.entries[2 + offset];
            let length = entry.label_len as usize;
            if length > entry.label.len() || !entry.label[..length].ends_with(suffix) {
                fail("appended enumeration label mismatch");
            }
            if entry.partition_index != *partition
                || entry.fs_type != 0
                || entry.mode != 0
                || entry.refusal_reason != *refusal
                || entry.mounted != 0
                || entry.reserved != 0
                || entry.first_lba == 0
                || entry.block_count == 0
                || entry.volume_id == [0u8; 16]
            {
                log_status("appended partition", entry.partition_index as i32);
                log_status("appended refusal", entry.refusal_reason as i32);
                fail("appended non-slot enumeration entry mismatch");
            }
        }
    }

    fn stats_tests(&mut self) {
        let sequence = self.next_sequence();
        let request = StorageStatsRequest {
            header: StorageRequestHeader::new(STORAGE_OP_STORAGE_STATS, sequence),
        };
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("storage stats sequence mismatch");
        }
        if header.status != STATUS_OK || reply_len < size_of::<StorageStatsReply>() as u32 {
            log_status("storage stats status", header.status);
            fail("storage stats failed or reply short");
        }
        let stats = read_unaligned::<StorageStatsReply>(
            &self.reply_bytes(reply_len)[..size_of::<StorageStatsReply>()],
        )
        .unwrap_or_else(|| fail("storage stats reply parse failed"));
        if stats.reserved != 0
            || stats.stack_limit_bytes == 0
            || stats.stack_high_water_bytes == 0
            || stats.stack_high_water_bytes > stats.stack_limit_bytes
            || stats.static_table_budget_bytes == 0
            || stats.static_table_budget_bytes > stats.static_table_limit_bytes
            || stats.static_table_limit_bytes != 65_536
            || stats.directory_cache_bytes != 0
            || stats.directory_cache_limit_bytes != 0
            || stats.directory_cache_peak_entries != 0
            || stats.directory_cache_peak_bytes != 0
            || stats.request_buffer_bytes != 8_192
            || stats.largest_reply_record_bytes == 0
            || stats.largest_reply_record_bytes > MAX_IPC_PAYLOAD_BYTES as u32
            || stats.open_file_limit != 12
            || stats.open_file_peak == 0
            || stats.open_dir_limit != 8
            || stats.open_dir_peak < 2
            || stats.volume_limit != 5
            || stats.volume_count != 2
            || stats.partition_limit != 128
            || stats.partition_count != 6
            || stats.stack_samples == 0
        {
            fail("storage stats fields are out of range");
        }
        log_text("[STORAGE-WRITE] STATS stack=");
        log_number(u64::from(stats.stack_high_water_bytes));
        log_text(" stack_limit=");
        log_number(u64::from(stats.stack_limit_bytes));
        log_text(" samples=");
        log_number(u64::from(stats.stack_samples));
        log_text(" static=");
        log_number(u64::from(stats.static_table_budget_bytes));
        log_text(" static_limit=");
        log_number(u64::from(stats.static_table_limit_bytes));
        log_text(" cache=");
        log_number(u64::from(stats.directory_cache_bytes));
        log_text(" open_files=");
        log_number(u64::from(stats.open_file_peak));
        log_text(" open_dirs=");
        log_number(u64::from(stats.open_dir_peak));
        log_text(" reply=");
        log_number(u64::from(stats.largest_reply_record_bytes));
        log_text(" partitions=");
        log_number(u64::from(stats.partition_count));
        log_text(" volumes=");
        log_number(u64::from(stats.volume_count));
        log_text("\n");
    }

    fn create(&mut self, opcode: u32, volume: u32, path: &[u8]) -> i32 {
        let request = self.path_request(opcode, volume, path);
        let (header, reply_len) = self.call_record(&request);
        if header.status != STATUS_OK {
            return header.status;
        }
        if header.sequence != request.header.sequence || reply_len < size_of::<FileOpReply>() as u32
        {
            fail("create or mkdir reply is short or has wrong sequence");
        }
        STATUS_OK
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

    fn write_chunk(&mut self, handle: u64, offset: u64, data_len: usize) -> i32 {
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
        if header.sequence != sequence {
            fail("write reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return header.status;
        }
        if reply_len < size_of::<WriteFileReply>() as u32 {
            fail("write reply is short");
        }
        let reply = read_unaligned::<WriteFileReply>(
            &self.reply_bytes(reply_len)[..size_of::<WriteFileReply>()],
        )
        .unwrap_or_else(|| fail("write reply parse failed"));
        if reply.written as usize != data_len {
            fail("write reply count mismatch");
        }
        STATUS_OK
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
        let (header, reply_len) = self.call_record(&request);
        if header.sequence != sequence {
            fail("read reply sequence mismatch");
        }
        if header.status != STATUS_OK {
            return (header.status, 0, [0; 4096]);
        }
        if reply_len < size_of::<ReadBigReply>() as u32 {
            fail("read reply is short");
        }
        let reply = read_unaligned::<ReadBigReply>(
            &self.reply_bytes(reply_len)[..size_of::<ReadBigReply>()],
        )
        .unwrap_or_else(|| fail("read reply parse failed"));
        (STATUS_OK, reply.data_len, reply.data)
    }

    fn log_identities(&self, record0: &VolumeRecordReply, record1: &VolumeRecordReply) {
        log_text("[STORAGE-WRITE] identities 0=");
        log_hex16(&record0.volume_id);
        log_text(" 1=");
        log_hex16(&record1.volume_id);
        log_text("\n");
    }

    fn expect_status(actual: i32, expected: i32, negatives: &mut u32) {
        if actual != expected {
            log_status("expected", expected);
            log_status("actual", actual);
            fail("unexpected status");
        }
        *negatives += 1;
    }

    fn verify_record(record: &VolumeRecordReply, fs_type: u32, tag: &'static str) {
        if record.fs_type != fs_type
            || record.mode != MODE_READ_WRITE
            || record.grant_mode != MODE_READ_WRITE
            || record.refusal_reason != 0
        {
            log_status(tag, record.mode as i32);
            fail("volume record mode or filesystem mismatch");
        }
    }

    fn verify_enumerate_entry(
        entry: &VolumeEnumEntry,
        record: &VolumeRecordReply,
        mounted: u32,
        tag: &'static str,
    ) {
        if entry.volume_id != record.volume_id
            || entry.first_lba != record.first_lba
            || entry.block_count != record.block_count
            || entry.partition_index != record.partition_index
            || entry.fs_type != record.fs_type
            || entry.mounted != mounted
            || entry.label_len != record.label_len
            || entry.reserved != 0
        {
            log_status(tag, entry.mounted as i32);
            fail("enumerated tombstone does not match record");
        }
        let len = (record.label_len as usize).min(36);
        if entry.label[..len] != record.label[..len] {
            fail("enumerated tombstone label mismatch");
        }
        if mounted == 0 {
            if entry.mode != 0 || entry.refusal_reason != REFUSAL_UNMOUNTED {
                fail("unmounted tombstone state mismatch");
            }
        } else if entry.mode != MODE_READ_WRITE || entry.refusal_reason != 0 {
            fail("mounted enumerate state mismatch");
        }
    }

    fn label_contains_fault(record: &VolumeRecordReply) -> bool {
        let len = (record.label_len as usize).min(record.label.len());
        let label = &record.label[..len];
        label.windows(5).any(|window| window == b"FAULT")
    }

    fn verify_stream(&mut self, handle: u64, total: usize, tag: &'static str) {
        let mut offset = 0usize;
        while offset < total {
            let expected = (total - offset).min(4096);
            let (status, count, data) = self.read_chunk(handle, offset as u64, 4096);
            if status != STATUS_OK || count as usize != expected {
                log_status("stream read status", status);
                log_status("stream read count", count as i32);
                fail(tag);
            }
            Self::verify_pattern(offset, &data[..expected], tag);
            offset += expected;
        }
    }

    fn identity_authorization_tests(&mut self) -> u64 {
        let mut negatives = 0u32;
        let system = self.identity_info();
        if system.principal_kind != PRINCIPAL_KIND_SYSTEM
            || system.role != PRINCIPAL_ROLE_SERVICE
            || system.sender_pid == 0
            || system.sender_instance == 0
            || system.account_id != 0
            || system.uid != 0
        {
            fail("probe did not start as a trusted System service principal");
        }
        let (status, live) = self.identity_verify_raw(system.sender_pid, system.sender_instance);
        if status != STATUS_OK || live != 1 {
            fail("system instance liveness verify failed");
        }
        let (status, live) =
            self.identity_verify_raw(system.sender_pid, system.sender_instance.wrapping_add(1));
        Self::expect_status(status, STATUS_STALE_IDENTITY, &mut negatives);
        if live != 0 {
            fail("stale instance reported live");
        }
        let (status, _) = self.identity_verify_raw(0, system.sender_instance);
        Self::expect_status(status, STATUS_INVALID_ARGUMENT, &mut negatives);

        // Lower the probe itself to standard user 1000 with the authority.
        let user = self.bind_self(PRINCIPAL_ROLE_STANDARD, 1000);
        if user.principal_kind != PRINCIPAL_KIND_USER
            || user.role != PRINCIPAL_ROLE_STANDARD
            || user.account_id != 1000
            || user.uid != 1000
            || user.gid != 1000
            || user.session_id != 1
            || user.session_generation == 0
        {
            fail("standard identity bind fields invalid");
        }
        let (status, _) = self.identity_verify_raw(user.sender_pid, user.sender_instance);
        Self::expect_status(status, STATUS_PERMISSION, &mut negatives);

        // An unauthorized user has no storage authority at all.
        Self::expect_status(
            self.stat(0, b"/write.dat").0,
            STATUS_PERMISSION,
            &mut negatives,
        );
        Self::expect_status(
            self.open_read(0, b"/write.dat").0,
            STATUS_PERMISSION,
            &mut negatives,
        );
        Self::expect_status(
            self.open_write(0, b"/identity-user.dat", 1, 1).0,
            STATUS_PERMISSION,
            &mut negatives,
        );
        Self::expect_status(self.open_dir(0, b"/").0, STATUS_PERMISSION, &mut negatives);
        Self::expect_status(self.volume_record(0).0, STATUS_PERMISSION, &mut negatives);
        Self::expect_status(self.flush_volume(0), STATUS_PERMISSION, &mut negatives);
        Self::expect_status(self.flush_global(), STATUS_PERMISSION, &mut negatives);
        Self::expect_status(self.unmount(0, 0), STATUS_PERMISSION, &mut negatives);
        Self::expect_status(
            self.unmount(0, STORAGE_UNMOUNT_FLAG_FORCE),
            STATUS_PERMISSION,
            &mut negatives,
        );
        let hidden = self.volumes();
        if hidden.count != 2
            || hidden.volumes[0].fs_type != 0
            || hidden.volumes[1].fs_type != 0
            || hidden.volumes[0].block_count != 0
            || hidden.volumes[1].block_count != 0
        {
            fail("unauthorized caller saw volume identity or geometry");
        }

        // Administrator 1001 still needs an explicit data grant.
        let admin = self.bind_self(PRINCIPAL_ROLE_ADMINISTRATOR, 1001);
        if admin.principal_kind != PRINCIPAL_KIND_USER
            || admin.role != PRINCIPAL_ROLE_ADMINISTRATOR
            || admin.uid != 1001
        {
            fail("administrator identity bind fields invalid");
        }
        Self::expect_status(
            self.stat(0, b"/write.dat").0,
            STATUS_PERMISSION,
            &mut negatives,
        );
        Self::expect_status(
            self.open_read(0, b"/write.dat").0,
            STATUS_PERMISSION,
            &mut negatives,
        );
        if self.mount_grant(0, STORAGE_GRANT_ACTION_SET, 1001, STORAGE_MOUNT_READ_WRITE)
            != STATUS_OK
            || self.mount_grant(1, STORAGE_GRANT_ACTION_SET, 1001, STORAGE_MOUNT_READ_WRITE)
                != STATUS_OK
        {
            fail("administrator self grant failed");
        }
        let (status, visible) = self.volume_record(0);
        if status != STATUS_OK || visible.fs_type != FAT32_CODE {
            log_status("admin volume record status", status);
            fail("administrator with a data grant could not read the volume record");
        }
        let volumes = self.volumes();
        if volumes.volumes[0].fs_type != FAT32_CODE
            || volumes.volumes[1].fs_type != NOVAFS_CODE
            || volumes.volumes[2].fs_type != 0
        {
            fail("volume visibility did not follow the caller grants and role");
        }

        // Malformed or stale identity requests fail closed.
        let current = self.identity_info();
        let stale_instance = current.sender_instance.wrapping_add(1);
        let (status, _) = self.identity_bind_raw(
            current.sender_pid,
            stale_instance,
            PRINCIPAL_ROLE_STANDARD,
            1000,
            1000,
            1000,
            1,
            0,
        );
        Self::expect_status(status, STATUS_STALE_IDENTITY, &mut negatives);
        let (status, _) = self.identity_bind_raw(
            current.sender_pid,
            current.sender_instance,
            PRINCIPAL_ROLE_STANDARD,
            1000,
            1000,
            1000,
            1,
            1,
        );
        Self::expect_status(status, STATUS_INVALID_ARGUMENT, &mut negatives);
        let (status, _) = self.identity_bind_raw(
            current.sender_pid,
            current.sender_instance,
            PRINCIPAL_ROLE_SERVICE,
            1000,
            1000,
            1000,
            1,
            0,
        );
        Self::expect_status(status, STATUS_INVALID_ARGUMENT, &mut negatives);
        let mut bad_version = IdentityInfoRequest {
            header: RecordHeader::new(size_of::<IdentityInfoRequest>() as u32),
        };
        bad_version.header.version = ABI_RECORD_VERSION + 1;
        let mut bad_response: IdentityInfoResponse = zeroed();
        let result = unsafe {
            syscall4(
                SYS_IDENTITY_INFO,
                (&bad_version as *const IdentityInfoRequest) as u64,
                size_of::<IdentityInfoRequest>() as u64,
                (&mut bad_response as *mut IdentityInfoResponse) as u64,
                size_of::<IdentityInfoResponse>() as u64,
            )
        };
        if is_error(result) || bad_response.header.status != STATUS_INVALID_ARGUMENT {
            fail("unsupported identity record version was not rejected");
        }
        negatives += 1;

        // Grant user 1000 read-only access to both volumes and activate that identity.
        if self.mount_grant(0, STORAGE_GRANT_ACTION_SET, 1000, STORAGE_MOUNT_READ_ONLY) != STATUS_OK
            || self.mount_grant(1, STORAGE_GRANT_ACTION_SET, 1000, STORAGE_MOUNT_READ_ONLY)
                != STATUS_OK
        {
            fail("read-only user grant failed");
        }
        let _ = self.bind_self(PRINCIPAL_ROLE_STANDARD, 1000);
        let (status, read_handle, size) = self.open_read(0, b"/write.dat");
        if status != STATUS_OK || size as usize != PERSISTED_BYTES {
            log_status("user read open status", status);
            fail("authorized user read open failed");
        }
        let (status, count, data) = self.read_chunk(read_handle, 0, 16);
        if status != STATUS_OK || count != 16 {
            fail("authorized user read failed");
        }
        Self::verify_pattern(0, &data[..16], "authorized user read data mismatch");
        if self.close(read_handle) != STATUS_OK {
            fail("authorized user read close failed");
        }
        let (status, nova_handle, size) = self.open_read(1, b"/write.dat");
        if status != STATUS_OK || size as usize != PERSISTED_BYTES {
            log_status("user NovaFS read open status", status);
            fail("authorized user NovaFS read open failed");
        }
        let (status, count, data) = self.read_chunk(nova_handle, 0, 16);
        if status != STATUS_OK || count != 16 {
            fail("authorized user NovaFS read failed");
        }
        Self::verify_pattern(0, &data[..16], "authorized user NovaFS read data mismatch");
        if self.close(nova_handle) != STATUS_OK {
            fail("authorized user NovaFS read close failed");
        }

        // A read-only grant refuses writes and flushes/unmounts.
        Self::expect_status(
            self.open_write(0, b"/identity-ro.dat", 1, 1).0,
            STATUS_PERMISSION,
            &mut negatives,
        );
        Self::expect_status(
            self.create(STORAGE_OP_CREATE, 0, b"/identity-ro.dat"),
            STATUS_PERMISSION,
            &mut negatives,
        );
        Self::expect_status(self.flush_volume(0), STATUS_PERMISSION, &mut negatives);
        Self::expect_status(self.unmount(0, 0), STATUS_PERMISSION, &mut negatives);
        Self::expect_status(
            self.unmount(0, STORAGE_UNMOUNT_FLAG_FORCE),
            STATUS_PERMISSION,
            &mut negatives,
        );
        Self::expect_status(self.flush_global(), STATUS_PERMISSION, &mut negatives);

        // Administrator upgrades user 1000 to read-write and grants user 1002 read-only.
        let _ = self.bind_self(PRINCIPAL_ROLE_ADMINISTRATOR, 1001);
        if self.mount_grant(0, STORAGE_GRANT_ACTION_SET, 1000, STORAGE_MOUNT_READ_WRITE)
            != STATUS_OK
            || self.mount_grant(0, STORAGE_GRANT_ACTION_SET, 1002, STORAGE_MOUNT_READ_ONLY)
                != STATUS_OK
        {
            fail("administrator grant update failed");
        }

        // Authorized user write access and volume flush with the write grant.
        let _ = self.bind_self(PRINCIPAL_ROLE_STANDARD, 1000);
        let (status, write_handle, size) = self.open_write(0, b"/identity-user.dat", 1, 1);
        if status != STATUS_OK || size != 0 {
            log_status("user write open status", status);
            fail("authorized user write open failed");
        }
        if self.write_chunk(write_handle, 0, 512) != STATUS_OK {
            fail("authorized user write failed");
        }
        if self.close(write_handle) != STATUS_OK {
            fail("authorized user write close failed");
        }
        let (status, verify_handle, size) = self.open_read(0, b"/identity-user.dat");
        if status != STATUS_OK || size != 512 {
            log_status("user write verify open status", status);
            fail("user write verify open failed");
        }
        let (status, count, data) = self.read_chunk(verify_handle, 0, 512);
        if status != STATUS_OK || count != 512 {
            fail("user write verify read failed");
        }
        Self::verify_pattern(0, &data[..512], "user write data mismatch");
        if self.close(verify_handle) != STATUS_OK {
            fail("user write verify close failed");
        }
        if self.flush_volume(0) != STATUS_OK {
            fail("authorized user volume flush failed");
        }
        let (status, foreign_handle, _) = self.open_read(0, b"/write.dat");
        if status != STATUS_OK {
            fail("user handle open for cross-user test failed");
        }

        // User 1002 is granted read-only first, then the grant is revoked.
        let _ = self.bind_self(PRINCIPAL_ROLE_STANDARD, 1002);
        Self::expect_status(
            self.read_chunk(foreign_handle, 0, 16).0,
            STATUS_PERMISSION,
            &mut negatives,
        );
        Self::expect_status(
            self.close(foreign_handle),
            STATUS_PERMISSION,
            &mut negatives,
        );
        let (status, read_handle, _) = self.open_read(0, b"/write.dat");
        if status != STATUS_OK {
            log_status("user 1002 read open status", status);
            fail("user 1002 read open failed");
        }
        if self.close(read_handle) != STATUS_OK {
            fail("user 1002 read close failed");
        }
        Self::expect_status(
            self.open_write(0, b"/identity-ro.dat", 1, 1).0,
            STATUS_PERMISSION,
            &mut negatives,
        );

        let _ = self.bind_self(PRINCIPAL_ROLE_ADMINISTRATOR, 1001);
        if self.mount_grant(0, STORAGE_GRANT_ACTION_REVOKE, 1002, 0) != STATUS_OK {
            fail("grant revocation failed");
        }
        let _ = self.bind_self(PRINCIPAL_ROLE_STANDARD, 1002);
        Self::expect_status(
            self.open_read(0, b"/write.dat").0,
            STATUS_PERMISSION,
            &mut negatives,
        );
        Self::expect_status(
            self.open_write(0, b"/identity-ro.dat", 1, 1).0,
            STATUS_PERMISSION,
            &mut negatives,
        );
        let hidden = self.volumes();
        if hidden.volumes[0].fs_type != 0 || hidden.volumes[1].fs_type != 0 {
            fail("revoked caller still saw volume details");
        }

        // A new session generation makes this process's old handles stale.
        let _ = self.bind_self(PRINCIPAL_ROLE_STANDARD, 1000);
        let (status, stale_handle, _) = self.open_read(0, b"/write.dat");
        if status != STATUS_OK {
            fail("stale-handle open failed");
        }
        let _ = self.bind_self(PRINCIPAL_ROLE_STANDARD, 1000);
        Self::expect_status(
            self.read_chunk(stale_handle, 0, 16).0,
            STATUS_STALE_HANDLE,
            &mut negatives,
        );
        Self::expect_status(
            self.close(stale_handle),
            STATUS_STALE_HANDLE,
            &mut negatives,
        );

        // Kernel revocation clears a user principal to Unauthenticated while
        // preserving the process instance; a later bind gets a new generation.
        let old = self.bind_self(PRINCIPAL_ROLE_STANDARD, 1000);
        let (status, revoked_handle, _) = self.open_read(0, b"/write.dat");
        if status != STATUS_OK || revoked_handle == 0 {
            fail("revoke fixture handle open failed");
        }
        let current = self.identity_info();
        let (status, generation) = self.identity_bind_raw(
            current.sender_pid,
            current.sender_instance,
            PRINCIPAL_ROLE_NONE,
            0,
            0,
            0,
            0,
            0,
        );
        if status != STATUS_OK || generation != 0 {
            log_status("identity revoke status", status);
            fail("identity revoke failed");
        }
        let revoked = self.identity_info();
        if revoked.principal_kind != PRINCIPAL_KIND_UNAUTHENTICATED
            || revoked.role != PRINCIPAL_ROLE_NONE
            || revoked.sender_pid != old.sender_pid
            || revoked.sender_instance != old.sender_instance
            || revoked.account_id != 0
            || revoked.uid != 0
            || revoked.gid != 0
            || revoked.session_id != 0
            || revoked.session_generation != 0
        {
            fail("revoked identity fields invalid");
        }
        Self::expect_status(
            self.stat(0, b"/write.dat").0,
            STATUS_PERMISSION,
            &mut negatives,
        );
        Self::expect_status(
            self.read_chunk(revoked_handle, 0, 16).0,
            STATUS_PERMISSION,
            &mut negatives,
        );
        Self::expect_status(
            self.close(revoked_handle),
            STATUS_PERMISSION,
            &mut negatives,
        );
        let (status, _) = self.identity_bind_raw(
            current.sender_pid,
            current.sender_instance,
            PRINCIPAL_ROLE_NONE,
            1,
            0,
            0,
            0,
            0,
        );
        Self::expect_status(status, STATUS_INVALID_ARGUMENT, &mut negatives);
        let (status, _) = self.identity_bind_raw(
            current.sender_pid,
            current.sender_instance,
            PRINCIPAL_ROLE_NONE,
            0,
            0,
            0,
            0,
            0,
        );
        Self::expect_status(status, STATUS_STALE_IDENTITY, &mut negatives);
        let rebound = self.bind_self(PRINCIPAL_ROLE_STANDARD, 1000);
        if rebound.session_generation <= old.session_generation
            || rebound.sender_instance != old.sender_instance
        {
            fail("revoked identity rebound with invalid generation");
        }
        Self::expect_status(
            self.read_chunk(revoked_handle, 0, 16).0,
            STATUS_STALE_HANDLE,
            &mut negatives,
        );
        Self::expect_status(
            self.close(revoked_handle),
            STATUS_STALE_HANDLE,
            &mut negatives,
        );

        // End as administrator 1001 with read-write grants on both volumes so
        // the existing force/clean unmount and admin enumeration tests run
        // through the authenticated administrator path.
        let _ = self.bind_self(PRINCIPAL_ROLE_ADMINISTRATOR, 1001);
        let (status, forced_handle, size) = self.open_write(0, b"/write.dat", 0, 0);
        if status != STATUS_OK || size as usize != PERSISTED_BYTES {
            log_status("admin forced-unmount handle status", status);
            fail("administrator handle open before forced unmount failed");
        }
        log_text(
            "[STORAGE-WRITE] identity auth=pass users=2 revoked=1 stale=rejected foreign=rejected invalid=rejected admin=ok negatives=",
        );
        log_number(u64::from(negatives));
        log_text(" principal_revoke=pass\n");
        forced_handle
    }

    fn normal_first_boot(&mut self, record0: &VolumeRecordReply, record1: &VolumeRecordReply) {
        self.accounts_bootstrap();
        let mut negatives = 0u32;

        // Path bounds: 65-byte component and 17 components are rejected.
        let long_component = b"/xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx";
        let deep_path = b"/a/a/a/a/a/a/a/a/a/a/a/a/a/a/a/a/a";
        let (status, _) = self.stat(0, long_component);
        Self::expect_status(status, STATUS_NAME_TOO_LONG, &mut negatives);
        let (status, _) = self.stat(0, deep_path);
        Self::expect_status(status, STATUS_NAME_TOO_LONG, &mut negatives);

        // Truncated record, wrong reserved bits and padded enumeration record.
        let sequence = self.next_sequence();
        let truncated = VolumeRecordRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUME_RECORD, sequence),
            volume_index: 0,
            reserved: 0,
        };
        let pointer = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() as u64 };
        unsafe {
            core::ptr::write_unaligned(pointer as *mut VolumeRecordRequest, truncated);
        }
        let (header, _) = self.call(pointer, 16);
        Self::expect_status(header.status, STATUS_INVALID_ARGUMENT, &mut negatives);

        let sequence = self.next_sequence();
        let reserved_record = VolumeRecordRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUME_RECORD, sequence),
            volume_index: 0,
            reserved: 1,
        };
        let (header, _) = self.call_record(&reserved_record);
        Self::expect_status(header.status, STATUS_INVALID_ARGUMENT, &mut negatives);

        let sequence = self.next_sequence();
        let reserved_flush = FlushVolumeRequest {
            header: StorageRequestHeader::new(STORAGE_OP_FLUSH_VOLUME, sequence),
            volume_index: 0,
            reserved: 1,
        };
        let (header, _) = self.call_record(&reserved_flush);
        Self::expect_status(header.status, STATUS_INVALID_ARGUMENT, &mut negatives);

        Self::expect_status(self.unmount(1, 2), STATUS_INVALID_ARGUMENT, &mut negatives);

        let sequence = self.next_sequence();
        let padded = VolumeEnumerateRequest {
            header: StorageRequestHeader::new(STORAGE_OP_VOLUME_ENUMERATE, sequence),
        };
        unsafe {
            core::ptr::write_unaligned(pointer as *mut VolumeEnumerateRequest, padded);
        }
        let (header, _) = self.call(pointer, size_of::<VolumeEnumerateRequest>() as u32 + 1);
        Self::expect_status(header.status, STATUS_INVALID_ARGUMENT, &mut negatives);

        let mut handles = [0u64; 2];
        let mut streams = 0u64;
        for volume in 0..2u32 {
            let (status, handle, size) = self.open_write(volume, b"/write.dat", 1, 1);
            if status != STATUS_OK || handle == 0 || size != 0 {
                log_status("open-write create status", status);
                fail("create write.dat failed");
            }
            let mut offset = 0usize;
            while offset < STREAM_BYTES {
                let chunk = (STREAM_BYTES - offset).min(4096);
                let status = self.write_chunk(handle, offset as u64, chunk);
                if status != STATUS_OK {
                    log_status("stream write status", status);
                    fail("streaming write failed");
                }
                offset += chunk;
            }
            let status = self.close(handle);
            if status != STATUS_OK {
                fail("close after streaming failed");
            }
            streams += 1;

            let (status, read_handle, size) = self.open_read(volume, b"/write.dat");
            if status != STATUS_OK || size as usize != STREAM_BYTES {
                log_status("reopen size status", status);
                fail("reopen after streaming failed or wrong size");
            }
            self.verify_stream(read_handle, STREAM_BYTES, "streaming readback mismatch");
            if self.close(read_handle) != STATUS_OK {
                fail("close after streaming readback failed");
            }

            let (status, append_handle, size) = self.open_write(volume, b"/write.dat", 0, 0);
            if status != STATUS_OK || size as usize != STREAM_BYTES {
                fail("reopen for append failed or wrong size");
            }
            let status = self.write_chunk(append_handle, STREAM_BYTES as u64, APPEND_BYTES);
            if status != STATUS_OK {
                log_status("append write status", status);
                fail("append write failed");
            }
            handles[volume as usize] = append_handle;
        }

        // Busy refusal with an open writable handle.
        Self::expect_status(self.unmount(0, 0), STATUS_BUSY, &mut negatives);

        // Successful per-volume and global flushes.
        let mut flushes = 0u64;
        if self.flush_volume(0) != STATUS_OK || self.flush_volume(1) != STATUS_OK {
            fail("per-volume flush failed");
        }
        flushes += 2;
        if self.flush_global() != STATUS_OK {
            fail("global flush failed");
        }
        flushes += 1;

        self.directory_continuation_tests(&mut negatives);

        // Opcode 23 must show live read-write mounts before unmount.
        self.partition_mounted_tests();

        // Close the System-owned streaming handles before changing principal.
        if self.close(handles[0]) != STATUS_OK || self.close(handles[1]) != STATUS_OK {
            fail("close before identity tests failed");
        }
        let forced_handle = self.identity_authorization_tests();

        // Forced unmount after write succeeds and invalidates handles. This
        // runs as authenticated administrator 1001 with explicit grants.
        if self.unmount(0, STORAGE_UNMOUNT_FLAG_FORCE) != STATUS_OK {
            fail("forced unmount after writes failed");
        }
        let (stale_read, _, _) = self.read_chunk(forced_handle, 0, 16);
        Self::expect_status(stale_read, STATUS_STALE_HANDLE, &mut negatives);
        Self::expect_status(
            self.close(forced_handle),
            STATUS_STALE_HANDLE,
            &mut negatives,
        );
        let (status, _) = self.volume_record(0);
        Self::expect_status(status, STATUS_NO_DEVICE, &mut negatives);

        // Clean unmount on volume 1; its streaming handle was already closed
        // before the identity tests and no volume 1 handle remains open.
        if self.unmount(1, 0) != STATUS_OK {
            fail("clean unmount after writes failed");
        }
        let (status, _) = self.stat(0, b"/write.dat");
        Self::expect_status(status, STATUS_NO_DEVICE, &mut negatives);

        let (status, enumerated) = self.volume_enumerate();
        if status != STATUS_OK || enumerated.count != 5 || enumerated.reserved != 0 {
            log_status("enumerate status", status);
            fail("volume enumeration failed or wrong count");
        }
        Self::verify_enumerate_entry(&enumerated.entries[0], record0, 0, "slot0");
        Self::verify_enumerate_entry(&enumerated.entries[1], record1, 0, "slot1");
        Self::verify_appended_enumerate(&enumerated);
        log_text("[STORAGE-WRITE] enumerate mounted=0 unmounted=2 appended=3\n");

        self.partition_tests();
        self.stats_tests();
        self.accounts_runtime_tests();
        self.queued_ipc_revocation_test();

        log_text("[STORAGE-WRITE] PASS volumes=2 streams=");
        log_number(streams);
        log_text(" bytes=");
        log_number((PERSISTED_BYTES * 2) as u64);
        log_text(" flushes=");
        log_number(flushes);
        log_text(" unmounts=2 faults=0 negatives=");
        log_number(u64::from(negatives));
        log_text("\n");
        log_text("[STORAGE-WRITE] storage write probe passed.\n");
    }

    fn normal_reboot_verify(&mut self, record0: &VolumeRecordReply, record1: &VolumeRecordReply) {
        let (status, enumerated) = self.volume_enumerate();
        if status != STATUS_OK || enumerated.count != 5 || enumerated.reserved != 0 {
            fail("reboot volume enumeration failed");
        }
        Self::verify_enumerate_entry(&enumerated.entries[0], record0, 1, "reboot-slot0");
        Self::verify_enumerate_entry(&enumerated.entries[1], record1, 1, "reboot-slot1");
        Self::verify_appended_enumerate(&enumerated);

        for volume in 0..2u32 {
            let (status, stat) = self.stat(volume, b"/write.dat");
            if status != STATUS_OK || stat.is_dir != 0 || stat.size as usize != PERSISTED_BYTES {
                log_status("reboot stat status", status);
                log_status("reboot stat size", stat.size as i32);
                fail("reboot stat mismatch");
            }
            let (status, handle, size) = self.open_read(volume, b"/write.dat");
            if status != STATUS_OK || size as usize != PERSISTED_BYTES {
                fail("reboot open failed or wrong size");
            }
            self.verify_stream(
                handle,
                PERSISTED_BYTES,
                "reboot persistence content mismatch",
            );
            if self.close(handle) != STATUS_OK {
                fail("reboot close failed");
            }
        }
        log_text("[STORAGE-WRITE] REBOOT volumes=2 files=2 bytes=");
        log_number((PERSISTED_BYTES * 2) as u64);
        log_text("\n");
        log_text("[STORAGE-WRITE] storage write probe passed.\n");
    }

    fn fault_boot(&mut self, record0: &VolumeRecordReply, record1: &VolumeRecordReply) {
        let mut failures = 0u32;

        // FAT32: open the seeded file without a metadata mutation, then let a
        // write fail at the device flush. The mount must stay dirty.
        let (status, handle, size) = self.open_write(0, b"/SEED.TXT", 0, 0);
        if status != STATUS_OK || handle == 0 || size != 4 {
            log_status("fault open seed status", status);
            fail("fault seed open failed");
        }
        Self::expect_status(self.write_chunk(handle, 4, 16), STATUS_IO, &mut failures);
        Self::expect_status(self.flush_volume(0), STATUS_IO, &mut failures);
        Self::expect_status(self.unmount(0, 0), STATUS_BUSY, &mut failures);
        Self::expect_status(
            self.unmount(0, STORAGE_UNMOUNT_FLAG_FORCE),
            STATUS_IO,
            &mut failures,
        );

        // The failed unmount must leave the mount record, file and handle live.
        let (status, current0) = self.volume_record(0);
        if status != STATUS_OK {
            fail("fault mount vanished after refused unmount");
        }
        Self::verify_record(&current0, FAT32_CODE, "fault-record0");
        let (status, stat) = self.stat(0, b"/SEED.TXT");
        if status != STATUS_OK || stat.size != 4 {
            fail("fault seed stat changed after failed write");
        }
        let (status, seed_handle, seed_size) = self.open_read(0, b"/SEED.TXT");
        if status != STATUS_OK || seed_size != 4 {
            fail("fault seed read open failed");
        }
        let (status, count, data) = self.read_chunk(seed_handle, 0, 4);
        if status != STATUS_OK || count != 4 || &data[..4] != b"seed" {
            fail("fault seed contents changed after failed write");
        }
        if self.close(seed_handle) != STATUS_OK {
            fail("fault seed read close failed");
        }

        // NovaFS: a clean flush fails, then a failed MKDIR leaves the mount
        // dirty. Forced unmount must fail twice and keep the directory handle.
        Self::expect_status(self.flush_volume(1), STATUS_IO, &mut failures);
        let (status, dir_handle) = self.open_dir(1, b"/");
        if status != STATUS_OK || dir_handle == 0 {
            fail("fault nova open-dir failed");
        }
        Self::expect_status(
            self.create(STORAGE_OP_MKDIR, 1, b"/dir"),
            STATUS_IO,
            &mut failures,
        );
        Self::expect_status(self.flush_volume(1), STATUS_IO, &mut failures);
        Self::expect_status(
            self.unmount(1, STORAGE_UNMOUNT_FLAG_FORCE),
            STATUS_IO,
            &mut failures,
        );
        let (status, current1) = self.volume_record(1);
        if status != STATUS_OK {
            fail("fault nova mount vanished after refused unmount");
        }
        Self::verify_record(&current1, NOVAFS_CODE, "fault-record1");
        if self.close_dir(dir_handle) != STATUS_OK {
            fail("fault directory handle invalidated by refused unmount");
        }
        Self::expect_status(self.unmount(1, 0), STATUS_IO, &mut failures);
        if self.close(handle) != STATUS_OK {
            fail("fault file handle invalidated by refused unmount");
        }

        // Global flush continues through both volumes and returns the error.
        Self::expect_status(self.flush_global(), STATUS_IO, &mut failures);

        let (status, after0) = self.volume_record(0);
        if status != STATUS_OK {
            fail("fault volume 0 not retained");
        }
        let (status, after1) = self.volume_record(1);
        if status != STATUS_OK {
            fail("fault volume 1 not retained");
        }
        Self::verify_record(&after0, FAT32_CODE, "fault-after0");
        Self::verify_record(&after1, NOVAFS_CODE, "fault-after1");

        let (status, enumerated) = self.volume_enumerate();
        if status != STATUS_OK || enumerated.count != 5 || enumerated.reserved != 0 {
            fail("fault volume enumeration failed");
        }
        Self::verify_enumerate_entry(&enumerated.entries[0], record0, 1, "fault-enum0");
        Self::verify_enumerate_entry(&enumerated.entries[1], record1, 1, "fault-enum1");
        Self::verify_appended_enumerate(&enumerated);
        log_text("[STORAGE-WRITE] FAULT retained=2 mounted=2 dirty=2\n");

        log_text(
            "[STORAGE-WRITE] FAULT volumes=2 failed_mutations=2 failed_flushes=4 refused_unmounts=3 negatives=",
        );
        log_number(u64::from(failures));
        log_text("\n");
        log_text("[STORAGE-WRITE] storage write probe passed.\n");
    }

    fn run(&mut self) {
        let volumes = self.volumes();
        log_text("[STORAGE-WRITE] volumes=");
        log_number(u64::from(volumes.count));
        log_text("\n");
        if volumes.count != 2 {
            fail("expected two volumes in fixture");
        }
        let (status, record0) = self.volume_record(0);
        if status != STATUS_OK {
            log_status("record0 status", status);
            fail("volume 0 record failed");
        }
        let (status, record1) = self.volume_record(1);
        if status != STATUS_OK {
            log_status("record1 status", status);
            fail("volume 1 record failed");
        }
        Self::verify_record(&record0, FAT32_CODE, "record0");
        Self::verify_record(&record1, NOVAFS_CODE, "record1");
        self.log_identities(&record0, &record1);

        if Self::label_contains_fault(&record0) {
            self.fault_boot(&record0, &record1);
            return;
        }
        let (status, _) = self.stat(0, b"/write.dat");
        if status == STATUS_OK {
            self.normal_reboot_verify(&record0, &record1);
            return;
        }
        if status != STATUS_NOT_FOUND {
            log_status("initial stat status", status);
            fail("unexpected initial stat result");
        }
        // Runtime dead-owner cleanup fixture: the first probe invocation on a
        // fresh disk creates a marker, leaves a directory handle open on volume
        // 1 and exits with status 42. The supervisor starts the probe again;
        // storage verifies the owner instance is dead, reaps the handle before
        // serving the next request, and the normal clean unmount succeeds.
        let (marker_status, _) = self.stat(1, b"/CLEANUP.MK");
        if marker_status == STATUS_OK {
            if self.remove_path(1, b"/CLEANUP.MK") != STATUS_OK {
                fail("cleanup marker removal failed");
            }
            log_text("[STORAGE-WRITE] cleanup fixture rerun after dead owner reaping\n");
        } else if marker_status == STATUS_NOT_FOUND {
            let (status, marker_handle, _) = self.open_write(1, b"/CLEANUP.MK", 1, 1);
            if status != STATUS_OK || marker_handle == 0 {
                fail("cleanup marker create failed");
            }
            if self.close(marker_handle) != STATUS_OK {
                fail("cleanup marker close failed");
            }
            let (status, _leaked_dir_handle) = self.open_dir(1, b"/");
            if status != STATUS_OK || _leaked_dir_handle == 0 {
                fail("cleanup fixture open dir failed");
            }
            // Bind a user principal, then explicitly close the last
            // IdentityAuthority handle while this process keeps running. The
            // kernel must immediately lower the live user principal and
            // reject a second close, proving the explicit-close fail-closed
            // path rather than only process teardown.
            let bound = self.bind_self(PRINCIPAL_ROLE_STANDARD, 1000);
            let close_status = self.close_authority_handle();
            if close_status != STATUS_OK {
                log_status("authority handle close status", close_status);
                fail("authority handle close failed");
            }
            let lowered = self.identity_info();
            if lowered.principal_kind != PRINCIPAL_KIND_UNAUTHENTICATED
                || lowered.role != PRINCIPAL_ROLE_NONE
                || lowered.sender_pid != bound.sender_pid
                || lowered.sender_instance != bound.sender_instance
                || lowered.account_id != 0
                || lowered.uid != 0
                || lowered.gid != 0
                || lowered.session_id != 0
                || lowered.session_generation != 0
            {
                fail("closing the last authority handle did not lower the user principal");
            }
            let (status, _) = self.volume_record(0);
            if status != STATUS_PERMISSION {
                log_status("revoked volume record status", status);
                fail("storage did not fail closed after the authority handle closed");
            }
            let repeat = self.close_authority_handle();
            if repeat != STATUS_STALE_HANDLE {
                log_status("authority handle second close status", repeat);
                fail("second close of the authority handle was not stale");
            }
            log_text("[STORAGE-WRITE] authority handle close revoke=pass\n");
            log_text("[STORAGE-WRITE] cleanup fixture revoked user; exiting\n");
            exit_process(42);
        } else {
            log_status("cleanup marker stat status", marker_status);
            fail("unexpected cleanup marker stat result");
        }
        self.normal_first_boot(&record0, &record1);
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
