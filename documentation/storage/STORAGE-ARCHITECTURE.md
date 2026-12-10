# NOVA OS Storage Architecture

## Goals

NOVA OS should use storage efficiently and explain where every meaningful
category of consumed space goes. The operating system should not hide arbitrary
or unexplained fixed reservations.

Storage policies must account for reliability, filesystem metadata, recovery,
updates, security, and performance. Avoiding arbitrary reservations does not
mean eliminating necessary metadata or safety mechanisms.

## Capacity units

Use decimal SI units:

- 1 kB = 1,000 bytes.
- 1 MB = 1,000,000 bytes.
- 1 GB = 1,000,000,000 bytes.
- 1 TB = 1,000,000,000,000 bytes.

Use binary IEC units:

- 1 KiB = 1,024 bytes.
- 1 MiB = 1,048,576 bytes.
- 1 GiB = 1,073,741,824 bytes.
- 1 TiB = 1,099,511,627,776 bytes.

Never label a binary quantity as decimal TB. Always show the unit.

## Four-terabyte example

A drive marketed as 4 TB contains 4,000,000,000,000 bytes when its full
advertised capacity is present.

That is:

- 4.00 TB in decimal units.
- Approximately 3.64 TiB in binary units.

The drive does not contain 4 TiB. Formatting does not create additional bytes.
Partition tables, filesystem metadata, reserved filesystem structures, and
other explicitly allocated data affect formatted and user-available capacity.

## Required reporting layers

Storage interfaces should distinguish:

1. Device-reported physical capacity in bytes.
2. Decimal representation, such as TB.
3. Binary representation, such as TiB.
4. Partitioned capacity.
5. Filesystem total capacity.
6. Filesystem available capacity.
7. System-owned files and allocations.
8. User data and free user-available capacity.

Where the device reports inaccessible or remapped sectors, report the device's
reported capacity and the operating system's addressable capacity separately
when that information is available.

## Storage hardware roadmap

Potential interfaces and device classes:

- SATA HDD and SSD through a supported host controller.
- NVMe over PCIe.
- USB mass-storage devices, including USB 2.0 and later.
- External HDDs and SSDs.
- M.2 devices using supported SATA or NVMe interfaces.

M.2 is a form factor and connector family, not a storage protocol. The device
may use SATA or PCIe/NVMe.

## Partitioning

- GPT is the preferred modern partition table.
- MBR may be supported for legacy interoperability where practical.
- The installer must explain partition changes before applying them.
- Never silently repartition a disk.

## Filesystem roadmap

Potential read/write support:

- FAT variants, including FAT32.
- exFAT.
- NTFS, subject to implementation and compatibility constraints.
- NOVA filesystem, developed independently.

Filesystem support must be tested for correctness, recovery, permissions,
large-volume behavior, and power-loss handling. Read-only support must be
clearly distinguished from full read/write support.

## NOVA filesystem research

Potential design topics:

- Journaling or another crash-consistency strategy.
- Metadata and data checksums.
- Permissions and ownership.
- Compression.
- Snapshots.
- Encryption.
- Copy-on-write.
- Allocation strategy.
- Defragmentation policy where relevant.
- Recovery and repair tools.
- Large-volume and large-file limits.

These are research topics, not existing features.

## Storage allocation policy

Any reserved space must have a documented purpose and a visible size. Users
should be able to inspect:

- Operating-system files.
- Installed applications.
- Updates and rollback data.
- Recovery data.
- Logs.
- Temporary files.
- Caches.
- User files.

Avoid duplicate update packages and uncontrolled cache growth. Make optional
indexing, snapshots, and other storage-intensive features configurable.

## Testing

Test:

- Large drives beyond 2 TB.
- GPT partitioning.
- MBR compatibility where implemented.
- Interrupted writes.
- Unexpected removal of external devices.
- Read-only media.
- Filesystem corruption and repair.
- Decimal and binary unit conversions.
- Capacity values beyond 32-bit integer ranges.

Use 64-bit or wider byte counters and checked arithmetic.
