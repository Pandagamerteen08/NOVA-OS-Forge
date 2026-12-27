# Read-Only Block-Device Abstraction

**Status:** Phase 4 item 1 is implemented, host-tested and QEMU-verified. The
read-only GPT validator from Phase 4 item 2 consumes this API and is covered in
[GPT.md](GPT.md). The bounded partition view from Phase 4 item 3 also
implements this trait; see [PARTITION-VIEW.md](PARTITION-VIEW.md). Phase 4 item
4 hardened those two layers: a partition entry cannot be forged, enumeration is
transactional and transport errors are preserved. Phase 5 adds read-only FAT12,
FAT16 and FAT32 metadata validation over the partition view; see
[FAT-VALIDATION.md](FAT-VALIDATION.md). A read-only mount boundary with bounded
file handles now sits above the validated FAT layers and is exercised by the
block-test entry; see [FAT-MOUNT.md](../filesystems/FAT-MOUNT.md). No general
VFS, application file interface or write path exists.
**Last reviewed:** 2026-12-15

## Purpose

`nova-storage` defines the policy between a storage transport and its callers.
It validates geometry and every read before a transport touches a device. It
does not contain ATA, PCI or architecture-specific code.

The crate is `no_std` and does not allocate. `BlockDevice` and `BlockReader`
are read-only. A separate `WritableBlockDevice` trait, a bounded GPT writer
(`gpt_write`) and the FAT32/NovaFS writers support the runtime write paths.

## API

The public API is in `crates/storage/src/lib.rs`.

### Geometry

`Geometry::new(block_size, block_count, max_transfer_blocks, buffer_alignment)`
returns a validated `Geometry`.

- `block_size` is 512, 1024, 2048 or 4096 bytes. It must be a power of two.
- `block_count` must be non-zero.
- `max_transfer_blocks` must be non-zero. This is the transport limit for one
  request. The ATA backend uses 128.
- `buffer_alignment` must be a power of two no larger than one block. The ATA
  PIO path uses 1; a DMA transport can require a larger alignment.
- The byte capacity is computed with checked `u64` multiplication. A geometry
  whose capacity overflows is rejected.

`GeometryError` distinguishes a small size, a large size, a non-power-of-two
size, zero blocks, a zero transfer limit, a bad alignment and capacity
overflow.

### Transport contract

A transport implements `BlockDevice`:

```rust
pub trait BlockDevice {
    type Error;

    fn geometry(&self) -> Geometry;

    fn read_block(
        &mut self,
        lba: u64,
        buffer: &mut [u8],
    ) -> Result<(), Self::Error>;
}
```

The transport reads exactly one logical block. It must not write outside the
supplied slice. It returns its own error type, so a device error is not hidden
or converted into a generic success.

### Reader

`BlockReader::new(device)` stores the validated geometry. `read_blocks(lba,
buffer)` applies these checks before calling the transport:

- Empty buffer: `ZeroLength`.
- Length not a whole number of blocks: `BufferNotBlockMultiple`.
- Request above the transfer limit: `TooManyBlocks`.
- Start outside the device: `OutOfRange`.
- End beyond the device: `CrossesCapacity`.
- End-address overflow: `EndOverflow`.
- Buffer address not aligned as required: `MisalignedBuffer`.
- Transport failure: `Device { lba, error }`.

A successful read fills the whole buffer. A failed multi-block read may leave
data from earlier blocks in the buffer. The API makes no atomicity claim.

`into_inner()` returns the wrapped transport unchanged. A caller uses it after
partition-table validation to build a `PartitionView` from one entry in the
validated `PartitionList`; the stored geometry is dropped with the reader, so
the view owns the parent geometry instead.

## ATA integration

The read-only ATA transport is present in the production kernel and is reached
only through the kernel-granted block capability held by the trusted ring-3
storage service; the `block-test` feature adds the exhaustive diagnostic
entry and its legacy report markers. The `nova-storage` dependency for the
diagnostic build is enabled by that feature.

`kernel/src/drivers/ata.rs` keeps the x86-64 port I/O transport. It implements
`BlockDevice` for the probed disk. The generic reader performs bounds, size,
alignment and transfer-limit checks before the ATA code issues a read. The ATA
transport still validates the LBA and count, so a direct call cannot bypass the
hardware rules.

The block-test entry:

- Probes the i440fx primary master.
- Parses IDENTIFY and reports the model and capacity.
- Creates a generic `BlockReader`.
- Reads the first, middle and last sector through that reader.
- Rejects a read at the capacity and an empty read.
- Validates the disposable GPT through `nova_storage::gpt`, which fills one
  bounded `PartitionList` and publishes nothing on failure.
- Reads LBA 2 through a generic `BlockRange`, to show at run time that a
  generic range is not a partition view and can cover GPT metadata.
- Builds a bounded view over `NOVA-DATA` from the parser-produced entry and
  reads partition-relative blocks through a second `BlockReader`.
- Builds three further views from parser-produced entries and validates the
  FAT12, FAT16 and FAT32 boot sectors and declared FAT32 metadata through
  `nova_storage::fat`.
- Reuses each view to read representative FAT table entries and validate
  bounded chains through `nova_filesystem::fat`.
- Runs a separate mount pass with a fresh partition view per FAT variant:
  constructs `ReadOnlyFatMount`, reads a file in parts, reads an empty
  long-name file, interleaves two nested-file handles, checks rejection of a
  directory/missing path/bad chain/dot-dot, fills and empties the eight-slot
  table and rejects a stale handle.
- Never sends a write command.

Ordinary boot attaches no disk in the normal QEMU test, and the trusted storage
service reports its real no-device state and continues. Ordinary boot emits no
legacy `[ATA]`, `[STORAGE]`, `[GPT]`, `[PARTITION]` or `[FAT]` test markers;
the build and harness reject those prefixes outside the block diagnostic image.
The isolated `storage_probe` diagnostic test attaches a disposable eight-partition
FAT disk (five mounted volumes, two unrecognized partitions and one slot-limit
partition) and exercises the storage-service IPC path instead.

## What is tested

Host tests use a deterministic in-memory device. This is not hardware
verification. They cover:

- Valid geometry and 512, 1024, 2048 and 4096-byte blocks.
- Zero capacity and invalid geometry.
- Zero-length reads.
- First, middle and last block.
- Multi-block reads and exact buffer contents.
- Reads crossing capacity and reads beyond capacity.
- Short buffers and buffers that are not whole blocks.
- Transfer-limit rejection.
- Misaligned buffers.
- Capacity overflow and transport errors.
- Returning the wrapped transport through `into_inner`.

`cargo test -p nova-storage` ran 159 tests in total at the FS-1 record (163 in
the current tree): 13 for this layer, 43 for GPT, 21 for the partition view, 12
for the generic bounded range and 67 for FAT validation, plus three
`compile_fail` doctests that prove a caller cannot build a `PartitionEntry`,
reach a range-based `PartitionView` or fabricate a `FatVolume`. At that record
`cargo test -p nova-filesystem` ran 121 tests (191 in the current tree) covering packed
FAT12, FAT16 and FAT32 entry decoding, copy selection, exact reads, marker
classes, bounded chains, directories, long names, file reading, path resolution
and the read-only mount/handle layer.

QEMU exercises the same generic reader through the real ATA transport on the
disposable 40 MiB disk. The boot log contains:

```text
[STORAGE] Generic read-only block reader active: 81920 blocks of 512 bytes.
```

The test also verifies the ATA model, capacity, first/middle/last checksums,
out-of-range rejection, empty-request rejection and an unchanged disk SHA-256.
The GPT portion validates both headers, both entry arrays, five partition names
and the protective MBR. See [GPT.md](GPT.md) for its fixtures and limits. The
partition portion reads `NOVA-DATA` at partition-relative LBAs and checks the
payload against the generated image; see [PARTITION-VIEW.md](PARTITION-VIEW.md).
The FAT portion validates the FAT12, FAT16 and FAT32 volumes and checks every
reported geometry field; see [FAT-VALIDATION.md](FAT-VALIDATION.md). It then
selects a FAT copy, decodes representative entries and validates bounded
chains, including malformed cases, through `nova_filesystem::fat`; see
[FAT-TABLE-AND-CHAINS.md](../filesystems/FAT-TABLE-AND-CHAINS.md).

## Read-only boundary and runtime write path

The generic reader remains read-only by design. The original 2026-12-15 ATA
PIO transport had no write command; ATA PIO read, write and flush are now
implemented behind the separate `WritableBlockDevice` path used by the trusted
storage service (QEMU-verified by `storage_write` and runtime acceptance) and
by the installer for its selected target disk. The `block-test` diagnostic
entry stays read-only.

## Limitations

- 512-byte to 4096-byte logical blocks only.
- ATA PIO primary master (and read-only installer source slave) in QEMU; no
  SATA/AHCI, NVMe, USB mass storage or VirtIO block backend yet.
- One sector per ATA command in the current transport.
- No IOMMU, cache maintenance or DMA storage path.
- GPT revision 1.0 only, through the separate read-only validator in
  [GPT.md](GPT.md); the installer has a separate bounded GPT creation path.
  No MBR-only or hybrid-MBR fallback.
- One partition view at a time per transport; see
  [PARTITION-VIEW.md](PARTITION-VIEW.md).
- Read-only FAT metadata, table/chain validation, directory/path/file layers
  and a read-only mount with bounded handles. Runtime bounded FAT32 and NovaFS
  read/write exist behind the storage service; FAT12/FAT16 remain read-only.
  No general VFS or application file interface; no FAT copy repair.
- No GPT repair, filesystem repair, recovery or hotplug.
- No physical-hardware validation.

## Next step

Read-only directory enumeration, long names, file-content reading, path
resolution and a validated mount with bounded handles now build on this block
layer; see [FAT-DIRECTORIES](../filesystems/FAT-DIRECTORIES.md),
[FAT-PATH-RESOLUTION](../filesystems/FAT-PATH-RESOLUTION.md) and
[FAT-MOUNT](../filesystems/FAT-MOUNT.md). The next storage work is outside the
read-only block layer: a general VFS/application file interface, the D-144
storage drivers, FS-2 (exFAT) and filesystem repair, with ordered write and
crash-consistency validation for each new write path.

[Back to top](#read-only-block-device-abstraction)
