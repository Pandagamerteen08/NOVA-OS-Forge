//! Deterministic GPT writer for NOVA install media and installed disks.
//!
//! The writer emits a protective MBR, a primary GPT header and entry array and
//! a matching backup copy. It is `no_std`, allocation-free and uses only
//! [`WritableBlockDevice`]. Every supplied partition is validated before the
//! first byte is written: GUIDs are non-zero, LBAs are ordered, ranges stay in
//! the usable area and no two ranges overlap. The caller owns the target disk;
//! NOVA only invokes this writer on an explicitly selected disposable disk.
//!
//! The on-disk structures follow the existing read-only parser in [`crate::gpt`],
//! which is used by tests and the storage service to verify the result.

use crate::WritableBlockDevice;
use crate::gpt::{GPT_REVISION, Guid, HEADER_SIZE, PartitionName};

/// Standard GPT entry count written by NOVA.
pub const ENTRY_COUNT: u32 = 128;
/// Standard GPT entry size in bytes.
pub const ENTRY_SIZE: u32 = 128;

/// One partition the caller wants written into the GPT entry array.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GptPartitionSpec {
    /// Non-zero partition type GUID.
    pub type_guid: Guid,
    /// Non-zero unique partition GUID.
    pub unique_guid: Guid,
    /// First inclusive LBA.
    pub first_lba: u64,
    /// Last inclusive LBA.
    pub last_lba: u64,
    /// Raw GPT attribute bits.
    pub attributes: u64,
    /// UTF-16LE partition name (up to 36 code units).
    pub name: [u16; 36],
}

impl GptPartitionSpec {
    /// Builds a zero-attribute partition spec after validating the name.
    pub fn new(
        type_guid: Guid,
        unique_guid: Guid,
        first_lba: u64,
        last_lba: u64,
        name: [u16; 36],
    ) -> Result<Self, GptWriteError<()>> {
        let _ = PartitionName::from_units(name).map_err(|_| GptWriteError::InvalidName)?;
        Ok(Self {
            type_guid,
            unique_guid,
            first_lba,
            last_lba,
            attributes: 0,
            name,
        })
    }
}

/// Errors returned before or during GPT writing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GptWriteError<E> {
    /// The device geometry is not usable for GPT.
    DeviceTooSmall,
    /// Unsupported logical block size.
    UnsupportedBlockSize { block_size: usize },
    /// Too many partitions for the fixed 128-entry table.
    TooManyPartitions,
    /// Disk GUID must be non-zero.
    DiskGuidZero,
    /// A partition type GUID is zero.
    TypeGuidZero { index: usize },
    /// A partition unique GUID is zero.
    UniqueGuidZero { index: usize },
    /// Duplicate partition unique GUID.
    DuplicateUniqueGuid { first: usize, second: usize },
    /// Invalid or empty partition name.
    InvalidName,
    /// A partition range is inverted or outside the usable area.
    PartitionOutsideUsable { index: usize },
    /// Two partitions overlap.
    PartitionOverlap { first: usize, second: usize },
    /// A transport read, write or flush failed.
    Device { lba: u64, error: E },
}

impl<E> GptWriteError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::DeviceTooSmall => "the device is too small for GPT",
            Self::UnsupportedBlockSize { .. } => "the block size is not supported for GPT",
            Self::TooManyPartitions => "too many partitions for the GPT entry table",
            Self::DiskGuidZero => "the disk GUID must be non-zero",
            Self::TypeGuidZero { .. } => "a partition type GUID is zero",
            Self::UniqueGuidZero { .. } => "a partition unique GUID is zero",
            Self::DuplicateUniqueGuid { .. } => "two partitions share a unique GUID",
            Self::InvalidName => "a partition name is invalid",
            Self::PartitionOutsideUsable { .. } => "a partition lies outside the usable GPT range",
            Self::PartitionOverlap { .. } => "two partitions overlap",
            Self::Device { .. } => "the block device failed while writing GPT",
        }
    }
}

/// Validated geometry values derived from one device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GptLayoutGeometry {
    /// Logical block size in bytes.
    pub block_size: u64,
    /// Number of logical blocks on the device.
    pub block_count: u64,
    /// First usable LBA, inclusive.
    pub first_usable_lba: u64,
    /// Last usable LBA, inclusive.
    pub last_usable_lba: u64,
    /// Number of blocks occupied by one entry array.
    pub entry_blocks: u64,
}

/// Validates geometry and partition specs without writing anything.
pub fn validate_geometry_and_specs<E>(
    block_size: usize,
    block_count: u64,
    specs: &[GptPartitionSpec],
) -> Result<GptLayoutGeometry, GptWriteError<E>> {
    if !matches!(block_size, 512 | 1024 | 2048 | 4096) {
        return Err(GptWriteError::UnsupportedBlockSize { block_size });
    }
    if specs.len() > ENTRY_COUNT as usize {
        return Err(GptWriteError::TooManyPartitions);
    }
    let entry_bytes = u64::from(ENTRY_COUNT) * u64::from(ENTRY_SIZE);
    let block_size_u64 = block_size as u64;
    let entry_blocks = entry_bytes.div_ceil(block_size_u64);
    let minimum_blocks = 2 + entry_blocks * 2 + 1;
    if block_count < minimum_blocks {
        return Err(GptWriteError::DeviceTooSmall);
    }
    let first_usable_lba = 2 + entry_blocks;
    let last_usable_lba = block_count - 1 - entry_blocks - 1;
    for (index, spec) in specs.iter().enumerate() {
        if spec.type_guid.is_zero() {
            return Err(GptWriteError::TypeGuidZero { index });
        }
        if spec.unique_guid.is_zero() {
            return Err(GptWriteError::UniqueGuidZero { index });
        }
        if PartitionName::from_units(spec.name).is_err() {
            return Err(GptWriteError::InvalidName);
        }
        if spec.first_lba > spec.last_lba
            || spec.first_lba < first_usable_lba
            || spec.last_lba > last_usable_lba
        {
            return Err(GptWriteError::PartitionOutsideUsable { index });
        }
        for (prior_index, prior) in specs[..index].iter().enumerate() {
            if prior.unique_guid == spec.unique_guid {
                return Err(GptWriteError::DuplicateUniqueGuid {
                    first: prior_index,
                    second: index,
                });
            }
            if spec.first_lba <= prior.last_lba && prior.first_lba <= spec.last_lba {
                return Err(GptWriteError::PartitionOverlap {
                    first: prior_index,
                    second: index,
                });
            }
        }
    }
    Ok(GptLayoutGeometry {
        block_size: block_size_u64,
        block_count,
        first_usable_lba,
        last_usable_lba,
        entry_blocks,
    })
}

fn crc32_update_raw(state: &mut u32, bytes: &[u8]) {
    for &byte in bytes {
        *state ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (*state & 1).wrapping_neg();
            *state = (*state >> 1) ^ (0xedb8_8320 & mask);
        }
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut state = 0xffff_ffffu32;
    crc32_update_raw(&mut state, bytes);
    !state
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_block<E>(
    device: &mut impl WritableBlockDevice<Error = E>,
    lba: u64,
    buffer: &[u8],
) -> Result<(), GptWriteError<E>> {
    device
        .write_block(lba, buffer)
        .map_err(|error| GptWriteError::Device { lba, error })
}

/// Fills one entry-array block with entries starting at `first_entry`.
///
/// Entries after `specs.len()` are zero, as required by the parser.
fn build_entry_block(
    block_size: usize,
    block_index: u64,
    specs: &[GptPartitionSpec],
    out: &mut [u8],
) {
    out.fill(0);
    let entries_per_block = block_size / ENTRY_SIZE as usize;
    let first_entry = block_index as usize * entries_per_block;
    for slot in 0..entries_per_block {
        let entry_index = first_entry + slot;
        let Some(spec) = specs.get(entry_index) else {
            break;
        };
        let offset = slot * ENTRY_SIZE as usize;
        out[offset..offset + 16].copy_from_slice(spec.type_guid.as_bytes());
        out[offset + 16..offset + 32].copy_from_slice(spec.unique_guid.as_bytes());
        put_u64(out, offset + 32, spec.first_lba);
        put_u64(out, offset + 40, spec.last_lba);
        put_u64(out, offset + 48, spec.attributes);
        for (unit_index, unit) in spec.name.iter().enumerate() {
            let name_offset = offset + 56 + unit_index * 2;
            out[name_offset..name_offset + 2].copy_from_slice(&unit.to_le_bytes());
        }
    }
}

fn build_header(
    out: &mut [u8],
    geometry: GptLayoutGeometry,
    disk_guid: Guid,
    current_lba: u64,
    backup_lba: u64,
    entry_lba: u64,
    entry_array_crc: u32,
) {
    out.fill(0);
    out[..8].copy_from_slice(b"EFI PART");
    put_u32(out, 8, GPT_REVISION);
    put_u32(out, 12, HEADER_SIZE);
    put_u32(out, 16, 0);
    put_u32(out, 20, 0);
    put_u64(out, 24, current_lba);
    put_u64(out, 32, backup_lba);
    put_u64(out, 40, geometry.first_usable_lba);
    put_u64(out, 48, geometry.last_usable_lba);
    out[56..72].copy_from_slice(disk_guid.as_bytes());
    put_u64(out, 72, entry_lba);
    put_u32(out, 80, ENTRY_COUNT);
    put_u32(out, 84, ENTRY_SIZE);
    put_u32(out, 88, entry_array_crc);
    let header_crc = crc32(&out[..HEADER_SIZE as usize]);
    put_u32(out, 16, header_crc);
}

/// Writes a complete protective MBR and primary + backup GPT to `device`.
///
/// The write order is MBR, primary entries, primary header, backup entries,
/// backup header, flush. All inputs are validated before the MBR is written.
/// A transport failure returns the failing LBA and original device error.
pub fn write_gpt<D: WritableBlockDevice>(
    device: &mut D,
    disk_guid: Guid,
    specs: &[GptPartitionSpec],
) -> Result<GptLayoutGeometry, GptWriteError<D::Error>> {
    let geometry = device.geometry();
    let block_size = geometry.block_size();
    let block_count = geometry.block_count();
    if disk_guid.is_zero() {
        return Err(GptWriteError::DiskGuidZero);
    }
    let layout = validate_geometry_and_specs(block_size, block_count, specs)?;
    let mut block = [0u8; 4096];
    let block_slice = &mut block[..block_size];

    // Protective MBR.
    block_slice.fill(0);
    block_slice[446] = 0x00;
    block_slice[447..450].copy_from_slice(&[0x00, 0x02, 0x00]);
    block_slice[450] = 0xee;
    block_slice[451..454].copy_from_slice(&[0xff, 0xff, 0xff]);
    put_u32(block_slice, 454, 1);
    let protective_size = (block_count - 1).min(u64::from(u32::MAX)) as u32;
    put_u32(block_slice, 458, protective_size);
    block_slice[510] = 0x55;
    block_slice[511] = 0xaa;
    write_block(device, 0, block_slice)?;

    // Primary entry array, computing the CRC incrementally.
    let mut crc_state = 0xffff_ffffu32;
    let primary_entry_lba = 2u64;
    for block_index in 0..layout.entry_blocks {
        build_entry_block(block_size, block_index, specs, block_slice);
        // Only the exact ENTRY_COUNT*ENTRY_SIZE bytes belong to the array; the
        // final block padding beyond the array is written as zero and excluded.
        let array_bytes = u64::from(ENTRY_COUNT) * u64::from(ENTRY_SIZE);
        let offset = block_index * layout.block_size;
        let remaining = array_bytes.saturating_sub(offset);
        let covered = remaining.min(layout.block_size) as usize;
        crc32_update_raw(&mut crc_state, &block_slice[..covered]);
        let lba = primary_entry_lba
            .checked_add(block_index)
            .ok_or(GptWriteError::DeviceTooSmall)?;
        write_block(device, lba, block_slice)?;
    }
    let array_crc = !crc_state;

    // Primary header at LBA 1.
    let backup_header_lba = block_count - 1;
    let primary_header_lba = 1u64;
    build_header(
        block_slice,
        layout,
        disk_guid,
        primary_header_lba,
        backup_header_lba,
        primary_entry_lba,
        array_crc,
    );
    write_block(device, primary_header_lba, block_slice)?;

    // Backup entry array immediately before the backup header.
    let backup_entry_lba = backup_header_lba - layout.entry_blocks;
    for block_index in 0..layout.entry_blocks {
        build_entry_block(block_size, block_index, specs, block_slice);
        let lba = backup_entry_lba + block_index;
        write_block(device, lba, block_slice)?;
    }

    // Backup header.
    build_header(
        block_slice,
        layout,
        disk_guid,
        backup_header_lba,
        primary_header_lba,
        backup_entry_lba,
        array_crc,
    );
    write_block(device, backup_header_lba, block_slice)?;

    device.flush().map_err(|error| GptWriteError::Device {
        lba: backup_header_lba,
        error,
    })?;
    Ok(layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpt::parse;
    use crate::{BlockDevice, BlockReader, Geometry};
    use std::vec;
    use std::vec::Vec;

    const BLOCK: usize = 512;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum DiskError {
        Range,
    }

    struct MemDisk {
        geometry: Geometry,
        data: Vec<u8>,
        fail_write_at: Option<u64>,
        flushes: u32,
    }

    impl MemDisk {
        fn new(blocks: u64) -> Self {
            Self {
                geometry: Geometry::new(BLOCK, blocks, 8, 8).unwrap(),
                data: vec![0u8; blocks as usize * BLOCK],
                fail_write_at: None,
                flushes: 0,
            }
        }
    }

    impl BlockDevice for MemDisk {
        type Error = DiskError;

        fn geometry(&self) -> Geometry {
            self.geometry
        }

        fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
            if buffer.len() != BLOCK || lba >= self.geometry.block_count() {
                return Err(DiskError::Range);
            }
            let start = lba as usize * BLOCK;
            buffer.copy_from_slice(&self.data[start..start + BLOCK]);
            Ok(())
        }
    }

    impl WritableBlockDevice for MemDisk {
        fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error> {
            if buffer.len() != BLOCK || lba >= self.geometry.block_count() {
                return Err(DiskError::Range);
            }
            if self.fail_write_at == Some(lba) {
                return Err(DiskError::Range);
            }
            let start = lba as usize * BLOCK;
            self.data[start..start + BLOCK].copy_from_slice(buffer);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), Self::Error> {
            self.flushes += 1;
            Ok(())
        }
    }

    fn guid(byte: u8) -> Guid {
        Guid::new([byte; 16])
    }

    fn name(text: &str) -> [u16; 36] {
        let mut units = [0u16; 36];
        for (index, unit) in text.encode_utf16().take(36).enumerate() {
            units[index] = unit;
        }
        units
    }

    fn sample_specs() -> [GptPartitionSpec; 2] {
        [
            GptPartitionSpec::new(
                guid(0x11),
                guid(0x21),
                2048,
                2048 + 8192 - 1,
                name("NOVA ESP"),
            )
            .unwrap(),
            GptPartitionSpec::new(
                guid(0x22),
                guid(0x31),
                2048 + 8192,
                2048 + 8192 + 16384 - 1,
                name("NOVA System A"),
            )
            .unwrap(),
        ]
    }

    #[test]
    fn writes_gpt_that_parser_accepts() {
        let mut disk = MemDisk::new(32768);
        let specs = sample_specs();
        let layout = write_gpt(&mut disk, guid(0xa5), &specs).unwrap();
        assert_eq!(layout.first_usable_lba, 34);
        assert_eq!(layout.last_usable_lba, 32768 - 1 - 32 - 1);
        assert_eq!(disk.flushes, 1);

        let mut reader = BlockReader::new(disk);
        let mut list = crate::gpt::PartitionList::new();
        let info = parse(&mut reader, &mut list).unwrap();
        assert_eq!(info.partition_count, 2);
        assert_eq!(info.first_usable_lba, layout.first_usable_lba);
        assert_eq!(info.last_usable_lba, layout.last_usable_lba);
        assert_eq!(list.len(), 2);
        let first = list.get(0).unwrap();
        assert_eq!(first.first_lba(), 2048);
        assert_eq!(first.last_lba(), 2048 + 8192 - 1);
        assert_eq!(first.type_guid(), guid(0x11));
        assert_eq!(first.unique_guid(), guid(0x21));
        let mut text = [0u8; 32];
        let len = first.name().to_utf8(&mut text).unwrap();
        assert_eq!(&text[..len], b"NOVA ESP");

        let second = list.get(1).unwrap();
        assert_eq!(second.first_lba(), 2048 + 8192);
        assert_eq!(second.block_count(), 16384);
    }

    #[test]
    fn rejects_invalid_specs_before_writing_any_sector() {
        let mut disk = MemDisk::new(32768);
        let valid = sample_specs();

        assert_eq!(
            write_gpt(&mut disk, Guid::ZERO, &valid),
            Err(GptWriteError::DiskGuidZero)
        );
        let mut zero_type = valid;
        zero_type[0].type_guid = Guid::ZERO;
        assert_eq!(
            write_gpt(&mut disk, guid(1), &zero_type),
            Err(GptWriteError::TypeGuidZero { index: 0 })
        );
        let mut overlap = valid;
        overlap[1].first_lba = overlap[0].last_lba;
        assert_eq!(
            write_gpt(&mut disk, guid(1), &overlap),
            Err(GptWriteError::PartitionOverlap {
                first: 0,
                second: 1
            })
        );
        let mut duplicate = valid;
        duplicate[1].unique_guid = duplicate[0].unique_guid;
        assert_eq!(
            write_gpt(&mut disk, guid(1), &duplicate),
            Err(GptWriteError::DuplicateUniqueGuid {
                first: 0,
                second: 1
            })
        );
        let mut outside = valid;
        outside[0].first_lba = 1;
        assert_eq!(
            write_gpt(&mut disk, guid(1), &outside),
            Err(GptWriteError::PartitionOutsideUsable { index: 0 })
        );
        let mut inverted = valid;
        inverted[0].last_lba = inverted[0].first_lba - 1;
        assert_eq!(
            write_gpt(&mut disk, guid(1), &inverted),
            Err(GptWriteError::PartitionOutsideUsable { index: 0 })
        );
        assert!(disk.data.iter().all(|byte| *byte == 0));
        assert_eq!(disk.flushes, 0);
    }

    #[test]
    fn rejects_small_devices_and_bad_blocks() {
        let specs = sample_specs();
        let mut tiny = MemDisk::new(64);
        assert_eq!(
            write_gpt(&mut tiny, guid(1), &specs),
            Err(GptWriteError::DeviceTooSmall)
        );
        let mut list = crate::gpt::PartitionList::new();
        let mut reader = BlockReader::new(tiny);
        let _ = parse(&mut reader, &mut list);
        assert!(list.is_empty());
        assert_eq!(
            validate_geometry_and_specs::<DiskError>(3000, 100, &[]),
            Err(GptWriteError::UnsupportedBlockSize { block_size: 3000 })
        );
        let mut many = [specs[0]; 129];
        for (index, item) in many.iter_mut().enumerate() {
            item.unique_guid = Guid::new([index as u8; 16]);
        }
        let mut disk = MemDisk::new(65536);
        assert_eq!(
            write_gpt(&mut disk, guid(1), &many),
            Err(GptWriteError::TooManyPartitions)
        );
    }

    #[test]
    fn transport_failure_is_reported_with_lba() {
        let mut disk = MemDisk::new(32768);
        disk.fail_write_at = Some(1);
        let specs = sample_specs();
        assert_eq!(
            write_gpt(&mut disk, guid(1), &specs),
            Err(GptWriteError::Device {
                lba: 1,
                error: DiskError::Range
            })
        );
    }

    #[test]
    fn supports_4096_byte_logical_blocks() {
        // Use the same byte storage through a block-size view for this test.
        let blocks = 2048u64;
        let geometry = Geometry::new(4096, blocks, 2, 8).unwrap();
        let mut disk = MemDisk::new(blocks * 8);
        disk.geometry = geometry;
        // The 512-byte disk covers the same bytes; wrap it.
        struct Disk4K<'a>(&'a mut MemDisk);
        impl BlockDevice for Disk4K<'_> {
            type Error = DiskError;
            fn geometry(&self) -> Geometry {
                self.0.geometry
            }
            fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
                let byte = lba as usize * 4096;
                buffer.copy_from_slice(&self.0.data[byte..byte + 4096]);
                Ok(())
            }
        }
        impl WritableBlockDevice for Disk4K<'_> {
            fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error> {
                let byte = lba as usize * 4096;
                self.0.data[byte..byte + 4096].copy_from_slice(buffer);
                Ok(())
            }
            fn flush(&mut self) -> Result<(), Self::Error> {
                Ok(())
            }
        }
        let specs = [
            GptPartitionSpec::new(guid(1), guid(2), 64, 511, name("ESP")).unwrap(),
            GptPartitionSpec::new(guid(3), guid(4), 512, 1023, name("Data")).unwrap(),
        ];
        write_gpt(&mut Disk4K(&mut disk), guid(9), &specs).unwrap();
        let mut reader = BlockReader::new(Disk4K(&mut disk));
        let mut list = crate::gpt::PartitionList::new();
        let info = parse(&mut reader, &mut list).unwrap();
        assert_eq!(info.partition_count, 2);
        assert_eq!(info.block_size, 4096);
        assert_eq!(list.get(0).unwrap().first_lba(), 64);
    }

    #[test]
    fn parser_uses_valid_backup_when_primary_header_is_corrupt() {
        let mut disk = MemDisk::new(32768);
        let specs = sample_specs();
        write_gpt(&mut disk, guid(5), &specs).unwrap();
        disk.data[BLOCK + 40] ^= 0xff; // corrupt primary first usable LBA field
        let mut reader = BlockReader::new(disk);
        let mut list = crate::gpt::PartitionList::new();
        let info = parse(&mut reader, &mut list).unwrap();
        assert_eq!(info.partition_count, 2);
        assert_eq!(
            info.copy_status,
            crate::gpt::CopyStatus::BackupOnly {
                primary: crate::gpt::CopyDefect::Invalid
            }
        );
        // Corrupting both headers must reject the table and leave the list empty.
        let mut disk = reader.into_inner();
        let last = disk.geometry.block_count() as usize * BLOCK;
        disk.data[last - BLOCK + 40] ^= 0xff;
        let mut reader = BlockReader::new(disk);
        let mut list = crate::gpt::PartitionList::new();
        assert!(parse(&mut reader, &mut list).is_err());
        assert!(list.is_empty());
    }
}
