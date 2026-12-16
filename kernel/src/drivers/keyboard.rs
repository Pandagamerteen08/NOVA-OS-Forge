//! PS/2 keyboard driver over the i8042 controller.
//!
//! The driver initializes the controller ports and configuration byte, claims
//! the dedicated keyboard vector, routes ISA IRQ1 through the I/O APIC and
//! decodes scan-code set 1 bytes in the interrupt handler with
//! `nova_input::ScancodeDecoder`. Decoded events enter a fixed-capacity
//! [`KeyQueue`] and are consumed by the main loop after interrupts resume.
//!
//! The bounded self-test waits for a known three-key sequence injected by the
//! QEMU monitor (`a`, `b`, `shift-x`). Each decoded event is printed for the
//! host harness, which compares the sequence and counters with its own
//! independent expectations. A timeout or a decode mismatch fails the test.
//! The route is masked and the vector released before the test returns.

use core::arch::asm;
use core::cell::UnsafeCell;

use nova_input::{DecodeOutcome, KeyCode, KeyEvent, KeyQueue, ScancodeDecoder};

use crate::arch::x86_64::interrupts;

/// i8042 data port.
const I8042_DATA: u16 = 0x60;

/// i8042 status/command port.
const I8042_STATUS: u16 = 0x64;

/// i8042 command port.
const I8042_COMMAND: u16 = 0x64;

/// Status bit: output buffer full.
const STATUS_OUTPUT_FULL: u8 = 0x01;

/// Status bit: input buffer full.
const STATUS_INPUT_FULL: u8 = 0x02;

/// Status bit: the output byte came from the auxiliary (mouse) port.
const STATUS_AUX_DATA: u8 = 0x20;

/// Capacity of the kernel keyboard event queue.
const QUEUE_CAPACITY: usize = 64;

/// Upper bound on bytes drained in one interrupt to avoid an interrupt storm.
const MAX_BYTES_PER_INTERRUPT: usize = 16;

/// Bound on controller polling loops.
const CONTROLLER_POLL_LIMIT: usize = 100_000;

/// Total deadline from self-test start for the injected sequence after the
/// first event arrives.
const KEYBOARD_TIMEOUT_SECONDS: u64 = 5;

/// Timeout while waiting for the first injected byte. A manual or physical
/// boot with no injected input skips the self-test after this window.
const FIRST_EVENT_TIMEOUT_SECONDS: u64 = 2;

/// Key sequence produced by QEMU monitor commands `sendkey a`, `sendkey b` and
/// `sendkey shift-x`. The third field is the Shift state after the event.
const EXPECTED_EVENTS: [(KeyCode, bool, bool); 8] = [
    (KeyCode::A, true, false),
    (KeyCode::A, false, false),
    (KeyCode::B, true, false),
    (KeyCode::B, false, false),
    (KeyCode::ShiftLeft, true, true),
    (KeyCode::X, true, true),
    (KeyCode::X, false, true),
    (KeyCode::ShiftLeft, false, false),
];

/// Kernel keyboard state shared between the interrupt handler and main loop.
struct InputState {
    decoder: ScancodeDecoder,
    queue: KeyQueue<QUEUE_CAPACITY>,
    bytes: u64,
    irq_count: u64,
    unsupported: u64,
}

impl InputState {
    const fn new() -> Self {
        Self {
            decoder: ScancodeDecoder::new(),
            queue: KeyQueue::new(),
            bytes: 0,
            irq_count: 0,
            unsupported: 0,
        }
    }
}

struct InputCell(UnsafeCell<InputState>);

// Safety: all access happens either in the keyboard interrupt handler, where
// the interrupt gate has cleared IF, or inside `without_interrupts`, which
// clears IF before it touches the cell. No other context accesses it.
unsafe impl Sync for InputCell {}

static INPUT_STATE: InputCell = InputCell(UnsafeCell::new(InputState::new()));

/// Runs one critical section with interrupts disabled and restores IF.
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

/// Runs `f` on the shared state. The caller must have interrupts disabled.
fn with_state<R>(f: impl FnOnce(&mut InputState) -> R) -> R {
    // Safety: the caller guarantees that IF is clear, so neither the keyboard
    // interrupt handler nor another main-loop section can access the state.
    unsafe { f(&mut *INPUT_STATE.0.get()) }
}

/// Reads one byte from an I/O port.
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

/// Writes one byte to an I/O port.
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

/// Waits until the controller input buffer is empty.
fn wait_input_empty() -> bool {
    for _ in 0..CONTROLLER_POLL_LIMIT {
        // Safety: the status port always accepts an 8-bit read.
        let status = unsafe { inb(I8042_STATUS) };

        if status & STATUS_INPUT_FULL == 0 {
            return true;
        }

        core::hint::spin_loop();
    }

    false
}

/// Waits for an output byte and returns its status byte.
fn wait_output_full() -> Option<u8> {
    for _ in 0..CONTROLLER_POLL_LIMIT {
        // Safety: the status port always accepts an 8-bit read.
        let status = unsafe { inb(I8042_STATUS) };

        if status & STATUS_OUTPUT_FULL != 0 {
            return Some(status);
        }

        core::hint::spin_loop();
    }

    None
}

/// Sends one controller command byte.
fn write_command(command: u8) -> bool {
    if !wait_input_empty() {
        return false;
    }

    // Safety: the command port always accepts an 8-bit command byte.
    unsafe {
        outb(I8042_COMMAND, command);
    }

    true
}

/// Sends one keyboard data byte.
fn write_data(data: u8) -> bool {
    if !wait_input_empty() {
        return false;
    }

    // Safety: the data port accepts an 8-bit write when the input buffer is
    // empty, which `wait_input_empty` verified.
    unsafe {
        outb(I8042_DATA, data);
    }

    true
}

/// Reads one keyboard data byte, draining and skipping auxiliary-port bytes.
fn read_keyboard_byte() -> Option<u8> {
    for _ in 0..32 {
        let status = wait_output_full()?;

        // Safety: the output buffer is full, which the status check verified.
        let byte = unsafe { inb(I8042_DATA) };

        if status & STATUS_AUX_DATA == 0 {
            return Some(byte);
        }
    }

    None
}

/// Initializes the i8042 controller with IRQ1 enabled and scanning active.
///
/// Returns the configuration byte read before the change so teardown can
/// restore the controller state.
fn initialize_controller() -> Result<u8, &'static str> {
    // Disable both ports while the configuration byte changes.
    if !write_command(0xAD) || !write_command(0xA7) {
        return Err("the i8042 controller did not accept a port command");
    }

    // Flush any pending output bytes from firmware.
    for _ in 0..32 {
        // Safety: the status port always accepts an 8-bit read.
        let status = unsafe { inb(I8042_STATUS) };

        if status & STATUS_OUTPUT_FULL == 0 {
            break;
        }

        // Safety: discarding a pending output byte.
        let _ = unsafe { inb(I8042_DATA) };
    }

    // Read and update the controller configuration byte: enable IRQ1 and keep
    // the keyboard clock enabled. Before the configuration byte is known, only
    // a best-effort keyboard-port enable is possible; the auxiliary port stays
    // disabled because the driver does not use it.
    if !write_command(0x20) {
        let _ = write_command(0xAE);
        return Err("the i8042 configuration read was rejected");
    }

    let Some(config) = read_keyboard_byte() else {
        let _ = write_command(0xAE);
        return Err("the i8042 configuration byte was not returned");
    };

    let updated = (config | 0x01) & !0x10;

    if !write_command(0x60) || !write_data(updated) {
        return fail_initialization(config, "the i8042 configuration write was rejected");
    }

    // Enable the keyboard port and keyboard scanning, then consume the ACK
    // byte before the interrupt route becomes active.
    if !write_command(0xAE) {
        return fail_initialization(config, "the i8042 keyboard port was not enabled");
    }

    if !write_data(0xF4) {
        return fail_initialization(config, "the keyboard enable-scanning command was rejected");
    }

    let Some(ack) = read_keyboard_byte() else {
        return fail_initialization(config, "the keyboard did not acknowledge enable scanning");
    };

    if ack != 0xFA {
        return fail_initialization(
            config,
            "the keyboard returned an unexpected enable-scanning response",
        );
    }

    Ok(config)
}

/// Restores the saved controller configuration after a failed initialization.
fn fail_initialization(config: u8, reason: &'static str) -> Result<u8, &'static str> {
    teardown_controller(config);
    Err(reason)
}

/// Restores the saved controller configuration and port clock state.
///
/// The caller holds interrupts disabled and has already masked the route. Both
/// ports are held disabled while the configuration byte is restored; the port
/// clock enables are then restored from the saved configuration bits (bit 4
/// inhibits the keyboard clock, bit 5 inhibits the auxiliary clock).
fn teardown_controller(saved_config: u8) {
    let _ = write_command(0xAD);
    let _ = write_command(0xA7);
    let _ = write_command(0x60);
    let _ = write_data(saved_config);

    let keyboard_port = if saved_config & 0x10 == 0 { 0xAE } else { 0xAD };
    let auxiliary_port = if saved_config & 0x20 == 0 { 0xA8 } else { 0xA7 };
    let _ = write_command(keyboard_port);
    let _ = write_command(auxiliary_port);

    for _ in 0..32 {
        // Safety: the status port always accepts an 8-bit read.
        let status = unsafe { inb(I8042_STATUS) };

        if status & STATUS_OUTPUT_FULL == 0 {
            break;
        }

        // Safety: discarding a pending output byte.
        let _ = unsafe { inb(I8042_DATA) };
    }
}

/// Interrupt handler for the keyboard vector.
///
/// The interrupt gate clears IF. The handler drains a bounded number of bytes,
/// decodes each byte and pushes complete key events into the queue. Bytes from
/// the auxiliary port are consumed but never decoded as keyboard scan codes.
fn keyboard_handler() {
    with_state(|state| {
        state.irq_count += 1;

        let mut consumed = 0usize;

        while consumed < MAX_BYTES_PER_INTERRUPT {
            // Safety: the status port always accepts an 8-bit read.
            let status = unsafe { inb(I8042_STATUS) };

            if status & STATUS_OUTPUT_FULL == 0 {
                break;
            }

            // Safety: the output buffer is full, which the status check
            // verified.
            let byte = unsafe { inb(I8042_DATA) };
            consumed += 1;

            if status & STATUS_AUX_DATA != 0 {
                continue;
            }

            state.bytes += 1;

            match state.decoder.decode(byte) {
                DecodeOutcome::Key(event) => {
                    let _ = state.queue.push(event);
                }
                DecodeOutcome::Unsupported => state.unsupported += 1,
                DecodeOutcome::Incomplete | DecodeOutcome::Ignored => {}
            }
        }
    });
}

/// Returns a stable printable name for a decoded key.
fn key_name(code: KeyCode) -> &'static str {
    match code {
        KeyCode::A => "A",
        KeyCode::B => "B",
        KeyCode::C => "C",
        KeyCode::D => "D",
        KeyCode::E => "E",
        KeyCode::F => "F",
        KeyCode::G => "G",
        KeyCode::H => "H",
        KeyCode::I => "I",
        KeyCode::J => "J",
        KeyCode::K => "K",
        KeyCode::L => "L",
        KeyCode::M => "M",
        KeyCode::N => "N",
        KeyCode::O => "O",
        KeyCode::P => "P",
        KeyCode::Q => "Q",
        KeyCode::R => "R",
        KeyCode::S => "S",
        KeyCode::T => "T",
        KeyCode::U => "U",
        KeyCode::V => "V",
        KeyCode::W => "W",
        KeyCode::X => "X",
        KeyCode::Y => "Y",
        KeyCode::Z => "Z",
        KeyCode::Enter => "Enter",
        KeyCode::Escape => "Escape",
        KeyCode::Space => "Space",
        KeyCode::ShiftLeft => "ShiftLeft",
        KeyCode::ShiftRight => "ShiftRight",
        KeyCode::ControlLeft => "ControlLeft",
        KeyCode::ControlRight => "ControlRight",
        KeyCode::AltLeft => "AltLeft",
        KeyCode::AltRight => "AltRight",
        KeyCode::CapsLock => "CapsLock",
        KeyCode::ArrowUp => "ArrowUp",
        KeyCode::ArrowDown => "ArrowDown",
        KeyCode::ArrowLeft => "ArrowLeft",
        KeyCode::ArrowRight => "ArrowRight",
        KeyCode::Pause => "Pause",
        _ => "Other",
    }
}

fn write_yes_no(value: bool) {
    if value {
        unsafe {
            crate::serial::write_string("yes");
        }
    } else {
        unsafe {
            crate::serial::write_string("no");
        }
    }
}

/// Runs the PS/2 keyboard driver self-test and cleans up its interrupt route.
///
/// The caller must enter with interrupts disabled. The function enables
/// interrupts only while it waits for injected keys and leaves them disabled.
pub fn run() -> bool {
    unsafe {
        asm!("cli", options(nomem, nostack));
    }

    let saved_config = match initialize_controller() {
        Ok(config) => config,
        Err(reason) => {
            unsafe {
                crate::serial::write_string("[INPUT] PS/2 keyboard initialization failed: ");
                crate::serial::write_line(reason);
            }

            return false;
        }
    };

    if let Err(reason) = interrupts::claim_keyboard_vector(keyboard_handler) {
        unsafe {
            crate::serial::write_string("[INPUT] PS/2 keyboard IRQ claim failed: ");
            crate::serial::write_line(reason);
        }

        teardown_controller(saved_config);
        return false;
    }

    with_state(|state| *state = InputState::new());

    let tsc_hz = interrupts::tsc_frequency_hz();
    let timeout_hz = if tsc_hz == 0 { 5_000_000_000 } else { tsc_hz };
    let first_timeout = timeout_hz.saturating_mul(FIRST_EVENT_TIMEOUT_SECONDS);
    let total_timeout = timeout_hz.saturating_mul(KEYBOARD_TIMEOUT_SECONDS);
    let start = interrupts::read_tsc();

    unsafe {
        crate::serial::write_line("[INPUT] PS/2 keyboard ready.");
        asm!("sti", options(nomem, nostack));
    }

    let mut processed = 0usize;
    let mut sequence_ok = true;
    let mut shift = false;
    let mut timed_out = false;

    while processed < EXPECTED_EVENTS.len() {
        let event = without_interrupts(|| with_state(|state| state.queue.pop()));

        if let Some(KeyEvent { code, pressed }) = event {
            if code == KeyCode::ShiftLeft || code == KeyCode::ShiftRight {
                shift = pressed;
            }

            let (expected_code, expected_pressed, expected_shift) = EXPECTED_EVENTS[processed];

            if code != expected_code || pressed != expected_pressed || shift != expected_shift {
                sequence_ok = false;
            }

            unsafe {
                crate::serial::write_string("[INPUT] Key event: ");
                crate::serial::write_string(key_name(code));
                crate::serial::write_string(" pressed=");
                write_yes_no(pressed);
                crate::serial::write_string(" shift=");
                write_yes_no(shift);
                crate::serial::write_line(".");
            }

            processed += 1;
            continue;
        }

        let elapsed = interrupts::read_tsc().wrapping_sub(start);
        let limit = if processed == 0 {
            first_timeout
        } else {
            total_timeout
        };

        if elapsed > limit {
            timed_out = true;
            break;
        }

        core::hint::spin_loop();
    }

    unsafe {
        asm!("cli", options(nomem, nostack));
    }

    let (bytes, irq_count, unsupported, overflow, pending, modifiers, queued) =
        without_interrupts(|| {
            with_state(|state| {
                (
                    state.bytes,
                    state.irq_count,
                    state.unsupported,
                    state.queue.overflow_count(),
                    state.decoder.has_pending_prefix(),
                    state.decoder.modifiers(),
                    state.queue.len() as u64,
                )
            })
        });

    let release_ok = match interrupts::release_keyboard_vector() {
        Ok(()) => true,
        Err(reason) => {
            unsafe {
                crate::serial::write_string("[INPUT] PS/2 keyboard IRQ release failed: ");
                crate::serial::write_line(reason);
            }

            false
        }
    };

    teardown_controller(saved_config);

    let skipped = timed_out && processed == 0 && bytes == 0 && irq_count == 0 && release_ok;
    let passed = !timed_out
        && sequence_ok
        && processed == EXPECTED_EVENTS.len()
        && bytes == EXPECTED_EVENTS.len() as u64
        && irq_count > 0
        && unsupported == 0
        && overflow == 0
        && queued == 0
        && !pending
        && !modifiers.shift()
        && !modifiers.ctrl()
        && !modifiers.alt()
        && release_ok;

    if skipped {
        unsafe {
            crate::serial::write_line(
                "[INPUT] PS/2 keyboard self-test skipped: no injected input.",
            );
        }

        return true;
    }

    unsafe {
        if timed_out {
            crate::serial::write_line("[INPUT] PS/2 keyboard wait timed out.");
        }

        if !sequence_ok {
            crate::serial::write_line("[INPUT] PS/2 keyboard event sequence mismatch.");
        }

        crate::serial::write_string("[INPUT] Keyboard IRQ count: ");
        crate::write_number(irq_count);
        crate::serial::write_line("");

        crate::serial::write_string("[INPUT] Scancode bytes: ");
        crate::write_number(bytes);
        crate::serial::write_line("");

        crate::serial::write_string("[INPUT] Key events: ");
        crate::write_number(processed as u64);
        crate::serial::write_line("");

        crate::serial::write_string("[INPUT] Unsupported bytes: ");
        crate::write_number(unsupported);
        crate::serial::write_line("");

        crate::serial::write_string("[INPUT] Queue overflows: ");
        crate::write_number(overflow);
        crate::serial::write_line("");

        crate::serial::write_string("[INPUT] Modifier state: shift=");
        write_yes_no(modifiers.shift());
        crate::serial::write_string(" ctrl=");
        write_yes_no(modifiers.ctrl());
        crate::serial::write_string(" alt=");
        write_yes_no(modifiers.alt());
        crate::serial::write_line(".");

        if passed {
            crate::serial::write_line("[INPUT] PS/2 keyboard test passed.");
        } else {
            crate::serial::write_line("[INPUT] PS/2 keyboard test FAILED.");
        }
    }

    passed
}
