#![allow(dead_code)]

//! NOVA OS early framebuffer graphics.
//!
//! Initial implementation:
//! - UEFI GOP framebuffer supplied through Limine.
//! - 32-bit RGB pixel format.
//! - Direct pixel drawing.
//! - Basic rectangles and bitmap text.
//! - No heap allocation required.

use core::ptr;

use nova_boot_protocol::{FRAMEBUFFER_RGB, FramebufferResponse, LimineFramebuffer};

// ============================================================
// GRAPHICS INFORMATION
// ============================================================

/// Information about the initialized display.
pub struct DisplayInfo {
    pub width: usize,
    pub height: usize,
    pub pitch: usize,
    pub bits_per_pixel: u16,
}

/// Errors returned during framebuffer initialization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GraphicsError {
    MissingResponse,
    NoFramebuffer,
    InvalidDimensions,
    UnsupportedFormat,
    InvalidAddress,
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
    /// Converts an RGB channel into its framebuffer bit position.
    fn pack_channel(value: u8, size: u8, shift: u8) -> u32 {
        let maximum = (1u32 << size) - 1;

        let scaled = (value as u32 * maximum + 127) / 255;

        scaled << shift
    }

    /// Converts RGB values into the framebuffer pixel format.
    fn make_color(&self, red: u8, green: u8, blue: u8) -> u32 {
        Self::pack_channel(red, self.red_mask_size, self.red_mask_shift)
            | Self::pack_channel(green, self.green_mask_size, self.green_mask_shift)
            | Self::pack_channel(blue, self.blue_mask_size, self.blue_mask_shift)
    }

    /// Writes one pixel to the framebuffer.
    fn draw_pixel(&self, x: usize, y: usize, color: u32) {
        if x >= self.width || y >= self.height {
            return;
        }

        let offset = y * self.pitch + x * 4;

        unsafe {
            ptr::write_volatile(self.address.add(offset).cast::<u32>(), color);
        }
    }

    /// Clears the display using one solid color.
    fn clear(&self, color: u32) {
        for y in 0..self.height {
            for x in 0..self.width {
                self.draw_pixel(x, y, color);
            }
        }
    }

    /// Draws a filled rectangle.
    fn fill_rect(&self, x: usize, y: usize, width: usize, height: usize, color: u32) {
        let end_x = x.saturating_add(width).min(self.width);
        let end_y = y.saturating_add(height).min(self.height);

        for pixel_y in y..end_y {
            for pixel_x in x..end_x {
                self.draw_pixel(pixel_x, pixel_y, color);
            }
        }
    }

    /// Draws a single character using a 5x7 bitmap.
    fn draw_character(&self, x: usize, y: usize, character: char, color: u32, scale: usize) {
        let glyph = glyph(character);

        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..5 {
                if bits & (1 << (4 - column)) != 0 {
                    self.fill_rect(x + column * scale, y + row * scale, scale, scale, color);
                }
            }
        }
    }

    /// Draws a string using the built-in bitmap font.
    fn draw_text(&self, x: usize, y: usize, text: &str, color: u32, scale: usize) {
        let mut cursor_x = x;

        for character in text.chars() {
            self.draw_character(cursor_x, y, character, color, scale);

            cursor_x = cursor_x.saturating_add(6 * scale);
        }
    }
}

// ============================================================
// BASIC BITMAP FONT
// ============================================================

/// Returns a 5x7 bitmap glyph.
///
/// Each bit represents one horizontal pixel.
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
        '|' => [4, 4, 4, 4, 4, 4, 4],
        ' ' => [0, 0, 0, 0, 0, 0, 0],

        _ => [31, 17, 1, 2, 4, 0, 4],
    }
}

// ============================================================
// DISPLAY INITIALIZATION
// ============================================================

/// Initializes graphics using the framebuffer supplied by Limine.
///
/// # Safety
///
/// The response and all framebuffer pointers must refer to valid
/// Limine-provided memory that remains accessible during initialization.
pub unsafe fn initialize(response: *mut FramebufferResponse) -> Result<DisplayInfo, GraphicsError> {
    let response = unsafe { response.as_ref() }.ok_or(GraphicsError::MissingResponse)?;

    if response.framebuffer_count == 0 || response.framebuffers.is_null() {
        return Err(GraphicsError::NoFramebuffer);
    }

    let framebuffer_pointer = unsafe { ptr::read_volatile(response.framebuffers) };

    let framebuffer =
        unsafe { framebuffer_pointer.as_ref() }.ok_or(GraphicsError::NoFramebuffer)?;

    initialize_framebuffer(framebuffer)
}

/// Validates and initializes the first available framebuffer.
fn initialize_framebuffer(framebuffer: &LimineFramebuffer) -> Result<DisplayInfo, GraphicsError> {
    if framebuffer.width == 0 || framebuffer.height == 0 {
        return Err(GraphicsError::InvalidDimensions);
    }

    if framebuffer.bpp != 32 || framebuffer.memory_model != FRAMEBUFFER_RGB {
        return Err(GraphicsError::UnsupportedFormat);
    }

    let width = usize::try_from(framebuffer.width).map_err(|_| GraphicsError::InvalidDimensions)?;

    let height =
        usize::try_from(framebuffer.height).map_err(|_| GraphicsError::InvalidDimensions)?;

    let pitch = usize::try_from(framebuffer.pitch).map_err(|_| GraphicsError::InvalidDimensions)?;

    let minimum_pitch = width
        .checked_mul(4)
        .ok_or(GraphicsError::InvalidDimensions)?;

    let _buffer_size = pitch
        .checked_mul(height)
        .ok_or(GraphicsError::InvalidDimensions)?;

    if pitch < minimum_pitch || pitch % 4 != 0 {
        return Err(GraphicsError::InvalidDimensions);
    }

    let address = framebuffer.address.cast::<u8>();

    if address.is_null() || (address as usize) % 4 != 0 {
        return Err(GraphicsError::InvalidAddress);
    }

    let masks = [
        (framebuffer.red_mask_size, framebuffer.red_mask_shift),
        (framebuffer.green_mask_size, framebuffer.green_mask_shift),
        (framebuffer.blue_mask_size, framebuffer.blue_mask_shift),
    ];

    for (size, shift) in masks {
        if size == 0 || size > 8 || shift as u16 + size as u16 > 32 {
            return Err(GraphicsError::UnsupportedFormat);
        }
    }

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

    render_initial_screen(&display);

    Ok(DisplayInfo {
        width,
        height,
        pitch,
        bits_per_pixel: framebuffer.bpp,
    })
}

// ============================================================
// FIRST NOVA SCREEN
// ============================================================

/// Draws the first NOVA graphical boot screen.
fn render_initial_screen(display: &Framebuffer) {
    let background = display.make_color(9, 14, 28);
    let accent = display.make_color(55, 160, 255);
    let white = display.make_color(240, 245, 255);
    let secondary = display.make_color(145, 165, 195);

    // Background.
    display.clear(background);

    // Top and bottom accent lines.
    display.fill_rect(0, 0, display.width, 4, accent);

    display.fill_rect(
        0,
        display.height.saturating_sub(4),
        display.width,
        4,
        accent,
    );

    // Central accent panel.
    let panel_width = display.width * 3 / 4;
    let panel_x = display.width.saturating_sub(panel_width) / 2;
    let panel_y = display.height / 2;

    display.fill_rect(panel_x, panel_y, panel_width, 2, accent);

    // Main NOVA OS title.
    let title = "NOVA OS";
    let title_scale = 5;
    let title_width = title.len() * 6 * title_scale;
    let title_x = display.width.saturating_sub(title_width) / 2;
    let title_y = display.height / 2 - 75;

    display.draw_text(title_x, title_y, title, white, title_scale);

    // Graphics status.
    let subtitle = "GRAPHICS INITIALIZED";
    let subtitle_scale = 2;
    let subtitle_width = subtitle.len() * 6 * subtitle_scale;
    let subtitle_x = display.width.saturating_sub(subtitle_width) / 2;

    display.draw_text(
        subtitle_x,
        display.height / 2 + 30,
        subtitle,
        accent,
        subtitle_scale,
    );

    // Boot information.
    let footer = "UEFI - LIMINE - X86_64";

    display.draw_text(24, display.height.saturating_sub(35), footer, secondary, 1);
}
