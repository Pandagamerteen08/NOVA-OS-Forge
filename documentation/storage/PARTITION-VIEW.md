# Bounded Read-Only Partition View

**Status:** Phase 4 item 3 is implemented, host-tested and QEMU-verified. This
page records the partition layer between GPT validation and a future
filesystem. FAT, mounting, directory traversal and writes do not exist.
**Last reviewed:** 2026-12-13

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
| `PartitionView` | Owns one partition address space and translates relative to absolute LBAs. |
| Future filesystem | Interprets the partition payload. Not implemented. |

The implementation is in `crates/storage/src/partition.rs`. The QEMU
integration is in `kernel/src/drivers/ata.rs` and `core/test_boot.py`.

## 2. Public API

```rust
pub struct PartitionView<D> { /* transport, parent geometry, start, geometry */ }

impl<D: BlockDevice> PartitionView<D> {
    pub fn new(device: D, entry: &PartitionEntry) -> Result<Self, PartitionError>;
    pub fn from_range(device: D, first_lba: u64, last_lba: u64)
        -> Result<Self, PartitionError>;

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

The normal use sequence is:

1. Create the transport and wrap it in a `BlockReader`.
2. Validate the GPT with `gpt::parse` and keep the selected `PartitionEntry`
   from the visitor.
3. Call `BlockReader::into_inner` to take the transport back.
4. Build `PartitionView::new(transport, &entry)`.
5. Wrap the view in a new `BlockReader` and read partition-relative blocks.

`BlockReader::into_inner` returns the transport unchanged. The reader geometry
is discarded, so the view, not the old reader, owns the parent geometry. The
view itself never exposes its transport.

`PartitionView::new` and `from_range` apply the same checks. A caller cannot
build an unsafe view by passing a raw range. The checks are:

| Check | Error |
| --- | --- |
| `first_lba <= last_lba` | `RangeInverted` |
| `first_lba >= 2`, which keeps LBA 0 and LBA 1 out of the view | `RangeStartsInMetadata` |
| `last_lba < parent block count` | `RangeOutsideDevice` |
| `last_lba - first_lba + 1` checked | `BlockCountOverflow` |
| Derived geometry accepted by `Geometry::new` | `Geometry` |

A validated `PartitionEntry` already lies inside the GPT usable range, so these
checks never reject a partition the parser reported. They protect a caller
that supplies its own range.

## 3. Geometry

The view derives its geometry from the parent:

- `block_size`: copied from the parent. The on-disk block size is preserved.
- `block_count`: `last_lba - first_lba + 1`, computed with checked arithmetic.
- `max_transfer_blocks`: copied from the parent, so a request limit is never
  relaxed.
- `buffer_alignment`: copied from the parent, so the transport alignment rule
  still applies.
- `capacity_bytes`: `block_size * block_count`, checked by `Geometry::new`.

The reported capacity is the partition capacity, not the device capacity. A
511-block partition in a 2048-block device reports 261,632 bytes. The two
values match only when the partition covers every device block, which a GPT
partition cannot do because the protective MBR and both headers stay outside
the usable range.

## 4. Address translation and bounds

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

## 5. Error behaviour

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

## 6. Memory and safety

- The view stores four small fields: the transport, two `Geometry` values and
  the first LBA. It allocates nothing.
- `no_std`, no `unsafe`, no recursion and no interior mutability.
- No write method exists on the view, and `BlockDevice` has none.
- `into_inner` is the only way to recover the transport, and the view consumes
  itself to give it back.

## 7. Host tests

`cargo test -p nova-storage` runs 63 tests: 13 for the block-device foundation,
30 for GPT and 20 for the partition view. The partition tests cover:

- construction from a validated entry and from an explicit range;
- partition geometry, block count and byte capacity;
- the partition capacity differing from the device capacity;
- relative-to-absolute translation at the first, middle and last block;
- preservation of block size, transfer limit and alignment;
- first, middle and last block reads with exact payload bytes;
- a request at the partition block count;
- a request that crosses the partition end;
- an inverted range, a range in GPT metadata and a range outside the device;
- a partition ending at the last device block;
- transport error propagation with both addresses;
- a wrapped reader transport error;
- isolation between two partitions on one device, proven with a device that
  records every absolute LBA it is asked to read;
- unchanged payload after repeated reads;
- the largest representable block count;
- every error description.

The tests use deterministic in-memory devices. They do not prove behaviour on
a real controller or disk.

## 8. QEMU integration

The existing disposable GPT image now carries deterministic payloads:

- `NOVA-BOOT`, LBA 34 through 511;
- `NOVA-DATA`, LBA 513 through 1023;
- unpartitioned gap and both GPT copies unchanged.

After GPT validation the block-test kernel selects entry 1, builds the view,
wraps it in `BlockReader` and reads partition-relative blocks 0, 255 and 510.
It then streams every partition block into one FNV-1a checksum. The harness
recomputes the same checksums from the image it generated, so a wrong mapping
fails the boot test even when every read succeeds.

Required serial output for the block entry:

```text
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

The kernel also prints the four checksums and the harness compares them with
the image. The observed values for the current image are:

```text
[PARTITION] Relative LBA 0 checksum: 0x12541dc5
[PARTITION] Middle block checksum: 0x335051c5
[PARTITION] Final block checksum: 0xa82c49c5
[PARTITION] Partition content checksum: 0xaed5e9c5
```

The harness records the image SHA-256 before and after boot and fails if the
file changes. The image is deleted after the test.

## 9. Ordinary-boot isolation

The partition view is compiled into the kernel only through the `block-test`
feature, together with the ATA transport. The build rejects a normal kernel
that contains `[ATA]`, `[GPT]`, `[PARTITION]` or the storage reader marker. The
boot harness rejects those prefixes on every non-block entry.

## 10. Explicit limitations

- One partition view per transport. The transport moves into the view.
- No partition mounting and no filesystem. FAT is a separate milestone.
- No partition type or attribute interpretation.
- No writable view and no GPT repair.
- No cache: every read reaches the transport.
- No physical-hardware validation. All runtime evidence is from QEMU.

## 11. Next step

Read-only FAT validation on disposable images, built on this view. That
milestone must reuse the view instead of absolute device LBAs, must not add a
write path, and must not accept a partition table that the GPT validator
rejected.
