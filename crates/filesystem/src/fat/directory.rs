//! Read-only FAT12, FAT16 and FAT32 directory enumeration.
//!
//! This module builds on [`FatTable`]. The root directory is the fixed region
//! for FAT12 and FAT16, and the validated root cluster chain for FAT32. A
//! subdirectory is a cluster chain reached through a caller-provided
//! [`Cluster`].
//!
//! Enumeration reads only directory data and the selected FAT copy. It stops
//! at the first end-of-directory marker (`0x00`), skips deleted and
//! volume-label entries, validates long-filename (LFN) sequences and reports
//! short 8.3 entries through a callback. Long names are reconstructed as
//! validated UTF-16 code units without allocation or a per-entry copy.
//!
//! Every fixed-root slot and cluster-chain directory is bounded by its
//! validated metadata and the partition view. No entry data, file content,
//! write path, allocation or `unsafe` code is present.

use nova_storage::fat::FatVariant;
use nova_storage::{BlockDevice, BlockReader, MAX_BLOCK_SIZE};

use super::{
    BlockBuffer, ChainError, Cluster, FatEntryKind, FatTable, FatTableReadError, ViewDevice,
};

/// Attribute bit: read-only.
pub const ATTR_READ_ONLY: u8 = 0x01;

/// Attribute bit: hidden.
pub const ATTR_HIDDEN: u8 = 0x02;

/// Attribute bit: system.
pub const ATTR_SYSTEM: u8 = 0x04;

/// Attribute bit: volume label.
pub const ATTR_VOLUME_ID: u8 = 0x08;

/// Attribute bit: directory.
pub const ATTR_DIRECTORY: u8 = 0x10;

/// Attribute bit: archive.
pub const ATTR_ARCHIVE: u8 = 0x20;

/// Attribute value of a long-filename slot.
const ATTR_LONG_NAME: u8 = 0x0f;

/// Attribute mask that selects the low six attribute bits.
const ATTR_LONG_NAME_MASK: u8 = 0x3f;

/// Reserved attribute bits that must be zero.
const ATTR_RESERVED: u8 = 0xc0;

/// Size of one directory slot in bytes.
const DIRECTORY_ENTRY_BYTES: usize = 32;

/// Maximum FAT long-filename length in UTF-16 code units.
pub const MAX_LONG_NAME_UNITS: usize = 255;

/// Maximum number of long-name slots that can belong to one name.
const MAX_LONG_NAME_ENTRIES: u8 = 20;

/// UTF-16 code units stored in one long-name slot.
const LONG_NAME_UNITS_PER_ENTRY: usize = 13;

/// Bounded accumulator size: twenty slots of thirteen code units.
///
/// A conforming name uses at most [`MAX_LONG_NAME_UNITS`] units, but the
/// accumulator sizes itself for the largest legal sequence so that the length
/// check is explicit rather than a truncation.
const LONG_NAME_BUFFER_UNITS: usize = 260;

/// Legend of the thirteen UTF-16 fields inside one long-name slot.
const LONG_NAME_OFFSETS: [usize; LONG_NAME_UNITS_PER_ENTRY] =
    [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];

/// Reserved bits in the long-name sequence-number byte.
const LFN_ORDINAL_RESERVED: u8 = 0xa0;

/// Number of base-name bytes in one short 8.3 name.
const SHORT_NAME_BASE_BYTES: usize = 8;

/// First-byte escape that represents an on-disk `0xE5` name byte.
const SHORT_NAME_ESCAPE: u8 = 0x05;

/// Effective first name byte after resolving [`SHORT_NAME_ESCAPE`].
const SHORT_NAME_ESCAPED: u8 = 0xe5;

/// A short 8.3 FAT directory name.
///
/// The eleven bytes are kept in on-disk order: eight base bytes followed by
/// three extension bytes, padded with spaces. The first byte escape `0x05` is
/// resolved to `0xE5` when the name is parsed, so [`Self::raw`] always returns
/// the effective name bytes. Names are OEM bytes and are not decoded here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShortName {
    bytes: [u8; 11],
}

impl ShortName {
    /// Returns all eleven stored name bytes.
    pub const fn raw(&self) -> &[u8; 11] {
        &self.bytes
    }

    /// Returns the base name without trailing padding spaces.
    pub fn base(&self) -> &[u8] {
        trim_trailing_spaces(&self.bytes[..8])
    }

    /// Returns the extension without trailing padding spaces.
    pub fn extension(&self) -> &[u8] {
        trim_trailing_spaces(&self.bytes[8..11])
    }
}

/// A validated long filename as borrowed UTF-16 code units.
///
/// The units are the reconstructed name before the `0x0000` terminator. They
/// are not decoded to text; a later text layer can convert or reject them.
/// The view borrows the enumeration accumulator and is valid only for the
/// callback that received it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LongName<'a> {
    units: &'a [u16],
}

impl<'a> LongName<'a> {
    /// Returns the name as UTF-16 code units.
    pub const fn units(&self) -> &'a [u16] {
        self.units
    }

    /// Returns the number of UTF-16 code units.
    pub const fn len(&self) -> usize {
        self.units.len()
    }

    /// Returns true when the name has no code units.
    pub const fn is_empty(&self) -> bool {
        self.units.is_empty()
    }
}

/// One short directory entry and its optional validated long name.
///
/// The value is delivered to a
/// [`FatTable::enumerate_root_directory_with_long_names`] or
/// [`FatTable::enumerate_cluster_directory_with_long_names`] callback. An
/// entry without an LFN sequence has `long_name() == None`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectorySlot<'a> {
    entry: DirectoryEntry,
    long_name: Option<LongName<'a>>,
}

impl<'a> DirectorySlot<'a> {
    /// Returns the short 8.3 entry.
    pub const fn entry(&self) -> &DirectoryEntry {
        &self.entry
    }

    /// Returns the short 8.3 entry by value.
    pub const fn into_entry(self) -> DirectoryEntry {
        self.entry
    }

    /// Returns the long name, or `None` when the entry has no LFN sequence.
    pub const fn long_name(&self) -> Option<LongName<'a>> {
        self.long_name
    }

    /// Returns true when the entry has a validated long name.
    pub const fn has_long_name(&self) -> bool {
        self.long_name.is_some()
    }
}

/// One short directory entry.
///
/// Deleted, long-name and volume-label slots are not reported as entries, so
/// every value has a short 8.3 name and a validated first cluster or no
/// cluster.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectoryEntry {
    name: ShortName,
    attributes: u8,
    first_cluster: Option<Cluster>,
    file_size: u32,
}

impl DirectoryEntry {
    /// Returns the short 8.3 name.
    pub const fn name(&self) -> &ShortName {
        &self.name
    }

    /// Returns the complete attribute byte.
    pub const fn attributes(&self) -> u8 {
        self.attributes
    }

    /// Returns true when the read-only attribute is set.
    pub const fn is_read_only(&self) -> bool {
        self.attributes & ATTR_READ_ONLY != 0
    }

    /// Returns true when the hidden attribute is set.
    pub const fn is_hidden(&self) -> bool {
        self.attributes & ATTR_HIDDEN != 0
    }

    /// Returns true when the system attribute is set.
    pub const fn is_system(&self) -> bool {
        self.attributes & ATTR_SYSTEM != 0
    }

    /// Returns true when the directory attribute is set.
    pub const fn is_directory(&self) -> bool {
        self.attributes & ATTR_DIRECTORY != 0
    }

    /// Returns true when the archive attribute is set.
    pub const fn is_archive(&self) -> bool {
        self.attributes & ATTR_ARCHIVE != 0
    }

    /// Returns the validated first data cluster, or `None` when the entry
    /// stores cluster zero.
    ///
    /// Cluster zero is used by empty files and by parent-directory entries
    /// that refer to a root directory. Entry dot names are reported unchanged.
    pub const fn first_cluster(&self) -> Option<Cluster> {
        self.first_cluster
    }

    /// Returns the stored first-cluster number, or zero when there is none.
    pub const fn first_cluster_number(&self) -> u32 {
        match self.first_cluster {
            Some(cluster) => cluster.number(),
            None => 0,
        }
    }

    /// Returns the stored file size in bytes. It is zero for directories.
    pub const fn file_size(&self) -> u32 {
        self.file_size
    }
}

/// Summary of one complete directory enumeration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectorySummary {
    entries: u64,
    skipped: u64,
    long_names: u64,
    clusters: u64,
    terminator_found: bool,
}

impl DirectorySummary {
    const fn new() -> Self {
        Self {
            entries: 0,
            skipped: 0,
            long_names: 0,
            clusters: 0,
            terminator_found: false,
        }
    }

    /// Returns the number of reported short entries.
    pub const fn entries(&self) -> u64 {
        self.entries
    }

    /// Returns the number of skipped deleted, long-name or volume-label
    /// slots.
    pub const fn skipped(&self) -> u64 {
        self.skipped
    }

    /// Returns the number of reported entries that had a validated long name.
    pub const fn long_names(&self) -> u64 {
        self.long_names
    }

    /// Returns the number of directory clusters whose data was read.
    ///
    /// A fixed FAT12 or FAT16 root reports zero. A cluster-chain directory
    /// stops counting when the end-of-directory marker is found, even if its
    /// chain has more clusters.
    pub const fn clusters(&self) -> u64 {
        self.clusters
    }

    /// Returns true when a `0x00` end-of-directory marker was found.
    pub const fn terminator_found(&self) -> bool {
        self.terminator_found
    }
}

/// Result of a paged directory walk that can stop at a visitor request.
///
/// `next_entry` is the number of valid short entries consumed. Pass it as
/// `start_entry` to resume on the next page. `more` is true only when the
/// visitor stopped the walk early; a natural end or `0x00` terminator reports
/// false.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectoryPage {
    /// Summary of the slots visited during this walk.
    pub summary: DirectorySummary,
    /// Ordinal of the first entry not yet consumed.
    pub next_entry: u64,
    /// True when the visitor returned false before the directory ended.
    pub more: bool,
}

/// Reason one short directory entry is malformed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DirectoryEntryError {
    /// Reserved attribute bits 6 or 7 are set.
    InvalidAttributes {
        /// The attribute byte found in the slot.
        attributes: u8,
    },
    /// A non-zero first cluster is outside the validated data-cluster range.
    InvalidFirstCluster {
        /// The decoded 32-bit cluster field.
        value: u32,
        /// The last valid cluster of the volume.
        last: u32,
    },
    /// A directory entry has a non-zero file size.
    NonZeroDirectorySize {
        /// The file size found in the slot.
        size: u32,
    },
    /// A file entry has a non-zero size but stores cluster zero.
    FileSizeWithoutCluster {
        /// The file size found in the slot.
        size: u32,
    },
    /// A directory entry requires a first cluster but stores cluster zero.
    DirectoryWithoutCluster,
    /// The stored base name has no non-space byte.
    EmptyShortName,
    /// A stored byte is not allowed in a short 8.3 name.
    InvalidShortNameCharacter {
        /// Byte offset in the eleven stored name bytes.
        offset: usize,
        /// The rejected byte.
        byte: u8,
    },
    /// A space is followed by a non-space byte, so it is not trailing padding.
    InvalidShortNamePadding {
        /// Byte offset of the space that is not trailing padding.
        offset: usize,
    },
    /// A `.` or `..` name does not have the directory attribute.
    DotNameWithoutDirectory,
}

impl DirectoryEntryError {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::InvalidAttributes { .. } => "the directory entry has reserved attribute bits set",
            Self::InvalidFirstCluster { .. } => {
                "the directory entry first cluster is outside the data region"
            }
            Self::NonZeroDirectorySize { .. } => "a directory entry has a non-zero file size",
            Self::FileSizeWithoutCluster { .. } => {
                "a file entry has a non-zero size but no first cluster"
            }
            Self::DirectoryWithoutCluster => "a required directory entry has no first cluster",
            Self::EmptyShortName => "the short name base is empty",
            Self::InvalidShortNameCharacter { .. } => {
                "the short name contains a forbidden character"
            }
            Self::InvalidShortNamePadding { .. } => {
                "the short name has a space that is not trailing padding"
            }
            Self::DotNameWithoutDirectory => "a dot name does not have the directory attribute",
        }
    }
}

/// Reason one long-name sequence is malformed.
///
/// Every error is explicit. A malformed or orphaned sequence is never
/// reported as a valid long filename.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LongNameError {
    /// The first slot of a sequence does not set the last-entry flag.
    MissingLastEntry {
        /// The ordinal found in the slot.
        ordinal: u8,
    },
    /// A later slot of a sequence sets the last-entry flag.
    DuplicateLastEntry {
        /// The ordinal found in the slot.
        ordinal: u8,
    },
    /// Reserved bits 5 or 7 of the sequence-number byte are set.
    ReservedOrdinalBits {
        /// The complete sequence-number byte found in the slot.
        raw: u8,
    },
    /// The ordinal is zero or above the twenty-slot maximum.
    InvalidOrdinal {
        /// The ordinal found in the slot.
        ordinal: u8,
    },
    /// A slot is not the next expected descending ordinal.
    OutOfOrderOrdinal {
        /// The ordinal the sequence needs next.
        expected: u8,
        /// The ordinal found in the slot.
        found: u8,
    },
    /// The sequence is complete, but another long-name slot follows it.
    ExcessEntry {
        /// The ordinal found in the slot.
        ordinal: u8,
    },
    /// The slot attribute is not exactly the long-name value.
    InvalidAttributes {
        /// The attribute byte found in the slot.
        attributes: u8,
    },
    /// The long-name type field is not zero.
    NonZeroType {
        /// The type byte found in the slot.
        value: u8,
    },
    /// The long-name first-cluster field is not zero.
    NonZeroFirstCluster {
        /// The cluster value found in the slot.
        value: u16,
    },
    /// A stored checksum does not match the sequence or the short entry.
    ChecksumMismatch {
        /// The checksum calculated from the short entry.
        expected: u8,
        /// The checksum stored in the slot.
        found: u8,
    },
    /// The short entry arrived before the sequence had every ordinal.
    IncompleteSequence {
        /// The next ordinal the sequence still needs.
        missing: u8,
    },
    /// A deleted slot interrupts a pending sequence.
    InterruptedByDeleted,
    /// A volume-label slot interrupts a pending sequence.
    InterruptedByVolumeLabel,
    /// The directory data ends before the short entry is reached.
    MissingShortEntry,
    /// The reconstructed name is empty.
    EmptyName,
    /// The reconstructed name is longer than the FAT maximum.
    NameTooLong {
        /// Number of code units before the terminator.
        units: usize,
    },
    /// A UTF-16 surrogate pair is malformed or a low surrogate is alone.
    InvalidUtf16 {
        /// Code-unit index of the rejected unit.
        index: usize,
    },
    /// Padding `0xFFFF` appears before any terminator.
    MissingTerminator {
        /// Code-unit index of the padding.
        index: usize,
    },
    /// A unit after the terminator is not `0xFFFF`.
    InvalidPadding {
        /// Code-unit index of the rejected unit.
        index: usize,
    },
}

impl LongNameError {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::MissingLastEntry { .. } => {
                "the first long-name slot does not set the last-entry flag"
            }
            Self::DuplicateLastEntry { .. } => "a later long-name slot sets the last-entry flag",
            Self::ReservedOrdinalBits { .. } => "the long-name ordinal has reserved bits set",
            Self::InvalidOrdinal { .. } => "the long-name ordinal is outside the supported range",
            Self::OutOfOrderOrdinal { .. } => {
                "the long-name ordinals are not a contiguous descending sequence"
            }
            Self::ExcessEntry { .. } => "a complete long-name sequence has an extra slot",
            Self::InvalidAttributes { .. } => {
                "the long-name slot attribute is not the required value"
            }
            Self::NonZeroType { .. } => "the long-name type field is not zero",
            Self::NonZeroFirstCluster { .. } => "the long-name first-cluster field is not zero",
            Self::ChecksumMismatch { .. } => "the long-name checksum does not match the short name",
            Self::IncompleteSequence { .. } => {
                "the long-name sequence is missing at least one ordinal"
            }
            Self::InterruptedByDeleted => "a deleted slot interrupts the long-name sequence",
            Self::InterruptedByVolumeLabel => {
                "a volume-label slot interrupts the long-name sequence"
            }
            Self::MissingShortEntry => {
                "the long-name sequence is not followed by a short directory entry"
            }
            Self::EmptyName => "the reconstructed long name is empty",
            Self::NameTooLong { .. } => "the reconstructed long name is longer than the FAT limit",
            Self::InvalidUtf16 { .. } => "the long name has a malformed UTF-16 surrogate",
            Self::MissingTerminator { .. } => {
                "the long name has padding where the terminator is required"
            }
            Self::InvalidPadding { .. } => {
                "the long name has a unit other than padding after its terminator"
            }
        }
    }
}

/// Reasons directory enumeration fails.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DirectoryError<E> {
    /// The directory start cluster belongs to a different validated volume.
    WrongVolume {
        /// Last valid cluster of this table.
        expected_last: u32,
        /// Last valid cluster recorded in the cluster value.
        cluster_last: u32,
    },
    /// The validated volume has no root directory for its variant.
    RootUnavailable {
        /// The volume variant.
        variant: FatVariant,
    },
    /// A fixed-root or cluster-data region extends beyond the volume or view.
    RegionOutsideVolume {
        /// First partition-relative sector of the region.
        first_sector: u64,
        /// Region size in sectors.
        sectors: u64,
        /// Declared volume size in sectors.
        total_sectors: u64,
    },
    /// The directory cluster chain is invalid.
    Chain(ChainError<E>),
    /// The chain ended before the validated length during the data pass.
    ChainLengthMismatch {
        /// Chain length validated before reading data.
        expected: u64,
        /// Clusters visited before the chain ended.
        visited: u64,
    },
    /// A directory data sector could not be read.
    Read {
        /// Partition-relative sector requested.
        sector: u64,
        /// Reader and partition error with both LBAs.
        error: FatTableReadError<E>,
    },
    /// One directory slot is malformed.
    Entry {
        /// Zero-based slot index across the directory.
        entry: u64,
        /// The entry error.
        error: DirectoryEntryError,
    },
    /// A long-name sequence is malformed or orphaned.
    LongName {
        /// Slot index of the first long-name entry in the sequence.
        start: u64,
        /// Slot index where the problem was found.
        entry: u64,
        /// The long-name error.
        error: LongNameError,
    },
    /// A checked directory offset or sector calculation overflowed.
    ArithmeticOverflow,
}

impl<E> DirectoryError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::WrongVolume { .. } => "the directory cluster belongs to a different FAT volume",
            Self::RootUnavailable { .. } => "the validated volume has no root directory",
            Self::RegionOutsideVolume { .. } => "a directory region extends beyond the volume",
            Self::Chain(_) => "the directory cluster chain is invalid",
            Self::ChainLengthMismatch { .. } => {
                "the directory chain ended before its validated length"
            }
            Self::Read { .. } => "a directory sector could not be read",
            Self::Entry { .. } => "a directory entry is malformed",
            Self::LongName { .. } => "a long-name sequence is malformed",
            Self::ArithmeticOverflow => "a directory offset calculation overflowed",
        }
    }
}

/// Computes the FAT long-name checksum for one stored eleven-byte short name.
///
/// Pass the bytes exactly as they appear in the short entry, including the
/// `0x05` first-byte escape. The sum rotates right one bit and adds each byte.
pub const fn long_name_checksum(stored_name: &[u8; 11]) -> u8 {
    let mut sum = 0u8;
    let mut index = 0usize;

    while index < stored_name.len() {
        sum = sum.rotate_right(1).wrapping_add(stored_name[index]);
        index += 1;
    }

    sum
}

enum SlotOutcome {
    Continue,
    Stop,
    VisitorStop,
}

/// Receives validated directory slots until the visitor asks to stop.
trait SlotVisitor {
    /// Returns false to stop enumeration after this slot.
    fn visit<'slot>(&mut self, slot: DirectorySlot<'slot>) -> bool;
}

/// Adapts a plain enumeration callback that never stops early.
struct KeepGoing<'v, F> {
    visitor: &'v mut F,
}

impl<F> SlotVisitor for KeepGoing<'_, F>
where
    F: for<'slot> FnMut(DirectorySlot<'slot>),
{
    fn visit<'slot>(&mut self, slot: DirectorySlot<'slot>) -> bool {
        (self.visitor)(slot);
        true
    }
}

/// Skips entries before `start_entry`, forwards later entries to a bounded
/// visitor, and records where a stopped walk resumes.
///
/// A visitor returning false does not consume that entry: `next_entry` stays
/// at its ordinal so the next page starts with it.
struct PagedVisitor<'v, F> {
    start_entry: u64,
    last_consumed: u64,
    stopped: bool,
    visitor: &'v mut F,
}

impl<F> SlotVisitor for PagedVisitor<'_, F>
where
    F: for<'slot> FnMut(DirectorySlot<'slot>) -> bool,
{
    fn visit<'slot>(&mut self, slot: DirectorySlot<'slot>) -> bool {
        if self.last_consumed < self.start_entry {
            self.last_consumed += 1;
            return true;
        }
        let consumed = self.last_consumed;
        if (self.visitor)(slot) {
            self.last_consumed = consumed + 1;
            true
        } else {
            self.stopped = true;
            false
        }
    }
}

/// Captures the first entry accepted by a lookup predicate.
struct Lookup<'v, F> {
    predicate: &'v mut F,
    found: Option<DirectoryEntry>,
}

impl<F> SlotVisitor for Lookup<'_, F>
where
    F: for<'slot> FnMut(DirectorySlot<'slot>) -> bool,
{
    fn visit<'slot>(&mut self, slot: DirectorySlot<'slot>) -> bool {
        if (self.predicate)(slot) {
            self.found = Some(*slot.entry());
            false
        } else {
            true
        }
    }
}

/// One directory traversal with its summary and long-name state.
struct DirectoryParser {
    summary: DirectorySummary,
    lfn: LfnState,
}

impl DirectoryParser {
    const fn new() -> Self {
        Self {
            summary: DirectorySummary::new(),
            lfn: LfnState::new(),
        }
    }

    fn process<E, V>(
        &mut self,
        bytes: &[u8],
        last_cluster: u32,
        entry_index: u64,
        visitor: &mut V,
    ) -> Result<SlotOutcome, DirectoryError<E>>
    where
        V: SlotVisitor,
    {
        let first_byte = bytes[0];

        if first_byte == 0x00 {
            if self.lfn.active {
                return Err(self
                    .lfn
                    .error(entry_index, LongNameError::MissingShortEntry));
            }

            return Ok(SlotOutcome::Stop);
        }

        if first_byte == 0xe5 {
            self.summary.skipped += 1;

            if self.lfn.active {
                return Err(self
                    .lfn
                    .error(entry_index, LongNameError::InterruptedByDeleted));
            }

            return Ok(SlotOutcome::Continue);
        }

        let attributes = bytes[11];

        if attributes & ATTR_LONG_NAME_MASK == ATTR_LONG_NAME {
            self.summary.skipped += 1;

            let result = if self.lfn.active {
                self.lfn.push(bytes)
            } else {
                self.lfn.begin(bytes, entry_index)
            };

            return match result {
                Ok(()) => Ok(SlotOutcome::Continue),
                Err(error) => Err(self.lfn.error(entry_index, error)),
            };
        }

        // Reserved bits are invalid even on a volume-label slot; check them
        // before skipping volume labels so malformed metadata is never hidden.
        if attributes & ATTR_RESERVED != 0 {
            return Err(DirectoryError::Entry {
                entry: entry_index,
                error: DirectoryEntryError::InvalidAttributes { attributes },
            });
        }

        if attributes & ATTR_VOLUME_ID != 0 {
            self.summary.skipped += 1;

            if self.lfn.active {
                return Err(self
                    .lfn
                    .error(entry_index, LongNameError::InterruptedByVolumeLabel));
            }

            return Ok(SlotOutcome::Continue);
        }

        let mut stored_name = [0u8; 11];
        stored_name.copy_from_slice(&bytes[..11]);

        if let Err(error) = validate_short_name(&stored_name) {
            return Err(DirectoryError::Entry {
                entry: entry_index,
                error,
            });
        }

        if is_dot_name(&stored_name) && attributes & ATTR_DIRECTORY == 0 {
            return Err(DirectoryError::Entry {
                entry: entry_index,
                error: DirectoryEntryError::DotNameWithoutDirectory,
            });
        }

        let high = u32::from(u16::from_le_bytes([bytes[20], bytes[21]]));
        let low = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]));
        let cluster_number = (high << 16) | low;
        let first_cluster = if cluster_number == 0 {
            None
        } else if cluster_number < 2 || cluster_number > last_cluster {
            return Err(DirectoryError::Entry {
                entry: entry_index,
                error: DirectoryEntryError::InvalidFirstCluster {
                    value: cluster_number,
                    last: last_cluster,
                },
            });
        } else {
            Some(Cluster {
                number: cluster_number,
                last: last_cluster,
            })
        };

        let file_size = u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);

        if attributes & ATTR_DIRECTORY != 0 && file_size != 0 {
            return Err(DirectoryError::Entry {
                entry: entry_index,
                error: DirectoryEntryError::NonZeroDirectorySize { size: file_size },
            });
        }

        if file_size != 0 && first_cluster.is_none() {
            return Err(DirectoryError::Entry {
                entry: entry_index,
                error: DirectoryEntryError::FileSizeWithoutCluster { size: file_size },
            });
        }

        if attributes & ATTR_DIRECTORY != 0
            && first_cluster.is_none()
            && !is_parent_dot_name(&stored_name)
        {
            return Err(DirectoryError::Entry {
                entry: entry_index,
                error: DirectoryEntryError::DirectoryWithoutCluster,
            });
        }

        let mut name_bytes = stored_name;

        if name_bytes[0] == SHORT_NAME_ESCAPE {
            name_bytes[0] = SHORT_NAME_ESCAPED;
        }

        let entry = DirectoryEntry {
            name: ShortName { bytes: name_bytes },
            attributes,
            first_cluster,
            file_size,
        };

        let long_name = if self.lfn.active {
            let start = self.lfn.start;

            match self.lfn.finish(&stored_name) {
                Ok(length) => Some(LongName {
                    units: &self.lfn.units[..length],
                }),
                Err(error) => {
                    return Err(DirectoryError::LongName {
                        start,
                        entry: entry_index,
                        error,
                    });
                }
            }
        } else {
            None
        };

        self.summary.entries += 1;

        if long_name.is_some() {
            self.summary.long_names += 1;
        }

        if visitor.visit(DirectorySlot { entry, long_name }) {
            Ok(SlotOutcome::Continue)
        } else {
            Ok(SlotOutcome::VisitorStop)
        }
    }
}

/// Bounded long-name sequence state.
struct LfnState {
    units: [u16; LONG_NAME_BUFFER_UNITS],
    assembled: usize,
    next_ordinal: u8,
    checksum: u8,
    start: u64,
    active: bool,
}

impl LfnState {
    const fn new() -> Self {
        Self {
            units: [0u16; LONG_NAME_BUFFER_UNITS],
            assembled: 0,
            next_ordinal: 0,
            checksum: 0,
            start: 0,
            active: false,
        }
    }

    fn error<E>(&self, entry: u64, error: LongNameError) -> DirectoryError<E> {
        DirectoryError::LongName {
            start: self.start,
            entry,
            error,
        }
    }

    fn begin(&mut self, bytes: &[u8], entry_index: u64) -> Result<(), LongNameError> {
        self.start = entry_index;

        let ordinal_byte = bytes[0];

        validate_lfn_fields(bytes)?;

        if ordinal_byte & LFN_ORDINAL_RESERVED != 0 {
            return Err(LongNameError::ReservedOrdinalBits { raw: ordinal_byte });
        }

        let ordinal = ordinal_byte & 0x1f;
        let last = ordinal_byte & 0x40 != 0;

        if ordinal == 0 || ordinal > MAX_LONG_NAME_ENTRIES {
            return Err(LongNameError::InvalidOrdinal { ordinal });
        }

        if !last {
            return Err(LongNameError::MissingLastEntry { ordinal });
        }

        self.active = true;
        self.checksum = bytes[13];
        self.next_ordinal = ordinal - 1;
        self.assembled = usize::from(ordinal) * LONG_NAME_UNITS_PER_ENTRY;
        self.store(ordinal, bytes);

        Ok(())
    }

    fn push(&mut self, bytes: &[u8]) -> Result<(), LongNameError> {
        let ordinal_byte = bytes[0];

        validate_lfn_fields(bytes)?;

        if ordinal_byte & LFN_ORDINAL_RESERVED != 0 {
            return Err(LongNameError::ReservedOrdinalBits { raw: ordinal_byte });
        }

        let ordinal = ordinal_byte & 0x1f;
        let last = ordinal_byte & 0x40 != 0;

        if last {
            return Err(LongNameError::DuplicateLastEntry { ordinal });
        }

        if ordinal == 0 || ordinal > MAX_LONG_NAME_ENTRIES {
            return Err(LongNameError::InvalidOrdinal { ordinal });
        }

        if self.next_ordinal == 0 {
            return Err(LongNameError::ExcessEntry { ordinal });
        }

        if ordinal != self.next_ordinal {
            return Err(LongNameError::OutOfOrderOrdinal {
                expected: self.next_ordinal,
                found: ordinal,
            });
        }

        if bytes[13] != self.checksum {
            return Err(LongNameError::ChecksumMismatch {
                expected: self.checksum,
                found: bytes[13],
            });
        }

        self.store(ordinal, bytes);
        self.next_ordinal -= 1;

        Ok(())
    }

    fn store(&mut self, ordinal: u8, bytes: &[u8]) {
        let base = (usize::from(ordinal) - 1) * LONG_NAME_UNITS_PER_ENTRY;
        self.units[base..base + LONG_NAME_UNITS_PER_ENTRY].copy_from_slice(&slot_units(bytes));
    }

    fn finish(&mut self, stored_name: &[u8; 11]) -> Result<usize, LongNameError> {
        if self.next_ordinal != 0 {
            return Err(LongNameError::IncompleteSequence {
                missing: self.next_ordinal,
            });
        }

        let expected = long_name_checksum(stored_name);

        if expected != self.checksum {
            return Err(LongNameError::ChecksumMismatch {
                expected,
                found: self.checksum,
            });
        }

        let assembled = self.assembled;
        let length = name_length(&self.units[..assembled])?;

        self.active = false;
        self.assembled = 0;
        self.next_ordinal = 0;

        Ok(length)
    }
}

impl<'a, D: BlockDevice> FatTable<'a, D> {
    /// Enumerates the root directory of the validated volume.
    ///
    /// FAT12 and FAT16 use the fixed root region from the validated boot
    /// sector. FAT32 uses the validated root cluster chain. The visitor sees
    /// each valid short entry in directory order; deleted, long-name and
    /// volume-label slots are not reported. Enumeration stops at the first
    /// `0x00` slot.
    ///
    /// Long-name sequences are still validated, so a malformed sequence
    /// returns [`DirectoryError::LongName`] even when the caller does not read
    /// long names. Use
    /// [`Self::enumerate_root_directory_with_long_names`] to receive them.
    ///
    /// The selected FAT copy is the same copy used by this table. No other
    /// FAT copy is read, and no write path exists.
    pub fn enumerate_root_directory<F>(
        &mut self,
        mut visitor: F,
    ) -> Result<DirectorySummary, DirectoryError<D::Error>>
    where
        F: FnMut(&DirectoryEntry),
    {
        self.enumerate_root_directory_with_long_names(|slot| visitor(slot.entry()))
    }

    /// Enumerates the root directory and provides the long name of each entry.
    ///
    /// The visitor receives a [`DirectorySlot`] with the short entry and an
    /// optional borrowed long name. The long-name view is valid only for the
    /// duration of the callback; it is not copied per entry.
    pub fn enumerate_root_directory_with_long_names<F>(
        &mut self,
        visitor: F,
    ) -> Result<DirectorySummary, DirectoryError<D::Error>>
    where
        F: for<'slot> FnMut(DirectorySlot<'slot>),
    {
        let mut visitor = visitor;

        match self.volume.variant() {
            FatVariant::Fat32 => {
                let root = self.root_cluster().ok_or(DirectoryError::RootUnavailable {
                    variant: FatVariant::Fat32,
                })?;
                let mut keep = KeepGoing {
                    visitor: &mut visitor,
                };
                self.walk_chain(root, &mut keep)
            }
            variant => {
                let first_sector = self
                    .volume
                    .first_root_dir_sector()
                    .ok_or(DirectoryError::RootUnavailable { variant })?;
                let sectors = self.volume.root_dir_sectors();
                let entries = u64::from(self.volume.root_entry_count());

                if sectors == 0 || entries == 0 {
                    return Err(DirectoryError::RootUnavailable { variant });
                }

                let mut keep = KeepGoing {
                    visitor: &mut visitor,
                };
                self.walk_fixed(first_sector, sectors, entries, &mut keep)
            }
        }
    }

    /// Enumerates the root directory with a resumable ordinal cursor.
    ///
    /// Entries before `start_entry` are validated and skipped without calling
    /// the visitor. The visitor returns true to continue or false to stop
    /// before consuming the current entry; the returned [`DirectoryPage`]
    /// records the resume ordinal.
    pub fn enumerate_root_directory_from_with_long_names<F>(
        &mut self,
        start_entry: u64,
        visitor: F,
    ) -> Result<DirectoryPage, DirectoryError<D::Error>>
    where
        F: for<'slot> FnMut(DirectorySlot<'slot>) -> bool,
    {
        let mut visitor = visitor;
        let mut paged = PagedVisitor {
            start_entry,
            last_consumed: 0,
            stopped: false,
            visitor: &mut visitor,
        };
        let summary = match self.volume.variant() {
            FatVariant::Fat32 => {
                let root = self.root_cluster().ok_or(DirectoryError::RootUnavailable {
                    variant: FatVariant::Fat32,
                })?;
                self.walk_chain(root, &mut paged)?
            }
            variant => {
                let first_sector = self
                    .volume
                    .first_root_dir_sector()
                    .ok_or(DirectoryError::RootUnavailable { variant })?;
                let sectors = self.volume.root_dir_sectors();
                let entries = u64::from(self.volume.root_entry_count());
                if sectors == 0 || entries == 0 {
                    return Err(DirectoryError::RootUnavailable { variant });
                }
                self.walk_fixed(first_sector, sectors, entries, &mut paged)?
            }
        };
        Ok(DirectoryPage {
            summary,
            next_entry: paged.last_consumed,
            more: paged.stopped,
        })
    }

    /// Enumerates a cluster-chain directory with a resumable ordinal cursor.
    pub fn enumerate_cluster_directory_from_with_long_names<F>(
        &mut self,
        start: Cluster,
        start_entry: u64,
        visitor: F,
    ) -> Result<DirectoryPage, DirectoryError<D::Error>>
    where
        F: for<'slot> FnMut(DirectorySlot<'slot>) -> bool,
    {
        if start.last != self.last_cluster {
            return Err(DirectoryError::WrongVolume {
                expected_last: self.last_cluster,
                cluster_last: start.last,
            });
        }
        let mut visitor = visitor;
        let mut paged = PagedVisitor {
            start_entry,
            last_consumed: 0,
            stopped: false,
            visitor: &mut visitor,
        };
        let summary = self.walk_chain(start, &mut paged)?;
        Ok(DirectoryPage {
            summary,
            next_entry: paged.last_consumed,
            more: paged.stopped,
        })
    }

    /// Enumerates a directory stored in the cluster chain that starts at
    /// `start`.
    ///
    /// The cluster must belong to this table's validated volume. The complete
    /// chain is validated before any directory data is read, so a free,
    /// reserved, bad, out-of-range or cyclic chain fails with a
    /// [`ChainError`] wrapped in [`DirectoryError::Chain`]. Entries are read
    /// from the selected FAT copy and the bounded partition view only.
    pub fn enumerate_cluster_directory<F>(
        &mut self,
        start: Cluster,
        mut visitor: F,
    ) -> Result<DirectorySummary, DirectoryError<D::Error>>
    where
        F: FnMut(&DirectoryEntry),
    {
        self.enumerate_cluster_directory_with_long_names(start, |slot| visitor(slot.entry()))
    }

    /// Enumerates a cluster-chain directory and provides long names.
    ///
    /// The visitor receives a [`DirectorySlot`] with the short entry and an
    /// optional borrowed long name, valid only for the callback.
    pub fn enumerate_cluster_directory_with_long_names<F>(
        &mut self,
        start: Cluster,
        visitor: F,
    ) -> Result<DirectorySummary, DirectoryError<D::Error>>
    where
        F: for<'slot> FnMut(DirectorySlot<'slot>),
    {
        let mut visitor = visitor;

        if start.last != self.last_cluster {
            return Err(DirectoryError::WrongVolume {
                expected_last: self.last_cluster,
                cluster_last: start.last,
            });
        }

        let mut keep = KeepGoing {
            visitor: &mut visitor,
        };
        self.walk_chain(start, &mut keep)
    }

    fn walk_fixed<V>(
        &mut self,
        first_sector: u64,
        sectors: u64,
        entries: u64,
        visitor: &mut V,
    ) -> Result<DirectorySummary, DirectoryError<D::Error>>
    where
        V: SlotVisitor,
    {
        let block_size = self.volume.bytes_per_sector() as usize;
        let end_sector = first_sector
            .checked_add(sectors)
            .ok_or(DirectoryError::ArithmeticOverflow)?;
        let view_blocks = self.view.geometry().block_count();

        if end_sector > self.volume.total_sectors() || end_sector > view_blocks {
            return Err(DirectoryError::RegionOutsideVolume {
                first_sector,
                sectors,
                total_sectors: self.volume.total_sectors(),
            });
        }

        let slots_per_sector = block_size / DIRECTORY_ENTRY_BYTES;
        let mut parser = DirectoryParser::new();
        let mut entry_index = 0u64;
        let mut buffer = BlockBuffer([0u8; MAX_BLOCK_SIZE]);

        for sector_offset in 0..sectors {
            let sector = first_sector
                .checked_add(sector_offset)
                .ok_or(DirectoryError::ArithmeticOverflow)?;
            self.read_directory_sector(sector, &mut buffer.0[..block_size])?;

            for slot in 0..slots_per_sector {
                if entry_index >= entries {
                    return finish_fixed(parser, entry_index);
                }

                let start = slot * DIRECTORY_ENTRY_BYTES;
                let bytes = &buffer.0[start..start + DIRECTORY_ENTRY_BYTES];

                match parser.process::<D::Error, V>(
                    bytes,
                    self.last_cluster,
                    entry_index,
                    visitor,
                )? {
                    SlotOutcome::Continue => entry_index += 1,
                    SlotOutcome::Stop => {
                        parser.summary.terminator_found = true;
                        return Ok(parser.summary);
                    }
                    SlotOutcome::VisitorStop => return finish_fixed(parser, entry_index),
                }
            }
        }

        finish_fixed(parser, entry_index)
    }

    fn walk_chain<V>(
        &mut self,
        start: Cluster,
        visitor: &mut V,
    ) -> Result<DirectorySummary, DirectoryError<D::Error>>
    where
        V: SlotVisitor,
    {
        let chain = self.validate_chain(start).map_err(DirectoryError::Chain)?;
        let expected_clusters = chain.length();
        let block_size = self.volume.bytes_per_sector() as usize;
        let sectors_per_cluster = u64::from(self.volume.sectors_per_cluster());
        let slots_per_sector = block_size / DIRECTORY_ENTRY_BYTES;
        let view_blocks = self.view.geometry().block_count();
        let mut parser = DirectoryParser::new();
        let mut entry_index = 0u64;
        let mut clusters_visited = 0u64;
        let mut current = start;
        let mut buffer = BlockBuffer([0u8; MAX_BLOCK_SIZE]);

        loop {
            if clusters_visited >= expected_clusters {
                return Err(DirectoryError::ChainLengthMismatch {
                    expected: expected_clusters,
                    visited: clusters_visited,
                });
            }

            let cluster_offset = u64::from(current.number() - 2)
                .checked_mul(sectors_per_cluster)
                .ok_or(DirectoryError::ArithmeticOverflow)?;
            let first_sector = self
                .volume
                .first_data_sector()
                .checked_add(cluster_offset)
                .ok_or(DirectoryError::ArithmeticOverflow)?;
            let end_sector = first_sector
                .checked_add(sectors_per_cluster)
                .ok_or(DirectoryError::ArithmeticOverflow)?;

            if end_sector > self.volume.total_sectors() || end_sector > view_blocks {
                return Err(DirectoryError::RegionOutsideVolume {
                    first_sector,
                    sectors: sectors_per_cluster,
                    total_sectors: self.volume.total_sectors(),
                });
            }

            parser.summary.clusters += 1;
            clusters_visited += 1;

            for sector_offset in 0..sectors_per_cluster {
                let sector = first_sector
                    .checked_add(sector_offset)
                    .ok_or(DirectoryError::ArithmeticOverflow)?;
                self.read_directory_sector(sector, &mut buffer.0[..block_size])?;

                for slot in 0..slots_per_sector {
                    let start = slot * DIRECTORY_ENTRY_BYTES;
                    let bytes = &buffer.0[start..start + DIRECTORY_ENTRY_BYTES];

                    match parser.process::<D::Error, V>(
                        bytes,
                        self.last_cluster,
                        entry_index,
                        visitor,
                    )? {
                        SlotOutcome::Continue => entry_index += 1,
                        SlotOutcome::Stop => {
                            parser.summary.terminator_found = true;
                            return Ok(parser.summary);
                        }
                        SlotOutcome::VisitorStop => return finish_fixed(parser, entry_index),
                    }
                }
            }

            if clusters_visited == expected_clusters {
                return finish_fixed(parser, entry_index);
            }

            let entry = self
                .read_entry(current)
                .map_err(|error| DirectoryError::Chain(ChainError::Entry(error)))?;
            let next = match entry.kind() {
                FatEntryKind::NextCluster => entry.next_cluster(),
                _ => None,
            };

            current = match next {
                Some(cluster) if cluster.last == self.last_cluster => cluster,
                _ => {
                    return Err(DirectoryError::ChainLengthMismatch {
                        expected: expected_clusters,
                        visited: clusters_visited,
                    });
                }
            };
        }
    }

    /// Finds the first root entry accepted by `predicate`.
    ///
    /// The walk stops at the matching entry, so directory sectors after it
    /// are not read. Validation of all directory data before the match is
    /// unchanged from normal enumeration.
    pub(super) fn lookup_root_entry<F>(
        &mut self,
        mut predicate: F,
    ) -> Result<Option<DirectoryEntry>, DirectoryError<D::Error>>
    where
        F: for<'slot> FnMut(DirectorySlot<'slot>) -> bool,
    {
        let mut lookup = Lookup {
            predicate: &mut predicate,
            found: None,
        };

        match self.volume.variant() {
            FatVariant::Fat32 => {
                let root = self.root_cluster().ok_or(DirectoryError::RootUnavailable {
                    variant: FatVariant::Fat32,
                })?;
                self.walk_chain(root, &mut lookup)?;
            }
            variant => {
                let first_sector = self
                    .volume
                    .first_root_dir_sector()
                    .ok_or(DirectoryError::RootUnavailable { variant })?;
                let sectors = self.volume.root_dir_sectors();
                let entries = u64::from(self.volume.root_entry_count());

                if sectors == 0 || entries == 0 {
                    return Err(DirectoryError::RootUnavailable { variant });
                }

                self.walk_fixed(first_sector, sectors, entries, &mut lookup)?;
            }
        }

        Ok(lookup.found)
    }

    /// Finds the first entry accepted by `predicate` in a cluster directory.
    ///
    /// The complete directory chain is validated before data is read. The
    /// walk stops at the matching entry, so later directory sectors are not
    /// read.
    pub(super) fn lookup_cluster_entry<F>(
        &mut self,
        start: Cluster,
        mut predicate: F,
    ) -> Result<Option<DirectoryEntry>, DirectoryError<D::Error>>
    where
        F: for<'slot> FnMut(DirectorySlot<'slot>) -> bool,
    {
        if start.last != self.last_cluster {
            return Err(DirectoryError::WrongVolume {
                expected_last: self.last_cluster,
                cluster_last: start.last,
            });
        }

        let mut lookup = Lookup {
            predicate: &mut predicate,
            found: None,
        };
        self.walk_chain(start, &mut lookup)?;
        Ok(lookup.found)
    }

    fn read_directory_sector(
        &mut self,
        sector: u64,
        buffer: &mut [u8],
    ) -> Result<(), DirectoryError<D::Error>> {
        let mut reader = BlockReader::new(ViewDevice {
            view: &mut *self.view,
        });

        reader
            .read_blocks(sector, buffer)
            .map_err(|error| DirectoryError::Read { sector, error })
    }
}

fn finish_fixed<E>(
    parser: DirectoryParser,
    entry_index: u64,
) -> Result<DirectorySummary, DirectoryError<E>> {
    if parser.lfn.active {
        return Err(parser
            .lfn
            .error(entry_index, LongNameError::MissingShortEntry));
    }

    Ok(parser.summary)
}

fn validate_lfn_fields(bytes: &[u8]) -> Result<(), LongNameError> {
    let attributes = bytes[11];

    if attributes != ATTR_LONG_NAME {
        return Err(LongNameError::InvalidAttributes { attributes });
    }

    if bytes[12] != 0 {
        return Err(LongNameError::NonZeroType { value: bytes[12] });
    }

    let cluster = u16::from_le_bytes([bytes[26], bytes[27]]);

    if cluster != 0 {
        return Err(LongNameError::NonZeroFirstCluster { value: cluster });
    }

    Ok(())
}

fn slot_units(bytes: &[u8]) -> [u16; LONG_NAME_UNITS_PER_ENTRY] {
    let mut units = [0u16; LONG_NAME_UNITS_PER_ENTRY];
    let mut index = 0usize;

    while index < LONG_NAME_OFFSETS.len() {
        let offset = LONG_NAME_OFFSETS[index];
        units[index] = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
        index += 1;
    }

    units
}

fn name_length(units: &[u16]) -> Result<usize, LongNameError> {
    let mut length = 0usize;

    while length < units.len() {
        let unit = units[length];

        if unit == 0x0000 {
            let mut index = length + 1;

            while index < units.len() {
                if units[index] != 0xffff {
                    return Err(LongNameError::InvalidPadding { index });
                }

                index += 1;
            }

            break;
        }

        if unit == 0xffff {
            return Err(LongNameError::MissingTerminator { index: length });
        }

        length += 1;
    }

    if length == 0 {
        return Err(LongNameError::EmptyName);
    }

    if length > MAX_LONG_NAME_UNITS {
        return Err(LongNameError::NameTooLong { units: length });
    }

    validate_surrogates(&units[..length])?;

    Ok(length)
}

fn validate_surrogates(units: &[u16]) -> Result<(), LongNameError> {
    let mut index = 0usize;

    while index < units.len() {
        let unit = units[index];

        if (0xd800..=0xdbff).contains(&unit) {
            if index + 1 >= units.len() || !(0xdc00..=0xdfff).contains(&units[index + 1]) {
                return Err(LongNameError::InvalidUtf16 { index });
            }

            index += 2;
        } else if (0xdc00..=0xdfff).contains(&unit) {
            return Err(LongNameError::InvalidUtf16 { index });
        } else {
            index += 1;
        }
    }

    Ok(())
}

fn validate_short_name(stored_name: &[u8; 11]) -> Result<(), DirectoryEntryError> {
    if is_dot_name(stored_name) {
        return Ok(());
    }

    if stored_name[..SHORT_NAME_BASE_BYTES]
        .iter()
        .all(|byte| *byte == b' ')
    {
        return Err(DirectoryEntryError::EmptyShortName);
    }

    if let Some(offset) = stored_name.iter().position(|byte| *byte == b'.') {
        return Err(DirectoryEntryError::InvalidShortNameCharacter { offset, byte: b'.' });
    }

    validate_short_field(&stored_name[..SHORT_NAME_BASE_BYTES], 0, true)?;
    validate_short_field(
        &stored_name[SHORT_NAME_BASE_BYTES..],
        SHORT_NAME_BASE_BYTES,
        false,
    )
}

fn validate_short_field(
    field: &[u8],
    offset_base: usize,
    allow_first_byte_escape: bool,
) -> Result<(), DirectoryEntryError> {
    let mut padding: Option<usize> = None;

    for (index, byte) in field.iter().enumerate() {
        let offset = offset_base + index;
        let escaped = allow_first_byte_escape && index == 0 && *byte == SHORT_NAME_ESCAPE;

        if *byte == b' ' {
            if padding.is_none() {
                padding = Some(offset);
            }

            continue;
        }

        if let Some(space) = padding {
            return Err(DirectoryEntryError::InvalidShortNamePadding { offset: space });
        }

        if !escaped && !is_valid_short_name_byte(*byte) {
            return Err(DirectoryEntryError::InvalidShortNameCharacter {
                offset,
                byte: *byte,
            });
        }
    }

    Ok(())
}

/// Returns true for bytes that FAT allows in a short name.
///
/// Besides ASCII letters and digits, FAT permits these symbols and any byte
/// from `0x80` to `0xFF` for OEM character sets. Lowercase letters are kept
/// unchanged: some tools store them, and rejecting them would discard valid
/// on-disk OEM names. Spaces and dots are checked by the caller.
const fn is_valid_short_name_byte(byte: u8) -> bool {
    byte >= 0x80
        || byte.is_ascii_uppercase()
        || byte.is_ascii_lowercase()
        || byte.is_ascii_digit()
        || matches!(
            byte,
            b'$' | b'%'
                | b'\''
                | b'-'
                | b'_'
                | b'@'
                | b'~'
                | b'`'
                | b'!'
                | b'('
                | b')'
                | b'{'
                | b'}'
                | b'^'
                | b'#'
                | b'&'
        )
}

fn is_dot_name(name: &[u8; 11]) -> bool {
    if name[0] != b'.' {
        return false;
    }

    let dots = if name[1] == b'.' { 2 } else { 1 };

    name[dots..].iter().all(|byte| *byte == b' ')
}

fn is_parent_dot_name(name: &[u8; 11]) -> bool {
    name[0] == b'.' && name[1] == b'.' && name[2..].iter().all(|byte| *byte == b' ')
}

fn trim_trailing_spaces(bytes: &[u8]) -> &[u8] {
    let mut end = bytes.len();

    while end > 0 && bytes[end - 1] == b' ' {
        end -= 1;
    }

    &bytes[..end]
}
