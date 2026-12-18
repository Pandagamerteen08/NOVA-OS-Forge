//! USB HID boot-protocol keyboard and mouse report decoding.
//!
//! The xHCI driver configures HID boot devices with `SET_PROTOCOL(0)` and
//! delivers fixed interrupt-IN reports to this module. Nothing here touches
//! ports, MMIO or DMA; every input is an untrusted byte slice and all state is
//! bounded and `Copy`.
//!
//! # Boot keyboard report
//!
//! Eight bytes: modifier bitmap, one reserved byte that must be zero, and six
//! HID usage identifiers. Usage `0x01` is ErrorRollOver and clears all held
//! state. Duplicate non-zero usages and non-zero reserved bytes are rejected
//! without changing the currently held keys.
//!
//! # Boot mouse report
//!
//! Three bytes (buttons, signed X, signed Y) or four bytes when the device is
//! configured for wheel reporting. Button bits 3..=7 must be zero in boot
//! protocol. HID Y positive is down, matching [`PointerEvent`].

use crate::{KeyCode, KeyEvent, PointerEvent};

/// Required size of one boot keyboard report.
pub const BOOT_KEYBOARD_REPORT_BYTES: usize = 8;
/// Standard boot mouse report length without wheel.
pub const BOOT_MOUSE_REPORT_BYTES: usize = 3;
/// Optional boot mouse report length with a signed wheel byte.
pub const BOOT_MOUSE_WHEEL_REPORT_BYTES: usize = 4;
/// Maximum events emitted by one keyboard report (six releases, six presses,
/// and up to eight modifier transitions). Rollover is reported separately.
pub const MAX_KEYBOARD_REPORT_EVENTS: usize = 20;

/// HID ErrorRollOver usage identifier.
pub const HID_USAGE_ERROR_ROLLOVER: u8 = 0x01;

/// Left Control modifier bit.
pub const LEFT_CONTROL: u8 = 1 << 0;
/// Left Shift modifier bit.
pub const LEFT_SHIFT: u8 = 1 << 1;
/// Left Alt modifier bit.
pub const LEFT_ALT: u8 = 1 << 2;
/// Left GUI modifier bit.
pub const LEFT_GUI: u8 = 1 << 3;
/// Right Control modifier bit.
pub const RIGHT_CONTROL: u8 = 1 << 4;
/// Right Shift modifier bit.
pub const RIGHT_SHIFT: u8 = 1 << 5;
/// Right Alt modifier bit.
pub const RIGHT_ALT: u8 = 1 << 6;
/// Right GUI modifier bit.
pub const RIGHT_GUI: u8 = 1 << 7;
const MOUSE_BUTTON_MASK: u8 = 0x07;

/// Error returned for a malformed or unusual HID boot report.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HidError {
    /// The report length does not match the boot protocol format.
    InvalidLength,
    /// A reserved field carried a non-zero value.
    ReservedBits,
    /// A usage appears more than once in one keyboard report.
    DuplicateUsage,
    /// The keyboard reported ErrorRollOver; all held state was cleared.
    RollOver,
    /// The caller's event slice could not hold every change.
    BufferTooSmall,
}

impl HidError {
    /// Returns a short diagnostic message.
    pub const fn description(self) -> &'static str {
        match self {
            Self::InvalidLength => "the HID boot report has an invalid length",
            Self::ReservedBits => "the HID boot report set reserved bits",
            Self::DuplicateUsage => "the HID keyboard report repeats a usage",
            Self::RollOver => "the HID keyboard reported ErrorRollOver",
            Self::BufferTooSmall => "the HID event buffer is too small",
        }
    }
}

/// Stateful USB HID boot keyboard decoder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UsbKeyboardDecoder {
    modifiers: u8,
    keys: [u8; 6],
    connected: bool,
    reports: u64,
    invalid_reports: u64,
    rollovers: u64,
}

impl UsbKeyboardDecoder {
    /// Creates a disconnected decoder with no held keys.
    pub const fn new() -> Self {
        Self {
            modifiers: 0,
            keys: [0; 6],
            connected: false,
            reports: 0,
            invalid_reports: 0,
            rollovers: 0,
        }
    }

    /// Marks the device as connected and clears any held state.
    ///
    /// Connecting a fresh device never synthesises releases for keys that were
    /// not held by this decoder instance.
    pub fn connect(&mut self) {
        self.modifiers = 0;
        self.keys = [0; 6];
        self.connected = true;
    }

    /// Returns whether a device is currently connected.
    pub const fn is_connected(&self) -> bool {
        self.connected
    }

    /// Returns the last accepted modifier bitmap.
    pub const fn modifiers(&self) -> u8 {
        self.modifiers
    }

    /// Returns the six last accepted key usages.
    pub const fn keys(&self) -> [u8; 6] {
        self.keys
    }

    /// Number of valid reports decoded.
    pub const fn reports(&self) -> u64 {
        self.reports
    }

    /// Number of malformed reports rejected without state changes.
    pub const fn invalid_reports(&self) -> u64 {
        self.invalid_reports
    }

    /// Number of ErrorRollOver reports observed.
    pub const fn rollovers(&self) -> u64 {
        self.rollovers
    }

    /// Returns the number of keys and modifiers currently held.
    pub fn held_count(&self) -> usize {
        self.modifiers.count_ones() as usize + self.keys.iter().filter(|usage| **usage != 0).count()
    }

    /// Disconnects the device and returns releases for every held input.
    ///
    /// The caller supplies an event buffer of at least
    /// [`MAX_KEYBOARD_REPORT_EVENTS`] entries. The internal state is cleared
    /// even if the caller's buffer is too small to receive every release.
    pub fn disconnect(&mut self, events: &mut [KeyEvent]) -> usize {
        let mut decoded = [KeyEvent {
            code: KeyCode::Other(0),
            pressed: false,
        }; MAX_KEYBOARD_REPORT_EVENTS];
        let mut count = 0usize;

        if self.connected {
            for bit in 0..8u8 {
                if self.modifiers & (1 << bit) != 0 {
                    decoded[count] = KeyEvent {
                        code: modifier_key(bit),
                        pressed: false,
                    };
                    count += 1;
                }
            }
            for usage in self.keys {
                if usage != 0 {
                    decoded[count] = KeyEvent {
                        code: usage_to_key(usage),
                        pressed: false,
                    };
                    count += 1;
                }
            }
        }

        self.modifiers = 0;
        self.keys = [0; 6];
        self.connected = false;

        let copied = count.min(events.len());
        events[..copied].copy_from_slice(&decoded[..copied]);
        count
    }

    /// Resets held state without emitting events and clears the connection.
    pub fn reset(&mut self) {
        self.modifiers = 0;
        self.keys = [0; 6];
        self.connected = false;
    }

    /// Decodes one eight-byte boot keyboard report.
    ///
    /// On success the number of key events written to `events` is returned.
    /// Modifier releases and presses are emitted first, then key releases and
    /// finally key presses. Malformed reports return an error and leave the
    /// previous state untouched. A rollover report returns
    /// [`HidError::RollOver`] after clearing all held state.
    pub fn decode(&mut self, report: &[u8], events: &mut [KeyEvent]) -> Result<usize, HidError> {
        if report.len() != BOOT_KEYBOARD_REPORT_BYTES {
            self.invalid_reports = self.invalid_reports.saturating_add(1);
            return Err(HidError::InvalidLength);
        }
        if report[1] != 0 {
            self.invalid_reports = self.invalid_reports.saturating_add(1);
            return Err(HidError::ReservedBits);
        }

        let modifiers = report[0];
        let mut next_keys = [0u8; 6];
        let mut rollover = false;
        for (index, usage) in report[2..8].iter().copied().enumerate() {
            if usage == HID_USAGE_ERROR_ROLLOVER {
                rollover = true;
                break;
            }
            if usage != 0 {
                for previous in &next_keys[..index] {
                    if *previous == usage {
                        self.invalid_reports = self.invalid_reports.saturating_add(1);
                        return Err(HidError::DuplicateUsage);
                    }
                }
            }
            next_keys[index] = usage;
        }

        if rollover {
            self.modifiers = 0;
            self.keys = [0; 6];
            self.connected = true;
            self.rollovers = self.rollovers.saturating_add(1);
            return Err(HidError::RollOver);
        }

        let mut decoded = [KeyEvent {
            code: KeyCode::Other(0),
            pressed: false,
        }; MAX_KEYBOARD_REPORT_EVENTS];
        let mut count = 0usize;
        let changed = self.modifiers ^ modifiers;
        for bit in 0..8u8 {
            if changed & (1 << bit) != 0 {
                decoded[count] = KeyEvent {
                    code: modifier_key(bit),
                    pressed: modifiers & (1 << bit) != 0,
                };
                count += 1;
            }
        }
        for old in self.keys {
            if old != 0 && !next_keys.contains(&old) {
                decoded[count] = KeyEvent {
                    code: usage_to_key(old),
                    pressed: false,
                };
                count += 1;
            }
        }
        for new in next_keys {
            if new != 0 && !self.keys.contains(&new) {
                decoded[count] = KeyEvent {
                    code: usage_to_key(new),
                    pressed: true,
                };
                count += 1;
            }
        }

        if events.len() < count {
            self.invalid_reports = self.invalid_reports.saturating_add(1);
            return Err(HidError::BufferTooSmall);
        }

        events[..count].copy_from_slice(&decoded[..count]);
        self.modifiers = modifiers;
        self.keys = next_keys;
        self.connected = true;
        self.reports = self.reports.saturating_add(1);
        Ok(count)
    }
}

impl Default for UsbKeyboardDecoder {
    fn default() -> Self {
        Self::new()
    }
}

/// Stateful USB HID boot mouse decoder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UsbMouseDecoder {
    buttons: u8,
    wheel_enabled: bool,
    connected: bool,
    reports: u64,
    invalid_reports: u64,
}

impl UsbMouseDecoder {
    /// Creates a disconnected three-button, no-wheel decoder.
    pub const fn new() -> Self {
        Self {
            buttons: 0,
            wheel_enabled: false,
            connected: false,
            reports: 0,
            invalid_reports: 0,
        }
    }

    /// Creates a decoder that accepts four-byte reports with a wheel byte.
    pub const fn with_wheel(enabled: bool) -> Self {
        let mut decoder = Self::new();
        decoder.wheel_enabled = enabled;
        decoder
    }

    /// Enables or disables four-byte wheel reports.
    ///
    /// Held buttons are retained, but the caller is expected to issue a new
    /// report after changing the report format.
    pub fn set_wheel(&mut self, enabled: bool) {
        self.wheel_enabled = enabled;
    }

    /// Marks the device as connected with no buttons held.
    pub fn connect(&mut self) {
        self.buttons = 0;
        self.connected = true;
    }

    /// Returns whether the device is connected.
    pub const fn is_connected(&self) -> bool {
        self.connected
    }

    /// Returns the current button bitmap.
    pub const fn buttons(&self) -> u8 {
        self.buttons
    }

    /// Number of valid reports decoded.
    pub const fn reports(&self) -> u64 {
        self.reports
    }

    /// Number of malformed reports rejected.
    pub const fn invalid_reports(&self) -> u64 {
        self.invalid_reports
    }

    /// Disconnects the device and returns a release event when buttons were
    /// held.
    pub fn disconnect(&mut self) -> Option<PointerEvent> {
        let event = if self.buttons != 0 {
            Some(PointerEvent {
                dx: 0,
                dy: 0,
                buttons: 0,
                wheel: 0,
            })
        } else {
            None
        };
        self.buttons = 0;
        self.connected = false;
        event
    }

    /// Clears held state and connection without emitting an event.
    pub fn reset(&mut self) {
        self.buttons = 0;
        self.connected = false;
    }

    /// Decodes one boot mouse report.
    ///
    /// Three-byte reports are always accepted. Four-byte reports are accepted
    /// only when wheel mode is enabled. Malformed reports leave prior button
    /// state unchanged.
    pub fn decode(&mut self, report: &[u8]) -> Result<PointerEvent, HidError> {
        let valid_length = if self.wheel_enabled {
            report.len() == BOOT_MOUSE_WHEEL_REPORT_BYTES
        } else {
            report.len() == BOOT_MOUSE_REPORT_BYTES
        };
        if !valid_length {
            self.invalid_reports = self.invalid_reports.saturating_add(1);
            return Err(HidError::InvalidLength);
        }
        if report[0] & !MOUSE_BUTTON_MASK != 0 {
            self.invalid_reports = self.invalid_reports.saturating_add(1);
            return Err(HidError::ReservedBits);
        }

        let buttons = report[0] & MOUSE_BUTTON_MASK;
        let dx = i16::from(report[1] as i8);
        let dy = i16::from(report[2] as i8);
        let wheel = if self.wheel_enabled {
            report[3] as i8
        } else {
            0
        };

        self.buttons = buttons;
        self.connected = true;
        self.reports = self.reports.saturating_add(1);

        Ok(PointerEvent {
            dx,
            dy,
            buttons,
            wheel,
        })
    }
}

impl Default for UsbMouseDecoder {
    fn default() -> Self {
        Self::new()
    }
}

/// Maps one keyboard modifier bitmap bit to a physical key.
fn modifier_key(bit: u8) -> KeyCode {
    match bit {
        0 => KeyCode::ControlLeft,
        1 => KeyCode::ShiftLeft,
        2 => KeyCode::AltLeft,
        3 => KeyCode::Other(0xE3),
        4 => KeyCode::ControlRight,
        5 => KeyCode::ShiftRight,
        6 => KeyCode::AltRight,
        7 => KeyCode::Other(0xE7),
        _ => KeyCode::Other(0xE0),
    }
}

/// Maps one HID keyboard usage identifier to a physical key.
pub fn usage_to_key(usage: u8) -> KeyCode {
    match usage {
        0x04 => KeyCode::A,
        0x05 => KeyCode::B,
        0x06 => KeyCode::C,
        0x07 => KeyCode::D,
        0x08 => KeyCode::E,
        0x09 => KeyCode::F,
        0x0A => KeyCode::G,
        0x0B => KeyCode::H,
        0x0C => KeyCode::I,
        0x0D => KeyCode::J,
        0x0E => KeyCode::K,
        0x0F => KeyCode::L,
        0x10 => KeyCode::M,
        0x11 => KeyCode::N,
        0x12 => KeyCode::O,
        0x13 => KeyCode::P,
        0x14 => KeyCode::Q,
        0x15 => KeyCode::R,
        0x16 => KeyCode::S,
        0x17 => KeyCode::T,
        0x18 => KeyCode::U,
        0x19 => KeyCode::V,
        0x1A => KeyCode::W,
        0x1B => KeyCode::X,
        0x1C => KeyCode::Y,
        0x1D => KeyCode::Z,
        0x1E => KeyCode::Digit1,
        0x1F => KeyCode::Digit2,
        0x20 => KeyCode::Digit3,
        0x21 => KeyCode::Digit4,
        0x22 => KeyCode::Digit5,
        0x23 => KeyCode::Digit6,
        0x24 => KeyCode::Digit7,
        0x25 => KeyCode::Digit8,
        0x26 => KeyCode::Digit9,
        0x27 => KeyCode::Digit0,
        0x28 => KeyCode::Enter,
        0x29 => KeyCode::Escape,
        0x2A => KeyCode::Backspace,
        0x2B => KeyCode::Tab,
        0x2C => KeyCode::Space,
        0x2D => KeyCode::Minus,
        0x2E => KeyCode::Equal,
        0x2F => KeyCode::LeftBracket,
        0x30 => KeyCode::RightBracket,
        0x31 => KeyCode::Backslash,
        0x33 => KeyCode::Semicolon,
        0x34 => KeyCode::Apostrophe,
        0x35 => KeyCode::Grave,
        0x36 => KeyCode::Comma,
        0x37 => KeyCode::Period,
        0x38 => KeyCode::Slash,
        0x39 => KeyCode::CapsLock,
        0x3A => KeyCode::F1,
        0x3B => KeyCode::F2,
        0x3C => KeyCode::F3,
        0x3D => KeyCode::F4,
        0x3E => KeyCode::F5,
        0x3F => KeyCode::F6,
        0x40 => KeyCode::F7,
        0x41 => KeyCode::F8,
        0x42 => KeyCode::F9,
        0x43 => KeyCode::F10,
        0x44 => KeyCode::F11,
        0x45 => KeyCode::F12,
        0x4C => KeyCode::Delete,
        0x4A => KeyCode::Home,
        0x4D => KeyCode::End,
        0x4F => KeyCode::ArrowRight,
        0x50 => KeyCode::ArrowLeft,
        0x51 => KeyCode::ArrowDown,
        0x52 => KeyCode::ArrowUp,
        _ => KeyCode::Other(usage),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_events() -> [KeyEvent; MAX_KEYBOARD_REPORT_EVENTS] {
        [KeyEvent {
            code: KeyCode::Other(0),
            pressed: false,
        }; MAX_KEYBOARD_REPORT_EVENTS]
    }

    fn keyboard_report(modifiers: u8, keys: [u8; 6]) -> [u8; 8] {
        [
            modifiers, 0, keys[0], keys[1], keys[2], keys[3], keys[4], keys[5],
        ]
    }

    #[test]
    fn keyboard_emits_press_and_release_with_modifiers() {
        let mut decoder = UsbKeyboardDecoder::new();
        let mut events = empty_events();
        let press = keyboard_report(LEFT_SHIFT, [0x04, 0, 0, 0, 0, 0]);

        let count = decoder.decode(&press, &mut events).expect("valid report");
        assert_eq!(count, 2);
        assert_eq!(
            events[0],
            KeyEvent {
                code: KeyCode::ShiftLeft,
                pressed: true
            }
        );
        assert_eq!(
            events[1],
            KeyEvent {
                code: KeyCode::A,
                pressed: true
            }
        );
        assert_eq!(decoder.held_count(), 2);
        assert_eq!(decoder.reports(), 1);

        let release = keyboard_report(0, [0; 6]);
        let count = decoder.decode(&release, &mut events).expect("valid report");
        assert_eq!(count, 2);
        assert_eq!(
            events[0],
            KeyEvent {
                code: KeyCode::ShiftLeft,
                pressed: false
            }
        );
        assert_eq!(
            events[1],
            KeyEvent {
                code: KeyCode::A,
                pressed: false
            }
        );
        assert_eq!(decoder.held_count(), 0);
    }

    #[test]
    fn keyboard_handles_six_simultaneous_keys_and_ordering() {
        let mut decoder = UsbKeyboardDecoder::new();
        let mut events = empty_events();
        let report = keyboard_report(0, [0x04, 0x05, 0x06, 0x07, 0x08, 0x09]);

        let count = decoder.decode(&report, &mut events).expect("valid report");
        assert_eq!(count, 6);
        assert_eq!(events[0].code, KeyCode::A);
        assert_eq!(events[5].code, KeyCode::F);
        assert!(events.iter().take(6).all(|event| event.pressed));

        // Hold B and E, release A/C/D/F and add Z: four releases, one press.
        let next = keyboard_report(0, [0x05, 0x08, 0x1D, 0, 0, 0]);
        let count = decoder.decode(&next, &mut events).expect("valid report");
        assert_eq!(count, 5);
        assert_eq!(events[0].code, KeyCode::A);
        assert!(!events[0].pressed);
        assert_eq!(events[1].code, KeyCode::C);
        assert_eq!(events[2].code, KeyCode::D);
        assert_eq!(events[3].code, KeyCode::F);
        assert_eq!(events[4].code, KeyCode::Z);
        assert!(events[4].pressed);
    }

    #[test]
    fn keyboard_emits_both_modifier_sides() {
        let mut decoder = UsbKeyboardDecoder::new();
        let mut events = empty_events();
        let report = keyboard_report(LEFT_CONTROL | RIGHT_CONTROL | LEFT_ALT | RIGHT_ALT, [0; 6]);
        let count = decoder.decode(&report, &mut events).expect("valid report");
        assert_eq!(count, 4);
        assert_eq!(decoder.modifiers(), report[0]);
    }

    #[test]
    fn keyboard_rejects_wrong_length_without_state_change() {
        let mut decoder = UsbKeyboardDecoder::new();
        let mut events = empty_events();
        let valid = keyboard_report(0, [0x04, 0, 0, 0, 0, 0]);
        decoder.decode(&valid, &mut events).expect("valid report");

        assert_eq!(
            decoder.decode(&[0; 7], &mut events),
            Err(HidError::InvalidLength)
        );
        assert_eq!(
            decoder.decode(&[0; 9], &mut events),
            Err(HidError::InvalidLength)
        );
        assert_eq!(decoder.keys()[0], 0x04);
        assert_eq!(decoder.invalid_reports(), 2);
    }

    #[test]
    fn keyboard_rejects_reserved_byte_without_state_change() {
        let mut decoder = UsbKeyboardDecoder::new();
        let mut events = empty_events();
        let mut report = keyboard_report(0, [0x04, 0, 0, 0, 0, 0]);
        report[1] = 1;
        assert_eq!(
            decoder.decode(&report, &mut events),
            Err(HidError::ReservedBits)
        );
        assert_eq!(decoder.held_count(), 0);
    }

    #[test]
    fn keyboard_rejects_duplicate_usage() {
        let mut decoder = UsbKeyboardDecoder::new();
        let mut events = empty_events();
        let report = keyboard_report(0, [0x04, 0, 0x04, 0, 0, 0]);
        assert_eq!(
            decoder.decode(&report, &mut events),
            Err(HidError::DuplicateUsage)
        );
        assert_eq!(decoder.held_count(), 0);
    }

    #[test]
    fn keyboard_rollover_clears_held_state() {
        let mut decoder = UsbKeyboardDecoder::new();
        let mut events = empty_events();
        let valid = keyboard_report(LEFT_SHIFT, [0x04, 0x05, 0, 0, 0, 0]);
        decoder.decode(&valid, &mut events).expect("valid report");
        let rollover = keyboard_report(0, [0x01, 0, 0, 0, 0, 0]);
        assert_eq!(
            decoder.decode(&rollover, &mut events),
            Err(HidError::RollOver)
        );
        assert_eq!(decoder.held_count(), 0);
        assert_eq!(decoder.modifiers(), 0);
        assert_eq!(decoder.rollovers(), 1);
    }

    #[test]
    fn keyboard_buffer_too_small_leaves_state_untouched() {
        let mut decoder = UsbKeyboardDecoder::new();
        let report = keyboard_report(0, [0x04, 0x05, 0, 0, 0, 0]);
        let mut events = empty_events();
        assert_eq!(
            decoder.decode(&report, &mut events[..1]),
            Err(HidError::BufferTooSmall)
        );
        assert_eq!(decoder.held_count(), 0);
        assert_eq!(decoder.invalid_reports(), 1);
    }

    #[test]
    fn keyboard_disconnect_releases_held_keys_and_modifiers() {
        let mut decoder = UsbKeyboardDecoder::new();
        let mut events = empty_events();
        let report = keyboard_report(RIGHT_SHIFT, [0x04, 0x05, 0, 0, 0, 0]);
        decoder.decode(&report, &mut events).expect("valid report");

        let count = decoder.disconnect(&mut events);
        assert_eq!(count, 3);
        assert!(!decoder.is_connected());
        assert_eq!(decoder.held_count(), 0);
        assert!(
            events[..3]
                .iter()
                .all(|event| !event.pressed && event.code != KeyCode::Other(0))
        );
    }

    #[test]
    fn keyboard_disconnect_without_keys_emits_nothing() {
        let mut decoder = UsbKeyboardDecoder::new();
        let mut events = empty_events();
        assert_eq!(decoder.disconnect(&mut events), 0);
        decoder.connect();
        assert!(decoder.is_connected());
        assert_eq!(decoder.disconnect(&mut events), 0);
    }

    #[test]
    fn keyboard_maps_common_usages() {
        assert_eq!(usage_to_key(0x04), KeyCode::A);
        assert_eq!(usage_to_key(0x1D), KeyCode::Z);
        assert_eq!(usage_to_key(0x27), KeyCode::Digit0);
        assert_eq!(usage_to_key(0x28), KeyCode::Enter);
        assert_eq!(usage_to_key(0x29), KeyCode::Escape);
        assert_eq!(usage_to_key(0x2B), KeyCode::Tab);
        assert_eq!(usage_to_key(0x2C), KeyCode::Space);
        assert_eq!(usage_to_key(0x39), KeyCode::CapsLock);
        assert_eq!(usage_to_key(0x3A), KeyCode::F1);
        assert_eq!(usage_to_key(0x45), KeyCode::F12);
        assert_eq!(usage_to_key(0x52), KeyCode::ArrowUp);
        assert_eq!(usage_to_key(0xE0), KeyCode::Other(0xE0));
    }

    #[test]
    fn keyboard_all_usage_bytes_never_panic() {
        let mut decoder = UsbKeyboardDecoder::new();
        let mut events = empty_events();
        for usage in 0..=u8::MAX {
            let report = keyboard_report(usage, [usage, 0, 0, 0, 0, 0]);
            let _ = decoder.decode(&report, &mut events);
            let _ = decoder.disconnect(&mut events);
            decoder.connect();
        }
    }

    #[test]
    fn mouse_decodes_three_byte_movement_and_buttons() {
        let mut decoder = UsbMouseDecoder::new();
        let event = decoder
            .decode(&[crate::BUTTON_LEFT | crate::BUTTON_RIGHT, 5, 0xFE])
            .expect("valid report");
        assert_eq!(
            event,
            PointerEvent {
                dx: 5,
                dy: -2,
                buttons: crate::BUTTON_LEFT | crate::BUTTON_RIGHT,
                wheel: 0,
            }
        );
        assert_eq!(decoder.buttons(), 3);
        assert!(decoder.is_connected());
        assert_eq!(decoder.reports(), 1);
    }

    #[test]
    fn mouse_decodes_wheel_including_negative() {
        let mut decoder = UsbMouseDecoder::with_wheel(true);
        let event = decoder
            .decode(&[crate::BUTTON_MIDDLE, 0xFF, 0x01, 0xFD])
            .expect("valid report");
        assert_eq!(event.dx, -1);
        assert_eq!(event.dy, 1);
        assert_eq!(event.buttons, crate::BUTTON_MIDDLE);
        assert_eq!(event.wheel, -3);
    }

    #[test]
    fn mouse_rejects_wheel_report_when_disabled_and_vice_versa() {
        let mut decoder = UsbMouseDecoder::new();
        assert_eq!(decoder.decode(&[0, 1, 2, 3]), Err(HidError::InvalidLength));
        decoder.set_wheel(true);
        assert_eq!(decoder.decode(&[0, 1, 2]), Err(HidError::InvalidLength));
        assert!(decoder.decode(&[0, 1, 2, 3]).is_ok());
    }

    #[test]
    fn mouse_rejects_reserved_button_bits_without_state_change() {
        let mut decoder = UsbMouseDecoder::new();
        decoder.decode(&[1, 1, 1]).expect("valid report");
        assert_eq!(decoder.decode(&[0x08, 2, 2]), Err(HidError::ReservedBits));
        assert_eq!(decoder.buttons(), 1);
        assert_eq!(decoder.invalid_reports(), 1);
    }

    #[test]
    fn mouse_disconnect_releases_buttons() {
        let mut decoder = UsbMouseDecoder::new();
        decoder
            .decode(&[crate::BUTTON_LEFT, 0, 0])
            .expect("valid report");
        let event = decoder.disconnect().expect("release event");
        assert_eq!(event.buttons, 0);
        assert_eq!(decoder.buttons(), 0);
        assert!(!decoder.is_connected());
        assert_eq!(decoder.disconnect(), None);
    }

    #[test]
    fn mouse_short_and_long_reports_are_rejected() {
        let mut decoder = UsbMouseDecoder::with_wheel(true);
        assert_eq!(decoder.decode(&[]), Err(HidError::InvalidLength));
        assert_eq!(decoder.decode(&[0, 0]), Err(HidError::InvalidLength));
        assert_eq!(
            decoder.decode(&[0, 0, 0, 0, 0]),
            Err(HidError::InvalidLength)
        );
    }

    #[test]
    fn mouse_all_report_bytes_do_not_panic() {
        let mut decoder = UsbMouseDecoder::with_wheel(true);
        for byte in 0..=u8::MAX {
            let _ = decoder.decode(&[byte & 7, byte, byte, byte]);
            let _ = decoder.disconnect();
        }
    }

    #[test]
    fn error_descriptions_are_present() {
        for error in [
            HidError::InvalidLength,
            HidError::ReservedBits,
            HidError::DuplicateUsage,
            HidError::RollOver,
            HidError::BufferTooSmall,
        ] {
            assert!(!error.description().is_empty());
        }
    }
}
