//! Ring-3 Terminal security probe.
//!
//! The normal kernel runs this program before granting Terminal ownership.
//! It calls the real syscalls from ring 3 with malformed and unauthorized
//! arguments and verifies that the kernel returns the documented error and
//! never crashes or exposes display/keyboard access. With `survivor_probe` it
//! is an ordinary process that proves the scheduler still runs after the
//! intentional Terminal exit and fault tests.

#![no_std]
#![no_main]
#![allow(unexpected_cfgs)]

use core::arch::asm;
use core::panic::PanicInfo;
use nova_syscall::{
    ERROR_ARGUMENT, ERROR_FAULT, ERROR_PERMISSION, KEY_EVENT_BYTES, KeyEventRecord,
    MEMORY_INFO_BYTES, PROCESS_SNAPSHOT_BYTES, SURFACE_INFO_BYTES, SURFACE_PRESENT_BYTES, SYS_EXIT,
    SYS_KEY_READ, SYS_MEMORY_INFO, SYS_PROCESS_INFO, SYS_SURFACE_INFO, SYS_SURFACE_PRESENT,
    SYS_SYSTEM_INFO, SYS_UPTIME_INFO, SYS_WRITE, SYSTEM_INFO_BYTES, SurfaceInfo, SurfacePresent,
    UPTIME_INFO_BYTES, is_error,
};

/// Unmapped address inside the 64 MiB user window.
const UNMAPPED_USER: u64 = 0x60_0200_0000;
/// Canonical kernel-space pointer outside the user window.
const KERNEL_POINTER: u64 = 0xffff_ffff_8000_0000;
/// Non-canonical lower-half pointer.
const NONCANONICAL_POINTER: u64 = 0x0001_0000_0000_0000;

static mut INFO: SurfaceInfo = SurfaceInfo {
    width: 0,
    height: 0,
    format: 0,
    bytes_per_pixel: 0,
    max_present_pixels: 0,
    reserved: [0; 3],
};

static mut DESCRIPTOR: SurfacePresent = SurfacePresent {
    x: 0,
    y: 0,
    width: 0,
    height: 0,
    pixels: 0,
    flags: 0,
    reserved: 0,
};

static mut KEY_EVENT: KeyEventRecord = KeyEventRecord {
    code: 0,
    pressed: 0,
    modifiers: 0,
    reserved: 0,
};

static mut PIXELS: [u32; 4] = [0x00ff_0000; 4];
static mut LIMIT_PIXELS: [u32; 16_384] = [0; 16_384];

#[inline]
unsafe fn syscall(number: u64, a: u64, b: u64, c: u64) -> u64 {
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
            lateout("rcx") _,
            lateout("r8") _,
            lateout("r9") _,
            lateout("r10") _,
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
        let result = unsafe { syscall(SYS_WRITE, pointer, length as u64, 0) };

        if is_error(result) {
            return;
        }

        offset += length;
    }
}

fn log_text(text: &str) {
    write_bytes(text.as_bytes());
}

fn log_newline() {
    write_bytes(b"\n");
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

fn log_hex(value: u64) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut buffer = [b'0'; 16];
    let mut current = value;

    for index in (0..16).rev() {
        buffer[index] = DIGITS[(current & 0xf) as usize];
        current >>= 4;
    }

    write_bytes(b"0x");
    write_bytes(&buffer);
}

fn exit_process(code: u64) -> ! {
    let _ = unsafe { syscall(SYS_EXIT, code, 0, 0) };

    loop {
        // Safety: only reached if SYS_EXIT ever returned, which it never does.
        unsafe { asm!("pause", options(nomem, nostack)) }
    }
}

#[panic_handler]
fn panic_handler(_info: &PanicInfo) -> ! {
    log_text("[SEC] Security probe PANIC.\n");
    exit_process(70)
}

fn set_descriptor(
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    pixels: u64,
    flags: u32,
    reserved: u32,
) -> u64 {
    let descriptor = &raw mut DESCRIPTOR;

    // Safety: this program is single threaded and writes its own static
    // descriptor before passing the pointer to the kernel.
    unsafe {
        core::ptr::write(
            descriptor,
            SurfacePresent {
                x,
                y,
                width,
                height,
                pixels,
                flags,
                reserved,
            },
        );
    }

    descriptor as u64
}

#[cfg(not(survivor_probe))]
struct ProbeResults {
    passed: u64,
    failed: u64,
}

#[cfg(not(survivor_probe))]
impl ProbeResults {
    const fn new() -> Self {
        Self {
            passed: 0,
            failed: 0,
        }
    }

    fn check(&mut self, name: &str, got: u64, expected: u64) {
        if got == expected {
            self.passed += 1;
            return;
        }

        self.failed += 1;
        log_text("[SEC] Probe FAIL ");
        log_text(name);
        log_text(": got ");
        log_hex(got);
        log_text(", expected ");
        log_hex(expected);
        log_newline();
    }
}

#[cfg(not(survivor_probe))]
fn probe_main() -> ! {
    let mut results = ProbeResults::new();
    let info_pointer = (&raw mut INFO) as u64;
    let key_pointer = (&raw mut KEY_EVENT) as u64;
    let pixels_pointer = (&raw mut PIXELS) as u64;

    // SYS_SURFACE_INFO: exact length and output-pointer validation happen
    // before ownership, and an otherwise valid request is denied.
    let info_len_0 = unsafe { syscall(SYS_SURFACE_INFO, info_pointer, 0, 0) };
    results.check("surface_info_len_0", info_len_0, ERROR_ARGUMENT);
    let info_len_31 = unsafe { syscall(SYS_SURFACE_INFO, info_pointer, 31, 0) };
    results.check("surface_info_len_31", info_len_31, ERROR_ARGUMENT);
    let info_len_33 = unsafe { syscall(SYS_SURFACE_INFO, info_pointer, 33, 0) };
    results.check("surface_info_len_33", info_len_33, ERROR_ARGUMENT);
    let info_null = unsafe { syscall(SYS_SURFACE_INFO, 0, SURFACE_INFO_BYTES, 0) };
    results.check("surface_info_null", info_null, ERROR_FAULT);
    let info_unmapped =
        unsafe { syscall(SYS_SURFACE_INFO, UNMAPPED_USER, SURFACE_INFO_BYTES, 0) };
    results.check("surface_info_unmapped", info_unmapped, ERROR_FAULT);
    let info_kernel =
        unsafe { syscall(SYS_SURFACE_INFO, KERNEL_POINTER, SURFACE_INFO_BYTES, 0) };
    results.check("surface_info_kernel", info_kernel, ERROR_FAULT);
    let info_noncanonical = unsafe {
        syscall(
            SYS_SURFACE_INFO,
            NONCANONICAL_POINTER,
            SURFACE_INFO_BYTES,
            0,
        )
    };
    results.check("surface_info_noncanonical", info_noncanonical, ERROR_FAULT);
    let info_unauthorized =
        unsafe { syscall(SYS_SURFACE_INFO, info_pointer, SURFACE_INFO_BYTES, 0) };
    results.check("surface_info_unauthorized", info_unauthorized, ERROR_PERMISSION);

    // SYS_SURFACE_PRESENT: length, descriptor pointer, flags and reserved
    // fields, rectangle bounds, pixel-count limit and pixel-range validation.
    let present_len_0 = unsafe { syscall(SYS_SURFACE_PRESENT, info_pointer, 0, 0) };
    results.check("present_len_0", present_len_0, ERROR_ARGUMENT);
    let present_len_31 = unsafe { syscall(SYS_SURFACE_PRESENT, info_pointer, 31, 0) };
    results.check("present_len_31", present_len_31, ERROR_ARGUMENT);
    let present_len_33 = unsafe { syscall(SYS_SURFACE_PRESENT, info_pointer, 33, 0) };
    results.check("present_len_33", present_len_33, ERROR_ARGUMENT);
    let present_null = unsafe { syscall(SYS_SURFACE_PRESENT, 0, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_descriptor_null", present_null, ERROR_FAULT);
    let present_unmapped =
        unsafe { syscall(SYS_SURFACE_PRESENT, UNMAPPED_USER, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_descriptor_unmapped", present_unmapped, ERROR_FAULT);
    let present_kernel =
        unsafe { syscall(SYS_SURFACE_PRESENT, KERNEL_POINTER, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_descriptor_kernel", present_kernel, ERROR_FAULT);
    let present_noncanonical = unsafe {
        syscall(
            SYS_SURFACE_PRESENT,
            NONCANONICAL_POINTER,
            SURFACE_PRESENT_BYTES,
            0,
        )
    };
    results.check(
        "present_descriptor_noncanonical",
        present_noncanonical,
        ERROR_FAULT,
    );

    let flags_descriptor = set_descriptor(0, 0, 2, 2, pixels_pointer, 1, 0);
    let present_bad_flags =
        unsafe { syscall(SYS_SURFACE_PRESENT, flags_descriptor, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_bad_flags", present_bad_flags, ERROR_ARGUMENT);
    let reserved_descriptor = set_descriptor(0, 0, 2, 2, pixels_pointer, 0, 1);
    let present_bad_reserved = unsafe {
        syscall(
            SYS_SURFACE_PRESENT,
            reserved_descriptor,
            SURFACE_PRESENT_BYTES,
            0,
        )
    };
    results.check(
        "present_bad_reserved",
        present_bad_reserved,
        ERROR_ARGUMENT,
    );

    let zero_width = set_descriptor(0, 0, 0, 2, pixels_pointer, 0, 0);
    let present_zero_width =
        unsafe { syscall(SYS_SURFACE_PRESENT, zero_width, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_zero_width", present_zero_width, ERROR_ARGUMENT);
    let zero_height = set_descriptor(0, 0, 2, 0, pixels_pointer, 0, 0);
    let present_zero_height =
        unsafe { syscall(SYS_SURFACE_PRESENT, zero_height, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_zero_height", present_zero_height, ERROR_ARGUMENT);
    let x_out = set_descriptor(1023, 0, 2, 2, pixels_pointer, 0, 0);
    let present_x_out =
        unsafe { syscall(SYS_SURFACE_PRESENT, x_out, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_x_out", present_x_out, ERROR_ARGUMENT);
    let y_out = set_descriptor(0, 767, 2, 2, pixels_pointer, 0, 0);
    let present_y_out =
        unsafe { syscall(SYS_SURFACE_PRESENT, y_out, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_y_out", present_y_out, ERROR_ARGUMENT);
    let x_max = set_descriptor(0xffff_ffff, 0, 1, 1, pixels_pointer, 0, 0);
    let present_x_max = unsafe { syscall(SYS_SURFACE_PRESENT, x_max, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_x_bounds_overflow", present_x_max, ERROR_ARGUMENT);
    let count_max = set_descriptor(0, 0, 1024, 17, pixels_pointer, 0, 0);
    let present_count_max =
        unsafe { syscall(SYS_SURFACE_PRESENT, count_max, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_over_limit", present_count_max, ERROR_ARGUMENT);
    let count_overflow = set_descriptor(
        0,
        0,
        0xffff_ffff,
        0xffff_ffff,
        pixels_pointer,
        0,
        0,
    );
    let present_count_overflow = unsafe {
        syscall(
            SYS_SURFACE_PRESENT,
            count_overflow,
            SURFACE_PRESENT_BYTES,
            0,
        )
    };
    results.check(
        "present_oversized_dimensions",
        present_count_overflow,
        ERROR_ARGUMENT,
    );

    let null_pixels = set_descriptor(0, 0, 2, 2, 0, 0, 0);
    let present_null_pixels =
        unsafe { syscall(SYS_SURFACE_PRESENT, null_pixels, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_pixels_null", present_null_pixels, ERROR_FAULT);
    let unmapped_pixels = set_descriptor(0, 0, 2, 2, UNMAPPED_USER, 0, 0);
    let present_unmapped_pixels =
        unsafe { syscall(SYS_SURFACE_PRESENT, unmapped_pixels, SURFACE_PRESENT_BYTES, 0) };
    results.check(
        "present_pixels_unmapped",
        present_unmapped_pixels,
        ERROR_FAULT,
    );
    let kernel_pixels = set_descriptor(0, 0, 2, 2, KERNEL_POINTER, 0, 0);
    let present_kernel_pixels =
        unsafe { syscall(SYS_SURFACE_PRESENT, kernel_pixels, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_pixels_kernel", present_kernel_pixels, ERROR_FAULT);
    let noncanonical_pixels = set_descriptor(0, 0, 2, 2, NONCANONICAL_POINTER, 0, 0);
    let present_noncanonical_pixels = unsafe {
        syscall(
            SYS_SURFACE_PRESENT,
            noncanonical_pixels,
            SURFACE_PRESENT_BYTES,
            0,
        )
    };
    results.check(
        "present_pixels_noncanonical",
        present_noncanonical_pixels,
        ERROR_FAULT,
    );
    let valid_descriptor = set_descriptor(0, 0, 2, 2, pixels_pointer, 0, 0);
    let unauthorized_present =
        unsafe { syscall(SYS_SURFACE_PRESENT, valid_descriptor, SURFACE_PRESENT_BYTES, 0) };
    results.check(
        "unauthorized_present",
        unauthorized_present,
        ERROR_PERMISSION,
    );

    if unauthorized_present == ERROR_PERMISSION {
        log_text("[SEC] Unauthorized surface present denied: ERROR_PERMISSION.\n");
    }

    // The 16,384-pixel maximum is accepted by geometry validation and reaches
    // the ownership check; one row more is rejected as an argument error.
    let limit_pixels = (&raw mut LIMIT_PIXELS) as u64;
    let limit_descriptor = set_descriptor(0, 0, 1024, 16, limit_pixels, 0, 0);
    let present_limit = unsafe { syscall(SYS_SURFACE_PRESENT, limit_descriptor, SURFACE_PRESENT_BYTES, 0) };
    results.check("present_limit_unauthorized", present_limit, ERROR_PERMISSION);

    // SYS_KEY_READ: exact record length, valid writable destination, then
    // ownership. No ring-3 probe can consume Terminal's queue.
    let key_len_0 = unsafe { syscall(SYS_KEY_READ, key_pointer, 0, 0) };
    results.check("key_len_0", key_len_0, ERROR_ARGUMENT);
    let key_len_7 = unsafe { syscall(SYS_KEY_READ, key_pointer, 7, 0) };
    results.check("key_len_7", key_len_7, ERROR_ARGUMENT);
    let key_len_9 = unsafe { syscall(SYS_KEY_READ, key_pointer, 9, 0) };
    results.check("key_len_9", key_len_9, ERROR_ARGUMENT);
    let key_null = unsafe { syscall(SYS_KEY_READ, 0, KEY_EVENT_BYTES, 0) };
    results.check("key_null", key_null, ERROR_FAULT);
    let key_unmapped = unsafe { syscall(SYS_KEY_READ, UNMAPPED_USER, KEY_EVENT_BYTES, 0) };
    results.check("key_unmapped", key_unmapped, ERROR_FAULT);
    let key_kernel = unsafe { syscall(SYS_KEY_READ, KERNEL_POINTER, KEY_EVENT_BYTES, 0) };
    results.check("key_kernel", key_kernel, ERROR_FAULT);
    let key_noncanonical = unsafe {
        syscall(
            SYS_KEY_READ,
            NONCANONICAL_POINTER,
            KEY_EVENT_BYTES,
            0,
        )
    };
    results.check("key_noncanonical", key_noncanonical, ERROR_FAULT);
    let key_unauthorized = unsafe { syscall(SYS_KEY_READ, key_pointer, KEY_EVENT_BYTES, 0) };
    results.check("unauthorized_key_read", key_unauthorized, ERROR_PERMISSION);

    if key_unauthorized == ERROR_PERMISSION {
        log_text("[SEC] Unauthorized keyboard read denied: ERROR_PERMISSION.\n");
    }

    // Each read-only information call requires an exact record length and a
    // writable user range. Keep the checks compact so the probe stays within
    // the 16 KiB SYS_SPAWN image budget.
    for number in [
        SYS_SYSTEM_INFO,
        SYS_MEMORY_INFO,
        SYS_PROCESS_INFO,
        SYS_UPTIME_INFO,
    ] {
        let bad_len = unsafe { syscall(number, info_pointer, 0, 0) };
        results.check("info_bad_len", bad_len, ERROR_ARGUMENT);
    }
    let info_kernel = unsafe { syscall(SYS_SYSTEM_INFO, KERNEL_POINTER, SYSTEM_INFO_BYTES, 0) };
    results.check("info_kernel", info_kernel, ERROR_FAULT);

    log_text("[SEC] Security probe passed: ");
    log_number(results.passed);
    log_text(" checks, ");
    log_number(results.failed);
    log_text(" failed.\n");

    if results.failed == 0 {
        exit_process(0)
    } else {
        exit_process(21)
    }
}

#[cfg(not(survivor_probe))]
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    probe_main()
}

#[cfg(survivor_probe)]
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    log_text("[SEC] Survivor process ran after failed Terminal.\n");
    exit_process(0)
}
