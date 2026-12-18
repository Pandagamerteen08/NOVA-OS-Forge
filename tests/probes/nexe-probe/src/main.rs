//! Ring-3 negative probe for signed `.nexe` execution (`SYS_NEXE_SPAWN`).
//!
//! The probe holds no capabilities and attempts only malformed, empty,
//! bad-magic and invalid-pointer containers. Every call must fail closed:
//! either the syscall framework rejects the record or the kernel returns a
//! non-OK status without creating a process. Positive signed-container loading
//! is exercised by the host format tests and the QEMU harness with a container
//! signed by the external development key. Logs use stable `[NEXE-PROBE]`
//! markers and the probe exits 0 only when all negative checks hold.

#![no_std]
#![no_main]

use core::arch::asm;
use core::mem::size_of;
use core::panic::PanicInfo;

const SYS_WRITE: u64 = 5;
const SYS_EXIT: u64 = 3;
const SYS_NEXE_SPAWN: u64 = 37;

const ABI_RECORD_VERSION: u32 = 1;
const STATUS_OK: i32 = 0;
const STATUS_INVALID_ARGUMENT: i32 = 1;
const STATUS_FAULT: i32 = 2;
const STATUS_PERMISSION: i32 = 3;
const ERROR_ARGUMENT: u64 = u64::MAX - 2;
const NEXE_PURPOSE_APP: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
struct RecordHeader {
    version: u32,
    length: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ResponseHeader {
    version: u32,
    status: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NexeSpawnRequest {
    header: RecordHeader,
    container_ptr: u64,
    container_len: u32,
    purpose: u32,
    flags: u32,
    reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NexeSpawnResponse {
    header: ResponseHeader,
    pid: u64,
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
        let length = (bytes.len() - offset).min(256);
        let pointer = unsafe { bytes.as_ptr().add(offset) } as u64;
        let result = unsafe { syscall4(SYS_WRITE, pointer, length as u64, 0, 0) };
        if result >= u64::MAX - 4 {
            return;
        }
        offset += length;
    }
}

fn log_text(text: &str) {
    write_bytes(text.as_bytes());
}

fn log_case(name: &str, result: u64, response: &NexeSpawnResponse) {
    let prefix = b"[NEXE-PROBE] ";
    write_bytes(prefix);
    write_bytes(name.as_bytes());
    write_bytes(b" result=");
    log_u64(result);
    write_bytes(b" status=");
    log_u64(response.header.status as u32 as u64);
    write_bytes(b"\n");
}

fn log_u64(mut value: u64) {
    let mut digits = [0u8; 24];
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
    log_text("[NEXE-PROBE] FAILED: panic\n");
    exit_process(2)
}

fn call_nexe(
    container_ptr: u64,
    container_len: u32,
    purpose: u32,
    flags: u32,
    reserved: u32,
) -> (u64, NexeSpawnResponse) {
    let request = NexeSpawnRequest {
        header: RecordHeader {
            version: ABI_RECORD_VERSION,
            length: size_of::<NexeSpawnRequest>() as u32,
        },
        container_ptr,
        container_len,
        purpose,
        flags,
        reserved,
    };
    let mut response = NexeSpawnResponse {
        header: ResponseHeader {
            version: 0,
            status: STATUS_OK,
        },
        pid: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_NEXE_SPAWN,
            (&request as *const NexeSpawnRequest) as u64,
            size_of::<NexeSpawnRequest>() as u64,
            (&mut response as *mut NexeSpawnResponse) as u64,
            size_of::<NexeSpawnResponse>() as u64,
        )
    };
    (result, response)
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[NEXE-PROBE] started\n");
    let fake = [0u8; 176];
    let mut failed = false;

    // 1. Short record length must be rejected by the syscall framework before
    //    any container bytes are inspected.
    let request = NexeSpawnRequest {
        header: RecordHeader {
            version: ABI_RECORD_VERSION,
            length: 31,
        },
        container_ptr: fake.as_ptr() as u64,
        container_len: fake.len() as u32,
        purpose: NEXE_PURPOSE_APP,
        flags: 0,
        reserved: 0,
    };
    let mut response = NexeSpawnResponse {
        header: ResponseHeader {
            version: 0,
            status: 0,
        },
        pid: 0,
    };
    let result = unsafe {
        syscall4(
            SYS_NEXE_SPAWN,
            (&request as *const NexeSpawnRequest) as u64,
            size_of::<NexeSpawnRequest>() as u64,
            (&mut response as *mut NexeSpawnResponse) as u64,
            size_of::<NexeSpawnResponse>() as u64,
        )
    };
    log_case("short-record rejected", result, &response);
    if result != ERROR_ARGUMENT {
        failed = true;
    }

    // 2. Empty container is invalid and must not create a process.
    let (result, response) = call_nexe(fake.as_ptr() as u64, 0, NEXE_PURPOSE_APP, 0, 0);
    log_case("empty-container rejected", result, &response);
    if result != 0 || response.header.status != STATUS_INVALID_ARGUMENT || response.pid != 0 {
        failed = true;
    }

    // 3. Zeroed bytes have no valid magic/header and must fail closed.
    let (result, response) = call_nexe(
        fake.as_ptr() as u64,
        fake.len() as u32,
        NEXE_PURPOSE_APP,
        0,
        0,
    );
    log_case("bad-magic rejected", result, &response);
    if result != 0 || response.header.status != STATUS_INVALID_ARGUMENT || response.pid != 0 {
        failed = true;
    }

    // 4. An unmapped container pointer must return a fault status, not panic.
    let (result, response) = call_nexe(1, fake.len() as u32, NEXE_PURPOSE_APP, 0, 0);
    log_case("invalid-pointer rejected", result, &response);
    if result != 0
        || (response.header.status != STATUS_FAULT
            && response.header.status != STATUS_INVALID_ARGUMENT)
        || response.pid != 0
    {
        failed = true;
    }

    // 5. Nonzero flags and an unknown purpose must be rejected.
    let (result, response) = call_nexe(
        fake.as_ptr() as u64,
        fake.len() as u32,
        NEXE_PURPOSE_APP,
        1,
        0,
    );
    log_case("bad-flags rejected", result, &response);
    if result != 0 || response.header.status != STATUS_INVALID_ARGUMENT || response.pid != 0 {
        failed = true;
    }
    let (result, response) = call_nexe(fake.as_ptr() as u64, fake.len() as u32, 99, 0, 0);
    log_case("bad-purpose rejected", result, &response);
    if result != 0 || response.header.status != STATUS_INVALID_ARGUMENT || response.pid != 0 {
        failed = true;
    }

    if failed {
        log_text("[NEXE-PROBE] FAILED: negative check did not fail closed\n");
        exit_process(1);
    }
    log_text("[NEXE-PROBE] checks passed\n");
    log_text("[NEXE-PROBE] exit 0\n");
    let _ = STATUS_PERMISSION;
    exit_process(0);
}
