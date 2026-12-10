extern crate std;

use super::*;
use core::ffi::c_void;
use core::ptr;

// ============================================================
// TEST HELPERS
// ============================================================

/// Marker value that no drawing operation may write.
const GUARD: u32 = 0xdead_beef;

/// Number of guard words appended to every test framebuffer.
const GUARD_WORDS: usize = 8;

fn make_framebuffer(storage: &mut [u32], width: usize, height: usize, pitch: usize) -> Framebuffer {
    Framebuffer {
        address: storage.as_mut_ptr().cast::<u8>(),
        width,
        height,
        pitch,

        red_mask_size: 8,
        red_mask_shift: 16,

        green_mask_size: 8,
        green_mask_shift: 8,

        blue_mask_size: 8,
        blue_mask_shift: 0,
    }
}

/// Creates an in-memory display with guard words after the payload.
///
/// The guard words catch any write outside the reported framebuffer region.
///
/// The returned vector owns the pixels. It must stay alive while the display
/// is used. Binding it to `_` drops it immediately and leaves the display
/// writing through a dangling pointer; that bug corrupted the test heap and
/// made `clips_line_crossing_boundaries` fail intermittently.
fn make_display(width: usize, height: usize, pitch: usize) -> (std::vec::Vec<u32>, Display) {
    let payload = pitch * height / 4;
    let mut storage = std::vec![0u32; payload + GUARD_WORDS];

    for guard in &mut storage[payload..] {
        *guard = GUARD;
    }

    let framebuffer =
        make_limine_framebuffer(&mut storage, width as u64, height as u64, pitch as u64);

    let display = Display::from_framebuffer(&framebuffer).expect("The framebuffer is valid.");

    (storage, display)
}

fn assert_guards_intact(storage: &[u32]) {
    for guard in &storage[storage.len() - GUARD_WORDS..] {
        assert_eq!(*guard, GUARD);
    }
}

fn pixel(storage: &[u32], pitch: usize, x: usize, y: usize) -> u32 {
    storage[(y * pitch + x * 4) / 4]
}

fn painted_count(storage: &[u32], pitch: usize, width: usize, height: usize, color: u32) -> usize {
    let mut count = 0;

    for y in 0..height {
        for x in 0..width {
            if pixel(storage, pitch, x, y) == color {
                count += 1;
            }
        }
    }

    count
}

fn make_limine_framebuffer(
    storage: &mut [u32],
    width: u64,
    height: u64,
    pitch: u64,
) -> LimineFramebuffer {
    LimineFramebuffer {
        address: storage.as_mut_ptr().cast::<c_void>(),
        width,
        height,
        pitch,
        bpp: 32,
        memory_model: FRAMEBUFFER_RGB,

        red_mask_size: 8,
        red_mask_shift: 16,

        green_mask_size: 8,
        green_mask_shift: 8,

        blue_mask_size: 8,
        blue_mask_shift: 0,

        unused: [0; 7],
        edid_size: 0,
        edid: ptr::null_mut(),
        mode_count: 0,
        modes: ptr::null_mut(),
        upright_rotation: 0,
    }
}

// ============================================================
// COLOR TESTS
// ============================================================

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
fn packs_zero_intensity_channel() {
    assert_eq!(pack_channel(0, 8, 16), 0);
}

#[test]
fn packs_half_intensity_channel() {
    assert_eq!(pack_channel(128, 8, 0), 128);
}

#[test]
fn packs_lowest_channel_step() {
    assert_eq!(pack_channel(1, 8, 0), 1);
}

#[test]
fn scales_full_intensity_into_short_channels() {
    assert_eq!(pack_channel(255, 5, 11), 0x0000_f800);
    assert_eq!(pack_channel(255, 6, 5), 0x0000_07e0);
    assert_eq!(pack_channel(0, 6, 5), 0);
}

#[test]
fn color_constants_have_expected_values() {
    assert_eq!(Color::BLACK, Color::new(0, 0, 0));
    assert_eq!(Color::WHITE, Color::new(255, 255, 255));
    assert_ne!(Color::NOVA_BACKGROUND, Color::NOVA_TEXT);
    assert_ne!(Color::NOVA_ACCENT, Color::NOVA_SECONDARY);
}

#[test]
fn packs_color_through_channel_masks() {
    let mut storage = std::vec![0u32; 4];
    let framebuffer = make_framebuffer(&mut storage, 1, 1, 4);

    assert_eq!(framebuffer.make_color(Color::new(12, 34, 56)), 0x000c_2238);
    assert_eq!(framebuffer.make_color(Color::WHITE), 0x00ff_ffff);
    assert_eq!(framebuffer.make_color(Color::BLACK), 0);
}

#[test]
fn accepts_standard_rgb_masks() {
    assert_eq!(validate_channel_masks((8, 16), (8, 8), (8, 0)), Ok(()));
}

#[test]
fn accepts_five_and_six_bit_masks() {
    assert_eq!(validate_channel_masks((5, 11), (6, 5), (5, 0)), Ok(()));
}

#[test]
fn rejects_overlapping_color_masks() {
    assert_eq!(
        validate_channel_masks((8, 16), (8, 16), (8, 0)),
        Err(GraphicsError::UnsupportedFormat)
    );
}

#[test]
fn rejects_partially_overlapping_color_masks() {
    assert_eq!(
        validate_channel_masks((8, 0), (8, 4), (8, 8)),
        Err(GraphicsError::UnsupportedFormat)
    );
}

#[test]
fn rejects_zero_sized_color_masks() {
    assert_eq!(
        validate_channel_masks((0, 16), (8, 8), (8, 0)),
        Err(GraphicsError::UnsupportedFormat)
    );
}

#[test]
fn rejects_color_masks_larger_than_eight_bits() {
    assert_eq!(
        validate_channel_masks((9, 16), (8, 8), (8, 0)),
        Err(GraphicsError::UnsupportedFormat)
    );
}

#[test]
fn rejects_color_masks_outside_pixel() {
    assert_eq!(
        validate_channel_masks((8, 25), (8, 8), (8, 0)),
        Err(GraphicsError::UnsupportedFormat)
    );
}

#[test]
fn rejects_color_masks_that_end_outside_pixel() {
    assert_eq!(
        validate_channel_masks((8, 28), (8, 8), (8, 0)),
        Err(GraphicsError::UnsupportedFormat)
    );
}

// ============================================================
// PIXEL AND RECTANGLE TESTS
// ============================================================

#[test]
fn draws_pixel_at_correct_location() {
    let (storage, mut display) = make_display(2, 2, 16);

    display.draw_pixel(1, 1, Color::new(12, 34, 56));

    assert_eq!(pixel(&storage, 16, 1, 1), 0x000c_2238);
    assert_eq!(pixel(&storage, 16, 0, 0), 0);
}

#[test]
fn draws_pixels_at_display_corners() {
    let (storage, mut display) = make_display(4, 3, 16);

    let corners = [(0, 0), (3, 0), (0, 2), (3, 2)];

    for (x, y) in corners {
        display.draw_pixel(x, y, Color::WHITE);
    }

    for (x, y) in corners {
        assert_eq!(pixel(&storage, 16, x as usize, y as usize), 0x00ff_ffff);
    }

    assert_eq!(painted_count(&storage, 16, 4, 3, 0x00ff_ffff), 4);
}

#[test]
fn ignores_out_of_bounds_pixels() {
    let (storage, mut display) = make_display(2, 2, 16);

    display.draw_pixel(2, 0, Color::WHITE);
    display.draw_pixel(0, 2, Color::WHITE);
    display.draw_pixel(-1, 0, Color::WHITE);
    display.draw_pixel(0, -1, Color::WHITE);
    display.draw_pixel(i32::MAX, i32::MAX, Color::WHITE);
    display.draw_pixel(i32::MIN, i32::MIN, Color::WHITE);

    assert_eq!(painted_count(&storage, 16, 2, 2, 0x00ff_ffff), 0);
    assert_guards_intact(&storage);
}

#[test]
fn overwrites_pixel_with_latest_color() {
    let (storage, mut display) = make_display(1, 1, 4);

    display.draw_pixel(0, 0, Color::BLACK);
    display.draw_pixel(0, 0, Color::WHITE);

    assert_eq!(pixel(&storage, 4, 0, 0), 0x00ff_ffff);
}

#[test]
fn clears_visible_pixels_without_overwriting_pitch_padding() {
    let (storage, mut display) = make_display(3, 2, 16);

    display.clear(Color::new(0x12, 0x34, 0x56));

    for y in 0..2 {
        for x in 0..3 {
            assert_eq!(pixel(&storage, 16, x, y), 0x0012_3456);
        }

        assert_eq!(storage[y * 4 + 3], 0);
    }
}

#[test]
fn clear_covers_every_visible_pixel() {
    let (storage, mut display) = make_display(5, 4, 20);

    display.clear(Color::WHITE);

    assert_eq!(painted_count(&storage, 20, 5, 4, 0x00ff_ffff), 20);
    assert_guards_intact(&storage);
}

#[test]
fn fills_rectangle_correctly() {
    let (storage, mut display) = make_display(3, 2, 16);

    display.fill_rect(0, 0, 2, 2, Color::new(0x11, 0x22, 0x33));

    for y in 0..2 {
        for x in 0..2 {
            assert_eq!(pixel(&storage, 16, x, y), 0x0011_2233);
        }

        assert_eq!(pixel(&storage, 16, 2, y), 0);
    }
}

#[test]
fn fills_partially_visible_rectangle() {
    let (storage, mut display) = make_display(4, 4, 16);

    display.fill_rect(-1, -1, 3, 3, Color::WHITE);

    assert_eq!(painted_count(&storage, 16, 4, 4, 0x00ff_ffff), 4);

    for y in 0..2 {
        for x in 0..2 {
            assert_eq!(pixel(&storage, 16, x, y), 0x00ff_ffff);
        }
    }
}

#[test]
fn clips_rectangle_at_screen_boundaries() {
    let (storage, mut display) = make_display(3, 2, 16);

    display.fill_rect(1, 0, u32::MAX, u32::MAX, Color::WHITE);

    for y in 0..2 {
        assert_eq!(pixel(&storage, 16, 0, y), 0);
        assert_eq!(pixel(&storage, 16, 1, y), 0x00ff_ffff);
        assert_eq!(pixel(&storage, 16, 2, y), 0x00ff_ffff);
    }

    assert_guards_intact(&storage);
}

#[test]
fn ignores_rectangle_outside_screen() {
    let (storage, mut display) = make_display(3, 2, 16);

    display.fill_rect(i32::MAX, i32::MAX, 10, 10, Color::WHITE);
    display.fill_rect(i32::MIN, i32::MIN, 10, 10, Color::WHITE);

    assert_eq!(painted_count(&storage, 16, 3, 2, 0x00ff_ffff), 0);
}

#[test]
fn ignores_zero_sized_rectangles() {
    let (storage, mut display) = make_display(3, 2, 16);

    display.fill_rect(0, 0, 0, 2, Color::WHITE);
    display.fill_rect(0, 0, 2, 0, Color::WHITE);

    assert_eq!(painted_count(&storage, 16, 3, 2, 0x00ff_ffff), 0);
}

#[test]
fn draws_rectangle_outline_without_filling_interior() {
    let (storage, mut display) = make_display(3, 3, 12);

    display.draw_rect(0, 0, 3, 3, Color::WHITE);

    for y in 0..3 {
        for x in 0..3 {
            let expected = if x == 1 && y == 1 { 0 } else { 0x00ff_ffff };

            assert_eq!(pixel(&storage, 12, x, y), expected);
        }
    }
}

#[test]
fn draws_single_pixel_rectangle() {
    let (storage, mut display) = make_display(2, 2, 8);

    display.draw_rect(1, 1, 1, 1, Color::WHITE);

    assert_eq!(pixel(&storage, 8, 1, 1), 0x00ff_ffff);
    assert_eq!(painted_count(&storage, 8, 2, 2, 0x00ff_ffff), 1);
}

#[test]
fn ignores_zero_sized_rectangle_outline() {
    let (storage, mut display) = make_display(2, 2, 8);

    display.draw_rect(0, 0, 0, 2, Color::WHITE);
    display.draw_rect(0, 0, 2, 0, Color::WHITE);

    assert_eq!(painted_count(&storage, 8, 2, 2, 0x00ff_ffff), 0);
}

#[test]
fn keeps_true_edges_of_partially_visible_outline() {
    let (storage, mut display) = make_display(5, 5, 20);

    display.draw_rect(-2, -2, 5, 5, Color::WHITE);

    // The visible part is the right and bottom edge of the rectangle.
    assert_eq!(painted_count(&storage, 20, 5, 5, 0x00ff_ffff), 5);

    for x in 0..3 {
        assert_eq!(pixel(&storage, 20, x, 2), 0x00ff_ffff);
    }

    for y in 0..2 {
        assert_eq!(pixel(&storage, 20, 2, y), 0x00ff_ffff);
    }

    assert_eq!(pixel(&storage, 20, 0, 0), 0);
    assert_eq!(pixel(&storage, 20, 1, 1), 0);
}

#[test]
fn draws_horizontal_line_span() {
    let (storage, mut display) = make_display(5, 3, 20);

    display.draw_horizontal_line(1, 1, 3, Color::WHITE);

    assert_eq!(painted_count(&storage, 20, 5, 3, 0x00ff_ffff), 3);

    for x in 1..4 {
        assert_eq!(pixel(&storage, 20, x, 1), 0x00ff_ffff);
    }
}

#[test]
fn draws_vertical_line_span() {
    let (storage, mut display) = make_display(4, 4, 16);

    display.draw_vertical_line(2, 0, 2, Color::WHITE);

    assert_eq!(painted_count(&storage, 16, 4, 4, 0x00ff_ffff), 2);
    assert_eq!(pixel(&storage, 16, 2, 0), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 16, 2, 1), 0x00ff_ffff);
}

#[test]
fn ignores_zero_length_spans() {
    let (storage, mut display) = make_display(4, 4, 16);

    display.draw_horizontal_line(1, 1, 0, Color::WHITE);
    display.draw_vertical_line(1, 1, 0, Color::WHITE);

    assert_eq!(painted_count(&storage, 16, 4, 4, 0x00ff_ffff), 0);
}

#[test]
fn clips_span_at_right_edge() {
    let (storage, mut display) = make_display(4, 2, 16);

    display.draw_horizontal_line(2, 0, 100, Color::WHITE);

    assert_eq!(painted_count(&storage, 16, 4, 2, 0x00ff_ffff), 2);
    assert_eq!(pixel(&storage, 16, 3, 0), 0x00ff_ffff);
    assert_guards_intact(&storage);
}

// ============================================================
// LINE TESTS
// ============================================================

#[test]
fn draws_horizontal_line_by_endpoints() {
    let (storage, mut display) = make_display(5, 3, 20);

    display.draw_line(0, 2, 4, 2, Color::WHITE);

    assert_eq!(painted_count(&storage, 20, 5, 3, 0x00ff_ffff), 5);

    for x in 0..5 {
        assert_eq!(pixel(&storage, 20, x, 2), 0x00ff_ffff);
    }
}

#[test]
fn draws_vertical_line_by_endpoints() {
    let (storage, mut display) = make_display(3, 5, 12);

    display.draw_line(1, 4, 1, 0, Color::WHITE);

    assert_eq!(painted_count(&storage, 12, 3, 5, 0x00ff_ffff), 5);

    for y in 0..5 {
        assert_eq!(pixel(&storage, 12, 1, y), 0x00ff_ffff);
    }
}

#[test]
fn draws_diagonal_line() {
    let (storage, mut display) = make_display(5, 5, 20);

    display.draw_line(0, 0, 4, 4, Color::WHITE);

    assert_eq!(painted_count(&storage, 20, 5, 5, 0x00ff_ffff), 5);

    for index in 0..5 {
        assert_eq!(pixel(&storage, 20, index, index), 0x00ff_ffff);
    }
}

#[test]
fn draws_steep_line_with_one_pixel_per_row() {
    let (storage, mut display) = make_display(4, 7, 16);

    display.draw_line(0, 0, 2, 6, Color::WHITE);

    assert_eq!(painted_count(&storage, 16, 4, 7, 0x00ff_ffff), 7);

    for y in 0..7 {
        let mut row_pixels = 0;

        for x in 0..4 {
            if pixel(&storage, 16, x, y) == 0x00ff_ffff {
                row_pixels += 1;
            }
        }

        assert_eq!(row_pixels, 1);
    }
}

#[test]
fn draws_single_point_line() {
    let (storage, mut display) = make_display(4, 4, 16);

    display.draw_line(2, 2, 2, 2, Color::WHITE);

    assert_eq!(painted_count(&storage, 16, 4, 4, 0x00ff_ffff), 1);
    assert_eq!(pixel(&storage, 16, 2, 2), 0x00ff_ffff);
}

#[test]
fn clips_line_crossing_boundaries() {
    let (storage, mut display) = make_display(16, 16, 64);

    display.draw_line(-100, -100, 200, 200, Color::WHITE);

    assert_eq!(painted_count(&storage, 64, 16, 16, 0x00ff_ffff), 16);
    assert_eq!(pixel(&storage, 64, 0, 0), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 64, 15, 15), 0x00ff_ffff);

    assert_guards_intact(&storage);
}

#[test]
fn ignores_line_entirely_outside_display() {
    let (storage, mut display) = make_display(8, 8, 32);

    display.draw_line(-5, -5, -1, -1, Color::WHITE);
    display.draw_line(20, 0, 30, 8, Color::WHITE);
    display.draw_line(0, -20, 8, -30, Color::WHITE);

    assert_eq!(painted_count(&storage, 32, 8, 8, 0x00ff_ffff), 0);
}

#[test]
fn handles_extreme_line_coordinates() {
    let (storage, mut display) = make_display(16, 16, 64);

    display.draw_line(i32::MIN, i32::MIN, i32::MAX, i32::MAX, Color::WHITE);

    assert_eq!(painted_count(&storage, 64, 16, 16, 0x00ff_ffff), 16);
    assert_eq!(pixel(&storage, 64, 0, 0), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 64, 15, 15), 0x00ff_ffff);

    assert_guards_intact(&storage);
}

// ============================================================
// CIRCLE TESTS
// ============================================================

#[test]
fn draws_small_circle_outline() {
    let (storage, mut display) = make_display(7, 7, 28);

    display.draw_circle(3, 3, 1, Color::WHITE);

    assert_eq!(painted_count(&storage, 28, 7, 7, 0x00ff_ffff), 4);
    assert_eq!(pixel(&storage, 28, 3, 3), 0);
    assert_eq!(pixel(&storage, 28, 4, 3), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 28, 2, 3), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 28, 3, 4), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 28, 3, 2), 0x00ff_ffff);
}

#[test]
fn draws_zero_radius_circle_as_one_pixel() {
    let (storage, mut display) = make_display(5, 5, 20);

    display.draw_circle(2, 2, 0, Color::WHITE);

    assert_eq!(painted_count(&storage, 20, 5, 5, 0x00ff_ffff), 1);
    assert_eq!(pixel(&storage, 20, 2, 2), 0x00ff_ffff);
}

#[test]
fn draws_larger_circle_outline_without_filling_center() {
    let (storage, mut display) = make_display(11, 11, 44);

    display.draw_circle(5, 5, 4, Color::WHITE);

    assert!(painted_count(&storage, 44, 11, 11, 0x00ff_ffff) > 0);
    assert_eq!(pixel(&storage, 44, 5, 5), 0);
    assert_eq!(pixel(&storage, 44, 9, 5), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 44, 1, 5), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 44, 5, 9), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 44, 5, 1), 0x00ff_ffff);
}

#[test]
fn fills_circle_with_expected_rows() {
    let (storage, mut display) = make_display(11, 11, 44);

    display.fill_circle(5, 5, 2, Color::WHITE);

    let expected = [(3, 4, 7), (4, 3, 8), (5, 3, 8), (6, 3, 8), (7, 4, 7)];

    let mut painted = 0;

    for y in 0..11 {
        for x in 0..11 {
            let inside = expected
                .iter()
                .any(|(row, left, right)| *row == y && x >= *left && x < *right);

            let value = pixel(&storage, 44, x, y);

            assert_eq!(
                value,
                if inside { 0x00ff_ffff } else { 0 },
                "unexpected value at ({x}, {y})"
            );

            if inside {
                painted += 1;
            }
        }
    }

    assert_eq!(painted, 21);
    assert_eq!(pixel(&storage, 44, 5, 5), 0x00ff_ffff);
}

#[test]
fn fills_circle_touching_display_edge() {
    let (storage, mut display) = make_display(8, 8, 32);

    display.fill_circle(0, 4, 3, Color::WHITE);

    assert!(painted_count(&storage, 32, 8, 8, 0x00ff_ffff) > 0);
    assert_guards_intact(&storage);
}

#[test]
fn clips_circle_partially_outside_display() {
    let (storage, mut display) = make_display(8, 8, 32);

    display.draw_circle(0, 0, 6, Color::WHITE);

    assert!(painted_count(&storage, 32, 8, 8, 0x00ff_ffff) > 0);
    assert_guards_intact(&storage);
}

#[test]
fn ignores_circle_entirely_outside_display() {
    let (storage, mut display) = make_display(8, 8, 32);

    display.draw_circle(-10, -10, 3, Color::WHITE);
    display.fill_circle(20, 20, 3, Color::WHITE);

    assert_eq!(painted_count(&storage, 32, 8, 8, 0x00ff_ffff), 0);
}

#[test]
fn skips_circle_with_excessive_radius() {
    let (storage, mut display) = make_display(16, 16, 64);

    display.draw_circle(8, 8, u32::MAX, Color::WHITE);
    display.fill_circle(8, 8, u32::MAX, Color::WHITE);

    assert_eq!(painted_count(&storage, 64, 16, 16, 0x00ff_ffff), 0);
    assert_guards_intact(&storage);
}

// ============================================================
// FONT TESTS
// ============================================================

#[test]
fn uppercase_and_lowercase_glyphs_match() {
    assert_eq!(glyph('A'), glyph('a'));
    assert_eq!(glyph('Z'), glyph('z'));
}

#[test]
fn space_glyph_contains_no_pixels() {
    assert_eq!(glyph(' '), [0; GLYPH_HEIGHT]);
}

#[test]
fn unsupported_character_uses_fallback_glyph() {
    assert_eq!(glyph('?'), [31, 17, 1, 2, 4, 0, 4]);
    assert_eq!(glyph('é'), glyph('?'));
    assert_eq!(glyph('\u{1f600}'), glyph('?'));
}

#[test]
fn every_glyph_fits_the_glyph_cell() {
    for character in ' '..='}' {
        for row in glyph(character) {
            assert_eq!(row & 0b1110_0000, 0, "glyph row exceeds five bits");
        }
    }
}

// ============================================================
// TEXT RENDERING TESTS
// ============================================================

#[test]
fn draws_single_character_with_expected_pixels() {
    let (storage, mut display) = make_display(8, 8, 32);

    display.draw_text(0, 0, "A", Color::WHITE, 1);

    assert_eq!(painted_count(&storage, 32, 8, 8, 0x00ff_ffff), 18);
    assert_eq!(pixel(&storage, 32, 1, 0), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 32, 0, 0), 0);
}

#[test]
fn draws_two_characters_with_one_pixel_gap() {
    let (storage, mut display) = make_display(12, 8, 48);

    display.draw_text(0, 0, "AB", Color::WHITE, 1);

    assert_eq!(painted_count(&storage, 48, 12, 8, 0x00ff_ffff), 38);

    for y in 0..8 {
        assert_eq!(pixel(&storage, 48, 5, y), 0, "column five must be empty");
    }
}

#[test]
fn space_advances_cursor_without_drawing() {
    let (storage, mut display) = make_display(18, 8, 72);

    display.draw_text(0, 0, "A A", Color::WHITE, 1);

    assert_eq!(painted_count(&storage, 72, 18, 8, 0x00ff_ffff), 36);
    assert_eq!(pixel(&storage, 72, 12, 6), 0x00ff_ffff);

    for y in 0..8 {
        assert_eq!(pixel(&storage, 72, 6, y), 0, "space must not draw");
    }
}

#[test]
fn lowercase_text_uses_uppercase_glyphs() {
    let (upper_storage, mut upper) = make_display(8, 8, 32);
    let (lower_storage, mut lower) = make_display(8, 8, 32);

    upper.draw_text(0, 0, "A", Color::WHITE, 1);
    lower.draw_text(0, 0, "a", Color::WHITE, 1);

    assert_eq!(upper_storage, lower_storage);
}

#[test]
fn newline_moves_cursor_to_next_line() {
    let (storage, mut display) = make_display(8, 20, 32);

    display.draw_text(0, 0, "A\nB", Color::WHITE, 1);

    assert_eq!(pixel(&storage, 32, 0, 6), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 32, 0, 7), 0);
    assert_eq!(pixel(&storage, 32, 0, 8), 0);
    assert_eq!(pixel(&storage, 32, 0, 9), 0x00ff_ffff);
}

#[test]
fn newline_returns_cursor_to_start_column() {
    let (storage, mut display) = make_display(14, 20, 56);

    display.draw_text(2, 0, "A\nA", Color::WHITE, 1);

    assert_eq!(pixel(&storage, 56, 3, 0), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 56, 3, 9), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 56, 9, 9), 0);
}

#[test]
fn carriage_return_is_ignored() {
    let (storage, mut display) = make_display(12, 8, 48);

    display.draw_text(0, 0, "A\rB", Color::WHITE, 1);

    assert_eq!(painted_count(&storage, 48, 12, 8, 0x00ff_ffff), 38);
    assert_eq!(pixel(&storage, 48, 6, 6), 0x00ff_ffff);
}

#[test]
fn scale_multiplies_glyph_pixels() {
    let (storage, mut display) = make_display(16, 16, 64);

    display.draw_text(0, 0, "A", Color::WHITE, 2);

    assert_eq!(painted_count(&storage, 64, 16, 16, 0x00ff_ffff), 72);
    assert_eq!(pixel(&storage, 64, 2, 0), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 64, 3, 1), 0x00ff_ffff);
}

#[test]
fn zero_scale_is_treated_as_one() {
    let (scaled_storage, mut scaled) = make_display(8, 8, 32);
    let (unscaled_storage, mut unscaled) = make_display(8, 8, 32);

    scaled.draw_text(0, 0, "A", Color::WHITE, 0);
    unscaled.draw_text(0, 0, "A", Color::WHITE, 1);

    assert_eq!(scaled_storage, unscaled_storage);
}

#[test]
fn clips_text_at_right_edge() {
    let (storage, mut display) = make_display(10, 10, 40);

    display.draw_text(7, 0, "NOVA", Color::WHITE, 1);

    assert!(painted_count(&storage, 40, 10, 10, 0x00ff_ffff) > 0);
    assert_eq!(pixel(&storage, 40, 9, 6), 0);
    assert_guards_intact(&storage);
}

#[test]
fn clips_text_at_bottom_edge() {
    let (storage, mut display) = make_display(24, 8, 96);

    display.draw_text(0, 6, "TEST", Color::WHITE, 1);

    assert_eq!(painted_count(&storage, 96, 24, 8, 0x00ff_ffff), 23);
    assert_guards_intact(&storage);
}

#[test]
fn ignores_text_entirely_outside_display() {
    let (storage, mut display) = make_display(8, 8, 32);

    display.draw_text(-40, 0, "NOVA", Color::WHITE, 1);
    display.draw_text(0, 40, "NOVA", Color::WHITE, 1);
    display.draw_text(40, 0, "NOVA", Color::WHITE, 1);

    assert_eq!(painted_count(&storage, 32, 8, 8, 0x00ff_ffff), 0);
    assert_guards_intact(&storage);
}

#[test]
fn measures_empty_text_as_zero() {
    let (_storage, display) = make_display(8, 8, 32);

    assert_eq!(
        display.measure_text("", 1),
        TextMetrics {
            width: 0,
            height: 0,
            lines: 0,
        }
    );
}

#[test]
fn measures_single_line_text() {
    let (_storage, display) = make_display(8, 8, 32);

    assert_eq!(
        display.measure_text("AB", 1),
        TextMetrics {
            width: 12,
            height: 7,
            lines: 1,
        }
    );
}

#[test]
fn measures_multiline_text() {
    let (_storage, display) = make_display(8, 8, 32);

    assert_eq!(
        display.measure_text("AB\nC", 1),
        TextMetrics {
            width: 12,
            height: 16,
            lines: 2,
        }
    );

    assert_eq!(
        display.measure_text("A\n\nB", 1),
        TextMetrics {
            width: 6,
            height: 25,
            lines: 3,
        }
    );
}

#[test]
fn measures_scaled_text() {
    let (_storage, display) = make_display(8, 8, 32);

    assert_eq!(
        display.measure_text("AB", 2),
        TextMetrics {
            width: 24,
            height: 14,
            lines: 1,
        }
    );

    assert_eq!(display.measure_text("AB", 0), display.measure_text("AB", 1));
}

#[test]
fn measures_text_ignoring_carriage_returns() {
    let (_storage, display) = make_display(8, 8, 32);

    assert_eq!(
        display.measure_text("A\rB", 1),
        display.measure_text("AB", 1)
    );
}

#[test]
fn measures_text_that_ends_with_newline() {
    let (_storage, display) = make_display(8, 8, 32);

    assert_eq!(
        display.measure_text("AB\n", 1),
        TextMetrics {
            width: 12,
            height: 16,
            lines: 2,
        }
    );
}

// ============================================================
// CHARACTER AND ALIGNMENT TESTS
// ============================================================

#[test]
fn draws_single_character_primitive() {
    let (storage, mut display) = make_display(8, 8, 32);

    display.draw_char(0, 0, 'A', Color::WHITE, 1);

    assert_eq!(painted_count(&storage, 32, 8, 8, 0x00ff_ffff), 18);
    assert_eq!(pixel(&storage, 32, 1, 0), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 32, 0, 0), 0);
}

#[test]
fn draws_character_with_scale() {
    let (storage, mut display) = make_display(16, 16, 64);

    display.draw_char(0, 0, 'A', Color::WHITE, 2);

    assert_eq!(painted_count(&storage, 64, 16, 16, 0x00ff_ffff), 72);
    assert_eq!(pixel(&storage, 64, 3, 1), 0x00ff_ffff);
}

#[test]
fn character_primitive_treats_zero_scale_as_one() {
    let (scaled_storage, mut scaled) = make_display(8, 8, 32);
    let (unscaled_storage, mut unscaled) = make_display(8, 8, 32);

    scaled.draw_char(0, 0, 'A', Color::WHITE, 0);
    unscaled.draw_char(0, 0, 'A', Color::WHITE, 1);

    assert_eq!(scaled_storage, unscaled_storage);
}

#[test]
fn character_primitive_clips_at_edges() {
    let (storage, mut display) = make_display(4, 4, 16);

    display.draw_char(-2, -2, 'A', Color::WHITE, 1);
    display.draw_char(3, 3, 'A', Color::WHITE, 1);

    assert!(painted_count(&storage, 16, 4, 4, 0x00ff_ffff) > 0);
    assert_guards_intact(&storage);
}

#[test]
fn character_primitive_ignores_glyph_outside_display() {
    let (storage, mut display) = make_display(8, 8, 32);

    display.draw_char(-10, 0, 'A', Color::WHITE, 1);
    display.draw_char(10, 0, 'A', Color::WHITE, 1);
    display.draw_char(0, 10, 'A', Color::WHITE, 1);

    assert_eq!(painted_count(&storage, 32, 8, 8, 0x00ff_ffff), 0);
}

#[test]
fn centred_text_aligns_block_on_display() {
    let (storage, mut display) = make_display(40, 8, 160);

    let metrics = display.draw_text_centered(0, "A", Color::WHITE, 1);

    assert_eq!(
        metrics,
        TextMetrics {
            width: 6,
            height: 7,
            lines: 1,
        }
    );

    // The block is six pixels wide, so it starts at column 17 and the 'A'
    // glyph starts one column further right.
    assert_eq!(pixel(&storage, 160, 17, 0), 0);
    assert_eq!(pixel(&storage, 160, 18, 0), 0x00ff_ffff);
}

#[test]
fn centred_text_reports_measured_size() {
    let (storage, mut display) = make_display(64, 16, 256);

    let metrics = display.draw_text_centered(0, "NOVA", Color::WHITE, 2);

    assert_eq!(metrics.width, 48);
    assert_eq!(metrics.height, 14);
    assert_eq!(metrics.lines, 1);

    // The storage must be live when the display writes through its raw
    // pointer; the count also proves the glyphs reached the live buffer.
    assert!(painted_count(&storage, 256, 64, 16, 0x00ff_ffff) > 0);
    assert_guards_intact(&storage);
}

#[test]
fn centred_text_starts_at_zero_when_block_is_too_wide() {
    let (storage, mut display) = make_display(8, 8, 32);

    display.draw_text_centered(0, "NOVA", Color::WHITE, 1);

    assert!(painted_count(&storage, 32, 8, 8, 0x00ff_ffff) > 0);
    assert_guards_intact(&storage);
}

#[test]
fn centred_text_centres_multiline_blocks() {
    let (storage, mut display) = make_display(40, 20, 160);

    display.draw_text_centered(0, "A\nAB", Color::WHITE, 1);

    // The widest line is twelve pixels wide, so the block starts at 14.
    assert_eq!(pixel(&storage, 160, 13, 0), 0);
    assert_eq!(pixel(&storage, 160, 15, 0), 0x00ff_ffff);
    assert_eq!(pixel(&storage, 160, 15, 9), 0x00ff_ffff);
    assert_guards_intact(&storage);
}

// ============================================================
// DISPLAY INITIALIZATION TESTS
// ============================================================

#[test]
fn rejects_missing_limine_response() {
    let result = unsafe { Display::from_limine(ptr::null_mut()) };

    assert!(matches!(result, Err(GraphicsError::MissingResponse)));
}

#[test]
fn rejects_empty_limine_framebuffer_response() {
    let mut response = FramebufferResponse {
        revision: 0,
        framebuffer_count: 0,
        framebuffers: ptr::null_mut(),
    };

    let result = unsafe { Display::from_limine(&mut response) };

    assert!(matches!(result, Err(GraphicsError::NoFramebuffer)));
}

#[test]
fn rejects_response_without_framebuffer_array() {
    let mut response = FramebufferResponse {
        revision: 0,
        framebuffer_count: 1,
        framebuffers: ptr::null_mut(),
    };

    let result = unsafe { Display::from_limine(&mut response) };

    assert!(matches!(result, Err(GraphicsError::NoFramebuffer)));
}

#[test]
fn rejects_null_framebuffer_pointer() {
    let mut framebuffer_pointer: *mut LimineFramebuffer = ptr::null_mut();

    let mut response = FramebufferResponse {
        revision: 0,
        framebuffer_count: 1,
        framebuffers: &mut framebuffer_pointer,
    };

    let result = unsafe { Display::from_limine(&mut response) };

    assert!(matches!(result, Err(GraphicsError::NoFramebuffer)));
}

#[test]
fn initializes_display_from_valid_limine_response() {
    let mut storage = std::vec![0u32; 4];

    let mut framebuffer = make_limine_framebuffer(&mut storage, 2, 2, 8);

    let mut framebuffer_pointer = &mut framebuffer as *mut LimineFramebuffer;

    let mut response = FramebufferResponse {
        revision: 0,
        framebuffer_count: 1,
        framebuffers: &mut framebuffer_pointer,
    };

    let display = unsafe { Display::from_limine(&mut response) }
        .expect("A valid framebuffer must initialize.");

    assert_eq!(
        display.info(),
        DisplayInfo {
            width: 2,
            height: 2,
            pitch: 8,
            bits_per_pixel: 32,
            framebuffer_size: 16,
        }
    );
}

#[test]
fn uses_only_the_first_reported_framebuffer() {
    let mut first_storage = std::vec![0u32; 4];
    let mut second_storage = std::vec![0u32; 64];

    let mut first = make_limine_framebuffer(&mut first_storage, 2, 2, 8);
    let mut second = make_limine_framebuffer(&mut second_storage, 4, 4, 16);

    let mut framebuffers = [
        &mut first as *mut LimineFramebuffer,
        &mut second as *mut LimineFramebuffer,
    ];

    let mut response = FramebufferResponse {
        revision: 0,
        framebuffer_count: 2,
        framebuffers: framebuffers.as_mut_ptr(),
    };

    let display = unsafe { Display::from_limine(&mut response) }
        .expect("The first framebuffer must initialize.");

    assert_eq!(display.info().width, 2);
    assert_eq!(display.info().height, 2);
}

#[test]
fn rejects_zero_width_framebuffer() {
    let mut storage = std::vec![0u32; 4];

    let framebuffer = make_limine_framebuffer(&mut storage, 0, 2, 8);

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::InvalidDimensions)));
}

#[test]
fn rejects_zero_height_framebuffer() {
    let mut storage = std::vec![0u32; 4];

    let framebuffer = make_limine_framebuffer(&mut storage, 2, 0, 8);

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::InvalidDimensions)));
}

#[test]
fn rejects_unsupported_bits_per_pixel() {
    let mut storage = std::vec![0u32; 4];

    let mut framebuffer = make_limine_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.bpp = 24;

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::UnsupportedFormat)));
}

#[test]
fn rejects_sixteen_bit_framebuffer() {
    let mut storage = std::vec![0u32; 4];

    let mut framebuffer = make_limine_framebuffer(&mut storage, 2, 2, 4);

    framebuffer.bpp = 16;
    framebuffer.pitch = 4;

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::UnsupportedFormat)));
}

#[test]
fn rejects_unsupported_memory_model() {
    let mut storage = std::vec![0u32; 4];

    let mut framebuffer = make_limine_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.memory_model = 0;

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::UnsupportedFormat)));
}

#[test]
fn rejects_insufficient_framebuffer_pitch() {
    let mut storage = std::vec![0u32; 4];

    let framebuffer = make_limine_framebuffer(&mut storage, 3, 2, 8);

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::InvalidDimensions)));
}

#[test]
fn rejects_zero_framebuffer_pitch() {
    let mut storage = std::vec![0u32; 4];

    let framebuffer = make_limine_framebuffer(&mut storage, 2, 2, 0);

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::InvalidDimensions)));
}

#[test]
fn rejects_pitch_that_is_not_pixel_aligned() {
    let mut storage = std::vec![0u32; 16];

    let framebuffer = make_limine_framebuffer(&mut storage, 2, 2, 10);

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::InvalidDimensions)));
}

#[test]
fn rejects_dimension_beyond_supported_range() {
    let mut storage = std::vec![0u32; 4];

    let framebuffer = make_limine_framebuffer(&mut storage, i32::MAX as u64 + 1, 1, 8);

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::InvalidDimensions)));
}

#[test]
fn rejects_null_framebuffer_address() {
    let mut storage = std::vec![0u32; 4];

    let mut framebuffer = make_limine_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.address = ptr::null_mut();

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::InvalidAddress)));
}

#[test]
fn rejects_misaligned_framebuffer_address() {
    let mut storage = std::vec![0u32; 8];

    let mut framebuffer = make_limine_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.address = unsafe { storage.as_mut_ptr().cast::<u8>().add(1).cast::<c_void>() };

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::InvalidAddress)));
}

#[test]
fn rejects_invalid_framebuffer_color_masks() {
    let mut storage = std::vec![0u32; 4];

    let mut framebuffer = make_limine_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.red_mask_shift = 25;

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::UnsupportedFormat)));
}

#[test]
fn rejects_overlapping_framebuffer_color_masks() {
    let mut storage = std::vec![0u32; 4];

    let mut framebuffer = make_limine_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.green_mask_shift = 16;

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::UnsupportedFormat)));
}

#[test]
fn rejects_framebuffer_size_overflow() {
    let mut storage = std::vec![0u32; 4];

    let framebuffer = make_limine_framebuffer(&mut storage, 1, 2, u64::MAX);

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(result, Err(GraphicsError::InvalidDimensions)));
}

#[test]
fn rejects_offsets_that_overflow_the_address_space() {
    let mut storage = std::vec![0u32; 4];

    let framebuffer = make_framebuffer(&mut storage, 2, 2, usize::MAX - 3);

    assert_eq!(framebuffer.checked_offset(0, 0), Some(0));
    assert_eq!(framebuffer.checked_offset(1, 0), Some(4));
    assert_eq!(framebuffer.checked_offset(0, 1), Some(usize::MAX - 3));
    assert_eq!(framebuffer.checked_offset(1, 1), None);
    assert_eq!(framebuffer.checked_offset(2, 0), None);
    assert_eq!(framebuffer.checked_offset(0, 2), None);
}

#[test]
fn row_fill_rejects_span_overflow_without_writing() {
    let mut storage = std::vec![GUARD; 4];

    let framebuffer = make_framebuffer(&mut storage, 2, 2, usize::MAX - 3);

    framebuffer.fill_row(1, 0, 2, 0x00ff_ffff);

    assert!(storage.iter().all(|value| *value == GUARD));
}

#[test]
fn accepts_padded_pitch_and_keeps_rows_separate() {
    let (storage, mut display) = make_display(3, 3, 16);

    display.fill_rect(0, 0, 3, 3, Color::WHITE);

    for y in 0..3 {
        for x in 0..3 {
            assert_eq!(pixel(&storage, 16, x, y), 0x00ff_ffff);
        }

        assert_eq!(storage[y * 4 + 3], 0, "pitch padding must stay untouched");
    }
}
