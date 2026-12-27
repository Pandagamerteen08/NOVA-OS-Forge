# Read-Only FAT12, FAT16 and FAT32 Validation

**Status:** The metadata layer is complete, host-tested, QEMU-verified and
CI-verified. It validates the metadata of one FAT volume through the existing
bounded partition view. It does not read a FAT table, traverse a chain,
enumerate a directory, access a file or mount the volume. The separate
read-only table and chain layer is documented in
[FAT-TABLE-AND-CHAINS](../filesystems/FAT-TABLE-AND-CHAINS.md). A read-only
mount boundary with bounded file handles now exists above the validated layers;
see [FAT-MOUNT](../filesystems/FAT-MOUNT.md). This validator layer has no write
path; a separate bounded FAT32 writer exists in the storage service and is
assessed for crash consistency in section 15 below.
**Last reviewed:** 2026-12-22

## 1. Purpose and scope

`nova_storage::fat` reads and validates the boot sector of a FAT12, FAT16 or
FAT32 volume, calculates its geometry and returns a `FatVolume` only when the
whole declared layout is consistent and inside the partition.

This is filesystem **metadata validation**, not a filesystem implementation:

- no mount or volume handle;
- no directory traversal or directory-entry parsing;
- no file opening, reading, writing, creation or deletion;
- no cluster-chain traversal in this layer;
- no FAT-table reads in this layer;
- no FAT mirroring, repair, recovery or formatting;
- no write trait, no block-write command and no modification of any sector.

The result is a trustworthy input for the read-only `nova_filesystem::fat`
table layer and a later read-only directory milestone. It is not proof that a
volume contains a usable file tree.

## 2. Position in the storage stack

```text
ATA PIO transport (production storage service or block-test diagnostic)
  -> BlockReader over the physical device
  -> gpt::parse into a caller-owned PartitionList
  -> PartitionView for one validated entry
  -> fat::validate(&mut view)
  -> FatVolume (validated metadata)
  -> FatTable::new(&mut view, volume)      (nova-filesystem table layer)
  -> entry decoding and bounded chains
```

`fat::validate` accepts a `&mut PartitionView<D>`, never a raw disk or a plain
`BlockDevice`. The parser sees only partition-relative logical block addresses.
It wraps the view in a private adapter and a `BlockReader`, so the normal
request bounds, block-size, alignment and transfer rules still apply. The FAT
layer therefore cannot reach the protective MBR, GPT metadata, another
partition or the parent device tail.

A volume whose declared total-sector count is smaller than or equal to the
partition is accepted. A volume one sector larger than its partition is
rejected before any optional FAT32 metadata is read.

## 3. Specification basis and policy

The parser follows:

- *Microsoft Extensible Firmware Initiative FAT32 File System Specification*,
  fatgen103, revision 1.03, 2000-12-11;
- the *Microsoft FAT Specification*, 2005-08-31.

The policy choices below are deliberate and are enforced by code and tests.
They are conservative where the specifications allow latitude.

| Topic | Policy |
| --- | --- |
| FAT variant | Calculated from the data-cluster count only. No label, OEM name, type GUID or single BPB field is trusted. |
| FAT12 | Fewer than 4,085 data clusters. |
| FAT16 | 4,085 through 65,524 data clusters. |
| FAT32 | 65,525 or more data clusters. |
| FAT copies | `NumFATs` is 1 or 2. Other counts are rejected. |
| Cluster size | Power-of-two `SecPerClus` from 1 through 128, and at most 32 KiB. |
| Logical sector size | 512, 1024, 2048 or 4096 bytes, and exactly the partition view block size. |
| Media descriptor | `0xF0` or `0xF8` through `0xFF`. |
| Hidden sectors | Read but ignored; no partition-relative assumption depends on them. |
| Root entries | FAT12/FAT16: non-zero, and `RootEntCnt * 32` is a multiple of the sector size. FAT32: exactly zero. |
| Total sectors | Exactly one of the 16-bit and 32-bit fields is non-zero. FAT32 requires the 16-bit field to be zero. |
| FAT size | A non-zero 16-bit field selects a FAT12/FAT16 layout; bytes 36..51 are then extended boot parameters, not FAT32 fields. When the 16-bit field is zero, the 32-bit field must be non-zero and selects a FAT32 layout. |
| FAT32 version | 0.0 only. |
| FAT32 reserved bytes | BPB bytes 52 through 63 must be zero. |
| Extended flags | Bits 4 through 6 and 8 through 15 are reserved and must be zero. |
| Active FAT | Checked only when mirroring is disabled (bit 7 set). The selected index must be smaller than `NumFATs`. |
| FAT32 root cluster | Must be in `2..=cluster_count + 1`. |
| Optional metadata | A declared FSInfo or backup boot sector must be readable and valid. A corrupt declared structure rejects the whole volume; there is no reduced or "partially valid" status. An absent structure is reported as absent, not as checked. |
| Volume size | May be smaller than the partition. It may equal the partition. It may not exceed it. |

The BPB layout fields must agree with the calculated variant. A FAT32-layout
BPB with a FAT12 or FAT16 cluster count is rejected, as is a 16-bit-layout BPB
with a FAT32 cluster count.

## 4. Boot-sector and BPB fields

The parser reads partition-relative sector zero once into an aligned 4096-byte
buffer. It decodes fields explicitly, little-endian, from the first 512 bytes.
It does not use unsafe pointer casts or assume aligned input.

| Field | Offset | Size | Use |
| --- | ---: | ---: | --- |
| `BS_jmpBoot` | 0 | 3 | Not interpreted. |
| `BS_OEMName` | 3 | 8 | Not interpreted. |
| `BPB_BytsPerSec` | 11 | 2 | Must be 512, 1024, 2048 or 4096 and match the view. |
| `BPB_SecPerClus` | 13 | 1 | Power of two, non-zero, at most 128, cluster at most 32 KiB. |
| `BPB_RsvdSecCnt` | 14 | 2 | Non-zero; metadata starts at this sector. |
| `BPB_NumFATs` | 16 | 1 | 1 or 2. |
| `BPB_RootEntCnt` | 17 | 2 | FAT12/FAT16 root entries; zero on FAT32. |
| `BPB_TotSec16` | 19 | 2 | One total-sector form. |
| `BPB_Media` | 21 | 1 | `0xF0` or `0xF8..=0xFF`. |
| `BPB_FATSz16` | 22 | 2 | Non-zero selects a FAT12/FAT16 layout and gives its FAT size in sectors. |
| `BPB_SecPerTrk` | 24 | 2 | Not interpreted. |
| `BPB_NumHeads` | 26 | 2 | Not interpreted. |
| `BPB_HiddSec` | 28 | 4 | Ignored. |
| `BPB_TotSec32` | 32 | 4 | One total-sector form. |
| `BPB_FATSz32` | 36 | 4 | FAT32 FAT size in sectors; read only when `BPB_FATSz16` is zero. |
| `BPB_ExtFlags` | 40 | 2 | FAT32 mirroring and active-FAT selection. |
| `BPB_FSVer` | 42 | 2 | FAT32 only; must be zero. |
| `BPB_RootClus` | 44 | 4 | FAT32 root-directory cluster. |
| `BPB_FSInfo` | 48 | 2 | FAT32 FSInfo sector, or `0xFFFF` for absent. |
| `BPB_BkBootSec` | 50 | 2 | FAT32 backup boot sector, `0` or `0xFFFF` for absent. |
| Reserved bytes | 52 | 12 | FAT32 only; must all be zero. |
| Boot signature | 510 | 2 | Must be `0x55AA`. |

The FAT32 fields at offsets 36 through 51 are not interpreted for a
FAT12/FAT16 layout. There bytes 36 through 61 hold the extended boot
parameters: drive number (36), reserved byte (37), boot signature (38), volume
serial (39..42), label (43..53) and filesystem type (54..61). The parser ignores
these bytes for geometry; it reads the volume serial only for volume identity
and only when the boot signature is `0x29`.

The boot signature is checked before the BPB geometry. A BPB sector size that
differs from the partition view is rejected with both values. It is never
silently reinterpreted as another block size.

## 5. Checked geometry

All disk-derived arithmetic is checked `u64`. These are the exact calculations
and their validation order:

```text
RootDirSectors = (RootEntCnt * 32 + BytesPerSec - 1) / BytesPerSec
FirstFatSector = RsvdSecCnt
FirstRootDirSector = RsvdSecCnt + NumFATs * FATSz      (FAT12/FAT16 only)
FirstDataSector = RsvdSecCnt + NumFATs * FATSz + RootDirSectors
DataSec = TotSec - FirstDataSector
CountOfClusters = DataSec / SecPerClus
ClusterSizeBytes = BytesPerSec * SecPerClus
```

The parser rejects:

- a total-sector count larger than the partition view;
- a metadata region larger than the volume;
- a metadata region that consumes the whole volume;
- a zero data region or a data region smaller than one cluster;
- any checked addition, subtraction, multiplication or division overflow.

The division for `CountOfClusters` rounds down, as the specification defines;
a partial trailing cluster is not counted. The remainder is not used to relax
the FAT-capacity check.

The FAT variant is then calculated from `CountOfClusters`, and the BPB layout
must match it. Only after that check does the parser validate FAT32-only
fields and read optional metadata.

`FatVolume` reports the first FAT sector, fixed-root location where applicable,
first data sector, data-sector count, cluster count and cluster size. FAT12 and
FAT16 have a fixed root directory; FAT32 has a root cluster instead.

## 6. FAT-table capacity

The parser does **not** read a FAT table. It computes how many entries one FAT
copy can hold from the declared FAT size and checks that this is at least
`cluster_count + 2` (entries 0 and 1 are reserved).

| Variant | Capacity of one FAT copy | Required entries |
| --- | ---: | ---: |
| FAT12 | `floor(FAT_bytes * 2 / 3)` packed 12-bit entries | `cluster_count + 2` |
| FAT16 | `floor(FAT_bytes / 2)` 16-bit entries | `cluster_count + 2` |
| FAT32 | `floor(FAT_bytes / 4)` 32-bit entries | `cluster_count + 2` |

`FAT_bytes` is `FAT size in sectors * bytes per sector`, checked. Every
multiplication is checked. A FAT with enough sectors but too few entries is
rejected with `InsufficientFatCapacity` and both the required and actual
values.

The reserved upper four bits of a FAT32 entry and the contents of every entry
are not interpreted in this milestone. A later filesystem layer must validate
cluster-chain values before it follows them.

## 7. FAT12 and FAT16 rules

For FAT12 and FAT16:

- `RootEntCnt` is non-zero;
- `RootEntCnt * 32` is a multiple of the logical sector size, so the fixed root
  directory occupies whole sectors;
- the root-directory sectors are counted before the data region;
- the fixed root directory lies entirely inside the declared volume;
- every FAT copy lies inside the reserved/FAT metadata region;
- the FAT copies have enough entries for every calculated cluster;
- the first data sector and the data-sector count stay inside the volume and
  inside the partition;
- `BPB_FATSz16` is non-zero, so bytes 36 through 51 are not read as FAT32
  geometry fields.

The parser does not read the root directory or any directory entry.

## 8. FAT32 rules

For FAT32:

- `RootEntCnt` is exactly zero;
- `TotSec16` is exactly zero and `TotSec32` is non-zero;
- the FAT32 FAT-size field is used and the 16-bit FAT-size field is zero;
- version `BPB_FSVer` is 0.0;
- `BPB_RootClus` is in `2..=cluster_count + 1`;
- BPB bytes 52 through 63 are zero;
- `BPB_ExtFlags` reserved bits are zero;
- if mirroring is disabled (bit 7 set), the active-FAT index exists;
- if mirroring is enabled (bit 7 clear), the active-FAT bits are ignored and
  `active_fat()` returns `None`;
- the FAT32 cluster count is at most `0x0FFF_FFF5`, keeping every cluster
  number below the reserved top values;
- every FAT copy has enough 32-bit entries for the cluster range.

The parser does not select a FAT copy, read a FAT entry, follow the root-cluster
chain or update mirroring.

### 8.1 FSInfo

When `BPB_FSInfo` is not `0xFFFF`:

1. `0` and values at or above `RsvdSecCnt` are rejected. The FSInfo sector must
   be a separate sector inside the reserved region.
2. The sector is read once through the partition view.
3. Signatures are checked at offset 0 (`0x41615252`), offset 484
   (`0x61417272`) and offset 508 (`0xAA550000`).
4. The free-cluster count is accepted when it is `0xFFFFFFFF` (`None`,
   unknown) or at most `cluster_count`.
5. The next-free hint is accepted when it is `0xFFFFFFFF` (`None`, unknown) or
   in `2..=cluster_count + 1`.

The free count is cached metadata, not a measurement. A valid FSInfo does not
prove the number of free clusters, and the parser does not scan the FAT to
check it.

When `BPB_FSInfo` is `0xFFFF`, no FSInfo read occurs and the status is
`FsInfoStatus::Absent`. A declared but unreadable or malformed FSInfo rejects
the volume. It is never reported as validated.

### 8.2 Backup boot sector

When `BPB_BkBootSec` is neither `0` nor `0xFFFF`:

1. The sector must be lower than `RsvdSecCnt`.
2. It must not be the same sector as a declared FSInfo sector.
3. The sector is read once through the partition view.
4. Its bytes 510 and 511 must be `0x55AA`.
5. Bytes 11 through 63 must be byte-for-byte equal to the primary boot sector.

Bytes 0 through 10 (jump instruction and OEM name) and bytes 64 through 509
(boot code, volume label and other non-structural fields) may differ. This
allows a valid backup copy to carry different boot code, but not a different
BPB. The parser does not copy the backup over the primary and does not repair
either sector.

When the field is `0` or `0xFFFF`, no backup read occurs and the status is
`BackupBootSectorStatus::Absent`. A declared but unreadable or malformed backup
rejects the volume.

## 9. Structured result and trust boundary

```rust
pub fn validate<D: BlockDevice>(
    view: &mut PartitionView<D>,
) -> Result<FatVolume, FatError<D::Error>>;
```

`FatVolume` has private fields, no public constructor and read-only getters:

- `variant()`, `bytes_per_sector()`, `sectors_per_cluster()`,
  `cluster_size_bytes()`;
- `reserved_sector_count()`, `fat_count()`, `fat_size_sectors()`,
  `total_sectors()`;
- `root_entry_count()`, `root_dir_sectors()`, `first_fat_sector()`,
  `first_root_dir_sector()`, `first_data_sector()`, `data_sector_count()`,
  `cluster_count()`, `fat_entry_capacity()`;
- `root_cluster()`, `fsinfo_status()`, `backup_boot_sector_status()`,
  `active_fat()`.

The only way to obtain a `FatVolume` is a successful `validate`. A caller
cannot construct one from unchecked BPB values. The type is `Copy` so a caller
can retain or pass it, but there is no mutable access to its fields.

`FatVariant::name()` returns `"FAT12"`, `"FAT16"` or `"FAT32"`.
`fat_entry_capacity()` is the entry count calculated in section 6, not a count
that was read from a FAT.

## 10. Error model

`FatError<E>` distinguishes:

- `Read { region, error }` for a transport or request failure, where the region
  is `BootSector`, `FsInfo` or `BackupBootSector`;
- boot signature, bytes-per-sector, sector-size mismatch, sectors-per-cluster,
  cluster-size, reserved-sector, FAT-count, root-entry and media errors;
- a zero FAT-size field for the selected layout, and zero or contradictory
  total-sector fields;
- FAT32 `TotSec16` non-zero;
- variant/layout mismatch;
- volume larger than the partition, metadata beyond the volume, empty data
  region, zero data clusters and arithmetic overflow;
- insufficient FAT capacity and excessive FAT32 cluster count;
- invalid FAT32 extended flags, active FAT, version, root cluster and reserved
  bytes;
- invalid FSInfo location, signatures, free count and next-free cluster;
- invalid backup location, overlap with FSInfo, signature and structural BPB
  mismatch.

`FatReadError<E>` is:

```rust
pub type FatReadError<E> = ReadError<PartitionReadError<E>>;
```

A read failure keeps the region, the partition-relative LBA, the absolute LBA
and the original transport error unchanged. A device failure is never reported
as a malformed volume. Invalid disk data returns a specific error and no
`FatVolume`. No production path uses `unwrap()`, `expect()` or a panic for
untrusted data.

## 11. Read-only and memory guarantees

- The FAT module is `no_std`, allocation-free and contains no `unsafe`.
- It has no write method and no write command. It cannot repair, format,
  mirror, recover or modify a sector.
- It reads only the sectors needed for validation: the boot sector, and for a
  declared FAT32 volume, the FSInfo sector and backup boot sector. Each is read
  at most once.
- It does not read or cache a FAT table, root directory, directory entry,
  cluster chain or file data.
- Its scratch memory is one aligned 4096-byte block buffer plus small local
  arrays. Nothing grows with disk-controlled sizes.
- It never reads beyond the partition view. The existing GPT and partition-view
  trust boundary is unchanged.

## 12. Host tests

`cargo test -p nova-storage` ran 159 tests at the FS-1 record (163 in the
current tree): 156 unit tests and 3 `compile_fail` doctests. The FAT module adds 67 unit tests. The other unit
tests are 13 block-device, 43 GPT, 21 partition-view and 12 generic-range
tests.

### Valid fixtures

The FAT tests cover:

- FAT12, FAT16 and FAT32 valid volumes with exact geometry;
- one and two FAT copies;
- FAT12 and FAT16 exact lower and upper cluster-count boundaries;
- FAT32 at the exact lower threshold and the upper cluster-number limit;
- 512, 1024, 2048 and 4096-byte logical sectors;
- cluster sizes up to 32 KiB;
- a volume smaller than its partition and a volume equal to its partition;
- FAT32 mirroring enabled, and mirroring disabled with a valid active FAT;
- FAT32 with valid FSInfo values and both unknown sentinels;
- FAT32 with no FSInfo, with FSInfo signatures at supported locations, and
  with FSInfo and a backup in a high reserved sector;
- FAT32 with a valid backup boot sector, with the absent sentinel, and with no
  declared backup;
- non-structural backup boot-sector differences;
- every legal media descriptor;
- FAT12 and FAT16 volumes with non-zero extended boot parameters at bytes
  36..42, including a boot signature and a volume serial, that are not read as
  FAT32 geometry;
- a `compile_fail` doctest proving that `FatVolume` cannot be fabricated.

### Invalid fixtures

The invalid fixtures cover every error class: missing boot signature, invalid
or mismatched bytes per sector, zero or non-power-of-two sectors per cluster,
oversized cluster, zero reserved sectors, zero or unsupported FAT count,
invalid root entries, invalid media, zero FAT size, contradictory total sectors,
FAT32 `TotSec16`, three layout/variant mismatches, insufficient FAT
capacity, metadata beyond the volume, empty data region, arithmetic overflow,
invalid FAT32 root cluster, unsupported version, reserved flag bits, invalid
active FAT, non-zero reserved bytes, invalid FSInfo location, each FSInfo
signature, invalid FSInfo free and next-free values, invalid backup location,
backup/FSInfo overlap, backup signature and backup BPB mismatch.

### Boundary, mutation and transport tests

- Boot sector at partition-relative block zero.
- A volume exactly the size of its partition and one sector larger.
- Metadata ending exactly at a valid boundary and metadata one sector beyond
  it.
- Recording device proving the exact partition-relative and absolute LBAs.
- A read request at and past the partition end; a cross-boundary request.
- Transport errors while reading the boot sector, FSInfo and backup boot
  sector.
- Repeated metadata reads returning the same bytes, with a count proving each
  sector was read once.
- Every error description.
- Invalid inputs never produce a `FatVolume`.

The tests use deterministic in-memory block devices. They do not prove behavior
on a physical controller or disk.

## 13. QEMU evidence

The disposable block-test disk is 40 MiB (81,920 sectors of 512 bytes). It has
a valid primary and backup GPT, five named partitions and deterministic
payloads:

| Partition | LBA range | Blocks | Purpose |
| --- | ---: | ---: | --- |
| `NOVA-BOOT` | 34..511 | 478 | Existing payload checksum fixture. |
| `NOVA-DATA` | 513..1023 | 511 | Existing partition-view payload fixture. |
| `NOVA-FAT12` | 2048..2111 | 64 | FAT12 validation. |
| `NOVA-FAT16` | 2176..6338 | 4,163 | FAT16 validation. |
| `NOVA-FAT32` | 8192..74772 | 66,581 | FAT32 validation. |

The GPT usable range is 34 through 81,886. The backup entry array starts at
81,887 and the backup header is at 81,919. The existing `NOVA-BOOT` and
`NOVA-DATA` payloads and checksums are unchanged.

The three FAT fixtures contain the metadata that this validator reads: the
boot sectors, and for FAT32 the FSInfo sector at relative sector 1 and a copy
of the boot sector at relative sector 6. They also now contain deterministic
FAT tables for the separate table-and-chain layer; this metadata validator does
not read or trust those tables. The harness has its own expected geometry
table, independent of the Python image generator.

Observed serial output from the passing block test:

```text
[FAT] Partition NOVA-FAT12 validated as FAT12.
[FAT] FAT12 geometry: total sectors=64, bytes per sector=512, sectors per cluster=1, clusters=47.
[FAT] FAT12 layout: reserved=1, FATs=2, FAT sectors=1, root entries=224, root sectors=14, first data sector=17, data sectors=47, FAT entry capacity=341.
[FAT] FAT12 extensions: root cluster=none, active FAT=none, FSInfo=absent, backup boot sector=absent.
[FAT] Partition NOVA-FAT16 validated as FAT16.
[FAT] FAT16 geometry: total sectors=4163, bytes per sector=512, sectors per cluster=1, clusters=4096.
[FAT] FAT16 layout: reserved=1, FATs=2, FAT sectors=17, root entries=512, root sectors=32, first data sector=67, data sectors=4096, FAT entry capacity=4352.
[FAT] FAT16 extensions: root cluster=none, active FAT=none, FSInfo=absent, backup boot sector=absent.
[FAT] Partition NOVA-FAT32 validated as FAT32.
[FAT] FAT32 geometry: total sectors=66581, bytes per sector=512, sectors per cluster=1, clusters=65525.
[FAT] FAT32 layout: reserved=32, FATs=2, FAT sectors=512, root entries=0, root sectors=0, first data sector=1056, data sectors=65525, FAT entry capacity=65536.
[FAT] FAT32 extensions: root cluster=2, active FAT=1, FSInfo=valid free=65500 next=2, backup boot sector=valid at 6.
[FAT] Read-only FAT validation complete.
[FAT] Read-only FAT table and chain validation complete.
```

The kernel validates each volume through its own bounded `PartitionView`. It
does not pass absolute LBAs or the parent geometry to the FAT layer. The
harness requires exactly one geometry, layout and extension line for each
variant, compares every field with its expected table and requires the existing
GPT, partition and payload checksums. It also verifies that the image SHA-256
is identical before and after boot.

At the metadata close-out, the full `nova boot-test --all` suite passed all six
entries. The ordinary, exception and page-fault kernels emitted no `[FAT]`,
`[ATA]`, `[STORAGE]`, `[GPT]` or `[PARTITION]` marker. The build and boot
harness reject those prefixes on ordinary boot. GitHub Actions run
`49385055055` at `b4c73bc` passed all six jobs, including both QEMU jobs. The
table-and-chain layer has its own evidence in
[FAT-TABLE-AND-CHAINS](../filesystems/FAT-TABLE-AND-CHAINS.md).

**FS-1 writable-storage update (2026-12-21):** The isolated `storage_write`
QEMU diagnostic now exercises the writable FAT32 writer and bounded NovaFS
mount through the ring-3 storage service on disposable 52 MiB GPT disks across
three boots. Boot 1 streams 36,512 bytes to `/write.dat` on each volume in
4 KiB chunks, verifies readback, checks busy/forced unmount behavior and
tombstone enumeration, and leaves the disk changed; boot 2 verifies both files
and identical volume IDs after reboot with an unchanged disk hash; the fault
boot injects `flush_to_os` EIO errors with `blkdebug` and verifies failed
flushes, global flush continuation, dirty forced-unmount refusal logs and
retained mounts on both filesystems. The writable fixture also adds four
non-slot partitions (unrecognized, disabled exFAT hint, corrupt FAT32
mount-failure and corrupt-NovaFS damaged) and checks read-write/unmounted
partition states, opcode-22 appends, legacy `LIST_DIR` pagination and
`max_entries == 0` rejection. The read-only `storage_probe` reports
`volumes=5 dirs=4 reads=10 negative=30` and
`partitions=8 mounted=5 unrecognized=2 slot_limit=1` across its eight-partition
fixture (five mounted read-only FAT volumes, two unrecognized and one FAT12
slot-limit partition). The full QEMU suite has eight sequential tests. This metadata validation layer itself
remains read-only with no write method; the separate writer lives in
`nova-filesystem` and the trusted storage service.

## 14. Known limitations

- This layer validates FAT12, FAT16 and FAT32 metadata only; not exFAT or any
  other filesystem.
- This metadata layer does not mount, enumerate a directory or read file data.
  The separate filesystem layer now enumerates short directory entries.
- The separate table layer validates entries and chains but does not mount or
  enumerate directories.
- No FAT mirroring, repair, reconstruction, formatting or recovery in this
  validator layer.
- No write support in this validator layer; the separate FAT32 writer is
  bounded and not journaled (see section 15).
- No FAT32 FSInfo update and no backup boot-sector repair.
- The free-cluster count is cached metadata only.
- Root directory entries and their contents are not interpreted.
- Only logical sector sizes 512 through 4096 bytes and cluster sizes up to
  32 KiB are accepted.
- Only one or two FAT copies are accepted.
- The QEMU test uses a disposable image and emulated ATA, not physical hardware.
- The read-only FAT parser is compiled into ordinary boot through the kernel's
  signed disk-backed `.nexe` loader; the `block-test` diagnostic entry compiles
  the full ATA/GPT/FAT test path.

## 15. Writable FAT32 crash-consistency assessment (2026-12-22)

This validator remains read-only. The writable FAT32 implementation in
`crates/filesystem/src/fat_write.rs` uses ordered data-then-directory writes,
mirrored FAT cache flushing and explicit flushes, and the storage service keeps
a dirty flag until a flush succeeds. FAT32 has no journal, so the guarantees
are deliberately limited:

- Every data and metadata mutation is a sequence of sector writes and flushes.
  Host tests (`interrupted_mutations_remount_and_preserve_unrelated_fat32_data`)
  fail each write call and each flush call for create, long-name create, mkdir,
  extend, rewrite, truncate, rename, delete and flush, then mount a fresh
  writer on the resulting device image. Every tested point remounts, preserves
  the unrelated `/CANARY.TXT` contents and `/DIR` metadata, and lists the root.
- Interruption inside an in-place update can leave metadata inconsistent on
  disk: a stale directory size or cluster chain, freed clusters referenced by
  an old directory entry after truncate, orphaned allocated clusters, or both
  old and new names after a rename. NOVA does not auto-repair, clear flags or
  format a discovered/mounted volume; it never silently modifies a volume during
  discovery.
- The storage service reports open/flush failures (`STATUS_IO`) and keeps the
  mount dirty; forced unmount still flushes first and is refused while dirty.
  A reboot after an interrupted operation relies on the bounded writer mount
  accepting the volume; there is no FAT fsck/repair tool and no recovery claim
  beyond the tested cases.
- Tests use a host fault-injecting block device with sector-granular failures
  and a QEMU `blkdebug` flush-failure boot. They do not simulate torn sectors,
  media corruption, write reordering or power loss on physical hardware;
  FAT32 must not be described as transactional or journaled.

## 16. Next step

The read-only table, chain, directory, long-name, file-content, path-resolution
and mount/handle layers are complete; see
[FAT-TABLE-AND-CHAINS](../filesystems/FAT-TABLE-AND-CHAINS.md),
[FAT-DIRECTORIES](../filesystems/FAT-DIRECTORIES.md),
[FAT-FILE-READING](../filesystems/FAT-FILE-READING.md),
[FAT-PATH-RESOLUTION](../filesystems/FAT-PATH-RESOLUTION.md) and
[FAT-MOUNT](../filesystems/FAT-MOUNT.md). The metadata layer itself still
does not mount or access files and remains read-only. Above it, the ring-3
storage service now provides bounded writable FAT32 streaming, bounded NovaFS
writes, stable volume IDs, mounted/unmounted volume enumeration and the FS-1
flush/forced-unmount dirty-state policy; filesystem-backed signed `.nexe`
loading is also implemented. The next filesystem phase is FS-2 (exFAT) after
FS-1 acceptance; no foreign format is validated, parsed, mounted or written
yet (some signatures are reported only as untrusted detection hints), and a
future format must use a validated partition view and must never mount a
volume this validator rejected.

[Back to top](#read-only-fat12-fat16-and-fat32-validation)
