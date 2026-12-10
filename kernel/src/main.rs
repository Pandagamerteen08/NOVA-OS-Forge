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
    BaseRevisionTag, BootloaderInfoRequest, FramebufferRequest, HhdmRequest, LIMINE_BASE_REVISION,
    MemoryMapRequest, REQUESTS_END_MARKER, REQUESTS_START_MARKER,
};

use nova_graphics::{CHARACTER_ADVANCE, Color, Display, GLYPH_HEIGHT, GraphicsError};
use nova_kernel::{KERNEL_ARCHITECTURE, KERNEL_NAME, KERNEL_STAGE, KERNEL_VERSION};
use nova_memory::{inspect_limine_hhdm, inspect_limine_memory_map};

mod arch;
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

/// Requests the bootloader memory map.
#[used]
#[unsafe(link_section = ".limine_requests")]
static mut MEMORY_MAP_REQUEST: MemoryMapRequest = MemoryMapRequest::new();

/// Requests the higher-half direct map (HHDM) offset.
#[used]
#[unsafe(link_section = ".limine_requests")]
static mut HHDM_REQUEST: HhdmRequest = HhdmRequest::new();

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
fn write_number(mut value: u64) {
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

/// Writes a 64-bit value as lowercase hexadecimal with a `0x` prefix.
fn write_hex_u64(value: u64) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";

    unsafe {
        serial::write_string("0x");
    }

    let mut started = false;

    for shift in (0..16).rev() {
        let digit = ((value >> (shift * 4)) & 0xf) as usize;

        if digit != 0 || started || shift == 0 {
            started = true;

            // Safety: `digit` is in 0..16 and indexes the local table.
            unsafe {
                serial::write_byte(DIGITS[digit]);
            }
        }
    }
}

// ============================================================
// MEMORY DISCOVERY (K1)
// ============================================================

/// Reports the bootloader memory map and HHDM discovery on COM1.
///
/// K1 only validates and reports the responses. It does not allocate memory,
/// install page tables or switch CR3. A rejected response is reported and the
/// boot continues with the firmware framebuffer.
fn report_memory_discovery() {
    let map_response =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!(MEMORY_MAP_REQUEST.response)) };

    let summary = match unsafe { inspect_limine_memory_map(map_response) } {
        Ok(summary) => summary,

        Err(error) => {
            unsafe {
                serial::write_string("[MEMORY] Memory map validation failed: ");
                serial::write_line(error.description());
            }

            return;
        }
    };

    unsafe {
        serial::write_line("[MEMORY] Limine memory map discovered.");

        serial::write_string("[MEMORY] Memory map entries: ");
        write_number(summary.entry_count as u64);
        serial::write_line("");

        serial::write_string("[MEMORY] Usable memory: ");
        write_number(summary.usable_bytes);
        serial::write_string(" bytes (");
        write_number(summary.usable_bytes / 1024 / 1024);
        serial::write_line(" MiB)");

        serial::write_string("[MEMORY] Usable regions: ");
        write_number(summary.usable_regions as u64);
        serial::write_line("");
    }

    let hhdm_response =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!(HHDM_REQUEST.response)) };

    match unsafe { inspect_limine_hhdm(hhdm_response, summary.highest_address) } {
        Ok(hhdm) => unsafe {
            serial::write_string("[MEMORY] HHDM base: ");
            write_hex_u64(hhdm.offset);
            serial::write_line("");

            serial::write_line("[MEMORY] Memory map validation successful.");
        },

        Err(error) => unsafe {
            serial::write_string("[MEMORY] HHDM validation failed: ");
            serial::write_line(error.description());
        },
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

        // Prepare the NOVA GDT and TSS structures.
        arch::x86_64::gdt::initialize();

        serial::write_line("[CPU] GDT structures initialized.");
        serial::write_line("[CPU] TSS initialized.");
        serial::write_line("[CPU] Kernel privilege-transition stack configured.");

        // Prepare the permanent NOVA IDT.
        arch::x86_64::idt::initialize();

        serial::write_line("[CPU] Permanent IDT structures initialized.");
        serial::write_line("[CPU] 32 exception gates configured.");

        // Install a temporary IDT while Limine's GDT is still active.
        // This must happen before loading the NOVA GDT.
        arch::x86_64::idt::activate_transition();

        serial::write_line("[CPU] Temporary transition IDT loaded.");

        // Load the NOVA GDT, reload segment registers and activate the TSS.
        arch::x86_64::gdt::activate();

        serial::write_line("[CPU] NOVA GDT loaded.");
        serial::write_line("[CPU] Kernel segment registers reloaded.");
        serial::write_line("[CPU] Task State Segment activated.");

        // Replace the temporary IDT with the permanent NOVA IDT.
        arch::x86_64::idt::activate();

        serial::write_line("[CPU] Permanent NOVA IDT loaded.");
        serial::write_line("[CPU] 32 CPU exception gates active.");
        serial::write_line("[CPU] Descriptor table activation successful.");

        // Interrupts deliberately remain disabled.
        // PIC/APIC initialization and interrupt routing are future work.
        serial::write_line("[CPU] External interrupts remain disabled.");

        serial::write_line("[GRAPHICS] Requesting framebuffer.");
    }

    report_memory_discovery();

    let framebuffer_response =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!(FRAMEBUFFER_REQUEST.response)) };

    match unsafe { Display::from_limine(framebuffer_response) } {
        Ok(mut display) => {
            let info = display.info();

            unsafe {
                serial::write_line("[GRAPHICS] Framebuffer initialized.");

                serial::write_string("[GRAPHICS] Resolution: ");
                write_number(info.width as u64);
                serial::write_string("x");
                write_number(info.height as u64);
                serial::write_line("");

                serial::write_string("[GRAPHICS] Pitch: ");
                write_number(info.pitch as u64);
                serial::write_string(" bytes, ");
                write_number(info.bits_per_pixel as u64);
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
