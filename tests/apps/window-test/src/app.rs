//! Two-window test application state machine.

use nova_compositor::wire::{WireEvent, WireWindowGeometry};
use nova_userland_ui::{
    ButtonModel, Canvas, KeyInput, POINTER_DOWN, POINTER_SCROLL, POINTER_UP, Point, Rect, Scaling,
    SemanticRole, SemanticTreeBuilder, TextFieldModel, Theme, decode_key_input,
    decode_pointer_input, draw_button, draw_text_field,
};

/// Number of live test windows.
pub const WINDOW_COUNT: usize = 2;
/// Semantic control id for the primary action button.
pub const BUTTON_PRIMARY: u16 = 1;
/// Semantic control id for the focus-switch button.
pub const BUTTON_SECONDARY: u16 = 2;
/// Semantic control id for the text field.
pub const TEXT_FIELD: u16 = 3;
/// Semantic control id for the timer status label.
pub const TIMER_STATUS: u16 = 4;

const MAX_TEXT_BYTES: usize = 48;
const BUTTON_PRIMARY_RECT: Rect = Rect::new(16, 44, 120, 28);
const BUTTON_SECONDARY_RECT: Rect = Rect::new(16, 80, 120, 28);
const TEXT_FIELD_RECT: Rect = Rect::new(16, 120, 220, 26);
const STATUS_RECT: Rect = Rect::new(16, 160, 220, 24);

/// One window's complete client-side state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowState {
    pub index: u32,
    pub generation: u32,
    pub surface_token: u32,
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
    pub sequence: u32,
    pub pending_ack: Option<(u32, u32, u32)>,
    pub base_color: u32,
    pub accent_color: u32,
    pub clicks: u32,
    pub wheel_total: i32,
    pub timer_ticks: u32,
    pub timer_running: bool,
    pub button_active: bool,
    pub focused: bool,
    pub text_focused: bool,
    pub text: [u8; MAX_TEXT_BYTES],
    pub text_len: usize,
    pub dirty: bool,
    pub closed: bool,
}

impl WindowState {
    pub const fn new(index: u32, base_color: u32, accent_color: u32) -> Self {
        Self {
            index,
            generation: 0,
            surface_token: 0,
            write_buffer: 0,
            mapped: false,
            outer_x: 0,
            outer_y: 0,
            outer_width: 0,
            outer_height: 0,
            content_x: 0,
            content_y: 0,
            content_width: 0,
            content_height: 0,
            sequence: 0,
            pending_ack: None,
            base_color,
            accent_color,
            clicks: 0,
            wheel_total: 0,
            timer_ticks: 0,
            timer_running: true,
            button_active: false,
            focused: false,
            text_focused: false,
            text: [0; MAX_TEXT_BYTES],
            text_len: 0,
            dirty: true,
            closed: false,
        }
    }

    pub fn text(&self) -> &str {
        core::str::from_utf8(&self.text[..self.text_len]).unwrap_or("")
    }

    fn insert_char(&mut self, character: char) -> bool {
        if !character.is_ascii_graphic() && character != ' ' {
            return false;
        }
        if self.text_len >= MAX_TEXT_BYTES {
            return false;
        }
        self.text[self.text_len] = character as u8;
        self.text_len += 1;
        self.dirty = true;
        true
    }

    fn backspace(&mut self) -> bool {
        if self.text_len == 0 {
            return false;
        }
        self.text_len -= 1;
        self.text[self.text_len] = 0;
        self.dirty = true;
        true
    }

    /// Applies a create/map/configure geometry reply.
    pub fn apply_geometry(&mut self, geometry: &WireWindowGeometry) {
        if geometry.window_index != self.index {
            return;
        }
        self.generation = geometry.window_generation;
        self.surface_token = geometry.surface_token;
        self.write_buffer = geometry.write_buffer;
        self.mapped = geometry.mapped;
        self.outer_x = geometry.outer_x;
        self.outer_y = geometry.outer_y;
        self.outer_width = geometry.outer_width;
        self.outer_height = geometry.outer_height;
        self.content_x = geometry.content_x;
        self.content_y = geometry.content_y;
        self.content_width = geometry.content_width;
        self.content_height = geometry.content_height;
        self.dirty = true;
    }

    /// Renders the window content into an exact-size XRGB8888 buffer. Returns
    /// `false` if the buffer dimensions do not match the current content size.
    pub fn render(&self, pixels: &mut [u32], scaling: Scaling) -> bool {
        let width = self.content_width;
        let height = self.content_height;
        let Some(mut canvas) = Canvas::new(pixels, width, height) else {
            return false;
        };
        let theme = Theme::DARK;
        canvas.clear(theme.window);
        let accent_bar = Rect::new(0, 0, width, 28);
        canvas.fill_rect(accent_bar, self.accent_color);

        let title = match self.index {
            0 => "NOVA Window One",
            _ => "NOVA Window Two",
        };
        let scale = scaling.text_pixel_scale();
        canvas.draw_text(12, 6, title, theme.text, 1);
        canvas.draw_text(
            12,
            30,
            if self.focused {
                "focused"
            } else {
                "background"
            },
            if self.focused {
                self.accent_color
            } else {
                theme.text_muted
            },
            1,
        );

        let primary_rect = BUTTON_PRIMARY_RECT;
        draw_button(
            &mut canvas,
            &ButtonModel {
                rect: primary_rect,
                label: if self.button_active {
                    "Clicked!"
                } else {
                    "Action"
                },
                active: self.button_active,
                danger: false,
            },
            &theme,
            self.focused && !self.text_focused,
        );
        let secondary_rect = BUTTON_SECONDARY_RECT;
        draw_button(
            &mut canvas,
            &ButtonModel {
                rect: secondary_rect,
                label: "Other window",
                active: false,
                danger: false,
            },
            &theme,
            false,
        );

        let mut field = TextFieldModel::new(TEXT_FIELD_RECT, "Type here");
        field.len = self.text_len;
        field.text[..self.text_len].copy_from_slice(&self.text[..self.text_len]);
        draw_text_field(&mut canvas, &field, &theme, self.text_focused);

        canvas.fill_rect(STATUS_RECT, theme.background);
        let mut status = [0u8; 64];
        let mut status_len = 0usize;
        append(&mut status, &mut status_len, "timer ");
        append_number(&mut status, &mut status_len, self.timer_ticks as u64);
        append(&mut status, &mut status_len, "  clicks ");
        append_number(&mut status, &mut status_len, self.clicks as u64);
        append(&mut status, &mut status_len, "  wheel ");
        append_signed(&mut status, &mut status_len, self.wheel_total as i64);
        if let Ok(status_text) = core::str::from_utf8(&status[..status_len]) {
            canvas.draw_text(
                STATUS_RECT.x + 4,
                STATUS_RECT.y + 4,
                status_text,
                theme.text,
                scale,
            );
        }

        canvas.fill_rect(
            Rect::new(
                8,
                height.saturating_sub(8) as i32,
                width.saturating_sub(16),
                2,
            ),
            self.base_color,
        );
        true
    }

    /// Builds the semantic accessibility tree for this window.
    pub fn semantic_tree(&self) -> SemanticTreeBuilder {
        let mut tree = SemanticTreeBuilder::new();
        let window = tree
            .add(
                None,
                SemanticRole::Window,
                match self.index {
                    0 => "NOVA Window One",
                    _ => "NOVA Window Two",
                },
                Rect::new(0, 0, self.content_width, self.content_height),
                self.focused,
                0x05,
            )
            .unwrap_or(0);
        let _ = tree.add(
            Some(window),
            SemanticRole::Button,
            "Action",
            BUTTON_PRIMARY_RECT,
            false,
            0x03,
        );
        let _ = tree.add(
            Some(window),
            SemanticRole::Button,
            "Other window",
            BUTTON_SECONDARY_RECT,
            false,
            0x03,
        );
        let _ = tree.add(
            Some(window),
            SemanticRole::TextField,
            "Text input",
            TEXT_FIELD_RECT,
            self.text_focused,
            0x07,
        );
        let _ = tree.add(
            Some(window),
            SemanticRole::Status,
            "Timer and counters",
            STATUS_RECT,
            false,
            0,
        );
        tree
    }
}

fn append(buffer: &mut [u8; 64], len: &mut usize, text: &str) {
    for &byte in text.as_bytes() {
        if *len >= buffer.len() {
            return;
        }
        buffer[*len] = byte;
        *len += 1;
    }
}

fn append_number(buffer: &mut [u8; 64], len: &mut usize, mut value: u64) {
    let mut digits = [0u8; 24];
    let mut start = digits.len();
    if value == 0 {
        start -= 1;
        digits[start] = b'0';
    } else {
        while value > 0 {
            start -= 1;
            digits[start] = b'0' + (value % 10) as u8;
            value /= 10;
        }
    }
    for &digit in &digits[start..] {
        if *len >= buffer.len() {
            return;
        }
        buffer[*len] = digit;
        *len += 1;
    }
}

fn append_signed(buffer: &mut [u8; 64], len: &mut usize, value: i64) {
    if value < 0 {
        append(buffer, len, "-");
        append_number(buffer, len, value.unsigned_abs());
    } else {
        append_number(buffer, len, value as u64);
    }
}

/// Result of feeding a display event into the application model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventAction {
    pub dirty_windows: u8,
    pub focus_switch_requested: Option<usize>,
    pub exit_requested: bool,
}

/// The complete two-window client application model.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WindowTestApp {
    pub windows: [WindowState; WINDOW_COUNT],
    pub scaling: Scaling,
    pub exit_requested: bool,
}

impl WindowTestApp {
    pub const fn new() -> Self {
        Self {
            windows: [
                WindowState::new(0, 0x001A_2C46, 0x004C_9AFF),
                WindowState::new(1, 0x001C_3A32, 0x0038_C98A),
            ],
            scaling: Scaling::DEFAULT,
            exit_requested: false,
        }
    }

    /// Returns the index of the currently focused test window, if any.
    pub fn focused_window(&self) -> Option<usize> {
        self.windows
            .iter()
            .position(|window| window.focused && window.mapped)
    }

    /// Returns whether both windows have been cleanly closed.
    pub fn both_closed(&self) -> bool {
        self.exit_requested || self.windows.iter().all(|window| window.closed)
    }

    /// Applies a window geometry reply.
    pub fn apply_geometry(&mut self, geometry: &WireWindowGeometry) -> bool {
        let index = geometry.window_index as usize;
        let Some(window) = self.windows.get_mut(index) else {
            return false;
        };
        window.apply_geometry(geometry);
        window.closed = false;
        true
    }

    /// Marks the pending configure acknowledgement complete.
    pub fn acknowledge_configure(&mut self, window_index: u32) -> Option<(u32, u32, u32, usize)> {
        let index = window_index as usize;
        let window = self.windows.get_mut(index)?;
        let (serial, width, height) = window.pending_ack.take()?;
        Some((serial, width, height, index))
    }

    /// Advances timers by one tick and returns the dirty window mask.
    pub fn advance_timer(&mut self) -> u8 {
        let mut mask = 0u8;
        for (index, window) in self.windows.iter_mut().enumerate() {
            if !window.closed && window.mapped && window.timer_running {
                window.timer_ticks = window.timer_ticks.saturating_add(1);
                window.dirty = true;
                mask |= 1 << index;
            }
        }
        mask
    }

    /// Handles one display-service window event.
    pub fn handle_event(&mut self, event: WireEvent) -> EventAction {
        let mut action = EventAction {
            dirty_windows: 0,
            focus_switch_requested: None,
            exit_requested: false,
        };
        match event {
            WireEvent::Mapped {
                window_index,
                width,
                height,
                ..
            } => {
                if let Some(window) = self.windows.get_mut(window_index as usize) {
                    window.mapped = true;
                    window.content_width = width;
                    window.content_height = height;
                    window.dirty = true;
                    if window_index < 8 {
                        action.dirty_windows |= 1 << window_index;
                    }
                }
            }
            WireEvent::Unmapped { window_index, .. } => {
                if let Some(window) = self.windows.get_mut(window_index as usize) {
                    window.mapped = false;
                }
            }
            WireEvent::Configure {
                window_index,
                serial,
                width,
                height,
                ..
            } => {
                if let Some(window) = self.windows.get_mut(window_index as usize) {
                    window.pending_ack = Some((serial, width, height));
                    window.dirty = true;
                    if window_index < 8 {
                        action.dirty_windows |= 1 << window_index;
                    }
                }
            }
            WireEvent::Focused {
                window_index,
                focused,
                ..
            } => {
                // Focus transitions arrive as a False event for the old window
                // and a True event for the new window. They can be delivered in
                // either order, so a False event must only clear its own window
                // and must not clear a newly focused lower-index window.
                let target = window_index as usize;
                if focused {
                    for (index, window) in self.windows.iter_mut().enumerate() {
                        if index != target && window.focused {
                            window.focused = false;
                            if !window.closed {
                                window.dirty = true;
                                action.dirty_windows |= 1 << index;
                            }
                        }
                    }
                }
                if let Some(window) = self.windows.get_mut(target) {
                    let changed = window.focused != focused;
                    window.focused = focused;
                    if !window.closed && (focused || changed) {
                        window.dirty = true;
                        action.dirty_windows |= 1 << target;
                    }
                }
            }
            WireEvent::CloseRequested { window_index, .. } => {
                if let Some(window) = self.windows.get_mut(window_index as usize) {
                    window.closed = true;
                    window.dirty = false;
                }
                if self.windows.iter().all(|window| window.closed) {
                    self.exit_requested = true;
                    action.exit_requested = true;
                }
            }
            WireEvent::Key {
                window_index,
                key,
                modifiers,
                ..
            } => {
                let Some(index) = self
                    .windows
                    .iter()
                    .position(|window| window.index == window_index)
                else {
                    return action;
                };
                let window = &mut self.windows[index];
                if !window.focused || window.closed {
                    return action;
                }
                let Some(input) = decode_key_input(key, modifiers) else {
                    return action;
                };
                match input {
                    KeyInput::Character(character) if window.text_focused => {
                        if window.insert_char(character) {
                            action.dirty_windows |= 1 << index;
                        }
                    }
                    KeyInput::Backspace if window.text_focused => {
                        if window.backspace() {
                            action.dirty_windows |= 1 << index;
                        }
                    }
                    KeyInput::Tab => {
                        window.text_focused = !window.text_focused;
                        window.dirty = true;
                        action.dirty_windows |= 1 << index;
                    }
                    KeyInput::Enter => {
                        window.clicks = window.clicks.saturating_add(1);
                        window.button_active = true;
                        window.dirty = true;
                        action.dirty_windows |= 1 << index;
                    }
                    _ => {}
                }
            }
            WireEvent::Pointer {
                window_index,
                kind,
                button,
                x,
                y,
                scroll,
                ..
            } => {
                let Some(index) = self
                    .windows
                    .iter()
                    .position(|window| window.index == window_index)
                else {
                    return action;
                };
                let Some(pointer) = decode_pointer_input(kind, button, x, y, scroll) else {
                    return action;
                };
                let window = &mut self.windows[index];
                if window.closed || !window.focused {
                    // Only the focused window accepts application input; the
                    // display service delivers events only to the owner, but a
                    // defensive check keeps the model fail-closed.
                    if pointer.kind != POINTER_SCROLL {
                        return action;
                    }
                }
                let point = Point::new(pointer.x, pointer.y);
                let mut changed = false;
                match pointer.kind {
                    POINTER_DOWN => {
                        if BUTTON_PRIMARY_RECT.contains(point) {
                            window.clicks = window.clicks.saturating_add(1);
                            window.button_active = true;
                            window.text_focused = false;
                            changed = true;
                        } else if BUTTON_SECONDARY_RECT.contains(point) {
                            action.focus_switch_requested = Some(1 - index);
                            window.text_focused = false;
                            changed = true;
                        } else if TEXT_FIELD_RECT.contains(point) {
                            window.text_focused = true;
                            changed = true;
                        }
                    }
                    POINTER_UP => {
                        if BUTTON_PRIMARY_RECT.contains(point) {
                            window.button_active = false;
                            changed = true;
                        }
                    }
                    POINTER_SCROLL => {
                        window.wheel_total = window.wheel_total.saturating_add(pointer.scroll);
                        changed = true;
                    }
                    _ => {}
                }
                if changed {
                    window.dirty = true;
                    action.dirty_windows |= 1 << index;
                }
            }
            WireEvent::ResizeAck { .. }
            | WireEvent::FrameCommitted { .. }
            | WireEvent::ScaleChanged { .. }
            | WireEvent::SurfaceRevoked { .. }
            | WireEvent::SystemShortcut { .. }
            | WireEvent::Credential { .. } => {}
        }
        action
    }

    /// Builds a semantic snapshot for one window and writes it into `out`.
    pub fn accessibility_snapshot(&self, window_index: usize, out: &mut [u8]) -> Option<usize> {
        let window = self.windows.get(window_index)?;
        let mut tree = window.semantic_tree();
        let _ = tree.add(
            None,
            SemanticRole::Label,
            "Test application",
            Rect::empty(),
            false,
            0,
        );
        Some(tree.snapshot_text(out))
    }
}

impl Default for WindowTestApp {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_compositor::wire::{
        WIRE_VERSION, WireEvent, WireWindowGeometry, decode_event_record, encode_event,
        modifiers_to_bits,
    };
    use std::vec;

    fn geometry(index: u32, width: u32, height: u32) -> WireWindowGeometry {
        WireWindowGeometry {
            window_index: index,
            window_generation: 1,
            surface_token: 10 + index,
            surface_generation: 1,
            write_buffer: 0,
            mapped: true,
            outer_x: 20 + index as i32 * 200,
            outer_y: 20,
            outer_width: width + 4,
            outer_height: height + 32,
            content_x: 22 + index as i32 * 200,
            content_y: 50,
            content_width: width,
            content_height: height,
        }
    }

    fn key_event(index: u32, code: u32, modifiers: u32) -> WireEvent {
        WireEvent::Key {
            window_index: index,
            window_generation: 1,
            key: code,
            modifiers,
        }
    }

    #[test]
    fn two_windows_render_distinct_content_and_semantics() {
        let mut app = WindowTestApp::new();
        assert!(app.apply_geometry(&geometry(0, 320, 220)));
        assert!(app.apply_geometry(&geometry(1, 320, 220)));
        let mut first = vec![0u32; 320 * 220];
        let mut second = vec![0u32; 320 * 220];
        assert!(app.windows[0].render(&mut first, app.scaling));
        assert!(app.windows[1].render(&mut second, app.scaling));
        assert_ne!(first, second);
        assert_eq!(first[0], app.windows[0].accent_color);
        assert_eq!(second[0], app.windows[1].accent_color);
        let mut text = [0u8; 256];
        let len = app.accessibility_snapshot(0, &mut text).unwrap();
        let snapshot = core::str::from_utf8(&text[..len]).unwrap();
        assert!(snapshot.contains("window: NOVA Window One"));
        assert!(snapshot.contains("button: Action"));
        assert!(snapshot.contains("textfield: Text input"));
        assert_eq!(app.focused_window(), None);
    }

    #[test]
    fn timer_updates_mark_dirty_and_advance() {
        let mut app = WindowTestApp::new();
        app.apply_geometry(&geometry(0, 320, 220));
        app.apply_geometry(&geometry(1, 320, 220));
        for window in &mut app.windows {
            window.dirty = false;
        }
        assert_eq!(app.advance_timer(), 0b11);
        assert_eq!(app.windows[0].timer_ticks, 1);
        assert_eq!(app.windows[1].timer_ticks, 1);
        assert!(app.windows[0].dirty);
        app.windows[0].closed = true;
        assert_eq!(app.advance_timer(), 0b10);
        assert_eq!(app.windows[0].timer_ticks, 1);
        assert_eq!(app.windows[1].timer_ticks, 2);
    }

    #[test]
    fn focus_tab_text_entry_and_backspace_work() {
        let mut app = WindowTestApp::new();
        app.apply_geometry(&geometry(0, 320, 220));
        app.apply_geometry(&geometry(1, 320, 220));
        let action = app.handle_event(WireEvent::Focused {
            window_index: 0,
            window_generation: 1,
            focused: true,
        });
        assert_eq!(action.dirty_windows & 1, 1);
        assert_eq!(app.focused_window(), Some(0));
        let action = app.handle_event(key_event(0, 0x09, 0));
        assert_eq!(action.dirty_windows & 1, 1);
        assert!(app.windows[0].text_focused);
        // Shifted 'H' (letter index 7), 'i', then Backspace.
        let h = 0x200 + 7;
        let action = app.handle_event(key_event(0, h, 1));
        assert_eq!(action.dirty_windows & 1, 1);
        let i = 0x200 + 8;
        app.handle_event(key_event(0, i, 0));
        assert_eq!(app.windows[0].text(), "Hi");
        app.handle_event(key_event(0, 0x08, 0));
        assert_eq!(app.windows[0].text(), "H");
        // Keys for a non-focused window are ignored.
        app.handle_event(key_event(1, h, 0));
        assert_eq!(app.windows[1].text(), "");
    }

    #[test]
    fn out_of_order_focus_events_keep_the_new_window_focused() {
        let mut app = WindowTestApp::new();
        app.apply_geometry(&geometry(0, 320, 220));
        app.apply_geometry(&geometry(1, 320, 220));
        app.handle_event(WireEvent::Focused {
            window_index: 1,
            window_generation: 1,
            focused: true,
        });
        assert_eq!(app.focused_window(), Some(1));
        // New lower-index window gains focus before the old window reports
        // its release. The stale False event must not clear window 0.
        let gained = app.handle_event(WireEvent::Focused {
            window_index: 0,
            window_generation: 1,
            focused: true,
        });
        assert_eq!(app.focused_window(), Some(0));
        assert!(gained.dirty_windows & 0b11 == 0b11);
        app.handle_event(WireEvent::Focused {
            window_index: 1,
            window_generation: 1,
            focused: false,
        });
        assert_eq!(app.focused_window(), Some(0));
        assert!(app.windows[0].focused);
        assert!(!app.windows[1].focused);
    }

    #[test]
    fn pointer_controls_switch_focus_and_update_counters() {
        let mut app = WindowTestApp::new();
        app.apply_geometry(&geometry(0, 320, 220));
        app.apply_geometry(&geometry(1, 320, 220));
        app.handle_event(WireEvent::Focused {
            window_index: 0,
            window_generation: 1,
            focused: true,
        });
        let primary = app.handle_event(WireEvent::Pointer {
            window_index: 0,
            window_generation: 1,
            kind: POINTER_DOWN,
            button: 1,
            x: 30,
            y: 55,
            scroll: 0,
        });
        assert_eq!(primary.dirty_windows & 1, 1);
        assert_eq!(app.windows[0].clicks, 1);
        assert!(app.windows[0].button_active);
        app.handle_event(WireEvent::Pointer {
            window_index: 0,
            window_generation: 1,
            kind: POINTER_DOWN,
            button: 1,
            x: 30,
            y: 130,
            scroll: 0,
        });
        assert!(app.windows[0].text_focused);
        let action = app.handle_event(WireEvent::Pointer {
            window_index: 0,
            window_generation: 1,
            kind: POINTER_DOWN,
            button: 1,
            x: 30,
            y: 90,
            scroll: 0,
        });
        assert_eq!(action.focus_switch_requested, Some(1));
        let action = app.handle_event(WireEvent::Pointer {
            window_index: 0,
            window_generation: 1,
            kind: POINTER_SCROLL,
            button: 0,
            x: 100,
            y: 100,
            scroll: -2,
        });
        assert_eq!(action.dirty_windows & 1, 1);
        assert_eq!(app.windows[0].wheel_total, -2);
    }

    #[test]
    fn resize_ack_and_clean_close_flow() {
        let mut app = WindowTestApp::new();
        app.apply_geometry(&geometry(0, 320, 220));
        app.apply_geometry(&geometry(1, 320, 220));
        let action = app.handle_event(WireEvent::Configure {
            window_index: 0,
            window_generation: 1,
            serial: 7,
            width: 400,
            height: 260,
        });
        assert_eq!(action.dirty_windows & 1, 1);
        let (serial, width, height, index) = app.acknowledge_configure(0).unwrap();
        assert_eq!((serial, width, height, index), (7, 400, 260, 0));
        assert_eq!(app.acknowledge_configure(0), None);
        // A larger buffer renders cleanly; clipping of the old layout is safe.
        app.windows[0].content_width = width;
        app.windows[0].content_height = height;
        let mut frame = vec![0u32; (width * height) as usize];
        assert!(app.windows[0].render(&mut frame, app.scaling));
        let action = app.handle_event(WireEvent::CloseRequested {
            window_index: 0,
            window_generation: 1,
        });
        assert!(!action.exit_requested);
        assert!(app.windows[0].closed);
        assert!(!app.windows[0].dirty);
        let action = app.handle_event(WireEvent::CloseRequested {
            window_index: 1,
            window_generation: 1,
        });
        assert!(action.exit_requested);
        assert!(app.both_closed());
    }

    #[test]
    fn wire_event_records_decode_into_app_events() {
        let event = WireEvent::Pointer {
            window_index: 0,
            window_generation: 1,
            kind: 1,
            button: 1,
            x: 30,
            y: 55,
            scroll: 0,
        };
        let mut bytes = [0u8; nova_compositor::wire::WIRE_EVENT_BYTES];
        encode_event(&event, &mut bytes).unwrap();
        let decoded = decode_event_record(&bytes).unwrap();
        assert_eq!(decoded, event);
        let mut app = WindowTestApp::new();
        app.apply_geometry(&geometry(0, 320, 220));
        app.handle_event(WireEvent::Focused {
            window_index: 0,
            window_generation: 1,
            focused: true,
        });
        app.handle_event(decoded);
        assert_eq!(app.windows[0].clicks, 1);
        let _ = (
            WIRE_VERSION,
            modifiers_to_bits(nova_compositor::wire::modifiers_from_bits(0)),
        );
    }
}
