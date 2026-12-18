//! Trusted ring-3 audio service.
//!
//! This freestanding program owns the kernel-granted `AudioDevice` handle
//! (slot 1, `0x0001_0001`), talks to the storage service through its
//! endpoint (slot 2, `0x0001_0002`) and serves control requests on its
//! receive endpoint (slot 3, `0x0001_0003`). It queries ABI call 38 for real
//! HDA readiness, gates every playback on that readiness, reads the canonical
//! startup WAV with ABI calls 45/46 in bounded chunks (never claiming success
//! for a WAV parse alone), applies volume/mute policy, and only logs playback
//! success after the kernel accepted every PCM byte. Audio absence or failure
//! is reported honestly and never blocks startup.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::size_of;
use core::panic::PanicInfo;
use core::slice;

use nova_syscall::storage::{
    CloseFileReply, CloseFileRequest, MAX_STORAGE_PATH_BYTES, MountInfoReply, MountInfoRequest,
    OpenFileReply, OpenFileRequest, ReadFileReply, ReadFileRequest, STORAGE_OP_CLOSE,
    STORAGE_OP_MOUNT_INFO, STORAGE_OP_OPEN, STORAGE_OP_READ, STORAGE_OP_VOLUMES,
    StorageReplyHeader, StorageRequestHeader, VolumesReply, VolumesRequest,
};
use nova_syscall::{
    ABI_RECORD_VERSION, HandleTransfer, IpcCallRequest, IpcCallResponse, IpcReceiveRequest,
    IpcReceiveResponse, IpcReplyRequest, IpcReplyResponse, MAX_IPC_PAYLOAD_BYTES,
    MAX_STORAGE_VOLUMES, MAX_TRANSFER_HANDLES, RecordHeader, ResponseHeader,
    ERROR_ARGUMENT, ERROR_FAULT, ERROR_INVALID, ERROR_PERMISSION, ERROR_STATE,
    STATUS_BUSY, STATUS_INVALID_ARGUMENT, STATUS_IO, STATUS_NO_DEVICE, STATUS_NOT_SUPPORTED,
    STATUS_OK, STATUS_STATE, SYS_EXIT, SYS_IPC_CALL, SYS_IPC_RECEIVE, SYS_IPC_REPLY,
    SYS_UPTIME_INFO, SYS_WRITE, SYS_YIELD, UPTIME_INFO_BYTES, UptimeInfo, is_error,
};

const AUDIO_DEVICE_HANDLE: u64 = 0x0001_0001;
const STORAGE_HANDLE: u64 = 0x0001_0002;
const ENDPOINT_HANDLE: u64 = 0x0001_0003;

// Additive ABI calls 38-39 and 45-46 (Wave 2 integration spec).
const SYS_AUDIO_INFO: u64 = 38;
const SYS_AUDIO_WRITE: u64 = 39;
const SYS_ASSET_INFO: u64 = 45;
const SYS_ASSET_READ: u64 = 46;

const ASSET_ID_STARTUP_CHIME: u32 = 1;
const STORAGE_FS_FAT32: u32 = 3;
const STORAGE_FS_NOVAFS: u32 = 4;
const STARTUP_CHIME_PERCENT: u32 = 40;
const MAX_AUDIO_CHUNK: usize = 4096;
const MAX_WAV_PREFIX: usize = 4096;

const CTRL_MAGIC: u32 = 0x4156_4F4E; // "NOVA"
const CTRL_VERSION: u32 = 1;
const CTRL_OP_STATUS: u32 = 1;
const CTRL_OP_STOP: u32 = 2;
const CTRL_OP_SET_VOLUME: u32 = 3;
const CTRL_OP_MUTE: u32 = 4;
const CTRL_OP_PLAY_CHIME: u32 = 5;
const CTRL_OP_PLAY_TEST_TONE: u32 = 6;

const TEST_TONE_FRAMES: usize = 12_000; // 0.25 s at 48 kHz.
const TEST_TONE_PHASE_STEP: u32 = 38_439; // 440 Hz with a 64-entry table.

const SINE_TABLE: [i16; 64] = [
    0, 1176, 2341, 3483, 4592, 5657, 6667, 7613, 8485, 9276, 9978, 10583, 11087, 11483, 11769,
    11942, 12000, 11942, 11769, 11483, 11087, 10583, 9978, 9276, 8485, 7613, 6667, 5657, 4592,
    3483, 2341, 1176, 0, -1176, -2341, -3483, -4592, -5657, -6667, -7613, -8485, -9276, -9978,
    -10583, -11087, -11483, -11769, -11942, -12000, -11942, -11769, -11483, -11087, -10583, -9978,
    -9276, -8485, -7613, -6667, -5657, -4592, -3483, -2341, -1176,
];

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioInfoRequest {
    header: RecordHeader,
    device_handle: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioInfoResponse {
    header: ResponseHeader,
    ready: u32,
    status_code: u32,
    sample_rate: u32,
    channels: u32,
    max_chunk_bytes: u32,
    queued_bytes: u32,
    reserved: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioWriteRequest {
    header: RecordHeader,
    device_handle: u64,
    data_ptr: u64,
    data_len: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioWriteResponse {
    header: ResponseHeader,
    bytes_accepted: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AssetInfoRequest {
    header: RecordHeader,
    asset_id: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AssetInfoResponse {
    header: ResponseHeader,
    size: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AssetReadRequest {
    header: RecordHeader,
    asset_id: u32,
    reserved: u32,
    offset: u32,
    length: u32,
    buffer_ptr: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AssetReadResponse {
    header: ResponseHeader,
    bytes_read: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ControlRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    arg: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ControlReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    value: u32,
    extra: [u32; 4],
}

static mut WAV_BUFFER: [u8; MAX_AUDIO_CHUNK] = [0; MAX_AUDIO_CHUNK];
static mut TONE_BUFFER: [u8; MAX_AUDIO_CHUNK] = [0; MAX_AUDIO_CHUNK];
static mut CTRL_BUFFER: [u8; 512] = [0; 512];
static mut STORAGE_SEQUENCE: u32 = 1;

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

/// Safety: only used for `repr(C)` plain-data ABI records.
fn zeroed<T>() -> T {
    unsafe { core::mem::zeroed() }
}

fn read_unaligned<T: Copy>(bytes: &[u8]) -> Option<T> {
    if bytes.len() != size_of::<T>() {
        return None;
    }
    // Safety: the exact length was checked and every caller passes plain data.
    Some(unsafe { core::ptr::read_unaligned(bytes.as_ptr().cast::<T>()) })
}

fn write_bytes(bytes: &[u8]) {
    let mut offset = 0usize;
    while offset < bytes.len() {
        let length = (bytes.len() - offset).min(256);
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
    log_text("[AUDIO] PANIC: audio service aborted\n");
    exit_process(71)
}

fn yield_now() {
    let _ = unsafe { syscall4(SYS_YIELD, 0, 0, 0, 0) };
}

struct Line {
    buf: [u8; 192],
    len: usize,
}

impl Line {
    fn new() -> Self {
        Self {
            buf: [0; 192],
            len: 0,
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        let room = self.buf.len().saturating_sub(self.len);
        let count = bytes.len().min(room);
        self.buf[self.len..self.len + count].copy_from_slice(&bytes[..count]);
        self.len += count;
    }

    fn num(&mut self, mut value: u64) {
        let mut digits = [0u8; 20];
        let mut start = digits.len();
        if value == 0 {
            start -= 1;
            digits[start] = b'0';
        } else {
            while value > 0 {
                start -= 1;
                digits[start] = b'0' + (value % 10) as u8;
                value /= 10;
            }
        }
        self.push(&digits[start..]);
    }

    fn finish(&self) {
        write_bytes(&self.buf[..self.len]);
    }
}

fn now_ms() -> Option<u64> {
    let mut uptime: UptimeInfo = zeroed();
    let result = unsafe {
        syscall4(
            SYS_UPTIME_INFO,
            (&mut uptime as *mut UptimeInfo) as u64,
            UPTIME_INFO_BYTES,
            0,
            0,
        )
    };
    if is_error(result) || result != 0 || uptime.available == 0 {
        return None;
    }
    Some(
        uptime
            .seconds
            .saturating_mul(1000)
            .saturating_add(u64::from(uptime.subsecond_millis)),
    )
}

struct AudioState {
    ready: bool,
    status_code: u32,
    sample_rate: u32,
    channels: u32,
    max_chunk_bytes: u32,
    master_volume: u8,
    muted: bool,
    frames_played: u64,
    bytes_played: u64,
}

impl AudioState {
    fn new() -> Self {
        Self {
            ready: false,
            status_code: STATUS_NOT_SUPPORTED as u32,
            sample_rate: 0,
            channels: 0,
            max_chunk_bytes: 0,
            master_volume: 100,
            muted: false,
            frames_played: 0,
            bytes_played: 0,
        }
    }
}

fn query_audio_info() -> Option<AudioInfoResponse> {
    let request = AudioInfoRequest {
        header: RecordHeader::new(size_of::<AudioInfoRequest>() as u32),
        device_handle: AUDIO_DEVICE_HANDLE,
    };
    let mut response: AudioInfoResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_AUDIO_INFO,
            (&request as *const AudioInfoRequest) as u64,
            size_of::<AudioInfoRequest>() as u64,
            (&mut response as *mut AudioInfoResponse) as u64,
            size_of::<AudioInfoResponse>() as u64,
        )
    };
    if is_error(result) || response.header.version != ABI_RECORD_VERSION {
        return None;
    }
    if response.header.status != STATUS_OK {
        return None;
    }
    Some(response)
}

fn audio_write(data: &[u8]) -> Result<u32, i32> {
    if data.is_empty() || data.len() > MAX_AUDIO_CHUNK {
        return Err(STATUS_INVALID_ARGUMENT);
    }
    let request = AudioWriteRequest {
        header: RecordHeader::new(size_of::<AudioWriteRequest>() as u32),
        device_handle: AUDIO_DEVICE_HANDLE,
        data_ptr: data.as_ptr() as u64,
        data_len: data.len() as u32,
        reserved: 0,
    };
    let mut response: AudioWriteResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_AUDIO_WRITE,
            (&request as *const AudioWriteRequest) as u64,
            size_of::<AudioWriteRequest>() as u64,
            (&mut response as *mut AudioWriteResponse) as u64,
            size_of::<AudioWriteResponse>() as u64,
        )
    };
    if is_error(result) || response.header.version != ABI_RECORD_VERSION {
        return Err(STATUS_IO);
    }
    if response.header.status != STATUS_OK {
        return Err(response.header.status);
    }
    if response.bytes_accepted as usize > data.len() {
        return Err(STATUS_IO);
    }
    Ok(response.bytes_accepted)
}

fn asset_info(asset_id: u32) -> Option<u32> {
    let request = AssetInfoRequest {
        header: RecordHeader::new(size_of::<AssetInfoRequest>() as u32),
        asset_id,
        reserved: 0,
    };
    let mut response: AssetInfoResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_ASSET_INFO,
            (&request as *const AssetInfoRequest) as u64,
            size_of::<AssetInfoRequest>() as u64,
            (&mut response as *mut AssetInfoResponse) as u64,
            size_of::<AssetInfoResponse>() as u64,
        )
    };
    if is_error(result)
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
    {
        return None;
    }
    Some(response.size)
}

fn asset_read(asset_id: u32, offset: u32, buffer: &mut [u8]) -> Option<usize> {
    if buffer.is_empty() || buffer.len() > MAX_AUDIO_CHUNK {
        return None;
    }
    let request = AssetReadRequest {
        header: RecordHeader::new(size_of::<AssetReadRequest>() as u32),
        asset_id,
        reserved: 0,
        offset,
        length: buffer.len() as u32,
        buffer_ptr: buffer.as_mut_ptr() as u64,
    };
    let mut response: AssetReadResponse = zeroed();
    let result = unsafe {
        syscall4(
            SYS_ASSET_READ,
            (&request as *const AssetReadRequest) as u64,
            size_of::<AssetReadRequest>() as u64,
            (&mut response as *mut AssetReadResponse) as u64,
            size_of::<AssetReadResponse>() as u64,
        )
    };
    if is_error(result)
        || response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
    {
        return None;
    }
    let count = response.bytes_read as usize;
    if count > buffer.len() {
        return None;
    }
    Some(count)
}

fn next_storage_sequence() -> u32 {
    // Safety: single service task owns the static sequence counter.
    unsafe {
        let value = STORAGE_SEQUENCE;
        STORAGE_SEQUENCE = STORAGE_SEQUENCE.wrapping_add(1).max(1);
        value
    }
}

const fn syscall_error_status(result: u64) -> i32 {
    if result == ERROR_INVALID || result == ERROR_ARGUMENT {
        1
    } else if result == ERROR_FAULT {
        2
    } else if result == ERROR_PERMISSION {
        3
    } else if result == ERROR_STATE {
        4
    } else {
        18
    }
}

fn storage_call<T: Copy>(request: &T, reply: &mut [u8; 512]) -> Option<usize> {
    let call = IpcCallRequest {
        header: RecordHeader::new(size_of::<IpcCallRequest>() as u32),
        flags: 0,
        handle_count: 0,
        endpoint_handle: STORAGE_HANDLE,
        payload_ptr: request as *const T as u64,
        payload_len: size_of::<T>() as u32,
        reserved: 0,
        timeout_ticks: 300,
        transfers: [HandleTransfer {
            handle: 0,
            rights: 0,
            reserved: 0,
        }; MAX_TRANSFER_HANDLES],
        reply_ptr: reply.as_mut_ptr() as u64,
        reply_capacity: reply.len() as u32,
        reserved2: 0,
    };
    let mut attempts = 0u32;
    loop {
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
        let status = if is_error(result) {
            syscall_error_status(result)
        } else {
            response.header.status
        };
        if (status == STATUS_BUSY || status == STATUS_STATE) && attempts < 400 {
            attempts += 1;
            yield_now();
            continue;
        }
        if is_error(result)
            || response.header.version != ABI_RECORD_VERSION
            || response.header.status != STATUS_OK
        {
            return None;
        }
        let length = response.reply_len as usize;
        if length == 0 || length > reply.len() {
            return None;
        }
        return Some(length);
    }
}

fn storage_reply_ok(bytes: &[u8], sequence: u32) -> bool {
    let Some(header) = read_unaligned::<StorageReplyHeader>(bytes) else {
        return false;
    };
    header.version == ABI_RECORD_VERSION
        && header.sequence == sequence
        && header.status == STATUS_OK
}

fn read_startup_sound_setting() -> bool {
    let mut reply = [0u8; 512];
    let volumes_sequence = next_storage_sequence();
    let volumes_request = VolumesRequest {
        header: StorageRequestHeader::new(STORAGE_OP_VOLUMES, volumes_sequence),
    };
    let Some(length) = storage_call(&volumes_request, &mut reply) else {
        return false;
    };
    if length < size_of::<VolumesReply>() || !storage_reply_ok(&reply[..16], volumes_sequence) {
        return false;
    }
    let Some(volumes) = read_unaligned::<VolumesReply>(&reply[..size_of::<VolumesReply>()]) else {
        return false;
    };
    if volumes.header.status != STATUS_OK || volumes.header.sequence != volumes_sequence {
        return false;
    }
    let count = (volumes.count as usize).min(MAX_STORAGE_VOLUMES);

    let path = b"/system/startup-sound";
    let mut volume_index = 0usize;
    while volume_index < count {
        let mount_sequence = next_storage_sequence();
        let mount_request = MountInfoRequest {
            header: StorageRequestHeader::new(STORAGE_OP_MOUNT_INFO, mount_sequence),
            volume_index: volume_index as u32,
            reserved: 0,
        };
        let mut mount_reply = [0u8; 512];
        let Some(mount_len) = storage_call(&mount_request, &mut mount_reply) else {
            volume_index += 1;
            continue;
        };
        if mount_len < size_of::<MountInfoReply>()
            || !storage_reply_ok(&mount_reply[..16], mount_sequence)
        {
            volume_index += 1;
            continue;
        }
        let Some(mount) =
            read_unaligned::<MountInfoReply>(&mount_reply[..size_of::<MountInfoReply>()])
        else {
            volume_index += 1;
            continue;
        };
        if mount.fs_type != STORAGE_FS_FAT32 && mount.fs_type != STORAGE_FS_NOVAFS {
            volume_index += 1;
            continue;
        }

        let open_sequence = next_storage_sequence();
        let mut open_request = OpenFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_OPEN, open_sequence),
            volume_index: volume_index as u32,
            path_len: path.len() as u32,
            path: [0; MAX_STORAGE_PATH_BYTES],
        };
        open_request.path[..path.len()].copy_from_slice(path);
        let mut open_reply = [0u8; 512];
        let Some(open_len) = storage_call(&open_request, &mut open_reply) else {
            volume_index += 1;
            continue;
        };
        if open_len < size_of::<OpenFileReply>()
            || !storage_reply_ok(&open_reply[..16], open_sequence)
        {
            // The setting is absent on this volume; keep searching.
            volume_index += 1;
            continue;
        }
        let Some(opened) =
            read_unaligned::<OpenFileReply>(&open_reply[..size_of::<OpenFileReply>()])
        else {
            volume_index += 1;
            continue;
        };
        if opened.header.status != STATUS_OK || opened.header.sequence != open_sequence {
            volume_index += 1;
            continue;
        }

        let read_sequence = next_storage_sequence();
        let read_request = ReadFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_READ, read_sequence),
            file_handle: opened.file_handle,
            offset: 0,
            max_len: 64,
            reserved: 0,
        };
        let mut read_reply = [0u8; 512];
        let read_result = storage_call(&read_request, &mut read_reply);
        let enabled = if let Some(read_len) = read_result {
            if read_len >= size_of::<ReadFileReply>()
                && storage_reply_ok(&read_reply[..16], read_sequence)
                && let Some(data_reply) =
                    read_unaligned::<ReadFileReply>(&read_reply[..size_of::<ReadFileReply>()])
                && data_reply.header.status == STATUS_OK
                && data_reply.header.sequence == read_sequence
            {
                let data_len = (data_reply.data_len as usize).min(64);
                trimmed_equals_enabled(&data_reply.data[..data_len])
            } else {
                false
            }
        } else {
            false
        };

        let close_sequence = next_storage_sequence();
        let close_request = CloseFileRequest {
            header: StorageRequestHeader::new(STORAGE_OP_CLOSE, close_sequence),
            file_handle: opened.file_handle,
        };
        let mut close_reply = [0u8; 512];
        let _ = storage_call(&close_request, &mut close_reply);
        let _ = size_of::<CloseFileReply>();
        return enabled;
    }
    false
}

fn trimmed_equals_enabled(bytes: &[u8]) -> bool {
    let mut start = 0usize;
    let mut end = bytes.len();
    while start < end && matches!(bytes[start], b' ' | b'\t' | b'\r' | b'\n') {
        start += 1;
    }
    while end > start && matches!(bytes[end - 1], b' ' | b'\t' | b'\r' | b'\n') {
        end -= 1;
    }
    &bytes[start..end] == b"enabled=1"
}

struct WavHeader {
    data_offset: usize,
    data_len: usize,
}

fn parse_wav_header(prefix: &[u8], total_size: usize) -> Option<WavHeader> {
    if prefix.len() < 12 || &prefix[0..4] != b"RIFF" || &prefix[8..12] != b"WAVE" {
        return None;
    }
    let riff_size = u32::from_le_bytes([prefix[4], prefix[5], prefix[6], prefix[7]]) as usize;
    if riff_size.checked_add(8)? != total_size {
        return None;
    }
    let mut offset = 12usize;
    let mut format_seen = false;
    let mut data: Option<(usize, usize)> = None;
    while offset + 8 <= prefix.len() {
        let id = &prefix[offset..offset + 4];
        let chunk_size = u32::from_le_bytes([
            prefix[offset + 4],
            prefix[offset + 5],
            prefix[offset + 6],
            prefix[offset + 7],
        ]) as usize;
        let body = offset + 8;
        let end = body.checked_add(chunk_size)?;
        if end > total_size {
            return None;
        }
        if id == b"fmt " {
            if format_seen || chunk_size < 16 || end > prefix.len() {
                return None;
            }
            let tag = u16::from_le_bytes([prefix[body], prefix[body + 1]]);
            let channels = u16::from_le_bytes([prefix[body + 2], prefix[body + 3]]);
            let rate = u32::from_le_bytes([
                prefix[body + 4],
                prefix[body + 5],
                prefix[body + 6],
                prefix[body + 7],
            ]);
            let byte_rate = u32::from_le_bytes([
                prefix[body + 8],
                prefix[body + 9],
                prefix[body + 10],
                prefix[body + 11],
            ]);
            let block_align = u16::from_le_bytes([prefix[body + 12], prefix[body + 13]]);
            let bits = u16::from_le_bytes([prefix[body + 14], prefix[body + 15]]);
            if tag != 1
                || channels != 2
                || rate != 48_000
                || byte_rate != 192_000
                || block_align != 4
                || bits != 16
            {
                return None;
            }
            format_seen = true;
        } else if id == b"data" {
            if data.is_some() {
                return None;
            }
            data = Some((body, chunk_size));
        }
        let pad = chunk_size & 1;
        offset = end.checked_add(pad)?;
    }
    if !format_seen {
        return None;
    }
    let (data_offset, data_len) = data?;
    if data_len == 0 || data_len % 4 != 0 || data_offset.checked_add(data_len)? != total_size {
        return None;
    }
    Some(WavHeader {
        data_offset,
        data_len,
    })
}

fn scale_pcm16_in_place(bytes: &mut [u8], gain_percent: u32) {
    let gain = gain_percent.min(100) as i32;
    let mut index = 0usize;
    while index + 1 < bytes.len() {
        let sample = i16::from_le_bytes([bytes[index], bytes[index + 1]]);
        let scaled = (i32::from(sample) * gain / 100) as i16;
        let encoded = scaled.to_le_bytes();
        bytes[index] = encoded[0];
        bytes[index + 1] = encoded[1];
        index += 2;
    }
}

fn submit_pcm(state: &mut AudioState, data: &[u8], play_start: Option<u64>) -> bool {
    let mut sent = 0usize;
    let mut spins = 0u32;
    while sent < data.len() {
        match audio_write(&data[sent..]) {
            Ok(accepted) if accepted > 0 => {
                let count = accepted as usize;
                if count > data.len() - sent {
                    return false;
                }
                sent += count;
                state.bytes_played = state.bytes_played.saturating_add(count as u64);
                spins = 0;
            }
            Ok(_) => {
                spins = spins.saturating_add(1);
                if spins > 100_000 {
                    return false;
                }
                if let (Some(start), Some(now)) = (play_start, now_ms()) {
                    if now.saturating_sub(start) > 20_000 {
                        return false;
                    }
                }
                yield_now();
            }
            Err(_) => return false,
        }
    }
    true
}

fn play_chime(state: &mut AudioState, announce: bool) -> bool {
    if !state.ready {
        return false;
    }
    if state.muted || state.master_volume == 0 {
        if announce {
            log_text("[AUDIO] Startup chime skipped (muted or zero volume)\n");
        }
        return false;
    }
    let Some(total_size) = asset_info(ASSET_ID_STARTUP_CHIME) else {
        log_text("[AUDIO] Startup chime failed: canonical asset unavailable\n");
        return false;
    };
    let total_size = total_size as usize;
    if !(1_900_000..=2_000_000).contains(&total_size) {
        log_text("[AUDIO] Startup chime failed: asset length out of range\n");
        return false;
    }
    let prefix_len = total_size.min(MAX_WAV_PREFIX);
    let prefix = unsafe {
        slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(WAV_BUFFER).cast::<u8>(),
            MAX_AUDIO_CHUNK,
        )
    };
    let Some(read) = asset_read(ASSET_ID_STARTUP_CHIME, 0, &mut prefix[..prefix_len]) else {
        log_text("[AUDIO] Startup chime failed: asset read failed\n");
        return false;
    };
    if read != prefix_len {
        log_text("[AUDIO] Startup chime failed: short asset read\n");
        return false;
    }
    let Some(header) = parse_wav_header(&prefix[..read], total_size) else {
        log_text("[AUDIO] Startup chime failed: invalid canonical WAV header\n");
        return false;
    };
    let frames = header.data_len / 4;
    if !(470_400..=489_600).contains(&frames) {
        log_text("[AUDIO] Startup chime failed: duration out of range\n");
        return false;
    }
    let gain = STARTUP_CHIME_PERCENT * u32::from(state.master_volume) / 100;
    let chunk_limit = (state.max_chunk_bytes as usize)
        .min(MAX_AUDIO_CHUNK)
        .min(4096)
        & !3usize;
    if chunk_limit < 4 {
        log_text("[AUDIO] Startup chime failed: invalid device chunk limit\n");
        return false;
    }
    let start_ms = now_ms();
    let mut offset = header.data_offset;
    let mut remaining = header.data_len;
    while remaining > 0 {
        let chunk_len = remaining.min(chunk_limit);
        let buffer = unsafe {
            slice::from_raw_parts_mut(
                core::ptr::addr_of_mut!(WAV_BUFFER).cast::<u8>(),
                MAX_AUDIO_CHUNK,
            )
        };
        let Some(got) = asset_read(
            ASSET_ID_STARTUP_CHIME,
            offset as u32,
            &mut buffer[..chunk_len],
        ) else {
            log_text("[AUDIO] Startup chime failed: mid-stream asset read failed\n");
            return false;
        };
        if got != chunk_len {
            log_text("[AUDIO] Startup chime failed: short mid-stream asset read\n");
            return false;
        }
        scale_pcm16_in_place(&mut buffer[..chunk_len], gain);
        if !submit_pcm(state, &buffer[..chunk_len], start_ms) {
            log_text("[AUDIO] Startup chime failed: kernel did not accept all PCM data\n");
            return false;
        }
        offset += chunk_len;
        remaining -= chunk_len;
    }
    state.frames_played = state.frames_played.saturating_add(frames as u64);
    if announce {
        let mut line = Line::new();
        line.push(b"[AUDIO] Startup chime played: frames=");
        line.num(frames as u64);
        line.push(b" bytes=");
        line.num(header.data_len as u64);
        line.push(b"\n");
        line.finish();
        log_text("[AUDIO] playback complete\n");
    }
    true
}

fn play_test_tone(state: &mut AudioState) -> bool {
    if !state.ready || state.muted || state.master_volume == 0 {
        return false;
    }
    let gain = u32::from(state.master_volume).min(100);
    let start_ms = now_ms();
    let mut phase: u32 = 0;
    let mut remaining = TEST_TONE_FRAMES;
    let chunk_frames = MAX_AUDIO_CHUNK / 4; // 1024 stereo frames per 4096-byte chunk.
    while remaining > 0 {
        let frames = remaining.min(chunk_frames);
        let buffer = unsafe {
            slice::from_raw_parts_mut(
                core::ptr::addr_of_mut!(TONE_BUFFER).cast::<u8>(),
                MAX_AUDIO_CHUNK,
            )
        };
        let mut offset = 0usize;
        let mut frame = 0usize;
        while frame < frames {
            let table_index = ((phase >> 16) & 63) as usize;
            let sample = i32::from(SINE_TABLE[table_index]) * gain as i32 / 100;
            let sample = sample.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            let bytes = sample.to_le_bytes();
            buffer[offset] = bytes[0];
            buffer[offset + 1] = bytes[1];
            buffer[offset + 2] = bytes[0];
            buffer[offset + 3] = bytes[1];
            offset += 4;
            phase = phase.wrapping_add(TEST_TONE_PHASE_STEP);
            frame += 1;
        }
        if !submit_pcm(state, &buffer[..offset], start_ms) {
            log_text("[AUDIO] Test tone failed: kernel did not accept all PCM data\n");
            return false;
        }
        remaining -= frames;
    }
    state.frames_played = state.frames_played.saturating_add(TEST_TONE_FRAMES as u64);
    let mut line = Line::new();
    line.push(b"[AUDIO] Test tone played: frames=");
    line.num(TEST_TONE_FRAMES as u64);
    line.push(b" bytes=");
    line.num((TEST_TONE_FRAMES * 4) as u64);
    line.push(b"\n");
    line.finish();
    true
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

fn reply_control(reply_handle: u64, reply: &ControlReply) {
    // Safety: ControlReply is a repr(C) plain-data record.
    let bytes = unsafe {
        slice::from_raw_parts(
            (reply as *const ControlReply).cast::<u8>(),
            size_of::<ControlReply>(),
        )
    };
    let _ = reply_bytes(reply_handle, bytes);
}

fn control_loop(state: &mut AudioState) -> ! {
    loop {
        let request = IpcReceiveRequest {
            header: RecordHeader::new(size_of::<IpcReceiveRequest>() as u32),
            flags: 0,
            reserved: 0,
            endpoint_handle: ENDPOINT_HANDLE,
            payload_ptr: core::ptr::addr_of_mut!(CTRL_BUFFER).cast::<u8>() as u64,
            payload_len: 512,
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
            log_text("[AUDIO] Control receive failed; exiting.\n");
            exit_process(72);
        }
        if response.header.version != ABI_RECORD_VERSION
            || response.header.status != STATUS_OK
            || response.reply_handle == 0
        {
            continue;
        }
        let payload_len = (response.payload_len as usize).min(512);
        let request_bytes = unsafe {
            slice::from_raw_parts(core::ptr::addr_of!(CTRL_BUFFER).cast::<u8>(), payload_len)
        };
        let control = read_unaligned::<ControlRequest>(request_bytes);
        let mut reply = ControlReply {
            magic: CTRL_MAGIC,
            version: CTRL_VERSION,
            opcode: control.map(|value| value.opcode).unwrap_or(0),
            sequence: control.map(|value| value.sequence).unwrap_or(0),
            status: STATUS_INVALID_ARGUMENT,
            value: 0,
            extra: [0; 4],
        };
        if let Some(control) = control {
            if control.magic == CTRL_MAGIC && control.version == CTRL_VERSION && control.flags == 0
            {
                match control.opcode {
                    CTRL_OP_STATUS => {
                        reply.status = STATUS_OK;
                        reply.value = state.status_code;
                        reply.extra = [
                            u32::from(state.ready),
                            u32::from(state.master_volume),
                            u32::from(state.muted),
                            state.frames_played as u32,
                        ];
                    }
                    CTRL_OP_STOP => {
                        reply.status = STATUS_OK;
                        reply_control(response.reply_handle, &reply);
                        log_text("[AUDIO] Stopped cleanly.\n");
                        exit_process(0);
                    }
                    CTRL_OP_SET_VOLUME => {
                        if control.arg <= 100 {
                            state.master_volume = control.arg as u8;
                            reply.status = STATUS_OK;
                            reply.value = control.arg;
                        }
                    }
                    CTRL_OP_MUTE => {
                        if control.arg <= 1 {
                            state.muted = control.arg == 1;
                            reply.status = STATUS_OK;
                            reply.value = control.arg;
                        }
                    }
                    CTRL_OP_PLAY_CHIME => {
                        if !state.ready {
                            reply.status = STATUS_NO_DEVICE;
                        } else if play_chime(state, false) {
                            reply.status = STATUS_OK;
                            reply.value = state.frames_played as u32;
                        } else {
                            reply.status = STATUS_STATE;
                        }
                    }
                    CTRL_OP_PLAY_TEST_TONE => {
                        if !state.ready {
                            reply.status = STATUS_NO_DEVICE;
                        } else if play_test_tone(state) {
                            reply.status = STATUS_OK;
                            reply.value = state.frames_played as u32;
                        } else {
                            reply.status = STATUS_STATE;
                        }
                    }
                    _ => {}
                }
            }
        }
        reply_control(response.reply_handle, &reply);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[AUDIO] Service starting.\n");
    let mut state = AudioState::new();
    if let Some(info) = query_audio_info() {
        state.status_code = info.status_code;
        state.sample_rate = info.sample_rate;
        state.channels = info.channels;
        state.max_chunk_bytes = info.max_chunk_bytes;
        state.ready = info.ready != 0
            && info.status_code == 0
            && info.sample_rate == 48_000
            && info.channels == 2
            && info.max_chunk_bytes >= 4;
    } else {
        state.status_code = STATUS_NOT_SUPPORTED as u32;
    }

    if !state.ready {
        let mut line = Line::new();
        line.push(b"[AUDIO] Unavailable: ");
        line.num(u64::from(state.status_code));
        line.push(b"\n");
        line.finish();
        log_text("[AUDIO] Startup chime skipped (audio unavailable)\n");
    } else {
        log_text("[AUDIO] Ready 48000Hz stereo PCM16\n");
        if read_startup_sound_setting() {
            let _ = play_chime(&mut state, true);
        } else {
            log_text("[AUDIO] Startup chime disabled (default off)\n");
        }
    }
    control_loop(&mut state);
}
