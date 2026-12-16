#![no_std]

//! NOVA OS graphics subsystem.
//!
//! The crate provides the drawing layer that the kernel, the boot
//! presentation and future NOVA components share:
//!
//! - Limine framebuffer initialization and validation.
//! - RGB color management and pixel packing.
//! - Pixel, rectangle, line and circle primitives.
//! - 5x7 bitmap text rendering with newlines, scaling and measurement.
//!
//! The current backend is the linear framebuffer that the bootloader
//! provides. There is no GPU backend, no driver dependency and no heap
//! allocation. Every operation works on integer arithmetic only.
//!
//! # Coordinate system
//!
//! The origin is the top-left pixel. `x` grows to the right and `y` grows
//! downwards. Coordinates are signed so that partially visible shapes are
//! expressed naturally with negative values. Every operation clips itself
//! against the display, so out-of-range coordinates are safe and do nothing
//! outside the visible area.
//!
//! # Memory safety
//!
//! Validation in [`Display::from_limine`] checks the reported geometry, the
//! pitch, the address alignment and the color masks. Software cannot prove
//! that a hardware address is mapped or that the reported size is correct.
//! The bootloader and the kernel memory map own that guarantee; see the
//! documentation of [`Display`].

use core::ptr;

use nova_boot_protocol::{FRAMEBUFFER_RGB, FramebufferResponse, LimineFramebuffer};

// ============================================================
// FONT METRICS
// ============================================================

/// Width of one 5x7 glyph cell in unscaled pixels.
pub const GLYPH_WIDTH: usize = 5;

/// Height of one 5x7 glyph cell in unscaled pixels.
pub const GLYPH_HEIGHT: usize = 7;

/// Horizontal distance between two glyph origins in unscaled pixels.
///
/// The value includes the one-pixel gap between adjacent glyphs.
pub const CHARACTER_ADVANCE: usize = 6;

/// Vertical distance between two text lines in unscaled pixels.
///
/// The value includes the two-pixel gap between adjacent lines.
pub const LINE_ADVANCE: usize = GLYPH_HEIGHT + 2;

/// Bytes that one pixel occupies. Only 32-bit pixels are supported.
const PIXEL_BYTES: usize = 4;

/// Largest display dimension the subsystem accepts.
///
/// The limit keeps every clipping calculation inside `i64` and rejects
/// geometries that no real display reports.
const MAX_DIMENSION: usize = i32::MAX as usize;

// ============================================================
// COLOR
// ============================================================

/// An RGB color with 8 bits per channel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Color {
    /// Red channel intensity.
    pub red: u8,
    /// Green channel intensity.
    pub green: u8,
    /// Blue channel intensity.
    pub blue: u8,
}

impl Color {
    /// Pure black.
    pub const BLACK: Self = Self::new(0, 0, 0);

    /// Pure white.
    pub const WHITE: Self = Self::new(255, 255, 255);

    /// NOVA boot background.
    pub const NOVA_BACKGROUND: Self = Self::new(9, 14, 28);

    /// NOVA accent color.
    pub const NOVA_ACCENT: Self = Self::new(55, 160, 255);

    /// NOVA primary text color.
    pub const NOVA_TEXT: Self = Self::new(240, 245, 255);

    /// NOVA secondary text color.
    pub const NOVA_SECONDARY: Self = Self::new(145, 165, 195);

    /// Creates a color from 8-bit channel intensities.
    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }
}

/// Scales an 8-bit channel value into a packed channel field.
///
/// The value is rounded to the nearest representable step of the field.
fn pack_channel(value: u8, size: u8, shift: u8) -> u32 {
    let maximum = (1u32 << size) - 1;
    let scaled = (value as u32 * maximum + 127) / 255;

    scaled << shift
}

/// Validates the color channel layout of a framebuffer.
///
/// Each channel must occupy one to eight bits, must stay inside the 32-bit
/// pixel, and must not share a bit with another channel.
fn validate_channel_masks(
    red: (u8, u8),
    green: (u8, u8),
    blue: (u8, u8),
) -> Result<(), GraphicsError> {
    let channels = [red, green, blue];
    let mut combined_mask = 0u32;

    for (size, shift) in channels {
        if size == 0 || size > 8 || shift as u16 + size as u16 > 32 {
            return Err(GraphicsError::UnsupportedFormat);
        }

        let mask = ((1u32 << size) - 1) << shift;

        if combined_mask & mask != 0 {
            return Err(GraphicsError::UnsupportedFormat);
        }

        combined_mask |= mask;
    }

    Ok(())
}

// ============================================================
// DISPLAY INFORMATION AND ERRORS
// ============================================================

/// Information about the initialized display.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplayInfo {
    /// Visible width in pixels.
    pub width: usize,
    /// Visible height in pixels.
    pub height: usize,
    /// Distance between the starts of two rows in bytes.
    pub pitch: usize,
    /// Bits per pixel. Only 32 is supported.
    pub bits_per_pixel: u16,
    /// Size of the reported framebuffer region in bytes.
    pub framebuffer_size: usize,
}

/// Size of a rendered text block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextMetrics {
    /// Advance width of the widest line in pixels.
    ///
    /// The value includes the one-pixel gap that follows the last glyph.
    pub width: usize,
    /// Height of the rendered lines in pixels.
    ///
    /// The value excludes the gap below the last line.
    pub height: usize,
    /// Number of lines. An empty string has zero lines.
    pub lines: usize,
}

/// Errors returned by the graphics subsystem.
///
/// Every variant describes a rejected bootloader report. Drawing
/// operations never return errors; they clip instead.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GraphicsError {
    /// Limine returned no framebuffer response for the request.
    MissingResponse,
    /// The response reported no framebuffer, or a null framebuffer entry.
    NoFramebuffer,
    /// The geometry, pitch or size of the framebuffer is unusable.
    InvalidDimensions,
    /// The pixel format is not 32-bit RGB with valid channel masks.
    UnsupportedFormat,
    /// The framebuffer address is null or not 32-bit aligned.
    InvalidAddress,
}

// ============================================================
// BITMAP FONT
// ============================================================

/// Returns a 5x7 bitmap glyph.
///
/// Each row uses the five least significant bits, most significant bit
/// first. Lowercase input is folded to uppercase. Characters without a
/// glyph render as the fallback question mark.
fn glyph(character: char) -> [u8; GLYPH_HEIGHT] {
    match character.to_ascii_uppercase() {
        'A' => [14, 17, 17, 31, 17, 17, 17],
        'B' => [30, 17, 17, 30, 17, 17, 30],
        'C' => [14, 17, 16, 16, 16, 17, 14],
        'D' => [30, 17, 17, 17, 17, 17, 30],
        'E' => [31, 16, 16, 30, 16, 16, 31],
        'F' => [31, 16, 16, 30, 16, 16, 16],
        'G' => [14, 17, 16, 23, 17, 17, 15],
        'H' => [17, 17, 17, 31, 17, 17, 17],
        'I' => [14, 4, 4, 4, 4, 4, 14],
        'J' => [7, 2, 2, 2, 18, 18, 12],
        'K' => [17, 18, 20, 24, 20, 18, 17],
        'L' => [16, 16, 16, 16, 16, 16, 31],
        'M' => [17, 27, 21, 21, 17, 17, 17],
        'N' => [17, 25, 21, 19, 17, 17, 17],
        'O' => [14, 17, 17, 17, 17, 17, 14],
        'P' => [30, 17, 17, 30, 16, 16, 16],
        'Q' => [14, 17, 17, 17, 21, 18, 13],
        'R' => [30, 17, 17, 30, 20, 18, 17],
        'S' => [15, 16, 16, 14, 1, 1, 30],
        'T' => [31, 4, 4, 4, 4, 4, 4],
        'U' => [17, 17, 17, 17, 17, 17, 14],
        'V' => [17, 17, 17, 17, 17, 10, 4],
        'W' => [17, 17, 17, 21, 21, 21, 10],
        'X' => [17, 17, 10, 4, 10, 17, 17],
        'Y' => [17, 17, 10, 4, 4, 4, 4],
        'Z' => [31, 1, 2, 4, 8, 16, 31],

        '0' => [14, 17, 19, 21, 25, 17, 14],
        '1' => [4, 12, 4, 4, 4, 4, 14],
        '2' => [14, 17, 1, 2, 4, 8, 31],
        '3' => [30, 1, 1, 14, 1, 1, 30],
        '4' => [2, 6, 10, 18, 31, 2, 2],
        '5' => [31, 16, 16, 30, 1, 1, 30],
        '6' => [14, 16, 16, 30, 17, 17, 14],
        '7' => [31, 1, 2, 4, 8, 8, 8],
        '8' => [14, 17, 17, 14, 17, 17, 14],
        '9' => [14, 17, 17, 15, 1, 1, 14],

        ':' => [0, 4, 4, 0, 4, 4, 0],
        '-' => [0, 0, 0, 31, 0, 0, 0],
        '.' => [0, 0, 0, 0, 0, 12, 12],
        '/' => [1, 2, 2, 4, 8, 8, 16],
        '_' => [0, 0, 0, 0, 0, 0, 31],
        ' ' => [0, 0, 0, 0, 0, 0, 0],

        _ => [31, 17, 1, 2, 4, 0, 4],
    }
}

// ============================================================
// CLIPPING OUTCODES
// ============================================================

const OUT_LEFT: u8 = 1;
const OUT_RIGHT: u8 = 2;
const OUT_TOP: u8 = 4;
const OUT_BOTTOM: u8 = 8;

/// Intersects a line with a display edge and returns the boundary point.
///
/// `from` and `to` are the coordinate that changes along the line, and
/// `at` is the requested boundary on that axis. The caller guarantees
/// that `from != to`.
fn interpolate(start: i64, end: i64, from: i64, to: i64, at: i64) -> i64 {
    let delta = (end - start) as i128;
    let span = (to - from) as i128;
    let offset = (at - from) as i128;

    (start as i128 + delta * offset / span) as i64
}

// ============================================================
// FRAMEBUFFER
// ============================================================

/// Validated framebuffer geometry and color layout.
struct Framebuffer {
    address: *mut u8,
    width: usize,
    height: usize,
    pitch: usize,

    red_mask_size: u8,
    red_mask_shift: u8,

    green_mask_size: u8,
    green_mask_shift: u8,

    blue_mask_size: u8,
    blue_mask_shift: u8,
}

impl Framebuffer {
    /// Packs a color into the native pixel layout of the framebuffer.
    fn make_color(&self, color: Color) -> u32 {
        pack_channel(color.red, self.red_mask_size, self.red_mask_shift)
            | pack_channel(color.green, self.green_mask_size, self.green_mask_shift)
            | pack_channel(color.blue, self.blue_mask_size, self.blue_mask_shift)
    }

    /// Returns the byte offset of a visible pixel.
    ///
    /// The result is `None` when the pixel is outside the visible area or
    /// when the offset arithmetic overflows `usize`. Every write goes through
    /// this function, so no drawing operation can compute an address outside
    /// the region that initialization validated.
    fn checked_offset(&self, x: usize, y: usize) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }

        let row_offset = y.checked_mul(self.pitch)?;
        let column_offset = x.checked_mul(PIXEL_BYTES)?;

        row_offset.checked_add(column_offset)
    }

    /// Writes one packed pixel at a validated position.
    ///
    /// Positions outside the visible area are ignored, so a caller can never
    /// write to the framebuffer padding or beyond the reported region.
    fn write_pixel(&self, x: usize, y: usize, color: u32) {
        let Some(offset) = self.checked_offset(x, y) else {
            return;
        };

        // Safety: `checked_offset` proved that the pixel is visible and that
        // the byte offset fits in `usize`. The address is non-null and 4-byte
        // aligned, `pitch` is a multiple of four and at least `width * 4`, and
        // `pitch * height` was checked to fit in `usize` during
        // initialization. The offset therefore stays inside the framebuffer
        // region reported by the bootloader.
        unsafe {
            ptr::write_volatile(self.address.add(offset).cast::<u32>(), color);
        }
    }

    /// Fills a half-open span of one row.
    ///
    /// The bounds are clamped to the display. The row offset is calculated
    /// once per row.
    fn fill_row(&self, row: usize, left: usize, right: usize, color: u32) {
        let left = left.min(self.width);
        let right = right.min(self.width);

        if left >= right {
            return;
        }

        let Some(first) = self.checked_offset(left, row) else {
            return;
        };

        let span = (right - left).checked_mul(PIXEL_BYTES);
        let end = span.and_then(|span| first.checked_add(span));

        let Some(end) = end else {
            return;
        };

        let mut offset = first;

        while offset < end {
            // Safety: `first` and `end` were computed with checked arithmetic
            // and both stay inside the same visible row, so every offset in
            // the loop is a visible pixel of the validated framebuffer.
            unsafe {
                ptr::write_volatile(self.address.add(offset).cast::<u32>(), color);
            }

            offset += PIXEL_BYTES;
        }
    }

    /// Returns the visible part of a rectangle as exclusive bounds.
    ///
    /// The bounds are `(left, top, right, bottom)` where `right` and
    /// `bottom` are one past the last visible column and row.
    fn visible_bounds(
        &self,
        x: i64,
        y: i64,
        width: u32,
        height: u32,
    ) -> Option<(usize, usize, usize, usize)> {
        if width == 0 || height == 0 {
            return None;
        }

        let left = x.max(0);
        let top = y.max(0);
        let right = (x + width as i64).min(self.width as i64);
        let bottom = (y + height as i64).min(self.height as i64);

        if left >= right || top >= bottom {
            return None;
        }

        Some((left as usize, top as usize, right as usize, bottom as usize))
    }

    /// Fills a rectangle, clipped to the display.
    fn fill_rect(&self, x: i64, y: i64, width: u32, height: u32, color: u32) {
        let Some((left, top, right, bottom)) = self.visible_bounds(x, y, width, height) else {
            return;
        };

        for row in top..bottom {
            self.fill_row(row, left, right, color);
        }
    }

    /// Fills a span given in signed coordinates.
    ///
    /// `right` is exclusive.
    fn fill_span(&self, left: i64, right: i64, row: i64, color: u32) {
        if row < 0 || row as usize >= self.height || right <= left {
            return;
        }

        let width = self.width as i64;
        let left = left.clamp(0, width) as usize;
        let right = right.clamp(0, width) as usize;

        self.fill_row(row as usize, left, right, color);
    }

    /// Draws the outline of a rectangle, clipped to the display.
    fn draw_rect(&self, x: i64, y: i64, width: u32, height: u32, color: u32) {
        let Some((left, top, right, bottom)) = self.visible_bounds(x, y, width, height) else {
            return;
        };

        // True rectangle edges, before clipping.
        let rect_left = x;
        let rect_right = x + width as i64 - 1;
        let rect_top = y;
        let rect_bottom = y + height as i64 - 1;

        // Horizontal edges.
        for row in [rect_top, rect_bottom] {
            if row < 0 || row as usize >= self.height {
                continue;
            }

            self.fill_row(row as usize, left, right, color);
        }

        // Vertical edges, without the rows that the horizontal edges cover.
        let vertical_start = (rect_top + 1).max(top as i64) as usize;
        let vertical_end = rect_bottom.min(bottom as i64) as usize;

        for row in vertical_start..vertical_end {
            for column in [rect_left, rect_right] {
                if column < 0 || column as usize >= self.width {
                    continue;
                }

                self.write_pixel(column as usize, row, color);
            }
        }
    }

    /// Draws one horizontal line of `length` pixels.
    fn draw_horizontal_line(&self, x: i64, y: i64, length: u32, color: u32) {
        self.fill_rect(x, y, length, 1, color);
    }

    /// Draws one vertical line of `length` pixels.
    fn draw_vertical_line(&self, x: i64, y: i64, length: u32, color: u32) {
        self.fill_rect(x, y, 1, length, color);
    }

    /// Classifies a point against the display rectangle.
    fn out_code(&self, x: i64, y: i64) -> u8 {
        let mut code = 0u8;

        if x < 0 {
            code |= OUT_LEFT;
        } else if x >= self.width as i64 {
            code |= OUT_RIGHT;
        }

        if y < 0 {
            code |= OUT_TOP;
        } else if y >= self.height as i64 {
            code |= OUT_BOTTOM;
        }

        code
    }

    /// Clips a line to the display rectangle with the Cohen-Sutherland
    /// algorithm.
    ///
    /// Returns `None` when the line is completely outside. Every returned
    /// endpoint is inside the display.
    fn clip_line(
        &self,
        mut x0: i64,
        mut y0: i64,
        mut x1: i64,
        mut y1: i64,
    ) -> Option<(i64, i64, i64, i64)> {
        // Four iterations are enough for a convex rectangle. The limit keeps
        // a degenerate input from looping forever.
        for _ in 0..16 {
            let code0 = self.out_code(x0, y0);
            let code1 = self.out_code(x1, y1);

            if code0 == 0 && code1 == 0 {
                return Some((x0, y0, x1, y1));
            }

            if code0 & code1 != 0 {
                return None;
            }

            let code = if code0 != 0 { code0 } else { code1 };

            let (new_x, new_y) = if code & OUT_TOP != 0 {
                (interpolate(x0, x1, y0, y1, 0), 0)
            } else if code & OUT_BOTTOM != 0 {
                let boundary = self.height as i64 - 1;

                (interpolate(x0, x1, y0, y1, boundary), boundary)
            } else if code & OUT_RIGHT != 0 {
                let boundary = self.width as i64 - 1;

                (boundary, interpolate(y0, y1, x0, x1, boundary))
            } else {
                (0, interpolate(y0, y1, x0, x1, 0))
            };

            if code == code0 {
                x0 = new_x;
                y0 = new_y;
            } else {
                x1 = new_x;
                y1 = new_y;
            }
        }

        let max_x = self.width as i64 - 1;
        let max_y = self.height as i64 - 1;

        Some((
            x0.clamp(0, max_x),
            y0.clamp(0, max_y),
            x1.clamp(0, max_x),
            y1.clamp(0, max_y),
        ))
    }

    /// Draws a line between two points with integer Bresenham rasterization.
    fn draw_line(&self, x0: i64, y0: i64, x1: i64, y1: i64, color: u32) {
        let Some((start_x, start_y, end_x, end_y)) = self.clip_line(x0, y0, x1, y1) else {
            return;
        };

        let mut x = start_x;
        let mut y = start_y;

        let delta_x = (end_x - start_x).abs();
        let delta_y = -(end_y - start_y).abs();

        let step_x = if start_x < end_x { 1 } else { -1 };
        let step_y = if start_y < end_y { 1 } else { -1 };

        let mut error = delta_x + delta_y;

        loop {
            self.write_pixel(x as usize, y as usize, color);

            if x == end_x && y == end_y {
                break;
            }

            let doubled = 2 * error;

            if doubled >= delta_y {
                if x == end_x {
                    break;
                }

                error += delta_y;
                x += step_x;
            }

            if doubled <= delta_x {
                if y == end_y {
                    break;
                }

                error += delta_x;
                y += step_y;
            }
        }
    }

    /// Returns whether a circle can be drawn at a reasonable cost.
    ///
    /// A circle that does not touch the display is skipped, and a radius
    /// larger than the display width plus height is rejected. Such a radius
    /// would cost one loop iteration per pixel of radius, and the visible
    /// part is indistinguishable from a straight edge.
    fn circle_is_supported(&self, center_x: i64, center_y: i64, radius: i64) -> bool {
        let limit = (self.width + self.height) as i64;

        if radius > limit {
            return false;
        }

        center_x + radius >= 0
            && center_x - radius < self.width as i64
            && center_y + radius >= 0
            && center_y - radius < self.height as i64
    }

    /// Writes one point of a circle if it is visible.
    fn plot_point(&self, x: i64, y: i64, color: u32) {
        if x < 0 || y < 0 || x >= self.width as i64 || y >= self.height as i64 {
            return;
        }

        self.write_pixel(x as usize, y as usize, color);
    }

    /// Writes the eight symmetric points of one circle step.
    fn plot_circle_points(&self, center_x: i64, center_y: i64, x: i64, y: i64, color: u32) {
        for (offset_x, offset_y) in [
            (x, y),
            (-x, y),
            (x, -y),
            (-x, -y),
            (y, x),
            (-y, x),
            (y, -x),
            (-y, -x),
        ] {
            self.plot_point(center_x + offset_x, center_y + offset_y, color);
        }
    }

    /// Draws a circle outline with the integer midpoint algorithm.
    fn draw_circle(&self, center_x: i64, center_y: i64, radius: i64, color: u32) {
        if !self.circle_is_supported(center_x, center_y, radius) {
            return;
        }

        let mut x = radius;
        let mut y = 0i64;
        let mut error = 1 - radius;

        while x >= y {
            self.plot_circle_points(center_x, center_y, x, y, color);

            y += 1;

            if error < 0 {
                error += 2 * y + 1;
            } else {
                x -= 1;
                error += 2 * (y - x) + 1;
            }
        }
    }

    /// Draws a filled circle with the integer midpoint algorithm.
    ///
    /// Each step fills the horizontal spans of the mirrored rows, so only
    /// rows inside the display are written.
    fn fill_circle(&self, center_x: i64, center_y: i64, radius: i64, color: u32) {
        if !self.circle_is_supported(center_x, center_y, radius) {
            return;
        }

        let mut x = radius;
        let mut y = 0i64;
        let mut error = 1 - radius;

        while y <= x {
            let span_left = center_x - x;
            let span_right = center_x + x + 1;

            self.fill_span(span_left, span_right, center_y + y, color);
            self.fill_span(span_left, span_right, center_y - y, color);

            let inner_left = center_x - y;
            let inner_right = center_x + y + 1;

            self.fill_span(inner_left, inner_right, center_y + x, color);
            self.fill_span(inner_left, inner_right, center_y - x, color);

            y += 1;

            if error < 0 {
                error += 2 * y + 1;
            } else {
                x -= 1;
                error += 2 * (y - x) + 1;
            }
        }
    }

    /// Draws one glyph at a signed position.
    fn draw_character(&self, x: i64, y: i64, character: char, color: u32, scale: u32) {
        let scale_pixels = scale as i64;

        // Skip glyphs that are completely off-screen. This also keeps the
        // rectangle arithmetic below inside the `i64` range.
        let right = x.saturating_add((GLYPH_WIDTH as i64).saturating_mul(scale_pixels));
        let bottom = y.saturating_add((GLYPH_HEIGHT as i64).saturating_mul(scale_pixels));

        if right <= 0 || bottom <= 0 || x >= self.width as i64 || y >= self.height as i64 {
            return;
        }

        let bitmap = glyph(character);

        for (row, bits) in bitmap.iter().enumerate() {
            for column in 0..GLYPH_WIDTH {
                if bits & (1 << (GLYPH_WIDTH - 1 - column)) == 0 {
                    continue;
                }

                let pixel_x = x + (column as i64) * scale_pixels;
                let pixel_y = y + (row as i64) * scale_pixels;

                self.fill_rect(pixel_x, pixel_y, scale, scale, color);
            }
        }
    }

    /// Draws text with newline support.
    ///
    /// The cursor returns to the starting `x` on every new line.
    fn draw_text(&self, x: i64, y: i64, text: &str, color: u32, scale: u32) {
        let scale_pixels = scale as i64;
        let advance = (CHARACTER_ADVANCE as i64) * scale_pixels;
        let line_advance = (LINE_ADVANCE as i64) * scale_pixels;

        let mut cursor_x = x;
        let mut cursor_y = y;

        for character in text.chars() {
            match character {
                '\n' => {
                    cursor_x = x;
                    cursor_y = cursor_y.saturating_add(line_advance);
                }

                '\r' => {}

                _ => {
                    self.draw_character(cursor_x, cursor_y, character, color, scale);

                    cursor_x = cursor_x.saturating_add(advance);
                }
            }
        }
    }
}

// ============================================================
// PUBLIC DISPLAY API
// ============================================================

/// An initialized NOVA framebuffer display.
///
/// # Memory safety assumptions
///
/// A `Display` writes to the framebuffer address that the bootloader
/// reported. [`Display::from_limine`] checks that the report is complete,
/// that the geometry, pitch and size are consistent, that the address is
/// null-checked and 32-bit aligned, and that the color masks are valid.
///
/// Software checks cannot prove that the address is mapped, that it is
/// writable, or that the reported size is accurate. The Limine boot protocol
/// and the kernel memory map own that guarantee. Until the kernel installs
/// its own page table, the framebuffer relies on the mappings that the
/// bootloader left active.
///
/// The display keeps a raw pointer to bootloader memory. It must not outlive
/// that memory, and only one `Display` may write to a given framebuffer.
pub struct Display {
    framebuffer: Framebuffer,
    info: DisplayInfo,
}

impl Display {
    /// Creates a display from the Limine framebuffer response.
    ///
    /// Only the first reported framebuffer is used. Additional framebuffers
    /// are ignored; multi-display management is not implemented.
    ///
    /// # Safety
    ///
    /// `response` must be null or point to a readable `FramebufferResponse`
    /// that Limine filled. Its framebuffer array and every entry in it must
    /// be readable, and the selected framebuffer must stay mapped and
    /// writable for the lifetime of the returned display.
    pub unsafe fn from_limine(response: *mut FramebufferResponse) -> Result<Self, GraphicsError> {
        // `as_ref` requires a non-null pointer even when its result is only
        // checked afterwards, so reject null before dereferencing it.
        if response.is_null() {
            return Err(GraphicsError::MissingResponse);
        }

        let response = unsafe { response.as_ref() }.ok_or(GraphicsError::MissingResponse)?;

        if response.framebuffer_count == 0 || response.framebuffers.is_null() {
            return Err(GraphicsError::NoFramebuffer);
        }

        // Safety: the caller guarantees that the framebuffer array is
        // readable and holds at least one entry.
        let framebuffer_pointer = unsafe { ptr::read_volatile(response.framebuffers) };

        let framebuffer =
            unsafe { framebuffer_pointer.as_ref() }.ok_or(GraphicsError::NoFramebuffer)?;

        Self::from_framebuffer(framebuffer)
    }

    /// Validates one framebuffer report and builds the display.
    fn from_framebuffer(framebuffer: &LimineFramebuffer) -> Result<Self, GraphicsError> {
        if framebuffer.width == 0 || framebuffer.height == 0 {
            return Err(GraphicsError::InvalidDimensions);
        }

        if framebuffer.bpp != 32 || framebuffer.memory_model != FRAMEBUFFER_RGB {
            return Err(GraphicsError::UnsupportedFormat);
        }

        let width =
            usize::try_from(framebuffer.width).map_err(|_| GraphicsError::InvalidDimensions)?;

        let height =
            usize::try_from(framebuffer.height).map_err(|_| GraphicsError::InvalidDimensions)?;

        let pitch =
            usize::try_from(framebuffer.pitch).map_err(|_| GraphicsError::InvalidDimensions)?;

        if width > MAX_DIMENSION || height > MAX_DIMENSION {
            return Err(GraphicsError::InvalidDimensions);
        }

        let minimum_pitch = width
            .checked_mul(4)
            .ok_or(GraphicsError::InvalidDimensions)?;

        let framebuffer_size = pitch
            .checked_mul(height)
            .ok_or(GraphicsError::InvalidDimensions)?;

        if pitch < minimum_pitch || pitch % 4 != 0 {
            return Err(GraphicsError::InvalidDimensions);
        }

        let address = framebuffer.address.cast::<u8>();

        if address.is_null() || !(address as usize).is_multiple_of(4) {
            return Err(GraphicsError::InvalidAddress);
        }

        validate_channel_masks(
            (framebuffer.red_mask_size, framebuffer.red_mask_shift),
            (framebuffer.green_mask_size, framebuffer.green_mask_shift),
            (framebuffer.blue_mask_size, framebuffer.blue_mask_shift),
        )?;

        let bits_per_pixel = framebuffer.bpp;

        let framebuffer = Framebuffer {
            address,
            width,
            height,
            pitch,

            red_mask_size: framebuffer.red_mask_size,
            red_mask_shift: framebuffer.red_mask_shift,

            green_mask_size: framebuffer.green_mask_size,
            green_mask_shift: framebuffer.green_mask_shift,

            blue_mask_size: framebuffer.blue_mask_size,
            blue_mask_shift: framebuffer.blue_mask_shift,
        };

        Ok(Self {
            framebuffer,
            info: DisplayInfo {
                width,
                height,
                pitch,
                bits_per_pixel,
                framebuffer_size,
            },
        })
    }

    /// Returns information about the active display.
    pub const fn info(&self) -> DisplayInfo {
        self.info
    }

    /// Returns the size of `text` at `scale`.
    ///
    /// Newlines start a new line. A scale of zero is treated as one. The
    /// empty string measures as zero pixels and zero lines.
    pub fn measure_text(&self, text: &str, scale: u32) -> TextMetrics {
        if text.is_empty() {
            return TextMetrics {
                width: 0,
                height: 0,
                lines: 0,
            };
        }

        let scale = scale.max(1) as usize;

        let mut lines = 1usize;
        let mut current = 0usize;
        let mut widest = 0usize;

        for character in text.chars() {
            match character {
                '\n' => {
                    widest = widest.max(current);
                    current = 0;
                    lines += 1;
                }

                // `draw_text` ignores carriage returns, so they must not
                // affect the measured width either.
                '\r' => {}

                _ => current += 1,
            }
        }

        widest = widest.max(current);

        let width = widest
            .saturating_mul(CHARACTER_ADVANCE)
            .saturating_mul(scale);

        let height = lines
            .saturating_mul(GLYPH_HEIGHT)
            .saturating_add((lines - 1).saturating_mul(LINE_ADVANCE - GLYPH_HEIGHT))
            .saturating_mul(scale);

        TextMetrics {
            width,
            height,
            lines,
        }
    }

    /// Clears the display with one color.
    ///
    /// Only visible pixels are written, so framebuffer padding keeps its
    /// previous contents.
    pub fn clear(&mut self, color: Color) {
        let packed = self.framebuffer.make_color(color);

        for row in 0..self.framebuffer.height {
            self.framebuffer
                .fill_row(row, 0, self.framebuffer.width, packed);
        }
    }

    /// Draws one pixel.
    ///
    /// Coordinates outside the display are ignored.
    pub fn draw_pixel(&mut self, x: i32, y: i32, color: Color) {
        if x < 0 || y < 0 {
            return;
        }

        let packed = self.framebuffer.make_color(color);

        self.framebuffer.write_pixel(x as usize, y as usize, packed);
    }

    /// Draws a filled rectangle.
    ///
    /// The rectangle is clipped to the display. Zero-sized rectangles draw
    /// nothing.
    pub fn fill_rect(&mut self, x: i32, y: i32, width: u32, height: u32, color: Color) {
        let packed = self.framebuffer.make_color(color);

        self.framebuffer
            .fill_rect(x as i64, y as i64, width, height, packed);
    }

    /// Draws a one-pixel rectangle outline.
    ///
    /// The outline follows the true rectangle edges, so a partially visible
    /// rectangle keeps its interior unfilled.
    pub fn draw_rect(&mut self, x: i32, y: i32, width: u32, height: u32, color: Color) {
        let packed = self.framebuffer.make_color(color);

        self.framebuffer
            .draw_rect(x as i64, y as i64, width, height, packed);
    }

    /// Draws a horizontal line of `length` pixels.
    pub fn draw_horizontal_line(&mut self, x: i32, y: i32, length: u32, color: Color) {
        let packed = self.framebuffer.make_color(color);

        self.framebuffer
            .draw_horizontal_line(x as i64, y as i64, length, packed);
    }

    /// Draws a vertical line of `length` pixels.
    pub fn draw_vertical_line(&mut self, x: i32, y: i32, length: u32, color: Color) {
        let packed = self.framebuffer.make_color(color);

        self.framebuffer
            .draw_vertical_line(x as i64, y as i64, length, packed);
    }

    /// Draws a line between two points.
    ///
    /// The line is clipped to the display before it is rasterized.
    pub fn draw_line(&mut self, start_x: i32, start_y: i32, end_x: i32, end_y: i32, color: Color) {
        let packed = self.framebuffer.make_color(color);

        self.framebuffer.draw_line(
            start_x as i64,
            start_y as i64,
            end_x as i64,
            end_y as i64,
            packed,
        );
    }

    /// Draws a one-pixel circle outline.
    ///
    /// A radius of zero draws a single pixel.
    pub fn draw_circle(&mut self, center_x: i32, center_y: i32, radius: u32, color: Color) {
        let packed = self.framebuffer.make_color(color);

        self.framebuffer
            .draw_circle(center_x as i64, center_y as i64, radius as i64, packed);
    }

    /// Draws a filled circle.
    pub fn fill_circle(&mut self, center_x: i32, center_y: i32, radius: u32, color: Color) {
        let packed = self.framebuffer.make_color(color);

        self.framebuffer
            .fill_circle(center_x as i64, center_y as i64, radius as i64, packed);
    }

    /// Draws one character with the 5x7 bitmap font.
    ///
    /// Lowercase input uses the uppercase glyph. A character without a glyph
    /// draws the fallback question mark, so line-breaking characters are not
    /// special here. A scale of zero is treated as one. The glyph is clipped
    /// to the display.
    ///
    /// This is the primitive that [`Display::draw_text`] builds on. Use it
    /// for single glyphs, or for a character grid that positions each cell
    /// itself.
    pub fn draw_char(&mut self, x: i32, y: i32, character: char, color: Color, scale: u32) {
        let packed = self.framebuffer.make_color(color);
        let scale = scale.max(1);

        self.framebuffer
            .draw_character(x as i64, y as i64, character, packed, scale);
    }

    /// Draws text centred horizontally on the display.
    ///
    /// The whole text block is centred using [`Display::measure_text`], so
    /// callers never repeat the alignment arithmetic. `y` is the top of the
    /// block. The measured size is returned for further layout.
    ///
    /// A text block wider than the display starts at column zero.
    pub fn draw_text_centered(
        &mut self,
        y: i32,
        text: &str,
        color: Color,
        scale: u32,
    ) -> TextMetrics {
        let metrics = self.measure_text(text, scale);
        let x = self.info.width.saturating_sub(metrics.width) / 2;

        self.draw_text(x as i32, y, text, color, scale);

        metrics
    }

    /// Presents one bounded rectangle of canonical XRGB8888 pixels.
    ///
    /// The pixel buffer is tightly packed, row-major, and the first pixel is
    /// the top-left corner of the destination rectangle. The rectangle must
    /// lie fully inside the visible display and the buffer must hold every
    /// pixel. The kernel converts each color into the framebuffer's native
    /// channel layout. Returns false without writing when any check fails.
    pub fn present_xrgb8888(
        &mut self,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        pixels: &[u32],
    ) -> bool {
        let Some(right) = x.checked_add(width) else {
            return false;
        };
        let Some(bottom) = y.checked_add(height) else {
            return false;
        };
        let Some(count) = width.checked_mul(height) else {
            return false;
        };

        if width == 0
            || height == 0
            || right > self.info.width
            || bottom > self.info.height
            || pixels.len() < count
        {
            return false;
        }

        for row in 0..height {
            for column in 0..width {
                let pixel = pixels[row * width + column];
                let color = Color::new(
                    ((pixel >> 16) & 0xff) as u8,
                    ((pixel >> 8) & 0xff) as u8,
                    (pixel & 0xff) as u8,
                );
                let packed = self.framebuffer.make_color(color);

                self.framebuffer.write_pixel(x + column, y + row, packed);
            }
        }

        true
    }

    /// Draws bitmap text.
    ///
    /// `\n` starts a new line at the original `x`. `\r` is ignored. A scale
    /// of zero is treated as one. Text is clipped to the display.
    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, color: Color, scale: u32) {
        let packed = self.framebuffer.make_color(color);
        let scale = scale.max(1);

        self.framebuffer
            .draw_text(x as i64, y as i64, text, packed, scale);
    }
}

// ============================================================
// UNIT TESTS
// ============================================================

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
