# Device drivers, interrupts, DMA and block reads

This document records D3.4, D3.5 and D3.6 plus later driver milestones. The
D3.4-D3.6 entries are bounded QEMU demonstrations, not a general driver model
or IOMMU implementation. Current QEMU-verified runtime drivers: ATA PIO
read/write/flush behind the trusted storage service, PS/2 keyboard and mouse,
xHCI USB HID keyboard/mouse with disconnect/re-attach, Intel HDA playback and
VirtIO-net (IPv4 DHCP/ARP/ICMP/DNS/UDP/TCP); the e1000e runtime fallback is
wired in `kernel/src/hardware.rs` but is not acceptance-covered (the `network`
scenario uses VirtIO-net). The firmware framebuffer feeds the ring-3
display/compositor service. **Not implemented (D-144 pre-desktop order):**
VirtIO block, AHCI SATA, NVMe and USB mass storage; all are reported as
unsupported.

## Status

| Milestone | Status | Evidence |
| --- | --- | --- |
| D3.4 driver matching and MSI | Implemented, host-tested, QEMU-verified | QEMU `edu`: ID, liveness, MSI vector `0x60`, one acknowledged interrupt |
| D3.5 constrained DMA | Implemented, host-tested, QEMU-verified | QEMU `edu`: 4096-byte RAM-to-device-to-RAM round trip, bus master enabled and restored |
| D3.6 read-only ATA PIO | Implemented, host-tested, QEMU-verified | i440fx disposable 40 MiB disk: IDENTIFY, three checked reads, GPT and partition validation, FAT12/FAT16/FAT32 metadata, tables, paths and read-only mounts, rejected bounds and length, unchanged image hash |
| PS/2 keyboard (IRQ1) | Implemented, host-tested, QEMU-verified | i8042 initialization, vector `0x61`/I/O APIC GSI1 route, QEMU monitor key injection, 8 decoded events; see [PS2-KEYBOARD.md](../input/PS2-KEYBOARD.md) |

All were exercised in QEMU only. No physical device was used. The normal and
block entries passed locally on 2026-12-15; the full suite status is recorded in
[KERNEL-V1-READINESS.md](../reports/KERNEL-V1-READINESS.md).

## D3.4: driver matching and interrupt handoff

`nova-drivers::framework` is a fixed-capacity registry of `DriverDescriptor`
values. A descriptor matches on vendor ID, device ID, class code, or a
combination. Registration rejects an empty name, an empty match and duplicate
names. The registry does not allocate and does not probe a device by itself.

The kernel registers one descriptor for QEMU `edu` (`1234:11e8`). It finds the
device in the stored PCI inventory, then finds the claimed BAR0 resource. A
device that is absent is reported and the driver test is skipped. A device that
fails remains detected but not functional; the kernel continues boot.

The interrupt path reuses `nova-irq`, the existing IDT gates and the local APIC
EOI. Vector `0x60` has a dedicated assembly stub and an IDT gate that exist only
for the bounded test. The MSI capability parser walks the PCI capability list
with a bound, checks the status capability bit, rejects loops, unaligned
offsets and capabilities that would leave configuration space, and saves the
original address, data and control fields. The test programs the bootstrap
local APIC destination `0xfee00000`, enables one vector, verifies the enable bit,
triggers the device, acknowledges the device status in the handler, restores the
saved capability fields and leaves the enable bit clear, then clears the gate.
If masking fails, it retains the handler and mapping instead of unmapping memory
that the device may still access.

QEMU evidence:

```text
[DRIVER] Device matched by driver: edu
[DRIVER] Driver framework ready.
[DRIVER] Claimed BAR0 base: 0x81000000, size: 1048576
[DRIVER] edu ID: 0x10000ed
[DRIVER] Liveness value: 0x5a5aa5a5
[DRIVER] MSI vector: 0x60
[DRIVER] Interrupts observed: 1, IRQ status: 0x1
[DRIVER] edu probe passed.
[DRIVER] BAR unmapped, MSI masked, vector released.
[DRIVER] Cleanup complete.
```

The BAR is mapped read/write uncacheable only while the test owns it. Both guard
pages must be unmapped, and the mapping is checked for PAT, write permission,
no-execute and 4 KiB size before the first device access. The mapping is a
temporary driver copy; the D3.3 discovery table stays in its unmapped state.

Limits: one descriptor and one device. No driver unload, no shared interrupt,
no MSI-X, no INTx fallback, no device reset, no power management and no general
driver claim.

## D3.5: constrained DMA

`nova-drivers::dma` validates a device-visible physical range against:

- The device's inclusive maximum address.
- The largest transfer size.
- The required start and length alignment.
- A checked end address.

The validation rejects a zero length, a null address, an over-limit transfer,
misalignment, a range outside the device address space and end-address overflow.
It is host-tested. The kernel allocates one page, validates it below the
`edu` 32-bit limit, writes a deterministic pattern through the HHDM, enables
PCI bus mastering only for the test, and performs two 4096-byte transfers
through the device-local buffer. It clears the CPU buffer between transfers so
the second transfer must refill it from the device.

A host-tested `DmaLease` tracks `Prepared`, `InFlight` and `Complete`. The lease
is not `Copy`, so `release` consumes it. The buffer can be released only from
`Complete`; a timeout leaves it in flight. Bus
mastering starts in a known masked state: if QEMU left it enabled, the test
first disables it, verifies the clear, then enables it and verifies the set. The
original command value is restored and read back. A restore failure halts.

The device command register is polled with a bounded TSC timeout. A timeout
halts without releasing the frame: the device may still write to it. The frame
is released only after both transfers complete and bus mastering is off.

QEMU evidence:

```text
[DMA] Buffer physical: 0x178000
[DMA] To-device completion: passed.
[DMA] From-device completion: passed.
[DMA] Round-trip verified: 4096 bytes.
[DMA] Bus master restored: original state retained.
[DRIVER] DMA frame released.
```

The kernel has no IOMMU setup. QEMU was not configured with an emulated IOMMU,
and no isolation claim is made. DMA addresses are physical addresses; a device
can access any physical memory that it is programmed with. The policy limits
what the driver hands to this one device, not what the device can reach. A
general driver must not be built on this path until an IOMMU or an equivalent
enforced isolation mechanism exists.

Limits: one 4096-byte buffer, one device, polling completion, no timeout
recovery, no cache-maintenance interface, no IOMMU, no physical hardware, no
writes to storage.

## D3.6: read-only ATA PIO

The block path uses the legacy primary ATA channel on an i440fx machine:

- Command block `0x1f0`, control block `0x3f6`.
- Primary master only.
- IDENTIFY DEVICE (0xEC) and READ SECTOR (0x20).
- 512-byte sectors, LBA28, one sector per request.
- PIO polling, no DMA and no interrupt.

`nova-drivers::ata` parses IDENTIFY, validates the ATA signature, reports 28-bit
or 48-bit capacity, extracts the model string and validates every read against
capacity, a 128-sector limit, zero length and overflow. Only LBA28 reads are
issued. A drive with more than `0x0fff_ffff` sectors reports its larger
capacity, but the test fails safely when it selects a sector outside LBA28.

The transport implements `nova_storage::BlockDevice`. A `BlockReader` validates
the geometry, request bounds, buffer size and alignment before the ATA read is
issued. The ATA layer repeats its own LBA and count checks, so a direct call
cannot bypass the hardware limits. The interface is portable and has no ATA
types; see [BLOCK-DEVICE.md](../storage/BLOCK-DEVICE.md).

The ATA PIO transport (read/write/flush and read-only helpers) is present in
the production kernel; only the trusted ring-3 storage service receives the
writable block capability, and the kernel's disk-backed `.nexe` loader uses the
read-only path. The production supervisor queries the service's real volume
state and reports no device without failing startup. Legacy ATA report strings are compiled only for the
`block-test` feature. The exhaustive block-test diagnostic builds a temporary
single-entry image outside the repository and attaches a disposable disk;
only that diagnostic probes the primary channel for ATA/GPT/FAT checks.

The test reads the first, middle and last sector through the generic reader.
The image is a disposable 40 MiB GPT disk with a pure protective MBR, primary
and backup headers, primary and backup entry arrays, and five named partitions:
`NOVA-BOOT`, `NOVA-DATA`, `NOVA-FAT12`, `NOVA-FAT16` and `NOVA-FAT32`. The host
test writes the image deterministically, computes the expected FNV-1a checksum
for the selected sectors, boots the temporary block-test diagnostic image on an
i440fx machine, compares the serial checksums and verifies that the complete
image SHA-256 is unchanged. The three FAT volumes also contain deterministic
table data for the read-only entry and chain checks. The image is deleted after
the test. The `block-test` entry issues no ATA write command and its disk hash
stays unchanged; runtime ATA PIO writes are verified separately by
`storage_write`. Ordinary production boot attaches
no disk and is checked for the absence of legacy `[ATA]`, `[STORAGE]`,
`[GPT]`, `[PARTITION]` and `[FAT]` test output, and for the real no-device
storage state reported by the supervisor. The isolated `storage_probe`
diagnostic attaches a separate disposable eight-partition FAT disk fixture
(five mounted read-only volumes, two unrecognized partitions and one slot-limit
FAT12 partition).

QEMU evidence:

```text
[ATA] Primary master model: QEMU HARDDISK
[ATA] Capacity: 81920 sectors (41943040 bytes).
[STORAGE] Generic read-only block reader active: 81920 blocks of 512 bytes.
[ATA] Sector first LBA 0 checksum: 0x32775d62
[ATA] Sector middle LBA 40960 checksum: 0x4d7705c5
[ATA] Sector last LBA 81919 checksum: 0x2965b6
[ATA] Out-of-range read rejected.
[ATA] Invalid request rejected.
[GPT] Protective MBR valid.
[GPT] Primary header valid.
[GPT] Backup header valid.
[GPT] Copy status: both valid.
[GPT] Partition count: 5
[GPT] Partition 0 name: NOVA-BOOT
[GPT] Partition 1 name: NOVA-DATA
[GPT] Partition 2 name: NOVA-FAT12
[GPT] Partition 3 name: NOVA-FAT16
[GPT] Partition 4 name: NOVA-FAT32
[GPT] GPT validation complete; no write command issued.
[PARTITION] Generic range accepted: 510 blocks from LBA 2.
[PARTITION] Generic range covers GPT metadata; it is not a partition.
[PARTITION] Bounded partition view active.
[PARTITION] Partition name: NOVA-DATA
[PARTITION] Partition range: 513 through 1023, 511 blocks.
[PARTITION] View geometry: 511 blocks of 512 bytes.
[PARTITION] Relative LBA 0 checksum: 0x12541dc5
[PARTITION] Relative LBA 0 read verified.
[PARTITION] Middle block checksum: 0x335051c5
[PARTITION] Middle block read verified.
[PARTITION] Final block checksum: 0xa82c49c5
[PARTITION] Final block read verified.
[PARTITION] Partition content checksum: 0xaed5e9c5
[PARTITION] Out-of-range read rejected.
[PARTITION] Cross-boundary read rejected.
[PARTITION] Read-only partition validation complete.
[FAT] Partition NOVA-FAT12 validated as FAT12.
[FAT] FAT12 geometry: total sectors=64, bytes per sector=512, sectors per cluster=1, clusters=47.
[FAT] FAT12 layout: reserved=1, FATs=2, FAT sectors=1, root entries=224, root sectors=14, first data sector=17, data sectors=47, FAT entry capacity=341.
[FAT] FAT12 extensions: root cluster=none, active FAT=none, FSInfo=absent, backup boot sector=absent.
[FAT] Partition NOVA-FAT16 validated as FAT16.
[FAT] FAT16 geometry: total sectors=4163, bytes per sector=512, sectors per cluster=1, clusters=4096.
[FAT] FAT16 layout: reserved=1, FATs=2, FAT sectors=17, root entries=512, root sectors=32, first data sector=67, data sectors=4096, FAT entry capacity=4352.
[FAT] FAT16 extensions: root cluster=none, active FAT=none, FSInfo=absent, backup boot sector=absent.
[FAT] Partition NOVA-FAT32 validated as FAT32.
[FAT] FAT32 geometry: total sectors=66581, bytes per sector=512, sectors per cluster=1, clusters=65525.
[FAT] FAT32 layout: reserved=32, FATs=2, FAT sectors=512, root entries=0, root sectors=0, first data sector=1056, data sectors=65525, FAT entry capacity=65536.
[FAT] FAT32 extensions: root cluster=2, active FAT=1, FSInfo=valid free=65500 next=2, backup boot sector=valid at 6.
[FAT] Read-only FAT validation complete.
[FAT] FAT12 table: selected=0, first sector=1.
[FAT] FAT12 entry 2: next=3.
[FAT] FAT12 chain 2: length=3 last=4.
[FAT] FAT12 chain 8: failed traversal-limit.
[FAT] FAT16 table: selected=0, first sector=1.
[FAT] FAT16 chain 4097: length=1 last=4097.
[FAT] FAT32 table: selected=1, first sector=544.
[FAT] FAT32 entry 13: next=2.
[FAT] FAT32 chain 65526: length=1 last=65526.
[FAT] Read-only FAT table and chain validation complete.
[ATA] Read-only test complete; no write command issued.
```

The host also requires the disposable image hash to be unchanged. QEMU device
errors and command timeouts are not injected or tested; the parser and request
validation paths are host-tested, but a real device error was not demonstrated.

Phase 4 item 2 adds the read-only GPT validator in `nova_storage::gpt`. Both
headers and both entry arrays are validated independently; matching copies must
agree, and a primary-only or backup-only result is reported explicitly. The
validator rejects hybrid MBRs, bad CRCs, invalid ranges, overlaps and duplicate
GUIDs. It never repairs or writes a copy. Full design and limits are in
[GPT.md](../storage/GPT.md).

Phase 4 item 4 hardens the trust boundary. The parser enumerates into one
bounded caller-owned list and leaves it empty on every error, so a partial scan
is never reported as a valid table. A validated entry has private fields and
only the parser builds it, so a caller cannot fabricate partition metadata.
Both transport failures are kept when neither copy can be read, and an
entry-array block that changes during the scan publishes nothing. A separate
generic `BlockRange` covers arbitrary block areas, including LBA 2, and makes
no GPT claim; the block test reads LBA 2 through it to keep that difference
visible in the serial log. No write path exists on either type.

Phase 4 item 3 adds the bounded read-only partition view in
`nova_storage::partition`. The kernel selects `NOVA-DATA`, moves the ATA
transport out of the GPT reader and reads partition-relative blocks 0, 255 and
510 plus the whole 511-block payload. The harness recomputes the four
checksums from the image, so a wrong relative-to-absolute mapping fails the boot
test. The view reports 511 blocks, not 81920, and it rejects a read at the
partition block count and a request that crosses the end. It has no write
method. Full design and limits are in
[PARTITION-VIEW.md](../storage/PARTITION-VIEW.md).

Phase 5 adds read-only FAT12, FAT16 and FAT32 metadata validation over three
more bounded partition views. The kernel validates each volume through
`nova_storage::fat`, and the harness independently checks every reported
geometry field. The same views then feed `nova_filesystem::fat`: the kernel
reports the selected FAT copy, representative decoded entries, bounded chain
results, short root and subdirectory entries and long names. It then opens
five root files per variant through `FatTable::open_file`, streams their
contents, prints size, chain length, bytes read, checksum and head bytes and
rejects one deliberately malformed chain. It then resolves six absolute paths
per variant through the read-only path resolver and opens successful files
through `open_file_path`, printing short names, sizes, chain lengths, read
counts, checksums and head bytes, and prints stable reasons for seven failed
paths: missing entry, traversal through a regular file, malformed directory
chain, opening a directory or root, malformed file chain and dot-dot
rejection. The harness checks each result against independent expected values.
The FAT32 fixture disables mirroring and selects active FAT 1, while copy 0
differs, so the serial line proves deterministic selection. Full designs and
limits are in [FAT-VALIDATION.md](../storage/FAT-VALIDATION.md),
[FAT-TABLE-AND-CHAINS.md](../filesystems/FAT-TABLE-AND-CHAINS.md),
[FAT-DIRECTORIES.md](../filesystems/FAT-DIRECTORIES.md),
[FAT-FILE-READING.md](../filesystems/FAT-FILE-READING.md) and
[FAT-PATH-RESOLUTION.md](../filesystems/FAT-PATH-RESOLUTION.md).

A separate mount pass creates a fresh `PartitionView` per FAT variant, builds
`ReadOnlyFatMount`, performs partial, empty and interleaved reads, rejects
directory/missing/bad-chain/dot-dot opens, fills the eight-slot handle table,
rejects overflow and stale handles and checks zero handles at the end. The host
harness validates checksums, sizes, read counts and failure labels
independently; see [FAT-MOUNT.md](../filesystems/FAT-MOUNT.md).

Limits: one controller, one master, LBA28, one sector per command, polling,
no hotplug, no error recovery, one bounded partition view at a time per
transport, no VFS or application file interface (the read-only mount boundary
runs in `block-test` and in the kernel's disk-backed `.nexe` loader), no
general file descriptor table, no FAT copy comparison or repair, and no
physical hardware. This `block` diagnostic entry is read-only; runtime ATA PIO
write and flush exist behind the trusted storage service and are QEMU-verified
by `storage_write` and runtime acceptance. GPT revision 1.0 only.

## PS/2 keyboard driver (IRQ1)

`nova-input` provides a host-tested scan-code set 1 decoder, modifier state and
bounded key queue. `kernel/src/drivers/keyboard.rs` initializes the emulated
i8042 controller, enables scanning, claims vector `0x61` through
`interrupts::claim_keyboard_vector`, and routes ISA IRQ1 (GSI from the MADT
override or 1) through the I/O APIC. The handler drains at most 16 bytes per
interrupt and pushes decoded events into a `KeyQueue<64>`. On the normal entry
(including the driver and DMA runs) the route is retained after the boot
self-test as the persistent single-owner keyboard service and delivers ordered
events to the neutral session (through `SYS_INPUT_POLL`) and on-request
Terminal (through `SYS_KEY_READ`); the exception, page-fault and block entries
mask, unregister and clear the gate when the bounded test ends. Auxiliary-port
bytes are forwarded to the PS/2 mouse driver, which claims vector `0x62` and
ISA IRQ12 through the I/O APIC, negotiates IntelliMouse wheel reporting when
available and queues bounded pointer events. A missing mouse is logged and
never blocks keyboard-only boot. See [PS2-MOUSE.md](../input/PS2-MOUSE.md).

The normal boot test waits for `sendkey a`, `sendkey b` and `sendkey shift-x`
injected by the host harness and requires eight events (eight scan-code bytes),
zero unsupported bytes, zero queue overflows and released modifiers. Local
QEMU normal boot on 2026-12-15 observed eight IRQs, eight bytes and the expected
A/B/Shift+X sequence. QEMU normal boot on 2026-12-18 also injects mouse
movement, left/right buttons, reverse movement and wheel; the session logs
ordered pointer events and repaints the software cursor. PS/2 input is
emulated only. xHCI USB HID keyboard and mouse with disconnect/re-attach are
implemented and QEMU-tested by the `usb` scenario; the ring-3 display service,
software compositor and window manager route focused input to windows.
Remaining limits: no general dynamic driver model, no PS/2 hotplug, no
keyboard layout translation, no per-process legacy queues and no physical
hardware test. On the normal entry the neutral session uses `SYS_INPUT_POLL`
and the Terminal uses blocking `SYS_KEY_READ`. See
[PS2-KEYBOARD.md](../input/PS2-KEYBOARD.md) and
[PS2-MOUSE.md](../input/PS2-MOUSE.md).

## Tests and commands

- `nova-storage`: host tests for geometry, capacity, bounds, alignment,
  transport errors, GPT structures, CRC32, recovery, partition validation and
  FAT12/FAT16/FAT32 volume validation (163 tests in the current tree; run
  `cargo test -p nova-storage -- --list` to confirm).
- `nova-filesystem`: host tests for packed FAT12, FAT16 and FAT32 entry
  decoding, copy selection, marker classes, exact reads, bounded chains, short
  and long-name root and subdirectory enumeration, malformed long-name
  rejection, file-content streaming, absolute path resolution, the read-only
  mount/handle layer, FAT32/NovaFS writers and crash sweeps (191 tests in the
  current tree).
- `nova-input`: keyboard and mouse host tests (run `cargo test -p nova-input`
  for the current exact count) for scan-code decoding, modifiers, bounded key
  queues, pointer packet decoding, buttons, wheel, invalid packets and bounded
  pointer queues.
- `nova-logging`: 23 host tests for levels, filtering, bounded buffers and sink
  contracts; the kernel COM1 sink is verified on boot (see
  [KERNEL-LOGGING.md](../logging/KERNEL-LOGGING.md)).
- `nova-drivers`: 127 host tests across PCI, framework, DMA, ATA, xHCI and HDA
  in the current tree.
- Workspace host suite: run `cargo test --workspace --exclude nova-kernel` for
  the current total; 2,063 tests passed at the 2026-12-26 FS-1 record and the
  current status is in [PROJECT-STATUS.md](../../PROJECT-STATUS.md).
- `sh scripts/unix/nova.sh boot-test --driver-test`
- `sh scripts/unix/nova.sh boot-test --dma-test`
- `sh scripts/unix/nova.sh build`
- `sh scripts/unix/nova.sh boot-test --block-test`
- The eight-test QEMU suite runs `normal`, `storage_probe`, `storage_write`,
  `exception`, `page_fault`, `block`, `driver` and `dma` sequentially; the
  production ISO is used by normal, driver and DMA, and the five diagnostic
  tests build isolated temporary images outside the repository.
- Ordinary production boot checks real no-device storage reporting and no
  legacy ATA/storage test markers; the isolated storage-probe test checks the
  probe summary against its disposable disk.

## What is not claimed

- General driver support from one QEMU device.
- DMA isolation without an IOMMU.
- Bus-master safety for arbitrary devices.
- Storage drivers beyond ATA PIO and one GPT validator: no VirtIO block,
  AHCI, NVMe or USB mass storage (D-144 pre-desktop order).
- A general VFS, general file descriptors or an application-facing filesystem
  interface; the validated read-only FAT mount and bounded handles are a
  filesystem layer verified in the block-test build, not an application ABI.
- FAT copy comparison, repair or recovery.
- Input beyond keyboard and pointer fundamentals: xHCI USB HID and focused
  window input exist, but there is no general device-manager hotplug model
  beyond USB HID re-attach, no keyboard layout translation, no per-process
  legacy input queues and no physical-hardware validation.
- Physical-hardware validation.

[Back to top](#device-drivers-interrupts-dma-and-block-reads)
