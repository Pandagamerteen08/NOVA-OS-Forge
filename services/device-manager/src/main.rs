//! Trusted ring-3 device inventory service.
//!
//! Handle granted by the kernel:
//! - `0x0001_0001` receive endpoint
//!
//! The service exposes the real kernel PCI inventory obtained through
//! `SYS_DEVICE_LIST`. It reports driver binding states exactly as the kernel
//! returns them; it never invents a bound driver. Requests and replies use a
//! fixed bounded control record that fits one 512-byte IPC message.

#![no_std]
#![no_main]

#[path = "../../service-manager/src/common.rs"]
mod common;

use core::mem::size_of;
use core::panic::PanicInfo;

use common::{
    Aligned, MAX_IPC, exit_process, ipc_receive_poll, ipc_reply_bytes, log_number, log_text,
    read_struct,
};
use nova_syscall::{
    ABI_RECORD_VERSION, DeviceListRequest, DeviceListResponse, DeviceRecord, MAX_DEVICE_RECORDS,
    MAX_TRANSFER_HANDLES, RecordHeader, STATUS_CANCELED, STATUS_FAULT, STATUS_INVALID_ARGUMENT,
    STATUS_OK, STATUS_STATE, STATUS_TIMEOUT, SYS_DEVICE_LIST, is_error,
};

const ENDPOINT_HANDLE: u64 = 0x0001_0001;

const MAGIC: u32 = 0x5645_4431; // "VED1" / device inventory v1
const VERSION: u32 = 1;

const OP_STATUS: u32 = 1;
const OP_LIST: u32 = 2;
const OP_GET: u32 = 3;
const OP_STOP: u32 = 4;

const REPLY_TEXT_BYTES: usize = 320;

#[repr(C)]
#[derive(Clone, Copy)]
struct DeviceRequest {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    arg: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DeviceReply {
    magic: u32,
    version: u32,
    opcode: u32,
    sequence: u32,
    status: i32,
    value: u32,
    text: [u8; REPLY_TEXT_BYTES],
    text_len: u32,
    reserved: u32,
}

static mut REQUEST_BUFFER: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);
static mut DEVICE_RESPONSE: Aligned<MAX_IPC> = Aligned([0; MAX_IPC]);

fn query_devices() -> Result<DeviceListResponse, i32> {
    let request = DeviceListRequest {
        header: RecordHeader::new(size_of::<DeviceListRequest>() as u32),
    };
    let buffer = unsafe { core::ptr::addr_of_mut!(DEVICE_RESPONSE.0).cast::<u8>() };
    let response_size = size_of::<DeviceListResponse>();
    if response_size > MAX_IPC {
        return Err(STATUS_STATE);
    }
    let result = unsafe {
        common::syscall4(
            SYS_DEVICE_LIST,
            &request as *const DeviceListRequest as u64,
            size_of::<DeviceListRequest>() as u64,
            buffer as u64,
            response_size as u64,
        )
    };
    if is_error(result) {
        return Err(STATUS_STATE);
    }
    let bytes = unsafe { core::slice::from_raw_parts(buffer, response_size) };
    let Some(response) = read_struct::<DeviceListResponse>(bytes) else {
        return Err(STATUS_STATE);
    };
    if response.header.version != ABI_RECORD_VERSION
        || response.header.status != STATUS_OK
        || response.count as usize > MAX_DEVICE_RECORDS
    {
        return Err(STATUS_STATE);
    }
    Ok(response)
}

fn append_text(out: &mut [u8], length: &mut usize, bytes: &[u8]) {
    if *length >= out.len() {
        return;
    }
    let take = bytes.len().min(out.len() - *length);
    out[*length..*length + take].copy_from_slice(&bytes[..take]);
    *length += take;
}

fn append_hex(out: &mut [u8], length: &mut usize, value: u32) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    append_text(out, length, b"0x");
    let mut started = false;
    for shift in (0..8).rev() {
        let digit = ((value >> (shift * 4)) & 0xf) as usize;
        if digit != 0 || started || shift == 0 {
            started = true;
            append_text(out, length, &DIGITS[digit..digit + 1]);
        }
    }
}

fn append_u32(out: &mut [u8], length: &mut usize, mut value: u32) {
    let mut digits = [0u8; 10];
    let mut start = digits.len();
    if value == 0 {
        append_text(out, length, b"0");
        return;
    }
    while value > 0 && start > 0 {
        start -= 1;
        digits[start] = b'0' + (value % 10) as u8;
        value /= 10;
    }
    append_text(out, length, &digits[start..]);
}

fn format_device(device: &DeviceRecord, out: &mut [u8; REPLY_TEXT_BYTES]) -> usize {
    let mut length = 0usize;
    append_text(out, &mut length, b"bus=");
    append_u32(out, &mut length, device.bus);
    append_text(out, &mut length, b" vendor=");
    append_hex(out, &mut length, device.vendor);
    append_text(out, &mut length, b" device=");
    append_hex(out, &mut length, device.device);
    append_text(out, &mut length, b" class=");
    append_hex(out, &mut length, device.class_code);
    append_text(out, &mut length, b" state=");
    append_u32(out, &mut length, device.state);
    append_text(out, &mut length, b" driver=");
    append_u32(out, &mut length, device.driver_id);
    length
}

fn format_summary(devices: &[DeviceRecord], out: &mut [u8; REPLY_TEXT_BYTES]) -> usize {
    let mut length = 0usize;
    for (index, device) in devices.iter().enumerate() {
        append_text(out, &mut length, b"#");
        append_u32(out, &mut length, index as u32);
        append_text(out, &mut length, b" ");
        append_text(out, &mut length, b"v=");
        append_hex(out, &mut length, device.vendor);
        append_text(out, &mut length, b" d=");
        append_hex(out, &mut length, device.device);
        append_text(out, &mut length, b" s=");
        append_u32(out, &mut length, device.state);
        append_text(out, &mut length, b"\n");
    }
    length
}

fn send_reply(
    reply_handle: u64,
    request: &DeviceRequest,
    status: i32,
    value: u32,
    text: &[u8],
) -> bool {
    let mut reply = DeviceReply {
        magic: MAGIC,
        version: VERSION,
        opcode: request.opcode,
        sequence: request.sequence,
        status,
        value,
        text: [0; REPLY_TEXT_BYTES],
        text_len: 0,
        reserved: 0,
    };
    let take = text.len().min(REPLY_TEXT_BYTES);
    reply.text[..take].copy_from_slice(&text[..take]);
    reply.text_len = take as u32;
    ipc_reply_bytes(
        reply_handle,
        &reply as *const DeviceReply as *const u8,
        size_of::<DeviceReply>() as u32,
    )
}

fn handle_request(
    reply_handle: u64,
    payload_len: usize,
    handle_count: u32,
    installed_handles: [u64; MAX_TRANSFER_HANDLES],
) -> bool {
    for handle in installed_handles.iter().take(handle_count as usize) {
        common::close_handle(*handle);
    }
    if payload_len != size_of::<DeviceRequest>() {
        let bad = DeviceRequest {
            magic: 0,
            version: 0,
            opcode: 0,
            sequence: 0,
            arg: 0,
            flags: 0,
        };
        let _ = send_reply(
            reply_handle,
            &bad,
            STATUS_INVALID_ARGUMENT,
            0,
            b"malformed request",
        );
        return false;
    }
    let buffer = unsafe { &*core::ptr::addr_of!(REQUEST_BUFFER.0) };
    let Some(request) = read_struct::<DeviceRequest>(&buffer[..payload_len]) else {
        return false;
    };
    if request.magic != MAGIC || request.version != VERSION || request.flags != 0 {
        let _ = send_reply(
            reply_handle,
            &request,
            STATUS_INVALID_ARGUMENT,
            0,
            b"malformed request",
        );
        return false;
    }
    match request.opcode {
        OP_STATUS | OP_LIST => {
            let devices = match query_devices() {
                Ok(response) => response,
                Err(status) => {
                    let _ = send_reply(
                        reply_handle,
                        &request,
                        status,
                        0,
                        b"device inventory unavailable",
                    );
                    return false;
                }
            };
            let count = devices.count;
            if request.opcode == OP_STATUS {
                let _ = send_reply(
                    reply_handle,
                    &request,
                    STATUS_OK,
                    count,
                    b"device inventory ready",
                );
                return false;
            }
            let mut text = [0u8; REPLY_TEXT_BYTES];
            let length = format_summary(&devices.devices[..count as usize], &mut text);
            let _ = send_reply(reply_handle, &request, STATUS_OK, count, &text[..length]);
        }
        OP_GET => {
            let devices = match query_devices() {
                Ok(response) => response,
                Err(status) => {
                    let _ = send_reply(
                        reply_handle,
                        &request,
                        status,
                        0,
                        b"device inventory unavailable",
                    );
                    return false;
                }
            };
            if request.arg >= devices.count {
                let _ = send_reply(
                    reply_handle,
                    &request,
                    STATUS_INVALID_ARGUMENT,
                    0,
                    b"no such device",
                );
                return false;
            }
            let device = devices.devices[request.arg as usize];
            let mut text = [0u8; REPLY_TEXT_BYTES];
            let length = format_device(&device, &mut text);
            let _ = send_reply(
                reply_handle,
                &request,
                STATUS_OK,
                device.state,
                &text[..length],
            );
        }
        OP_STOP => {
            let _ = send_reply(reply_handle, &request, STATUS_OK, 0, b"stopping");
            log_text("[DEVICE-MGR] stop requested\n");
            return true;
        }
        _ => {
            let _ = send_reply(
                reply_handle,
                &request,
                STATUS_INVALID_ARGUMENT,
                0,
                b"unsupported operation",
            );
        }
    }
    false
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[DEVICE-MGR] FAILED: panic\n");
    exit_process(1)
}

fn event_loop() -> ! {
    loop {
        let buffer_ptr = unsafe { core::ptr::addr_of_mut!(REQUEST_BUFFER.0).cast::<u8>() };
        match ipc_receive_poll(ENDPOINT_HANDLE, buffer_ptr, MAX_IPC as u32, 1) {
            Ok(response) => {
                if response.reply_handle == 0 {
                    continue;
                }
                let payload_len = response.payload_len as usize;
                if payload_len > MAX_IPC {
                    continue;
                }
                if handle_request(
                    response.reply_handle,
                    payload_len,
                    response.handle_count,
                    response.installed_handles,
                ) {
                    exit_process(0);
                }
            }
            Err(STATUS_TIMEOUT) | Err(STATUS_CANCELED) | Err(STATUS_FAULT) | Err(STATUS_STATE) => {
                continue;
            }
            Err(_) => common::yield_now(),
        }
    }
}

#[unsafe(no_mangle)]
#[allow(unreachable_code)]
pub extern "C" fn _start() -> ! {
    log_text("[DEVICE-MGR] starting\n");
    match query_devices() {
        Ok(response) => {
            log_number("[DEVICE-MGR] ready devices ", response.count as u64, "\n");
        }
        Err(_) => {
            log_text("[DEVICE-MGR] inventory unavailable at startup; retrying on request\n");
        }
    }
    event_loop()
}
