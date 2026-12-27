# Read-Only FAT Directory Enumeration

**Status:** Long-filename support is implemented, host-tested, QEMU-verified
and CI-verified at `c0f2969` (run `49432990430`). Directory name metadata
validation passed CI at `442c70b` (run `49443455012`, all six jobs).
Read-only file-content reading and absolute path resolution now build on this
layer; see [FAT-FILE-READING.md](FAT-FILE-READING.md) and
[FAT-PATH-RESOLUTION.md](FAT-PATH-RESOLUTION.md). This is a read-only
filesystem submilestone below the roadmap's desktop phases. This layer itself
does not mount a volume; a separate validated read-only mount boundary now
exists in [FAT-MOUNT.md](FAT-MOUNT.md). This enumeration layer remains
read-only; the separate bounded FAT32 writer and paged `DirectoryPage`
streaming path are documented in
[STORAGE-ARCHITECTURE.md](../storage/STORAGE-ARCHITECTURE.md).
**Last reviewed:** 2026-12-22

## 1. Scope and layer boundary

The directory layer extends the validated FAT stack:

```text
BlockDevice transport
  -> BlockReader
  -> gpt::parse into a caller-owned PartitionList
  -> PartitionView for one validated entry
  -> nova_storage::fat::validate -> FatVolume
  -> nova_filesystem::fat::FatTable
  -> read-only directory enumeration with short and long names
```

`nova-storage` owns block geometry, GPT, the partition boundary and FAT
boot-sector metadata. `nova-filesystem` owns FAT entries, cluster chains,
short directory entries and long-filename reconstruction. The directory code
cannot use a raw disk or a plain `BlockDevice`; it reads through the same
borrowed `PartitionView` as the table it extends.

## 2. Root and subdirectory sources

| Variant | Root directory source |
| --- | --- |
| FAT12 | Fixed region from `BPB_RootEntCnt` and `BPB_RsvdSecCnt` |
| FAT16 | Fixed region from `BPB_RootEntCnt` and `BPB_RsvdSecCnt` |
| FAT32 | Cluster chain from the validated `BPB_RootClus` |

A subdirectory is a cluster chain reached from a validated directory entry.
The caller passes its start [`Cluster`] to `enumerate_cluster_directory`.

## 3. Public API

The short-name API is unchanged:

```rust
pub fn enumerate_root_directory<F>(
    &mut self,
    visitor: F,
) -> Result<DirectorySummary, DirectoryError<D::Error>>
where
    F: FnMut(&DirectoryEntry);

pub fn enumerate_cluster_directory<F>(
    &mut self,
    start: Cluster,
    visitor: F,
) -> Result<DirectorySummary, DirectoryError<D::Error>>
where
    F: FnMut(&DirectoryEntry);
```

Two methods add long names:

```rust
pub fn enumerate_root_directory_with_long_names<F>(
    &mut self,
    visitor: F,
) -> Result<DirectorySummary, DirectoryError<D::Error>>
where
    F: for<'a> FnMut(DirectorySlot<'a>);

pub fn enumerate_cluster_directory_with_long_names<F>(
    &mut self,
    start: Cluster,
    visitor: F,
) -> Result<DirectorySummary, DirectoryError<D::Error>>
where
    F: for<'a> FnMut(DirectorySlot<'a>);
```

`DirectorySlot` carries the short `DirectoryEntry` by value and an optional
`LongName<'a>`. A slot without an LFN sequence has `long_name() == None`.

- `ShortName::raw()` returns the eleven effective name bytes. `base()` and
  `extension()` return trimmed slices. Names are OEM bytes.
- `LongName::units()` returns the reconstructed name as a `&[u16]` slice.
  `len()` and `is_empty()` are provided.
- The view borrows the enumeration accumulator. It is valid only for the
  duration of the callback and is never copied per entry.
- `DirectorySummary::long_names()` counts reported entries that had a valid
  long name. `skipped` counts deleted, long-name and volume-label slots that
  were not reported.

## 4. Long-name entry structure

A long-name slot is 32 bytes:

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 1 | Ordinal in bits 0 to 4 and the last-entry flag in bit 6 (`0x40`) |
| 1 | 10 | Five UTF-16 code units (name positions 1 to 5) |
| 11 | 1 | Attribute; must be `0x0F` |
| 12 | 1 | Type; must be zero |
| 13 | 1 | Checksum of the associated short name |
| 14 | 12 | Six UTF-16 code units (name positions 6 to 11) |
| 26 | 2 | First cluster; must be zero |
| 28 | 4 | Two UTF-16 code units (name positions 12 and 13) |

A slot is treated as a long-name slot only when its low six attribute bits are
`0x0F`. The parser then checks the exact attribute value, the type field, the
first-cluster field and the ordinal. A value such as `0x4F` is rejected as a
long-name slot with reserved bits set; it is never reported as a short entry.

## 5. Sequence validation

LFN slots appear in descending ordinal order: the highest ordinal first, with
the last-entry flag set, then ordinals descending to one, then the short
entry. The parser enforces:

- Ordinal range 1 to 20. The first slot must set the last-entry flag.
- Later slots must not set the last-entry flag.
- The next ordinal must be exactly one less than the previous ordinal.
- A gap, a repeat, an increase or an extra slot is an error.
- The sequence must be complete before the short entry arrives.
- The short entry must follow immediately. Its stored eleven name bytes must
  match the stored checksum.
- Deleted slots, volume-label slots, the end marker and the end of the
  directory data interrupt a pending sequence and are explicit errors.
- A sequence is never associated with a later, unrelated short entry.

The checksum is the FAT algorithm: for each of the eleven stored short-name
bytes, rotate the running sum right by one bit and add the byte. The `0x05`
first-byte escape is checksummed as stored. `long_name_checksum` is public and
is tested against a fixed vector and an independent shift-based reference.

## 6. UTF-16 reconstruction and limits

The parser copies the thirteen code units of every slot into a fixed
accumulator at the offset for that ordinal, so on-disk order does not matter.
After the sequence is complete:

- The name is the units before the first `0x0000` terminator.
- After the terminator every remaining unit must be `0xFFFF` padding.
- `0xFFFF` before any terminator is an error.
- A name with no terminator is valid only when every unit is a name unit.
  This happens when the length is an exact multiple of thirteen.
- The name must not be empty and must not exceed 255 UTF-16 code units.
- UTF-16 structure is validated. A high surrogate must be followed by a low
  surrogate, and a low surrogate must not appear alone. Valid surrogate pairs
  are preserved as two code units.
- No truncation and no character replacement occurs. The units are returned
  unchanged.

State survives sector boundaries: the accumulator lives across every slot of
the directory, so a sequence that starts in one sector and ends in the next is
reconstructed normally.

## 7. Short-entry validation audit

The short-entry parser validates both the entry fields and the stored 8.3
name:

- First byte `0x00` is the end-of-directory marker.
- First byte `0xE5` is a deleted slot. It is skipped before name validation.
- A slot with the volume-label bit (`0x08`) is skipped.
- Reserved attribute bits 6 and 7 are rejected.
- The base name must contain at least one non-space byte. An all-space base is
  `DirectoryEntryError::EmptyShortName`.
- Spaces are valid only as trailing padding in the base and extension. A space
  followed by a non-space byte is rejected with
  `DirectoryEntryError::InvalidShortNamePadding { offset }`; this covers
  leading spaces, embedded spaces and a space in the extension before a
  character. An empty extension (three spaces) is valid.
- Base and extension bytes must be FAT-valid: ASCII letters, digits, the
  allowed symbols `$ % ' - _ @ ~ \` ! ( ) { } ^ # &`, and any OEM byte from
  `0x80` to `0xFF`. Lowercase letters are kept unchanged. Control bytes below
  `0x20` (except the first-byte escape), `0x7F` and the forbidden characters
  `" * + , / : ; < = > ? [ \ ] |` are rejected with
  `DirectoryEntryError::InvalidShortNameCharacter { offset, byte }`.
- The `0x05` first-byte escape is allowed only in the first base-name byte and
  becomes `0xE5` in the reported name. The stored `0x05` byte is still used for
  the long-name checksum. A literal first byte `0xE5` is always a deleted slot.
- A dot is allowed only in the exact `.` and `..` names. Any other dot is
  rejected as a forbidden character. `.` and `..` must carry the directory
  attribute; otherwise the entry is `DirectoryEntryError::DotNameWithoutDirectory`.
- A non-zero first cluster below two or above the validated last cluster is
  rejected.
- A directory entry must have file size zero.
- A file entry with a non-zero size and cluster zero is rejected.
- A directory entry other than `.` and `..` must have a first cluster.
  `..` in a root directory is allowed to store cluster zero; this keeps the
  legitimate root parent reference.
- `.` and `..` are reported as ordinary short entries.

The validator never restricts names to ASCII. OEM names remain raw bytes in
`ShortName`, so valid on-disk names that need another code page are accepted
and preserved. They are reported as bytes because the API does not decode
text; this is a display limitation, not malformed metadata.

### 7.1 Long-name ordinal reserved bits

The long-name sequence-number byte has three parts: bits 0 to 4 hold the
ordinal, bit 6 is the last-entry flag and bits 5 and 7 are reserved. The parser
rejects any slot whose byte has bit 5 or bit 7 set with
`LongNameError::ReservedOrdinalBits { raw }`. The check runs before the
ordinal is masked, in the first slot and in every later slot of a sequence.
Valid ordinals 1 to 20 and the last-entry flag are unchanged.

## 8. Bounds and chain policy

- FAT12 and FAT16 root reads are bounded by `root_entry_count` and
  `root_dir_sectors`. The region must end inside the validated volume and the
  partition view.
- FAT32 root reads and every subdirectory use `validate_chain` before any
  directory data is read. A free, reserved, bad, out-of-range or cyclic chain
  fails with `DirectoryError::Chain` and no directory data is read.
- Every data sector is calculated from `first_data_sector`, the cluster number
  and `sectors_per_cluster` with checked `u64` arithmetic. The region must end
  inside the declared volume and the partition view.
- A fixed root reads at most its declared sector count. A cluster directory
  reads at most the validated chain length, and stops earlier at `0x00`.
- Every read uses a fresh `BlockReader` over the same `PartitionView`. No
  absolute device LBA is visible to filesystem code.
- The selected FAT copy is the same copy selected by `FatTable`; no other copy
  is read, compared or repaired.

## 9. Errors

| Error | Meaning |
| --- | --- |
| `DirectoryError::WrongVolume` | The start cluster belongs to another validated volume |
| `DirectoryError::RootUnavailable` | The validated variant has no usable root metadata |
| `DirectoryError::RegionOutsideVolume` | A fixed-root or cluster-data region leaves the volume/view |
| `DirectoryError::Chain` | The directory cluster chain is invalid |
| `DirectoryError::ChainLengthMismatch` | A defensive length check failed after validation |
| `DirectoryError::Read` | A directory sector read failed with both LBAs and the transport error |
| `DirectoryError::Entry` | One short slot is malformed; the slot index is included |
| `DirectoryError::LongName` | One long-name sequence is malformed; start slot, found slot and typed error are included |
| `DirectoryError::ArithmeticOverflow` | A checked sector or offset calculation overflowed |

`LongNameError` separately names a missing or duplicate last-entry flag,
reserved ordinal bits, an invalid ordinal, an out-of-order ordinal, an extra
slot, an invalid attribute, a non-zero type or cluster field, a checksum
mismatch, an incomplete sequence, interruption by a deleted slot or volume
label, a missing short entry, an empty name, a name above 255 units, an
invalid surrogate, missing termination and invalid padding.

`DirectoryEntryError` names reserved attributes, an invalid first cluster, a
non-zero directory size, a file size without a cluster, a non-dot directory
without a cluster, an empty short-name base, a forbidden short-name character,
invalid short-name padding and a dot name without the directory attribute.

Every long-name failure aborts the enumeration. Earlier valid entries may
already have been delivered to the callback, so enumeration is not
transactional. No malformed directory returns a successful
`DirectorySummary`.

## 10. Memory and allocation

The layer is `no_std` and allocates nothing. The long-name accumulator is a
fixed `[u16; 260]` inside the traversal state, and the name view is a borrowed
slice of it. Each directory sector uses the existing 4 KiB aligned block
buffer. Stack use is bounded and independent of directory size. No `unsafe`
code is present.

## 11. Host tests

`cargo test -p nova-filesystem` runs 77 tests. The directory additions cover:

- The checksum vector and an independent reference implementation.
- One-entry, two-entry, three-entry and maximum-length names.
- A name that exactly fills thirteen units and has no terminator.
- Non-ASCII code units, a valid surrogate pair and a cross-sector sequence.
- Long names in FAT12, FAT16 and FAT32 roots and subdirectories.
- Long names through the plain short-name API and through the slot API.
- A short-name slot with no long name and correct `None` results.
- Every listed malformed case: missing and duplicate last flags, invalid,
  missing, repeated and increasing ordinals, an extra slot, checksum changes
  inside a sequence and against an unrelated short entry, invalid attribute,
  non-zero type and cluster, lone or malformed surrogates, missing terminator,
  character after the terminator, empty name, 260-unit name, deleted and
  volume-label interruptions, a malformed short entry, the end marker, and a
  sequence at the end of a cluster chain.
- A directory entry without a cluster, while `..` with cluster zero remains
  valid.
- Reserved ordinal bits 5 and 7 in the first and later slots, plus valid
  ordinals and the last-entry flag.
- Valid short-name padding, allowed symbols, lowercase, OEM bytes and the
  `0x05` escape with a long name.
- Empty base names, invalid padding, forbidden characters, misplaced dots and
  dot names without the directory attribute, plus deleted and volume-label
  slots skipped before validation.
- Exact fixed-root sector reads, FAT32 chain reads and recorded LBAs.

The tests use the actual `BlockReader -> gpt::parse -> PartitionView ->
fat::validate -> FatTable` path and record every absolute LBA the transport
sees.

## 12. QEMU fixture and evidence

The disposable 40 MiB GPT image gives each FAT partition a deterministic root
and subdirectory layout:

- The root contains a volume label, a deleted slot, one-entry and two-entry
  long-name sequences, a filler run and a terminator. The reported entries are
  `HELLO.TXT`, `DATA.BIN`, `SUBDIR`, `SYSTEM.SYS` and `TAIL.TXT`.
- `HELLO.TXT` has the thirteen-unit name `Café Menu.txt`, which exactly fills
  one slot and has no terminator.
- `TAIL.TXT` has the 25-unit name `Cross Sector Long Name.txt`. Its sequence
  starts in the last slot of the first root sector and ends in the next sector.
- The subdirectory has `.`, `..` and `INNER.TXT` with the name
  `Rocket 🚀 Launch.bin`, which contains a surrogate pair.
- The FAT12 and FAT16 subdirectories also contain `LAST.BIN` with the 35-unit
  three-entry name `A Rather Long Subdirectory Name.bin`.
- Cluster 48 (FAT12/FAT16) and cluster 49 (FAT32) hold a deliberately
  malformed sequence whose checksum does not match its short entry.

The block entry prints every short entry, its long-name code units and a
summary per variant. Observed lines include:

```text
[FAT] FAT12 root directory: entries=5 skipped=13 clusters=0 long=2 terminator=yes.
[FAT] FAT12 directory 2: entries=4 skipped=32 clusters=3 long=2 terminator=yes.
[FAT] FAT32 root directory: entries=5 skipped=13 clusters=2 long=2 terminator=yes.
[FAT] FAT32 directory 48: entries=3 skipped=2 clusters=1 long=1 terminator=yes.
[FAT] FAT12 malformed directory 48: failed long-name-checksum.
[FAT] FAT32 malformed directory 49: failed long-name-checksum.
[FAT] Read-only FAT long-name reconstruction complete.
```

The harness compares every short name, attribute, cluster, size and UTF-16
unit with an independent fixture table. It checks every summary, requires the
malformed fixture to fail with the expected reason, and keeps the existing
GPT, partition, payload and image-SHA checks. The full local
`nova boot-test --all` suite passed the then-defined six entries. Ordinary, exception and
page-fault kernels emit no `[FAT]` marker.

Local evidence:

- `cargo test -p nova-filesystem`: 77 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 849 passed, 0 failed in 44
  suites.
- Host and freestanding Clippy with `-D warnings`: pass.
- Disposable image SHA-256 before and after the block test:
  `ff952058d7d9d845dd50e7c8f5fea06f0f608a7ccf38747d21a961edf1c4eed0`.
  It is unchanged.
- ISO staging and final allowlist: pass. The ISO contains only boot, kernel
  and boot-catalogue files; branding, badges and documentation are absent.
- Candidate ISO: 19,709,952 bytes, SHA-256
  `704ccd688bbace566199c3579a39d31a8dccf4b2b68a1cd5cb2da10750a2fc52`.
  It was not promoted. The known-good ISO remains 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- The implementation and documentation baseline is `c0f2969` (run
  `49432990430`, all six jobs). The earlier directory baseline is `7c5ad51`
  (run `49423303395`, all six jobs).

## 13. Limits

- File-content streaming is provided separately by `FileReader`; see
  [FAT-FILE-READING.md](FAT-FILE-READING.md). Path resolution and path-based
  file opening are provided separately; see
  [FAT-PATH-RESOLUTION.md](FAT-PATH-RESOLUTION.md). Directory enumeration
  itself still has no mount, VFS, cache or permissions model; the separate
  read-only mount/handle layer is [FAT-MOUNT.md](FAT-MOUNT.md).
- No text decoding, display conversion, Unicode normalization, timestamps or
  creation metadata. Long names stay as UTF-16 code units.
- This layer has no mount, VFS, cache, permissions model or file descriptor
  table. The separate read-only mount layer provides bounded file handles
  (`ReadOnlyFatMount`) and is exercised in the block-test entry.
- No FAT copy comparison, repair, formatting or recovery.
- No write path.
- Only FAT12, FAT16 and FAT32; not exFAT or NTFS.
- Synthetic emulated ATA only; physical hardware is not verified.
- Dot entries are reported and are not filtered automatically.
- A directory chain is validated before its data is read, but a cycle is
  reported as a traversal limit and its members are not named.
- Existing enumeration callbacks cannot request early termination; the
  internal path lookup uses an early-stop visitor.
- Enumeration is not transactional.

## 14. Next step

Read-only file-content access is implemented in `nova_filesystem::fat::file`;
see [FAT-FILE-READING.md](FAT-FILE-READING.md). Read-only path resolution is
implemented in `nova_filesystem::fat::path`; see
[FAT-PATH-RESOLUTION.md](FAT-PATH-RESOLUTION.md). The read-only mount boundary
that binds one validated volume to bounded file handles is implemented in
`nova_filesystem::fat::mount`; see [FAT-MOUNT.md](FAT-MOUNT.md). It is exercised
by the block-test QEMU entry, still without a write path or a general VFS. Next
work outside this layer is a VFS or application-facing read-only file
interface and filesystem-backed ELF loading; trust boundaries must remain and
validated objects must never be fabricated.

[Back to top](#read-only-fat-directory-enumeration)
