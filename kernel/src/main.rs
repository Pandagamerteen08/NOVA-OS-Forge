#![no_std]
#![no_main]

//! NOVA OS kernel executable.
//!
//! Architecture: x86-64
//! Bootloader: Limine
//! Firmware: UEFI

use core::arch::asm;
use core::panic::PanicInfo;

use nova_boot_protocol::{
    BaseRevisionTag, BootloaderInfoRequest, FramebufferRequest, LIMINE_BASE_REVISION,
    REQUESTS_END_MARKER, REQUESTS_START_MARKER,
};

mod graphics;
mod serial;

// ============================================================
// LIMINE REQUEST REGION
// ============================================================

/// Marks the beginning of the Limine request region.
#[used]
#[unsafe(link_section = ".limine_requests_start")]
static REQUESTS_START: [u64; 4] = REQUESTS_START_MARKER;

/// Requests Limine base protocol revision 6.
#[used]
#[unsafe(link_section = ".limine_requests")]
static mut BASE_REVISION: BaseRevisionTag = BaseRevisionTag::new(LIMINE_BASE_REVISION);

/// Requests bootloader identification information.
#[used]
#[unsafe(link_section = ".limine_requests")]
static mut BOOTLOADER_INFO: BootloaderInfoRequest = BootloaderInfoRequest::new();

/// Requests the bootloader framebuffer.
#[used]
#[unsafe(link_section = ".limine_requests")]
static mut FRAMEBUFFER_REQUEST: FramebufferRequest = FramebufferRequest::new();

/// Marks the end of the Limine request region.
#[used]
#[unsafe(link_section = ".limine_requests_end")]
static REQUESTS_END: [u64; 2] = REQUESTS_END_MARKER;

// ============================================================
// CPU CONTROL
// ============================================================

/// Halts the processor permanently.
fn halt() -> ! {
    loop {
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}

// ============================================================
// KERNEL ENTRY POINT
// ============================================================

/// Initial NOVA kernel entry point.
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    unsafe {
        serial::initialize();

        serial::write_line("");
        serial::write_line("========================================");
        serial::write_line("             NOVA OS");
        serial::write_line("========================================");
        serial::write_line("[BOOT] Kernel entry point reached.");
        serial::write_line("[BOOT] Architecture: x86_64");
        serial::write_line("[BOOT] Bootloader: Limine");
        serial::write_line("[BOOT] Serial interface: COM1");
        serial::write_line("[BOOT] Kernel initialization started.");
        serial::write_line("[GRAPHICS] Requesting framebuffer.");
    }

    // Retrieve the framebuffer response supplied by Limine.
    let framebuffer_response =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!(FRAMEBUFFER_REQUEST.response)) };

    // Initialize the graphical framebuffer.
    match unsafe { graphics::initialize(framebuffer_response) } {
        Ok(_display_info) => unsafe {
            serial::write_line("[GRAPHICS] Framebuffer initialized.");
            serial::write_line("[GRAPHICS] NOVA screen rendered.");
        },

        Err(error) => unsafe {
            match error {
                graphics::GraphicsError::MissingResponse => {
                    serial::write_line("[GRAPHICS] No framebuffer response.");
                }

                graphics::GraphicsError::NoFramebuffer => {
                    serial::write_line("[GRAPHICS] No framebuffer available.");
                }

                graphics::GraphicsError::InvalidDimensions => {
                    serial::write_line("[GRAPHICS] Invalid framebuffer dimensions.");
                }

                graphics::GraphicsError::UnsupportedFormat => {
                    serial::write_line("[GRAPHICS] Unsupported framebuffer format.");
                }

                graphics::GraphicsError::InvalidAddress => {
                    serial::write_line("[GRAPHICS] Invalid framebuffer address.");
                }
            }
        },
    }

    unsafe {
        serial::write_line("[BOOT] NOVA kernel is alive.");
        serial::write_line("[BOOT] CPU entering halt state.");
        serial::write_line("========================================");
    }

    halt();
}

// ============================================================
// PANIC HANDLER
// ============================================================

/// Handles unrecoverable kernel panics.
#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    unsafe {
        serial::write_line("");
        serial::write_line("[PANIC] NOVA kernel encountered an unrecoverable error.");
        serial::write_line("[PANIC] System halted.");

        let _ = info;
    }

    halt();
}
