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

use nova_graphics::{CHARACTER_ADVANCE, Color, Display, GLYPH_HEIGHT, GraphicsError};
use nova_kernel::{KERNEL_ARCHITECTURE, KERNEL_NAME, KERNEL_STAGE, KERNEL_VERSION};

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
// NOVA BOOT SCREEN
// ============================================================

/// Writes an unsigned decimal number to COM1.
///
/// This small helper keeps the early serial diagnostics free of a formatting
/// dependency. The kernel does not use the graphics crate for serial output.
unsafe fn write_number(mut value: usize) {
    let mut buffer = [0u8; 20];
    let mut index = buffer.len();

    loop {
        index -= 1;
        buffer[index] = b'0' + (value % 10) as u8;
        value /= 10;

        if value == 0 {
            break;
        }
    }

    // Safety: only ASCII digits from the local buffer are written to COM1.
    unsafe {
        for byte in &buffer[index..] {
            serial::write_byte(*byte);
        }
    }
}

/// Renders the initial NOVA graphical screen.
///
/// All drawing goes through the graphics crate. The layout uses the
/// reported display size and clips itself on small displays.
fn render_boot_screen(display: &mut Display) {
    let info = display.info();

    let background = Color::NOVA_BACKGROUND;
    let accent = Color::NOVA_ACCENT;
    let primary = Color::NOVA_TEXT;
    let secondary = Color::NOVA_SECONDARY;
    let frame = Color::new(35, 48, 70);

    let width = info.width;
    let height = info.height as i32;

    // Background.
    display.clear(background);

    // Accent bars at the top and bottom of the screen.
    display.fill_rect(0, 0, width as u32, 4, accent);
    display.fill_rect(0, height.saturating_sub(4), width as u32, 4, accent);

    // Inset display frame.
    display.draw_rect(
        12,
        12,
        width.saturating_sub(24) as u32,
        (height - 24).max(0) as u32,
        frame,
    );

    // Title block.
    let title_y = height / 4;

    display.draw_text_centered(title_y, KERNEL_NAME, primary, 5);

    let subtitle_y = title_y + (GLYPH_HEIGHT as i32 * 5) + 18;

    display.draw_text_centered(subtitle_y, KERNEL_STAGE, accent, 1);

    // Divider between the title block and the status block.
    let divider_width = width * 3 / 5;
    let divider_x = (width - divider_width) / 2;
    let divider_y = subtitle_y + 22;

    display.fill_rect(divider_x as i32, divider_y, divider_width as u32, 2, accent);

    // Status block.
    let label_x = (width / 3) as i32;
    let value_x = label_x + (12 * CHARACTER_ADVANCE) as i32;
    let mut status_y = divider_y + 26;

    let status_lines = [
        ("GRAPHICS", "FRAMEBUFFER READY"),
        ("BOOTLOADER", "LIMINE"),
        ("FIRMWARE", "UEFI"),
        ("CPU", KERNEL_ARCHITECTURE),
        ("VERSION", KERNEL_VERSION),
    ];

    for (label, value) in status_lines {
        display.draw_text(label_x, status_y, label, secondary, 1);
        display.draw_text(value_x, status_y, value, primary, 1);

        status_y += GLYPH_HEIGHT as i32 + 8;
    }

    // Footer.
    display.draw_text_centered(
        height.saturating_sub(40),
        "NOVA KERNEL IS ALIVE",
        secondary,
        1,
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

    let framebuffer_response =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!(FRAMEBUFFER_REQUEST.response)) };

    match unsafe { Display::from_limine(framebuffer_response) } {
        Ok(mut display) => {
            let info = display.info();

            unsafe {
                serial::write_line("[GRAPHICS] Framebuffer initialized.");

                serial::write_string("[GRAPHICS] Resolution: ");
                write_number(info.width);
                serial::write_string("x");
                write_number(info.height);
                serial::write_line("");

                serial::write_string("[GRAPHICS] Pitch: ");
                write_number(info.pitch);
                serial::write_string(" bytes, ");
                write_number(info.bits_per_pixel as usize);
                serial::write_line(" bits per pixel.");
            }

            render_boot_screen(&mut display);

            unsafe {
                serial::write_line("[GRAPHICS] NOVA screen rendered.");
            }
        }

        Err(error) => unsafe {
            match error {
                GraphicsError::MissingResponse => {
                    serial::write_line("[GRAPHICS] No framebuffer response.");
                }

                GraphicsError::NoFramebuffer => {
                    serial::write_line("[GRAPHICS] No framebuffer available.");
                }

                GraphicsError::InvalidDimensions => {
                    serial::write_line("[GRAPHICS] Invalid framebuffer dimensions.");
                }

                GraphicsError::UnsupportedFormat => {
                    serial::write_line("[GRAPHICS] Unsupported framebuffer format.");
                }

                GraphicsError::InvalidAddress => {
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
