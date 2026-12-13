//! Bounded, read-only partition view built from a validated GPT entry.
//!
//! A [`PartitionView`] exposes one GPT partition as its own logical block
//! device. Logical block zero of the view is the partition's first device
//! block, and the reported block count is the partition's own block count.
//! Reads that would leave the partition are rejected before the transport is
//! called, so the view cannot reach the partition table, another partition or
//! the area beyond the device.
//!
//! The only constructor takes a [`PartitionEntry`], and that type has private
//! fields and is built only by [`crate::gpt::parse`]. A caller therefore cannot
//! pass an arbitrary block range off as a validated partition. For an
//! arbitrary bounded range use [`crate::range::BlockRange`], which makes no
//! GPT claim.
//!
//! The view stores the transport, the parent geometry, the partition start and
//! its own geometry. It allocates nothing, implements no write method and
//! never asks the transport for one.

use crate::gpt::PartitionEntry;
use crate::range::{BlockRange, RangeError, RangeReadError};
use crate::{BlockDevice, Geometry};

/// Reason a partition view is rejected.
///
/// Only a validated entry can reach [`PartitionView::new`], so every variant
/// is a defence-in-depth check against a stale or foreign entry rather than a
/// reachable path through the public parser.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PartitionError {
    /// The entry starts in the protective MBR or the primary GPT header.
    StartsInMetadata { first_lba: u64 },
    /// The bounded range rejected the entry.
    Range(RangeError),
}

impl PartitionError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::StartsInMetadata { .. } => {
                "the partition range starts in the protective MBR or primary GPT header"
            }
            Self::Range(error) => error.description(),
        }
    }
}

/// Reason a read through a partition view fails.
///
/// A partition read and a bounded-range read fail for the same reasons, so the
/// type is shared. The transport error is kept unchanged in
/// [`RangeReadError::Device`], together with both the partition-relative and
/// the absolute block address.
pub type PartitionReadError<E> = RangeReadError<E>;

/// Bounded read-only view over one validated GPT partition.
///
/// The view implements [`BlockDevice`], so it composes with
/// [`crate::BlockReader`] like any other device.
///
/// ```compile_fail
/// use nova_storage::partition::PartitionView;
///
/// // No generic-range constructor exists: only a validated entry is accepted.
/// fn build<D: nova_storage::BlockDevice>(device: D) {
///     let _ = PartitionView::from_range(device, 2, 511);
/// }
/// ```
pub struct PartitionView<D> {
    range: BlockRange<D>,
}

impl<D: BlockDevice> PartitionView<D> {
    /// Builds a view over one validated GPT partition entry.
    ///
    /// The entry comes from [`crate::gpt::parse`]; a caller cannot construct
    /// one. The view does not trust the entry blindly: it rejects a range that
    /// starts in GPT metadata and a range that leaves the device. A stale or
    /// foreign entry therefore cannot escape the device that owns this view.
    pub fn new(device: D, entry: &PartitionEntry) -> Result<Self, PartitionError> {
        let first_lba = entry.first_lba();

        if first_lba < 2 {
            return Err(PartitionError::StartsInMetadata { first_lba });
        }

        let range =
            BlockRange::new(device, first_lba, entry.last_lba()).map_err(PartitionError::Range)?;

        Ok(Self { range })
    }

    /// Returns the partition geometry.
    pub const fn geometry(&self) -> Geometry {
        self.range.geometry()
    }

    /// Returns the partition capacity in bytes.
    ///
    /// This is the partition size, not the parent device size. The
    /// constructor guarantees that the multiplication does not overflow.
    pub const fn capacity_bytes(&self) -> u64 {
        self.range.capacity_bytes()
    }

    /// Returns the first device LBA of the partition.
    pub const fn first_lba(&self) -> u64 {
        self.range.first_lba()
    }

    /// Returns the last device LBA of the partition, inclusive.
    pub const fn last_lba(&self) -> u64 {
        self.range.last_lba()
    }

    /// Maps a partition-relative block to a device block.
    ///
    /// Returns `None` when the relative block is outside the partition or the
    /// addition overflows. The view never calls the transport in that case.
    pub fn device_lba(&self, lba: u64) -> Option<u64> {
        self.range.device_lba(lba)
    }
}

impl<D: BlockDevice> BlockDevice for PartitionView<D> {
    type Error = PartitionReadError<D::Error>;

    fn geometry(&self) -> Geometry {
        self.range.geometry()
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        self.range.read_block(lba, buffer)
    }
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpt::test_entry;
    use crate::{BlockReader, GeometryError, ReadError};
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

    fn make_view(
        first_lba: u64,
        last_lba: u64,
    ) -> (PartitionView<RecordingDevice>, Rc<RefCell<Vec<u64>>>) {
        let (device, reads) = RecordingDevice::new(geometry());
        let entry = test_entry(1, first_lba, last_lba);
        let view = PartitionView::new(device, &entry).expect("valid view");

        (view, reads)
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
    fn builds_a_view_over_a_validated_entry() {
        let (device, _reads) = RecordingDevice::new(geometry());
        let entry = test_entry(1, 513, 1023);
        let view = PartitionView::new(device, &entry).expect("view");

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
    fn reports_the_device_capacity_minus_the_metadata_for_a_covering_partition() {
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
        let entry = test_entry(1, 6, 127);
        let view = PartitionView::new(device, &entry).expect("view");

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

    #[test]
    fn rejects_an_inverted_range() {
        let (device, reads) = RecordingDevice::new(geometry());
        let entry = test_entry(1, 600, 500);

        assert_eq!(
            construction_error(PartitionView::new(device, &entry)),
            PartitionError::Range(RangeError::RangeInverted {
                first_lba: 600,
                last_lba: 500
            })
        );
        assert!(reads.borrow().is_empty());
    }

    #[test]
    fn rejects_an_entry_that_starts_in_gpt_metadata() {
        for first_lba in [0u64, 1] {
            let (device, reads) = RecordingDevice::new(geometry());
            let entry = test_entry(1, first_lba, 100);

            assert_eq!(
                construction_error(PartitionView::new(device, &entry)),
                PartitionError::StartsInMetadata { first_lba }
            );
            assert!(reads.borrow().is_empty());
        }
    }

    #[test]
    fn rejects_a_forged_entry_that_leaves_the_device() {
        let (device, reads) = RecordingDevice::new(geometry());
        let entry = test_entry(1, 100, SECTORS);

        assert_eq!(
            construction_error(PartitionView::new(device, &entry)),
            PartitionError::Range(RangeError::RangeOutsideDevice {
                last_lba: SECTORS,
                block_count: SECTORS
            })
        );
        assert!(reads.borrow().is_empty());

        let (device, _reads) = RecordingDevice::new(geometry());
        let entry = test_entry(1, 100, u64::MAX);
        assert_eq!(
            construction_error(PartitionView::new(device, &entry)),
            PartitionError::Range(RangeError::RangeOutsideDevice {
                last_lba: u64::MAX,
                block_count: SECTORS
            })
        );
    }

    #[test]
    fn accepts_a_range_that_ends_at_the_last_device_block() {
        let (device, _reads) = RecordingDevice::new(geometry());
        let entry = test_entry(1, 1500, SECTORS - 1);
        let view = PartitionView::new(device, &entry).expect("last block");

        assert_eq!(view.last_lba(), SECTORS - 1);
        assert_eq!(view.geometry().block_count(), SECTORS - 1500);
    }

    #[test]
    fn propagates_a_transport_error_with_both_addresses() {
        let (mut device, reads) = RecordingDevice::new(geometry());
        device.fail_at = Some(768);
        let entry = test_entry(1, 513, 1023);
        let mut view = PartitionView::new(device, &entry).expect("view");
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
        let entry = test_entry(1, 513, 1023);
        let view = PartitionView::new(device, &entry).expect("view");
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
    fn a_partition_view_never_reaches_the_entry_array() {
        // The primary GPT entry array starts at LBA 2. A view over the first
        // partition starts at LBA 34, so no accepted request reaches LBA 2.
        let (mut view, reads) = make_view(34, 511);
        let mut buffer = [0u8; BLOCK];

        for lba in 0..view.geometry().block_count() {
            view.read_block(lba, &mut buffer).expect("partition block");
        }

        assert!(reads.borrow().iter().all(|lba| *lba >= 34));
        assert!(!reads.borrow().iter().any(|lba| (2..34).contains(lba)));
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
        let entry = test_entry(1, 2, blocks - 1);
        let view = PartitionView::new(device, &entry).expect("view");

        assert_eq!(view.geometry().block_count(), blocks - 2);
        assert_eq!(view.capacity_bytes(), (blocks - 2) * BLOCK as u64);
        assert_eq!(view.last_lba(), blocks - 1);
        assert_eq!(view.device_lba(blocks - 3), Some(blocks - 1));
        assert_eq!(view.device_lba(blocks - 2), None);
    }

    #[test]
    fn describes_construction_and_read_errors() {
        assert_eq!(
            PartitionError::StartsInMetadata { first_lba: 1 }.description(),
            "the partition range starts in the protective MBR or primary GPT header"
        );
        assert_eq!(
            PartitionError::Range(RangeError::RangeInverted {
                first_lba: 2,
                last_lba: 1
            })
            .description(),
            "the block range ends before it starts"
        );
        assert_eq!(
            PartitionError::Range(RangeError::RangeOutsideDevice {
                last_lba: 10,
                block_count: 10
            })
            .description(),
            "the block range is outside the device"
        );
        assert_eq!(
            PartitionError::Range(RangeError::BlockCountOverflow {
                first_lba: 2,
                last_lba: u64::MAX
            })
            .description(),
            "the block-range count overflows"
        );
        assert_eq!(
            PartitionError::Range(RangeError::Geometry(GeometryError::ZeroBlockCount))
                .description(),
            "the block-range geometry is not valid"
        );
        assert_eq!(
            PartitionReadError::<TestError>::OutOfRange {
                lba: 4,
                block_count: 4
            }
            .description(),
            "the block request is out of range"
        );
        assert_eq!(
            PartitionReadError::<TestError>::LbaOverflow {
                lba: 1,
                first_lba: u64::MAX
            }
            .description(),
            "the block address overflows"
        );
        assert_eq!(
            PartitionReadError::<TestError>::BlockSize {
                expected: 512,
                found: 1
            }
            .description(),
            "the block buffer has the wrong size"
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
