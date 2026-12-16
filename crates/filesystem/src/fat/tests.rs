extern crate std;

use super::*;
use nova_storage::gpt::{self, PartitionList};
use nova_storage::{BlockReader, Geometry};
use std::cell::RefCell;
use std::format;
use std::rc::Rc;
use std::string::String;
use std::sync::{Arc, OnceLock};
use std::vec;
use std::vec::Vec;

const SECTOR: usize = 512;
const PARTITION_FIRST: u64 = 34;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TestError {
    Transport,
}

struct Disk {
    data: Arc<Vec<u8>>,
    geometry: Geometry,
    reads: Rc<RefCell<Vec<u64>>>,
    fail_at: Option<u64>,
}

impl Disk {
    fn new(data: Arc<Vec<u8>>, blocks: u64, fail_at: Option<u64>) -> (Self, Rc<RefCell<Vec<u64>>>) {
        let reads = Rc::new(RefCell::new(Vec::new()));
        let geometry = Geometry::new(SECTOR, blocks, 512, 1).expect("test geometry");
        (
            Self {
                data,
                geometry,
                reads: Rc::clone(&reads),
                fail_at,
            },
            reads,
        )
    }
}

impl BlockDevice for Disk {
    type Error = TestError;

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        if buffer.len() != SECTOR {
            return Err(TestError::Transport);
        }

        if lba >= self.geometry.block_count() {
            return Err(TestError::Transport);
        }

        self.reads.borrow_mut().push(lba);

        if self.fail_at == Some(lba) {
            return Err(TestError::Transport);
        }

        let start = lba as usize * SECTOR;
        buffer.copy_from_slice(&self.data[start..start + SECTOR]);
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Fat12,
    Fat16,
    Fat32,
}

struct Spec {
    total_sectors: u32,
    fat16: u16,
    fat32: u32,
    root_entries: u16,
    reserved: u16,
    ext_flags: u16,
    fsinfo: u16,
    backup: u16,
    fat_start: u64,
    fat_sectors: u64,
}

fn spec(kind: Kind) -> Spec {
    match kind {
        Kind::Fat12 => Spec {
            total_sectors: 512,
            fat16: 2,
            fat32: 0,
            root_entries: 224,
            reserved: 1,
            ext_flags: 0,
            fsinfo: 0,
            backup: 0,
            fat_start: 1,
            fat_sectors: 2,
        },
        Kind::Fat16 => Spec {
            total_sectors: 4163,
            fat16: 17,
            fat32: 0,
            root_entries: 512,
            reserved: 1,
            ext_flags: 0,
            fsinfo: 0,
            backup: 0,
            fat_start: 1,
            fat_sectors: 17,
        },
        Kind::Fat32 => Spec {
            total_sectors: 66_581,
            fat16: 0,
            fat32: 512,
            root_entries: 0,
            reserved: 32,
            ext_flags: 0x0081,
            fsinfo: 1,
            backup: 6,
            fat_start: 32,
            fat_sectors: 512,
        },
    }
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

const ATTR_DIRECTORY: u8 = 0x10;
const ATTR_VOLUME_ID: u8 = 0x08;
const ATTR_ARCHIVE: u8 = 0x20;
const ATTR_LFN: u8 = 0x0f;

/// Fixture copy of the thirteen UTF-16 fields in one long-name slot.
const LFN_OFFSETS: [usize; 13] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];

fn layout(kind: Kind) -> (u64, u64) {
    let spec = spec(kind);
    let fat_sectors = if kind == Kind::Fat32 {
        u64::from(spec.fat32)
    } else {
        u64::from(spec.fat16)
    };
    let first_root = u64::from(spec.reserved) + 2 * fat_sectors;
    let root_sectors = (u64::from(spec.root_entries) * 32).div_ceil(SECTOR as u64);
    (first_root, first_root + root_sectors)
}

fn cluster_sector(kind: Kind, cluster: u32) -> u64 {
    let (_, first_data) = layout(kind);
    first_data + u64::from(cluster) - 2
}

fn make_entry(name: &[u8; 11], attributes: u8, cluster: u32, size: u32) -> [u8; 32] {
    let mut entry = [0u8; 32];
    entry[..11].copy_from_slice(name);
    entry[11] = attributes;
    entry[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
    entry[26..28].copy_from_slice(&((cluster & 0xffff) as u16).to_le_bytes());
    entry[28..32].copy_from_slice(&size.to_le_bytes());
    entry
}

fn deleted_slot() -> [u8; 32] {
    [0xe5; 32]
}

/// Builds one long-name slot sequence from raw UTF-16 units, in on-disk order.
fn lfn_slots_raw(stored_name: &[u8; 11], units: &[u16]) -> Vec<[u8; 32]> {
    let count = units.len().div_ceil(13).max(1);
    let mut padded = units.to_vec();

    if !units.len().is_multiple_of(13) {
        padded.push(0x0000);
    }

    padded.resize(count * 13, 0xffff);

    let checksum = long_name_checksum(stored_name);
    let mut slots = Vec::new();

    for ordinal in (1..=count).rev() {
        let mut entry = [0u8; 32];
        entry[0] = ordinal as u8 | if ordinal == count { 0x40 } else { 0 };
        entry[11] = ATTR_LFN;
        entry[13] = checksum;

        for (index, offset) in LFN_OFFSETS.iter().enumerate() {
            let unit = padded[(ordinal - 1) * 13 + index];
            entry[*offset..*offset + 2].copy_from_slice(&unit.to_le_bytes());
        }

        slots.push(entry);
    }

    slots
}

fn lfn_slots(stored_name: &[u8; 11], long_name: &str) -> Vec<[u8; 32]> {
    let units: Vec<u16> = long_name.encode_utf16().collect();
    assert!(units.len() <= MAX_LONG_NAME_UNITS);
    lfn_slots_raw(stored_name, &units)
}

fn utf16_units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Builds one complete long-name slot from exactly thirteen code units.
fn single_lfn_slot(stored_name: &[u8; 11], units: &[u16; 13]) -> [u8; 32] {
    let mut entry = [0u8; 32];
    entry[0] = 0x41;
    entry[11] = ATTR_LFN;
    entry[13] = long_name_checksum(stored_name);

    for (index, offset) in LFN_OFFSETS.iter().enumerate() {
        entry[*offset..*offset + 2].copy_from_slice(&units[index].to_le_bytes());
    }

    entry
}

fn write_entry(
    data: &mut [u8],
    volume_start: usize,
    relative_sector: u64,
    slot: usize,
    entry: &[u8; 32],
) {
    let offset = volume_start + relative_sector as usize * SECTOR + slot * 32;
    data[offset..offset + 32].copy_from_slice(entry);
}

fn write_slots(data: &mut [u8], volume_start: usize, relative_sector: u64, slots: &[[u8; 32]]) {
    for (slot, entry) in slots.iter().enumerate() {
        write_entry(data, volume_start, relative_sector, slot, entry);
    }
}

fn fill_deleted_sector(data: &mut [u8], volume_start: usize, relative_sector: u64) {
    let offset = volume_start + relative_sector as usize * SECTOR;

    for slot in 0..(SECTOR / 32) {
        data[offset + slot * 32..offset + slot * 32 + 32].fill(0xe5);
    }
}

fn root_slots() -> Vec<[u8; 32]> {
    let mut slots = Vec::new();
    slots.push(make_entry(b"NOVA       ", ATTR_VOLUME_ID, 0, 0));

    let mut deleted = make_entry(b"GONE    TXT", ATTR_ARCHIVE, 0, 0);
    deleted[0] = 0xe5;
    slots.push(deleted);

    slots.extend(lfn_slots(b"HELLO   TXT", "Cross Sector Name.txt"));
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));
    slots.extend(lfn_slots(b"DATA    BIN", "Café Menu.txt"));
    slots.push(make_entry(b"DATA    BIN", ATTR_ARCHIVE, 20, 5));
    slots.push(make_entry(b"SUBDIR     ", ATTR_DIRECTORY, 30, 0));
    slots.push(make_entry(b"EMPTYDIR   ", ATTR_DIRECTORY, 48, 0));
    slots.push(make_entry(b"SYSTEM  SYS", 0x27, 0, 0));
    slots.push(make_entry(
        &[
            0x05, b'S', b'C', b'A', b'P', b'E', b'D', b' ', b'B', b'I', b'N',
        ],
        ATTR_ARCHIVE,
        0,
        0,
    ));
    slots
}

fn write_directory_fixture(kind: Kind, data: &mut [u8], volume_start: usize) {
    let mut entries = root_slots();
    let (first_root, _first_data) = layout(kind);

    while entries.len() < SECTOR / 32 {
        entries.push(deleted_slot());
    }

    if kind == Kind::Fat32 {
        write_slots(data, volume_start, cluster_sector(kind, 2), &entries);
        fill_deleted_sector(data, volume_start, cluster_sector(kind, 3));
        fill_deleted_sector(data, volume_start, cluster_sector(kind, 4));
    } else {
        write_slots(data, volume_start, first_root, &entries);
    }

    let subdir_start = cluster_sector(kind, 30);
    fill_deleted_sector(data, volume_start, subdir_start);
    fill_deleted_sector(data, volume_start, cluster_sector(kind, 31));
    fill_deleted_sector(data, volume_start, cluster_sector(kind, 32));

    let mut subdir = vec![
        make_entry(b".          ", ATTR_DIRECTORY, 30, 0),
        make_entry(b"..         ", ATTR_DIRECTORY, 0, 0),
    ];
    subdir.extend(lfn_slots(b"FILE    TXT", "Rocket 🚀 Launch.bin"));
    subdir.push(make_entry(b"FILE    TXT", ATTR_ARCHIVE, 20, 5));
    write_slots(data, volume_start, subdir_start, &subdir);

    let subdir_end = cluster_sector(kind, 32);
    write_entry(
        data,
        volume_start,
        subdir_end,
        0,
        &make_entry(b"LAST    BIN", ATTR_ARCHIVE, 0, 0),
    );
    write_entry(data, volume_start, subdir_end, 1, &[0u8; 32]);

    let empty_dir = cluster_sector(kind, 48);
    write_entry(
        data,
        volume_start,
        empty_dir,
        0,
        &make_entry(b"INNER   TXT", ATTR_ARCHIVE, 0, 0),
    );
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;

    for byte in data {
        crc ^= u32::from(*byte);

        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }

    !crc
}

fn gpt_header(
    current_lba: u64,
    backup_lba: u64,
    entries_lba: u64,
    entries_crc: u32,
    usable_last: u64,
) -> [u8; 512] {
    let mut header = [0u8; 512];
    header[0..8].copy_from_slice(b"EFI PART");
    put_u32(&mut header, 8, 0x0001_0000);
    put_u32(&mut header, 12, 92);
    put_u32(&mut header, 16, 0);
    put_u32(&mut header, 20, 0);
    put_u64(&mut header, 24, current_lba);
    put_u64(&mut header, 32, backup_lba);
    put_u64(&mut header, 40, PARTITION_FIRST);
    put_u64(&mut header, 48, usable_last);
    header[56..72].copy_from_slice(&[0x42; 16]);
    put_u64(&mut header, 72, entries_lba);
    put_u32(&mut header, 80, 128);
    put_u32(&mut header, 84, 128);
    put_u32(&mut header, 88, entries_crc);
    let crc = crc32(&header[..92]);
    put_u32(&mut header, 16, crc);
    header
}

fn build_image(kind: Kind) -> Arc<Vec<u8>> {
    let spec = spec(kind);
    let total_blocks = PARTITION_FIRST + u64::from(spec.total_sectors) + 34;
    let mut data = vec![0u8; total_blocks as usize * SECTOR];

    let mut mbr = [0u8; 512];
    mbr[446 + 4] = 0xee;
    put_u32(&mut mbr, 446 + 8, 1);
    put_u32(&mut mbr, 446 + 12, (total_blocks - 1) as u32);
    mbr[510..512].copy_from_slice(&[0x55, 0xaa]);
    data[0..512].copy_from_slice(&mbr);

    let mut entries = vec![0u8; 128 * 128];
    entries[0..16].copy_from_slice(&[0x11; 16]);
    entries[16..32].copy_from_slice(&[0x22; 16]);
    put_u64(&mut entries, 32, PARTITION_FIRST);
    put_u64(
        &mut entries,
        40,
        PARTITION_FIRST + u64::from(spec.total_sectors) - 1,
    );
    let name = "NOVA-TEST".encode_utf16();
    for (index, unit) in name.enumerate() {
        entries[56 + index * 2..58 + index * 2].copy_from_slice(&unit.to_le_bytes());
    }

    let entries_crc = crc32(&entries);
    let usable_last = total_blocks - 34;
    let primary = gpt_header(1, total_blocks - 1, 2, entries_crc, usable_last);
    let backup = gpt_header(
        total_blocks - 1,
        1,
        total_blocks - 33,
        entries_crc,
        usable_last,
    );

    data[512..1024].copy_from_slice(&primary);
    data[1024..1024 + entries.len()].copy_from_slice(&entries);
    let backup_entries = (total_blocks - 33) as usize * SECTOR;
    data[backup_entries..backup_entries + entries.len()].copy_from_slice(&entries);
    data[(total_blocks - 1) as usize * SECTOR..total_blocks as usize * SECTOR]
        .copy_from_slice(&backup);

    let volume_start = PARTITION_FIRST as usize * SECTOR;
    let mut boot = [0u8; 512];
    put_u16(&mut boot, 11, 512);
    boot[13] = 1;
    put_u16(&mut boot, 14, spec.reserved);
    boot[16] = 2;
    put_u16(&mut boot, 17, spec.root_entries);
    if kind == Kind::Fat32 {
        put_u16(&mut boot, 19, 0);
        put_u32(&mut boot, 32, spec.total_sectors);
    } else {
        put_u16(&mut boot, 19, spec.total_sectors as u16);
        put_u32(&mut boot, 32, 0);
    }
    boot[21] = 0xf8;
    put_u16(&mut boot, 22, spec.fat16);
    put_u32(&mut boot, 36, spec.fat32);
    put_u16(&mut boot, 40, spec.ext_flags);
    put_u16(&mut boot, 42, 0);
    put_u32(&mut boot, 44, 2);
    put_u16(&mut boot, 48, spec.fsinfo);
    put_u16(&mut boot, 50, spec.backup);
    boot[510..512].copy_from_slice(&[0x55, 0xaa]);
    data[volume_start..volume_start + 512].copy_from_slice(&boot);

    if kind == Kind::Fat32 {
        let mut fsinfo = [0u8; 512];
        put_u32(&mut fsinfo, 0, 0x4161_5252);
        put_u32(&mut fsinfo, 484, 0x6141_7272);
        put_u32(&mut fsinfo, 488, 65_500);
        put_u32(&mut fsinfo, 492, 2);
        put_u32(&mut fsinfo, 508, 0xaa55_0000);
        data[volume_start + SECTOR..volume_start + 2 * SECTOR].copy_from_slice(&fsinfo);
        data[volume_start + 6 * SECTOR..volume_start + 7 * SECTOR].copy_from_slice(&boot);
    }

    let table_bytes = spec.fat_sectors as usize * SECTOR;
    let mut first = vec![0u8; table_bytes];
    let mut second = vec![0u8; table_bytes];

    match kind {
        Kind::Fat12 => {
            set_fat12(&mut first, 0, 0xff8);
            set_fat12(&mut first, 1, 0xfff);
            set_fat12(&mut first, 2, 3);
            set_fat12(&mut first, 3, 4);
            set_fat12(&mut first, 4, 0xfff);
            set_fat12(&mut first, 5, 0);
            set_fat12(&mut first, 6, 0xff0);
            set_fat12(&mut first, 7, 0xff7);
            set_fat12(&mut first, 8, 8);
            set_fat12(&mut first, 9, 10);
            set_fat12(&mut first, 10, 9);
            set_fat12(&mut first, 12, 500);
            set_fat12(&mut first, 14, 15);
            set_fat12(&mut first, 15, 0);
            set_fat12(&mut first, 16, 17);
            set_fat12(&mut first, 17, 0xff2);
            set_fat12(&mut first, 18, 19);
            set_fat12(&mut first, 19, 0xff7);
            set_fat12(&mut first, 20, 0xfff);
            set_fat12(&mut first, 30, 31);
            set_fat12(&mut first, 31, 32);
            set_fat12(&mut first, 32, 0xfff);
            set_fat12(&mut first, 48, 0xfff);
            set_fat12(&mut first, 341, 342);
            set_fat12(&mut first, 342, 0xfff);
            set_fat12(&mut first, 494, 0xfff);
            set_fat12(&mut second, 0, 0xff8);
            set_fat12(&mut second, 1, 0xfff);
            set_fat12(&mut second, 2, 0xff7);
        }
        Kind::Fat16 => {
            set_fat16(&mut first, 0, 0xfff8);
            set_fat16(&mut first, 1, 0xffff);
            set_fat16(&mut first, 2, 3);
            set_fat16(&mut first, 3, 4);
            set_fat16(&mut first, 4, 0xffff);
            set_fat16(&mut first, 5, 0);
            set_fat16(&mut first, 6, 0xfff0);
            set_fat16(&mut first, 7, 0xfff7);
            set_fat16(&mut first, 8, 8);
            set_fat16(&mut first, 9, 10);
            set_fat16(&mut first, 10, 9);
            set_fat16(&mut first, 12, 5000);
            set_fat16(&mut first, 14, 15);
            set_fat16(&mut first, 15, 0);
            set_fat16(&mut first, 16, 17);
            set_fat16(&mut first, 17, 0xfff2);
            set_fat16(&mut first, 18, 19);
            set_fat16(&mut first, 19, 0xfff7);
            set_fat16(&mut first, 20, 0xffff);
            set_fat16(&mut first, 30, 31);
            set_fat16(&mut first, 31, 32);
            set_fat16(&mut first, 32, 0xffff);
            set_fat16(&mut first, 48, 0xffff);
            set_fat16(&mut first, 4097, 0xffff);
            set_fat16(&mut second, 0, 0xfff8);
            set_fat16(&mut second, 1, 0xffff);
            set_fat16(&mut second, 2, 0xfff7);
        }
        Kind::Fat32 => {
            set_fat32(&mut first, 0, 0x0fff_fff8);
            set_fat32(&mut first, 1, 0x0fff_ffff);
            set_fat32(&mut first, 2, 0x0fff_fff7);
            set_fat32(&mut second, 0, 0x0fff_fff8);
            set_fat32(&mut second, 1, 0x0fff_ffff);
            set_fat32(&mut second, 2, 3);
            set_fat32(&mut second, 3, 4);
            set_fat32(&mut second, 4, 0x0fff_ffff);
            set_fat32(&mut second, 5, 0);
            set_fat32(&mut second, 6, 0x0fff_fff0);
            set_fat32(&mut second, 7, 0x0fff_fff7);
            set_fat32(&mut second, 12, 70_000);
            set_fat32(&mut second, 13, 0xa000_0002);
            set_fat32(&mut second, 14, 15);
            set_fat32(&mut second, 15, 0);
            set_fat32(&mut second, 16, 17);
            set_fat32(&mut second, 17, 0x0fff_fff2);
            set_fat32(&mut second, 18, 19);
            set_fat32(&mut second, 19, 0x0fff_fff7);
            set_fat32(&mut second, 20, 0x0fff_ffff);
            set_fat32(&mut second, 30, 31);
            set_fat32(&mut second, 31, 32);
            set_fat32(&mut second, 32, 0x0fff_ffff);
            set_fat32(&mut second, 48, 0x0fff_ffff);
            set_fat32(&mut second, 65_526, 0x0fff_ffff);
        }
    }

    let first_start = volume_start + spec.fat_start as usize * SECTOR;
    let second_start = first_start + table_bytes;
    data[first_start..first_start + table_bytes].copy_from_slice(&first);
    data[second_start..second_start + table_bytes].copy_from_slice(&second);

    write_directory_fixture(kind, &mut data, volume_start);

    Arc::new(data)
}

fn set_fat12(table: &mut [u8], index: u32, value: u32) {
    let offset = (index + index / 2) as usize;

    if index & 1 == 0 {
        table[offset] = value as u8;
        table[offset + 1] = (table[offset + 1] & 0xf0) | ((value >> 8) as u8 & 0x0f);
    } else {
        table[offset] = (table[offset] & 0x0f) | ((value as u8 & 0x0f) << 4);
        table[offset + 1] = (value >> 4) as u8;
    }
}

fn set_fat16(table: &mut [u8], index: u32, value: u16) {
    let offset = index as usize * 2;
    put_u16(table, offset, value);
}

fn set_fat32(table: &mut [u8], index: u32, value: u32) {
    let offset = index as usize * 4;
    put_u32(table, offset, value);
}

fn image(kind: Kind) -> Arc<Vec<u8>> {
    static FAT12: OnceLock<Arc<Vec<u8>>> = OnceLock::new();
    static FAT16: OnceLock<Arc<Vec<u8>>> = OnceLock::new();
    static FAT32: OnceLock<Arc<Vec<u8>>> = OnceLock::new();

    match kind {
        Kind::Fat12 => Arc::clone(FAT12.get_or_init(|| build_image(kind))),
        Kind::Fat16 => Arc::clone(FAT16.get_or_init(|| build_image(kind))),
        Kind::Fat32 => Arc::clone(FAT32.get_or_init(|| build_image(kind))),
    }
}

fn fixture_from(
    kind: Kind,
    data: Arc<Vec<u8>>,
    fail_at: Option<u64>,
) -> (PartitionView<Disk>, FatVolume, Rc<RefCell<Vec<u64>>>) {
    let spec = spec(kind);
    let total_blocks = PARTITION_FIRST + u64::from(spec.total_sectors) + 34;
    let (disk, reads) = Disk::new(data, total_blocks, fail_at);
    let mut reader = BlockReader::new(disk);
    let mut partitions = PartitionList::new();
    let info = gpt::parse(&mut reader, &mut partitions).expect("test GPT");
    assert_eq!(info.partition_count, 1);
    let entry = *partitions.get(0).expect("partition");
    let disk = reader.into_inner();
    let mut view = PartitionView::new(disk, &entry).expect("partition view");
    let volume = nova_storage::fat::validate(&mut view).expect("FAT volume");
    (view, volume, reads)
}

fn fixture(
    kind: Kind,
    fail_at: Option<u64>,
) -> (PartitionView<Disk>, FatVolume, Rc<RefCell<Vec<u64>>>) {
    fixture_from(kind, image(kind), fail_at)
}

fn open(kind: Kind) -> (PartitionView<Disk>, FatVolume, Rc<RefCell<Vec<u64>>>) {
    fixture(kind, None)
}

fn table_for(view: &mut PartitionView<Disk>, volume: FatVolume) -> FatTable<'_, Disk> {
    FatTable::new(view, volume).expect("FAT table")
}

/// Builds a FAT12 image whose fixed root contains exactly the given slots.
fn root_fixture(slots: &[[u8; 32]]) -> (PartitionView<Disk>, FatVolume, Rc<RefCell<Vec<u64>>>) {
    let mut data = (*image(Kind::Fat12)).clone();
    let (first_root, _) = layout(Kind::Fat12);
    let start = PARTITION_FIRST as usize * SECTOR + first_root as usize * SECTOR;
    let root_bytes = 14 * SECTOR;

    data[start..start + root_bytes].fill(0xe5);

    for (slot, entry) in slots.iter().enumerate() {
        let offset = start + slot * 32;
        assert!(offset + 32 <= start + root_bytes);
        data[offset..offset + 32].copy_from_slice(entry);
    }

    fixture_from(Kind::Fat12, Arc::new(data), None)
}

/// Builds a FAT12 image whose cluster-48 directory contains the given slots.
fn dir_fixture(
    cluster: u32,
    slots: &[[u8; 32]],
) -> (PartitionView<Disk>, FatVolume, Rc<RefCell<Vec<u64>>>) {
    let mut data = (*image(Kind::Fat12)).clone();
    let start =
        PARTITION_FIRST as usize * SECTOR + cluster_sector(Kind::Fat12, cluster) as usize * SECTOR;
    data[start..start + SECTOR].fill(0xe5);

    for (slot, entry) in slots.iter().enumerate() {
        assert!(slot < SECTOR / 32);
        data[start + slot * 32..start + slot * 32 + 32].copy_from_slice(entry);
    }

    fixture_from(Kind::Fat12, Arc::new(data), None)
}

fn root_error(slots: &[[u8; 32]]) -> DirectoryError<TestError> {
    let (mut view, volume, _reads) = root_fixture(slots);
    let mut table = table_for(&mut view, volume);
    table
        .enumerate_root_directory(|_| {})
        .expect_err("malformed long name")
}

fn root_long_names(slots: &[[u8; 32]]) -> Vec<(Vec<u8>, Option<Vec<u16>>)> {
    let (mut view, volume, _reads) = root_fixture(slots);
    let mut table = table_for(&mut view, volume);
    let mut entries = Vec::new();
    table
        .enumerate_root_directory_with_long_names(|slot| {
            let mut name = slot.entry().name().base().to_vec();
            name.push(b'.');
            name.extend_from_slice(slot.entry().name().extension());
            entries.push((name, slot.long_name().map(|long| long.units().to_vec())));
        })
        .expect("valid long-name directory");

    entries
}

#[test]
fn fat12_reads_even_and_odd_entries() {
    let (mut view, volume, _reads) = open(Kind::Fat12);
    let mut table = table_for(&mut view, volume);
    let even = table
        .read_entry(table.cluster(2).unwrap())
        .expect("even entry");
    let odd = table
        .read_entry(table.cluster(3).unwrap())
        .expect("odd entry");

    assert_eq!(even.raw_value(), 3);
    assert_eq!(even.next_cluster().unwrap().number(), 3);
    assert_eq!(odd.raw_value(), 4);
    assert_eq!(odd.next_cluster().unwrap().number(), 4);
}

#[test]
fn fat12_reads_adjacent_packed_entries() {
    let (mut view, volume, _reads) = open(Kind::Fat12);
    let mut table = table_for(&mut view, volume);

    assert_eq!(
        table
            .read_entry(table.cluster(2).unwrap())
            .unwrap()
            .raw_value(),
        3
    );
    assert_eq!(
        table
            .read_entry(table.cluster(3).unwrap())
            .unwrap()
            .raw_value(),
        4
    );
    assert_eq!(
        table.read_entry(table.cluster(4).unwrap()).unwrap().kind(),
        FatEntryKind::EndOfChain
    );
}

#[test]
fn fat12_reads_first_and_last_data_clusters() {
    let (mut view, volume, _reads) = open(Kind::Fat12);
    let mut table = table_for(&mut view, volume);

    assert_eq!(table.cluster(2).unwrap().number(), 2);
    assert_eq!(table.cluster(494).unwrap().number(), 494);
    assert!(table.cluster(494).unwrap().is_last());
    assert_eq!(
        table
            .read_entry(table.cluster(494).unwrap())
            .unwrap()
            .kind(),
        FatEntryKind::EndOfChain
    );
}

#[test]
fn fat12_entry_crosses_a_sector_boundary() {
    let (mut view, volume, reads) = open(Kind::Fat12);
    reads.borrow_mut().clear();
    let mut table = table_for(&mut view, volume);
    let entry = table
        .read_entry(table.cluster(341).unwrap())
        .expect("crossing entry");

    assert_eq!(entry.raw_value(), 342);
    assert_eq!(entry.next_cluster().unwrap().number(), 342);
    assert_eq!(&*reads.borrow(), &[35, 36]);
}

#[test]
fn fat12_classifies_markers_and_invalid_next() {
    let (mut view, volume, _reads) = open(Kind::Fat12);
    let mut table = table_for(&mut view, volume);

    let free = table.read_entry(table.cluster(5).unwrap()).unwrap();
    let reserved = table.read_entry(table.cluster(6).unwrap()).unwrap();
    let bad = table.read_entry(table.cluster(7).unwrap()).unwrap();
    let invalid = table.read_entry(table.cluster(12).unwrap()).unwrap();

    assert_eq!(free.kind(), FatEntryKind::Free);
    assert_eq!(reserved.kind(), FatEntryKind::Reserved);
    assert_eq!(bad.kind(), FatEntryKind::Bad);
    assert_eq!(invalid.kind(), FatEntryKind::InvalidNextCluster);
    assert_eq!(invalid.value(), 500);
}

#[test]
fn fat16_reads_and_classifies_entries() {
    let (mut view, volume, _reads) = open(Kind::Fat16);
    let mut table = table_for(&mut view, volume);

    assert_eq!(
        table
            .read_entry(table.cluster(2).unwrap())
            .unwrap()
            .next_cluster()
            .unwrap()
            .number(),
        3
    );
    assert_eq!(
        table.read_entry(table.cluster(5).unwrap()).unwrap().kind(),
        FatEntryKind::Free
    );
    assert_eq!(
        table.read_entry(table.cluster(6).unwrap()).unwrap().kind(),
        FatEntryKind::Reserved
    );
    assert_eq!(
        table.read_entry(table.cluster(7).unwrap()).unwrap().kind(),
        FatEntryKind::Bad
    );
    assert_eq!(
        table.read_entry(table.cluster(4).unwrap()).unwrap().kind(),
        FatEntryKind::EndOfChain
    );
    assert_eq!(
        table
            .read_entry(table.cluster(4097).unwrap())
            .unwrap()
            .kind(),
        FatEntryKind::EndOfChain
    );
    assert_eq!(
        table.read_entry(table.cluster(12).unwrap()).unwrap().kind(),
        FatEntryKind::InvalidNextCluster
    );
}

#[test]
fn fat32_decodes_only_the_lower_28_bits() {
    let (mut view, volume, _reads) = open(Kind::Fat32);
    let mut table = table_for(&mut view, volume);
    let entry = table.read_entry(table.cluster(13).unwrap()).unwrap();

    assert_eq!(entry.raw_value(), 0xa000_0002);
    assert_eq!(entry.value(), 2);
    assert_eq!(entry.next_cluster().unwrap().number(), 2);
}

#[test]
fn fat32_selects_the_active_fat_copy_when_mirroring_is_disabled() {
    let (mut view, volume, reads) = open(Kind::Fat32);
    reads.borrow_mut().clear();
    let mut table = table_for(&mut view, volume);

    assert_eq!(table.selected_fat(), 1);
    assert_eq!(table.fat_start_sector(), 544);
    assert_eq!(
        table
            .read_entry(table.cluster(2).unwrap())
            .unwrap()
            .next_cluster()
            .unwrap()
            .number(),
        3
    );
    assert_eq!(&*reads.borrow(), &[34 + 544]);
}

#[test]
fn fat32_classifies_markers_and_boundaries() {
    let (mut view, volume, _reads) = open(Kind::Fat32);
    let mut table = table_for(&mut view, volume);

    assert_eq!(
        table.read_entry(table.cluster(5).unwrap()).unwrap().kind(),
        FatEntryKind::Free
    );
    assert_eq!(
        table.read_entry(table.cluster(6).unwrap()).unwrap().kind(),
        FatEntryKind::Reserved
    );
    assert_eq!(
        table.read_entry(table.cluster(7).unwrap()).unwrap().kind(),
        FatEntryKind::Bad
    );
    assert_eq!(
        table.read_entry(table.cluster(12).unwrap()).unwrap().kind(),
        FatEntryKind::InvalidNextCluster
    );
    assert_eq!(
        table
            .read_entry(table.cluster(65_526).unwrap())
            .unwrap()
            .kind(),
        FatEntryKind::EndOfChain
    );
}

#[test]
fn mirrored_fat12_and_fat16_use_the_first_copy() {
    for kind in [Kind::Fat12, Kind::Fat16] {
        let (mut view, volume, _reads) = open(kind);
        let mut table = table_for(&mut view, volume);

        assert_eq!(table.selected_fat(), 0);
        assert_eq!(
            table
                .read_entry(table.cluster(2).unwrap())
                .unwrap()
                .next_cluster()
                .unwrap()
                .number(),
            3
        );
    }
}

#[test]
fn validates_a_fat32_chain() {
    let (mut view, volume, _reads) = open(Kind::Fat32);
    let mut table = table_for(&mut view, volume);
    let chain = table
        .validate_chain(table.cluster(2).unwrap())
        .expect("FAT32 chain");

    assert_eq!(chain.length(), 3);
    assert_eq!(chain.last().number(), 4);
}

#[test]
fn validates_a_short_chain() {
    let (mut view, volume, _reads) = open(Kind::Fat12);
    let mut table = table_for(&mut view, volume);
    let chain = table
        .validate_chain(table.cluster(2).unwrap())
        .expect("valid chain");

    assert_eq!(chain.start().number(), 2);
    assert_eq!(chain.last().number(), 4);
    assert_eq!(chain.length(), 3);
}

#[test]
fn validates_a_single_cluster_chain() {
    let (mut view, volume, _reads) = open(Kind::Fat12);
    let mut table = table_for(&mut view, volume);
    let chain = table
        .validate_chain(table.cluster(4).unwrap())
        .expect("single cluster");

    assert_eq!(chain.length(), 1);
    assert_eq!(chain.last().number(), 4);
}

#[test]
fn validates_a_chain_ending_at_the_final_cluster() {
    let (mut view, volume, _reads) = open(Kind::Fat16);
    let mut table = table_for(&mut view, volume);
    let chain = table
        .validate_chain(table.cluster(4097).unwrap())
        .expect("last cluster");

    assert_eq!(chain.length(), 1);
    assert_eq!(chain.last().number(), 4097);
}

#[test]
fn rejects_free_reserved_and_bad_mid_chain() {
    for (start, expected) in [(14u32, "free"), (16u32, "reserved"), (18u32, "bad")] {
        let (mut view, volume, _reads) = open(Kind::Fat12);
        let mut table = table_for(&mut view, volume);
        let error = table
            .validate_chain(table.cluster(start).unwrap())
            .unwrap_err();

        match (expected, error) {
            ("free", ChainError::FreeCluster { cluster }) => assert_eq!(cluster, 15),
            ("reserved", ChainError::ReservedCluster { cluster, .. }) => assert_eq!(cluster, 17),
            ("bad", ChainError::BadCluster { cluster, .. }) => assert_eq!(cluster, 19),
            _ => panic!("unexpected chain error"),
        }
    }
}

#[test]
fn rejects_self_reference_and_multi_cluster_cycle_at_the_bound() {
    for start in [8u32, 9u32] {
        let (mut view, volume, _reads) = open(Kind::Fat12);
        let mut table = table_for(&mut view, volume);
        let error = table
            .validate_chain(table.cluster(start).unwrap())
            .unwrap_err();

        assert!(matches!(
            error,
            ChainError::TraversalLimit { max_clusters: 493 }
        ));
    }
}

#[test]
fn rejects_invalid_next_cluster() {
    let (mut view, volume, _reads) = open(Kind::Fat12);
    let mut table = table_for(&mut view, volume);
    let error = table
        .validate_chain(table.cluster(12).unwrap())
        .unwrap_err();

    assert!(matches!(
        error,
        ChainError::InvalidNextCluster {
            cluster: 12,
            value: 500
        }
    ));
}

#[test]
fn reports_a_transport_failure_in_the_middle_of_a_chain() {
    let (mut view, volume, reads) = fixture(Kind::Fat12, Some(36));
    reads.borrow_mut().clear();
    let mut table = table_for(&mut view, volume);
    let error = table
        .validate_chain(table.cluster(341).unwrap())
        .unwrap_err();

    match error {
        ChainError::Entry(FatEntryError::Read {
            index,
            sector,
            error,
            ..
        }) => {
            assert_eq!(index, 341);
            assert_eq!(sector, 2);
            assert!(matches!(
                error,
                ReadError::Device {
                    error: PartitionReadError::Device {
                        error: TestError::Transport,
                        ..
                    },
                    ..
                }
            ));
        }
        other => panic!("unexpected error: {:?}", other),
    }
    assert_eq!(&*reads.borrow(), &[35, 36]);
}

#[test]
fn rejects_clusters_below_and_above_the_data_region() {
    let (mut view, volume, _reads) = open(Kind::Fat12);
    let table = table_for(&mut view, volume);

    assert_eq!(
        table.cluster(1),
        Err(ClusterError::BelowDataRegion { number: 1 })
    );
    assert_eq!(
        table.cluster(495),
        Err(ClusterError::AboveDataRegion {
            number: 495,
            last: 494
        })
    );
}

#[test]
fn rejects_an_entry_outside_the_fat_region_without_reading() {
    let (mut view, volume, reads) = open(Kind::Fat12);
    reads.borrow_mut().clear();
    let mut table = table_for(&mut view, volume);
    let error = table.read_entry_index(682).unwrap_err();

    assert!(matches!(
        error,
        FatEntryError::EntryOutsideFat { index: 682, .. }
    ));
    assert!(reads.borrow().is_empty());
}

#[test]
fn rejects_a_cluster_from_another_volume() {
    let (mut view_a, volume_a, _) = open(Kind::Fat12);
    let (mut view_b, volume_b, _) = open(Kind::Fat16);
    let table_a = table_for(&mut view_a, volume_a);
    let mut table_b = table_for(&mut view_b, volume_b);
    let cluster = table_a.cluster(2).unwrap();
    let error = table_b.read_entry(cluster).unwrap_err();

    assert_eq!(
        error,
        FatEntryError::WrongVolume {
            expected_last: 4097,
            cluster_last: 494
        }
    );
}

#[test]
fn fat12_reads_the_reserved_table_entries_internally() {
    let (mut view, volume, _reads) = open(Kind::Fat12);
    let mut table = table_for(&mut view, volume);

    assert_eq!(table.read_entry_index(0).unwrap().raw_value(), 0xff8);
    assert_eq!(table.read_entry_index(1).unwrap().raw_value(), 0xfff);
}

#[test]
fn long_name_checksum_matches_the_fat_algorithm() {
    assert_eq!(long_name_checksum(b"HELLO   TXT"), 0xf1);

    let names: [&[u8; 11]; 4] = [
        b"HELLO   TXT",
        b"DATA    BIN",
        b"SUBDIR     ",
        b"\x05CAPED  BIN",
    ];

    for name in names {
        let mut expected = 0u8;

        for byte in name {
            expected = ((expected & 1) << 7)
                .wrapping_add(expected >> 1)
                .wrapping_add(*byte);
        }

        assert_eq!(long_name_checksum(name), expected);
    }
}

#[test]
fn enumerates_the_fixed_root_and_skips_special_slots() {
    for kind in [Kind::Fat12, Kind::Fat16] {
        let (mut view, volume, reads) = open(kind);
        reads.borrow_mut().clear();
        let mut table = table_for(&mut view, volume);
        let mut entries = Vec::new();
        let summary = table
            .enumerate_root_directory(|entry| entries.push(*entry))
            .expect("fixed root");

        assert_eq!(summary.entries(), 6);
        assert_eq!(summary.skipped(), 10);
        assert_eq!(summary.long_names(), 2);
        assert_eq!(summary.clusters(), 0);
        assert!(summary.terminator_found());
        assert_eq!(entries.len(), 6);
        assert_eq!(entries[0].name().base(), b"HELLO");
        assert_eq!(entries[0].name().extension(), b"TXT");
        assert_eq!(entries[0].first_cluster(), None);
        assert_eq!(entries[0].file_size(), 0);
        assert_eq!(entries[1].name().base(), b"DATA");
        assert_eq!(entries[1].first_cluster_number(), 20);
        assert_eq!(entries[1].file_size(), 5);
        assert!(entries[2].is_directory());
        assert_eq!(entries[2].first_cluster_number(), 30);
        assert!(entries[3].is_directory());
        assert_eq!(entries[3].first_cluster_number(), 48);
        assert!(entries[4].is_read_only());
        assert!(entries[4].is_hidden());
        assert!(entries[4].is_system());
        assert!(entries[4].is_archive());
        assert_eq!(entries[5].name().raw()[0], 0xe5);
        assert_eq!(
            entries[5].name().base(),
            &[0xe5, b'S', b'C', b'A', b'P', b'E', b'D']
        );

        let first_root = layout(kind).0;
        assert_eq!(
            &*reads.borrow(),
            &[
                PARTITION_FIRST + first_root,
                PARTITION_FIRST + first_root + 1
            ]
        );
    }
}

#[test]
fn enumerates_valid_long_names_in_the_fixed_roots() {
    for kind in [Kind::Fat12, Kind::Fat16] {
        let (mut view, volume, _reads) = open(kind);
        let mut table = table_for(&mut view, volume);
        let mut entries = Vec::new();
        let summary = table
            .enumerate_root_directory_with_long_names(|slot| {
                entries.push((
                    slot.entry().name().base().to_vec(),
                    slot.long_name().map(|long| long.units().to_vec()),
                ));
            })
            .expect("fixed root with long names");

        assert_eq!(summary.long_names(), 2);
        assert_eq!(entries.len(), 6);
        assert_eq!(entries[0].0, b"HELLO");
        assert_eq!(
            entries[0].1.as_deref(),
            Some(&utf16_units("Cross Sector Name.txt")[..])
        );
        assert_eq!(entries[1].0, b"DATA");
        assert_eq!(
            entries[1].1.as_deref(),
            Some(&utf16_units("Café Menu.txt")[..])
        );
        assert_eq!(entries[2].1, None);
        assert_eq!(entries[5].1, None);
    }
}

#[test]
fn enumerates_the_fat32_root_across_its_chain() {
    let (mut view, volume, _reads) = open(Kind::Fat32);
    let mut table = table_for(&mut view, volume);
    let mut entries = Vec::new();
    let summary = table
        .enumerate_root_directory(|entry| entries.push(*entry))
        .expect("FAT32 root");

    assert_eq!(summary.entries(), 6);
    assert_eq!(summary.skipped(), 42);
    assert_eq!(summary.long_names(), 2);
    assert_eq!(summary.clusters(), 3);
    assert!(!summary.terminator_found());
    assert_eq!(entries.len(), 6);
    assert_eq!(entries[0].name().base(), b"HELLO");
    assert_eq!(entries[5].name().raw()[0], 0xe5);
}

#[test]
fn enumerates_a_multi_cluster_subdirectory() {
    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let (mut view, volume, _reads) = open(kind);
        let mut table = table_for(&mut view, volume);
        let cluster = table.cluster(30).expect("subdirectory start");
        let mut entries = Vec::new();
        let summary = table
            .enumerate_cluster_directory(cluster, |entry| entries.push(*entry))
            .expect("subdirectory");

        assert_eq!(summary.entries(), 4);
        assert_eq!(summary.skipped(), 29);
        assert_eq!(summary.long_names(), 1);
        assert_eq!(summary.clusters(), 3);
        assert!(summary.terminator_found());
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].name().base(), b".");
        assert_eq!(entries[0].first_cluster_number(), 30);
        assert_eq!(entries[1].name().base(), b"..");
        assert_eq!(entries[1].first_cluster(), None);
        assert_eq!(entries[2].name().base(), b"FILE");
        assert_eq!(entries[2].first_cluster_number(), 20);
        assert_eq!(entries[3].name().base(), b"LAST");
    }
}

#[test]
fn enumerates_long_names_in_subdirectories() {
    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let (mut view, volume, _reads) = open(kind);
        let mut table = table_for(&mut view, volume);
        let cluster = table.cluster(30).expect("subdirectory start");
        let mut names = Vec::new();
        let summary = table
            .enumerate_cluster_directory_with_long_names(cluster, |slot| {
                names.push((
                    slot.entry().name().base().to_vec(),
                    slot.long_name().map(|long| long.units().to_vec()),
                ));
            })
            .expect("subdirectory with long names");

        assert_eq!(summary.long_names(), 1);
        assert_eq!(names[2].0, b"FILE");
        assert_eq!(
            names[2].1.as_deref(),
            Some(&utf16_units("Rocket 🚀 Launch.bin")[..])
        );
        assert_eq!(names[0].1, None);
        assert_eq!(names[1].1, None);
        assert_eq!(names[3].1, None);
    }
}

#[test]
fn reconstructs_a_long_name_across_a_sector_boundary() {
    let mut slots: Vec<[u8; 32]> = (0..15).map(|_| deleted_slot()).collect();
    slots.extend(lfn_slots(b"HELLO   TXT", "Boundary Name.txt"));
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    let (mut view, volume, reads) = root_fixture(&slots);
    reads.borrow_mut().clear();
    let mut table = table_for(&mut view, volume);
    let mut names = Vec::new();
    let summary = table
        .enumerate_root_directory_with_long_names(|slot| {
            names.push((
                slot.entry().name().base().to_vec(),
                slot.long_name().map(|long| long.units().to_vec()),
            ));
        })
        .expect("cross-sector long name");

    assert_eq!(summary.entries(), 1);
    assert_eq!(summary.long_names(), 1);
    assert_eq!(names[0].0, b"HELLO");
    assert_eq!(
        names[0].1.as_deref(),
        Some(&utf16_units("Boundary Name.txt")[..])
    );
    assert_eq!(reads.borrow().len(), 14);
}

#[test]
fn reconstructs_a_maximum_length_name() {
    let units = vec![0x0041u16; MAX_LONG_NAME_UNITS];
    let mut slots = lfn_slots_raw(b"HELLO   TXT", &units);
    assert_eq!(slots.len(), 20);
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    let entries = root_long_names(&slots);

    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1.as_deref(), Some(&units[..]));
}

#[test]
fn reconstructs_a_name_with_a_surrogate_pair() {
    let units = utf16_units("Rocket 🚀 Launch.bin");
    let mut slots = lfn_slots_raw(b"HELLO   TXT", &units);
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    let entries = root_long_names(&slots);

    assert_eq!(entries[0].1.as_deref(), Some(&units[..]));
    assert!(
        units.windows(2).any(
            |pair| (0xd800..=0xdbff).contains(&pair[0]) && (0xdc00..=0xdfff).contains(&pair[1])
        )
    );
}

#[test]
fn rejects_a_missing_last_entry_flag() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    slots[0][0] = 1;
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 0,
            error: LongNameError::MissingLastEntry { ordinal: 1 },
        }
    );
}

#[test]
fn rejects_a_duplicate_last_entry_flag() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Boundary Name.txt");
    slots[1][0] |= 0x40;
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::DuplicateLastEntry { ordinal: 1 },
        }
    );
}

#[test]
fn rejects_an_incomplete_starting_ordinal() {
    let slots = vec![
        lfn_slots(b"HELLO   TXT", "Boundary Name.txt")[0],
        make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0),
    ];

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::IncompleteSequence { missing: 1 },
        }
    );
}

#[test]
fn rejects_a_missing_ordinal() {
    let full = lfn_slots(b"HELLO   TXT", "A Long Enough Name For Three.txt");
    let slots = vec![
        full[0],
        full[2],
        make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0),
    ];

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::OutOfOrderOrdinal {
                expected: 2,
                found: 1,
            },
        }
    );
}

#[test]
fn rejects_a_repeated_ordinal() {
    let mut slots = lfn_slots(b"HELLO   TXT", "A Long Enough Name.txt");
    slots[1][0] = 2;
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::OutOfOrderOrdinal {
                expected: 1,
                found: 2,
            },
        }
    );
}

#[test]
fn rejects_an_increasing_ordinal() {
    let mut slots = lfn_slots(b"HELLO   TXT", "A Long Enough Name.txt");
    slots[1][0] = 3;
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::OutOfOrderOrdinal {
                expected: 1,
                found: 3,
            },
        }
    );
}

#[test]
fn rejects_an_ordinal_above_the_supported_maximum() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    slots[0][0] = 0x40 | 21;
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 0,
            error: LongNameError::InvalidOrdinal { ordinal: 21 },
        }
    );
}

#[test]
fn rejects_a_zero_ordinal() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    slots[0][0] = 0x40;
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 0,
            error: LongNameError::InvalidOrdinal { ordinal: 0 },
        }
    );
}

#[test]
fn rejects_an_extra_long_name_entry() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    let mut extra = slots[0];
    extra[0] = 1;
    slots.push(extra);
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::ExcessEntry { ordinal: 1 },
        }
    );
}

#[test]
fn rejects_an_unrelated_short_entry_checksum() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    slots.push(make_entry(b"OTHER   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::ChecksumMismatch {
                expected: long_name_checksum(b"OTHER   TXT"),
                found: long_name_checksum(b"HELLO   TXT"),
            },
        }
    );
}

#[test]
fn rejects_a_checksum_change_inside_a_sequence() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Boundary Name.txt");
    slots[1][13] = slots[1][13].wrapping_add(1);
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::ChecksumMismatch {
                expected: long_name_checksum(b"HELLO   TXT"),
                found: long_name_checksum(b"HELLO   TXT").wrapping_add(1),
            },
        }
    );
}

#[test]
fn rejects_an_invalid_long_name_attribute() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    slots[0][11] = 0x4f;
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 0,
            error: LongNameError::InvalidAttributes { attributes: 0x4f },
        }
    );
}

#[test]
fn rejects_a_non_zero_long_name_type() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    slots[0][12] = 7;
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 0,
            error: LongNameError::NonZeroType { value: 7 },
        }
    );
}

#[test]
fn rejects_a_non_zero_long_name_cluster() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    slots[0][26..28].copy_from_slice(&9u16.to_le_bytes());
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 0,
            error: LongNameError::NonZeroFirstCluster { value: 9 },
        }
    );
}

#[test]
fn rejects_a_malformed_utf16_surrogate() {
    let mut slots = lfn_slots_raw(b"HELLO   TXT", &[0xd800]);
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::InvalidUtf16 { index: 0 },
        }
    );
}

#[test]
fn rejects_a_lone_low_surrogate() {
    let mut slots = lfn_slots_raw(b"HELLO   TXT", &[0x0041, 0xdc00]);
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::InvalidUtf16 { index: 1 },
        }
    );
}

#[test]
fn rejects_padding_without_a_terminator() {
    let mut slots = lfn_slots_raw(b"HELLO   TXT", &[0x0041, 0x0042, 0xffff]);
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::MissingTerminator { index: 2 },
        }
    );
}

#[test]
fn rejects_a_character_after_the_terminator() {
    let mut slots = lfn_slots_raw(b"HELLO   TXT", &[0x0041, 0x0042, 0x0043, 0x0000, 0x0044]);
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::InvalidPadding { index: 4 },
        }
    );
}

#[test]
fn rejects_an_empty_long_name() {
    let mut units = [0xffffu16; 13];
    units[0] = 0x0000;
    let mut slots = vec![single_lfn_slot(b"HELLO   TXT", &units)];
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::EmptyName,
        }
    );
}

#[test]
fn rejects_a_long_name_above_the_fat_limit() {
    let units = vec![0x0042u16; 260];
    let mut slots = lfn_slots_raw(b"HELLO   TXT", &units);
    assert_eq!(slots.len(), 20);
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 20,
            error: LongNameError::NameTooLong { units: 260 },
        }
    );
}

#[test]
fn rejects_a_sequence_interrupted_by_a_deleted_slot() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Boundary Name.txt");
    slots.insert(1, deleted_slot());
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::InterruptedByDeleted,
        }
    );
}

#[test]
fn rejects_a_sequence_interrupted_by_a_volume_label() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Boundary Name.txt");
    slots.insert(1, make_entry(b"NOVA       ", ATTR_VOLUME_ID, 0, 0));
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::InterruptedByVolumeLabel,
        }
    );
}

#[test]
fn rejects_a_sequence_followed_by_a_malformed_entry() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    slots.push(make_entry(b"BADATTR TXT", 0xc0, 0, 0));

    assert_eq!(
        root_error(&slots),
        DirectoryError::Entry {
            entry: 1,
            error: DirectoryEntryError::InvalidAttributes { attributes: 0xc0 },
        }
    );
}

#[test]
fn rejects_a_sequence_followed_by_the_end_marker() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    slots.push([0u8; 32]);

    assert_eq!(
        root_error(&slots),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::MissingShortEntry,
        }
    );
}

#[test]
fn rejects_a_sequence_at_the_end_of_a_chain() {
    let units = vec![0x0041u16; 200];
    let slots = lfn_slots_raw(b"HELLO   TXT", &units);
    assert_eq!(slots.len(), 16);
    let (mut view, volume, _reads) = dir_fixture(48, &slots);
    let mut table = table_for(&mut view, volume);
    let cluster = table.cluster(48).expect("cluster");
    let error = table
        .enumerate_cluster_directory(cluster, |_| {})
        .expect_err("orphaned sequence");

    assert_eq!(
        error,
        DirectoryError::LongName {
            start: 0,
            entry: 16,
            error: LongNameError::MissingShortEntry,
        }
    );
}

#[test]
fn rejects_a_directory_without_a_cluster() {
    let slots = vec![make_entry(b"NOANCHOR   ", ATTR_DIRECTORY, 0, 0)];

    assert_eq!(
        root_error(&slots),
        DirectoryError::Entry {
            entry: 0,
            error: DirectoryEntryError::DirectoryWithoutCluster,
        }
    );
}

#[test]
fn rejects_a_reserved_attribute_volume_label_slot() {
    let slots = vec![make_entry(b"BADVOL     ", ATTR_VOLUME_ID | 0x40, 0, 0)];

    assert_eq!(
        root_error(&slots),
        DirectoryError::Entry {
            entry: 0,
            error: DirectoryEntryError::InvalidAttributes { attributes: 0x48 },
        }
    );
}

#[test]
fn rejects_a_dot_entry_with_cluster_zero() {
    let slots = vec![make_entry(b".          ", ATTR_DIRECTORY, 0, 0)];

    assert_eq!(
        root_error(&slots),
        DirectoryError::Entry {
            entry: 0,
            error: DirectoryEntryError::DirectoryWithoutCluster,
        }
    );
}

#[test]
fn accepts_a_dot_dot_entry_with_cluster_zero() {
    let slots = vec![make_entry(b"..         ", ATTR_DIRECTORY, 0, 0)];
    let entries = root_entries(&slots);

    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name().base(), b"..");
    assert_eq!(entries[0].first_cluster(), None);
}

#[test]
fn the_short_name_api_rejects_malformed_long_names() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    slots.push(make_entry(b"OTHER   TXT", ATTR_ARCHIVE, 0, 0));
    let (mut view, volume, _reads) = root_fixture(&slots);
    let mut table = table_for(&mut view, volume);

    assert_eq!(
        table
            .enumerate_root_directory(|_| {})
            .expect_err("malformed long name"),
        DirectoryError::LongName {
            start: 0,
            entry: 1,
            error: LongNameError::ChecksumMismatch {
                expected: long_name_checksum(b"OTHER   TXT"),
                found: long_name_checksum(b"HELLO   TXT"),
            },
        }
    );
}

#[test]
fn long_name_views_borrow_the_accumulator() {
    let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
    slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));
    let (mut view, volume, _reads) = root_fixture(&slots);
    let mut table = table_for(&mut view, volume);
    let mut lengths = Vec::new();

    table
        .enumerate_root_directory_with_long_names(|slot| {
            let long = slot.long_name().expect("long name");
            assert_eq!(long.len(), 8);
            assert_eq!(long.units(), &utf16_units("Name.txt")[..]);
            lengths.push(long.len());
        })
        .expect("long name");

    assert_eq!(lengths, vec![8]);
}

#[test]
fn enumerates_a_single_cluster_directory_and_stops_at_the_terminator() {
    let (mut view, volume, _reads) = open(Kind::Fat12);
    let mut table = table_for(&mut view, volume);
    let mut entries = Vec::new();
    let summary = table
        .enumerate_cluster_directory(table.cluster(48).expect("start"), |entry| {
            entries.push(*entry)
        })
        .expect("single cluster directory");

    assert_eq!(summary.entries(), 1);
    assert_eq!(summary.skipped(), 0);
    assert_eq!(summary.long_names(), 0);
    assert_eq!(summary.clusters(), 1);
    assert!(summary.terminator_found());
    assert_eq!(entries[0].name().base(), b"INNER");
}

#[test]
fn rejects_a_directory_cluster_from_another_volume() {
    let (mut view_a, volume_a, _) = open(Kind::Fat12);
    let (mut view_b, volume_b, _) = open(Kind::Fat16);
    let table_a = table_for(&mut view_a, volume_a);
    let mut table_b = table_for(&mut view_b, volume_b);
    let error = table_b
        .enumerate_cluster_directory(table_a.cluster(2).expect("cluster"), |_| {})
        .expect_err("wrong volume");

    assert_eq!(
        error,
        DirectoryError::WrongVolume {
            expected_last: 4097,
            cluster_last: 494
        }
    );
}

#[test]
fn rejects_a_malformed_directory_chain_before_reading_data() {
    for (start, expected_free) in [(5u32, 5u32), (14u32, 15u32)] {
        let (mut view, volume, reads) = open(Kind::Fat12);
        reads.borrow_mut().clear();
        let mut table = table_for(&mut view, volume);
        let error = table
            .enumerate_cluster_directory(table.cluster(start).expect("cluster"), |_| {})
            .expect_err("malformed chain");

        assert_eq!(
            error,
            DirectoryError::Chain(ChainError::FreeCluster {
                cluster: expected_free
            })
        );

        let data_sector = PARTITION_FIRST + cluster_sector(Kind::Fat12, start);
        assert!(!reads.borrow().contains(&data_sector));
    }
}

#[test]
fn rejects_malformed_directory_entries() {
    let root_offset = PARTITION_FIRST as usize * SECTOR + layout(Kind::Fat12).0 as usize * SECTOR;

    let cases: [([u8; 11], u8, u32, u32, DirectoryEntryError); 5] = [
        (
            *b"BADATTR TXT",
            0xc0,
            0,
            0,
            DirectoryEntryError::InvalidAttributes { attributes: 0xc0 },
        ),
        (
            *b"BADCLUS TXT",
            ATTR_ARCHIVE,
            1,
            0,
            DirectoryEntryError::InvalidFirstCluster {
                value: 1,
                last: 494,
            },
        ),
        (
            *b"BADDIR     ",
            ATTR_DIRECTORY,
            30,
            32,
            DirectoryEntryError::NonZeroDirectorySize { size: 32 },
        ),
        (
            *b"BADFILE TXT",
            ATTR_ARCHIVE,
            0,
            5,
            DirectoryEntryError::FileSizeWithoutCluster { size: 5 },
        ),
        (
            *b"NOANCHOR   ",
            ATTR_DIRECTORY,
            0,
            0,
            DirectoryEntryError::DirectoryWithoutCluster,
        ),
    ];

    for (name, attributes, cluster, size, expected) in cases {
        let mut data = (*image(Kind::Fat12)).clone();
        data[root_offset..root_offset + 32]
            .copy_from_slice(&make_entry(&name, attributes, cluster, size));
        let (mut view, volume, _) = fixture_from(Kind::Fat12, Arc::new(data), None);
        let mut table = table_for(&mut view, volume);
        let error = table
            .enumerate_root_directory(|_| {})
            .expect_err("malformed entry");

        assert_eq!(
            error,
            DirectoryError::Entry {
                entry: 0,
                error: expected
            }
        );
    }
}

#[test]
fn reports_directory_error_descriptions() {
    assert_eq!(
        DirectoryEntryError::InvalidAttributes { attributes: 0xc0 }.description(),
        "the directory entry has reserved attribute bits set"
    );
    assert_eq!(
        DirectoryEntryError::InvalidFirstCluster { value: 1, last: 10 }.description(),
        "the directory entry first cluster is outside the data region"
    );
    assert_eq!(
        DirectoryEntryError::DirectoryWithoutCluster.description(),
        "a required directory entry has no first cluster"
    );
    assert_eq!(
        DirectoryError::<TestError>::RootUnavailable {
            variant: FatVariant::Fat12
        }
        .description(),
        "the validated volume has no root directory"
    );
    assert_eq!(
        DirectoryError::<TestError>::ChainLengthMismatch {
            expected: 2,
            visited: 1
        }
        .description(),
        "the directory chain ended before its validated length"
    );
    assert_eq!(
        LongNameError::ChecksumMismatch {
            expected: 1,
            found: 2
        }
        .description(),
        "the long-name checksum does not match the short name"
    );
    assert_eq!(
        DirectoryError::<TestError>::LongName {
            start: 0,
            entry: 3,
            error: LongNameError::MissingShortEntry,
        }
        .description(),
        "a long-name sequence is malformed"
    );
}

#[test]
fn reports_descriptions_for_new_errors() {
    assert_eq!(
        FatTableError::InvalidFatCount { count: 3 }.description(),
        "the FAT copy count is invalid"
    );
    assert_eq!(
        FatEntryError::<TestError>::EntryOutsideFat {
            index: 1,
            offset: 0,
            size: 2,
            fat_bytes: 1
        }
        .description(),
        "the FAT entry is outside the selected FAT copy"
    );
    assert_eq!(
        ChainError::<TestError>::FreeCluster { cluster: 5 }.description(),
        "a free cluster was found in a chain"
    );
    assert_eq!(
        LongNameError::ReservedOrdinalBits { raw: 0x61 }.description(),
        "the long-name ordinal has reserved bits set"
    );
    assert_eq!(
        DirectoryEntryError::EmptyShortName.description(),
        "the short name base is empty"
    );
    assert_eq!(
        DirectoryEntryError::InvalidShortNameCharacter {
            offset: 2,
            byte: b'*'
        }
        .description(),
        "the short name contains a forbidden character"
    );
    assert_eq!(
        DirectoryEntryError::InvalidShortNamePadding { offset: 3 }.description(),
        "the short name has a space that is not trailing padding"
    );
    assert_eq!(
        DirectoryEntryError::DotNameWithoutDirectory.description(),
        "a dot name does not have the directory attribute"
    );
}

#[test]
fn rejects_reserved_lfn_ordinal_bits_in_the_first_slot() {
    for (bits, raw) in [(0x20u8, 0x61u8), (0x80u8, 0xc1u8), (0xa0u8, 0xe1u8)] {
        let mut slots = lfn_slots(b"HELLO   TXT", "Name.txt");
        slots[0][0] = 0x41 | bits;
        slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

        assert_eq!(
            root_error(&slots),
            DirectoryError::LongName {
                start: 0,
                entry: 0,
                error: LongNameError::ReservedOrdinalBits { raw },
            }
        );
    }
}

#[test]
fn rejects_reserved_lfn_ordinal_bits_in_a_later_slot() {
    for (bits, raw) in [(0x20u8, 0x21u8), (0x80u8, 0x81u8), (0xa0u8, 0xa1u8)] {
        let mut slots = lfn_slots(b"HELLO   TXT", "Boundary Name.txt");
        slots[1][0] = 0x01 | bits;
        slots.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

        assert_eq!(
            root_error(&slots),
            DirectoryError::LongName {
                start: 0,
                entry: 1,
                error: LongNameError::ReservedOrdinalBits { raw },
            }
        );
    }
}

#[test]
fn reserved_lfn_ordinal_check_keeps_valid_sequences_working() {
    let slots = lfn_slots(b"HELLO   TXT", "Boundary Name.txt");
    assert_eq!(slots[0][0], 0x42);
    assert_eq!(slots[1][0], 0x01);

    let mut all = slots.clone();
    all.push(make_entry(b"HELLO   TXT", ATTR_ARCHIVE, 0, 0));

    let entries = root_long_names(&all);
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].1.as_deref(),
        Some(&utf16_units("Boundary Name.txt")[..])
    );

    let single = lfn_slots(b"ONE     TXT", "One.txt");
    assert_eq!(single[0][0], 0x41);
    let mut all = single.clone();
    all.push(make_entry(b"ONE     TXT", ATTR_ARCHIVE, 0, 0));

    let entries = root_long_names(&all);
    assert_eq!(entries[0].1.as_deref(), Some(&utf16_units("One.txt")[..]));
}

fn root_entries(slots: &[[u8; 32]]) -> Vec<DirectoryEntry> {
    let (mut view, volume, _reads) = root_fixture(slots);
    let mut table = table_for(&mut view, volume);
    let mut entries = Vec::new();
    table
        .enumerate_root_directory(|entry| entries.push(*entry))
        .expect("valid short names");
    entries
}

#[test]
fn accepts_valid_short_name_padding_symbols_oem_bytes_and_escape() {
    let oem: [u8; 11] = [
        0x82, 0xa0, 0xff, b'A', b'B', b'C', b'D', b' ', 0x81, 0x99, b'X',
    ];
    let escaped: [u8; 11] = [
        0x05, b'X', b' ', b' ', b' ', b' ', b' ', b' ', b'T', b'X', b'T',
    ];
    let slots = vec![
        make_entry(b"README  TXT", ATTR_ARCHIVE, 0, 0),
        make_entry(b"README     ", ATTR_ARCHIVE, 0, 0),
        make_entry(b"ABCDEFGHIJK", ATTR_ARCHIVE, 0, 0),
        make_entry(b"$%'-_@~!TXT", ATTR_ARCHIVE, 0, 0),
        make_entry(b"(){}^#& TXT", ATTR_ARCHIVE, 0, 0),
        make_entry(b"readme  txt", ATTR_ARCHIVE, 0, 0),
        make_entry(&oem, ATTR_ARCHIVE, 0, 0),
        make_entry(&escaped, ATTR_ARCHIVE, 0, 0),
    ];

    let entries = root_entries(&slots);
    assert_eq!(entries.len(), slots.len());
    assert_eq!(entries[0].name().base(), b"README");
    assert_eq!(entries[0].name().extension(), b"TXT");
    assert_eq!(entries[1].name().base(), b"README");
    assert_eq!(entries[1].name().extension(), b"");
    assert_eq!(entries[2].name().base(), b"ABCDEFGH");
    assert_eq!(entries[2].name().extension(), b"IJK");
    assert_eq!(entries[3].name().base(), b"$%'-_@~!");
    assert_eq!(entries[4].name().base(), b"(){}^#&");
    assert_eq!(entries[5].name().base(), b"readme");
    assert_eq!(entries[5].name().extension(), b"txt");
    assert_eq!(entries[6].name().raw(), &oem);
    assert_eq!(entries[6].name().base(), &oem[..7]);
    assert_eq!(entries[6].name().extension(), &oem[8..]);
    assert_eq!(entries[7].name().raw()[0], 0xe5);
    assert_eq!(entries[7].name().base(), &[0xe5, b'X']);
    assert_eq!(entries[7].name().extension(), b"TXT");
}

#[test]
fn rejects_empty_short_name_base_with_typed_error() {
    for name in [*b"           ", *b"        TXT"] {
        let mut data = (*image(Kind::Fat12)).clone();
        let root_offset =
            PARTITION_FIRST as usize * SECTOR + layout(Kind::Fat12).0 as usize * SECTOR;
        data[root_offset..root_offset + 32].copy_from_slice(&make_entry(&name, ATTR_ARCHIVE, 0, 0));
        let (mut view, volume, _) = fixture_from(Kind::Fat12, Arc::new(data), None);
        let mut table = table_for(&mut view, volume);

        assert_eq!(
            table
                .enumerate_root_directory(|_| {})
                .expect_err("empty base"),
            DirectoryError::Entry {
                entry: 0,
                error: DirectoryEntryError::EmptyShortName,
            }
        );
    }
}

#[test]
fn rejects_short_name_padding_errors() {
    let cases: [([u8; 11], usize); 4] = [
        (*b" README TXT", 0),
        (*b"RE ADME TXT", 2),
        (*b"README  T X", 9),
        (*b"README   XT", 8),
    ];

    for (name, offset) in cases {
        let error = short_name_slot_error(&name);
        assert_eq!(
            error,
            DirectoryError::Entry {
                entry: 0,
                error: DirectoryEntryError::InvalidShortNamePadding { offset },
            }
        );
    }
}

fn short_name_slot_error(name: &[u8; 11]) -> DirectoryError<TestError> {
    let slots = vec![make_entry(name, ATTR_ARCHIVE, 0, 0)];
    let (mut view, volume, _reads) = root_fixture(&slots);
    let mut table = table_for(&mut view, volume);
    table
        .enumerate_root_directory(|_| {})
        .expect_err("malformed short name")
}

#[test]
fn rejects_forbidden_short_name_characters() {
    let forbidden: [u8; 19] = [
        0x00, 0x01, 0x05, 0x1f, b'"', b'*', b'+', b',', b'/', b':', b';', b'<', b'=', b'>', b'?',
        b'[', b'\\', b']', b'|',
    ];

    for byte in forbidden {
        let name = [
            b'A', b'B', byte, b' ', b' ', b' ', b' ', b' ', b'T', b'X', b'T',
        ];
        assert_eq!(
            short_name_slot_error(&name),
            DirectoryError::Entry {
                entry: 0,
                error: DirectoryEntryError::InvalidShortNameCharacter { offset: 2, byte },
            }
        );
    }

    let control = [
        b'A', b'B', 0x05, b' ', b' ', b' ', b' ', b' ', b'T', b'X', b'T',
    ];
    assert_eq!(
        short_name_slot_error(&control),
        DirectoryError::Entry {
            entry: 0,
            error: DirectoryEntryError::InvalidShortNameCharacter {
                offset: 2,
                byte: 0x05,
            },
        }
    );

    let extension_escape = [
        b'A', b'B', b' ', b' ', b' ', b' ', b' ', b' ', 0x05, b'X', b'T',
    ];
    assert_eq!(
        short_name_slot_error(&extension_escape),
        DirectoryError::Entry {
            entry: 0,
            error: DirectoryEntryError::InvalidShortNameCharacter {
                offset: 8,
                byte: 0x05,
            },
        }
    );

    let delete = [
        b'A', b'B', 0x7f, b' ', b' ', b' ', b' ', b' ', b'T', b'X', b'T',
    ];
    assert_eq!(
        short_name_slot_error(&delete),
        DirectoryError::Entry {
            entry: 0,
            error: DirectoryEntryError::InvalidShortNameCharacter {
                offset: 2,
                byte: 0x7f,
            },
        }
    );
}

#[test]
fn rejects_dots_outside_dot_entries() {
    for (name, offset) in [
        (*b"A.B     TXT", 1usize),
        (*b".AB     TXT", 0),
        (*b"..AB    TXT", 0),
        (*b"A       .XT", 8),
    ] {
        assert_eq!(
            short_name_slot_error(&name),
            DirectoryError::Entry {
                entry: 0,
                error: DirectoryEntryError::InvalidShortNameCharacter { offset, byte: b'.' },
            }
        );
    }
}

#[test]
fn rejects_dot_entries_without_the_directory_attribute() {
    for name in [*b".          ", *b"..         "] {
        let slots = vec![make_entry(&name, ATTR_ARCHIVE, 30, 0)];
        let (mut view, volume, _reads) = root_fixture(&slots);
        let mut table = table_for(&mut view, volume);

        assert_eq!(
            table
                .enumerate_root_directory(|_| {})
                .expect_err("dot file"),
            DirectoryError::Entry {
                entry: 0,
                error: DirectoryEntryError::DotNameWithoutDirectory,
            }
        );
    }
}

#[test]
fn accepts_dot_entries_with_directory_attribute() {
    let slots = vec![
        make_entry(b".          ", ATTR_DIRECTORY, 30, 0),
        make_entry(b"..         ", ATTR_DIRECTORY, 0, 0),
    ];
    let entries = root_entries(&slots);

    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].name().base(), b".");
    assert_eq!(entries[0].name().extension(), b"");
    assert_eq!(entries[1].name().base(), b"..");
    assert!(entries[1].is_directory());
}

#[test]
fn skips_deleted_and_volume_label_slots_before_short_name_validation() {
    let mut deleted = make_entry(b"BAD*NAME   ", ATTR_ARCHIVE, 0, 0);
    deleted[0] = 0xe5;
    let slots = vec![
        deleted,
        make_entry(b"BAD*NAME   ", ATTR_VOLUME_ID, 0, 0),
        make_entry(b"OK      TXT", ATTR_ARCHIVE, 0, 0),
    ];
    let entries = root_entries(&slots);

    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name().base(), b"OK");
}

#[test]
fn long_names_use_the_stored_escaped_short_name_checksum() {
    let stored = [
        0x05, b'X', b' ', b' ', b' ', b' ', b' ', b' ', b'T', b'X', b'T',
    ];
    let mut slots = lfn_slots(&stored, "Escaped Name.txt");
    slots.push(make_entry(&stored, ATTR_ARCHIVE, 0, 0));

    let entries = root_long_names(&slots);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].0[0], 0xe5);
    assert_eq!(
        entries[0].1.as_deref(),
        Some(&utf16_units("Escaped Name.txt")[..])
    );
}

fn file_image(
    kind: Kind,
    slots: &[[u8; 32]],
    entries: &[(u32, u32)],
    clusters: &[(u32, &[u8])],
) -> Arc<Vec<u8>> {
    let mut data = (*image(kind)).clone();
    let volume_start = PARTITION_FIRST as usize * SECTOR;
    let (first_root, first_data) = layout(kind);
    let root_first = if kind == Kind::Fat32 {
        first_data
    } else {
        first_root
    };
    let root_start = volume_start + root_first as usize * SECTOR;
    data[root_start..root_start + SECTOR].fill(0xe5);

    for (slot, entry) in slots.iter().enumerate() {
        assert!(slot < SECTOR / 32);
        let offset = root_start + slot * 32;
        data[offset..offset + 32].copy_from_slice(entry);
    }

    if slots.len() < SECTOR / 32 {
        let offset = root_start + slots.len() * 32;
        data[offset..offset + 32].fill(0);
    }

    let spec = spec(kind);
    let copy: usize = if kind == Kind::Fat32 { 1 } else { 0 };
    let table_start =
        volume_start + (spec.fat_start as usize + copy * spec.fat_sectors as usize) * SECTOR;
    let table_end = table_start + spec.fat_sectors as usize * SECTOR;

    for &(index, value) in entries {
        match kind {
            Kind::Fat12 => {
                set_fat12(&mut data[table_start..table_end], index, value);
            }
            Kind::Fat16 => {
                set_fat16(
                    &mut data[table_start..table_end],
                    index,
                    u16::try_from(value).expect("FAT16 entry"),
                );
            }
            Kind::Fat32 => {
                set_fat32(&mut data[table_start..table_end], index, value);
            }
        }
    }

    for &(cluster, bytes) in clusters {
        assert!(bytes.len() <= SECTOR);
        let offset = volume_start + cluster_sector(kind, cluster) as usize * SECTOR;
        data[offset..offset + SECTOR].fill(0);
        data[offset..offset + bytes.len()].copy_from_slice(bytes);
    }

    Arc::new(data)
}

fn file_fixture(
    kind: Kind,
    slots: &[[u8; 32]],
    entries: &[(u32, u32)],
    clusters: &[(u32, &[u8])],
) -> (PartitionView<Disk>, FatVolume, Rc<RefCell<Vec<u64>>>) {
    fixture_from(kind, file_image(kind, slots, entries, clusters), None)
}

fn find_root_entry(table: &mut FatTable<'_, Disk>, name: &[u8; 11]) -> DirectoryEntry {
    let mut found = None;
    table
        .enumerate_root_directory(|entry| {
            if entry.name().raw() == name {
                found = Some(*entry);
            }
        })
        .expect("root enumeration");
    found.expect("file entry present")
}

fn read_all(
    table: &mut FatTable<'_, Disk>,
    entry: &DirectoryEntry,
    chunk: usize,
) -> (Vec<u8>, u64) {
    let mut reader = table.open_file(entry).expect("open file");
    let mut buffer = vec![0u8; chunk];
    let mut data = Vec::new();

    loop {
        let count = reader.read(&mut buffer).expect("read file");

        if count == 0 {
            break;
        }

        assert!(count <= buffer.len());
        data.extend_from_slice(&buffer[..count]);
    }

    assert_eq!(data.len() as u64, reader.file_size());
    assert_eq!(reader.position(), reader.file_size());
    assert_eq!(reader.remaining(), 0);
    assert_eq!(reader.read(&mut []).expect("end of file"), 0);

    (data, reader.chain_length())
}

fn pattern(seed: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|index| seed.wrapping_add((index as u8).wrapping_mul(7)))
        .collect()
}

fn chain_end(kind: Kind) -> u32 {
    match kind {
        Kind::Fat12 => 0xfff,
        Kind::Fat16 => 0xffff,
        Kind::Fat32 => 0x0fff_ffff,
    }
}

fn data_read_lbas(reads: &Rc<RefCell<Vec<u64>>>, kind: Kind) -> Vec<u64> {
    let (_, first_data) = layout(kind);
    reads
        .borrow()
        .iter()
        .copied()
        .filter(|lba| *lba >= PARTITION_FIRST + first_data)
        .collect()
}

#[test]
fn opens_an_empty_file_with_cluster_zero() {
    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let slots = [make_entry(b"EMPTY   BIN", ATTR_ARCHIVE, 0, 0)];
        let (mut view, volume, reads) = file_fixture(kind, &slots, &[], &[]);
        let mut table = table_for(&mut view, volume);
        let entry = find_root_entry(&mut table, b"EMPTY   BIN");
        reads.borrow_mut().clear();
        {
            let mut reader = table.open_file(&entry).expect("empty file");

            assert_eq!(reader.file_size(), 0);
            assert_eq!(reader.position(), 0);
            assert_eq!(reader.remaining(), 0);
            assert_eq!(reader.chain(), None);
            assert_eq!(reader.chain_length(), 0);
            assert_eq!(reader.read(&mut [0u8; 8]).expect("read"), 0);
        }
        assert!(reads.borrow().is_empty());
    }
}

#[test]
fn validates_but_does_not_read_an_empty_file_with_an_allocated_cluster() {
    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let slots = [make_entry(b"ZERO    BIN", ATTR_ARCHIVE, 60, 0)];
        let entries = [(60, chain_end(kind))];
        let (mut view, volume, reads) = file_fixture(kind, &slots, &entries, &[]);
        let mut table = table_for(&mut view, volume);
        let entry = find_root_entry(&mut table, b"ZERO    BIN");
        reads.borrow_mut().clear();
        {
            let mut reader = table.open_file(&entry).expect("allocated empty file");

            assert_eq!(reader.file_size(), 0);
            assert_eq!(reader.chain_length(), 1);
            assert_eq!(reader.read(&mut [0u8; 8]).expect("read"), 0);
        }
        assert!(data_read_lbas(&reads, kind).is_empty());
    }
}

#[test]
fn rejects_an_empty_file_with_an_invalid_allocated_chain() {
    let slots = [make_entry(b"ZERO    BIN", ATTR_ARCHIVE, 5, 0)];
    let (mut view, volume, reads) = file_fixture(Kind::Fat12, &slots, &[], &[]);
    let mut table = table_for(&mut view, volume);
    let entry = find_root_entry(&mut table, b"ZERO    BIN");
    reads.borrow_mut().clear();

    assert_eq!(
        table.open_file(&entry).err(),
        Some(FileError::Chain(ChainError::FreeCluster { cluster: 5 }))
    );
    assert!(data_read_lbas(&reads, Kind::Fat12).is_empty());
}

#[test]
fn reads_small_and_partial_final_sector_files_exactly() {
    let content = pattern(3, 13);
    let mut cluster = vec![0xaa; SECTOR];
    cluster[..13].copy_from_slice(&content);
    let slots = [make_entry(b"SMALL   BIN", ATTR_ARCHIVE, 60, 13)];
    let entries = [(60, 0xfff)];

    for chunk in [1usize, 5, 13, 64] {
        let (mut view, volume, reads) =
            file_fixture(Kind::Fat12, &slots, &entries, &[(60, &cluster)]);
        let mut table = table_for(&mut view, volume);
        let entry = find_root_entry(&mut table, b"SMALL   BIN");
        reads.borrow_mut().clear();
        {
            let mut reader = table.open_file(&entry).expect("small file");
            assert_eq!(reader.read(&mut []).expect("empty output"), 0);
        }
        assert!(data_read_lbas(&reads, Kind::Fat12).is_empty());

        let (actual, chain) = read_all(&mut table, &entry, chunk);
        assert_eq!(actual, content);
        assert_eq!(chain, 1);
        assert!(actual.len() < SECTOR);
        assert_eq!(
            data_read_lbas(&reads, Kind::Fat12),
            vec![PARTITION_FIRST + cluster_sector(Kind::Fat12, 60)]
        );
    }
}

#[test]
fn reads_files_ending_exactly_on_a_sector_and_cluster_boundary() {
    let one = pattern(5, 512);
    let slots = [make_entry(b"BOUND1  BIN", ATTR_ARCHIVE, 60, 512)];
    let entries = [(60, 0xfff)];
    let (mut view, volume, reads) = file_fixture(Kind::Fat12, &slots, &entries, &[(60, &one)]);
    let mut table = table_for(&mut view, volume);
    let entry = find_root_entry(&mut table, b"BOUND1  BIN");
    reads.borrow_mut().clear();
    let (actual, chain) = read_all(&mut table, &entry, 300);
    assert_eq!(actual, one);
    assert_eq!(chain, 1);
    assert_eq!(
        data_read_lbas(&reads, Kind::Fat12),
        vec![PARTITION_FIRST + cluster_sector(Kind::Fat12, 60)]
    );

    let two = pattern(9, 1024);
    let slots = [make_entry(b"BOUND2  BIN", ATTR_ARCHIVE, 60, 1024)];
    let entries = [(60, 61), (61, 0xfff)];
    let (mut view, volume, reads) = file_fixture(
        Kind::Fat12,
        &slots,
        &entries,
        &[(60, &two[..512]), (61, &two[512..])],
    );
    let mut table = table_for(&mut view, volume);
    let entry = find_root_entry(&mut table, b"BOUND2  BIN");
    reads.borrow_mut().clear();
    let (actual, chain) = read_all(&mut table, &entry, 300);
    assert_eq!(actual, two);
    assert_eq!(chain, 2);
    assert_eq!(
        data_read_lbas(&reads, Kind::Fat12),
        vec![
            PARTITION_FIRST + cluster_sector(Kind::Fat12, 60),
            PARTITION_FIRST + cluster_sector(Kind::Fat12, 61)
        ]
    );
}

#[test]
fn reads_fragmented_multi_cluster_files_and_ignores_extra_clusters() {
    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let content = pattern(11, 1100);
        let mut tail = vec![0xdd; SECTOR];
        tail[..1100 - 1024].copy_from_slice(&content[1024..]);
        let extra = vec![0xcc; SECTOR];
        let clusters: Vec<(u32, &[u8])> = vec![
            (60, &content[..512]),
            (75, &content[512..1024]),
            (61, &tail),
            (90, &extra),
        ];
        let entries = [(60, 75), (75, 61), (61, 90), (90, chain_end(kind))];
        let slots = [make_entry(b"FRAG    BIN", ATTR_ARCHIVE, 60, 1100)];
        let (mut view, volume, reads) = file_fixture(kind, &slots, &entries, &clusters);
        let mut table = table_for(&mut view, volume);
        let entry = find_root_entry(&mut table, b"FRAG    BIN");
        reads.borrow_mut().clear();
        let (actual, chain) = read_all(&mut table, &entry, 300);

        assert_eq!(actual, content);
        assert_eq!(chain, 4);
        let relative: Vec<u64> = data_read_lbas(&reads, kind)
            .into_iter()
            .map(|lba| lba - PARTITION_FIRST)
            .collect();
        let expected: Vec<u64> = [60u32, 75, 61]
            .iter()
            .map(|cluster| cluster_sector(kind, *cluster))
            .collect();
        assert_eq!(relative, expected);
        assert!(!relative.contains(&cluster_sector(kind, 90)));
    }
}

#[test]
fn rejects_a_chain_shorter_than_the_declared_size_before_data_reads() {
    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let slots = [make_entry(b"SHORT   BIN", ATTR_ARCHIVE, 60, 513)];
        let entries = [(60, chain_end(kind))];
        let (mut view, volume, reads) = file_fixture(kind, &slots, &entries, &[]);
        let mut table = table_for(&mut view, volume);
        let entry = find_root_entry(&mut table, b"SHORT   BIN");
        reads.borrow_mut().clear();

        assert_eq!(
            table.open_file(&entry).err(),
            Some(FileError::ChainTooShort {
                required_clusters: 2,
                available_clusters: 1,
            })
        );
        assert!(data_read_lbas(&reads, kind).is_empty());
    }
}

#[test]
fn rejects_invalid_file_chains_before_data_reads() {
    let cases: [(u32, ChainError<TestError>); 9] = [
        (5, ChainError::FreeCluster { cluster: 5 }),
        (
            6,
            ChainError::ReservedCluster {
                cluster: 6,
                value: 0xff0,
            },
        ),
        (
            7,
            ChainError::BadCluster {
                cluster: 7,
                value: 0xff7,
            },
        ),
        (8, ChainError::TraversalLimit { max_clusters: 493 }),
        (9, ChainError::TraversalLimit { max_clusters: 493 }),
        (
            12,
            ChainError::InvalidNextCluster {
                cluster: 12,
                value: 500,
            },
        ),
        (14, ChainError::FreeCluster { cluster: 15 }),
        (
            16,
            ChainError::ReservedCluster {
                cluster: 17,
                value: 0xff2,
            },
        ),
        (
            18,
            ChainError::BadCluster {
                cluster: 19,
                value: 0xff7,
            },
        ),
    ];

    for (start, expected) in cases {
        let slots = [make_entry(b"CHAIN   BIN", ATTR_ARCHIVE, start, 600)];
        let (mut view, volume, reads) = root_fixture(&slots);
        let mut table = table_for(&mut view, volume);
        let entry = find_root_entry(&mut table, b"CHAIN   BIN");
        reads.borrow_mut().clear();

        assert_eq!(
            table.open_file(&entry).err(),
            Some(FileError::Chain(expected))
        );
        assert!(data_read_lbas(&reads, Kind::Fat12).is_empty());
    }
}

#[test]
fn rejects_directory_entries_when_a_regular_file_is_required() {
    for attributes in [ATTR_DIRECTORY, ATTR_DIRECTORY | ATTR_ARCHIVE] {
        let slots = [make_entry(b"DIR     BIN", attributes, 30, 0)];
        let (mut view, volume, reads) = file_fixture(Kind::Fat12, &slots, &[], &[]);
        let mut table = table_for(&mut view, volume);
        let entry = find_root_entry(&mut table, b"DIR     BIN");
        reads.borrow_mut().clear();

        assert_eq!(table.open_file(&entry).err(), Some(FileError::IsDirectory));
        assert!(reads.borrow().is_empty());
    }
}

#[test]
fn rejects_a_file_cluster_from_another_volume() {
    let (mut view_a, volume_a, _) = open(Kind::Fat12);
    let (mut view_b, volume_b, _) = open(Kind::Fat16);
    let mut table_a = table_for(&mut view_a, volume_a);
    let entry = find_root_entry(&mut table_a, b"DATA    BIN");
    let mut table_b = table_for(&mut view_b, volume_b);

    assert_eq!(
        table_b.open_file(&entry).err(),
        Some(FileError::WrongVolume {
            expected_last: 4097,
            cluster_last: 494,
        })
    );
}

#[test]
fn rejects_file_entries_with_clusters_beyond_the_volume() {
    let slots = [make_entry(b"OUT     BIN", ATTR_ARCHIVE, 495, 5)];
    let (mut view, volume, _) = root_fixture(&slots);
    let mut table = table_for(&mut view, volume);

    assert_eq!(
        table
            .enumerate_root_directory(|_| {})
            .expect_err("out of range"),
        DirectoryError::Entry {
            entry: 0,
            error: DirectoryEntryError::InvalidFirstCluster {
                value: 495,
                last: 494,
            },
        }
    );
}

#[test]
fn reports_a_file_data_read_failure_with_sector_context() {
    let content = pattern(1, 600);
    let slots = [make_entry(b"READ    BIN", ATTR_ARCHIVE, 60, 600)];
    let entries = [(60, 61), (61, 0xfff)];
    let data = file_image(
        Kind::Fat12,
        &slots,
        &entries,
        &[(60, &content[..512]), (61, &content[512..])],
    );
    let fail_lba = PARTITION_FIRST + cluster_sector(Kind::Fat12, 61);
    let (mut view, volume, _reads) = fixture_from(Kind::Fat12, data, Some(fail_lba));
    let mut table = table_for(&mut view, volume);
    let entry = find_root_entry(&mut table, b"READ    BIN");
    let mut reader = table.open_file(&entry).expect("open file");
    let mut out = [0u8; 512];

    assert_eq!(reader.read(&mut out).expect("first sector"), 512);
    assert_eq!(&out[..], &content[..512]);

    match reader.read(&mut out).expect_err("second sector fails") {
        FileError::Read { sector, error } => {
            assert_eq!(sector, cluster_sector(Kind::Fat12, 61));
            assert!(matches!(
                error,
                ReadError::Device {
                    error: PartitionReadError::Device {
                        error: TestError::Transport,
                        ..
                    },
                    ..
                }
            ));
        }
        other => panic!("unexpected error: {:?}", other),
    }
}

#[test]
fn reads_a_fat12_file_through_entries_that_cross_a_fat_sector_boundary() {
    let content = pattern(7, 600);
    let slots = [make_entry(b"CROSS   BIN", ATTR_ARCHIVE, 341, 600)];
    let entries = [(341, 342), (342, 0xfff)];
    let (mut view, volume, reads) = file_fixture(
        Kind::Fat12,
        &slots,
        &entries,
        &[(341, &content[..512]), (342, &content[512..])],
    );
    let mut table = table_for(&mut view, volume);
    let entry = find_root_entry(&mut table, b"CROSS   BIN");
    reads.borrow_mut().clear();
    let (actual, chain) = read_all(&mut table, &entry, 200);

    assert_eq!(actual, content);
    assert_eq!(chain, 2);
    let recorded = reads.borrow();
    assert!(recorded.contains(&(PARTITION_FIRST + 1)));
    assert!(recorded.contains(&(PARTITION_FIRST + 2)));
}

#[test]
fn reads_files_ending_at_the_volume_and_partition_boundary() {
    let content = pattern(13, 1024);
    let slots = [make_entry(b"EDGE    BIN", ATTR_ARCHIVE, 493, 1024)];
    let entries = [(493, 494), (494, 0xfff)];
    let (mut view, volume, reads) = file_fixture(
        Kind::Fat12,
        &slots,
        &entries,
        &[(493, &content[..512]), (494, &content[512..])],
    );
    let mut table = table_for(&mut view, volume);
    let entry = find_root_entry(&mut table, b"EDGE    BIN");
    reads.borrow_mut().clear();
    let (actual, chain) = read_all(&mut table, &entry, 300);

    assert_eq!(actual, content);
    assert_eq!(chain, 2);
    assert_eq!(
        data_read_lbas(&reads, Kind::Fat12),
        vec![PARTITION_FIRST + 510, PARTITION_FIRST + 511]
    );
}

#[test]
fn checked_cluster_count_rejects_zero_and_overflow() {
    assert_eq!(super::file::required_cluster_count(0, 0), None);
    assert_eq!(super::file::required_cluster_count(1, 0), None);
    assert_eq!(
        super::file::required_cluster_count(u64::MAX, u64::MAX),
        None
    );
    assert_eq!(super::file::required_cluster_count(0, 512), Some(0));
    assert_eq!(super::file::required_cluster_count(1, 512), Some(1));
    assert_eq!(super::file::required_cluster_count(512, 512), Some(1));
    assert_eq!(super::file::required_cluster_count(513, 512), Some(2));
}

#[test]
fn reports_file_error_descriptions() {
    assert_eq!(
        FileError::<TestError>::IsDirectory.description(),
        "a regular file entry was required"
    );
    assert_eq!(
        FileError::<TestError>::MissingCluster { size: 5 }.description(),
        "a non-empty file has no first cluster"
    );
    assert_eq!(
        FileError::<TestError>::Chain(ChainError::FreeCluster { cluster: 5 }).description(),
        "the file cluster chain is invalid"
    );
    assert_eq!(
        FileError::<TestError>::ChainTooShort {
            required_clusters: 2,
            available_clusters: 1,
        }
        .description(),
        "the file cluster chain is shorter than the declared size needs"
    );
    assert_eq!(
        FileError::<TestError>::Read {
            sector: 1,
            error: ReadError::ZeroLength,
        }
        .description(),
        "a file data sector could not be read"
    );
    assert_eq!(
        FileError::<TestError>::RegionOutsideVolume {
            first_sector: 1,
            sectors: 1,
            total_sectors: 1,
        }
        .description(),
        "a file data region extends beyond the volume"
    );
    assert_eq!(
        FileError::<TestError>::ChainChanged { cluster: 5 }.description(),
        "the file cluster chain changed after validation"
    );
    assert_eq!(
        FileError::<TestError>::ArithmeticOverflow.description(),
        "a file offset or sector calculation overflowed"
    );
}

fn slots_bytes(slots: &[[u8; 32]]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(slots.len() * 32);

    for slot in slots {
        bytes.extend_from_slice(slot);
    }

    bytes
}

fn cluster_read_lba(kind: Kind, cluster: u32) -> u64 {
    PARTITION_FIRST + cluster_sector(kind, cluster)
}

fn reads_cluster(reads: &Rc<RefCell<Vec<u64>>>, kind: Kind, cluster: u32) -> bool {
    reads.borrow().contains(&cluster_read_lba(kind, cluster))
}

fn read_reader(reader: &mut FileReader<'_, '_, Disk>, chunk: usize) -> (Vec<u8>, u64) {
    let mut buffer = vec![0u8; chunk];
    let mut data = Vec::new();

    loop {
        let count = reader.read(&mut buffer).expect("read file");

        if count == 0 {
            break;
        }

        assert!(count <= buffer.len());
        data.extend_from_slice(&buffer[..count]);
    }

    assert_eq!(data.len() as u64, reader.file_size());
    assert_eq!(reader.position(), reader.file_size());
    assert_eq!(reader.remaining(), 0);
    assert_eq!(reader.read(&mut []).expect("end of file"), 0);

    (data, reader.chain_length())
}

fn deleted_entry() -> [u8; 32] {
    let mut entry = make_entry(b"GONE    TXT", ATTR_ARCHIVE, 0, 0);
    entry[0] = 0xe5;
    entry
}

fn nested_path_image(kind: Kind) -> Arc<Vec<u8>> {
    let root_content = pattern(1, 13);
    let inner_content = pattern(3, 5);
    let deep_content = pattern(9, 600);
    let end_content = pattern(13, 3);
    let root = [
        make_entry(b"NOVA       ", ATTR_VOLUME_ID, 0, 0),
        deleted_entry(),
        make_entry(b"ROOT    BIN", ATTR_ARCHIVE, 63, 13),
        make_entry(b"SUBDIR     ", ATTR_DIRECTORY, 60, 0),
    ];
    let mut subdir = vec![
        make_entry(b".          ", ATTR_DIRECTORY, 60, 0),
        make_entry(b"..         ", ATTR_DIRECTORY, 0, 0),
    ];
    subdir.extend(lfn_slots(b"INNER   TXT", "Rocket 🚀 Launch.bin"));
    subdir.push(make_entry(b"INNER   TXT", ATTR_ARCHIVE, 61, 5));
    subdir.push(make_entry(b"NEST       ", ATTR_DIRECTORY, 62, 0));
    let subdir_bytes = slots_bytes(&subdir);
    let nest = [
        make_entry(b".          ", ATTR_DIRECTORY, 62, 0),
        make_entry(b"..         ", ATTR_DIRECTORY, 60, 0),
        make_entry(b"DEEP    TXT", ATTR_ARCHIVE, 64, 600),
        make_entry(b"LEAF       ", ATTR_DIRECTORY, 66, 0),
    ];
    let nest_bytes = slots_bytes(&nest);
    let leaf = [
        make_entry(b".          ", ATTR_DIRECTORY, 66, 0),
        make_entry(b"..         ", ATTR_DIRECTORY, 62, 0),
        make_entry(b"END     BIN", ATTR_ARCHIVE, 67, 3),
    ];
    let leaf_bytes = slots_bytes(&leaf);
    let entries = [
        (60, chain_end(kind)),
        (61, chain_end(kind)),
        (62, chain_end(kind)),
        (63, chain_end(kind)),
        (64, 65),
        (65, chain_end(kind)),
        (66, chain_end(kind)),
        (67, chain_end(kind)),
    ];
    let clusters: Vec<(u32, &[u8])> = vec![
        (60, &subdir_bytes),
        (61, &inner_content),
        (62, &nest_bytes),
        (63, &root_content),
        (64, &deep_content[..512]),
        (65, &deep_content[512..]),
        (66, &leaf_bytes),
        (67, &end_content),
    ];

    file_image(kind, &root, &entries, &clusters)
}

fn nested_path_fixture(kind: Kind) -> (PartitionView<Disk>, FatVolume, Rc<RefCell<Vec<u64>>>) {
    fixture_from(kind, nested_path_image(kind), None)
}

fn dir_name(index: u32) -> [u8; 11] {
    let mut name = [b' '; 11];
    name[0] = b'D';
    name[1] = b'0' + ((index / 10) as u8);
    name[2] = b'0' + ((index % 10) as u8);
    name
}

fn deep_path_fixture() -> (PartitionView<Disk>, FatVolume, Rc<RefCell<Vec<u64>>>) {
    let root = [make_entry(&dir_name(0), ATTR_DIRECTORY, 100, 0)];
    let mut entries = Vec::new();
    let mut clusters_owned: Vec<(u32, Vec<u8>)> = Vec::new();

    for index in 0..31u32 {
        let cluster = 100 + index;
        entries.push((cluster, 0xfff));
        let mut slots = vec![
            make_entry(b".          ", ATTR_DIRECTORY, cluster, 0),
            make_entry(
                b"..         ",
                ATTR_DIRECTORY,
                if index == 0 { 0 } else { cluster - 1 },
                0,
            ),
        ];

        if index < 30 {
            slots.push(make_entry(
                &dir_name(index + 1),
                ATTR_DIRECTORY,
                cluster + 1,
                0,
            ));
        } else {
            slots.push(make_entry(b"FILE    TXT", ATTR_ARCHIVE, 131, 4));
        }

        clusters_owned.push((cluster, slots_bytes(&slots)));
    }

    entries.push((131, 0xfff));
    clusters_owned.push((131, b"deep".to_vec()));
    let clusters: Vec<(u32, &[u8])> = clusters_owned
        .iter()
        .map(|(cluster, bytes)| (*cluster, bytes.as_slice()))
        .collect();
    let data = file_image(Kind::Fat12, &root, &entries, &clusters);

    fixture_from(Kind::Fat12, data, None)
}

#[test]
fn resolves_root_and_root_level_entries_and_root_paths() {
    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let slots = [
            make_entry(b"NOVA       ", ATTR_VOLUME_ID, 0, 0),
            make_entry(b"FILE    TXT", ATTR_ARCHIVE, 60, 4),
            make_entry(b"DIR        ", ATTR_DIRECTORY, 70, 0),
        ];
        let content = pattern(2, 4);
        let dir_bytes = slots_bytes(&[
            make_entry(b".          ", ATTR_DIRECTORY, 70, 0),
            make_entry(b"..         ", ATTR_DIRECTORY, 0, 0),
        ]);
        let entries = [(60, chain_end(kind)), (70, chain_end(kind))];
        let clusters: Vec<(u32, &[u8])> = vec![(60, &content), (70, &dir_bytes)];
        let (mut view, volume, reads) = file_fixture(kind, &slots, &entries, &clusters);
        let mut table = table_for(&mut view, volume);
        reads.borrow_mut().clear();

        assert_eq!(table.resolve_path("/").expect("root"), ResolvedPath::Root);
        assert_eq!(
            table.resolve_path("///").expect("repeated root"),
            ResolvedPath::Root
        );
        assert_eq!(
            table
                .resolve_path_utf16(&utf16_units("/"))
                .expect("utf16 root"),
            ResolvedPath::Root
        );
        assert_eq!(
            table
                .resolve_path_utf16(&utf16_units("///"))
                .expect("utf16 repeated root"),
            ResolvedPath::Root
        );
        assert!(reads.borrow().is_empty());

        assert_eq!(
            table.resolve_path("").expect_err("empty"),
            PathError::InvalidPath {
                kind: PathSyntaxError::Empty
            }
        );
        assert_eq!(
            table.resolve_path("FILE.TXT").expect_err("relative"),
            PathError::InvalidPath {
                kind: PathSyntaxError::RelativePath
            }
        );
        assert_eq!(
            table.resolve_path_utf16(&[]).expect_err("empty utf16"),
            PathError::InvalidPath {
                kind: PathSyntaxError::Empty
            }
        );
        assert_eq!(
            table
                .resolve_path_utf16(&utf16_units("FILE.TXT"))
                .expect_err("relative utf16"),
            PathError::InvalidPath {
                kind: PathSyntaxError::RelativePath
            }
        );
        assert!(reads.borrow().is_empty());

        let file = table.resolve_path("/FILE.TXT").expect("root file");
        assert!(!file.is_root());
        assert!(file.is_file());
        assert!(!file.is_directory());
        let entry = file.entry().expect("file entry");
        assert_eq!(entry.name().raw(), b"FILE    TXT");
        assert_eq!(entry.first_cluster_number(), 60);
        assert_eq!(entry.file_size(), 4);
        let trailing = table
            .resolve_path("//FILE.TXT///")
            .expect("trailing separators");
        assert_eq!(trailing, file);

        let directory = table.resolve_path("/DIR").expect("root directory");
        assert!(directory.is_directory());
        assert!(!directory.is_file());
        assert_eq!(
            directory.entry().expect("directory entry").name().raw(),
            b"DIR        "
        );
        assert_eq!(
            table
                .resolve_path("/DIR/")
                .expect("directory trailing separator"),
            directory
        );
    }
}

#[test]
fn resolves_nested_short_and_long_names_across_fat_variants() {
    let inner_content = pattern(3, 5);
    let deep_content = pattern(9, 600);

    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let (mut view, volume, reads) = nested_path_fixture(kind);
        let mut table = table_for(&mut view, volume);
        let cases: [(&str, &[u8; 11]); 7] = [
            ("/SUBDIR/INNER.TXT", b"INNER   TXT"),
            ("/SUBDIR/Rocket 🚀 Launch.bin", b"INNER   TXT"),
            ("/SUBDIR/rocket 🚀 launch.BIN", b"INNER   TXT"),
            ("/SUBDIR/NEST/DEEP.TXT", b"DEEP    TXT"),
            ("/SUBDIR/NEST/LEAF/END.BIN", b"END     BIN"),
            ("//SUBDIR///NEST//DEEP.TXT", b"DEEP    TXT"),
            ("/SUBDIR/NEST/DEEP.TXT/", b"DEEP    TXT"),
        ];

        for (path, name) in cases {
            let resolved = table
                .resolve_path(path)
                .unwrap_or_else(|error| panic!("{}: {:?}", path, error));
            let entry = resolved.entry().expect("resolved entry");
            assert!(!entry.is_directory());
            assert_eq!(entry.name().raw(), name, "{}", path);
        }

        let nested_directory = table
            .resolve_path("/SUBDIR/NEST")
            .expect("nested directory");
        assert!(nested_directory.is_directory());
        let nested_entry = nested_directory.entry().expect("nested directory entry");
        assert_eq!(nested_entry.name().raw(), b"NEST       ");
        assert_eq!(nested_entry.first_cluster_number(), 62);

        {
            let mut reader = table
                .open_file_path("/SUBDIR/Rocket 🚀 Launch.bin")
                .expect("open long-name path");
            let (data, chain) = read_reader(&mut reader, 3);
            assert_eq!(data, inner_content);
            assert_eq!(chain, 1);
        }

        reads.borrow_mut().clear();
        {
            let mut reader = table
                .open_file_path("/SUBDIR/NEST/DEEP.TXT")
                .expect("open nested path");
            let (data, chain) = read_reader(&mut reader, 256);
            assert_eq!(data, deep_content);
            assert_eq!(chain, 2);
        }
        assert!(reads_cluster(&reads, kind, 64));
        assert!(reads_cluster(&reads, kind, 65));
        for cluster in [61u32, 63, 66, 67] {
            assert!(!reads_cluster(&reads, kind, cluster));
        }

        reads.borrow_mut().clear();
        {
            let path = utf16_units("/SUBDIR/NEST/DEEP.TXT");
            let mut reader = table.open_file_path_utf16(&path).expect("open utf16 path");
            let (data, chain) = read_reader(&mut reader, 128);
            assert_eq!(data, deep_content);
            assert_eq!(chain, 2);
        }
        assert!(reads_cluster(&reads, kind, 64));
        assert!(reads_cluster(&reads, kind, 65));
    }
}

#[test]
fn rejects_dot_components_empty_relative_nul_and_utf16_surrogates() {
    let (mut view, volume, reads) = nested_path_fixture(Kind::Fat12);
    let mut table = table_for(&mut view, volume);
    reads.borrow_mut().clear();

    let cases: [(&str, PathSyntaxError); 5] = [
        ("/.", PathSyntaxError::DotComponent),
        ("/..", PathSyntaxError::DotDotComponent),
        ("/SUBDIR/.", PathSyntaxError::DotComponent),
        ("/SUBDIR/../ROOT.BIN", PathSyntaxError::DotDotComponent),
        ("/ROOT\0.BIN", PathSyntaxError::Nul),
    ];

    for (path, kind) in cases {
        assert_eq!(
            table.resolve_path(path).expect_err("invalid syntax"),
            PathError::InvalidPath { kind },
            "{}",
            path
        );
    }

    assert!(reads.borrow().is_empty());
    let mut nul_path = utf16_units("/ROOT.BIN");
    nul_path[4] = 0;
    assert_eq!(
        table.resolve_path_utf16(&nul_path).expect_err("utf16 nul"),
        PathError::InvalidPath {
            kind: PathSyntaxError::Nul
        }
    );
    assert_eq!(
        table
            .resolve_path_utf16(&[b'/' as u16, b'A' as u16, 0xd800])
            .expect_err("lone high surrogate at end"),
        PathError::InvalidPath {
            kind: PathSyntaxError::InvalidUtf16 { index: 2 }
        }
    );
    assert_eq!(
        table
            .resolve_path_utf16(&[b'/' as u16, 0xdc00])
            .expect_err("lone low surrogate"),
        PathError::InvalidPath {
            kind: PathSyntaxError::InvalidUtf16 { index: 1 }
        }
    );
    assert_eq!(
        table
            .resolve_path_utf16(&[b'/' as u16, 0xd800, b'/' as u16, b'A' as u16])
            .expect_err("high surrogate before separator"),
        PathError::InvalidPath {
            kind: PathSyntaxError::InvalidUtf16 { index: 1 }
        }
    );
    assert_eq!(
        table
            .resolve_path_utf16(&[b'/' as u16, b'A' as u16, 0xdc00, b'B' as u16])
            .expect_err("high surrogate followed by low surrogate is valid, lone low is not"),
        PathError::InvalidPath {
            kind: PathSyntaxError::InvalidUtf16 { index: 2 }
        }
    );
    assert!(reads.borrow().is_empty());

    assert_eq!(
        table
            .resolve_path("/...")
            .expect_err("three dots is a name"),
        PathError::NotFound { component: 0 }
    );
}

#[test]
fn compares_names_with_documented_ascii_only_policy() {
    let oem_short = [
        0x82, b'O', b'E', b'M', b' ', b' ', b' ', b' ', b'T', b'X', b'T',
    ];
    let oem_only = [
        0x83, b'O', b'E', b'M', b' ', b' ', b' ', b' ', b'T', b'X', b'T',
    ];
    let mut slots = Vec::new();
    slots.extend(lfn_slots(b"CAFE    TXT", "Café Menu.txt"));
    slots.push(make_entry(b"CAFE    TXT", ATTR_ARCHIVE, 60, 0));
    slots.extend(lfn_slots(b"STRS    TXT", "Straße.txt"));
    slots.push(make_entry(b"STRS    TXT", ATTR_ARCHIVE, 61, 0));
    slots.extend(lfn_slots(b"ROCKET  BIN", "Rocket 🚀 Launch.bin"));
    slots.push(make_entry(b"ROCKET  BIN", ATTR_ARCHIVE, 62, 0));
    slots.extend(lfn_slots(&oem_short, "OEM Long.txt"));
    slots.push(make_entry(&oem_short, ATTR_ARCHIVE, 63, 0));
    slots.push(make_entry(&oem_only, ATTR_ARCHIVE, 64, 0));

    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let (mut view, volume, _reads) = file_fixture(kind, &slots, &[], &[]);
        let mut table = table_for(&mut view, volume);
        let matched: [(&str, &[u8; 11]); 9] = [
            ("/Café Menu.txt", b"CAFE    TXT"),
            ("/café menu.TXT", b"CAFE    TXT"),
            ("/Straße.txt", b"STRS    TXT"),
            ("/straße.TXT", b"STRS    TXT"),
            ("/Rocket 🚀 Launch.bin", b"ROCKET  BIN"),
            ("/ROCKET.BIN", b"ROCKET  BIN"),
            ("/cafe.txt", b"CAFE    TXT"),
            ("/OEM Long.txt", &oem_short),
            ("/CAFE.TXT", b"CAFE    TXT"),
        ];

        for (path, name) in matched {
            let resolved = table
                .resolve_path(path)
                .unwrap_or_else(|error| panic!("{}: {:?}", path, error));
            assert_eq!(
                resolved.entry().expect("entry").name().raw(),
                name,
                "{}",
                path
            );
        }

        let rocket = utf16_units("/Rocket 🚀 Launch.bin");
        let resolved = table
            .resolve_path_utf16(&rocket)
            .expect("utf16 surrogate pair path");
        assert_eq!(
            resolved.entry().expect("entry").name().raw(),
            b"ROCKET  BIN"
        );

        let missing: [&str; 6] = [
            "/CAFÉ MENU.TXT",
            "/Cafe Menu.txt",
            "/Cafe\u{301} Menu.txt",
            "/STRASSE.TXT",
            "/Rocket 🚁 Launch.bin",
            "/\u{82}OEM.TXT",
        ];

        for path in missing {
            assert_eq!(
                table
                    .resolve_path(path)
                    .expect_err("no Unicode folding or OEM mapping"),
                PathError::NotFound { component: 0 },
                "{}",
                path
            );
        }

        assert_eq!(
            table
                .resolve_path("/\u{83}OEM.TXT")
                .expect_err("high OEM short byte is not mapped"),
            PathError::NotFound { component: 0 }
        );
    }
}

#[test]
fn resolves_deep_paths_iteratively_and_enforces_component_limit() {
    let (mut view, volume, reads) = deep_path_fixture();
    let mut table = table_for(&mut view, volume);
    let mut path = String::new();

    for index in 0..31u32 {
        path.push('/');
        path.push('D');
        path.push((b'0' + (index / 10) as u8) as char);
        path.push((b'0' + (index % 10) as u8) as char);
    }

    path.push_str("/FILE.TXT");
    reads.borrow_mut().clear();
    let resolved = table.resolve_path(&path).expect("32-component path");
    assert_eq!(
        resolved.entry().expect("entry").name().raw(),
        b"FILE    TXT"
    );
    {
        let mut reader = table.open_file_path(&path).expect("open deep path");
        let (data, chain) = read_reader(&mut reader, 4);
        assert_eq!(data, b"deep");
        assert_eq!(chain, 1);
    }
    assert!(reads_cluster(&reads, Kind::Fat12, 131));

    let too_many = format!("{}/EXTRA", path);
    reads.borrow_mut().clear();
    assert_eq!(
        table.resolve_path(&too_many).expect_err("33 components"),
        PathError::TooManyComponents {
            max: MAX_COMPONENTS
        }
    );
    assert!(reads.borrow().is_empty());
    assert_eq!(
        table.resolve_path_utf16(&utf16_units(&too_many)).err(),
        Some(PathError::TooManyComponents {
            max: MAX_COMPONENTS
        })
    );
}

#[test]
fn enforces_path_and_component_length_limits() {
    let empty_file = [make_entry(b"FILE    TXT", ATTR_ARCHIVE, 0, 0)];
    let (mut view, volume, reads) = file_fixture(Kind::Fat12, &empty_file, &[], &[]);
    let mut table = table_for(&mut view, volume);
    reads.borrow_mut().clear();
    let max_slashes = "/".repeat(MAX_PATH_LENGTH);
    assert_eq!(
        table
            .resolve_path(&max_slashes)
            .expect("maximum path length"),
        ResolvedPath::Root
    );
    let max_units: Vec<u16> = vec![b'/' as u16; MAX_PATH_LENGTH];
    assert_eq!(
        table
            .resolve_path_utf16(&max_units)
            .expect("maximum utf16 path length"),
        ResolvedPath::Root
    );
    assert!(reads.borrow().is_empty());

    let too_long = "/".repeat(MAX_PATH_LENGTH + 1);
    assert_eq!(
        table.resolve_path(&too_long).expect_err("overlong path"),
        PathError::PathTooLong {
            length: MAX_PATH_LENGTH + 1,
            max: MAX_PATH_LENGTH
        }
    );
    let too_long_units: Vec<u16> = vec![b'/' as u16; MAX_PATH_LENGTH + 1];
    assert_eq!(
        table
            .resolve_path_utf16(&too_long_units)
            .expect_err("overlong utf16 path"),
        PathError::PathTooLong {
            length: MAX_PATH_LENGTH + 1,
            max: MAX_PATH_LENGTH
        }
    );

    let long_component = "A".repeat(256);
    let path = format!("/{}", long_component);
    assert_eq!(
        table.resolve_path(&path).expect_err("overlong component"),
        PathError::ComponentTooLong {
            component: 0,
            units: 256,
            max: MAX_COMPONENT_UNITS
        }
    );
    let nested_component = format!("/{}/{}", "B".repeat(200), long_component);
    assert_eq!(
        table
            .resolve_path(&nested_component)
            .expect_err("overlong later component"),
        PathError::ComponentTooLong {
            component: 1,
            units: 256,
            max: MAX_COMPONENT_UNITS
        }
    );
    assert_eq!(
        table
            .resolve_path_utf16(&utf16_units(&path))
            .expect_err("overlong utf16 component"),
        PathError::ComponentTooLong {
            component: 0,
            units: 256,
            max: MAX_COMPONENT_UNITS
        }
    );
    assert!(reads.borrow().is_empty());

    let long_name = "A".repeat(MAX_COMPONENT_UNITS);
    let lfn = lfn_slots(b"LONG    TXT", &long_name);
    assert_eq!(lfn.len(), 20);
    let first = slots_bytes(&lfn[..16]);
    let mut second_slots = lfn[16..].to_vec();
    second_slots.push(make_entry(b"LONG    TXT", ATTR_ARCHIVE, 60, 0));
    let second = slots_bytes(&second_slots);
    let root = [make_entry(b"DIR        ", ATTR_DIRECTORY, 70, 0)];
    let entries = [(70, 71), (71, 0xfff), (60, 0xfff)];
    let clusters: Vec<(u32, &[u8])> = vec![(70, &first), (71, &second), (60, &[])];
    let (mut view, volume, reads) = file_fixture(Kind::Fat12, &root, &entries, &clusters);
    let mut table = table_for(&mut view, volume);
    let max_name_path = format!("/DIR/{}", "a".repeat(MAX_COMPONENT_UNITS));
    let resolved = table
        .resolve_path(&max_name_path)
        .expect("255-unit long name across directory clusters");
    assert_eq!(
        resolved.entry().expect("entry").name().raw(),
        b"LONG    TXT"
    );
    let resolved_utf16 = table
        .resolve_path_utf16(&utf16_units(&max_name_path))
        .expect("255-unit utf16 long name");
    assert_eq!(resolved_utf16, resolved);

    reads.borrow_mut().clear();
    {
        let mut reader = table
            .open_file_path(&max_name_path)
            .expect("open maximum-length name");
        assert_eq!(reader.file_size(), 0);
        let (data, chain) = read_reader(&mut reader, 8);
        assert!(data.is_empty());
        assert_eq!(chain, 1);
    }
    assert!(!reads_cluster(&reads, Kind::Fat12, 60));

    let too_long_component = format!("/DIR/{}", "a".repeat(MAX_COMPONENT_UNITS + 1));
    reads.borrow_mut().clear();
    assert_eq!(
        table
            .resolve_path(&too_long_component)
            .expect_err("256-unit component"),
        PathError::ComponentTooLong {
            component: 1,
            units: 256,
            max: MAX_COMPONENT_UNITS
        }
    );
    assert!(reads.borrow().is_empty());
}

#[test]
fn rejects_invalid_directory_chains_during_resolution() {
    let slots = [
        make_entry(b"FREE    DIR", ATTR_DIRECTORY, 5, 0),
        make_entry(b"RES     DIR", ATTR_DIRECTORY, 6, 0),
        make_entry(b"BAD     DIR", ATTR_DIRECTORY, 7, 0),
        make_entry(b"CYCLE   DIR", ATTR_DIRECTORY, 8, 0),
        make_entry(b"INV     DIR", ATTR_DIRECTORY, 12, 0),
    ];

    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let (mut view, volume, reads) = file_fixture(kind, &slots, &[(8, 8)], &[]);
        let mut table = table_for(&mut view, volume);
        let (reserved_value, bad_value, invalid_value) = match kind {
            Kind::Fat12 => (0xff0u32, 0xff7u32, 500u32),
            Kind::Fat16 => (0xfff0, 0xfff7, 5000),
            Kind::Fat32 => (0x0fff_fff0, 0x0fff_fff7, 70_000),
        };
        let max_clusters = match kind {
            Kind::Fat12 => 493,
            Kind::Fat16 => 4096,
            Kind::Fat32 => 65_525,
        };
        let cases: [(&str, u32, ChainError<TestError>); 5] = [
            (
                "/FREE.DIR/CHILD.TXT",
                5,
                ChainError::FreeCluster { cluster: 5 },
            ),
            (
                "/RES.DIR/CHILD.TXT",
                6,
                ChainError::ReservedCluster {
                    cluster: 6,
                    value: reserved_value,
                },
            ),
            (
                "/BAD.DIR/CHILD.TXT",
                7,
                ChainError::BadCluster {
                    cluster: 7,
                    value: bad_value,
                },
            ),
            (
                "/CYCLE.DIR/CHILD.TXT",
                8,
                ChainError::TraversalLimit { max_clusters },
            ),
            (
                "/INV.DIR/CHILD.TXT",
                12,
                ChainError::InvalidNextCluster {
                    cluster: 12,
                    value: invalid_value,
                },
            ),
        ];

        for (path, start, chain) in cases {
            reads.borrow_mut().clear();
            assert_eq!(
                table.open_file_path(path).err(),
                Some(PathError::Directory {
                    component: 1,
                    error: DirectoryError::Chain(chain),
                })
            );
            assert!(!reads_cluster(&reads, kind, start));
        }
    }
}

#[test]
fn path_open_preserves_file_chain_errors_and_validates_before_data_reads() {
    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let bad_value = match kind {
            Kind::Fat12 => 0xff7u32,
            Kind::Fat16 => 0xfff7u32,
            Kind::Fat32 => 0x0fff_fff7u32,
        };
        let slots = [make_entry(b"BADCHAINBIN", ATTR_ARCHIVE, 18, 600)];
        let (mut view, volume, reads) = file_fixture(kind, &slots, &[], &[]);
        let mut table = table_for(&mut view, volume);
        reads.borrow_mut().clear();
        assert_eq!(
            table.open_file_path("/BADCHAIN.BIN").err(),
            Some(PathError::File(FileError::Chain(ChainError::BadCluster {
                cluster: 19,
                value: bad_value,
            })))
        );
        assert!(!reads_cluster(&reads, kind, 18));
        assert!(!reads_cluster(&reads, kind, 19));
        if kind != Kind::Fat32 {
            assert!(data_read_lbas(&reads, kind).is_empty());
        }

        let slots = [make_entry(b"SHORT   BIN", ATTR_ARCHIVE, 60, 513)];
        let entries = [(60, chain_end(kind))];
        let (mut view, volume, reads) = file_fixture(kind, &slots, &entries, &[]);
        let mut table = table_for(&mut view, volume);
        reads.borrow_mut().clear();
        assert_eq!(
            table.open_file_path("/SHORT.BIN").err(),
            Some(PathError::File(FileError::ChainTooShort {
                required_clusters: 2,
                available_clusters: 1,
            }))
        );
        assert!(!reads_cluster(&reads, kind, 60));
    }
}

#[test]
fn reports_directory_and_file_read_failures_with_lba_context() {
    let fail_lba = cluster_read_lba(Kind::Fat12, 62);
    let (mut view, volume, reads) =
        fixture_from(Kind::Fat12, nested_path_image(Kind::Fat12), Some(fail_lba));
    let mut table = table_for(&mut view, volume);
    let error = table
        .open_file_path("/SUBDIR/NEST/DEEP.TXT")
        .err()
        .expect("directory read fails");

    match error {
        PathError::Directory {
            component: 2,
            error:
                DirectoryError::Read {
                    sector,
                    error: ReadError::Device { lba, error },
                },
        } => {
            assert_eq!(sector, cluster_sector(Kind::Fat12, 62));
            assert_eq!(lba, sector);
            match error {
                PartitionReadError::Device {
                    lba: inner_lba,
                    absolute_lba,
                    error: TestError::Transport,
                } => {
                    assert_eq!(inner_lba, sector);
                    assert_eq!(absolute_lba, PARTITION_FIRST + sector);
                }
                other => panic!("unexpected partition error: {:?}", other),
            }
        }
        other => panic!("unexpected path error: {:?}", other),
    }
    assert!(!reads_cluster(&reads, Kind::Fat12, 64));

    let fail_lba = cluster_read_lba(Kind::Fat12, 65);
    let (mut view, volume, _reads) =
        fixture_from(Kind::Fat12, nested_path_image(Kind::Fat12), Some(fail_lba));
    let mut table = table_for(&mut view, volume);
    let mut reader = table
        .open_file_path("/SUBDIR/NEST/DEEP.TXT")
        .expect("open path file");
    let deep_content = pattern(9, 600);
    let mut out = [0u8; 512];
    assert_eq!(reader.read(&mut out).expect("first sector"), 512);
    assert_eq!(&out[..], &deep_content[..512]);
    match reader.read(&mut out).expect_err("second sector fails") {
        FileError::Read { sector, error } => {
            assert_eq!(sector, cluster_sector(Kind::Fat12, 65));
            match error {
                ReadError::Device { lba, error } => {
                    assert_eq!(lba, sector);
                    match error {
                        PartitionReadError::Device {
                            lba: inner_lba,
                            absolute_lba,
                            error: TestError::Transport,
                        } => {
                            assert_eq!(inner_lba, sector);
                            assert_eq!(absolute_lba, PARTITION_FIRST + sector);
                        }
                        other => panic!("unexpected partition error: {:?}", other),
                    }
                }
                other => panic!("unexpected read error: {:?}", other),
            }
        }
        other => panic!("unexpected file error: {:?}", other),
    }
}

#[test]
fn failed_lookups_never_read_file_content_or_unrelated_directories() {
    let (mut view, volume, reads) = nested_path_fixture(Kind::Fat12);
    let mut table = table_for(&mut view, volume);
    let content_clusters = [61u32, 63, 64, 65, 67];
    let unrelated_dirs = [62u32, 66];

    reads.borrow_mut().clear();
    assert_eq!(
        table
            .resolve_path("/SUBDIR/MISSING.TXT")
            .expect_err("missing nested file"),
        PathError::NotFound { component: 1 }
    );
    assert!(reads_cluster(&reads, Kind::Fat12, 60));
    for cluster in content_clusters.into_iter().chain(unrelated_dirs) {
        assert!(!reads_cluster(&reads, Kind::Fat12, cluster));
    }

    reads.borrow_mut().clear();
    assert_eq!(
        table
            .resolve_path("/ROOT.BIN/CHILD.TXT")
            .expect_err("file as directory"),
        PathError::NotDirectory { component: 0 }
    );
    assert!(data_read_lbas(&reads, Kind::Fat12).is_empty());

    reads.borrow_mut().clear();
    assert_eq!(
        table
            .resolve_path("/SUBDIR/INNER.TXT/CHILD.TXT")
            .expect_err("nested file as directory"),
        PathError::NotDirectory { component: 1 }
    );
    assert!(reads_cluster(&reads, Kind::Fat12, 60));
    assert!(!reads_cluster(&reads, Kind::Fat12, 61));

    for path in ["/SUBDIR", "/SUBDIR/NEST", "/"] {
        reads.borrow_mut().clear();
        assert_eq!(
            table.open_file_path(path).err(),
            Some(PathError::IsDirectory),
            "{}",
            path
        );
        for cluster in content_clusters {
            assert!(!reads_cluster(&reads, Kind::Fat12, cluster));
        }
    }
    assert!(reads.borrow().is_empty());

    for name in ["/NOVA", "/GONE.TXT", "/MISSING.TXT"] {
        reads.borrow_mut().clear();
        assert_eq!(
            table
                .resolve_path(name)
                .expect_err("missing or skipped entry"),
            PathError::NotFound { component: 0 },
            "{}",
            name
        );
        assert!(data_read_lbas(&reads, Kind::Fat12).is_empty());
    }
}

#[test]
fn lookup_stops_at_first_match_without_reading_later_directory_sectors() {
    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let mut root_slots = vec![make_entry(b"SUBDIR     ", ATTR_DIRECTORY, 60, 0)];
        root_slots.extend((1..16).map(|_| deleted_slot()));
        let entries = [(60, chain_end(kind))];
        let (mut view, volume, reads) = file_fixture(kind, &root_slots, &entries, &[]);
        let mut table = table_for(&mut view, volume);
        reads.borrow_mut().clear();
        let resolved = table.resolve_path("/SUBDIR").expect("first root entry");
        assert_eq!(
            resolved.entry().expect("entry").name().raw(),
            b"SUBDIR     "
        );
        if kind == Kind::Fat32 {
            assert!(reads_cluster(&reads, kind, 2));
            assert!(!reads_cluster(&reads, kind, 3));
            assert!(!reads_cluster(&reads, kind, 4));
            assert!(!reads_cluster(&reads, kind, 60));
        } else {
            let (first_root, _) = layout(kind);
            assert_eq!(reads.borrow().as_slice(), &[PARTITION_FIRST + first_root]);
        }

        let mut first_slots = vec![make_entry(b"FILE    TXT", ATTR_ARCHIVE, 62, 4)];
        first_slots.extend((1..16).map(|_| deleted_slot()));
        let first_bytes = slots_bytes(&first_slots);
        let second_bytes = slots_bytes(&[make_entry(b"BADATTR TXT", 0xc0, 0, 0)]);
        let content = b"data";
        let root = [make_entry(b"DIR        ", ATTR_DIRECTORY, 60, 0)];
        let entries = [(60, 61), (61, chain_end(kind)), (62, chain_end(kind))];
        let clusters: Vec<(u32, &[u8])> =
            vec![(60, &first_bytes), (61, &second_bytes), (62, content)];
        let (mut view, volume, reads) = file_fixture(kind, &root, &entries, &clusters);
        let mut table = table_for(&mut view, volume);
        reads.borrow_mut().clear();
        let resolved = table
            .resolve_path("/DIR/FILE.TXT")
            .expect("match in first directory cluster");
        assert_eq!(
            resolved.entry().expect("entry").name().raw(),
            b"FILE    TXT"
        );
        assert!(reads_cluster(&reads, kind, 60));
        assert!(!reads_cluster(&reads, kind, 61));
        assert!(!reads_cluster(&reads, kind, 62));
    }
}

#[test]
fn resolves_entries_in_a_multi_cluster_fat32_root_and_stops_early() {
    let full_first = vec![deleted_slot(); 16];
    let image = file_image(Kind::Fat32, &full_first, &[], &[]);
    let mut data = (*image).clone();
    write_entry(
        &mut data,
        PARTITION_FIRST as usize * SECTOR,
        cluster_sector(Kind::Fat32, 3),
        0,
        &make_entry(b"FILE    TXT", ATTR_ARCHIVE, 60, 4),
    );
    let (mut view, volume, reads) = fixture_from(Kind::Fat32, Arc::new(data), None);
    let mut table = table_for(&mut view, volume);
    reads.borrow_mut().clear();
    let resolved = table
        .resolve_path("/FILE.TXT")
        .expect("second root cluster");
    assert_eq!(
        resolved.entry().expect("entry").name().raw(),
        b"FILE    TXT"
    );
    assert!(reads_cluster(&reads, Kind::Fat32, 2));
    assert!(reads_cluster(&reads, Kind::Fat32, 3));
    assert!(!reads_cluster(&reads, Kind::Fat32, 4));
    assert!(!reads_cluster(&reads, Kind::Fat32, 60));
}

#[test]
fn reads_fragmented_files_with_extra_clusters_through_resolved_paths() {
    let content = pattern(11, 1100);
    let mut tail = vec![0xdd; SECTOR];
    tail[..1100 - 1024].copy_from_slice(&content[1024..]);
    let extra = vec![0xcc; SECTOR];

    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let slots = [make_entry(b"FRAG    BIN", ATTR_ARCHIVE, 60, 1100)];
        let clusters: Vec<(u32, &[u8])> = vec![
            (60, &content[..512]),
            (75, &content[512..1024]),
            (61, &tail),
            (90, &extra),
        ];
        let entries = [(60, 75), (75, 61), (61, 90), (90, chain_end(kind))];
        let (mut view, volume, reads) = file_fixture(kind, &slots, &entries, &clusters);
        let mut table = table_for(&mut view, volume);
        reads.borrow_mut().clear();
        {
            let mut reader = table
                .open_file_path("/FRAG.BIN")
                .expect("open fragmented file");
            let (data, chain) = read_reader(&mut reader, 300);
            assert_eq!(data, content);
            assert_eq!(chain, 4);
        }
        for cluster in [60u32, 75, 61] {
            assert!(reads_cluster(&reads, kind, cluster));
        }
        assert!(!reads_cluster(&reads, kind, 90));
    }
}

#[test]
fn reports_path_error_descriptions() {
    assert_eq!(PathSyntaxError::Empty.description(), "the path is empty");
    assert_eq!(
        PathSyntaxError::RelativePath.description(),
        "the path must start with a separator"
    );
    assert_eq!(
        PathSyntaxError::DotComponent.description(),
        "the path contains a dot component"
    );
    assert_eq!(
        PathSyntaxError::DotDotComponent.description(),
        "the path contains a dot-dot component"
    );
    assert_eq!(
        PathSyntaxError::Nul.description(),
        "the path contains a NUL character"
    );
    assert_eq!(
        PathSyntaxError::InvalidUtf16 { index: 1 }.description(),
        "the UTF-16 path contains an unpaired surrogate"
    );
    assert_eq!(
        PathError::<TestError>::InvalidPath {
            kind: PathSyntaxError::Empty
        }
        .description(),
        "the path is invalid"
    );
    assert_eq!(
        PathError::<TestError>::PathTooLong { length: 2, max: 1 }.description(),
        "the path is longer than the supported limit"
    );
    assert_eq!(
        PathError::<TestError>::ComponentTooLong {
            component: 0,
            units: 2,
            max: 1
        }
        .description(),
        "a path component is longer than the FAT long-name limit"
    );
    assert_eq!(
        PathError::<TestError>::TooManyComponents { max: 1 }.description(),
        "the path has more components than supported"
    );
    assert_eq!(
        PathError::<TestError>::NotFound { component: 0 }.description(),
        "a path component was not found"
    );
    assert_eq!(
        PathError::<TestError>::NotDirectory { component: 0 }.description(),
        "a path component that must be a directory is not a directory"
    );
    assert_eq!(
        PathError::<TestError>::IsDirectory.description(),
        "a regular file was requested but the path names a directory"
    );
    assert_eq!(
        PathError::<TestError>::DirectoryWithoutCluster { component: 0 }.description(),
        "a resolved directory has no data cluster"
    );
    assert_eq!(
        PathError::<TestError>::Directory {
            component: 0,
            error: DirectoryError::ArithmeticOverflow,
        }
        .description(),
        "a directory could not be read while resolving the path"
    );
    assert_eq!(
        PathError::<TestError>::File(FileError::IsDirectory).description(),
        "the resolved file could not be opened"
    );
}

fn read_mount_all(mount: &mut ReadOnlyFatMount<Disk>, handle: FileHandle) -> Vec<u8> {
    let mut buffer = [0u8; 256];
    let mut data = Vec::new();

    loop {
        let count = mount.read(handle, &mut buffer).expect("mount read");

        if count == 0 {
            break;
        }

        assert!(count <= buffer.len());
        data.extend_from_slice(&buffer[..count]);
    }

    data
}

#[test]
fn mount_opens_reads_and_closes_files_in_all_variants() {
    let content = pattern(5, 13);

    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let slots = [make_entry(b"FILE    TXT", ATTR_ARCHIVE, 60, 13)];
        let entries = [(60, chain_end(kind))];
        let clusters: Vec<(u32, &[u8])> = vec![(60, &content)];
        let (view, _volume, reads) = file_fixture(kind, &slots, &entries, &clusters);
        let mut mount = ReadOnlyFatMount::new(view).expect("mount");
        let expected_variant = match kind {
            Kind::Fat12 => nova_storage::fat::FatVariant::Fat12,
            Kind::Fat16 => nova_storage::fat::FatVariant::Fat16,
            Kind::Fat32 => nova_storage::fat::FatVariant::Fat32,
        };
        assert_eq!(mount.volume().variant(), expected_variant);
        assert_eq!(mount.open_file_count(), 0);
        reads.borrow_mut().clear();

        let handle = mount.open_path("/FILE.TXT").expect("open file");
        assert_eq!(mount.open_file_count(), 1);
        assert_eq!(mount.file_size(handle).expect("size"), 13);
        assert_eq!(mount.file_offset(handle).expect("offset"), 0);
        assert!(!reads_cluster(&reads, kind, 60));

        let mut out = [0u8; 64];
        assert_eq!(mount.read(handle, &mut out).expect("read"), 13);
        assert_eq!(&out[..13], &content[..]);
        assert_eq!(mount.file_offset(handle).expect("offset"), 13);
        assert_eq!(mount.read(handle, &mut out).expect("end of file"), 0);
        assert_eq!(mount.file_offset(handle).expect("offset"), 13);
        assert!(reads_cluster(&reads, kind, 60));

        mount.close(handle).expect("close");
        assert_eq!(mount.open_file_count(), 0);
        assert_eq!(mount.read(handle, &mut out), Err(MountError::StaleHandle));
        assert_eq!(mount.close(handle), Err(MountError::StaleHandle));
    }
}

#[test]
fn mount_resolves_nested_long_and_utf16_paths() {
    let inner_content = pattern(3, 5);
    let deep_content = pattern(9, 600);

    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let (view, _volume, _reads) = nested_path_fixture(kind);
        let mut mount = ReadOnlyFatMount::new(view).expect("mount");

        let handle = mount
            .open_path("/SUBDIR/Rocket 🚀 Launch.bin")
            .expect("open long name");
        assert_eq!(mount.file_size(handle).expect("size"), 5);
        assert_eq!(read_mount_all(&mut mount, handle), inner_content);
        mount.close(handle).expect("close");

        let handle = mount
            .open_path("/SUBDIR/NEST/DEEP.TXT")
            .expect("open nested path");
        assert_eq!(mount.file_size(handle).expect("size"), 600);
        assert_eq!(read_mount_all(&mut mount, handle), deep_content);
        assert_eq!(mount.file_offset(handle).expect("offset"), 600);
        mount.close(handle).expect("close");

        let utf16_path = utf16_units("/SUBDIR/NEST/DEEP.TXT");
        let handle = mount
            .open_path_utf16(&utf16_path)
            .expect("open UTF-16 path");
        assert_eq!(read_mount_all(&mut mount, handle), deep_content);
        mount.close(handle).expect("close");
        assert_eq!(mount.open_file_count(), 0);
    }
}

#[test]
fn mount_interleaves_handles_with_independent_offsets() {
    let alpha = pattern(1, 10);
    let beta = pattern(2, 700);
    let slots = [
        make_entry(b"ALPHA   BIN", ATTR_ARCHIVE, 60, 10),
        make_entry(b"BETA    BIN", ATTR_ARCHIVE, 61, 700),
    ];
    let entries = [(60, 0xfff), (61, 62), (62, 0xfff)];
    let clusters: Vec<(u32, &[u8])> = vec![(60, &alpha), (61, &beta[..512]), (62, &beta[512..])];
    let (view, _volume, _reads) = file_fixture(Kind::Fat12, &slots, &entries, &clusters);
    let mut mount = ReadOnlyFatMount::new(view).expect("mount");

    let a = mount.open_path("/ALPHA.BIN").expect("open alpha");
    let b = mount.open_path("/BETA.BIN").expect("open beta");
    let c = mount.open_path("/ALPHA.BIN").expect("open alpha again");
    assert_eq!(mount.open_file_count(), 3);

    let mut out = [0u8; 1024];
    assert_eq!(mount.read(a, &mut out[..4]).expect("alpha first"), 4);
    assert_eq!(&out[..4], &alpha[..4]);
    assert_eq!(mount.file_offset(a).expect("alpha offset"), 4);
    assert_eq!(mount.file_offset(b).expect("beta offset"), 0);

    assert_eq!(mount.read(b, &mut out).expect("beta first"), 512);
    assert_eq!(&out[..512], &beta[..512]);
    assert_eq!(mount.file_offset(b).expect("beta offset"), 512);
    assert_eq!(mount.read(a, &mut out[..6]).expect("alpha rest"), 6);
    assert_eq!(&out[..6], &alpha[4..]);
    assert_eq!(mount.read(b, &mut out).expect("beta rest"), 188);
    assert_eq!(&out[..188], &beta[512..]);
    assert_eq!(mount.file_offset(b).expect("beta offset"), 700);
    assert_eq!(mount.read(b, &mut out).expect("beta eof"), 0);
    assert_eq!(mount.read(c, &mut out[..10]).expect("third handle"), 10);
    assert_eq!(&out[..10], &alpha[..]);

    mount.close(a).expect("close alpha");
    assert_eq!(mount.open_file_count(), 2);
    assert_eq!(mount.read(b, &mut out).expect("beta eof after alpha"), 0);
    mount.close(b).expect("close beta");
    mount.close(c).expect("close third");
    assert_eq!(mount.open_file_count(), 0);
}

#[test]
fn mount_reads_zero_length_files_and_empty_output() {
    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let slots = [
            make_entry(b"EMPTY   BIN", ATTR_ARCHIVE, 0, 0),
            make_entry(b"ZERO    BIN", ATTR_ARCHIVE, 60, 0),
        ];
        let entries = [(60, chain_end(kind))];
        let (view, _volume, reads) = file_fixture(kind, &slots, &entries, &[]);
        let mut mount = ReadOnlyFatMount::new(view).expect("mount");
        reads.borrow_mut().clear();

        for path in ["/EMPTY.BIN", "/ZERO.BIN"] {
            let handle = mount.open_path(path).expect("open empty file");
            assert_eq!(mount.file_size(handle).expect("size"), 0);
            assert_eq!(mount.read(handle, &mut [0u8; 8]).expect("read"), 0);
            assert_eq!(mount.file_offset(handle).expect("offset"), 0);
            mount.close(handle).expect("close");
        }
        assert!(!reads_cluster(&reads, kind, 60));
        if kind != Kind::Fat32 {
            assert!(data_read_lbas(&reads, kind).is_empty());
        }
    }
}

#[test]
fn mount_reads_fragmented_files_in_sector_bounded_calls() {
    let content = pattern(11, 1100);
    let mut tail = vec![0xdd; SECTOR];
    tail[..1100 - 1024].copy_from_slice(&content[1024..]);
    let extra = vec![0xcc; SECTOR];

    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let slots = [make_entry(b"FRAG    BIN", ATTR_ARCHIVE, 60, 1100)];
        let entries = [(60, 75), (75, 61), (61, 90), (90, chain_end(kind))];
        let clusters: Vec<(u32, &[u8])> = vec![
            (60, &content[..512]),
            (75, &content[512..1024]),
            (61, &tail),
            (90, &extra),
        ];
        let (view, _volume, reads) = file_fixture(kind, &slots, &entries, &clusters);
        let mut mount = ReadOnlyFatMount::new(view).expect("mount");
        reads.borrow_mut().clear();
        let handle = mount.open_path("/FRAG.BIN").expect("open fragmented");

        let mut out = [0u8; 1024];
        let mut data = Vec::new();
        assert_eq!(mount.read(handle, &mut out).expect("first"), 512);
        data.extend_from_slice(&out[..512]);
        assert_eq!(mount.read(handle, &mut out).expect("second"), 512);
        data.extend_from_slice(&out[..512]);
        assert_eq!(mount.read(handle, &mut out).expect("third"), 76);
        data.extend_from_slice(&out[..76]);
        assert_eq!(mount.read(handle, &mut out).expect("eof"), 0);
        assert_eq!(data, content);
        assert_eq!(mount.file_offset(handle).expect("offset"), 1100);
        assert_eq!(mount.read(handle, &mut []).expect("empty output"), 0);

        for cluster in [60u32, 75, 61] {
            assert!(reads_cluster(&reads, kind, cluster));
        }
        assert!(!reads_cluster(&reads, kind, 90));
        assert!(!reads_cluster(&reads, kind, 90));
        mount.close(handle).expect("close");
    }
}

#[test]
fn mount_rejects_directories_missing_and_invalid_paths_without_changes() {
    let content = pattern(4, 4);
    let dir_bytes = slots_bytes(&[
        make_entry(b".          ", ATTR_DIRECTORY, 70, 0),
        make_entry(b"..         ", ATTR_DIRECTORY, 0, 0),
        make_entry(b"CHILD   TXT", ATTR_ARCHIVE, 60, 4),
    ]);
    let slots = [
        make_entry(b"FILE    TXT", ATTR_ARCHIVE, 60, 4),
        make_entry(b"DIR        ", ATTR_DIRECTORY, 70, 0),
    ];
    let entries = [(60, 0xfff), (70, 0xfff)];
    let clusters: Vec<(u32, &[u8])> = vec![(60, &content), (70, &dir_bytes)];
    let (view, _volume, reads) = file_fixture(Kind::Fat12, &slots, &entries, &clusters);
    let mut mount = ReadOnlyFatMount::new(view).expect("mount");
    let live = mount.open_path("/FILE.TXT").expect("open live file");
    reads.borrow_mut().clear();

    assert_eq!(
        mount.open_path("/"),
        Err(MountError::Path(PathError::IsDirectory))
    );
    assert_eq!(
        mount.open_path("/DIR"),
        Err(MountError::Path(PathError::IsDirectory))
    );
    assert_eq!(
        mount.open_path("/DIR/"),
        Err(MountError::Path(PathError::IsDirectory))
    );
    assert_eq!(
        mount.open_path("/MISSING.TXT"),
        Err(MountError::Path(PathError::NotFound { component: 0 }))
    );
    assert_eq!(
        mount.open_path("FILE.TXT"),
        Err(MountError::Path(PathError::InvalidPath {
            kind: PathSyntaxError::RelativePath
        }))
    );
    let bad_utf16 = [u16::from(b'/'), 0xd800];
    assert_eq!(
        mount.open_path_utf16(&bad_utf16),
        Err(MountError::Path(PathError::InvalidPath {
            kind: PathSyntaxError::InvalidUtf16 { index: 1 }
        }))
    );

    assert_eq!(mount.open_file_count(), 1);
    assert_eq!(mount.file_offset(live).expect("offset"), 0);
    assert!(data_read_lbas(&reads, Kind::Fat12).is_empty());
    assert_eq!(mount.read(live, &mut [0u8; 4]).expect("live read"), 4);
    mount.close(live).expect("close live");
}

#[test]
fn mount_handle_table_full_and_failed_open_keep_slots_unchanged() {
    let content = pattern(6, 4);
    let slots = [make_entry(b"FILE    TXT", ATTR_ARCHIVE, 60, 4)];
    let entries = [(60, 0xfff)];
    let clusters: Vec<(u32, &[u8])> = vec![(60, &content)];
    let (view, _volume, _reads) = file_fixture(Kind::Fat12, &slots, &entries, &clusters);
    let mut mount = ReadOnlyFatMount::new(view).expect("mount");

    let mut handles = Vec::new();

    for _ in 0..MAX_OPEN_FILES {
        handles.push(mount.open_path("/FILE.TXT").expect("open file"));
    }

    assert_eq!(mount.open_file_count(), MAX_OPEN_FILES);
    assert_eq!(
        mount.open_path("/FILE.TXT"),
        Err(MountError::HandleTableFull)
    );
    assert_eq!(
        mount.open_path("/MISSING.TXT"),
        Err(MountError::HandleTableFull)
    );
    assert_eq!(mount.open_file_count(), MAX_OPEN_FILES);

    let closed = handles.pop().expect("one handle");
    mount.close(closed).expect("close one");
    assert_eq!(mount.open_file_count(), MAX_OPEN_FILES - 1);
    assert_eq!(
        mount.open_path("/MISSING.TXT"),
        Err(MountError::Path(PathError::NotFound { component: 0 }))
    );
    assert_eq!(
        mount.open_path("/"),
        Err(MountError::Path(PathError::IsDirectory))
    );
    assert_eq!(mount.open_file_count(), MAX_OPEN_FILES - 1);

    let replacement = mount.open_path("/FILE.TXT").expect("reopen free slot");
    assert_eq!(mount.open_file_count(), MAX_OPEN_FILES);
    assert_eq!(mount.close(closed), Err(MountError::StaleHandle));
    assert_eq!(
        mount.open_path("/FILE.TXT"),
        Err(MountError::HandleTableFull)
    );

    for handle in handles {
        mount.close(handle).expect("close handle");
    }
    mount.close(replacement).expect("close replacement");
    assert_eq!(mount.open_file_count(), 0);
}

#[test]
fn mount_rejects_invalid_and_stale_handles() {
    let content = pattern(7, 4);
    let slots = [make_entry(b"FILE    TXT", ATTR_ARCHIVE, 60, 4)];
    let entries = [(60, 0xfff)];
    let clusters: Vec<(u32, &[u8])> = vec![(60, &content)];
    let (view, _volume, _reads) = file_fixture(Kind::Fat12, &slots, &entries, &clusters);
    let mut mount = ReadOnlyFatMount::new(view).expect("mount");
    let first = mount.open_path("/FILE.TXT").expect("open file");

    let invalid = FileHandle::from_parts(MAX_OPEN_FILES as u8, 1);
    assert_eq!(
        mount.read(invalid, &mut [0u8; 4]),
        Err(MountError::InvalidHandle)
    );
    assert_eq!(mount.close(invalid), Err(MountError::InvalidHandle));
    assert_eq!(mount.file_offset(invalid), Err(MountError::InvalidHandle));
    assert_eq!(mount.file_size(invalid), Err(MountError::InvalidHandle));
    assert_eq!(
        mount.close(FileHandle::from_parts(255, 1)),
        Err(MountError::InvalidHandle)
    );
    assert_eq!(
        mount.read(FileHandle::from_parts(0, 0), &mut [0u8; 4]),
        Err(MountError::StaleHandle)
    );

    mount.close(first).expect("close first");
    assert_eq!(
        mount.read(first, &mut [0u8; 4]),
        Err(MountError::StaleHandle)
    );
    assert_eq!(mount.close(first), Err(MountError::StaleHandle));
    assert_eq!(mount.file_offset(first), Err(MountError::StaleHandle));

    let second = mount.open_path("/FILE.TXT").expect("reopen");
    assert_ne!(first, second);
    assert_eq!(
        mount.read(first, &mut [0u8; 4]),
        Err(MountError::StaleHandle)
    );
    let third = mount.open_path("/FILE.TXT").expect("third");
    let fourth = mount.open_path("/FILE.TXT").expect("fourth");
    assert_eq!(mount.open_file_count(), 3);
    assert_eq!(mount.read(second, &mut [0u8; 4]).expect("read second"), 4);
    mount.close(second).expect("close second");
    mount.close(third).expect("close third");
    mount.close(fourth).expect("close fourth");
    assert_eq!(mount.open_file_count(), 0);
}

#[test]
fn mount_failed_lookup_reads_no_file_content() {
    let (view, _volume, reads) = nested_path_fixture(Kind::Fat12);
    let mut mount = ReadOnlyFatMount::new(view).expect("mount");
    reads.borrow_mut().clear();

    assert_eq!(
        mount.open_path("/SUBDIR/MISSING.TXT"),
        Err(MountError::Path(PathError::NotFound { component: 1 }))
    );
    assert!(reads_cluster(&reads, Kind::Fat12, 60));
    for cluster in [61u32, 62, 63, 64, 65, 66, 67] {
        assert!(!reads_cluster(&reads, Kind::Fat12, cluster));
    }
    assert_eq!(mount.open_file_count(), 0);

    reads.borrow_mut().clear();
    for path in ["/", "/SUBDIR", "/SUBDIR/NEST"] {
        assert_eq!(
            mount.open_path(path),
            Err(MountError::Path(PathError::IsDirectory)),
            "{}",
            path
        );
        for cluster in [61u32, 62, 63, 64, 65, 66, 67] {
            assert!(!reads_cluster(&reads, Kind::Fat12, cluster));
        }
    }
    assert_eq!(mount.open_file_count(), 0);
}

#[test]
fn mount_open_rejects_bad_chains_before_data_reads_or_handles() {
    for kind in [Kind::Fat12, Kind::Fat16, Kind::Fat32] {
        let bad_value = match kind {
            Kind::Fat12 => 0xff7u32,
            Kind::Fat16 => 0xfff7u32,
            Kind::Fat32 => 0x0fff_fff7u32,
        };
        let slots = [make_entry(b"BADCHAINBIN", ATTR_ARCHIVE, 18, 600)];
        let (view, _volume, reads) = file_fixture(kind, &slots, &[], &[]);
        let mut mount = ReadOnlyFatMount::new(view).expect("mount");
        reads.borrow_mut().clear();

        assert_eq!(
            mount.open_path("/BADCHAIN.BIN"),
            Err(MountError::File(FileError::Chain(ChainError::BadCluster {
                cluster: 19,
                value: bad_value,
            })))
        );
        assert_eq!(mount.open_file_count(), 0);
        assert!(!reads_cluster(&reads, kind, 18));
        assert!(!reads_cluster(&reads, kind, 19));
    }
}

#[test]
fn mount_read_failure_preserves_context_and_offset() {
    let content = pattern(12, 1100);
    let entries = [(60, 75), (75, 61), (61, 0xfff)];
    let mut tail = vec![0xdd; SECTOR];
    tail[..1100 - 1024].copy_from_slice(&content[1024..]);
    let slots = [make_entry(b"FRAG    BIN", ATTR_ARCHIVE, 60, 1100)];
    let clusters: Vec<(u32, &[u8])> = vec![
        (60, &content[..512]),
        (75, &content[512..1024]),
        (61, &tail),
    ];
    let fail_lba = cluster_read_lba(Kind::Fat12, 75);
    let data = file_image(Kind::Fat12, &slots, &entries, &clusters);
    let (view, _volume, _reads) = fixture_from(Kind::Fat12, data, Some(fail_lba));
    let mut mount = ReadOnlyFatMount::new(view).expect("mount");
    let handle = mount.open_path("/FRAG.BIN").expect("open file");

    let mut first = [0u8; 512];
    assert_eq!(mount.read(handle, &mut first).expect("first sector"), 512);
    assert_eq!(&first[..], &content[..512]);
    assert_eq!(mount.file_offset(handle).expect("offset"), 512);

    let mut failed = [0xaau8; 512];
    let error = mount
        .read(handle, &mut failed)
        .expect_err("second sector fails");

    match error {
        MountError::File(FileError::Read { sector, error }) => {
            assert_eq!(sector, cluster_sector(Kind::Fat12, 75));
            match error {
                ReadError::Device { lba, error } => {
                    assert_eq!(lba, sector);
                    match error {
                        PartitionReadError::Device {
                            lba: inner_lba,
                            absolute_lba,
                            error: TestError::Transport,
                        } => {
                            assert_eq!(inner_lba, sector);
                            assert_eq!(absolute_lba, PARTITION_FIRST + sector);
                        }
                        other => panic!("unexpected partition error: {:?}", other),
                    }
                }
                other => panic!("unexpected read error: {:?}", other),
            }
        }
        other => panic!("unexpected mount error: {:?}", other),
    }

    assert!(failed.iter().all(|byte| *byte == 0xaa));
    assert_eq!(mount.file_offset(handle).expect("offset"), 512);
    assert!(mount.read(handle, &mut failed).is_err());
    assert_eq!(mount.file_offset(handle).expect("offset"), 512);
    mount.close(handle).expect("close");
}

struct MutableDisk {
    data: Rc<RefCell<Vec<u8>>>,
    geometry: Geometry,
}

impl BlockDevice for MutableDisk {
    type Error = TestError;

    fn geometry(&self) -> Geometry {
        self.geometry
    }

    fn read_block(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), Self::Error> {
        if buffer.len() != SECTOR || lba >= self.geometry.block_count() {
            return Err(TestError::Transport);
        }

        let data = self.data.borrow();
        let start = lba as usize * SECTOR;
        buffer.copy_from_slice(&data[start..start + SECTOR]);
        Ok(())
    }
}

fn mutable_mount_fixture(
    kind: Kind,
    data: Arc<Vec<u8>>,
) -> (ReadOnlyFatMount<MutableDisk>, Rc<RefCell<Vec<u8>>>) {
    let spec = spec(kind);
    let total_blocks = PARTITION_FIRST + u64::from(spec.total_sectors) + 34;
    let geometry = Geometry::new(SECTOR, total_blocks, 512, 1).expect("test geometry");
    let shared = Rc::new(RefCell::new((*data).clone()));
    let disk = MutableDisk {
        data: Rc::clone(&shared),
        geometry,
    };
    let mut reader = BlockReader::new(disk);
    let mut partitions = PartitionList::new();
    let info = gpt::parse(&mut reader, &mut partitions).expect("test GPT");
    assert_eq!(info.partition_count, 1);
    let entry = *partitions.get(0).expect("partition");
    let disk = reader.into_inner();
    let view = PartitionView::new(disk, &entry).expect("partition view");
    let mount = ReadOnlyFatMount::new(view).expect("mount");
    (mount, shared)
}

fn overwrite_fat12_entry(data: &mut [u8], index: u32, value: u32) {
    let spec = spec(Kind::Fat12);
    let table_start = PARTITION_FIRST as usize * SECTOR + spec.fat_start as usize * SECTOR;
    let table_end = table_start + spec.fat_sectors as usize * SECTOR;
    set_fat12(&mut data[table_start..table_end], index, value);
}

#[test]
fn mount_read_revalidates_the_chain_on_every_call() {
    let content = pattern(17, 1024);
    let slots = [make_entry(b"TWO     BIN", ATTR_ARCHIVE, 60, 1024)];
    let entries = [(60, 61), (61, 0xfff)];
    let clusters: Vec<(u32, &[u8])> = vec![(60, &content[..512]), (61, &content[512..])];
    let data = file_image(Kind::Fat12, &slots, &entries, &clusters);
    let (mut mount, shared) = mutable_mount_fixture(Kind::Fat12, data);
    let handle = mount.open_path("/TWO.BIN").expect("open file");

    let mut first = [0u8; 100];
    assert_eq!(mount.read(handle, &mut first).expect("first read"), 100);
    assert_eq!(&first[..], &content[..100]);
    assert_eq!(mount.file_offset(handle).expect("offset"), 100);

    overwrite_fat12_entry(&mut shared.borrow_mut(), 60, 0xfff);

    let mut out = [0xaau8; 512];
    let error = mount.read(handle, &mut out).expect_err("corrupted chain");
    assert_eq!(
        error,
        MountError::File(FileError::ChainTooShort {
            required_clusters: 2,
            available_clusters: 1,
        })
    );
    assert!(out.iter().all(|byte| *byte == 0xaa));
    assert_eq!(mount.file_offset(handle).expect("offset"), 100);
    assert_eq!(mount.file_size(handle).expect("size"), 1024);
    mount.close(handle).expect("close");
}

#[test]
fn file_skip_advances_position_and_stops_at_eof() {
    let content = pattern(13, 1024);
    let slots = [make_entry(b"TWO     BIN", ATTR_ARCHIVE, 60, 1024)];
    let entries = [(60, 61), (61, 0xfff)];
    let clusters: Vec<(u32, &[u8])> = vec![(60, &content[..512]), (61, &content[512..])];
    let (mut view, volume, reads) = file_fixture(Kind::Fat12, &slots, &entries, &clusters);
    let mut table = table_for(&mut view, volume);
    reads.borrow_mut().clear();
    let mut reader = table.open_file_path("/TWO.BIN").expect("open file");

    assert_eq!(reader.skip(0).expect("zero skip"), 0);
    assert_eq!(reader.position(), 0);
    assert_eq!(reader.skip(600).expect("skip across cluster"), 600);
    assert_eq!(reader.position(), 600);
    assert_eq!(reader.remaining(), 424);

    let mut out = vec![0u8; 424];
    assert_eq!(reader.read(&mut out).expect("read rest"), 424);
    assert_eq!(out, content[600..]);
    assert_eq!(reader.position(), 1024);
    assert_eq!(reader.remaining(), 0);
    assert_eq!(reader.skip(10).expect("skip at eof"), 0);
    assert_eq!(reader.skip(u64::MAX).expect("bounded skip"), 0);
}

#[test]
fn mount_reports_descriptions_and_bounds() {
    let slots = [make_entry(b"FILE    TXT", ATTR_ARCHIVE, 60, 4)];
    let entries = [(60, 0xfff)];
    let content = pattern(8, 4);
    let clusters: Vec<(u32, &[u8])> = vec![(60, &content)];
    let (view, _volume, _reads) = file_fixture(Kind::Fat12, &slots, &entries, &clusters);
    let mount = ReadOnlyFatMount::new(view).expect("mount");

    assert_eq!(MAX_OPEN_FILES, 8);
    assert_eq!(mount.open_file_count(), 0);
    assert_eq!(
        mount.volume().variant(),
        nova_storage::fat::FatVariant::Fat12
    );
    assert_eq!(
        MountError::<TestError>::Table(FatTableError::ArithmeticOverflow).description(),
        "the validated volume could not be opened as a FAT table"
    );
    assert_eq!(
        MountError::<TestError>::Path(PathError::IsDirectory).description(),
        "the path could not be resolved or opened"
    );
    assert_eq!(
        MountError::<TestError>::File(FileError::IsDirectory).description(),
        "the file operation failed"
    );
    assert_eq!(
        MountError::<TestError>::HandleTableFull.description(),
        "the mount handle table is full"
    );
    assert_eq!(
        MountError::<TestError>::InvalidHandle.description(),
        "the file handle is not valid"
    );
    assert_eq!(
        MountError::<TestError>::StaleHandle.description(),
        "the file handle is closed or was replaced"
    );
    assert_eq!(
        MountError::<TestError>::ArithmeticOverflow.description(),
        "a file offset or length calculation overflowed"
    );
}
