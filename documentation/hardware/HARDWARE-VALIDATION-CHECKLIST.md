# NOVA OS Physical-Hardware Validation Checklist

This checklist records the tests that must be run on physical x86-64 machines
before claiming hardware support. QEMU/OVMF evidence is not a substitute for any
item here. A checklist item is complete only when the recorded evidence includes
the machine, firmware, ISO hash, exact boot entry and observable result.

## Current status (2026-12-27)

**Physical-hardware validation: NOT RUN.** No item P1 to P12 has been run or
marked complete on physical hardware. QEMU/OVMF evidence does not prove
hardware support. The current software classification and evidence are in
[KERNEL-COMPLETION-REPORT.md](../reports/KERNEL-COMPLETION-REPORT.md) and
[PROJECT-STATUS.md](../../PROJECT-STATUS.md).

| Evidence category | Current state |
| --- | --- |
| Implemented and QEMU-tested (2026-12-27 I-1 closure follow-up candidate, built from clean `07e4c1b`) | **PASS (unpromoted candidate)** — candidate ISO `bebbec0cf5f0c0f7ed0ac336633591f33c4ea3dcc9d466c65bc0ee34a7f57069` (21,901,312 bytes, commit `07e4c1b067cbe402ae559eec66479deef3d2e8bc`, `source_dirty: false`) passed all eight boot tests at the default 180 s timeout (`boot-suite.log`, `boot-all-report/`; exit 0). The validation record flags `source_dirty: true` because two documentation files were uncommitted while the suite ran; the ISO, manifest and checksum come from the clean commit. Runtime acceptance on this ISO is in `D:/Nova OS logs/ipc-i1-20261227/runtime-summary.txt` (started after the boot suite; not complete at the time of this record). |
| Implemented and host-tested (2026-12-27 I-1 closure follow-up, commit `07e4c1b`) | **PASS** — 2,076 workspace tests across 70 test suites (`nova-security` 54, `nova-service-manager` 55 with five `DiscoveryRetry` tests), 11 devtools tests, 174 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy variants, `nova verify` (125 Markdown files), `nova links`, Markdown lint (125 files), `git diff --check`; logs under `D:/Nova OS logs/ipc-i1-20261227/verify/`. |
| Diagnostic QEMU-tested (2026-12-27 I-1 closure follow-up) | **PASS** — `python core/cli.py boot-test --storage-write-test --report-dir "/d/Nova OS logs/ipc-i1-20261227/storage-write-report"` exit 0; all three boots passed and boot 1 verified `[STORAGE-WRITE] queued ipc revocation=pass identity=unauthenticated transfer=pass generation=advanced`. |
| Audit follow-up (2026-12-27 I-1 closure) | One read-only audit of `5bdd765..07e4c1b` found no Critical or High finding; residuals recorded in `CHANGELOG.md`. |
| Implemented and QEMU-tested (2026-12-27 earlier clean candidate, built from `0cd8bad`, preserved as `nova-os-uefi-previous.iso`) | **PASS (unpromoted candidate)** — final candidate ISO `76b390a220a7284ed65c59c827c7a0275852644031181f3579937250d715318e` (21,870,592 bytes, commit `0cd8badf0967a80aa97c3ed6ab19f6ba3bbf6c62`, `source_dirty: false`) passed all eight boot tests at the default 180 s timeout (`boot-suite-final-76b390a2.log`) and all eleven runtime acceptance scenarios (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`; all exit 0; `install` `ok: true`, all checks `PASS`, `iso_sha256` matches, run alone; logs `acceptance-76b390a2-*.log`); evidence under `D:/Nova OS logs/final-evidence-predesktop-20261227`. |
| Implemented and host-tested (2026-12-27 follow-up source `a4e6d0e`; same code as `0cd8bad`, docs-only and badge-only commits follow) | **PASS** — 2,068 workspace tests across 70 test suites, 11 devtools tests, 174 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy variants, `nova verify` (125 Markdown files), `nova links`, Markdown lint (125 files), `git diff --check`; logs under `D:/Nova OS logs/final-evidence-predesktop-20261227/host-final-008f84a4/`. |
| Implemented and QEMU-tested (2026-12-27 prior clean candidate `a4e6d0e`, preserved as `nova-os-uefi-previous.iso`) | **PASS (unpromoted candidate)** — candidate ISO `008f84a4fd685c9a65b7b3ebf564d12da65a4399ecec5f02672805cbf41d194f` (21,870,592 bytes, commit `a4e6d0ec5dc5fb0a2c0ab6ac85a6f0da85317cae`, `source_dirty: false`) passed all eight boot tests at the default 180 s timeout (a first run hit the timeout in `storage_write` boot1 under host load; clean rerun passed 8/8) and all eleven runtime acceptance scenarios (`install` `ok: true`, all checks `PASS`; host validation overlapped the final minutes of the install read-back phase); evidence under `D:/Nova OS logs/final-evidence-predesktop-20261227`. |
| CI-verified (2026-12-27 `0cd8bad`) | **PASS** — GitHub Actions run `52147126646` for `0cd8bad` passed all six jobs: Host checks (ubuntu-latest, macos-latest, windows-latest), Consolidated QEMU boot validation (Windows, Linux) and FreeBSD tooling check. Later badge-only `[skip ci]` commits `6ef40f2`, `e405916`, `7523f19` touch only `assets/badges/` (badge runs `52147176727` and `52147978035` succeeded; `52147131029` cancelled). This final documentation follow-up is CI-tracked in GitHub Actions. |
| Independent audit (2026-12-27) | Read-only audit found no open Critical or High finding; Medium documentation findings applied. Open residuals: queued-IPC revocation window (I-1), no deterministic test for the `find_writable_volume` retry bounds, README static-badge alt text, pull-request template wording. |
| Implemented and host-tested (2026-12-26 FS-1 pre-commit review and candidate rebuild) | **PASS** — 2,063 workspace tests across 70 test suites (35 unit-test binaries and 35 doc-test suites), 11 devtools tests, 174 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy variants, `nova verify` (125 Markdown files), `nova links`, Markdown lint (125 files), `git diff --check`, and the new `rebinding_a_user_parent_lowers_previous_generation_children` host test; logs `commit-host-checks.log`, `commit-devtools.log`, `commit-storage-clippy.log` under `D:\Nova OS logs\final-evidence-identity`. |
| Implemented and QEMU-tested (2026-12-26 FS-1 pre-commit candidate, uncommitted) | **PASS (dirty tree, unpromoted candidate)** — candidate ISO `36c4506d798112b308db2111462b8735fdcde509e040f69f26b1ec41d3fd9782` (21,164,032 bytes, `source_dirty: true`, commit `d51b31d9048b677953151c7c81380d4352c66884`) passed all eight sequential boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`) in `commit-boot-suite` with the default 180 s timeout, including the kernel last-authority revocation marker in `storage_write`, and all eleven runtime acceptance scenarios in `commit-acceptance`; evidence under `D:\Nova OS logs\final-evidence-identity`. |
| CI-verified (2026-12-26 FS-1 pre-commit tree; historical) | **NOT RUN for that uncommitted tree.** The committed FS-1 tree at `f1471a05` passed GitHub Actions run `52036619416` with all six jobs successful; later `[skip ci]` badge-refresh commits are not CI-validated code changes. |
| Implemented and host-tested (2026-12-23 FS-1 final independent re-audit; historical record) | **PASS** — 2,062 workspace tests across 70 test binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy variants, `nova verify` (124 Markdown files), `nova links`, Markdown lint (125 files), `git diff --check`, and final-audit `is_system_service`/`revoke_all_users` host tests; logs `reaudit-host-checks.log` and `reaudit-devtools.log`. |
| Implemented and QEMU-tested (2026-12-23 FS-1 final independent re-audit, uncommitted; historical record) | **PASS (dirty tree, unpromoted candidate)** — candidate ISO `fc8ef656967e40135e575f39aaefec82d9445e75fb89896439f64558f4f220c8` (21,166,080 bytes, `source_dirty: true`, commit `d51b31d9048b677953151c7c81380d4352c66884`) passed all eight sequential boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`) in `reaudit-boot-suite`, including the kernel last-authority revocation marker in `storage_write`, and all eleven runtime acceptance scenarios in `reaudit-acceptance`; evidence under `D:\Nova OS logs\final-evidence-identity`. |
| CI-verified (2026-12-23 FS-1 final independent re-audit; historical record) | **NOT RUN** — the changes were uncommitted and had no GitHub Actions run. |
| Implemented and host-tested (2026-12-22 FS-1 identity final acceptance; historical record) | **PASS** — 2,061 workspace tests across 70 test binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy variants, `nova verify` (124 Markdown files), `nova links`, Markdown lint (125 files, including the untracked FS-1 acceptance report) and `git diff --check`; host-check log at `D:\Nova OS logs\final-evidence-identity\identity-host-checks-5.log` (exit 0). |
| Implemented and host-tested (2026-12-22 pre-identity FS-1 audit-fix closure record) | **PASS** — 2,031 workspace tests across 70 test binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy variants, `nova verify`, `nova links`, Markdown lint (124 files) and `git diff --check`. |
| Implemented and QEMU-tested (2026-12-22 FS-1 identity final acceptance, uncommitted; historical record) | **PASS (dirty tree, unpromoted candidate)** — final candidate ISO `ab8ae041c9788a351a6b0ce67f3e16fa538e0e052538ac1f1a6c17dd9550903d` (21,161,984 bytes, `source_dirty: true`, commit `d51b31d9048b677953151c7c81380d4352c66884`) passed all eight sequential boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`) in `final-boot-suite-2`. `storage_probe` passed `volumes=5 dirs=4 reads=10 negative=30` with eight partitions (five mounted read-only FAT volumes, two unrecognized, one slot-limit FAT12). `storage_write` passed standalone (`final-storage-write-2`) and in the suite across three boots: boot 1 reported `volumes=2 streams=2 bytes=73024 flushes=3 unmounts=2 faults=0 negatives=22` for the legacy stream summary, `negatives=38 principal_revoke=pass` for the identity suite, the accounts lines `accounts bootstrap=pass negatives=2` and `accounts runtime auth=pass owner=created lock=pass unlock=pass signout=pass negatives=6`, dead-owner reaping (`[STORAGE] reaped dead owner handles: 1`) and clean unmount, `STORAGE_STATS stack=51872 stack_limit=81920 samples=11975 static=43568 static_limit=65536 cache=0 open_files=4 open_dirs=2 reply=7200 partitions=6 volumes=2`; boot 2 reported `REBOOT volumes=2 files=2 bytes=73024` with identical volume IDs and an unchanged disk; the `blkdebug` fault boot reported `retained=2 mounted=2 dirty=2` and `volumes=2 failed_mutations=2 failed_flushes=4 refused_unmounts=3 negatives=10`, kept both dirty mounts and refused three unmounts. Runtime acceptance passed all eleven scenarios (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`). `boot-switch` and `install` passed in clean standalone reruns after two earlier `boot-switch` attempts under concurrent installer load failed transiently on `no writable volume` (`failed-under-load`) and the first `install` attempt was interrupted before completion; the complete installer run reported `ok: true` and `PASS` for all installer, installed-disk, setup and persistence checks. One fresh independent audit pass found no unresolved Critical, High or Medium findings (fixed slot counts in `VOLUMES`/`VOLUME_ENUMERATE` remain a documented Low). Logs are under `D:\Nova OS logs\final-evidence-identity` (`identity-boot-suite-final-2.log`, `identity-storage-write-final-2.log`, `acceptance-*.log`). |
| Implemented and QEMU-tested (2026-12-22 pre-identity FS-1 audit-fix closure record, uncommitted) | **PASS (dirty tree, unpromoted candidate)** — final candidate ISO `177465fd748c7c5bd3c342ba296d7a2674281a59f33265d4713abc1c1434544e` (20,987,904 bytes, `source_dirty: true`) passed all eight sequential boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`). `storage_probe` passed `volumes=5 dirs=4 reads=10 negative=30` with eight partitions (five mounted read-only FAT volumes, two unrecognized, one slot-limit FAT12). `storage_write` passed three boots: boot 1 with `negatives=22`, six partitions (live read-write, unmounted, unrecognized, disabled, mount-failed and corrupt-NovaFS damaged), 71-entry FAT32 and 16-entry NovaFS paged directories, legacy `LIST_DIR` pagination, post-unmount enumeration with opcode-22 appends, `STORAGE_STATS` (stack 51,600 B of 81,920 B, 10,581 samples, static tables 42,128 B of 65,536 B, cache 0 B) and a changed writable disk; boot 2 with both 36,512-byte files read back, identical volume IDs and an unchanged disk; the `blkdebug` fault boot with dirty mounts intact and three refused unmounts. Runtime acceptance passed all eleven scenarios on this candidate (`logging`, `ui`, `update`, `recovery`, `boot-switch`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `install`; logs under `D:\Nova OS logs\acceptance-auditfix`), with `install` reporting `ok: true` and `PASS` for installer completion, installed-disk verification, installed-disk boot, signed setup spawn, disk-backed setup and application launch, first-run setup completion, account and settings persistence, and second boot skipping setup. |
| CI-verified (2026-12-22 FS-1 identity final acceptance) | **NOT RUN** — the changes are uncommitted and have no GitHub Actions run. |
| CI-verified (2026-12-22 pre-identity FS-1 closure record) | **NOT RUN** — the uncommitted pre-identity changes had no GitHub Actions run. |
| Implemented and host-tested (2026-12-21 FS-1 record) | **PASS** — 2,024 workspace tests, 173 Python tooling tests (1 skipped), formatting, host/freestanding checks, five kernel-feature Clippy variants, `nova verify`, `nova links`, Markdown lint (124 files) and `git diff --check`. Devtools tests were not re-run for that change set; the earlier 2026-12-20 record follows. |
| Implemented and host-tested (2026-12-20 record) | **PASS** — 2,012 workspace tests, 11 devtools tests (`cargo test --manifest-path devtools/Cargo.toml`, 11 passed on 2026-12-20), 173 Python tooling tests (1 skipped), formatting, host/freestanding checks, all four kernel-feature Clippy variants, `nova verify`, `nova links`, badge check and Markdown lint (121 files). Earlier records below remain historical. |
| Implemented and QEMU-tested (2026-12-21 FS-1 work) | **PASS (uncommitted work, dirty tree)** — the testing candidate ISO `9aa28038bd081b8be47d9f939e6143d9093824ffe06a033ef8f508882d259e5f` (21,626,880 bytes) built from commit `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`) passed all eight sequential boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`). `storage_probe` reported `volumes=3, dirs=4, reads=10, negative=30`. `storage_write` passed three boots: boot 1 verified streaming, flush, unmount, two unmounted tombstones, distinct volume IDs and a changed writable disk; boot 2 read back both 36,512-byte files with identical volume IDs and an unchanged disk hash; the fault boot kept both mounts dirty and mounted after failed mutations and flushes, refused three unmounts including forced unmounts of the dirty FAT32 and NovaFS volumes, and verified global flush attempted volume 0 and continued to volume 1 with I/O errors. The runtime acceptance scenarios were not re-run for this change set; the 2026-12-20 record below remains historical. |
| Implemented and QEMU-tested (2026-12-20 record) | **PASS** — the clean candidate ISO `f78e70ae060546ca9ddfb80baca091eaa5581e06955d119d69afa8d6f66d98f8` (21,544,960 bytes) built from commit `8663b9de091dcc6a604076da7137a055928c11d2` (`source_dirty: false`) passed all seven sequential tests (`normal`, `storage_probe`, `exception`, `page_fault`, `block`, `driver`, `dma`) and the `update`, `recovery`, `boot-switch` and `install` runtime acceptance scenarios on the same ISO. `update`, `boot-switch` and `recovery` verify the real Limine A/B default-entry switch, slot B kernel boot (`[BOOT] Boot slot: B`), healthy and idle slot B, candidate-failure rollback restoring the slot A entry, slot A idle boot and recovery entry sync; `install` wrote and verified 40 payload files (including the generated A/B configuration and slot B kernel copy), booted the installed disk via the slot A kernel, completed first-run setup persistence and skipped setup on the second boot. The other runtime scenarios (`logging`, `ui`, `usb`, `window`, `audio`, `network`, `disk-nexe`) were not re-run for this change set; their last pass was on candidate `b2afb121638e6de3ad7c8bc3a7392f2db0600bd4a1f26efee9939ce6f523ef1c`. Run logs have no runtime-log persistence failure markers except the documented installer memory-only fallback. |
| CI-verified (2026-12-21 FS-1 work) | **NOT RUN** — the FS-1 changes are uncommitted and have no GitHub Actions run. The earlier 2026-12-20 record follows. |
| CI-verified (2026-12-20 record) | **PASS (at `8663b9d`)** — GitHub Actions run `50689112789` passed all six jobs: consolidated QEMU boot validation on Windows and Linux, host checks on Ubuntu, macOS and Windows, and the blocking FreeBSD tooling check. The workflow uses the `NOVA_DEV_SIGNING_KEY` secret for the development signing key. Earlier runs `50651989010` (`6acd7ba`), `50558720001` (`74a722a`), `50557330125` (`8a5c550`), `50201312949` (`4f60b4c`) and `49893573628` (`1e72a6b`) are historical. |
| Physically hardware-tested | **NOT RUN** — every checklist item below is open. |
| Deliberately deferred / not implemented at runtime | A separately bootable recovery environment, automatic fallback for a candidate kernel that fails before the update service runs (Limine has no boot-attempt counter or fallback entry), package install/remove/rollback transactions, an OS-wide application login gate (accounts binds and authorizes caller sessions, but user-facing apps run unauthenticated until bound), accessibility service/TTS/scaling/localization, IPv6 runtime support, FS-2/exFAT and official foreign-format read/write and formatting, VirtIO block, AHCI/NVMe/USB mass-storage drivers (D-144), selectable installation profiles, production/development key separation and revocation enforcement, GPU acceleration, desktop shell (taskbar, launcher, panels, workspaces), SMP, IOMMU, KPTI, demand paging/CoW, general VFS and kernel file syscalls, signals and threads. |

## Test record header

Record these fields once per machine and boot run before any result is accepted:

| Field | Required value |
| --- | --- |
| Test date and tester | ISO date and responsible person |
| Machine | Vendor, model, board revision and serial/label |
| Firmware | UEFI vendor, version, date, Secure Boot state and CSM/legacy state |
| Firmware settings | Secure Boot, TPM, virtualization, USB legacy, SATA mode, fast boot |
| CPU | Vendor, family/model/stepping, logical CPU count, reported feature bits |
| Memory | Installed size/channel layout and usable memory reported by Limine |
| Storage under test | Model, interface (SATA/IDE/USB), firmware revision and capacity |
| Keyboard/input | Built-in or external PS/2 keyboard model, connector path |
| Display | Output connector, monitor model/native resolution, GPU/firmware path |
| NOVA artifact | Candidate ISO path, size, SHA-256 and whether it is promoted |
| Boot entry | Production ISO has one `NOVA OS` entry and the normal kernel; diagnostic tests build temporary single-entry images and are not in the production ISO. Installed systems use two Limine entries (`/NOVA OS` → `/boot/limine/nova-kernel`, `/NOVA OS Slot B` → `/boot/limine/nova-kernel-b`) selected by `default_entry: 1` or `default_entry: 2`; record the entry and the `[BOOT] Boot slot:` line for installed-disk tests |
| Serial capture | COM1 cable/adapter, baud rate, log file name and hash |
| Result | Pass, fail, blocked or not tested, with exact failing step |

Start from the current unpromoted testing candidate ISO under `build/testing/`
and record its exact size, SHA-256, `source_commit` and `source_dirty` from
`build/testing/nova-os-uefi-candidate.json` and the matching `.sha256` file
before testing. The 2026-12-17 stabilization build used as the migration
baseline was 10,110,976 bytes, SHA-256
`c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`, source commit
`606de54701898a11af4f5f0883afc753a04b5429`, `source_dirty: false`. The historical clean candidate from
`2080ca0` remains recorded in older reports. Keep the known-good ISOs unchanged
under `build/known good ISO/` at 18,962,432 bytes, SHA-256
`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`
(`nova-os-uefi-working.iso`) and 4,675,584 bytes, SHA-256
`bdb2fd46f7f468b8a52fd4fbd27773bec55e219dc861f619e9712f2535bbf676`
(`nova-os-uefi-previous.iso`).
If the ISO is rebuilt, update the artifact fields before testing; never record
a result against an unrecorded binary.

## Required physical tests

### P1. UEFI, Limine handoff and early boot

- Boot from USB or optical media on the target machine with the recorded
  firmware settings. The production ISO auto-boots its single `NOVA OS` entry
  (`timeout: 0`, `default_entry: 1`); no menu selection is required.
- Record firmware output, Limine version, kernel path
  `boot():/boot/limine/nova-kernel`, memory-map entry count, HHDM base,
  framebuffer physical address and ACPI RSDP address/revision from the serial
  log.
- Confirm COM1 diagnostics remain readable through kernel entry, startup
  overlay progress and Terminal startup on the production entry. Diagnostic
  exception/page-fault/block/storage-probe kernels are temporary test images,
  not production ISO entries; do not claim them from a production ISO boot.
- Expected evidence: serial log with `[BOOT] Kernel entry point reached.`,
  `[MEMORY] Memory map validation successful.`, `[MEMORY] HHDM
  self-translation verified.`, framebuffer translation, startup overlay
  first-frame/READY markers and the `[TERMINAL] Prompt ready.` marker.
- Record any firmware that fails to provide the requested framebuffer, memory
  map, RSDP or HHDM; mark the boot failed rather than inferring a fix.

### P2. CPU feature detection and paging mode

- Record the serial lines for `[CPU] Vendor`, `[CPU] Features detected`, paging
  capability, physical address width and active paging validation.
- Test on at least one 4-level paging machine and, if available, one machine
  with 5-level paging (LA57) enabled. User address-space creation must reject
  LA57 rather than silently misconfigure paging; record the rejection result.
- Confirm NX and PAT are reported and that page-protection tests behave as
  claimed. If `CR4.PCIDE` is enabled, confirm CPUID reports INVPCID: the kernel
  refuses full address-space TLB invalidation without INVPCID (fail-closed).
  Record the actual CR4 and CPUID values. Do not claim support for a CPU whose
  required features are missing.
- Expected evidence: exact CPUID vendor/feature strings and pass/fail for live
  paging validation and kernel/HHDM/framebuffer translation.

### P3. GDT, TSS, IDT and controlled exception paths

- Boot the normal entry and record the live GDTR, IDTR, CS, DS, ES, SS, TR and
  TSS descriptor values from the descriptor-validation lines.
- Boot the `exception` entry and record the `UD2` vector 6 report (error code,
  CS, RIP, RFLAGS) and the three IST probe stack pointers.
- Boot the `page_fault` entry and record vector 14, error code, CR2, RIP and
  RFLAGS for the controlled fault.
- Verify the expected stack pointer lies inside the correct IST stack for each
  probe. If the machine supports deliberate NMI/double-fault/machine-check
  injection under a controlled test mode, record the setup and result
  separately; do not force these faults on an ordinary boot.
- Expected evidence: descriptor read-back values, exception report lines,
  IST probe results and confirmation that ring-0 faults stay fatal.

### P4. Memory map, physical frames, MMIO and heap

- Record the usable-memory region summary, free-frame count before and after the
  QEMU-style allocation self-test, and the APIC/framebuffer/ECAM mapping lines.
- Confirm the APIC MMIO window is supervisor-only and that PAT uncacheable
  mapping works on the physical firmware path (not just QEMU).
- Record heap initialization and self-test markers, and confirm duplicate
  initialization rejection is documented if a probe path is used.
- Check that no frame or MMIO mapping overlaps firmware-reserved, ACPI-reclaim,
  ACPI-NVS or kernel regions reported by firmware.
- Expected evidence: memory-map checksum/count, printable physical ranges,
  allocator free-frame counts, translation results and heap markers.

### P5. Local APIC, I/O APIC, PIT and timer delivery

- Record the local APIC ID, PAT/APIC window access result, I/O APIC version and
  redirection-entry count, and the MADT IRQ0/IRQ1 GSI mapping (including any
  override).
- Record timer calibration counts per 100 Hz tick, measured tick frequency, PIT
  frequency, local APIC timer vector, registered vector counts, and the
  controlled test's timer/PIT/spurious/unhandled counts.
- Confirm the 8259 PIC is masked and that no unexpected spurious or unhandled
  interrupts appear during an idle soak.
- Known QEMU-profile restriction: the I/O APIC encoder programs fixed-delivery,
  physical-destination, edge-triggered, active-high entries and uses the low 8
  bits of the local APIC ID. MADT polarity/trigger override flags are not
  applied. Record any machine with an active-low/level-triggered override or a
  local APIC ID above 255 as an expected failure/restriction, not a pass.
- Expected evidence: `[IRQ]` initialization/test lines, measured tick rate,
  registry dispatch counts and zero or explained spurious/unhandled counts.

### P6. PS/2 keyboard input on real i8042 hardware

- Test with a real PS/2 keyboard (built-in or USB-to-PS/2 adapter that presents
  an i8042-compatible controller). Record whether the firmware exposes the
  keyboard through i8042 or only through USB HID; a USB-only machine is a
  documented platform limitation, not a pass.
- Verify controller initialization, ACK of enable scanning, IRQ1 routing through
  I/O APIC GSI1 to vector `0x61`, and the decoded make/break events for `A`, `B`
  and `Shift+X` (or an equivalent physical key sequence recorded with the test).
- Check that scan-code set 1 is present, no unsupported bytes or queue overflows
  occur, modifiers release cleanly and the test reports a bounded timeout rather
  than hanging if no key is pressed.
- Expected evidence: `[INPUT]` initialization/event/counter lines, key mapping
  table used for the physical keyboard and serial log of the required sequence.

### P7. PS/2 pointer and other input boundaries

- Test with a real PS/2 mouse or a PS/2-to-USB adapter that presents an i8042
  auxiliary device, and separately with a real USB HID keyboard and mouse.
  Record whether firmware exposes the mouse through i8042 or only through USB
  HID. xHCI USB HID keyboard/mouse with disconnect/re-attach is implemented and
  QEMU-verified (`usb` scenario); physical USB HID and PS/2 validation remain
  **NOT RUN**.
- Verify i8042 auxiliary detection, reset/self-test, IntelliMouse wheel
  negotiation when available, IRQ12 through I/O APIC GSI12 to vector `0x62`,
  movement, left/right/middle buttons, wheel, invalid-packet handling and cursor
  motion on the framebuffer. QEMU/OVMF already covers movement, left/right
  buttons and wheel; physical hardware remains **NOT RUN**.
- Verify a missing mouse logs `[INPUT] PS/2 mouse absent:` and the neutral
  session still starts keyboard-only. Verify keyboard events still work while
  mouse bytes arrive. Record whether hotplug or disconnect is detected: the
  current driver has no hotplug/re-probe recovery after initialization.
- Expected evidence: `[INPUT]` and `[SESSION]` serial lines, QEMU/OVMF or
  physical capture, and explicit notes for any unsupported PS/2 or USB HID
  device.

### P8. ATA PIO storage on physical controllers (read and write)

- Use a disposable test disk or USB/IDE adapter on the legacy primary channel
  supported by the firmware. Record controller mode (IDE/legacy vs AHCI-only),
  drive model, firmware and reported capacity.
- Boot the `block` entry and record IDENTIFY model/capacity/sector size,
  first/middle/last sector checksums, out-of-range and empty-read rejections,
  the complete GPT/partition/FAT/mount results and `Read-only test complete; no
  write command issued.` Confirm the disposable image hash is unchanged.
- Separately validate the runtime ATA PIO write path on disposable media
  through the storage service: create, write, append, flush, unmount and reboot
  with FAT32 and bounded NovaFS persistence, plus a failed-flush fault case if
  the setup allows it. QEMU already covers this in `storage_write`; physical
  write validation is **NOT RUN**.
- Record any timeout, bus hang, BIOS-assisted translation or controller quirk.
  Machines with AHCI-only storage are untested and must be recorded as blocked
  for this version, not passed.
- Expected evidence: ATA capacity and model, sector checksums matching the host
  image, bounds rejections, storage/FAT results and before/after media hash, and
  the write-persistence results for the runtime path.

### P9. GPT and FAT media on real devices

- Prepare a disposable GPT disk containing NOVA-DATA and FAT12, FAT16 and FAT32
  test partitions with known fixture contents; record image SHA-256 before and
  after boot and whether the device was write-blocked in hardware or firmware.
- Verify protective MBR, primary and backup GPT headers, partition count/names,
  partition-view geometry and payload checksums, FAT12/FAT16/FAT32 validation,
  tables/chains, directory and long-name results, file reads and paths.
- Verify the mount checks: `SMALL.BIN` two-part read, empty `/Café Menu.txt`,
  interleaved `DEEP.BIN` and `INNER.TXT`, directory/missing/bad-chain/dot-dot
  rejections, eight-handle table-full rejection, stale-handle rejection and zero
  live handles at end.
- Test at least one intentionally corrupted chain or backup GPT header on a
  separate disposable image and record the typed rejection; no repair is
  expected.
- Separately validate physical runtime writes on disposable FAT32 and NovaFS
  media through the storage service: create, write, flush, unmount, reboot and
  read back the files, with per-user grant denial and dirty-unmount refusal.
  QEMU already covers this in `storage_write`; physical validation is **NOT
  RUN**.
- Expected evidence: complete `[GPT]`, `[PARTITION]`, `[FAT]` and mount lines,
  independent host checksum comparison, unchanged image hash and unsupported
  media notes (large >2 TB disks, non-512-byte sectors, MBR-only layouts remain
  out of scope or untested).

### P10. Framebuffer and display output

- Record the firmware-provided framebuffer physical address, resolution, pitch,
  bits per pixel and whether it is available on every tested connector
  (internal panel and external output where applicable).
- Verify the NOVA boot screen renders without corruption and that the liveness
  markers appear in serial. Record any firmware that provides no linear
  framebuffer.
- Verify the ring-3 display service and compositor on real hardware: neutral
  session, explicit Terminal launch/close, the two-window test (two windows,
  resize/move/focus/keyboard/pointer input, redraw and clean close) and clear
  recovery from an application fault. Software composition exists and is
  QEMU-verified (`window` scenario); GPU acceleration, runtime modesetting,
  multiple displays and compositor crash recovery do not exist.
- Expected evidence: `[GRAPHICS]` resolution/pitch/bpp lines, a photo or captured
  screenshot of the boot screen and session, and the compositor/window-test
  serial markers.

### P11. Shutdown, halt and reboot behavior

- Confirm the normal path reaches the neutral session (not an automatic
  Terminal), Ctrl+Alt+T opens Terminal and Ctrl+Alt+Q returns to the session,
  and the machine remains responsive without unexpected resets or interrupt
  storms. After a contained Terminal or test fault, confirm the kernel reports
  cleanup and the supervisor recovers or halts as designed without resets or
  interrupt storms.
- Verify reset power-cycle behavior manually and record whether the machine
  requires a cold power cycle. `SYS_POWER` implements ACPI S5 shutdown and QEMU
  8042 restart fallback behind `ServiceControl`; it is not exercised by a
  user-facing action or a QEMU acceptance scenario and is **NOT RUN** on
  physical hardware. Do not claim validated ACPI shutdown or reboot support.
- Expected evidence: final serial lines, observation duration (at least five
  minutes for a halt soak) and any firmware reset/wake behavior.

### P12. Stress and soak

- Run at least 50 consecutive normal boots from the same recorded ISO on at least
  one physical machine, or a documented smaller number if firmware prevents it.
- Run repeated normal entries and record the concurrent process preemption count
  (minimum six required), exit codes, kernel-root restoration, frame
  reclamation, keyboard sequence, logging records and free-frame counts.
- Record timer tick rate, spurious interrupts, unhandled interrupts and any
  keyboard queue overflow over the soak. Test a deliberate key burst and record
  whether events are dropped by the bounded queue.
- Expected evidence: boot/run ledger, per-run pass/fail, minimum/maximum
  preemption counts, frame-count stability and any failing serial log.

## Before any physical test

These prerequisites are part of the test, not optional preparation. Stop and
ask the owner before changing Secure Boot, TPM, storage-controller mode,
virtualization settings or firmware passwords; before writing any disk; and
before any deliberate NMI, double-fault or machine-check test.

1. Use a representative UEFI x86-64 machine that the owner permits for USB or
   optical boot, firmware changes and serial capture. Record that it is a
   disposable or explicitly approved test system.
2. Get permission to write the NOVA ISO to a USB device or optical disc. Confirm
   the exact device path before writing; a wrong device destroys data.
3. Provide a COM1 serial connection or firmware serial-over-LAN path that can
   capture the full boot at **38400 baud, 8 data bits, no parity, one stop bit
   (38400 8N1)**. The kernel initializes COM1 to that setting.
4. Provide a PS/2 keyboard, or an adapter that presents an i8042-compatible
   keyboard. A USB-only keyboard cannot satisfy P6 with the current input path.
5. For P8 and P9, provide a disposable legacy IDE/ATA-compatible test disk or
   adapter and permission to overwrite it. AHCI-only systems are blocked for the
   current block-test kernel.
6. Use a clean, identified commit. The candidate must have a passing eight-test
   sequential QEMU suite and a passing GitHub Actions run before physical
   testing. Record `source_commit`, `source_dirty: false`, size and SHA-256 from
   `build/testing/nova-os-uefi-candidate.json` and the matching `.sha256` file.
   Do not copy hashes from old reports.

### Identify and verify the exact artifact

Run these commands in the repository root and record the exact output:

```sh
sha256sum build/testing/nova-os-uefi-candidate.iso
(cd build/testing && sha256sum -c nova-os-uefi-candidate.iso.sha256)
cat build/testing/nova-os-uefi-candidate.json
```

On Windows PowerShell:

```powershell
Get-FileHash -Algorithm SHA256 build/testing/nova-os-uefi-candidate.iso
Get-Content build/testing/nova-os-uefi-candidate.iso.sha256
Get-Content build/testing/nova-os-uefi-candidate.json
```

Record the ISO path and size, the SHA-256 and checksum-file match, the manifest
`source_commit` and `source_dirty: false`, the Git commit, the CI run ID and the
eight-test QEMU result. Copy the ISO to a read-only test directory or record a
second hash after copying to the USB or disc image. The tested media must match
that hash. Do not test an ISO whose manifest, checksum, size and hash disagree.
Do not use the known-good ISO as a substitute; it is preserved for rollback.

### Prepare boot media and serial capture

- **Linux USB:** identify the device with `lsblk`, confirm the model and size
  with the owner, unmount every partition, then write the ISO in raw mode.
  Example only:
  `sudo dd if=build/testing/nova-os-uefi-candidate.iso of=/dev/sdX bs=4M status=progress conv=fsync`.
  Replace `/dev/sdX` with the confirmed device and nothing else.
- **Windows USB:** use Rufus or equivalent in **DD image mode**, GPT/UEFI
  target, and verify the selected device with the owner. Do not use file-copy
  mode.
- **Optical:** burn the ISO as a bootable image and verify the media readback.
- **IPMI virtual media:** acceptable only when it boots the real target machine
  and the real firmware/device path is exercised; record that method explicitly.
  It is not a QEMU result, but it is also not a test of a physical USB port or
  optical drive.
- **Serial capture:** capture the entire session from power-on to the final
  halt or failure. Keep raw logs outside tracked paths, then record each log
  name, size and SHA-256. Linux example with a USB serial adapter:

  ```sh
  stty -F /dev/ttyUSB0 38400 cs8 -cstopb -parenb raw
  cat /dev/ttyUSB0 | tee physical-YYYYMMDD-runNN.log
  ```

  Use the actual adapter path. On Windows, use PuTTY or Tera Term on the COM
  port at 38400 8N1 with session logging enabled, or `mode COM1 BAUD=38400
  PARITY=n DATA=8 STOP=1` before opening the logger. For IPMI serial-over-LAN,
  start the vendor console with logging enabled and record the console type.
  Before booting NOVA, confirm the serial path shows firmware output or a test
  character. No serial output is a capture failure until the cable, port,
  firmware console redirection and 38400 8N1 setting are checked.
- **Firmware baseline:** record firmware vendor, version, date, boot mode
  (UEFI vs CSM), Secure Boot state, TPM state, fast boot, virtualization/IOMMU
  setting, SATA mode and USB legacy setting. Use these starting rules:
  UEFI boot only and disable CSM/legacy boot where possible; disable Secure
  Boot only with owner approval (the current ISO is not signed, so a Secure Boot
  failure is a documented support boundary); disable fast boot and firmware
  boot logos if they interfere with serial or framebuffer capture; leave the
  storage controller in its normal mode unless P8/P9 needs legacy IDE/ATA and
  record the mode; record whether VT-d/IOMMU or memory encryption is enabled;
  and start serial logging before the first boot attempt.

## Evidence record template

Copy this header into a report for each machine and boot run. Keep raw logs
outside tracked paths and include their names, sizes and SHA-256 hashes.

| Field | Value |
| --- | --- |
| Test ID and date/time | `HW-YYYYMMDD-NN`, local time and UTC offset |
| Tester and owner approval | Name, role and recorded approval reference |
| Machine | Vendor, model, board revision, serial/label |
| CPU | Vendor, family/model/stepping, logical CPUs, feature notes |
| Firmware | Vendor, version, date, UEFI/CSM, Secure Boot, TPM, fast boot |
| Firmware settings changed | Setting, old value, new value, approval |
| Memory | Installed size/channels and Limine usable total |
| Storage under test | Model, interface, firmware, capacity, mode (IDE/AHCI) |
| Input | PS/2 keyboard/controller and connector path |
| Display | Connector, monitor, resolution, GPU/firmware path |
| ISO path, size, SHA-256 | Exact candidate values and checksum match |
| Manifest source commit | `source_commit`, `source_dirty: false`, CI run |
| Boot media | USB device/optical/IPMI, write method and readback hash |
| Boot entry and loaded path | Menu label and Limine kernel path |
| Serial capture | Device/IPMI path, 38400 8N1, log filename, log SHA-256 |
| Result | PASS, FAIL, BLOCKED or NOT RUN, with exact failing stage |
| Evidence summary | Marker lines, counts, photos, before/after media hashes |

Per-test result table:

| Item | Result | Evidence location | Notes or failing stage |
| --- | --- | --- | --- |
| P1 UEFI/Limine/early boot | NOT RUN | | |
| P2 CPU/paging | NOT RUN | | |
| P3 descriptors/exceptions | NOT RUN | | |
| P4 memory/frames/heap | NOT RUN | | |
| P5 APIC/timer/IRQ | NOT RUN | | |
| P6 PS/2 keyboard | NOT RUN | | |
| P7 pointer/input boundary | NOT RUN | | |
| P8 ATA PIO | NOT RUN | | |
| P9 GPT/FAT media | NOT RUN | | |
| P10 framebuffer | NOT RUN | | |
| P11 halt/power | NOT RUN | | |
| P12 stress/soak | NOT RUN | | |

Use **PASS** only for a completed test with the required hardware, artifact
and log evidence. Use **FAIL** when the kernel or test behaved incorrectly.
Use **BLOCKED** when firmware, hardware capability, missing media, Secure Boot
or an unsupported controller prevents the test. Use **NOT RUN** when the test
was not attempted. Never turn a QEMU result into a physical PASS.

## Failure triage

Record the last serial line and the stage name before diagnosing:

| Symptom | First checks | Classification |
| --- | --- | --- |
| No serial output | Cable, COM1 port, 38400 8N1, UEFI console redirection, power | Capture/firmware issue until verified |
| Firmware rejects the ISO | UEFI/CSM mode, Secure Boot, USB write mode, media integrity | Firmware/media blocked; recheck hash |
| Limine fails to auto-boot the single `NOVA OS` entry | Fast boot/logo, firmware media, `timeout: 0` config, serial setting | Bootloader/firmware issue |
| `[CPU] Long mode is required` | Firmware bitness/CPU mode | Unsupported platform |
| LA57 rejection or `CR4.PCIDE` without INVPCID refusal | CPUID/CR4 values, paging mode | Documented fail-closed boundary |
| Missing PAT, FXSR/SSE or required paging feature | Exact feature line | Unsupported CPU or feature-policy review |
| Memory-map or HHDM validation failure | Firmware map, region count, address width | Firmware/platform failure; preserve log |
| Frame bitmap capacity failure | Usable memory/regions against 64 GiB/64-region limits | Known capacity limit |
| APIC/timeout failure | MADT, local APIC ID, overrides, interrupt mode | Platform restriction or kernel defect; preserve log |
| PS/2 timeout or skip | i8042 presence, USB-only keyboard, key timing | NOT RUN if skipped; FAIL if wrong sequence |
| ATA probe/read failure | Legacy IDE channel, AHCI mode, drive select, media | BLOCKED for AHCI-only; FAIL for wrong data |
| FAT/GPT corruption rejection | Fixture hash, geometry, expected corruption | PASS only if rejection matches the intended test |
| Framebuffer error | Firmware linear framebuffer/format | Unsupported/failed platform |
| Unexpected reset/interrupt storm | Watchdog, firmware reset, IRQ registry counts | Kernel/platform defect; preserve log |

Do not change kernel expectations to make a failing physical result pass. Send
any defect back through code review, host tests, QEMU, CI and a new clean
candidate build. Never edit the known-good ISO or promote a candidate during
triage.

## Completion and reporting rules

- Keep each failed or blocked item explicit. Do not mark an item pass from QEMU,
  code inspection or a similar machine's result.
- Attach the raw serial log, candidate ISO SHA-256, machine/firmware header and
  any test-media image hashes to the report.
- Any fix discovered on physical hardware returns through the normal review,
  test, QEMU, CI and artifact-promotion process; the known-good ISO is never
  replaced by an unverified candidate.
- Physical validation is complete for a declared scope only when the owner has
  approved the test-machine list, every required P1 to P12 result is recorded
  with its artifact and log hash, and no critical or high kernel findings
  remain. Until then, keep the status **Physical-hardware validation
  outstanding** and do not claim physical-hardware support, release readiness
  or general-purpose OS completion.
- The owner must approve the machine, firmware changes, media write target and
  disposable ATA disk; provide the serial adapter or IPMI console; decide
  whether Secure Boot signing, USB-HID input, AHCI, an IOMMU policy or a
  physical-machine procurement is required before the next milestone; and
  approve any promotion separately after all software, QEMU, CI and physical
  evidence is complete.
- The software-side status and remaining scope are recorded in
  [KERNEL-V1-READINESS](../reports/KERNEL-V1-READINESS.md).
