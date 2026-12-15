# Changelog

<!-- markdownlint-disable MD024 -->

This is a rolling changelog. It describes the latest meaningful project state.
When a new meaningful update replaces this one, the older entry can be
overwritten. Git commits, pull requests and tags keep the historical record; a
date is not used as a cumulative release history.

## Kernel v1 closeout (2026-12-15)

### Added

- Duplicate IRQ vector claims are rejected before any IDT gate or I/O APIC
  route is changed, with a QEMU regression marker in every boot entry.
- `AGENTS.md`, the AI-assisted engineering policy, repository-structure and
  Dev Container evaluations, and the ISO artifact-management policy.
- Candidate manifests and boot evidence record `source_commit` and
  `source_dirty`; `promote-known-good` requires a clean matching `HEAD`.
- Markdown lint configuration and a CI Markdown lint step.

### Changed

- Keyboard initialization now restores the saved controller configuration when
  post-configuration setup fails, and early-failure cleanup is documented as
  best effort.
- Stale comments in process, loader, keyboard and FAT mount code were corrected.
- README icon alignment, status/readiness/testing/hardware/roadmap documents
  and documentation links were reconciled with the closeout evidence.

### Validation

- **Host-tested:** 957 workspace tests; host, freestanding and block-test
  Clippy; formatting; `nova verify`; Markdown lint (87 files); relative-link
  check (87 files, 0 broken); language summary.
- **QEMU-tested:** clean six-entry suite for candidate ISO (exact hash in the manifest) built
  from `74d425a`; at least six timer preemptions per entry (exact counts vary per run; see boot evidence), two DF=1
  `SYS_WRITE` outputs, keyboard and logging evidence, duplicate-vector-claim
  regression and FAT mount checks.
- **CI-verified:** GitHub Actions run `49598813360` (run 179) at `c123799`
  passed all six jobs.
- **Physically hardware-tested:** none.
- **Artifacts:** clean candidate 21,137,408 bytes, SHA-256
  exact SHA-256 in `build/candidate/nova-os-uefi-candidate.json`,
  unpromoted; known-good unchanged at 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.

## Kernel v1 integration baseline (CI-verified)

### Added

- Concurrent ring-3 timer preemption in `kernel/src/user_sched.rs` (new):
  two independent processes with separate CR3 roots execute `SYS_GETPID`,
  `SYS_ADD` and `SYS_EXIT` concurrently. The timer saves and restores a 22-word
  interrupt frame, switches address spaces and round-robins; task exit or a
  contained fault ends one task, resumes the next or restores the kernel root
  and boot context, and collects exit codes. Both user programs set DF in ring 3
  and call `SYS_WRITE` on a 17-byte string before clearing DF; the final local
  six-entry QEMU suite reports 74 to 90 timer preemptions per entry (normal 74),
  exit codes 24 and 25 (PID+10), kernel root active, all process frames
  reclaimed and two `[USER] DF=1 test` outputs.
- Read-only FAT mount boundary in `crates/filesystem/src/fat/mount.rs` (new):
  `ReadOnlyFatMount<D>` validates its own `PartitionView`, owns the validated
  `FatVolume`, and exposes `open_path`, `open_path_utf16`, `read`, `close`,
  `file_offset`, `file_size`, `open_file_count` and a fixed table of
  `MAX_OPEN_FILES = 8` generation-checked `FileHandle` values. Root and
  directory targets, malformed paths, bad chains and stale handles are
  rejected; failed reads leave offsets unchanged and EOF returns zero. The
  block-test kernel mounts FAT12, FAT16 and FAT32 and the harness verifies
  two-call, empty long-name, interleaved, failure, table-full and
  stale-handle results against independent expectations.
- PS/2 keyboard driver in `kernel/src/drivers/keyboard.rs` (new) using the
  tested `nova-input` scan-code set 1 decoder, modifier tracking and bounded
  `KeyQueue`. It initializes the i8042 controller, claims vector `0x61` with a
  dedicated IDT stub and IRQ registry entry, routes ISA IRQ1 through I/O APIC
  GSI1 and drains bounded bytes in the handler. The self-test runs near the end
  of boot, skips cleanly without injected input (2-second first-byte window),
  and teardown disables the keyboard port and restores the saved configuration
  with IRQ1 cleared. The QEMU harness injects `a`, `b` and `shift-x` through
  the monitor after `[INPUT] PS/2 keyboard ready.`; the kernel decodes eight
  IRQ-driven events in order with zero unsupported bytes, zero overflows and
  released modifiers in all six entries.
- Kernel logging sink in `kernel/src/logging.rs` (new) over `nova-logging`:
  a COM1 `Sink`, a bounded inline `LogBuffer<160>` and an INFO level filter.
  Boot emits `[INFO] [BOOT] Kernel diagnostics channel active.` and filters a
  DEBUG record; QEMU reports `[LOG] Kernel logging core active: emitted=1 filtered=1.`
- New QEMU harness checks and markers in `core/boot_markers.json` and
  `core/test_boot.py` for concurrent preemption, keyboard injection and
  decoding, logging records and FAT mount results. The concurrent check
  independently parses both process creation PIDs (entries `0x6003a00000` and
  `0x6003b00000`), requires at least six preemptions, checks exit codes equal
  PID+10 and requires exactly two DF=1 `SYS_WRITE` outputs. The normal kernel
  still emits no storage markers.

### Changed

- Execution and syscall hardening: `SYS_ADD` now uses checked addition and
  rejects overflow and error-range results; syscall invocation preserves
  required registers; user entry uses a `global_asm!` trampoline; only
  contained user-fault vectors are classified as user faults while NMI,
  double-fault and machine-check remain fatal. `AddressSpace` rejects empty
  roots, intermediate USER/WRITABLE entries and LA57, requires shared
  kernel/HHDM/APIC root mappings, clones the supervisor-only APIC MMIO root
  entry for end-of-interrupt writes, attempts every frame release and
  invalidates the TLB. IDT gate operations are bounds-checked, scheduler slices
  are a bounds-guarded fixed atomic array, and PIDs stay below the syscall
  error range.
- Kernel heap synchronization and validation: interrupt-safe atomic guard and
  closure access, duplicate initialization rejection and no aliasing mutable
  static reference in `kernel/src/heap.rs`; marker-bitmap, size-mismatch and
  range-overflow checks in `crates/memory/src/heap.rs`.
- Independent-review hardening: the syscall entry stub clears DF (`cld`) before
  Rust and both concurrent processes exercise DF=1 `SYS_WRITE`; `preempt`
  reads and checks saved CS RPL 3 before reading SS and requires both CS and SS
  RPL 3; `process::destroy` clears the static address-space
  slot before destroying and `user_sched::run` attempts cleanup of both
  processes; `map_new_page` checks USER/WRITABLE on existing intermediate
  entries; keyboard release bounds-checks the I/O APIC index and controller
  reads drain auxiliary bytes; the ATA mount prints measured read counts. CI
  lints the freestanding block-test kernel feature.
- `FileReader::skip` supports the mount boundary; existing path, directory,
  file, table, partition, GPT and ATA behavior is preserved.
- Documentation and tests now describe the FAT mount boundary, concurrent user
  execution, heap locking, keyboard input, logging sink and the remaining
  limitations; the known-good ISO is unchanged.

### Validation

- **Host-tested:** `nova-filesystem` 121, `nova-input` 30, `nova-logging` 23,
  `nova-memory` 251, `nova-syscall` 12, `nova-process` 20; full workspace 957
  tests passed. Host/freestanding Clippy, block-test-feature Clippy, formatting,
  `nova verify` and the language summary check passed locally and in CI for
  commit `2d5f922`.
- **QEMU-tested (local candidate ISO):** on 2026-12-15 the final six-entry
  `boot-test --all --timeout 150` suite passed for ISO `5a7e7c95...` with all
  six entries (`QEMU BOOT TEST PASSED` in each, `CONSOLIDATED BOOT SUITE
  PASSED`), 74 to 90 timer preemptions per entry (normal 74), two
  `[USER] DF=1 test` outputs, keyboard IRQ decoding in all six entries, logging
  evidence, and block FAT12/FAT16/FAT32 mount reads, failure/table-full/stale
  checks and an unchanged disposable image hash.
- **CI-verified:** GitHub Actions workflow `NOVA OS Validation` run
  `49580153245` (run 177) at `2d5f92233f7c537217d8d2e14afa5db7c8901f87`
  completed successfully. All six jobs passed: Host checks (Windows, Linux,
  macOS), Consolidated QEMU boot validation (Windows, Linux) and advisory
  FreeBSD tooling. The final independent audit found no critical/high findings.
- **Physically hardware-tested:** none. Physical validation remains outstanding;
  see the [hardware validation checklist](documentation/hardware/HARDWARE-VALIDATION-CHECKLIST.md).
- **Candidate and known-good ISOs:** the local candidate ISO is 21,104,640
  bytes, SHA-256
  `5a7e7c95ed6970ec4360ed6bfc91162c9c449685c3c8e619003029dfe2b64539`, built
  from Kernel v1 source `3e29367` and not promoted. The known-good ISO remains
  18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`,
  unchanged.
- Limits: QEMU only, no physical-hardware validation; FPU/SIMD state is not
  context-switched; one processor with no SMP or IOMMU; no general VFS, file
  syscalls, writable filesystem or disk-backed ELF loading; keyboard support is
  PS/2 scan-code set 1 only (a boot self-test that releases its IRQ route);
  existing boot diagnostics remain direct serial writes.

## Read-only FAT path resolution

### Added

- `resolve_path`, `resolve_path_utf16`, `open_file_path` and
  `open_file_path_utf16` in `nova_filesystem::fat::path` for FAT12, FAT16 and
  FAT32. Paths are absolute with `/` as the only separator; repeated and
  trailing separators are ignored, empty and relative paths are rejected, and
  `.`/`..` traversal is rejected. Limits are `MAX_PATH_LENGTH` = 1024 input
  units, `MAX_COMPONENTS` = 32 and `MAX_COMPONENT_UNITS` = 255 UTF-16 units,
  checked before any directory read.
- `ResolvedPath` and typed `PathError`/`PathSyntaxError` values distinguish
  invalid paths, overlong paths and components, missing entries, traversal
  through regular files, opening directories or root, directory chain and
  read errors, and file chain errors.
- A crate-private early-stop directory visitor lets lookup stop at the first
  matching entry without reading later directory sectors. It reuses the
  existing parser, validation, chain checks and partition view.
- `open_file_path*` calls `FatTable::open_file` only after a regular file
  resolves, preserving whole-chain validation before data reads, exact
  declared size, extra-cluster policy and partition bounds. Failed lookups
  never read file-content sectors.

### Changed

- Long names compare as validated UTF-16 code units with ASCII-only `A` to `Z`
  folding; surrogate pairs compare exactly. Short names use ASCII-only folding
  of the validated 8.3 base and extension, and high OEM bytes are not mapped to
  Unicode. No Unicode normalization, full case folding or locale rules are
  claimed. Entries match by long or short name; the first match in directory
  order wins.
- The block-test kernel resolves six successful paths and seven failed paths
  per FAT variant through the new API, opens successful files through
  `open_file_path`, and prints resolved short names, sizes, chain lengths,
  read counts, checksums and head bytes or stable failure reasons.
- The Python harness adds nested directories and files, a bad root directory
  and long-name fixtures to all three disposable FAT variants, checks every
  path result against independently defined content and leaves all existing
  checks and the unchanged image hash check intact.

### Validation

- 14 new path tests; 107 `nova-filesystem` tests and 879 workspace tests pass.
  Local `boot-test --all` passed all six entries with a temporary external
  QEMU memory adjustment; the committed harness is unchanged. The disposable
  image SHA-256 was unchanged (`eaf2e7aa...`). GitHub Actions run
  `49450221718` at `c7b9e1d` and `49450948389` at `3291643` (QEMU fixture commit)
  each passed all six jobs. Candidate ISO: 20,078,592 bytes, SHA-256
  `138c19196dc6b5ef0d382b87a7a937933df6c070458b0b6fb5a137c0aa0fb87e`. It was
  not promoted; the known-good ISO is unchanged. No mount, VFS, file
  descriptor table, permissions model, application interface or write path
  exists.

## Read-only FAT file reading

### Added

- `FileReader`, `FileError` and `FatTable::open_file` in
  `nova_filesystem::fat::file` for FAT12, FAT16 and FAT32. Opening a regular
  file validates the complete cluster chain before any data sector is read.
  The reader streams the declared size through caller-owned buffers with one
  bounded sector buffer and never exposes bytes past the declared size.
- Extra allocated clusters are validated at open time but never read. Empty
  files with cluster zero open without reads; empty files with a valid
  allocated chain are accepted after chain validation. Directory entries,
  short chains, free, reserved, bad, invalid-next and cyclic chains are
  rejected before data reads.

### Changed

- The block-test kernel opens five new root file fixtures per FAT variant,
  streams their content, prints size, chain length, bytes read, FNV-1a
  checksum and head bytes, and rejects one malformed chain with `bad-cluster`.
- The Python harness compares each result with independent expected content
  for a small file, a multi-cluster file, a fragmented file with an extra
  cluster, a partial final sector and an empty file.

### Validation

- 93 `nova-filesystem` tests and 865 workspace tests pass. Local
  `boot-test --all` passed all six entries; the disposable image SHA-256 was
  unchanged. GitHub Actions run `49444770796` at `c1528f6` passed all six
  jobs. Candidate ISO: 19,838,976 bytes, SHA-256
  `a18ba9ce7ef1c52898058d12e0ca0037e9c6b9de924025afe2369720461105e9`. The
  known-good ISO is unchanged. No mount, VFS, path resolution or write exists.

## FAT directory metadata validation

### Fixed

- Reserved long-name ordinal bits 5 and 7 are rejected with
  `LongNameError::ReservedOrdinalBits` before the ordinal is masked. The check
  applies to the first and every later long-name slot.
- Short 8.3 names are validated. Empty base names, leading, embedded or
  non-trailing padding spaces, forbidden characters, misplaced dots and dot
  names without the directory attribute now return typed
  `DirectoryEntryError` values. ASCII letters, digits, the allowed symbol set,
  OEM bytes and the `0x05` first-byte escape remain valid.

### Validation

- 77 `nova-filesystem` tests and 849 workspace tests pass. Local
  `boot-test --all` passed all six entries. CI results are recorded in
  `PROJECT-STATUS.md` after the push.

## Read-only FAT long filenames

### Added

- Bounded long-filename reconstruction in `nova_filesystem::fat::directory`
  for FAT12, FAT16 and FAT32, including sequences that cross a sector
  boundary.
- `LongName<'a>`, `DirectorySlot<'a>`, `LongNameError`, `long_name_checksum`
  and `MAX_LONG_NAME_UNITS` in `nova-filesystem`.
- `enumerate_root_directory_with_long_names` and
  `enumerate_cluster_directory_with_long_names`. The existing short-name
  methods keep their signatures.

### Changed

- Long-name slots are validated and reconstructed instead of skipped. The
  parser checks ordinals, the last-entry flag, descending order, completeness,
  the short-entry checksum, the attribute, type and cluster fields, UTF-16
  surrogate structure, termination and padding. A malformed or orphaned
  sequence returns `DirectoryError::LongName` with the start slot and the
  failing slot.
- Names are capped at 255 UTF-16 code units and returned as borrowed units
  without decoding, truncation or replacement. The callback copy per entry is
  avoided.
- A directory entry other than `.` or `..` must have a first cluster. The root
  `..` reference with cluster zero remains valid.
- The QEMU fixture contains one-entry, two-entry, three-entry, cross-sector
  and surrogate-pair names, plus one expected malformed sequence per FAT
  variant. The block entry now prints every long-name code unit.

### Validation

- `cargo test -p nova-filesystem`: 65 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 837 passed, 0 failed, in 44
  suites.
- Host and freestanding Clippy with `-D warnings`: pass.
- Local `nova boot-test --all`: all six entries passed. The block log reports
  the expected short names, long-name code units, summaries and malformed
  rejections, and the disposable image SHA-256 was unchanged.
- Candidate ISO: 19,709,952 bytes, SHA-256
  `704ccd688bbace566199c3579a39d31a8dccf4b2b68a1cd5cb2da10750a2fc52`. It was
  not promoted. The known-good ISO remains at 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- ISO staging and final allowlist checks passed: branding, badge and
  documentation assets remain absent from the ISO.
- GitHub Actions run `49432990430` at `c0f2969` passed all six jobs: Ubuntu,
  Windows and macOS host checks, both QEMU jobs and the advisory FreeBSD check.
  Physical hardware is not verified. File-content access, mounting, FAT copy
  repair and writes do not exist.

## Read-only FAT directory enumeration

### Added

- `nova_filesystem::fat::directory`, a `no_std`, allocation-free, read-only
  directory layer over the validated `FatTable`. It enumerates fixed FAT12 and
  FAT16 roots, FAT32 root chains and subdirectory chains through a callback.
- `ShortName`, `DirectoryEntry`, `DirectorySummary`, `DirectoryEntryError` and
  `DirectoryError` values. Short names are returned as OEM bytes with trailing
  padding removed; the `0x05` escape becomes `0xE5`.
- Root and subdirectory entries for FAT12, FAT16 and FAT32 in the disposable
  QEMU fixture. The harness checks every name, attribute, first cluster, size
  and summary against independent expected tables.

### Changed

- Directory enumeration stops at `0x00`, skips deleted, long-name and
  volume-label slots, and reports `.` and `..` as short entries. Long names are
  not reconstructed.
- Fixed roots and cluster data are bounded by the validated volume and the
  partition view. A directory chain is validated before its data is read, and
  every read goes through a fresh `BlockReader`.
- First clusters, directory sizes and reserved attributes are checked. A
  malformed slot returns a specific `DirectoryError::Entry`; a malformed chain
  returns `DirectoryError::Chain`.
- The block entry now reports root and subdirectory enumeration results after
  the existing table and chain results. The normal, exception and page-fault
  kernels still contain no FAT code.

### Validation

- `cargo test -p nova-filesystem`: 31 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 803 passed, 0 failed, in 44
  suites.
- Host and freestanding Clippy with `-D warnings`: pass.
- Local `nova boot-test --all`: all six entries passed. The block log reports
  the expected root and subdirectory entries and summaries, and the disposable
  image SHA-256 was unchanged.
- Candidate ISO: 19,605,504 bytes, SHA-256
  `3f56b32f091c8bdfea880d7e6552bc2f95f594940eaeb0263d2a105439bc50ad`. It was
  not promoted. The known-good ISO remains at 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- The implementation commit is `caf0f38`. GitHub Actions run `49422208704` at
  `880e0f8` passed all six jobs: Ubuntu, Windows and macOS host checks, both
  QEMU jobs and the advisory FreeBSD check. Physical hardware is not verified.
  File-content access, mounting, FAT copy repair and writes do not exist.

## Read-only FAT table and cluster-chain validation

### Added

- `nova_filesystem::fat`, a `no_std`, allocation-free, read-only FAT12, FAT16
  and FAT32 table layer. It decodes packed FAT12 entries across sector
  boundaries, FAT16 little-endian entries and FAT32 low-28-bit entries.
- `FatTable`, `Cluster`, `FatEntry`, `FatEntryKind`, `ChainSummary` and typed
  `FatTableError`, `FatEntryError`, `ClusterError` and `ChainError` values. The
  validated entry, cluster and chain fields are private.
- `FatTable::validate_chain`, which reads one entry at a time and never takes
  more steps than the validated data-cluster count. End-of-chain is a normal
  summary; free, reserved, bad, invalid-next, wrong-volume, transport and
  traversal-limit failures are distinct errors.
- 23 `nova-filesystem` host tests covering FAT12 even/odd and sector-crossing
  entries, FAT16 and FAT32 boundaries, low-28-bit masking, active-copy
  selection, marker classes, exact reads, valid chains and malformed chains.
- Deterministic FAT tables in the disposable QEMU FAT12, FAT16 and FAT32
  partitions, plus harness checks for every selected table, reported entry and
  chain result.

### Changed

- The deterministic copy policy is copy 0 for FAT12, FAT16 and mirrored FAT32,
  and the validated active FAT when FAT32 mirroring is disabled. Copies are
  never compared, synchronized or repaired.
- The FAT32 QEMU fixture disables mirroring, selects active FAT 1 and makes
  copy 0 differ. The block test reports `active FAT=1` and selected copy 1.
- The block test now reports table, entry and bounded-chain results after the
  existing metadata checks. The normal, exception and page-fault kernels still
  contain no FAT code and no `[FAT]` output.
- Documentation now separates FAT metadata validation in `nova-storage` from
  table and chain validation in `nova-filesystem`.

### Validation

- `cargo test -p nova-filesystem`: 23 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 795 passed, 0 failed.
- Local `nova boot-test --all`: all six entries passed. The block log reports
  selected copy 0 for FAT12 and FAT16 and selected copy 1 for FAT32, with
  expected entries and chains, including a traversal-limit failure. The
  disposable image SHA-256 was unchanged.
- Candidate ISO: 7,563,264 bytes, SHA-256
  `afd3cfceb0d36c488f2b416e411d59c081c2c24414053ad68d278784bb72ec6b`. It was
  not promoted. The known-good ISO remains at 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- GitHub Actions run `49395599140` at `8a33bae` passed all six jobs: Ubuntu,
  Windows and macOS host checks, both QEMU jobs and the advisory FreeBSD check.
  Physical hardware is not verified. Directory access, file access, mounting,
  FAT copy repair and writes do not exist.

## Phase 5 - read-only FAT12, FAT16 and FAT32 validation

### Added

- `nova_storage::fat::validate`, a `no_std`, allocation-free read-only
  validator for one FAT12, FAT16 or FAT32 volume through a parser-validated
  `PartitionView`. It reads the boot sector and, when declared, the FAT32
  FSInfo and backup boot sector. It reads no FAT table.
- `FatVolume` with private fields and read-only getters, and `FatError` with
  specific structural errors plus `FatReadError` region, relative-LBA and
  absolute-LBA transport detail.
- A 40 MiB disposable QEMU GPT image with `NOVA-FAT12`, `NOVA-FAT16` and
  `NOVA-FAT32` partitions. The block test validates all three volumes and the
  harness checks every reported geometry field against an independent table.

### Changed

- The block-test kernel reuses one read-only disk through a borrowed wrapper,
  one bounded partition view at a time, and validates the FAT entries after
  the existing GPT, range and `NOVA-DATA` checks.
- The GPT fixture grows from 2,048 to 81,920 sectors and from two to five
  partitions. The existing `NOVA-BOOT` and `NOVA-DATA` payloads and checksums
  are unchanged.
- The build forbids `[FAT]` in the normal, exception and page-fault kernels.
  The boot harness rejects the prefix outside the block entry.

### Validation

- `cargo test -p nova-storage`: 159 passed (13 block, 43 GPT, 21 partition, 12
  generic range, 67 FAT, plus 3 compile-fail doctests).
- `cargo test --workspace --exclude nova-kernel`: 772 passed, 0 failed.
- Local `nova boot-test --all`: all six entries passed. The block log reports
  FAT12 with 47 clusters, FAT16 with 4,096 clusters and FAT32 with 65,525
  clusters. The disposable image SHA-256 was unchanged.
- Candidate ISO: 7,528,448 bytes, SHA-256
  `b69d2f723af001b3b6b35403ba62e24608db1eff7cf5ab3b6198a2d55743e615`. It was
  not promoted over the known-good ISO.
- GitHub Actions run `49385055055` at `b4c73bc` passed all six jobs: Ubuntu,
  Windows and macOS host checks, both QEMU jobs and the advisory FreeBSD check.
  Physical hardware is not verified. FAT-table reads, directory access, file
  access, mounting and writes do not exist.

## Phase 4 item 4 - storage trust-boundary hardening

### Added

- `nova_storage::range::BlockRange`, a `no_std` bounded read-only range for any
  contiguous device area. It accepts LBA 0 and LBA 2 and makes no GPT claim, so
  it can be used for the protective MBR or the entry array but cannot become a
  partition view. 12 range tests.
- Two `[PARTITION]` block-test markers that read LBA 2 through a generic range
  and name it as GPT metadata.

### Changed

- `gpt::parse` no longer takes a visitor. It fills a caller-owned
  `PartitionList` of at most 128 entries and clears it first, so every error
  leaves an empty list. A partial partition set can no longer be published or
  mistaken for a valid one.
- `PartitionEntry` fields are private. Read-only getters expose the index,
  GUIDs, range, block count, attributes and name, and only the parser builds
  the type. A `compile_fail` doctest proves that a caller cannot fabricate a
  partition.
- `PartitionView::from_range` was removed. `PartitionView::new(device, &entry)`
  is the only constructor and it accepts only a parser-produced entry.
- `PartitionReadError<E>` is now the shared bounded-range read error type.
- `GptError::BothCopiesFailed { primary, backup }` keeps both read failures,
  both LBAs and both transport errors. `GptError::EntryArrayChanged` reports an
  entry array that returned different bytes while it was being collected.
- `CopyStatus` reports `PrimaryOnly { backup }` and `BackupOnly { primary }`
  with `CopyDefect::Invalid` or `CopyDefect::Unreadable`.
- Entry extension bytes above 128 are covered by the array CRC and never
  interpreted. An unused entry must be zero across its whole declared size.
- The kernel keeps its validated partition set in one static `PartitionList` in
  `.bss`, not on the 32 KiB kernel stack.

### Validation

- `cargo test -p nova-storage`: 91 passed (13 block, 43 GPT, 21 partition, 12
  generic range, plus 2 compile-fail doctests).
- `cargo test --workspace --exclude nova-kernel`: 704 passed, 0 failed.
- `nova boot-test --all`: all six entries passed. The block log matched the four
  documented payload checksums and the image SHA-256 was unchanged.
- Candidate ISO: 19,298,304 bytes, SHA-256
  `745197208e92be94cec79c9648a3c13fa6322674fe28155d2397f6cf92b61989`. It was
  not promoted over the known-good ISO.
- GitHub Actions run `49174625686` at `5de02ce` passed all six jobs: Ubuntu,
  Windows and macOS host checks, both QEMU jobs and the advisory FreeBSD check.
  Physical hardware is not verified. FAT, partition mounting and writes do not
  exist.

## Phase 4 item 3 - bounded read-only partition view

### Added

- `nova_storage::partition::PartitionView`, a `no_std`, allocation-free
  read-only block device for one validated GPT partition. Logical block zero is
  the partition start, the block count is the partition's own, and every
  relative LBA is translated with checked arithmetic. It copies the parent
  block size, transfer limit and alignment and reports the partition capacity.
- `PartitionError` for construction and `PartitionReadError<E>` for reads. Both
  keep the failing relative and absolute LBA, and the transport error stays
  unchanged at the innermost level.
- `BlockReader::into_inner`, so the transport can move from the GPT reader into
  the partition view after validation.
- 20 partition host tests. The `nova-storage` suite now has 63 tests.
- `documentation/storage/PARTITION-VIEW.md` records the API, geometry, bounds,
  error shape, tests, QEMU evidence and limits.
- The disposable QEMU image now has deterministic payloads in `NOVA-BOOT` and
  `NOVA-DATA`. The block test reads `NOVA-DATA` through its view and the
  harness compares four checksums with the image.

### Changed

- The GPT visitor runs only after the whole selected entry array passes
  validation. The parser makes a validation pass and a callback pass, so a
  malformed late entry or a copy disagreement now produces zero callbacks.
- When both GPT copies fail, a transport error outranks `NoValidCopy`. A
  transport failure is no longer reported as an ordinary malformed table.
- The block kernel contains `[PARTITION]` markers. The build and boot harness
  reject that prefix in ordinary boot, and the block build requires it.
- Phase 4 item 3 is complete on host, QEMU and GitHub Actions evidence. Run
  `49169246574` passed all six jobs. FAT, partition mounting and writes do not
  exist.

### Validation

- `cargo test --workspace --exclude nova-kernel`: 676 passed, 0 failed.
- `cargo test -p nova-storage`: 63 passed (13 block, 30 GPT, 20 partition).
- Block-test QEMU boot: passed; `NOVA-DATA` payload checksums matched the
  generated image; out-of-range and cross-boundary requests rejected; image
  unchanged.
- Candidate ISO: 19,259,392 bytes, SHA-256
  `ea2d5c427b4c6b093528057be258cf4f2fba371fb0a89745b44c6bc2c6b70544`.
  It was not promoted over the known-good ISO.

## Phase 4 item 2 - read-only GPT validation

### Added

- `nova_storage::gpt`, a `no_std`, allocation-free read-only GPT validator. It
  checks the protective MBR, both GPT headers and entry arrays, header and
  entry-array CRC32, usable ranges, overlaps, duplicate GUIDs and UTF-16LE
  names. Primary-only and backup-only validation are reported explicitly; two
  valid but disagreeing copies are rejected.
- 22 GPT host tests, including 512-byte and 4096-byte logical blocks. The
  `nova-storage` suite now has 34 tests.
- `documentation/storage/GPT.md` records the API, recovery policy, CRC rules,
  bounds, tests, QEMU evidence and limitations.
- The block-test QEMU image is now a deterministic two-partition GPT. The
  kernel validates it through the ATA `BlockReader`, emits `[GPT]` markers and
  the harness confirms the image SHA-256 is unchanged.

### Changed

- Phase 4 item 2 is complete on host, QEMU and GitHub Actions evidence. Run
  `49139170006` passed all six jobs.
- The normal-kernel isolation gate rejects `[GPT]` output and GPT code.
- GPT revision 1.0 is the only supported revision. Hybrid MBRs are rejected;
  no partition is mounted and no write path exists.

### Validation

- `cargo test --workspace`: 647 passed, 0 failed.
- `cargo test -p nova-storage`: 34 passed.
- Consolidated four-entry build: passed.
- Block-test QEMU boot: passed; both GPT copies valid, two partitions reported,
  image unchanged.
- Candidate ISO: 19,183,616 bytes, SHA-256
  `5df1de7b87171dad869c524f00d2a3fa6a03323218ce83b1088e0b3a10d9c161`.
  It was not promoted over the known-good ISO.

### Limits

- No GPT repair, restore or write. No partition mount or filesystem. No
  physical-hardware validation.

## Earlier - Phase 3 close-out, Windows monitor repair and read-only block devices

### Added

- `nova-storage`, a `no_std`, allocation-free read-only block-device policy
  crate. `Geometry` validates 512 to 4096-byte blocks, non-zero capacity,
  transfer limits, alignment and checked byte capacity. `BlockReader`
  validates zero-length, partial-block, out-of-range, cross-capacity,
  overflow, transfer-limit and alignment errors before calling a transport.
  Twelve host tests use a deterministic in-memory device.
- The kernel ATA PIO transport implements `nova_storage::BlockDevice`. The
  block-test entry now reads its first, middle and last sector through the
  generic reader and prints `[STORAGE] Generic read-only block reader active`.
  `nova-storage` is an optional dependency enabled only by `block-test`.
- `documentation/storage/BLOCK-DEVICE.md` and
  `documentation/reports/PHASE-3-CLOSEOUT.md`.

### Fixed

- The Windows consolidated QEMU harness no longer reserves a TCP port for the
  QEMU monitor. It uses `-monitor stdio`, waits for the target Limine menu
  label and verifies the loaded kernel path from the serial log, so a default
  boot cannot be mistaken for successful menu selection.
- QEMU termination, wait and kill handling is bounded, and temporary OVMF
  variable stores are cleaned up on success and failure.

### Changed

- Phase 3 is closed locally. Phase 4 item 1 is complete. GPT parsing is the
  next milestone and is not implemented.
- Current counts, baseline, CI status and artifact hashes were reconciled in
  the roadmap, project status, README, testing strategy, engineering standards
  and device/storage documentation.

### Validation

- `cargo test --workspace`: 625 passed, 0 failed. `nova-storage`: 12;
  `nova-drivers`: 60; `nova-acpi`: 47.
- Formatting, host and freestanding Clippy with `-D warnings`, `nova check`,
  `nova verify`, language summary and Python compile checks pass.
- Six consolidated QEMU tests pass. ATA model and capacity match; the generic
  reader reports 2048 blocks of 512 bytes; first/middle/last checksums match;
  out-of-range and empty reads are rejected; the disposable image remains
  `92aa9fd56d642b6be47d3a441a6e9c0b8e0c17061741ee754ebf347dd1257c1a`.
- Candidate: 19,001,344 bytes, SHA-256
  `623ce1493394b67a863f914050906de56a3be2a5f31c8e146a62ee1dfaa74f0c`.
  Known-good remains 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`;
  the candidate was not promoted.

### Known limitations

- No GPT, partitions, filesystem, writable storage or physical-hardware test.
- One ATA primary master, LBA28, one sector per polling command, no IOMMU.
- The repaired Windows harness has not run in GitHub Actions because the
  working tree was not committed or pushed.

## Unreleased - CI repair and language accounting

### Fixed

- Three Windows boot jobs failed on two serial markers that K4.12 to K4.14
  removed: `[PROCESS] User task finished: D` and `[PROCESS] Process test
  passed.`. `scripts/Test-NOVA.ps1` kept its own copy of the marker list, and
  only the Python harness had been updated.
- All three host jobs failed the language summary check. Four K4 source files
  were tracked after the last generation, and no local gate ran
  `nova languages --check`.

### Changed

- `scripts/core/boot_markers.json` is now the only copy of the required
  serial markers. `scripts/core/test_boot.py` and `scripts/Test-NOVA.ps1`
  both read it, and `nova verify` rejects a manifest that is malformed or
  ignored by a harness.
- Both boot harnesses require the free-frame count before and after the
  process tests to be equal, so a process leak fails the boot instead of
  passing quietly.
- The language table lists only languages with tracked source files, shows
  each share of the counted bytes, and no longer has an `Other` group.
  `CITATION.cff` and `.github/CODEOWNERS` are classified as build and
  configuration.
- `scripts/check-all.sh` runs `nova languages --check`, so the local gate
  covers the check that CI enforces.

## Unreleased - K4.12 to K4.15 and K4 close-out

### Added in K4.12

- New host-tested `nova-elf` crate with 32 tests. It validates ELF64 identity,
  `ET_EXEC`, x86-64, header and program-header sizes, table bounds and every
  `PT_LOAD` segment with checked arithmetic.
- Validation rejects bad file ranges, `p_memsz < p_filesz`, bad alignment,
  noncanonical and kernel-range addresses, overlapping pages, W+X segments,
  unsupported interpreters and dynamic sections, and bad entry points.
- `kernel/src/arch/x86_64/loader.rs` maps validated segments, copies file
  bytes, zero-fills memory, creates a 16 KiB non-executable stack and enters
  through a checked executable page.
- Static user window of 64 MiB at `0x6000000000`; test images come from an
  explicit in-memory `&[u8]`, not a filesystem.
- Four deterministic ELF images load and run in QEMU at four bases.

### Added in K4.13

- Documented syscall ABI `0x040d`: number in `rax`, arguments in `rdi`, `rsi`
  and `rdx`, result in `rax`, `int 0x80`, preserved callee-saved registers.
- `SYS_GETPID` and `SYS_WRITE`, joining ping, add, version and exit. Five
  distinct error values and `is_error`.
- `validate_user_range` walks every page and requires user access and, for
  writes, the writable bit. `copy_from_user` copies through the HHDM.
- Ring-3 tests reject a kernel pointer, a noncanonical pointer, a zero length,
  an unmapped cross-page buffer and an unknown number, and print `NOVA-ELF-A`
  from a read-only code-page buffer.

### Added in K4.14

- `nova-process` now has a six-state process table, monotonic PIDs, legal
  transitions, duplicate-destroy rejection and 20 tests.
- The kernel joins one process record, one ELF image and one address space.
  Create, load, run, exit and fault have explicit paths.
- `AddressSpace` gains map, query, protect, unmap and destroy, with separate
  owned table and data frame lists. Shared kernel and HHDM frames are never
  released.
- Normal exit and user faults restore the kernel root and release every
  process-owned frame before the record is cleared.
- Four processes and three repeated lifecycles return the allocator from 279
  to 279 frames in QEMU.

### Added in K4.15

- Real ring-3 isolation tests: cross-process read and write in both
  directions, kernel read, code write, `UD2` and execution from the
  non-executable stack.
- Controlled user-fault records include vector, error code, CR2, RIP and a
  fault status. Ring-0 faults remain fatal.
- Page-level W^X: code is read-only and executable, data and stacks are NX.
- TLB flushes after user/kernel root changes.
- Normal, exception and page-fault QEMU boots pass with all earlier checks.

### Validation results

- `cargo fmt --all -- --check`: pass.
- `cargo test --workspace`: 522 passed, 0 failed.
- Host Clippy (kernel excluded) and freestanding Clippy with `-D warnings`: pass.
- `nova check`, `nova verify` and language checks: pass.
- Normal QEMU boot: four ELF images, syscall checks, all isolation checks,
  frame reclamation, then switch, preemption and tick tests pass.
- Kernel 3,165,200 bytes; ISO staging 6,716,846 bytes; candidate ISO 7,102,464
  bytes (K4.11: 6,801,408 bytes).

### Known limitations

- One process runs at a time on one processor. No SMP.
- No filesystem, dynamic linking, process-creation syscall, signals, threads,
  demand paging, copy-on-write or KPTI.
- Kernel faults are fatal; only ring-3 faults with a live loaded process are
  contained.
- Physical hardware was not tested.

## Unreleased - K4.11 user process model

### Added in K4.11

- `kernel/src/arch/x86_64/process.rs`: a private page-table root with shared
  kernel and HHDM entries and a private low-half chain for the user code and
  stack pages.
- A CR3 switch that keeps the PCID bits and restores the kernel root on exit.
- `nova-sched`: `TaskKind` (`Kernel` or `User`), `add_user` and 3 new tests.
  The crate now has 22 tests.
- The process test adds task D as a user task, loads the process root, runs the
  ring-3 program and marks D finished on exit.
- Checks for the shared root entries, the user leaves, the stack NX bit, the
  exit code and the restored kernel root.
- `documentation/processes/PROCESS-MODEL.md` records the design and evidence.
- The boot harness requires the process markers.
- POSIX check scripts: `scripts/check-all.sh` and `scripts/run-host-checks.sh`.
- The linker script now documents its sections and exports the section end
  symbols. The language page and attributes make Shell, Linker Script and
  Makefile rows explicit; the Makefile row stays at zero until a file exists.

### Validation results

- QEMU: process root `0x178000`, exit code 7, user task D finished, kernel root
  active again, process test passed, then the switch, preemption and tick tests
  pass at 97 Hz.
- `cargo test --workspace`: 469 passed, 0 failed.
- Normal, exception and page-fault builds and boots pass.

### Known limitations

- One hand-built process. No loader, teardown or frame release.
- The kernel is shared with the process and the code page is writable.
- No process list, signals or floating-point state.

## Unreleased - K4.10 user mode

### Added in K4.10

- Ring-3 code and data segments in the GDT at selectors `0x38` and `0x40`.
- A DPL 3 syscall gate, so ring-3 code can execute `int 0x80`. The gate
  encoding lives in `nova-cpu` and has a host test.
- Two allocated frames mapped before the CR3 switch: a user code page at
  `0x6000000000` and a user stack page at `0x6000001000`. The layout check
  verifies permissions and frames.
- `kernel/src/arch/x86_64/user.rs`: the user program, the copy into the code
  page and the `iretq` entry.
- `SYS_EXIT`: the kernel stores the exit code and switches to the saved boot
  context.
- A boot test that runs ring-3 code, checks two syscall results and expects
  exit code 7.
- `documentation/usermode/USER-MODE.md` records the design and evidence.
- The boot harness requires the ring-3 start and pass markers.

### Validation results

- QEMU: user window mapped; exit code 7; ring-3 test passed; later switch,
  preemption and tick tests pass.
- `cargo test --workspace`: 466 passed, 0 failed.
- Normal, exception and page-fault builds and boots pass.

### Known limitations

- One fixed program. No loader or per-process page table.
- The kernel stays mapped in the same page table and the code page is
  writable.
- No pointer validation, user scheduler task or floating-point state.

## Unreleased - K4.9 syscall entry

### Added in K4.9

- `crates/syscall`: call numbers, result values and a dispatch table for ping,
  add and version. An unknown number returns `u64::MAX`. The crate has 8 host
  tests.
- `kernel/src/arch/x86_64/syscall.rs`: an `int 0x80` interrupt gate, an
  assembly stub that remaps the arguments, a Rust handler and a caller helper.
- The kernel counts calls, errors and the last result.
- Direct calls run from boot code. The preemptible task loops call `SYS_ADD`
  every 256 iterations, so syscall entry is tested under timer preemption.
- `documentation/syscalls/SYSCALL-ENTRY.md` records the design and evidence.
- The boot harness requires the syscall markers.

### Validation results

- QEMU: ping `0x41564f4e`, add 42, version `0x409`, one rejected number, 4
  direct calls and 1952 calls under preemption.
- `cargo test --workspace`: 464 passed, 0 failed.
- Normal, exception and page-fault builds and boots pass.

### Known limitations

- Ring 0 only. No user mode, pointer validation or errno table.
- Three calls. No file, memory, process or time service.

## Unreleased - K4.8 interrupt-driven preemption

### Added in K4.8

- The timer handler now sends end-of-interrupt and then calls
  `sched::preempt(selected)`. The switch runs inside the handler, on the
  interrupted task's stack.
- A resumed task unwinds its saved handler frame and `iretq`, so it continues
  at the interrupted instruction.
- Dispatch skips its own end-of-interrupt for the timer vector.
- The resume path updates the current context pointer for the next tick.
- Two preemptible task loops, an eight-switch limit and a one-second progress
  guard.
- The boot test requires the order `B A B A B A B A`, eight switches and
  progress from both tasks.
- `documentation/scheduling/PREEMPTION.md` records the design and evidence.

### Validation results

- QEMU: eight timer-driven switches; both loops advanced; preemption test
  passed; five timer ticks at 99 Hz after preemption was turned off.
- `cargo test --workspace`: 456 passed, 0 failed.
- Normal, exception and page-fault builds and boots pass.

### Known limitations

- Two tasks only, one processor, no priority and no idle task.
- No syscall entry, user mode, floating-point state save or physical-hardware
  test.

## Unreleased - K4.7 kernel context switching

### Added in K4.7

- `kernel/src/arch/x86_64/context.rs`: a saved-stack-pointer context, the
  `nova_context_switch` assembly and a builder for the first task frame.
  The switch saves `rbp`, `rbx` and `r12` to `r15`.
- `nova_sched::initial_stack_pointer`: aligned first-frame pointer with three
  new host tests. The crate now has 19 tests.
- Two task entries in `kernel/src/sched.rs`. They alternate through the
  scheduler and return to the boot context.
- A boot test that requires entry order `A B A B` and four switches. A wrong
  selection logs the reason and fails the test.
- `documentation/scheduling/CONTEXT-SWITCH.md` records the design and evidence.
- The boot harness requires the switch-order and pass markers.

### Validation results

- `cargo test --workspace`: 456 passed, 0 failed.
- QEMU: four switches in the order `A B A B`; switch test passed; five timer
  ticks at 97 Hz.
- Normal, exception and page-fault builds and boots pass.

### Known limitations

- The switch is cooperative. Timer interrupts do not switch tasks.
- No preemption, idle loop, user mode, floating-point state save or physical
  hardware test.

## Unreleased - K4.6 calibrated timer and single-core scheduling

### Added in K4.6

- The local APIC timer is calibrated at boot. PIT channel 2 measures the TSC
  rate, and a masked one-shot measures the local APIC timer rate. QEMU measured
  3.0966 GHz and 62.84 MHz, so one 100 Hz tick needs 628,418 counts.
- A failed calibration is reported and uses a 625-count fallback.
- `crates/sched`: a host-tested round-robin policy with identifier 0 reserved
  for idle, per-task states, selection slices and tick counters. It has 16
  tests.
- `kernel/src/sched.rs` creates three kernel task records with 16 KiB reserved
  stacks and runs a deterministic policy test plus a timed tick window.
- The boot test requires five real ticks, the `B C A B C` order and an observed
  rate between 50 Hz and 200 Hz. QEMU reported 98 Hz.
- `documentation/scheduling/SCHEDULER.md` records the design and evidence.
- The boot harness requires the calibration and scheduler markers.

### Validation results

- `cargo test --workspace`: 453 passed, 0 failed; `nova-time` has 12 tests.
- QEMU: 628,418 counts per tick; 5 ticks at 98 Hz; policy and scheduler tests
  passed.
- Normal, exception and page-fault builds and boots pass.

### Known limitations

- No context switch or preemption. Task stacks are reserved but unused.
- The tick stops after the test, so there is no idle loop.

## Unreleased - K4.5 general IRQ registration and dispatch

### Added in K4.5

- `crates/irq`: a `no_std` registry with one atomic handler slot per device
  vector and 13 host tests. Exception vectors, the spurious vector and
  duplicate registrations are rejected.
- The kernel registers the K4.4 timer and PIT handlers in the registry and
  dispatches through it. The kernel sends local APIC EOI after a handled or
  unhandled device vector; a spurious vector gets no EOI.
- Boot checks prove the registration rules and compare registry dispatch
  counters with handler counters.
- `documentation/interrupts/IRQ-FRAMEWORK.md` records the design and evidence.
- The boot harness requires the registration and dispatch markers.

### Validation results

- `cargo test --workspace`: 430 passed, 0 failed; `nova-irq` has 13 tests.
- QEMU: 2 registered vectors, timer 3 dispatches, I/O APIC 10 dispatches,
  spurious 0, unhandled 0, dispatch checks passed.
- Normal, exception and page-fault builds and boots pass.

### Known limitations

- One handler per vector; no shared lines and no driver users yet.
- Interrupts are disabled after the test, so there is no scheduler tick.

## Unreleased - linker visibility, host tooling and framebuffer validation

### Changed

- Corrected the linker-script language attribute to `Linker-Script`. The old
  space-separated value was split by Git into `Linker` and `Script`, so GitHub
  Linguist could not classify `kernel/linker.ld`.
- Added `documentation/development/LINKER-SCRIPT.md` with the file location,
  tracking state, build wiring, symbol contract and paging relationship.
- The POSIX and PowerShell entry points now test each candidate Python before
  use. A Windows Store `python3` alias can no longer hide a working `python`.
- `nova env` now gives host-specific install guidance for missing `xorriso`
  and QEMU.
- `nova verify` rejects the broken linker-language attribute.
- Fixed an undefined null dereference in `Display::from_limine`; the existing
  null-response host test now exercises defined behaviour.

### Validation

- K4.4 CI run 48923116981 passed all 10 jobs.
- Workspace tests: 417 passed, 0 failed; graphics has 106 host tests.
- The linked kernel has page-aligned text, rodata, data and bss boundaries;
  `__kernel_end` equals the page-aligned `__bss_end`.

## Unreleased - K4.4 local APIC timer and controlled I/O APIC routing

### Added in K4.4

- Three device interrupt gates: local APIC timer `0x50`, I/O APIC PIT `0x51`
  and spurious `0xff`.
- A shared interrupt entry frame that saves all general-purpose registers,
  dispatches in Rust and returns with `iretq`.
- Local APIC initialization: task priority 0, spurious vector enabled, all LVT
  sources masked, then a periodic timer at vector `0x50`.
- Legacy 8259 PIC masking and full I/O APIC redirection-table masking.
- One PIT IRQ0 route through the MADT override GSI, with local APIC EOI in both
  handlers.
- A bounded test that requires three timer ticks and two PIT interrupts, then
  masks both sources and disables interrupts.
- `nova-time` becomes a tested PIT model with 5 tests. `nova-apic` adds
  redirection and timer LVT encoders and now has 16 tests.
- `documentation/interrupts/APIC-TIMER-IRQ.md` records the design and evidence.

### Validation results

- `cargo test --workspace`: 417 passed, 0 failed.
- QEMU: local APIC timer 3 ticks, I/O APIC 10 interrupts, spurious 0,
  controlled test passed.
- Normal, exception and page-fault builds and boots pass.

### Known limitations

- Interrupts are disabled after the controlled test.
- There is no general IRQ registration framework and no scheduler timer.
- The local APIC timer is not calibrated for wall-clock intervals.
- Physical hardware was not tested.

## Unreleased - K4.3 PAT/UC mapping and APIC register access

### Added in K4.3

- `nova-cpu` adds host-tested `IA32_PAT` decoding and single-entry updates.
  Eight entries of eight bits are supported, with 7 tests.
- `nova-memory` adds `PageCacheMode` and `map_with_cache_mode`. The existing
  map API keeps write-back behaviour.
- Early boot sets PAT entry 4 to uncacheable, keeps every other entry, runs
  `wbinvd` and reads the entry back.
- `nova-apic` defines the 33-page APIC virtual window and identifies local and
  I/O APIC registers.
- The kernel maps the local APIC and I/O APIC pages as writable, non-executable
  4 KiB UC pages, with unmapped guard pages, before the CR3 switch.
- After the switch, the kernel reads local APIC ID, version, spurious vector
  and task priority, plus I/O APIC ID and version. IDs are checked against the
  MADT.
- Boot markers require PAT setup, both controller windows, local APIC state and
  I/O APIC reads.
- `documentation/interrupts/PAT-APIC-MMIO.md` records the mapping and reads.

### K4.3 validation results

- `cargo test --workspace`: 410 passed, 0 failed. APIC: 14 tests; CPU: 32;
  memory: 238.
- QEMU: PAT entry 4 changed from WP to UC; local APIC ID 0, version `0x14`,
  spurious vector `0xff`; I/O APIC ID 0, version `0x20`, 24 redirection
  entries.
- Normal, exception and page-fault builds and boots pass.

### K4.3 known limitations

- No APIC interrupt or timer register is written.
- No I/O APIC redirection entry is written and no IRQ is routed.
- x2APIC mode is rejected.
- Physical hardware was not tested.

## Unreleased - K4.2 APIC groundwork

### Added in K4.2

- `crates/apic` decodes `IA32_APIC_BASE`, local and I/O APIC version formats,
  defines the register offsets, and validates APIC MMIO windows. It has 12
  host tests.
- `kernel/src/arch/x86_64/apic.rs` checks CPUID APIC support, reads
  `IA32_APIC_BASE`, compares it with the MADT address and validates every I/O
  APIC window.
- The ACPI report now returns the parsed MADT so the APIC check can use the
  same topology.
- Boot markers require the APIC CPUID, local window and groundwork results.
- `documentation/interrupts/APIC-GROUNDWORK.md` records the scope, evidence
  and deferred register access.

### K4.2 validation results

- `cargo test --workspace`: 399 passed, 0 failed. The APIC crate has 12 tests.
- QEMU: APIC CPUID support present, x2APIC not reported, base
  `0xfee00900`, local window `0xfee00000`, I/O APIC window `0xfec00000`.
- Normal, exception and page-fault builds and boots pass.

### K4.2 known limitations

- No APIC MMIO page is mapped, because PAT/UC mapping is not implemented.
- No APIC register is read or written, no IRQ is routed and no timer runs.
- Physical hardware was not tested.

## Unreleased - K4.1 ACPI MADT discovery

### Added in K4.1

- `crates/acpi` is a new workspace member. It validates the RSDP, walks the
  RSDT or XSDT, and parses the MADT, with 20 host tests.
- `crates/boot-protocol` adds the Limine RSDP request and response.
- `kernel/src/arch/x86_64/acpi.rs` checks every ACPI page against the memory
  map and the live page tables, copies the tables through the HHDM, and
  reports the controller topology.
- The MADT parser reads the local APIC base, local and x2APIC entries, I/O APIC
  entries and interrupt source overrides.
- Boot markers require the RSDP, root table, MADT, local APIC base and
  topology results.
- `documentation/interrupts/ACPI-MADT.md` documents the discovery path, rules
  and limits.

### K4.1 validation results

- `cargo test --workspace`: 387 passed, 0 failed. The ACPI crate has 20 tests.
- QEMU: RSDP revision 2, XSDT with 6 tables, 120-byte MADT, local APIC base
  `0xfee00000`, 1 local APIC, 1 I/O APIC, 5 interrupt overrides and the legacy
  8259 flag.
- Normal, exception and page-fault builds and boots pass.

### K4.1 known limitations

- No APIC register is read or written, no IRQ is routed, and interrupts remain
  disabled.
- Only RSDP, root tables and MADT are parsed. The DSDT, FADT, MCFG and ACPI
  namespace are later work.
- Root table and MADT copies are limited to 64 KiB each.
- Physical hardware was not tested.

## Unreleased - K3.4 kernel layout, protection and heap

### Added in K3.4

- `crates/memory/src/paging/layout.rs` validates the kernel regions and assigns
  text read-execute, rodata read-only, and data, bss, boot requests and heap
  read-write no-execute permissions. It has 11 host tests.
- `crates/memory/src/heap.rs` is a 64-byte block bitmap allocator over one
  fixed window, with 9 host tests. Release requires the original size.
- `kernel/linker.ld` exports the kernel, text, rodata, data and bss boundaries
  and page-aligns the end of bss.
- `kernel/src/arch/x86_64/paging/layout.rs` protects all kernel image pages,
  maps 256 heap frames at `0xffff900000000000`, and checks both guard pages
  before CR3 is loaded.
- `kernel/src/heap.rs` initializes the heap and runs an allocation, write,
  release and reuse self-test after the switch.
- Boot markers gate the layout, heap and guard-page results in QEMU.
- `documentation/memory/KERNEL-VIRTUAL-LAYOUT.md` documents the layout,
  policies, heap contract and limits.

### K3.4 validation results

- `cargo test --workspace`: 367 passed, 0 failed. The memory crate has 236
  tests: 156 paging, 11 layout and 9 heap.
- QEMU: 617 image pages protected, 256 heap pages mapped, guard pages unmapped,
  heap self-test passed, CR3 `0x162000`, 14 owned table frames, PCI found 5
  devices and the framebuffer rendered.
- Normal, exception and page-fault builds and boots pass.

### K3.4 known limitations

- Permissions are verified by translation, not by a deliberate fault.
- The heap is fixed at 1 MiB, has no lock, no growth and no `alloc`
  integration. Only the heap has guard pages.
- Physical hardware was not tested.

## Unreleased - K3.3 paging milestone complete

### Closed out in K3.3-G

- Full local validation passed: 347 workspace tests, formatting, both Clippy
  passes, `verify`, the language check, and three ISO builds and boots.
- The normal boot has no exception or test line. The exception build and the
  page-fault build still pass.
- K3.3 covers ownership, reservations, the kernel store, the mapping clone,
  the verified CR3 switch, TLB invalidation and page-fault reporting.
- The exit criteria are met. `PROJECT-STATUS.md` records the evidence and the
  limits: QEMU only, PCID untested, one fault path, no recovery and no public
  kernel mapping API.

### K3.3 validation results

- `cargo test --workspace`: 347 passed, 0 failed. The memory crate has 216
  tests, including 145 paging tests; the CPU crate has 25.
- Normal boot, exception boot and page-fault boot: pass.

## Unreleased - documentation cleanup

### Documentation cleanup changes

- The document set is reduced to 25 core pages. The root keeps the README,
  status, roadmap, changelog, contributing, security, code of conduct and
  licence files.
- The README now has a table of contents, a document map and build, test and
  layout sections.
- Dated audits, the superseded roadmap pointer, the long file-format catalogue
  and the separate application, desktop, hardware and compatibility plans are
  removed. Git history keeps them.
- Live rules from those plans are merged into `documentation/DESKTOP.md`,
  `documentation/FUTURE-DIRECTIONS.md`,
  `documentation/hardware/HARDWARE.md` and the storage architecture page.
- `scripts/core/verify.py` checks the new required set.

## Unreleased - K3.3-F page-fault handler

### Added in K3.3-F

- `crates/cpu/src/page_fault.rs` decodes the page-fault error code into named
  bits. It has 5 host tests and no privileged code.
- The #PF path in `kernel/src/arch/x86_64/idt.rs` reports CR2, the raw error
  code and one line per bit: not present, write, user, reserved bit,
  instruction fetch and protection violation.
- The `page-fault-test` kernel feature builds a separate ISO under
  `build/page-fault-test/`. It reads an unmapped canonical address and proves
  that CR2 and the decoded error code match the controlled fault. A normal
  boot never runs this code.
- CI runs the controlled page-fault test on Windows and Linux.

### K3.3-F validation results

- `cargo test --workspace`: 347 passed, 0 failed. The CPU crate has 25 tests.
- Host and freestanding Clippy with `-D warnings`: pass.
- `python scripts/core/cli.py verify`: pass.
- QEMU page-fault boot: pass. CR2 was `0xffffc80000000000`, the vector was 14
  and the error code was `0x0`.
- Normal boot: pass, with no exception or test line.
- Controlled exception boot: pass.

## Unreleased - K3.3-E TLB invalidation

### Added in K3.3-E

- `crates/memory/src/paging/tlb.rs` states which page-table change needs
  which invalidation, plus the full-flush choice for PCID and `INVLPCID`. It
  has 7 host tests and no privileged code.
- `kernel/src/arch/x86_64/paging/tlb.rs` performs `invlpg`, a CR3 reload when
  PCIDE is off, and `INVLPCID` type 2 when PCIDE is on. PCID without
  `INVLPCID` is refused instead of silently keeping stale entries.
- The contract is documented: `map` needs no flush, `unmap` and `protect`
  need a page flush before the call, an inactive tree needs none, and the
  K3.3-D switch needs none because every leaf is an unchanged copy.
- A boot self-test invalidates the stack page and the kernel entry page, then
  flushes the whole address space. QEMU markers gate the result in CI.

### K3.3-E validation results

- `cargo test --workspace`: 342 passed, 0 failed.
- Host and freestanding Clippy with `-D warnings`: pass.
- `python scripts/core/cli.py verify`: pass.
- QEMU boot: pass. `CR3 reload` was the full-flush method (PCID not reported,
  PCIDE disabled); CR3 stayed `0x1000`; the kernel stayed alive.
- Controlled exception boot: pass, and it runs after the TLB self-test.
- The page-fault handler (K3.3-F) and close-out (K3.3-G) remained at this
  milestone.

## Unreleased - K3.3-D verified CR3 switch

### Added in K3.3-D

- `kernel/src/arch/x86_64/paging/switch.rs` loads the NOVA-owned page-table
  tree into CR3 after proving that 11 live addresses are mapped identically in
  Limine's tree and in the clone. The list includes the live stack pointer,
  which Limine owns and the linker script does not define.
- Physical page zero is reserved in the frame allocator, so a page table can
  never make CR3 read as zero. Releasing page zero returns `ReservedFrame`.
- Post-switch checks read CR3 back, run a stack probe, read one framebuffer
  byte and re-translate every checked address through the owning store. A
  failed check loads Limine's saved CR3 value again.
- QEMU boot markers and `test_boot.py` gates for the switch.

### K3.3-D validation results

- `cargo test --workspace`: 335 passed, 0 failed.
- Host and freestanding Clippy with `-D warnings`: pass.
- `python scripts/core/cli.py verify`: pass.
- ISO build: pass, 5894144 bytes.
- QEMU boot: pass. CR3 moved from `0x1fe07000` to `0x1000`; 11 addresses were
  verified before and after the switch; the kernel stayed alive; the
  framebuffer rendered.

## Unreleased - K3.2 complete: live read-only page-table translation

### Added in K3.2-C

- HHDM-backed `PageTableReader` for the kernel. Each read checks 4 KiB table
  alignment, the CPU physical width, full-page containment in one
  `MEMMAP_BOOTLOADER_RECLAIMABLE` memory-map entry, HHDM overflow, canonical
  form and 8-byte entry alignment before one volatile 64-bit read.
- `ActivePagingState::root_table_address`: derives the physical root table
  from CR3 by removing the low 12 PCID or PWT/PCD bits and validates the
  address against the CPU-reported physical width.
- Live boot diagnostic that reuses the K3.2-B walker and reports the kernel
  entry point, HHDM CR3 root and framebuffer translations, leaf level, page
  size, effective permissions and levels walked over COM1.
- QEMU boot markers for the live walk, so CI fails if live translation
  regresses. K3.2 is complete and remains read-only.
- `region_contains_page` memory-map rule, plus error descriptions for the
  walker, entries and CR3 decoding. 11 new host tests.

### Earlier K3.2 work

- K3.2-A entry reader is committed at `07af373`.
- K3.2-B read-only walker is committed at `d920f0a`.

### K3.2 validation results

- `cargo fmt --all -- --check`: pass.
- `cargo test --workspace`: 296 passed, 0 failed.
- Host and freestanding Clippy with `-D warnings`: pass.
- `python scripts/core/cli.py verify`: pass.
- ISO build: pass, SHA-256 `ece2258c...`.
- QEMU boot test: pass, including `HHDM self-translation verified.` and a
  framebuffer translation to `0x80000000` through a 2 MiB page.

## 2026-12-11 - K3.2-A page-table entry reader

### Added

- Read-only intermediate-entry validation for PML5E, PML4E, PDPTE and PDE
  entries. It checks Present, physical width, 4 KiB alignment, reserved bits,
  NX support, PML5 support and level-specific page-size semantics.
- `PageTableReader` and `PageTableEntryReader`: a host-testable abstraction
  that reads one raw 64-bit entry from a 512-entry page-table page, rejects
  indices at or above 512 and rejects an unaligned table address.
- 28 host-side paging tests for intermediate encodings and reader behavior.

### Unreleased changes

- Status documents record K3.2-A as implemented and K3.2-B as not implemented.
  K3.2 as a whole is not complete.

### K3.2-A validation results

- `cargo fmt --all -- --check`: pass.
- `cargo test --workspace`: 270 passed, 0 failed.
- Host Clippy and freestanding Clippy with `-D warnings`: pass.
- `python scripts/core/cli.py verify`: pass.
- No ISO build, QEMU boot, live page-table access or control-register write was
  performed for K3.2-A.

## 2026-12-11 - K3.1 reconciliation and repository organization

### Added in K3.1

- K3.1 paging foundations in the project documentation: address and frame
  types, canonical virtual addresses, 4 KiB, 2 MiB and 1 GiB page sizes, x86-64
  capability detection, page-table levels, flags, entry rules and permission
  validation.
- Read-only active paging report at boot: the kernel reads the paging control
  state and halts if it is inconsistent with the CPU. It changes no control
  register and keeps Limine's page tables.
- `media/` as the home for visual and reference material, with `diagrams/`,
  `screenshots/`, `architecture/`, `boot/`, `hardware/`, `graphics/` and
  `branding/` categories.
- HLSL, WGSL and SPIR-V classifications. SPIR-V is marked as binary data.
- Explicit language categories for assembly formats, systems interoperability,
  graphics and shaders, firmware and platform description, future application
  languages and project formats.

### K3.1 changes

- The paging sequence is now split and consistent across the documents:
  K3.1 paging foundations complete; K3.2 read-only page-table walking and
  translation next; K3.3 page-table ownership, allocation, mapping and
  unmapping; K3.4 kernel virtual address space, protection boundaries and heap.
  None of K3.2 to K3.4 is implemented.
- The language policy separates what the repository uses today from what it
  only classifies. A `.gitattributes` rule is not a support claim. The policy
  and the classification file now match the approved language set; the stale
  classification for the excluded language is removed.
- `.gitattributes` is organized into labelled sections and links to the
  upstream Linguist language definitions. The Limine exclusions are unchanged:
  `tools/limine/limine.c` and `tools/limine/Makefile` stay out of the language
  statistics, and `tools/limine/limine-bios-hdd.h` stays generated and not
  counted. `boot/limine/limine.conf` keeps its INI classification but is
  excluded from statistics by an exact-path rule. Other INI files stay counted.
- The documentation index now lists every retained document.
- `REPOSITORY-AND-ENGINEERING-STANDARDS.md` states the current workspace count:
  17 members, three with working code and the rest scaffolds.
- The top-level image directory is replaced by `media/`. Links in the README
  and release checklist now point to the new path.
- `documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md` and
  `documentation/boot/BOOT-PLAN.md` describe K3.1 and the split paging
  milestones.

### Validated

- K3.1 implementation commit: `f8a8c07`.
- GitHub Actions run 48843107728 for `f8a8c07`: success.
- GitHub Actions run 48853117193 (run 96) for `8f46067`: success.
- The K3.1 local validation reported 242 passing workspace tests, a passing
  ISO build and a QEMU boot with `Active paging validation passed.`
- This reconciliation is documentation and repository organization only. It
  did not change kernel source and did not build a new ISO or run QEMU.

### K3.1 known limitations

- No NOVA-owned page tables, allocation, mapping or unmapping (K3.3).
- No kernel virtual address-space policy, protection boundaries or kernel heap
  (K3.4).
- No page-fault handler for a NOVA-owned mapping.
- No physical-hardware validation.

[Back to top](#changelog)
