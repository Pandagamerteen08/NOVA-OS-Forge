#![no_std]

//! Portable read-only block-device policy.
//!
//! The crate separates storage policy from a transport. A transport implements
//! [`BlockDevice`] for one device. [`BlockReader`] validates geometry, request
//! bounds, buffer size and alignment before it calls the transport.
//!
//! Layers, from the device up:
//!
//! 1. A transport, for example the kernel ATA driver, reads one block.
//! 2. [`BlockReader`] validates the request against the device geometry.
//! 3. [`gpt`] validates the partition table through a `BlockReader` and fills a
//!    caller-provided [`gpt::PartitionList`].
//! 4. [`partition::PartitionView`] turns one parser-validated partition into
//!    its own bounded block device. It also implements [`BlockDevice`], so a
//!    filesystem can read a partition without knowing absolute device LBAs.
//! 5. [`fat::validate`] validates a FAT12, FAT16 or FAT32 volume through a
//!    `PartitionView`. It reads only the boot sector and declared FAT32
//!    metadata, never writes, and returns a read-only [`fat::FatVolume`].
//!
//! [`range::BlockRange`] is a separate, lower-level abstraction: an arbitrary
//! bounded block range. It makes no GPT claim and can include the protective
//! MBR, the GPT headers or the partition-entry array. Do not use it where a
//! validated partition is required.
//!
//! There is deliberately no write interface. A future write API must add
//! power-loss and corruption tests before it is exposed.

#[cfg(test)]
extern crate std;

pub mod exfat;
pub mod fat;
pub mod gpt;
pub mod gpt_write;
pub mod partition;
pub mod range;

/// Smallest supported logical-block size.
pub const MIN_BLOCK_SIZE: usize = 512;

/// Largest supported logical-block size.
pub const MAX_BLOCK_SIZE: usize = 4096;

/// Reasons a device geometry is rejected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GeometryError {
    /// The logical-block size is below [`MIN_BLOCK_SIZE`].
    BlockSizeTooSmall,
    /// The logical-block size is above [`MAX_BLOCK_SIZE`].
    BlockSizeTooLarge,
    /// The logical-block size is not a power of two.
    BlockSizeNotPowerOfTwo,
    /// The device reports no logical blocks.
    ZeroBlockCount,
    /// The transfer limit is zero.
    ZeroTransferLimit,
    /// The buffer alignment is not a power of two.
    AlignmentNotPowerOfTwo,
    /// The alignment is larger than one logical block.
    AlignmentExceedsBlockSize,
    /// The byte capacity cannot be represented in `u64`.
    CapacityOverflow,
}

impl GeometryError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::BlockSizeTooSmall => "the logical-block size is too small",
            Self::BlockSizeTooLarge => "the logical-block size is too large",
            Self::BlockSizeNotPowerOfTwo => "the logical-block size is not a power of two",
            Self::ZeroBlockCount => "the device reports no logical blocks",
            Self::ZeroTransferLimit => "the device transfer limit is zero",
            Self::AlignmentNotPowerOfTwo => "the buffer alignment is not a power of two",
            Self::AlignmentExceedsBlockSize => "the buffer alignment is larger than one block",
            Self::CapacityOverflow => "the device byte capacity overflows",
        }
    }
}

/// Validated geometry for one block device.
///
/// The fields are private so every value comes from [`Geometry::new`]. The
/// constructor checks the size, power-of-two rules and the byte-capacity
/// multiplication.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Geometry {
    block_size: usize,
    block_count: u64,
    max_transfer_blocks: usize,
    buffer_alignment: usize,
}

impl Geometry {
    /// Builds a validated geometry.
    ///
    /// Supported block sizes are 512 through 4096 bytes and must be powers of
    /// two. The alignment must be a power of two no larger than one block.
    pub const fn new(
        block_size: usize,
        block_count: u64,
        max_transfer_blocks: usize,
        buffer_alignment: usize,
    ) -> Result<Self, GeometryError> {
        if block_size < MIN_BLOCK_SIZE {
            return Err(GeometryError::BlockSizeTooSmall);
        }

        if block_size > MAX_BLOCK_SIZE {
            return Err(GeometryError::BlockSizeTooLarge);
        }

        if !block_size.is_power_of_two() {
            return Err(GeometryError::BlockSizeNotPowerOfTwo);
        }

        if block_count == 0 {
            return Err(GeometryError::ZeroBlockCount);
        }

        if max_transfer_blocks == 0 {
            return Err(GeometryError::ZeroTransferLimit);
        }

        if !buffer_alignment.is_power_of_two() {
            return Err(GeometryError::AlignmentNotPowerOfTwo);
        }

        if buffer_alignment > block_size {
            return Err(GeometryError::AlignmentExceedsBlockSize);
        }

        if (block_size as u64).checked_mul(block_count).is_none() {
            return Err(GeometryError::CapacityOverflow);
        }

        Ok(Self {
            block_size,
            block_count,
            max_transfer_blocks,
            buffer_alignment,
        })
    }

    /// Returns the logical-block size in bytes.
    pub const fn block_size(&self) -> usize {
        self.block_size
    }

    /// Returns the number of logical blocks.
    pub const fn block_count(&self) -> u64 {
        self.block_count
    }

    /// Returns the largest request in logical blocks.
    pub const fn max_transfer_blocks(&self) -> usize {
        self.max_transfer_blocks
    }

    /// Returns the required buffer alignment in bytes.
    pub const fn buffer_alignment(&self) -> usize {
        self.buffer_alignment
    }

    /// Returns the device capacity in bytes.
    ///
    /// The constructor guarantees that this multiplication does not overflow.
    pub const fn capacity_bytes(&self) -> u64 {
        self.block_size as u64 * self.block_count
    }
}

/// Reasons a read request is rejected, or a transport error.
///
/// `Device` carries the transport error unchanged. A caller can inspect the
/// error type of its concrete device; this crate does not erase or reinterpret
/// hardware errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadError<E> {
    /// The buffer is empty.
    ZeroLength,
    /// The buffer length is not a whole number of logical blocks.
    BufferNotBlockMultiple { length: usize, block_size: usize },
    /// The buffer address does not meet the device alignment rule.
    MisalignedBuffer { alignment: usize },
    /// The request starts outside the device.
    OutOfRange { lba: u64, block_count: u64 },
    /// The request would cross the end of the device.
    CrossesCapacity {
        lba: u64,
        blocks: usize,
        block_count: u64,
    },
    /// The request exceeds the device transfer limit.
    TooManyBlocks { requested: usize, limit: usize },
    /// The end logical-block address overflowed.
    EndOverflow,
    /// The transport rejected the block.
    Device { lba: u64, error: E },
}

impl<E> ReadError<E> {
    /// Returns a short diagnostic for a policy error.
    ///
    /// A transport error is returned by the caller's concrete device type.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::ZeroLength => "the block request is empty",
            Self::BufferNotBlockMultiple { .. } => {
                "the buffer length is not a whole number of blocks"
            }
            Self::MisalignedBuffer { .. } => "the buffer address does not meet the alignment rule",
            Self::OutOfRange { .. } => "the block request starts outside the device",
            Self::CrossesCapacity { .. } => "the block request crosses the device capacity",
            Self::TooManyBlocks { .. } => "the block request exceeds the transfer limit",
            Self::EndOverflow => "the block request end address overflows",
            Self::Device { .. } => "the transport reported an error",
        }
    }
}

/// Read-only transport contract for one block device.
///
/// `geometry` must return a value built by [`Geometry::new`]. `read_block`
/// receives exactly one logical block. It must not write outside the supplied
/// slice. The implementation may return a transport-specific error type.
pub trait BlockDevice {
    /// Transport-specific error type.
    type Error;

    /// Returns the validated device geometry.
    fn geometry(&self) -> Geometry;

    /// Reads one logical block at `lba` into `buffer`.
    ///
    /// `buffer.len()` is always the geometry block size when called by
    /// [`BlockReader`]. A direct caller must supply that exact size.
    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error>;
}

/// Writable block transport contract for installer, formatter and update
/// operations.
///
/// Every method receives exactly one logical block worth of bytes for the
/// geometry's block size, matching [`BlockDevice::read_block`]. A successful
/// `write_block` is not durable until [`WritableBlockDevice::flush`] returns
/// success. The trait is additive so existing read-only transports and their
/// tests stay unchanged.
pub trait WritableBlockDevice: BlockDevice {
    /// Writes one complete logical block. Must reject an out-of-range LBA and
    /// must not write past `buffer.len()`.
    fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error>;

    /// Makes earlier block writes durable before returning success.
    fn flush(&mut self) -> Result<(), Self::Error>;
}

impl<D: BlockDevice + ?Sized> BlockDevice for &mut D {
    type Error = D::Error;

    fn geometry(&self) -> Geometry {
        (**self).geometry()
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        (**self).read_block(lba, buffer)
    }
}

impl<D: WritableBlockDevice + ?Sized> WritableBlockDevice for &mut D {
    fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error> {
        (**self).write_block(lba, buffer)
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        (**self).flush()
    }
}

/// Validated read-only block reader.
///
/// The reader stores the geometry once and validates every request before it
/// calls the transport. It never allocates and never writes to the device.
pub struct BlockReader<D> {
    device: D,
    geometry: Geometry,
}

impl<D: BlockDevice> BlockReader<D> {
    /// Wraps a device and stores its validated geometry.
    pub fn new(device: D) -> Self {
        let geometry = device.geometry();

        Self { device, geometry }
    }

    /// Returns the device geometry.
    pub const fn geometry(&self) -> Geometry {
        self.geometry
    }

    /// Returns the byte capacity.
    pub const fn capacity_bytes(&self) -> u64 {
        self.geometry.capacity_bytes()
    }

    /// Returns the wrapped transport.
    ///
    /// A caller uses this after partition-table validation to build a
    /// [`partition::PartitionView`] over the same device with one entry from
    /// the validated [`gpt::PartitionList`]. The stored geometry is discarded,
    /// so wrap the result again when a checked reader is needed. The device
    /// itself is unchanged.
    pub fn into_inner(self) -> D {
        self.device
    }

    /// Reads one or more whole logical blocks into `buffer`.
    ///
    /// The buffer must be non-empty, a whole number of blocks long and aligned
    /// to the geometry's alignment. The request is rejected if it starts or
    /// ends outside the device, exceeds the transfer limit, or overflows.
    ///
    /// On a transport error the buffer may contain data from earlier blocks
    /// in the same request. The reader makes no atomicity claim.
    pub fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), ReadError<D::Error>> {
        if buffer.is_empty() {
            return Err(ReadError::ZeroLength);
        }

        if !buffer.len().is_multiple_of(self.geometry.block_size) {
            return Err(ReadError::BufferNotBlockMultiple {
                length: buffer.len(),
                block_size: self.geometry.block_size,
            });
        }

        let blocks = buffer.len() / self.geometry.block_size;

        if blocks > self.geometry.max_transfer_blocks {
            return Err(ReadError::TooManyBlocks {
                requested: blocks,
                limit: self.geometry.max_transfer_blocks,
            });
        }

        if lba >= self.geometry.block_count {
            return Err(ReadError::OutOfRange {
                lba,
                block_count: self.geometry.block_count,
            });
        }

        let end = lba
            .checked_add(blocks as u64)
            .ok_or(ReadError::EndOverflow)?;

        if end > self.geometry.block_count {
            return Err(ReadError::CrossesCapacity {
                lba,
                blocks,
                block_count: self.geometry.block_count,
            });
        }

        if !(buffer.as_ptr() as usize).is_multiple_of(self.geometry.buffer_alignment) {
            return Err(ReadError::MisalignedBuffer {
                alignment: self.geometry.buffer_alignment,
            });
        }

        for index in 0..blocks {
            let start = index * self.geometry.block_size;
            let end = start + self.geometry.block_size;
            let block_lba = lba + index as u64;

            self.device
                .read_block(block_lba, &mut buffer[start..end])
                .map_err(|error| ReadError::Device {
                    lba: block_lba,
                    error,
                })?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_BYTES: usize = 4096;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TestError {
        Transport,
    }

    struct MemoryDevice {
        geometry: Geometry,
        data: [u8; TEST_BYTES],
        fail_at: Option<u64>,
        reads: usize,
    }

    impl MemoryDevice {
        fn new(geometry: Geometry) -> Self {
            let mut data = [0u8; TEST_BYTES];

            for (index, byte) in data.iter_mut().enumerate() {
                *byte = (index as u8).wrapping_mul(37).wrapping_add(11);
            }

            Self {
                geometry,
                data,
                fail_at: None,
                reads: 0,
            }
        }
    }

    impl BlockDevice for MemoryDevice {
        type Error = TestError;

        fn geometry(&self) -> Geometry {
            self.geometry
        }

        fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
            if self.fail_at == Some(lba) {
                return Err(TestError::Transport);
            }

            if buffer.len() != self.geometry.block_size() {
                return Err(TestError::Transport);
            }

            let start = (lba as usize) * self.geometry.block_size();
            let end = start + self.geometry.block_size();
            buffer.copy_from_slice(&self.data[start..end]);
            self.reads += 1;

            Ok(())
        }
    }

    fn geometry(block_size: usize, blocks: u64, limit: usize) -> Geometry {
        Geometry::new(block_size, blocks, limit, 1).expect("valid geometry")
    }

    #[test]
    fn accepts_valid_geometry() {
        let value = geometry(512, 8, 4);

        assert_eq!(value.block_size(), 512);
        assert_eq!(value.block_count(), 8);
        assert_eq!(value.max_transfer_blocks(), 4);
        assert_eq!(value.buffer_alignment(), 1);
        assert_eq!(value.capacity_bytes(), 4096);
    }

    #[test]
    fn accepts_supported_block_sizes() {
        for size in [512, 1024, 2048, 4096] {
            let value = Geometry::new(size, 4, 1, 1).expect("supported size");
            assert_eq!(value.block_size(), size);
            assert_eq!(value.capacity_bytes(), (size * 4) as u64);
        }
    }

    #[test]
    fn rejects_invalid_geometry() {
        assert_eq!(
            Geometry::new(0, 1, 1, 1),
            Err(GeometryError::BlockSizeTooSmall)
        );
        assert_eq!(
            Geometry::new(256, 1, 1, 1),
            Err(GeometryError::BlockSizeTooSmall)
        );
        assert_eq!(
            Geometry::new(8192, 1, 1, 1),
            Err(GeometryError::BlockSizeTooLarge)
        );
        assert_eq!(
            Geometry::new(768, 1, 1, 1),
            Err(GeometryError::BlockSizeNotPowerOfTwo)
        );
        assert_eq!(
            Geometry::new(512, 0, 1, 1),
            Err(GeometryError::ZeroBlockCount)
        );
        assert_eq!(
            Geometry::new(512, 1, 0, 1),
            Err(GeometryError::ZeroTransferLimit)
        );
        assert_eq!(
            Geometry::new(512, 1, 1, 3),
            Err(GeometryError::AlignmentNotPowerOfTwo)
        );
        assert_eq!(
            Geometry::new(512, 1, 1, 1024),
            Err(GeometryError::AlignmentExceedsBlockSize)
        );
    }

    #[test]
    fn rejects_capacity_overflow() {
        assert_eq!(
            Geometry::new(512, u64::MAX / 512 + 1, 1, 1),
            Err(GeometryError::CapacityOverflow)
        );
        assert_eq!(
            Geometry::new(4096, u64::MAX / 4096 + 1, 1, 1),
            Err(GeometryError::CapacityOverflow)
        );
    }

    #[test]
    fn reads_first_middle_and_last_block() {
        let mut reader = BlockReader::new(MemoryDevice::new(geometry(512, 8, 1)));
        let mut buffer = [0u8; 512];

        reader.read_blocks(0, &mut buffer).expect("first block");
        assert_eq!(buffer[0], 11);
        assert_eq!(buffer[1], 48);

        reader.read_blocks(4, &mut buffer).expect("middle block");
        assert_eq!(buffer[0], (2048u16.wrapping_mul(37).wrapping_add(11)) as u8);

        reader.read_blocks(7, &mut buffer).expect("last block");
        assert_eq!(buffer[0], (3584u16.wrapping_mul(37).wrapping_add(11)) as u8);
    }

    #[test]
    fn reads_multiple_blocks_exactly() {
        let mut reader = BlockReader::new(MemoryDevice::new(geometry(512, 8, 3)));
        let mut buffer = [0u8; 1536];

        reader.read_blocks(2, &mut buffer).expect("three blocks");

        for block in 0..3 {
            for offset in 0..512 {
                let expected = ((2 + block) * 512 + offset) as u8;
                assert_eq!(
                    buffer[block * 512 + offset],
                    expected.wrapping_mul(37).wrapping_add(11)
                );
            }
        }
    }

    #[test]
    fn rejects_empty_request() {
        let mut reader = BlockReader::new(MemoryDevice::new(geometry(512, 8, 1)));

        assert_eq!(reader.read_blocks(0, &mut []), Err(ReadError::ZeroLength));
    }

    #[test]
    fn rejects_partial_block_buffers() {
        let mut reader = BlockReader::new(MemoryDevice::new(geometry(512, 8, 2)));
        let mut buffer = [0u8; 513];

        assert_eq!(
            reader.read_blocks(0, &mut buffer),
            Err(ReadError::BufferNotBlockMultiple {
                length: 513,
                block_size: 512
            })
        );

        let mut too_small = [0u8; 256];
        assert_eq!(
            reader.read_blocks(0, &mut too_small),
            Err(ReadError::BufferNotBlockMultiple {
                length: 256,
                block_size: 512
            })
        );
    }

    #[test]
    fn rejects_requests_outside_capacity() {
        let mut reader = BlockReader::new(MemoryDevice::new(geometry(512, 8, 2)));
        let mut buffer = [0u8; 1024];

        assert_eq!(
            reader.read_blocks(8, &mut buffer),
            Err(ReadError::OutOfRange {
                lba: 8,
                block_count: 8
            })
        );
        assert_eq!(
            reader.read_blocks(7, &mut buffer),
            Err(ReadError::CrossesCapacity {
                lba: 7,
                blocks: 2,
                block_count: 8
            })
        );
    }

    #[test]
    fn rejects_transfer_limit_and_alignment() {
        let mut reader = BlockReader::new(MemoryDevice::new(geometry(512, 8, 1)));
        let mut buffer = [0u8; 1024];

        assert_eq!(
            reader.read_blocks(0, &mut buffer),
            Err(ReadError::TooManyBlocks {
                requested: 2,
                limit: 1
            })
        );

        let aligned_geometry = Geometry::new(512, 8, 8, 8).expect("aligned geometry");
        let mut aligned_reader = BlockReader::new(MemoryDevice::new(aligned_geometry));

        #[repr(align(4096))]
        struct Aligned([u8; 513]);

        let mut data = Aligned([0u8; 513]);
        let misaligned = &mut data.0[1..];

        assert_eq!(
            aligned_reader.read_blocks(0, misaligned),
            Err(ReadError::MisalignedBuffer { alignment: 8 })
        );
    }

    #[test]
    fn reports_transport_error_with_lba() {
        let mut device = MemoryDevice::new(geometry(512, 8, 2));
        device.fail_at = Some(1);
        let mut reader = BlockReader::new(device);
        let mut buffer = [0u8; 1024];

        assert_eq!(
            reader.read_blocks(1, &mut buffer),
            Err(ReadError::Device {
                lba: 1,
                error: TestError::Transport
            })
        );
    }

    #[test]
    fn returns_the_wrapped_device() {
        let reader = BlockReader::new(MemoryDevice::new(geometry(512, 8, 1)));
        let mut device = reader.into_inner();
        let mut buffer = [0u8; 512];

        device.read_block(0, &mut buffer).expect("direct read");
        assert_eq!(buffer[0], 11);
    }

    #[test]
    fn exposes_capacity_and_description() {
        let reader = BlockReader::new(MemoryDevice::new(geometry(4096, 2, 1)));

        assert_eq!(reader.capacity_bytes(), 8192);
        assert_eq!(
            ReadError::<TestError>::CrossesCapacity {
                lba: 1,
                blocks: 2,
                block_count: 2
            }
            .description(),
            "the block request crosses the device capacity"
        );
        assert_eq!(
            GeometryError::CapacityOverflow.description(),
            "the device byte capacity overflows"
        );
    }
}
