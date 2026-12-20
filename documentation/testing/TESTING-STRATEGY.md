# NOVA OS Testing Strategy

## General rule

Every subsystem must define what is tested, how it is tested, and what a
passing result means. A successful build is not proof of runtime correctness.
A host test is not a QEMU boot, and a QEMU boot is not physical-hardware proof.
State every check as **PASS**, **FAIL** or **NOT RUN**.

## Current evidence status (2026-12-20)

| Category | Status |
| --- | --- |
| Host-tested | **PASS** — 2,012 workspace tests, 11 devtools tests (`cargo test --manifest-path devtools/Cargo.toml`, 11 passed on 2026-12-20), 173 Python tooling tests (1 skipped), custom badge check, formatting, host/freestanding and four kernel-feature Clippy configurations, `nova verify`, `nova links` and Markdown lint (121 files). The earlier 2026-12-18 record (1,757 workspace tests, 161 Python tooling tests) remains historical. |
| QEMU-tested | **PASS** — candidate ISO `edfd8c06d185da6dc726bf2132a498e361d855053b74204a9a583dd48ca92d06` (21,544,960 bytes), built from the uncommitted validation tree (`source_dirty: true`; the clean rebuild identity is recorded in the candidate manifest and validation record), passed all seven sequential boot tests (`normal`, `storage_probe`, `exception`, `page_fault`, `block`, `driver` and `dma`) and the `update`, `recovery`, `boot-switch` and `install` runtime acceptance scenarios. `update` stages the inactive slot, switches the real installed `default_entry` to slot B, keeps it after a healthy boot and restores slot A on rollback, with the config checked on disk at every step, and confirms that staging with an invalid `default_entry: 7` configuration fails closed without activation and removes the staged file; `boot-switch` boots a disk-only OVMF ESP through the slot A kernel, stage switch, slot B kernel (`[BOOT] Kernel image: /boot/limine/nova-kernel-b`, `[BOOT] Boot slot: B`), healthy and idle slot B, then candidate failure, rollback restoring `default_entry: 1` and an idle slot A boot with user data preserved; `recovery` repairs corrupt metadata and syncs the boot entry to slot A (`[RECOVERY] boot-entry default=A`); `install` wrote and verified 40 payload files including the generated A/B configuration and slot B kernel copy, booted the installed disk through the slot A kernel, completed first-run setup with persisted account and settings and skipped setup on the second boot. The other runtime scenarios (`logging`, `ui`, `usb`, `window`, `audio`, `network`, `disk-nexe`) were not re-run for this change set; their last pass was on candidate `b2afb121638e6de3ad7c8bc3a7392f2db0600bd4a1f26efee9939ce6f523ef1c` (21,483,520 bytes, 2026-12-20 earlier record). Except for the documented installer ISO boot memory-only status 23 fallback (it has no writable volume until the target is formatted), run logs have no `[RUNTIME-LOG] persistence failed` or `failed component=` markers. Earlier 2026-12-17 baseline results for `606de54` and the `74a722a` eight-scenario record remain historical. |
| CI-verified | **PASS (at `6acd7ba`)** — GitHub Actions run `50651989010` passed all six jobs: consolidated QEMU boot validation on Windows and Linux, host checks on Ubuntu, macOS and Windows, and the blocking FreeBSD tooling check. The workflow uses the `NOVA_DEV_SIGNING_KEY` secret for the development signing key. Earlier runs `50558720001` (`74a722a`), `50557330125` (`8a5c550`), `50201312949` (`4f60b4c`) and `49893573628` (`1e72a6b`) are historical. From 2026-12-18 the FreeBSD VM tooling check is a blocking required job, so a clean run requires all six jobs to pass and contains no advisory exception. |
| Physically hardware-tested | **NOT RUN** — all hardware checklist items remain open. |
| Pre-desktop input/session update (2026-12-18) | **PASS (local QEMU/OVMF, dirty-tree candidate)** — normal boot verifies startup overlay, real input status, neutral session, no automatic Terminal, seven ordered PS/2 pointer events (movement, left/right buttons, reverse movement, wheel), Ctrl+Alt+T explicit Terminal launch, all Terminal checks, Ctrl+Alt+Q close and return to a second neutral session. `PS2-MOUSE.md` and the testing notes below describe the checks. This does not cover the rest of the pre-desktop plan. |
| Deliberately deferred / still missing at runtime | A separately bootable recovery environment, automatic fallback for a candidate kernel that fails before the update service runs (Limine has no boot-attempt counter or fallback entry), package install/remove/rollback transactions, account login/session gating and elevation, accessibility service/TTS/scaling/localization, IPv6 runtime support, AHCI/NVMe drivers, selectable installation profiles, production/development key separation and revocation enforcement, physical hardware validation, audible physical playback, GPU acceleration, SMP, per-CPU state, kernel threads, signals, KPTI, IOMMU confinement, demand paging, copy-on-write and the desktop shell. |

Markdown lint runs after documentation changes are staged.

## Current automated checks

The checks run locally and in the `NOVA OS Validation` workflow:

- Rust formatting: `cargo fmt --all -- --check`.
- Host check: `cargo check --workspace --exclude nova-kernel`.
- Freestanding check: `cargo check --workspace --target x86_64-unknown-none`.
- Host Clippy: `cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings`.
- Freestanding Clippy: `cargo clippy --workspace --target x86_64-unknown-none -- -D warnings`.
- Test-kernel Clippy: `block-test`, `exception-test`, `page-fault-test` and
  `storage-probe-test` features for `nova-kernel` on `x86_64-unknown-none`,
  each with `-D warnings`.
- Host tests: `cargo test --workspace --exclude nova-kernel`.
- Python tooling: `python -m compileall -q core` and
  `python -m unittest discover -s core -p 'test_*.py'`, including badge
  generation/state tests, language-classification tests and media checks.
- Repository verification: `python core/cli.py verify`. This includes internal
  Markdown link and heading-anchor checks from `core/links.py`, the offline
  custom badge check and the offline media-integrity check from `core/media.py`.
- Link check: `python core/cli.py links`. When Git metadata is present, link
  and media checks use the tracked-file list; an unreadable tracked-file list
  is reported as a failure instead of silently falling back to untracked files.
- FreeBSD VM tooling check: inside a FreeBSD 15.2 VM, `vmactions/freebsd-vm@v1`
  configures the synced workspace as a Git safe directory, verifies the checked-out
  commit, and runs `python3 -m compileall -q core`, `python3 core/cli.py --help`,
  `python3 core/cli.py links` and `python3 core/cli.py verify` twice. It covers
  Python repository tooling only, not a native FreeBSD Rust build or QEMU boot.
- Custom badge check: `python core/cli.py badges --check` validates the badge
  snapshot, deterministic SVGs, SVG safety, inventory and badge README without
  network access.
- Markdown lint: `npx --yes markdownlint-cli2@0.24.2` with the tracked
  `.markdownlint-cli2.jsonc` configuration.
- ISO build and QEMU suite: `python core/cli.py build` and
  `python core/cli.py boot-test --all`. Routine local runs leave no persistent
  logs or build reports: temporary QEMU logs are cleaned after each run and
  failure diagnostics print to the terminal. Use explicit `--report PATH`,
  `--report-dir DIR`, `--show-serial` or `--serial-log PATH` for deliberate
  local diagnostics/evidence. The passing seven-test suite writes one
  validation record at
  `build/testing/nova-os-uefi-candidate.validation.json`; CI uploads the
  testing manifest, checksum and validation record, and relies on Actions logs
  for diagnostics. Local ISO artifacts are separated into `build/production/`,
  `build/testing/` and `build/known good ISO/`.

## QEMU suite

The production ISO has one Limine entry named `NOVA OS` (`default_entry: 1`,
`timeout: 0`) and one normal kernel `/boot/limine/nova-kernel`. It auto-boots
without menu input. Diagnostic test kernels are not packaged in that ISO: the
harness builds isolated temporary single-entry images outside the repository
via `core/build.py::build_diagnostic_iso()` and removes them after each test.
The full suite has seven sequential tests:

| Test | Image / inputs | Purpose |
| --- | --- | --- |
| `normal` | Production ISO; no disk | Full production boot through startup overlay and neutral session; supervisor queries the storage service and reports its real state (no device) without launching the probe. Verifies PS/2 mouse events/cursor, no automatic Terminal, explicit Ctrl+Alt+T Terminal launch, Terminal checks, Ctrl+Alt+Q close and neutral-session return |
| `storage_probe` | Temporary diagnostic ISO (`storage-probe-test`); disposable three-volume FAT disk | Exercises the ring-3 storage probe's volume, directory, read and negative IPC/FAT checks |
| `exception` | Temporary diagnostic ISO (`exception-test`) | Controlled invalid-opcode and IST stack probes |
| `page_fault` | Temporary diagnostic ISO (`page-fault-test`) | Controlled page-fault, CR2 and error-code checks |
| `block` | Temporary diagnostic ISO (`block-test`); disposable read-only GPT/FAT disk on i440fx | Exhaustive ATA/GPT/partition/FAT/mount checks |
| `driver` | Production ISO; emulated QEMU `edu` device | PCI discovery, driver match, BAR mapping, MSI delivery and acknowledgement |
| `dma` | Production ISO; emulated QEMU `edu` device | Validated 4 KiB DMA round trip |

`--iso PATH` is accepted only by the production tests (`normal`, `driver`,
`dma`); diagnostic modes use their temporary single-entry images and reject a
custom production ISO. The suite checks that the production ISO hash is
unchanged before and after the run. Driver and DMA are not separate kernels or
Limine entries.

The required serial markers live in `core/boot_markers.json`. Both the Python
harness and its platform launchers use that file, and `nova verify` checks the
manifest.

The runtime acceptance scenarios (`logging`, `ui`, `update`, `recovery`,
`boot-switch`, `usb`, `window`, `audio`, `network`, `install`, `disk-nexe`)
live in `core/runtime_acceptance.py` and run against one candidate ISO in
QEMU/OVMF. They use QEMU user-mode networking; the network DNS check needs a
working host resolver, and IPv6 is not implemented at runtime. Run logs are
checked for `[RUNTIME-LOG] persistence failed` and `failed component=`
markers, and any match fails the scenario. The installer ISO boot is the only
boot with no mounted writable system volume; it may report the runtime-log
service's `memory-only mode` fallback with `status 23`, and no other
persistence failure is allowed.

The `install` scenario boots the ISO with a 64 MiB FAT32 source disk and a
blank 1,220 MiB target disk on the legacy ATA channel, drives the native
installer by keyboard through target selection and typed `INSTALL`
confirmation, waits for the 40-file write and read-back verification,
including the generated two-entry A/B Limine configuration and slot B kernel
copy, checks the installed GPT/ESP from the host (including the generated
configuration and kernel copies), then boots the installed target disk alone
under OVMF through the slot A kernel. It completes first-run setup by
keyboard, checks the persisted `/system/setup-complete`, `/system/settings.bin`
and `/system/accounts.bin`, confirms `setup.nexe` and the Help application
load from the installed disk through the signed disk-backed path, and
confirms a second boot skips setup. The full write and verification take about
45 minutes under software emulation because both kernel copies (about
14.4 MiB each) are written through emulated ATA PIO; the scenario waits up to
75 minutes.

The `boot-switch` scenario builds a disk-only GPT/EFI-system FAT32 ESP image
with the real kernel as both `/boot/limine/nova-kernel` and
`/boot/limine/nova-kernel-b`, the generated A/B configuration selecting slot
A, user data and an update request, then boots it alone under OVMF. It checks:
stage switches `default_entry` to `2` and logs `[UPDATE] boot-entry default=B`;
the next boot loads `/boot/limine/nova-kernel-b`, logs `[BOOT] Kernel image:
/boot/limine/nova-kernel-b` and `[BOOT] Boot slot: B`, records the boot
attempt, marks the candidate healthy and keeps slot B across an idle reboot.
A second image adds `candidate_fail=1`: after candidate failure, the rollback
boot logs `[UPDATE] boot-entry default=A` and `[UPDATE] rolled-back active=A
failed=B`, and the next boot loads `/boot/limine/nova-kernel` with `[BOOT]
Boot slot: A` and `[UPDATE] idle active=A`. Disk checks confirm the exact
default-entry byte in `/boot/limine/limine.conf` after every boot and that
`/users/notes.txt` is preserved throughout. The `update` scenario also checks
that the config switches to B on staging, stays B on healthy and failed
candidate boots, returns to A on rollback, and remains A on rollback-idle and
interrupted-staging boots; the `recovery` scenario starts with a B-selected
configuration and confirms recovery repairs metadata and writes
`[RECOVERY] boot-entry default=A`.

The `boot-switch` and `update` scenarios prove service-level switching and
rollback. Limine 12.11.3 has no boot-attempt counter or fallback entry, so a
candidate kernel that fails before the update service runs needs the boot menu
or recovery to select the previous entry. Both installed kernel files are
copies of the source ISO kernel, and update bundles stage only files under
`/slots/<slot>` (bounded to 8 files and a 16 KiB pool), so kernel-image
delivery through updates is not implemented yet. Slot-preferred `.nexe` lookup
under `/slots/<slot>` is implemented in the kernel but not yet exercised by a
runtime scenario (the smallest signed application exceeds the bundle limit).
Recovery entry sync is exercised by the `recover` path; `restore-previous` and
`repair-boot` share the same helper but are not separately exercised by a
runtime scenario.

The `disk-nexe` scenario places the signed Help `.nexe` on a disposable FAT32
disk and confirms the kernel verifies and runs it from the disk path. It then
places a tampered copy at the same path and confirms the kernel rejects it,
never launches it and never falls back to the embedded copy.

### Normal production entry

The normal production entry checks:

- serial liveness, boot identity, paging and kernel-root state;
- syscall ABI and user-pointer validation, including malformed pointers and a
  ring-3 `RFLAGS.NT` attempt;
- two concurrent ring-3 processes with separate address spaces under timer
  preemption, stable PIDs, PID-derived exit codes 24 and 25, `DF=1` write
  regression output, kernel-root restoration and frame reclamation;
- per-task x87/SSE state isolation (`XMM0`, `MXCSR`, x87 control word) across
  preemption;
- bounded `SYS_SPAWN`/`SYS_WAIT`/`SYS_YIELD` lifecycle, exact parent-PID checks
  and descendant reclamation on parent exit or fault;
- contained user faults: a live timer-frame test with an invalid user stack
  pointer, and a corrupted saved-slot resume frame rejected before restore;
- free-frame stability across process tests;
- duplicate IRQ vector-claim regression markers;
- PS/2 keyboard initialization, IRQ routing, QEMU-injected key sequence and
  counter checks;
- bounded boot logging records;
- framebuffer rendering markers and the startup overlay lifecycle: overlay starts through ServiceControl, owns the surface, presents its first frame, receives real supervisor progress and READY, displays the completed state, exits cleanly and is reaped before the neutral session starts;
- trusted storage-service startup, real volume-state reporting over IPC (`[SVC] Supervisor storage state: no device.` on a diskless normal boot), clean `no device`/zero-volume markers, no storage-probe launch and no probe markers, and no legacy ATA, storage, GPT, partition or FAT test markers;
- neutral session startup (NOVA mark, live uptime, real keyboard/pointer readiness, shortcut help, software cursor), **no automatic Terminal**, and PS/2 mouse events from QEMU monitor injection (movement, left/right buttons, reverse movement, wheel) verified against ordered session pointer events and cursor positions;
- explicit Ctrl+Alt+T request from the neutral session (exit status `42`), single Terminal instance, the focused Terminal's Ctrl+Alt+T acknowledgement, Ctrl+Alt+Q clean close and return to a second neutral session; and ten registered Terminal
  commands (`help`, `clear`, `version`, `about`, `echo`, `history`, `system`,
  `memory`, `processes`, `uptime`), including quoting, editing, history,
  completion, clear and unavailable-vs-zero output behavior;
- the 43-check ring-3 security probe covering malformed and unauthorized
  surface, keyboard and read-only information syscalls, including the compact
  checks for `SYS_SYSTEM_INFO`, `SYS_MEMORY_INFO`, `SYS_PROCESS_INFO` and
  `SYS_UPTIME_INFO`.

The harness requires exactly two contained concurrent-user fault records: one
for the invalid live timer frame and one for the corrupted saved-slot frame.

### Exception and page-fault entries

The `exception` entry executes a controlled invalid opcode and checks the
vector, error code, saved state and IST stack probes. The `page_fault` entry
reads an unmapped canonical address and checks vector 14, CR2, RIP and every
decoded error-code field. Ring-0 faults remain fatal.

### Block entry

The block entry boots its temporary diagnostic image with a disposable
read-only test disk. It checks ATA PIO identification and reads, GPT primary
and backup headers, partition geometry and payload checksums,
FAT12/FAT16/FAT32 metadata and tables, directory enumeration and long names,
file-content reads, absolute path resolution and the read-only mount boundary
with bounded file handles. The harness compares results with independent
expected data and requires the disposable image SHA-256 to be unchanged.
Ordinary production boot attaches no disk and must not emit the legacy
`[ATA]`, `[STORAGE]`, `[GPT]`, `[PARTITION]` or `[FAT]` test markers.

### Storage-probe diagnostic test

The `storage_probe` diagnostic test compiles the kernel with the
`storage-probe-test` feature, builds a temporary single-entry ISO with the
disposable three-volume FAT disk fixture, and boots it. The diagnostic
supervisor starts the storage service, transfers its endpoint capability to
the probe and waits for exit 0. The harness requires the probe summary
`volumes=3 dirs=3 reads=10 negative=21`, the passed marker, clean supervisor
and probe termination, and an unchanged disposable disk hash. Production
builds contain no probe path or probe strings; normal boot starts no probe.

### Driver and DMA tests

The `driver` test boots the production ISO with an emulated `edu` device and
verifies PCI discovery, device matching, BAR mapping, MSI delivery and
interrupt acknowledgement. The `dma` test boots the production ISO with `edu`
and adds a validated 4 KiB DMA round trip through the trusted test device.
Neither test uses physical hardware or a separate kernel image.

## Continuous integration

The workflow `.github/workflows/rust-check.yml` has six jobs:

1. Host checks on Windows.
2. Host checks on Ubuntu.
3. Host checks on macOS.
4. Consolidated QEMU boot validation on Windows.
5. Consolidated QEMU boot validation on Linux.
6. FreeBSD tooling check in a FreeBSD 15.2 VM (blocking required job; Python tooling, links and repository verification twice, with Git safe-directory setup and checked-out commit verification).

The host jobs run tooling syntax and help, host and freestanding checks,
formatting, workspace tests, structure verification, link checks, shared
tooling tests, Clippy variants and — on Ubuntu — the offline custom badge
check and Markdown lint. The boot jobs build the production ISO and run all
seven QEMU tests sequentially, building temporary diagnostic images outside
the repository for the four diagnostic tests.

A green run is evidence only for the commit it ran on. The current tracked
evidence is in [EVIDENCE-INDEX](../reports/EVIDENCE-INDEX.md); any later commit
needs its own run.

## Test layers

- Unit tests for portable logic.
- Integration tests for subsystem boundaries.
- Emulator tests for boot, devices and kernel behavior.
- Failure-injection tests for cleanup and teardown error paths.
- Regression tests for previously fixed defects.
- Physical hardware tests for validated machine and firmware combinations.

## Process and isolation evidence

A passing process test must show behavior, not only a success return:

- A valid ELF image maps, copies its bytes, reaches ring 3 and exits with the
  expected status.
- Malformed ELF inputs are rejected before mapping and leave the allocator
  count unchanged.
- Invalid user pointers, kernel pointers, noncanonical pointers, unmapped
  cross-page buffers, invalid lengths and unknown syscall numbers return
  defined errors and the kernel continues.
- Cross-process reads and writes, kernel reads, writes to read-only code, `UD2`
  and execution from the NX stack terminate only the offending task.
- W^X is checked through the process page tables.
- Parent exit or fault reaps the descendant subtree; `SYS_GETPPID` reports the
  exact parent; failed cleanup is retried without leaking the task slot or
  address-space slot.
- The allocator frame count returns to its previous value after process tests.
- Ring-0 faults remain fatal.
- The switch, preemption and timer checks still pass after process teardown.

The concurrent test proves independent execution, preemption, per-task FPU/SSE
state and cleanup on one processor. It does not prove preemptive isolation
under SMP.

Scheduler blocking tests on the normal entry prove that a blocked keyboard
reader yields to a survivor task, injected IRQ input wakes only the exact
owner, the event is copied in resume context and popped once, a copy fault
keeps the event queued, ownership revocation returns `ERROR_PERMISSION`, a
corrupted blocked frame and corrupted saved MXCSR are contained as one vector-0xd
task fault each, a timed sleeper wakes after its deadline, a parent wait enters
the dedicated idle loop, parent-exit cleanup cancels a sleeping descendant's
wait and rejects a simulated late expiry, and every test returns the allocator
to its baseline frame count. The harness also rejects the manual-boot timeout
fallback marker so automated QEMU runs require injected keyboard input. Host
tests in `nova-sched` cover stale wakes, keyboard wake matching, copy failure,
revocation and re-blocking policy.

## Current test limits

- No fuzzing or sanitizer run for the ELF parser.
- No OOM stress campaign. Capacity limits, release-failure injection and
  retryable teardown paths have focused host tests.
- No physical-hardware run; the
  [hardware validation checklist](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
  lists the open tests.
- FPU/x87/SSE state is switched eagerly and checked in QEMU under preemption;
  `#XM` and `#MF` have no dedicated QEMU test.
- NMI, double-fault and machine-check delivery remain unverified.
- Cleanup-while-waiting QEMU coverage handles a `Sleeping` descendant; cleanup
  of a descendant blocked on `KeyboardInput`/`ChildExit` uses the same path and
  host-tested wait policy, without a separate QEMU case.
- The blocking-input test uses monitor-injected keyboard events; self-test
  owners now ignore stray hardware key-up events, synthetic wakes are queued
  only when the owner is Blocked on `KeyboardInput`, and the harness waits for
  the blocking marker before injecting the scheduler key. Emulator timing
  assumptions remain.
- Single processor only; no SMP, IOMMU, KPTI, demand paging or copy-on-write.
- Startup timing is measured from host monotonic timestamps of serial markers
  for the stabilization report (see [BOOT-PLAN](../boot/BOOT-PLAN.md)); it is
  not yet an automated regression gate. QEMU TCG timings include kernel
  self-tests and are not physical hardware performance.
- Audible chime playback on physical hardware is not tested. The `audio` runtime acceptance scenario verifies HDA readiness, the off-by-default chime behavior and QEMU playback (`frames=480000`) when `/system/startup-sound` is enabled.

## Storage test priorities

- Capacity conversion and integer overflow.
- GPT parser rejection paths, both-copy validation and bounded partition views.
- FAT12/FAT16/FAT32 metadata, tables, chains, directories, long names, file
  reads, path resolution and the read-only mount boundary.
- Large disks above 2 TB and MBR-only layouts remain unsupported or untested.
- Interrupted writes, external-device removal, recovery and read-only media on
  physical hardware.
- Mount cache and VFS namespace tests, then disk-backed ELF loading.

## Architecture test priorities

Each CPU port must test boot, memory management, exceptions, interrupts,
timers, atomic operations and context switching on its own target.

## Compatibility test priorities

Record the exact application version, runtime dependencies, hardware,
configuration and observed result. Do not generalize one successful
application test into full format compatibility.

[Back to top](#nova-os-testing-strategy)
