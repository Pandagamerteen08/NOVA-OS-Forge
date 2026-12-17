//! Software pixel drawing helpers for neutral window decorations.

use nova_ui::Rect;

/// Desktop background colour (dark neutral blue-black).
pub const BACKGROUND: u32 = 0x00_10_18_28;
/// Unfocused neutral window border.
pub const BORDER_UNFOCUSED: u32 = 0x00_3A_46_5A;
/// Focused window accent border.
pub const ACCENT_FOCUS: u32 = 0x00_4C_9A_FF;
/// Neutral title bar fill.
pub const TITLE_BAR: u32 = 0x00_1C_25_35;
/// Empty content area colour.
pub const CONTENT_EMPTY: u32 = 0x00_0A_0E_16;
/// Close-button hover/pressed accent and close glyph colour.
pub const CLOSE_BUTTON: u32 = 0x00_D9_4A_4A;
/// Focused title text mark colour.
pub const TITLE_MARK_FOCUSED: u32 = 0x00_E8_EF_FF;
/// Unfocused title text mark colour.
pub const TITLE_MARK_UNFOCUSED: u32 = 0x00_9A_A8_C0;

/// Returns the canonical 24-bit XRGB8888 value (`0x00RRGGBB`).
pub const fn pixel(color: u32) -> u32 {
    color & 0x00FF_FFFF
}

fn display_bounds(display_width: u32, display_height: u32) -> Rect {
    Rect::new(0, 0, display_width, display_height)
}

/// Clips a rectangle to the display and an optional damage clip.
pub(crate) fn clipped(
    rect: Rect,
    clip: Rect,
    display_width: u32,
    display_height: u32,
) -> Option<Rect> {
    let screen = display_bounds(display_width, display_height);
    rect.clip(clip).clip(screen).into_nonempty()
}

trait IntoNonEmpty {
    fn into_nonempty(self) -> Option<Rect>;
}

impl IntoNonEmpty for Rect {
    fn into_nonempty(self) -> Option<Rect> {
        if self.is_empty() { None } else { Some(self) }
    }
}

/// Validates that the output buffer covers exactly the display.
pub(crate) fn validate_output(
    pixels: &[u32],
    display_width: u32,
    display_height: u32,
) -> Result<usize, ()> {
    let expected = (display_width as usize)
        .checked_mul(display_height as usize)
        .ok_or(())?;
    if expected == 0 || pixels.len() != expected {
        return Err(());
    }
    Ok(expected)
}

/// Fills a clipped rectangle with one canonical pixel colour.
pub(crate) fn fill_rect(
    pixels: &mut [u32],
    display_width: u32,
    display_height: u32,
    rect: Rect,
    clip: Rect,
    color: u32,
) {
    let Some(area) = clipped(rect, clip, display_width, display_height) else {
        return;
    };
    let value = pixel(color);
    let x0 = area.x as usize;
    let y0 = area.y as usize;
    let x1 = x0.saturating_add(area.width as usize);
    let y1 = y0.saturating_add(area.height as usize);
    let stride = display_width as usize;
    for y in y0..y1 {
        let row = y * stride;
        for x in x0..x1 {
            if let Some(slot) = pixels.get_mut(row + x) {
                *slot = value;
            }
        }
    }
}

/// Draws a one-pixel rectangle outline, clipped to `clip`.
pub(crate) fn stroke_rect(
    pixels: &mut [u32],
    display_width: u32,
    display_height: u32,
    rect: Rect,
    clip: Rect,
    color: u32,
) {
    let Some(area) = clipped(rect, clip, display_width, display_height) else {
        return;
    };
    if area.width == 0 || area.height == 0 {
        return;
    }
    // Top and bottom edges.
    fill_rect(
        pixels,
        display_width,
        display_height,
        Rect::new(area.x, area.y, area.width, 1),
        clip,
        color,
    );
    fill_rect(
        pixels,
        display_width,
        display_height,
        Rect::new(area.x, area.y + area.height as i32 - 1, area.width, 1),
        clip,
        color,
    );
    // Left and right edges.
    fill_rect(
        pixels,
        display_width,
        display_height,
        Rect::new(area.x, area.y, 1, area.height),
        clip,
        color,
    );
    fill_rect(
        pixels,
        display_width,
        display_height,
        Rect::new(area.x + area.width as i32 - 1, area.y, 1, area.height),
        clip,
        color,
    );
}

/// Draws a clipped line with integer Bresenham stepping.
pub(crate) fn draw_line(
    pixels: &mut [u32],
    display_width: u32,
    display_height: u32,
    start_x: i32,
    start_y: i32,
    end_x: i32,
    end_y: i32,
    clip: Rect,
    color: u32,
) {
    let clip = clip.clip(display_bounds(display_width, display_height));
    if clip.is_empty() {
        return;
    }
    let value = pixel(color);
    let mut x = start_x;
    let mut y = start_y;
    let dx = (end_x - start_x).abs();
    let sx = if start_x < end_x { 1 } else { -1 };
    let dy = -(end_y - start_y).abs();
    let sy = if start_y < end_y { 1 } else { -1 };
    let mut error = dx + dy;
    // Bound the loop by the maximum coordinate span to keep malformed input
    // from walking an unbounded path.
    let max_steps = (dx as i64 + dy as i64).min(8192);
    let mut steps = 0i64;
    while steps <= max_steps {
        if x >= clip.x
            && y >= clip.y
            && i64::from(x) < clip.right()
            && i64::from(y) < clip.bottom()
        {
            let stride = display_width as usize;
            let index = (y as usize) * stride + (x as usize);
            if let Some(slot) = pixels.get_mut(index) {
                *slot = value;
            }
        }
        if x == end_x && y == end_y {
            break;
        }
        let error2 = error.saturating_mul(2);
        if error2 >= dy {
            error += dy;
            x += sx;
        }
        if error2 <= dx {
            error += dx;
            y += sy;
        }
        steps += 1;
    }
}

/// Copies a client content frame into the target content rectangle.
///
/// `frame_pixels` is the displayed frame, which may be smaller or larger than
/// the current content rectangle after a configure request. Pixels outside the
/// frame or the clip rectangle are left untouched.
pub(crate) fn blit_content(
    pixels: &mut [u32],
    display_width: u32,
    display_height: u32,
    content_rect: Rect,
    clip: Rect,
    frame_pixels: &[u32],
    frame_width: u32,
    frame_height: u32,
) {
    let Some(area) = clipped(content_rect, clip, display_width, display_height) else {
        return;
    };
    let Some(frame_pixels_count) = (frame_width as usize).checked_mul(frame_height as usize) else {
        return;
    };
    if frame_pixels.len() != frame_pixels_count {
        return;
    }
    let max_width = frame_width.min(area.width);
    let max_height = frame_height.min(area.height);
    let x0 = area.x as usize;
    let y0 = area.y as usize;
    for row in 0..max_height as usize {
        let src_row = row * frame_width as usize;
        let dst_row = (y0 + row) * display_width as usize;
        for column in 0..max_width as usize {
            let src = src_row + column;
            let dst = dst_row + (x0 + column);
            if let (Some(&value), Some(slot)) = (frame_pixels.get(src), pixels.get_mut(dst)) {
                *slot = pixel(value);
            }
        }
    }
}

/// Draws the neutral close glyph and resize-corner marks.
pub(crate) fn draw_close_glyph(
    pixels: &mut [u32],
    display_width: u32,
    display_height: u32,
    button_rect: Rect,
    clip: Rect,
    color: u32,
) {
    let inset = 7i32;
    let left = button_rect.x + inset;
    let right = button_rect.x + button_rect.width as i32 - inset - 1;
    let top = button_rect.y + inset;
    let bottom = button_rect.y + button_rect.height as i32 - inset - 1;
    if right <= left || bottom <= top {
        return;
    }
    draw_line(
        pixels,
        display_width,
        display_height,
        left,
        top,
        right,
        bottom,
        clip,
        color,
    );
    draw_line(
        pixels,
        display_width,
        display_height,
        right,
        top,
        left,
        bottom,
        clip,
        color,
    );
}

/// Draws three diagonal resize marks in the bottom-right corner.
pub(crate) fn draw_resize_marks(
    pixels: &mut [u32],
    display_width: u32,
    display_height: u32,
    outer: Rect,
    clip: Rect,
    color: u32,
) {
    let right = outer.x + outer.width as i32 - 4;
    let bottom = outer.y + outer.height as i32 - 4;
    for offset in [0i32, 4, 8] {
        let start_x = right - offset;
        let start_y = bottom;
        let end_x = right;
        let end_y = bottom - offset;
        if start_x >= outer.x && end_y >= outer.y {
            draw_line(
                pixels,
                display_width,
                display_height,
                start_x,
                start_y,
                end_x,
                end_y,
                clip,
                color,
            );
        }
    }
}
