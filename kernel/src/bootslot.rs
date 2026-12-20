//! Boot-slot detection from the Limine executable-file response.
//!
//! Installed NOVA systems keep two Limine entries with separate kernel files
//! on the ESP. The kernel asks Limine which file it loaded so disk-backed
//! `.nexe` loads can use the staged directory of the booted slot. The
//! candidate ISO keeps one entry and reports slot A.

use core::sync::atomic::{AtomicU8, Ordering};

use nova_boot_protocol::ExecutableFileRequest;

const SLOT_UNKNOWN: u8 = 0;
const SLOT_A: u8 = 1;
const SLOT_B: u8 = 2;

/// Requests the file Limine loaded as the kernel.
///
/// The static lives in a module, but its link section places it inside the
/// kernel's single Limine request region.
#[used]
#[unsafe(link_section = ".limine_requests")]
static mut EXECUTABLE_FILE_REQUEST: ExecutableFileRequest = ExecutableFileRequest::new();

static BOOT_SLOT: AtomicU8 = AtomicU8::new(SLOT_UNKNOWN);

/// Kernel slot chosen by the Limine entry that booted this kernel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootSlot {
    /// Slot A entry: `/boot/limine/nova-kernel`.
    A,
    /// Slot B entry: `/boot/limine/nova-kernel-b`.
    B,
}

impl BootSlot {
    /// Short slot name used in boot diagnostics.
    pub const fn name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }

    /// Volume-absolute directory that holds staged files for this slot.
    pub const fn staged_root(self) -> &'static str {
        match self {
            Self::A => "/slots/a",
            Self::B => "/slots/b",
        }
    }
}

/// Returns the booted kernel slot.
///
/// Defaults to slot A before detection and when no Limine executable-file
/// response is available (for example on the single-entry testing ISO).
pub fn current() -> BootSlot {
    match BOOT_SLOT.load(Ordering::Relaxed) {
        SLOT_B => BootSlot::B,
        _ => BootSlot::A,
    }
}

/// Reads the kernel image path from the Limine executable-file response.
///
/// Returns `None` when the response, file structure or path is absent or not
/// valid UTF-8 within the bounded inspection length.
fn response_path() -> Option<&'static str> {
    // Safety: Limine's response structures live in bootloader memory that
    // stays valid and immutable for the kernel lifetime. Each pointer is
    // checked for null before it is read. The path is inspected for at most
    // 96 bytes and stops at the first NUL byte, so a malformed string cannot
    // run past a bounded window. This runs once on the single boot path with
    // interrupts disabled.
    unsafe {
        let response =
            core::ptr::read_volatile(core::ptr::addr_of!(EXECUTABLE_FILE_REQUEST.response));
        if response.is_null() {
            return None;
        }
        let file = core::ptr::read_volatile(core::ptr::addr_of!((*response).kernel_file));
        if file.is_null() {
            return None;
        }
        let path = core::ptr::read_volatile(core::ptr::addr_of!((*file).path));
        if path.is_null() {
            return None;
        }
        let mut length = 0usize;
        while length < 96 && core::ptr::read_volatile(path.add(length)) != 0 {
            length += 1;
        }
        let bytes = core::slice::from_raw_parts(path, length);
        core::str::from_utf8(bytes).ok()
    }
}

/// Detects and records the booted kernel slot, then logs it on COM1.
pub fn detect() -> BootSlot {
    let path = response_path();
    let slot = match path {
        Some(path) if path.ends_with("/nova-kernel-b") => BootSlot::B,
        _ => BootSlot::A,
    };
    BOOT_SLOT.store(
        match slot {
            BootSlot::A => SLOT_A,
            BootSlot::B => SLOT_B,
        },
        Ordering::Relaxed,
    );
    // Safety: single boot path before the scheduler starts; COM1 is the boot
    // diagnostic sink.
    unsafe {
        crate::serial::write_string("[BOOT] Kernel image: ");
        crate::serial::write_string(path.unwrap_or("unavailable"));
        crate::serial::write_line("");
        crate::serial::write_string("[BOOT] Boot slot: ");
        crate::serial::write_line(slot.name());
    }
    slot
}
