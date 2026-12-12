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
mod drivers;
mod heap;
mod process;
mod sched;
mod serial;
mod user_images;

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
/// This is metadata capacity, not a limit on physical memory discovered
/// by the bootloader.
const MAX_FRAME_REGIONS: usize = 64;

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

        #[cfg(feature = "exception-test")]
        serial::write_line("[TEST] Controlled CPU exception test build.");

        // Identify the processor and report its capabilities.
        let cpu = arch::x86_64::cpuid::report();

        if !cpu.features.contains(nova_cpu::cpuid::Feature::LongMode) {
            serial::write_line("[CPU] Long mode is required but was not reported.");
            serial::write_line("[BOOT] Kernel initialization halted.");

            halt();
        }
    }

    // Detect paging capabilities and validate the live paging state.
    // This is read-only: the page tables that Limine installed stay in place,
    // and no control register is written. The snapshot is reused later by the
    // live translation diagnostic.
    let Some(paging) = arch::x86_64::paging::capabilities::report() else {
        unsafe {
            serial::write_line("[BOOT] Paging validation failed.");
            serial::write_line("[BOOT] Kernel initialization halted.");
        }

        halt();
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
            serial::write_line("[BOOT] Descriptor validation failed.");
            serial::write_line("[BOOT] Kernel initialization halted.");

            halt();
        }

        // Interrupts deliberately remain disabled until the APIC timer and
        // controlled I/O APIC route are initialized after the page-table switch.
        serial::write_line("[CPU] External interrupts remain disabled.");

        serial::write_line("[GRAPHICS] Requesting framebuffer.");
    }

    // Discover and validate the bootloader memory map and HHDM.
    let discovery = report_memory_discovery();

    // The MADT stays alive until the APIC registers are read after the switch.
    let mut interrupt_topology = None;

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
            interrupt_topology = arch::x86_64::acpi::report(memory_map, hhdm, paging);

            // Define PAT entry 4 as uncacheable before any device window is
            // mapped. A CPU without PAT stops boot because APIC MMIO is unsafe
            // without an uncacheable mapping.
            if interrupt_topology.is_some()
                && let Err(reason) = arch::x86_64::pat::initialize()
            {
                unsafe {
                    serial::write_string("[BOOT] PAT initialization failed: ");
                    serial::write_line(reason);
                    serial::write_line("[BOOT] Kernel initialization halted.");
                }

                halt();
            }
        }

        None => unsafe {
            serial::write_line("[MEMORY] Live page-table translation skipped.");
        },
    }

    // Initialize the physical frame allocator.
    if !initialize_frame_allocator() {
        unsafe {
            serial::write_line("[BOOT] Physical memory initialization failed.");
            serial::write_line("[BOOT] Kernel initialization halted.");
        }

        halt();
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
            unsafe {
                serial::write_line("[BOOT] Page-table store verification failed.");
                serial::write_line("[BOOT] Kernel initialization halted.");
            }

            halt();
        }

        if !arch::x86_64::paging::clone::self_test(allocator, memory_map, hhdm, paging) {
            unsafe {
                serial::write_line("[BOOT] Mapping clone verification failed.");
                serial::write_line("[BOOT] Kernel initialization halted.");
            }

            halt();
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
            interrupt_topology.as_ref(),
            framebuffer_response,
        ) {
            unsafe {
                serial::write_line("[BOOT] Page-table switch failed.");
                serial::write_line("[BOOT] Kernel initialization halted.");
            }

            halt();
        }

        // Exercise page and full-address-space invalidation on the live tree.
        // A failure stops boot because the mapping API depends on it.
        if !arch::x86_64::paging::tlb::self_test(paging) {
            unsafe {
                serial::write_line("[BOOT] TLB invalidation verification failed.");
                serial::write_line("[BOOT] Kernel initialization halted.");
            }

            halt();
        }

        // The heap window is mapped and active now. Initialize the allocator
        // and prove that allocation, writes and release work on real pages.
        if let Err(reason) = heap::initialize() {
            unsafe {
                serial::write_string("[BOOT] Heap initialization failed: ");
                serial::write_line(reason);
                serial::write_line("[BOOT] Kernel initialization halted.");
            }

            halt();
        }

        if !heap::self_test() {
            unsafe {
                serial::write_line("[BOOT] Heap self-test failed.");
                serial::write_line("[BOOT] Kernel initialization halted.");
            }

            halt();
        }

        // The APIC windows are mapped and active now. Read the controller
        // registers. A failure stops boot because later interrupt work depends
        // on the same windows and attributes.
        if let Some(topology) = interrupt_topology.as_ref() {
            if !arch::x86_64::apic::report(paging, Some(topology)) {
                unsafe {
                    serial::write_line("[BOOT] APIC register access failed.");
                    serial::write_line("[BOOT] Kernel initialization halted.");
                }

                halt();
            }

            if let Err(reason) = arch::x86_64::interrupts::initialize(topology) {
                unsafe {
                    serial::write_string("[BOOT] Interrupt initialization failed: ");
                    serial::write_line(reason);
                    serial::write_line("[BOOT] Kernel initialization halted.");
                }

                halt();
            }

            if !arch::x86_64::interrupts::run_controlled_test() {
                unsafe {
                    serial::write_line("[BOOT] Controlled interrupt test failed.");
                    serial::write_line("[BOOT] Kernel initialization halted.");
                }

                halt();
            }

            // Install the software syscall gate before the scheduler test can
            // call it.
            if let Err(reason) = arch::x86_64::syscall::initialize() {
                unsafe {
                    serial::write_string("[BOOT] Syscall initialization failed: ");
                    serial::write_line(reason);
                    serial::write_line("[BOOT] Kernel initialization halted.");
                }

                halt();
            }

            if !sched::run() {
                unsafe {
                    serial::write_line("[BOOT] Scheduler self-test failed.");
                    serial::write_line("[BOOT] Kernel initialization halted.");
                }

                halt();
            }
        }
    } else {
        unsafe {
            serial::write_line("[MEMORY] Page-table store self-test skipped.");
        }
    }

    // Discover and identify PCI hardware.
    report_pci_discovery();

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
fn report_pci_discovery() {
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

            serial::write_line("");
        }

        serial::write_line("[PCI] Enumeration complete.");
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
