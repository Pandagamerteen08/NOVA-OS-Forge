# Read-Only Block-Device Abstraction

**Status:** Phase 4 item 1 is implemented, host-tested and QEMU-verified. GPT,
partitions, filesystems and writes do not exist.
**Last reviewed:** 2026-12-13

## Purpose

`nova-storage` defines the policy between a storage transport and its callers.
It validates geometry and every read before a transport touches a device. It
does not contain ATA, PCI or architecture-specific code.

The crate is `no_std` and does not allocate. It has no write interface.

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

## ATA integration

The kernel ATA path is compiled only with the `block-test` feature. The
`nova-storage` dependency is optional and is enabled by that feature.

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
- Never sends a write command.

Ordinary boot has no ATA module, no ATA call and no `[ATA]` or `[STORAGE]`
output.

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

QEMU exercises the same generic reader through the real ATA transport on the
disposable 1 MiB disk. The boot log contains:

```text
[STORAGE] Generic read-only block reader active: 2048 blocks of 512 bytes.
```

The test also verifies the ATA model, capacity, first/middle/last checksums,
out-of-range rejection, empty-request rejection and an unchanged disk SHA-256.

## Why read-only

The existing ATA path is PIO and has no write command. Writes need
power-loss, partial-write, cache and corruption tests before they can be
exposed. The interface therefore has no write method. A future write API must
be reviewed separately.

## Limitations

- 512-byte to 4096-byte logical blocks only.
- One ATA primary master in QEMU; no SATA/AHCI, NVMe or USB backend yet.
- One sector per ATA command in the current transport.
- No IOMMU, cache maintenance or DMA storage path.
- No GPT, MBR, partition, FAT or filesystem parser.
- No write support, recovery or hotplug.
- No physical-hardware validation.

## Next step

GPT parsing will consume `BlockReader` and `Geometry`. It must validate the
protective MBR, header checksum, entry-array bounds and CRC, and reject a
disposable disk image that does not match the expected layout. GPT must not be
started until this read-only foundation is reviewed.
