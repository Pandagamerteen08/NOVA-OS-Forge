use super::*;
use nova_storage::{BlockDevice, Geometry, WritableBlockDevice};
use std::vec;
use std::vec::Vec;

const SECTOR: usize = 512;
const SECTORS: usize = 4608;
const FAT_OFFSET: u32 = 24;
const FAT_LENGTH: u32 = 36;
const HEAP_OFFSET: u32 = 60;
const CLUSTER_COUNT: u32 = (SECTORS as u32) - HEAP_OFFSET;
const ROOT_CLUSTER: u32 = 2;
const BITMAP_CLUSTER: u32 = 3;
const BITMAP_SECOND_CLUSTER: u32 = 4;
const UPCASE_CLUSTER: u32 = 5;
const BITMAP_LENGTH: u64 = (CLUSTER_COUNT as u64).div_ceil(8);
const UPCASE_LENGTH: u64 = 10;
const FAT_EOC_MARK: u32 = 0xffff_ffff;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TestError {
    Range(u64),
    Flush,
}

struct MemDisk {
    data: Vec<u8>,
    block_size: usize,
    fail_write_lba: Option<u64>,
    fail_flush_at: Option<u32>,
    flushes: u32,
}

impl MemDisk {
    fn new(data: Vec<u8>) -> Self {
        Self::new_with_block(data, SECTOR)
    }

    fn new_with_block(data: Vec<u8>, block_size: usize) -> Self {
        Self {
            data,
            block_size,
            fail_write_lba: None,
            fail_flush_at: None,
            flushes: 0,
        }
    }
}

impl BlockDevice for MemDisk {
    type Error = TestError;

    fn geometry(&self) -> Geometry {
        Geometry::new(
            self.block_size,
            (self.data.len() / self.block_size) as u64,
            1,
            8,
        )
        .expect("geometry")
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        assert_eq!(buffer.len(), self.block_size, "read buffer size");
        if lba >= (self.data.len() / self.block_size) as u64 {
            return Err(TestError::Range(lba));
        }
        let start = lba as usize * self.block_size;
        buffer.copy_from_slice(&self.data[start..start + self.block_size]);
        Ok(())
    }
}

impl WritableBlockDevice for MemDisk {
    fn write_block(&mut self, lba: u64, buffer: &[u8]) -> Result<(), Self::Error> {
        assert_eq!(buffer.len(), self.block_size, "write buffer size");
        if self.fail_write_lba == Some(lba) || lba >= (self.data.len() / self.block_size) as u64 {
            return Err(TestError::Range(lba));
        }
        let start = lba as usize * self.block_size;
        self.data[start..start + self.block_size].copy_from_slice(buffer);
        Ok(())
    }

    fn flush(&mut self) -> Result<(), Self::Error> {
        self.flushes += 1;
        if self
            .fail_flush_at
            .is_some_and(|limit| self.flushes >= limit)
        {
            return Err(TestError::Flush);
        }
        Ok(())
    }
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn boot_checksum(region: &[u8]) -> u32 {
    let mut checksum = 0u32;
    for (index, &byte) in region.iter().enumerate() {
        if index == 106 || index == 107 || index == 112 {
            continue;
        }
        let carry = if checksum & 1 != 0 { 0x8000_0000 } else { 0 };
        checksum = (checksum >> 1)
            .wrapping_add(carry)
            .wrapping_add(u32::from(byte));
    }
    checksum
}

fn write_boot_region(region: &mut [u8]) {
    region.fill(0);
    region[0..3].copy_from_slice(&[0xeb, 0x76, 0x90]);
    region[3..11].copy_from_slice(b"EXFAT   ");
    put_u64(region, 72, SECTORS as u64);
    put_u32(region, 80, FAT_OFFSET);
    put_u32(region, 84, FAT_LENGTH);
    put_u32(region, 88, HEAP_OFFSET);
    put_u32(region, 92, CLUSTER_COUNT);
    put_u32(region, 96, ROOT_CLUSTER);
    put_u32(region, 100, 0x1234_5678);
    put_u16(region, 104, 0x0100);
    region[108] = 9;
    region[109] = 0;
    region[110] = 1;
    region[111] = 0x80;
    region[112] = 0xff;
    region[510] = 0x55;
    region[511] = 0xaa;
    let checksum = boot_checksum(&region[..SECTOR * 11]);
    for word in region[SECTOR * 11..SECTOR * 12].as_chunks_mut::<4>().0 {
        word.copy_from_slice(&checksum.to_le_bytes());
    }
}

fn rewrite_boot_checksum(data: &mut [u8], first_sector: usize) {
    let start = first_sector * SECTOR;
    let checksum = boot_checksum(&data[start..start + 11 * SECTOR]);
    let target = start + 11 * SECTOR;
    for word in data[target..target + SECTOR].as_chunks_mut::<4>().0 {
        word.copy_from_slice(&checksum.to_le_bytes());
    }
}

fn build_image() -> Vec<u8> {
    let mut data = vec![0u8; SECTORS * SECTOR];
    let mut main = [0u8; SECTOR * 12];
    write_boot_region(&mut main);
    data[..main.len()].copy_from_slice(&main);
    data[SECTOR * 12..SECTOR * 24].copy_from_slice(&main);

    let fat = &mut data[FAT_OFFSET as usize * SECTOR..];
    put_u32(fat, 0, 0xffff_fff8);
    put_u32(fat, 4, 0xffff_ffff);
    put_u32(fat, 8, FAT_EOC_MARK);
    put_u32(fat, 12, BITMAP_SECOND_CLUSTER);
    put_u32(fat, 16, FAT_EOC_MARK);
    put_u32(fat, 20, FAT_EOC_MARK);

    let bitmap_sector = HEAP_OFFSET as usize + (BITMAP_CLUSTER - 2) as usize;
    data[bitmap_sector * SECTOR] = 0x0f;
    let upcase_sector = HEAP_OFFSET as usize + (UPCASE_CLUSTER - 2) as usize;
    let upcase_bytes = [0x61u8, 0, 0x41, 0, 0x62, 0, 0x42, 0, 0x63, 0];
    data[upcase_sector * SECTOR..upcase_sector * SECTOR + 10].copy_from_slice(&upcase_bytes);
    let mut upcase_checksum = 0u32;
    for &byte in &upcase_bytes {
        let carry = if upcase_checksum & 1 != 0 {
            0x8000_0000
        } else {
            0
        };
        upcase_checksum = (upcase_checksum >> 1)
            .wrapping_add(carry)
            .wrapping_add(u32::from(byte));
    }

    let root_sector = HEAP_OFFSET as usize + (ROOT_CLUSTER - 2) as usize;
    let root = &mut data[root_sector * SECTOR..root_sector * SECTOR + 64];
    root.fill(0);
    root[0] = 0x81;
    put_u32(root, 20, BITMAP_CLUSTER);
    put_u64(root, 24, BITMAP_LENGTH);
    root[32] = 0x82;
    put_u32(root, 32 + 4, upcase_checksum);
    put_u32(root, 32 + 20, UPCASE_CLUSTER);
    put_u64(root, 32 + 24, UPCASE_LENGTH);
    data
}

fn mount_image(data: Vec<u8>) -> ExfatVolume<MemDisk> {
    ExfatVolume::mount(MemDisk::new(data)).expect("mount")
}

fn mark_all_used_except(data: &mut [u8], free_start: u32, free_count: u32) {
    for cluster in 2..=CLUSTER_COUNT + 1 {
        let index = (cluster - 2) as usize;
        let byte_index = index / 8;
        let bit = 1u8 << (index % 8);
        let cluster_in_chain = byte_index / SECTOR;
        let offset_in_cluster = byte_index % SECTOR;
        let sector = HEAP_OFFSET as usize
            + (BITMAP_CLUSTER - 2) as usize
            + cluster_in_chain
            + offset_in_cluster / SECTOR;
        let within = offset_in_cluster % SECTOR;
        let free = cluster >= free_start && cluster < free_start + free_count;
        if free {
            data[sector * SECTOR + within] &= !bit;
        } else {
            data[sector * SECTOR + within] |= bit;
        }
    }
}

fn empty_entry() -> ExfatRootEntry {
    ExfatRootEntry {
        name: [0; MAX_NAME_BYTES],
        name_len: 0,
        size: 0,
        is_directory: false,
        ascii_name: false,
    }
}

#[test]
fn mounts_creates_reads_lists_and_persists_a_file() {
    let mut volume = mount_image(build_image());
    assert_eq!(volume.cluster_size_bytes(), 512);
    assert_eq!(volume.root_capacity(), 16);
    assert_eq!(volume.geometry().root_cluster(), ROOT_CLUSTER);
    assert!(volume.lookup_root("HELLO.TXT").unwrap().is_none());

    let payload: Vec<u8> = (0..1500u32).map(|value| (value % 251) as u8).collect();
    let info = volume.create_file("HELLO.TXT", &payload).expect("create");
    assert_eq!(info.size, 1500);
    assert_eq!(info.first_cluster, 6);
    assert!(info.no_fat_chain);
    assert_eq!(info.entry_slot, 2);
    assert_eq!(volume.lookup_root("hello.txt").unwrap(), Some(info));

    let mut read_back = vec![0u8; 1500];
    assert_eq!(volume.read_file("Hello.Txt", &mut read_back).unwrap(), 1500);
    assert_eq!(read_back, payload);

    let mut entries = [empty_entry(); 4];
    assert_eq!(volume.list_root(&mut entries).unwrap(), 1);
    assert_eq!(&entries[0].name[..9], b"HELLO.TXT");
    assert_eq!(entries[0].name_len, 9);
    assert_eq!(entries[0].size, 1500);
    assert!(!entries[0].is_directory);
    assert!(entries[0].ascii_name);

    let empty = volume.create_file("EMPTY.TXT", b"").expect("empty create");
    assert_eq!(empty.size, 0);
    assert_eq!(empty.first_cluster, 0);
    let mut empty_out = [];
    assert_eq!(volume.read_file("empty.txt", &mut empty_out).unwrap(), 0);

    let disk = volume.into_device();
    assert!(disk.flushes >= 3);
    let mut remounted = ExfatVolume::mount(disk).expect("remount");
    let mut persisted = vec![0u8; 1500];
    assert_eq!(
        remounted.read_file("HELLO.TXT", &mut persisted).unwrap(),
        1500
    );
    assert_eq!(persisted, payload);
    assert_eq!(remounted.list_root(&mut entries).unwrap(), 2);
    let mut small = [0u8; 4];
    assert_eq!(
        remounted.read_file("HELLO.TXT", &mut small),
        Err(ExfatFsError::BufferTooSmall)
    );
    assert_eq!(remounted.lookup_root("MISSING.TXT").unwrap(), None);
    assert_eq!(
        remounted.read_file("MISSING.TXT", &mut small),
        Err(ExfatFsError::NotFound)
    );
}

#[test]
fn rejects_bad_boot_regions_checksums_and_unsafe_flags() {
    let mut data = build_image();
    data[3] = b'X';
    assert!(matches!(
        ExfatVolume::mount(MemDisk::new(data)),
        Err(ExfatFsError::Boot { .. })
    ));

    let mut data = build_image();
    data[5 * SECTOR] = 1;
    assert!(matches!(
        ExfatVolume::mount(MemDisk::new(data)),
        Err(ExfatFsError::MainBootChecksum)
    ));

    let mut data = build_image();
    data[17 * SECTOR] = 1;
    assert!(matches!(
        ExfatVolume::mount(MemDisk::new(data)),
        Err(ExfatFsError::BackupBootChecksum)
    ));

    let mut data = build_image();
    data[106] |= 0x02;
    assert!(matches!(
        ExfatVolume::mount(MemDisk::new(data)),
        Err(ExfatFsError::VolumeDirty)
    ));
    let mut data = build_image();
    data[106] |= 0x04;
    assert!(matches!(
        ExfatVolume::mount(MemDisk::new(data)),
        Err(ExfatFsError::MediaFailure)
    ));

    let mut data = build_image();
    let backup = 12 * SECTOR;
    put_u32(&mut data, backup + 100, 0x9999_9999);
    rewrite_boot_checksum(&mut data, 12);
    assert!(matches!(
        ExfatVolume::mount(MemDisk::new(data)),
        Err(ExfatFsError::BackupMismatch)
    ));

    let mut data = build_image();
    data[110] = 2;
    data[12 * SECTOR + 110] = 2;
    rewrite_boot_checksum(&mut data, 0);
    rewrite_boot_checksum(&mut data, 12);
    assert!(matches!(
        ExfatVolume::mount(MemDisk::new(data)),
        Err(ExfatFsError::UnsupportedFeature)
    ));
}

#[test]
fn rejects_corrupt_metadata_and_chains() {
    let mut data = build_image();
    put_u32(&mut data, FAT_OFFSET as usize * SECTOR + 8, 0);
    assert!(matches!(
        ExfatVolume::mount(MemDisk::new(data)),
        Err(ExfatFsError::CorruptChain)
    ));

    let mut data = build_image();
    let root_offset = (HEAP_OFFSET as usize + (ROOT_CLUSTER - 2) as usize) * SECTOR;
    put_u32(&mut data, root_offset + 20, 0);
    assert!(matches!(
        ExfatVolume::mount(MemDisk::new(data)),
        Err(ExfatFsError::Corrupt)
    ));

    let mut data = build_image();
    data[root_offset] = 0x83;
    assert!(matches!(
        ExfatVolume::mount(MemDisk::new(data)),
        Err(ExfatFsError::MissingAllocationBitmap)
    ));

    let mut volume = mount_image(build_image());
    volume.create_file("DATA.BIN", &[7u8; 100]).expect("create");
    let mut disk = volume.into_device();
    let offset = (HEAP_OFFSET as usize + (ROOT_CLUSTER - 2) as usize) * SECTOR + 2 * 32;
    disk.data[offset + 2] ^= 0x01;
    assert!(matches!(
        ExfatVolume::mount(disk),
        Err(ExfatFsError::Corrupt)
    ));
}

#[test]
fn refuses_invalid_names_duplicates_oversize_and_small_outputs() {
    let mut volume = mount_image(build_image());
    for bad in ["", "a/b", "a\\b", "BAD.", "TRAIL ", "bad:name", "QUEST?"] {
        assert_eq!(
            volume.create_file(bad, b"x"),
            Err(ExfatFsError::InvalidName),
            "name {bad:?}"
        );
    }
    assert_eq!(
        volume.create_file("\u{e9}.txt", b"x"),
        Err(ExfatFsError::InvalidName)
    );
    let long = "A".repeat(65);
    assert_eq!(
        volume.create_file(&long, b"x"),
        Err(ExfatFsError::NameTooLong)
    );
    assert_eq!(
        volume.create_file("TOO.BIG", &vec![0u8; MAX_FILE_BYTES + 1]),
        Err(ExfatFsError::FileTooLarge)
    );
    volume.create_file("ONE.TXT", b"one").expect("first");
    assert_eq!(
        volume.create_file("one.txt", b"two"),
        Err(ExfatFsError::AlreadyExists)
    );
    let mut entries = [empty_entry(); 1];
    assert_eq!(
        volume.create_file("TWO.TXT", b"two").expect("second").size,
        3
    );
    assert_eq!(
        volume.list_root(&mut entries),
        Err(ExfatFsError::BufferTooSmall)
    );
}

#[test]
fn refuses_non_contiguous_allocation_and_reports_flush_failures() {
    let mut data = build_image();
    mark_all_used_except(&mut data, 10, 3);
    let mut volume = mount_image(data);
    assert_eq!(
        volume.create_file("FOUR.BIN", &[1u8; 4 * 512]),
        Err(ExfatFsError::NoContiguousSpace)
    );
    assert!(volume.lookup_root("FOUR.BIN").unwrap().is_none());
    let created = volume
        .create_file("THREE.BIN", &[2u8; 3 * 512])
        .expect("three clusters fit");
    assert_eq!(created.first_cluster, 10);
    let mut read_back = vec![0u8; 3 * 512];
    assert_eq!(volume.read_file("THREE.BIN", &mut read_back).unwrap(), 1536);
    assert!(read_back.iter().all(|&byte| byte == 2));

    let data = build_image();
    let mut disk = MemDisk::new(data.clone());
    disk.fail_flush_at = Some(1);
    let mut volume = ExfatVolume::mount(disk).expect("mount");
    assert_eq!(
        volume.create_file("FAIL.BIN", &[9u8; 100]),
        Err(ExfatFsError::Flush {
            error: TestError::Flush
        })
    );
    assert!(volume.lookup_root("FAIL.BIN").unwrap().is_none());
    let mut fresh = mount_image(data);
    assert!(fresh.lookup_root("FAIL.BIN").unwrap().is_none());
}

fn ascii_hash(name: &[u8]) -> u16 {
    let mut hash = 0u16;
    for &byte in name {
        let upper = if byte.is_ascii_lowercase() {
            byte - 32
        } else {
            byte
        };
        for unit_byte in [upper, 0u8] {
            let carry = if hash & 1 != 0 { 0x8000 } else { 0 };
            hash = (hash >> 1)
                .wrapping_add(carry)
                .wrapping_add(u16::from(unit_byte));
        }
    }
    hash
}

fn put_file_set(
    data: &mut [u8],
    root_offset: usize,
    slot: usize,
    name: &str,
    first_cluster: u32,
    data_length: u64,
    no_fat_chain: bool,
) {
    let bytes = name.as_bytes();
    let name_slots = bytes.len().div_ceil(15);
    let total = 2 + name_slots;
    let start = root_offset + slot * 32;
    let mut set = vec![0u8; total * 32];
    set[0] = 0x85;
    set[1] = (total - 1) as u8;
    put_u16(&mut set, 4, 0x20);
    set[32] = 0xc0;
    set[33] = if no_fat_chain { 0x03 } else { 0x01 };
    set[35] = bytes.len() as u8;
    put_u16(&mut set, 36, ascii_hash(bytes));
    put_u64(&mut set, 40, data_length);
    put_u32(&mut set, 52, first_cluster);
    put_u64(&mut set, 56, data_length);
    for (slot_index, chunk) in bytes.chunks(15).enumerate() {
        let base = (2 + slot_index) * 32;
        set[base] = 0xc1;
        for (unit_index, &byte) in chunk.iter().enumerate() {
            put_u16(&mut set, base + 2 + unit_index * 2, u16::from(byte));
        }
    }
    let mut checksum = 0u16;
    for (index, &byte) in set.iter().enumerate() {
        if index == 2 || index == 3 {
            continue;
        }
        let carry = if checksum & 1 != 0 { 0x8000 } else { 0 };
        checksum = (checksum >> 1)
            .wrapping_add(carry)
            .wrapping_add(u16::from(byte));
    }
    put_u16(&mut set, 2, checksum);
    data[start..start + set.len()].copy_from_slice(&set);
}

#[test]
fn reads_a_fat_chained_file_and_rejects_a_corrupt_chain() {
    let mut data = build_image();
    let root_offset = (HEAP_OFFSET as usize + (ROOT_CLUSTER - 2) as usize) * SECTOR;
    put_file_set(&mut data, root_offset, 2, "CHAIN.BIN", 6, 1024, false);
    put_u32(&mut data, FAT_OFFSET as usize * SECTOR + 6 * 4, 9);
    put_u32(
        &mut data,
        FAT_OFFSET as usize * SECTOR + 9 * 4,
        FAT_EOC_MARK,
    );
    // Bitmap: clusters 6 and 9 (bitmap indices 4 and 7) are in use.
    let bitmap_offset = (HEAP_OFFSET as usize + (BITMAP_CLUSTER - 2) as usize) * SECTOR;
    data[bitmap_offset] = 0x0f | 0x10 | 0x80;
    let cluster6 = (HEAP_OFFSET as usize + (6 - 2) as usize) * SECTOR;
    let cluster9 = (HEAP_OFFSET as usize + (9 - 2) as usize) * SECTOR;
    data[cluster6..cluster6 + SECTOR].fill(0x61);
    data[cluster9..cluster9 + SECTOR].fill(0x62);

    let mut volume = mount_image(data);
    let info = volume.lookup_root("chain.bin").unwrap().expect("entry");
    assert!(!info.no_fat_chain);
    assert_eq!(info.first_cluster, 6);
    assert_eq!(info.size, 1024);
    let mut read_back = vec![0u8; 1024];
    assert_eq!(volume.read_file("CHAIN.BIN", &mut read_back).unwrap(), 1024);
    assert!(read_back[..512].iter().all(|&byte| byte == 0x61));
    assert!(read_back[512..].iter().all(|&byte| byte == 0x62));

    let mut disk = volume.into_device();
    put_u32(&mut disk.data, FAT_OFFSET as usize * SECTOR + 6 * 4, 6);
    let mut volume = ExfatVolume::mount(disk).expect("entry set still valid");
    let mut output = vec![0u8; 1024];
    assert_eq!(
        volume.read_file("CHAIN.BIN", &mut output),
        Err(ExfatFsError::CorruptChain)
    );
}

fn build_image_4k() -> Vec<u8> {
    const BLOCK: usize = 4096;
    const TOTAL: usize = 300;
    const FAT_OFF: usize = 24;
    const FAT_LEN: usize = 8;
    const HEAP: usize = 32;
    const CLUSTERS: u32 = (TOTAL - HEAP) as u32;
    const ROOT: u32 = 2;
    const BITMAP: u32 = 3;
    const UPCASE: u32 = 4;
    const BITMAP_BYTES: u64 = (CLUSTERS as u64).div_ceil(8);

    let mut data = vec![0u8; TOTAL * BLOCK];
    let mut region = vec![0u8; 12 * BLOCK];
    region[0..3].copy_from_slice(&[0xeb, 0x76, 0x90]);
    region[3..11].copy_from_slice(b"EXFAT   ");
    put_u64(&mut region, 72, TOTAL as u64);
    put_u32(&mut region, 80, FAT_OFF as u32);
    put_u32(&mut region, 84, FAT_LEN as u32);
    put_u32(&mut region, 88, HEAP as u32);
    put_u32(&mut region, 92, CLUSTERS);
    put_u32(&mut region, 96, ROOT);
    put_u32(&mut region, 100, 0x4b34_5678);
    put_u16(&mut region, 104, 0x0100);
    region[108] = 12;
    region[109] = 0;
    region[110] = 1;
    region[111] = 0x80;
    region[112] = 0xff;
    region[510] = 0x55;
    region[511] = 0xaa;
    let mut checksum = 0u32;
    for (index, &byte) in region[..11 * BLOCK].iter().enumerate() {
        if index == 106 || index == 107 || index == 112 {
            continue;
        }
        let carry = if checksum & 1 != 0 { 0x8000_0000 } else { 0 };
        checksum = (checksum >> 1)
            .wrapping_add(carry)
            .wrapping_add(u32::from(byte));
    }
    for word in region[11 * BLOCK..12 * BLOCK].as_chunks_mut::<4>().0 {
        word.copy_from_slice(&checksum.to_le_bytes());
    }
    data[..12 * BLOCK].copy_from_slice(&region);
    data[12 * BLOCK..24 * BLOCK].copy_from_slice(&region);

    let fat = FAT_OFF * BLOCK;
    put_u32(&mut data, fat, 0xffff_fff8);
    put_u32(&mut data, fat + 4, 0xffff_ffff);
    put_u32(&mut data, fat + 8, FAT_EOC_MARK);
    put_u32(&mut data, fat + 12, FAT_EOC_MARK);
    put_u32(&mut data, fat + 16, FAT_EOC_MARK);
    let bitmap_offset = (HEAP + (BITMAP - 2) as usize) * BLOCK;
    data[bitmap_offset] = 0x07;
    let upcase_offset = (HEAP + (UPCASE - 2) as usize) * BLOCK;
    data[upcase_offset..upcase_offset + 10]
        .copy_from_slice(&[0x61, 0, 0x41, 0, 0x62, 0, 0x42, 0, 0x63, 0]);
    let root_offset = (HEAP + (ROOT - 2) as usize) * BLOCK;
    data[root_offset] = 0x81;
    put_u32(&mut data, root_offset + 20, BITMAP);
    put_u64(&mut data, root_offset + 24, BITMAP_BYTES);
    data[root_offset + 32] = 0x82;
    put_u32(&mut data, root_offset + 32 + 20, UPCASE);
    put_u64(&mut data, root_offset + 32 + 24, 10);
    data
}

#[test]
fn mounts_and_writes_with_4096_byte_blocks_and_clusters() {
    let mut volume =
        ExfatVolume::mount(MemDisk::new_with_block(build_image_4k(), 4096)).expect("4k volume");
    assert_eq!(volume.cluster_size_bytes(), 4096);
    assert_eq!(volume.root_capacity(), 128);
    let payload: Vec<u8> = (0..5000u32).map(|value| (value % 239) as u8).collect();
    let info = volume.create_file("BIG.BIN", &payload).expect("create");
    assert_eq!(info.first_cluster, 5);
    assert_eq!(info.size, 5000);
    let mut read_back = vec![0u8; 5000];
    assert_eq!(volume.read_file("big.bin", &mut read_back).unwrap(), 5000);
    assert_eq!(read_back, payload);
    let disk = volume.into_device();
    let mut remounted =
        ExfatVolume::mount(MemDisk::new_with_block(disk.data.clone(), 4096)).expect("remount");
    let mut persisted = vec![0u8; 5000];
    assert_eq!(
        remounted.read_file("BIG.BIN", &mut persisted).unwrap(),
        5000
    );
    assert_eq!(persisted, payload);
}

#[test]
fn reports_directory_full_when_no_slot_run_remains() {
    let mut volume = mount_image(build_image());
    for index in 0..4u8 {
        let name = ["A0.TXT", "A1.TXT", "A2.TXT", "A3.TXT"][usize::from(index)];
        volume.create_file(name, b"x").expect("fits");
    }
    assert_eq!(
        volume.create_file("A4.TXT", b"x"),
        Err(ExfatFsError::DirectoryFull)
    );
}
