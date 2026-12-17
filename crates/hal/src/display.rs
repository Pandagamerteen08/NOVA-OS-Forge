//! Framebuffer abstraction.

use crate::{Error, PhysicalAddress, Result};

/// Pixel format of a framebuffer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PixelFormat {
    /// Little-endian 32-bit `0x00RRGGBB` pixels.
    Xrgb8888,
}

impl PixelFormat {
    /// Bytes per pixel, or zero for an unknown format.
    pub const fn bytes_per_pixel(self) -> u32 {
        match self {
            Self::Xrgb8888 => 4,
        }
    }
}

/// Validated framebuffer geometry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FramebufferInfo {
    /// Visible width in pixels.
    pub width: u32,
    /// Visible height in pixels.
    pub height: u32,
    /// Pitch in pixels (must be at least `width`).
    pub stride: u32,
    /// Pixel format.
    pub format: PixelFormat,
    /// Physical base address when the firmware maps one directly.
    pub physical_address: Option<PhysicalAddress>,
    /// True when the framebuffer can be written.
    pub writable: bool,
}

impl FramebufferInfo {
    /// Validates geometry and overflow limits.
    pub fn validate(&self) -> Result<()> {
        if self.width == 0 || self.height == 0 || self.stride < self.width {
            return Err(Error::InvalidArgument);
        }
        let pixel_bytes = u64::from(self.stride)
            .checked_mul(u64::from(self.height))
            .and_then(|pixels| pixels.checked_mul(u64::from(self.format.bytes_per_pixel())))
            .ok_or(Error::Overflow)?;
        if pixel_bytes == 0 || pixel_bytes > u64::from(u32::MAX) * 4 {
            return Err(Error::LimitExceeded);
        }
        Ok(())
    }

    /// Returns the byte offset of `(x, y)` inside the framebuffer.
    pub fn pixel_offset(&self, x: u32, y: u32) -> Result<u64> {
        self.validate()?;
        if x >= self.width || y >= self.height {
            return Err(Error::InvalidArgument);
        }
        let index = u64::from(y)
            .checked_mul(u64::from(self.stride))
            .and_then(|row| row.checked_add(u64::from(x)))
            .ok_or(Error::Overflow)?;
        index
            .checked_mul(u64::from(self.format.bytes_per_pixel()))
            .ok_or(Error::Overflow)
    }
}

/// Validates a rectangle write against framebuffer geometry and pixel count.
pub fn validate_rect(
    info: &FramebufferInfo,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    pixel_count: usize,
) -> Result<()> {
    info.validate()?;
    if width == 0 || height == 0 {
        return Err(Error::InvalidArgument);
    }
    let right = x.checked_add(width).ok_or(Error::Overflow)?;
    let bottom = y.checked_add(height).ok_or(Error::Overflow)?;
    if right > info.width || bottom > info.height {
        return Err(Error::InvalidArgument);
    }
    let expected = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(Error::Overflow)?;
    if u64::try_from(pixel_count).map_err(|_| Error::Overflow)? != expected {
        return Err(Error::InvalidArgument);
    }
    Ok(())
}

/// Framebuffer backend implemented by the firmware/GPU display driver.
pub trait Framebuffer {
    /// Returns current geometry and format.
    fn info(&self) -> Result<FramebufferInfo>;

    /// Writes a tightly packed rectangle of pixels in `info().format`.
    fn write_rect(&mut self, x: u32, y: u32, width: u32, height: u32, pixels: &[u32])
    -> Result<()>;

    /// Presents pending updates to the display.
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> FramebufferInfo {
        FramebufferInfo {
            width: 640,
            height: 480,
            stride: 640,
            format: PixelFormat::Xrgb8888,
            physical_address: Some(PhysicalAddress(0x8000_0000)),
            writable: true,
        }
    }

    #[test]
    fn framebuffer_geometry_is_validated() {
        assert_eq!(info().validate(), Ok(()));
        let mut bad = info();
        bad.width = 0;
        assert_eq!(bad.validate(), Err(Error::InvalidArgument));
        let mut narrow = info();
        narrow.stride = 639;
        assert_eq!(narrow.validate(), Err(Error::InvalidArgument));
        let mut huge = info();
        huge.width = 1_000_000;
        huge.stride = 1_000_000;
        huge.height = 1_000_000;
        assert_eq!(huge.validate(), Err(Error::LimitExceeded));
        let mut wide = info();
        wide.width = u32::MAX;
        wide.stride = u32::MAX;
        wide.height = u32::MAX;
        assert_eq!(wide.validate(), Err(Error::Overflow));
    }

    #[test]
    fn pixel_offsets_are_checked() {
        let info = info();
        assert_eq!(info.pixel_offset(0, 0), Ok(0));
        assert_eq!(info.pixel_offset(1, 1), Ok(640 * 4 + 4));
        assert_eq!(info.pixel_offset(640, 0), Err(Error::InvalidArgument));
        assert_eq!(info.pixel_offset(0, 480), Err(Error::InvalidArgument));
    }

    #[test]
    fn rectangles_check_bounds_and_pixel_count() {
        let info = info();
        assert_eq!(validate_rect(&info, 0, 0, 2, 2, 4), Ok(()));
        assert_eq!(validate_rect(&info, 639, 479, 1, 1, 1), Ok(()));
        assert_eq!(
            validate_rect(&info, 0, 0, 2, 2, 3),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            validate_rect(&info, 639, 0, 2, 1, 2),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            validate_rect(&info, 0, 0, 0, 1, 0),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            validate_rect(&info, u32::MAX, 0, 2, 1, 2),
            Err(Error::Overflow)
        );
    }
}
