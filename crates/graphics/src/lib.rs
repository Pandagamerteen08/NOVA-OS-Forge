#![no_std]

//! NOVA OS graphics subsystem.
//!
//! Provides:
//! - Limine framebuffer initialization.
//! - RGB color management.
//! - Pixel drawing.
//! - Screen clearing.
//! - Filled and outlined rectangles.
//! - Bitmap text rendering.
//!
//! This module does not require heap allocation.

use core::ptr;

use nova_boot_protocol::{FRAMEBUFFER_RGB, FramebufferResponse, LimineFramebuffer};

// ============================================================
// COLOR
// ============================================================

/// RGB color used by the NOVA graphics subsystem.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Color {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

impl Color {
    pub const BLACK: Self = Self::new(0, 0, 0);
    pub const WHITE: Self = Self::new(255, 255, 255);
    pub const NOVA_BACKGROUND: Self = Self::new(9, 14, 28);
    pub const NOVA_ACCENT: Self = Self::new(55, 160, 255);
    pub const NOVA_TEXT: Self = Self::new(240, 245, 255);
    pub const NOVA_SECONDARY: Self = Self::new(145, 165, 195);

    pub const fn new(red: u8, green: u8, blue: u8) -> Self {
        Self { red, green, blue }
    }
}

// ============================================================
// DISPLAY INFORMATION
// ============================================================

/// Information about the initialized display.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplayInfo {
    pub width: usize,
    pub height: usize,
    pub pitch: usize,
    pub bits_per_pixel: u16,
    pub framebuffer_size: usize,
}

/// Errors returned by the graphics subsystem.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GraphicsError {
    MissingResponse,
    NoFramebuffer,
    InvalidDimensions,
    UnsupportedFormat,
    InvalidAddress,
}

// ============================================================
// COLOR FORMAT VALIDATION
// ============================================================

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

fn pack_channel(value: u8, size: u8, shift: u8) -> u32 {
    let maximum = (1u32 << size) - 1;
    let scaled = (value as u32 * maximum + 127) / 255;

    scaled << shift
}

// ============================================================
// FRAMEBUFFER
// ============================================================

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
    fn make_color(&self, color: Color) -> u32 {
        pack_channel(
            color.red,
            self.red_mask_size,
            self.red_mask_shift,
        ) | pack_channel(
            color.green,
            self.green_mask_size,
            self.green_mask_shift,
        ) | pack_channel(
            color.blue,
            self.blue_mask_size,
            self.blue_mask_shift,
        )
    }

    fn draw_pixel(&self, x: usize, y: usize, color: u32) {
        if x >= self.width || y >= self.height {
            return;
        }

        let offset = y * self.pitch + x * 4;

        unsafe {
            ptr::write_volatile(
                self.address.add(offset).cast::<u32>(),
                color,
            );
        }
    }

    fn clear(&self, color: u32) {
        for y in 0..self.height {
            for x in 0..self.width {
                self.draw_pixel(x, y, color);
            }
        }
    }

    fn fill_rect(
        &self,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        color: u32,
    ) {
        let start_x = x.min(self.width);
        let start_y = y.min(self.height);

        let end_x = x.saturating_add(width).min(self.width);
        let end_y = y.saturating_add(height).min(self.height);

        for pixel_y in start_y..end_y {
            for pixel_x in start_x..end_x {
                self.draw_pixel(pixel_x, pixel_y, color);
            }
        }
    }

    fn draw_rect(
        &self,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        color: u32,
    ) {
        if width == 0 || height == 0 {
            return;
        }

        self.fill_rect(x, y, width, 1, color);

        if height > 1 {
            self.fill_rect(
                x,
                y.saturating_add(height - 1),
                width,
                1,
                color,
            );
        }

        self.fill_rect(x, y, 1, height, color);

        if width > 1 {
            self.fill_rect(
                x.saturating_add(width - 1),
                y,
                1,
                height,
                color,
            );
        }
    }

    fn draw_character(
        &self,
        x: usize,
        y: usize,
        character: char,
        color: u32,
        scale: usize,
    ) {
        let glyph = glyph(character);
        let scale = scale.max(1);

        for (row, bits) in glyph.iter().enumerate() {
            for column in 0usize..5 {
                if bits & (1 << (4 - column)) != 0 {
                    let pixel_x =
                        x.saturating_add(column.saturating_mul(scale));

                    let pixel_y =
                        y.saturating_add(row.saturating_mul(scale));

                    self.fill_rect(
                        pixel_x,
                        pixel_y,
                        scale,
                        scale,
                        color,
                    );
                }
            }
        }
    }

    fn draw_text(
        &self,
        x: usize,
        y: usize,
        text: &str,
        color: u32,
        scale: usize,
    ) {
        let scale = scale.max(1);
        let mut cursor_x = x;

        for character in text.chars() {
            self.draw_character(
                cursor_x,
                y,
                character,
                color,
                scale,
            );

            cursor_x =
                cursor_x.saturating_add(6usize.saturating_mul(scale));
        }
    }
}

// ============================================================
// BITMAP FONT
// ============================================================

/// Returns a 5x7 bitmap glyph.
fn glyph(character: char) -> [u8; 7] {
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
// PUBLIC DISPLAY API
// ============================================================

/// Initialized NOVA framebuffer display.
pub struct Display {
    framebuffer: Framebuffer,
    info: DisplayInfo,
}

impl Display {
    /// Creates a display using the framebuffer provided by Limine.
    ///
    /// # Safety
    ///
    /// The response and its framebuffer pointers must refer to valid,
    /// accessible Limine memory. The framebuffer must remain mapped
    /// and writable for the lifetime of this display.
    pub unsafe fn from_limine(
        response: *mut FramebufferResponse,
    ) -> Result<Self, GraphicsError> {
        let response = unsafe {
            response.as_ref()
        }
        .ok_or(GraphicsError::MissingResponse)?;

        if response.framebuffer_count == 0
            || response.framebuffers.is_null()
        {
            return Err(GraphicsError::NoFramebuffer);
        }

        let framebuffer_pointer = unsafe {
            ptr::read_volatile(response.framebuffers)
        };

        let framebuffer = unsafe {
            framebuffer_pointer.as_ref()
        }
        .ok_or(GraphicsError::NoFramebuffer)?;

        Self::from_framebuffer(framebuffer)
    }

    fn from_framebuffer(
        framebuffer: &LimineFramebuffer,
    ) -> Result<Self, GraphicsError> {
        if framebuffer.width == 0 || framebuffer.height == 0 {
            return Err(GraphicsError::InvalidDimensions);
        }

        if framebuffer.bpp != 32
            || framebuffer.memory_model != FRAMEBUFFER_RGB
        {
            return Err(GraphicsError::UnsupportedFormat);
        }

        let width = usize::try_from(framebuffer.width)
            .map_err(|_| GraphicsError::InvalidDimensions)?;

        let height = usize::try_from(framebuffer.height)
            .map_err(|_| GraphicsError::InvalidDimensions)?;

        let pitch = usize::try_from(framebuffer.pitch)
            .map_err(|_| GraphicsError::InvalidDimensions)?;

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

        let display = Framebuffer {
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
            framebuffer: display,
            info: DisplayInfo {
                width,
                height,
                pitch,
                bits_per_pixel: framebuffer.bpp,
                framebuffer_size,
            },
        })
    }

    /// Returns information about the active display.
    pub const fn info(&self) -> DisplayInfo {
        self.info
    }

    /// Clears the entire display.
    pub fn clear(&mut self, color: Color) {
        let packed = self.framebuffer.make_color(color);
        self.framebuffer.clear(packed);
    }

    /// Draws one pixel.
    pub fn draw_pixel(&mut self, x: usize, y: usize, color: Color) {
        let packed = self.framebuffer.make_color(color);
        self.framebuffer.draw_pixel(x, y, packed);
    }

    /// Draws a filled rectangle.
    pub fn fill_rect(
        &mut self,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        color: Color,
    ) {
        let packed = self.framebuffer.make_color(color);

        self.framebuffer.fill_rect(
            x,
            y,
            width,
            height,
            packed,
        );
    }

    /// Draws a rectangular outline.
    pub fn draw_rect(
        &mut self,
        x: usize,
        y: usize,
        width: usize,
        height: usize,
        color: Color,
    ) {
        let packed = self.framebuffer.make_color(color);

        self.framebuffer.draw_rect(
            x,
            y,
            width,
            height,
            packed,
        );
    }

    /// Draws bitmap text.
    pub fn draw_text(
        &mut self,
        x: usize,
        y: usize,
        text: &str,
        color: Color,
        scale: usize,
    ) {
        let packed = self.framebuffer.make_color(color);

        self.framebuffer.draw_text(
            x,
            y,
            text,
            packed,
            scale,
        );
    }
}

// ============================================================
// INITIAL UNIT TESTS
// ============================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_full_intensity_red_channel() {
        assert_eq!(pack_channel(255, 8, 16), 0x00ff_0000);
    }

    #[test]
    fn packs_full_intensity_green_channel() {
        assert_eq!(pack_channel(255, 8, 8), 0x0000_ff00);
    }

    #[test]
    fn packs_full_intensity_blue_channel() {
        assert_eq!(pack_channel(255, 8, 0), 0x0000_00ff);
    }

    #[test]
    fn accepts_standard_rgb_masks() {
        assert_eq!(
            validate_channel_masks(
                (8, 16),
                (8, 8),
                (8, 0),
            ),
            Ok(())
        );
    }

    #[test]
    fn rejects_overlapping_color_masks() {
        assert_eq!(
            validate_channel_masks(
                (8, 16),
                (8, 16),
                (8, 0),
            ),
            Err(GraphicsError::UnsupportedFormat)
        );
    }

    #[test]
    fn rejects_invalid_color_mask_size() {
        assert_eq!(
            validate_channel_masks(
                (9, 16),
                (8, 8),
                (8, 0),
            ),
            Err(GraphicsError::UnsupportedFormat)
        );
    }

    #[test]
    fn rejects_color_mask_outside_pixel() {
        assert_eq!(
            validate_channel_masks(
                (8, 25),
                (8, 8),
                (8, 0),
            ),
            Err(GraphicsError::UnsupportedFormat)
        );
    }
}
