
extern crate std;

use super::*;
use core::ffi::c_void;
use core::ptr;

// ============================================================
// TEST HELPERS
// ============================================================

fn make_framebuffer(
    storage: &mut [u32],
    width: usize,
    height: usize,
    pitch: usize,
) -> Framebuffer {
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

fn read_pixel(
    storage: &[u32],
    pitch: usize,
    x: usize,
    y: usize,
) -> u32 {
    storage[(y * pitch + x * 4) / 4]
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
fn accepts_standard_rgb_masks() {
    assert_eq!(
        validate_channel_masks((8, 16), (8, 8), (8, 0)),
        Ok(())
    );
}

#[test]
fn rejects_overlapping_color_masks() {
    assert_eq!(
        validate_channel_masks((8, 16), (8, 16), (8, 0)),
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

// ============================================================
// FRAMEBUFFER DRAWING TESTS
// ============================================================

#[test]
fn draws_pixel_at_correct_location() {
    let mut storage = std::vec![0u32; 8];
    let framebuffer = make_framebuffer(&mut storage, 2, 2, 16);

    let color = framebuffer.make_color(Color::new(12, 34, 56));

    framebuffer.draw_pixel(1, 1, color);

    assert_eq!(read_pixel(&storage, 16, 1, 1), 0x000c_2238);
}

#[test]
fn ignores_out_of_bounds_pixel() {
    let mut storage = std::vec![0xaaaa_aaaau32; 8];
    let framebuffer = make_framebuffer(&mut storage, 2, 2, 16);

    framebuffer.draw_pixel(2, 0, 0x1234_5678);
    framebuffer.draw_pixel(0, 2, 0x1234_5678);

    assert_eq!(storage, std::vec![0xaaaa_aaaau32; 8]);
}

#[test]
fn clears_visible_pixels_without_overwriting_pitch_padding() {
    let mut storage = std::vec![0xaaaa_aaaau32; 8];
    let framebuffer = make_framebuffer(&mut storage, 3, 2, 16);

    framebuffer.clear(0x1234_5678);

    for y in 0..2 {
        for x in 0..3 {
            assert_eq!(read_pixel(&storage, 16, x, y), 0x1234_5678);
        }

        assert_eq!(storage[y * 4 + 3], 0xaaaa_aaaa);
    }
}

#[test]
fn fills_rectangle_correctly() {
    let mut storage = std::vec![0u32; 8];
    let framebuffer = make_framebuffer(&mut storage, 3, 2, 16);

    framebuffer.fill_rect(0, 0, 2, 2, 0x1122_3344);

    for y in 0..2 {
        for x in 0..2 {
            assert_eq!(read_pixel(&storage, 16, x, y), 0x1122_3344);
        }

        assert_eq!(read_pixel(&storage, 16, 2, y), 0);
    }
}

#[test]
fn clips_rectangle_at_screen_boundaries() {
    let mut storage = std::vec![0u32; 8];
    let framebuffer = make_framebuffer(&mut storage, 3, 2, 16);

    framebuffer.fill_rect(
        1,
        0,
        usize::MAX,
        usize::MAX,
        0x1234_5678,
    );

    for y in 0..2 {
        assert_eq!(read_pixel(&storage, 16, 0, y), 0);
        assert_eq!(read_pixel(&storage, 16, 1, y), 0x1234_5678);
        assert_eq!(read_pixel(&storage, 16, 2, y), 0x1234_5678);
    }
}

#[test]
fn ignores_rectangle_outside_screen() {
    let mut storage = std::vec![0u32; 8];
    let framebuffer = make_framebuffer(&mut storage, 3, 2, 16);

    framebuffer.fill_rect(
        usize::MAX,
        usize::MAX,
        10,
        10,
        0xffffffff,
    );

    assert_eq!(storage, std::vec![0u32; 8]);
}

#[test]
fn ignores_zero_sized_rectangles() {
    let mut storage = std::vec![0u32; 8];
    let framebuffer = make_framebuffer(&mut storage, 3, 2, 16);

    framebuffer.fill_rect(0, 0, 0, 2, 0xffffffff);
    framebuffer.fill_rect(0, 0, 2, 0, 0xffffffff);

    assert_eq!(storage, std::vec![0u32; 8]);
}

#[test]
fn draws_rectangle_outline_without_filling_interior() {
    let mut storage = std::vec![0u32; 16];
    let framebuffer = make_framebuffer(&mut storage, 3, 3, 12);

    framebuffer.draw_rect(0, 0, 3, 3, 0xffffffff);

    for y in 0..3 {
        for x in 0..3 {
            let expected = if x == 1 && y == 1 {
                0
            } else {
                0xffffffff
            };

            assert_eq!(read_pixel(&storage, 12, x, y), expected);
        }
    }
}

#[test]
fn draws_single_pixel_rectangle() {
    let mut storage = std::vec![0u32; 4];
    let framebuffer = make_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.draw_rect(1, 1, 1, 1, 0xffffffff);

    assert_eq!(read_pixel(&storage, 8, 1, 1), 0xffffffff);
}

#[test]
fn ignores_zero_sized_rectangle_outline() {
    let mut storage = std::vec![0u32; 4];
    let framebuffer = make_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.draw_rect(0, 0, 0, 2, 0xffffffff);
    framebuffer.draw_rect(0, 0, 2, 0, 0xffffffff);

    assert_eq!(storage, std::vec![0u32; 4]);
}

// ============================================================
// FONT TESTS
// ============================================================

#[test]
fn uppercase_and_lowercase_glyphs_match() {
    assert_eq!(glyph('A'), glyph('a'));
}

#[test]
fn space_glyph_contains_no_pixels() {
    assert_eq!(glyph(' '), [0; 7]);
}

#[test]
fn unsupported_character_uses_fallback_glyph() {
    assert_eq!(glyph('?'), [31, 17, 1, 2, 4, 0, 4]);
}

// ============================================================
// DISPLAY INITIALIZATION TESTS
// ============================================================

#[test]
fn rejects_missing_limine_response() {
    let result = unsafe {
        Display::from_limine(ptr::null_mut())
    };

    assert!(matches!(
        result,
        Err(GraphicsError::MissingResponse)
    ));
}

#[test]
fn rejects_empty_limine_framebuffer_response() {
    let mut response = FramebufferResponse {
        revision: 0,
        framebuffer_count: 0,
        framebuffers: ptr::null_mut(),
    };

    let result = unsafe {
        Display::from_limine(&mut response)
    };

    assert!(matches!(
        result,
        Err(GraphicsError::NoFramebuffer)
    ));
}

#[test]
fn rejects_null_framebuffer_pointer() {
    let mut framebuffer_pointer: *mut LimineFramebuffer =
        ptr::null_mut();

    let mut response = FramebufferResponse {
        revision: 0,
        framebuffer_count: 1,
        framebuffers: &mut framebuffer_pointer,
    };

    let result = unsafe {
        Display::from_limine(&mut response)
    };

    assert!(matches!(
        result,
        Err(GraphicsError::NoFramebuffer)
    ));
}

#[test]
fn initializes_display_from_valid_limine_response() {
    let mut storage = std::vec![0u32; 4];

    let mut framebuffer =
        make_limine_framebuffer(&mut storage, 2, 2, 8);

    let mut framebuffer_pointer =
        &mut framebuffer as *mut LimineFramebuffer;

    let mut response = FramebufferResponse {
        revision: 0,
        framebuffer_count: 1,
        framebuffers: &mut framebuffer_pointer,
    };

    let display = unsafe {
        Display::from_limine(&mut response)
    }
    .expect("Valid framebuffer should initialize.");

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
fn rejects_zero_width_framebuffer() {
    let mut storage = std::vec![0u32; 4];

    let framebuffer =
        make_limine_framebuffer(&mut storage, 0, 2, 8);

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(
        result,
        Err(GraphicsError::InvalidDimensions)
    ));
}

#[test]
fn rejects_zero_height_framebuffer() {
    let mut storage = std::vec![0u32; 4];

    let framebuffer =
        make_limine_framebuffer(&mut storage, 2, 0, 8);

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(
        result,
        Err(GraphicsError::InvalidDimensions)
    ));
}

#[test]
fn rejects_unsupported_bits_per_pixel() {
    let mut storage = std::vec![0u32; 4];

    let mut framebuffer =
        make_limine_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.bpp = 24;

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(
        result,
        Err(GraphicsError::UnsupportedFormat)
    ));
}

#[test]
fn rejects_insufficient_framebuffer_pitch() {
    let mut storage = std::vec![0u32; 4];

    let framebuffer =
        make_limine_framebuffer(&mut storage, 3, 2, 8);

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(
        result,
        Err(GraphicsError::InvalidDimensions)
    ));
}

#[test]
fn rejects_null_framebuffer_address() {
    let mut storage = std::vec![0u32; 4];

    let mut framebuffer =
        make_limine_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.address = ptr::null_mut();

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(
        result,
        Err(GraphicsError::InvalidAddress)
    ));
}

#[test]
fn rejects_misaligned_framebuffer_address() {
    let mut storage = std::vec![0u32; 8];

    let mut framebuffer =
        make_limine_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.address = unsafe {
        storage
            .as_mut_ptr()
            .cast::<u8>()
            .add(1)
            .cast::<c_void>()
    };

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(
        result,
        Err(GraphicsError::InvalidAddress)
    ));
}

#[test]
fn rejects_invalid_framebuffer_color_masks() {
    let mut storage = std::vec![0u32; 4];

    let mut framebuffer =
        make_limine_framebuffer(&mut storage, 2, 2, 8);

    framebuffer.red_mask_shift = 25;

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(
        result,
        Err(GraphicsError::UnsupportedFormat)
    ));
}

#[test]
fn rejects_framebuffer_size_overflow() {
    let mut storage = std::vec![0u32; 4];

    let framebuffer = make_limine_framebuffer(
        &mut storage,
        1,
        2,
        u64::MAX,
    );

    let result = Display::from_framebuffer(&framebuffer);

    assert!(matches!(
        result,
        Err(GraphicsError::InvalidDimensions)
    ));
}
