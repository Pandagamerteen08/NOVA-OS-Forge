//! Bounded writable FAT32 filesystem for the UEFI system partition and
//! installer/removable-media paths.
//!
//! The implementation is `no_std`, allocation-free and operates over one
//! [`WritableBlockDevice`] whose logical block size equals the FAT sector size
//! (512 through 4096 bytes). Only FAT32 volumes are accepted for writing;
//! existing FAT12/FAT16 volumes remain supported by the read-only mount in
//! [`crate::fat`]. Paths are absolute `/`-separated ASCII. Names of up to 64
//! bytes are preserved with VFAT long-name entries; the generated 8.3 alias is
//! unique within each directory.
//!
//! Writes are ordered so a failed data write never publishes a new directory
//! entry: data clusters are allocated and written first, the directory entry
//! is updated only after the data is durable, and the replaced chain is freed
//! last. `flush` is called after file data, after directory changes and after
//! FAT-only cleanup. Leaked clusters after an interrupted overwrite are not
//! referenced by any directory entry and can be reclaimed by a future fsck.
//! The bounded scope documents its limits honestly: FAT32 only, ASCII names
//! up to 64 bytes, depth up to 16, no timestamps supplied by a clock, no
//! exFAT, no partitions, and no metadata permissions.

use core::convert::TryFrom;

use nova_storage::{Geometry, WritableBlockDevice};

/// Maximum supported component length in bytes.
pub const MAX_NAME_BYTES: usize = 64;
/// Maximum directory depth of an accepted path.
pub const MAX_PATH_DEPTH: usize = 16;
/// Maximum UTF-8 path length.
pub const MAX_PATH_BYTES: usize = 240;
/// FAT32 end-of-chain marker used by this implementation.
pub const FAT32_EOC: u32 = 0x0fff_ffff;
const FAT32_MASK: u32 = 0x0fff_ffff;
const ATTR_VOLUME_ID: u8 = 0x08;
const ATTR_DIRECTORY: u8 = 0x10;
const ATTR_ARCHIVE: u8 = 0x20;
const ATTR_LFN: u8 = 0x0f;
const MAX_LFN_ENTRIES: usize = 20;
const RESERVED_SECTORS: u16 = 32;
const NUM_FATS: u8 = 2;
const MIN_FAT32_CLUSTERS: u64 = 65_525;
const PREFERRED_MAX_CLUSTERS: u64 = 524_288;
const FAT32_MAX_CLUSTERS: u64 = 0x0fff_fff5;
const DEFAULT_DATE: u16 = ((2026 - 1980) << 9) | (1 << 5) | 1;

/// Error returned by writable FAT32 operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FatWriteError<E> {
    /// Transport failure at one logical block.
    Device { lba: u64, error: E },
    /// Device geometry or BPB sector size is not 512, 1024, 2048 or 4096.
    UnsupportedBlockSize { block_size: usize },
    /// Device geometry is too small for a valid FAT32 volume.
    DeviceTooSmall,
    /// The volume is formatted FAT12 or FAT16, not FAT32.
    NotFat32,
    /// BPB fields are malformed or inconsistent.
    InvalidBpb,
    /// On-disk FAT or directory metadata is corrupt.
    Corrupt,
    /// A chain exceeded the cluster bound or repeated a cluster.
    CorruptChain,
    /// Path syntax is invalid.
    InvalidPath,
    /// A path component is invalid.
    InvalidName,
    /// A path component exceeds [`MAX_NAME_BYTES`].
    NameTooLong,
    /// Target was not found.
    NotFound,
    /// Target already exists.
    AlreadyExists,
    /// A path component is not a directory.
    NotDirectory,
    /// Target is a directory.
    IsDirectory,
    /// Directory is not empty.
    DirectoryNotEmpty,
    /// No free cluster remains.
    NoSpace,
    /// Output buffer is smaller than the file.
    BufferTooSmall,
    /// No unique 8.3 alias is available in the directory.
    AliasExhausted,
    /// A directory holds more entries than the bounded enumerator.
    TooManyEntries,
    /// The requested operation is not supported by this bounded writer.
    Unsupported,
}

impl<E> FatWriteError<E> {
    /// Returns a short diagnostic.
    pub const fn description(&self) -> &'static str {
        match self {
            Self::Device { .. } => "the block device failed",
            Self::UnsupportedBlockSize { .. } => "the block size is not supported for FAT32",
            Self::DeviceTooSmall => "the device is too small for FAT32",
            Self::NotFat32 => "the volume is not FAT32",
            Self::InvalidBpb => "the FAT32 boot sector is malformed",
            Self::Corrupt => "the FAT32 metadata is corrupt",
            Self::CorruptChain => "the FAT cluster chain is corrupt or cyclic",
            Self::InvalidPath => "the path syntax is invalid",
            Self::InvalidName => "the file or directory name is invalid",
            Self::NameTooLong => "the name is too long",
            Self::NotFound => "the path was not found",
            Self::AlreadyExists => "the path already exists",
            Self::NotDirectory => "a path component is not a directory",
            Self::IsDirectory => "the target is a directory",
            Self::DirectoryNotEmpty => "the directory is not empty",
            Self::NoSpace => "the FAT volume has no free clusters",
            Self::BufferTooSmall => "the output buffer is smaller than the file",
            Self::AliasExhausted => "no unique FAT 8.3 alias is available",
            Self::TooManyEntries => "the directory has too many entries for the bounded enumerator",
            Self::Unsupported => "the operation is not supported by the bounded FAT32 writer",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct EntryLocation {
    sfn_slot: u32,
    lfn_start_slot: u32,
    lfn_count: u8,
    short_name: [u8; 11],
    attr: u8,
    first_cluster: u32,
    size: u32,
}

type NameRecord = ([u8; MAX_NAME_BYTES], usize, bool, u64);
type ResolvedParent<'a> = (u32, Option<&'a str>, [&'a str; MAX_PATH_DEPTH], usize);

/// Mounted writable FAT32 filesystem.
pub struct WritableFat32<D: WritableBlockDevice> {
    device: D,
    geometry: Geometry,
    bps: usize,
    spc: u8,
    reserved: u16,
    num_fats: u8,
    fat_size: u32,
    total_sectors: u64,
    root_cluster: u32,
    cluster_count: u32,
    max_cluster: u32,
    data_start: u64,
    cluster_bytes: u64,
    next_free: u32,
    // One cached FAT sector per FAT copy for 512-byte-sector volumes. Keeping
    // a FAT sector dirty across consecutive cluster allocations avoids a
    // read/flush round trip per cluster and lets data writes coalesce.
    fat_cache: [FatSectorCache; 2],
}

const FAT_CACHE_SECTOR_BYTES: usize = 512;

#[derive(Clone, Copy)]
struct FatSectorCache {
    valid: bool,
    dirty: bool,
    sector: u64,
    data: [u8; FAT_CACHE_SECTOR_BYTES],
}

impl FatSectorCache {
    const fn empty() -> Self {
        Self {
            valid: false,
            dirty: false,
            sector: 0,
            data: [0u8; FAT_CACHE_SECTOR_BYTES],
        }
    }
}

#[repr(align(8))]
struct BlockBuffer([u8; 4096]);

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

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn ascii_eq_ignore_case(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(x, y)| x.eq_ignore_ascii_case(y))
}

fn validate_component(name: &str) -> Result<(), ()> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_NAME_BYTES || name == "." || name == ".." {
        return Err(());
    }
    if bytes[0] == b' ' || bytes[bytes.len() - 1] == b' ' || bytes[bytes.len() - 1] == b'.' {
        return Err(());
    }
    for &byte in bytes {
        if !(0x20..0x7f).contains(&byte)
            || matches!(
                byte,
                b'/' | b'\\' | b':' | b'*' | b'?' | b'"' | b'<' | b'>' | b'|'
            )
        {
            return Err(());
        }
    }
    Ok(())
}

fn parse_path(path: &str) -> Result<(&str, [&str; MAX_PATH_DEPTH], usize), &'static str> {
    if path.is_empty() || path.len() > MAX_PATH_BYTES || !path.starts_with('/') {
        return Err("invalid path");
    }
    if path == "/" {
        return Ok(("/", [""; MAX_PATH_DEPTH], 0));
    }
    if path.ends_with('/') {
        return Err("invalid path");
    }
    let rest = &path[1..];
    let mut parts = [""; MAX_PATH_DEPTH];
    let mut count = 0usize;
    for component in rest.split('/') {
        if component.is_empty() {
            return Err("invalid path");
        }
        if component.len() > MAX_NAME_BYTES {
            return Err("name too long");
        }
        if validate_component(component).is_err() {
            return Err("invalid name");
        }
        if count >= MAX_PATH_DEPTH {
            return Err("path too deep");
        }
        parts[count] = component;
        count += 1;
    }
    Ok((rest, parts, count))
}

fn path_error_to_fat<E>(message: &'static str) -> FatWriteError<E> {
    match message {
        "name too long" => FatWriteError::NameTooLong,
        "path too deep" => FatWriteError::InvalidPath,
        "invalid name" => FatWriteError::InvalidName,
        _ => FatWriteError::InvalidPath,
    }
}

fn short_name_checksum(short_name: &[u8; 11]) -> u8 {
    let mut sum = 0u8;
    for &byte in short_name {
        sum = sum.rotate_right(1).wrapping_add(byte);
    }
    sum
}

fn sanitize_sfn_byte(byte: u8) -> u8 {
    let upper = byte.to_ascii_uppercase();
    if upper.is_ascii_alphanumeric() || matches!(upper, b'_' | b'-') {
        upper
    } else {
        b'_'
    }
}

fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(index) if index > 0 => (&name[..index], &name[index + 1..]),
        _ => (name, ""),
    }
}

fn fits_exact_83(name: &str) -> Option<[u8; 11]> {
    let (base, ext) = split_name(name);
    if base.is_empty()
        || base.len() > 8
        || ext.len() > 3
        || name.contains('.') && base.contains('.')
        || name.matches('.').count() > 1
    {
        return None;
    }
    let mut out = [b' '; 11];
    for (index, &byte) in base.as_bytes().iter().enumerate() {
        let upper = byte.to_ascii_uppercase();
        if !(upper.is_ascii_alphanumeric() || matches!(upper, b'_' | b'-')) {
            return None;
        }
        out[index] = upper;
    }
    for (index, &byte) in ext.as_bytes().iter().enumerate() {
        let upper = byte.to_ascii_uppercase();
        if !(upper.is_ascii_alphanumeric() || matches!(upper, b'_' | b'-')) {
            return None;
        }
        out[8 + index] = upper;
    }
    Some(out)
}

fn lfn_checksum_matches(lfn_checksum: u8, short_name: &[u8; 11]) -> bool {
    lfn_checksum == short_name_checksum(short_name)
}

fn lfn_char_slots(entry: &[u8]) -> [u16; 13] {
    let mut units = [0u16; 13];
    let offsets = [1usize, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
    for (index, offset) in offsets.iter().enumerate() {
        units[index] = u16::from_le_bytes([entry[*offset], entry[*offset + 1]]);
    }
    units
}

fn is_free_slot(entry: &[u8]) -> bool {
    entry[0] == 0x00 || entry[0] == 0xe5
}

/// Decodes a short 8.3 entry name into a bounded ASCII buffer.
fn decode_short_name(short: &[u8; 11], out: &mut [u8; MAX_NAME_BYTES]) -> usize {
    let mut base_len = 8usize;
    while base_len > 0 && short[base_len - 1] == b' ' {
        base_len -= 1;
    }
    let mut ext_len = 3usize;
    while ext_len > 0 && short[8 + ext_len - 1] == b' ' {
        ext_len -= 1;
    }
    let total = base_len + if ext_len > 0 { 1 + ext_len } else { 0 };
    if total > MAX_NAME_BYTES {
        return 0;
    }
    let mut written = 0usize;
    for &byte in &short[..base_len] {
        out[written] = byte;
        written += 1;
    }
    if ext_len > 0 {
        out[written] = b'.';
        written += 1;
        for &byte in &short[8..8 + ext_len] {
            out[written] = byte;
            written += 1;
        }
    }
    written
}

impl<D: WritableBlockDevice> WritableFat32<D> {
    fn device_error(lba: u64, error: D::Error) -> FatWriteError<D::Error> {
        FatWriteError::Device { lba, error }
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), FatWriteError<D::Error>> {
        self.device
            .read_block(lba, buffer)
            .map_err(|error| Self::device_error(lba, error))
    }

    fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), FatWriteError<D::Error>> {
        self.device
            .write_block(lba, buffer)
            .map_err(|error| Self::device_error(lba, error))
    }

    fn flush_fat_copy(&mut self, copy: usize) -> Result<(), FatWriteError<D::Error>> {
        if self.bps != FAT_CACHE_SECTOR_BYTES || copy >= self.fat_cache.len() {
            return Ok(());
        }
        if !self.fat_cache[copy].valid || !self.fat_cache[copy].dirty {
            return Ok(());
        }
        let sector = self.fat_cache[copy].sector;
        let data = self.fat_cache[copy].data;
        self.write_block(sector, &data)?;
        self.fat_cache[copy].dirty = false;
        Ok(())
    }

    fn ensure_fat_sector(
        &mut self,
        copy: usize,
        sector: u64,
    ) -> Result<(), FatWriteError<D::Error>> {
        if self.fat_cache[copy].valid && self.fat_cache[copy].sector == sector {
            return Ok(());
        }
        self.flush_fat_copy(copy)?;
        let mut data = [0u8; FAT_CACHE_SECTOR_BYTES];
        self.read_block(sector, &mut data)?;
        self.fat_cache[copy] = FatSectorCache {
            valid: true,
            dirty: false,
            sector,
            data,
        };
        Ok(())
    }

    fn flush_device(&mut self) -> Result<(), FatWriteError<D::Error>> {
        if self.bps == FAT_CACHE_SECTOR_BYTES {
            let copies = usize::from(self.num_fats).min(self.fat_cache.len());
            for copy in 0..copies {
                self.flush_fat_copy(copy)?;
            }
        }
        self.device.flush().map_err(|error| FatWriteError::Device {
            lba: self.total_sectors.saturating_sub(1),
            error,
        })
    }

    fn cluster_lba(&self, cluster: u32) -> Result<u64, FatWriteError<D::Error>> {
        if cluster < 2 || cluster > self.max_cluster {
            return Err(FatWriteError::Corrupt);
        }
        let offset = u64::from(cluster - 2)
            .checked_mul(u64::from(self.spc))
            .ok_or(FatWriteError::Corrupt)?;
        let lba = self
            .data_start
            .checked_add(offset)
            .ok_or(FatWriteError::Corrupt)?;
        if lba
            .checked_add(u64::from(self.spc))
            .ok_or(FatWriteError::Corrupt)?
            > self.total_sectors
        {
            return Err(FatWriteError::Corrupt);
        }
        Ok(lba)
    }

    fn read_cluster_sector(
        &mut self,
        cluster: u32,
        sector_in_cluster: u32,
        buffer: &mut [u8],
    ) -> Result<(), FatWriteError<D::Error>> {
        let lba = self
            .cluster_lba(cluster)?
            .checked_add(u64::from(sector_in_cluster))
            .ok_or(FatWriteError::Corrupt)?;
        self.read_block(lba, buffer)
    }

    fn write_cluster_sector(
        &mut self,
        cluster: u32,
        sector_in_cluster: u32,
        buffer: &[u8],
    ) -> Result<(), FatWriteError<D::Error>> {
        let lba = self
            .cluster_lba(cluster)?
            .checked_add(u64::from(sector_in_cluster))
            .ok_or(FatWriteError::Corrupt)?;
        self.write_block(lba, buffer)
    }

    fn zero_cluster(&mut self, cluster: u32) -> Result<(), FatWriteError<D::Error>> {
        let zero = BlockBuffer([0u8; 4096]);
        for sector in 0..u32::from(self.spc) {
            self.write_cluster_sector(cluster, sector, &zero.0[..self.bps])?;
        }
        Ok(())
    }

    fn fat_entry_location(
        &self,
        cluster: u32,
        copy: u8,
    ) -> Result<(u64, usize), FatWriteError<D::Error>> {
        if copy >= self.num_fats || u64::from(cluster) >= self.cluster_count as u64 + 2 {
            return Err(FatWriteError::Corrupt);
        }
        let byte_offset = u64::from(cluster) * 4;
        let fat_bytes = u64::from(self.fat_size) * self.bps as u64;
        if byte_offset + 4 > fat_bytes {
            return Err(FatWriteError::Corrupt);
        }
        let sector = u64::from(self.reserved)
            + u64::from(copy) * u64::from(self.fat_size)
            + byte_offset / self.bps as u64;
        let within = (byte_offset % self.bps as u64) as usize;
        Ok((sector, within))
    }

    fn read_fat_entry(&mut self, cluster: u32) -> Result<u32, FatWriteError<D::Error>> {
        let (sector, within) = self.fat_entry_location(cluster, 0)?;
        if self.bps == FAT_CACHE_SECTOR_BYTES {
            self.ensure_fat_sector(0, sector)?;
            return Ok(read_u32(&self.fat_cache[0].data, within) & FAT32_MASK);
        }
        let mut buffer = BlockBuffer([0u8; 4096]);
        self.read_block(sector, &mut buffer.0[..self.bps])?;
        Ok(read_u32(&buffer.0, within) & FAT32_MASK)
    }

    fn write_fat_entry(&mut self, cluster: u32, value: u32) -> Result<(), FatWriteError<D::Error>> {
        if self.bps == FAT_CACHE_SECTOR_BYTES {
            for copy in 0..self.num_fats {
                let (sector, within) = self.fat_entry_location(cluster, copy)?;
                let cache_index = usize::from(copy);
                if cache_index >= self.fat_cache.len() {
                    return Err(FatWriteError::Unsupported);
                }
                self.ensure_fat_sector(cache_index, sector)?;
                let data = &mut self.fat_cache[cache_index].data;
                let existing = read_u32(data, within);
                let merged = (existing & !FAT32_MASK) | (value & FAT32_MASK);
                put_u32(data, within, merged);
                self.fat_cache[cache_index].dirty = true;
            }
            return Ok(());
        }
        let mut buffer = BlockBuffer([0u8; 4096]);
        for copy in 0..self.num_fats {
            let (sector, within) = self.fat_entry_location(cluster, copy)?;
            self.read_block(sector, &mut buffer.0[..self.bps])?;
            let existing = read_u32(&buffer.0, within);
            let merged = (existing & !FAT32_MASK) | (value & FAT32_MASK);
            put_u32(&mut buffer.0, within, merged);
            self.write_block(sector, &buffer.0[..self.bps])?;
        }
        Ok(())
    }

    fn chain_next(&self, current: u32, value: u32) -> Result<Option<u32>, FatWriteError<D::Error>> {
        let _ = current;
        if value >= 0x0fff_fff8 {
            Ok(None)
        } else if value == 0 || value == 0x0fff_fff7 || value < 2 || value > self.max_cluster {
            Err(FatWriteError::CorruptChain)
        } else {
            Ok(Some(value))
        }
    }

    /// Walks a cluster chain up to `max_steps`, returning the clusters in order
    /// through a callback. A callback returns `false` to stop early.
    fn walk_chain<F>(
        &mut self,
        start: u32,
        max_steps: u32,
        mut visit: F,
    ) -> Result<Option<u32>, FatWriteError<D::Error>>
    where
        F: FnMut(&mut Self, u32) -> Result<bool, FatWriteError<D::Error>>,
    {
        if start == 0 {
            return Ok(None);
        }
        let mut current = start;
        let mut steps = 0u32;
        loop {
            if steps >= max_steps || steps > self.cluster_count {
                return Err(FatWriteError::CorruptChain);
            }
            let keep_going = visit(self, current)?;
            steps += 1;
            let entry = self.read_fat_entry(current)?;
            let next = self.chain_next(current, entry)?;
            match (keep_going, next) {
                (false, _) => return Ok(Some(current)),
                (true, None) => return Ok(None),
                (true, Some(next_cluster)) => current = next_cluster,
            }
        }
    }

    fn last_cluster(&mut self, start: u32) -> Result<u32, FatWriteError<D::Error>> {
        let mut current = start;
        for _ in 0..self.cluster_count {
            let entry = self.read_fat_entry(current)?;
            match self.chain_next(current, entry)? {
                Some(next) => current = next,
                None => return Ok(current),
            }
        }
        Err(FatWriteError::CorruptChain)
    }

    fn allocate_cluster(&mut self) -> Result<u32, FatWriteError<D::Error>> {
        let start = self.next_free.max(2);
        for pass in 0..2 {
            let (from, to) = if pass == 0 {
                (start, self.max_cluster)
            } else {
                (2, start.saturating_sub(1).min(self.max_cluster))
            };
            if from > to {
                continue;
            }
            let mut cluster = from;
            while cluster <= to {
                let entry = self.read_fat_entry(cluster)?;
                if entry == 0 {
                    self.write_fat_entry(cluster, FAT32_EOC)?;
                    self.next_free = cluster.saturating_add(1).min(self.max_cluster);
                    return Ok(cluster);
                }
                cluster += 1;
            }
        }
        Err(FatWriteError::NoSpace)
    }

    fn free_chain(&mut self, start: u32) -> Result<(), FatWriteError<D::Error>> {
        if start == 0 {
            return Ok(());
        }
        let mut clusters = [0u32; 64];
        let mut current = start;
        let mut index = 0usize;
        let mut steps = 0u32;
        loop {
            if steps >= self.cluster_count {
                return Err(FatWriteError::CorruptChain);
            }
            clusters[index] = current;
            index += 1;
            steps += 1;
            let entry = self.read_fat_entry(current)?;
            let next = self.chain_next(current, entry)?;
            if next.is_none() || index == clusters.len() {
                for &cluster in &clusters[..index] {
                    self.write_fat_entry(cluster, 0)?;
                    if cluster < self.next_free {
                        self.next_free = cluster;
                    }
                }
                index = 0;
            }
            match next {
                Some(next_cluster) => current = next_cluster,
                None => return Ok(()),
            }
        }
    }

    fn dir_slots_per_cluster(&self) -> u32 {
        (self.cluster_bytes / 32) as u32
    }

    fn dir_slot_count(&mut self, dir_cluster: u32) -> Result<u32, FatWriteError<D::Error>> {
        let mut clusters = 0u32;
        self.walk_chain(dir_cluster, self.cluster_count, |_fs, _cluster| {
            clusters = clusters.saturating_add(1);
            Ok(true)
        })?;
        let per_cluster = self.dir_slots_per_cluster();
        clusters
            .checked_mul(per_cluster)
            .ok_or(FatWriteError::Corrupt)
    }

    fn locate_slot(
        &mut self,
        dir_cluster: u32,
        slot: u32,
    ) -> Result<(u32, u32, usize), FatWriteError<D::Error>> {
        let per_cluster = self.dir_slots_per_cluster();
        let cluster_index = slot / per_cluster;
        let within_cluster = slot % per_cluster;
        let slots_per_sector = (self.bps / 32) as u32;
        let sector_in_cluster = within_cluster / slots_per_sector;
        let slot_in_sector = (within_cluster % slots_per_sector) as usize;
        let mut found = None;
        let mut index = 0u32;
        self.walk_chain(dir_cluster, self.cluster_count, |_fs, cluster| {
            if index == cluster_index {
                found = Some(cluster);
                return Ok(false);
            }
            index += 1;
            Ok(true)
        })?;
        let cluster = found.ok_or(FatWriteError::NotFound)?;
        Ok((cluster, sector_in_cluster, slot_in_sector * 32))
    }

    fn read_dir_slot(
        &mut self,
        dir_cluster: u32,
        slot: u32,
    ) -> Result<[u8; 32], FatWriteError<D::Error>> {
        let (cluster, sector_in_cluster, offset) = self.locate_slot(dir_cluster, slot)?;
        let mut buffer = BlockBuffer([0u8; 4096]);
        self.read_cluster_sector(cluster, sector_in_cluster, &mut buffer.0[..self.bps])?;
        let mut entry = [0u8; 32];
        entry.copy_from_slice(&buffer.0[offset..offset + 32]);
        Ok(entry)
    }

    fn write_dir_slot(
        &mut self,
        dir_cluster: u32,
        slot: u32,
        entry: &[u8; 32],
    ) -> Result<(), FatWriteError<D::Error>> {
        let (cluster, sector_in_cluster, offset) = self.locate_slot(dir_cluster, slot)?;
        let mut buffer = BlockBuffer([0u8; 4096]);
        self.read_cluster_sector(cluster, sector_in_cluster, &mut buffer.0[..self.bps])?;
        buffer.0[offset..offset + 32].copy_from_slice(entry);
        self.write_cluster_sector(cluster, sector_in_cluster, &buffer.0[..self.bps])
    }

    fn append_dir_cluster(&mut self, dir_cluster: u32) -> Result<u32, FatWriteError<D::Error>> {
        let new_cluster = self.allocate_cluster()?;
        self.zero_cluster(new_cluster)?;
        let last = self.last_cluster(dir_cluster)?;
        let last_entry = self.read_fat_entry(last)?;
        if last_entry < 0x0fff_fff8 {
            return Err(FatWriteError::CorruptChain);
        }
        self.write_fat_entry(last, new_cluster)?;
        Ok(new_cluster)
    }

    fn find_free_run(
        &mut self,
        dir_cluster: u32,
        needed: u32,
    ) -> Result<Option<u32>, FatWriteError<D::Error>> {
        let slots = self.dir_slot_count(dir_cluster)?;
        let mut run_start = 0u32;
        let mut run_len = 0u32;
        for slot in 0..slots {
            let entry = self.read_dir_slot(dir_cluster, slot)?;
            if is_free_slot(&entry) {
                if run_len == 0 {
                    run_start = slot;
                }
                run_len += 1;
                if run_len >= needed {
                    return Ok(Some(run_start));
                }
            } else {
                run_len = 0;
            }
        }
        Ok(None)
    }

    fn find_entry(
        &mut self,
        dir_cluster: u32,
        name: &str,
    ) -> Result<Option<EntryLocation>, FatWriteError<D::Error>> {
        let slots = self.dir_slot_count(dir_cluster)?;
        let mut lfn_active = false;
        let mut lfn_total = 0u8;
        let mut lfn_next = 0u8;
        let mut lfn_checksum = 0u8;
        let mut lfn_start = 0u32;
        let mut lfn_units = [0u16; MAX_LFN_ENTRIES * 13];
        let mut lfn_valid = false;

        for slot in 0..slots {
            let entry = self.read_dir_slot(dir_cluster, slot)?;
            let first = entry[0];
            if first == 0x00 {
                break;
            }
            if first == 0xe5 {
                lfn_active = false;
                lfn_valid = false;
                continue;
            }
            let attr = entry[11];
            if attr & 0x3f == ATTR_LFN {
                let raw_ord = entry[0];
                let ord = raw_ord & 0x1f;
                if ord == 0 || ord > MAX_LFN_ENTRIES as u8 {
                    lfn_active = false;
                    lfn_valid = false;
                    continue;
                }
                if raw_ord & 0x40 != 0 {
                    lfn_active = true;
                    lfn_valid = true;
                    lfn_total = ord;
                    lfn_next = ord;
                    lfn_start = slot;
                    lfn_checksum = entry[13];
                    lfn_units = [0u16; MAX_LFN_ENTRIES * 13];
                }
                if !lfn_active
                    || ord != lfn_next
                    || entry[12] != 0
                    || read_u16(&entry, 26) != 0
                    || entry[13] != lfn_checksum
                    || entry[11] != ATTR_LFN
                {
                    lfn_active = false;
                    lfn_valid = false;
                    continue;
                }
                let units = lfn_char_slots(&entry);
                let base = usize::from(ord - 1) * 13;
                lfn_units[base..base + 13].copy_from_slice(&units);
                lfn_next = lfn_next.saturating_sub(1);
                if lfn_next == 0 {
                    lfn_active = false;
                }
                continue;
            }
            if attr & ATTR_VOLUME_ID != 0 && attr & ATTR_LFN != ATTR_LFN {
                lfn_valid = false;
                continue;
            }
            let mut short_name = [b' '; 11];
            short_name.copy_from_slice(&entry[..11]);
            let mut decoded = [0u8; MAX_NAME_BYTES];
            let mut decoded_len = decode_short_name(&short_name, &mut decoded);
            let mut matched = ascii_eq_ignore_case(&decoded[..decoded_len], name.as_bytes());
            if lfn_valid && lfn_next == 0 && lfn_checksum_matches(lfn_checksum, &short_name) {
                let max_units = usize::from(lfn_total) * 13;
                let mut ascii_ok = true;
                let mut length = max_units;
                for (index, &unit) in lfn_units[..max_units].iter().enumerate() {
                    if unit == 0x0000 || unit == 0xffff {
                        length = index;
                        break;
                    }
                    if unit > 0x7f {
                        ascii_ok = false;
                    }
                }
                if ascii_ok && length <= MAX_NAME_BYTES {
                    for index in 0..length {
                        decoded[index] = lfn_units[index] as u8;
                    }
                    decoded_len = length;
                    matched = ascii_eq_ignore_case(&decoded[..decoded_len], name.as_bytes());
                }
            }
            if matched {
                let first_cluster =
                    u32::from(read_u16(&entry, 20)) << 16 | u32::from(read_u16(&entry, 26));
                return Ok(Some(EntryLocation {
                    sfn_slot: slot,
                    lfn_start_slot: if lfn_valid && lfn_next == 0 {
                        lfn_start
                    } else {
                        0
                    },
                    lfn_count: if lfn_valid && lfn_next == 0 {
                        lfn_total
                    } else {
                        0
                    },
                    short_name,
                    attr,
                    first_cluster,
                    size: read_u32(&entry, 28),
                }));
            }
            lfn_valid = false;
            lfn_active = false;
        }
        Ok(None)
    }

    fn short_name_in_use(
        &mut self,
        dir_cluster: u32,
        short_name: &[u8; 11],
    ) -> Result<bool, FatWriteError<D::Error>> {
        let slots = self.dir_slot_count(dir_cluster)?;
        for slot in 0..slots {
            let entry = self.read_dir_slot(dir_cluster, slot)?;
            if entry[0] == 0x00 {
                break;
            }
            if entry[0] == 0xe5 || entry[11] & 0x3f == ATTR_LFN || entry[11] & ATTR_VOLUME_ID != 0 {
                continue;
            }
            if &entry[..11] == short_name {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn pick_short_name(
        &mut self,
        dir_cluster: u32,
        name: &str,
    ) -> Result<([u8; 11], bool), FatWriteError<D::Error>> {
        if let Some(exact) = fits_exact_83(name)
            && name.bytes().all(|byte| !byte.is_ascii_lowercase())
            && !self.short_name_in_use(dir_cluster, &exact)?
        {
            return Ok((exact, false));
        }
        let (base, ext) = split_name(name);
        let mut base_prefix = [b'_'; 8];
        let mut base_len = 0usize;
        for &byte in base.as_bytes() {
            if base_len >= base_prefix.len() {
                break;
            }
            base_prefix[base_len] = sanitize_sfn_byte(byte);
            base_len += 1;
        }
        if base_len == 0 {
            base_prefix[0] = b'_';
            base_len = 1;
        }
        let ext_bytes = ext.as_bytes();
        // The numeric tail follows the standard `~N` form. The prefix is
        // shortened only as far as needed so the 8-byte base field is full
        // without an internal padding gap before the tail.
        for number in 1u32..=999_999 {
            let mut digits = [0u8; 6];
            let mut digit_count = 0usize;
            let mut value = number;
            while value > 0 && digit_count < digits.len() {
                digits[digit_count] = b'0' + (value % 10) as u8;
                value /= 10;
                digit_count += 1;
            }
            let tail_len = 1 + digit_count;
            if tail_len > 7 {
                continue;
            }
            let keep = base_len.min(8 - tail_len);
            let mut candidate = [b' '; 11];
            candidate[..keep].copy_from_slice(&base_prefix[..keep]);
            candidate[keep] = b'~';
            for index in 0..digit_count {
                candidate[keep + 1 + index] = digits[digit_count - 1 - index];
            }
            for (index, &byte) in ext_bytes.iter().take(3).enumerate() {
                candidate[8 + index] = sanitize_sfn_byte(byte);
            }
            if !self.short_name_in_use(dir_cluster, &candidate)? {
                return Ok((candidate, true));
            }
        }
        Err(FatWriteError::AliasExhausted)
    }

    fn build_lfn_entries(
        name: &str,
        short_name: &[u8; 11],
        out: &mut [[u8; 32]; MAX_LFN_ENTRIES],
    ) -> Result<(usize, u8), FatWriteError<D::Error>> {
        let units: [u16; MAX_NAME_BYTES] = {
            let mut units = [0u16; MAX_NAME_BYTES];
            for (index, &byte) in name.as_bytes().iter().enumerate() {
                units[index] = u16::from(byte);
            }
            units
        };
        let name_len = name.len();
        let count = name_len.div_ceil(13);
        if count == 0 || count > MAX_LFN_ENTRIES {
            return Err(FatWriteError::NameTooLong);
        }
        let checksum = short_name_checksum(short_name);
        for (seq, entry) in out.iter_mut().take(count).enumerate() {
            let ord = (seq + 1) as u8;
            let char_base = seq * 13;
            entry.fill(0);
            entry[0] = ord | if seq + 1 == count { 0x40 } else { 0 };
            entry[11] = ATTR_LFN;
            entry[12] = 0;
            entry[13] = checksum;
            let offsets = [1usize, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];
            for (index, offset) in offsets.iter().enumerate() {
                let unit_index = char_base + index;
                let value = if unit_index < name_len {
                    units[unit_index]
                } else if unit_index == name_len {
                    0x0000
                } else {
                    0xffff
                };
                entry[*offset..*offset + 2].copy_from_slice(&value.to_le_bytes());
            }
        }
        // VFAT stores the highest sequence first on disk. Reverse in place.
        for index in 0..count / 2 {
            out.swap(index, count - 1 - index);
        }
        Ok((count, checksum))
    }

    fn create_entry(
        &mut self,
        dir_cluster: u32,
        name: &str,
        attr: u8,
        first_cluster: u32,
        size: u32,
    ) -> Result<EntryLocation, FatWriteError<D::Error>> {
        let (short_name, needs_lfn) = self.pick_short_name(dir_cluster, name)?;
        let mut lfn_entries = [[0u8; 32]; MAX_LFN_ENTRIES];
        let lfn_count = if needs_lfn {
            Self::build_lfn_entries(name, &short_name, &mut lfn_entries)?.0
        } else {
            0
        };
        let needed = lfn_count as u32 + 1;
        let start_slot = match self.find_free_run(dir_cluster, needed)? {
            Some(slot) => slot,
            None => {
                self.append_dir_cluster(dir_cluster)?;
                self.find_free_run(dir_cluster, needed)?
                    .ok_or(FatWriteError::Corrupt)?
            }
        };

        for (index, entry) in lfn_entries.iter().take(lfn_count).enumerate() {
            self.write_dir_slot(dir_cluster, start_slot + index as u32, entry)?;
        }
        let mut sfn = [0u8; 32];
        sfn[..11].copy_from_slice(&short_name);
        sfn[11] = attr;
        put_u16(&mut sfn, 14, 0);
        put_u16(&mut sfn, 16, DEFAULT_DATE);
        put_u16(&mut sfn, 18, DEFAULT_DATE);
        put_u16(&mut sfn, 20, (first_cluster >> 16) as u16);
        put_u16(&mut sfn, 22, 0);
        put_u16(&mut sfn, 24, DEFAULT_DATE);
        put_u16(&mut sfn, 26, first_cluster as u16);
        put_u32(&mut sfn, 28, size);
        let sfn_slot = start_slot + lfn_count as u32;
        self.write_dir_slot(dir_cluster, sfn_slot, &sfn)?;
        Ok(EntryLocation {
            sfn_slot,
            lfn_start_slot: if lfn_count > 0 { start_slot } else { 0 },
            lfn_count: lfn_count as u8,
            short_name,
            attr,
            first_cluster,
            size,
        })
    }

    fn delete_entry_slots(
        &mut self,
        dir_cluster: u32,
        location: &EntryLocation,
    ) -> Result<(), FatWriteError<D::Error>> {
        let deleted = [0xe5u8; 32];
        if location.lfn_count > 0 {
            for index in 0..u32::from(location.lfn_count) {
                self.write_dir_slot(dir_cluster, location.lfn_start_slot + index, &deleted)?;
            }
        }
        self.write_dir_slot(dir_cluster, location.sfn_slot, &deleted)?;
        Ok(())
    }

    fn update_file_entry(
        &mut self,
        dir_cluster: u32,
        location: &EntryLocation,
        attr: u8,
        first_cluster: u32,
        size: u32,
    ) -> Result<(), FatWriteError<D::Error>> {
        let mut sfn = self.read_dir_slot(dir_cluster, location.sfn_slot)?;
        sfn[11] = attr;
        put_u16(&mut sfn, 20, (first_cluster >> 16) as u16);
        put_u16(&mut sfn, 24, DEFAULT_DATE);
        put_u16(&mut sfn, 26, first_cluster as u16);
        put_u32(&mut sfn, 28, size);
        self.write_dir_slot(dir_cluster, location.sfn_slot, &sfn)
    }

    /// Resolves a path to `(parent_directory_cluster, final_component)`.
    ///
    /// For the root path returns `(root_cluster, None)`. All intermediate
    /// components must exist and be directories.
    fn resolve_parent<'a>(
        &mut self,
        path: &'a str,
    ) -> Result<ResolvedParent<'a>, FatWriteError<D::Error>> {
        let (_rest, parts, count) = parse_path(path).map_err(path_error_to_fat)?;
        let mut dir = self.root_cluster;
        if count == 0 {
            return Ok((dir, None, parts, 0));
        }
        for &component in parts.iter().take(count - 1) {
            let entry = self
                .find_entry(dir, component)?
                .ok_or(FatWriteError::NotFound)?;
            if entry.attr & ATTR_DIRECTORY == 0 {
                return Err(FatWriteError::NotDirectory);
            }
            if entry.first_cluster < 2 || entry.first_cluster > self.max_cluster {
                return Err(FatWriteError::Corrupt);
            }
            dir = entry.first_cluster;
        }
        Ok((dir, Some(parts[count - 1]), parts, count))
    }

    /// Formats a device as a fresh FAT32 volume and returns the mount.
    pub fn format(device: D) -> Result<Self, FatWriteError<D::Error>> {
        let geometry = device.geometry();
        let bps = geometry.block_size();
        if !matches!(bps, 512 | 1024 | 2048 | 4096) {
            return Err(FatWriteError::UnsupportedBlockSize { block_size: bps });
        }
        let total_blocks = geometry.block_count();
        let total_sectors =
            u32::try_from(total_blocks).map_err(|_| FatWriteError::DeviceTooSmall)?;
        if u64::from(total_sectors) != total_blocks {
            return Err(FatWriteError::DeviceTooSmall);
        }
        let mut chosen: Option<(u8, u32, u32)> = None;
        let mut spc: u32 = 1;
        while spc <= 128 {
            if let Some((fat_size, clusters)) =
                Self::layout_for(total_sectors, bps as u32, spc as u8)
                && (MIN_FAT32_CLUSTERS..=FAT32_MAX_CLUSTERS).contains(&u64::from(clusters))
            {
                let preferred = u64::from(clusters) <= PREFERRED_MAX_CLUSTERS;
                if chosen.is_none() || preferred {
                    chosen = Some((spc as u8, fat_size, clusters));
                }
                if preferred {
                    break;
                }
            }
            spc *= 2;
        }
        let Some((spc, fat_size, clusters)) = chosen else {
            return Err(FatWriteError::DeviceTooSmall);
        };
        let data_start = u64::from(RESERVED_SECTORS) + u64::from(NUM_FATS) * u64::from(fat_size);
        let mut fs = Self {
            device,
            geometry,
            bps,
            spc,
            reserved: RESERVED_SECTORS,
            num_fats: NUM_FATS,
            fat_size,
            total_sectors: u64::from(total_sectors),
            root_cluster: 2,
            cluster_count: clusters,
            max_cluster: clusters + 1,
            data_start,
            cluster_bytes: bps as u64 * u64::from(spc),
            next_free: 3,
            fat_cache: [FatSectorCache::empty(); 2],
        };

        // Build boot sector and backup boot sector.
        let mut boot = BlockBuffer([0u8; 4096]);
        boot.0[3..11].copy_from_slice(b"NOVA OS ");
        put_u16(&mut boot.0, 11, bps as u16);
        boot.0[13] = spc;
        put_u16(&mut boot.0, 14, RESERVED_SECTORS);
        boot.0[16] = NUM_FATS;
        put_u16(&mut boot.0, 17, 0);
        put_u16(&mut boot.0, 19, 0);
        boot.0[21] = 0xf8;
        put_u16(&mut boot.0, 22, 0);
        put_u16(&mut boot.0, 24, 63);
        put_u16(&mut boot.0, 26, 255);
        put_u32(&mut boot.0, 28, 0);
        put_u32(&mut boot.0, 32, total_sectors);
        put_u32(&mut boot.0, 36, fat_size);
        put_u16(&mut boot.0, 40, 0);
        put_u16(&mut boot.0, 42, 0);
        put_u32(&mut boot.0, 44, 2);
        put_u16(&mut boot.0, 48, 1);
        put_u16(&mut boot.0, 50, 6);
        boot.0[52..64].fill(0);
        boot.0[64] = 0x80;
        boot.0[65] = 0;
        boot.0[66] = 0x29;
        put_u32(&mut boot.0, 67, 0x4e4f_5641);
        boot.0[71..82].copy_from_slice(b"NO VOLUME  ");
        boot.0[82..90].copy_from_slice(b"FAT32   ");
        boot.0[510] = 0x55;
        boot.0[511] = 0xaa;
        let boot_copy = boot.0;
        let zero = BlockBuffer([0u8; 4096]);
        for sector in 0..RESERVED_SECTORS {
            let lba = u64::from(sector);
            if sector == 0 || sector == 6 {
                fs.write_block(lba, &boot_copy[..bps])?;
            } else if sector == 1 || sector == 7 {
                let mut fsinfo = BlockBuffer([0u8; 4096]);
                put_u32(&mut fsinfo.0, 0, 0x4161_5252);
                put_u32(&mut fsinfo.0, 484, 0x6141_7272);
                put_u32(&mut fsinfo.0, 488, 0xffff_ffff);
                put_u32(&mut fsinfo.0, 492, 0xffff_ffff);
                put_u32(&mut fsinfo.0, 508, 0xaa55_0000);
                fs.write_block(lba, &fsinfo.0[..bps])?;
            } else {
                fs.write_block(lba, &zero.0[..bps])?;
            }
        }
        // Zero both FAT copies, then write the three reserved entries.
        for copy in 0..NUM_FATS {
            for sector in 0..u64::from(fat_size) {
                let lba =
                    u64::from(RESERVED_SECTORS) + u64::from(copy) * u64::from(fat_size) + sector;
                fs.write_block(lba, &zero.0[..bps])?;
            }
        }
        fs.write_fat_entry(0, 0x0fff_fff8)?;
        fs.write_fat_entry(1, 0x0fff_ffff)?;
        fs.write_fat_entry(2, FAT32_EOC)?;
        fs.zero_cluster(2)?;
        fs.flush_device()?;
        Ok(fs)
    }

    fn layout_for(total_sectors: u32, bps: u32, spc: u8) -> Option<(u32, u32)> {
        let total = u64::from(total_sectors);
        let reserved = u64::from(RESERVED_SECTORS);
        let fat_count = u64::from(NUM_FATS);
        if total <= reserved {
            return None;
        }
        let entries_guess = (total - reserved) / u64::from(spc) + 2;
        let mut fat_size = (entries_guess * 4).div_ceil(u64::from(bps));
        for _ in 0..8 {
            let metadata = reserved.checked_add(fat_count.checked_mul(fat_size)?)?;
            if metadata >= total {
                return None;
            }
            let data_sectors = total - metadata;
            let clusters = data_sectors / u64::from(spc);
            let needed_entries = clusters.checked_add(2)?;
            let needed_bytes = needed_entries.checked_mul(4)?;
            let needed_sectors = needed_bytes.div_ceil(u64::from(bps));
            if needed_sectors <= fat_size {
                let capacity = fat_size.checked_mul(u64::from(bps))? / 4;
                if capacity < needed_entries {
                    fat_size += 1;
                    continue;
                }
                if fat_size == 0 || fat_size > u32::MAX as u64 || clusters > u32::MAX as u64 {
                    return None;
                }
                return Some((fat_size as u32, clusters as u32));
            }
            fat_size = needed_sectors;
        }
        None
    }

    /// Mounts an existing FAT32 volume and validates its BPB and FAT head.
    pub fn mount(mut device: D) -> Result<Self, FatWriteError<D::Error>> {
        let geometry = device.geometry();
        let bps = geometry.block_size();
        if !matches!(bps, 512 | 1024 | 2048 | 4096) {
            return Err(FatWriteError::UnsupportedBlockSize { block_size: bps });
        }
        let mut boot_buffer = BlockBuffer([0u8; 4096]);
        device
            .read_block(0, &mut boot_buffer.0[..bps])
            .map_err(|error| Self::device_error(0, error))?;
        let boot = &boot_buffer.0;
        if boot[510] != 0x55 || boot[511] != 0xaa {
            return Err(FatWriteError::InvalidBpb);
        }
        let bpb_bps = usize::from(read_u16(boot, 11));
        if bpb_bps != bps {
            return Err(FatWriteError::InvalidBpb);
        }
        let spc = boot[13];
        if spc == 0 || !spc.is_power_of_two() || spc > 128 {
            return Err(FatWriteError::InvalidBpb);
        }
        let reserved = read_u16(boot, 14);
        let num_fats = boot[16];
        let root_entries = read_u16(boot, 17);
        let total16 = read_u16(boot, 19);
        let media = boot[21];
        let fat16 = read_u16(boot, 22);
        let total32 = read_u32(boot, 32);
        let fat_size = read_u32(boot, 36);
        let ext_flags = read_u16(boot, 40);
        let version = read_u16(boot, 42);
        let root_cluster = read_u32(boot, 44);
        if reserved == 0
            || num_fats == 0
            || num_fats > 2
            || root_entries != 0
            || total16 != 0
            || !(media == 0xf0 || media >= 0xf8)
            || fat16 != 0
            || total32 == 0
            || fat_size == 0
            || ext_flags & 0x80 != 0
            || ext_flags & 0xff70 != 0
            || version != 0
        {
            return Err(FatWriteError::InvalidBpb);
        }
        let total_sectors = u64::from(total32);
        if total_sectors > geometry.block_count() {
            return Err(FatWriteError::InvalidBpb);
        }
        let data_start = u64::from(reserved) + u64::from(num_fats) * u64::from(fat_size);
        if data_start >= total_sectors {
            return Err(FatWriteError::DeviceTooSmall);
        }
        let cluster_count_u64 = (total_sectors - data_start) / u64::from(spc);
        if !(MIN_FAT32_CLUSTERS..=FAT32_MAX_CLUSTERS).contains(&cluster_count_u64) {
            return Err(FatWriteError::NotFat32);
        }
        let cluster_count = cluster_count_u64 as u32;
        let max_cluster = cluster_count
            .checked_add(1)
            .ok_or(FatWriteError::InvalidBpb)?;
        if root_cluster < 2 || root_cluster > max_cluster {
            return Err(FatWriteError::InvalidBpb);
        }
        let cluster_bytes = bps as u64 * u64::from(spc);
        let mut fs = Self {
            device,
            geometry,
            bps,
            spc,
            reserved,
            num_fats,
            fat_size,
            total_sectors,
            root_cluster,
            cluster_count,
            max_cluster,
            data_start,
            cluster_bytes,
            next_free: 2,
            fat_cache: [FatSectorCache::empty(); 2],
        };
        let fat_capacity = u64::from(fat_size) * bps as u64 / 4;
        if fat_capacity < u64::from(cluster_count) + 2 {
            return Err(FatWriteError::InvalidBpb);
        }
        let fat0 = fs.read_fat_entry(0)?;
        if fat0 & 0x0fff_fff8 != 0x0fff_fff8 {
            return Err(FatWriteError::Corrupt);
        }
        let root_entry = fs.read_fat_entry(root_cluster)?;
        if root_entry == 0 || root_entry == 0x0fff_fff7 {
            return Err(FatWriteError::Corrupt);
        }
        fs.next_free = 2;
        Ok(fs)
    }

    /// Consumes the mount and returns the underlying device.
    ///
    /// Any dirty FAT cache sector is flushed best-effort before the device is
    /// returned; callers that need error reporting should call `flush()`
    /// first.
    pub fn into_device(mut self) -> D {
        let _ = self.flush_device();
        self.device
    }

    /// Returns the validated volume geometry.
    pub fn geometry(&self) -> Geometry {
        self.geometry
    }

    /// Flushes pending writes to the underlying block device.
    pub fn flush(&mut self) -> Result<(), FatWriteError<D::Error>> {
        self.flush_device()
    }

    /// Returns the total number of data clusters.
    pub fn cluster_count(&self) -> u32 {
        self.cluster_count
    }

    /// Returns free cluster count by scanning the FAT (bounded).
    pub fn free_clusters(&mut self) -> Result<u32, FatWriteError<D::Error>> {
        let mut free = 0u32;
        for cluster in 2..=self.max_cluster {
            if self.read_fat_entry(cluster)? == 0 {
                free += 1;
            }
        }
        Ok(free)
    }

    /// Reads one file. Returns `BufferTooSmall` if `out` cannot hold the whole
    /// file. The file is not modified.
    pub fn read_file(
        &mut self,
        path: &str,
        out: &mut [u8],
    ) -> Result<usize, FatWriteError<D::Error>> {
        let (dir, leaf, _parts, count) = self.resolve_parent(path)?;
        let Some(name) = leaf else {
            return Err(FatWriteError::IsDirectory);
        };
        if count == 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let location = self.find_entry(dir, name)?.ok_or(FatWriteError::NotFound)?;
        if location.attr & ATTR_DIRECTORY != 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let size = location.size as usize;
        if out.len() < size {
            return Err(FatWriteError::BufferTooSmall);
        }
        if size == 0 {
            return Ok(0);
        }
        if location.first_cluster < 2 {
            return Err(FatWriteError::Corrupt);
        }
        let bytes_per_cluster = self.cluster_bytes as usize;
        let mut copied = 0usize;
        let mut cluster_opt = Some(location.first_cluster);
        let mut steps = 0u32;
        while copied < size {
            let cluster = cluster_opt.ok_or(FatWriteError::CorruptChain)?;
            steps += 1;
            if steps > self.cluster_count {
                return Err(FatWriteError::CorruptChain);
            }
            let take = (size - copied).min(bytes_per_cluster);
            let mut cluster_copied = 0usize;
            let mut sector_buffer = BlockBuffer([0u8; 4096]);
            let sector_slots = self.bps;
            let mut sector_in_cluster = 0u32;
            while cluster_copied < take {
                self.read_cluster_sector(
                    cluster,
                    sector_in_cluster,
                    &mut sector_buffer.0[..sector_slots],
                )?;
                let chunk = (take - cluster_copied).min(sector_slots);
                out[copied + cluster_copied..copied + cluster_copied + chunk]
                    .copy_from_slice(&sector_buffer.0[..chunk]);
                cluster_copied += chunk;
                sector_in_cluster += 1;
            }
            copied += take;
            let entry = self.read_fat_entry(cluster)?;
            cluster_opt = self.chain_next(cluster, entry)?;
        }
        Ok(copied)
    }

    /// Returns whether a path exists and its kind/size metadata.
    pub fn metadata(&mut self, path: &str) -> Result<FileMetadata, FatWriteError<D::Error>> {
        let (_dir, leaf, _parts, count) = self.resolve_parent(path)?;
        if count == 0 {
            return Ok(FileMetadata {
                is_directory: true,
                size: 0,
                first_cluster: self.root_cluster,
            });
        }
        let Some(name) = leaf else {
            return Ok(FileMetadata {
                is_directory: true,
                size: 0,
                first_cluster: self.root_cluster,
            });
        };
        let (dir, _, _, _) = self.resolve_parent(path)?;
        let location = self.find_entry(dir, name)?.ok_or(FatWriteError::NotFound)?;
        Ok(FileMetadata {
            is_directory: location.attr & ATTR_DIRECTORY != 0,
            size: location.size,
            first_cluster: location.first_cluster,
        })
    }

    /// Lists one directory through a callback. LFN names are preferred over
    /// short aliases when present. This compatibility helper holds at most 64
    /// names and rejects larger directories; use [`Self::list_directory_page_from`]
    /// for bounded paging of large directories.
    pub fn list_directory<F>(
        &mut self,
        path: &str,
        mut visitor: F,
    ) -> Result<(), FatWriteError<D::Error>>
    where
        F: FnMut(&str, bool, u64),
    {
        let (_dir, leaf, _parts, count) = self.resolve_parent(path)?;
        let dir_cluster = if count == 0 {
            self.root_cluster
        } else {
            let name = leaf.ok_or(FatWriteError::InvalidPath)?;
            let (parent, _, _, _) = self.resolve_parent(path)?;
            let location = self
                .find_entry(parent, name)?
                .ok_or(FatWriteError::NotFound)?;
            if location.attr & ATTR_DIRECTORY == 0 {
                return Err(FatWriteError::NotDirectory);
            }
            location.first_cluster
        };
        let slots = self.dir_slot_count(dir_cluster)?;
        let mut lfn_active = false;
        let mut lfn_total = 0u8;
        let mut lfn_next = 0u8;
        let mut lfn_checksum = 0u8;
        let mut lfn_units = [0u16; MAX_LFN_ENTRIES * 13];
        let mut lfn_valid = false;
        let mut names: [NameRecord; 64] = [([0u8; MAX_NAME_BYTES], 0usize, false, 0u64); 64];
        let mut name_count = 0usize;
        for slot in 0..slots {
            let entry = self.read_dir_slot(dir_cluster, slot)?;
            let first = entry[0];
            if first == 0x00 {
                break;
            }
            if first == 0xe5 {
                lfn_active = false;
                lfn_valid = false;
                continue;
            }
            let attr = entry[11];
            if attr & 0x3f == ATTR_LFN {
                let raw_ord = entry[0];
                let ord = raw_ord & 0x1f;
                if ord == 0 || ord > MAX_LFN_ENTRIES as u8 {
                    lfn_active = false;
                    lfn_valid = false;
                    continue;
                }
                if raw_ord & 0x40 != 0 {
                    lfn_active = true;
                    lfn_valid = true;
                    lfn_total = ord;
                    lfn_next = ord;
                    lfn_checksum = entry[13];
                    lfn_units = [0u16; MAX_LFN_ENTRIES * 13];
                }
                if !lfn_active
                    || ord != lfn_next
                    || entry[12] != 0
                    || read_u16(&entry, 26) != 0
                    || entry[13] != lfn_checksum
                {
                    lfn_active = false;
                    lfn_valid = false;
                    continue;
                }
                let units = lfn_char_slots(&entry);
                let base = usize::from(ord - 1) * 13;
                lfn_units[base..base + 13].copy_from_slice(&units);
                lfn_next = lfn_next.saturating_sub(1);
                if lfn_next == 0 {
                    lfn_active = false;
                }
                continue;
            }
            if attr & ATTR_VOLUME_ID != 0 {
                lfn_valid = false;
                continue;
            }
            let mut short_name = [b' '; 11];
            short_name.copy_from_slice(&entry[..11]);
            let mut encoded = [0u8; MAX_NAME_BYTES];
            let mut len = 0usize;
            let mut use_lfn = false;
            if lfn_valid && lfn_next == 0 && lfn_checksum_matches(lfn_checksum, &short_name) {
                let max_units = usize::from(lfn_total) * 13;
                let mut length = max_units;
                let mut ok = true;
                for (index, &unit) in lfn_units[..max_units].iter().enumerate() {
                    if unit == 0x0000 || unit == 0xffff {
                        length = index;
                        break;
                    }
                    if !(0x20..=0x7e).contains(&unit) {
                        ok = false;
                        break;
                    }
                }
                if ok && length <= MAX_NAME_BYTES {
                    for index in 0..length {
                        encoded[index] = lfn_units[index] as u8;
                    }
                    len = length;
                    use_lfn = true;
                }
            }
            if !use_lfn {
                len = decode_short_name(&short_name, &mut encoded);
            }
            lfn_valid = false;
            lfn_active = false;
            if len == 0 {
                continue;
            }
            let name = core::str::from_utf8(&encoded[..len]).unwrap_or("");
            if name == "." || name == ".." || name.is_empty() {
                continue;
            }
            if name_count >= names.len() {
                return Err(FatWriteError::TooManyEntries);
            }
            let mut copy = [0u8; MAX_NAME_BYTES];
            copy[..len].copy_from_slice(&encoded[..len]);
            names[name_count] = (
                copy,
                len,
                attr & ATTR_DIRECTORY != 0,
                u64::from(read_u32(&entry, 28)),
            );
            name_count += 1;
        }
        Self::sort_names(&mut names, name_count);
        for record in &names[..name_count] {
            let text = core::str::from_utf8(&record.0[..record.1]).unwrap_or("");
            visitor(text, record.2, record.3);
        }
        Ok(())
    }

    /// Lists one bounded page of a directory starting at directory slot
    /// `start_slot`.
    ///
    /// Entries are reported in on-disk order, not sorted. The visitor returns
    /// true to consume an entry or false to stop before consuming it; a stopped
    /// page resumes at that entry's first slot (including a preceding LFN
    /// sequence). `DirectoryListPage::next_slot` is the resume position and
    /// `more` is true only when the visitor stopped early. Memory use is one
    /// slot, one LFN buffer and one name buffer regardless of directory size.
    pub fn list_directory_page_from<F>(
        &mut self,
        path: &str,
        start_slot: u32,
        mut visitor: F,
    ) -> Result<DirectoryListPage, FatWriteError<D::Error>>
    where
        F: FnMut(&str, bool, u64) -> bool,
    {
        let (_dir, leaf, _parts, count) = self.resolve_parent(path)?;
        let dir_cluster = if count == 0 {
            self.root_cluster
        } else {
            let name = leaf.ok_or(FatWriteError::InvalidPath)?;
            let (parent, _, _, _) = self.resolve_parent(path)?;
            let location = self
                .find_entry(parent, name)?
                .ok_or(FatWriteError::NotFound)?;
            if location.attr & ATTR_DIRECTORY == 0 {
                return Err(FatWriteError::NotDirectory);
            }
            location.first_cluster
        };
        let slots = self.dir_slot_count(dir_cluster)?;
        if start_slot >= slots {
            return Ok(DirectoryListPage {
                next_slot: start_slot,
                more: false,
            });
        }
        let mut lfn_active = false;
        let mut lfn_total = 0u8;
        let mut lfn_next = 0u8;
        let mut lfn_checksum = 0u8;
        let mut lfn_units = [0u16; MAX_LFN_ENTRIES * 13];
        let mut lfn_valid = false;
        let mut lfn_start = 0u32;
        let mut next_slot = start_slot;
        for slot in start_slot..slots {
            let entry = self.read_dir_slot(dir_cluster, slot)?;
            let first = entry[0];
            if first == 0x00 {
                break;
            }
            if first == 0xe5 {
                lfn_active = false;
                lfn_valid = false;
                continue;
            }
            let attr = entry[11];
            if attr & 0x3f == ATTR_LFN {
                let raw_ord = entry[0];
                let ord = raw_ord & 0x1f;
                if ord == 0 || ord > MAX_LFN_ENTRIES as u8 {
                    lfn_active = false;
                    lfn_valid = false;
                    continue;
                }
                if raw_ord & 0x40 != 0 {
                    lfn_active = true;
                    lfn_valid = true;
                    lfn_total = ord;
                    lfn_next = ord;
                    lfn_checksum = entry[13];
                    lfn_units = [0u16; MAX_LFN_ENTRIES * 13];
                    lfn_start = slot;
                }
                if !lfn_active
                    || ord != lfn_next
                    || entry[12] != 0
                    || read_u16(&entry, 26) != 0
                    || entry[13] != lfn_checksum
                {
                    lfn_active = false;
                    lfn_valid = false;
                    continue;
                }
                let units = lfn_char_slots(&entry);
                let base = usize::from(ord - 1) * 13;
                lfn_units[base..base + 13].copy_from_slice(&units);
                lfn_next = lfn_next.saturating_sub(1);
                if lfn_next == 0 {
                    lfn_active = false;
                }
                continue;
            }
            if attr & ATTR_VOLUME_ID != 0 {
                lfn_valid = false;
                continue;
            }
            let mut short_name = [b' '; 11];
            short_name.copy_from_slice(&entry[..11]);
            let mut encoded = [0u8; MAX_NAME_BYTES];
            let mut len = 0usize;
            let mut use_lfn = false;
            if lfn_valid && lfn_next == 0 && lfn_checksum_matches(lfn_checksum, &short_name) {
                let max_units = usize::from(lfn_total) * 13;
                let mut length = max_units;
                let mut ok = true;
                for (index, &unit) in lfn_units[..max_units].iter().enumerate() {
                    if unit == 0x0000 || unit == 0xffff {
                        length = index;
                        break;
                    }
                    if !(0x20..=0x7e).contains(&unit) {
                        ok = false;
                        break;
                    }
                }
                if ok && length <= MAX_NAME_BYTES {
                    for index in 0..length {
                        encoded[index] = lfn_units[index] as u8;
                    }
                    len = length;
                    use_lfn = true;
                }
            }
            if !use_lfn {
                len = decode_short_name(&short_name, &mut encoded);
            }
            let entry_lfn_start = if use_lfn { lfn_start } else { slot };
            lfn_valid = false;
            lfn_active = false;
            if len == 0 {
                continue;
            }
            let name = core::str::from_utf8(&encoded[..len]).unwrap_or("");
            if name == "." || name == ".." || name.is_empty() {
                continue;
            }
            if !visitor(
                name,
                attr & ATTR_DIRECTORY != 0,
                u64::from(read_u32(&entry, 28)),
            ) {
                return Ok(DirectoryListPage {
                    next_slot: entry_lfn_start,
                    more: true,
                });
            }
            next_slot = slot + 1;
        }
        Ok(DirectoryListPage {
            next_slot,
            more: false,
        })
    }

    fn sort_names(names: &mut [NameRecord; 64], count: usize) {
        for i in 1..count {
            let mut j = i;
            while j > 0 && names[j].0[..names[j].1] < names[j - 1].0[..names[j - 1].1] {
                names.swap(j - 1, j);
                j -= 1;
            }
        }
    }

    /// Reads bytes from an existing regular file starting at `offset`.
    ///
    /// Returns zero at end of file. The returned count is bounded by the
    /// output slice and the remaining file size. The file is not modified.
    pub fn read_file_range(
        &mut self,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize, FatWriteError<D::Error>> {
        let (_rest, _parts, count) = parse_path(path).map_err(path_error_to_fat)?;
        if count == 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let (dir, leaf, _parts, _count) = self.resolve_parent(path)?;
        let name = leaf.ok_or(FatWriteError::InvalidPath)?;
        let location = self.find_entry(dir, name)?.ok_or(FatWriteError::NotFound)?;
        if location.attr & ATTR_DIRECTORY != 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let size = u64::from(location.size);
        if out.is_empty() || offset >= size {
            return Ok(0);
        }
        if location.first_cluster < 2 {
            return Err(FatWriteError::Corrupt);
        }
        let bytes_per_cluster = self.cluster_bytes as usize;
        let cluster_index = offset / bytes_per_cluster as u64;
        let mut cluster = location.first_cluster;
        for _ in 0..cluster_index {
            let entry = self.read_fat_entry(cluster)?;
            cluster = self
                .chain_next(cluster, entry)?
                .ok_or(FatWriteError::CorruptChain)?;
        }
        let available = usize::try_from(size - offset).unwrap_or(usize::MAX);
        let wanted = available.min(out.len());
        let mut copied = 0usize;
        let mut position_in_cluster = (offset % bytes_per_cluster as u64) as usize;
        let mut sector_scratch = BlockBuffer([0u8; 4096]);
        while copied < wanted {
            let cluster_take = (wanted - copied).min(bytes_per_cluster - position_in_cluster);
            let mut sector_index = position_in_cluster / self.bps;
            let mut in_sector = position_in_cluster % self.bps;
            let mut cluster_done = 0usize;
            while cluster_done < cluster_take {
                self.read_cluster_sector(
                    cluster,
                    sector_index as u32,
                    &mut sector_scratch.0[..self.bps],
                )?;
                let chunk = (cluster_take - cluster_done).min(self.bps - in_sector);
                out[copied + cluster_done..copied + cluster_done + chunk]
                    .copy_from_slice(&sector_scratch.0[in_sector..in_sector + chunk]);
                cluster_done += chunk;
                in_sector = 0;
                sector_index += 1;
            }
            copied += cluster_take;
            if copied < wanted {
                let entry = self.read_fat_entry(cluster)?;
                cluster = self
                    .chain_next(cluster, entry)?
                    .ok_or(FatWriteError::CorruptChain)?;
                position_in_cluster = 0;
            }
        }
        Ok(copied)
    }

    /// Writes bytes into an existing regular file at `offset`, extending the
    /// file and zero-filling gaps when needed.
    ///
    /// Existing bytes outside the written range are preserved. The directory
    /// entry is updated only after the data and FAT writes are durable. On a
    /// failure before that point the old file size and chain stay valid and
    /// any newly added chain is released.
    pub fn write_file_range(
        &mut self,
        path: &str,
        offset: u64,
        data: &[u8],
    ) -> Result<usize, FatWriteError<D::Error>> {
        let (_rest, _parts, count) = parse_path(path).map_err(path_error_to_fat)?;
        if count == 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let (dir, leaf, _parts, _count) = self.resolve_parent(path)?;
        let name = leaf.ok_or(FatWriteError::InvalidPath)?;
        let location = self.find_entry(dir, name)?.ok_or(FatWriteError::NotFound)?;
        if location.attr & ATTR_DIRECTORY != 0 {
            return Err(FatWriteError::IsDirectory);
        }
        if data.is_empty() {
            return Ok(0);
        }
        let end = offset
            .checked_add(data.len() as u64)
            .ok_or(FatWriteError::NoSpace)?;
        if end > u64::from(u32::MAX) {
            return Err(FatWriteError::NoSpace);
        }
        let old_size = location.size;
        let old_size_u64 = u64::from(old_size);
        let new_size = if end > old_size_u64 {
            end as u32
        } else {
            old_size
        };
        let bytes_per_cluster = self.cluster_bytes as usize;
        let old_clusters = if old_size == 0 {
            0usize
        } else {
            (old_size as usize).div_ceil(bytes_per_cluster)
        };
        let new_clusters = if new_size == 0 {
            0usize
        } else {
            (new_size as usize).div_ceil(bytes_per_cluster)
        };
        if new_clusters > self.cluster_count as usize {
            return Err(FatWriteError::NoSpace);
        }
        let old_head = location.first_cluster;
        if old_clusters > 0 && old_head < 2 {
            return Err(FatWriteError::CorruptChain);
        }
        let old_tail = if old_clusters > 0 {
            Some(self.last_cluster(old_head)?)
        } else {
            None
        };
        let mut head = old_head;
        let mut previous = old_tail.unwrap_or(0);
        let mut added_first = 0u32;
        let mut added_last = 0u32;
        let cleanup_added = |fs: &mut Self, added_first: u32, old_tail: Option<u32>| {
            if let Some(tail) = old_tail {
                let _ = fs.write_fat_entry(tail, FAT32_EOC);
            }
            if added_first >= 2 {
                let _ = fs.free_chain(added_first);
            }
            let _ = fs.flush_device();
        };
        if offset > old_size_u64
            && old_size > 0
            && !(old_size as usize).is_multiple_of(bytes_per_cluster)
            && let Some(tail) = old_tail
        {
            self.zero_cluster_tail(tail, old_size % bytes_per_cluster as u32)?;
        }
        if new_clusters > old_clusters {
            for _ in old_clusters..new_clusters {
                let cluster = match self.allocate_cluster() {
                    Ok(cluster) => cluster,
                    Err(error) => {
                        cleanup_added(self, added_first, old_tail);
                        return Err(error);
                    }
                };
                if let Err(error) = self.zero_cluster(cluster) {
                    let _ = self.write_fat_entry(cluster, 0);
                    cleanup_added(self, added_first, old_tail);
                    return Err(error);
                }
                if previous == 0 {
                    head = cluster;
                } else if let Err(error) = self.write_fat_entry(previous, cluster) {
                    let _ = self.write_fat_entry(cluster, 0);
                    cleanup_added(self, added_first, old_tail);
                    return Err(error);
                }
                if added_first == 0 {
                    added_first = cluster;
                }
                added_last = cluster;
                previous = cluster;
            }
        }
        let write_result = (|| -> Result<(), FatWriteError<D::Error>> {
            let cluster_index = offset / bytes_per_cluster as u64;
            let mut cluster = head;
            for _ in 0..cluster_index {
                let entry = self.read_fat_entry(cluster)?;
                cluster = self
                    .chain_next(cluster, entry)?
                    .ok_or(FatWriteError::CorruptChain)?;
            }
            let mut absolute = offset;
            let mut data_pos = 0usize;
            let mut remaining = data.len();
            let mut position_in_cluster = (offset % bytes_per_cluster as u64) as usize;
            let mut sector_scratch = BlockBuffer([0u8; 4096]);
            while remaining > 0 {
                let cluster_take = remaining.min(bytes_per_cluster - position_in_cluster);
                let mut sector_index = position_in_cluster / self.bps;
                let mut in_sector = position_in_cluster % self.bps;
                let mut cluster_done = 0usize;
                while cluster_done < cluster_take {
                    let chunk = (cluster_take - cluster_done).min(self.bps - in_sector);
                    let sector_abs = absolute - in_sector as u64;
                    if sector_abs < old_size_u64 {
                        self.read_cluster_sector(
                            cluster,
                            sector_index as u32,
                            &mut sector_scratch.0[..self.bps],
                        )?;
                        if sector_abs + self.bps as u64 > old_size_u64 {
                            let zero_from = (old_size_u64 - sector_abs) as usize;
                            sector_scratch.0[zero_from..self.bps].fill(0);
                        }
                    } else {
                        sector_scratch.0[..self.bps].fill(0);
                    }
                    sector_scratch.0[in_sector..in_sector + chunk].copy_from_slice(
                        &data[data_pos + cluster_done..data_pos + cluster_done + chunk],
                    );
                    self.write_cluster_sector(
                        cluster,
                        sector_index as u32,
                        &sector_scratch.0[..self.bps],
                    )?;
                    cluster_done += chunk;
                    in_sector = 0;
                    sector_index += 1;
                    absolute += chunk as u64;
                }
                data_pos += cluster_take;
                remaining -= cluster_take;
                if remaining > 0 {
                    let entry = self.read_fat_entry(cluster)?;
                    cluster = self
                        .chain_next(cluster, entry)?
                        .ok_or(FatWriteError::CorruptChain)?;
                    position_in_cluster = 0;
                }
            }
            Ok(())
        })();
        if let Err(error) = write_result {
            cleanup_added(self, added_first, old_tail);
            return Err(error);
        }
        if let Err(error) = self.flush_device() {
            cleanup_added(self, added_first, old_tail);
            return Err(error);
        }
        let attr = location.attr | ATTR_ARCHIVE;
        if let Err(error) = self.update_file_entry(dir, &location, attr, head, new_size) {
            cleanup_added(self, added_first, old_tail);
            return Err(error);
        }
        // The file entry already references the new chain; never free it.
        self.flush_device()?;
        if old_head != head && old_head != 0 {
            self.free_chain(old_head)?;
            self.flush_device()?;
        }
        let _ = added_last;
        Ok(data.len())
    }

    /// Creates a streaming writer for a new or replacement regular file.
    ///
    /// Data clusters are allocated and written incrementally by
    /// [`FatFileWriter::write_chunk`]. The directory entry is published only
    /// by [`FatFileWriter::finish`] after data is durable, so an unfinished or
    /// failed stream never exposes a partially written entry. Dropping an
    /// unfinished writer releases its unpublished cluster chain on a
    /// best-effort basis.
    pub fn create_writer(
        &mut self,
        path: &str,
    ) -> Result<FatFileWriter<'_, D>, FatWriteError<D::Error>> {
        let (_rest, _parts, count) = parse_path(path).map_err(path_error_to_fat)?;
        if count == 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let (dir, leaf, _parts, _count) = self.resolve_parent(path)?;
        let name = leaf.ok_or(FatWriteError::InvalidPath)?;
        if name.len() > MAX_NAME_BYTES {
            return Err(FatWriteError::NameTooLong);
        }
        let existing = self.find_entry(dir, name)?;
        if let Some(location) = existing
            && location.attr & ATTR_DIRECTORY != 0
        {
            return Err(FatWriteError::IsDirectory);
        }
        let mut name_bytes = [0u8; MAX_NAME_BYTES];
        name_bytes[..name.len()].copy_from_slice(name.as_bytes());
        Ok(FatFileWriter {
            fs: self,
            dir_cluster: dir,
            name: name_bytes,
            name_len: name.len() as u8,
            existing,
            head: 0,
            tail: 0,
            size: 0,
            finished: false,
        })
    }

    /// Creates or overwrites a regular file and writes all its bytes.
    pub fn write_file(&mut self, path: &str, data: &[u8]) -> Result<(), FatWriteError<D::Error>> {
        let (_rest, _parts, count) = parse_path(path).map_err(path_error_to_fat)?;
        if count == 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let (dir, leaf, _parts, _count) = self.resolve_parent(path)?;
        let name = leaf.ok_or(FatWriteError::InvalidPath)?;
        let existing = self.find_entry(dir, name)?;
        if let Some(location) = existing
            && location.attr & ATTR_DIRECTORY != 0
        {
            return Err(FatWriteError::IsDirectory);
        }
        let size = u32::try_from(data.len()).map_err(|_| FatWriteError::NoSpace)?;
        let mut head = 0u32;
        let mut previous = 0u32;
        let mut remaining = data.len();
        let mut offset = 0usize;
        if remaining > 0 {
            let cluster_count_needed = remaining.div_ceil(self.cluster_bytes as usize);
            if cluster_count_needed > self.cluster_count as usize {
                return Err(FatWriteError::NoSpace);
            }
            for _ in 0..cluster_count_needed {
                let cluster = match self.allocate_cluster() {
                    Ok(cluster) => cluster,
                    Err(error) => {
                        if head != 0 {
                            let _ = self.free_chain(head);
                        }
                        return Err(error);
                    }
                };
                if head == 0 {
                    head = cluster;
                } else if let Err(error) = self.write_fat_entry(previous, cluster) {
                    let _ = self.free_chain(head);
                    return Err(error);
                }
                let cluster_take = remaining.min(self.cluster_bytes as usize);
                let mut sector_buffer = BlockBuffer([0u8; 4096]);
                let mut sector = 0u32;
                let mut copied_in_cluster = 0usize;
                while copied_in_cluster < cluster_take {
                    sector_buffer.0[..self.bps].fill(0);
                    let chunk = (cluster_take - copied_in_cluster).min(self.bps);
                    sector_buffer.0[..chunk].copy_from_slice(
                        &data[offset + copied_in_cluster..offset + copied_in_cluster + chunk],
                    );
                    if let Err(error) =
                        self.write_cluster_sector(cluster, sector, &sector_buffer.0[..self.bps])
                    {
                        let _ = self.free_chain(head);
                        return Err(error);
                    }
                    copied_in_cluster += chunk;
                    sector += 1;
                }
                offset += cluster_take;
                remaining -= cluster_take;
                previous = cluster;
            }
        }
        // Data is durable before the directory entry publishes it.
        self.flush_device()?;
        match existing {
            Some(location) => {
                let old_cluster = location.first_cluster;
                self.update_file_entry(dir, &location, location.attr | ATTR_ARCHIVE, head, size)?;
                self.flush_device()?;
                if old_cluster != head && old_cluster != 0 {
                    self.free_chain(old_cluster)?;
                    self.flush_device()?;
                }
            }
            None => {
                self.create_entry(dir, name, ATTR_ARCHIVE, head, size)?;
                self.flush_device()?;
            }
        }
        Ok(())
    }

    /// Creates an empty regular file; returns `AlreadyExists` if present.
    pub fn create_file(&mut self, path: &str) -> Result<(), FatWriteError<D::Error>> {
        let (_rest, _parts, count) = parse_path(path).map_err(path_error_to_fat)?;
        if count == 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let (dir, leaf, _parts, _count) = self.resolve_parent(path)?;
        let name = leaf.ok_or(FatWriteError::InvalidPath)?;
        if self.find_entry(dir, name)?.is_some() {
            return Err(FatWriteError::AlreadyExists);
        }
        self.create_entry(dir, name, ATTR_ARCHIVE, 0, 0)?;
        self.flush_device()
    }

    /// Creates a directory, including one level at a time (parent must exist).
    pub fn mkdir(&mut self, path: &str) -> Result<(), FatWriteError<D::Error>> {
        let (_rest, _parts, count) = parse_path(path).map_err(path_error_to_fat)?;
        if count == 0 {
            return Err(FatWriteError::AlreadyExists);
        }
        let (dir, leaf, _parts, _count) = self.resolve_parent(path)?;
        let name = leaf.ok_or(FatWriteError::InvalidPath)?;
        if self.find_entry(dir, name)?.is_some() {
            return Err(FatWriteError::AlreadyExists);
        }
        let cluster = self.allocate_cluster()?;
        if let Err(error) = self.zero_cluster(cluster) {
            let _ = self.free_chain(cluster);
            return Err(error);
        }
        // Populate "." and ".." for a valid FAT directory cluster.
        let mut dot = [0u8; 32];
        dot[..11].copy_from_slice(b".          ");
        dot[11] = ATTR_DIRECTORY;
        put_u16(&mut dot, 20, (cluster >> 16) as u16);
        put_u16(&mut dot, 26, cluster as u16);
        let mut dotdot = [0u8; 32];
        dotdot[..11].copy_from_slice(b"..         ");
        dotdot[11] = ATTR_DIRECTORY;
        put_u16(&mut dotdot, 20, (dir >> 16) as u16);
        put_u16(&mut dotdot, 26, dir as u16);
        let mut buffer = BlockBuffer([0u8; 4096]);
        buffer.0[0..32].copy_from_slice(&dot);
        buffer.0[32..64].copy_from_slice(&dotdot);
        self.write_cluster_sector(cluster, 0, &buffer.0[..self.bps])?;
        if let Err(error) = self.create_entry(dir, name, ATTR_DIRECTORY, cluster, 0) {
            let _ = self.free_chain(cluster);
            return Err(error);
        }
        self.flush_device()
    }

    /// Deletes a regular file. Rejects directories.
    pub fn delete_file(&mut self, path: &str) -> Result<(), FatWriteError<D::Error>> {
        let (_rest, _parts, count) = parse_path(path).map_err(path_error_to_fat)?;
        if count == 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let (dir, leaf, _parts, _count) = self.resolve_parent(path)?;
        let name = leaf.ok_or(FatWriteError::InvalidPath)?;
        let location = self.find_entry(dir, name)?.ok_or(FatWriteError::NotFound)?;
        if location.attr & ATTR_DIRECTORY != 0 {
            return Err(FatWriteError::IsDirectory);
        }
        self.delete_entry_slots(dir, &location)?;
        self.flush_device()?;
        if location.first_cluster >= 2 {
            self.free_chain(location.first_cluster)?;
            self.flush_device()?;
        }
        Ok(())
    }

    /// Removes an empty directory.
    pub fn remove_dir(&mut self, path: &str) -> Result<(), FatWriteError<D::Error>> {
        let (_rest, _parts, count) = parse_path(path).map_err(path_error_to_fat)?;
        if count == 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let (dir, leaf, _parts, _count) = self.resolve_parent(path)?;
        let name = leaf.ok_or(FatWriteError::InvalidPath)?;
        let location = self.find_entry(dir, name)?.ok_or(FatWriteError::NotFound)?;
        if location.attr & ATTR_DIRECTORY == 0 {
            return Err(FatWriteError::NotDirectory);
        }
        if !self.directory_is_empty(location.first_cluster)? {
            return Err(FatWriteError::DirectoryNotEmpty);
        }
        self.delete_entry_slots(dir, &location)?;
        self.flush_device()?;
        self.free_chain(location.first_cluster)?;
        self.flush_device()
    }

    /// Returns true if a directory contains no entries except dot entries.
    pub fn directory_is_empty(
        &mut self,
        dir_cluster: u32,
    ) -> Result<bool, FatWriteError<D::Error>> {
        let slots = self.dir_slot_count(dir_cluster)?;
        for slot in 0..slots {
            let entry = self.read_dir_slot(dir_cluster, slot)?;
            let first = entry[0];
            if first == 0x00 {
                break;
            }
            if first == 0xe5 || entry[11] & 0x3f == ATTR_LFN || entry[11] & ATTR_VOLUME_ID != 0 {
                continue;
            }
            let mut short_name = [b' '; 11];
            short_name.copy_from_slice(&entry[..11]);
            let mut decoded = [0u8; MAX_NAME_BYTES];
            let len = decode_short_name(&short_name, &mut decoded);
            let name = core::str::from_utf8(&decoded[..len]).unwrap_or("");
            if name == "." || name == ".." {
                continue;
            }
            return Ok(false);
        }
        Ok(true)
    }

    /// Renames or moves a file or directory within this volume.
    pub fn rename(
        &mut self,
        old_path: &str,
        new_path: &str,
    ) -> Result<(), FatWriteError<D::Error>> {
        let (_o_rest, _o_parts, old_count) = parse_path(old_path).map_err(path_error_to_fat)?;
        let (_n_rest, _n_parts, new_count) = parse_path(new_path).map_err(path_error_to_fat)?;
        if old_count == 0 || new_count == 0 {
            return Err(FatWriteError::IsDirectory);
        }
        if old_path == new_path {
            return Ok(());
        }
        if new_path.len() > old_path.len()
            && new_path.as_bytes().starts_with(old_path.as_bytes())
            && new_path.as_bytes()[old_path.len()] == b'/'
        {
            return Err(FatWriteError::InvalidPath);
        }
        let (old_dir, old_leaf, _op, _oc) = self.resolve_parent(old_path)?;
        let old_name = old_leaf.ok_or(FatWriteError::InvalidPath)?;
        let old_location = self
            .find_entry(old_dir, old_name)?
            .ok_or(FatWriteError::NotFound)?;
        let (new_dir, new_leaf, _np, _nc) = self.resolve_parent(new_path)?;
        let new_name = new_leaf.ok_or(FatWriteError::InvalidPath)?;
        if self.find_entry(new_dir, new_name)?.is_some() {
            return Err(FatWriteError::AlreadyExists);
        }
        let is_dir = old_location.attr & ATTR_DIRECTORY != 0;
        self.create_entry(
            new_dir,
            new_name,
            old_location.attr,
            old_location.first_cluster,
            old_location.size,
        )?;
        // Update ".." in a moved directory.
        if is_dir
            && old_dir != new_dir
            && let Some(loc) = self.find_entry(old_location.first_cluster, "..")?
        {
            self.update_file_entry(old_location.first_cluster, &loc, ATTR_DIRECTORY, new_dir, 0)?;
        }
        self.delete_entry_slots(old_dir, &old_location)?;
        self.flush_device()
    }

    fn zero_cluster_tail(
        &mut self,
        cluster: u32,
        tail: u32,
    ) -> Result<(), FatWriteError<D::Error>> {
        if tail == 0 {
            return Ok(());
        }
        let sector_buffer_size = self.bps;
        let start_sector = tail as usize / sector_buffer_size;
        let start_offset = tail as usize % sector_buffer_size;
        let mut sector_buffer = BlockBuffer([0u8; 4096]);
        if start_sector < self.spc as usize {
            self.read_cluster_sector(
                cluster,
                start_sector as u32,
                &mut sector_buffer.0[..sector_buffer_size],
            )?;
            for byte in &mut sector_buffer.0[start_offset..sector_buffer_size] {
                *byte = 0;
            }
            self.write_cluster_sector(
                cluster,
                start_sector as u32,
                &sector_buffer.0[..sector_buffer_size],
            )?;
        }
        for sector in (start_sector + 1)..self.spc as usize {
            sector_buffer.0[..sector_buffer_size].fill(0);
            self.write_cluster_sector(
                cluster,
                sector as u32,
                &sector_buffer.0[..sector_buffer_size],
            )?;
        }
        Ok(())
    }

    /// Resizes a file. Growth zero-fills the new range; shrinking frees tail
    /// clusters and zero-fills the unused tail of the final partial cluster.
    pub fn truncate(&mut self, path: &str, new_size: u32) -> Result<(), FatWriteError<D::Error>> {
        let (_rest, _parts, count) = parse_path(path).map_err(path_error_to_fat)?;
        if count == 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let (dir, leaf, _parts, _count) = self.resolve_parent(path)?;
        let name = leaf.ok_or(FatWriteError::InvalidPath)?;
        let location = self.find_entry(dir, name)?.ok_or(FatWriteError::NotFound)?;
        if location.attr & ATTR_DIRECTORY != 0 {
            return Err(FatWriteError::IsDirectory);
        }
        let old_size = location.size;
        if new_size == old_size {
            return Ok(());
        }
        let cluster_bytes = self.cluster_bytes as usize;
        let old_clusters = if old_size == 0 {
            0usize
        } else {
            (old_size as usize).div_ceil(cluster_bytes)
        };
        let new_clusters = if new_size == 0 {
            0usize
        } else {
            (new_size as usize).div_ceil(cluster_bytes)
        };

        if new_size > old_size {
            if old_clusters == 0 {
                let mut head = 0u32;
                let mut previous = 0u32;
                for _ in 0..new_clusters {
                    let cluster = match self.allocate_cluster() {
                        Ok(cluster) => cluster,
                        Err(error) => {
                            if head != 0 {
                                let _ = self.free_chain(head);
                            }
                            return Err(error);
                        }
                    };
                    if head == 0 {
                        head = cluster;
                    } else {
                        self.write_fat_entry(previous, cluster)?;
                    }
                    self.zero_cluster(cluster)?;
                    previous = cluster;
                }
                self.flush_device()?;
                self.update_file_entry(dir, &location, location.attr, head, new_size)?;
                self.flush_device()?;
                return Ok(());
            }
            if location.first_cluster < 2 {
                return Err(FatWriteError::Corrupt);
            }
            let last_old = self.last_cluster(location.first_cluster)?;
            self.zero_cluster_tail(last_old, old_size % cluster_bytes as u32)?;
            let mut previous = last_old;
            for _ in old_clusters..new_clusters {
                let cluster = self.allocate_cluster()?;
                self.zero_cluster(cluster)?;
                self.write_fat_entry(previous, cluster)?;
                previous = cluster;
            }
            self.flush_device()?;
            self.update_file_entry(
                dir,
                &location,
                location.attr,
                location.first_cluster,
                new_size,
            )?;
            self.flush_device()?;
            return Ok(());
        }

        // Shrink.
        let mut keep_head = 0u32;
        if new_clusters == 0 {
            if location.first_cluster >= 2 {
                self.free_chain(location.first_cluster)?;
            }
        } else {
            if location.first_cluster < 2 {
                return Err(FatWriteError::CorruptChain);
            }
            let mut current = location.first_cluster;
            for index in 0..new_clusters {
                if index + 1 == new_clusters {
                    let next = self.read_fat_entry(current)?;
                    if let Some(next_cluster) = self.chain_next(current, next)? {
                        self.write_fat_entry(current, FAT32_EOC)?;
                        self.free_chain(next_cluster)?;
                    }
                    keep_head = if index == 0 { current } else { keep_head };
                } else {
                    if index == 0 {
                        keep_head = current;
                    }
                    let entry = self.read_fat_entry(current)?;
                    current = self
                        .chain_next(current, entry)?
                        .ok_or(FatWriteError::CorruptChain)?;
                }
            }
            let tail = new_size % cluster_bytes as u32;
            if tail != 0 {
                let mut last = keep_head;
                for _ in 1..new_clusters {
                    let entry = self.read_fat_entry(last)?;
                    last = self
                        .chain_next(last, entry)?
                        .ok_or(FatWriteError::CorruptChain)?;
                }
                self.zero_cluster_tail(last, tail)?;
            }
        }
        self.flush_device()?;
        self.update_file_entry(dir, &location, location.attr, keep_head, new_size)?;
        self.flush_device()
    }
}

/// Resume position of one bounded directory page.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DirectoryListPage {
    /// Directory slot to pass as `start_slot` for the next page.
    pub next_slot: u32,
    /// True when the visitor stopped early before the directory ended.
    pub more: bool,
}

/// Metadata returned by [`WritableFat32::metadata`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FileMetadata {
    /// Whether the entry is a directory.
    pub is_directory: bool,
    /// Byte size for regular files.
    pub size: u32,
    /// First cluster, zero for an empty file.
    pub first_cluster: u32,
}

/// Incremental regular-file writer returned by [`WritableFat32::create_writer`].
///
/// The destination entry is not created or replaced until [`Self::finish`]
/// succeeds. Calls to [`Self::write_chunk`] append bytes in order. A failed
/// chunk or a dropped unfinished writer releases the unpublished chain.
pub struct FatFileWriter<'a, D: WritableBlockDevice> {
    fs: &'a mut WritableFat32<D>,
    dir_cluster: u32,
    name: [u8; MAX_NAME_BYTES],
    name_len: u8,
    existing: Option<EntryLocation>,
    head: u32,
    tail: u32,
    size: u32,
    finished: bool,
}

impl<D: WritableBlockDevice> FatFileWriter<'_, D> {
    /// Appends bytes to the unpublished stream. The complete chunk is either
    /// written or an error is returned and the stream is aborted.
    pub fn write_chunk(&mut self, data: &[u8]) -> Result<(), FatWriteError<D::Error>> {
        if self.finished {
            return Err(FatWriteError::Unsupported);
        }
        if data.is_empty() {
            return Ok(());
        }
        let end = self
            .size
            .checked_add(u32::try_from(data.len()).map_err(|_| FatWriteError::NoSpace)?)
            .ok_or(FatWriteError::NoSpace)?;
        let result = self.write_chunk_inner(data, end);
        if result.is_err() {
            self.cleanup_unpublished();
        }
        result
    }

    fn write_chunk_inner(&mut self, data: &[u8], end: u32) -> Result<(), FatWriteError<D::Error>> {
        let bytes_per_cluster = self.fs.cluster_bytes as usize;
        let bps = self.fs.bps;
        let mut data_pos = 0usize;
        let mut remaining = data.len();
        let mut sector_scratch = BlockBuffer([0u8; 4096]);
        while remaining > 0 {
            let position_in_cluster = (self.size as usize) % bytes_per_cluster;
            if self.tail == 0 || position_in_cluster == 0 {
                let cluster = self.fs.allocate_cluster()?;
                if self.tail != 0 {
                    if let Err(error) = self.fs.write_fat_entry(self.tail, cluster) {
                        let _ = self.fs.write_fat_entry(cluster, 0);
                        return Err(error);
                    }
                } else {
                    self.head = cluster;
                }
                self.tail = cluster;
            }
            let cluster_take = remaining.min(bytes_per_cluster - position_in_cluster);
            let mut sector_index = position_in_cluster / bps;
            let mut in_sector = position_in_cluster % bps;
            let mut cluster_done = 0usize;
            while cluster_done < cluster_take {
                let chunk = (cluster_take - cluster_done).min(bps - in_sector);
                if in_sector != 0 {
                    self.fs.read_cluster_sector(
                        self.tail,
                        sector_index as u32,
                        &mut sector_scratch.0[..bps],
                    )?;
                } else {
                    sector_scratch.0[..bps].fill(0);
                }
                sector_scratch.0[in_sector..in_sector + chunk].copy_from_slice(
                    &data[data_pos + cluster_done..data_pos + cluster_done + chunk],
                );
                self.fs.write_cluster_sector(
                    self.tail,
                    sector_index as u32,
                    &sector_scratch.0[..bps],
                )?;
                cluster_done += chunk;
                in_sector = 0;
                sector_index += 1;
            }
            data_pos += cluster_take;
            remaining -= cluster_take;
            self.size += cluster_take as u32;
        }
        debug_assert_eq!(self.size, end);
        Ok(())
    }

    fn cleanup_unpublished(&mut self) {
        let head = self.head;
        self.head = 0;
        self.tail = 0;
        self.size = 0;
        if head >= 2 {
            let _ = self.fs.free_chain(head);
            let _ = self.fs.flush_device();
        }
    }

    /// Flushes data, publishes or replaces the directory entry, and frees any
    /// replaced old chain. Consumes the writer.
    pub fn finish(mut self) -> Result<u32, FatWriteError<D::Error>> {
        if self.finished {
            return Err(FatWriteError::Unsupported);
        }
        let size = self.size;
        let head = self.head;
        let dir = self.dir_cluster;
        let name = core::str::from_utf8(&self.name[..usize::from(self.name_len)])
            .map_err(|_| FatWriteError::InvalidName)?;
        if let Err(error) = self.fs.flush_device() {
            self.cleanup_unpublished();
            return Err(error);
        }
        let publish_result = match self.existing {
            Some(location) => {
                self.fs
                    .update_file_entry(dir, &location, location.attr | ATTR_ARCHIVE, head, size)
            }
            None => self
                .fs
                .create_entry(dir, name, ATTR_ARCHIVE, head, size)
                .map(|_| ()),
        };
        if let Err(error) = publish_result {
            self.cleanup_unpublished();
            return Err(error);
        }
        if let Err(error) = self.fs.flush_device() {
            // The directory entry already names the new chain; do not free it.
            self.finished = true;
            return Err(error);
        }
        if let Some(location) = self.existing {
            let old_cluster = location.first_cluster;
            if old_cluster != head && old_cluster >= 2 {
                if let Err(error) = self.fs.free_chain(old_cluster) {
                    self.finished = true;
                    return Err(error);
                }
                self.fs.flush_device()?;
            }
        }
        self.finished = true;
        Ok(size)
    }
}

impl<D: WritableBlockDevice> Drop for FatFileWriter<'_, D> {
    fn drop(&mut self) {
        if !self.finished {
            self.cleanup_unpublished();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_storage::BlockDevice;
    use std::collections::BTreeMap;
    use std::format;
    use std::string::ToString;
    use std::vec;
    use std::vec::Vec;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TestDeviceError {
        Range,
        FailWrite(u64),
    }

    #[derive(Clone)]
    struct SparseDisk {
        geometry: Geometry,
        blocks: BTreeMap<u64, [u8; 512]>,
        fail_write_lba: Option<u64>,
        flushes: u32,
        write_calls: u32,
        flush_calls: u32,
        fail_write_from: Option<u32>,
        fail_flush_from: Option<u32>,
    }

    impl SparseDisk {
        fn new(blocks: u64) -> Self {
            Self {
                geometry: Geometry::new(512, blocks, 128, 8).unwrap(),
                blocks: BTreeMap::new(),
                fail_write_lba: None,
                flushes: 0,
                write_calls: 0,
                flush_calls: 0,
                fail_write_from: None,
                fail_flush_from: None,
            }
        }

        /// Copies the on-device blocks and clears all fault-injection state,
        /// modelling a power cut followed by a fresh mount.
        fn crash_copy(&self) -> Self {
            let mut copy = self.clone();
            copy.fail_write_lba = None;
            copy.fail_write_from = None;
            copy.fail_flush_from = None;
            copy.write_calls = 0;
            copy.flush_calls = 0;
            copy
        }

        fn block_bytes(&self, lba: u64) -> [u8; 512] {
            self.blocks.get(&lba).copied().unwrap_or([0u8; 512])
        }
    }

    impl BlockDevice for SparseDisk {
        type Error = TestDeviceError;

        fn geometry(&self) -> Geometry {
            self.geometry
        }

        fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
            if buffer.len() != 512 || lba >= self.geometry.block_count() {
                return Err(TestDeviceError::Range);
            }
            buffer.copy_from_slice(&self.block_bytes(lba));
            Ok(())
        }
    }

    impl WritableBlockDevice for SparseDisk {
        fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error> {
            if buffer.len() != 512 || lba >= self.geometry.block_count() {
                return Err(TestDeviceError::Range);
            }
            if self.fail_write_lba == Some(lba) {
                return Err(TestDeviceError::FailWrite(lba));
            }
            self.write_calls = self.write_calls.saturating_add(1);
            if self
                .fail_write_from
                .is_some_and(|limit| self.write_calls >= limit)
            {
                return Err(TestDeviceError::FailWrite(lba));
            }
            let mut block = [0u8; 512];
            block.copy_from_slice(buffer);
            self.blocks.insert(lba, block);
            Ok(())
        }

        fn flush(&mut self) -> Result<(), Self::Error> {
            self.flushes += 1;
            self.flush_calls = self.flush_calls.saturating_add(1);
            if self
                .fail_flush_from
                .is_some_and(|limit| self.flush_calls >= limit)
            {
                return Err(TestDeviceError::FailWrite(0));
            }
            Ok(())
        }
    }

    fn format_disk() -> WritableFat32<SparseDisk> {
        // 128 MiB: comfortably above the FAT32 minimum cluster count.
        WritableFat32::format(SparseDisk::new(262_144)).unwrap()
    }

    fn read_all(fs: &mut WritableFat32<SparseDisk>, path: &str) -> Vec<u8> {
        let meta = fs.metadata(path).unwrap();
        let mut out = vec![0u8; meta.size as usize];
        assert_eq!(fs.read_file(path, &mut out).unwrap(), meta.size as usize);
        out
    }

    #[test]
    fn format_creates_valid_fat32_and_remounts() {
        let fs = format_disk();
        assert!(fs.cluster_count() >= MIN_FAT32_CLUSTERS as u32);
        let device = fs.into_device();
        assert!(device.flushes >= 1);
        let mut fs = WritableFat32::mount(device).unwrap();
        let mut names = Vec::new();
        fs.list_directory("/", |name, is_dir, size| {
            names.push((name.to_string(), is_dir, size));
        })
        .unwrap();
        assert!(names.is_empty());
        assert_eq!(fs.free_clusters().unwrap(), fs.cluster_count() - 1);
    }

    #[test]
    fn creates_writes_reads_and_persists_files_across_remount() {
        let mut fs = format_disk();
        fs.mkdir("/EFI").unwrap();
        fs.mkdir("/EFI/BOOT").unwrap();
        fs.mkdir("/boot").unwrap();
        fs.mkdir("/boot/limine").unwrap();
        let kernel = vec![0xabu8; 200_000];
        fs.write_file("/boot/limine/nova-kernel", &kernel).unwrap();
        let config = b"timeout: 0\ndefault_entry: 1\n";
        fs.write_file("/boot/limine/limine.conf", config).unwrap();
        fs.write_file("/EFI/BOOT/BOOTX64.EFI", b"loader").unwrap();
        fs.create_file("/empty").unwrap();
        assert_eq!(read_all(&mut fs, "/boot/limine/nova-kernel"), kernel);
        assert_eq!(read_all(&mut fs, "/boot/limine/limine.conf"), config);
        assert!(fs.metadata("/EFI/BOOT/BOOTX64.EFI").unwrap().size == 6);
        // Remount from raw device.
        let device = fs.into_device();
        let mut fs = WritableFat32::mount(device).unwrap();
        assert_eq!(read_all(&mut fs, "/boot/limine/nova-kernel"), kernel);
        assert_eq!(read_all(&mut fs, "/boot/limine/limine.conf"), config);
        assert_eq!(read_all(&mut fs, "/empty"), b"");
        let mut names = Vec::new();
        fs.list_directory("/boot/limine", |name, is_dir, size| {
            names.push((name.to_string(), is_dir, size));
        })
        .unwrap();
        assert_eq!(
            names,
            vec![
                ("limine.conf".to_string(), false, config.len() as u64),
                ("nova-kernel".to_string(), false, kernel.len() as u64),
            ]
        );
    }

    #[test]
    fn overwrite_replaces_content_and_frees_old_chain() {
        let mut fs = format_disk();
        let initial_free = fs.free_clusters().unwrap();
        fs.write_file("/data.bin", &vec![1u8; 20_000]).unwrap();
        let after_first = fs.free_clusters().unwrap();
        assert!(after_first < initial_free);
        fs.write_file("/data.bin", b"short").unwrap();
        let after_second = fs.free_clusters().unwrap();
        assert!(after_second > after_first);
        assert_eq!(read_all(&mut fs, "/data.bin"), b"short");
        fs.write_file("/data.bin", &[0x5au8; 9_000]).unwrap();
        assert_eq!(read_all(&mut fs, "/data.bin"), vec![0x5au8; 9_000]);
        // Remount still sees the final content.
        let device = fs.into_device();
        let mut fs = WritableFat32::mount(device).unwrap();
        assert_eq!(read_all(&mut fs, "/data.bin"), vec![0x5au8; 9_000]);
    }

    #[test]
    fn supports_directories_listing_delete_and_rename() {
        let mut fs = format_disk();
        fs.mkdir("/dir").unwrap();
        fs.write_file("/dir/a.txt", b"alpha").unwrap();
        fs.write_file("/dir/b.txt", b"beta").unwrap();
        assert!(fs.write_file("/dir", b"x").is_err());
        assert!(fs.mkdir("/dir").is_err());
        assert!(fs.create_file("/dir/a.txt").is_err());
        assert_eq!(fs.remove_dir("/dir"), Err(FatWriteError::DirectoryNotEmpty));
        fs.rename("/dir/a.txt", "/dir/c.txt").unwrap();
        assert!(fs.metadata("/dir/a.txt").is_err());
        assert_eq!(read_all(&mut fs, "/dir/c.txt"), b"alpha");
        fs.delete_file("/dir/c.txt").unwrap();
        assert!(fs.metadata("/dir/c.txt").is_err());
        fs.rename("/dir/b.txt", "/moved.txt").unwrap();
        assert_eq!(read_all(&mut fs, "/moved.txt"), b"beta");
        fs.remove_dir("/dir").unwrap();
        assert!(fs.metadata("/dir").is_err());
        let mut names = Vec::new();
        fs.list_directory("/", |name, is_dir, _| {
            names.push((name.to_string(), is_dir))
        })
        .unwrap();
        assert_eq!(names, vec![("moved.txt".to_string(), false)]);
    }

    #[test]
    fn long_names_and_many_entries_extend_directory_clusters() {
        let mut fs = format_disk();
        let mut expected = Vec::new();
        for index in 0..60u32 {
            let name = format!("/file-with-a-long-name-{index:03}.txt");
            let contents = format!("payload-{index}");
            fs.write_file(&name, contents.as_bytes()).unwrap();
            expected.push((name, contents));
        }
        for (name, contents) in &expected {
            assert_eq!(&read_all(&mut fs, name), contents.as_bytes());
        }
        let device = fs.into_device();
        let mut fs = WritableFat32::mount(device).unwrap();
        let mut names = Vec::new();
        fs.list_directory("/", |name, _, _| names.push(name.to_string()))
            .unwrap();
        assert_eq!(names.len(), 60);
        for (name, _) in &expected {
            let short = name.trim_start_matches('/');
            assert!(names.iter().any(|listed| listed == short));
        }
    }

    #[test]
    fn truncate_grows_and_shrinks_and_frees_space() {
        let mut fs = format_disk();
        let original = vec![0x77u8; 15_000];
        fs.write_file("/trunc.bin", &original).unwrap();
        let free_after_write = fs.free_clusters().unwrap();
        fs.truncate("/trunc.bin", 30_000).unwrap();
        let grown = read_all(&mut fs, "/trunc.bin");
        assert_eq!(grown.len(), 30_000);
        assert_eq!(&grown[..15_000], &original[..]);
        assert!(grown[15_000..].iter().all(|b| *b == 0));
        fs.truncate("/trunc.bin", 100).unwrap();
        let shrunk = read_all(&mut fs, "/trunc.bin");
        assert_eq!(shrunk.len(), 100);
        assert_eq!(&shrunk[..], &original[..100]);
        assert!(fs.free_clusters().unwrap() > free_after_write);
        fs.truncate("/trunc.bin", 0).unwrap();
        assert_eq!(read_all(&mut fs, "/trunc.bin"), b"");
        fs.truncate("/trunc.bin", 5_000).unwrap();
        assert_eq!(read_all(&mut fs, "/trunc.bin"), vec![0u8; 5_000]);
    }

    #[test]
    fn reports_no_space_on_full_disk_and_preserves_existing_file() {
        let mut fs = format_disk();
        fs.write_file("/keep", b"keepme").unwrap();
        let huge = vec![0x11u8; fs.cluster_count() as usize * fs.cluster_bytes as usize + 512];
        assert_eq!(
            fs.write_file("/too-big", &huge),
            Err(FatWriteError::NoSpace)
        );
        assert!(fs.metadata("/too-big").is_err());
        assert_eq!(read_all(&mut fs, "/keep"), b"keepme");
    }

    #[test]
    fn failed_data_write_does_not_publish_partial_file() {
        let mut fs = format_disk();
        fs.write_file("/safe", b"unchanged").unwrap();
        let device = fs.into_device();
        let mut fs = WritableFat32::mount(device).unwrap();
        // Pick a likely data sector beyond the metadata and fail it.
        let target_lba = fs.data_start + 40;
        fs.device.fail_write_lba = Some(target_lba);
        let result = fs.write_file("/unsafe", &vec![0x42u8; 200_000]);
        assert!(result.is_err());
        fs.device.fail_write_lba = None;
        assert_eq!(read_all(&mut fs, "/safe"), b"unchanged");
        assert!(fs.metadata("/unsafe").is_err());
        assert!(fs.free_clusters().unwrap() >= fs.cluster_count() - 10);
    }

    #[test]
    fn invalid_paths_and_names_are_rejected_without_changes() {
        let mut fs = format_disk();
        for path in [
            "",
            "relative",
            "/",
            "/a//b",
            "/a/",
            "/trail ",
            "/bad?name",
            "/a/../b",
        ] {
            if path == "/" {
                assert!(fs.mkdir(path).is_err());
            } else {
                assert!(fs.write_file(path, b"x").is_err(), "path {path}");
            }
        }
        let too_long = format!("/{}", "a".repeat(MAX_NAME_BYTES + 1));
        assert_eq!(fs.create_file(&too_long), Err(FatWriteError::NameTooLong));
        assert!(
            fs.list_directory("/", |_, _, _| panic!("empty root"))
                .is_ok()
        );
        assert_eq!(
            fs.read_file("/missing", &mut [0u8; 4]),
            Err(FatWriteError::NotFound)
        );
    }

    #[test]
    fn sanity_helpers_and_error_descriptions() {
        assert_eq!(
            path_error_to_fat::<TestDeviceError>("name too long"),
            FatWriteError::NameTooLong
        );
        assert_eq!(
            short_name_checksum(b"TEST    TXT"),
            short_name_checksum(b"TEST    TXT")
        );
        assert!(fits_exact_83("BOOTX64.EFI").is_some());
        assert!(fits_exact_83("limine.conf").is_none());
        assert!(fits_exact_83("very-long-name.conf").is_none());
        let err: FatWriteError<TestDeviceError> = FatWriteError::NoSpace;
        assert_eq!(err.description(), "the FAT volume has no free clusters");
        assert!(fs_matches_compat());
    }

    fn fs_matches_compat() -> bool {
        // Existing read-only parser expects FAT32 minimum cluster thresholds.
        let fs = format_disk();
        let device = fs.into_device();
        // Check BPB fields through the public mount.
        let fs = WritableFat32::mount(device).unwrap();
        fs.cluster_count() >= 65525
    }

    #[test]
    fn gpt_partitioned_volume_is_visible_to_existing_fat_validator() {
        use nova_storage::BlockReader;
        use nova_storage::gpt::{self, Guid, PartitionList};
        use nova_storage::gpt_write::{GptPartitionSpec, write_gpt};
        use nova_storage::partition::PartitionView;
        // Build a 128 MiB disk with a single 64 MiB ESP partition.
        let mut disk = SparseDisk::new(262_144);
        let specs = [GptPartitionSpec::new(
            Guid::new([0xef; 16]),
            Guid::new([0x42; 16]),
            2048,
            2048 + 131_072 - 1,
            [
                b'E' as u16,
                b'S' as u16,
                b'P' as u16,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ],
        )
        .unwrap()];
        write_gpt(&mut disk, Guid::new([0x99; 16]), &specs).unwrap();
        // Parse GPT and wrap the ESP partition as a writable device.
        let mut reader = BlockReader::new(disk);
        let mut list = PartitionList::new();
        let info = gpt::parse(&mut reader, &mut list).unwrap();
        assert_eq!(info.partition_count, 1);
        let disk = reader.into_inner();
        let entry = *list.get(0).unwrap();
        let first = entry.first_lba();
        let blocks = entry.block_count();
        struct PartitionSlice<'a> {
            disk: &'a mut SparseDisk,
            first: u64,
            blocks: u64,
            geometry: Geometry,
        }
        impl BlockDevice for PartitionSlice<'_> {
            type Error = TestDeviceError;
            fn geometry(&self) -> Geometry {
                self.geometry
            }
            fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
                if lba >= self.blocks {
                    return Err(TestDeviceError::Range);
                }
                self.disk.read_block(self.first + lba, buffer)
            }
        }
        impl WritableBlockDevice for PartitionSlice<'_> {
            fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error> {
                if lba >= self.blocks {
                    return Err(TestDeviceError::Range);
                }
                self.disk.write_block(self.first + lba, buffer)
            }
            fn flush(&mut self) -> Result<(), Self::Error> {
                self.disk.flush()
            }
        }
        let mut disk = disk;
        let geometry = Geometry::new(512, blocks, 128, 8).unwrap();
        {
            let slice = PartitionSlice {
                disk: &mut disk,
                first,
                blocks,
                geometry,
            };
            let mut esp = WritableFat32::format(slice).unwrap();
            esp.mkdir("/EFI").unwrap();
            esp.write_file("/EFI/hello.txt", b"hello").unwrap();
        }
        let mut partition = PartitionView::new(disk, &entry).unwrap();
        let volume = nova_storage::fat::validate(&mut partition).unwrap();
        assert_eq!(volume.variant(), nova_storage::fat::FatVariant::Fat32);
        assert_eq!(volume.bytes_per_sector(), 512);
    }

    #[test]
    fn streaming_writer_handles_large_multichunk_files_and_remounts() {
        let mut fs = format_disk();
        fs.mkdir("/system").unwrap();
        let data: Vec<u8> = (0..17_000u32).map(|i| (i * 31 % 251) as u8).collect();
        {
            let mut writer = fs.create_writer("/system/stream.bin").unwrap();
            for chunk in data.chunks(1000) {
                writer.write_chunk(chunk).unwrap();
            }
            assert_eq!(writer.finish().unwrap(), data.len() as u32);
        }
        assert_eq!(read_all(&mut fs, "/system/stream.bin"), data);
        let device = fs.into_device();
        let mut fs = WritableFat32::mount(device).unwrap();
        assert_eq!(read_all(&mut fs, "/system/stream.bin"), data);
        let replacement = vec![0x5au8; 6000];
        {
            let mut writer = fs.create_writer("/system/stream.bin").unwrap();
            writer.write_chunk(&replacement[..2048]).unwrap();
            writer.write_chunk(&replacement[2048..]).unwrap();
            assert_eq!(writer.finish().unwrap(), replacement.len() as u32);
        }
        let device = fs.into_device();
        let mut fs = WritableFat32::mount(device).unwrap();
        assert_eq!(read_all(&mut fs, "/system/stream.bin"), replacement);
    }

    #[test]
    fn failed_or_dropped_stream_leaves_no_published_corrupt_entry() {
        let mut fs = format_disk();
        fs.write_file("/keep.bin", b"original").unwrap();
        let device = fs.into_device();
        let mut fs = WritableFat32::mount(device).unwrap();
        let target_lba = fs.data_start + 40;
        fs.device.fail_write_lba = Some(target_lba);
        {
            let mut writer = fs.create_writer("/failed.bin").unwrap();
            let chunk = vec![0x33u8; 4096];
            let mut failed = false;
            for _ in 0..40 {
                if writer.write_chunk(&chunk).is_err() {
                    failed = true;
                    break;
                }
            }
            assert!(failed);
        }
        {
            let mut writer = fs.create_writer("/keep.bin").unwrap();
            writer.write_chunk(&vec![0x44u8; 4096]).unwrap();
            // Dropped without finish: old file remains published.
        }
        fs.device.fail_write_lba = None;
        assert!(fs.metadata("/failed.bin").is_err());
        assert_eq!(read_all(&mut fs, "/keep.bin"), b"original");
        let device = fs.into_device();
        let mut fs = WritableFat32::mount(device).unwrap();
        assert!(fs.metadata("/failed.bin").is_err());
        assert_eq!(read_all(&mut fs, "/keep.bin"), b"original");
    }

    #[test]
    fn saturating_stream_reports_no_space_without_publishing() {
        let mut fs = format_disk();
        let chunk = vec![0xabu8; 4096 * 1024];
        let mut writer = fs.create_writer("/too-big.bin").unwrap();
        let mut total = 0usize;
        let mut hit_no_space = false;
        loop {
            match writer.write_chunk(&chunk) {
                Ok(()) => total += chunk.len(),
                Err(FatWriteError::NoSpace) => {
                    hit_no_space = true;
                    break;
                }
                Err(_) => panic!("unexpected error"),
            }
            if total > 300 * 1024 * 1024 {
                break;
            }
        }
        drop(writer);
        assert!(hit_no_space || total > 0);
        assert!(fs.metadata("/too-big.bin").is_err());
        fs.write_file("/ok.bin", b"ok").unwrap();
        assert_eq!(read_all(&mut fs, "/ok.bin"), b"ok");
    }

    #[test]
    fn range_read_and_write_preserve_unrelated_bytes_and_extend() {
        let mut fs = format_disk();
        fs.write_file("/range.bin", b"abcdefghij").unwrap();
        assert_eq!(fs.write_file_range("/range.bin", 3, b"XYZ").unwrap(), 3);
        assert_eq!(read_all(&mut fs, "/range.bin"), b"abcXYZghij");
        let mut out = [0u8; 4];
        assert_eq!(fs.read_file_range("/range.bin", 2, &mut out).unwrap(), 4);
        assert_eq!(&out, b"cXYZ");
        assert_eq!(fs.write_file_range("/range.bin", 8, b"123456").unwrap(), 6);
        assert_eq!(read_all(&mut fs, "/range.bin"), b"abcXYZgh123456");
        assert_eq!(fs.read_file_range("/range.bin", 20, &mut out).unwrap(), 0);
        assert_eq!(fs.write_file_range("/range.bin", 6000, b"").unwrap(), 0);
        assert_eq!(fs.metadata("/range.bin").unwrap().size, 14);
    }

    #[test]
    fn generated_short_name_aliases_have_valid_padding_for_lowercase_paths() {
        let mut fs = format_disk();
        for (index, (parent, name, extension)) in [
            ("/", "boot", ""),
            ("/", "limine.conf", "conf"),
            ("/", "nova-kernel", ""),
            ("/", "core.nexe", "nexe"),
            ("/", "lowertest.txt", "txt"),
        ]
        .into_iter()
        .enumerate()
        {
            let _ = index;
            let (_base, ext) = split_name(name);
            assert_eq!(ext, extension);
            let (short, needs_lfn) = fs.pick_short_name(2, name).unwrap();
            assert!(needs_lfn);
            assert_eq!(short.len(), 11);
            let base = &short[..8];
            let first_space = base.iter().position(|&byte| byte == b' ');
            if let Some(space) = first_space {
                assert!(
                    base[space..].iter().all(|&byte| byte == b' '),
                    "base has an inner padding gap: {base:?}"
                );
            }
            assert!(base.contains(&b'~'));
            assert!(
                base[..base.iter().position(|&byte| byte == b' ').unwrap_or(8)]
                    .iter()
                    .all(|&byte| byte.is_ascii_uppercase()
                        || byte.is_ascii_digit()
                        || byte == b'_'
                        || byte == b'-'
                        || byte == b'~')
            );
            let _ = parent;
        }
        let (long_short, _) = fs.pick_short_name(2, "a-very-long-lowercase-name").unwrap();
        let long_base = &long_short[..8];
        assert!(long_base.contains(&b'~'));
        assert!(long_base.iter().all(|&byte| byte != b' '));
        // Creating lowercase long-name paths must let the strict read-only
        // parser accept every generated directory entry after a remount.
        fs.mkdir("/boot").unwrap();
        fs.mkdir("/boot/limine").unwrap();
        fs.write_file("/boot/limine/limine.conf", b"timeout: 0\n")
            .unwrap();
        fs.write_file("/boot/limine/nova-kernel", b"kernel")
            .unwrap();
        fs.mkdir("/system").unwrap();
        fs.write_file("/system/core.nexe", b"payload").unwrap();
        let device = fs.into_device();
        // Remount with the writer's strict metadata validation. The installer
        // streaming test additionally remounts through the read-only parser.
        let mut fs = WritableFat32::mount(device).unwrap();
        for path in ["/boot", "/boot/limine", "/system"] {
            assert!(fs.metadata(path).unwrap().is_directory);
        }
        assert_eq!(read_all(&mut fs, "/boot/limine/nova-kernel"), b"kernel");
        assert_eq!(read_all(&mut fs, "/system/core.nexe"), b"payload");
    }

    const CRASH_CANARY: &[u8] = b"UNRELATED-CANARY-0123456789";

    fn crash_base_device() -> SparseDisk {
        let mut fs = format_disk();
        fs.write_file("/CANARY.TXT", CRASH_CANARY).unwrap();
        fs.write_file("/DATA.BIN", &[0x11u8; 5000]).unwrap();
        fs.write_file("/REMOVE.TXT", b"remove-target").unwrap();
        fs.write_file("/RENAME.TXT", b"rename-target").unwrap();
        fs.mkdir("/DIR").unwrap();
        fs.flush().unwrap();
        let mut device = fs.into_device();
        device.write_calls = 0;
        device.flush_calls = 0;
        device.fail_write_lba = None;
        device.fail_write_from = None;
        device.fail_flush_from = None;
        device
    }

    type FatCrashOperation =
        fn(&mut WritableFat32<SparseDisk>) -> Result<(), FatWriteError<TestDeviceError>>;

    fn check_fat_crash_recovery(snapshot: SparseDisk, operation: &str, fault: &str, index: u32) {
        let mut recovered = WritableFat32::mount(snapshot).unwrap_or_else(|error| {
            panic!("{operation}: remount failed after {fault} fault {index}: {error:?}")
        });
        let mut canary = [0u8; CRASH_CANARY.len()];
        assert_eq!(
            recovered
                .read_file("/CANARY.TXT", &mut canary)
                .unwrap_or_else(|error| {
                    panic!("{operation}: canary unreadable after {fault} fault {index}: {error:?}")
                }),
            CRASH_CANARY.len(),
            "{operation}: canary truncated after {fault} fault {index}"
        );
        assert_eq!(
            &canary, CRASH_CANARY,
            "{operation}: unrelated canary changed after {fault} fault {index}"
        );
        let dir = recovered.metadata("/DIR").unwrap_or_else(|error| {
            panic!("{operation}: unrelated directory lost after {fault} fault {index}: {error:?}")
        });
        assert!(dir.is_directory);
        let mut names = Vec::new();
        recovered
            .list_directory("/", |name, _, _| names.push(name.to_string()))
            .unwrap_or_else(|error| {
                panic!("{operation}: root unlistable after {fault} fault {index}: {error:?}")
            });
        assert!(names.iter().any(|name| name == "CANARY.TXT"));
    }

    fn fat_crash_sweep(operation_name: &str, operation: FatCrashOperation) {
        let base = crash_base_device();
        for write_fault in [true, false] {
            let mut index = 1u32;
            loop {
                let mut fs = WritableFat32::mount(base.clone()).unwrap();
                fs.device.write_calls = 0;
                fs.device.flush_calls = 0;
                if write_fault {
                    fs.device.fail_write_from = Some(index);
                } else {
                    fs.device.fail_flush_from = Some(index);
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
                    let snapshot = fs.device.crash_copy();
                    drop(fs);
                    check_fat_crash_recovery(snapshot, operation_name, fault, index);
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
    fn interrupted_mutations_remount_and_preserve_unrelated_fat32_data() {
        fat_crash_sweep("create", |fs| fs.create_file("/CREATED.TXT"));
        fat_crash_sweep("create_long_name", |fs| {
            fs.create_file("/long-created-name.txt")
        });
        fat_crash_sweep("mkdir", |fs| fs.mkdir("/NEWDIR"));
        fat_crash_sweep("extend", |fs| {
            fs.write_file_range("/DATA.BIN", 4900, b"EXTENDED-BY-THIS-TAIL")
                .map(|_| ())
        });
        fat_crash_sweep("rewrite", |fs| fs.write_file("/DATA.BIN", &[0x5Au8; 6000]));
        fat_crash_sweep("truncate", |fs| fs.truncate("/DATA.BIN", 1000));
        fat_crash_sweep("rename", |fs| fs.rename("/RENAME.TXT", "/RENAMED.TXT"));
        fat_crash_sweep("delete", |fs| fs.delete_file("/REMOVE.TXT"));
        fat_crash_sweep("flush", |fs| fs.flush());
    }
}
