# Read-Only FAT File Reading

**Status:** Implemented in `nova-filesystem`, host-tested, QEMU-verified
locally and CI-verified at `c1528f6` (run `49444770796`). The QEMU fixture and
checker are in `89f974e`. Path-based opening now builds on this layer through
`open_file_path*`; see [FAT-PATH-RESOLUTION.md](FAT-PATH-RESOLUTION.md). This
is a read-only filesystem submilestone below the roadmap's desktop phases. This
file layer itself does not mount a volume; the separate validated read-only
mount boundary is [FAT-MOUNT.md](FAT-MOUNT.md). No VFS exists; this read-only
layer has no write path (runtime FAT32 and NovaFS writers live in the trusted
storage service).

## 1. Purpose and architecture

This milestone gives NOVA its first real file-content read path. It uses the
existing validated layers without bypassing any boundary:

```text
BlockDevice -> BlockReader -> GPT -> PartitionView
            -> FatVolume -> FatTable -> DirectoryEntry -> FileReader
```

- `FatVolume` comes from `nova_storage::fat::validate` through one bounded
  `PartitionView`.
- `DirectoryEntry` comes from `FatTable::enumerate_root_directory` or
  `enumerate_cluster_directory`, so its name, cluster and size are already
  validated.
- `FileReader` borrows the same `FatTable`. Every data sector is read through
  the same borrowed `PartitionView` with partition-relative LBAs. No raw
  device access exists in the filesystem layer.
- FAT12, FAT16 and FAT32 use the existing entry decoder, copy selection and
  chain traversal. No storage logic is duplicated.

The layer is `no_std`, allocates nothing, uses no `unsafe` and has no write
operation.

## 2. Public API

```rust
impl<'a, D: BlockDevice> FatTable<'a, D> {
    pub fn open_file<'t>(
        &'t mut self,
        entry: &DirectoryEntry,
    ) -> Result<FileReader<'t, 'a, D>, FileError<D::Error>>;
}

pub struct FileReader<'t, 'v, D: BlockDevice> { /* private fields */ }

impl<'t, 'v, D: BlockDevice> FileReader<'t, 'v, D> {
    pub const fn file_size(&self) -> u64;
    pub const fn position(&self) -> u64;
    pub const fn remaining(&self) -> u64;
    pub const fn chain(&self) -> Option<ChainSummary>;
    pub const fn chain_length(&self) -> u64;
    pub fn read(&mut self, out: &mut [u8]) -> Result<usize, FileError<D::Error>>;
}
```

`open_file` accepts only a validated `DirectoryEntry`. The caller enumerates a
directory, keeps the entry it needs and opens it. `read` fills the
caller-owned buffer with up to `out.len()` bytes and returns the number
copied. It returns `Ok(0)` at end of file or when `out` is empty. A short read
occurs only at end of file. `chain()` returns the validated chain summary, or
`None` for an empty file with cluster zero.

A path-based convenience layer lives in `fat/path.rs`:
`FatTable::open_file_path` and `open_file_path_utf16` resolve an absolute
path through validated directories and call `open_file` only after a regular
file resolves. Failed lookups, traversal through regular files and directory
opening never reach `open_file` and never read file-content sectors. See
[FAT-PATH-RESOLUTION.md](FAT-PATH-RESOLUTION.md); the file reader and its
chain policy are unchanged.

`FileError<E>` is exported from `nova_filesystem::fat` next to the reader. Its
variants are:

| Error | Meaning |
| --- | --- |
| `IsDirectory` | The entry has the directory attribute; a regular file is required |
| `MissingCluster { size }` | A non-empty entry stores cluster zero (defensive; the directory parser already rejects this) |
| `WrongVolume { expected_last, cluster_last }` | The entry first cluster belongs to another validated volume |
| `Chain(ChainError<E>)` | The complete chain validation failed before any data read |
| `ChainTooShort { required_clusters, available_clusters }` | The valid chain has fewer clusters than the declared size needs |
| `Entry(FatEntryError<E>)` | A FAT entry read failed while advancing the stream |
| `Read { sector, error }` | A data sector read failed; `sector` is partition-relative and `error` keeps both LBAs and the transport error |
| `RegionOutsideVolume { first_sector, sectors, total_sectors }` | A data region would leave the declared volume or partition view |
| `ChainChanged { cluster }` | A FAT entry no longer continues the chain after validation (the volume is read-only, so this is defensive) |
| `ArithmeticOverflow` | A checked length, offset or sector calculation overflowed |

`FileError::description()` returns a short stable diagnostic.

## 3. Chain validation policy

Opening a file validates the whole cluster chain before any data sector is
read:

1. A directory entry is rejected with `IsDirectory`.
2. A non-empty entry with cluster zero is rejected. The directory parser
   already rejects this on disk as `FileSizeWithoutCluster`.
3. The cluster must belong to this table's validated volume.
4. `FatTable::validate_chain` walks the chain to its end-of-chain marker. A
   free, reserved, bad, out-of-range or cyclic chain fails with
   `FileError::Chain`, and no data sector is read. A cycle is reported as
   `ChainError::TraversalLimit`; the traversal stops at the data-cluster
   count.
5. The required cluster count is `ceil(file_size / cluster_bytes)` with
   checked arithmetic. A chain shorter than that fails with
   `ChainTooShort`.

Extra clusters: a chain that continues after the cluster holding the last
declared byte is accepted. The whole chain is still validated at open time, so
a malformed tail fails before any data is read. The stream stops after the
declared size and never reads or returns bytes from the extra clusters.

Empty files:

- Size zero with cluster zero opens as an empty stream with no chain and no
  disk reads.
- Size zero with a non-zero first cluster opens only when the chain is valid;
  the chain is validated, `chain_length()` reports it, and no data sector is
  read.

## 4. Streaming, size and memory

- The reader keeps one sector buffer of `MAX_BLOCK_SIZE` bytes (4 KiB on this
  target). Memory use does not grow with file size.
- The caller supplies each output buffer. A file never has to fit in memory.
- The declared size is the hard limit. When the final cluster or sector holds
  extra bytes, `read` copies at most the remaining declared bytes. Bytes beyond
  the declared size are never exposed.
- A file spanning several clusters or a fragmented chain is read in chain
  order. The next cluster comes from the same validated FAT copy.
- A file ending exactly on a sector or cluster boundary returns exactly the
  declared bytes and the next `read` returns zero.
- A zero-length output buffer returns zero and reads no data sector.

## 5. Bounds and error context

- Every data sector address is computed from `first_data_sector`, the cluster
  number and `sectors_per_cluster` with checked `u64` arithmetic.
- Before each sector read, the whole cluster region is checked against both
  the declared volume size and the partition view block count. A failure
  returns `RegionOutsideVolume`.
- Every read uses a fresh `BlockReader` over the same `PartitionView`, so the
  storage reader's own bounds, alignment and transfer checks still apply.
- A data read failure returns `FileError::Read` with the partition-relative
  sector. The inner `PartitionReadError` keeps the partition-relative LBA, the
  absolute LBA and the transport error.
- A FAT entry read failure while advancing clusters returns
  `FileError::Entry(FatEntryError::Read { .. })` with the entry index, FAT
  copy, sector and both LBAs.
- The validated volume and partition view make an out-of-range data region
  unreachable through the public API. The check remains as defence in depth.
  The checked cluster-count helper is unit-tested for zero cluster size and
  `u64` overflow.

## 6. Host tests

`cargo test -p nova-filesystem` runs 93 tests; 16 are new file-content tests
(77 were present after the directory metadata validation step). They use the
real `BlockReader -> gpt::parse -> PartitionView -> fat::validate -> FatTable`
path. Coverage:

- Empty file with cluster zero in FAT12, FAT16 and FAT32: no chain, no reads.
- Empty file with a valid allocated cluster: chain validated, no data read.
- Empty file with an invalid allocated chain: rejected.
- Small file and partial final sector with non-zero guard bytes beyond the
  declared size; chunk sizes 1, 5, 13 and 64 return exactly the content and
  one data sector.
- Files ending exactly on a sector boundary (512 bytes) and a cluster
  boundary (1024 bytes).
- Fragmented multi-cluster file across FAT12, FAT16 and FAT32 with an extra
  allocated cluster: chain length 4, declared size 1100, exactly clusters 60,
  75 and 61 read, extra cluster 90 never read, guard bytes not returned.
- Chain shorter than the declared size: rejected before data reads.
- Free, reserved, bad, invalid-next, mid-chain free, mid-chain reserved,
  mid-chain bad, self-cycle and multi-cluster cycle chains: rejected before
  data reads.
- Directory entries rejected when a regular file is required.
- Entry from another validated volume rejected.
- File entry with a first cluster beyond the volume rejected by the directory
  parser.
- Data read failure carries the partition-relative sector and both LBAs.
- FAT12 chain whose entries cross a FAT sector boundary (clusters 341 to 342)
  reads both FAT sectors and the correct content.
- Two-cluster file ending at the last volume and partition sector (clusters
  493 and 494) reads exactly those sectors and no sector beyond them.
- Checked cluster-count helper and `FileError` descriptions.

## 7. QEMU verification

The disposable 40 MiB GPT image now carries five new root entries and
deterministic file content in each FAT12, FAT16 and FAT32 partition. The
expected bytes are defined independently in the Python harness; the block
entry prints the declared size, chain length, bytes read, FNV-1a checksum and
the first sixteen bytes for each file.

| Entry | Size | Chain | Content |
| --- | ---: | --- | --- |
| `SMALL.BIN` | 13 | 1 cluster (21) | `NOVA-OS-FILE!`, guard `0xAA` after it |
| `MULTI.BIN` | 1024 | 2 clusters (22 to 23) | 1024-byte pattern, ends on a cluster boundary |
| `FRAG.BIN` | 1100 | 4 clusters (24 to 27 to 25 to 26) | 1100-byte pattern in clusters 24, 27 and 25; cluster 26 is an extra `0xCC` cluster that must never be read |
| `EMPTY.BIN` | 0 | none (cluster zero) | none |
| `BADCHAIN.BIN` | 600 | 18 to 19 (bad) | malformed chain; must fail with `bad-cluster` at open |

Observed block serial lines for each variant (FAT12 shown; FAT16 and FAT32
match with their own variant name):

```text
[FAT] FAT12 file SMALL.BIN: size=13 chain=1 read=13 checksum=0x4c2d0d80 head=4e4f56412d4f532d46494c4521.
[FAT] FAT12 file MULTI.BIN: size=1024 chain=2 read=1024 checksum=0x1351c5c5 head=050c131a21282f363d444b525960676e.
[FAT] FAT12 file FRAG.BIN: size=1100 chain=4 read=1100 checksum=0xab0e5ba9 head=0b121920272e353c434a51585f666d74.
[FAT] FAT12 file EMPTY.BIN: size=0 chain=0 read=0 checksum=0x811c9dc5 head=none.
[FAT] FAT12 malformed file BADCHAIN.BIN: failed bad-cluster.
[FAT] Read-only FAT file content reading complete.
```

The harness compares every file line with the expected size, chain length,
read count, FNV-1a checksum and head bytes computed from the independent
content table. It requires `BADCHAIN.BIN` to fail with `bad-cluster` once per
variant. It also checks the existing GPT, partition, payload, FAT table,
chain, directory and long-name results and the unchanged disposable image
hash. Host tests prove that malformed chains fail before any data sector is
read; the QEMU fixture proves the same path end to end in the kernel.

Observed local evidence:

- `cargo test -p nova-filesystem`: 93 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 865 passed, 0 failed in 44
  suites.
- Host, freestanding and block-test-feature kernel Clippy with `-D warnings`:
  pass.
- `cargo fmt --all -- --check`, `nova check`, `nova verify`: pass.
- Local `boot-test --all`: the then-defined six entries passed with a temporary
  external QEMU memory-size adjustment; the committed harness is unchanged.
- Disposable image SHA-256 before and after the block test:
  `f6a4ac8e11f95916175e8b179347f0c193049180a59e4b07ace1a5af1f720096`.
  It is unchanged.
- Candidate ISO: 19,838,976 bytes, SHA-256
  `a18ba9ce7ef1c52898058d12e0ca0037e9c6b9de924025afe2369720461105e9`.
  It was not promoted. The known-good ISO remains 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- ISO staging and final allowlist checks passed: only boot, kernel and
  boot-catalogue files are present. Branding, badge and documentation assets
  remain absent from the ISO.
- GitHub Actions run `49444770796` at `c1528f6` passed all six jobs: Ubuntu,
  Windows and macOS host checks, Linux and Windows QEMU and the advisory
  FreeBSD check.

## 8. Limits

- This file layer has no mount, VFS, file descriptor table, open-file cache or
  permission model. The caller enumerates a directory and opens an entry, or
  uses the filesystem-layer path API in
  [FAT-PATH-RESOLUTION.md](FAT-PATH-RESOLUTION.md) to resolve and open a
  regular file. The separate read-only mount boundary in
  [FAT-MOUNT.md](FAT-MOUNT.md) provides bounded handles over these APIs.
- No writes, file creation, deletion, truncation, copy repair or FAT update.
- No file timestamps, attributes change or creation metadata.
- Long names stay UTF-16 code units; the file API uses the short-name entry.
- A cycle is reported as a traversal limit; its clusters are not named.
- No caching: every open validates the chain again and every read goes to the
  partition view.
- FAT12, FAT16 and FAT32 only; not exFAT or NTFS.
- Synthetic emulated ATA only; physical hardware is not verified.
- `RegionOutsideVolume` and `ChainChanged` are defensive checks that a
  validated volume and read-only medium should not trigger.

## 9. Next step

Read-only path resolution is implemented in `fat/path.rs`; see
[FAT-PATH-RESOLUTION.md](FAT-PATH-RESOLUTION.md). A validated read-only mount
boundary with bounded file handles is implemented in `fat/mount.rs`; see
[FAT-MOUNT.md](FAT-MOUNT.md). It binds one validated volume to explicit handle
lifetimes without mounting a general VFS or adding a write path, and is
exercised by the block-test QEMU entry. Next work outside this layer is a VFS
or application-facing file interface and filesystem-backed ELF loading.
