//! Local APIC timer and one controlled I/O APIC interrupt route.
//!
//! The test path has three parts:
//!
//! 1. The local APIC timer raises a periodic vector on the bootstrap processor.
//! 2. The 8254 PIT raises IRQ0. The MADT override selects its global system
//!    interrupt, and one I/O APIC redirection entry routes it to the local APIC.
//! 3. Interrupt gates deliver both vectors to Rust handlers, which count the
//!    interrupts and send an end-of-interrupt to the local APIC.
//!
//! The test runs with maskable interrupts enabled only for its bounded wait.
//! It masks the legacy PIC, every local APIC LVT source and every I/O APIC
//! redirection entry first. It masks the test sources again and disables
//! interrupts before it returns.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use nova_acpi::madt::Madt;
use nova_apic::{
    decode_io_version, decode_local_id, encode_redirection, encode_timer_lvt, io, io_window, local,
    local_window,
};
use nova_time::{pit_divisor, pit_rate_generator_command};

use super::idt;

/// Vector used by the periodic local APIC timer.
pub const TIMER_VECTOR: u8 = 0x50;

/// Vector used by the I/O APIC PIT route.
pub const IOAPIC_VECTOR: u8 = 0x51;

/// Spurious vector. The local APIC uses it only for a spurious interrupt.
pub const SPURIOUS_VECTOR: u8 = 0xff;

/// PIT frequency used by the controlled route.
const PIT_HZ: u32 = 100;

/// Local APIC timer initial count.
///
/// The local APIC divides its input clock by 16. One million counts is long
/// enough to see several periodic ticks and short enough for a bounded test.
const TIMER_INITIAL_COUNT: u32 = 1_000_000;

/// Number of local APIC timer ticks required by the test.
const REQUIRED_TIMER_TICKS: u64 = 3;

/// Number of I/O APIC interrupts required by the test.
const REQUIRED_IOAPIC_INTERRUPTS: u64 = 2;

/// Timeout in timestamp-counter cycles for the controlled wait.
const TEST_TIMEOUT_CYCLES: u64 = 10_000_000_000;

/// PIT channel 0 data port.
const PIT_CHANNEL0: u16 = 0x40;

/// PIT command port.
const PIT_COMMAND: u16 = 0x43;

/// 8259 master data port.
const PIC_MASTER_DATA: u16 = 0x21;

/// 8259 slave data port.
const PIC_SLAVE_DATA: u16 = 0xa1;

/// Local APIC timer ticks observed by the handler.
pub static TIMER_TICKS: AtomicU64 = AtomicU64::new(0);

/// I/O APIC interrupts observed by the handler.
pub static IOAPIC_INTERRUPTS: AtomicU64 = AtomicU64::new(0);

/// Spurious local APIC interrupts observed by the handler.
pub static SPURIOUS_INTERRUPTS: AtomicU64 = AtomicU64::new(0);

/// Configures the timer and the controlled I/O APIC route.
///
/// Returns an error when the topology has no usable I/O APIC, when a vector
/// cannot be installed, or when a route cannot be programmed. Interrupts stay
/// disabled throughout this function.
pub fn initialize(topology: &Madt) -> Result<(), &'static str> {
    unsafe {
        crate::serial::write_line("[IRQ] Controller initialization started.");
    }

    let io_apic = topology
        .io_apics()
        .first()
        .ok_or("the MADT reports no I/O APIC")?;

    let io_base = io_window(0).ok_or("the I/O APIC window is unavailable")?;
    let io_version = decode_io_version(read_io_register(io_base, io::VERSION_REGISTER));
    let entries = io_version.redirection_entries();

    if entries == 0 {
        return Err("the I/O APIC reports no redirection entries");
    }

    mask_legacy_pic();

    unsafe {
        idt::install_interrupt_gate(TIMER_VECTOR, idt::timer_stub_address(), 0)?;
        idt::install_interrupt_gate(IOAPIC_VECTOR, idt::ioapic_stub_address(), 0)?;
        idt::install_interrupt_gate(SPURIOUS_VECTOR, idt::spurious_stub_address(), 0)?;
    }

    for (vector, stub) in [
        (TIMER_VECTOR, idt::timer_stub_address()),
        (IOAPIC_VECTOR, idt::ioapic_stub_address()),
        (SPURIOUS_VECTOR, idt::spurious_stub_address()),
    ] {
        let gate = idt::gate(vector as usize);

        if !gate.is_present() || gate.handler() != stub {
            return Err("a controlled interrupt gate did not install");
        }
    }

    let local_base = local_window();
    let local_id = decode_local_id(read_mmio(local_base, local::ID));

    // Mask every local APIC source before enabling the spurious vector.
    for offset in [
        local::LVT_TIMER,
        local::LVT_THERMAL,
        local::LVT_PERFORMANCE,
        local::LVT_LINT0,
        local::LVT_LINT1,
        local::LVT_ERROR,
    ] {
        write_mmio(local_base, offset, 1 << 16);
    }

    write_mmio(local_base, local::TASK_PRIORITY, 0);
    write_mmio(
        local_base,
        local::SPURIOUS_VECTOR,
        0x100 | u32::from(SPURIOUS_VECTOR),
    );

    // Mask every redirection entry, then program only the PIT source.
    for index in 0..entries {
        write_io_redirection(io_base, u32::from(index), 1 << 16, 0);
    }

    let gsi = irq0_gsi(topology);
    let index = gsi
        .checked_sub(io_apic.gsi_base)
        .ok_or("the IRQ0 GSI is below the I/O APIC GSI base")?;

    if index >= u32::from(entries) {
        return Err("the IRQ0 GSI is outside the I/O APIC redirection table");
    }

    let (low, high) = encode_redirection(IOAPIC_VECTOR, local_id, true)
        .ok_or("the I/O APIC redirection vector is invalid")?;

    write_io_redirection(io_base, index, low, high);

    let (low, _) = encode_redirection(IOAPIC_VECTOR, local_id, false)
        .ok_or("the I/O APIC redirection vector is invalid")?;

    write_io_redirection(io_base, index, low, high);

    start_pit()?;

    let timer_lvt = encode_timer_lvt(TIMER_VECTOR, true, false)
        .ok_or("the local APIC timer vector is invalid")?;

    write_mmio(local_base, local::LVT_TIMER, timer_lvt);
    write_mmio(local_base, local::TIMER_DIVIDE, 0b0011);
    write_mmio(local_base, local::TIMER_INITIAL_COUNT, TIMER_INITIAL_COUNT);

    unsafe {
        crate::serial::write_string("[IRQ] Legacy PIC masked. Local APIC ID: ");
        crate::write_number(local_id as u64);
        crate::serial::write_line("");

        crate::serial::write_string("[IRQ] I/O APIC entries: ");
        crate::write_number(u64::from(entries));

        crate::serial::write_string(", IRQ0 GSI: ");
        crate::write_number(gsi as u64);

        crate::serial::write_string(", redirection index: ");
        crate::write_number(index as u64);
        crate::serial::write_line("");

        crate::serial::write_string("[IRQ] PIT frequency: ");
        crate::write_number(PIT_HZ as u64);
        crate::serial::write_line(" Hz");

        crate::serial::write_string("[IRQ] Local APIC timer vector: ");
        crate::write_hex_u64(TIMER_VECTOR as u64);

        crate::serial::write_string(", initial count: ");
        crate::write_number(TIMER_INITIAL_COUNT as u64);
        crate::serial::write_line("");

        crate::serial::write_line("[IRQ] Controller initialization complete.");
        crate::serial::write_line("[IRQ] Interrupts remain disabled until the controlled test.");
    }

    Ok(())
}

/// Runs the bounded interrupt-delivery test.
///
/// The test enables interrupts, waits for three local APIC timer ticks and two
/// I/O APIC PIT interrupts, then disables interrupts and masks both sources.
/// Returns false when either count does not arrive before the timeout.
pub fn run_controlled_test() -> bool {
    TIMER_TICKS.store(0, Ordering::SeqCst);
    IOAPIC_INTERRUPTS.store(0, Ordering::SeqCst);
    SPURIOUS_INTERRUPTS.store(0, Ordering::SeqCst);

    unsafe {
        crate::serial::write_line("[IRQ] Controlled interrupt test started.");
        asm!("sti", options(nomem, nostack));
    }

    let start = read_tsc();
    let mut timed_out = false;

    loop {
        let timer_ticks = TIMER_TICKS.load(Ordering::SeqCst);
        let io_interrupts = IOAPIC_INTERRUPTS.load(Ordering::SeqCst);

        if timer_ticks >= REQUIRED_TIMER_TICKS && io_interrupts >= REQUIRED_IOAPIC_INTERRUPTS {
            break;
        }

        if read_tsc().wrapping_sub(start) > TEST_TIMEOUT_CYCLES {
            timed_out = true;
            break;
        }

        core::hint::spin_loop();
    }

    unsafe {
        asm!("cli", options(nomem, nostack));
    }

    let timer_ticks = TIMER_TICKS.load(Ordering::SeqCst);
    let io_interrupts = IOAPIC_INTERRUPTS.load(Ordering::SeqCst);
    let spurious = SPURIOUS_INTERRUPTS.load(Ordering::SeqCst);

    stop_sources();

    unsafe {
        crate::serial::write_string("[IRQ] Local APIC timer ticks: ");
        crate::write_number(timer_ticks);
        crate::serial::write_line("");

        crate::serial::write_string("[IRQ] I/O APIC interrupts: ");
        crate::write_number(io_interrupts);
        crate::serial::write_line("");

        crate::serial::write_string("[IRQ] Spurious interrupts: ");
        crate::write_number(spurious);
        crate::serial::write_line("");
    }

    if timed_out || timer_ticks < REQUIRED_TIMER_TICKS || io_interrupts < REQUIRED_IOAPIC_INTERRUPTS
    {
        unsafe {
            crate::serial::write_line("[IRQ] Controlled interrupt test FAILED.");
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[IRQ] Controlled interrupt test passed.");
        crate::serial::write_line("[IRQ] Test sources masked; interrupts disabled.");
    }

    true
}

/// Dispatches one interrupt from the assembly entry.
///
/// The gate clears `IF` before this call. The timer and I/O APIC paths send an
/// end-of-interrupt to the local APIC. A spurious vector does not use EOI.
pub fn dispatch(vector: u64) {
    match vector as u8 {
        TIMER_VECTOR => {
            TIMER_TICKS.fetch_add(1, Ordering::SeqCst);
            end_of_interrupt();
        }
        IOAPIC_VECTOR => {
            IOAPIC_INTERRUPTS.fetch_add(1, Ordering::SeqCst);
            end_of_interrupt();
        }
        SPURIOUS_VECTOR => {
            SPURIOUS_INTERRUPTS.fetch_add(1, Ordering::SeqCst);
        }
        _ => {
            unsafe {
                crate::serial::write_string("[IRQ] Unexpected interrupt vector: ");
                crate::write_hex_u64(vector);
                crate::serial::write_line("");
                crate::serial::write_line("[IRQ] System halted.");
            }

            crate::halt();
        }
    }
}

/// Finds the global system interrupt for ISA IRQ0.
fn irq0_gsi(topology: &Madt) -> u32 {
    topology
        .overrides()
        .iter()
        .find(|entry| entry.source == 0)
        .map(|entry| entry.gsi)
        .unwrap_or(0)
}

/// Masks both 8259 PIC interrupt mask registers.
fn mask_legacy_pic() {
    // OCW1 writes the interrupt mask directly. A fully set mask disables every
    // legacy IRQ line, so only the I/O APIC route is active.
    unsafe {
        outb(PIC_MASTER_DATA, 0xff);
        outb(PIC_SLAVE_DATA, 0xff);
    }
}

/// Programs PIT channel 0 as a 100 Hz rate generator.
fn start_pit() -> Result<(), &'static str> {
    let divisor = pit_divisor(PIT_HZ).map_err(|error| error.description())?;

    unsafe {
        outb(PIT_COMMAND, pit_rate_generator_command());
        outb(PIT_CHANNEL0, divisor as u8);
        outb(PIT_CHANNEL0, (divisor >> 8) as u8);
    }

    Ok(())
}

/// Stops the PIT, the local APIC timer and the I/O APIC route.
fn stop_sources() {
    let local_base = local_window();

    write_mmio(local_base, local::LVT_TIMER, 1 << 16);
    write_mmio(local_base, local::TIMER_INITIAL_COUNT, 0);

    if let Some(io_base) = io_window(0) {
        let version = decode_io_version(read_io_register(io_base, io::VERSION_REGISTER));

        for index in 0..version.redirection_entries() {
            write_io_redirection(io_base, u32::from(index), 1 << 16, 0);
        }
    }

    // Mode 0 with a zero count stops PIT channel 0.
    unsafe {
        outb(PIT_COMMAND, 0x30);
        outb(PIT_CHANNEL0, 0);
        outb(PIT_CHANNEL0, 0);
    }
}

/// Sends an end-of-interrupt to the local APIC.
fn end_of_interrupt() {
    write_mmio(local_window(), local::END_OF_INTERRUPT, 0);
}

/// Reads one 32-bit local APIC register.
fn read_mmio(base: u64, offset: u32) -> u32 {
    // Safety: the window is mapped uncacheable and the offset is inside it.
    unsafe { core::ptr::read_volatile((base + u64::from(offset)) as *const u32) }
}

/// Writes one 32-bit local APIC register.
fn write_mmio(base: u64, offset: u32, value: u32) {
    // Safety: the window is mapped uncacheable and the offset is inside it.
    unsafe {
        core::ptr::write_volatile((base + u64::from(offset)) as *mut u32, value);
    }
}

/// Reads one I/O APIC register through the selector window.
fn read_io_register(base: u64, index: u8) -> u32 {
    unsafe {
        core::ptr::write_volatile(
            (base + u64::from(io::REGISTER_SELECT)) as *mut u32,
            u32::from(index),
        );
        core::sync::atomic::compiler_fence(Ordering::SeqCst);
        core::ptr::read_volatile((base + u64::from(io::DATA_WINDOW)) as *const u32)
    }
}

/// Writes both halves of one I/O APIC redirection entry.
fn write_io_redirection(base: u64, index: u32, low: u32, high: u32) {
    unsafe {
        core::ptr::write_volatile(
            (base + u64::from(io::REGISTER_SELECT)) as *mut u32,
            0x11 + index * 2,
        );
        core::sync::atomic::compiler_fence(Ordering::SeqCst);
        core::ptr::write_volatile((base + u64::from(io::DATA_WINDOW)) as *mut u32, high);

        core::ptr::write_volatile(
            (base + u64::from(io::REGISTER_SELECT)) as *mut u32,
            0x10 + index * 2,
        );
        core::sync::atomic::compiler_fence(Ordering::SeqCst);
        core::ptr::write_volatile((base + u64::from(io::DATA_WINDOW)) as *mut u32, low);
    }
}

/// Reads the timestamp counter with a load fence.
fn read_tsc() -> u64 {
    let low: u32;
    let high: u32;

    unsafe {
        asm!(
            "lfence",
            "rdtsc",
            out("eax") low,
            out("edx") high,
            options(nomem, nostack, preserves_flags)
        );
    }

    ((high as u64) << 32) | low as u64
}

/// Writes one byte to an I/O port.
///
/// # Safety
///
/// The caller must select a port that accepts an 8-bit write.
unsafe fn outb(port: u16, value: u8) {
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack));
    }
}
