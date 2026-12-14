# Read-Only FAT Directory Enumeration

**Status:** Implemented, host-tested, QEMU-verified and CI-verified at
`880e0f8` (run `49422208704`). It is a read-only filesystem submilestone below
the roadmap's desktop phases. No file content is read, no volume is mounted and
no write path exists.
**Last reviewed:** 2026-12-14

## 1. Scope and layer boundary

The directory layer extends the validated FAT stack:

```text
BlockDevice transport
  -> BlockReader
  -> gpt::parse into a caller-owned PartitionList
  -> PartitionView for one validated entry
  -> nova_storage::fat::validate -> FatVolume
  -> nova_filesystem::fat::FatTable
  -> read-only directory enumeration
```

`nova-storage` owns block geometry, GPT, the partition boundary and FAT
boot-sector metadata. `nova-filesystem` owns FAT entries, cluster chains and
short directory entries. The directory code cannot use a raw disk or a plain
`BlockDevice`; it reads through the same borrowed `PartitionView` as the table
it extends.

## 2. Root and subdirectory sources

| Variant | Root directory source |
| --- | --- |
| FAT12 | Fixed region from `BPB_RootEntCnt` and `BPB_RsvdSecCnt` |
| FAT16 | Fixed region from `BPB_RootEntCnt` and `BPB_RsvdSecCnt` |
| FAT32 | Cluster chain from the validated `BPB_RootClus` |

A subdirectory is a cluster chain reached from a validated directory entry.
The caller passes its start [`Cluster`] to `enumerate_cluster_directory`.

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

The callback receives each valid short entry in directory order. Enumeration
has no allocation, no early-stop signal and no return to the caller until the
directory terminator, the fixed-root entry limit or the validated chain end is
reached. A caller that needs only a prefix can ignore later entries.

## 3. Entry format and policy

A directory is an array of 32-byte slots. The parser applies these rules:

- First byte `0x00` is the end-of-directory marker. Enumeration stops before
  interpreting that slot.
- First byte `0xE5` is a deleted slot. It is counted as skipped and is never
  interpreted.
- A slot whose attribute low six bits are `0x0F` is a long-filename slot. It is
  skipped; long names are not reconstructed or validated as a sequence.
- A slot with the volume-label bit (`0x08`) set is skipped.
- Attribute bits 6 and 7 are reserved. A slot that sets either bit is rejected
  with `DirectoryEntryError::InvalidAttributes`.
- The short name is the eleven on-disk bytes (eight base, three extension),
  trimmed of trailing spaces for display. The `0x05` first-byte escape is
  returned as `0xE5`; names remain OEM bytes and are not Unicode-decoded.
- The first cluster is the high word at offset 20 and the low word at offset 26.
  A stored zero becomes `None`. A non-zero value below two or above the
  validated last cluster is rejected.
- A directory entry must have file size zero. A non-zero size is rejected.
- A file entry with a non-zero size and cluster zero is rejected.
- Dot names `.` and `..` are ordinary short entries and are reported. The
  caller decides whether to filter them.
- A full fixed root or a chain with no `0x00` marker is valid. The summary
  reports `terminator_found = false` in that case.

`ShortName::raw()` returns the eleven effective name bytes. `base()` and
`extension()` return the trimmed slices. `DirectoryEntry` exposes the attribute
flags, the validated first cluster, the stored cluster number and the file size.
Timestamps, creation data and long names are not exposed.

## 4. Bounds and chain policy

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

`DirectorySummary` reports the number of valid entries, skipped deleted,
long-filename and volume-label slots, data clusters read and whether a
terminator was found. `clusters` is zero for a fixed FAT12/FAT16 root.

## 5. Errors

| Error | Meaning |
| --- | --- |
| `DirectoryError::WrongVolume` | The start cluster belongs to another validated volume |
| `DirectoryError::RootUnavailable` | The validated variant has no usable root metadata |
| `DirectoryError::RegionOutsideVolume` | A fixed-root or cluster-data region leaves the volume/view |
| `DirectoryError::Chain` | The directory cluster chain is invalid |
| `DirectoryError::ChainLengthMismatch` | A defensive length check failed after validation |
| `DirectoryError::Read` | A directory sector read failed with both LBAs and the transport error |
| `DirectoryError::Entry` | One slot is malformed; the slot index is included |
| `DirectoryError::ArithmeticOverflow` | A checked sector or offset calculation overflowed |

`DirectoryEntryError` separately names reserved attributes, an invalid first
cluster, a non-zero directory size and a non-zero file size without a cluster.
No malformed directory returns a successful `DirectorySummary`.

## 6. Host tests

`cargo test -p nova-filesystem` runs 31 tests. The directory additions cover:

- FAT12 and FAT16 fixed roots, with a volume label, deleted slot, long-filename
  slot, empty file, multi-cluster file entry, two directories and an escaped
  first name byte.
- FAT32 root enumeration across three validated clusters, ending at the chain
  end without a terminator.
- A multi-cluster subdirectory on all three variants, including `.` and `..`.
- A single-cluster directory that stops at its first terminator.
- Wrong-volume start rejection.
- A malformed directory chain rejected before any data sector is read.
- Malformed entries: reserved attributes, cluster 1, non-zero directory size
  and file size without a cluster.
- Exact fixed-root sector reads and all new error descriptions.

The tests use the actual `BlockReader -> gpt::parse -> PartitionView ->
fat::validate -> FatTable` path and record every absolute LBA the transport
sees.

## 7. QEMU fixture and evidence

The disposable 40 MiB GPT image now gives each FAT partition a deterministic
root and subdirectory layout:

- Root special slots exercise a volume label, a deleted entry and a long-name
  entry; the reported short entries are `HELLO.TXT`, `DATA.BIN`, `SUBDIR`,
  `SYSTEM.SYS` and `TAIL.TXT`.
- FAT12 and FAT16 roots use their fixed regions and read two root sectors.
  The root has no chain clusters in the summary.
- The FAT32 root uses the validated chain `2 -> 3 -> 4` and reads the first two
  data clusters before its terminator.
- The FAT12 and FAT16 `SUBDIR` is the chain `2 -> 3 -> 4`; its entries span
  all three clusters and it ends with a terminator.
- The FAT32 `SUBDIR` is the single cluster 48 and reads one cluster.

The block entry prints every short entry and a summary per variant. Observed
lines include:

```text
[FAT] FAT12 root directory: entries=5 skipped=12 clusters=0 terminator=yes.
[FAT] FAT12 directory 2: entries=4 skipped=29 clusters=3 terminator=yes.
[FAT] FAT32 root directory: entries=5 skipped=12 clusters=2 terminator=yes.
[FAT] FAT32 directory 48: entries=3 skipped=0 clusters=1 terminator=yes.
[FAT] Read-only FAT directory enumeration complete.
```

The harness compares every entry name, attribute, cluster and size with an
independent fixture table, and checks each summary. It also requires the
existing GPT, partition, payload and image-SHA checks. The full local
`nova boot-test --all` suite passed all six entries. Ordinary, exception and
page-fault kernels emit no `[FAT]` marker.

Local evidence:

- `cargo test -p nova-filesystem`: 31 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 803 passed, 0 failed in 44
  suites.
- Host and freestanding Clippy with `-D warnings`: pass.
- Candidate ISO: 19,605,504 bytes, SHA-256
  `3f56b32f091c8bdfea880d7e6552bc2f95f594940eaeb0263d2a105439bc50ad`.
  It was not promoted. The known-good ISO remains 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- The implementation commit is `caf0f38`; the implementation and close-out
  are CI-verified at `880e0f8` (run `49422208704`), which passed all six jobs.

## 8. Limits

- No file opening, file-content reads or file-size verification.
- No long-filename reconstruction, Unicode decoding, timestamps or creation
  metadata.
- No mount, VFS, cache, permissions model or path resolution.
- No FAT copy comparison, repair, formatting or recovery.
- No write path.
- Only FAT12, FAT16 and FAT32; not exFAT or NTFS.
- Synthetic emulated ATA only; physical hardware is not verified.
- Dot entries are reported and are not filtered automatically.
- A directory chain is validated before its data is read, but a cycle is
  reported as a traversal limit and its members are not named.
- The callback cannot request early termination; the complete bounded
  directory is scanned.

## 9. Next step

Read-only file-content access is next. It must consume a validated
`DirectoryEntry`, validate the file cluster chain through the existing table
layer, bound every data read to the volume and partition view, reject the root
and dot entries where appropriate, and add its own host and QEMU evidence. It
must not add a write path or mount a volume that the metadata layer rejected.

[Back to top](#read-only-fat-directory-enumeration)
