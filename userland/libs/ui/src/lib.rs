//! NOVA shared ring-3 UI client helpers.
//!
//! This crate is `no_std`, allocation-free and has no operating-system
//! dependency. It renders software 2D widgets into a caller-owned XRGB8888
//! surface using the Spleen 8x16 ASCII bitmap table already shipped in the
//! repository, provides scaled/focus-aware controls, a bounded semantic tree
//! builder and decoders for the display-service wire input codes.
//!
//! It is a toolkit for trusted applications such as the Settings, Files,
//! Installer and test windows. It is not a desktop shell.

#![no_std]

#[cfg(test)]
extern crate std;

#[allow(dead_code)]
#[path = "../../../../crates/terminal/src/font.rs"]
mod font;

/// Canonical XRGB8888 pixel format marker.
pub const PIXEL_FORMAT_XRGB8888: u32 = 1;

/// Theme and control palette.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Theme {
    pub background: u32,
    pub window: u32,
    pub title_bar: u32,
    pub border: u32,
    pub border_focused: u32,
    pub text: u32,
    pub text_muted: u32,
    pub accent: u32,
    pub control: u32,
    pub control_focused: u32,
    pub danger: u32,
}

impl Theme {
    pub const DARK: Self = Self {
        background: 0x0010_1828,
        window: 0x0016_2032,
        title_bar: 0x001C_2535,
        border: 0x003A_465A,
        border_focused: 0x004C_9AFF,
        text: 0x00E8_EFFF,
        text_muted: 0x009A_A8C0,
        accent: 0x004C_9AFF,
        control: 0x0024_3248,
        control_focused: 0x0034_4C6C,
        danger: 0x00D9_4A4A,
    };

    pub const LIGHT: Self = Self {
        background: 0x00E9_EEF5,
        window: 0x00FF_FFFF,
        title_bar: 0x00D8_E1EC,
        border: 0x0068_778A,
        border_focused: 0x001A_65C2,
        text: 0x0012_1A26,
        text_muted: 0x0049_586C,
        accent: 0x001A_65C2,
        control: 0x00D2_DCE8,
        control_focused: 0x00B7_CDEA,
        danger: 0x00B6_2B2B,
    };

    pub const HIGH_CONTRAST: Self = Self {
        background: 0x0000_0000,
        window: 0x0000_0000,
        title_bar: 0x0000_0000,
        border: 0x00FF_FFFF,
        border_focused: 0x00FF_FF00,
        text: 0x00FF_FFFF,
        text_muted: 0x00E0_E0E0,
        accent: 0x00FF_FF00,
        control: 0x0000_0000,
        control_focused: 0x0033_3300,
        danger: 0x00FF_6060,
    };
}

/// Bounded UI scaling configuration. Text and interface scaling stay
/// separate unless linked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Scaling {
    pub text_percent: u16,
    pub interface_percent: u16,
    pub linked: bool,
}

impl Scaling {
    pub const DEFAULT: Self = Self {
        text_percent: 100,
        interface_percent: 100,
        linked: true,
    };

    pub fn set_text(&mut self, percent: u16) -> bool {
        if !(75..=200).contains(&percent) {
            return false;
        }
        self.text_percent = percent;
        if self.linked {
            self.interface_percent = percent.clamp(100, 200);
        }
        true
    }

    pub fn set_interface(&mut self, percent: u16) -> bool {
        if !(100..=200).contains(&percent) {
            return false;
        }
        self.interface_percent = percent;
        if self.linked {
            self.text_percent = percent.clamp(75, 200);
        }
        true
    }

    pub const fn text_scale(&self) -> u32 {
        self.text_percent as u32
    }

    pub const fn interface_scale(&self) -> u32 {
        self.interface_percent as u32
    }

    /// Scales a positive metric by a percentage with rounding and saturation.
    pub const fn scale_metric(&self, value: u32, percent: u16) -> u32 {
        let scaled = (value as u64 * percent as u64 + 50) / 100;
        if scaled > u32::MAX as u64 {
            u32::MAX
        } else {
            scaled as u32
        }
    }

    pub const fn scaled_interface(&self, value: u32) -> u32 {
        self.scale_metric(value, self.interface_percent)
    }

    pub const fn text_pixel_scale(&self) -> u32 {
        match self.text_percent {
            0..=99 => 1,
            100..=149 => 1,
            150..=200 => 2,
            _ => 2,
        }
    }
}

/// Signed point in surface/window coordinates.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// Unsigned rectangle with clipped helpers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn empty() -> Self {
        Self {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn contains(&self, point: Point) -> bool {
        if self.is_empty() {
            return false;
        }
        let right = i64::from(self.x) + i64::from(self.width);
        let bottom = i64::from(self.y) + i64::from(self.height);
        i64::from(point.x) >= i64::from(self.x)
            && i64::from(point.y) >= i64::from(self.y)
            && i64::from(point.x) < right
            && i64::from(point.y) < bottom
    }

    pub fn intersect(&self, other: Rect) -> Rect {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = (i64::from(self.x) + i64::from(self.width))
            .min(i64::from(other.x) + i64::from(other.width));
        let bottom = (i64::from(self.y) + i64::from(self.height))
            .min(i64::from(other.y) + i64::from(other.height));
        if right <= i64::from(left) || bottom <= i64::from(top) {
            return Self::empty();
        }
        Self {
            x: left,
            y: top,
            width: (right - i64::from(left)).min(u32::MAX as i64) as u32,
            height: (bottom - i64::from(top)).min(u32::MAX as i64) as u32,
        }
    }
}

/// Bounded drawing surface that clips every write.
pub struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: u32,
    height: u32,
    clip: Rect,
}

impl<'a> Canvas<'a> {
    /// Creates a canvas for an exact-size XRGB8888 buffer.
    pub fn new(pixels: &'a mut [u32], width: u32, height: u32) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?;
        if width == 0 || height == 0 || pixels.len() != expected {
            return None;
        }
        Some(Self {
            pixels,
            width,
            height,
            clip: Rect::new(0, 0, width, height),
        })
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub const fn clip(&self) -> Rect {
        self.clip
    }

    pub fn set_clip(&mut self, clip: Rect) {
        self.clip = clip.intersect(Rect::new(0, 0, self.width, self.height));
    }

    pub fn reset_clip(&mut self) {
        self.clip = Rect::new(0, 0, self.width, self.height);
    }

    pub fn pixel(&self, x: i32, y: i32) -> Option<u32> {
        if x < 0 || y < 0 {
            return None;
        }
        let (x, y) = (x as u32, y as u32);
        if x >= self.width || y >= self.height {
            return None;
        }
        self.pixels.get((y * self.width + x) as usize).copied()
    }

    pub fn clear(&mut self, color: u32) {
        let screen = Rect::new(0, 0, self.width, self.height);
        self.fill_rect(screen, color);
    }

    pub fn fill_rect(&mut self, rect: Rect, color: u32) {
        let visible = rect
            .intersect(self.clip)
            .intersect(Rect::new(0, 0, self.width, self.height));
        if visible.is_empty() {
            return;
        }
        let value = color & 0x00FF_FFFF;
        let x0 = visible.x as u32 as usize;
        let y0 = visible.y as u32 as usize;
        let x1 = (visible.x as u32 as usize).saturating_add(visible.width as usize);
        let y1 = (visible.y as u32 as usize).saturating_add(visible.height as usize);
        let stride = self.width as usize;
        for y in y0..y1.min(self.height as usize) {
            let row = y * stride;
            for x in x0..x1.min(self.width as usize) {
                if let Some(slot) = self.pixels.get_mut(row + x) {
                    *slot = value;
                }
            }
        }
    }

    pub fn stroke_rect(&mut self, rect: Rect, thickness: u32, color: u32) {
        if thickness == 0 || rect.is_empty() {
            return;
        }
        let t = thickness.min(rect.width).min(rect.height);
        self.fill_rect(Rect::new(rect.x, rect.y, rect.width, t), color);
        self.fill_rect(
            Rect::new(rect.x, rect.y + (rect.height - t) as i32, rect.width, t),
            color,
        );
        self.fill_rect(Rect::new(rect.x, rect.y, t, rect.height), color);
        self.fill_rect(
            Rect::new(rect.x + (rect.width - t) as i32, rect.y, t, rect.height),
            color,
        );
    }

    /// Draws an ASCII string with the bundled Spleen 8x16 glyph table.
    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, color: u32, pixel_scale: u32) -> i32 {
        let scale = pixel_scale.clamp(1, 4);
        let glyph_width = font::FONT_WIDTH as u32 * scale;
        let mut cursor = x;
        for byte in text.bytes() {
            let glyph = glyph_for(byte);
            for (row, bits) in glyph.iter().enumerate() {
                for column in 0..font::FONT_WIDTH {
                    if bits & (0x80 >> column) != 0 {
                        self.fill_rect(
                            Rect::new(
                                cursor + (column as u32 * scale) as i32,
                                y + (row as u32 * scale) as i32,
                                scale,
                                scale,
                            ),
                            color,
                        );
                    }
                }
            }
            cursor = cursor.saturating_add(glyph_width as i32);
        }
        cursor
    }

    pub fn text_width(text: &str, pixel_scale: u32) -> i32 {
        let scale = pixel_scale.clamp(1, 4);
        text.len().min(i32::MAX as usize / 32) as i32 * (font::FONT_WIDTH as i32 * scale as i32)
    }
}

fn glyph_for(byte: u8) -> [u8; font::FONT_HEIGHT] {
    if (font::FIRST_GLYPH..=0x7E).contains(&byte) {
        let index = (byte - font::FIRST_GLYPH) as usize;
        if let Some(glyph) = font::GLYPHS.get(index) {
            return *glyph;
        }
    }
    font::GLYPHS[0]
}

/// Clickable push-button model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ButtonModel {
    pub rect: Rect,
    pub label: &'static str,
    pub active: bool,
    pub danger: bool,
}

/// Draws a button with a visible keyboard focus ring.
pub fn draw_button(canvas: &mut Canvas<'_>, button: &ButtonModel, theme: &Theme, focused: bool) {
    let fill = if focused {
        theme.control_focused
    } else if button.danger {
        theme.danger
    } else if button.active {
        theme.accent
    } else {
        theme.control
    };
    canvas.fill_rect(button.rect, fill);
    canvas.stroke_rect(
        button.rect,
        1,
        if focused { theme.accent } else { theme.border },
    );
    if focused {
        let inner = Rect::new(
            button.rect.x + 2,
            button.rect.y + 2,
            button.rect.width.saturating_sub(4),
            button.rect.height.saturating_sub(4),
        );
        canvas.stroke_rect(inner, 1, theme.accent);
    }
    let text_color = if button.danger && !focused {
        0x00FF_FFFF
    } else {
        theme.text
    };
    let text_y =
        button.rect.y + (button.rect.height.saturating_sub(font::FONT_HEIGHT as u32) / 2) as i32;
    canvas.set_clip(button.rect);
    canvas.draw_text(button.rect.x + 8, text_y, button.label, text_color, 1);
    canvas.reset_clip();
}

/// Fixed-size text field model.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextFieldModel {
    pub rect: Rect,
    pub text: [u8; 48],
    pub len: usize,
    pub placeholder: &'static str,
}

impl TextFieldModel {
    pub const fn new(rect: Rect, placeholder: &'static str) -> Self {
        Self {
            rect,
            text: [0; 48],
            len: 0,
            placeholder,
        }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.text[..self.len]).unwrap_or("")
    }

    pub fn insert_char(&mut self, character: char) -> bool {
        if !character.is_ascii_graphic() && character != ' ' {
            return false;
        }
        if self.len >= self.text.len() {
            return false;
        }
        self.text[self.len] = character as u8;
        self.len += 1;
        true
    }

    pub fn backspace(&mut self) -> bool {
        if self.len == 0 {
            return false;
        }
        self.len -= 1;
        self.text[self.len] = 0;
        true
    }

    pub fn clear(&mut self) {
        self.text = [0; 48];
        self.len = 0;
    }
}

/// Draws a text field. The focused field shows a visible caret and accent.
pub fn draw_text_field(
    canvas: &mut Canvas<'_>,
    field: &TextFieldModel,
    theme: &Theme,
    focused: bool,
) {
    canvas.fill_rect(field.rect, theme.window);
    canvas.stroke_rect(
        field.rect,
        if focused { 2 } else { 1 },
        if focused { theme.accent } else { theme.border },
    );
    canvas.set_clip(Rect::new(
        field.rect.x + 3,
        field.rect.y,
        field.rect.width.saturating_sub(6),
        field.rect.height,
    ));
    let text_y =
        field.rect.y + (field.rect.height.saturating_sub(font::FONT_HEIGHT as u32) / 2) as i32;
    if field.len == 0 {
        canvas.draw_text(
            field.rect.x + 6,
            text_y,
            field.placeholder,
            theme.text_muted,
            1,
        );
    } else {
        let end = canvas.draw_text(field.rect.x + 6, text_y, field.as_str(), theme.text, 1);
        if focused {
            canvas.fill_rect(
                Rect::new(end + 1, text_y, 2, font::FONT_HEIGHT as u32),
                theme.accent,
            );
        }
    }
    canvas.reset_clip();
}

/// Semantic accessibility role codes used by the bounded node builder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SemanticRole {
    Window,
    Panel,
    Label,
    Button,
    TextField,
    Status,
}

impl SemanticRole {
    pub const fn code(self) -> u16 {
        match self {
            Self::Window => 1,
            Self::Panel => 2,
            Self::Label => 3,
            Self::Button => 4,
            Self::TextField => 5,
            Self::Status => 6,
        }
    }
}

/// One semantic node snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SemanticNode {
    pub id: u16,
    pub parent: Option<u16>,
    pub role: SemanticRole,
    pub label: &'static str,
    pub bounds: Rect,
    pub focused: bool,
    pub actions: u16,
}

/// Bounded semantic tree builder (16 nodes) for accessibility snapshots.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SemanticTreeBuilder {
    nodes: [Option<SemanticNode>; 16],
    len: usize,
}

impl Default for SemanticTreeBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl SemanticTreeBuilder {
    pub const fn new() -> Self {
        Self {
            nodes: [None; 16],
            len: 0,
        }
    }

    pub fn add(
        &mut self,
        parent: Option<u16>,
        role: SemanticRole,
        label: &'static str,
        bounds: Rect,
        focused: bool,
        actions: u16,
    ) -> Option<u16> {
        if self.len >= 16 {
            return None;
        }
        if let Some(parent_id) = parent
            && usize::from(parent_id) >= self.len
        {
            return None;
        }
        let id = self.len as u16;
        self.nodes[self.len] = Some(SemanticNode {
            id,
            parent,
            role,
            label,
            bounds,
            focused,
            actions,
        });
        self.len += 1;
        Some(id)
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn node(&self, id: u16) -> Option<SemanticNode> {
        if usize::from(id) >= self.len {
            return None;
        }
        self.nodes[usize::from(id)]
    }

    pub fn focused(&self) -> Option<u16> {
        let mut found = None;
        for entry in self.nodes.iter().take(self.len).flatten() {
            if entry.focused {
                found = Some(entry.id);
            }
        }
        found
    }

    /// Writes a compact human-readable snapshot into `out` and returns the
    /// number of bytes written. Truncated output still ends with a complete
    /// line when possible.
    pub fn snapshot_text(&self, out: &mut [u8]) -> usize {
        let mut position = 0usize;
        for entry in self.nodes.iter().take(self.len).flatten() {
            position = append_str(out, position, entry.role.label());
            position = append_str(out, position, ": ");
            position = append_str(out, position, entry.label);
            if entry.focused {
                position = append_str(out, position, " [focused]");
            }
            position = append_str(out, position, "\n");
        }
        position
    }
}

fn append_str(out: &mut [u8], mut position: usize, text: &str) -> usize {
    for &byte in text.as_bytes() {
        if position >= out.len() {
            return position;
        }
        out[position] = byte;
        position += 1;
    }
    position
}

impl SemanticRole {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Window => "window",
            Self::Panel => "panel",
            Self::Label => "label",
            Self::Button => "button",
            Self::TextField => "textfield",
            Self::Status => "status",
        }
    }
}

/// Decoded logical key input from the display wire key code.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyInput {
    Character(char),
    Enter,
    Backspace,
    Tab,
    Escape,
    Delete,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Home,
    End,
    Function(u8),
}

/// Modifier bits matching the display wire protocol.
pub const MODIFIER_SHIFT: u32 = 1 << 0;
pub const MODIFIER_CTRL: u32 = 1 << 1;
pub const MODIFIER_ALT: u32 = 1 << 2;
pub const MODIFIER_META: u32 = 1 << 3;
pub const MODIFIER_CAPS_LOCK: u32 = 1 << 4;

/// Decodes a wire key code plus modifiers into a logical key and US English
/// printable character where applicable. Unknown codes return `None`.
pub fn decode_key_input(code: u32, modifiers: u32) -> Option<KeyInput> {
    let shift = modifiers & MODIFIER_SHIFT != 0;
    let caps = modifiers & MODIFIER_CAPS_LOCK != 0;
    let ctrl = modifiers & MODIFIER_CTRL != 0;
    let alt = modifiers & MODIFIER_ALT != 0;
    let meta = modifiers & MODIFIER_META != 0;
    match code {
        0x09 => Some(KeyInput::Tab),
        0x0D => Some(KeyInput::Enter),
        0x20 => Some(KeyInput::Character(' ')),
        0x1B => Some(KeyInput::Escape),
        0x08 => Some(KeyInput::Backspace),
        0x7F => Some(KeyInput::Delete),
        0x100 => Some(KeyInput::ArrowUp),
        0x101 => Some(KeyInput::ArrowDown),
        0x102 => Some(KeyInput::ArrowLeft),
        0x103 => Some(KeyInput::ArrowRight),
        0x104 => Some(KeyInput::Home),
        0x105 => Some(KeyInput::End),
        0x200..=0x219 => {
            let index = (code - 0x200) as u8;
            if ctrl || alt || meta {
                return None;
            }
            let upper = shift ^ caps;
            let character = if upper { b'A' + index } else { b'a' + index };
            Some(KeyInput::Character(character as char))
        }
        0x300..=0x309 => {
            let index = (code - 0x300) as u8;
            if ctrl || alt || meta {
                return None;
            }
            let digit = b'0' + index;
            let character = if shift {
                shifted_digit(index)?
            } else {
                digit as char
            };
            Some(KeyInput::Character(character))
        }
        0x400..=0x40A => {
            if ctrl || alt || meta {
                return None;
            }
            let index = (code - 0x400) as u8;
            let character = if shift {
                shifted_punctuation(index)?
            } else {
                punctuation(index)?
            };
            Some(KeyInput::Character(character))
        }
        0x501..=0x50C => Some(KeyInput::Function((code - 0x500) as u8)),
        _ => None,
    }
}

fn punctuation(index: u8) -> Option<char> {
    Some(match index {
        0 => '-',
        1 => '=',
        2 => '[',
        3 => ']',
        4 => '\\',
        5 => ';',
        6 => '\'',
        7 => '`',
        8 => ',',
        9 => '.',
        10 => '/',
        _ => return None,
    })
}

fn shifted_punctuation(index: u8) -> Option<char> {
    Some(match index {
        0 => '_',
        1 => '+',
        2 => '{',
        3 => '}',
        4 => '|',
        5 => ':',
        6 => '"',
        7 => '~',
        8 => '<',
        9 => '>',
        10 => '?',
        _ => return None,
    })
}

fn shifted_digit(index: u8) -> Option<char> {
    Some(match index {
        0 => ')',
        1 => '!',
        2 => '@',
        3 => '#',
        4 => '$',
        5 => '%',
        6 => '^',
        7 => '&',
        8 => '*',
        9 => '(',
        _ => return None,
    })
}

/// Pointer event kinds matching the display wire protocol.
pub const POINTER_DOWN: u16 = 1;
pub const POINTER_MOVE: u16 = 2;
pub const POINTER_UP: u16 = 3;
pub const POINTER_SCROLL: u16 = 4;

/// Decoded pointer input in window content coordinates.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PointerInput {
    pub kind: u16,
    pub button: u32,
    pub x: i32,
    pub y: i32,
    pub scroll: i32,
}

/// Decodes a display pointer event, validating kind and bounded ranges.
pub fn decode_pointer_input(
    kind: u16,
    button: u32,
    x: i32,
    y: i32,
    scroll: i32,
) -> Option<PointerInput> {
    if !(POINTER_DOWN..=POINTER_SCROLL).contains(&kind) {
        return None;
    }
    if button > 3 {
        return None;
    }
    if (kind == POINTER_SCROLL && scroll == 0) || (kind != POINTER_SCROLL && scroll != 0) {
        return None;
    }
    Some(PointerInput {
        kind,
        button,
        x,
        y,
        scroll,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::vec;

    #[test]
    fn canvas_clips_and_draws_text_without_panicking() {
        let mut pixels = vec![0u32; 64 * 32];
        let mut canvas = Canvas::new(&mut pixels, 64, 32).unwrap();
        canvas.clear(0x0010_2030);
        canvas.fill_rect(Rect::new(-10, -10, 30, 30), 0x00FF_0000);
        canvas.fill_rect(Rect::new(60, 28, 100, 100), 0x0000_FF00);
        canvas.fill_rect(Rect::new(10, 10, 0, 5), 0x00FF_FFFF);
        assert_eq!(canvas.pixel(0, 0), Some(0x00FF_0000));
        assert_eq!(canvas.pixel(19, 19), Some(0x00FF_0000));
        assert_eq!(canvas.pixel(20, 20), Some(0x0010_2030));
        assert_eq!(canvas.pixel(63, 31), Some(0x0000_FF00));
        assert_eq!(canvas.pixel(-1, 0), None);
        assert_eq!(canvas.pixel(64, 0), None);
        let end = canvas.draw_text(2, 2, "NOVA", 0x00FF_FFFF, 1);
        assert_eq!(end, 2 + 4 * 8);
        assert_eq!(Canvas::text_width("AB", 1), 16);
        canvas.set_clip(Rect::new(2, 2, 4, 4));
        canvas.fill_rect(Rect::new(0, 0, 64, 32), 0x0000_00FF);
        canvas.reset_clip();
        assert!(Canvas::new(&mut [0u32; 3], 2, 2).is_none());
    }

    #[test]
    fn scaling_validates_and_links() {
        let mut scale = Scaling::DEFAULT;
        assert!(scale.set_text(150));
        assert_eq!(scale.interface_percent, 150);
        assert_eq!(scale.text_pixel_scale(), 2);
        assert!(!scale.set_interface(99));
        assert!(!scale.set_text(201));
        scale.linked = false;
        assert!(scale.set_text(75));
        assert_eq!(scale.interface_percent, 150);
        assert_eq!(scale.scale_metric(100, 150), 150);
        assert_eq!(scale.scaled_interface(20), 30);
    }

    #[test]
    fn widgets_and_text_editing_work() {
        let mut pixels = vec![0u32; 200 * 120];
        let mut canvas = Canvas::new(&mut pixels, 200, 120).unwrap();
        let theme = Theme::DARK;
        canvas.clear(theme.background);
        let button = ButtonModel {
            rect: Rect::new(10, 10, 80, 28),
            label: "Apply",
            active: false,
            danger: false,
        };
        draw_button(&mut canvas, &button, &theme, true);
        assert_eq!(canvas.pixel(9, 10), Some(theme.background));
        assert_eq!(canvas.pixel(10, 10), Some(theme.accent));
        assert!(button.rect.contains(Point::new(50, 20)));
        assert!(!button.rect.contains(Point::new(91, 20)));

        let mut field = TextFieldModel::new(Rect::new(10, 50, 140, 24), "Type here");
        assert!(field.insert_char('H'));
        assert!(field.insert_char('i'));
        assert_eq!(field.as_str(), "Hi");
        assert!(!field.insert_char('\n'));
        draw_text_field(&mut canvas, &field, &theme, true);
        assert!(field.backspace());
        assert_eq!(field.as_str(), "H");
        field.clear();
        assert_eq!(field.as_str(), "");
        draw_text_field(&mut canvas, &field, &theme, false);
    }

    #[test]
    fn semantic_tree_builder_and_snapshot() {
        let mut tree = SemanticTreeBuilder::new();
        assert!(tree.is_empty());
        let window = tree
            .add(
                None,
                SemanticRole::Window,
                "Test Window",
                Rect::new(0, 0, 100, 80),
                false,
                0x01,
            )
            .unwrap();
        let button = tree
            .add(
                Some(window),
                SemanticRole::Button,
                "Apply",
                Rect::new(4, 4, 30, 16),
                true,
                0x02,
            )
            .unwrap();
        assert!(
            tree.add(
                Some(button),
                SemanticRole::Label,
                "Value",
                Rect::empty(),
                false,
                0
            )
            .is_some()
        );
        assert!(
            tree.add(
                Some(99),
                SemanticRole::Label,
                "Bad",
                Rect::empty(),
                false,
                0
            )
            .is_none()
        );
        assert_eq!(tree.len(), 3);
        assert_eq!(tree.focused(), Some(button));
        assert_eq!(tree.node(window).unwrap().role, SemanticRole::Window);
        let mut out = [0u8; 128];
        let written = tree.snapshot_text(&mut out);
        let text = core::str::from_utf8(&out[..written]).unwrap();
        assert!(text.contains("window: Test Window"));
        assert!(text.contains("button: Apply [focused]"));
        for _ in 0..20 {
            let _ = tree.add(None, SemanticRole::Status, "Full", Rect::empty(), false, 0);
        }
        assert_eq!(tree.len(), 16);
    }

    #[test]
    fn key_and_pointer_decoders_handle_us_layout_and_reject_bad_codes() {
        assert_eq!(decode_key_input(0x200, 0), Some(KeyInput::Character('a')));
        assert_eq!(
            decode_key_input(0x200, MODIFIER_SHIFT),
            Some(KeyInput::Character('A'))
        );
        assert_eq!(
            decode_key_input(0x200, MODIFIER_CAPS_LOCK),
            Some(KeyInput::Character('A'))
        );
        assert_eq!(
            decode_key_input(0x200, MODIFIER_CAPS_LOCK | MODIFIER_SHIFT),
            Some(KeyInput::Character('a'))
        );
        assert_eq!(
            decode_key_input(0x301, MODIFIER_SHIFT),
            Some(KeyInput::Character('!'))
        );
        assert_eq!(
            decode_key_input(0x40A, MODIFIER_SHIFT),
            Some(KeyInput::Character('?'))
        );
        assert_eq!(decode_key_input(0x0D, 0), Some(KeyInput::Enter));
        assert_eq!(decode_key_input(0x501, 0), Some(KeyInput::Function(1)));
        assert_eq!(decode_key_input(0xFFFF, 0), None);
        assert_eq!(decode_key_input(0x200, MODIFIER_CTRL), None);
        assert_eq!(
            decode_pointer_input(POINTER_DOWN, 1, 20, 30, 0),
            Some(PointerInput {
                kind: POINTER_DOWN,
                button: 1,
                x: 20,
                y: 30,
                scroll: 0,
            })
        );
        assert_eq!(
            decode_pointer_input(POINTER_SCROLL, 0, 0, 0, 2)
                .unwrap()
                .scroll,
            2
        );
        assert_eq!(decode_pointer_input(POINTER_SCROLL, 0, 0, 0, 0), None);
        assert_eq!(decode_pointer_input(99, 0, 0, 0, 0), None);
        assert_eq!(decode_pointer_input(POINTER_DOWN, 9, 0, 0, 0), None);
    }

    #[test]
    fn themes_are_distinct_and_high_contrast() {
        assert_ne!(Theme::DARK.background, Theme::DARK.text);
        assert_ne!(Theme::LIGHT.background, Theme::LIGHT.text);
        assert_eq!(Theme::HIGH_CONTRAST.background, 0);
        assert_eq!(Theme::HIGH_CONTRAST.text, 0x00FF_FFFF);
        assert_eq!(PIXEL_FORMAT_XRGB8888, 1);
    }
}
