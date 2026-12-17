//! Block-device abstraction.

use crate::{Error, Result};

/// Geometry of a block device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BlockGeometry {
    /// Bytes per logical block.
    pub block_size: u32,
    /// Number of logical blocks.
    pub block_count: u64,
    /// True when writes are rejected by the device.
    pub read_only: bool,
    /// Largest number of blocks one transfer may contain.
    pub max_transfer_blocks: u32,
}

impl BlockGeometry {
    /// Validates the geometry invariant.
    pub fn validate(&self) -> Result<()> {
        if !self.block_size.is_power_of_two() || !(512..=65536).contains(&self.block_size) {
            return Err(Error::InvalidArgument);
        }
        if self.block_count == 0 || self.max_transfer_blocks == 0 {
            return Err(Error::InvalidArgument);
        }
        self.block_count
            .checked_mul(u64::from(self.block_size))
            .ok_or(Error::Overflow)?;
        Ok(())
    }

    /// Returns the byte size of one transfer.
    pub fn transfer_bytes(&self, block_count: u32) -> Result<usize> {
        self.validate()?;
        if block_count == 0 || block_count > self.max_transfer_blocks {
            return Err(Error::InvalidArgument);
        }
        let bytes = u64::from(block_count)
            .checked_mul(u64::from(self.block_size))
            .ok_or(Error::Overflow)?;
        usize::try_from(bytes).map_err(|_| Error::Overflow)
    }
}

/// Validates one block request before a driver touches the device.
pub fn validate_block_request(
    geometry: &BlockGeometry,
    lba: u64,
    block_count: u32,
    buffer_len: usize,
    write: bool,
) -> Result<usize> {
    geometry.validate()?;
    if write && geometry.read_only {
        return Err(Error::PermissionDenied);
    }
    let expected = geometry.transfer_bytes(block_count)?;
    if buffer_len != expected {
        return Err(Error::InvalidArgument);
    }
    let end = lba
        .checked_add(u64::from(block_count))
        .ok_or(Error::Overflow)?;
    if end > geometry.block_count {
        return Err(Error::InvalidArgument);
    }
    Ok(expected)
}

/// Block-device transport implemented by a kernel driver.
///
/// Implementations must reject requests outside the geometry, reject writes
/// when `read_only` is set and never trust caller lengths. [`validate_block_request`]
/// centralizes those checks.
pub trait BlockDevice {
    /// Returns the validated device geometry.
    fn geometry(&self) -> Result<BlockGeometry>;

    /// Reads `count` blocks starting at `lba` into `buffer`.
    fn read_blocks(&mut self, lba: u64, count: u32, buffer: &mut [u8]) -> Result<()>;

    /// Writes `count` blocks starting at `lba` from `buffer`.
    ///
    /// Read-only transports return [`Error::NotSupported`].
    fn write_blocks(&mut self, lba: u64, count: u32, buffer: &[u8]) -> Result<()> {
        let _ = (lba, count, buffer);
        Err(Error::NotSupported)
    }

    /// Flushes completed writes to the device.
    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry() -> BlockGeometry {
        BlockGeometry {
            block_size: 512,
            block_count: 1024,
            read_only: false,
            max_transfer_blocks: 8,
        }
    }

    #[test]
    fn geometry_rejects_bad_parameters() {
        assert_eq!(geometry().validate(), Ok(()));
        assert_eq!(
            BlockGeometry {
                block_size: 300,
                ..geometry()
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            BlockGeometry {
                block_count: 0,
                ..geometry()
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            BlockGeometry {
                max_transfer_blocks: 0,
                ..geometry()
            }
            .validate(),
            Err(Error::InvalidArgument)
        );
    }

    #[test]
    fn block_requests_check_bounds_lengths_and_readonly() {
        let g = geometry();
        assert_eq!(validate_block_request(&g, 0, 1, 512, false), Ok(512));
        assert_eq!(validate_block_request(&g, 1023, 1, 512, true), Ok(512));
        assert_eq!(
            validate_block_request(&g, 1023, 2, 1024, false),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            validate_block_request(&g, u64::MAX, 1, 512, false),
            Err(Error::Overflow)
        );
        assert_eq!(
            validate_block_request(&g, 0, 1, 511, false),
            Err(Error::InvalidArgument)
        );
        assert_eq!(
            validate_block_request(&g, 0, 9, 4608, false),
            Err(Error::InvalidArgument)
        );
        let ro = BlockGeometry {
            read_only: true,
            ..g
        };
        assert_eq!(
            validate_block_request(&ro, 0, 1, 512, true),
            Err(Error::PermissionDenied)
        );
        assert_eq!(validate_block_request(&ro, 0, 1, 512, false), Ok(512));
    }
}
