extern crate std;

use super::*;
use nova_storage::gpt::{self, PartitionList};
use nova_storage::{BlockReader, Geometry};
use std::cell::RefCell;
use std::rc::Rc;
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
            set_fat32(&mut second, 65_526, 0x0fff_ffff);
        }
    }

    let first_start = volume_start + spec.fat_start as usize * SECTOR;
    let second_start = first_start + table_bytes;
    data[first_start..first_start + table_bytes].copy_from_slice(&first);
    data[second_start..second_start + table_bytes].copy_from_slice(&second);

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

fn fixture(
    kind: Kind,
    fail_at: Option<u64>,
) -> (PartitionView<Disk>, FatVolume, Rc<RefCell<Vec<u64>>>) {
    let spec = spec(kind);
    let total_blocks = PARTITION_FIRST + u64::from(spec.total_sectors) + 34;
    let (disk, reads) = Disk::new(image(kind), total_blocks, fail_at);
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

fn open(kind: Kind) -> (PartitionView<Disk>, FatVolume, Rc<RefCell<Vec<u64>>>) {
    fixture(kind, None)
}

fn table_for(view: &mut PartitionView<Disk>, volume: FatVolume) -> FatTable<'_, Disk> {
    FatTable::new(view, volume).expect("FAT table")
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
}
