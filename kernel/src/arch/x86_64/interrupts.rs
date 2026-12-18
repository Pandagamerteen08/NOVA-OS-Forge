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
//!
//! Device vectors are dispatched through the general IRQ registry in
//! `nova-irq`. The kernel registers one handler per vector and owns the local
//! APIC end-of-interrupt after a handled or unhandled device interrupt.

use core::arch::asm;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use nova_acpi::madt::Madt;
use nova_apic::{
    decode_io_version, decode_local_id, encode_redirection, encode_timer_lvt, io, io_window, local,
    local_window,
};
use nova_irq::{Dispatch, IrqError, Registry};
use nova_time::{
    PIT_CALIBRATION_MICROS, counts_per_tick, hz_from_ticks, pit_calibration_command,
    pit_calibration_divisor, pit_divisor, pit_rate_generator_command,
};

use super::idt;

/// Vector used by the periodic local APIC timer.
pub const TIMER_VECTOR: u8 = 0x50;

/// Vector used by the I/O APIC PIT route.
pub const IOAPIC_VECTOR: u8 = 0x51;

/// Spurious vector. The local APIC uses it only for a spurious interrupt.
pub const SPURIOUS_VECTOR: u8 = 0xff;

/// Vector reserved for a bounded device-driver test.
pub const DRIVER_VECTOR: u8 = 0x60;

/// Vector used by the PS/2 keyboard IRQ route.
pub const KEYBOARD_VECTOR: u8 = 0x61;

/// Vector used by the PS/2 mouse IRQ12 route.
pub const MOUSE_VECTOR: u8 = 0x62;

/// PIT frequency used by the controlled route.
const PIT_HZ: u32 = 100;

/// Window used to measure the local APIC timer rate.
const APIC_MEASURE_MICROS: u32 = 10_000;

/// Fallback count for a 100 Hz tick when calibration fails.
///
/// A 100 MHz local APIC clock divided by 16 gives 625 counts per 10 ms.
const TIMER_FALLBACK_COUNT: u32 = 625;

/// Accepted timestamp-counter rate range.
const TSC_MIN_HZ: u64 = 100_000_000;
const TSC_MAX_HZ: u64 = 20_000_000_000;

/// Accepted local APIC timer rate range after the divide-by-16 prescaler.
const APIC_MIN_HZ: u64 = 100_000;
const APIC_MAX_HZ: u64 = 1_000_000_000;

/// Number of local APIC timer ticks required by the test.
const REQUIRED_TIMER_TICKS: u64 = 3;

/// Number of I/O APIC interrupts required by the test.
const REQUIRED_IOAPIC_INTERRUPTS: u64 = 2;

/// Timeout in timestamp-counter cycles for the controlled wait.
const TEST_TIMEOUT_CYCLES: u64 = 10_000_000_000;

/// PIT channel 0 data port.
const PIT_CHANNEL0: u16 = 0x40;

/// PIT channel 2 data port.
const PIT_CHANNEL2: u16 = 0x42;

/// PIT command port.
const PIT_COMMAND: u16 = 0x43;

/// Speaker and PIT channel 2 gate control port.
const PIT_GATE_PORT: u16 = 0x61;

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

/// Device interrupts that reached dispatch without a registered handler.
pub static UNHANDLED_INTERRUPTS: AtomicU64 = AtomicU64::new(0);

/// Calibrated local APIC timer counts for one 100 Hz tick.
static TIMER_COUNTS_PER_TICK: AtomicU32 = AtomicU32::new(0);

/// Measured timestamp-counter rate.
static TSC_HZ: AtomicU64 = AtomicU64::new(0);

/// Timestamp-counter value captured at early interrupt/timer initialization.
static BOOT_TSC: AtomicU64 = AtomicU64::new(0);

/// True after the early boot timestamp snapshot has been captured.
static BOOT_TSC_VALID: AtomicBool = AtomicBool::new(false);

/// One measured uptime sample for the read-only system-information ABI.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UptimeSample {
    /// Whole seconds elapsed since the boot timestamp snapshot.
    pub seconds: u64,
    /// Remaining milliseconds within the current second (0..=999).
    pub subsecond_millis: u32,
    /// Calibrated timestamp-counter rate in Hz.
    pub tsc_hz: u64,
}

/// General device-vector registry. The kernel owns the gates and the EOI.
static IRQ_REGISTRY: Registry = Registry::new();

/// I/O APIC state saved during initialization for later IRQ routes.
static IO_APIC_BASE: AtomicU64 = AtomicU64::new(0);
static IO_APIC_ENTRIES: AtomicU32 = AtomicU32::new(0);
static IO_APIC_GSI_BASE: AtomicU32 = AtomicU32::new(0);
static KEYBOARD_GSI: AtomicU32 = AtomicU32::new(0);
static MOUSE_GSI: AtomicU32 = AtomicU32::new(0);
static LOCAL_APIC_ID: AtomicU32 = AtomicU32::new(0);

/// Frame pointer of the interrupt being dispatched, or zero.
static CURRENT_INTERRUPT_FRAME: AtomicU64 = AtomicU64::new(0);

/// Returns the frame pointer of the current interrupt, or zero.
///
/// The interrupt stub stores the 22-word frame on the TSS ring-0 stack and
/// passes its address to [`super::idt::nova_interrupt_handler`]. The timer
/// handler reads it to save or restore a user task frame.
pub fn current_interrupt_frame() -> u64 {
    CURRENT_INTERRUPT_FRAME.load(Ordering::SeqCst)
}

/// Counts one local APIC timer interrupt and advances the scheduler.
///
/// The concurrent user path validates and saves the interrupted frame before
/// it mutates scheduler state, acknowledges the local APIC, and only then
/// switches or contains a fault. The legacy kernel-task path keeps its
/// original dispatch order. The dispatch path skips its own end-of-interrupt
/// for this vector.
fn timer_handler() {
    let frame = current_interrupt_frame();
    CURRENT_INTERRUPT_FRAME.store(0, Ordering::SeqCst);
    TIMER_TICKS.fetch_add(1, Ordering::SeqCst);

    if crate::user_sched::active() {
        crate::sched::record_timer_tick();
        let decision = crate::user_sched::prepare_timer_tick(frame);
        end_of_interrupt();
        crate::user_sched::finish_timer_tick(decision);
    } else {
        let selected = crate::sched::on_tick();
        end_of_interrupt();
        crate::sched::preempt_interrupt(selected);
    }
}

/// Counts one I/O APIC PIT interrupt.
fn ioapic_handler() {
    IOAPIC_INTERRUPTS.fetch_add(1, Ordering::SeqCst);
}

/// Configures the timer and the controlled I/O APIC route.
///
/// Returns an error when the topology has no usable I/O APIC, when a vector
/// cannot be installed, or when a route cannot be programmed. Interrupts stay
/// disabled throughout this function.
pub fn initialize(topology: &Madt) -> Result<(), &'static str> {
    unsafe {
        crate::serial::write_line("[IRQ] Controller initialization started.");
    }

    // Capture an early boot timestamp before calibration. Uptime is measured
    // from this point and is unavailable if TSC calibration later fails.
    BOOT_TSC.store(read_tsc(), Ordering::SeqCst);
    BOOT_TSC_VALID.store(true, Ordering::SeqCst);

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

    // Validate the relevant MADT overrides before changing any gate or route.
    let gsi = irq_override_gsi(topology, 0)?;
    let keyboard_gsi = irq_override_gsi(topology, 1)?;
    let mouse_gsi = irq_override_gsi(topology, 12)?;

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

    IRQ_REGISTRY
        .register(TIMER_VECTOR, timer_handler)
        .map_err(|error| error.description())?;
    IRQ_REGISTRY
        .register(IOAPIC_VECTOR, ioapic_handler)
        .map_err(|error| error.description())?;

    // The registry must reject reserved vectors and duplicates without
    // changing the two real routes.
    let rules_hold = IRQ_REGISTRY.register(TIMER_VECTOR, timer_handler)
        == Err(IrqError::AlreadyRegistered)
        && IRQ_REGISTRY.register(0, timer_handler) == Err(IrqError::ExceptionVector)
        && IRQ_REGISTRY.register(SPURIOUS_VECTOR, timer_handler) == Err(IrqError::SpuriousVector)
        && IRQ_REGISTRY.registered_count() == 2;

    if !rules_hold {
        return Err("the interrupt registry rules did not hold");
    }

    let local_base = local_window();
    let local_id = decode_local_id(read_mmio(local_base, local::ID));

    IO_APIC_BASE.store(io_base, Ordering::SeqCst);
    IO_APIC_ENTRIES.store(u32::from(entries), Ordering::SeqCst);
    IO_APIC_GSI_BASE.store(io_apic.gsi_base, Ordering::SeqCst);
    LOCAL_APIC_ID.store(u32::from(local_id), Ordering::SeqCst);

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

    KEYBOARD_GSI.store(keyboard_gsi, Ordering::SeqCst);
    MOUSE_GSI.store(mouse_gsi, Ordering::SeqCst);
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

    let timer_counts = calibrate_timer(local_base);
    TIMER_COUNTS_PER_TICK.store(timer_counts, Ordering::SeqCst);

    let timer_lvt = encode_timer_lvt(TIMER_VECTOR, true, false)
        .ok_or("the local APIC timer vector is invalid")?;

    write_mmio(local_base, local::LVT_TIMER, timer_lvt);
    write_mmio(local_base, local::TIMER_DIVIDE, 0b0011);
    write_mmio(local_base, local::TIMER_INITIAL_COUNT, timer_counts);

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
        crate::write_number(u64::from(timer_counts));
        crate::serial::write_line("");

        crate::serial::write_line("[IRQ] Registered interrupt vectors: 2");
        crate::serial::write_line("[IRQ] Registration checks passed.");
        crate::serial::write_line("[IRQ] Controller initialization complete.");
        crate::serial::write_line("[IRQ] Interrupts remain disabled until the controlled test.");
    }

    Ok(())
}

/// Returns the validated bootstrap processor local APIC ID for MSI routing.
pub fn local_apic_id() -> u8 {
    (LOCAL_APIC_ID.load(Ordering::SeqCst) & 0xff) as u8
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
    UNHANDLED_INTERRUPTS.store(0, Ordering::SeqCst);
    IRQ_REGISTRY.clear_counts();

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
    let unhandled = UNHANDLED_INTERRUPTS.load(Ordering::SeqCst);
    let timer_dispatches = IRQ_REGISTRY.dispatch_count(TIMER_VECTOR);
    let io_dispatches = IRQ_REGISTRY.dispatch_count(IOAPIC_VECTOR);
    let registry_ok = timer_dispatches == timer_ticks && io_dispatches == io_interrupts;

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

        crate::serial::write_string("[IRQ] Unhandled interrupts: ");
        crate::write_number(unhandled);
        crate::serial::write_line("");

        crate::serial::write_string("[IRQ] Registry dispatch counts: timer ");
        crate::write_number(timer_dispatches);
        crate::serial::write_string(", I/O APIC ");
        crate::write_number(io_dispatches);
        crate::serial::write_line("");
    }

    if !registry_ok {
        unsafe {
            crate::serial::write_line("[IRQ] Dispatch checks FAILED.");
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[IRQ] Dispatch checks passed.");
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

/// Claims the dedicated driver vector.
///
/// The gate and the registry entry are installed together. A caller must run
/// [`release_driver_vector`] after it masks the device interrupt source.
pub fn claim_driver_vector(handler: nova_irq::Handler) -> Result<u8, &'static str> {
    // Reject a second claim before touching the IDT: the existing gate belongs
    // to the live registration and must stay intact on the failure path.
    if IRQ_REGISTRY.is_registered(DRIVER_VECTOR) {
        return Err(IrqError::AlreadyRegistered.description());
    }

    unsafe {
        idt::install_interrupt_gate(DRIVER_VECTOR, idt::driver_stub_address(), 0)?;
    }

    if let Err(error) = IRQ_REGISTRY.register(DRIVER_VECTOR, handler) {
        unsafe {
            let _ = idt::clear_interrupt_gate(DRIVER_VECTOR as usize);
        }

        return Err(error.description());
    }

    let gate = idt::gate(DRIVER_VECTOR as usize);

    if !gate.is_present() || gate.handler() != idt::driver_stub_address() {
        let _ = IRQ_REGISTRY.unregister(DRIVER_VECTOR);
        unsafe {
            let _ = idt::clear_interrupt_gate(DRIVER_VECTOR as usize);
        }

        return Err("the driver interrupt gate did not install");
    }

    Ok(DRIVER_VECTOR)
}

/// Releases the dedicated driver vector after its device source is masked.
///
/// The IDT gate is cleared first. If that fails, the registry entry remains so
/// the live route can still be inspected and released again; no new interrupt
/// can enter through the cleared gate once the call succeeds.
pub fn release_driver_vector() -> Result<(), &'static str> {
    unsafe {
        idt::clear_interrupt_gate(DRIVER_VECTOR as usize)?;
    }

    IRQ_REGISTRY
        .unregister(DRIVER_VECTOR)
        .map_err(|error| error.description())?;

    Ok(())
}

/// Claims the PS/2 keyboard vector and routes ISA IRQ1 to it.
///
/// Interrupts must be disabled by the caller. The I/O APIC entry is programmed
/// masked first and unmasked only after the IDT gate and registry entry are
/// live. A caller must run [`release_keyboard_vector`] when the test ends.
pub fn claim_keyboard_vector(handler: nova_irq::Handler) -> Result<u8, &'static str> {
    // Reject a second claim before changing either the IDT gate or the route.
    if IRQ_REGISTRY.is_registered(KEYBOARD_VECTOR) {
        return Err(IrqError::AlreadyRegistered.description());
    }

    let io_base = IO_APIC_BASE.load(Ordering::SeqCst);
    let entries = IO_APIC_ENTRIES.load(Ordering::SeqCst);
    let gsi_base = IO_APIC_GSI_BASE.load(Ordering::SeqCst);
    let gsi = KEYBOARD_GSI.load(Ordering::SeqCst);
    let local_id = LOCAL_APIC_ID.load(Ordering::SeqCst) as u8;

    if io_base == 0 || entries == 0 {
        return Err("the I/O APIC route table is unavailable");
    }

    let index = gsi
        .checked_sub(gsi_base)
        .ok_or("the keyboard GSI is below the I/O APIC GSI base")?;

    if index >= entries {
        return Err("the keyboard GSI is outside the I/O APIC table");
    }

    let (masked_low, high) = encode_redirection(KEYBOARD_VECTOR, local_id, true)
        .ok_or("the keyboard I/O APIC vector is invalid")?;
    let (low, _) = encode_redirection(KEYBOARD_VECTOR, local_id, false)
        .ok_or("the keyboard I/O APIC vector is invalid")?;

    unsafe {
        idt::install_interrupt_gate(KEYBOARD_VECTOR, idt::keyboard_stub_address(), 0)?;
    }

    if let Err(error) = IRQ_REGISTRY.register(KEYBOARD_VECTOR, handler) {
        unsafe {
            let _ = idt::clear_interrupt_gate(KEYBOARD_VECTOR as usize);
        }

        return Err(error.description());
    }

    let gate = idt::gate(KEYBOARD_VECTOR as usize);

    if !gate.is_present() || gate.handler() != idt::keyboard_stub_address() {
        let _ = IRQ_REGISTRY.unregister(KEYBOARD_VECTOR);
        unsafe {
            let _ = idt::clear_interrupt_gate(KEYBOARD_VECTOR as usize);
        }

        return Err("the keyboard interrupt gate did not install");
    }

    write_io_redirection(io_base, index, masked_low, high);
    write_io_redirection(io_base, index, low, high);

    Ok(KEYBOARD_VECTOR)
}

/// Masks the keyboard I/O APIC entry and releases the keyboard vector.
pub fn release_keyboard_vector() -> Result<(), &'static str> {
    let io_base = IO_APIC_BASE.load(Ordering::SeqCst);
    let entries = IO_APIC_ENTRIES.load(Ordering::SeqCst);
    let gsi_base = IO_APIC_GSI_BASE.load(Ordering::SeqCst);
    let gsi = KEYBOARD_GSI.load(Ordering::SeqCst);

    if io_base != 0
        && let Some(index) = gsi.checked_sub(gsi_base)
        && index < entries
    {
        write_io_redirection(io_base, index, 1 << 16, 0);
    }

    unsafe {
        idt::clear_interrupt_gate(KEYBOARD_VECTOR as usize)?;
    }

    IRQ_REGISTRY
        .unregister(KEYBOARD_VECTOR)
        .map_err(|error| error.description())?;

    Ok(())
}

/// Claims the PS/2 mouse vector and routes ISA IRQ12 to it.
pub fn claim_mouse_vector(handler: nova_irq::Handler) -> Result<u8, &'static str> {
    if IRQ_REGISTRY.is_registered(MOUSE_VECTOR) {
        return Err(IrqError::AlreadyRegistered.description());
    }

    let io_base = IO_APIC_BASE.load(Ordering::SeqCst);
    let entries = IO_APIC_ENTRIES.load(Ordering::SeqCst);
    let gsi_base = IO_APIC_GSI_BASE.load(Ordering::SeqCst);
    let gsi = MOUSE_GSI.load(Ordering::SeqCst);
    let local_id = LOCAL_APIC_ID.load(Ordering::SeqCst) as u8;

    if io_base == 0 || entries == 0 {
        return Err("the I/O APIC route table is unavailable");
    }

    let index = gsi
        .checked_sub(gsi_base)
        .ok_or("the mouse GSI is below the I/O APIC GSI base")?;

    if index >= entries {
        return Err("the mouse GSI is outside the I/O APIC table");
    }

    let (masked_low, high) = encode_redirection(MOUSE_VECTOR, local_id, true)
        .ok_or("the mouse I/O APIC vector is invalid")?;
    let (low, _) = encode_redirection(MOUSE_VECTOR, local_id, false)
        .ok_or("the mouse I/O APIC vector is invalid")?;

    unsafe {
        idt::install_interrupt_gate(MOUSE_VECTOR, idt::mouse_stub_address(), 0)?;
    }

    if let Err(error) = IRQ_REGISTRY.register(MOUSE_VECTOR, handler) {
        unsafe {
            let _ = idt::clear_interrupt_gate(MOUSE_VECTOR as usize);
        }
        return Err(error.description());
    }

    let gate = idt::gate(MOUSE_VECTOR as usize);
    if !gate.is_present() || gate.handler() != idt::mouse_stub_address() {
        let _ = IRQ_REGISTRY.unregister(MOUSE_VECTOR);
        unsafe {
            let _ = idt::clear_interrupt_gate(MOUSE_VECTOR as usize);
        }
        return Err("the mouse interrupt gate did not install");
    }

    write_io_redirection(io_base, index, masked_low, high);
    write_io_redirection(io_base, index, low, high);

    Ok(MOUSE_VECTOR)
}

/// Masks the mouse I/O APIC entry and releases the mouse vector.
///
/// The persistent pointer service keeps this route active for the whole
/// pre-desktop session; the helper is retained for the future device-manager
/// teardown path and for tests that release the route explicitly.
#[allow(dead_code)]
pub fn release_mouse_vector() -> Result<(), &'static str> {
    let io_base = IO_APIC_BASE.load(Ordering::SeqCst);
    let entries = IO_APIC_ENTRIES.load(Ordering::SeqCst);
    let gsi_base = IO_APIC_GSI_BASE.load(Ordering::SeqCst);
    let gsi = MOUSE_GSI.load(Ordering::SeqCst);

    if io_base != 0
        && let Some(index) = gsi.checked_sub(gsi_base)
        && index < entries
    {
        write_io_redirection(io_base, index, 1 << 16, 0);
    }

    unsafe {
        idt::clear_interrupt_gate(MOUSE_VECTOR as usize)?;
    }

    IRQ_REGISTRY
        .unregister(MOUSE_VECTOR)
        .map_err(|error| error.description())?;

    Ok(())
}

fn vector_claim_test_handler() {}

/// Regression check for a duplicate vector claim.
///
/// The first claim must leave a present driver gate and registry entry. A
/// second claim must fail with `AlreadyRegistered` without clearing or
/// replacing the live gate. Release must then remove both pieces.
pub fn run_vector_claim_regression() -> bool {
    let first_claim = claim_driver_vector(vector_claim_test_handler).is_ok();
    let gate_before = idt::gate(DRIVER_VECTOR as usize);
    let handler_before = IRQ_REGISTRY.handler(DRIVER_VECTOR);
    let duplicate = claim_driver_vector(vector_claim_test_handler);
    let gate_after = idt::gate(DRIVER_VECTOR as usize);

    let handler_preserved = match (handler_before, IRQ_REGISTRY.handler(DRIVER_VECTOR)) {
        (Some(before), Some(after)) => core::ptr::fn_addr_eq(before, after),
        _ => false,
    };
    let duplicate_rejected = duplicate == Err(IrqError::AlreadyRegistered.description());
    let preserved = gate_before.is_present()
        && gate_before.handler() == idt::driver_stub_address()
        && gate_after.is_present()
        && gate_after.handler() == gate_before.handler()
        && IRQ_REGISTRY.is_registered(DRIVER_VECTOR)
        && handler_preserved;
    let released = release_driver_vector().is_ok();
    let cleared = !IRQ_REGISTRY.is_registered(DRIVER_VECTOR)
        && !idt::gate(DRIVER_VECTOR as usize).is_present();
    let passed = first_claim && duplicate_rejected && preserved && released && cleared;

    unsafe {
        if passed {
            crate::serial::write_line("[IRQ] Duplicate vector claim regression passed.");
        } else {
            crate::serial::write_line("[IRQ] Duplicate vector claim regression FAILED.");
        }
    }

    passed
}

/// Dispatches one interrupt with the address of its saved frame.
///
/// The gate clears `IF` before this call. The registry runs the handler for a
/// device vector. The kernel then sends a local APIC end-of-interrupt for a
/// handled or unhandled device vector. A spurious vector does not use EOI.
/// A zero frame pointer is valid for a caller without an assembly frame.
pub fn dispatch_with_frame(vector: u64, frame: u64) {
    CURRENT_INTERRUPT_FRAME.store(frame, Ordering::SeqCst);

    match IRQ_REGISTRY.dispatch(vector as u8) {
        // The timer handler acknowledges before a task switch can suspend this
        // interrupt. Every other handled vector acknowledges here.
        Dispatch::Handled if vector as u8 == TIMER_VECTOR => {}
        Dispatch::Handled => end_of_interrupt(),
        Dispatch::Spurious => {
            SPURIOUS_INTERRUPTS.fetch_add(1, Ordering::SeqCst);
        }
        Dispatch::Unregistered => {
            let count = UNHANDLED_INTERRUPTS.fetch_add(1, Ordering::SeqCst) + 1;

            // Report the first unhandled vector once, then keep dispatching.
            if count == 1 {
                unsafe {
                    crate::serial::write_string("[IRQ] Unhandled interrupt vector: ");
                    crate::write_hex_u64(vector);
                    crate::serial::write_line("");
                }
            }

            end_of_interrupt();
        }
    }

    CURRENT_INTERRUPT_FRAME.store(0, Ordering::SeqCst);
}

/// Returns the GSI for one ISA IRQ, honoring a compatible MADT override.
///
/// Only bus-zero ISA sources are considered. The bounded I/O APIC route is
/// fixed active-high and edge-triggered, so overrides requesting active-low or
/// level-triggered delivery are rejected explicitly instead of misprogrammed.
fn irq_override_gsi(topology: &Madt, source: u8) -> Result<u32, &'static str> {
    let mut gsi = u32::from(source);

    for entry in topology.overrides() {
        if entry.bus != 0 || entry.source != source {
            continue;
        }

        let polarity = entry.flags & 0x3;
        let trigger = (entry.flags >> 2) & 0x3;

        if polarity == 2 || trigger == 2 {
            return Err("a MADT interrupt override uses reserved flags");
        }

        if polarity == 3 || trigger == 3 {
            return Err(
                "a MADT interrupt override requires unsupported active-low or level-triggered routing",
            );
        }

        gsi = entry.gsi;
        break;
    }

    Ok(gsi)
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
pub(crate) fn read_tsc() -> u64 {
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

/// Reads one byte from an I/O port.
///
/// # Safety
///
/// The caller must select a readable port.
unsafe fn inb(port: u16) -> u8 {
    let value: u8;

    unsafe {
        asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack));
    }

    value
}

/// Starts the calibrated periodic scheduler tick.
///
/// The timer count comes from the boot calibration. Interrupts must be
/// disabled, and the timer gate must already be installed.
pub fn start_scheduler_tick() -> Result<(), &'static str> {
    let counts = TIMER_COUNTS_PER_TICK.load(Ordering::SeqCst);

    if counts == 0 {
        return Err("the local APIC timer is not calibrated");
    }

    let timer_lvt = encode_timer_lvt(TIMER_VECTOR, true, false)
        .ok_or("the local APIC timer vector is invalid")?;

    let local_base = local_window();

    write_mmio(local_base, local::LVT_TIMER, timer_lvt);
    write_mmio(local_base, local::TIMER_DIVIDE, 0b0011);
    write_mmio(local_base, local::TIMER_INITIAL_COUNT, counts);

    Ok(())
}

/// Masks the scheduler tick and stops the timer count.
pub fn stop_scheduler_tick() {
    let local_base = local_window();

    write_mmio(local_base, local::LVT_TIMER, 1 << 16);
    write_mmio(local_base, local::TIMER_INITIAL_COUNT, 0);
}

/// Returns the measured timestamp-counter rate.
pub fn tsc_frequency_hz() -> u64 {
    TSC_HZ.load(Ordering::SeqCst)
}

/// Returns elapsed uptime from the early boot TSC snapshot, or `None`.
///
/// `None` means the TSC rate was not calibrated, no boot snapshot exists, or
/// the counter went backwards. It is not reported as zero uptime.
pub fn uptime() -> Option<UptimeSample> {
    if !BOOT_TSC_VALID.load(Ordering::SeqCst) {
        return None;
    }

    let tsc_hz = TSC_HZ.load(Ordering::SeqCst);

    if tsc_hz == 0 {
        return None;
    }

    let boot = BOOT_TSC.load(Ordering::SeqCst);
    let elapsed_cycles = read_tsc().checked_sub(boot)?;
    let total_millis = (u128::from(elapsed_cycles) * 1_000u128) / u128::from(tsc_hz);
    let total_millis = u64::try_from(total_millis).ok()?;

    Some(UptimeSample {
        seconds: total_millis / 1_000,
        subsecond_millis: (total_millis % 1_000) as u32,
        tsc_hz,
    })
}

/// Calibrates the local APIC timer and returns its count for one 100 Hz tick.
///
/// A failed measurement is reported and does not stop boot. The fallback count
/// matches a 100 MHz local APIC clock with divide-by-16.
fn calibrate_timer(local_base: u64) -> u32 {
    match measure_tsc_hz() {
        Ok(tsc_hz) => {
            TSC_HZ.store(tsc_hz, Ordering::SeqCst);

            unsafe {
                crate::serial::write_string("[TIME] TSC frequency: ");
                crate::write_number(tsc_hz);
                crate::serial::write_line(" Hz");
            }

            match measure_apic_hz(local_base, tsc_hz) {
                Ok(apic_hz) => match counts_per_tick(apic_hz, PIT_HZ) {
                    Ok(counts) => {
                        unsafe {
                            crate::serial::write_string("[TIME] Local APIC timer frequency: ");
                            crate::write_number(apic_hz);
                            crate::serial::write_line(" Hz");

                            crate::serial::write_string("[TIME] Local APIC timer calibrated: ");
                            crate::write_number(u64::from(counts));
                            crate::serial::write_line(" counts per tick at 100 Hz.");
                        }

                        return counts;
                    }

                    Err(error) => unsafe {
                        crate::serial::write_string("[TIME] APIC count error: ");
                        crate::serial::write_line(error.description());
                    },
                },

                Err(reason) => unsafe {
                    crate::serial::write_string("[TIME] APIC calibration failed: ");
                    crate::serial::write_line(reason);
                },
            }
        }

        Err(reason) => unsafe {
            crate::serial::write_string("[TIME] TSC calibration failed: ");
            crate::serial::write_line(reason);
        },
    }

    unsafe {
        crate::serial::write_string("[TIME] Using fallback count: ");
        crate::write_number(u64::from(TIMER_FALLBACK_COUNT));
        crate::serial::write_line(" counts per tick at 100 Hz.");
    }

    TIMER_FALLBACK_COUNT
}

/// Measures the timestamp-counter rate with a PIT channel 2 one-shot.
fn measure_tsc_hz() -> Result<u64, &'static str> {
    let divisor =
        pit_calibration_divisor(PIT_CALIBRATION_MICROS).map_err(|error| error.description())?;

    // Safety: PIT channel 2 and the gate control port drive only timer 2.
    unsafe {
        let status = inb(PIT_GATE_PORT);

        outb(PIT_GATE_PORT, status & !0x03);
        outb(PIT_COMMAND, pit_calibration_command());
        outb(PIT_CHANNEL2, divisor as u8);
        outb(PIT_CHANNEL2, (divisor >> 8) as u8);

        let start = read_tsc();

        outb(PIT_GATE_PORT, (status & !0x02) | 0x01);

        let mut finished = false;

        for _ in 0..200_000_000u32 {
            if inb(PIT_GATE_PORT) & 0x20 != 0 {
                finished = true;
                break;
            }

            core::hint::spin_loop();
        }

        let end = read_tsc();

        outb(PIT_GATE_PORT, status & !0x03);

        if !finished {
            return Err("the PIT calibration window did not finish");
        }

        let hz = hz_from_ticks(end.wrapping_sub(start), PIT_CALIBRATION_MICROS)
            .map_err(|error| error.description())?;

        if !(TSC_MIN_HZ..=TSC_MAX_HZ).contains(&hz) {
            return Err("the timestamp-counter rate is outside the accepted range");
        }

        Ok(hz)
    }
}

/// Measures the local APIC timer rate with a masked one-shot count.
fn measure_apic_hz(local_base: u64, tsc_hz: u64) -> Result<u64, &'static str> {
    // Mask the timer and load the largest one-shot count.
    write_mmio(local_base, local::LVT_TIMER, 1 << 16);
    write_mmio(local_base, local::TIMER_DIVIDE, 0b0011);
    write_mmio(local_base, local::TIMER_INITIAL_COUNT, u32::MAX);

    let start = read_tsc();
    let window = tsc_hz.saturating_mul(u64::from(APIC_MEASURE_MICROS)) / 1_000_000;

    if window == 0 {
        return Err("the APIC measurement window is zero");
    }

    while read_tsc().wrapping_sub(start) < window {
        core::hint::spin_loop();
    }

    let remaining = read_mmio(local_base, local::TIMER_CURRENT_COUNT);

    write_mmio(local_base, local::TIMER_INITIAL_COUNT, 0);

    if remaining == u32::MAX {
        return Err("the local APIC timer did not count");
    }

    let elapsed = u64::from(u32::MAX - remaining);
    let hz = hz_from_ticks(elapsed, APIC_MEASURE_MICROS).map_err(|error| error.description())?;

    if !(APIC_MIN_HZ..=APIC_MAX_HZ).contains(&hz) {
        return Err("the local APIC timer rate is outside the accepted range");
    }

    Ok(hz)
}
