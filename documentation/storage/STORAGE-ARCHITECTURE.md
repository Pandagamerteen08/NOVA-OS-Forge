# NOVA OS Storage Architecture

**Status:** Phase 4 items 1 to 4 and the FAT storage milestones are complete: a
`no_std`, allocation-free read-only block-device API, an ATA backend, a
read-only GPT validator, a bounded read-only partition view, a trust-boundary
hardening pass, read-only FAT12, FAT16 and FAT32 volume validation, and
read-only FAT table entry and cluster-chain validation. A read-only FAT mount
boundary with bounded file handles is implemented in `nova-filesystem` and
exercised on the block-test entry across FAT12, FAT16 and FAT32; there is still
no VFS, application file ABI or write path. The block API is in
[BLOCK-DEVICE.md](BLOCK-DEVICE.md), the GPT design is in [GPT.md](GPT.md), the
partition view is in [PARTITION-VIEW.md](PARTITION-VIEW.md), FAT metadata is in
[FAT-VALIDATION.md](FAT-VALIDATION.md), table and chain access is in
[FAT-TABLE-AND-CHAINS](../filesystems/FAT-TABLE-AND-CHAINS.md), the mount
boundary is in [FAT-MOUNT](../filesystems/FAT-MOUNT.md), and the QEMU evidence
is in [hardware/DEVICE-DRIVERS](../hardware/DEVICE-DRIVERS.md).
**Last reviewed:** 2026-12-15

[![NOVA OS storage: read-only ATA and FAT](../../assets/badges/static/storage-read-only.svg)](STORAGE-ARCHITECTURE.md)
[![NOVA OS filesystem: FAT12, FAT16 and FAT32](../../assets/badges/static/filesystem-fat.svg)](../filesystems/FAT-DIRECTORIES.md)
[![NOVA OS validation status](../../assets/badges/generated/validation-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)

NOVA OS should use storage efficiently and explain where every meaningful
category of space goes. It must not hide arbitrary or unexplained fixed
reservations. This page includes the former capacity reporting specification.

## 1. Capacity units

Use decimal SI units:

- 1 kB = 1,000 bytes
- 1 MB = 1,000,000 bytes
- 1 GB = 1,000,000,000 bytes
- 1 TB = 1,000,000,000,000 bytes

Use binary IEC units:

- 1 KiB = 1,024 bytes
- 1 MiB = 1,048,576 bytes
- 1 GiB = 1,073,741,824 bytes
- 1 TiB = 1,099,511,627,776 bytes

Never label a binary quantity as decimal TB. Always show the unit.

## 2. Source value and reporting layers

The canonical value is an unsigned 64-bit or wider byte count from the device
or storage stack. Do not use floating point as the canonical capacity.

Report these layers separately:

1. Device-reported physical capacity.
2. Decimal representation, such as TB.
3. Binary representation, such as TiB.
4. Partitioned capacity.
5. Filesystem total capacity.
6. Reserved capacity, including metadata and recovery areas.
7. Occupied capacity.
8. Filesystem available capacity.
9. System-owned files and allocations.
10. User data and free user-available capacity.

When the device reports remapped or inaccessible sectors, show the reported
capacity and the addressable capacity separately.

### Four-terabyte example

A drive marketed as 4 TB holds 4,000,000,000,000 bytes:

- 4.00 TB in decimal units.
- Approximately 3.64 TiB in binary units.

The drive does not contain 4 TiB. Formatting creates no bytes. Partition
tables, filesystem metadata and recovery structures reduce formatted and
user-available capacity.

### Rounding and overhead

Keep the original byte count for calculations. Round only for display. Do not
compute free space by subtracting rounded display values.

Show filesystem and partition overhead separately when it can be measured. If
a category cannot be measured reliably, label it unknown or estimated. Do not
invent a number.

## 3. Storage hardware

Potential interfaces and device classes:

- SATA HDD and SSD through a supported host controller.
- NVMe over PCIe.
- USB mass storage, USB 2.0 and later.
- External HDD and SSD.
- M.2 devices using SATA or NVMe.

M.2 is a form factor and connector family, not a storage protocol. The device
may use SATA or PCIe/NVMe.

## 3.1 Implemented read-only foundation

`nova-storage` owns portable policy. A transport implements `BlockDevice` for
one geometry and a one-block read. `BlockReader` stores that geometry and
checks capacity, request ranges, transfer limits, buffer length and buffer
alignment before it calls the transport. All capacity arithmetic is checked.
The crate does not allocate and has no write method.

The ATA PIO transport in `kernel/src/drivers/ata.rs` implements the contract
only in the `block-test` build. The test reads its first, middle and last
sector through `BlockReader`; it does not use a separate test-only read path.
Ordinary boot contains no ATA code.

The interface is read-only because writes need power-loss, cache-flush,
partial-write and corruption tests that do not exist. The GPT validator uses
`BlockReader` and validates the protective MBR, header checksums, entry-array
bounds and CRCs before a partition is reported. It accepts primary-only or
backup-only recovery only after the surviving copy passes its own checks. It
never repairs or writes a table.

The validator has no callback. It fills a caller-provided `PartitionList`,
which is cleared before the first read, filled only after the complete selected
entry array passes, and cleared again on every error. A caller therefore sees
either no partitions or a fully validated set, never a partial table. A
`PartitionEntry` has private fields and only the parser constructs it, so an
arbitrary range cannot be presented as a validated partition.

A transport error is never reported as a malformed table. When neither copy
reads, both read errors are kept with their failing LBAs. When one copy reads
and the other does not, the readable copy is used and the unreadable copy is
reported as a defect, not trusted and not silently repaired. A device that
changes the entry array between the CRC check and the collection pass produces
`EntryArrayChanged` and publishes nothing.

`PartitionView` then turns one parser-produced entry into its own bounded
device. Logical block zero is the partition's first device block, the block
count is the partition's own, and every relative LBA is translated with checked
arithmetic. The view copies the parent block size, transfer limit and buffer
alignment, so no request rule is relaxed. It implements `BlockDevice`, which
means a future filesystem composes with a `BlockReader` over the partition and
never sees absolute device LBAs. It is the only constructor that accepts a
validated entry; a separate `range::BlockRange` type covers arbitrary bounded
ranges, makes no GPT claim and can legally include LBA 0 or the GPT entry
array.

`nova_storage::fat::validate` consumes one partition view. It reads the volume
boot sector and, on a declared FAT32 volume, the FSInfo sector and backup boot
sector. It calculates the FAT variant from the cluster count, checks the BPB,
geometry and FAT-entry capacity, and returns a private-field `FatVolume` only
after every structural check passes. It reads no FAT table, directory entry or
file data. FAT12, FAT16 and FAT32 are supported; exFAT is not. Mounting is a
separate read-only layer above this validator; see
[FAT-VALIDATION.md](FAT-VALIDATION.md) and [FAT-MOUNT.md](../filesystems/FAT-MOUNT.md).

`nova_filesystem::fat::ReadOnlyFatMount` consumes one parser-generated
partition view, validates the volume again in its constructor and owns the
validated view, volume and a fixed table of up to eight generation-tagged
handles. It resolves absolute paths, validates a complete file chain before a
slot changes, and serves reads by reopening, skipping to the stored offset and
returning at most the bytes left in the current logical sector. A failed read
leaves the offset unchanged; a stale or full handle is rejected explicitly. It
has no raw-device access, no caching, no write method and no VFS/application
interface. The kernel block test exercises all three mounts; see
[FAT-MOUNT.md](../filesystems/FAT-MOUNT.md).

`nova_filesystem::fat::FatTable` consumes the same view and validated volume.
It selects copy 0 for FAT12, FAT16 and mirrored FAT32, and the validated active
copy for FAT32 without mirroring. It decodes FAT12 packed entries (including a
sector-crossing pair), FAT16 little-endian entries and FAT32 low-28-bit values.
`validate_chain` reads one entry at a time and never takes more steps than the
validated data-cluster count. A cycle therefore returns a traversal-limit error
instead of looping. The layer allocates no memory, has no write method and
exposes only private-field validated entry and cluster types. It does not
compare or repair FAT copies. See
[FAT-TABLE-AND-CHAINS](../filesystems/FAT-TABLE-AND-CHAINS.md).

`nova_filesystem::fat::directory` extends the selected table with read-only
short-entry enumeration. FAT12 and FAT16 roots use their fixed root regions;
FAT32 roots and all subdirectories use validated cluster chains. The layer
stops at `0x00`, skips deleted, long-name and volume-label slots, reports `.`
and `..`, and bounds every fixed-root and data-cluster read by the validated
geometry and partition view. It does not read file content, mount a volume or
write. See
[FAT-DIRECTORIES](../filesystems/FAT-DIRECTORIES.md).

## 4. Partitioning

- GPT is the preferred modern partition table.
- Read-only GPT revision 1.0 validation is implemented. It deliberately rejects
  hybrid MBRs and does not provide an MBR-only fallback.
- A bounded read-only partition view exposes one parser-validated partition as
  its own block device. It accepts no other input, has no write method and no
  filesystem knowledge. A generic bounded range is a separate type and is not
  a partition.
- MBR may be supported for legacy interoperability where practical.
- The installer must explain every partition change before it applies.
- Never repartition a disk silently.

## 5. Filesystems

Read-only FAT12, FAT16 and FAT32 volume metadata validation is implemented in
`nova-storage`. Read-only FAT table entries, bounded cluster chains, short
directory enumeration, long names, file content readers and absolute path
resolution are implemented in `nova-filesystem`. Those layers themselves do not
mount a volume; the separate `ReadOnlyFatMount` layer mounts one validated view
read-only and serves bounded file handles. The designs and limits are in
[FAT-VALIDATION.md](FAT-VALIDATION.md),
[FAT-TABLE-AND-CHAINS](../filesystems/FAT-TABLE-AND-CHAINS.md),
[FAT-DIRECTORIES](../filesystems/FAT-DIRECTORIES.md),
[FAT-FILE-READING](../filesystems/FAT-FILE-READING.md),
[FAT-PATH-RESOLUTION](../filesystems/FAT-PATH-RESOLUTION.md) and
[FAT-MOUNT.md](../filesystems/FAT-MOUNT.md).

Potential later read/write support:

- FAT variants, including FAT32.
- exFAT.
- NTFS, subject to implementation and compatibility limits.
- NOVA filesystem, developed independently.

Filesystem support must be tested for correctness, recovery, permissions,
large volumes and power loss. Read-only support must be labelled separately
from full read/write support. Metadata validation is not mounting, and a
read-only mount boundary is not a writable filesystem or a general VFS.

NOVA filesystem research topics: crash consistency or journaling, metadata and
data checksums, permissions and ownership, compression, snapshots, encryption,
copy-on-write, allocation strategy, repair tools, and large-volume limits.
These are topics, not features.

## 6. Allocation policy

Any reserved space must have a documented purpose and a visible size. Users
must be able to inspect:

- Operating-system files.
- Installed applications.
- Updates and rollback data.
- Recovery data.
- Logs.
- Temporary files.
- Caches.
- User files.

Avoid duplicate update packages and uncontrolled cache growth. Make indexing,
snapshots and other storage-heavy features optional.

## 7. Testing

- Drives larger than 2 TB.
- GPT validation and recovery from a single damaged copy. Hybrid MBR and
  MBR-only layouts are rejected.
- Partition views: relative-to-absolute mapping, boundary rejection,
  transport-error shape and isolation between neighbouring partitions.
- FAT volume metadata: variant thresholds, checked geometry, BPB consistency,
  FAT capacity, FAT32 extended fields, FSInfo, backup boot sector and transport
  failures. The metadata parser must not read a FAT table or leave the
  partition.
- FAT table and chains: packed FAT12 boundary crossings, low-28-bit FAT32,
  selected-copy determinism, marker classes, exact sector reads, cycle bounds,
  mid-chain transport failures and invalid next clusters.
- GPT enumeration: no partition published when a later entry is malformed, when
  the copies disagree or when the entry array changes during collection.
- Transport errors: both failures kept when neither copy reads, and an
  unreadable copy reported as a defect rather than as a malformed table.
- Filesystems and MBR where implemented.
- Interrupted writes and power loss.
- Unexpected removal of external devices.
- Read-only media.
- Filesystem corruption and repair.
- Decimal and binary conversion, rounding boundaries, zero and large values.
- Capacity beyond 32-bit ranges.

Use 64-bit or wider counters and checked arithmetic. Include host tests for
unit conversion and overflow protection before any driver exists.

[Back to top](#nova-os-storage-architecture)
