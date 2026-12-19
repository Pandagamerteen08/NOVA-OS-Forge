#![cfg_attr(
    any(
        feature = "exception-test",
        feature = "page-fault-test",
        feature = "block-test"
    ),
    allow(dead_code)
)]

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
use core::sync::atomic::{AtomicBool, Ordering};

use nova_input::{DecodeOutcome, KeyCode, KeyEvent, KeyQueue, Modifiers, ScancodeDecoder};
use nova_syscall::key as abi_key;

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
                crate::drivers::mouse::handle_aux_byte(byte);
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

// ============================================================
// PERSISTENT KEYBOARD SERVICE
// ============================================================
// Dedicated exception/page-fault/block-test kernels keep only the bounded boot
// self-test and never launch Terminal, so these service helpers are unused
// there. The normal kernel build still enforces dead-code checks on them.

/// Capacity of the persistent keyboard service queue.
const SERVICE_QUEUE_CAPACITY: usize = 64;

/// One ordered event queued for a user-space reader.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceEvent {
    /// Stable ABI key code.
    pub code: u16,
    /// True for a key press.
    pub pressed: bool,
    /// Modifier snapshot after the event.
    pub modifiers: u8,
}

const EMPTY_SERVICE_EVENT: ServiceEvent = ServiceEvent {
    code: 0,
    pressed: false,
    modifiers: 0,
};

/// Kernel-only persistent keyboard state.
struct ServiceState {
    decoder: ScancodeDecoder,
    queue: [ServiceEvent; SERVICE_QUEUE_CAPACITY],
    head: usize,
    tail: usize,
    len: usize,
    overflow: u64,
    shortcut_latched: bool,
    shortcut_count: u64,
    irq_count: u64,
    bytes: u64,
    unsupported: u64,
    /// PID allowed to consume queued events, or zero when unowned.
    owner_pid: u64,
    /// Test owner that consumes only kernel-queued synthetic events.
    ignore_hardware_events: bool,
}

impl ServiceState {
    const fn new() -> Self {
        Self {
            decoder: ScancodeDecoder::new(),
            queue: [EMPTY_SERVICE_EVENT; SERVICE_QUEUE_CAPACITY],
            head: 0,
            tail: 0,
            len: 0,
            overflow: 0,
            shortcut_latched: false,
            shortcut_count: 0,
            irq_count: 0,
            bytes: 0,
            unsupported: 0,
            owner_pid: 0,
            ignore_hardware_events: false,
        }
    }

    fn push(&mut self, event: ServiceEvent) -> bool {
        if self.len == SERVICE_QUEUE_CAPACITY {
            self.overflow = self.overflow.saturating_add(1);
            return false;
        }

        self.queue[self.tail] = event;
        self.tail = (self.tail + 1) % SERVICE_QUEUE_CAPACITY;
        self.len += 1;
        true
    }

    fn pop(&mut self) -> Option<ServiceEvent> {
        if self.len == 0 {
            return None;
        }

        let event = self.queue[self.head];
        self.head = (self.head + 1) % SERVICE_QUEUE_CAPACITY;
        self.len -= 1;
        Some(event)
    }

    fn clear_queue(&mut self) {
        self.head = 0;
        self.tail = 0;
        self.len = 0;
    }
}

struct ServiceCell(UnsafeCell<ServiceState>);

// Safety: the kernel is single-core. The service state is accessed only from
// the keyboard interrupt handler and from functions that keep IF clear or wrap
// the access in `without_interrupts`.
unsafe impl Sync for ServiceCell {}

static SERVICE_STATE: ServiceCell = ServiceCell(UnsafeCell::new(ServiceState::new()));

fn with_service<R>(f: impl FnOnce(&mut ServiceState) -> R) -> R {
    // Safety: callers either run in the keyboard interrupt handler (IF clear)
    // or hold IF clear through `without_interrupts`.
    unsafe { f(&mut *SERVICE_STATE.0.get()) }
}

/// Encodes one physical key into the stable keyboard ABI code.
pub fn encode_key(code: KeyCode) -> u16 {
    match code {
        KeyCode::A => abi_key::A,
        KeyCode::B => abi_key::A + 1,
        KeyCode::C => abi_key::A + 2,
        KeyCode::D => abi_key::A + 3,
        KeyCode::E => abi_key::A + 4,
        KeyCode::F => abi_key::A + 5,
        KeyCode::G => abi_key::A + 6,
        KeyCode::H => abi_key::A + 7,
        KeyCode::I => abi_key::A + 8,
        KeyCode::J => abi_key::A + 9,
        KeyCode::K => abi_key::A + 10,
        KeyCode::L => abi_key::A + 11,
        KeyCode::M => abi_key::A + 12,
        KeyCode::N => abi_key::A + 13,
        KeyCode::O => abi_key::A + 14,
        KeyCode::P => abi_key::A + 15,
        KeyCode::Q => abi_key::A + 16,
        KeyCode::R => abi_key::A + 17,
        KeyCode::S => abi_key::A + 18,
        KeyCode::T => abi_key::A + 19,
        KeyCode::U => abi_key::A + 20,
        KeyCode::V => abi_key::A + 21,
        KeyCode::W => abi_key::A + 22,
        KeyCode::X => abi_key::A + 23,
        KeyCode::Y => abi_key::A + 24,
        KeyCode::Z => abi_key::A + 25,
        KeyCode::Digit0 => abi_key::DIGIT0,
        KeyCode::Digit1 => abi_key::DIGIT0 + 1,
        KeyCode::Digit2 => abi_key::DIGIT0 + 2,
        KeyCode::Digit3 => abi_key::DIGIT0 + 3,
        KeyCode::Digit4 => abi_key::DIGIT0 + 4,
        KeyCode::Digit5 => abi_key::DIGIT0 + 5,
        KeyCode::Digit6 => abi_key::DIGIT0 + 6,
        KeyCode::Digit7 => abi_key::DIGIT0 + 7,
        KeyCode::Digit8 => abi_key::DIGIT0 + 8,
        KeyCode::Digit9 => abi_key::DIGIT0 + 9,
        KeyCode::Enter => abi_key::ENTER,
        KeyCode::Escape => abi_key::ESCAPE,
        KeyCode::Backspace => abi_key::BACKSPACE,
        KeyCode::Tab => abi_key::TAB,
        KeyCode::Space => abi_key::SPACE,
        KeyCode::ShiftLeft => abi_key::SHIFT_LEFT,
        KeyCode::ShiftRight => abi_key::SHIFT_RIGHT,
        KeyCode::ControlLeft => abi_key::CONTROL_LEFT,
        KeyCode::ControlRight => abi_key::CONTROL_RIGHT,
        KeyCode::AltLeft => abi_key::ALT_LEFT,
        KeyCode::AltRight => abi_key::ALT_RIGHT,
        KeyCode::CapsLock => abi_key::CAPS_LOCK,
        KeyCode::ArrowUp => abi_key::ARROW_UP,
        KeyCode::ArrowDown => abi_key::ARROW_DOWN,
        KeyCode::ArrowLeft => abi_key::ARROW_LEFT,
        KeyCode::ArrowRight => abi_key::ARROW_RIGHT,
        KeyCode::Home => abi_key::HOME,
        KeyCode::End => abi_key::END,
        KeyCode::Delete => abi_key::DELETE,
        KeyCode::Pause => abi_key::PAUSE,
        KeyCode::F1 => abi_key::F1,
        KeyCode::F2 => abi_key::F1 + 1,
        KeyCode::F3 => abi_key::F1 + 2,
        KeyCode::F4 => abi_key::F1 + 3,
        KeyCode::F5 => abi_key::F1 + 4,
        KeyCode::F6 => abi_key::F1 + 5,
        KeyCode::F7 => abi_key::F1 + 6,
        KeyCode::F8 => abi_key::F1 + 7,
        KeyCode::F9 => abi_key::F1 + 8,
        KeyCode::F10 => abi_key::F1 + 9,
        KeyCode::F11 => abi_key::F1 + 10,
        KeyCode::F12 => abi_key::F12,
        KeyCode::Minus => abi_key::MINUS,
        KeyCode::Equal => abi_key::EQUAL,
        KeyCode::LeftBracket => abi_key::LEFT_BRACKET,
        KeyCode::RightBracket => abi_key::RIGHT_BRACKET,
        KeyCode::Backslash => abi_key::BACKSLASH,
        KeyCode::Semicolon => abi_key::SEMICOLON,
        KeyCode::Apostrophe => abi_key::APOSTROPHE,
        KeyCode::Grave => abi_key::GRAVE,
        KeyCode::Comma => abi_key::COMMA,
        KeyCode::Period => abi_key::PERIOD,
        KeyCode::Slash => abi_key::SLASH,
        KeyCode::Other(_) => abi_key::OTHER_BASE,
        KeyCode::ExtendedOther(_) => abi_key::OTHER_EXTENDED,
    }
}

/// Encodes a modifier snapshot into the ABI bit mask.
pub fn encode_modifiers(modifiers: Modifiers) -> u8 {
    let mut bits = 0u8;

    if modifiers.shift() {
        bits |= nova_syscall::MODIFIER_SHIFT;
    }
    if modifiers.ctrl() {
        bits |= nova_syscall::MODIFIER_CTRL;
    }
    if modifiers.alt() {
        bits |= nova_syscall::MODIFIER_ALT;
    }
    if modifiers.caps_lock() {
        bits |= nova_syscall::MODIFIER_CAPS_LOCK;
    }

    bits
}

/// Interrupt handler for the persistent keyboard service.
///
/// The handler only drains and decodes bytes, queues them, and marks the exact
/// blocked owner runnable. User-memory copies, CR3 changes, FPU work and task
/// resumes belong to scheduler/resume context, never to this interrupt.
fn keyboard_service_handler() {
    let (pushed, owner_pid) = with_service(|state| {
        state.irq_count += 1;
        let mut pushed = false;
        let mut consumed = 0usize;

        while consumed < MAX_BYTES_PER_INTERRUPT {
            // Safety: the status port always accepts an 8-bit read.
            let status = unsafe { inb(I8042_STATUS) };

            if status & STATUS_OUTPUT_FULL == 0 {
                break;
            }

            // Safety: the output buffer is full, checked above.
            let byte = unsafe { inb(I8042_DATA) };
            consumed += 1;

            if status & STATUS_AUX_DATA != 0 {
                crate::drivers::mouse::handle_aux_byte(byte);
                continue;
            }

            state.bytes += 1;

            match state.decoder.decode(byte) {
                DecodeOutcome::Key(event) => {
                    // Synthetic boot self-tests must not consume a physical
                    // key release left over from the preceding injected test.
                    if state.ignore_hardware_events {
                        continue;
                    }

                    let modifiers = state.decoder.modifiers();
                    let is_t = event.code == KeyCode::T;
                    let is_q = event.code == KeyCode::Q;
                    let chord = modifiers.ctrl() && modifiers.alt();

                    if (is_t || is_q) && event.pressed && chord {
                        if !state.shortcut_latched {
                            state.shortcut_latched = true;
                            state.shortcut_count += 1;
                            if is_t {
                                pushed |= state.push(ServiceEvent {
                                    code: abi_key::SHORTCUT_FOCUS_TERMINAL,
                                    pressed: true,
                                    modifiers: encode_modifiers(modifiers),
                                });
                                unsafe {
                                    crate::serial::write_string(
                                        "[INPUT] Shortcut Ctrl+Alt+T: Terminal focus requested (single instance).",
                                    );
                                    crate::serial::write_line("");
                                }
                            } else {
                                pushed |= state.push(ServiceEvent {
                                    code: abi_key::SHORTCUT_CLOSE_TERMINAL,
                                    pressed: true,
                                    modifiers: encode_modifiers(modifiers),
                                });
                                unsafe {
                                    crate::serial::write_string(
                                        "[INPUT] Shortcut Ctrl+Alt+Q: Terminal close requested.",
                                    );
                                    crate::serial::write_line("");
                                }
                            }
                        }
                        continue;
                    }

                    if (is_t || is_q) && state.shortcut_latched {
                        if !event.pressed {
                            state.shortcut_latched = false;
                        }
                        continue;
                    }

                    pushed |= state.push(ServiceEvent {
                        code: encode_key(event.code),
                        pressed: event.pressed,
                        modifiers: encode_modifiers(modifiers),
                    });
                }
                DecodeOutcome::Unsupported => state.unsupported += 1,
                DecodeOutcome::Incomplete | DecodeOutcome::Ignored => {}
            }
        }

        (pushed, state.owner_pid)
    });

    if pushed && owner_pid != 0 {
        crate::user_sched::notify_keyboard_event(owner_pid);
    }
}

/// Starts the persistent keyboard service after the boot self-test.
///
/// The caller must hold interrupts disabled. The controller is initialized
/// again and the keyboard vector is claimed permanently; the service is not
/// torn down when boot finishes.
pub fn start_service() -> Result<(), &'static str> {
    let _saved_config = initialize_controller()?;

    if let Err(reason) = interrupts::claim_keyboard_vector(keyboard_service_handler) {
        teardown_controller(_saved_config);
        return Err(reason);
    }

    with_service(|state| *state = ServiceState::new());
    KEYBOARD_READY.store(true, Ordering::SeqCst);

    unsafe {
        crate::serial::write_line("[INPUT] Persistent keyboard service started.");
    }

    Ok(())
}

/// True after the persistent keyboard service claimed its IRQ1 route.
pub fn ready() -> bool {
    KEYBOARD_READY.load(Ordering::SeqCst) || USB_KEYBOARD_READY.load(Ordering::SeqCst)
}

static KEYBOARD_READY: AtomicBool = AtomicBool::new(false);
static USB_KEYBOARD_READY: AtomicBool = AtomicBool::new(false);

/// Records that an xHCI USB HID boot keyboard is bound.
pub fn mark_usb_keyboard_ready(ready: bool) {
    USB_KEYBOARD_READY.store(ready, Ordering::SeqCst);
}

/// Converts a HID boot keyboard modifier bitmap into ABI modifier bits.
fn usb_modifier_bits(modifiers: u8) -> u8 {
    let mut bits = 0u8;
    if modifiers & 0x22 != 0 {
        bits |= nova_syscall::MODIFIER_SHIFT;
    }
    if modifiers & 0x11 != 0 {
        bits |= nova_syscall::MODIFIER_CTRL;
    }
    if modifiers & 0x44 != 0 {
        bits |= nova_syscall::MODIFIER_ALT;
    }
    bits
}

/// Logs one decoded USB HID key event for QEMU/runtime verification.
fn log_usb_key_event(event: KeyEvent, modifiers: u8, pushed: bool) {
    let code = encode_key(event.code);
    unsafe {
        crate::serial::write_string("[INPUT] USB key event code=");
        crate::write_number(u64::from(code));
        crate::serial::write_string(" pressed=");
        crate::write_number(u64::from(event.pressed));
        crate::serial::write_string(" modifiers=");
        crate::write_number(u64::from(modifiers));
        crate::serial::write_string(" queued=");
        crate::write_number(u64::from(pushed));
        crate::serial::write_line("");
    }
}

/// Queues one decoded USB HID key event for the current input owner.
///
/// System shortcuts are handled identically to the PS/2 path. This function
/// is called only from the bounded xHCI polling path in kernel hardware code.
pub fn queue_usb_key_event(event: KeyEvent, modifier_bits: u8) -> bool {
    let modifiers = usb_modifier_bits(modifier_bits);
    let chord =
        modifiers & nova_syscall::MODIFIER_CTRL != 0 && modifiers & nova_syscall::MODIFIER_ALT != 0;
    let is_t = event.code == KeyCode::T;
    let is_q = event.code == KeyCode::Q;
    let (pushed, owner_pid) = without_interrupts(|| {
        with_service(|state| {
            let mut pushed = false;
            if (is_t || is_q) && event.pressed && chord {
                if !state.shortcut_latched {
                    state.shortcut_latched = true;
                    state.shortcut_count = state.shortcut_count.saturating_add(1);
                    if is_t {
                        pushed |= state.push(ServiceEvent {
                            code: abi_key::SHORTCUT_FOCUS_TERMINAL,
                            pressed: true,
                            modifiers,
                        });
                        unsafe {
                            crate::serial::write_line(
                                "[INPUT] USB shortcut Ctrl+Alt+T: Terminal focus requested (single instance).",
                            );
                        }
                    } else {
                        pushed |= state.push(ServiceEvent {
                            code: abi_key::SHORTCUT_CLOSE_TERMINAL,
                            pressed: true,
                            modifiers,
                        });
                        unsafe {
                            crate::serial::write_line(
                                "[INPUT] USB shortcut Ctrl+Alt+Q: Terminal close requested.",
                            );
                        }
                    }
                }
                return (pushed, state.owner_pid);
            }
            if (is_t || is_q) && state.shortcut_latched {
                if !event.pressed {
                    state.shortcut_latched = false;
                }
                return (false, state.owner_pid);
            }
            if state.ignore_hardware_events {
                return (false, state.owner_pid);
            }
            pushed = state.push(ServiceEvent {
                code: encode_key(event.code),
                pressed: event.pressed,
                modifiers,
            });
            (pushed, state.owner_pid)
        })
    });
    if pushed {
        log_usb_key_event(event, modifiers, true);
    }
    if pushed && owner_pid != 0 {
        crate::user_sched::notify_keyboard_event(owner_pid);
    }
    pushed
}

/// Grants the single keyboard event queue to one kernel-selected process.
///
/// Called only by the controlled Terminal launch path. A second process cannot
/// take ownership from a live owner, and no syscall can change the owner.
pub fn set_input_owner(pid: u64) -> Result<(), &'static str> {
    set_input_owner_with_filter(pid, false)
}

/// Grants a boot self-test process only synthetic keyboard events.
///
/// Physical key events are decoded and counted but not queued, so an
/// asynchronous key release from an earlier injected test cannot satisfy or
/// disturb a synthetic scheduler self-test.
pub fn set_synthetic_test_input_owner(pid: u64) -> Result<(), &'static str> {
    set_input_owner_with_filter(pid, true)
}

fn set_input_owner_with_filter(pid: u64, ignore_hardware_events: bool) -> Result<(), &'static str> {
    if pid == 0 {
        return Err("the keyboard owner PID is zero");
    }

    // Drain completed USB reports before the new owner is installed so input
    // that arrived while unowned (or for the previous focus) cannot leak into
    // the new focus. The queue is cleared immediately afterwards.
    crate::hardware::poll_usb_input();

    let result = without_interrupts(|| {
        with_service(|state| {
            if state.owner_pid == pid {
                state.ignore_hardware_events = ignore_hardware_events;
                return Ok(());
            }

            if state.owner_pid != 0 {
                return Err("the keyboard queue already has an owner");
            }

            // Events queued while unowned must not cross the focus boundary
            // into the new session.
            state.clear_queue();
            state.owner_pid = pid;
            state.ignore_hardware_events = ignore_hardware_events;
            Ok(())
        })
    });

    if result.is_ok() {
        unsafe {
            crate::serial::write_string("[INPUT] Keyboard input owner set to PID ");
            crate::write_number(pid);
            crate::serial::write_line(".");
        }
    }

    result
}

/// Returns the PID that owns the keyboard event queue, or zero.
pub fn input_owner() -> u64 {
    without_interrupts(|| with_service(|state| state.owner_pid))
}

/// Releases keyboard ownership when the owning process exits or faults.
///
/// Returns true when no owner remains after the call. Releasing an unowned
/// queue or another PID's queue leaves the owner unchanged.
pub fn release_input_owner(pid: u64) -> bool {
    if pid == 0 {
        return input_owner() == 0;
    }

    let (released, changed) = without_interrupts(|| {
        with_service(|state| {
            if state.owner_pid == pid {
                state.owner_pid = 0;
                state.clear_queue();
                state.ignore_hardware_events = false;
                (true, true)
            } else {
                (state.owner_pid == 0, false)
            }
        })
    });

    if changed {
        unsafe {
            crate::serial::write_string("[INPUT] Keyboard input ownership released for PID ");
            crate::write_number(pid);
            crate::serial::write_line(".");
        }
    }

    released
}

/// Removes the oldest queued service event for the owning process.
pub fn pop_service_event_for(pid: u64) -> Option<ServiceEvent> {
    // Drain any completed USB HID reports before checking the shared queue.
    crate::hardware::poll_usb_input();
    without_interrupts(|| {
        with_service(|state| {
            if state.owner_pid == 0 || state.owner_pid != pid {
                return None;
            }

            state.pop()
        })
    })
}

/// Returns the oldest queued event for the owner without removing it.
pub fn peek_service_event_for(pid: u64) -> Option<ServiceEvent> {
    without_interrupts(|| {
        with_service(|state| {
            if state.owner_pid == 0 || state.owner_pid != pid || state.len == 0 {
                return None;
            }

            Some(state.queue[state.head])
        })
    })
}

/// Queues one synthetic event for the current owner during a boot self-test.
///
/// Used only by the kernel scheduler test to exercise the immediate
/// `SYS_KEY_READ` path deterministically. It does not wake a task; the test
/// calls it before the reader blocks.
pub fn queue_test_event_for(pid: u64, event: ServiceEvent) -> bool {
    without_interrupts(|| {
        with_service(|state| {
            if state.owner_pid == 0 || state.owner_pid != pid {
                return false;
            }

            state.push(event)
        })
    })
}
