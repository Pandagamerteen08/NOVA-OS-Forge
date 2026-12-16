//! Kernel-owned bounded full-screen display surface.
//!
//! The service keeps the single validated [`Display`] created during boot and
//! exposes only geometry and bounded rectangle presentation to ring-3 clients.
//! User code never receives the framebuffer address, pitch, channel masks or
//! device access. A future compositor can reuse the same surface boundary.

use core::cell::UnsafeCell;

use nova_graphics::Display;
use nova_syscall::{
    ERROR_ARGUMENT, ERROR_FAULT, ERROR_STATE, SURFACE_FORMAT_XRGB8888, SurfaceInfo,
};

/// Largest rectangle (in pixels) accepted by one present call.
pub const MAX_PRESENT_PIXELS: usize = 16_384;

struct DisplayCell(UnsafeCell<Option<Display>>);

// Safety: the single-core kernel accesses the display only from boot code with
// interrupts disabled or from a syscall handler, which runs with IF clear. The
// keyboard and timer interrupt handlers never touch the display.
unsafe impl Sync for DisplayCell {}

static DISPLAY: DisplayCell = DisplayCell(UnsafeCell::new(None));

/// Stores the boot-validated display for syscall clients.
pub fn initialize(display: Display) {
    // Safety: boot owns the cell before any user task exists.
    unsafe {
        *DISPLAY.0.get() = Some(display);
    }
}

/// Returns the read-only surface geometry for a user client.
pub fn info() -> Result<SurfaceInfo, u64> {
    // Safety: syscall handlers run with interrupts disabled and boot code has
    // finished writing the cell.
    unsafe {
        let Some(display) = (*DISPLAY.0.get()).as_ref() else {
            return Err(ERROR_STATE);
        };
        let geometry = display.info();

        if geometry.width > u32::MAX as usize || geometry.height > u32::MAX as usize {
            return Err(ERROR_STATE);
        }

        Ok(SurfaceInfo {
            width: geometry.width as u32,
            height: geometry.height as u32,
            format: SURFACE_FORMAT_XRGB8888,
            bytes_per_pixel: 4,
            max_present_pixels: MAX_PRESENT_PIXELS as u32,
            reserved: [0; 3],
        })
    }
}

/// Validates a rectangle before any user bytes are copied.
pub fn validate_rect(x: u32, y: u32, width: u32, height: u32) -> Result<usize, u64> {
    let geometry = info().map_err(|_| ERROR_STATE)?;
    let count = (width as u64)
        .checked_mul(height as u64)
        .ok_or(ERROR_ARGUMENT)?;

    if width == 0
        || height == 0
        || count > MAX_PRESENT_PIXELS as u64
        || u64::from(x) + u64::from(width) > u64::from(geometry.width)
        || u64::from(y) + u64::from(height) > u64::from(geometry.height)
    {
        return Err(ERROR_ARGUMENT);
    }

    usize::try_from(count).map_err(|_| ERROR_ARGUMENT)
}

/// Present one already-validated XRGB8888 rectangle.
pub fn present(x: u32, y: u32, width: u32, height: u32, pixels: &[u32]) -> Result<(), u64> {
    let count = validate_rect(x, y, width, height)?;

    if pixels.len() != count {
        return Err(ERROR_ARGUMENT);
    }

    // Safety: syscall handlers run with interrupts disabled; the cell is only
    // initialized once during boot.
    unsafe {
        let Some(display) = (*DISPLAY.0.get()).as_mut() else {
            return Err(ERROR_STATE);
        };

        if !display.present_xrgb8888(
            x as usize,
            y as usize,
            width as usize,
            height as usize,
            pixels,
        ) {
            return Err(ERROR_FAULT);
        }
    }

    Ok(())
}
