//! Read-only GUID Partition Table validation.
//!
//! The parser reads through [`BlockReader`] only. It has no write path, does
//! not allocate, and does not assume that an entry array fits in one logical
//! block.
//!
//! Validation is transactional from the caller's point of view. [`parse`]
//! fills a caller-provided [`PartitionList`] and leaves that list empty on
//! every error, so no consumer can observe a partially enumerated table. A
//! [`PartitionEntry`] has private fields and is constructed only here, so a
//! value of that type is proof that the parser accepted the entry.
//!
//! The parser accepts a primary copy, a backup copy after its own reciprocal
//! checks, or both. A copy with a damaged header or entry-array CRC is not
//! trusted. If both copies are valid, their GUIDs, usable range, entry
//! metadata and entry-array CRCs must agree.

use crate::{BlockDevice, BlockReader, MAX_BLOCK_SIZE, ReadError};

/// GPT revision supported by this parser.
pub const GPT_REVISION: u32 = 0x0001_0000;

/// Size of the revision 1.0 GPT header.
pub const HEADER_SIZE: u32 = 92;

/// Smallest GPT partition-entry size.
pub const MIN_ENTRY_SIZE: u32 = 128;

/// Largest number of entries the parser will scan.
///
/// This is a work bound, not a disk-format limit. A standard GPT has 128
/// entries; the limit leaves room for larger arrays while preventing an
/// unbounded scan from disk-controlled data.
pub const MAX_ENTRY_COUNT: u32 = 4096;

/// Number of populated partitions a [`PartitionList`] can hold.
///
/// A standard GPT has 128 entries. A table with more populated partitions is
/// rejected rather than silently truncated.
pub const MAX_PARTITIONS: usize = 128;

/// A GUID stored in its raw on-disk byte order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Guid {
    bytes: [u8; 16],
}

impl Guid {
    /// The all-zero GUID.
    pub const ZERO: Self = Self { bytes: [0; 16] };

    /// Creates a GUID from raw bytes.
    pub const fn new(bytes: [u8; 16]) -> Self {
        Self { bytes }
    }

    /// Returns the raw bytes.
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.bytes
    }

    /// Returns true when every byte is zero.
    pub fn is_zero(&self) -> bool {
        self.bytes.iter().all(|byte| *byte == 0)
    }
}

/// A UTF-16LE GPT partition name.
///
/// The 36 code units are preserved exactly as read from disk. `to_utf8` stops
/// at the first NUL and is a bounded display conversion. The parser rejects an
/// unpaired surrogate or non-zero data after a NUL.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PartitionName {
    units: [u16; 36],
}

/// Reasons a partition name cannot be decoded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameError {
    /// A high surrogate has no matching low surrogate.
    UnpairedSurrogate,
    /// The name is not terminated by a zero code unit and the last unit is a
    /// high surrogate.
    TruncatedSurrogate,
    /// Non-zero data follows the first NUL.
    DataAfterTerminator,
    /// The caller-provided UTF-8 buffer is too small.
    BufferTooSmall,
}

impl NameError {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::UnpairedSurrogate => "the partition name has an unpaired UTF-16 surrogate",
            Self::TruncatedSurrogate => "the partition name ends in a high surrogate",
            Self::DataAfterTerminator => "the partition name has data after its terminator",
            Self::BufferTooSmall => "the partition name does not fit in the output buffer",
        }
    }
}

impl PartitionName {
    /// The empty name.
    const EMPTY: Self = Self { units: [0; 36] };

    /// Creates a name from 36 UTF-16 code units.
    pub fn from_units(units: [u16; 36]) -> Result<Self, NameError> {
        let name = Self { units };
        name.validate()?;
        Ok(name)
    }

    /// Returns the raw code units.
    pub const fn units(&self) -> &[u16; 36] {
        &self.units
    }

    /// Returns true when the name has no characters before a terminator or
    /// the whole field.
    pub fn is_empty(&self) -> bool {
        self.units[0] == 0
    }

    /// Converts the name to UTF-8 into a caller-provided buffer.
    ///
    /// The conversion stops at the first NUL. No allocation is performed.
    pub fn to_utf8(&self, output: &mut [u8]) -> Result<usize, NameError> {
        self.validate()?;

        let mut length = 0usize;
        let mut index = 0usize;

        while index < self.units.len() {
            let unit = self.units[index];

            if unit == 0 {
                break;
            }

            let (scalar, consumed) = if (0xd800..=0xdbff).contains(&unit) {
                if index + 1 >= self.units.len() {
                    return Err(NameError::TruncatedSurrogate);
                }

                let low = self.units[index + 1];

                if !(0xdc00..=0xdfff).contains(&low) {
                    return Err(NameError::UnpairedSurrogate);
                }

                (
                    0x1_0000 + ((u32::from(unit) - 0xd800) << 10) + (u32::from(low) - 0xdc00),
                    2,
                )
            } else if (0xdc00..=0xdfff).contains(&unit) {
                return Err(NameError::UnpairedSurrogate);
            } else {
                (u32::from(unit), 1)
            };

            let character = core::char::from_u32(scalar).ok_or(NameError::UnpairedSurrogate)?;
            let mut encoded = [0u8; 4];
            let encoded = character.encode_utf8(&mut encoded);
            let end = length
                .checked_add(encoded.len())
                .ok_or(NameError::BufferTooSmall)?;

            if end > output.len() {
                return Err(NameError::BufferTooSmall);
            }

            output[length..end].copy_from_slice(encoded.as_bytes());
            length = end;
            index += consumed;
        }

        Ok(length)
    }

    fn validate(&self) -> Result<(), NameError> {
        let mut index = 0usize;

        while index < self.units.len() && self.units[index] != 0 {
            let unit = self.units[index];

            if (0xd800..=0xdbff).contains(&unit) {
                if index + 1 >= self.units.len() || self.units[index + 1] == 0 {
                    return Err(NameError::TruncatedSurrogate);
                }

                if !(0xdc00..=0xdfff).contains(&self.units[index + 1]) {
                    return Err(NameError::UnpairedSurrogate);
                }

                index += 2;
            } else if (0xdc00..=0xdfff).contains(&unit) {
                return Err(NameError::UnpairedSurrogate);
            } else {
                index += 1;
            }
        }

        for unit in &self.units[index..] {
            if *unit != 0 {
                return Err(NameError::DataAfterTerminator);
            }
        }

        Ok(())
    }
}

/// One populated GPT partition entry that the parser accepted.
///
/// The fields are private and the type is constructed only inside this module,
/// so every value of this type comes from [`parse`]. A caller can copy and
/// retain an entry, read it through the getters, and pass it to
/// [`crate::partition::PartitionView::new`]. A caller cannot build one by hand,
/// so an arbitrary block range cannot be passed off as a validated partition.
///
/// ```compile_fail
/// use nova_storage::gpt::{Guid, PartitionEntry};
///
/// // A struct literal must not compile: the fields are private.
/// let name = core::todo!();
/// let entry = PartitionEntry {
///     index: 0,
///     type_guid: Guid::ZERO,
///     unique_guid: Guid::ZERO,
///     first_lba: 0,
///     last_lba: 0,
///     attributes: 0,
///     name,
/// };
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PartitionEntry {
    index: u32,
    type_guid: Guid,
    unique_guid: Guid,
    first_lba: u64,
    last_lba: u64,
    attributes: u64,
    name: PartitionName,
}

impl PartitionEntry {
    /// The placeholder used to initialise the fixed list storage.
    const EMPTY: Self = Self {
        index: 0,
        type_guid: Guid::ZERO,
        unique_guid: Guid::ZERO,
        first_lba: 0,
        last_lba: 0,
        attributes: 0,
        name: PartitionName::EMPTY,
    };

    const fn new(
        index: u32,
        type_guid: Guid,
        unique_guid: Guid,
        first_lba: u64,
        last_lba: u64,
        attributes: u64,
        name: PartitionName,
    ) -> Self {
        Self {
            index,
            type_guid,
            unique_guid,
            first_lba,
            last_lba,
            attributes,
            name,
        }
    }

    /// Returns the zero-based entry-array index.
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// Returns the partition type GUID.
    pub const fn type_guid(&self) -> Guid {
        self.type_guid
    }

    /// Returns the unique partition GUID.
    pub const fn unique_guid(&self) -> Guid {
        self.unique_guid
    }

    /// Returns the first inclusive logical block.
    pub const fn first_lba(&self) -> u64 {
        self.first_lba
    }

    /// Returns the last inclusive logical block.
    pub const fn last_lba(&self) -> u64 {
        self.last_lba
    }

    /// Returns the inclusive block count.
    ///
    /// The parser guarantees `first_lba <= last_lba`, so the exact value is
    /// `last_lba - first_lba + 1`. Saturation keeps the function total without
    /// unchecked arithmetic.
    pub const fn block_count(&self) -> u64 {
        self.last_lba
            .saturating_sub(self.first_lba)
            .saturating_add(1)
    }

    /// Returns the raw GPT attribute bits.
    pub const fn attributes(&self) -> u64 {
        self.attributes
    }

    /// Returns the validated name.
    pub const fn name(&self) -> &PartitionName {
        &self.name
    }
}

/// Bounded, caller-owned storage for one validated partition set.
///
/// [`parse`] fills the list only when the whole selected entry array passes
/// validation. On every error the list is left empty, so an empty list always
/// means "no validated partitions" and a non-empty list always means "this
/// exact set passed validation".
///
/// The list holds at most [`MAX_PARTITIONS`] entries. It allocates nothing and
/// is suitable for a kernel static.
pub struct PartitionList {
    entries: [PartitionEntry; MAX_PARTITIONS],
    len: usize,
}

impl PartitionList {
    /// Creates an empty list.
    pub const fn new() -> Self {
        Self {
            entries: [PartitionEntry::EMPTY; MAX_PARTITIONS],
            len: 0,
        }
    }

    /// Returns the maximum number of entries.
    pub const fn capacity(&self) -> usize {
        MAX_PARTITIONS
    }

    /// Returns the number of validated entries.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Returns true when no entry passed validation.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Returns one entry by list position, not by GPT entry index.
    pub fn get(&self, position: usize) -> Option<&PartitionEntry> {
        self.entries.get(..self.len)?.get(position)
    }

    /// Iterates over the validated entries in GPT entry order.
    pub fn iter(&self) -> core::slice::Iter<'_, PartitionEntry> {
        self.entries[..self.len].iter()
    }

    /// Removes every entry.
    ///
    /// The stale bytes stay in the array but are unreachable through `get`,
    /// `iter` or `len`.
    pub fn clear(&mut self) {
        self.len = 0;
    }

    fn push(&mut self, entry: PartitionEntry) {
        if self.len < MAX_PARTITIONS {
            self.entries[self.len] = entry;
            self.len += 1;
        }
    }
}

impl Default for PartitionList {
    fn default() -> Self {
        Self::new()
    }
}

/// Builds an entry for host tests only.
///
/// This helper exists so unit tests can exercise the view's defence-in-depth
/// checks, which no parser-produced entry can reach. It is compiled only for
/// `cargo test` and is not part of the public API.
#[cfg(test)]
pub(crate) fn test_entry(index: u32, first_lba: u64, last_lba: u64) -> PartitionEntry {
    PartitionEntry::new(
        index,
        Guid::new([0x22; 16]),
        Guid::new([0x33; 16]),
        first_lba,
        last_lba,
        0,
        PartitionName::EMPTY,
    )
}

/// Why a GPT copy that is not used was rejected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CopyDefect {
    /// The copy failed structural validation.
    Invalid,
    /// The copy could not be read.
    Unreadable,
}

impl CopyDefect {
    /// Returns a short diagnostic.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Unreadable => "unreadable",
        }
    }
}

/// Which copy or copies passed validation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CopyStatus {
    /// Primary and backup headers and entry arrays are valid and agree.
    BothValid,
    /// Only the primary copy is valid. The defect of the backup is recorded.
    PrimaryOnly { backup: CopyDefect },
    /// Only the backup copy is valid. The defect of the primary is recorded.
    BackupOnly { primary: CopyDefect },
}

/// Validated GPT metadata.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GptInfo {
    /// Logical-block size used for all LBAs.
    pub block_size: u32,
    /// Number of logical blocks on the device.
    pub block_count: u64,
    /// Disk GUID from the selected header.
    pub disk_guid: Guid,
    /// First usable LBA, inclusive.
    pub first_usable_lba: u64,
    /// Last usable LBA, inclusive.
    pub last_usable_lba: u64,
    /// Number of validated partitions in the caller's list.
    pub partition_count: u32,
    /// Strength of the validated GPT copies.
    pub copy_status: CopyStatus,
}

/// Reasons GPT validation fails.
///
/// A read failure keeps the transport error unchanged. Malformed disk data
/// produces a specific validation error and never a panic.
///
/// When both copies fail with a read error, both failures are kept in
/// [`GptError::BothCopiesFailed`]. When one copy fails a read and the other
/// fails validation, the read failure is returned because it is the stronger
/// symptom. Two structural failures produce [`GptError::NoValidCopy`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GptError<E> {
    /// A block read failed. The failing LBA and the transport error are kept.
    Read(ReadError<E>),
    /// Both copies failed to read. Both failures are kept, with their LBAs.
    BothCopiesFailed {
        primary: ReadError<E>,
        backup: ReadError<E>,
    },
    /// The entry array returned different bytes while it was being collected.
    ///
    /// The array CRC is recalculated over exactly the bytes used to build the
    /// partition list. This error means those bytes no longer match the CRC in
    /// the selected header, so no partition is published.
    EntryArrayChanged,
    /// The device is too small for a GPT header and entry array.
    DeviceTooSmall,
    /// The MBR boot signature is not 0x55AA.
    MbrSignature,
    /// No protective 0xEE partition exists.
    MbrProtectivePartitionMissing,
    /// More than one non-empty MBR partition entry exists.
    MbrHybridUnsupported,
    /// The protective partition starts somewhere other than LBA 1.
    MbrProtectiveStart { start: u32 },
    /// The protective partition size is not the required disk size.
    MbrProtectiveSize { size: u32 },
    /// The GPT header signature is not `EFI PART`.
    HeaderSignature,
    /// The GPT revision is not supported.
    HeaderRevision { revision: u32 },
    /// The header size is not the supported 92 bytes.
    HeaderSize { size: u32 },
    /// The reserved header field is not zero.
    HeaderReserved,
    /// The header CRC32 does not match.
    HeaderCrc,
    /// The header current LBA is not the copy location.
    HeaderCurrentLba { expected: u64, found: u64 },
    /// The header reciprocal LBA is not the other copy location.
    HeaderBackupLba { expected: u64, found: u64 },
    /// The usable-LBA range is empty, inverted or outside the disk.
    HeaderUsableRange,
    /// The disk GUID is zero.
    HeaderDiskGuidZero,
    /// The partition-entry array starts at an invalid LBA.
    HeaderEntryLba,
    /// The partition-entry count is zero.
    HeaderEntryCountZero,
    /// The partition-entry count exceeds the parser work bound.
    HeaderEntryCountTooLarge { count: u32 },
    /// The partition-entry size is too small or not a multiple of 128.
    HeaderEntrySize { size: u32 },
    /// The entry array extends beyond the device.
    HeaderEntryArrayOutOfRange,
    /// The primary or backup entry array is in the wrong placement region.
    HeaderEntryArrayPlacement,
    /// The partition-entry-array CRC32 does not match.
    HeaderEntryArrayCrc,
    /// An unused entry has non-zero data.
    UnusedEntryNotZero { index: u32 },
    /// A populated entry has a zero unique GUID.
    PartitionGuidZero { index: u32 },
    /// A populated entry has an invalid inclusive range.
    PartitionRange { index: u32 },
    /// A populated entry lies outside the usable range.
    PartitionOutsideUsable { index: u32 },
    /// A partition name is not valid UTF-16LE.
    InvalidPartitionName { index: u32 },
    /// Two populated entries overlap.
    PartitionOverlap { first: u32, second: u32 },
    /// Two populated entries share a unique GUID.
    DuplicatePartitionGuid { first: u32, second: u32 },
    /// More populated entries exist than the bounded list can hold.
    TooManyPopulatedPartitions,
    /// Both copies are valid but disagree.
    CopiesDisagree,
    /// Neither copy is valid and neither failure was a transport error.
    NoValidCopy,
}

impl<E> GptError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::Read(_) => "a block read failed",
            Self::BothCopiesFailed { .. } => "both GPT copies failed to read",
            Self::EntryArrayChanged => "the GPT entry array changed during validation",
            Self::DeviceTooSmall => "the device is too small for GPT",
            Self::MbrSignature => "the MBR boot signature is invalid",
            Self::MbrProtectivePartitionMissing => "the protective MBR partition is missing",
            Self::MbrHybridUnsupported => "hybrid MBR layouts are not supported",
            Self::MbrProtectiveStart { .. } => "the protective partition does not start at LBA 1",
            Self::MbrProtectiveSize { .. } => "the protective partition size is invalid",
            Self::HeaderSignature => "the GPT header signature is invalid",
            Self::HeaderRevision { .. } => "the GPT revision is not supported",
            Self::HeaderSize { .. } => "the GPT header size is not supported",
            Self::HeaderReserved => "the GPT header reserved field is not zero",
            Self::HeaderCrc => "the GPT header CRC is invalid",
            Self::HeaderCurrentLba { .. } => "the GPT header current LBA is invalid",
            Self::HeaderBackupLba { .. } => "the GPT header backup LBA is invalid",
            Self::HeaderUsableRange => "the GPT usable LBA range is invalid",
            Self::HeaderDiskGuidZero => "the GPT disk GUID is zero",
            Self::HeaderEntryLba => "the GPT entry-array LBA is invalid",
            Self::HeaderEntryCountZero => "the GPT entry count is zero",
            Self::HeaderEntryCountTooLarge { .. } => "the GPT entry count is too large",
            Self::HeaderEntrySize { .. } => "the GPT entry size is invalid",
            Self::HeaderEntryArrayOutOfRange => "the GPT entry array is outside the device",
            Self::HeaderEntryArrayPlacement => "the GPT entry array is in the wrong region",
            Self::HeaderEntryArrayCrc => "the GPT entry-array CRC is invalid",
            Self::UnusedEntryNotZero { .. } => "an unused partition entry is not zero",
            Self::PartitionGuidZero { .. } => "a partition unique GUID is zero",
            Self::PartitionRange { .. } => "a partition range is invalid",
            Self::PartitionOutsideUsable { .. } => "a partition is outside the usable range",
            Self::InvalidPartitionName { .. } => "a partition name is not valid UTF-16LE",
            Self::PartitionOverlap { .. } => "partition ranges overlap",
            Self::DuplicatePartitionGuid { .. } => "partition unique GUIDs are duplicated",
            Self::TooManyPopulatedPartitions => "too many populated partitions",
            Self::CopiesDisagree => "the primary and backup GPT copies disagree",
            Self::NoValidCopy => "neither GPT copy is valid",
        }
    }
}

impl<E> From<ReadError<E>> for GptError<E> {
    fn from(error: ReadError<E>) -> Self {
        Self::Read(error)
    }
}

#[derive(Clone, Copy)]
enum HeaderRole {
    Primary,
    Backup,
}

#[derive(Clone, Copy, Debug)]
struct Header {
    first_usable_lba: u64,
    last_usable_lba: u64,
    disk_guid: Guid,
    entry_lba: u64,
    entry_count: u32,
    entry_size: u32,
    entry_bytes: u64,
    entry_blocks: u64,
    entry_array_crc: u32,
}

#[derive(Clone, Copy)]
struct ValidCopy {
    header: Header,
    array_crc: u32,
}

#[repr(align(8))]
struct BlockBuffer([u8; MAX_BLOCK_SIZE]);

/// Validates a GPT and fills a caller-provided bounded partition list.
///
/// The list is cleared first and stays empty on every error. It receives every
/// populated entry, in entry order, only after the complete selected entry
/// array has passed its CRC and structural checks. There is no callback: the
/// parser never hands out a value that belongs to a partly validated table, so
/// a consumer cannot mistake a partial scan for a validated one.
///
/// The parser streams the entry array. The array CRC is verified per copy
/// before the copies are compared, and then recalculated while the entries are
/// decoded. That second calculation uses exactly the bytes that build the
/// list, so a device that returns different bytes during the scan produces
/// [`GptError::EntryArrayChanged`] instead of publishing an unchecked entry.
///
/// A damaged primary copy is not accepted unless the backup copy is
/// independently valid. If both copies are valid but disagree, parsing fails
/// with an empty list rather than choosing one silently.
///
/// When neither copy can be validated, a transport error is reported instead
/// of [`GptError::NoValidCopy`]. A device fault is therefore never hidden
/// behind an ordinary malformed-table result.
#[inline(never)]
pub fn parse<D: BlockDevice>(
    reader: &mut BlockReader<D>,
    partitions: &mut PartitionList,
) -> Result<GptInfo, GptError<D::Error>> {
    partitions.clear();

    let geometry = reader.geometry();
    let block_size = geometry.block_size();
    let block_count = geometry.block_count();

    if block_count < 3 {
        return Err(GptError::DeviceTooSmall);
    }

    validate_mbr(reader, block_count)?;

    let last_lba = block_count - 1;
    let primary = read_valid_copy(reader, 1, last_lba, HeaderRole::Primary);
    let backup = read_valid_copy(reader, last_lba, 1, HeaderRole::Backup);

    let (header, copy_status) = match (primary, backup) {
        (Ok(primary), Ok(backup)) => {
            if primary.header.disk_guid != backup.header.disk_guid
                || primary.header.first_usable_lba != backup.header.first_usable_lba
                || primary.header.last_usable_lba != backup.header.last_usable_lba
                || primary.header.entry_count != backup.header.entry_count
                || primary.header.entry_size != backup.header.entry_size
                || primary.header.entry_array_crc != backup.header.entry_array_crc
                || primary.array_crc != backup.array_crc
            {
                return Err(GptError::CopiesDisagree);
            }

            (primary.header, CopyStatus::BothValid)
        }
        // A copy that cannot be read is not trusted. The surviving copy is
        // accepted and its status records why the other copy was not used.
        (Ok(primary), Err(error)) => (
            primary.header,
            CopyStatus::PrimaryOnly {
                backup: defect_of(&error),
            },
        ),
        (Err(error), Ok(backup)) => (
            backup.header,
            CopyStatus::BackupOnly {
                primary: defect_of(&error),
            },
        ),
        (Err(primary), Err(backup)) => return Err(combine_failures(primary, backup)),
    };

    let array_crc = match collect_entries(reader, &header, partitions) {
        Ok(array_crc) => array_crc,
        Err(error) => {
            partitions.clear();
            return Err(error);
        }
    };

    if array_crc != header.entry_array_crc {
        partitions.clear();
        return Err(GptError::EntryArrayChanged);
    }

    Ok(GptInfo {
        block_size: block_size as u32,
        block_count,
        disk_guid: header.disk_guid,
        first_usable_lba: header.first_usable_lba,
        last_usable_lba: header.last_usable_lba,
        partition_count: partitions.len() as u32,
        copy_status,
    })
}

fn defect_of<E>(error: &GptError<E>) -> CopyDefect {
    match error {
        GptError::Read(_) | GptError::BothCopiesFailed { .. } => CopyDefect::Unreadable,
        _ => CopyDefect::Invalid,
    }
}

#[inline(never)]
fn read_valid_copy<D: BlockDevice>(
    reader: &mut BlockReader<D>,
    expected_current: u64,
    expected_backup: u64,
    role: HeaderRole,
) -> Result<ValidCopy, GptError<D::Error>> {
    let header = parse_header(reader, expected_current, expected_backup, role)?;
    let array_crc = entry_array_crc(reader, &header)?;

    if array_crc != header.entry_array_crc {
        return Err(GptError::HeaderEntryArrayCrc);
    }

    Ok(ValidCopy { header, array_crc })
}

#[inline(never)]
fn validate_mbr<D: BlockDevice>(
    reader: &mut BlockReader<D>,
    block_count: u64,
) -> Result<(), GptError<D::Error>> {
    let block_size = reader.geometry().block_size();
    let mut buffer = BlockBuffer([0; MAX_BLOCK_SIZE]);
    read_block(reader, 0, &mut buffer.0[..block_size])?;

    let mbr = &buffer.0[..512];

    if mbr[510] != 0x55 || mbr[511] != 0xaa {
        return Err(GptError::MbrSignature);
    }

    let mut protective = None;

    for index in 0..4 {
        let start = 446 + index * 16;
        let entry = &mbr[start..start + 16];

        if entry.iter().all(|byte| *byte == 0) {
            continue;
        }

        if entry[4] != 0xee || protective.is_some() {
            return Err(GptError::MbrHybridUnsupported);
        }

        protective = Some((
            u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]),
            u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]),
        ));
    }

    let Some((start, size)) = protective else {
        return Err(GptError::MbrProtectivePartitionMissing);
    };

    if start != 1 {
        return Err(GptError::MbrProtectiveStart { start });
    }

    let expected = (block_count - 1).min(u64::from(u32::MAX)) as u32;

    if size != expected {
        return Err(GptError::MbrProtectiveSize { size });
    }

    Ok(())
}

#[inline(never)]
fn parse_header<D: BlockDevice>(
    reader: &mut BlockReader<D>,
    expected_current: u64,
    expected_backup: u64,
    role: HeaderRole,
) -> Result<Header, GptError<D::Error>> {
    let block_size = reader.geometry().block_size();
    let block_count = reader.geometry().block_count();
    let mut buffer = BlockBuffer([0; MAX_BLOCK_SIZE]);
    read_block(reader, expected_current, &mut buffer.0[..block_size])?;

    let data = &buffer.0[..block_size];

    if &data[0..8] != b"EFI PART" {
        return Err(GptError::HeaderSignature);
    }

    let revision = read_u32(data, 8);
    if revision != GPT_REVISION {
        return Err(GptError::HeaderRevision { revision });
    }

    let header_size = read_u32(data, 12);
    if header_size != HEADER_SIZE {
        return Err(GptError::HeaderSize { size: header_size });
    }

    let header_crc = read_u32(data, 16);
    let reserved = read_u32(data, 20);
    if reserved != 0 {
        return Err(GptError::HeaderReserved);
    }

    let mut header_bytes = [0u8; HEADER_SIZE as usize];
    header_bytes.copy_from_slice(&data[..HEADER_SIZE as usize]);
    header_bytes[16..20].fill(0);

    if crc32(&header_bytes) != header_crc {
        return Err(GptError::HeaderCrc);
    }

    let current_lba = read_u64(data, 24);
    if current_lba != expected_current {
        return Err(GptError::HeaderCurrentLba {
            expected: expected_current,
            found: current_lba,
        });
    }

    let backup_lba = read_u64(data, 32);
    if backup_lba != expected_backup {
        return Err(GptError::HeaderBackupLba {
            expected: expected_backup,
            found: backup_lba,
        });
    }

    let first_usable_lba = read_u64(data, 40);
    let last_usable_lba = read_u64(data, 48);

    if first_usable_lba < 2
        || first_usable_lba > last_usable_lba
        || last_usable_lba >= block_count - 1
    {
        return Err(GptError::HeaderUsableRange);
    }

    let disk_guid = Guid::new(copy_guid(data, 56));
    if disk_guid.is_zero() {
        return Err(GptError::HeaderDiskGuidZero);
    }

    let entry_lba = read_u64(data, 72);
    let entry_count = read_u32(data, 80);
    let entry_size = read_u32(data, 84);
    let entry_array_crc = read_u32(data, 88);

    if entry_count == 0 {
        return Err(GptError::HeaderEntryCountZero);
    }

    if entry_count > MAX_ENTRY_COUNT {
        return Err(GptError::HeaderEntryCountTooLarge { count: entry_count });
    }

    if entry_size < MIN_ENTRY_SIZE || !entry_size.is_multiple_of(MIN_ENTRY_SIZE) {
        return Err(GptError::HeaderEntrySize { size: entry_size });
    }

    let entry_bytes = u64::from(entry_count)
        .checked_mul(u64::from(entry_size))
        .ok_or(GptError::HeaderEntryArrayOutOfRange)?;
    let entry_blocks = entry_bytes
        .checked_add(block_size as u64 - 1)
        .ok_or(GptError::HeaderEntryArrayOutOfRange)?
        / block_size as u64;
    let entry_end = entry_lba
        .checked_add(entry_blocks)
        .ok_or(GptError::HeaderEntryArrayOutOfRange)?;

    if entry_lba < 2 || entry_end > block_count {
        return Err(GptError::HeaderEntryArrayOutOfRange);
    }

    let placement_ok = match role {
        HeaderRole::Primary => entry_end <= first_usable_lba,
        HeaderRole::Backup => {
            entry_lba >= last_usable_lba.saturating_add(1) && entry_end <= expected_current
        }
    };

    if !placement_ok {
        return Err(GptError::HeaderEntryArrayPlacement);
    }

    Ok(Header {
        first_usable_lba,
        last_usable_lba,
        disk_guid,
        entry_lba,
        entry_count,
        entry_size,
        entry_bytes,
        entry_blocks,
        entry_array_crc,
    })
}

/// Chooses the more useful error when both GPT copies fail.
///
/// Two read failures are both kept, because the caller needs every failing LBA
/// and both transport errors. One read failure with one structural failure
/// reports the read failure, so a device fault is never reported as a malformed
/// table. Two structural failures report [`GptError::NoValidCopy`].
fn combine_failures<E>(primary: GptError<E>, backup: GptError<E>) -> GptError<E> {
    match (primary, backup) {
        (GptError::Read(primary), GptError::Read(backup)) => {
            GptError::BothCopiesFailed { primary, backup }
        }
        (GptError::Read(error), _) | (_, GptError::Read(error)) => GptError::Read(error),
        _ => GptError::NoValidCopy,
    }
}

/// Streams one copy's entry array through a single cached block.
///
/// The array may span many blocks and an entry may cross a block boundary. One
/// 4 KiB block buffer and the cached LBA keep memory bounded.
struct ArrayCache {
    block: BlockBuffer,
    lba: Option<u64>,
}

impl ArrayCache {
    const fn new() -> Self {
        Self {
            block: BlockBuffer([0; MAX_BLOCK_SIZE]),
            lba: None,
        }
    }

    /// Copies `offset .. offset + output.len()` of the declared array.
    #[inline(never)]
    fn read<D: BlockDevice>(
        &mut self,
        reader: &mut BlockReader<D>,
        header: &Header,
        offset: u64,
        output: &mut [u8],
    ) -> Result<(), GptError<D::Error>> {
        let block_size = reader.geometry().block_size();

        let end = offset
            .checked_add(output.len() as u64)
            .ok_or(GptError::HeaderEntryArrayOutOfRange)?;

        if end > header.entry_bytes {
            return Err(GptError::HeaderEntryArrayOutOfRange);
        }

        let mut copied = 0usize;

        while copied < output.len() {
            let relative = offset
                .checked_add(copied as u64)
                .ok_or(GptError::HeaderEntryArrayOutOfRange)?;
            let lba = header
                .entry_lba
                .checked_add(relative / block_size as u64)
                .ok_or(GptError::HeaderEntryArrayOutOfRange)?;
            let within = (relative % block_size as u64) as usize;
            let take = (block_size - within).min(output.len() - copied);

            if self.lba != Some(lba) {
                read_block(reader, lba, &mut self.block.0[..block_size])?;
                self.lba = Some(lba);
            }

            output[copied..copied + take].copy_from_slice(&self.block.0[within..within + take]);
            copied += take;
        }

        Ok(())
    }
}

/// Decodes, validates and stores every populated entry in the selected array.
///
/// Returns the CRC32 of exactly the bytes used for the entries, so the caller
/// can compare it with the header value. On error the caller clears the list.
#[inline(never)]
fn collect_entries<D: BlockDevice>(
    reader: &mut BlockReader<D>,
    header: &Header,
    partitions: &mut PartitionList,
) -> Result<u32, GptError<D::Error>> {
    let mut cache = ArrayCache::new();
    let mut crc = Crc32::new();
    let mut chunk = [0u8; MIN_ENTRY_SIZE as usize];
    let chunks = u64::from(header.entry_size) / u64::from(MIN_ENTRY_SIZE);

    for index in 0..header.entry_count {
        let base = u64::from(index)
            .checked_mul(u64::from(header.entry_size))
            .ok_or(GptError::HeaderEntryArrayOutOfRange)?;

        cache.read(reader, header, base, &mut chunk)?;
        crc.update(&chunk);

        let entry = match parse_entry(header, index, &chunk) {
            Ok(entry) => entry,
            Err(defect) => return Err(defect.into_error(index)),
        };

        // Bytes beyond the 128-byte model are extension bytes. They are
        // covered by the array CRC but never interpreted. An unused entry must
        // be zero for its whole declared size.
        for extra in 1..chunks {
            let offset = extra
                .checked_mul(u64::from(MIN_ENTRY_SIZE))
                .and_then(|value| value.checked_add(base))
                .ok_or(GptError::HeaderEntryArrayOutOfRange)?;
            cache.read(reader, header, offset, &mut chunk)?;
            crc.update(&chunk);

            if entry.is_none() && chunk.iter().any(|byte| *byte != 0) {
                return Err(GptError::UnusedEntryNotZero { index });
            }
        }

        let Some(entry) = entry else {
            continue;
        };

        for prior in partitions.iter() {
            if prior.unique_guid() == entry.unique_guid() {
                return Err(GptError::DuplicatePartitionGuid {
                    first: prior.index(),
                    second: index,
                });
            }

            if entry.first_lba() <= prior.last_lba() && prior.first_lba() <= entry.last_lba() {
                return Err(GptError::PartitionOverlap {
                    first: prior.index(),
                    second: index,
                });
            }
        }

        if partitions.len() >= MAX_PARTITIONS {
            return Err(GptError::TooManyPopulatedPartitions);
        }

        partitions.push(entry);
    }

    Ok(crc.finish())
}

/// Why one entry is rejected.
///
/// The defect is turned into a [`GptError`] with the entry index at the call
/// site, which keeps the decoder free of the transport error parameter.
#[derive(Clone, Copy)]
enum EntryDefect {
    UnusedNotZero,
    GuidZero,
    Range,
    OutsideUsable,
    Name,
}

impl EntryDefect {
    const fn into_error<E>(self, index: u32) -> GptError<E> {
        match self {
            Self::UnusedNotZero => GptError::UnusedEntryNotZero { index },
            Self::GuidZero => GptError::PartitionGuidZero { index },
            Self::Range => GptError::PartitionRange { index },
            Self::OutsideUsable => GptError::PartitionOutsideUsable { index },
            Self::Name => GptError::InvalidPartitionName { index },
        }
    }
}

#[inline(never)]
fn parse_entry(
    header: &Header,
    index: u32,
    raw: &[u8; MIN_ENTRY_SIZE as usize],
) -> Result<Option<PartitionEntry>, EntryDefect> {
    let type_guid = Guid::new(copy_guid(raw, 0));

    if type_guid.is_zero() {
        if raw.iter().any(|byte| *byte != 0) {
            return Err(EntryDefect::UnusedNotZero);
        }

        return Ok(None);
    }

    let unique_guid = Guid::new(copy_guid(raw, 16));

    if unique_guid.is_zero() {
        return Err(EntryDefect::GuidZero);
    }

    let first_lba = read_u64(raw, 32);
    let last_lba = read_u64(raw, 40);

    if first_lba > last_lba {
        return Err(EntryDefect::Range);
    }

    if first_lba < header.first_usable_lba || last_lba > header.last_usable_lba {
        return Err(EntryDefect::OutsideUsable);
    }

    let attributes = read_u64(raw, 48);
    let name = parse_name(&raw[56..128]).map_err(|_| EntryDefect::Name)?;

    Ok(Some(PartitionEntry::new(
        index,
        type_guid,
        unique_guid,
        first_lba,
        last_lba,
        attributes,
        name,
    )))
}

fn parse_name(bytes: &[u8]) -> Result<PartitionName, NameError> {
    let mut units = [0u16; 36];

    for (index, unit) in units.iter_mut().enumerate() {
        let offset = index * 2;
        *unit = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
    }

    PartitionName::from_units(units)
}

#[inline(never)]
fn entry_array_crc<D: BlockDevice>(
    reader: &mut BlockReader<D>,
    header: &Header,
) -> Result<u32, GptError<D::Error>> {
    let block_size = reader.geometry().block_size();
    let mut buffer = BlockBuffer([0; MAX_BLOCK_SIZE]);
    let mut crc = Crc32::new();
    let mut offset = 0u64;

    for block_index in 0..header.entry_blocks {
        let lba = header
            .entry_lba
            .checked_add(block_index)
            .ok_or(GptError::HeaderEntryArrayOutOfRange)?;
        read_block(reader, lba, &mut buffer.0[..block_size])?;

        let remaining = header
            .entry_bytes
            .checked_sub(offset)
            .ok_or(GptError::HeaderEntryArrayOutOfRange)?;
        let take = remaining.min(block_size as u64) as usize;
        crc.update(&buffer.0[..take]);
        offset = offset
            .checked_add(take as u64)
            .ok_or(GptError::HeaderEntryArrayOutOfRange)?;
    }

    Ok(crc.finish())
}

#[inline(never)]
fn read_block<D: BlockDevice>(
    reader: &mut BlockReader<D>,
    lba: u64,
    buffer: &mut [u8],
) -> Result<(), GptError<D::Error>> {
    reader.read_blocks(lba, buffer).map_err(GptError::Read)
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

fn copy_guid(bytes: &[u8], offset: usize) -> [u8; 16] {
    let mut guid = [0u8; 16];
    guid.copy_from_slice(&bytes[offset..offset + 16]);
    guid
}

/// IEEE CRC32 used by GPT.
#[derive(Clone, Copy)]
pub struct Crc32 {
    value: u32,
}

impl Default for Crc32 {
    fn default() -> Self {
        Self::new()
    }
}

impl Crc32 {
    /// Starts a new CRC32 calculation.
    pub const fn new() -> Self {
        Self { value: 0xffff_ffff }
    }

    /// Adds bytes to the calculation.
    pub fn update(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.value ^= u32::from(*byte);

            for _ in 0..8 {
                self.value = if self.value & 1 != 0 {
                    (self.value >> 1) ^ 0xedb8_8320
                } else {
                    self.value >> 1
                };
            }
        }
    }

    /// Returns the final CRC32 value.
    pub const fn finish(self) -> u32 {
        self.value ^ 0xffff_ffff
    }
}

/// Computes the IEEE CRC32 of a byte slice.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = Crc32::new();
    crc.update(bytes);
    crc.finish()
}

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Geometry;
    use crate::partition::PartitionView;
    use std::string::String;
    use std::vec;
    use std::vec::Vec;

    const SECTORS: u64 = 2048;
    const BLOCK: usize = 512;
    const ENTRY_COUNT: u32 = 128;
    const ENTRY_SIZE: u32 = 128;
    const ENTRY_BYTES: usize = (ENTRY_COUNT * ENTRY_SIZE) as usize;
    const ENTRIES_LBA: u64 = 2;
    const BACKUP_ENTRIES_LBA: u64 = 2015;
    const FIRST_USABLE: u64 = 34;
    const LAST_USABLE: u64 = 2014;
    const DISK_GUID: [u8; 16] = [0x42; 16];
    const TYPE_A: [u8; 16] = [
        0xaf, 0x3d, 0xc6, 0x0f, 0x83, 0x84, 0x72, 0x47, 0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47, 0x7d,
        0xe4,
    ];
    const TYPE_B: [u8; 16] = [
        0xa2, 0xa0, 0xd0, 0xeb, 0xe5, 0xb9, 0x33, 0x44, 0x87, 0xc0, 0x68, 0xb6, 0xb7, 0x26, 0x99,
        0xc7,
    ];
    const UNIQUE_A: [u8; 16] = [0x11; 16];
    const UNIQUE_B: [u8; 16] = [0x22; 16];

    /// Large fixture used for entry sizes above the 128-byte minimum.
    const LARGE_SECTORS: u64 = 4096;
    const LARGE_ARRAY_LBA: u64 = 2;

    #[derive(Clone, Copy)]
    struct Mutation {
        lba: u64,
        /// Number of reads that still see the original bytes.
        after: u32,
        offset: usize,
        value: u8,
        applied: bool,
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TestError {
        Transport,
    }

    struct MemoryDevice {
        geometry: Geometry,
        data: Vec<u8>,
        /// (LBA, number of reads that succeed before the fault starts).
        faults: Vec<(u64, u32)>,
        reads: Vec<u32>,
        mutation: Option<Mutation>,
    }

    impl MemoryDevice {
        fn new(geometry: Geometry, data: Vec<u8>) -> Self {
            let reads = vec![0u32; geometry.block_count() as usize];

            Self {
                geometry,
                data,
                faults: Vec::new(),
                reads,
                mutation: None,
            }
        }

        fn with_fault(mut self, lba: u64, skip: u32) -> Self {
            self.faults.push((lba, skip));
            self
        }

        fn with_mutation(mut self, lba: u64, after: u32, offset: usize, value: u8) -> Self {
            self.mutation = Some(Mutation {
                lba,
                after,
                offset,
                value,
                applied: false,
            });
            self
        }

        fn read_count(&self, lba: u64) -> u32 {
            self.reads.get(lba as usize).copied().unwrap_or(0)
        }
    }

    impl BlockDevice for MemoryDevice {
        type Error = TestError;

        fn geometry(&self) -> Geometry {
            self.geometry
        }

        fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
            if buffer.len() != self.geometry.block_size() {
                return Err(TestError::Transport);
            }

            let block_size = self.geometry.block_size();
            let start = usize::try_from(lba)
                .ok()
                .and_then(|value| value.checked_mul(block_size))
                .ok_or(TestError::Transport)?;
            let end = start.checked_add(block_size).ok_or(TestError::Transport)?;

            if end > self.data.len() {
                return Err(TestError::Transport);
            }

            for (fault_lba, skip) in &self.faults {
                if *fault_lba == lba && self.read_count(lba) >= *skip {
                    return Err(TestError::Transport);
                }
            }

            buffer.copy_from_slice(&self.data[start..end]);

            let seen = self.read_count(lba) + 1;
            self.reads[lba as usize] = seen;

            if let Some(mutation) = self.mutation.as_mut()
                && mutation.lba == lba
                && !mutation.applied
                && seen == mutation.after
            {
                self.data[start + mutation.offset] ^= mutation.value;
                mutation.applied = true;
            }

            Ok(())
        }
    }

    fn geometry() -> Geometry {
        Geometry::new(BLOCK, SECTORS, 128, 1).expect("valid geometry")
    }

    fn large_geometry() -> Geometry {
        Geometry::new(BLOCK, LARGE_SECTORS, 128, 1).expect("valid large geometry")
    }

    fn put_u16(data: &mut [u8], offset: usize, value: u16) {
        data[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u32(data: &mut [u8], offset: usize, value: u32) {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(data: &mut [u8], offset: usize, value: u64) {
        data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn put_guid(data: &mut [u8], offset: usize, guid: [u8; 16]) {
        data[offset..offset + 16].copy_from_slice(&guid);
    }

    fn put_name(data: &mut [u8], offset: usize, name: &str) {
        let units: Vec<u16> = name.encode_utf16().collect();

        for (index, unit) in units.iter().enumerate() {
            put_u16(data, offset + index * 2, *unit);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn make_entry(
        entries: &mut [u8],
        index: u32,
        entry_size: u32,
        type_guid: [u8; 16],
        unique_guid: [u8; 16],
        first_lba: u64,
        last_lba: u64,
        name: &str,
    ) {
        let offset = (index * entry_size) as usize;
        put_guid(entries, offset, type_guid);
        put_guid(entries, offset + 16, unique_guid);
        put_u64(entries, offset + 32, first_lba);
        put_u64(entries, offset + 40, last_lba);
        put_name(entries, offset + 56, name);
    }

    fn make_entries() -> Vec<u8> {
        let mut entries = vec![0u8; ENTRY_BYTES];
        make_entry(
            &mut entries,
            0,
            ENTRY_SIZE,
            TYPE_A,
            UNIQUE_A,
            FIRST_USABLE,
            511,
            "NOVA-BOOT",
        );
        make_entry(
            &mut entries,
            1,
            ENTRY_SIZE,
            TYPE_B,
            UNIQUE_B,
            513,
            1023,
            "NOVA-DATA",
        );
        entries
    }

    fn make_header(current: u64, backup: u64, entry_lba: u64, entries_crc: u32) -> Vec<u8> {
        make_header_for(
            BLOCK,
            FIRST_USABLE,
            LAST_USABLE,
            current,
            backup,
            entry_lba,
            entries_crc,
        )
    }

    fn make_header_for(
        block_size: usize,
        first_usable: u64,
        last_usable: u64,
        current: u64,
        backup: u64,
        entry_lba: u64,
        entries_crc: u32,
    ) -> Vec<u8> {
        make_header_full(
            block_size,
            first_usable,
            last_usable,
            current,
            backup,
            entry_lba,
            ENTRY_COUNT,
            ENTRY_SIZE,
            entries_crc,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn make_header_full(
        block_size: usize,
        first_usable: u64,
        last_usable: u64,
        current: u64,
        backup: u64,
        entry_lba: u64,
        entry_count: u32,
        entry_size: u32,
        entries_crc: u32,
    ) -> Vec<u8> {
        let mut header = vec![0u8; block_size];
        header[0..8].copy_from_slice(b"EFI PART");
        put_u32(&mut header, 8, GPT_REVISION);
        put_u32(&mut header, 12, HEADER_SIZE);
        put_u64(&mut header, 24, current);
        put_u64(&mut header, 32, backup);
        put_u64(&mut header, 40, first_usable);
        put_u64(&mut header, 48, last_usable);
        put_guid(&mut header, 56, DISK_GUID);
        put_u64(&mut header, 72, entry_lba);
        put_u32(&mut header, 80, entry_count);
        put_u32(&mut header, 84, entry_size);
        put_u32(&mut header, 88, entries_crc);
        fix_header(&mut header, 0);
        header
    }

    fn fix_header(data: &mut [u8], offset: usize) {
        let mut header = [0u8; HEADER_SIZE as usize];
        header.copy_from_slice(&data[offset..offset + HEADER_SIZE as usize]);
        header[16..20].fill(0);
        let crc = crc32(&header);
        put_u32(data, offset + 16, crc);
    }

    fn make_protective_mbr(data: &mut [u8], sectors: u64) {
        data[446 + 4] = 0xee;
        put_u32(data, 446 + 8, 1);
        put_u32(
            data,
            446 + 12,
            (sectors - 1).min(u64::from(u32::MAX)) as u32,
        );
        data[510] = 0x55;
        data[511] = 0xaa;
    }

    fn make_image() -> Vec<u8> {
        let mut data = vec![0u8; (SECTORS * BLOCK as u64) as usize];
        let entries = make_entries();

        make_protective_mbr(&mut data, SECTORS);

        let entries_crc = crc32(&entries);
        data[(ENTRIES_LBA as usize) * BLOCK..(ENTRIES_LBA as usize) * BLOCK + ENTRY_BYTES]
            .copy_from_slice(&entries);
        data[(BACKUP_ENTRIES_LBA as usize) * BLOCK
            ..(BACKUP_ENTRIES_LBA as usize) * BLOCK + ENTRY_BYTES]
            .copy_from_slice(&entries);

        let primary = make_header(1, SECTORS - 1, ENTRIES_LBA, entries_crc);
        let backup = make_header(SECTORS - 1, 1, BACKUP_ENTRIES_LBA, entries_crc);
        data[BLOCK..2 * BLOCK].copy_from_slice(&primary);
        data[((SECTORS - 1) as usize) * BLOCK..((SECTORS as usize) * BLOCK)]
            .copy_from_slice(&backup);

        data
    }

    /// The standard image plus one populated partition at the last entry.
    fn make_tail_image() -> Vec<u8> {
        let mut data = make_image();
        let entries_start = (ENTRIES_LBA as usize) * BLOCK;
        let offset = entries_start + (ENTRY_COUNT - 1) as usize * ENTRY_SIZE as usize;
        put_guid(&mut data, offset, TYPE_A);
        put_guid(&mut data, offset + 16, [0x77; 16]);
        put_u64(&mut data, offset + 32, 1500);
        put_u64(&mut data, offset + 40, 1600);
        put_name(&mut data, offset + 56, "NOVA-TAIL");
        sync_entries(&mut data);
        data
    }

    fn sync_entries(data: &mut [u8]) {
        let entries_start = (ENTRIES_LBA as usize) * BLOCK;
        let backup_start = (BACKUP_ENTRIES_LBA as usize) * BLOCK;
        let entries = data[entries_start..entries_start + ENTRY_BYTES].to_vec();
        data[backup_start..backup_start + ENTRY_BYTES].copy_from_slice(&entries);
        let entries_crc = crc32(&entries);

        let primary = BLOCK;
        let backup = ((SECTORS - 1) as usize) * BLOCK;
        put_u32(data, primary + 88, entries_crc);
        put_u32(data, backup + 88, entries_crc);
        fix_header(data, primary);
        fix_header(data, backup);
    }

    /// Block layout of a large fixture with a custom entry count and size.
    #[derive(Clone, Copy)]
    struct LargeLayout {
        blocks: u64,
        first_usable: u64,
        last_usable: u64,
        backup_array_lba: u64,
    }

    fn large_layout(entry_count: u32, entry_size: u32) -> LargeLayout {
        let bytes = u64::from(entry_count) * u64::from(entry_size);
        let blocks = bytes.div_ceil(BLOCK as u64);
        let first_usable = LARGE_ARRAY_LBA + blocks + 1;
        let backup_array_lba = LARGE_SECTORS - 1 - blocks;

        LargeLayout {
            blocks,
            first_usable,
            last_usable: backup_array_lba - 1,
            backup_array_lba,
        }
    }

    fn make_large_image(entry_count: u32, entry_size: u32) -> Vec<u8> {
        let layout = large_layout(entry_count, entry_size);
        let bytes = (entry_count * entry_size) as usize;
        let mut data = vec![0u8; (LARGE_SECTORS * BLOCK as u64) as usize];
        let mut entries = vec![0u8; bytes];

        make_protective_mbr(&mut data, LARGE_SECTORS);

        make_entry(
            &mut entries,
            0,
            entry_size,
            TYPE_A,
            UNIQUE_A,
            layout.first_usable,
            layout.first_usable + 100,
            "NOVA-BOOT",
        );
        make_entry(
            &mut entries,
            1,
            entry_size,
            TYPE_B,
            UNIQUE_B,
            layout.first_usable + 102,
            layout.last_usable,
            "NOVA-DATA",
        );

        let entries_crc = crc32(&entries);
        let primary = make_header_full(
            BLOCK,
            layout.first_usable,
            layout.last_usable,
            1,
            LARGE_SECTORS - 1,
            LARGE_ARRAY_LBA,
            entry_count,
            entry_size,
            entries_crc,
        );
        let backup = make_header_full(
            BLOCK,
            layout.first_usable,
            layout.last_usable,
            LARGE_SECTORS - 1,
            1,
            layout.backup_array_lba,
            entry_count,
            entry_size,
            entries_crc,
        );

        let array_start = (LARGE_ARRAY_LBA as usize) * BLOCK;
        let backup_start = (layout.backup_array_lba as usize) * BLOCK;
        data[BLOCK..2 * BLOCK].copy_from_slice(&primary);
        data[array_start..array_start + bytes].copy_from_slice(&entries);
        data[backup_start..backup_start + bytes].copy_from_slice(&entries);
        data[((LARGE_SECTORS - 1) as usize) * BLOCK..((LARGE_SECTORS as usize) * BLOCK)]
            .copy_from_slice(&backup);

        data
    }

    fn sync_large_image(data: &mut [u8], entry_count: u32, entry_size: u32) {
        let layout = large_layout(entry_count, entry_size);
        let bytes = (entry_count * entry_size) as usize;
        let array_start = (LARGE_ARRAY_LBA as usize) * BLOCK;
        let backup_start = (layout.backup_array_lba as usize) * BLOCK;
        let entries = data[array_start..array_start + bytes].to_vec();
        data[backup_start..backup_start + bytes].copy_from_slice(&entries);
        let entries_crc = crc32(&entries);

        let primary = BLOCK;
        let backup = ((LARGE_SECTORS - 1) as usize) * BLOCK;
        put_u32(data, primary + 88, entries_crc);
        put_u32(data, backup + 88, entries_crc);
        fix_header(data, primary);
        fix_header(data, backup);
    }

    fn parse_device(device: MemoryDevice) -> (Result<GptInfo, GptError<TestError>>, PartitionList) {
        let mut reader = BlockReader::new(device);
        let mut partitions = PartitionList::new();
        let result = parse(&mut reader, &mut partitions);
        (result, partitions)
    }

    fn parse_image(data: &[u8]) -> (Result<GptInfo, GptError<TestError>>, PartitionList) {
        parse_device(MemoryDevice::new(geometry(), data.to_vec()))
    }

    fn parse_large(data: &[u8]) -> (Result<GptInfo, GptError<TestError>>, PartitionList) {
        parse_device(MemoryDevice::new(large_geometry(), data.to_vec()))
    }

    fn partition_names(partitions: &PartitionList) -> Vec<(u32, String)> {
        partitions
            .iter()
            .map(|entry| {
                let mut name = [0u8; 144];
                let length = entry.name().to_utf8(&mut name).expect("valid name");
                (
                    entry.index(),
                    String::from_utf8(name[..length].to_vec()).expect("UTF-8"),
                )
            })
            .collect()
    }

    fn header_error(data: &[u8]) -> GptError<TestError> {
        let device = MemoryDevice::new(geometry(), data.to_vec());
        let mut reader = BlockReader::new(device);

        match parse_header(&mut reader, 1, SECTORS - 1, HeaderRole::Primary) {
            Err(error) => error,
            Ok(_) => panic!("header unexpectedly passed"),
        }
    }

    #[test]
    fn crc32_matches_the_standard_test_vector() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32(b""), 0);

        let mut split = Crc32::new();
        split.update(b"1234");
        split.update(b"56789");
        assert_eq!(split.finish(), 0xcbf4_3926);
    }

    #[test]
    fn parses_a_valid_primary_and_backup_copy() {
        let (result, partitions) = parse_image(&make_image());
        let info = result.expect("valid GPT");

        assert_eq!(info.copy_status, CopyStatus::BothValid);
        assert_eq!(info.partition_count, 2);
        assert_eq!(info.first_usable_lba, FIRST_USABLE);
        assert_eq!(info.last_usable_lba, LAST_USABLE);
        assert_eq!(info.disk_guid, Guid::new(DISK_GUID));
        assert_eq!(
            partition_names(&partitions),
            vec![
                (0, String::from("NOVA-BOOT")),
                (1, String::from("NOVA-DATA"))
            ]
        );

        let data = partitions.get(1).expect("second entry");
        assert_eq!(data.index(), 1);
        assert_eq!(data.first_lba(), 513);
        assert_eq!(data.last_lba(), 1023);
        assert_eq!(data.block_count(), 511);
        assert_eq!(data.attributes(), 0);
        assert_eq!(data.type_guid(), Guid::new(TYPE_B));
        assert_eq!(data.unique_guid(), Guid::new(UNIQUE_B));
        assert_eq!(partitions.get(2), None);
    }

    #[test]
    fn accepts_only_the_backup_copy_when_primary_is_damaged() {
        let mut data = make_image();
        data[BLOCK + 16] ^= 0xff;

        let (result, partitions) = parse_image(&data);
        let info = result.expect("backup recovery");

        assert_eq!(
            info.copy_status,
            CopyStatus::BackupOnly {
                primary: CopyDefect::Invalid
            }
        );
        assert_eq!(partitions.len(), 2);
    }

    #[test]
    fn accepts_only_the_primary_copy_when_backup_is_damaged() {
        let mut data = make_image();
        let backup = ((SECTORS - 1) as usize) * BLOCK;
        data[backup + 16] ^= 0xff;

        let (result, partitions) = parse_image(&data);
        let info = result.expect("primary-only validation");

        assert_eq!(
            info.copy_status,
            CopyStatus::PrimaryOnly {
                backup: CopyDefect::Invalid
            }
        );
        assert_eq!(partitions.len(), 2);
    }

    #[test]
    fn rejects_both_invalid_copies() {
        let mut data = make_image();
        data[BLOCK + 16] ^= 0xff;
        data[((SECTORS - 1) as usize) * BLOCK + 16] ^= 0xff;

        let (result, partitions) = parse_image(&data);
        assert!(matches!(result, Err(GptError::NoValidCopy)));
        assert!(partitions.is_empty());
    }

    #[test]
    fn rejects_mismatched_copies() {
        let mut data = make_image();
        let backup = ((SECTORS - 1) as usize) * BLOCK;
        put_guid(&mut data, backup + 56, [0x33; 16]);
        fix_header(&mut data, backup);

        let (result, partitions) = parse_image(&data);
        assert!(matches!(result, Err(GptError::CopiesDisagree)));
        assert!(partitions.is_empty());
    }

    #[test]
    fn rejects_a_missing_mbr_signature_or_protective_entry() {
        let mut data = make_image();
        data[510] = 0;
        let (result, _) = parse_image(&data);
        assert!(matches!(result, Err(GptError::MbrSignature)));

        let mut data = make_image();
        data[446..446 + 16].fill(0);
        let (result, _) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::MbrProtectivePartitionMissing)
        ));
    }

    #[test]
    fn rejects_a_hybrid_mbr() {
        let mut data = make_image();
        data[446 + 16 + 4] = 0x83;

        let (result, _) = parse_image(&data);
        assert!(matches!(result, Err(GptError::MbrHybridUnsupported)));
    }

    #[test]
    fn rejects_a_bad_protective_start_or_size() {
        let mut data = make_image();
        put_u32(&mut data, 446 + 8, 2);
        let (result, _) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::MbrProtectiveStart { start: 2 })
        ));

        let mut data = make_image();
        put_u32(&mut data, 446 + 12, 2046);
        let (result, _) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::MbrProtectiveSize { size: 2046 })
        ));
    }

    #[test]
    fn rejects_header_fields_with_specific_errors() {
        let cases = [
            (0usize, 0x50u8, "signature"),
            (9usize, 1u8, "revision"),
            (12usize, 91u8, "size"),
            (20usize, 1u8, "reserved"),
            (24usize, 2u8, "current"),
            (32usize, 2u8, "backup"),
        ];

        for (offset, value, label) in cases {
            let mut data = make_image();
            data[BLOCK + offset] = value;
            fix_header(&mut data, BLOCK);
            let error = header_error(&data);

            let expected = match label {
                "signature" => matches!(error, GptError::HeaderSignature),
                "revision" => matches!(error, GptError::HeaderRevision { .. }),
                "size" => matches!(error, GptError::HeaderSize { .. }),
                "reserved" => matches!(error, GptError::HeaderReserved),
                "current" => matches!(error, GptError::HeaderCurrentLba { .. }),
                "backup" => matches!(error, GptError::HeaderBackupLba { .. }),
                _ => false,
            };

            assert!(expected, "unexpected result for {}", label);
        }
    }

    #[test]
    fn rejects_bad_header_crc() {
        let mut data = make_image();
        data[BLOCK + 16] ^= 0xff;

        assert!(matches!(header_error(&data), GptError::HeaderCrc));
    }

    #[test]
    fn rejects_bad_usable_range_and_zero_disk_guid() {
        let mut data = make_image();
        put_u64(&mut data, BLOCK + 40, LAST_USABLE + 1);
        fix_header(&mut data, BLOCK);
        assert!(matches!(header_error(&data), GptError::HeaderUsableRange));

        let mut data = make_image();
        put_guid(&mut data, BLOCK + 56, [0; 16]);
        fix_header(&mut data, BLOCK);
        assert!(matches!(header_error(&data), GptError::HeaderDiskGuidZero));
    }

    #[test]
    fn rejects_zero_and_large_entry_counts() {
        let mut data = make_image();
        put_u32(&mut data, BLOCK + 80, 0);
        fix_header(&mut data, BLOCK);
        assert!(matches!(
            header_error(&data),
            GptError::HeaderEntryCountZero
        ));

        let mut data = make_image();
        put_u32(&mut data, BLOCK + 80, MAX_ENTRY_COUNT + 1);
        fix_header(&mut data, BLOCK);
        assert!(matches!(
            header_error(&data),
            GptError::HeaderEntryCountTooLarge { .. }
        ));
    }

    #[test]
    fn rejects_bad_entry_size_and_array_placement() {
        let mut data = make_image();
        put_u32(&mut data, BLOCK + 84, 120);
        fix_header(&mut data, BLOCK);
        assert!(matches!(
            header_error(&data),
            GptError::HeaderEntrySize { size: 120 }
        ));

        let mut data = make_image();
        put_u32(&mut data, BLOCK + 84, 136);
        fix_header(&mut data, BLOCK);
        assert!(matches!(
            header_error(&data),
            GptError::HeaderEntrySize { size: 136 }
        ));

        let mut data = make_image();
        put_u64(&mut data, BLOCK + 72, 1);
        fix_header(&mut data, BLOCK);
        assert!(matches!(
            header_error(&data),
            GptError::HeaderEntryArrayOutOfRange
        ));

        let mut data = make_image();
        put_u64(&mut data, BLOCK + 72, 40);
        fix_header(&mut data, BLOCK);
        assert!(matches!(
            header_error(&data),
            GptError::HeaderEntryArrayPlacement
        ));
    }

    #[test]
    fn rejects_a_corrupt_entry_array_crc() {
        let mut data = make_image();
        data[(ENTRIES_LBA as usize) * BLOCK + 60] ^= 0xff;
        data[(BACKUP_ENTRIES_LBA as usize) * BLOCK + 60] ^= 0xff;

        let (result, _) = parse_image(&data);
        assert!(matches!(result, Err(GptError::NoValidCopy)));
    }

    #[test]
    fn rejects_a_bad_partition_range_and_outside_usable_range() {
        let mut data = make_image();
        put_u64(&mut data, (ENTRIES_LBA as usize) * BLOCK + 32, 600);
        sync_entries(&mut data);
        let (result, _) = parse_image(&data);
        assert!(matches!(result, Err(GptError::PartitionRange { index: 0 })));

        let mut data = make_image();
        put_u64(&mut data, (ENTRIES_LBA as usize) * BLOCK + 32, 33);
        sync_entries(&mut data);
        let (result, _) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::PartitionOutsideUsable { index: 0 })
        ));
    }

    #[test]
    fn rejects_overlapping_partitions_and_duplicate_guids() {
        let mut data = make_image();
        put_u64(
            &mut data,
            (ENTRIES_LBA as usize) * BLOCK + ENTRY_SIZE as usize + 32,
            500,
        );
        sync_entries(&mut data);
        let (result, _) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::PartitionOverlap {
                first: 0,
                second: 1
            })
        ));

        let mut data = make_image();
        put_guid(
            &mut data,
            (ENTRIES_LBA as usize) * BLOCK + ENTRY_SIZE as usize + 16,
            UNIQUE_A,
        );
        sync_entries(&mut data);
        let (result, _) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::DuplicatePartitionGuid {
                first: 0,
                second: 1
            })
        ));
    }

    #[test]
    fn rejects_malformed_names_and_nonzero_unused_entries() {
        let mut data = make_image();
        put_u16(&mut data, (ENTRIES_LBA as usize) * BLOCK + 56, 0xd800);
        sync_entries(&mut data);
        let (result, _) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::InvalidPartitionName { index: 0 })
        ));

        let mut data = make_image();
        data[(ENTRIES_LBA as usize) * BLOCK + ENTRY_SIZE as usize * 2 + 56] = 1;
        sync_entries(&mut data);
        let (result, _) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::UnusedEntryNotZero { index: 2 })
        ));
    }

    #[test]
    fn rejects_a_zero_unique_guid() {
        let mut data = make_image();
        put_guid(&mut data, (ENTRIES_LBA as usize) * BLOCK + 16, [0; 16]);
        sync_entries(&mut data);
        let (result, _) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::PartitionGuidZero { index: 0 })
        ));
    }

    #[test]
    fn accepts_an_empty_partition_array() {
        let mut data = make_image();
        let entries_start = (ENTRIES_LBA as usize) * BLOCK;
        data[entries_start..entries_start + ENTRY_BYTES].fill(0);
        sync_entries(&mut data);
        let (result, partitions) = parse_image(&data);

        assert_eq!(result.expect("empty GPT").partition_count, 0);
        assert!(partitions.is_empty());
    }

    #[test]
    fn accepts_4096_byte_logical_blocks() {
        const BLOCK_4K: usize = 4096;
        const SECTORS_4K: u64 = 256;
        const ENTRIES_4K: u64 = 2;
        const BACKUP_ENTRIES_4K: u64 = 251;
        const FIRST_4K: u64 = 6;
        const LAST_4K: u64 = 250;

        let mut data = vec![0u8; (SECTORS_4K * BLOCK_4K as u64) as usize];
        make_protective_mbr(&mut data, SECTORS_4K);

        let mut entries = make_entries();
        put_u64(&mut entries, 32, FIRST_4K);
        put_u64(&mut entries, 40, 63);
        put_u64(&mut entries, ENTRY_SIZE as usize + 32, 65);
        put_u64(&mut entries, ENTRY_SIZE as usize + 40, 127);
        let entries_crc = crc32(&entries);

        let primary = make_header_for(
            BLOCK_4K,
            FIRST_4K,
            LAST_4K,
            1,
            SECTORS_4K - 1,
            ENTRIES_4K,
            entries_crc,
        );
        let backup = make_header_for(
            BLOCK_4K,
            FIRST_4K,
            LAST_4K,
            SECTORS_4K - 1,
            1,
            BACKUP_ENTRIES_4K,
            entries_crc,
        );

        data[BLOCK_4K..2 * BLOCK_4K].copy_from_slice(&primary);
        data[(ENTRIES_4K as usize) * BLOCK_4K..(ENTRIES_4K as usize) * BLOCK_4K + entries.len()]
            .copy_from_slice(&entries);
        data[(BACKUP_ENTRIES_4K as usize) * BLOCK_4K
            ..(BACKUP_ENTRIES_4K as usize) * BLOCK_4K + entries.len()]
            .copy_from_slice(&entries);
        data[((SECTORS_4K - 1) as usize) * BLOCK_4K..((SECTORS_4K as usize) * BLOCK_4K)]
            .copy_from_slice(&backup);

        let (result, partitions) = parse_device(MemoryDevice::new(
            Geometry::new(BLOCK_4K, SECTORS_4K, 128, 1).expect("4 KiB geometry"),
            data,
        ));

        let info = result.expect("4 KiB GPT");
        assert_eq!(info.block_size, 4096);
        assert_eq!(info.copy_status, CopyStatus::BothValid);
        assert_eq!(
            partition_names(&partitions),
            vec![
                (0, String::from("NOVA-BOOT")),
                (1, String::from("NOVA-DATA"))
            ]
        );
    }

    #[test]
    fn converts_bounded_names_to_utf8() {
        let mut units = [0u16; 36];
        units[0] = b'N' as u16;
        units[1] = b'O' as u16;
        let name = PartitionName::from_units(units).expect("name");
        let mut output = [0u8; 2];
        assert_eq!(name.to_utf8(&mut output), Ok(2));
        assert_eq!(&output, b"NO");
        assert!(!name.is_empty());
        assert_eq!(name.units().len(), 36);
    }

    #[test]
    fn publishes_nothing_when_a_late_unused_entry_is_malformed() {
        let mut data = make_image();
        // Entry 2 is unused. One byte in its name field breaks the zero rule.
        data[(ENTRIES_LBA as usize) * BLOCK + ENTRY_SIZE as usize * 2 + 56] = 1;
        sync_entries(&mut data);

        let (result, partitions) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::UnusedEntryNotZero { index: 2 })
        ));
        assert!(partitions.is_empty(), "a partial list was published");
    }

    #[test]
    fn publishes_nothing_when_the_last_entry_is_malformed() {
        let mut data = make_image();
        let last = (ENTRIES_LBA as usize) * BLOCK + ENTRY_SIZE as usize * 127;
        // A populated type GUID with a zero unique GUID fails at index 127.
        put_guid(&mut data, last, TYPE_A);
        put_name(&mut data, last + 56, "BROKEN");
        sync_entries(&mut data);

        let (result, partitions) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::PartitionGuidZero { index: 127 })
        ));
        assert!(partitions.is_empty());
    }

    #[test]
    fn publishes_nothing_when_the_copies_disagree() {
        let mut data = make_image();
        let backup = ((SECTORS - 1) as usize) * BLOCK;
        put_guid(&mut data, backup + 56, [0x33; 16]);
        fix_header(&mut data, backup);

        let (result, partitions) = parse_image(&data);
        assert!(matches!(result, Err(GptError::CopiesDisagree)));
        assert!(partitions.is_empty());
    }

    #[test]
    fn keeps_the_transport_error_when_the_backup_is_malformed() {
        let mut data = make_image();
        let backup = ((SECTORS - 1) as usize) * BLOCK;
        data[backup + 16] ^= 0xff;

        let (result, partitions) =
            parse_device(MemoryDevice::new(geometry(), data).with_fault(1, 0));
        assert!(matches!(
            result,
            Err(GptError::Read(ReadError::Device {
                lba: 1,
                error: TestError::Transport
            }))
        ));
        assert!(partitions.is_empty());
    }

    #[test]
    fn keeps_both_transport_errors_when_both_copies_fail_to_read() {
        let device = MemoryDevice::new(geometry(), make_image())
            .with_fault(1, 0)
            .with_fault(SECTORS - 1, 0);
        let (result, partitions) = parse_device(device);

        match result {
            Err(GptError::BothCopiesFailed { primary, backup }) => {
                assert_eq!(
                    primary,
                    ReadError::Device {
                        lba: 1,
                        error: TestError::Transport
                    }
                );
                assert_eq!(
                    backup,
                    ReadError::Device {
                        lba: SECTORS - 1,
                        error: TestError::Transport
                    }
                );
            }
            other => panic!("unexpected result: {:?}", other),
        }

        assert!(partitions.is_empty());
    }

    #[test]
    fn keeps_the_transport_error_from_a_failed_entry_array_read() {
        let mut data = make_image();
        let backup = ((SECTORS - 1) as usize) * BLOCK;
        data[backup + 16] ^= 0xff;

        let (result, partitions) =
            parse_device(MemoryDevice::new(geometry(), data).with_fault(ENTRIES_LBA, 0));
        assert!(matches!(
            result,
            Err(GptError::Read(ReadError::Device {
                lba: ENTRIES_LBA,
                error: TestError::Transport
            }))
        ));
        assert!(partitions.is_empty());
    }

    #[test]
    fn reports_a_degraded_copy_when_only_one_copy_reads() {
        let (result, partitions) =
            parse_device(MemoryDevice::new(geometry(), make_image()).with_fault(1, 0));
        let info = result.expect("backup recovery");
        assert_eq!(
            info.copy_status,
            CopyStatus::BackupOnly {
                primary: CopyDefect::Unreadable
            }
        );
        assert_eq!(partitions.len(), 2);

        let (result, partitions) =
            parse_device(MemoryDevice::new(geometry(), make_image()).with_fault(SECTORS - 1, 0));
        let info = result.expect("primary recovery");
        assert_eq!(
            info.copy_status,
            CopyStatus::PrimaryOnly {
                backup: CopyDefect::Unreadable
            }
        );
        assert_eq!(partitions.len(), 2);
    }

    #[test]
    fn accepts_entry_sizes_above_128_bytes() {
        let (result, partitions) = parse_large(&make_large_image(ENTRY_COUNT, 256));

        let info = result.expect("256-byte entries");
        assert_eq!(info.copy_status, CopyStatus::BothValid);
        assert_eq!(info.partition_count, 2);
        assert_eq!(
            partition_names(&partitions),
            vec![
                (0, String::from("NOVA-BOOT")),
                (1, String::from("NOVA-DATA"))
            ]
        );
    }

    #[test]
    fn accepts_nonzero_extension_bytes_in_a_populated_entry() {
        let mut data = make_large_image(ENTRY_COUNT, 256);
        let array_start = (LARGE_ARRAY_LBA as usize) * BLOCK;
        // Extension region of entry 0 and of entry 1.
        data[array_start + 130] = 0xab;
        data[array_start + 256 + 200] = 0xcd;
        sync_large_image(&mut data, ENTRY_COUNT, 256);

        let (result, partitions) = parse_large(&data);
        let info = result.expect("populated extension bytes are uninterpreted");
        assert_eq!(info.partition_count, 2);
        assert_eq!(
            partition_names(&partitions),
            vec![
                (0, String::from("NOVA-BOOT")),
                (1, String::from("NOVA-DATA"))
            ]
        );
    }

    #[test]
    fn rejects_nonzero_extension_bytes_in_an_unused_entry() {
        let mut data = make_large_image(ENTRY_COUNT, 256);
        let array_start = (LARGE_ARRAY_LBA as usize) * BLOCK;
        data[array_start + 256 * 2 + 130] = 1;
        sync_large_image(&mut data, ENTRY_COUNT, 256);

        let (result, partitions) = parse_large(&data);
        assert!(matches!(
            result,
            Err(GptError::UnusedEntryNotZero { index: 2 })
        ));
        assert!(partitions.is_empty());
    }

    #[test]
    fn extension_bytes_are_covered_by_the_array_crc() {
        let mut data = make_large_image(ENTRY_COUNT, 256);
        let array_start = (LARGE_ARRAY_LBA as usize) * BLOCK;
        data[array_start + 130] = 0xab;

        // Only the primary array changed, so the backup copy still validates.
        let (result, partitions) = parse_large(&data);
        let info = result.expect("backup recovery");
        assert_eq!(
            info.copy_status,
            CopyStatus::BackupOnly {
                primary: CopyDefect::Invalid
            }
        );
        assert_eq!(partitions.len(), 2);

        // Changing both copies breaks the declared CRC on both.
        let layout = large_layout(ENTRY_COUNT, 256);
        data[(layout.backup_array_lba as usize) * BLOCK + 130] = 0xab;
        let (result, partitions) = parse_large(&data);
        assert!(matches!(result, Err(GptError::NoValidCopy)));
        assert!(partitions.is_empty());
    }

    #[test]
    fn crc_covers_only_the_declared_array_bytes() {
        let entry_count = 130u32;
        let layout = large_layout(entry_count, 128);
        let bytes = (entry_count * 128) as usize;
        let mut data = make_large_image(entry_count, 128);

        // The declared array ends inside its final block. The unused tail of
        // that block is outside the CRC.
        let primary_tail = (LARGE_ARRAY_LBA as usize) * BLOCK + bytes;
        let backup_tail = (layout.backup_array_lba as usize) * BLOCK + bytes;
        data[primary_tail..primary_tail + 256].fill(0xff);
        data[backup_tail..backup_tail + 256].fill(0xff);

        let (result, partitions) = parse_large(&data);
        let info = result.expect("declared bytes only");
        assert_eq!(info.partition_count, 2);
        assert_eq!(partitions.len(), 2);
        assert_eq!(layout.blocks, 33);
    }

    #[test]
    fn rejects_an_early_entry_that_changes_after_the_first_validation() {
        // Entry 0 attributes change after the primary array CRC pass and
        // before the collection pass.
        let device =
            MemoryDevice::new(geometry(), make_image()).with_mutation(ENTRIES_LBA, 1, 48, 0x5a);
        let (result, partitions) = parse_device(device);

        assert!(matches!(result, Err(GptError::EntryArrayChanged)));
        assert!(partitions.is_empty());
    }

    #[test]
    fn rejects_a_late_entry_that_changes_after_the_first_validation() {
        let data = make_tail_image();
        let entry = (ENTRY_COUNT - 1) as usize * ENTRY_SIZE as usize;
        let within = entry % BLOCK;
        let lba = ENTRIES_LBA + (entry / BLOCK) as u64;

        assert_eq!(lba, 33, "the tail entry must be in the last array block");

        let device = MemoryDevice::new(geometry(), data).with_mutation(lba, 1, within + 48, 0x5a);
        let (result, partitions) = parse_device(device);

        assert!(matches!(result, Err(GptError::EntryArrayChanged)));
        assert!(partitions.is_empty());
    }

    #[test]
    fn rejects_a_read_failure_during_the_collection_pass() {
        // The primary array CRC pass succeeds; the collection pass fails.
        let device = MemoryDevice::new(geometry(), make_image()).with_fault(ENTRIES_LBA, 1);
        let (result, partitions) = parse_device(device);

        assert!(matches!(
            result,
            Err(GptError::Read(ReadError::Device {
                lba: ENTRIES_LBA,
                error: TestError::Transport
            }))
        ));
        assert!(partitions.is_empty());
    }

    #[test]
    fn rejects_a_read_failure_while_reading_the_last_array_block() {
        let data = make_tail_image();
        let last = ENTRIES_LBA + (ENTRY_BYTES / BLOCK) as u64 - 1;
        assert_eq!(last, 33);

        let device = MemoryDevice::new(geometry(), data).with_fault(last, 1);
        let (result, partitions) = parse_device(device);

        assert!(matches!(
            result,
            Err(GptError::Read(ReadError::Device {
                lba: 33,
                error: TestError::Transport
            }))
        ));
        assert!(partitions.is_empty());
    }

    #[test]
    fn keeps_a_valid_list_across_repeated_parses() {
        let mut reader = BlockReader::new(MemoryDevice::new(geometry(), make_image()));
        let mut partitions = PartitionList::new();

        parse(&mut reader, &mut partitions).expect("first parse");
        assert_eq!(partitions.len(), 2);

        // A failing parse must empty the list that a previous parse filled.
        let mut broken = make_image();
        broken[BLOCK + 16] ^= 0xff;
        broken[((SECTORS - 1) as usize) * BLOCK + 16] ^= 0xff;
        let mut reader = BlockReader::new(MemoryDevice::new(geometry(), broken));
        assert!(parse(&mut reader, &mut partitions).is_err());
        assert!(partitions.is_empty());
        assert_eq!(partitions.capacity(), MAX_PARTITIONS);
    }

    #[test]
    fn rejects_a_forged_entry_that_overlaps_gpt_metadata() {
        let mut data = make_image();
        // Entry 0 claims the primary entry array at LBA 2.
        put_u64(&mut data, (ENTRIES_LBA as usize) * BLOCK + 32, 2);
        sync_entries(&mut data);

        let (result, partitions) = parse_image(&data);
        assert!(matches!(
            result,
            Err(GptError::PartitionOutsideUsable { index: 0 })
        ));
        assert!(partitions.is_empty());
    }

    #[test]
    fn rejects_more_populated_partitions_than_the_list_holds() {
        let entry_count = MAX_PARTITIONS as u32 + 1;
        let layout = large_layout(entry_count, 128);
        let mut data = make_large_image(entry_count, 128);
        let array_start = (LARGE_ARRAY_LBA as usize) * BLOCK;

        for index in 0..entry_count {
            let offset = array_start + index as usize * 128;
            put_guid(&mut data, offset, TYPE_B);
            let mut unique = [0u8; 16];
            unique[0] = (index + 1) as u8;
            unique[1] = 0x99;
            put_guid(&mut data, offset + 16, unique);
            put_u64(
                &mut data,
                offset + 32,
                layout.first_usable + u64::from(index),
            );
            put_u64(
                &mut data,
                offset + 40,
                layout.first_usable + u64::from(index),
            );
        }

        sync_large_image(&mut data, entry_count, 128);

        let (result, partitions) = parse_large(&data);
        assert!(matches!(result, Err(GptError::TooManyPopulatedPartitions)));
        assert!(partitions.is_empty());
    }

    #[test]
    fn builds_a_partition_view_from_a_validated_entry() {
        let (result, partitions) = parse_image(&make_image());
        result.expect("valid GPT");

        let entry = *partitions.get(1).expect("second entry");
        assert_eq!(entry.index(), 1);

        let device = MemoryDevice::new(geometry(), make_image());
        let view = PartitionView::new(device, &entry).expect("validated entry accepted");

        assert_eq!(view.first_lba(), 513);
        assert_eq!(view.last_lba(), 1023);
        assert_eq!(view.geometry().block_count(), entry.block_count());
        assert_eq!(view.geometry().block_size(), BLOCK);
        assert_eq!(view.device_lba(0), Some(513));
        assert_eq!(view.device_lba(entry.block_count()), None);
    }

    #[test]
    fn describes_every_error() {
        assert_eq!(
            GptError::<TestError>::Read(ReadError::ZeroLength).description(),
            "a block read failed"
        );
        assert_eq!(
            GptError::<TestError>::BothCopiesFailed {
                primary: ReadError::ZeroLength,
                backup: ReadError::ZeroLength
            }
            .description(),
            "both GPT copies failed to read"
        );
        assert_eq!(
            GptError::<TestError>::EntryArrayChanged.description(),
            "the GPT entry array changed during validation"
        );
        assert_eq!(
            GptError::<TestError>::NoValidCopy.description(),
            "neither GPT copy is valid"
        );
        assert_eq!(
            GptError::<TestError>::TooManyPopulatedPartitions.description(),
            "too many populated partitions"
        );
        assert_eq!(CopyDefect::Invalid.description(), "invalid");
        assert_eq!(CopyDefect::Unreadable.description(), "unreadable");
    }
}
