# NOVA OS Storage Architecture

**Status:** The initial read-only Phase 4 and FAT foundation is complete: a
`no_std`, allocation-free block-device API, an ATA backend, a GPT validator, a
bounded partition view, a trust-boundary hardening pass, FAT12, FAT16 and
FAT32 validation, table/chain access and a bounded mount boundary. The runtime
has since gained bounded writable FAT32 and NovaFS mounts through the trusted
ring-3 storage service (see the 2026-12-21 update below), and runtime per-user
storage authorization through kernel-managed process principals (see the
2026-12-22 update). There is still no general VFS. The block API is in
[BLOCK-DEVICE.md](BLOCK-DEVICE.md), the GPT design is in [GPT.md](GPT.md), the
partition view is in [PARTITION-VIEW.md](PARTITION-VIEW.md), FAT metadata is in
[FAT-VALIDATION.md](FAT-VALIDATION.md), table and chain access is in
[FAT-TABLE-AND-CHAINS](../filesystems/FAT-TABLE-AND-CHAINS.md), the mount
boundary is in [FAT-MOUNT](../filesystems/FAT-MOUNT.md), and the QEMU evidence
is in [hardware/DEVICE-DRIVERS](../hardware/DEVICE-DRIVERS.md).
**Updated 2026-12-17 (partly superseded by FS-1):** ordinary boot includes the
ATA transport in the kernel. The trusted ring-3 storage service receives
`BLOCK_READ|BLOCK_INFO|BLOCK_WRITE`; ordinary applications use the versioned
storage-service IPC protocol and never receive block handles.
The production supervisor queries the service over IPC and reports its real
state (including no device) without blocking startup; it never launches the
storage probe. The probe runs only in the isolated `storage_probe` diagnostic
test with a disposable eight-partition FAT disk fixture (five mounted volumes). See
[Ring-3 storage service and ordinary-boot access](#32-ring-3-storage-service-and-ordinary-boot-access-2026-12-17).
**Last reviewed:** 2026-12-27

**Updated 2026-12-21:** Runtime storage now includes a writable FAT32 system
volume, bounded NovaFS mounts and protocol-v2 writes through the trusted ring-3
storage service. There is still no general VFS, per-user file permission
enforcement, AHCI/NVMe support or foreign-filesystem support. The owner
reopened F-01 for review; the assessment is in
[FILESYSTEM-EXPANSION-PLAN.md](../filesystems/FILESYSTEM-EXPANSION-PLAN.md).

Phase FS-1 storage-foundation work completed on the local tree on 2026-12-21:
stable volume IDs with duplicate-ID refusal, mount records and modes,
mount grants, bounded path/component checks, 4 KiB streaming read/write,
static cache budgets, mounted and unmounted enumeration (opcode 22),
safe/forced unmount with dirty-state refusal, the format-registry seam and
installer partition-protocol design are implemented and tested. Writable
FAT32/NovaFS QEMU probes cover streaming, flush success/failure, global flush
continuation, unmount after writes, failed-flush refusal and reboot
persistence.

**Updated 2026-12-22:** Authenticated caller identity and per-user storage
authorization are implemented. The kernel owns a fixed `CallerIdentity`
principal for every process slot, delivers it atomically through additive
syscall 48 (`SYS_IPC_RECEIVE_IDENTITY`), gates account bind/revoke with a
non-transferable `IdentityAuthority` capability and syscall 49
(`SYS_IDENTITY_BIND`), and provides System-only instance liveness
verification through syscall 51 (`SYS_IDENTITY_VERIFY`). The storage service
validates the kernel-provided identity for every request, fails closed
without it, enforces explicit mount grants, role checks, handle ownership and
revocation, and reaps handles whose owner process instance is dead before
serving requests. Opcode 26 (`STORAGE_OP_MOUNT_GRANT`) lets `System` or an
authenticated `Administrator` set or revoke per-user grants. The fixed
runtime credential shortcut is removed; UID 0 has no bypass and an
administrator still needs a data grant. No new filesystem format is enabled;
FAT12/FAT16 stay read-only, FS-2 has a bounded host-tested library stage
(exFAT boot validation and bounded root-directory reader/writer, registry
level `Validated` with `enabled = false`; see
[EXFAT-DESIGN.md](../filesystems/EXFAT-DESIGN.md)) with no storage-service
mount or QEMU path yet, and FAT32/NovaFS runtime behavior is otherwise
unchanged.

[![NOVA OS storage: writable ATA and FAT](../../assets/badges/static/storage-read-only.svg)](STORAGE-ARCHITECTURE.md)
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
- USB mass storage, USB 2.0 and later (moved before desktop work by D-144,
  Q-034; not implemented yet).
- External HDD and SSD.
- M.2 devices using SATA or NVMe.

M.2 is a form factor and connector family, not a storage protocol. The device
may use SATA or PCIe/NVMe.

## 3.1 Implemented read-only foundation

`nova-storage` owns portable policy. A transport implements `BlockDevice` for
one geometry and a one-block read. `BlockReader` stores that geometry and
checks capacity, request ranges, transfer limits, buffer length and buffer
alignment before it calls the transport. All capacity arithmetic is checked.
The crate does not allocate. `BlockDevice`/`BlockReader` stay read-only; a
separate `WritableBlockDevice` trait and bounded GPT writer (`gpt_write`) exist
for the installer and the runtime FAT32/NovaFS write paths.

The ATA PIO transport in `kernel/src/drivers/ata.rs` implements the contract
in ordinary and `block-test` builds. The test entry reads its first, middle and
last sector through `BlockReader`; it does not use a separate test-only read
path. The legacy ATA report strings are compiled only in `block-test` so
ordinary normal-boot output preserves its no-legacy-ATA-marker assertions. On
ordinary boot the ATA PIO transport (read/write/flush for the trusted storage
service, read-only for the kernel's disk-backed `.nexe` loader) is reachable
only through kernel-granted handles; ordinary applications never get a block
handle. A normal QEMU boot attaches no disk, so the service reports no device
and startup continues with `Storage service: no device.`, `Storage service
volumes: 0` and `Supervisor storage state: no device.`.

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
leaves the offset unchanged; a stale or full handle is rejected explicitly. It has no raw-device access, no caching, no write method and no writable VFS.
The kernel block test exercises all three mounts; see
[FAT-MOUNT.md](../filesystems/FAT-MOUNT.md). Ordinary boot now exposes
bounded read access plus grant-controlled bounded writes through the
storage-service IPC protocol described below.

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

## 3.2 Ring-3 storage service and ordinary-boot access (2026-12-17)

This section records the approved hybrid architecture as implemented on
2026-12-17. It is partly superseded by the 2026-12-21 update above: the block
handle now includes bounded `BLOCK_WRITE` storage/FAT32/NovaFS writes, the
installer also receives a bounded writable handle for the selected target disk
during installation, the kernel's `.nexe` loader reads the first FAT32 GPT
partition read-only before services start, and ordinary clients still receive
no block handle.

| Layer | Owner | Responsibility |
| --- | --- | --- |
| Block transport | Kernel | ATA PIO read/write/flush, geometry/LBA/bounds checks, 4 KiB static scratch buffer, capability checks |
| Storage capability | Kernel | `BlockDevice` handle with `BLOCK_READ`/`BLOCK_INFO`/`BLOCK_WRITE` for the trusted storage service and, during installation, the trusted installer's target disk (the secondary ATA disk stays read-only) |
| Storage/filesystem service | Trusted ring-3 process | GPT parsing, FAT12/16/32 validation, bounded FAT32/NovaFS mounts, mount table, per-user authorization, path normalization, generation-tagged handles, versioned IPC replies |
| Ordinary clients | Ring-3 applications | Endpoint capability only; bounded read requests and grant-authorized bounded writes over synchronous copy-through IPC |

### Kernel boundary

`SYS_BLOCK_INFO` (24) and `SYS_BLOCK_READ` (25) are four-argument record calls
in ABI `0x0410`. They require a live `BlockDevice` handle and the matching
right; invalid type, missing rights, malformed geometry, out-of-range LBAs,
oversized requests and invalid user buffers fail without changing state. One
read is capped at `MAX_BLOCK_READ_BYTES = 4096` bytes. The kernel copies through
its 4 KiB scratch buffer. The runtime ATA PIO transport also supports bounded
writes and cache flush behind `BLOCK_WRITE`, used only by the trusted storage
service and the installer (QEMU-verified by `storage_write` and runtime
acceptance); the `block-test` entry itself remains read-only.

On ordinary boot the kernel starts a minimal ring-3 supervisor from an
embedded ELF with one `ServiceControl` handle. The supervisor starts the
native startup overlay, then calls `SYS_SERVICE_START` for the embedded storage
service; the kernel installs a block handle in slot 0 (`0x10001`) and a receive
endpoint handle in slot 1 (`0x10002`) for that service only, and returns a
send/call endpoint handle to the supervisor. The production supervisor queries
`STORAGE_OP_VOLUMES` once with `SYS_IPC_CALL`, logs and sends the real state to
the startup overlay (volumes, no device, or unavailable), and continues even
when storage is absent, timed out or malformed. It never launches or waits for
the storage probe. After the overlay exits cleanly, the supervisor starts the
neutral session; Terminal opens only on explicit request. Neither the
supervisor nor Terminal receives a block handle.

The probe source remains under `tests/probes/storage-probe/`. The probe service
ID and launch path exist only when the kernel is compiled with the
`storage-probe-test` feature; production builds contain no probe path or probe
strings. The isolated `storage_probe` diagnostic test builds a temporary
single-entry ISO outside the repository and attaches a disposable eight-partition
FAT disk fixture (five mounted read-only volumes, two unrecognized partitions
and one valid FAT12 partition refused at the five-volume slot limit). The normal production QEMU test attaches no disk and rejects
any storage-probe or legacy ATA/storage marker. The `block-test` diagnostic
image keeps the i440fx legacy IDE fixture for exhaustive ATA/GPT/FAT checks.

### Service protocol and limits

The trusted service (`services/storage`) reuses `nova-storage`
and `nova-filesystem` rather than duplicating GPT/FAT parsers. It validates up
to 128 GPT partitions on the ATA primary device and mounts up to
`MAX_STORAGE_VOLUMES = 5` recognized supported volumes: FAT12, FAT16 and FAT32
use the bounded FAT readers/writer, and NovaFS is tried on a bounded 16 MiB
partition view when FAT validation fails. Format support is gated by the
trusted format registry; only FAT12, FAT16, FAT32 and NovaFS are enabled, and
no foreign format is parsed or mounted. exFAT and NTFS OEM identifiers, ext2/3/4
and XFS signatures are matched as untrusted hints; FAT12/16/32 and NovaFS are the
enabled validated formats. Unrecognized or disabled partitions remain visible
but are never mounted or modified. The protocol records live in
`crates/syscall/src/storage.rs` and define opcodes 1-25 plus the additive FS-1
opcode 26 (`MOUNT_GRANT`): the original volume, directory, file and flush
operations (1-18), `VOLUME_RECORD` (19), `FLUSH_VOLUME` (20), `UNMOUNT` (21),
`VOLUME_ENUMERATE` (22), `PARTITION_ENUMERATE` (23), `LIST_DIR_V2` (24) and
`STORAGE_STATS` (25). Runtime per-user disk quotas are not enforced (the
`TempQuota` policy in `crates/filesystem` is host-tested only).
`VOLUME_ENUMERATE` returns the `VOLUME_COUNT` mounted/tombstone entries first
and appends non-slot partitions while the five-entry capacity remains; an unmounted
tombstone keeps its saved ID, geometry, partition index, filesystem type and
label, reports `mode = STORAGE_MOUNT_NONE`, `mounted = 0`,
`refusal_reason = STORAGE_REFUSAL_UNMOUNTED` and zero capabilities.
`PARTITION_ENUMERATE` returns every validated partition in bounded 64-entry
pages with separate discovery, signature, recognition, support, metadata,
mount, refusal and duplicate-ID states; `LIST_DIR_V2` returns at most four
entries per page with a single-use 64-bit continuation token; `STORAGE_STATS`
reports measured stack/table/cache/peak counters. Records travel in the
8,192-byte `MAX_IPC_PAYLOAD_BYTES` copy-through payload. Paths are limited to
128 bytes, each component to 64 bytes and 16 components; `.`/`..`, backslashes,
NUL and control bytes are rejected and checked child joins cannot overflow.
Entry names in replies are limited to 64 bytes; a directory reply returns at
most four entries; a file read returns at most 256 bytes and protocol-v2
read/write chunks carry at most 4,096 bytes. The service owns 12 open-file
slots, 8 open-directory slots, 128 partition outcomes, a streaming directory
path with zero directory cache, and 5 mount slots plus 5 tombstone records
(43,568 B of accounted static tables against a 65,536 B limit), including full
`CallerIdentity` owners in the handle tables, enforced by
compile-time assertions and logged at startup, all in static `.bss`/`.data`
inside its ELF image pages; it allocates no heap and keeps an explicit 20-page
(80 KiB) stack. Generation-tagged service handles reject stale
close/read/stat/list requests, and continuation tokens reject stale,
forged and cross-handle use. Duplicate derived volume IDs are rejected
fail-closed with `[STORAGE] duplicate volume id rejected slot N`. New records
and handlers are additive; existing opcode layouts are unchanged. Opcode 22
record sizes are `VolumeEnumerateRequest` 16 B, `VolumeEnumEntry` 96 B and
`VolumeEnumerateReply` 504 B; opcode 23 uses 112-byte entries and a 7,200-byte
reply; opcode 24 uses a 40-byte request and 384-byte reply; opcode 25 uses a
16-byte request and 96-byte reply.

### Verification and limits

The isolated `storage_probe` diagnostic runs the probe as an ordinary ring-3
process with only one endpoint capability, against a disposable eight-partition
read-only disk fixture (five mounted FAT volumes, two unrecognized partitions
and one slot-limit FAT12 partition). It exercises volume discovery, mount information, full
volume records with stable unique volume IDs, directory enumeration, stat,
open, bounded reads (including offset and EOF), stale/closed handles, invalid
paths, invalid volumes, invalid IPC pointers, call timeout, unauthorized
block/service-start requests, per-volume flush of a read-only volume, a clean
unmount, busy refusal without the force flag, forced-unmount handle
invalidation, zeroed volume-slot tombstones with a stable volume count, and
`STATUS_NO_DEVICE` for new operations on unmounted slots. The QEMU harness
checks the probe summary `volumes=5 dirs=4 reads=10 negative=30`, the
partition-state line `partitions=8 mounted=5 unrecognized=2 slot_limit=1`, the
passed marker, clean supervisor/probe termination and an unchanged disposable
disk hash. The separate `storage_write` diagnostic builds a temporary writable
two-volume disk (FAT32 with one seeded file and bounded NovaFS) and runs three
QEMU/OVMF boots: boot 1 streams 36,512 bytes to `/write.dat` on each volume in
4 KiB chunks (73,024 bytes total), appends, verifies readback, refuses a
non-forced unmount while a writable handle is open, performs per-volume and
global flush, enumerates a 71-entry FAT32 root and a 16-entry NovaFS directory
across single-use continuation tokens (including successful legacy `LIST_DIR`
pagination) while rejecting stale, forged, foreign-handle, closed-handle,
replayed legacy cookie and `max_entries == 0` negatives, runs the identity and
permission suite described below, force-unmounts volume 0 and checks stale
handles and `STATUS_NO_DEVICE`, clean-unmounts volume 1, verifies the opcode 22
mounted/tombstone entries plus three appended non-slot entries and opcode 23
mounted, unmounted, unrecognized, disabled, mount-failed and damaged states,
and queries `STORAGE_STATS`; it prints
`[STORAGE-WRITE] PASS volumes=2 streams=2 bytes=73024 flushes=3 unmounts=2 faults=0 negatives=22`
as the unchanged legacy summary and a separate identity suite marker, and the
disposable disk changes. Boot 2 runs on the same disk, verifies the two files
read back byte-for-byte, prints
`[STORAGE-WRITE] REBOOT volumes=2 files=2 bytes=73024`, confirms the two
volume IDs are identical to boot 1 and leaves the disk hash unchanged. The
third boot uses a fresh disk under a `blkdebug` `flush_to_os` EIO fault,
checks failed mutations/flushes, refused forced unmounts, retained mounts and
handles, and the lines `[STORAGE] global flush volume 0 status 18` followed by
`[STORAGE] global flush volume 1 status 18` plus
`[STORAGE] unmount refused dirty volume 0 status 18` and
`[STORAGE] unmount refused dirty volume 1 status 18`. The normal production
test verifies the opposite separation: no probe markers, no legacy
ATA/storage markers, real no-device state reported by the service and
supervisor, and unchanged diskless behavior. The separate `block-test`
diagnostic test still runs the exhaustive malformed GPT/FAT metadata and
FAT12/16/32 fixture checks, and diagnostic tests retain their strict negative
assertions. The full QEMU suite has eight sequential tests (normal,
storage_probe, storage_write, exception, page_fault, block, driver, dma).

At that read-only milestone the filesystem remained read-only. That state is
superseded by the 2026-12-21 update: bounded FAT32/NovaFS writes and signed
disk-backed `.nexe` loading now exist. Per-user storage authorization is active
through kernel-managed process principals (section 8.6). There is still no
kernel VFS, no general application file ABI and no caching layer beyond
bounded service tables. Kernel-side validation keeps ELF
checking, address-space isolation, W^X and resource limits in the trusted path
and never lets an ordinary client grant itself executable authority. See
[PROCESS-MODEL](../processes/PROCESS-MODEL.md).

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

Implemented bounded read/write: FAT32 and NovaFS (FS-1). Potential later
read/write support:

- FAT12 and FAT16 (currently mounted read-only).
- exFAT (FS-2, not started).
- NTFS, subject to implementation and compatibility limits.
- Later official formats from D-124 (ext2/3/4 and conditional Btrfs/XFS).

Filesystem support must be tested for correctness, recovery, permissions,
large volumes and power loss. Read-only support must be labelled separately
from full read/write support. Metadata validation is not mounting, and a
read-only mount boundary is not a writable filesystem or a general VFS.

NovaFS now implements checksummed copy-on-write nodes, dual superblocks,
permissions and ownership, `fsync`/`verify` and a bounded 16 MiB model. Remaining
NovaFS research topics: journaling, compression, snapshots, encryption,
allocation strategy, repair tools, large-volume limits and a QEMU multi-boundary
crash suite. These are topics, not features.

**Filesystem expansion review (2026-12-21):** The owner approved storage
freedom principles (D-123): users choose a filesystem independently per
partition, every officially supported format must ultimately provide genuine
read/write and formatting, system-partition choice is supported where
technically possible with a separate FAT ESP, and NOVA never silently reformats.
F-01 is amended by D-124 after the owner's Q-014 option A answer: official
long-term targets are FAT12/16/32, exFAT, NTFS, ext2/3/4 and NovaFS, with UDF
for optical/large writable removable media once driver support exists and
Btrfs/XFS conditional. D-136 (Q-026) amends F-02 and D-096 for a separate
FAT32 ESP/boot chain with Limine, A/B kernels, a signed read-only early ring-3
loader and recovery fallback, and user-selectable validated system filesystems
(initially NovaFS and FAT32). Runtime boot and installer remain unchanged.
Current installer limits: fixed five partitions with FAT32 ESP and NovaFS for
system, recovery and data;
no per-partition selector, deletion, resizing, MBR write or encryption. exFAT, NTFS, ext2/3/4 and XFS signatures are reported only as untrusted,
disabled format hints and are never parsed, mounted or written; Btrfs, UDF,
HFS+, APFS, ZFS, ReFS, F2FS and ISO 9660 are not detected, parsed or mounted
today. Capability levels,
candidate comparison, Rust library research, boot/early-loader and installer
architecture, writable-safety rules, hardware and encryption requirements are
in [FILESYSTEM-EXPANSION-PLAN.md](../filesystems/FILESYSTEM-EXPANSION-PLAN.md).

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

## 8. Phase FS-1 storage foundation (2026-12-21; final acceptance work 2026-12-22)

This section records the FS-1 storage foundation on the local tree, including
the final acceptance work that exposed every discovered partition, added
paged directory continuation and storage statistics, and added host
crash-consistency fault-injection sweeps. Runtime per-user permission
enforcement is implemented through kernel-managed process principals and the
additive identity-bearing receive syscall (section 8.6); the installer
partition protocol is still a design only. No exFAT, NTFS, ext2/3/4, UDF,
Btrfs, XFS or other foreign format is enabled,
validated or mounted. exFAT, NTFS, ext2/3/4 and XFS signatures are reported as
untrusted detection hints only, their partitions remain visible, and FS-2 has
not started.

### 8.1 Audit findings

The pre-FS-1 audit of `services/storage` and its libraries found:

- No stable volume ID, mount record, mount mode, grant or refusal reason;
  clients received only `VolumeInfo` (partition index, FAT type, geometry,
  writable flag and GPT partition name).
- No unmount and no per-volume flush. The global flush stopped at the first
  error. An invalid volume index and an unmounted slot used the same
  `STATUS_INVALID_ARGUMENT` result instead of `STATUS_NO_DEVICE`.
- Fixed service credentials (`Credentials::new(0, 0)`) with no authenticated
  caller UID. IPC exposes a sender PID only, so per-user grants cannot yet be
  enforced inside the service.
- Hard-coded FAT-then-NovaFS format selection with no registry, capability
  level, role policy or disabled descriptor seam for future formats.
- The FAT12/FAT16 validator read bytes 36..39 (the extended boot signature
  and serial area) as `BPB_FATSz32` and rejected a FAT12/FAT16 volume with a
  non-zero extended boot signature or serial. The parser now selects the
  layout from `BPB_FATSz16` and does not read FAT32 geometry fields on
  FAT12/FAT16; the extended boot serial is read only when the boot signature
  is `0x29`.
- Old limit notes in this page (opcodes 1-9, 512-byte payloads, 8 open files)
  were stale; the current values are recorded above.

### 8.2 Implemented foundation

- **Volume identity and collision handling.** `crates/filesystem/src/volume.rs`
  derives a deterministic non-zero 16-byte ID by mixing the GPT unique GUID
  (or the same zero field when the GUID is all zero, reported as
  `GeometryDerived`), partition index, first LBA, block count, filesystem type
  and filesystem serial. Labels and discovery order are not inputs. Host tests
  cover reboot determinism (eight repeated derivations), duplicate partition
  identifiers (the same GUID on another entry stays distinct because index and
  geometry are mixed), geometry changes, cloned disk images (same ID on
  purpose, because the ID denotes the volume lineage independent of the
  physical attachment), malformed identifiers (all-zero GUID falls back to
  geometry; all-0xFF and partial GUIDs remain opaque nonzero data; no parser
  panic), and registry collisions. `VolumeIdRegistry<5>` keeps the first ID
  and rejects a duplicate insert without changing the registry. The service
  uses that registry during discovery: a later duplicate is skipped and logged
  as `[STORAGE] duplicate volume id rejected slot N`, never overwriting the
  first mount. Cloned disks attached at the same time are not supported yet;
  future multi-device discovery must reject or disambiguate a cross-device
  duplicate ID.
- **Mount records, modes and grants.** `MountRecord` carries identity, device
  identity, geometry, filesystem type/version, label, mount mode, mount
  grant, encryption state, refusal reason and capability flags. Modes are
  `ReadOnly`/`ReadWrite` (protocol codes 1/2); refusal reasons map to stable
  error classes. `MountGrant` holds the system grant and up to eight per-user
  grants with mode and label-edit flag; only `System` or an authenticated
  `Administrator` may grant/revoke, UID 0 has no implicit bypass and an
  administrator still needs an explicit data grant. Runtime enforcement is
  active: the service authorizes every open, read, write, stat, directory,
  flush, unmount, grant and administrative request from the kernel-delivered
  principal (section 8.6). Handles record the complete opening identity.
- **Format registry seam.** `crates/filesystem/src/format_registry.rs` carries
  capability levels, role availability and format-role masks. Only FAT12,
  FAT16, FAT32 and NovaFS are enabled; exFAT, NTFS, ext2/3/4, UDF, Btrfs and
  XFS descriptors are disabled. FAT32 remains ESP-only for formatting and
  NovaFS remains system/recovery/data. The service checks the registry before
  mounting. Signature detection is an untrusted hint (`nova-filesystem::discovery`):
  FAT12/FAT16 type labels are read at offset 54..61 and FAT32 at 82..89, while
  exFAT/NTFS OEM identifiers use offset 3..10. A corrupt NovaFS (`ReadOnlyCorrupt`)
  is reported as mount-failed/damaged with `fs_type = 0`, never as validated or
  mount-permitted, and discovery never repairs it. In the defensive duplicate-ID
  branch, duplicate refusal takes precedence over a disabled-format or damaged
  refusal and no mount is created.
- **FAT serial extraction.** `crates/storage/src/fat.rs` exposes the validated
  BPB volume serial when the extended boot signature is `0x29`, or zero
  otherwise, and `FatVolume` still cannot be fabricated by callers.
- **Bounded paths and names.** The service validates every path before
  dispatch: maximum 128 bytes total, 64 bytes per component and 16 components.
  `.`/`..`, backslashes, NUL and control bytes return `STATUS_PATH_INVALID`;
  an oversized component, component count or total returns
  `STATUS_NAME_TOO_LONG`. Normalization copies into a fixed stack array;
  `join_child_path` uses checked addition plus component/control validation for
  recursive removal (bounded to depth 8 and 16 entries per level), and reply
  names are capped at 64 bytes with truncation checked before copy.
- **Streaming I/O.** Protocol-v2 reads/writes use bounded 4,096-byte chunks
  with 64-bit offsets and repeated requests; the writable probe streams
  36,512-byte files on both filesystems, appends, reads back and verifies every
  byte. Large-file streaming is therefore chunk-bounded, not a larger IPC
  message.
- **Cache and static-table budgets.** The old 64-entry directory cache is
  removed. Directory pages stream directly into the bounded reply record on
  the stack, so the directory cache is 0 B (limit 0 B) and the accounted
  static table budget is 43,568 B (limit 65,536 B): 12 open-file and 8
  open-directory slots including full `CallerIdentity` owners, the 8,192-byte
  request buffer, the 17 KiB partition list, 128 partition outcomes, 5 mount
  slots and 5 tombstones. Compile-time assertions reject growth beyond either
  limit; startup logs `[SVC] Storage static table budget bytes: 43568` and
  `[SVC] Storage directory cache limit bytes: 0`. There is no heap.
- **Partition discovery states.** Discovery validates the GPT, then for every
  partition records `DISCOVERED`, `TABLE_VALIDATED`, `SIGNATURE_DETECTED`,
  `FORMAT_RECOGNIZED`, `FORMAT_SUPPORTED` or `FORMAT_DISABLED`,
  `METADATA_VALIDATED`, `MOUNT_PERMITTED` or `MOUNT_REFUSED`,
  `MOUNTED_RO`/`MOUNTED_RW`, `MOUNT_FAILED`, `DUPLICATE_ID` and the refusal
  reason. Disabled or unrecognized partitions are never mounted, formatted or
  modified. Validated filesystem codes are kept separate from the untrusted
  `detected_fs_type` signature hint.
- **Paged directory continuation.** Opcode 24 (`LIST_DIR_V2`) returns at most
  four entries per page with a non-zero, single-use 64-bit token stored in the
  open-directory slot. Token zero starts at the first entry; a replayed,
  forged, cross-handle or legacy-mismatched token returns
  `STATUS_STALE_CONTINUATION` (25); a closed or invalidated handle returns
  `STATUS_STALE_HANDLE`. FAT read and FAT write stream from their slot/entry
  cursors; NovaFS reads its bounded 16-entry directory onto the stack and pages
  over the sorted slice, so the service holds no directory cache. The FAT
  directory layers return each page as a `DirectoryPage`. Legacy opcode 4
  (`LIST_DIR`)
  keeps its layout and carries the low 32 bits of the same single-use token in
  `DirEntry.cookie`. A directory changed between pages can duplicate or omit
  an entry after the cursor; clients that need a stable snapshot restart with
  token zero. NovaFS directories remain capped at 16 entries; FAT32 directories
  are unbounded up to the volume geometry.
- **Resource instrumentation.** The service samples RSP at entry, loop,
  dispatch, statistics and every block read/write/flush, and counts live
  open-file and open-directory peaks. Opcode 25 (`STORAGE_STATS`) returns the
  stack limit and sampled high-water, static table budget/limit, zero cache
  usage, request buffer and largest reply record sizes, table limits and peaks,
  volume/partition counts and the sample count. The stack value is a sampled
  lower bound, not a painted-stack maximum.
- **Crash consistency and recovery.** Host fault-injection sweeps in
  `fat_write.rs` fail each write and flush boundary for create, long-name
  create, mkdir, extend, rewrite, truncate, rename, delete and flush; a fresh
  mount must succeed, unrelated `/CANARY.TXT` and `/DIR` must survive and the
  root must list. FAT32 is not journaled: a crash inside an in-place metadata
  update can leave stale size/chain linkage, orphaned clusters or both names
  after a rename, and NOVA performs no automatic repair. NovaFS sweeps fail
  every write and flush call for create, mkdir, extend, rewrite, 10 KB write,
  truncate, delete, rename and `fsync`; the copy-on-write roots and dual
  superblocks leave either the previous generation or the complete new
  generation, verified by `verify` and `fsck`, with the unrelated canary
  intact. No QEMU block-layer multi-boundary crash suite or FAT fsck/repair tool
  exists yet.
- **Dirty tracking and safe unmount.** `MountLifecycle` records a dirty flag
  whenever a writable mount is mutated or a flush fails; it clears only after
  a successful flush or clean unmount. See section 8.5 for the exact forced
  unmount policy.
- **Protocol additions.** Additive opcodes 19 `VOLUME_RECORD`, 20
  `FLUSH_VOLUME`, 21 `UNMOUNT`, 22 `VOLUME_ENUMERATE`, 23
  `PARTITION_ENUMERATE`, 24 `LIST_DIR_V2`, 25 `STORAGE_STATS` and 26
  `MOUNT_GRANT` keep all existing opcode layouts unchanged and remain at
  `ABI_RECORD_VERSION = 1`. Opcode 26 takes a 40-byte `MountGrantRequest`
  (`header`, `volume_index`, `action` `SET=0`/`REVOKE=1`, nonzero `uid`,
  `mode` `READ_ONLY=1`/`READ_WRITE=2`, `can_edit_label` zero/one and
  `reserved` zero) and replies with the 16-byte `FileOpReply`. Invalid fields
  return `STATUS_INVALID_ARGUMENT`; only `System` or an authenticated
  `Administrator` may mutate grants, and no other opcode layout changes.
  `VOLUME_ENUMERATE` returns the first `VOLUME_COUNT` slot entries (mounted or
  unmounted tombstones) exactly as before, then appends partitions discovered
  without a volume slot in partition order up to the five-entry reply
  capacity, with their derived ID, geometry, validated `fs_type` (zero before
  validation), refusal reason and zero mode/mounted fields. `VOLUME_RECORD`,
  `MOUNT_INFO`, flush, unmount and path calls on unmounted slots return
  `STATUS_NO_DEVICE`. The unmounted tombstone labels its mode
  `STORAGE_MOUNT_NONE`, `mounted = 0`, refusal `UNMOUNTED` and zero
  capabilities.
- **Writable QEMU probe.** The `storage_write` diagnostic replaces the old
  write placeholder with three boots covering streaming, flush, failed flush,
  global flush continuation, dirty forced-unmount refusal, unmount after
  writes, stale handles, tombstone enumeration and reboot persistence. Boot 1
  also runs the authenticated identity and authorization suite: it starts as a
  System service, lowers itself through the diagnostic `IdentityAuthority`,
  tests unauthorized access and hidden volumes, administrator grant
  management without a data grant, read-only grant denial, authorized FAT32
  and NovaFS user reads, authorized FAT32 user write and flush, grant
  revocation, cross-user handle isolation, stale session handles, stale bind
  instance, nonzero reserved fields, invalid role, unsupported identity
  record version, role-`None` principal revocation, same-instance rebind with
  a fresh generation, old-handle stale rejection, System-only and stale
  `SYS_IDENTITY_VERIFY` checks and the dead-owner cleanup fixture. It ends as
  administrator 1001 with read-write grants on both volumes so the existing
  unmount, partition, tombstone and statistics checks run through the
  authenticated administrator path. The identity line ends
  `negatives=38 principal_revoke=pass`; the legacy streaming summary string
  is unchanged.

### 8.3 Protocol ABI, bounds and handle-safety audit

Every new opcode uses a fixed-size request/reply record validated by the
service's exact-length readers and the shared 8,192-byte payload ceiling.
Header version, opcode, record size and sequence are checked before dispatch;
unknown opcodes fail with `STATUS_NOT_SUPPORTED`; invalid header fields,
truncated or padded requests, wrong record sizes and non-zero reserved
fields fail with `STATUS_INVALID_ARGUMENT` without changing state. Requests
shorter than the 16-byte request header are cancelled without a reply.

| Opcode | Records | Audit result |
| --- | --- | --- |
| 19 `VOLUME_RECORD` | Request 24 B, reply 128 B | Exact request length; `volume_index` bounds-checked; unmounted slot returns `STATUS_NO_DEVICE`; reserved must be zero; label copy is bounded to 36 bytes. Existing opcodes 1-18 unchanged. |
| 20 `FLUSH_VOLUME` | Request 24 B, reply 16 B | Exact length; reserved must be zero; invalid index returns `STATUS_INVALID_ARGUMENT` and unmounted slot `STATUS_NO_DEVICE`; read-only/refused mounts are a successful no-op; writable flush errors map to `STATUS_IO` and leave dirty state. |
| 21 `UNMOUNT` | Request 24 B, reply 16 B | Exact length; only flag `0` or `STORAGE_UNMOUNT_FLAG_FORCE` accepted, any other bit rejected; busy check, flush-before-invalidate and failed-flush state retention are enforced; post-success new opens return `STATUS_NO_DEVICE`, old handles return `STATUS_STALE_HANDLE`. |
| 22 `VOLUME_ENUMERATE` | Request 16 B, entry 96 B, reply 504 B | Request has no fields beyond the header; padded 17-byte request rejected, no extra bytes accepted; reply stays far below the 8,192-byte ceiling. `VolumeEnumEntry` is 96 bytes with no padding: 16-byte ID, two 64-bit geometry fields, six 32-bit fields, 36-byte label and 32-bit reserved field; `VolumeEnumerateReply` is 16-byte header + count/reserved + 5 entries = 504 bytes. The first `VOLUME_COUNT` entries keep their mounted/tombstone meaning; partitions without a volume slot are appended until the five-entry capacity. Entries after `count` stay zero; enum records carry no handles and cannot mutate state. |
| 23 `PARTITION_ENUMERATE` | Request 24 B, entry 112 B, page reply 7,200 B | Exact request length; `start_index` past the end returns `count = 0`, `next_index = total`; `max_entries == 0` returns `count = 0` with `next_index = start_index` when `start_index < total`; otherwise `max_entries` is clamped to the 64-entry reply array and entries after `count` stay zero. Response is header + total/count/next_index/reserved + 64 entries of 112 bytes, within the 8,192-byte payload ceiling. `detected_fs_type` is an untrusted hint; `fs_type` is non-zero only after metadata validation; `volume_index` is `STORAGE_VOLUME_INDEX_NONE` when there is no slot. State bits and refusal are distinct for unrecognized, disabled, mount-failed, duplicate-ID, slot-limit, read-only, read-write and unmounted partitions. Read-only, no handles, no writes. |
| 24 `LIST_DIR_V2` | Request 40 B, reply 384 B | Exact request length; non-zero `reserved` rejected; `max_entries` clamped to four and zero rejected with `STATUS_INVALID_ARGUMENT` (also for legacy opcode 4 `LIST_DIR`); reply has header + count/has_more/next_token + four 88-byte entries. Token zero starts; a non-zero token must equal the single-use token stored for that live directory handle/generation and is rotated on every successful page; replay, forgery, another handle's token or a stale legacy cookie returns `STATUS_STALE_CONTINUATION` (25); closed/unmounted handles return `STATUS_STALE_HANDLE`. `DirEntry.cookie` carries the low 32 bits of `next_token` for legacy clients. No cache and no unbounded allocation. |
| 25 `STORAGE_STATS` | Request 16 B, reply 96 B | Exact header-only request; no fields or reserved bytes; reply has header + twenty 32-bit fields (stack, static tables, zero cache, buffers, table limits/peaks, volume/partition counts, samples, reserved zero). Requires `System` or authenticated `Administrator`; read-only measurement, no handles and no state change. |
| 26 `MOUNT_GRANT` | Request 40 B, reply 16 B | `MountGrantRequest` has `header` (16), `volume_index`, `action` (`SET=0`, `REVOKE=1`), nonzero `uid`, `mode` (`READ_ONLY=1`, `READ_WRITE=2`), `can_edit_label` (0/1) and `reserved` (must be zero). `SET` requires a valid mode and label flag; `REVOKE` requires both zero. Requires grant-management authority (`System` or authenticated `Administrator`); invalid volume/fields/authority return `STATUS_INVALID_ARGUMENT`/`STATUS_NO_DEVICE`/`STATUS_PERMISSION`. Reply is `FileOpReply` (16 B). |

Existing handle-generation safety is preserved: service handles are
generation-tagged and stale close/read/stat/list requests fail; unmount
invalidates all file and directory handles on the volume only after a
successful flush, so stale tokens also become `STATUS_STALE_HANDLE`. The
writable probe checks stale read, stale close and `STATUS_NO_DEVICE` on
`VOLUME_RECORD` and stat after unmount, plus busy refusal, truncated record,
reserved-bit, invalid-flag and padded enumeration negatives, and the new
token replay/forgery/foreign-handle/closed-handle/legacy negatives. Host tests
in `nova-syscall` assert the opcode set, record sizes and offsets;
`VolumeEnumEntry`, `VolumeEnumerateReply`, `PartitionEnumEntry`,
`PartitionEnumerateReply`, `ListDirV2Request`, `ListDirV2Reply`,
`StorageStatsRequest`, `StorageStatsReply` and `MountGrantRequest` size
assertions are part of that suite. Opcodes 1-26 are unique, stable numeric
assignments; opcodes 27 and above are unknown and return
`STATUS_NOT_SUPPORTED`.

### 8.4 Enumeration and discovery limits

Discovery enumerates partitions independently of successful mounting. The
GPT is validated first; each of up to 128 entries then gets one of these
distinct outcomes: recognized and mounted (read-only or read-write), recognized
but disabled by the format registry (`UNSUPPORTED_FORMAT`), recognized but
metadata validation or mount failed (`MOUNT_FAILED`), validated but refused
because the five-volume slot table is full (`SLOT_LIMIT`), validated but a
derived ID collided with an earlier partition (`DUPLICATE_ID`), or no
recognized signature/filesystem (`UNRECOGNIZED`, with `fs_type = 0`).
Signature hints (exFAT, NTFS, FAT variants, ext2/3/4, XFS, NovaFS) are
detection only and never trusted metadata; disabled formats are never mounted,
formatted, repaired or written. Validation failures never modify a volume.
A FAT32 volume whose BPB validates read-only but fails the writable writer's
mount check falls back to a read-only mount with `UNSUPPORTED_FEATURE`; the
storage-probe fixture exercises this path with a valid FAT32 volume whose FAT
mirroring is disabled. No write is attempted.

`VOLUME_ENUMERATE` (opcode 22) keeps mounted slot/tombstone compatibility for
its first `VOLUME_COUNT` entries and appends non-slot partitions in partition
order up to five entries. `PARTITION_ENUMERATE` (opcode 23) returns all
validated partitions in bounded 64-entry pages with `total`, `count` and
`next_index`; repeated requests are stable. Unmounted partitions keep their
outcome and slot index; their mounted bits are cleared and refusal becomes
`UNMOUNTED`. A malformed GPT fails discovery (`STATUS_IO`) without exposing
partial metadata. Duplicate derived IDs are rejected fail-closed during
discovery as described in section 8.2 and remain visible with the
`DUPLICATE_ID` bit and refusal. There is no hot-plug/removal path yet; all
partitions are discovered once at service start.

### 8.5 Forced unmount and dirty-data policy

The exact implemented policy is:

- `UNMOUNT` accepts only flags `0` (normal) or `STORAGE_UNMOUNT_FLAG_FORCE`.
  Any other bit returns `STATUS_INVALID_ARGUMENT`.
- A normal unmount on a mount with any open file or directory handle returns
  `STATUS_BUSY` (15) without flushing, invalidating or changing the mount.
- `FORCE` is permitted with open handles, but **it never skips the flush and
  never discards dirty data**. It means "flush, then close/invalidate open
  handles and unmount even if clients are still using them".
- Every writable mount is flushed before unmount, whether normal or forced.
  Read-only mounts need no data flush; only read-only backend handles are
  closed.
- If the writable flush fails (for example `STATUS_IO` 18 from an injected
  device flush error), the unmount is refused: the mount stays mounted, every
  handle stays live, no tombstone is written and the dirty flag stays set.
  The service logs `[STORAGE] unmount refused dirty volume N status S` for a
  dirty mount (or `[STORAGE] unmount refused volume N status S` when not
  dirty) and returns the flush error to the caller. Repeated forced attempts
  fail the same way until a flush succeeds.
- Global `FLUSH` attempts every volume even after a failure, logs
  `[STORAGE] global flush volume N status S` for each volume in order and
  returns the first non-`NO_DEVICE` error. A failed flush on one volume does
  not clear its dirty flag or stop the later volume from being flushed.
- Only after a successful flush does unmount close read-only FAT handles,
  invalidate all file/directory handles on that volume, clear the lifecycle,
  save the `MountRecord` in the tombstone table and set the mount slot to
  `None`. New operations return `STATUS_NO_DEVICE` and stale handles return
  `STATUS_STALE_HANDLE`.
- The QEMU fault boot injects `flush_to_os` EIO with `blkdebug` and proves
  the policy on both FAT32 and NovaFS: failed mutations and flushes, two
  dirty mounts retained, three refused unmounts, both mounts still present,
  global flush order 0 then 1 with status 18, and both dirty-refusal logs.
  Dirty detection covers failed mutations/flushes; the host crash sweeps in
  section 8.2 cover interrupted on-disk metadata, and no silent discard is
  possible on the unmount path.
- Caller authority: only `System` or an authenticated `Administrator` may
  request `UNMOUNT` or `FORCE`. A standard `User` is refused even with a data
  grant; an unauthenticated, missing, stale or mismatched identity fails
  closed. The writable probe verifies administrator unmount/force-unmount,
  standard-user denial and unauthenticated denial through the real IPC path.

### 8.6 Authenticated caller identity (implemented)

Runtime per-user authorization is active. The storage service receives every
request through additive syscall 48 (`SYS_IPC_RECEIVE_IDENTITY`), validates the
kernel-supplied identity against the receive sender PID and fails closed with
`STATUS_PERMISSION` (without changing mounts, handles or grants) when the
identity is absent, malformed, stale, version-mismatched or inconsistent. The
fixed `Credentials(0, 0)` service shortcut and `SERVICE_CREDS` constant are
removed from runtime authorization; NovaFS credentials are derived from the
authenticated principal after the mount-grant check, and a `User` identity can
never carry UID 0.

1. **Process-principal representation.** Each process slot has one
   kernel-managed `CallerIdentity` record (72 bytes, `#[repr(C)]`, with its own
   `abi_version = 1` and `size = 72`). The exact field layout and validation
   rules are in
   [SYSCALL-ENTRY: Authenticated identity and principal calls 48-51](../syscalls/SYSCALL-ENTRY.md#authenticated-identity-and-principal-calls-48-51)
   and [PROCESS-MODEL: Process principal](../processes/PROCESS-MODEL.md#process-principal).
   The kernel allocates the record with the process slot (`System` for trusted
   kernel-started services and root images, `Unauthenticated` for raw
   `SYS_SPAWN` children of System/Unauthenticated parents, inherited user
   fields with a fresh process instance for children of a bound `User` parent,
   parent-derived for signed `.nexe` apps) and removes it on teardown. A bind
   can never create `System`; a target `System` principal can only be lowered
   by that same process, and another process's `System` target returns
   `STATUS_PERMISSION`. Process termination and PID reuse cannot inherit a
   previous principal; stale targets return `STATUS_STALE_IDENTITY` (26). The
   accounts service receives the non-transferable `IdentityAuthority` handle
   at slot 3 (`0x0001_0003`), binds the caller's live PID/instance on a
   successful `OP_SIGN_IN`, revokes it with a role-`None` bind on lock or
   sign-out, and authorizes sensitive account operations from the captured
   caller identity (owner creation System-only; list, password change, lock
   and sign-out exact bound user; unlock and locked sign-out the same revoked
   process instance; session rollback on failed bind). Built-in user-facing
   apps use the parent-derived application launch path and are
   Unauthenticated or inherited user, not System. The writable storage probe
   receives the same authority only in the `storage-write-test` diagnostic
   feature build.
2. **Exact delivery mechanism.** Additive syscall 48 takes the same 48-byte
   `IpcReceiveRequest` as `SYS_IPC_RECEIVE` and returns a 136-byte
   `IpcReceiveIdentityResponse` = the unchanged 64-byte `IpcReceiveResponse`
   followed by the 72-byte `CallerIdentity`. The kernel captures and validates
   the sender identity in `prepare_sender` at send/call time and stores it
   with the pending message, so payload, transferred handles, one-shot reply
   handle and identity are delivered atomically and cannot disagree. Timeout,
   cancellation, fault, peer death and pre-delivery error responses carry the
   structurally empty `CallerIdentity::EMPTY` (version 1, size 72 and zero
   identifiers, fail-closed). `SYS_IPC_RECEIVE` and all existing storage request/reply
   layouts are unchanged; old receive callers remain `Unauthenticated` for
   policy purposes and storage refuses them. Request bytes never carry
   trusted identity fields, and transferring endpoints or reply handles never
   changes the recorded sender.
3. **ABI and compatibility.** Syscalls 48-51 are appended after existing
   syscalls 0-47; no existing number, behavior or fixed layout changes. The
global ABI `VERSION_VALUE = 0x0410` and `ABI_RECORD_VERSION = 1` are not bumped
   because the extension is additive, while `CallerIdentity` carries its own
   `abi_version` and exact `size` so future identity changes are versioned
   independently. Syscall 49 (`SYS_IDENTITY_BIND`) validates the 72-byte
   request, requires the `IdentityAuthority` capability and `IDENTITY_BIND`
   right, checks the live target instance (`Created`, `Ready` or `Running`, not
   exited/faulted) and assigns a fresh monotonic `session_generation`; with
   role `None` and zero account fields it revokes a bound `User` to
   `Unauthenticated` with the same PID/instance and lowers every other live
   `User` principal sharing that revoked `session_generation` (raw children
   spawned during the session) while independently bound sessions and `System`
   stay valid; a new bind on an existing `User` target also lowers the other
   live `User` principals of the target's previous session generation, so
   inherited children of the earlier session lose user authority. Syscall 50
   (`SYS_IDENTITY_INFO`) is a self-only query. Syscall 51
   (`SYS_IDENTITY_VERIFY`) is a System-only 24-byte request/16-byte reply check
   of one known PID/instance that returns only `live` (0 or 1) and a reserved
   zero word, with `STATUS_STALE_IDENTITY` for dead, reaped or reused
   instances. Malformed records, nonzero reserved fields and invalid roles
   return `STATUS_INVALID_ARGUMENT`.
4. **Authorization rules.** On every open, stat, read/write, create, delete,
   rename, directory, flush, unmount, force-unmount and grant request the
   service resolves `System` to `GrantSubject::System` and `User`/
   `Administrator` to the matching user subject. `System` needs the explicit
   system grant; `User` and `Administrator` need an explicit per-user grant;
   an administrator still needs a data grant. Read-only grants refuse writes;
   per-volume flush needs write access on a writable mount or read access on a
   read-only mount; global flush, grant changes, partition enumeration,
   storage statistics and unmount/force-unmount are restricted to `System` or
   an authenticated `Administrator`. Standard users cannot unmount or
   force-unmount even with a grant. Volume visibility follows the read grant;
   appended non-slot partitions are administrator-only. Opcode 26 changes
   grants only after checking grant-management authority and validates the
   action, mode, nonzero UID, label flag and reserved fields. Every
   volume-indexed handler authenticates before mount-mode, refusal or
   missing-slot checks, so unauthorized callers cannot distinguish mounted,
   refused, read-only or unmounted slots. An authorized caller that holds
   only a read grant on a volume that cannot accept writes gets the precise
   refusal or mode status (`STATUS_NOT_SUPPORTED` for read-only FAT12/16
   mounts and read-only media); a write request on a writable volume without
   a write grant remains `STATUS_PERMISSION`. The legacy `VOLUMES` reply and
   `VOLUME_ENUMERATE` report the current mounted-slot count in `reply.count`
   with unused entries of the fixed five-entry array zeroed (documented Low:
   an unprivileged caller can see the mounted-slot count).
5. **Handle ownership, reaping and stale protection.** File and directory
   handles store the complete opening `CallerIdentity`. A different principal,
   account, UID, GID or role gets `STATUS_PERMISSION`; the same user with a
   changed session generation, session, PID or process instance gets
   `STATUS_STALE_HANDLE`; unmounted or closed handles are stale. Handle
   generation tags and volume invalidation are unchanged. At the start of
   `dispatch_request` the service calls syscall 51 for each live handle owner;
   handles whose process instance is dead or reused are reclaimed, their mount
   lifecycle counts released and the count logged as `[STORAGE] reaped dead
   owner handles: N`. A syscall or unknown error keeps the handle (fail safe).
   Reaping is request-driven, not an asynchronous exit callback. A terminated
   process's handles cannot be used by another caller or by a later reused
   PID, and unmount remains the deterministic cleanup path.
6. **Testing.** Host tests in `crates/security/src/principal.rs`,
   `crates/accounts/src/authority.rs`, `crates/filesystem/src/authorization.rs`
   and `nova-syscall` cover principal lifecycle, inheritance, System
   protection, user revocation/rebind, inherited-session-child revocation with
   independent sessions preserved, zombie rejection, PID reuse, stale
   instances, accounts caller/session policy, grant/role policy, forged
   PID/UID mismatches, invalid versions and malformed/nonzero reserved records.
   The `storage_write` diagnostic identity suite exercises the real storage
   path with System, standard user and administrator bindings, FAT32 and
   NovaFS user reads, authorized user write/flush, read-only denial,
   unauthorized and grant-revoked denial, cross-user and stale handle
   isolation, malformed/stale bind rejection, role-`None` revocation,
   same-instance rebind, System-only and stale-instance `SYS_IDENTITY_VERIFY`
   checks and administrator unmount. The same first boot starts the real
   accounts service through a test-only service-control handle and passes its
   storage endpoint (granted the transfer right only in this diagnostic build)
   as the service argument, then exercises its live request handlers with real
   caller identities: System-only owner
   creation, System sign-in refusal, sign-in, list, lock, unlock, sign-out and
   caller denials. A separate cleanup fixture leaves a
   directory handle owned by the exited first probe; the verifier probe checks
   the reaping log and clean unmount, and the cleanup file is removed before
   normal tests run. Current QEMU results are recorded in
   [TESTING-STRATEGY](../testing/TESTING-STRATEGY.md) and
   [EVIDENCE-INDEX](../reports/EVIDENCE-INDEX.md). The kernel remains a trusted
   computing base for principal records; there is no general MAC model,
   per-user disk quota or OS-wide application login gate, and physical
   hardware has not been tested.

### 8.7 Installer partition-protocol design

The installer still holds its existing disk-wide target capability and fixed
five-partition layout. The FS-1 design in
[FILESYSTEM-EXPANSION-PLAN section 7.5](../filesystems/FILESYSTEM-EXPANSION-PLAN.md#75-installer-privilege-and-partition-protocol-design-fs-1-design-only)
splits discovery (read-only), confirmed partition-plan apply (plan hash,
current-table fingerprint, bounded create/delete/change-type operations,
1 MiB alignment, overlap/reserve checks, stale-plan refusal, ordered
primary/backup GPT writes, flush and readback, honest committed-range failure
reporting) and post-apply partition-scoped block handles with revocation.
The read-only discovery step can build on opcode 23: it exposes every
partition including unrecognized, disabled, mount-failed, damaged, duplicate-ID
and slot-limit entries, plus the distinct recognized/validated/mounted/read-only/
write states. The design keeps the ESP on firmware-compatible FAT32 for conventional
UEFI boot while allowing an independent filesystem choice per data, system,
recovery and applications partition from the officially supported list.
Formatting is a separate explicit action bound to the reviewed plan and a
typed destructive confirmation; a failed table or format operation reports
its committed range and never claims rollback. No partition-plan applier,
resize operation, per-partition filesystem selector or partition-scoped block
capability is implemented yet; no filesystem parsing moves into the kernel.

### 8.8 Verification and memory budget

Host tests in `nova-filesystem`, `nova-security`, `nova-storage` and
`nova-syscall` cover volume-ID stability and input sensitivity, the identity
audit (reboot, duplicate identifiers, cloned images, malformed GUIDs and
collision handling), mount modes and capability masks, refusal classes, grant
management (administrator rules, UID 0, label edit, full-table rejection),
principal creation/inheritance, System protection, self-lowering, user
revocation/rebind, zombie target rejection, stale target instances,
session-generation monotonicity, termination cleanup and simulated PID reuse
without inherited authority, accounts caller/session policy (owner creation,
sign-in preemption refusal, exact bound-user operations, locked unlock/sign-out
and session rollback), all runtime authorization policy cases (authorized
read/write, read-only write refusal, unauthorized access/unmount/force-unmount,
authorized administrator operation, forged PID/UID mismatch, stale
identity/handle, cross-user handle isolation, grant revocation, invalid
identity versions and malformed/nonzero reserved records), mount records, flush
busy/unmount planning and handle invalidation, dirty state transitions,
format-registry ordering/enablement/role rules, FAT volume serial extraction,
the FAT12/FAT16 layout rule, FAT12/FAT16/FAT32 signature recognition offsets,
malformed signature rejection, partition-state classification (including
defensive duplicate-ID, slot-limit and read-failure paths) and opcode-22
append selection in `nova-filesystem::discovery`, all protocol record
sizes/offsets including opcodes 22-26 and the identity ABI calls 48-51, and the
host fault-injection sweeps for FAT32 and NovaFS (every write and flush call
for create, long-name create, mkdir, extend, rewrite, write, truncate, delete,
rename and flush/fsync). The NovaFS sweep compares the complete recovered
directory tree and file contents against exactly the previous snapshot or the
complete successful new snapshot and rejects any other generation or state.

The isolated QEMU diagnostics check the full runtime paths. `storage_probe`
checks `volumes=5 dirs=4 reads=10 negative=30` and
`[IPC] Storage probe partitions=8 mounted=5 unrecognized=2 slot_limit=1`, with
an unchanged disposable disk hash. `storage_write` runs three boots: boot 1
checks the existing streaming, directory-continuation, partition-state,
tombstone and statistics behavior with the unchanged legacy PASS summary
`volumes=2 streams=2 bytes=73024 flushes=3 unmounts=2 faults=0 negatives=22`,
and runs the separate identity/authorization suite that verifies System,
standard-user and administrator principals, FAT32 and NovaFS user reads,
authorized user write/flush, read-only write refusal, unauthorized and
revoked grants, cross-user and stale handles, malformed/stale bind rejection,
role-`None` principal revocation and rebind, `SYS_IDENTITY_VERIFY`, dead-owner
handle reaping from a cleanup fixture and administrator unmount; boot 2 checks
both 36,512-byte files, identical
volume IDs and an unchanged disk; the blkdebug fault boot checks two dirty
retained mounts, three refused unmounts and global flush order 0 then 1. The
normal production test checks the opposite separation (no probe markers, real
no-device state). Current run status, exit codes, hashes and evidence are
recorded in [TESTING-STRATEGY](../testing/TESTING-STRATEGY.md) and
[EVIDENCE-INDEX](../reports/EVIDENCE-INDEX.md); physical hardware has not been
tested.

The service uses a 20-page (81,920 B) explicit stack, 43,568 B of accounted
static tables and a zero-byte directory cache, enforced by compile-time
assertions. All tables are static in `.bss`/`.data` with full owner identities
in the open-file and open-directory slots; reply records are stack values and
there is no heap allocation. Earlier streaming measurements showed the 8-page
and 16-page stacks were too small, so the stack was raised to 20 pages. The
`STORAGE_STATS` reply reports the current sampled stack high-water, open-file
and open-directory peaks and largest reply record; the sampled stack value is
a lower bound because instrumentation records RSP at entry, loop, dispatch,
statistics and block I/O boundaries rather than on a painted stack. The latest
`storage_write` evidence reports stack high-water 51,872 of 81,920 bytes
(11,975 samples), 43,568 of 65,536 static bytes, a zero-byte directory cache,
open-file peak 4 and open-directory peak 2; exact per-run values are recorded
by the QEMU probe evidence.

### 8.9 Remaining limits and open items

- Runtime per-user authorization is enforced for every storage operation from
  the kernel-delivered `CallerIdentity`. Remaining identity limits: storage
  reaps handles of dead process instances with `SYS_IDENTITY_VERIFY` at request
  dispatch, not through an asynchronous process-death callback; accounts has a
  single active session controller; user-facing apps run unauthenticated until
  a session binds them and there is no OS-wide application login gate;   there is no per-user disk quota. The legacy `VOLUMES` reply reports the
  current mounted-slot count in `reply.count` inside a fixed five-entry array
  with unused entries zeroed, so an authorized volume-enumeration caller can
  still observe the mounted-slot count (recorded Low). Legacy clients that use
  `SYS_IPC_RECEIVE` instead of call 48 are unauthenticated and fail closed for
  storage. The kernel remains the trusted computing base for principal records,
  and physical hardware has not been tested.
- FAT32 is not journaled. Ordered writes and dirty tracking reduce silent
discard, but an interruption inside an in-place metadata update can leave
stale size/chain linkage, orphaned clusters or both names after a rename;
  there is no FAT fsck/repair implementation and NOVA never repairs
  automatically during discovery or mount. NovaFS copy-on-write roots and dual
  superblocks preserve the previous or complete new generation in host fault
  sweeps; no QEMU block-layer multi-boundary crash suite exists yet.
- Directory continuation tokens are single-use and bound to a live handle and
  generation. A directory changed between pages can duplicate or omit entries
after the saved slot/name cursor; restarting with token zero is the defined
recovery. NovaFS directories remain capped at 16 entries; FAT32 directories
stream up to volume geometry. Legacy opcode 4 (`LIST_DIR`) exposes only the low 32 bits of
the token, so callers needing the full token space use opcode 24.
- Opcode 23 covers at most 128 validated GPT partitions per page sequence and
  opcode 22 appends at most five non-slot entries because of its existing
  five-entry layout. Partitions beyond 128 GPT entries are outside the
  validated parser limit. There is no hot-plug/removal path.
- Fixed limits remain: 5 volumes, 128 GPT/partition outcomes, 128-byte paths,
  64-byte components, 16 components, 64-byte entry names, 4 directory entries
  per reply, 12 open files, 8 open directories, zero-byte directory cache and
  8,192-byte IPC payloads. No label-edit opcode, encryption implementation,
  partition-plan applier or separate QEMU crash/power-loss suite exists yet.
  FAT12/FAT16 stay read-only; no new format is enabled.

[Back to top](#nova-os-storage-architecture)
