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
    BaseRevisionTag,
    BootloaderInfoRequest,
    FramebufferRequest,
    LIMINE_BASE_REVISION,
    REQUESTS_END_MARKER,
    REQUESTS_START_MARKER,
};

use nova_graphics::{Color, Display, GraphicsError};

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
static mut BASE_REVISION: BaseRevisionTag =
    BaseRevisionTag::new(LIMINE_BASE_REVISION);

/// Requests bootloader identification information.
#[used]
#[unsafe(link_section = ".limine_requests")]
static mut BOOTLOADER_INFO: BootloaderInfoRequest =
    BootloaderInfoRequest::new();

/// Requests the bootloader framebuffer.
#[used]
#[unsafe(link_section = ".limine_requests")]
static mut FRAMEBUFFER_REQUEST: FramebufferRequest =
    FramebufferRequest::new();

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
// NOVA BOOT SCREEN
// ============================================================

/// Renders the initial NOVA graphical screen.
fn render_boot_screen(display: &mut Display) {
    let info = display.info();

    let background = Color::NOVA_BACKGROUND;
    let accent = Color::NOVA_ACCENT;
    let white = Color::NOVA_TEXT;
    let secondary = Color::NOVA_SECONDARY;

    // Background.
    display.clear(background);

    // Top accent line.
    display.fill_rect(0, 0, info.width, 4, accent);

    // Bottom accent line.
    display.fill_rect(
        0,
        info.height.saturating_sub(4),
        info.width,
        4,
        accent,
    );

    // Main title.
    let title = "NOVA OS";
    let title_scale = 5;
    let title_width = title.len() * 6 * title_scale;

    let title_x = info.width.saturating_sub(title_width) / 2;
    let title_y = info.height.saturating_div(2).saturating_sub(75);

    display.draw_text(
        title_x,
        title_y,
        title,
        white,
        title_scale,
    );

    // Central accent divider.
    let panel_width = info.width.saturating_mul(3) / 4;
    let panel_x = info.width.saturating_sub(panel_width) / 2;
    let panel_y = info.height / 2;

    display.fill_rect(
        panel_x,
        panel_y,
        panel_width,
        2,
        accent,
    );

    // Graphics status.
    let subtitle = "GRAPHICS INITIALIZED";
    let subtitle_scale = 2;
    let subtitle_width = subtitle.len() * 6 * subtitle_scale;

    let subtitle_x =
        info.width.saturating_sub(subtitle_width) / 2;

    display.draw_text(
        subtitle_x,
        info.height / 2 + 30,
        subtitle,
        accent,
        subtitle_scale,
    );

    // Bottom-left system identification.
    display.draw_text(
        24,
        info.height.saturating_sub(35),
        "UEFI - LIMINE - X86_64",
        secondary,
        1,
    );

    // Small display frame.
    display.draw_rect(
        12,
        12,
        info.width.saturating_sub(24),
        info.height.saturating_sub(24),
        Color::new(35, 48, 70),
    );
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

    let framebuffer_response = unsafe {
        core::ptr::read_volatile(
            core::ptr::addr_of!(FRAMEBUFFER_REQUEST.response)
        )
    };

    match unsafe {
        Display::from_limine(framebuffer_response)
    } {
        Ok(mut display) => {
            render_boot_screen(&mut display);

            unsafe {
                serial::write_line(
                    "[GRAPHICS] Framebuffer initialized."
                );

                serial::write_line(
                    "[GRAPHICS] NOVA screen rendered."
                );
            }
        }

        Err(error) => unsafe {
            match error {
                GraphicsError::MissingResponse => {
                    serial::write_line(
                        "[GRAPHICS] No framebuffer response."
                    );
                }

                GraphicsError::NoFramebuffer => {
                    serial::write_line(
                        "[GRAPHICS] No framebuffer available."
                    );
                }

                GraphicsError::InvalidDimensions => {
                    serial::write_line(
                        "[GRAPHICS] Invalid framebuffer dimensions."
                    );
                }

                GraphicsError::UnsupportedFormat => {
                    serial::write_line(
                        "[GRAPHICS] Unsupported framebuffer format."
                    );
                }

                GraphicsError::InvalidAddress => {
                    serial::write_line(
                        "[GRAPHICS] Invalid framebuffer address."
                    );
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
        serial::write_line(
            "[PANIC] NOVA kernel encountered an unrecoverable error."
        );
        serial::write_line("[PANIC] System halted.");

        let _ = info;
    }

    halt();
}

