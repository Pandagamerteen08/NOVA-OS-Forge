//! Bounded, read-only partition view.
//!
//! A [`PartitionView`] exposes one validated GPT partition as its own logical
//! block device. Logical block zero of the view is the partition's first
//! device block, and the reported block count is the partition's own block
//! count. Reads that would leave the partition are rejected before the
//! transport is called, so the view cannot reach the partition table, another
//! partition or the area beyond the device.
//!
//! The view stores the transport, the parent geometry, the partition start and
//! its own geometry. It allocates nothing, implements no write method and
//! never asks the transport for one.

use crate::gpt::PartitionEntry;
use crate::{BlockDevice, Geometry, GeometryError};

/// Reasons a partition view is rejected.
///
/// Every field comes from the caller or from the parent device. A view is
/// therefore safe even when its range does not come from the GPT parser.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PartitionError {
    /// The last LBA is before the first LBA.
    RangeInverted { first_lba: u64, last_lba: u64 },
    /// The first LBA covers the protective MBR or the primary GPT header.
    RangeStartsInMetadata { first_lba: u64 },
    /// The last LBA is at or past the end of the parent device.
    RangeOutsideDevice { last_lba: u64, block_count: u64 },
    /// The inclusive range cannot be converted to a block count.
    BlockCountOverflow { first_lba: u64, last_lba: u64 },
    /// The derived partition geometry is not valid.
    Geometry(GeometryError),
}

impl PartitionError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::RangeInverted { .. } => "the partition range ends before it starts",
            Self::RangeStartsInMetadata { .. } => {
                "the partition range starts in the protective MBR or primary GPT header"
            }
            Self::RangeOutsideDevice { .. } => "the partition range is outside the device",
            Self::BlockCountOverflow { .. } => "the partition block count overflows",
            Self::Geometry(_) => "the partition geometry is not valid",
        }
    }
}

/// Reason a read through a partition view fails.
///
/// The transport error is kept unchanged in [`Self::Device`], together with
/// both the partition-relative and the absolute block address.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PartitionReadError<E> {
    /// The supplied buffer is not exactly one logical block.
    BlockSize { expected: usize, found: usize },
    /// The partition-relative block is at or past the partition end.
    OutOfRange { lba: u64, block_count: u64 },
    /// Adding the relative block to the partition start overflowed.
    LbaOverflow { lba: u64, first_lba: u64 },
    /// The transport rejected the absolute block.
    Device {
        lba: u64,
        absolute_lba: u64,
        error: E,
    },
}

impl<E> PartitionReadError<E> {
    /// Returns a short diagnostic for a policy error.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::BlockSize { .. } => "the partition block buffer has the wrong size",
            Self::OutOfRange { .. } => "the partition block request is out of range",
            Self::LbaOverflow { .. } => "the partition block address overflows",
            Self::Device { .. } => "the transport reported an error",
        }
    }
}

/// Bounded read-only view over one GPT partition.
///
/// The view implements [`BlockDevice`], so it composes with [`BlockReader`]
/// like any other device. [`BlockReader`]: crate::BlockReader
pub struct PartitionView<D> {
    device: D,
    parent: Geometry,
    first_lba: u64,
    geometry: Geometry,
}

impl<D: BlockDevice> PartitionView<D> {
    /// Builds a view over a validated GPT partition entry.
    ///
    /// The entry range is checked again. The view does not trust the parser
    /// and rejects a range that starts in GPT metadata or leaves the device.
    pub fn new(device: D, entry: &PartitionEntry) -> Result<Self, PartitionError> {
        Self::from_range(device, entry.first_lba, entry.last_lba)
    }

    /// Builds a view over an inclusive range of device LBAs.
    ///
    /// The range must start at LBA 2 or later, so the view can never expose
    /// the protective MBR at LBA 0 or the primary GPT header at LBA 1. The
    /// last LBA must be inside the parent device. A validated
    /// [`PartitionEntry`] already satisfies both rules.
    pub fn from_range(device: D, first_lba: u64, last_lba: u64) -> Result<Self, PartitionError> {
        let parent = device.geometry();

        if first_lba > last_lba {
            return Err(PartitionError::RangeInverted {
                first_lba,
                last_lba,
            });
        }

        if first_lba < 2 {
            return Err(PartitionError::RangeStartsInMetadata { first_lba });
        }

        if last_lba >= parent.block_count() {
            return Err(PartitionError::RangeOutsideDevice {
                last_lba,
                block_count: parent.block_count(),
            });
        }

        let block_count = last_lba
            .checked_sub(first_lba)
            .and_then(|value| value.checked_add(1))
            .ok_or(PartitionError::BlockCountOverflow {
                first_lba,
                last_lba,
            })?;

        let geometry = Geometry::new(
            parent.block_size(),
            block_count,
            parent.max_transfer_blocks(),
            parent.buffer_alignment(),
        )
        .map_err(PartitionError::Geometry)?;

        Ok(Self {
            device,
            parent,
            first_lba,
            geometry,
        })
    }

    /// Returns the partition geometry.
    pub const fn geometry(&self) -> Geometry {
        self.geometry
    }

    /// Returns the partition capacity in bytes.
    ///
    /// This is the partition size, not the parent device size. The
    /// constructor guarantees that the multiplication does not overflow.
    pub const fn capacity_bytes(&self) -> u64 {
        self.geometry.capacity_bytes()
    }

    /// Returns the first device LBA of the partition.
    pub const fn first_lba(&self) -> u64 {
        self.first_lba
    }

    /// Returns the last device LBA of the partition, inclusive.
    pub const fn last_lba(&self) -> u64 {
        self.first_lba + (self.geometry.block_count() - 1)
    }

    /// Maps a partition-relative block to a device block.
    ///
    /// Returns `None` when the relative block is outside the partition or the
    /// addition overflows. The view never calls the transport in that case.
    pub fn device_lba(&self, lba: u64) -> Option<u64> {
        if lba >= self.geometry.block_count() {
            return None;
        }

        self.first_lba.checked_add(lba)
    }
}

impl<D: BlockDevice> BlockDevice for PartitionView<D> {
    type Error = PartitionReadError<D::Error>;

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        let expected = self.parent.block_size();

        if buffer.len() != expected {
            return Err(PartitionReadError::BlockSize {
                expected,
                found: buffer.len(),
            });
        }

        if lba >= self.geometry.block_count() {
            return Err(PartitionReadError::OutOfRange {
                lba,
                block_count: self.geometry.block_count(),
            });
        }

        let absolute_lba =
            self.first_lba
                .checked_add(lba)
                .ok_or(PartitionReadError::LbaOverflow {
                    lba,
                    first_lba: self.first_lba,
                })?;

        self.device
            .read_block(absolute_lba, buffer)
            .map_err(|error| PartitionReadError::Device {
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
    use crate::gpt::{Guid, PartitionName};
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

    /// Device that records every absolute LBA it is asked to read.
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

    fn expected_byte(lba: u64, offset: usize) -> u8 {
        (lba.wrapping_mul(53).wrapping_add(offset as u64) & 0xff) as u8
    }

    fn geometry() -> Geometry {
        Geometry::new(BLOCK, SECTORS, 128, 1).expect("valid geometry")
    }

    fn entry(first_lba: u64, last_lba: u64) -> PartitionEntry {
        PartitionEntry {
            index: 1,
            type_guid: Guid::new([0x22; 16]),
            unique_guid: Guid::new([0x33; 16]),
            first_lba,
            last_lba,
            attributes: 0,
            name: PartitionName::from_units([0; 36]).expect("empty name"),
        }
    }

    fn make_view(
        first_lba: u64,
        last_lba: u64,
    ) -> (PartitionView<RecordingDevice>, Rc<RefCell<Vec<u64>>>) {
        let (device, reads) = RecordingDevice::new(geometry());
        let view = PartitionView::from_range(device, first_lba, last_lba).expect("valid view");

        (view, reads)
    }

    #[test]
    fn builds_a_view_over_a_validated_entry() {
        let (device, _reads) = RecordingDevice::new(geometry());
        let view = PartitionView::new(device, &entry(513, 1023)).expect("view");

        assert_eq!(view.geometry().block_size(), BLOCK);
        assert_eq!(view.geometry().block_count(), 511);
        assert_eq!(view.geometry().max_transfer_blocks(), 128);
        assert_eq!(view.geometry().buffer_alignment(), 1);
        assert_eq!(view.first_lba(), 513);
        assert_eq!(view.last_lba(), 1023);
    }

    #[test]
    fn reports_the_partition_capacity_not_the_device_capacity() {
        let (view, _reads) = make_view(34, 511);

        assert_eq!(view.geometry().block_count(), 478);
        assert_eq!(view.capacity_bytes(), 478 * 512);
        assert_ne!(view.capacity_bytes(), SECTORS * 512);
    }

    #[test]
    fn reports_the_full_device_capacity_for_a_covering_partition() {
        let (view, _reads) = make_view(2, SECTORS - 1);

        assert_eq!(view.geometry().block_count(), SECTORS - 2);
        assert_eq!(view.capacity_bytes(), (SECTORS - 2) * 512);
    }

    #[test]
    fn translates_relative_lbas() {
        let (view, _reads) = make_view(513, 1023);

        assert_eq!(view.device_lba(0), Some(513));
        assert_eq!(view.device_lba(1), Some(514));
        assert_eq!(view.device_lba(255), Some(768));
        assert_eq!(view.device_lba(510), Some(1023));
        assert_eq!(view.device_lba(511), None);
        assert_eq!(view.device_lba(u64::MAX), None);
    }

    #[test]
    fn reads_first_middle_and_last_block() {
        let (mut view, reads) = make_view(513, 1023);
        let mut buffer = [0u8; BLOCK];

        view.read_block(0, &mut buffer).expect("first block");
        assert_eq!(buffer[0], expected_byte(513, 0));
        assert_eq!(buffer[511], expected_byte(513, 511));

        view.read_block(255, &mut buffer).expect("middle block");
        assert_eq!(buffer[0], expected_byte(768, 0));

        view.read_block(510, &mut buffer).expect("last block");
        assert_eq!(buffer[0], expected_byte(1023, 0));

        assert_eq!(*reads.borrow(), vec![513, 768, 1023]);
    }

    #[test]
    fn keeps_alignment_and_transfer_limit() {
        let parent = Geometry::new(4096, 256, 7, 4096).expect("aligned geometry");
        let (device, _reads) = RecordingDevice::new(parent);
        let view = PartitionView::from_range(device, 6, 127).expect("view");

        assert_eq!(view.geometry().block_size(), 4096);
        assert_eq!(view.geometry().max_transfer_blocks(), 7);
        assert_eq!(view.geometry().buffer_alignment(), 4096);
        assert_eq!(view.geometry().block_count(), 122);
        assert_eq!(view.capacity_bytes(), 122 * 4096);
    }

    #[test]
    fn rejects_reads_at_or_past_the_partition_end() {
        let (mut view, reads) = make_view(513, 1023);
        let mut buffer = [0u8; BLOCK];

        assert_eq!(
            view.read_block(511, &mut buffer),
            Err(PartitionReadError::OutOfRange {
                lba: 511,
                block_count: 511
            })
        );
        assert_eq!(
            view.read_block(u64::MAX, &mut buffer),
            Err(PartitionReadError::OutOfRange {
                lba: u64::MAX,
                block_count: 511
            })
        );
        assert!(reads.borrow().is_empty());
    }

    #[test]
    fn rejects_a_mis_sized_block_buffer() {
        let (mut view, reads) = make_view(513, 1023);
        let mut buffer = [0u8; 256];

        assert_eq!(
            view.read_block(0, &mut buffer),
            Err(PartitionReadError::BlockSize {
                expected: 512,
                found: 256
            })
        );
        assert!(reads.borrow().is_empty());
    }

    #[test]
    fn rejects_a_reader_request_that_starts_at_the_end() {
        let (view, reads) = make_view(513, 1023);
        let mut reader = BlockReader::new(view);
        let mut buffer = [0u8; BLOCK];

        assert_eq!(
            reader.read_blocks(511, &mut buffer),
            Err(ReadError::OutOfRange {
                lba: 511,
                block_count: 511
            })
        );
        assert!(reads.borrow().is_empty());
    }

    #[test]
    fn rejects_a_reader_request_that_crosses_the_end() {
        let (view, reads) = make_view(513, 1023);
        let mut reader = BlockReader::new(view);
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

        reader
            .read_blocks(509, &mut buffer)
            .expect("two final blocks");
        assert_eq!(*reads.borrow(), vec![1022, 1023]);
    }

    fn construction_error(
        result: Result<PartitionView<RecordingDevice>, PartitionError>,
    ) -> PartitionError {
        match result {
            Err(error) => error,
            Ok(_) => panic!("the partition view was accepted"),
        }
    }

    #[test]
    fn rejects_an_inverted_range() {
        let (device, reads) = RecordingDevice::new(geometry());

        assert_eq!(
            construction_error(PartitionView::from_range(device, 600, 500)),
            PartitionError::RangeInverted {
                first_lba: 600,
                last_lba: 500
            }
        );
        assert!(reads.borrow().is_empty());
    }

    #[test]
    fn rejects_a_range_that_starts_in_gpt_metadata() {
        let (device, _reads) = RecordingDevice::new(geometry());
        assert_eq!(
            construction_error(PartitionView::from_range(device, 0, 100)),
            PartitionError::RangeStartsInMetadata { first_lba: 0 }
        );

        let (device, _reads) = RecordingDevice::new(geometry());
        assert_eq!(
            construction_error(PartitionView::from_range(device, 1, 100)),
            PartitionError::RangeStartsInMetadata { first_lba: 1 }
        );
    }

    #[test]
    fn rejects_a_range_outside_the_device() {
        let (device, _reads) = RecordingDevice::new(geometry());
        assert_eq!(
            construction_error(PartitionView::from_range(device, 100, SECTORS)),
            PartitionError::RangeOutsideDevice {
                last_lba: SECTORS,
                block_count: SECTORS
            }
        );

        let (device, _reads) = RecordingDevice::new(geometry());
        assert_eq!(
            construction_error(PartitionView::from_range(device, 100, u64::MAX)),
            PartitionError::RangeOutsideDevice {
                last_lba: u64::MAX,
                block_count: SECTORS
            }
        );
    }

    #[test]
    fn accepts_a_range_that_ends_at_the_last_device_block() {
        let (device, _reads) = RecordingDevice::new(geometry());
        let view = PartitionView::from_range(device, 1500, SECTORS - 1).expect("last block");

        assert_eq!(view.last_lba(), SECTORS - 1);
        assert_eq!(view.geometry().block_count(), SECTORS - 1500);
    }

    #[test]
    fn propagates_a_transport_error_with_both_addresses() {
        let (mut device, reads) = RecordingDevice::new(geometry());
        device.fail_at = Some(768);
        let mut view = PartitionView::from_range(device, 513, 1023).expect("view");
        let mut buffer = [0u8; BLOCK];

        assert_eq!(
            view.read_block(255, &mut buffer),
            Err(PartitionReadError::Device {
                lba: 255,
                absolute_lba: 768,
                error: TestError::Transport
            })
        );
        assert!(reads.borrow().is_empty());
    }

    #[test]
    fn reports_a_wrapped_transport_error_with_both_addresses() {
        let (mut device, _reads) = RecordingDevice::new(geometry());
        device.fail_at = Some(1023);
        let view = PartitionView::from_range(device, 513, 1023).expect("view");
        let mut reader = BlockReader::new(view);
        let mut buffer = [0u8; BLOCK];

        assert_eq!(
            reader.read_blocks(510, &mut buffer),
            Err(ReadError::Device {
                lba: 510,
                error: PartitionReadError::Device {
                    lba: 510,
                    absolute_lba: 1023,
                    error: TestError::Transport
                }
            })
        );
    }

    #[test]
    fn keeps_neighbouring_partitions_isolated() {
        let (mut boot, boot_reads) = make_view(34, 511);
        let mut buffer = [0u8; BLOCK];

        for lba in 0..boot.geometry().block_count() {
            boot.read_block(lba, &mut buffer)
                .expect("inside the partition");
        }

        let seen = boot_reads.borrow().clone();
        assert_eq!(seen.len() as u64, boot.geometry().block_count());
        assert_eq!(seen.first().copied(), Some(34));
        assert_eq!(seen.last().copied(), Some(511));
        assert!(seen.iter().all(|lba| (34..=511).contains(lba)));

        let (mut data, data_reads) = make_view(513, 1023);

        for lba in 0..data.geometry().block_count() {
            data.read_block(lba, &mut buffer)
                .expect("inside the partition");
        }

        let seen = data_reads.borrow().clone();
        assert_eq!(seen.first().copied(), Some(513));
        assert_eq!(seen.last().copied(), Some(1023));
        assert!(seen.iter().all(|lba| (513..=1023).contains(lba)));
    }

    #[test]
    fn reads_do_not_change_the_device() {
        let (mut view, reads) = make_view(34, 511);
        let mut first = [0u8; BLOCK];
        let mut second = [0u8; BLOCK];

        view.read_block(0, &mut first).expect("first read");
        view.read_block(0, &mut second).expect("second read");

        // The type has no write method and the transport is only asked to
        // read. Repeating a read returns the same bytes.
        assert_eq!(first, second);
        assert_eq!(*reads.borrow(), vec![34, 34]);
    }

    #[test]
    fn accepts_the_largest_representable_block_count() {
        let blocks = u64::MAX / BLOCK as u64;
        let parent = Geometry::new(BLOCK, blocks, 1, 1).expect("huge geometry");
        let (device, _reads) = RecordingDevice::new(parent);
        let view = PartitionView::from_range(device, 2, blocks - 1).expect("view");

        assert_eq!(view.geometry().block_count(), blocks - 2);
        assert_eq!(view.capacity_bytes(), (blocks - 2) * BLOCK as u64);
        assert_eq!(view.device_lba(blocks - 3), Some(blocks - 1));
    }

    #[test]
    fn describes_construction_and_read_errors() {
        assert_eq!(
            PartitionError::RangeInverted {
                first_lba: 2,
                last_lba: 1
            }
            .description(),
            "the partition range ends before it starts"
        );
        assert_eq!(
            PartitionError::RangeStartsInMetadata { first_lba: 1 }.description(),
            "the partition range starts in the protective MBR or primary GPT header"
        );
        assert_eq!(
            PartitionError::RangeOutsideDevice {
                last_lba: 10,
                block_count: 10
            }
            .description(),
            "the partition range is outside the device"
        );
        assert_eq!(
            PartitionError::BlockCountOverflow {
                first_lba: 2,
                last_lba: u64::MAX
            }
            .description(),
            "the partition block count overflows"
        );
        assert_eq!(
            PartitionError::Geometry(GeometryError::ZeroBlockCount).description(),
            "the partition geometry is not valid"
        );
        assert_eq!(
            PartitionReadError::<TestError>::OutOfRange {
                lba: 4,
                block_count: 4
            }
            .description(),
            "the partition block request is out of range"
        );
        assert_eq!(
            PartitionReadError::<TestError>::LbaOverflow {
                lba: 1,
                first_lba: u64::MAX
            }
            .description(),
            "the partition block address overflows"
        );
        assert_eq!(
            PartitionReadError::<TestError>::BlockSize {
                expected: 512,
                found: 1
            }
            .description(),
            "the partition block buffer has the wrong size"
        );
        assert_eq!(
            PartitionReadError::<TestError>::Device {
                lba: 1,
                absolute_lba: 2,
                error: TestError::Transport
            }
            .description(),
            "the transport reported an error"
        );
    }
}
