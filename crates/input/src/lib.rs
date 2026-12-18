#![no_std]

//! Host-testable keyboard and mouse input core.
//!
//! This crate contains the hardware-independent part of PS/2 input:
//!
//! - a PS/2 scan-code set 1 decoder with modifier tracking;
//! - a PS/2 mouse packet decoder with buttons, movement and wheel support;
//! - fixed-capacity keyboard and pointer event queues.
//!
//! It executes no port I/O and owns no interrupt handler. A kernel driver reads
//! bytes from the controller and passes each byte to
//! [`ScancodeDecoder::decode`] or [`MouseDecoder::decode`]. The decoded events
//! are stored in a [`KeyQueue`] or [`PointerQueue`].
//!
//! The mouse types are re-exported from this crate so kernel and service code
//! can import them from the crate root.
//!
//! The crate is `no_std`, allocation-free and contains no `unsafe` code.
//!
//! # Scan-code policy
//!
//! The decoder accepts PS/2 scan-code set 1 bytes:
//!
//! - A make code has bit 7 clear; a break code has bit 7 set.
//! - `0xE0` introduces an extended key. Arrows, right control, right alt and
//!   keypad Enter are decoded to distinct [`KeyCode`] values. Other extended
//!   keys are preserved as [`KeyCode::ExtendedOther`].
//! - The fixed five-byte Pause sequence after `0xE1` (`1D 45 E1 9D C5`) is
//!   decoded to [`KeyCode::Pause`]. Any other byte in an `0xE1` sequence
//!   returns [`DecodeOutcome::Unsupported`] and resets the decoder.
//! - Unknown base scan codes are preserved as [`KeyCode::Other`].
//! - Scan code `0x00` (and its break form `0x80`) is ignored.
//!
//! The decoder reports physical keys. It performs no keyboard-layout
//! translation, no typematic delay or repeat generation and no scancode-set
//! detection. Modifiers track the left and right keys separately, so releasing
//! one Shift key keeps Shift active while the other is held. Caps Lock toggles
//! on each make code.

pub mod mouse;
pub mod usb_hid;

pub use mouse::{
    BUTTON_LEFT, BUTTON_MIDDLE, BUTTON_RIGHT, MouseDecodeOutcome, MouseDecoder, PointerEvent,
    PointerQueue,
};
pub use usb_hid::{
    BOOT_KEYBOARD_REPORT_BYTES, BOOT_MOUSE_REPORT_BYTES, BOOT_MOUSE_WHEEL_REPORT_BYTES, HidError,
    MAX_KEYBOARD_REPORT_EVENTS, UsbKeyboardDecoder, UsbMouseDecoder,
};

/// Default capacity of a keyboard event queue.
pub const DEFAULT_QUEUE_CAPACITY: usize = 32;

/// A physical key reported by the keyboard decoder.
///
/// The variants identify physical keys, not characters. A consumer that needs
/// characters applies a keyboard layout and the current [`Modifiers`] itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyCode {
    /// Letter A.
    A,
    /// Letter B.
    B,
    /// Letter C.
    C,
    /// Letter D.
    D,
    /// Letter E.
    E,
    /// Letter F.
    F,
    /// Letter G.
    G,
    /// Letter H.
    H,
    /// Letter I.
    I,
    /// Letter J.
    J,
    /// Letter K.
    K,
    /// Letter L.
    L,
    /// Letter M.
    M,
    /// Letter N.
    N,
    /// Letter O.
    O,
    /// Letter P.
    P,
    /// Letter Q.
    Q,
    /// Letter R.
    R,
    /// Letter S.
    S,
    /// Letter T.
    T,
    /// Letter U.
    U,
    /// Letter V.
    V,
    /// Letter W.
    W,
    /// Letter X.
    X,
    /// Letter Y.
    Y,
    /// Letter Z.
    Z,
    /// Digit 0.
    Digit0,
    /// Digit 1.
    Digit1,
    /// Digit 2.
    Digit2,
    /// Digit 3.
    Digit3,
    /// Digit 4.
    Digit4,
    /// Digit 5.
    Digit5,
    /// Digit 6.
    Digit6,
    /// Digit 7.
    Digit7,
    /// Digit 8.
    Digit8,
    /// Digit 9.
    Digit9,
    /// Enter, including extended keypad Enter.
    Enter,
    /// Escape.
    Escape,
    /// Backspace.
    Backspace,
    /// Tab.
    Tab,
    /// Space.
    Space,
    /// Left Shift.
    ShiftLeft,
    /// Right Shift.
    ShiftRight,
    /// Left Control.
    ControlLeft,
    /// Right Control (extended).
    ControlRight,
    /// Left Alt.
    AltLeft,
    /// Right Alt (extended).
    AltRight,
    /// Caps Lock.
    CapsLock,
    /// Up arrow (extended).
    ArrowUp,
    /// Down arrow (extended).
    ArrowDown,
    /// Left arrow (extended).
    ArrowLeft,
    /// Right arrow (extended).
    ArrowRight,
    /// Home (extended).
    Home,
    /// End (extended).
    End,
    /// Delete (extended).
    Delete,
    /// Function key F1.
    F1,
    /// Function key F2.
    F2,
    /// Function key F3.
    F3,
    /// Function key F4.
    F4,
    /// Function key F5.
    F5,
    /// Function key F6.
    F6,
    /// Function key F7.
    F7,
    /// Function key F8.
    F8,
    /// Function key F9.
    F9,
    /// Function key F10.
    F10,
    /// Function key F11.
    F11,
    /// Function key F12.
    F12,
    /// Pause sequence (`E1 1D 45 E1 9D C5`).
    Pause,
    /// Minus / underscore key.
    Minus,
    /// Equals / plus key.
    Equal,
    /// Left bracket / brace key.
    LeftBracket,
    /// Right bracket / brace key.
    RightBracket,
    /// Backslash / pipe key.
    Backslash,
    /// Semicolon / colon key.
    Semicolon,
    /// Apostrophe / double-quote key.
    Apostrophe,
    /// Grave accent / tilde key.
    Grave,
    /// Comma / less-than key.
    Comma,
    /// Period / greater-than key.
    Period,
    /// Slash / question-mark key.
    Slash,
    /// Unknown base scan code, preserved without translation.
    Other(u8),
    /// Unknown extended scan code after an `E0` prefix.
    ExtendedOther(u8),
}

/// One key press or release.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyEvent {
    /// Physical key.
    pub code: KeyCode,
    /// True for a make code (press), false for a break code (release).
    pub pressed: bool,
}

impl KeyEvent {
    /// Returns true when this event is a key press.
    pub const fn is_pressed(self) -> bool {
        self.pressed
    }

    /// Returns true when this event is a key release.
    pub const fn is_released(self) -> bool {
        !self.pressed
    }
}

/// Active keyboard modifier state.
///
/// Shift, Control and Alt are true while at least one of their left or right
/// keys is held. Caps Lock is a toggled state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Modifiers {
    shift: bool,
    ctrl: bool,
    alt: bool,
    caps_lock: bool,
}

impl Modifiers {
    /// Creates the initial modifier state with every modifier inactive.
    pub const fn new() -> Self {
        Self {
            shift: false,
            ctrl: false,
            alt: false,
            caps_lock: false,
        }
    }

    /// Returns true while Shift is held.
    pub const fn shift(self) -> bool {
        self.shift
    }

    /// Returns true while Control is held.
    pub const fn ctrl(self) -> bool {
        self.ctrl
    }

    /// Returns true while Alt is held.
    pub const fn alt(self) -> bool {
        self.alt
    }

    /// Returns true while Caps Lock is toggled on.
    pub const fn caps_lock(self) -> bool {
        self.caps_lock
    }
}

/// Result of decoding one scan-code byte.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DecodeOutcome {
    /// A complete key event was decoded.
    Key(KeyEvent),
    /// A prefix byte was accepted; the sequence is not complete yet.
    Incomplete,
    /// The byte is valid but produces no key event.
    Ignored,
    /// The byte does not match the current prefix sequence. The decoder is
    /// reset and ready for the next scan code.
    Unsupported,
}

impl DecodeOutcome {
    /// Returns the key event when the outcome is [`DecodeOutcome::Key`].
    pub const fn key(self) -> Option<KeyEvent> {
        match self {
            Self::Key(event) => Some(event),
            _ => None,
        }
    }

    /// Returns true when the outcome is [`DecodeOutcome::Incomplete`].
    pub const fn is_incomplete(self) -> bool {
        matches!(self, Self::Incomplete)
    }
}

/// A rejected input operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputError {
    /// The event queue is full. The newest event was dropped and the overflow
    /// counter was incremented.
    QueueFull,
}

impl InputError {
    /// Returns a short diagnostic for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::QueueFull => "the keyboard event queue is full",
        }
    }
}

/// PS/2 scan-code set 1 tail bytes of the Pause sequence after the first
/// `0xE1`.
const PAUSE_TAIL: [u8; 5] = [0x1D, 0x45, 0xE1, 0x9D, 0xC5];

const EMPTY_EVENT: KeyEvent = KeyEvent {
    code: KeyCode::Other(0),
    pressed: false,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DecoderState {
    Normal,
    Extended,
    E1 { stage: u8 },
}

/// Stateful PS/2 scan-code set 1 decoder.
///
/// The decoder holds at most one pending prefix (`0xE0` or a partial `0xE1`
/// sequence). Every input byte either advances that bounded state or resets
/// it, so arbitrary byte streams are accepted without panics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScancodeDecoder {
    state: DecoderState,
    shift_left: bool,
    shift_right: bool,
    ctrl_left: bool,
    ctrl_right: bool,
    alt_left: bool,
    alt_right: bool,
    caps_lock: bool,
}

impl ScancodeDecoder {
    /// Creates a decoder with no pending prefix and inactive modifiers.
    pub const fn new() -> Self {
        Self {
            state: DecoderState::Normal,
            shift_left: false,
            shift_right: false,
            ctrl_left: false,
            ctrl_right: false,
            alt_left: false,
            alt_right: false,
            caps_lock: false,
        }
    }

    /// Returns the current modifier state.
    pub const fn modifiers(&self) -> Modifiers {
        Modifiers {
            shift: self.shift_left || self.shift_right,
            ctrl: self.ctrl_left || self.ctrl_right,
            alt: self.alt_left || self.alt_right,
            caps_lock: self.caps_lock,
        }
    }

    /// Returns true when a prefix byte is waiting for its next byte.
    pub const fn has_pending_prefix(&self) -> bool {
        !matches!(self.state, DecoderState::Normal)
    }

    /// Decodes one scan-code byte.
    ///
    /// A make code returns a pressed event and a break code returns a released
    /// event. Prefix bytes return [`DecodeOutcome::Incomplete`]. A malformed
    /// extended or Pause sequence returns [`DecodeOutcome::Unsupported`] and
    /// clears the pending prefix.
    pub fn decode(&mut self, byte: u8) -> DecodeOutcome {
        match self.state {
            DecoderState::Normal => match byte {
                0xE0 => {
                    self.state = DecoderState::Extended;
                    DecodeOutcome::Incomplete
                }
                0xE1 => {
                    self.state = DecoderState::E1 { stage: 0 };
                    DecodeOutcome::Incomplete
                }
                _ => self.decode_key(byte, false),
            },
            DecoderState::Extended => {
                self.state = DecoderState::Normal;

                if byte == 0xE0 || byte == 0xE1 {
                    return DecodeOutcome::Unsupported;
                }

                self.decode_key(byte, true)
            }
            DecoderState::E1 { stage } => {
                let index = usize::from(stage);

                if index < PAUSE_TAIL.len() && byte == PAUSE_TAIL[index] {
                    if index + 1 == PAUSE_TAIL.len() {
                        self.state = DecoderState::Normal;

                        DecodeOutcome::Key(KeyEvent {
                            code: KeyCode::Pause,
                            pressed: true,
                        })
                    } else {
                        self.state = DecoderState::E1 {
                            stage: stage.saturating_add(1),
                        };

                        DecodeOutcome::Incomplete
                    }
                } else {
                    self.state = DecoderState::Normal;
                    DecodeOutcome::Unsupported
                }
            }
        }
    }

    fn decode_key(&mut self, raw: u8, extended: bool) -> DecodeOutcome {
        let pressed = raw & 0x80 == 0;
        let code = raw & 0x7F;

        if code == 0 {
            return DecodeOutcome::Ignored;
        }

        let key = if extended {
            extended_code(code)
        } else {
            base_code(code)
        };

        self.update_modifiers(key, pressed);

        DecodeOutcome::Key(KeyEvent { code: key, pressed })
    }

    fn update_modifiers(&mut self, key: KeyCode, pressed: bool) {
        match key {
            KeyCode::ShiftLeft => self.shift_left = pressed,
            KeyCode::ShiftRight => self.shift_right = pressed,
            KeyCode::ControlLeft => self.ctrl_left = pressed,
            KeyCode::ControlRight => self.ctrl_right = pressed,
            KeyCode::AltLeft => self.alt_left = pressed,
            KeyCode::AltRight => self.alt_right = pressed,
            KeyCode::CapsLock if pressed => self.caps_lock = !self.caps_lock,
            _ => {}
        }
    }
}

impl Default for ScancodeDecoder {
    fn default() -> Self {
        Self::new()
    }
}

/// Maps one base scan code (bit 7 cleared) to a physical key.
fn base_code(code: u8) -> KeyCode {
    match code {
        0x01 => KeyCode::Escape,
        0x02 => KeyCode::Digit1,
        0x03 => KeyCode::Digit2,
        0x04 => KeyCode::Digit3,
        0x05 => KeyCode::Digit4,
        0x06 => KeyCode::Digit5,
        0x07 => KeyCode::Digit6,
        0x08 => KeyCode::Digit7,
        0x09 => KeyCode::Digit8,
        0x0A => KeyCode::Digit9,
        0x0B => KeyCode::Digit0,
        0x0C => KeyCode::Minus,
        0x0D => KeyCode::Equal,
        0x0E => KeyCode::Backspace,
        0x0F => KeyCode::Tab,
        0x1A => KeyCode::LeftBracket,
        0x1B => KeyCode::RightBracket,
        0x27 => KeyCode::Semicolon,
        0x28 => KeyCode::Apostrophe,
        0x29 => KeyCode::Grave,
        0x2B => KeyCode::Backslash,
        0x33 => KeyCode::Comma,
        0x34 => KeyCode::Period,
        0x35 => KeyCode::Slash,
        0x10 => KeyCode::Q,
        0x11 => KeyCode::W,
        0x12 => KeyCode::E,
        0x13 => KeyCode::R,
        0x14 => KeyCode::T,
        0x15 => KeyCode::Y,
        0x16 => KeyCode::U,
        0x17 => KeyCode::I,
        0x18 => KeyCode::O,
        0x19 => KeyCode::P,
        0x1C => KeyCode::Enter,
        0x1D => KeyCode::ControlLeft,
        0x1E => KeyCode::A,
        0x1F => KeyCode::S,
        0x20 => KeyCode::D,
        0x21 => KeyCode::F,
        0x22 => KeyCode::G,
        0x23 => KeyCode::H,
        0x24 => KeyCode::J,
        0x25 => KeyCode::K,
        0x26 => KeyCode::L,
        0x2A => KeyCode::ShiftLeft,
        0x2C => KeyCode::Z,
        0x2D => KeyCode::X,
        0x2E => KeyCode::C,
        0x2F => KeyCode::V,
        0x30 => KeyCode::B,
        0x31 => KeyCode::N,
        0x32 => KeyCode::M,
        0x36 => KeyCode::ShiftRight,
        0x38 => KeyCode::AltLeft,
        0x39 => KeyCode::Space,
        0x3A => KeyCode::CapsLock,
        0x3B => KeyCode::F1,
        0x3C => KeyCode::F2,
        0x3D => KeyCode::F3,
        0x3E => KeyCode::F4,
        0x3F => KeyCode::F5,
        0x40 => KeyCode::F6,
        0x41 => KeyCode::F7,
        0x42 => KeyCode::F8,
        0x43 => KeyCode::F9,
        0x44 => KeyCode::F10,
        0x57 => KeyCode::F11,
        0x58 => KeyCode::F12,
        _ => KeyCode::Other(code),
    }
}

/// Maps one extended scan code after `0xE0` (bit 7 cleared) to a physical key.
fn extended_code(code: u8) -> KeyCode {
    match code {
        0x1C => KeyCode::Enter,
        0x1D => KeyCode::ControlRight,
        0x38 => KeyCode::AltRight,
        0x48 => KeyCode::ArrowUp,
        0x4B => KeyCode::ArrowLeft,
        0x4D => KeyCode::ArrowRight,
        0x50 => KeyCode::ArrowDown,
        0x47 => KeyCode::Home,
        0x4F => KeyCode::End,
        0x53 => KeyCode::Delete,
        _ => KeyCode::ExtendedOther(code),
    }
}

/// Fixed-capacity FIFO queue of key events.
///
/// The queue drops the newest event when it is full. Existing queued events
/// remain intact and [`KeyQueue::overflow_count`] is incremented. A queue with
/// capacity zero accepts no events and counts every push as an overflow.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyQueue<const N: usize> {
    events: [KeyEvent; N],
    head: usize,
    tail: usize,
    len: usize,
    overflow: u64,
}

/// A keyboard event queue with [`DEFAULT_QUEUE_CAPACITY`] slots.
pub type DefaultKeyQueue = KeyQueue<DEFAULT_QUEUE_CAPACITY>;

impl<const N: usize> KeyQueue<N> {
    /// Creates an empty queue.
    pub const fn new() -> Self {
        Self {
            events: [EMPTY_EVENT; N],
            head: 0,
            tail: 0,
            len: 0,
            overflow: 0,
        }
    }

    /// Returns the queue capacity.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// Returns the number of queued events.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns true when no event is queued.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns true when every slot is occupied.
    pub const fn is_full(&self) -> bool {
        self.len == N
    }

    /// Returns the number of events dropped because the queue was full.
    pub const fn overflow_count(&self) -> u64 {
        self.overflow
    }

    /// Appends one event at the tail.
    ///
    /// Returns `Err(InputError::QueueFull)` and increments the overflow count
    /// when the queue is full. Queued events are not changed in that case.
    pub fn push(&mut self, event: KeyEvent) -> Result<(), InputError> {
        if self.len == N {
            self.overflow = self.overflow.saturating_add(1);
            return Err(InputError::QueueFull);
        }

        self.events[self.tail] = event;
        self.tail = next_index::<N>(self.tail);
        self.len += 1;

        Ok(())
    }

    /// Removes and returns the oldest event.
    pub fn pop(&mut self) -> Option<KeyEvent> {
        if self.len == 0 {
            return None;
        }

        let event = self.events[self.head];
        self.head = next_index::<N>(self.head);
        self.len -= 1;

        Some(event)
    }

    /// Returns the oldest event without removing it.
    pub fn peek(&self) -> Option<KeyEvent> {
        if self.len == 0 {
            None
        } else {
            Some(self.events[self.head])
        }
    }

    /// Removes every queued event.
    ///
    /// The overflow counter is retained as a diagnostic.
    pub fn clear(&mut self) {
        self.head = 0;
        self.tail = 0;
        self.len = 0;
    }
}

impl<const N: usize> Default for KeyQueue<N> {
    fn default() -> Self {
        Self::new()
    }
}

/// Advances one ring-buffer index. The caller never invokes this for `N == 0`
/// with an active element.
fn next_index<const N: usize>(index: usize) -> usize {
    let next = index + 1;

    if next == N { 0 } else { next }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, pressed: bool) -> DecodeOutcome {
        DecodeOutcome::Key(KeyEvent { code, pressed })
    }

    #[test]
    fn letter_make_and_break() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0x1E), key(KeyCode::A, true));
        assert_eq!(decoder.decode(0x9E), key(KeyCode::A, false));
        assert_eq!(decoder.modifiers(), Modifiers::new());
    }

    #[test]
    fn all_letter_keys_are_mapped() {
        let letters = [
            (0x10, KeyCode::Q),
            (0x11, KeyCode::W),
            (0x12, KeyCode::E),
            (0x13, KeyCode::R),
            (0x14, KeyCode::T),
            (0x15, KeyCode::Y),
            (0x16, KeyCode::U),
            (0x17, KeyCode::I),
            (0x18, KeyCode::O),
            (0x19, KeyCode::P),
            (0x1E, KeyCode::A),
            (0x1F, KeyCode::S),
            (0x20, KeyCode::D),
            (0x21, KeyCode::F),
            (0x22, KeyCode::G),
            (0x23, KeyCode::H),
            (0x24, KeyCode::J),
            (0x25, KeyCode::K),
            (0x26, KeyCode::L),
            (0x2C, KeyCode::Z),
            (0x2D, KeyCode::X),
            (0x2E, KeyCode::C),
            (0x2F, KeyCode::V),
            (0x30, KeyCode::B),
            (0x31, KeyCode::N),
            (0x32, KeyCode::M),
        ];

        let mut decoder = ScancodeDecoder::new();

        for (raw, expected) in letters {
            assert_eq!(decoder.decode(raw), key(expected, true));
            assert_eq!(decoder.decode(raw | 0x80), key(expected, false));
        }
    }

    #[test]
    fn digit_keys_are_mapped() {
        let digits = [
            (0x0B, KeyCode::Digit0),
            (0x02, KeyCode::Digit1),
            (0x03, KeyCode::Digit2),
            (0x04, KeyCode::Digit3),
            (0x05, KeyCode::Digit4),
            (0x06, KeyCode::Digit5),
            (0x07, KeyCode::Digit6),
            (0x08, KeyCode::Digit7),
            (0x09, KeyCode::Digit8),
            (0x0A, KeyCode::Digit9),
        ];

        let mut decoder = ScancodeDecoder::new();

        for (raw, expected) in digits {
            assert_eq!(decoder.decode(raw), key(expected, true));
            assert_eq!(decoder.decode(raw | 0x80), key(expected, false));
        }
    }

    #[test]
    fn control_keys_are_mapped() {
        let keys = [
            (0x01, KeyCode::Escape),
            (0x0E, KeyCode::Backspace),
            (0x0F, KeyCode::Tab),
            (0x1C, KeyCode::Enter),
            (0x39, KeyCode::Space),
        ];

        let mut decoder = ScancodeDecoder::new();

        for (raw, expected) in keys {
            assert_eq!(decoder.decode(raw), key(expected, true));
            assert_eq!(decoder.decode(raw | 0x80), key(expected, false));
        }
    }

    #[test]
    fn punctuation_keys_are_mapped() {
        let keys = [
            (0x0C, KeyCode::Minus),
            (0x0D, KeyCode::Equal),
            (0x1A, KeyCode::LeftBracket),
            (0x1B, KeyCode::RightBracket),
            (0x27, KeyCode::Semicolon),
            (0x28, KeyCode::Apostrophe),
            (0x29, KeyCode::Grave),
            (0x2B, KeyCode::Backslash),
            (0x33, KeyCode::Comma),
            (0x34, KeyCode::Period),
            (0x35, KeyCode::Slash),
        ];

        let mut decoder = ScancodeDecoder::new();

        for (raw, expected) in keys {
            assert_eq!(decoder.decode(raw), key(expected, true));
            assert_eq!(decoder.decode(raw | 0x80), key(expected, false));
        }
    }

    #[test]
    fn function_keys_are_mapped() {
        let keys = [
            (0x3B, KeyCode::F1),
            (0x3C, KeyCode::F2),
            (0x3D, KeyCode::F3),
            (0x3E, KeyCode::F4),
            (0x3F, KeyCode::F5),
            (0x40, KeyCode::F6),
            (0x41, KeyCode::F7),
            (0x42, KeyCode::F8),
            (0x43, KeyCode::F9),
            (0x44, KeyCode::F10),
            (0x57, KeyCode::F11),
            (0x58, KeyCode::F12),
        ];

        let mut decoder = ScancodeDecoder::new();

        for (raw, expected) in keys {
            assert_eq!(decoder.decode(raw), key(expected, true));
            assert_eq!(decoder.decode(raw | 0x80), key(expected, false));
        }
    }

    #[test]
    fn left_shift_tracks_press_and_release() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0x2A), key(KeyCode::ShiftLeft, true));
        assert!(decoder.modifiers().shift());
        assert!(!decoder.modifiers().ctrl());

        assert_eq!(decoder.decode(0xAA), key(KeyCode::ShiftLeft, false));
        assert!(!decoder.modifiers().shift());
    }

    #[test]
    fn both_shift_keys_are_tracked_independently() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0x2A), key(KeyCode::ShiftLeft, true));
        assert_eq!(decoder.decode(0x36), key(KeyCode::ShiftRight, true));
        assert!(decoder.modifiers().shift());

        assert_eq!(decoder.decode(0xAA), key(KeyCode::ShiftLeft, false));
        assert!(decoder.modifiers().shift());

        assert_eq!(decoder.decode(0xB6), key(KeyCode::ShiftRight, false));
        assert!(!decoder.modifiers().shift());
    }

    #[test]
    fn caps_lock_toggles_on_make_only() {
        let mut decoder = ScancodeDecoder::new();

        assert!(!decoder.modifiers().caps_lock());
        assert_eq!(decoder.decode(0x3A), key(KeyCode::CapsLock, true));
        assert!(decoder.modifiers().caps_lock());

        assert_eq!(decoder.decode(0xBA), key(KeyCode::CapsLock, false));
        assert!(decoder.modifiers().caps_lock());

        assert_eq!(decoder.decode(0x3A), key(KeyCode::CapsLock, true));
        assert!(!decoder.modifiers().caps_lock());
    }

    #[test]
    fn left_control_and_alt_are_tracked() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0x1D), key(KeyCode::ControlLeft, true));
        assert_eq!(decoder.decode(0x38), key(KeyCode::AltLeft, true));
        assert!(decoder.modifiers().ctrl());
        assert!(decoder.modifiers().alt());

        assert_eq!(decoder.decode(0x9D), key(KeyCode::ControlLeft, false));
        assert_eq!(decoder.decode(0xB8), key(KeyCode::AltLeft, false));
        assert!(!decoder.modifiers().ctrl());
        assert!(!decoder.modifiers().alt());
    }

    #[test]
    fn extended_right_control_and_alt_are_decoded() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0x1D), key(KeyCode::ControlRight, true));
        assert!(decoder.modifiers().ctrl());

        assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0x9D), key(KeyCode::ControlRight, false));
        assert!(!decoder.modifiers().ctrl());

        assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0x38), key(KeyCode::AltRight, true));
        assert!(decoder.modifiers().alt());

        assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0xB8), key(KeyCode::AltRight, false));
        assert!(!decoder.modifiers().alt());
    }

    #[test]
    fn arrow_keys_use_the_extended_prefix() {
        let keys = [
            (0x48, KeyCode::ArrowUp),
            (0x50, KeyCode::ArrowDown),
            (0x4B, KeyCode::ArrowLeft),
            (0x4D, KeyCode::ArrowRight),
            (0x47, KeyCode::Home),
            (0x4F, KeyCode::End),
            (0x53, KeyCode::Delete),
        ];

        let mut decoder = ScancodeDecoder::new();

        for (code, expected) in keys {
            assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
            assert_eq!(decoder.decode(code), key(expected, true));
            assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
            assert_eq!(decoder.decode(code | 0x80), key(expected, false));
        }
    }

    #[test]
    fn extended_keypad_enter_maps_to_enter() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0x1C), key(KeyCode::Enter, true));
        assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0x9C), key(KeyCode::Enter, false));
    }

    #[test]
    fn unknown_base_scancodes_are_preserved() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0x37), key(KeyCode::Other(0x37), true));
        assert_eq!(decoder.decode(0xB7), key(KeyCode::Other(0x37), false));
    }

    #[test]
    fn unknown_extended_scancodes_keep_the_extended_flag() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
        assert_eq!(
            decoder.decode(0x5B),
            key(KeyCode::ExtendedOther(0x5B), true)
        );
        assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
        assert_eq!(
            decoder.decode(0xDB),
            key(KeyCode::ExtendedOther(0x5B), false)
        );
    }

    #[test]
    fn zero_scan_code_is_ignored() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0x00), DecodeOutcome::Ignored);
        assert_eq!(decoder.decode(0x80), DecodeOutcome::Ignored);
        assert!(!decoder.has_pending_prefix());
        assert_eq!(decoder.modifiers(), Modifiers::new());
    }

    #[test]
    fn extended_prefix_keeps_pending_until_the_next_byte() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
        assert!(decoder.has_pending_prefix());

        assert_eq!(decoder.decode(0x48), key(KeyCode::ArrowUp, true));
        assert!(!decoder.has_pending_prefix());
    }

    #[test]
    fn repeated_extended_prefix_is_rejected_and_resets() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0xE0), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0xE0), DecodeOutcome::Unsupported);
        assert!(!decoder.has_pending_prefix());

        // The decoder is usable again on the following byte.
        assert_eq!(decoder.decode(0x1E), key(KeyCode::A, true));
    }

    #[test]
    fn pause_sequence_decodes_to_pause() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0xE1), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0x1D), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0x45), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0xE1), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0x9D), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0xC5), key(KeyCode::Pause, true));
        assert!(!decoder.has_pending_prefix());
    }

    #[test]
    fn malformed_pause_sequence_resets_the_decoder() {
        let mut decoder = ScancodeDecoder::new();

        assert_eq!(decoder.decode(0xE1), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0x1D), DecodeOutcome::Incomplete);
        assert_eq!(decoder.decode(0x00), DecodeOutcome::Unsupported);
        assert!(!decoder.has_pending_prefix());

        assert_eq!(decoder.decode(0x1E), key(KeyCode::A, true));
    }

    #[test]
    fn arbitrary_byte_stream_never_panics() {
        let mut decoder = ScancodeDecoder::new();

        for byte in 0..=u8::MAX {
            for _ in 0..4 {
                let outcome = decoder.decode(byte);
                let modifiers = decoder.modifiers();
                let _ = (outcome, modifiers);
            }
        }

        // Modifier flags stay consistent with the public getters.
        let modifiers = decoder.modifiers();
        assert_eq!(modifiers.shift(), modifiers.shift());
        assert_eq!(modifiers.ctrl(), modifiers.ctrl());
        assert_eq!(modifiers.alt(), modifiers.alt());
    }

    #[test]
    fn modifiers_start_inactive() {
        let decoder = ScancodeDecoder::default();
        let modifiers = decoder.modifiers();

        assert!(!modifiers.shift());
        assert!(!modifiers.ctrl());
        assert!(!modifiers.alt());
        assert!(!modifiers.caps_lock());
        assert_eq!(modifiers, Modifiers::default());
    }

    #[test]
    fn key_event_press_helpers() {
        let press = KeyEvent {
            code: KeyCode::Space,
            pressed: true,
        };
        let release = KeyEvent {
            code: KeyCode::Space,
            pressed: false,
        };

        assert!(press.is_pressed());
        assert!(!press.is_released());
        assert!(release.is_released());
        assert!(!release.is_pressed());
    }

    #[test]
    fn outcome_helpers_extract_events() {
        let event = KeyEvent {
            code: KeyCode::A,
            pressed: true,
        };

        assert_eq!(DecodeOutcome::Key(event).key(), Some(event));
        assert_eq!(DecodeOutcome::Incomplete.key(), None);
        assert_eq!(DecodeOutcome::Ignored.key(), None);
        assert_eq!(DecodeOutcome::Unsupported.key(), None);
        assert!(DecodeOutcome::Incomplete.is_incomplete());
        assert!(!DecodeOutcome::Key(event).is_incomplete());
    }

    #[test]
    fn queue_is_fifo() {
        let mut queue = KeyQueue::<4>::new();
        let first = KeyEvent {
            code: KeyCode::A,
            pressed: true,
        };
        let second = KeyEvent {
            code: KeyCode::B,
            pressed: true,
        };
        let third = KeyEvent {
            code: KeyCode::C,
            pressed: false,
        };

        assert!(queue.is_empty());
        assert_eq!(queue.capacity(), 4);
        assert_eq!(queue.push(first), Ok(()));
        assert_eq!(queue.push(second), Ok(()));
        assert_eq!(queue.push(third), Ok(()));
        assert_eq!(queue.len(), 3);
        assert_eq!(queue.peek(), Some(first));
        assert_eq!(queue.pop(), Some(first));
        assert_eq!(queue.pop(), Some(second));
        assert_eq!(queue.pop(), Some(third));
        assert_eq!(queue.pop(), None);
        assert!(queue.is_empty());
    }

    #[test]
    fn queue_wraps_around_without_reordering() {
        let mut queue = KeyQueue::<3>::new();

        for value in 0u8..6 {
            let event = KeyEvent {
                code: KeyCode::Other(value),
                pressed: true,
            };

            assert_eq!(queue.push(event), Ok(()));
            assert_eq!(queue.pop(), Some(event));
            assert!(queue.is_empty());
        }

        // Fill across the wrap point and drain in order.
        let events = [
            KeyEvent {
                code: KeyCode::Other(10),
                pressed: true,
            },
            KeyEvent {
                code: KeyCode::Other(11),
                pressed: false,
            },
            KeyEvent {
                code: KeyCode::Other(12),
                pressed: true,
            },
        ];

        assert_eq!(queue.push(events[0]), Ok(()));
        assert_eq!(queue.pop(), Some(events[0]));
        assert_eq!(queue.push(events[1]), Ok(()));
        assert_eq!(queue.push(events[2]), Ok(()));
        assert_eq!(queue.pop(), Some(events[1]));
        assert_eq!(queue.pop(), Some(events[2]));
        assert_eq!(queue.pop(), None);
    }

    #[test]
    fn full_queue_drops_newest_and_counts_overflow() {
        let mut queue = KeyQueue::<2>::new();
        let first = KeyEvent {
            code: KeyCode::A,
            pressed: true,
        };
        let second = KeyEvent {
            code: KeyCode::B,
            pressed: true,
        };
        let dropped = KeyEvent {
            code: KeyCode::C,
            pressed: true,
        };

        assert_eq!(queue.push(first), Ok(()));
        assert_eq!(queue.push(second), Ok(()));
        assert!(queue.is_full());
        assert_eq!(queue.push(dropped), Err(InputError::QueueFull));
        assert_eq!(queue.overflow_count(), 1);
        assert_eq!(queue.len(), 2);
        assert_eq!(queue.pop(), Some(first));
        assert_eq!(queue.pop(), Some(second));
        assert_eq!(queue.pop(), None);
        assert_eq!(queue.overflow_count(), 1);
    }

    #[test]
    fn queue_clear_empties_events_but_keeps_overflow_count() {
        let mut queue = KeyQueue::<1>::new();
        let event = KeyEvent {
            code: KeyCode::Enter,
            pressed: true,
        };

        assert_eq!(queue.push(event), Ok(()));
        assert_eq!(queue.push(event), Err(InputError::QueueFull));
        queue.clear();

        assert!(queue.is_empty());
        assert_eq!(queue.len(), 0);
        assert_eq!(queue.peek(), None);
        assert_eq!(queue.overflow_count(), 1);
        assert_eq!(queue.push(event), Ok(()));
        assert_eq!(queue.pop(), Some(event));
    }

    #[test]
    fn zero_capacity_queue_accepts_nothing() {
        let mut queue = KeyQueue::<0>::new();
        let event = KeyEvent {
            code: KeyCode::Tab,
            pressed: true,
        };

        assert_eq!(queue.capacity(), 0);
        assert!(queue.is_empty());
        assert!(queue.is_full());
        assert_eq!(queue.push(event), Err(InputError::QueueFull));
        assert_eq!(queue.overflow_count(), 1);
        assert_eq!(queue.pop(), None);
        assert_eq!(queue.peek(), None);
        assert_eq!(
            InputError::QueueFull.description(),
            "the keyboard event queue is full"
        );
    }

    #[test]
    fn default_queue_has_documented_capacity() {
        let queue = DefaultKeyQueue::new();

        assert_eq!(queue.capacity(), DEFAULT_QUEUE_CAPACITY);
        assert_eq!(DEFAULT_QUEUE_CAPACITY, 32);
        assert!(queue.is_empty());
    }

    #[test]
    fn decoded_events_can_fill_and_drain_a_queue() {
        let mut decoder = ScancodeDecoder::new();
        let mut queue = KeyQueue::<8>::new();

        for byte in [0x1E, 0x9E, 0x20, 0xA0] {
            if let Some(event) = decoder.decode(byte).key() {
                assert_eq!(queue.push(event), Ok(()));
            }
        }

        assert_eq!(
            queue.pop(),
            Some(KeyEvent {
                code: KeyCode::A,
                pressed: true,
            })
        );
        assert_eq!(
            queue.pop(),
            Some(KeyEvent {
                code: KeyCode::A,
                pressed: false,
            })
        );
        assert_eq!(
            queue.pop(),
            Some(KeyEvent {
                code: KeyCode::D,
                pressed: true,
            })
        );
        assert_eq!(
            queue.pop(),
            Some(KeyEvent {
                code: KeyCode::D,
                pressed: false,
            })
        );
        assert_eq!(queue.pop(), None);
    }
}
