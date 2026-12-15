# NOVA OS Project Status

**Status date:** 2026-12-15
**Repository baseline:** `main` at `3291643` (read-only FAT path QEMU evidence; implementation at `c7b9e1d`) plus the documentation close-out. K4 and Phase 3 are complete and QEMU-verified. Phase 4 items 1 to 4 are complete, host-tested, QEMU-verified and CI-verified at `5de02ce` (run `49174625686`). FAT12, FAT16 and FAT32 volume metadata validation is CI-verified at `b4c73bc` (run `49385055055`). The table and chain layer is CI-verified at `8a33bae` (run `49395599140`). The directory layer and its documentation close-out are CI-verified at `880e0f8` (run `49422208704`). The directory evidence commit `7c5ad51` passed all six jobs in run `49423303395`. The earlier documentation run `49417731870` at `39886e8` also passed all six jobs. Long-filename reconstruction is CI-verified at `c0f2969` (run `49432990430`), which passed all six jobs. Directory name metadata validation is CI-verified at `442c70b` (run `49443455012`, all six jobs). Read-only FAT file-content access is CI-verified at `c1528f6` (run `49444770796`, all six jobs). Read-only FAT path resolution is CI-verified at `c7b9e1d` (run `49450221718`, all six jobs); its QEMU fixture commit is `3291643`.
**Important:** The claims below come from the source, the recorded tests and the recorded ISO and QEMU runs. Checks made only by this documentation reconciliation are labelled as such.

This is the detailed evidence record. The root [README](README.md) has the short overview and links back here.

## Current project state

NOVA OS is an independent operating-system research and development project. It is not yet a usable general-purpose operating system.

| Area | Status | Evidence / qualification |
| --- | --- | --- |
| x86-64 UEFI boot | Verified baseline | Limine boot path and QEMU/OVMF workflow are present in the repository. |
| Serial diagnostics | Verified baseline | Kernel initializes COM1 and emits boot diagnostics. |
| Framebuffer boot display | Verified baseline | Kernel renders through the Limine-provided framebuffer and `nova-graphics`; 106 graphics host tests pass. |
| Kernel linker script | Implemented, tracked and QEMU-verified | `kernel/linker.ld` is a tracked source file, wired through `.cargo/config.toml`; its symbols and page alignment match the validated paging layout. |
| Host build tooling | Implemented; Windows, Linux, Unix, and macOS host checks pass in CI | One Python implementation with POSIX and PowerShell platform launchers. Linux and Windows also run QEMU boots; a full macOS build and boot was not executed. Run `49138511818` passed QEMU and FreeBSD but caught a stale language summary on all host jobs; after regeneration, run `49139170006` passed all six jobs, run `49169246574` passed all six with Phase 4 item 3, run `49169834381` passed all six at `99a0456`, and run `49385055055` passed all six with Phase 5 at `b4c73bc`. |
| Memory discovery (K1) | Verified baseline | Limine memory-map and HHDM responses are validated and reported. This is discovery, not memory management. |
| CPUID, GDT/TSS/IDT and exception foundation (K2) | Implemented, unit-tested (decoding), QEMU-verified | CPUID reports the vendor, family, model, stepping and 18 feature bits. The kernel loads its own GDT, TSS and IDT and reads the live GDTR, IDTR, CS, DS, ES, SS, TR and TSS descriptor back before boot continues. A controlled test build executes `UD2` and reports a real invalid-opcode exception (vector 6, error code 0, CS 0x8, RIP and RFLAGS). IST selection is proven with three test gates that report a stack pointer inside the correct stack. Real NMI, double-fault and machine-check delivery is not verified. |
| Physical memory allocator (K1) | Implemented, unit-tested, QEMU-verified | 4 KiB frames from usable regions only; alignment, overlap and double-free checks; 64 GiB bitmap capacity with explicit failure; 53 memory tests at the K1 review; QEMU allocation and release markers pass. |
| Virtual memory foundations (K3.1) | Implemented, unit-tested, QEMU-verified; no page-table manager | Architecture-independent address and page-size types, x86-64 capability decoding, entry rules and NX-aware permission validation live in `crates/memory/src/paging/` and had 55 paging tests at the K3.1 review. The kernel reads CR0, CR3, CR4 and EFER and reports the live state without writes. Limine's page tables are untouched. |
| Page-table reader, walk and live translation (K3.2) | Complete and QEMU-verified; read-only | K3.2-A validates PML5E, PML4E, PDPTE and PDE entries. K3.2-B adds the read-only walker for four- and five-level paging and 4 KiB, 2 MiB and 1 GiB leaves. K3.2-C reads Limine's live page tables through the checked HHDM reader. K3.2-D translates the kernel entry point, the HHDM root and the framebuffer in QEMU. No table, control register or TLB entry is changed. |
| Page-table ownership, allocation and mapping API (K3.3) | Complete and QEMU-verified (K3.3-A to K3.3-G) | The frame ownership registry, reservations, kernel store, mapping clone, verified CR3 switch, TLB invalidation and page-fault reporting are implemented. NOVA runs on its own page tables after boot. Close-out validation passed: 347 tests, three ISO builds and three QEMU boots. |
| Kernel virtual address space, protection and heap (K3.4) | Complete and QEMU-verified | Documented kernel layout, per-section page permissions, 1 MiB heap with guard pages and a boot self-test. |
| Kernel heap | Bootstrap allocator complete and QEMU-verified | 64-byte block bitmap over the fixed window. No `alloc` integration, no lock and no growth. |
| Interrupt-controller discovery (K4.1) | Complete and QEMU-verified | ACPI RSDP, XSDT and MADT parsing reports the local APIC base, 1 local APIC, 1 I/O APIC and 5 interrupt overrides. No controller is programmed and interrupts stay disabled. |
| APIC groundwork (K4.2) | Complete and QEMU-verified | `IA32_APIC_BASE` matches the MADT local APIC address. The local and I/O APIC one-page MMIO windows validate. No controller register is touched. |
| PAT/UC mapping and APIC register access (K4.3) | Complete and QEMU-verified | PAT entry 4 is uncacheable. A 33-page APIC virtual window has unmapped guards. Local APIC ID, version, spurious vector and task priority are read. I/O APIC ID and version are read. |
| Local APIC timer and controlled IRQ route (K4.4) | Complete and QEMU-verified | Three timer ticks and ten PIT interrupts were delivered through real gates and local APIC EOI. Sources are masked and interrupts are disabled after the test. |
| General IRQ registration and dispatch (K4.5) | Complete and QEMU-verified | `nova-irq` registers one handler per device vector, rejects reserved and duplicate vectors, and dispatches the K4.4 timer and PIT routes. The boot test matched registry counters to handler counts with 0 unhandled interrupts. |
| Calibrated timer and single-core scheduling (K4.6) | Complete and QEMU-verified | The local APIC timer is calibrated against the PIT and TSC to 628,418 counts per 100 Hz tick. The timed window delivered 5 ticks at 98 Hz. A round-robin scheduler with 3 kernel task records passed its policy test. Context switching is not included. |
| IRQ controllers and timer | Partial: general registration; one tested route | The local APIC timer runs at a calibrated 100 Hz tick and one PIT I/O APIC route works through the registry. There is no other device route. |
| PCI/ACPI discovery | Partial: D3.1 through D3.6 complete in QEMU; no ACPI namespace | Legacy PCI and ECAM both report 5 devices in QEMU. ACPI discovery passes. SATA and SMBus BARs are decoded, sized and claimed; the display BAR is skipped. One QEMU `edu` device is matched, mapped, given an MSI and used for constrained DMA; a read-only ATA path reads a disposable disk. There is no ACPI namespace, general driver model or IOMMU. |
| ACPI table foundation (D3.1) | Complete and QEMU-verified | Validated table view, FADT, MCFG and DSDT. 47 `nova-acpi` tests. QEMU: FADT revision 3 (244 bytes), DSDT 8428 bytes with a valid streamed checksum, one ECAM region for segment 0 buses 0 through 255 at `0xe0000000`. AML is not interpreted. |
| PCI Express ECAM access (D3.2) | Complete and QEMU-verified | One 1 MiB bus window at `0xffffb00000000000`, read-only, no-execute and uncacheable through PAT, between guard pages. All 256 pages are checked as reserved before mapping; later buses remap the leaves in place and invalidate them. QEMU: 256 buses, 8209 reads, 5 devices; all 5 match legacy enumeration. The window is unmapped after the probe. No writes, BARs, bus mastering, DMA or driver claims. |
| PCI BAR and resource validation (D3.3) | Complete and QEMU-verified | `nova-drivers` decodes I/O, 32-bit and 64-bit BARs. Sizes use a controlled all-ones probe with command decode disabled, full restore and read-back checks. A failed restore halts boot. A fixed resource table rejects unknown sizes, invalid sizes, overlaps, misalignment and overflow; memory BARs may not overlap RAM, ACPI, kernel or framebuffer. QEMU: SATA BAR4 I/O 0x6040/32, SATA BAR5 memory 0x81010000/4096, SMBus BAR4 I/O 0x6000/64; 3 claimed, 0 rejected. Display skipped. D3.3 itself maps or initializes no BAR. |
| Driver matching and MSI (D3.4) | Complete and QEMU-verified | Fixed descriptor registry matches QEMU `edu` `1234:11e8`; claimed BAR0 is mapped read/write uncacheable with checked guards; MSI capability is bounded, saved and restored; vector `0x60` delivers one interrupt that the handler acknowledges. QEMU: ID `0x10000ed`, liveness `0x5a5aa5a5`, one interrupt, cleanup complete. |
| Constrained DMA (D3.5) | Complete and QEMU-verified | Host-tested range validation checks address limit, transfer size, alignment, zero length, capacity and overflow. One 4 KiB page was round-tripped through `edu`; bus mastering was masked, enabled and restored; completion was polled with a timeout. No IOMMU and no isolation claim. |
| Read-only ATA PIO (D3.6) | Complete and QEMU-verified | Dedicated `block-test` build only. Ordinary boot has no ATA module or call. i440fx primary master, IDENTIFY and LBA28 READ SECTOR, 512-byte sectors, polling. A disposable 1 MiB image produced matching first/middle/last checksums, bounds and length checks, and an unchanged SHA-256. No write command and no filesystem. |
| Read-only block abstraction (Phase 4 item 1) | Implemented, host-tested, QEMU-verified | `nova-storage` provides `Geometry`, `BlockDevice` and `BlockReader` with checked capacity, range, alignment, size and transfer-limit rules. 13 block tests use an in-memory device. The ATA backend implements `BlockDevice`; block-test reads first/middle/last sectors through the generic reader. No write API, allocation or filesystem. |
| Read-only GPT validation (Phase 4 item 2) | Implemented, host-tested, QEMU-verified | `nova_storage::gpt` validates the protective MBR, primary and backup headers, header and entry-array CRC32, usable ranges, overlaps, duplicate GUIDs and UTF-16LE names. Entries are published only through a caller-owned `PartitionList`, and transport errors outrank malformed-table results when both copies fail. 43 GPT tests. The block-test boot validates a two-partition disposable GPT through ATA and confirms both copies and an unchanged image. No write, repair, mount or physical-hardware test. |
| Bounded partition view (Phase 4 item 3) | Implemented, host-tested, QEMU-verified | `nova_storage::partition::PartitionView` exposes one parser-validated GPT entry as a bounded read-only block device. Logical block zero is the partition start; block count, block size, transfer limit and alignment describe the partition only. Relative LBAs use checked arithmetic. 21 partition tests record every absolute LBA the transport sees. The block-test boot reads `NOVA-DATA`, and the harness compares the payload checksums with the image. No filesystem, mount or write. |
| Storage trust-boundary hardening (Phase 4 item 4) | Implemented, host-tested, QEMU-verified | `PartitionEntry` has private fields and read-only getters, and only the parser builds it, so a fabricated range cannot become a partition. `PartitionView::from_range` was removed and `nova_storage::range::BlockRange` is a separate generic range that makes no GPT claim. `gpt::parse` fills a caller-owned `PartitionList` and leaves it empty on every error; `GptError::BothCopiesFailed` keeps both read failures and `GptError::EntryArrayChanged` reports a changed array. Entry extension bytes have an explicit policy. 91 storage tests at that close-out. |
| Read-only FAT volume validation (Phase 5) | Implemented, host-tested, QEMU-verified, CI-verified | `nova_storage::fat` validates FAT12, FAT16 and FAT32 boot sectors through a parser-validated `PartitionView`. It checks the variant thresholds, BPB consistency, checked geometry, FAT entry capacity, FAT32 extended flags and root cluster, FSInfo, and a declared backup boot sector. `FatVolume` has private fields and no public constructor. 67 FAT tests; QEMU reports the expected geometry for all three variants on a 40 MiB disposable GPT image. GitHub Actions run `49385055055` passed all six jobs. This metadata layer has no mount, directory, file or write path; the filesystem layer above it now enumerates directories. |
| Read-only FAT table and chains (filesystem submilestone) | Implemented, host-tested, QEMU-verified, CI-verified | `nova_filesystem::fat` consumes the validated `FatVolume` and the same bounded `PartitionView`. It decodes packed FAT12 entries across sector boundaries, FAT16 little-endian entries and FAT32 low-28-bit entries, selects copy 0 or the active FAT32 copy deterministically, and bounds every chain by the data-cluster count. 23 original host tests; the block entry reports table, entry and chain results for all three variants and the harness compares them with independent expectations. GitHub Actions run `49395599140` passed all six jobs. No mount, file, copy comparison, repair or write at this layer. |
| Read-only FAT file content (filesystem submilestone) | Implemented, host-tested, QEMU-verified, CI-verified | `nova_filesystem::fat::file` adds `FileReader` and `FatTable::open_file`. A validated `DirectoryEntry` opens a regular file; the complete chain is validated before any data sector is read. The reader streams the declared size through caller-owned buffers with one bounded sector buffer, never exposes bytes past the declared size, accepts extra clusters without reading them and rejects directory entries, short chains and invalid or cyclic chains. 16 new file tests; 93 `nova-filesystem` tests total. QEMU reads a small, multi-cluster, fragmented, partial-final-sector and empty file in FAT12, FAT16 and FAT32 and rejects a bad-chain file before data reads. Local six-entry suite passed; disposable image SHA-256 unchanged. GitHub Actions run `49444770796` at `442c70b`→`c1528f6` passed all six jobs. No mount, path resolution, copy repair or write. |
| Read-only FAT path resolution (filesystem submilestone) | Implemented, host-tested, QEMU-verified, CI-verified | `nova_filesystem::fat::path` adds `resolve_path`, `resolve_path_utf16`, `open_file_path` and `open_file_path_utf16`. Absolute `/` paths are pre-validated with 1024-unit path, 32-component and 255-unit component limits, then resolved iteratively through validated directories; `.`/`..`, traversal through regular files and opening directories are rejected. Matching uses validated UTF-16 long names and short 8.3 names with documented ASCII-only folding; no Unicode normalization is claimed. Lookup stops at the first match and reads only required directory sectors; regular files open only through `FatTable::open_file`, so failed lookups never read file data. 14 new tests; 107 `nova-filesystem` tests and 879 workspace tests pass. QEMU resolves six successful and seven failed paths per FAT variant; the harness checks sizes, chain lengths, read counts, checksums and failure reasons. Local six-entry suite passed; disposable image SHA-256 unchanged. GitHub Actions run `49450221718` at `c7b9e1d` passed all six jobs; QEMU fixture commit `3291643`. No mount, VFS, file descriptor table, permissions or write path. |
| Read-only FAT directories and long filenames (filesystem submilestone) | Implemented, host-tested, QEMU-verified, CI-verified | `nova_filesystem::fat::directory` enumerates fixed FAT12/FAT16 roots and FAT32 root and subdirectory chains. It parses short 8.3 entries and reconstructs validated long filenames as bounded UTF-16 code units. It maps the `0x05` name escape, validates every first cluster and directory size, rejects non-dot directories without a cluster, and bounds fixed-root and cluster-data reads. It also rejects reserved long-name ordinal bits and malformed short 8.3 names (empty base, invalid padding, forbidden characters and misplaced dots) with typed errors while preserving OEM bytes. 77 `nova-filesystem` tests total; the block entry reports root and subdirectory entries, long-name code units and summaries for all three variants, and the harness compares every value and requires one malformed sequence to fail with the expected reason. The full local six-entry QEMU suite passed; the disposable image SHA-256 was unchanged. GitHub Actions run `49432990430` at `c0f2969` passed all six jobs. The earlier short-name layer is CI-verified at `880e0f8` (run `49422208704`); its evidence commit `7c5ad51` passed run `49423303395`. No mount, copy repair or write. File-content streaming is provided by the file-content submilestone above. |
| Driver framework | Minimal, one QEMU driver | Descriptor registration and matching, one BAR handoff, one MSI route and one DMA policy exist. No unload, general resource manager, MSI-X, INTx fallback, IOMMU or physical-hardware support. |
| GPU driver or acceleration | Not implemented | Firmware framebuffer remains the only display path. |
| Storage/filesystems | Read-only block, GPT, partition, FAT metadata, FAT table/chain, directory enumeration, file-content streaming and path-based file opening | One generic read-only reader over one ATA primary master in QEMU. LBA28, one sector per polled command. GPT revision 1.0 validation is complete, one parser-validated partition can be read through its own bounded device, FAT12/FAT16/FAT32 volume metadata can be validated through that view, FAT entries and bounded cluster chains can be read through the filesystem layer, short and long directory entries can be enumerated, regular file contents can be streamed through `FileReader` within the declared size, and absolute paths can resolve validated entries and open regular files through that reader. The public API cannot fabricate a partition, FAT volume, entry, chain, directory or file contents. No partition mount, VFS, file descriptor table, permissions model, write path, repair or physical disk. |
| Context switching (K4.7) | Complete and QEMU-verified | A cooperative switch saves the callee-saved registers and changes the stack. Two tasks entered in the order `A B A B` with four switches and returned to boot. Preemption is not included. |
| User process model (K4.11) | Complete and QEMU-verified | Private page-table root with shared kernel mappings; user code and stack frames; scheduler task D of kind User; exit code 7; kernel root restored. K4.12 to K4.15 replaced the one-off process with the general path below. |
| ELF64 user-program loader (K4.12) | Complete and QEMU-verified | `nova-elf` validates static x86-64 `ET_EXEC` images with checked arithmetic and a 64 MiB user window. Loader maps per-segment permissions, zero-fills memory, creates a 16 KiB NX stack and validates the entry. 32 host tests. Four images load and run in QEMU. |
| Syscall ABI and user-pointer checks (K4.13) | Complete and QEMU-verified | Six calls (ping, add, version, exit, get-PID, serial write), ABI `0x040d`, five error classes. Every buffer page is permission-checked before a copy. Ring 3 rejects kernel, noncanonical, unmapped and overlong buffers. 9 crate tests. |
| Process lifecycle and reclamation (K4.14) | Complete and QEMU-verified | `nova-process` enforces six states, monotonic PIDs and legal transitions (20 tests). AddressSpace map/protect/unmap/destroy releases owned data and table frames, never shared kernel frames. Four processes plus three repeated cycles return the allocator from 279 to 279 frames. |
| Isolation, W^X and user faults (K4.15) | Complete and QEMU-verified | Cross-process reads and writes, kernel reads, code writes, `UD2` and stack execution all terminate only the offending process with recorded vector, error and address. Code is read-only/executable; stacks are NX. Ring-0 faults stay fatal. |
| User mode (K4.10) | Complete and QEMU-verified | One ring-3 program on two user pages. It checked two syscall results and exited with code 7. No per-process address space or loader. |
| Syscall entry (K4.9) | Complete and QEMU-verified | `int 0x80` gate with 3 calls. Ping, add and version returned the expected values; an unknown number was rejected; 1952 calls ran under preemption. Ring 0 only. |
| Preemptive scheduling (K4.8) | Complete and QEMU-verified | Timer interrupts switch two tasks. Eight switches in the order B A B A B A B A; both loops advanced; preemption is disabled after the test. |
| Scheduler, processes and user mode | Implemented and QEMU-verified | Round-robin policy, kernel task records, cooperative switching, timer preemption, ring 3, ELF64 loading, validated syscalls, process lifecycle, reclamation and isolation exist. User processes run sequentially on one processor; this is not concurrent multitasking. |
| Desktop environment | Planned | No compositor, window manager or desktop shell. |
| Physical hardware compatibility | Not verified | QEMU validation does not establish laptop hardware support. |

## FAT directory metadata validation

The directory validator now rejects reserved long-name ordinal bits and
malformed short 8.3 names. This is a hardening change on top of the CI-verified
long-name layer (`c0f2969`, run `49432990430`).

What changed:

- `LongNameError::ReservedOrdinalBits { raw }` rejects bits 5 and 7 of the
  sequence-number byte in the first and every later slot, before masking.
- Short names are validated: empty base names, invalid padding (leading,
  embedded or extension spaces before a character), forbidden characters
  (control bytes, `0x7F`, `" * + , / : ; < = > ? [ \ ] |`), misplaced dots
  and dot names without the directory attribute return typed
  `DirectoryEntryError` values.
- ASCII letters including lowercase, digits, the allowed symbol set, OEM bytes
  from `0x80` to `0xFF` and the `0x05` first-byte escape remain valid. Deleted
  slots and volume labels are still skipped before name validation.
- The kernel block-test error mapping handles the new error. No QEMU fixture
  or expected value changed.

Evidence (local, before the push):

- `cargo test -p nova-filesystem`: 77 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 849 passed, 0 failed in 44
  suites.
- Host, freestanding and block-test-feature kernel Clippy with `-D warnings`:
  pass.
- `cargo fmt --all -- --check`, `nova check`, `nova verify`: pass.
- Local `boot-test --all`: all six entries passed with a temporary external
  QEMU memory-size adjustment; the committed harness is unchanged.
- CI verification: run `49443455012` at `442c70b` passed all six jobs.

## Read-only FAT file-content close-out

Read-only file-content access is implemented in `nova-filesystem` on top of
the validated directory and chain layers.

What changed:

- `file.rs` adds `FileReader`, `FileError` and `FatTable::open_file`. A
  directory entry is rejected, a non-empty entry without a cluster is
  rejected, and the complete chain is validated before any data sector is
  read. A free, reserved, bad, out-of-range or cyclic chain fails with
  `FileError::Chain`; a chain shorter than the declared size needs fails with
  `ChainTooShort`.
- The reader streams the declared size through caller-owned buffers with one
  4 KiB sector buffer. No allocation and no `unsafe` exist. Partial final
  sectors expose only the declared bytes. Extra allocated clusters are
  validated but never read.
- Empty files with cluster zero return zero bytes with no reads. Empty files
  with a valid allocated cluster are accepted and their chain is validated.
- Every data sector uses checked arithmetic and the bounded partition view;
  read errors keep the partition-relative sector and both LBAs.
- 16 new host tests cover empty, small, partial, boundary, multi-cluster,
  fragmented, extra-cluster, short-chain, invalid-chain, cycle, wrong-volume,
  directory-entry, read-failure, FAT12 cross-sector, volume-boundary and
  overflow cases.

Evidence:

- `cargo test -p nova-filesystem`: 93 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 865 passed, 0 failed in 44
  suites.
- Host, freestanding and block-test-feature kernel Clippy with `-D warnings`:
  pass.
- Local `boot-test --all`: all six entries passed with a temporary external
  QEMU memory-size adjustment; the committed harness is unchanged. The block
  log reports FAT12, FAT16 and FAT32 file sizes, chain lengths, read counts,
  FNV-1a checksums and head bytes; all match the independent expected content.
  Each variant rejects `BADCHAIN.BIN` with `bad-cluster`.
- Disposable image SHA-256 before and after the block test:
  `f6a4ac8e11f95916175e8b179347f0c193049180a59e4b07ace1a5af1f720096`.
  It is unchanged.
- Candidate ISO: 19,838,976 bytes, SHA-256
  `a18ba9ce7ef1c52898058d12e0ca0037e9c6b9de924025afe2369720461105e9`.
  It was not promoted. The known-good ISO remains 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- ISO staging and final allowlist checks passed: only boot, kernel and
  boot-catalogue files are present. Branding, badge and documentation assets
  remain absent from the ISO.
- CI runs: directory metadata validation run `49443455012` at `442c70b`
  passed all six jobs; file reading run `49444770796` at `c1528f6` passed all
  six jobs after the language-summary refresh. Intermediate run `49444747970`
  at `1941a5f` failed host language checks only, and the fix was the generated
  summary refresh in `c1528f6`.

The design, API, bounds and limits are in
[documentation/filesystems/FAT-FILE-READING.md](documentation/filesystems/FAT-FILE-READING.md).
At that milestone no volume was mounted, no VFS or path resolution existed,
no FAT copy was compared or repaired and no write command existed. Path
resolution is provided by the close-out below. Physical hardware has not
verified this change.

## Read-only FAT path resolution close-out

Read-only path resolution is implemented in `nova_filesystem::fat::path` on
top of the validated directory, table and file layers.

What changed:

- `resolve_path` and `resolve_path_utf16` validate an absolute `/` path in a
  no-allocation first pass, then resolve it iteratively against root and
  nested validated directories. Path syntax rejects empty and relative paths,
  `.` and `..`, NUL and unpaired UTF-16 surrogates. Limits are 1024 input units
  (`MAX_PATH_LENGTH`), 32 components and 255 UTF-16 units per component.
- Long names compare as UTF-16 code units with ASCII-only `A` to `Z` folding;
  surrogate pairs compare exactly. Short names use the validated 8.3 base and
  extension with ASCII-only folding, and high OEM bytes are not mapped to
  Unicode. No Unicode normalization, full case folding or locale rule is
  claimed. Entries match by long or short name; the first matching entry in
  directory order wins.
- A crate-private early-stop directory visitor reuses the existing parser,
  validation and chain checks. Lookup stops at the first match and does not
  read later directory sectors. Failed lookups, traversal through regular
  files, opening directories or root, malformed directory chains and
  malformed file chains return distinct typed errors; `ResolvedPath` and
  `DirectoryEntry` private fields prevent fabricated entries.
- `open_file_path` and `open_file_path_utf16` call `FatTable::open_file` only
  for a resolved regular file, preserving complete pre-read chain validation,
  exact declared size and partition bounds. Failed lookups never call
  `open_file` and never read file-content sectors.

Evidence:

- `cargo test -p nova-filesystem`: 107 passed, 0 failed (14 new path tests).
- `cargo test --workspace --exclude nova-kernel`: 879 passed, 0 failed in 44
  suites.
- Host, freestanding and block-test-feature kernel Clippy with `-D warnings`:
  pass.
- `cargo fmt --all -- --check`, `nova check`, `nova verify`: pass.
- Local `boot-test --all`: all six entries passed with a temporary external
  QEMU memory-size adjustment; the committed harness is unchanged. For FAT12,
  FAT16 and FAT32 the block log reports six resolved paths through
  `open_file_path` with matching sizes, chain lengths, read counts, checksums
  and head bytes, and seven failed paths with the expected reasons. The
  disposable image SHA-256 before and after the block test was
  `eaf2e7aa554b7a90eda665f6c20fba478455bfbe0180f9e3b459876926516bb4` and was
  unchanged.
- Candidate ISO: 20,078,592 bytes, SHA-256
  `138c19196dc6b5ef0d382b87a7a937933df6c070458b0b6fb5a137c0aa0fb87e`.
  It was not promoted. The known-good ISO remains 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- ISO staging and final allowlist checks passed; branding, badge and
  documentation assets remain absent from the ISO.
- GitHub Actions run `49450221718` at `c7b9e1d` passed all six jobs: Ubuntu,
  Windows and macOS host checks, Linux and Windows QEMU and the advisory
  FreeBSD check. The QEMU fixture commit `3291643` passed all six jobs in run
  `49450948389`.

The design, API, path semantics, comparison policy, bounds and limits are in
[documentation/filesystems/FAT-PATH-RESOLUTION.md](documentation/filesystems/FAT-PATH-RESOLUTION.md).
No volume is mounted, no VFS, path namespace, file descriptor table or
permissions model exists, no FAT copy is compared or repaired and no write
command exists. Physical hardware has not verified this change.

## Read-only FAT long-name close-out

Bounded long-filename reconstruction is implemented in `nova-filesystem` on top
of the existing directory layer. The full local six-entry QEMU suite passed,
and the disposable image SHA-256 was unchanged. The implementation is
CI-verified at `c0f2969` (run `49432990430`), which passed all six jobs.

What changed:

- `directory.rs` adds `LongName<'a>`, `DirectorySlot<'a>`, `LongNameError`,
  `long_name_checksum` and `MAX_LONG_NAME_UNITS`, plus
  `enumerate_root_directory_with_long_names` and
  `enumerate_cluster_directory_with_long_names`.
- The existing short-name methods keep their signatures. They still validate
  every long-name sequence, so malformed long-name metadata is never silently
  accepted, but they do not expose the long name.
- The parser validates the ordinal, last-entry flag, descending order,
  completeness, short-entry association and stored checksum. It validates the
  attribute, type and first-cluster fields of every slot.
- Names are reconstructed in a fixed 260-unit accumulator and returned as a
  borrowed slice of at most 255 validated UTF-16 code units. Surrogate pairs
  are checked and preserved. Termination and `0xFFFF` padding are validated.
- Sequences can span directory sectors. A deleted slot, volume label, end
  marker, extra long-name slot or missing short entry produces a typed
  `DirectoryError::LongName` with the start slot and the failing slot.
- Non-dot directory entries must have a first cluster. `.` and `..` remain
  valid, including the root `..` reference with cluster zero.

Evidence:

- `cargo test -p nova-filesystem`: 65 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 837 passed, 0 failed, in 44
  suites.
- Host and freestanding Clippy with `-D warnings`: pass.
- Local `nova boot-test --all`: all six entries passed. The block log reports
  short names, long-name code units, summaries and two expected malformed
  rejections, and the disposable image SHA-256 was unchanged.
- Candidate ISO: 19,709,952 bytes, SHA-256
  `704ccd688bbace566199c3579a39d31a8dccf4b2b68a1cd5cb2da10750a2fc52`.
  It was not promoted. The known-good ISO remains 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- ISO staging and final allowlist checks passed: only boot, kernel and
  boot-catalogue files are present. Branding, badge and documentation assets
  remain absent from the ISO.
- GitHub Actions run `49432990430` at `c0f2969` passed all six jobs: Ubuntu,
  Windows and macOS host checks, both QEMU jobs and the advisory FreeBSD check.
- The earlier short-name directory layer is CI-verified at `880e0f8` (run
  `49422208704`), and `7c5ad51` passed run `49423303395`.

The design, entry rules, bounds and limits are in
[documentation/filesystems/FAT-DIRECTORIES.md](documentation/filesystems/FAT-DIRECTORIES.md).
No volume is mounted, no file content is read, no FAT copy is compared or
repaired and no write command exists. Physical hardware has not verified this
change.

## Read-only FAT directory close-out

Read-only FAT12, FAT16 and FAT32 short-entry directory enumeration is
implemented in `nova-filesystem` at `caf0f38`. The full local six-entry QEMU
suite passed. The implementation and this documentation close-out are
CI-verified at `880e0f8` (run `49422208704`), which passed all six jobs.

What changed:

- `crates/filesystem/src/fat/directory.rs` adds `ShortName`, `DirectoryEntry`,
  `DirectorySummary`, `DirectoryEntryError` and `DirectoryError`.
- `enumerate_root_directory` uses the fixed root region for FAT12 and FAT16 and
  the validated root cluster chain for FAT32. `enumerate_cluster_directory`
  validates a subdirectory chain before reading its data.
- The parser stops at `0x00`, skips deleted (`0xE5`), long-name and volume-label
  slots, reports `.` and `..`, and returns short 8.3 names as OEM bytes. The
  `0x05` first-byte escape is returned as `0xE5`; long names are not
  reconstructed.
- First clusters must be zero or inside the validated data region. Non-zero
  directory sizes, reserved attribute bits and non-zero file sizes without a
  cluster are rejected with specific errors.
- Every fixed-root and cluster-data region is bounded by the validated volume
  and partition view. Every read goes through a fresh `BlockReader`; no raw
  device or absolute LBA is visible to the filesystem.
- The QEMU fixture now contains root and subdirectory entries for all three
  variants. FAT12 and FAT16 fixed roots read two sectors; the FAT32 root and
  the FAT12/FAT16 subdirectory exercise multi-cluster traversal.

Evidence:

- `cargo test -p nova-filesystem`: 31 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 803 passed, 0 failed, in 44
  suites.
- Host and freestanding Clippy with `-D warnings`: pass.
- Local `nova boot-test --all`: all six entries passed. The block log reports
  the expected root and subdirectory entries and summaries, and the disposable
  image SHA-256 was unchanged.
- Candidate ISO: 19,605,504 bytes, SHA-256
  `3f56b32f091c8bdfea880d7e6552bc2f95f594940eaeb0263d2a105439bc50ad`.
  It was not promoted. The known-good ISO remains 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- GitHub Actions run `49422208704` at `880e0f8` passed all six jobs: Ubuntu,
  Windows and macOS host checks, both QEMU jobs and the advisory FreeBSD check.
- The normal, exception and page-fault kernels emitted no `[FAT]` marker.

The design, entry rules, bounds and limits are in
[documentation/filesystems/FAT-DIRECTORIES.md](documentation/filesystems/FAT-DIRECTORIES.md).
No volume is mounted, no file content is read, no FAT copy is compared or
repaired and no write command exists. Physical hardware has not verified this
change.

## Read-only FAT table and chain close-out

Read-only FAT12, FAT16 and FAT32 allocation-table entry decoding and bounded
cluster-chain validation are implemented in `nova-filesystem`. The full local
six-entry QEMU suite passed, and GitHub Actions run `49395599140` at `8a33bae`
passed all six jobs: Ubuntu, Windows and macOS host checks, both QEMU jobs and
the advisory FreeBSD check.

What changed:

- `crates/filesystem/src/fat.rs` adds `FatTable`, `Cluster`, `FatEntry`,
  `FatEntryKind`, `ChainSummary` and specific table, entry and chain errors.
  The table borrows the validated `PartitionView` and consumes the existing
  `FatVolume`; it does not duplicate the BPB parser.
- FAT12 reads the exact one or two sectors for the shared packed bytes; FAT16
  decodes little-endian 16-bit entries; FAT32 decodes little-endian 32-bit
  entries and uses only the low 28 bits as a cluster value.
- Copy selection is deterministic: copy 0 for FAT12, FAT16 and mirrored FAT32;
  the validated active FAT when FAT32 mirroring is disabled. Copies are never
  compared or repaired.
- `validate_chain` reads one entry at a time and stops after at most the
  validated data-cluster count. End-of-chain is a normal `ChainSummary`; free,
  reserved, bad, invalid-next, wrong-volume, transport and traversal-limit
  failures are distinct errors. No malformed chain succeeds.
- Every offset, sector and transfer length uses checked arithmetic. Every read
  goes through a fresh `BlockReader` over the partition view, so no absolute LBA
  or raw device is visible to filesystem code.
- The QEMU disposable FAT tables now contain valid and malformed chains. The
  FAT32 fixture disables mirroring, sets active FAT 1 and makes copy 0 differ,
  so the selected-copy line proves the policy.

Evidence:

- `cargo test -p nova-filesystem`: 23 passed, 0 failed.
- `cargo test --workspace --exclude nova-kernel`: 795 passed, 0 failed, in 44
  suites.
- Local `nova boot-test --all`: all six entries passed. The block log reports
  selected copy 0 for FAT12 and FAT16 and selected copy 1 for FAT32, the
  expected entries and chains, a traversal-limit failure and an unchanged
  disposable image SHA-256.
- Candidate ISO: 7,563,264 bytes, SHA-256
  `afd3cfceb0d36c488f2b416e411d59c081c2c24414053ad68d278784bb72ec6b`. It was
  not promoted. The known-good ISO is unchanged at 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- GitHub Actions run `49395599140` at `8a33bae` passed all six jobs: Ubuntu,
  Windows and macOS host checks, both QEMU jobs and the advisory FreeBSD check.
- The normal, exception and page-fault kernels emitted no `[FAT]` marker.

The design, encoding, policy, errors, tests and limits are in
[documentation/filesystems/FAT-TABLE-AND-CHAINS.md](documentation/filesystems/FAT-TABLE-AND-CHAINS.md).
At that close-out no directory or file was accessible; the later directory
layer is recorded above. No volume is mounted, no FAT copy is compared or
repaired and no write command exists. Physical hardware has not verified this
change.

## Phase 5 FAT metadata close-out

*Historical record of the metadata layer. The table and chain layer is above.*

Read-only FAT12, FAT16 and FAT32 volume metadata validation is implemented,
host-tested, QEMU-verified and CI-verified. The local six-entry QEMU suite
passed, including the new FAT checks. GitHub Actions run `49385055055` at
`b4c73bc` passed all six jobs: Windows, Ubuntu and macOS host checks, both QEMU
jobs and the advisory FreeBSD check.

What changed:

- `crates/storage/src/fat.rs` adds `validate(&mut PartitionView<D>)`. It reads
  the boot sector and, for a declared FAT32 volume, the FSInfo and backup boot
  sectors. It reads no FAT table, directory entry or file data.
- The FAT variant comes only from the calculated data-cluster count: below
  4,085 is FAT12, 4,085 through 65,524 is FAT16, and 65,525 or more is FAT32.
  A BPB layout that disagrees with the calculated variant is rejected.
- Geometry uses checked `u64` arithmetic. A volume larger than its partition,
  empty metadata, an empty data region, a zero cluster count or any overflow
  fails with a specific error.
- FAT entry capacity is calculated for packed 12-bit, 16-bit and 32-bit
  entries and must cover `cluster_count + 2` entries.
- FAT32 checks cover `RootEntCnt == 0`, `TotSec16 == 0`, FAT32 size, version
  0.0, root cluster range, reserved BPB bytes, extended flags and active FAT
  when mirroring is disabled.
- A declared FSInfo sector is read and checked for its three signatures, free
  count and next-free value. The values are cached hints, not proof of free
  space. The absent sentinel is not read.
- A declared backup boot sector is read, checked for its signature and compared
  with the primary structural BPB bytes 11 through 63. Boot code and other
  non-structural bytes may differ. A malformed or unreadable declared backup
  rejects the volume; no repair is attempted.
- `FatVolume` has private fields, read-only getters and no public constructor.
  `FatError` keeps transport errors with the metadata region, partition-relative
  LBA and absolute LBA.

Evidence:

- `cargo test -p nova-storage`: 159 passed (13 block, 43 GPT, 21 partition, 12
  generic range, 67 FAT, plus 3 compile-fail doctests).
- `cargo test --workspace --exclude nova-kernel`: 772 passed, 0 failed.
- Local `nova boot-test --all` passed all six entries. The block entry reported
  FAT12 with 47 clusters, FAT16 with 4,096 clusters and FAT32 with 65,525
  clusters; the harness matched every geometry field with its independent
  expected table. The disposable 40 MiB image SHA-256 was unchanged.
- The normal, exception and page-fault kernels emitted no `[FAT]`, `[ATA]`,
  `[STORAGE]`, `[GPT]` or `[PARTITION]` marker.
- Candidate ISO: 7,528,448 bytes, SHA-256
  `b69d2f723af001b3b6b35403ba62e24608db1eff7cf5ab3b6198a2d55743e615`. It was
  not promoted. The known-good ISO remains at 18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.

The design, policy and limits are in
[documentation/storage/FAT-VALIDATION.md](documentation/storage/FAT-VALIDATION.md).
No volume is mounted and no write command exists. The separate filesystem
layer reads FAT tables bounded by the geometry above and now enumerates short
directory entries; see
[documentation/filesystems/FAT-TABLE-AND-CHAINS.md](documentation/filesystems/FAT-TABLE-AND-CHAINS.md)
and
[documentation/filesystems/FAT-DIRECTORIES.md](documentation/filesystems/FAT-DIRECTORIES.md).
Physical hardware has not verified this change.

## Phase 4 item 4 close-out

The storage trust boundaries are hardened, host-tested, QEMU-verified and
CI-verified. GitHub Actions run `49174625686` at `5de02ce` passed all six jobs:
Ubuntu, Windows and macOS host checks, both QEMU jobs and the advisory FreeBSD
check. The implementation is commits `579bb5f` and `b59db55`.

What changed:

- `gpt::PartitionEntry` has private fields and read-only getters. Only the
  parser constructs it, so a caller cannot fabricate a partition range. A
  `compile_fail` doctest proves the rule.
- `PartitionView` has one constructor, `new(device, &PartitionEntry)`.
  `from_range` was removed, and `range::BlockRange` now covers arbitrary
  bounded ranges. A range accepts LBA 0 and LBA 2, makes no GPT claim and
  cannot become a partition view.
- `gpt::parse(reader, &mut PartitionList)` replaced the visitor. The list is
  caller-owned bounded storage of 128 entries. The parser clears it first and
  leaves it empty on every error, so no consumer can see a partial table.
- The entry-array CRC is recalculated over exactly the bytes that build the
  list. A device that changes those bytes produces
  `GptError::EntryArrayChanged` and an empty list.
- `GptError::BothCopiesFailed` keeps both `ReadError` values with both LBAs.
  `CopyStatus` reports `PrimaryOnly` or `BackupOnly` with a `CopyDefect` of
  `Invalid` or `Unreadable`.
- Entry extension bytes above 128 are covered by the array CRC and never
  interpreted. An unused entry must be zero across its whole declared size.

Evidence:

- `cargo test -p nova-storage`: 91 passed (13 block, 43 GPT, 21 partition, 12
  generic range, plus 2 compile-fail doctests).
- `cargo test --workspace --exclude nova-kernel`: 704 passed, 0 failed.
- QEMU `nova boot-test --all`: all six entries passed. The block log shows
  `[PARTITION] Generic range accepted: 510 blocks from LBA 2.` and the four
  unchanged payload checksums. The disposable image SHA-256 was identical
  before and after boot.
- Normal, exception and page-fault kernels contain no `[GPT]` or `[PARTITION]`
  marker.
- Candidate ISO: 19,298,304 bytes, SHA-256
  `745197208e92be94cec79c9648a3c13fa6322674fe28155d2397f6cf92b61989`. It was
  not promoted over the known-good ISO.

The design, error shape and limits are in
[documentation/storage/GPT.md](documentation/storage/GPT.md) and
[documentation/storage/PARTITION-VIEW.md](documentation/storage/PARTITION-VIEW.md).
No partition is mounted, no filesystem exists and no write command exists.
Physical hardware has not verified this change.

## Phase 4 item 3 close-out

*Historical record of item 3. Item 4 removed `from_range`, made
`PartitionEntry` unconstructible and replaced the callback with a
`PartitionList`.*

Bounded read-only partition access is implemented, host-tested and
QEMU-verified. The public entry point is
`nova_storage::partition::PartitionView`.

What changed:

- `PartitionView::new(device, &entry)` and `from_range(device, first, last)`
  reject an inverted range, a range that starts in the protective MBR or
  primary header, a range outside the parent device and a block-count
  overflow. The derived geometry is checked by `Geometry::new`.
- The view copies the parent block size, transfer limit and buffer alignment
  and reports the partition block count and byte capacity, not the disk
  capacity.
- `read_block` rejects a mis-sized buffer and a relative LBA at or past the
  partition end before it calls the transport. The absolute LBA is computed
  with `checked_add`. A transport error keeps both LBAs and the original
  error.
- `BlockReader::into_inner` returns the transport after GPT validation, so the
  view owns the parent geometry. The view never exposes its transport and has
  no write method.
- The GPT visitor now runs only after the complete selected entry array passes
  validation. The parser makes two streaming passes: one to validate, one to
  re-read and call back. A malformed late entry, a malformed unused entry or
  a disagreement between copies now produces an error with zero callbacks.
- A transport error outranks a malformed-table result when both GPT copies
  fail. A copy that cannot be read while the other copy is valid is reported
  through `CopyStatus::PrimaryOnly` or `BackupOnly`.

Evidence:

- `cargo test -p nova-storage`: 63 passed (13 block, 30 GPT, 20 partition).
- `cargo test --workspace --exclude nova-kernel`: 676 passed, 0 failed.
- The block-test boot parsed the disposable GPT, then read partition-relative
  blocks 0, 255 and 510 of `NOVA-DATA` and the whole 511-block payload. The
  harness recomputed the four FNV-1a values from the image and they matched.
  It also required the out-of-range and cross-boundary rejections.
- The disposable image SHA-256 was identical before and after boot.
- The normal kernel contains no `[PARTITION]` marker; the build and the boot
  harness reject that prefix outside the block entry.

The design, geometry rules, error shape and limits are in
[documentation/storage/PARTITION-VIEW.md](documentation/storage/PARTITION-VIEW.md).
No partition is mounted, no filesystem exists and no write command exists.
Physical hardware has not verified this change. GitHub Actions run `49169246574`
at `de29482` passed the Windows, macOS and Ubuntu host checks, both QEMU jobs
and the advisory FreeBSD job.

## Phase 4 item 2 close-out

*Historical record of item 2. Item 4 replaced the callback with a
`PartitionList` and made `PartitionEntry` unconstructible.*

Read-only GPT validation is implemented, host-tested and QEMU-verified. The
public entry point is `nova_storage::gpt::parse`, which consumes the generic
`BlockReader` and reports validated `PartitionEntry` values to a callback.

Evidence:

- 22 GPT host tests and 34 `nova-storage` tests passed at this close-out. They
  cover valid primary and backup copies, empty and unused entries,
  primary-only and backup-only recovery, disagreement, MBR failures, header
  fields and CRC, entry-array CRC across blocks, partition ranges, overlap,
  duplicate GUIDs, malformed UTF-16, unused-entry data and 4096-byte logical
  blocks. Phase 4 item 3 added eight more GPT tests and the partition view;
  the suite now has 63 tests.
- The consolidated block-test boot parsed the disposable GPT through ATA. The
  log reported the protective MBR, both headers, both-valid status, the usable
  range, `NOVA-BOOT` and `NOVA-DATA`. The harness verified the image SHA-256
  before and after boot.
- The normal kernel contains no `[GPT]` marker. The build rejects GPT code in
  the normal kernel.

The design, recovery policy and limits are in
[documentation/storage/GPT.md](documentation/storage/GPT.md). No partition is
mounted, no copy is repaired and no write command exists. GitHub Actions run
`49139170006` passed the Windows, macOS and Ubuntu host checks, both QEMU jobs
and the advisory FreeBSD job. Physical hardware has not verified this change.

## Workspace maturity

The repository contains a Rust workspace with 23 members. The kernel, boot-protocol, graphics, memory, scheduler, syscall, ELF and process crates contain working, tested code. The other subsystem crates are compile-only scaffolds unless their individual implementation and tests establish otherwise.

A workspace member or directory is not evidence that a subsystem is implemented.

## K4 close-out

K4.12, K4.13, K4.14 and K4.15 are complete and QEMU-verified on 2026-12-12.
K4 is formally complete. The detailed record is
[documentation/reports/K4-COMPLETION-REPORT.md](documentation/reports/K4-COMPLETION-REPORT.md).

Current validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 522 passed, 0 failed |
| Host Clippy, all targets except the kernel, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova check` | Pass |
| `nova verify` | Pass |
| Normal QEMU boot | Pass |
| Exception QEMU boot | Pass |
| Page-fault QEMU boot | Pass |
| ISO build and validation | Pass |

QEMU evidence:

- Four ELF images load at `0x6000000000`, `0x6001000000`, `0x6002000000`
  and `0x6003000000`, with separate roots and stacks.
- Process A exits with status 7. Process B faults on A's base with error `0x4`.
  Two further processes fault when writing A's and B's bases with error `0x6`.
  Process C faults on the kernel image with error `0x5`. Process D faults on a
  write to its code with error `0x7`.
- `UD2` and execution from the NX stack are contained.
- The allocator is at 279 frames before and after all process tests. Each
  process releases 10 frames; three repeated lifecycles also return to 279.
- The malformed and oversized ELF images leave no frames behind.
- Switch, preemption and tick tests still pass after the process tests.

K4 close-out sizes:

| Artifact | Size |
| --- | --- |
| `nova-kernel` | 3,165,200 bytes |
| ISO staging root | 6,716,846 bytes |
| Candidate ISO | 7,102,464 bytes |
| K4.11 baseline kernel | 2,863,632 bytes |
| K4.11 baseline ISO | 6,801,408 bytes |

Limits: one processor, sequential user execution, kernel mapped in every user
space (no KPTI), no filesystem, no dynamic linking, no process-creation
syscall, no signals, no demand paging, no out-of-memory injection, no
SMP and no physical-hardware verification.

## Phase 3 close-out

D3.1 through D3.6 are complete and QEMU-verified. The local close-out review
passed on 2026-12-13 from `1f66edc` plus the changes now committed at
`413e4a3`. The review checked ACPI validation, ECAM bounds, BAR sizing and restore, resource
overlap and ownership, driver matching and cleanup, MSI mask and restore, DMA
timeout safety, ATA IDENTIFY parsing, read validation and ordinary-boot
isolation. No new functional defect was found in those paths. The stale
baseline, counts, CI description and artifact sizes were corrected, and the
Windows boot harness was repaired. The harness evidence is in the
[Phase 3 close-out report](documentation/reports/PHASE-3-CLOSEOUT.md).

The harness repair is committed. GitHub Actions run `49133378534` passed the
Windows and Linux QEMU jobs and the advisory FreeBSD check; its three host jobs
failed only the stale language summary. That summary was regenerated, and run
`49139170006` then passed all six jobs.

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 647 passed, 0 failed |
| `nova-storage` host tests | 34 passed (12 block, 22 GPT) |
| GitHub Actions run `49139170006` | All six jobs passed |
| `nova-drivers` host tests | 60 passed |
| `nova-acpi` host tests | 47 passed |
| Host and freestanding Clippy, `-D warnings` | Pass |
| `nova check` | Pass |
| `nova verify` | Pass |
| Language summary check | Pass |
| Python tooling compile check | Pass |
| Consolidated four-entry build and six-test boot suite | Pass |
| Driver and DMA QEMU modes from the normal entry | Pass |

The current consolidated test ISO is:

| Build | Size | SHA-256 |
| --- | ---: | --- |
| Consolidated four-entry candidate | 19,259,392 bytes (18.37 MiB) | `ea2d5c427b4c6b093528057be258cf4f2fba371fb0a89745b44c6bc2c6b70544` |

It contains four independently compiled kernels:

| Kernel | Size | SHA-256 |
| --- | ---: | --- |
| `nova-kernel-normal` | 3,734,744 bytes | `89c2c7931029e183b8c6ed48c21e92d1b3a4d5eefac9955edb498e5439c7869c` |
| `nova-kernel-exception` | 3,750,256 bytes | `5513cfb645ca55e6e3bdc039100c6dd695542bacd11c2bea2387fa20bb0a90a9` |
| `nova-kernel-page-fault` | 3,734,936 bytes | `e3cc4818979873d8344ba64fcba2a51002c158da85c45cf2fbef976575e4e67c` |
| `nova-kernel-block` | 4,099,552 bytes | `1ec90b589b297d8f73e0ee0f9e1feb07e0c89f09e48172f3c7e675033b78dc39` |

The ISO contains the Limine UEFI boot files, one Limine configuration with four
menu entries, and the four kernels. The build rejects a normal kernel that
contains test-only markers, ATA code, the generic-storage marker or a GPT
marker.

QEMU evidence:

- All four Limine entries boot from the same ISO: normal, exception,
  page-fault and block device. The block entry was loaded from the expected
  kernel path, not selected by fallback.
- q35 normal: 5 PCI devices; ECAM 256 buses and 5 matching devices; 3 BAR
  resources claimed; no ATA access. The harness requires the absence of
  `[ATA]` and `[STORAGE]` serial output.
- q35 `edu`: ID `0x10000ed`, liveness `0x5a5aa5a5`, MSI vector `0x60`, one
  acknowledged interrupt, 4096-byte DMA round trip, bus master restored and
  frame released.
- i440fx disposable disk from the block entry: 2048 sectors; the generic
  `[STORAGE]` reader reported 2048 blocks of 512 bytes; first, middle and last
  sector checksums matched; bounds and empty requests rejected; image SHA-256
  unchanged.
- The same block entry validated the protective MBR, primary and backup GPT
  headers, both entry arrays and two named partitions (`NOVA-BOOT` and
  `NOVA-DATA`). QEMU reported copy status `both valid`, partition count 2 and
  usable LBA range 34 through 2014. The image stayed unchanged.
- From Phase 4 item 3 the block entry also reads `NOVA-DATA` through its
  bounded partition view: relative blocks 0, 255 and 510, all 511 payload
  blocks, and rejected out-of-range and cross-boundary requests. The harness
  compares the checksums with the generated image, so a wrong mapping fails.

Known-good promotion:

- Current known-good: `build/known-good/nova-os-uefi-working.iso`,
  18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
  It predates Phase 4 items 1 and 2.
- The new candidate was **not** promoted. Promotion was not run, so the
  known-good remains the earlier validated image.
- `build/candidate/nova-os-uefi-previous.iso` and the prior known-good backup
  were preserved.

The promotion command independently validates the ISO structure, checks the
candidate hash and boot-test evidence, copies the previous known-good to the
backup path, verifies that copy, stages the candidate, replaces the working
ISO and verifies the final hash. A failed promotion restores the previous
known-good.

Limits: one `edu` device, one MSI route, no IOMMU, one 4 KiB DMA buffer, one
ATA primary master in the block-test menu entry, GPT revision 1.0 only, no
partition mount, no writes, no filesystem and no physical-hardware test.

## Earlier verified baseline

The K1 physical-memory milestone review recorded:

- Rust formatting and the freestanding kernel check passed.
- 159 unit tests passed: 106 graphics and 53 memory.
- The UEFI ISO build passed.
- The QEMU/OVMF boot test passed, including memory-map validation, frame allocator initialization, allocation, release, verification and PCI discovery.
- The controlled exception test ran in QEMU: `UD2` produced vector 6 with
error code 0 and the kernel code segment, and the handler halted safely.
- IST stack probes reported stack pointers inside the NMI, double-fault and
machine-check stacks.
- A real NMI, double fault and machine check were not generated; only the
stack-selection mechanism was tested.
- Physical hardware was not tested by NOVA.

## K4.11 user process model

K4.11 is complete and QEMU-verified on 2026-12-12. The ring-3 test runs in its
own address space and as a scheduler user task.

New code:

- `kernel/src/arch/x86_64/process.rs`: private root, shared kernel and HHDM
  entries, user leaves, CR3 switch and verification.
- `paging::switch` accessors for the active root and HHDM offset.
- `nova-sched`: `TaskKind`, `add_user` and 3 new tests.
- `kernel/src/sched.rs`: process task D, process entry context and boot
  checks.
- The boot harness requires the process markers.

QEMU evidence:

- Root `0x178000`, code frame `0x17c000`, stack frame `0x17d000`.
- CR3 switched from `0x164000` to `0x178000` and back.
- Exit code 7, task D finished as a user task, process test passed.
- Switch, preemption and tick tests still pass; 5 ticks at 97 Hz.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 469 passed, 0 failed |
| Scheduler crate tests | 22 |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- The process has its own page-table root.
- Kernel and HHDM mappings stay reachable after the switch.
- The user task is a scheduler record with kind `User`.
- The exit path returns to the kernel root and the boot context.

Limits:

- One hand-built process. No loader, teardown or frame release.
- The kernel is shared with the process and the code page is writable.
- No process list, signals or floating-point state.
- One processor. Physical hardware was not tested.

## K4.10 user mode

K4.10 is complete and QEMU-verified on 2026-12-12. A ring-3 program calls
syscalls and exits back to the kernel.

New code:

- GDT ring-3 segments at selectors `0x38` and `0x40`.
- A DPL 3 syscall gate. The encoding lives in `nova-cpu` and has a host test.
- `kernel/src/arch/x86_64/user.rs`: the user program, the copy into the code
  page and the `iretq` entry.
- Two user pages mapped before the CR3 switch: code at `0x6000000000`, stack
  at `0x6000001000`. The layout verifies permissions and frames.
- `SYS_EXIT` in `nova-syscall` and the kernel exit path in `sched.rs`.
- The boot harness requires the ring-3 start and pass markers.

QEMU evidence:

- `[MEMORY] User window mapped: 2 pages at 0x6000000000.`
- `[USER] Exit code: 7` and `[USER] Ring-3 test passed.`
- The switch, preemption and tick tests still pass; 5 ticks at 96 Hz.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 466 passed, 0 failed |
| CPU crate tests | 33 |
| Syscall crate tests | 9 |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- User code runs with CPL 3.
- Two syscalls return the expected results to user mode.
- A syscall returns from ring 0 to ring 3.
- `SYS_EXIT` returns control to the kernel with the right code.

Limits:

- One fixed program at one fixed address. No loader or per-process page table.
- The kernel stays mapped in the same page table.
- The code page is writable and executable.
- No pointer validation, user scheduler task or floating-point state.
- One processor. Physical hardware was not tested.

## K4.9 syscall entry

K4.9 is complete and QEMU-verified on 2026-12-12. Kernel code can enter the
kernel call table through `int 0x80`.

New code:

- `crates/syscall`: call numbers, results and a dispatch table with 8 host
  tests.
- `kernel/src/arch/x86_64/syscall.rs`: gate installation, assembly stub, Rust
  handler and the caller helper.
- `kernel/src/main.rs` installs the gate before the scheduler test.
- `kernel/src/sched.rs` runs four direct calls and calls `SYS_ADD` from both
  preemptible task loops.
- The boot harness requires the syscall markers.

QEMU evidence:

- Ping `0x41564f4e`, add 42, version `0x409`.
- One unknown number returned `u64::MAX` and counted one error.
- 1952 calls from the preemptible loops.
- The scheduler and preemption tests still passed; 5 timer ticks at 97 Hz.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 464 passed, 0 failed |
| Syscall crate tests | 8 |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- A gate call reaches the handler with the correct arguments.
- Valid calls return the expected results.
- An unknown number returns the error value.
- Calls work while timer preemption is active.

Limits:

- Ring 0 only. No user mode or privilege check.
- Plain integer arguments. No pointer validation.
- Three calls. No file, memory, process or time service.
- One processor. Physical hardware was not tested.

## K4.8 interrupt-driven preemption

K4.8 is complete and QEMU-verified on 2026-12-12. The timer interrupt now
switches between two running kernel tasks.

New code:

- `kernel/src/arch/x86_64/interrupts.rs`: the timer handler acknowledges the
  local APIC and then calls `preempt`. Dispatch skips its own acknowledge for
  the timer vector.
- `sched::preempt`: switches from the interrupted task's handler frame and
  updates the current pointer when the task resumes.
- Two preemptible task loops with a one-second progress guard.
- The boot test requires eight switches, the order `B A B A B A B A` and a
  non-zero loop count for both tasks.
- The boot harness requires the preemption markers.

QEMU evidence:

- Eight timer-driven switches in the order `B A B A B A B A`.
- Loop counts A 292125, B 235961.
- Return to boot and a passed preemption test.
- Five timer ticks at 99 Hz after preemption is turned off.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 456 passed, 0 failed |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- Timer interrupts switch tasks without a task call.
- Both tasks make progress between switches.
- A task resumes at the interrupted instruction.
- Preemption turns off after the test and the tick window still passes.

Limits:

- Two tasks only. One processor. No priority or idle task.
- No syscall entry, user mode or floating-point state.
- Preemption runs only during the boot test.
- Physical hardware was not tested.

## K4.7 kernel context switching

K4.7 is complete and QEMU-verified on 2026-12-12. Two kernel tasks run on their
reserved stacks and return to the boot context.

New code:

- `kernel/src/arch/x86_64/context.rs` adds the saved stack pointer, the
  `nova_context_switch` assembly and the first-frame builder.
- `nova_sched::initial_stack_pointer` computes the aligned frame pointer and
  has three new tests. The crate now has 19 tests.
- `kernel/src/sched.rs` adds the two task entries and the switch test.
- The boot harness requires the switch-order and pass markers.

QEMU evidence:

- Entry order `A B A B` with four switches.
- Return to the boot context and a passed switch test.
- Five timer ticks at 97 Hz after the switch test.
- Registers and stack pointers survived every switch.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 456 passed, 0 failed |
| Scheduler crate tests | 19 |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- The two tasks enter in the expected order.
- Registers and stack pointers survive each switch.
- The boot context resumes and checks the result.
- A wrong selection fails the boot test.

Limits:

- Cooperative switch only. Timer interrupts do not switch tasks.
- No preemption, idle loop, user mode or floating-point state save.
- One bootstrap processor. Physical hardware was not tested.

## K4.6 calibrated timer and single-core scheduling

K4.6 is complete and QEMU-verified on 2026-12-12. The local APIC timer now
produces a calibrated 100 Hz tick, and a round-robin scheduler selects kernel
task records.

New code:

- `crates/time` adds PIT calibration, frequency and tick-count arithmetic and
  now has 12 tests.
- `crates/sched` is a round-robin policy with a fixed task table and 16 tests.
- `kernel/src/arch/x86_64/interrupts.rs` measures the TSC with PIT channel 2,
  measures the local APIC timer with a masked one-shot count, and starts and
  stops the calibrated tick.
- `kernel/src/sched.rs` creates three kernel tasks with 16 KiB reserved stacks
  and runs the policy and timed tick tests.
- The boot harness requires the calibration and scheduler markers.

QEMU evidence:

- TSC 3.0966 GHz, local APIC timer 62.84 MHz.
- 628,418 counts per tick at 100 Hz.
- Round-robin order `B C A B C`; finishing A leaves `B C`.
- Five real timer ticks in the timed window, observed rate 98 Hz.
- The test stopped the tick and disabled interrupts.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 453 passed, 0 failed |
| Scheduler crate tests | 16 |
| Time crate tests | 12 |
| IRQ crate tests | 13 |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- The tick interval comes from a measured clock.
- The measured rate is within the accepted range.
- Ready tasks are selected in round-robin order.
- A finished task is skipped.
- The boot test fails on a missing tick, a wrong order or a wrong rate.

Limits:

- No context switch or preemption. Task stacks are reserved but unused.
- No idle loop. The tick stops after the test.
- Only the bootstrap processor is tested. Physical hardware was not tested.

## K4.5 general IRQ registration and dispatch

K4.5 is complete and QEMU-verified on 2026-12-12. Device vectors now go
through a registry instead of a hard-coded match.

New code:

- `crates/irq` is a `no_std` registry with one atomic handler slot per vector
  and 13 host tests. It rejects exception vectors, the spurious vector and
  duplicate registrations.
- `kernel/src/arch/x86_64/interrupts.rs` registers the timer and PIT handlers,
  proves the registry rules at boot, dispatches through the registry and
  acknowledges the local APIC after a handled or unhandled vector.
- The boot harness requires the registration and dispatch markers.

QEMU evidence:

- Registered vectors: 2 (`0x50` timer, `0x51` PIT).
- Registration checks passed.
- Registry dispatch counts matched the handlers: timer 3, I/O APIC 10.
- Spurious 0, unhandled 0.
- The test masked both sources and disabled interrupts before boot continued.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 430 passed, 0 failed |
| IRQ crate tests | 13 |
| APIC crate tests | 16 |
| ACPI crate tests | 20 |
| Memory crate tests | 238 |
| CPU crate tests | 32 |
| Time crate tests | 5 |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- A device vector can be registered, removed and reused.
- Duplicate and reserved-vector registrations are rejected.
- Registered handlers run through the shared entry frame.
- The kernel owns local APIC EOI after dispatch.
- Dispatch counters match handler counters in the boot test.

Limits:

- One handler per vector; there are no shared interrupt lines.
- No device driver uses the registry yet.
- Interrupts are disabled after the test; no scheduler tick exists.
- The local APIC timer is not calibrated.
- Only the bootstrap processor is tested. Physical hardware was not tested.

## K4.4 local APIC timer and controlled I/O APIC routing

K4.4 is complete and QEMU-verified on 2026-12-12. NOVA delivers real device
interrupts through the IDT and acknowledges them at the local APIC.

New code:

- `kernel/src/arch/x86_64/interrupts.rs` masks the legacy PIC and APIC sources,
  starts the local APIC timer, routes PIT IRQ0 through the I/O APIC, and runs a
  bounded delivery test.
- `kernel/src/arch/x86_64/idt.rs` adds three interrupt stubs, a register-saving
  common frame, gate installation and the Rust bridge.
- `crates/time` becomes a tested PIT model with 5 tests.
- `crates/apic` adds redirection and timer LVT encoders and now has 16 tests.

QEMU evidence:

- Local APIC ID 0; one I/O APIC with 24 redirection entries.
- ISA IRQ0 maps to GSI 2 and redirection index 2.
- The local APIC timer delivered 3 ticks at vector `0x50`.
- The PIT route delivered 10 interrupts at vector `0x51`.
- Spurious interrupts: 0.
- The test masked both sources and disabled interrupts before boot continued.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 417 passed, 0 failed |
| APIC crate tests | 16 |
| ACPI crate tests | 20 |
| Memory crate tests | 238 |
| CPU crate tests | 32 |
| Time crate tests | 5 |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- Device interrupts use present interrupt gates with the kernel code selector.
- The timer and PIT paths reach Rust handlers and send local APIC EOI.
- Counts exceed the required minimum with no spurious interrupt.
- All other APIC and I/O APIC sources are masked first.
- Interrupts are disabled after the test.

Limits:

- K4.4 had no general IRQ registration; K4.5 adds the registry.
- Only one PIT route and the local timer are tested. No other device route is
  configured.
- The local APIC timer is not calibrated to a wall-clock rate.
- No scheduler timer or periodic work uses the tick path.
- Only the bootstrap processor is tested. Physical hardware was not tested.

## K4.3 PAT/UC mapping and APIC register access

K4.3 is complete and QEMU-verified on 2026-12-12. NOVA maps the controller
windows as uncacheable device memory and reads the identification registers.
Interrupts remain disabled.

New code:

- `crates/cpu/src/pat.rs` decodes `IA32_PAT` entries and updates one entry. It
  has 7 host tests.
- `crates/memory` adds `PageCacheMode` and `map_with_cache_mode`.
- `crates/apic` adds the fixed virtual window and identification decoders.
- `kernel/src/arch/x86_64/pat.rs` programs entry 4 as uncacheable and verifies
  it.
- `kernel/src/arch/x86_64/paging/apic_mmio.rs` maps 33 pages with guard pages
  before the CR3 switch.
- `kernel/src/arch/x86_64/apic.rs` reads the controller registers after the
  switch.

QEMU evidence:

- `IA32_PAT` changed from `0x10500070406` to `0x10000070406`. Entry 4 was
  write-protected and is now uncacheable. Entry 5 stayed write-combining.
- Local APIC ID 0, version `0x14`, 5 LVT entries and no EOI suppression.
- Spurious vector `0xff`; the local APIC is software-enabled. Task priority is
  class 0, subclass 0.
- One I/O APIC at `0xfec00000`: ID 0, version `0x20`, 24 redirection entries
  and GSI base 0.
- The boot-test markers include the PAT setup and every register-read result.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 410 passed, 0 failed |
| APIC crate tests | 14 |
| ACPI crate tests | 20 |
| Memory crate tests | 238 |
| CPU crate tests | 32 |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- PAT entry 4 is uncacheable and read back successfully.
- Every APIC window maps with the PAT bit and clear PWT and PCD.
- Both guard pages stay unmapped.
- Local and I/O APIC registers are read and checked against the MADT.
- Interrupts remain disabled.

Limits:

- No APIC interrupt or timer register is written.
- No I/O APIC redirection entry is written and no IRQ is routed.
- x2APIC mode is rejected.
- Physical hardware was not tested.

## K4.2 local APIC and I/O APIC groundwork

K4.2 is complete and QEMU-verified on 2026-12-12. NOVA validates the APIC base
MSR and the controller MMIO windows that the MADT reports.

New code:

- `crates/apic` is a new 19th workspace member. It decodes
  `IA32_APIC_BASE`, local and I/O APIC version formats, and validates one-page
  MMIO windows. It has 12 host tests.
- `kernel/src/arch/x86_64/apic.rs` reads CPUID, reads `IA32_APIC_BASE`, compares
  it with the MADT address and checks every I/O APIC window.

QEMU evidence:

- CPUID APIC support is present; x2APIC is not reported.
- `IA32_APIC_BASE` is `0xfee00900`: bootstrap processor, enabled, no x2APIC.
- Local APIC window `0xfee00000`, 4096 bytes.
- 1 I/O APIC window at `0xfec00000` with GSI base 0.
- The groundwork marker passes and interrupts remain disabled.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 399 passed, 0 failed |
| APIC crate tests | 12 |
| ACPI crate tests | 20 |
| Memory crate tests | 236 |
| CPU crate tests | 25 |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- APIC register formats and base decoding are host-tested.
- The local APIC base matches the MADT and the base MSR.
- Every APIC MMIO window validates.
- No controller register is touched and interrupts remain disabled.

Limits:

- No APIC MMIO page is mapped, because PAT/UC mapping is not implemented.
- No APIC register is read or written, and no x2APIC MSR path exists.
- No IRQ is routed and no timer runs.
- Physical hardware was not tested.

K4.3 completed the PAT/UC mapping and register-access work described above.

## K4.1 ACPI MADT discovery and interrupt-controller groundwork

K4.1 is complete and QEMU-verified on 2026-12-12. NOVA validates the ACPI
RSDP, walks the XSDT and reports the interrupt-controller topology from the
MADT. It does not program a controller and does not enable interrupts.

New code:

- `crates/acpi` is a new 18th workspace member. It has 20 host tests for
  RSDP, RSDT, XSDT and MADT validation.
- `crates/boot-protocol` adds the Limine RSDP request and response.
- `kernel/src/arch/x86_64/acpi.rs` converts the RSDP HHDM address to physical,
  checks every ACPI page against the memory map and live page tables, copies
  the tables into 128 KiB of static storage, and parses them.

QEMU evidence:

- RSDP revision 2 with a valid checksum; root table is the XSDT.
- The XSDT lists 6 tables; the MADT is 120 bytes.
- Local APIC base `0xfee00000`, 1 local APIC entry, 1 enabled local APIC.
- 1 I/O APIC at `0xfec00000` with GSI base 0.
- 5 interrupt source overrides and a legacy 8259 pair flag.
- The topology marker passes, and interrupts remain disabled.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 387 passed, 0 failed |
| ACPI crate tests | 20 |
| Memory crate tests | 236 |
| CPU crate tests | 25 |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- The RSDP and root table are validated, not trusted.
- The MADT describes the controller topology with local and I/O APIC data.
- The kernel reads no controller register and changes no interrupt state.
- The boot harness requires the ACPI markers.

Limits:

- The local APIC and I/O APIC are not initialized.
- No IRQ is routed, no timer is selected and `IF` remains clear.
- Only RSDP, root tables and MADT are parsed. The DSDT, FADT, MCFG and ACPI
  namespace are later work.
- NMI, SAPIC and ARM GICC entries are skipped.
- Root table and MADT copies are limited to 64 KiB each.
- Physical hardware was not tested.

Next milestone was K4.2; it is now complete.

## K3.4 kernel layout, protection and heap

K3.4 is complete and QEMU-verified on 2026-12-12. NOVA runs on its own page
tables with a documented kernel virtual layout, permissions for each kernel
section and a bootstrap heap.

New code:

- `crates/memory/src/paging/layout.rs` defines six regions, the permission
  policy, the fixed heap window and 11 host tests. It touches no page table.
- `crates/memory/src/heap.rs` is a 64-byte block bitmap allocator with 9 host
  tests for allocation, alignment, exhaustion, reuse and invalid release.
- `kernel/linker.ld` exports the image, text, rodata, data and bss boundaries
  and aligns the end of bss to a page.
- `kernel/src/arch/x86_64/paging/layout.rs` validates the layout and protects
  all image pages. The K3.4 close-out had 617; the current K4.4 image has 667
  protected pages. The heap and its guards are checked before CR3 is loaded.
- `kernel/src/heap.rs` initializes the heap and runs a write, read, release and
  reuse self-test after the switch.

QEMU evidence:

- The layout validated with 6 regions: 53 text pages, 10 rodata pages, 1 boot
  request page and 553 data and bss pages.
- 256 heap pages were mapped at `0xffff900000000000`; both guard pages did not
  translate.
- The heap reported 1,048,576 bytes free, passed its self-test and restored
  the free count.
- The switch owned 14 page-table frames: 11 for the clone and 3 for the heap.
  CR3 became `0x162000`.
- PCI found 5 devices, the framebuffer rendered and the kernel stayed alive.

Validation:

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 367 passed, 0 failed |
| Memory crate tests | 236, including 156 paging, 11 layout and 9 heap tests |
| CPU crate tests | 25 |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal, exception and page-fault ISO builds and boots | Pass |

Exit criteria:

- The kernel uses a documented virtual layout: the layout page records the
  address map, policies, linker symbols and limits.
- Heap allocation and release pass host tests and a QEMU boot test.
- Protection boundaries are enforced by page permissions, not convention:
  every image page is set and each region start is translated again and
  compared with its policy.
- The framebuffer fallback path still works: the framebuffer rendered after
  the switch.

Limits:

- Permissions are checked by translation. A deliberate write to read-only
  text or to a guard page was not attempted, because a real fault halts.
- The heap is fixed at 1 MiB and has no growth path.
- Release needs the original size; there is no `alloc` crate integration and
  no lock. Early boot is single-core with interrupts disabled.
- Only the heap has guard pages. Kernel stacks are not guarded.
- Physical hardware was not tested.

Next milestone was K4.1; it is now complete.

## K3.1 virtual memory foundations

K3.1 is implemented on commit `f8a8c07`.

The K3.1 local validation reported:

- 242 workspace tests passed and none failed: 116 memory tests (including 55
  paging tests) and 106 graphics tests.
- Rust formatting, the host Clippy check and the freestanding Clippy check
  passed.
- The UEFI ISO build passed for the normal kernel and the exception-test kernel.
- QEMU showed the paging capability report, the active-state report and
  `Active paging validation passed.` The report showed a 40-bit physical width,
  2 MiB pages supported, and 1 GiB pages, PCID and LA57 not supported.
- The launcher started the VM and the guest reached `NOVA kernel is alive.`

That test count is the K3.1 report. As a separate check, this documentation
reconciliation ran `cargo test --workspace` on `8f46067` and observed the same
result: 242 passed and 0 failed. The reconciliation did not repeat the ISO build
or the QEMU boot; those results above come from the K3.1 validation and from
GitHub Actions, not from a new local boot.

GitHub Actions evidence:

- Run 48843107728 for K3.1 commit `f8a8c07` completed successfully.
- Run 48853117193 (run 96) for `main` commit `8f46067` completed successfully.
  All jobs passed: host checks on Windows, Ubuntu and macOS; QEMU boot
  validation on Windows and Linux; controlled exception validation; and the
  advisory FreeBSD tooling check.

Current limitations:

- NOVA writes CR3 once, in the K3.3-D verified switch. It does not write CR0,
  CR4 or EFER.
- From K3.3-D NOVA runs on page tables that it owns. Limine's tables stay
  allocated and unchanged, so the saved CR3 value remains a valid fallback.
- The crate-level map, unmap and protect API exists. The kernel exposes no
  public mapping API yet, and no kernel mapping path calls TLB invalidation.
- K3.4 later added the kernel virtual layout, protection boundaries and a
  bootstrap heap.
- The page-fault handler reports a fault and halts. It does not repair a
  fault, load a missing page or resume the faulting instruction.
- Physical hardware was not validated.

## K3.3 paging milestone close-out

K3.3 is complete. NOVA owns its page tables, runs on them, invalidates cached
translations and reports page faults. Full validation passed on 2026-12-12.

### Sub-milestones

| Step | Result | Commit |
| --- | --- | --- |
| K3.3-A and K3.3-B: ownership registry, reservations, kernel store, self-test | Complete | `1e592b2` |
| K3.3-C: clone of the kernel image and HHDM root entries | Complete | `669bb4a` |
| K3.3-D: verified CR3 switch with fallback | Complete | `06d1d6a` |
| K3.3-E: TLB invalidation, page and full address space | Complete | `6ab410a` |
| K3.3-F: page-fault handler and controlled fault | Complete | `35f448c` |
| K3.3-G: full validation and close-out | Complete | close-out commit |

### Validation

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 347 passed, 0 failed |
| Memory crate tests | 216, of which 145 are paging tests |
| CPU crate tests | 25, including 5 page-fault decoder tests |
| Host Clippy, all targets, `-D warnings` | Pass |
| Freestanding Clippy, `-D warnings` | Pass |
| `nova verify` | Pass |
| `nova languages --check` | Pass |
| Normal ISO build and QEMU boot | Pass, with no `[EXCEPTION]` or `[TEST]` line |
| Exception-test ISO build and boot | Pass |
| Page-fault-test ISO build and boot | Pass |

QEMU evidence:

- The clone owns 11 frames. 11 live addresses were verified before and after
  the CR3 switch.
- CR3 moved to the NOVA-owned root at `0x1000` and stayed there.
- The controlled fault reported CR2 `0xffffc80000000000`, vector `0xe` and
  error code `0x0`.
- PCI enumeration found 5 devices, the framebuffer rendered, and the kernel
  stayed alive.

### Exit criteria

- Page-table tests cover map, unmap, protect, permissions and conflicts: 145
  paging tests pass.
- QEMU demonstrates page-fault handling: the controlled #PF build reports CR2
  and every decoded error-code field.
- NOVA-owned tables are active after the switch. Limine's tables stay
  allocated and unchanged, so the saved CR3 value remains a valid fallback.
- The framebuffer is one of the 11 checked addresses and stays valid across
  the switch.

### Limits at close-out

- Physical hardware was not tested.
- QEMU reports no PCID, so the `INVLPCID` path and the PCID refusal path are
  host-tested only.
- Only the not-present read fault ran. Protection, user and instruction-fetch
  faults are decoded but were not produced.
- The handler halts. There is no recovery, demand paging or user address space.
- The kernel has no public mapping API. K3.4 builds the layout, protection
  boundaries and bootstrap heap on top of this work.

Next milestone was K3.4; it is now complete.

## K3.3-F page-fault handler

New code:

- `crates/cpu/src/page_fault.rs` decodes the x86-64 page-fault error code and
  has 5 host tests. It runs no privileged instruction.
- The #PF path in `kernel/src/arch/x86_64/idt.rs` reports CR2, the raw error
  code and one named line for each bit: not present, write access, user
  access, reserved-bit violation, instruction fetch and protection violation.
- The `page-fault-test` kernel is a separate kernel and Limine menu entry in
  the consolidated ISO. It reads the canonical address `0xffffc80000000000`,
  whose PML4 entry 400 no active table uses. The normal build contains no
  deliberate fault.

The controlled fault proved:

- CR2 held `0xffffc80000000000`.
- The vector was 14 and the error code was `0x0`: not present, read access,
  supervisor access, no reserved-bit violation and no instruction fetch.
- The handler printed every decoded field and halted safely.

QEMU serial output:

```text
[TEST] Controlled page-fault test build.
[TEST] Triggering page fault at 0xffffc80000000000
[EXCEPTION] Type: PAGE FAULT
[EXCEPTION] Vector: 0xe
[EXCEPTION] Page fault address: 0xffffc80000000000
[EXCEPTION] Page-fault error: 0x0
[EXCEPTION] Not present: yes
[EXCEPTION] Instruction fetch: no
[EXCEPTION] System halted.
```

- `cargo test --workspace`: 347 passed, 0 failed. The CPU crate has 25 tests,
  including 5 for the decoder.
- The normal boot produced no `[EXCEPTION]` or `[TEST]` line.
- The controlled exception test (`UD2`) still passed.

Limits: only the not-present read path ran in QEMU. A protection violation, a
user access and an instruction fetch were not produced. A real fault halts;
recovery is not implemented. Close-out evidence is in the section above.

## K3.3-E TLB invalidation

New code: `crates/memory/src/paging/tlb.rs` holds the rules and the host
tests; `kernel/src/arch/x86_64/paging/tlb.rs` executes the instructions.

Which calls must invalidate, on an active tree:

- `map`: no invalidation. The API only fills entries that were not present,
  and the processor does not cache non-present entries.
- `unmap`: invalidate the page before the call. `unmap` can release a table
  that became empty, so a flush after the call would be too late.
- `protect`: invalidate the page before the call. One rule covers every
  change to a present entry.
- A tree that is not active needs no invalidation.
- The K3.3-D switch needs none: every leaf is an unchanged copy of Limine's
  leaf.

Methods:

- One page, with or without PCID: `invlpg`.
- Full address space without PCID: a CR3 reload, which discards every
  non-global entry. Global entries survive it; NOVA marks none global yet.
- Full address space with PCID: `INVLPCID` type 2, which discards every entry
  for every PCID, including global entries. PCID with no `INVLPCID` support is
  refused, because a CR3 reload would keep the current PCID's entries.

QEMU (PCID not reported, PCIDE disabled): the test invalidated the stack page
and the kernel entry page, then flushed with a CR3 reload. CR3 stayed
`0x1000`, the stack probe matched and the kernel stayed alive. The `INVLPCID`
path and the PCID refusal path did not run on this host.

- `cargo test --workspace`: 342 passed, 0 failed. The memory crate has 216
  tests, including 7 for the invalidation model.
- The page-fault handler (K3.3-F) and close-out (K3.3-G) remained at this
  milestone. Both are now complete.

## K3.3-D verified CR3 switch

K3.3-A and K3.3-B are in `1e592b2`; K3.3-C is in `669bb4a`. K3.3-D adds
`kernel/src/arch/x86_64/paging/switch.rs`.

- The switch builds a fresh owned tree, clones the kernel image and HHDM root
  entries, then translates 11 live addresses through Limine's tree and through
  the clone. Both physical addresses must match. The list holds the kernel
  entry, the live stack pointer, the stack page, the page below the stack, the
  switch routine, the serial routine, the ownership registry, the HHDM base,
  the new root through the HHDM, the HHDM kernel alias and the framebuffer.
- Physical page zero is reserved by the frame allocator, so a page table can
  never make CR3 read as zero. Releasing page zero returns `ReservedFrame`.
- The switch writes CR3, reads it back, writes a serial line, runs a stack
  probe, reads one framebuffer byte and translates the same addresses again
  through the store that owns the tree.
- On a failed check the saved Limine CR3 value is loaded again before boot
  stops. Limine's tables are never freed, so the saved root stays valid.
- QEMU: 11 addresses verified before and after, CR3 moved from `0x1fe07000` to
  `0x1000`, the kernel stayed alive, PCI enumeration ran, and the framebuffer
  rendered. The refusal path for a missing stack mapping is covered by code
  review only; it was not triggered by a test.
- `cargo test --workspace`: 335 passed, 0 failed. The memory crate ran 209
  tests; the frame allocator adds two page-zero tests.
- TLB management (K3.3-E) and the page-fault handler (K3.3-F) are complete.
  Close-out (K3.3-G) remained at this milestone and is now complete.

## K3.2 read-only page-table walking and translation

K3.2-A is committed at `07af373` on top of `8e050e5`.

- Intermediate-entry validation covers PML5E, PML4E, PDPTE and PDE encodings.
  It checks Present, physical width, 4 KiB alignment, reserved bits, NX
  support, PML5 support and level-specific page-size semantics.
- A PDPTE or PDE with the page-size bit set is reported as a huge-page leaf,
  not as an intermediate entry. A PML5E or PML4E with the bit set is rejected
  because the bit is reserved at those levels. At PT, bit 7 is PAT, so the
  level is rejected before the bit is interpreted.
- `PageTableReader` and `PageTableEntryReader` read one raw 64-bit entry from
  a synthetic source or a future kernel-side source. Indices at or above 512
  and unaligned table addresses are rejected before the source is called.
- K3.2-A performs no live page-table access, no CR0/CR3/CR4/EFER write, no
  mapping change and no TLB operation.
- K3.2-A adds 28 host-side paging tests: 19 intermediate-entry tests, 8 reader
  tests and 1 level test. The memory crate has 144 tests.

K3.2-A local validation on 2026-12-11:

- `cargo fmt --all -- --check`: pass.
- `cargo test --workspace`: 270 passed, 0 failed.
- Host Clippy with `-D warnings`: pass.
- Freestanding Clippy with `-D warnings`: pass.
- `python core/cli.py verify`: pass.
- No ISO build, QEMU boot, live page-table read or control-register write was
  performed for K3.2-A.

## K3.2-B read-only walker

K3.2-B is committed at `d920f0a` (`feat(memory): implement read-only x86-64 page-table walker`).

- `nova_memory::paging::walker::translate` walks four or five levels from a
  validated root address and decodes 4 KiB, 2 MiB and 1 GiB leaves.
- It combines writable and user permissions across the path and rejects NX
  when EFER.NXE is disabled.
- It validates every entry with the K3.1 leaf rules and the K3.2-A intermediate
  rules, and returns the physical address, page size, leaf level, permissions
  and the number of levels walked.
- It reads only through `PageTableReader` and changes no memory.

## K3.2-C and K3.2-D live read-only translation

K3.2-C is implemented on top of `2babb50`. K3.2-D adds the framebuffer
translation and makes the live markers part of the QEMU boot test.

- `kernel/src/arch/x86_64/paging/reader.rs` implements `PageTableReader` over
  the Limine HHDM. Each read checks 4 KiB table alignment, the CPU physical
  width, full-page containment in one `MEMMAP_BOOTLOADER_RECLAIMABLE` region,
  HHDM overflow, canonical form and 8-byte entry alignment before one volatile
  `u64` read.
- `ActivePagingState::root_table_address` removes the low 12 CR3 PCID or
  PWT/PCD bits and validates the root against the reported physical width.
- `kernel/src/arch/x86_64/paging/translate.rs` reuses the K3.2-B walker. It
  reports the CR3 root physical address, the HHDM offset, the kernel entry
  virtual and physical address, the HHDM CR3 root virtual and physical
  address, the leaf level, the page size, effective permissions and the number
  of levels walked.
- The diagnostic runs after memory-map and HHDM validation and before frame
  allocator initialization. Boot continues after a failure.
- No page table, control register or TLB entry is changed.

K3.2-C local validation on 2026-12-11:

- `cargo fmt --all -- --check`: pass.
- `cargo test --workspace`: 296 passed, 0 failed (20 CPU, 106 graphics, 170
  memory). 11 of the memory tests are new.
- Host and freestanding Clippy with `-D warnings`: pass.
- `python core/cli.py verify`: pass.
- `git diff --check`: pass.
- `python core/cli.py build`: pass. Candidate ISO 5,337,088 bytes.
- `python core/cli.py boot-test`: pass in QEMU. CR3 root physical
  `0x1fe07000`, HHDM offset `0xffff800000000000`. Kernel entry
  `0xffffffff8000b190` translated to `0x19bdd190` (4 KiB PTE, 4 levels,
  writable no, user no, executable yes). HHDM CR3 root
  `0xffff80001fe07000` translated to `0x1fe07000` (2 MiB PDE, 3 levels) and
  `HHDM self-translation verified.` The framebuffer translated to
  `0x80000000` (2 MiB PDE, 3 levels, writable yes, user no, executable yes).
  The framebuffer still rendered and the kernel reached its liveness marker.
- The QEMU boot test now requires the live walk markers. K3.2 is complete.

## Build and verification workflow

| Script | Purpose |
| --- | --- |
| `scripts/windows/Check-Environment.ps1` | Check host tools, firmware payloads and source files |
| `scripts/windows/Check-Workspace.ps1` | Host and freestanding Cargo checks |
| `scripts/windows/Build-NOVA.ps1` | Build kernel and UEFI ISO candidate |
| `scripts/windows/Test-NOVA.ps1` | Boot candidate in QEMU with OVMF and inspect serial output |
| `scripts/windows/Test.ps1` | Run workspace tests |
| `scripts/windows/Format.ps1` | Check formatting; `-Fix` applies formatting |
| `scripts/windows/Verify-Project.ps1` | Validate repository structure and references |
| `scripts/windows/Report-Toolchains.ps1` | Read-only toolchain inventory |

Preserve `build/` outputs between builds. Do not remove known-good images or firmware payloads as part of routine cleanup.

## Immediate engineering priorities

1. Add general IRQ registration and acknowledgement, then use the tested
   timer path for a scheduler tick.
2. Extend ACPI beyond MADT and harden interrupt-safe kernel services.
3. Establish a native driver/resource framework before attempting GPU initialization.
4. Harden the heap: a general allocator interface, growth and guarded stacks.

## Language policy summary

Rust is the current kernel implementation language. x86-64 assembly is used for operations that require architecture-specific entry or processor control. PowerShell and Python remain host-side tooling, and shell runs the POSIX entry points. C and C++ are optional interoperability choices, not prerequisites. C#, Go, Kotlin, Java, JavaScript, TypeScript, Lua and WebAssembly are future application or tooling possibilities. GLSL, HLSL and WGSL are possible shader languages, SPIR-V is an intermediate format, and ASL describes ACPI tables. None of these future entries is a current kernel dependency.

See `documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`.

## Documentation ownership

- `documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md`: canonical architecture and system direction.
- `ROADMAP.md`: detailed subsystem status, dependencies, tests and milestones.
- `PROJECT-STATUS.md`: concise implementation snapshot.
- `documentation/boot/BOOT-PLAN.md`: boot path and boot-related milestones.
- `documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md`: language roles and toolchain policy.
- `documentation/development/NOVA-OS-PROJECT-DECISIONS.md`: settled decisions and open questions.

Update implementation claims only from code and test evidence. Do not describe local uncommitted work as merged, verified or released.

[Back to top](#nova-os-project-status)
