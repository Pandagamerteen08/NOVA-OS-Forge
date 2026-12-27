# Read-Only GPT Validation

**Status:** Phase 4 items 2 and 4 are implemented, host-tested and
QEMU-verified. The parser publishes partitions only through a bounded,
caller-owned list, so a partial table is never reported as a valid one. This
read-only validator has no GPT write or repair path; the installer has a
separate bounded GPT creation writer (`crates/storage/src/gpt_write.rs`). GPT itself does not
mount; this parser feeds the bounded partition view in
[PARTITION-VIEW.md](PARTITION-VIEW.md), which in turn feeds read-only FAT
metadata validation in [FAT-VALIDATION.md](FAT-VALIDATION.md) and the separate
validated read-only mount boundary in [FAT-MOUNT](../filesystems/FAT-MOUNT.md).
**Last reviewed:** 2026-12-14

## 1. Purpose and scope

`nova_storage::gpt` reads and validates a GUID Partition Table through the
existing `BlockReader`. It reports validated metadata and up to 128 populated
partition entries into a caller-provided `PartitionList`. It does not expose a
write method and does not access hardware except through `BlockDevice`.

The parser is `no_std`, allocation-free and bounded:

- One aligned 4096-byte block buffer is reused for every read, plus one
  4096-byte block cache and one 128-byte entry chunk.
- The partition set lives in the caller's `PartitionList`, which holds at most
  128 entries. Nothing else grows with disk-controlled data.
- The parser does not assume that the complete entry array fits in one block.
- No recursion, heap allocation or unsafe code is used.

The implementation is in `crates/storage/src/gpt.rs`. The ATA block-test
integration is in `kernel/src/drivers/ata.rs`.

## 2. Public API

```rust
pub fn parse<D: BlockDevice>(
    reader: &mut BlockReader<D>,
    partitions: &mut PartitionList,
) -> Result<GptInfo, GptError<D::Error>>;
```

`PartitionList` is caller-owned storage:

```rust
pub const MAX_PARTITIONS: usize = 128;

impl PartitionList {
    pub const fn new() -> Self;
    pub const fn capacity(&self) -> usize;
    pub const fn len(&self) -> usize;
    pub const fn is_empty(&self) -> bool;
    pub fn get(&self, position: usize) -> Option<&PartitionEntry>;
    pub fn iter(&self) -> core::slice::Iter<'_, PartitionEntry>;
    pub fn clear(&mut self);
}
```

`PartitionEntry` is one entry that the parser accepted. Its fields are private
and it is constructed only inside the parser module, so no caller can build
one:

```rust
impl PartitionEntry {
    pub const fn index(&self) -> u32;
    pub const fn type_guid(&self) -> Guid;
    pub const fn unique_guid(&self) -> Guid;
    pub const fn first_lba(&self) -> u64;
    pub const fn last_lba(&self) -> u64;
    pub const fn block_count(&self) -> u64;
    pub const fn attributes(&self) -> u64;
    pub const fn name(&self) -> &PartitionName;
}
```

`GptInfo` contains the block size and count, disk GUID, usable-LBA range,
populated partition count and `CopyStatus`. `CopyStatus` distinguishes
`BothValid`, `PrimaryOnly { backup }` and `BackupOnly { primary }`, where the
defect is `CopyDefect::Invalid` or `CopyDefect::Unreadable`. `GptError<E>`
preserves the transport error in `GptError::Read` and gives a specific
validation error for malformed disk data. `description()` returns a short
diagnostic suitable for the serial log; the caller still receives the full
structured error.

## 3. Enumeration contract

The parser has no callback. It writes into the list and the list is the only
output:

1. `parse` clears the caller's list before it reads anything.
2. It validates the MBR, both headers and both entry-array CRCs.
3. It decodes every entry of the selected array, validates each entry and
   stores it in the list.
4. It recalculates the array CRC over exactly the bytes used to build the
   list and compares that value with the selected header.
5. Only then does it return `Ok(GptInfo)`.

Every error path clears the list again. The contract is therefore:

- An empty list always means "no validated partitions".
- A non-empty list always means "this exact set passed validation".
- A duplicate GUID, an overlap, a malformed name, a non-zero unused entry, a
  read failure or a changed array block cannot publish an earlier entry,
  because nothing is published until the whole array passes.
- A caller cannot observe a partially enumerated table, and a failed read
  cannot be mistaken for success.

### 3.1 Why the CRC is calculated twice

`parse` verifies each copy's entry-array CRC before it compares the copies, and
then recalculates the same CRC while it collects the entries. The second
calculation covers exactly the bytes that produce the stored entries.

A device that returns different bytes for the same LBA between those two reads
produces `GptError::EntryArrayChanged` and an empty list. Without the second
calculation, an entry could be stored from bytes that the verified CRC never
covered.

### 3.2 Remaining device assumption

The parser still assumes that a device returns stable bytes for the header
blocks within one `parse` call. Headers are read once per copy, so a header
mutation between the read and the check cannot be detected by any parser that
does not cache the whole table. This is a documented device assumption, not a
guarantee. The entry array, which is the larger and more exposed structure, is
covered by the double CRC.

## 4. Protective MBR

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

## 5. GPT header validation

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
A short final block contributes only the declared bytes; the unused tail of
that block is outside the CRC and is not validated.

## 6. CRC32

GPT requires the IEEE CRC32 used by Ethernet and zlib: reflected polynomial
`0xEDB88320`, initial value `0xFFFFFFFF`, and final XOR `0xFFFFFFFF`.

`Crc32` supports streaming updates. Known-answer tests cover the standard
`123456789` vector (`0xCBF43926`), the empty string, and a calculation split
across two updates. The header CRC is calculated over the first 92 bytes after
zeroing the CRC field. The entry-array CRC is calculated over the declared
array bytes, not the rounded-up blocks.

## 7. Partition-entry validation

An entry is 128 bytes plus an optional extension region. The declared entry
size is a multiple of 128 bytes.

- The first 128 bytes hold the type GUID, unique GUID, first and last LBA,
  attributes and the 36-code-unit UTF-16LE name.
- Bytes 128 and above are extension bytes. They are covered by the array CRC
  and are never interpreted. The parser does not invent semantics for them.
- An entry is unused when its type GUID is zero. An unused entry must be zero
  across its whole declared size, including the extension bytes. Any non-zero
  byte is rejected as `UnusedEntryNotZero`.
- A populated entry may carry non-zero extension bytes. They are accepted,
  covered by the CRC and ignored by the partition model.

For a populated entry:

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

Populated ranges are checked pairwise against the entries already stored in the
list. A shared inclusive block is rejected as `PartitionOverlap`. Duplicate
unique GUIDs are rejected. A table with more than 128 populated partitions is
rejected with `TooManyPopulatedPartitions` rather than silently truncated.
Unused entries do not consume list slots.

Because the entry size and the logical-block size are both multiples of 128
bytes, an entry cannot cross a block boundary with the supported block sizes.
The reader still handles a crossing slice, so a future block size does not
break the decoder.

## 8. Primary and backup policy

The parser never writes either GPT copy. Its recovery policy is:

1. Validate each header and its own entry array independently.
2. If both copies are valid, compare the disk GUID, usable range, entry count,
   entry size, declared entry-array CRC and calculated entry-array CRC. A
   mismatch is `CopiesDisagree` and publishes nothing.
3. If only the primary copy is valid, report
   `PrimaryOnly { backup: CopyDefect::Invalid }` and validate partitions from
   the primary entry array.
4. If only the backup copy is valid, report
   `BackupOnly { primary: CopyDefect::Invalid }` and validate partitions from
   the backup entry array.
5. If one copy is readable and the other copy fails a read, accept the readable
   copy and report the defect as `CopyDefect::Unreadable`.
6. If both copies fail with read errors, return
   `BothCopiesFailed { primary, backup }`, which keeps both `ReadError` values,
   both failing LBAs and both transport errors.
7. If one copy fails a read and the other fails validation, return the read
   error. A device fault is never reported as an ordinary malformed table.
8. If both copies fail validation, return `NoValidCopy`.

The transport error for a copy that failed a read is kept only when that
failure is fatal. When the other copy saves the parse, the list and
`CopyStatus` report that the copy was unreadable, but the device error for that
copy is not retained. Callers that need it must re-read the copy; no error is
silently replaced by a validation error.

This is a safe read policy, not a repair policy. A damaged primary is accepted
only when the backup passes its own reciprocal-location, bounds, CRC and
agreement checks. A backup header is never accepted merely because it exists
at the last LBA. The parser does not reconstruct, rewrite or promote a copy.

## 9. Resource bounds

| Bound | Value | Reason |
| --- | ---: | --- |
| Logical block size | 512 to 4096 bytes | `Geometry` accepts these powers of two. |
| Header size | 92 bytes | Only GPT revision 1.0 is supported. |
| Entry size | at least 128, multiple of 128 | Required on-disk alignment and the parsed fixed prefix. |
| Entry count scanned | at most 4096 | Prevents a disk-controlled unbounded scan. |
| Populated partitions | at most 128 | Fixed `PartitionList` capacity. |
| Parser scratch storage | one 4096-byte block buffer, one 4096-byte cache, one 128-byte chunk | No allocation and no disk-controlled stack growth. |
| Partition storage | caller-owned `PartitionList`, about 17 KiB | Lives in `.bss` in the kernel, not on the 32 KiB kernel stack. |

## 10. Host tests

`cargo test -p nova-storage` ran 159 tests at the FS-1 record (163 in the current tree): 13 block-device, 43 GPT, 21
partition-view, 12 generic-range and 67 FAT-validation tests, plus three
`compile_fail` doctests. The GPT tests include:

- valid primary and backup copies;
- empty partition arrays and unused entries;
- primary-only and backup-only recovery, with invalid and unreadable defects;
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
- non-zero extension bytes in a populated entry, and in an unused entry;
- extension bytes that change the array CRC;
- a declared array that ends inside its final block, with a non-zero tail
  outside the CRC;
- CRC across multiple logical blocks and across split updates;
- no published partition when a late unused entry or the last entry is
  malformed, or when the copies disagree;
- an entry that claims the GPT metadata at LBA 2;
- a table with more populated partitions than the list can hold;
- injected transport errors at a header, at an entry array and at both copies;
- both transport errors kept when neither copy reads;
- a device that changes an early or a late entry between the CRC check and the
  collection pass, reported as `EntryArrayChanged`;
- a read failure on the last entry-array block during the collection pass;
- a failing parse that empties a list a previous parse filled;
- the validated entry path into `PartitionView`.

The tests use deterministic in-memory devices. They do not prove behavior on a
real controller or physical disk.

## 11. QEMU validation

The `block-test` diagnostic kernel boots from a temporary single-entry image
outside the repository with a disposable 40 MiB i440fx disk; the production
ISO contains only the single `NOVA OS` normal entry and kernel. `core/test_boot.py` builds this image deterministically:

- 81,920 logical blocks of 512 bytes;
- a pure protective MBR;
- primary header at LBA 1 and entry array at LBA 2;
- backup entry array at LBA 81,887 and header at LBA 81,919;
- usable range 34 through 81,886;
- `NOVA-BOOT` at LBA 34 through 511;
- `NOVA-DATA` at LBA 513 through 1023;
- `NOVA-FAT12` at LBA 2048 through 2111;
- `NOVA-FAT16` at LBA 2176 through 6338;
- `NOVA-FAT32` at LBA 8192 through 74,772;
- valid header and entry-array CRCs for both copies.

The ATA transport reads the disk through `BlockReader`; the kernel parses the
protective MBR, both headers, both entry arrays and the populated entries into
one static `PartitionList`. The serial log must contain:

```text
[GPT] Protective MBR valid.
[GPT] Primary header valid.
[GPT] Backup header valid.
[GPT] Copy status: both valid.
[GPT] Partition count: 5
[GPT] Partition 0 name: NOVA-BOOT
[GPT] Partition 1 name: NOVA-DATA
[GPT] Partition 2 name: NOVA-FAT12
[GPT] Partition 3 name: NOVA-FAT16
[GPT] Partition 4 name: NOVA-FAT32
[GPT] GPT validation complete; no write command issued.
```

The same boot then reads LBA 2 through a generic `BlockRange`, reads
`NOVA-DATA` through the bounded partition view described in
[PARTITION-VIEW.md](PARTITION-VIEW.md), and validates the three FAT volumes
through separate bounded views. See [FAT-VALIDATION.md](FAT-VALIDATION.md).

The harness computes the image SHA-256 before and after boot and fails if it
changes. The image is deleted after the test. The normal, exception and
page-fault kernels contain no GPT, partition or FAT marker; the build and boot
harness reject `[GPT]`, `[PARTITION]` and `[FAT]` output from ordinary boot.

## 12. Explicit limitations

- This validator has no GPT write, repair, restore, promotion or backup
  reconstruction; GPT creation is the separate installer `gpt_write` path.
- No hybrid MBR support and no MBR-only partition fallback.
- GPT does not mount, open directories or access files. The bounded partition
  view, FAT validators and read-only mount boundary are separate layers above
  it; see [FAT-MOUNT](../filesystems/FAT-MOUNT.md). The read-only layers have no
  write path.
- No interpretation of partition-type semantics, attribute bits or entry
  extension bytes.
- No support for GPT revision other than 1.0.
- No support for logical blocks outside 512 to 4096 bytes.
- No support for more than 128 populated partitions or more than 4096 scanned
  entries in this milestone.
- No physical-hardware validation. All runtime evidence is from QEMU.
- The parser is compiled into ordinary boot through the kernel's signed
  disk-backed `.nexe` loader, which reads the first FAT32 GPT partition
  read-only before services start; the `block-test` diagnostic entry exercises
  the full validation path and its markers.

[Back to top](#read-only-gpt-validation)
