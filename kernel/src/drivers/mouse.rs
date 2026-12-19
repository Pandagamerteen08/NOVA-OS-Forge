#![cfg_attr(
    any(
        feature = "exception-test",
        feature = "page-fault-test",
        feature = "block-test"
    ),
    allow(dead_code)
)]

//! PS/2 mouse driver over the i8042 auxiliary port.
//!
//! The driver detects the auxiliary device, resets it, optionally enables
//! IntelliMouse four-byte wheel reporting, routes ISA IRQ12 through the I/O
//! APIC and decodes packets with `nova_input::mouse`. Pointer events enter a
//! bounded kernel queue that is readable only by the single input owner
//! selected by the kernel service-launch path. A missing mouse is reported and
//! never blocks keyboard-only operation.

use core::arch::asm;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

use nova_input::mouse::{MouseDecodeOutcome, MouseDecoder, PointerEvent, PointerQueue};

use crate::arch::x86_64::interrupts;

/// i8042 data port.
const I8042_DATA: u16 = 0x60;
/// i8042 status/command port.
const I8042_STATUS: u16 = 0x64;
/// i8042 command port.
const I8042_COMMAND: u16 = 0x64;

const STATUS_OUTPUT_FULL: u8 = 0x01;
const STATUS_INPUT_FULL: u8 = 0x02;
const STATUS_AUX_DATA: u8 = 0x20;

const CONTROLLER_POLL_LIMIT: usize = 100_000;
const MAX_BYTES_PER_INTERRUPT: usize = 16;
const POINTER_QUEUE_CAPACITY: usize = 64;

/// Kernel pointer state shared between the IRQ handler and syscall paths.
struct MouseState {
    decoder: MouseDecoder,
    queue: PointerQueue<POINTER_QUEUE_CAPACITY>,
    owner_pid: u64,
    ready: bool,
    wheel: bool,
    irq_count: u64,
    bytes: u64,
    invalid_packets: u64,
    overflow_packets: u64,
    queue_overflows: u64,
}

impl MouseState {
    const fn new() -> Self {
        Self {
            decoder: MouseDecoder::new(),
            queue: PointerQueue::new(),
            owner_pid: 0,
            ready: false,
            wheel: false,
            irq_count: 0,
            bytes: 0,
            invalid_packets: 0,
            overflow_packets: 0,
            queue_overflows: 0,
        }
    }
}

struct MouseCell(UnsafeCell<MouseState>);

// Safety: all access happens in the IRQ12 handler (IF clear), during boot with
// interrupts disabled, or inside `without_interrupts`.
unsafe impl Sync for MouseCell {}

static MOUSE_STATE: MouseCell = MouseCell(UnsafeCell::new(MouseState::new()));

fn without_interrupts<R>(f: impl FnOnce() -> R) -> R {
    let flags: u64;

    unsafe {
        asm!("pushfq", "pop {}", "cli", out(reg) flags);
    }

    let result = f();

    if flags & (1 << 9) != 0 {
        unsafe {
            asm!("sti", options(nomem, nostack));
        }
    }

    result
}

fn with_state<R>(f: impl FnOnce(&mut MouseState) -> R) -> R {
    // Safety: callers hold IF clear or run in the IRQ gate.
    unsafe { f(&mut *MOUSE_STATE.0.get()) }
}

unsafe fn inb(port: u16) -> u8 {
    let value: u8;

    unsafe {
        asm!(
            "in al, dx",
            out("al") value,
            in("dx") port,
            options(nomem, nostack, preserves_flags)
        );
    }

    value
}

unsafe fn outb(port: u16, value: u8) {
    unsafe {
        asm!(
            "out dx, al",
            in("dx") port,
            in("al") value,
            options(nomem, nostack, preserves_flags)
        );
    }
}

fn wait_input_empty() -> bool {
    for _ in 0..CONTROLLER_POLL_LIMIT {
        // Safety: status port reads are always valid.
        if unsafe { inb(I8042_STATUS) } & STATUS_INPUT_FULL == 0 {
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

fn write_command(command: u8) -> bool {
    if !wait_input_empty() {
        return false;
    }
    // Safety: the input buffer is empty.
    unsafe {
        outb(I8042_COMMAND, command);
    }
    true
}

fn write_data(data: u8) -> bool {
    if !wait_input_empty() {
        return false;
    }
    // Safety: the input buffer is empty.
    unsafe {
        outb(I8042_DATA, data);
    }
    true
}

fn flush_output() {
    for _ in 0..32 {
        // Safety: the status port is readable.
        let status = unsafe { inb(I8042_STATUS) };
        if status & STATUS_OUTPUT_FULL == 0 {
            break;
        }
        // Safety: discard one pending output byte.
        let _ = unsafe { inb(I8042_DATA) };
    }
}

/// Waits for one controller reply that is not marked as auxiliary data.
fn read_controller_reply() -> Option<u8> {
    for _ in 0..CONTROLLER_POLL_LIMIT {
        // Safety: the status port is readable.
        let status = unsafe { inb(I8042_STATUS) };
        if status & STATUS_OUTPUT_FULL == 0 {
            continue;
        }
        // Safety: output buffer is full.
        let byte = unsafe { inb(I8042_DATA) };
        if status & STATUS_AUX_DATA == 0 {
            return Some(byte);
        }
    }
    None
}

/// Waits for one auxiliary-port reply byte.
fn read_aux_byte() -> Option<u8> {
    for _ in 0..CONTROLLER_POLL_LIMIT {
        // Safety: the status port is readable.
        let status = unsafe { inb(I8042_STATUS) };
        if status & STATUS_OUTPUT_FULL == 0 {
            continue;
        }
        // Safety: output buffer is full.
        let byte = unsafe { inb(I8042_DATA) };
        if status & STATUS_AUX_DATA != 0 {
            return Some(byte);
        }
    }
    None
}

fn aux_write(byte: u8) -> bool {
    write_command(0xD4) && write_data(byte)
}

fn expect_ack() -> bool {
    read_aux_byte() == Some(0xFA)
}

fn set_sample_rate(rate: u8) -> bool {
    aux_write(0xF3) && expect_ack() && aux_write(rate) && expect_ack()
}

fn set_resolution(value: u8) -> bool {
    aux_write(0xE8) && expect_ack() && aux_write(value) && expect_ack()
}

/// Initializes the auxiliary port and returns whether wheel packets are on.
fn initialize_mouse() -> Result<bool, &'static str> {
    // Disable the auxiliary port while the controller configuration changes.
    if !write_command(0xA7) || !wait_input_empty() {
        return Err("the i8042 controller rejected the auxiliary disable command");
    }
    flush_output();

    if !write_command(0x20) {
        return Err("the i8042 configuration read was rejected");
    }
    let config = read_controller_reply().ok_or("the i8042 configuration byte was not returned")?;

    // Enable IRQ1 and IRQ12, and allow both port clocks. Preserve all other
    // controller configuration bits.
    let updated = (config | 0x03) & !(0x10 | 0x20);
    if !write_command(0x60) || !write_data(updated) {
        return Err("the i8042 configuration write was rejected");
    }

    if !write_command(0xA8) || !wait_input_empty() {
        return Err("the i8042 auxiliary port was not enabled");
    }

    // Reset the device: ACK, self-test pass (0xAA), then device ID.
    if !aux_write(0xFF) {
        return Err("the mouse reset command was rejected");
    }
    if !expect_ack() {
        return Err("the mouse did not acknowledge reset");
    }
    let self_test = read_aux_byte().ok_or("the mouse self-test byte was not returned")?;
    if self_test != 0xAA {
        return Err("the mouse self-test failed");
    }
    let mut device_id = read_aux_byte().ok_or("the mouse device ID was not returned")?;
    let mut wheel = device_id == 0x03;

    // Try the standard IntelliMouse magic sample-rate sequence when the device
    // starts in three-byte mode.
    if !wheel
        && set_sample_rate(200)
        && set_sample_rate(100)
        && set_sample_rate(80)
        && aux_write(0xF2)
        && expect_ack()
        && let Some(id) = read_aux_byte()
    {
        device_id = id;
        wheel = device_id == 0x03;
    }

    // Restore a practical reporting rate and resolution before enabling data.
    if !set_sample_rate(100) || !set_resolution(2) {
        return Err("the mouse sample-rate or resolution setup failed");
    }
    if !aux_write(0xF4) || !expect_ack() {
        return Err("the mouse did not acknowledge data reporting");
    }

    Ok(wheel)
}

fn disable_auxiliary_port() {
    let _ = write_command(0xA7);
    if write_command(0x20)
        && let Some(config) = read_controller_reply()
    {
        let updated = config & !0x02;
        let _ = write_command(0x60);
        let _ = write_data(updated);
    }
}

/// Routes one auxiliary byte into the decoder and bounded pointer queue.
pub(crate) fn handle_aux_byte(byte: u8) {
    with_state(|state| {
        state.bytes += 1;
        match state.decoder.decode(byte) {
            MouseDecodeOutcome::Event(event) => {
                if !state.queue.push(event) {
                    state.queue_overflows = state.queue_overflows.saturating_add(1);
                }
            }
            MouseDecodeOutcome::InvalidSync => {
                state.invalid_packets = state.invalid_packets.saturating_add(1);
            }
            MouseDecodeOutcome::Overflow => {
                state.overflow_packets = state.overflow_packets.saturating_add(1);
            }
            MouseDecodeOutcome::None => {}
        }
    });
}

/// Dedicated IRQ12 handler.
fn mouse_handler() {
    with_state(|state| {
        state.irq_count += 1;
        let mut consumed = 0usize;

        while consumed < MAX_BYTES_PER_INTERRUPT {
            // Safety: status port is readable.
            let status = unsafe { inb(I8042_STATUS) };
            if status & STATUS_OUTPUT_FULL == 0 {
                break;
            }
            // Safety: output buffer is full.
            let byte = unsafe { inb(I8042_DATA) };
            consumed += 1;

            if status & STATUS_AUX_DATA != 0 {
                state.bytes += 1;
                match state.decoder.decode(byte) {
                    MouseDecodeOutcome::Event(event) => {
                        if !state.queue.push(event) {
                            state.queue_overflows = state.queue_overflows.saturating_add(1);
                        }
                    }
                    MouseDecodeOutcome::InvalidSync => {
                        state.invalid_packets = state.invalid_packets.saturating_add(1);
                    }
                    MouseDecodeOutcome::Overflow => {
                        state.overflow_packets = state.overflow_packets.saturating_add(1);
                    }
                    MouseDecodeOutcome::None => {}
                }
            }
        }
    });
}

/// Starts the persistent PS/2 mouse service after the keyboard service.
pub fn start_service() -> Result<(), &'static str> {
    let wheel = match initialize_mouse() {
        Ok(wheel) => wheel,
        Err(reason) => {
            disable_auxiliary_port();
            unsafe {
                crate::serial::write_string("[INPUT] PS/2 mouse absent: ");
                crate::serial::write_line(reason);
            }
            return Err(reason);
        }
    };

    if let Err(reason) = interrupts::claim_mouse_vector(mouse_handler) {
        disable_auxiliary_port();
        unsafe {
            crate::serial::write_string("[INPUT] PS/2 mouse IRQ claim failed: ");
            crate::serial::write_line(reason);
        }
        return Err(reason);
    }

    with_state(|state| {
        *state = MouseState::new();
        state.decoder.set_wheel(wheel);
        state.wheel = wheel;
        state.ready = true;
    });

    unsafe {
        crate::serial::write_string("[INPUT] PS/2 mouse ready: 3 buttons, wheel=");
        if wheel {
            crate::serial::write_string("yes");
        } else {
            crate::serial::write_string("no");
        }
        crate::serial::write_line(".");
        crate::serial::write_line("[INPUT] Persistent pointer service started.");
    }

    Ok(())
}

static USB_MOUSE_READY: AtomicBool = AtomicBool::new(false);

/// Returns true after the mouse listener claimed its route and enabled reporting.
pub fn ready() -> bool {
    USB_MOUSE_READY.load(Ordering::SeqCst) || without_interrupts(|| with_state(|state| state.ready))
}

/// Records that an xHCI USB HID boot mouse is bound.
pub fn mark_usb_mouse_ready(ready: bool) {
    USB_MOUSE_READY.store(ready, Ordering::SeqCst);
}

/// Logs one decoded USB HID pointer event for QEMU/runtime verification.
fn log_usb_pointer_event(event: PointerEvent, pushed: bool) {
    unsafe {
        crate::serial::write_string("[INPUT] USB pointer event dx=");
        log_signed(i32::from(event.dx));
        crate::serial::write_string(" dy=");
        log_signed(i32::from(event.dy));
        crate::serial::write_string(" buttons=");
        crate::write_number(u64::from(event.buttons));
        crate::serial::write_string(" wheel=");
        log_signed(i32::from(event.wheel));
        crate::serial::write_string(" queued=");
        crate::write_number(u64::from(pushed));
        crate::serial::write_line("");
    }
}

fn log_signed(value: i32) {
    if value < 0 {
        unsafe {
            crate::serial::write_string("-");
        }
    }
    crate::write_number(value.unsigned_abs() as u64);
}

/// Queues one decoded USB HID pointer event into the owned pointer queue.
pub fn queue_usb_pointer_event(event: PointerEvent) {
    let pushed = without_interrupts(|| {
        with_state(|state| {
            state.bytes = state.bytes.saturating_add(1);
            if state.queue.push(event) {
                true
            } else {
                state.queue_overflows = state.queue_overflows.saturating_add(1);
                false
            }
        })
    });
    log_usb_pointer_event(event, pushed);
}

/// Grants the pointer queue to one kernel-selected process.
pub fn set_input_owner(pid: u64) -> Result<(), &'static str> {
    if pid == 0 {
        return Err("the pointer owner PID is zero");
    }

    // Drain pending USB reports before clearing the queue for the new owner.
    crate::hardware::poll_usb_input();

    let result = without_interrupts(|| {
        with_state(|state| {
            if state.owner_pid == pid {
                return Ok(());
            }
            if state.owner_pid != 0 {
                return Err("the pointer queue already has an owner");
            }
            state.queue.clear();
            state.owner_pid = pid;
            Ok(())
        })
    });

    if result.is_ok() {
        unsafe {
            crate::serial::write_string("[INPUT] Pointer input owner set to PID ");
            crate::write_number(pid);
            crate::serial::write_line(".");
        }
    }

    result
}

/// Releases pointer ownership when the owner exits or faults.
pub fn release_input_owner(pid: u64) -> bool {
    if pid == 0 {
        return without_interrupts(|| with_state(|state| state.owner_pid == 0));
    }

    let (released, changed) = without_interrupts(|| {
        with_state(|state| {
            if state.owner_pid == pid {
                state.owner_pid = 0;
                state.queue.clear();
                (true, true)
            } else {
                (state.owner_pid == 0, false)
            }
        })
    });

    if changed {
        unsafe {
            crate::serial::write_string("[INPUT] Pointer input ownership released for PID ");
            crate::write_number(pid);
            crate::serial::write_line(".");
        }
    }

    released
}

/// Removes the oldest pointer event for the owning process.
pub fn pop_event_for(pid: u64) -> Option<PointerEvent> {
    // Drain any completed USB HID reports before checking the shared queue.
    crate::hardware::poll_usb_input();
    without_interrupts(|| {
        with_state(|state| {
            if state.owner_pid == 0 || state.owner_pid != pid {
                return None;
            }
            state.queue.pop()
        })
    })
}
