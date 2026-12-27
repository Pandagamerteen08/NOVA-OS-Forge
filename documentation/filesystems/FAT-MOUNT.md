# Read-Only FAT Mount and File Handles

**Status:** Implemented in `nova-filesystem`, host-tested and locally
QEMU-verified on the block-test entry on 2026-12-15. The mount is a bounded
read-only layer. It is not a VFS, has no write path and has no application
syscall interface; runtime FAT32 and NovaFS writes live in the trusted
storage service.

## 1. Purpose

`ReadOnlyFatMount<D: BlockDevice>` binds one parser-generated
`PartitionView<D>` to the validated `FatVolume` that the view itself passed to
`nova_storage::fat::validate`. A caller cannot pass a fabricated volume or a
raw block range. The mount owns the view and a fixed table of open-file handles
and serves all operations through the existing path, chain and file readers.

```text
BlockDevice -> PartitionView -> ReadOnlyFatMount
                               |-- FatVolume (validated by new)
                               |-- FileHandle table (8 slots, generations)
                               +-- open_path/open_path_utf16/read/close
                                   file_offset/file_size/open_file_count
```

## 2. Ownership and API

| Item | Definition |
| --- | --- |
| Constructor | `ReadOnlyFatMount::new(view)` validates the volume again and creates a mount with zero handles |
| Open | `open_path(&str)` and `open_path_utf16(&[u16])` resolve the path, reject the root and directories, validate the complete chain through `FatTable::open_file` before a slot changes, then return a `FileHandle` |
| Read | `read(handle, out)` reopens and revalidates the entry, skips the stored offset with `FileReader::skip`, and reads at most the bytes remaining in the current logical sector |
| Close | `close(handle)` invalidates the slot; the generation increments when the slot is reused |
| Query | `file_offset(handle)` and `file_size(handle)` require a live handle |
| Path and directory queries | `resolve_path`, `enumerate_directory_path` and `enumerate_directory_path_from` validate and list directory paths read-only |
| Bound reads | `read_at` and `read_stream_at` read bounded ranges without changing the stored handle offset |
| Count | `open_file_count()` returns the live slot count |
| Capacity | `MAX_OPEN_FILES = 8` |

Handles carry a per-slot generation. A copied handle names the same slot; after
a close or slot reuse the old value returns `MountError::StaleHandle`. Open
failures leave the handle table unchanged. A read call either succeeds and
advances the stored offset by the copied byte count, or fails and leaves the
offset and output unchanged. A call at end of file returns zero without reading
data sectors.

### Error model

`MountError<E>` preserves the underlying layer: `Table(FatTableError)`,
`Path(PathError<E>)`, `File(FileError<E>)`, plus `HandleTableFull`,
`InvalidHandle`, `StaleHandle` and `ArithmeticOverflow`. Path and chain
rejections therefore produce the same stable reasons as the path API.

## 3. Kernel block-test integration

The read-only ATA path in `kernel/src/drivers/ata.rs` builds one fresh
`PartitionView` over each of the `NOVA-FAT12`, `NOVA-FAT16` and `NOVA-FAT32`
partitions and exercises `ReadOnlyFatMount` on every variant:

- `/SMALL.BIN` (13 bytes): one 5-byte read, one 8-byte read, an EOF probe, then
  close; checks size, offset and FNV-1a checksum `0x4c2d0d80`.
- `/Café Menu.txt` (empty long-name file): zero-byte read and zero size.
- Interleaved `/SUBDIR/NESTED/DEEP.BIN` (600 bytes, 4 reads) and
  `/SUBDIR/INNER.TXT` (300 bytes, 2 reads): exercises offset persistence across
  sector boundaries, with checksums `0x4a484b85` and `0xdf9b632d`.
- Rejections: directory, missing entry, bad chain, dot-dot traversal, full
  8-slot handle table and stale handle after close.
- Cleanup: zero live handles at the end; the host harness verifies the
  disposable image SHA-256 is unchanged.

Observed local QEMU block-test lines on 2026-12-15 (FAT16 and FAT32 emit the
same fields with their variant name):

```text
[FAT] FAT12 mount SMALL.BIN: size=13 read=13 reads=2 offset=13 checksum=0x4c2d0d80.
[FAT] FAT12 mount empty: size=0 read=0 checksum=0x811c9dc5.
[FAT] FAT12 mount interleaved: deep-size=600 deep-read=600 deep-reads=4 deep-checksum=0x4a484b85 inner-size=300 inner-read=300 inner-reads=2 inner-checksum=0xdf9b632d.
[FAT] FAT12 mount failures: directory=is-directory, missing=not-found, bad-chain=bad-cluster, dot-dot=invalid-dot-dot, full=handle-table-full, stale=stale-handle.
[FAT] FAT12 mount closed handles: 0.
[FAT] FAT12 read-only mount complete.
[FAT] Read-only FAT mount boundary complete.
```

`core/test_boot.py` recomputes the expected content checksums from its own
fixtures, compares sizes, read counts and failure labels, checks the completion
markers and verifies the image hash. No mount or FAT marker appears on ordinary
boot.

## 4. Tests

- `cargo test -p nova-filesystem`: 121 passed, including mount validation,
  generation-based handle reuse, stale/invalid handle rejection, table-full
  rejection, path rejection, partial reads, offset preservation on failure,
  EOF, empty files, interleaved handles and arithmetic overflow.
- The kernel block-test entry exercises FAT12, FAT16 and FAT32 mounts end to
  end through the real ATA PIO transport in QEMU.

## 5. Limits

- Read-only; there is no write, create, delete, rename, truncate, repair,
  format or FAT-copy comparison.
- No VFS, permissions, ownership, timestamps, caching, descriptor
  inheritance, path namespace or process file table. Path lookup and directory
  enumeration are provided; the unified namespace remains host-tested policy
  only. A handle is only a bounded crate-local value.
- Each read reopens the file and skips the stored offset. This is
  `O(offset)` I/O amplification per call and the mount caches no data.
- One `read` call stops at the end of the current logical sector even when the
  caller buffer is larger; callers loop until EOF.
- At most eight open handles per mount and one mount per validated partition
  view.
- The exhaustive block-test integration is compiled into the temporary
  `block-test` diagnostic image. Ordinary production boot uses the read-only
  FAT mount through the kernel's signed disk-backed `.nexe` loader and, for
  runtime file access, through the trusted storage service; a diskless normal
  QEMU boot reports the real no-device state and emits no legacy FAT test
  markers. The storage probe is isolated in the `storage_probe` diagnostic
  test.
- QEMU emulated ATA only; no physical hardware validation.

[Back to top](#read-only-fat-mount-and-file-handles)
