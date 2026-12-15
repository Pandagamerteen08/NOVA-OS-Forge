# NOVA OS Testing Strategy

## General rule

Every subsystem must define what is tested, how it is tested, and what a
passing result means. A successful build is not proof of runtime correctness.

## Current automated checks

As of 2026-12-15, after the read-only FAT path resolution change:

- Formatting check: available and run.
- Host and freestanding `cargo check`: available and run.
- Host and freestanding Clippy with `-D warnings`: available, run, and in CI.
- Unit tests: 879 in total across 44 suites, 0 failed. Relevant suites:
  `nova-elf` 32, `nova-process` 20, `nova-syscall` 9, `nova-sched` 22,
  `nova-storage` 159 (13 block-device, 43 GPT, 21 partition view, 12 generic
  range and 67 FAT-validation tests, plus 3 compile-fail doctests),
  `nova-filesystem` 107 (FAT12/FAT16/FAT32 entry decoding, copy selection,
  chain traversal, malformed chains, recorded reads, short directory
  enumeration with name validation, long-name reconstruction, malformed
  long-name rejection including reserved ordinal bits, streaming file reads
  with chain, boundary and content checks, and absolute path resolution with
  early-stop directory lookup, UTF-16 comparison, bounds and failed-lookup
  read discipline),
  `nova-drivers` 60 and
  `nova-acpi` 47.
- Structure verification: available and run.
- One consolidated ISO with four menu entries: available and run locally.
  The normal entry checks the ELF loader, syscalls, process lifecycle,
  isolation, reclamation and all earlier markers. CI builds the ISO and boots
  all four required entries, plus driver and DMA checks, on Windows and Linux.
- The required serial markers live in `core/boot_markers.json`. The
  Python harness reads that file; the PowerShell wrapper uses the same Python
  harness. `nova verify` checks the shared manifest. The two old copies
  drifted once; see `documentation/reports/CI-REPAIR-REPORT.md`.
- The free-frame count before and after the process tests must be equal. A
  leak now fails the boot test instead of passing quietly.
- The block entry validates a disposable 40 MiB GPT with primary and backup
  copies, five named partitions and an unchanged image SHA-256. The parser
  publishes partitions only into a bounded caller-owned list, and the list
  stays empty on every error. The entry then reads `NOVA-DATA` through its
  bounded partition view at partition-relative LBAs and the harness compares
  the   payload checksums with the generated image. It validates FAT12, FAT16 and
  FAT32 volumes through three more bounded views; the harness compares every
  reported geometry field with an independent expected table. It then decodes
  representative table entries and validates bounded chains, including a
  traversal-limit failure, through `nova-filesystem`; the harness compares each
  result with independent expectations. It then enumerates root and
  subdirectory entries, including fixed roots, FAT32 root chains and
  multi-cluster subdirectories, and reconstructs their long names. The
  harness compares every short name, attribute, cluster, size, UTF-16 code
  unit and summary with independent expectations, and requires one malformed
  long-name sequence per variant to fail with the expected reason. It then
  resolves six absolute paths and opens regular files through
  `open_file_path`, printing sizes, chain lengths, read counts, checksums and
  head bytes, and prints stable reasons for seven failed paths including a
  missing entry, traversal through a file, a malformed directory chain,
  opening a directory or root, a malformed file chain and dot-dot rejection.
  The harness checks every path result against independent expectations. The
  FAT32 fixture disables mirroring and uses active FAT 1. The normal kernel
  must emit no `[ATA]`, `[STORAGE]`, `[GPT]`, `[PARTITION]` or `[FAT]`
  marker.
- The long-filename local `nova boot-test --all` passed all six entries. The
  block log reported selected copy 0 for FAT12 and FAT16, selected copy 1 for
  FAT32, expected entries and chains, a traversal-limit failure, expected short
  entries, long-name code units and summaries, and the expected malformed
  long-name rejection for each variant; the image SHA-256 was unchanged.
  The earlier short-name directory run passed at `caf0f38`; the table/chain CI
  run `49395599140` at `8a33bae` and the earlier metadata run `49385055055` at
  `b4c73bc` each passed all six jobs.
- Directory name metadata validation adds twelve tests: reserved LFN ordinal
  bits in the first and later slots, valid ordinals and last-entry flag, valid
  short-name padding, symbols, OEM bytes and the `0x05` escape, and typed
  rejections for empty bases, padding errors, forbidden characters, misplaced
  dots and dot names without the directory attribute. Deleted and volume-label
  slots are still skipped before validation.
- File-content reading adds sixteen tests covering empty files with and
  without an allocated cluster, small and partial final sectors, exact sector
  and cluster boundaries, fragmented multi-cluster files with an extra
  allocated cluster, short chains and every invalid chain class before data
  reads, directory entries, wrong-volume entries, out-of-range clusters, read
  failures with sector and LBA context, FAT12 cross-sector entries, the last
  volume and partition sector, chunk sizes and checked overflow arithmetic.
- The block QEMU fixture adds `SMALL.BIN`, `MULTI.BIN`, `FRAG.BIN`,
  `EMPTY.BIN` and `BADCHAIN.BIN` to all three FAT variants. The kernel prints
  size, chain length, bytes read, FNV-1a checksum and head bytes for each
  readable file; the harness compares them with independent expected content
  and requires the malformed chain to fail with `bad-cluster`. The disposable
  image SHA-256 was unchanged (`f6a4ac8e...`).
- Path resolution adds fourteen tests covering root and nested short and
  long-name lookup, surrogate pairs, non-ASCII names and the ASCII-only
  comparison policy, empty/relative/`.`/`..`/NUL/UTF-16 syntax rejection,
  repeated and trailing separators, 1024-unit path and 255-unit component
  boundaries, 32-component traversal and 33-component rejection,
  missing/skipped entries, file-as-directory and directory-as-file rejection,
  directory chain classes, malformed file chains, read failures with both
  LBAs, and read-recording proof that failed lookups never read file-content
  clusters and that early-stop lookup skips later directory sectors.
- The block QEMU fixture adds `BADDIR`, the nested `NESTED` and `LEVEL2`
  directories, `INNER.TXT`, `DEEP.BIN`, `LEAF.BIN`, a long-name empty root
  file and the corresponding FAT chains in all three variants. The harness
  checks six successful and seven failed path results with independent
  content and requires the unchanged disposable image SHA-256
  (`eaf2e7aa...`).
- Directory metadata validation passed run `49443455012` at `442c70b`; file
  reading passed run `49444770796` at `c1528f6`; path resolution passed run
  `49450221718` at `c7b9e1d`. Each passed all six jobs. The QEMU fixture
  commit `3291643` passed all six jobs in run `49450948389`. The earlier runs
  below also passed all six. The
  earlier `49432990430` run at `c0f2969` also passed all six. The earlier `49423303395` run at `7c5ad51` and `49422208704` run
  at `880e0f8` also passed all six.
  The earlier directory implementation run failed on the generated language
  summary and a transient Windows QEMU package install; the close-out run
  above passed all six. The previous storage runs `49395599140` at `8a33bae`
  and `49385055055` at `b4c73bc` also passed all six.
  The previous run `49174625686` at `5de02ce` also passed all six. The previous
  run `49138511818` passed QEMU and FreeBSD but failed all three host jobs on
  the stale language summary; regenerating the summary fixed the cause.
- The earlier run `49122907456` at `1f66edc` failed the Windows consolidated
  QEMU job because its TCP QEMU monitor did not accept a connection. The
  harness now uses `-monitor stdio`, waits for the target Limine label and
  verifies the loaded kernel path. It passed both QEMU jobs in run
  `49133378534`.
- The earlier run `48996266479` at `865b2b0` failed three Windows boot jobs on
  stale serial markers and three language checks. That repair is recorded in
  `documentation/reports/CI-REPAIR-REPORT.md`.
- Integration tests, benchmarks, screenshot comparison, fuzzing and
  sanitizers: do not exist.

### The previously intermittent graphics failure

Root cause found and fixed on 2026-12-10. It was **not** a rasterizer defect.
`centred_text_reports_measured_size` bound its framebuffer vector to `_`,
which drops the vector immediately, and then drew through the display's raw
pointer. The write went into freed heap memory and corrupted the test heap;
the corrupted 16x16 buffer later produced the impossible count of 59 painted
pixels in `clips_line_crossing_boundaries`.

Evidence: the test binary crashed with `STATUS_HEAP_CORRUPTION` in 41 of 300
runs, and the Windows debug heap reported "Free Heap block modified after it
was freed". Individual tests never failed, which hid the cause.

Fix: keep the storage alive for every test display and assert that drawing
lands in the live buffer. After the fix, 400 consecutive runs passed (300 with
default threads, 100 with two threads). Rule: no test may drop a buffer while
a display still points at it, and a flaky test blocks a merge.

## Continuous integration

The workflow `.github/workflows/rust-check.yml` runs on every push to `main`.
On 2026-12-11 the whole workflow passed at commit `84197ed` (run 71): host
checks on Windows, Linux, Unix, and macOS, Clippy on both the host and the
freestanding target, the ISO build and QEMU boot on Windows and Linux, and the
advisory FreeBSD tooling check.

A green run is evidence for the commit it ran on, not for later commits.
Re-read the run for the commit you are reviewing.

## Test layers

- Unit tests for portable logic.
- Integration tests for subsystem boundaries.
- Emulator tests for boot and hardware behavior.
- Fault-injection tests for failure handling.
- Regression tests for previously fixed bugs.
- Physical hardware tests for validated device combinations.

## Process and isolation evidence

A passing process test must show behavior, not just a success return:

- A valid ELF image maps, copies its bytes, reaches ring 3 and exits with the
  expected status.
- Malformed ELF inputs are rejected before mapping. A malformed or oversized
  image leaves the allocator count unchanged.
- Every supported syscall is called from ring 3. Invalid pointer, kernel
  pointer, noncanonical pointer, unmapped cross-page buffer, invalid length and
  unknown number all return defined errors and the kernel continues.
- A cross-process read and a cross-process write in both directions produce
  the recorded error code despite both address spaces being live. A kernel
  read, a write to read-only code, `UD2` and execution from the NX stack each
  produce the recorded vector, error code and fault address, terminate only
  that process, and leave the kernel running.
- W^X is checked through the actual process page tables: code is
  read-only/executable and stack/data are non-executable.
- The allocator's `allocated_frames` is recorded before and after four
  processes, partial loads and three repeated lifecycles. It must return to
  the same value.
- Ring-0 faults remain fatal and are not classified as user errors.
- The switch, preemption and timer checks still pass after process teardown.

These checks ran in the normal QEMU boot on 2026-12-12. The process path is
single-core and sequential; the tests do not prove concurrent isolation.

## Current test limits

- No fuzzing or sanitizer run for the ELF parser. Malformed inputs are
  hand-built unit tests.
- No out-of-memory injection. Capacity limits and a partial-load cleanup path
  are tested instead.
- No physical-hardware run.
- No concurrent two-process isolation test; user execution is sequential.
- The exception and page-fault builds prove controlled fault entry, but NMI,
  double-fault and machine-check delivery remain unverified.

## Storage test priorities

- Capacity conversion and integer overflow.
- GPT parsing is covered by 43 host tests and a QEMU two-partition fixture.
  Publication is all-or-nothing: a malformed late entry, a duplicate GUID, an
  overlap, a failed read or an entry-array block that changes during the scan
  leaves the caller's `PartitionList` empty. Transport-error precedence is
  covered by injected read failures, and both failures are kept when neither
  copy reads.
- The bounded partition view is covered by 21 host tests that record every
  absolute LBA the transport sees, plus a QEMU payload comparison. The 12
  generic-range tests show that an arbitrary range makes no GPT claim. Two
  compile-fail doctests prove that a caller cannot build a validated entry or
  use a removed range constructor. The FAT metadata layer adds 67 tests for
  variant classification, checked geometry, FAT capacity, FAT32 fields, FSInfo,
  backup boot sectors, transport failures and partition bounds. The
  `nova-filesystem` layer adds 31 tests for packed FAT12 even/odd and
  sector-crossing entries, FAT16 and FAT32 decoding, low-28-bit masking, copy
  selection, marker classes, exact reads, valid chains, malformed chains,
  cycles and mid-chain transport failures. Its directory tests cover fixed
  roots, FAT32 root chains, multi-cluster subdirectories, early terminators,
  wrong-volume starts, malformed chains before data reads, reserved attributes,
  invalid clusters, directory sizes and exact sector reads. File-content access
  remains unimplemented.
- Large disks above 2 TB.
- Hybrid-MBR rejection and non-512-byte logical-block fixtures are covered;
  MBR-only layouts remain unsupported.
- Filesystem metadata validation.
- Interrupted writes.
- External-device removal.
- Read-only media.
- Recovery behavior. The GPT parser reports primary-only and backup-only
  validation but does not repair a copy.

## Architecture test priorities

Each CPU port must test boot, memory management, exceptions, interrupts,
timers, atomic operations, and context switching on its own target.

## Compatibility test priorities

Record the exact application version, runtime dependencies, hardware,
configuration, and observed result. Do not generalize one successful
application test into full format compatibility.

[Back to top](#nova-os-testing-strategy)
