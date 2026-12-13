//! Arbitrary bounded read-only block range.
//!
//! A [`BlockRange`] exposes an inclusive range of device blocks as its own
//! logical block device. The range is bounded by the parent device and by its
//! own inclusive first and last LBA. Logical block zero of the range is the
//! first device block of the range.
//!
//! A range is **not** a GPT partition. It makes no claim about GPT metadata,
//! the protective MBR, the GPT headers or the partition-entry array. A range
//! that starts at LBA 2 or LBA 0 is accepted, because the range only promises
//! that every request inside it maps inside the parent device.
//!
//! Use [`crate::partition::PartitionView`] for one GPT partition. That type
//! accepts only a parser-produced entry and is the only read-only view that
//! guarantees the metadata boundary.
//!
//! The range stores the transport, the parent geometry, the first LBA and its
//! own geometry. It allocates nothing, implements no write method and never
//! asks the transport for one.

use crate::{BlockDevice, Geometry, GeometryError};

/// Reasons a bounded block range is rejected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RangeError {
    /// The last LBA is before the first LBA.
    RangeInverted { first_lba: u64, last_lba: u64 },
    /// The last LBA is at or past the end of the parent device.
    RangeOutsideDevice { last_lba: u64, block_count: u64 },
    /// The inclusive range cannot be converted to a block count.
    BlockCountOverflow { first_lba: u64, last_lba: u64 },
    /// The derived range geometry is not valid.
    Geometry(GeometryError),
}

impl RangeError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::RangeInverted { .. } => "the block range ends before it starts",
            Self::RangeOutsideDevice { .. } => "the block range is outside the device",
            Self::BlockCountOverflow { .. } => "the block-range count overflows",
            Self::Geometry(_) => "the block-range geometry is not valid",
        }
    }
}

/// Reason a read through a bounded range fails.
///
/// The transport error is kept unchanged in [`Self::Device`], together with
/// both the range-relative and the absolute block address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RangeReadError<E> {
    /// The supplied buffer is not exactly one logical block.
    BlockSize { expected: usize, found: usize },
    /// The range-relative block is at or past the range end.
    OutOfRange { lba: u64, block_count: u64 },
    /// Adding the relative block to the range start overflowed.
    LbaOverflow { lba: u64, first_lba: u64 },
    /// The transport rejected the absolute block.
    Device {
        lba: u64,
        absolute_lba: u64,
        error: E,
    },
}

impl<E> RangeReadError<E> {
    /// Returns a short diagnostic for a policy error.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::BlockSize { .. } => "the block buffer has the wrong size",
            Self::OutOfRange { .. } => "the block request is out of range",
            Self::LbaOverflow { .. } => "the block address overflows",
            Self::Device { .. } => "the transport reported an error",
        }
    }
}

/// Bounded read-only view over an inclusive device block range.
///
/// The type makes no GPT claim. It is a general bounded range, not a validated
/// partition. It implements [`BlockDevice`], so it composes with
/// [`crate::BlockReader`] like any other device.
pub struct BlockRange<D> {
    device: D,
    parent: Geometry,
    first_lba: u64,
    geometry: Geometry,
}

impl<D: BlockDevice> BlockRange<D> {
    /// Builds a view over an inclusive range of device LBAs.
    ///
    /// The range must lie inside the parent device. LBA 0 is accepted, so a
    /// caller can wrap the protective MBR or a GPT header. This constructor
    /// makes no claim that the range is a GPT partition and gives no
    /// guarantee about GPT metadata.
    pub fn new(device: D, first_lba: u64, last_lba: u64) -> Result<Self, RangeError> {
        let parent = device.geometry();

        if first_lba > last_lba {
            return Err(RangeError::RangeInverted {
                first_lba,
                last_lba,
            });
        }

        if last_lba >= parent.block_count() {
            return Err(RangeError::RangeOutsideDevice {
                last_lba,
                block_count: parent.block_count(),
            });
        }

        let block_count = last_lba
            .checked_sub(first_lba)
            .and_then(|value| value.checked_add(1))
            .ok_or(RangeError::BlockCountOverflow {
                first_lba,
                last_lba,
            })?;

        let geometry = Geometry::new(
            parent.block_size(),
            block_count,
            parent.max_transfer_blocks(),
            parent.buffer_alignment(),
        )
        .map_err(RangeError::Geometry)?;

        Ok(Self {
            device,
            parent,
            first_lba,
            geometry,
        })
    }

    /// Returns the range geometry.
    pub const fn geometry(&self) -> Geometry {
        self.geometry
    }

    /// Returns the range capacity in bytes.
    ///
    /// This is the range size, not the parent device size. The constructor
    /// guarantees that the multiplication does not overflow.
    pub const fn capacity_bytes(&self) -> u64 {
        self.geometry.capacity_bytes()
    }

    /// Returns the first device LBA of the range.
    pub const fn first_lba(&self) -> u64 {
        self.first_lba
    }

    /// Returns the last device LBA of the range, inclusive.
    ///
    /// The constructor guarantees `last_lba < parent block count`, so the
    /// addition cannot overflow. The value saturates as a second guard.
    pub const fn last_lba(&self) -> u64 {
        self.first_lba
            .saturating_add(self.geometry.block_count() - 1)
    }

    /// Maps a range-relative block to a device block.
    ///
    /// Returns `None` when the relative block is outside the range or the
    /// addition overflows. The range never calls the transport in that case.
    pub fn device_lba(&self, lba: u64) -> Option<u64> {
        if lba >= self.geometry.block_count() {
            return None;
        }

        self.first_lba.checked_add(lba)
    }

    /// Returns the wrapped transport.
    ///
    /// The range geometry is discarded. This does not bypass any check: the
    /// caller receives the same transport it supplied, and a new range or
    /// partition view validates its own bounds again.
    pub fn into_inner(self) -> D {
        self.device
    }
}

impl<D: BlockDevice> BlockDevice for BlockRange<D> {
    type Error = RangeReadError<D::Error>;

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        let expected = self.parent.block_size();

        if buffer.len() != expected {
            return Err(RangeReadError::BlockSize {
                expected,
                found: buffer.len(),
            });
        }

        if lba >= self.geometry.block_count() {
            return Err(RangeReadError::OutOfRange {
                lba,
                block_count: self.geometry.block_count(),
            });
        }

        let absolute_lba = self
            .first_lba
            .checked_add(lba)
            .ok_or(RangeReadError::LbaOverflow {
                lba,
                first_lba: self.first_lba,
            })?;

        self.device
            .read_block(absolute_lba, buffer)
            .map_err(|error| RangeReadError::Device {
                lba,
                absolute_lba,
                error,
            })
    }
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockReader, ReadError};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::vec;
    use std::vec::Vec;

    const BLOCK: usize = 512;
    const SECTORS: u64 = 2048;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TestError {
        Transport,
    }

    struct RecordingDevice {
        geometry: Geometry,
        reads: Rc<RefCell<Vec<u64>>>,
        fail_at: Option<u64>,
    }

    impl RecordingDevice {
        fn new(geometry: Geometry) -> (Self, Rc<RefCell<Vec<u64>>>) {
            let reads = Rc::new(RefCell::new(Vec::new()));
            let device = Self {
                geometry,
                reads: Rc::clone(&reads),
                fail_at: None,
            };

            (device, reads)
        }
    }

    impl BlockDevice for RecordingDevice {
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

            let seed = lba.wrapping_mul(53);

            for (offset, byte) in buffer.iter_mut().enumerate() {
                *byte = (seed.wrapping_add(offset as u64) & 0xff) as u8;
            }

            self.reads.borrow_mut().push(lba);
            Ok(())
        }
    }

    fn geometry() -> Geometry {
        Geometry::new(BLOCK, SECTORS, 128, 1).expect("valid geometry")
    }

    fn error(result: Result<BlockRange<RecordingDevice>, RangeError>) -> RangeError {
        match result {
            Err(error) => error,
            Ok(_) => panic!("the range was accepted"),
        }
    }

    #[test]
    fn exposes_the_range_geometry_and_capacity() {
        let (device, _reads) = RecordingDevice::new(geometry());
        let range = BlockRange::new(device, 513, 1023).expect("range");

        assert_eq!(range.geometry().block_count(), 511);
        assert_eq!(range.geometry().block_size(), BLOCK);
        assert_eq!(range.geometry().max_transfer_blocks(), 128);
        assert_eq!(range.geometry().buffer_alignment(), 1);
        assert_eq!(range.first_lba(), 513);
        assert_eq!(range.last_lba(), 1023);
        assert_eq!(range.capacity_bytes(), 511 * 512);
    }

    #[test]
    fn accepts_a_range_that_starts_at_lba_zero() {
        let (device, reads) = RecordingDevice::new(geometry());
        let mut range = BlockRange::new(device, 0, 1).expect("range");
        let mut buffer = [0u8; BLOCK];

        range.read_block(0, &mut buffer).expect("mbr block");

        assert_eq!(range.geometry().block_count(), 2);
        assert_eq!(*reads.borrow(), vec![0]);
    }

    #[test]
    fn accepts_a_range_over_the_primary_gpt_metadata() {
        // The range does not protect GPT metadata. LBA 2 is the first block of
        // the standard primary entry array, and this range reads it.
        let (device, reads) = RecordingDevice::new(geometry());
        let mut range = BlockRange::new(device, 2, 511).expect("range");
        let mut buffer = [0u8; BLOCK];

        range.read_block(0, &mut buffer).expect("entry-array block");

        assert_eq!(range.first_lba(), 2);
        assert_eq!(*reads.borrow(), vec![2]);
    }

    #[test]
    fn rejects_an_inverted_range() {
        let (device, reads) = RecordingDevice::new(geometry());

        assert_eq!(
            error(BlockRange::new(device, 600, 500)),
            RangeError::RangeInverted {
                first_lba: 600,
                last_lba: 500
            }
        );
        assert!(reads.borrow().is_empty());
    }

    #[test]
    fn rejects_a_range_outside_the_device() {
        let (device, _reads) = RecordingDevice::new(geometry());
        assert_eq!(
            error(BlockRange::new(device, 100, SECTORS)),
            RangeError::RangeOutsideDevice {
                last_lba: SECTORS,
                block_count: SECTORS
            }
        );

        let (device, _reads) = RecordingDevice::new(geometry());
        assert_eq!(
            error(BlockRange::new(device, 100, u64::MAX)),
            RangeError::RangeOutsideDevice {
                last_lba: u64::MAX,
                block_count: SECTORS
            }
        );
    }

    #[test]
    fn rejects_reads_outside_the_range() {
        let (device, reads) = RecordingDevice::new(geometry());
        let mut range = BlockRange::new(device, 513, 1023).expect("range");
        let mut buffer = [0u8; BLOCK];

        assert_eq!(
            range.read_block(511, &mut buffer),
            Err(RangeReadError::OutOfRange {
                lba: 511,
                block_count: 511
            })
        );
        assert_eq!(
            range.read_block(u64::MAX, &mut buffer),
            Err(RangeReadError::OutOfRange {
                lba: u64::MAX,
                block_count: 511
            })
        );
        assert!(reads.borrow().is_empty());
    }

    #[test]
    fn rejects_a_mis_sized_block_buffer() {
        let (device, reads) = RecordingDevice::new(geometry());
        let mut range = BlockRange::new(device, 513, 1023).expect("range");
        let mut buffer = [0u8; 256];

        assert_eq!(
            range.read_block(0, &mut buffer),
            Err(RangeReadError::BlockSize {
                expected: 512,
                found: 256
            })
        );
        assert!(reads.borrow().is_empty());
    }

    #[test]
    fn wrapped_reader_rejects_a_request_that_crosses_the_end() {
        let (device, reads) = RecordingDevice::new(geometry());
        let range = BlockRange::new(device, 513, 1023).expect("range");
        let mut reader = BlockReader::new(range);
        let mut buffer = [0u8; 2 * BLOCK];

        assert_eq!(
            reader.read_blocks(510, &mut buffer),
            Err(ReadError::CrossesCapacity {
                lba: 510,
                blocks: 2,
                block_count: 511
            })
        );
        assert!(reads.borrow().is_empty());
    }

    #[test]
    fn propagates_a_transport_error_with_both_addresses() {
        let (mut device, reads) = RecordingDevice::new(geometry());
        device.fail_at = Some(768);
        let mut range = BlockRange::new(device, 513, 1023).expect("range");
        let mut buffer = [0u8; BLOCK];

        assert_eq!(
            range.read_block(255, &mut buffer),
            Err(RangeReadError::Device {
                lba: 255,
                absolute_lba: 768,
                error: TestError::Transport
            })
        );
        assert!(reads.borrow().is_empty());
    }

    #[test]
    fn returns_the_wrapped_device() {
        let (device, _reads) = RecordingDevice::new(geometry());
        let range = BlockRange::new(device, 34, 511).expect("range");
        let mut device = range.into_inner();
        let mut buffer = [0u8; BLOCK];

        device.read_block(34, &mut buffer).expect("direct read");
        assert_eq!(buffer[0], (34u64 * 53) as u8);
    }

    #[test]
    fn accepts_the_largest_representable_block_count() {
        let blocks = u64::MAX / BLOCK as u64;
        let parent = Geometry::new(BLOCK, blocks, 1, 1).expect("huge geometry");
        let (device, _reads) = RecordingDevice::new(parent);
        let range = BlockRange::new(device, 0, blocks - 1).expect("range");

        assert_eq!(range.geometry().block_count(), blocks);
        assert_eq!(range.last_lba(), blocks - 1);
        assert_eq!(range.device_lba(blocks - 1), Some(blocks - 1));
    }

    #[test]
    fn describes_every_error() {
        assert_eq!(
            RangeError::RangeInverted {
                first_lba: 2,
                last_lba: 1
            }
            .description(),
            "the block range ends before it starts"
        );
        assert_eq!(
            RangeError::RangeOutsideDevice {
                last_lba: 10,
                block_count: 10
            }
            .description(),
            "the block range is outside the device"
        );
        assert_eq!(
            RangeError::BlockCountOverflow {
                first_lba: 2,
                last_lba: u64::MAX
            }
            .description(),
            "the block-range count overflows"
        );
        assert_eq!(
            RangeError::Geometry(GeometryError::ZeroBlockCount).description(),
            "the block-range geometry is not valid"
        );
        assert_eq!(
            RangeReadError::<TestError>::BlockSize {
                expected: 512,
                found: 1
            }
            .description(),
            "the block buffer has the wrong size"
        );
        assert_eq!(
            RangeReadError::<TestError>::OutOfRange {
                lba: 4,
                block_count: 4
            }
            .description(),
            "the block request is out of range"
        );
        assert_eq!(
            RangeReadError::<TestError>::LbaOverflow {
                lba: 1,
                first_lba: u64::MAX
            }
            .description(),
            "the block address overflows"
        );
        assert_eq!(
            RangeReadError::<TestError>::Device {
                lba: 1,
                absolute_lba: 2,
                error: TestError::Transport
            }
            .description(),
            "the transport reported an error"
        );
    }
}
