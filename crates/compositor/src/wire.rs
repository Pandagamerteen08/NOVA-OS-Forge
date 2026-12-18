//! Versioned byte-level display-service IPC protocol.
//!
//! Every message is a 24-byte little-endian header followed by a fixed
//! payload. All messages fit inside one 512-byte Option-A IPC payload.
//! Pixels are never carried in these records: clients render into a bounded
//! shared-memory surface object and send only its token, sequence number and
//! bounded damage rectangles.
//!
//! Header layout (24 bytes):
//!
//! | offset | size | field |
//! | --- | --- | --- |
//! | 0 | 4 | magic `0x41564F4E` ("NOVA") |
//! | 4 | 2 | protocol version |
//! | 6 | 2 | opcode |
//! | 8 | 4 | status (`0` success for replies) |
//! | 12 | 4 | client-chosen sequence number |
//! | 16 | 4 | client ID |
//! | 20 | 4 | payload byte length |
//!
//! Decoding validates the magic, version, exact payload length, bounds and
//! field ranges. Malformed input returns [`WireError`] and never panics.
//!
//! # Payload layouts (little-endian, every field fixed width)
//!
//! - `HELLO`: `protocol_version: u16, client_kind: u16, flags: u32`.
//! - `CREATE_WINDOW`: `role: u16, title_len: u16, flags: u32,
//!   content_width: u32, content_height: u32, initial_x: i32, initial_y: i32,
//!   title: [u8; 48]`.
//! - `MAP/UNMAP/DESTROY/FOCUS_WINDOW` and `ACCESSIBILITY_SNAPSHOT`:
//!   `window_index: u32, window_generation: u32`.
//! - `RESIZE_WINDOW`: window reference plus `content_width: u32,
//!   content_height: u32`.
//! - `CONFIGURE_ACK`: window reference plus `serial: u32, content_width: u32,
//!   content_height: u32`.
//! - `COMMIT_FRAME`: window reference plus `surface_token: u32,
//!   sequence: u32, damage_count: u16, reserved: u16` and eight fixed
//!   `WireDamageRect` slots (`x, y, width, height` as `u32` each).
//! - `FOCUS_CYCLE`: `forward: u32`; `POLL_EVENTS`: `max_events: u16,
//!   reserved: u16`; `ACCESSIBILITY_ACTION`: window reference plus
//!   `action: u16, reserved: u16`; `SET_SCALE`: window reference plus
//!   `percent: u32`.
//! - `HELLO` reply: `display_width: u32, display_height: u32,
//!   protocol_version: u16, max_windows: u16, event_capacity: u16,
//!   reserved: u16, server_generation: u32`.
//! - Window replies (`CREATE/MAP/UNMAP`): window reference, `surface_token:
//!   u32, surface_generation: u32, write_buffer: u8, mapped: u8,
//!   reserved: u16`, then outer and content rectangles (`x: i32, y: i32,
//!   width: u32, height: u32`).
//! - `POLL_EVENTS` reply: `count: u16, reserved: u16` followed by `count`
//!   fixed 44-byte event records. Every event record is `kind: u16,
//!   flags: u16, window_index: u32, window_generation: u32, a: u32, b: u32,
//!   c: i32, d: i32, e: i32, f: i32, reserved: u32, reserved2: u32`; the
//!   event enum comments describe how `flags` and `a..f` map per kind.
//! - `ACCESSIBILITY_SNAPSHOT` reply: window reference, `role: u16, focused:
//!   u16, title_len: u16, actions: u16, node_count: u16, reserved: u16`,
//!   48-byte title, then outer and content rectangles.

use nova_ui::event::PunctuationKey;
use nova_ui::{Key, Modifiers, PointerButton, ShortcutAction};

use crate::protocol::CompositorError;

/// Magic at the start of every wire record.
pub const WIRE_MAGIC: u32 = 0x4156_4F4E;
/// Current display wire protocol version.
pub const WIRE_VERSION: u16 = 1;
/// Fixed wire header size in bytes.
pub const WIRE_HEADER_BYTES: usize = 24;
/// Largest single wire record accepted inside one bounded IPC message.
pub const WIRE_MAX_RECORD_BYTES: usize = 512;
/// Largest supported client identifier count (IDs are 1-based).
pub const WIRE_MAX_CLIENTS: usize = 8;
/// Largest number of window events returned by one poll reply.
pub const WIRE_MAX_EVENTS_PER_POLL: usize = 4;
/// Fixed title buffer size in wire records.
pub const WIRE_TITLE_BYTES: usize = 48;
/// Fixed encoded event record size.
pub const WIRE_EVENT_BYTES: usize = 44;

/// Request/reply opcodes. Replies echo the request opcode.
pub const OP_HELLO: u16 = 1;
pub const OP_CREATE_WINDOW: u16 = 2;
pub const OP_MAP_WINDOW: u16 = 3;
pub const OP_UNMAP_WINDOW: u16 = 4;
pub const OP_RESIZE_WINDOW: u16 = 5;
pub const OP_CONFIGURE_ACK: u16 = 6;
pub const OP_COMMIT_FRAME: u16 = 7;
pub const OP_DESTROY_WINDOW: u16 = 8;
pub const OP_FOCUS_WINDOW: u16 = 9;
pub const OP_FOCUS_CYCLE: u16 = 10;
pub const OP_POLL_EVENTS: u16 = 11;
pub const OP_ACCESSIBILITY_SNAPSHOT: u16 = 12;
pub const OP_ACCESSIBILITY_ACTION: u16 = 13;
pub const OP_SET_SCALE: u16 = 14;

/// Wire status codes carried in reply headers.
pub const WIRE_STATUS_OK: i32 = 0;
pub const WIRE_STATUS_INVALID_ARGUMENT: i32 = 1;
pub const WIRE_STATUS_INVALID_STATE: i32 = 2;
pub const WIRE_STATUS_PERMISSION: i32 = 3;
pub const WIRE_STATUS_NOT_FOUND: i32 = 4;
pub const WIRE_STATUS_STALE: i32 = 5;
pub const WIRE_STATUS_LIMIT: i32 = 6;
pub const WIRE_STATUS_BUFFER: i32 = 7;
pub const WIRE_STATUS_UNSUPPORTED: i32 = 8;
pub const WIRE_STATUS_INVALID_FRAME: i32 = 9;
pub const WIRE_STATUS_INVALID_DAMAGE: i32 = 10;
pub const WIRE_STATUS_STALE_FRAME: i32 = 11;

/// Window roles encoded on the wire.
pub const WIRE_ROLE_APPLICATION: u16 = 0;
pub const WIRE_ROLE_UTILITY: u16 = 1;
pub const WIRE_ROLE_DIALOG: u16 = 2;
pub const WIRE_ROLE_SYSTEM: u16 = 3;

/// Event kind codes.
pub const EVENT_MAPPED: u16 = 1;
pub const EVENT_UNMAPPED: u16 = 2;
pub const EVENT_CONFIGURE: u16 = 3;
pub const EVENT_RESIZE_ACK: u16 = 4;
pub const EVENT_FOCUSED: u16 = 5;
pub const EVENT_CLOSE_REQUESTED: u16 = 6;
pub const EVENT_FRAME_COMMITTED: u16 = 7;
pub const EVENT_SCALE_CHANGED: u16 = 8;
pub const EVENT_SURFACE_REVOKED: u16 = 9;
pub const EVENT_KEY: u16 = 10;
pub const EVENT_POINTER: u16 = 11;
pub const EVENT_SYSTEM_SHORTCUT: u16 = 12;
pub const EVENT_CREDENTIAL: u16 = 13;

/// Pointer event kinds encoded in an event's flags field.
pub const POINTER_KIND_DOWN: u16 = 1;
pub const POINTER_KIND_MOVE: u16 = 2;
pub const POINTER_KIND_UP: u16 = 3;
pub const POINTER_KIND_SCROLL: u16 = 4;

/// Accessibility actions encoded on the wire.
pub const WIRE_A11Y_FOCUS: u16 = 0;
pub const WIRE_A11Y_ACTIVATE: u16 = 1;
pub const WIRE_A11Y_CLOSE: u16 = 2;

/// Decode or encode error. All rejections are safe and input-driven.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WireError {
    Truncated,
    TooLarge,
    BadMagic,
    UnsupportedVersion,
    UnknownOpcode,
    InvalidLength,
    InvalidField,
}

/// Parsed 24-byte wire header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WireHeader {
    pub magic: u32,
    pub version: u16,
    pub opcode: u16,
    pub status: i32,
    pub sequence: u32,
    pub client_id: u32,
    pub payload_len: u32,
}

/// One bounded damage rectangle in content coordinates.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WireDamageRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Decoded client request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WireRequest {
    Hello {
        protocol_version: u16,
        client_kind: u16,
        flags: u32,
    },
    CreateWindow {
        role: u16,
        title_len: u16,
        flags: u32,
        content_width: u32,
        content_height: u32,
        initial_x: i32,
        initial_y: i32,
        title: [u8; WIRE_TITLE_BYTES],
    },
    MapWindow {
        window_index: u32,
        window_generation: u32,
    },
    UnmapWindow {
        window_index: u32,
        window_generation: u32,
    },
    ResizeWindow {
        window_index: u32,
        window_generation: u32,
        content_width: u32,
        content_height: u32,
    },
    ConfigureAck {
        window_index: u32,
        window_generation: u32,
        serial: u32,
        content_width: u32,
        content_height: u32,
    },
    CommitFrame {
        window_index: u32,
        window_generation: u32,
        surface_token: u32,
        sequence: u32,
        damage_count: u16,
        damage: [WireDamageRect; 8],
    },
    DestroyWindow {
        window_index: u32,
        window_generation: u32,
    },
    FocusWindow {
        window_index: u32,
        window_generation: u32,
    },
    FocusCycle {
        forward: u32,
    },
    PollEvents {
        max_events: u16,
    },
    AccessibilitySnapshot {
        window_index: u32,
        window_generation: u32,
    },
    AccessibilityAction {
        window_index: u32,
        window_generation: u32,
        action: u16,
    },
    SetScale {
        window_index: u32,
        window_generation: u32,
        percent: u32,
    },
}

impl WireRequest {
    pub const fn opcode(&self) -> u16 {
        match self {
            Self::Hello { .. } => OP_HELLO,
            Self::CreateWindow { .. } => OP_CREATE_WINDOW,
            Self::MapWindow { .. } => OP_MAP_WINDOW,
            Self::UnmapWindow { .. } => OP_UNMAP_WINDOW,
            Self::ResizeWindow { .. } => OP_RESIZE_WINDOW,
            Self::ConfigureAck { .. } => OP_CONFIGURE_ACK,
            Self::CommitFrame { .. } => OP_COMMIT_FRAME,
            Self::DestroyWindow { .. } => OP_DESTROY_WINDOW,
            Self::FocusWindow { .. } => OP_FOCUS_WINDOW,
            Self::FocusCycle { .. } => OP_FOCUS_CYCLE,
            Self::PollEvents { .. } => OP_POLL_EVENTS,
            Self::AccessibilitySnapshot { .. } => OP_ACCESSIBILITY_SNAPSHOT,
            Self::AccessibilityAction { .. } => OP_ACCESSIBILITY_ACTION,
            Self::SetScale { .. } => OP_SET_SCALE,
        }
    }
}

/// One event delivered by a poll reply or the system event queue.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WireEvent {
    Mapped {
        window_index: u32,
        window_generation: u32,
        width: u32,
        height: u32,
    },
    Unmapped {
        window_index: u32,
        window_generation: u32,
    },
    Configure {
        window_index: u32,
        window_generation: u32,
        serial: u32,
        width: u32,
        height: u32,
    },
    ResizeAck {
        window_index: u32,
        window_generation: u32,
        serial: u32,
        width: u32,
        height: u32,
    },
    Focused {
        window_index: u32,
        window_generation: u32,
        focused: bool,
    },
    CloseRequested {
        window_index: u32,
        window_generation: u32,
    },
    FrameCommitted {
        window_index: u32,
        window_generation: u32,
        sequence: u32,
    },
    ScaleChanged {
        window_index: u32,
        window_generation: u32,
        percent: u32,
    },
    SurfaceRevoked {
        window_index: u32,
        window_generation: u32,
    },
    Key {
        window_index: u32,
        window_generation: u32,
        key: u32,
        modifiers: u32,
    },
    Pointer {
        window_index: u32,
        window_generation: u32,
        kind: u16,
        button: u32,
        x: i32,
        y: i32,
        scroll: i32,
    },
    SystemShortcut {
        action: u16,
        window_index: u32,
        window_generation: u32,
    },
    Credential {
        key: u32,
        modifiers: u32,
    },
}

impl WireEvent {
    pub const fn kind(&self) -> u16 {
        match self {
            Self::Mapped { .. } => EVENT_MAPPED,
            Self::Unmapped { .. } => EVENT_UNMAPPED,
            Self::Configure { .. } => EVENT_CONFIGURE,
            Self::ResizeAck { .. } => EVENT_RESIZE_ACK,
            Self::Focused { .. } => EVENT_FOCUSED,
            Self::CloseRequested { .. } => EVENT_CLOSE_REQUESTED,
            Self::FrameCommitted { .. } => EVENT_FRAME_COMMITTED,
            Self::ScaleChanged { .. } => EVENT_SCALE_CHANGED,
            Self::SurfaceRevoked { .. } => EVENT_SURFACE_REVOKED,
            Self::Key { .. } => EVENT_KEY,
            Self::Pointer { .. } => EVENT_POINTER,
            Self::SystemShortcut { .. } => EVENT_SYSTEM_SHORTCUT,
            Self::Credential { .. } => EVENT_CREDENTIAL,
        }
    }
}

/// Window geometry reply for create/map/unmap replies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WireWindowGeometry {
    pub window_index: u32,
    pub window_generation: u32,
    pub surface_token: u32,
    pub surface_generation: u32,
    pub write_buffer: u8,
    pub mapped: bool,
    pub outer_x: i32,
    pub outer_y: i32,
    pub outer_width: u32,
    pub outer_height: u32,
    pub content_x: i32,
    pub content_y: i32,
    pub content_width: u32,
    pub content_height: u32,
}

/// Window-level accessibility snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WireAccessibilitySnapshot {
    pub window_index: u32,
    pub window_generation: u32,
    pub role: u16,
    pub focused: bool,
    pub title_len: u16,
    pub actions: u16,
    pub node_count: u16,
    pub title: [u8; WIRE_TITLE_BYTES],
    pub outer_x: i32,
    pub outer_y: i32,
    pub outer_width: u32,
    pub outer_height: u32,
    pub content_x: i32,
    pub content_y: i32,
    pub content_width: u32,
    pub content_height: u32,
}

/// Decoded server reply.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WireReply {
    Error {
        status: i32,
    },
    Hello {
        display_width: u32,
        display_height: u32,
        protocol_version: u16,
        max_windows: u16,
        event_capacity: u16,
        server_generation: u32,
    },
    Window(WireWindowGeometry),
    Ack {
        value: u32,
    },
    PollEvents {
        count: u16,
        events: [Option<WireEvent>; WIRE_MAX_EVENTS_PER_POLL],
    },
    AccessibilitySnapshot(WireAccessibilitySnapshot),
}

/// Maps a compositor policy error into a stable wire status code.
pub const fn status_from_error(error: CompositorError) -> i32 {
    match error {
        CompositorError::InvalidArgument
        | CompositorError::InvalidVersion
        | CompositorError::InvalidRole
        | CompositorError::InvalidTitle
        | CompositorError::InvalidSize
        | CompositorError::InvalidPosition => WIRE_STATUS_INVALID_ARGUMENT,
        CompositorError::InvalidState | CompositorError::PendingFrame => WIRE_STATUS_INVALID_STATE,
        CompositorError::Permission => WIRE_STATUS_PERMISSION,
        CompositorError::NotFound => WIRE_STATUS_NOT_FOUND,
        CompositorError::StaleWindow
        | CompositorError::StaleSurface
        | CompositorError::StaleFrame => WIRE_STATUS_STALE,
        CompositorError::WindowLimit | CompositorError::EventQueueFull => WIRE_STATUS_LIMIT,
        CompositorError::BufferTooSmall => WIRE_STATUS_BUFFER,
        CompositorError::Unsupported => WIRE_STATUS_UNSUPPORTED,
        CompositorError::InvalidDamage => WIRE_STATUS_INVALID_DAMAGE,
        CompositorError::InvalidFrame => WIRE_STATUS_INVALID_FRAME,
    }
}

/// Maps a wire status back to a human-readable description (used by tests
/// and clients that only receive a status code).
pub const fn status_description(status: i32) -> &'static str {
    match status {
        WIRE_STATUS_OK => "ok",
        WIRE_STATUS_INVALID_ARGUMENT => "invalid argument",
        WIRE_STATUS_INVALID_STATE => "invalid state",
        WIRE_STATUS_PERMISSION => "permission denied",
        WIRE_STATUS_NOT_FOUND => "not found",
        WIRE_STATUS_STALE => "stale identifier",
        WIRE_STATUS_LIMIT => "limit reached",
        WIRE_STATUS_BUFFER => "buffer too small",
        WIRE_STATUS_UNSUPPORTED => "unsupported",
        WIRE_STATUS_INVALID_FRAME => "invalid frame",
        WIRE_STATUS_INVALID_DAMAGE => "invalid damage",
        WIRE_STATUS_STALE_FRAME => "stale frame",
        _ => "unknown status",
    }
}

/// Encodes a key into a stable wire key code. Printable letters, digits and
/// punctuation map to the same ranges used by the input decoders below.
pub const fn key_to_code(key: Key) -> u32 {
    match key {
        Key::Tab => 0x09,
        Key::Enter => 0x0D,
        Key::Space => 0x20,
        Key::Escape => 0x1B,
        Key::Backspace => 0x08,
        Key::Delete => 0x7F,
        Key::ArrowUp => 0x100,
        Key::ArrowDown => 0x101,
        Key::ArrowLeft => 0x102,
        Key::ArrowRight => 0x103,
        Key::Home => 0x104,
        Key::End => 0x105,
        Key::Letter(index) => 0x200 + index as u32,
        Key::Digit(index) => 0x300 + index as u32,
        Key::Punctuation(punctuation) => 0x400 + punctuation_code(punctuation) as u32,
        Key::Function(number) => 0x500 + number as u32,
    }
}

const fn punctuation_code(punctuation: PunctuationKey) -> u8 {
    use PunctuationKey as P;
    match punctuation {
        P::Minus => 0,
        P::Equal => 1,
        P::LeftBracket => 2,
        P::RightBracket => 3,
        P::Backslash => 4,
        P::Semicolon => 5,
        P::Apostrophe => 6,
        P::Grave => 7,
        P::Comma => 8,
        P::Period => 9,
        P::Slash => 10,
    }
}

/// Decodes a wire key code back into a logical key.
pub fn key_from_code(code: u32) -> Option<Key> {
    use PunctuationKey as P;
    match code {
        0x09 => Some(Key::Tab),
        0x0D => Some(Key::Enter),
        0x20 => Some(Key::Space),
        0x1B => Some(Key::Escape),
        0x08 => Some(Key::Backspace),
        0x7F => Some(Key::Delete),
        0x100 => Some(Key::ArrowUp),
        0x101 => Some(Key::ArrowDown),
        0x102 => Some(Key::ArrowLeft),
        0x103 => Some(Key::ArrowRight),
        0x104 => Some(Key::Home),
        0x105 => Some(Key::End),
        0x200..=0x219 => Some(Key::Letter((code - 0x200) as u8)),
        0x300..=0x309 => Some(Key::Digit((code - 0x300) as u8)),
        0x400..=0x40A => {
            let punctuation = match code - 0x400 {
                0 => P::Minus,
                1 => P::Equal,
                2 => P::LeftBracket,
                3 => P::RightBracket,
                4 => P::Backslash,
                5 => P::Semicolon,
                6 => P::Apostrophe,
                7 => P::Grave,
                8 => P::Comma,
                9 => P::Period,
                10 => P::Slash,
                _ => return None,
            };
            Some(Key::Punctuation(punctuation))
        }
        0x501..=0x50C => Some(Key::Function((code - 0x500) as u8)),
        _ => None,
    }
}

/// Packs modifier state into five low bits for wire events.
pub const fn modifiers_to_bits(modifiers: Modifiers) -> u32 {
    (modifiers.shift as u32)
        | ((modifiers.ctrl as u32) << 1)
        | ((modifiers.alt as u32) << 2)
        | ((modifiers.meta as u32) << 3)
        | ((modifiers.caps_lock as u32) << 4)
}

/// Unpacks modifier state from wire bits.
pub const fn modifiers_from_bits(bits: u32) -> Modifiers {
    Modifiers {
        shift: bits & 1 != 0,
        ctrl: bits & 2 != 0,
        alt: bits & 4 != 0,
        meta: bits & 8 != 0,
        caps_lock: bits & 16 != 0,
    }
}

/// Encodes a pointer button into a stable wire value.
pub const fn pointer_button_code(button: Option<PointerButton>) -> u32 {
    match button {
        None => 0,
        Some(PointerButton::Primary) => 1,
        Some(PointerButton::Secondary) => 2,
        Some(PointerButton::Middle) => 3,
    }
}

/// Maps a system shortcut into a stable wire code.
pub const fn shortcut_code(action: ShortcutAction) -> u16 {
    match action {
        ShortcutAction::OpenTerminal => 1,
        ShortcutAction::LockSession => 2,
        ShortcutAction::OpenSettings => 3,
        ShortcutAction::OpenDiagnostics => 4,
        ShortcutAction::SwitchKeyboardLayout => 5,
    }
}

struct Writer<'a> {
    bytes: &'a mut [u8],
    position: usize,
}

impl<'a> Writer<'a> {
    fn new(bytes: &'a mut [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn put_u8(&mut self, value: u8) -> Result<(), WireError> {
        if self.position >= self.bytes.len() {
            return Err(WireError::TooLarge);
        }
        self.bytes[self.position] = value;
        self.position += 1;
        Ok(())
    }

    fn put_u16(&mut self, value: u16) -> Result<(), WireError> {
        self.put_bytes(&value.to_le_bytes())
    }

    fn put_u32(&mut self, value: u32) -> Result<(), WireError> {
        self.put_bytes(&value.to_le_bytes())
    }

    fn put_i32(&mut self, value: i32) -> Result<(), WireError> {
        self.put_bytes(&value.to_le_bytes())
    }

    fn put_bytes(&mut self, bytes: &[u8]) -> Result<(), WireError> {
        let end = self
            .position
            .checked_add(bytes.len())
            .ok_or(WireError::TooLarge)?;
        if end > self.bytes.len() {
            return Err(WireError::TooLarge);
        }
        self.bytes[self.position..end].copy_from_slice(bytes);
        self.position = end;
        Ok(())
    }

    fn patch_u32(&mut self, offset: usize, value: u32) -> Result<(), WireError> {
        let end = offset.checked_add(4).ok_or(WireError::TooLarge)?;
        if end > self.bytes.len() {
            return Err(WireError::TooLarge);
        }
        self.bytes[offset..end].copy_from_slice(&value.to_le_bytes());
        Ok(())
    }

    fn finish_header(
        &mut self,
        opcode: u16,
        status: i32,
        sequence: u32,
        client_id: u32,
    ) -> Result<usize, WireError> {
        if self.position > WIRE_MAX_RECORD_BYTES {
            return Err(WireError::TooLarge);
        }
        let payload_len =
            u32::try_from(self.position - WIRE_HEADER_BYTES).map_err(|_| WireError::TooLarge)?;
        self.patch_u32(0, WIRE_MAGIC)?;
        let version = WIRE_VERSION.to_le_bytes();
        self.bytes[4..6].copy_from_slice(&version);
        let opcode_bytes = opcode.to_le_bytes();
        self.bytes[6..8].copy_from_slice(&opcode_bytes);
        self.patch_u32(8, status as u32)?;
        self.patch_u32(12, sequence)?;
        self.patch_u32(16, client_id)?;
        self.patch_u32(20, payload_len)?;
        Ok(self.position)
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn get_u8(&mut self) -> Result<u8, WireError> {
        let value = *self.bytes.get(self.position).ok_or(WireError::Truncated)?;
        self.position += 1;
        Ok(value)
    }

    fn get_u16(&mut self) -> Result<u16, WireError> {
        let bytes = self.get_bytes(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn get_u32(&mut self) -> Result<u32, WireError> {
        let bytes = self.get_bytes(4)?;
        Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn get_i32(&mut self) -> Result<i32, WireError> {
        let bytes = self.get_bytes(4)?;
        Ok(i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn get_bytes(&mut self, count: usize) -> Result<&'a [u8], WireError> {
        let end = self
            .position
            .checked_add(count)
            .ok_or(WireError::Truncated)?;
        let slice = self
            .bytes
            .get(self.position..end)
            .ok_or(WireError::Truncated)?;
        self.position = end;
        Ok(slice)
    }

    fn finish(&self) -> Result<(), WireError> {
        if self.position == self.bytes.len() {
            Ok(())
        } else {
            Err(WireError::InvalidLength)
        }
    }
}

fn decode_header(bytes: &[u8]) -> Result<(WireHeader, Reader<'_>), WireError> {
    if bytes.len() < WIRE_HEADER_BYTES {
        return Err(WireError::Truncated);
    }
    if bytes.len() > WIRE_MAX_RECORD_BYTES {
        return Err(WireError::TooLarge);
    }
    let mut reader = Reader::new(bytes);
    let magic = reader.get_u32()?;
    let version = reader.get_u16()?;
    let opcode = reader.get_u16()?;
    let status = reader.get_i32()?;
    let sequence = reader.get_u32()?;
    let client_id = reader.get_u32()?;
    let payload_len = reader.get_u32()?;
    if magic != WIRE_MAGIC {
        return Err(WireError::BadMagic);
    }
    if version != WIRE_VERSION {
        return Err(WireError::UnsupportedVersion);
    }
    if payload_len as usize != bytes.len() - WIRE_HEADER_BYTES {
        return Err(WireError::InvalidLength);
    }
    let payload = Reader::new(&bytes[WIRE_HEADER_BYTES..]);
    Ok((
        WireHeader {
            magic,
            version,
            opcode,
            status,
            sequence,
            client_id,
            payload_len,
        },
        payload,
    ))
}

/// Encodes a request into `out`, returning the total encoded length.
pub fn encode_request(
    sequence: u32,
    client_id: u32,
    request: &WireRequest,
    out: &mut [u8],
) -> Result<usize, WireError> {
    let opcode = request.opcode();
    let mut writer = Writer::new(out);
    writer.put_bytes(&[0u8; WIRE_HEADER_BYTES])?;
    match request {
        WireRequest::Hello {
            protocol_version,
            client_kind,
            flags,
        } => {
            writer.put_u16(*protocol_version)?;
            writer.put_u16(*client_kind)?;
            writer.put_u32(*flags)?;
        }
        WireRequest::CreateWindow {
            role,
            title_len,
            flags,
            content_width,
            content_height,
            initial_x,
            initial_y,
            title,
        } => {
            if *title_len as usize > WIRE_TITLE_BYTES || *title_len == 0 {
                return Err(WireError::InvalidField);
            }
            writer.put_u16(*role)?;
            writer.put_u16(*title_len)?;
            writer.put_u32(*flags)?;
            writer.put_u32(*content_width)?;
            writer.put_u32(*content_height)?;
            writer.put_i32(*initial_x)?;
            writer.put_i32(*initial_y)?;
            writer.put_bytes(title)?;
        }
        WireRequest::MapWindow {
            window_index,
            window_generation,
        }
        | WireRequest::UnmapWindow {
            window_index,
            window_generation,
        }
        | WireRequest::DestroyWindow {
            window_index,
            window_generation,
        }
        | WireRequest::FocusWindow {
            window_index,
            window_generation,
        } => {
            writer.put_u32(*window_index)?;
            writer.put_u32(*window_generation)?;
        }
        WireRequest::ResizeWindow {
            window_index,
            window_generation,
            content_width,
            content_height,
        } => {
            writer.put_u32(*window_index)?;
            writer.put_u32(*window_generation)?;
            writer.put_u32(*content_width)?;
            writer.put_u32(*content_height)?;
        }
        WireRequest::ConfigureAck {
            window_index,
            window_generation,
            serial,
            content_width,
            content_height,
        } => {
            writer.put_u32(*window_index)?;
            writer.put_u32(*window_generation)?;
            writer.put_u32(*serial)?;
            writer.put_u32(*content_width)?;
            writer.put_u32(*content_height)?;
        }
        WireRequest::CommitFrame {
            window_index,
            window_generation,
            surface_token,
            sequence: frame_sequence,
            damage_count,
            damage,
        } => {
            if *damage_count == 0 || *damage_count as usize > damage.len() {
                return Err(WireError::InvalidField);
            }
            writer.put_u32(*window_index)?;
            writer.put_u32(*window_generation)?;
            writer.put_u32(*surface_token)?;
            writer.put_u32(*frame_sequence)?;
            writer.put_u16(*damage_count)?;
            writer.put_u16(0)?;
            for entry in damage.iter() {
                writer.put_u32(entry.x)?;
                writer.put_u32(entry.y)?;
                writer.put_u32(entry.width)?;
                writer.put_u32(entry.height)?;
            }
        }
        WireRequest::FocusCycle { forward } => writer.put_u32(*forward)?,
        WireRequest::PollEvents { max_events } => {
            if *max_events == 0 || *max_events as usize > WIRE_MAX_EVENTS_PER_POLL {
                return Err(WireError::InvalidField);
            }
            writer.put_u16(*max_events)?;
            writer.put_u16(0)?;
        }
        WireRequest::AccessibilitySnapshot {
            window_index,
            window_generation,
        } => {
            writer.put_u32(*window_index)?;
            writer.put_u32(*window_generation)?;
        }
        WireRequest::AccessibilityAction {
            window_index,
            window_generation,
            action,
        } => {
            if *action > WIRE_A11Y_CLOSE {
                return Err(WireError::InvalidField);
            }
            writer.put_u32(*window_index)?;
            writer.put_u32(*window_generation)?;
            writer.put_u16(*action)?;
            writer.put_u16(0)?;
        }
        WireRequest::SetScale {
            window_index,
            window_generation,
            percent,
        } => {
            writer.put_u32(*window_index)?;
            writer.put_u32(*window_generation)?;
            writer.put_u32(*percent)?;
        }
    }
    writer.finish_header(opcode, WIRE_STATUS_OK, sequence, client_id)
}

/// Decodes one request record.
pub fn decode_request(bytes: &[u8]) -> Result<(WireHeader, WireRequest), WireError> {
    let (header, mut reader) = decode_header(bytes)?;
    let request = match header.opcode {
        OP_HELLO => {
            let protocol_version = reader.get_u16()?;
            let client_kind = reader.get_u16()?;
            let flags = reader.get_u32()?;
            if flags != 0 {
                return Err(WireError::InvalidField);
            }
            WireRequest::Hello {
                protocol_version,
                client_kind,
                flags,
            }
        }
        OP_CREATE_WINDOW => {
            let role = reader.get_u16()?;
            let title_len = reader.get_u16()?;
            let flags = reader.get_u32()?;
            let content_width = reader.get_u32()?;
            let content_height = reader.get_u32()?;
            let initial_x = reader.get_i32()?;
            let initial_y = reader.get_i32()?;
            let title_bytes = reader.get_bytes(WIRE_TITLE_BYTES)?;
            if role > WIRE_ROLE_SYSTEM
                || flags != 0
                || title_len == 0
                || title_len as usize > WIRE_TITLE_BYTES
            {
                return Err(WireError::InvalidField);
            }
            let mut title = [0u8; WIRE_TITLE_BYTES];
            title.copy_from_slice(title_bytes);
            if title[..title_len as usize].contains(&0)
                || core::str::from_utf8(&title[..title_len as usize]).is_err()
            {
                return Err(WireError::InvalidField);
            }
            WireRequest::CreateWindow {
                role,
                title_len,
                flags,
                content_width,
                content_height,
                initial_x,
                initial_y,
                title,
            }
        }
        OP_MAP_WINDOW | OP_UNMAP_WINDOW | OP_DESTROY_WINDOW | OP_FOCUS_WINDOW => {
            let window_index = reader.get_u32()?;
            let window_generation = reader.get_u32()?;
            match header.opcode {
                OP_MAP_WINDOW => WireRequest::MapWindow {
                    window_index,
                    window_generation,
                },
                OP_UNMAP_WINDOW => WireRequest::UnmapWindow {
                    window_index,
                    window_generation,
                },
                OP_DESTROY_WINDOW => WireRequest::DestroyWindow {
                    window_index,
                    window_generation,
                },
                _ => WireRequest::FocusWindow {
                    window_index,
                    window_generation,
                },
            }
        }
        OP_RESIZE_WINDOW => WireRequest::ResizeWindow {
            window_index: reader.get_u32()?,
            window_generation: reader.get_u32()?,
            content_width: reader.get_u32()?,
            content_height: reader.get_u32()?,
        },
        OP_CONFIGURE_ACK => WireRequest::ConfigureAck {
            window_index: reader.get_u32()?,
            window_generation: reader.get_u32()?,
            serial: reader.get_u32()?,
            content_width: reader.get_u32()?,
            content_height: reader.get_u32()?,
        },
        OP_COMMIT_FRAME => {
            let window_index = reader.get_u32()?;
            let window_generation = reader.get_u32()?;
            let surface_token = reader.get_u32()?;
            let frame_sequence = reader.get_u32()?;
            let damage_count = reader.get_u16()?;
            let reserved = reader.get_u16()?;
            if damage_count == 0 || damage_count as usize > 8 || reserved != 0 {
                return Err(WireError::InvalidField);
            }
            let mut damage = [WireDamageRect::default(); 8];
            for (index, entry) in damage.iter_mut().enumerate() {
                entry.x = reader.get_u32()?;
                entry.y = reader.get_u32()?;
                entry.width = reader.get_u32()?;
                entry.height = reader.get_u32()?;
                if index < damage_count as usize && (entry.width == 0 || entry.height == 0) {
                    return Err(WireError::InvalidField);
                }
            }
            WireRequest::CommitFrame {
                window_index,
                window_generation,
                surface_token,
                sequence: frame_sequence,
                damage_count,
                damage,
            }
        }
        OP_FOCUS_CYCLE => WireRequest::FocusCycle {
            forward: reader.get_u32()?,
        },
        OP_POLL_EVENTS => {
            let max_events = reader.get_u16()?;
            let reserved = reader.get_u16()?;
            if max_events == 0 || max_events as usize > WIRE_MAX_EVENTS_PER_POLL || reserved != 0 {
                return Err(WireError::InvalidField);
            }
            WireRequest::PollEvents { max_events }
        }
        OP_ACCESSIBILITY_SNAPSHOT => WireRequest::AccessibilitySnapshot {
            window_index: reader.get_u32()?,
            window_generation: reader.get_u32()?,
        },
        OP_ACCESSIBILITY_ACTION => {
            let window_index = reader.get_u32()?;
            let window_generation = reader.get_u32()?;
            let action = reader.get_u16()?;
            let reserved = reader.get_u16()?;
            if action > WIRE_A11Y_CLOSE || reserved != 0 {
                return Err(WireError::InvalidField);
            }
            WireRequest::AccessibilityAction {
                window_index,
                window_generation,
                action,
            }
        }
        OP_SET_SCALE => WireRequest::SetScale {
            window_index: reader.get_u32()?,
            window_generation: reader.get_u32()?,
            percent: reader.get_u32()?,
        },
        _ => return Err(WireError::UnknownOpcode),
    };
    reader.finish()?;
    Ok((header, request))
}

fn encode_event_into(event: &WireEvent, writer: &mut Writer<'_>) -> Result<(), WireError> {
    let kind = event.kind();
    let (flags, window_index, window_generation, a, b, c, d, e, f) = match *event {
        WireEvent::Mapped {
            window_index,
            window_generation,
            width,
            height,
        } => (
            0u16,
            window_index,
            window_generation,
            width,
            height,
            0i32,
            0,
            0,
            0,
        ),
        WireEvent::Unmapped {
            window_index,
            window_generation,
        } => (0, window_index, window_generation, 0, 0, 0, 0, 0, 0),
        WireEvent::Configure {
            window_index,
            window_generation,
            serial,
            width,
            height,
        } => (
            0,
            window_index,
            window_generation,
            serial,
            width,
            height as i32,
            0,
            0,
            0,
        ),
        WireEvent::ResizeAck {
            window_index,
            window_generation,
            serial,
            width,
            height,
        } => (
            0,
            window_index,
            window_generation,
            serial,
            width,
            height as i32,
            0,
            0,
            0,
        ),
        WireEvent::Focused {
            window_index,
            window_generation,
            focused,
        } => (
            u16::from(focused),
            window_index,
            window_generation,
            0,
            0,
            0,
            0,
            0,
            0,
        ),
        WireEvent::CloseRequested {
            window_index,
            window_generation,
        } => (0, window_index, window_generation, 0, 0, 0, 0, 0, 0),
        WireEvent::FrameCommitted {
            window_index,
            window_generation,
            sequence,
        } => (0, window_index, window_generation, sequence, 0, 0, 0, 0, 0),
        WireEvent::ScaleChanged {
            window_index,
            window_generation,
            percent,
        } => (0, window_index, window_generation, percent, 0, 0, 0, 0, 0),
        WireEvent::SurfaceRevoked {
            window_index,
            window_generation,
        } => (0, window_index, window_generation, 0, 0, 0, 0, 0, 0),
        WireEvent::Key {
            window_index,
            window_generation,
            key,
            modifiers,
        } => (
            0,
            window_index,
            window_generation,
            key,
            modifiers,
            0,
            0,
            0,
            0,
        ),
        WireEvent::Pointer {
            window_index,
            window_generation,
            kind,
            button,
            x,
            y,
            scroll,
        } => (
            kind,
            window_index,
            window_generation,
            button,
            0,
            x,
            y,
            scroll,
            0,
        ),
        WireEvent::SystemShortcut {
            action,
            window_index,
            window_generation,
        } => (
            0,
            window_index,
            window_generation,
            action as u32,
            0,
            0,
            0,
            0,
            0,
        ),
        WireEvent::Credential { key, modifiers } => (0, 0, 0, key, modifiers, 0, 0, 0, 0),
    };
    writer.put_u16(kind)?;
    writer.put_u16(flags)?;
    writer.put_u32(window_index)?;
    writer.put_u32(window_generation)?;
    writer.put_u32(a)?;
    writer.put_u32(b)?;
    writer.put_i32(c)?;
    writer.put_i32(d)?;
    writer.put_i32(e)?;
    writer.put_i32(f)?;
    writer.put_u32(0)?;
    writer.put_u32(0)?;
    Ok(())
}

fn decode_event(reader: &mut Reader<'_>) -> Result<WireEvent, WireError> {
    let kind = reader.get_u16()?;
    let flags = reader.get_u16()?;
    let window_index = reader.get_u32()?;
    let window_generation = reader.get_u32()?;
    let a = reader.get_u32()?;
    let b = reader.get_u32()?;
    let c = reader.get_i32()?;
    let d = reader.get_i32()?;
    let e = reader.get_i32()?;
    let f = reader.get_i32()?;
    let reserved = reader.get_u32()?;
    let reserved2 = reader.get_u32()?;
    if reserved != 0 || reserved2 != 0 {
        return Err(WireError::InvalidField);
    }
    let event = match kind {
        EVENT_MAPPED => WireEvent::Mapped {
            window_index,
            window_generation,
            width: a,
            height: b,
        },
        EVENT_UNMAPPED => WireEvent::Unmapped {
            window_index,
            window_generation,
        },
        EVENT_CONFIGURE => WireEvent::Configure {
            window_index,
            window_generation,
            serial: a,
            width: b,
            height: u32::try_from(c).map_err(|_| WireError::InvalidField)?,
        },
        EVENT_RESIZE_ACK => WireEvent::ResizeAck {
            window_index,
            window_generation,
            serial: a,
            width: b,
            height: u32::try_from(c).map_err(|_| WireError::InvalidField)?,
        },
        EVENT_FOCUSED => {
            if flags > 1 {
                return Err(WireError::InvalidField);
            }
            WireEvent::Focused {
                window_index,
                window_generation,
                focused: flags == 1,
            }
        }
        EVENT_CLOSE_REQUESTED => WireEvent::CloseRequested {
            window_index,
            window_generation,
        },
        EVENT_FRAME_COMMITTED => WireEvent::FrameCommitted {
            window_index,
            window_generation,
            sequence: a,
        },
        EVENT_SCALE_CHANGED => WireEvent::ScaleChanged {
            window_index,
            window_generation,
            percent: a,
        },
        EVENT_SURFACE_REVOKED => WireEvent::SurfaceRevoked {
            window_index,
            window_generation,
        },
        EVENT_KEY => {
            if key_from_code(a).is_none() || b > 31 {
                return Err(WireError::InvalidField);
            }
            WireEvent::Key {
                window_index,
                window_generation,
                key: a,
                modifiers: b,
            }
        }
        EVENT_POINTER => {
            if !(POINTER_KIND_DOWN..=POINTER_KIND_SCROLL).contains(&flags) {
                return Err(WireError::InvalidField);
            }
            WireEvent::Pointer {
                window_index,
                window_generation,
                kind: flags,
                button: a,
                x: c,
                y: d,
                scroll: e,
            }
        }
        EVENT_SYSTEM_SHORTCUT => {
            if a == 0 || a > 5 {
                return Err(WireError::InvalidField);
            }
            WireEvent::SystemShortcut {
                action: a as u16,
                window_index,
                window_generation,
            }
        }
        EVENT_CREDENTIAL => {
            if key_from_code(a).is_none() || b > 31 {
                return Err(WireError::InvalidField);
            }
            WireEvent::Credential {
                key: a,
                modifiers: b,
            }
        }
        _ => return Err(WireError::InvalidField),
    };
    let _ = f;
    Ok(event)
}

/// Encodes one fixed-size event record.
pub fn encode_event(event: &WireEvent, out: &mut [u8; WIRE_EVENT_BYTES]) -> Result<(), WireError> {
    let mut writer = Writer::new(out);
    encode_event_into(event, &mut writer)?;
    if writer.position != WIRE_EVENT_BYTES {
        return Err(WireError::TooLarge);
    }
    Ok(())
}

/// Decodes one fixed-size event record.
pub fn decode_event_record(bytes: &[u8; WIRE_EVENT_BYTES]) -> Result<WireEvent, WireError> {
    let mut reader = Reader::new(bytes);
    let event = decode_event(&mut reader)?;
    reader.finish()?;
    Ok(event)
}

/// Encodes a server reply into `out`, returning total bytes written.
pub fn encode_reply(
    sequence: u32,
    client_id: u32,
    opcode: u16,
    reply: &WireReply,
    out: &mut [u8],
) -> Result<usize, WireError> {
    let mut writer = Writer::new(out);
    writer.put_bytes(&[0u8; WIRE_HEADER_BYTES])?;
    let status = match reply {
        WireReply::Error { status } => {
            if *status == WIRE_STATUS_OK {
                return Err(WireError::InvalidField);
            }
            *status
        }
        WireReply::Hello {
            display_width,
            display_height,
            protocol_version,
            max_windows,
            event_capacity,
            server_generation,
        } => {
            writer.put_u32(*display_width)?;
            writer.put_u32(*display_height)?;
            writer.put_u16(*protocol_version)?;
            writer.put_u16(*max_windows)?;
            writer.put_u16(*event_capacity)?;
            writer.put_u16(0)?;
            writer.put_u32(*server_generation)?;
            WIRE_STATUS_OK
        }
        WireReply::Window(geometry) => {
            writer.put_u32(geometry.window_index)?;
            writer.put_u32(geometry.window_generation)?;
            writer.put_u32(geometry.surface_token)?;
            writer.put_u32(geometry.surface_generation)?;
            writer.put_u8(geometry.write_buffer)?;
            writer.put_u8(u8::from(geometry.mapped))?;
            writer.put_u16(0)?;
            writer.put_i32(geometry.outer_x)?;
            writer.put_i32(geometry.outer_y)?;
            writer.put_u32(geometry.outer_width)?;
            writer.put_u32(geometry.outer_height)?;
            writer.put_i32(geometry.content_x)?;
            writer.put_i32(geometry.content_y)?;
            writer.put_u32(geometry.content_width)?;
            writer.put_u32(geometry.content_height)?;
            WIRE_STATUS_OK
        }
        WireReply::Ack { value } => {
            writer.put_u32(*value)?;
            WIRE_STATUS_OK
        }
        WireReply::PollEvents { count, events } => {
            if *count as usize > WIRE_MAX_EVENTS_PER_POLL {
                return Err(WireError::InvalidField);
            }
            writer.put_u16(*count)?;
            writer.put_u16(0)?;
            for event in events.iter().take(*count as usize) {
                let event = event.as_ref().ok_or(WireError::InvalidField)?;
                encode_event_into(event, &mut writer)?;
            }
            WIRE_STATUS_OK
        }
        WireReply::AccessibilitySnapshot(snapshot) => {
            if snapshot.title_len as usize > WIRE_TITLE_BYTES {
                return Err(WireError::InvalidField);
            }
            writer.put_u32(snapshot.window_index)?;
            writer.put_u32(snapshot.window_generation)?;
            writer.put_u16(snapshot.role)?;
            writer.put_u16(u16::from(snapshot.focused))?;
            writer.put_u16(snapshot.title_len)?;
            writer.put_u16(snapshot.actions)?;
            writer.put_u16(snapshot.node_count)?;
            writer.put_u16(0)?;
            writer.put_bytes(&snapshot.title)?;
            writer.put_i32(snapshot.outer_x)?;
            writer.put_i32(snapshot.outer_y)?;
            writer.put_u32(snapshot.outer_width)?;
            writer.put_u32(snapshot.outer_height)?;
            writer.put_i32(snapshot.content_x)?;
            writer.put_i32(snapshot.content_y)?;
            writer.put_u32(snapshot.content_width)?;
            writer.put_u32(snapshot.content_height)?;
            WIRE_STATUS_OK
        }
    };
    writer.finish_header(opcode, status, sequence, client_id)
}

/// Decodes one reply record.
pub fn decode_reply(bytes: &[u8]) -> Result<(WireHeader, WireReply), WireError> {
    let (header, mut reader) = decode_header(bytes)?;
    if header.status != WIRE_STATUS_OK {
        reader.finish()?;
        if header.status <= 0 {
            return Err(WireError::InvalidField);
        }
        return Ok((
            header,
            WireReply::Error {
                status: header.status,
            },
        ));
    }
    let reply = match header.opcode {
        OP_HELLO => {
            let display_width = reader.get_u32()?;
            let display_height = reader.get_u32()?;
            let protocol_version = reader.get_u16()?;
            let max_windows = reader.get_u16()?;
            let event_capacity = reader.get_u16()?;
            let reserved = reader.get_u16()?;
            let server_generation = reader.get_u32()?;
            if reserved != 0 || protocol_version != WIRE_VERSION || max_windows == 0 {
                return Err(WireError::InvalidField);
            }
            WireReply::Hello {
                display_width,
                display_height,
                protocol_version,
                max_windows,
                event_capacity,
                server_generation,
            }
        }
        OP_CREATE_WINDOW | OP_MAP_WINDOW | OP_UNMAP_WINDOW => {
            let window_index = reader.get_u32()?;
            let window_generation = reader.get_u32()?;
            let surface_token = reader.get_u32()?;
            let surface_generation = reader.get_u32()?;
            let write_buffer = reader.get_u8()?;
            let mapped = reader.get_u8()?;
            let reserved = reader.get_u16()?;
            if write_buffer > 1 || mapped > 1 || reserved != 0 || window_generation == 0 {
                return Err(WireError::InvalidField);
            }
            let geometry = WireWindowGeometry {
                window_index,
                window_generation,
                surface_token,
                surface_generation,
                write_buffer,
                mapped: mapped == 1,
                outer_x: reader.get_i32()?,
                outer_y: reader.get_i32()?,
                outer_width: reader.get_u32()?,
                outer_height: reader.get_u32()?,
                content_x: reader.get_i32()?,
                content_y: reader.get_i32()?,
                content_width: reader.get_u32()?,
                content_height: reader.get_u32()?,
            };
            WireReply::Window(geometry)
        }
        OP_RESIZE_WINDOW
        | OP_CONFIGURE_ACK
        | OP_COMMIT_FRAME
        | OP_DESTROY_WINDOW
        | OP_FOCUS_WINDOW
        | OP_FOCUS_CYCLE
        | OP_ACCESSIBILITY_ACTION
        | OP_SET_SCALE => WireReply::Ack {
            value: reader.get_u32()?,
        },
        OP_POLL_EVENTS => {
            let count = reader.get_u16()?;
            let reserved = reader.get_u16()?;
            if count as usize > WIRE_MAX_EVENTS_PER_POLL || reserved != 0 {
                return Err(WireError::InvalidField);
            }
            let mut events = [None; WIRE_MAX_EVENTS_PER_POLL];
            for slot in events.iter_mut().take(count as usize) {
                *slot = Some(decode_event(&mut reader)?);
            }
            WireReply::PollEvents { count, events }
        }
        OP_ACCESSIBILITY_SNAPSHOT => {
            let window_index = reader.get_u32()?;
            let window_generation = reader.get_u32()?;
            let role = reader.get_u16()?;
            let focused = reader.get_u16()?;
            let title_len = reader.get_u16()?;
            let actions = reader.get_u16()?;
            let node_count = reader.get_u16()?;
            let reserved = reader.get_u16()?;
            if focused > 1 || reserved != 0 || title_len as usize > WIRE_TITLE_BYTES {
                return Err(WireError::InvalidField);
            }
            let title_bytes = reader.get_bytes(WIRE_TITLE_BYTES)?;
            let mut title = [0u8; WIRE_TITLE_BYTES];
            title.copy_from_slice(title_bytes);
            let snapshot = WireAccessibilitySnapshot {
                window_index,
                window_generation,
                role,
                focused: focused == 1,
                title_len,
                actions,
                node_count,
                title,
                outer_x: reader.get_i32()?,
                outer_y: reader.get_i32()?,
                outer_width: reader.get_u32()?,
                outer_height: reader.get_u32()?,
                content_x: reader.get_i32()?,
                content_y: reader.get_i32()?,
                content_width: reader.get_u32()?,
                content_height: reader.get_u32()?,
            };
            WireReply::AccessibilitySnapshot(snapshot)
        }
        _ => return Err(WireError::UnknownOpcode),
    };
    reader.finish()?;
    Ok((header, reply))
}

/// Convenience helper used by the server to encode an event-returning poll
/// reply.
pub fn poll_events_reply(events: &[WireEvent]) -> Result<WireReply, WireError> {
    if events.len() > WIRE_MAX_EVENTS_PER_POLL {
        return Err(WireError::TooLarge);
    }
    let mut slots = [None; WIRE_MAX_EVENTS_PER_POLL];
    for (index, event) in events.iter().enumerate() {
        slots[index] = Some(*event);
    }
    Ok(WireReply::PollEvents {
        count: events.len() as u16,
        events: slots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::MAX_DAMAGE_RECTS;

    fn roundtrip(request: WireRequest, sequence: u32) {
        let mut encoded = [0u8; WIRE_MAX_RECORD_BYTES];
        let len = encode_request(sequence, 3, &request, &mut encoded).unwrap();
        assert!(len <= WIRE_MAX_RECORD_BYTES);
        let (header, decoded) = decode_request(&encoded[..len]).unwrap();
        assert_eq!(header.sequence, sequence);
        assert_eq!(header.client_id, 3);
        assert_eq!(header.opcode, request.opcode());
        assert_eq!(decoded, request);
    }

    #[test]
    fn all_requests_round_trip_within_512_bytes() {
        roundtrip(
            WireRequest::Hello {
                protocol_version: WIRE_VERSION,
                client_kind: 1,
                flags: 0,
            },
            1,
        );
        let mut title = [0u8; WIRE_TITLE_BYTES];
        title[..5].copy_from_slice(b"Tests");
        roundtrip(
            WireRequest::CreateWindow {
                role: WIRE_ROLE_APPLICATION,
                title_len: 5,
                flags: 0,
                content_width: 320,
                content_height: 240,
                initial_x: 10,
                initial_y: 20,
                title,
            },
            2,
        );
        roundtrip(
            WireRequest::MapWindow {
                window_index: 0,
                window_generation: 1,
            },
            3,
        );
        roundtrip(
            WireRequest::UnmapWindow {
                window_index: 0,
                window_generation: 1,
            },
            4,
        );
        roundtrip(
            WireRequest::ResizeWindow {
                window_index: 0,
                window_generation: 1,
                content_width: 400,
                content_height: 300,
            },
            5,
        );
        roundtrip(
            WireRequest::ConfigureAck {
                window_index: 0,
                window_generation: 1,
                serial: 1,
                content_width: 400,
                content_height: 300,
            },
            6,
        );
        let mut damage = [WireDamageRect::default(); MAX_DAMAGE_RECTS];
        damage[0] = WireDamageRect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        roundtrip(
            WireRequest::CommitFrame {
                window_index: 0,
                window_generation: 1,
                surface_token: 7,
                sequence: 9,
                damage_count: 1,
                damage,
            },
            7,
        );
        roundtrip(
            WireRequest::DestroyWindow {
                window_index: 0,
                window_generation: 1,
            },
            8,
        );
        roundtrip(
            WireRequest::FocusWindow {
                window_index: 0,
                window_generation: 1,
            },
            9,
        );
        roundtrip(WireRequest::FocusCycle { forward: 1 }, 10);
        roundtrip(WireRequest::PollEvents { max_events: 4 }, 11);
        roundtrip(
            WireRequest::AccessibilitySnapshot {
                window_index: 0,
                window_generation: 1,
            },
            12,
        );
        roundtrip(
            WireRequest::AccessibilityAction {
                window_index: 0,
                window_generation: 1,
                action: WIRE_A11Y_CLOSE,
            },
            13,
        );
        roundtrip(
            WireRequest::SetScale {
                window_index: 0,
                window_generation: 1,
                percent: 125,
            },
            14,
        );
    }

    #[test]
    fn malformed_requests_are_rejected_without_panicking() {
        assert_eq!(decode_request(&[]), Err(WireError::Truncated));
        let mut raw = [0u8; WIRE_MAX_RECORD_BYTES];
        let len = encode_request(1, 1, &WireRequest::FocusCycle { forward: 1 }, &mut raw).unwrap();
        assert_eq!(
            decode_request(&raw[..len - 1]),
            Err(WireError::InvalidLength)
        );
        let mut bad_magic = raw;
        bad_magic[0] ^= 0xff;
        assert_eq!(decode_request(&bad_magic[..len]), Err(WireError::BadMagic));
        let mut bad_version = raw;
        bad_version[4] = 99;
        assert_eq!(
            decode_request(&bad_version[..len]),
            Err(WireError::UnsupportedVersion)
        );
        let mut bad_opcode = raw;
        bad_opcode[6] = 0xff;
        assert_eq!(
            decode_request(&bad_opcode[..len]),
            Err(WireError::UnknownOpcode)
        );
        let mut oversized = [0u8; WIRE_MAX_RECORD_BYTES + 1];
        assert_eq!(
            encode_request(
                1,
                1,
                &WireRequest::FocusCycle { forward: 1 },
                &mut oversized[..WIRE_HEADER_BYTES + 1]
            ),
            Err(WireError::TooLarge)
        );
    }

    #[test]
    fn event_roundtrip_all_variants() {
        let events = [
            WireEvent::Mapped {
                window_index: 1,
                window_generation: 2,
                width: 320,
                height: 240,
            },
            WireEvent::Unmapped {
                window_index: 1,
                window_generation: 2,
            },
            WireEvent::Configure {
                window_index: 1,
                window_generation: 2,
                serial: 3,
                width: 400,
                height: 300,
            },
            WireEvent::ResizeAck {
                window_index: 1,
                window_generation: 2,
                serial: 3,
                width: 400,
                height: 300,
            },
            WireEvent::Focused {
                window_index: 1,
                window_generation: 2,
                focused: true,
            },
            WireEvent::CloseRequested {
                window_index: 1,
                window_generation: 2,
            },
            WireEvent::FrameCommitted {
                window_index: 1,
                window_generation: 2,
                sequence: 5,
            },
            WireEvent::ScaleChanged {
                window_index: 1,
                window_generation: 2,
                percent: 125,
            },
            WireEvent::SurfaceRevoked {
                window_index: 1,
                window_generation: 2,
            },
            WireEvent::Key {
                window_index: 1,
                window_generation: 2,
                key: key_to_code(Key::Letter(0)),
                modifiers: modifiers_to_bits(Modifiers::shift()),
            },
            WireEvent::Pointer {
                window_index: 1,
                window_generation: 2,
                kind: POINTER_KIND_MOVE,
                button: pointer_button_code(Some(PointerButton::Primary)),
                x: 42,
                y: -7,
                scroll: 0,
            },
            WireEvent::SystemShortcut {
                action: shortcut_code(ShortcutAction::OpenTerminal),
                window_index: 1,
                window_generation: 2,
            },
            WireEvent::Credential {
                key: key_to_code(Key::Enter),
                modifiers: 0,
            },
        ];
        for event in events {
            let mut bytes = [0u8; WIRE_EVENT_BYTES];
            encode_event(&event, &mut bytes).unwrap();
            assert_eq!(decode_event_record(&bytes).unwrap(), event);
        }
    }

    #[test]
    fn key_and_modifier_decoding_is_inverse_and_bounded() {
        for key in [
            Key::Tab,
            Key::Enter,
            Key::Space,
            Key::Escape,
            Key::Backspace,
            Key::Delete,
            Key::ArrowUp,
            Key::Letter(25),
            Key::Digit(9),
            Key::Punctuation(PunctuationKey::Slash),
            Key::Function(12),
        ] {
            assert_eq!(key_from_code(key_to_code(key)), Some(key));
        }
        assert_eq!(key_from_code(0xFFFF), None);
        let modifiers = Modifiers {
            shift: true,
            ctrl: true,
            alt: false,
            meta: true,
            caps_lock: true,
        };
        assert_eq!(modifiers_from_bits(modifiers_to_bits(modifiers)), modifiers);
    }

    #[test]
    fn reply_roundtrip_and_error_reply() {
        let mut out = [0u8; WIRE_MAX_RECORD_BYTES];
        let reply = WireReply::Hello {
            display_width: 1024,
            display_height: 768,
            protocol_version: WIRE_VERSION,
            max_windows: 4,
            event_capacity: 32,
            server_generation: 7,
        };
        let len = encode_reply(9, 2, OP_HELLO, &reply, &mut out).unwrap();
        let (header, decoded) = decode_reply(&out[..len]).unwrap();
        assert_eq!(header.sequence, 9);
        assert_eq!(decoded, reply);

        let events = [
            WireEvent::Key {
                window_index: 0,
                window_generation: 1,
                key: key_to_code(Key::Letter(2)),
                modifiers: 0,
            },
            WireEvent::CloseRequested {
                window_index: 0,
                window_generation: 2,
            },
        ];
        let poll = poll_events_reply(&events).unwrap();
        let len = encode_reply(10, 2, OP_POLL_EVENTS, &poll, &mut out).unwrap();
        let (_, decoded) = decode_reply(&out[..len]).unwrap();
        assert_eq!(decoded, poll);

        let error = WireReply::Error {
            status: WIRE_STATUS_PERMISSION,
        };
        let len = encode_reply(11, 2, OP_FOCUS_WINDOW, &error, &mut out).unwrap();
        let (header, decoded) = decode_reply(&out[..len]).unwrap();
        assert_eq!(header.status, WIRE_STATUS_PERMISSION);
        assert_eq!(decoded, error);
    }

    #[test]
    fn invalid_fields_are_rejected() {
        let mut raw = [0u8; WIRE_MAX_RECORD_BYTES];
        let len =
            encode_request(1, 1, &WireRequest::PollEvents { max_events: 4 }, &mut raw).unwrap();
        raw[WIRE_HEADER_BYTES] = 0;
        raw[WIRE_HEADER_BYTES + 1] = 0;
        assert_eq!(decode_request(&raw[..len]), Err(WireError::InvalidField));
        let len = encode_request(
            1,
            1,
            &WireRequest::CreateWindow {
                role: WIRE_ROLE_APPLICATION,
                title_len: 1,
                flags: 0,
                content_width: 100,
                content_height: 100,
                initial_x: 0,
                initial_y: 0,
                title: [0u8; WIRE_TITLE_BYTES],
            },
            &mut raw,
        )
        .unwrap();
        assert_eq!(decode_request(&raw[..len]), Err(WireError::InvalidField));
    }
}
