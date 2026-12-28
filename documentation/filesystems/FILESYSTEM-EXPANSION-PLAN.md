# NOVA OS Filesystem and Storage Expansion Plan

**Status:** Read-only architecture assessment, research record and
owner-approved policy plan. No exFAT, NTFS, ext2/ext3/ext4, Btrfs, XFS, UDF,
HFS+, APFS, ZFS, ReFS, F2FS or ISO 9660 runtime support is implemented. FS-2
has a first bounded library stage: [EXFAT-DESIGN.md](EXFAT-DESIGN.md) records
the design and `nova-storage`/`nova-filesystem` contain host-tested exFAT boot
validation and bounded root-directory read/create code. exFAT stays disabled
in the format registry (level `Validated`), is not wired to the storage
service and is not mountable at runtime.
Phase FS-1 implementation is complete: it was committed on `main` as
`f1471a05896a6a9769a3613645355e78ae8d01c6` on 2026-12-26 and GitHub Actions run
`52036619416` passed all six jobs. It adds:
stable volume IDs with fail-closed duplicate rejection, mount records and
modes, mount grants with runtime per-user enforcement, bounded
path/component/depth checks, 4 KiB streaming read/write, static cache budgets,
mounted and unmounted volume enumeration, safe flush/unmount with explicit
dirty-state refusal of forced unmount, the format-registry seam and installer
partition-protocol design are implemented and tested. Writable FAT32 and
NovaFS QEMU probes cover streaming, successful flush, failed flush, global
flush continuation, unmount after writes, failed-flush unmount behavior and
reboot persistence. Kernel-managed process principals, additive syscalls
48-51 and authenticated storage authorization are implemented (section 6.4):
the storage service uses `SYS_IPC_RECEIVE_IDENTITY`, validates the kernel
principal, fails closed on missing or stale identity, enforces explicit
system and per-user grants, role checks and handle ownership, and reaps
handles whose owner process instance is dead. The accounts service binds,
revokes and authorizes caller identity, and the fixed runtime credential
shortcut is removed. FAT12/16 stay read-only, no new format is enabled and
FS-2 is in progress (host-tested bounded library stage only). The owner approved the
storage-freedom principles D-123 and all new policy answers Q-014 to Q-036,
recorded as D-124 to D-146 in
[NOVA-OS-PROJECT-DECISIONS.md](../development/NOVA-OS-PROJECT-DECISIONS.md), on
2026-12-21. No format is advertised above the capability level that tests
prove, and policy approval does not implement runtime behavior.
**Last updated:** 2026-12-28 (FS-2 first stage: exFAT design and bounded host-tested library; exFAT still disabled at runtime)

This plan covers filesystem freedom, format research, the minimal-kernel
boundary, boot and installer choices, write safety, storage hardware, optional
encryption, user experience, validation and phased delivery. The wider review
and the owner question bank are in
[ARCHITECTURE-EXPANSION-ASSESSMENT.md](../development/ARCHITECTURE-EXPANSION-ASSESSMENT.md).

## 1. Owner-approved storage principles

The owner established these requirements on 2026-12-21 (D-123). They constrain
the D-124 F-01 amendment and every storage phase.

1. **Users choose the filesystem for each partition.** NOVA must not force one
   filesystem for a whole drive or for every partition. For example, a user may
   choose FAT32 for an EFI System Partition, NTFS for a shared Windows
   partition, ext4 for a Linux-compatible partition, exFAT for removable media
   and NovaFS for a native NOVA partition.
2. **Every officially supported format must provide genuine read/write.** Read,
   create, modify, append, truncate, rename, delete, directory operations,
   enumeration, metadata, timestamps, Unicode names, large files, large
   directories, flush, safe recovery, corruption detection and clear errors are
   required where the format permits them. Formatting is required before a
   format is advertised as fully supported. Read-only support is only an
   intermediate stage or a safety fallback when a volume cannot safely be
   written; it is never the final claim for an official format.
3. **User choice applies to every partition where technically possible.** This
   includes system, user-data, application, shared-data, removable, internal
   extra-drive and external-drive partitions. UEFI firmware normally requires a
   FAT EFI System Partition; that requirement must not force FAT onto the rest
   of the drive. The firmware-readable boot files must be separated from the
   main operating-system and data filesystems.
4. **No forced or silent reformatting.** NOVA never formats a partition because
   it is unrecognized or cannot be mounted. Before any destructive operation it
   must show the physical device, exact partition, current filesystem, selected
   replacement, affected capacity and a clear data-loss warning, require
   explicit confirmation and offer a final cancel.
5. **Data integrity outranks compatibility claims.** A format is not promoted
   to a higher capability level until its acceptance suite and independent
   host verification pass. NOVA does not sacrifice safety to claim broad
   support, and does not sacrifice user choice to simplify the design.

### 1.1 Storage object model

These terms must stay separate in interfaces, logs and user-facing dialogs:

| Term | Meaning |
| --- | --- |
| Physical device | A drive or block device with a stable identity, serial or controller path where available. |
| Partition table | The table describing partition ranges: GPT now; MBR only if separately validated and approved. |
| Partition | A bounded byte range on one device, with a role and optional type identifier. |
| Filesystem | The on-disk format inside one partition (FAT32, exFAT, NTFS, ext4, NovaFS and so on). |
| Volume | A mounted or mountable filesystem instance with a stable volume ID, independent of its current label or device path. |
| Mount | The association of one volume with a directory location, mount mode and mount grant. |
| Namespace | The visible directory tree that joins volumes: `/system`, `/users/<name>`, `/apps`, `/settings`, `/temp` and `/volumes/<label>`. |
| Format | The explicit, destructive creation of a new filesystem on an eligible partition. |
| Check or repair | An explicit validation or recovery action, never an automatic side effect of mount or detection. |

A partition can be reformatted with a different filesystem only through the
confirmed formatting workflow. A drive can hold partitions with different
filesystems at the same time. Volume labels are display names; access control
and mount identity use a stable volume ID (for example a filesystem UUID or a
NOVA volume identifier), not a label or a boot-order letter.

### 1.2 Capability levels and precise terms

The word "supported" must never stand alone. Report a format with one of these
levels and the evidence behind it:

| Level | Meaning | Minimum evidence |
| --- | --- | --- |
| Detected | Signature or boot-sector marker recognized; no structural trust. | Signature check, type/geometry reply, rejection of empty or wrong-signature media. No file access. |
| Recognized | Identity and basic geometry validated sufficiently to classify the volume. | Checked geometry and signature validation; malformed or conflicting headers rejected; no mount or file handles. |
| Validated | Primary metadata parsed and structurally checked. | Suite of malformed, truncated, out-of-range and inconsistent images; no panics; no writes. |
| Mounted read-only | Path lookup, directory listing, stat and file reads work. | Host unit and image tests, Unicode and long-name tests, real OS-created images where practical, and a QEMU disposable-disk run with no writable block capability. |
| Mounted read/write | Full read/write behavior of the format's supported feature set works. | All read-only tests plus create, modify, append, truncate, rename, delete, directory operations, metadata, large files, large directories, flush, out-of-space, permission and cross-volume tests; read-after-write and independent host checks. |
| Formattable | A new valid filesystem can be created on an explicitly selected target. | Format matrix, independent check-tool validation, confirmation path and failure-recovery tests. Never automatic. |
| Recoverable after interruption | After crash, torn write or power loss, the volume returns to a consistent state or mounts read-only with a clear diagnosis and recovery path. | Fault injection at each metadata commit point, ordered-flush tests, remount evidence, no silent repair or zeroing, and independent check-tool agreement. |
| Production-ready | The format meets every required capability for its approved role and has broad, repeatable evidence. | Complete acceptance suite, fuzzing, QEMU runs, independent verification, power-loss tests, review and no open release blocker. |

Intermediate read-only support may remain as a safety fallback for damaged or
unsupported volumes. It is not the final capability for a format on the
official support list.

## 2. Current implementation and exact limits

### 2.1 Runtime storage path today

- The kernel owns the ATA PIO transport, block geometry, capability checks,
  bounded 4 KiB block read/write scratch buffers and flush. The normal kernel
  has no VFS and no file syscall.
- The trusted ring-3 storage service (`services/storage`) owns GPT parsing,
  mounts, paths, directory listings, file and directory handles, caches and
  writes. Ordinary applications never receive a block handle.
- The kernel grants a bounded `BLOCK_READ|BLOCK_INFO|BLOCK_WRITE` capability to
  the storage service on every boot and to the installer for the selected
  target disk during installation. The secondary ATA disk receives only
  `BLOCK_READ|BLOCK_INFO` (no write) for the installer. The target-disk grant
  covers the whole disk, not one partition, and needs review in FS-7.
- The only filesystem code in the normal kernel build is the read-only GPT/FAT
  reader in `kernel/src/nexe.rs`, using shared `nova-storage` and
  `nova-filesystem` crates. It scans the first FAT32 GPT partition on the
  primary ATA master and reads signed disk-backed `.nexe` containers before
  ring-3 services exist. The `block-test` diagnostic build also validates FAT
  through the same crates. No kernel code reads exFAT, NTFS, ext, NovaFS or
  any other format at boot.
- Storage hardware is legacy-IDE ATA PIO only. AHCI, NVMe, USB mass storage,
  VirtIO block and optical drives are not implemented.
- There is no disk encryption, per-partition key management or encrypted volume
  format. Accounts use Argon2id password hashes and local account recovery
  keys, which are not disk-encryption keys.

### 2.2 Current format capability table

| Format | Current level | Current limits and evidence |
| --- | --- | --- |
| FAT12 | Mounted read-only | Metadata validation, table, directory, file and path readers and `ReadOnlyFatMount`; QEMU block-test and storage-probe evidence. No write or format path. |
| FAT16 | Mounted read-only | Same layers and evidence as FAT12. No write or format path. |
| FAT32 | Mounted read/write, bounded; formattable by installer for the ESP only | Writable writer accepts FAT32 only, ASCII names up to 64 bytes, generated unique 8.3 aliases, ordered data-then-directory writes, FAT and directory flushes; the service caps paths at 128 bytes, components at 64 bytes and 16 components. Host snapshot tests and the `storage_write` QEMU test cover streaming 36,512-byte files in 4 KiB chunks, per-volume and global flush, failed flush, forced-unmount refusal while dirty, unmount after writes, 71-entry paged directory enumeration and reboot persistence. The 2026-12-22 host fault-injection sweep interrupts every write and flush boundary for create, long-name create, mkdir, extend, rewrite, truncate, rename, delete and flush; a fresh mount and the unrelated `/CANARY.TXT` survive. FAT32 is **not journaled**: interruption inside an in-place metadata update can leave stale size/chain linkage, orphaned clusters or both names after rename; no fsck/repair or torn-sector/power-loss media suite exists. Used for the ESP and writable runtime system volume. |
| NovaFS | Mounted read/write, bounded; formattable by installer on system, recovery and data partitions | Bounded 4 KiB model: first 16 MiB, at most 4,096 blocks, 128 KiB files, 16 entries per directory, 8 path components, 63 UTF-8 name bytes, 240-byte paths; the service caps paths at 128 bytes and 16 components. Checksummed copy-on-write nodes, dual superblocks, `fsync` and `verify`. Host tests and the `storage_write` QEMU test cover bounded streaming writes, flush success/failure, dirty forced-unmount refusal, 16-entry paged directory enumeration and reboot persistence. The 2026-12-22 fault sweep interrupts every write and flush call for create, mkdir, extend, rewrite, 10 KB write, truncate, delete, rename and `fsync`; the previous or complete new generation recovers and passes `verify` and `fsck` with the unrelated canary intact. No production namespace service, quotas, encryption, QEMU multi-boundary crash suite or repair tool exists yet. |
| exFAT | Validated (library, `enabled = false`; **not** mounted at runtime) | [EXFAT-DESIGN.md](EXFAT-DESIGN.md): `nova_storage::exfat` validates boot-sector fields, geometry, both boot-region checksums and backup identity; `nova_filesystem::exfat` mounts a bounded image (one FAT, clean flags, 512-4096 B sectors, cluster <=4 KiB, <=65,536 clusters, root directory <=128 slots), looks up/lists/reads ASCII-named root files with FAT-chain or `NoFatChain` clusters, and creates one new file up to 64 KiB in one contiguous cluster run with ordered data, bitmap and directory flushes. Host tests cover valid/malformed metadata, checksums, dirty/media-failure refusal, corrupt chains/entry sets, bounds and flush failure. No storage-service mount, grant, authorization, QEMU, format, overwrite/delete/rename, subdirectory, Unicode-name, large-file, fsck or recovery path exists; exFAT stays disabled in the registry and the storage service still treats its signature as a disabled detection hint only (FS-2 in progress, exit gate not met). |
| NTFS, ext2/3/4, Btrfs, XFS, UDF, HFS+, APFS, ZFS, ReFS, F2FS, ISO 9660 | Not validated, mounted or parsed at runtime; some signatures are reported as untrusted detection hints only | A partition matching the 8-byte NTFS OEM identifier (padded with spaces), ext2/3/4 (superblock magic and feature bits) or XFS (`XFSB`) gets only a `detected_fs_type` hint and a `FORMAT_RECOGNIZED`/`FORMAT_DISABLED` state with refusal `UNSUPPORTED_FORMAT`; it is never mounted, formatted or written. Enabled formats are tried as FAT then NovaFS; if that fails, the partition remains visible as `UNRECOGNIZED` with `fs_type = 0`. |

### 2.2.1 Complete capability matrix (code-verified, 2026-12-28)

exFAT has a bounded host-tested library reader/writer (section 2.2 row and
[EXFAT-DESIGN.md](EXFAT-DESIGN.md)) but is still disabled in the registry and
has no runtime mount path. The foreign-format column below covers the formats
that have no parser or writer at all.

| Capability | FAT12 / FAT16 | FAT32 | NovaFS | NTFS / ext2-4 / XFS | Other formats |
| --- | --- | --- | --- | --- | --- |
| Detection | FAT BPB recognized | FAT32 BPB recognized | `NOVAFS01` magic recognized | Untrusted signature hint only (8-byte exFAT or NTFS OEM identifiers, ext superblock, `XFSB`) | Unrecognized (`fs_type=0`) |
| Validation / mount | Metadata validated; mounted read-only | Metadata validated; mounted read/write, bounded | Validated; mounted read/write, bounded; corrupt metadata is reported damaged and never mounted at runtime (library `MountState::ReadOnlyCorrupt` only) | Never mounted, parsed or modified (`FORMAT_DISABLED`) | Never mounted |
| Read, stat, list, path | Yes (UTF-16 LFN read; exact UTF-16 compare, ASCII-only folding) | Yes | Yes (UTF-8 exact bytes, 63-byte names) | No | No |
| Create, mkdir, write, append, truncate | No | Yes, bounded: ASCII names <=64 bytes, paths <=128 bytes, depth 16, unique 8.3 alias + VFAT LFN entries | Yes, bounded: 4 KiB blocks, <=16 MiB (4096 blocks), file <=128 KiB, directory <=16 entries, 8 path components, 63-byte UTF-8 name, 240-byte path | No | No |
| Delete / rename | No | Yes within one volume; delete/mkdir bounded; directory removal only when empty | Yes, including cross-directory rename; permissions checked | No | No |
| Metadata, permissions, ownership, timestamps | Read-only basic entry fields; no write metadata | `is_directory`, `size`, `first_cluster` only; fixed date constants, no clock timestamps, permissions or ownership | uid/gid/mode (owner/group/other r/w, no UID-0 bypass), inode IDs and library-level caller times/owner-only chmod; service protocol exposes only `is_dir` and `size` with no chmod/utimes | No | No |
| Unicode / long names | Read: UTF-16 LFN (<=255 units) validated; no normalization | Write: ASCII only, LFN <=64 bytes; read: UTF-16 LFN | UTF-8 <=63 bytes, exact byte compare; no Unicode normalization | No | No |
| Large files / volumes | Read paths bounded by geometry | u32 sizes up to free clusters; bounded writer only | Hard caps 128 KiB/file, 16 MiB model | No | No |
| Error recovery / crash consistency | Read-only | Ordered data-then-metadata writes, mirrored FAT flush, dirty flag; not journaled; host fault sweep preserves a canary but torn metadata can leave stale size/chain linkage, orphaned clusters or both rename names; no fsck/repair; no automatic repair | Checksummed COW nodes, dual superblocks, `verify`/`fsck`, `fsync`; previous-or-new generation recovers in host sweep; library read-only-corrupt state only (runtime reports damaged and never mounts); no auto-repair; no QEMU multi-boundary crash suite | n/a | n/a |
| Flush / unmount | Read-only; unmount tombstone via service | Per-volume/global flush; clean/forced unmount with dirty-state refusal; writes persisted across reboot (QEMU) | Same service lifecycle; `fsync` plus service flush/unmount | n/a | n/a |
| Formatting | No format path | `WritableFat32::format`; installer ESP creation only | `NovaFs::format`; installer system/recovery/data partitions only (bounded 16 MiB model) | No; registry `enabled=false` | No |
| Host tests | Yes (FAT validation and read-only layers) | Yes (writer, fault sweep, LFN, metadata, paging) | Yes (operations, permissions, fault sweep, verify/fsck, backup) | Malformed/signature/registry tests only | Recognition/refusal tests |
| QEMU integration | `block-test` read-only; `storage_probe` read-only fixture | `storage_write` (3 boots); installer/update/recovery scenarios | `storage_write` (3 boots); installer/update/recovery scenarios | None | None |
| Physical hardware | NOT RUN | NOT RUN | NOT RUN | NOT RUN | NOT RUN |

Current limits not shown as features: no per-user disk quota is enforced (only
host-tested `TempQuota` policy); no hot-plug or removal path; no encryption; no
label-edit opcode; no journaling or repair for FAT; no general VFS; the storage
service has no runtime format opcode for arbitrary partitions; FAT12/FAT16 and
NovaFS write metadata timestamps are static or caller-supplied.

### 2.3 Current storage-service and protocol limits

| Limit | Current value | Classification |
| --- | --- | --- |
| Volumes | 5 (`MAX_STORAGE_VOLUMES`) | Temporary fixed-table limit; will be exceeded by multi-partition drives and removable media. |
| Volume identity | Deterministic non-zero 16-byte mix of GPT unique GUID (or geometry fallback when the GUID is all zero), partition index, first LBA, block count, filesystem type and filesystem serial; labels and discovery order are excluded. | Host tests cover reboot determinism, duplicate GPT GUIDs, geometry changes, cloned disk images (same ID by design), malformed zero/0xFF/partial GUIDs and registry collision handling. The service keeps the first slot, skips a later duplicate ID, logs `[STORAGE] duplicate volume id rejected slot N` and fails closed. |
| Path length | 128 bytes (`MAX_STORAGE_PATH_BYTES`, shared with service paths) | Temporary; file formats allow much longer paths. Bounded growth needs a new limit and matching tests, without unbounded allocation. |
| Path component and depth | 64 bytes per component, 16 components (`MAX_PATH_COMPONENT_BYTES`, `MAX_PATH_COMPONENTS`) | Validated before dispatch; `.`/`..`, control bytes and backslashes are rejected as `STATUS_PATH_INVALID`; oversized components/depth return `STATUS_NAME_TOO_LONG`. Checked child-path joins and recursive-remove bounds (depth 8, 16 entries per level) reject overflow. |
| Directory entry name in replies | 64 bytes | Temporary; FAT LFN, exFAT, NTFS and ext names are up to 255 code units or bytes. |
| Directory entries per reply | 4, with single-use continuation token (opcode 24 `LIST_DIR_V2`) | Paged directory replies stream up to four entries per request from the backend cursor; token 0 restarts, replay/forgery/foreign-handle/stale-cookie returns `STATUS_STALE_CONTINUATION`, closed handle returns `STATUS_STALE_HANDLE`. Legacy opcode 4 (`LIST_DIR`) keeps its layout and low 32 token bits in `cookie`. `max_entries == 0` is rejected with `STATUS_INVALID_ARGUMENT`. FAT32 pages exceed the old 64-entry cap; NovaFS remains capped at 16 entries per directory. |
| Open files | 12 | Temporary service table; needs bounded per-client quotas and more capacity. |
| Open directories | 8 | Temporary service table; each slot holds the backend cursor and next expected token. |
| Directory cache | 0 bytes; compile-time limit 0 bytes | Removed; directory pages stream directly into the bounded reply record on the stack, so there is no static directory cache or cache peak. Startup logs `[SVC] Storage directory cache limit bytes: 0`. |
| Static table budget | 43,568 bytes of accounted tables; compile-time limit 65,536 bytes | Includes 12 open-file and 8 open-directory slots with full `CallerIdentity` owners, 8,192-byte request buffer, 17 KiB partition table, 128 partition outcomes, 5 mount slots and 5 tombstone records. Startup logs the exact byte count. |
| IPC payload ceiling | 8,192 bytes (`MAX_IPC_PAYLOAD_BYTES`) | Bounded copy-through message ceiling. |
| Read/write IPC chunk | 4 KiB (`MAX_STORAGE_DATA_CHUNK_BYTES`) | Bounded protocol-v2 transfer chunk; large files use repeated chunks, not larger messages. |
| Fixed record sizes | `OpenFileRequest` 152 B, `OpenFileReply` 32 B, `OpenWriteRequest` 164 B, `ReadBigReply` 4,120 B, `VolumeRecordRequest`/`FlushVolumeRequest`/`UnmountRequest` 24 B, `VolumeRecordReply` 128 B, `VolumeEnumerateRequest` 16 B, `VolumeEnumEntry` 96 B, `VolumeEnumerateReply` 504 B, `PartitionEnumerateRequest` 24 B, `PartitionEnumEntry` 112 B, `PartitionEnumerateReply` 7,200 B, `ListDirV2Request` 40 B, `ListDirV2Reply` 384 B, `StorageStatsRequest` 16 B, `StorageStatsReply` 96 B, `MountGrantRequest` 40 B (source tests) | Current protocol records; adding format metadata needs new versioned records, not larger arbitrary payloads. Opcodes 19-26 and all new records are additive at `ABI_RECORD_VERSION = 1`; existing opcode layouts are unchanged. Opcodes 1-26 are unique; opcodes 27 and above are unknown and return `STATUS_NOT_SUPPORTED`. |
| Authenticated caller identity and runtime authorization | Implemented: kernel-managed 72-byte `CallerIdentity` per process slot (`abi_version = 1`), additive syscalls 48 `SYS_IPC_RECEIVE_IDENTITY`, 49 `SYS_IDENTITY_BIND`, 50 `SYS_IDENTITY_INFO`, 51 `SYS_IDENTITY_VERIFY`, and storage opcode 26 `MOUNT_GRANT`. The storage service validates the kernel-provided identity against the sender PID, fails closed with `STATUS_PERMISSION`, and reaps dead-owner handles at dispatch. Runtime authorization enforces explicit system and per-user grants, read-only write refusal, role checks, handle ownership, revocation and administrator-only unmount/force-unmount/grant/partition/statistics/global-flush operations. UID 0 has no bypass and an administrator still needs a data grant. Accounts binds, revokes (including inherited-session children) and authorizes caller identity per operation; every volume-indexed handler authenticates before mode/refusal/missing-slot checks, and legacy `VOLUMES`/`VOLUME_ENUMERATE` fixed-slot counts are a documented Low side channel. | Implemented and covered by host principal/accounts/authorization tests and the `storage_write` identity suite (including a runtime accounts handler fixture). Remaining limits: dead-owner reaping is request-driven, not an asynchronous exit callback; accounts has one active session controller; no per-user quotas, label-edit operation or OS-wide login gate (user-facing apps run unauthenticated until bound); legacy `VOLUMES` keeps a fixed slot count with hidden zeroed entries; physical hardware not tested. Current QEMU results are in the testing and evidence documents. |
| Writable FAT32 mount | Automatic when the block handle is writable | Must not become the policy for foreign volumes; safety policy is D-125 (Q-015). |
| Mount count and metadata memory | Static tables in the service image: 20-page (80 KiB) explicit stack, no heap, 43,568 B of accounted static tables against a 65,536 B compile-time limit, zero-byte directory cache. `STORAGE_STATS` reports the current sampled stack high-water, open-file/open-directory peaks and largest reply record; current measured values are recorded by the QEMU probe evidence. | Fixed tables remain; format caches, journals and Unicode tables still need measured budgets before new formats. The stack value is a sampled lower bound. |
| Service format support | FAT32 and NovaFS read/write (bounded streaming in 4 KiB chunks); FAT12 and FAT16 read-only. All four are gated by the trusted format registry, and only these four descriptors are enabled. Mount records, modes, explicit system and per-user grants, runtime authorization, per-volume/global flush, safe and forced unmount with dirty-state refusal, opcode 22 mounted/tombstone plus non-slot partition entries, opcode 23 full partition-state enumeration, opcode 24 paged directory continuation, opcode 25 resource statistics and opcode 26 mount-grant mutation exist. | No general VFS, mount-point namespace, per-user quotas, label-edit operation or encryption implementation yet. |

### 2.4 Current boot-time filesystem dependencies

1. UEFI firmware reads the FAT32 ESP; Limine loads the kernel from
   `/boot/limine/nova-kernel` (slot A) or `/boot/limine/nova-kernel-b` (slot B).
2. The production ISO has one auto-booting entry. Installed systems have two
   Limine entries on the ESP; the update service switches `default_entry` and
   restores it on rollback.
3. The kernel verifies embedded signed `.nexe` containers from `.rodata`.
4. The kernel's read-only GPT/FAT reader tries disk-backed signed `.nexe`
   files under `/slots/<a|b>` and then the base path on the first FAT32 GPT
   partition. A missing file falls back to the embedded copy; a tampered or
   malformed file is rejected without fallback.
5. The ring-3 storage service starts after the supervisor. It currently mounts
   FAT or NovaFS partitions and has no dependency on foreign formats.

A selectable system filesystem therefore needs a new early read path before
requiring signed ring-3 system components from that filesystem. Section 5
evaluates that architecture.

### 2.5 Current installer and formatting limits

- The installer layout is fixed to five mandatory partitions in guided order:
  ESP (FAT32), System A (NovaFS), System B (NovaFS), Recovery (NovaFS) and
  user Data (NovaFS). Manual layout validation still forces each role's
  `required_filesystem()`: FAT32 for ESP and NovaFS for every other role.
- There is no filesystem selector per partition, no partition creation outside
  the five-role layout, no partition deletion or resizing, no optional apps,
  shared, temp or extra data partitions, and no MBR or hybrid-MBR write path.
- Formatting is implemented for a new FAT32 ESP and bounded NovaFS partitions
  during installation. Formatting creates only those layouts and writes the
  known payload; it is not a general format tool for existing volumes.
- The installer has a real destructive confirmation (`ERASE DISK` typed phrase)
  and a pre-write cancel path. Post-write cancellation is limited to stage
  boundaries and failures report committed writes honestly.
- The installer receives a writable block capability for the selected target
  disk. It does not receive a partition-scoped capability.
- No resizing, filesystem conversion, volume label editing, check/repair UI,
  encryption setup or foreign filesystem formatting exists.

### 2.6 Current resource measurements and limits

- Last recorded normal kernel image measurement (D-088, from an earlier
  four-image staging path, not re-measured in this documentation change):
  1,060 pages = 4,341,760 bytes (4.14 MiB), including 320,832 bytes of embedded
  user-space ELF files inside `.rodata`. The current staged ELF is present in
  `build/testing/iso-root/boot/limine/nova-kernel`; remeasure text, rodata,
  data/BSS and embedded payload before and after any kernel-size change.
- **Current staged-kernel measurement (2026-12-21, documentation audit):**
  `build/testing/iso-root/boot/limine/nova-kernel` is 14,429,104 bytes on disk
  including debug sections. `llvm-size -A` reports loaded sections: `.text`
  1,531,638 B, `.rodata` 4,665,595 B, `.data` 12,552 B, `.bss` 5,857,280 B,
  and Limine request sections 360 B, totaling 12,067,425 B (11.51 MiB). Debug
  sections account for the larger file size. This is an ELF section measurement
  of the staged Dec 20 image, not a QEMU page-allocation count; remeasure the
  runtime-mapped footprint before kernel-size work. The earlier 1,060-page
  (4.14 MiB) figure above remains historical and is not the current image.
- **Current staging payload measurement:** the current `nexe-staging` directory
  holds 678,536 bytes of compiled payload ELFs (`payloads/`) and 980,058 bytes
  of built disk `.nexe`/`.npkg` files under `built/system/`. The embedded
  portion inside kernel `.rodata` was not separated from other rodata in this
  pass; do that before claiming an exact embedded-byte figure.
- **Current protocol baseline:** `MAX_IPC_PAYLOAD_BYTES` is 8,192 bytes;
  protocol-v2 read/write chunks are 4,096 bytes; `MAX_BLOCK_READ_BYTES` and
  `MAX_BLOCK_WRITE_BYTES` are 4,096 bytes. Storage service request/reply
  buffers are static 8,192-byte aligned buffers, not heap allocations.
- **Storage service measurement (2026-12-22, debug build):**
  The explicit stack is 20 pages (81,920 B): a NovaFS streaming write overflowed
  the earlier 8-page stack, so the service moved to 16 pages, and a sampled
  stack high-water near 51.6 KiB of the 65.5 KiB stack led to raising it to 20
  pages. The compile-time static table budget is 43,568 B against a 65,536 B
  limit, including full `CallerIdentity` owners in open-file and open-directory
  slots; the directory cache is 0 B against a 0 B limit after streaming
  replaced the former 64-entry/5,120 B cache. Startup logs both byte values.
  The service is `no_std`, allocation-free and keeps all tables in
  `.bss`/`.data`. The `STORAGE_STATS` reply reports the current sampled stack
  high-water, open-file/open-directory peaks and largest reply record; current
  measured values are recorded by the QEMU probe evidence. The stack value is
  a sampled lower bound (RSP at entry, loop, dispatch, statistics and block
  I/O), not a painted-stack maximum; block requests per operation are not
  separately counted.
- The kernel heap is 1 MiB (256 frames), separate from the image. Steady-state
  and process memory must be measured again after filesystem work; do not
  assume the historical numbers still hold.
- Measurement required before adopting a format library or changing the service
  model: image size, `.rodata` and embedded payload size, static data/BSS, stack
  high-water mark, mount metadata memory, worst-case directory/Unicode cache,
  journal buffers, per-request IPC bytes and block requests per operation.

## 3. Official format recommendation and candidate matrix

### 3.1 Recommended official support list

The recommendation applies D-123: an official format must eventually provide
validated read/write and formatting, with recovery and independent testing.

| Class | Formats | Commitment |
| --- | --- | --- |
| Official long-term targets | FAT12, FAT16, FAT32, exFAT, NTFS, ext2, ext3, ext4, NovaFS | Every one is a committed target for validation, full read/write and formatting, delivered in safety order. FAT12/16 and existing FAT32 writer limits must be completed; they cannot stay read-only forever while called official. |
| Official for its approved media role | UDF | Official target for optical and large rewritable removable media, including read and write where the media type permits it. Delivery waits for an optical or supported removable block driver; before then, read-only UDF images are a compatibility stage, not the final official claim. |
| Conditional candidates | Btrfs, XFS | Not on the official support list yet. They may become official only after a full read/write and format implementation passes the acceptance suite and the owner approves the addition. Read-only recognition/access may be developed as a clearly labelled compatibility feature but must not be marketed as official support. |
| Not recommended as official formats | HFS+, APFS, ZFS, ReFS, F2FS, ISO 9660 | Reasons below. Optional detection or read-only compatibility may be considered later, but must not be called full support. ISO 9660 is read-only by design and cannot meet the read/write rule. |

Why this list: FAT12/16/32, exFAT, NTFS and ext2/3/4 are the formats users
actually meet on internal, external, Windows, Linux and removable media; NovaFS
is the native format and must earn its place rather than be mandatory; UDF is
the standard for optical and packet-written media. Btrfs and XFS are important
on Linux but their read/write stacks are complex and no mature, independently
tested Rust implementation is available today, so promising them now would
violate the integrity rule. The excluded formats are either closed,
undocumented, pool/RAID-oriented, flash/Linux-specific or read-only by design,
and none has a credible independent read/write path for NOVA now.

### 3.2 Candidate comparison matrix

The matrix describes what each format can support in principle and what the
main safety/compatibility concerns are. It is not a claim that NOVA implements
any listed capability. "Current" levels are in section 2.

| Format | Recognition and mount | Read/write and format | Journal / recovery / integrity | Unicode and permissions | Large files and limits | Compatibility, security and maturity | Proposed class |
| --- | --- | --- | --- | --- | --- | --- | --- |
| FAT12 | Simple BPB; easy to recognize and mount. | Read/write and format are defined; writer must handle 12-bit FAT and tiny clusters. | No journal; ordered metadata writes and check tool needed. FAT copies and FSInfo can disagree. | UTF-16 LFN, 8.3 names, case-insensitive; no ownership or POSIX permissions; volume label. | Small volumes by design; 12-bit cluster counts; 32-bit directory limits. | Very old, simple parser attack surface; used on small/legacy removable media. Mature C tools; Rust crates exist. | Official target; complete writer and tests. |
| FAT16 | BPB; simple to recognize and mount. | Read/write and format are defined. | No journal; lost-chain and directory inconsistencies possible after interruption. | LFN/UTF-16, no permissions, DOS attributes and timestamps. | Volume/file limits depend on cluster size; generally up to 2 GiB with 32 KiB clusters. A 4 GiB volume/file ceiling needs 64 KiB clusters, which older DOS/Windows systems do not support. | Windows/Linux/macOS compatible; legacy media and small ESP alternatives. | Official target; complete writer and tests. |
| FAT32 | BPB and cluster-count rules; current NOVA validation. | Read/write and format exist; current NOVA writer is bounded (ASCII 64 bytes, depth 16). | No journal; FSInfo and FAT mirrors need careful ordering; no fsck in NOVA. | LFN up to 255 UTF-16 units; no permissions; DOS attributes and optional timestamps. | Up to 4 GiB file size; 32-bit cluster counts; common for ESP and removable drives. | Broadest firmware/OS compatibility; Microsoft FAT spec. NOVA has bounded writer only. | Official target; complete existing writer, keep ESP role. |
| exFAT | Boot region; current NOVA reports a disabled signature hint only (no parser or mount). | Defined; first new full read/write and format target. | No base journal; bitmap, FAT and directory entries must be ordered and flushed; TexFAT is rare and not a requirement. | UTF-16 names, upcase table, case-insensitive; no permissions; DOS attributes, timestamps, GUID/label. | 64-bit sizes; very large volumes/files; cluster sizes 512 B to 32 MiB. | Windows, macOS, Linux and SD/camera devices; good for removable media. Young Rust crates; C exfatprogs is host validator. | Official first new target. |
| NTFS | Boot sector and MFT; current NOVA reports a disabled signature hint only (no parser or mount). | Full read/write and format are defined; far more complex than exFAT. | `$LogFile` metadata journal, `$UsnJrnl` is not a metadata journal; dirty/hibernated/Fast Startup refusal mandatory. | UTF-16 names, `$UpCase`; Windows ACLs/security descriptors, attributes, ADS, reparse points. | 64-bit sizes and very large volumes; resident/non-resident attributes and runlists. | Native Windows; Linux ntfs3/NTFS-3G; macOS read-only default. Mature read-only Rust, young read/write Rust; high dual-boot hazard. | Official target; staged read-only then guarded RW/format. |
| ext2 | Superblock/group descriptors; current NOVA reports a disabled signature hint only (no parser or mount). | Read/write and format are defined; simpler than ext3/4. | No journal; `e2fsck` after unclean shutdown; metadata checksums optional in later revisions. | Byte names, usually UTF-8; POSIX mode/uid/gid, xattrs, ACLs, symlinks, hard links. | 32-bit block numbers in classic ext2; checked limits depend on block size. | Linux native/legacy; Windows/macOS need third-party tools. Simpler shared ext core. | Official target; shared ext implementation. |
| ext3 | As ext2 plus journal feature; current NOVA reports a disabled signature hint only (no parser or mount). | Read/write and format are defined; JBD journal. | JBD metadata journal; dirty journal recovery must be explicit, never on read-only mount. | Same POSIX model as ext2. | Same general limits as ext2; journal overhead. | Linux compatibility; largely superseded by ext4 but common on older disks. | Official target; same ext core with JBD gate. |
| ext4 | Superblock, extents, feature flags; current NOVA reports a disabled signature hint only (no parser or mount). | Read/write and format are defined; JBD2, extents, HTree, checksums and many features. | JBD2 metadata journal; metadata/data checksums; `needs_recovery` and feature allowlist gates. | POSIX mode/uid/gid, ACLs, xattrs, symlinks, hard links, casefold option, fscrypt/verity features. | Up to 16 TiB files / 1 EiB volumes in common configurations, feature dependent; 64-bit block numbers. | Native Linux; common shared data partition. Mature read-only Rust, young RW Rust; complex feature matrix. | Official target; guarded RW/format after allowlist. |
| NovaFS | Current NOVA format; checksummed superblocks. | Current bounded RW and format; target full native scale. | Copy-on-write metadata, dual superblocks, checksums, `fsync`; QEMU crash tests still needed. | 63-byte UTF-8 names now; target full Unicode policy, POSIX-like ownership/permissions, quotas. | Current 16 MiB volume, 128 KiB file, 16 directory entries, 8 components; target must grow. | Only NOVA reads it; no third-party ecosystem. Native design can support snapshots, encryption hooks and quotas. | Official native target; must not be mandatory. |
| Btrfs | Superblock/B-tree/chunk tree; current NOVA does not detect it. | Defined; single-device read realistic, full write/format very complex. | Copy-on-write B-trees, checksums, dual superblocks; no journal; generation rules and commit ordering. | Byte names, case-sensitive; POSIX modes, ACLs, xattrs; subvolumes, snapshots, reflinks. | Up to 16 EiB; multi-device and RAID profiles add mapping complexity. | Linux only in practice; Windows/macOS third-party drivers. Rust crates young or licence-unclear; no safe general RW. | Conditional candidate; not official now. |
| XFS | Superblock/allocation groups; current NOVA reports a disabled signature hint only (no parser or mount). | Defined; read-only realistic, RW needs real log transactions and B-tree allocation. | Journal log with replay; v5 metadata CRC; `xfs_repair -n` host check. | Byte names, case-sensitive; POSIX modes, ACLs, xattrs, quotas, reflink. | Up to 8 EiB volumes/files; 64-bit; allocation-group caches. | Linux/workstation and NAS use; no practical Windows/macOS write stack. Rust RW very young. | Conditional candidate; not official now. |
| UDF | Descriptor sequences and partition maps; current NOVA does not detect it. | Defined; interpretable read and mastered-image write are feasible; packet writing/VAT/sparing needed for optical RW. | No general journal; sparing tables and VAT for rewritable/write-once media; power loss hazard. | Unicode OSTA compressed identifiers, optional POSIX owner/mode/times; depends on authoring tool. | Large volumes/files; block-size and revision dependent. | DVD/Blu-ray and large removable media; Windows/macOS/Linux read UDF. Rust crates small/young; optical stack missing. | Official target for optical/removable once hardware exists; phased. |
| HFS+ | Volume header and B-trees; current NOVA does not detect it. | Read-only Rust readers exist; mature RW Rust absent; Apple legacy format. | Journal support exists in macOS; HFS+ journal replay required for dirty volumes. | UTF-16 names, case-insensitive/case-sensitive HFSX; POSIX permissions, ACLs, xattrs, resource forks. | Large volumes but old design; 32-bit allocation limits in classic Mac OS. | macOS legacy/Time Machine drives; Windows/Linux limited. | Not recommended official; optional read-only later only. |
| APFS | Container/checkpoint/object map; current NOVA does not detect it. | Read-only Rust parsers exist; no credible Rust RW; format is proprietary/closed. | Copy-on-write checkpoints and checksums; encryption and snapshots core features. | UTF-8 names with normalization, case-sensitive/insensitive volumes; POSIX permissions, ACLs, xattrs, clones, snapshots. | Very large containers/volumes; encryption and Fusion/RAID variants. | macOS default; Windows/Linux read-only or third-party. No public full spec; security risk high. | Not recommended official. |
| ZFS | Labels, uberblock, MOS/DMU; current NOVA does not detect it. | Read-only Rust readers early; no general Rust RW; pool/RAID/ZIL design far beyond current service. | Copy-on-write, Merkle checksums, ZIL, transaction groups; pool import/export and device mapping. | POSIX properties, ACLs, xattrs, snapshots, datasets, quotas, native encryption. | Very large pools; multi-device, RAID-Z, mirrors, special vdevs. | OpenZFS CDDL; Linux/FreeBSD; Rust support experimental; massive memory/management surface. | Not recommended official. |
| ReFS | Boot sector/superblock/B+ tree; current NOVA does not detect it. | Undocumented format; Windows only; no credible independent RW. | Metadata integrity/checksums and log; version differences across Windows releases. | Windows ACLs, integrity streams, block cloning, sparse; no documented full spec. | Large volumes; block-clone and resiliency features. | Microsoft proprietary; reverse-engineered readers only; high risk. | Not recommended official. |
| F2FS | Superblock/checkpoint/NAT/SIT; current NOVA does not detect it. | Defined; young Rust reader/RW claims; Linux/Android flash-specific. | Checkpoint packs, roll-forward recovery, node/segment logs, fsync ordering. | UTF-8 names, case-sensitive/casefold options; POSIX permissions, ACLs, xattrs, encryption. | Large volumes; segment-based flash design; TRIM/GC behavior. | Android/Linux flash media; limited Windows/macOS support; formatting/GC complexity. | Not recommended official. |
| ISO 9660 | Volume descriptors and directory records; current NOVA does not detect it. | Read-only by design; image creation is possible, in-place write is not part of the format. | No journal; mastered media is immutable; sessions add complexity. | Joliet UTF-16, Rock Ridge POSIX, limits depend on level/extensions. | 4 GiB file limit without extensions; multi-session and UDF bridge vary. | Universal optical read compatibility; CD/DVD images. Rust `hadris-iso` and `iso9660` readers exist. | Compatibility-only read support; never official under the RW rule. |

### 3.3 Licensing, maturity and production status

No candidate format is production-ready in NOVA. This table records licensing
and the separate maturity/production classification so the matrix above cannot
be read as a support claim. Candidate library findings are from the source
pre-audit in section 4.1; unlisted libraries were metadata-screened only.

| Format | Specification and format status | Candidate library licensing | NOVA maturity / production status |
| --- | --- | --- | --- |
| FAT12/16/32 | Microsoft FAT specification, public and stable | MIT `hadris-fat`; existing NOVA implementation under project licence | FAT12/16 read-only; FAT32 bounded read/write and ESP format. Not production-ready; no full acceptance. |
| exFAT | Microsoft exFAT specification, public | MIT `hadris-fat`; Apache-2.0 `exfat-slim`; MIT `embedded-exfat`; GPL-2.0 exfatprogs host tools | Not implemented in NOVA. Candidate only, not production-ready. |
| NTFS | Microsoft NTFS; format detail partly proprietary but widely documented/reverse-engineered | MIT/Apache-2.0 `ntfs`, `fast_ntfs`, `rust-fs-ntfs`; GPL-2.0 NTFS-3G host tool | Not implemented. Read-only candidate reasonably mature; writable candidate young and unreviewed. |
| ext2/3/4 | Linux ext2/ext3/ext4 on-disk design, public | MIT/Apache-2.0 `ext4-view`; MIT `rust-fs-ext4`; GPL-2.0/LGPL-2.x e2fsprogs host tools with licence uncertainty | Not implemented. Read-only candidate viable after audit; writable candidates young, not production-ready. |
| NovaFS | NOVA-owned format | Project GPL-3.0-or-later; no third-party candidate | Bounded runtime read/write and installer format exist; crash consistency and scale not production-ready. |
| Btrfs | Linux Btrfs design, public | crates.io MIT/Apache-2.0 vs GitHub GPL-2.0 discrepancy for `btrfs-fs`/`btrfs-disk`; MIT `rust-fs-btrfs`; GPL-2.0 btrfs-progs host tools | Not implemented, not official. Read-only experimental only; not production-ready. |
| XFS | Linux XFS design, public | MIT/Apache-2.0 `lamxfs`; MIT `rust-fs-xfs`; GPL-2.0 xfsprogs host tools | Not implemented, not official. Read-only candidate only; young RW unproven; not production-ready. |
| UDF | ECMA-167/OSTA UDF, public | MIT `hadris-udf`; Apache-2.0 `udf-core`; GPL-2.0 udftools host tools | Not implemented. Image creation/reading candidates only; no packet-writing stack; not production-ready. |
| HFS+ | Apple HFS+ specification, legacy | MIT `hfsplus`/atlas readers (atlas licence needs verification before adoption) | Not implemented, not official. Read-only only; no mature RW; not production-ready. |
| APFS | Apple APFS; no full public specification | MIT read-only `apfs`; C++ libfsapfs/apfs-fuse are external reference tools | Not implemented, not official. Read-only parsers only; no RW; not production-ready. |
| ZFS | OpenZFS on-disk format, public | CDDL OpenZFS; MIT `lamzfs` read-only; experimental `zfs-rs` | Not implemented, not official. Read-only experiments only; pool features and RW absent; not production-ready. |
| ReFS | Microsoft ReFS; no official public on-disk specification | `librefs`/`refs-core` licences must be verified; reverse-engineered readers | Not implemented, not official. Undocumented format risk; not production-ready. |
| F2FS | Linux F2FS on-disk format, public | MPL-2.0 `atlas-f2fs` young reader/writer claims; Linux GPL-2.0 driver is reference | Not implemented, not official. Young, flash-specific; not production-ready. |
| ISO 9660 | ECMA-119/ISO 9660, public | MIT `iso9660`, MIT `hadris-iso`; host image tools | Not implemented; read-only compatibility concept only. Not eligible as an official RW format. |

### 3.4 Role separation

| Role | Recommended formats |
| --- | --- |
| UEFI firmware-readable ESP | FAT32, kept small and limited to Limine, kernel A/B images, boot configuration and recovery bootstrap. Never the only copy of user data. |
| Native NOVA system and application storage | NovaFS first; other official formats only after the early-loader and system-partition gates in section 5 pass. |
| Windows interoperability | NTFS for shared internal/external data; exFAT for cross-OS removable media. Never auto-write a hibernated or dirty Windows volume. |
| Linux interoperability | ext4/ext3/ext2 for shared data and external drives; ext4 is not a second native system format. |
| Removable storage | exFAT, FAT32, NTFS and ext4; UDF when optical/removable support is validated; safe-eject and no autorun. |
| Flash storage (SD cards, USB flash) | exFAT/FAT32 for interoperability; NovaFS only if the user chooses it and the flash translation layer is respected. F2FS is not an official NOVA target now. |
| Optical media | UDF for read/write-capable optical media when the drive stack exists; ISO 9660 read compatibility only. |
| Archival or specialized storage | No new official format now. Btrfs/XFS remain conditional candidates; ZFS/ReFS/HFS+/APFS are outside the official list. |

## 4. Rust libraries, licences and C/C++ position

### 4.1 Research rule and source pre-audit

Library versions, licences and download counts below were checked on crates.io
and GitHub on 2026-12-21. Downloads and stars measure attention, not security,
correctness or crash safety. On the same date the seven leading crates were
downloaded to temporary storage and inspected for source size, public API,
write/format functions, journal or dirty-volume handling, `unsafe` occurrences,
test markers and declared features/dependencies. The counts below are
mechanical source scans (regex occurrences of `unsafe` and `#[test]`, not proof
of quality or full test coverage). Other crates are metadata/README pre-screens
and their capability claims are vendor claims until inspected. Before any
crate is adopted, complete the source audit (public API, write path,
journaling/recovery, error handling on corrupted metadata, allocation model,
dependencies, unsafe invariants, tests, fuzzing, maintenance history and
licence compatibility), pin it in `Cargo.lock`, record it in
`third-party/INVENTORY.md`, and test it independently on the host and in QEMU.
No crate is adopted by this document.

| Crate (version) | Declared licence | Rust source (files) | `unsafe` occurrences | `#[test]` markers | Source-level finding |
| --- | --- | ---: | ---: | ---: | --- |
| `hadris-fat` 2.5.0 | MIT | 17,420 lines (32) | 103 | 283 | Default features include read, write, LFN, std and sync; `format_exfat`, create/delete/flush APIs exist. `unsafe` is used for raw directory-entry transmute/field access, so invariants need explicit review before trust. |
| `exfat-slim` 0.7.0 | Apache-2.0 | 7,197 lines (17) | 0 | 48 | Safe-Rust async API with create/truncate/remove/flush and touched-sector tracking; no high-level format entry point was found in the source scan, so it does not yet cover the formattable phase by itself. |
| `ntfs` 0.4.0 | MIT OR Apache-2.0 | 7,355 lines (32) | 0 | 15 | Read-only high-level API (`Ntfs`, standard/volume info, file reads); no write or format API found. Small test count needs external corpus tests. |
| `rust-fs-ntfs` 0.12.0 | MIT OR Apache-2.0 | 84,481 lines (92) | 220 | 2,617 | Contains `mount_rw`, `format_filesystem`, hibernated-volume refusal and NTFS log/dirty handling plus a C API. Very large and young; automatic dirty/log reset policy must not be adopted. |
| `ext4-view` 1.0.0 | MIT OR Apache-2.0 | 10,331 lines (41) | 1 | 85 | Read-only API (`Ext4`, open, read, read_dir, read_link); one `unsafe` occurrence needs checking but no write/format API. Read-only candidate. |
| `rust-fs-ext4` 0.9.0 | MIT | 57,980 lines (61) | 133 | 1,853 | Has `format_filesystem`, rename/truncate/atomic-write APIs, journal replay and block cache code. Large young driver with substantial unsafe surface; read-only journal control must be added around it, not assumed. |
| `hadris-udf` 2.5.0 | MIT | 6,161 lines (15) | 22 | 64 | Has descriptor writers, `UdfWriter::create` for a full image tree and modify operations; this is image creation/modification, not a proven general in-place packet-writing driver. |

These findings confirm the library maturity concerns and also rule out a
simple "swap to the winner" choice: the feature-complete exFAT candidate has
the larger unsafe surface, and the young NTFS/ext4 writers are very large with
hundreds of `unsafe` occurrences. Each adopted crate needs a written safety
review and an external acceptance suite; no runtime format is enabled by this
audit.

### 4.2 FAT12, FAT16 and FAT32

- The existing NOVA FAT reader/writer and formatter are in `crates/filesystem`
  and `crates/storage`. They are authoritative for current behavior and limits.
- Rust candidates: `hadris-fat` 2.5.0 (MIT, active 2026-12-20) advertises
  FAT12/16/32 and exFAT read, write, format and a read-only checker with a
  `no_std`, no-allocator API. `embedded-exfat` 0.4.0 (MIT, low recent activity)
  needs `alloc`. `exfat-slim` 0.7.0 (Apache-2.0) is a safe-Rust `no_std` exFAT
  read/write library. `rust-fs-exfat` 0.4.0 is self-described experimental and
  unreleased.
- The current NOVA FAT32 writer lacks full long-name write, real timestamps,
  permissions, fsck and power-loss validation. These gaps must close for the
  official FAT32 target, either in the existing crate or through a reviewed
  library. Do not layer a second writer with different semantics on top.
- C alternatives: `dosfstools` (`fsck.fat`, `mkfs.fat`) and Linux `vfat` are
  host/reference tools only. No C component is justified for FAT.

### 4.3 exFAT

- Format: Microsoft's public exFAT specification. Read path needs boot region,
  FAT, allocation bitmap, upcase table and directory entries; write path adds
  bitmap/FAT/directory updates and free-space accounting.
- Names: UTF-16LE up to 255 code units; entry sets; case-insensitive lookup via
  the volume upcase table; no hard links, symlinks or POSIX ownership. DOS
  attributes, timestamps, volume label and GUID exist.
- Limits: 64-bit file sizes, 32-bit cluster counts minus 11, cluster sizes
  512 B to 32 MiB. Use checked 64-bit arithmetic for every offset and length.
- Recovery: base exFAT has no metadata journal; TexFAT is rare and not a first
  requirement. Order data, bitmap, FAT and directory writes with explicit
  flushes; after interruption mount read-only or report the inconsistency.
  `fsck.exfat` (exfatprogs) must agree in tests; no automatic repair.
- Rust candidates after source pre-audit: `hadris-fat` 2.5.0 (MIT; 17,420 source
  lines, 283 test markers; has `format_exfat`, create/delete/flush and a read
  checker, but 103 `unsafe` occurrences in raw directory parsing need review)
  and `exfat-slim` 0.7.0 (Apache-2.0; 7,197 source lines, zero `unsafe`, 48 test
  markers, async API with create/truncate/remove/flush, no high-level format
  function found). Neither is ready to adopt: hadris-fat is the more
  feature-complete candidate, exfat-slim has the smaller unsafe surface but
  lacks formatting and is async-oriented. Both are young and need fuzzing,
  malformed-image tests and real Windows/macOS/Linux image tests.
- C alternatives: exfatprogs 1.4.x (GPL-2.0, `mkfs.exfat`, `fsck.exfat`,
  `dump.exfat`, `tune.exfat`) and relan/exfat/libexfat (GPL-2.0, FUSE) are host
  validators only. FUSE does not exist in NOVA. No C component is justified.

### 4.4 NTFS

- Read path: boot sector, MFT, attributes, runlists, index trees, attribute
  lists, Unicode comparison. Write path adds MFT record allocation, `$Bitmap`,
  index insertion/removal, `$LogFile` handling and resident/non-resident data.
- Features: hard links, reparse points (junctions/symlinks), alternate data
  streams, sparse files, compressed files and EFS encryption exist. WOF/system
  compression, EFS and unsupported reparse/attribute features must be refused
  for write and reported honestly on read if the parser cannot decode them.
- Safety: `$LogFile` metadata journal; `$UsnJrnl` is not a metadata journal. A
  dirty volume needs replay or `chkdsk`. A writable driver must not silently
  clear the dirty flag, reset the log or treat a dirty/hibernated/Fast Startup
  volume as clean. Windows must fully shut down before another OS writes an
  internal Windows volume; NOVA is stricter and never auto-mounts one writable.
- Limits and metadata: 64-bit sizes; UTF-16 names up to 255 code units;
  Windows security descriptors/ACLs, timestamps, attributes, ADS, object IDs,
  reparse data and extended attributes. Do not pretend NOVA enforces Windows
  ACLs until it parses and evaluates them; use a volume-level mount grant.
- Rust candidates: `ntfs` 0.4.0 by Colin Finck (MIT OR Apache-2.0, 2023-06-13,
  550,145 total / 131,767 recent downloads) is a widely used read-only parser;
  the source pre-audit found 7,355 lines, zero `unsafe`, 15 test markers and
  read-only APIs. It reads resident/non-resident attributes, attribute lists,
  sparse data and ADS, and does not support write, caching, compression,
  encryption, reparse points, security descriptors or journaling. `fast_ntfs`
  1.1.1 (MIT OR Apache-2.0, 2026-11-14) is a small read-only fork with caching
  and was metadata-screened only. `rust-fs-ntfs` 0.12.0 (MIT OR Apache-2.0,
  2026-12-18, 3,406 total downloads) contains `mount_rw`, `format_filesystem`,
  hibernated-volume refusal and NTFS log/dirty handling in source, with 84,481
  lines, 220 `unsafe` occurrences and 2,617 test markers including a C API. It
  is pre-1.0, young and its automatic dirty-flag clearing/log reset must never
  be used as NOVA policy. Treat it as a test candidate, not an adopted driver.
- C alternatives: Tuxera NTFS-3G (GPL-2.0 family, mature C, FUSE/POSIX
  assumptions) and Linux `ntfs3` (kernel-only) are reference/host validation
  tools. No C component is justified for the read-only phase; any later
  proposal needs the full justification in section 4.8.

### 4.5 ext2, ext3 and ext4

- Shared implementation: superblock, group descriptors, inode tables, block
  maps/extent trees, linear and HTree directories, xattrs and feature flags.
  ext2 has no journal; ext3 adds JBD; ext4 adds extents, 64-bit block numbers,
  flexible block groups, metadata checksums, `large_dir`, inline data, fscrypt,
  verity, casefold and other optional features.
- Write path: block/inode allocation, directory insertion/removal, journal
  transactions for ext3/ext4, checksum updates and strict feature allowlist.
  Unknown incompatible/read-only-compatible features must block write.
- Safety: Linux mounts ext4 read-write and normally replays the journal even
  for read-only mounts unless `noload` is used. NOVA must never replay a
  journal silently on read-only mount. A dirty journal, `needs_recovery` or
  unsupported feature blocks writable mount; offer a safe read-only state or
  explain the reason. `e2fsck -fn` is the independent host check.
- Metadata: names up to 255 bytes, usually UTF-8; case-sensitive by default;
  POSIX mode/uid/gid, timestamps, ACLs, xattrs, symlinks, hard links and sparse
  files. Foreign uid/gid must not silently become NOVA identities.
- Rust candidates: `ext4-view` 1.0.0 (MIT OR Apache-2.0 per crates.io, repo
  Apache-2.0; 2026-09-14; 315,563 total / 224,555 recent downloads) is a
  read-only `no_std`+`alloc` library; the source pre-audit found 10,331 lines,
  one `unsafe` occurrence, 85 test markers and read-only APIs; writes are an explicit non-goal. `rust-fs-ext4` 0.9.0 (MIT, 2026-12-16, 4,955 downloads, 10
  stars) has `format_filesystem`, rename/truncate/atomic-write APIs, journal
  replay and a block cache in source (57,980 lines, 133 `unsafe` occurrences,
  1,853 test markers). It claims JBD2, extents, HTree, `large_dir`, inline data
  with a documented gap for entries spilled to `system.data`, xattrs, ACLs and
  `metadata_csum`; it is pre-1.0 and young. `ext4plus` 0.1.0-rc.2 is pre-release; `arcbox-ext4`
  0.1.2 is a formatter/reader for image conversion, not a general in-place
  writer; `fstool` 0.6.1 is a young CLI/library claiming ext2/3/4 read/write
  and JBD2. No ext4 writable crate is mature enough to trust with a user's
  Linux disk.
- C alternatives: e2fsprogs/libext2fs (GPL-2.0 package with LGPL-2.0/2.1
  library intent; a 2026 compliance report,
  [e2fsprogs issue #299](https://github.com/tytso/e2fsprogs/issues/299),
  identifies files under GPL-2.0 headers) and `e2fsck` are host validators.
  POSIX/libc assumptions and licence uncertainty make libext2fs unsuitable for
  the ring-3 service now. No C component is justified.

### 4.6 Btrfs, XFS and UDF

- **Btrfs:** copy-on-write B-trees, chunk/device maps, subvolumes, snapshots,
  checksums, optional RAID. Single-device read is feasible later; multi-device
  RAID needs a volume manager over several block devices. `btrfs-fs` and
  `btrfs-disk` 0.13.0 (crates.io MIT OR Apache-2.0; GitHub GPL-2.0; licence
  discrepancy unresolved) are experimental/read-only. `rust-fs-btrfs` 0.12.0
  (MIT, 2026-12-17, 4,208 downloads) claims single/multi-device reads with
  limited writes only inside existing extents, not general create/delete.
  `btrfs-progs`/`btrfs check` (GPL-2.0) are host validators. No writable
  commitment.
- **XFS:** allocation groups, B-trees, journal log, v5 CRCs, optional reflink.
  `lamxfs` 0.1.3 (MIT OR Apache-2.0, `no_std` read-only, no write API) is the
  only conservative reader; `rust-fs-xfs` 0.15.0 (MIT, 2026-12-17, 2,100
  downloads) claims log-based write/format/repair but is a very young v0.x
  project. `xfs_repair -n` and `xfsprogs` (GPL-2.0) are host validators. No
  writable commitment.
- **UDF:** ECMA-167/OSTA descriptors, partition maps, file entries, File
  Identifier Descriptors, Unicode OSTA compression, optional POSIX metadata,
  VAT for write-once media and sparing for rewritable media. `hadris-udf`
  2.5.0 (MIT, 2026-12-20, 37,411 total / 28,796 recent) reads UDF 1.02 images
  and its source pre-audit (6,161 lines, 22 `unsafe` occurrences, 64 test
  markers) shows `UdfWriter::create` image creation, descriptor writers and
  modify operations, not a proven general in-place packet-writing driver;
  README claims of standalone/ISO bridge writing are vendor claims pending
  full tests. `udf-core` 0.2.0 (Apache-2.0) is a metadata-screened forensic
  read-only reader that reports VAT/sparable/metadata partitions. `udftools`
  (GPL-2.0) is a host validator. Packet writing and optical media require a
  driver stack that NOVA does not have.

### 4.7 Other formats

- **HFS+ / APFS:** pure-Rust read-only parsers exist (`hfsplus` and `apfs`
  crates; MIT; read-only, with limits such as missing APFS encryption support;
  the `apfs` crate was at 0.5.x in 2026). HFS+ readers cover catalog/extent B-trees,
  resource forks, xattrs and decmpfs; APFS readers cover containers,
  checkpoints, object maps, B-trees and xattrs, with no write path. No mature
  Rust RW library exists. macOS `fsck_hfs`/`fsck_apfs` are host validators.
  Both stay outside the official list.
- **ZFS:** `zfs-rs` is an early experimental read-only project; `lamzfs`
  0.1.4 (MIT, `no_std`+`alloc`) is a read-only single-disk/mirror/RAID-Z1 pool
  reader for bootloaders with no write path; `zfskit`/`libzetta` drive the
  host `zfs`/`zpool` CLI and are not runtime implementations. OpenZFS is CDDL
  and kernel/port-heavy; pool features (RAID-Z, ZIL, send/recv, encryption) are
  far beyond NOVA now. Not recommended official.
- **ReFS:** no official public on-disk specification. `refs-core` and
  `librefs` 0.1.0 are reverse-engineered read-focused crates; `librefs` claims
  an optional write feature but is brand new and undocumented-format risk is
  high. Version differences are material. Not recommended official.
- **F2FS:** Linux/Android flash-oriented format with checkpoints, NAT/SIT,
  segment cleaning and roll-forward recovery. New Rust readers/writers such as
  `atlas-f2fs` exist (MPL-2.0, 2026) but are young and not independently
  established. Flash device behavior (TRIM, wear levelling, GC) and limited
  cross-OS use make it unsuitable as an official target now. Not recommended
  official.
- **ISO 9660:** read-only optical filesystem; `iso9660` and `hadris-iso`
  2.5.0 (MIT) provide `no_std` readers, and `hadris-iso` supports image
  read/write creation. Useful for reading optical media and creating images.
  Because the format has no general in-place write capability, it cannot be an
  official format under D-123; it may be a read-only compatibility feature
  with UDF as the writable optical target.

### 4.8 Library selection and C/C++ rules

Selection gates for every adopted crate: licence review and inventory entry;
pinned lockfile; host unit tests and fuzzing with malformed, truncated and
hostile images; checked arithmetic; no panics on input-driven paths; no hidden
unsafe; documented allocation limits; independent check-tool agreement; real
images from other operating systems where practical; and a written maintenance
and upgrade owner.

No C or C++ component is justified for the first filesystem phases. Every
candidate has a Rust option, and existing project rules require a concrete
reason and owner approval before adding C or C++ (D-073, R-03). If a C or C++
component is later proposed (for example libext2fs, NTFS-3G, exfatprogs
libraries or udftools), the proposal must state:

1. Why Rust alternatives are insufficient and what exact capability is
   missing.
2. Whether the component stays isolated in ring 3, the ABI boundary and who
   owns every allocation and buffer.
3. libc, POSIX, FUSE, threading and runtime requirements, plus error-handling
   and allocation contracts.
4. Compiler/linker requirements, licence obligations and security/maintenance
   history.
5. Whether it increases kernel complexity. C reference tools remain host-only
   validators unless the owner approves otherwise; C++ is not required by
   default.

### 4.9 Python and host-tooling limits

New filesystem image builders, inspectors, checkers, malformed-image
generators and disposable test-disk tools should be Rust in `devtools/` or
crates, not Python. Use Python only to orchestrate already-built commands.
PowerShell and Shell remain thin entry points. Do not duplicate tooling in a
second language, add Python to the OS image or runtime, or change language
classification to improve percentages. Existing Python host tooling stays
unless a measured benefit justifies replacement.

## 5. Kernel boundary, early loader and selectable system filesystems

### 5.1 Responsibility map

| Responsibility | Current owner | Proposed owner | Change |
| --- | --- | --- | --- |
| CPU entry, GDT/TSS/IDT, exceptions, page tables, scheduler, syscalls, capabilities, IPC, W^X, process isolation | Kernel | Kernel | None. Do not remove security checks to shrink the kernel. |
| HAL contracts (`crates/hal`: block, display, input, interrupt, audio, net, power) | Shared `no_std` crate | Same | Add no filesystem logic; block access stays behind `BlockDevice` and bounded views. |
| ATA/block transport, geometry, bounded read/write/flush, block capabilities | Kernel | Kernel mechanism; drivers may move behind the driver model later | Keep boot-critical mechanism. Add AHCI/NVMe/USB/VirtIO/optical behind the same block interface. |
| Boot-time GPT/FAT `.nexe` reader | Kernel `kernel/src/nexe.rs` via `crates/storage` and `crates/filesystem` | Trusted early ring-3 loader, then removal from kernel | Existing exception; never add formats or write support to it. |
| Runtime GPT, partition views, filesystem parsing, mounts, namespace, metadata, caches, mounts grants, recovery | Trusted ring-3 storage service and format crates | Same, with possible per-format trusted services only if measurement requires | All new format code stays in ring 3. No kernel VFS or kernel file syscalls. |
| Installer planning, formatting decisions and installation orchestration | Native ring-3 installer with a direct target-disk block capability | Ring-3 installer using trusted format libraries/Storage service; narrow target capability | Add per-partition choice and confirmation; review whole-disk capability scope. |
| Applications and shared UI libraries | Signed ring-3 `.nexe` apps and `crates/ui` | Same | No block handles or filesystem parsers. Files/Settings call storage IPC. |
| Volume management, encryption unlock, mount grants, quotas | Basic mount records, grants (including opcode 26 mutation) and unmount exist; advanced volume management, encryption unlock, quotas and label edit are not implemented | Trusted storage/security/accounts services | Add before foreign writable mounts and encrypted volumes. |

### 5.2 Audited kernel exceptions

1. **Disk-backed `.nexe` loader.** `kernel/src/nexe.rs` reads the first FAT32
   GPT partition on the primary ATA master read-only and verifies each signed
   container in ring 0 before use. It does not mount a general filesystem,
   list arbitrary directories or write. It is a real exception to the
   ring-3 filesystem rule. Do not extend it to exFAT, NTFS, ext, NovaFS or
   writes. The `block-test` FAT validation is diagnostic only.
2. **Installer target block capability.** The installer receives read/write/
   info rights on the selected ATA disk (and read on the secondary ATA disk)
   during installation. It needs disk access to write GPT, format partitions
   and stage system files. This is an authorized trusted service, but the
   capability is disk-wide, not partition-scoped. The kernel must continue to
   validate ranges, buffers and permissions; FS-7 should narrow or time-bound
   the grant where practical.
3. **Storage-service block capability.** The trusted storage service receives
   read/info/write for the ATA block device. Ordinary clients never do. A
   storage-service compromise could corrupt the disk but must not corrupt
   arbitrary kernel memory through malformed IPC.
4. **ATA PIO primitives.** The kernel owns the transport and flushes. It does
   not parse filesystem metadata for ordinary runtime I/O.

### 5.3 Moving the early loader out of the kernel

The safe target is a signed, trusted early ring-3 loader that runs before the
normal service manager and storage service and reads signed `.nexe` images
from the selected system filesystem. To avoid a circular dependency, the
loader image itself never comes from the non-FAT system volume. It is either
embedded as a signed `.nexe` in the kernel image or loaded by the kernel from
the FAT32 ESP through the existing read-only FAT path. The small fixed-format
boot record on the FAT32 ESP selects the system partition by stable partition/
volume ID and filesystem type; it contains no filesystem parser and is covered
by the boot/update integrity rules.

Boot hand-off sequence:

1. Limine loads the kernel from the FAT32 ESP under the existing A/B entries.
2. The kernel validates GPT, checks the selected system partition record and
   creates a **partition-scoped read-only block object** (bounded LBA range,
   no raw-device LBA and no write right) from its validated partition view.
3. The kernel starts the trusted early-loader `.nexe` as a ring-3 process with
   only that read-only partition capability, a minimal log/console path and a
   bounded endpoint to the supervisor/kernel loader service. No normal storage
   service or service manager has started yet.
4. The loader parses and validates the selected filesystem read-only, refuses
   dirty/unsupported states without replay or repair, and passes signed
   container bytes to the kernel's `.nexe` verification and mapping path. The
   kernel re-verifies the container signature, hash and ELF rules; loader
   output is never trusted as a verification result.
5. After the signed components are loaded, the loader exits and the normal
   supervisor/storage service starts with its normal block capability and owns
   all runtime filesystem operations.

The kernel still enforces W^X, resource limits and capability grants. The
loader never writes, never performs journal replay and never executes
unverified files. A future `PartitionBlock`/block-range capability type is a
small kernel mechanism, not filesystem code; it also serves the installer
(narrowing section 7.5) and early boot.

Trade-offs:

- **Security:** removing the FAT parser from ring 0 reduces privileged parser
  code, but the early loader becomes boot-critical and still parses untrusted
  media. It needs the same malformed-input hardening, read-only block rights
  and a recovery path if the system volume is corrupted. Keeping verified
  FAT32 boot files on the ESP gives a recovery fallback.
- **Boot chain:** Limine loads the kernel from FAT32 ESP. The loader itself
  comes only from the kernel image or the FAT32 ESP, never from the selected
  system volume. The kernel verifies each system-volume `.nexe` after the
  loader reads it; Limine/ESP boot files remain protected by the existing boot
  integrity and update rules. Do not let an unverified filesystem parser
  influence a signature decision.
- **Performance:** an extra ring-3 stage and ATA PIO reads add boot latency.
  Measure before and after; do not trade boot reliability for a small size
  change.
- **Recovery:** if the selected system filesystem is unreadable or dirty, the
  loader must fail closed to the boot menu/recovery bootstrap on the ESP rather
  than guessing or repairing automatically.
- **Scope:** embedded service extraction and loader work is a separate
  kernel-size/boot project after this assessment; it should not be mixed into
  format implementation without owner approval.

### 5.4 Selectable main system filesystem and boot split

UEFI firmware needs a FAT ESP for Limine and boot files. That does not require
the main NOVA system partition to use FAT32 or NovaFS. Owner-approved
architecture (Q-026 option A, D-136):

```text
FAT32 ESP / boot partition (firmware-readable, small, recoverable)
  Limine configuration + kernel slot A/B + signed early loader + recovery bootstrap
        |
        v  read-only block access to the selected system partition
Signed early ring-3 loader (read-only; verifies containers with kernel trust root)
        |
        v
Selected system filesystem (NovaFS, or an approved official format such as ext4/NTFS/exFAT/FAT32)
  signed system services, applications and recovery data for the active slot
```

Alternatives considered:

| Option | Security | Complexity | Reliability | Verdict |
| --- | --- | --- | --- | --- |
| A. Small FAT32 ESP/boot partition with Limine, A/B kernels and a signed early ring-3 loader; system slots on a user-selected official filesystem | Parser stays ring 3 and read-only; verified kernel/loader chain; recovery on ESP | High: early loader, read-only parsers for allowed system formats, update and recovery changes | Good if every allowed system format has clean-read, dirty-refusal and fallback tests | Approved by D-136; staged after per-format gates |
| B. Kernel embeds read-only parsers for every system format | Grows ring-0 parser surface and attack surface | Medium code, high security risk | Fails the minimal-kernel principle | Rejected |
| C. Keep whole system on FAT32 (or NovaFS) only; foreign formats only for data | Low boot complexity | Low | Safe but does not meet owner choice for system partitions | Not preferred; fallback if owner chooses |
| D. Boot files on ESP, system on selected FS, but no extra loader: kernel reads system FS directly | Ring-0 parsers again | High kernel growth | Violates boundary | Rejected |

Constraints for allowed system formats: clean read-only mount at boot, no
journal replay on the boot read path, dirty/unsupported-feature refusal,
malformed-image rejection without fallback to unverified data, read-only parser
shared with ring-3 tests, and recovery/repair tools available outside the
normal boot. Initially only NovaFS and FAT32 are eligible; each additional
format becomes eligible only after its read, Unicode, large-file, crash and
recovery tests pass and the owner approves the expansion. The FAT32 ESP keeps
at least one recovery bootstrap plus the previous verified slot; any loader or
system-volume failure returns to the boot menu/recovery path, never to a repair
attempt. The owner approved option A on 2026-12-21 as D-136, which amends F-02
and D-096. The current FAT32/NovaFS runtime and installer remain unchanged
until separate implementation phases pass; the FAT32 ESP still holds the
previous verified slot and recovery bootstrap.

### 5.5 Measurements to take before kernel or service changes

Record the current and proposed values for: kernel image pages and bytes;
text/rodata/data/BSS; embedded ELF bytes; early-loader image and stack; storage
service image, stack high-water mark and static tables; mount cache and
journal buffer memory; directory/Unicode cache worst case; block request count
and latency per read/write; IPC round trips and payload bytes per 4 KiB chunk;
boot time to first service and to session; and disk-full/error path memory.
Provide before/after comparisons for any movement of code out of the kernel.

## 6. Storage service, VFS and namespace design

### 6.1 Required storage-service capabilities

The storage service must become a general, bounded, multi-format volume
manager behind the existing capability/IPC model. It owns all parsing,
formatting guards, mount state, caches and recovery policy. Applications use
one storage API and never need to know NTFS, ext4, exFAT or NovaFS internals.

Design requirements:

- **Versioned handles:** generation-tagged file, directory and volume handles;
  stale handles fail after close, unmount, service restart, device removal or
  format. Handle types and rights are explicit.
- **Per-volume mount records:** device identity, partition range, filesystem
  type and version, stable volume ID, label, mount point, mount mode
  (read-only/read-write), mount grant, encryption state, dirty/unsupported
  reason and capability list.
- **Per-volume and per-user access:** mount grants checked by the service and
  security/accounts services; no fixed-credential shortcut for writable
  volumes. Ordinary apps receive file/directory handles only, never block
  handles or raw metadata.
- **Bounded I/O:** keep bounded request/reply records and stream large files
  through repeated chunks with checked offsets, partial progress, cancellation
  and timeouts. Do not raise IPC payload size arbitrarily.
- **Directory and path scaling:** support names up to the format's limit,
  paged/streaming directory enumeration, bounded path handling, Unicode
  normalization policy and no truncation of distinct names.
- **Rename and replacement semantics:** define same-volume rename, cross-volume
  copy/move, overwrite and atomic replacement contracts. Cross-volume moves
  copy and verify before deleting source; interruption never loses the only
  copy silently.
- **Flush, locking and concurrency:** file and directory flush, shared/exclusive
  locks where needed, per-volume serialization of metadata commits, concurrent
  read handling, mount/unmount exclusion and clear busy errors.
- **Disk-full, quotas and space reserve:** report total, free, reserved and
  per-user quota; fail cleanly before metadata damage; preserve a recovery
  reserve where the design supports it.
- **Mount/unmount and hot-plug:** explicit mount modes; safe unmount flushes,
  invalidates handles and rejects new opens; unexpected removal fails pending
  I/O, marks the volume gone and never blocks the kernel or hangs clients.
- **Cache policy:** bounded metadata/directory cache with write-back rules only
  where safe; eviction must not lose dirty state; format-specific caches have
  measured memory budgets and can be dropped on unmount/removal.
- **Errors and recovery:** stable error classes (not supported, read-only,
  dirty, hibernated, permission, full, corrupt, I/O failure, busy, timeout,
  cancelled) with user-safe explanations and technical detail. No silent
  repair, journal replay or zeroing.

### 6.2 Unified namespace

Keep the approved F-05 tree:

- `/system` — versioned system slots and read-only system data.
- `/users/<name>` — per-user home and standard folders.
- `/apps` — installed application trees.
- `/settings` — layered settings store.
- `/temp` — per-user temporary space with quotas.
- `/volumes/<label>` — mounted data and removable volumes, with stable volume IDs
  and disambiguated labels/aliases.

A volume can be mounted at a namespace location without exposing which
filesystem is underneath. Mount failures, read-only fallback and dirty volume
reasons are visible to Files/Settings through mount records. Labels are
mutable display names; stable IDs drive mount grants, encryption key slots,
A/B references and recovery. Duplicate labels get unique temporary aliases,
never boot-order letters.

### 6.3 Service structure and memory model

The current single trusted storage service is `no_std`, allocation-free and
statically sized. The recommended first step is to keep one trusted service and
extend bounded crates/interfaces with a measured static or reviewed arena
budget; split format engines into separate trusted services only if memory,
fault isolation or recovery requirements demand it. Any allocator addition
must have a hard cap, no input-driven unbounded growth, a clear failure path and
tests for exhaustion. Do not grow the kernel to avoid service work.

### 6.4 Authenticated caller identity and runtime storage authorization (implemented)

**Current state.** Kernel-managed process principals and runtime storage
authorization are implemented (2026-12-22). The storage service validates the
kernel-delivered `CallerIdentity` for every request and fails closed when
identity is missing, stale, malformed, version-mismatched or inconsistent with
the receive sender PID. The fixed `Credentials::new(0, 0)` runtime shortcut is
removed; NovaFS credentials are derived from the authenticated principal after
the mount-grant check, and a `User` identity can never carry UID 0.

**Implemented properties.**

1. Caller identity is assigned by the kernel, never taken from storage request
   bytes. A client cannot claim another UID, account, role, session or PID.
2. Identity is delivered atomically with each received IPC request and bound
   to the sending process and one-shot reply handle through additive syscall
   48 (`SYS_IPC_RECEIVE_IDENTITY`). The kernel captures and validates the
   sender principal in `prepare_sender` with the pending message, so identity,
   payload, transferred handles and reply handle cannot disagree. Error,
   timeout, cancellation, fault, peer death and pre-delivery error responses
   carry the structurally empty `CallerIdentity::EMPTY` (version 1, size 72,
   zero identifiers, fail-closed).
3. Principals are fixed 72-byte `CallerIdentity` records with their own
   `abi_version = 1` and `size = 72`, independent of `ABI_RECORD_VERSION = 1`
   and global ABI `0x0410`. Fields are `abi_version`, `size`, `principal_kind`
   (`Unauthenticated`, `System`, `User`), `role` (`None`, `Standard`,
   `Administrator`, `Service`), `sender_pid`, `sender_instance`,
   `account_id`, `uid`, `gid`, `session_id`, `session_generation` and two
   reserved-zero fields. The exact layout and validation rules are in
   [SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md#authenticated-identity-and-principal-calls-48-51).
   The kernel creates the record with the process slot (`System` for trusted
   kernel-started services and root images, `Unauthenticated` for raw
   `SYS_SPAWN` children of `System`/`Unauthenticated` parents, inherited user
   fields with a fresh process instance for children of a bound `User` parent,
   and a parent-derived principal for signed `.nexe` apps), removes it on
   teardown and treats PID reuse as a fresh instance. Only the accounts service
   holds the non-transferable `IdentityAuthority` capability (`0x0001_0003`)
   and binds a live caller through syscall 49 (`SYS_IDENTITY_BIND`) after a
   successful sign-in; the writable storage probe holds the same authority
   only in the `storage-write-test` diagnostic build. No bind can create
   `System`, a target `System` principal can only be lowered by that same
   process, and another process's `System` target returns `STATUS_PERMISSION`.
   Stale, zombie or unknown targets return `STATUS_STALE_IDENTITY` (26) and
   invalid roles, fields, reserved words or headers return
   `STATUS_INVALID_ARGUMENT`. A role-`None` bind with zero account fields
   revokes a bound `User` to `Unauthenticated` with the same PID/instance and
   lowers every other live `User` principal sharing that revoked
   `session_generation` (raw children spawned during the session) while
   independently bound sessions and `System` stay valid;
   accounts uses this on lock and sign-out and rebinds the same instance on
   unlock. Syscall 50 (`SYS_IDENTITY_INFO`) is a self-only query. Syscall 51
   (`SYS_IDENTITY_VERIFY`) is a System-only liveness check for one known
   PID/instance that returns only a liveness bit, never identity fields; the
   storage service uses it to reap dead-owner handles. Built-in user-facing
   apps launch through the parent-derived application path, not System.
4. Every open, stat, read/write, create, delete, rename, directory, flush,
   unmount, force-unmount, grant-mutation and future format operation checks
   the service-side mount grant before changing state. `System` needs the
   explicit system grant; `User` and `Administrator` need an explicit per-user
   grant; an administrator still needs a data grant. Read-only grants refuse
   writes; per-volume flush requires write access on a writable mount or read
   access on a read-only mount; only `System` or an authenticated
   `Administrator` may unmount, force-unmount, change grants, enumerate
   partitions, read storage statistics or issue a global flush. Standard
   users cannot unmount or force-unmount even with a grant. Volume visibility
   is filtered by read grant and appended non-slot partitions are
   administrator-only. Decisions do not depend on a global "current user"
   value and are not cached.
5. Storage opcode 26 (`STORAGE_OP_MOUNT_GRANT`) is additive at
   `ABI_RECORD_VERSION = 1`. Its 40-byte `MountGrantRequest` carries the
   request header, volume index, action (`SET = 0`, `REVOKE = 1`), nonzero UID,
   mode (`READ_ONLY = 1`, `READ_WRITE = 2`), label flag and zero reserved word;
   its reply is the 16-byte `FileOpReply`. Invalid fields return
   `STATUS_INVALID_ARGUMENT`; only `System` or an authenticated `Administrator`
   may mutate grants. All existing opcodes 1-25 and record layouts are
   unchanged.
6. Handles store the complete opening identity. A different account, UID,
   GID, role or principal kind is foreign (`STATUS_PERMISSION`); the same user
   with a changed session generation, session, PID or process instance is
   stale (`STATUS_STALE_HANDLE`); unmounted or closed handles are stale.
   Refusal logs never print credential values.

**ABI compatibility.** Syscalls 48 `SYS_IPC_RECEIVE_IDENTITY`, 49
`SYS_IDENTITY_BIND`, 50 `SYS_IDENTITY_INFO` and 51 `SYS_IDENTITY_VERIFY` are
appended after existing syscalls 0-47 and keep existing numbers, behavior and
fixed layouts unchanged.
The global `VERSION_VALUE = 0x0410` and `ABI_RECORD_VERSION = 1` are not bumped
for this additive extension; `CallerIdentity` carries its own version and exact
size. Existing `SYS_IPC_RECEIVE` stays 64 bytes and carries no identity; legacy
callers remain `Unauthenticated` and storage fails closed for them. The full
layout is in
[SYSCALL-ENTRY](../syscalls/SYSCALL-ENTRY.md#authenticated-identity-and-principal-calls-48-51)
and the runtime rules in
[STORAGE-ARCHITECTURE section 8.6](../storage/STORAGE-ARCHITECTURE.md#86-authenticated-caller-identity-implemented).

**Verification and limits.** Host tests cover principal lifecycle, System
protection, inheritance, stale instances, simulated PID reuse, all runtime
authorization policy cases, forged PID/UID mismatches, invalid identity
versions and malformed/nonzero reserved records. The `storage_write`
diagnostic identity suite exercises the real storage path with System, standard
user and administrator principals, FAT32 and NovaFS user reads, authorized user
write/flush, read-only denial, unauthorized and revoked grant denial,
cross-user and stale handle isolation, malformed/stale bind rejection,
role-`None` revocation, inherited-session-child revocation and same-instance
rebind, `SYS_IDENTITY_VERIFY` and dead-owner handle
reaping (38 identity negatives). Host tests also cover principal cascade
revocation and accounts caller and session policy. On the same first boot the
probe starts the real accounts service through a test-only service-control
handle and checks live handler authorization for owner creation, sign-in,
list, lock, unlock, sign-out and caller denials with real kernel principal
state. Current QEMU results and physical-hardware status are recorded
in [TESTING-STRATEGY](../testing/TESTING-STRATEGY.md) and
[EVIDENCE-INDEX](../reports/EVIDENCE-INDEX.md). Remaining limits: storage reaps
dead-owner handles at request dispatch, not through an asynchronous
exit callback; accounts has one active session controller; there are no
per-user quotas, label-edit operation or OS-wide application login gate
(user-facing apps run unauthenticated until bound); the legacy `VOLUMES` reply
keeps its fixed slot count with hidden zeroed entries; the kernel remains the
trusted computing base for principals; physical hardware has not been tested.
The design avoids an accounts-service PID lookup per request, which would add
another trusted round trip and PID-exit/reuse races.

## 7. Installer and partition-planning architecture

### 7.1 Required workflow

The installer must become a partition-planning and execution tool with explicit
state, not a fixed-disk formatter. The target workflow:

1. Select a physical storage device, showing identity, capacity and whether it
   contains an existing OS.
2. Read and display the existing partition table (GPT now; MBR read-only if
   supported) and report damage or unsupported layouts.
3. List every existing partition with range, size, current filesystem (or
   "unrecognized"), labels and detected OS/data hints without writing.
4. Identify existing Windows/Linux installations and data partitions. Never
   assume unused space can be taken or that a partition may be deleted.
5. Create a new partition on free space, with alignment (1 MiB) and bounds
   validation.
6. Resize a partition only where a validated, offline, filesystem-specific
   implementation exists; no automatic shrink or grow.
7. Delete a partition only after explicit selection and confirmation; deleting
   never formats unrelated partitions.
8. Choose a filesystem independently for every new or eligible partition from
   the approved official list, showing which formats are available for that
   size, role and device.
9. Assign a purpose (ESP/boot, system A/B, recovery, apps, user data, shared
   data, temp or extra data) and check the role/format compatibility.
10. Review the complete planned layout: device, partition table changes, every
    create/delete/resize/format action, current and target filesystems, sizes,
    labels, encryption choices and warnings.
11. Confirm the exact destructive actions with a typed or explicit
    confirmation and a final cancel opportunity. Preflight failure changes
    nothing.
12. Execute in an ordered, cancellable-at-safe-boundaries sequence with real
    progress and honest failure state.
13. Verify the resulting partition table, filesystems, boot files, signatures
    and hashes before enabling restart/power-off completion actions.

### 7.2 Layout and partition purposes

Owner-approved system chain (D-136, Q-026) and layout policy (D-137, Q-027):
the guided default keeps ESP + System A + System B + Recovery + user Data.
Advanced custom mode allows those required roles plus optional application,
shared-data, temporary and extra data partitions, with independent approved
filesystem choice per new partition. Recovery and both A/B system slots remain
required for rollback; users are not forced to add optional roles. Layout
changes apply only through the installer.

`FsKind` and installer layout validation must stop hard-coding `NovaFs` for
every non-ESP role. Each role gets a compatibility validator (for example ESP
requires FAT32; recovery requires a boot-readable/recoverable format; system
requires an approved early-loader-readable format; data accepts any approved
official format). Unsupported formats are shown with a clear explanation, not
silently replaced.

### 7.3 Formatting options

Formatting is a separate explicit action after partition planning. Under
D-126 (Q-016), every official format becomes formattable after its gates pass,
the installer may format its selected partitions, elevated Settings storage
management may format eligible existing data or removable partitions, and the
running OS never formats a system partition. Offer only options meaningful for
the selected format:

| Option | Safe handling |
| --- | --- |
| Quick vs full initialization | Quick initializes metadata only and states that old data may remain recoverable. Full initialization overwrites the partition and is much slower; offer only where tested. Never claim full secure erase. |
| Allocation/cluster/block size | Show valid choices and defaults for the selected volume size; validate limits and alignment. Do not silently pick an invalid size. |
| Volume label and UUID/ID | Validate format-specific length/characters; generate a unique stable ID; changing a label must not change grants or keys. |
| Journal creation | Create the format's normal journal where applicable (ext3/4, NTFS) or state that the format has none (FAT/exFAT). Never fake journaling. |
| Partition alignment | Align starts to 1 MiB (or a documented device requirement); preserve partition-table reserve areas. |
| Encryption integration | Optional per owner decision; create key slots/header before formatting data, verify unlock before commit, warn about cross-OS access and key loss. |
| Verification | Read back key metadata, run a bounded internal check and independent check tool on host tests where available; report errors before completion. |
| Failure recovery | A format failure reports what was written and leaves a path to retry or recover; never claims rollback of overwritten data. |

### 7.4 Partition tables and resizing

Per D-138 (Q-028), GPT is the table for NOVA-managed installs. The installer
currently writes protective MBR plus primary/backup GPT and rejects hybrid
MBRs. Existing GPT and MBR layouts may be inspected read-only where validated.
MBR-only creation requires separate validation and owner approval. No shrink or
grow is offered until an offline, filesystem-specific implementation passes
backup, preflight, power-loss and independent check-tool tests and the owner
approves; FAT/exFAT/NTFS/ext4 have different free-space, journal, snapshot and
metadata constraints. Never automatically shrink Windows or Linux partitions.

### 7.5 Installer privilege and partition-protocol design (FS-1 design only)

The installer is a trusted ring-3 service, but its current target capability
is disk-wide and lives for the whole install. FS-1 defines the partition
protocol below; none of it is implemented yet and the running installer keeps
its existing disk-wide target handle until FS-7 changes it. The kernel stays
free of partition planning and filesystem parsing: a small trusted ring-3
partition-plan applier owns the narrow table-writing path, and filesystem
engines remain ring-3 library code behind partition-scoped block objects.

**Three separated capabilities.**

1. **Discovery:** read/info access to the target and secondary disks, no write.
   The installer reads the protective MBR, primary/backup GPT headers, entry
   arrays, CRCs and partition metadata, and lists each partition read-only
   with range, type, unique GUID, label, current filesystem classification or
   "unrecognized". A malformed or unsupported table changes nothing.
2. **Confirmed plan apply:** the installer submits one reviewed partition plan
   (device identity, current table hash, ordered operations, expected result
   hash and plan hash) to the trusted partition-plan applier. The user's
   destructive confirmation is bound to that exact plan hash. The applier
   validates the complete plan and writes the protective MBR and primary/backup
   GPT copies itself; the installer never receives a general whole-disk write
   handle. Any plan change, new session or table change invalidates the
   confirmation token.
3. **Partition-scoped data writes:** after the table is applied and verified,
   the kernel grants read/write/flush handles only for the new or selected
   partition ranges (`PartitionBlock`/block-range objects checked on every
   request: parent device identity, partition start, length, block size,
   transfer limit and alignment). Formatting and payload staging use those
   handles. They are closed and revoked when the install session ends, the
   installer exits, the plan is cancelled or a timeout expires. Unselected
   partitions and other disks are never writable; no handle accepts absolute
   device LBAs.

**Plan and result records (versioned, fixed-size, bounded).**

- `PartitionSnapshot`/`PartitionPlanRequest` carry a plan protocol version, a
  one-shot session ID and nonce, physical device identity and capacity, the
  current GPT fingerprint (primary and backup header/entry-array hashes), a
  bounded ordered operation list and a canonical `plan_hash`. Initial
  operations are `Create {start_lba, block_count, type_guid, unique_guid,
  role, filesystem_code}`, `Delete {partition_index, expected_unique_guid}`
  and `ChangeType {partition_index, expected_unique_guid, type_guid}`; resize
  is not part of this protocol until an offline, validated filesystem-specific
  implementation exists. The plan cannot exceed the 128 GPT entries, the
  fixed operation count or the request payload ceiling.
- `PartitionPlanResult` returns a stable status (`OK`, `INVALID_PLAN`,
  `STALE_PLAN`, `DEVICE_BUSY`, `IO`, `VERIFY_FAILED`), the accepted plan hash,
  the new table fingerprint, a bounded mask/range list of committed operations
  and the exact byte/LBA ranges written. Failure after any write reports what
  was committed; it never claims that overwritten partition data was rolled
  back. A preflight failure changes nothing and writes nothing.

**Apply rules and failure reporting.** Before the first write the applier
checks: device identity matches; no mounted or busy volume uses the disk; both
GPT copies are valid and agree; usable LBAs exclude LBA 0, the protective MBR,
primary/backup headers and entry arrays; starts/lengths are 1 MiB aligned
where required and stay inside the usable range; no partition overlaps another
existing or planned partition; entries and CRCs fit; every role/filesystem pair
passes the format-registry compatibility policy (the ESP requires FAT32; no
foreign filesystem is required or auto-selected); and current unique GUIDs and
table hash match the snapshot so a concurrent change fails `STALE_PLAN`.
Any validation failure stops before writing.

On success the applier writes backup entries and header, then primary entries
and header (or another documented order with the same crash-safety analysis),
flushes at each ordered step, reads both copies back and verifies CRCs and the
new fingerprint. A write/flush/verify failure returns the exact committed
state, stops before filesystem formatting and leaves the session open for
read-only inspection, retry or recovery. The installer shows that state
honestly and requires a fresh confirmation for any new plan. Formatting is a
separate explicit action after the table is verified, using the new
partition-scoped handles and a format operation that never triggers
automatically on an unknown, unrecognized or damaged volume.

**Filesystem-neutral installer protocol (design completion).** Discovery uses
read-only partition-state enumeration (implemented as opcode 23) alongside a
future disk-list request: every discovered disk, partition table, partition
geometry, untrusted signature hint, validated filesystem type, mount/read/
write capability, refusal/failure reason, duplicate-ID state and label is
shown, including unsupported, disabled and failed partitions. The installer
never formats, mounts writable or repairs a partition during discovery. The
user selects a filesystem independently for each new or eligible partition
from the approved registry (with FAT32 required for the conventional UEFI
ESP, while system, recovery, data and application partitions can use another
officially supported format once its read/write, format and recovery gates
pass); partition operations are limited to create/delete where validated,
with resize excluded until an offline filesystem-specific implementation
exists. The reviewed plan binds a typed destructive confirmation to the plan
hash and current-table fingerprint; only after explicit confirmation may the
applier write the table, and formatting is a separate explicit action after
the table verifies. Every failure returns the exact committed operation mask
and LBA ranges; the partition table or filesystem is never reported as
unchanged after a write. Capability model: partition-scoped block handles
with read/write/flush rights for only the selected ranges, revoked on
cancel/exit/timeout; no absolute-LBA handle. No fake installer UI or
option-only interface is added before these real operations exist.

**Implementation prerequisites and verification.** This needs a bounded
`PartitionBlock`/block-range capability in the kernel (future FS-7, owner
approval before ABI changes), the trusted partition-plan applier, a
plan-confirmation token bound to the reviewed plan hash, and revocation on
session end. Verification must cover primary/backup GPT readback, CRC and
fingerprint checks, neighbour-partition canary bytes, cancellation before
apply, injected I/O failures at each table write, stale-plan refusal,
partition handle bounds/revocation, every created filesystem with independent
host tools on disposable images, boot-file signature/hash checks and a
remounted/rebooted installed disk before the installer enables restart or
power-off completion actions. No disk-wide installer capability is removed
until these tests pass.

## 8. Write safety, foreign compatibility and metadata fidelity

### 8.1 Universal write-safety rules

1. **Bounds and checked arithmetic.** Every sector, block, cluster, extent,
   inode, MFT record, directory offset, length and count uses checked arithmetic
   bounded by the validated partition view. No request crosses a partition
   boundary.
2. **Fail closed on malformed metadata.** Reject bad magic, inconsistent
   geometry, checksums, cycles, out-of-range clusters/extents, duplicate or
   overlapping runs and truncated structures. No parser panic on input-driven
   paths; fuzz and corpus tests.
3. **Cross-volume isolation.** Filesystem code sees only a parser-created
   `PartitionView`, never absolute device LBAs. Canary tests prove neighbour
   partitions are unchanged.
4. **Cache coherence.** Metadata, free-space maps, directory indexes and open
   handles stay coherent across errors and partial writes. Eviction never
   loses dirty metadata.
5. **Ordered flush and durability.** Data is durable before publication;
   metadata commits flush in the documented order; `fsync`/flush is honoured
   before success; flush failures propagate.
6. **Crash consistency.** Ordered commits, copy-on-write roots or journals must
   leave a consistent state or a read-only diagnosis after a torn write/power
   loss. Tests at each metadata step; no silent recovery.
7. **Real journaling only where implemented.** NTFS, ext3/ext4, XFS and Btrfs
   require real log/COW transaction handling before writable claims. FAT/exFAT
   need a documented ordered protocol and external checker. Never invent
   journal semantics.
8. **Unsafe-volume refusal.** Dirty, hibernated, Fast Startup, pending log
   replay, read-only media and unsupported features block writable mount.
   Never clear a dirty flag, reset a log or repair automatically.
9. **No writes on detection or validation.** Detection/validation hold a
   read-only capability. Foreign internal volumes are never auto-mounted
   writable; clean removable volumes may show a read-only mount offer, and a
   writable foreign mount needs an explicit user action/grant (D-125). Never
   auto-execute files from removable media.
10. **Protect foreign installations.** Never auto-write internal Windows or
    Linux system volumes. User data must not change during mount, checking,
    formatting or installation without explicit selection.
11. **Read-after-write verification.** Read through a fresh mount and
    independent host tool; return errors, not success, after failed flush.
12. **Formatting is separate.** Explicit selection, confirmation and target;
    never automatic on an unrecognized volume; never format a running system
    partition from the running OS.
13. **Visible state and errors.** Report format, mount mode, refusal reason,
    unsupported features and flush failure to clients. No silent read-only
    fallback.
14. **No silent repair or zeroing.** Preserve evidence; repair/journal replay
    only through an explicit documented recovery action, with backup where
    possible.
15. **Bounded resources.** Memory, handles, cache, path length, recursion and
    queue depth are bounded; exhaustion returns clean errors.

### 8.2 Format-specific safety profiles

| Format | Ordering and recovery profile | Must refuse write when | Independent check |
| --- | --- | --- | --- |
| FAT12/16/32 | No journal. Write data, flush, then FAT/directory metadata in safe order; keep FAT copies consistent; use FSInfo carefully. An interrupted overwrite can leak clusters. | Dirty/unknown state after failure, malformed geometry, write-protected media, read-only mount request, unsupported feature. | `fsck.fat -n` (dosfstools) and host mount/read-back. |
| exFAT | No base journal. Data then allocation bitmap, FAT and directory entry sets, with explicit flushes; maintain free-space accounting. | Inconsistent bitmap/FAT, corrupt upcase table, malformed entry set, unsupported TexFAT state, read-only media. | `fsck.exfat -n` (exfatprogs) plus Windows/Linux/macOS mounts in disposable VMs. |
| NTFS | `$LogFile` transaction log must be implemented correctly; never reset it or clear dirty state silently. Ordered data/metadata and flush. | Dirty flag, hibernated/Fast Startup volume, pending log replay, unsupported compression/encryption/reparse/attribute, malformed MFT, read-only media. | Windows `chkdsk` in a disposable VM; NTFS-3G/Linux read-only comparison; byte-level unchanged checks on refusal. |
| ext2 | No journal. Data before metadata; `fsck` after unclean shutdown. | Inconsistent superblock/group descriptors, bad inode/block maps, unsupported features, read-only media. | `e2fsck -fn`. |
| ext3/ext4 | JBD/JBD2 transaction writes with correct commit/flush order; checksum updates; never replay on read-only mount. | `needs_recovery`, dirty journal, unsupported incompatible/RO-compatible feature, unknown checksum seed/feature, malformed group descriptors, read-only media. | `e2fsck -fn`; mount/read in disposable Linux VM where needed. |
| NovaFS | Copy-on-write metadata with checksummed nodes, dual superblocks and atomic root switch; explicit flush; test torn writes at every commit point. | Corrupt or mismatched superblocks, unsupported version/feature, checksum failure, bounds failure; mount read-only with diagnosis. | Native `verify`, host byte/checksum checks, QEMU power-loss and remount tests. |
| Btrfs/XFS (conditional) | COW/B-tree generation or log transaction correctness; no writable claim until implemented and tested. | Dirty log, unsupported features/RAID/profile, checksum/transaction mismatch, read-only media. | `btrfs check --readonly`/`btrfs check -n` and `xfs_repair -n` host tools. |
| UDF | Mastered images are immutable; rewritable media needs sparing/VAT/packet-writing semantics; no general journal. | VAT/sparing/partition type unsupported, dirty packet state, write-once media not finalized, malformed descriptors. | udftools check/inspect tools where available; read-back in OS VMs. |

### 8.3 Foreign-volume safety and metadata fidelity

- **Windows interoperability:** NTFS dirty state, Windows hibernation, Fast
  Startup and pending transaction-log replay must be detected before any
  writable mount. Writing a volume Windows left hibernated/fast-started can
  corrupt Windows state even if the NTFS structures look valid.
- **Linux interoperability:** ext4 `needs_recovery`, dirty journals and new
  incompatible features must block writes. Do not run journal replay on a
  read-only mount. Filesystem version/feature checks are a condition of write,
  not a warning that can be clicked away.
- **Unsupported features:** compression, encryption, reflinks, snapshots,
  inline data, verity, casefold, quotas, ACLs and vendor extensions are either
  preserved correctly, exposed as unsupported, or cause read-only/refusal.
  Never silently drop or rewrite metadata.
- **Metadata preservation table:** timestamps, ownership, POSIX permissions,
  Windows ACLs/security descriptors, extended attributes, alternate data
  streams, symbolic links, hard links, sparse extents, compression metadata,
  encryption metadata, case sensitivity and Unicode normalization. Preserve
  within a volume and during same-format copy; on cross-format copy, show what
  will be lost or converted before proceeding. Do not silently flatten to the
  lowest common denominator. Owner policy is D-139 (Q-029).
- **Filename rules:** Unicode names must round-trip; composed/decomposed forms
  and case-insensitive volumes must follow the format's rules. NOVA must not
  silently normalize two distinct names into one or create ambiguous aliases.
- **Ownership mapping:** foreign uid/gid, Windows SIDs and POSIX ACLs are not
  NOVA identities. Per D-127 (Q-017), use an explicit per-volume mount grant,
  preserve supported metadata where practical, report unsupported security
  features, and do not treat foreign identities as NOVA accounts. Cross-format
  metadata behavior is D-139 (Q-029).

## 9. Storage hardware roadmap

### 9.1 Current state and constraints

The only validated path is legacy-IDE ATA PIO on QEMU, with a bounded
read/write/flush capability and static 4 KiB scratch buffers. Per D-144
(Q-034), which amends D-103, the order is ATA hardening, VirtIO block for test
loops, AHCI SATA and NVMe, then USB mass storage through xHCI before desktop
work; optical read comes later. None of these new drivers is implemented yet.
A filesystem cannot be used on hardware NOVA cannot drive; filesystem phases
can use disposable ATA images first, but removable-media, external-drive and
optical claims need their drivers validated first.

### 9.2 Driver requirements

| Device path | Placement and DMA/IRQ | Reset, errors and security | Priority and testing |
| --- | --- | --- | --- |
| ATA PIO (legacy IDE) | Kernel transport; port I/O; polling/IRQ path; no bus-master DMA. | Timeouts, device-not-ready, flush; narrow I/O-port grants; keep as fallback/early boot. | Existing. Extend tests for errors, removal not applicable, flush and partition isolation. |
| AHCI SATA | Kernel block driver behind `BlockDevice`; MMIO BAR, bus-master command list/FIS and PRDT DMA buffers; MSI/MSI-X or INTx; port command issue/completion. | HBA/port reset, command timeout, task-file error recovery, device hot-plug where supported, cache flush (`FLUSH CACHE EXT`), no writes beyond bounded view. DMA ownership explicit; IOMMU required before untrusted drivers. | High priority for real internal SATA drives. QEMU `ich9-ahci`/`q35` AHCI and physical SATA validation on disposable disks. Add before installer hardware claims. |
| NVMe | Kernel block driver; PCIe MMIO BAR, admin and I/O queues, PRP/SGL DMA, MSI-X, namespace discovery, queue-depth limits. | Controller reset/shutdown, timeout, namespace removal, error/completion status, flush, identify namespace, bounded queue memory. Require IOMMU confinement for broader deployment. | High priority for modern internal drives. QEMU NVMe and physical NVMe validation on disposable disks. |
| VirtIO block | Kernel driver behind `BlockDevice`; virtqueue rings in shared DMA pages, interrupt or polling completion, feature negotiation, queue reset. | Reset/device status, used-ring validation, descriptor bounds, timeout, read-only feature, no host-trust assumptions. | Early test/CI speed-up and guest interoperability. QEMU `virtio-blk-pci`/`virtio-blk-device`; useful before AHCI/NVMe completion. |
| USB mass storage | USB core (xHCI-first) owns host/port/transfer rings; mass-storage class (BOT, optionally UAS) sits above it; DMA buffers and event/interrupt handling. | Port reset, disconnect mid-transfer, retry/timeout, remove/reinsert, capacity change, no stale handles, bounded scatter-gather. Hot-plug is a core requirement. | Ahead of desktop work after AHCI/NVMe by D-144 (Q-034); not implemented yet. Needed for real removable exFAT/FAT/NTFS/ext/UDF validation. QEMU `qemu-xhci` + `usb-storage`, physical USB flash/HDD tests. Requires driver-model/IOMMU review for production. |
| Optical drive (SATA ATAPI via AHCI, USB optical) | SCSI/ATAPI packet command layer above AHCI/USB transport; read CD/DVD/Blu-ray sectors, media-change events, capacity/session info, read-only by default. | Media change/removal, tray lock, command timeout, bad-sector errors, read-only enforcement. Packet writing/formatting needs a separate carefully tested write path. | Later; needed for UDF/ISO 9660 claims. QEMU optical image tests plus physical disposable RW media (never important media). |

#### Performance, mapping and IOMMU detail per driver

- **ATA PIO:** polling or IRQ-driven port I/O, no bus-master DMA, no IOMMU dependency for the transfer itself; slowest path (few 100 KiB/s to a few MiB/s class in QEMU/VM, hardware-dependent). Keep for early boot/fallback only; do not promise desktop-class throughput. Security rests on narrow I/O-port and capability checks, not DMA isolation.
- **AHCI:** MMIO BAR mapped uncached by the kernel; command list/FIS/PRDT buffers pinned and owned by the driver; MSI/MSI-X preferred with INTx fallback. Throughput is SATA-class and adequate for internal HDD/SSD; use multiple outstanding commands only after error recovery is solid. An IOMMU (or explicit trusted-driver policy per DEC-05) is required before untrusted/third-party DMA drivers; kernel grants no arbitrary MMIO/DMA to ring-3 clients.
- **NVMe:** MMIO BAR and admin/I/O queue memory mapped by the kernel; PRP/SGL DMA pages pinned with checked queue bounds; MSI-X preferred. Throughput is PCIe-class and needs queue-depth/batching for performance, but start with a small bounded queue for correctness. IOMMU confinement is strongly preferred for production hot-plug and required before untrusted driver services; namespace IDs and LBA ranges must be revalidated after reset/removal.
- **VirtIO block:** virtqueue rings and descriptor buffers are shared guest-physical DMA pages mapped by the kernel; interrupt-driven completion with polling fallback. Throughput is high enough for QEMU test loops; validate descriptor chains and used-ring lengths against queue size before copying. VirtIO assumes a trusted host; IOMMU/VT-d does not protect against a malicious hypervisor. Use for test/CI acceleration, not as physical hardware evidence.
- **USB mass storage:** xHCI event/command/transfer rings and bounce buffers are DMA pages owned by the kernel USB core; MSI-X/INTx event handling. Performance is USB 2/3 class and limited by BOT/UAS queueing and bounce copies; use bulk transfers with bounded retries and no unbounded queue growth. IOMMU is required before an untrusted USB driver service; USB device input is untrusted and must be bounds-checked on every response. Hot-plug and surprise removal are normal events, not exceptions.
- **Optical (SATA/USB ATAPI):** packet commands share the AHCI or USB transport; data moves through the transport's DMA buffers with no separate high-throughput path. Optical reads are latency-bound (seek/media spin-up), so cache only bounded metadata and never assume network-like throughput. Media is removable/untrusted; IOMMU/ownership rules match the underlying transport. Optical writing/packet writing needs its own queue/error model and must remain read-only until separately approved.

### 9.3 Kernel versus user-space boundary

The kernel keeps hardware mechanisms (MMIO mapping, DMA buffer ownership, IRQ
routing, port/queue access, reset, privilege checks) so a ring-3 driver service
cannot access arbitrary physical memory or devices. Device policy, enumeration
and health belong to the ring-3 device manager; filesystem and volume policy
stay in the storage service. After the general driver model and IOMMU
confinement exist, hot-plug controller drivers may move to trusted ring-3
driver services with `.ndrv` updates and restart tests. Until then, boot-critical
block drivers remain kernel mechanisms exposing the common `BlockDevice`
interface. Filesystems must not know which controller supplied the blocks.

### 9.4 Recommended order

1. **H-0:** keep ATA PIO working, add error/flush/isolation tests and a block
   error-injection hook for filesystem crash tests.
2. **H-1:** VirtIO block for fast QEMU test loops, then AHCI SATA for real
   internal drives.
3. **H-2:** NVMe with namespace discovery, queues, reset and flush.
4. **H-3:** USB mass storage after xHCI hub/port/transfer hardening; validate
   disconnect/reconnect, removal and hot-plug.
5. **H-4:** optical read path and media-change handling; optical write/packet
   writing only after a separate approved design.

D-144 (Q-034) amends D-103: USB mass storage is in the pre-desktop storage
programme after AHCI/NVMe and before desktop work. It is not implemented yet.
Do not promise physical support from QEMU evidence alone; removable-media
claims require validated drivers and disposable-media tests.

## 10. Optional storage encryption

### 10.1 Approved baseline and current gap

F-04 already accepts optional system and user-data volume encryption with a
local recovery key shown once, local confirmation, no cloud escrow, recovery
environment unlock, an explicit warning for unencrypted installs and a plain
warning that lost keys mean lost data. No disk encryption is implemented today.
The existing Argon2id account hashes and account recovery keys are not disk
keys. D-140 (Q-030) sets the optional per-partition scope and foreign-volume
compatibility rule, and D-141 (Q-031) sets the key workflow. No key, header,
format or destructive change may be implemented before approval and tests.

### 10.2 Proposed architecture

- **Scope:** per D-140 (Q-030), optional per-partition encryption is chosen at
  install or format for system slots, user-data, removable media, backups and
  recovery data. Per-partition choice matches D-123; do not force encryption
  on every partition or require online accounts. Local recovery keys and
  offline use only. TPM sealing is optional and never required; no TPM
  assumption.
- **Format boundary:** a small versioned NOVA volume header (magic, version,
  cipher suite, salt/KDF parameters, encrypted data key slots, authenticated
  metadata) with sector- or chunk-level authenticated encryption. Keep the
  filesystem format independent where practical so the same encryption layer
  can protect a NovaFS or approved foreign filesystem; clearly state that a
  NOVA-specific header is not readable by Windows/Linux unless a compatible
  standard scheme is chosen. Per D-140, for foreign filesystems shared with
  Windows or Linux, use a compatible standard encryption (for example standard
  NTFS BitLocker/EFS or ext4 fscrypt) only where a reviewed implementation
  exists; otherwise offer NOVA-layer encryption only with an explicit warning
  that the other OS cannot read the volume.
- **Primitives:** use reviewed pure-Rust crates already acceptable to the
  project: Argon2id for passphrase KDF (existing `argon2` 0.5.x policy), an
  AEAD such as XChaCha20-Poly1305 (`chacha20poly1305` 0.11.x) or AES-256-GCM
  with AES-NI acceleration, HKDF for domain-separated subkeys, a CSPRNG for
  keys/nonces and zeroization for key material. Do not design a custom cipher
  or reuse a nonce. Source audit, licence/inventory record and test vectors are
  required before any adoption.
- **Keys and slots:** per D-141 (Q-031), one random 256-bit data key per
  encrypted volume; multiple wrapped key slots for user passphrases and
  recovery keys; each slot has unique salt, KDF parameters and authenticated
  wrapping. System volumes unlock during boot with a passphrase or recovery
  key; data and removable volumes unlock at mount. Changing a passphrase
  rewraps the data key without re-encrypting the volume; changing the data key
  requires verified re-encryption. Recovery keys are random, high-entropy,
  shown once, confirmed saved to a user-chosen offline location, never
  recoverable from NOVA servers, and accepted by the recovery environment. No
  TPM is required. Rotation needs confirmation, a verified backup path and
  power-loss tests.
- **Unlock flow:** offline local unlock at boot for encrypted system volumes
  (before signed system services load) or at mount for data/removable volumes.
  Limit wrong attempts with backoff, never log secrets, zeroize memory after
  use and keep the unlock UI on the trusted input path. The recovery
  environment must unlock with the recovery key without the normal OS.
- **Backups and recovery:** a backup of an encrypted volume is useless without
  its key or recovery key; backup tools must state this and offer verified
  key-slot backup/restore where approved. A header backup cannot recover a
  lost key.
- **Secure erasure limits:** crypto-shredding (destroying all key slots/keys)
  is the realistic erasure method on SSDs and flash with wear levelling, but
  copies, snapshots, backups, remapped sectors and caches may retain data.
  Never promise physical overwrite guarantees for flash or SSDs.
- **Performance and power loss:** measure AEAD throughput (with and without
  hardware acceleration), KDF memory/time costs on the target hardware, boot
  unlock latency and per-I/O overhead. Power loss during header/key-slot
  update must never lose all unlocks: update slots atomically and keep a
  previous valid slot until the new one is verified.
- **No destructive key change:** creating, changing, rotating or removing
  encryption keys requires explicit confirmation, a verified recovery path and
  disposable-disk tests. Never change key metadata on a live volume without a
  backup path and crash tests. Never claim recovery if the key is lost.

## 11. Files application and storage UX

Files is a normal signed ring-3 application using storage IPC; it never parses
filesystems or receives block handles. It should show:

- all mounted volumes with label, stable ID where useful, filesystem type,
  mount point and encryption state;
- capacity and available space using the decimal SI/binary IEC rules in
  [STORAGE-ARCHITECTURE.md](../storage/STORAGE-ARCHITECTURE.md), with metadata
  reserve and quota visible separately;
- mount mode (read-only or read/write) and the concrete reason a volume is
  read-only or not writable (dirty, hibernated, unsupported feature, damaged,
  permission, read-only media);
- filesystem health/check state and last check result, with a request-check
  action where safe;
- safe eject for removable media: flush, unmount, invalidate handles and
  report busy applications before telling the user removal is safe;
- volume label editing where the format supports it and the user has access;
- encryption status and unlock/lock actions for encrypted volumes;
- permissions/mount-grant visibility and access requests;
- unsupported or unrecognized partitions with stable ID, capacity, filesystem
  type only when validated or labelled "unrecognized", an honest refusal
  reason, and no automatic mount or format action; no raw block access in Files
  (D-145, Q-035);
- an on-demand read-only advanced-details view for supported filesystem-specific
  features (alternate data streams, xattrs, ACLs, compression, sparse files,
  links, snapshots, quotas, encryption state); edits only through trusted
  dialogs or administrator storage management, with unsupported or read-only
  features labelled and never silently converted (D-146, Q-036).

Dangerous operations are not placed casually in the file browser. Partitioning,
formatting, filesystem checking/repair, mount-grant administration and
encryption key changes belong in a dedicated storage-management section of
Settings or the installer, with explicit confirmation and role checks. Per
D-142 (Q-032), standard users can view volume details, mount granted volumes,
safely eject their own removable media and edit labels where granted;
administrator elevation is required for partitioning, formatting, check/repair,
granting access to other users and encryption/key changes. Unexpected removal
must fail affected operations, preserve other
volumes, keep the kernel and UI responsive and show a clear "drive removed"
state; reinsertion must not trigger automatic writes.

## 12. Validation and acceptance program

### 12.1 Required acceptance suite per official format

No format is complete because it mounts. The shared suite must cover:

1. Recognition of real and synthetic images and rejection of wrong/empty media.
2. Mount read-only and read/write with visible mode and refusal reasons.
3. Read known files, metadata, directories, offsets and EOF.
4. Create, write, append, modify and truncate.
5. Rename and atomic replacement semantics.
6. Delete files and empty/non-empty directories with correct errors.
7. Directory creation, enumeration and deletion, including large directories.
8. Metadata read/write/preservation and permission enforcement.
9. Unicode names (multiple scripts, composed/decomposed, case behavior,
   invalid encodings, name-length boundaries).
10. Large files (beyond 4 GiB where the format/harness supports) and 64-bit
    offsets.
11. Flush and durability behavior.
12. Unmount and remount.
13. Reboot persistence in QEMU on a disposable disk.
14. Out-of-space and quota failures without metadata corruption.
15. Device I/O failure at each commit point.
16. Interrupted operations and simulated power loss/torn writes.
17. Corruption detection and clear errors.
18. Recovery behavior or safe read-only fallback without silent repair.
19. Cross-volume and cross-partition isolation with canary data.
20. Permission and mount-grant enforcement, denial and revocation.
21. Independent host filesystem verification and read-back.
22. Feature-refusal tests (dirty, hibernated, Fast Startup, unsupported
    features, read-only media, malformed metadata).
23. Fuzzing and property-based tests for parsers and arithmetic.
24. Formatting tests with options, confirmation, cancel and failure paths.
25. Image creation/inspection and large directory stress where practical.

### 12.2 Independent verification tools

These are host-side test oracles, never NOVA runtime dependencies and never
packaged into the OS image:

| Format | Independent check |
| --- | --- |
| FAT12/16/32 | `fsck.fat -n`/`dosfstools`, host mount/read-back. |
| exFAT | `fsck.exfat -n` (exfatprogs), Windows/Linux/macOS disposable image mounts. |
| NTFS | Windows `chkdsk` in a disposable Windows VM; NTFS-3G/Linux read-only comparison. |
| ext2/3/4 | `e2fsck -fn`, disposable Linux mount/read-back. |
| NovaFS | Native codec/verify tool, byte/checksum comparison, QEMU power-loss and remount tests. |
| UDF | `udftools` inspect/check tools where available, Linux/Windows/macOS read-back. |
| Btrfs/XFS (if ever pursued) | `btrfs check --readonly`/`-n`, `xfs_repair -n`, Linux read-back. |
| ISO 9660 (read compatibility) | `isoinfo`/image tools or host mount; never claimed writable. |

### 12.3 Test environment rules

Use QEMU/OVMF and disposable disk images only. Never use the owner's real
Windows or Linux installation as a writable test target. Every QEMU report
must include the tested image/ISO hash, source commit, disk fixture provenance
and exact acceptance scenario. Distinguish product defects, harness defects and
environment limits. Report each command as PASS, FAIL or NOT RUN; never turn a
NOT RUN into a pass. Do not weaken checks or markers to obtain green results.

## 13. Implementation phases and gates

All new policy answers Q-014 to Q-036 are recorded as D-124 to D-146. The
desktop shell stays out of scope. FS-1 close-out (2026-12-21, local tree):
volume identity and collision policy, bounded path/name and streaming I/O,
cache budgets, mounted/unmounted enumeration, safe/forced unmount dirty-state
policy, format-registry seam and installer partition-protocol design are
implemented or documented as required. Runtime per-user permission
enforcement is implemented through kernel-managed process principals and
additive syscalls 48-51 (section 6.4); the installer partition-plan applier
remains a design only. FS-2 has its first bounded library stage (exFAT boot validation and bounded root-directory reader/writer, host-tested, registry disabled); its runtime service, QEMU, format and recovery work is not started. Each runtime phase still needs its own design review, owner-approved scope, host tests and QEMU evidence; no runtime feature is implemented by these decisions.

| Phase | Work | Exit gate |
| --- | --- | --- |
| FS-0 | Owner decisions complete for this assessment: F-01/F-02/D-096 amended (D-124/D-136); layout D-137; partition-table/resize D-138; metadata D-139; encryption scope D-140 and keys D-141; storage permissions D-142; removable media D-143; hardware order D-144 amending D-103; unknown-format display D-145; Files details D-146; desktop policy Q-018 to Q-025 recorded as D-128 to D-135. | Decisions recorded; no code capability claimed. |
| FS-1 | Storage-service foundation: volume IDs, mount records/modes, mount grants, per-user enforcement, bounded name/path/directory/IPC improvements, streaming, cache budget, safe unmount, error classes, volume enumeration, format-registry seam, partition-table/installer protocol design. | Host policy/limit tests; existing QEMU scenarios pass with no regression; measured memory budget; no new foreign format enabled. |
| FS-2 | exFAT full track: recognize, validate, read-only, ordered read/write, full names/Unicode, large files, format, recovery, tests with `hadris-fat` or `exfat-slim` after source audit. In progress: first stage is the host-tested bounded library (boot validation, root lookup/list/read, contiguous create; [EXFAT-DESIGN.md](EXFAT-DESIGN.md)); service mount, QEMU, subdirectories, multi-run writes, full Unicode, large files, format and recovery remain. | All acceptance suite items pass; `fsck.exfat` agreement; QEMU disposable-disk and power-loss tests; no auto-write on detection. |
| FS-3 | NTFS full track: read-only first, then guarded clean external-volume writes and format; dirty/hibernated/Fast Startup refusal; MFT/attributes/ADS/reparse/compression/encryption policy; Windows `chkdsk` and Linux comparison. | Required capability levels and refusal tests pass; no automatic write to internal Windows volumes; owner accepts feature matrix. |
| FS-4 | ext2/ext3/ext4 shared track: read-only, feature allowlist, JBD/JBD2 and checksum gates, full write and format, POSIX metadata/ACLs/xattrs, `e2fsck -fn` and Linux round-trip tests. | Acceptance suite passes per variant; dirty-journal refusal; no read-only journal replay; no writes to internal Linux system volumes without explicit action. |
| FS-5 | NovaFS maturity: scalable layout beyond 16 MiB/128 KiB, large directories, full names/Unicode, permissions, quotas, crash/power-loss tests, check tool, encryption hooks, namespace service. | Independent review and tests; no regression; can serve as the native default without forcing it on other partitions. |
| FS-6 | Additional formats: finish FAT12/16/32 full writer/format gaps; UDF optical/removable after optical driver; conditional Btrfs/XFS only if owner approves after a validated RW/format implementation exists; ISO 9660 read compatibility if approved. | Every advertised format passes full acceptance; conditional formats remain clearly non-official until approved. |
| FS-7 | Installer integration: per-partition filesystem choice, partition creation/deletion/resize policy, GPT validation, format options, guided/advanced layouts, confirmation, boot split/early loader installation, verification. | Disposable-disk installs with multiple filesystems and per-partition choices; reboot and persistence; cancellation/failure honesty; no forced formatting. |
| FS-8 | Files and Settings integration: volume/type/mode/capacity/health/encryption display, refusal reasons, safe eject, check/format/partition admin flows, mount grants and labels. | UI exercises only storage IPC; permission and error tests; no filesystem parsing in apps. |
| FS-9 | Broad storage validation: all official formats, malformed/fuzz corpora, large files/directories, full disks, power loss, concurrent access, cross-volume operations, independent host verification, reboot persistence. | No open acceptance failure for advertised capabilities; honest evidence index; physical hardware separately validated. |
| H-0..H-4 | Hardware track from section 9: ATA hardening, VirtIO block/AHCI, NVMe, USB mass storage, optical; common `BlockDevice`; tests on disposable media. | Driver error/reset/hot-plug tests pass; USB/optical become prerequisites before corresponding hardware claims. |
| E-0..E-3 | Encryption track after D-140/D-141 (Q-030/Q-031): format/key-slot design, reviewed primitives, host test vectors, disposable-disk encryption/unlock/recovery, boot unlock and recovery environment, rotation/key-loss tests. | No data-loss path without verified recovery; wrong-key/corruption/power-loss tests; owner approval before any destructive key operation. |

Dependencies: FS-2 can begin after FS-1 and the library audit; NTFS/ext follow
in order because of higher complexity; installer and early-loader work can be
designed in parallel but cannot ship filesystem choices before the storage
engine and boot tests exist. Hardware H-1/H-2 are needed before broad
internal-drive installer claims; H-3 is needed before real removable-media
claims; H-4 before UDF/ISO 9660 optical claims.

## 14. Work that can proceed while owner questions are open

Safe preparation without changing runtime behavior or approving a format:

- Audit candidate crate sources, licences, unsafe blocks, APIs and
  dependencies; record findings without adding dependencies.
- Build host-only malformed-image and arithmetic test vectors in Rust
  `devtools/` when assigned; do not touch real disks.
- Inspect and refine the storage protocol, mount-record fields, error classes
  and handle-generation tests; prepare design drafts for FS-1.
- Audit the installer's block-capability scope and partition-planning data
  model; write design notes, not destructive code.
- Measure the current kernel/service images and memory baseline; document
  before/after targets.
- Draft boot-chain and early-loader test plans for disposable images.
- Review encryption format/key-slot design and collect test vectors without
  implementing key management.
- Keep documentation links, indices and decisions synchronized; record each
  owner answer when it arrives.

Do not treat any policy answer as implemented runtime behavior. exFAT, NTFS,
ext, UDF, Btrfs, XFS, encryption, formatting of existing partitions, new block
drivers, boot-chain changes and the desktop shell still need their own design,
implementation and validation phases.

## 15. Owner decisions and limits

The full question text, options and consequences for Q-014 to Q-036 are owned
by
[ARCHITECTURE-EXPANSION-ASSESSMENT.md](../development/ARCHITECTURE-EXPANSION-ASSESSMENT.md).
The open-question table in
[NOVA-OS-PROJECT-DECISIONS.md](../development/NOVA-OS-PROJECT-DECISIONS.md)
tracks status only. All new questions Q-014 to Q-036 are resolved as D-124 to
D-146; Q-033 to Q-036 were asked together per owner request. No framework
question from this assessment remains open; runtime implementation and test
gates remain.

Current limits after the 2026-12-28 FS-2 first stage: exFAT has a bounded
host-tested library reader/writer but no runtime mount, is disabled in the
registry and makes no full FS-2 claim; other foreign filesystems have no
implementation. F-01 is amended by
D-124 but the fixed installer layout and runtime are unchanged; FAT12/FAT16
remain read-only and FAT32/NovaFS remain bounded; the storage service mounts
writable FAT32 automatically when the block handle is writable. Opcode 22
keeps mounted volume slots and tombstones and appends non-slot partitions up
to five entries; opcode 23 paginates all validated partitions with distinct
detection, validation, support, mount, refusal and duplicate-ID states;
opcode 24 provides single-use directory continuation; opcode 25 reports
measured stack, table, cache and peak usage. FAT32 is not journaled and an
interrupted in-place metadata update can leave recoverable-by-inspection
inconsistency; NovaFS host fault sweeps preserve the previous or complete new
generation. Per-user mount grants are enforced at runtime from
kernel-delivered caller identity; accounts binds, revokes and authorizes
caller identity, and storage reaps dead-owner handles at request dispatch.
There is no general VFS, disk encryption, AHCI/NVMe/USB/optical driver or
separate recovery environment. The installer partition protocol is a design
only; no partition-plan applier or partition-scoped block capability exists
yet.

[Back to top](#nova-os-filesystem-and-storage-expansion-plan)
