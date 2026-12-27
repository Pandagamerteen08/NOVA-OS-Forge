# Bounded Read-Only Partition View

**Status:** Phase 4 item 4 is implemented, host-tested and QEMU-verified. This
page records the partition layer between GPT validation and the filesystem
layers. Phase 5 uses this view to validate FAT12, FAT16 and FAT32 metadata; see
[FAT-VALIDATION.md](FAT-VALIDATION.md). This layer itself does not mount or
traverse directories; read-only FAT directory, file, path and validated mount
layers now exist above it (see [FAT-MOUNT](../filesystems/FAT-MOUNT.md)), while
writes do not exist.
**Last reviewed:** 2026-12-15

## 1. Purpose and scope

`nova_storage::partition::PartitionView` turns one validated GPT partition into
its own read-only block device. Logical block zero of the view is the first
device block of the partition. The view reports only the partition block count,
so a future filesystem never needs the absolute disk layout.

The view sits on the existing stack:

| Layer | Responsibility |
| --- | --- |
| ATA PIO transport | Reads one 512-byte sector from a disposable disk. |
| `BlockReader` | Validates geometry, request bounds, length, limit and alignment. |
| `gpt` | Validates the protective MBR, both headers, both entry arrays and every entry. |
| `PartitionView` | Owns one validated partition address space and translates relative to absolute LBAs. |
| `range::BlockRange` | Separate generic bounded range. Makes no GPT claim. |
| `fat` | Validates FAT12, FAT16 or FAT32 volume metadata through one view. |
| Future filesystem | Reads directories and files. Not implemented. |

The implementation is in `crates/storage/src/partition.rs`. The generic range is
in `crates/storage/src/range.rs`. The QEMU integration is in
`kernel/src/drivers/ata.rs` and `core/test_boot.py`.

## 2. Public API

```rust
pub struct PartitionView<D> { /* transport, parent geometry, start, geometry */ }

impl<D: BlockDevice> PartitionView<D> {
    pub fn new(device: D, entry: &PartitionEntry) -> Result<Self, PartitionError>;

    pub const fn geometry(&self) -> Geometry;
    pub const fn capacity_bytes(&self) -> u64;
    pub const fn first_lba(&self) -> u64;
    pub const fn last_lba(&self) -> u64;
    pub fn device_lba(&self, lba: u64) -> Option<u64>;
}

impl<D: BlockDevice> BlockDevice for PartitionView<D> {
    type Error = PartitionReadError<D::Error>;
    fn geometry(&self) -> Geometry;
    fn read_block(&mut self, lba: u64, buffer: &mut [u8])
        -> Result<(), Self::Error>;
}
```

There is no range constructor. `PartitionView::from_range` no longer exists,
because a raw range cannot prove that the GPT parser accepted it.

The normal use sequence is:

1. Create the transport and wrap it in a `BlockReader`.
2. Validate the GPT with `gpt::parse(&mut reader, &mut list)`.
3. Read the selected entry from the validated `PartitionList`.
4. Call `BlockReader::into_inner` to take the transport back.
5. Build `PartitionView::new(transport, &entry)`.
6. Wrap the view in a new `BlockReader` and read partition-relative blocks.

`BlockReader::into_inner` returns the transport unchanged. The reader geometry
is discarded, so the view, not the old reader, owns the parent geometry. The
view itself never exposes its transport.

## 3. Trust boundary

Two different concepts are kept apart by the type system:

| Concept | Type | Can a caller build it? |
| --- | --- | --- |
| One partition the parser accepted | `gpt::PartitionEntry` | No. The fields are private and only `gpt::parse` constructs the type. |
| An arbitrary bounded block range | `range::BlockRange` | Yes. It makes no GPT claim. |

`PartitionEntry` has private fields and read-only getters: `index()`,
`type_guid()`, `unique_guid()`, `first_lba()`, `last_lba()`, `block_count()`,
`attributes()` and `name()`. A struct literal outside the crate fails to
compile; the crate documents that with a `compile_fail` doctest. The same crate
level rule stops a caller from writing a range constructor back into
`PartitionView`: a second `compile_fail` doctest calls the removed
`from_range`.

The consequence is a real boundary, not a comment:

- The only way to obtain a `PartitionEntry` is a successful `gpt::parse`.
- The only way to obtain a `PartitionView` is `PartitionView::new`, which
  requires a `PartitionEntry`.
- `BlockRange` cannot be converted into a `PartitionView`.
- A caller can copy, retain and select entries, but cannot change their range.

`PartitionView::new` still re-checks the entry against the device it receives.
A stale entry from another disk, or a future parser change, cannot produce a
view that starts in GPT metadata or leaves the parent device:

| Check | Error |
| --- | --- |
| `entry.first_lba() >= 2` | `StartsInMetadata` |
| `first_lba <= last_lba` | `Range(RangeInverted)` |
| `last_lba < parent block count` | `Range(RangeOutsideDevice)` |
| `last_lba - first_lba + 1` checked | `Range(BlockCountOverflow)` |
| Derived geometry accepted by `Geometry::new` | `Range(Geometry)` |

The first check is unreachable through `gpt::parse`, which keeps every entry
inside the usable range, and the usable range starts at LBA 2 or later. It is
kept as a defence-in-depth check and is covered by a host test that uses a
test-only entry helper.

### 3.1 The generic range does not protect GPT metadata

`BlockRange::new(device, first_lba, last_lba)` accepts LBA 0 and LBA 2. That is
deliberate: it is a general bounded range, not a partition.

- It protects only two things: the parent device edge and its own end.
- It does **not** protect the protective MBR, the primary header, the
  partition-entry array, the backup array or another partition.
- `BlockRange::new(device, 2, 511)` is a valid range and reads the first block
  of the standard primary entry array.
- Documentation must not claim otherwise, and this page does not.

Use `BlockRange` for bounded reads of a known device area. Use
`PartitionView` for a partition. The QEMU block test reads LBA 2 through a
`BlockRange` and prints a marker that names it as GPT metadata, to keep the
distinction visible in the runtime evidence.

## 4. Geometry

The view derives its geometry from the parent:

- `block_size`: copied from the parent. The on-disk block size is preserved.
- `block_count`: `last_lba - first_lba + 1`, computed with checked arithmetic.
- `max_transfer_blocks`: copied from the parent, so a request limit is never
  relaxed.
- `buffer_alignment`: copied from the parent, so the transport alignment rule
  still applies.
- `capacity_bytes`: `block_size * block_count`, checked by `Geometry::new`.
- `last_lba()`: `first_lba + block_count - 1`, computed with a saturating add
  as a second guard after the constructor invariant.

The reported capacity is the partition capacity, not the device capacity. A
511-block partition in a 2048-block device reports 261,632 bytes. The two
values match only when the partition covers every device block, which a GPT
partition cannot do because the protective MBR and both headers stay outside
the usable range.

## 5. Address translation and bounds

`read_block(relative_lba)` behaves as follows:

1. Reject a buffer that is not exactly one logical block
   (`PartitionReadError::BlockSize`).
2. Reject `relative_lba >= block_count` (`PartitionReadError::OutOfRange`).
3. Compute `first_lba + relative_lba` with `checked_add`
   (`PartitionReadError::LbaOverflow`).
4. Call the transport with the absolute LBA. A transport error becomes
   `PartitionReadError::Device { lba, absolute_lba, error }`.

The transport is never called for a rejected request. The view cannot read the
protective MBR, the primary GPT header, the primary entry array, another
partition or any block past the device, because every accepted request maps
inside `first_lba..=last_lba`.

When a `BlockReader` wraps the view, the reader rejects a request that starts
at `block_count` or crosses the partition end before the view is called. Both
layers enforce the same boundary.

`PartitionReadError<E>` is the bounded-range read error. A partition read and a
generic range read fail for the same four reasons, so the type is shared
instead of duplicated.

## 6. Error behaviour

```text
BlockReader<PartitionView<Disk>>
  -> ReadError<PartitionReadError<Disk::Error>>
```

The nesting is deliberate and shallow. The reader adds the request-level
reason. The view adds the partition-relative and absolute LBA. The innermost
value is the transport error, unchanged. A firmware or device fault is
therefore never reported as a successful read or as a bounds error.

`ReadError::Device` and `PartitionReadError::Device` keep the LBA that failed,
so a serial log can name both the partition block and the device block.

## 7. Memory and safety

- The view stores four small fields: the transport, two `Geometry` values and
  the first LBA. It allocates nothing.
- `no_std`, no `unsafe`, no recursion and no interior mutability.
- No write method exists on the read-only view. The separate
  `WritableBlockDevice` path is used by the installer and the storage service.
- `into_inner` is not exposed by the view. The generic `BlockRange` exposes it
  because it makes no partition claim and the read-only transport stays
  read-only.

## 8. Host tests

`cargo test -p nova-storage` ran 159 tests at the FS-1 record (163 in the current tree): 13 block-device, 43 GPT, 21
partition-view, 12 generic-range and 67 FAT-validation tests, plus three
`compile_fail` doctests. The partition tests cover:

- construction from a parser-produced entry;
- partition geometry, block count and byte capacity;
- the partition capacity differing from the device capacity;
- relative-to-absolute translation at the first, middle and last block;
- preservation of block size, transfer limit and alignment;
- first, middle and last block reads with exact payload bytes;
- a request at the partition block count;
- a request that crosses the partition end;
- an inverted entry range, an entry range in GPT metadata and an entry range
  outside the device;
- an entry that ends at the last device block;
- transport error propagation with both addresses;
- a wrapped reader transport error;
- isolation between two partitions on one device, proven with a device that
  records every absolute LBA it is asked to read;
- a full partition scan that never asks the transport for an LBA below the
  partition start, so the entry array is unreachable;
- unchanged payload after repeated reads;
- the largest representable block count;
- every error description.

The range tests cover the same bounds for an arbitrary range, plus the two
cases that show it makes no GPT claim: a range that starts at LBA 0 and a range
that starts at LBA 2 and reads the primary entry array.

The tests use deterministic in-memory devices. They do not prove behaviour on
a real controller or disk.

## 9. QEMU integration

The disposable 40 MiB GPT image carries deterministic payloads:

- `NOVA-BOOT`, LBA 34 through 511;
- `NOVA-DATA`, LBA 513 through 1023;
- `NOVA-FAT12`, LBA 2048 through 2111;
- `NOVA-FAT16`, LBA 2176 through 6338;
- `NOVA-FAT32`, LBA 8192 through 74,772;
- unpartitioned gaps and both GPT copies unchanged.

After GPT validation the block-test kernel builds a `BlockRange` over LBA 2
through 511, reads its first block, and then builds the partition view for
entry 1. It wraps the view in `BlockReader` and reads partition-relative blocks
0, 255 and 510. It then streams every partition block into one FNV-1a
checksum. The harness recomputes the same checksums from the image it
generated, so a wrong mapping fails the boot test even when every read
succeeds. The same boot then builds one view per FAT entry and validates each
volume through `nova_storage::fat`; the FAT layer never sees an absolute LBA.

Required serial output for the block entry:

```text
[PARTITION] Generic range accepted: 510 blocks from LBA 2.
[PARTITION] Generic range covers GPT metadata; it is not a partition.
[PARTITION] Bounded partition view active.
[PARTITION] Partition name: NOVA-DATA
[PARTITION] Partition range: 513 through 1023, 511 blocks.
[PARTITION] View geometry: 511 blocks of 512 bytes.
[PARTITION] Relative LBA 0 read verified.
[PARTITION] Middle block read verified.
[PARTITION] Final block read verified.
[PARTITION] Out-of-range read rejected.
[PARTITION] Cross-boundary read rejected.
[PARTITION] Read-only partition validation complete.
```

The kernel prints the four checksums and the harness compares them with the
image. The observed values for the current `NOVA-DATA` payload are:

```text
[PARTITION] Relative LBA 0 checksum: 0x12541dc5
[PARTITION] Middle block checksum: 0x335051c5
[PARTITION] Final block checksum: 0xa82c49c5
[PARTITION] Partition content checksum: 0xaed5e9c5
```

The harness records the image SHA-256 before and after boot and fails if the
file changes. The image is deleted after the test. The same block boot then
validates all three FAT volumes through their own bounded views and checks the
reported geometry; see [FAT-VALIDATION.md](FAT-VALIDATION.md).

## 10. Ordinary-boot isolation

The read-only partition view is compiled into ordinary boot through the
kernel's signed disk-backed `.nexe` loader (first FAT32 GPT partition), and the
`block-test` diagnostic entry additionally compiles the full ATA/GPT/FAT test
path and its legacy markers. The build rejects a normal kernel that contains
`[ATA]`, `[GPT]`, `[PARTITION]`, `[FAT]` or the storage reader marker. The boot
harness rejects those prefixes on every non-block entry.

## 11. Explicit limitations

- One partition view at a time per transport. The transport moves into the
  view; the kernel borrows one disk for each view in turn.
- This partition layer has no filesystem mount and no directory or file
  access. FAT metadata, table/chain, directory, file, path and mount layers are
  separate read-only layers above it; see
  [FAT-MOUNT](../filesystems/FAT-MOUNT.md).
- No partition type or attribute interpretation.
- No writable view, no GPT repair and no FAT copy repair.
- No cache: every read reaches the transport.
- No physical-hardware validation. All runtime evidence is from QEMU.

## 12. Next step

The bounded read-only FAT table, directory, file, path and mount/handle layers
now build on this view; see
[FAT-TABLE-AND-CHAINS](../filesystems/FAT-TABLE-AND-CHAINS.md) and
[FAT-MOUNT](../filesystems/FAT-MOUNT.md). They never accept a volume or
partition view that an earlier layer rejected, and they add no write path. Next
work outside these layers is a general VFS or application-facing file interface
and filesystem-backed ELF loading.

[Back to top](#bounded-read-only-partition-view)
