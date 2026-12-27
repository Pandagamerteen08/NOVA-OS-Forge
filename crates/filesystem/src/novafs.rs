//! Native NOVA copy-on-write filesystem (working name NovaFS).
//!
//! The filesystem uses 4 KiB blocks over a bounded [`BlockDevice`] transport.
//! Two superblock slots hold generation numbers and checksums. Metadata is
//! stored in immutable, checksummed tree nodes; every change writes new nodes
//! and data blocks in free space, flushes the device, then switches the root
//! by writing and flushing the alternate superblock. An interrupted or torn
//! update leaves the previous superblock slot valid.
//!
//! Mounting validates both superblock slots and the active root node. A
//! metadata failure mounts read-only in [`MountState::ReadOnlyCorrupt`]; it is
//! never repaired or zeroed automatically. The module is `no_std`, allocates
//! nothing, uses no `unsafe`, and bounds every name, path, file, directory and
//! block index with checked arithmetic.

#![allow(clippy::too_many_arguments)]

use core::str;

/// Size of one NovaFS block in bytes.
pub const BLOCK_SIZE: usize = 4096;
/// Maximum device size accepted by the in-memory block bitmap.
pub const MAX_DEVICE_BLOCKS: u32 = 4096;
/// Smallest device accepted by [`NovaFs::format`].
pub const MIN_DEVICE_BLOCKS: u32 = 8;
/// Maximum UTF-8 bytes in one path component, excluding the NUL terminator.
pub const MAX_NAME_BYTES: usize = 63;
/// Maximum stored bytes in one path string.
pub const MAX_PATH_BYTES: usize = 240;
/// Maximum directory nesting components accepted by this bounded model.
pub const MAX_PATH_COMPONENTS: usize = 8;
/// Maximum directory entries in one directory node.
pub const MAX_DIR_ENTRIES: usize = 16;
/// Maximum data blocks in one file (128 KiB).
pub const MAX_FILE_BLOCKS: usize = 32;
/// Maximum file size in bytes.
pub const MAX_FILE_BYTES: u64 = (MAX_FILE_BLOCKS * BLOCK_SIZE) as u64;

const SUPERBLOCK_MAGIC: [u8; 8] = *b"NOVAFS01";
const SUPERBLOCK_VERSION: u32 = 1;
const NODE_MAGIC: [u8; 4] = *b"NOD1";
const NODE_VERSION: u16 = 2;
const NODE_VERSION_V1: u16 = 1;
const NODE_CHECKSUM_OFFSET: usize = 8;
const DIR_HEADER_LEN: usize = 56;
const DIR_ENTRY_SIZE: usize = 80;
const FILE_BLOCKS_OFFSET: usize = 64;
const FILE_CHECKSUM_OFFSET: usize = 192;
const SUPERBLOCK_CHECKSUM_OFFSET: usize = 20;

/// A transport error for one block device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockError {
    /// The transport failed.
    Io,
    /// The block index is outside the device.
    OutOfRange,
    /// The device is read-only.
    ReadOnly,
}

/// Bounded block transport used by [`NovaFs`].
///
/// Implementations must reject an index where `index >= block_count()`.
/// `flush` must make earlier writes durable before it returns.
pub trait BlockDevice {
    /// Number of 4 KiB blocks on the device.
    fn block_count(&self) -> u32;
    /// Reads one complete 4 KiB block.
    fn read_block(&mut self, index: u32, out: &mut [u8; BLOCK_SIZE]) -> Result<(), BlockError>;
    /// Writes one complete 4 KiB block.
    fn write_block(&mut self, index: u32, data: &[u8; BLOCK_SIZE]) -> Result<(), BlockError>;
    /// Flushes earlier writes to stable storage.
    fn flush(&mut self) -> Result<(), BlockError>;
    /// Returns false when the device is read-only.
    fn is_writable(&self) -> bool {
        true
    }
}

/// Filesystem error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FsError {
    /// Transport or bounds failure.
    Io,
    /// The filesystem or device is read-only.
    ReadOnly,
    /// Stored metadata failed checksum or structure validation.
    Corrupt,
    /// The device has no NovaFS superblock magic.
    Unformatted,
    /// Device block count is outside the supported range.
    UnsupportedGeometry,
    /// Path syntax is invalid.
    InvalidPath,
    /// Name is empty, overlong or contains a forbidden character.
    InvalidName,
    /// Name is longer than [`MAX_NAME_BYTES`].
    NameTooLong,
    /// Path has too many components.
    TooDeep,
    /// Target does not exist.
    NotFound,
    /// Target already exists.
    AlreadyExists,
    /// A path component is not a directory.
    NotDirectory,
    /// Target is a directory where a file was required.
    IsDirectory,
    /// Directory is not empty.
    DirectoryNotEmpty,
    /// No free block is available.
    NoSpace,
    /// File size exceeds [`MAX_FILE_BYTES`].
    FileTooLarge,
    /// File or directory already has the maximum allowed entries.
    TooManyEntries,
    /// Caller lacks the required permission.
    PermissionDenied,
    /// Mode has unknown bits.
    InvalidMode,
    /// Generation or inode counter would overflow.
    CounterOverflow,
    /// A block is referenced twice or a tree cycle was found.
    CorruptTree,
}

impl FsError {
    /// Returns a short diagnostic string.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Io => "device input/output error",
            Self::ReadOnly => "filesystem is read-only",
            Self::Corrupt => "filesystem metadata is corrupt",
            Self::Unformatted => "device has no NOVA filesystem",
            Self::UnsupportedGeometry => "device geometry is unsupported",
            Self::InvalidPath => "path syntax is invalid",
            Self::InvalidName => "name is invalid",
            Self::NameTooLong => "name is too long",
            Self::TooDeep => "path is too deep",
            Self::NotFound => "not found",
            Self::AlreadyExists => "already exists",
            Self::NotDirectory => "not a directory",
            Self::IsDirectory => "is a directory",
            Self::DirectoryNotEmpty => "directory is not empty",
            Self::NoSpace => "no free blocks",
            Self::FileTooLarge => "file is too large",
            Self::TooManyEntries => "directory is full",
            Self::PermissionDenied => "permission denied",
            Self::InvalidMode => "mode has invalid bits",
            Self::CounterOverflow => "generation or inode counter overflow",
            Self::CorruptTree => "tree has a duplicate block or cycle",
        }
    }
}

fn map_block_error(error: BlockError) -> FsError {
    match error {
        BlockError::Io => FsError::Io,
        BlockError::OutOfRange => FsError::Io,
        BlockError::ReadOnly => FsError::ReadOnly,
    }
}

/// Local user identity used for permission checks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Credentials {
    /// Numeric user identifier.
    pub uid: u32,
    /// Numeric primary group identifier.
    pub gid: u32,
}

impl Credentials {
    /// Builds credentials for one user and primary group.
    pub const fn new(uid: u32, gid: u32) -> Self {
        Self { uid, gid }
    }
}

/// Permission bits for one owner/group/other class.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Mode(u16);

impl Mode {
    /// Owner read permission.
    pub const OWNER_READ: u16 = 1 << 0;
    /// Owner write permission.
    pub const OWNER_WRITE: u16 = 1 << 1;
    /// Group read permission.
    pub const GROUP_READ: u16 = 1 << 2;
    /// Group write permission.
    pub const GROUP_WRITE: u16 = 1 << 3;
    /// Other read permission.
    pub const OTHER_READ: u16 = 1 << 4;
    /// Other write permission.
    pub const OTHER_WRITE: u16 = 1 << 5;
    /// All defined mode bits.
    pub const ALL: u16 = 0x3f;
    /// Default directory mode: owner read/write, group and other read.
    pub const DEFAULT_DIRECTORY: Self =
        Self(Self::OWNER_READ | Self::OWNER_WRITE | Self::GROUP_READ | Self::OTHER_READ);
    /// Default file mode: owner read/write, other read.
    pub const DEFAULT_FILE: Self = Self(Self::OWNER_READ | Self::OWNER_WRITE | Self::OTHER_READ);

    /// Validates raw mode bits.
    pub const fn from_bits(bits: u16) -> Result<Self, FsError> {
        if bits & !Self::ALL != 0 {
            return Err(FsError::InvalidMode);
        }
        Ok(Self(bits))
    }

    /// Returns the raw mode bits.
    pub const fn bits(self) -> u16 {
        self.0
    }

    /// Returns an owner-only mode with the requested write bit.
    pub const fn owner_only(writable: bool) -> Self {
        let base = Self::OWNER_READ;
        if writable {
            Self(base | Self::OWNER_WRITE)
        } else {
            Self(base)
        }
    }

    const fn has(self, bit: u16) -> bool {
        self.0 & bit != 0
    }

    /// Checks read access for one object. UID 0 receives no bypass.
    pub const fn allows_read(self, creds: Credentials, owner_uid: u32, owner_gid: u32) -> bool {
        if creds.uid == owner_uid {
            self.has(Self::OWNER_READ)
        } else if creds.gid == owner_gid {
            self.has(Self::GROUP_READ)
        } else {
            self.has(Self::OTHER_READ)
        }
    }

    /// Checks write access for one object. UID 0 receives no bypass.
    pub const fn allows_write(self, creds: Credentials, owner_uid: u32, owner_gid: u32) -> bool {
        if creds.uid == owner_uid {
            self.has(Self::OWNER_WRITE)
        } else if creds.gid == owner_gid {
            self.has(Self::GROUP_WRITE)
        } else {
            self.has(Self::OTHER_WRITE)
        }
    }
}

/// Incremental CRC32 (IEEE 802.3, reflected polynomial).
pub(crate) fn crc32_update(crc: u32, bytes: &[u8]) -> u32 {
    let mut current = !crc;
    for &byte in bytes {
        current ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (current & 1).wrapping_neg();
            current = (current >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !current
}

/// Computes CRC32 over a byte slice.
pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    crc32_update(0, bytes)
}

fn checksum_block_zeroing(block: &[u8; BLOCK_SIZE], offset: usize) -> u32 {
    let mut crc = crc32_update(0, &block[..offset]);
    crc = crc32_update(crc, &[0, 0, 0, 0]);
    crc32_update(crc, &block[offset + 4..])
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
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

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

const BITMAP_WORDS: usize = (MAX_DEVICE_BLOCKS as usize) / 64;

struct AllocBitmap {
    bits: [u64; BITMAP_WORDS],
    block_count: u32,
}

impl AllocBitmap {
    fn new(block_count: u32) -> Result<Self, FsError> {
        if !(MIN_DEVICE_BLOCKS..=MAX_DEVICE_BLOCKS).contains(&block_count) {
            return Err(FsError::UnsupportedGeometry);
        }
        let mut bits = [0u64; BITMAP_WORDS];
        bits[0] |= 0b11;
        Ok(Self { bits, block_count })
    }

    fn is_used(&self, block: u32) -> bool {
        let index = block as usize;
        self.bits[index / 64] & (1u64 << (index % 64)) != 0
    }

    fn mark_used(&mut self, block: u32) -> Result<(), FsError> {
        if block < 2 || block >= self.block_count {
            return Err(FsError::Corrupt);
        }
        if self.is_used(block) {
            return Err(FsError::CorruptTree);
        }
        let index = block as usize;
        self.bits[index / 64] |= 1u64 << (index % 64);
        Ok(())
    }

    fn allocate(&mut self) -> Result<u32, FsError> {
        for block in 2..self.block_count {
            if !self.is_used(block) {
                let index = block as usize;
                self.bits[index / 64] |= 1u64 << (index % 64);
                return Ok(block);
            }
        }
        Err(FsError::NoSpace)
    }
}

fn validate_name(name: &str) -> Result<(), FsError> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || name == "." || name == ".." {
        return Err(FsError::InvalidName);
    }
    if bytes.len() > MAX_NAME_BYTES {
        return Err(FsError::NameTooLong);
    }
    for &byte in bytes {
        if byte == 0 || byte == b'/' || byte < 0x20 || byte == 0x7f {
            return Err(FsError::InvalidName);
        }
    }
    Ok(())
}

fn parse_path<'a>(
    path: &'a str,
    parts: &mut [&'a str; MAX_PATH_COMPONENTS],
) -> Result<usize, FsError> {
    if path.is_empty() || path.len() > MAX_PATH_BYTES || path.as_bytes().contains(&0) {
        return Err(FsError::InvalidPath);
    }
    let rest = path.strip_prefix('/').unwrap_or(path);
    if rest.is_empty() {
        return Ok(0);
    }
    if rest.ends_with('/') {
        return Err(FsError::InvalidPath);
    }
    let mut count = 0usize;
    for component in rest.split('/') {
        if component.is_empty() {
            return Err(FsError::InvalidPath);
        }
        validate_name(component)?;
        if count >= MAX_PATH_COMPONENTS {
            return Err(FsError::TooDeep);
        }
        parts[count] = component;
        count += 1;
    }
    Ok(count)
}

/// Validates path syntax without touching a device.
pub(crate) fn validate_path_syntax(path: &str) -> Result<(), FsError> {
    let mut parts = [""; MAX_PATH_COMPONENTS];
    parse_path(path, &mut parts).map(|_| ())
}

/// Kind of one directory entry or tree node.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryKind {
    /// Regular file.
    File,
    /// Directory.
    Directory,
}

/// Mount state reported by [`NovaFs::state`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MountState {
    /// Clean and writable.
    ReadWrite,
    /// Clean but on a read-only device.
    ReadOnly,
    /// Corruption was found; reads fail and no automatic repair occurs.
    ReadOnlyCorrupt,
}

/// Metadata returned by [`NovaFs::stat`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileStat {
    /// Stable inode number.
    pub inode_id: u64,
    /// File or directory kind.
    pub kind: EntryKind,
    /// Owner user identifier.
    pub owner_uid: u32,
    /// Owner primary group identifier.
    pub owner_gid: u32,
    /// Permission bits.
    pub mode: Mode,
    /// Creation time supplied by the caller.
    pub created: u64,
    /// Last modification time supplied by the caller.
    pub modified: u64,
    /// File length in bytes; directory entry count for directories.
    pub size: u64,
}

/// One entry returned by [`NovaFs::list_dir`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirEntryInfo {
    name: [u8; MAX_NAME_BYTES],
    name_len: u8,
    /// Entry kind.
    pub kind: EntryKind,
    /// Stable inode number.
    pub inode_id: u64,
    /// File size in bytes or zero for a directory.
    pub size: u64,
}

impl DirEntryInfo {
    /// Empty placeholder used to initialize fixed caller-owned listing arrays.
    pub const EMPTY: Self = Self {
        name: [0; MAX_NAME_BYTES],
        name_len: 0,
        kind: EntryKind::File,
        inode_id: 0,
        size: 0,
    };

    /// Returns the name bytes.
    pub fn name_bytes(&self) -> &[u8] {
        &self.name[..usize::from(self.name_len)]
    }

    /// Returns the name as UTF-8 text. Names are validated on storage.
    pub fn name_str(&self) -> &str {
        str::from_utf8(self.name_bytes()).unwrap_or("")
    }
}

/// Usage summary for one file or directory subtree.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SubtreeUsage {
    /// Number of regular files.
    pub files: u64,
    /// Number of directories, including the starting directory.
    pub directories: u64,
    /// Total file bytes.
    pub bytes: u64,
}

/// Result of [`NovaFs::verify`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerifyReport {
    /// Number of reachable directories.
    pub directories: u64,
    /// Number of reachable files.
    pub files: u64,
    /// Number of reachable file data blocks.
    pub data_blocks: u64,
    /// Total reachable bytes in files.
    pub total_bytes: u64,
    /// Blocks referenced by the tree, excluding blocks 0 and 1.
    pub referenced_blocks: u64,
    /// Free data blocks in the device.
    pub free_blocks: u64,
}

/// Result of a successful backup restore.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RestoreSummary {
    /// Files written.
    pub restored: u32,
    /// Files skipped because they existed and the policy was Skip.
    pub skipped: u32,
    /// Existing files replaced under the Overwrite policy.
    pub overwritten: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Superblock {
    generation: u64,
    root_block: u32,
    next_inode: u64,
    total_blocks: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SlotRead {
    Valid(Superblock),
    Unformatted,
    Corrupt,
}

fn serialize_superblock(superblock: &Superblock) -> [u8; BLOCK_SIZE] {
    let mut block = [0u8; BLOCK_SIZE];
    block[..8].copy_from_slice(&SUPERBLOCK_MAGIC);
    write_u32(&mut block, 8, SUPERBLOCK_VERSION);
    write_u32(&mut block, 12, BLOCK_SIZE as u32);
    write_u32(&mut block, 16, superblock.total_blocks);
    write_u32(&mut block, 20, 0);
    write_u64(&mut block, 24, superblock.generation);
    write_u32(&mut block, 32, superblock.root_block);
    write_u32(&mut block, 36, 0);
    write_u64(&mut block, 40, superblock.next_inode);
    let checksum = checksum_block_zeroing(&block, SUPERBLOCK_CHECKSUM_OFFSET);
    write_u32(&mut block, SUPERBLOCK_CHECKSUM_OFFSET, checksum);
    block
}

fn parse_superblock(block: &[u8; BLOCK_SIZE], expected_blocks: u32) -> SlotRead {
    if block[..8] != SUPERBLOCK_MAGIC {
        return SlotRead::Unformatted;
    }
    let stored = read_u32(block, SUPERBLOCK_CHECKSUM_OFFSET);
    if checksum_block_zeroing(block, SUPERBLOCK_CHECKSUM_OFFSET) != stored {
        return SlotRead::Corrupt;
    }
    if read_u32(block, 8) != SUPERBLOCK_VERSION
        || read_u32(block, 12) != BLOCK_SIZE as u32
        || read_u32(block, 16) != expected_blocks
    {
        return SlotRead::Corrupt;
    }
    let generation = read_u64(block, 24);
    let root_block = read_u32(block, 32);
    let next_inode = read_u64(block, 40);
    if generation == 0
        || root_block < 2
        || root_block >= expected_blocks
        || next_inode < 2
        || read_u32(block, 36) != 0
    {
        return SlotRead::Corrupt;
    }
    SlotRead::Valid(Superblock {
        generation,
        root_block,
        next_inode,
        total_blocks: expected_blocks,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DirEntry {
    name: [u8; MAX_NAME_BYTES],
    name_len: u8,
    kind: EntryKind,
    child_block: u32,
    inode_id: u64,
}

impl DirEntry {
    fn new(name: &str, kind: EntryKind, child_block: u32, inode_id: u64) -> Result<Self, FsError> {
        validate_name(name)?;
        let mut bytes = [0u8; MAX_NAME_BYTES];
        let source = name.as_bytes();
        bytes[..source.len()].copy_from_slice(source);
        Ok(Self {
            name: bytes,
            name_len: source.len() as u8,
            kind,
            child_block,
            inode_id,
        })
    }

    fn name_bytes(&self) -> &[u8] {
        &self.name[..usize::from(self.name_len)]
    }

    fn name_is(&self, name: &str) -> bool {
        self.name_bytes() == name.as_bytes()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Directory {
    owner_uid: u32,
    owner_gid: u32,
    mode: Mode,
    inode_id: u64,
    created: u64,
    modified: u64,
    entries: [DirEntry; MAX_DIR_ENTRIES],
    count: u16,
}

impl Directory {
    const EMPTY_ENTRY: DirEntry = DirEntry {
        name: [0; MAX_NAME_BYTES],
        name_len: 0,
        kind: EntryKind::File,
        child_block: 0,
        inode_id: 0,
    };

    fn new(owner_uid: u32, owner_gid: u32, mode: Mode, inode_id: u64, time: u64) -> Self {
        Self {
            owner_uid,
            owner_gid,
            mode,
            inode_id,
            created: time,
            modified: time,
            entries: [Self::EMPTY_ENTRY; MAX_DIR_ENTRIES],
            count: 0,
        }
    }

    fn find(&self, name: &str) -> Option<usize> {
        (0..usize::from(self.count)).find(|&index| self.entries[index].name_is(name))
    }

    fn check_read(&self, creds: Credentials) -> Result<(), FsError> {
        if self.mode.allows_read(creds, self.owner_uid, self.owner_gid) {
            Ok(())
        } else {
            Err(FsError::PermissionDenied)
        }
    }

    fn check_write(&self, creds: Credentials) -> Result<(), FsError> {
        if self
            .mode
            .allows_write(creds, self.owner_uid, self.owner_gid)
        {
            Ok(())
        } else {
            Err(FsError::PermissionDenied)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileNode {
    owner_uid: u32,
    owner_gid: u32,
    mode: Mode,
    inode_id: u64,
    created: u64,
    modified: u64,
    size: u64,
    block_count: u16,
    blocks: [u32; MAX_FILE_BLOCKS],
    checksummed: bool,
    checksums: [u32; MAX_FILE_BLOCKS],
}

impl FileNode {
    fn new(owner_uid: u32, owner_gid: u32, mode: Mode, inode_id: u64, time: u64) -> Self {
        Self {
            owner_uid,
            owner_gid,
            mode,
            inode_id,
            created: time,
            modified: time,
            size: 0,
            block_count: 0,
            blocks: [0; MAX_FILE_BLOCKS],
            checksummed: true,
            checksums: [0; MAX_FILE_BLOCKS],
        }
    }

    fn check_read(&self, creds: Credentials) -> Result<(), FsError> {
        if self.mode.allows_read(creds, self.owner_uid, self.owner_gid) {
            Ok(())
        } else {
            Err(FsError::PermissionDenied)
        }
    }

    fn check_write(&self, creds: Credentials) -> Result<(), FsError> {
        if self
            .mode
            .allows_write(creds, self.owner_uid, self.owner_gid)
        {
            Ok(())
        } else {
            Err(FsError::PermissionDenied)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
// Directory nodes hold bounded inline entries and no heap allocation is used.
#[allow(clippy::large_enum_variant)]
enum Node {
    Directory(Directory),
    File(FileNode),
}

impl Node {
    fn kind(&self) -> EntryKind {
        match self {
            Self::Directory(_) => EntryKind::Directory,
            Self::File(_) => EntryKind::File,
        }
    }
}

fn checksum_ok(block: &[u8; BLOCK_SIZE], offset: usize) -> bool {
    read_u32(block, offset) == checksum_block_zeroing(block, offset)
}

fn serialize_node(node: &Node) -> [u8; BLOCK_SIZE] {
    let mut block = [0u8; BLOCK_SIZE];
    block[..4].copy_from_slice(&NODE_MAGIC);
    write_u16(&mut block, 4, NODE_VERSION);
    block[6] = match node {
        Node::Directory(_) => 1,
        Node::File(_) => 2,
    };
    match node {
        Node::Directory(dir) => {
            write_u32(&mut block, 16, dir.owner_uid);
            write_u32(&mut block, 20, dir.owner_gid);
            write_u16(&mut block, 24, dir.mode.bits());
            write_u16(&mut block, 26, dir.count);
            write_u64(&mut block, 32, dir.created);
            write_u64(&mut block, 40, dir.modified);
            write_u64(&mut block, 48, dir.inode_id);
            for (index, entry) in dir.entries.iter().take(usize::from(dir.count)).enumerate() {
                let offset = DIR_HEADER_LEN + index * DIR_ENTRY_SIZE;
                block[offset..offset + MAX_NAME_BYTES].copy_from_slice(&entry.name);
                block[offset + MAX_NAME_BYTES] = entry.name_len;
                block[offset + MAX_NAME_BYTES + 1] = match entry.kind {
                    EntryKind::File => 1,
                    EntryKind::Directory => 2,
                };
                write_u32(&mut block, offset + 68, entry.child_block);
                write_u64(&mut block, offset + 72, entry.inode_id);
            }
        }
        Node::File(file) => {
            write_u32(&mut block, 16, file.owner_uid);
            write_u32(&mut block, 20, file.owner_gid);
            write_u16(&mut block, 24, file.mode.bits());
            write_u16(&mut block, 26, file.block_count);
            write_u64(&mut block, 32, file.created);
            write_u64(&mut block, 40, file.modified);
            write_u64(&mut block, 48, file.size);
            write_u64(&mut block, 56, file.inode_id);
            for (index, data_block) in file
                .blocks
                .iter()
                .take(usize::from(file.block_count))
                .enumerate()
            {
                write_u32(&mut block, FILE_BLOCKS_OFFSET + index * 4, *data_block);
                write_u32(
                    &mut block,
                    FILE_CHECKSUM_OFFSET + index * 4,
                    file.checksums[index],
                );
            }
        }
    }
    let checksum = checksum_block_zeroing(&block, NODE_CHECKSUM_OFFSET);
    write_u32(&mut block, NODE_CHECKSUM_OFFSET, checksum);
    block
}

fn parse_node(block: &[u8; BLOCK_SIZE], total_blocks: u32) -> Result<Node, FsError> {
    if block[..4] != NODE_MAGIC {
        return Err(FsError::Corrupt);
    }
    let version = read_u16(block, 4);
    if version != NODE_VERSION && version != NODE_VERSION_V1 {
        return Err(FsError::Corrupt);
    }
    if !checksum_ok(block, NODE_CHECKSUM_OFFSET) || block[7] != 0 {
        return Err(FsError::Corrupt);
    }
    let owner_uid = read_u32(block, 16);
    let owner_gid = read_u32(block, 20);
    let mode = Mode::from_bits(read_u16(block, 24)).map_err(|_| FsError::Corrupt)?;
    let created = read_u64(block, 32);
    let modified = read_u64(block, 40);
    match block[6] {
        1 => {
            if read_u32(block, 28) != 0 {
                return Err(FsError::Corrupt);
            }
            let inode_id = read_u64(block, 48);
            let count = usize::from(read_u16(block, 26));
            if count > MAX_DIR_ENTRIES || inode_id == 0 {
                return Err(FsError::Corrupt);
            }
            let mut dir = Directory::new(owner_uid, owner_gid, mode, inode_id, created);
            dir.modified = modified;
            dir.count = count as u16;
            for index in 0..count {
                let offset = DIR_HEADER_LEN + index * DIR_ENTRY_SIZE;
                let stored_len = usize::from(block[offset + MAX_NAME_BYTES]);
                if stored_len == 0 || stored_len > MAX_NAME_BYTES {
                    return Err(FsError::Corrupt);
                }
                let name_bytes = &block[offset..offset + stored_len];
                let name = str::from_utf8(name_bytes).map_err(|_| FsError::Corrupt)?;
                validate_name(name).map_err(|_| FsError::Corrupt)?;
                let kind = match block[offset + MAX_NAME_BYTES + 1] {
                    1 => EntryKind::File,
                    2 => EntryKind::Directory,
                    _ => return Err(FsError::Corrupt),
                };
                let child_block = read_u32(block, offset + 68);
                let inode_id = read_u64(block, offset + 72);
                if child_block < 2 || child_block >= total_blocks || inode_id == 0 {
                    return Err(FsError::Corrupt);
                }
                let entry = DirEntry::new(name, kind, child_block, inode_id)
                    .map_err(|_| FsError::Corrupt)?;
                // Reject duplicate names in the stored directory.
                if dir.entries[..index]
                    .iter()
                    .any(|previous| previous.name_is(name))
                {
                    return Err(FsError::Corrupt);
                }
                dir.entries[index] = entry;
            }
            Ok(Node::Directory(dir))
        }
        2 => {
            let inode_id = read_u64(block, 56);
            let size = read_u64(block, 48);
            let block_count = usize::from(read_u16(block, 26));
            if inode_id == 0
                || size > MAX_FILE_BYTES
                || block_count > MAX_FILE_BLOCKS
                || read_u32(block, 28) != 0
            {
                return Err(FsError::Corrupt);
            }
            let expected_blocks = if size == 0 {
                0
            } else {
                ((size - 1) / BLOCK_SIZE as u64 + 1) as usize
            };
            if block_count != expected_blocks {
                return Err(FsError::Corrupt);
            }
            let mut file = FileNode::new(owner_uid, owner_gid, mode, inode_id, created);
            file.modified = modified;
            file.size = size;
            file.block_count = block_count as u16;
            file.checksummed = version >= NODE_VERSION;
            for index in 0..block_count {
                let data_block = read_u32(block, FILE_BLOCKS_OFFSET + index * 4);
                if data_block < 2 || data_block >= total_blocks {
                    return Err(FsError::Corrupt);
                }
                if file.blocks[..index].contains(&data_block) {
                    return Err(FsError::Corrupt);
                }
                file.blocks[index] = data_block;
                if file.checksummed {
                    file.checksums[index] = read_u32(block, FILE_CHECKSUM_OFFSET + index * 4);
                }
            }
            Ok(Node::File(file))
        }
        _ => Err(FsError::Corrupt),
    }
}

fn read_node<D: BlockDevice>(
    device: &mut D,
    block: u32,
    total_blocks: u32,
) -> Result<Node, FsError> {
    if block < 2 || block >= total_blocks {
        return Err(FsError::Corrupt);
    }
    let mut buffer = [0u8; BLOCK_SIZE];
    device
        .read_block(block, &mut buffer)
        .map_err(map_block_error)?;
    parse_node(&buffer, total_blocks)
}

fn write_node<D: BlockDevice>(
    device: &mut D,
    alloc: &mut AllocBitmap,
    node: &Node,
) -> Result<u32, FsError> {
    let block = alloc.allocate()?;
    let buffer = serialize_node(node);
    device
        .write_block(block, &buffer)
        .map_err(map_block_error)?;
    Ok(block)
}

fn walk_node<D: BlockDevice>(
    device: &mut D,
    block: u32,
    expected: EntryKind,
    alloc: &mut AllocBitmap,
    report: &mut VerifyReport,
    depth: usize,
) -> Result<(), FsError> {
    if depth > MAX_PATH_COMPONENTS + 1 {
        return Err(FsError::TooDeep);
    }
    alloc.mark_used(block)?;
    let node = read_node(device, block, alloc.block_count)?;
    if node.kind() != expected {
        return Err(FsError::Corrupt);
    }
    report.referenced_blocks = report
        .referenced_blocks
        .checked_add(1)
        .ok_or(FsError::Corrupt)?;
    match node {
        Node::Directory(dir) => {
            report.directories = report.directories.checked_add(1).ok_or(FsError::Corrupt)?;
            for entry in dir.entries.iter().take(usize::from(dir.count)) {
                walk_node(
                    device,
                    entry.child_block,
                    entry.kind,
                    alloc,
                    report,
                    depth + 1,
                )?;
            }
        }
        Node::File(file) => {
            report.files = report.files.checked_add(1).ok_or(FsError::Corrupt)?;
            report.total_bytes = report
                .total_bytes
                .checked_add(file.size)
                .ok_or(FsError::Corrupt)?;
            for (index, &data_block) in file
                .blocks
                .iter()
                .take(usize::from(file.block_count))
                .enumerate()
            {
                alloc.mark_used(data_block)?;
                if file.checksummed {
                    let mut data = [0u8; BLOCK_SIZE];
                    device
                        .read_block(data_block, &mut data)
                        .map_err(map_block_error)?;
                    if crc32(&data) != file.checksums[index] {
                        return Err(FsError::Corrupt);
                    }
                }
                report.referenced_blocks = report
                    .referenced_blocks
                    .checked_add(1)
                    .ok_or(FsError::Corrupt)?;
                report.data_blocks = report.data_blocks.checked_add(1).ok_or(FsError::Corrupt)?;
            }
        }
    }
    Ok(())
}

fn scan_tree<D: BlockDevice>(
    device: &mut D,
    root_block: u32,
    total_blocks: u32,
) -> Result<(AllocBitmap, VerifyReport), FsError> {
    let mut alloc = AllocBitmap::new(total_blocks)?;
    let mut report = VerifyReport {
        directories: 0,
        files: 0,
        data_blocks: 0,
        total_bytes: 0,
        referenced_blocks: 0,
        free_blocks: 0,
    };
    walk_node(
        device,
        root_block,
        EntryKind::Directory,
        &mut alloc,
        &mut report,
        0,
    )?;
    let used = report
        .referenced_blocks
        .checked_add(2)
        .ok_or(FsError::Corrupt)?;
    report.free_blocks = u64::from(total_blocks).saturating_sub(used);
    Ok((alloc, report))
}

struct Resolved {
    node: Node,
}

fn resolve<D: BlockDevice>(
    device: &mut D,
    root_block: u32,
    total_blocks: u32,
    parts: &[&str],
    creds: Credentials,
) -> Result<Resolved, FsError> {
    let mut block = root_block;
    let mut node = read_node(device, block, total_blocks)?;
    if node.kind() != EntryKind::Directory {
        return Err(FsError::Corrupt);
    }
    for (index, &name) in parts.iter().enumerate() {
        let Node::Directory(dir) = node else {
            return Err(FsError::NotDirectory);
        };
        dir.check_read(creds)?;
        let entry_index = dir.find(name).ok_or(FsError::NotFound)?;
        let entry = dir.entries[entry_index];
        block = entry.child_block;
        node = read_node(device, block, total_blocks)?;
        if node.kind() != entry.kind {
            return Err(FsError::Corrupt);
        }
        if index + 1 < parts.len() && node.kind() != EntryKind::Directory {
            return Err(FsError::NotDirectory);
        }
    }
    if let Node::Directory(dir) = &node {
        dir.check_read(creds)?;
    }
    let _ = block;
    Ok(Resolved { node })
}

enum DirMutation<'a> {
    Add(&'a DirEntry),
    Remove(&'a str),
    ReplaceChild { name: &'a str, new_block: u32 },
}

fn modify_directory<D: BlockDevice>(
    device: &mut D,
    alloc: &mut AllocBitmap,
    dir_block: u32,
    suffix: &[&str],
    mutation: &DirMutation<'_>,
    time: u64,
) -> Result<u32, FsError> {
    let total_blocks = alloc.block_count;
    let Node::Directory(mut dir) = read_node(device, dir_block, total_blocks)? else {
        return Err(FsError::NotDirectory);
    };
    if let Some((&first, rest)) = suffix.split_first() {
        let index = dir.find(first).ok_or(FsError::NotFound)?;
        if dir.entries[index].kind != EntryKind::Directory {
            return Err(FsError::NotDirectory);
        }
        let old_child = dir.entries[index].child_block;
        let new_child = modify_directory(device, alloc, old_child, rest, mutation, time)?;
        dir.entries[index].child_block = new_child;
    } else {
        match mutation {
            DirMutation::Add(entry) => {
                let name = str::from_utf8(entry.name_bytes()).map_err(|_| FsError::InvalidName)?;
                if dir.find(name).is_some() {
                    return Err(FsError::AlreadyExists);
                }
                let count = usize::from(dir.count);
                if count >= MAX_DIR_ENTRIES {
                    return Err(FsError::TooManyEntries);
                }
                if entry.child_block < 2 || entry.child_block >= total_blocks {
                    return Err(FsError::Corrupt);
                }
                dir.entries[count] = **entry;
                dir.count = (count + 1) as u16;
            }
            DirMutation::Remove(name) => {
                let index = dir.find(name).ok_or(FsError::NotFound)?;
                let count = usize::from(dir.count);
                for offset in index..count - 1 {
                    dir.entries[offset] = dir.entries[offset + 1];
                }
                dir.entries[count - 1] = Directory::EMPTY_ENTRY;
                dir.count = (count - 1) as u16;
            }
            DirMutation::ReplaceChild { name, new_block } => {
                let index = dir.find(name).ok_or(FsError::NotFound)?;
                if *new_block < 2 || *new_block >= total_blocks {
                    return Err(FsError::Corrupt);
                }
                dir.entries[index].child_block = *new_block;
            }
        }
    }
    dir.modified = time;
    write_node(device, alloc, &Node::Directory(dir))
}

fn measure_node<D: BlockDevice>(
    device: &mut D,
    node: Node,
    total_blocks: u32,
    creds: Credentials,
    usage: &mut SubtreeUsage,
    depth: usize,
) -> Result<(), FsError> {
    if depth > MAX_PATH_COMPONENTS + 1 {
        return Err(FsError::TooDeep);
    }
    match node {
        Node::File(file) => {
            file.check_read(creds)?;
            usage.files = usage.files.checked_add(1).ok_or(FsError::CounterOverflow)?;
            usage.bytes = usage
                .bytes
                .checked_add(file.size)
                .ok_or(FsError::CounterOverflow)?;
        }
        Node::Directory(dir) => {
            dir.check_read(creds)?;
            usage.directories = usage
                .directories
                .checked_add(1)
                .ok_or(FsError::CounterOverflow)?;
            for entry in dir.entries.iter().take(usize::from(dir.count)) {
                let child = read_node(device, entry.child_block, total_blocks)?;
                if child.kind() != entry.kind {
                    return Err(FsError::Corrupt);
                }
                measure_node(device, child, total_blocks, creds, usage, depth + 1)?;
            }
        }
    }
    Ok(())
}

/// Mounted native NOVA filesystem over one bounded block device.
pub struct NovaFs<D: BlockDevice> {
    device: D,
    superblock: Option<Superblock>,
    active_slot: u8,
    state: MountState,
}

impl<D: BlockDevice> NovaFs<D> {
    /// Formats a device with a fresh empty NovaFS tree.
    pub fn format(mut device: D, owner_uid: u32, owner_gid: u32) -> Result<Self, FsError> {
        let total_blocks = device.block_count();
        if !(MIN_DEVICE_BLOCKS..=MAX_DEVICE_BLOCKS).contains(&total_blocks) {
            return Err(FsError::UnsupportedGeometry);
        }
        if !device.is_writable() {
            return Err(FsError::ReadOnly);
        }
        let root = Node::Directory(Directory::new(
            owner_uid,
            owner_gid,
            Mode::DEFAULT_DIRECTORY,
            1,
            0,
        ));
        let root_bytes = serialize_node(&root);
        device
            .write_block(2, &root_bytes)
            .map_err(map_block_error)?;
        let zero = [0u8; BLOCK_SIZE];
        device.write_block(1, &zero).map_err(map_block_error)?;
        let superblock = Superblock {
            generation: 1,
            root_block: 2,
            next_inode: 2,
            total_blocks,
        };
        let superblock_bytes = serialize_superblock(&superblock);
        device
            .write_block(0, &superblock_bytes)
            .map_err(map_block_error)?;
        device.flush().map_err(map_block_error)?;
        Ok(Self {
            device,
            superblock: Some(superblock),
            active_slot: 0,
            state: MountState::ReadWrite,
        })
    }

    /// Mounts an existing device. Corrupt metadata yields a read-only corrupt
    /// mount instead of an automatic repair attempt.
    pub fn mount(mut device: D) -> Result<Self, FsError> {
        let total_blocks = device.block_count();
        if !(MIN_DEVICE_BLOCKS..=MAX_DEVICE_BLOCKS).contains(&total_blocks) {
            return Err(FsError::UnsupportedGeometry);
        }
        let mut slot0 = [0u8; BLOCK_SIZE];
        let mut slot1 = [0u8; BLOCK_SIZE];
        device.read_block(0, &mut slot0).map_err(map_block_error)?;
        device.read_block(1, &mut slot1).map_err(map_block_error)?;
        let read0 = parse_superblock(&slot0, total_blocks);
        let read1 = parse_superblock(&slot1, total_blocks);
        let any_corrupt = matches!(read0, SlotRead::Corrupt) || matches!(read1, SlotRead::Corrupt);
        let mut chosen: Option<(u8, Superblock)> = None;
        for (slot, candidate) in [(0u8, read0), (1u8, read1)] {
            if let SlotRead::Valid(candidate) = candidate {
                let replace = match chosen {
                    None => true,
                    Some((_, current)) => candidate.generation > current.generation,
                };
                if replace {
                    chosen = Some((slot, candidate));
                }
            }
        }
        let Some((slot, superblock)) = chosen else {
            if any_corrupt {
                return Ok(Self {
                    device,
                    superblock: None,
                    active_slot: 0,
                    state: MountState::ReadOnlyCorrupt,
                });
            }
            return Err(FsError::Unformatted);
        };
        let root_ok = match read_node(&mut device, superblock.root_block, total_blocks) {
            Ok(Node::Directory(_)) => true,
            Ok(Node::File(_)) => false,
            Err(FsError::Corrupt) | Err(FsError::CorruptTree) => false,
            Err(error) => return Err(error),
        };
        let state = if !root_ok {
            MountState::ReadOnlyCorrupt
        } else if device.is_writable() {
            MountState::ReadWrite
        } else {
            MountState::ReadOnly
        };
        Ok(Self {
            device,
            superblock: Some(superblock),
            active_slot: slot,
            state,
        })
    }

    /// Consumes the mount and returns the underlying device.
    pub fn into_device(self) -> D {
        self.device
    }

    /// Current mount state.
    pub const fn state(&self) -> MountState {
        self.state
    }

    /// Active generation, when a valid superblock exists.
    pub const fn generation(&self) -> Option<u64> {
        match self.superblock {
            Some(superblock) => Some(superblock.generation),
            None => None,
        }
    }

    fn clean_superblock(&self) -> Result<Superblock, FsError> {
        match self.state {
            MountState::ReadOnlyCorrupt => Err(FsError::Corrupt),
            MountState::ReadOnly | MountState::ReadWrite => self.superblock.ok_or(FsError::Corrupt),
        }
    }

    fn mutable_superblock(&self) -> Result<Superblock, FsError> {
        match self.state {
            MountState::ReadWrite => self.superblock.ok_or(FsError::Corrupt),
            MountState::ReadOnly => Err(FsError::ReadOnly),
            MountState::ReadOnlyCorrupt => Err(FsError::Corrupt),
        }
    }

    fn commit(&mut self, new_root: u32, next_inode: u64) -> Result<(), FsError> {
        let current = self.superblock.ok_or(FsError::Corrupt)?;
        let generation = current
            .generation
            .checked_add(1)
            .ok_or(FsError::CounterOverflow)?;
        let next = Superblock {
            generation,
            root_block: new_root,
            next_inode,
            total_blocks: current.total_blocks,
        };
        let target_slot = if self.active_slot == 0 { 1u8 } else { 0u8 };
        self.device.flush().map_err(map_block_error)?;
        let block = serialize_superblock(&next);
        self.device
            .write_block(u32::from(target_slot), &block)
            .map_err(map_block_error)?;
        self.device.flush().map_err(map_block_error)?;
        self.superblock = Some(next);
        self.active_slot = target_slot;
        Ok(())
    }

    /// Flushes the device after all committed writes.
    pub fn fsync(&mut self) -> Result<(), FsError> {
        match self.state {
            MountState::ReadOnlyCorrupt => Err(FsError::Corrupt),
            MountState::ReadOnly => Err(FsError::ReadOnly),
            MountState::ReadWrite => self.device.flush().map_err(map_block_error),
        }
    }

    /// Verifies every reachable metadata node, data-block reference and, for
    /// version-2 file nodes, every data block checksum.
    pub fn verify(&mut self) -> Result<VerifyReport, FsError> {
        let superblock = self.clean_superblock()?;
        let (_alloc, report) = scan_tree(
            &mut self.device,
            superblock.root_block,
            superblock.total_blocks,
        )?;
        Ok(report)
    }

    /// Explicit fsck-style verification alias with identical guarantees to
    /// [`Self::verify`]. No automatic destructive repair is performed; a
    /// corrupt mount stays read-only.
    pub fn fsck(&mut self) -> Result<VerifyReport, FsError> {
        self.verify()
    }

    /// Reads file metadata and checks read access.
    pub fn stat(&mut self, path: &str, creds: Credentials) -> Result<FileStat, FsError> {
        let superblock = self.clean_superblock()?;
        let mut parts = [""; MAX_PATH_COMPONENTS];
        let count = parse_path(path, &mut parts)?;
        let resolved = resolve(
            &mut self.device,
            superblock.root_block,
            superblock.total_blocks,
            &parts[..count],
            creds,
        )?;
        match resolved.node {
            Node::File(file) => {
                file.check_read(creds)?;
                Ok(FileStat {
                    inode_id: file.inode_id,
                    kind: EntryKind::File,
                    owner_uid: file.owner_uid,
                    owner_gid: file.owner_gid,
                    mode: file.mode,
                    created: file.created,
                    modified: file.modified,
                    size: file.size,
                })
            }
            Node::Directory(dir) => Ok(FileStat {
                inode_id: dir.inode_id,
                kind: EntryKind::Directory,
                owner_uid: dir.owner_uid,
                owner_gid: dir.owner_gid,
                mode: dir.mode,
                created: dir.created,
                modified: dir.modified,
                size: u64::from(dir.count),
            }),
        }
    }

    /// Lists one directory. Entries are sorted by name. The return value is
    /// the total entry count; only `entries.len()` entries are written.
    pub fn list_dir(
        &mut self,
        path: &str,
        creds: Credentials,
        entries: &mut [DirEntryInfo],
    ) -> Result<usize, FsError> {
        let superblock = self.clean_superblock()?;
        let mut parts = [""; MAX_PATH_COMPONENTS];
        let count = parse_path(path, &mut parts)?;
        let resolved = resolve(
            &mut self.device,
            superblock.root_block,
            superblock.total_blocks,
            &parts[..count],
            creds,
        )?;
        let Node::Directory(dir) = resolved.node else {
            return Err(FsError::NotDirectory);
        };
        let mut collected = [DirEntryInfo::EMPTY; MAX_DIR_ENTRIES];
        let total = usize::from(dir.count);
        for index in 0..total {
            let entry = dir.entries[index];
            let child = read_node(&mut self.device, entry.child_block, superblock.total_blocks)?;
            if child.kind() != entry.kind {
                return Err(FsError::Corrupt);
            }
            let size = match child {
                Node::File(file) => file.size,
                Node::Directory(_) => 0,
            };
            let mut name = [0u8; MAX_NAME_BYTES];
            let name_bytes = entry.name_bytes();
            name[..name_bytes.len()].copy_from_slice(name_bytes);
            collected[index] = DirEntryInfo {
                name,
                name_len: entry.name_len,
                kind: entry.kind,
                inode_id: entry.inode_id,
                size,
            };
        }
        for index in 1..total {
            let mut cursor = index;
            while cursor > 0 && collected[cursor].name_bytes() < collected[cursor - 1].name_bytes()
            {
                collected.swap(cursor - 1, cursor);
                cursor -= 1;
            }
        }
        let written = total.min(entries.len());
        entries[..written].copy_from_slice(&collected[..written]);
        Ok(total)
    }

    /// Reads a file from the beginning into `buffer`.
    pub fn read_file(
        &mut self,
        path: &str,
        creds: Credentials,
        buffer: &mut [u8],
    ) -> Result<usize, FsError> {
        self.read_file_range(path, 0, creds, buffer)
    }

    /// Reads bytes starting at `offset` into `buffer`. Returns zero at EOF.
    pub fn read_file_range(
        &mut self,
        path: &str,
        offset: u64,
        creds: Credentials,
        buffer: &mut [u8],
    ) -> Result<usize, FsError> {
        let superblock = self.clean_superblock()?;
        let mut parts = [""; MAX_PATH_COMPONENTS];
        let count = parse_path(path, &mut parts)?;
        let resolved = resolve(
            &mut self.device,
            superblock.root_block,
            superblock.total_blocks,
            &parts[..count],
            creds,
        )?;
        let Node::File(file) = resolved.node else {
            return Err(FsError::IsDirectory);
        };
        file.check_read(creds)?;
        if offset >= file.size || buffer.is_empty() {
            return Ok(0);
        }
        let available = usize::try_from(file.size - offset).unwrap_or(usize::MAX);
        let to_read = available.min(buffer.len());
        let mut copied = 0usize;
        while copied < to_read {
            let position = offset + copied as u64;
            let block_index = (position / BLOCK_SIZE as u64) as usize;
            if block_index >= usize::from(file.block_count) {
                return Err(FsError::Corrupt);
            }
            let in_block = (position % BLOCK_SIZE as u64) as usize;
            let chunk = (BLOCK_SIZE - in_block).min(to_read - copied);
            let mut block = [0u8; BLOCK_SIZE];
            self.device
                .read_block(file.blocks[block_index], &mut block)
                .map_err(map_block_error)?;
            if file.checksummed && crc32(&block) != file.checksums[block_index] {
                return Err(FsError::Corrupt);
            }
            buffer[copied..copied + chunk].copy_from_slice(&block[in_block..in_block + chunk]);
            copied += chunk;
        }
        Ok(copied)
    }

    /// Returns file and directory usage for a subtree, applying read checks.
    pub fn subtree_usage(
        &mut self,
        path: &str,
        creds: Credentials,
    ) -> Result<SubtreeUsage, FsError> {
        let superblock = self.clean_superblock()?;
        let mut parts = [""; MAX_PATH_COMPONENTS];
        let count = parse_path(path, &mut parts)?;
        let resolved = resolve(
            &mut self.device,
            superblock.root_block,
            superblock.total_blocks,
            &parts[..count],
            creds,
        )?;
        let mut usage = SubtreeUsage::default();
        measure_node(
            &mut self.device,
            resolved.node,
            superblock.total_blocks,
            creds,
            &mut usage,
            0,
        )?;
        Ok(usage)
    }

    fn begin_mutation(&mut self) -> Result<(Superblock, AllocBitmap), FsError> {
        let superblock = self.mutable_superblock()?;
        let (alloc, _) = scan_tree(
            &mut self.device,
            superblock.root_block,
            superblock.total_blocks,
        )?;
        Ok((superblock, alloc))
    }

    fn resolve_parent(
        &mut self,
        superblock: Superblock,
        parent_parts: &[&str],
        creds: Credentials,
    ) -> Result<Directory, FsError> {
        let resolved = resolve(
            &mut self.device,
            superblock.root_block,
            superblock.total_blocks,
            parent_parts,
            creds,
        )?;
        match resolved.node {
            Node::Directory(dir) => Ok(dir),
            _ => Err(FsError::NotDirectory),
        }
    }

    /// Creates an empty file with the default file mode.
    pub fn create_file(
        &mut self,
        path: &str,
        creds: Credentials,
        time: u64,
    ) -> Result<(), FsError> {
        self.create_file_with_mode(path, Mode::DEFAULT_FILE, creds, time)
    }

    /// Creates an empty file with an explicit mode.
    pub fn create_file_with_mode(
        &mut self,
        path: &str,
        mode: Mode,
        creds: Credentials,
        time: u64,
    ) -> Result<(), FsError> {
        let mut parts = [""; MAX_PATH_COMPONENTS];
        let count = parse_path(path, &mut parts)?;
        if count == 0 {
            return Err(FsError::AlreadyExists);
        }
        let parent_parts = &parts[..count - 1];
        let name = parts[count - 1];
        let (superblock, mut alloc) = self.begin_mutation()?;
        let parent = self.resolve_parent(superblock, parent_parts, creds)?;
        parent.check_write(creds)?;
        if parent.find(name).is_some() {
            return Err(FsError::AlreadyExists);
        }
        let inode_id = superblock.next_inode;
        let next_inode = inode_id.checked_add(1).ok_or(FsError::CounterOverflow)?;
        let node = Node::File(FileNode::new(creds.uid, creds.gid, mode, inode_id, time));
        let child_block = write_node(&mut self.device, &mut alloc, &node)?;
        let entry = DirEntry::new(name, EntryKind::File, child_block, inode_id)?;
        let new_root = modify_directory(
            &mut self.device,
            &mut alloc,
            superblock.root_block,
            parent_parts,
            &DirMutation::Add(&entry),
            time,
        )?;
        self.commit(new_root, next_inode)
    }

    /// Creates a directory with the default directory mode.
    pub fn mkdir(&mut self, path: &str, creds: Credentials, time: u64) -> Result<(), FsError> {
        self.mkdir_with_mode(path, Mode::DEFAULT_DIRECTORY, creds, time)
    }

    /// Creates a directory with an explicit mode.
    pub fn mkdir_with_mode(
        &mut self,
        path: &str,
        mode: Mode,
        creds: Credentials,
        time: u64,
    ) -> Result<(), FsError> {
        let mut parts = [""; MAX_PATH_COMPONENTS];
        let count = parse_path(path, &mut parts)?;
        if count == 0 {
            return Err(FsError::AlreadyExists);
        }
        let parent_parts = &parts[..count - 1];
        let name = parts[count - 1];
        let (superblock, mut alloc) = self.begin_mutation()?;
        let parent = self.resolve_parent(superblock, parent_parts, creds)?;
        parent.check_write(creds)?;
        if parent.find(name).is_some() {
            return Err(FsError::AlreadyExists);
        }
        let inode_id = superblock.next_inode;
        let next_inode = inode_id.checked_add(1).ok_or(FsError::CounterOverflow)?;
        let node = Node::Directory(Directory::new(creds.uid, creds.gid, mode, inode_id, time));
        let child_block = write_node(&mut self.device, &mut alloc, &node)?;
        let entry = DirEntry::new(name, EntryKind::Directory, child_block, inode_id)?;
        let new_root = modify_directory(
            &mut self.device,
            &mut alloc,
            superblock.root_block,
            parent_parts,
            &DirMutation::Add(&entry),
            time,
        )?;
        self.commit(new_root, next_inode)
    }

    /// Writes bytes at `offset`, extending the file and zero-filling gaps.
    pub fn write_file(
        &mut self,
        path: &str,
        offset: u64,
        data: &[u8],
        creds: Credentials,
        time: u64,
    ) -> Result<(), FsError> {
        let mut parts = [""; MAX_PATH_COMPONENTS];
        let count = parse_path(path, &mut parts)?;
        if count == 0 {
            return Err(FsError::IsDirectory);
        }
        let (superblock, mut alloc) = self.begin_mutation()?;
        let resolved = resolve(
            &mut self.device,
            superblock.root_block,
            superblock.total_blocks,
            &parts[..count],
            creds,
        )?;
        let Node::File(mut file) = resolved.node else {
            return Err(FsError::IsDirectory);
        };
        file.check_write(creds)?;
        if data.is_empty() {
            return Ok(());
        }
        let length = u64::try_from(data.len()).map_err(|_| FsError::FileTooLarge)?;
        let end = offset.checked_add(length).ok_or(FsError::FileTooLarge)?;
        if end > MAX_FILE_BYTES {
            return Err(FsError::FileTooLarge);
        }
        let new_size = file.size.max(end);
        let new_count = if new_size == 0 {
            0
        } else {
            ((new_size - 1) / BLOCK_SIZE as u64 + 1) as usize
        };
        if new_count > MAX_FILE_BLOCKS {
            return Err(FsError::FileTooLarge);
        }
        let old_count = usize::from(file.block_count);
        let mut blocks = [0u32; MAX_FILE_BLOCKS];
        let mut checksums = [0u32; MAX_FILE_BLOCKS];
        for index in 0..new_count {
            let block_start = index as u64 * BLOCK_SIZE as u64;
            let block_end = block_start + BLOCK_SIZE as u64;
            let overlap_start = block_start.max(offset);
            let overlap_end = block_end.min(end);
            let touched = overlap_start < overlap_end;
            let existed = index < old_count;
            if existed && !touched {
                blocks[index] = file.blocks[index];
                checksums[index] = file.checksums[index];
                continue;
            }
            let mut buffer = [0u8; BLOCK_SIZE];
            if existed {
                self.device
                    .read_block(file.blocks[index], &mut buffer)
                    .map_err(map_block_error)?;
                if file.checksummed && crc32(&buffer) != file.checksums[index] {
                    return Err(FsError::Corrupt);
                }
            }
            if touched {
                let source_start = (overlap_start - offset) as usize;
                let target_start = (overlap_start - block_start) as usize;
                let length = (overlap_end - overlap_start) as usize;
                buffer[target_start..target_start + length]
                    .copy_from_slice(&data[source_start..source_start + length]);
            }
            let block = alloc.allocate()?;
            self.device
                .write_block(block, &buffer)
                .map_err(map_block_error)?;
            blocks[index] = block;
            checksums[index] = crc32(&buffer);
        }
        file.blocks = blocks;
        file.checksums = checksums;
        file.checksummed = true;
        file.block_count = new_count as u16;
        file.size = new_size;
        file.modified = time;
        let new_file_block = write_node(&mut self.device, &mut alloc, &Node::File(file))?;
        let parent_parts = &parts[..count - 1];
        let name = parts[count - 1];
        let new_root = modify_directory(
            &mut self.device,
            &mut alloc,
            superblock.root_block,
            parent_parts,
            &DirMutation::ReplaceChild {
                name,
                new_block: new_file_block,
            },
            time,
        )?;
        self.commit(new_root, superblock.next_inode)
    }

    /// Resizes a file, zero-filling growth and dropping excess blocks.
    pub fn truncate_file(
        &mut self,
        path: &str,
        new_size: u64,
        creds: Credentials,
        time: u64,
    ) -> Result<(), FsError> {
        if new_size > MAX_FILE_BYTES {
            return Err(FsError::FileTooLarge);
        }
        let mut parts = [""; MAX_PATH_COMPONENTS];
        let count = parse_path(path, &mut parts)?;
        if count == 0 {
            return Err(FsError::IsDirectory);
        }
        let (superblock, mut alloc) = self.begin_mutation()?;
        let resolved = resolve(
            &mut self.device,
            superblock.root_block,
            superblock.total_blocks,
            &parts[..count],
            creds,
        )?;
        let Node::File(mut file) = resolved.node else {
            return Err(FsError::IsDirectory);
        };
        file.check_write(creds)?;
        if new_size == file.size {
            return Ok(());
        }
        let old_count = usize::from(file.block_count);
        let new_count = if new_size == 0 {
            0
        } else {
            ((new_size - 1) / BLOCK_SIZE as u64 + 1) as usize
        };
        let mut blocks = [0u32; MAX_FILE_BLOCKS];
        let mut checksums = [0u32; MAX_FILE_BLOCKS];
        let zero_block = [0u8; BLOCK_SIZE];
        for index in 0..new_count {
            if index < old_count {
                let partial_last =
                    index + 1 == new_count && !new_size.is_multiple_of(BLOCK_SIZE as u64);
                if partial_last {
                    let mut buffer = [0u8; BLOCK_SIZE];
                    self.device
                        .read_block(file.blocks[index], &mut buffer)
                        .map_err(map_block_error)?;
                    if file.checksummed && crc32(&buffer) != file.checksums[index] {
                        return Err(FsError::Corrupt);
                    }
                    let used = (new_size % BLOCK_SIZE as u64) as usize;
                    for byte in &mut buffer[used..] {
                        *byte = 0;
                    }
                    let block = alloc.allocate()?;
                    self.device
                        .write_block(block, &buffer)
                        .map_err(map_block_error)?;
                    blocks[index] = block;
                    checksums[index] = crc32(&buffer);
                } else {
                    blocks[index] = file.blocks[index];
                    checksums[index] = file.checksums[index];
                }
            } else {
                let block = alloc.allocate()?;
                self.device
                    .write_block(block, &zero_block)
                    .map_err(map_block_error)?;
                blocks[index] = block;
                checksums[index] = crc32(&zero_block);
            }
        }
        file.blocks = blocks;
        file.checksums = checksums;
        file.checksummed = true;
        file.block_count = new_count as u16;
        file.size = new_size;
        file.modified = time;
        let new_file_block = write_node(&mut self.device, &mut alloc, &Node::File(file))?;
        let parent_parts = &parts[..count - 1];
        let name = parts[count - 1];
        let new_root = modify_directory(
            &mut self.device,
            &mut alloc,
            superblock.root_block,
            parent_parts,
            &DirMutation::ReplaceChild {
                name,
                new_block: new_file_block,
            },
            time,
        )?;
        self.commit(new_root, superblock.next_inode)
    }

    /// Removes one empty directory or one file.
    pub fn remove(&mut self, path: &str, creds: Credentials, time: u64) -> Result<(), FsError> {
        let mut parts = [""; MAX_PATH_COMPONENTS];
        let count = parse_path(path, &mut parts)?;
        if count == 0 {
            return Err(FsError::IsDirectory);
        }
        let parent_parts = &parts[..count - 1];
        let name = parts[count - 1];
        let (superblock, mut alloc) = self.begin_mutation()?;
        let parent = self.resolve_parent(superblock, parent_parts, creds)?;
        parent.check_write(creds)?;
        let index = parent.find(name).ok_or(FsError::NotFound)?;
        let entry = parent.entries[index];
        let child = read_node(&mut self.device, entry.child_block, superblock.total_blocks)?;
        if child.kind() != entry.kind {
            return Err(FsError::Corrupt);
        }
        if let Node::Directory(dir) = child
            && dir.count != 0
        {
            return Err(FsError::DirectoryNotEmpty);
        }
        let new_root = modify_directory(
            &mut self.device,
            &mut alloc,
            superblock.root_block,
            parent_parts,
            &DirMutation::Remove(name),
            time,
        )?;
        self.commit(new_root, superblock.next_inode)
    }

    /// Renames an entry, including moves between directories.
    pub fn rename(
        &mut self,
        old_path: &str,
        new_path: &str,
        creds: Credentials,
        time: u64,
    ) -> Result<(), FsError> {
        let mut old_parts = [""; MAX_PATH_COMPONENTS];
        let old_count = parse_path(old_path, &mut old_parts)?;
        let mut new_parts = [""; MAX_PATH_COMPONENTS];
        let new_count = parse_path(new_path, &mut new_parts)?;
        if old_count == 0 || new_count == 0 {
            return Err(FsError::IsDirectory);
        }
        if old_path == new_path {
            return Ok(());
        }
        let old_parent_parts = &old_parts[..old_count - 1];
        let old_name = old_parts[old_count - 1];
        let new_parent_parts = &new_parts[..new_count - 1];
        let new_name = new_parts[new_count - 1];
        let (superblock, mut alloc) = self.begin_mutation()?;
        let old_parent = self.resolve_parent(superblock, old_parent_parts, creds)?;
        old_parent.check_write(creds)?;
        let old_index = old_parent.find(old_name).ok_or(FsError::NotFound)?;
        let old_entry = old_parent.entries[old_index];
        let target = read_node(
            &mut self.device,
            old_entry.child_block,
            superblock.total_blocks,
        )?;
        if target.kind() != old_entry.kind {
            return Err(FsError::Corrupt);
        }
        let new_parent = self.resolve_parent(superblock, new_parent_parts, creds)?;
        new_parent.check_write(creds)?;
        if new_parent.find(new_name).is_some() {
            return Err(FsError::AlreadyExists);
        }
        let root_after_remove = modify_directory(
            &mut self.device,
            &mut alloc,
            superblock.root_block,
            old_parent_parts,
            &DirMutation::Remove(old_name),
            time,
        )?;
        let new_entry = DirEntry::new(
            new_name,
            old_entry.kind,
            old_entry.child_block,
            old_entry.inode_id,
        )?;
        let new_root = modify_directory(
            &mut self.device,
            &mut alloc,
            root_after_remove,
            new_parent_parts,
            &DirMutation::Add(&new_entry),
            time,
        )?;
        self.commit(new_root, superblock.next_inode)
    }

    /// Changes the mode of a file or directory. Only the owner may change it.
    pub fn chmod(
        &mut self,
        path: &str,
        mode: Mode,
        creds: Credentials,
        time: u64,
    ) -> Result<(), FsError> {
        let mut parts = [""; MAX_PATH_COMPONENTS];
        let count = parse_path(path, &mut parts)?;
        let (superblock, mut alloc) = self.begin_mutation()?;
        let resolved = resolve(
            &mut self.device,
            superblock.root_block,
            superblock.total_blocks,
            &parts[..count],
            creds,
        )?;
        let updated = match resolved.node {
            Node::Directory(mut dir) => {
                if creds.uid != dir.owner_uid {
                    return Err(FsError::PermissionDenied);
                }
                dir.mode = mode;
                dir.modified = time;
                Node::Directory(dir)
            }
            Node::File(mut file) => {
                if creds.uid != file.owner_uid {
                    return Err(FsError::PermissionDenied);
                }
                file.mode = mode;
                file.modified = time;
                Node::File(file)
            }
        };
        let new_block = write_node(&mut self.device, &mut alloc, &updated)?;
        let new_root = if count == 0 {
            new_block
        } else {
            let parent_parts = &parts[..count - 1];
            let name = parts[count - 1];
            modify_directory(
                &mut self.device,
                &mut alloc,
                superblock.root_block,
                parent_parts,
                &DirMutation::ReplaceChild { name, new_block },
                time,
            )?
        };
        self.commit(new_root, superblock.next_inode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::format;
    use std::string::String;
    use std::vec;
    use std::vec::Vec;

    #[derive(Clone)]
    struct MemDevice {
        blocks: Vec<[u8; BLOCK_SIZE]>,
        writable: bool,
        fail_write_at: Option<u32>,
        write_calls: u32,
        fail_flush_at: Option<u32>,
        flush_calls: u32,
        tear_write_block: Option<u32>,
    }

    impl MemDevice {
        fn new(block_count: usize) -> Self {
            Self {
                blocks: vec![[0u8; BLOCK_SIZE]; block_count],
                writable: true,
                fail_write_at: None,
                write_calls: 0,
                fail_flush_at: None,
                flush_calls: 0,
                tear_write_block: None,
            }
        }
    }

    impl BlockDevice for MemDevice {
        fn block_count(&self) -> u32 {
            self.blocks.len() as u32
        }

        fn read_block(&mut self, index: u32, out: &mut [u8; BLOCK_SIZE]) -> Result<(), BlockError> {
            match self.blocks.get(index as usize) {
                Some(block) => {
                    *out = *block;
                    Ok(())
                }
                None => Err(BlockError::OutOfRange),
            }
        }

        fn write_block(&mut self, index: u32, data: &[u8; BLOCK_SIZE]) -> Result<(), BlockError> {
            if !self.writable {
                return Err(BlockError::ReadOnly);
            }
            if index as usize >= self.blocks.len() {
                return Err(BlockError::OutOfRange);
            }
            self.write_calls = self.write_calls.saturating_add(1);
            if self.fail_write_at == Some(self.write_calls) {
                return Err(BlockError::Io);
            }
            self.blocks[index as usize] = *data;
            if self.tear_write_block == Some(index) {
                self.blocks[index as usize][100] ^= 0xff;
                return Err(BlockError::Io);
            }
            Ok(())
        }

        fn flush(&mut self) -> Result<(), BlockError> {
            self.flush_calls = self.flush_calls.saturating_add(1);
            if self.fail_flush_at == Some(self.flush_calls) {
                return Err(BlockError::Io);
            }
            if !self.writable {
                return Err(BlockError::ReadOnly);
            }
            Ok(())
        }

        fn is_writable(&self) -> bool {
            self.writable
        }
    }

    const OWNER: Credentials = Credentials::new(1000, 1000);
    const OTHER: Credentials = Credentials::new(2000, 2000);
    const GROUP_MEMBER: Credentials = Credentials::new(2000, 1000);
    const UID_ZERO: Credentials = Credentials::new(0, 0);

    fn mounted(blocks: usize) -> NovaFs<MemDevice> {
        NovaFs::format(MemDevice::new(blocks), OWNER.uid, OWNER.gid).unwrap()
    }

    #[test]
    fn crc32_matches_the_standard_check_vector() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32_update(crc32(b"1234"), b"56789"), 0xcbf4_3926);
    }

    #[test]
    fn format_mount_and_empty_root_roundtrip() {
        let mut fs = mounted(32);
        assert_eq!(fs.state(), MountState::ReadWrite);
        assert_eq!(fs.generation(), Some(1));
        let stat = fs.stat("/", OWNER).unwrap();
        assert_eq!(stat.kind, EntryKind::Directory);
        assert_eq!(stat.inode_id, 1);
        assert_eq!(stat.mode, Mode::DEFAULT_DIRECTORY);
        let mut entries = [DirEntryInfo::EMPTY; MAX_DIR_ENTRIES];
        assert_eq!(fs.list_dir("/", OWNER, &mut entries).unwrap(), 0);
        let report = fs.verify().unwrap();
        assert_eq!(report.files, 0);
        assert_eq!(report.directories, 1);
        assert_eq!(report.free_blocks, 32 - 3);
        fs.fsync().unwrap();
        let device = fs.into_device();
        let mut remounted = NovaFs::mount(device).unwrap();
        assert_eq!(remounted.state(), MountState::ReadWrite);
        assert_eq!(remounted.generation(), Some(1));
        assert_eq!(remounted.stat("/", OWNER).unwrap().inode_id, 1);
    }

    #[test]
    fn file_and_directory_operations_work() {
        let mut fs = mounted(64);
        fs.mkdir("/docs", OWNER, 10).unwrap();
        fs.create_file("/docs/a.txt", OWNER, 11).unwrap();
        fs.write_file("/docs/a.txt", 0, b"hello world", OWNER, 12)
            .unwrap();
        let mut buffer = [0u8; 32];
        let length = fs.read_file("/docs/a.txt", OWNER, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"hello world");
        let stat = fs.stat("/docs/a.txt", OWNER).unwrap();
        assert_eq!(stat.size, 11);
        assert_eq!(stat.kind, EntryKind::File);
        assert_eq!(stat.owner_uid, OWNER.uid);
        assert_eq!(stat.created, 11);
        assert_eq!(stat.modified, 12);

        let mut entries = [DirEntryInfo::EMPTY; MAX_DIR_ENTRIES];
        assert_eq!(fs.list_dir("/docs", OWNER, &mut entries).unwrap(), 1);
        assert_eq!(entries[0].name_str(), "a.txt");
        assert_eq!(entries[0].size, 11);
        assert_eq!(entries[0].kind, EntryKind::File);

        fs.rename("/docs/a.txt", "/docs/b.txt", OWNER, 13).unwrap();
        assert_eq!(
            fs.read_file("/docs/a.txt", OWNER, &mut buffer),
            Err(FsError::NotFound)
        );
        let length = fs.read_file("/docs/b.txt", OWNER, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"hello world");
        assert_eq!(fs.list_dir("/docs", OWNER, &mut entries).unwrap(), 1);
        assert_eq!(entries[0].name_str(), "b.txt");

        assert_eq!(
            fs.remove("/docs", OWNER, 14),
            Err(FsError::DirectoryNotEmpty)
        );
        fs.remove("/docs/b.txt", OWNER, 14).unwrap();
        fs.remove("/docs", OWNER, 15).unwrap();
        assert_eq!(fs.stat("/docs", OWNER), Err(FsError::NotFound));
        assert_eq!(fs.list_dir("/", OWNER, &mut entries).unwrap(), 0);
        let report = fs.verify().unwrap();
        assert_eq!(report.files, 0);
        assert_eq!(report.directories, 1);
    }

    #[test]
    fn nested_directories_move_and_listing_are_sorted() {
        let mut fs = mounted(128);
        fs.mkdir("/alpha", OWNER, 1).unwrap();
        fs.mkdir("/beta", OWNER, 2).unwrap();
        fs.mkdir("/alpha/child", OWNER, 3).unwrap();
        fs.create_file("/alpha/gamma.txt", OWNER, 4).unwrap();
        fs.create_file("/beta/aaa.txt", OWNER, 5).unwrap();
        fs.create_file("/alpha/child/deep.txt", OWNER, 6).unwrap();
        fs.write_file("/alpha/child/deep.txt", 0, b"deep", OWNER, 7)
            .unwrap();
        assert_eq!(
            fs.create_file("/alpha/child/deep.txt/x", OWNER, 8),
            Err(FsError::NotDirectory)
        );
        fs.rename("/alpha/gamma.txt", "/beta/zeta.txt", OWNER, 9)
            .unwrap();
        fs.rename("/alpha/child", "/beta/moved", OWNER, 10).unwrap();
        let mut entries = [DirEntryInfo::EMPTY; MAX_DIR_ENTRIES];
        assert_eq!(fs.list_dir("/beta", OWNER, &mut entries).unwrap(), 3);
        assert_eq!(entries[0].name_str(), "aaa.txt");
        assert_eq!(entries[1].name_str(), "moved");
        assert_eq!(entries[2].name_str(), "zeta.txt");
        let mut buffer = [0u8; 8];
        let length = fs
            .read_file("/beta/moved/deep.txt", OWNER, &mut buffer)
            .unwrap();
        assert_eq!(&buffer[..length], b"deep");
        assert_eq!(fs.verify().unwrap().files, 3);
    }

    #[test]
    fn large_files_truncate_ranges_and_gaps_work() {
        let mut fs = mounted(128);
        fs.create_file("/big.bin", OWNER, 1).unwrap();
        let data: Vec<u8> = (0..9000usize).map(|value| (value % 251) as u8).collect();
        fs.write_file("/big.bin", 0, &data, OWNER, 2).unwrap();
        let mut output = vec![0u8; 9000];
        assert_eq!(fs.read_file("/big.bin", OWNER, &mut output).unwrap(), 9000);
        assert_eq!(output, data);
        let mut part = [0u8; 100];
        assert_eq!(
            fs.read_file_range("/big.bin", 4090, OWNER, &mut part)
                .unwrap(),
            100
        );
        assert_eq!(&part, &data[4090..4190]);
        assert_eq!(
            fs.read_file_range("/big.bin", 9000, OWNER, &mut part)
                .unwrap(),
            0
        );

        fs.truncate_file("/big.bin", 5000, OWNER, 3).unwrap();
        let mut shrunk = vec![0u8; 5000];
        assert_eq!(fs.read_file("/big.bin", OWNER, &mut shrunk).unwrap(), 5000);
        assert_eq!(&shrunk[..], &data[..5000]);
        assert_eq!(fs.stat("/big.bin", OWNER).unwrap().size, 5000);

        fs.truncate_file("/big.bin", 7000, OWNER, 4).unwrap();
        let mut grown = vec![0u8; 7000];
        assert_eq!(fs.read_file("/big.bin", OWNER, &mut grown).unwrap(), 7000);
        assert_eq!(&grown[..5000], &data[..5000]);
        assert!(grown[5000..].iter().all(|byte| *byte == 0));

        fs.truncate_file("/big.bin", 0, OWNER, 5).unwrap();
        assert_eq!(fs.stat("/big.bin", OWNER).unwrap().size, 0);
        fs.write_file("/big.bin", 5000, b"tail", OWNER, 6).unwrap();
        let mut sparse = vec![0u8; 5004];
        assert_eq!(fs.read_file("/big.bin", OWNER, &mut sparse).unwrap(), 5004);
        assert!(sparse[..5000].iter().all(|byte| *byte == 0));
        assert_eq!(&sparse[5000..], b"tail");
        assert_eq!(
            fs.write_file("/big.bin", MAX_FILE_BYTES, b"x", OWNER, 7),
            Err(FsError::FileTooLarge)
        );
        fs.verify().unwrap();
    }

    #[test]
    fn permissions_have_no_uid_zero_bypass() {
        let mut fs = mounted(64);
        fs.create_file_with_mode("/private.txt", Mode::owner_only(true), OWNER, 1)
            .unwrap();
        fs.write_file("/private.txt", 0, b"secret", OWNER, 2)
            .unwrap();
        let mut buffer = [0u8; 16];
        assert_eq!(
            fs.read_file("/private.txt", OTHER, &mut buffer),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(
            fs.stat("/private.txt", OTHER),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(
            fs.write_file("/private.txt", 0, b"x", OTHER, 3),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(
            fs.read_file("/private.txt", UID_ZERO, &mut buffer),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(
            fs.write_file("/private.txt", 0, b"x", UID_ZERO, 3),
            Err(FsError::PermissionDenied)
        );
        let group_mode =
            Mode::from_bits(Mode::OWNER_READ | Mode::OWNER_WRITE | Mode::GROUP_READ).unwrap();
        assert_eq!(
            fs.chmod("/private.txt", group_mode, OTHER, 4),
            Err(FsError::PermissionDenied)
        );
        fs.chmod("/private.txt", group_mode, OWNER, 4).unwrap();
        assert_eq!(
            fs.read_file("/private.txt", GROUP_MEMBER, &mut buffer)
                .unwrap(),
            6
        );
        assert_eq!(
            fs.write_file("/private.txt", 0, b"x", GROUP_MEMBER, 5),
            Err(FsError::PermissionDenied)
        );
        fs.chmod("/private.txt", Mode::DEFAULT_FILE, OWNER, 6)
            .unwrap();
        assert_eq!(fs.read_file("/private.txt", OTHER, &mut buffer).unwrap(), 6);
        assert_eq!(
            fs.write_file("/private.txt", 0, b"x", OTHER, 7),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(
            fs.create_file("/other.txt", OTHER, 8),
            Err(FsError::PermissionDenied)
        );
        fs.mkdir_with_mode("/shared", Mode::DEFAULT_DIRECTORY, OWNER, 9)
            .unwrap();
        assert_eq!((Mode::DEFAULT_DIRECTORY.bits() & Mode::OTHER_WRITE), 0);
        assert_eq!(
            fs.create_file("/shared/file", OTHER, 10),
            Err(FsError::PermissionDenied)
        );
        assert_eq!(
            fs.chmod("/", Mode::owner_only(true), OTHER, 11),
            Err(FsError::PermissionDenied)
        );
        fs.verify().unwrap();
    }

    #[test]
    fn invalid_paths_and_operation_errors_are_rejected() {
        let mut fs = mounted(64);
        fs.mkdir("/dir", OWNER, 1).unwrap();
        fs.create_file("/file", OWNER, 2).unwrap();
        let mut buffer = [0u8; 8];
        assert_eq!(fs.create_file("", OWNER, 3), Err(FsError::InvalidPath));
        assert_eq!(fs.create_file("/a//b", OWNER, 3), Err(FsError::InvalidPath));
        assert_eq!(fs.create_file("/a/", OWNER, 3), Err(FsError::InvalidPath));
        assert_eq!(fs.create_file("/a\0b", OWNER, 3), Err(FsError::InvalidPath));
        assert_eq!(
            fs.create_file("/a/../b", OWNER, 3),
            Err(FsError::InvalidName)
        );
        assert_eq!(fs.create_file("/./a", OWNER, 3), Err(FsError::InvalidName));
        let long_name = "a".repeat(64);
        assert_eq!(
            fs.create_file(&format!("/{long_name}"), OWNER, 3),
            Err(FsError::NameTooLong)
        );
        assert_eq!(
            fs.create_file("/a/b/c/d/e/f/g/h/i", OWNER, 3),
            Err(FsError::TooDeep)
        );
        assert_eq!(fs.create_file("/", OWNER, 3), Err(FsError::AlreadyExists));
        assert_eq!(fs.mkdir("/", OWNER, 3), Err(FsError::AlreadyExists));
        assert_eq!(
            fs.create_file("/missing/a", OWNER, 3),
            Err(FsError::NotFound)
        );
        assert_eq!(fs.mkdir("/file", OWNER, 3), Err(FsError::AlreadyExists));
        assert_eq!(
            fs.create_file("/file/x", OWNER, 3),
            Err(FsError::NotDirectory)
        );
        assert_eq!(
            fs.write_file("/dir", 0, b"x", OWNER, 3),
            Err(FsError::IsDirectory)
        );
        assert_eq!(
            fs.read_file("/dir", OWNER, &mut buffer),
            Err(FsError::IsDirectory)
        );
        assert_eq!(
            fs.list_dir("/file", OWNER, &mut [DirEntryInfo::EMPTY; MAX_DIR_ENTRIES]),
            Err(FsError::NotDirectory)
        );
        assert_eq!(fs.remove("/", OWNER, 3), Err(FsError::IsDirectory));
        assert_eq!(
            fs.rename("/file", "/dir", OWNER, 3),
            Err(FsError::AlreadyExists)
        );
        assert_eq!(
            fs.rename("/missing", "/new", OWNER, 3),
            Err(FsError::NotFound)
        );
    }

    #[test]
    fn interrupted_commit_recovers_the_previous_root() {
        let mut fs = mounted(64);
        fs.mkdir("/docs", OWNER, 10).unwrap();
        fs.create_file("/docs/a.txt", OWNER, 11).unwrap();
        fs.write_file("/docs/a.txt", 0, b"committed", OWNER, 12)
            .unwrap();
        let generation_before = fs.generation().unwrap();
        let flush_before = fs.device.flush_calls;
        fs.device.fail_flush_at = Some(flush_before + 1);
        assert_eq!(
            fs.write_file("/docs/a.txt", 0, b"uncommitted", OWNER, 13),
            Err(FsError::Io)
        );
        assert_eq!(fs.generation(), Some(generation_before));
        fs.device.fail_flush_at = None;
        let device = fs.into_device();
        let mut remounted = NovaFs::mount(device).unwrap();
        assert_eq!(remounted.state(), MountState::ReadWrite);
        assert_eq!(remounted.generation(), Some(generation_before));
        let mut buffer = [0u8; 16];
        let length = remounted
            .read_file("/docs/a.txt", OWNER, &mut buffer)
            .unwrap();
        assert_eq!(&buffer[..length], b"committed");
        remounted.verify().unwrap();
        fs_remount_can_continue(&mut remounted);
    }

    fn fs_remount_can_continue(fs: &mut NovaFs<MemDevice>) {
        fs.create_file("/after.txt", OWNER, 20).unwrap();
        fs.write_file("/after.txt", 0, b"new", OWNER, 21).unwrap();
        let mut buffer = [0u8; 8];
        let length = fs.read_file("/after.txt", OWNER, &mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"new");
    }

    #[test]
    fn torn_superblock_write_recovers_previous_commit() {
        let mut fs = mounted(64);
        fs.mkdir("/docs", OWNER, 1).unwrap();
        fs.create_file("/docs/a.txt", OWNER, 2).unwrap();
        fs.write_file("/docs/a.txt", 0, b"stable", OWNER, 3)
            .unwrap();
        let generation = fs.generation().unwrap();
        let active_slot = fs.active_slot;
        let target_slot: u8 = if active_slot == 0 { 1 } else { 0 };
        fs.device.tear_write_block = Some(u32::from(target_slot));
        assert_eq!(fs.create_file("/docs/lost.txt", OWNER, 4), Err(FsError::Io));
        fs.device.tear_write_block = None;
        let device = fs.into_device();
        let mut remounted = NovaFs::mount(device).unwrap();
        assert_eq!(remounted.state(), MountState::ReadWrite);
        assert_eq!(remounted.generation(), Some(generation));
        let mut buffer = [0u8; 8];
        let length = remounted
            .read_file("/docs/a.txt", OWNER, &mut buffer)
            .unwrap();
        assert_eq!(&buffer[..length], b"stable");
        assert_eq!(
            remounted.stat("/docs/lost.txt", OWNER),
            Err(FsError::NotFound)
        );
        remounted.verify().unwrap();
    }

    #[test]
    fn corrupt_metadata_mounts_read_only_without_repair() {
        let mut fs = mounted(32);
        fs.create_file("/a.txt", OWNER, 1).unwrap();
        fs.write_file("/a.txt", 0, b"hello", OWNER, 2).unwrap();
        let root_block = fs.superblock.unwrap().root_block;
        let mut device = fs.into_device();
        device.blocks[root_block as usize][100] ^= 0xff;
        let mut corrupt = NovaFs::mount(device).unwrap();
        assert_eq!(corrupt.state(), MountState::ReadOnlyCorrupt);
        assert_eq!(corrupt.generation(), Some(3));
        let mut buffer = [0u8; 8];
        assert_eq!(
            corrupt.read_file("/a.txt", OWNER, &mut buffer),
            Err(FsError::Corrupt)
        );
        assert_eq!(
            corrupt.create_file("/b.txt", OWNER, 3),
            Err(FsError::Corrupt)
        );
        assert_eq!(corrupt.fsync(), Err(FsError::Corrupt));
        assert_eq!(corrupt.verify(), Err(FsError::Corrupt));
        assert_eq!(
            corrupt.list_dir("/", OWNER, &mut [DirEntryInfo::EMPTY; MAX_DIR_ENTRIES]),
            Err(FsError::Corrupt)
        );

        let mut fs = mounted(32);
        fs.mkdir("/x", OWNER, 1).unwrap();
        let mut device = fs.into_device();
        device.blocks[0][20] ^= 0xff;
        device.blocks[1][20] ^= 0xff;
        let mut corrupt = NovaFs::mount(device).unwrap();
        assert_eq!(corrupt.state(), MountState::ReadOnlyCorrupt);
        assert_eq!(corrupt.generation(), None);
        assert_eq!(corrupt.verify(), Err(FsError::Corrupt));
        assert_eq!(corrupt.fsync(), Err(FsError::Corrupt));
    }

    #[test]
    fn unformatted_and_read_only_devices_are_handled() {
        assert!(matches!(
            NovaFs::mount(MemDevice::new(32)),
            Err(FsError::Unformatted)
        ));
        let mut fs = mounted(32);
        fs.create_file("/a.txt", OWNER, 1).unwrap();
        let mut device = fs.into_device();
        device.writable = false;
        let mut read_only = NovaFs::mount(device).unwrap();
        assert_eq!(read_only.state(), MountState::ReadOnly);
        assert_eq!(
            read_only.create_file("/b", OWNER, 2),
            Err(FsError::ReadOnly)
        );
        assert_eq!(read_only.fsync(), Err(FsError::ReadOnly));
        assert_eq!(read_only.verify().unwrap().files, 1);
        assert_eq!(
            read_only.read_file("/a.txt", OWNER, &mut [0u8; 4]).unwrap(),
            0
        );
        assert!(matches!(
            NovaFs::format(MemDevice::new(4), OWNER.uid, OWNER.gid),
            Err(FsError::UnsupportedGeometry)
        ));
    }

    #[test]
    fn disk_full_keeps_the_previous_tree_intact() {
        let mut fs = mounted(10);
        fs.create_file("/a.txt", OWNER, 1).unwrap();
        let mut wrote_any = false;
        let mut failure = None;
        for round in 0..20u32 {
            let data = [round as u8; 2000];
            let offset = u64::from(round) * 2000;
            match fs.write_file("/a.txt", offset, &data, OWNER, 2 + u64::from(round)) {
                Ok(()) => wrote_any = true,
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        assert!(wrote_any);
        assert_eq!(failure, Some(FsError::NoSpace));
        assert_eq!(fs.state(), MountState::ReadWrite);
        let stat = fs.stat("/a.txt", OWNER).unwrap();
        assert_eq!(stat.size, 12000);
        let mut buffer = vec![0u8; stat.size as usize];
        let length = fs.read_file("/a.txt", OWNER, &mut buffer).unwrap();
        assert_eq!(length, stat.size as usize);
        for round in 0..6usize {
            assert!(
                buffer[round * 2000..(round + 1) * 2000]
                    .iter()
                    .all(|byte| *byte == round as u8)
            );
        }
        let report = fs.verify().unwrap();
        assert_eq!(report.files, 1);
        let device = fs.into_device();
        let mut remounted = NovaFs::mount(device).unwrap();
        assert_eq!(remounted.state(), MountState::ReadWrite);
        remounted.verify().unwrap();
    }

    #[test]
    fn subtree_usage_counts_temp_quota_bytes() {
        let mut fs = mounted(64);
        fs.mkdir("/temp", OWNER, 1).unwrap();
        fs.mkdir("/temp/user", OWNER, 2).unwrap();
        fs.create_file("/temp/user/a.bin", OWNER, 3).unwrap();
        fs.write_file("/temp/user/a.bin", 0, b"12345", OWNER, 4)
            .unwrap();
        fs.create_file("/temp/user/b.bin", OWNER, 5).unwrap();
        fs.write_file("/temp/user/b.bin", 0, b"abcdef", OWNER, 6)
            .unwrap();
        let usage = fs.subtree_usage("/temp", OWNER).unwrap();
        assert_eq!(usage.files, 2);
        assert_eq!(usage.directories, 2);
        assert_eq!(usage.bytes, 11);
        assert_eq!(fs.subtree_usage("/temp", OTHER), Ok(usage));
    }

    struct ByteDisk {
        data: Vec<u8>,
    }

    impl ByteDisk {
        fn new(blocks: usize) -> Self {
            Self {
                data: vec![0u8; blocks * BLOCK_SIZE],
            }
        }
    }

    impl BlockDevice for ByteDisk {
        fn block_count(&self) -> u32 {
            (self.data.len() / BLOCK_SIZE) as u32
        }

        fn read_block(&mut self, index: u32, out: &mut [u8; BLOCK_SIZE]) -> Result<(), BlockError> {
            let start = index as usize * BLOCK_SIZE;
            let Some(source) = self.data.get(start..start + BLOCK_SIZE) else {
                return Err(BlockError::OutOfRange);
            };
            out.copy_from_slice(source);
            Ok(())
        }

        fn write_block(&mut self, index: u32, data: &[u8; BLOCK_SIZE]) -> Result<(), BlockError> {
            let start = index as usize * BLOCK_SIZE;
            let Some(target) = self.data.get_mut(start..start + BLOCK_SIZE) else {
                return Err(BlockError::OutOfRange);
            };
            target.copy_from_slice(data);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), BlockError> {
            Ok(())
        }
    }

    #[test]
    fn byte_backed_disk_persists_files_and_detects_data_block_corruption() {
        let mut fs = NovaFs::format(ByteDisk::new(32), OWNER.uid, OWNER.gid).unwrap();
        fs.mkdir("/system", OWNER, 1).unwrap();
        fs.create_file("/system/payload.bin", OWNER, 2).unwrap();
        let pattern = b"NOVA-DATA-CHECK-UNIQUE-PATTERN";
        let mut payload = vec![0u8; 9_000];
        payload[100..100 + pattern.len()].copy_from_slice(pattern);
        fs.write_file("/system/payload.bin", 0, &payload, OWNER, 3)
            .unwrap();
        fs.fsync().unwrap();
        let report = fs.fsck().unwrap();
        assert_eq!(report.files, 1);
        assert_eq!(report.data_blocks, 3);
        assert!(report.free_blocks > 0);

        // Remount through an on-disk byte buffer, not the in-memory helper.
        let disk = fs.into_device();
        let mut remounted = NovaFs::mount(disk).unwrap();
        let mut read_back = vec![0u8; payload.len()];
        assert_eq!(
            remounted
                .read_file("/system/payload.bin", OWNER, &mut read_back)
                .unwrap(),
            payload.len()
        );
        assert_eq!(read_back, payload);

        // Corrupt one byte in the data block and ensure both read and fsck
        // detect it instead of returning silently damaged bytes.
        let mut disk = remounted.into_device();
        let position = disk
            .data
            .windows(pattern.len())
            .position(|window| window == pattern)
            .unwrap();
        disk.data[position + 5] ^= 0x20;
        let mut damaged = NovaFs::mount(disk).unwrap();
        let mut output = vec![0u8; payload.len()];
        assert_eq!(
            damaged.read_file("/system/payload.bin", OWNER, &mut output),
            Err(FsError::Corrupt)
        );
        assert_eq!(damaged.fsck(), Err(FsError::Corrupt));
        // The superblock/root still mount; corruption is reported, never
        // silently zeroed or auto-repaired.
        assert_eq!(damaged.state(), MountState::ReadWrite);
    }

    static CRASH_BIG: [u8; 10_000] = [0x5A; 10_000];

    fn nova_crash_base() -> MemDevice {
        let mut fs = mounted(256);
        fs.mkdir("/docs", OWNER, 10).unwrap();
        fs.create_file("/docs/a.txt", OWNER, 11).unwrap();
        fs.write_file("/docs/a.txt", 0, b"committed", OWNER, 12)
            .unwrap();
        fs.create_file("/canary.txt", OWNER, 13).unwrap();
        fs.write_file("/canary.txt", 0, b"unrelated-canary", OWNER, 14)
            .unwrap();
        fs.create_file("/remove.txt", OWNER, 15).unwrap();
        fs.write_file("/remove.txt", 0, b"remove-me", OWNER, 16)
            .unwrap();
        fs.create_file("/rename.txt", OWNER, 17).unwrap();
        fs.write_file("/rename.txt", 0, b"rename-me", OWNER, 18)
            .unwrap();
        fs.fsync().unwrap();
        let mut device = fs.into_device();
        device.write_calls = 0;
        device.flush_calls = 0;
        device.fail_write_at = None;
        device.fail_flush_at = None;
        device.tear_write_block = None;
        device
    }

    type NovaCrashOperation = fn(&mut NovaFs<MemDevice>) -> Result<(), FsError>;

    type NovaSnapshot = Vec<(String, bool, Vec<u8>)>;

    fn nova_collect_dir(fs: &mut NovaFs<MemDevice>, path: &str, output: &mut NovaSnapshot) {
        let mut infos = [DirEntryInfo::EMPTY; MAX_DIR_ENTRIES];
        let count = fs
            .list_dir(path, OWNER, &mut infos)
            .unwrap_or_else(|error| panic!("snapshot list {path} failed: {error:?}"));
        for info in &infos[..count] {
            let name = info.name_str();
            let full = if path == "/" {
                format!("/{name}")
            } else {
                format!("{path}/{name}")
            };
            if info.kind == EntryKind::Directory {
                output.push((full.clone(), true, Vec::new()));
                nova_collect_dir(fs, &full, output);
            } else {
                let stat = fs
                    .stat(&full, OWNER)
                    .unwrap_or_else(|error| panic!("snapshot stat {full} failed: {error:?}"));
                let mut data = vec![0u8; stat.size as usize];
                let read = fs
                    .read_file(&full, OWNER, &mut data)
                    .unwrap_or_else(|error| panic!("snapshot read {full} failed: {error:?}"));
                data.truncate(read);
                output.push((full, false, data));
            }
        }
    }

    fn nova_snapshot(fs: &mut NovaFs<MemDevice>) -> NovaSnapshot {
        let mut output = Vec::new();
        nova_collect_dir(fs, "/", &mut output);
        output.sort_by(|left, right| left.0.cmp(&right.0));
        output
    }

    fn snapshot_has_file(snapshot: &NovaSnapshot, path: &str, content: &[u8]) -> bool {
        snapshot
            .iter()
            .any(|entry| entry.0 == path && !entry.1 && entry.2.as_slice() == content)
    }

    fn check_nova_crash_recovery(
        device: MemDevice,
        old_generation: u64,
        expected_generation: u64,
        old_snapshot: &NovaSnapshot,
        expected_snapshot: &NovaSnapshot,
        operation: &str,
        fault: &str,
        index: u32,
    ) {
        let mut recovered = NovaFs::mount(device).unwrap_or_else(|error| {
            panic!("{operation}: NovaFS remount failed after {fault} fault {index}: {error:?}")
        });
        assert_eq!(
            recovered.state(),
            MountState::ReadWrite,
            "{operation}: unexpected mount state after {fault} fault {index}"
        );
        recovered.verify().unwrap_or_else(|error| {
            panic!("{operation}: verify failed after {fault} fault {index}: {error:?}")
        });
        recovered.fsck().unwrap_or_else(|error| {
            panic!("{operation}: fsck failed after {fault} fault {index}: {error:?}")
        });
        let generation = recovered.generation().unwrap();
        assert!(
            generation == old_generation || generation == expected_generation,
            "{operation}: unexpected generation {generation} after {fault} fault {index}; expected {old_generation} or {expected_generation}"
        );
        let snapshot = nova_snapshot(&mut recovered);
        if generation == old_generation {
            assert!(
                snapshot == *old_snapshot,
                "{operation}: generation {generation} after {fault} fault {index} is not the complete previous state"
            );
        } else {
            assert_eq!(
                expected_generation, generation,
                "{operation}: new-state check used wrong generation after {fault} fault {index}"
            );
            assert!(
                snapshot == *expected_snapshot,
                "{operation}: generation {generation} after {fault} fault {index} is not the complete new state"
            );
        }
        assert!(
            snapshot_has_file(&snapshot, "/canary.txt", b"unrelated-canary"),
            "{operation}: unrelated canary changed after {fault} fault {index}"
        );
        assert!(
            snapshot_has_file(&snapshot, "/docs/a.txt", b"committed")
                || snapshot_has_file(&snapshot, "/docs/a.txt", b"committed-extension")
                || snapshot_has_file(&snapshot, "/docs/a.txt", b"replaced-content")
                || snapshot_has_file(&snapshot, "/docs/a.txt", b"com")
                || snapshot_has_file(&snapshot, "/docs/a.txt", &CRASH_BIG),
            "{operation}: base file is missing or has unexpected content after {fault} fault {index}"
        );
    }

    fn sweep_nova_operation(operation_name: &str, operation: NovaCrashOperation) {
        let base = nova_crash_base();
        let mut old_fs = NovaFs::mount(base.clone()).unwrap();
        let old_generation = old_fs.generation().unwrap();
        let old_snapshot = nova_snapshot(&mut old_fs);
        assert!(snapshot_has_file(
            &old_snapshot,
            "/docs/a.txt",
            b"committed"
        ));
        assert!(snapshot_has_file(
            &old_snapshot,
            "/canary.txt",
            b"unrelated-canary"
        ));

        // Compute the complete successful result so every interrupted run can
        // be compared against exactly the previous or complete new state.
        let mut expected_fs = NovaFs::mount(base.clone()).unwrap();
        operation(&mut expected_fs).unwrap_or_else(|error| {
            panic!("{operation_name}: fault-free operation failed: {error:?}")
        });
        let expected_generation = expected_fs.generation().unwrap();
        let expected_snapshot = nova_snapshot(&mut expected_fs);

        for write_fault in [true, false] {
            let mut index = 1u32;
            loop {
                let mut fs = NovaFs::mount(base.clone()).unwrap();
                fs.device.write_calls = 0;
                fs.device.flush_calls = 0;
                if write_fault {
                    fs.device.fail_write_at = Some(index);
                } else {
                    fs.device.fail_flush_at = Some(index);
                }
                let result = operation(&mut fs);
                let triggered = if write_fault {
                    fs.device.write_calls >= index
                } else {
                    fs.device.flush_calls >= index
                };
                let fault = if write_fault { "write" } else { "flush" };
                if triggered {
                    assert!(
                        result.is_err(),
                        "{operation_name}: {fault} fault {index} was not reported"
                    );
                    let mut device = fs.device.clone();
                    device.fail_write_at = None;
                    device.fail_flush_at = None;
                    device.tear_write_block = None;
                    device.write_calls = 0;
                    device.flush_calls = 0;
                    drop(fs);
                    check_nova_crash_recovery(
                        device,
                        old_generation,
                        expected_generation,
                        &old_snapshot,
                        &expected_snapshot,
                        operation_name,
                        fault,
                        index,
                    );
                    index += 1;
                    assert!(
                        index < 1024,
                        "{operation_name}: {fault} fault sweep did not converge"
                    );
                } else {
                    assert!(
                        result.is_ok(),
                        "{operation_name}: failed without hitting {fault} fault {index}: {result:?}"
                    );
                    break;
                }
            }
        }
    }

    #[test]
    fn interrupted_mutations_recover_previous_or_complete_novafs_state() {
        sweep_nova_operation("create", |fs| fs.create_file("/created.txt", OWNER, 100));
        sweep_nova_operation("mkdir", |fs| fs.mkdir("/newdir", OWNER, 101));
        sweep_nova_operation("extend", |fs| {
            fs.write_file("/docs/a.txt", 9, b"-extension", OWNER, 102)
        });
        sweep_nova_operation("rewrite", |fs| {
            fs.write_file("/docs/a.txt", 0, b"replaced-content", OWNER, 103)
        });
        sweep_nova_operation("big_write", |fs| {
            fs.write_file("/docs/a.txt", 0, &CRASH_BIG, OWNER, 104)
        });
        sweep_nova_operation("truncate", |fs| {
            fs.truncate_file("/docs/a.txt", 3, OWNER, 105)
        });
        sweep_nova_operation("delete", |fs| fs.remove("/remove.txt", OWNER, 106));
        sweep_nova_operation("rename", |fs| {
            fs.rename("/rename.txt", "/renamed.txt", OWNER, 107)
        });
        sweep_nova_operation("flush", |fs| fs.fsync());
    }
}
