# NOVA OS exFAT Design and Bounded FS-2 Stage

**Status:** FS-2 first-stage design and bounded host-tested library support.
`nova_storage::exfat` validates exFAT boot regions and
`nova_filesystem::exfat` provides a bounded reader/writer over one writable
block device. The format registry records exFAT as `Validated` and keeps it
**disabled**: there is no storage-service mount, grant, authorization or QEMU
path, and no formatting, recovery or acceptance-suite claim. FS-2 is not
closed. Physical-hardware validation is **NOT RUN** and independent
`fsck.exfat` agreement is **NOT RUN**.

**Last updated:** 2026-12-28.

**Specification basis:** Microsoft exFAT File System Specification, revision
1.00.

## 1. Why this first stage is bounded

FS-2 is the full exFAT track in
[FILESYSTEM-EXPANSION-PLAN.md](FILESYSTEM-EXPANSION-PLAN.md): recognize,
validate, read-only, ordered read/write, full names and Unicode, large files,
format, recovery and acceptance tests. This stage implements the safe
foundation only: structure validation plus one bounded create/read path that
proves the on-disk layout, checksums, FAT and bitmap rules on the host. It does
not advertise exFAT as mountable and does not accept the FS-2 exit gate.

## 2. On-disk structures used

- **Boot region:** 12 sectors. Sector 0 carries `JumpBoot` (`EB 76 90`),
  `FileSystemName` (the eight bytes `EXFAT` plus three spaces), 53 zero
  `MustBeZero` bytes, `VolumeLength`,
  `FatOffset`, `FatLength`, `ClusterHeapOffset`, `ClusterCount`,
  `FirstClusterOfRootDirectory`, `VolumeSerialNumber`, revision 1.00,
  `VolumeFlags`, sector/cluster shifts, `NumberOfFats`, `DriveSelect`,
  `PercentInUse` and the `0x55AA` boot signature. Sectors 1 through 10 are
  validated by the checksum sector at sector 11. The backup boot region at
  sectors 12 through 23 must have a valid checksum and describe the same
  volume as the main region.
- **Boot checksum:** rotate right one bit, add the byte; byte offsets 106,
  107 (`VolumeFlags`) and 112 (`PercentInUse`) in sector 0 are skipped. Every
  32-bit word of the checksum sector must equal the computed value.
- **FAT:** one 32-bit little-endian entry per cluster; entries 0 and 1 are
  reserved, `0xFFFFFFFF` ends a chain, `0xFFFFFFF7` marks a bad cluster.
- **Allocation bitmap:** bit `(cluster - 2)` of byte `(cluster - 2) / 8`,
  lowest bit first; a set bit means the cluster is in use.
- **Root directory:** a FAT-chained directory starting at
  `FirstClusterOfRootDirectory`. It contains the allocation bitmap entry
  (`0x81`), the up-case table entry (`0x82`), optional volume label (`0x83`)
  and file entry sets: primary file entry (`0x85`), stream extension
  (`0xC0`) and one or more file-name entries (`0xC1`). The set checksum
  covers every byte of the set except bytes 2 and 3 of the primary entry.
- **File stream:** stream flags bit 0 is `AllocationPossible`; bit 1 is
  `NoFatChain`, meaning the data clusters are contiguous and FAT entries are
  not used. `ValidDataLength` must not exceed `DataLength`.

## 3. Implementation split

| Layer | File | Responsibility |
| --- | --- | --- |
| Storage validation policy | `crates/storage/src/exfat.rs` | Pure boot-sector parse and geometry checks, boot-checksum helpers, partition-scoped `validate` over both boot regions. No writes. |
| Bounded filesystem | `crates/filesystem/src/exfat.rs` | Mount validation of both boot regions, FAT reads, root chain, bitmap/up-case entries and entry sets; bounded lookup, list, read and create. |
| Registry | `crates/filesystem/src/format_registry.rs` | exFAT descriptor stays `enabled = false` with level `Validated`. Storage-service detection behavior is unchanged. |

## 4. Bounded implementation limits

- One FAT only; revision 1.00; `VolumeFlags` dirty or media-failure bits refuse
  mount; two-FAT/TexFAT layouts refuse mount.
- Logical block size equals the exFAT sector size, 512 through 4096 bytes;
  cluster size at most 4 KiB; cluster count at most 65,536; volume at least
  1 MiB as required by the specification.
- Root directory only, at most 128 slots and 16 chain clusters.
- ASCII names only for lookup and creation, 1 through 64 bytes. Non-ASCII
  names are structurally checked but cannot be addressed by name in this
  stage, and their `NameHash` is not verified because the up-case table is not
  parsed. The name hash for ASCII names uses the standard upper-case mapping.
- The allocation bitmap and up-case table entries are required and their
  chains are validated. The up-case table contents are not compared with the
  table checksum in this stage. Extended-boot-sector `0xAA550000` signatures
  are not checked; the boot-region checksum covers those sectors.
- A file entry set must contain exactly the stream extension and the expected
  file-name entries. Extra benign secondaries (for example vendor allocation
  or vendor extension entries) are rejected as corrupt, and subdirectory
  chains are not validated at mount because subdirectories are out of scope.
- Reading supports files stored with a FAT chain or `NoFatChain`, with
  `ValidDataLength == DataLength`. Sparse tails are refused with an explicit
  unsupported result.
- Creation supports a new file up to 64 KiB whose data fits one contiguous
  free cluster run. There is no overwrite, append, truncate, delete, rename,
  subdirectory, label edit, format, check or repair path yet.
- No cache; every block read and write goes through the device. Every
  arithmetic step is checked and all input paths are allocation-free and
  `unsafe`-free.

## 5. Write ordering and failure behavior

Creation uses `NoFatChain = 1`, so only the allocation bitmap and the root
directory publish the file:

1. Validate the name, duplicate absence, free contiguous cluster run and free
   directory slot run before any write.
2. Write the file data blocks, then flush.
3. Set the allocation bitmap bits for the new clusters, then flush.
4. Write a zero directory entry after the set (end marker), then the stream
   and name secondary entries, then the primary file entry (checksummed),
   then flush.

A failure before the final directory flush returns the error and never writes
the primary entry if the failure is in data or bitmap writes; a failed
directory flush is reported as an error even when blocks reached the device.
Allocated clusters not referenced after a failed create are leaked for a
future checker, exactly as documented for the bounded FAT32 writer. This stage
is not journaled and has no torn-write or power-loss suite.

## 6. Tests in this stage

- `nova-storage` unit tests: valid boot geometry; bad jump, signature,
  `MustBeZero`, boot signature and revision; truncated sector; volume too
  small, beyond the partition, invalid sector/cluster shift, FAT count, FAT
  layout, heap layout, cluster count, root cluster and FAT too small;
  checksum skip-byte behavior and checksum-sector comparison.
- `nova-filesystem` unit tests over a host memory block device: valid image
  mount; create, case-insensitive lookup, read, list and remount persistence;
  empty file; bad main/backup checksum and bad backup boot; dirty and
  media-failure refusal; two-FAT refusal; corrupt FAT chain, bitmap entry,
  missing bitmap and entry-set checksum; invalid, long, non-ASCII and
  duplicate names; oversize data; small output and listing buffers;
  non-contiguous allocation refusal; flush-failure propagation with no
  published directory entry; a FAT-chained multi-cluster file read and a
  corrupt-chain refusal; a 4096-byte sector and cluster volume; and
  `DirectoryFull`. `nova-storage` has 5 tests: valid geometry, malformed boot
  fields, checksum skip bytes, and the partition-scoped `validate` over valid,
  main checksum, backup checksum, backup mismatch and transport read failure.
  `nova-filesystem` has 8 tests over a host memory block device.

## 7. Remaining FS-2 work

The FS-2 exit gate still needs: storage-service integration and mount mode,
read-only QEMU disposable-disk evidence, subdirectories, multi-sector and
non-contiguous file writes, overwrite/append/truncate/rename/delete, Unicode
names with the verified up-case table, large files and 64-bit offsets, volume
formats and labels, out-of-space and I/O-fault injection, interrupted-operation
tests, `fsck.exfat -n` agreement, and full acceptance-suite evidence. Until
then exFAT stays disabled in the registry and no runtime support is claimed.
