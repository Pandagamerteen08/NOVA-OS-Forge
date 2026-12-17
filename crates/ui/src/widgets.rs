//! Bounded widget models and neutral window decorations.

use crate::geometry::{Point, Rect};
use crate::strings::StringKey;
use crate::{UiError, validate_utf8_boundary};

/// Alias used by widget callers.
pub type WidgetError = UiError;

/// Capacity of a bounded text field buffer in bytes.
pub const TEXT_BUFFER_CAPACITY: usize = 128;

/// A UTF-8 text buffer with a fixed byte capacity.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct TextBuffer {
    bytes: [u8; TEXT_BUFFER_CAPACITY],
    len: usize,
}

impl Default for TextBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl TextBuffer {
    pub const fn new() -> Self {
        Self {
            bytes: [0; TEXT_BUFFER_CAPACITY],
            len: 0,
        }
    }

    pub fn from_text(text: &str) -> Result<Self, UiError> {
        let mut buffer = Self::new();
        buffer.insert_str(text)?;
        Ok(buffer)
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn clear(&mut self) {
        self.bytes = [0; TEXT_BUFFER_CAPACITY];
        self.len = 0;
    }

    /// Appends text after validating UTF-8 boundaries and buffer capacity.
    pub fn insert_str(&mut self, text: &str) -> Result<(), UiError> {
        let validated = validate_utf8_boundary(text.as_bytes())?;
        let end = self
            .len
            .checked_add(validated.len())
            .ok_or(UiError::Capacity)?;
        if end > TEXT_BUFFER_CAPACITY {
            return Err(UiError::Capacity);
        }
        self.bytes[self.len..end].copy_from_slice(validated.as_bytes());
        self.len = end;
        Ok(())
    }

    /// Removes the last Unicode scalar value.
    pub fn backspace(&mut self) -> bool {
        let Some(character) = self.as_str().chars().next_back() else {
            return false;
        };
        self.len = self
            .len
            .saturating_sub(character.len_utf8())
            .min(TEXT_BUFFER_CAPACITY);
        for byte in &mut self.bytes[self.len..] {
            *byte = 0;
        }
        true
    }
}

impl core::fmt::Debug for TextBuffer {
    fn fmt(&self, formatter: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        formatter
            .debug_tuple("TextBuffer")
            .field(&self.as_str())
            .finish()
    }
}

/// One label model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Label {
    pub rect: Rect,
    pub text_key: StringKey,
}

/// Visual emphasis for a button. This is not a final theme.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonKind {
    Standard,
    Primary,
    Destructive,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Button {
    pub rect: Rect,
    pub label_key: StringKey,
    pub kind: ButtonKind,
    pub enabled: bool,
}

impl Button {
    pub const fn new(rect: Rect, label_key: StringKey, kind: ButtonKind) -> Self {
        Self {
            rect,
            label_key,
            kind,
            enabled: true,
        }
    }

    pub fn activate(&self) -> Result<(), UiError> {
        if self.enabled {
            Ok(())
        } else {
            Err(UiError::Disabled)
        }
    }

    pub const fn is_primary(&self) -> bool {
        matches!(self.kind, ButtonKind::Primary)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ListItem {
    pub rect: Rect,
    pub label_key: StringKey,
    pub selected: bool,
    pub enabled: bool,
}

impl ListItem {
    pub const fn new(rect: Rect, label_key: StringKey) -> Self {
        Self {
            rect,
            label_key,
            selected: false,
            enabled: true,
        }
    }
}

/// Text-input composition protocol event. This is an interoperability model,
/// not an input-method engine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompositionEvent<'a> {
    Start,
    Update(&'a str),
    Commit(&'a str),
    Cancel,
}

/// A bounded single-line text field model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextField {
    pub rect: Rect,
    pub placeholder_key: StringKey,
    pub max_len: usize,
    buffer: TextBuffer,
    composing: bool,
    secure: bool,
}

impl TextField {
    pub fn new(rect: Rect, placeholder_key: StringKey, max_len: usize) -> Self {
        Self {
            rect,
            placeholder_key,
            max_len: max_len.min(TEXT_BUFFER_CAPACITY),
            buffer: TextBuffer::new(),
            composing: false,
            secure: false,
        }
    }

    pub const fn with_secure(mut self, secure: bool) -> Self {
        self.secure = secure;
        self
    }

    pub fn value(&self) -> &str {
        self.buffer.as_str()
    }

    pub const fn is_composing(&self) -> bool {
        self.composing
    }

    pub const fn is_secure(&self) -> bool {
        self.secure
    }

    pub fn clear(&mut self) {
        self.buffer.clear();
        self.composing = false;
    }

    pub fn insert_text(&mut self, text: &str) -> Result<(), UiError> {
        let validated = validate_utf8_boundary(text.as_bytes())?;
        let end = self
            .buffer
            .len()
            .checked_add(validated.len())
            .ok_or(UiError::Capacity)?;
        if end > self.max_len {
            return Err(UiError::Capacity);
        }
        self.buffer.insert_str(validated)
    }

    pub fn backspace(&mut self) -> bool {
        self.buffer.backspace()
    }

    /// Applies a composition protocol event. Updates are validated but are not
    /// inserted into the document until Commit; Cancel discards them.
    pub fn apply_composition(&mut self, event: CompositionEvent<'_>) -> Result<(), UiError> {
        match event {
            CompositionEvent::Start => {
                if self.composing {
                    return Err(UiError::InvalidArgument);
                }
                self.composing = true;
                Ok(())
            }
            CompositionEvent::Update(text) => {
                if !self.composing {
                    return Err(UiError::InvalidArgument);
                }
                let _ = validate_utf8_boundary(text.as_bytes())?;
                Ok(())
            }
            CompositionEvent::Commit(text) => {
                if !self.composing {
                    return Err(UiError::InvalidArgument);
                }
                let result = self.insert_text(text);
                self.composing = false;
                result
            }
            CompositionEvent::Cancel => {
                self.composing = false;
                Ok(())
            }
        }
    }
}

/// Dialog geometry and semantics metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DialogModel {
    pub rect: Rect,
    pub title_key: StringKey,
    pub modal: bool,
}

impl DialogModel {
    pub const fn new(rect: Rect, title_key: StringKey, modal: bool) -> Self {
        Self {
            rect,
            title_key,
            modal,
        }
    }
}

/// Geometry constants for neutral window-manager decorations.
pub const TITLE_BAR_HEIGHT: u32 = 28;
pub const CLOSE_BUTTON_WIDTH: u32 = 32;
pub const RESIZE_CORNER_SIZE: u32 = 14;
pub const BORDER_WIDTH: u32 = 1;

/// Neutral window frame owned by the window manager, not the application.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowFrame {
    pub rect: Rect,
    pub title_key: StringKey,
    pub has_close: bool,
    pub has_resize: bool,
}

/// Hit regions of a neutral window frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowHit {
    Client,
    TitleBar,
    Close,
    ResizeCorner,
    Border,
}

impl WindowHit {
    pub const fn is_client(self) -> bool {
        matches!(self, Self::Client)
    }
}

impl WindowFrame {
    pub const fn new(rect: Rect, title_key: StringKey) -> Self {
        Self {
            rect,
            title_key,
            has_close: true,
            has_resize: true,
        }
    }

    pub fn close_rect(&self) -> Option<Rect> {
        if !self.has_close || self.rect.width < CLOSE_BUTTON_WIDTH {
            return None;
        }
        let height = TITLE_BAR_HEIGHT.min(self.rect.height);
        if height == 0 {
            return None;
        }
        let x = self.rect.right() - i64::from(CLOSE_BUTTON_WIDTH);
        let Ok(x) = i32::try_from(x) else {
            return None;
        };
        Some(Rect::new(x, self.rect.y, CLOSE_BUTTON_WIDTH, height))
    }

    pub fn resize_rect(&self) -> Option<Rect> {
        if !self.has_resize
            || self.rect.width < RESIZE_CORNER_SIZE
            || self.rect.height < RESIZE_CORNER_SIZE
        {
            return None;
        }
        let x = self.rect.right() - i64::from(RESIZE_CORNER_SIZE);
        let y = self.rect.bottom() - i64::from(RESIZE_CORNER_SIZE);
        let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else {
            return None;
        };
        Some(Rect::new(x, y, RESIZE_CORNER_SIZE, RESIZE_CORNER_SIZE))
    }

    /// Client rectangle inside the title bar and borders.
    pub fn client_rect(&self) -> Rect {
        if self.rect.is_empty() {
            return Rect::empty();
        }
        let top = TITLE_BAR_HEIGHT.min(self.rect.height);
        let height = self.rect.height - top;
        let width = self
            .rect
            .width
            .saturating_sub(BORDER_WIDTH.saturating_mul(2));
        let horizontal = BORDER_WIDTH.saturating_mul(2);
        let height = height.saturating_sub(BORDER_WIDTH);
        if width == 0 || height == 0 {
            return Rect::empty();
        }
        let x = self.rect.x.saturating_add(BORDER_WIDTH as i32);
        let y = self.rect.y.saturating_add(top as i32);
        let _ = horizontal;
        Rect::new(x, y, width, height)
    }

    /// Classifies a pointer position against neutral frame hit targets.
    pub fn hit_test(&self, point: Point) -> Option<WindowHit> {
        if !self.rect.contains(point) {
            return None;
        }
        if self.close_rect().is_some_and(|rect| rect.contains(point)) {
            return Some(WindowHit::Close);
        }
        if self.resize_rect().is_some_and(|rect| rect.contains(point)) {
            return Some(WindowHit::ResizeCorner);
        }
        let title_limit = self.rect.y.saturating_add(TITLE_BAR_HEIGHT as i32);
        if point.y < title_limit {
            return Some(WindowHit::TitleBar);
        }
        let border = BORDER_WIDTH as i32;
        if point.x < self.rect.x.saturating_add(border)
            || point.x >= self.rect.right().saturating_sub(i64::from(border)) as i32
            || point.y < self.rect.y.saturating_add(border)
            || i64::from(point.y) >= self.rect.bottom() - i64::from(border)
        {
            return Some(WindowHit::Border);
        }
        Some(WindowHit::Client)
    }

    pub fn close_hit_test(&self, point: Point) -> bool {
        self.close_rect().is_some_and(|rect| rect.contains(point))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_buffer_handles_utf8_and_bounded_capacity() {
        let mut buffer = TextBuffer::new();
        buffer.insert_str("NOVA café").unwrap();
        assert_eq!(buffer.as_str(), "NOVA café");
        assert!(buffer.backspace());
        assert_eq!(buffer.as_str(), "NOVA caf");
        buffer.insert_str("é").unwrap();
        assert_eq!(buffer.as_str(), "NOVA café");
        buffer.clear();
        assert!(buffer.is_empty());
        assert!(!buffer.backspace());
    }

    #[test]
    fn text_buffer_rejects_overflow_and_control_characters() {
        let long = "a".repeat(TEXT_BUFFER_CAPACITY + 1);
        assert_eq!(TextBuffer::from_text(&long), Err(UiError::Capacity));
        assert_eq!(
            TextBuffer::from_text("bad\u{202e}text"),
            Err(UiError::InvalidArgument)
        );
        assert_eq!(
            TextBuffer::from_text("bad\u{0}text"),
            Err(UiError::InvalidArgument)
        );
    }

    #[test]
    fn text_field_enforces_max_len_and_backspace() {
        let mut field = TextField::new(Rect::new(0, 0, 100, 24), StringKey::Search, 6);
        field.insert_text("abc").unwrap();
        assert_eq!(field.value(), "abc");
        assert_eq!(field.insert_text("defg"), Err(UiError::Capacity));
        assert_eq!(field.value(), "abc");
        assert!(field.backspace());
        assert_eq!(field.value(), "ab");
        field.insert_text("c").unwrap();
        assert_eq!(field.value(), "abc");
    }

    #[test]
    fn composition_protocol_commits_only_on_commit() {
        let mut field = TextField::new(Rect::new(0, 0, 100, 24), StringKey::Search, 32);
        assert_eq!(
            field.apply_composition(CompositionEvent::Update("x")),
            Err(UiError::InvalidArgument)
        );
        field.apply_composition(CompositionEvent::Start).unwrap();
        assert!(field.is_composing());
        assert_eq!(
            field.apply_composition(CompositionEvent::Start),
            Err(UiError::InvalidArgument)
        );
        field
            .apply_composition(CompositionEvent::Update("に"))
            .unwrap();
        assert_eq!(field.value(), "");
        field.apply_composition(CompositionEvent::Cancel).unwrap();
        assert!(!field.is_composing());
        assert_eq!(field.value(), "");
        field.apply_composition(CompositionEvent::Start).unwrap();
        field
            .apply_composition(CompositionEvent::Commit("ほ"))
            .unwrap();
        assert!(!field.is_composing());
        assert_eq!(field.value(), "ほ");
    }

    #[test]
    fn secure_text_field_is_marked() {
        let field =
            TextField::new(Rect::new(0, 0, 10, 10), StringKey::Password, 16).with_secure(true);
        assert!(field.is_secure());
    }

    #[test]
    fn disabled_button_rejects_activation() {
        let mut button = Button::new(
            Rect::new(0, 0, 80, 30),
            StringKey::Next,
            ButtonKind::Primary,
        );
        assert!(button.is_primary());
        assert_eq!(button.activate(), Ok(()));
        button.enabled = false;
        assert_eq!(button.activate(), Err(UiError::Disabled));
    }

    #[test]
    fn window_frame_hit_testing_covers_controls_and_client_area() {
        let frame = WindowFrame::new(Rect::new(100, 100, 400, 300), StringKey::Ok);
        assert_eq!(
            frame.hit_test(Point::new(102, 102)),
            Some(WindowHit::TitleBar)
        );
        assert_eq!(frame.hit_test(Point::new(490, 110)), Some(WindowHit::Close));
        assert_eq!(
            frame.hit_test(Point::new(495, 395)),
            Some(WindowHit::ResizeCorner)
        );
        assert_eq!(
            frame.hit_test(Point::new(100, 250)),
            Some(WindowHit::Border)
        );
        assert_eq!(
            frame.hit_test(Point::new(200, 200)),
            Some(WindowHit::Client)
        );
        assert_eq!(frame.hit_test(Point::new(50, 50)), None);
        assert!(frame.close_hit_test(Point::new(486, 105)));
        assert!(!frame.close_hit_test(Point::new(200, 200)));
    }

    #[test]
    fn window_frame_close_and_resize_controls_can_be_disabled() {
        let mut frame = WindowFrame::new(Rect::new(0, 0, 100, 100), StringKey::Ok);
        frame.has_close = false;
        frame.has_resize = false;
        assert_eq!(frame.close_rect(), None);
        assert_eq!(frame.resize_rect(), None);
        assert_eq!(frame.hit_test(Point::new(95, 5)), Some(WindowHit::TitleBar));
    }

    #[test]
    fn client_rect_excludes_title_bar_and_borders() {
        let frame = WindowFrame::new(Rect::new(10, 20, 200, 100), StringKey::Window);
        let client = frame.client_rect();
        assert_eq!(client, Rect::new(11, 48, 198, 71));
        assert!(client.clip(frame.rect) == client);
        let tiny = WindowFrame::new(Rect::new(0, 0, 20, 20), StringKey::Window);
        assert_eq!(tiny.client_rect(), Rect::empty());
    }
}
