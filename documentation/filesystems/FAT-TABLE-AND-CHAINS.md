# Read-Only FAT Table and Cluster-Chain Validation

**Status:** Implemented, host-tested, QEMU-verified and CI-verified at
`8a33bae` (run `49395599140`). This is a filesystem submilestone, not the
top-level roadmap Phase 5 graphics work or Phase 6 desktop work.
**Last reviewed:** 2026-12-14

## 1. Scope and layer boundary

`nova-filesystem` begins where FAT volume metadata validation ends. The layers
are:

```text
BlockDevice transport
  -> BlockReader
  -> gpt::parse into a caller-owned PartitionList
  -> PartitionView for one validated entry
  -> nova_storage::fat::validate -> FatVolume
  -> nova_filesystem::fat::FatTable
  -> entry decoding and bounded chain validation
```

`nova-storage` owns block geometry, GPT parsing, the partition trust boundary
and the FAT boot-sector/layout parser. `nova-filesystem` owns FAT table access,
entry interpretation and cluster-chain policy. It does not parse the BPB a
second time and cannot use a raw disk or a plain `BlockDevice` directly.

## 2. Opening a FAT table

```rust
pub struct FatTable<'a, D: BlockDevice> { /* private */ }

impl<'a, D: BlockDevice> FatTable<'a, D> {
    pub fn new(
        view: &'a mut PartitionView<D>,
        volume: FatVolume,
    ) -> Result<Self, FatTableError>;
}
```

The table keeps the mutable partition-view borrow for its lifetime. This
prevents a caller from building a second path to the same partition while the
table is active. `FatVolume` remains private-field and is only produced by the
storage validator. The table checks the view block size, volume size and FAT
copy placement again as defence in depth.

`Cluster` is also private-field. A caller gets a start cluster from
`FatTable::cluster(number)` or `FatTable::root_cluster()`. A cluster records the
last valid cluster number of its volume. Using it with a table from another
volume returns `FatEntryError::WrongVolume`.

## 3. FAT copy selection

| Volume | Selected copy |
| --- | --- |
| FAT12 | Copy 0 |
| FAT16 | Copy 0 |
| FAT32, mirroring enabled | Copy 0 |
| FAT32, mirroring disabled | The active FAT from the validated extended flags |

The active index must be present. An invalid index returns
`FatTableError::InvalidActiveFat`. This cannot normally be reached through
`fat::validate`, which rejects such metadata first; the table still checks it.

Copies are not compared, synchronized, repaired or written. A mirrored volume
therefore uses a deterministic copy without claiming that all copies are
identical. Comparing copies would need a separate scan and a policy for
differences and is outside this milestone.

## 4. Entry encoding

### FAT12

An entry index `n` starts at byte `n + floor(n / 2)`. Two adjacent entries share
one byte. Even entries use the low 12 bits of the little-endian pair; odd
entries use the high 12 bits. The two bytes may cross a logical-sector boundary.
The reader requests exactly the one or two sectors needed.

### FAT16

An entry is the little-endian 16-bit value at byte `n * 2`.

### FAT32

An entry is the little-endian 32-bit value at byte `n * 4`. Only the low 28 bits
are the cluster value. The upper four bits are reserved; they remain available
through `FatEntry::raw_value()` but never become part of a cluster number or a
marker comparison.

## 5. Marker classification

The decoded value is classified before it can become a next-cluster reference.

| Value class | FAT12 | FAT16 | FAT32 (low 28 bits) |
| --- | --- | --- | --- |
| Free | `0x000` | `0x0000` | `0x0000000` |
| Reserved | `0x001`, `0xFF0`–`0xFF6` | `0x0001`, `0xFFF0`–`0xFFF6` | `0x0000001`, `0x0FFFFFF0`–`0x0FFFFFF6` |
| Bad | `0xFF7` | `0xFFF7` | `0x0FFFFFF7` |
| End of chain | `0xFF8`–`0xFFF` | `0xFFF8`–`0xFFFF` | `0x0FFFFFF8`–`0x0FFFFFFF` |
| Valid next | `2` through the volume's last cluster | Same | Same |
| Invalid next | A non-marker value above the volume's last cluster | Same | Same |

The volume's last cluster is `cluster_count + 1`. Values below two are not data
clusters. `FatEntry` exposes the index, complete raw value, decoded value,
classification and an optional validated next `Cluster`. Its fields have no
public constructor.

## 6. Chain traversal and termination

```rust
pub fn validate_chain(
    &mut self,
    start: Cluster,
) -> Result<ChainSummary, ChainError<D::Error>>;
```

The loop reads one entry at a time. It never allocates a visited set. The
maximum step count is the validated data-cluster count, which is also the
largest possible number of distinct data clusters in one chain.

- End-of-chain returns `ChainSummary` with the start, last cluster and length.
- Free, reserved, bad and invalid-next entries return specific errors.
- A self-reference or multi-cluster cycle eventually reaches the step bound and
  returns `ChainError::TraversalLimit { max_clusters }`.
- A read failure returns `ChainError::Entry(...)` and keeps the lower-level
  partition transport error.
- No malformed chain returns a successful summary.

Exact cycle identification would require a visited set. This alloc-free layer
does not claim to name the cycle; it bounds the work and makes the failure
distinct from a normal end-of-chain.

## 7. Read boundaries and errors

Every entry read goes through a fresh `BlockReader` over the same
`PartitionView`. The table computes the selected FAT start sector, the FAT byte
size and the entry byte offset with checked `u64` arithmetic. It rejects:

- an entry index at or beyond the validated FAT entry capacity;
- an entry whose bytes end beyond one FAT copy;
- a sector at or beyond the selected FAT copy;
- a cluster from another table or volume;
- any partition-view or transport failure.

`FatEntryError::Read` names the entry index, selected FAT copy, partition-relative
sector and the full `FatTableReadError`. That type is the existing
`ReadError<PartitionReadError<E>>`, so the partition-relative LBA, absolute LBA
and original transport error remain intact. `FatTableError` covers construction
and placement errors. `ChainError` wraps entry failures and adds the chain
semantics.

The implementation is `no_std`, allocation-free, uses no `unsafe` and has no
write method.

## 8. Host tests

`cargo test -p nova-filesystem` covers:

- FAT12 even and odd entries, adjacent shared bytes, first and last clusters,
  and an entry spanning two sectors with the exact sector requests recorded.
- Free, reserved, bad, end-of-chain and invalid-next values for all three
  variants.
- FAT16 entry values and boundary clusters.
- FAT32 low-28-bit decoding when the reserved upper bits are non-zero.
- FAT32 active-copy selection with mirroring disabled; FAT12/FAT16 first-copy
  selection when the other copy is different.
- Valid short, single-cluster, final-cluster and FAT32 chains.
- Free, reserved and bad entries in the middle of a chain.
- Self-reference, multi-cluster cycle and traversal-limit failure.
- Invalid next-cluster values and a transport failure during a chain.
- Entry outside the FAT region, wrong-volume cluster use, reserved table
  entries and error descriptions.

Tests build a disposable GPT and pass through the actual
`BlockReader -> gpt::parse -> PartitionView -> fat::validate -> FatTable` path.
The test device records every absolute LBA. Malformed cases assert a specific
error and no successful chain result.

## 9. QEMU fixture and evidence

The three FAT partitions in the disposable 40 MiB GPT now contain deterministic
FAT tables as well as metadata. The tables are at the validated copy locations:

- FAT12: two copies of one sector, selected copy 0 at relative sector 1.
- FAT16: two copies of 17 sectors, selected copy 0 at relative sector 1.
- FAT32: two copies of 512 sectors, mirroring disabled and active copy 1 at
  relative sector 544. Copy 0 deliberately differs.

Representative entries include a short chain, a single-cluster chain, the final
data cluster, free/reserved/bad markers, a self-reference and a two-cluster
cycle for FAT12, an invalid next value, and a FAT32 entry whose low 28 bits name
cluster 2 while its upper bits are non-zero.

The kernel traverses each chain through the actual ATA -> block reader -> GPT ->
partition view -> FAT validation -> table path. The harness has independent
expected tables for the selected copy, every reported entry and every chain
result. It also requires the existing GPT, partition and payload checksums and
an unchanged disposable image SHA-256.

Observed block-test lines include:

```text
[FAT] FAT12 table: selected=0, first sector=1.
[FAT] FAT12 entry 2: next=3.
[FAT] FAT12 entry 48: end-of-chain.
[FAT] FAT12 chain 2: length=3 last=4.
[FAT] FAT12 chain 8: failed traversal-limit.
[FAT] FAT32 table: selected=1, first sector=544.
[FAT] FAT32 entry 13: next=2.
[FAT] FAT32 chain 65526: length=1 last=65526.
[FAT] Read-only FAT table and chain validation complete.
```

The FAT32 extension line reports `active FAT=1`, proving that the validated
active copy is used rather than an arbitrary copy. Ordinary, exception and
page-fault boots emit no `[FAT]` marker.

## 10. Limits

- This table layer does not enumerate a directory or read file content. The
  later directory layer is in
  [FAT-DIRECTORIES](FAT-DIRECTORIES.md).
- This table layer has no mount, VFS, cache, write, repair, mirroring, format
  or recovery; the separate read-only mount boundary with bounded file handles
  is documented in [FAT-MOUNT.md](FAT-MOUNT.md).
- Only FAT12, FAT16 and FAT32; not exFAT or NTFS.
- No FAT copy comparison or synchronization.
- The free-cluster count is not updated or trusted.
- The QEMU test uses synthetic tables and emulated ATA, not physical hardware.
- The FIFO traversal is bounded by the validated cluster count. It reports a
  traversal limit for cycles rather than identifying the cycle members.
- The read-only filesystem parser is compiled into ordinary boot through the
  kernel's signed disk-backed `.nexe` loader; the `block-test` diagnostic entry
  compiles the full ATA/GPT/FAT test path.
- Read-only file-content access, path resolution and the mount boundary are
  implemented in [FAT-FILE-READING](FAT-FILE-READING.md),
  [FAT-PATH-RESOLUTION](FAT-PATH-RESOLUTION.md) and
  [FAT-MOUNT](FAT-MOUNT.md); this table layer itself still only validates
  entries and chains.

[Back to top](#read-only-fat-table-and-cluster-chain-validation)
