#![no_std]
#![no_main]

//! NOVA OS kernel executable.
//!
//! Architecture: x86-64
//! Bootloader: Limine
//! Firmware: UEFI

use core::arch::asm;
use core::mem::MaybeUninit;
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicBool, Ordering};

use nova_boot_protocol::{
    BaseRevisionTag, BootloaderInfoRequest, FramebufferRequest, HhdmRequest, LIMINE_BASE_REVISION,
    MemoryMapRequest, MemoryMapResponse, REQUESTS_END_MARKER, REQUESTS_START_MARKER, RsdpRequest,
};

use nova_graphics::{CHARACTER_ADVANCE, Color, Display, GLYPH_HEIGHT, GraphicsError};
use nova_kernel::{KERNEL_ARCHITECTURE, KERNEL_NAME, KERNEL_STAGE, KERNEL_VERSION};
use nova_memory::{
    HhdmSummary, PAGE_SIZE,
    frame::{FrameAllocator, FrameRegion},
    inspect_limine_hhdm, inspect_limine_memory_map,
};

mod arch;
mod bootslot;
mod capability;
mod display_service;
mod drivers;
mod hardware;
mod heap;
mod ipc;
mod logging;
mod nexe;
mod power;
mod principal;
mod process;
mod sched;
mod serial;
mod service;
mod service_images;
mod shared_surface;
mod terminal_image;
mod user_images;
mod user_sched;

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

/// Requests the ACPI RSDP address.
#[used]
#[unsafe(link_section = ".limine_requests")]
static mut RSDP_REQUEST: RsdpRequest = RsdpRequest::new();

/// Marks the end of the Limine request region.
#[used]
#[unsafe(link_section = ".limine_requests_end")]
static REQUESTS_END: [u64; 2] = REQUESTS_END_MARKER;

// ============================================================
// PHYSICAL MEMORY ALLOCATOR STORAGE
// ============================================================

/// Maximum number of discontiguous usable physical memory regions.
///
/// A memory map can have at most one usable region per entry, so this
/// capacity matches the validated memory-map entry limit. The table lives in
/// static BSS and does not consume bootloader stack.
const MAX_FRAME_REGIONS: usize = nova_memory::MAX_MEMORY_MAP_ENTRIES;

/// Maximum number of 64-bit bitmap words.
///
/// Each bit represents one 4 KiB physical frame. 262,144 words provide
/// tracking for 16,777,216 frames, or 64 GiB, and use 2 MiB of static BSS.
///
/// This is an explicit capacity limit. If a machine reports more usable
/// memory than the bitmap can track, initialization fails with
/// `BitmapCapacityExceeded` and the kernel halts. The allocator never
/// silently ignores usable memory.
const MAX_FRAME_BITMAP_WORDS: usize = 262_144;

/// Static storage for physical memory region metadata.
static mut FRAME_REGIONS: [FrameRegion; MAX_FRAME_REGIONS] =
    [FrameRegion::EMPTY; MAX_FRAME_REGIONS];

/// Static allocation bitmap for physical memory frames.
static mut FRAME_BITMAP: [u64; MAX_FRAME_BITMAP_WORDS] = [0; MAX_FRAME_BITMAP_WORDS];

/// Persistent physical frame allocator instance.
///
/// The allocator is initialized once during early boot. The kernel is
/// currently single-core at this stage, with external interrupts disabled.
static mut FRAME_ALLOCATOR: MaybeUninit<FrameAllocator<'static>> = MaybeUninit::uninit();

/// True after the physical frame allocator has been initialized.
///
/// Read-only system-information syscalls check this before they touch the
/// allocator storage, so an uninitialized allocator can never be read.
pub(crate) static FRAME_ALLOCATOR_READY: AtomicBool = AtomicBool::new(false);

// ============================================================
// CPU CONTROL
// ============================================================

/// Halts the processor permanently.
pub(crate) fn halt() -> ! {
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
pub(crate) fn write_number(mut value: u64) {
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
pub(crate) fn write_hex_u64(value: u64) {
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
// MEMORY DISCOVERY
// ============================================================

/// Reports the bootloader memory map and HHDM discovery on COM1.
///
/// The memory map is validated independently of allocator initialization.
/// The physical frame allocator performs its own validation before it is
/// allowed to manage usable physical memory.
///
/// HHDM validation is reported separately because the frame allocator
/// manages physical addresses and does not directly dereference them.
///
/// Returns the validated memory-map response pointer and HHDM summary so the
/// live translation diagnostic can reuse them, or `None` when a response is
/// missing or invalid.
fn report_memory_discovery() -> Option<(*mut MemoryMapResponse, HhdmSummary)> {
    let map_response =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!(MEMORY_MAP_REQUEST.response)) };

    let summary = match unsafe { inspect_limine_memory_map(map_response) } {
        Ok(summary) => summary,

        Err(error) => {
            unsafe {
                serial::write_string("[MEMORY] Memory map validation failed: ");
                serial::write_line(error.description());
            }

            return None;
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
        Ok(hhdm) => {
            unsafe {
                serial::write_string("[MEMORY] HHDM base: ");
                write_hex_u64(hhdm.offset);
                serial::write_line("");

                serial::write_line("[MEMORY] Memory map validation successful.");
            }

            Some((map_response, hhdm))
        }

        Err(error) => {
            unsafe {
                serial::write_string("[MEMORY] HHDM validation failed: ");
                serial::write_line(error.description());
            }

            None
        }
    }
}

// ============================================================
// PHYSICAL FRAME ALLOCATOR INITIALIZATION
// ============================================================

/// Initializes the physical frame allocator using Limine's memory map.
///
/// The allocator manages usable physical memory in 4 KiB frames. Its region
/// metadata and bitmap are stored in static kernel memory.
///
/// Before returning success, this function allocates one physical frame,
/// releases it, and verifies that the available-frame count is restored.
///
/// Returns `false` if initialization or the allocation verification fails.
fn initialize_frame_allocator() -> bool {
    let map_response =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!(MEMORY_MAP_REQUEST.response)) };

    // Obtain the allocator's persistent metadata storage.
    //
    // Safety: these static buffers are exclusively used during this
    // one-time early boot initialization.
    let regions: &'static mut [FrameRegion; MAX_FRAME_REGIONS] =
        unsafe { &mut *core::ptr::addr_of_mut!(FRAME_REGIONS) };

    let bitmap: &'static mut [u64; MAX_FRAME_BITMAP_WORDS] =
        unsafe { &mut *core::ptr::addr_of_mut!(FRAME_BITMAP) };

    // Initialize the physical frame allocator from the Limine memory map.
    //
    // Safety: Limine's memory-map response, pointer array and entries remain
    // valid and unchanged during this early boot initialization.
    let allocator =
        match unsafe { FrameAllocator::initialize_limine(map_response, regions, bitmap) } {
            Ok(allocator) => allocator,

            Err(error) => {
                unsafe {
                    serial::write_string("[MEMORY] Frame allocator initialization failed: ");
                    serial::write_line(error.description());
                }

                return false;
            }
        };

    // Persist the allocator in static storage.
    //
    // Safety: this is the allocator's first and only initialization.
    unsafe {
        core::ptr::addr_of_mut!(FRAME_ALLOCATOR).write(MaybeUninit::new(allocator));
    }
    FRAME_ALLOCATOR_READY.store(true, Ordering::Release);

    // Obtain exclusive access to the initialized allocator.
    //
    // Safety: initialization occurs once, before external interrupts,
    // additional processors or other allocator users are enabled.
    let allocator = unsafe { (&mut *core::ptr::addr_of_mut!(FRAME_ALLOCATOR)).assume_init_mut() };

    unsafe {
        serial::write_line("[MEMORY] Physical frame allocator initialized.");

        serial::write_string("[MEMORY] Managed regions: ");
        write_number(allocator.region_count() as u64);
        serial::write_line("");

        serial::write_string("[MEMORY] Total managed frames: ");
        write_number(allocator.total_frames() as u64);
        serial::write_line("");

        serial::write_string("[MEMORY] Available frames: ");
        write_number(allocator.available_frames() as u64);
        serial::write_line("");

        serial::write_string("[MEMORY] Managed physical memory: ");
        write_number(allocator.total_frames() as u64 * PAGE_SIZE);
        serial::write_string(" bytes (");
        write_number(allocator.total_frames() as u64 * PAGE_SIZE / 1024 / 1024);
        serial::write_line(" MiB)");
    }

    // Verify that a physical frame can be allocated.
    let available_before = allocator.available_frames();

    let frame = match allocator.allocate_frame() {
        Ok(address) => address,

        Err(error) => {
            unsafe {
                serial::write_string("[MEMORY] Physical frame allocation failed: ");
                serial::write_line(error.description());
            }

            return false;
        }
    };

    unsafe {
        serial::write_string("[MEMORY] Test frame allocated at: ");
        write_hex_u64(frame);
        serial::write_line("");
    }

    // Release the test frame.
    if let Err(error) = allocator.free_frame(frame) {
        unsafe {
            serial::write_string("[MEMORY] Physical frame release failed: ");
            serial::write_line(error.description());
        }

        return false;
    }

    // Verify allocator accounting was restored.
    if allocator.available_frames() != available_before {
        unsafe {
            serial::write_line("[MEMORY] ERROR: Frame allocator accounting mismatch.");
        }

        return false;
    }

    unsafe {
        serial::write_line("[MEMORY] Test frame released successfully.");
        serial::write_line("[MEMORY] Frame allocation verification passed.");
    }

    true
}

// ============================================================
// GRAPHICAL BOOT SCREEN
// ============================================================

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
// EARLY BOOT DIAGNOSTICS
// ============================================================

/// Returns a short label for a framebuffer validation error.
fn graphics_error_reason(error: GraphicsError) -> &'static str {
    match error {
        GraphicsError::MissingResponse => "no framebuffer response",
        GraphicsError::NoFramebuffer => "no framebuffer available",
        GraphicsError::InvalidDimensions => "invalid framebuffer dimensions",
        GraphicsError::UnsupportedFormat => "unsupported framebuffer format",
        GraphicsError::InvalidAddress => "invalid framebuffer address",
    }
}

/// Renders the boot screen as early as possible.
///
/// Rendering proves that the kernel was entered and that the bootloader-provided
/// framebuffer is writable. A failure is reported on serial and does not stop
/// boot, because later initialization reports the same display error in detail.
fn render_early_boot_screen() {
    let framebuffer_response =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!(FRAMEBUFFER_REQUEST.response)) };

    match unsafe { Display::from_limine(framebuffer_response) } {
        Ok(mut display) => {
            render_boot_screen(&mut display);

            unsafe {
                serial::write_line("[GRAPHICS] Early boot screen rendered.");
            }
        }

        Err(error) => unsafe {
            serial::write_string("[GRAPHICS] Early boot screen unavailable: ");
            serial::write_line(graphics_error_reason(error));
        },
    }
}

/// Draws a visible failure screen when the framebuffer is usable.
///
/// The stage and detail strings are fixed ASCII messages from kernel code, so
/// they always fit on a 640-pixel-wide display at the chosen scale.
fn render_failure_screen(display: &mut Display, stage: &str, detail: &str) {
    let info = display.info();
    let width = info.width;
    let height = info.height as i32;
    let primary = Color::NOVA_TEXT;
    let secondary = Color::NOVA_SECONDARY;
    let alert = Color::new(225, 72, 72);

    display.clear(Color::new(10, 14, 24));
    display.fill_rect(0, 0, width as u32, 6, alert);
    display.fill_rect(0, height.saturating_sub(6), width as u32, 6, alert);

    let title_y = (height / 4).max(24);
    display.draw_text_centered(title_y, "NOVA OS COULD NOT START", primary, 2);

    let stage_label_y = title_y + 52;
    display.draw_text_centered(stage_label_y, "BOOT STAGE", secondary, 1);
    display.draw_text_centered(stage_label_y + 22, stage, alert, 2);
    display.draw_text_centered(stage_label_y + 64, detail, primary, 1);
    display.draw_text_centered(
        height.saturating_sub(52),
        "Take a photo of this screen.",
        secondary,
        1,
    );
    display.draw_text_centered(
        height.saturating_sub(34),
        "Serial diagnostics use COM1 at 115200 baud.",
        secondary,
        1,
    );
}

/// Reports a fatal early boot failure on serial and, when possible, on screen.
fn boot_failed_screen(stage: &str, detail: &str) -> ! {
    unsafe {
        serial::write_string("[BOOT] FAILED at ");
        serial::write_string(stage);
        serial::write_string(": ");
        serial::write_line(detail);
    }

    let framebuffer_response =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!(FRAMEBUFFER_REQUEST.response)) };

    match unsafe { Display::from_limine(framebuffer_response) } {
        Ok(mut display) => {
            render_failure_screen(&mut display, stage, detail);

            unsafe {
                serial::write_line("[GRAPHICS] Boot failure screen rendered.");
            }
        }

        Err(error) => unsafe {
            serial::write_string("[GRAPHICS] Boot failure screen unavailable: ");
            serial::write_line(graphics_error_reason(error));
        },
    }

    unsafe {
        serial::write_line("[BOOT] Kernel initialization halted.");
    }

    halt()
}

// ============================================================
// KERNEL ENTRY POINT
// ============================================================

/// Initial NOVA kernel entry point.
#[unsafe(no_mangle)]
#[allow(unreachable_code)]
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

        let _ = bootslot::detect();

        render_early_boot_screen();

        let _ = logging::report();

        #[cfg(feature = "exception-test")]
        serial::write_line("[TEST] Controlled CPU exception test build.");

        #[cfg(feature = "storage-probe-test")]
        serial::write_line("[TEST] Storage probe test build.");
        #[cfg(feature = "storage-write-test")]
        serial::write_line("[TEST] Storage write test build.");

        // Identify the processor and report its capabilities.
        let cpu = arch::x86_64::cpuid::report();

        if !cpu.features.contains(nova_cpu::cpuid::Feature::LongMode) {
            boot_failed_screen("CPU", "64-bit long mode is required");
        }
    }

    // Detect paging capabilities and validate the live paging state.
    // This is read-only: the page tables that Limine installed stay in place,
    // and no control register is written. The snapshot is reused later by the
    // live translation diagnostic.
    let Some(paging) = arch::x86_64::paging::capabilities::report() else {
        boot_failed_screen("paging", "live paging-state validation failed");
    };

    unsafe {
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

        // Read the live processor state back and validate it.
        if !arch::x86_64::validation::validate_descriptors() {
            boot_failed_screen("descriptors", "GDT, IDT and TSS validation failed");
        }

        // Interrupts deliberately remain disabled until the APIC timer and
        // controlled I/O APIC route are initialized after the page-table switch.
        serial::write_line("[CPU] External interrupts remain disabled.");

        serial::write_line("[GRAPHICS] Requesting framebuffer.");
    }

    // Discover and validate the bootloader memory map and HHDM.
    let discovery = report_memory_discovery();

    if discovery.is_none() {
        boot_failed_screen("memory discovery", "memory map or HHDM validation failed");
    }

    // The validated MADT and MCFG stay alive until the ECAM probe and the
    // APIC register reads after the switch.
    let mut acpi_tables = None;

    // Translate live addresses before the frame allocator can reclaim
    // bootloader memory. Limine keeps its page tables in
    // bootloader-reclaimable memory, so the tables must still belong to the
    // bootloader. This is a diagnostic: a failure is reported and boot goes
    // on so unrelated initialization is not affected.
    match discovery {
        Some((memory_map, hhdm)) => {
            let framebuffer_response = unsafe {
                core::ptr::read_volatile(core::ptr::addr_of!(FRAMEBUFFER_REQUEST.response))
            };

            arch::x86_64::paging::translate::report(memory_map, hhdm, paging, framebuffer_response);

            // Parse ACPI tables before the frame allocator runs and before the
            // CR3 switch. Limine still owns the page tables and the HHDM.
            acpi_tables = arch::x86_64::acpi::report(memory_map, hhdm, paging);

            if acpi_tables.is_none() {
                boot_failed_screen("ACPI", "RSDP, XSDT and MADT discovery failed");
            }

            // Define PAT entry 4 as uncacheable before any device window is
            // mapped. A CPU without PAT stops boot because APIC MMIO is unsafe
            // without an uncacheable mapping.
            if acpi_tables.is_some()
                && let Err(reason) = arch::x86_64::pat::initialize()
            {
                unsafe {
                    serial::write_string("[BOOT] PAT initialization failed: ");
                    serial::write_line(reason);
                }

                boot_failed_screen("PAT", "page attribute table initialization failed");
            }

            // Build the immutable reservation set once before any page-table
            // store or active-tree handle can reference it.
            if let Err(error) = arch::x86_64::paging::store::prepare_reservations(memory_map) {
                unsafe {
                    serial::write_string("[MEMORY] Reservation preparation failed: ");
                    serial::write_line(error.description());
                }

                boot_failed_screen("page tables", "reserved-range preparation failed");
            }
        }

        None => unsafe {
            serial::write_line("[MEMORY] Live page-table translation skipped.");
        },
    }

    // Initialize the physical frame allocator.
    if !initialize_frame_allocator() {
        boot_failed_screen(
            "memory allocator",
            "physical frame allocator initialization failed",
        );
    }

    // Verify the NOVA page-table store against the live memory map.
    //
    // The test allocates new frames and does not change the live page tables
    // or CR3. A failure stops boot because the next milestone depends on it.
    if let Some((memory_map, hhdm)) = discovery {
        // Safety: the allocator was initialized once and is used only by this
        // single-core early boot code.
        let allocator =
            unsafe { (&mut *core::ptr::addr_of_mut!(FRAME_ALLOCATOR)).assume_init_mut() };

        if !arch::x86_64::paging::store::self_test(
            allocator,
            memory_map,
            hhdm,
            paging.capabilities,
            paging.state,
        ) {
            boot_failed_screen("page tables", "page-table store self-test failed");
        }

        if !arch::x86_64::paging::clone::self_test(allocator, memory_map, hhdm, paging) {
            boot_failed_screen("page tables", "mapping clone self-test failed");
        }

        // Load the cloned tree into CR3. The switch checks every live address,
        // including the stack that Limine owns, and loads Limine's CR3 again
        // when a check fails. A failure stops boot.
        let framebuffer_response =
            unsafe { core::ptr::read_volatile(core::ptr::addr_of!(FRAMEBUFFER_REQUEST.response)) };

        if !arch::x86_64::paging::switch::activate(
            allocator,
            memory_map,
            hhdm,
            paging,
            acpi_tables.as_ref().map(|tables| &tables.madt),
            framebuffer_response,
        ) {
            boot_failed_screen("page tables", "CR3 switch failed; Limine tables restored");
        }

        // Exercise page and full-address-space invalidation on the live tree.
        // A failure stops boot because the mapping API depends on it.
        if !arch::x86_64::paging::tlb::self_test(paging) {
            boot_failed_screen("TLB", "invalidation self-test failed");
        }

        // The heap window is mapped and active now. Initialize the allocator
        // and prove that allocation, writes and release work on real pages.
        if let Err(reason) = heap::initialize() {
            unsafe {
                serial::write_string("[BOOT] Heap initialization failed: ");
                serial::write_line(reason);
            }

            boot_failed_screen("heap", "heap initialization failed");
        }

        if !heap::self_test() {
            boot_failed_screen("heap", "heap self-test failed");
        }

        // Probe PCI Express ECAM on the active tree. One 1 MiB bus window is
        // mapped, read and unmapped at a time. A failure is reported and
        // legacy Configuration Mechanism #1 remains the fallback.
        if let Some(tables) = acpi_tables.as_ref() {
            if let Some(mcfg) = tables.mcfg.as_ref() {
                match arch::x86_64::paging::switch::open_active(allocator, hhdm, paging) {
                    Ok(mut ecam_table) => {
                        arch::x86_64::ecam::probe(&mut ecam_table, mcfg, memory_map, paging);

                        // Retry any cleanup left pending by a window unmap
                        // before this short-lived adopted handle drops.
                        if ecam_table.has_pending_cleanup()
                            && ecam_table.retry_adopted_cleanup().is_err()
                        {
                            unsafe {
                                serial::write_line(
                                    "[ECAM] Pending page-table cleanup could not be completed.",
                                );
                            }
                        }
                    }
                    Err(reason) => unsafe {
                        serial::write_string("[ECAM] Active page table not available: ");
                        serial::write_line(reason);
                        serial::write_line("[ECAM] Legacy PCI access remains in use.");
                    },
                }
            } else {
                unsafe {
                    serial::write_line(
                        "[ECAM] No validated MCFG region; legacy PCI access remains in use.",
                    );
                }
            }
        }

        // The APIC windows are mapped and active now. Read the controller
        // registers. A failure stops boot because later interrupt work depends
        // on the same windows and attributes.
        if let Some(tables) = acpi_tables.as_ref() {
            let topology = &tables.madt;
            if !arch::x86_64::apic::report(paging, Some(topology)) {
                boot_failed_screen("APIC", "controller register access failed");
            }

            if let Err(reason) = arch::x86_64::interrupts::initialize(topology) {
                unsafe {
                    serial::write_string("[BOOT] Interrupt initialization failed: ");
                    serial::write_line(reason);
                }

                boot_failed_screen("interrupts", "interrupt initialization failed");
            }

            if !arch::x86_64::interrupts::run_controlled_test() {
                boot_failed_screen("interrupts", "controlled interrupt test failed");
            }

            if !arch::x86_64::interrupts::run_vector_claim_regression() {
                boot_failed_screen("interrupts", "IRQ vector claim regression failed");
            }

            // Enable native x87/SSE state and load the default state before
            // any user task can execute floating-point or SIMD instructions.
            // Safety: the kernel is at CPL0 and this boot path disables
            // maskable interrupts before touching CR0/CR4 or x87/SSE state.
            if let Err(reason) = unsafe {
                core::arch::asm!("cli", options(nomem, nostack));
                arch::x86_64::fpu::initialize()
            } {
                unsafe {
                    serial::write_string("[BOOT] FPU initialization failed: ");
                    serial::write_line(reason);
                }

                boot_failed_screen("FPU", "x87/SSE initialization failed");
            }

            // Install the software syscall gate before the scheduler test can
            // call it.
            if let Err(reason) = arch::x86_64::syscall::initialize() {
                unsafe {
                    serial::write_string("[BOOT] Syscall initialization failed: ");
                    serial::write_line(reason);
                }

                boot_failed_screen("syscalls", "syscall gate initialization failed");
            }

            if !sched::run() {
                boot_failed_screen("scheduler", "scheduler self-test failed");
            }
        }
    } else {
        unsafe {
            serial::write_line("[MEMORY] Page-table store self-test skipped.");
        }
    }

    // Discover and identify PCI hardware. BAR probing uses the legacy
    // configuration mechanism and leaves every value restored.
    let boot_memory_map = discovery
        .map(|(memory_map, _)| memory_map)
        .unwrap_or(core::ptr::null_mut());
    report_pci_discovery(boot_memory_map);

    // The edu driver test owns one mapped BAR and one MSI vector only for its
    // bounded run. It is skipped when QEMU did not add the device.
    if let Some((memory_map, hhdm)) = discovery {
        hardware::initialize(memory_map, hhdm, paging);
        run_driver_test(memory_map, hhdm, paging);
    }

    // The read-only ATA path is compiled only into the dedicated block-test
    // build. Ordinary boot never probes or reads an ATA device.
    #[cfg(feature = "block-test")]
    drivers::ata::report();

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

            // Hand the validated display to the kernel-owned bounded surface
            // service. Ring-3 clients never receive framebuffer access.
            display_service::initialize(display);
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

    // The keyboard self-test runs after all other boot-stage hardware work so
    // it cannot disturb earlier tests. Without injected input it skips cleanly
    // instead of failing a manual or physical boot.
    if !drivers::keyboard::run() {
        unsafe {
            serial::write_line("[BOOT] PS/2 keyboard self-test failed.");
        }
    }

    unsafe {
        serial::write_line("[BOOT] NOVA kernel is alive.");
    }

    // The normal product build starts the persistent keyboard and pointer
    // services and then the supervisor-owned startup and neutral session.
    // Terminal is launched only on an explicit user request.
    #[cfg(not(any(
        feature = "exception-test",
        feature = "page-fault-test",
        feature = "block-test"
    )))]
    {
        // Verify the signed `.nexe` containers embedded by the production ISO
        // build before any trusted user-space service is launched.
        #[cfg(nova_signed_nexe)]
        nexe::run_embedded_nexe_self_test();

        let keyboard_service_ok = match drivers::keyboard::start_service() {
            Ok(()) => true,
            Err(reason) => {
                unsafe {
                    serial::write_string("[INPUT] Persistent keyboard service failed: ");
                    serial::write_line(reason);
                }
                false
            }
        };

        if keyboard_service_ok {
            let _ = user_sched::run_blocking_tests();
            // Mouse support is additive; failure never prevents keyboard-only
            // boot or session startup.
            let _ = drivers::mouse::start_service();
        }

        // Bounded ring-3 security self-tests run before the real Terminal.
        // The probe owns no surface or input capability, so valid requests
        // must fail with ERROR_PERMISSION while malformed arguments are
        // rejected safely. The exit and fault variants receive ownership and
        // preserve kernel state, resources and scheduler continuity.
        let security_ok = user_sched::run_security_probe(terminal_image::SECURITY_PROBE_ELF)
            && user_sched::run_terminal_exit_test(terminal_image::TERMINAL_EXIT_TEST_ELF)
            && user_sched::run_survivor_after_exit(terminal_image::SURVIVOR_PROBE_ELF)
            && user_sched::run_terminal_fault_test(terminal_image::TERMINAL_FAULT_TEST_ELF)
            && user_sched::run_survivor_after_fault(terminal_image::SURVIVOR_PROBE_ELF);

        if security_ok {
            unsafe {
                serial::write_line("[SEC] Security self-tests passed.");
            }
        } else {
            unsafe {
                serial::write_line("[SEC] Security self-tests FAILED.");
            }
        }

        if security_ok {
            let supervisor_ok = user_sched::run_supervisor(service_images::SUPERVISOR_ELF);

            unsafe {
                if supervisor_ok {
                    serial::write_line("[SVC] Supervisor completed; kernel remains intact.");
                } else {
                    serial::write_line("[SVC] Supervisor ended without a clean cleanup check.");
                }
            }
        }
    }

    // The controlled page-fault test runs only in its dedicated build. It reads
    // one canonical address that the active tree does not map. The page-fault
    // handler must report that address from CR2 and decode the error code.
    #[cfg(feature = "page-fault-test")]
    #[allow(unreachable_code)]
    unsafe {
        use core::ptr::read_volatile;

        serial::write_line("[TEST] Controlled page-fault test build.");
        serial::write_string("[TEST] Triggering page fault at ");
        write_hex_u64(arch::x86_64::idt::CONTROLLED_FAULT_ADDRESS);
        serial::write_line("");

        let address = arch::x86_64::idt::CONTROLLED_FAULT_ADDRESS as *const u64;
        let value = read_volatile(address);

        serial::write_string("[TEST] ERROR: the page fault did not happen. Value read: ");
        write_hex_u64(value);
        serial::write_line("");
    }

    // The controlled exception test runs only in the dedicated build and only
    // after ordinary initialization and the liveness marker have completed.
    #[cfg(feature = "exception-test")]
    #[allow(unreachable_code)]
    unsafe {
        serial::write_line("[TEST] IST stack probe sequence starting.");
        arch::x86_64::idt::run_ist_probes();
        serial::write_line("[TEST] IST stack probe sequence complete.");

        serial::write_line("[TEST] Triggering invalid opcode (UD2).");
        asm!("ud2");

        serial::write_line("[TEST] ERROR: UD2 did not raise an exception.");
        halt();
    }

    unsafe {
        serial::write_line("[BOOT] CPU entering halt state.");
        serial::write_line("========================================");
    }

    halt();
}

// ============================================================
// PCI HARDWARE DISCOVERY
// ============================================================

/// Enumerates PCI devices and reports their identities over COM1.
/// Returns a short name for one memory-map type.
fn memory_type_label(kind: nova_memory::MemoryType) -> &'static str {
    use nova_memory::MemoryType;

    match kind {
        MemoryType::Usable => "usable RAM",
        MemoryType::Reserved => "reserved",
        MemoryType::AcpiReclaimable => "ACPI reclaimable",
        MemoryType::AcpiNvs => "ACPI NVS",
        MemoryType::BadMemory => "bad memory",
        MemoryType::BootloaderReclaimable => "bootloader reclaimable",
        MemoryType::ExecutableAndModules => "kernel or module",
        MemoryType::Framebuffer => "framebuffer",
        MemoryType::ReservedMapped => "reserved and mapped",
    }
}

const MAX_REPORTED_PCI_RESOURCES: usize = 64;

/// PCI resources claimed by the boot probe. No resource is mapped here.
static mut PCI_RESOURCES: drivers::pci::ResourceTable<MAX_REPORTED_PCI_RESOURCES> =
    drivers::pci::ResourceTable::empty();

/// Legacy PCI inventory kept for driver matching.
static mut PCI_INVENTORY: [drivers::pci::PciDevice; drivers::pci::MAX_PCI_DEVICES] =
    [drivers::pci::PciDevice::EMPTY; drivers::pci::MAX_PCI_DEVICES];

/// Number of valid entries in `PCI_INVENTORY`.
static mut PCI_INVENTORY_COUNT: usize = 0;

/// Returns the boot PCI inventory slice.
pub(crate) fn pci_inventory_snapshot() -> &'static [drivers::pci::PciDevice] {
    // Safety: the inventory was filled once during single-core boot and is
    // only read after that point.
    unsafe {
        let count = (*core::ptr::addr_of!(PCI_INVENTORY_COUNT)).min(drivers::pci::MAX_PCI_DEVICES);
        core::slice::from_raw_parts(
            core::ptr::addr_of!(PCI_INVENTORY).cast::<drivers::pci::PciDevice>(),
            count,
        )
    }
}

/// Copies the claimed PCI resources into a caller buffer.
pub(crate) fn pci_resources_snapshot(out: &mut [Option<drivers::pci::PciResource>; 64]) -> usize {
    // Safety: the resource table was filled once during single-core boot and
    // is only read after that point.
    unsafe {
        let mut count = 0usize;
        for resource in (&*core::ptr::addr_of!(PCI_RESOURCES)).iter() {
            if count >= out.len() {
                break;
            }
            out[count] = Some(resource);
            count += 1;
        }
        count
    }
}

/// Returns whether every page of one memory BAR is firmware-reserved.
///
/// The caller rejects an unknown size before this check, because an unknown
/// range cannot prove that every page is safe.
fn memory_resource_is_reserved(
    memory_map: *mut MemoryMapResponse,
    resource: &drivers::pci::PciResource,
) -> bool {
    use drivers::pci::ResourceType;
    use nova_memory::MemoryType;

    if resource.resource_type == ResourceType::Io {
        return true;
    }

    if memory_map.is_null() || !resource.base.is_multiple_of(nova_memory::PAGE_SIZE) {
        return false;
    }

    let Some(size) = resource.size else {
        return false;
    };

    if size == 0 || size > 64 * 1024 * 1024 {
        return false;
    }

    let pages = size.div_ceil(nova_memory::PAGE_SIZE);

    for page in 0..pages {
        let Some(offset) = page.checked_mul(nova_memory::PAGE_SIZE) else {
            return false;
        };
        let Some(physical) = resource.base.checked_add(offset) else {
            return false;
        };

        match arch::x86_64::acpi::page_kind_optional(memory_map, physical) {
            // An unlisted page is a PCI MMIO hole. It is not RAM and is safe
            // from the memory-map point of view. Reserved pages are firmware
            // MMIO. Every RAM, ACPI, framebuffer or kernel page is rejected.
            Ok(None | Some(MemoryType::Reserved | MemoryType::ReservedMapped)) => {}
            Ok(Some(kind)) => unsafe {
                serial::write_string("[RES] Memory type for ");
                write_hex_u64(physical);
                serial::write_string(": ");
                serial::write_line(memory_type_label(kind));
                return false;
            },
            Err(reason) => unsafe {
                serial::write_string("[RES] Memory lookup for ");
                write_hex_u64(physical);
                serial::write_string(" failed: ");
                serial::write_line(reason);
                return false;
            },
        }
    }

    true
}

/// Reports and claims the resources of one probed device.
fn claim_device_resources(
    device: &drivers::pci::PciDevice,
    probed: drivers::pci::ProbedBars,
    memory_map: *mut MemoryMapResponse,
    resources: &mut drivers::pci::ResourceTable<MAX_REPORTED_PCI_RESOURCES>,
    rejected: &mut usize,
) {
    use drivers::pci::PciResource;

    for entry in probed.bars.iter().flatten() {
        let resource = PciResource::from_bar(device.address, entry.bar, entry.size);

        if entry.size.is_none() {
            unsafe {
                serial::write_string("[RES] Rejected: ");
                write_number(device.address.segment as u64);
                serial::write_string(":");
                write_number(device.address.bus as u64);
                serial::write_string(":");
                write_number(device.address.device as u64);
                serial::write_string(".");
                write_number(device.address.function as u64);
                serial::write_string(" BAR");
                write_number(entry.bar.index as u64);
                serial::write_string(": ");
                serial::write_line("the PCI resource size is unknown.");
            }

            *rejected += 1;
            continue;
        }

        if !memory_resource_is_reserved(memory_map, &resource) {
            unsafe {
                serial::write_string("[RES] Rejected: ");
                write_number(device.address.segment as u64);
                serial::write_string(":");
                write_number(device.address.bus as u64);
                serial::write_string(":");
                write_number(device.address.device as u64);
                serial::write_string(".");
                write_number(device.address.function as u64);
                serial::write_string(" BAR");
                write_number(entry.bar.index as u64);
                serial::write_string(" base=");
                write_hex_u64(entry.bar.base);
                serial::write_string(" size=");
                match entry.size {
                    Some(size) => write_number(size),
                    None => serial::write_string("unknown"),
                }
                serial::write_line(" is not reserved MMIO space.");
            }

            *rejected += 1;
            continue;
        }

        match resources.claim(resource) {
            Ok(()) => unsafe {
                serial::write_string("[RES] ");
                write_number(device.address.segment as u64);
                serial::write_string(":");
                write_number(device.address.bus as u64);
                serial::write_string(":");
                write_number(device.address.device as u64);
                serial::write_string(".");
                write_number(device.address.function as u64);
                serial::write_string(" BAR");
                write_number(entry.bar.index as u64);
                serial::write_string(" ");
                serial::write_string(match entry.bar.kind {
                    drivers::pci::BarKind::Io => "io",
                    drivers::pci::BarKind::Memory32 => "mem32",
                    drivers::pci::BarKind::Memory64 => "mem64",
                });
                serial::write_string(" base=");
                write_hex_u64(entry.bar.base);

                match entry.size {
                    Some(size) => {
                        serial::write_string(" size=");
                        write_number(size);
                    }
                    None => serial::write_string(" size=unknown"),
                }

                serial::write_string(" prefetch=");
                serial::write_line(if entry.bar.prefetchable {
                    "yes."
                } else {
                    "no."
                });
            },
            Err(error) => unsafe {
                serial::write_string("[RES] Rejected: ");
                write_number(device.address.segment as u64);
                serial::write_string(":");
                write_number(device.address.bus as u64);
                serial::write_string(":");
                write_number(device.address.device as u64);
                serial::write_string(".");
                write_number(device.address.function as u64);
                serial::write_string(" BAR");
                write_number(entry.bar.index as u64);
                serial::write_string(": ");
                serial::write_line(error.description());
            },
        }
    }
}

/// Enumerates PCI devices, probes BAR sizes safely and claims resources.
fn report_pci_discovery(memory_map: *mut MemoryMapResponse) {
    let mut inventory = [drivers::pci::PciDevice::EMPTY; drivers::pci::MAX_PCI_DEVICES];

    let summary = drivers::pci::enumerate(&arch::x86_64::pci::LegacyPciConfig, &mut inventory);

    unsafe {
        serial::write_line("[PCI] PCI configuration access initialized.");

        serial::write_string("[PCI] Devices discovered: ");
        write_number(summary.total_found as u64);
        serial::write_line("");

        serial::write_string("[PCI] Devices stored: ");
        write_number(summary.stored_count as u64);
        serial::write_line("");

        if summary.truncated {
            serial::write_line("[PCI] WARNING: Hardware inventory capacity reached.");
        }

        for device in &inventory[..summary.stored_count] {
            serial::write_string("[PCI] ");

            write_number(device.address.bus as u64);
            serial::write_string(":");
            write_number(device.address.device as u64);
            serial::write_string(".");
            write_number(device.address.function as u64);

            serial::write_string(" vendor=");
            write_hex_u64(device.vendor_id as u64);

            serial::write_string(" device=");
            write_hex_u64(device.device_id as u64);

            serial::write_string(" revision=");
            write_hex_u64(device.revision_id as u64);

            serial::write_string(" class=");
            write_hex_u64(device.class_code as u64);

            serial::write_string(" subclass=");
            write_hex_u64(device.subclass as u64);

            serial::write_string(" prog_if=");
            write_hex_u64(device.programming_interface as u64);

            serial::write_string(" segment=");
            write_hex_u64(device.address.segment as u64);

            serial::write_line("");
        }

        serial::write_line("[PCI] Enumeration complete.");
    }

    let mut resources = drivers::pci::ResourceTable::<MAX_REPORTED_PCI_RESOURCES>::empty();
    let mut rejected = 0usize;
    let mut probed_devices = 0usize;

    unsafe {
        serial::write_line("[RES] BAR probe started.");
    }

    for device in &inventory[..summary.stored_count] {
        if device.header_type & 0x7f != 0 {
            continue;
        }

        if device.class_code == 0x03 {
            unsafe {
                serial::write_string("[RES] Skip ");
                write_number(device.address.segment as u64);
                serial::write_string(":");
                write_number(device.address.bus as u64);
                serial::write_string(":");
                write_number(device.address.device as u64);
                serial::write_string(".");
                write_number(device.address.function as u64);
                serial::write_line(" display; framebuffer is active.");
            }

            continue;
        }

        let raw_bars = drivers::pci::read_bars(&arch::x86_64::pci::LegacyPciConfig, device.address);

        if raw_bars.iter().all(|value| *value == 0) {
            continue;
        }

        let probed = match unsafe {
            drivers::pci::probe_bars(&arch::x86_64::pci::LegacyPciConfig, device)
        } {
            Ok(probed) => probed,
            Err(error) => {
                unsafe {
                    serial::write_string("[RES] Probe failed for ");
                    write_number(device.address.segment as u64);
                    serial::write_string(":");
                    write_number(device.address.bus as u64);
                    serial::write_string(":");
                    write_number(device.address.device as u64);
                    serial::write_string(".");
                    write_number(device.address.function as u64);
                    serial::write_string(": ");
                    serial::write_line(error.description());
                }

                rejected += 1;

                if matches!(
                    error,
                    drivers::pci::BarProbeError::BarRestoreFailed(_)
                        | drivers::pci::BarProbeError::CommandRestoreFailed
                ) {
                    unsafe {
                        serial::write_line("[RES] Device restoration failed; halting.");
                    }

                    halt();
                }

                continue;
            }
        };

        probed_devices += 1;
        claim_device_resources(device, probed, memory_map, &mut resources, &mut rejected);
    }

    let claimed = resources.len();

    // Safety: early boot is single-core and this is the only writer.
    unsafe {
        PCI_RESOURCES = resources;
        PCI_INVENTORY = inventory;
        PCI_INVENTORY_COUNT = summary.stored_count;

        serial::write_string("[RES] Devices probed: ");
        write_number(probed_devices as u64);
        serial::write_line(".");

        serial::write_string("[RES] Resources claimed: ");
        write_number(claimed as u64);
        serial::write_string(", rejected: ");
        write_number(rejected as u64);
        serial::write_line(".");
        serial::write_line("[RES] Devices remain uninitialized; no BAR is mapped.");
    }

    arch::x86_64::ecam::report_comparison(&inventory, summary.stored_count);
}

// ============================================================
// BOUNDED DRIVER TEST
// ============================================================

/// Matches the claimed QEMU edu device and runs one bounded driver probe.
///
/// The test does not halt boot when the device is absent or the probe fails.
/// A failed device stays detected but not functional; the driver test boot
/// section requires the pass and cleanup markers.
fn run_driver_test(
    memory_map: *mut MemoryMapResponse,
    hhdm: HhdmSummary,
    paging: arch::x86_64::paging::capabilities::PagingSnapshot,
) {
    use nova_drivers::framework::{DriverDescriptor, DriverRegistry};

    const EDU_DRIVER: DriverDescriptor = DriverDescriptor {
        name: "edu",
        vendor_id: Some(drivers::edu::VENDOR_ID),
        device_id: Some(drivers::edu::DEVICE_ID),
        class_code: None,
    };

    let mut registry = DriverRegistry::<4>::empty();

    if let Err(error) = registry.register(EDU_DRIVER) {
        unsafe {
            serial::write_string("[DRIVER] Registration failed: ");
            serial::write_line(error.description());
        }

        return;
    }

    // Safety: early boot is single-core and the PCI probe stored these once.
    let inventory = unsafe {
        let count = PCI_INVENTORY_COUNT.min(drivers::pci::MAX_PCI_DEVICES);
        &(&*core::ptr::addr_of!(PCI_INVENTORY))[..count]
    };

    let Some(device) = inventory
        .iter()
        .find(|device| registry.find(device).is_some())
    else {
        unsafe {
            serial::write_line("[DRIVER] edu device not present; test skipped.");
        }

        return;
    };

    let Some(descriptor) = registry.find(device) else {
        return;
    };

    unsafe {
        serial::write_string("[DRIVER] Device matched by driver: ");
        serial::write_line(descriptor.name);
        serial::write_line("[DRIVER] Driver framework ready.");
    }

    // Safety: the resource table was stored once after the BAR probe.
    let resource = unsafe {
        (&*core::ptr::addr_of!(PCI_RESOURCES))
            .iter()
            .find(|resource| resource.address == device.address && resource.bar == 0)
    };

    let Some(resource) = resource else {
        unsafe {
            serial::write_line("[DRIVER] edu BAR0 is not claimed; probe failed.");
        }

        return;
    };

    unsafe {
        serial::write_string("[DRIVER] Claimed BAR0 base: ");
        write_hex_u64(resource.base);
        serial::write_string(", size: ");
        match resource.size {
            Some(size) => write_number(size),
            None => serial::write_string("unknown"),
        }
        serial::write_line("");
    }

    // Safety: the allocator was initialized once and no other component uses
    // it while interrupts are disabled.
    let allocator = unsafe { (&mut *core::ptr::addr_of_mut!(FRAME_ALLOCATOR)).assume_init_mut() };

    // One page is enough for the bounded edu transfer. The driver does not
    // free it until both transfers have completed and bus mastering is off.
    let dma_physical = match allocator.allocate_frame() {
        Ok(address) => address,
        Err(error) => {
            unsafe {
                serial::write_string("[DRIVER] DMA frame allocation failed: ");
                serial::write_line(error.description());
            }

            return;
        }
    };

    let mut table = match arch::x86_64::paging::switch::open_active(allocator, hhdm, paging) {
        Ok(table) => table,
        Err(reason) => {
            let _ = allocator.free_frame(dma_physical);

            unsafe {
                serial::write_string("[DRIVER] Active page table unavailable: ");
                serial::write_line(reason);
            }

            return;
        }
    };

    let outcome = drivers::edu::run(
        &mut table,
        device,
        resource,
        memory_map,
        paging,
        hhdm,
        dma_physical,
    );

    if table.has_pending_cleanup() && table.retry_adopted_cleanup().is_err() {
        unsafe {
            serial::write_line("[DRIVER] Pending page-table cleanup could not be completed.");
        }
    }

    match outcome {
        drivers::edu::Outcome::Passed => unsafe {
            serial::write_line("[DRIVER] edu probe passed.");
            serial::write_line("[DRIVER] BAR unmapped, MSI masked, vector released.");
            serial::write_line("[DRIVER] Cleanup complete.");
        },
        drivers::edu::Outcome::Failed(reason) => unsafe {
            serial::write_string("[DRIVER] edu probe failed: ");
            serial::write_line(reason);
        },
    }

    if let Err(error) = allocator.free_frame(dma_physical) {
        unsafe {
            serial::write_string("[DRIVER] DMA frame release failed: ");
            serial::write_line(error.description());
        }
    } else {
        unsafe {
            serial::write_line("[DRIVER] DMA frame released.");
        }
    }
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
