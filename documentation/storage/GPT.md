# Read-Only GPT Validation

**Status:** Phase 4 item 2 is implemented, host-tested, QEMU-verified and
CI-verified. Run `49169246574` at `de29482` passed all six jobs. It is not yet
verified on physical hardware. GPT recovery writes, partition mounting, filesystems and
general writable storage do not exist. Phase 4 item 3 consumes these entries
through the bounded partition view in [PARTITION-VIEW.md](PARTITION-VIEW.md).
**Last reviewed:** 2026-12-13

## 1. Purpose and scope

`nova_storage::gpt` reads and validates a GUID Partition Table through the
existing `BlockReader`. It reports validated metadata and populated partition
entries to a callback. It does not expose a write method and does not access
hardware except through `BlockDevice`.

The parser is `no_std`, allocation-free and bounded:

- One aligned 4096-byte block buffer is reused for every read.
- A fixed 128-entry tracker records populated ranges and GUIDs for overlap and
  duplicate checks.
- The parser does not assume that the complete entry array fits in one block.
- No recursion, heap allocation or unsafe code is used.

The implementation is in `crates/storage/src/gpt.rs`. The ATA block-test
integration is in `kernel/src/drivers/ata.rs`.

## 2. Public API

```rust
pub fn parse<D, F>(
    reader: &mut BlockReader<D>,
    visitor: F,
) -> Result<GptInfo, GptError<D::Error>>
where
    D: BlockDevice,
    F: FnMut(&PartitionEntry);
```

`PartitionEntry` contains:

- `index`: zero-based entry-array index.
- `type_guid`: the raw 16-byte type GUID.
- `unique_guid`: the raw 16-byte unique GUID.
- `first_lba` and `last_lba`: inclusive logical-block range.
- `attributes`: the raw 64-bit attribute field.
- `name`: the checked UTF-16LE `PartitionName`.

`GptInfo` contains the block size and count, disk GUID, usable-LBA range,
populated partition count and `CopyStatus`.

`CopyStatus` distinguishes `BothValid`, `PrimaryOnly` and `BackupOnly`.
`GptError<E>` preserves the transport error in `GptError::Read` and gives a
specific validation error for malformed disk data. `description()` returns a
short diagnostic suitable for the serial log; the caller still receives the
full structured error.

The visitor runs only after the complete selected entry array passes its CRC
and structural checks. The parser makes two streaming passes. The first pass
validates every populated entry, every unused entry, every name, every range,
every overlap and every unique GUID. The second pass re-reads the same range
and calls the visitor in entry order. A malformed entry anywhere in the array
therefore produces an error with zero callbacks. A device that returns
different bytes on the second pass stops the walk with an error instead of
handing unchecked data to the visitor.

## 3. Protective MBR

The parser reads logical block zero and checks:

- the `0x55AA` boot signature;
- exactly one non-empty MBR partition entry;
- that entry's type is `0xEE`;
- its starting LBA is 1;
- its size matches the number of remaining logical blocks, or `0xFFFFFFFF`
  when the device has more blocks than a 32-bit field can express.

An empty MBR entry is ignored. A second non-empty entry, including a
non-protective legacy entry in a hybrid MBR, is rejected with
`MbrHybridUnsupported`. This parser deliberately supports only a pure
protective MBR. It does not choose between GPT and legacy MBR interpretations
and does not modify the MBR.

The protective partition must lie within the device: start 1 and the exact
remaining capacity guarantee that. Arithmetic uses the validated geometry,
which already rejects a zero block count and capacity overflow.

## 4. GPT header validation

Both the primary header at LBA 1 and the backup header at the last logical
block are read independently. Each header is checked for:

- signature `EFI PART`;
- revision `0x00010000` (GPT revision 1.0);
- header size 92 bytes;
- zero reserved field;
- valid header CRC32, with the CRC field treated as zero;
- current LBA equal to the copy's expected location;
- reciprocal backup LBA (LBA 1 for the backup header, the last LBA for the
  primary header);
- a non-empty usable range within the disk, with first usable at least 2 and
  last usable before the backup header;
- a non-zero disk GUID;
- a non-zero entry count no larger than the documented 4096-entry work bound;
- an entry size of at least 128 bytes and a multiple of 128 bytes;
- an entry-array byte length that fits in 64 bits;
- an entry-array LBA at least 2 and an end no larger than the device;
- primary entries ending at or before the first usable LBA;
- backup entries starting after the last usable LBA and ending at or before
  the backup header.

The declared partition-entry-array CRC32 is compared with a CRC calculated
over exactly `entry_count * entry_size` bytes, streamed across logical blocks.
A short final block contributes only the declared bytes.

## 5. CRC32

GPT requires the IEEE CRC32 used by Ethernet and zlib: reflected polynomial
`0xEDB88320`, initial value `0xFFFFFFFF`, and final XOR `0xFFFFFFFF`.

`Crc32` supports streaming updates. Known-answer tests cover the standard
`123456789` vector (`0xCBF43926`), the empty string, and a calculation split
across two updates. The header CRC is calculated over the first 92 bytes after
zeroing the CRC field. The entry-array CRC is calculated over the declared
array bytes, not the rounded-up blocks.

## 6. Partition-entry validation

An entry is unused only when its first 128 bytes are all zero. A zero type GUID
with any other nonzero byte is rejected as `UnusedEntryNotZero`. For a
populated entry:

- the unique GUID must be non-zero;
- the inclusive range must satisfy `first_lba <= last_lba`;
- the range must lie inside the usable-LBA range, which also keeps it inside
  the device;
- the attributes are preserved as raw bits;
- the 36 UTF-16LE name code units are validated;
- the name must terminate at the first NUL or fill the field, and all units
  after the terminator must be zero;
- unpaired and truncated UTF-16 surrogates are rejected.

`PartitionName::to_utf8` writes to a caller-provided buffer and stops at the
first NUL. It returns `NameError::BufferTooSmall` rather than truncating
silently. The raw 36 code units remain available through `units()`.

Populated ranges are checked pairwise. A shared inclusive block is rejected as
`PartitionOverlap`. Duplicate unique GUIDs are rejected. The tracker holds 128
populated partitions; a larger populated table is rejected rather than
silently ignored. Unused entries do not consume tracker slots.

## 7. Primary and backup policy

The parser never writes either GPT copy. Its recovery policy is:

1. Validate each header and its own entry array independently.
2. If both copies are valid, compare the disk GUID, usable range, entry count,
   entry size, declared entry-array CRC and calculated entry-array CRC. A
   mismatch is `CopiesDisagree`.
3. If only the primary copy is valid, report `PrimaryOnly` and validate
   partitions from the primary entry array.
4. If only the backup copy is valid, report `BackupOnly` and validate
   partitions from the backup entry array.
5. If neither copy is valid and both failures are validation errors, return
   `NoValidCopy`.
6. If either failure was a transport error, return that `GptError::Read` with
   the failing LBA and the transport error unchanged. A device fault is never
   reported as an ordinary malformed table.

A copy that cannot be read is not trusted. When one copy reads valid and the
other copy fails a read, the surviving copy is accepted and `CopyStatus`
records that the other copy was not used. An entry-array read failure after a
valid header is preserved in the same way as a header read failure. No
callback runs before the selected array is validated, including when the two
copies disagree.

This is a safe read policy, not a repair policy. A damaged primary is accepted
only when the backup passes its own reciprocal-location, bounds, CRC and
agreement checks. A backup header is never accepted merely because it exists
at the last LBA. The parser does not reconstruct, rewrite or promote a copy.

## 8. Resource bounds

| Bound | Value | Reason |
| --- | ---: | --- |
| Logical block size | 512 to 4096 bytes | `Geometry` accepts these powers of two. |
| Header size | 92 bytes | Only GPT revision 1.0 is supported. |
| Entry size | at least 128, multiple of 128 | Required on-disk alignment and the parsed fixed prefix. |
| Entry count scanned | at most 4096 | Prevents a disk-controlled unbounded scan. |
| Populated partitions tracked | at most 128 | Fixed overlap/GUID tracker; standard GPT capacity. |
| Scratch storage | one 4096-byte block and one 128-entry tracker | No allocation and no disk-controlled stack growth. |

The first 128 bytes of an entry are parsed. If an entry size is larger than
128 bytes, the remaining bytes are part of the entry-array CRC but are ignored
by the partition model. The parser does not interpret vendor extensions.

## 9. Host tests

`cargo test -p nova-storage` runs 63 tests. Thirteen cover the block-device
foundation, 30 exercise GPT and its CRC, and 20 cover the partition view in
[PARTITION-VIEW.md](PARTITION-VIEW.md). They include:

- valid primary and backup copies;
- empty partition arrays and unused entries;
- primary-only and backup-only recovery;
- both copies invalid and valid copies that disagree;
- protective MBR signature, missing partition, hybrid MBR, start and size;
- header signature, revision, size, reserved field, CRC, current LBA, backup
  LBA, usable range, disk GUID, entry count, entry size, array bounds and
  array placement;
- header and entry-array CRC corruption;
- partition range, usable-range, overlap and duplicate-GUID errors;
- malformed UTF-16 names and non-zero unused entries;
- zero unique GUIDs;
- 512-byte and 4096-byte logical-block fixtures;
- 256-byte entry arrays, above the 128-byte minimum;
- CRC across multiple logical blocks and across split updates;
- zero callbacks when a late entry is malformed or when the copies disagree;
- injected transport errors at a header, at an entry array and at both copies;
- recovery reported when the other copy fails a read.

The tests use deterministic in-memory devices. They do not prove behavior on a
real controller or physical disk.

## 10. QEMU validation

The `block-test` kernel boots from the consolidated ISO with a disposable
1 MiB i440fx disk. `core/test_boot.py` builds this image deterministically:

- 2048 logical blocks of 512 bytes;
- a pure protective MBR;
- primary header at LBA 1 and entry array at LBA 2;
- backup entry array at LBA 2015 and header at LBA 2047;
- usable range 34 through 2014;
- `NOVA-BOOT` at LBA 34 through 511;
- `NOVA-DATA` at LBA 513 through 1023;
- valid header and entry-array CRCs for both copies.

The ATA transport reads the disk through `BlockReader`; the kernel parses the
protective MBR, both headers, both entry arrays and the populated entries. The
serial log must contain:

```text
[GPT] Protective MBR valid.
[GPT] Primary header valid.
[GPT] Backup header valid.
[GPT] Copy status: both valid.
[GPT] Partition count: 2
[GPT] Partition 0 name: NOVA-BOOT
[GPT] Partition 1 name: NOVA-DATA
[GPT] GPT validation complete; no write command issued.
```

The same boot then reads `NOVA-DATA` through the bounded partition view, which
is described in [PARTITION-VIEW.md](PARTITION-VIEW.md).

The harness computes the image SHA-256 before and after boot and fails if it
changes. The image is deleted after the test. The normal, exception and
page-fault kernels contain no GPT marker; the build and boot harness reject
`[GPT]` output from ordinary boot.

## 11. Explicit limitations

- No GPT writes, repair, restore, promotion or backup reconstruction.
- No hybrid MBR support and no MBR-only partition fallback.
- No partition mounting and no filesystem. The bounded partition view is a
  separate read-only layer.
- No interpretation of partition-type semantics or attribute bits.
- No support for GPT revision other than 1.0.
- No support for logical blocks outside 512 to 4096 bytes.
- No support for more than 128 populated partitions or more than 4096 scanned
  entries in this milestone.
- No physical-hardware validation. All runtime evidence is from QEMU.
- The parser is compiled into the kernel only through the `block-test` feature.
  Ordinary boot does not invoke it.
